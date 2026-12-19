//! Whether a tray icon is shown now (chapter 30 §7.4; owner request,
//! 2026-12-19: "an alternative is already routed so they don't lose
//! functionality"). Without a tray (GNOME without its AppIndicator
//! extension, some minimal window managers) closing minimises instead of
//! hiding, a hidden window is shown minimised, and the gear menu offers Quit.
//!
//! Linux: no tray until the tray item says otherwise. Windows: the
//! notification area is always there (chapter 70 §3.1), so always a tray.

use std::sync::atomic::{AtomicU8, Ordering};

use tauri::{AppHandle, Emitter, Manager};

use crate::app::Shell;
use crate::window_policy::on_tray_missing_while_hidden;
use crate::MAIN_WINDOW;

/// The tray notice: `{ "present": p }`.
pub const EVENT_TRAY: &str = "tray";

const UNKNOWN: u8 = 0;
const PRESENT: u8 = 1;
const ABSENT: u8 = 2;

static STATE: AtomicU8 = AtomicU8::new(UNKNOWN);

/// Whether a tray icon is shown now.
pub fn present() -> bool {
    if cfg!(windows) {
        return true;
    }
    STATE.load(Ordering::SeqCst) == PRESENT
}

/// The tray item registered, unless it was already found missing (the
/// watcher's offline report comes before the start returns).
pub fn started(app: &AppHandle) {
    if STATE.compare_exchange(UNKNOWN, PRESENT, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
        announce(app, true);
    }
}

/// A tray host came or went.
pub fn set(app: &AppHandle, on: bool) {
    let next = if on { PRESENT } else { ABSENT };
    if STATE.swap(next, Ordering::SeqCst) == next {
        return;
    }
    announce(app, on);
}

fn announce(app: &AppHandle, on: bool) {
    log::info!("tray: {}", if on { "shown" } else { "none; closing minimises instead of hiding" });
    let _ = app.emit(EVENT_TRAY, serde_json::json!({ "present": on }));
    if on {
        return;
    }
    // A window hidden now (start with --minimized, or a host that went away)
    // would have no way back: show it minimised.
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(w) = handle.get_webview_window(MAIN_WINDOW) else { return };
        if w.is_visible().unwrap_or(true) {
            return;
        }
        if let Some(shell) = handle.try_state::<std::sync::Arc<Shell>>() {
            shell.apply(&handle, on_tray_missing_while_hidden());
        }
    });
}
