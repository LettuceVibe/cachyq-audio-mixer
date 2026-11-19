//! In-process fakes of the five seams (chapter 70 §2.9), for the tests.
//!
//! One [`FakeSystem`] holds a small simulated Windows: the driver and its
//! endpoints, the endpoint list with its defaults, the program sessions, the
//! policy interface and what the audio thread was told. The seams handed to
//! the engine and the handle the test keeps all look at the same state, so a
//! test can script the outside world and read back every call in order.
//!
//! The fake driver keeps the contract: endpoints get real memory with the
//! contract crate's layout, and the fake also plays the Windows audio
//! engine's side of an endpoint (opening a stream, filling render packets,
//! reading capture packets). Nothing advances by itself.

use std::alloc::{self, Layout};
use std::collections::{BTreeMap, BTreeSet};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use cachyq_protocol::Levels;
use cachyq_vad_contract::{
    BlockLayout, ControlBlock, CreateIn, CreateOut, EndpointKind, HelloIn, HelloOut, SampleFormat, StatusOut,
    CONTRACT_VERSION, MIN_ENDPOINTS, PAGE, PERIOD_FRAMES,
};

use super::seams::{
    AudioChange, AudioLink, BlockClock, DeviceEvent, DriverError, DriverPort, Endpoint, Flow, HardwareAudio, Mapping,
    Notify, OpenError, PolicyError, PolicyPort, Role, Seams, Session, SessionSource,
};

/// The fake performance counter's frequency.
pub const FAKE_QPC_HZ: i64 = 10_000_000;

/// One call the engine made on the driver, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriverCall {
    Open,
    Hello { version: u32 },
    Create { kind: EndpointKind, key: String, name: String },
    Map(u32),
    Remove(u32),
    RemoveAll,
    Status(u32),
    Close,
}

/// How the policy interface behaves.
#[derive(Debug, Clone)]
pub enum PolicyScript {
    /// Detection succeeds and every call works.
    Works,
    /// Detection fails: no identity answers.
    Missing,
    /// Detection succeeds; calls fail from the `n`-th on (0-based).
    FailsFrom(usize),
    /// Detection succeeds; calls panic from the `n`-th on (a fault).
    FaultsFrom(usize),
}

/// What a test reads back about one driver endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeEndpoint {
    pub number: u32,
    pub kind: EndpointKind,
    pub key: String,
    pub name: String,
    pub mapped: bool,
    pub removed: bool,
}

/// A block of zeroed, page-aligned memory standing in for the driver's.
struct Block {
    ptr: NonNull<u8>,
    layout: Layout,
}

impl Block {
    fn new(len: usize) -> Block {
        let layout = Layout::from_size_align(len, PAGE).expect("a page-aligned layout");
        // SAFETY: the layout has a non-zero size.
        let raw = unsafe { alloc::alloc_zeroed(layout) };
        let ptr = NonNull::new(raw).unwrap_or_else(|| alloc::handle_alloc_error(layout));
        Block { ptr, layout }
    }

    fn control(&self) -> &ControlBlock {
        // SAFETY: the block starts with a zeroed control block, page-aligned,
        // and lives as long as `self`; its fields are atomics.
        unsafe { &*(self.ptr.as_ptr() as *const ControlBlock) }
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: allocated in `new` with this layout.
        unsafe { alloc::dealloc(self.ptr.as_ptr(), self.layout) }
    }
}

// SAFETY: the memory is shared on purpose, as the real driver's is.
unsafe impl Send for Block {}
unsafe impl Sync for Block {}

struct DriverEndpoint {
    kind: EndpointKind,
    key: String,
    name: String,
    block: Arc<Block>,
    mapped: bool,
    removed: bool,
}

