//! The records that cross between the engine, the desktop shell and the
//! interface: the application state, its parts, the commands the engine
//! accepts and the events it sends.
//!
//! B1 scaffold: the types and their fields are in place so that everything
//! compiles. The wire format (field spelling, optional fields, the bus-id
//! string form, the target shape) and every default value are still to be
//! written (build step B2, test group W). Until then the serde derives below
//! are the plain ones and the functions marked `todo!` panic.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

pub mod product;

/// Longest EQ preset name kept, in characters (mirrored by the interface).
pub const EQ_PRESET_NAME_MAX: usize = 48;
/// Most EQ presets kept in the preference file (mirrored by the interface).
pub const EQ_PRESET_MAX: usize = 100;
/// Most bands an EQ preset holds (the panel's own bands).
pub const EQ_PRESET_MAX_BANDS: usize = 12;
/// Slots of the equaliser plugin.
pub const EQ_SLOTS: usize = 16;
/// Highest bus pair number.
pub const MAX_BUS_PAIRS: u8 = 8;

// ---------------------------------------------------------------------------
// Identifiers
// ---------------------------------------------------------------------------

/// Which half of a bus pair: A plays to a hardware sink, B is a virtual
/// microphone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BusLetter {
    A,
    B,
}

/// A bus id such as A1 or B3. Ordered with every A before every B, then by
/// number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BusId {
    pub letter: BusLetter,
    /// 1 to 8.
    pub n: u8,
}

impl BusId {
    pub const fn a(n: u8) -> Self {
        BusId { letter: BusLetter::A, n }
    }
    pub const fn b(n: u8) -> Self {
        BusId { letter: BusLetter::B, n }
    }
    pub fn is_a(self) -> bool {
        self.letter == BusLetter::A
    }
    /// The pair number shared by A_n and B_n.
    pub fn pair(self) -> u8 {
        self.n
    }
}

/// Why a text is not a bus id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusIdError(pub String);

impl fmt::Display for BusIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not a bus id: {:?}", self.0)
    }
}

impl std::error::Error for BusIdError {}

impl FromStr for BusId {
    type Err = BusIdError;
    fn from_str(_s: &str) -> Result<Self, Self::Err> {
        todo!("B2: parse A1..A8 / B1..B8 (chapter 30 §2.1)")
    }
}

impl fmt::Display for BusId {
    fn fmt(&self, _f: &mut fmt::Formatter<'_>) -> fmt::Result {
        todo!("B2: print as A1..B8")
    }
}

/// What a command acts on: a strip or a bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Target {
    Strip(u32),
    Bus(BusId),
}

