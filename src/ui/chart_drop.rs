//! Dragging a chart by its symbol or title to another place in the layout.
//!
//! Where it would land is worked out here, from the pointer and the
//! arrangement alone, and drawn as a placeholder over the charts: the very
//! rectangle the chart will take, found by making the move on a copy of the
//! arrangement and laying that out. So a drop that would change nothing
//! shows nothing, and what is shown is never a guess.
//!
//! Over another chart, its edges divide it for the moved chart and its
//! middle trades places with it. Along the outside of all the charts, the
//! moved one spans that whole side.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;

use crate::ui::pane::{Node, Placement, Side};

/// What a chart in the hand carries: which window it is from, and which
/// chart it is. A type of its own, so that nothing taking strings, a
/// chartbook tab or a watchlist row, mistakes it for something it reads.
#[derive(Clone, Copy, Debug, glib::Boxed)]
#[boxed_type(name = "OmachartsChartDrag")]
pub struct ChartDrag {
    pub window: u32,
    pub chart: u32,
}

/// A rectangle in the charts' area, in pixels: left, top, width, height.
pub type Rect = (f64, f64, f64, f64);

/// How deep a chart's edge zones reach, as a share of its width or height,
/// held between `EDGE_MIN` and `EDGE_MAX` pixels: deep enough to hit on a
/// small chart, never so deep on a large one that its middle, which trades
/// the two places, is hard to find. Trading places keeps the grid, which
/// is what is done most, so the middle is the larger part.
const EDGE_SHARE: f64 = 0.22;
const EDGE_MIN: f64 = 48.0;
const EDGE_MAX: f64 = 140.0;

/// The band along the outside of the charts where a chart is put along a
/// whole side of the arrangement.
pub const OUTER_BAND: f64 = 20.0;

/// How far past a zone's edge the pointer may stray before the next zone
/// takes over, so a hand resting on a boundary does not flicker it.
const HYSTERESIS: f64 = 8.0;

/// The least a chart may be left in either direction by an edge drop. A
/// smaller chart has no edges to drop on, only its middle.
const SMALLEST: f64 = 120.0;

/// Which of the outer bands may be dropped in. A band is armed only once
/// the pointer has been clear of it: a drag starts in a chart's header,
/// a few pixels under the top of the window, and would otherwise begin
/// inside the top band, lighting the whole top edge before the hand has
/// gone anywhere.
#[derive(Clone, Copy, Default, Debug)]
pub struct Armed {
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

impl Armed {
    /// Arm every band the pointer at (`x`, `y`) is clear of.
    pub fn update(&mut self, (width, height): (f64, f64), (x, y): (f64, f64)) {
        let clear = OUTER_BAND + HYSTERESIS;
        self.top |= y > clear;
        self.bottom |= height - y > clear;
        self.left |= x > clear;
        self.right |= width - x > clear;
    }

    fn get(&self, side: Side) -> bool {
        match side {
            Side::Top => self.top,
            Side::Bottom => self.bottom,
            Side::Left => self.left,
            Side::Right => self.right,
        }
    }
}

/// Where the chart would land, and the rectangle it would take there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Landing {
    pub place: Placement,
    pub rect: Rect,
}

/// How deep the edge zones of a chart this size reach, across and down.
fn edge_depth((_, _, w, h): Rect) -> (f64, f64) {
    (
        (w * EDGE_SHARE).clamp(EDGE_MIN, EDGE_MAX).min(w / 2.0),
        (h * EDGE_SHARE).clamp(EDGE_MIN, EDGE_MAX).min(h / 2.0),
    )
}

/// How far the point is from each side of the rectangle, side by side.
fn distances((x, y): (f64, f64), (left, top, w, h): Rect) -> [(Side, f64); 4] {
    [
        (Side::Top, y - top),
        (Side::Bottom, top + h - y),
        (Side::Left, x - left),
        (Side::Right, left + w - x),
    ]
}

fn contains((x, y): (f64, f64), (left, top, w, h): Rect, grow: f64) -> bool {
    x >= left - grow && x <= left + w + grow && y >= top - grow && y <= top + h + grow
}

