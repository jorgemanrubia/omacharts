//! The numbers a performance regression would show up in.
//!
//!     cargo run --release --example perf
//!     cargo run --release --example perf -- --tsv
//!     cargo run --release --example perf --features fakes   # with trading
//!
//! Three areas, because three things are what this app is for: how long it
//! takes to be looking at a chart, what a frame costs once you are, and how
//! long the app takes to answer a hand or a keyboard. A row per scenario, and
//! three numbers on each — the cheapest run, and what one run allocated.
//!
//! Offline and deterministic, every row of it. A synthetic series stands in
//! for a market, `HOME` and `XDG_DATA_HOME` are pointed at a scratch
//! directory, and nothing here opens a socket: a benchmark that fetched real
//! bars would be measuring Yahoo's afternoon, and one that read the real
//! profile would measure whatever happens to be in it.
//!
//! Release, always, for the reason `frame_bench` gives: a debug build of the
//! drawing is several times slower than the one people run.
//!
//! `bin/perf-compare` is what reads this, and `--tsv` is what it reads. It
//! runs the whole table twice — once at the revision a branch came off, once
//! at the branch — and puts the two beside each other. See that script for
//! why the comparison is shaped that way and which half of the table is worth
//! failing a build over.
//!
//! What is not here, and would need a window:
//!
//! - **Everything after cairo.** GSK's render node, the texture upload, the
//!   compositor's own work. `frame_bench` says the same thing: what is here is
//!   the part that grows with the number of bars.
//! - **The constant floor under a launch.** Bringing up GTK and a renderer
//!   costs more than all of the work below put together — 191ms for the GL
//!   renderer against 8ms of our own, measured in `src/main.rs` — and none of
//!   it is ours to make faster. Timing it on a runner with no GPU would be
//!   measuring the runner.
//! - **How many times a frame is asked for.** A change that queues a second
//!   redraw per event doubles the work while every individual frame stays
//!   fast, and `queue_draw` is a method on a widget. Counting those needs a
//!   real window and belongs in a local run, not here.

use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gtk::cairo;
use omacharts::store::Store;
use omacharts::theming::Theming;
use omacharts::ui::chart::bench::{self, Scene};
use omacharts_engine::indicators::{self, Kind};
use omacharts_engine::{Bar, Indicator, SearchIndex, Timeframe};

/// A window's worth of chart, the size `frame_bench` uses, so the frame rows
/// here and the table there are about the same picture.
const WIDTH: f64 = 1600.0;
const HEIGHT: f64 = 900.0;

/// How many bars a frame scenario puts on screen: what a chart opens at, and
/// the most it will draw.
const SCREENFULS: [usize; 4] = [160, 500, 1500, 3000];

/// Long enough that the clock's own grain does not show and a lazily built
/// table has already been built, short enough that the whole run is seconds.
///
/// The measuring window is what decides how many runs the cheapest of them is
/// the cheapest of, and the expensive rows are the ones that get the fewest:
/// ten milliseconds a frame is forty runs here and a dozen on a slow runner.
/// Which is why this is longer than it needs to be for the quick rows — the
/// whole table is twenty seconds, against the several minutes the two release
/// builds around it take, so there is nothing to win by trimming it.
const WARMUP: Duration = Duration::from_millis(80);
const MEASURE: Duration = Duration::from_millis(400);

/// Hold glibc's allocator to one policy for the whole run, so what a row
/// costs does not depend on the rows before it.
///
/// Left alone, glibc decides afresh as the process goes whether a large
/// block comes from the heap or from a mapping of its own, raising that line
/// each time a mapped block is freed, and hands the top of the heap back to
/// the system once enough of it is free. Both follow from everything freed
/// before, on every thread. A row whose run allocates and frees big buffers
/// is then either reusing warm memory or faulting every page in afresh each
/// run, and which one varies from process to process. "Compute cvd over
/// 100000 bars" (twenty buffers, 20 MB a run) took 1.3 ms in some runs on
/// CI and 5 to 7 ms in others, on the merge base as on a branch, with the
/// same code and the same allocations: it failed whichever side drew the
/// slow process. Fixed lines, the largest glibc takes for the mapping one,
/// make the choice the same on every run, on both sides of the comparison.
fn steady_allocator() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        unsafe extern "C" {
            fn mallopt(param: i32, value: i32) -> i32;
        }
        const M_TRIM_THRESHOLD: i32 = -1;
        const M_MMAP_THRESHOLD: i32 = -3;
        // SAFETY: plain setters, before any other thread exists.
        unsafe {
            mallopt(M_MMAP_THRESHOLD, 32 << 20);
            mallopt(M_TRIM_THRESHOLD, 256 << 20);
        }
    }
}

