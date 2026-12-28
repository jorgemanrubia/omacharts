//! Trading through another computer: one ssh connection to it, which every
//! broker connection meant for this computer goes through instead.
//!
//! **ssh does the securing.** Who may connect, and what is encrypted, is the
//! person's own ssh configuration and keys. The host key has to be known
//! already, and nothing is ever asked: a key with a passphrase comes from
//! the agent.
//!
//! **Nothing listens on a port.** This end of each tunnel is a Unix socket
//! only its owner can open, in a directory only its owner can read. A port
//! would be open to every program and person on this computer.
//!
//! **Nothing arrives late.** [`Tunnel::alive`] asks the other end to answer
//! now, for whoever is about to send an order; and [`Tunnel::watch`], once it
//! is sent, ends the link unless the other end answers again, dropping
//! whatever had not left. See [`grip`].
//!
//! **It ends with the process.** ssh runs `cat` at the other end, reading
//! from this process, so it ends however this one does.
//!
//! Nothing connects until something is asked for.

#[cfg(feature = "desk")]
pub mod desk;
mod grip;
mod settle;
mod stream;

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::net::{IpAddr, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use grip::Grip;
pub use settle::{hold, is_settled, never, settle, settled};
pub use stream::Stream;

/// How long a connection may take to be made, its keys and all.
const CONNECT: Duration = Duration::from_secs(15);
/// How long ssh may take to open one more way through a connection it has.
const FORWARD: Duration = Duration::from_secs(5);
/// How long the other end has to answer that it is there.
const ANSWER: Duration = Duration::from_secs(2);
/// An answer to a question put this recently still counts.
const FRESH: Duration = Duration::from_millis(500);
/// How long to leave a computer that could not be reached alone, doubling.
/// ssh servers shut out an address that keeps failing.
const REST: Duration = Duration::from_secs(1);
const REST_CAP: Duration = Duration::from_secs(30);

/// What the other end runs: says where its programs share their Rithmic
/// sockets, then says back whatever it is told.
const FAR: &str = "sh -c 'echo \"omacharts ${OMACHARTS_RITHMIC_SOCKET_DIR:-${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/omacharts}\"; exec cat'";
const HELLO: &str = "omacharts ";

static THROUGH: OnceLock<Tunnel> = OnceLock::new();

/// Go through `host` for as long as this process lives. Connects to nothing
/// yet. Refused when `host` could not be a computer's name, or when another
/// was chosen before.
pub fn go_through(host: &str) -> Result<(), String> {
    adopt(Tunnel::new(checked(host)?, Ssh::default()))
}

/// [`go_through`], by a tunnel already made.
pub fn adopt(tunnel: Tunnel) -> Result<(), String> {
    let host = tunnel.host.clone();
    let through = THROUGH.get_or_init(|| tunnel);
    match through.host == host {
        true => Ok(()),
        false => Err(format!("already trading through {}", through.host)),
    }
}

/// The computer this process goes through, if it goes through one.
pub fn through() -> Option<&'static Tunnel> {
    THROUGH.get()
}

/// The tunnel a connection to `host` goes by: none when there is none, or
/// when `host` is not this computer. May look the name up: not on the thread
/// that draws.
pub fn to(host: &str) -> Option<&'static Tunnel> {
    through().filter(|_| {
        if is_here(host) {
            return true;
        }
        let here = (host.trim(), 0u16).to_socket_addrs().is_ok_and(|mut found| found.any(|found| is_own(found.ip())));
        if here {
            lock(&NAMES).push(host.to_string());
        }
        here
    })
}

/// The names that have turned out to be this computer's.
static NAMES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Where a connection to `host` and `port` really goes, in words.
pub fn place(host: &str, port: u16) -> String {
    match through().filter(|_| is_here(host)) {
        Some(tunnel) => format!("{}, port {port}", tunnel.host),
        None => format!("{host}:{port}"),
    }
}

