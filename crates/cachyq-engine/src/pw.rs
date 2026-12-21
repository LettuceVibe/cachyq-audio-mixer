//! The engine's PipeWire connection (chapter 20 §1, §1.2, §2.1, §7–§9).
//!
//! `Connection` owns one main loop, one context and one core, follows the
//! registry into a plain model of the graph, and offers the handful of
//! operations the engine and the tier-A bench need: load and unload
//! filter-chain modules in-process, create and release links, write and read
//! `Props`, set `default` metadata keys, and run meter taps and test tones.
//!
//! Callbacks never call back into the owner. They update the shared model and
//! queue `GraphEvent`s; the owner runs the loop with `iterate` and then takes
//! the events with `take_events`, so all decisions happen in ordinary code on
//! the loop's thread.

use std::any::Any;
use std::cell::{Cell, Ref, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::ffi::{c_void, CString};
use std::io::Cursor;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};
use std::sync::{Arc, Once};
use std::time::{Duration, Instant};

use pipewire as pw;
use pw::properties::{properties, PropertiesBox};
use pw::registry::GlobalObject;
use pw::spa;
use pw::types::ObjectType;
use spa::param::ParamType;
use spa::pod::Pod;

use crate::linking::{Direction, GraphModel, LinkActions, LinkInfo, Linker, PortInfo};
use crate::meter::{samples_from_bytes, Accumulator};

/// A node global as the registry describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeRecord {
    pub id: u32,
    pub name: String,
    pub props: BTreeMap<String, String>,
}

impl NodeRecord {
    pub fn prop(&self, key: &str) -> Option<&str> {
        self.props.get(key).map(String::as_str)
    }
    pub fn class(&self) -> &str {
        self.prop("media.class").unwrap_or("")
    }
    /// `node.description`, falling back to the name.
    pub fn description(&self) -> &str {
        self.prop("node.description").filter(|d| !d.is_empty()).unwrap_or(&self.name)
    }
    pub fn serial(&self) -> Option<u64> {
        self.prop("object.serial").and_then(|s| s.parse().ok())
    }
    pub fn client_id(&self) -> Option<u32> {
        self.prop("client.id").and_then(|s| s.parse().ok())
    }
}

/// A client global; once bound, its info properties are merged in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientRecord {
    pub id: u32,
    pub props: BTreeMap<String, String>,
    pub info_seen: bool,
}

/// What a removed global was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removed {
    Node(NodeRecord),
    Port(PortInfo),
    Link(LinkInfo),
    Client(u32),
    Metadata(u32),
    Other(u32),
}

/// Something the registry, the core or a bound object reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphEvent {
    NodeAdded(u32),
    PortAdded { id: u32, node: u32 },
    LinkAdded(LinkInfo),
    ClientAdded(u32),
    /// A bound client's info arrived.
    ClientInfo(u32),
    /// The `default` metadata was announced (and is bound by `take_events`).
    MetadataAdded(u32),
    /// A key of the `default` metadata changed.
    Metadata { subject: u32, key: Option<String>, type_: Option<String>, value: Option<String> },
    Removed(Removed),
    /// A round trip finished.
    Done(i32),
    CoreError { id: u32, seq: i32, res: i32, message: String },
    /// A `Props` param of a bound node, as raw pod bytes.
    Props { node: u32, bytes: Vec<u8> },
    /// A bound node's info arrived; its properties were merged in.
    NodeInfo(u32),
}

impl GraphEvent {
    /// The core reported that the connection itself is gone (chapter 20 §1).
    pub fn is_connection_lost(&self) -> bool {
        matches!(self, GraphEvent::CoreError { id: 0, res, .. } if *res == -32)
    }
}

#[derive(Default)]
struct Shared {
    model: GraphModel,
    nodes: BTreeMap<u32, NodeRecord>,
    clients: BTreeMap<u32, ClientRecord>,
    /// Globals that can be bound later (nodes, clients, the metadata).
    globals: HashMap<u32, GlobalObject<PropertiesBox>>,
    metadata_id: Option<u32>,
    /// The `default` metadata's current keys: (subject, key) → (type, value).
    metadata: BTreeMap<(u32, String), (Option<String>, String)>,
    events: VecDeque<GraphEvent>,
}

fn dict_map(dict: Option<&spa::utils::dict::DictRef>) -> BTreeMap<String, String> {
    dict.map(|d| d.iter().map(|(k, v)| (k.to_owned(), v.to_owned())).collect()).unwrap_or_default()
}

