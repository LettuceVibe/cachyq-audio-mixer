//! The call itself. The interface is not documented: its identity, method
//! order and argument forms come only from the crate `com-policy-config`
//! (MIT), cleared by the owner for this one call (decision 9). It gives one
//! identity. Detection reads, through it, the mix format of the current
//! default render endpoint (found through the documented enumerator); the
//! interface has no call that reads the default itself.

use com_policy_config::{IPolicyConfig, PolicyConfigClient};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, ERole, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};

use crate::request::{self, Request, Role};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn e_role(r: Role) -> ERole {
    match r {
        Role::Console => eConsole,
        Role::Multimedia => eMultimedia,
        Role::Communications => eCommunications,
    }
}

pub fn run(request: &Request) -> i32 {
    // SAFETY: this thread enters the multithreaded apartment once and
    // leaves it after every COM object below is released.
    let entered = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let code = call(request);
    if entered {
        unsafe { CoUninitialize() };
    }
    code
}

fn call(request: &Request) -> i32 {
    // SAFETY: the class and interface identities are the cleared crate's;
    // the result is checked before any use.
    let config: IPolicyConfig = match unsafe { CoCreateInstance(&PolicyConfigClient, None, CLSCTX_ALL) } {
        Ok(c) => c,
        Err(e) => {
            eprintln!("the default-endpoint interface is not there: {e}");
            return request::NOT_THERE;
        }
    };
    match request {
        Request::Probe => {
            let Some(id) = default_render() else {
                eprintln!("no default render endpoint to try the interface on");
                return request::NOT_THERE;
            };
            let id = wide(&id);
            // SAFETY: a read through the interface; the format it hands back
            // is the caller's to free.
            match unsafe { config.GetMixFormat(PCWSTR(id.as_ptr())) } {
                Ok(format) => {
                    unsafe { CoTaskMemFree(Some(format as *const _)) };
                    request::DONE
                }
                Err(e) => {
                    eprintln!("the harmless call through the interface failed: {e}");
                    request::NOT_THERE
                }
            }
        }
        Request::Set { id, roles } => {
            let w = wide(id);
            for role in roles {
                // SAFETY: as above; the string outlives the call.
                if let Err(e) = unsafe { config.SetDefaultEndpoint(PCWSTR(w.as_ptr()), e_role(*role)) } {
                    eprintln!("setting the default for {role:?} failed: {e}");
                    return request::FAILED;
                }
            }
            request::DONE
        }
    }
}

/// The current default render endpoint's id, through the documented
/// enumerator.
fn default_render() -> Option<String> {
    // SAFETY: documented calls; GetId's string is the caller's to free.
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let id: PWSTR = device.GetId().ok()?;
        let s = id.to_string().ok();
        CoTaskMemFree(Some(id.0 as *const _));
        s
    }
}
