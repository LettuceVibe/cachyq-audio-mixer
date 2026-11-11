//! Keeping an engine running: the start retries (chapter 30 §7.13), the
//! reconnect after a running engine is lost (§7.14), and the restart after a
//! stuck engine (§7.17).
//!
//! A plain state machine over a millisecond clock, so it can be tested with a
//! fake one. The shell feeds it events and the clock, and carries out the
//! actions it returns, in order.

use cachyq_protocol::EngineCommand;

use crate::ENGINE_UNAVAILABLE;

/// Total start retries before the application gives up.
pub const START_RETRIES: u8 = 4;
/// Time between start retries, counted from launch.
const RETRY_EVERY_MS: u64 = 15_000;
/// With no snapshot this long after launch the application leaves.
const GIVE_UP_MS: u64 = 75_000;
/// After an engine's queue closes its node names are free this much later.
const NAMES_FREE_MS: u64 = 800;
/// The first reconnect attempt after a loss.
const FIRST_ATTEMPT_MS: u64 = 1_000;
/// Pause after a failed attempt early in a reconnect, and the later one.
const SHORT_PAUSE_MS: u64 = 2_000;
const LONG_PAUSE_MS: u64 = 15_000;
/// Failures this long after the loss get the long pause.
const SHORT_PAUSES_FOR_MS: u64 = 30_000;
/// A reconnect attempt with no snapshot this long after its spawn has failed.
const ATTEMPT_TIMEOUT_MS: u64 = 15_000;
/// An engine told to shut down that has not ended this long after is stuck.
pub const STUCK_AFTER_MS: u64 = 5_000;
/// In the reconnect phase a stuck engine restarts the application only once
/// the process has run this long.
pub const RECONNECT_RESTART_AFTER_MS: u64 = 60_000;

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
    /// Log the current engine's start step (a start retry, or an attempt
    /// judged failed).
    LogStep,
    /// The engine told to shut down is stuck: log its step and re-execute
    /// the application in place with the restart marker.
    Restart,
    /// The engine is stuck in a process started with the marker, before its
    /// first snapshot: log its step and leave through the normal exit path.
    StuckExit,
}

/// Where the shell stands with its engines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// No snapshot yet since launch: the start-retry watch runs.
    Starting,
    /// A snapshot has arrived from the current engine.
    Running,
    /// A running engine was lost at `loss_ms`; attempts follow.
    Reconnecting { loss_ms: u64 },
    /// The exit path has begun; nothing more is started.
    Leaving,
}

/// The engine whose events are being followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Engine {
    /// Running and taking commands.
    Live { spawned_ms: u64 },
    /// Told to shut down at `since_ms`; its queue has not closed yet.
    /// `judged` once the 5 s stuck rule has been applied to it.
    Stopping { since_ms: u64, judged: bool },
    /// Its queue closed at this moment.
    Ended { at_ms: u64 },
}

#[derive(Debug, Clone)]
pub struct Supervisor {
    phase: Phase,
    launch_ms: u64,
    hidden: bool,
    retry: u8,
    engine: Engine,
    /// A replacement is due: spawned once the current engine has ended and
    /// both this moment and the end plus 800 ms have passed.
    spawn_not_before: Option<u64>,
    /// Started with the restart marker (chapter 30 §7.17).
    marked: bool,
    /// A snapshot has arrived at some time in this process.
    had_snapshot: bool,
}

impl Supervisor {
    /// The first engine was spawned at `launch_ms`.
    pub fn new(launch_ms: u64, window_hidden: bool) -> Self {
        Supervisor {
            phase: Phase::Starting,
            launch_ms,
            hidden: window_hidden,
            retry: 0,
            engine: Engine::Live { spawned_ms: launch_ms },
            spawn_not_before: None,
            marked: false,
            had_snapshot: false,
        }
    }

    /// Whether this process was started with the restart marker.
    pub fn with_marker(mut self, marked: bool) -> Self {
        self.marked = marked;
        self
    }

    /// The current engine sent a state snapshot.
    pub fn on_snapshot(&mut self, _now_ms: u64) -> Vec<Action> {
        // A snapshot from an engine already told to stop changes nothing: its
        // replacement goes ahead.
        if !matches!(self.engine, Engine::Live { .. }) {
            return Vec::new();
        }
        self.had_snapshot = true;
        match self.phase {
            Phase::Starting | Phase::Reconnecting { .. } => self.phase = Phase::Running,
            Phase::Running | Phase::Leaving => {}
        }
        Vec::new()
    }

    /// The current engine's event stream ended.
    pub fn on_stream_end(&mut self, now_ms: u64) -> Vec<Action> {
        let was = self.engine;
        self.engine = Engine::Ended { at_ms: now_ms };
        let Engine::Live { .. } = was else {
            // An engine we stopped: a pending spawn takes it from here.
            return Vec::new();
        };
        match self.phase {
            // Dead before its first snapshot: the next start retry replaces it.
            Phase::Starting | Phase::Leaving => Vec::new(),
            Phase::Running => {
                self.phase = Phase::Reconnecting { loss_ms: now_ms };
                self.spawn_not_before = Some(now_ms + FIRST_ATTEMPT_MS);
                vec![Action::ForgetState, Action::ReconnectNotice]
            }
            Phase::Reconnecting { loss_ms } => {
                // The attempt failed: its stream ended without a snapshot.
                self.spawn_not_before = Some(now_ms + pause_after(loss_ms, now_ms));
                vec![Action::LogStep]
            }
        }
    }

