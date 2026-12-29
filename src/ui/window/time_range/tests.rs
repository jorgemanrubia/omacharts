use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::*;
use crate::ui::window::trade::tests::long_es;

/// Run the main loop until `done`, or two seconds.
fn settle(done: impl Fn() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(2);
    while !done() && Instant::now() < until {
        pump();
    }
    done()
}

fn pump() {
    while glib::MainContext::default().iteration(false) {}
    std::thread::sleep(Duration::from_millis(5));
}

fn command(window: &Rc<Window>, line: &str) -> (u8, String) {
    let args: Vec<String> = std::iter::once("omacharts").chain(line.split(' ')).map(String::from).collect();
    let ran = crate::cli::run(&args, &window.store, Some(window), &crate::cli::Here);
    (ran.code, format!("{}{}", ran.out, ran.err))
}

fn ran(window: &Rc<Window>, line: &str) -> String {
    let (code, out) = command(window, line);
    assert_eq!(code, 0, "{line}: {out}");
    out
}

/// ES on the chart, and beside it the same an hour a bar.
fn two_charts() -> (Rc<Window>, Rc<ChartPane>, Rc<ChartPane>) {
    let (window, _, _session, _) = long_es(crate::trading::Linking::AfterTheFact);
    ran(&window, "chart set --chart pos:0 --resolution 5m");
    ran(&window, "chart split horizontal --chart pos:0");
    ran(&window, "chart set --chart pos:1 --resolution 1h");
    ran(&window, "chart indicator add sma --period 3 --chart pos:0");
    ran(&window, "chart indicator add sma --period 3 --chart pos:1");
    let leaves = window.layout.borrow().leaves();
    let (near, far) = (window.pane(leaves[0]).unwrap(), window.pane(leaves[1]).unwrap());
    assert!(settle(|| near.view.bar_count() > 40 && far.view.bar_count() > 60), "no bars");
    (window, near, far)
}

/// Five bars, somewhere before the newest.
fn five(pane: &ChartPane) -> (i64, i64) {
    pane.view.with_bars(|bars| (bars[bars.len() - 20].ts, bars[bars.len() - 15].ts))
}

/// A few five-minute bars: those of the chart chosen on, and a screenful of
/// the hourly chart beside it, with the hours they are in told apart.
#[test]
fn every_chart_says_what_it_holds_over_the_range() {
    crate::ui::on_gtk(|| {
        let (window, near, _) = two_charts();
        let (from, to) = five(&near);
        let out = ran(&window, &format!("chart context --chart pos:0 --from {from} --to {to} --note why"));
        let read: Value = serde_json::from_str(&out).expect("JSON");
        assert_eq!(read["type"], "omacharts.time-range");
        assert_eq!((&read["note"], &read["selected"]), (&json!("why"), &json!("pos:0")));
        assert_eq!((read["range"]["from"].as_i64(), read["range"]["to"].as_i64()), (Some(from), Some(to)));
        let charts = read["charts"].as_array().expect("charts");
        assert_eq!(charts.iter().map(|chart| chart["selected"].as_bool()).collect::<Vec<_>>(), [Some(true), Some(false)]);

        let own = &charts[0];
        assert_eq!((&own["resolution"], &own["context"]), (&json!("5m"), &json!(false)));
        let bars = own["bars"].as_array().expect("bars");
        assert_eq!(own["in_range"]["bars"].as_u64(), Some(bars.len() as u64));
        assert!(!bars.is_empty() && bars.iter().all(|bar| (from..to).contains(&bar[0].as_i64().unwrap())));
        assert_eq!(own["fields"].as_array().map(Vec::len), bars[0].as_array().map(Vec::len));
        let sma = &own["indicators"][0];
        assert_eq!((&sma["kind"], &sma["settings"]["period"]), (&json!("sma"), &json!(3)), "{sma}");
        assert_eq!(sma["bars"].as_array().map(Vec::len), Some(bars.len()));

        let other = &charts[1];
        assert_eq!((&other["resolution"], &other["context"]), (&json!("1h"), &json!(true)));
        let hours = other["bars"].as_array().expect("bars");
        assert!(hours.len() >= 50, "a screenful, not {}", hours.len());
        let within = other["in_range"]["bars"].as_u64().expect("the hours it is in");
        assert!((1..=2).contains(&within), "{within}");
        assert!(other["in_range"]["first"].as_i64().unwrap() <= from);
        assert_eq!(other["indicators"][0]["bars"].as_array().map(Vec::len), Some(hours.len()));

        for name in ["account", "feed", "quantity", "order_template", "951"] {
            assert!(!out.contains(&format!("\"{name}\"")), "{name} went with it");
        }
    });
}

