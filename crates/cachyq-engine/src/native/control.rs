//! The control thread of the native backend (chapter 70 §2.1).
//!
//! It owns the mixer state, the driver's control handle, the device list and
//! the program list, handles commands one at a time in order, and runs the
//! timers of chapter 20 §16. Notifications from Windows reach it through its
//! inbox. It talks to the audio thread only through `AudioLink`.
//!
//! The mixer rules themselves (the `Mixer`, the store, the app-route memory,
//! the placement rule) are the ones the PipeWire engine uses; what differs is
//! what they act on: driver endpoints instead of filter-chain modules, audio
//! sessions instead of stream nodes, the default-endpoint policy instead of
//! the `default` metadata.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cachyq_protocol::product::APP_NAME;
use cachyq_protocol::{
    AppState, AvailableApp, BusId, BusState, Device, EngineCommand, EngineEvent, Levels, MeterFrame, ProgramStream,
    RackOrder, StreamKind, StripKind, StripState, Target,
};
use cachyq_vad_contract::{
    CreateIn, EndpointKind, HelloIn, HelloOut, Name, SampleFormat, CONTRACT_VERSION, MAX_NAME_UNITS,
};

use crate::app_routes::{self, AppRoutes};
use crate::appname::{display_app, display_title};
use crate::apps::{self, ClientInfo, StreamLink};
use crate::engine::{CommandSender, EngineHandle};
use crate::meter::{app_entries, to_dbfs, FrameCounter, StreamLevels, FLOOR_DB};
use crate::mixer::{starter_layout, Devices, Mixer, Outcome, Save, Shape};
use crate::names::{bus_nodes, hold_sink, strip_nodes};
use crate::params::volume_gain;
use crate::persist::{name_taken, next_default_name, valid_profile_name, Config, HeldRoutes, Profile, Store};
use crate::placement;
use crate::program::program_binary;
use crate::rack::prune;
use crate::steps::{PolicyReport, StartFailure, StartStep, StepRecord};

use super::policy::Policy;
use super::seams::{
    AudioChange, AudioLink, BlockClock, DeviceEvent, DriverError, DriverPort, Endpoint, Flow, HardwareAudio, Mapping, OpenError,
    Role, Seams, Session, SessionSource,
};
use super::Inbox;

/// How often the audio side is given time for its own upkeep (freeing what
/// the audio thread retired, logging its counters, reopening streams).
const HOUSEKEEPING: Duration = Duration::from_millis(250);

/// The control thread's timings. The defaults are the spec's; tests shorten
/// the slow ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// Meter frames and list refreshes (chapter 20 §16).
    pub meter: Duration,
    /// Progress of a whole-mixer change.
    pub change_poll: Duration,
    /// Learning, per-app gains and the debounced save.
    pub slow: Duration,
    /// The young-session rule (chapter 20 §12.4).
    pub young: Duration,
    /// The longest wait for the build's endpoints to be listed.
    pub settle: Duration,
    /// Parking: the wait for the hold endpoint, and for programs to reach it.
    pub hold_wait: Duration,
    /// After the rebuild, the longest the hold endpoint stays.
    pub hold_linger: Duration,
    /// The control handle's open retry (chapter 70 §1.3).
    pub open_retry: Duration,
    pub open_for: Duration,
    /// Shutdown: the longest wait for removals to complete.
    pub removal_wait: Duration,
    /// A Create refused as busy (the key's earlier endpoint is still being
    /// removed) is asked again this often, for at most `busy_for`.
    pub busy_retry: Duration,
    pub busy_for: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            meter: Duration::from_millis(33),
            change_poll: Duration::from_millis(50),
            slow: Duration::from_secs(5),
            young: Duration::from_secs(3),
            settle: Duration::from_millis(1500),
            hold_wait: Duration::from_millis(1500),
            hold_linger: Duration::from_secs(3),
            open_retry: Duration::from_millis(100),
            open_for: Duration::from_secs(2),
            removal_wait: Duration::from_secs(2),
            busy_retry: Duration::from_millis(20),
            // The first creation of a key on a machine installs its device
            // node, and a removal right after a creation waits for that:
            // seconds, not the tens of milliseconds of a settled endpoint.
            busy_for: Duration::from_secs(10),
        }
    }
}

/// Starts the native engine on the given seams and returns at once.
pub fn spawn_with(seams: Seams) -> EngineHandle {
    let (tx, rx) = mpsc::channel();
    let (evt_tx, evt_rx) = mpsc::channel();
    let alive = Arc::new(AtomicBool::new(true));
    let steps = Arc::new(StepRecord::opening_driver());
    let report = Arc::new(PolicyReport::new());
    let flag = alive.clone();
    let (record, rep, inbox_tx) = (steps.clone(), report.clone(), tx.clone());
    let spawned = thread::Builder::new().name("cachyq-engine".into()).spawn(move || {
        let mut control = Control::new(seams, rx, inbox_tx, evt_tx, record, rep);
        control.run();
        let evt_tx = control.finish();
        flag.store(false, Ordering::Release);
        // The event stream ends last.
        drop(evt_tx);
    });
    if let Err(e) = spawned {
        log::error!("could not start the engine thread: {e}");
        alive.store(false, Ordering::Release);
    }
    EngineHandle { cmd_tx: CommandSender::native(tx, alive), evt_rx, steps, policy: report }
}

/// The name Create carries for a strip or bus: its label, cut to 63 UTF-16
/// units at the last whole character that fits (chapter 70 §1.4). Windows
/// lists the endpoint as "CachyQ (label)": the driver supplies the first
/// part (owner decision, 2026-11-22).
pub fn endpoint_name(label: &str) -> String {
    cut_units(label, MAX_NAME_UNITS).to_owned()
}

/// The label of the hold endpoint, listed as "CachyQ (switching profile)".
pub const HOLD_LABEL: &str = "switching profile";

/// The longest prefix of `s` that is at most `max` UTF-16 units and ends on
/// a character boundary.
pub fn cut_units(s: &str, max: usize) -> &str {
    let mut units = 0;
    for (i, c) in s.char_indices() {
        units += c.len_utf16();
        if units > max {
            return &s[..i];
        }
    }
    s
}

/// The program id behind a session: the executable's file name, lower-case,
/// without `.exe`, cleaned like a Linux binary (chapter 70 §2.6).
pub fn session_program(exe: &str) -> String {
    let file = exe.rsplit(['\\', '/']).next().unwrap_or("").trim().to_lowercase();
    let stem = file.strip_suffix(".exe").unwrap_or(&file);
    program_binary(stem)
}

/// The per-stream memory key of a session (chapter 70 §2.6): the session's
/// display name, keeping its case, stands for the application name; the
/// executable's file name, lower-cased and without `.exe`, for the node
/// name. A display name that is an indirect resource string (it starts with
/// `@`) counts as blank.
pub fn session_stream_key(flow: Flow, display_name: &str, exe: &str) -> Option<String> {
    let file = exe.rsplit(['\\', '/']).next().unwrap_or("").trim().to_lowercase();
    let stem = file.strip_suffix(".exe").unwrap_or(&file);
    let display = display_name.trim();
    let display = if display.starts_with('@') { "" } else { display };
    if display.is_empty() && stem.is_empty() {
        return None;
    }
    app_routes::key(class_of(flow), display, stem)
}

fn kind_of(flow: Flow) -> StreamKind {
    match flow {
        Flow::Render => StreamKind::Playback,
        Flow::Capture => StreamKind::Record,
    }
}

fn class_of(flow: Flow) -> &'static str {
    match flow {
        Flow::Render => "Stream/Output/Audio",
        Flow::Capture => "Stream/Input/Audio",
    }
}

fn silent() -> Levels {
    [FLOOR_DB; 4]
}

/// A Create refused as busy, to be asked again.
struct Waiting {
    kind: EndpointKind,
    name: String,
    since: Instant,
}

/// An endpoint of the driver this engine created and mapped.
struct Live {
    number: u32,
    kind: EndpointKind,
    name: String,
}

/// One session the engine has seen.
struct SessionRec {
    id: u32,
    info: Session,
    first_seen: Instant,
    /// The program id, when one can be made.
    program: Option<String>,
    /// The cleaned binary that names the program.
    binary: String,
    /// The per-app volume last written, while the session qualifies.
    volume: Option<f32>,
}

#[derive(Clone)]
struct Layout {
    strips: Vec<StripState>,
    buses: Vec<BusState>,
    order: RackOrder,
    take_default_output: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChangeState {
    WaitingForHold,
    Moving,
    Rebuilt,
}

struct Change {
    layout: Layout,
    keep_nothing: bool,
    /// (session id, the key it was on).
    parked: Vec<(u32, String)>,
    state: ChangeState,
    clock: Instant,
}

struct Control {
    driver: Box<dyn DriverPort>,
    clock: Box<dyn BlockClock>,
    hardware: Box<dyn HardwareAudio>,
    sessions_src: Box<dyn SessionSource>,
    policy: Policy,
    audio: Box<dyn AudioLink>,
    no_policy: bool,
    timing: Timing,

    inbox: Receiver<Inbox>,
    inbox_tx: Sender<Inbox>,
    evt_tx: Sender<EngineEvent>,
    steps: Arc<StepRecord>,
    store: Store,

    // ---- the mixer state ----
    mixer: Mixer,
    profile_name: String,
    take_default_output: bool,
    mini_mode: bool,
    app_routes: AppRoutes,
    /// The open profile's held keys (chapter 70 §2.6).
    held: HeldRoutes,
    last_saved: Option<Profile>,
    dirty: bool,

    // ---- what the last full snapshot carried ----
    devices_sent: Vec<Device>,
    profiles_sent: Vec<String>,
    streams_sent: Vec<ProgramStream>,
    apps_sent: Vec<AvailableApp>,

    // ---- the driver ----
    handle_open: bool,
    /// The driver's root device went (it removed every endpoint itself) and
    /// has not started again: the handle is closed meanwhile (chapter 70
    /// §2.1, owner decision of 2026-11-26).
    root_gone: bool,
    /// Whether the one line about a Create held back meanwhile was written.
    told_root_gone: bool,
    /// From the root device's going until its strips and buses are all back
    /// (or a real change comes): snapshots do not mark the profile dirty, so
    /// nothing is saved because of it.
    root_quiet: bool,
    hello: Option<HelloOut>,
    /// Block 0's counter value, sent with every Hello.
    epoch: i64,
    endpoints: BTreeMap<String, Live>,
    refused: BTreeSet<String>,
    /// Keys whose Create was refused as busy, asked again on a timer.
    waiting: BTreeMap<String, Waiting>,
    next_retry: Instant,
    /// Endpoint numbers whose removal was requested, for the shutdown wait.
    removing: Vec<u32>,

    // ---- Windows' lists ----
    listing: Vec<Endpoint>,
    /// Every endpoint id ever listed as one of the driver's, with its key.
    ours: BTreeMap<String, String>,
    /// Device serials: a number per endpoint id, first seen first.
    serials: BTreeMap<String, u64>,
    /// The remembered hardware defaults: render per role, capture console.
    render_defaults: [Option<String>; 3],
    capture_default: Option<String>,
    sessions: BTreeMap<u64, SessionRec>,
    next_session: u32,
    pending_moves: BTreeMap<u32, String>,

