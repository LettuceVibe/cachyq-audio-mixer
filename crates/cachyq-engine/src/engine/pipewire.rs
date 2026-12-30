//! The PipeWire backend (chapter 20): the Linux engine thread.
//!
//! One thread owns the PipeWire connection, the live graph model and the
//! mixer state. Commands arrive on a channel attached to its loop; snapshots
//! and meter frames leave on an ordinary queue. Everything here runs on that
//! thread: callbacks only queue events, and `Engine` acts on them in order.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cachyq_protocol::product::APP_NAME;
use cachyq_protocol::{
    AppState, BusId, BusState, Device, EngineCommand, EngineEvent, Levels, MeterFrame, ProgramStream, RackOrder,
    StreamKind, StripKind, StripState, Target,
};
use pipewire as pw;

use crate::app_routes::{self, AppRoutes};
use crate::appname::{display_app, display_title};
use crate::apps::{self, ClientInfo, StreamLink};
use crate::placement;
use crate::program::program_binary;
use crate::devices::{hardware_devices, is_hardware, NodeInfo};
use crate::linking::{match_ports, Direction, Linker, Removal, RouteSet};
use crate::steps::{StartStep, StepRecord};
use crate::meter::{app_entries, Accumulator, FrameCounter, StreamLevels, FLOOR_DB};
use crate::mixer::{starter_layout, Devices, Mixer, Outcome, Save, Shape, Write};
use crate::modargs::{bus_args, bus_capture_args, hold_sink_props, strip_args};
use crate::names::{app_tap, bus_capture_nodes, bus_nodes, bus_tap, hold_sink, is_ours, strip_nodes, strip_tap};
use crate::params::{
    comp_controls, control_props, decode_props, encode_props, eq_controls, gate_controls, limiter_controls, mute_props,
    volume_gain, volume_props, DecodedProps, ParamField, Props,
};
use crate::persist::{self, name_taken, next_default_name, valid_profile_name, Profile, Store};
use crate::pw::{Connection, CreatedNode, GraphEvent, ModuleId, NodeRecord, Removed, StreamId};
use crate::rack::prune;

use crate::steps::PolicyReport;

use super::{CommandSender, EngineHandle};

/// Start the PipeWire engine thread and return its handle at once.
pub(super) fn spawn() -> EngineHandle {
    let (cmd_tx, cmd_rx) = pw::channel::channel::<EngineCommand>();
    let (evt_tx, evt_rx) = mpsc::channel();
    let alive = Arc::new(AtomicBool::new(true));
    let flag = alive.clone();
    let steps = Arc::new(StepRecord::new());
    let record = steps.clone();
    let spawned = thread::Builder::new().name("cachyq-engine".into()).spawn(move || {
        run_thread(cmd_rx, evt_tx, &flag, record);
    });
    if let Err(e) = spawned {
        log::error!("could not start the engine thread: {e}");
        alive.store(false, Ordering::Release);
    }
    EngineHandle {
        cmd_tx: CommandSender::pipewire(cmd_tx, alive),
        evt_rx,
        steps,
        policy: Arc::new(PolicyReport::all_available()),
    }
}

fn run_thread(
    cmd_rx: pw::channel::Receiver<EngineCommand>,
    evt_tx: Sender<EngineEvent>,
    alive: &AtomicBool,
    steps: Arc<StepRecord>,
) {
    let conn = match Connection::connect(APP_NAME) {
        Ok(c) => c,
        Err(e) => {
            log::error!("the engine could not connect to PipeWire: {e}");
            steps.enter(StartStep::ShuttingDown);
            alive.store(false, Ordering::Release);
            return;
        }
    };
    let mainloop = conn.main_loop().clone();
    let queue: Rc<RefCell<VecDeque<EngineCommand>>> = Rc::new(RefCell::new(VecDeque::new()));
    let attached = cmd_rx.attach(mainloop.loop_(), {
        let queue = queue.clone();
        move |cmd| queue.borrow_mut().push_back(cmd)
    });
    let mut engine = Engine::new(conn, queue, evt_tx, steps);
    engine.run();
    // Everything is released inside `finish`; the connection closes when it
    // is dropped there. The event stream ends last.
    let evt_tx = engine.finish();
    alive.store(false, Ordering::Release);
    drop(attached);
    drop(mainloop);
    drop(evt_tx);
}

// ---------------------------------------------------------------------------
// Timing (chapter 20 §16)
// ---------------------------------------------------------------------------

const METER_PERIOD: Duration = Duration::from_millis(33);
const CHANGE_POLL: Duration = Duration::from_millis(50);
const SLOW_PERIOD: Duration = Duration::from_secs(5);
const HOLD_WAIT: Duration = Duration::from_millis(1500);
const HOLD_LINGER: Duration = Duration::from_secs(3);
const YOUNG: Duration = Duration::from_secs(3);
const STALE_WAIT: Duration = Duration::from_secs(2);
const SETTLE: Duration = Duration::from_millis(1500);
const WRITE_RETRIES: u8 = 3;
const FILTER_CHAIN: &str = "libpipewire-module-filter-chain";

// ---------------------------------------------------------------------------
// Engine state
// ---------------------------------------------------------------------------

struct TapRec {
    stream: StreamId,
    acc: Arc<Accumulator>,
}

struct AppTap {
    stream: StreamId,
    acc: Arc<Accumulator>,
    strip: u32,
    /// On a mini strip: feeds the meter frame. Other taps serve only the
    /// last-heard times (chapter 20 §12.9).
    mini: bool,
    app: String,
    name: String,
}

struct ModuleRec {
    id: ModuleId,
    args: String,
}

/// Another program's stream, as the engine tracks it.
struct StreamRec {
    first_seen: Instant,
    /// The app-level assignment has been applied (or found not to apply).
    assigned: bool,
    /// The stream's own node info has arrived. Its client's info can come
    /// first and already name the program, but only the node's info says
    /// whether it chose its own source (chapter 20 §12.4).
    info: bool,
    /// The last per-app volume written to the stream node, if any.
    volume: Option<f32>,
}

/// What the engine last wrote to a node's `Props`, until it reads it back.
#[derive(Default)]
struct Unconfirmed {
    props: Props,
    volumes_ok: bool,
    mute_ok: bool,
    params_ok: bool,
    retries: u8,
}

enum Check {
    /// Nothing in this read differs, but not every written field was in it.
    Open,
    Confirmed,
    Differs,
}

impl Unconfirmed {
    fn merge(&mut self, p: &Props) {
        if p.channel_volumes.is_some() {
            self.props.channel_volumes = p.channel_volumes.clone();
        }
        if p.mute.is_some() {
            self.props.mute = p.mute;
        }
        if let Some(new) = &p.params {
            let params = self.props.params.get_or_insert_with(Vec::new);
            for (k, v) in new {
                match params.iter_mut().find(|(pk, _)| pk == k) {
                    Some(slot) => slot.1 = *v,
                    None => params.push((k.clone(), *v)),
                }
            }
        }
        self.retries = 0;
        self.reset();
    }

    fn reset(&mut self) {
        self.volumes_ok = self.props.channel_volumes.is_none();
        self.mute_ok = self.props.mute.is_none();
        self.params_ok = self.props.params.is_none();
    }

    /// Compares one `Props` object the node reported (a node may report its
    /// values spread over more than one object).
    fn check(&mut self, read: &DecodedProps) -> Check {
        let close = |a: f32, b: f32| (a - b).abs() <= 1e-3;
        if let (Some(want), Some(got)) = (&self.props.channel_volumes, &read.channel_volumes) {
            if want.len() != got.len() || !want.iter().zip(got).all(|(a, b)| close(*a, *b)) {
                return Check::Differs;
            }
            self.volumes_ok = true;
        }
        if let (Some(want), Some(got)) = (self.props.mute, read.mute) {
            if want != got {
                return Check::Differs;
            }
            self.mute_ok = true;
        }
        if let (Some(want), Some(got)) = (&self.props.params, &read.params) {
            for (k, v) in want {
                let value = got.chunks(2).find_map(|kv| match kv {
                    [ParamField::Str(key), ParamField::Float(x)] if key == k => Some(*x),
                    _ => None,
                });
                // A control the node does not report cannot be checked.
                if value.is_some_and(|x| !close(x, *v)) {
                    return Check::Differs;
                }
            }
            self.params_ok = true;
        }
        if self.volumes_ok && self.mute_ok && self.params_ok {
            Check::Confirmed
        } else {
            Check::Open
        }
    }
}

/// The layout a whole-mixer change goes to.
#[derive(Clone)]
struct Layout {
    strips: Vec<StripState>,
    buses: Vec<BusState>,
    order: RackOrder,
    take_default_output: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ChangeState {
    WaitingForHold,
    Moving,
    Rebuilt,
}

struct Change {
    layout: Layout,
    keep_nothing: bool,
    /// Parked streams and the device each was parked from.
    parked: Vec<(u32, String)>,
    hold: Option<CreatedNode>,
    state: ChangeState,
    clock: Instant,
}

struct Engine {
    conn: Connection,
    commands: Rc<RefCell<VecDeque<EngineCommand>>>,
    evt_tx: Sender<EngineEvent>,
    steps: Arc<StepRecord>,
    store: Store,

    // ---- the mixer state ----
    mixer: Mixer,
    profile_name: String,
    take_default_output: bool,
    mini_mode: bool,
    app_routes: AppRoutes,
    /// The last profile written, for the backup copy at shutdown.
    last_saved: Option<Profile>,
    dirty: bool,

    // ---- what the last full snapshot carried ----
    devices_sent: Vec<Device>,
    profiles_sent: Vec<String>,
    streams_sent: Vec<ProgramStream>,
    apps_sent: Vec<cachyq_protocol::AvailableApp>,
    /// When each app was last heard, and the quiet list last sent (§12.9).
    heard: crate::heard::Heard,
    quiet_sent: Vec<String>,

