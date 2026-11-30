//! An in-process stand-in for the CLAP bundle (chapter 70 §2.9's way of
//! testing above a seam), so the host's rules can be checked without LSP:
//! the symbol table, parameter events, the threads of each call, restarts.
//!
//! Each of the four plug-ins has the ids of `clap::plugin_id`, every symbol
//! the engine writes plus a few it leaves alone, and a processing rule
//! simple enough to measure:
//!
//! - gate: × `gt` while enabled;
//! - compressor: × `mk` while enabled;
//! - equaliser: × `g_0` while enabled and slot 0 is not off;
//! - limiter: clipped to ± `th` while enabled.
//!
//! What runs on the audio thread records into atomics only, so the tests'
//! counting allocator still holds.

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use clap_sys::events::{clap_event_param_value, CLAP_EVENT_PARAM_VALUE};
use clap_sys::ext::audio_ports::{clap_audio_port_info, clap_plugin_audio_ports, CLAP_EXT_AUDIO_PORTS, CLAP_PORT_STEREO};
use clap_sys::ext::params::{clap_param_info, clap_plugin_params, CLAP_EXT_PARAMS};
use clap_sys::ext::thread_check::{clap_host_thread_check, CLAP_EXT_THREAD_CHECK};
use clap_sys::factory::plugin_factory::clap_plugin_factory;
use clap_sys::host::clap_host;
use clap_sys::id::clap_id;
use clap_sys::plugin::{clap_plugin, clap_plugin_descriptor};
use clap_sys::process::{clap_process, clap_process_status, CLAP_PROCESS_CONTINUE};
use clap_sys::version::CLAP_VERSION;

use super::clap::{param_id, plugin_id, written_symbols, Bundle, ClapError, Encoding};
use super::graph::StageSlot;
use super::rt;

const SLOTS: [StageSlot; 4] = [StageSlot::Gate, StageSlot::Compressor, StageSlot::Equaliser, StageSlot::Limiter];

/// One parameter of a fake plug-in, in the encoding LSP's CLAP build uses
/// (`clap::Encoding`): ids hashed from the port name, gains in dB, times
/// and frequencies normalised, `enabled` as `bypass`.
#[derive(Debug, Clone)]
struct Def {
    symbol: String,
    id: clap_id,
    encoding: Encoding,
    min: f64,
    max: f64,
    default: f64,
    read_only: bool,
}

fn range(e: Encoding) -> (f64, f64) {
    match e {
        Encoding::Db => (-96.0, 60.0),
        Encoding::Plain => (0.0, 11.0),
        _ => (0.0, 1.0),
    }
}

fn def(slot: StageSlot, symbol: &str, plain_default: f64) -> Def {
    let encoding = Encoding::of(slot, symbol).unwrap_or(Encoding::Db);
    let (min, max) = range(encoding);
    Def {
        symbol: symbol.into(),
        id: param_id(symbol),
        encoding,
        min,
        max,
        default: encoding.to_clap(plain_default),
        read_only: false,
    }
}

/// The parameters of `slot`'s fake, with chapter 40 §2.3's defaults where
/// it gives them.
fn defs(slot: StageSlot) -> Vec<Def> {
    let mut out: Vec<Def> = written_symbols(slot)
        .iter()
        .map(|s| {
            let plain = match (slot, s.as_str()) {
                (_, "enabled") => 1.0,
                (StageSlot::Gate, "gt") => 0.0631,
                (StageSlot::Limiter, "th") => 1.0,
                (StageSlot::Limiter, "rt") => 5.0,
                (StageSlot::Limiter, "boost" | "alr") => 1.0,
                (StageSlot::Compressor, "mk") => 1.0,
                (StageSlot::Compressor, "cr") => 4.0,
                (StageSlot::Equaliser, g) if g.starts_with("g_") => 1.0,
                (StageSlot::Equaliser, f) if f.starts_with("f_") => 1000.0,
                _ => 0.0,
            };
            def(slot, s, plain)
        })
        .collect();
    // Ports the engine leaves at their defaults: gains, so in dB.
    let extra = match slot {
        StageSlot::Gate => ("gr", 0.0631),
        StageSlot::Compressor => ("kn", 0.50118),
        StageSlot::Equaliser => ("g_in", 1.0),
        StageSlot::Limiter => ("knee", 1.0),
    };
    out.push(def(slot, extra.0, extra.1));
    // Something only a plug-in has: an output meter, read-only.
    let mut meter = def(slot, "meter_out", 0.0);
    meter.read_only = true;
    out.push(meter);
    out
}

