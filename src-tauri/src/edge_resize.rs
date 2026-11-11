//! Resizing from the outer margin, started inside the press (chapter 30 §7.20).
//!
//! The window resizes from the grips in the outer margin: an L at each
//! corner and a piece at the middle of each side (chapter 50 §5.13); the
//! rest of the margin is a dead zone. On Linux the shell starts the
//! interactive resize itself, *inside* the button-press event, for the same
//! reason as the top-bar move (`move_handle`): the compositor takes such a
//! request only for the press it has just delivered, and a request made by
//! the page arrives after it, which fails when the pointer is already moving
//! as the button goes down.
//!
//! At debug level the handlers also write where each press was and each
//! change of the zone under the pointer, so a press that missed a grip can be
//! traced.
//!
//! This module holds the grips' geometry, the same rule as the page's
//! (`src/lib/utils/grips.ts`), as pure functions with no toolkit types, and
//! the toolkit handler that uses them, which exists on Linux only. On every
//! other platform the page's own request does the resize.

use crate::tiled::Tiled;
use crate::window_geometry::MARGIN;

/// The length of each arm of a corner's L, from the window's corner, in
/// logical px (chapter 50 §5.13).
pub const ARM: i32 = 40;
/// The length of each side grip, centred on its side, in logical px; not a
/// share of the side.
pub const SIDE: i32 = 144;

/// The edge or corner a resize starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    North,
    South,
    East,
    West,
    NorthEast,
    NorthWest,
    SouthEast,
    SouthWest,
}

/// A rectangle (x, y, width, height); its right and bottom edges are excluded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect { x, y, width, height }
}

/// Where a side grip lies along a side of the given length, as (start,
/// length): `SIDE` px, centred. On a side too short for that between the two
/// corners' arms (far below the minimum window) it is what lies between the
/// arms.
pub fn side_span(length: f64) -> (f64, f64) {
    let (a, s) = (ARM as f64, SIDE as f64);
    if length >= s + 2.0 * a {
        ((length - s) / 2.0, s)
    } else {
        (a, length - 2.0 * a)
    }
}

/// The grips of a `w` × `h` window that is not maximised, corners first: a
/// side grip exists only while its side is not tiled, a corner only while
/// both of its sides are not. The grips that remain keep their rectangles,
/// measured from the window's edges.
pub fn grips(w: f64, h: f64, tiled: Tiled) -> Vec<(Edge, Vec<Rect>)> {
    let m = MARGIN as f64;
    let a = ARM as f64;
    let (x0, lx) = side_span(w);
    let (y0, ly) = side_span(h);
    let (top, right, bottom, left) = (!tiled.top, !tiled.right, !tiled.bottom, !tiled.left);
    let all = [
        (top && left, Edge::NorthWest, vec![rect(0.0, 0.0, a, m), rect(0.0, 0.0, m, a)]),
        (top && right, Edge::NorthEast, vec![rect(w - a, 0.0, a, m), rect(w - m, 0.0, m, a)]),
        (bottom && left, Edge::SouthWest, vec![rect(0.0, h - m, a, m), rect(0.0, h - a, m, a)]),
        (bottom && right, Edge::SouthEast, vec![rect(w - a, h - m, a, m), rect(w - m, h - a, m, a)]),
        (top, Edge::North, vec![rect(x0, 0.0, lx, m)]),
        (bottom, Edge::South, vec![rect(x0, h - m, lx, m)]),
        (left, Edge::West, vec![rect(0.0, y0, m, ly)]),
        (right, Edge::East, vec![rect(w - m, y0, m, ly)]),
    ];
    all.into_iter()
        .filter(|(exists, ..)| *exists)
        // A side with no length left between its corners' arms has no grip.
        .filter(|(_, _, rects)| rects.iter().all(|r| r.width > 0.0 && r.height > 0.0))
        .map(|(_, edge, rects)| (edge, rects))
        .collect()
}

