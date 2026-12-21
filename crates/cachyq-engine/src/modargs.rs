//! The argument text of each filter-chain module (chapter 20 §2), and the
//! placeholder sink's properties (chapter 20 §11.2).
//!
//! The text is deterministic: the keep rule of a whole-mixer change compares
//! it byte for byte, so the same strip or bus always yields the same text.

use std::fmt::Write as _;

use cachyq_protocol::product::{APP_NAME, DEVICE_PREFIX};
use cachyq_protocol::{BusId, BusState, StripKind, StripState};

use crate::names::{bus_capture_nodes, bus_nodes, hold_sink, strip_nodes};

const LV2_BASE: &str = "http://lsp-plug.in/plugins/lv2/";

/// A string as a quoted SPA-JSON string.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Builds one `{ key = value … }` block.
struct Block(Vec<(&'static str, String)>);

impl Block {
    fn new() -> Self {
        Block(Vec::new())
    }
    fn raw(mut self, key: &'static str, value: &str) -> Self {
        self.0.push((key, value.to_owned()));
        self
    }
    fn text(self, key: &'static str, value: &str) -> Self {
        self.raw(key, &quote(value))
    }
    /// The two settings every node of ours carries.
    fn ours(self) -> Self {
        self.raw("node.virtual", "true").raw("state.restore-props", "false")
    }
    fn render(&self, indent: &str) -> String {
        let mut s = String::from("{\n");
        for (k, v) in &self.0 {
            let _ = writeln!(s, "{indent}  {k} = {v}");
        }
        s.push_str(indent);
        s.push('}');
        s
    }
}

const STEREO: &str = "[ FL FR ]";

fn plugin_node(name: &str, plugin: &str) -> String {
    format!("{{ type = lv2 name = {name} plugin = {} }}", quote(&format!("{LV2_BASE}{plugin}")))
}

fn strip_graph() -> String {
    let mut links = String::new();
    for (from, to) in [("gate", "comp"), ("comp", "eq")] {
        for ch in ["l", "r"] {
            let _ = write!(links, "\n      {{ output = \"{from}:out_{ch}\" input = \"{to}:in_{ch}\" }}");
        }
    }
    format!(
        "{{\n    nodes = [\n      {}\n      {}\n      {}\n    ]\n    links = [{links}\n    ]\n    \
         inputs = [ \"gate:in_l\" \"gate:in_r\" ]\n    outputs = [ \"eq:out_l\" \"eq:out_r\" ]\n  }}",
        plugin_node("gate", "gate_stereo"),
        plugin_node("comp", "compressor_stereo"),
        plugin_node("eq", "para_equalizer_x16_stereo"),
    )
}

fn bus_graph() -> String {
    format!(
        "{{\n    nodes = [\n      {}\n    ]\n    links = [ ]\n    \
         inputs = [ \"lim:in_l\" \"lim:in_r\" ]\n    outputs = [ \"lim:out_l\" \"lim:out_r\" ]\n  }}",
        plugin_node("lim", "limiter_stereo"),
    )
}

fn module(label: &str, graph: String, capture: Block, playback: Block) -> String {
    format!(
        "{{\n  node.description = {l}\n  media.name = {l}\n  filter.graph = {graph}\n  \
         capture.props = {}\n  playback.props = {}\n}}\n",
        capture.render("  "),
        playback.render("  "),
        l = quote(label),
    )
}

/// The filter-chain arguments for a strip, as SPA-JSON text. A hardware
/// strip's device is not part of them: it is a route.
pub fn strip_args(strip: &StripState) -> String {
    let n = strip_nodes(strip.id, strip.kind);
    let label = &strip.label;
    let capture = match strip.kind {
        StripKind::Virtual => Block::new()
            .text("node.name", &n.control)
            .text("node.description", &format!("{DEVICE_PREFIX}{label}"))
            .text("media.class", "Audio/Sink")
            .raw("audio.position", STEREO),
        StripKind::Hardware => Block::new()
            .text("node.name", &n.control)
            .text("node.description", &format!("{label} (capture)"))
            .text("media.class", "Stream/Input/Audio")
            .raw("node.autoconnect", "false")
            .raw("stream.capture.sink", "false")
            .raw("node.dont-reconnect", "true"),
    }
    .ours();
    let playback = Block::new()
        .text("node.name", &n.output)
        .text("node.description", &format!("{label} (out)"))
        .text("media.class", "Stream/Output/Audio")
        .raw("node.autoconnect", "false")
        .raw("node.dont-reconnect", "true")
        .ours();
    module(label, strip_graph(), capture, playback)
}

/// The filter-chain arguments for a bus, as SPA-JSON text. The id's letter
/// alone decides the shape: an A bus plays to its target (or nowhere), a B
/// bus is a source.
pub fn bus_args(bus: &BusState) -> String {
    let n = bus_nodes(bus.id);
    let label = &bus.label;
    let capture = Block::new()
        .text("node.name", &n.input)
        .text("node.description", &format!("{label} (in)"))
        .text("media.class", "Stream/Input/Audio")
        .raw("node.autoconnect", "false")
        .raw("node.dont-reconnect", "true")
        .ours();
    let playback = if bus.id.is_a() {
        let b = Block::new()
            .text("node.name", &n.meter_point)
            .text("node.description", &format!("{label} (out)"))
            .text("media.class", "Stream/Output/Audio");
        match &bus.target_hw_key {
            // The session manager links it to its sink; it must not move it
            // elsewhere when the sink goes.
            Some(target) => b.text("target.object", target).raw("node.dont-reconnect", "true"),
            None => b.raw("node.autoconnect", "false").raw("node.dont-reconnect", "true"),
        }
    } else {
        Block::new()
            .text("node.name", &n.meter_point)
            .text("node.description", &format!("{DEVICE_PREFIX}{label}"))
            .text("media.class", "Audio/Source")
            .raw("audio.position", STEREO)
    }
    .ours();
    module(label, bus_graph(), capture, playback)
}

fn copy_graph() -> String {
    "{\n    nodes = [\n      { type = builtin name = l label = copy }\n      { type = builtin name = r label = copy }\n    ]\n    \
     links = [ ]\n    inputs = [ \"l:In\" \"r:In\" ]\n    outputs = [ \"l:Out\" \"r:Out\" ]\n  }"
        .to_owned()
}

/// The filter-chain arguments for an A bus's capture sink (chapter 20 §2.4);
/// none for a B bus. A sink, so programs record its monitor as desktop audio
/// rather than list it as a microphone. Named by the bus id, never the label,
/// so the text depends on the id alone and a rename never reloads it.
pub fn bus_capture_args(id: BusId) -> Option<String> {
    let n = bus_capture_nodes(id)?;
    let shown = format!("{DEVICE_PREFIX}{id}");
    let capture = Block::new()
        .text("node.name", &n.sink)
        .text("node.description", &shown)
        .text("media.class", "Audio/Sink")
        .raw("audio.position", STEREO)
        // Never the session manager's choice of default output.
        .raw("priority.session", "0")
        .ours();
    let playback = Block::new()
        .text("node.name", &n.output)
        .text("node.description", &format!("{shown} (out)"))
        .text("media.class", "Stream/Output/Audio")
        .raw("node.autoconnect", "false")
        .raw("node.dont-reconnect", "true")
        .ours();
    Some(module(&shown, copy_graph(), capture, playback))
}

/// Properties of the placeholder sink, in the order they are given.
pub fn hold_sink_props() -> Vec<(String, String)> {
    [
        ("factory.name", "support.null-audio-sink".to_owned()),
        ("node.name", hold_sink()),
        ("node.description", format!("{APP_NAME} (switching profile)")),
        ("media.class", "Audio/Sink".to_owned()),
        ("audio.position", "FL,FR".to_owned()),
        ("node.virtual", "true".to_owned()),
        ("priority.session", "0".to_owned()),
        ("state.restore-props", "false".to_owned()),
        ("object.linger", "false".to_owned()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}
