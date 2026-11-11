//! Window geometry, restore size and full-monitor maximise (chapter 30
//! §7.18, owner decisions 2026-11-10).
//!
//! One small state holder with no toolkit types: the GTK handlers feed it
//! events (realize, a size allocation, a window state) and carry out the
//! actions it answers with. Tested without a display (chapter 90 P-24 to
//! P-26).

use crate::tiled::Tiled;

/// The outer margin on an edge that is not tiled, in logical px (chapter 50 §2).
pub const MARGIN: i32 = 2;
/// A mixer within this many px of a monitor's size, in both dimensions,
/// is maximised (chapter 30 §7.18 item 3, owner decision 2026-11-10).
pub const SNAP_TO_MAXIMISE_PX: i32 = 15;
/// The window's default size, margin included (chapter 30 §7.10).
pub const DEFAULT_SIZE: (i32, i32) = (800, 420);

/// The four margins, by edge, in logical px.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Margins {
    pub left: i32,
    pub right: i32,
    pub top: i32,
    pub bottom: i32,
}

/// The margins of chapter 50 §2: 2 on an untiled edge, 0 on a tiled one,
/// 0 everywhere while maximised.
pub fn margins(maximized: bool, tiled: Tiled) -> Margins {
    let m = |t: bool| if maximized || t { 0 } else { MARGIN };
    Margins { left: m(tiled.left), right: m(tiled.right), top: m(tiled.top), bottom: m(tiled.bottom) }
}

/// What happened to the top-level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The top-level's GDK window exists now.
    Realize,
    /// A size allocation: the window's size (margin included) and the sizes
    /// of every monitor of the display, all in logical px. Every monitor,
    /// because on Wayland GDK cannot tell which one the window is on.
    Allocate { window: (i32, i32), monitors: Vec<(i32, i32)> },
    /// A window state: the maximised bit and the four tiled flags.
    State { maximized: bool, tiled: Tiled },
}

/// What the shell does to the top-level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Set GTK's shadow width to these margins (nothing is drawn).
    SetShadow(Margins),
    /// Resize the top-level to this size, margin included.
    SetSize(i32, i32),
    /// Maximise the top-level.
    Maximize,
}

/// The guard after a restore: until the default size has been allocated
/// every allocation is skipped (GTK still allocates old sizes before the
/// compositor applies the restore); after that, the next allocation of
/// another size ends it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Guard {
    #[default]
    Off,
    AwaitingDefault,
    AtDefault,
}

/// The holder. Starts not maximised, nothing tiled.
#[derive(Debug, Default)]
pub struct Holder {
    maximized: bool,
    tiled: Tiled,
    /// The guard after item 2's set-size: item 3 is skipped.
    guard: Guard,
}

impl Holder {
    pub fn new() -> Self {
        Self::default()
    }

    /// The margins now.
    pub fn margins(&self) -> Margins {
        margins(self.maximized, self.tiled)
    }

    /// Feeds one event; answers the actions, in order.
    pub fn on(&mut self, event: Event) -> Vec<Action> {
        let mut out = Vec::new();
        match event {
            Event::Realize => out.push(Action::SetShadow(self.margins())),
            Event::State { maximized, tiled } => {
                let left_maximise = self.maximized && !maximized;
                self.maximized = maximized;
                self.tiled = tiled;
                out.push(Action::SetShadow(self.margins()));
                if left_maximise {
                    out.push(Action::SetSize(DEFAULT_SIZE.0, DEFAULT_SIZE.1));
                    self.guard = Guard::AwaitingDefault;
                }
            }
            Event::Allocate { window, monitors } => {
                out.push(Action::SetShadow(self.margins()));
                if self.full_monitor(window, &monitors) {
                    out.push(Action::Maximize);
                }
            }
        }
        out
    }