/// What became of closing a position, its orders cancelled first: `over` of
/// the `sent` are known not to be working, and the closing order was
/// `placed` and not answered, or was not taken. Only what is certain: who is
/// told their stops are gone would put in others, and who is told the
/// position is open, when a stop closed it, would turn it around.
pub fn half_closed(sent: usize, over: usize, placed: bool, why: &str) -> String {
    let orders = match over >= sent {
        true => "the orders on it are no longer working",
        false => "the orders on it may or may not have been cancelled",
    };
    let closing = match placed {
        true => "the order to close it may or may not have gone through",
        false => "the order to close it did not go through",
    };
    format!("{orders}, and {closing}: check the position. {}", why.trim_end_matches(": nothing was sent"))
}

/// Is `host` this computer, by any of its names and addresses? Without
/// looking a name up: one [`to`] has is known.
pub fn is_here(host: &str) -> bool {
    let named = host.trim();
    let host = named.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.');
    if let Ok(address) = host.parse::<IpAddr>() {
        return is_own(address);
    }
    let own = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    host.eq_ignore_ascii_case("localhost") || host.eq_ignore_ascii_case(own.trim()) || lock(&NAMES).iter().any(|known| known.trim() == named)
}

/// Loopback, no address in particular, or one of this computer's own, which
/// are the ones it can take a socket on.
fn is_own(address: IpAddr) -> bool {
    let address = address.to_canonical();
    address.is_loopback() || address.is_unspecified() || UdpSocket::bind((address, 0)).is_ok()
}

/// `host` as ssh is given it: a name, an address or `user@name`. One that
/// starts with a dash would be read as an option.
pub fn checked(host: &str) -> Result<&str, String> {
    let host = host.trim();
    let fine = |c: char| c.is_alphanumeric() || "@._-:%[]".contains(c);
    match !host.is_empty() && !host.starts_with('-') && host.chars().all(fine) {
        true => Ok(host),
        false => Err(format!("{host:?} is not a computer's name")),
    }
}

/// How ssh is run.
#[derive(Clone, Debug)]
pub struct Ssh {
    pub program: OsString,
    /// Read in place of the person's own configuration.
    pub config: Option<PathBuf>,
}

impl Default for Ssh {
    fn default() -> Ssh {
        Ssh { program: "ssh".into(), config: None }
    }
}

impl Ssh {
    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        if let Some(config) = &self.config {
            command.arg("-F").arg(config);
        }
        command
    }
}

/// How the connection stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Nothing has asked for it yet.
    Idle,
    Connecting,
    Up,
    /// Why there is none.
    Down(String),
}

type Listener = Box<dyn Fn() + Send + Sync>;

pub struct Tunnel {
    host: String,
    ssh: Ssh,
    /// Held while connecting, so that everything asking at once shares one.
    link: Mutex<Option<Link>>,
    resting: Mutex<Option<Resting>>,
    /// The link's own, for asking whether it answers while [`Tunnel::link`]
    /// is held.
    echo: Mutex<Option<Arc<Echo>>>,
    closed: AtomicBool,
    standing: Arc<Watched>,
}

struct Watched {
    now: Mutex<Standing>,
    listener: OnceLock<Listener>,
}

impl Watched {
    fn set(&self, standing: Standing) {
        let changed = std::mem::replace(&mut *lock(&self.now), standing.clone()) != standing;
        if changed && let Some(listener) = self.listener.get() {
            listener();
        }
    }
}

struct Resting {
    until: Instant,
    last: Duration,
    why: String,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl std::fmt::Debug for Tunnel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tunnel({})", self.host)
    }
}