/// A note beside the range goes with it from every chart whose screen it is
/// on, and one scrolled away from both does not.
#[test]
fn the_drawings_on_screen_go_with_the_range_with_their_words() {
    crate::ui::on_gtk(|| {
        let (window, near, far) = two_charts();
        // The whole screen, however many windows other tests left on it.
        window.window.fullscreen();
        window.window.present();
        let (from, to) = five(&near);
        let at = |back: usize| near.view.with_bars(|bars| (bars[bars.len() - back].ts, bars[bars.len() - back].close));
        let (inside, beside, away) = (at(18), at(5), near.view.with_bars(|bars| (bars[0].ts, bars[0].close)));
        for ((ts, price), words) in [(inside, "inside"), (beside, "beside"), (away, "away")] {
            ran(&window, &format!("chart drawing add text --chart pos:0 --from {ts},{price} --text {words}"));
        }
        let (ts, price) = far.view.with_bars(|bars| (bars[bars.len() - 1].ts, bars[bars.len() - 1].close));
        ran(&window, &format!("chart drawing add text --chart pos:1 --from {ts},{price} --text theirs"));
        // The commands put new panes where the old ones were.
        let drawn = || {
            window.layout.borrow().leaves().iter().zip([3, 1]).all(|(id, count)| {
                window.pane(*id).is_some_and(|pane| {
                    pane.view.drawings().len() == count && pane.view.bar_count() > 40 && pane.view.area.width() > 100
                })
            })
        };
        let state = || -> Vec<(usize, usize, i32)> {
            let leaves = window.layout.borrow().leaves();
            let panes = leaves.iter().filter_map(|id| window.pane(*id));
            panes.map(|pane| (pane.view.drawings().len(), pane.view.bar_count(), pane.view.area.width())).collect()
        };
        assert!(settle(drawn), "not drawn: {:?}", state());
        let out = ran(&window, &format!("chart context --chart pos:0 --from {from} --to {to}"));
        let read: Value = serde_json::from_str(&out).expect("JSON");
        let said = |chart: usize| -> Vec<(String, bool, bool)> {
            let drawings = read["charts"][chart]["drawings"].as_array().expect("drawings");
            let flag = |one: &Value, name: &str| one[name].as_bool().expect("said");
            drawings
                .iter()
                .map(|one| (one["text"]["words"].as_str().unwrap().to_string(), flag(one, "in_range"), flag(one, "on_screen")))
                .collect()
        };
        assert_eq!(said(0), [("inside".into(), true, true), ("beside".into(), false, true)]);
        assert_eq!(said(1), [("theirs".into(), false, true)]);

        // Hidden on the chart, only what is in the range is left to say.
        ran(&window, "chart set --chart pos:0 --drawings off");
        let hidden = || window.pane(window.layout.borrow().leaves()[0]).is_some_and(|pane| !pane.view.show_drawings());
        assert!(settle(hidden), "still shown");
        let out = ran(&window, &format!("chart context --chart pos:0 --from {from} --to {to}"));
        let read: Value = serde_json::from_str(&out).expect("JSON");
        let drawings = read["charts"][0]["drawings"].as_array().expect("drawings");
        assert_eq!(drawings.len(), 1);
        assert_eq!((&drawings[0]["text"]["words"], &drawings[0]["on_screen"]), (&json!("inside"), &json!(false)));
        window.window.destroy();
    });
}

