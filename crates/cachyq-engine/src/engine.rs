//! Starting the engine thread and talking to it.

use std::sync::mpsc::{Receiver, SendError, Sender};

use cachyq_protocol::{EngineCommand, EngineEvent};

/// Queues commands for the engine thread. Cloneable and usable from any
/// thread; sending fails once the engine has ended.
#[derive(Debug, Clone)]
pub struct CommandSender {
    inner: Sender<EngineCommand>,
}

impl CommandSender {
    pub fn send(&self, cmd: EngineCommand) -> Result<(), SendError<EngineCommand>> {
        self.inner.send(cmd)
    }
}

/// The two ends of the engine's channels.
#[derive(Debug)]
pub struct EngineHandle {
    pub cmd_tx: CommandSender,
    /// Snapshots and meter frames. Reports a disconnect once the engine thread
    /// has released everything and ended.
    pub evt_rx: Receiver<EngineEvent>,
}

/// Start the engine thread and return at once. The engine connects, follows
/// the registry, opens the last profile and builds; the first state snapshot
/// follows (chapter 30 §8, chapter 20 §1.1).
pub fn spawn() -> EngineHandle {
    todo!("B2: spawn the engine thread (chapter 20 §1)")
}