/// What one fake instance saw on the audio thread.
#[derive(Debug, Default)]
pub struct InstanceStats {
    pub blocks: AtomicU64,
    /// Parameter events received, in all.
    pub events: AtomicU64,
    /// Blocks that carried at least one event.
    pub blocks_with_events: AtomicU64,
    pub started_on_audio_thread: AtomicU32,
    pub started_elsewhere: AtomicU32,
    pub stopped_on_audio_thread: AtomicU32,
    pub stopped_elsewhere: AtomicU32,
    /// Starts, and first blocks after an activation, that the engine's own
    /// audio thread ran inside one of its blocks. They are a plug-in's
    /// expensive moments, and belong to the control thread (as the
    /// instance's audio thread) before the stage is handed over.
    pub started_in_a_block: AtomicU32,
    pub first_blocks_in_a_block: AtomicU32,
    /// Blocks run before the engine's audio thread had the instance.
    pub blocks_ahead: AtomicU64,
    /// `process` called from a thread the host does not call its audio
    /// thread.
    pub processed_elsewhere: AtomicU32,
    /// Lifecycle calls (create to destroy) made off the host's main thread.
    pub lifecycle_elsewhere: AtomicU32,
    pub destroyed: AtomicBool,
    pub main_thread_callbacks: AtomicU32,
    pub activations: AtomicU32,
    pub deactivations: AtomicU32,
    /// `activate` while active, or `deactivate` while inactive or processing.
    pub lifecycle_out_of_order: AtomicU32,
    active: AtomicBool,
    processing: AtomicBool,
}

/// What the tests script and read.
#[derive(Default)]
struct Shared {
    /// A symbol left out of a plug-in's parameters.
    missing: Mutex<Option<(StageSlot, String)>>,
    /// A plug-in whose creation fails.
    refused: Mutex<Option<StageSlot>>,
    /// A parameter given another CLAP range, as another LSP build might.
    ranged: Mutex<Option<(StageSlot, String, f64, f64)>>,
    /// Every instance made, oldest first.
    instances: Mutex<Vec<(StageSlot, Arc<InstanceStats>, usize)>>,
    /// Called at each start and each first block after an activation.
    first_work: Mutex<Option<FirstWork>>,
}

type FirstWork = Arc<dyn Fn() + Send + Sync>;

#[repr(C)]
struct Factory {
    clap: clap_plugin_factory,
    shared: Arc<Shared>,
    descriptors: Vec<clap_plugin_descriptor>,
    _ids: Vec<CString>,
}

/// The fake bundle.
pub struct FakeClap {
    factory: Box<Factory>,
}

// SAFETY: the factory's pointers are to its own strings, never changed.
unsafe impl Send for FakeClap {}
unsafe impl Sync for FakeClap {}

impl Default for FakeClap {
    fn default() -> Self {
        Self::new()
    }
}

const FAKE_NAME: &CStr = c"fake";