    /// Item 3, with the guard after a restore.
    fn full_monitor(&mut self, window: (i32, i32), monitors: &[(i32, i32)]) -> bool {
        if self.maximized {
            return false;
        }
        match self.guard {
            Guard::Off => {}
            Guard::AwaitingDefault => {
                if window == DEFAULT_SIZE {
                    self.guard = Guard::AtDefault;
                }
                return false;
            }
            Guard::AtDefault => {
                if window == DEFAULT_SIZE {
                    return false;
                }
                self.guard = Guard::Off;
            }
        }
        let m = self.margins();
        let mixer = (window.0 - m.left - m.right, window.1 - m.top - m.bottom);
        monitors
            .iter()
            .any(|&(mw, mh)| (mixer.0 - mw).abs() <= SNAP_TO_MAXIMISE_PX && (mixer.1 - mh).abs() <= SNAP_TO_MAXIMISE_PX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(top: bool, right: bool, bottom: bool, left: bool) -> Tiled {
        Tiled { top, right, bottom, left }
    }
    const NONE: Tiled = Tiled { top: false, right: false, bottom: false, left: false };

    /// (left, right, top, bottom), as P-24 records them.
    fn shadows(actions: &[Action]) -> Vec<(i32, i32, i32, i32)> {
        actions
            .iter()
            .filter_map(|a| match a {
                Action::SetShadow(m) => Some((m.left, m.right, m.top, m.bottom)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn p24a_the_margin_function_for_all_32_combinations() {
        for bits in 0u8..32 {
            let maximized = bits & 16 != 0;
            let tiled = t(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits & 8 != 0);
            let m = margins(maximized, tiled);
            let want = |tl: bool| if maximized || tl { 0 } else { 2 };
            assert_eq!(m, Margins { left: want(tiled.left), right: want(tiled.right), top: want(tiled.top), bottom: want(tiled.bottom) });
            for v in [m.left, m.right, m.top, m.bottom] {
                assert!(v == 0 || v == 2);
            }
        }
        let s = |tl| {
            let m = margins(false, tl);
            (m.left, m.right, m.top, m.bottom)
        };
        assert_eq!(s(NONE), (2, 2, 2, 2));
        assert_eq!(s(t(false, false, false, true)), (0, 2, 2, 2));
        assert_eq!(s(t(true, false, false, true)), (0, 2, 0, 2));
        assert_eq!(s(t(true, false, true, true)), (0, 2, 0, 0));
        assert_eq!(s(t(true, true, true, true)), (0, 0, 0, 0));
        let m = margins(true, NONE);
        assert_eq!((m.left, m.right, m.top, m.bottom), (0, 0, 0, 0));
    }

    #[test]
    fn p24b_one_shadow_set_after_every_event() {
        let left = t(false, false, false, true);
        let mon = vec![(1920, 1080)];
        let events = [
            Event::Realize,
            Event::Allocate { window: (800, 420), monitors: mon.clone() },
            Event::Allocate { window: (800, 420), monitors: mon.clone() },
            Event::State { maximized: false, tiled: left },
            Event::Allocate { window: (798, 420), monitors: mon.clone() },
            Event::State { maximized: true, tiled: left },
            Event::Allocate { window: (1920, 1080), monitors: mon.clone() },
            Event::State { maximized: false, tiled: NONE },
            Event::Allocate { window: (800, 420), monitors: mon.clone() },
        ];
        let mut h = Holder::new();
        let mut all = Vec::new();
        for e in events {
            let out = h.on(e.clone());
            assert_eq!(shadows(&out).len(), 1, "exactly one shadow set after {e:?}");
            all.extend(shadows(&out));
        }
        assert_eq!(
            all,
            [(2, 2, 2, 2), (2, 2, 2, 2), (2, 2, 2, 2), (0, 2, 2, 2), (0, 2, 2, 2), (0, 0, 0, 0), (0, 0, 0, 0), (2, 2, 2, 2), (2, 2, 2, 2)]
        );
    }

    fn sizes(actions: &[Action]) -> Vec<(i32, i32)> {
        actions
            .iter()
            .filter_map(|a| match a {
                Action::SetSize(w, h) => Some((*w, *h)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn p25_leaving_maximise_sets_the_default_size_once() {
        let tl = t(true, false, false, true);
        let left = t(false, false, false, true);
        let states = [
            (false, NONE),
            (false, NONE),
            (true, NONE),
            (false, NONE),
            (true, tl),
            (false, tl),
            (false, left),
            (false, NONE),
            (true, NONE),
            (true, NONE),
        ];
        let mut h = Holder::new();
        let mut per_event = Vec::new();
        for (maximized, tiled) in states {
            let out = h.on(Event::State { maximized, tiled });
            assert!(!out.contains(&Action::Maximize));
            per_event.push(sizes(&out));
        }
        let at: Vec<usize> = per_event.iter().enumerate().filter(|(_, s)| !s.is_empty()).map(|(i, _)| i).collect();
        assert_eq!(at, [3, 5], "after each maximised → not maximised, and only then");
        assert_eq!(per_event[3], [(800, 420)]);
        assert_eq!(per_event[5], [(800, 420)]);
    }

    fn maximises(h: &mut Holder, window: (i32, i32), monitors: &[(i32, i32)]) -> bool {
        let out = h.on(Event::Allocate { window, monitors: monitors.to_vec() });
        assert!(sizes(&out).is_empty(), "no set-size from an allocation");
        out.contains(&Action::Maximize)
    }

    fn holder(maximized: bool, tiled: Tiled) -> Holder {
        let mut h = Holder::new();
        if maximized || tiled != NONE {
            h.on(Event::State { maximized, tiled });
        }
        h
    }

    #[test]
    fn p26_a_mixer_within_15_px_of_a_monitor_maximises() {
        let one = [(1920, 1080)];
        let lr = t(false, true, false, true);
        let all = t(true, true, true, true);
        let fresh = |w, m: &[(i32, i32)]| maximises(&mut holder(false, NONE), w, m);
        assert!(fresh((1924, 1084), &one), "(a) equal");
        assert!(fresh((1909, 1069), &one), "(b) 15 short in both");
        assert!(!fresh((1908, 1084), &one), "(c) 16 short in width");
        assert!(fresh((1939, 1099), &one), "(d) 15 over in both");
        assert!(!fresh((1940, 1084), &one), "(e) 16 over in width");
        assert!(maximises(&mut holder(false, lr), (1920, 1084), &one), "(f) left and right tiled");
        assert!(maximises(&mut holder(false, all), (1920, 1080), &one), "(g) all four tiled");
        assert!(!maximises(&mut holder(true, NONE), (1920, 1080), &one), "(h) already maximised");
        assert!(!fresh((1924, 1084), &[]), "(i) no monitor");
        let owner = [(1707, 960), (1920, 1080), (1200, 675)];
        assert!(!fresh((1711, 943), &owner), "(j) the owner's case");
        assert!(fresh((1204, 679), &owner), "(k) a monitor of that size");
        assert!(!fresh((800, 420), &[(640, 360)]), "(l) far over a small monitor");
        assert!(fresh((800, 420), &[(796, 416)]), "(m)");

        // The restore guard waits for the default size.
        let mut h = Holder::new();
        h.on(Event::State { maximized: true, tiled: NONE });
        assert!(!maximises(&mut h, (1924, 1084), &one), "(2) while maximised");
        assert_eq!(sizes(&h.on(Event::State { maximized: false, tiled: NONE })), [(800, 420)]);
        assert!(!maximises(&mut h, (1924, 1084), &one), "(4)");
        assert!(!maximises(&mut h, (1711, 943), &one), "(5)");
        assert!(!maximises(&mut h, (1924, 1084), &one), "(6)");
        assert!(!maximises(&mut h, (800, 420), &one), "(7)");
        assert!(!maximises(&mut h, (800, 420), &one), "(8)");
        assert!(maximises(&mut h, (1924, 1084), &one), "(9) the guard has ended");

        // On a small monitor.
        let small = [(796, 416)];
        let mut h = Holder::new();
        h.on(Event::State { maximized: true, tiled: NONE });
        assert_eq!(sizes(&h.on(Event::State { maximized: false, tiled: NONE })), [(800, 420)]);
        assert!(!maximises(&mut h, (800, 420), &small));
        assert!(!maximises(&mut h, (800, 420), &small));
        assert!(maximises(&mut h, (802, 422), &small), "a different size ends the guard");
    }

    #[test]
    fn an_unknown_monitor_never_maximises() {
        let mut h = Holder::new();
        let out = h.on(Event::Allocate { window: (5000, 5000), monitors: vec![] });
        assert!(!out.contains(&Action::Maximize));
    }
}
