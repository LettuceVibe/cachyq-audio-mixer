//! Hosting LSP's four plug-ins in their CLAP form (chapter 70 §2.5).
//!
//! [`Bundle`] is the one plug-in file, opened by its full path and never
//! found by scanning. From it come [`ClapStage`]s, which run in the mixing
//! graph's stage slots on the audio thread, each with a [`StageHandle`] the
//! control thread keeps to write the stage's parameters and answer the
//! plug-in's requests. [`Processing`] puts the two together: it wraps the
//! graph's `AudioLink`, gives every strip a gate, compressor and equaliser
//! and every bus a limiter, and writes their parameters whenever a mixer
//! change alters them.
//!
//! Every lifecycle call (create, init, activate, deactivate, destroy) is
//! made on the control thread; `start_processing`, `process` and
//! `stop_processing` on the instance's audio thread. CLAP's audio thread
//! is a role, not one thread of the system: the host may move it, as long
//! as no two threads hold it for an instance at once. Here the control
//! thread holds it first ([`ClapStage::prime`]): it starts the instance
//! and runs its first blocks, on silence, before the stage is handed to
//! the graph. What a plug-in does once (its start, taking in every
//! parameter for the first time, the first use of its buffers) took most
//! of a period for a new strip's three plug-ins when the engine's audio
//! thread did it, and now and then more (chapter 90 WIN-10). From the
//! hand-over on the role is the engine's audio thread's.
//!
//! The graph tells a stage when the audio thread is done with it
//! (`Stage::retire`), and the instance is stopped there, before it travels
//! back to the control thread to be deactivated and destroyed. An instance
//! that is still processing where it is dropped never reached the audio
//! thread, or that thread died in a panic; the control thread takes the
//! role once more and stops it.

use std::cell::Cell;
use std::time::Instant;
use std::collections::{BTreeMap, HashMap};
use std::ffi::{c_char, c_void, CStr, CString};
use std::fmt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread::{self, ThreadId};

use cachyq_protocol::{BusId, BusState, CompParams, EqParams, GateParams, Levels, LimiterParams, StripState, Target};
use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::entry::clap_plugin_entry;
use clap_sys::events::{
    clap_event_header, clap_event_param_value, clap_input_events, clap_output_events, CLAP_CORE_EVENT_SPACE_ID,
    CLAP_EVENT_PARAM_VALUE,
};
use clap_sys::ext::audio_ports::{clap_audio_port_info, clap_plugin_audio_ports, CLAP_EXT_AUDIO_PORTS};
use clap_sys::ext::log::{
    clap_host_log, clap_log_severity, CLAP_EXT_LOG, CLAP_LOG_DEBUG, CLAP_LOG_ERROR, CLAP_LOG_FATAL,
    CLAP_LOG_HOST_MISBEHAVING, CLAP_LOG_INFO, CLAP_LOG_PLUGIN_MISBEHAVING, CLAP_LOG_WARNING,
};
use clap_sys::ext::params::{
    clap_host_params, clap_param_clear_flags, clap_param_info, clap_param_rescan_flags, clap_plugin_params,
    CLAP_EXT_PARAMS,
};
use clap_sys::ext::thread_check::{clap_host_thread_check, CLAP_EXT_THREAD_CHECK};
use clap_sys::factory::plugin_factory::{clap_plugin_factory, CLAP_PLUGIN_FACTORY_ID};
use clap_sys::host::clap_host;
use clap_sys::id::clap_id;
use clap_sys::plugin::clap_plugin;
use clap_sys::process::{clap_process, CLAP_PROCESS_ERROR};
use clap_sys::version::{clap_version_is_compatible, CLAP_VERSION};

use crate::params::{comp_controls, eq_controls, gate_controls, limiter_controls, Control};

use super::graph::{Engine, StageSlot, BLOCK};
use super::rt::{self, Consumer, Producer};
use super::seams::{AudioChange, AudioLink};

/// The rate and the largest block every instance is activated with.
const RATE: f64 = 48_000.0;

/// The most keys one stage's write carries: the equaliser's switch and four
/// keys for each of its sixteen slots.
pub const MAX_KEYS: usize = 1 + 4 * cachyq_protocol::EQ_SLOTS;

/// Writes that may wait for the audio thread, per stage.
const WRITE_QUEUE: usize = 16;
/// Writes one block hands to a plug-in at most.
const WRITES_PER_BLOCK: usize = 4;
/// The blocks of silence a stage is run for on the control thread before
/// the audio thread gets it ([`ClapStage::prime`]): one second. The first
/// takes in the parameters; the rest let the plug-in come round every
/// buffer it keeps (a look-ahead line, a level detector's window) and
/// finish any change it spreads over time.
pub const PRIME_BLOCKS: usize = 100;

/// The test-only variable that brings back what the engine did before it
/// primed stages (a debug build with `CACHYQ_TEST_DRIVER=1`): the audio
/// thread starts every instance and runs its first block, and a new
/// strip's stages reach it as three swaps after the plan. For measuring
/// the one against the other.
pub const NO_PRIME_VAR: &str = "CACHYQ_TEST_NO_PRIME";

/// What an instance's start and first block cost, and where they ran
/// (`CACHYQ_TEST_BLOCK_TIMES`). Written by the thread that ran them.
#[derive(Default)]
struct FirstTimes {
    start_ns: AtomicU64,
    block_ns: AtomicU64,
    on_audio_thread: AtomicBool,
    /// Set when the three above are new.
    measured: AtomicBool,
}

/// The bundle's file name in the install folder's `clap` directory
/// (chapter 70 §5.2).
pub const BUNDLE_FILE: &str = "lsp-plugins.clap";

// ---------------------------------------------------------------------------
// The four plug-ins
// ---------------------------------------------------------------------------

/// The CLAP plug-in id of a stage's plug-in in LSP's bundle (chapter 70
/// §2.5, UNKNOWN 5).
pub fn plugin_id(slot: StageSlot) -> &'static str {
    match slot {
        StageSlot::Gate => "in.lsp-plug.gate_stereo",
        StageSlot::Compressor => "in.lsp-plug.compressor_stereo",
        StageSlot::Equaliser => "in.lsp-plug.para_equalizer_x16_stereo",
        StageSlot::Limiter => "in.lsp-plug.limiter_stereo",
    }
}

/// The prefix of a stage's keys in chapter 40 §2.2 (`gate:gt`).
fn key_prefix(slot: StageSlot) -> &'static str {
    match slot {
        StageSlot::Gate => "gate",
        StageSlot::Compressor => "comp",
        StageSlot::Equaliser => "eq",
        StageSlot::Limiter => "lim",
    }
}

/// Every port symbol the engine ever writes to a stage, in the order its
/// writes are laid out.
pub fn written_symbols(slot: StageSlot) -> Vec<String> {
    let fixed: &[&str] = match slot {
        StageSlot::Gate => &["enabled", "gt", "at", "rt", "hold"],
        StageSlot::Compressor => &["enabled", "al", "cr", "at", "rt", "mk"],
        StageSlot::Limiter => &["enabled", "th", "rt", "boost", "alr"],
        StageSlot::Equaliser => &["enabled"],
    };
    let mut out: Vec<String> = fixed.iter().map(|s| (*s).to_string()).collect();
    if slot == StageSlot::Equaliser {
        for i in 0..cachyq_protocol::EQ_SLOTS {
            for p in ["ft", "f", "g", "q"] {
                out.push(format!("{p}_{i}"));
            }
        }
    }
    out
}

const ALL_SLOTS: [StageSlot; 4] = [StageSlot::Gate, StageSlot::Compressor, StageSlot::Equaliser, StageSlot::Limiter];

fn slot_number(slot: StageSlot) -> usize {
    match slot {
        StageSlot::Gate => 0,
        StageSlot::Compressor => 1,
        StageSlot::Equaliser => 2,
        StageSlot::Limiter => 3,
    }
}

// ---------------------------------------------------------------------------
// Parameters
// ---------------------------------------------------------------------------