/// The grip at (x, y) of a `w` × `h` window, or `None` on the mixer and in
/// the dead zone of the margin. A maximised window has no margin and no
/// grips.
pub fn grip_at(w: f64, h: f64, maximized: bool, tiled: Tiled, x: f64, y: f64) -> Option<Edge> {
    if maximized {
        return None;
    }
    grips(w, h, tiled).into_iter().find(|(_, rects)| rects.iter().any(|r| r.contains(x, y))).map(|(edge, _)| edge)
}

/// Where a point of the window lies, for the debug log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    /// In a grip.
    Grip(Edge),
    /// In the outer margin and in no grip.
    DeadZone,
    /// In the mixer area. While maximised the whole window is.
    Mixer,
    /// Not in the window at all.
    Outside,
}

impl Zone {
    /// The zone's name in the log.
    pub fn name(&self) -> String {
        match self {
            Zone::Grip(edge) => format!("the {edge:?} grip"),
            Zone::DeadZone => "the dead zone".into(),
            Zone::Mixer => "the mixer".into(),
            Zone::Outside => "outside the window".into(),
        }
    }
}

/// The zone at (x, y) of a `w` × `h` window.
pub fn zone_at(w: f64, h: f64, maximized: bool, tiled: Tiled, x: f64, y: f64) -> Zone {
    if !(x >= 0.0 && x < w && y >= 0.0 && y < h) {
        return Zone::Outside;
    }
    if let Some(edge) = grip_at(w, h, maximized, tiled, x, y) {
        return Zone::Grip(edge);
    }
    let m = crate::window_geometry::margins(maximized, tiled);
    let in_mixer = x >= m.left as f64 && x < w - m.right as f64 && y >= m.top as f64 && y < h - m.bottom as f64;
    if in_mixer {
        Zone::Mixer
    } else {
        Zone::DeadZone
    }
}

/// A point of the web view and the web view's size, as the log lines give
/// them: logical px, the position to one decimal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Spot {
    fn text(&self) -> String {
        format!("at {:.1},{:.1} in {}x{}", self.x, self.y, self.w, self.h)
    }
}

/// The kind of a button event, free of toolkit types. For the second press
/// of a double-click (the third of a triple-click) the toolkit delivers two
/// events for the one physical press: a `Single`, then a `Double` (`Triple`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressKind {
    Single,
    Double,
    Triple,
    Release,
}

/// What the handler does with a press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Not the handler's: the event goes on to the move handler and the page.
    Pass,
    /// Start the resize from this edge and stop the event: the page never
    /// sees the press.
    Resize(Edge),
    /// Stop the event and do nothing else: it is the repeat of a press whose
    /// own `Single` event already started the resize. Passed on, it could
    /// reach the page as a press on the grip, and the page's fallback would
    /// ask for a second resize for the same physical press.
    StopRepeat(Edge),
}

/// Decides one button event from its button, its kind and the grip at its
/// position (`None` on the mixer and while maximised): only button 1 on a
/// grip is the handler's.
pub fn decide(button: u32, kind: PressKind, grip: Option<Edge>) -> Decision {
    match (button, kind, grip) {
        (1, PressKind::Single, Some(edge)) => Decision::Resize(edge),
        (1, PressKind::Double | PressKind::Triple, Some(edge)) => Decision::StopRepeat(edge),
        _ => Decision::Pass,
    }
}

/// The log line for a press that started a resize: where it was, and
/// exactly what the resize request was given (debug level).
pub fn taken_line(edge: Edge, spot: Spot, button: u32, x: i32, y: i32, time: u32) -> String {
    format!(
        "window resize: press taken {} ({}), begin_resize_drag({edge:?}, button {button}, x {x}, y {y}, time {time})",
        spot.text(),
        Zone::Grip(edge).name()
    )
}

/// The log line for a repeat event stopped in a grip: no request is made.
pub fn repeat_line(edge: Edge, spot: Spot, kind: PressKind) -> String {
    format!(
        "window resize: press stopped {} ({}), the repeat of a press already taken ({kind:?}), no request",
        spot.text(),
        Zone::Grip(edge).name()
    )
}

/// The log line for a press that was passed on: where it was and why.
pub fn passed_line(zone: Zone, spot: Spot, button: u32, kind: PressKind, maximized: bool) -> String {
    let why = if button != 1 {
        format!("not button 1, in {}", zone.name())
    } else if maximized {
        "maximised".to_string()
    } else {
        format!("in {}", zone.name())
    };
    format!("window resize: press passed on {} ({why}; button {button}, {kind:?})", spot.text())
}

