//! The engine's building blocks driven one at a time, for the tier-A tests
//! (chapter 90 §4): load one strip or bus module, make or drop the links of
//! one route through the link reconciler, attach a meter tap, write and read
//! `Props`, and play a test tone. It is the test's own PipeWire client, with
//! its own loop, and runs nothing of the whole engine.
//!
//! Only the private-daemon tests use it. B1 fixes the shape the tests call;
//! Built on the same `pw::Connection` the engine thread uses. Unloading a
//! module also removes the taps on its nodes.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cachyq_protocol::{BusState, Levels, StripState};

use crate::linking::{Linker, Removal, RouteSet};
use crate::meter::Accumulator;
use crate::{modargs, names};
use crate::params::{decode_props, encode_props, DecodedProps, Props};
use crate::pw::{Connection, GraphEvent, ModuleId, Removed, StreamId, ToneParams};

/// A loaded strip or bus module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleKey(pub u32);

/// A test tone: a playback stream of a 1 kHz sine, 32-bit float at 48 kHz,
/// that nothing links automatically.
#[derive(Debug, Clone, PartialEq)]
pub struct ToneSpec {
    /// Peak amplitude of the sine, 0…1.
    pub amplitude: f32,
    /// The stream's node name, so a test can route it.
    pub node_name: String,
    /// Extra stream properties (e.g. `application.name`).
    pub props: Vec<(String, String)>,
    /// Channels it starts with: 2 (FL, FR), or 1 (FL only) …
    pub channels: u32,
    /// … in which case the FR port is added after this delay (E-44).
    pub add_fr_after: Option<Duration>,
}

impl ToneSpec {
    /// A stereo tone with the given amplitude and node name.
    pub fn stereo(amplitude: f32, node_name: &str) -> Self {
        ToneSpec { amplitude, node_name: node_name.to_owned(), props: Vec::new(), channels: 2, add_fr_after: None }
    }
}

/// A playing test tone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToneKey(pub u32);

/// The test's own connection to the daemon, with the building blocks.
pub struct Bench {
    conn: Connection,
    linker: Linker,
    routes: RouteSet,
    dirty: bool,
    /// Taps the bench created: stream, tap name, measured node. A tap goes
    /// with the module whose node it measures.
    taps: Vec<(StreamId, String, String)>,
    /// Loaded modules and the stem of their node names.
    modules: Vec<(ModuleKey, String)>,
}

const FILTER_CHAIN: &str = "libpipewire-module-filter-chain";

impl Bench {
    /// Connects to the daemon named by `PIPEWIRE_REMOTE` and follows its registry.
    pub fn connect() -> Bench {
        let mut conn = Connection::connect("cachyq-bench").expect("the bench connects to PipeWire");
        conn.roundtrip(Duration::from_secs(2));
        let mut bench = Bench { conn, linker: Linker::new(), routes: RouteSet::new(), dirty: false, taps: Vec::new(), modules: Vec::new() };
        bench.handle_events();
        bench
    }

    /// Loads one strip's filter-chain module (chapter 20 §2, §5); an error for a
    /// module that cannot be loaded (N-11).
    pub fn load_strip(&mut self, strip: &StripState) -> Result<ModuleKey, String> {
        let m = ModuleKey(self.conn.load_module(FILTER_CHAIN, &modargs::strip_args(strip))?.0);
        self.modules.push((m, names::strip_nodes(strip.id, strip.kind).base));
        Ok(m)
    }

    /// Loads one bus's filter-chain module.
    pub fn load_bus(&mut self, bus: &BusState) -> Result<ModuleKey, String> {
        let m = ModuleKey(self.conn.load_module(FILTER_CHAIN, &modargs::bus_args(bus))?.0);
        self.modules.push((m, names::bus_nodes(bus.id).base));
        Ok(m)
    }

    /// Unloads a module, and removes the taps on its nodes.
    pub fn unload(&mut self, module: ModuleKey) {
        self.conn.unload_module(ModuleId(module.0));
        let Some(pos) = self.modules.iter().position(|(m, _)| *m == module) else { return };
        let (_, base) = self.modules.remove(pos);
        let stem = format!("{base}.");
        let (gone, kept): (Vec<_>, Vec<_>) =
            self.taps.drain(..).partition(|(_, _, node)| *node == base || node.starts_with(&stem));
        self.taps = kept;
        for (id, tap, node) in gone {
            self.conn.destroy_stream(id);
            self.routes.remove(&node, &tap);
        }
        self.reconcile();
    }