/// The side of `rect` the point is in the edge zone of, if any. Where two
/// zones meet in a corner, the one the point is deeper into, measured
/// against each zone's own depth: the corners are mitred.
fn edge_of(at: (f64, f64), rect: Rect, grow: f64) -> Option<Side> {
    let (across, down) = edge_depth(rect);
    distances(at, rect)
        .into_iter()
        .map(|(side, distance)| {
            (
                side,
                distance
                    / if side.horizontal() {
                        across + grow
                    } else {
                        down + grow
                    },
            )
        })
        .filter(|(_, depth)| *depth < 1.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(side, _)| side)
}

/// Where the chart `moving` would land with the pointer at `at`, over an
/// arrangement laid out in an area `size` pixels across and down.
///
/// `last` is the landing shown until now, which the pointer has to stray
/// clearly out of before another takes over. `None` where a drop does
/// nothing: over the moving chart itself, or anywhere the move would leave
/// every chart where it is.
pub fn landing(
    layout: &Node,
    moving: u32,
    size: (f64, f64),
    at: (f64, f64),
    armed: Armed,
    last: Option<Placement>,
) -> Option<Landing> {
    let (width, height) = size;
    let rects: Vec<(u32, Rect)> = layout
        .rects()
        .into_iter()
        .map(|(id, (x, y, w, h))| (id, (x * width, y * height, w * width, h * height)))
        .collect();
    let rect_of = |id: u32| {
        rects
            .iter()
            .find(|(leaf, _)| *leaf == id)
            .map(|(_, rect)| *rect)
    };
    let land = |place: Placement| -> Option<Landing> {
        let moved = layout.moved(moving, place)?;
        if moved.same_shape(layout) {
            return None;
        }
        let (x, y, w, h) = *moved.rects().get(&moving)?;
        Some(Landing {
            place,
            rect: (x * width, y * height, w * width, h * height),
        })
    };
    // An edge drop that would leave either chart too small to read is no
    // drop on that edge: the chart's middle takes the point instead.
    let roomy = |landing: &Landing| match landing.place {
        Placement::Beside(..) => landing.rect.2 >= SMALLEST && landing.rect.3 >= SMALLEST,
        _ => true,
    };
    let whole = (0.0, 0.0, width, height);

    // A side of everything, while the pointer is in its band, or a little
    // past it if it was already there. The bands come before the charts'
    // own edges: a hand at the very edge of the window means the window.
    let outer = |grow: f64| {
        distances(at, whole)
            .into_iter()
            .filter(|(side, distance)| armed.get(*side) && *distance < OUTER_BAND + grow)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(side, _)| side)
    };
    if let Some(Placement::Edge(side)) = last
        && outer(HYSTERESIS) == Some(side)
        && let Some(landing) = land(Placement::Edge(side))
    {
        return Some(landing);
    }
    if let Some(side) = outer(0.0) {
        return land(Placement::Edge(side));
    }

    // Over the chart it was over, the landing it had stays until the
    // pointer is clearly out of it.
    let kept = last.filter(|place| match *place {
        Placement::Edge(_) => false,
        Placement::Beside(target, side) => rect_of(target).is_some_and(|rect| {
            contains(at, rect, HYSTERESIS) && edge_of(at, rect, HYSTERESIS) == Some(side)
        }),
        Placement::Swap(target) => rect_of(target).is_some_and(|rect| {
            contains(at, rect, HYSTERESIS) && edge_of(at, rect, -HYSTERESIS).is_none()
        }),
    });
    if let Some(place) = kept
        && let Some(landing) = land(place).filter(roomy)
    {
        return Some(landing);
    }

    // Over a chart: its edges, or its middle.
    let (target, rect) = rects
        .iter()
        .copied()
        .find(|(_, rect)| contains(at, *rect, 0.0))?;
    if target == moving {
        return None;
    }
    // An edge that would change nothing shows nothing, rather than the
    // middle's swap where the hand is plainly at an edge; one that would
    // leave a chart too small gives way to the middle.
    match edge_of(at, rect, 0.0)
        .map(|side| (side, layout.moved(moving, Placement::Beside(target, side))))
    {
        Some((_, Some(moved))) if moved.same_shape(layout) => None,
        Some((side, _))
            if let Some(landing) = land(Placement::Beside(target, side)).filter(roomy) =>
        {
            Some(landing)
        }
        _ => land(Placement::Swap(target)),
    }
}

