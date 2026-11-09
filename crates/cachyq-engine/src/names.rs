//! Node names of everything the engine creates (chapter 20 §2.2, §6).

use cachyq_protocol::{BusId, StripKind};

/// The nodes of one strip's module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StripNodes {
    /// `<prefix>strip.N`: the sink of a virtual strip, the stem of the others.
    pub base: String,
    /// Where volume, mute and plugin controls are written.
    pub control: String,
    /// The strip's output stream, which is also its meter point.
    pub output: String,
}

/// The nodes of one bus's module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusNodes {
    /// `<prefix>bus.a1`: the stem (and, for a B bus, the source itself).
    pub base: String,
    /// The mix input: the control node.
    pub input: String,
    /// The node whose output carries the post-limiter signal.
    pub meter_point: String,
}

pub fn strip_nodes(_id: u32, _kind: StripKind) -> StripNodes {
    todo!("B2: chapter 20 §2.2")
}

pub fn bus_nodes(_id: BusId) -> BusNodes {
    todo!("B2: chapter 20 §2.2")
}

/// The tap on strip `id`.
pub fn strip_tap(_id: u32) -> String {
    todo!("B2: chapter 20 §6")
}

/// The tap on a bus.
pub fn bus_tap(_id: BusId) -> String {
    todo!("B2: chapter 20 §6")
}

/// The tap on one program stream on a mini strip.
pub fn app_tap(_stream_global_id: u32) -> String {
    todo!("B2: chapter 20 §6")
}

/// The placeholder sink used during a whole-mixer change.
pub fn hold_sink() -> String {
    todo!("B2: chapter 20 §11.2")
}