impl Tunnel {
    pub fn new(host: &str, ssh: Ssh) -> Tunnel {
        Tunnel {
            host: host.to_string(),
            ssh,
            link: Mutex::new(None),
            resting: Mutex::new(None),
            echo: Mutex::new(None),
            closed: AtomicBool::new(false),
            standing: Arc::new(Watched { now: Mutex::new(Standing::Idle), listener: OnceLock::new() }),
        }
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn standing(&self) -> Standing {
        lock(&self.standing.now).clone()
    }

    /// Call `listener`, from any thread, whenever [`Tunnel::standing`]
    /// changes. The first one given is the only one.
    pub fn on_change(&self, listener: impl Fn() + Send + Sync + 'static) {
        let _ = self.standing.listener.set(Box::new(listener));
    }

    /// Connect to `port` on the other computer itself. Blocks while ssh
    /// connects. That nothing listens there shows as the stream ending.
    pub fn dial(&self, port: u16) -> Result<Stream, String> {
        let path = self.way(|_| Ok(format!("127.0.0.1:{port}")))?;
        let stream = std::os::unix::net::UnixStream::connect(&path).map_err(|error| format!("{}: {error}", self.host))?;
        Ok(Stream::Through(stream))
    }

    /// A socket here for the socket called `name` in the directory the other
    /// computer's programs share their Rithmic logins in. Blocks while ssh
    /// connects.
    pub fn shared(&self, name: &str) -> Result<PathBuf, String> {
        self.way(|directory| match Path::new(directory).is_absolute() && !directory.contains(':') {
            true => Ok(format!("{directory}/{name}")),
            false => Err(format!("{} does not share its Rithmic logins", self.host)),
        })
    }

    /// Does the other end answer, now? Asked before sending what must not
    /// arrive late: written to a link that has stalled, it would wait there
    /// and go whenever the link came back.
    pub fn alive(&self) -> bool {
        let Some(echo) = lock(&self.echo).clone() else { return false };
        echo.answers()
    }

    /// Called once something has been sent that must not arrive late. Unless
    /// the other end answers within [`ANSWER`], which it cannot before it has
    /// what was sent, the link is ended and what is still here is dropped.
    /// Does not wait for it.
    pub fn watch(&self) {
        let Some(echo) = lock(&self.echo).clone() else { return };
        let watching = echo.clone();
        let watch = move || {
            if !watching.asked() {
                watching.end();
            }
        };
        if std::thread::Builder::new().name("tunnel watch".into()).spawn(watch).is_err() {
            echo.end();
        }
    }

    /// Connect now, if it is not. Blocks while ssh does.
    pub fn reach(&self) -> Result<(), String> {
        self.linked(&mut lock(&self.link)).map(|_| ())
    }

    /// Stay connected from here on, whether or not anything asks to go
    /// through: made again whenever it is lost.
    pub fn keep(&'static self) {
        let keeping = std::thread::Builder::new().name("tunnel keeper".into());
        let _ = keeping.spawn(move || {
            while !self.closed.load(Ordering::Acquire) {
                let _ = self.reach();
                std::thread::sleep(Duration::from_secs(1));
            }
        });
    }

    /// End the connection, and everything going through it, for good. One
    /// still being made is left to end with this process.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        lock(&self.echo).take();
        match self.link.try_lock() {
            Ok(mut link) => *link = None,
            Err(_) => clear(std::process::id()),
        }
        self.standing.set(Standing::Idle);
    }

