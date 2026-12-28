//! Cross-process Rithmic connection sharing over a local Unix domain socket.
//!
//! Whichever process signs a `(system, user)` login in first claims the lock
//! file, binds the Unix socket, and serves secondary processes from its own
//! in-process plants — paying zero socket serialization on its own path.
//! Secondary processes detect the held lock and connect over the socket as
//! `Remote` plants without ever dialling Rithmic directly.
//!
//! No password ever crosses the socket: the host authenticates with its own
//! credentials, and both sides verify `SO_PEERCRED` (same effective UID) plus
//! exact `(system, user)` identity in the handshake.
//!
//! **Through another computer.** With a [`tunnel`], the host is always the
//! process signed in over there, reached at a socket here that leads to its
//! own. Nothing is ever elected or dialled on this side: were the link to
//! drop and this process to sign in instead, it would put the other out. An
//! order still says when it was sent, in the host's clock: see [`HostClock`].

#[cfg(unix)]
use std::collections::HashMap;
#[cfg(unix)]
use std::fs::{File, OpenOptions};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
#[cfg(unix)]
use std::os::unix::net::UnixListener as StdUnixListener;
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
#[cfg(unix)]
use std::sync::Mutex;
use std::sync::{Arc, Weak};
#[cfg(unix)]
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
#[cfg(unix)]
use tokio::io::{AsyncReadExt, AsyncWriteExt};
#[cfg(unix)]
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
#[cfg(unix)]
use tokio::net::{UnixListener, UnixStream};
#[cfg(unix)]
use tokio::sync::{oneshot, Semaphore};
use tokio::sync::{mpsc, Notify};

use crate::client::{self, Expiry, Reference, Subject};
#[cfg(unix)]
use crate::connection::{Command, Owner};
use crate::connection::Inner;
#[cfg(unix)]
use crate::trading::{self, Book};
use crate::trading::{Account, Listing, Order, Pulse, WorkingOrder};
use crate::{Bar, Error, LadderMinute, Live, Period, Trade};

/// Environment variable overriding the socket directory (`"off"` disables sharing).
pub(crate) const ENV_DIR: &str = "OMACHARTS_RITHMIC_SOCKET_DIR";

/// Wire protocol version verified during the handshake.
const PROTO_VERSION: u32 = 1;

/// Maximum length-prefixed frame size (32 MiB).
#[cfg(unix)]
const MAX_FRAME: usize = 32 * 1024 * 1024;

/// Approximate serialized byte budget per streamed ladder chunk (~4 MiB, well
/// below `MAX_FRAME` even on volatile contracts with many price levels).
#[cfg(unix)]
const LADDER_CHUNK_BYTES: usize = 4 * 1024 * 1024;

/// Bounded per-peer live trade queue on the host; on overflow, ONLY live trades
/// are dropped and the peer receives [`DataMsg::Missed`], while reliable
/// control events (`Watching`, `Down`, `Stopped`, `FrontMonth`, etc.) are never
/// discarded.
#[cfg(unix)]
const LIVE_QUEUE_CAP: usize = 4096;

/// How many bars/trades per streamed chunk on bulk history requests.
#[cfg(unix)]
const HISTORY_CHUNK: usize = 2000;

/// Client RPC timeout for standard requests (exceeds `ORDER_FRESH_MS` (5 s) +
/// host Rithmic `REQUEST` timeout (15 s) = 20 s, so a host cannot dispatch an
/// order after the client has been told `Timeout`).
#[cfg(unix)]
const CLIENT_REQUEST: Duration = Duration::from_secs(25);

/// Client RPC timeout for multi-request trading operations (`refresh`, `relist`).
#[cfg(unix)]
const CLIENT_SLOW_REQUEST: Duration = Duration::from_secs(90);

/// Client per-frame idle timeout on bulk history streams (exceeds one host
/// 120 s replay piece while allowing multi-hour tick replays to stream cleanly).
#[cfg(unix)]
const CLIENT_REPLAY_IDLE: Duration = Duration::from_secs(140);

/// Write timeout for live data/trading peer sockets; a stalled or dead peer
/// that cannot drain within this window is disconnected cleanly.
#[cfg(unix)]
const PEER_WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// Write timeout for history stream frames so a paused reader never holds the
/// history gate indefinitely.
#[cfg(unix)]
const HISTORY_WRITE_TIMEOUT: Duration = Duration::from_secs(30);

/// Interval at which the host sends [`HistoryFrame::Keepalive`] while a history
/// peer is waiting on the gate or waiting on a long/splitting Rithmic replay.
#[cfg(unix)]
const HISTORY_KEEPALIVE: Duration = Duration::from_secs(30);

/// Maximum monotonic boot-clock age of an order mutation request accepted by
/// the host. Chosen so `ORDER_FRESH_MS (5 s) + REQUEST (15 s) < CLIENT_REQUEST (25 s)`.
#[cfg(unix)]
const ORDER_FRESH_MS: i64 = 5_000;

/// How long a client waits for a newly-elected host to finish binding its socket.
#[cfg(unix)]
const CONNECT_WAIT: Duration = Duration::from_millis(1_500);
#[cfg(unix)]
const CONNECT_STEP: Duration = Duration::from_millis(50);

/// Directory holding per-login lock and Unix socket files.
#[derive(Clone, Debug)]
pub(crate) struct ShareDir {
    pub(crate) path: PathBuf,
    /// True when resolved from `$XDG_RUNTIME_DIR/omacharts` (owned by us, safe
    /// to tighten permissions to `0700`); false when user-specified via `ENV_DIR`.
    pub(crate) managed: bool,
    /// The other computer every login is hosted on, when there is one.
    #[cfg(unix)]
    pub(crate) far: Option<Far>,
    /// How far ahead of this machine's a host's clock runs.
    #[cfg(test)]
    pub(crate) skew_ms: i64,
}

/// Where a login hosted on another computer is reached.
#[cfg(unix)]
#[derive(Clone, Debug)]
pub(crate) enum Far {
    Tunnel(&'static tunnel::Tunnel),
    /// A directory here, standing in for one there.
    #[cfg(test)]
    Dir(PathBuf),
}

#[cfg(unix)]
impl Far {
    /// The way to the login's host, which is never this process. Waits for
    /// ssh to connect.
    pub(crate) async fn elect(&self, system: &str, user: &str) -> Election {
        let name = sock_name(system, user);
        let far = self.clone();
        let found = tokio::task::spawn_blocking(move || match far {
            Far::Tunnel(tunnel) => tunnel.shared(&name),
            #[cfg(test)]
            Far::Dir(dir) => Ok(dir.join(name)),
        });
        match found.await {
            Ok(Ok(path)) => Election::Remote(path),
            Ok(Err(why)) => Election::Failed(Error::Connection(why)),
            Err(why) => Election::Failed(Error::Connection(why.to_string())),
        }
    }

    /// Said of a socket that leads nowhere: ssh takes the connection whether
    /// or not anything is there.
    fn nobody(&self, system: &str) -> Error {
        Error::Connection(format!("no program on {} is signed in to {system} as this user", self.name()))
    }

    fn name(&self) -> &str {
        match self {
            Far::Tunnel(tunnel) => tunnel.host(),
            #[cfg(test)]
            Far::Dir(_) => "desk",
        }
    }
}

impl ShareDir {
    #[cfg(test)]
    pub(crate) fn custom(path: PathBuf) -> Self {
        ShareDir { path, managed: true, far: None, skew_ms: 0 }
    }

    /// Reached by `far`.
    #[cfg(test)]
    pub(crate) fn reached(far: Far) -> Self {
        ShareDir { path: PathBuf::new(), managed: false, far: Some(far), skew_ms: 0 }
    }

    fn of(path: PathBuf, managed: bool) -> Self {
        ShareDir {
            path,
            managed,
            #[cfg(unix)]
            far: None,
            #[cfg(test)]
            skew_ms: 0,
        }
    }

    /// What is shared on the computer trading goes through, if it does.
    #[cfg(unix)]
    pub(crate) fn through() -> Option<Self> {
        let tunnel = tunnel::through()?;
        Some(ShareDir { far: Some(Far::Tunnel(tunnel)), ..ShareDir::of(PathBuf::new(), false) })
    }

    /// Resolve the sharing directory from the environment:
    /// - trading through another computer -> what is shared over there
    /// - `OMACHARTS_RITHMIC_SOCKET_DIR=off|0|none` -> `None` (direct unshared)
    /// - `OMACHARTS_RITHMIC_SOCKET_DIR=<path>` -> `Some(<path>)`
    /// - `$XDG_RUNTIME_DIR/omacharts` -> `Some(...)`
    /// - otherwise `None` (direct unshared)
    pub(crate) fn from_env() -> Option<Self> {
        #[cfg(unix)]
        if let Some(far) = ShareDir::through() {
            return Some(far);
        }
        if let Some(raw) = std::env::var_os(ENV_DIR) {
            let text = raw.to_string_lossy();
            let trimmed = text.trim();
            if trimmed.is_empty()
                || trimmed.eq_ignore_ascii_case("off")
                || trimmed.eq_ignore_ascii_case("none")
                || trimmed == "0"
            {
                return None;
            }
            return Some(ShareDir::of(PathBuf::from(trimmed), false));
        }
        let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
        if runtime.is_empty() {
            return None;
        }
        Some(ShareDir::of(PathBuf::from(runtime).join("omacharts"), true))
    }

    #[cfg(unix)]
    fn lock_path(&self, system: &str, user: &str) -> PathBuf {
        self.path.join(format!("rithmic-{}.lock", identity_hash(system, user)))
    }

    #[cfg(unix)]
    fn sock_path(&self, system: &str, user: &str) -> PathBuf {
        self.path.join(sock_name(system, user))
    }
}

#[cfg(unix)]
fn sock_name(system: &str, user: &str) -> String {
    format!("rithmic-{}.sock", identity_hash(system, user))
}

/// Deterministic 64-bit FNV-1a hash of `(system, user)` — independent of Rust
/// stdlib version and leaving out the gateway URL so two gateways for the same
/// login elect a single host.
pub(crate) fn identity_hash(system: &str, user: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in system
        .trim()
        .as_bytes()
        .iter()
        .chain(std::iter::once(&0u8))
        .chain(user.trim().as_bytes().iter())
    {
        h ^= u64::from(*byte);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

#[cfg(unix)]
fn current_uid() -> u32 {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: `geteuid(2)` is always safe and cannot fail.
    unsafe { geteuid() }
}

/// Monotonic milliseconds since boot (`CLOCK_BOOTTIME` on Linux, which advances
/// across system suspend so a laptop waking up cannot fire stale orders;
/// `CLOCK_MONOTONIC` on other Unix platforms).
#[cfg(unix)]
fn boot_now_ms() -> i64 {
    #[repr(C)]
    struct Timespec {
        tv_sec: isize,
        tv_nsec: std::ffi::c_long,
    }
    unsafe extern "C" {
        fn clock_gettime(clk_id: std::ffi::c_int, tp: *mut Timespec) -> std::ffi::c_int;
    }
    #[cfg(target_os = "linux")]
    const CLOCK_ID: std::ffi::c_int = 7; // CLOCK_BOOTTIME
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    const CLOCK_ID: std::ffi::c_int = 6; // CLOCK_MONOTONIC
    #[cfg(target_os = "freebsd")]
    const CLOCK_ID: std::ffi::c_int = 4; // CLOCK_MONOTONIC
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "ios", target_os = "freebsd")))]
    const CLOCK_ID: std::ffi::c_int = 1; // POSIX CLOCK_MONOTONIC

    let mut ts = Timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `ts` is a valid out-pointer to a `timespec` struct.
    let rc = unsafe { clock_gettime(CLOCK_ID, &mut ts) };
    if rc == 0 {
        (ts.tv_sec as i64)
            .saturating_mul(1_000)
            .saturating_add((ts.tv_nsec as i64) / 1_000_000)
    } else {
        0
    }
}

