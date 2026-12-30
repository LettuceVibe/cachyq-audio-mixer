//! What the tier-A and tier-E tests see of the private daemon (chapter 90
//! §4–§5, §7), through the stock command-line clients: the graph as `pw-dump`
//! reports it, metadata writes, null sinks made and destroyed at run time,
//! outside link removal, players, and stopping and restarting the daemon.
//!
//! Every helper that touches the daemon checks the harness's guard first.
#![allow(dead_code)] // each test file uses a different part

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use cachyq_protocol::product::{NODE_PREFIX, TEST_DAEMON_VAR};
use serde_json::Value;

/// Fails at once unless the harness set the guard and the named variant.
pub fn require_variant(variant: &str) {
    assert!(
        std::env::var(TEST_DAEMON_VAR).as_deref() == Ok("1"),
        "{TEST_DAEMON_VAR} is not 1: these tests create PipeWire devices and must run \
         inside the private-daemon harness (make test-audio), not as plain ignored tests"
    );
    let actual = std::env::var("CACHYQ_TEST_VARIANT").unwrap_or_default();
    assert_eq!(actual, variant, "this test needs harness variant {variant}");
}

/// `<prefix><rest>`, e.g. `name("strip.1.out")`.
pub fn name(rest: &str) -> String {
    format!("{NODE_PREFIX}{rest}")
}

/// The harness's null sink and (H2) source.
pub fn test_sink() -> String {
    std::env::var("CACHYQ_TEST_SINK").expect("the harness names its sink")
}
pub fn test_source() -> String {
    std::env::var("CACHYQ_TEST_SOURCE").expect("the harness names its source (H2)")
}

// ---------------------------------------------------------------------------
// The graph
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Node {
    pub id: u32,
    pub name: String,
    pub class: String,
    pub description: String,
    pub props: Value,
    /// `info.params` as `pw-dump` lists them (`Props` among them).
    pub params: Value,
}

impl Node {
    pub fn prop(&self, key: &str) -> Option<String> {
        self.props.get(key).map(|v| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string()))
    }
}

#[derive(Debug, Clone)]
pub struct Port {
    pub id: u32,
    pub node: u32,
    pub input: bool,
    pub channel: String,
}

#[derive(Debug, Clone)]
pub struct Link {
    pub id: u32,
    pub out_node: u32,
    pub out_port: u32,
    pub in_node: u32,
    pub in_port: u32,
}

#[derive(Debug, Clone)]
pub struct MetaEntry {
    pub metadata: String,
    pub subject: u32,
    pub key: String,
    pub kind: String,
    pub value: Value,
}

#[derive(Debug, Clone)]
pub struct Client {
    pub id: u32,
    pub pid: Option<u32>,
    pub app_name: String,
}

/// One `pw-dump` of the daemon.
#[derive(Debug, Clone, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub ports: Vec<Port>,
    pub links: Vec<Link>,
    pub metadata: Vec<MetaEntry>,
    pub clients: Vec<Client>,
}

fn num(v: &Value) -> Option<u32> {
    v.as_u64().map(|n| n as u32).or_else(|| v.as_str().and_then(|s| s.parse().ok()))
}

pub fn graph() -> Graph {
    let out = Command::new("pw-dump").stderr(Stdio::null()).output().expect("pw-dump runs");
    assert!(out.status.success(), "pw-dump failed");
    let all: Vec<Value> = serde_json::from_slice(&out.stdout).expect("pw-dump prints JSON");
    let mut g = Graph::default();
    for o in &all {
        let id = num(&o["id"]).unwrap_or(u32::MAX);
        let info = &o["info"];
        let props = &info["props"];
        match o["type"].as_str().unwrap_or("") {
            "PipeWire:Interface:Node" => {
                let Some(name) = props["node.name"].as_str() else { continue };
                g.nodes.push(Node {
                    id,
                    name: name.to_owned(),
                    class: props["media.class"].as_str().unwrap_or("").to_owned(),
                    description: props["node.description"].as_str().unwrap_or(name).to_owned(),
                    props: props.clone(),
                    params: info["params"].clone(),
                });
            }
            "PipeWire:Interface:Port" => {
                let Some(node) = num(&props["node.id"]) else { continue };
                g.ports.push(Port {
                    id,
                    node,
                    input: info["direction"].as_str() == Some("input"),
                    channel: props["audio.channel"].as_str().unwrap_or("UNK").to_owned(),
                });
            }
            "PipeWire:Interface:Link" => g.links.push(Link {
                id,
                out_node: num(&info["output-node-id"]).unwrap_or(0),
                out_port: num(&info["output-port-id"]).unwrap_or(0),
                in_node: num(&info["input-node-id"]).unwrap_or(0),
                in_port: num(&info["input-port-id"]).unwrap_or(0),
            }),
            "PipeWire:Interface:Metadata" => {
                let metadata = o["props"]["metadata.name"].as_str().unwrap_or("").to_owned();
                for e in o["metadata"].as_array().into_iter().flatten() {
                    g.metadata.push(MetaEntry {
                        metadata: metadata.clone(),
                        subject: num(&e["subject"]).unwrap_or(0),
                        key: e["key"].as_str().unwrap_or("").to_owned(),
                        kind: e["type"].as_str().unwrap_or("").to_owned(),
                        value: e["value"].clone(),
                    });
                }
            }
            "PipeWire:Interface:Client" => g.clients.push(Client {
                id,
                pid: num(&props["application.process.id"]),
                app_name: props["application.name"].as_str().unwrap_or("").to_owned(),
            }),
            _ => {}
        }
    }
    g
}