/// The series a chart opens from the cache, and the one the startup rows read.
const CACHED: &str = "bench:SPY";

fn main() {
    let tsv = std::env::args().any(|arg| arg == "--tsv");
    steady_allocator();

    let home = scratch();
    // Both of them. The store reads `XDG_DATA_HOME` and the theme reads
    // `HOME`, so setting one leaves the other pointed at somebody's real
    // profile — which this would then measure, and could write to.
    //
    // SAFETY: before GTK, before any thread, and nothing has read either yet.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_DATA_HOME", home.join(".local/share"));
    }

    let mut rows = Vec::new();
    startup(&home, &mut rows);
    drawing(&mut rows);
    interactivity(&home, &mut rows);
    #[cfg(feature = "fakes")]
    trading(&home, &mut rows);
    market_profile(&mut rows);
    let _ = std::fs::remove_dir_all(&home);

    match tsv {
        true => print_tsv(&rows),
        false => print_table(&rows),
    }
}

// ---------------------------------------------------------------------------
// Startup
// ---------------------------------------------------------------------------

/// The work between typing `omacharts` and having a chart to look at.
///
/// Which is the definition this settles on, and it is worth saying why.
/// "Process start to window mapped" and "to the first frame" are both
/// dominated by GTK and the renderer — a constant this app pays and cannot
/// change — so measuring either would mostly track the machine. What is left
/// is every piece of work the app does before a chart is on screen, and that
/// is what these rows are, one per piece. A regression names itself.
///
/// It is the already-installed launch rather than the first one ever: the
/// database exists, the watchlists are seeded, an arrangement is stored and
/// there are bars in the cache. That is the launch somebody does every day.
fn startup(home: &Path, rows: &mut Vec<Row>) {
    let path = home.join("omacharts.db");
    let store = fixture(&path);
    drop(store);

    rows.push(row("startup", "open the database", || {
        black_box(Store::open_at(&path).expect("a database"));
    }));

    let store = Store::open_at(&path).expect("a database");
    rows.push(row("startup", "load the theme", || {
        black_box(Theming::load(&store));
    }));
    rows.push(row("startup", "restore the arrangement", || {
        black_box(omacharts::cli::charts::Workspace::load(&store));
    }));
    rows.push(row("startup", "read 3000 bars out of the cache", || {
        black_box(store.load_bars(CACHED, Timeframe::days(1)));
    }));

    rows.push(row("startup", "index the curated instruments", || {
        black_box(omacharts::inventory::Inventory::curated());
    }));
    // On a thread, behind the first frame, and still the biggest piece of
    // work a launch does: eleven thousand listings parsed and indexed. It is
    // here because "behind the first frame" is not "free" — until it lands,
    // a symbol somebody stored cannot be resolved.
    rows.push(row("startup", "index every listing", || {
        black_box(omacharts::inventory::everything());
    }));

    let bars = bench::series(3_000);
    let indicators: Vec<Indicator> = [Kind::Volume, Kind::Sma, Kind::Ema, Kind::Rsi]
        .into_iter()
        .enumerate()
        .map(|(at, kind)| Indicator::new(at as u32 + 1, kind))
        .collect();
    rows.push(row("startup", "first indicator pass over 3000 bars", || {
        for indicator in &indicators {
            black_box(indicators::compute(indicator, &bars, 0, Timeframe::days(1), None));
        }
    }));

    let scene = Scene::new(320, 160);
    let (surface, cr) = canvas();
    rows.push(row("startup", "first frame, 160 bars", || {
        scene.view_frame(&cr, WIDTH, HEIGHT);
        surface.flush();
    }));
}