    built: bool,
    /// The audio side was told to stop (it is told once).
    audio_stopped: bool,
    change: Option<Change>,
    meters_enabled: bool,
    frames: FrameCounter,
    next_meter: Instant,
    next_slow: Instant,
    next_housekeeping: Instant,
    /// Hardware strips and A buses shown offline while their stream opens.
    streams_waiting: std::collections::HashSet<Target>,
    next_change_poll: Instant,
    /// When the test-only crash switch ends the process (a debug build only).
    abort_at: Option<Instant>,
    /// When the test-only stall switch stops the audio thread (a debug build only).
    stall_at: Option<Instant>,
    /// The test-only soak cycle (a debug build only).
    soak: Option<SoakCycle>,
    quit: bool,
}

impl Drop for Control {
    /// A panic on the control thread drops `Control` field by field, the
    /// driver first; this runs before that and stops the audio thread before
    /// the handle closes (W7's review, finding 2).
    fn drop(&mut self) {
        self.release();
    }
}

impl Control {
    fn new(
        seams: Seams,
        inbox: Receiver<Inbox>,
        inbox_tx: Sender<Inbox>,
        evt_tx: Sender<EngineEvent>,
        steps: Arc<StepRecord>,
        report: Arc<PolicyReport>,
    ) -> Control {
        let Seams { driver, clock, hardware, sessions, policy, audio, config_dir, no_policy, timing } = seams;
        let now = Instant::now();
        Control {
            driver,
            clock,
            hardware,
            sessions_src: sessions,
            policy: Policy::new(policy, report),
            audio,
            no_policy,
            timing,
            inbox,
            inbox_tx,
            evt_tx,
            steps,
            store: Store::at(config_dir),
            mixer: Mixer::new(Vec::new(), Vec::new()),
            profile_name: String::new(),
            take_default_output: false,
            mini_mode: false,
            app_routes: AppRoutes::new(),
            held: HeldRoutes::new(),
            last_saved: None,
            dirty: false,
            devices_sent: Vec::new(),
            profiles_sent: Vec::new(),
            streams_sent: Vec::new(),
            apps_sent: Vec::new(),
            handle_open: false,
            root_gone: false,
            told_root_gone: false,
            root_quiet: false,
            hello: None,
            epoch: 0,
            endpoints: BTreeMap::new(),
            refused: BTreeSet::new(),
            waiting: BTreeMap::new(),
            next_retry: now,
            removing: Vec::new(),
            listing: Vec::new(),
            ours: BTreeMap::new(),
            serials: BTreeMap::new(),
            render_defaults: [None, None, None],
            capture_default: None,
            sessions: BTreeMap::new(),
            next_session: 1,
            pending_moves: BTreeMap::new(),
            built: false,
            audio_stopped: false,
            change: None,
            meters_enabled: true,
            frames: FrameCounter::default(),
            next_meter: now + timing.meter,
            next_slow: now + timing.slow,
            next_housekeeping: now + HOUSEKEEPING,
            streams_waiting: std::collections::HashSet::new(),
            next_change_poll: now + timing.change_poll,
            abort_at: None,
            stall_at: None,
            soak: None,
            quit: false,
        }
    }

    // =======================================================================
    // The loop
    // =======================================================================