impl FakeClap {
    pub fn new() -> FakeClap {
        let ids: Vec<CString> = SLOTS.iter().map(|s| CString::new(plugin_id(*s)).unwrap()).collect();
        let descriptors = ids
            .iter()
            .map(|id| clap_plugin_descriptor {
                clap_version: CLAP_VERSION,
                id: id.as_ptr(),
                name: FAKE_NAME.as_ptr(),
                vendor: FAKE_NAME.as_ptr(),
                url: FAKE_NAME.as_ptr(),
                manual_url: FAKE_NAME.as_ptr(),
                support_url: FAKE_NAME.as_ptr(),
                version: FAKE_NAME.as_ptr(),
                description: FAKE_NAME.as_ptr(),
                features: ptr::null(),
            })
            .collect();
        FakeClap {
            factory: Box::new(Factory {
                clap: clap_plugin_factory {
                    get_plugin_count: Some(factory_count),
                    get_plugin_descriptor: Some(factory_descriptor),
                    create_plugin: Some(factory_create),
                },
                shared: Arc::new(Shared::default()),
                descriptors,
                _ids: ids,
            }),
        }
    }

    /// The bundle the host sees. The fake must outlive it.
    pub fn bundle(&self) -> Result<Arc<Bundle>, ClapError> {
        // SAFETY: the factory lives as long as `self`, which the caller
        // keeps longer than the bundle.
        unsafe { Bundle::from_factory(&self.factory.clap, Path::new("/fake/lsp-plugins.clap")) }
    }

    /// Leaves `symbol` out of `slot`'s parameters from the next instance on.
    pub fn leave_out(&self, slot: StageSlot, symbol: &str) {
        *self.factory.shared.missing.lock().unwrap() = Some((slot, symbol.into()));
    }

    /// Gives `symbol` of `slot` the CLAP range `min … max` from the next
    /// instance on.
    pub fn change_range(&self, slot: StageSlot, symbol: &str, min: f64, max: f64) {
        *self.factory.shared.ranged.lock().unwrap() = Some((slot, symbol.into(), min, max));
    }

    /// Makes creating `slot`'s plug-in fail.
    pub fn refuse(&self, slot: StageSlot) {
        *self.factory.shared.refused.lock().unwrap() = Some(slot);
    }

    /// From the next instance on, `work` is called where a plug-in does
    /// what it does once: in its start and in its first block after an
    /// activation, on whichever thread makes the call. A test has it stand
    /// for work that takes time.
    pub fn first_work(&self, work: impl Fn() + Send + Sync + 'static) {
        *self.factory.shared.first_work.lock().unwrap() = Some(Arc::new(work));
    }

    /// The stats of every instance of `slot` made so far, oldest first.
    pub fn instances(&self, slot: StageSlot) -> Vec<Arc<InstanceStats>> {
        let all = self.factory.shared.instances.lock().unwrap();
        all.iter().filter(|(s, _, _)| *s == slot).map(|(_, st, _)| st.clone()).collect()
    }

    /// The newest live instance of `slot` asks the host to restart it.
    pub fn ask_restart(&self, slot: StageSlot) {
        self.with_newest(slot, |host| unsafe {
            if let Some(f) = (*host).request_restart {
                f(host)
            }
        });
    }

    /// The newest live instance of `slot` asks for a main-thread callback.
    pub fn ask_callback(&self, slot: StageSlot) {
        self.with_newest(slot, |host| unsafe {
            if let Some(f) = (*host).request_callback {
                f(host)
            }
        });
    }

    fn with_newest(&self, slot: StageSlot, f: impl FnOnce(*const clap_host)) {
        let all = self.factory.shared.instances.lock().unwrap();
        let newest = all.iter().rev().find(|(s, st, _)| *s == slot && !st.destroyed.load(Ordering::Acquire));
        if let Some((_, _, host)) = newest {
            f(*host as *const clap_host);
        }
    }
}

unsafe extern "C" fn factory_count(f: *const clap_plugin_factory) -> u32 {
    (&*(f as *const Factory)).descriptors.len() as u32
}

unsafe extern "C" fn factory_descriptor(f: *const clap_plugin_factory, index: u32) -> *const clap_plugin_descriptor {
    match (&*(f as *const Factory)).descriptors.get(index as usize) {
        Some(d) => d,
        None => ptr::null(),
    }
}