/// A database that looks like somebody's, rather than an empty one.
///
/// The default watchlists, three chartbooks of four charts each, and a series
/// in the price cache. An empty database opens faster than anybody's real one
/// and would make every row below it look better than it is.
fn fixture(path: &Path) -> Store {
    let store = Store::open_at(path).expect("a database");
    store.seed_watchlist_if_empty(omacharts::ui::watchlist::DEFAULTS);
    // Where an app that has saved once keeps it: in the list of windows,
    // as the first window's, since there have been several, and on its own
    // before. Both, and as plain settings, so that the revision this is
    // compared with builds this same harness and reads its own.
    store.set_setting("workspace", &arrangement());
    store.set_setting("windows", &format!(r#"[{{"id":1,"title":null,"workspace":{}}}]"#, arrangement()));
    store.write_bars(CACHED, Timeframe::days(1), &bench::series(3_000));
    store
}

/// Three chartbooks of four charts, as the window writes them.
///
/// Hand-written rather than built through `Workspace`, because the shape this
/// has to be is the shape the window stores — and a fixture that went through
/// the reader would agree with the reader by construction.
fn arrangement() -> String {
    let books: Vec<String> = ["Macro", "Semis", "Energy"]
        .into_iter()
        .enumerate()
        .map(|(at, name)| {
            let base = at as u32 * 4 + 1;
            let panes: Vec<String> = ["SPY", "QQQ", "NVDA", "CL"]
                .into_iter()
                .enumerate()
                .map(|(n, symbol)| {
                    format!(
                        r#"{{"id":{},"symbol":"{symbol}","suffix":null,"timeframe":"1D",
                            "indicators":[{{"id":1,"kind":"volume"}},
                                          {{"id":2,"kind":"sma","params":{{"period":200}}}}],
                            "bar_style":"candle","session":"extended","show_grid":true,
                            "linked":1,"shows_drawings":true,"sends_drawings":true,
                            "drawing_uid":"","drawings":[],"auto_scale":true}}"#,
                        base + n as u32
                    )
                })
                .collect();
            format!(
                r#"{{"name":"{name}","focused":{base},
                     "layout":{{"split":{{"horizontal":true,"ratio":0.5,
                       "first":{{"split":{{"horizontal":false,"ratio":0.5,
                         "first":{{"leaf":{}}},"second":{{"leaf":{}}}}}}},
                       "second":{{"split":{{"horizontal":false,"ratio":0.5,
                         "first":{{"leaf":{}}},"second":{{"leaf":{}}}}}}}}}}},
                     "panes":[{}],"watchlist":1,"sidebar_shown":true,
                     "sidebar_width":280,"maximized":null}}"#,
                base,
                base + 1,
                base + 2,
                base + 3,
                panes.join(",")
            )
        })
        .collect();
    format!(r#"{{"books":[{}],"active":0}}"#, books.join(","))
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// What a frame costs: the body a pan or a zoom repaints, and the crosshair
/// layer a pointer motion repaints.
///
/// The same scenarios `frame_bench` tables, drawn through the same `Scene`, so
/// the two cannot drift apart. The difference is what comes out: a mean over
/// half a second there, for somebody reading it; the cheapest run and the
/// allocations here, for a machine comparing two revisions.
fn drawing(rows: &mut Vec<Row>) {
    for charts in [1usize, 4] {
        for bars in SCREENFULS {
            let mut scene = Scene::new(bars * 2, bars);
            let tiles = tiles(charts);
            scene.point_at(tiles[0].2, tiles[0].3, 0.5, 0.45);
            let (surface, cr) = canvas();

            let frame = |paint: &dyn Fn(&cairo::Context, f64, f64)| {
                for (x, y, w, h) in &tiles {
                    cr.save().ok();
                    cr.rectangle(*x, *y, *w, *h);
                    cr.clip();
                    cr.translate(*x, *y);
                    paint(&cr, *w, *h);
                    cr.restore().ok();
                }
                surface.flush();
            };

            rows.push(row("draw", &format!("pan/zoom frame, {bars} bars x{charts}"), || {
                frame(&|cr, w, h| scene.view_frame(cr, w, h));
            }));
            rows.push(row("draw", &format!("crosshair frame, {bars} bars x{charts}"), || {
                frame(&|cr, w, h| scene.pointer_frame(cr, w, h));
            }));
        }
    }

    // A frame carrying the two indicators that draw something the others do
    // not: a shaded envelope over the price, and a histogram in a strip. Both
    // are new draw-path code, so both are covered from the day they land
    // rather than the day somebody notices a frame got slower.
    if let Some(mut scene) = Scene::of(3_000, 1_500, &["volume", "bollinger", "macd"]) {
        scene.point_at(WIDTH, HEIGHT, 0.5, 0.45);
        let (surface, cr) = canvas();
        rows.push(row("draw", "pan/zoom frame, bollinger and macd, 1500 bars", || {
            scene.view_frame(&cr, WIDTH, HEIGHT);
            surface.flush();
        }));
    }

    // A chart with a position held: its line and label drawn with every
    // frame of the chart, and the layer its breath is on, which is drawn
    // beside the chart and so is not in a cairo frame at all.
    let mut scene = Scene::new(3_000, 1_500);
    scene.hold_position();
    scene.point_at(WIDTH, HEIGHT, 0.5, 0.45);
    let (surface, cr) = canvas();
    rows.push(row("draw", "pan/zoom frame, a position held, 1500 bars", || {
        scene.view_frame(&cr, WIDTH, HEIGHT);
        surface.flush();
    }));
    rows.push(row("draw", "crosshair frame, a position held, 1500 bars", || {
        scene.pointer_frame(&cr, WIDTH, HEIGHT);
        surface.flush();
    }));

    // A volume profile over the price, at each edge: aligned right with room
    // open past the last bar, the session still forming is drawn there.
    for (align, room) in [("left", 0usize), ("right", 150)] {
        if let Some(mut scene) = Scene::of(3_000, 1_500, &["volume_profile"]) {
            scene.restyle(|indicator| {
                let Ok(mut params) = serde_json::to_value(&indicator.params) else { return };
                params["align"] = serde_json::json!(align);
                params["width"] = serde_json::json!(0.6);
                if let Ok(params) = serde_json::from_value(params) {
                    indicator.params = params;
                }
            });
            scene.open_room(room);
            scene.point_at(WIDTH, HEIGHT, 0.5, 0.45);
            let (surface, cr) = canvas();
            rows.push(row("draw", &format!("pan/zoom frame, volume profile {align}, 1500 bars"), || {
                scene.view_frame(&cr, WIDTH, HEIGHT);
                surface.flush();
            }));
        }
    }

    // A volume profile drawn over the whole screen, at the automatic count
    // and at the finest a hand can ask for: the rows are what its frame
    // paints, and a span this wide is where they are most. Then what
    // dividing a span costs, over a span far wider than any screen.
    for (count, label) in [(None, "automatic rows"), (Some(800), "800 rows")] {
        if let Some(mut scene) = Scene::of(3_000, 1_500, &[]) {
            scene.draw_profile(count);
            scene.point_at(WIDTH, HEIGHT, 0.5, 0.45);
            let (surface, cr) = canvas();
            rows.push(row(
                "draw",
                &format!("pan/zoom frame, drawn volume profile, {label}, 1500 bars"),
                || {
                    scene.view_frame(&cr, WIDTH, HEIGHT);
                    surface.flush();
                },
            ));
        }
    }
    let span = bench::series(100_000);
    rows.push(row(
        "draw",
        "compute drawn volume profile over 100000 bars",
        || {
            black_box(indicators::profile::of_span(&span, 0, None, 0.7, None));
        },
    ));

    // What one indicator's arithmetic costs over a long series, which is what
    // every tick pays and what the first frame of a chart pays. A row each
    // rather than one pass over all of them, because the question a regression
    // raises is always which one — and RSI is in the list so that the two new
    // ones are read beside something whose cost is already known. Every
    // indicator computed bar by bar has a row, so a change to the shared
    // arithmetic is measured where each of them pays for it.
    for bars in [10_000usize, 100_000] {
        let series = bench::series(bars);
        for key in ["rsi", "bollinger", "macd", "sma", "ema", "vwap", "atr", "stochastic", "cvd", "volume"] {
            let Some(indicator) = named(key) else { continue };
            rows.push(row("draw", &format!("compute {key} over {bars} bars"), || {
                black_box(indicators::compute(&indicator, &series, 0, Timeframe::days(1), None));
            }));
        }
    }
}

/// An indicator named the way the store and the command line name it.
///
/// By key rather than by variant for the reason [`Scene::of`] gives: this file
/// is copied onto the revision the branch came off and built there, so naming
/// a variant the branch added would fail that build and lose the comparison
/// for every other row too. `None` on a revision that has never heard of it,
/// and the scenario is simply missing from that side.
fn named(key: &str) -> Option<Indicator> {
    let kind = Kind::ALL.into_iter().find(|kind| kind.key() == key)?;
    Some(Indicator::new(1, kind))
}

/// Where each chart sits when `charts` of them share the window. One fills it;
/// four make a 2x2, which is the arrangement people actually open.
fn tiles(charts: usize) -> Vec<(f64, f64, f64, f64)> {
    let across = if charts > 1 { 2 } else { 1 };
    let down = charts.div_ceil(across);
    let (w, h) = (WIDTH / across as f64, HEIGHT / down as f64);
    (0..charts)
        .map(|at| ((at % across) as f64 * w, (at / across) as f64 * h, w, h))
        .collect()
}

/// The market profile's rows, and the profile ticks they are read against.
/// Together, after the other rows: a revision that has no market profile
/// skips them.
fn market_profile(rows: &mut Vec<Row>) {
    // A market profile over the price, on its own and beside a volume
    // profile sharing its periods, at the width the volume profile rows
    // use; and close enough in, its rows tall enough, that its
    // letters are drawn rather than blocks.
    for (kinds, label, visible, row_ticks) in [
        (&["market_profile"][..], "market profile", 1_500usize, None),
        (&["volume_profile", "market_profile"][..], "volume and market profiles", 1_500, None),
        (&["market_profile"][..], "market profile letters", 60, Some(100)),
    ] {
        if let Some(mut scene) = Scene::of(3_000, visible, kinds) {
            scene.restyle(|indicator| {
                let Ok(mut params) = serde_json::to_value(&indicator.params) else { return };
                params["width"] = serde_json::json!(0.6);
                if let Some(ticks) = row_ticks
                    && params.get("row_ticks").is_some()
                {
                    params["row_ticks"] = serde_json::json!(ticks);
                }
                if let Ok(params) = serde_json::from_value(params) {
                    indicator.params = params;
                }
            });
            scene.point_at(WIDTH, HEIGHT, 0.5, 0.45);
            let (surface, cr) = canvas();
            rows.push(row("draw", &format!("pan/zoom frame, {label}, {visible} bars"), || {
                scene.view_frame(&cr, WIDTH, HEIGHT);
                surface.flush();
            }));
        }
    }

    // A tick into a chart with a market profile, as the one into a chart
    // of the usual furniture: the profile of the forming period is what
    // moves, so its cost is what a tick pays, however long the series.
    // And with a volume profile alone, the line the pair is read against: a
    // tick with both should cost what each costs alone, no more.
    for (kinds, label) in [
        (&["volume_profile"][..], "a volume profile"),
        (&["market_profile"][..], "a market profile"),
        (
            &["volume_profile", "market_profile"][..],
            "volume and market profiles",
        ),
    ] {
        for bars in [2_000usize, 8_000] {
            let Some(mut scene) = Scene::of(bars, 160, kinds) else {
                continue;
            };
            // Between the bar's own low and high, so every run of it does
            // the same work however many times it is taken.
            let last = scene.last_bar().expect("a series");
            let mut up = false;
            rows.push(row(
                "interact",
                &format!("tick into a chart of {bars} bars with {label}"),
                || {
                    up = !up;
                    let close = if up { last.high } else { last.low };
                    scene.tick(&[Bar { close, ..last }]);
                },
            ));
        }
    }

    for bars in [10_000usize, 100_000] {
        let series = bench::series(bars);
        let Some(indicator) = named("market_profile") else { continue };
        rows.push(row("draw", &format!("compute market_profile over {bars} bars"), || {
            black_box(indicators::compute(&indicator, &series, 0, Timeframe::days(1), None));
        }));
    }
}

// ---------------------------------------------------------------------------
// Interactivity
// ---------------------------------------------------------------------------

/// How long the app takes to answer something somebody did.
///
/// A hand on the chart, a character typed into the search box, a tick arriving
/// from the provider, a command typed at a terminal. Each is work that runs on
/// the main loop between an event and the next frame, so each is a place where
/// the app stops feeling immediate.
fn interactivity(home: &Path, rows: &mut Vec<Row>) {
    // A hand on the chart. The hit test walks every drawing, so the number of
    // them is the axis that matters, not the number of bars.
    for marks in [0usize, 50, 200] {
        let mut scene = Scene::new(3_000, 1_500);
        scene.point_at(WIDTH, HEIGHT, 0.5, 0.45);
        scene.mark_up(marks);
        rows.push(row("interact", &format!("pointer motion, {marks} drawings"), || {
            black_box(scene.motion(WIDTH, HEIGHT));
        }));
    }

    // A character typed into the search box, against the index the window has
    // once the long tail has landed. One character is the worst case: it
    // matches the most and narrows the least.
    let index: SearchIndex = omacharts::inventory::everything();
    for query in ["n", "nvi", "semiconductor"] {
        rows.push(row("interact", &format!("search {:?}", query), || {
            black_box(index.search(query, 10));
        }));
    }

    // A tick arriving. Per frame rather than per tick — the window coalesces
    // what waited — and the cost is the tail in place and the indicators
    // recomputed over the whole series.
    for bars in [2_000usize, 8_000] {
        let mut scene = Scene::new(bars, 160);
        let last = scene.last_bar().expect("a series");
        let mut close = last.close;
        rows.push(row("interact", &format!("tick into a chart of {bars} bars"), || {
            close += 0.01;
            scene.tick(&[Bar { close, ..last }]);
        }));
    }

    // A command. With a window open these run on its main loop, so what a
    // command costs is what the window stops doing while it runs. The bar
    // widget sends one every couple of minutes without anybody asking.
    let store = Store::open_at(&home.join("omacharts.db")).expect("a database");
    for args in [
        ["omacharts", "watchlist", "list"].as_slice(),
        ["omacharts", "watchlist", "show"].as_slice(),
        ["omacharts", "symbol", "search", "nvidia"].as_slice(),
    ] {
        let owned: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        rows.push(row("interact", &format!("command `{}`", args[1..].join(" ")), || {
            let outcome = omacharts::cli::run(&owned, &store, None, &omacharts::cli::Here);
            assert_eq!(outcome.code, 0, "{}", outcome.err);
        }));
    }
}

// ---------------------------------------------------------------------------
// Trading
// ---------------------------------------------------------------------------

/// What saved trading logins cost the main loop: reading Trading again,
/// which the window does on every push, and starting a sign-in, which a
/// launch does after its first frame.
///
/// Behind the `fakes` feature, because the trading service here is the fake one, and
/// because a revision from before trading has nothing to read: built
/// without the feature, as that revision is, these rows are simply missing
/// from its side. `bin/perf-compare` turns it on where the tree has it.
///
/// The sign-in sleeps on its thread, as a network would. What the row
/// measures is the dispatch on this one, which must not wait for it, and it
/// counts only this thread's allocations, since the sign-ins finishing on
/// theirs land at no fixed point in a run.
#[cfg(feature = "fakes")]
fn trading(home: &Path, rows: &mut Vec<Row>) {
    use omacharts::trading::fake::{FakeService, Kept};
    use omacharts::trading::{self, TradingService, Desk, Registry, Typed, View};
    use std::sync::Arc;

    let store = Store::open_at(&home.join("trading.db")).expect("a database");
    // Harness only: bin/perf-compare runs this file on older revisions too, which read this setting before trading.
    store.set_setting_bool("feature.trading", true);
    omacharts::features::adopt(&store);
    let typed = |name: &str| Typed {
        service: "fake".into(),
        name: name.into(),
        user: "someone".into(),
        password: "not a password".into(),
        values: Vec::new(),
    };
    for name in ["Demo", "Practice"] {
        trading::add_login(&store, &Kept::default(), &typed(name)).expect("a login");
    }

    // Both signed in and refreshed, each holding a position and a day of
    // orders, as a desk is once the sign-ins have landed.
    let fake = Arc::new(FakeService::listed());
    let desk = Desk::new(Registry::of(vec![fake.clone()]));
    let logins = trading::logins(&store);
    for login in &logins {
        fake.held.lock().unwrap().insert(login.name.clone(), a_day_of_orders());
        assert!(desk.begin(&login.id));
        let session = fake.sign_in(login, desk.waker(&login.id)).expect("signed in");
        session.refresh().expect("refreshed");
        desk.opened(&login.id, Ok(session));
    }
    rows.push(row("trading", "read the trading view, two logins", || {
        let mut view = View::load(&store);
        view.book = desk.book(&view.logins);
        black_box(view);
    }));

    let slow = Arc::new(FakeService { takes: Duration::from_millis(10), ..FakeService::listed() });
    let desk = Desk::new(Registry::of(vec![slow]));
    let saved = &logins[..1];
    rows.push(row_on_this_thread("trading", "dispatch sign-in for a saved login", || {
        desk.sign_in_saved(saved);
        // Let it go, so the next run starts one again.
        desk.end(&saved[0].id);
    }));
    // The sign-ins still sleeping finish before anything else is counted.
    std::thread::sleep(Duration::from_millis(50));
}

/// A book a trading day might leave: a position held, an order working and
/// a dozen done, each with its fill.
#[cfg(feature = "fakes")]
fn a_day_of_orders() -> omacharts::trading::Book {
    use omacharts::trading::*;
    let order = |at: i64, stage: Stage| Order {
        account: "FAKE-1".into(),
        basket_id: format!("B{at}"),
        contract: "ESZ6".into(),
        exchange: "CME".into(),
        side: if at % 2 == 0 { Side::Buy } else { Side::Sell },
        qty: 1,
        filled: u32::from(stage == Stage::Filled),
        kind: OrderKind::Limit,
        price: Some(7_600.0 + at as f64),
        status: stage.into(),
        fill_price: (stage == Stage::Filled).then_some(7_600.0 + at as f64),
        fills: match stage {
            Stage::Filled => vec![Fill { basket: format!("B{at}"), at, qty: 1, price: 7_600.0 + at as f64 }],
            _ => Vec::new(),
        },
        at,
        tag: Some(format!("omacharts:{at}")),
        tick: Some(0.25),
    };
    let mut orders: Vec<Order> = (1..=12).map(|at| order(at, Stage::Filled)).collect();
    orders.push(order(13, Stage::Working));
    orders.reverse();
    Book {
        orders,
        positions: vec![Position {
            account: "FAKE-1".into(),
            contract: "ESZ6".into(),
            exchange: "CME".into(),
            net: 1,
            avg: Some(7_611.0),
            open_pnl: Some(12.5),
            tick: Some(0.25),
            point: Some(50.0),
        }],
        ..Book::default()
    }
}

// ---------------------------------------------------------------------------
// Measuring
// ---------------------------------------------------------------------------

/// One scenario's three numbers.
struct Row {
    area: &'static str,
    scenario: String,
    /// The cheapest run, in nanoseconds.
    ns: u64,
    allocs: u64,
    bytes: u64,
}

/// Measure `work` and make a row of it.
///
/// The cheapest run rather than the mean, and this is the whole reason the
/// table is trustworthy on a shared runner: another tenant on the core can
/// only ever make a sample slower, never faster, so the minimum over a few
/// hundred runs converges on what the work costs while the mean converges on
/// how busy the machine was.
fn row(area: &'static str, scenario: &str, work: impl FnMut()) -> Row {
    measure(area, scenario, work, || (ALLOCS.load(Ordering::Relaxed), BYTES.load(Ordering::Relaxed)))
}

/// [`row`], counting only what this thread allocates: for work that hands
/// some of itself to threads of its own, which allocate when they get to
/// it rather than at any fixed point in a run.
#[cfg_attr(not(feature = "fakes"), allow(dead_code))]
fn row_on_this_thread(area: &'static str, scenario: &str, work: impl FnMut()) -> Row {
    measure(area, scenario, work, || MINE.with(|mine| mine.get()))
}

fn measure(area: &'static str, scenario: &str, mut work: impl FnMut(), counted: impl Fn() -> (u64, u64)) -> Row {
    let warm = Instant::now();
    let mut runs = 0u32;
    while warm.elapsed() < WARMUP || runs < 2 {
        work();
        runs += 1;
    }

    // Counted around one run, after the warm-up, so a table built on first use
    // or a `Vec` that has grown to its working size is not charged to the
    // scenario. Exact, and the same on every machine.
    let (allocs, bytes) = counted();
    work();
    let (now_allocs, now_bytes) = counted();
    let (allocs, bytes) = (now_allocs - allocs, now_bytes - bytes);

    let mut best = u64::MAX;
    let started = Instant::now();
    let mut runs = 0u32;
    while started.elapsed() < MEASURE || runs < 3 {
        let one = Instant::now();
        work();
        best = best.min(one.elapsed().as_nanos() as u64);
        runs += 1;
    }
    Row { area, scenario: scenario.to_string(), ns: best, allocs, bytes }
}

/// An image surface the size of a window, and a context on it.
fn canvas() -> (cairo::ImageSurface, cairo::Context) {
    let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, WIDTH as i32, HEIGHT as i32)
        .expect("an image surface the size of a window");
    let cr = cairo::Context::new(&surface).expect("a cairo context");
    (surface, cr)
}

