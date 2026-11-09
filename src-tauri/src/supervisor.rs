//! Keeping an engine running: the start retries (chapter 30 §7.13) and the
//! reconnect after a running engine is lost (§7.14).
//!
//! A plain state machine over a millisecond clock, so it can be tested with a
//! fake one. The shell feeds it events and the clock, and carries out the
//! actions it returns, in order.

use cachyq_protocol::EngineCommand;

/// Total start retries before the application gives up.
pub const START_RETRIES: u8 = 4;

/// Something the shell must do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Emit the start-retry notice `{retry, of}`.
    StartRetryNotice { retry: u8, of: u8 },
    /// Emit the reconnect notice `{}`.
    ReconnectNotice,
    /// Forget the stored snapshot ("get state" waits again).
    ForgetState,
    /// Send the shutdown command to the current engine (errors ignored).
    ShutdownEngine,
    /// Spawn a new engine and start a pump on it.
    SpawnEngine,
    /// Send "meters enabled" to the engine just spawned.
    MetersEnabled(bool),
    /// Leave through the normal exit path.
    Exit,
}

/// The shell's view of its engine over time.
#[derive(Debug, Clone)]
pub struct Supervisor {
    _private: (),
}

impl Supervisor {
    /// The first engine was spawned at `launch_ms`.
    pub fn new(_launch_ms: u64, _window_hidden: bool) -> Self {
        todo!("B3: chapter 30 §7.13")
    }

    /// The current engine sent a state snapshot.
    pub fn on_snapshot(&mut self, _now_ms: u64) -> Vec<Action> {
        todo!("B3: chapter 30 §7.13, §7.14")
    }

    /// The current engine's event stream ended.
    pub fn on_stream_end(&mut self, _now_ms: u64) -> Vec<Action> {
        todo!("B3: chapter 30 §7.13, §7.14")
    }

    /// Time passed; called at least every 100 ms.
    pub fn tick(&mut self, _now_ms: u64) -> Vec<Action> {
        todo!("B3: chapter 30 §7.13, §7.14")
    }

    /// The window was hidden or shown.
    pub fn set_window_hidden(&mut self, _hidden: bool) {
        todo!("B3: chapter 30 §7.6")
    }

    /// The application is leaving; no reconnect may start.
    pub fn on_exit(&mut self) {
        todo!("B3: chapter 30 §7.9")
    }

    /// "Get start retry": 0 before the first retry, then 1 to 4.
    pub fn start_retry(&self) -> u8 {
        todo!("B3: chapter 30 §7.13")
    }

    /// "Get reconnecting".
    pub fn reconnecting(&self) -> bool {
        todo!("B3: chapter 30 §7.14")
    }

    /// Whether commands can reach an engine now.
    pub fn engine_available(&self) -> bool {
        todo!("B3: chapter 30 §7.12")
    }
}

/// Where forwarded commands go.
pub trait CommandSink {
    /// `Err` once the engine is gone.
    fn send(&self, cmd: EngineCommand) -> Result<(), ()>;
}

impl CommandSink for cachyq_engine::engine::CommandSender {
    fn send(&self, cmd: EngineCommand) -> Result<(), ()> {
        cachyq_engine::engine::CommandSender::send(self, cmd).map_err(|_| ())
    }
}

/// Forwards one interface command: `ENGINE_UNAVAILABLE` when there is no
/// engine (`None`, or one being replaced) or it has ended.
pub fn forward(_engine: Option<&dyn CommandSink>, _cmd: EngineCommand) -> Result<(), String> {
    todo!("B3: chapter 30 §7.2, §7.12")
}