#[cfg(unix)]
fn check_fresh_order(now: i64, sent_at_ms: i64) -> Result<(), Error> {
    let age = now.saturating_sub(sent_at_ms);
    if age < 0 || age > ORDER_FRESH_MS {
        return Err(Error::Rejected("order request expired before dispatch".into()));
    }
    Ok(())
}

/// The clock a host stamps and checks by: this machine's, except in a test
/// standing in for another machine.
#[cfg(unix)]
#[derive(Clone, Copy)]
struct OwnClock {
    skew_ms: i64,
}

#[cfg(unix)]
impl OwnClock {
    fn now(self) -> i64 {
        boot_now_ms() + self.skew_ms
    }
}

#[cfg(unix)]
fn silent() -> Error {
    Error::Rejected("the other computer does not answer: nothing was sent".into())
}

/// How often a host on another computer is asked the time, how many of its
/// answers count, and how old the newest may be for an order to be sent.
#[cfg(unix)]
const CLOCK_EVERY: Duration = Duration::from_secs(15);
#[cfg(unix)]
const CLOCK_ANSWERS: usize = 4;
#[cfg(unix)]
const CLOCK_GOOD_MS: i64 = 60_000;

/// The host's clock, which an order's age is counted by.
///
/// Two computers were started at different times, so their clocks have
/// nothing in common. What the host said it was, less what it was here when
/// that arrived, is how far ahead it runs, or a little less: by however long
/// the answer was on its way. So an order stamped with it looks as old as it
/// is, or a little older, and never newer. The largest of the last few is
/// the closest.
#[cfg(unix)]
struct HostClock {
    /// Nothing to work out for a host on this machine.
    far: bool,
    /// When each answer came, by this machine's clock, and how far ahead the
    /// host was by it.
    answers: Mutex<std::collections::VecDeque<(i64, i64)>>,
}

#[cfg(unix)]
impl HostClock {
    fn new(far: bool) -> HostClock {
        HostClock { far, answers: Mutex::default() }
    }

    fn heard(&self, host_now: i64, now: i64) {
        let mut answers = self.answers.lock().unwrap_or_else(|e| e.into_inner());
        answers.push_back((now, host_now - now));
        while answers.len() > CLOCK_ANSWERS {
            answers.pop_front();
        }
    }

    /// What to stamp an order sent at `now` with.
    fn stamp(&self, now: i64) -> Result<i64, Error> {
        if !self.far {
            return Ok(now);
        }
        let answers = self.answers.lock().unwrap_or_else(|e| e.into_inner());
        let recent = answers.iter().filter(|(at, _)| now - at <= CLOCK_GOOD_MS);
        match recent.map(|(_, ahead)| *ahead).max() {
            Some(ahead) => Ok(now + ahead),
            None => Err(silent()),
        }
    }
}

/// Verify that `dir` is a real directory (not a symlink) owned by our effective
/// UID and not group/world-writable. Creates it with mode `0700` if absent.
#[cfg(unix)]
fn ensure_safe_dir(dir: &ShareDir) -> Result<(), Error> {
    let uid = current_uid();
    let existed = match std::fs::symlink_metadata(&dir.path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(Error::Connection(format!(
                    "shared socket path {} is not a regular directory",
                    dir.path.display()
                )));
            }
            if meta.uid() != uid {
                return Err(Error::Connection(format!(
                    "shared socket directory {} is not owned by the current user",
                    dir.path.display()
                )));
            }
            true
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(&dir.path).map_err(|e| {
                Error::Connection(format!("could not create shared socket directory {}: {e}", dir.path.display()))
            })?;
            false
        }
        Err(err) => {
            return Err(Error::Connection(format!(
                "could not inspect shared socket directory {}: {err}",
                dir.path.display()
            )));
        }
    };

    if !existed || dir.managed {
        std::fs::set_permissions(&dir.path, std::fs::Permissions::from_mode(0o700)).map_err(|e| {
            Error::Connection(format!(
                "could not set 0700 permissions on shared socket directory {}: {e}",
                dir.path.display()
            ))
        })?;
    }

    let meta = std::fs::symlink_metadata(&dir.path).map_err(|e| {
        Error::Connection(format!("could not verify shared socket directory {}: {e}", dir.path.display()))
    })?;
    if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != uid {
        return Err(Error::Connection(format!(
            "shared socket directory {} failed ownership check",
            dir.path.display()
        )));
    }
    if meta.mode() & 0o022 != 0 {
        return Err(Error::Connection(format!(
            "shared socket directory {} is group- or world-writable",
            dir.path.display()
        )));
    }
    Ok(())
}

/// Result of attempting host election for `(system, user)`.
pub(crate) enum Election {
    Host(HostClaim),
    #[cfg(unix)]
    Remote(PathBuf),
    /// Election failed (e.g. unsafe socket directory or bind error after
    /// winning the lock). Callers MUST NOT fall back to an uncoordinated direct
    /// Rithmic dial, as that could kick another process out.
    #[cfg(unix)]
    Failed(Error),
    /// Sharing is unavailable on this platform (non-Unix): dial directly.
    #[cfg(not(unix))]
    Direct,
}

/// Active host ownership: holds the `flock`, the Unix socket, and the dedicated
/// 1-thread server runtime. Dropped ONLY after Rithmic sign-out finishes.
pub(crate) struct HostClaim {
    #[cfg(unix)]
    identity: (String, String),
    #[cfg(unix)]
    _lock: File,
    #[cfg(unix)]
    sock_path: PathBuf,
    #[cfg(unix)]
    sock_inode: u64,
    #[cfg(unix)]
    shutdown: Option<oneshot::Sender<()>>,
    #[cfg(unix)]
    active_peers: Arc<AtomicUsize>,
    #[cfg(unix)]
    peers_drained: Arc<Notify>,
    #[cfg(unix)]
    runtime: Option<tokio::runtime::Runtime>,
}

impl HostClaim {
    #[cfg(unix)]
    pub(crate) fn matches(&self, system: &str, user: &str) -> bool {
        self.identity.0 == system.trim() && self.identity.1 == user.trim()
    }

    /// Shut down the share server on a plain OS thread (outside any Tokio
    /// runtime context so we can stop accepting, let active peer tasks flush
    /// any pending error replies, drain the runtime, unlink the socket, and
    /// release the flock).
    pub(crate) async fn release(self) {
        #[cfg(unix)]
        {
            let (tx, rx) = oneshot::channel();
            let spawned = std::thread::Builder::new()
                .name("rithmic-share-stop".into())
                .spawn(move || {
                    drop(self);
                    let _ = tx.send(());
                });
            if spawned.is_ok() {
                let _ = rx.await;
            }
        }
        #[cfg(not(unix))]
        drop(self);
    }
}

impl Drop for HostClaim {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            // Stop accepting new peers first.
            if let Some(tx) = self.shutdown.take() {
                let _ = tx.send(());
            }
            if let Some(rt) = self.runtime.take() {
                if tokio::runtime::Handle::try_current().is_ok() {
                    rt.shutdown_background();
                } else {
                    // Briefly let active peer handlers flush already-queued
                    // replies (e.g. `Refused` / `NoLogin` on failed Attach)
                    // before tearing down the share runtime.
                    let active = self.active_peers.clone();
                    let drained = self.peers_drained.clone();
                    rt.block_on(async move {
                        let _ = tokio::time::timeout(Duration::from_millis(500), async {
                            while active.load(Ordering::Acquire) > 0 {
                                let notified = drained.notified();
                                if active.load(Ordering::Acquire) == 0 {
                                    break;
                                }
                                notified.await;
                            }
                        })
                        .await;
                    });
                    rt.shutdown_timeout(Duration::from_secs(2));
                }
            }
            if let Ok(meta) = std::fs::symlink_metadata(&self.sock_path)
                && meta.ino() == self.sock_inode
            {
                let _ = std::fs::remove_file(&self.sock_path);
            }
            // `_lock` drops last, releasing the flock only after the socket is unlinked.
        }
    }
}

/// What the host pushes to a connected Data peer.
#[derive(Clone, Debug)]
pub(crate) enum PeerDataNotice {
    Watch { watch_id: u64, live: Live },
    Entitlements(Vec<String>),
    FrontMonth { root: String, exchange: String, contract: String },
    PriceLimits { contract: String, exchange: String, low: Option<f64>, high: Option<f64> },
    Reference { contract: String, exchange: String, reference: Reference },
    Up,
    Down(Error),
    Stopped(Error),
}

/// Per-peer trading notification channels stored inside `TradingHalf`.
#[derive(Clone)]
pub(crate) struct PeerTradingSink {
    pub(crate) pulses: mpsc::UnboundedSender<PeerTradingNotice>,
    pub(crate) book_dirty: Arc<Notify>,
}

#[derive(Clone, Debug)]
pub(crate) enum PeerTradingNotice {
    Accounts(Vec<Account>),
    Pulse(Pulse),
}

/// What the remote data stream delivers to a client's `Supervisor`.
#[derive(Clone, Debug)]
pub(crate) enum RemoteDataEvent {
    Watch { watch_id: u64, live: Live },
    Missed,
    Entitlements(Vec<String>),
    FrontMonth { root: String, exchange: String, contract: String },
    PriceLimits { contract: String, exchange: String, low: Option<f64>, high: Option<f64> },
    Reference { contract: String, exchange: String, reference: Reference },
    HostUp,
    HostDown(Error),
    HostStopped(Error),
    Disconnected(Error),
}

/// What the remote trading stream delivers to a client's `Supervisor`.
#[derive(Clone, Debug)]
pub(crate) enum RemoteTradingEvent {
    Listing(Listing),
    Pulse(Pulse),
    Disconnected(Error),
}

// ============================================================================
// Wire protocol frames (JSON over length-prefixed Unix stream)
// ============================================================================

#[derive(Serialize, Deserialize)]
enum StreamRole {
    Data,
    Trading,
    History,
}

#[derive(Serialize, Deserialize)]
struct ClientHello {
    version: u32,
    system: String,
    user: String,
    role: StreamRole,
}

#[derive(Serialize, Deserialize)]
enum ServerHello {
    Ok {
        peer_id: u64,
        /// The host's [`boot_now_ms`]: absent from one that serves only its
        /// own machine.
        #[serde(default)]
        now_ms: Option<i64>,
    },
    Err(Error),
}

#[derive(Serialize, Deserialize)]
struct DataReq {
    id: u64,
    body: DataReqBody,
}

#[derive(Serialize, Deserialize)]
enum DataReqBody {
    Attach,
    FrontMonth { root: String, exchange: String },
    ForgetFrontMonth { root: String, exchange: String },
    Listed { root: String, exchange: String },
    Watch { watch_id: u64, subject: Subject, exchange: String },
    Unwatch { watch_id: u64 },
    Detach,
}

#[derive(Serialize, Deserialize)]
enum DataResp {
    Unit,
    Attached { entitlements: Option<Vec<String>> },
    FrontMonth(String),
    Listed(Vec<(String, Expiry)>),
}

#[derive(Serialize, Deserialize)]
enum DataMsg {
    Reply { id: u64, result: Result<DataResp, Error> },
    WatchEvent { watch_id: u64, live: Live },
    Missed,
    Entitlements(Vec<String>),
    FrontMonth { root: String, exchange: String, contract: String },
    PriceLimits { contract: String, exchange: String, low: Option<f64>, high: Option<f64> },
    Reference { contract: String, exchange: String, reference: Reference },
    Up,
    Down(Error),
    Stopped(Error),
}

