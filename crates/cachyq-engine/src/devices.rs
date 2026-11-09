//! Which nodes are hardware devices (chapter 20 §4).

use cachyq_protocol::Device;

/// What the engine keeps of a node global (chapter 20 §1.2), as far as the
/// device list needs it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NodeInfo {
    pub id: u32,
    pub serial: u64,
    pub name: String,
    pub description: Option<String>,
    pub media_class: String,
}

/// A node counts as hardware when ALSA or BlueZ made it and it is a sink or
/// a source.
pub fn is_hardware(name: &str, media_class: &str) -> bool {
    (name.starts_with("alsa_") || name.starts_with("bluez_")) && matches!(media_class, "Audio/Sink" | "Audio/Source")
}

/// The hardware sinks and sources among `nodes`, sorted by node name.
pub fn hardware_devices(nodes: &[NodeInfo]) -> Vec<Device> {
    let mut out: Vec<Device> = nodes
        .iter()
        .filter(|n| is_hardware(&n.name, &n.media_class))
        .map(|n| Device {
            node_name: n.name.clone(),
            description: n.description.clone().filter(|d| !d.is_empty()).unwrap_or_else(|| n.name.clone()),
            media_class: n.media_class.clone(),
            serial: n.serial,
            channels: 2,
        })
        .collect();
    out.sort_by(|a, b| a.node_name.cmp(&b.node_name));
    out
}