#[derive(Default)]
struct World {
    // ---- the driver ----
    calls: Vec<DriverCall>,
    open_error: Option<OpenError>,
    in_use_until: Option<Instant>,
    hello_version: Option<u32>,
    max_endpoints: Option<u32>,
    copying: bool,
    refuse_keys: BTreeSet<String>,
    handle_open: bool,
    hello_done: bool,
    epoch: i64,
    endpoints: BTreeMap<u32, DriverEndpoint>,
    next_number: u32,
    /// Endpoints Windows has not listed yet (by key), for settling tests.
    unlisted: BTreeSet<String>,
    hold_listing: bool,
    // ---- hardware ----
    hardware: Vec<Endpoint>,
    defaults: BTreeMap<(Flow, Role), String>,
    notify: Option<Notify>,
    // ---- sessions ----
    sessions: Vec<Session>,
    volumes: BTreeMap<u64, f32>,
    volume_writes: Vec<(u64, f32)>,
    peaks: BTreeMap<u64, [f32; 2]>,
    /// Sessions that follow the default render device (console role).
    followers: BTreeSet<u64>,
    own_pid: u32,
    // ---- policy ----
    policy: Option<PolicyScript>,
    routing: bool,
    policy_calls: usize,
    default_writes: Vec<(String, Role)>,
    build: u32,
    // ---- the audio thread ----
    audio: Vec<AudioChange>,
    meter_sizes: (usize, usize),
}

/// The simulated system. Clone it freely: every clone sees the same state.
#[derive(Clone)]
pub struct FakeSystem {
    world: Arc<Mutex<World>>,
    clock: Arc<AtomicI64>,
}

impl Default for FakeSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeSystem {
    pub fn new() -> Self {
        let world = World { own_pid: 4242, build: 26100, ..World::default() };
        FakeSystem { world: Arc::new(Mutex::new(world)), clock: Arc::new(AtomicI64::new(1_000_000)) }
    }