#[derive(Serialize, Deserialize)]
enum HistoryReq {
    Bars { contract: String, exchange: String, period: Period, from: i64, to: i64 },
    Ladders { contract: String, exchange: String, from: i64, to: i64 },
    Trades { contract: String, exchange: String, from: i64, to: i64 },
}

#[derive(Serialize, Deserialize)]
enum HistoryFrame {
    Bars(Vec<Bar>),
    Ladders(Vec<LadderMinute>),
    Trades(Vec<Trade>),
    Keepalive,
    Done,
    Err(Error),
}

#[derive(Serialize, Deserialize)]
struct TradingReq {
    id: u64,
    body: TradingReqBody,
}

#[derive(Serialize, Deserialize)]
enum TradingReqBody {
    Attach,
    Place { order: Order, automated: bool, sent_at_ms: i64 },
    PlaceBracket { order: Order, targets: Vec<(u32, u32)>, stops: Vec<(u32, u32)>, automated: bool, sent_at_ms: i64 },
    Cancel { account: String, basket: String, automated: bool, sent_at_ms: i64 },
    Modify { account: String, basket: String, price: f64, automated: bool, sent_at_ms: i64 },
    Link { account: String, baskets: Vec<String>, automated: bool, sent_at_ms: i64 },
    CancelAll { account: String, automated: bool, sent_at_ms: i64 },
    Flatten { account: String, contract: String, exchange: String, automated: bool, sent_at_ms: i64 },
    Relist,
    Refresh,
    History { account: String, from: i64, to: i64 },
    /// What time is it there? Only asked of a host whose hello said.
    Clock,
    Detach,
}

#[derive(Serialize, Deserialize)]
enum TradingResp {
    Unit,
    Attached { accounts: Vec<Account>, listing: Option<Listing> },
    Basket(String),
    History(Vec<WorkingOrder>),
    Clock(i64),
}

#[derive(Serialize, Deserialize)]
enum TradingMsg {
    Reply { id: u64, result: Result<TradingResp, Error> },
    Accounts(Vec<Account>),
    Listing(Listing),
    Book(Book),
    Pulse(Pulse),
}

#[cfg(unix)]
async fn write_frame<T: Serialize>(writer: &mut OwnedWriteHalf, value: &T) -> Result<(), Error> {
    let bytes = serde_json::to_vec(value).map_err(|e| Error::Connection(format!("encode frame: {e}")))?;
    if bytes.len() > MAX_FRAME {
        return Err(Error::Connection("frame exceeds maximum size".into()));
    }
    let len = u32::try_from(bytes.len()).map_err(|_| Error::Connection("frame length overflow".into()))?;
    writer
        .write_all(&len.to_be_bytes())
        .await
        .map_err(|e| Error::Connection(format!("socket write failed: {e}")))?;
    writer
        .write_all(&bytes)
        .await
        .map_err(|e| Error::Connection(format!("socket write failed: {e}")))?;
    Ok(())
}

#[cfg(unix)]
async fn write_frame_timed<T: Serialize>(
    writer: &mut OwnedWriteHalf,
    value: &T,
    timeout: Duration,
) -> Result<(), Error> {
    tokio::time::timeout(timeout, write_frame(writer, value))
        .await
        .map_err(|_| Error::Connection("peer socket write timed out".into()))?
}

#[cfg(unix)]
async fn read_frame<T: for<'de> Deserialize<'de>>(reader: &mut OwnedReadHalf) -> Result<T, Error> {
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .await
        .map_err(|e| Error::Connection(format!("socket closed: {e}")))?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME {
        return Err(Error::Connection(format!("invalid frame length {len}")));
    }
    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .await
        .map_err(|e| Error::Connection(format!("socket read failed: {e}")))?;
    serde_json::from_slice(&buf).map_err(|e| Error::Connection(format!("decode frame: {e}")))
}

#[cfg(unix)]
async fn write_stream_frame<T: Serialize>(stream: &mut UnixStream, value: &T) -> Result<(), Error> {
    let bytes = serde_json::to_vec(value).map_err(|e| Error::Connection(format!("encode frame: {e}")))?;
    if bytes.len() > MAX_FRAME {
        return Err(Error::Connection("frame exceeds maximum size".into()));
    }
    let len = u32::try_from(bytes.len()).map_err(|_| Error::Connection("frame length overflow".into()))?;
    stream
        .write_all(&len.to_be_bytes())
        .await
        .map_err(|e| Error::Connection(format!("socket write failed: {e}")))?;
    stream
        .write_all(&bytes)
        .await
        .map_err(|e| Error::Connection(format!("socket write failed: {e}")))?;
    Ok(())
}

#[cfg(unix)]
async fn read_stream_frame<T: for<'de> Deserialize<'de>>(stream: &mut UnixStream) -> Result<T, Error> {
    let mut len_buf = [0u8; 4];
    stream
        .read_exact(&mut len_buf)
        .await
        .map_err(|e| Error::Connection(format!("socket closed: {e}")))?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > MAX_FRAME {
        return Err(Error::Connection(format!("invalid frame length {len}")));
    }
    let mut buf = vec![0u8; len];
    stream
        .read_exact(&mut buf)
        .await
        .map_err(|e| Error::Connection(format!("socket read failed: {e}")))?;
    serde_json::from_slice(&buf).map_err(|e| Error::Connection(format!("decode frame: {e}")))
}

// ============================================================================
// Host election & dedicated server runtime
// ============================================================================

#[cfg(unix)]
struct HostContext {
    inner: Weak<Inner>,
    system: String,
    user: String,
    expected_uid: u32,
    clock: OwnClock,
    next_peer: AtomicU64,
    history_gate: Arc<Semaphore>,
    active_peers: Arc<AtomicUsize>,
    peers_drained: Arc<Notify>,
}

/// Try to claim host ownership for `(system, user)` inside `dir`.
///
/// - If the flock is acquired, binds the socket and starts the dedicated
///   1-thread server runtime, returning [`Election::Host`].
/// - If another process already holds the flock, returns [`Election::Remote`]
///   pointing to the socket (never falling back to direct Rithmic dial).
/// - If the directory fails safety checks or socket setup fails, returns
///   [`Election::Failed`] (never silently falling back to an uncoordinated dial).
#[cfg(unix)]
pub(crate) fn elect(dir: &ShareDir, system: &str, user: &str, inner: Weak<Inner>) -> Election {
    if let Err(err) = ensure_safe_dir(dir) {
        return Election::Failed(err);
    }
    let lock_path = dir.lock_path(system, user);
    let lock_file = match OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .open(&lock_path)
    {
        Ok(file) => file,
        Err(err) => {
            return Election::Failed(Error::Connection(format!(
                "could not open shared lock file {}: {err}",
                lock_path.display()
            )));
        }
    };
    match lock_file.try_lock() {
        Ok(()) => {}
        Err(std::fs::TryLockError::WouldBlock) => {
            return Election::Remote(dir.sock_path(system, user));
        }
        Err(err) => {
            return Election::Failed(Error::Connection(format!(
                "could not lock shared lock file {}: {err}",
                lock_path.display()
            )));
        }
    }

    let sock_path = dir.sock_path(system, user);
    // Safe: we hold the flock, so any pre-existing socket file at this path is stale.
    let _ = std::fs::remove_file(&sock_path);
    let std_listener = match StdUnixListener::bind(&sock_path) {
        Ok(l) => l,
        Err(err) => {
            return Election::Failed(Error::Connection(format!(
                "could not bind shared Rithmic socket {}: {err}",
                sock_path.display()
            )));
        }
    };
    if let Err(err) = std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o600)) {
        let _ = std::fs::remove_file(&sock_path);
        return Election::Failed(Error::Connection(format!(
            "could not set 0600 permissions on shared Rithmic socket: {err}"
        )));
    }
    let sock_inode = std::fs::symlink_metadata(&sock_path).map(|m| m.ino()).unwrap_or(0);
    if let Err(err) = std_listener.set_nonblocking(true) {
        let _ = std::fs::remove_file(&sock_path);
        return Election::Failed(Error::Connection(format!("could not configure shared socket: {err}")));
    }

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .thread_name("rithmic-share")
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            let _ = std::fs::remove_file(&sock_path);
            return Election::Failed(Error::Connection(format!("could not start share runtime: {err}")));
        }
    };

    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let active_peers = Arc::new(AtomicUsize::new(0));
    let peers_drained = Arc::new(Notify::new());
    let ctx = Arc::new(HostContext {
        inner,
        system: system.trim().to_string(),
        user: user.trim().to_string(),
        expected_uid: current_uid(),
        clock: OwnClock {
            #[cfg(test)]
            skew_ms: dir.skew_ms,
            #[cfg(not(test))]
            skew_ms: 0,
        },
        next_peer: AtomicU64::new(1),
        history_gate: Arc::new(Semaphore::new(1)),
        active_peers: active_peers.clone(),
        peers_drained: peers_drained.clone(),
    });

    let _guard = runtime.enter();
    let listener = match UnixListener::from_std(std_listener) {
        Ok(l) => l,
        Err(err) => {
            drop(_guard);
            let _ = std::fs::remove_file(&sock_path);
            return Election::Failed(Error::Connection(format!("could not register shared listener: {err}")));
        }
    };
    drop(_guard);

    runtime.spawn(accept_loop(listener, ctx, shutdown_rx));

    Election::Host(HostClaim {
        identity: (system.trim().to_string(), user.trim().to_string()),
        _lock: lock_file,
        sock_path,
        sock_inode,
        shutdown: Some(shutdown_tx),
        active_peers,
        peers_drained,
        runtime: Some(runtime),
    })
}

#[cfg(not(unix))]
pub(crate) fn elect(_dir: &ShareDir, _system: &str, _user: &str, _inner: Weak<Inner>) -> Election {
    Election::Direct
}

#[cfg(unix)]
async fn accept_loop(listener: UnixListener, ctx: Arc<HostContext>, mut shutdown: oneshot::Receiver<()>) {
    loop {
        tokio::select! {
            _ = &mut shutdown => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    let ctx = ctx.clone();
                    tokio::spawn(async move {
                        handle_peer(stream, ctx).await;
                    });
                }
                // Transient errors (e.g. EMFILE, ECONNABORTED) must not stop
                // the accept loop while the host still holds the flock.
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    }
}

#[cfg(unix)]
struct PeerCountGuard {
    active: Arc<AtomicUsize>,
    drained: Arc<Notify>,
}

#[cfg(unix)]
impl Drop for PeerCountGuard {
    fn drop(&mut self) {
        if self.active.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.drained.notify_waiters();
        }
    }
}