impl Graph {
    pub fn node(&self, name: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.name == name)
    }
    pub fn node_by_id(&self, id: u32) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }
    /// Every node whose name starts with the node prefix.
    pub fn ours(&self) -> Vec<&Node> {
        self.nodes.iter().filter(|n| n.name.starts_with(NODE_PREFIX)).collect()
    }
    pub fn ports_of(&self, node: &str) -> Vec<&Port> {
        let Some(n) = self.node(node) else { return Vec::new() };
        self.ports.iter().filter(|p| p.node == n.id).collect()
    }
    /// Links from any node named `from` to any node named `to`.
    pub fn links_between(&self, from: &str, to: &str) -> Vec<&Link> {
        self.links
            .iter()
            .filter(|l| {
                self.node_by_id(l.out_node).is_some_and(|n| n.name == from)
                    && self.node_by_id(l.in_node).is_some_and(|n| n.name == to)
            })
            .collect()
    }
    pub fn links_into(&self, to: &str) -> Vec<&Link> {
        self.links.iter().filter(|l| self.node_by_id(l.in_node).is_some_and(|n| n.name == to)).collect()
    }
    pub fn links_from(&self, from: &str) -> Vec<&Link> {
        self.links.iter().filter(|l| self.node_by_id(l.out_node).is_some_and(|n| n.name == from)).collect()
    }
    /// Names of the nodes a node's output is linked to.
    pub fn linked_to(&self, from: &str) -> Vec<String> {
        let mut v: Vec<String> =
            self.links_from(from).iter().filter_map(|l| self.node_by_id(l.in_node)).map(|n| n.name.clone()).collect();
        v.sort();
        v.dedup();
        v
    }
    /// Names of the nodes feeding a node's input (what a recorder records).
    pub fn fed_by(&self, to: &str) -> Vec<String> {
        let mut v: Vec<String> =
            self.links_into(to).iter().filter_map(|l| self.node_by_id(l.out_node)).map(|n| n.name.clone()).collect();
        v.sort();
        v.dedup();
        v
    }
    /// A key of the `default` metadata (subject 0).
    pub fn default_key(&self, key: &str) -> Option<&MetaEntry> {
        self.metadata.iter().find(|e| e.metadata == "default" && e.subject == 0 && e.key == key)
    }
    /// A key of the `default` metadata about another subject.
    pub fn subject_key(&self, subject: u32, key: &str) -> Option<&MetaEntry> {
        self.metadata.iter().find(|e| e.metadata == "default" && e.subject == subject && e.key == key)
    }
    pub fn clients_of_pid(&self, pid: u32) -> usize {
        self.clients.iter().filter(|c| c.pid == Some(pid)).count()
    }
    /// The `Props` objects a node reports.
    pub fn props(&self, node: &str) -> Vec<Value> {
        self.node(node).and_then(|n| n.params["Props"].as_array().cloned()).unwrap_or_default()
    }
    /// `channelVolumes` from a node's `Props`.
    pub fn channel_volumes(&self, node: &str) -> Option<Vec<f64>> {
        self.props(node).iter().find_map(|p| p["channelVolumes"].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()))
    }
    /// One plugin control from a node's `Props` (`params` is a flat list of
    /// key, value, key, value …).
    pub fn param(&self, node: &str, key: &str) -> Option<f64> {
        self.props(node).iter().find_map(|p| {
            let list = p["params"].as_array()?;
            list.chunks(2).find_map(|kv| (kv[0].as_str() == Some(key)).then(|| kv.get(1).and_then(Value::as_f64)).flatten())
        })
    }
}

/// `{"name":"<x>"}` as metadata JSON values carry it.
pub fn json_name(v: &Value) -> Option<String> {
    let v = match v {
        Value::String(s) => serde_json::from_str::<Value>(s).ok()?,
        other => other.clone(),
    };
    v.get("name").and_then(Value::as_str).map(str::to_owned)
}