impl Shared {
    fn global(&mut self, g: &GlobalObject<&spa::utils::dict::DictRef>) {
        let props = g.props;
        let get = |k: &str| props.and_then(|p| p.get(k));
        match g.type_ {
            ObjectType::Node => {
                let Some(name) = get("node.name") else { return };
                let rec = NodeRecord { id: g.id, name: name.to_owned(), props: dict_map(props) };
                self.model.add_node(g.id, name);
                self.nodes.insert(g.id, rec);
                self.globals.insert(g.id, g.to_owned());
                self.events.push_back(GraphEvent::NodeAdded(g.id));
            }
            ObjectType::Port => {
                let Some(node) = get("node.id").and_then(|s| s.parse().ok()) else { return };
                let direction = match get("port.direction") {
                    Some("in") => Direction::In,
                    Some("out") => Direction::Out,
                    _ => return,
                };
                let channel = get("audio.channel").unwrap_or("UNK");
                self.model.add_port(g.id, node, direction, channel);
                self.events.push_back(GraphEvent::PortAdded { id: g.id, node });
            }
            ObjectType::Link => {
                let num = |k: &str| get(k).and_then(|s| s.parse::<u32>().ok());
                let (Some(out_node), Some(out_port), Some(in_node), Some(in_port)) = (
                    num("link.output.node"),
                    num("link.output.port"),
                    num("link.input.node"),
                    num("link.input.port"),
                ) else {
                    return;
                };
                let link = LinkInfo { id: g.id, out_node, out_port, in_node, in_port };
                self.model.add_link(link.clone());
                self.events.push_back(GraphEvent::LinkAdded(link));
            }
            ObjectType::Client => {
                self.clients.insert(g.id, ClientRecord { id: g.id, props: dict_map(props), info_seen: false });
                self.globals.insert(g.id, g.to_owned());
                self.events.push_back(GraphEvent::ClientAdded(g.id));
            }
            ObjectType::Metadata => {
                if get("metadata.name") == Some("default") && self.metadata_id.is_none() {
                    self.metadata_id = Some(g.id);
                    self.globals.insert(g.id, g.to_owned());
                    self.events.push_back(GraphEvent::MetadataAdded(g.id));
                }
            }
            _ => {}
        }
    }

    fn global_remove(&mut self, id: u32) {
        self.globals.remove(&id);
        let what = if let Some(n) = self.nodes.remove(&id) {
            Removed::Node(n)
        } else if let Some(p) = self.model.ports.iter().find(|p| p.id == id).cloned() {
            Removed::Port(p)
        } else if let Some(l) = self.model.links.iter().find(|l| l.id == id).cloned() {
            Removed::Link(l)
        } else if self.clients.remove(&id).is_some() {
            Removed::Client(id)
        } else if self.metadata_id == Some(id) {
            self.metadata_id = None;
            self.metadata.clear();
            Removed::Metadata(id)
        } else {
            Removed::Other(id)
        };
        self.model.remove_global(id);
        self.events.push_back(GraphEvent::Removed(what));
    }
}

/// The core's `error` event, received through a raw listener.
struct ErrorListener {
    // Boxed so their addresses stay fixed while registered.
    hook: Box<spa::sys::spa_hook>,
    _events: Box<pw::sys::pw_core_events>,
    shared: *mut Rc<RefCell<Shared>>,
}

unsafe extern "C" fn core_error(
    data: *mut c_void,
    id: u32,
    seq: i32,
    res: i32,
    message: *const std::os::raw::c_char,
) {
    let shared = &*(data as *const Rc<RefCell<Shared>>);
    let message =
        if message.is_null() { String::new() } else { std::ffi::CStr::from_ptr(message).to_string_lossy().into_owned() };
    log::warn!("PipeWire error on object {id} (seq {seq}): {res} {message}");
    shared.borrow_mut().events.push_back(GraphEvent::CoreError { id, seq, res, message });
}

impl ErrorListener {
    fn new(core: &pw::core::CoreRc, shared: Rc<RefCell<Shared>>) -> ErrorListener {
        let mut events: Box<pw::sys::pw_core_events> = Box::new(unsafe { std::mem::zeroed() });
        events.version = pw::sys::PW_VERSION_CORE_EVENTS;
        events.error = Some(core_error);
        let mut hook: Box<spa::sys::spa_hook> = Box::new(unsafe { std::mem::zeroed() });
        let shared = Box::into_raw(Box::new(shared));
        unsafe {
            let hook_ptr: *mut spa::sys::spa_hook = &mut *hook;
            spa::spa_interface_call_method!(
                core.as_raw_ptr(),
                pw::sys::pw_core_methods,
                add_listener,
                hook_ptr.cast(),
                &*events as *const pw::sys::pw_core_events,
                shared as *mut c_void
            );
        }
        ErrorListener { hook, _events: events, shared }
    }
}

impl Drop for ErrorListener {
    fn drop(&mut self) {
        unsafe {
            spa::utils::hook::remove(*self.hook);
            drop(Box::from_raw(self.shared));
        }
    }
}

/// A module loaded into the engine's own context. The module may destroy
/// itself (its streams failed); the hook notices so it is never freed twice.
struct LoadedModule {
    ptr: NonNull<pw::sys::pw_impl_module>,
    // Boxed so their addresses stay fixed while registered.
    hook: Box<spa::sys::spa_hook>,
    _events: Box<pw::sys::pw_impl_module_events>,
    alive: Box<Cell<bool>>,
}

unsafe extern "C" fn module_destroyed(data: *mut c_void) {
    // Called while the module is being destroyed, by whoever destroys it.
    let alive = &*(data as *const Cell<bool>);
    alive.set(false);
}