/// What each chart is made of goes too, whole enough to build it again: the
/// arrangement, the indicators, and a drawing with the look it has here.
#[test]
fn the_charts_can_be_built_again_from_what_is_copied() {
    crate::ui::on_gtk(|| {
        let (window, near, _) = two_charts();
        let (from, to) = five(&near);
        let price = near.view.with_bars(|bars| bars[bars.len() - 18].close);
        ran(&window, &format!("chart drawing add rect --chart pos:0 --from {from},{price} --to {to},{}", price + 5.0));
        let near = || window.pane(window.layout.borrow().leaves()[0]);
        assert!(settle(|| near().is_some_and(|pane| pane.view.drawings().len() == 1 && pane.view.bar_count() > 40)), "not drawn");
        let out = ran(&window, &format!("chart context --chart pos:0 --from {from} --to {to}"));
        let read: Value = serde_json::from_str(&out).expect("JSON");

        let split = &read["layout"]["split"];
        assert_eq!((&split["horizontal"], &split["first"], &split["second"]), (&json!(true), &json!({"chart": "pos:0"}), &json!({"chart": "pos:1"})));
        assert!(split["ratio"].as_f64().is_some_and(|ratio| (0.0..1.0).contains(&ratio)));

        let setup = &read["charts"][0]["setup"];
        let view = &near().unwrap().view;
        let indicators: Vec<omacharts_engine::Indicator> = serde_json::from_value(setup["indicators"].clone()).expect("indicators");
        assert_eq!(indicators, view.with_indicators(|drawn| drawn.iter().map(|one| one.indicator.clone()).collect::<Vec<_>>()));
        let drawings: Vec<omacharts_engine::Drawing> = serde_json::from_value(setup["drawings"].clone()).expect("drawings");
        let own = &view.drawings()[0];
        assert_eq!((drawings.len(), drawings[0].kind, drawings[0].from, drawings[0].to), (1, own.kind, own.from, own.to));
        assert_eq!((drawings[0].config, drawings[0].style.as_ref()), (None, Some(own.style(&view.configurations()))));
        assert!(setup["screen"].is_null() || setup["screen"]["from"].as_i64() < setup["screen"]["to"].as_i64());
    });
}

/// Days chosen on a daily chart: the five-minute chart beside it gives the
/// newest of what it has there, and says how much it left out.
#[test]
fn a_long_range_leaves_the_oldest_of_the_shorter_bars_out() {
    crate::ui::on_gtk(|| {
        let (window, near, _) = two_charts();
        let (first, last) = near.view.with_bars(|bars| (bars[0].ts, bars[bars.len() - 1].ts));
        let held = near.view.bar_count();
        ran(&window, "chart set --chart pos:1 --resolution 1D");
// The command can put a new pane where the old one was.
        let days = || {
            let id = window.layout.borrow().leaves()[1];
            window.pane(id).is_some_and(|far| far.view.timeframe().label() == "1D" && far.view.bar_count() > 1)
        };
        assert!(settle(days), "no days");
        let out = ran(&window, &format!("chart context --chart pos:1 --from {first} --to {}", last + 300));
        let read: Value = serde_json::from_str(&out).expect("JSON");
        assert_eq!(read["selected"], "pos:1");
        let near = &read["charts"][0];
        let kept = near["bars"].as_array().map_or(0, Vec::len);
        assert!(held > kept, "{held} bars are too few to leave any out");
        assert_eq!(kept, crate::trading::reading::MOST_BARS);
        assert_eq!(near["bars_left_out"].as_u64(), Some((held - kept) as u64));
        assert_eq!(near["in_range"]["bars"].as_u64(), Some(held as u64), "summed up whole");
        assert_eq!(near["bars"][kept - 1][0].as_i64(), Some(last), "the newest are the ones kept");
        assert_eq!(near["context"], false);
        assert_eq!(near["fills"], Value::Null, "not shown, not none");
        let day = &read["charts"][1]["bars"][0];
        assert_eq!(day[1].as_str().map(str::len), Some(10), "a date: {day}");
    });
}

