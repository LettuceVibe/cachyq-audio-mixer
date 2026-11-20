//! Window geometry and restore size (chapter 30 §7.18, owner decisions
//! 2026-11-10 and 2026-11-11).
//!
//! One small state holder with no toolkit types: the GTK handlers feed it
//! events (realize, a size allocation, a window state) and carry out the
//! actions it answers with. Tested without a display (chapter 90 P-24,
//! P-25). The shell never maximises the window by itself (the rule that a
//! mixer near a monitor's size became maximised was withdrawn on 2026-11-11).

use crate::tiled::Tiled;

/// The outer margin on an edge that is not tiled, in logical px (chapter 50 §2).
pub const MARGIN: i32 = 6;
/// The window's default size, margin included (chapter 30 §7.10).
pub const DEFAULT_SIZE: (i32, i32) = (808, 428);

/// The four margins, by edge, in logical px.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Margins {
    pub left: i32,
    pub right: i32,
    pub top: i32,
    pub bottom: i32,
}

/// The margins of chapter 50 §2: 6 on an untiled edge, 0 on a tiled one,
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
    /// A size allocation: the window's size, margin included, logical px.
    Allocate { window: (i32, i32) },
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
}

/// The holder. Starts not maximised, nothing tiled.
#[derive(Debug, Default)]
pub struct Holder {
    maximized: bool,
    tiled: Tiled,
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
            Event::Realize | Event::Allocate { .. } => out.push(Action::SetShadow(self.margins())),
            Event::State { maximized, tiled } => {
                let left_maximise = self.maximized && !maximized;
                self.maximized = maximized;
                self.tiled = tiled;
                out.push(Action::SetShadow(self.margins()));
                // Item 2: every departure from maximise is a restore.
                if left_maximise {
                    out.push(Action::SetSize(DEFAULT_SIZE.0, DEFAULT_SIZE.1));
                }
            }
        }
        out
    }
}

/// Leaving maximise on Windows (chapter 70 §3.5): the window's maximised
/// state is read from Tauri's window events, and a change from on to off
/// restores the default size. Nothing is tiled and no margin is set there, so
/// this is the part of the holder above that item 2 of chapter 30 §7.18 needs,
/// by itself.
#[derive(Debug, Default)]
pub struct MaximiseWatch {
    maximized: bool,
}

impl MaximiseWatch {
    pub const fn new() -> Self {
        MaximiseWatch { maximized: false }
    }

    /// The window now reports `maximized`. Answers the size to restore when
    /// it has just left maximise: exactly one per transition.
    pub fn on_state(&mut self, maximized: bool) -> Option<(i32, i32)> {
        let left = self.maximized && !maximized;
        self.maximized = maximized;
        left.then_some(DEFAULT_SIZE)
    }
}

/// The two configure events a re-apply of the margins causes (chapter 30
/// §7.18 item 1): GTK resets the shadow width to 0 on every allocation of
/// an undecorated window, and GDK on Wayland keeps the geometry by
/// configuring (W − L − R) × (H − T − B); the shell's re-apply configures
/// W × H back. Each would make GTK allocate again: about 60 a second while
/// idle (owner's desktop, 2026-11-10). The shell drops exactly that pair.
#[derive(Debug, Default)]
pub struct ConfigureFilter {
    expected: Vec<(i32, i32)>,
}

impl ConfigureFilter {
    pub fn new() -> Self {
        Self::default()
    }

    /// The margins `m` were re-applied after an allocation of `window`.
    pub fn expect(&mut self, window: (i32, i32), m: Margins) {
        self.expected.clear();
        if m.left + m.right + m.top + m.bottom > 0 {
            self.expected.push((window.0 - m.left - m.right, window.1 - m.top - m.bottom));
            self.expected.push(window);
        }
    }