/// The log line for the pointer entering a zone.
pub fn pointer_line(zone: Zone, spot: Spot) -> String {
    format!("window resize: pointer in {} {}", zone.name(), spot.text())
}

/// The log line for the pointer leaving the web view.
pub const POINTER_LEFT_LINE: &str = "window resize: pointer left the window";

/// The zone the pointer was last seen in, so that a line is written only
/// when it changes. Starts unknown; leaving the web view forgets it.
#[derive(Debug, Default)]
pub struct PointerTrack(Option<Zone>);

impl PointerTrack {
    /// A motion event in `zone`: whether the zone differs from the last one.
    pub fn moved(&mut self, zone: Zone) -> bool {
        if self.0 == Some(zone) {
            return false;
        }
        self.0 = Some(zone);
        true
    }

    /// The pointer left the web view: whether there was a zone to forget.
    pub fn left(&mut self) -> bool {
        self.0.take().is_some()
    }
}

#[cfg(target_os = "linux")]
pub use gtk_handler::connect;

#[cfg(target_os = "linux")]
mod gtk_handler {
    use gtk::gdk::{EventType, WindowEdge};
    use gtk::glib::Propagation;
    use gtk::prelude::*;
    use webkit2gtk::WebView;

    use std::cell::RefCell;
    use std::rc::Rc;

    use super::{
        decide, grip_at, passed_line, pointer_line, repeat_line, taken_line, zone_at, Decision, Edge, PointerTrack, PressKind, Spot,
        POINTER_LEFT_LINE,
    };
    use crate::tiled::TiledState;

    fn kind_of(t: EventType) -> PressKind {
        match t {
            EventType::ButtonPress => PressKind::Single,
            EventType::DoubleButtonPress => PressKind::Double,
            EventType::TripleButtonPress => PressKind::Triple,
            _ => PressKind::Release,
        }
    }

    fn to_gdk(edge: Edge) -> WindowEdge {
        match edge {
            Edge::North => WindowEdge::North,
            Edge::South => WindowEdge::South,
            Edge::East => WindowEdge::East,
            Edge::West => WindowEdge::West,
            Edge::NorthEast => WindowEdge::NorthEast,
            Edge::NorthWest => WindowEdge::NorthWest,
            Edge::SouthEast => WindowEdge::SouthEast,
            Edge::SouthWest => WindowEdge::SouthWest,
        }
    }

    /// The web view's size and the event's position in it. The web view
    /// fills the top-level, so its size is the top-level's and the page's
    /// inner size, and the position is the page's client position.
    fn spot(view: &WebView, (x, y): (f64, f64)) -> Spot {
        Spot { x, y, w: view.allocated_width() as f64, h: view.allocated_height() as f64 }
    }

