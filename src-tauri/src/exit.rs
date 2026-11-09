//! The normal exit path (chapter 30 §7.9).

use std::time::Duration;

/// Sends the shutdown command and gives the engine time before the process
/// ends. `send_shutdown` queues the command; `wait` blocks for a duration.
pub fn leave(_send_shutdown: impl FnOnce(), _wait: impl FnMut(Duration)) {
    todo!("B3: chapter 30 §7.9 (see its UNKNOWN on the wait)")
}