    fn run(&mut self) {
        if !self.startup() {
            return;
        }
        self.steps.enter(StartStep::Running);
        #[cfg(debug_assertions)]
        {
            self.abort_at = abort_after_asked().map(|after| Instant::now() + after);
            self.stall_at = stall_after_asked().map(|after| Instant::now() + after);
            self.soak = soak_every_asked().map(|every| SoakCycle::new(Instant::now(), every));
        }
        while !self.quit {
            let mut next = self.next_slow;
            for at in [self.abort_at, self.stall_at, self.soak.as_ref().map(|c| c.next)].into_iter().flatten() {
                next = next.min(at);
            }
            if self.meters_enabled {
                next = next.min(self.next_meter);
            }
            if self.change.is_some() {
                next = next.min(self.next_change_poll);
            }
            if !self.waiting.is_empty() {
                next = next.min(self.next_retry);
            }
            let wait = next.saturating_duration_since(Instant::now()).min(Duration::from_millis(100));
            match self.inbox.recv_timeout(wait) {
                Ok(msg) => {
                    self.handle(msg);
                    while !self.quit {
                        match self.inbox.try_recv() {
                            Ok(msg) => self.handle(msg),
                            Err(_) => break,
                        }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                // This thread holds a sender itself.
                Err(RecvTimeoutError::Disconnected) => break,
            }
            self.timers();
        }
    }

    /// One step of the test-only soak cycle: a virtual strip is added, then
    /// renamed, then removed, [`SOAK_STEP`] apart, through the same paths as
    /// the shell's commands.
    fn soak_step(&mut self, now: Instant) {
        let Some(mut cycle) = self.soak.take() else { return };
        match cycle.strip {
            None => {
                let before: BTreeSet<u32> = self.mixer.strips.iter().map(|s| s.id).collect();
                self.command(EngineCommand::AddStrip { kind: StripKind::Virtual, mini: false });
                cycle.strip = self.mixer.strips.iter().map(|s| s.id).find(|id| !before.contains(id));
                cycle.renamed = false;
                cycle.count += 1;
                match cycle.strip {
                    Some(id) => log::info!("soak cycle {}: strip {id} added (a test switch)", cycle.count),
                    None => log::warn!("soak cycle {}: no strip was added (a test switch)", cycle.count),
                }
                cycle.next = if cycle.strip.is_some() { now + SOAK_STEP } else { cycle.started_at(now) };
            }
            Some(id) if !cycle.renamed => {
                let label = format!("Soak {}", cycle.count);
                log::info!("soak cycle {}: strip {id} renamed to {label} (a test switch)", cycle.count);
                self.command(EngineCommand::SetLabel { target: Target::Strip(id), label });
                cycle.renamed = true;
                cycle.next = now + SOAK_STEP;
            }
            Some(id) => {
                log::info!("soak cycle {}: strip {id} removed (a test switch)", cycle.count);
                self.command(EngineCommand::RemoveStrip { strip: id });
                cycle.strip = None;
                cycle.next = cycle.started_at(now);
            }
        }
        self.soak = Some(cycle);
    }

    fn handle(&mut self, msg: Inbox) {
        match msg {
            Inbox::Command(cmd) => self.command(cmd),
            Inbox::Device(ev) => self.device_event(ev),
        }
    }

    fn timers(&mut self) {
        if self.quit {
            return;
        }
        let now = Instant::now();
        if self.abort_at.is_some_and(|at| now >= at) {
            log::error!("{ABORT_AFTER_VAR}: the engine ends the whole process now, the audio thread in mid-block (a test switch)");
            log::logger().flush();
            std::process::abort();
        }
        if self.stall_at.is_some_and(|at| now >= at) {
            self.stall_at = None;
            log::warn!("{STALL_AFTER_VAR}: the audio thread stands still for {} ms now (a test switch)", STALL_FOR.as_millis());
            self.audio.stall_once(self.clock.frequency() * STALL_FOR.as_millis() as i64 / 1000);
        }
        if self.soak.as_ref().is_some_and(|c| now >= c.next) {
            self.soak_step(now);
        }
        if !self.waiting.is_empty() && now >= self.next_retry {
            self.next_retry = now + self.timing.busy_retry;
            if self.retry_waiting() && self.built {
                self.refresh_online();
                self.send_mixer();
                self.full_snapshot();
            }
        }
        if self.change.is_some() && now >= self.next_change_poll {
            self.next_change_poll = now + self.timing.change_poll;
            self.poll_change();
        }
        if self.meters_enabled && now >= self.next_meter {
            self.next_meter += self.timing.meter;
            if self.next_meter < now {
                self.next_meter = now + self.timing.meter;
            }
            self.meter_tick();
        }
        if now >= self.next_housekeeping {
            self.next_housekeeping = now + HOUSEKEEPING;
            self.audio.housekeeping();
            // A stream that opened (or ended) changes what the strip shows.
            let waiting = self.waiting_streams();
            if waiting != self.streams_waiting {
                self.streams_waiting = waiting;
                self.full_snapshot();
            }
        }
        if now >= self.next_slow {
            self.next_slow = now + self.timing.slow;
            self.slow_tick();
        }
    }

    /// Lets go of the outside world in the only safe order: the audio
    /// thread stops (and stops touching the endpoints' memory), then the
    /// handle closes, which unmaps that memory. Every way out comes here:
    /// the shutdown command, `finish`, and a panic (through `Drop`).
    fn release(&mut self) {
        if !self.audio_stopped {
            self.audio_stopped = true;
            self.audio.send(AudioChange::Stop);
        }
        if self.handle_open {
            self.driver.close();
            self.handle_open = false;
        }
    }

    /// Stops the audio thread, closes the handle if it is still open, and
    /// hands back the event sender, which the caller drops last.
    fn finish(mut self) -> Sender<EngineEvent> {
        self.release();
        let (spare, _) = mpsc::channel();
        std::mem::replace(&mut self.evt_tx, spare)
    }

    fn send(&self, ev: EngineEvent) {
        let _ = self.evt_tx.send(ev);
    }

    // =======================================================================
    // Start-up (chapter 70 §2.1)
    // =======================================================================

    fn startup(&mut self) -> bool {
        if !self.open_driver() {
            return false;
        }
        // "Connecting" on Windows: the device list and the defaults.
        self.steps.enter(StartStep::Connecting);
        let tx = self.inbox_tx.clone();
        self.hardware.subscribe(Arc::new(move |ev| {
            // Forwarded only: never acts, never waits.
            let _ = tx.send(Inbox::Device(ev));
        }));
        self.refresh_listing();
        for role in Role::ALL {
            let id = self.hardware.default_endpoint(Flow::Render, role);
            self.default_changed(Flow::Render, role, id);
        }
        let id = self.hardware.default_endpoint(Flow::Capture, Role::Console);
        self.default_changed(Flow::Capture, Role::Console, id);
        self.steps.enter(StartStep::FirstEnumeration);
        self.refresh_sessions();
        self.policy.detect(self.no_policy);
        self.initial_build();
        true
    }

    /// Opens the control handle, retrying while another holds it (chapter
    /// 70 §1.3).
    fn open_with_retries(&mut self) -> Result<(), OpenError> {
        let started = Instant::now();
        loop {
            match self.driver.open() {
                Ok(()) => {
                    self.handle_open = true;
                    return Ok(());
                }
                Err(OpenError::InUse) if started.elapsed() + self.timing.open_retry <= self.timing.open_for => {
                    thread::sleep(self.timing.open_retry);
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Opens the control handle and sends Hello. On failure the reason is
    /// recorded and the handle is closed.
    fn open_driver(&mut self) -> bool {
        #[cfg(debug_assertions)]
        hang_if_asked();
        match self.open_with_retries() {
            Ok(()) => {}
            Err(OpenError::InUse) => {
                log::error!(
                    "the driver's control handle is in use: another {APP_NAME} holds it (perhaps another user's); giving up after {:?}",
                    self.timing.open_for
                );
                self.steps.fail(StartFailure::DriverInUse);
                return false;
            }
            Err(OpenError::Missing) => {
                log::error!("the {APP_NAME} audio driver is not installed or not loaded");
                self.steps.fail(StartFailure::DriverMissing);
                return false;
            }
            Err(OpenError::Other(why)) => {
                log::error!("the driver's control handle could not be opened: {why}");
                self.steps.fail(StartFailure::DriverOther);
                return false;
            }
        }
        // Block 0 is due 100 ms from now: room for Hello, the audio thread's
        // start and its scheduler registration, so the first block is not
        // counted late at every start (W7's review, finding 7).
        let epoch = self.clock.now() + self.clock.frequency() / 10;
        let req = HelloIn { contract_version: CONTRACT_VERSION, reserved: 0, epoch_qpc: epoch };
        match self.driver.hello(&req) {
            Ok(out) if out.contract_version == CONTRACT_VERSION => {
                log::info!(
                    "driver contract {}; up to {} endpoints; format {}; period {} frames",
                    out.contract_version,
                    out.max_endpoints,
                    match SampleFormat::from_u32(out.format) {
                        Some(SampleFormat::Int32) => "32-bit integer PCM".to_owned(),
                        Some(SampleFormat::Float32) => "32-bit float".to_owned(),
                        None => format!("unknown ({})", out.format),
                    },
                    out.packet_frames,
                );
                self.hello = Some(out);
                self.epoch = epoch;
                let format = SampleFormat::from_u32(out.format).unwrap_or(SampleFormat::Float32);
                self.audio.send(AudioChange::Start { epoch_qpc: epoch, format });
                true
            }
            Ok(out) => {
                log::error!(
                    "contract version mismatch: the driver has {}, this engine {CONTRACT_VERSION}; reinstall {APP_NAME}",
                    out.contract_version
                );
                self.steps.fail(StartFailure::DriverVersion);
                self.close_handle();
                false
            }
            Err(e) => {
                log::error!("the driver did not answer Hello: {e}");
                self.steps.fail(StartFailure::DriverOther);
                self.close_handle();
                false
            }
        }
    }

    /// The driver's root device started again (chapter 70 §2.1, WIN-28):
    /// a new handle, Hello with the existing epoch, and every virtual strip
    /// and B bus created again with its key and label. Nothing is saved.
    fn driver_returned(&mut self) {
        if !self.built {
            return;
        }
        // Endpoints the old handle still holds alive mean the root device
        // never went: nothing to do.
        let live: Vec<u32> = self.endpoints.values().map(|e| e.number).collect();
        if !live.is_empty() && live.iter().all(|n| self.driver.status(*n).is_ok_and(|s| s.removed == 0)) {
            log::info!("a start of the driver's root device was reported, but its endpoints are alive");
            return;
        }
        log::warn!("the driver's root device started again: opening its control device anew");
        for key in std::mem::take(&mut self.endpoints).into_keys() {
            self.audio.send(AudioChange::EndpointDown { key });
        }
        self.removing.clear();
        self.waiting.clear();
        self.refused.clear();
        self.close_handle();
        if let Err(e) = self.reopen() {
            log::error!("the driver's control device could not be opened again ({e}); its strips and buses stay offline");
            self.close_handle();
        } else {
            self.root_gone = false;
            self.told_root_gone = false;
            self.sync_endpoints();
            self.settle();
        }
        self.refresh_listing();
        self.refresh_online();
        self.send_mixer();
        self.full_snapshot();
    }

    /// Opens the control device again and sends Hello with the existing
    /// epoch, so the audio thread's block clock goes on.
    fn reopen(&mut self) -> Result<(), String> {
        self.open_with_retries().map_err(|e| match e {
            OpenError::InUse => "it is in use".to_owned(),
            OpenError::Missing => "it is missing".to_owned(),
            OpenError::Other(why) => why,
        })?;
        let req = HelloIn { contract_version: CONTRACT_VERSION, reserved: 0, epoch_qpc: self.epoch };
        let out = self.driver.hello(&req).map_err(|e| format!("Hello {e}"))?;
        let was = self.hello.map(|h| (h.contract_version, h.format));
        if was != Some((out.contract_version, out.format)) {
            return Err(format!("the driver now has contract {} and format {}", out.contract_version, out.format));
        }
        self.hello = Some(out);
        Ok(())
    }

    fn close_handle(&mut self) {
        if self.handle_open {
            self.driver.close();
            self.handle_open = false;
        }
    }

    // =======================================================================
    // Windows' lists: endpoints, defaults, sessions (chapter 70 §2.3, §2.6)
    // =======================================================================

    fn refresh_listing(&mut self) {
        self.listing = self.hardware.endpoints().into_iter().filter(|e| e.active).collect();
        for e in &self.listing {
            if let Some(k) = &e.driver_key {
                self.ours.insert(e.id.clone(), k.clone());
            }
            let next = self.serials.len() as u64 + 1;
            self.serials.entry(e.id.clone()).or_insert(next);
        }
    }

    /// The hardware endpoints listed now, of one flow.
    fn hardware_ids(&self, flow: Flow) -> Vec<String> {
        let mut out: Vec<String> =
            self.listing.iter().filter(|e| e.flow == flow && e.driver_key.is_none()).map(|e| e.id.clone()).collect();
        out.sort();
        out.dedup();
        out
    }

    /// The endpoint id Windows gives the driver endpoint `key`, when listed.
    fn listed_id(&self, key: &str) -> Option<String> {
        self.listing.iter().find(|e| e.driver_key.as_deref() == Some(key)).map(|e| e.id.clone())
    }

    fn is_ours(&self, id: &str) -> bool {
        self.ours.contains_key(id) || self.listing.iter().any(|e| e.id == id && e.driver_key.is_some())
    }

    fn devices(&self) -> Devices {
        let sinks = self.hardware_ids(Flow::Render);
        let sources = self.hardware_ids(Flow::Capture);
        let default_sink = self.render_defaults[Role::Console.index()].clone().filter(|d| sinks.contains(d));
        let default_source = self.capture_default.clone().filter(|d| sources.contains(d));
        Devices { sinks, sources, default_sink, default_source }
    }

    fn device_list(&self) -> Vec<Device> {
        let mut out: Vec<Device> = self
            .listing
            .iter()
            .filter(|e| e.driver_key.is_none())
            .map(|e| Device {
                node_name: e.id.clone(),
                description: e.name.clone(),
                media_class: match e.flow {
                    Flow::Render => "Audio/Sink".into(),
                    Flow::Capture => "Audio/Source".into(),
                },
                serial: self.serials.get(&e.id).copied().unwrap_or(0),
                channels: 2,
            })
            .collect();
        out.sort_by(|a, b| a.node_name.cmp(&b.node_name));
        out.dedup_by(|a, b| a.node_name == b.node_name);
        out
    }

    fn device_event(&mut self, ev: DeviceEvent) {
        match ev {
            DeviceEvent::ListChanged | DeviceEvent::ServiceStopped(_) => self.list_changed(),
            DeviceEvent::DeviceStarted(id) => {
                if self.hardware.is_driver_root(&id) {
                    self.driver_returned();
                }
            }
            DeviceEvent::DefaultChanged { flow, role, id } => {
                let sink_before = self.devices().default_sink;
                self.default_changed(flow, role, id);
                if self.built && self.devices().default_sink != sink_before && self.take_default_for_waiting() {
                    self.full_snapshot();
                }
            }
        }
    }

    /// Remembers a hardware default. One of the driver's own endpoints is
    /// never remembered (chapter 70 §2.7).
    fn default_changed(&mut self, flow: Flow, role: Role, id: Option<String>) {
        let Some(id) = id else { return };
        if self.is_ours(&id) {
            return;
        }
        match flow {
            Flow::Render => self.render_defaults[role.index()] = Some(id),
            Flow::Capture if role == Role::Console => self.capture_default = Some(id),
            Flow::Capture => {}
        }
    }

    /// The endpoint list changed: online flags, waiting A buses, pending
    /// moves, and a snapshot when anything the interface shows changed.
    fn list_changed(&mut self) {
        let before = self.device_list();
        self.refresh_listing();
        if !self.built {
            return;
        }
        let mut changed = self.drop_ended_endpoints();
        changed |= self.refresh_online();
        changed |= self.take_default_for_waiting();
        self.resolve_pending_moves();
        if self.root_quiet && !self.root_gone && self.all_endpoints_back() {
            // The strips and buses are as they were saved: quiet ends after
            // this snapshot.
            if changed || self.device_list() != before {
                self.send_mixer();
                self.full_snapshot();
            }
            self.root_quiet = false;
            return;
        }
        if changed || self.device_list() != before {
            self.send_mixer();
            self.full_snapshot();
        }
    }

    /// Every virtual strip and B bus has its endpoint, listed by Windows.
    fn all_endpoints_back(&self) -> bool {
        Self::visible_keys(&self.mixer.strips, &self.mixer.buses).iter().all(|k| {
            self.endpoints.contains_key(k) && self.listing.iter().any(|e| e.driver_key.as_deref() == Some(k.as_str()))
        })
    }

    /// Recomputes every online flag. A virtual strip or B bus is online while
    /// its endpoint exists; hardware strips and A buses while their device is
    /// listed.
    fn refresh_online(&mut self) -> bool {
        let sinks = self.hardware_ids(Flow::Render);
        let sources = self.hardware_ids(Flow::Capture);
        let mut changed = false;
        for s in &mut self.mixer.strips {
            let online = match s.kind {
                StripKind::Virtual => self.endpoints.contains_key(&strip_nodes(s.id, s.kind).base),
                StripKind::Hardware => s.hw_key.as_deref().is_some_and(|d| sources.iter().any(|x| x == d)),
            };
            changed |= s.online != online;
            s.online = online;
        }
        for b in &mut self.mixer.buses {
            let online = if b.id.is_a() {
                b.target_hw_key.as_deref().is_some_and(|d| sinks.iter().any(|x| x == d))
            } else {
                self.endpoints.contains_key(&bus_nodes(b.id).base)
            };
            changed |= b.online != online;
            b.online = online;
        }
        changed
    }

    /// A buses waiting for the default sink take it when it is known and
    /// listed (chapter 20 §7.6). Returns whether any did.
    fn take_default_for_waiting(&mut self) -> bool {
        let Some(sink) = self.devices().default_sink else { return false };
        let mut any = false;
        for b in &mut self.mixer.buses {
            if b.id.is_a() && b.waits_for_default {
                b.target_hw_key = Some(sink.clone());
                b.waits_for_default = false;
                b.online = true;
                any = true;
            }
        }
        if any && self.built {
            self.send_mixer();
            self.save_now();
        }
        any
    }

    fn refresh_sessions(&mut self) {
        let own = self.sessions_src.own_pid();
        let list = self.sessions_src.sessions();
        let mut seen = BTreeSet::new();
        for s in list {
            if s.system_sounds || s.pid == own {
                continue;
            }
            seen.insert(s.token);
            match self.sessions.get_mut(&s.token) {
                Some(rec) => rec.info = s,
                None => {
                    let binary = session_program(&s.exe);
                    let program = apps::app_id(&binary, &s.display_name);
                    let id = self.next_session;
                    self.next_session += 1;
                    self.sessions.insert(
                        s.token,
                        SessionRec { id, info: s, first_seen: Instant::now(), program, binary, volume: None },
                    );
                }
            }
        }
        let gone: Vec<u64> = self.sessions.keys().filter(|t| !seen.contains(t)).copied().collect();
        for t in gone {
            if let Some(r) = self.sessions.remove(&t) {
                self.pending_moves.remove(&r.id);
            }
        }
    }

    /// Where a session is: the key of a driver endpoint, or a hardware
    /// endpoint's id.
    fn target_of(&self, rec: &SessionRec) -> String {
        self.ours.get(&rec.info.endpoint).cloned().unwrap_or_else(|| rec.info.endpoint.clone())
    }

    fn session_by_id(&self, id: u32) -> Option<&SessionRec> {
        self.sessions.values().find(|r| r.id == id)
    }

    fn stream_key(rec: &SessionRec) -> Option<String> {
        session_stream_key(rec.info.flow, &rec.info.display_name, &rec.info.exe)
    }

    fn shown_name(rec: &SessionRec) -> String {
        display_app(&rec.info.display_name, &rec.binary, "", "")
    }

    fn stream_list(&self) -> Vec<ProgramStream> {
        let mut recs: Vec<&SessionRec> = self.sessions.values().collect();
        recs.sort_by_key(|r| r.id);
        recs.into_iter()
            .filter_map(|r| {
                let shown = Self::shown_name(r);
                if shown.is_empty() {
                    return None;
                }
                let title = display_title("", &r.info.display_name, "", &shown);
                Some(ProgramStream { id: r.id, kind: kind_of(r.info.flow), app: shown, title, target: Some(self.target_of(r)) })
            })
            .collect()
    }

    fn app_list(&self) -> Vec<AvailableApp> {
        let mut clients: BTreeMap<u32, ClientInfo> = BTreeMap::new();
        let mut links = Vec::new();
        for r in self.sessions.values() {
            clients.entry(r.info.pid).or_insert_with(|| ClientInfo {
                id: r.info.pid,
                app_name: r.info.display_name.clone(),
                binary: r.binary.clone(),
                api: String::new(),
                portal_app_id: String::new(),
            });
            links.push(StreamLink { client_id: r.info.pid, kind: kind_of(r.info.flow), target: Some(self.target_of(r)) });
        }
        let clients: Vec<ClientInfo> = clients.into_values().collect();
        apps::available(&clients, &links, &self.app_routes)
    }

    fn refresh_lists(&mut self) {
        self.refresh_sessions();
        let streams = self.stream_list();
        let apps = self.app_list();
        if streams != self.streams_sent || apps != self.apps_sent {
            self.streams_sent = streams;
            self.apps_sent = apps;
            let state = self.state();
            self.send(EngineEvent::State(state));
        }
    }

    // =======================================================================
    // Endpoints (chapter 70 §1.4, §1.5)
    // =======================================================================

    /// The endpoints the mixer needs: (key, kind, friendly name).
    fn wanted_for(strips: &[StripState], buses: &[BusState]) -> Vec<(String, EndpointKind, String)> {
        let mut out = Vec::new();
        for s in strips.iter().filter(|s| s.kind == StripKind::Virtual) {
            out.push((strip_nodes(s.id, s.kind).base, EndpointKind::Render, endpoint_name(&s.label)));
        }
        for b in buses.iter().filter(|b| !b.id.is_a()) {
            out.push((bus_nodes(b.id).base, EndpointKind::Capture, endpoint_name(&b.label)));
        }
        out
    }

    fn wanted(&self) -> Vec<(String, EndpointKind, String)> {
        let mut out = Self::wanted_for(&self.mixer.strips, &self.mixer.buses);
        if self.change.is_some() && self.endpoints.contains_key(&hold_sink()) {
            out.push((hold_sink(), EndpointKind::Render, HOLD_LABEL.to_owned()));
        }
        out
    }

    /// Removes the endpoints nothing wants (or whose name changed: renaming
    /// means recreating) and creates the missing ones.
    fn sync_endpoints(&mut self) {
        let wanted = self.wanted();
        let stale: Vec<String> = self
            .endpoints
            .iter()
            .filter(|(k, e)| !wanted.iter().any(|(wk, kind, name)| wk == *k && *kind == e.kind && *name == e.name))
            .map(|(k, _)| k.clone())
            .collect();
        for key in stale {
            self.remove_endpoint(&key);
        }
        self.refused.retain(|k| wanted.iter().any(|(wk, _, _)| wk == k));
        self.waiting.retain(|k, w| wanted.iter().any(|(wk, kind, name)| wk == k && *kind == w.kind && *name == w.name));
        for (key, kind, name) in wanted {
            if !self.endpoints.contains_key(&key) && !self.waiting.contains_key(&key) {
                self.create_endpoint(&key, kind, &name);
            }
        }
    }

    /// Asks again for every Create that was refused as busy. True when one
    /// was created; one still busy after `busy_for` is given up, offline.
    fn retry_waiting(&mut self) -> bool {
        let mut made = false;
        let keys: Vec<String> = self.waiting.keys().cloned().collect();
        for key in keys {
            let Some(w) = self.waiting.remove(&key) else { continue };
            match self.try_create(&key, w.kind, &w.name) {
                Ok(()) => made = true,
                Err(DriverError::Busy) if w.since.elapsed() < self.timing.busy_for => {
                    self.waiting.insert(key, w);
                }
                Err(DriverError::Busy) => {
                    log::warn!(
                        "endpoint {key}: the earlier endpoint was still being removed after {:?}; it stays offline",
                        self.timing.busy_for
                    );
                    self.refused.insert(key);
                }
                Err(_) => {}
            }
        }
        made
    }

    /// Creates and maps an endpoint. A Create refused as busy is queued to
    /// be asked again (the strip is offline meanwhile).
    fn create_endpoint(&mut self, key: &str, kind: EndpointKind, name: &str) -> bool {
        match self.try_create(key, kind, name) {
            Ok(()) => true,
            Err(DriverError::Busy) => {
                log::info!("endpoint {key}: its earlier endpoint is still being removed; asking again");
                self.waiting.insert(key.to_owned(), Waiting { kind, name: name.to_owned(), since: Instant::now() });
                self.next_retry = Instant::now() + self.timing.busy_retry;
                false
            }
            Err(_) => false,
        }
    }

    fn try_create(&mut self, key: &str, kind: EndpointKind, name: &str) -> Result<(), DriverError> {
        if !self.handle_open {
            if !self.told_root_gone {
                self.told_root_gone = true;
                log::warn!("endpoint {key} is not created while the driver's root device is gone; it stays offline");
            }
            self.refused.insert(key.to_owned());
            return Err(DriverError::Refused("not ready (the root device is gone)".into()));
        }
        let (Ok(k), Ok(n)) = (Name::encode(key), Name::encode(name)) else {
            log::error!("endpoint {key}: the key or the name {name:?} cannot be sent to the driver");
            self.refused.insert(key.to_owned());
            return Err(DriverError::Refused("a string the driver would refuse".into()));
        };
        let number = match self.driver.create(&CreateIn { kind: kind as u32, key: k, name: n }) {
            Ok(out) => out.endpoint,
            Err(DriverError::Busy) => return Err(DriverError::Busy),
            Err(e) => {
                log::warn!("endpoint {key} ({name}) {e}; it stays offline");
                self.refused.insert(key.to_owned());
                return Err(e);
            }
        };
        // A number given again: its earlier endpoint's removal is complete.
        self.removing.retain(|n| *n != number);
        if let Some(device) = self.driver.cable(number) {
            // Cable mode: nothing to map; the audio side opens the cable's
            // other end as a stream.
            log::info!("endpoint {key} is on a virtual cable as {name:?} (number {number})");
            self.refused.remove(key);
            self.endpoints.insert(key.to_owned(), Live { number, kind, name: name.to_owned() });
            self.audio.send(AudioChange::CableUp { key: key.to_owned(), kind, device });
            return Ok(());
        }
        let mapping: Mapping = match self.driver.map(number) {
            Ok(m) => m,
            Err(e) => {
                log::warn!("endpoint {key}: mapping {e}; removing it");
                let _ = self.driver.remove(number);
                self.removing.push(number);
                self.refused.insert(key.to_owned());
                return Err(e);
            }
        };
        log::info!("endpoint {key} created as {name:?} (number {number})");
        self.refused.remove(key);
        self.endpoints.insert(key.to_owned(), Live { number, kind, name: name.to_owned() });
        self.audio.send(AudioChange::EndpointUp { key: key.to_owned(), kind, mapping });
        Ok(())
    }

    /// Endpoints the driver removed by itself (its root device went): any of
    /// ours that Windows no longer lists and whose Status says removed. The
    /// audio thread lets go of it and its strip or bus goes offline.
    fn drop_ended_endpoints(&mut self) -> bool {
        let unlisted: Vec<(String, u32)> = self
            .endpoints
            .iter()
            .filter(|(k, _)| !self.listing.iter().any(|e| e.driver_key.as_deref() == Some(k.as_str())))
            .map(|(k, e)| (k.clone(), e.number))
            .collect();
        let mut any = false;
        for (key, number) in unlisted {
            if self.driver.status(number).is_ok_and(|s| s.removed == 1) {
                log::error!("endpoint {key} was removed by the driver; its strip or bus is offline");
                self.endpoints.remove(&key);
                self.audio.send(AudioChange::EndpointDown { key });
                any = true;
            }
        }
        if any && !self.root_gone {
            // Only the root device's going removes endpoints the engine did
            // not ask to remove. It cannot start again while a handle is
            // open `[observed]`, so this one closes now and a new one opens
            // when it starts (chapter 70 §2.1, owner decision of 2026-11-26).
            log::warn!("the driver's root device went: its control handle is closed until the device starts again");
            self.root_gone = true;
            self.root_quiet = true;
            // Windows unlists the rest one by one, but they are gone too, and
            // the closed handle can no longer be asked about them.
            for key in std::mem::take(&mut self.endpoints).into_keys() {
                log::error!("endpoint {key} was removed by the driver; its strip or bus is offline");
                self.audio.send(AudioChange::EndpointDown { key });
            }
            self.removing.clear();
            self.waiting.clear();
            self.close_handle();
        }
        any
    }

    /// The audio thread lets go first, then the driver is asked.
    fn remove_endpoint(&mut self, key: &str) {
        let Some(live) = self.endpoints.remove(key) else { return };
        self.audio.send(AudioChange::EndpointDown { key: key.to_owned() });
        match self.driver.remove(live.number) {
            Ok(()) => log::info!("endpoint {key} removal started"),
            Err(e) => log::warn!("endpoint {key}: removal {e}"),
        }
        self.removing.push(live.number);
    }

    /// Whether every endpoint created is listed by Windows.
    fn all_listed(&self) -> bool {
        self.endpoints.keys().all(|k| self.listing.iter().any(|e| e.driver_key.as_deref() == Some(k.as_str())))
    }

    /// Waits until every endpoint the build created is listed, or for the
    /// settle time (chapter 70 §2.1).
    fn settle(&mut self) {
        let deadline = Instant::now() + self.timing.settle;
        loop {
            if !self.waiting.is_empty() && self.retry_waiting() {
                self.refresh_online();
                self.send_mixer();
            }
            self.refresh_listing();
            if (self.all_listed() && self.waiting.is_empty()) || Instant::now() >= deadline {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    // =======================================================================
    // Pending moves (chapter 20 §12.5, chapter 70 §2.6)
    // =======================================================================

    /// A pending move waits for its endpoint to be listed. Without per-app
    /// routing nothing can then be moved, so the entry is dropped.
    fn resolve_pending_moves(&mut self) {
        if self.pending_moves.is_empty() {
            return;
        }
        let ready: Vec<(u32, String)> = self
            .pending_moves
            .iter()
            .filter(|(_, key)| self.listed_id(key).is_some())
            .map(|(s, k)| (*s, k.clone()))
            .collect();
        for (stream, key) in ready {
            self.pending_moves.remove(&stream);
            log::info!("pending move of session {stream} to {key} dropped: per-app routing is unavailable");
        }
    }

    /// Queues every session whose remembered place is not where it is now
    /// (chapter 20 §12.6, the app-level entry first, §12.8).
    fn queue_remembered_placements(&mut self) {
        let mut queue = Vec::new();
        for r in self.sessions.values() {
            let Some(dev) = self.home_of(r, |_| true) else { continue };
            if self.target_of(r) != dev {
                queue.push((r.id, dev));
            }
        }
        self.pending_moves.extend(queue);
    }

    fn home_of(&self, r: &SessionRec, available: impl Fn(&str) -> bool) -> Option<String> {
        let app_level = r.program.as_ref().and_then(|p| self.app_routes.get(&apps::route_key(kind_of(r.info.flow), p)).cloned());
        let per_stream = Self::stream_key(r).and_then(|k| self.app_routes.get(&k).cloned());
        placement::belongs(app_level.as_deref(), per_stream.as_deref(), available)
    }

    // =======================================================================
    // Default-output takeover (chapter 70 §2.7)
    // =======================================================================

    fn system_strip(&self) -> Option<String> {
        self.mixer.strips.iter().find(|s| s.kind == StripKind::Virtual).map(|s| strip_nodes(s.id, s.kind).base)
    }

    /// Points all three roles at the System strip's endpoint. False when
    /// nothing could be written.
    fn take_over(&mut self) -> bool {
        if !self.policy.takeover_available() {
            log::info!("takeover skipped: the default-endpoint interface is unavailable");
            return false;
        }
        let Some(key) = self.system_strip() else {
            log::info!("takeover: no virtual strip to take over with");
            return false;
        };
        let Some(id) = self.listed_id(&key) else {
            log::warn!("takeover skipped: {key} is not listed by Windows");
            return false;
        };
        self.policy.set_default(&id, &Role::ALL)
    }

    /// Gives each role back its remembered hardware default; a role with
    /// none is left as it is.
    fn give_back(&mut self) -> bool {
        if !self.policy.takeover_available() {
            log::info!("giving back the default output skipped: the default-endpoint interface is unavailable");
            return false;
        }
        // One request per remembered endpoint, with its roles.
        let mut by_id: Vec<(String, Vec<Role>)> = Vec::new();
        for r in Role::ALL {
            let Some(id) = self.render_defaults[r.index()].clone() else { continue };
            match by_id.iter_mut().find(|(i, _)| *i == id) {
                Some((_, roles)) => roles.push(r),
                None => by_id.push((id, vec![r])),
            }
        }
        by_id.iter().all(|(id, roles)| self.policy.set_default(id, roles))
    }

    fn follow_takeover(&mut self) {
        if !self.take_default_output {
            return;
        }
        if self.system_strip().is_some() {
            self.refresh_listing();
            self.take_over();
        } else if self.give_back() {
            self.take_default_output = false;
        }
    }

    // =======================================================================
    // Building and whole-mixer changes (chapter 20 §11, chapter 70 §2.2)
    // =======================================================================

    fn initial_build(&mut self) {
        let start = self.store.startup_profile();
        // A restored profile was written back from the backup first, so its
        // held keys are read from the file either way.
        self.held = if start.profile.is_some() { self.store.load_held(&start.name) } else { HeldRoutes::new() };
        let devices = self.devices();
        let (layout, routes, mini) = match start.profile {
            Some(p) => (
                Layout { strips: p.strips, buses: p.buses, order: p.order, take_default_output: p.take_default_output },
                p.app_routes,
                p.mini_mode,
            ),
            None => {
                let (strips, buses) = starter_layout(Shape::Full, &devices);
                (Layout { strips, buses, order: RackOrder::default(), take_default_output: false }, AppRoutes::new(), false)
            }
        };
        self.profile_name = start.name;
        self.app_routes = routes;
        self.mini_mode = mini;
        let migration = self.store.migrate_legacy_routes(&self.profile_name, &mut self.app_routes);
        // Where routing works, held choices take effect from this start: the
        // keys are cleared before the first build, which saves the profile.
        if self.policy.routing_available() && !self.held.is_empty() {
            log::info!("per-app routing is available: {} held choices released", self.held.len());
            self.held.clear();
        }
        self.install_layout(layout);
        self.build(&BTreeSet::new());
        if migration.found {
            if let Err(e) = self.store.retire_legacy_routes() {
                log::warn!("could not retire the legacy app-route file: {e}");
            }
        }
    }

    fn install_layout(&mut self, layout: Layout) {
        let strip_ids: Vec<u32> = layout.strips.iter().map(|s| s.id).collect();
        let bus_ids: Vec<BusId> = layout.buses.iter().map(|b| b.id).collect();
        self.mixer.order = prune(&layout.order, &strip_ids, &bus_ids);
        self.mixer.strips = layout.strips;
        self.mixer.buses = layout.buses;
        self.take_default_output = layout.take_default_output;
        for s in &mut self.mixer.strips {
            s.solo = false;
        }
    }

    /// Builds the installed layout; endpoints in `kept` stay as they are.
    fn build(&mut self, kept: &BTreeSet<String>) {
        let _ = kept;
        self.take_default_for_waiting();
        self.steps.enter(StartStep::LoadingModules);
        self.sync_endpoints();
        self.refresh_online();
        self.steps.enter(StartStep::RoutesAndLinks);
        self.send_mixer();
        self.queue_remembered_placements();
        self.built = true;
        self.steps.enter(StartStep::Settling);
        self.settle();
        self.resolve_pending_moves();
        if self.take_default_output && !self.take_over() {
            // Nothing could be written: the flag keeps its value.
        }
        self.steps.enter(StartStep::Saving);
        self.save_now();
        self.steps.enter(StartStep::FirstSnapshot);
        self.full_snapshot();
    }

    fn send_mixer(&mut self) {
        self.audio.send(AudioChange::Mixer { strips: self.mixer.strips.clone(), buses: self.mixer.buses.clone() });
    }

    /// The endpoints of the current mixer a layout keeps: same key, kind
    /// and friendly name (the keep rule, chapter 20 §11.1).
    fn kept_for(&self, layout: &Layout, keep_nothing: bool) -> BTreeSet<String> {
        if keep_nothing {
            return BTreeSet::new();
        }
        let wanted = Self::wanted_for(&layout.strips, &layout.buses);
        self.endpoints
            .iter()
            .filter(|(k, e)| wanted.iter().any(|(wk, kind, name)| wk == *k && *kind == e.kind && *name == e.name))
            .map(|(k, _)| k.clone())
            .collect()
    }

    fn visible_keys(strips: &[StripState], buses: &[BusState]) -> Vec<String> {
        Self::wanted_for(strips, buses).into_iter().map(|(k, _, _)| k).collect()
    }

    /// Starts a whole-mixer change (chapter 20 §11.3, with the hold endpoint
    /// of chapter 70 §2.2).
    fn start_change(&mut self, layout: Layout, keep_nothing: bool) {
        if let Some(c) = &mut self.change {
            if c.state != ChangeState::Rebuilt {
                c.layout = layout;
                c.keep_nothing |= keep_nothing;
                return;
            }
            self.end_change();
        }
        // Who is where right now decides who is parked.
        self.refresh_listing();
        self.refresh_sessions();
        let kept = self.kept_for(&layout, keep_nothing);
        let leaving: Vec<String> = Self::visible_keys(&self.mixer.strips, &self.mixer.buses)
            .into_iter()
            .filter(|k| !kept.contains(k) && self.endpoints.contains_key(k))
            .collect();
        let parked: Vec<(u32, String)> = self
            .sessions
            .values()
            .map(|r| (r.id, self.target_of(r)))
            .filter(|(_, t)| leaving.contains(t))
            .collect();
        // Held whether or not the change parks: either way nothing can send
        // the program back.
        self.hold_removed(&leaving);
        // Parking works only by making the hold endpoint the default.
        if parked.is_empty() || !self.policy.takeover_available() {
            self.rebuild(layout, keep_nothing, Vec::new());
            return;
        }
        let hold = hold_sink();
        if !self.create_endpoint(&hold, EndpointKind::Render, HOLD_LABEL) {
            // Not even a busy hold key is waited for: the change goes on
            // without parking.
            self.waiting.remove(&hold);
            self.rebuild(layout, keep_nothing, Vec::new());
            return;
        }
        self.change = Some(Change { layout, keep_nothing, parked, state: ChangeState::WaitingForHold, clock: Instant::now() });
        self.next_change_poll = Instant::now() + self.timing.change_poll;
    }

    /// At every whole-mixer change, before any parking, the app-level key of
    /// every program with a settled session on an endpoint the change
    /// removes is held, in each direction it has sessions in, so that
    /// learning does not forget where it belongs once it ends elsewhere
    /// (chapter 70 §2.6; owner decision, 2026-11-22: "Hold every time"). The
    /// first such change of a launch is told as a routing command is.
    fn hold_removed(&mut self, leaving: &[String]) {
        if self.policy.routing_available() {
            return;
        }
        let now = Instant::now();
        let programs: BTreeSet<String> = self
            .sessions
            .values()
            .filter(|r| now.duration_since(r.first_seen) >= self.timing.young && leaving.contains(&self.target_of(r)))
            .filter_map(|r| r.program.clone())
            .collect();
        let mut held = Vec::new();
        for r in self.sessions.values() {
            if let Some(p) = r.program.as_ref().filter(|p| programs.contains(*p)) {
                let key = apps::route_key(kind_of(r.info.flow), p);
                if self.held.insert(key.clone()) {
                    held.push(key);
                }
            }
        }
        for key in &held {
            log::info!("the change holds {key}: its program is on an endpoint the change removes and cannot be moved back");
        }
        if !programs.is_empty() {
            self.policy.routing_asked();
        }
    }

    fn parking(&self) -> bool {
        self.change.as_ref().is_some_and(|c| c.state != ChangeState::Rebuilt)
    }

    fn on_hold(&self, session: u32) -> bool {
        self.session_by_id(session).is_some_and(|r| self.target_of(r) == hold_sink())
    }

    fn poll_change(&mut self) {
        self.refresh_listing();
        self.refresh_sessions();
        let Some(c) = &self.change else { return };
        let (state, elapsed) = (c.state, c.clock.elapsed());
        match state {
            ChangeState::WaitingForHold => {
                if let Some(id) = self.listed_id(&hold_sink()) {
                    // Programs that follow the default go to the hold endpoint.
                    self.policy.set_default(&id, &Role::ALL);
                    log::info!("parking for profile {:?}: the hold endpoint is now the default", self.profile_name);
                    if let Some(c) = &mut self.change {
                        c.state = ChangeState::Moving;
                    }
                } else if elapsed >= self.timing.hold_wait {
                    self.rebuild_from_change();
                }
            }
            ChangeState::Moving => {
                let all_there = c.parked.iter().all(|(s, _)| self.session_by_id(*s).is_none() || self.on_hold(*s));
                if all_there || elapsed >= self.timing.hold_wait {
                    self.rebuild_from_change();
                }
            }
            ChangeState::Rebuilt => {
                let none_left = c.parked.iter().all(|(s, _)| !self.on_hold(*s));
                if none_left || elapsed >= self.timing.hold_linger {
                    self.end_change();
                }
            }
        }
    }

    fn rebuild_from_change(&mut self) {
        let Some(c) = &mut self.change else { return };
        let (layout, keep_nothing, parked) = (c.layout.clone(), c.keep_nothing, c.parked.clone());
        c.state = ChangeState::Rebuilt;
        c.clock = Instant::now();
        self.rebuild(layout, keep_nothing, parked);
        // The default leaves the hold endpoint: to the System strip while the
        // takeover is on, else back to the hardware.
        if !(self.take_default_output && self.take_over()) {
            self.give_back();
        }
    }

    fn end_change(&mut self) {
        if self.change.take().is_some() {
            self.remove_endpoint(&hold_sink());
        }
    }

    /// The rebuild proper (chapter 20 §11.4).
    fn rebuild(&mut self, layout: Layout, keep_nothing: bool, parked: Vec<(u32, String)>) {
        // (a) Takeover first.
        if self.take_default_output && !layout.take_default_output && self.give_back() {
            self.take_default_output = false;
        }
        let kept = self.kept_for(&layout, keep_nothing);
        let new_keys = Self::visible_keys(&layout.strips, &layout.buses);
        let old_keys = Self::visible_keys(&self.mixer.strips, &self.mixer.buses);
        // (b) Programs follow their devices; parked ones return where they were.
        let follow: Vec<(u32, String)> = self
            .sessions
            .values()
            .map(|r| (r.id, self.target_of(r)))
            .filter(|(_, t)| old_keys.contains(t) && new_keys.contains(t))
            .collect();
        self.pending_moves.extend(follow);
        for (s, dev) in &parked {
            if new_keys.contains(dev) {
                self.pending_moves.insert(*s, dev.clone());
            }
        }
        // (c) Endpoints not kept go before any new one is created.
        let drop: Vec<String> = self.endpoints.keys().filter(|k| !kept.contains(*k) && **k != hold_sink()).cloned().collect();
        log::info!("rebuilding profile {:?}: removing {} endpoints, keeping {}", self.profile_name, drop.len(), kept.len());
        for key in drop {
            self.remove_endpoint(&key);
        }
        self.install_layout(layout);
        self.build(&kept);
    }

    // =======================================================================
    // Learning (chapter 20 §12.6 as chapter 70 §2.6 maps it)
    // =======================================================================

    fn learn(&mut self) {
        // Nothing is learned while the root device is gone: Windows has moved
        // the programs off the endpoints that went (chapter 70 §2.1).
        if !self.built || self.change.is_some() || self.root_quiet {
            return;
        }
        let available: Vec<String> = Self::visible_keys(&self.mixer.strips, &self.mixer.buses)
            .into_iter()
            .filter(|k| self.endpoints.contains_key(k))
            .collect();
        let strips: Vec<String> = self
            .mixer
            .strips
            .iter()
            .filter(|s| s.kind == StripKind::Virtual)
            .map(|s| strip_nodes(s.id, s.kind).base)
            .filter(|k| self.endpoints.contains_key(k))
            .collect();
        let is_available = |n: &str| available.iter().any(|a| a == n);
        let now = Instant::now();
        let mut changed = self.release_held(&is_available);
        let mut verdicts: BTreeMap<String, Vec<(u32, Option<String>)>> = BTreeMap::new();
        let mut per_stream: Vec<(String, String)> = Vec::new();
        for r in self.sessions.values() {
            if self.pending_moves.contains_key(&r.id) || now.duration_since(r.first_seen) < self.timing.young {
                continue;
            }
            // A held program is left out entirely, so where Windows really
            // plays it changes neither the choice nor its absence.
            if r.program.as_ref().is_some_and(|p| self.held.contains(&apps::route_key(kind_of(r.info.flow), p))) {
                continue;
            }
            let target = self.target_of(r);
            // A playback session off the strips would be moved on Linux and
            // not learned from; here it is not moved, and still not learned
            // from, so its entries are kept.
            if r.info.flow == Flow::Render && !strips.contains(&target) {
                continue;
            }
            // Sitting somewhere only because its remembered device is
            // missing teaches nothing.
            let remembers = self.home_of(r, |_| true).is_some();
            if remembers && self.home_of(r, is_available).is_none() {
                continue;
            }
            if let Some(key) = Self::stream_key(r) {
                per_stream.push((key, target.clone()));
            }
            if let Some(p) = &r.program {
                verdicts.entry(apps::route_key(kind_of(r.info.flow), p)).or_default().push((r.id, Some(target)));
            }
        }
        for (key, target) in per_stream {
            changed |= app_routes::observe(&mut self.app_routes, &key, Some(&target), is_available);
        }
        for (key, streams) in verdicts {
            let on_ours =
                streams.iter().filter(|(_, t)| t.as_deref().is_some_and(is_available)).max_by_key(|(id, _)| *id).map(|(_, t)| t.clone());
            let verdict = on_ours.unwrap_or_else(|| {
                streams.iter().filter(|(_, t)| t.is_some()).min_by_key(|(id, _)| *id).and_then(|(_, t)| t.clone())
            });
            changed |= app_routes::observe(&mut self.app_routes, &key, verdict.as_deref(), is_available);
        }
        if changed {
            self.dirty = true;
        }
    }

    /// While routing is unavailable a held key is released only when every
    /// settled session of the program in that direction is where it belongs,
    /// because Windows or the user put it there. A key held as none (no
    /// app-level entry) is never released this way (chapter 70 §2.6).
    fn release_held(&mut self, is_available: &dyn Fn(&str) -> bool) -> bool {
        if self.held.is_empty() {
            return false;
        }
        let now = Instant::now();
        let mut released = Vec::new();
        for key in &self.held {
            if !self.app_routes.contains_key(key) {
                continue;
            }
            let settled: Vec<&SessionRec> = self
                .sessions
                .values()
                .filter(|r| now.duration_since(r.first_seen) >= self.timing.young)
                .filter(|r| r.program.as_ref().is_some_and(|p| apps::route_key(kind_of(r.info.flow), p) == *key))
                .collect();
            if !settled.is_empty() && settled.iter().all(|r| self.home_of(r, is_available) == Some(self.target_of(r))) {
                released.push(key.clone());
            }
        }
        for key in &released {
            self.held.remove(key);
            log::info!("{key} released: its program is back where it belongs");
        }
        !released.is_empty()
    }

    // =======================================================================
    // Mini strips and meters (chapter 70 §2.6)
    // =======================================================================

    /// Sessions on a mini strip's endpoint whose program is known:
    /// (token, strip, program).
    fn mini_sessions(&self) -> Vec<(u64, u32, String)> {
        let minis: Vec<(u32, String)> = self
            .mixer
            .strips
            .iter()
            .filter(|s| s.mini && s.kind == StripKind::Virtual)
            .map(|s| (s.id, strip_nodes(s.id, s.kind).base))
            .collect();
        let mut out = Vec::new();
        for (token, r) in &self.sessions {
            if r.info.flow != Flow::Render {
                continue;
            }
            let target = self.target_of(r);
            let Some((strip, _)) = minis.iter().find(|(_, k)| *k == target) else { continue };
            let Some(p) = &r.program else { continue };
            out.push((*token, *strip, p.clone()));
        }
        out
    }

    /// Per-app gains as session volumes: written only when the value
    /// changes; a session that stops qualifying is set back to 1 once.
    fn update_minis(&mut self) {
        let wanted = self.mini_sessions();
        let tokens: Vec<u64> = self.sessions.keys().copied().collect();
        for token in tokens {
            let want = wanted.iter().find(|(t, _, _)| *t == token).and_then(|(_, strip, app)| {
                // Windows takes 0 … 1: above 0 dB is applied as 0 dB.
                self.mixer.strip(*strip).and_then(|s| s.app_gains.get(app)).map(|db| volume_gain(*db).min(1.0))
            });
            let had = self.sessions.get(&token).and_then(|r| r.volume);
            let write = match (want, had) {
                (Some(g), h) if h != Some(g) => Some(g),
                (None, Some(_)) => Some(1.0),
                _ => None,
            };
            if let Some(g) = write {
                self.sessions_src.set_volume(token, g);
                if let Some(r) = self.sessions.get_mut(&token) {
                    r.volume = want;
                }
            }
        }
    }

    fn meter_tick(&mut self) {
        if !self.built {
            return;
        }
        self.refresh_lists();
        self.update_minis();
        let (strips, buses) = self.audio.drain_meters();
        let mut per_stream = Vec::new();
        for (token, strip, app) in self.mini_sessions() {
            let Some([l, r]) = self.sessions_src.peaks(token) else { continue };
            let (l, r) = (to_dbfs(l as f64), to_dbfs(r as f64));
            // Windows gives peaks only: the RMS values are the peaks.
            per_stream.push(StreamLevels { strip, app, levels: [l, r, l, r] });
        }
        per_stream.retain(|s| s.levels.iter().any(|v| *v > FLOOR_DB));
        let pad = |mut v: Vec<Levels>, n: usize| {
            v.resize(n, silent());
            v
        };
        let frame = MeterFrame {
            seq: self.frames.take(),
            strips: pad(strips, self.mixer.strips.len()),
            buses: pad(buses, self.mixer.buses.len()),
            apps: app_entries(&per_stream),
        };
        self.send(EngineEvent::Meters(frame));
    }

    fn slow_tick(&mut self) {
        if !self.built {
            return;
        }
        self.refresh_sessions();
        self.learn();
        self.update_minis();
        if self.dirty {
            self.save_now();
        }
    }

    // =======================================================================
    // State, snapshots and saving
    // =======================================================================

    /// Which hardware strips and A buses wait for their stream: listed, so
    /// online to the audio thread (which opens streams only for those), but
    /// shown offline until the open answers (WIN-31).
    fn waiting_streams(&self) -> std::collections::HashSet<Target> {
        let strips = self
            .mixer
            .strips
            .iter()
            .filter(|s| s.kind == StripKind::Hardware && s.online)
            .map(|s| Target::Strip(s.id));
        let buses = self.mixer.buses.iter().filter(|b| b.id.is_a() && b.online && b.target_hw_key.is_some()).map(|b| Target::Bus(b.id));
        strips.chain(buses).filter(|t| self.audio.stream_open(*t) == Some(false)).collect()
    }

    fn state(&self) -> AppState {
        let waiting = self.waiting_streams();
        let mut strips = self.mixer.strips.clone();
        for s in strips.iter_mut().filter(|s| waiting.contains(&Target::Strip(s.id))) {
            s.online = false;
        }
        let mut buses = self.mixer.buses.clone();
        for b in buses.iter_mut().filter(|b| waiting.contains(&Target::Bus(b.id))) {
            b.online = false;
        }
        AppState {
            strips,
            buses,
            devices: self.devices_sent.clone(),
            streams: self.streams_sent.clone(),
            apps: self.apps_sent.clone(),
            // Not kept on Windows yet (chapter 20 §12.9).
            quiet_apps: Vec::new(),
            profile_name: self.profile_name.clone(),
            profiles: self.profiles_sent.clone(),
            take_default_output: self.take_default_output,
            mini_mode: self.mini_mode,
            order: self.mixer.order.clone(),
        }
    }

    fn full_snapshot(&mut self) {
        if !self.built {
            return;
        }
        self.refresh_sessions();
        self.devices_sent = self.device_list();
        self.profiles_sent = self.store.list_profiles();
        self.streams_sent = self.stream_list();
        self.apps_sent = self.app_list();
        if !self.root_quiet {
            self.dirty = true;
        }
        let state = self.state();
        self.send(EngineEvent::State(state));
    }

    fn profile(&self) -> Profile {
        let strip_ids: Vec<u32> = self.mixer.strips.iter().map(|s| s.id).collect();
        let bus_ids: Vec<BusId> = self.mixer.buses.iter().map(|b| b.id).collect();
        Profile {
            take_default_output: self.take_default_output,
            mini_mode: self.mini_mode,
            strips: self.mixer.strips.clone(),
            buses: self.mixer.buses.clone(),
            order: prune(&self.mixer.order, &strip_ids, &bus_ids),
            app_routes: self.app_routes.clone(),
        }
    }

    fn save_now(&mut self) {
        if !self.built || self.parking() {
            return;
        }
        self.learn();
        let p = self.profile();
        match self.store.save_profile_held(&self.profile_name, &p, &self.held) {
            Ok(()) => {
                self.dirty = false;
                self.last_saved = Some(p);
            }
            Err(e) => log::error!("saving profile {:?} failed: {e}", self.profile_name),
        }
    }

    /// Carries out what a mixer change asks for. Parameter writes reach the
    /// audio thread with the mixer itself.
    fn apply(&mut self, o: Outcome) {
        self.sync_endpoints();
        self.refresh_online();
        self.send_mixer();
        match o.save {
            Save::Now => self.save_now(),
            Save::Debounce => self.dirty = true,
            Save::No => {}
        }
        if o.snapshot {
            self.full_snapshot();
        }
    }

    // =======================================================================
    // Commands (chapter 30 §3)
    // =======================================================================

    fn command(&mut self, cmd: EngineCommand) {
        let devices = self.devices();
        match cmd {
            EngineCommand::SetGain { target, db } => {
                let o = self.mixer.set_gain(target, db);
                self.apply(o);
            }
            EngineCommand::SetMute { target, on } => {
                let o = self.mixer.set_mute(target, on);
                self.apply(o);
            }
            EngineCommand::SetSolo { strip, on } => {
                let o = self.mixer.set_solo(strip, on);
                self.apply(o);
            }
            EngineCommand::SetRoute { strip, bus, on } => {
                let o = self.mixer.set_route(strip, bus, on);
                self.apply(o);
            }
            EngineCommand::SetGate { strip, gate } => {
                let o = self.mixer.set_gate(strip, gate);
                self.apply(o);
            }
            EngineCommand::SetComp { strip, comp } => {
                let o = self.mixer.set_comp(strip, comp);
                self.apply(o);
            }
            EngineCommand::SetEq { strip, eq } => {
                let o = self.mixer.set_eq(strip, eq);
                self.apply(o);
            }
            EngineCommand::SetLimiter { bus, limiter } => {
                let o = self.mixer.set_limiter(bus, limiter);
                self.apply(o);
            }
            EngineCommand::SetStripDevice { strip, device } => {
                let o = self.mixer.set_strip_device(strip, device, &devices);
                self.apply(o);
            }
            EngineCommand::SetBusTarget { bus, device } => {
                let o = self.mixer.set_bus_target(bus, device, &devices);
                self.apply(o);
            }
            EngineCommand::SetDefaultOutput { on } => {
                if on {
                    if self.take_over() {
                        self.take_default_output = true;
                    }
                } else if self.give_back() {
                    self.take_default_output = false;
                }
                self.full_snapshot();
            }
            EngineCommand::SetMetersEnabled { on } => {
                if on && !self.meters_enabled {
                    // What accumulated while off is thrown away.
                    let _ = self.audio.drain_meters();
                    for t in self.sessions.keys().copied().collect::<Vec<_>>() {
                        let _ = self.sessions_src.peaks(t);
                    }
                    let _ = self.frames.take();
                    self.next_meter = Instant::now() + self.timing.meter;
                }
                self.meters_enabled = on;
            }
            EngineCommand::SetLabel { target, label } => {
                if !self.mixer.has(target) {
                    self.full_snapshot();
                    return;
                }
                let visible = match target {
                    cachyq_protocol::Target::Strip(id) => {
                        self.mixer.strip(id).filter(|s| s.kind == StripKind::Virtual).map(|s| strip_nodes(id, s.kind).base)
                    }
                    cachyq_protocol::Target::Bus(id) => (!id.is_a()).then(|| bus_nodes(id).base),
                };
                let (o, recreate) = self.mixer.set_label(target, &label);
                if recreate {
                    // Programs on the endpoint are noted to come back once
                    // the recreated endpoint is listed.
                    if let Some(key) = visible {
                        let on: Vec<u32> = self.sessions.values().filter(|r| self.target_of(r) == key).map(|r| r.id).collect();
                        for id in on {
                            self.pending_moves.insert(id, key.clone());
                        }
                    }
                }
                self.apply(o);
            }
            EngineCommand::AddStrip { kind, mini } => {
                let o = self.mixer.add_strip(kind, mini, &devices);
                self.apply(o);
            }
            EngineCommand::RemoveStrip { strip } => {
                let o = self.mixer.remove_strip(strip);
                let snapshot = o.snapshot;
                self.apply(Outcome { snapshot: false, ..o });
                self.follow_takeover();
                if snapshot {
                    self.full_snapshot();
                }
            }
            EngineCommand::AddBusPair => {
                let o = self.mixer.add_bus_pair(&devices);
                self.apply(o);
            }
            EngineCommand::AddBus { bus } => {
                let o = self.mixer.add_bus(bus, &devices);
                self.apply(o);
            }
            EngineCommand::RemoveBusPair { n } => {
                let o = self.mixer.remove_bus_pair(n);
                self.apply(o);
            }
            EngineCommand::RemoveBus { bus } => {
                let o = self.mixer.remove_bus(bus);
                self.apply(o);
            }
            EngineCommand::SetAppGain { strip, app, db } => {
                let o = self.mixer.set_app_gain(strip, &app, db);
                self.apply(o);
                self.update_minis();
            }
            EngineCommand::ResetStrip { strip } => {
                let o = self.mixer.reset_strip(strip);
                self.apply(o);
            }
            EngineCommand::SetOrder { order } => {
                if self.parking() {
                    return;
                }
                let strip_ids: Vec<u32> = self.mixer.strips.iter().map(|s| s.id).collect();
                let bus_ids: Vec<BusId> = self.mixer.buses.iter().map(|b| b.id).collect();
                self.mixer.order = prune(&order, &strip_ids, &bus_ids);
                self.save_now();
                self.full_snapshot();
            }
            EngineCommand::MoveStream { stream, target } => self.move_stream(stream, &target),
            EngineCommand::ReleaseStream { stream } => self.release_stream(stream),
            EngineCommand::AssignApp { app, kind, target } => {
                self.policy.routing_asked();
                log::info!("assign {app} ({kind:?}) to {target:?}: remembered; per-app routing is unavailable, nothing moves");
                self.assign_app(&app, kind, target);
            }
            EngineCommand::LoadProfile { name } => self.load_profile(&name),
            EngineCommand::SaveProfileAs { name } => self.save_as(&name),
            EngineCommand::NewProfile { name, mini } => self.new_profile(&name, mini),
            EngineCommand::DeleteProfile { name } => self.delete_profile(&name),
            EngineCommand::RenameProfile { from, to } => self.rename_profile(&from, &to),
            EngineCommand::SetMiniMode { on } => {
                if self.parking() {
                    return;
                }
                if self.mini_mode != on {
                    self.mini_mode = on;
                    self.save_now();
                }
                self.full_snapshot();
            }
            EngineCommand::RestartEngine => {
                self.save_now();
                let layout = self.current_layout();
                self.start_change(layout, true);
            }
            EngineCommand::ResetMixer => {
                if devices.sinks.is_empty() {
                    return;
                }
                let shape = if self.mini_mode { Shape::Mini } else { Shape::Full };
                let (strips, buses) = starter_layout(shape, &devices);
                self.start_change(Layout { strips, buses, order: RackOrder::default(), take_default_output: false }, false);
            }
            EngineCommand::Shutdown => self.shutdown(),
        }
    }

    fn current_layout(&self) -> Layout {
        Layout {
            strips: self.mixer.strips.clone(),
            buses: self.mixer.buses.clone(),
            order: self.mixer.order.clone(),
            take_default_output: self.take_default_output,
        }
    }

    /// Whether `target` can take a session of this flow: a render endpoint
    /// for playback, a capture endpoint for recording. Windows has no
    /// monitor a program could record (chapter 70 §2.6).
    fn fits(&self, flow: Flow, target: &str) -> bool {
        let strip_keys = || {
            self.mixer.strips.iter().filter(|s| s.kind == StripKind::Virtual).map(|s| strip_nodes(s.id, s.kind).base)
        };
        let b_keys = || self.mixer.buses.iter().filter(|b| !b.id.is_a()).map(|b| bus_nodes(b.id).base);
        match flow {
            Flow::Render => strip_keys().any(|k| k == target) || self.hardware_ids(Flow::Render).iter().any(|h| h == target),
            Flow::Capture => b_keys().any(|k| k == target) || self.hardware_ids(Flow::Capture).iter().any(|h| h == target),
        }
    }

    /// "Move stream": with per-app routing unavailable nothing moves; for a
    /// known program the memory is written as "assign app" writes it.
    fn move_stream(&mut self, stream: u32, target: &str) {
        self.policy.routing_asked();
        let Some(r) = self.session_by_id(stream) else {
            log::warn!("move refused: no session {stream}");
            return;
        };
        let flow = r.info.flow;
        let program = r.program.clone();
        if !self.fits(flow, target) {
            log::warn!("move refused: session {stream} ({flow:?}) cannot go to {target}");
            return;
        }
        log::info!("move of session {stream} to {target}: per-app routing is unavailable, nothing moves");
        if let Some(app) = program {
            self.assign_app(&app, kind_of(flow), Some(target.to_owned()));
        }
    }

    fn release_stream(&mut self, stream: u32) {
        self.policy.routing_asked();
        let Some(r) = self.session_by_id(stream) else { return };
        let (flow, program) = (r.info.flow, r.program.clone());
        log::info!("release of session {stream}: per-app routing is unavailable, nothing moves");
        if let Some(app) = program {
            self.assign_app(&app, kind_of(flow), None);
        }
    }

    /// Writes the app-level entry, and the per-stream entry of each of the
    /// program's sessions in that direction, as "assign app" does (chapter 20
    /// §12.4, §12.8). The sessions count as young again.
    fn assign_app(&mut self, app: &str, kind: StreamKind, target: Option<String>) {
        let key = apps::route_key(kind, app);
        // Nothing can move the program now, so the choice is held until a
        // start where routing works; held with no entry means "none".
        if !self.policy.routing_available() {
            self.held.insert(key.clone());
        }
        match &target {
            Some(t) => {
                self.app_routes.insert(key, t.clone());
            }
            None => {
                self.app_routes.remove(&key);
            }
        }
        let mut keys = Vec::new();
        for r in self.sessions.values_mut() {
            if kind_of(r.info.flow) != kind || r.program.as_deref() != Some(app) {
                continue;
            }
            r.first_seen = Instant::now();
            keys.extend(Self::stream_key(r));
        }
        for k in keys {
            match &target {
                Some(t) => self.app_routes.insert(k, t.clone()),
                None => self.app_routes.remove(&k),
            };
        }
        self.dirty = true;
        self.refresh_lists();
    }

    fn load_profile(&mut self, name: &str) {
        if name == self.profile_name || !valid_profile_name(name) {
            return;
        }
        let p = match self.store.load_profile(name) {
            Ok(p) => p,
            Err(e) => {
                log::warn!("profile {name:?} could not be loaded: {e}");
                self.full_snapshot();
                return;
            }
        };
        self.save_now();
        self.open(name, p);
    }

    fn open(&mut self, name: &str, p: Profile) {
        self.held = self.store.load_held(name);
        self.profile_name = name.to_owned();
        self.app_routes = p.app_routes;
        self.mini_mode = p.mini_mode;
        let layout = Layout { strips: p.strips, buses: p.buses, order: p.order, take_default_output: p.take_default_output };
        self.start_change(layout, false);
    }

    fn save_as(&mut self, name: &str) {
        let name = name.trim();
        if !valid_profile_name(name) {
            return;
        }
        let mut existing = self.store.list_profiles();
        existing.push(self.profile_name.clone());
        if name_taken(name, &existing) {
            self.full_snapshot();
            return;
        }
        self.profile_name = name.to_owned();
        self.save_now();
        self.full_snapshot();
    }

    fn new_profile(&mut self, name: &str, mini: bool) {
        let name = name.trim();
        let mut existing = self.store.list_profiles();
        existing.push(self.profile_name.clone());
        let name = if name.is_empty() {
            next_default_name(&existing)
        } else {
            if !valid_profile_name(name) {
                return;
            }
            if name_taken(name, &existing) {
                self.full_snapshot();
                return;
            }
            name.to_owned()
        };
        let devices = self.devices();
        let (strips, buses) = starter_layout(if mini { Shape::Mini } else { Shape::Full }, &devices);
        self.save_now();
        self.profile_name = name;
        self.app_routes = AppRoutes::new();
        self.held.clear();
        self.mini_mode = mini;
        self.start_change(Layout { strips, buses, order: RackOrder::default(), take_default_output: false }, false);
    }

    fn delete_profile(&mut self, name: &str) {
        if name != self.profile_name {
            if valid_profile_name(name) {
                if let Err(e) = self.store.delete_profile(name) {
                    log::warn!("deleting profile {name:?} failed: {e}");
                }
            } else {
                log::warn!("not deleting {name:?}: not a valid profile name");
            }
            self.full_snapshot();
            return;
        }
        let replacement = self
            .store
            .list_profiles()
            .into_iter()
            .filter(|n| n != name)
            .find_map(|n| self.store.load_profile(&n).ok().map(|p| (n, p)));
        let devices = self.devices();
        if replacement.is_none() && devices.sinks.is_empty() {
            return;
        }
        if let Err(e) = self.store.delete_profile(name) {
            log::warn!("deleting profile {name:?} failed: {e}");
            self.full_snapshot();
            return;
        }
        self.dirty = false;
        match replacement {
            Some((n, p)) => self.open(&n, p),
            None => {
                let fresh = next_default_name(&self.store.list_profiles());
                let (strips, buses) = starter_layout(Shape::Full, &devices);
                self.profile_name = fresh;
                self.app_routes = AppRoutes::new();
                self.held.clear();
                self.mini_mode = false;
                self.start_change(Layout { strips, buses, order: RackOrder::default(), take_default_output: false }, false);
            }
        }
    }

    fn rename_profile(&mut self, from: &str, to: &str) {
        let to = to.trim();
        if self.parking() {
            self.full_snapshot();
            return;
        }
        let open = from == self.profile_name;
        if open {
            self.save_now();
        }
        match self.store.rename_profile(from, to) {
            Ok(_) => {
                if open {
                    self.profile_name = to.to_owned();
                    if let Err(e) = self.store.save_config(&Config { last_profile: to.to_owned() }) {
                        log::error!("could not update the configuration file: {e}");
                    }
                }
            }
            Err(e) => log::warn!("renaming profile {from:?} to {to:?} refused: {e:?}"),
        }
        self.full_snapshot();
    }

    /// The shutdown command on Windows (chapter 70 §1.3): save and back up,
    /// stop the audio thread, remove every endpoint, wait up to 2 s for the
    /// removals to complete, close the handle. The event stream ends after.
    fn shutdown(&mut self) {
        self.steps.enter(StartStep::ShuttingDown);
        if self.built && !self.parking() {
            self.save_now();
            if let Some(p) = &self.last_saved {
                if let Err(e) = self.store.write_backup_held(&self.profile_name, p, &self.held) {
                    log::error!("writing the backup copy failed: {e}");
                }
            }
        }
        self.audio_stopped = true;
        self.audio.send(AudioChange::Stop);
        self.change = None;
        self.waiting.clear();
        let live: Vec<u32> = std::mem::take(&mut self.endpoints).into_values().map(|e| e.number).collect();
        self.removing.extend(live);
        if self.handle_open {
            match self.driver.remove_all() {
                Ok(n) => log::info!("removing every endpoint: {n} removals started"),
                Err(e) => log::warn!("remove all: {e}"),
            }
            self.wait_for_removals();
            self.close_handle();
        }
        self.quit = true;
    }

    fn wait_for_removals(&mut self) {
        let deadline = Instant::now() + self.timing.removal_wait;
        let mut pending = std::mem::take(&mut self.removing);
        loop {
            // A number the driver no longer knows has completed too.
            pending.retain(|n| self.driver.status(*n).is_ok_and(|s| s.removed == 0));
            if pending.is_empty() {
                return;
            }
            if Instant::now() >= deadline {
                log::warn!("{} endpoint removals still pending after {:?}: {pending:?}", pending.len(), self.timing.removal_wait);
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cut_at_63_units_on_a_character_boundary() {
        assert_eq!(endpoint_name("Discord"), "Discord");
        let long = "y".repeat(70);
        assert_eq!(endpoint_name(&long).encode_utf16().count(), 63);
        // 62 units; the note takes two more and does not fit.
        let s = format!("{}🎵", "x".repeat(62));
        assert_eq!(endpoint_name(&s), "x".repeat(62));
        assert_eq!(cut_units("ab", 0), "");
        assert_eq!(cut_units("aé", 2), "aé");
    }

    #[test]
    fn session_programs_are_cleaned_like_linux_binaries() {
        assert_eq!(session_program("Discord.exe"), "discord");
        assert_eq!(session_program("C:\\Program Files\\Steam\\steamwebhelper.exe"), "steam");
        assert_eq!(session_program("firefox.EXE"), "firefox");
        assert_eq!(session_program("tool"), "tool");
    }
}

/// The test-only switch that makes an engine stuck (a debug build only).
pub const HANG_OPEN_VAR: &str = "CACHYQ_TEST_HANG_OPEN";

/// Whether the stuck-engine switch is thrown: `CACHYQ_TEST_HANG_OPEN=1`
/// together with `CACHYQ_TEST_DRIVER=1`, so a stray variable on a user's
/// machine changes nothing.
pub fn hang_asked(hang_open: Option<&str>, test_driver: Option<&str>) -> bool {
    hang_open == Some("1") && test_driver == Some("1")
}

/// **Test only**, for the shell's stuck-engine check on Windows (chapter 30
/// §7.17, chapter 70 §3.6): a debug build's engine thrown by the switch
/// stops for good at the step "opening the driver", before it touches the
/// driver, and never reads another command, so its event queue never ends.
#[cfg(debug_assertions)]
fn hang_if_asked() {
    let hang = std::env::var(HANG_OPEN_VAR).ok();
    let driver = std::env::var(crate::persist::TEST_DRIVER_VAR).ok();
    if hang_asked(hang.as_deref(), driver.as_deref()) {
        log::warn!("{HANG_OPEN_VAR}=1: the engine hangs while opening the driver (a test switch)");
        loop {
            thread::park();
        }
    }
}

/// The test-only switch that crashes the engine (a debug build only).
pub const ABORT_AFTER_VAR: &str = "CACHYQ_TEST_ABORT_AFTER_MS";

/// How long after reaching "running" the crash switch ends the process:
/// `CACHYQ_TEST_ABORT_AFTER_MS=N` (whole milliseconds) together with
/// `CACHYQ_TEST_DRIVER=1`, so a stray variable on a user's machine changes
/// nothing.
pub fn abort_after(abort_after_ms: Option<&str>, test_driver: Option<&str>) -> Option<Duration> {
    test_delay(abort_after_ms, test_driver)
}

/// A test switch's delay in whole milliseconds, only with `CACHYQ_TEST_DRIVER=1`.
fn test_delay(ms: Option<&str>, test_driver: Option<&str>) -> Option<Duration> {
    if test_driver != Some("1") {
        return None;
    }
    let ms = ms?;
    if ms.is_empty() || !ms.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // Longer than a week is a mistake, and would not fit on the clock.
    ms.parse::<u64>().ok().map(Duration::from_millis).filter(|d| *d <= TEST_DELAY_MOST)
}

/// The longest delay a test switch takes.
const TEST_DELAY_MOST: Duration = Duration::from_secs(7 * 24 * 3600);

/// **Test only**, for WIN-05's crash case (chapter 70): a debug build's
/// engine thrown by the switch calls `abort` N ms after it reaches
/// "running", with the endpoints created and the audio thread running, so
/// the process dies in the middle of an audio block without letting go of
/// anything; what the driver and Windows do about it is what is checked.
#[cfg(debug_assertions)]
fn abort_after_asked() -> Option<Duration> {
    let ms = std::env::var(ABORT_AFTER_VAR).ok();
    let driver = std::env::var(crate::persist::TEST_DRIVER_VAR).ok();
    let after = abort_after(ms.as_deref(), driver.as_deref())?;
    log::warn!("{ABORT_AFTER_VAR}: the engine will end the whole process {} ms after it starts running (a test switch)", after.as_millis());
    Some(after)
}

/// The test-only switch that stops the audio thread once (a debug build only).
pub const STALL_AFTER_VAR: &str = "CACHYQ_TEST_STALL_AFTER_MS";
/// How long the stall switch stops the audio thread: WIN-07's 200 ms.
pub const STALL_FOR: Duration = Duration::from_millis(200);

/// How long after reaching "running" the stall switch stops the audio
/// thread, once, for [`STALL_FOR`]: `CACHYQ_TEST_STALL_AFTER_MS=N` (whole
/// milliseconds) together with `CACHYQ_TEST_DRIVER=1`.
pub fn stall_after(stall_after_ms: Option<&str>, test_driver: Option<&str>) -> Option<Duration> {
    test_delay(stall_after_ms, test_driver)
}

/// **Test only**, for WIN-07 with the real engine (chapter 90): the audio
/// thread stands still for 200 ms, once, N ms after the engine reaches
/// "running"; the driver free-runs and the engine catches up as chapter 70
/// §1.6 and §2.4 say.
#[cfg(debug_assertions)]
fn stall_after_asked() -> Option<Duration> {
    let ms = std::env::var(STALL_AFTER_VAR).ok();
    let driver = std::env::var(crate::persist::TEST_DRIVER_VAR).ok();
    let after = stall_after(ms.as_deref(), driver.as_deref())?;
    log::warn!("{STALL_AFTER_VAR}: the audio thread will stand still for {} ms, {} ms after the engine starts running (a test switch)", STALL_FOR.as_millis(), after.as_millis());
    Some(after)
}

/// The test-only switch for WIN-10's soak (a debug build only).
pub const SOAK_EVERY_VAR: &str = "CACHYQ_TEST_SOAK_EVERY_S";
/// The steps of one soak cycle (add, rename, remove) are this far apart.
pub const SOAK_STEP: Duration = Duration::from_secs(5);

/// How often the soak switch runs its cycle: `CACHYQ_TEST_SOAK_EVERY_S=N`
/// (whole seconds, more than the cycle's own two steps) together with
/// `CACHYQ_TEST_DRIVER=1`.
pub fn soak_every(every_s: Option<&str>, test_driver: Option<&str>) -> Option<Duration> {
    let every = test_delay(every_s, test_driver)?.checked_mul(1000)?;
    (every > 2 * SOAK_STEP && every <= TEST_DELAY_MOST).then_some(every)
}

/// WIN-10's cycle: every period a virtual strip is added, renamed and
/// removed again, the first cycle one period after "running".
#[derive(Debug)]
struct SoakCycle {
    every: Duration,
    /// When the current cycle began (or the next one begins).
    begun: Instant,
    next: Instant,
    strip: Option<u32>,
    renamed: bool,
    count: u64,
}

impl SoakCycle {
    fn new(now: Instant, every: Duration) -> Self {
        SoakCycle { every, begun: now + every, next: now + every, strip: None, renamed: false, count: 0 }
    }

    /// The next cycle's start, one period after this one began (or at once
    /// if that has passed).
    fn started_at(&mut self, now: Instant) -> Instant {
        self.begun = (self.begun + self.every).max(now);
        self.begun
    }
}

/// **Test only**, for WIN-10 (chapter 90): every N seconds after the engine
/// reaches "running", a virtual strip is added, renamed and removed again,
/// 5 s apart, so a 24-hour soak needs no one at the window.
#[cfg(debug_assertions)]
fn soak_every_asked() -> Option<Duration> {
    let every = std::env::var(SOAK_EVERY_VAR).ok();
    let driver = std::env::var(crate::persist::TEST_DRIVER_VAR).ok();
    let every = soak_every(every.as_deref(), driver.as_deref())?;
    log::warn!("{SOAK_EVERY_VAR}: a virtual strip is added, renamed and removed every {} s (a test switch)", every.as_secs());
    Some(every)
}