/// One parameter of a plug-in as it describes itself, in CLAP's terms: its
/// range and default are in the plug-in's own encoding (see [`Encoding`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ParamInfo {
    pub id: clap_id,
    pub name: String,
    pub module: String,
    pub flags: u32,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

impl ParamInfo {
    /// The plug-in reports this parameter (an output such as a meter); the
    /// host never writes it.
    pub fn read_only(&self) -> bool {
        self.flags & clap_sys::ext::params::CLAP_PARAM_IS_READONLY != 0
    }
}

/// The name LSP's plug-in framework gives the port behind an LV2 symbol.
/// LV2's `enabled` switch is the framework's `bypass` port, shown the other
/// way round (UNKNOWN 5, read from LSP's sources and its LV2 description).
pub fn port_name(symbol: &str) -> &str {
    if symbol == "enabled" {
        "bypass"
    } else {
        symbol
    }
}

/// The CLAP parameter id LSP's framework gives the port behind `symbol`: a
/// hash of the port's name (UNKNOWN 5). The length seeds it; each byte is
/// added, times one of eight primes in turn, after a 7-bit rotation.
pub fn param_id(symbol: &str) -> clap_id {
    const PRIMES: [u32; 8] = [0x80ab, 0x815f, 0x8d41, 0x9161, 0x9463, 0x9b77, 0xabc1, 0xb567];
    let name = port_name(symbol).as_bytes();
    let mut h = (name.len() as u32).wrapping_mul(PRIMES[0]);
    for (i, b) in name.iter().enumerate() {
        h = h.rotate_left(7).wrapping_add(u32::from(*b).wrapping_mul(PRIMES[(i + 1) % 8]));
    }
    h
}

/// How LSP's CLAP build carries a port's plain (LV2) value. The engine
/// works in chapter 40's plain values throughout; only the host converts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Encoding {
    /// Switches, filter-type codes: the plain value.
    Plain,
    /// The `enabled` switch as the `bypass` port: 1 − value.
    Bypass,
    /// A gain: in dB.
    Db,
    /// A logarithmic port: 0 … 1 over ln(min) … ln(max), below a floor.
    Log { min: f64, max: f64 },
    /// Any other port: 0 … 1 over min … max.
    Linear { min: f64, max: f64 },
}

/// Logarithmic ports and gains treat anything below this as this.
const LOG_FLOOR: f64 = 1e-4;
/// The lowest gain the framework shows, in dB.
const DB_FLOOR: f64 = -140.0;

impl Encoding {
    /// The encoding of a port the engine writes, from the port's LV2
    /// description (unit, range, logarithmic or not).
    pub fn of(slot: StageSlot, symbol: &str) -> Option<Encoding> {
        use Encoding::*;
        let ms = |max| Log { min: 0.0, max };
        let slotted = symbol.split_once('_').map(|(head, _)| head);
        Some(match (slot, symbol, slotted) {
            (_, "enabled", _) => Bypass,
            (StageSlot::Gate, "gt", _) => Db,
            (StageSlot::Gate, "at", _) | (StageSlot::Compressor, "at", _) => ms(2000.0),
            (StageSlot::Gate, "rt", _) | (StageSlot::Compressor, "rt", _) => ms(5000.0),
            (StageSlot::Gate, "hold", _) => Linear { min: 0.0, max: 1000.0 },
            (StageSlot::Compressor, "al" | "mk", _) => Db,
            (StageSlot::Compressor, "cr", _) => Log { min: 1.0, max: 100.0 },
            (StageSlot::Limiter, "th", _) => Db,
            (StageSlot::Limiter, "rt", _) => Log { min: 0.25, max: 20.0 },
            (StageSlot::Limiter, "boost" | "alr", _) => Plain,
            (StageSlot::Equaliser, _, Some("ft")) => Plain,
            (StageSlot::Equaliser, _, Some("f")) => Log { min: 10.0, max: 24_000.0 },
            (StageSlot::Equaliser, _, Some("g")) => Db,
            (StageSlot::Equaliser, _, Some("q")) => Linear { min: 0.0, max: 100.0 },
            _ => return None,
        })
    }

    pub fn to_clap(self, plain: f64) -> f64 {
        match self {
            Encoding::Plain => plain,
            Encoding::Bypass => 1.0 - plain,
            Encoding::Db => {
                if plain <= 0.0 {
                    DB_FLOOR
                } else {
                    (20.0 * plain.log10()).max(DB_FLOOR)
                }
            }
            Encoding::Log { min, max } => {
                let (lo, hi) = (min.max(LOG_FLOOR).ln(), max.ln());
                ((plain.max(LOG_FLOOR).ln() - lo) / (hi - lo)).clamp(0.0, 1.0)
            }
            Encoding::Linear { min, max } => ((plain - min) / (max - min)).clamp(0.0, 1.0),
        }
    }

    pub fn from_clap(self, value: f64) -> f64 {
        match self {
            Encoding::Plain => value,
            Encoding::Bypass => 1.0 - value,
            Encoding::Db => 10f64.powf(value / 20.0),
            Encoding::Log { min, max } => {
                let (lo, hi) = (min.max(LOG_FLOOR).ln(), max.ln());
                let v = (value * (hi - lo) + lo).exp();
                if min < LOG_FLOOR && v <= LOG_FLOOR * 1.000_001 {
                    min
                } else {
                    v
                }
            }
            Encoding::Linear { min, max } => min + value * (max - min),
        }
    }

    /// Whether a parameter's CLAP range fits this encoding; a bundle that
    /// encodes a port otherwise would be written wrong values.
    fn fits(self, p: &ParamInfo) -> bool {
        match self {
            Encoding::Log { .. } | Encoding::Linear { .. } => p.min == 0.0 && p.max == 1.0,
            Encoding::Bypass => p.min == 0.0 && p.max == 1.0,
            Encoding::Db => p.max <= 61.0 && p.min < -20.0,
            Encoding::Plain => p.min >= 0.0 && p.max >= 1.0 && p.max.fract() == 0.0,
        }
    }
}

/// A plug-in's symbol-to-parameter table, built once per plug-in from its
/// first instance.
#[derive(Debug)]
pub struct Table {
    slot: StageSlot,
    params: Vec<ParamInfo>,
    /// Write position → index into `params`, and how its value is carried.
    written: Vec<(usize, Encoding)>,
    /// `gate:gt` → write position.
    by_key: HashMap<String, usize>,
}

impl Table {
    fn build(slot: StageSlot, params: Vec<ParamInfo>) -> Result<Table, String> {
        let by_id: HashMap<clap_id, usize> = params.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
        let symbols = written_symbols(slot);
        let mut missing = Vec::new();
        let mut odd = Vec::new();
        let mut written = Vec::new();
        for s in &symbols {
            let Some(&at) = by_id.get(&param_id(s)) else {
                missing.push(s.as_str());
                continue;
            };
            let Some(enc) = Encoding::of(slot, s) else {
                missing.push(s.as_str());
                continue;
            };
            if !enc.fits(&params[at]) {
                odd.push(format!("{s} ({} … {})", params[at].min, params[at].max));
            }
            written.push((at, enc));
        }
        if !missing.is_empty() {
            return Err(format!("its parameters lack {}", missing.join(", ")));
        }
        if !odd.is_empty() {
            return Err(format!("these parameters are not carried as expected: {}", odd.join(", ")));
        }
        let prefix = key_prefix(slot);
        let by_key = symbols.iter().enumerate().map(|(i, s)| (format!("{prefix}:{s}"), i)).collect();
        Ok(Table { slot, params, written, by_key })
    }

    pub fn params(&self) -> &[ParamInfo] {
        &self.params
    }

    /// The parameter behind an LV2 port symbol, if the plug-in has it.
    pub fn param(&self, symbol: &str) -> Option<&ParamInfo> {
        let id = param_id(symbol);
        self.params.iter().find(|p| p.id == id)
    }

