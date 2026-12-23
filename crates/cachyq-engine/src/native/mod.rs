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
pub mod helper_policy;
pub mod policy;
mod priority;
pub mod cable;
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

/// The engine on Windows' real seams (chapter 70 §2): the driver's control
/// device, the device enumerator, the sessions, the cleared policy call, and
/// the audio thread on the performance counter with the LSP plug-ins as
/// CLAP from `<install dir>\clap\lsp-plugins.clap`.
#[cfg(windows)]
pub(crate) fn spawn_platform() -> crate::engine::EngineHandle {
    use std::sync::Arc;

    use win::clock::QpcClock;

    let config_dir = match crate::persist::env_config_dir() {
        Ok(d) => d,
        Err(e) => {
            log::error!("cannot find the configuration directory: {e}");
            return ended(crate::steps::StartFailure::DriverOther);
        }
    };
    let bundle = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("clap").join(clap::BUNDLE_FILE)));
    let graph = graph::Engine::new(Box::new(QpcClock::new()), Some(Arc::new(win::wasapi::WasapiOpener)));
    // The mixer's own driver where it is installed; virtual cables where it
    // is not, or where CACHYQ_CABLES=1 asks for them.
    let (cables, in_use) = cable::CableDriver::new(Box::new(win::cables::WinCables), &config_dir);
    let cables_only = std::env::var(cable::CABLES_VAR).as_deref() == Ok("1");
    let seams = seams::Seams {
        driver: Box::new(cable::EitherDriver::new(Box::new(win::driver::WinDriver::new()), cables, cables_only)),
        clock: Box::new(QpcClock::new()),
        hardware: Box::new(cable::CableListing::new(Box::new(win::devices::WinDevices::new()), in_use)),
        sessions: Box::new(win::sessions::WinSessions::new()),
        policy: Box::new(helper_policy::HelperPolicy::new(
            std::env::current_exe().map(|e| helper_policy::helper_beside(&e)).unwrap_or_default(),
            win::policy::windows_build(),
        )),
        audio: Box::new(clap::Processing::new(graph, bundle)),
        config_dir,
        no_policy: std::env::var("CACHYQ_NO_POLICY").as_deref() == Ok("1"),
        timing: Timing::default(),
    };
    spawn_with(seams)
}

/// On a platform with neither PipeWire nor the Windows seams, the engine
/// ends at once, as it does when the driver cannot be opened.
#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) fn spawn_platform() -> crate::engine::EngineHandle {
    log::error!("this platform has no engine backend");
    ended(crate::steps::StartFailure::DriverOther)
}

/// A handle whose event stream has already ended, with the start failure
/// recorded (chapter 70 §2.1).
#[cfg(not(target_os = "linux"))]
fn ended(failure: crate::steps::StartFailure) -> crate::engine::EngineHandle {
    use std::sync::atomic::AtomicBool;
    use std::sync::{mpsc, Arc};

    use crate::engine::{CommandSender, EngineHandle};
    use crate::steps::{PolicyReport, StepRecord};

    let steps = StepRecord::opening_driver();
    steps.fail(failure);
    let (tx, _rx) = mpsc::channel();
    let (_evt_tx, evt_rx) = mpsc::channel();
    EngineHandle {
        cmd_tx: CommandSender::native(tx, Arc::new(AtomicBool::new(false))),
        evt_rx,
        steps: Arc::new(steps),
        policy: Arc::new(PolicyReport::new()),
    }
}
