//! Window geometry, restore size and full-monitor maximise (chapter 30
//! §7.18, owner decisions 2026-11-10).
//!
//! One small state holder with no toolkit types: the GTK handlers feed it
//! events (realize, a size allocation, a window state) and carry out the
//! actions it answers with. Tested without a display (chapter 90 P-24 to
//! P-26).

use crate::tiled::Tiled;

/// The outer margin on an edge that is not tiled, in logical px (chapter 50 §2).
pub const MARGIN: i32 = 6;
/// A mixer within this many px of a monitor's size, in both dimensions,
/// is maximised (chapter 30 §7.18 item 3, owner decision 2026-11-10).
pub const SNAP_TO_MAXIMISE_PX: i32 = 15;
/// Item 3 is checked once the allocated size has stayed the same this long
/// (ms): during an interactive resize the compositor would undo a maximise
/// (owner's test, 2026-11-10). The same pause as the remembered size.
pub const SETTLE_MS: u64 = 400;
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
    /// The settle timer fired: the sizes of every monitor of the display,
    /// logical px. Every monitor, because on Wayland GDK cannot tell which
    /// one the window is on.
    Settled { monitors: Vec<(i32, i32)> },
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
    /// (Re)start the settle timer; when it fires, feed `Event::Settled`.
    ArmSettle,
    /// Cancel a pending settle timer.
    CancelSettle,
    /// A work area was learned (the holder's list changed): save the list.
    Learn(i32, i32),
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
    /// The size of the last allocation.
    size: Option<(i32, i32)>,
    /// A settle timer is pending (armed and not cancelled).
    armed: bool,
    /// Work areas learned while maximised, most recent first.
    learned: Vec<(i32, i32)>,
    /// Item 3 asked to maximise and the maximised size has not settled yet:
    /// leaving maximise now means the compositor refused it (e.g. during an
    /// interactive resize), not a restore (owner's test, 2026-11-11).
    own_pending: bool,
}

impl Holder {
    pub fn new() -> Self {
        Self::default()
    }

    /// A holder that already knows these work areas (from the file).
    pub fn with_learned(learned: Vec<(i32, i32)>) -> Self {
        Holder { learned, ..Self::default() }
    }

    /// The learned work areas, most recent first.
    pub fn learned(&self) -> &[(i32, i32)] {
        &self.learned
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
                let refused = left_maximise && std::mem::take(&mut self.own_pending);
                if refused {
                    log::debug!("window maximise refused by the compositor: size kept, trying again once it settles");
                }
                self.maximized = maximized;
                self.tiled = tiled;
                if maximized && std::mem::take(&mut self.armed) {
                    out.push(Action::CancelSettle);
                }
                out.push(Action::SetShadow(self.margins()));
                if left_maximise && !refused {
                    out.push(Action::SetSize(DEFAULT_SIZE.0, DEFAULT_SIZE.1));
                    self.guard = Guard::AwaitingDefault;
                }
            }
            Event::Allocate { window } => {
                out.push(Action::SetShadow(self.margins()));
                self.follow_guard(window);
                if self.size != Some(window) {
                    self.size = Some(window);
                    self.armed = true;
                    out.push(Action::ArmSettle);
                }
            }
            Event::Settled { monitors } => {
                if !std::mem::take(&mut self.armed) {
                    return out;
                }
                if self.maximized {
                    self.own_pending = false;
                    // Margins are 0: the window is the work area.
                    if let Some(size) = self.size {
                        if crate::work_areas::learn(&mut self.learned, size) {
                            out.push(Action::Learn(size.0, size.1));
                        }
                    }
                } else if self.full_monitor(&monitors) {
                    self.own_pending = true;
                    out.push(Action::Maximize);
                }
            }
        }
        out
    }

    /// The guard after a restore, updated by every allocation.
    fn follow_guard(&mut self, window: (i32, i32)) {
        match self.guard {
            Guard::Off => {}
            Guard::AwaitingDefault => {
                if window == DEFAULT_SIZE {
                    self.guard = Guard::AtDefault;
                }
            }
            Guard::AtDefault => {
                if window != DEFAULT_SIZE {
                    self.guard = Guard::Off;
                }
            }
        }
    }

    /// Item 3, once the size has settled.
    fn full_monitor(&self, monitors: &[(i32, i32)]) -> bool {
        let Some(window) = self.size else { return false };
        if self.maximized || self.guard != Guard::Off {
            return false;
        }
        let m = self.margins();
        let mixer = (window.0 - m.left - m.right, window.1 - m.top - m.bottom);
        let matched = candidates(monitors, &self.learned)
            .into_iter()
            .find(|c| c.contains(mixer));
        if let Some(c) = matched {
            log::debug!(
                "window mixer {}x{} within {} {}x{} (range {}..={} x {}..={})",
                mixer.0, mixer.1, c.kind, c.size.0, c.size.1, c.min.0, c.max.0, c.min.1, c.max.1
            );
        }
        matched.is_some()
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

/// A learned work area belongs to a monitor when it fits inside it and is
/// at most this much smaller in each dimension (a panel's space).
pub const PANEL_MAX_PX: i32 = 200;

/// One size range item 3 maximises in (chapter 30 §7.18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    /// What it was made from: "monitor", "work area" or "learned work area".
    pub kind: &'static str,
    /// The size named in the log.
    pub size: (i32, i32),
    pub min: (i32, i32),
    pub max: (i32, i32),
}