    fn w(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn notify(&self, ev: DeviceEvent) {
        let n = self.w().notify.clone();
        if let Some(n) = n {
            n(ev);
        }
    }

    /// The seams for one engine, configured with `config_dir`.
    pub fn seams(&self, config_dir: impl Into<std::path::PathBuf>) -> Seams {
        Seams {
            driver: Box::new(FakeDriver(self.clone())),
            clock: Box::new(FakeClock(self.clock.clone())),
            hardware: Box::new(FakeHardware(self.clone())),
            sessions: Box::new(FakeSessions(self.clone())),
            policy: Box::new(FakePolicy(self.clone())),
            audio: Box::new(FakeAudio(self.clone())),
            config_dir: config_dir.into(),
            no_policy: false,
            timing: super::Timing::default(),
        }
    }

    // ---- scripting the driver ----------------------------------------------

    /// Every open fails with `e` until cleared with `None`.
    pub fn refuse_open(&self, e: Option<OpenError>) {
        self.w().open_error = e;
    }

    /// Opens fail as "in use" for `d` from now.
    pub fn in_use_for(&self, d: Duration) {
        self.w().in_use_until = Some(Instant::now() + d);
    }

    /// Hello answers with this contract version.
    pub fn answer_version(&self, v: u32) {
        self.w().hello_version = Some(v);
    }

    pub fn set_max_endpoints(&self, n: u32) {
        self.w().max_endpoints = Some(n);
    }

    /// Creating an endpoint with this key is refused.
    pub fn refuse_key(&self, key: &str) {
        self.w().refuse_keys.insert(key.to_owned());
    }

    /// While on, created endpoints are not listed by "Windows" until
    /// `release_listing` is called.
    pub fn hold_listing(&self, on: bool) {
        let mut w = self.w();
        w.hold_listing = on;
        if !on {
            w.unlisted.clear();
        }
        drop(w);
        if !on {
            self.notify(DeviceEvent::ListChanged);
        }
    }

    pub fn calls(&self) -> Vec<DriverCall> {
        self.w().calls.clone()
    }

    pub fn handle_open(&self) -> bool {
        self.w().handle_open
    }

    /// Every endpoint the driver holds or held on the current handle.
    pub fn driver_endpoints(&self) -> Vec<FakeEndpoint> {
        self.w()
            .endpoints
            .iter()
            .map(|(n, e)| FakeEndpoint {
                number: *n,
                kind: e.kind,
                key: e.key.clone(),
                name: e.name.clone(),
                mapped: e.mapped,
                removed: e.removed,
            })
            .collect()
    }

    /// The live endpoints, by key.
    pub fn live_keys(&self) -> Vec<String> {
        self.w().endpoints.values().filter(|e| !e.removed).map(|e| e.key.clone()).collect()
    }

    /// The endpoint id "Windows" gives an endpoint of the driver: the same
    /// for the same key every time (the hoped-for answer to UNKNOWN 7).
    pub fn endpoint_id_of(key: &str) -> String {
        format!("{{fake-vad}}.{key}")
    }

    // ---- the Windows audio engine's side of an endpoint ---------------------

    fn block_of(&self, key: &str) -> Option<Arc<Block>> {
        self.w().endpoints.values().find(|e| e.key == key && !e.removed).map(|e| e.block.clone())
    }

    /// A program opens a stream on the endpoint: the running flag turns on
    /// with two packets of one period.
    pub fn start_stream(&self, key: &str) -> bool {
        let Some(b) = self.block_of(key) else { return false };
        let c = b.control();
        c.packet_count.store(2, Ordering::Release);
        c.packet_frames.store(PERIOD_FRAMES, Ordering::Release);
        c.streams_opened.fetch_add(1, Ordering::AcqRel);
        c.running.store(1, Ordering::Release);
        true
    }

    pub fn stop_stream(&self, key: &str) {
        if let Some(b) = self.block_of(key) {
            b.control().running.store(0, Ordering::Release);
        }
    }

    /// Writes interleaved samples into render packet `i`, as a program
    /// playing into the endpoint does.
    pub fn fill_packet(&self, key: &str, i: usize, samples: &[f32]) -> bool {
        let Some(b) = self.block_of(key) else { return false };
        let l = BlockLayout::new(b.control().copying.load(Ordering::Acquire) != 0);
        let n = samples.len().min(l.packet_bytes / 4);
        // SAFETY: packet `i` lies inside the block (layout), and f32 has no
        // invalid bit patterns.
        unsafe {
            let dst = b.ptr.as_ptr().add(l.packet(i)) as *mut f32;
            std::ptr::copy_nonoverlapping(samples.as_ptr(), dst, n);
        }
        true
    }

    /// Reads capture packet `i`, as a program recording from the endpoint.
    pub fn read_packet(&self, key: &str, i: usize) -> Option<Vec<f32>> {
        let b = self.block_of(key)?;
        let l = BlockLayout::new(b.control().copying.load(Ordering::Acquire) != 0);
        let mut out = vec![0f32; l.packet_bytes / 4];
        // SAFETY: as in `fill_packet`.
        unsafe {
            let src = b.ptr.as_ptr().add(l.packet(i)) as *const f32;
            std::ptr::copy_nonoverlapping(src, out.as_mut_ptr(), out.len());
        }
        Some(out)
    }

    /// The control block's epoch and frequency as the engine will read them.
    pub fn block_epoch(&self, key: &str) -> Option<(i64, i64)> {
        let b = self.block_of(key)?;
        let c = b.control();
        Some((c.epoch_qpc.load(Ordering::Acquire), c.qpc_frequency.load(Ordering::Acquire)))
    }

    // ---- hardware -----------------------------------------------------------

    /// Adds a hardware endpoint (active) and tells the engine.
    pub fn add_hardware(&self, id: &str, name: &str, flow: Flow) {
        self.w().hardware.push(Endpoint { id: id.into(), name: name.into(), flow, active: true, driver_key: None });
        self.notify(DeviceEvent::ListChanged);
    }

    /// Takes a hardware endpoint away and tells the engine.
    pub fn remove_hardware(&self, id: &str) {
        self.w().hardware.retain(|e| e.id != id);
        self.notify(DeviceEvent::ListChanged);
    }

    /// Sets the default for a flow and role and tells the engine.
    pub fn set_default(&self, flow: Flow, role: Role, id: &str) {
        self.w().defaults.insert((flow, role), id.into());
        self.notify(DeviceEvent::DefaultChanged { flow, role, id: Some(id.into()) });
    }

    pub fn default_of(&self, flow: Flow, role: Role) -> Option<String> {
        self.w().defaults.get(&(flow, role)).cloned()
    }

    // ---- sessions -------------------------------------------------------------

    pub fn add_session(&self, s: Session) {
        self.w().sessions.push(s);
    }

    pub fn remove_session(&self, token: u64) {
        self.w().sessions.retain(|s| s.token != token);
    }

    /// Moves a session to another endpoint, as Windows does when the
    /// program's device changes (its own per-app setting, say). The session
    /// stops following the default.
    pub fn move_session(&self, token: u64, endpoint: &str) {
        let mut w = self.w();
        w.followers.remove(&token);
        if let Some(s) = w.sessions.iter_mut().find(|s| s.token == token) {
            s.endpoint = endpoint.into();
        }
    }

    /// From now on the session moves whenever the console render default is
    /// changed through the policy port, as a program on the default device
    /// does.
    pub fn follow_default(&self, token: u64) {
        self.w().followers.insert(token);
    }

    pub fn sessions_now(&self) -> Vec<Session> {
        self.w().sessions.clone()
    }

    pub fn set_peaks(&self, token: u64, peaks: [f32; 2]) {
        self.w().peaks.insert(token, peaks);
    }

    /// Every session-volume write, in order.
    pub fn volume_writes(&self) -> Vec<(u64, f32)> {
        self.w().volume_writes.clone()
    }

    pub fn own_pid(&self) -> u32 {
        self.w().own_pid
    }

    // ---- policy ---------------------------------------------------------------

    pub fn script_policy(&self, p: PolicyScript) {
        self.w().policy = Some(p);
    }

    /// Whether the fake reports per-app routing available at detection
    /// (never, by default, as in the first Windows release).
    pub fn set_routing_available(&self, on: bool) {
        self.w().routing = on;
    }

    /// Every default-endpoint write that went through, in order.
    pub fn default_writes(&self) -> Vec<(String, Role)> {
        self.w().default_writes.clone()
    }

    // ---- the audio thread -------------------------------------------------------

    /// Every change the audio thread was sent, in order.
    pub fn audio_changes(&self) -> Vec<AudioChange> {
        self.w().audio.clone()
    }

    // ---- the clock ----------------------------------------------------------------

    pub fn advance_clock(&self, ticks: i64) {
        self.clock.fetch_add(ticks, Ordering::AcqRel);
    }

    pub fn clock_now(&self) -> i64 {
        self.clock.load(Ordering::Acquire)
    }
}

// ---------------------------------------------------------------------------

struct FakeDriver(FakeSystem);

impl FakeDriver {
    fn need_hello(w: &World) -> Result<(), DriverError> {
        if !w.handle_open {
            return Err(DriverError::Failed("no handle".into()));
        }
        if !w.hello_done {
            return Err(DriverError::Refused("Hello not sent".into()));
        }
        Ok(())
    }
}

impl DriverPort for FakeDriver {
    fn open(&mut self) -> Result<(), OpenError> {
        let mut w = self.0.w();
        w.calls.push(DriverCall::Open);
        if let Some(e) = w.open_error.clone() {
            return Err(e);
        }
        if w.in_use_until.is_some_and(|t| Instant::now() < t) || w.handle_open {
            return Err(OpenError::InUse);
        }
        w.handle_open = true;
        w.hello_done = false;
        w.endpoints.clear();
        Ok(())
    }