/// Polls the graph every 50 ms until `f` gives a value or `within` passes.
pub fn poll<T>(what: &str, within: Duration, f: impl Fn(&Graph) -> Option<T>) -> T {
    let deadline = Instant::now() + within;
    loop {
        if let Some(v) = f(&graph()) {
            return v;
        }
        assert!(Instant::now() < deadline, "gave up after {within:?} waiting for {what}");
        thread::sleep(Duration::from_millis(50));
    }
}

/// Every node of ours is gone (GATE-5 inside one test).
pub fn assert_none_of_ours(when: &str) {
    let g = graph();
    let left: Vec<&str> = g.ours().iter().map(|n| n.name.as_str()).collect();
    assert!(left.is_empty(), "{when}: nodes of ours are still there: {left:?}");
}

// ---------------------------------------------------------------------------
// Changing the daemon from outside
// ---------------------------------------------------------------------------

fn run(cmd: &mut Command, what: &str) -> String {
    let out = cmd.stderr(Stdio::piped()).output().unwrap_or_else(|e| panic!("{what}: {e}"));
    assert!(out.status.success(), "{what} failed: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Writes a key of the `default` metadata as strict JSON `{"name":…}`
/// (chapter 90 §7.3, H1).
pub fn set_default(key: &str, node_name: &str) {
    let value = format!("{{\"name\":\"{node_name}\"}}");
    run(Command::new("pw-metadata").args(["-n", "default", "0", key, &value, "Spa:String:JSON"]), "pw-metadata");
}

/// Removes a key of the `default` metadata.
pub fn clear_default(key: &str) {
    run(Command::new("pw-metadata").args(["-n", "default", "-d", "0", key]), "pw-metadata -d");
}

/// Writes any metadata key.
pub fn set_metadata(subject: u32, key: &str, value: &str, kind: &str) {
    let subject = subject.to_string();
    run(Command::new("pw-metadata").args(["-n", "default", &subject, key, value, kind]), "pw-metadata");
}

/// Makes a lingering null node through the adapter factory, with the
/// harness's port configuration, and returns its global id.
pub fn create_null_node(node_name: &str, class: &str, positions: &str) -> u32 {
    let props = format!(
        "{{ factory.name = support.null-audio-sink node.name = \"{node_name}\" node.description = \"{node_name}\" \
         media.class = \"{class}\" audio.position = [ {positions} ] object.linger = true \
         adapter.auto-port-config = {{ mode = dsp monitor = false control = false position = preserve }} }}"
    );
    run(Command::new("pw-cli").args(["create-node", "adapter", &props]), "pw-cli create-node");
    poll(&format!("{node_name} to appear"), Duration::from_secs(5), |g| g.node(node_name).map(|n| n.id))
}

pub fn create_null_sink(node_name: &str) -> u32 {
    create_null_node(node_name, "Audio/Sink", "FL FR")
}

/// Destroys any global (node, link) as another client would.
pub fn destroy(id: u32) {
    run(Command::new("pw-cli").args(["destroy", &id.to_string()]), "pw-cli destroy");
}

/// Removes one link the way a patchbay or `pw-link -d` does.
pub fn unlink(link_id: u32) {
    run(Command::new("pw-link").args(["-d", &link_id.to_string()]), "pw-link -d");
}

/// Links every output port of one node to the matching input of another, as
/// a test (not the engine) does.
pub fn link_nodes(from: &str, to: &str) {
    run(Command::new("pw-link").args([from, to]), "pw-link");
}

/// Links one output port to one input port by id, as a test does. Its exit
/// status is not checked: pw-link waits for the link to settle and reports
/// a failure when someone destroys it first, which is what the engine does
/// to a stray link into a recording (chapter 20 §12.4).
pub fn link_ports(out_port: u32, in_port: u32) {
    let _ = Command::new("pw-link").args([&out_port.to_string(), &in_port.to_string()]).stderr(Stdio::null()).status();
}

// ---------------------------------------------------------------------------
// Players (tier E)
// ---------------------------------------------------------------------------

/// A stock playback client playing an endless 1 kHz tone (chapter 90 §5.6).
pub struct Player {
    child: Child,
    pub node_name: String,
}

impl Player {
    /// `pw-cat --playback` (or `binary`, a copy of it) with a fixed
    /// `application.name`, aimed at `target` (or at nothing).
    pub fn start(binary: Option<&Path>, app_name: &str, node_name: &str, target: Option<&str>, amplitude: f32) -> Player {
        Player::start_with(binary, app_name, node_name, target, move || amplitude)
    }

    /// The same, with the amplitude asked for anew at every millisecond, so
    /// a test can let one stream fall silent and sound again (E-68).
    pub fn start_with(
        binary: Option<&Path>,
        app_name: &str,
        node_name: &str,
        target: Option<&str>,
        amplitude: impl Fn() -> f32 + Send + 'static,
    ) -> Player {
        let mut cmd = Command::new(binary.map(Path::as_os_str).unwrap_or("pw-cat".as_ref()));
        cmd.args(["--playback", "--raw", "--format", "f32", "--rate", "48000", "--channels", "2"]);
        if let Some(t) = target {
            cmd.args(["--target", t]);
        }
        let props = format!("{{ application.name = \"{app_name}\" node.name = \"{node_name}\" }}");
        cmd.args(["-P", &props, "-"]);
        let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("player starts");
        let mut stdin = child.stdin.take().expect("player stdin");
        thread::spawn(move || {
            let mut block = Vec::with_capacity(48 * 2 * 4);
            // Ends when the player exits and the pipe breaks.
            loop {
                let amplitude = amplitude();
                block.clear();
                for i in 0..48 {
                    let s = amplitude * (2.0 * std::f32::consts::PI * i as f32 / 48.0).sin();
                    block.extend_from_slice(&s.to_ne_bytes());
                    block.extend_from_slice(&s.to_ne_bytes());
                }
                if stdin.write_all(&block).is_err() {
                    break;
                }
            }
        });
        Player { child, node_name: node_name.to_owned() }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A stock recording client (`pw-cat --record`) with a fixed
/// `application.name`, discarding what it records.
pub struct Recorder {
    child: Child,
    pub node_name: String,
}

impl Recorder {
    pub fn start(app_name: &str, node_name: &str) -> Recorder {
        let props = format!("{{ application.name = \"{app_name}\" node.name = \"{node_name}\" }}");
        let child = Command::new("pw-cat")
            .args(["--record", "--raw", "--format", "f32", "--rate", "48000", "--channels", "2", "-P", &props, "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("recorder starts");
        Recorder { child, node_name: node_name.to_owned() }
    }

    /// `pw-cat --record` (or `binary`, a copy of it) that names what it
    /// records, as a screen recorder does: a sink's monitor (E-62) or a
    /// source (E-63).
    pub fn start_aimed(binary: Option<&Path>, app_name: &str, node_name: &str, target: &str, is_sink: bool) -> Recorder {
        let props = format!("{{ application.name = \"{app_name}\" node.name = \"{node_name}\" stream.capture.sink = {is_sink} }}");
        let child = Command::new(binary.map(Path::as_os_str).unwrap_or("pw-cat".as_ref()))
            .args(["--record", "--raw", "--format", "f32", "--rate", "48000", "--channels", "2", "--target", target, "-P", &props, "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("recorder starts");
        Recorder { child, node_name: node_name.to_owned() }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A copy of the stock player under a name no denylist holds (E-56).
pub fn player_copy(dir: &Path, file_name: &str) -> PathBuf {
    let which = run(Command::new("sh").args(["-c", "command -v pw-cat"]), "command -v pw-cat");
    let to = dir.join(file_name);
    std::fs::copy(which.trim(), &to).expect("copy the player");
    to
}

// ---------------------------------------------------------------------------
// The daemon itself (E-09)
// ---------------------------------------------------------------------------

/// Kills the private daemon the harness started.
pub fn kill_daemon() {
    let pid = std::env::var("CACHYQ_TEST_DAEMON_PID").expect("the harness exports the daemon's pid");
    run(Command::new("kill").args(["-KILL", &pid]), "kill the private daemon");
}

/// Starts a new daemon on the same runtime directory; the harness stops it.
pub fn restart_daemon() {
    let dir = std::env::var("CACHYQ_TEST_DIR").expect("the harness exports its directory");
    assert!(dir.contains(cachyq_protocol::product::TEST_DIR_MARKER), "not the harness's directory: {dir}");
    let core = std::env::var("CACHYQ_TEST_CORE").expect("the harness exports the core name");
    let child = Command::new("pipewire")
        .env("PIPEWIRE_CORE", &core)
        .env_remove("PIPEWIRE_REMOTE")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("pipewire starts");
    std::fs::write(Path::new(&dir).join("restarted.pid"), child.id().to_string()).expect("record the pid");
    // The killed daemon's socket file may still be there, so wait until the
    // new one answers.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !Command::new("pw-cli").args(["info", "0"]).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()) {
        assert!(Instant::now() < deadline, "the restarted daemon did not answer within 5 s");
        thread::sleep(Duration::from_millis(50));
    }
}