/// A command that puts another symbol on the chart under the dialog leaves
/// nothing to copy of what was chosen.
#[test]
fn a_chart_changed_under_the_dialog_is_not_copied() {
    crate::ui::on_gtk(|| {
        let (window, near, _) = two_charts();
        let (from, to) = five(&near);
        window.put_on_clipboard("before");
        window.offer_time_range(near.id, from, to);
        ran(&window, "chart set --chart pos:0 --resolution 15m");
        let asked = dialog(&window);
        asked.emit_by_name::<()>("response", &[&"copy"]);
        asked.force_close();
        assert_eq!(clipboard(&window), "before");
    });
}

#[test]
fn a_range_with_nothing_in_it_or_the_wrong_way_round_is_refused() {
    crate::ui::on_gtk(|| {
        let (window, near, _) = two_charts();
        let (from, to) = five(&near);
        assert_eq!(command(&window, "chart context --from 1000 --to 2000").0, crate::cli::EXIT_NOT_FOUND);
        assert_eq!(command(&window, &format!("chart context --from {to} --to {from}")).0, crate::cli::EXIT_USAGE);
        assert_eq!(command(&window, "chart context").0, crate::cli::EXIT_USAGE);
        // With no end it runs to the end of the newest bar.
        let read: Value = serde_json::from_str(&ran(&window, &format!("chart context --chart pos:0 --from {from}"))).unwrap();
        assert_eq!(read["charts"][0]["newest_bar_included"], true);
        assert!(read["range"]["to"].as_i64().unwrap() < i64::MAX);
    });
}

fn clipboard(window: &Rc<Window>) -> String {
    let read = Rc::new(RefCell::new(None));
    let told = read.clone();
    gtk::prelude::WidgetExt::display(&window.window)
        .clipboard()
        .read_text_async(gio::Cancellable::NONE, move |text| *told.borrow_mut() = Some(text));
    assert!(settle(|| read.borrow().is_some()));
    let text = read.borrow_mut().take().and_then(Result::ok).flatten();
    text.map(String::from).unwrap_or_default()
}

fn dialog(window: &Rc<Window>) -> adw::AlertDialog {
    window.window.visible_dialog().and_downcast().expect("the dialog")
}

/// The note typed goes with it, and dismissing copies nothing.
#[test]
fn the_dialog_copies_the_range_with_its_note_or_leaves_the_clipboard() {
    crate::ui::on_gtk(|| {
        let (window, near, _) = two_charts();
        let (from, to) = five(&near);
        window.put_on_clipboard("before");
        window.offer_time_range(near.id, from, to);
        let asked = dialog(&window);
        // The key while it is up picks up nothing.
        window.arm_time_range();
        assert!(!near.view.span_armed());
        asked.emit_by_name::<()>("response", &[&"dismiss"]);
        asked.force_close();
        assert_eq!(clipboard(&window), "before");

        window.offer_time_range(near.id, from, to);
        let asked = dialog(&window);
        let frame = asked.extra_child().and_downcast::<gtk::ScrolledWindow>().expect("the note");
        let note = frame.child().and_downcast::<gtk::TextView>().expect("a text view");
        note.buffer().set_text("two\nlines");
        asked.emit_by_name::<()>("response", &[&"copy"]);
        asked.force_close();
        let read: Value = serde_json::from_str(&clipboard(&window)).expect("JSON");
        assert_eq!((&read["note"], &read["selected"]), (&json!("two\nlines"), &json!("pos:0")));
        assert_eq!(read["charts"].as_array().map(Vec::len), Some(2));
    });
}

/// The tool is one chart's at a time, and goes where the focus does.
#[test]
fn the_tool_follows_the_focus() {
    crate::ui::on_gtk(|| {
        let (window, near, far) = two_charts();
        window.focus(near.id);
        window.arm_time_range();
        assert!(near.view.span_armed());
        window.focus(far.id);
        assert!(!near.view.span_armed() && far.view.span_armed());
        assert!(far.view.cancel());
        assert!(!far.view.span_armed(), "Escape puts it down");
    });
}
