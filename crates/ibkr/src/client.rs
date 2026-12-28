//! One connection, and who each message on it is for.
//!
//! One thread reads and hands each message, still in the bytes it came in,
//! to whoever asked: a tick goes from the socket to its chart's callback
//! with nothing copied, queued or polled.

use std::collections::HashMap;
use std::io::{ErrorKind, Read};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::Duration;

use crate::link::{self, Link, Sender};
use crate::wire::{Body, Message};
use crate::{Endpoint, Error};

const ERROR: u32 = 4;
const TIME: u32 = 49;

/// How long the gateway may say nothing before it is asked the time, and
/// again before it is taken to be gone: one that hangs, or a machine that
/// slept, leaves the socket open and silent.
#[cfg(not(test))]
const SILENCE: Duration = Duration::from_secs(15);
#[cfg(test)]
const SILENCE: Duration = Duration::from_millis(400);

/// What `code`, said of the connection itself, means for IB's servers
/// behind the gateway: gone, or back.
pub(crate) fn servers(code: i64) -> Option<bool> {
    match code {
        1100 | 2110 => Some(false),
        1101 | 1102 => Some(true),
        _ => None,
    }
}

/// What a request hears.
#[derive(Clone, Copy, Debug)]
pub enum Event<'a> {
    Message(Message<'a>),
    /// Said of the request, which goes on: data is delayed, say.
    Notice(i64, &'a str),
    /// The request is refused, or over.
    Error(i64, &'a str),
    /// [`Event::Error`] of a request or an order nobody listens to by its
    /// number, given first; -1 is the connection itself.
    Stray(i64, i64, &'a str),
    /// The connection dropped.
    Closed,
}

type Hear = Box<dyn FnMut(Event<'_>) + Send>;
type Route = Arc<Mutex<Hear>>;

/// Codes that tell and do not refuse: the farms' comings and goings, and
/// data that comes delayed.
fn is_notice(code: i64) -> bool {
    matches!(code, 2100..=2199 | 10167)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct Inner {
    sender: Sender,
    routes: Mutex<HashMap<i64, Route>>,
    /// Hears what belongs to no request: orders, positions, money.
    rest: Mutex<Option<Route>>,
    next: AtomicI64,
    closed: AtomicBool,
}

/// A connection to a gateway. Dropping it closes it.
pub struct Client {
    inner: Arc<Inner>,
    accounts: Vec<String>,
}

impl Client {
    /// Connect as client number `client`. `rest` hears every message that
    /// answers no request, from the reading thread, and then the end.
    pub fn connect(
        endpoint: &Endpoint,
        client: i32,
        timeout: Duration,
        rest: impl FnMut(Event<'_>) + Send + 'static,
    ) -> Result<Client, Error> {
        let Link { reader, sender, framer, accounts, next_id } = link::open(endpoint, client, timeout)?;
        let inner = Arc::new(Inner {
            sender,
            routes: Mutex::default(),
            rest: Mutex::new(Some(Arc::new(Mutex::new(Box::new(rest))))),
            next: AtomicI64::new(next_id.max(1)),
            closed: AtomicBool::new(false),
        });
        let reading = inner.clone();
        std::thread::Builder::new()
            .name("ibkr".into())
            .spawn(move || reading.read(reader, framer))
            .map_err(|error| Error::Unreachable(error.to_string()))?;
        Ok(Client { inner, accounts })
    }

    /// The accounts of the login.
    pub fn accounts(&self) -> &[String] {
        &self.accounts
    }

    pub fn is_closed(&self) -> bool {
        self.inner.closed.load(Ordering::Acquire)
    }

    pub fn close(&self) {
        self.inner.sender.shut();
    }

    /// A number for a request or an order, never given twice: the gateway
    /// counts both together.
    pub fn next_id(&self) -> i64 {
        self.inner.next.fetch_add(1, Ordering::Relaxed)
    }

    /// [`link::Sender::ready`].
    pub fn ready(&self) -> Result<(), Error> {
        self.inner.sender.ready()
    }

    /// Send message `id`, whose answers are for the one who hears the rest.
    pub fn send(&self, id: u32, body: &Body) -> Result<(), Error> {
        match self.is_closed() {
            true => Err(Error::Closed),
            false => self.inner.sender.send(id, body),
        }
    }

    /// Hear everything said of `request`, on the reading thread, until
    /// [`Client::forget`].
    pub fn listen(&self, request: i64, hear: impl FnMut(Event<'_>) + Send + 'static) -> Result<(), Error> {
        lock(&self.inner.routes).insert(request, Arc::new(Mutex::new(Box::new(hear))));
        // Closed before the route went in, nobody would tell it.
        match self.is_closed() {
            true => {
                self.forget(request);
                Err(Error::Closed)
            }
            false => Ok(()),
        }
    }

    pub fn forget(&self, request: i64) {
        lock(&self.inner.routes).remove(&request);
    }

    /// Ask, and wait for the whole answer. `body` writes the request with
    /// the number given; `fold` adds each message to `start` and says
    /// whether it was the last.
    pub fn ask<T: Send + 'static>(
        &self,
        id: u32,
        body: impl FnOnce(i64) -> Body,
        start: T,
        mut fold: impl FnMut(&mut T, Message<'_>) -> bool + Send + 'static,
        timeout: Duration,
    ) -> Result<T, Error> {
        let request = self.next_id();
        let (answer, answered) = mpsc::channel();
        let mut state = Some(start);
        self.listen(request, move |event| {
            let result = match event {
                Event::Notice(..) | Event::Stray(..) => return,
                Event::Error(code, message) => Err(Error::Said { code, message: message.to_string() }),
                Event::Closed => Err(Error::Closed),
                Event::Message(message) => {
                    let whole = state.as_mut().is_some_and(|folded| fold(folded, message));
                    match state.take_if(|_| whole) {
                        Some(folded) => Ok(folded),
                        None => return,
                    }
                }
            };
            let _ = answer.send(result);
        })?;
        let result = self
            .send(id, &body(request))
            .and_then(|()| answered.recv_timeout(timeout).unwrap_or(Err(Error::Timeout)));
        self.forget(request);
        result
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.close();
    }
}

impl Inner {
    fn read(&self, mut reader: tunnel::Stream, mut framer: crate::wire::Framer) {
        let mut buffer = vec![0; 64 << 10];
        let _ = reader.set_read_timeout(Some(SILENCE));
        let mut asked = false;
        'open: loop {
            loop {
                match framer.cut() {
                    Ok(Some(frame)) => {
                        if let Some(message) = Message::of(frame) {
                            self.hand(message);
                        }
                    }
                    Ok(None) => break,
                    Err(_) => break 'open,
                }
            }
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    asked = false;
                    framer.push(&buffer[..count]);
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    if std::mem::replace(&mut asked, true) || self.sender.send(TIME, &Body::new()).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        self.closed.store(true, Ordering::Release);
        self.sender.shut();
        let routes: Vec<Route> = lock(&self.routes).drain().map(|(_, route)| route).collect();
        for route in routes {
            lock(&route)(Event::Closed);
        }
        if let Some(rest) = lock(&self.rest).take() {
            lock(&rest)(Event::Closed);
        }
    }

    /// The route is taken out from under the lock before it is called, so
    /// what hears may ask, and may forget itself.
    fn hand(&self, message: Message<'_>) {
        // Only a request's number is a varint tagged 1 on what is routed;
        // an order's status is too, and orders have no route.
        let request = match message.fields.clone().next() {
            Some((1, crate::wire::Value::Varint(id))) => Some(id as i64),
            _ => None,
        };
        let route = request.and_then(|id| lock(&self.routes).get(&id).cloned());
        let routed = route.is_some();
        let Some(route) = route.or_else(|| lock(&self.rest).clone()) else { return };
        let event = match message.id {
            ERROR => {
                let code = message.fields.get(3).map_or(0, |code| code.int());
                let words = message.fields.get(4).map_or("", |words| words.text());
                match is_notice(code) {
                    true => Event::Notice(code, words),
                    false if routed => Event::Error(code, words),
                    false => Event::Stray(request.unwrap_or(-1), code, words),
                }
            }
            _ => Event::Message(message),
        };
        lock(&route)(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::Gateway;

    const SOON: Duration = Duration::from_secs(2);

    fn count(gateway: &Gateway) -> Result<Vec<i64>, Error> {
        let client = Client::connect(&gateway.endpoint(), 7, SOON, |_| {})?;
        client.ask(
            9,
            |request| Body::new().int(1, request),
            Vec::new(),
            |seen, message| {
                if message.id == 10 {
                    seen.push(message.fields.get(2).unwrap().int());
                }
                message.id == 52
            },
            SOON,
        )
    }

    #[test]
    fn an_answer_is_gathered_to_its_end() {
        let gateway = Gateway::start(|id, request| {
            assert_eq!(id, 9);
            let of = request.fields().get(1).unwrap().int();
            let row = |n| (10, Body::new().int(1, of).int(2, n));
            vec![row(1), (4, Body::new().int(1, of).int(3, 2188).text(4, "delayed")), row(2), (52, Body::new().int(1, of))]
        });
        assert_eq!(count(&gateway), Ok(vec![1, 2]), "a notice refuses nothing");
    }

    #[test]
    fn a_refusal_is_the_gateways_words() {
        let gateway = Gateway::start(|_, request| {
            let of = request.fields().get(1).unwrap().int();
            vec![(4, Body::new().int(1, of).int(3, 200).text(4, "No security definition"))]
        });
        assert_eq!(count(&gateway), Err(Error::Said { code: 200, message: "No security definition".into() }));
    }

    #[test]
    fn a_drop_ends_what_waits_and_tells_the_rest() {
        let gateway = Gateway::start(|_, _| Vec::new());
        let (tell, told) = mpsc::channel();
        let client = Client::connect(&gateway.endpoint(), 7, SOON, move |event| {
            if let Event::Closed = event {
                let _ = tell.send(());
            }
        })
        .unwrap();
        assert_eq!(client.accounts(), ["DU0000001"]);
        gateway.drop_everyone();
        told.recv_timeout(SOON).expect("told of the end");
        assert!(client.is_closed());
        assert_eq!(client.send(9, &Body::new()), Err(Error::Closed));
        assert_eq!(client.listen(5, |_| {}), Err(Error::Closed));
    }

    #[test]
    fn a_client_number_taken_is_said_so() {
        let gateway = Gateway::start(|_, _| Vec::new());
        let _held = Client::connect(&gateway.endpoint(), 7, SOON, |_| {}).unwrap();
        assert_eq!(Client::connect(&gateway.endpoint(), 7, SOON, |_| {}).err(), Some(Error::ClientInUse));
        assert!(Client::connect(&gateway.endpoint(), 8, SOON, |_| {}).is_ok());
    }

    /// Quiet is not gone: it answers when asked the time. Hung is.
    #[test]
    fn a_gateway_that_hangs_is_let_go_of_and_a_quiet_one_is_not() {
        let gateway = Gateway::start(|_, _| Vec::new());
        let client = Client::connect(&gateway.endpoint(), 7, SOON, |_| {}).unwrap();
        std::thread::sleep(SILENCE * 4);
        assert!(!client.is_closed(), "only quiet");
        gateway.hang(true);
        std::thread::sleep(SILENCE * 4);
        assert!(client.is_closed(), "hung");
    }

    #[test]
    fn nothing_listening_is_unreachable() {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let endpoint = Endpoint { port, ..Endpoint::default() };
        assert!(matches!(Client::connect(&endpoint, 7, SOON, |_| {}), Err(Error::Unreachable(_))));
    }
}
