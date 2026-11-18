//! Starting the engine and talking to it (chapter 20 §1, chapter 30 §8).
//!
//! This is the part every backend shares: the handle the shell and the kept
//! tests hold, the command sender, and `spawn()`, which picks the backend for
//! the target. On Linux that is the PipeWire engine thread (`pipewire`); on
//! Windows it is the native backend (`crate::native`), whose control thread
//! talks to the driver and the Windows audio interfaces through seams. The
//! native backend also builds on Linux with the cargo feature `native`, so its
//! tests run against in-process fakes there.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SendError};
use std::sync::Arc;

use cachyq_protocol::{EngineCommand, EngineEvent};

use crate::steps::{PolicyReport, StepRecord};

#[cfg(target_os = "linux")]
mod pipewire;

#[cfg(not(any(target_os = "linux", native_backend)))]
compile_error!("this target has no engine backend: build on Linux, or on Windows (which enables the native backend)");

/// Where a sender's commands go: the channel attached to the PipeWire loop,
/// or the native control thread's inbox.
#[derive(Clone)]
enum Route {
    #[cfg(target_os = "linux")]
    PipeWire(::pipewire::channel::Sender<EngineCommand>),
    // Constructed once the native control thread exists (W1 step 5).
    #[cfg(native_backend)]
    #[cfg_attr(not(windows), allow(dead_code))]
    Native(std::sync::mpsc::Sender<crate::native::Inbox>),
}

/// Queues commands for the engine thread. Cloneable and usable from any
/// thread; sending fails once the engine has ended.
#[derive(Clone)]
pub struct CommandSender {
    route: Route,
    alive: Arc<AtomicBool>,
}

impl fmt::Debug for CommandSender {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandSender").field("alive", &self.alive.load(Ordering::Relaxed)).finish()
    }
}

impl CommandSender {
    #[cfg(target_os = "linux")]
    fn pipewire(tx: ::pipewire::channel::Sender<EngineCommand>, alive: Arc<AtomicBool>) -> Self {
        CommandSender { route: Route::PipeWire(tx), alive }
    }

    #[cfg(native_backend)]
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn native(tx: std::sync::mpsc::Sender<crate::native::Inbox>, alive: Arc<AtomicBool>) -> Self {
        CommandSender { route: Route::Native(tx), alive }
    }

    pub fn send(&self, cmd: EngineCommand) -> Result<(), SendError<EngineCommand>> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(SendError(cmd));
        }
        match &self.route {
            #[cfg(target_os = "linux")]
            Route::PipeWire(tx) => tx.send(cmd).map_err(SendError),
            #[cfg(native_backend)]
            Route::Native(tx) => tx.send(crate::native::Inbox::Command(cmd)).map_err(|SendError(m)| match m {
                crate::native::Inbox::Command(c) => SendError(c),
                // Only commands are sent through this route.
                #[allow(unreachable_patterns)]
                _ => unreachable!("a command sender only sends commands"),
            }),
        }
    }
}

/// The two ends of the engine's channels.
#[derive(Debug)]
pub struct EngineHandle {
    pub cmd_tx: CommandSender,
    /// Snapshots and meter frames. Reports a disconnect once the engine thread
    /// has released everything and ended.
    pub evt_rx: Receiver<EngineEvent>,
    /// The start step the engine is in (chapter 20 §1, diagnostic only);
    /// on Windows also why a start failed (chapter 70 §2.1).
    pub steps: Arc<StepRecord>,
    /// Whether per-app routing and the default-output takeover work on this
    /// run (chapter 70 §2.8). Always both available on Linux.
    pub policy: Arc<PolicyReport>,
}

/// Start the engine and return at once. The engine connects, follows the
/// registry (or the driver and the Windows device list), opens the last
/// profile and builds; the first state snapshot follows (chapter 30 §8,
/// chapter 20 §1.1, chapter 70 §2.1).
pub fn spawn() -> EngineHandle {
    #[cfg(target_os = "linux")]
    {
        pipewire::spawn()
    }
    #[cfg(not(target_os = "linux"))]
    {
        crate::native::spawn_platform()
    }
}
