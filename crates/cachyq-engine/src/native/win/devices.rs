//! The endpoint list, the defaults and their notifications on Windows
//! (chapter 70 §2.3), through the documented device enumerator.
//!
//! The driver's own endpoints are told from hardware by their device node
//! (chapter 70 §1.4), never by name: an endpoint's topology leads to the
//! device node behind it, and that is ours when it is a child of the root
//! node `Root\cachyqvad` with an instance id under `cachyqvad\Endpoint\`.
//! The key is the instance id's last part.

use windows::core::{implement, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_IDW, CM_Get_Device_Interface_PropertyW, CM_Get_Parent, CM_Locate_DevNodeW,
    CM_Register_Notification, CM_Unregister_Notification, CM_LOCATE_DEVNODE_NORMAL, CM_NOTIFY_ACTION,
    CM_NOTIFY_ACTION_DEVICEINSTANCESTARTED, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER, CM_NOTIFY_FILTER_FLAG_ALL_DEVICE_INSTANCES,
    CM_NOTIFY_FILTER_TYPE_DEVICEINSTANCE, CR_SUCCESS, HCMNOTIFICATION,
};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Devices::Properties::{DEVPKEY_Device_HardwareIds, DEVPKEY_Device_InstanceId, DEVPROPTYPE};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    eCapture, eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole, IDeviceTopology, IMMDevice,
    IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, DEVICE_STATE,
    DEVICE_STATE_ACTIVE, DEVICE_STATE_DISABLED, DEVICE_STATE_UNPLUGGED,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, STGM_READ};

use super::com::{take_string, wide, Apartment};
use crate::native::seams::{DeviceEvent, Endpoint, Flow, HardwareAudio, Notify, Role};

/// The root device node's hardware id, and the start of every endpoint
/// node's instance id (chapter 70 §1.2).
const ROOT_HARDWARE_ID: &str = "root\\cachyqvad";
const ENDPOINT_PREFIX: &str = "cachyqvad\\endpoint\\";

fn flow_of(f: EDataFlow) -> Option<Flow> {
    if f == eRender {
        Some(Flow::Render)
    } else if f == eCapture {
        Some(Flow::Capture)
    } else {
        None
    }
}

pub(super) fn data_flow(f: Flow) -> EDataFlow {
    match f {
        Flow::Render => eRender,
        Flow::Capture => eCapture,
    }
}

fn role_of(r: ERole) -> Option<Role> {
    if r == eConsole {
        Some(Role::Console)
    } else if r == eMultimedia {
        Some(Role::Multimedia)
    } else if r == eCommunications {
        Some(Role::Communications)
    } else {
        None
    }
}

pub fn e_role(r: Role) -> ERole {
    match r {
        Role::Console => eConsole,
        Role::Multimedia => eMultimedia,
        Role::Communications => eCommunications,
    }
}

/// The key of a driver endpoint from its node's instance id, given the
/// instance id of the node's parent's hardware ids.
pub fn key_from_instance(instance: &str, parent_hardware_ids: &[String]) -> Option<String> {
    let lower = instance.to_ascii_lowercase();
    let key = lower.strip_prefix(ENDPOINT_PREFIX)?;
    if key.is_empty() || key.contains('\\') {
        return None;
    }
    parent_hardware_ids.iter().any(|h| h.eq_ignore_ascii_case(ROOT_HARDWARE_ID)).then(|| key.to_owned())
}