unsafe extern "C" fn factory_create(
    f: *const clap_plugin_factory,
    host: *const clap_host,
    id: *const c_char,
) -> *const clap_plugin {
    let factory = &*(f as *const Factory);
    let id = CStr::from_ptr(id).to_string_lossy();
    let Some(at) = SLOTS.iter().position(|s| plugin_id(*s) == id) else { return ptr::null() };
    let slot = SLOTS[at];
    if *factory.shared.refused.lock().unwrap() == Some(slot) {
        return ptr::null();
    }
    let mut params = defs(slot);
    if let Some((s, symbol)) = factory.shared.missing.lock().unwrap().as_ref() {
        if *s == slot {
            params.retain(|d| &d.symbol != symbol);
        }
    }
    if let Some((s, symbol, min, max)) = factory.shared.ranged.lock().unwrap().as_ref() {
        for d in params.iter_mut().filter(|d| *s == slot && &d.symbol == symbol) {
            d.min = *min;
            d.max = *max;
            d.default = d.default.clamp(*min, *max);
        }
    }
    let values = params.iter().map(|d| d.default).collect();
    let stats = Arc::new(InstanceStats::default());
    factory.shared.instances.lock().unwrap().push((slot, stats.clone(), host as usize));
    let names = params.iter().map(|d| CString::new(d.symbol.clone()).unwrap()).collect();
    let mut plugin = Box::new(Instance {
        clap: clap_plugin {
            desc: &factory.descriptors[at],
            plugin_data: ptr::null_mut(),
            init: Some(plugin_init),
            destroy: Some(plugin_destroy),
            activate: Some(plugin_activate),
            deactivate: Some(plugin_deactivate),
            start_processing: Some(plugin_start),
            stop_processing: Some(plugin_stop),
            reset: Some(plugin_reset),
            process: Some(plugin_process),
            get_extension: Some(plugin_extension),
            on_main_thread: Some(plugin_on_main_thread),
        },
        host,
        slot,
        params,
        _names: names,
        values,
        stats,
        first_work: factory.shared.first_work.lock().unwrap().clone(),
        fresh: false,
    });
    check_main(&plugin);
    plugin.clap.plugin_data = &mut *plugin as *mut Instance as *mut c_void;
    &Box::leak(plugin).clap
}

#[repr(C)]
struct Instance {
    clap: clap_plugin,
    host: *const clap_host,
    slot: StageSlot,
    params: Vec<Def>,
    _names: Vec<CString>,
    values: Vec<f64>,
    stats: Arc<InstanceStats>,
    first_work: Option<FirstWork>,
    /// Activated, and no block run since.
    fresh: bool,
}

impl Instance {
    unsafe fn from<'a>(p: *const clap_plugin) -> &'a mut Instance {
        &mut *((*p).plugin_data as *mut Instance)
    }

    /// A port's value in plain terms.
    fn value(&self, symbol: &str) -> f64 {
        self.params.iter().position(|d| d.symbol == symbol).map_or(0.0, |i| self.params[i].encoding.from_clap(self.values[i]))
    }

    unsafe fn thread_check(&self) -> Option<&clap_host_thread_check> {
        let get = (*self.host).get_extension?;
        (get(self.host, CLAP_EXT_THREAD_CHECK.as_ptr()) as *const clap_host_thread_check).as_ref()
    }

    fn on_main(&self) -> bool {
        // SAFETY: the host outlives its instances.
        unsafe { self.thread_check().and_then(|t| t.is_main_thread).is_some_and(|f| f(self.host)) }
    }

    fn on_audio(&self) -> bool {
        // SAFETY: as above.
        unsafe { self.thread_check().and_then(|t| t.is_audio_thread).is_some_and(|f| f(self.host)) }
    }
}

fn check_main(i: &Instance) {
    if !i.on_main() {
        i.stats.lifecycle_elsewhere.fetch_add(1, Ordering::Relaxed);
    }
}

