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

/// The hardware sinks and sources among `nodes`, sorted by node name.
pub fn hardware_devices(_nodes: &[NodeInfo]) -> Vec<Device> {
    todo!("B2: chapter 20 §4")
}
