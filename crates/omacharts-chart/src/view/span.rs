//! The time range tool: a stretch of time dragged across the whole chart,
//! handed to whoever embeds it.
//!
//! Only time is chosen, so the shade runs from the top of the stack to the
//! bottom, strips and all, and it goes from bar to bar: what is lit is
//! exactly the bars that are taken. The chart does nothing with them itself.
//! It says which moments they cover and keeps them lit until told otherwise.

use gtk::cairo;
use omacharts_engine::ladders::Days;

use super::{colors, layout, Drag, Layout, State};

/// When bars open and end. A bar of a day or longer is stamped with its date
/// or its session's open, depending on the feed, and lasts its trading days:
/// a future's begins the evening before, so its stamp alone says neither.
struct Times<'a> {
    state: &'a State,
    days: Option<Days>,
}

impl Times<'_> {
    fn of(state: &State) -> Times<'_> {
        let days = match state.timeframe.is_intraday() {
            true => None,
            false => state.instrument.as_ref().map(Days::new),
        };
        Times { state, days }
    }

    fn opens(&self, ts: i64) -> i64 {
        self.days.as_ref().map_or(ts, |days| days.start(ts.div_euclid(86_400)))
    }

    /// When the bar at `at` ends: its length on, or for one built from
    /// trades, which has none, when the next opens. The newest of those is
    /// still open.
    fn ends(&self, at: usize) -> i64 {
        let bars = &self.state.bars;
        let next = bars.get(at + 1).map(|bar| self.opens(bar.ts));
        if self.state.timeframe.is_built() {
            return next.unwrap_or(i64::MAX);
        }
        let end = self.opens(self.state.timeframe.shift(bars[at].ts, 1));
        next.map_or(end, |next| end.min(next))
    }
}

/// The bars `from` to `to` (not including it) reach into, by their indexes:
/// a bar counts when any of the time it lasts is in there, so an hour is
/// taken for any minute of it.
pub(super) fn reaching(state: &State, from: i64, to: i64) -> std::ops::Range<usize> {
    let times = Times::of(state);
    let end = state.bars.partition_point(|bar| times.opens(bar.ts) < to);
    let after = state.bars.partition_point(|bar| times.opens(bar.ts) <= from);
    let start = match after.checked_sub(1) {
        Some(at) if times.ends(at) > from => at,
        _ => after,
    };
    start.min(end)..end
}

/// A screenful, in bars: no fewer than the first however far in the chart is
/// zoomed, and no more than the second however far out.
const SCREENFUL: (usize, usize) = (50, 300);

/// The bars [`reaching`] into a stretch of time with the ones around them,
/// for a chart whose own bars are so long that the stretch alone says little.
/// The bars on screen where they hold the stretch and are a screenful; else a
/// screenful leading up to its end.
pub(super) fn around(state: &State, from: i64, to: i64) -> std::ops::Range<usize> {
    let wanted = reaching(state, from, to);
    let (first, count) = state.slice();
    let shown = first.min(state.bars.len())..(first + count).min(state.bars.len());
    let (least, most) = SCREENFUL;
    if shown.start <= wanted.start && wanted.end <= shown.end && (least..=most).contains(&shown.len()) {
        return shown;
    }
    let screenful = shown.len().clamp(least, most);
    wanted.start.min(wanted.end.saturating_sub(screenful))..wanted.end
}

/// The stretch of time the bars of `range` last, first to last: from the
/// moment the first opens to the one the last ends.
pub(super) fn lasting(state: &State, range: std::ops::Range<usize>) -> Option<(i64, i64)> {
    let last = range.end.checked_sub(1).filter(|last| *last >= range.start)?;
    let (first, newest) = (state.bars.get(range.start)?, state.bars.get(last)?);
    // The newest bar built from trades has no end yet: a second past its
    // opening is enough to take it.
    let times = Times::of(state);
    let end = match times.ends(last) {
        i64::MAX => newest.ts + 1,
        end => end,
    };
    Some((times.opens(first.ts), end))
}

impl State {
    /// A press with the tool in hand, anywhere on the plot or its strips:
    /// says whether it was one.
    pub(super) fn span_press(&mut self, width: f64, height: f64, x: f64, y: f64) -> bool {
        let plan = layout(self, width, height);
        let inside = (plan.plot_x..=plan.plot_x + plan.plot_w).contains(&x)
            && (plan.top..=plan.top + plan.total_h).contains(&y);
        if !self.span_armed || !inside || self.bars.is_empty() {
            return false;
        }
        self.drag = Some(Drag::Span { from: x, to: x });
        true
    }

