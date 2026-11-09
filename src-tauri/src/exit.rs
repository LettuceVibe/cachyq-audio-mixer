//! The normal exit path (chapter 30 §7.9).

use std::time::Duration;

/// How long the process stays after sending the shutdown command. Chapter 30
/// §7.9 states 200 ms and keeps open (UNKNOWN) whether to wait for the
/// engine's event stream instead; this follows the stated value.
pub const EXIT_GRACE: Duration = Duration::from_millis(200);

/// Sends the shutdown command and gives the engine time before the process
/// ends. `send_shutdown` queues the command; `wait` blocks for a duration.
pub fn leave(send_shutdown: impl FnOnce(), mut wait: impl FnMut(Duration)) {
    send_shutdown();
    wait(EXIT_GRACE);
}