impl LoadedModule {
    fn destroy(mut self) {
        if self.alive.get() {
            unsafe {
                spa::utils::hook::remove(*self.hook);
                pw::sys::pw_impl_module_destroy(self.ptr.as_ptr());
            }
            self.alive.set(false);
        }
        // Keep the hook memory alive until here.
        let _ = &mut self.hook;
    }
}

/// Handle to a loaded module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ModuleId(pub u32);

/// Handle to a node the connection created through a factory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CreatedNode(u32);

/// Handle to a stream the connection owns (a tap or a tone).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StreamId(pub u32);

struct OwnedStream {
    // Field order is drop order: the listener goes before the stream.
    _listener: Box<dyn Any>,
    stream: pw::stream::StreamRc,
}

struct BoundNode {
    _listener: pw::node::NodeListener,
    proxy: pw::node::Node,
}

struct BoundClient {
    _listener: pw::client::ClientListener,
    _proxy: pw::client::Client,
}

struct BoundMetadata {
    _listener: pw::metadata::MetadataListener,
    proxy: pw::metadata::Metadata,
}

/// A test tone (chapter 90 §4) or any other playback stream the connection
/// plays itself.
#[derive(Debug, Clone, PartialEq)]
pub struct ToneParams {
    pub node_name: String,
    pub amplitude: f32,
    pub frequency: f32,
    pub channels: u32,
    pub props: Vec<(String, String)>,
}

/// A tone made with a filter rather than a stream, so ports can be added
/// while it plays: it starts with one FL port and gains FR later (chapter 90
/// E-44, a program whose second channel appears late).
struct GrowingTone {
    filter: NonNull<pw::sys::pw_filter>,
    _hook: Box<spa::sys::spa_hook>,
    _events: Box<pw::sys::pw_filter_events>,
    state: Box<FilterTone>,
    add_fr_at: Option<Instant>,
}

struct FilterTone {
    ports: [AtomicPtr<c_void>; 2],
    /// Phase as f64 bits; only the realtime thread changes it.
    phase: AtomicU64,
    step: f64,
    amplitude: f32,
}

unsafe extern "C" fn filter_tone_process(data: *mut c_void, position: *mut spa::sys::spa_io_position) {
    let t = &*(data as *const FilterTone);
    if position.is_null() {
        return;
    }
    let n = (*position).clock.duration as u32;
    let start = f64::from_bits(t.phase.load(Ordering::Relaxed));
    for port in &t.ports {
        let port = port.load(Ordering::Acquire);
        if port.is_null() {
            continue;
        }
        let buf = pw::sys::pw_filter_get_dsp_buffer(port, n) as *mut f32;
        if buf.is_null() {
            continue;
        }
        let out = std::slice::from_raw_parts_mut(buf, n as usize);
        let mut ph = start;
        for v in out.iter_mut() {
            *v = ph.sin() as f32 * t.amplitude;
            ph += t.step;
        }
    }
    let end = (start + t.step * n as f64) % std::f64::consts::TAU;
    t.phase.store(end.to_bits(), Ordering::Relaxed);
}

impl GrowingTone {
    fn add_port(&self, index: usize, channel: &str) -> bool {
        let props = properties! {
            "format.dsp" => "32 bit float mono audio",
            "port.name" => format!("output_{channel}"),
            "audio.channel" => channel,
        };
        let port = unsafe {
            pw::sys::pw_filter_add_port(
                self.filter.as_ptr(),
                spa::sys::SPA_DIRECTION_OUTPUT,
                pw::sys::pw_filter_port_flags_PW_FILTER_PORT_FLAG_MAP_BUFFERS,
                0,
                props.into_raw(),
                std::ptr::null_mut(),
                0,
            )
        };
        self.state.ports[index].store(port, Ordering::Release);
        !port.is_null()
    }
}

impl Drop for GrowingTone {
    fn drop(&mut self) {
        // Destroying the filter stops the realtime callback before returning,
        // so the boxed state may go right after.
        unsafe { pw::sys::pw_filter_destroy(self.filter.as_ptr()) };
    }
}

static INIT: Once = Once::new();

/// The connection. Every field is used from the thread that created it.
pub struct Connection {
    // Field order is drop order: everything that refers to the core goes first.
    links: HashMap<(u32, u32), pw::link::Link>,
    created: BTreeMap<u32, pw::node::Node>,
    streams: BTreeMap<StreamId, OwnedStream>,
    growing: BTreeMap<StreamId, GrowingTone>,
    nodes: HashMap<u32, BoundNode>,
    clients: HashMap<u32, BoundClient>,
    metadata: Option<BoundMetadata>,
    modules: BTreeMap<ModuleId, LoadedModule>,
    _registry_listener: pw::registry::Listener,
    registry: pw::registry::RegistryRc,
    _core_listener: pw::core::Listener,
    _error_listener: ErrorListener,
    core: pw::core::CoreRc,
    context: pw::context::ContextRc,
    mainloop: pw::main_loop::MainLoopRc,
    shared: Rc<RefCell<Shared>>,
    next_key: u32,
}

