//! The takeover's default-endpoint call on Windows (chapter 70 §2.7, §2.8).
//!
//! The interface is not documented. Its identity, method order and
//! argument forms come only from the crate `com-policy-config` (MIT), which
//! the owner cleared for this one call (decision 9), and which this file
//! uses as a dependency. The crate gives one identity. Detection is a
//! harmless call through it: reading the mix format of the current default
//! render endpoint (the interface has no call that reads the default
//! itself). Per-app routing has no cleared source and stays unavailable.

use com_policy_config::{IPolicyConfig, PolicyConfigClient};
use windows061::core::PCWSTR as PCWSTR061;
use windows061::Win32::Media::Audio::ERole as ERole061;
use windows061::Win32::System::Com::{CoCreateInstance as CoCreateInstance061, CoTaskMemFree as CoTaskMemFree061, CLSCTX_ALL as CLSCTX_ALL061};

use super::com::{wide, Apartment};
use super::devices::e_role;
use crate::native::seams::{Flow, HardwareAudio, PolicyError, PolicyPort, Role};

struct Live {
    // Declared before the apartment, so it is released first.
    config: Option<IPolicyConfig>,
    _apartment: Apartment,
}

#[derive(Default)]
pub struct WinPolicy {
    live: Option<Live>,
}

// SAFETY: as `WinDevices`: made and used only on the control thread, in the
// multithreaded apartment.
unsafe impl Send for WinPolicy {}

impl WinPolicy {
    pub fn new() -> WinPolicy {
        WinPolicy::default()
    }

    fn live(&mut self) -> &mut Live {
        self.live.get_or_insert_with(|| Live { config: None, _apartment: Apartment::enter() })
    }
}

/// The running Windows build, from the registry value Windows keeps it in.
fn windows_build() -> u32 {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let mut buffer = [0u16; 32];
    let mut size = std::mem::size_of_val(&buffer) as u32;
    // SAFETY: the buffer's size is passed with it.
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if r.is_err() {
        return 0;
    }
    String::from_utf16_lossy(&buffer[..(size as usize / 2)]).trim_end_matches('\0').parse().unwrap_or(0)
}

impl PolicyPort for WinPolicy {
    fn windows_build(&self) -> u32 {
        windows_build()
    }

    fn detect(&mut self) -> bool {
        let live = self.live();
        // SAFETY: the class and interface identities are the cleared
        // crate's; the result is checked before any use.
        let config: IPolicyConfig = match unsafe { CoCreateInstance061(&PolicyConfigClient, None, CLSCTX_ALL061) } {
            Ok(c) => c,
            Err(e) => {
                log::info!("policy: the default-endpoint interface is not there: {e}");
                return false;
            }
        };
        let mut devices = super::devices::WinDevices::new();
        let Some(default) = devices.default_endpoint(Flow::Render, Role::Console) else {
            log::info!("policy: no default render endpoint to try the interface on");
            return false;
        };
        let id = wide(&default);
        // SAFETY: a read through the interface; the format it hands back is
        // the caller's to free.
        match unsafe { config.GetMixFormat(PCWSTR061(id.as_ptr())) } {
            Ok(format) => {
                unsafe { CoTaskMemFree061(Some(format as *const _)) };
                live.config = Some(config);
                true
            }
            Err(e) => {
                log::info!("policy: the harmless call through the default-endpoint interface failed: {e}");
                false
            }
        }
    }

    fn set_default(&mut self, endpoint_id: &str, role: Role) -> Result<(), PolicyError> {
        let Some(config) = self.live().config.clone() else {
            return Err(PolicyError::Failed("not detected".into()));
        };
        let id = wide(endpoint_id);
        // SAFETY: as in `detect`; the string outlives the call.
        unsafe { config.SetDefaultEndpoint(PCWSTR061(id.as_ptr()), ERole061(e_role(role).0)) }
            .map_err(|e| PolicyError::Failed(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_build_is_read() {
        assert!(windows_build() >= 22000, "Windows 11 or later: {}", windows_build());
    }
}