    fn hello(&mut self, req: &HelloIn) -> Result<HelloOut, DriverError> {
        let mut w = self.0.w();
        w.calls.push(DriverCall::Hello { version: req.contract_version });
        if !w.handle_open {
            return Err(DriverError::Failed("no handle".into()));
        }
        w.hello_done = true;
        w.epoch = req.epoch_qpc;
        Ok(HelloOut {
            contract_version: w.hello_version.unwrap_or(CONTRACT_VERSION),
            max_endpoints: w.max_endpoints.unwrap_or(MIN_ENDPOINTS),
            format: SampleFormat::Float32 as u32,
            packet_frames: PERIOD_FRAMES,
            copying: u32::from(w.copying),
            reserved: 0,
        })
    }

    fn create(&mut self, req: &CreateIn) -> Result<CreateOut, DriverError> {
        let mut w = self.0.w();
        let key = String::from_utf16_lossy(req.key.as_units());
        let name = String::from_utf16_lossy(req.name.as_units());
        let kind = EndpointKind::from_u32(req.kind);
        w.calls.push(DriverCall::Create { kind: kind.unwrap_or(EndpointKind::Render), key: key.clone(), name: name.clone() });
        Self::need_hello(&w)?;
        let Some(kind) = kind else { return Err(DriverError::Refused("unknown kind".into())) };
        if req.key.check().is_err() || req.name.check().is_err() {
            return Err(DriverError::Refused("bad string".into()));
        }
        if w.endpoints.values().any(|e| e.key == key && !e.removed) {
            return Err(DriverError::Refused("key in use".into()));
        }
        let live = w.endpoints.values().filter(|e| !e.removed).count() as u32;
        if live >= w.max_endpoints.unwrap_or(MIN_ENDPOINTS) {
            return Err(DriverError::Refused("endpoint limit".into()));
        }
        if w.refuse_keys.contains(&key) {
            return Err(DriverError::Refused("scripted refusal".into()));
        }
        w.next_number += 1;
        let number = w.next_number;
        let layout = BlockLayout::new(w.copying);
        let block = Arc::new(Block::new(layout.len));
        let c = block.control();
        c.epoch_qpc.store(w.epoch, Ordering::Release);
        c.qpc_frequency.store(FAKE_QPC_HZ, Ordering::Release);
        c.copying.store(u32::from(w.copying), Ordering::Release);
        w.endpoints.insert(number, DriverEndpoint { kind, key: key.clone(), name: name.clone(), block, mapped: false, removed: false });
        if w.hold_listing {
            w.unlisted.insert(key.clone());
        }
        let flow = Flow::from(kind);
        w.hardware.retain(|e| e.driver_key.as_deref() != Some(key.as_str()));
        w.hardware.push(Endpoint {
            id: FakeSystem::endpoint_id_of(&key),
            name,
            flow,
            active: true,
            driver_key: Some(key),
        });
        drop(w);
        self.0.notify(DeviceEvent::ListChanged);
        Ok(CreateOut { endpoint: number })
    }

