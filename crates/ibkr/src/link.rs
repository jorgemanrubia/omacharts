//! Opening a connection: the handshake, and what the gateway says of
//! itself before anything is asked of it.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tunnel::{Stream, Tunnel};

use crate::wire::{Body, Framer, Message};
use crate::{Endpoint, Error};

/// The oldest server that takes every request here as protobuf, and the
/// newest this was written against.
const OLDEST: u32 = 213;
const NEWEST: u32 = 222;

/// The messages that change an order: placing or moving it, cancelling it.
pub(crate) const PLACE: u32 = 3;
pub(crate) const CANCEL: u32 = 4;

const START: u32 = 71;
const ERROR: u32 = 4;
const NEXT_ID: u32 = 9;
const ACCOUNTS: u32 = 15;
const CLIENT_IN_USE: i64 = 326;

/// IB drops a client that sends more than 50 messages in a second.
const PER_SECOND: usize = 45;

pub(crate) struct Link {
    pub reader: Stream,
    pub sender: Sender,
    pub framer: Framer,
    pub accounts: Vec<String>,
    pub next_id: i64,
}

/// The write half, kept under the gateway's rate.
pub(crate) struct Sender {
    writing: Mutex<Writing>,
    /// What it goes through, when that is another computer.
    through: Option<&'static Tunnel>,
}

struct Writing {
    stream: Stream,
    /// When each of the last [`PER_SECOND`] was sent, as a ring.
    sent: [Option<Instant>; PER_SECOND],
    at: usize,
}

impl Sender {
    fn new(stream: Stream, through: Option<&'static Tunnel>) -> Sender {
        Sender { writing: Mutex::new(Writing { stream, sent: [None; PER_SECOND], at: 0 }), through }
    }

    fn lock(&self) -> MutexGuard<'_, Writing> {
        self.writing.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Asked once before anything that changes orders, however many messages
    /// it takes: through another computer, does it answer? The error means
    /// nothing was sent, so it cannot be asked half way.
    pub fn ready(&self) -> Result<(), Error> {
        match self.through.is_none_or(Tunnel::alive) {
            true => Ok(()),
            false => Err(Error::Unreachable("the other computer does not answer: nothing was sent".into())),
        }
    }

    /// Waits when a second's worth has just been sent.
    ///
    /// The gateway takes an order whenever it comes, so what changes one is
    /// watched through another computer: there soon, or never.
    pub fn send(&self, id: u32, body: &Body) -> Result<(), Error> {
        let sent = self.write(id, body);
        if let Some(tunnel) = self.through.filter(|_| matches!(id, PLACE | CANCEL)) {
            tunnel.watch();
        }
        sent
    }

    fn write(&self, id: u32, body: &Body) -> Result<(), Error> {
        let mut writing = self.lock();
        let at = writing.at;
        if let Some(wait) = writing.sent[at].and_then(|sent| Duration::from_secs(1).checked_sub(sent.elapsed())) {
            std::thread::sleep(wait);
        }
        writing.sent[at] = Some(Instant::now());
        writing.at = (at + 1) % PER_SECOND;
        writing.stream.write_all(&body.frame(id)).map_err(|_| Error::Closed)
    }

    /// Close both halves, which also wakes whoever is reading.
    pub fn shut(&self) {
        let _ = self.lock().stream.shutdown(Shutdown::Both);
    }
}

fn connect(endpoint: &Endpoint, timeout: Duration) -> Result<Stream, Error> {
    tunnel::settled().map_err(Error::Unreachable)?;
    if let Some(tunnel) = tunnel::to(&endpoint.host) {
        return tunnel.dial(endpoint.port).map_err(Error::Unreachable);
    }
    let place = endpoint.place();
    let unreachable = |why: String| Error::Unreachable(format!("{place}: {why}"));
    let addresses = (endpoint.host.as_str(), endpoint.port).to_socket_addrs().map_err(|e| unreachable(e.to_string()))?;
    let mut last = unreachable("no address".into());
    for address in addresses {
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(stream) => return Ok(Stream::Direct(stream)),
            // Nothing listens there, whatever the system calls that.
            Err(error) if error.kind() == ErrorKind::ConnectionRefused => last = Error::Unreachable(format!("no TWS or IB Gateway at {place}")),
            Err(error) if error.kind() == ErrorKind::TimedOut => last = Error::Unreachable(format!("{place} does not answer")),
            Err(error) => last = unreachable(error.to_string()),
        }
    }
    Err(last)
}