impl Candidate {
    fn contains(&self, mixer: (i32, i32)) -> bool {
        (self.min.0..=self.max.0).contains(&mixer.0) && (self.min.1..=self.max.1).contains(&mixer.1)
    }
}

/// Item 3's ranges: a monitor with a learned work area maximises from the
/// area − 15 up to the monitor + 15 (no snap point inside the panel); one
/// without, the monitor ± 15; a learned area that belongs to no monitor,
/// the area ± 15 (owner decisions, 2026-11-10).
pub fn candidates(monitors: &[(i32, i32)], learned: &[(i32, i32)]) -> Vec<Candidate> {
    let p = SNAP_TO_MAXIMISE_PX;
    let belongs = |a: (i32, i32), m: (i32, i32)| a.0 <= m.0 && a.1 <= m.1 && m.0 - a.0 <= PANEL_MAX_PX && m.1 - a.1 <= PANEL_MAX_PX;
    let mut out = Vec::new();
    for &m in monitors {
        match learned.iter().find(|&&a| belongs(a, m)) {
            Some(&a) => out.push(Candidate { kind: "work area", size: a, min: (a.0 - p, a.1 - p), max: (m.0 + p, m.1 + p) }),
            None => out.push(Candidate { kind: "monitor", size: m, min: (m.0 - p, m.1 - p), max: (m.0 + p, m.1 + p) }),
        }
    }
    for &a in learned {
        if !monitors.iter().any(|&m| belongs(a, m)) {
            out.push(Candidate { kind: "learned work area", size: a, min: (a.0 - p, a.1 - p), max: (a.0 + p, a.1 + p) });
        }
    }
    out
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
            assert!(!out.contains(&Action::Maximize));
            per_event.push(sizes(&out));
        }
        let at: Vec<usize> = per_event.iter().enumerate().filter(|(_, s)| !s.is_empty()).map(|(i, _)| i).collect();
        assert_eq!(at, [3, 5], "after each maximised → not maximised, and only then");
        assert_eq!(per_event[3], [(808, 428)]);
        assert_eq!(per_event[5], [(808, 428)]);
    }

    /// Feeds one allocation; answers whether it armed the settle timer.
    fn alloc(h: &mut Holder, window: (i32, i32)) -> bool {
        let out = h.on(Event::Allocate { window });
        assert!(sizes(&out).is_empty(), "no set-size from an allocation");
        assert!(!out.contains(&Action::Maximize), "no maximise from an allocation");
        out.contains(&Action::ArmSettle)
    }

    /// Feeds "settled"; answers whether it maximised.
    fn settled(h: &mut Holder, monitors: &[(i32, i32)]) -> bool {
        let out = h.on(Event::Settled { monitors: monitors.to_vec() });
        assert!(sizes(&out).is_empty(), "no set-size from settled");
        out.contains(&Action::Maximize)
    }

    /// A fresh-holder case: one allocation, then settled.
    fn maximises(h: &mut Holder, window: (i32, i32), monitors: &[(i32, i32)]) -> bool {
        alloc(h, window);
        settled(h, monitors)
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
        assert!(fresh((1932, 1092), &one), "(a) equal");
        assert!(fresh((1917, 1077), &one), "(b) 15 short in both");
        assert!(!fresh((1916, 1092), &one), "(c) 16 short in width");
        assert!(fresh((1947, 1107), &one), "(d) 15 over in both");
        assert!(!fresh((1948, 1092), &one), "(e) 16 over in width");
        assert!(maximises(&mut holder(false, lr), (1920, 1092), &one), "(f) left and right tiled");
        assert!(maximises(&mut holder(false, all), (1920, 1080), &one), "(g) all four tiled");
        assert!(!maximises(&mut holder(true, NONE), (1920, 1080), &one), "(h) already maximised");
        assert!(!fresh((1932, 1092), &[]), "(i) no monitor");
        let owner = [(1707, 960), (1920, 1080), (1200, 675)];
        assert!(!fresh((1719, 951), &owner), "(j) the owner's case");
        assert!(fresh((1212, 687), &owner), "(k) a monitor of that size");
        assert!(!fresh((808, 428), &[(640, 360)]), "(l) far over a small monitor");
        assert!(fresh((808, 428), &[(796, 416)]), "(m)");

        // (n) a drag: each new size arms the timer; settled once.
        let mut h = Holder::new();
        assert!(alloc(&mut h, (1908, 1068)));
        assert!(alloc(&mut h, (1932, 1092)));
        assert!(alloc(&mut h, (1938, 1098)));
        assert!(settled(&mut h, &one), "(n)");

        // (o) repeats do not re-arm.
        let mut h = Holder::new();
        assert!(alloc(&mut h, (1932, 1092)));
        for _ in 0..3 {
            assert!(!alloc(&mut h, (1932, 1092)));
        }
        assert!(settled(&mut h, &one), "(o)");

        // (p) entering maximise cancels the timer.
        let mut h = Holder::new();
        assert!(alloc(&mut h, (1932, 1092)));
        let out = h.on(Event::State { maximized: true, tiled: NONE });
        assert!(out.contains(&Action::CancelSettle));
        assert!(!settled(&mut h, &one), "(p)");

        // (q) the restore guard waits for the default size.
        let mut h = Holder::new();
        h.on(Event::State { maximized: true, tiled: NONE });
        assert!(alloc(&mut h, (1932, 1092)), "(2) while maximised: arms (to learn)");
        assert_eq!(sizes(&h.on(Event::State { maximized: false, tiled: NONE })), [(808, 428)]);
        alloc(&mut h, (1932, 1092)); // (4): the same size as (2)
        assert!(alloc(&mut h, (1719, 951)), "(5)");
        assert!(alloc(&mut h, (1932, 1092)), "(6)");
        assert!(!settled(&mut h, &one), "guard waits for the default");
        assert!(alloc(&mut h, (808, 428)), "(7)");
        assert!(!alloc(&mut h, (808, 428)), "(8)");
        assert!(!settled(&mut h, &one), "guard still on at the default");
        assert!(alloc(&mut h, (1932, 1092)), "(9)");
        assert!(settled(&mut h, &one), "the guard has ended");

        // (r) on a small monitor.
        let small = [(796, 416)];
        let mut h = Holder::new();
        h.on(Event::State { maximized: true, tiled: NONE });
        assert_eq!(sizes(&h.on(Event::State { maximized: false, tiled: NONE })), [(808, 428)]);
        assert!(alloc(&mut h, (808, 428)));
        assert!(!alloc(&mut h, (808, 428)));
        assert!(!settled(&mut h, &small));
        assert!(alloc(&mut h, (810, 430)));
        assert!(settled(&mut h, &small), "(r)");

        // Learned work areas, monitors [1707 × 960].
        let dp2 = [(1707, 960)];
        assert!(maximises(&mut Holder::with_learned(vec![(1707, 938)]), (1712, 942), &dp2), "(s)");
        assert!(!maximises(&mut Holder::with_learned(vec![(1707, 938)]), (1719, 932), &dp2), "(t)");
        assert!(!maximises(&mut Holder::new(), (1712, 942), &dp2), "(u)");

        // (v) learning while maximised.
        let learns = |out: &[Action]| -> Vec<(i32, i32)> {
            out.iter().filter_map(|a| if let Action::Learn(w, h) = a { Some((*w, *h)) } else { None }).collect()
        };
        let mut h = Holder::new();
        h.on(Event::State { maximized: true, tiled: NONE });
        assert!(alloc(&mut h, (1707, 938)));
        let out = h.on(Event::Settled { monitors: dp2.to_vec() });
        assert_eq!(learns(&out), [(1707, 938)]);
        assert!(!out.contains(&Action::Maximize));
        assert!(!alloc(&mut h, (1707, 938)));
        assert!(learns(&h.on(Event::Settled { monitors: dp2.to_vec() })).is_empty());
        assert!(alloc(&mut h, (1700, 900)));
        assert_eq!(learns(&h.on(Event::Settled { monitors: dp2.to_vec() })), [(1700, 900)]);
        assert_eq!(h.learned(), [(1700, 900), (1707, 938)]);
        assert!(alloc(&mut h, (1707, 938)));
        assert_eq!(learns(&h.on(Event::Settled { monitors: dp2.to_vec() })), [(1707, 938)]);
        assert_eq!(h.learned(), [(1707, 938), (1700, 900)]);

        // (w) at most 8, the oldest dropped.
        let eight: Vec<(i32, i32)> = (0..8).map(|i| (1000 + i, 500)).collect();
        let mut h = Holder::with_learned(eight);
        h.on(Event::State { maximized: true, tiled: NONE });
        alloc(&mut h, (1707, 938));
        assert_eq!(learns(&h.on(Event::Settled { monitors: dp2.to_vec() })), [(1707, 938)]);
        assert_eq!(h.learned().len(), 8);
        assert_eq!(h.learned()[0], (1707, 938));
        assert_eq!(h.learned()[7], (1006, 500));
    }

    #[test]
    fn p26_a_learned_work_area_replaces_its_monitor() {
        // Window = mixer + 12 (margins 6).
        let fresh = |learned: Vec<(i32, i32)>, mixer: (i32, i32), monitors: &[(i32, i32)]| {
            maximises(&mut Holder::with_learned(learned), (mixer.0 + 12, mixer.1 + 12), monitors)
        };
        let dp2 = [(1707, 960)];
        let l = || vec![(1707, 938)];
        // (x)
        assert!(fresh(l(), (1707, 923), &dp2), "15 above the panel");
        assert!(!fresh(l(), (1707, 922), &dp2));
        assert!(fresh(l(), (1707, 950), &dp2), "into the panel");
        assert!(fresh(l(), (1707, 975), &dp2), "M + 15");
        assert!(!fresh(l(), (1707, 976), &dp2));
        assert!(fresh(l(), (1692, 938), &dp2));
        assert!(!fresh(l(), (1691, 938), &dp2));
        // (y) a monitor without a learned area keeps ±15.
        assert!(fresh(l(), (1920, 1080), &[(1707, 960), (1920, 1080)]));
        // (z) a learned area of no current monitor: ±15.
        assert!(fresh(vec![(1200, 675)], (1200, 675), &dp2));
        assert!(!fresh(vec![(1200, 675)], (1216, 675), &dp2));
        // (aa) the most recent area of a monitor is used.
        assert!(!fresh(vec![(1707, 938), (1707, 900)], (1707, 900), &dp2));
        // (ab) the owner's earlier case.
        assert!(fresh(l(), (1707, 939), &dp2));
    }

    #[test]
    fn p26_a_refused_maximise_is_not_a_restore() {
        let one = [(1920, 1080)];
        // (ac) refused before its size settled: no set-size, no guard.
        let mut h = Holder::new();
        alloc(&mut h, (1932, 1092));
        assert!(settled(&mut h, &one));
        h.on(Event::State { maximized: true, tiled: NONE });
        let out = h.on(Event::State { maximized: false, tiled: NONE });
        assert!(sizes(&out).is_empty(), "refused: no set-size");
        assert!(alloc(&mut h, (1918, 1078)));
        assert!(settled(&mut h, &one), "tries again; no guard");

        // (ad) settled while maximised: a real maximise, restored as usual.
        let mut h = Holder::new();
        alloc(&mut h, (1932, 1092));
        assert!(settled(&mut h, &one));
        h.on(Event::State { maximized: true, tiled: NONE });
        alloc(&mut h, (1920, 1080));
        h.on(Event::Settled { monitors: one.to_vec() });
        assert_eq!(sizes(&h.on(Event::State { maximized: false, tiled: NONE })), [(808, 428)]);
        alloc(&mut h, (1932, 1092));
        assert!(!settled(&mut h, &one), "the guard is on");

        // (ae) not ours (the button): restored at once.
        let mut h = Holder::new();
        h.on(Event::State { maximized: true, tiled: NONE });
        assert_eq!(sizes(&h.on(Event::State { maximized: false, tiled: NONE })), [(808, 428)]);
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
    fn an_unknown_monitor_never_maximises() {
        let mut h = Holder::new();
        h.on(Event::Allocate { window: (5000, 5000) });
        assert!(!h.on(Event::Settled { monitors: vec![] }).contains(&Action::Maximize));
    }
}