    /// Lays out one write of the stage: every key in `controls`, encoded as
    /// the plug-in carries it and clamped to the parameter's range, as the
    /// Linux host clamps a port (chapter 40 §2.4); positions not written
    /// are NaN. A key the stage does not have is an error in the caller and
    /// is left out with a log line.
    fn layout(&self, controls: &[Control]) -> Write {
        let mut w = Write::EMPTY;
        for (key, value) in controls {
            match self.by_key.get(key) {
                Some(&at) => {
                    let (index, enc) = self.written[at];
                    let p = &self.params[index];
                    w.values[at] = enc.to_clap(f64::from(*value)).clamp(p.min.min(p.max), p.max.max(p.min));
                }
                None => log::warn!("{:?}: no parameter for {key}", self.slot),
            }
        }
        w
    }
}

/// One write of a stage's keys, in the table's write order. NaN means the
/// key is not written (an equaliser slot that is only switched off).
#[derive(Clone, Copy)]
struct Write {
    values: [f64; MAX_KEYS],
}

impl Write {
    const EMPTY: Write = Write { values: [f64::NAN; MAX_KEYS] };

    fn count(&self) -> usize {
        self.values.iter().filter(|v| !v.is_nan()).count()
    }
}

// ---------------------------------------------------------------------------
// The bundle
// ---------------------------------------------------------------------------

/// Why a bundle or a plug-in in it is not usable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClapError(pub String);

impl fmt::Display for ClapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ClapError {}

fn fail<T>(why: impl Into<String>) -> Result<T, ClapError> {
    Err(ClapError(why.into()))
}

/// A plug-in's table once built, or why it could not be.
type TableSlot = Option<Result<Arc<Table>, String>>;

/// A plug-in the bundle offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Descriptor {
    pub id: String,
    pub name: String,
    pub version: String,
}

/// The CLAP bundle, loaded and initialised. Shared by every stage made from
/// it, so the code stays loaded until the last one is gone.
pub struct Bundle {
    path: PathBuf,
    /// Null for a bundle made from a factory alone (tests).
    entry: *const clap_plugin_entry,
    factory: *const clap_plugin_factory,
    tables: Mutex<[TableSlot; 4]>,
    _library: Option<libloading::Library>,
}

// SAFETY: the entry and factory are plain tables of functions that CLAP
// allows to be called from any thread; the tables are behind a lock.
unsafe impl Send for Bundle {}
unsafe impl Sync for Bundle {}

impl fmt::Debug for Bundle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Bundle").field("path", &self.path).finish_non_exhaustive()
    }
}

impl Bundle {
    /// Loads the bundle at `path`, which must be a full path: the engine
    /// never looks for plug-ins anywhere else (chapter 70 §2.5).
    pub fn open(path: &Path) -> Result<Arc<Bundle>, ClapError> {
        if !path.is_absolute() {
            return fail(format!("{} is not a full path", path.display()));
        }
        if !path.is_file() {
            return fail(format!("{} is missing", path.display()));
        }
        // SAFETY: loading a library runs its initialisers; the bundle is the
        // one file the app ships for this purpose.
        let library = unsafe { libloading::Library::new(path) }
            .map_err(|e| ClapError(format!("{} could not be loaded: {e}", path.display())))?;
        // SAFETY: `clap_entry` is the symbol every CLAP bundle exports, a
        // `clap_plugin_entry` that lives as long as the library.
        let entry = unsafe {
            library
                .get::<*const clap_plugin_entry>(b"clap_entry\0")
                .map(|s| *s)
                .map_err(|e| ClapError(format!("{} has no CLAP entry: {e}", path.display())))?
        };
        // SAFETY: as above; the library is kept with the bundle.
        unsafe { Self::start(entry, path, Some(library)) }
    }

    /// A bundle from a plug-in factory already in this process, with no
    /// entry to initialise. **Tests only** (`clap_fake`).
    ///
    /// # Safety
    /// `factory` must point at a valid CLAP factory that outlives the
    /// bundle and every instance made from it.
    pub unsafe fn from_factory(factory: *const clap_plugin_factory, path: &Path) -> Result<Arc<Bundle>, ClapError> {
        if factory.is_null() {
            return fail("the factory is null");
        }
        Ok(Arc::new(Bundle {
            path: path.to_path_buf(),
            entry: ptr::null(),
            factory,
            tables: Mutex::new([None, None, None, None]),
            _library: None,
        }))
    }

    unsafe fn start(
        entry: *const clap_plugin_entry,
        path: &Path,
        library: Option<libloading::Library>,
    ) -> Result<Arc<Bundle>, ClapError> {
        let Some(e) = entry.as_ref() else { return fail("the CLAP entry is null") };
        if !clap_version_is_compatible(e.clap_version) {
            return fail(format!("CLAP version {}.{} is not supported", e.clap_version.major, e.clap_version.minor));
        }
        let (Some(init), Some(get_factory)) = (e.init, e.get_factory) else {
            return fail("the CLAP entry is incomplete");
        };
        let c_path = CString::new(path.to_string_lossy().as_bytes()).map_err(|_| ClapError("bad path".into()))?;
        if !init(c_path.as_ptr()) {
            return fail(format!("{} refused to initialise", path.display()));
        }
        let factory = get_factory(CLAP_PLUGIN_FACTORY_ID.as_ptr()) as *const clap_plugin_factory;
        if factory.is_null() {
            if let Some(deinit) = e.deinit {
                deinit();
            }
            return fail(format!("{} has no plug-in factory", path.display()));
        }
        Ok(Arc::new(Bundle {
            path: path.to_path_buf(),
            entry,
            factory,
            tables: Mutex::new([None, None, None, None]),
            _library: library,
        }))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Every plug-in the bundle offers.
    pub fn descriptors(&self) -> Vec<Descriptor> {
        // SAFETY: the factory's functions with indexes below its count.
        unsafe {
            let f = &*self.factory;
            let (Some(count), Some(get)) = (f.get_plugin_count, f.get_plugin_descriptor) else { return Vec::new() };
            (0..count(self.factory))
                .filter_map(|i| get(self.factory, i).as_ref())
                .map(|d| Descriptor { id: c_str(d.id), name: c_str(d.name), version: c_str(d.version) })
                .collect()
        }
    }

    /// Every parameter of plug-in `id`, read from a fresh instance that is
    /// never activated. For inspection and tests.
    pub fn inspect(self: &Arc<Self>, id: &str) -> Result<Vec<ParamInfo>, ClapError> {
        let plugin = Plugin::create(self, id, "inspect")?;
        plugin.param_infos()
    }

    /// The table of `slot`'s plug-in, built from `plugin` the first time.
    fn table(&self, slot: StageSlot, plugin: &Plugin) -> Result<Arc<Table>, ClapError> {
        let mut tables = self.tables.lock().unwrap_or_else(|e| e.into_inner());
        let entry = &mut tables[slot_number(slot)];
        if entry.is_none() {
            let built = plugin.param_infos().map_err(|e| e.0).and_then(|p| Table::build(slot, p)).map(Arc::new);
            *entry = Some(built);
        }
        match entry.as_ref() {
            Some(Ok(t)) => Ok(t.clone()),
            Some(Err(why)) => fail(why.clone()),
            None => unreachable!(),
        }
    }

    /// Creates, initialises and activates `slot`'s plug-in. On the control
    /// thread.
    pub fn stage(self: &Arc<Self>, slot: StageSlot) -> Result<(ClapStage, StageHandle), ClapError> {
        let mut plugin = Plugin::create(self, plugin_id(slot), key_prefix(slot))?;
        let table = self.table(slot, &plugin)?;
        let ports = plugin.ports()?;
        plugin.activate()?;
        let (writes_tx, writes_rx) = rt::ring(WRITE_QUEUE);
        let home = Arc::new(Home { keep: AtomicBool::new(false), back: Mutex::new(None) });
        let handle = StageHandle {
            slot,
            table: table.clone(),
            host: plugin.host.clone(),
            plugin: plugin.raw,
            params: plugin.params,
            writes: writes_tx,
            pending: None,
            home: home.clone(),
            restarting: false,
            first: Arc::new(FirstTimes::default()),
        };
        let mut core = Core::new(plugin, table, ports, writes_rx);
        core.first = handle.first.clone();
        let stage = ClapStage { core: Some(core), home: Arc::downgrade(&home) };
        Ok((stage, handle))
    }
}

impl Drop for Bundle {
    fn drop(&mut self) {
        // SAFETY: every instance holds the bundle, so none is left.
        unsafe {
            if let Some(deinit) = self.entry.as_ref().and_then(|e| e.deinit) {
                deinit();
            }
        }
    }
}

// ---------------------------------------------------------------------------
// The host side every plug-in sees
// ---------------------------------------------------------------------------

/// What the host keeps for one instance. `clap` comes first, so the host
/// pointer the plug-in passes back is a pointer to this.
#[repr(C)]
struct HostData {
    clap: clap_host,
    /// The thread that created the instance: the CLAP main thread.
    main: ThreadId,
    label: &'static str,
    restart: AtomicBool,
    callback: AtomicBool,
    /// Log lines the plug-in sent from the audio thread, where nothing may
    /// be logged; they are counted and dropped.
    quiet_logs: AtomicU64,
}

const HOST_NAME: &CStr = c"CachyQ Virtual Audio Mixer";
const HOST_VENDOR: &CStr = c"CachyQ";
const HOST_URL: &CStr = c"";
const HOST_VERSION: &CStr = c"1";

impl HostData {
    fn new(label: &'static str) -> Arc<HostData> {
        Arc::new(HostData {
            clap: clap_host {
                clap_version: CLAP_VERSION,
                host_data: ptr::null_mut(),
                name: HOST_NAME.as_ptr(),
                vendor: HOST_VENDOR.as_ptr(),
                url: HOST_URL.as_ptr(),
                version: HOST_VERSION.as_ptr(),
                get_extension: Some(host_get_extension),
                request_restart: Some(host_request_restart),
                request_process: Some(host_request_process),
                request_callback: Some(host_request_callback),
            },
            main: thread::current().id(),
            label,
            restart: AtomicBool::new(false),
            callback: AtomicBool::new(false),
            quiet_logs: AtomicU64::new(0),
        })
    }

