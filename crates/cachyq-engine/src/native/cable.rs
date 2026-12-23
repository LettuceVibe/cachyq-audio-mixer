//! Cable mode (chapter 70, owner decision of 2026-12-23): the mixer's
//! virtual strips and B buses on virtual cables that are already installed,
//! where the mixer's own driver is not.
//!
//! A cable is one device with a playback endpoint and a recording endpoint:
//! what is played into the first comes out of the second. A virtual strip
//! takes one cable (programs play into it, the engine records from it), and
//! so does a B bus (the engine plays into it, programs record from it).
//!
//! Nothing here moves audio. [`CableDriver`] answers the driver seam's
//! requests by handing out cables, [`CableListing`] marks the handed-out
//! cable's program side as the mixer's own endpoint and hides its engine
//! side, and the audio side opens that engine side as it opens any hardware
//! stream.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use cachyq_vad_contract::{
    CreateIn, CreateOut, EndpointKind, HelloIn, HelloOut, Name, SampleFormat, StatusOut, CONTRACT_VERSION, PERIOD_FRAMES,
};

use super::seams::{DriverError, DriverPort, Endpoint, Flow, HardwareAudio, Mapping, Notify, OpenError, Role};

/// Set to 1, the engine uses cables even where the mixer's driver is
/// installed.
pub const CABLES_VAR: &str = "CACHYQ_CABLES";

/// The file in the configuration directory that remembers which cable each
/// strip and bus had, so that programs find theirs again at the next start.
const REMEMBERED_FILE: &str = "cables.txt";

/// One audio endpoint with the device node behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeEndpoint {
    pub id: String,
    pub name: String,
    pub flow: Flow,
    /// The instance id of the device node behind the endpoint.
    pub node: String,
    pub hardware_ids: Vec<String>,
}

/// One virtual cable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cable {
    /// The device node's instance id: what a cable is remembered by.
    pub node: String,
    /// The playback endpoint's id and name.
    pub render: (String, String),
    /// The recording endpoint's id and name.
    pub capture: (String, String),
    /// The node's other endpoints (a many-channel twin of the playback
    /// endpoint, for one), hidden while the cable is in use.
    pub extra: Vec<String>,
}

/// Where the installed cables are read from.
pub trait CableFinder: Send {
    /// Every active endpoint that has a device node, with that node.
    fn endpoints(&mut self) -> Vec<NodeEndpoint>;
}

/// Whether a device node is a virtual cable: by its hardware id, or, for
/// cable packs whose ids this engine has not seen, by its endpoints' names.
fn is_cable(endpoints: &[&NodeEndpoint]) -> bool {
    endpoints.iter().any(|e| {
        e.hardware_ids.iter().any(|h| h.to_ascii_lowercase().starts_with("vbaudiovac")) || {
            let name = e.name.to_ascii_lowercase();
            name.contains("vb-audio") && name.contains("cable")
        }
    })
}

/// The cables among `endpoints`, in the order of their playback names.
pub fn cables_among(endpoints: &[NodeEndpoint]) -> Vec<Cable> {
    let mut nodes: BTreeMap<&str, Vec<&NodeEndpoint>> = BTreeMap::new();
    for e in endpoints {
        nodes.entry(e.node.as_str()).or_default().push(e);
    }
    let mut out = Vec::new();
    for (node, mut of_node) in nodes {
        if !is_cable(&of_node) {
            continue;
        }
        // The plain stereo playback endpoint before a many-channel twin.
        of_node.sort_by_key(|e| (e.name.to_ascii_lowercase().contains("16ch"), e.id.clone()));
        let render = of_node.iter().find(|e| e.flow == Flow::Render);
        let capture = of_node.iter().find(|e| e.flow == Flow::Capture);
        let (Some(render), Some(capture)) = (render, capture) else { continue };
        let extra = of_node.iter().filter(|e| e.id != render.id && e.id != capture.id).map(|e| e.id.clone()).collect();
        out.push(Cable {
            node: node.to_owned(),
            render: (render.id.clone(), render.name.clone()),
            capture: (capture.id.clone(), capture.name.clone()),
            extra,
        });
    }
    out.sort_by(|a, b| a.render.1.cmp(&b.render.1).then_with(|| a.node.cmp(&b.node)));
    out
}

#[derive(Debug, Clone)]
struct Assigned {
    key: String,
    kind: EndpointKind,
    cable: Cable,
}

impl Assigned {
    /// The endpoint programs use: they play into a strip's cable and record
    /// from a bus's.
    fn program_side(&self) -> &str {
        match self.kind {
            EndpointKind::Render => &self.cable.render.0,
            EndpointKind::Capture => &self.cable.capture.0,
        }
    }

