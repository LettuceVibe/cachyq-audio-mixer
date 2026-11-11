//! Tauri's own resize band on the web view is removed (chapter 30 §7.21).
//!
//! tauri-runtime-wry (the layer between Tauri and the web view) connects
//! three handlers of its own to the web view of every window, right after it
//! builds the web view: pointer motion, button press and touch. For an
//! undecorated, resizable, unmaximised window, inside a band of 5 × the GDK
//! scale factor along every edge of the top-level, the motion handler sets a
//! resize cursor and answers "stop", and the press handler starts a resize
//! and answers "stop". They run before anything the shell connects later and
//! before the page, so in that band (10 px at 150 % scaling, wider than the
//! 6 px margin) the page's grips, its dead zone and the shell's own press
//! handler never saw an event: the window resized from anywhere along every
//! edge.
//!
//! Tauri gives no option to turn the band off, so the shell disconnects those
//! three handlers before it connects its own. This module holds the rule for
//! which handlers to disconnect, free of toolkit types, and the toolkit code
//! that carries it out, which exists on Linux only.
//!
//! The facts are copied from the versions in `Cargo.lock`: tauri-runtime-wry
//! 2.12.3, `src/undecorated_resizing.rs` (`attach_resize_handler`, called
//! from `create_webview` in `src/lib.rs`), and wry 0.57.1,
//! `src/webkitgtk/synthetic_mouse_events.rs`, which connects one more press
//! handler before Tauri's (the back and forward mouse buttons) that must
//! stay. If either version changes, check both files again.

/// The three signals Tauri's band listens to, with the number of handlers
/// connected to each on the web view when the shell's set-up runs, in the
/// order they were connected: Tauri's is always the last.
pub const SIGNALS: [(&str, usize); 3] = [
    // Tauri's motion handler only.
    ("motion-notify-event", 1),
    // wry's handler for the back and forward buttons, then Tauri's.
    ("button-press-event", 2),
    // Tauri's touch handler only.
    ("touch-event", 1),
];

/// Which of a signal's handlers to disconnect: the last one connected, and
/// only when there are exactly as many as the copied versions connect.
/// Anything else means the layers below have changed, and nothing is
/// disconnected.
pub fn to_disconnect(expected: usize, connected: &[u64]) -> Option<u64> {
    if connected.len() == expected {
        connected.last().copied()
    } else {
        None
    }
}

/// The log line for one signal (debug when disconnected, warn otherwise).
pub fn line(signal: &str, expected: usize, connected: &[u64], removed: Option<u64>) -> String {
    match removed {
        Some(_) => format!("web view band: disconnected Tauri's {signal} handler ({} connected)", connected.len()),
        None => format!(
            "web view band: {signal} has {} handlers, expected {expected}; Tauri's resize band is left in place",
            connected.len()
        ),
    }
}

#[cfg(target_os = "linux")]
pub use gtk_glue::disconnect;

#[cfg(target_os = "linux")]
mod gtk_glue {
    use std::ffi::CString;

    use gtk::glib::gobject_ffi;
    use gtk::glib::translate::{IntoGlib, ToGlibPtr};
    use gtk::prelude::*;
    use webkit2gtk::WebView;

    use super::{line, to_disconnect, SIGNALS};

    /// The ids of every handler connected to `signal` on the object, in the
    /// order they were connected. GObject can only find one handler at a
    /// time, the first that matches, so each one found is blocked while the
    /// search goes on and unblocked again at the end.
    ///
    /// Safety: `object` must be a live GObject, and this must run on the
    /// thread that owns it.
    unsafe fn handlers(object: *mut gobject_ffi::GObject, signal_id: u32) -> Vec<u64> {
        let mask = gobject_ffi::G_SIGNAL_MATCH_ID | gobject_ffi::G_SIGNAL_MATCH_UNBLOCKED;
        let mut found = Vec::new();
        loop {
            let id = gobject_ffi::g_signal_handler_find(
                object,
                mask,
                signal_id,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if id == 0 {
                break;
            }
            gobject_ffi::g_signal_handler_block(object, id);
            found.push(id);
        }
        for id in &found {
            gobject_ffi::g_signal_handler_unblock(object, *id);
        }
        found.into_iter().map(|id| id as u64).collect()
    }

    /// Disconnects Tauri's own resize-band handlers from the main window's
    /// web view. Must be called on the toolkit's main thread, **before** the
    /// shell connects any handler of its own to the web view (its own would
    /// otherwise be counted, and taken for Tauri's).
    pub fn disconnect(view: &WebView) {
        let object: *mut gobject_ffi::GObject = view.upcast_ref::<gtk::glib::Object>().to_glib_none().0;
        let gtype = view.type_().into_glib();
        for (signal, expected) in SIGNALS {
            let Ok(name) = CString::new(signal) else { continue };
            // Safety: `object` is the live web view, on the main thread; the
            // handler ids come from the object itself, and Tauri keeps none
            // of them, so disconnecting one leaves nothing dangling.
            unsafe {
                let signal_id = gobject_ffi::g_signal_lookup(name.as_ptr(), gtype);
                if signal_id == 0 {
                    log::warn!("web view band: no signal {signal} on the web view; Tauri's resize band is left in place");
                    continue;
                }
                let connected = handlers(object, signal_id);
                let removed = to_disconnect(expected, &connected);
                match removed {
                    Some(id) => {
                        gobject_ffi::g_signal_handler_disconnect(object, id as _);
                        log::debug!("{}", line(signal, expected, &connected, removed));
                    }
                    None => log::warn!("{}", line(signal, expected, &connected, removed)),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// P-35: only the last handler, and only when the count is the expected one.
    #[test]
    fn p35_the_last_handler_goes_only_when_the_count_is_the_expected_one() {
        let (h1, h2, w, t, x) = (41, 43, 40, 42, 44);
        assert_eq!(to_disconnect(1, &[h1]), Some(h1));
        assert_eq!(to_disconnect(1, &[]), None, "0 found, 1 expected");
        assert_eq!(to_disconnect(1, &[h1, h2]), None, "2 found, 1 expected");
        assert_eq!(to_disconnect(2, &[w, t]), Some(t), "Tauri's is connected after wry's, which stays");
        assert_eq!(to_disconnect(2, &[w]), None, "one press handler: it could be wry's");
        assert_eq!(to_disconnect(2, &[w, t, x]), None, "3 found, 2 expected");
        // Whatever the list, never any handler but the last.
        for expected in 0..4usize {
            for list in [&[][..], &[1], &[1, 2], &[1, 2, 3]] {
                match to_disconnect(expected, list) {
                    Some(id) => assert!(list.len() == expected && list.last() == Some(&id)),
                    None => assert!(list.len() != expected || list.is_empty()),
                }
            }
        }
    }

    #[test]
    fn the_three_signals_and_their_counts() {
        assert_eq!(SIGNALS, [("motion-notify-event", 1), ("button-press-event", 2), ("touch-event", 1)]);
    }

    #[test]
    fn the_lines_say_what_was_done() {
        let done = line("button-press-event", 2, &[40, 42], Some(42));
        assert!(done.contains("disconnected") && done.contains("button-press-event") && done.contains("2 connected"));
        let left = line("touch-event", 1, &[], None);
        assert!(left.contains("touch-event has 0 handlers, expected 1") && left.contains("left in place"));
    }
}