#[cfg(unix)]
async fn handle_peer(mut stream: UnixStream, ctx: Arc<HostContext>) {
    ctx.active_peers.fetch_add(1, Ordering::AcqRel);
    let _peer_guard = PeerCountGuard {
        active: ctx.active_peers.clone(),
        drained: ctx.peers_drained.clone(),
    };
    let Ok(cred) = stream.peer_cred() else { return };
    if cred.uid() != ctx.expected_uid {
        let _ = write_stream_frame(&mut stream, &ServerHello::Err(Error::Refused("peer UID mismatch".into()))).await;
        return;
    }
    let Ok(hello) = tokio::time::timeout(Duration::from_secs(5), read_stream_frame::<ClientHello>(&mut stream)).await
    else {
        return;
    };
    let Ok(hello) = hello else { return };
    if hello.version != PROTO_VERSION {
        let _ = write_stream_frame(
            &mut stream,
            &ServerHello::Err(Error::Connection(format!(
                "Rithmic socket protocol version mismatch (host v{PROTO_VERSION}, client v{})",
                hello.version
            ))),
        )
        .await;
        return;
    }
    if hello.system.trim() != ctx.system || hello.user.trim() != ctx.user {
        let _ = write_stream_frame(&mut stream, &ServerHello::Err(Error::Refused("login identity mismatch".into())))
            .await;
        return;
    }
    let Some(inner) = ctx.inner.upgrade() else {
        let _ = write_stream_frame(&mut stream, &ServerHello::Err(Error::Closed)).await;
        return;
    };
    let peer_id = ctx.next_peer.fetch_add(1, Ordering::Relaxed);
    if write_stream_frame(&mut stream, &ServerHello::Ok { peer_id, now_ms: Some(ctx.clock.now()) }).await.is_err() {
        return;
    }

    match hello.role {
        StreamRole::Data => serve_data_peer(stream, inner, peer_id).await,
        StreamRole::Trading => serve_trading_peer(stream, inner, peer_id, ctx.clock).await,
        StreamRole::History => serve_history_peer(stream, inner, ctx.history_gate.clone()).await,
    }
}

#[cfg(unix)]
struct QueuedTrade {
    watch_id: u64,
    watch_epoch: u64,
    conn_epoch: u64,
    msg: DataMsg,
}

#[cfg(unix)]
async fn serve_data_peer(stream: UnixStream, inner: Arc<Inner>, peer_id: u64) {
    let (mut reader, mut writer) = stream.into_split();
    // Reliable control channel: replies, Watching/Last/Lost, Down/Stopped/Up,
    // Entitlements, FrontMonth, PriceLimits, Reference. Never dropped on trade overflow!
    let (ctrl_tx, mut ctrl_rx) = mpsc::unbounded_channel::<DataMsg>();
    // Bounded live trade channel: tagged with per-watch & connection epochs so
    // any queued trade from before a Watching/Lost/Down/Stopped control event
    // is dropped and can NEVER arrive after a roll or reconnect.
    let (trade_tx, mut trade_rx) = mpsc::channel::<QueuedTrade>(LIVE_QUEUE_CAP);
    let watch_epochs: Arc<Mutex<HashMap<u64, u64>>> = Arc::default();
    let conn_epoch = Arc::new(AtomicU64::new(0));
    let missed = Arc::new(AtomicBool::new(false));
    let notify_missed = Arc::new(Notify::new());

    let (notice_tx, mut notice_rx) = mpsc::unbounded_channel::<PeerDataNotice>();

    let ctrl_fwd = ctrl_tx.clone();
    let missed_fwd = missed.clone();
    let notify_fwd = notify_missed.clone();
    let epochs_fwd = watch_epochs.clone();
    let conn_epoch_fwd = conn_epoch.clone();
    let forwarder = tokio::spawn(async move {
        while let Some(notice) = notice_rx.recv().await {
            match notice {
                PeerDataNotice::Watch { watch_id, live: live @ Live::Trade(_) } => {
                    let we = *epochs_fwd.lock().unwrap_or_else(|e| e.into_inner()).get(&watch_id).unwrap_or(&0);
                    let ce = conn_epoch_fwd.load(Ordering::Acquire);
                    let queued = QueuedTrade {
                        watch_id,
                        watch_epoch: we,
                        conn_epoch: ce,
                        msg: DataMsg::WatchEvent { watch_id, live },
                    };
                    if trade_tx.try_send(queued).is_err() {
                        missed_fwd.store(true, Ordering::Release);
                        notify_fwd.notify_one();
                    }
                }
                PeerDataNotice::Watch { watch_id, live } => {
                    // Bump watch epoch on Watching/Lost so queued trades from
                    // the previous contract or session are discarded.
                    if matches!(live, Live::Watching { .. } | Live::Lost(_)) {
                        let mut map = epochs_fwd.lock().unwrap_or_else(|e| e.into_inner());
                        *map.entry(watch_id).or_insert(0) += 1;
                    }
                    let _ = ctrl_fwd.send(DataMsg::WatchEvent { watch_id, live });
                }
                PeerDataNotice::Entitlements(ex) => {
                    let _ = ctrl_fwd.send(DataMsg::Entitlements(ex));
                }
                PeerDataNotice::FrontMonth { root, exchange, contract } => {
                    let _ = ctrl_fwd.send(DataMsg::FrontMonth { root, exchange, contract });
                }
                PeerDataNotice::PriceLimits { contract, exchange, low, high } => {
                    let _ = ctrl_fwd.send(DataMsg::PriceLimits { contract, exchange, low, high });
                }
                PeerDataNotice::Reference { contract, exchange, reference } => {
                    let _ = ctrl_fwd.send(DataMsg::Reference { contract, exchange, reference });
                }
                PeerDataNotice::Up => {
                    let _ = ctrl_fwd.send(DataMsg::Up);
                }
                PeerDataNotice::Down(err) => {
                    conn_epoch_fwd.fetch_add(1, Ordering::AcqRel);
                    let _ = ctrl_fwd.send(DataMsg::Down(err));
                }
                PeerDataNotice::Stopped(err) => {
                    conn_epoch_fwd.fetch_add(1, Ordering::AcqRel);
                    let _ = ctrl_fwd.send(DataMsg::Stopped(err));
                }
            }
        }
    });

    // Dedicated writer task: reliable control messages take strict priority over
    // live trades; stale queued trades from older epochs are discarded; overflow
    // drains ONLY live trades and emits `Missed`; every write is bounded by
    // `PEER_WRITE_TIMEOUT`.
    let epochs_w = watch_epochs.clone();
    let conn_epoch_w = conn_epoch.clone();
    let writer_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                ctrl = ctrl_rx.recv() => match ctrl {
                    Some(msg) => {
                        if write_frame_timed(&mut writer, &msg, PEER_WRITE_TIMEOUT).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                },
                _ = notify_missed.notified() => {
                    if missed.swap(false, Ordering::AcqRel) {
                        while trade_rx.try_recv().is_ok() {}
                        if write_frame_timed(&mut writer, &DataMsg::Missed, PEER_WRITE_TIMEOUT).await.is_err() {
                            break;
                        }
                    }
                }
                trade = trade_rx.recv() => match trade {
                    Some(queued) => {
                        if missed.swap(false, Ordering::AcqRel) {
                            while trade_rx.try_recv().is_ok() {}
                            if write_frame_timed(&mut writer, &DataMsg::Missed, PEER_WRITE_TIMEOUT).await.is_err() {
                                break;
                            }
                            continue;
                        }
                        let cur_ce = conn_epoch_w.load(Ordering::Acquire);
                        let cur_we = *epochs_w
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(&queued.watch_id)
                            .unwrap_or(&0);
                        if queued.conn_epoch != cur_ce || queued.watch_epoch != cur_we {
                            // Discarded: a roll/Watching/Lost/Down/Stopped control
                            // event superseded this queued trade.
                            continue;
                        }
                        if write_frame_timed(&mut writer, &queued.msg, PEER_WRITE_TIMEOUT).await.is_err() {
                            break;
                        }
                    }
                    None => {
                        // Control channel may still have items; drain ctrl_rx until closed.
                        while let Some(msg) = ctrl_rx.recv().await {
                            if write_frame_timed(&mut writer, &msg, PEER_WRITE_TIMEOUT).await.is_err() {
                                break;
                            }
                        }
                        break;
                    }
                },
            }
        }
    });

    let mut watch_map: HashMap<u64, u64> = HashMap::new(); // peer_watch_id -> host_watch_id

    while let Ok(req) = read_frame::<DataReq>(&mut reader).await {
        match req.body {
            DataReqBody::Attach => {
                let (tx, rx) = oneshot::channel();
                let _ = inner.commands.send(Command::PeerOpenData {
                    peer_id,
                    sink: notice_tx.clone(),
                    reply: tx,
                });
                let result = rx
                    .await
                    .unwrap_or(Err(Error::Closed))
                    .map(|entitlements| DataResp::Attached { entitlements });
                let _ = ctrl_tx.send(DataMsg::Reply { id: req.id, result });
            }
            DataReqBody::FrontMonth { root, exchange } => {
                let inner_c = inner.clone();
                let ctrl_c = ctrl_tx.clone();
                tokio::spawn(async move {
                    let result = client::host_front_month(&inner_c, &root, &exchange)
                        .await
                        .map(DataResp::FrontMonth);
                    let _ = ctrl_c.send(DataMsg::Reply { id: req.id, result });
                });
            }
            DataReqBody::ForgetFrontMonth { root, exchange } => {
                inner.fronts.forget(&root, &exchange);
                let _ = ctrl_tx.send(DataMsg::Reply { id: req.id, result: Ok(DataResp::Unit) });
            }
            DataReqBody::Listed { root, exchange } => {
                let inner_c = inner.clone();
                let ctrl_c = ctrl_tx.clone();
                tokio::spawn(async move {
                    let result = client::host_listed(&inner_c, &root, &exchange).await.map(DataResp::Listed);
                    let _ = ctrl_c.send(DataMsg::Reply { id: req.id, result });
                });
            }
            DataReqBody::Watch { watch_id, subject, exchange } => {
                let host_id = inner.next_watch.fetch_add(1, Ordering::Relaxed);
                watch_map.insert(watch_id, host_id);
                let sink_tx = notice_tx.clone();
                let sink: client::Sink = Arc::new(move |live| {
                    let _ = sink_tx.send(PeerDataNotice::Watch { watch_id, live });
                });
                let _ = inner.commands.send(Command::PeerWatch {
                    peer_id,
                    id: host_id,
                    subject,
                    exchange,
                    sink,
                });
                let _ = ctrl_tx.send(DataMsg::Reply { id: req.id, result: Ok(DataResp::Unit) });
            }
            DataReqBody::Unwatch { watch_id } => {
                if let Some(host_id) = watch_map.remove(&watch_id) {
                    let _ = inner.commands.send(Command::Unwatch { id: host_id });
                }
                let _ = ctrl_tx.send(DataMsg::Reply { id: req.id, result: Ok(DataResp::Unit) });
            }
            DataReqBody::Detach => {
                let _ = ctrl_tx.send(DataMsg::Reply { id: req.id, result: Ok(DataResp::Unit) });
                break;
            }
        }
    }

    // ALWAYS send PeerCloseData unconditionally (idempotent) so failed or partial
    // attaches never leak a peer entry or sink in `DataHalf::peers`.
    let _ = inner.commands.send(Command::PeerCloseData { peer_id });
    for (_, host_id) in watch_map {
        let _ = inner.commands.send(Command::Unwatch { id: host_id });
    }
    drop(notice_tx);
    drop(ctrl_tx);
    let _ = forwarder.await;
    let _ = writer_task.await;
}

/// Chunk volume-profile ladder minutes so each JSON frame stays well below
/// `MAX_FRAME` even on volatile contracts with many price levels.
#[cfg(unix)]
fn ladder_chunks(minutes: &[LadderMinute]) -> Vec<&[LadderMinute]> {
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < minutes.len() {
        let mut end = start;
        let mut approx_bytes = 0usize;
        while end < minutes.len() {
            // 7 parallel arrays per price level (~96 bytes of JSON); base minute ~192 bytes.
            let item_bytes = 192 + minutes[end].prices.len() * 96;
            if end > start && approx_bytes + item_bytes > LADDER_CHUNK_BYTES {
                break;
            }
            approx_bytes += item_bytes;
            end += 1;
        }
        chunks.push(&minutes[start..end]);
        start = end;
    }
    chunks
}