unsafe extern "C" fn plugin_init(p: *const clap_plugin) -> bool {
    check_main(Instance::from(p));
    true
}

unsafe extern "C" fn plugin_destroy(p: *const clap_plugin) {
    let i = Instance::from(p);
    check_main(i);
    i.stats.destroyed.store(true, Ordering::Release);
    drop(Box::from_raw(i as *mut Instance));
}

unsafe extern "C" fn plugin_activate(p: *const clap_plugin, rate: f64, _min: u32, max: u32) -> bool {
    let i = Instance::from(p);
    check_main(i);
    i.stats.activations.fetch_add(1, Ordering::Relaxed);
    i.fresh = true;
    if i.stats.active.swap(true, Ordering::AcqRel) {
        i.stats.lifecycle_out_of_order.fetch_add(1, Ordering::Relaxed);
    }
    rate == 48_000.0 && max == 480
}

unsafe extern "C" fn plugin_deactivate(p: *const clap_plugin) {
    let i = Instance::from(p);
    check_main(i);
    i.stats.deactivations.fetch_add(1, Ordering::Relaxed);
    if !i.stats.active.swap(false, Ordering::AcqRel) || i.stats.processing.load(Ordering::Acquire) {
        i.stats.lifecycle_out_of_order.fetch_add(1, Ordering::Relaxed);
    }
}

unsafe extern "C" fn plugin_start(p: *const clap_plugin) -> bool {
    let i = Instance::from(p);
    let counter = if i.on_audio() { &i.stats.started_on_audio_thread } else { &i.stats.started_elsewhere };
    counter.fetch_add(1, Ordering::Relaxed);
    if !i.stats.active.load(Ordering::Acquire) || i.stats.processing.swap(true, Ordering::AcqRel) {
        i.stats.lifecycle_out_of_order.fetch_add(1, Ordering::Relaxed);
    }
    if rt::on_realtime_thread() {
        i.stats.started_in_a_block.fetch_add(1, Ordering::Relaxed);
    }
    if let Some(work) = &i.first_work {
        work();
    }
    true
}

unsafe extern "C" fn plugin_stop(p: *const clap_plugin) {
    let i = Instance::from(p);
    let counter = if i.on_audio() { &i.stats.stopped_on_audio_thread } else { &i.stats.stopped_elsewhere };
    counter.fetch_add(1, Ordering::Relaxed);
    if !i.stats.processing.swap(false, Ordering::AcqRel) {
        i.stats.lifecycle_out_of_order.fetch_add(1, Ordering::Relaxed);
    }
}

unsafe extern "C" fn plugin_reset(_p: *const clap_plugin) {}

unsafe extern "C" fn plugin_on_main_thread(p: *const clap_plugin) {
    let i = Instance::from(p);
    if i.on_main() {
        i.stats.main_thread_callbacks.fetch_add(1, Ordering::Relaxed);
    }
}

