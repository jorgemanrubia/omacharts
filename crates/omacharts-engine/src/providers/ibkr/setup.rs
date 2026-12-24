//! Setting Interactive Brokers up as a feed: where TWS or IB Gateway
//! listens. There is nothing to sign in to here: the gateway is signed in
//! to IB by its own window, and takes this app on its word.

use std::sync::RwLock;
use std::time::Duration;

use crate::providers::{Access, Field, How, Saved, SignIn, Verbs};

/// What a chart says while nothing is set up.
pub const NOT_SET_UP: &str = "Interactive Brokers is not set up. Open Preferences → Data.";

/// The keys the host and the port are kept under, a broker login's too.
pub const HOST: &str = "host";
pub const PORT: &str = "port";
pub const DEFAULT_HOST: &str = ibkr::DEFAULT_HOST;
pub const DEFAULT_PORT: u16 = ibkr::DEFAULT_PORT;

const FIELDS: &[Field] = &[Field { key: HOST, label: "Host" }, Field { key: PORT, label: "Port" }];

/// How long a dialog waits for the gateway.
const PROBE: Duration = Duration::from_secs(4);

static SAVED: RwLock<Option<Saved>> = RwLock::new(None);

/// Where `value` says the gateway is, by key: the defaults for what it
/// does not say.
pub fn endpoint_of<'a>(value: impl Fn(&str) -> Option<&'a str>) -> ibkr::Endpoint {
    ibkr::Endpoint {
        host: value(HOST).map(str::trim).filter(|host| !host.is_empty()).unwrap_or(DEFAULT_HOST).to_string(),
        port: value(PORT).and_then(|port| port.trim().parse().ok()).unwrap_or(DEFAULT_PORT),
    }
}

/// Where the gateway set up is, if one is.
pub fn endpoint() -> Option<ibkr::Endpoint> {
    let saved = SAVED.read().unwrap_or_else(|e| e.into_inner());
    let saved = saved.as_ref()?;
    (saved.value(HOST).is_some() || saved.value(PORT).is_some()).then(|| endpoint_of(|key| saved.value(key)))
}

/// Is a gateway there and signed in? In the words a dialog shows. Connects
/// and hangs up: for a thread of its own.
pub fn listening(endpoint: &ibkr::Endpoint) -> Result<String, String> {
    match ibkr::probe(endpoint, PROBE) {
        Ok(accounts) => {
            let paper = !accounts.is_empty() && accounts.iter().all(|account| account.starts_with('D'));
            let kind = if paper { "paper " } else { "" };
            let accounts = match accounts.len() {
                1 => format!("1 {kind}account"),
                n => format!("{n} {kind}accounts"),
            };
            Ok(format!("Connected to {}, {accounts}", endpoint.place()))
        }
        Err(error) => Err(error.to_string()),
    }
}

/// Setting it up, as the boundary asks it of every feed.
#[derive(Debug)]
pub struct Setup;

impl SignIn for Setup {
    fn how(&self) -> How {
        How::Dialog
    }

    fn access(&self) -> Access {
        let saved = SAVED.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
        if let Some(port) = saved.value(PORT).map(str::trim).filter(|port| !port.is_empty())
            && !port.parse::<u16>().is_ok_and(|port| port > 0)
        {
            return Access::Expired(format!("{port} is not a port"));
        }
        endpoint().map_or(Access::Missing, |endpoint| Access::Signed(endpoint.place()))
    }

    fn can_sign_in(&self) -> Result<String, String> {
        endpoint().map(|endpoint| endpoint.place()).ok_or_else(|| "Say where TWS or IB Gateway listens".to_string())
    }

    fn sign_in(&self, log: Box<dyn Fn(&str) + Send + Sync>) -> Result<(), String> {
        let endpoint = endpoint().ok_or("Say where TWS or IB Gateway listens")?;
        log(&listening(&endpoint)?);
        Ok(())
    }

    fn sign_out(&self) -> Result<(), String> {
        super::hang_up();
        Ok(())
    }

    fn connected(&self) -> bool {
        super::connected()
    }

    fn places(&self) -> Vec<(&'static str, String)> {
        endpoint().map(|endpoint| ("Gateway", endpoint.place())).into_iter().collect()
    }

    fn remember(&self, saved: Saved) {
        let before = endpoint();
        *SAVED.write().unwrap_or_else(|e| e.into_inner()) = Some(saved);
        if before != endpoint() {
            super::hang_up();
        }
    }

    fn hand_over(&self) {
        super::hang_up();
    }

    /// Where IB Gateway listens for a paper account, unless told otherwise.
    fn found(&self) -> Option<Saved> {
        Some(Saved::default().with(HOST, DEFAULT_HOST).with(PORT, &DEFAULT_PORT.to_string()))
    }

    fn fields(&self) -> &'static [Field] {
        FIELDS
    }

    fn verbs(&self) -> Verbs {
        Verbs { start: "Set up…", change: Some("Change…"), end: None, missing: "not set up", ready: "Set up" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gateway_is_on_this_machine_at_4002_unless_said_otherwise() {
        assert_eq!(endpoint_of(|_| None).place(), "127.0.0.1:4002");
        assert_eq!(endpoint_of(|_| Some(" ")).place(), "127.0.0.1:4002");
        let elsewhere = |key: &str| Some(if key == HOST { "10.0.0.5" } else { "4001" });
        assert_eq!(endpoint_of(elsewhere).place(), "10.0.0.5:4001");
    }
}