impl Connection {
    /// Connects to the daemon `PIPEWIRE_REMOTE` names (or the default one),
    /// as a manager client (chapter 20 §1), and starts following the registry.
    pub fn connect(app_name: &str) -> Result<Connection, String> {
        INIT.call_once(pw::init);
        let mainloop = pw::main_loop::MainLoopRc::new(None).map_err(|e| format!("main loop: {e}"))?;
        let context = pw::context::ContextRc::new(&mainloop, None).map_err(|e| format!("context: {e}"))?;
        let core = context
            .connect_rc(Some(properties! {
                "media.category" => "Manager",
                "application.name" => app_name,
            }))
            .map_err(|e| format!("connecting to PipeWire: {e}"))?;
        let shared = Rc::new(RefCell::new(Shared::default()));
        let core_listener = core
            .add_listener_local()
            .done({
                let shared = shared.clone();
                move |id, seq| {
                    if id == pw::core::PW_ID_CORE {
                        shared.borrow_mut().events.push_back(GraphEvent::Done(seq.seq()));
                    }
                }
            })
            .register();
        // Errors are taken through a listener of our own: the binding's
        // error callback reads the message without checking it for NULL,
        // and the server does send errors without one.
        let error_listener = ErrorListener::new(&core, shared.clone());
        let registry = core.get_registry_rc().map_err(|e| format!("registry: {e}"))?;
        let registry_listener = registry
            .add_listener_local()
            .global({
                let shared = shared.clone();
                move |g| shared.borrow_mut().global(g)
            })
            .global_remove({
                let shared = shared.clone();
                move |id| shared.borrow_mut().global_remove(id)
            })
            .register();
        Ok(Connection {
            links: HashMap::new(),
            created: BTreeMap::new(),
            streams: BTreeMap::new(),
            growing: BTreeMap::new(),
            nodes: HashMap::new(),
            clients: HashMap::new(),
            metadata: None,
            modules: BTreeMap::new(),
            _registry_listener: registry_listener,
            registry,
            _core_listener: core_listener,
            _error_listener: error_listener,
            core,
            context,
            mainloop,
            shared,
            next_key: 1,
        })
    }

    fn key(&mut self) -> u32 {
        let k = self.next_key;
        self.next_key = self.next_key.wrapping_add(1).max(1);
        k
    }

    pub fn main_loop(&self) -> &pw::main_loop::MainLoopRc {
        &self.mainloop
    }

    /// Runs the loop once, waiting at most `timeout` for something to happen.
    pub fn iterate(&mut self, timeout: Duration) {
        self.mainloop.loop_().iterate(pw::loop_::Timeout::Finite(timeout));
        let now = Instant::now();
        for tone in self.growing.values_mut() {
            if tone.add_fr_at.is_some_and(|at| at <= now) {
                tone.add_fr_at = None;
                tone.add_port(1, "FR");
            }
        }
    }

    /// Asks for a round trip; its `Done` event carries the returned number.
    pub fn sync(&self) -> Option<i32> {
        self.core.sync(0).ok().map(|s| s.seq())
    }

    /// Takes the queued events. Bookkeeping that needs the registry happens
    /// here: the `default` metadata is bound when it appears, and bindings of
    /// removed globals are dropped.
    pub fn take_events(&mut self) -> Vec<GraphEvent> {
        let events: Vec<GraphEvent> = self.shared.borrow_mut().events.drain(..).collect();
        for ev in &events {
            match ev {
                GraphEvent::MetadataAdded(id) => self.bind_metadata(*id),
                GraphEvent::Removed(Removed::Node(n)) => {
                    self.nodes.remove(&n.id);
                }
                GraphEvent::Removed(Removed::Client(id)) => {
                    self.clients.remove(id);
                }
                GraphEvent::Removed(Removed::Metadata(_)) => self.metadata = None,
                _ => {}
            }
        }
        // Binding may itself have queued nothing yet; anything new comes on
        // the next iteration.
        events
    }

    // ----- the model -------------------------------------------------------