    // ---- the graph ----
    built: bool,
    linker: Linker,
    app_linker: Linker,
    routes: RouteSet,
    reconcile_due: bool,
    modules: BTreeMap<String, ModuleRec>,
    taps: BTreeMap<String, TapRec>,
    app_taps: BTreeMap<u32, AppTap>,
    streams: BTreeMap<u32, StreamRec>,
    /// Stray links already asked to go (chapter 20 §12.4), until they do.
    strays_sent: BTreeSet<u32>,
    pending_moves: BTreeMap<u32, String>,
    change: Option<Change>,
    /// Props written but not yet seen back, per node id.
    unconfirmed: BTreeMap<u32, Unconfirmed>,

    // ---- defaults (chapter 20 §13) ----
    default_sink: Option<String>,
    default_source: Option<String>,

    // ---- meters ----
    meters_enabled: bool,
    frames: FrameCounter,

    // ---- timers ----
    next_meter: Instant,
    next_slow: Instant,
    next_change_poll: Instant,

    last_done: Option<i32>,
    lost: bool,
    quit: bool,
}

/// Parses the `name` of a default-device value, in strict JSON
/// (`{"name":"x"}`) or PipeWire's relaxed form (`{ name = x }`).
pub fn default_name(value: &str) -> Option<String> {
    let at = value.find("name")?;
    let rest = value[at + 4..].trim_start();
    let rest = rest.strip_prefix('"').unwrap_or(rest).trim_start();
    let rest = rest.strip_prefix(':').or_else(|| rest.strip_prefix('=')).unwrap_or(rest).trim_start();
    let name: String = if let Some(q) = rest.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = q.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => {
                    if let Some(n) = chars.next() {
                        out.push(n);
                    }
                }
                c => out.push(c),
            }
        }
        out
    } else {
        rest.chars().take_while(|c| !c.is_whitespace() && *c != ',' && *c != '}').collect()
    };
    (!name.is_empty()).then_some(name)
}

fn json_name(name: &str) -> String {
    let escaped: String = name.chars().flat_map(|c| match c {
        '"' => vec!['\\', '"'],
        '\\' => vec!['\\', '\\'],
        c => vec![c],
    })
    .collect();
    format!("{{\"name\":\"{escaped}\"}}")
}

fn silent() -> Levels {
    [FLOOR_DB; 4]
}

fn is_program_stream(n: &NodeRecord) -> bool {
    matches!(n.class(), "Stream/Output/Audio" | "Stream/Input/Audio") && !is_ours(&n.name)
}

fn stream_kind(n: &NodeRecord) -> StreamKind {
    if n.class() == "Stream/Input/Audio" {
        StreamKind::Record
    } else {
        StreamKind::Playback
    }
}

/// Every module a layout wants, keyed by node base name, with its argument
/// text: each strip, each bus, and each A bus's capture sink (chapter 20
/// §2.4), whose key is its source's node name.
fn layout_modules(strips: &[StripState], buses: &[BusState]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for s in strips {
        out.push((strip_nodes(s.id, s.kind).base, strip_args(s)));
    }
    for b in buses {
        out.push((bus_nodes(b.id).base, bus_args(b)));
        if let (Some(c), Some(args)) = (bus_capture_nodes(b.id), bus_capture_args(b.id)) {
            out.push((c.sink, args));
        }
    }
    out
}

/// A recording stream that named its own source (chapter 20 §12.4): its own
/// node carries `target.object`. The engine's moves write only the `default`
/// metadata, so they never make a stream count as one.
fn chose_own_source(n: &NodeRecord) -> bool {
    stream_kind(n) == StreamKind::Record && n.prop("target.object").is_some_and(|v| !v.is_empty())
}

impl Engine {
    fn new(
        conn: Connection,
        commands: Rc<RefCell<VecDeque<EngineCommand>>>,
        evt_tx: Sender<EngineEvent>,
        steps: Arc<StepRecord>,
    ) -> Engine {
        let now = Instant::now();
        Engine {
            conn,
            commands,
            evt_tx,
            steps,
            store: Store::at(persist::config_dir()),
            mixer: Mixer::new(Vec::new(), Vec::new()),
            profile_name: String::new(),
            take_default_output: false,
            mini_mode: false,
            app_routes: AppRoutes::new(),
            last_saved: None,
            dirty: false,
            devices_sent: Vec::new(),
            profiles_sent: Vec::new(),
            streams_sent: Vec::new(),
            apps_sent: Vec::new(),
            heard: crate::heard::Heard::default(),
            quiet_sent: Vec::new(),
            built: false,
            linker: Linker::new(),
            app_linker: Linker::new(),
            routes: RouteSet::new(),
            reconcile_due: false,
            modules: BTreeMap::new(),
            taps: BTreeMap::new(),
            app_taps: BTreeMap::new(),
            streams: BTreeMap::new(),
            strays_sent: BTreeSet::new(),
            pending_moves: BTreeMap::new(),
            change: None,
            unconfirmed: BTreeMap::new(),
            default_sink: None,
            default_source: None,
            meters_enabled: true,
            frames: FrameCounter::default(),
            next_meter: now + METER_PERIOD,
            next_slow: now + SLOW_PERIOD,
            next_change_poll: now + CHANGE_POLL,
            last_done: None,
            lost: false,
            quit: false,
        }
    }

    // =======================================================================
    // The loop
    // =======================================================================

    fn run(&mut self) {
        if !self.startup() {
            self.steps.enter(StartStep::ShuttingDown);
            return;
        }
        self.steps.enter(StartStep::Running);
        while !self.quit {
            let now = Instant::now();
            let mut next = self.next_slow;
            if self.meters_enabled {
                next = next.min(self.next_meter);
            }
            if self.change.is_some() {
                next = next.min(self.next_change_poll);
            }
            let wait = next.saturating_duration_since(now).min(Duration::from_millis(100));
            self.conn.iterate(wait);
            self.handle_graph_events();
            if self.lost {
                self.shutdown();
                break;
            }
            self.handle_commands();
            self.timers();
        }
    }

    /// Waits for the first enumeration (and for the `default` metadata's
    /// values when it was found), then builds once (chapter 20 §1.1).
    fn startup(&mut self) -> bool {
        self.steps.enter(StartStep::FirstEnumeration);
        let Some(seq) = self.conn.sync() else { return false };
        let metadata_found = self.wait_done(seq);
        if self.lost {
            return false;
        }
        if metadata_found {
            self.steps.enter(StartStep::MetadataRoundTrip);
            let Some(seq) = self.conn.sync() else { return false };
            self.wait_done(seq);
            if self.lost {
                return false;
            }
        }
        self.initial_build();
        true
    }

    /// Runs the loop until a round trip finishes; returns whether the
    /// `default` metadata was announced meanwhile.
    fn wait_done(&mut self, seq: i32) -> bool {
        let mut metadata = false;
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.last_done != Some(seq) && !self.lost && Instant::now() < deadline {
            self.conn.iterate(Duration::from_millis(50));
            for ev in self.conn.take_events() {
                if matches!(ev, GraphEvent::MetadataAdded(_)) {
                    metadata = true;
                }
                self.on_event(ev);
            }
        }
        metadata
    }

    fn handle_commands(&mut self) {
        loop {
            let cmd = self.commands.borrow_mut().pop_front();
            let Some(cmd) = cmd else { break };
            self.command(cmd);
            if self.quit {
                break;
            }
        }
    }

    fn timers(&mut self) {
        if self.quit {
            return;
        }
        let now = Instant::now();
        if self.change.is_some() && now >= self.next_change_poll {
            self.next_change_poll = now + CHANGE_POLL;
            self.poll_change();
        }
        if self.meters_enabled && now >= self.next_meter {
            // Keep the cadence: catch up without bursting after a stall.
            self.next_meter += METER_PERIOD;
            if self.next_meter < now {
                self.next_meter = now + METER_PERIOD;
            }
            self.meter_tick();
        }
        if now >= self.next_slow {
            self.next_slow = now + SLOW_PERIOD;
            self.slow_tick();
        }
    }

    fn finish(self) -> Sender<EngineEvent> {
        self.steps.enter(StartStep::ShuttingDown);
        let Engine { mut conn, evt_tx, .. } = self;
        conn.release_all();
        drop(conn);
        evt_tx
    }

    fn send(&self, ev: EngineEvent) {
        let _ = self.evt_tx.send(ev);
    }

    // =======================================================================
    // Graph events
    // =======================================================================

    fn handle_graph_events(&mut self) {
        let events = self.conn.take_events();
        if events.is_empty() {
            return;
        }
        let mut port_nodes: BTreeSet<u32> = BTreeSet::new();
        for ev in events {
            if let GraphEvent::PortAdded { node, .. } = ev {
                port_nodes.insert(node);
            }
            self.on_event(ev);
        }
        if self.built {
            if !port_nodes.is_empty() {
                self.reconcile_due = true;
                self.pending_moves_for(&port_nodes);
                self.relink_app_taps();
            }
            if self.reconcile_due {
                self.reconcile();
            }
            self.drop_stray_record_links();
        }
    }

    /// Chapter 20 §12.4: a recording stream that chose one of the mixer's
    /// app-visible devices, and is linked from it, keeps only those links.
    /// After a mixer restart the session manager links it to the device
    /// again but leaves its fallback links (the default sink's monitor).
    fn drop_stray_record_links(&mut self) {
        let doomed: Vec<u32> = {
            let devices = Self::visible_devices(&self.mixer.strips, &self.mixer.buses);
            let nodes = self.conn.nodes();
            let model = self.conn.model();
            let mut doomed = Vec::new();
            for &id in self.streams.keys() {
                let Some(n) = nodes.get(&id) else { continue };
                if !chose_own_source(n) {
                    continue;
                }
                let target = n.prop("target.object").unwrap_or("");
                let Some(dev) = nodes.values().find(|d| {
                    devices.contains(&d.name) && (d.name == target || d.serial().is_some_and(|s| s.to_string() == target))
                }) else {
                    continue;
                };
                let into: Vec<_> = model.links.iter().filter(|l| l.in_node == id).collect();
                if into.iter().any(|l| l.out_node == dev.id) {
                    doomed.extend(into.iter().filter(|l| l.out_node != dev.id).map(|l| l.id));
                }
            }
            doomed
        };
        for id in doomed {
            if self.strays_sent.insert(id) {
                log::info!("removing stray link {id} into a recording that chose its own source");
                self.conn.destroy_global(id);
            }
        }
    }

