//! A gateway in memory, for tests: it takes the handshake as IB's does and
//! answers each request as it is told to. Its account is made up.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::wire::{Body, Framer, Message};
use crate::{DEFAULT_HOST, Endpoint};

/// The account it lists.
pub const ACCOUNT: &str = "DU0000001";

/// A request's body, as it came.
pub struct Request(Vec<u8>);

impl Request {
    pub fn fields(&self) -> crate::wire::Fields<'_> {
        crate::wire::Fields(&self.0)
    }
}

type Answer = dyn Fn(u32, &Request) -> Vec<(u32, Body)> + Send + Sync;

pub struct Gateway {
    port: u16,
    shared: Arc<Shared>,
}

struct Shared {
    answer: Box<Answer>,
    open: Mutex<Vec<TcpStream>>,
    clients: Mutex<HashSet<i64>>,
    /// How many more times a client number just let go of is still taken.
    lingering: std::sync::atomic::AtomicUsize,
    hung: std::sync::atomic::AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Gateway {
    /// Listen on a free port, answering each request with what `answer`
    /// says to its message id and body.
    pub fn start(answer: impl Fn(u32, &Request) -> Vec<(u32, Body)> + Send + Sync + 'static) -> Gateway {
        let listener = TcpListener::bind((DEFAULT_HOST, 0)).expect("a free port");
        let port = listener.local_addr().expect("an address").port();
        let shared = Arc::new(Shared { answer: Box::new(answer), open: Mutex::default(), clients: Mutex::default(), lingering: Default::default(), hung: Default::default() });
        let weak = Arc::downgrade(&shared);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let Some(shared) = weak.upgrade() else { return };
                std::thread::spawn(move || shared.serve(stream));
            }
        });
        Gateway { port, shared }
    }

    pub fn endpoint(&self) -> Endpoint {
        Endpoint { port: self.port, ..Endpoint::default() }
    }

    /// Say something nobody asked for, to everyone connected.
    pub fn push(&self, id: u32, body: &Body) {
        for mut stream in lock(&self.shared.open).iter() {
            let _ = stream.write_all(&body.frame(id));
        }
    }

    /// Go on saying a client number is taken, this many times, as a gateway
    /// does for a while after a drop.
    pub fn linger(&self, times: usize) {
        self.shared.lingering.store(times, std::sync::atomic::Ordering::Release);
    }

    /// Stop answering anything, the sockets left open, or start again.
    pub fn hang(&self, hung: bool) {
        self.shared.hung.store(hung, std::sync::atomic::Ordering::Release);
    }

    /// Hang up on everyone, and go on listening.
    pub fn drop_everyone(&self) {
        for stream in lock(&self.shared.open).drain(..) {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.drop_everyone();
    }
}

impl Shared {
    fn serve(&self, mut stream: TcpStream) -> Option<()> {
        let mut hello = [0; 8];
        stream.read_exact(&mut hello).ok()?;
        let mut versions = vec![0; u32::from_be_bytes(hello[4..].try_into().ok()?) as usize];
        stream.read_exact(&mut versions).ok()?;
        let reply = b"222\x0020261224 12:00:00 UTC\0";
        stream.write_all(&(reply.len() as u32).to_be_bytes()).ok()?;
        stream.write_all(reply).ok()?;

        let (mut framer, mut buffer, mut client) = (Framer::default(), [0; 4096], None);
        while let Ok(count @ 1..) = stream.read(&mut buffer) {
            framer.push(&buffer[..count]);
            while let Ok(Some(frame)) = framer.cut() {
                let Some(message) = Message::of(frame) else { continue };
                if self.hung.load(std::sync::atomic::Ordering::Acquire) {
                    continue;
                }
                let answers = match message.id {
                    49 => vec![(49, Body::new().int(1, 1_798_110_540))],
                    71 => {
                        let number = message.fields.get(1).map_or(0, |id| id.int());
                        use std::sync::atomic::Ordering::AcqRel;
                        let lingers = self.lingering.try_update(AcqRel, std::sync::atomic::Ordering::Acquire, |left| left.checked_sub(1)).is_ok();
                        let free = !lingers && lock(&self.clients).insert(number);
                        match free {
                            false => vec![(4, Body::new().int(1, -1).int(3, 326).text(4, "client id is already in use"))],
                            true => {
                                client = Some(number);
                                lock(&self.open).push(stream.try_clone().ok()?);
                                vec![(15, Body::new().text(1, ACCOUNT)), (9, Body::new().int(1, 1))]
                            }
                        }
                    }
                    id => (self.answer)(id, &Request(message.fields.0.to_vec())),
                };
                for (id, body) in answers {
                    stream.write_all(&body.frame(id)).ok()?;
                }
            }
        }
        if let Some(client) = client {
            lock(&self.clients).remove(&client);
        }
        Some(())
    }
}