    /// # Safety
    /// `host` must be the `clap` field of a live `HostData`.
    unsafe fn from<'a>(host: *const clap_host) -> Option<&'a HostData> {
        (host as *const HostData).as_ref()
    }
}

static HOST_LOG: clap_host_log = clap_host_log { log: Some(host_log) };
static HOST_THREAD_CHECK: clap_host_thread_check =
    clap_host_thread_check { is_main_thread: Some(host_is_main_thread), is_audio_thread: Some(host_is_audio_thread) };
static HOST_PARAMS: clap_host_params =
    clap_host_params { rescan: Some(host_params_rescan), clear: Some(host_params_clear), request_flush: Some(host_params_flush) };

unsafe extern "C" fn host_get_extension(_host: *const clap_host, id: *const c_char) -> *const c_void {
    if id.is_null() {
        return ptr::null();
    }
    let id = CStr::from_ptr(id);
    if id == CLAP_EXT_LOG {
        &HOST_LOG as *const _ as *const c_void
    } else if id == CLAP_EXT_THREAD_CHECK {
        &HOST_THREAD_CHECK as *const _ as *const c_void
    } else if id == CLAP_EXT_PARAMS {
        &HOST_PARAMS as *const _ as *const c_void
    } else {
        ptr::null()
    }
}

unsafe extern "C" fn host_request_restart(host: *const clap_host) {
    if let Some(h) = HostData::from(host) {
        h.restart.store(true, Ordering::Release);
    }
}

/// The host runs every stage every block, so there is nothing to wake.
unsafe extern "C" fn host_request_process(_host: *const clap_host) {}

unsafe extern "C" fn host_request_callback(host: *const clap_host) {
    if let Some(h) = HostData::from(host) {
        h.callback.store(true, Ordering::Release);
    }
}

unsafe extern "C" fn host_log(host: *const clap_host, severity: clap_log_severity, msg: *const c_char) {
    let Some(h) = HostData::from(host) else { return };
    if rt::on_realtime_thread() {
        h.quiet_logs.fetch_add(1, Ordering::Relaxed);
        return;
    }
    let text = if msg.is_null() { String::new() } else { CStr::from_ptr(msg).to_string_lossy().into_owned() };
    let level = match severity {
        CLAP_LOG_DEBUG => log::Level::Debug,
        CLAP_LOG_INFO => log::Level::Info,
        CLAP_LOG_WARNING => log::Level::Warn,
        CLAP_LOG_ERROR | CLAP_LOG_FATAL => log::Level::Error,
        CLAP_LOG_HOST_MISBEHAVING => log::Level::Error,
        CLAP_LOG_PLUGIN_MISBEHAVING => log::Level::Warn,
        _ => log::Level::Info,
    };
    log::log!(level, "plug-in {}: {text}", h.label);
}

unsafe extern "C" fn host_is_main_thread(host: *const clap_host) -> bool {
    !AudioRole::held() && HostData::from(host).is_some_and(|h| h.main == thread::current().id())
}

unsafe extern "C" fn host_is_audio_thread(_host: *const clap_host) -> bool {
    rt::on_realtime_thread() || AudioRole::held()
}

thread_local! {
    static AUDIO_ROLE: Cell<bool> = const { Cell::new(false) };
}

/// While one of these lives, the calling thread is the audio thread of the
/// instances it calls into: the control thread, for a stage the engine's
/// audio thread does not have (not yet, or no longer). Nothing else may be
/// called on a plug-in meanwhile but what CLAP allows its audio thread.
struct AudioRole {
    before: bool,
}

impl AudioRole {
    fn take() -> AudioRole {
        AudioRole { before: AUDIO_ROLE.with(|r| r.replace(true)) }
    }

    fn held() -> bool {
        AUDIO_ROLE.try_with(|r| r.get()).unwrap_or(false)
    }
}

impl Drop for AudioRole {
    fn drop(&mut self) {
        let _ = AUDIO_ROLE.try_with(|r| r.set(self.before));
    }
}

/// Nothing to rescan: the table is fixed once built, and the host shows no
/// parameter anywhere.
unsafe extern "C" fn host_params_rescan(_host: *const clap_host, _flags: clap_param_rescan_flags) {}

unsafe extern "C" fn host_params_clear(_host: *const clap_host, _id: clap_id, _flags: clap_param_clear_flags) {}

/// The stage is processed every block, and each block carries its
/// parameter events, which is what a flush asks for.
unsafe extern "C" fn host_params_flush(_host: *const clap_host) {}

// ---------------------------------------------------------------------------
// One instance
// ---------------------------------------------------------------------------

/// An instance of a plug-in, destroyed when dropped.
struct Plugin {
    raw: *const clap_plugin,
    params: *const clap_plugin_params,
    host: Arc<HostData>,
    active: bool,
    /// Set once `start_processing` succeeded, by the thread that was the
    /// instance's audio thread then.
    processing: bool,
    _bundle: Arc<Bundle>,
}

// SAFETY: the instance is used by one thread at a time: the control thread
// until the stage reaches the graph (as its main thread and, while it is
// primed, its audio thread), then the audio thread until it has retired
// the stage, then the control thread again when it is dropped.
unsafe impl Send for Plugin {}

impl Plugin {
    fn create(bundle: &Arc<Bundle>, id: &str, label: &'static str) -> Result<Plugin, ClapError> {
        let host = HostData::new(label);
        let c_id = CString::new(id).map_err(|_| ClapError("bad plug-in id".into()))?;
        // SAFETY: the factory is valid while the bundle is; the host data
        // is kept alive by the instance for as long as the plug-in exists.
        unsafe {
            let f = &*bundle.factory;
            let Some(create) = f.create_plugin else { return fail("the factory cannot create plug-ins") };
            let raw = create(bundle.factory, &host.clap, c_id.as_ptr());
            if raw.is_null() {
                return fail(format!("{id} is not in {}", bundle.path.display()));
            }
            let mut plugin =
                Plugin { raw, params: ptr::null(), host, active: false, processing: false, _bundle: bundle.clone() };
            let Some(init) = (*raw).init else { return fail(format!("{id} has no init")) };
            if !init(raw) {
                return fail(format!("{id} failed to initialise"));
            }
            plugin.params = plugin.extension::<clap_plugin_params>(CLAP_EXT_PARAMS);
            if plugin.params.is_null() {
                return fail(format!("{id} has no parameters extension"));
            }
            Ok(plugin)
        }
    }