    fn on_event(&mut self, ev: GraphEvent) {
        match ev {
            GraphEvent::Done(seq) => self.last_done = Some(seq),
            GraphEvent::CoreError { .. } if ev.is_connection_lost() => {
                log::error!("the connection to PipeWire was lost");
                self.lost = true;
            }
            GraphEvent::CoreError { .. } => {}
            GraphEvent::NodeAdded(id) => self.node_added(id),
            GraphEvent::NodeInfo(id) => {
                if let Some(r) = self.streams.get_mut(&id) {
                    r.info = true;
                }
                if self.built && self.streams.contains_key(&id) {
                    self.apply_assignment(id);
                }
            }
            GraphEvent::PortAdded { .. } => {}
            GraphEvent::LinkAdded(l) => {
                self.linker.link_announced(l.out_port, l.in_port, l.id);
                self.app_linker.link_announced(l.out_port, l.in_port, l.id);
            }
            GraphEvent::ClientAdded(id) => {
                self.conn.bind_client(id);
            }
            GraphEvent::ClientInfo(_) => {}
            GraphEvent::MetadataAdded(_) => {
                if self.built {
                    // WirePlumber came back after the build (chapter 20 §1).
                    if self.take_default_output {
                        self.take_over();
                    }
                    self.queue_remembered_placements();
                }
            }
            GraphEvent::Metadata { subject: 0, key: Some(key), value, .. } => self.default_changed(&key, value.as_deref()),
            GraphEvent::Metadata { .. } => {}
            GraphEvent::Removed(r) => self.removed(r),
            GraphEvent::Props { node, bytes } => self.props_read(node, &bytes),
        }
    }

    fn node_added(&mut self, id: u32) {
        let Some(rec) = self.conn.node(id) else { return };
        if is_program_stream(&rec) {
            self.streams.insert(id, StreamRec { first_seen: Instant::now(), assigned: false, info: false, volume: None });
            // Bound for its full info (process binary) and for per-app volumes.
            self.conn.bind_node(id);
            if self.built {
                self.apply_assignment(id);
            }
            return;
        }
        // A control node gets its full parameter set as soon as it appears.
        if let Some(sid) = self.mixer.strips.iter().find(|s| strip_nodes(s.id, s.kind).control == rec.name).map(|s| s.id) {
            self.push_strip(sid);
        }
        if let Some(bid) = self.mixer.buses.iter().find(|b| bus_nodes(b.id).input == rec.name).map(|b| b.id) {
            self.push_bus(bid);
        }
        if self.built && is_hardware(&rec.name, rec.class()) {
            self.device_appeared(&rec.name);
        }
    }

    fn removed(&mut self, r: Removed) {
        let id = match &r {
            Removed::Node(n) => n.id,
            Removed::Port(p) => p.id,
            Removed::Link(l) => l.id,
            Removed::Client(id) | Removed::Metadata(id) | Removed::Other(id) => *id,
        };
        let mut forgotten = false;
        for linker in [&mut self.linker, &mut self.app_linker] {
            match linker.global_removed(id, &self.conn.model()) {
                Removal::RemovedByOther => self.reconcile_due = true,
                Removal::Forgotten => forgotten = true,
                Removal::Unrelated => {}
            }
        }
        if forgotten {
            self.retain_links();
        }
        match r {
            Removed::Link(l) => {
                self.strays_sent.remove(&l.id);
            }
            Removed::Node(n) => {
                self.unconfirmed.remove(&n.id);
                self.streams.remove(&n.id);
                self.pending_moves.remove(&n.id);
                if let Some(t) = self.app_taps.remove(&n.id) {
                    self.conn.destroy_stream(t.stream);
                }
                if self.built && !is_ours(&n.name) {
                    self.device_gone(&n);
                }
            }
            Removed::Port(p) if self.built && p.direction == Direction::Out => {
                // A program stream lost a port: its tap is re-paired.
                if self.app_taps.contains_key(&p.node) {
                    self.relink_app_taps();
                }
            }
            _ => {}
        }
    }

    fn retain_links(&mut self) {
        let mut held = self.linker.held();
        held.extend(self.app_linker.held());
        self.conn.retain_links(&held);
    }

    // =======================================================================
    // Devices and defaults (chapter 20 §4, §7.6, §13)
    // =======================================================================

    fn devices(&self) -> Devices {
        let nodes = self.conn.nodes();
        let mut sinks = Vec::new();
        let mut sources = Vec::new();
        for n in nodes.values() {
            if !is_hardware(&n.name, n.class()) {
                continue;
            }
            match n.class() {
                "Audio/Sink" => sinks.push(n.name.clone()),
                _ => sources.push(n.name.clone()),
            }
        }
        sinks.sort();
        sinks.dedup();
        sources.sort();
        sources.dedup();
        let default_sink = self.default_sink.clone().filter(|d| sinks.contains(d));
        let default_source = self.default_source.clone().filter(|d| sources.contains(d));
        Devices { sinks, sources, default_sink, default_source }
    }

    fn device_list(&self) -> Vec<Device> {
        let nodes = self.conn.nodes();
        let infos: Vec<NodeInfo> = nodes
            .values()
            .map(|n| NodeInfo {
                id: n.id,
                serial: n.serial().unwrap_or(0),
                name: n.name.clone(),
                description: n.prop("node.description").map(str::to_owned),
                media_class: n.class().to_owned(),
            })
            .collect();
        hardware_devices(&infos)
    }

    fn node_exists(&self, name: &str) -> bool {
        self.conn.node_id(name).is_some()
    }

    /// Recomputes every online flag from the devices present.
    fn refresh_online(&mut self) -> bool {
        let devices = self.devices();
        let mut changed = false;
        for s in &mut self.mixer.strips {
            let online = match s.kind {
                StripKind::Virtual => true,
                StripKind::Hardware => s.hw_key.as_deref().is_some_and(|d| devices.sources.iter().any(|x| x == d)),
            };
            changed |= s.online != online;
            s.online = online;
        }
        for b in &mut self.mixer.buses {
            let online = !b.id.is_a() || b.target_hw_key.as_deref().is_some_and(|d| devices.sinks.iter().any(|x| x == d));
            changed |= b.online != online;
            b.online = online;
        }
        changed
    }

    fn device_appeared(&mut self, name: &str) {
        let mut reload = Vec::new();
        for s in &mut self.mixer.strips {
            if s.kind == StripKind::Hardware && !s.online && s.hw_key.as_deref() == Some(name) {
                s.online = true;
            }
        }
        for b in &mut self.mixer.buses {
            if b.id.is_a() && !b.online && b.target_hw_key.as_deref() == Some(name) {
                b.online = true;
                // Its playback stream does not reconnect by itself.
                reload.push(b.id);
            }
        }
        for id in reload {
            self.reload(&bus_nodes(id).base);
        }
        self.take_default_for_waiting();
        self.full_snapshot();
    }

    fn device_gone(&mut self, n: &NodeRecord) {
        let mut changed = false;
        for s in &mut self.mixer.strips {
            if s.kind == StripKind::Hardware && s.online && s.hw_key.as_deref() == Some(n.name.as_str()) {
                s.online = false;
                changed = true;
            }
        }
        for b in &mut self.mixer.buses {
            if b.id.is_a() && b.online && b.target_hw_key.as_deref() == Some(n.name.as_str()) {
                b.online = false;
                changed = true;
            }
        }
        if changed || is_hardware(&n.name, n.class()) {
            self.full_snapshot();
        }
    }

    fn default_changed(&mut self, key: &str, value: Option<&str>) {
        let name = value.and_then(default_name);
        // The engine's own nodes are never remembered as the hardware default.
        if name.as_deref().is_some_and(is_ours) {
            return;
        }
        match key {
            "default.audio.sink" => {
                if name.is_none() {
                    return;
                }
                self.default_sink = name;
                if self.built && self.take_default_for_waiting() {
                    self.full_snapshot();
                }
            }
            "default.audio.source" => {
                if name.is_some() {
                    self.default_source = name;
                }
            }
            _ => {}
        }
    }

    /// A buses waiting for the default sink take it when it is known and
    /// exists (chapter 20 §7.6). Returns whether any did.
    fn take_default_for_waiting(&mut self) -> bool {
        let Some(sink) = self.devices().default_sink else { return false };
        let waiting: Vec<BusId> =
            self.mixer.buses.iter().filter(|b| b.id.is_a() && b.waits_for_default).map(|b| b.id).collect();
        if waiting.is_empty() {
            return false;
        }
        for id in &waiting {
            if let Some(b) = self.mixer.buses.iter_mut().find(|b| b.id == *id) {
                b.target_hw_key = Some(sink.clone());
                b.waits_for_default = false;
                b.online = true;
            }
        }
        if self.built {
            for id in waiting {
                self.reload(&bus_nodes(id).base);
            }
            self.save_now();
        }
        true
    }

    // ---- default-output takeover ------------------------------------------

    fn system_strip(&self) -> Option<String> {
        self.mixer.strips.iter().find(|s| s.kind == StripKind::Virtual).map(|s| strip_nodes(s.id, s.kind).control)
    }

    /// Points the system at the System strip. False when nothing could be
    /// written (no virtual strip, or no `default` metadata).
    fn take_over(&mut self) -> bool {
        let Some(node) = self.system_strip() else {
            log::info!("takeover: no virtual strip to take over with");
            return false;
        };
        let ok = self.conn.set_metadata(0, "default.configured.audio.sink", Some("Spa:String:JSON"), Some(&json_name(&node)));
        if !ok {
            log::warn!("takeover skipped: no default metadata");
        }
        ok
    }

