//! The mixer's state logic without PipeWire: starter layouts, adding and
//! removing strips and buses, device choices, effective mutes and reset
//! (chapter 20 §4, §8, §10; chapter 30 §3.2). The engine applies each
//! returned `Outcome` to the graph.

use std::collections::BTreeMap;

use cachyq_protocol::{
    BusId, BusState, CompParams, EqParams, GateParams, LimiterParams, RackOrder, StripKind, StripState, Target,
    MAX_BUS_PAIRS,
};

use crate::rack::{forget_bus, forget_strip};

/// The devices the logic may choose from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Devices {
    /// Node names of the hardware sinks present.
    pub sinks: Vec<String>,
    /// Node names of the hardware sources present.
    pub sources: Vec<String>,
    /// The system default sink, when known and present.
    pub default_sink: Option<String>,
    /// The system default source, when known and present.
    pub default_source: Option<String>,
}

impl Devices {
    fn has_source(&self, name: &str) -> bool {
        self.sources.iter().any(|s| s == name)
    }
    fn has_sink(&self, name: &str) -> bool {
        self.sinks.iter().any(|s| s == name)
    }
}

/// The two starter-layout shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Full,
    Mini,
}

/// When the profile must be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Save {
    No,
    Debounce,
    Now,
}

/// A value to send to a control node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Write {
    Volume(Target),
    Mute(Target),
    Gate(u32),
    Comp(u32),
    Eq(u32),
    Limiter(BusId),
}

/// What a change asks of the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// A state snapshot is sent.
    pub snapshot: bool,
    pub save: Save,
    /// Modules to unload and load again.
    pub reload: Vec<Target>,
    /// Values written to control nodes.
    pub writes: Vec<Write>,
}

impl Outcome {
    /// Nothing changed and nothing is sent.
    pub fn nothing() -> Self {
        Outcome { snapshot: false, save: Save::No, reload: Vec::new(), writes: Vec::new() }
    }
    /// A change that is echoed and saved on the debounce.
    fn echoed() -> Self {
        Outcome { snapshot: true, save: Save::Debounce, ..Self::nothing() }
    }
    /// A parameter change: written and saved on the debounce, never echoed.
    fn quiet(writes: Vec<Write>) -> Self {
        Outcome { save: Save::Debounce, writes, ..Self::nothing() }
    }
}

fn new_strip(id: u32, kind: StripKind, label: &str) -> StripState {
    StripState {
        id,
        kind,
        label: label.to_owned(),
        hw_key: None,
        online: true,
        gain_db: 0.0,
        mute: false,
        solo: false,
        routes: BTreeMap::new(),
        gate: GateParams::default(),
        comp: CompParams::default(),
        eq: EqParams::default(),
        mini: false,
        app_gains: BTreeMap::new(),
    }
}

fn hardware(id: u32, label: &str, device: Option<String>, devices: &Devices) -> StripState {
    let online = device.as_deref().is_some_and(|d| devices.has_source(d));
    StripState { hw_key: device, online, ..new_strip(id, StripKind::Hardware, label) }
}

fn routed(mut s: StripState, buses: &[BusId]) -> StripState {
    s.routes = buses.iter().map(|&b| (b, true)).collect();
    s
}

/// A new A bus on the default sink, or waiting for one when none is known.
fn a_bus(n: u8, label: &str, devices: &Devices) -> BusState {
    let target = devices.default_sink.clone();
    BusState {
        id: BusId::a(n),
        label: label.to_owned(),
        online: target.is_some(),
        waits_for_default: target.is_none(),
        target_hw_key: target,
        gain_db: 0.0,
        mute: false,
        limiter: LimiterParams::default(),
    }
}

fn b_bus(n: u8, label: &str) -> BusState {
    BusState {
        id: BusId::b(n),
        label: label.to_owned(),
        target_hw_key: None,
        waits_for_default: false,
        online: true,
        gain_db: 0.0,
        mute: false,
        limiter: LimiterParams::default(),
    }
}

