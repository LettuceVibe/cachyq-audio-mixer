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
//! engine's side of an endpoint (starting a stream, writing a render
//! endpoint's cyclic buffer ahead of the position, reading a capture
//! endpoint's behind it). Nothing advances by itself.

use std::alloc::{self, Layout};
use std::collections::{BTreeMap, BTreeSet};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use cachyq_protocol::Levels;
use cachyq_vad_contract::{
    stream_position, CreateIn, CreateOut, EndpointControl, EndpointKind, EndpointLayout, HelloIn, HelloOut,
    SampleFormat, StatusOut, BUFFER_FRAMES, CONTRACT_VERSION, ENDPOINT_FORMAT, FREE_RUN_PERIODS, MIN_ENDPOINTS, PAGE,
    PERIOD_FRAMES,
};

use super::device::{self, DeviceStream, SampleType, StreamFormat, StreamLost, StreamOpener};

use super::seams::{
    AudioChange, AudioLink, BlockClock, DeviceEvent, DriverError, DriverPort, Endpoint, Flow, HardwareAudio, Mapping,
    Notify, OpenError, PolicyError, PolicyPort, Role, Seams, Session, SessionSource,
};

/// The fake performance counter's frequency.
pub const FAKE_QPC_HZ: i64 = 10_000_000;
/// One period on the fake counter.
pub const FAKE_PERIOD: i64 = FAKE_QPC_HZ / 100;
/// How far ahead of now Hello takes an epoch on a handle without
/// endpoints (chapter 70 §1.5): one hour.
const HELLO_AHEAD: i64 = 3600 * FAKE_QPC_HZ;
/// Samples in one period of an endpoint: 480 stereo frames.
const PERIOD_SAMPLES: usize = PERIOD_FRAMES as usize * 2;

/// What a program playing into an endpoint writes: called once per period
/// with the period's number in the stream (0 for its first) and the
/// period's interleaved samples to fill.
pub type Player = Box<dyn FnMut(u64, &mut [f32]) + Send>;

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
    /// Its removal was asked for (or the handle closed).
    pub removed: bool,
    /// Its removal has completed: Status says `removed = 1`.
    pub completed: bool,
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

    fn control(&self) -> &EndpointControl {
        // SAFETY: the block starts with a zeroed control page, page-aligned,
        // and lives as long as `self`; its fields are atomics.
        unsafe { &*(self.ptr.as_ptr() as *const EndpointControl) }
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
    /// The sample format the driver said in Hello.
    format: SampleFormat,
    mapped: bool,
    /// The removal was asked for: since when (numbers are reused oldest
    /// first). When it completes is in `World::going`.
    removed: bool,
    removed_at: Option<Instant>,
    // ---- the driver's timer
    /// The engine's frame counter at the last boundary, and for how many
    /// boundaries it has stood still.
    engine_frames: u64,
    stood_still: u64,
    free_running: bool,
    // ---- the Windows audio engine, played by the fake
    /// How far ahead of the position a render buffer is written, in frames.
    write_lead: u64,
    /// Whole periods of the running stream written into a render buffer.
    written_periods: u64,
    /// Frames of the running stream a recorder has been given.
    read_frames: u64,
    /// Where a paused stream's position stands.
    paused_at: u64,
    player: Option<Player>,
    /// What a recording program has received, while one records.
    recorded: Option<Vec<f32>>,
}

impl DriverEndpoint {
    /// Where stream frame `frame` sits, if the stream's buffer is one the
    /// block has room for.
    fn frame_ptr(&self, frame: u64, buffer_frames: u32) -> Option<*mut u32> {
        if buffer_frames == 0 || buffer_frames > BUFFER_FRAMES {
            return None;
        }
        // SAFETY: the contract's layout keeps every frame of a buffer no
        // longer than `BUFFER_FRAMES` inside the block.
        Some(unsafe { self.block.ptr.as_ptr().add(EndpointLayout::frame(frame, buffer_frames)) as *mut u32 })
    }

    fn put(&self, frame: u64, buffer_frames: u32, pair: [f32; 2]) {
        let Some(at) = self.frame_ptr(frame, buffer_frames) else { return };
        for (c, v) in pair.into_iter().enumerate() {
            let bits = match self.format {
                SampleFormat::Float32 => v.to_bits(),
                SampleFormat::Int32 => (f64::from(v) * 2_147_483_648.0).clamp(-2_147_483_648.0, 2_147_483_647.0) as i32 as u32,
            };
            // SAFETY: one frame is two samples; the engine may be reading.
            unsafe { at.add(c).write_volatile(bits) };
        }
    }

    fn get(&self, frame: u64, buffer_frames: u32) -> [f32; 2] {
        let Some(at) = self.frame_ptr(frame, buffer_frames) else { return [0.0; 2] };
        [0, 1].map(|c| {
            // SAFETY: as in `put`.
            let bits = unsafe { at.add(c).read_volatile() };
            match self.format {
                SampleFormat::Float32 => f32::from_bits(bits),
                SampleFormat::Int32 => (f64::from(bits as i32) / 2_147_483_648.0) as f32,
            }
        })
    }

    /// What happens just before period boundary `n`, which falls at counter
    /// value `at`: first the Windows audio engine's side of a running
    /// stream, then the driver's boundary timer (chapter 70 §1.6).
    ///
    /// Windows works on the cyclic buffer by itself. A render buffer is
    /// written `write_lead` frames ahead of the position, in whole periods
    /// of the stream; a recorder is given everything behind the position.
    fn boundary(&mut self, n: u64, at: i64) {
        let c = self.block.control();
        let period = u64::from(PERIOD_FRAMES);
        c.driver_frames.store(n * period, Ordering::Release);
        let engine = c.engine_frames.load(Ordering::Acquire);
        if c.running.load(Ordering::Acquire) == 0 {
            self.stood_still = 0;
            self.free_running = false;
            self.engine_frames = engine;
            return;
        }
        let buffer_frames = c.buffer_frames.load(Ordering::Acquire);
        let position = stream_position(at - c.stream_run_qpc.load(Ordering::Acquire), FAKE_QPC_HZ);

        match self.kind {
            EndpointKind::Render => {
                let mut samples = [0f32; PERIOD_SAMPLES];
                while self.written_periods * period < position + self.write_lead {
                    match &mut self.player {
                        Some(play) => play(self.written_periods, &mut samples),
                        None => samples.fill(0.0),
                    }
                    for (i, pair) in samples.chunks_exact(2).enumerate() {
                        self.put(self.written_periods * period + i as u64, buffer_frames, [pair[0], pair[1]]);
                    }
                    self.written_periods += 1;
                }
            }
            EndpointKind::Capture => {
                for frame in self.read_frames..position {
                    let pair = self.get(frame, buffer_frames);
                    if let Some(tape) = &mut self.recorded {
                        tape.extend_from_slice(&pair);
                    }
                }
                self.read_frames = position;
            }
        }

        // The timer: it only watches the engine.
        if engine != self.engine_frames {
            self.engine_frames = engine;
            self.stood_still = 0;
            self.free_running = false;
        } else {
            self.stood_still = self.stood_still.saturating_add(1);
        }
        let silent = if self.free_running {
            true
        } else if self.stood_still >= FREE_RUN_PERIODS {
            self.free_running = true;
            c.free_runs.fetch_add(1, Ordering::AcqRel);
            true
        } else if engine < n * period {
            // Block n - 1 is not finished: more than a period late.
            c.missed_periods.fetch_add(1, Ordering::AcqRel);
            true
        } else {
            false
        };
        if silent && self.kind == EndpointKind::Capture && buffer_frames == BUFFER_FRAMES {
            // What Windows reads next is what the engine failed to write.
            for frame in position..position + 2 * period {
                self.put(frame, buffer_frames, [0.0; 2]);
            }
        }
    }
}