    /// Gives the default output back to the remembered hardware sink, or
    /// clears the key when none is remembered.
    fn give_back(&mut self) -> bool {
        let ok = match self.default_sink.clone() {
            Some(sink) => self.conn.set_metadata(0, "default.configured.audio.sink", Some("Spa:String:JSON"), Some(&json_name(&sink))),
            None => self.conn.set_metadata(0, "default.configured.audio.sink", None, None),
        };
        if !ok {
            log::warn!("giving back the default output skipped: no default metadata");
        }
        ok
    }

    /// After the System strip may have changed: re-point or give back.
    fn follow_takeover(&mut self) {
        if !self.take_default_output {
            return;
        }
        if self.system_strip().is_some() {
            self.take_over();
        } else if self.give_back() {
            self.take_default_output = false;
        }
    }

    // =======================================================================
    // Modules, taps, routes and writes
    // =======================================================================

    fn load(&mut self, base: &str, args: String) {
        match self.conn.load_module(FILTER_CHAIN, &args) {
            Ok(id) => {
                self.modules.insert(base.to_owned(), ModuleRec { id, args });
            }
            Err(e) => log::error!("module for {base} failed to load: {e}"),
        }
    }

    fn unload(&mut self, base: &str) {
        if let Some(m) = self.modules.remove(base) {
            self.conn.unload_module(m.id);
        }
    }

    fn wanted_modules(&self) -> Vec<(String, String)> {
        layout_modules(&self.mixer.strips, &self.mixer.buses)
    }

    /// Loads the modules of strips and buses that have none and unloads the
    /// modules of ones that are gone. Label changes do not reload here.
    fn sync_modules(&mut self) {
        let wanted = self.wanted_modules();
        let gone: Vec<String> = self.modules.keys().filter(|k| !wanted.iter().any(|(b, _)| b == *k)).cloned().collect();
        for base in gone {
            self.unload(&base);
        }
        for (base, args) in wanted {
            if !self.modules.contains_key(&base) {
                self.load(&base, args);
            }
        }
    }

    /// Unloads a module and loads it again with its current arguments.
    fn reload(&mut self, base: &str) {
        let Some((_, args)) = self.wanted_modules().into_iter().find(|(b, _)| b == base) else { return };
        self.unload(base);
        self.load(base, args);
    }

    fn wanted_taps(&self) -> Vec<String> {
        let mut out: Vec<String> = self.mixer.strips.iter().map(|s| strip_tap(s.id)).collect();
        out.extend(self.mixer.buses.iter().map(|b| bus_tap(b.id)));
        out
    }

    fn sync_taps(&mut self) {
        let wanted = self.wanted_taps();
        let gone: Vec<String> = self.taps.keys().filter(|k| !wanted.contains(k)).cloned().collect();
        for name in gone {
            if let Some(t) = self.taps.remove(&name) {
                self.conn.destroy_stream(t.stream);
            }
        }
        for name in wanted {
            if self.taps.contains_key(&name) {
                continue;
            }
            let acc = Arc::new(Accumulator::new());
            match self.conn.create_tap(&name, acc.clone()) {
                Ok(stream) => {
                    self.taps.insert(name, TapRec { stream, acc });
                }
                Err(e) => log::error!("tap {name} failed: {e}"),
            }
        }
    }

    fn drop_all_taps(&mut self) {
        for (_, t) in std::mem::take(&mut self.taps) {
            self.conn.destroy_stream(t.stream);
        }
    }

    /// The desired routes, from the state (chapter 20 §7.1).
    fn rebuild_routes(&mut self) {
        let mut routes = RouteSet::new();
        for s in &self.mixer.strips {
            let nodes = strip_nodes(s.id, s.kind);
            if s.kind == StripKind::Hardware {
                if let Some(dev) = &s.hw_key {
                    routes.add(dev, &nodes.control);
                }
            }
            for (bus, on) in &s.routes {
                if *on && self.mixer.bus(*bus).is_some() {
                    routes.add(&nodes.output, &bus_nodes(*bus).input);
                }
            }
            routes.add(&nodes.output, &strip_tap(s.id));
        }
        for b in &self.mixer.buses {
            routes.add(&bus_nodes(b.id).meter_point, &bus_tap(b.id));
            // What the A bus plays, for programs to record (§2.4).
            if let Some(c) = bus_capture_nodes(b.id) {
                routes.add(&bus_nodes(b.id).meter_point, &c.sink);
            }
        }
        self.routes = routes;
        self.reconcile_due = true;
    }

    fn reconcile(&mut self) {
        self.reconcile_due = false;
        let actions = self.linker.reconcile(&self.conn.model(), &self.routes);
        self.conn.apply_links(&actions, &mut self.linker);
    }

    fn write_node(&mut self, name: &str, props: &Props) {
        let Some(id) = self.conn.node_id(name) else { return };
        let pending = self.unconfirmed.entry(id).or_default();
        pending.merge(props);
        self.conn.write_props(id, &encode_props(props));
        self.conn.request_props(id);
    }

    /// Checks a node's `Props` against what the engine last wrote to it.
    /// A freshly linked filter-chain node can drop the first write it gets,
    /// so a write that does not show up is sent again (a few times at most).
    fn props_read(&mut self, node: u32, bytes: &[u8]) {
        let Some(pending) = self.unconfirmed.get_mut(&node) else { return };
        let Some(read) = decode_props(bytes) else { return };
        match pending.check(&read) {
            Check::Open => {}
            Check::Confirmed => {
                self.unconfirmed.remove(&node);
            }
            Check::Differs if pending.retries >= WRITE_RETRIES => {
                log::warn!("node {node} keeps refusing a Props write");
                self.unconfirmed.remove(&node);
            }
            Check::Differs => {
                pending.retries += 1;
                pending.reset();
                let props = pending.props.clone();
                self.conn.write_props(node, &encode_props(&props));
                self.conn.request_props(node);
            }
        }
    }

    fn write(&mut self, w: Write) {
        match w {
            Write::Volume(Target::Strip(id)) => {
                if let Some(s) = self.mixer.strip(id) {
                    let (node, props) = (strip_nodes(id, s.kind).control, volume_props(s.gain_db));
                    self.write_node(&node, &props);
                }
            }
            Write::Volume(Target::Bus(id)) => {
                if let Some(b) = self.mixer.bus(id) {
                    let props = volume_props(b.gain_db);
                    self.write_node(&bus_nodes(id).input, &props);
                }
            }
            Write::Mute(Target::Strip(id)) => {
                if let (Some(s), Some(m)) = (self.mixer.strip(id), self.mixer.effective_mute(id)) {
                    let node = strip_nodes(id, s.kind).control;
                    self.write_node(&node, &mute_props(m));
                }
            }
            Write::Mute(Target::Bus(id)) => {
                if let Some(b) = self.mixer.bus(id) {
                    let props = mute_props(b.mute);
                    self.write_node(&bus_nodes(id).input, &props);
                }
            }
            Write::Gate(id) => {
                if let Some(s) = self.mixer.strip(id) {
                    let (node, props) = (strip_nodes(id, s.kind).control, control_props(gate_controls(&s.gate)));
                    self.write_node(&node, &props);
                }
            }
            Write::Comp(id) => {
                if let Some(s) = self.mixer.strip(id) {
                    let (node, props) = (strip_nodes(id, s.kind).control, control_props(comp_controls(&s.comp)));
                    self.write_node(&node, &props);
                }
            }
            Write::Eq(id) => {
                if let Some(s) = self.mixer.strip(id) {
                    let (node, props) = (strip_nodes(id, s.kind).control, control_props(eq_controls(&s.eq)));
                    self.write_node(&node, &props);
                }
            }
            Write::Limiter(id) => {
                if let Some(b) = self.mixer.bus(id) {
                    let props = control_props(limiter_controls(&b.limiter));
                    self.write_node(&bus_nodes(id).input, &props);
                }
            }
        }
    }

    /// The full push for a strip's control node (chapter 20 §8).
    fn push_strip(&mut self, id: u32) {
        for w in [Write::Volume(Target::Strip(id)), Write::Gate(id), Write::Comp(id), Write::Eq(id)] {
            self.write(w);
        }
        let ids: Vec<u32> = self.mixer.strips.iter().map(|s| s.id).collect();
        for s in ids {
            self.write(Write::Mute(Target::Strip(s)));
        }
    }

    fn push_bus(&mut self, id: BusId) {
        for w in [Write::Volume(Target::Bus(id)), Write::Limiter(id), Write::Mute(Target::Bus(id))] {
            self.write(w);
        }
    }

