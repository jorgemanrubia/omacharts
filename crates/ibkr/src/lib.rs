//! Interactive Brokers, through the TWS or IB Gateway running on this
//! machine or another: market data, and accounts, positions, orders and
//! fills.
//!
//! The protocol is spoken directly over the socket, in its protobuf form,
//! by code of this crate's own: nothing of IB's is linked or copied.
//! Nothing happens until something is asked for: no thread, no connection
//! and nothing built at startup.

mod client;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
mod link;
mod market;
pub mod symbols;
mod trading;
pub mod wire;

pub use client::{Client, Event};
pub use trading::{Balance, Book, Fill, NewOrder, Order, OrderKind, Position, Pulse, Side, Stage, TimeInForce, Trading};
pub use market::{Bar, BarSize, Kind, Listed, Live, Market, Trade, Watch, probe};

/// Where a TWS or an IB Gateway listens. Its default is an IB Gateway
/// signed in to a paper account, on this machine.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
}

/// Where a gateway is unless something says otherwise.
pub const DEFAULT_HOST: &str = "127.0.0.1";
/// IB Gateway's port for a paper account.
pub const DEFAULT_PORT: u16 = 4002;

impl Default for Endpoint {
    fn default() -> Endpoint {
        Endpoint { host: DEFAULT_HOST.into(), port: DEFAULT_PORT }
    }
}

impl Endpoint {
    /// Where it is, in words: the other computer, when trading goes
    /// through one.
    pub fn place(&self) -> String {
        tunnel::place(&self.host, self.port)
    }
}

/// What went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Nothing answered there, or it stopped answering.
    Unreachable(String),
    /// Something answered, and it is no gateway this crate can speak to.
    Protocol(String),
    /// Another program is connected with this client number.
    ClientInUse,
    /// The connection is gone.
    Closed,
    /// No answer in time.
    Timeout,
    /// Only part of it is known to have been done: which, in words.
    Partly(String),
    /// The gateway's own refusal: its number for it, and its words.
    Said { code: i64, message: String },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unreachable(why) | Error::Protocol(why) | Error::Partly(why) => f.write_str(why),
            Error::ClientInUse => f.write_str("another program is connected to the gateway as this client"),
            Error::Closed => f.write_str("the connection to the gateway is closed"),
            Error::Timeout => f.write_str("the gateway did not answer in time"),
            Error::Said { code, message } => write!(f, "{message} ({code})"),
        }
    }
}

impl std::error::Error for Error {}