/// A directory of our own to be `HOME` in, at a fixed path.
///
/// Fixed rather than unique so that two runs of this table — which is what a
/// comparison is — use paths of the same length. A longer temp directory name
/// is a longer string allocated, and the allocation counts are compared to the
/// byte.
fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join("omacharts-perf");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".local/share")).expect("a scratch directory");
    dir
}

// ---------------------------------------------------------------------------
// Reporting
// ---------------------------------------------------------------------------

/// What `bin/perf-compare` reads: one row per line, four fields, no header.
fn print_tsv(rows: &[Row]) {
    for row in rows {
        println!("{}\t{}\t{}\t{}\t{}", row.area, row.scenario, row.ns, row.allocs, row.bytes);
    }
}

fn print_table(rows: &[Row]) {
    let width = rows.iter().map(|row| row.scenario.len()).max().unwrap_or(0);
    println!("{WIDTH:.0}x{HEIGHT:.0}, release, best of many\n");
    println!(
        "{:<9}  {:<width$}  {:>12}  {:>9}  {:>12}",
        "area", "scenario", "best", "allocs", "bytes"
    );
    for row in rows {
        println!(
            "{:<9}  {:<width$}  {:>12}  {:>9}  {:>12}",
            row.area,
            row.scenario,
            took(row.ns),
            row.allocs,
            row.bytes
        );
    }
}