/// What the placeholder is about: the chart it is over, or a side of the
/// whole arrangement. Within one it glides; between two it fades across.
fn about(place: Placement) -> (Option<u32>, Option<Side>) {
    match place {
        Placement::Beside(target, _) | Placement::Swap(target) => (Some(target), None),
        Placement::Edge(side) => (None, Some(side)),
    }
}

/// How long the placeholder takes to glide to a new place or fade.
const GLIDE: Duration = Duration::from_millis(120);

/// One rectangle of placeholder on its way somewhere.
#[derive(Clone, Copy, Debug)]
struct Layer {
    from: Rect,
    to: Rect,
    alpha_from: f64,
    alpha_to: f64,
    /// When it set off, in the frame clock's microseconds.
    start: i64,
}

impl Layer {
    fn progress(&self, now: i64) -> f64 {
        let t = ((now - self.start) as f64 / GLIDE.as_micros() as f64).clamp(0.0, 1.0);
        // Ease out: quick to leave, gentle to arrive.
        1.0 - (1.0 - t).powi(3)
    }

    fn at(&self, now: i64) -> (Rect, f64) {
        let p = self.progress(now);
        let mix = |a: f64, b: f64| a + (b - a) * p;
        let (a, b) = (self.from, self.to);
        (
            (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2), mix(a.3, b.3)),
            mix(self.alpha_from, self.alpha_to),
        )
    }

    fn done(&self, now: i64) -> bool {
        self.progress(now) >= 1.0
    }
}

#[derive(Default)]
struct State {
    /// The landing shown, and its layer.
    shown: Option<(Placement, Layer)>,
    /// Layers fading away: a landing left for another chart, or for none.
    leaving: Vec<Layer>,
    ticking: bool,
}

/// The placeholder, drawn over the charts and never in the pointer's way.
pub struct Placeholder {
    pub area: gtk::DrawingArea,
    state: Rc<RefCell<State>>,
}

impl Placeholder {
    pub fn new() -> Placeholder {
        let area = gtk::DrawingArea::new();
        area.add_css_class("chart-drop");
        area.set_can_target(false);
        area.set_can_focus(false);
        area.set_hexpand(true);
        area.set_vexpand(true);
        let state = Rc::new(RefCell::new(State::default()));
        let painted = state.clone();
        area.set_draw_func(move |area, cr, _, _| {
            let now = area
                .frame_clock()
                .map_or(i64::MAX, |clock| clock.frame_time());
            let state = painted.borrow();
            let ink = area.color();
            let ring = omacharts_engine::frame::RING_WIDTH as f64;
            let layers = state
                .leaving
                .iter()
                .chain(state.shown.as_ref().map(|(_, layer)| layer));
            for layer in layers {
                let ((x, y, w, h), alpha) = layer.at(now);
                if alpha <= 0.0 || w <= 0.0 || h <= 0.0 {
                    continue;
                }
                // The chart's own ring, around a wash of the same colour: the
                // focused chart's look, where the chart is about to be.
                cr.set_source_rgba(
                    ink.red() as f64,
                    ink.green() as f64,
                    ink.blue() as f64,
                    0.12 * alpha,
                );
                cr.rectangle(x, y, w, h);
                let _ = cr.fill();
                cr.set_source_rgba(
                    ink.red() as f64,
                    ink.green() as f64,
                    ink.blue() as f64,
                    alpha,
                );
                cr.set_line_width(ring);
                cr.rectangle(
                    x + ring / 2.0,
                    y + ring / 2.0,
                    (w - ring).max(0.0),
                    (h - ring).max(0.0),
                );
                let _ = cr.stroke();
            }
        });
        Placeholder { area, state }
    }

    fn now(&self) -> i64 {
        self.area
            .frame_clock()
            .map_or(0, |clock| clock.frame_time())
    }