    /// The bars under a drag from `from` to `to`, in pixels across a chart
    /// `width` by `height`: none when it covers only the empty room before
    /// the first bar or after the last.
    fn span_bars(&self, plan: &Layout, from: f64, to: f64) -> Option<(usize, usize)> {
        let bar_w = plan.plot_w / self.columns().max(1) as f64;
        // The right edge belongs to the last column, not one past it.
        let column = |x: f64| {
            let x = x.clamp(plan.plot_x, plan.plot_x + plan.plot_w - 1e-6);
            self.left_edge() + ((x - plan.plot_x) / bar_w).floor() as i64
        };
        let last = self.bars.len() as i64 - 1;
        let (left, right) = (column(from.min(to)), column(from.max(to)));
        (left <= last && right >= 0).then(|| (left.max(0) as usize, right.min(last) as usize))
    }

    /// The hand lets go. With bars under it the tool is put down and they
    /// stay lit: the moment the first opens, and the one the last ends. A
    /// press that did not travel, or one over no bars, leaves it in hand.
    pub(super) fn span_release(&mut self, width: f64, height: f64, from: f64, to: f64, least: f64) -> Option<(i64, i64)> {
        if (to - from).abs() < least {
            return None;
        }
        let (first, last) = self.span_bars(&layout(self, width, height), from, to)?;
        let span = lasting(self, first..last + 1)?;
        self.span_armed = false;
        self.span = Some(span);
        Some(span)
    }

    /// The bars to shade: under the hand while it drags, those kept lit, or
    /// with the tool in hand and nothing pressed, the bar a drag would start at.
    fn span_lit(&self, plan: &Layout) -> Option<(usize, usize)> {
        if let Some(Drag::Span { from, to }) = self.drag {
            return self.span_bars(plan, from, to);
        }
        if self.span_armed {
            let (x, y) = self.pointer?;
            let over = (plan.plot_x..=plan.plot_x + plan.plot_w).contains(&x) && (plan.top..=plan.top + plan.total_h).contains(&y);
            return over.then(|| self.span_bars(plan, x, x)).flatten();
        }
        let (from, to) = self.span?;
        let range = reaching(self, from, to);
        (!range.is_empty()).then(|| (range.start, range.end - 1))
    }
}

