//! The native backend (chapter 70 §2): the engine without PipeWire.
//!
//! A control thread owns the mixer state, the driver's control handle, the
//! device list and the program list. It reaches the operating system only
//! through seams, so everything above them runs against in-process fakes in
//! the ordinary test run on any platform (chapter 70 §2.9).

use cachyq_protocol::EngineCommand;

pub mod audio;
pub mod clap;
pub mod clap_fake;
pub mod control;
pub mod device;
pub mod fake;
pub mod graph;
pub mod policy;
mod priority;
pub mod resample;
pub mod rt;
pub mod seams;
#[cfg(windows)]
pub mod win;

pub use control::{session_stream_key, spawn_with, Timing};

/// What the control thread's inbox carries: commands from the shell, and
/// notifications forwarded from the threads Windows calls back on.
#[derive(Debug)]
pub(crate) enum Inbox {
    Command(EngineCommand),
    Device(seams::DeviceEvent),
}

/// The engine on this platform's real seams.
#[cfg(not(target_os = "linux"))]
pub(crate) fn spawn_platform() -> crate::engine::EngineHandle {
    use std::sync::atomic::AtomicBool;
    use std::sync::{mpsc, Arc};

    use crate::engine::{CommandSender, EngineHandle};
    use crate::steps::{PolicyReport, StartFailure, StepRecord};

    // The Windows seams come in a later step. Until then the engine ends at
    // once, as it does when the driver cannot be opened (chapter 70 §2.1).
    log::error!("the Windows engine backend is not built yet");
    let steps = StepRecord::opening_driver();
    steps.fail(StartFailure::DriverOther);
    let (tx, _rx) = mpsc::channel();
    let (_evt_tx, evt_rx) = mpsc::channel();
    EngineHandle {
        cmd_tx: CommandSender::native(tx, Arc::new(AtomicBool::new(false))),
        evt_rx,
        steps: Arc::new(steps),
        policy: Arc::new(PolicyReport::new()),
    }
}