    /// The cable's other end, which the engine opens.
    fn engine_side(&self) -> &str {
        match self.kind {
            EndpointKind::Render => &self.cable.capture.0,
            EndpointKind::Capture => &self.cable.render.0,
        }
    }
}

/// What the driver half and the listing half share.
#[derive(Default)]
struct Table {
    /// Cables handed out, by endpoint number.
    live: BTreeMap<u32, Assigned>,
    /// Numbers whose endpoint was removed and not given again.
    removed: Vec<u32>,
    next: u32,
}

#[derive(Clone, Default)]
pub struct Shared(Arc<Mutex<Table>>);

impl Shared {
    fn table(&self) -> MutexGuard<'_, Table> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The driver seam answered with cables.
pub struct CableDriver {
    finder: Box<dyn CableFinder>,
    shared: Shared,
    config_dir: PathBuf,
    cables: Vec<Cable>,
    /// Key to cable node, from earlier runs and this one.
    remembered: BTreeMap<String, String>,
    open: bool,
}

impl CableDriver {
    pub fn new(finder: Box<dyn CableFinder>, config_dir: impl Into<PathBuf>) -> (CableDriver, Shared) {
        let shared = Shared::default();
        let driver = CableDriver {
            finder,
            shared: shared.clone(),
            config_dir: config_dir.into(),
            cables: Vec::new(),
            remembered: BTreeMap::new(),
            open: false,
        };
        (driver, shared)
    }

    fn load_remembered(&mut self) {
        let Ok(text) = std::fs::read_to_string(self.config_dir.join(REMEMBERED_FILE)) else { return };
        self.remembered =
            text.lines().filter_map(|l| l.split_once('\t')).map(|(k, n)| (k.to_owned(), n.to_owned())).collect();
    }

    fn save_remembered(&self) {
        let text: String = self.remembered.iter().map(|(k, n)| format!("{k}\t{n}\n")).collect();
        // The first start writes this before any profile made the directory.
        let written = std::fs::create_dir_all(&self.config_dir).and_then(|()| std::fs::write(self.config_dir.join(REMEMBERED_FILE), text));
        if let Err(e) = written {
            log::warn!("cables: the cable choices could not be saved: {e}");
        }
    }

    /// The cable for `key`: the one it had before when that is free, or the
    /// first free one that no other key remembers, or any free one.
    fn choose(&self, key: &str, table: &Table) -> Option<Cable> {
        let free = |c: &&Cable| !table.live.values().any(|a| a.cable.node == c.node);
        if let Some(node) = self.remembered.get(key) {
            if let Some(c) = self.cables.iter().filter(free).find(|c| &c.node == node) {
                return Some(c.clone());
            }
        }
        let unclaimed = |c: &&Cable| !self.remembered.iter().any(|(k, n)| k != key && n == &c.node);
        self.cables.iter().filter(free).find(unclaimed).or_else(|| self.cables.iter().find(free)).cloned()
    }
}

fn text_of(name: &Name) -> String {
    String::from_utf16_lossy(&name.units[..(name.len as usize).min(name.units.len())])
}

impl DriverPort for CableDriver {
    fn open(&mut self) -> Result<(), OpenError> {
        self.cables = cables_among(&self.finder.endpoints());
        if self.cables.is_empty() {
            return Err(OpenError::Missing);
        }
        self.load_remembered();
        for c in &self.cables {
            log::info!("cables: {} and {} ({})", c.render.1, c.capture.1, c.node);
        }
        self.open = true;
        Ok(())
    }

    fn hello(&mut self, _req: &HelloIn) -> Result<HelloOut, DriverError> {
        if !self.open {
            return Err(DriverError::Failed("no cables are open".into()));
        }
        Ok(HelloOut {
            contract_version: CONTRACT_VERSION,
            max_endpoints: self.cables.len() as u32,
            format: SampleFormat::Float32 as u32,
            packet_frames: PERIOD_FRAMES,
            copying: 0,
            reserved: 0,
        })
    }

