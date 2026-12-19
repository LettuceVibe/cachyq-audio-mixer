//! The records that cross between the engine, the desktop shell and the
//! interface: the application state, its parts, the commands the engine
//! accepts and the events it sends.
//!
//! One naming scheme serves the JSON the interface reads and the profile
//! files: fields in lower camel case, enumerations as lower snake-case
//! strings, a bus id as the bare string `"A1"`. Fields that older engines did
//! not send decode as empty when absent.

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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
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
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || BusIdError(s.to_owned());
        let mut chars = s.chars();
        let letter = match chars.next() {
            Some('A') => BusLetter::A,
            Some('B') => BusLetter::B,
            _ => return Err(err()),
        };
        let digits = chars.as_str();
        // Exactly one digit 1..8: rejects "A", "A0", "A9", "A99", "B 1", "A+1".
        let n = match digits.as_bytes() {
            [d @ b'1'..=b'8'] => d - b'0',
            _ => return Err(err()),
        };
        Ok(BusId { letter, n })
    }
}

impl fmt::Display for BusId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let l = match self.letter {
            BusLetter::A => 'A',
            BusLetter::B => 'B',
        };
        write!(f, "{l}{}", self.n)
    }
}

impl Serialize for BusId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for BusId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl serde::de::Visitor<'_> for V {
            type Value = BusId;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a bus id such as \"A1\"")
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<BusId, E> {
                v.parse().map_err(E::custom)
            }
        }
        d.deserialize_str(V)
    }
}

/// What a command acts on: a strip or a bus. On the wire `{"strip": 3}` or
/// `{"bus": "A1"}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Strip(u32),
    Bus(BusId),
}