    unsafe fn extension<T>(&self, id: &CStr) -> *const T {
        match (*self.raw).get_extension {
            Some(get) => get(self.raw, id.as_ptr()) as *const T,
            None => ptr::null(),
        }
    }

    fn param_infos(&self) -> Result<Vec<ParamInfo>, ClapError> {
        read_params(self.raw, self.params)
    }

    /// The channel counts of the audio ports: inputs, then outputs. The
    /// first of each must be stereo; it carries the strip's or bus's signal.
    fn ports(&self) -> Result<(Vec<u32>, Vec<u32>), ClapError> {
        // SAFETY: the extension's functions, with indexes below its count.
        unsafe {
            let ext = self.extension::<clap_plugin_audio_ports>(CLAP_EXT_AUDIO_PORTS);
            let Some(ext) = ext.as_ref() else { return fail("no audio ports extension") };
            let (Some(count), Some(get)) = (ext.count, ext.get) else { return fail("incomplete audio ports") };
            let mut sides = [Vec::new(), Vec::new()];
            for (side, input) in [(0, true), (1, false)] {
                for i in 0..count(self.raw, input) {
                    let mut info: clap_audio_port_info = std::mem::zeroed();
                    if !get(self.raw, i, input, &mut info) {
                        return fail("an audio port could not be read");
                    }
                    sides[side].push(info.channel_count);
                }
            }
            let [inputs, outputs] = sides;
            if inputs.first() != Some(&2) || outputs.first() != Some(&2) {
                return fail(format!("its main ports are not stereo (inputs {inputs:?}, outputs {outputs:?})"));
            }
            Ok((inputs, outputs))
        }
    }

    fn activate(&mut self) -> Result<(), ClapError> {
        // SAFETY: on the control thread, inactive.
        unsafe {
            let Some(activate) = (*self.raw).activate else { return fail("no activate") };
            if !activate(self.raw, RATE, 1, BLOCK as u32) {
                return fail("activation refused");
            }
        }
        self.active = true;
        Ok(())
    }

    /// A restart as CLAP means it: deactivated and activated again, the
    /// same instance with its parameters. On the control thread, stopped.
    fn reactivate(&mut self) -> Result<(), ClapError> {
        debug_assert!(!self.processing);
        // SAFETY: on the control thread; the audio thread stopped the
        // instance when it retired its stage.
        unsafe {
            if self.active {
                if let Some(deactivate) = (*self.raw).deactivate {
                    deactivate(self.raw);
                }
                self.active = false;
            }
        }
        self.activate()
    }