    fn map(&mut self, endpoint: u32) -> Result<Mapping, DriverError> {
        let mut w = self.0.w();
        w.calls.push(DriverCall::Map(endpoint));
        Self::need_hello(&w)?;
        let Some(e) = w.endpoints.get_mut(&endpoint).filter(|e| !e.removed) else {
            return Err(DriverError::Refused("unknown endpoint".into()));
        };
        if e.mapped {
            return Err(DriverError::Refused("already mapped".into()));
        }
        e.mapped = true;
        Ok(Mapping { base: e.block.ptr, len: e.block.layout.size() })
    }

    fn remove(&mut self, endpoint: u32) -> Result<(), DriverError> {
        let mut w = self.0.w();
        w.calls.push(DriverCall::Remove(endpoint));
        Self::need_hello(&w)?;
        let Some(e) = w.endpoints.get_mut(&endpoint).filter(|e| !e.removed) else {
            return Err(DriverError::Refused("unknown endpoint".into()));
        };
        e.removed = true;
        let key = e.key.clone();
        w.hardware.retain(|h| h.driver_key.as_deref() != Some(key.as_str()));
        drop(w);
        self.0.notify(DeviceEvent::ListChanged);
        Ok(())
    }

    fn remove_all(&mut self) -> Result<u32, DriverError> {
        let mut w = self.0.w();
        w.calls.push(DriverCall::RemoveAll);
        if !w.handle_open {
            return Err(DriverError::Failed("no handle".into()));
        }
        let mut n = 0;
        let mut keys = Vec::new();
        for e in w.endpoints.values_mut().filter(|e| !e.removed) {
            e.removed = true;
            keys.push(e.key.clone());
            n += 1;
        }
        w.hardware.retain(|h| !h.driver_key.as_ref().is_some_and(|k| keys.contains(k)));
        drop(w);
        self.0.notify(DeviceEvent::ListChanged);
        Ok(n)
    }

    fn status(&mut self, endpoint: u32) -> Result<StatusOut, DriverError> {
        let mut w = self.0.w();
        w.calls.push(DriverCall::Status(endpoint));
        Self::need_hello(&w)?;
        let Some(e) = w.endpoints.get(&endpoint) else { return Err(DriverError::Refused("unknown endpoint".into())) };
        let c = e.block.control();
        Ok(StatusOut {
            running: c.running.load(Ordering::Acquire),
            removed: u32::from(e.removed),
            counters: cachyq_vad_contract::Counters {
                free_runs: c.free_runs.load(Ordering::Acquire),
                missed_periods: c.missed_periods.load(Ordering::Acquire),
                streams_opened: c.streams_opened.load(Ordering::Acquire),
            },
        })
    }

    fn close(&mut self) {
        let mut w = self.0.w();
        w.calls.push(DriverCall::Close);
        w.handle_open = false;
        w.hello_done = false;
        // The handle's clean-up removes whatever is left.
        let keys: Vec<String> = w.endpoints.values().filter(|e| !e.removed).map(|e| e.key.clone()).collect();
        for e in w.endpoints.values_mut() {
            e.removed = true;
        }
        w.hardware.retain(|h| !h.driver_key.as_ref().is_some_and(|k| keys.contains(k)));
    }
}

// ---------------------------------------------------------------------------

struct FakeClock(Arc<AtomicI64>);

impl BlockClock for FakeClock {
    fn now(&self) -> i64 {
        self.0.load(Ordering::Acquire)
    }