    /// Time passed; called at least every 100 ms.
    pub fn tick(&mut self, now_ms: u64) -> Vec<Action> {
        let mut out = Vec::new();
        match self.phase {
            Phase::Leaving | Phase::Running => return out,
            Phase::Starting => {
                if let Some(stuck) = self.judge_stuck(now_ms) {
                    out.push(stuck);
                    return out;
                }
                if now_ms >= self.launch_ms + GIVE_UP_MS {
                    self.phase = Phase::Leaving;
                    self.spawn_not_before = None;
                    out.push(Action::Exit);
                    return out;
                }
                let next_retry_ms = self.launch_ms + RETRY_EVERY_MS * (u64::from(self.retry) + 1);
                if self.retry < START_RETRIES && now_ms >= next_retry_ms {
                    self.retry += 1;
                    out.push(Action::StartRetryNotice { retry: self.retry, of: START_RETRIES });
                    out.push(Action::LogStep);
                    self.stop_current(&mut out, now_ms);
                    // Wait for the queue to close, then the names to free up.
                    self.spawn_not_before = Some(now_ms + NAMES_FREE_MS);
                }
            }
            Phase::Reconnecting { loss_ms } => {
                if let Some(stuck) = self.judge_stuck(now_ms) {
                    out.push(stuck);
                    return out;
                }
                if let Engine::Live { spawned_ms } = self.engine {
                    if now_ms >= spawned_ms + ATTEMPT_TIMEOUT_MS {
                        out.push(Action::LogStep);
                        self.stop_current(&mut out, now_ms);
                        self.spawn_not_before = Some(now_ms + pause_after(loss_ms, now_ms));
                    }
                }
            }
        }
        self.spawn_if_due(now_ms, &mut out);
        out
    }

    fn stop_current(&mut self, out: &mut Vec<Action>, now_ms: u64) {
        if let Engine::Live { .. } = self.engine {
            out.push(Action::ShutdownEngine);
            self.engine = Engine::Stopping { since_ms: now_ms, judged: false };
        }
    }

    /// The 5 s rule of chapter 30 §7.17, applied once per engine told to shut
    /// down: `Restart` or `StuckExit` (and the phase becomes `Leaving`), or
    /// nothing when the engine is not stuck or the restart is not allowed.
    fn judge_stuck(&mut self, now_ms: u64) -> Option<Action> {
        let Engine::Stopping { since_ms, judged: false } = self.engine else { return None };
        if now_ms < since_ms + STUCK_AFTER_MS {
            return None;
        }
        self.engine = Engine::Stopping { since_ms, judged: true };
        let action = match self.phase {
            Phase::Starting if self.marked && !self.had_snapshot => Action::StuckExit,
            Phase::Starting => Action::Restart,
            Phase::Reconnecting { .. } if now_ms.saturating_sub(self.launch_ms) >= RECONNECT_RESTART_AFTER_MS => {
                Action::Restart
            }
            // Too soon after launch: the reconnect goes on waiting for it.
            _ => return None,
        };
        self.phase = Phase::Leaving;
        self.spawn_not_before = None;
        Some(action)
    }

    fn spawn_if_due(&mut self, now_ms: u64, out: &mut Vec<Action>) {
        let (Some(not_before), Engine::Ended { at_ms }) = (self.spawn_not_before, self.engine) else {
            return;
        };
        if now_ms < not_before.max(at_ms + NAMES_FREE_MS) {
            return;
        }
        self.spawn_not_before = None;
        self.engine = Engine::Live { spawned_ms: now_ms };
        out.push(Action::SpawnEngine);
        if self.hidden {
            out.push(Action::MetersEnabled(false));
        }
    }

    /// The window was hidden or shown.
    pub fn set_window_hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
    }

    /// Whether the window is hidden, as last reported.
    pub fn window_hidden(&self) -> bool {
        self.hidden
    }

    /// The application is leaving; no reconnect may start.
    pub fn on_exit(&mut self) {
        self.phase = Phase::Leaving;
        self.spawn_not_before = None;
    }

    /// "Get start retry": 0 before the first retry, then 1 to 4.
    pub fn start_retry(&self) -> u8 {
        self.retry
    }

    /// "Get reconnecting".
    pub fn reconnecting(&self) -> bool {
        matches!(self.phase, Phase::Reconnecting { .. })
    }

    /// Whether commands can reach an engine now.
    pub fn engine_available(&self) -> bool {
        matches!(self.engine, Engine::Live { .. }) && self.phase != Phase::Leaving
    }
}

/// The pause after an attempt judged failed at `failed_ms`.
fn pause_after(loss_ms: u64, failed_ms: u64) -> u64 {
    if failed_ms.saturating_sub(loss_ms) < SHORT_PAUSES_FOR_MS {
        SHORT_PAUSE_MS
    } else {
        LONG_PAUSE_MS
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
pub fn forward(engine: Option<&dyn CommandSink>, cmd: EngineCommand) -> Result<(), String> {
    match engine {
        Some(sink) => sink.send(cmd).map_err(|()| ENGINE_UNAVAILABLE.to_string()),
        None => Err(ENGINE_UNAVAILABLE.to_string()),
    }
}