#[cfg(unix)]
async fn serve_history_peer(stream: UnixStream, inner: Arc<Inner>, gate: Arc<Semaphore>) {
    let (mut reader, mut writer) = stream.into_split();
    let Ok(req) = tokio::time::timeout(Duration::from_secs(5), read_frame::<HistoryReq>(&mut reader)).await
    else {
        return;
    };
    let Ok(req) = req else { return };

    // Wait for the history gate, sending periodic keepalives so healthy peers
    // queued behind a long replay never hit the idle timeout, and cancelling
    // immediately if the peer disconnects.
    let permit = {
        let mut acquired = std::pin::pin!(gate.clone().acquire_owned());
        let mut keepalive = tokio::time::interval(HISTORY_KEEPALIVE);
        keepalive.tick().await;
        loop {
            tokio::select! {
                res = &mut acquired => match res {
                    Ok(p) => break p,
                    Err(_) => return,
                },
                _ = keepalive.tick() => {
                    if write_frame_timed(&mut writer, &HistoryFrame::Keepalive, HISTORY_WRITE_TIMEOUT)
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                _ = reader.read_u8() => return,
            }
        }
    };
    let _permit = permit;

    match req {
        HistoryReq::Bars { contract, exchange, period, from, to } => {
            let mut work = std::pin::pin!(client::host_bars(&inner, &contract, &exchange, period, from, to));
            let mut keepalive = tokio::time::interval(HISTORY_KEEPALIVE);
            keepalive.tick().await;
            let outcome = loop {
                tokio::select! {
                    res = &mut work => break res,
                    _ = keepalive.tick() => {
                        if write_frame_timed(&mut writer, &HistoryFrame::Keepalive, HISTORY_WRITE_TIMEOUT)
                            .await
                            .is_err()
                        {
                            return;
                        }
                    }
                    _ = reader.read_u8() => return,
                }
            };
            match outcome {
                Ok(bars) => {
                    for chunk in bars.chunks(HISTORY_CHUNK) {
                        if write_frame_timed(&mut writer, &HistoryFrame::Bars(chunk.to_vec()), HISTORY_WRITE_TIMEOUT)
                            .await
                            .is_err()
                        {
                            return;
                        }
                    }
                    let _ = write_frame_timed(&mut writer, &HistoryFrame::Done, HISTORY_WRITE_TIMEOUT).await;
                }
                Err(err) => {
                    let _ = write_frame_timed(&mut writer, &HistoryFrame::Err(err), HISTORY_WRITE_TIMEOUT).await;
                }
            }
        }
        HistoryReq::Ladders { contract, exchange, from, to } => {
            let mut work = std::pin::pin!(client::host_ladders(&inner, &contract, &exchange, from, to));
            let mut keepalive = tokio::time::interval(HISTORY_KEEPALIVE);
            keepalive.tick().await;
            let outcome = loop {
                tokio::select! {
                    res = &mut work => break res,
                    _ = keepalive.tick() => {
                        if write_frame_timed(&mut writer, &HistoryFrame::Keepalive, HISTORY_WRITE_TIMEOUT)
                            .await
                            .is_err()
                        {
                            return;
                        }
                    }
                    _ = reader.read_u8() => return,
                }
            };
            match outcome {
                Ok(minutes) => {
                    for chunk in ladder_chunks(&minutes) {
                        if write_frame_timed(
                            &mut writer,
                            &HistoryFrame::Ladders(chunk.to_vec()),
                            HISTORY_WRITE_TIMEOUT,
                        )
                        .await
                        .is_err()
                        {
                            return;
                        }
                    }
                    let _ = write_frame_timed(&mut writer, &HistoryFrame::Done, HISTORY_WRITE_TIMEOUT).await;
                }
                Err(err) => {
                    let _ = write_frame_timed(&mut writer, &HistoryFrame::Err(err), HISTORY_WRITE_TIMEOUT).await;
                }
            }
        }
        HistoryReq::Trades { contract, exchange, from, to } => {
            // Stream each 30-minute trade piece as soon as it arrives, sending
            // keepalives during long/splitting pieces and aborting immediately
            // if the peer disconnects or stops reading.
            let (piece_tx, mut piece_rx) = mpsc::channel::<Result<Vec<Trade>, Error>>(2);
            let inner_c = inner.clone();
            let producer = tokio::spawn(async move {
                let _ = client::host_trades_stream(&inner_c, &contract, &exchange, from, to, piece_tx).await;
            });
            let mut keepalive = tokio::time::interval(HISTORY_KEEPALIVE);
            keepalive.tick().await;
            loop {
                tokio::select! {
                    _ = reader.read_u8() => {
                        producer.abort();
                        return;
                    }
                    _ = keepalive.tick() => {
                        if write_frame_timed(&mut writer, &HistoryFrame::Keepalive, HISTORY_WRITE_TIMEOUT)
                            .await
                            .is_err()
                        {
                            producer.abort();
                            return;
                        }
                    }
                    piece = piece_rx.recv() => match piece {
                        Some(Ok(trades)) => {
                            for chunk in trades.chunks(HISTORY_CHUNK) {
                                if write_frame_timed(
                                    &mut writer,
                                    &HistoryFrame::Trades(chunk.to_vec()),
                                    HISTORY_WRITE_TIMEOUT,
                                )
                                .await
                                .is_err()
                                {
                                    producer.abort();
                                    return;
                                }
                            }
                        }
                        Some(Err(err)) => {
                            let _ = write_frame_timed(&mut writer, &HistoryFrame::Err(err), HISTORY_WRITE_TIMEOUT).await;
                            producer.abort();
                            return;
                        }
                        None => {
                            let _ = write_frame_timed(&mut writer, &HistoryFrame::Done, HISTORY_WRITE_TIMEOUT).await;
                            return;
                        }
                    }
                }
            }
        }
    }
}

/// Outgoing item for a trading peer's single writer task. Replies that mutated
/// or refreshed the book carry `book_before: true` so the writer snaps and
/// sends `TradingMsg::Book` strictly before `TradingMsg::Reply` (guaranteeing
/// read-your-own-writes regardless of worker thread count).
#[cfg(unix)]
struct TradingOutbound {
    book_before: bool,
    accounts_before: bool,
    msg: TradingMsg,
}

#[cfg(unix)]
enum TradingMutation {
    Place { id: u64, order: Order, automated: bool, sent_at_ms: i64 },
    PlaceBracket { id: u64, order: Order, targets: Vec<(u32, u32)>, stops: Vec<(u32, u32)>, automated: bool, sent_at_ms: i64 },
    Cancel { id: u64, account: String, basket: String, automated: bool, sent_at_ms: i64 },
    Modify { id: u64, account: String, basket: String, price: f64, automated: bool, sent_at_ms: i64 },
    Link { id: u64, account: String, baskets: Vec<String>, automated: bool, sent_at_ms: i64 },
    CancelAll { id: u64, account: String, automated: bool, sent_at_ms: i64 },
    Flatten { id: u64, account: String, contract: String, exchange: String, automated: bool, sent_at_ms: i64 },
}

#[cfg(unix)]
async fn serve_trading_peer(stream: UnixStream, inner: Arc<Inner>, peer_id: u64, clock: OwnClock) {
    let (mut reader, mut writer) = stream.into_split();
    let (reply_tx, mut reply_rx) = mpsc::unbounded_channel::<TradingOutbound>();
    let (pulse_tx, mut pulse_rx) = mpsc::unbounded_channel::<PeerTradingNotice>();
    let book_dirty = Arc::new(Notify::new());
    let (mut_tx, mut mut_rx) = mpsc::unbounded_channel::<TradingMutation>();

    // Per-peer FIFO worker for order mutations so buffered place/modify/cancel
    // requests always execute in wire arrival order (never reversed by Tokio LIFO).
    let inner_mut = inner.clone();
    let reply_mut = reply_tx.clone();
    let mutation_worker = tokio::spawn(async move {
        while let Some(op) = mut_rx.recv().await {
            match op {
                TradingMutation::Place { id, order, automated, sent_at_ms } => {
                    let result = match check_fresh_order(clock.now(), sent_at_ms) {
                        Ok(()) => trading::host_place(&inner_mut, &order, automated)
                            .await
                            .map(TradingResp::Basket),
                        Err(e) => Err(e),
                    };
                    let book_before = result.is_ok();
                    let _ = reply_mut.send(TradingOutbound {
                        book_before,
                        accounts_before: false,
                        msg: TradingMsg::Reply { id, result },
                    });
                }
                TradingMutation::PlaceBracket { id, order, targets, stops, automated, sent_at_ms } => {
                    let result = match check_fresh_order(clock.now(), sent_at_ms) {
                        Ok(()) => trading::host_place_bracket(&inner_mut, &order, &targets, &stops, automated)
                            .await
                            .map(TradingResp::Basket),
                        Err(e) => Err(e),
                    };
                    let book_before = result.is_ok();
                    let _ = reply_mut.send(TradingOutbound {
                        book_before,
                        accounts_before: false,
                        msg: TradingMsg::Reply { id, result },
                    });
                }
                TradingMutation::Cancel { id, account, basket, automated, sent_at_ms } => {
                    let result = match check_fresh_order(clock.now(), sent_at_ms) {
                        Ok(()) => trading::host_cancel(&inner_mut, &account, &basket, automated)
                            .await
                            .map(|()| TradingResp::Unit),
                        Err(e) => Err(e),
                    };
                    let _ = reply_mut.send(TradingOutbound {
                        book_before: false,
                        accounts_before: false,
                        msg: TradingMsg::Reply { id, result },
                    });
                }
                TradingMutation::Modify { id, account, basket, price, automated, sent_at_ms } => {
                    let result = match check_fresh_order(clock.now(), sent_at_ms) {
                        Ok(()) => trading::host_modify(&inner_mut, &account, &basket, price, automated)
                            .await
                            .map(|()| TradingResp::Unit),
                        Err(e) => Err(e),
                    };
                    let _ = reply_mut.send(TradingOutbound {
                        book_before: false,
                        accounts_before: false,
                        msg: TradingMsg::Reply { id, result },
                    });
                }
                TradingMutation::Link { id, account, baskets, automated, sent_at_ms } => {
                    let result = match check_fresh_order(clock.now(), sent_at_ms) {
                        Ok(()) => trading::host_link(&inner_mut, &account, &baskets, automated)
                            .await
                            .map(|()| TradingResp::Unit),
                        Err(e) => Err(e),
                    };
                    let _ = reply_mut.send(TradingOutbound {
                        book_before: false,
                        accounts_before: false,
                        msg: TradingMsg::Reply { id, result },
                    });
                }
                TradingMutation::CancelAll { id, account, automated, sent_at_ms } => {
                    let result = match check_fresh_order(clock.now(), sent_at_ms) {
                        Ok(()) => trading::host_cancel_all(&inner_mut, &account, automated)
                            .await
                            .map(|()| TradingResp::Unit),
                        Err(e) => Err(e),
                    };
                    let _ = reply_mut.send(TradingOutbound {
                        book_before: false,
                        accounts_before: false,
                        msg: TradingMsg::Reply { id, result },
                    });
                }
                TradingMutation::Flatten { id, account, contract, exchange, automated, sent_at_ms } => {
                    let result = match check_fresh_order(clock.now(), sent_at_ms) {
                        Ok(()) => trading::host_flatten(&inner_mut, &account, &contract, &exchange, automated)
                            .await
                            .map(|()| TradingResp::Unit),
                        Err(e) => Err(e),
                    };
                    let _ = reply_mut.send(TradingOutbound {
                        book_before: false,
                        accounts_before: false,
                        msg: TradingMsg::Reply { id, result },
                    });
                }
            }
        }
    });

    // Single writer task: coalesces book pushes (at most one pending, throttled
    // to >= 25ms, never queued unboundedly) and disconnects stalled peers after
    // `PEER_WRITE_TIMEOUT`.
    let inner_w = inner.clone();
    let dirty_w = book_dirty.clone();
    let writer_task = tokio::spawn(async move {
        let mut last_book_push = Instant::now() - Duration::from_secs(1);
        let mut pending_book = false;
        loop {
            let flush_at = if pending_book {
                Some(tokio::time::Instant::from_std(last_book_push + Duration::from_millis(25)))
            } else {
                None
            };
            tokio::select! {
                biased;
                item = reply_rx.recv() => match item {
                    Some(out) => {
                        if out.accounts_before {
                            let accts = inner_w.accounts.lock().unwrap_or_else(|e| e.into_inner()).clone();
                            if write_frame_timed(&mut writer, &TradingMsg::Accounts(accts), PEER_WRITE_TIMEOUT)
                                .await
                                .is_err()
                            {
                                break;
                            }
                        }
                        if out.book_before {
                            let book = inner_w.book.lock().unwrap_or_else(|e| e.into_inner()).book();
                            last_book_push = Instant::now();
                            pending_book = false;
                            if write_frame_timed(&mut writer, &TradingMsg::Book(book), PEER_WRITE_TIMEOUT)
                                .await
                                .is_err()
                            {
                                break;
                            }
                        }
                        if write_frame_timed(&mut writer, &out.msg, PEER_WRITE_TIMEOUT).await.is_err() {
                            break;
                        }
                    }
                    None => break,
                },
                notice = pulse_rx.recv() => match notice {
                    Some(PeerTradingNotice::Accounts(accts)) => {
                        if write_frame_timed(&mut writer, &TradingMsg::Accounts(accts), PEER_WRITE_TIMEOUT)
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    Some(PeerTradingNotice::Pulse(pulse)) => {
                        if matches!(pulse, Pulse::Back) {
                            let book = inner_w.book.lock().unwrap_or_else(|e| e.into_inner()).book();
                            last_book_push = Instant::now();
                            pending_book = false;
                            if write_frame_timed(&mut writer, &TradingMsg::Book(book), PEER_WRITE_TIMEOUT)
                                .await
                                .is_err()
                            {
                                break;
                            }
                        }
                        if write_frame_timed(&mut writer, &TradingMsg::Pulse(pulse), PEER_WRITE_TIMEOUT)
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    None => break,
                },
                _ = dirty_w.notified(), if !pending_book => {
                    pending_book = true;
                }
                _ = async {
                    match flush_at {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => {
                    pending_book = false;
                    let book = inner_w.book.lock().unwrap_or_else(|e| e.into_inner()).book();
                    last_book_push = Instant::now();
                    if write_frame_timed(&mut writer, &TradingMsg::Book(book), PEER_WRITE_TIMEOUT)
                        .await
                        .is_err()
                    {
                        break;
                    }
                    if write_frame_timed(&mut writer, &TradingMsg::Pulse(Pulse::Moved), PEER_WRITE_TIMEOUT)
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
    });

    while let Ok(req) = read_frame::<TradingReq>(&mut reader).await {
        match req.body {
            TradingReqBody::Attach => {
                let (tx, rx) = oneshot::channel();
                let _ = inner.commands.send(Command::PeerOpenTrading {
                    peer_id,
                    sink: PeerTradingSink {
                        pulses: pulse_tx.clone(),
                        book_dirty: book_dirty.clone(),
                    },
                    reply: tx,
                });
                let result = match rx.await.unwrap_or(Err((Error::Closed, true))) {
                    Ok(()) => {
                        let accounts = inner.accounts.lock().unwrap_or_else(|e| e.into_inner()).clone();
                        let listing = trading::listing(inner.login());
                        Ok(TradingResp::Attached { accounts, listing })
                    }
                    Err((err, _)) => Err(err),
                };
                let book_before = result.is_ok();
                let _ = reply_tx.send(TradingOutbound {
                    book_before,
                    accounts_before: false,
                    msg: TradingMsg::Reply { id: req.id, result },
                });
            }
            TradingReqBody::Clock => {
                let _ = reply_tx.send(TradingOutbound {
                    book_before: false,
                    accounts_before: false,
                    msg: TradingMsg::Reply { id: req.id, result: Ok(TradingResp::Clock(clock.now())) },
                });
            }
            TradingReqBody::Place { order, automated, sent_at_ms } => {
                let _ = mut_tx.send(TradingMutation::Place { id: req.id, order, automated, sent_at_ms });
            }
            TradingReqBody::PlaceBracket { order, targets, stops, automated, sent_at_ms } => {
                let _ = mut_tx.send(TradingMutation::PlaceBracket {
                    id: req.id,
                    order,
                    targets,
                    stops,
                    automated,
                    sent_at_ms,
                });
            }
            TradingReqBody::Cancel { account, basket, automated, sent_at_ms } => {
                let _ = mut_tx.send(TradingMutation::Cancel { id: req.id, account, basket, automated, sent_at_ms });
            }
            TradingReqBody::Modify { account, basket, price, automated, sent_at_ms } => {
                let _ = mut_tx.send(TradingMutation::Modify {
                    id: req.id,
                    account,
                    basket,
                    price,
                    automated,
                    sent_at_ms,
                });
            }
            TradingReqBody::Link { account, baskets, automated, sent_at_ms } => {
                let _ = mut_tx.send(TradingMutation::Link { id: req.id, account, baskets, automated, sent_at_ms });
            }
            TradingReqBody::CancelAll { account, automated, sent_at_ms } => {
                let _ = mut_tx.send(TradingMutation::CancelAll { id: req.id, account, automated, sent_at_ms });
            }
            TradingReqBody::Flatten { account, contract, exchange, automated, sent_at_ms } => {
                let _ = mut_tx.send(TradingMutation::Flatten {
                    id: req.id,
                    account,
                    contract,
                    exchange,
                    automated,
                    sent_at_ms,
                });
            }
            TradingReqBody::Relist => {
                let inner_c = inner.clone();
                let reply_c = reply_tx.clone();
                tokio::spawn(async move {
                    let result = trading::host_relist(&inner_c, Owner::Peer(peer_id))
                        .await
                        .map(|()| TradingResp::Unit);
                    let ok = result.is_ok();
                    let _ = reply_c.send(TradingOutbound {
                        book_before: ok,
                        accounts_before: ok,
                        msg: TradingMsg::Reply { id: req.id, result },
                    });
                });
            }
            TradingReqBody::Refresh => {
                let inner_c = inner.clone();
                let reply_c = reply_tx.clone();
                tokio::spawn(async move {
                    let result = trading::host_refresh(&inner_c).await.map(|()| TradingResp::Unit);
                    let ok = result.is_ok();
                    let _ = reply_c.send(TradingOutbound {
                        book_before: ok,
                        accounts_before: false,
                        msg: TradingMsg::Reply { id: req.id, result },
                    });
                });
            }
            TradingReqBody::History { account, from, to } => {
                let inner_c = inner.clone();
                let reply_c = reply_tx.clone();
                tokio::spawn(async move {
                    let result = trading::host_history(&inner_c, &account, from, to)
                        .await
                        .map(TradingResp::History);
                    let _ = reply_c.send(TradingOutbound {
                        book_before: false,
                        accounts_before: false,
                        msg: TradingMsg::Reply { id: req.id, result },
                    });
                });
            }
            TradingReqBody::Detach => {
                let _ = reply_tx.send(TradingOutbound {
                    book_before: false,
                    accounts_before: false,
                    msg: TradingMsg::Reply { id: req.id, result: Ok(TradingResp::Unit) },
                });
                break;
            }
        }
    }

    // ALWAYS send PeerCloseTrading unconditionally (idempotent) so failed or
    // partial attaches never leak a peer lease in `TradingHalf::peers`.
    let _ = inner.commands.send(Command::PeerCloseTrading { peer_id });
    drop(mut_tx);
    drop(pulse_tx);
    drop(reply_tx);
    let _ = mutation_worker.await;
    let _ = writer_task.await;
}

// ============================================================================
// Remote clients (used by secondary processes)
// ============================================================================

#[cfg(unix)]
async fn dial_socket(path: &Path, system: &str, user: &str, role: StreamRole) -> Result<UnixStream, Error> {
    dial_telling_time(path, system, user, role).await.map(|(stream, _)| stream)
}

/// [`dial_socket`], with what the host said its clock was.
#[cfg(unix)]
async fn dial_telling_time(
    path: &Path,
    system: &str,
    user: &str,
    role: StreamRole,
) -> Result<(UnixStream, Option<i64>), Error> {
    let expected_uid = current_uid();
    let deadline = Instant::now() + CONNECT_WAIT;
    let mut stream = loop {
        match UnixStream::connect(path).await {
            Ok(s) => break s,
            Err(_) if Instant::now() < deadline => {
                tokio::time::sleep(CONNECT_STEP).await;
            }
            Err(err) => {
                return Err(Error::Connection(format!("could not connect to shared Rithmic socket: {err}")));
            }
        }
    };
    // Verify the host process runs as our effective UID before sending anything.
    let cred = stream
        .peer_cred()
        .map_err(|e| Error::Connection(format!("could not verify shared socket owner: {e}")))?;
    if cred.uid() != expected_uid {
        return Err(Error::Refused("shared Rithmic socket belongs to a different user".into()));
    }
    let hello = ClientHello {
        version: PROTO_VERSION,
        system: system.trim().to_string(),
        user: user.trim().to_string(),
        role,
    };
    write_stream_frame(&mut stream, &hello).await?;
    let reply: ServerHello = tokio::time::timeout(Duration::from_secs(5), read_stream_frame(&mut stream))
        .await
        .map_err(|_| Error::Timeout)??;
    match reply {
        ServerHello::Ok { now_ms, .. } => Ok((stream, now_ms)),
        ServerHello::Err(err) => Err(err),
    }
}

/// Remote data plant client communicating with a host process over Unix socket.
#[cfg(unix)]
pub(crate) struct RemoteData {
    sock_path: PathBuf,
    system: String,
    user: String,
    out_tx: mpsc::UnboundedSender<DataReq>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<DataResp, Error>>>>>,
    next_req: AtomicU64,
    abort_tx: Mutex<Option<oneshot::Sender<()>>>,
    reader_abort: Mutex<Option<tokio::task::AbortHandle>>,
}

#[cfg(not(unix))]
pub(crate) struct RemoteData;

#[cfg(unix)]
impl RemoteData {
    pub(crate) async fn connect(
        sock_path: PathBuf,
        system: String,
        user: String,
        far: Option<Far>,
    ) -> Result<(Arc<Self>, Option<Vec<String>>, mpsc::UnboundedReceiver<RemoteDataEvent>), Error> {
        let stream = match dial_socket(&sock_path, &system, &user, StreamRole::Data).await {
            Err(Error::Connection(_)) if let Some(far) = &far => return Err(far.nobody(&system)),
            dialled => dialled?,
        };
        let (mut reader, mut writer) = stream.into_split();
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<DataReq>();
        let (ev_tx, ev_rx) = mpsc::unbounded_channel::<RemoteDataEvent>();
        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<DataResp, Error>>>>> = Arc::default();
        let (abort_tx, mut abort_rx) = oneshot::channel::<()>();

        let writer_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut abort_rx => break,
                    req = out_rx.recv() => match req {
                        Some(req) => {
                            if write_frame(&mut writer, &req).await.is_err() {
                                break;
                            }
                        }
                        None => break,
                    }
                }
            }
        });

        let pending_r = pending.clone();
        let ev_tx_r = ev_tx.clone();
        let reader_handle = tokio::spawn(async move {
            let reason = loop {
                match read_frame::<DataMsg>(&mut reader).await {
                    Ok(DataMsg::Reply { id, result }) => {
                        if let Some(tx) = pending_r.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) {
                            let _ = tx.send(result);
                        }
                    }
                    Ok(DataMsg::WatchEvent { watch_id, live }) => {
                        let _ = ev_tx_r.send(RemoteDataEvent::Watch { watch_id, live });
                    }
                    Ok(DataMsg::Missed) => {
                        let _ = ev_tx_r.send(RemoteDataEvent::Missed);
                    }
                    Ok(DataMsg::Entitlements(ex)) => {
                        let _ = ev_tx_r.send(RemoteDataEvent::Entitlements(ex));
                    }
                    Ok(DataMsg::FrontMonth { root, exchange, contract }) => {
                        let _ = ev_tx_r.send(RemoteDataEvent::FrontMonth { root, exchange, contract });
                    }
                    Ok(DataMsg::PriceLimits { contract, exchange, low, high }) => {
                        let _ = ev_tx_r.send(RemoteDataEvent::PriceLimits { contract, exchange, low, high });
                    }
                    Ok(DataMsg::Reference { contract, exchange, reference }) => {
                        let _ = ev_tx_r.send(RemoteDataEvent::Reference { contract, exchange, reference });
                    }
                    Ok(DataMsg::Up) => {
                        let _ = ev_tx_r.send(RemoteDataEvent::HostUp);
                    }
                    Ok(DataMsg::Down(err)) => {
                        let _ = ev_tx_r.send(RemoteDataEvent::HostDown(err));
                    }
                    Ok(DataMsg::Stopped(err)) => {
                        let _ = ev_tx_r.send(RemoteDataEvent::HostStopped(err));
                    }
                    Err(err) => break err,
                }
            };
            writer_task.abort();
            let waiters: Vec<_> = pending_r.lock().unwrap_or_else(|e| e.into_inner()).drain().collect();
            for (_, tx) in waiters {
                let _ = tx.send(Err(reason.clone()));
            }
            let _ = ev_tx_r.send(RemoteDataEvent::Disconnected(reason));
        });

        let client = Arc::new(RemoteData {
            sock_path,
            system,
            user,
            out_tx,
            pending,
            next_req: AtomicU64::new(1),
            abort_tx: Mutex::new(Some(abort_tx)),
            reader_abort: Mutex::new(Some(reader_handle.abort_handle())),
        });

        match client.call(DataReqBody::Attach).await {
            Ok(DataResp::Attached { entitlements }) => Ok((client, entitlements, ev_rx)),
            Ok(_) => {
                client.abort();
                Err(Error::Connection("unexpected Attach reply".into()))
            }
            Err(err) => {
                client.abort();
                Err(err)
            }
        }
    }

    async fn call(&self, body: DataReqBody) -> Result<DataResp, Error> {
        let id = self.next_req.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tx);
        if self.out_tx.send(DataReq { id, body }).is_err() {
            self.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            return Err(Error::Connection("shared Rithmic data socket closed".into()));
        }
        match tokio::time::timeout(CLIENT_REQUEST, rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(Error::Connection("shared Rithmic data socket closed".into())),
            Err(_) => {
                self.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                Err(Error::Timeout)
            }
        }
    }

    pub(crate) async fn front_month(&self, root: &str, exchange: &str) -> Result<String, Error> {
        match self
            .call(DataReqBody::FrontMonth { root: root.to_string(), exchange: exchange.to_string() })
            .await?
        {
            DataResp::FrontMonth(c) => Ok(c),
            _ => Err(Error::Connection("unexpected FrontMonth reply".into())),
        }
    }

    pub(crate) fn forget_front_month(&self, root: &str, exchange: &str) {
        let id = self.next_req.fetch_add(1, Ordering::Relaxed);
        let _ = self.out_tx.send(DataReq {
            id,
            body: DataReqBody::ForgetFrontMonth { root: root.to_string(), exchange: exchange.to_string() },
        });
    }

    pub(crate) async fn listed(&self, root: &str, exchange: &str) -> Result<Vec<(String, Expiry)>, Error> {
        match self
            .call(DataReqBody::Listed { root: root.to_string(), exchange: exchange.to_string() })
            .await?
        {
            DataResp::Listed(list) => Ok(list),
            _ => Err(Error::Connection("unexpected Listed reply".into())),
        }
    }

    pub(crate) fn watch(&self, watch_id: u64, subject: Subject, exchange: String) {
        let id = self.next_req.fetch_add(1, Ordering::Relaxed);
        let _ = self.out_tx.send(DataReq { id, body: DataReqBody::Watch { watch_id, subject, exchange } });
    }

    pub(crate) fn unwatch(&self, watch_id: u64) {
        let id = self.next_req.fetch_add(1, Ordering::Relaxed);
        let _ = self.out_tx.send(DataReq { id, body: DataReqBody::Unwatch { watch_id } });
    }

    pub(crate) async fn bars(
        &self,
        contract: &str,
        exchange: &str,
        period: Period,
        from: i64,
        to: i64,
    ) -> Result<Vec<Bar>, Error> {
        let mut stream = dial_socket(&self.sock_path, &self.system, &self.user, StreamRole::History).await?;
        write_stream_frame(
            &mut stream,
            &HistoryReq::Bars {
                contract: contract.to_string(),
                exchange: exchange.to_string(),
                period,
                from,
                to,
            },
        )
        .await?;
        let mut out = Vec::new();
        loop {
            let frame = tokio::time::timeout(CLIENT_REPLAY_IDLE, read_stream_frame::<HistoryFrame>(&mut stream))
                .await
                .map_err(|_| Error::Timeout)??;
            match frame {
                HistoryFrame::Bars(chunk) => out.extend(chunk),
                HistoryFrame::Keepalive => continue,
                HistoryFrame::Done => return Ok(out),
                HistoryFrame::Err(err) => return Err(err),
                _ => return Err(Error::Connection("unexpected history frame".into())),
            }
        }
    }

    pub(crate) async fn ladders(
        &self,
        contract: &str,
        exchange: &str,
        from: i64,
        to: i64,
    ) -> Result<Vec<LadderMinute>, Error> {
        let mut stream = dial_socket(&self.sock_path, &self.system, &self.user, StreamRole::History).await?;
        write_stream_frame(
            &mut stream,
            &HistoryReq::Ladders {
                contract: contract.to_string(),
                exchange: exchange.to_string(),
                from,
                to,
            },
        )
        .await?;
        let mut out = Vec::new();
        loop {
            let frame = tokio::time::timeout(CLIENT_REPLAY_IDLE, read_stream_frame::<HistoryFrame>(&mut stream))
                .await
                .map_err(|_| Error::Timeout)??;
            match frame {
                HistoryFrame::Ladders(chunk) => out.extend(chunk),
                HistoryFrame::Keepalive => continue,
                HistoryFrame::Done => return Ok(out),
                HistoryFrame::Err(err) => return Err(err),
                _ => return Err(Error::Connection("unexpected history frame".into())),
            }
        }
    }

    pub(crate) async fn trades(&self, contract: &str, exchange: &str, from: i64, to: i64) -> Result<Vec<Trade>, Error> {
        let mut stream = dial_socket(&self.sock_path, &self.system, &self.user, StreamRole::History).await?;
        write_stream_frame(
            &mut stream,
            &HistoryReq::Trades {
                contract: contract.to_string(),
                exchange: exchange.to_string(),
                from,
                to,
            },
        )
        .await?;
        let mut out = Vec::new();
        loop {
            let frame = tokio::time::timeout(CLIENT_REPLAY_IDLE, read_stream_frame::<HistoryFrame>(&mut stream))
                .await
                .map_err(|_| Error::Timeout)??;
            match frame {
                HistoryFrame::Trades(chunk) => out.extend(chunk),
                HistoryFrame::Keepalive => continue,
                HistoryFrame::Done => return Ok(out),
                HistoryFrame::Err(err) => return Err(err),
                _ => return Err(Error::Connection("unexpected history frame".into())),
            }
        }
    }

    pub(crate) fn abort(&self) {
        if let Some(tx) = self.abort_tx.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.reader_abort.lock().unwrap_or_else(|e| e.into_inner()).take() {
            handle.abort();
        }
    }

    pub(crate) async fn detach(&self) {
        let _ = tokio::time::timeout(Duration::from_secs(1), self.call(DataReqBody::Detach)).await;
        self.abort();
    }
}

/// Ask a host on another computer the time, for as long as `client` is used.
#[cfg(unix)]
async fn keep_time(client: Weak<RemoteTrading>) {
    loop {
        tokio::time::sleep(CLOCK_EVERY).await;
        let Some(client) = client.upgrade() else { return };
        match client.call(TradingReqBody::Clock, CLIENT_REQUEST).await {
            Ok(TradingResp::Clock(host_now)) => client.clock.heard(host_now, boot_now_ms()),
            Err(Error::Connection(_)) => return,
            _ => {}
        }
    }
}

/// Remote trading plant client communicating with a host process over Unix socket.
#[cfg(unix)]
pub(crate) struct RemoteTrading {
    clock: HostClock,
    far: Option<Far>,
    out_tx: mpsc::UnboundedSender<TradingReq>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<TradingResp, Error>>>>>,
    next_req: AtomicU64,
    abort_tx: Mutex<Option<oneshot::Sender<()>>>,
    reader_abort: Mutex<Option<tokio::task::AbortHandle>>,
}

#[cfg(not(unix))]
pub(crate) struct RemoteTrading;

#[cfg(unix)]
impl RemoteTrading {
    pub(crate) async fn connect(
        sock_path: PathBuf,
        system: String,
        user: String,
        local_book: Arc<Mutex<trading::State>>,
        local_accounts: Arc<Mutex<Vec<Account>>>,
        far: Option<Far>,
    ) -> Result<(Arc<Self>, Vec<Account>, Option<Listing>, mpsc::UnboundedReceiver<RemoteTradingEvent>), Error> {
        let (stream, host_now) = match dial_telling_time(&sock_path, &system, &user, StreamRole::Trading).await {
            Err(Error::Connection(_)) if let Some(far) = &far => return Err(far.nobody(&system)),
            dialled => dialled?,
        };
        let clock = HostClock::new(far.is_some());
        match (&far, host_now) {
            (_, Some(host_now)) => clock.heard(host_now, boot_now_ms()),
            // Its orders could not be told late from fresh.
            (Some(far), None) => {
                return Err(Error::Refused(format!("the program signed in on {} is too old for this: update it", far.name())));
            }
            (None, None) => {}
        }
        let (mut reader, mut writer) = stream.into_split();
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<TradingReq>();
        let (ev_tx, ev_rx) = mpsc::unbounded_channel::<RemoteTradingEvent>();
        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<TradingResp, Error>>>>> = Arc::default();
        let (abort_tx, mut abort_rx) = oneshot::channel::<()>();

        let writer_task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut abort_rx => break,
                    req = out_rx.recv() => match req {
                        Some(req) => {
                            if write_frame(&mut writer, &req).await.is_err() {
                                break;
                            }
                        }
                        None => break,
                    }
                }
            }
        });

        let pending_r = pending.clone();
        let ev_tx_r = ev_tx.clone();
        let reader_handle = tokio::spawn(async move {
            let reason = loop {
                match read_frame::<TradingMsg>(&mut reader).await {
                    Ok(TradingMsg::Book(book)) => {
                        // Applied immediately on the reader task BEFORE any subsequent
                        // Reply frame is delivered so callers see read-your-own-writes!
                        local_book.lock().unwrap_or_else(|e| e.into_inner()).replace_book(book);
                    }
                    Ok(TradingMsg::Accounts(accts)) => {
                        *local_accounts.lock().unwrap_or_else(|e| e.into_inner()) = accts;
                    }
                    Ok(TradingMsg::Listing(listing)) => {
                        let _ = ev_tx_r.send(RemoteTradingEvent::Listing(listing));
                    }
                    Ok(TradingMsg::Pulse(pulse)) => {
                        let _ = ev_tx_r.send(RemoteTradingEvent::Pulse(pulse));
                    }
                    Ok(TradingMsg::Reply { id, result }) => {
                        if let Some(tx) = pending_r.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) {
                            let _ = tx.send(result);
                        }
                    }
                    Err(err) => break err,
                }
            };
            writer_task.abort();
            let waiters: Vec<_> = pending_r.lock().unwrap_or_else(|e| e.into_inner()).drain().collect();
            for (_, tx) in waiters {
                let _ = tx.send(Err(reason.clone()));
            }
            let _ = ev_tx_r.send(RemoteTradingEvent::Disconnected(reason));
        });

        let client = Arc::new(RemoteTrading {
            clock,
            far: far.clone(),
            out_tx,
            pending,
            next_req: AtomicU64::new(1),
            abort_tx: Mutex::new(Some(abort_tx)),
            reader_abort: Mutex::new(Some(reader_handle.abort_handle())),
        });

        match client.call(TradingReqBody::Attach, CLIENT_REQUEST).await {
            Ok(TradingResp::Attached { accounts, listing }) => {
                if far.is_some() {
                    tokio::spawn(keep_time(Arc::downgrade(&client)));
                }
                Ok((client, accounts, listing, ev_rx))
            }
            Ok(_) => {
                client.abort();
                Err(Error::Connection("unexpected Attach reply".into()))
            }
            Err(err) => {
                client.abort();
                Err(err)
            }
        }
    }

    async fn call(&self, body: TradingReqBody, timeout: Duration) -> Result<TradingResp, Error> {
        let id = self.next_req.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tx);
        if self.out_tx.send(TradingReq { id, body }).is_err() {
            self.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            return Err(Error::Connection("shared Rithmic trading socket closed".into()));
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(res)) => res,
            Ok(Err(_)) => Err(Error::Connection("shared Rithmic trading socket closed".into())),
            Err(_) => {
                self.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                Err(Error::Timeout)
            }
        }
    }

    /// When an order going now is sent, by the host's clock. Refused unless
    /// the way there answers: the host turns away one that is seconds old,
    /// and one held up for less would still go late.
    ///
    /// And watched from here on: there soon, or never.
    async fn stamp(&self) -> Result<i64, Error> {
        if let Some(Far::Tunnel(tunnel)) = &self.far {
            let tunnel: &'static tunnel::Tunnel = tunnel;
            if !tokio::task::spawn_blocking(|| tunnel.alive()).await.unwrap_or(false) {
                return Err(silent());
            }
            let at = self.clock.stamp(boot_now_ms())?;
            tunnel.watch();
            return Ok(at);
        }
        self.clock.stamp(boot_now_ms())
    }

    pub(crate) async fn place(&self, order: &Order, automated: bool) -> Result<String, Error> {
        match self
            .call(
                TradingReqBody::Place {
                    order: order.clone(),
                    automated,
                    sent_at_ms: self.stamp().await?,
                },
                CLIENT_REQUEST,
            )
            .await?
        {
            TradingResp::Basket(id) => Ok(id),
            _ => Err(Error::Connection("unexpected Place reply".into())),
        }
    }

    pub(crate) async fn place_bracket(
        &self,
        order: &Order,
        targets: &[(u32, u32)],
        stops: &[(u32, u32)],
        automated: bool,
    ) -> Result<String, Error> {
        match self
            .call(
                TradingReqBody::PlaceBracket {
                    order: order.clone(),
                    targets: targets.to_vec(),
                    stops: stops.to_vec(),
                    automated,
                    sent_at_ms: self.stamp().await?,
                },
                CLIENT_REQUEST,
            )
            .await?
        {
            TradingResp::Basket(id) => Ok(id),
            _ => Err(Error::Connection("unexpected PlaceBracket reply".into())),
        }
    }

    pub(crate) async fn cancel(&self, account: &str, basket: &str, automated: bool) -> Result<(), Error> {
        self.call(
            TradingReqBody::Cancel {
                account: account.to_string(),
                basket: basket.to_string(),
                automated,
                sent_at_ms: self.stamp().await?,
            },
            CLIENT_REQUEST,
        )
        .await
        .map(|_| ())
    }

    pub(crate) async fn modify(&self, account: &str, basket: &str, price: f64, automated: bool) -> Result<(), Error> {
        self.call(
            TradingReqBody::Modify {
                account: account.to_string(),
                basket: basket.to_string(),
                price,
                automated,
                sent_at_ms: self.stamp().await?,
            },
            CLIENT_REQUEST,
        )
        .await
        .map(|_| ())
    }

    pub(crate) async fn link(&self, account: &str, baskets: &[String], automated: bool) -> Result<(), Error> {
        self.call(
            TradingReqBody::Link {
                account: account.to_string(),
                baskets: baskets.to_vec(),
                automated,
                sent_at_ms: self.stamp().await?,
            },
            CLIENT_REQUEST,
        )
        .await
        .map(|_| ())
    }

    pub(crate) async fn cancel_all(&self, account: &str, automated: bool) -> Result<(), Error> {
        self.call(
            TradingReqBody::CancelAll {
                account: account.to_string(),
                automated,
                sent_at_ms: self.stamp().await?,
            },
            CLIENT_REQUEST,
        )
        .await
        .map(|_| ())
    }

    pub(crate) async fn flatten(
        &self,
        account: &str,
        contract: &str,
        exchange: &str,
        automated: bool,
    ) -> Result<(), Error> {
        self.call(
            TradingReqBody::Flatten {
                account: account.to_string(),
                contract: contract.to_string(),
                exchange: exchange.to_string(),
                automated,
                sent_at_ms: self.stamp().await?,
            },
            CLIENT_REQUEST,
        )
        .await
        .map(|_| ())
    }

    pub(crate) async fn relist(&self) -> Result<(), Error> {
        self.call(TradingReqBody::Relist, CLIENT_SLOW_REQUEST).await.map(|_| ())
    }

    pub(crate) async fn refresh(&self) -> Result<(), Error> {
        self.call(TradingReqBody::Refresh, CLIENT_SLOW_REQUEST).await.map(|_| ())
    }

    pub(crate) async fn history(&self, account: &str, from: i64, to: i64) -> Result<Vec<WorkingOrder>, Error> {
        match self
            .call(TradingReqBody::History { account: account.to_string(), from, to }, CLIENT_REQUEST)
            .await?
        {
            TradingResp::History(orders) => Ok(orders),
            _ => Err(Error::Connection("unexpected History reply".into())),
        }
    }

    pub(crate) fn abort(&self) {
        if let Some(tx) = self.abort_tx.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.reader_abort.lock().unwrap_or_else(|e| e.into_inner()).take() {
            handle.abort();
        }
    }

    pub(crate) async fn detach(&self) {
        let _ = tokio::time::timeout(Duration::from_secs(1), self.call(TradingReqBody::Detach, Duration::from_secs(1)))
            .await;
        self.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_hash_is_deterministic_and_separates_fields() {
        let a = identity_hash("Tradeify Chicago", "jorge");
        assert_eq!(a.len(), 16);
        assert_eq!(a, identity_hash("  Tradeify Chicago  ", " jorge "));
        assert_ne!(identity_hash("a", "bc"), identity_hash("ab", "c"));
    }

    #[cfg(unix)]
    #[test]
    fn stale_and_future_orders_are_rejected_and_fresh_orders_pass() {
        let now = boot_now_ms();
        assert!(check_fresh_order(now, now).is_ok());
        assert!(check_fresh_order(now, now - 2_000).is_ok());
        // Stale orders return Rejected (definitely not sent), never Timeout.
        assert!(matches!(check_fresh_order(now, now - ORDER_FRESH_MS - 1), Err(Error::Rejected(_))));
        // Future timestamps (clock tamper / bogus frame) are also rejected.
        assert!(matches!(check_fresh_order(now, now + 1_000), Err(Error::Rejected(_))));
        // Freshness deadline + Rithmic REQUEST (15s) must stay strictly below CLIENT_REQUEST.
        assert!((ORDER_FRESH_MS as u64) + 15_000 < CLIENT_REQUEST.as_millis() as u64);
    }

    #[test]
    fn trading_wire_requests_require_explicit_automated_flag() {
        // Missing `automated` must fail deserialization (CME Rule 576: no silent default).
        let missing = r#"{"Cancel":{"account":"A1","basket":"B1","sent_at_ms":1000}}"#;
        assert!(serde_json::from_str::<TradingReqBody>(missing).is_err());

        let present = r#"{"Cancel":{"account":"A1","basket":"B1","automated":true,"sent_at_ms":1000}}"#;
        assert!(matches!(
            serde_json::from_str::<TradingReqBody>(present),
            Ok(TradingReqBody::Cancel { automated: true, .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn symlink_and_world_writable_socket_dirs_are_refused() {
        let base = std::env::temp_dir().join(format!("rithmic-safe-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let real = base.join("real");
        std::fs::create_dir_all(&real).unwrap();
        let link = base.join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(ensure_safe_dir(&ShareDir::of(link, false)).is_err());

        let wide = base.join("wide");
        std::fs::create_dir_all(&wide).unwrap();
        std::fs::set_permissions(&wide, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert!(ensure_safe_dir(&ShareDir::of(wide, false)).is_err());

        let _ = std::fs::remove_dir_all(&base);
    }

    /// Never newer than it is, whatever the two clocks say and however long
    /// the answers take.
    #[test]
    fn an_order_for_another_computer_is_never_stamped_newer_than_it_is() {
        // Started two days before this one, or a month after.
        for ahead in [2 * 86_400_000, -30 * 86_400_000] {
            let clock = HostClock::new(true);
            assert!(matches!(clock.stamp(1_000), Err(Error::Rejected(_))), "nothing heard yet");
            for (now, late) in [(10_000, 900), (25_000, 40), (40_000, 3_000)] {
                clock.heard(now + ahead - late, now);
            }
            // Sent now and there 100ms later: 140ms old, by the best answer.
            let sent = clock.stamp(41_000).unwrap();
            let there = 41_100 + ahead;
            assert_eq!(there - sent, 140);
            assert!(check_fresh_order(there, sent).is_ok());
            assert!(check_fresh_order(there + ORDER_FRESH_MS, sent).is_err(), "held up on the way");
            assert!(matches!(clock.stamp(40_000 + CLOCK_GOOD_MS + 1), Err(Error::Rejected(_))), "not heard from since");
        }
        assert_eq!(HostClock::new(false).stamp(7).unwrap(), 7, "a host here has this clock");
    }

    /// A host from before clocks were told still serves its own machine.
    #[test]
    fn a_hello_without_the_time_is_still_a_hello() {
        let old: ServerHello = serde_json::from_str(r#"{"Ok":{"peer_id":3}}"#).unwrap();
        assert!(matches!(old, ServerHello::Ok { peer_id: 3, now_ms: None }));
    }
}