/// A multi-string property's strings.
fn multi_sz(units: &[u16]) -> Vec<String> {
    units.split(|u| *u == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
}

/// The device node behind an endpoint, and whether it is one of the
/// driver's: its key then.
fn driver_key_of(device: &IMMDevice) -> Option<String> {
    // SAFETY: plain COM and configuration-manager calls with buffers that
    // outlive them; every result is checked.
    unsafe {
        let topology: IDeviceTopology = device.Activate(CLSCTX_ALL, None).ok()?;
        let connector = topology.GetConnector(0).ok()?;
        let connected = take_string(connector.GetDeviceIdConnectedTo().ok()?);
        // "{2}.\\?\..." : the device interface of the filter behind it.
        let interface = connected.find("\\\\?\\").map(|i| &connected[i..]).unwrap_or(&connected);
        let interface_w = wide(interface);
        let mut kind = DEVPROPTYPE::default();
        let mut buffer = vec![0u16; 400];
        let mut size = (buffer.len() * 2) as u32;
        let r = CM_Get_Device_Interface_PropertyW(
            PCWSTR(interface_w.as_ptr()),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            Some(buffer.as_mut_ptr().cast()),
            &mut size,
            0,
        );
        if r != CR_SUCCESS {
            return None;
        }
        let instance = String::from_utf16_lossy(&buffer[..(size as usize / 2)]).trim_end_matches('\0').to_owned();
        if !instance.to_ascii_lowercase().starts_with(ENDPOINT_PREFIX) {
            return None;
        }
        let instance_w = wide(&instance);
        let mut node = 0u32;
        if CM_Locate_DevNodeW(&mut node, PCWSTR(instance_w.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return None;
        }
        let mut parent = 0u32;
        if CM_Get_Parent(&mut parent, node, 0) != CR_SUCCESS {
            return None;
        }
        key_from_instance(&instance, &hardware_ids_of(parent)?)
    }
}

/// The device node behind an endpoint: its instance id and hardware ids.
/// For telling which endpoints are the two ends of one virtual cable
/// (`native::cable`).
pub(super) fn node_behind(device: &IMMDevice) -> Option<(String, Vec<String>)> {
    // SAFETY: as in `driver_key_of`.
    unsafe {
        let topology: IDeviceTopology = device.Activate(CLSCTX_ALL, None).ok()?;
        let connector = topology.GetConnector(0).ok()?;
        let connected = take_string(connector.GetDeviceIdConnectedTo().ok()?);
        let interface = connected.find("\\\\?\\").map(|i| &connected[i..]).unwrap_or(&connected);
        let interface_w = wide(interface);
        let mut kind = DEVPROPTYPE::default();
        let mut buffer = vec![0u16; 400];
        let mut size = (buffer.len() * 2) as u32;
        let r = CM_Get_Device_Interface_PropertyW(
            PCWSTR(interface_w.as_ptr()),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            Some(buffer.as_mut_ptr().cast()),
            &mut size,
            0,
        );
        if r != CR_SUCCESS {
            return None;
        }
        let instance = String::from_utf16_lossy(&buffer[..(size as usize / 2)]).trim_end_matches('\0').to_owned();
        let instance_w = wide(&instance);
        let mut node = 0u32;
        if CM_Locate_DevNodeW(&mut node, PCWSTR(instance_w.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return None;
        }
        let ids = hardware_ids_of(node).unwrap_or_default();
        Some((instance, ids))
    }
}

/// A device node's hardware ids.
fn hardware_ids_of(node: u32) -> Option<Vec<String>> {
    // SAFETY: configuration-manager reads into buffers that outlive them.
    unsafe {
        let mut kind = DEVPROPTYPE::default();
        let mut buffer = vec![0u16; 400];
        let mut size = (buffer.len() * 2) as u32;
        let r = CM_Get_DevNode_PropertyW(node, &DEVPKEY_Device_HardwareIds, &mut kind, Some(buffer.as_mut_ptr().cast()), &mut size, 0);
        if r == CR_SUCCESS {
            return Some(multi_sz(&buffer[..(size as usize / 2)]));
        }
        // A root-enumerated node's instance id names its hardware id.
        let mut id = vec![0u16; 400];
        if CM_Get_Device_IDW(node, &mut id, 0) != CR_SUCCESS {
            return None;
        }
        let s = String::from_utf16_lossy(&id).trim_end_matches('\0').to_owned();
        Some(vec![s.rsplit_once('\\').map(|(a, _)| a.to_owned()).unwrap_or(s)])
    }
}

/// Whether a started device node may be the driver's root device: it is
/// root-enumerated. The control thread then reads its hardware ids.
pub fn maybe_root(instance: &str) -> bool {
    instance.len() > 5 && instance[..5].eq_ignore_ascii_case("ROOT\\")
}

/// Whether the device node `instance` has the driver root device's
/// hardware id.
fn node_is_driver_root(instance: &str) -> bool {
    let instance_w = wide(instance);
    let mut node = 0u32;
    // SAFETY: the string outlives the call.
    if unsafe { CM_Locate_DevNodeW(&mut node, PCWSTR(instance_w.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) } != CR_SUCCESS {
        return false;
    }
    hardware_ids_of(node).is_some_and(|ids| ids.iter().any(|h| h.eq_ignore_ascii_case(ROOT_HARDWARE_ID)))
}

/// Called by Windows on a thread pool thread for every device node that
/// starts. Forwards root-enumerated ones only; never acts, never waits.
unsafe extern "system" fn device_started(
    _notify: HCMNOTIFICATION,
    context: *const core::ffi::c_void,
    action: CM_NOTIFY_ACTION,
    data: *const CM_NOTIFY_EVENT_DATA,
    size: u32,
) -> u32 {
    if action != CM_NOTIFY_ACTION_DEVICEINSTANCESTARTED || context.is_null() || data.is_null() {
        return 0;
    }
    // SAFETY: `context` is the `Notify` boxed in `watch_root` and freed only
    // after the registration is undone; `data` is `size` bytes, the instance
    // id running from its field to the end, NUL-terminated.
    unsafe {
        let notify = &*(context as *const Notify);
        let start = (&raw const (*data).u.DeviceInstance.InstanceId) as *const u16;
        let offset = start as usize - data as usize;
        let units = (size as usize).saturating_sub(offset) / 2;
        let id = std::slice::from_raw_parts(start, units);
        let end = id.iter().position(|u| *u == 0).unwrap_or(units);
        let instance = String::from_utf16_lossy(&id[..end]);
        if maybe_root(&instance) {
            notify(DeviceEvent::DeviceStarted(instance));
        }
    }
    0
}

/// The registration for device-node starts and its boxed context.
struct RootWatch {
    handle: HCMNOTIFICATION,
    context: *mut Notify,
}

impl RootWatch {
    fn new(notify: Notify) -> Option<RootWatch> {
        let context = Box::into_raw(Box::new(notify));
        let filter = CM_NOTIFY_FILTER {
            cbSize: std::mem::size_of::<CM_NOTIFY_FILTER>() as u32,
            Flags: CM_NOTIFY_FILTER_FLAG_ALL_DEVICE_INSTANCES,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINSTANCE,
            ..Default::default()
        };
        let mut handle = HCMNOTIFICATION::default();
        // SAFETY: the filter outlives the call; the context lives until
        // Drop, after the registration is undone.
        let r = unsafe {
            CM_Register_Notification(&filter, Some(context as *const _), Some(device_started), &mut handle)
        };
        if r != CR_SUCCESS {
            log::error!("devices: device-node notifications could not be registered ({})", r.0);
            // SAFETY: never handed to Windows.
            drop(unsafe { Box::from_raw(context) });
            return None;
        }
        Some(RootWatch { handle, context })
    }
}

impl Drop for RootWatch {
    fn drop(&mut self) {
        // SAFETY: registered in `new`. Unregistering waits for callbacks in
        // flight, so the context is free afterwards.
        unsafe {
            let _ = CM_Unregister_Notification(self.handle);
            drop(Box::from_raw(self.context));
        }
    }
}

pub(super) fn friendly_name(device: &IMMDevice) -> String {
    // SAFETY: the property store is read and released here.
    unsafe {
        device
            .OpenPropertyStore(STGM_READ)
            .and_then(|store| store.GetValue(&PKEY_Device_FriendlyName))
            .ok()
            .and_then(|v| windows::core::BSTR::try_from(&v).ok())
            .map(|b| b.to_string())
            .unwrap_or_default()
    }
}

/// Forwards Windows' endpoint notifications to the control thread. Never
/// acts and never waits (chapter 70 §2.1).
#[implement(IMMNotificationClient)]
struct Forwarder {
    notify: Notify,
}

impl IMMNotificationClient_Impl for Forwarder_Impl {
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> windows::core::Result<()> {
        (self.notify)(DeviceEvent::ListChanged);
        Ok(())
    }

    fn OnDeviceAdded(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        (self.notify)(DeviceEvent::ListChanged);
        Ok(())
    }

    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> windows::core::Result<()> {
        (self.notify)(DeviceEvent::ListChanged);
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, id: &PCWSTR) -> windows::core::Result<()> {
        if let (Some(flow), Some(role)) = (flow_of(flow), role_of(role)) {
            // SAFETY: Windows passes a zero-terminated string or null.
            let id = (!id.is_null()).then(|| unsafe { String::from_utf16_lossy(id.as_wide()) });
            (self.notify)(DeviceEvent::DefaultChanged { flow, role, id });
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _id: &PCWSTR, key: &PROPERTYKEY) -> windows::core::Result<()> {
        if *key == PKEY_Device_FriendlyName {
            (self.notify)(DeviceEvent::ListChanged);
        }
        Ok(())
    }
}

struct Live {
    // Declared before the apartment, so they are released first.
    root_watch: Option<RootWatch>,
    enumerator: IMMDeviceEnumerator,
    client: Option<IMMNotificationClient>,
    /// Device node answers by endpoint id: the topology walk is slow-ish
    /// and an endpoint's node never changes.
    keys: std::collections::BTreeMap<String, Option<String>>,
    _apartment: Apartment,
}

/// The endpoint list on Windows. Its COM objects are made on the control
/// thread at the first call.
#[derive(Default)]
pub struct WinDevices {
    live: Option<Live>,
}

// SAFETY: made in the multithreaded apartment on the control thread, at the
// first call, and only ever used and dropped there; before that it holds
// nothing.
unsafe impl Send for WinDevices {}

impl WinDevices {
    pub fn new() -> WinDevices {
        WinDevices::default()
    }

    fn live(&mut self) -> Option<&mut Live> {
        if self.live.is_none() {
            let apartment = Apartment::enter();
            // SAFETY: a documented COM class, created in the apartment.
            match unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
                Ok(enumerator) => {
                    self.live = Some(Live { root_watch: None, enumerator, client: None, keys: Default::default(), _apartment: apartment })
                }
                Err(e) => {
                    log::error!("devices: the device enumerator could not be made: {e}");
                    return None;
                }
            }
        }
        self.live.as_mut()
    }
}

impl HardwareAudio for WinDevices {
    fn endpoints(&mut self) -> Vec<Endpoint> {
        let Some(live) = self.live() else { return Vec::new() };
        let mut out = Vec::new();
        for flow in [Flow::Render, Flow::Capture] {
            let states = DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_DISABLED.0 | DEVICE_STATE_UNPLUGGED.0);
            // SAFETY: plain enumeration; each device is released at the end
            // of its turn.
            let collection = match unsafe { live.enumerator.EnumAudioEndpoints(data_flow(flow), states) } {
                Ok(c) => c,
                Err(e) => {
                    log::warn!("devices: listing the endpoints failed: {e}");
                    continue;
                }
            };
            let count = unsafe { collection.GetCount() }.unwrap_or(0);
            for i in 0..count {
                let Ok(device) = (unsafe { collection.Item(i) }) else { continue };
                let Ok(id) = (unsafe { device.GetId() }) else { continue };
                // SAFETY: GetId's string is the caller's to free.
                let id = unsafe { take_string(id) };
                let active = unsafe { device.GetState() }.is_ok_and(|s| s == DEVICE_STATE_ACTIVE);
                let driver_key = live.keys.entry(id.clone()).or_insert_with(|| driver_key_of(&device)).clone();
                out.push(Endpoint { name: friendly_name(&device), id, flow, active, driver_key });
            }
        }
        out
    }

    fn default_endpoint(&mut self, flow: Flow, role: Role) -> Option<String> {
        let live = self.live()?;
        // SAFETY: as above.
        unsafe {
            let device = live.enumerator.GetDefaultAudioEndpoint(data_flow(flow), e_role(role)).ok()?;
            Some(take_string(device.GetId().ok()?))
        }
    }

    fn subscribe(&mut self, notify: Notify) {
        let Some(live) = self.live() else { return };
        live.root_watch = RootWatch::new(notify.clone());
        let client: IMMNotificationClient = Forwarder { notify }.into();
        // SAFETY: the client stays alive (in `live`) until it is
        // unregistered in Drop.
        match unsafe { live.enumerator.RegisterEndpointNotificationCallback(&client) } {
            Ok(()) => live.client = Some(client),
            Err(e) => log::error!("devices: endpoint notifications could not be registered: {e}"),
        }
    }

    fn is_driver_root(&mut self, instance_id: &str) -> bool {
        node_is_driver_root(instance_id)
    }
}

impl Drop for WinDevices {
    fn drop(&mut self) {
        if let Some(live) = &mut self.live {
            if let Some(client) = live.client.take() {
                // SAFETY: registered with this enumerator in `subscribe`.
                let _ = unsafe { live.enumerator.UnregisterEndpointNotificationCallback(&client) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_drivers_child_nodes_are_its_endpoints() {
        let root = vec!["Root\\cachyqvad".to_owned()];
        assert_eq!(key_from_instance("CACHYQVAD\\ENDPOINT\\CACHYQ.STRIP.1", &root).as_deref(), Some("cachyq.strip.1"));
        assert_eq!(key_from_instance("cachyqvad\\Endpoint\\cachyq.bus.b1", &root).as_deref(), Some("cachyq.bus.b1"));
        assert_eq!(key_from_instance("HDAUDIO\\FUNC_01&VEN_8086\\4&1", &root), None);
        assert_eq!(key_from_instance("cachyqvad\\Endpoint\\x", &["PCI\\VEN_1".to_owned()]), None, "not under our root");
        assert_eq!(key_from_instance("cachyqvad\\Endpoint\\", &root), None);
        assert_eq!(multi_sz(&[0x41, 0, 0x42, 0x43, 0, 0]), vec!["A".to_owned(), "BC".to_owned()]);
    }

    #[test]
    fn only_root_enumerated_starts_are_forwarded() {
        assert!(maybe_root("ROOT\\MEDIA\\0000"));
        assert!(maybe_root("root\\cachyqvad\\0000"));
        assert!(!maybe_root("cachyqvad\\Endpoint\\cachyq.strip.1"));
        assert!(!maybe_root("ROOT"));
        assert!(!node_is_driver_root("ROOT\\NO_SUCH_NODE\\9999"));
    }

    #[test]
    fn the_endpoint_list_reads_on_this_machine() {
        let mut d = WinDevices::new();
        let all = d.endpoints();
        for e in &all {
            assert!(!e.id.is_empty());
        }
        // Not every test machine has a default; when one exists it is listed.
        if let Some(id) = d.default_endpoint(Flow::Render, Role::Console) {
            assert!(all.iter().any(|e| e.id == id && e.active), "the default {id} is an active endpoint: {all:?}");
        }
    }
}