unsafe extern "C" fn plugin_process(p: *const clap_plugin, process: *const clap_process) -> clap_process_status {
    let i = Instance::from(p);
    let pr = &*process;
    if !i.on_audio() {
        i.stats.processed_elsewhere.fetch_add(1, Ordering::Relaxed);
    }
    let in_a_block = rt::on_realtime_thread();
    if !in_a_block {
        i.stats.blocks_ahead.fetch_add(1, Ordering::Relaxed);
    }
    if std::mem::take(&mut i.fresh) {
        if in_a_block {
            i.stats.first_blocks_in_a_block.fetch_add(1, Ordering::Relaxed);
        }
        if let Some(work) = &i.first_work {
            work();
        }
    }
    let events = &*pr.in_events;
    let count = events.size.map_or(0, |f| f(events));
    for n in 0..count {
        let header = events.get.map_or(ptr::null(), |f| f(events, n));
        let Some(h) = header.as_ref() else { continue };
        if h.type_ != CLAP_EVENT_PARAM_VALUE {
            continue;
        }
        let e = &*(header as *const clap_event_param_value);
        if let Some(at) = param_index(i, e.param_id) {
            i.values[at] = e.value;
        }
    }
    i.stats.events.fetch_add(u64::from(count), Ordering::Relaxed);
    if count > 0 {
        i.stats.blocks_with_events.fetch_add(1, Ordering::Relaxed);
    }
    i.stats.blocks.fetch_add(1, Ordering::Relaxed);

    let on = i.value("enabled") >= 0.5;
    let frames = pr.frames_count as usize;
    let input = &*pr.audio_inputs;
    let output = &*pr.audio_outputs;
    for ch in 0..2 {
        let from = std::slice::from_raw_parts(*input.data32.add(ch), frames);
        let to = std::slice::from_raw_parts_mut(*output.data32.add(ch), frames);
        for (o, s) in to.iter_mut().zip(from) {
            *o = match i.slot {
                _ if !on => *s,
                StageSlot::Gate => *s * i.value("gt") as f32,
                StageSlot::Compressor => *s * i.value("mk") as f32,
                StageSlot::Equaliser if i.value("ft_0") != 0.0 => *s * i.value("g_0") as f32,
                StageSlot::Equaliser => *s,
                StageSlot::Limiter => {
                    let th = i.value("th") as f32;
                    s.clamp(-th, th)
                }
            };
        }
    }
    CLAP_PROCESS_CONTINUE
}

fn param_index(i: &Instance, id: clap_id) -> Option<usize> {
    i.params.iter().position(|d| d.id == id)
}

static PARAMS: clap_plugin_params = clap_plugin_params {
    count: Some(params_count),
    get_info: Some(params_info),
    get_value: Some(params_value),
    value_to_text: None,
    text_to_value: None,
    flush: None,
};

static PORTS: clap_plugin_audio_ports = clap_plugin_audio_ports { count: Some(ports_count), get: Some(ports_get) };

unsafe extern "C" fn plugin_extension(_p: *const clap_plugin, id: *const c_char) -> *const c_void {
    let id = CStr::from_ptr(id);
    if id == CLAP_EXT_PARAMS {
        &PARAMS as *const _ as *const c_void
    } else if id == CLAP_EXT_AUDIO_PORTS {
        &PORTS as *const _ as *const c_void
    } else {
        ptr::null()
    }
}

unsafe extern "C" fn params_count(p: *const clap_plugin) -> u32 {
    Instance::from(p).params.len() as u32
}

unsafe extern "C" fn params_info(p: *const clap_plugin, index: u32, out: *mut clap_param_info) -> bool {
    let i = Instance::from(p);
    let Some(d) = i.params.get(index as usize) else { return false };
    let mut info: clap_param_info = std::mem::zeroed();
    info.id = d.id;
    if d.read_only {
        info.flags = clap_sys::ext::params::CLAP_PARAM_IS_READONLY;
    }
    for (to, from) in info.name.iter_mut().zip(d.symbol.bytes()) {
        *to = from as c_char;
    }
    info.min_value = d.min;
    info.max_value = d.max;
    info.default_value = d.default;
    *out = info;
    true
}

unsafe extern "C" fn params_value(p: *const clap_plugin, id: clap_id, out: *mut f64) -> bool {
    let i = Instance::from(p);
    match param_index(i, id) {
        Some(at) => {
            *out = i.values[at];
            true
        }
        None => false,
    }
}

unsafe extern "C" fn ports_count(_p: *const clap_plugin, _input: bool) -> u32 {
    1
}

unsafe extern "C" fn ports_get(_p: *const clap_plugin, index: u32, _input: bool, out: *mut clap_audio_port_info) -> bool {
    if index != 0 {
        return false;
    }
    let mut info: clap_audio_port_info = std::mem::zeroed();
    info.channel_count = 2;
    info.port_type = CLAP_PORT_STEREO.as_ptr();
    *out = info;
    true
}
