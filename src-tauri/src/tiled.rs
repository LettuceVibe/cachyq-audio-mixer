//! Tiled edges (chapter 30 §7.16).
//!
//! A window the desktop has tiled lies flush against the screen edge on its
//! tiled edges (chapter 50 §2). Tauri reports maximised but not tiled, so on
//! Linux the shell watches the GTK top-level's `window-state-event` and keeps
//! the four per-edge flags here; the command "get window tiled" answers them
//! and every change goes to the interface as the window-tiled notice. On every
//! other platform nothing is connected and the flags stay all `false`.
//! The same Linux handlers also feed the window-geometry holder of §7.18.

use std::sync::{Arc, Mutex};

use serde::Serialize;

/// The window-tiled notice's event name.
pub const EVENT_WINDOW_TILED: &str = "window-tiled";

/// Which edges the desktop has tiled. These field names cross the boundary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Tiled {
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
    pub left: bool,
}

impl Tiled {
    /// The debug line the owner reads to see what the desktop reports.
    pub fn log_line(&self) -> String {
        format!(
            "window tiled: top={} right={} bottom={} left={}",
            self.top, self.right, self.bottom, self.left
        )
    }
}

/// The flags last kept, shared between the toolkit handler (main thread) and
/// the command (any thread). All `false` until the toolkit first reports.
#[derive(Clone, Default)]
pub struct TiledState(Arc<Mutex<Tiled>>);

impl TiledState {
    pub fn get(&self) -> Tiled {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Keeps `new` and says whether it differs from the flags kept before.
    pub fn update(&self, new: Tiled) -> bool {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if *kept == new {
            return false;
        }
        *kept = new;
        true
    }
}

#[cfg(target_os = "linux")]
pub use gtk_watcher::{connect, from_state};

#[cfg(target_os = "linux")]
mod gtk_watcher {
    use gtk::gdk::WindowState;
    use gtk::glib::Propagation;
    use gtk::prelude::*;
    use tauri::{AppHandle, Emitter};

    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::Duration;

    use super::{Tiled, TiledState, EVENT_WINDOW_TILED};
    use crate::window_geometry as geo;

    /// The four per-edge flags of a `GdkWindowState`. The older `TILED` flag,
    /// which names no edge, is not used.
    pub fn from_state(state: WindowState) -> Tiled {
        Tiled {
            top: state.contains(WindowState::TOP_TILED),
            right: state.contains(WindowState::RIGHT_TILED),
            bottom: state.contains(WindowState::BOTTOM_TILED),
            left: state.contains(WindowState::LEFT_TILED),
        }
    }

    /// Connects the watcher to the main window's top-level and reads the
    /// current state once. Must run on the toolkit's main thread, before the
    /// window is first shown; connected once, it lives as long as the window.
    /// Carries out the geometry holder's actions on the top-level (chapter 30
    /// §7.18). The margins are logged only when they differ from those set
    /// before.
    fn carry_out(win: &gtk::ApplicationWindow, actions: Vec<geo::Action>, g: &Rc<Geo>) {
        let last = &g.last;
        for action in actions {
            match action {
                geo::Action::SetShadow(m) => {
                    let Some(w) = win.window() else { continue };
                    // GTK's argument order: left, right, top, bottom. Nothing is drawn.
                    w.set_shadow_width(m.left, m.right, m.top, m.bottom);
                    if last.get() != Some(m) {
                        last.set(Some(m));
                        log::debug!(
                            "window geometry margins: left={} right={} top={} bottom={}",
                            m.left, m.right, m.top, m.bottom
                        );
                    }
                }
                geo::Action::SetSize(w, h) => {
                    log::debug!("window restored: set size {w}x{h}");
                    win.resize(w, h);
                }
                geo::Action::Maximize => {
                    log::debug!("window as large as its monitor: maximising");
                    win.maximize();
                }
                geo::Action::Learn(w, h) => {
                    log::debug!("window work area learned: {w}x{h}");
                    let list = g.holder.borrow().learned().to_vec();
                    if let Err(e) = g.areas.save(&list) {
                        log::warn!("cannot save {}: {e}", g.areas.path().display());
                    }
                }
                geo::Action::CancelSettle => {
                    if let Some(old) = g.timer.borrow_mut().take() {
                        old.remove();
                    }
                }
                geo::Action::ArmSettle => {
                    if let Some(old) = g.timer.borrow_mut().take() {
                        old.remove();
                    }
                    let (g2, w2) = (g.clone(), win.clone());
                    let id = gtk::glib::timeout_add_local_once(Duration::from_millis(geo::SETTLE_MS), move || {
                        g2.timer.borrow_mut().take();
                        let actions = g2.holder.borrow_mut().on(geo::Event::Settled { monitors: monitor_sizes(&w2) });
                        carry_out(&w2, actions, &g2);
                    });
                    *g.timer.borrow_mut() = Some(id);
                }
            }
        }
    }