    /// The connection, made if there is none.
    fn linked<'a>(&self, held: &'a mut Option<Link>) -> Result<&'a mut Link, String> {
        if self.closed.load(Ordering::Acquire) {
            return Err(format!("the connection to {} was closed", self.host));
        }
        if held.as_mut().is_some_and(|link| link.is_over()) {
            *held = None;
        }
        if held.is_none() {
            let link = self.connect()?;
            *lock(&self.echo) = Some(link.echo.clone());
            *held = Some(link);
        }
        held.as_mut().ok_or_else(|| format!("{} cannot be reached", self.host))
    }

    /// The socket here that leads to what `target` names, given where the
    /// other end shares its sockets.
    fn way(&self, target: impl Fn(&str) -> Result<String, String>) -> Result<PathBuf, String> {
        let mut held = lock(&self.link);
        let link = self.linked(&mut held)?;
        let target = target(&link.shares)?;
        if let Some(path) = link.ways.get(&target) {
            return Ok(path.clone());
        }
        let path = link.home.0.join(format!("{}", link.ways.len()));
        let mut mapping = path.clone().into_os_string();
        mapping.push(":");
        mapping.push(&target);
        // It speaks to the ssh already running and to no computer, so it
        // reads no configuration: forwards there would be asked for too.
        let mut command = Command::new(&self.ssh.program);
        command.args(["-F", "none", "-S"]).arg(link.home.control()).args(["-O", "forward", "-L"]).arg(mapping).arg("--").arg(&self.host);
        finish(command, FORWARD).map_err(|why| format!("{}: {why}", self.host))?;
        link.ways.insert(target, path.clone());
        Ok(path)
    }

    fn connect(&self) -> Result<Link, String> {
        if let Some(resting) = lock(&self.resting).as_ref()
            && Instant::now() < resting.until
        {
            return Err(resting.why.clone());
        }
        self.standing.set(Standing::Connecting);
        match self.start() {
            Ok(link) => {
                *lock(&self.resting) = None;
                self.standing.set(Standing::Up);
                // It may have ended already, before anybody was told it is up.
                if link.echo.is_over() {
                    self.standing.set(Standing::Down(lost(&self.host)));
                }
                Ok(link)
            }
            Err(why) => {
                let mut resting = lock(&self.resting);
                let last = resting.as_ref().map_or(REST, |before| (before.last * 2).min(REST_CAP));
                *resting = Some(Resting { until: Instant::now() + last, last, why: why.clone() });
                drop(resting);
                self.standing.set(Standing::Down(why.clone()));
                Err(why)
            }
        }
    }

    fn start(&self) -> Result<Link, String> {
        let home = Home::new()?;
        let mut command = self.ssh.command();
        command.args(["-T", "-a", "-x", "-M", "-S"]).arg(home.control());
        for option in [
            // Never a question: there is nobody at a terminal to answer it.
            "BatchMode=yes",
            // Only a computer whose key is known, and has not changed.
            "StrictHostKeyChecking=yes",
            "ConnectTimeout=10",
            "ServerAliveInterval=3",
            "ServerAliveCountMax=3",
            "ControlPersist=no",
            // The person's own forwards for this host are for their
            // terminals, and may be taken by one.
            "ClearAllForwardings=yes",
            "StreamLocalBindMask=0177",
            "StreamLocalBindUnlink=yes",
            "PermitLocalCommand=no",
            "RemoteCommand=none",
            "SessionType=default",
            "StdinNull=no",
            "ForkAfterAuthentication=no",
            "LogLevel=ERROR",
        ] {
            command.arg("-o").arg(option);
        }
        command.arg("--").arg(&self.host).arg(FAR);
        // Its own process group, so Ctrl+C in the terminal the app was
        // started from is for the app to act on.
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // And no terminal or dialog for it, or a jump host's ssh, to ask in.
        command.env("SSH_ASKPASS_REQUIRE", "never");
        // SAFETY: setsid is safe to call between fork and exec.
        unsafe {
            command.pre_exec(|| {
                setsid();
                Ok(())
            })
        };
        let mut child = command.spawn().map_err(|error| format!("ssh could not be started: {error}"))?;
        let (input, output, errors) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let echo = Arc::new(Echo { input: Mutex::new(input), heard: Mutex::default(), changed: Condvar::new(), grip: OnceLock::new() });
        // Ends ssh on every way out from here.
        let mut link = Link { child, echo: echo.clone(), shares: String::new(), ways: HashMap::new(), home };

        let said = Arc::new(Mutex::new(String::new()));
        let complaints = {
            let said = said.clone();
            std::thread::spawn(move || {
                for line in errors.into_iter().flat_map(|errors| BufReader::new(errors).lines().map_while(Result::ok)) {
                    let mut said = lock(&said);
                    if said.len() < 4096 {
                        said.push_str(line.trim());
                        said.push('\n');
                    }
                }
            })
        };
        let (reading, standing, host) = (echo.clone(), self.standing.clone(), self.host.clone());
        std::thread::Builder::new()
            .name("tunnel".into())
            .spawn(move || {
                reading.listen(output.into_iter().flat_map(|output| BufReader::new(output).lines().map_while(Result::ok)));
                // Not over what a newer connection, or the reason there is
                // none, says.
                if *lock(&standing.now) == Standing::Up {
                    standing.set(Standing::Down(lost(&host)));
                }
            })
            .map_err(|error| error.to_string())?;

        match echo.hello(Instant::now() + CONNECT) {
            Some(shares) => {
                link.shares = shares;
                let grip = Grip::of(link.child.id()).map_err(|why| format!("{}: {why}", self.host))?;
                let _ = echo.grip.set(grip);
                Ok(link)
            }
            None if link.is_over() => {
                let _ = link.child.wait();
                let _ = complaints.join();
                Err(explained(&self.host, &lock(&said)))
            }
            None => Err(format!("{} does not answer", self.host)),
        }
    }
}