    /// Ends processing, if it began. On the instance's audio thread: the
    /// engine's, or the control thread in that role for an instance the
    /// engine's cannot reach.
    fn stop_processing(&mut self) {
        if !self.processing {
            return;
        }
        // SAFETY: the instance is alive, and the one thread that uses it
        // now is this one.
        unsafe {
            if let Some(stop) = (*self.raw).stop_processing {
                stop(self.raw);
            }
        }
        self.processing = false;
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        // The audio thread stops an instance when it retires the stage. One
        // still processing here was primed and never reached that thread,
        // or was never retired because that thread is gone. Either way no
        // other thread has it, and this one stops it as its audio thread.
        if self.processing {
            let _audio = AudioRole::take();
            self.stop_processing();
        }
        // SAFETY: nothing else uses the instance any more.
        unsafe {
            let p = &*self.raw;
            if self.active {
                if let Some(deactivate) = p.deactivate {
                    deactivate(self.raw);
                }
            }
            if let Some(destroy) = p.destroy {
                destroy(self.raw);
            }
        }
    }
}

fn read_params(plugin: *const clap_plugin, params: *const clap_plugin_params) -> Result<Vec<ParamInfo>, ClapError> {
    // SAFETY: the extension's functions, with indexes below its count.
    unsafe {
        let Some(ext) = params.as_ref() else { return fail("no parameters extension") };
        let (Some(count), Some(get)) = (ext.count, ext.get_info) else { return fail("incomplete parameters") };
        let mut out = Vec::new();
        for i in 0..count(plugin) {
            let mut info: clap_param_info = std::mem::zeroed();
            if !get(plugin, i, &mut info) {
                return fail(format!("parameter {i} could not be read"));
            }
            out.push(ParamInfo {
                id: info.id,
                name: c_text(&info.name),
                module: c_text(&info.module),
                flags: info.flags,
                min: info.min_value,
                max: info.max_value,
                default: info.default_value,
            });
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// The audio thread's side
// ---------------------------------------------------------------------------

/// The parameter events of one block, as the plug-in reads them.
struct Events {
    list: Vec<clap_event_param_value>,
}

unsafe extern "C" fn events_size(list: *const clap_input_events) -> u32 {
    let events = &*((*list).ctx as *const Events);
    events.list.len() as u32
}

unsafe extern "C" fn events_get(list: *const clap_input_events, index: u32) -> *const clap_event_header {
    let events = &*((*list).ctx as *const Events);
    match events.list.get(index as usize) {
        Some(e) => &e.header,
        None => ptr::null(),
    }
}

/// What a plug-in sends back (gestures, its own meters' changes) is not
/// needed: accepted and dropped.
unsafe extern "C" fn events_push(_list: *const clap_output_events, _event: *const clap_event_header) -> bool {
    true
}

/// Room for `capacity` events, in the process already: the audio thread
/// fills the list and must not be the first to use its memory.
fn events_room(capacity: usize) -> Vec<clap_event_param_value> {
    let mut list = Vec::with_capacity(capacity);
    rt::prefault(list.spare_capacity_mut());
    list
}

/// Buffers of one side's audio ports, made once.
struct Ports {
    /// Each port's samples, channel after channel.
    storage: Vec<Vec<f32>>,
    /// Each port's channel pointers.
    pointers: Vec<Vec<*mut f32>>,
    buffers: Vec<clap_audio_buffer>,
}

impl Ports {
    fn new(channels: &[u32]) -> Ports {
        let mut storage: Vec<Vec<f32>> = channels.iter().map(|c| rt::silence(*c as usize * BLOCK)).collect();
        let mut pointers: Vec<Vec<*mut f32>> = storage
            .iter_mut()
            .map(|s| s.chunks_exact_mut(BLOCK).map(|c| c.as_mut_ptr()).collect())
            .collect();
        let buffers = pointers
            .iter_mut()
            .zip(channels)
            .map(|(p, c)| clap_audio_buffer {
                data32: p.as_mut_ptr(),
                data64: ptr::null_mut(),
                channel_count: *c,
                latency: 0,
                constant_mask: 0,
            })
            .collect();
        Ports { storage, pointers, buffers }
    }
}

/// A plug-in in a stage slot. Made and primed on the control thread; from
/// then on `process` and `retire` run on the audio thread. A stage its
/// plug-in asked to restart
/// is taken out of its slot and, when the graph frees it on the control
/// thread, its instance goes back to its handle's [`Home`] to be
/// reactivated, instead of being destroyed.
pub struct ClapStage {
    core: Option<Core>,
    home: Weak<Home>,
}

/// Where a stage's instance waits between leaving its slot for a restart
/// and going back in. The handle owns it.
struct Home {
    /// Set before the stage leaves its slot for a restart.
    keep: AtomicBool,
    back: Mutex<Option<Core>>,
}

impl Drop for ClapStage {
    /// On the control thread, where the graph frees what the audio thread
    /// retired.
    fn drop(&mut self) {
        if let Some(home) = self.home.upgrade() {
            if home.keep.swap(false, Ordering::AcqRel) {
                if let Ok(mut back) = home.back.lock() {
                    *back = self.core.take();
                }
            }
        }
    }
}

/// A stage's instance, its buffers and its share of the write queue.
struct Core {
    plugin: Plugin,
    table: Arc<Table>,
    writes: Consumer<Write>,
    events: Box<Events>,
    inputs: Ports,
    outputs: Ports,
    steady: i64,
    /// The plug-in refused to start or failed a block: it passes audio
    /// through from then on.
    broken: bool,
    errors: Arc<AtomicU64>,
    /// Whether the start and first block after each activation are timed,
    /// and where the times go.
    timed: bool,
    first: Arc<FirstTimes>,
}

// SAFETY: the raw pointers point into this stage's own buffers and its
// plug-in, and the stage is used by one thread at a time.
unsafe impl Send for Core {}

impl Core {
    fn new(plugin: Plugin, table: Arc<Table>, (inputs, outputs): (Vec<u32>, Vec<u32>), writes: Consumer<Write>) -> Self {
        let capacity = WRITES_PER_BLOCK * table.written.len();
        Core {
            plugin,
            table,
            writes,
            events: Box::new(Events { list: events_room(capacity) }),
            inputs: Ports::new(&inputs),
            outputs: Ports::new(&outputs),
            steady: 0,
            broken: false,
            errors: Arc::new(AtomicU64::new(0)),
            timed: false,
            first: Arc::new(FirstTimes::default()),
        }
    }

    /// Turns the writes that wait into this block's events.
    fn take_writes(&mut self) {
        let list = &mut self.events.list;
        list.clear();
        let per_write = self.table.written.len();
        while list.capacity() - list.len() >= per_write {
            let Some(w) = self.writes.pop() else { break };
            for (at, value) in w.values[..per_write].iter().enumerate() {
                if value.is_nan() {
                    continue;
                }
                let p = &self.table.params[self.table.written[at].0];
                list.push(clap_event_param_value {
                    header: clap_event_header {
                        size: std::mem::size_of::<clap_event_param_value>() as u32,
                        time: 0,
                        space_id: CLAP_CORE_EVENT_SPACE_ID,
                        type_: CLAP_EVENT_PARAM_VALUE,
                        flags: 0,
                    },
                    param_id: p.id,
                    cookie: ptr::null_mut(),
                    note_id: -1,
                    port_index: -1,
                    channel: -1,
                    key: -1,
                    value: *value,
                });
            }
        }
    }
}

impl ClapStage {
    /// Has the instance's start and first block timed, after every
    /// activation, for its handle to report (`CACHYQ_TEST_BLOCK_TIMES`).
    pub fn time_first(&mut self) {
        if let Some(core) = self.core.as_mut() {
            core.timed = true;
        }
    }

    /// Starts the instance and runs its first blocks, on silence, on the
    /// calling thread: the control thread as the instance's audio thread,
    /// before the stage goes to the graph. The writes that wait (a new
    /// stage's every key) are taken in by the first of them. What is
    /// expensive once is paid here; the engine's audio thread gets a stage
    /// whose next block costs what every later one does.
    pub fn prime(&mut self) {
        let Some(core) = self.core.as_mut() else { return };
        let _audio = AudioRole::take();
        let (mut left, mut right) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        for _ in 0..PRIME_BLOCKS {
            if core.broken {
                break;
            }
            // Whatever the plug-in made of silence is thrown away.
            left.fill(0.0);
            right.fill(0.0);
            core.process(&mut left, &mut right);
        }
    }
}

impl super::graph::Stage for ClapStage {
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if let Some(core) = self.core.as_mut() {
            core.process(left, right);
        }
    }

    fn retire(&mut self) {
        if let Some(core) = self.core.as_mut() {
            core.plugin.stop_processing();
        }
    }
}

impl Core {
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len()).min(BLOCK);
        if self.broken || frames == 0 {
            return;
        }
        let raw = self.plugin.raw;
        // SAFETY: on the instance's audio thread, the instance active;
        // every pointer handed over lives until `process` returns.
        // The clock is read only where the first block is timed: a test
        // switch. It allocates nothing and takes no lock.
        let first = (self.timed && !self.plugin.processing).then(Instant::now);
        let mut started_after = None;
        unsafe {
            if !self.plugin.processing {
                let started = (*raw).start_processing.is_none_or(|start| start(raw));
                started_after = first.map(|t| t.elapsed());
                if !started {
                    self.broken = true;
                    self.errors.fetch_add(1, Ordering::Relaxed);
                    return;
                }
                self.plugin.processing = true;
            }
            self.take_writes();
            let main_in = &mut self.inputs.storage[0];
            main_in[..frames].copy_from_slice(&left[..frames]);
            main_in[BLOCK..BLOCK + frames].copy_from_slice(&right[..frames]);
            let out = &mut self.outputs.pointers[0];
            out[0] = left.as_mut_ptr();
            out[1] = right.as_mut_ptr();
            let in_events = clap_input_events {
                ctx: &*self.events as *const Events as *mut c_void,
                size: Some(events_size),
                get: Some(events_get),
            };
            let out_events = clap_output_events { ctx: ptr::null_mut(), try_push: Some(events_push) };
            let process = clap_process {
                steady_time: self.steady,
                frames_count: frames as u32,
                transport: ptr::null(),
                audio_inputs: self.inputs.buffers.as_ptr(),
                audio_outputs: self.outputs.buffers.as_mut_ptr(),
                audio_inputs_count: self.inputs.buffers.len() as u32,
                audio_outputs_count: self.outputs.buffers.len() as u32,
                in_events: &in_events,
                out_events: &out_events,
            };
            let status = match (*raw).process {
                Some(run) => run(raw, &process),
                None => CLAP_PROCESS_ERROR,
            };
            // The output pointers must not outlive the call.
            let scratch = &mut self.outputs.storage[0];
            let out = &mut self.outputs.pointers[0];
            out[0] = scratch.as_mut_ptr();
            out[1] = scratch.as_mut_ptr().add(BLOCK);
            if status == CLAP_PROCESS_ERROR {
                // What the plug-in left in the outputs is undefined.
                left[..frames].copy_from_slice(&self.inputs.storage[0][..frames]);
                right[..frames].copy_from_slice(&self.inputs.storage[0][BLOCK..BLOCK + frames]);
                self.errors.fetch_add(1, Ordering::Relaxed);
            }
        }
        if let (Some(first), Some(start)) = (first, started_after) {
            let whole = first.elapsed();
            self.first.start_ns.store(start.as_nanos() as u64, Ordering::Relaxed);
            self.first.block_ns.store(whole.saturating_sub(start).as_nanos() as u64, Ordering::Relaxed);
            self.first.on_audio_thread.store(rt::on_realtime_thread(), Ordering::Relaxed);
            self.first.measured.store(true, Ordering::Release);
        }
        self.steady += frames as i64;
    }
}

/// The control thread's hold on a stage that has gone into the graph.
pub struct StageHandle {
    slot: StageSlot,
    table: Arc<Table>,
    host: Arc<HostData>,
    plugin: *const clap_plugin,
    params: *const clap_plugin_params,
    writes: Producer<Write>,
    /// A write the full queue could not take; it goes at the next chance.
    pending: Option<Box<Write>>,
    home: Arc<Home>,
    /// Out of its slot for a restart, waiting for its instance to come back.
    restarting: bool,
    first: Arc<FirstTimes>,
}

// SAFETY: the handle is used on the control thread only; the plug-in
// pointer is touched only for main-thread calls.
unsafe impl Send for StageHandle {}

impl StageHandle {
    pub fn slot(&self) -> StageSlot {
        self.slot
    }