/// A gateway that trades the contracts it is given, as the paper one was
/// heard to.
pub mod paper {
    use super::*;
    use crate::trading::*;
    use crate::wire::Value;

    pub fn future(id: i64, symbol: &str, exchange: &str, expires: &str, local: &str, multiplier: f64) -> Body {
        let named = Body::new().int(1, id).text(2, symbol).text(3, "FUT").text(4, expires).double(7, multiplier);
        named.text(8, exchange).text(10, "USD").text(11, local).text(12, symbol)
    }

    pub fn stock(id: i64, symbol: &str) -> Body {
        Body::new().int(1, id).text(2, symbol).text(3, "STK").text(8, "SMART").text(10, "USD").text(11, symbol).text(12, "NMS")
    }

    /// `qty` held of `contract`, at a cost with its multiplier in it.
    pub fn position(contract: &Body, qty: &str, cost: f64) -> (u32, Body) {
        (POSITION, Body::new().text(1, ACCOUNT).message(2, contract).text(3, qty).double(4, cost))
    }

    pub fn open(contract: &Body, number: i64, client: i64, order: &Body, status: &str) -> (u32, Body) {
        let mut told = Body::new().int(1, client).int(3, 9000 + number);
        for (tag, value) in order.fields() {
            told = match tag {
                9 | 10 => told.double(tag, value.double().unwrap_or_default()),
                4 | 30 => told.int(tag, value.int()),
                5 | 6 | 8 | 11 | 12 | 27 | 28 => told.text(tag, value.text()),
                _ => told,
            };
        }
        (OPEN_ORDER, Body::new().int(1, number).message(2, contract).message(3, &told).message(4, &Body::new().text(1, status)))
    }

    pub fn status(number: i64, status: &str, filled: &str) -> (u32, Body) {
        (STATUS, Body::new().int(1, number).text(2, status).text(3, filled).double(5, 447.0).int(6, 9000 + number))
    }

    /// `qty` traded at 447, BOT or SLD.
    pub fn execution(contract: &Body, number: i64, side: &str, qty: &str) -> (u32, Body) {
        let done = Body::new().int(1, number).text(2, &format!("e{number}")).text(3, "20261224 05:22:54 US/Central");
        let done = done.text(4, ACCOUNT).text(6, side).text(7, qty).double(8, 447.0).int(9, 9000 + number);
        (EXECUTION, Body::new().int(1, -1).message(2, contract).message(3, &done))
    }