/// The full or Mini starter layout for the devices present (chapter 20 §4).
/// The microphone strip is left out when there is no source at all, and is
/// never routed to an A bus.
pub fn starter_layout(shape: Shape, devices: &Devices) -> (Vec<StripState>, Vec<BusState>) {
    let (a1, b1) = (BusId::a(1), BusId::b(1));
    let mut strips: Vec<StripState> = Vec::new();
    let next = |strips: &Vec<StripState>| strips.len() as u32 + 1;
    if !devices.sources.is_empty() {
        strips.push(routed(hardware(1, "Mic", devices.default_source.clone(), devices), &[b1]));
    }
    let buses = match shape {
        Shape::Full => {
            for (label, to) in [("System", &[a1][..]), ("Music", &[a1][..]), ("Chat", &[a1, b1][..])] {
                let s = routed(new_strip(next(&strips), StripKind::Virtual, label), to);
                strips.push(s);
            }
            vec![a_bus(1, "Speakers", devices), a_bus(2, "Headphones", devices), b_bus(1, "Stream Mic"), b_bus(2, "Aux")]
        }
        Shape::Mini => {
            let s = routed(new_strip(next(&strips), StripKind::Virtual, "Mini"), &[a1]);
            strips.push(StripState { mini: true, ..s });
            vec![a_bus(1, "Speakers", devices), b_bus(1, "Stream Mic")]
        }
    };
    (strips, buses)
}

/// The lowest pair number no bus uses, if any.
pub fn next_pair(buses: &[BusId]) -> Option<u8> {
    (1..=MAX_BUS_PAIRS).find(|n| buses.iter().all(|b| b.n != *n))
}

/// Strips, buses and the rack order, as the engine holds them.
#[derive(Debug, Clone, PartialEq)]
pub struct Mixer {
    pub strips: Vec<StripState>,
    pub buses: Vec<BusState>,
    pub order: RackOrder,
}

impl Mixer {
    pub fn new(strips: Vec<StripState>, buses: Vec<BusState>) -> Self {
        Mixer { strips, buses, order: RackOrder::default() }
    }

    pub fn strip(&self, id: u32) -> Option<&StripState> {
        self.strips.iter().find(|s| s.id == id)
    }

    pub fn bus(&self, id: BusId) -> Option<&BusState> {
        self.buses.iter().find(|b| b.id == id)
    }

    fn strip_mut(&mut self, id: u32) -> Option<&mut StripState> {
        self.strips.iter_mut().find(|s| s.id == id)
    }

    fn bus_mut(&mut self, id: BusId) -> Option<&mut BusState> {
        self.buses.iter_mut().find(|b| b.id == id)
    }

    /// Whether a strip or bus exists.
    pub fn has(&self, target: Target) -> bool {
        match target {
            Target::Strip(id) => self.strip(id).is_some(),
            Target::Bus(id) => self.bus(id).is_some(),
        }
    }

    /// A mute write for every strip (the effective mutes all depend on solo).
    fn all_strip_mutes(&self) -> Vec<Write> {
        self.strips.iter().map(|s| Write::Mute(Target::Strip(s.id))).collect()
    }

    pub fn add_strip(&mut self, kind: StripKind, mini: bool, devices: &Devices) -> Outcome {
        let id = self.strips.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        let strip = match kind {
            StripKind::Hardware => {
                if devices.sources.is_empty() {
                    return Outcome::nothing();
                }
                let count = self.strips.iter().filter(|s| s.kind == StripKind::Hardware).count();
                // Only the first hardware strip is given the default source.
                let device = if count == 0 { devices.default_source.clone() } else { None };
                hardware(id, &format!("Input {}", count + 1), device, devices)
            }
            StripKind::Virtual if mini => {
                let count = self.strips.iter().filter(|s| s.kind == StripKind::Virtual && s.mini).count();
                let label = if count == 0 { "Mini".to_owned() } else { format!("Mini {}", count + 1) };
                StripState { mini: true, ..self.route_to_first_a(new_strip(id, kind, &label)) }
            }
            StripKind::Virtual => {
                let count = self.strips.iter().filter(|s| s.kind == StripKind::Virtual && !s.mini).count();
                self.route_to_first_a(new_strip(id, kind, &format!("Virtual {}", count + 1)))
            }
        };
        self.strips.push(strip);
        Outcome { writes: self.all_strip_mutes(), ..Outcome::echoed() }
    }

    /// Routes a new virtual strip to the lowest-numbered A bus, if any.
    fn route_to_first_a(&self, s: StripState) -> StripState {
        match self.buses.iter().filter(|b| b.id.is_a()).map(|b| b.id).min() {
            Some(a) => routed(s, &[a]),
            None => s,
        }
    }

    pub fn remove_strip(&mut self, id: u32) -> Outcome {
        let Some(pos) = self.strips.iter().position(|s| s.id == id) else { return Outcome::nothing() };
        self.strips.remove(pos);
        forget_strip(&mut self.order, id);
        // A removed soloed strip un-silences the others.
        Outcome { writes: self.all_strip_mutes(), ..Outcome::echoed() }
    }

    fn append_bus(&mut self, bus: BusState) {
        self.buses.push(bus);
    }

