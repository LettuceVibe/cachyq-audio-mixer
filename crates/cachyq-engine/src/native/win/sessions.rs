//! Program sessions on Windows (chapter 70 §2.6): every audio session on
//! every active endpoint, with its own volume and its peak meter, through
//! the documented session interfaces.

use std::collections::BTreeMap;

use windows::core::{Interface, PWSTR};
use windows::Win32::Foundation::{CloseHandle, S_OK};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    eCapture, eRender, AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};

use super::com::{take_string, Apartment};
use crate::native::seams::{Flow, Session, SessionSource};

/// The file name of a process's executable, as Windows reports it.
fn exe_of(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    // SAFETY: the handle is closed below; the buffer outlives the call.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buffer = vec![0u16; 1024];
        let mut len = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(process);
        if !ok {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buffer[..len as usize]);
        path.rsplit('\\').next().unwrap_or("").to_owned()
    }
}

struct Controls {
    volume: ISimpleAudioVolume,
    meter: IAudioMeterInformation,
}

struct Live {
    // Declared before the apartment, so they are released first.
    enumerator: IMMDeviceEnumerator,
    /// The sessions of the last listing, by token.
    controls: BTreeMap<u64, Controls>,
    /// Tokens by session instance identifier: one per session object.
    tokens: BTreeMap<String, u64>,
    next_token: u64,
    _apartment: Apartment,
}

#[derive(Default)]
pub struct WinSessions {
    live: Option<Live>,
}

// SAFETY: as `WinDevices`: made and used only on the control thread, in the
// multithreaded apartment.
unsafe impl Send for WinSessions {}

impl WinSessions {
    pub fn new() -> WinSessions {
        WinSessions::default()
    }

    fn live(&mut self) -> Option<&mut Live> {
        if self.live.is_none() {
            let apartment = Apartment::enter();
            // SAFETY: a documented COM class, created in the apartment.
            match unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) } {
                Ok(enumerator) => {
                    self.live = Some(Live {
                        enumerator,
                        controls: BTreeMap::new(),
                        tokens: BTreeMap::new(),
                        next_token: 1,
                        _apartment: apartment,
                    })
                }
                Err(e) => {
                    log::error!("sessions: the device enumerator could not be made: {e}");
                    return None;
                }
            }
        }
        self.live.as_mut()
    }
}

impl SessionSource for WinSessions {
    fn sessions(&mut self) -> Vec<Session> {
        let Some(live) = self.live() else { return Vec::new() };
        let mut out = Vec::new();
        let mut controls = BTreeMap::new();
        let mut seen = BTreeMap::new();
        for (flow, data_flow) in [(Flow::Render, eRender), (Flow::Capture, eCapture)] {
            // SAFETY: plain enumeration; every interface is released when
            // it goes out of scope, except the controls kept below.
            unsafe {
                let Ok(devices) = live.enumerator.EnumAudioEndpoints(data_flow, DEVICE_STATE_ACTIVE) else { continue };
                for i in 0..devices.GetCount().unwrap_or(0) {
                    let Ok(device) = devices.Item(i) else { continue };
                    let Ok(id) = device.GetId() else { continue };
                    let endpoint = take_string(id);
                    let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
                    let Ok(list) = manager.GetSessionEnumerator() else { continue };
                    for j in 0..list.GetCount().unwrap_or(0) {
                        let Ok(control) = list.GetSession(j) else { continue };
                        if control.GetState().is_ok_and(|s| s == AudioSessionStateExpired) {
                            continue;
                        }
                        let Ok(control2) = control.cast::<IAudioSessionControl2>() else { continue };
                        let Ok(instance) = control2.GetSessionInstanceIdentifier() else { continue };
                        let instance = take_string(instance);
                        let token = match live.tokens.get(&instance) {
                            Some(t) => *t,
                            None => {
                                let t = live.next_token;
                                live.next_token += 1;
                                t
                            }
                        };
                        seen.insert(instance, token);
                        let pid = control2.GetProcessId().unwrap_or(0);
                        let display_name = control.GetDisplayName().map(|p| take_string(p)).unwrap_or_default();
                        let system_sounds = control2.IsSystemSoundsSession() == S_OK;
                        if let (Ok(volume), Ok(meter)) =
                            (control.cast::<ISimpleAudioVolume>(), control.cast::<IAudioMeterInformation>())
                        {
                            controls.insert(token, Controls { volume, meter });
                        }
                        out.push(Session {
                            token,
                            pid,
                            exe: exe_of(pid),
                            display_name,
                            endpoint: endpoint.clone(),
                            flow,
                            system_sounds,
                        });
                    }
                }
            }
        }
        live.tokens = seen;
        live.controls = controls;
        out
    }

    fn set_volume(&mut self, token: u64, volume: f32) -> bool {
        let Some(live) = self.live() else { return false };
        let Some(c) = live.controls.get(&token) else { return false };
        // SAFETY: a session's own volume; a null event context.
        unsafe { c.volume.SetMasterVolume(volume.clamp(0.0, 1.0), std::ptr::null()) }.is_ok()
    }

    fn peaks(&mut self, token: u64) -> Option<[f32; 2]> {
        let live = self.live()?;
        let c = live.controls.get(&token)?;
        // SAFETY: the buffer is as long as the count passed with it.
        unsafe {
            let n = c.meter.GetMeteringChannelCount().ok()?;
            if n == 0 {
                return Some([c.meter.GetPeakValue().ok()?; 2]);
            }
            let mut values = vec![0f32; n as usize];
            c.meter.GetChannelsPeakValues(&mut values).ok()?;
            Some([values[0], *values.get(1).unwrap_or(&values[0])])
        }
    }

    fn own_pid(&self) -> u32 {
        std::process::id()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_processs_executable_is_found() {
        let exe = exe_of(std::process::id());
        assert!(exe.to_ascii_lowercase().ends_with(".exe"), "{exe}");
        assert_eq!(exe_of(0), "");
    }

    #[test]
    fn the_session_list_reads_on_this_machine() {
        let mut s = WinSessions::new();
        for x in s.sessions() {
            assert!(!x.endpoint.is_empty());
            assert!(x.token > 0);
        }
        assert!(!s.set_volume(u64::MAX, 0.5), "an unknown session");
    }
}
