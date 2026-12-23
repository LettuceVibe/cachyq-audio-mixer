//! The installed endpoints with their device nodes, for cable mode
//! (`native::cable`): the two ends of a virtual cable are the playback and
//! the recording endpoint of one device node.

use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

use super::com::{take_string, Apartment};
use super::devices::{data_flow, friendly_name, node_behind};
use crate::native::cable::{CableFinder, NodeEndpoint};
use crate::native::seams::Flow;

/// Reads the endpoint list anew at every call. Used on the control thread
/// only, a few times in a run.
#[derive(Default)]
pub struct WinCables;

impl CableFinder for WinCables {
    fn endpoints(&mut self) -> Vec<NodeEndpoint> {
        let _apartment = Apartment::enter();
        let mut out = Vec::new();
        // SAFETY: a documented COM class, made and released in this call,
        // inside the apartment entered above.
        let enumerator = match unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
            Ok(e) => e,
            Err(e) => {
                log::warn!("cables: the device enumerator could not be made: {e}");
                return out;
            }
        };
        for flow in [Flow::Render, Flow::Capture] {
            // SAFETY: plain enumeration; each device is released at the end
            // of its turn.
            let Ok(collection) = (unsafe { enumerator.EnumAudioEndpoints(data_flow(flow), DEVICE_STATE_ACTIVE) }) else { continue };
            let count = unsafe { collection.GetCount() }.unwrap_or(0);
            for i in 0..count {
                let Ok(device) = (unsafe { collection.Item(i) }) else { continue };
                let Ok(id) = (unsafe { device.GetId() }) else { continue };
                // SAFETY: GetId's string is the caller's to free.
                let id = unsafe { take_string(id) };
                let Some((node, hardware_ids)) = node_behind(&device) else { continue };
                out.push(NodeEndpoint { id, name: friendly_name(&device), flow, node, hardware_ids });
            }
        }
        out
    }
}