    pub fn add_bus_pair(&mut self, devices: &Devices) -> Outcome {
        let ids: Vec<BusId> = self.buses.iter().map(|b| b.id).collect();
        let Some(n) = next_pair(&ids) else { return Outcome::nothing() };
        // Pairs stay complete: no A bus without a sink, so no pair either.
        if devices.sinks.is_empty() {
            return Outcome::nothing();
        }
        self.append_bus(a_bus(n, &format!("Output {n}"), devices));
        self.append_bus(b_bus(n, &format!("Mic {n}")));
        Outcome::echoed()
    }

    pub fn add_bus(&mut self, id: BusId, devices: &Devices) -> Outcome {
        if id.n == 0 || id.n > MAX_BUS_PAIRS || self.bus(id).is_some() {
            return Outcome::nothing();
        }
        if id.is_a() {
            if devices.sinks.is_empty() {
                return Outcome::nothing();
            }
            self.append_bus(a_bus(id.n, &format!("Output {}", id.n), devices));
        } else {
            self.append_bus(b_bus(id.n, &format!("Mic {}", id.n)));
        }
        Outcome::echoed()
    }

    fn drop_bus(&mut self, id: BusId) {
        self.buses.retain(|b| b.id != id);
        for s in &mut self.strips {
            s.routes.remove(&id);
        }
        forget_bus(&mut self.order, id);
    }

    pub fn remove_bus_pair(&mut self, n: u8) -> Outcome {
        if !self.buses.iter().any(|b| b.n_is(n)) || self.buses.iter().all(|b| b.n_is(n)) {
            return Outcome::nothing();
        }
        self.drop_bus(BusId::a(n));
        self.drop_bus(BusId::b(n));
        Outcome::echoed()
    }

    pub fn remove_bus(&mut self, id: BusId) -> Outcome {
        if self.bus(id).is_none() || self.buses.len() <= 1 {
            return Outcome::nothing();
        }
        self.drop_bus(id);
        Outcome::echoed()
    }

    pub fn set_strip_device(&mut self, id: u32, device: Option<String>, devices: &Devices) -> Outcome {
        let Some(s) = self.strip_mut(id) else { return Outcome::nothing() };
        if s.kind != StripKind::Hardware {
            // Ignored, but still answered: the echo table lists this command
            // as always echoing (chapter 90 E-21).
            return Outcome::echoed();
        }
        s.online = device.as_deref().is_some_and(|d| devices.has_source(d));
        s.hw_key = device;
        // A route change: no module reload.
        Outcome { save: Save::Now, ..Outcome::echoed() }
    }

    pub fn set_bus_target(&mut self, id: BusId, device: Option<String>, devices: &Devices) -> Outcome {
        let Some(b) = self.bus_mut(id) else {
            // An unknown bus still answers with a snapshot and a save.
            return Outcome { save: Save::Now, ..Outcome::echoed() };
        };
        if !id.is_a() {
            return Outcome::nothing();
        }
        b.online = device.as_deref().is_some_and(|d| devices.has_sink(d));
        b.target_hw_key = device;
        b.waits_for_default = false;
        Outcome { save: Save::Now, reload: vec![Target::Bus(id)], ..Outcome::echoed() }
    }

    pub fn set_mute(&mut self, target: Target, on: bool) -> Outcome {
        let writes = match target {
            Target::Strip(id) => match self.strip_mut(id) {
                Some(s) => {
                    s.mute = on;
                    self.all_strip_mutes()
                }
                None => Vec::new(),
            },
            Target::Bus(id) => match self.bus_mut(id) {
                Some(b) => {
                    b.mute = on;
                    vec![Write::Mute(target)]
                }
                None => Vec::new(),
            },
        };
        // Echoed even when the target is unknown.
        Outcome { writes, ..Outcome::echoed() }
    }

    pub fn set_solo(&mut self, strip: u32, on: bool) -> Outcome {
        let writes = match self.strip_mut(strip) {
            Some(s) => {
                s.solo = on;
                self.all_strip_mutes()
            }
            None => Vec::new(),
        };
        Outcome { writes, ..Outcome::echoed() }
    }

    /// Every strip's effective mute, in strip order.
    pub fn effective_strip_mutes(&self) -> Vec<(u32, bool)> {
        let any_solo = self.strips.iter().any(|s| s.solo);
        self.strips.iter().map(|s| (s.id, s.mute || (any_solo && !s.solo))).collect()
    }

    /// The effective mute of one strip.
    pub fn effective_mute(&self, id: u32) -> Option<bool> {
        self.effective_strip_mutes().into_iter().find(|(s, _)| *s == id).map(|(_, m)| m)
    }