    pub fn table(&self) -> &Table {
        &self.table
    }

    /// Sends one write of the stage's keys; the plug-in gets them as
    /// parameter events at the start of the next block it runs.
    pub fn write(&mut self, controls: &[Control]) {
        let w = self.table.layout(controls);
        debug_assert!(w.count() > 0);
        self.flush();
        if let Err(w) = self.writes.push(w) {
            self.pending = Some(Box::new(w));
        }
    }

    /// Sends a write the queue had no room for.
    fn flush(&mut self) {
        if let Some(w) = self.pending.take() {
            if let Err(w) = self.writes.push(*w) {
                self.pending = Some(Box::new(w));
            }
        }
    }

    /// Every parameter's current value as the plug-in reports it, in its
    /// own encoding, by parameter id. On the control thread.
    pub fn read_raw(&self) -> Vec<(clap_id, f64)> {
        // SAFETY: `get_value` is a main-thread call; the instance is alive
        // while its handle is.
        unsafe {
            let Some(ext) = self.params.as_ref() else { return Vec::new() };
            let Some(get) = ext.get_value else { return Vec::new() };
            self.table
                .params
                .iter()
                .filter_map(|p| {
                    let mut v = 0.0;
                    get(self.plugin, p.id, &mut v).then_some((p.id, v))
                })
                .collect()
        }
    }

    /// The current value of every port the engine writes, back in chapter
    /// 40's plain terms, by LV2 symbol (chapter 90 WIN-14's read-back).
    pub fn read_back(&self) -> Vec<(String, f64)> {
        let raw: HashMap<clap_id, f64> = self.read_raw().into_iter().collect();
        written_symbols(self.slot)
            .into_iter()
            .zip(&self.table.written)
            .filter_map(|(s, (at, enc))| raw.get(&self.table.params[*at].id).map(|v| (s, enc.from_clap(*v))))
            .collect()
    }

    /// What the instance's start and its first block took, in ms, and
    /// whether the engine's audio thread ran them; once per measurement.
    fn first_times(&self) -> Option<(f64, f64, bool)> {
        if !self.first.measured.swap(false, Ordering::AcqRel) {
            return None;
        }
        let ms = |ns: &AtomicU64| ns.load(Ordering::Relaxed) as f64 / 1e6;
        Some((ms(&self.first.start_ns), ms(&self.first.block_ns), self.first.on_audio_thread.load(Ordering::Relaxed)))
    }

    /// Marks the stage to come back to this handle when the graph frees
    /// it, rather than be destroyed: its owner is about to take it out of
    /// its slot for a restart.
    fn begin_restart(&mut self) {
        self.home.keep.store(true, Ordering::Release);
        self.restarting = true;
    }

    /// The stage's instance, back from the graph, reactivated, primed and
    /// in a new stage ready for its slot. None while it has not come back.
    fn finish_restart(&mut self, prime: bool) -> Option<Result<ClapStage, ClapError>> {
        let mut core = self.home.back.lock().ok()?.take()?;
        self.restarting = false;
        core.broken = false;
        Some(core.plugin.reactivate().map(|()| {
            let mut stage = ClapStage { core: Some(core), home: Arc::downgrade(&self.home) };
            // An activation is a start from nothing for the plug-in.
            if prime {
                stage.prime();
            }
            stage
        }))
    }

    /// Answers what the plug-in asked for since the last call. A callback
    /// is made here at once; true means it asked to be restarted, which the
    /// owner does by taking the stage out of its slot ([`Self::begin_restart`])
    /// and putting it back reactivated ([`Self::finish_restart`]).
    fn service(&mut self) -> bool {
        self.flush();
        let n = self.host.quiet_logs.swap(0, Ordering::Relaxed);
        if n > 0 {
            log::debug!("plug-in {}: {n} log lines from the audio thread dropped", self.host.label);
        }
        if self.host.callback.swap(false, Ordering::AcqRel) {
            // SAFETY: a main-thread call on a live instance.
            unsafe {
                if let Some(cb) = (*self.plugin).on_main_thread {
                    cb(self.plugin);
                }
            }
        }
        self.host.restart.swap(false, Ordering::AcqRel)
    }
}

// ---------------------------------------------------------------------------
// The stages of a whole mixer
// ---------------------------------------------------------------------------

/// What a slot holds on the control thread's side.
enum Held {
    Live { handle: StageHandle, written: Written },
    /// Creating it failed; it passes audio through and is not tried again
    /// while the strip or bus exists.
    Failed,
}

/// The parameters last written to a stage.
#[derive(Clone, PartialEq)]
enum Written {
    Gate(GateParams),
    Comp(CompParams),
    Eq(EqParams),
    Limiter(LimiterParams),
}

impl Written {
    fn controls(&self) -> Vec<Control> {
        match self {
            Written::Gate(p) => gate_controls(p),
            Written::Comp(p) => comp_controls(p),
            Written::Eq(p) => eq_controls(p),
            Written::Limiter(p) => limiter_controls(p),
        }
    }
}

enum Source {
    /// Not loaded yet: it is loaded at the first mixer change.
    Unloaded(Option<PathBuf>),
    Loaded(Arc<Bundle>),
    /// Missing or unusable: every stage passes audio through.
    Unusable,
}

/// The mixing graph with LSP's plug-ins in its stage slots: the `AudioLink`
/// the control thread talks to (chapter 70 §2.5).
pub struct Processing {
    graph: Engine,
    source: Source,
    stages: BTreeMap<(TargetKey, usize), Held>,
    /// Plug-ins whose failure was logged already: once each per run.
    logged: [bool; 4],
    /// Stages are primed and go ahead of their strip ([`NO_PRIME_VAR`]
    /// turns it off).
    prime: bool,
}

/// Whether this process primes its stages, read once from the environment.
fn prime_from_env() -> bool {
    let value = std::env::var(NO_PRIME_VAR).ok();
    let driver = std::env::var(crate::persist::TEST_DRIVER_VAR).ok();
    let off = super::graph::test_switch_on(cfg!(debug_assertions), value.as_deref(), driver.as_deref());
    if off {
        log::warn!("{NO_PRIME_VAR}=1: the audio thread starts every plug-in instance and runs its first block itself (a test switch)");
    }
    !off
}

/// `Target` in a form that sorts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TargetKey {
    Strip(u32),
    Bus(BusId),
}

impl TargetKey {
    fn target(self) -> Target {
        match self {
            TargetKey::Strip(id) => Target::Strip(id),
            TargetKey::Bus(id) => Target::Bus(id),
        }
    }
}

impl Processing {
    /// `bundle` is the bundle's full path, or `None` where there is none.
    pub fn new(graph: Engine, bundle: Option<PathBuf>) -> Processing {
        Processing { graph, source: Source::Unloaded(bundle), stages: BTreeMap::new(), logged: [false; 4], prime: prime_from_env() }
    }

    /// With a bundle already loaded (tests share one between engines).
    pub fn with_bundle(graph: Engine, bundle: Arc<Bundle>) -> Processing {
        Processing { graph, source: Source::Loaded(bundle), stages: BTreeMap::new(), logged: [false; 4], prime: prime_from_env() }
    }

    /// Turns priming on or off, as [`NO_PRIME_VAR`] does for a whole
    /// process. It holds for stages made after the call.
    pub fn set_priming(&mut self, on: bool) {
        self.prime = on;
    }

    pub fn graph(&self) -> &Engine {
        &self.graph
    }

    /// The graph itself, for tests that put a stage of their own in a slot.
    #[doc(hidden)]
    pub fn graph_mut(&mut self) -> &mut Engine {
        &mut self.graph
    }