    /// The geometry holder and what the GTK side keeps with it.
    struct Geo {
        holder: RefCell<geo::Holder>,
        /// The margins last set, for logging only their changes.
        last: Cell<Option<geo::Margins>>,
        /// The pending settle timer of item 3.
        timer: RefCell<Option<gtk::glib::SourceId>>,
        /// Where the learned work areas are kept.
        areas: crate::work_areas::WorkAreasFile,
        /// Drops the configure pair a re-apply of the margins causes.
        filter: RefCell<geo::ConfigureFilter>,
    }

    /// The sizes of every monitor of the display, in logical px. Every one:
    /// on Wayland GDK cannot tell which monitor the window is on (its
    /// margin can enter a neighbouring output), chapter 30 §7.18 item 3.
    fn monitor_sizes(win: &gtk::ApplicationWindow) -> Vec<(i32, i32)> {
        let display = WidgetExt::display(win);
        (0..display.n_monitors())
            .filter_map(|i| display.monitor(i))
            .map(|m| {
                let g = m.geometry();
                (g.width(), g.height())
            })
            .collect()
    }

    /// The edge-band answer for one event (chapter 30 §7.19), with the
    /// debug line the first time each kind is stopped.
    fn band_stops(win: &gtk::ApplicationWindow, kind: crate::edge_band::Kind, root: (f64, f64), logged: &Cell<u8>) -> bool {
        use crate::edge_band::{band, stops, Kind, Window};
        let Some(w) = win.window() else { return false };
        // On Wayland the top-level's origin is (0, 0); elsewhere this turns
        // root coordinates into the top-level's own, as tao does.
        let (left, top) = w.position();
        let (x, y) = (root.0 - left as f64, root.1 - top as f64);
        let state = Window {
            width: w.width(),
            height: w.height(),
            scale: w.scale_factor(),
            decorated: win.is_decorated(),
            resizable: win.is_resizable(),
            maximized: win.is_maximized(),
        };
        let stop = stops(&state, kind, x, y);
        if stop {
            let (bit, name) = match kind {
                Kind::Motion => (1, "motion"),
                Kind::Press(_) => (2, "press"),
                _ => (4, "touch"),
            };
            if logged.get() & bit == 0 {
                logged.set(logged.get() | bit);
                log::debug!("edge band: stopped {name} at {},{} (band {})", x.trunc(), y.trunc(), band(state.scale));
            }
        }
        stop
    }