// SAFETY: the raw pointers are into the endpoint's own block.
unsafe impl Send for DriverEndpoint {}

/// How a scripted hardware device behaves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FakeDeviceSpec {
    pub rate: u32,
    pub channels: u16,
    pub sample: SampleType,
    pub period_frames: u32,
    /// How far the device's own clock runs off the counter, in parts per
    /// million (positive: fast).
    pub ppm: f64,
}

impl Default for FakeDeviceSpec {
    fn default() -> Self {
        FakeDeviceSpec { rate: 48_000, channels: 2, sample: SampleType::F32, period_frames: 480, ppm: 0.0 }
    }
}

struct FakeDevice {
    flow: Flow,
    spec: FakeDeviceSpec,
    /// A capture device's signal: a sine of this frequency and amplitude.
    tone: Option<(f64, f32)>,
    /// What a render device was given, front pair only, interleaved.
    played: Vec<f32>,
    /// Every call on its streams fails.
    lost: bool,
    /// Its streams' events stop coming.
    stalled: bool,
    /// Opening a stream fails.
    refuses: bool,
    /// Opening a stream does not return while this is set.
    hangs: bool,
    /// Times a stream's opening was begun.
    open_calls: u32,
    opens: u32,
    events: u64,
}

/// The fake driver root device's instance id.
pub const FAKE_ROOT_INSTANCE: &str = "ROOT\\MEDIA\\0000";

#[derive(Default)]
struct World {
    // ---- the driver ----
    calls: Vec<DriverCall>,
    open_error: Option<OpenError>,
    in_use_until: Option<Instant>,
    hello_version: Option<u32>,
    max_endpoints: Option<u32>,
    format: Option<SampleFormat>,
    refuse_keys: BTreeSet<String>,
    handle_open: bool,
    hello_done: bool,
    epoch: i64,
    /// By number, `1..=MAX_SLOTS`, as the driver's slots.
    endpoints: BTreeMap<u32, DriverEndpoint>,
    /// Device nodes on their way out, by instance id (the folded key), and
    /// when each removal completes.
    going: BTreeMap<String, Instant>,
    /// How long a removal takes to complete.
    removal_takes: Duration,
    /// Hello is refused whatever the epoch (a test switch).
    refuse_hello: bool,
    /// The driver's root device has gone.
    root_gone: bool,
    /// An enable came while a control handle was open (problem 31).
    root_start_failed: bool,
    /// Endpoints of a gone root device that Windows still lists.
    unlist_later: Vec<String>,
    /// The epoch of every Hello answered.
    hello_epochs: Vec<i64>,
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
    /// Whether the handle was still open when the audio side was told to
    /// stop (it must be: the stop comes first on every way out).
    stopped_with_handle_open: Option<bool>,
    /// The next session read panics, as a bug on the control thread would.
    panic_on_sessions: bool,
    meter_sizes: (usize, usize),
    // ---- the driver's timer ----
    /// The next period boundary the fake driver has to serve.
    next_boundary: u64,
    // ---- hardware streams ----
    devices: BTreeMap<String, Arc<Mutex<FakeDevice>>>,
}

/// The fake performance counter, and who is waiting on it for what.
/// The audio thread's name (graph.rs names it so).
const AUDIO_THREAD: &str = "cachyq-audio";

struct FakeTime {
    now: AtomicI64,
    /// The test switch of WIN-30: the audio thread panics at its next wait.
    panic_audio: AtomicBool,
    waiters: Mutex<Vec<std::sync::Weak<AtomicI64>>>,
}

/// A waiter that is not waiting and will not act by itself.
const IDLE: i64 = i64::MAX;
/// A waiter that is at work and will wait again.
const BUSY: i64 = i64::MIN;

/// The simulated system. Clone it freely: every clone sees the same state.
#[derive(Clone)]
pub struct FakeSystem {
    world: Arc<Mutex<World>>,
    time: Arc<FakeTime>,
}

