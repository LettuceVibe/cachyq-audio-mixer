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

/// The user closed the window.
pub fn on_close_request() -> Vec<WindowAction> {
    vec![WindowAction::PreventClose, WindowAction::Hide, WindowAction::MetersEnabled(false)]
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
