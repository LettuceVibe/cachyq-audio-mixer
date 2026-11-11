//! Window geometry, restore size and full-monitor maximise (chapter 30
//! §7.18, owner decisions 2026-11-10).
//!
//! One small state holder with no toolkit types: the GTK handlers feed it
//! events (realize, a size allocation, a window state) and carry out the
//! actions it answers with. Tested without a display (chapter 90 P-24 to
//! P-26).

use crate::tiled::Tiled;

/// The outer margin on an edge that is not tiled, in logical px (chapter 50 §2).
pub const MARGIN: i32 = 4;
/// The window's default size, margin included (chapter 30 §7.10).
pub const DEFAULT_SIZE: (i32, i32) = (1144, 808);

/// The four margins, by edge, in logical px.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Margins {
    pub left: i32,
    pub right: i32,
    pub top: i32,
    pub bottom: i32,
}

/// The margins of chapter 50 §2: 4 on an untiled edge, 0 on a tiled one,
/// 0 everywhere while maximised.
pub fn margins(maximized: bool, tiled: Tiled) -> Margins {
    let m = |t: bool| if maximized || t { 0 } else { MARGIN };
    Margins { left: m(tiled.left), right: m(tiled.right), top: m(tiled.top), bottom: m(tiled.bottom) }
}

/// What happened to the top-level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The top-level's GDK window exists now.
    Realize,
    /// A size allocation: the window's size (margin included) and the size
    /// of the monitor it is on, both in logical px (`None`: not known).
    Allocate { window: (i32, i32), monitor: Option<(i32, i32)> },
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

