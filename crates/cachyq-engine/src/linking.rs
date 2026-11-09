//! Desired routes, port matching and link reconciliation (chapter 20 §7).
//!
//! Everything here works on a plain model of the graph, so it can be tested
//! without a daemon; the engine feeds it from the registry and carries out the
//! actions it returns.

use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    In,
    Out,
}

/// A port as the registry describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortInfo {
    pub id: u32,
    pub node: u32,
    pub direction: Direction,
    /// `audio.channel`, `UNK` when absent.
    pub channel: String,
}

/// A link global.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkInfo {
    pub id: u32,
    pub out_node: u32,
    pub out_port: u32,
    pub in_node: u32,
    pub in_port: u32,
}

/// Which output ports feed which input ports, as (output port id, input port
/// id) pairs, following the rules of chapter 20 §7.3.
pub fn match_ports(_outputs: &[PortInfo], _inputs: &[PortInfo]) -> Vec<(u32, u32)> {
    todo!("B2: chapter 20 §7.3")
}

/// The desired routes, by node name: (output node, input node).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RouteSet {
    routes: BTreeSet<(String, String)>,
}

impl RouteSet {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn add(&mut self, _output: &str, _input: &str) {
        todo!("B2: chapter 20 §7.1")
    }
    pub fn remove(&mut self, _output: &str, _input: &str) {
        todo!("B2: chapter 20 §7.1")
    }
    pub fn contains(&self, _output: &str, _input: &str) -> bool {
        todo!("B2: chapter 20 §7.1")
    }
    pub fn len(&self) -> usize {
        self.routes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.routes.is_empty()
    }
}

/// The part of the live graph that linking needs.
#[derive(Debug, Clone, Default)]
pub struct GraphModel {
    pub nodes: Vec<(u32, String)>,
    pub ports: Vec<PortInfo>,
    pub links: Vec<LinkInfo>,
}

impl GraphModel {
    pub fn add_node(&mut self, id: u32, name: &str) {
        self.nodes.push((id, name.to_string()));
    }
    pub fn add_port(&mut self, id: u32, node: u32, direction: Direction, channel: &str) {
        self.ports.push(PortInfo { id, node, direction, channel: channel.to_string() });
    }
    pub fn add_link(&mut self, link: LinkInfo) {
        self.links.push(link);
    }
    /// Removes any global with this id (node, port or link).
    pub fn remove_global(&mut self, id: u32) {
        self.nodes.retain(|(n, _)| *n != id);
        self.ports.retain(|p| p.id != id);
        self.links.retain(|l| l.id != id);
    }
}

/// What a reconcile asks the engine to do, as (output port, input port) pairs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkActions {
    /// Links to create through the link factory.
    pub create: Vec<(u32, u32)>,
    /// Held links to release (dropping the proxy destroys the link).
    pub release: Vec<(u32, u32)>,
}

/// What removing a global meant for the links the engine holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// Nothing the engine holds was affected.
    Unrelated,
    /// A held link lost a port; it was forgotten (no destroy request).
    Forgotten,
    /// A held, announced link vanished while both ports exist: someone else
    /// removed it, and a reconcile is due at once.
    RemovedByOther,
}

/// The links the engine holds and their reconciliation.
#[derive(Debug, Clone, Default)]
pub struct Linker {
    held: Vec<HeldLink>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HeldLink {
    out_port: u32,
    in_port: u32,
    global: Option<u32>,
}

impl Linker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Recomputes every wanted link and diffs it against what is held. The
    /// returned creations are held from now on; the releases are forgotten.
    pub fn reconcile(&mut self, _model: &GraphModel, _routes: &RouteSet) -> LinkActions {
        todo!("B2: chapter 20 §7.2")
    }

    /// The (output port, input port) pairs held now.
    pub fn held(&self) -> Vec<(u32, u32)> {
        self.held.iter().map(|h| (h.out_port, h.in_port)).collect()
    }

    /// The registry announced the global of a link the engine created.
    pub fn link_announced(&mut self, _out_port: u32, _in_port: u32, _global: u32) {
        todo!("B2: chapter 20 §7.2")
    }

    /// A global was removed; `model` no longer contains it.
    pub fn global_removed(&mut self, _id: u32, _model: &GraphModel) -> Removal {
        todo!("B2: chapter 20 §7.2")
    }
}