unsafe extern "C" {
    fn setsid() -> i32;
}

fn lost(host: &str) -> String {
    format!("the connection to {host} was lost")
}

/// ssh's reason, with what to do about the ones that need somebody.
fn explained(host: &str, said: &str) -> String {
    let last = said.lines().rfind(|line| !line.is_empty()).unwrap_or_default();
    match said {
        _ if said.contains("Host key verification failed") => {
            format!("{host} is not a computer ssh knows, or its key has changed. Check it with `ssh {host}` in a terminal")
        }
        _ if said.contains("Permission denied") => {
            format!("{host} refused your ssh key. A key with a passphrase has to be in your ssh agent: `ssh-add`")
        }
        _ if last.is_empty() => format!("{host} ended the connection"),
        _ => format!("{host}: {}", last.trim_start_matches("ssh: ")),
    }
}

/// Run `command` to its end, for `limit` at most. What it complained of when
/// it fails.
fn finish(mut command: Command, limit: Duration) -> Result<(), String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|error| format!("ssh could not be started: {error}"))?;
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => {
                let mut said = String::new();
                let _ = child.stderr.take().map(|errors| errors.take(4096).read_to_string(&mut said));
                return Err(said.trim().to_string());
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("ssh does not answer".into());
            }
        }
    }
}

/// A running ssh. Dropping it ends it.
struct Link {
    child: Child,
    echo: Arc<Echo>,
    /// The directory the other end's programs share their logins in.
    shares: String,
    /// The sockets here, by what each leads to there.
    ways: HashMap<String, PathBuf>,
    /// Last, so that it is removed once ssh has gone.
    home: Home,
}

impl Link {
    fn is_over(&mut self) -> bool {
        self.echo.is_over() || !matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.echo.end();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What is said through the connection itself: a line each way.
struct Echo {
    input: Mutex<Option<ChildStdin>>,
    heard: Mutex<Heard>,
    changed: Condvar,
    /// Once connected.
    grip: OnceLock<Grip>,
}

#[derive(Default)]
struct Heard {
    hello: Option<String>,
    asked: u64,
    /// The last question answered, and when it was put.
    answered: u64,
    fresh: Option<Instant>,
    over: bool,
}

impl Echo {
    fn listen(&self, lines: impl Iterator<Item = String>) {
        for line in lines {
            let mut heard = lock(&self.heard);
            // A shell's own greeting may come before, and is neither.
            if let Some(at) = line.find(HELLO).filter(|_| heard.hello.is_none()) {
                heard.hello = Some(line[at + HELLO.len()..].trim().to_string());
            } else if let Ok(number) = line.trim().parse::<u64>() {
                heard.answered = heard.answered.max(number);
            }
            self.changed.notify_all();
        }
        lock(&self.heard).over = true;
        self.changed.notify_all();
    }

    fn is_over(&self) -> bool {
        lock(&self.heard).over
    }

    fn hello(&self, deadline: Instant) -> Option<String> {
        self.wait(deadline, |heard| heard.hello.clone())
    }

    /// End ssh, dropping what it had not sent.
    fn end(&self) {
        if let Some(grip) = self.grip.get() {
            grip.end();
        }
        // Not waited for: something may be stuck writing to it.
        if let Ok(mut input) = self.input.try_lock() {
            input.take();
        }
    }

    fn answers(&self) -> bool {
        let known = {
            let heard = lock(&self.heard);
            !heard.over && heard.fresh.is_some_and(|put| put.elapsed() < FRESH)
        };
        known || self.asked()
    }

    /// Ask, and wait for the answer to this very question.
    fn asked(&self) -> bool {
        let (number, put) = {
            let mut heard = lock(&self.heard);
            if heard.over {
                return false;
            }
            heard.asked += 1;
            (heard.asked, Instant::now())
        };
        let sent = lock(&self.input).as_mut().is_some_and(|input| writeln!(input, "{number}").and_then(|()| input.flush()).is_ok());
        let answered = sent && self.wait(put + ANSWER, |heard| (heard.answered >= number).then_some(())).is_some();
        if answered {
            let mut heard = lock(&self.heard);
            heard.fresh = heard.fresh.max(Some(put));
        }
        answered
    }

    fn wait<T>(&self, deadline: Instant, found: impl Fn(&Heard) -> Option<T>) -> Option<T> {
        let mut heard = lock(&self.heard);
        loop {
            if let Some(found) = found(&heard) {
                return Some(found);
            }
            let left = deadline.checked_duration_since(Instant::now()).filter(|_| !heard.over)?;
            heard = self.changed.wait_timeout(heard, left).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
        }
    }
}

/// The directory of one connection's sockets, its owner's alone. Removed
/// with it.
struct Home(PathBuf);

impl Home {
    fn new() -> Result<Home, String> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()).ok_or("XDG_RUNTIME_DIR is not set")?;
        let kept = Path::new(&runtime).join("omacharts");
        let private = |dir: &Path| std::fs::DirBuilder::new().mode(0o700).create(dir);
        match private(&kept) {
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => return Err(format!("{}: {error}", kept.display())),
            _ => sweep(&kept),
        }
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let own = kept.join(format!("ssh-{}-{count}", std::process::id()));
        private(&own).map_err(|error| format!("{}: {error}", own.display()))?;
        Ok(Home(own))
    }