/// A duration in whichever unit reads as a number rather than as a column of
/// zeroes.
fn took(ns: u64) -> String {
    match ns {
        ns if ns < 10_000 => format!("{ns} ns"),
        ns if ns < 10_000_000 => format!("{:.1} us", ns as f64 / 1_000.0),
        ns => format!("{:.2} ms", ns as f64 / 1_000_000.0),
    }
}

// ---------------------------------------------------------------------------
// Counting allocations
// ---------------------------------------------------------------------------

static ALLOCS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// The same two, for the thread doing the allocating alone.
    static MINE: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
}

/// Count one allocation of `size` bytes, in all and on this thread.
fn count(size: usize) {
    ALLOCS.fetch_add(1, Ordering::Relaxed);
    BYTES.fetch_add(size as u64, Ordering::Relaxed);
    // Gone already on a thread that is ending: counted in all, then.
    let _ = MINE.try_with(|mine| {
        let (allocs, bytes) = mine.get();
        mine.set((allocs + 1, bytes + size as u64));
    });
}

/// The system allocator, counting as it goes.
///
/// This is the half of the table a shared CI runner cannot move. For a
/// deterministic workload the counts come out identical on every machine and
/// every run, so a change in one is a change in the code and nothing else —
/// which is why `bin/perf-compare` fails a build on these and not on the
/// clock. They also catch the shapes that make this app slow and that a
/// wall-clock number hides in the noise: an allocation inside a per-bar loop,
/// a map rebuilt in a draw callback, a `Vec` collected once per frame where
/// once per redraw would do.
///
/// What it does not see is cairo's own allocations: the drawing calls into C,
/// which has a malloc of its own. So these counts are about the code in this
/// repository, which is the code a pull request changes.
struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    /// Counted as an allocation of the new size, which is what it is: a
    /// growing `Vec` that reallocates eight times has done eight allocations,
    /// and a loop that grows one is exactly the shape worth catching.
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count(new_size);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static COUNTED: Counting = Counting;