    fn create(&mut self, req: &CreateIn) -> Result<CreateOut, DriverError> {
        let kind = match req.kind {
            k if k == EndpointKind::Render as u32 => EndpointKind::Render,
            k if k == EndpointKind::Capture as u32 => EndpointKind::Capture,
            other => return Err(DriverError::Refused(format!("unknown endpoint kind {other}"))),
        };
        let key = text_of(&req.key);
        // Cables installed since the start are found here.
        self.cables = cables_among(&self.finder.endpoints());
        let shared = self.shared.clone();
        let mut table = shared.table();
        if table.live.values().any(|a| a.key == key) {
            return Err(DriverError::Refused(format!("the key {key} is live")));
        }
        let Some(cable) = self.choose(&key, &table) else {
            return Err(DriverError::Refused(format!(
                "every one of the {} installed virtual cable(s) is in use",
                self.cables.len()
            )));
        };
        table.next += 1;
        let number = table.next;
        log::info!(
            "cables: {key} ({}) is on {}",
            text_of(&req.name),
            if kind == EndpointKind::Render { &cable.render.1 } else { &cable.capture.1 }
        );
        if self.remembered.get(&key) != Some(&cable.node) {
            self.remembered.insert(key.clone(), cable.node.clone());
            self.save_remembered();
        }
        table.live.insert(number, Assigned { key, kind, cable });
        Ok(CreateOut { endpoint: number })
    }

    fn map(&mut self, _endpoint: u32) -> Result<Mapping, DriverError> {
        Err(DriverError::Refused("a cable has no memory to map".into()))
    }

    fn remove(&mut self, endpoint: u32) -> Result<(), DriverError> {
        let mut table = self.shared.table();
        match table.live.remove(&endpoint) {
            Some(_) => {
                table.removed.push(endpoint);
                Ok(())
            }
            None => Err(DriverError::Refused(format!("no endpoint {endpoint}"))),
        }
    }

    fn remove_all(&mut self) -> Result<u32, DriverError> {
        let mut table = self.shared.table();
        let numbers: Vec<u32> = table.live.keys().copied().collect();
        table.live.clear();
        table.removed.extend(&numbers);
        Ok(numbers.len() as u32)
    }

    fn status(&mut self, endpoint: u32) -> Result<StatusOut, DriverError> {
        let table = self.shared.table();
        // SAFETY: StatusOut is plain numbers, for which all zeros is valid.
        let mut out: StatusOut = unsafe { std::mem::zeroed() };
        if table.live.contains_key(&endpoint) {
            Ok(out)
        } else if table.removed.contains(&endpoint) {
            out.removed = 1;
            Ok(out)
        } else {
            Err(DriverError::Refused(format!("no endpoint {endpoint}")))
        }
    }

    fn close(&mut self) {
        let mut table = self.shared.table();
        table.live.clear();
        table.removed.clear();
        self.open = false;
    }

    fn cable(&mut self, endpoint: u32) -> Option<String> {
        self.shared.table().live.get(&endpoint).map(|a| a.engine_side().to_owned())
    }
}

/// The mixer's own driver where it is installed, cables where it is not.
pub struct EitherDriver {
    own: Box<dyn DriverPort>,
    cables: CableDriver,
    /// Use cables without asking for the driver.
    cables_only: bool,
    on_cables: bool,
}

impl EitherDriver {
    pub fn new(own: Box<dyn DriverPort>, cables: CableDriver, cables_only: bool) -> EitherDriver {
        EitherDriver { own, cables, cables_only, on_cables: false }
    }

    fn port(&mut self) -> &mut dyn DriverPort {
        if self.on_cables {
            &mut self.cables
        } else {
            &mut *self.own
        }
    }
}

impl DriverPort for EitherDriver {
    fn open(&mut self) -> Result<(), OpenError> {
        if !self.cables_only && !self.on_cables {
            match self.own.open() {
                Err(OpenError::Missing) => {}
                other => return other,
            }
        }
        match self.cables.open() {
            Ok(()) => {
                if !self.on_cables {
                    log::info!("the mixer's own audio driver is not used: its virtual strips and B buses are on virtual cables");
                }
                self.on_cables = true;
                Ok(())
            }
            Err(e) => {
                if self.cables_only {
                    log::error!("{CABLES_VAR}=1, and no virtual cable is installed");
                }
                Err(e)
            }
        }
    }

    fn hello(&mut self, req: &HelloIn) -> Result<HelloOut, DriverError> {
        self.port().hello(req)
    }

    fn create(&mut self, req: &CreateIn) -> Result<CreateOut, DriverError> {
        self.port().create(req)
    }

    fn map(&mut self, endpoint: u32) -> Result<Mapping, DriverError> {
        self.port().map(endpoint)
    }

    fn remove(&mut self, endpoint: u32) -> Result<(), DriverError> {
        self.port().remove(endpoint)
    }

    fn remove_all(&mut self) -> Result<u32, DriverError> {
        self.port().remove_all()
    }

    fn status(&mut self, endpoint: u32) -> Result<StatusOut, DriverError> {
        self.port().status(endpoint)
    }

    fn close(&mut self) {
        self.port().close()
    }

