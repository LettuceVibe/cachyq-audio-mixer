//! What the window does on each event (chapter 30 §7.4–§7.6, §7.8).

/// The command-line flag that starts the application hidden in the tray.
pub const MINIMIZED_FLAG: &str = "--minimized";

/// One step the shell takes on the window or the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowAction {
    /// Cancel the close request.
    PreventClose,
    Hide,
    Show,
    Unminimize,
    /// Minimise to the task bar (no tray: chapter 30 §7.4, §7.5).
    Minimize,
    Focus,
    /// Send "meters enabled" to the engine.
    MetersEnabled(bool),
}

/// Whether the arguments ask for a hidden start.
pub fn wants_minimized(args: &[String]) -> bool {
    // The first argument is the program itself.
    args.iter().skip(1).any(|a| a == MINIMIZED_FLAG)
}

fn bring_forward() -> Vec<WindowAction> {
    vec![WindowAction::Show, WindowAction::Unminimize, WindowAction::Focus, WindowAction::MetersEnabled(true)]
}

/// The user closed the window: hidden to the tray, or, with no tray icon,
/// minimised with meters left on (chapter 30 §7.5).
pub fn on_close_request(tray: bool) -> Vec<WindowAction> {
    if tray {
        vec![WindowAction::PreventClose, WindowAction::Hide, WindowAction::MetersEnabled(false)]
    } else {
        vec![WindowAction::PreventClose, WindowAction::Minimize]
    }
}

/// The tray was found missing while the window is hidden: show it minimised,
/// so the task bar or dock can bring it back (chapter 30 §7.4).
pub fn on_tray_missing_while_hidden() -> Vec<WindowAction> {
    vec![WindowAction::Show, WindowAction::Minimize, WindowAction::MetersEnabled(true)]
}

/// The tray's "Show mixer".
pub fn on_show_mixer() -> Vec<WindowAction> {
    bring_forward()
}

/// Start-up, with this process's arguments.
pub fn on_start(args: &[String]) -> Vec<WindowAction> {
    if wants_minimized(args) {
        vec![WindowAction::Hide, WindowAction::MetersEnabled(false)]
    } else {
        vec![WindowAction::Show, WindowAction::Focus]
    }
}

/// A second launch forwarded its arguments to this instance.
pub fn on_second_launch(args: &[String]) -> Vec<WindowAction> {
    if wants_minimized(args) {
        Vec::new()
    } else {
        bring_forward()
    }
}