pub(super) fn draw(cr: &cairo::Context, state: &State, plan: &Layout) {
    let Some((first, last)) = state.span_lit(plan) else { return };
    let bar_w = plan.plot_w / state.columns().max(1) as f64;
    let edge = |index: i64| plan.plot_x + (index - state.left_edge()) as f64 * bar_w;
    let (left, right) = (edge(first as i64), edge(last as i64 + 1));
    cr.save().ok();
    cr.rectangle(plan.plot_x, plan.top, plan.plot_w, plan.total_h);
    cr.clip();
    // Stronger once let go: it is then seen through a dialog's dimming.
    let strength = if state.span.is_some() { 0.3 } else { 0.12 };
    colors::set_source_alpha(cr, &state.theme.ui.accent, strength);
    cr.rectangle(left, plan.top, right - left, plan.total_h);
    let _ = cr.fill();
    colors::set_source_alpha(cr, &state.theme.ui.accent, 0.7);
    cr.set_line_width(1.0);
    for x in [left.round() + 0.5, right.round() - 0.5] {
        cr.move_to(x, plan.top);
        cr.line_to(x, plan.top + plan.total_h);
    }
    let _ = cr.stroke();
    cr.restore().ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use omacharts_engine::{Bar, Timeframe};

    const W: f64 = 900.0;
    const H: f64 = 500.0;
    const HOUR: i64 = 3600;
    const START: i64 = 1_800_000_000;

    /// `count` hourly bars, a hundred columns of them on screen.
    fn charted(count: i64) -> State {
        let theme = omacharts_engine::theme::builtin_themes().into_iter().next().expect("a built-in theme");
        let scheme = omacharts_engine::theme::theme_bars(&theme);
        let mut state = State::blank(theme, scheme);
        state.timeframe = Timeframe { count: 1, unit: omacharts_engine::bars::Unit::Hour };
        state.bars = (0..count)
            .map(|i| Bar { ts: START + i * HOUR, open: 1.0, high: 2.0, low: 0.5, close: 1.5, volume: 1.0 })
            .collect();
        state.visible = 100;
        state.span_armed = true;
        state
    }

    /// The middle of the column bar `index` is drawn in.
    fn x_of(state: &State, index: i64) -> f64 {
        let plan = layout(state, W, H);
        plan.plot_x + ((index - state.left_edge()) as f64 + 0.5) * plan.plot_w / state.columns() as f64
    }

    #[test]
    fn a_drag_takes_whole_bars_either_way_round() {
        for back in [false, true] {
            let mut state = charted(300);
            let (a, b) = (x_of(&state, 220), x_of(&state, 229));
            let (a, b) = if back { (b, a) } else { (a, b) };
            assert!(state.span_press(W, H, a, 60.0));
            state.drag = None;
            assert_eq!(state.span_release(W, H, a, b, 8.0), Some((START + 220 * HOUR, START + 230 * HOUR)));
            assert!(!state.span_armed, "put down");
            assert_eq!(state.span_lit(&layout(&state, W, H)), Some((220, 229)), "and kept lit");
        }
    }

    #[test]
    fn a_click_or_empty_room_takes_nothing_and_keeps_the_tool() {
        let mut state = charted(300);
        let x = x_of(&state, 220);
        assert_eq!(state.span_release(W, H, x, x + 3.0, 8.0), None);
        // Past the last bar there is only the resting margin.
        let (a, b) = (x_of(&state, 301), x_of(&state, 304));
        assert_eq!(state.span_release(W, H, a, b, 8.0), None);
        assert!(state.span_armed);
        // Dragged on into it, the range ends with the newest bar.
        let a = x_of(&state, 290);
        assert_eq!(state.span_release(W, H, a, b, 8.0), Some((START + 290 * HOUR, START + 300 * HOUR)));
    }

    #[test]
    fn a_press_over_an_axis_is_not_the_tools() {
        let mut state = charted(300);
        assert!(!state.span_press(W, H, W - 2.0, 60.0));
        assert!(!state.span_press(W, H, 60.0, H - 2.0));
        assert!(!charted(0).span_press(W, H, 60.0, 60.0), "nothing charted");
    }

    /// Ten minutes inside an hour reach that hour's bar, and a gap none.
    #[test]
    fn a_bar_counts_when_any_of_it_is_in_the_range() {
        let mut state = charted(10);
        let at = START + 3 * HOUR;
        assert_eq!(reaching(&state, at + 600, at + 1200), 3..4);
        assert_eq!(reaching(&state, at, at + HOUR), 3..4, "not the one that opens as it ends");
        assert_eq!(reaching(&state, at + 600, at + HOUR + 1), 3..5);
        assert_eq!(reaching(&state, START - 50, START), 0..0);
        assert!(reaching(&state, START + 10 * HOUR, START + 11 * HOUR).is_empty(), "after the last has ended");
        // An overnight gap after bar 3.
        for bar in &mut state.bars[4..] {
            bar.ts += 12 * HOUR;
        }
        assert!(reaching(&state, at + 2 * HOUR, at + 3 * HOUR).is_empty(), "in the gap");
    }

    /// An hour's chart asked about five minutes says the screenful they are
    /// in, or the one leading up to them where the chart looks elsewhere.
    #[test]
    fn a_longer_chart_says_what_is_around_the_range() {
        let mut state = charted(1000);
        let (first, count) = state.slice();
        let shown = first..(first + count).min(1000);
        let hour = |i: i64| (START + i * HOUR + 600, START + i * HOUR + 900);
        let (from, to) = hour(shown.start as i64 + 10);
        assert_eq!(around(&state, from, to), shown);
        let (from, to) = hour(400);
        assert_eq!(around(&state, from, to), 401 - shown.len()..401, "scrolled away from it");
        state.visible = 10;
        assert_eq!(around(&state, from, to).len(), 50, "zoomed far in");
        state.visible = 900;
        assert_eq!(around(&state, from, to), 101..401, "and far out");
        // A range longer than a screenful is said whole.
        assert_eq!(around(&state, START, START + 700 * HOUR), 0..700);
        assert!(around(&charted(0), from, to).is_empty());
    }

    /// ES's day of the 15th starts at 17:00 in Chicago on the 14th, whatever
    /// its bar is stamped; a daily bar is not its next 24 hours.
    #[test]
    fn a_daily_bar_lasts_its_trading_day() {
        let day = 86_400;
        let stamp = 1_794_700_800; // 2026-11-15T00:00Z, a Sunday; bars Mon 16 to Fri 20.
        let mut state = charted(6);
        state.timeframe = Timeframe::parse("1D").expect("daily");
        for (i, bar) in state.bars.iter_mut().enumerate() {
            bar.ts = stamp + i as i64 * day;
        }
        state.instrument = Some(omacharts_engine::Instrument {
            symbol: "ES".into(),
            name: String::new(),
            kind: omacharts_engine::InstrumentKind::FutureRoot,
            suffix: None,
            currency: None,
            tier: 0,
            session_origin: 0,
            overrides: Vec::new(),
            exchange: None,
            popularity: 0,
            local_name: None,
            formula: None,
        });
        // 17:30 to 18:00 in Chicago on Monday the 16th is Tuesday's.
        let evening = stamp + day + 23 * HOUR + 1800;
        assert_eq!(reaching(&state, evening, evening + 1800), 2..3);
        assert_eq!(reaching(&state, evening - 2 * HOUR, evening - HOUR), 1..2, "and an hour before the close, Monday's");
        assert_eq!(lasting(&state, 2..3), Some((stamp + day + 23 * HOUR, stamp + 2 * day + 23 * HOUR)));
    }

    /// A volume bar lasts until the next opens, and the newest is open yet.
    #[test]
    fn a_bar_built_from_trades_lasts_until_the_next() {
        let mut state = charted(5);
        state.timeframe = Timeframe { count: 100, unit: omacharts_engine::bars::Unit::Volume };
        assert_eq!(reaching(&state, START + HOUR + 5, START + HOUR + 6), 1..2);
        assert_eq!(reaching(&state, START + 90 * HOUR, START + 91 * HOUR), 4..5);
    }
}
