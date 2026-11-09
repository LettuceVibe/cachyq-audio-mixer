//! The desktop shell: hosts the interface in a Tauri window, owns the engine
//! handle, forwards commands and events, and handles the tray, autostart, the
//! single-instance rule, signals and exit (chapter 30 §7).
//!
//! B1 scaffold: the modules below carry the interfaces the shell's unit tests
//! (group S, and the shell's share of group F) drive; their bodies are `todo!`
//! until build step B3. `run` only opens the window.

pub mod autostart;
pub mod exit;
pub mod nvidia;
pub mod prefs;
pub mod pump;
pub mod state_cell;
pub mod supervisor;
pub mod window_policy;

/// The error text of a command when no engine can take it.
pub const ENGINE_UNAVAILABLE: &str = "engine unavailable";
/// The error text of "get state" when no snapshot arrived in time.
pub const ENGINE_NOT_READY: &str = "engine not ready";

/// Starts the application. B3 adds the engine, commands, tray and the rest.
pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running the application");
}