    /// `listed` is each contract with its tick and price magnifier, and
    /// `standing` the positions, orders and executions there already.
    /// Market orders fill, and with the stale position IB sends behind
    /// them; others rest; one priced at 1 is refused.
    pub fn gateway(listed: Vec<(Body, &'static str, i64)>, standing: Vec<(u32, Body)>) -> Gateway {
        let found = move |asked: crate::wire::Fields<'_>| {
            let same = |contract: &Body, tag: u32| match (asked.get(tag), contract.fields().get(tag)) {
                (Some(asked), Some(known)) => asked.int() == known.int() && asked.text() == known.text(),
                _ => false,
            };
            let by = if asked.get(1).is_some_and(|id| id.int() != 0) { 1 } else { 2 };
            listed.iter().find(|(contract, ..)| same(contract, by)).cloned()
        };
        Gateway::start(move |id, request| {
            let first = request.fields().get(1).map_or(0, |value| value.int());
            let standing = |kind: u32, end: (u32, Body)| standing.iter().filter(|(id, _)| *id == kind).cloned().chain([end]).collect();
            match id {
                POSITIONS => standing(POSITION, (POSITIONS_END, Body::new())),
                ALL_OPEN_ORDERS => standing(OPEN_ORDER, (OPEN_END, Body::new())),
                OPEN_ORDERS => vec![(OPEN_END, Body::new())],
                // Told as the answer to the request, where a live fill has -1.
                EXECUTIONS => {
                    let mut told: Vec<(u32, Body)> = standing(EXECUTION, (EXECUTIONS_END, Body::new()));
                    for (_, body) in &mut told {
                        *body = body.fields().fold(Body::new().int(1, first), |told, (tag, value)| match (tag, value) {
                            (2 | 3, Value::Bytes(part)) => told.message(tag, &Body::from(part)),
                            _ => told,
                        });
                    }
                    told
                }
                SUMMARY => {
                    let row = |tag, value| (SUMMARY_ROW, Body::new().int(1, first).text(2, ACCOUNT).text(3, tag).text(4, value).text(5, "USD"));
                    vec![row("NetLiquidation", "1000000.5"), row("TotalCashValue", "900"), (SUMMARY_END, Body::new().int(1, first))]
                }
                PNL => vec![(PNL_IS, Body::new().int(1, first).double(2, -18.5).double(3, 4.0))],
                PNL_SINGLE => vec![(PNL_SINGLE_IS, Body::new().int(1, first).double(4, 12.5))],
                9 => match request.fields().get(2).and_then(|asked| found(asked.fields())) {
                    Some((contract, tick, magnifier)) => {
                        let details = Body::new().text(2, tick).int(5, magnifier);
                        vec![(10, Body::new().int(1, first).message(2, &contract).message(3, &details)), (52, Body::new().int(1, first))]
                    }
                    None => vec![(4, Body::new().int(1, first).int(3, 200).text(4, "No security definition has been found for the request"))],
                },
                PLACE => {
                    let Some((contract, ..)) = request.fields().get(2).and_then(|asked| found(asked.fields())) else { return Vec::new() };
                    let Some(order) = request.fields().get(3).map(|order| order.fields()) else { return Vec::new() };
                    let text = |tag| order.get(tag).map_or("", |value| value.text());
                    let body = order.fold(Body::new(), |body, (tag, value)| match value {
                        Value::Bytes(_) => body.text(tag, value.text()),
                        Value::Varint(n) => body.int(tag, n as i64),
                        _ => body.double(tag, value.double().unwrap_or_default()),
                    });
                    match (text(8), order.get(9).and_then(|price| price.double())) {
                        (_, Some(1.0)) => vec![(4, Body::new().int(1, first).int(3, 201).text(4, "Order rejected - reason: too far"))],
                        ("MKT", _) => vec![
                            open(&contract, first, 0, &body, "PreSubmitted"),
                            execution(&contract, first, if text(5) == "BUY" { "BOT" } else { "SLD" }, text(6)),
                            status(first, "Filled", text(6)),
                            position(&contract, "0", 0.0),
                        ],
                        _ => vec![open(&contract, first, 0, &body, "Submitted"), status(first, "Submitted", "0")],
                    }
                }
                CANCEL => vec![status(first, "Cancelled", "0"), (4, Body::new().int(1, first).int(3, 202).text(4, "Order Canceled"))],
                _ => Vec::new(),
            }
        })
    }
}