    /// A configure event of this size arrived: answers whether to drop it.
    /// Any other size clears the expectation and is passed on.
    pub fn drop_configure(&mut self, size: (i32, i32)) -> bool {
        if self.expected.first() == Some(&size) {
            self.expected.remove(0);
            true
        } else {
            self.expected.clear();
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaving_maximise_restores_the_default_size_once() {
        let mut w = MaximiseWatch::new();
        assert_eq!(w.on_state(false), None);
        assert_eq!(w.on_state(true), None);
        assert_eq!(w.on_state(true), None);
        assert_eq!(w.on_state(false), Some((808, 428)));
        assert_eq!(w.on_state(false), None);
        // Again, later.
        assert_eq!(w.on_state(true), None);
        assert_eq!(w.on_state(false), Some((808, 428)));
    }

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
            let want = |tl: bool| if maximized || tl { 0 } else { 6 };
            assert_eq!(m, Margins { left: want(tiled.left), right: want(tiled.right), top: want(tiled.top), bottom: want(tiled.bottom) });
            for v in [m.left, m.right, m.top, m.bottom] {
                assert!(v == 0 || v == 6);
            }
        }
        let s = |tl| {
            let m = margins(false, tl);
            (m.left, m.right, m.top, m.bottom)
        };
        assert_eq!(s(NONE), (6, 6, 6, 6));
        assert_eq!(s(t(false, false, false, true)), (0, 6, 6, 6));
        assert_eq!(s(t(true, false, false, true)), (0, 6, 0, 6));
        assert_eq!(s(t(true, false, true, true)), (0, 6, 0, 0));
        assert_eq!(s(t(true, true, true, true)), (0, 0, 0, 0));
        let m = margins(true, NONE);
        assert_eq!((m.left, m.right, m.top, m.bottom), (0, 0, 0, 0));
    }

    #[test]
    fn p24b_one_shadow_set_after_every_event() {
        let left = t(false, false, false, true);
                let events = [
            Event::Realize,
            Event::Allocate { window: (808, 428) },
            Event::Allocate { window: (808, 428) },
            Event::State { maximized: false, tiled: left },
            Event::Allocate { window: (802, 428) },
            Event::State { maximized: true, tiled: left },
            Event::Allocate { window: (1920, 1080) },
            Event::State { maximized: false, tiled: NONE },
            Event::Allocate { window: (808, 428) },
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
            [(6, 6, 6, 6), (6, 6, 6, 6), (6, 6, 6, 6), (0, 6, 6, 6), (0, 6, 6, 6), (0, 0, 0, 0), (0, 0, 0, 0), (6, 6, 6, 6), (6, 6, 6, 6)]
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
            per_event.push(sizes(&out));
        }
        let at: Vec<usize> = per_event.iter().enumerate().filter(|(_, s)| !s.is_empty()).map(|(i, _)| i).collect();
        assert_eq!(at, [3, 5], "after each maximised → not maximised, and only then");
        assert_eq!(per_event[3], [(808, 428)]);
        assert_eq!(per_event[5], [(808, 428)]);
    }

    #[test]
    fn the_configure_filter_drops_only_the_reset_and_reapply_pair() {
        let m = Margins { left: 6, right: 6, top: 6, bottom: 6 };
        let mut f = ConfigureFilter::new();
        f.expect((808, 428), m);
        assert!(f.drop_configure((796, 416)), "GTK's reset");
        assert!(f.drop_configure((808, 428)), "our re-apply");
        assert!(!f.drop_configure((808, 428)), "a third one is passed on");

        f.expect((808, 428), m);
        assert!(!f.drop_configure((900, 500)), "a compositor configure is passed on");
        assert!(!f.drop_configure((796, 416)), "and clears the expectation");

        let left = Margins { left: 0, right: 6, top: 6, bottom: 6 };
        f.expect((808, 428), left);
        assert!(f.drop_configure((802, 416)));

        f.expect((1920, 1080), Margins { left: 0, right: 0, top: 0, bottom: 0 });
        assert!(!f.drop_configure((1920, 1080)), "no margins: nothing expected");
    }

    #[test]
    fn the_shell_never_asks_for_anything_but_the_margins_and_the_default_size() {
        let mut h = Holder::new();
        for window in [(1932, 1092), (1920, 1080), (808, 428), (5000, 5000)] {
            assert_eq!(h.on(Event::Allocate { window }), [Action::SetShadow(h.margins())]);
        }
    }
}