    /// Show where the chart would land, or that it would land nowhere.
    pub fn show(&self, landing: Option<Landing>) {
        let now = self.now();
        {
            let mut state = self.state.borrow_mut();
            let current = state
                .shown
                .as_ref()
                .map(|(place, layer)| (*place, layer.at(now)));
            match (current, landing) {
                (Some((place, _)), Some(landing)) if place == landing.place => return,
                // Over the same chart, or along the same side: it glides.
                (Some((place, (rect, alpha))), Some(landing))
                    if about(place) == about(landing.place) =>
                {
                    let layer = Layer {
                        from: rect,
                        to: landing.rect,
                        alpha_from: alpha,
                        alpha_to: 1.0,
                        start: now,
                    };
                    state.shown = Some((landing.place, layer));
                }
                // Somewhere else, or nowhere: the old one fades where it is,
                // and a new one fades in where it lands.
                (current, landing) => {
                    if let Some((_, (rect, alpha))) = current {
                        state.leaving.push(Layer {
                            from: rect,
                            to: rect,
                            alpha_from: alpha,
                            alpha_to: 0.0,
                            start: now,
                        });
                    }
                    state.shown = landing.map(|landing| {
                        let layer = Layer {
                            from: landing.rect,
                            to: landing.rect,
                            alpha_from: 0.0,
                            alpha_to: 1.0,
                            start: now,
                        };
                        (landing.place, layer)
                    });
                }
            }
        }
        self.animate();
    }

    /// Where it is shown, if anywhere.
    pub fn shown(&self) -> Option<Placement> {
        self.state.borrow().shown.as_ref().map(|(place, _)| *place)
    }

    /// Gone at once: the drop has happened, and the charts are already where
    /// it showed.
    pub fn clear(&self) {
        let mut state = self.state.borrow_mut();
        state.shown = None;
        state.leaving.clear();
        drop(state);
        self.area.queue_draw();
    }

    fn animate(&self) {
        self.area.queue_draw();
        if self.state.borrow().ticking {
            return;
        }
        self.state.borrow_mut().ticking = true;
        let state = self.state.clone();
        self.area.add_tick_callback(move |area, clock| {
            let now = clock.frame_time();
            let mut state = state.borrow_mut();
            state.leaving.retain(|layer| !layer.done(now));
            area.queue_draw();
            let moving = !state.leaving.is_empty()
                || state
                    .shown
                    .as_ref()
                    .is_some_and(|(_, layer)| !layer.done(now));
            if moving {
                return gtk::glib::ControlFlow::Continue;
            }
            state.ticking = false;
            gtk::glib::ControlFlow::Break
        });
    }
}