    /// Carries out what a mixer change asks for.
    fn apply(&mut self, o: Outcome) {
        for t in &o.reload {
            let base = match *t {
                Target::Strip(id) => self.mixer.strip(id).map(|s| strip_nodes(id, s.kind).base),
                Target::Bus(id) => Some(bus_nodes(id).base),
            };
            if let Some(base) = base {
                self.reload(&base);
            }
        }
        self.sync_modules();
        self.sync_taps();
        for w in o.writes {
            self.write(w);
        }
        self.rebuild_routes();
        self.reconcile();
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
    // Building (chapter 20 §5) and whole-mixer changes (§11)
    // =======================================================================

    fn initial_build(&mut self) {
        let start = self.store.startup_profile();
        let devices = self.devices();
        let (layout, routes, mini) = match start.profile {
            Some(p) => (
                Layout { strips: p.strips, buses: p.buses, order: p.order, take_default_output: p.take_default_output },
                p.app_routes,
                p.mini_mode,
            ),
            None => {
                let (strips, buses) = starter_layout(Shape::Full, &devices);
                // The first launch of all makes the System strip the default
                // output, but only when a hardware default is known: once
                // the default is ours, none could be learned (§4).
                let first_launch = self.store.list_profiles().is_empty();
                let take_default_output = first_launch && devices.default_sink.is_some();
                (Layout { strips, buses, order: RackOrder::default(), take_default_output }, AppRoutes::new(), false)
            }
        };
        self.profile_name = start.name;
        self.app_routes = routes;
        self.mini_mode = mini;
        let migration = self.store.migrate_legacy_routes(&self.profile_name, &mut self.app_routes);
        // A leftover node of ours (an engine that has not quite gone) is
        // waited for, up to 2 s, before names are reused (chapter 20 §15).
        self.steps.enter(StartStep::WaitingForLeftovers);
        let deadline = Instant::now() + STALE_WAIT;
        while self.conn.nodes().values().any(|n| is_ours(&n.name)) && Instant::now() < deadline && !self.lost {
            self.conn.iterate(Duration::from_millis(20));
            for ev in self.conn.take_events() {
                self.on_event(ev);
            }
        }
        if self.conn.nodes().values().any(|n| is_ours(&n.name)) {
            log::warn!("a node of ours is still there after 2 s; building anyway");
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

    /// Builds the installed layout. `kept` names modules that stay as they are.
    fn build(&mut self, kept: &BTreeSet<String>) {
        self.take_default_for_waiting();
        self.refresh_online();
        // Modules: kept ones get their values at once; the rest load and get
        // them when their control node appears.
        self.steps.enter(StartStep::LoadingModules);
        self.sync_modules();
        let strips: Vec<(u32, String)> =
            self.mixer.strips.iter().map(|s| (s.id, strip_nodes(s.id, s.kind).base)).collect();
        for (id, base) in strips {
            if kept.contains(&base) {
                self.push_strip(id);
            }
        }
        let buses: Vec<BusId> = self.mixer.buses.iter().map(|b| b.id).collect();
        for id in buses {
            if kept.contains(&bus_nodes(id).base) {
                self.push_bus(id);
            }
        }
        // Every tap is new.
        self.steps.enter(StartStep::Taps);
        self.drop_all_taps();
        self.sync_taps();
        self.steps.enter(StartStep::RoutesAndLinks);
        self.rebuild_routes();
        self.queue_remembered_placements();
        self.reconcile();
        if self.take_default_output && !self.take_over() {
            // Nothing could be written: the flag keeps its value.
        }
        self.built = true;
        self.steps.enter(StartStep::Settling);
        self.settle();
        self.steps.enter(StartStep::Saving);
        self.save_now();
        self.steps.enter(StartStep::FirstSnapshot);
        self.full_snapshot();
    }

    /// Lets the new modules and taps come up before the snapshot goes out:
    /// runs the loop until every route between nodes that should exist is
    /// linked, for at most `SETTLE` (a module that failed never appears).
    fn settle(&mut self) {
        let deadline = Instant::now() + SETTLE;
        while !self.lost && Instant::now() < deadline && !self.settled() {
            self.conn.iterate(Duration::from_millis(10));
            self.handle_graph_events();
            self.reconcile();
        }
    }

    fn settled(&self) -> bool {
        let model = self.conn.model();
        let has_ports = |name: &str, dir: Direction| {
            model.node_ids(name).any(|id| !model.ports_of(id, dir).is_empty())
        };
        for (out_name, in_name) in self.routes.iter() {
            // Another program's device that is absent is not waited for.
            let out_ok = has_ports(out_name, Direction::Out);
            let in_ok = has_ports(in_name, Direction::In);
            if (!out_ok && is_ours(out_name)) || (!in_ok && is_ours(in_name)) {
                return false;
            }
        }
        let linked: BTreeSet<(u32, u32)> = model.links.iter().map(|l| (l.out_port, l.in_port)).collect();
        model.wanted(&self.routes).is_subset(&linked)
    }

    /// The node names of the app-visible devices (virtual strip sinks, B-bus
    /// sources and A-bus capture sinks) of a layout.
    fn visible_devices(strips: &[StripState], buses: &[BusState]) -> Vec<String> {
        let mut out: Vec<String> =
            strips.iter().filter(|s| s.kind == StripKind::Virtual).map(|s| strip_nodes(s.id, s.kind).control).collect();
        out.extend(buses.iter().filter(|b| !b.id.is_a()).map(|b| bus_nodes(b.id).base));
        out.extend(buses.iter().filter_map(|b| bus_capture_nodes(b.id)).map(|c| c.sink));
        out
    }

    /// The node names a program stream is linked to (playback: what it feeds;
    /// record: what feeds it). A program listening straight to a playback
    /// stream, such as pavucontrol's level meter, is not a place it plays to
    /// and is left out (§12.2).
    fn peers(&self, stream: u32) -> Vec<String> {
        let Some(rec) = self.conn.node(stream) else { return Vec::new() };
        let kind = stream_kind(&rec);
        let model = self.conn.model();
        let nodes = self.conn.nodes();
        let mut out: Vec<String> = model
            .links
            .iter()
            .filter_map(|l| match kind {
                StreamKind::Playback if l.out_node == stream => {
                    nodes.get(&l.in_node).filter(|n| !n.class().starts_with("Stream/Input/")).map(|n| n.name.clone())
                }
                StreamKind::Record if l.in_node == stream => nodes.get(&l.out_node).map(|n| n.name.clone()),
                _ => None,
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    fn target_of(&self, stream: u32) -> Option<String> {
        app_routes::routed_target(self.peers(stream))
    }

    /// Which modules of the current mixer a layout would keep (same argument
    /// text), by node base name.
    fn kept_for(&self, layout: &Layout, keep_nothing: bool) -> BTreeSet<String> {
        if keep_nothing {
            return BTreeSet::new();
        }
        let wanted = layout_modules(&layout.strips, &layout.buses);
        self.modules
            .iter()
            .filter(|(base, m)| wanted.iter().any(|(b, a)| b == *base && *a == m.args))
            .map(|(b, _)| b.clone())
            .collect()
    }

    /// Starts a whole-mixer change (chapter 20 §11.3).
    fn start_change(&mut self, layout: Layout, keep_nothing: bool) {
        if let Some(c) = &mut self.change {
            if c.state != ChangeState::Rebuilt {
                c.layout = layout;
                c.keep_nothing |= keep_nothing;
                return;
            }
            self.end_change();
        }
        let kept = self.kept_for(&layout, keep_nothing);
        let leaving: Vec<String> = Self::visible_devices(&self.mixer.strips, &self.mixer.buses)
            .into_iter()
            .filter(|name| {
                let base = name.clone();
                // A virtual strip's sink is its base; a B bus's source too.
                !kept.contains(&base)
            })
            .collect();
        let mut parked = Vec::new();
        let ids: Vec<u32> = self.streams.keys().copied().collect();
        for id in ids {
            if let Some(dev) = self.peers(id).into_iter().find(|p| leaving.contains(p)) {
                parked.push((id, dev));
            }
        }
        if parked.is_empty() || !self.conn.has_metadata() {
            self.rebuild(layout, keep_nothing, Vec::new());
            return;
        }
        let props = hold_sink_props();
        match self.conn.create_node("adapter", &props) {
            Some(hold) => {
                self.change = Some(Change {
                    layout,
                    keep_nothing,
                    parked,
                    hold: Some(hold),
                    state: ChangeState::WaitingForHold,
                    clock: Instant::now(),
                });
                self.next_change_poll = Instant::now() + CHANGE_POLL;
            }
            None => self.rebuild(layout, keep_nothing, Vec::new()),
        }
    }

    fn parking(&self) -> bool {
        self.change.as_ref().is_some_and(|c| c.state != ChangeState::Rebuilt)
    }

    fn poll_change(&mut self) {
        let Some(c) = &self.change else { return };
        let state = c.state;
        let elapsed = c.clock.elapsed();
        let hold_name = hold_sink();
        match state {
            ChangeState::WaitingForHold => {
                if let Some(hold) = self.conn.node_id(&hold_name) {
                    let parked: Vec<u32> = c.parked.iter().map(|(s, _)| *s).collect();
                    for s in parked {
                        self.move_to_node(s, hold);
                    }
                    if let Some(c) = &mut self.change {
                        c.state = ChangeState::Moving;
                    }
                } else if elapsed >= HOLD_WAIT {
                    self.rebuild_from_change();
                }
            }
            ChangeState::Moving => {
                let all_there = c.parked.iter().all(|(s, _)| {
                    !self.streams.contains_key(s) || self.peers(*s).iter().any(|p| *p == hold_name)
                });
                if all_there || elapsed >= HOLD_WAIT {
                    self.rebuild_from_change();
                }
            }
            ChangeState::Rebuilt => {
                let none_left = c.parked.iter().all(|(s, _)| !self.peers(*s).iter().any(|p| *p == hold_name));
                if none_left || elapsed >= HOLD_LINGER {
                    self.end_change();
                }
            }
        }
    }

    fn rebuild_from_change(&mut self) {
        let Some(c) = &mut self.change else { return };
        let layout = c.layout.clone();
        let keep_nothing = c.keep_nothing;
        let parked = c.parked.clone();
        c.state = ChangeState::Rebuilt;
        c.clock = Instant::now();
        self.rebuild(layout, keep_nothing, parked);
    }

    fn end_change(&mut self) {
        if let Some(c) = self.change.take() {
            if let Some(h) = c.hold {
                self.conn.destroy_node(h);
            }
        }
    }

    /// The rebuild proper (chapter 20 §11.4).
    fn rebuild(&mut self, layout: Layout, keep_nothing: bool, parked: Vec<(u32, String)>) {
        // (a) Takeover first.
        if self.take_default_output && !layout.take_default_output && self.give_back() {
            self.take_default_output = false;
        }
        let kept = self.kept_for(&layout, keep_nothing);
        let new_devices = Self::visible_devices(&layout.strips, &layout.buses);
        let old_devices = Self::visible_devices(&self.mixer.strips, &self.mixer.buses);
        // (b) Programs follow their devices; parked ones return where they were.
        let ids: Vec<u32> = self.streams.keys().copied().collect();
        for id in &ids {
            if let Some(dev) = self.peers(*id).into_iter().find(|p| old_devices.contains(p) && new_devices.contains(p)) {
                self.pending_moves.insert(*id, dev);
            }
        }
        for (s, dev) in &parked {
            if new_devices.contains(dev) {
                self.pending_moves.insert(*s, dev.clone());
            }
        }
        // (c) Old modules that are not kept go before any new one loads.
        let drop: Vec<String> = self.modules.keys().filter(|b| !kept.contains(*b)).cloned().collect();
        for base in drop {
            self.unload(&base);
        }
        self.install_layout(layout);
        // (d) Held links survive; the build's reconcile drops the unwanted.
        self.build(&kept);
        // (f) Moves to kept devices happen at once.
        let mut moved: BTreeSet<u32> = BTreeSet::new();
        let pending: Vec<(u32, String)> = self.pending_moves.iter().map(|(s, d)| (*s, d.clone())).collect();
        for (s, dev) in pending {
            if kept.contains(&dev) {
                self.pending_moves.remove(&s);
                if !self.peers(s).contains(&dev) {
                    if let Some(node) = self.conn.node_id(&dev) {
                        self.move_to_node(s, node);
                    }
                }
                moved.insert(s);
            }
        }
        // Parked streams with nowhere to go are released to the default.
        for (s, _) in &parked {
            if !moved.contains(s) && !self.pending_moves.contains_key(s) && self.streams.contains_key(s) {
                self.release_stream(*s);
            }
        }
    }

    /// Queues every running program whose remembered device is not where it
    /// is now (chapter 20 §12.6).
    fn queue_remembered_placements(&mut self) {
        let ids: Vec<u32> = self.streams.keys().copied().collect();
        for id in ids {
            let Some(rec) = self.conn.node(id) else { continue };
            // A recording is undecided until its own info arrives; its arrival
            // move covers it then.
            let undecided = stream_kind(&rec) == StreamKind::Record && self.streams.get(&id).is_some_and(|r| !r.info);
            if chose_own_source(&rec) || undecided {
                continue;
            }
            let Some(key) = app_routes::key(rec.class(), rec.prop("application.name").unwrap_or(""), &rec.name) else {
                continue;
            };
            let per_stream = self.app_routes.get(&key).cloned();
            let app_level = self.program_of(id).and_then(|app| self.app_routes.get(&apps::route_key(stream_kind(&rec), &app)).cloned());
            // The app-level entry wins (chapter 20 §12.8); its device may not be up yet.
            let Some(dev) = placement::belongs(app_level.as_deref(), per_stream.as_deref(), |_| true) else { continue };
            if !self.peers(id).contains(&dev) {
                self.pending_moves.insert(id, dev);
            }
        }
    }

    /// The sinks of the mixer's virtual strips that exist right now.
    fn strip_sinks(&self) -> Vec<String> {
        self.mixer
            .strips
            .iter()
            .filter(|s| s.kind == StripKind::Virtual)
            .map(|s| strip_nodes(s.id, s.kind).control)
            .filter(|n| self.node_exists(n))
            .collect()
    }

    /// Whether the memory names any device for a stream (app-level or
    /// per-stream), present or not.
    fn remembers(&self, stream: u32) -> bool {
        let Some(rec) = self.conn.node(stream) else { return false };
        let app_level = self.program_of(stream).and_then(|app| self.app_routes.get(&apps::route_key(stream_kind(&rec), &app)).cloned());
        let per_stream = app_routes::key(rec.class(), rec.prop("application.name").unwrap_or(""), &rec.name).and_then(|k| self.app_routes.get(&k).cloned());
        placement::belongs(app_level.as_deref(), per_stream.as_deref(), |_| true).is_some()
    }

    /// Where a stream's program belongs among `devices` (chapter 20 §12.8).
    fn home_of(&self, stream: u32, devices: &[String]) -> Option<String> {
        let rec = self.conn.node(stream)?;
        let app_level = self.program_of(stream).and_then(|app| self.app_routes.get(&apps::route_key(stream_kind(&rec), &app)).cloned());
        let per_stream = app_routes::key(rec.class(), rec.prop("application.name").unwrap_or(""), &rec.name).and_then(|k| self.app_routes.get(&k).cloned());
        placement::belongs(app_level.as_deref(), per_stream.as_deref(), |d| devices.iter().any(|x| x == d))
    }

    /// Moves playback streams that are off the strips, or apart from the rest
    /// of their program, to where they belong (chapter 20 §12.8). Returns the
    /// streams moved; they count as young again.
    fn place_streams(&mut self, ids: &[u32]) -> BTreeSet<u32> {
        let strips = self.strip_sinks();
        let system = self.system_strip().filter(|s| strips.contains(s));
        let mut moved = BTreeSet::new();
        for &id in ids {
            let Some(rec) = self.conn.node(id) else { continue };
            let target = self.target_of(id);
            let on_strip = target.as_ref().is_some_and(|t| strips.contains(t));
            let home = self.home_of(id, &strips);
            let Some(dest) = placement::destination(stream_kind(&rec), target.as_deref(), on_strip, home.as_deref(), system.as_deref()) else {
                continue;
            };
            let Some(node) = self.conn.node_id(&dest) else { continue };
            log::info!("placing stream {id} ({}) on {dest}, was on {}", rec.name, target.as_deref().unwrap_or("-"));
            if self.move_to_node(id, node) {
                if let Some(r) = self.streams.get_mut(&id) {
                    r.first_seen = Instant::now();
                }
                moved.insert(id);
            }
        }
        moved
    }

    // =======================================================================
    // Streams: moves, assignments, lists (chapter 20 §12)
    // =======================================================================

    /// Moves queued streams whose device just gained ports (chapter 20 §12.5).
    fn pending_moves_for(&mut self, port_nodes: &BTreeSet<u32>) {
        if self.pending_moves.is_empty() {
            return;
        }
        for &node in port_nodes {
            let Some(rec) = self.conn.node(node) else { continue };
            let dir = if rec.class() == "Audio/Source" { Direction::Out } else { Direction::In };
            if self.conn.model().ports_of(node, dir).is_empty() {
                continue;
            }
            let waiting: Vec<u32> = self.pending_moves.iter().filter(|(_, d)| **d == rec.name).map(|(s, _)| *s).collect();
            for s in waiting {
                self.pending_moves.remove(&s);
                self.move_to_node(s, node);
            }
        }
    }

    /// Writes the two move keys for a stream (chapter 20 §12.3).
    fn move_to_node(&mut self, stream: u32, node: u32) -> bool {
        let (Some(s), Some(t)) = (self.conn.node(stream), self.conn.node(node)) else {
            log::warn!("move refused: unknown stream {stream} or target {node}");
            return false;
        };
        if is_ours(&s.name) || !is_program_stream(&s) {
            log::warn!("move refused: {} is not another program's stream", s.name);
            return false;
        }
        if !self.fits(stream, node) {
            log::warn!("move refused: {} cannot go to {} ({})", s.name, t.name, t.class());
            return false;
        }
        let Some(serial) = t.serial() else {
            log::warn!("move refused: {} has no serial", t.name);
            return false;
        };
        if !self.conn.has_metadata() {
            log::warn!("move of {} skipped: no default metadata", s.name);
            return false;
        }
        self.conn.set_metadata(stream, "target.node", Some("Spa:Id"), Some(&node.to_string()));
        self.conn.set_metadata(stream, "target.object", Some("Spa:Id"), Some(&serial.to_string()));
        true
    }

    /// Whether a stream can go to a node: playback to a sink, recording from
    /// a source or a sink's monitor.
    fn fits(&self, stream: u32, node: u32) -> bool {
        let (Some(s), Some(t)) = (self.conn.node(stream), self.conn.node(node)) else { return false };
        match stream_kind(&s) {
            StreamKind::Playback => t.class() == "Audio/Sink",
            StreamKind::Record => matches!(t.class(), "Audio/Source" | "Audio/Sink"),
        }
    }

    fn release_stream(&mut self, stream: u32) {
        if !self.conn.has_metadata() {
            log::warn!("release of stream {stream} skipped: no default metadata");
            return;
        }
        self.conn.set_metadata(stream, "target.node", None, None);
        self.conn.set_metadata(stream, "target.object", None, None);
    }

    /// The program id behind a stream: its client's, else its own.
    fn program_of(&self, stream: u32) -> Option<String> {
        let rec = self.conn.node(stream)?;
        if let Some(cid) = rec.client_id() {
            if let Some(c) = self.conn.clients().get(&cid) {
                let bin = program_binary(c.props.get("application.process.binary").map(String::as_str).unwrap_or(""));
                let name = c.props.get("application.name").map(String::as_str).unwrap_or("");
                if let Some(id) = apps::app_id(&bin, name) {
                    return Some(id);
                }
            }
        }
        apps::app_id(&program_binary(rec.prop("application.process.binary").unwrap_or("")), rec.prop("application.name").unwrap_or(""))
    }

    fn binary_known(&self, stream: u32) -> bool {
        let Some(rec) = self.conn.node(stream) else { return false };
        if rec.prop("application.process.binary").is_some_and(|b| !b.is_empty()) {
            return true;
        }
        rec.client_id()
            .and_then(|cid| self.conn.clients().get(&cid).map(|c| c.props.contains_key("application.process.binary")))
            .unwrap_or(false)
    }

    /// Moves a new stream to its program's app-level assignment, once
    /// (chapter 20 §12.4).
    fn apply_assignment(&mut self, stream: u32) {
        if self.streams.get(&stream).is_none_or(|r| r.assigned) || !self.binary_known(stream) {
            return;
        }
        // A recording waits for its own node info: only that says whether it
        // chose its own source (§12.4).
        let is_record = self.conn.node(stream).is_some_and(|r| stream_kind(&r) == StreamKind::Record);
        if is_record && self.streams.get(&stream).is_some_and(|r| !r.info) {
            return;
        }
        if let Some(r) = self.streams.get_mut(&stream) {
            r.assigned = true;
        }
        if self.pending_moves.contains_key(&stream) {
            return;
        }
        let Some(rec) = self.conn.node(stream) else { return };
        if chose_own_source(&rec) {
            return;
        }
        let Some(app) = self.program_of(stream) else { return };
        let key = apps::route_key(stream_kind(&rec), &app);
        let Some(dev) = self.app_routes.get(&key).cloned() else { return };
        if let Some(node) = self.conn.node_id(&dev) {
            if !self.peers(stream).contains(&dev) {
                self.move_to_node(stream, node);
            }
        }
    }

    fn stream_list(&self) -> Vec<ProgramStream> {
        let nodes = self.conn.nodes();
        let mut recs: Vec<&NodeRecord> = self.streams.keys().filter_map(|id| nodes.get(id)).collect();
        recs.sort_by_key(|n| (n.serial().unwrap_or(u64::MAX), n.id));
        let mut out = Vec::new();
        for n in recs {
            let app_name = n.prop("application.name").unwrap_or("");
            let mut binary = n.prop("application.process.binary").unwrap_or("").to_owned();
            if binary.is_empty() {
                if let Some(c) = n.client_id().and_then(|cid| self.conn.clients().get(&cid).cloned()) {
                    binary = c.props.get("application.process.binary").cloned().unwrap_or_default();
                }
            }
            let portal = n.prop("pipewire.access.portal.app_id").unwrap_or("");
            let shown = display_app(app_name, &program_binary(&binary), portal, n.description());
            if shown.is_empty() {
                continue;
            }
            let title = display_title(n.prop("media.name").unwrap_or(""), app_name, &n.name, &shown);
            out.push(ProgramStream { id: n.id, kind: stream_kind(n), app: shown, title, target: None });
        }
        drop(nodes);
        for s in &mut out {
            s.target = self.target_of(s.id);
        }
        out
    }

    fn app_list(&self) -> Vec<cachyq_protocol::AvailableApp> {
        let clients: Vec<ClientInfo> = self
            .conn
            .clients()
            .values()
            .map(|c| {
                let get = |k: &str| c.props.get(k).cloned().unwrap_or_default();
                ClientInfo {
                    id: c.id,
                    app_name: get("application.name"),
                    binary: program_binary(&get("application.process.binary")),
                    api: get("client.api"),
                    portal_app_id: get("pipewire.access.portal.app_id"),
                }
            })
            .collect();
        let mut links = Vec::new();
        for id in self.streams.keys() {
            let Some(rec) = self.conn.node(*id) else { continue };
            let Some(client_id) = rec.client_id() else { continue };
            links.push(StreamLink { client_id, kind: stream_kind(&rec), target: self.target_of(*id) });
        }
        apps::available(&clients, &links, &self.app_routes)
    }

    // =======================================================================
    // Mini strips and meters (chapter 20 §9, §12.7)
    // =======================================================================

    /// Playback streams on virtual strips, mini or not (chapter 20 §12.7,
    /// §12.9): (stream, strip, program, mini).
    fn tapped_streams(&self) -> Vec<(u32, u32, String, bool)> {
        let sinks: Vec<(u32, String, bool)> = self
            .mixer
            .strips
            .iter()
            .filter(|s| s.kind == StripKind::Virtual)
            .map(|s| (s.id, strip_nodes(s.id, s.kind).control, s.mini))
            .collect();
        if sinks.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for id in self.streams.keys() {
            let Some(rec) = self.conn.node(*id) else { continue };
            if stream_kind(&rec) != StreamKind::Playback {
                continue;
            }
            let peers = self.peers(*id);
            let Some((strip, _, mini)) = sinks.iter().find(|(_, sink, _)| peers.contains(sink)) else { continue };
            let Some(app) = self.program_of(*id) else { continue };
            out.push((*id, *strip, app, *mini));
        }
        out
    }

    /// Per-app taps and gains brought up to date.
    fn update_minis(&mut self) {
        let tapped = self.tapped_streams();
        // Taps: drop those whose stream left, changed strip or program, or
        // whose strip turned mini or back.
        let stale: Vec<u32> = self
            .app_taps
            .iter()
            .filter(|(s, t)| {
                !tapped.iter().any(|(ws, wst, wa, wm)| ws == *s && *wst == t.strip && *wa == t.app && *wm == t.mini)
            })
            .map(|(s, _)| *s)
            .collect();
        for s in stale {
            if let Some(t) = self.app_taps.remove(&s) {
                self.conn.destroy_stream(t.stream);
            }
        }
        for (stream, strip, app, mini) in &tapped {
            if self.app_taps.contains_key(stream) {
                continue;
            }
            let name = app_tap(*stream);
            let acc = Arc::new(Accumulator::new());
            match self.conn.create_tap(&name, acc.clone()) {
                Ok(id) => {
                    self.app_taps.insert(*stream, AppTap { stream: id, acc, strip: *strip, mini: *mini, app: app.clone(), name });
                }
                Err(e) => log::warn!("per-app tap {name} failed: {e}"),
            }
        }
        self.relink_app_taps();
        // Gains (mini strips only): written only when the value changes;
        // back to unity once.
        let wanted: Vec<(u32, u32, String)> =
            tapped.into_iter().filter(|t| t.3).map(|(s, st, a, _)| (s, st, a)).collect();
        let ids: Vec<u32> = self.streams.keys().copied().collect();
        for id in ids {
            let want = wanted.iter().find(|(s, _, _)| *s == id).and_then(|(_, strip, app)| {
                self.mixer.strip(*strip).and_then(|st| st.app_gains.get(app)).map(|db| volume_gain(*db))
            });
            let had = self.streams.get(&id).and_then(|r| r.volume);
            let target = match (want, had) {
                (Some(g), h) if h != Some(g) => Some(g),
                (None, Some(h)) if h != 1.0 => Some(1.0),
                _ => None,
            };
            if let Some(g) = target {
                let props = Props { channel_volumes: Some(vec![g, g]), ..Props::default() };
                self.conn.write_props(id, &encode_props(&props));
                if let Some(r) = self.streams.get_mut(&id) {
                    r.volume = if want.is_some() { Some(g) } else { None };
                }
            }
        }
    }

    /// Pairs each per-app tap with its stream's current output ports.
    fn relink_app_taps(&mut self) {
        if self.app_taps.is_empty() && self.app_linker.held().is_empty() {
            return;
        }
        let mut want = BTreeSet::new();
        {
            let model = self.conn.model();
            for (stream, t) in &self.app_taps {
                let Some(tap_node) = self.conn.node_id(&t.name) else { continue };
                let outs = model.ports_of(*stream, Direction::Out);
                let ins = model.ports_of(tap_node, Direction::In);
                want.extend(match_ports(&outs, &ins));
            }
        }
        let actions = self.app_linker.reconcile_wanted(&self.conn.model(), &want, |_| true);
        self.conn.apply_links(&actions, &mut self.app_linker);
    }

    fn meter_tick(&mut self) {
        if !self.built {
            return;
        }
        self.refresh_lists();
        self.update_minis();
        let drain = |t: Option<&TapRec>| t.map(|t| t.acc.drain()).unwrap_or_else(silent);
        let strips: Vec<Levels> = self.mixer.strips.iter().map(|s| drain(self.taps.get(&strip_tap(s.id)))).collect();
        let buses: Vec<Levels> = self.mixer.buses.iter().map(|b| drain(self.taps.get(&bus_tap(b.id)))).collect();
        let now = Instant::now();
        let mut per_stream: Vec<StreamLevels> = Vec::new();
        for t in self.app_taps.values() {
            let levels = t.acc.drain();
            // Only audio actually playing into the strip makes an entry
            // (chapter 20 §9.3): a tap that read nothing or pure silence
            // since the last frame is left out.
            if !levels.iter().any(|v| *v > FLOOR_DB) {
                continue;
            }
            self.heard.note(&t.app, now);
            if t.mini {
                per_stream.push(StreamLevels { strip: t.strip, app: t.app.clone(), levels });
            }
        }
        let frame = MeterFrame { seq: self.frames.take(), strips, buses, apps: app_entries(&per_stream) };
        self.send(EngineEvent::Meters(frame));
    }

    /// Recomputes the stream and app lists; a list-refresh snapshot when
    /// either changed (chapter 20 §12.2).
    fn refresh_lists(&mut self) {
        let streams = self.stream_list();
        let apps = self.app_list();
        let quiet = self.heard.quiet(&apps, Instant::now());
        if streams != self.streams_sent || apps != self.apps_sent || quiet != self.quiet_sent {
            self.streams_sent = streams;
            self.apps_sent = apps;
            self.quiet_sent = quiet;
            let state = self.state(false);
            self.send(EngineEvent::State(state));
        }
    }

    fn slow_tick(&mut self) {
        if !self.built {
            return;
        }
        self.learn();
        self.update_minis();
        // Meters off: the taps are still judged for hearing (§12.9).
        if !self.meters_enabled {
            let now = Instant::now();
            for t in self.app_taps.values() {
                if t.acc.drain().iter().any(|v| *v > FLOOR_DB) {
                    self.heard.note(&t.app, now);
                }
            }
            // And the lists with the quiet list, so they are right when the
            // window opens (§12.2).
            self.refresh_lists();
        }
        if self.dirty {
            self.save_now();
        }
    }

    /// Learns where programs are placed (chapter 20 §12.6).
    fn learn(&mut self) {
        if !self.built || self.change.is_some() {
            return;
        }
        let available: Vec<String> = Self::visible_devices(&self.mixer.strips, &self.mixer.buses)
            .into_iter()
            .filter(|n| self.node_exists(n))
            .collect();
        let is_available = |n: &str| available.iter().any(|a| a == n);
        let now = Instant::now();
        let mut changed = false;
        // program route key → (serial, target) of each of its streams
        let mut verdicts: BTreeMap<String, Vec<(u64, Option<String>)>> = BTreeMap::new();
        let settled: Vec<u32> = self
            .streams
            .iter()
            .filter(|(id, r)| !self.pending_moves.contains_key(id) && now.duration_since(r.first_seen) >= YOUNG)
            .map(|(id, _)| *id)
            .collect();
        // Off the strips: placed before learning, so a stream that fell back to
        // a hardware device does not make the memory forget (§12.8).
        let off: Vec<u32> = {
            let strips = self.strip_sinks();
            settled.iter().copied().filter(|id| self.target_of(*id).is_some_and(|t| !strips.contains(&t))).collect()
        };
        let placed = self.place_streams(&off);
        // A stream whose remembered device is missing sits on the System strip
        // only as a fallback: that is no evidence, so it is not learned from.
        let ids: Vec<u32> = settled
            .iter()
            .copied()
            .filter(|id| !placed.contains(id) && self.home_of(*id, &available).is_some() == self.remembers(*id))
            .filter(|id| !self.conn.node(*id).is_some_and(|r| chose_own_source(&r)))
            .collect();
        for &id in &ids {
            let Some(rec) = self.conn.node(id) else { continue };
            let target = self.target_of(id);
            if let Some(key) = app_routes::key(rec.class(), rec.prop("application.name").unwrap_or(""), &rec.name) {
                changed |= app_routes::observe(&mut self.app_routes, &key, target.as_deref(), is_available);
            }
            if let Some(app) = self.program_of(id) {
                verdicts.entry(apps::route_key(stream_kind(&rec), &app)).or_default().push((rec.serial().unwrap_or(0), target));
            }
        }
        for (key, streams) in verdicts {
            let on_ours = streams
                .iter()
                .filter(|(_, t)| t.as_deref().is_some_and(is_available))
                .max_by_key(|(serial, _)| *serial)
                .map(|(_, t)| t.clone());
            let verdict = on_ours.unwrap_or_else(|| {
                streams.iter().filter(|(_, t)| t.is_some()).min_by_key(|(serial, _)| *serial).and_then(|(_, t)| t.clone())
            });
            changed |= app_routes::observe(&mut self.app_routes, &key, verdict.as_deref(), is_available);
        }
        // A program's streams on different strips come together (§12.8).
        self.place_streams(&ids);
        if changed {
            self.dirty = true;
        }
    }

    // =======================================================================
    // State, snapshots and saving
    // =======================================================================

    fn state(&self, full: bool) -> AppState {
        let _ = full;
        AppState {
            strips: self.mixer.strips.clone(),
            buses: self.mixer.buses.clone(),
            devices: self.devices_sent.clone(),
            streams: self.streams_sent.clone(),
            apps: self.apps_sent.clone(),
            quiet_apps: self.quiet_sent.clone(),
            profile_name: self.profile_name.clone(),
            profiles: self.profiles_sent.clone(),
            take_default_output: self.take_default_output,
            mini_mode: self.mini_mode,
            order: self.mixer.order.clone(),
        }
    }

    /// A full snapshot: device and profile lists rebuilt, profile marked.
    fn full_snapshot(&mut self) {
        if !self.built {
            return;
        }
        self.devices_sent = self.device_list();
        self.profiles_sent = self.store.list_profiles();
        self.streams_sent = self.stream_list();
        self.apps_sent = self.app_list();
        self.dirty = true;
        let state = self.state(true);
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

    /// Saves the open profile and the configuration file (chapter 20 §14).
    fn save_now(&mut self) {
        if !self.built || self.parking() {
            return;
        }
        self.learn();
        let p = self.profile();
        match self.store.save_profile(&self.profile_name, &p) {
            Ok(()) => {
                self.dirty = false;
                self.last_saved = Some(p);
            }
            Err(e) => log::error!("saving profile {:?} failed: {e}", self.profile_name),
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
                    for t in self.taps.values() {
                        let _ = t.acc.drain();
                    }
                    for t in self.app_taps.values() {
                        let _ = t.acc.drain();
                    }
                    let _ = self.frames.take();
                    self.next_meter = Instant::now() + METER_PERIOD;
                }
                self.meters_enabled = on;
            }
            EngineCommand::SetLabel { target, label } => {
                if !self.mixer.has(target) {
                    // Chapter 90 E-22: an unknown target is answered.
                    self.full_snapshot();
                    return;
                }
                let visible = match target {
                    Target::Strip(id) => self.mixer.strip(id).filter(|s| s.kind == StripKind::Virtual).map(|s| strip_nodes(id, s.kind).control),
                    Target::Bus(id) => (!id.is_a()).then(|| bus_nodes(id).base),
                };
                let (o, recreate) = self.mixer.set_label(target, &label);
                if recreate {
                    // Programs on the device come back once it has ports.
                    if let Some(dev) = visible {
                        let ids: Vec<u32> = self.streams.keys().copied().collect();
                        for id in ids {
                            if self.peers(id).contains(&dev) {
                                self.pending_moves.insert(id, dev.clone());
                            }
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
            // A stream of a known program moves, or is released, with the
            // whole program (chapter 20 §12.8).
            EngineCommand::MoveStream { stream, target } => match (self.conn.node_id(&target), self.program_kind(stream)) {
                (Some(node), Some((app, kind))) if self.fits(stream, node) => self.assign_app(&app, kind, Some(target)),
                (Some(node), _) => {
                    self.move_to_node(stream, node);
                }
                (None, _) => log::warn!("move refused: no node {target}"),
            },
            EngineCommand::ReleaseStream { stream } => {
                if self.streams.contains_key(&stream) {
                    match self.program_kind(stream) {
                        Some((app, kind)) => self.assign_app(&app, kind, None),
                        None => self.release_to_system(stream),
                    }
                }
            }
            EngineCommand::AssignApp { app, kind, target } => self.assign_app(&app, kind, target),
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

    fn assign_app(&mut self, app: &str, kind: StreamKind, target: Option<String>) {
        let key = apps::route_key(kind, app);
        match &target {
            Some(t) => {
                self.app_routes.insert(key, t.clone());
            }
            None => {
                self.app_routes.remove(&key);
            }
        }
        let ids: Vec<u32> = self.streams.keys().copied().collect();
        for id in ids {
            let Some(rec) = self.conn.node(id) else { continue };
            if stream_kind(&rec) != kind || self.program_of(id).as_deref() != Some(app) {
                continue;
            }
            if let Some(r) = self.streams.get_mut(&id) {
                r.first_seen = Instant::now();
            }
            // The per-stream entry follows, so it cannot pull the stream elsewhere.
            if let Some(k) = app_routes::key(rec.class(), rec.prop("application.name").unwrap_or(""), &rec.name) {
                match &target {
                    Some(t) => self.app_routes.insert(k, t.clone()),
                    None => self.app_routes.remove(&k),
                };
            }
            match &target {
                Some(t) => {
                    if let Some(node) = self.conn.node_id(t) {
                        self.move_to_node(id, node);
                    }
                }
                None => self.release_to_system(id),
            }
        }
        self.dirty = true;
        self.refresh_lists();
    }

    /// The program and direction of a stream, when its program is known.
    fn program_kind(&self, stream: u32) -> Option<(String, StreamKind)> {
        let rec = self.conn.node(stream)?;
        Some((self.program_of(stream)?, stream_kind(&rec)))
    }

    /// A released playback stream goes to the System strip; a recording one,
    /// or any stream when there is no System strip, to the default (§12.8).
    fn release_to_system(&mut self, stream: u32) {
        let playback = self.conn.node(stream).is_some_and(|r| stream_kind(&r) == StreamKind::Playback);
        let system = self.system_strip().and_then(|s| self.conn.node_id(&s));
        match system {
            Some(node) if playback => {
                self.move_to_node(stream, node);
            }
            _ => self.release_stream(stream),
        }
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

    /// Makes a loaded profile the open one through a whole-mixer change.
    fn open(&mut self, name: &str, p: Profile) {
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
        // The open profile: settle the replacement first.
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
        // The deleted profile is not saved on its way out.
        self.dirty = false;
        match replacement {
            Some((n, p)) => self.open(&n, p),
            None => {
                let fresh = next_default_name(&self.store.list_profiles());
                let (strips, buses) = starter_layout(Shape::Full, &devices);
                self.profile_name = fresh;
                self.app_routes = AppRoutes::new();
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
                    if let Err(e) = self.store.save_config(&persist::Config { last_profile: to.to_owned() }) {
                        log::error!("could not update the configuration file: {e}");
                    }
                }
            }
            Err(e) => log::warn!("renaming profile {from:?} to {to:?} refused: {e:?}"),
        }
        self.full_snapshot();
    }

    /// The shutdown command (chapter 20 §15): save, back up, release
    /// everything, stop. The event stream ends when the thread returns.
    fn shutdown(&mut self) {
        self.steps.enter(StartStep::ShuttingDown);
        if self.built && !self.parking() {
            self.save_now();
            if let Some(p) = &self.last_saved {
                if let Err(e) = self.store.write_backup(&self.profile_name, p) {
                    log::error!("writing the backup copy failed: {e}");
                }
            }
        }
        self.end_change();
        for (_, t) in std::mem::take(&mut self.app_taps) {
            self.conn.destroy_stream(t.stream);
        }
        self.drop_all_taps();
        self.linker.release_all();
        self.app_linker.release_all();
        self.conn.release_all();
        self.modules.clear();
        if !self.lost {
            // Let the daemon see every release before the connection closes.
            self.conn.roundtrip(Duration::from_millis(500));
        }
        self.quit = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_names_in_both_forms() {
        assert_eq!(default_name(r#"{"name":"alsa_output.x"}"#).as_deref(), Some("alsa_output.x"));
        assert_eq!(default_name("{ name = alsa_output.y }").as_deref(), Some("alsa_output.y"));
        assert_eq!(default_name("{ \"name\": \"a b\" }").as_deref(), Some("a b"));
        assert_eq!(default_name("{}"), None);
        assert_eq!(json_name("x\"y"), r#"{"name":"x\"y"}"#);
    }
}