    /// Wants (or stops wanting) the links of one route, output node → input
    /// node, and lets the reconciler make or remove them (chapter 20 §7).
    pub fn set_route(&mut self, output_node: &str, input_node: &str, on: bool) {
        if on {
            self.routes.add(output_node, input_node);
        } else {
            self.routes.remove(output_node, input_node);
        }
        self.reconcile();
    }

    /// Creates a passive meter tap named `tap_name` on a node's output
    /// (chapter 20 §9).
    pub fn tap(&mut self, tap_name: &str, node: &str) -> Arc<Accumulator> {
        let acc = Arc::new(Accumulator::new());
        let id = self.conn.create_tap(tap_name, acc.clone()).expect("the tap stream is created");
        self.taps.push((id, tap_name.to_owned(), node.to_owned()));
        self.set_route(node, tap_name, true);
        acc
    }

    /// Writes `Props` to a node (chapter 20 §8).
    pub fn write(&mut self, node: &str, props: &Props) {
        match self.conn.node_id(node) {
            Some(id) => {
                self.conn.write_props(id, &encode_props(props));
            }
            None => log::warn!("bench: no node {node} to write to"),
        }
    }

    /// Reads a node's current `Props`.
    pub fn read(&mut self, node: &str) -> Option<DecodedProps> {
        let id = self.conn.node_id(node)?;
        self.conn.request_props(id);
        let mut found: Option<DecodedProps> = None;
        for ev in self.conn.roundtrip(Duration::from_secs(2)) {
            if let GraphEvent::Props { node, bytes } = &ev {
                if *node == id {
                    if let Some(d) = decode_props(bytes) {
                        // The filter-chain reports its controls in the object
                        // that carries `params`; keep that one.
                        if d.params.is_some() || found.is_none() {
                            found = Some(d);
                        }
                    }
                }
            }
            self.handle(ev);
        }
        self.after_events();
        found
    }

    /// Starts a test tone.
    pub fn tone(&mut self, spec: &ToneSpec) -> ToneKey {
        let params = ToneParams {
            node_name: spec.node_name.clone(),
            amplitude: spec.amplitude,
            frequency: 1000.0,
            channels: spec.channels,
            props: spec.props.clone(),
        };
        let id = match spec.add_fr_after {
            Some(after) => self.conn.create_growing_tone(&params, after),
            None => self.conn.create_tone(&params),
        }
        .expect("the tone stream is created");
        ToneKey(id.0)
    }

    pub fn stop_tone(&mut self, tone: ToneKey) {
        self.conn.destroy_stream(StreamId(tone.0));
    }

    /// Runs the loop for a while, handling registry events and reconciling.
    pub fn run_for(&mut self, time: Duration) {
        let deadline = Instant::now() + time;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            self.conn.iterate(left.min(Duration::from_millis(10)));
            self.handle_events();
        }
    }

    fn handle_events(&mut self) {
        for ev in self.conn.take_events() {
            self.handle(ev);
        }
        self.after_events();
    }

    fn handle(&mut self, ev: GraphEvent) {
        match ev {
            GraphEvent::PortAdded { .. } => self.dirty = true,
            GraphEvent::LinkAdded(l) => self.linker.link_announced(l.out_port, l.in_port, l.id),
            GraphEvent::Removed(r) => {
                let id = match &r {
                    Removed::Node(n) => n.id,
                    Removed::Port(p) => p.id,
                    Removed::Link(l) => l.id,
                    Removed::Client(id) | Removed::Metadata(id) | Removed::Other(id) => *id,
                };
                let removal = self.linker.global_removed(id, &self.conn.model());
                match removal {
                    Removal::RemovedByOther => self.dirty = true,
                    Removal::Forgotten => self.conn.retain_links(&self.linker.held()),
                    Removal::Unrelated => {}
                }
            }
            _ => {}
        }
    }

    fn after_events(&mut self) {
        if std::mem::take(&mut self.dirty) {
            self.reconcile();
        }
    }

    fn reconcile(&mut self) {
        let actions = self.linker.reconcile(&self.conn.model(), &self.routes);
        self.conn.apply_links(&actions, &mut self.linker);
    }

    /// A measurement (chapter 90 §4): drain the tap, run for the window,
    /// drain again.
    pub fn measure(&mut self, tap: &Accumulator, window: Duration) -> Levels {
        let _ = tap.drain();
        self.run_for(window);
        tap.drain()
    }
}