impl Default for FakeSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeSystem {
    pub fn new() -> Self {
        let world = World { own_pid: 4242, build: 26100, ..World::default() };
        let time = FakeTime { now: AtomicI64::new(1_000_000), panic_audio: AtomicBool::new(false), waiters: Mutex::new(Vec::new()) };
        FakeSystem { world: Arc::new(Mutex::new(world)), time: Arc::new(time) }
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
            clock: self.block_clock(),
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

    /// The control thread's next session read panics.
    pub fn panic_on_next_session_read(&self) {
        self.w().panic_on_sessions = true;
    }

    /// Whether the audio side was told to stop while the driver's handle
    /// was still open (`None`: never told).
    pub fn audio_stopped_before_close(&self) -> Option<bool> {
        self.w().stopped_with_handle_open
    }

    /// Removals complete this long after they are asked for (at once by
    /// default). Until then Create refuses the key as busy.
    pub fn removal_takes(&self, d: Duration) {
        self.w().removal_takes = d;
    }

    /// Hello is refused with invalid-parameter whatever the epoch, as the
    /// driver refuses an epoch more than an hour ahead.
    pub fn refuse_hello(&self, on: bool) {
        self.w().refuse_hello = on;
    }

    /// The driver's root device goes while the handle is open: every
    /// endpoint reports its removal complete, Windows lists none of them,
    /// and Create is refused as not ready.
    pub fn lose_root_device(&self) {
        self.lose_root_device_listing(usize::MAX);
    }

    /// As `lose_root_device`, but Windows unlists only the first `listed`
    /// endpoints for now, as on the test VM, where they leave the list one by
    /// one `[observed]`; `unlist_the_rest` takes the others off.
    pub fn lose_root_device_listing(&self, listed: usize) {
        let mut w = self.w();
        w.root_gone = true;
        let now = Instant::now();
        let mut keys = Vec::new();
        for e in w.endpoints.values_mut().filter(|e| !e.removed) {
            e.removed = true;
            e.removed_at = Some(now);
            keys.push(e.key.clone());
        }
        w.going.clear();
        keys.sort();
        let (now_off, later) = keys.split_at(listed.min(keys.len()));
        let (now_off, later) = (now_off.to_vec(), later.to_vec());
        w.hardware.retain(|h| !h.driver_key.as_ref().is_some_and(|k| now_off.contains(k)));
        w.unlist_later = later;
        orphans_to_default(&mut w, &keys);
        drop(w);
        self.notify(DeviceEvent::ListChanged);
    }

    /// Windows takes the rest of the gone root device's endpoints off its list.
    pub fn unlist_the_rest(&self) {
        let mut w = self.w();
        let later = std::mem::take(&mut w.unlist_later);
        w.hardware.retain(|h| !h.driver_key.as_ref().is_some_and(|k| later.contains(k)));
        drop(w);
        self.notify(DeviceEvent::ListChanged);
    }

    /// The root device is enabled again. As on the test VM `[observed]`,
    /// it starts only if no control handle is open: with one open it fails
    /// to start (Device Manager's problem 31), stays gone and nothing is
    /// reported. Started, Windows reports the device node started, and a new
    /// handle works as at start-up. Answers whether it started.
    pub fn restore_root_device(&self) -> bool {
        let mut w = self.w();
        if w.handle_open {
            w.root_start_failed = true;
            return false;
        }
        w.root_gone = false;
        drop(w);
        self.notify(DeviceEvent::DeviceStarted(FAKE_ROOT_INSTANCE.into()));
        true
    }

    /// Whether an enable failed because a handle was open.
    pub fn root_start_failed(&self) -> bool {
        self.w().root_start_failed
    }

    /// Another root-enumerated device node starts.
    pub fn start_other_root_device(&self) {
        self.notify(DeviceEvent::DeviceStarted("ROOT\\SYSTEM\\0001".into()));
    }

    /// The epoch of every Hello answered, in order.
    pub fn hello_epochs(&self) -> Vec<i64> {
        self.w().hello_epochs.clone()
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
        let w = self.w();
        w.endpoints
            .iter()
            .map(|(n, e)| FakeEndpoint {
                number: *n,
                kind: e.kind,
                key: e.key.clone(),
                name: e.name.clone(),
                mapped: e.mapped,
                removed: e.removed,
                completed: e.removed && FakeDriver::completed(&w, e),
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

    /// A program starts a stream on the endpoint, now: one cyclic buffer of
    /// the length Windows asks for, silent, with its position at 0.
    pub fn start_stream(&self, key: &str) -> bool {
        self.start_stream_shaped(key, BUFFER_FRAMES)
    }

    /// Starts a stream whose buffer has a length of the test's choosing.
    /// (The real driver refuses every length but the contract's.)
    pub fn start_stream_shaped(&self, key: &str, buffer_frames: u32) -> bool {
        let Some(b) = self.block_of(key) else { return false };
        let c = b.control();
        if c.running.load(Ordering::Acquire) != 0 {
            return true;
        }
        let now = self.clock_now();
        self.endpoint_mut(key, |e| {
            e.written_periods = 0;
            e.read_frames = 0;
        });
        // SAFETY: the buffer is the block's last five pages.
        unsafe { std::ptr::write_bytes(b.ptr.as_ptr().add(EndpointLayout::BUFFER), 0, EndpointLayout::BUFFER_BYTES) };
        c.streams_opened.fetch_add(1, Ordering::AcqRel);
        // As the driver does: everything about the run, then the flag.
        c.stream_run_qpc.store(now, Ordering::Release);
        c.buffer_frames.store(buffer_frames, Ordering::Release);
        c.run_generation.fetch_add(1, Ordering::AcqRel);
        c.running.store(1, Ordering::Release);
        true
    }

    pub fn stop_stream(&self, key: &str) {
        if let Some(b) = self.block_of(key) {
            b.control().running.store(0, Ordering::Release);
        }
        self.endpoint_mut(key, |e| {
            e.player = None;
            e.recorded = None;
        });
    }

    /// The stream on the endpoint is paused: it stops running and its
    /// position stands still. A recorder keeps what it has.
    pub fn pause_stream(&self, key: &str) {
        let Some(position) = self.stream_position(key) else { return };
        if let Some(b) = self.block_of(key) {
            b.control().running.store(0, Ordering::Release);
        }
        self.endpoint_mut(key, |e| e.paused_at = position);
    }

    /// A stream that was paused or stopped runs again **on the buffer as it
    /// is**: the driver makes a buffer silence only when a stream is
    /// opened. With `from_start` its position begins at 0 again (run after
    /// a stop); without, where the pause left it.
    pub fn run_stream_again(&self, key: &str, from_start: bool) -> bool {
        let Some(b) = self.block_of(key) else { return false };
        let c = b.control();
        if c.running.load(Ordering::Acquire) != 0 {
            return false;
        }
        let now = self.clock_now();
        let back = self
            .endpoint_mut(key, |e| {
                if from_start {
                    e.paused_at = 0;
                    e.written_periods = 0;
                    e.read_frames = 0;
                }
                e.paused_at
            })
            .unwrap_or(0);
        // The counter value at which the position was 0, rounded so that
        // the position now is exactly where the pause left it.
        let ticks = (u128::from(back) * FAKE_QPC_HZ as u128).div_ceil(48_000) as i64;
        c.stream_run_qpc.store(now - ticks, Ordering::Release);
        c.run_generation.fetch_add(1, Ordering::AcqRel);
        c.running.store(1, Ordering::Release);
        true
    }

    /// Writes interleaved samples into an endpoint's buffer from stream
    /// frame `first` on, as the Windows audio engine does for a program
    /// that plays.
    pub fn write_frames(&self, key: &str, first: u64, samples: &[f32]) -> bool {
        self.endpoint_mut(key, |e| {
            let frames = e.block.control().buffer_frames.load(Ordering::Acquire);
            for (i, pair) in samples.chunks_exact(2).enumerate() {
                e.put(first + i as u64, frames, [pair[0], pair[1]]);
            }
        })
        .is_some()
    }

    /// Reads `count` frames of an endpoint's buffer from stream frame
    /// `first` on, interleaved.
    pub fn read_frames(&self, key: &str, first: u64, count: u64) -> Option<Vec<f32>> {
        self.endpoint_mut(key, |e| {
            let frames = e.block.control().buffer_frames.load(Ordering::Acquire);
            (first..first + count).flat_map(|f| e.get(f, frames)).collect()
        })
    }

    /// The running stream's position now, in frames; `None` when no stream
    /// runs on the endpoint.
    pub fn stream_position(&self, key: &str) -> Option<u64> {
        let b = self.block_of(key)?;
        let c = b.control();
        if c.running.load(Ordering::Acquire) == 0 {
            return None;
        }
        Some(stream_position(self.clock_now() - c.stream_run_qpc.load(Ordering::Acquire), FAKE_QPC_HZ))
    }

    /// How far ahead of the position the Windows audio engine writes a
    /// render endpoint's buffer, in frames (one period unless set).
    pub fn set_write_lead(&self, key: &str, frames: u64) {
        self.endpoint_mut(key, |e| e.write_lead = frames);
    }

    /// The sample format the driver answers in Hello and keeps in its
    /// endpoints from then on (the contract's unless set).
    pub fn set_format(&self, format: SampleFormat) {
        self.w().format = Some(format);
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
        if let Some(d) = self.w().devices.remove(id) {
            d.lock().unwrap_or_else(|e| e.into_inner()).lost = true;
        }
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

    /// WIN-30's test switch: the audio thread panics at its next wait for
    /// the counter.
    pub fn panic_audio_thread(&self) {
        self.time.panic_audio.store(true, Ordering::Release);
    }

    pub fn advance_clock(&self, ticks: i64) {
        self.time.now.fetch_add(ticks, Ordering::AcqRel);
    }

    pub fn clock_now(&self) -> i64 {
        self.time.now.load(Ordering::Acquire)
    }

    /// A handle on the fake counter, as the engine's threads hold them.
    pub fn block_clock(&self) -> Box<dyn BlockClock> {
        Box::new(FakeClock::new(&self.time, IDLE))
    }

    fn waiters(&self) -> Vec<Arc<AtomicI64>> {
        let mut list = self.time.waiters.lock().unwrap_or_else(|e| e.into_inner());
        list.retain(|w| w.strong_count() > 0);
        list.iter().filter_map(|w| w.upgrade()).collect()
    }

    /// Waits (in real time) until `count` threads are waiting on the fake
    /// counter. A test calls this after starting a thread that will wait,
    /// before it steps the counter.
    pub fn await_waiters(&self, count: usize) {
        let began = Instant::now();
        loop {
            let waiting = self.waiters().iter().filter(|w| !matches!(w.load(Ordering::Acquire), IDLE | BUSY)).count();
            if waiting >= count {
                return;
            }
            assert!(began.elapsed() < Duration::from_secs(10), "only {waiting} of {count} threads came to wait");
            std::thread::yield_now();
        }
    }

    /// Moves the fake counter to `target`, stopping at every moment some
    /// thread waits for and letting that thread finish its work before the
    /// counter moves on. So whatever happens, happens in the counter's
    /// order, and when this returns every waiting thread waits for a moment
    /// after `target`.
    pub fn run_until(&self, target: i64) {
        let mut began = Instant::now();
        loop {
            let now = self.time.now.load(Ordering::Acquire);
            let waiters = self.waiters();
            let cells: Vec<i64> = waiters.iter().map(|w| w.load(Ordering::Acquire)).collect();
            // At rest means: everyone waits for a later moment, or is idle.
            // A thread at work, or one whose moment has come, is not.
            if cells.iter().any(|c| *c <= now) {
                assert!(began.elapsed() < Duration::from_secs(20), "a thread on the fake counter never came to rest");
                std::thread::yield_now();
                continue;
            }
            let next = cells.into_iter().min().unwrap_or(IDLE);
            if next > target {
                if target > now {
                    self.time.now.store(target, Ordering::Release);
                }
                return;
            }
            self.time.now.store(next, Ordering::Release);
            began = Instant::now();
        }
    }

    // ---- the driver's timer, and the programs on its endpoints ------------------------

    /// The counter value of period boundary `n`.
    pub fn boundary_qpc(&self, n: u64) -> i64 {
        self.w().epoch + n as i64 * FAKE_PERIOD
    }

    /// The next boundary the fake driver will serve.
    pub fn next_boundary(&self) -> u64 {
        self.w().next_boundary
    }

    /// Lets `count` periods pass. For each boundary: everything due before
    /// it happens; then the driver's timer runs (and the programs on the
    /// endpoints play and record); then the boundary's own moment comes,
    /// at which the engine's block for the new period is due.
    pub fn run_periods(&self, count: u64) {
        for _ in 0..count {
            let n = self.w().next_boundary;
            let at = self.boundary_qpc(n);
            self.run_until(at - 1);
            {
                let mut w = self.w();
                for e in w.endpoints.values_mut().filter(|e| !e.removed) {
                    e.boundary(n, at);
                }
                w.next_boundary = n + 1;
            }
            self.run_until(at);
        }
    }

    /// Lets time pass until the counter reads `seconds` more.
    pub fn run_seconds(&self, seconds: f64) {
        let until = self.clock_now() + (seconds * FAKE_QPC_HZ as f64) as i64;
        while self.boundary_qpc(self.next_boundary()) <= until {
            self.run_periods(1);
        }
    }

    fn endpoint_mut<R>(&self, key: &str, f: impl FnOnce(&mut DriverEndpoint) -> R) -> Option<R> {
        self.w().endpoints.values_mut().find(|e| e.key == key && !e.removed).map(f)
    }

    /// A program plays into a render endpoint from the next boundary on.
    pub fn play(&self, key: &str, player: Player) -> bool {
        self.endpoint_mut(key, |e| e.player = Some(player)).is_some() && self.start_stream(key)
    }

    /// A program plays a sine of `hz` at `amplitude` on both channels.
    pub fn play_sine(&self, key: &str, hz: f64, amplitude: f32) -> bool {
        self.play(
            key,
            Box::new(move |period, out| {
                for (i, pair) in out.chunks_exact_mut(2).enumerate() {
                    let frame = period * u64::from(PERIOD_FRAMES) + i as u64;
                    let v = amplitude * (std::f64::consts::TAU * hz * frame as f64 / 48_000.0).sin() as f32;
                    pair[0] = v;
                    pair[1] = v;
                }
            }),
        )
    }

    /// A program records from a capture endpoint from the next boundary on.
    pub fn record(&self, key: &str) -> bool {
        self.endpoint_mut(key, |e| e.recorded = Some(Vec::new())).is_some() && self.start_stream(key)
    }

    /// Everything the recording program has received so far, interleaved.
    pub fn recorded(&self, key: &str) -> Vec<f32> {
        self.endpoint_mut(key, |e| e.recorded.clone().unwrap_or_default()).unwrap_or_default()
    }

    /// The driver's counters for an endpoint (chapter 70 §1.7).
    pub fn counters(&self, key: &str) -> Option<cachyq_vad_contract::Counters> {
        let b = self.block_of(key)?;
        let c = b.control();
        Some(cachyq_vad_contract::Counters {
            free_runs: c.free_runs.load(Ordering::Acquire),
            missed_periods: c.missed_periods.load(Ordering::Acquire),
            streams_opened: c.streams_opened.load(Ordering::Acquire),
        })
    }

    /// The engine's published progress on an endpoint: frames, and when.
    pub fn engine_progress(&self, key: &str) -> Option<(u64, i64)> {
        let b = self.block_of(key)?;
        let c = b.control();
        Some((c.engine_frames.load(Ordering::Acquire), c.engine_updated_qpc.load(Ordering::Acquire)))
    }

    // ---- hardware streams ----------------------------------------------------------------

    /// Adds a hardware endpoint whose streams the fake serves.
    pub fn add_device(&self, id: &str, name: &str, flow: Flow, spec: FakeDeviceSpec) {
        let device = FakeDevice {
            flow,
            spec,
            tone: None,
            played: Vec::new(),
            lost: false,
            stalled: false,
            refuses: false,
            hangs: false,
            open_calls: 0,
            opens: 0,
            events: 0,
        };
        self.w().devices.insert(id.to_owned(), Arc::new(Mutex::new(device)));
        self.add_hardware(id, name, flow);
    }

    fn device<R>(&self, id: &str, f: impl FnOnce(&mut FakeDevice) -> R) -> Option<R> {
        let d = self.w().devices.get(id).cloned()?;
        let mut d = d.lock().unwrap_or_else(|e| e.into_inner());
        Some(f(&mut d))
    }

    /// A capture device hears a sine of `hz` at `amplitude`.
    pub fn device_tone(&self, id: &str, hz: f64, amplitude: f32) {
        self.device(id, |d| d.tone = Some((hz, amplitude)));
    }

    /// What a render device has been given so far (front pair, interleaved).
    pub fn device_played(&self, id: &str) -> Vec<f32> {
        self.device(id, |d| d.played.clone()).unwrap_or_default()
    }

    /// Events a device's streams have served, and streams opened on it.
    pub fn device_events(&self, id: &str) -> (u64, u32) {
        self.device(id, |d| (d.events, d.opens)).unwrap_or((0, 0))
    }

    /// Times the opening of a stream on the device was begun, whether or
    /// not it came back.
    pub fn device_open_calls(&self, id: &str) -> u32 {
        self.device(id, |d| d.open_calls).unwrap_or(0)
    }

    /// While set, opening a stream on the device does not return.
    pub fn hang_device(&self, id: &str, hangs: bool) {
        self.device(id, |d| d.hangs = hangs);
    }

    /// The device's streams fail from now on, as when it is invalidated.
    /// The endpoint stays listed.
    pub fn lose_device(&self, id: &str, lost: bool) {
        self.device(id, |d| d.lost = lost);
    }

    /// The device's events stop coming (or come again).
    pub fn stall_device(&self, id: &str, stalled: bool) {
        self.device(id, |d| d.stalled = stalled);
    }

    /// Opening a stream on the device fails (or works again).
    pub fn refuse_device(&self, id: &str, refuses: bool) {
        self.device(id, |d| d.refuses = refuses);
    }

    /// What opens hardware streams on the fake's devices.
    pub fn stream_opener(&self) -> Arc<dyn StreamOpener> {
        Arc::new(FakeOpener(self.clone()))
    }
}

struct FakeOpener(FakeSystem);

impl StreamOpener for FakeOpener {
    fn open(&self, id: &str, flow: Flow) -> Result<Box<dyn DeviceStream>, String> {
        let Some(device) = self.0.w().devices.get(id).cloned() else {
            return Err("no such endpoint".into());
        };
        device.lock().unwrap_or_else(|e| e.into_inner()).open_calls += 1;
        while device.lock().unwrap_or_else(|e| e.into_inner()).hangs {
            std::thread::sleep(Duration::from_millis(1));
        }
        let spec = {
            let mut d = device.lock().unwrap_or_else(|e| e.into_inner());
            if d.flow != flow || d.refuses || d.lost {
                return Err("the device refused the stream".into());
            }
            d.opens += 1;
            d.spec
        };
        let format =
            StreamFormat { rate: spec.rate, channels: spec.channels, sample: spec.sample, period_frames: spec.period_frames };
        Ok(Box::new(FakeStream {
            device,
            // At work from the start: the thread that opened it will wait.
            clock: FakeClock::new(&self.0.time, BUSY),
            format,
            period_ticks: f64::from(spec.period_frames) / (f64::from(spec.rate) * (1.0 + spec.ppm * 1e-6))
                * FAKE_QPC_HZ as f64,
            next_event: 0.0,
            frames: 0,
            bytes: vec![0u8; spec.period_frames as usize * format.frame_bytes()],
            stereo: vec![0f32; spec.period_frames as usize * 2],
        }))
    }
}

/// One stream on a scripted device: its event fires once per device period
/// on the fake counter.
struct FakeStream {
    device: Arc<Mutex<FakeDevice>>,
    clock: FakeClock,
    format: StreamFormat,
    period_ticks: f64,
    next_event: f64,
    frames: u64,
    bytes: Vec<u8>,
    stereo: Vec<f32>,
}

impl FakeStream {
    fn state(&self) -> (bool, bool) {
        let d = self.device.lock().unwrap_or_else(|e| e.into_inner());
        (d.lost, d.stalled)
    }

    fn lost() -> StreamLost {
        StreamLost("the device was invalidated".into())
    }
}

impl DeviceStream for FakeStream {
    fn format(&self) -> StreamFormat {
        self.format
    }

    fn start(&mut self) -> Result<(), StreamLost> {
        self.next_event = self.clock.now() as f64 + self.period_ticks;
        Ok(())
    }

    fn wait(&mut self, cancel: &AtomicBool) -> Result<bool, StreamLost> {
        loop {
            let (lost, stalled) = self.state();
            if lost {
                self.clock.cell.store(IDLE, Ordering::Release);
                return Err(Self::lost());
            }
            let due = self.next_event.ceil() as i64;
            // A stalled device is nobody the counter needs to wait for. Its
            // wait gives up, as a real one does after its time-out.
            if stalled {
                self.clock.cell.store(IDLE, Ordering::Release);
                std::thread::yield_now();
                return Ok(false);
            }
            self.clock.cell.store(due, Ordering::Release);
            if self.clock.now() >= due {
                self.clock.cell.store(BUSY, Ordering::Release);
                self.next_event += self.period_ticks;
                return Ok(true);
            }
            if cancel.load(Ordering::Acquire) {
                self.clock.cell.store(IDLE, Ordering::Release);
                return Ok(false);
            }
            std::thread::yield_now();
        }
    }

    fn capture(&mut self, take: &mut dyn FnMut(&[u8], usize, bool)) -> Result<(), StreamLost> {
        let tone = {
            let mut d = self.device.lock().unwrap_or_else(|e| e.into_inner());
            if d.lost {
                return Err(Self::lost());
            }
            d.events += 1;
            d.tone
        };
        let frames = self.format.period_frames as usize;
        let Some((hz, amplitude)) = tone else {
            self.frames += frames as u64;
            take(&self.bytes, frames, true);
            return Ok(());
        };
        // Every channel carries the tone; the front right one inverted, so
        // a test can tell the pair apart from the rest.
        let wide = StreamFormat { channels: 2, ..self.format };
        let (width, frame) = (self.format.sample.bytes(), self.format.frame_bytes());
        for i in 0..frames {
            let t = (self.frames + i as u64) as f64 / f64::from(self.format.rate);
            let v = amplitude * (std::f64::consts::TAU * hz * t).sin() as f32;
            let mut pair = [0u8; 8];
            device::encode(&wide, &[v, -v], &mut pair[..2 * width]);
            let at = &mut self.bytes[i * frame..(i + 1) * frame];
            for (c, chunk) in at.chunks_exact_mut(width).enumerate() {
                let from = if c == 1 { width } else { 0 };
                chunk.copy_from_slice(&pair[from..from + width]);
            }
        }
        self.frames += frames as u64;
        take(&self.bytes, frames, false);
        Ok(())
    }

    fn render(&mut self, fill: &mut dyn FnMut(&mut [u8], usize)) -> Result<(), StreamLost> {
        if self.state().0 {
            return Err(Self::lost());
        }
        let frames = self.format.period_frames as usize;
        fill(&mut self.bytes, frames);
        device::decode(&self.format, &self.bytes, &mut self.stereo);
        let mut d = self.device.lock().unwrap_or_else(|e| e.into_inner());
        d.events += 1;
        d.played.extend_from_slice(&self.stereo);
        Ok(())
    }

    fn stop(&mut self) {
        self.clock.cell.store(IDLE, Ordering::Release);
    }
}

// ---------------------------------------------------------------------------

/// Sessions on a removed endpoint go to the default device of their
/// direction (the console role), as Windows moves them.
fn orphans_to_default(w: &mut World, keys: &[String]) {
    let gone: Vec<String> = keys.iter().map(|k| FakeSystem::endpoint_id_of(k)).collect();
    let World { sessions, defaults, .. } = w;
    for s in sessions.iter_mut().filter(|s| gone.contains(&s.endpoint)) {
        if let Some(d) = defaults.get(&(s.flow, Role::Console)) {
            s.endpoint = d.clone();
        }
    }
}

struct FakeDriver(FakeSystem);

/// The driver's endpoint slots: numbers run from 1 to this.
const MAX_SLOTS: u32 = 32;

/// A key as the device instance id the driver makes of it: what an
/// instance id may not hold becomes `_`, and letters are folded, because
/// Windows compares instance ids without case. Two keys with the same
/// result are one device node.
pub fn instance_of(key: &str) -> String {
    key.chars()
        .map(|c| match c {
            c if (c as u32) <= 0x20 || (c as u32) > 0x7E || c == ',' || c == '\\' || c == '/' => '_',
            c => c.to_ascii_lowercase(),
        })
        .collect()
}

/// The name Windows lists a driver endpoint by: the product's short name,
/// then the label the engine sent, in brackets (owner decision,
/// 2026-11-22).
pub fn listed_name(label: &str) -> String {
    format!("{} ({label})", cachyq_protocol::product::DEVICE_PREFIX.trim_end())
}

impl FakeDriver {
    fn need_hello(w: &World) -> Result<(), DriverError> {
        if !w.handle_open {
            return Err(DriverError::Failed("no handle".into()));
        }
        if !w.hello_done {
            return Err(DriverError::Refused("Hello not sent (Win32 87)".into()));
        }
        Ok(())
    }

    /// Whether a removed endpoint's removal has completed.
    fn completed(w: &World, e: &DriverEndpoint) -> bool {
        w.root_gone || e.removed_at.is_some_and(|t| t + w.removal_takes <= Instant::now())
    }

    /// Marks an endpoint removed now; its device node is on its way out.
    fn start_removal(w: &mut World, number: u32) -> Option<String> {
        let now = Instant::now();
        let takes = w.removal_takes;
        let e = w.endpoints.get_mut(&number).filter(|e| !e.removed)?;
        e.removed = true;
        e.removed_at = Some(now);
        let key = e.key.clone();
        w.going.insert(instance_of(&key), now + takes);
        Some(key)
    }

    /// A number for a new endpoint: a slot never used, else the one whose
    /// endpoint was removed longest ago.
    fn free_number(w: &World) -> Option<u32> {
        let slots = MAX_SLOTS.max(w.max_endpoints.unwrap_or(MIN_ENDPOINTS));
        (1..=slots).find(|n| !w.endpoints.contains_key(n)).or_else(|| {
            w.endpoints.iter().filter(|(_, e)| e.removed).min_by_key(|(_, e)| e.removed_at).map(|(n, _)| *n)
        })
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
        if w.refuse_hello {
            return Err(DriverError::Refused("the epoch is more than an hour from now (Win32 87)".into()));
        }
        // Endpoints made carry the first epoch; it cannot be moved under them.
        if w.endpoints.values().any(|e| !e.removed) {
            if req.epoch_qpc != w.epoch {
                return Err(DriverError::Refused("another epoch while endpoints exist (Win32 87)".into()));
            }
        } else if req.epoch_qpc < 0 || req.epoch_qpc > self.0.clock_now() + HELLO_AHEAD {
            // Chapter 70 §1.5: a far future epoch overflows the driver's
            // timer arithmetic; a past one is taken however old.
            return Err(DriverError::Refused("the epoch is below zero or more than an hour ahead (Win32 87)".into()));
        }
        w.hello_done = true;
        w.epoch = req.epoch_qpc;
        w.hello_epochs.push(req.epoch_qpc);
        Ok(HelloOut {
            contract_version: w.hello_version.unwrap_or(CONTRACT_VERSION),
            max_endpoints: w.max_endpoints.unwrap_or(MIN_ENDPOINTS),
            format: w.format.unwrap_or(ENDPOINT_FORMAT) as u32,
            packet_frames: PERIOD_FRAMES,
            copying: 0,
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
        if w.root_gone {
            return Err(DriverError::Refused("the driver's device is gone (Win32 21)".into()));
        }
        let Some(kind) = kind else { return Err(DriverError::Refused("unknown kind (Win32 87)".into())) };
        if req.key.check().is_err() || req.name.check().is_err() {
            return Err(DriverError::Refused("bad string (Win32 87)".into()));
        }
        let instance = instance_of(&key);
        if w.endpoints.values().any(|e| !e.removed && instance_of(&e.key) == instance) {
            return Err(DriverError::Refused("key in use (Win32 87)".into()));
        }
        let now = Instant::now();
        w.going.retain(|_, until| *until > now);
        if w.going.contains_key(&instance) {
            return Err(DriverError::Busy);
        }
        let live = w.endpoints.values().filter(|e| !e.removed).count() as u32;
        if live >= w.max_endpoints.unwrap_or(MIN_ENDPOINTS) {
            return Err(DriverError::Refused("the endpoint limit is reached (Win32 1816)".into()));
        }
        if w.refuse_keys.contains(&key) {
            return Err(DriverError::Refused("scripted refusal".into()));
        }
        let Some(number) = Self::free_number(&w) else {
            return Err(DriverError::Refused("the endpoint limit is reached (Win32 1816)".into()));
        };
        let block = Arc::new(Block::new(EndpointLayout::LEN));
        let c = block.control();
        c.epoch_qpc.store(w.epoch, Ordering::Release);
        c.qpc_frequency.store(FAKE_QPC_HZ, Ordering::Release);
        let format = w.format.unwrap_or(ENDPOINT_FORMAT);
        w.endpoints.insert(
            number,
            DriverEndpoint {
                kind,
                key: key.clone(),
                name: name.clone(),
                block,
                format,
                mapped: false,
                removed: false,
                removed_at: None,
                engine_frames: 0,
                stood_still: 0,
                free_running: false,
                write_lead: u64::from(PERIOD_FRAMES),
                written_periods: 0,
                read_frames: 0,
                paused_at: 0,
                player: None,
                recorded: None,
            },
        );
        if w.hold_listing {
            w.unlisted.insert(key.clone());
        }
        let flow = Flow::from(kind);
        w.hardware.retain(|e| e.driver_key.as_deref() != Some(key.as_str()));
        w.hardware.push(Endpoint {
            id: FakeSystem::endpoint_id_of(&key),
            name: listed_name(&name),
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
            return Err(DriverError::Refused("unknown endpoint (Win32 87)".into()));
        };
        if e.mapped {
            return Err(DriverError::Refused("already mapped (Win32 87)".into()));
        }
        e.mapped = true;
        Ok(Mapping { base: e.block.ptr, len: e.block.layout.size() })
    }

    fn remove(&mut self, endpoint: u32) -> Result<(), DriverError> {
        let mut w = self.0.w();
        w.calls.push(DriverCall::Remove(endpoint));
        Self::need_hello(&w)?;
        match w.endpoints.get(&endpoint) {
            None => return Err(DriverError::Refused("unknown endpoint (Win32 87)".into())),
            // Asked again: the removal is already on its way.
            Some(e) if e.removed => return Ok(()),
            Some(_) => {}
        }
        let key = Self::start_removal(&mut w, endpoint).expect("a live endpoint");
        w.hardware.retain(|h| h.driver_key.as_deref() != Some(key.as_str()));
        orphans_to_default(&mut w, &[key]);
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
        let live: Vec<u32> = w.endpoints.iter().filter(|(_, e)| !e.removed).map(|(n, _)| *n).collect();
        let keys: Vec<String> = live.iter().filter_map(|n| Self::start_removal(&mut w, *n)).collect();
        w.hardware.retain(|h| !h.driver_key.as_ref().is_some_and(|k| keys.contains(k)));
        orphans_to_default(&mut w, &keys);
        drop(w);
        self.0.notify(DeviceEvent::ListChanged);
        Ok(keys.len() as u32)
    }

    fn status(&mut self, endpoint: u32) -> Result<StatusOut, DriverError> {
        let mut w = self.0.w();
        w.calls.push(DriverCall::Status(endpoint));
        Self::need_hello(&w)?;
        let Some(e) = w.endpoints.get(&endpoint) else {
            return Err(DriverError::Refused("unknown endpoint (Win32 87)".into()));
        };
        let c = e.block.control();
        Ok(StatusOut {
            running: c.running.load(Ordering::Acquire),
            removed: u32::from(e.removed && Self::completed(&w, e)),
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
        // The handle's clean-up removes whatever is left; the numbers end
        // with the handle.
        let live: Vec<u32> = w.endpoints.iter().filter(|(_, e)| !e.removed).map(|(n, _)| *n).collect();
        let keys: Vec<String> = live.iter().filter_map(|n| Self::start_removal(&mut w, *n)).collect();
        w.hardware.retain(|h| !h.driver_key.as_ref().is_some_and(|k| keys.contains(k)));
    }
}

// ---------------------------------------------------------------------------

/// One thread's handle on the fake counter. Its cell tells the test's
/// stepping (`FakeSystem::run_until`) what the thread is waiting for.
struct FakeClock {
    time: Arc<FakeTime>,
    cell: Arc<AtomicI64>,
}

impl FakeClock {
    fn new(time: &Arc<FakeTime>, state: i64) -> FakeClock {
        let cell = Arc::new(AtomicI64::new(state));
        time.waiters.lock().unwrap_or_else(|e| e.into_inner()).push(Arc::downgrade(&cell));
        FakeClock { time: time.clone(), cell }
    }
}

impl Drop for FakeClock {
    fn drop(&mut self) {
        self.cell.store(IDLE, Ordering::Release);
    }
}

impl BlockClock for FakeClock {
    fn now(&self) -> i64 {
        self.time.now.load(Ordering::Acquire)
    }

    fn frequency(&self) -> i64 {
        FAKE_QPC_HZ
    }

    /// The waits below spin until the test steps the counter.
    fn sleeps(&self) -> bool {
        false
    }

    /// Waits until the test has stepped the counter far enough.
    fn wait_until(&mut self, due: i64, cancel: &AtomicBool) {
        if std::thread::current().name() == Some(AUDIO_THREAD) && self.time.panic_audio.swap(false, Ordering::AcqRel) {
            // The panic's own allocations are not the audio thread's.
            crate::native::rt::mark_realtime(false);
            panic!("the test switch ended the audio thread");
        }
        self.cell.store(due, Ordering::Release);
        while self.time.now.load(Ordering::Acquire) < due {
            if cancel.load(Ordering::Acquire) {
                self.cell.store(IDLE, Ordering::Release);
                return;
            }
            std::thread::yield_now();
        }
        self.cell.store(BUSY, Ordering::Release);
    }

    fn another(&self) -> Box<dyn BlockClock> {
        Box::new(FakeClock::new(&self.time, IDLE))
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

    fn is_driver_root(&mut self, instance_id: &str) -> bool {
        instance_id.eq_ignore_ascii_case(FAKE_ROOT_INSTANCE)
    }
}

// ---------------------------------------------------------------------------

struct FakeSessions(FakeSystem);

impl SessionSource for FakeSessions {
    fn sessions(&mut self) -> Vec<Session> {
        let mut w = self.0.w();
        if std::mem::take(&mut w.panic_on_sessions) {
            drop(w);
            panic!("a scripted bug on the control thread");
        }
        w.sessions.clone()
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

    fn set_default(&mut self, endpoint_id: &str, roles: &[Role]) -> Result<(), PolicyError> {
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
        let notify = w.notify.clone();
        drop(w);
        for &role in roles {
            let mut w = self.0.w();
            w.default_writes.push((endpoint_id.to_owned(), role));
            w.defaults.insert((Flow::Render, role), endpoint_id.to_owned());
            if role == Role::Console {
                let World { sessions, followers, .. } = &mut *w;
                for s in sessions.iter_mut().filter(|s| followers.contains(&s.token)) {
                    s.endpoint = endpoint_id.to_owned();
                }
            }
            drop(w);
            if let Some(n) = &notify {
                n(DeviceEvent::DefaultChanged { flow: Flow::Render, role, id: Some(endpoint_id.to_owned()) });
            }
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
        if matches!(change, AudioChange::Stop) && w.stopped_with_handle_open.is_none() {
            w.stopped_with_handle_open = Some(w.handle_open);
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
    fn a_key_on_its_way_out_is_busy_and_keys_ignore_case() {
        let sys = FakeSystem::new();
        let mut seams = sys.seams("/nonexistent");
        let d = &mut seams.driver;
        d.open().unwrap();
        d.hello(&hello()).unwrap();
        let n = d.create(&create_in(EndpointKind::Render, "cachyq.strip.1", "Music")).unwrap().endpoint;
        let upper = create_in(EndpointKind::Render, "CachyQ.Strip.1", "Music");
        assert!(matches!(d.create(&upper), Err(DriverError::Refused(_))), "the same instance id is in use");
        // Windows lists the label in brackets after the short name.
        assert_eq!(seams.hardware.endpoints()[0].name, "CachyQ (Music)");

        sys.removal_takes(Duration::from_millis(150));
        d.remove(n).unwrap();
        assert_eq!(d.status(n).unwrap().removed, 0, "still on its way out");
        let again = create_in(EndpointKind::Render, "cachyq.strip.1", "Tunes");
        assert_eq!(d.create(&again), Err(DriverError::Busy));
        assert_eq!(d.create(&upper), Err(DriverError::Busy), "busy whatever the case");
        let other = d.create(&create_in(EndpointKind::Render, "cachyq.strip.2", "Chat")).unwrap().endpoint;
        assert_ne!(other, n, "a never-used slot first");
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(d.status(n).unwrap().removed, 1);
        let n2 = d.create(&again).unwrap().endpoint;
        assert_ne!(n2, n);
        assert_eq!(d.status(n).unwrap().removed, 1, "a removed number answers until it is reused");
        assert!(d.remove(n).is_ok(), "removing a removed number again is harmless");
    }

    #[test]
    fn numbers_are_reused_oldest_first() {
        let sys = FakeSystem::new();
        let mut seams = sys.seams("/nonexistent");
        let d = &mut seams.driver;
        d.open().unwrap();
        d.hello(&hello()).unwrap();
        let mut numbers = Vec::new();
        for i in 0..MAX_SLOTS {
            numbers.push(d.create(&create_in(EndpointKind::Render, &format!("k.{i}"), "X")).unwrap().endpoint);
        }
        assert_eq!(numbers, (1..=MAX_SLOTS).collect::<Vec<_>>());
        assert_eq!(
            d.create(&create_in(EndpointKind::Render, "k.over", "X")),
            Err(DriverError::Refused("the endpoint limit is reached (Win32 1816)".into()))
        );
        d.remove(7).unwrap();
        std::thread::sleep(Duration::from_millis(2));
        d.remove(3).unwrap();
        assert_eq!(d.create(&create_in(EndpointKind::Render, "k.a", "X")).unwrap().endpoint, 7);
        assert_eq!(d.create(&create_in(EndpointKind::Render, "k.b", "X")).unwrap().endpoint, 3);
        assert_eq!(d.status(3).unwrap().removed, 0, "the number belongs to the new endpoint now");
    }

    #[test]
    fn hello_is_refused_for_a_far_epoch_or_a_new_one_under_endpoints() {
        let sys = FakeSystem::new();
        let mut seams = sys.seams("/nonexistent");
        let d = &mut seams.driver;
        d.open().unwrap();
        sys.refuse_hello(true);
        assert!(matches!(d.hello(&hello()), Err(DriverError::Refused(_))));
        sys.refuse_hello(false);
        d.hello(&hello()).unwrap();
        d.create(&create_in(EndpointKind::Capture, "cachyq.bus.b1", "B1")).unwrap();
        assert!(d.hello(&hello()).is_ok(), "the same epoch again");
        let moved = HelloIn { epoch_qpc: 6, ..hello() };
        assert!(matches!(d.hello(&moved), Err(DriverError::Refused(_))));
    }

    #[test]
    fn hello_on_an_empty_handle_takes_any_past_epoch_but_not_a_far_future_one() {
        // Chapter 70 §1.5: below zero or more than an hour ahead is refused.
        let sys = FakeSystem::new();
        let mut seams = sys.seams("/nonexistent");
        let d = &mut seams.driver;
        d.open().unwrap();
        sys.advance_clock(3 * HELLO_AHEAD);
        let now = sys.clock_now();
        let at = |epoch_qpc| HelloIn { epoch_qpc, ..hello() };
        assert!(matches!(d.hello(&at(-1)), Err(DriverError::Refused(_))), "below zero");
        assert!(matches!(d.hello(&at(now + HELLO_AHEAD + 1)), Err(DriverError::Refused(_))), "too far ahead");
        assert!(d.hello(&at(now + HELLO_AHEAD)).is_ok(), "an hour ahead exactly");
        assert!(d.hello(&at(now - 2 * HELLO_AHEAD)).is_ok(), "two hours old");
        assert!(d.hello(&at(0)).is_ok(), "the counter's start");
        assert_eq!(sys.hello_epochs().last(), Some(&0));
    }

    #[test]
    fn a_lost_root_device_removes_everything_and_refuses_creation() {
        let sys = FakeSystem::new();
        let mut seams = sys.seams("/nonexistent");
        seams.driver.open().unwrap();
        seams.driver.hello(&hello()).unwrap();
        let n = seams.driver.create(&create_in(EndpointKind::Render, "cachyq.strip.1", "Music")).unwrap().endpoint;
        sys.lose_root_device();
        assert_eq!(seams.driver.status(n).unwrap().removed, 1);
        assert!(seams.hardware.endpoints().is_empty());
        assert_eq!(
            seams.driver.create(&create_in(EndpointKind::Render, "cachyq.strip.2", "Chat")),
            Err(DriverError::Refused("the driver's device is gone (Win32 21)".into()))
        );
    }

    #[test]
    fn the_stand_in_audio_engine_reads_and_writes_the_cyclic_buffer() {
        let sys = FakeSystem::new();
        let mut seams = sys.seams("/nonexistent");
        seams.driver.open().unwrap();
        assert_eq!(seams.driver.hello(&hello()).unwrap().format, ENDPOINT_FORMAT as u32);
        let n = seams.driver.create(&create_in(EndpointKind::Render, "cachyq.strip.1", "CachyQ Music")).unwrap().endpoint;
        let m = seams.driver.map(n).unwrap();
        assert_eq!(m.len, EndpointLayout::LEN);
        assert_eq!(sys.block_epoch("cachyq.strip.1"), Some((5, FAKE_QPC_HZ)));
        assert_eq!(sys.stream_position("cachyq.strip.1"), None);
        assert!(sys.start_stream("cachyq.strip.1"));
        assert_eq!(seams.driver.status(n).unwrap().running, 1);
        assert_eq!(seams.driver.status(n).unwrap().counters.streams_opened, 1);
        assert_eq!(sys.stream_position("cachyq.strip.1"), Some(0));
        sys.advance_clock(FAKE_PERIOD + FAKE_PERIOD / 2);
        assert_eq!(sys.stream_position("cachyq.strip.1"), Some(720));
        // Two periods that wrap round the buffer's end.
        let tone: Vec<f32> = (0..1920).map(|i| (i / 2) as f32 / 1024.0 - 0.25).collect();
        assert!(sys.write_frames("cachyq.strip.1", 2000, &tone));
        assert_eq!(sys.read_frames("cachyq.strip.1", 2000, 960).unwrap(), tone);
        assert_eq!(sys.read_frames("cachyq.strip.1", 2560 + 396, 4).unwrap(), tone[1920 - 8..]);
        assert_eq!(sys.read_frames("cachyq.strip.1", 1000, 480).unwrap(), vec![0.0; 960]);
        // The engine sees the same memory through its mapping: 32-bit
        // integers, and frame 2 768 holds half of full scale.
        let seen = unsafe { *(m.base.as_ptr().add(EndpointLayout::frame(2768, BUFFER_FRAMES)) as *const i32) };
        assert_eq!(seen, 1 << 30);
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
