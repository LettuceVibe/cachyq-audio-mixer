//! What the window does on each event (chapter 30 §7.4–§7.6, §7.8).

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

/// The user closed the window.
pub fn on_close_request() -> Vec<WindowAction> {
    todo!("B3: chapter 30 §7.5")
}

/// The tray's "Show mixer".
pub fn on_show_mixer() -> Vec<WindowAction> {
    todo!("B3: chapter 30 §7.4")
}

/// Start-up, with this process's arguments.
pub fn on_start(_args: &[String]) -> Vec<WindowAction> {
    todo!("B3: chapter 30 §7.5, §7.6")
}

/// A second launch forwarded its arguments to this instance.
pub fn on_second_launch(_args: &[String]) -> Vec<WindowAction> {
    todo!("B3: chapter 30 §7.8")
}
