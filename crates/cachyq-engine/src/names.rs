//! Node names of everything the engine creates (chapter 20 §2.2, §6).

use cachyq_protocol::product::NODE_PREFIX;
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

pub fn strip_nodes(id: u32, kind: StripKind) -> StripNodes {
    let base = format!("{NODE_PREFIX}strip.{id}");
    let control = match kind {
        StripKind::Virtual => base.clone(),
        StripKind::Hardware => format!("{base}.cap"),
    };
    StripNodes { output: format!("{base}.out"), control, base }
}

/// `a1`, `b3`: a bus id as it appears inside node names.
fn lower(id: BusId) -> String {
    id.to_string().to_ascii_lowercase()
}

pub fn bus_nodes(id: BusId) -> BusNodes {
    let base = format!("{NODE_PREFIX}bus.{}", lower(id));
    // The letter alone decides the meter point: an A bus's playback stream,
    // or a B bus's source.
    let meter_point = if id.is_a() { format!("{base}.out") } else { base.clone() };
    BusNodes { input: format!("{base}.in"), meter_point, base }
}

/// An A bus's capture sink (chapter 20 §2.4): the sink the engine feeds from
/// the bus's `.out`, whose monitor programs record as desktop audio, and its
/// other side, which is linked nowhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureNodes {
    /// `<prefix>bus.a1.mon`: the sink, and the key of its module.
    pub sink: String,
    /// `<prefix>bus.a1.mon.out`.
    pub output: String,
}

/// The capture sink of an A bus; none for a B bus, which is a source itself.
pub fn bus_capture_nodes(id: BusId) -> Option<CaptureNodes> {
    id.is_a().then(|| {
        let sink = format!("{}.mon", bus_nodes(id).base);
        CaptureNodes { output: format!("{sink}.out"), sink }
    })
}

/// The tap on strip `id`.
pub fn strip_tap(id: u32) -> String {
    format!("{NODE_PREFIX}meter.s{id}")
}

/// The tap on a bus.
pub fn bus_tap(id: BusId) -> String {
    format!("{NODE_PREFIX}meter.b{}", lower(id))
}

/// The tap on one program stream on a mini strip.
pub fn app_tap(stream_global_id: u32) -> String {
    format!("{NODE_PREFIX}meter.app{stream_global_id}")
}

/// The placeholder sink used during a whole-mixer change.
pub fn hold_sink() -> String {
    format!("{NODE_PREFIX}hold")
}

/// Whether a node name belongs to the engine.
pub fn is_ours(node_name: &str) -> bool {
    node_name.starts_with(NODE_PREFIX)
}