    fn control(&self) -> PathBuf {
        self.0.join("ssh")
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Remove what is left of process `pid`'s connections.
fn clear(pid: u32) {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default();
    for entry in std::fs::read_dir(Path::new(&runtime).join("omacharts")).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(&format!("ssh-{pid}-")) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Remove what processes that are gone left behind.
fn sweep(kept: &Path) {
    let gone = |name: &OsStr| {
        let pid = name.to_str()?.strip_prefix("ssh-")?.split('-').next()?.parse::<u32>().ok()?;
        Some(pid != std::process::id() && !Path::new(&format!("/proc/{pid}")).exists())
    };
    for entry in std::fs::read_dir(kept).into_iter().flatten().flatten() {
        if gone(&entry.file_name()) == Some(true) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_computer_goes_by_several_names() {
        for here in ["localhost", "LOCALHOST", "127.0.0.1", "127.0.1.1", "::1", "[::1]", " 127.0.0.1 ", "localhost.", "0.0.0.0", "::", "::ffff:127.0.0.1"] {
            assert!(is_here(here), "{here}");
        }
        for elsewhere in ["desk", "192.0.2.4", "198.51.100.1", "", "localhost.example.com"] {
            assert!(!is_here(elsewhere), "{elsewhere}");
        }
    }

    #[test]
    fn stops_are_said_to_be_gone_only_when_they_are() {
        let said = |sent, over, placed| half_closed(sent, over, placed, "it does not answer: nothing was sent");
        assert_eq!(said(2, 2, false), "the orders on it are no longer working, and the order to close it did not go through: check the position. it does not answer");
        assert!(said(2, 1, false).starts_with("the orders on it may or may not have been cancelled, and the order to close it did not"));
        assert!(said(1, 1, true).contains("no longer working, and the order to close it may or may not"));
    }

    #[test]
    fn only_a_name_is_a_name() {
        for name in ["desk", "me@desk", "desk.tail1234.ts.net", "192.168.1.4", "fe80::1%eth0"] {
            assert_eq!(checked(name), Ok(name));
        }
        for wrong in ["", " ", "-oProxyCommand=x", "a b", "a;b", "$(x)", "a\nb", "a'b"] {
            assert!(checked(wrong).is_err(), "{wrong:?}");
        }
    }
}