/// Through a tunnel, nothing listening shows only as the stream ending.
fn nobody(place: &str) -> Error {
    Error::Unreachable(format!("no TWS or IB Gateway at {place}"))
}

fn hung_up() -> Error {
    Error::Unreachable("the gateway closed the connection".into())
}

/// Read once into `framer`, no later than `deadline`.
fn read(stream: &mut Stream, framer: &mut Framer, deadline: Instant, silent: &Error) -> Result<(), Error> {
    let left = deadline.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()).ok_or(silent.clone())?;
    let _ = stream.set_read_timeout(Some(left));
    let mut buffer = [0; 4096];
    match stream.read(&mut buffer) {
        Ok(0) => Err(hung_up()),
        Ok(count) => {
            framer.push(&buffer[..count]);
            Ok(())
        }
        Err(error) if error.kind() == ErrorKind::Interrupted => Ok(()),
        Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Err(silent.clone()),
        Err(_) => Err(hung_up()),
    }
}

/// Connect as client number `client`, within `timeout` once reached.
pub(crate) fn open(endpoint: &Endpoint, client: i32, timeout: Duration) -> Result<Link, Error> {
    let mut stream = connect(endpoint, timeout)?;
    let through = stream.is_through();
    // Waiting to know where, or for ssh to connect, is no silence of its.
    let deadline = Instant::now() + timeout;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(timeout));
    let place = endpoint.place();
    let stranger = || Error::Protocol(format!("{place} is not a TWS or an IB Gateway"));
    let mute = Error::Unreachable(format!("{place} accepted the connection and said nothing: is API access on?"));

    let versions = format!("v{OLDEST}..{NEWEST}");
    let mut hello = b"API\0".to_vec();
    hello.extend((versions.len() as u32).to_be_bytes());
    hello.extend(versions.as_bytes());
    stream.write_all(&hello).map_err(|_| if through { nobody(&place) } else { hung_up() })?;

    let mut framer = Framer::default();
    let version: u32 = loop {
        if let Some(frame) = framer.cut().map_err(|_| stranger())? {
            let first = frame.split(|&byte| byte == 0).next().unwrap_or_default();
            break std::str::from_utf8(first).ok().and_then(|text| text.parse().ok()).ok_or_else(stranger)?;
        }
        read(&mut stream, &mut framer, deadline, &mute).map_err(|error| if through && error == hung_up() { nobody(&place) } else { error })?;
    };
    if version < OLDEST {
        return Err(Error::Protocol(format!("{place} is too old a version: update TWS or IB Gateway")));
    }

    let sender = Sender::new(stream.try_clone().map_err(|error| Error::Unreachable(error.to_string()))?, tunnel::through().filter(|_| through));
    sender.send(START, &Body::new().int(1, client.into()))?;
    let (mut accounts, mut next_id) = (None, None);
    while accounts.is_none() || next_id.is_none() {
        while let Some(frame) = framer.cut().map_err(|_| stranger())? {
            let Some(message) = Message::of(frame) else { continue };
            match message.id {
                NEXT_ID => next_id = message.fields.get(1).map(|id| id.int()),
                ACCOUNTS => {
                    let listed = message.fields.get(1).map_or("", |accounts| accounts.text());
                    accounts = Some(listed.split(',').filter(|id| !id.is_empty()).map(str::to_string).collect());
                }
                ERROR if message.fields.get(3).is_some_and(|code| code.int() == CLIENT_IN_USE) => {
                    return Err(Error::ClientInUse);
                }
                _ => {}
            }
        }
        if accounts.is_none() || next_id.is_none() {
            read(&mut stream, &mut framer, deadline, &mute)?;
        }
    }
    let _ = stream.set_read_timeout(None);
    Ok(Link {
        reader: stream,
        sender,
        framer,
        accounts: accounts.unwrap_or_default(),
        next_id: next_id.unwrap_or(1),
    })
}