    fn frequency(&self) -> i64 {
        FAKE_QPC_HZ
    }

    /// Waits until the test has stepped the clock far enough.
    fn wait_until(&mut self, due: i64) {
        while self.0.load(Ordering::Acquire) < due {
            std::thread::yield_now();
        }
    }
}

// ---------------------------------------------------------------------------

struct FakeHardware(FakeSystem);

impl HardwareAudio for FakeHardware {
    fn endpoints(&mut self) -> Vec<Endpoint> {
        let w = self.0.w();
        w.hardware
            .iter()
            .filter(|e| !e.driver_key.as_ref().is_some_and(|k| w.unlisted.contains(k)))
            .cloned()
            .collect()
    }

    fn default_endpoint(&mut self, flow: Flow, role: Role) -> Option<String> {
        self.0.w().defaults.get(&(flow, role)).cloned()
    }

    fn subscribe(&mut self, notify: Notify) {
        self.0.w().notify = Some(notify);
    }
}

// ---------------------------------------------------------------------------

struct FakeSessions(FakeSystem);

impl SessionSource for FakeSessions {
    fn sessions(&mut self) -> Vec<Session> {
        self.0.w().sessions.clone()
    }

    fn set_volume(&mut self, token: u64, volume: f32) -> bool {
        let mut w = self.0.w();
        if !w.sessions.iter().any(|s| s.token == token) {
            return false;
        }
        w.volumes.insert(token, volume);
        w.volume_writes.push((token, volume));
        true
    }

    fn peaks(&mut self, token: u64) -> Option<[f32; 2]> {
        let w = self.0.w();
        w.sessions.iter().any(|s| s.token == token).then(|| w.peaks.get(&token).copied().unwrap_or([0.0, 0.0]))
    }

    fn own_pid(&self) -> u32 {
        self.0.w().own_pid
    }
}

// ---------------------------------------------------------------------------

struct FakePolicy(FakeSystem);

impl PolicyPort for FakePolicy {
    fn routing_available(&mut self) -> bool {
        self.0.w().routing
    }

    fn windows_build(&self) -> u32 {
        self.0.w().build
    }

    fn detect(&mut self) -> bool {
        !matches!(self.0.w().policy, Some(PolicyScript::Missing))
    }

