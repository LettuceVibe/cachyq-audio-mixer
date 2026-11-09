//! Forwarding engine events to the interface (chapter 30 §7.3).

use std::sync::mpsc::Receiver;

use cachyq_protocol::{AppState, EngineEvent, MeterFrame};

use crate::state_cell::LatestState;

/// Where forwarded events go (the window, or a test).
pub trait Emitter {
    fn state(&self, state: &AppState);
    fn meters(&self, frame: &MeterFrame);
}

/// Forwards every event until the engine's stream ends, storing each snapshot
/// in `latest` before emitting it. Returns whether any snapshot was seen.
pub fn run_pump(_events: Receiver<EngineEvent>, _latest: &LatestState, _emit: &dyn Emitter) -> bool {
    todo!("B3: chapter 30 §7.3")
}