    pub fn connect(window: &gtk::ApplicationWindow, state: TiledState, app: AppHandle, areas: crate::work_areas::WorkAreasFile) {
        let start = window.window().map(|w| from_state(w.state())).unwrap_or_default();
        state.update(start);
        log::debug!("{}", start.log_line());

        // The geometry holder (chapter 30 §7.18), on the main thread only.
        let learned = areas.load();
        let g = Rc::new(Geo {
            holder: RefCell::new(geo::Holder::with_learned(learned)),
            last: Cell::new(None),
            timer: RefCell::new(None),
            areas,
            filter: RefCell::new(geo::ConfigureFilter::new()),
        });
        if let Some(w) = window.window() {
            let s = w.state();
            let mut h = g.holder.borrow_mut();
            let mut actions = h.on(geo::Event::State {
                maximized: s.contains(WindowState::MAXIMIZED),
                tiled: from_state(s),
            });
            // The start state is not a transition out of maximise.
            actions.retain(|a| !matches!(a, geo::Action::SetSize(..)));
            drop(h);
            carry_out(window, actions, &g);
        }
        {
            let g = g.clone();
            window.connect_realize(move |win| {
                let actions = g.holder.borrow_mut().on(geo::Event::Realize);
                carry_out(win, actions, &g);
            });
        }
        {
            // Runs after GTK's own allocation, which resets the shadow width.
            let g = g.clone();
            window.connect_size_allocate(move |win, alloc| {
                let size = (alloc.width(), alloc.height());
                let actions = g.holder.borrow_mut().on(geo::Event::Allocate { window: size });
                if let Some(m) = actions.iter().find_map(|a| if let geo::Action::SetShadow(m) = a { Some(*m) } else { None }) {
                    g.filter.borrow_mut().expect(size, m);
                }
                carry_out(win, actions, &g);
            });
        }
        {
            // Item 1: the reset-and-re-apply pair is not passed on to GTK,
            // which would allocate again at the frame rate.
            let g = g.clone();
            window.connect_configure_event(move |_, ev| {
                let (w, h) = ev.size();
                g.filter.borrow_mut().drop_configure((w as i32, h as i32))
            });
        }
        // Chapter 30 §7.19: tao's own resize band is switched off. These are
        // connected before tao wires the window up, so they run first.
        {
            use crate::edge_band::Kind;
            let logged = Rc::new(Cell::new(0u8));
            let l = logged.clone();
            window.connect_motion_notify_event(move |win, event| {
                if band_stops(win, Kind::Motion, event.root(), &l) {
                    if let Some(w) = win.window() {
                        if w.cursor().is_some() {
                            w.set_cursor(None);
                        }
                    }
                    return Propagation::Stop;
                }
                Propagation::Proceed
            });
            let l = logged.clone();
            window.connect_button_press_event(move |win, event| {
                if band_stops(win, Kind::Press(event.button()), event.root(), &l) {
                    return Propagation::Stop;
                }
                Propagation::Proceed
            });
            window.connect_touch_event(move |win, event| {
                let kind = if event.event_type() == gtk::gdk::EventType::TouchBegin { Kind::TouchBegin } else { Kind::OtherTouch };
                match event.root_coords() {
                    Some(root) if band_stops(win, kind, root, &logged) => Propagation::Stop,
                    _ => Propagation::Proceed,
                }
            });
            log::debug!("edge band: own handlers connected before tao");
        }
        window.connect_window_state_event(move |win, event| {
            let s = event.new_window_state();
            let actions = g.holder.borrow_mut().on(geo::Event::State {
                maximized: s.contains(WindowState::MAXIMIZED),
                tiled: from_state(s),
            });
            carry_out(win, actions, &g);
            let new = from_state(event.new_window_state());
            if state.update(new) {
                log::debug!("{}", new.log_line());
                if let Err(e) = app.emit(EVENT_WINDOW_TILED, new) {
                    log::warn!("window tiled: cannot tell the interface ({e})");
                }
            }
            // Never consumed: the toolkit's and Tauri's own handling still run.
            Propagation::Proceed
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_untiled_and_reports_only_changes() {
        let s = TiledState::default();
        assert_eq!(s.get(), Tiled::default());
        assert!(!s.update(Tiled::default()), "no change from the start");
        let left = Tiled { left: true, ..Tiled::default() };
        assert!(s.update(left));
        assert!(!s.update(left), "the same flags again are no change");
        assert_eq!(s.get(), left);
        let clone = s.clone();
        assert!(clone.update(Tiled::default()));
        assert_eq!(s.get(), Tiled::default(), "the clones share one value");
    }

    #[test]
    fn the_payload_and_log_line_use_the_four_edge_names() {
        let t = Tiled { top: true, right: false, bottom: true, left: true };
        assert_eq!(
            serde_json::to_value(t).unwrap(),
            serde_json::json!({ "top": true, "right": false, "bottom": true, "left": true })
        );
        assert_eq!(t.log_line(), "window tiled: top=true right=false bottom=true left=true");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn maps_each_per_edge_flag_and_ignores_the_edgeless_one() {
        use gtk::gdk::WindowState as W;
        assert_eq!(from_state(W::empty()), Tiled::default());
        assert_eq!(from_state(W::TILED), Tiled::default(), "TILED alone names no edge");
        assert_eq!(from_state(W::TOP_TILED), Tiled { top: true, ..Tiled::default() });
        assert_eq!(from_state(W::RIGHT_TILED), Tiled { right: true, ..Tiled::default() });
        assert_eq!(from_state(W::BOTTOM_TILED), Tiled { bottom: true, ..Tiled::default() });
        assert_eq!(from_state(W::LEFT_TILED), Tiled { left: true, ..Tiled::default() });
        let left_half = W::TILED | W::TOP_TILED | W::BOTTOM_TILED | W::LEFT_TILED | W::FOCUSED | W::MAXIMIZED;
        assert_eq!(from_state(left_half), Tiled { top: true, right: false, bottom: true, left: true });
        assert_eq!(
            from_state(W::TOP_TILED | W::RIGHT_TILED | W::BOTTOM_TILED | W::LEFT_TILED),
            Tiled { top: true, right: true, bottom: true, left: true }
        );
    }
}