    /// Every bus's mute as written (solo never affects buses).
    pub fn bus_mutes(&self) -> Vec<(BusId, bool)> {
        self.buses.iter().map(|b| (b.id, b.mute)).collect()
    }

    pub fn reset_strip(&mut self, id: u32) -> Outcome {
        let Some(s) = self.strip_mut(id) else { return Outcome::nothing() };
        s.gain_db = 0.0;
        s.mute = false;
        s.solo = false;
        s.gate = GateParams::default();
        s.comp = CompParams::default();
        s.eq = EqParams::default();
        let mut writes = vec![Write::Volume(Target::Strip(id)), Write::Gate(id), Write::Comp(id), Write::Eq(id)];
        writes.extend(self.all_strip_mutes());
        Outcome { writes, ..Outcome::echoed() }
    }

    // ---- the parameter commands (no echo) -----------------------------------

    pub fn set_gain(&mut self, target: Target, db: f64) -> Outcome {
        let found = match target {
            Target::Strip(id) => self.strip_mut(id).map(|s| s.gain_db = db).is_some(),
            Target::Bus(id) => self.bus_mut(id).map(|b| b.gain_db = db).is_some(),
        };
        if found { Outcome::quiet(vec![Write::Volume(target)]) } else { Outcome::nothing() }
    }

    pub fn set_gate(&mut self, strip: u32, gate: GateParams) -> Outcome {
        match self.strip_mut(strip) {
            Some(s) => {
                s.gate = gate;
                Outcome::quiet(vec![Write::Gate(strip)])
            }
            None => Outcome::nothing(),
        }
    }

    pub fn set_comp(&mut self, strip: u32, comp: CompParams) -> Outcome {
        match self.strip_mut(strip) {
            Some(s) => {
                s.comp = comp;
                Outcome::quiet(vec![Write::Comp(strip)])
            }
            None => Outcome::nothing(),
        }
    }

    pub fn set_eq(&mut self, strip: u32, eq: EqParams) -> Outcome {
        match self.strip_mut(strip) {
            Some(s) => {
                s.eq = eq;
                Outcome::quiet(vec![Write::Eq(strip)])
            }
            None => Outcome::nothing(),
        }
    }

    pub fn set_limiter(&mut self, bus: BusId, limiter: LimiterParams) -> Outcome {
        match self.bus_mut(bus) {
            Some(b) => {
                b.limiter = limiter;
                Outcome::quiet(vec![Write::Limiter(bus)])
            }
            None => Outcome::nothing(),
        }
    }

    /// Stores a per-program gain on any strip that exists.
    pub fn set_app_gain(&mut self, strip: u32, app: &str, db: f64) -> Outcome {
        match self.strip_mut(strip) {
            Some(s) => {
                s.app_gains.insert(app.to_owned(), db);
                Outcome::quiet(Vec::new())
            }
            None => Outcome::nothing(),
        }
    }

    /// Stores the route entry whenever the strip exists, even for a bus that
    /// does not; the graph changes only when both exist. Echoed always.
    pub fn set_route(&mut self, strip: u32, bus: BusId, on: bool) -> Outcome {
        if let Some(s) = self.strip_mut(strip) {
            s.routes.insert(bus, on);
        }
        Outcome::echoed()
    }

    /// Trims and stores a label. Returns the outcome and whether the module
    /// must be recreated (a virtual strip or B bus, whose description other
    /// programs show).
    pub fn set_label(&mut self, target: Target, label: &str) -> (Outcome, bool) {
        let label = label.trim();
        if label.is_empty() {
            return (Outcome::nothing(), false);
        }
        let recreate = match target {
            Target::Strip(id) => match self.strip_mut(id) {
                Some(s) if s.label != label => {
                    s.label = label.to_owned();
                    s.kind == StripKind::Virtual
                }
                _ => return (Outcome::nothing(), false),
            },
            Target::Bus(id) => match self.bus_mut(id) {
                Some(b) if b.label != label => {
                    b.label = label.to_owned();
                    !id.is_a()
                }
                _ => return (Outcome::nothing(), false),
            },
        };
        let reload = if recreate { vec![target] } else { Vec::new() };
        (Outcome { reload, ..Outcome::echoed() }, recreate)
    }

    /// Whether a route is on and both ends exist.
    pub fn routed(&self, strip: &StripState, bus: BusId) -> bool {
        strip.routes.get(&bus).copied().unwrap_or(false) && self.bus(bus).is_some()
    }
}

trait PairNumber {
    fn n_is(&self, n: u8) -> bool;
}

impl PairNumber for BusState {
    fn n_is(&self, n: u8) -> bool {
        self.id.n == n
    }
}
