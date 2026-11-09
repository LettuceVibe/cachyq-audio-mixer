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
pub fn match_ports(outputs: &[PortInfo], inputs: &[PortInfo]) -> Vec<(u32, u32)> {
    let mut outs: Vec<&PortInfo> = outputs.iter().collect();
    let mut ins: Vec<&PortInfo> = inputs.iter().collect();
    outs.sort_by_key(|p| p.id);
    ins.sort_by_key(|p| p.id);

    // 1. Same channel name (UNK counts as a name).
    let mut pairs: Vec<(u32, u32)> = Vec::new();
    for o in &outs {
        for i in ins.iter().filter(|i| i.channel == o.channel) {
            pairs.push((o.id, i.id));
        }
    }
    // 2. A node with a single output port whose channel no input has feeds
    //    every input (a mono microphone into a stereo strip). Only for exactly
    //    one port: a stereo node whose second port has not arrived yet must
    //    not be fanned out.
    if let [only] = outs.as_slice() {
        if !ins.iter().any(|i| i.channel == only.channel) {
            pairs.extend(ins.iter().map(|i| (only.id, i.id)));
        }
    }
    // 3. Nothing matched: pair by id order when the counts agree.
    if pairs.is_empty() && !outs.is_empty() && outs.len() == ins.len() {
        pairs.extend(outs.iter().zip(&ins).map(|(o, i)| (o.id, i.id)));
    }
    pairs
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
    pub fn add(&mut self, output: &str, input: &str) {
        self.routes.insert((output.to_owned(), input.to_owned()));
    }
    pub fn remove(&mut self, output: &str, input: &str) {
        self.routes.remove(&(output.to_owned(), input.to_owned()));
    }
    pub fn contains(&self, output: &str, input: &str) -> bool {
        self.routes.contains(&(output.to_owned(), input.to_owned()))
    }
    pub fn len(&self) -> usize {
        self.routes.len()
    }
    pub fn is_empty(&self) -> bool {
        self.routes.is_empty()
    }
    pub fn clear(&mut self) {
        self.routes.clear();
    }
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.routes.iter().map(|(o, i)| (o.as_str(), i.as_str()))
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
    /// The ids of every node with this name (briefly more than one while a
    /// device is being recreated).
    pub fn node_ids<'a>(&'a self, name: &'a str) -> impl Iterator<Item = u32> + 'a {
        self.nodes.iter().filter(move |(_, n)| n == name).map(|(id, _)| *id)
    }
    pub fn has_port(&self, id: u32) -> bool {
        self.ports.iter().any(|p| p.id == id)
    }
    /// The ports of one node in one direction.
    pub fn ports_of(&self, node: u32, direction: Direction) -> Vec<PortInfo> {
        self.ports.iter().filter(|p| p.node == node && p.direction == direction).cloned().collect()
    }
    /// Every port pairing the routes want between nodes that exist now.
    pub fn wanted(&self, routes: &RouteSet) -> BTreeSet<(u32, u32)> {
        let mut want = BTreeSet::new();
        for (out_name, in_name) in routes.iter() {
            for o in self.node_ids(out_name) {
                let outs = self.ports_of(o, Direction::Out);
                if outs.is_empty() {
                    continue;
                }
                for i in self.node_ids(in_name) {
                    want.extend(match_ports(&outs, &self.ports_of(i, Direction::In)));
                }
            }
        }
        want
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
    pub fn reconcile(&mut self, model: &GraphModel, routes: &RouteSet) -> LinkActions {
        let want = model.wanted(routes);
        self.reconcile_wanted(model, &want, |_| true)
    }

    /// The same diff for an explicit set of wanted pairs, applied only to the
    /// held links `scope` accepts (so a per-app tap's links can be reconciled
    /// on their own without touching the route links).
    pub fn reconcile_wanted(
        &mut self,
        model: &GraphModel,
        want: &BTreeSet<(u32, u32)>,
        scope: impl Fn(&(u32, u32)) -> bool,
    ) -> LinkActions {
        let mut actions = LinkActions::default();
        self.held.retain(|h| {
            let pair = (h.out_port, h.in_port);
            if scope(&pair) && !want.contains(&pair) {
                actions.release.push(pair);
                false
            } else {
                true
            }
        });
        for &pair in want {
            let held = self.held.iter().any(|h| (h.out_port, h.in_port) == pair);
            let present = model.links.iter().any(|l| (l.out_port, l.in_port) == pair);
            if !held && !present {
                actions.create.push(pair);
                self.held.push(HeldLink { out_port: pair.0, in_port: pair.1, global: None });
            }
        }
        actions
    }

    /// The (output port, input port) pairs held now.
    pub fn held(&self) -> Vec<(u32, u32)> {
        self.held.iter().map(|h| (h.out_port, h.in_port)).collect()
    }

    /// Stops holding a link without a destroy request (its creation failed).
    pub fn forget(&mut self, out_port: u32, in_port: u32) {
        self.held.retain(|h| (h.out_port, h.in_port) != (out_port, in_port));
    }

    /// Forgets every held link and returns them (shutdown).
    pub fn release_all(&mut self) -> Vec<(u32, u32)> {
        self.held.drain(..).map(|h| (h.out_port, h.in_port)).collect()
    }

    /// The registry announced the global of a link the engine created.
    pub fn link_announced(&mut self, out_port: u32, in_port: u32, global: u32) {
        if let Some(h) =
            self.held.iter_mut().find(|h| (h.out_port, h.in_port) == (out_port, in_port) && h.global.is_none())
        {
            h.global = Some(global);
        }
    }

    /// A global was removed; `model` no longer contains it.
    pub fn global_removed(&mut self, id: u32, model: &GraphModel) -> Removal {
        if let Some(pos) = self.held.iter().position(|h| h.global == Some(id)) {
            let h = self.held.remove(pos);
            return if model.has_port(h.out_port) && model.has_port(h.in_port) {
                Removal::RemovedByOther
            } else {
                Removal::Forgotten
            };
        }
        let before = self.held.len();
        // The server destroys a link together with its port: nothing to
        // release, and nothing to recreate until the port is back.
        self.held.retain(|h| model.has_port(h.out_port) && model.has_port(h.in_port));
        if self.held.len() < before {
            Removal::Forgotten
        } else {
            Removal::Unrelated
        }
    }
}