    fn cable(&mut self, endpoint: u32) -> Option<String> {
        self.port().cable(endpoint)
    }
}

/// The endpoint list with the cables in use shown as the mixer's own: the
/// program side carries the strip's or bus's key, the engine side and the
/// cable's other endpoints are left out.
pub struct CableListing {
    inner: Box<dyn HardwareAudio>,
    shared: Shared,
}

impl CableListing {
    pub fn new(inner: Box<dyn HardwareAudio>, shared: Shared) -> CableListing {
        CableListing { inner, shared }
    }
}

impl HardwareAudio for CableListing {
    fn endpoints(&mut self) -> Vec<Endpoint> {
        let mut list = self.inner.endpoints();
        let table = self.shared.table();
        for a in table.live.values() {
            list.retain(|e| e.id != a.engine_side() && !a.cable.extra.contains(&e.id));
            if let Some(e) = list.iter_mut().find(|e| e.id == a.program_side()) {
                e.driver_key = Some(a.key.clone());
            }
        }
        list
    }

    fn default_endpoint(&mut self, flow: Flow, role: Role) -> Option<String> {
        self.inner.default_endpoint(flow, role)
    }

    fn subscribe(&mut self, notify: Notify) {
        self.inner.subscribe(notify)
    }

    fn is_driver_root(&mut self, instance_id: &str) -> bool {
        self.inner.is_driver_root(instance_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(id: &str, name: &str, flow: Flow, node: &str, hw: &str) -> NodeEndpoint {
        NodeEndpoint { id: id.into(), name: name.into(), flow, node: node.into(), hardware_ids: vec![hw.into()] }
    }

    /// The plain cable as Windows lists it, a second cable known only by
    /// its names, and a sound card.
    fn installed() -> Vec<NodeEndpoint> {
        vec![
            end("r16", "CABLE In 16ch (VB-Audio Virtual Cable)", Flow::Render, r"ROOT\MEDIA\0001", "VBAudioVACWDM"),
            end("r1", "CABLE Input (VB-Audio Virtual Cable)", Flow::Render, r"ROOT\MEDIA\0001", "VBAudioVACWDM"),
            end("c1", "CABLE Output (VB-Audio Virtual Cable)", Flow::Capture, r"ROOT\MEDIA\0001", "VBAudioVACWDM"),
            end("ra", "CABLE-A Input (VB-Audio Cable A)", Flow::Render, r"ROOT\MEDIA\0002", "SomethingElse"),
            end("ca", "CABLE-A Output (VB-Audio Cable A)", Flow::Capture, r"ROOT\MEDIA\0002", "SomethingElse"),
            end("spk", "Speakers (High Definition Audio Device)", Flow::Render, r"HDAUDIO\1", "HDAUDIO\\FUNC_01"),
            end("mic", "Line In (High Definition Audio Device)", Flow::Capture, r"HDAUDIO\1", "HDAUDIO\\FUNC_01"),
        ]
    }

    struct Fixed(Vec<NodeEndpoint>);

    impl CableFinder for Fixed {
        fn endpoints(&mut self) -> Vec<NodeEndpoint> {
            self.0.clone()
        }
    }

    struct Plain(Vec<NodeEndpoint>);

    impl HardwareAudio for Plain {
        fn endpoints(&mut self) -> Vec<Endpoint> {
            self.0
                .iter()
                .map(|e| Endpoint { id: e.id.clone(), name: e.name.clone(), flow: e.flow, active: true, driver_key: None })
                .collect()
        }
        fn default_endpoint(&mut self, _flow: Flow, _role: Role) -> Option<String> {
            None
        }
        fn subscribe(&mut self, _notify: Notify) {}
        fn is_driver_root(&mut self, _instance_id: &str) -> bool {
            false
        }
    }

    fn create(d: &mut dyn DriverPort, kind: EndpointKind, key: &str) -> Result<u32, DriverError> {
        let req = CreateIn { kind: kind as u32, key: Name::encode(key).unwrap(), name: Name::encode("Label").unwrap() };
        d.create(&req).map(|o| o.endpoint)
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cachyq-cable-test-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn cables_are_found_by_hardware_id_or_by_name_and_a_sound_card_is_not_one() {
        let cables = cables_among(&installed());
        assert_eq!(cables.len(), 2);
        assert_eq!(cables[0].render.0, "r1", "the stereo playback endpoint, not the 16-channel twin");
        assert_eq!(cables[0].capture.0, "c1");
        assert_eq!(cables[0].extra, vec!["r16".to_owned()]);
        assert_eq!((cables[1].render.0.as_str(), cables[1].capture.0.as_str()), ("ra", "ca"));
    }

    #[test]
    fn a_strip_records_from_its_cable_and_a_bus_plays_into_its_own() {
        let dir = temp_dir("sides");
        let (mut d, _shared) = CableDriver::new(Box::new(Fixed(installed())), &dir);
        d.open().unwrap();
        let strip = create(&mut d, EndpointKind::Render, "cachyq.strip.1").unwrap();
        let bus = create(&mut d, EndpointKind::Capture, "cachyq.bus.b1").unwrap();
        assert_eq!(d.cable(strip).as_deref(), Some("c1"));
        assert_eq!(d.cable(bus).as_deref(), Some("ra"));
        assert!(matches!(create(&mut d, EndpointKind::Render, "cachyq.strip.2"), Err(DriverError::Refused(_))));
    }

    #[test]
    fn the_listing_shows_the_program_side_as_ours_and_hides_the_rest_of_the_cable() {
        let dir = temp_dir("listing");
        let (mut d, shared) = CableDriver::new(Box::new(Fixed(installed())), &dir);
        let mut listing = CableListing::new(Box::new(Plain(installed())), shared);
        d.open().unwrap();
        assert_eq!(listing.endpoints().len(), 7, "nothing is hidden before a cable is in use");
        let strip = create(&mut d, EndpointKind::Render, "cachyq.strip.1").unwrap();
        let list = listing.endpoints();
        let ids: Vec<&str> = list.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["r1", "ra", "ca", "spk", "mic"]);
        assert_eq!(list[0].driver_key.as_deref(), Some("cachyq.strip.1"));
        assert!(list[1..].iter().all(|e| e.driver_key.is_none()));
        d.remove(strip).unwrap();
        assert_eq!(d.status(strip).unwrap().removed, 1);
        assert_eq!(listing.endpoints().len(), 7);
    }

    #[test]
    fn a_key_gets_the_cable_it_had_before_whatever_the_order() {
        let dir = temp_dir("remembered");
        {
            let (mut d, _s) = CableDriver::new(Box::new(Fixed(installed())), &dir);
            d.open().unwrap();
            create(&mut d, EndpointKind::Render, "cachyq.strip.1").unwrap();
            create(&mut d, EndpointKind::Render, "cachyq.strip.2").unwrap();
        }
        let (mut d, _s) = CableDriver::new(Box::new(Fixed(installed())), &dir);
        d.open().unwrap();
        // The second strip first: it still gets the second cable.
        let two = create(&mut d, EndpointKind::Render, "cachyq.strip.2").unwrap();
        let one = create(&mut d, EndpointKind::Render, "cachyq.strip.1").unwrap();
        assert_eq!(d.cable(two).as_deref(), Some("ca"));
        assert_eq!(d.cable(one).as_deref(), Some("c1"));
    }

    struct Absent;

    impl DriverPort for Absent {
        fn open(&mut self) -> Result<(), OpenError> {
            Err(OpenError::Missing)
        }
        fn hello(&mut self, _req: &HelloIn) -> Result<HelloOut, DriverError> {
            unreachable!()
        }
        fn create(&mut self, _req: &CreateIn) -> Result<CreateOut, DriverError> {
            unreachable!()
        }
        fn map(&mut self, _endpoint: u32) -> Result<Mapping, DriverError> {
            unreachable!()
        }
        fn remove(&mut self, _endpoint: u32) -> Result<(), DriverError> {
            unreachable!()
        }
        fn remove_all(&mut self) -> Result<u32, DriverError> {
            unreachable!()
        }
        fn status(&mut self, _endpoint: u32) -> Result<StatusOut, DriverError> {
            unreachable!()
        }
        fn close(&mut self) {}
    }

    #[test]
    fn without_the_driver_the_cables_answer_and_without_cables_too_the_driver_is_missing() {
        let dir = temp_dir("either");
        let (cables, _s) = CableDriver::new(Box::new(Fixed(installed())), &dir);
        let mut d = EitherDriver::new(Box::new(Absent), cables, false);
        d.open().unwrap();
        assert_eq!(d.hello(&HelloIn { contract_version: CONTRACT_VERSION, reserved: 0, epoch_qpc: 0 }).unwrap().max_endpoints, 2);
        let n = create(&mut d, EndpointKind::Render, "cachyq.strip.1").unwrap();
        assert!(d.cable(n).is_some());

        let (none, _s) = CableDriver::new(Box::new(Fixed(Vec::new())), &dir);
        let mut d = EitherDriver::new(Box::new(Absent), none, false);
        assert_eq!(d.open(), Err(OpenError::Missing));
    }
}
