//! Moving the window from the top bar (chapter 30 §7.15).
//!
//! On Linux the shell starts the interactive move itself, *inside* the
//! button-press event, because the compositor accepts a move only for the
//! press it has just delivered. The page tells the shell beforehand, through
//! one fire-and-forget command, whether the pointer is over the bar's bare
//! surface (the flag below). This module holds the flag and the pure decision;
//! the toolkit handler that uses them is `gtk_handler` and exists on Linux
//! only. On every other platform the flag is stored and never read.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// "The pointer is over the window-move handle", shared between the command
/// (any thread) and the press handler (the toolkit's main thread). Starts
/// `false`; only the interface sets it.
#[derive(Clone, Default)]
pub struct MoveHandle(Arc<AtomicBool>);

impl MoveHandle {
    pub fn set(&self, over: bool) {
        self.0.store(over, Ordering::Release);
    }

    pub fn get(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// The kind of a button event, free of toolkit types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressKind {
    Single,
    Double,
    Triple,
    Release,
}

/// Whether the handler takes this press: only when the flag is set, the
/// button is the left one (1), and the press is a single or a double press.
pub fn takes_press(flag: bool, button: u32, kind: PressKind) -> bool {
    flag && button == 1 && matches!(kind, PressKind::Single | PressKind::Double)
}

/// The log line for a press that was not taken (debug level).
pub fn not_taken_line(flag: bool, button: u32, kind: PressKind) -> String {
    format!("window move: press not taken (flag {flag}, button {button}, {kind:?})")
}

/// The log line for a press that was taken, with exactly what the move
/// request was given.
pub fn taken_line(button: u32, x: i32, y: i32, time: u32) -> String {
    format!("window move: press taken, begin_move_drag(button {button}, x {x}, y {y}, time {time})")
}

#[cfg(target_os = "linux")]
pub use gtk_handler::connect;

#[cfg(target_os = "linux")]
mod gtk_handler {
    use gtk::gdk::EventType;
    use gtk::glib::Propagation;
    use gtk::prelude::*;
    use webkit2gtk::WebView;

    use super::{not_taken_line, taken_line, takes_press, MoveHandle, PressKind};

    fn kind_of(t: EventType) -> PressKind {
        match t {
            EventType::ButtonPress => PressKind::Single,
            EventType::DoubleButtonPress => PressKind::Double,
            EventType::TripleButtonPress => PressKind::Triple,
            _ => PressKind::Release,
        }
    }

    /// Connects the press handler to the main window's web view. It runs
    /// before the web view's own handling (a plain, not an "after",
    /// connection), so a press it takes never reaches the page. Must be
    /// called on the toolkit's main thread; connected once, it lives as long
    /// as the web view.
    pub fn connect(view: &WebView, handle: MoveHandle) {
        view.connect_button_press_event(move |view, event| {
            let kind = kind_of(event.event_type());
            let button = event.button();
            let flag = handle.get();
            if !takes_press(flag, button, kind) {
                log::debug!("{}", not_taken_line(flag, button, kind));
                return Propagation::Proceed;
            }
            let Some(window) = view.toplevel().and_then(|w| w.downcast::<gtk::Window>().ok()) else {
                log::debug!("window move: press not taken (no top-level window)");
                return Propagation::Proceed;
            };
            let (x_root, y_root) = event.root();
            let (x, y) = (x_root.round() as i32, y_root.round() as i32);
            let time = event.time();
            window.begin_move_drag(button as i32, x, y, time);
            log::debug!("{}", taken_line(button, x, y, time));
            Propagation::Stop
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// P-21: every combination of the flag, the button and the kind of press.
    #[test]
    fn takes_exactly_a_left_single_or_double_press_with_the_flag_set() {
        let kinds = [PressKind::Single, PressKind::Double, PressKind::Triple, PressKind::Release];
        let mut yes = Vec::new();
        let mut total = 0;
        for flag in [true, false] {
            for button in [1u32, 2, 3, 8] {
                for kind in kinds {
                    total += 1;
                    if takes_press(flag, button, kind) {
                        yes.push((flag, button, kind));
                    }
                }
            }
        }
        assert_eq!(total, 32);
        assert_eq!(yes, vec![(true, 1, PressKind::Single), (true, 1, PressKind::Double)]);
        assert!(!takes_press(false, 1, PressKind::Single), "the flag false never takes a press");
    }

    #[test]
    fn the_flag_starts_false_and_follows_the_command() {
        let h = MoveHandle::default();
        assert!(!h.get());
        let other = h.clone();
        other.set(true);
        assert!(h.get(), "the clones share one flag");
        h.set(false);
        assert!(!other.get());
    }

    #[test]
    fn the_log_lines_say_what_was_decided() {
        let n = not_taken_line(false, 1, PressKind::Single);
        assert!(n.contains("not taken") && n.contains("flag false") && n.contains("button 1") && n.contains("Single"));
        let t = taken_line(1, 640, 12, 987654);
        assert!(t.contains("taken") && t.contains("button 1") && t.contains("x 640") && t.contains("y 12") && t.contains("time 987654"));
    }
}