    pub fn model(&self) -> Ref<'_, GraphModel> {
        Ref::map(self.shared.borrow(), |s| &s.model)
    }

    pub fn nodes(&self) -> Ref<'_, BTreeMap<u32, NodeRecord>> {
        Ref::map(self.shared.borrow(), |s| &s.nodes)
    }

    pub fn node(&self, id: u32) -> Option<NodeRecord> {
        self.shared.borrow().nodes.get(&id).cloned()
    }

    /// The newest node with this name (the highest id while two share it).
    pub fn node_id(&self, name: &str) -> Option<u32> {
        self.shared.borrow().nodes.values().filter(|n| n.name == name).map(|n| n.id).max()
    }

    pub fn clients(&self) -> Ref<'_, BTreeMap<u32, ClientRecord>> {
        Ref::map(self.shared.borrow(), |s| &s.clients)
    }

    /// Whether the `default` metadata exists and is bound.
    pub fn has_metadata(&self) -> bool {
        self.metadata.is_some()
    }

    /// A key of the `default` metadata on subject 0, if set.
    pub fn metadata_value(&self, key: &str) -> Option<String> {
        self.shared.borrow().metadata.get(&(0, key.to_owned())).map(|(_, v)| v.clone())
    }

    /// Every key on one subject.
    pub fn metadata_keys(&self, subject: u32) -> Vec<(String, String)> {
        self.shared
            .borrow()
            .metadata
            .iter()
            .filter(|((s, _), _)| *s == subject)
            .map(|((_, k), (_, v))| (k.clone(), v.clone()))
            .collect()
    }

    // ----- modules ---------------------------------------------------------

    /// Loads a module into this process's context.
    pub fn load_module(&mut self, name: &str, args: &str) -> Result<ModuleId, String> {
        let cname = CString::new(name).map_err(|_| "module name contains NUL".to_owned())?;
        let cargs = CString::new(args).map_err(|_| "module arguments contain NUL".to_owned())?;
        let raw = unsafe {
            pw::sys::pw_context_load_module(self.context.as_raw_ptr(), cname.as_ptr(), cargs.as_ptr(), std::ptr::null_mut())
        };
        let Some(ptr) = NonNull::new(raw) else {
            return Err(format!("loading {name} failed: {}", std::io::Error::last_os_error()));
        };
        let alive = Box::new(Cell::new(true));
        let mut events: Box<pw::sys::pw_impl_module_events> = Box::new(unsafe { std::mem::zeroed() });
        events.version = pw::sys::PW_VERSION_IMPL_MODULE_EVENTS;
        events.destroy = Some(module_destroyed);
        let mut hook: Box<spa::sys::spa_hook> = Box::new(unsafe { std::mem::zeroed() });
        unsafe {
            pw::sys::pw_impl_module_add_listener(
                ptr.as_ptr(),
                &mut *hook,
                &*events,
                &*alive as *const Cell<bool> as *mut c_void,
            );
        }
        let id = ModuleId(self.key());
        self.modules.insert(id, LoadedModule { ptr, hook, _events: events, alive });
        Ok(id)
    }

    /// Destroys a module; its nodes leave the graph at once.
    pub fn unload_module(&mut self, id: ModuleId) {
        if let Some(m) = self.modules.remove(&id) {
            m.destroy();
        }
    }

    pub fn module_alive(&self, id: ModuleId) -> bool {
        self.modules.get(&id).is_some_and(|m| m.alive.get())
    }

    // ----- links -----------------------------------------------------------

    fn create_link(&mut self, out_port: u32, in_port: u32) -> bool {
        let (out_node, in_node) = {
            let s = self.shared.borrow();
            let node_of = |p: u32| s.model.ports.iter().find(|x| x.id == p).map(|x| x.node);
            match (node_of(out_port), node_of(in_port)) {
                (Some(o), Some(i)) => (o, i),
                _ => return false,
            }
        };
        let props = properties! {
            "link.output.node" => out_node.to_string(),
            "link.output.port" => out_port.to_string(),
            "link.input.node" => in_node.to_string(),
            "link.input.port" => in_port.to_string(),
            "object.linger" => "false",
        };
        match self.core.create_object::<pw::link::Link>("link-factory", &props) {
            Ok(link) => {
                self.links.insert((out_port, in_port), link);
                true
            }
            Err(e) => {
                log::warn!("creating link {out_port}->{in_port} failed: {e}");
                false
            }
        }
    }

    /// Carries out a reconcile's actions; a creation that fails at once is
    /// forgotten again so a later reconcile retries it.
    pub fn apply_links(&mut self, actions: &LinkActions, linker: &mut Linker) {
        for pair in &actions.release {
            self.links.remove(pair);
        }
        for &(o, i) in &actions.create {
            if !self.create_link(o, i) {
                linker.forget(o, i);
            }
        }
    }

    /// Asks the server to destroy a global the engine did not make: a stray
    /// link into a recording stream (chapter 20 §12.4). Allowed because the
    /// engine connects as a manager client (chapter 20 §1).
    pub fn destroy_global(&self, id: u32) {
        let _ = self.registry.destroy_global(id);
    }

    /// Drops the proxies of links no longer held (their ports went away and
    /// the server already destroyed them).
    pub fn retain_links(&mut self, held: &[(u32, u32)]) {
        self.links.retain(|pair, _| held.contains(pair));
    }

    /// Creates a node through a factory, owned by this connection (with
    /// `object.linger = false` it goes when the handle is dropped).
    pub fn create_node(&mut self, factory: &str, props: &[(String, String)]) -> Option<CreatedNode> {
        let mut p = PropertiesBox::new();
        for (k, v) in props {
            p.insert(k.as_str(), v.as_str());
        }
        match self.core.create_object::<pw::node::Node>(factory, &p) {
            Ok(node) => {
                let key = self.key();
                self.created.insert(key, node);
                Some(CreatedNode(key))
            }
            Err(e) => {
                log::warn!("creating a node through {factory} failed: {e}");
                None
            }
        }
    }

    pub fn destroy_node(&mut self, node: CreatedNode) {
        self.created.remove(&node.0);
    }

    /// Releases every link (dropping a proxy destroys its link).
    pub fn release_all_links(&mut self) {
        self.links.clear();
    }

    // ----- nodes and Props -------------------------------------------------

    fn bound_node(&mut self, id: u32) -> Option<&BoundNode> {
        if !self.nodes.contains_key(&id) {
            let proxy: pw::node::Node = {
                let s = self.shared.borrow();
                let g = s.globals.get(&id)?;
                if g.type_ != ObjectType::Node {
                    return None;
                }
                self.registry.bind(g).ok()?
            };
            let shared = self.shared.clone();
            let info_shared = self.shared.clone();
            let listener = proxy
                .add_listener_local()
                .info(move |info| {
                    let mut s = info_shared.borrow_mut();
                    let Some(rec) = s.nodes.get_mut(&id) else { return };
                    // Info values win only when present and not empty.
                    for (k, v) in dict_map(info.props()) {
                        if !v.is_empty() {
                            rec.props.insert(k, v);
                        }
                    }
                    s.events.push_back(GraphEvent::NodeInfo(id));
                })
                .param(move |_seq, kind, _index, _next, pod| {
                    if kind == ParamType::Props {
                        if let Some(pod) = pod {
                            shared.borrow_mut().events.push_back(GraphEvent::Props { node: id, bytes: pod.as_bytes().to_vec() });
                        }
                    }
                })
                .register();
            self.nodes.insert(id, BoundNode { _listener: listener, proxy });
        }
        self.nodes.get(&id)
    }

    /// Binds a node (if not bound yet). Returns whether it is bound.
    pub fn bind_node(&mut self, id: u32) -> bool {
        self.bound_node(id).is_some()
    }

    pub fn is_bound(&self, id: u32) -> bool {
        self.nodes.contains_key(&id)
    }

    /// Forgets a node's proxy (it is bound afresh when needed).
    pub fn unbind_node(&mut self, id: u32) {
        self.nodes.remove(&id);
    }

    /// Writes a `Props` pod to a node, binding it first if needed.
    pub fn write_props(&mut self, id: u32, pod_bytes: &[u8]) -> bool {
        let Some(pod) = Pod::from_bytes(pod_bytes) else {
            log::warn!("refusing to write a malformed Props pod");
            return false;
        };
        match self.bound_node(id) {
            Some(n) => {
                n.proxy.set_param(ParamType::Props, 0, pod);
                true
            }
            None => false,
        }
    }

    /// Asks a node for its `Props`; they come back as `GraphEvent::Props`.
    pub fn request_props(&mut self, id: u32) -> bool {
        match self.bound_node(id) {
            Some(n) => {
                n.proxy.enum_params(0, Some(ParamType::Props), 0, u32::MAX);
                true
            }
            None => false,
        }
    }

    // ----- clients ---------------------------------------------------------

    /// Binds a client so its full properties arrive (`GraphEvent::ClientInfo`).
    pub fn bind_client(&mut self, id: u32) -> bool {
        if self.clients.contains_key(&id) {
            return true;
        }
        let proxy: pw::client::Client = {
            let s = self.shared.borrow();
            let Some(g) = s.globals.get(&id) else { return false };
            if g.type_ != ObjectType::Client {
                return false;
            }
            match self.registry.bind(g) {
                Ok(p) => p,
                Err(_) => return false,
            }
        };
        let shared = self.shared.clone();
        let listener = proxy
            .add_listener_local()
            .info(move |info| {
                let mut s = shared.borrow_mut();
                if let Some(rec) = s.clients.get_mut(&id) {
                    rec.props.extend(dict_map(info.props()));
                    rec.info_seen = true;
                    s.events.push_back(GraphEvent::ClientInfo(id));
                }
            })
            .register();
        self.clients.insert(id, BoundClient { _listener: listener, _proxy: proxy });
        true
    }

    // ----- metadata --------------------------------------------------------

    fn bind_metadata(&mut self, id: u32) {
        let bound: Result<pw::metadata::Metadata, _> = {
            let s = self.shared.borrow();
            let Some(g) = s.globals.get(&id) else { return };
            self.registry.bind(g)
        };
        let Ok(proxy) = bound else {
            log::warn!("binding the default metadata failed");
            return;
        };
        let shared = self.shared.clone();
        let listener = proxy
            .add_listener_local()
            .property(move |subject, key, type_, value| {
                let mut s = shared.borrow_mut();
                match (key, value) {
                    (Some(k), Some(v)) => {
                        s.metadata.insert((subject, k.to_owned()), (type_.map(str::to_owned), v.to_owned()));
                    }
                    (Some(k), None) => {
                        s.metadata.remove(&(subject, k.to_owned()));
                    }
                    (None, _) => s.metadata.retain(|(sub, _), _| *sub != subject),
                }
                s.events.push_back(GraphEvent::Metadata {
                    subject,
                    key: key.map(str::to_owned),
                    type_: type_.map(str::to_owned),
                    value: value.map(str::to_owned),
                });
                0
            })
            .register();
        self.metadata = Some(BoundMetadata { _listener: listener, proxy });
    }

    /// Sets (or with `None`, clears) a key of the `default` metadata. False
    /// when there is no such metadata.
    pub fn set_metadata(&self, subject: u32, key: &str, type_: Option<&str>, value: Option<&str>) -> bool {
        match &self.metadata {
            Some(m) => {
                m.proxy.set_property(subject, key, type_, value);
                true
            }
            None => false,
        }
    }

    // ----- streams ---------------------------------------------------------

    fn format_pod(channels: u32, rate: u32) -> Vec<u8> {
        let mut info = spa::param::audio::AudioInfoRaw::new();
        info.set_format(spa::param::audio::AudioFormat::F32LE);
        if rate != 0 {
            info.set_rate(rate);
        }
        info.set_channels(channels);
        let mut position = [0u32; spa::param::audio::MAX_CHANNELS];
        position[0] = spa::sys::SPA_AUDIO_CHANNEL_FL;
        position[1] = spa::sys::SPA_AUDIO_CHANNEL_FR;
        info.set_position(position);
        spa::pod::serialize::PodSerializer::serialize(
            Cursor::new(Vec::new()),
            &spa::pod::Value::Object(spa::pod::Object {
                type_: spa::sys::SPA_TYPE_OBJECT_Format,
                id: spa::sys::SPA_PARAM_EnumFormat,
                properties: info.into(),
            }),
        )
        .expect("an audio format pod always serialises")
        .0
        .into_inner()
    }

    /// Creates a meter tap (chapter 20 §9.1): a passive capture stream, float
    /// stereo FL/FR at the graph's rate, no target and no autoconnect, whose
    /// process callback runs on this loop and feeds `acc`.
    pub fn create_tap(&mut self, tap_name: &str, acc: Arc<Accumulator>) -> Result<StreamId, String> {
        let props = properties! {
            "media.type" => "Audio",
            "media.category" => "Capture",
            "node.name" => tap_name,
            "media.name" => tap_name,
            "node.passive" => "true",
            "node.autoconnect" => "false",
            "node.virtual" => "true",
        };
        let stream = pw::stream::StreamRc::new(self.core.clone(), tap_name, props).map_err(|e| format!("tap {tap_name}: {e}"))?;
        struct TapData {
            acc: Arc<Accumulator>,
            channels: usize,
        }
        let listener = stream
            .add_local_listener_with_user_data(TapData { acc, channels: 2 })
            .param_changed(|_, data, id, param| {
                let Some(param) = param else { return };
                if id != ParamType::Format.as_raw() {
                    return;
                }
                let mut info = spa::param::audio::AudioInfoRaw::new();
                if info.parse(param).is_ok() && info.channels() > 0 {
                    data.channels = info.channels() as usize;
                }
            })
            .process(|stream, data| {
                let Some(mut buffer) = stream.dequeue_buffer() else { return };
                let datas = buffer.datas_mut();
                let Some(d) = datas.first_mut() else { return };
                let (offset, size) = (d.chunk().offset() as usize, d.chunk().size() as usize);
                if let Some(bytes) = d.data() {
                    let start = offset.min(bytes.len());
                    let end = start.saturating_add(size).min(bytes.len());
                    let samples = samples_from_bytes(&bytes[start..end]);
                    data.acc.add(&samples, data.channels);
                }
            })
            .register()
            .map_err(|e| format!("tap {tap_name}: {e}"))?;
        let pod = Self::format_pod(2, 0);
        let mut params = [Pod::from_bytes(&pod).expect("format pod")];
        stream
            .connect(spa::utils::Direction::Input, None, pw::stream::StreamFlags::MAP_BUFFERS, &mut params)
            .map_err(|e| format!("tap {tap_name}: {e}"))?;
        let id = StreamId(self.key());
        self.streams.insert(id, OwnedStream { _listener: Box::new(listener), stream });
        Ok(id)
    }

    /// Plays a sine on a playback stream that nothing links automatically.
    /// The samples are made on PipeWire's realtime thread so the tone never
    /// stutters while this loop is not being run.
    pub fn create_tone(&mut self, tone: &ToneParams) -> Result<StreamId, String> {
        let mut props = properties! {
            "media.type" => "Audio",
            "media.category" => "Playback",
            "node.name" => tone.node_name.as_str(),
            "media.name" => tone.node_name.as_str(),
            "node.autoconnect" => "false",
        };
        for (k, v) in &tone.props {
            props.insert(k.as_str(), v.as_str());
        }
        let stream = pw::stream::StreamRc::new(self.core.clone(), &tone.node_name, props).map_err(|e| format!("tone: {e}"))?;
        const RATE: u32 = 48_000;
        struct ToneData {
            phase: f64,
            step: f64,
            amplitude: f32,
            channels: usize,
        }
        let data = ToneData {
            phase: 0.0,
            step: std::f64::consts::TAU * tone.frequency as f64 / RATE as f64,
            amplitude: tone.amplitude,
            channels: tone.channels.max(1) as usize,
        };
        let listener = stream
            .add_local_listener_with_user_data(data)
            .process(|stream, t| {
                let Some(mut buffer) = stream.dequeue_buffer() else { return };
                let requested = buffer.requested() as usize;
                let datas = buffer.datas_mut();
                let Some(d) = datas.first_mut() else { return };
                let stride = 4 * t.channels;
                let mut frames = 0;
                if let Some(bytes) = d.data() {
                    frames = bytes.len() / stride;
                    if requested > 0 {
                        frames = frames.min(requested);
                    }
                    for f in 0..frames {
                        let v = (t.phase.sin() as f32 * t.amplitude).to_le_bytes();
                        t.phase += t.step;
                        if t.phase >= std::f64::consts::TAU {
                            t.phase -= std::f64::consts::TAU;
                        }
                        for c in 0..t.channels {
                            let at = f * stride + c * 4;
                            bytes[at..at + 4].copy_from_slice(&v);
                        }
                    }
                }
                let chunk = d.chunk_mut();
                *chunk.offset_mut() = 0;
                *chunk.stride_mut() = stride as i32;
                *chunk.size_mut() = (frames * stride) as u32;
            })
            .register()
            .map_err(|e| format!("tone: {e}"))?;
        let pod = Self::format_pod(tone.channels.max(1), RATE);
        let mut params = [Pod::from_bytes(&pod).expect("format pod")];
        stream
            .connect(
                spa::utils::Direction::Output,
                None,
                pw::stream::StreamFlags::MAP_BUFFERS | pw::stream::StreamFlags::RT_PROCESS,
                &mut params,
            )
            .map_err(|e| format!("tone: {e}"))?;
        let id = StreamId(self.key());
        self.streams.insert(id, OwnedStream { _listener: Box::new(listener), stream });
        Ok(id)
    }

    /// A tone that starts with an FL port only and gains an FR port after
    /// `after` (counted while this loop runs).
    pub fn create_growing_tone(&mut self, tone: &ToneParams, after: Duration) -> Result<StreamId, String> {
        let mut props = properties! {
            "media.type" => "Audio",
            "media.category" => "Playback",
            "media.class" => "Stream/Output/Audio",
            "node.name" => tone.node_name.as_str(),
            "media.name" => tone.node_name.as_str(),
            "node.autoconnect" => "false",
        };
        for (k, v) in &tone.props {
            props.insert(k.as_str(), v.as_str());
        }
        let name = CString::new(tone.node_name.as_str()).map_err(|_| "tone name contains NUL".to_owned())?;
        let raw = unsafe { pw::sys::pw_filter_new(self.core.as_raw_ptr(), name.as_ptr(), props.into_raw()) };
        let filter = NonNull::new(raw).ok_or_else(|| "creating the tone filter failed".to_owned())?;
        let state = Box::new(FilterTone {
            ports: [AtomicPtr::new(std::ptr::null_mut()), AtomicPtr::new(std::ptr::null_mut())],
            phase: AtomicU64::new(0f64.to_bits()),
            step: std::f64::consts::TAU * tone.frequency as f64 / 48_000.0,
            amplitude: tone.amplitude,
        });
        let mut events: Box<pw::sys::pw_filter_events> = Box::new(unsafe { std::mem::zeroed() });
        events.version = pw::sys::PW_VERSION_FILTER_EVENTS;
        events.process = Some(filter_tone_process);
        let mut hook: Box<spa::sys::spa_hook> = Box::new(unsafe { std::mem::zeroed() });
        unsafe {
            pw::sys::pw_filter_add_listener(
                filter.as_ptr(),
                &mut *hook,
                &*events,
                &*state as *const FilterTone as *mut c_void,
            );
        }
        let g = GrowingTone { filter, _hook: hook, _events: events, state, add_fr_at: Some(Instant::now() + after) };
        g.add_port(0, "FL");
        let r = unsafe {
            pw::sys::pw_filter_connect(filter.as_ptr(), pw::sys::pw_filter_flags_PW_FILTER_FLAG_RT_PROCESS, std::ptr::null_mut(), 0)
        };
        if r < 0 {
            return Err(format!("connecting the tone filter failed: {r}"));
        }
        let id = StreamId(self.key());
        self.growing.insert(id, g);
        Ok(id)
    }

    /// Disconnects and destroys one of the connection's streams.
    pub fn destroy_stream(&mut self, id: StreamId) {
        if let Some(s) = self.streams.remove(&id) {
            let _ = s.stream.disconnect();
        }
        self.growing.remove(&id);
    }

    /// Releases everything this connection created: links, streams, bound
    /// proxies and modules (chapter 20 §15). The connection stays open.
    pub fn release_all(&mut self) {
        self.links.clear();
        self.created.clear();
        let ids: Vec<StreamId> = self.streams.keys().copied().collect();
        for id in ids {
            self.destroy_stream(id);
        }
        self.growing.clear();
        self.nodes.clear();
        self.clients.clear();
        let mods: Vec<ModuleId> = self.modules.keys().copied().collect();
        for id in mods {
            self.unload_module(id);
        }
    }

    /// Runs round trips until the daemon has seen every request sent so far.
    pub fn roundtrip(&mut self, limit: Duration) -> Vec<GraphEvent> {
        let mut out = Vec::new();
        let Some(seq) = self.sync() else { return out };
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            self.iterate(Duration::from_millis(10));
            let evs = self.take_events();
            let done = evs.iter().any(|e| *e == GraphEvent::Done(seq));
            out.extend(evs);
            if done {
                break;
            }
        }
        out
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.release_all();
        self.metadata = None;
    }
}