    fn set_default(&mut self, endpoint_id: &str, role: Role) -> Result<(), PolicyError> {
        let mut w = self.0.w();
        let n = w.policy_calls;
        w.policy_calls += 1;
        match w.policy.clone().unwrap_or(PolicyScript::Works) {
            PolicyScript::Works => {}
            PolicyScript::Missing => return Err(PolicyError::Failed("no interface".into())),
            PolicyScript::FailsFrom(k) if n >= k => return Err(PolicyError::Failed("scripted failure".into())),
            PolicyScript::FaultsFrom(k) if n >= k => {
                drop(w);
                panic!("scripted fault in the policy interface");
            }
            _ => {}
        }
        w.default_writes.push((endpoint_id.to_owned(), role));
        w.defaults.insert((Flow::Render, role), endpoint_id.to_owned());
        if role == Role::Console {
            let World { sessions, followers, .. } = &mut *w;
            for s in sessions.iter_mut().filter(|s| followers.contains(&s.token)) {
                s.endpoint = endpoint_id.to_owned();
            }
        }
        let notify = w.notify.clone();
        drop(w);
        if let Some(n) = notify {
            n(DeviceEvent::DefaultChanged { flow: Flow::Render, role, id: Some(endpoint_id.to_owned()) });
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------

struct FakeAudio(FakeSystem);

impl AudioLink for FakeAudio {
    fn send(&mut self, change: AudioChange) {
        let mut w = self.0.w();
        if let AudioChange::Mixer { strips, buses } = &change {
            w.meter_sizes = (strips.len(), buses.len());
        }
        w.audio.push(change);
    }

    fn drain_meters(&mut self) -> (Vec<Levels>, Vec<Levels>) {
        let (s, b) = self.0.w().meter_sizes;
        let silent = [crate::meter::FLOOR_DB; 4];
        (vec![silent; s], vec![silent; b])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cachyq_vad_contract::Name;

    fn create_in(kind: EndpointKind, key: &str, name: &str) -> CreateIn {
        CreateIn { kind: kind as u32, key: Name::encode(key).unwrap(), name: Name::encode(name).unwrap() }
    }

    fn hello() -> HelloIn {
        HelloIn { contract_version: CONTRACT_VERSION, reserved: 0, epoch_qpc: 5 }
    }

    #[test]
    fn the_fake_driver_refuses_what_the_contract_refuses() {
        let sys = FakeSystem::new();
        let mut seams = sys.seams("/nonexistent");
        let d = &mut seams.driver;
        d.open().unwrap();
        assert_eq!(FakeDriver(sys.clone()).open(), Err(OpenError::InUse), "one handle at a time");
        let req = create_in(EndpointKind::Render, "cachyq.strip.2", "CachyQ System");
        assert!(matches!(d.create(&req), Err(DriverError::Refused(_))), "create before Hello");
        d.hello(&hello()).unwrap();
        let n = d.create(&req).unwrap().endpoint;
        assert!(matches!(d.create(&req), Err(DriverError::Refused(_))), "key in use");
        d.map(n).unwrap();
        assert!(matches!(d.map(n), Err(DriverError::Refused(_))), "mapped twice");
        assert!(matches!(d.map(99), Err(DriverError::Refused(_))), "unknown number");
        let listed = seams.hardware.endpoints();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].driver_key.as_deref(), Some("cachyq.strip.2"));
        assert_eq!(listed[0].id, FakeSystem::endpoint_id_of("cachyq.strip.2"));
        seams.driver.remove(n).unwrap();
        assert_eq!(seams.driver.status(n).unwrap().removed, 1);
        assert!(seams.hardware.endpoints().is_empty());
        sys.set_max_endpoints(1);
        let a = seams.driver.create(&create_in(EndpointKind::Capture, "cachyq.bus.b1", "CachyQ Mic")).unwrap();
        assert!(seams.driver.create(&create_in(EndpointKind::Render, "cachyq.strip.3", "CachyQ X")).is_err(), "limit");
        seams.driver.close();
        assert!(!sys.handle_open());
        assert!(sys.driver_endpoints().iter().all(|e| e.removed), "clean-up on close");
        assert!(sys.live_keys().is_empty());
        let _ = a;
    }

    #[test]
    fn the_stand_in_audio_engine_reads_and_writes_packets() {
        let sys = FakeSystem::new();
        let mut seams = sys.seams("/nonexistent");
        seams.driver.open().unwrap();
        seams.driver.hello(&hello()).unwrap();
        let n = seams.driver.create(&create_in(EndpointKind::Render, "cachyq.strip.1", "CachyQ Music")).unwrap().endpoint;
        let m = seams.driver.map(n).unwrap();
        assert_eq!(m.len % PAGE, 0);
        assert_eq!(sys.block_epoch("cachyq.strip.1"), Some((5, FAKE_QPC_HZ)));
        assert!(sys.start_stream("cachyq.strip.1"));
        assert_eq!(seams.driver.status(n).unwrap().running, 1);
        assert_eq!(seams.driver.status(n).unwrap().counters.streams_opened, 1);
        let tone: Vec<f32> = (0..960).map(|i| i as f32 / 960.0).collect();
        assert!(sys.fill_packet("cachyq.strip.1", 1, &tone));
        assert_eq!(sys.read_packet("cachyq.strip.1", 1).unwrap(), tone);
        assert_eq!(sys.read_packet("cachyq.strip.1", 0).unwrap(), vec![0.0; 960]);
        // The engine sees the same memory through its mapping.
        let l = BlockLayout::new(false);
        let seen = unsafe { *(m.base.as_ptr().add(l.packet(1)) as *const f32).add(480) };
        assert_eq!(seen, 0.5);
    }

    #[test]
    fn the_fake_clock_moves_only_when_stepped() {
        let sys = FakeSystem::new();
        let seams = sys.seams("/nonexistent");
        let t = seams.clock.now();
        assert_eq!(seams.clock.now(), t);
        sys.advance_clock(100);
        assert_eq!(seams.clock.now(), t + 100);
    }
}
