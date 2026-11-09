//! The normal exit path (chapter 30 §7.9).

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

/// The longest the process waits for the engine's event stream to end after
/// the shutdown command. Normally the stream ends well before this; the cap
/// only matters for an engine that hangs.
pub const EXIT_WAIT_CAP: Duration = Duration::from_secs(2);

/// Sends the shutdown command, then waits until the engine's event stream has
/// ended or `EXIT_WAIT_CAP` has passed. `wait_for_stream_end` blocks for at
/// most the duration it is given and reports whether the stream ended.
/// Returns that report.
pub fn leave(send_shutdown: impl FnOnce(), wait_for_stream_end: impl FnOnce(Duration) -> bool) -> bool {
    send_shutdown();
    wait_for_stream_end(EXIT_WAIT_CAP)
}

/// Blocks until `done` fires or its sender goes away (the pump has finished
/// with the stream), or until `cap` passes. True when the stream ended.
pub fn wait_for_end(done: &Receiver<()>, cap: Duration) -> bool {
    !matches!(done.recv_timeout(cap), Err(RecvTimeoutError::Timeout))
}