    /// The handle of a live stage, for tests and diagnostics.
    pub fn handle(&self, target: Target, slot: StageSlot) -> Option<&StageHandle> {
        let key = match target {
            Target::Strip(id) => TargetKey::Strip(id),
            Target::Bus(id) => TargetKey::Bus(id),
        };
        match self.stages.get(&(key, slot_number(slot)))? {
            Held::Live { handle, .. } => Some(handle),
            Held::Failed => None,
        }
    }

    fn bundle(&mut self) -> Option<Arc<Bundle>> {
        if let Source::Unloaded(path) = &self.source {
            self.source = match path {
                None => {
                    log::error!("no CLAP bundle: every strip and bus passes audio through unprocessed");
                    Source::Unusable
                }
                Some(path) => match Bundle::open(path) {
                    Ok(b) => {
                        log::info!("CLAP bundle {} loaded", path.display());
                        Source::Loaded(b)
                    }
                    Err(e) => {
                        log::error!("CLAP bundle: {e}; every strip and bus passes audio through unprocessed");
                        Source::Unusable
                    }
                },
            };
        }
        match &self.source {
            Source::Loaded(b) => Some(b.clone()),
            _ => None,
        }
    }

    /// Brings the stages in line with the mixer the graph is about to be
    /// given. A new strip's or bus's stages are made here, whole, before
    /// the graph hears of it, and the graph puts them into the plan that
    /// brings it.
    fn sync(&mut self, strips: &[StripState], buses: &[BusState]) {
        let mut wanted: Vec<(TargetKey, StageSlot, Written)> = Vec::new();
        for s in strips {
            let t = TargetKey::Strip(s.id);
            wanted.push((t, StageSlot::Gate, Written::Gate(s.gate)));
            wanted.push((t, StageSlot::Compressor, Written::Comp(s.comp)));
            wanted.push((t, StageSlot::Equaliser, Written::Eq(s.eq.clone())));
        }
        for b in buses {
            wanted.push((TargetKey::Bus(b.id), StageSlot::Limiter, Written::Limiter(b.limiter)));
        }
        // Stages of strips and buses that are gone leave with their channel;
        // the audio thread stops them when it takes the plan without it.
        self.stages.retain(|(t, n), _| wanted.iter().any(|(wt, ws, _)| wt == t && slot_number(*ws) == *n));
        let Some(bundle) = self.bundle() else { return };
        for (t, slot, params) in wanted {
            match self.stages.get_mut(&(t, slot_number(slot))) {
                Some(Held::Live { handle, written }) => {
                    if *written != params {
                        handle.write(&params.controls());
                        *written = params;
                    }
                }
                Some(Held::Failed) => {}
                None => {
                    let held = self.start_stage(&bundle, t, slot, params);
                    self.stages.insert((t, slot_number(slot)), held);
                }
            }
        }
    }

    /// A fresh instance with every key written and taken in, primed, and
    /// put into its slot: at once where the graph has the strip or bus, or
    /// else with the mixer change that brings it.
    fn start_stage(&mut self, bundle: &Arc<Bundle>, t: TargetKey, slot: StageSlot, params: Written) -> Held {
        match bundle.stage(slot) {
            Ok((mut stage, mut handle)) => {
                handle.write(&params.controls());
                if self.graph.block_times() {
                    stage.time_first();
                }
                let placed = if self.prime {
                    stage.prime();
                    match self.graph.stage_ahead(t.target(), slot, Box::new(stage)) {
                        Ok(()) => true,
                        Err(stage) => self.graph.set_stage(t.target(), slot, Some(stage)),
                    }
                } else {
                    self.graph.set_stage(t.target(), slot, Some(Box::new(stage)))
                };
                if placed {
                    Held::Live { handle, written: params }
                } else {
                    log::warn!("{t:?} has no {slot:?} slot");
                    Held::Failed
                }
            }
            Err(e) => {
                let n = slot_number(slot);
                if !self.logged[n] {
                    self.logged[n] = true;
                    log::error!("plug-in {}: {e}; that stage passes audio through", plugin_id(slot));
                }
                Held::Failed
            }
        }
    }

    /// The audio thread was started again after it died. Its channels and
    /// stages came back, but a stage swap still queued for the dead thread
    /// was lost with its queue, so a slot may hold another stage than the
    /// one its handle writes to. Every live stage is put in afresh with the
    /// values last written.
    fn restage(&mut self) {
        let live: Vec<(TargetKey, StageSlot, Written)> = self
            .stages
            .iter()
            .filter_map(|((t, n), held)| match held {
                Held::Live { written, .. } => Some((*t, ALL_SLOTS[*n], written.clone())),
                Held::Failed => None,
            })
            .collect();
        let Some(bundle) = self.bundle() else { return };
        log::warn!("the audio thread was started again: its {} plug-in stages are put in afresh", live.len());
        for (t, slot, params) in live {
            let held = self.start_stage(&bundle, t, slot, params);
            self.stages.insert((t, slot_number(slot)), held);
        }
    }

    /// Answers the plug-ins' requests: callbacks at once; a restart as
    /// CLAP means it (chapter 70 §2.5): the stage leaves its slot, which
    /// passes audio through meanwhile, the audio thread stops it, and once
    /// it is back on this thread the same instance is deactivated, activated
    /// and put back with its parameters. A fresh instance instead would ask
    /// again, and again (LSP's limiter does, every time).
    fn service(&mut self) {
        let mut failed = Vec::new();
        let prime = self.prime;
        for ((t, n), held) in self.stages.iter_mut() {
            let Held::Live { handle, .. } = held else { continue };
            let slot = ALL_SLOTS[*n];
            if let Some((start, block, on_audio_thread)) = handle.first_times() {
                log::info!(
                    "block times: plug-in {} on {t:?} was started in {start:.3} ms and ran its first block in {block:.3} ms, {}",
                    plugin_id(slot),
                    if on_audio_thread { "on the audio thread" } else { "ahead, on the control thread" }
                );
            }
            if handle.restarting {
                match handle.finish_restart(prime) {
                    None => {}
                    Some(Ok(stage)) => {
                        if !self.graph.set_stage(t.target(), slot, Some(Box::new(stage))) {
                            failed.push((*t, *n));
                        }
                    }
                    Some(Err(e)) => {
                        log::error!("plug-in {} on {t:?}: the restart failed ({e}); that stage passes audio through", plugin_id(slot));
                        failed.push((*t, *n));
                    }
                }
            } else if handle.service() {
                log::info!("plug-in {} on {t:?} asked to restart", plugin_id(slot));
                handle.begin_restart();
                if !self.graph.set_stage(t.target(), slot, None) {
                    failed.push((*t, *n));
                }
            }
        }
        for key in failed {
            self.stages.insert(key, Held::Failed);
        }
    }
}

impl AudioLink for Processing {
    fn send(&mut self, change: AudioChange) {
        match change {
            AudioChange::Mixer { strips, buses } if self.prime => {
                self.sync(&strips, &buses);
                self.graph.send(AudioChange::Mixer { strips, buses });
            }
            AudioChange::Mixer { strips, buses } => {
                // As it was before priming: the graph has the strip first,
                // and its stages follow as swaps.
                self.graph.send(AudioChange::Mixer { strips: strips.clone(), buses: buses.clone() });
                self.sync(&strips, &buses);
            }
            AudioChange::Stop => {
                self.graph.send(AudioChange::Stop);
                self.stages.clear();
            }
            other => self.graph.send(other),
        }
    }

    fn drain_meters(&mut self) -> (Vec<Levels>, Vec<Levels>) {
        self.graph.drain_meters()
    }

    fn stream_open(&self, target: Target) -> Option<bool> {
        self.graph.stream_open(target)
    }

    fn stall_once(&mut self, ticks: i64) {
        self.graph.probe().stall(ticks);
    }

    fn housekeeping(&mut self) {
        self.service();
        let was_dead = self.graph.probe().ended();
        self.graph.housekeeping();
        if was_dead && !self.graph.probe().ended() {
            self.restage();
        }
    }
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

fn c_text(chars: &[c_char]) -> String {
    let bytes: Vec<u8> = chars.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

unsafe fn c_str(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}
