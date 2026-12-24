//! What the Interactive Brokers feed serves of each symbol given, from the
//! gateway at 127.0.0.1:4002: its last bars, and what its stream says for
//! some seconds. Reads only.
//!
//!     cargo run -p omacharts-engine --example ibkr -- 1m ES SIL ZC stock:AAPL:USD

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use omacharts_engine::bars::Timeframe;
use omacharts_engine::provider::{Provider, Update};
use omacharts_engine::providers::ibkr::{setup, Ibkr, LISTED};
use omacharts_engine::providers::Saved;

fn main() {
    let mut args = std::env::args().skip(1);
    let timeframe = args.next().and_then(|label| Timeframe::parse(&label)).expect("a resolution, then symbols");
    let port = std::env::var("IBKR_PORT").unwrap_or_else(|_| setup::DEFAULT_PORT.to_string());
    LISTED.setup.expect("set up in a dialog").remember(Saved::default().with(setup::PORT, &port));
    let started = Instant::now();
    let said: Arc<Mutex<Vec<String>>> = Arc::default();
    let symbols: Vec<String> = args.collect();
    let open: Vec<_> = symbols
        .iter()
        .map(|symbol| {
            let (said, name, bars) = (said.clone(), symbol.clone(), AtomicUsize::new(0));
            let sink = move |update: Update| {
                let at = started.elapsed().as_secs_f32();
                let line = match update {
                    Update::Snapshot(all) => {
                        let ends = all.first().zip(all.last()).map(|(first, last)| (first.ts, *last));
                        format!("{at:5.1}s {name}: {} bars, {ends:?}", all.len())
                    }
                    Update::Bar(bar) => {
                        if bars.fetch_add(1, Ordering::Relaxed) >= 2 {
                            return;
                        }
                        format!("{at:5.1}s {name}: {bar:?}")
                    }
                    Update::Lost(why) => format!("{at:5.1}s {name}: lost, {why:?}"),
                };
                println!("{line}");
                said.lock().unwrap().push(name.clone());
            };
            Ibkr.stream().unwrap().subscribe(symbol, timeframe, None, Box::new(sink)).expect("a resolution it serves")
        })
        .collect();
    let seconds = std::env::var("SECONDS_FOR").ok().and_then(|text| text.parse().ok()).unwrap_or(30);
    std::thread::sleep(Duration::from_secs(seconds));
    drop(open);
    let heard = said.lock().unwrap();
    for symbol in symbols.iter().filter(|symbol| !heard.contains(symbol)) {
        println!("{symbol}: nothing");
    }
    Ibkr.retire();
}