impl Default for Placeholder {
    fn default() -> Self {
        Placeholder::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: (f64, f64) = (1200.0, 800.0);
    const ARMED: Armed = Armed {
        top: true,
        bottom: true,
        left: true,
        right: true,
    };

    fn two() -> Node {
        // 1 | 2, side by side.
        Node::leaf(1).split(1, 2, true)
    }

    /// The lower part of the other chart puts the moved one under it, and
    /// the placeholder is the bottom half of that chart once the moved one
    /// has left its place: here, the bottom of the whole window.
    #[test]
    fn the_lower_edge_of_another_chart_puts_it_underneath() {
        let landing = landing(&two(), 1, AREA, (900.0, 760.0), ARMED, None).unwrap();
        assert_eq!(landing.place, Placement::Beside(2, Side::Bottom));
        assert_eq!(landing.rect, (0.0, 400.0, 1200.0, 400.0));
    }

    /// The middle trades places, and shows the whole of the other chart.
    #[test]
    fn the_middle_of_another_chart_trades_places() {
        let landing = landing(&two(), 1, AREA, (900.0, 400.0), ARMED, None).unwrap();
        assert_eq!(landing.place, Placement::Swap(2));
        assert_eq!(landing.rect, (600.0, 0.0, 600.0, 800.0));
    }

    /// Over itself, or where it already is, nothing shows: a drop there
    /// would change nothing.
    #[test]
    fn nowhere_that_changes_nothing() {
        assert_eq!(landing(&two(), 1, AREA, (300.0, 400.0), ARMED, None), None);
        // The left edge of its neighbour is where it already stands.
        assert_eq!(landing(&two(), 1, AREA, (610.0, 400.0), ARMED, None), None);
    }

    /// In a corner the zone the pointer is deeper into wins, each measured
    /// against its own depth.
    #[test]
    fn corners_are_mitred() {
        // Chart 2 is 600 by 800: its zones reach 132 across and 140 down.
        let near_bottom =
            landing(&two(), 1, AREA, (1100.0, 790.0), Armed::default(), None).unwrap();
        assert_eq!(near_bottom.place, Placement::Beside(2, Side::Bottom));
        let near_right = landing(&two(), 1, AREA, (1190.0, 700.0), Armed::default(), None).unwrap();
        assert_eq!(near_right.place, Placement::Beside(2, Side::Right));
    }

    /// The outside band puts the chart along a whole side, but only once the
    /// pointer has been clear of it.
    #[test]
    fn the_outer_band_spans_a_whole_side_once_armed() {
        let grid = Node::leaf(1).split(1, 2, true).split(2, 3, false);
        let landing_at = |armed| {
            landing(&grid, 3, AREA, (300.0, 10.0), armed, None).map(|landing| landing.place)
        };
        assert_eq!(
            landing_at(Armed::default()),
            Some(Placement::Beside(1, Side::Top))
        );
        let landing = landing(&grid, 3, AREA, (300.0, 10.0), ARMED, None).unwrap();
        assert_eq!(landing.place, Placement::Edge(Side::Top));
        assert_eq!(landing.rect, (0.0, 0.0, 1200.0, 400.0));

        let mut armed = Armed::default();
        armed.update(AREA, (300.0, 14.0));
        assert!(!armed.top && armed.bottom && armed.left && armed.right);
        armed.update(AREA, (300.0, 60.0));
        assert!(armed.top);
    }

    /// Coming up through a chart's top edge to the very top of the window,
    /// the window's band takes over from the chart's edge it was showing.
    #[test]
    fn the_outer_band_beats_a_chart_edge_still_held() {
        let grid = Node::leaf(1).split(1, 3, false).split(1, 2, true);
        // 1 | 2 over 3: moving 3 up through chart 1's top edge.
        let edge = landing(&grid, 3, AREA, (300.0, 60.0), ARMED, None).unwrap();
        assert_eq!(edge.place, Placement::Beside(1, Side::Top));
        let band = landing(&grid, 3, AREA, (300.0, 8.0), ARMED, Some(edge.place)).unwrap();
        assert_eq!(band.place, Placement::Edge(Side::Top));
    }

    /// A boundary does not flicker: what is shown stays until the pointer
    /// is clearly past it.
    #[test]
    fn a_landing_holds_a_few_pixels_past_its_edge() {
        // Chart 2's bottom zone reaches 140 up from 800.
        let first = landing(&two(), 1, AREA, (900.0, 670.0), ARMED, None).unwrap();
        assert_eq!(first.place, Placement::Beside(2, Side::Bottom));
        let held = landing(&two(), 1, AREA, (900.0, 655.0), ARMED, Some(first.place)).unwrap();
        assert_eq!(held.place, first.place);
        let fresh = landing(&two(), 1, AREA, (900.0, 655.0), ARMED, None).unwrap();
        assert_eq!(fresh.place, Placement::Swap(2));
        let gone = landing(&two(), 1, AREA, (900.0, 640.0), ARMED, Some(first.place)).unwrap();
        assert_eq!(gone.place, Placement::Swap(2));
    }

    /// A chart too small to divide is only ever swapped.
    #[test]
    fn a_small_chart_is_only_swapped() {
        let layout = Node::leaf(1).split(1, 2, true);
        let landing = landing(
            &layout,
            1,
            (1200.0, 200.0),
            (900.0, 190.0),
            Armed::default(),
            None,
        )
        .unwrap();
        assert_eq!(landing.place, Placement::Swap(2));
    }
}