    /// Connects the press handler to the main window's web view. It runs
    /// before the web view's own handling (a plain, not an "after",
    /// connection), so a press it takes never reaches the page. Connect it
    /// before the move handler: the grips are decided by position alone and
    /// do not wait for the page. `tiled` is the flags the watcher of §7.16
    /// keeps. Also connects the motion and leave handlers that write the
    /// pointer's zone changes to the debug log; they change nothing. Must be
    /// called on the toolkit's main thread.
    pub fn connect(view: &WebView, tiled: TiledState) {
        let press_tiled = tiled.clone();
        view.connect_button_press_event(move |view, event| {
            let button = event.button();
            let kind = kind_of(event.event_type());
            let Some(window) = view.toplevel().and_then(|w| w.downcast::<gtk::Window>().ok()) else {
                log::debug!("window resize: press passed on (no top-level window)");
                return Propagation::Proceed;
            };
            let maximized = window.is_maximized();
            let at = spot(view, event.position());
            let flags = press_tiled.get();
            let grip = grip_at(at.w, at.h, maximized, flags, at.x, at.y);
            match decide(button, kind, grip) {
                Decision::Resize(edge) => {
                    let (x_root, y_root) = event.root();
                    let (rx, ry) = (x_root.round() as i32, y_root.round() as i32);
                    let time = event.time();
                    window.begin_resize_drag(to_gdk(edge), button as i32, rx, ry, time);
                    log::debug!("{}", taken_line(edge, at, button, rx, ry, time));
                    Propagation::Stop
                }
                Decision::StopRepeat(edge) => {
                    log::debug!("{}", repeat_line(edge, at, kind));
                    Propagation::Stop
                }
                Decision::Pass => {
                    let zone = zone_at(at.w, at.h, maximized, flags, at.x, at.y);
                    log::debug!("{}", passed_line(zone, at, button, kind, maximized));
                    Propagation::Proceed
                }
            }
        });

        // The pointer's zone changes, for the debug log only.
        let track = Rc::new(RefCell::new(PointerTrack::default()));
        let moved = track.clone();
        view.connect_motion_notify_event(move |view, event| {
            if log::log_enabled!(log::Level::Debug) {
                let maximized = view
                    .toplevel()
                    .and_then(|w| w.downcast::<gtk::Window>().ok())
                    .is_some_and(|w| w.is_maximized());
                let at = spot(view, event.position());
                let zone = zone_at(at.w, at.h, maximized, tiled.get(), at.x, at.y);
                if moved.borrow_mut().moved(zone) {
                    log::debug!("{}", pointer_line(zone, at));
                }
            }
            Propagation::Proceed
        });
        view.connect_leave_notify_event(move |_, _| {
            if track.borrow_mut().left() {
                log::debug!("{POINTER_LEFT_LINE}");
            }
            Propagation::Proceed
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Tiled = Tiled { top: false, right: false, bottom: false, left: false };
    fn t(top: bool, right: bool, bottom: bool, left: bool) -> Tiled {
        Tiled { top, right, bottom, left }
    }
    fn at(x: f64, y: f64) -> Option<Edge> {
        grip_at(1144.0, 808.0, false, NONE, x, y)
    }
    fn side(w: f64, h: f64, tiled: Tiled, edge: Edge) -> Option<Rect> {
        grips(w, h, tiled).into_iter().find(|(e, _)| *e == edge).map(|(_, r)| r[0])
    }
    fn edges(w: f64, h: f64, tiled: Tiled) -> Vec<Edge> {
        grips(w, h, tiled).into_iter().map(|(e, _)| e).collect()
    }

    /// P-34 (a): the points of the page's P-12, window 1144 × 808.
    #[test]
    fn p34a_the_grips_are_the_pages() {
        use Edge::*;
        assert_eq!((MARGIN, ARM, SIDE), (6, 40, 144));
        // The mixer's outermost pixels are in no grip.
        for (x, y) in [(6, 6), (6, 20), (572, 6), (6, 404), (1137, 404), (572, 801), (6, 801), (1137, 801)] {
            assert_eq!(at(x as f64, y as f64), None, "({x}, {y})");
        }
        let cases: [(&[(i32, i32)], Edge); 8] = [
            (&[(0, 0), (5, 5), (39, 0), (39, 5), (0, 39), (5, 39)], NorthWest),
            (&[(1143, 0), (1104, 5), (1138, 39)], NorthEast),
            (&[(0, 807), (39, 802), (5, 768)], SouthWest),
            (&[(1143, 807), (1104, 802), (1138, 768)], SouthEast),
            (&[(500, 0), (572, 0), (572, 5), (643, 5)], North),
            (&[(500, 807), (572, 802), (643, 807)], South),
            (&[(0, 332), (0, 404), (5, 404), (5, 475)], West),
            (&[(1143, 332), (1138, 404), (1143, 475)], East),
        ];
        for (points, edge) in cases {
            for (x, y) in points {
                assert_eq!(at(*x as f64, *y as f64), Some(edge), "({x}, {y})");
            }
        }
        // The rest of the margin is the dead zone: in no grip.
        for (x, y) in [
            (40, 5), (5, 40), (1103, 5), (1138, 40), (1138, 767), (1103, 802), (40, 802), (5, 767),
            (499, 1), (644, 1), (300, 1), (900, 1), (300, 805), (644, 805),
            (1, 331), (1, 476), (1, 100), (1, 700), (1141, 331), (1141, 476), (1141, 100),
            // The points of chapter 90 P-12.
            (40, 0), (0, 40), (1103, 0), (0, 767), (1103, 807), (499, 0), (644, 0), (499, 807),
            (0, 331), (0, 476), (1143, 331), (1143, 476), (300, 0), (1143, 600), (800, 807),
        ] {
            assert_eq!(at(x as f64, y as f64), None, "({x}, {y})");
        }
        // Between whole px the rectangles' edges decide.
        assert_eq!(at(572.0, 5.9), Some(North));
        assert_eq!(at(499.9, 1.0), None);
        assert_eq!(at(643.9, 1.0), Some(North));
        assert_eq!(at(5.9, 404.0), Some(West));
        assert_eq!(at(1137.9, 404.0), None);
        assert_eq!(at(572.0, 801.9), None);
        // Outside the window: nothing.
        for (x, y) in [(-1.0, 3.0), (1144.0, 3.0), (3.0, 808.0), (3.0, -0.5)] {
            assert_eq!(at(x, y), None, "({x}, {y})");
        }
        // Maximised: no grip anywhere.
        for (x, y) in [(0.0, 0.0), (3.0, 400.0), (1143.0, 807.0), (572.0, 0.0)] {
            assert_eq!(grip_at(1144.0, 808.0, true, NONE, x, y), None);
            assert_eq!(grip_at(1144.0, 808.0, true, t(false, false, false, true), x, y), None);
        }
    }

    /// P-34 (a): the rectangles of P-12, at each window size and tiling.
    #[test]
    fn p34a_the_rectangles_are_the_pages() {
        use Edge::*;
        let (w, h) = (1144.0, 808.0);
        assert_eq!(side(w, h, NONE, North), Some(rect(500.0, 0.0, 144.0, 6.0)));
        assert_eq!(side(w, h, NONE, South), Some(rect(500.0, 802.0, 144.0, 6.0)));
        assert_eq!(side(w, h, NONE, West), Some(rect(0.0, 332.0, 6.0, 144.0)));
        assert_eq!(side(w, h, NONE, East), Some(rect(1138.0, 332.0, 6.0, 144.0)));
        let corner = |edge: Edge| grips(w, h, NONE).into_iter().find(|(e, _)| *e == edge).unwrap().1;
        assert_eq!(corner(NorthWest), [rect(0.0, 0.0, 40.0, 6.0), rect(0.0, 0.0, 6.0, 40.0)]);
        assert_eq!(corner(SouthEast), [rect(1104.0, 802.0, 40.0, 6.0), rect(1138.0, 768.0, 6.0, 40.0)]);
        assert_eq!(edges(w, h, NONE), [NorthWest, NorthEast, SouthWest, SouthEast, North, South, West, East]);

        // The same length at every window size: the default, the minimum, a large one.
        assert_eq!(side(808.0, 428.0, NONE, North), Some(rect(332.0, 0.0, 144.0, 6.0)));
        assert_eq!(side(808.0, 428.0, NONE, West), Some(rect(0.0, 142.0, 6.0, 144.0)));
        assert_eq!(side(332.0, 252.0, NONE, North), Some(rect(94.0, 0.0, 144.0, 6.0)));
        assert_eq!(side(332.0, 252.0, NONE, South), Some(rect(94.0, 246.0, 144.0, 6.0)));
        assert_eq!(side(332.0, 252.0, NONE, West), Some(rect(0.0, 54.0, 6.0, 144.0)));
        assert_eq!(side(332.0, 252.0, NONE, East), Some(rect(326.0, 54.0, 6.0, 144.0)));
        assert_eq!(side(2561.0, 1407.0, NONE, North), Some(rect(1208.5, 0.0, 144.0, 6.0)));
        assert_eq!(side(2561.0, 1407.0, NONE, West), Some(rect(0.0, 631.5, 6.0, 144.0)));

        // Smaller than the window allows: what lies between the arms, or nothing.
        assert_eq!(side_span(224.0), (40.0, 144.0));
        assert_eq!(side_span(223.0), (40.0, 143.0));
        assert_eq!(side(200.0, 200.0, NONE, North), Some(rect(40.0, 0.0, 120.0, 6.0)));
        assert_eq!(side(200.0, 200.0, NONE, West), Some(rect(0.0, 40.0, 6.0, 120.0)));
        let min = |x: i32, y: i32| grip_at(332.0, 252.0, false, NONE, x as f64, y as f64);
        assert_eq!((min(40, 0), min(93, 0), min(94, 0)), (None, None, Some(North)));
        assert_eq!((min(0, 53), min(0, 54)), (None, Some(West)));
        assert_eq!(edges(80.0, 80.0, NONE), [NorthWest, NorthEast, SouthWest, SouthEast], "no side grip without length");

        // Left tiled only: the grips that remain keep their rectangles.
        let left = t(false, false, false, true);
        assert_eq!(side(w, h, left, North), Some(rect(500.0, 0.0, 144.0, 6.0)));
        assert_eq!(side(w, h, left, South), Some(rect(500.0, 802.0, 144.0, 6.0)));
        assert_eq!(side(w, h, left, East), Some(rect(1138.0, 332.0, 6.0, 144.0)));
        assert_eq!(edges(w, h, left), [NorthEast, SouthEast, North, South, East]);
        let on = |x: i32, y: i32| grip_at(w, h, false, left, x as f64, y as f64);
        assert_eq!((on(0, 404), on(1, 20)), (None, None), "the mixer's, on the tiled edge");
        assert_eq!((on(0, 0), on(39, 5), on(1, 1), on(0, 807)), (None, None, None, None), "the dead zone");
        assert_eq!((on(572, 0), on(1143, 0), on(1143, 807)), (Some(North), Some(NorthEast), Some(SouthEast)));

        // Top-left quarter; left half; all four.
        let quarter = t(true, false, false, true);
        assert_eq!(edges(w, h, quarter), [SouthEast, South, East]);
        let on = |x: i32, y: i32| grip_at(w, h, false, quarter, x as f64, y as f64);
        assert_eq!((on(572, 0), on(1143, 0), on(1143, 1), on(0, 807)), (None, None, None, None));
        assert_eq!((on(572, 807), on(1143, 404), on(1143, 807)), (Some(South), Some(East), Some(SouthEast)));
        let half = t(true, false, true, true);
        assert_eq!(side(w, h, half, East), Some(rect(1138.0, 332.0, 6.0, 144.0)));
        assert_eq!(edges(w, h, half), [East]);
        let lr = t(false, true, false, true);
        assert_eq!(edges(w, h, lr), [North, South]);
        assert_eq!(side(w, h, lr, North), Some(rect(500.0, 0.0, 144.0, 6.0)));
        assert_eq!(side(w, h, lr, South), Some(rect(500.0, 802.0, 144.0, 6.0)));
        assert!(grips(w, h, t(true, true, true, true)).is_empty());
    }

    /// P-34 (a): for every integer point and each of the 16 tiled
    /// combinations, no grip contains a point of the mixer area, no two
    /// grips share a point, and no grip lies on a tiled edge.
    #[test]
    fn p34a_the_grips_lie_in_the_margin_only() {
        use Edge::*;
        for (w, h) in [(1144, 808), (332, 252), (200, 200)] {
            for bits in 0u8..16 {
                let tiled = t(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits & 8 != 0);
                let g = grips(w as f64, h as f64, tiled);
                for (edge, _) in &g {
                    let touches: &[bool] = match edge {
                        North => &[tiled.top],
                        South => &[tiled.bottom],
                        West => &[tiled.left],
                        East => &[tiled.right],
                        NorthWest => &[tiled.top, tiled.left],
                        NorthEast => &[tiled.top, tiled.right],
                        SouthWest => &[tiled.bottom, tiled.left],
                        SouthEast => &[tiled.bottom, tiled.right],
                    };
                    assert!(touches.iter().all(|t| !t), "{edge:?} on a tiled edge with {tiled:?}");
                }
                let m = crate::window_geometry::margins(false, tiled);
                for x in 0..w {
                    for y in 0..h {
                        let on_mixer = x >= m.left && x < w - m.right && y >= m.top && y < h - m.bottom;
                        // The interior is the mixer's by the rectangles' bounds; walk its border only.
                        if on_mixer && x > m.left && x < w - m.right - 1 && y > m.top && y < h - m.bottom - 1 {
                            continue;
                        }
                        let (px, py) = (x as f64, y as f64);
                        let holding = g.iter().filter(|(_, rects)| rects.iter().any(|r| r.contains(px, py))).count();
                        assert!(holding <= if on_mixer { 0 } else { 1 }, "{w}×{h} ({x}, {y}) with {tiled:?}: in {holding} grips");
                    }
                }
            }
        }
        // And the interior, at one point.
        assert_eq!(grip_at(1144.0, 808.0, false, NONE, 572.0, 404.0), None);
    }

    /// P-34 (b): window 1144 × 808, not maximised, nothing tiled.
    #[test]
    fn p34b_the_press_decision() {
        use Decision::*;
        use PressKind::*;
        let d = |button, kind, maximized: bool, x: f64, y: f64| decide(button, kind, grip_at(1144.0, 808.0, maximized, NONE, x, y));
        assert_eq!(d(1, Single, false, 572.0, 0.0), Resize(Edge::North));
        assert_eq!(d(1, Single, false, 0.0, 0.0), Resize(Edge::NorthWest));
        assert_eq!(d(1, Single, false, 1143.0, 404.0), Resize(Edge::East));
        // The repeat events in a grip are stopped, with no request.
        assert_eq!(d(1, Double, false, 572.0, 0.0), StopRepeat(Edge::North));
        assert_eq!(d(1, Triple, false, 572.0, 0.0), StopRepeat(Edge::North));
        // In the mixer and in the dead zone of the margin every kind is passed on.
        for kind in [Single, Double, Triple] {
            assert_eq!(d(1, kind, false, 572.0, 404.0), Pass, "{kind:?} in the mixer");
            assert_eq!(d(1, kind, false, 300.0, 0.0), Pass, "{kind:?} in the dead zone");
            assert_eq!(d(1, kind, false, 1.0, 300.0), Pass, "{kind:?} in the dead zone");
        }
        assert_eq!(d(3, Single, false, 572.0, 0.0), Pass, "button 3");
        assert_eq!(d(1, Single, true, 572.0, 0.0), Pass, "maximised");

        // Every combination: only button 1 on a grip is the handler's.
        let mut mine = Vec::new();
        for button in [1u32, 2, 3, 8] {
            for kind in [Single, Double, Triple, Release] {
                for grip in [Some(Edge::East), None] {
                    let got = decide(button, kind, grip);
                    if got != Pass {
                        mine.push((button, kind, got));
                    }
                }
            }
        }
        assert_eq!(mine, vec![(1, Single, Resize(Edge::East)), (1, Double, StopRepeat(Edge::East)), (1, Triple, StopRepeat(Edge::East))]);
    }

    /// P-34 (c): the zones of the debug log, with the points of P-12.
    #[test]
    fn the_zone_of_each_point() {
        use Edge::*;
        let z = |x: i32, y: i32| zone_at(1144.0, 808.0, false, NONE, x as f64, y as f64);
        for (x, y, edge) in [(0, 0, NorthWest), (39, 5, NorthWest), (1143, 0, NorthEast), (0, 807, SouthWest), (1138, 768, SouthEast), (572, 0, North), (643, 807, South), (0, 404, West), (1143, 332, East)] {
            assert_eq!(z(x, y), Zone::Grip(edge), "({x}, {y})");
        }
        for (x, y) in [(300, 0), (1, 100), (1143, 600), (800, 807), (40, 0), (0, 40), (499, 0), (644, 0), (0, 331), (1143, 476)] {
            assert_eq!(z(x, y), Zone::DeadZone, "({x}, {y})");
        }
        for (x, y) in [(6, 6), (572, 6), (6, 404), (1137, 404), (572, 801), (572, 404)] {
            assert_eq!(z(x, y), Zone::Mixer, "({x}, {y})");
        }
        for (x, y) in [(-1, 3), (1144, 3), (3, 808), (3, -1), (-1, 404), (1144, 404), (572, 808)] {
            assert_eq!(z(x, y), Zone::Outside, "({x}, {y})");
        }
        // P-34 (c): between whole px the rectangles' edges decide.
        let f = |x: f64, y: f64| zone_at(1144.0, 808.0, false, NONE, x, y);
        assert_eq!(f(5.9, 404.0), Zone::Grip(West));
        assert_eq!(f(6.0, 404.0), Zone::Mixer);
        assert_eq!(f(572.0, -0.5), Zone::Outside);
        // Maximised, every point of the window is the mixer.
        for (x, y) in [(0, 0), (572, 0), (1143, 404), (300, 0), (572, 404)] {
            assert_eq!(zone_at(1144.0, 808.0, true, NONE, x as f64, y as f64), Zone::Mixer, "({x}, {y}) maximised");
        }
        assert_eq!(zone_at(1144.0, 808.0, true, NONE, 1144.0, 404.0), Zone::Outside);
        // A tiled edge has no margin: its points are the mixer's.
        let left = t(false, false, false, true);
        assert_eq!(zone_at(1144.0, 808.0, false, left, 0.0, 404.0), Zone::Mixer);
        assert_eq!(zone_at(1144.0, 808.0, false, left, 0.0, 0.0), Zone::DeadZone);
        assert_eq!(zone_at(1144.0, 808.0, false, left, 572.0, 0.0), Zone::Grip(North));
    }

    #[test]
    fn a_pointer_line_only_when_the_zone_changes() {
        let mut track = PointerTrack::default();
        assert!(!track.left(), "nothing to forget at the start");
        assert!(track.moved(Zone::Mixer), "the first motion event");
        assert!(!track.moved(Zone::Mixer));
        assert!(track.moved(Zone::DeadZone));
        assert!(!track.moved(Zone::DeadZone));
        assert!(track.moved(Zone::Grip(Edge::North)));
        assert!(track.moved(Zone::Grip(Edge::NorthEast)), "another grip is another zone");
        assert!(track.left());
        assert!(!track.left());
        assert!(track.moved(Zone::Grip(Edge::NorthEast)), "after leaving, the same zone is written again");
    }

    #[test]
    fn the_log_lines_say_what_was_decided() {
        let spot = Spot { x: 572.25, y: 3.0, w: 1144.0, h: 808.0 };
        let l = taken_line(Edge::North, spot, 1, 640, 12, 987654);
        assert!(l.contains("press taken at 572.2,3.0 in 1144x808") || l.contains("press taken at 572.3,3.0 in 1144x808"), "{l}");
        assert!(l.contains("the North grip") && l.contains("begin_resize_drag(North, button 1, x 640, y 12, time 987654)"), "{l}");
        let r = repeat_line(Edge::North, spot, PressKind::Double);
        assert!(r.contains("press stopped at 572") && r.contains("the North grip") && r.contains("repeat") && r.contains("Double") && r.contains("no request"), "{r}");
        let dead = Spot { x: 300.0, y: 2.5, w: 808.0, h: 428.0 };
        let p = passed_line(Zone::DeadZone, dead, 1, PressKind::Single, false);
        assert_eq!(p, "window resize: press passed on at 300.0,2.5 in 808x428 (in the dead zone; button 1, Single)");
        assert!(passed_line(Zone::Mixer, dead, 1, PressKind::Triple, false).contains("(in the mixer; button 1, Triple)"));
        assert!(passed_line(Zone::Grip(Edge::East), dead, 3, PressKind::Single, false).contains("(not button 1, in the East grip; button 3, Single)"));
        assert!(passed_line(Zone::Mixer, dead, 1, PressKind::Single, true).contains("(maximised; button 1, Single)"));
        assert_eq!(pointer_line(Zone::Grip(Edge::SouthEast), dead), "window resize: pointer in the SouthEast grip at 300.0,2.5 in 808x428");
        assert_eq!(pointer_line(Zone::Outside, dead), "window resize: pointer in outside the window at 300.0,2.5 in 808x428");
        assert!(POINTER_LEFT_LINE.contains("left the window"));
    }
}
