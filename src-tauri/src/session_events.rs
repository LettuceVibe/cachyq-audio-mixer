//! What the shell does with the two kinds of "the session is ending"
//! signals Windows sends (chapter 70 §3.4): the window's end-of-session
//! query and message, and a console control event.
//!
//! The decisions are plain functions of the message numbers, so they are
//! tested on any platform; the Windows glue (`win::exit_paths`) only reads
//! the numbers off the system and acts on the answer.

/// `WM_QUERYENDSESSION`: Windows asks whether the program is ready to end.
pub const WM_QUERYENDSESSION: u32 = 0x0011;
/// `WM_ENDSESSION`: Windows tells the program whether the session ends.
pub const WM_ENDSESSION: u32 = 0x0016;
/// `WM_CLOSE`: what `taskkill` without `/F` and Alt+F4 send.
pub const WM_CLOSE: u32 = 0x0010;

/// Console control events, as `SetConsoleCtrlHandler` reports them.
pub const CTRL_C_EVENT: u32 = 0;
pub const CTRL_BREAK_EVENT: u32 = 1;
pub const CTRL_CLOSE_EVENT: u32 = 2;

/// What the window procedure does with a message it was handed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    /// Not ours: the window's own handling goes on.
    PassOn,
    /// Answer the message with this value and do nothing else.
    Answer(isize),
    /// Run the normal exit path, then answer with this value.
    LeaveThenAnswer(isize),
}

/// The decision for one window message.
///
/// - The query is answered "ready" (1): the program can end at any moment,
///   since the exit path is the same as a quit.
/// - The end message with a non-zero `wparam` says the session really ends:
///   the exit path runs. With zero another program refused, and the session
///   goes on: nothing is done.
/// - `WM_CLOSE` is **not** decided here. It reaches Tauri's close request,
///   which hides the window to the tray (chapter 30 §7.5); the program keeps
///   running, which is the accepted difference from SIGTERM on Linux.
pub fn on_window_message(msg: u32, wparam: usize) -> Reply {
    match msg {
        WM_QUERYENDSESSION => Reply::Answer(1),
        WM_ENDSESSION if wparam != 0 => Reply::LeaveThenAnswer(0),
        WM_ENDSESSION => Reply::Answer(0),
        _ => Reply::PassOn,
    }
}

/// Whether a console control event leaves through the exit path: Ctrl-C,
/// Ctrl-Break and closing the console do. The logoff and shutdown events
/// reach only services and are left to the end-of-session message.
pub fn console_event_leaves(event: u32) -> bool {
    matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_of_session_query_is_answered_ready() {
        assert_eq!(on_window_message(WM_QUERYENDSESSION, 0), Reply::Answer(1));
        // Whatever flags (logoff, critical) come with it.
        assert_eq!(on_window_message(WM_QUERYENDSESSION, 0x8000_0000), Reply::Answer(1));
    }

    #[test]
    fn the_end_message_runs_the_exit_path_only_when_the_session_really_ends() {
        assert_eq!(on_window_message(WM_ENDSESSION, 1), Reply::LeaveThenAnswer(0));
        assert_eq!(on_window_message(WM_ENDSESSION, 0), Reply::Answer(0));
    }

    #[test]
    fn a_close_message_and_everything_else_is_left_to_the_window() {
        assert_eq!(on_window_message(WM_CLOSE, 0), Reply::PassOn);
        assert_eq!(on_window_message(0x0001, 0), Reply::PassOn);
        assert_eq!(on_window_message(0x0200, 1), Reply::PassOn);
    }

    #[test]
    fn console_events_leave_for_ctrl_c_ctrl_break_and_closing_the_console() {
        assert!(console_event_leaves(CTRL_C_EVENT));
        assert!(console_event_leaves(CTRL_BREAK_EVENT));
        assert!(console_event_leaves(CTRL_CLOSE_EVENT));
        // Logoff (5) and shutdown (6) are for services.
        assert!(!console_event_leaves(5));
        assert!(!console_event_leaves(6));
    }
}