// ---------------------------------------------------------------------------
// Enumerations
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StripKind {
    Virtual,
    Hardware,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BandKind {
    LowShelf,
    Peak,
    HighShelf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StreamKind {
    Playback,
    Record,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RackGroup {
    Hardware,
    Virtual,
    Buses,
}

// ---------------------------------------------------------------------------
// Processing parameters
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EqBand {
    pub kind: BandKind,
    pub freq_hz: f64,
    pub gain_db: f64,
    pub q: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GateParams {
    pub enabled: bool,
    pub threshold_db: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub hold_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CompParams {
    pub enabled: bool,
    pub threshold_db: f64,
    pub ratio: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub makeup_db: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LimiterParams {
    pub enabled: bool,
    pub threshold_db: f64,
    pub release_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EqParams {
    pub enabled: bool,
    pub bands: Vec<EqBand>,
}

impl Default for GateParams {
    fn default() -> Self {
        todo!("B2: gate defaults (chapter 30 §2.4)")
    }
}

impl Default for CompParams {
    fn default() -> Self {
        todo!("B2: compressor defaults (chapter 30 §2.4)")
    }
}

impl Default for LimiterParams {
    fn default() -> Self {
        todo!("B2: limiter defaults (chapter 30 §2.4)")
    }
}

impl Default for EqParams {
    fn default() -> Self {
        todo!("B2: the eight default bands, off (chapter 30 §2.4)")
    }
}

/// The eight bands a new strip starts with (slots 0–7).
pub fn default_eq_bands() -> Vec<EqBand> {
    todo!("B2: default bands (chapter 30 §2.4)")
}

// ---------------------------------------------------------------------------
// Strips, buses and the lists the engine computes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StripState {
    pub id: u32,
    pub kind: StripKind,
    pub label: String,
    pub hw_key: Option<String>,
    pub online: bool,
    pub gain_db: f64,
    pub mute: bool,
    pub solo: bool,
    pub routes: BTreeMap<BusId, bool>,
    pub gate: GateParams,
    pub comp: CompParams,
    pub eq: EqParams,
    pub mini: bool,
    pub app_gains: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BusState {
    pub id: BusId,
    pub label: String,
    pub target_hw_key: Option<String>,
    pub waits_for_default: bool,
    pub online: bool,
    pub gain_db: f64,
    pub mute: bool,
    pub limiter: LimiterParams,
}

/// A hardware sink or source present now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub node_name: String,
    pub description: String,
    pub media_class: String,
    pub serial: u64,
    pub channels: u32,
}

/// Another program's playback or record stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProgramStream {
    pub id: u32,
    pub kind: StreamKind,
    pub app: String,
    pub title: String,
    pub target: Option<String>,
}

/// A program that could play or record (built by the carried-over app
/// listing module, which constructs it with exactly these fields).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AvailableApp {
    pub id: String,
    pub label: String,
    pub playing: bool,
    pub recording: bool,
    pub playback_target: Option<String>,
    pub record_target: Option<String>,
}

/// How the rack is arranged: presentation only.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RackOrder {
    pub groups: Vec<RackGroup>,
    pub strips: Vec<u32>,
    pub buses: Vec<BusId>,
    pub folded_strips: Vec<u32>,
    pub folded_buses: Vec<BusId>,
}

/// Everything the engine holds, as sent in every state snapshot.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AppState {
    pub strips: Vec<StripState>,
    pub buses: Vec<BusState>,
    pub devices: Vec<Device>,
    pub streams: Vec<ProgramStream>,
    pub apps: Vec<AvailableApp>,
    pub profile_name: String,
    pub profiles: Vec<String>,
    pub take_default_output: bool,
    pub mini_mode: bool,
    pub order: RackOrder,
}

// ---------------------------------------------------------------------------
// Meter frames
// ---------------------------------------------------------------------------

/// Peak L, peak R, RMS L, RMS R in dBFS.
pub type Levels = [f32; 4];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppMeter {
    pub strip: u32,
    pub app: String,
    pub levels: Levels,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MeterFrame {
    pub seq: u32,
    pub strips: Vec<Levels>,
    pub buses: Vec<Levels>,
    pub apps: Vec<AppMeter>,
}

// ---------------------------------------------------------------------------
// Commands and events
// ---------------------------------------------------------------------------

/// Every command the engine accepts (chapter 30 §3.2). The eight variants the
/// carried-over tests build by literal keep exactly their fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum EngineCommand {
    SetGain { target: Target, db: f64 },
    SetMute { target: Target, on: bool },
    SetSolo { strip: u32, on: bool },
    SetRoute { strip: u32, bus: BusId, on: bool },
    SetGate { strip: u32, gate: GateParams },
    SetComp { strip: u32, comp: CompParams },
    SetEq { strip: u32, eq: EqParams },
    SetLimiter { bus: BusId, limiter: LimiterParams },
    SetStripDevice { strip: u32, device: Option<String> },
    SetBusTarget { bus: BusId, device: Option<String> },
    SetDefaultOutput { on: bool },
    SetMetersEnabled { on: bool },
    SetLabel { target: Target, label: String },
    AddStrip { kind: StripKind, mini: bool },
    RemoveStrip { strip: u32 },
    AddBusPair,
    AddBus { bus: BusId },
    RemoveBusPair { n: u8 },
    RemoveBus { bus: BusId },
    SetAppGain { strip: u32, app: String, db: f64 },
    ResetStrip { strip: u32 },
    SetOrder { order: RackOrder },
    MoveStream { stream: u32, target: String },
    ReleaseStream { stream: u32 },
    AssignApp { app: String, kind: StreamKind, target: Option<String> },
    LoadProfile { name: String },
    SaveProfileAs { name: String },
    NewProfile { name: String, mini: bool },
    DeleteProfile { name: String },
    RenameProfile { from: String, to: String },
    RestartEngine,
    ResetMixer,
    Shutdown,
}

/// What the engine sends: a full state snapshot or a meter frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum EngineEvent {
    State(AppState),
    Meters(MeterFrame),
}

// ---------------------------------------------------------------------------
// UI preferences (owned by the shell; the engine never sees them)
// ---------------------------------------------------------------------------

/// One column's own colours; every unset field inherits the app-wide value.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Look {
    pub knob_color: Option<String>,
    pub knob_pointer: Option<String>,
    pub button_a: Option<String>,
    pub button_b: Option<String>,
    pub button_mute: Option<String>,
    pub button_solo: Option<String>,
    pub led_colors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Theme {
    pub knob_color: Option<String>,
    pub knob_pointer: Option<String>,
    pub button_a: Option<String>,
    pub button_b: Option<String>,
    pub button_mute: Option<String>,
    pub button_solo: Option<String>,
    pub led_colors: Vec<String>,
    pub meter_bottom: Option<String>,
    pub meter_top: Option<String>,
    pub columns: BTreeMap<String, Look>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EqPreset {
    pub name: String,
    pub bands: Vec<EqBand>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct UiPrefs {
    pub theme: Theme,
    pub eq_presets: Vec<EqPreset>,
}