/// The holder. Starts not maximised, nothing tiled.
#[derive(Debug, Default)]
pub struct Holder {
    maximized: bool,
    tiled: Tiled,
    /// Item 2's set-size was made and no allocation of another size than
    /// the default or the last maximised one has come since: item 3 is
    /// skipped (the guard).
    guard: bool,
    /// The window size of the last allocation seen while maximised. GTK can
    /// still allocate it once or twice after leaving maximise, before the
    /// compositor applies the restore (owner's test, 2026-11-10).
    maximized_size: Option<(i32, i32)>,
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
                    self.guard = true;
                }
            }
            Event::Allocate { window, monitor } => {
                out.push(Action::SetShadow(self.margins()));
                if self.full_monitor(window, monitor) {
                    out.push(Action::Maximize);
                }
            }
        }
        out
    }

    /// Item 3, with the guard after a restore.
    fn full_monitor(&mut self, window: (i32, i32), monitor: Option<(i32, i32)>) -> bool {
        if self.maximized {
            self.maximized_size = Some(window);
            return false;
        }
        if self.guard {
            if window == DEFAULT_SIZE || Some(window) == self.maximized_size {
                return false;
            }
            self.guard = false;
        }
        let Some((mw, mh)) = monitor else { return false };
        let m = self.margins();
        let mixer = (window.0 - m.left - m.right, window.1 - m.top - m.bottom);
        mixer.0 >= mw && mixer.1 >= mh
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
            let want = |tl: bool| if maximized || tl { 0 } else { 4 };
            assert_eq!(m, Margins { left: want(tiled.left), right: want(tiled.right), top: want(tiled.top), bottom: want(tiled.bottom) });
            for v in [m.left, m.right, m.top, m.bottom] {
                assert!(v == 0 || v == 4);
            }
        }
        let s = |tl| {
            let m = margins(false, tl);
            (m.left, m.right, m.top, m.bottom)
        };
        assert_eq!(s(NONE), (4, 4, 4, 4));
        assert_eq!(s(t(false, false, false, true)), (0, 4, 4, 4));
        assert_eq!(s(t(true, false, false, true)), (0, 4, 0, 4));
        assert_eq!(s(t(true, false, true, true)), (0, 4, 0, 0));
        assert_eq!(s(t(true, true, true, true)), (0, 0, 0, 0));
        let m = margins(true, NONE);
        assert_eq!((m.left, m.right, m.top, m.bottom), (0, 0, 0, 0));
    }

    #[test]
    fn p24b_one_shadow_set_after_every_event() {
        let left = t(false, false, false, true);
        let mon = Some((1920, 1080));
        let events = [
            Event::Realize,
            Event::Allocate { window: (1144, 808), monitor: mon },
            Event::Allocate { window: (1144, 808), monitor: mon },
            Event::State { maximized: false, tiled: left },
            Event::Allocate { window: (1140, 808), monitor: mon },
            Event::State { maximized: true, tiled: left },
            Event::Allocate { window: (1920, 1080), monitor: mon },
            Event::State { maximized: false, tiled: NONE },
            Event::Allocate { window: (1144, 808), monitor: mon },
        ];
        let mut h = Holder::new();
        let mut all = Vec::new();
        for e in events {
            let out = h.on(e);
            assert_eq!(shadows(&out).len(), 1, "exactly one shadow set after {e:?}");
            all.extend(shadows(&out));
        }
        assert_eq!(
            all,
            [(4, 4, 4, 4), (4, 4, 4, 4), (4, 4, 4, 4), (0, 4, 4, 4), (0, 4, 4, 4), (0, 0, 0, 0), (0, 0, 0, 0), (4, 4, 4, 4), (4, 4, 4, 4)]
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
        assert_eq!(per_event[3], [(1144, 808)]);
        assert_eq!(per_event[5], [(1144, 808)]);
    }

    fn maximises(h: &mut Holder, window: (i32, i32), monitor: (i32, i32)) -> bool {
        let out = h.on(Event::Allocate { window, monitor: Some(monitor) });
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
    fn p26_a_full_monitor_mixer_maximises() {
        let mon = (1920, 1080);
        let lr = t(false, true, false, true);
        let all = t(true, true, true, true);
        assert!(maximises(&mut holder(false, NONE), (1928, 1088), mon), "equal");
        assert!(!maximises(&mut holder(false, NONE), (1927, 1088), mon), "one short in width");
        assert!(!maximises(&mut holder(false, NONE), (1928, 1087), mon), "one short in height");
        assert!(maximises(&mut holder(false, NONE), (2000, 1200), mon));
        assert!(maximises(&mut holder(false, lr), (1920, 1088), mon), "left and right tiled");
        assert!(maximises(&mut holder(false, all), (1920, 1080), mon), "all four tiled");
        assert!(!maximises(&mut holder(false, all), (1919, 1080), mon));
        assert!(!maximises(&mut holder(true, NONE), (1920, 1080), mon), "already maximised");

        // A small monitor: the guard after item 2's own set-size.
        let small = (1024, 768);
        let mut h = Holder::new();
        h.on(Event::State { maximized: true, tiled: NONE });
        let out = h.on(Event::State { maximized: false, tiled: NONE });
        assert_eq!(sizes(&out), [(1144, 808)]);
        assert!(!maximises(&mut h, (1144, 808), small), "guarded");
        assert!(!maximises(&mut h, (1144, 808), small), "still guarded");
        assert!(maximises(&mut h, (1150, 808), small), "the guard ends when the size differs");
        assert!(maximises(&mut holder(false, NONE), (1144, 808), small), "a fresh holder has no guard");

        // The old maximised size allocated again after the restore (found in
        // the owner's test, 2026-11-10).
        let mut h = Holder::new();
        h.on(Event::State { maximized: true, tiled: NONE });
        assert!(!maximises(&mut h, (1928, 1088), mon), "while maximised");
        assert_eq!(sizes(&h.on(Event::State { maximized: false, tiled: NONE })), [(1144, 808)]);
        assert!(!maximises(&mut h, (1928, 1088), mon), "the stale maximised size is guarded");
        assert!(!maximises(&mut h, (1144, 808), mon));
        assert!(!maximises(&mut h, (1200, 900), mon), "another size ends the guard");
        assert!(maximises(&mut h, (1928, 1088), mon), "after the guard the rule applies");
    }

    #[test]
    fn an_unknown_monitor_never_maximises() {
        let mut h = Holder::new();
        let out = h.on(Event::Allocate { window: (5000, 5000), monitor: None });
        assert!(!out.contains(&Action::Maximize));
    }
}