// ---------------------------------------------------------------------------
// Enumerations
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StripKind {
    Virtual,
    Hardware,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BandKind {
    LowShelf,
    Peak,
    HighShelf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamKind {
    Playback,
    Record,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RackGroup {
    Hardware,
    Virtual,
    Buses,
}

// ---------------------------------------------------------------------------
// Processing parameters
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqBand {
    pub kind: BandKind,
    pub freq_hz: f64,
    pub gain_db: f64,
    pub q: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GateParams {
    pub enabled: bool,
    pub threshold_db: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub hold_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompParams {
    pub enabled: bool,
    pub threshold_db: f64,
    pub ratio: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub makeup_db: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimiterParams {
    pub enabled: bool,
    pub threshold_db: f64,
    pub release_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqParams {
    pub enabled: bool,
    pub bands: Vec<EqBand>,
}

impl Default for GateParams {
    fn default() -> Self {
        GateParams { enabled: false, threshold_db: -40.0, attack_ms: 20.0, release_ms: 100.0, hold_ms: 50.0 }
    }
}

impl Default for CompParams {
    fn default() -> Self {
        CompParams { enabled: false, threshold_db: -18.0, ratio: 4.0, attack_ms: 20.0, release_ms: 100.0, makeup_db: 0.0 }
    }
}

impl Default for LimiterParams {
    /// On by default; 20 ms is the longest release the plugin accepts.
    fn default() -> Self {
        LimiterParams { enabled: true, threshold_db: -1.0, release_ms: 20.0 }
    }
}

impl Default for EqParams {
    fn default() -> Self {
        EqParams { enabled: false, bands: default_eq_bands() }
    }
}

const fn flat(kind: BandKind, freq_hz: f64, q: f64) -> EqBand {
    EqBand { kind, freq_hz, gain_db: 0.0, q }
}

/// The EQ panel's four fixed bands (slots 0–3).
pub const PANEL_DEFAULT_BANDS: [EqBand; 4] = [
    flat(BandKind::LowShelf, 100.0, 0.7),
    flat(BandKind::Peak, 400.0, 1.0),
    flat(BandKind::Peak, 2500.0, 1.0),
    flat(BandKind::HighShelf, 8000.0, 0.7),
];

/// The voice-colour pad's bands (slots 4–7), also used to extend older
/// profiles' shorter band lists.
pub const COLOUR_DEFAULT_BANDS: [EqBand; 4] = [
    flat(BandKind::LowShelf, 300.0, 0.7),
    flat(BandKind::Peak, 400.0, 0.8),
    flat(BandKind::Peak, 3000.0, 0.8),
    flat(BandKind::HighShelf, 3500.0, 0.7),
];

/// The eight bands a new strip starts with (slots 0–7).
pub fn default_eq_bands() -> Vec<EqBand> {
    PANEL_DEFAULT_BANDS.iter().chain(COLOUR_DEFAULT_BANDS.iter()).copied().collect()
}

// ---------------------------------------------------------------------------
// Strips, buses and the lists the engine computes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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
    #[serde(default)]
    pub mini: bool,
    #[serde(default)]
    pub app_gains: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BusState {
    pub id: BusId,
    pub label: String,
    pub target_hw_key: Option<String>,
    #[serde(default)]
    pub waits_for_default: bool,
    pub online: bool,
    pub gain_db: f64,
    pub mute: bool,
    pub limiter: LimiterParams,
}

/// A hardware sink or source present now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub node_name: String,
    pub description: String,
    pub media_class: String,
    pub serial: u64,
    pub channels: u32,
}

/// Another program's playback or record stream.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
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
#[serde(rename_all = "camelCase")]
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
#[serde(rename_all = "camelCase", default)]
pub struct RackOrder {
    pub groups: Vec<RackGroup>,
    pub strips: Vec<u32>,
    pub buses: Vec<BusId>,
    pub folded_strips: Vec<u32>,
    pub folded_buses: Vec<BusId>,
}

/// Everything the engine holds, as sent in every state snapshot.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppState {
    pub strips: Vec<StripState>,
    pub buses: Vec<BusState>,
    pub devices: Vec<Device>,
    pub streams: Vec<ProgramStream>,
    pub apps: Vec<AvailableApp>,
    /// The apps of `apps` not heard for 60 s, sorted (chapter 20 §12.9).
    pub quiet_apps: Vec<String>,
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
#[serde(rename_all = "camelCase")]
pub struct AppMeter {
    pub strip: u32,
    pub app: String,
    pub levels: Levels,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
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
#[serde(rename_all_fields = "camelCase")]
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
    /// Shows the open profile as rows (Mini) or columns (full) and keeps that
    /// with the profile; its strips and buses stay as they are (owner request,
    /// 2026-11-12).
    SetMiniMode { on: bool },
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
#[serde(rename_all = "camelCase", default)]
pub struct Look {
    pub knob_color: Option<String>,
    pub knob_pointer: Option<String>,
    pub button_a: Option<String>,
    pub button_b: Option<String>,
    pub button_mute: Option<String>,
    pub button_solo: Option<String>,
    /// Lit DYN, EQ and COLOR buttons (since 2026-11-10; chapter 30 §5.6).
    pub button_dyn: Option<String>,
    pub button_eq: Option<String>,
    pub button_color: Option<String>,
    pub led_colors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Theme {
    pub knob_color: Option<String>,
    pub knob_pointer: Option<String>,
    pub button_a: Option<String>,
    pub button_b: Option<String>,
    pub button_mute: Option<String>,
    pub button_solo: Option<String>,
    /// Lit DYN, EQ and COLOR buttons (since 2026-11-10; chapter 30 §5.6).
    pub button_dyn: Option<String>,
    pub button_eq: Option<String>,
    pub button_color: Option<String>,
    pub led_colors: Vec<String>,
    pub meter_bottom: Option<String>,
    pub meter_top: Option<String>,
    /// The MAIN APP colour (since 2026-11-11; chapter 30 §5.6): app-wide only.
    pub main_color: Option<String>,
    /// How far every coloured piece is dimmed, 0 to 1 (since 2026-11-11); unset = the stock dim (7 %).
    pub main_dim: Option<f64>,
    pub columns: BTreeMap<String, Look>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqPreset {
    pub name: String,
    pub bands: Vec<EqBand>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct UiPrefs {
    pub theme: Theme,
    pub eq_presets: Vec<EqPreset>,
    /// The Easy route view (owner request, 2026-11-12).
    pub easy_route: EasyRoute,
}

/// The Easy route view: whether it replaces the rack, and each input
/// column's MUTE and SOLO key settings, keyed like the column colours
/// (`in:<label>`), so they follow the label across profiles.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EasyRoute {
    pub on: bool,
    pub strips: BTreeMap<String, StripKeys>,
}

/// One input's MUTE and SOLO keys: the bound key (a page key name such as
/// `Ctrl+KeyM`) and whether it acts while held (`true`) or flips (`false`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StripKeys {
    pub mute_hold: bool,
    pub solo_hold: bool,
    pub mute_key: Option<String>,
    pub solo_key: Option<String>,
}
