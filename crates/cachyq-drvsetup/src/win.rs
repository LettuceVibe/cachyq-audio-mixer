//! The Windows machine behind [`Backend`]: SetupAPI and the service manager,
//! as Microsoft documents them. Not compiled on other platforms.

use super::{is_child_node, is_root_node, Backend, Node, Package, ROOT_HARDWARE_ID, SERVICE_NAME};
use std::ffi::c_void;
use std::mem::size_of;
use windows::core::{HRESULT, HSTRING, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::{DEVPKEY_Device_DriverInfPath, DEVPROPTYPE};
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_NOT_FOUND, ERROR_SERVICE_DOES_NOT_EXIST, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, FindNextFileW, WIN32_FIND_DATAW};
use windows::Win32::System::Services::{
    CloseServiceHandle, DeleteService, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_HANDLE,
    SC_MANAGER_CONNECT, SERVICE_QUERY_STATUS, SERVICE_STATUS, SERVICE_STOPPED,
};

/// The real machine.
pub struct SetupApi;

impl SetupApi {
    pub fn new() -> Self {
        SetupApi
    }
}

impl Default for SetupApi {
    fn default() -> Self {
        Self::new()
    }
}

fn is_win32(e: &windows::core::Error, code: WIN32_ERROR) -> bool {
    e.code() == HRESULT::from_win32(code.0)
}

fn err(what: &str, e: windows::core::Error) -> String {
    format!("{what}: {e}")
}

/// A device information set, destroyed when it goes out of scope.
struct DevSet(HDEVINFO);

impl Drop for DevSet {
    fn drop(&mut self) {
        unsafe {
            let _ = SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

fn new_info() -> SP_DEVINFO_DATA {
    SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() }
}

fn utf16_until_nul(units: &[u16]) -> String {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

fn bytes_to_units(bytes: &[u8]) -> Vec<u16> {
    bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}

/// Every device of every class: (instance id, hardware ids). `flags` can add
/// `DIGCF_PRESENT`; without it Windows also lists devices that are not present.
fn enumerate(flags: SETUP_DI_GET_CLASS_DEVS_FLAGS) -> Result<Vec<(String, Vec<String>)>, String> {
    let set = DevSet(
        unsafe { SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_ALLCLASSES | flags) }
            .map_err(|e| err("SetupDiGetClassDevs", e))?,
    );
    let mut out = Vec::new();
    let mut index = 0;
    loop {
        let mut data = new_info();
        if unsafe { SetupDiEnumDeviceInfo(set.0, index, &mut data) }.is_err() {
            break; // ERROR_NO_MORE_ITEMS ends the list
        }
        index += 1;

        let mut id = [0u16; 512];
        if unsafe { SetupDiGetDeviceInstanceIdW(set.0, &data, Some(&mut id[..]), None) }.is_err() {
            continue;
        }
        let mut raw = [0u8; 4096];
        let mut got = 0u32;
        let ids = match unsafe {
            SetupDiGetDeviceRegistryPropertyW(set.0, &data, SPDRP_HARDWAREID, None, Some(&mut raw[..]), Some(&raw mut got))
        } {
            Ok(()) => bytes_to_units(&raw[..(got as usize).min(raw.len())])
                .split(|&u| u == 0)
                .filter(|s| !s.is_empty())
                .map(String::from_utf16_lossy)
                .collect(),
            Err(_) => Vec::new(), // a device with no hardware ids is not ours
        };
        out.push((utf16_until_nul(&id), ids));
    }
    Ok(out)
}

/// A one-device information set for `instance_id`.
fn open_node(instance_id: &str) -> Result<(DevSet, SP_DEVINFO_DATA), String> {
    let set = DevSet(unsafe { SetupDiCreateDeviceInfoList(None, None) }.map_err(|e| err("SetupDiCreateDeviceInfoList", e))?);
    let mut data = new_info();
    unsafe { SetupDiOpenDeviceInfoW(set.0, &HSTRING::from(instance_id), None, 0, Some(&raw mut data)) }
        .map_err(|e| err(&format!("SetupDiOpenDeviceInfo {instance_id}"), e))?;
    Ok((set, data))
}

fn absolute(path: &str) -> Result<HSTRING, String> {
    let full = std::fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
    let text = full.to_string_lossy();
    Ok(HSTRING::from(text.strip_prefix(r"\\?\").unwrap_or(&text)))
}

/// An open handle on the service manager or a service.
struct ScHandle(SC_HANDLE);

impl Drop for ScHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

fn open_service(access: u32) -> Result<Option<ScHandle>, String> {
    let scm = ScHandle(
        unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
            .map_err(|e| err("OpenSCManager", e))?,
    );
    match unsafe { OpenServiceW(scm.0, &HSTRING::from(SERVICE_NAME), access) } {
        Ok(h) => Ok(Some(ScHandle(h))),
        Err(e) if is_win32(&e, ERROR_SERVICE_DOES_NOT_EXIST) => Ok(None),
        Err(e) => Err(err("OpenService", e)),
    }
}

impl Backend for SetupApi {
    fn nodes(&mut self) -> Result<Vec<Node>, String> {
        let present: Vec<String> = enumerate(DIGCF_PRESENT)?.into_iter().map(|(id, _)| id.to_ascii_uppercase()).collect();
        Ok(enumerate(SETUP_DI_GET_CLASS_DEVS_FLAGS(0))?
            .into_iter()
            .map(|(instance_id, hardware_ids)| {
                let present = present.contains(&instance_id.to_ascii_uppercase());
                Node { instance_id, hardware_ids, present }
            })
            .filter(|n| is_root_node(n) || is_child_node(n))
            .collect())
    }

    fn create_root(&mut self) -> Result<(), String> {
        let class = GUID_DEVCLASS_MEDIA;
        let set = DevSet(
            unsafe { SetupDiCreateDeviceInfoList(Some(&raw const class), None) }.map_err(|e| err("SetupDiCreateDeviceInfoList", e))?,
        );
        let mut data = new_info();
        // The class name with a generated id gives the instance ROOT\MEDIA\000n.
        unsafe { SetupDiCreateDeviceInfoW(set.0, &HSTRING::from("MEDIA"), &class, PCWSTR::null(), None, DICD_GENERATE_ID, Some(&raw mut data)) }
            .map_err(|e| err("SetupDiCreateDeviceInfo", e))?;
        // The hardware id is a multi-string: the id, a nul, and a closing nul.
        let multi: Vec<u8> = ROOT_HARDWARE_ID
            .encode_utf16()
            .chain([0u16, 0u16])
            .flat_map(u16::to_le_bytes)
            .collect();
        unsafe { SetupDiSetDeviceRegistryPropertyW(set.0, &mut data, SPDRP_HARDWAREID, Some(&multi[..])) }
            .map_err(|e| err("SetupDiSetDeviceRegistryProperty", e))?;
        unsafe { SetupDiCallClassInstaller(DIF_REGISTERDEVICE, set.0, Some(&raw const data)) }
            .map_err(|e| err("registering the root device node", e))?;
        Ok(())
    }

    fn install_driver(&mut self, inf: &str, new_root: bool) -> Result<bool, String> {
        let path = absolute(inf)?;
        let mut reboot = windows::core::BOOL(0);
        let result = if new_root {
            // A node with no driver yet: bind the package to it by hardware id.
            unsafe {
                UpdateDriverForPlugAndPlayDevicesW(None, &HSTRING::from(ROOT_HARDWARE_ID), &path, INSTALLFLAG_FORCE, Some(&raw mut reboot))
            }
        } else {
            // Stores the package, then gives it to the node only if it is a
            // better match than the one in use (a newer version).
            unsafe { DiInstallDriverW(None, &path, DIINSTALLDRIVER_FLAGS(0), Some(&raw mut reboot)) }
        };
        match result {
            Ok(()) => Ok(reboot.as_bool()),
            // Windows answers "no more items" when no device took the package
            // because the one in use is as good; the package is stored all the same.
            Err(e) if !new_root && is_win32(&e, ERROR_NO_MORE_ITEMS) => Ok(reboot.as_bool()),
            Err(e) => Err(err("installing the driver package", e)),
        }
    }

    fn bound_package(&mut self, instance_id: &str) -> Result<Option<String>, String> {
        let (set, data) = open_node(instance_id)?;
        let mut kind = DEVPROPTYPE(0);
        let mut raw = [0u8; 1024];
        let mut got = 0u32;
        match unsafe {
            SetupDiGetDevicePropertyW(set.0, &data, &DEVPKEY_Device_DriverInfPath, &mut kind, Some(&mut raw[..]), Some(&raw mut got), 0)
        } {
            Ok(()) => {
                let name = utf16_until_nul(&bytes_to_units(&raw[..(got as usize).min(raw.len())]));
                Ok((!name.is_empty()).then_some(name))
            }
            Err(e) if is_win32(&e, ERROR_NOT_FOUND) => Ok(None),
            Err(e) => Err(err("reading the node's driver", e)),
        }
    }

    fn packages(&mut self) -> Result<Vec<Package>, String> {
        // Third-party packages sit in the store as %SystemRoot%\INF\oemN.inf.
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let dir = format!(r"{root}\INF");
        let mut find: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
        let handle = match unsafe { FindFirstFileW(&HSTRING::from(format!(r"{dir}\oem*.inf")), &mut find) } {
            Ok(h) => h,
            Err(e) if is_win32(&e, ERROR_FILE_NOT_FOUND) => return Ok(Vec::new()),
            Err(e) => return Err(err("listing the driver store", e)),
        };
        let mut out = Vec::new();
        loop {
            let name = utf16_until_nul(&find.cFileName);
            if let Some(original) = original_name(&HSTRING::from(format!(r"{dir}\{name}"))) {
                out.push(Package { oem_name: name, original_name: original });
            }
            if unsafe { FindNextFileW(handle, &mut find) }.is_err() {
                break;
            }
        }
        unsafe {
            let _ = FindClose(handle);
        }
        Ok(out)
    }

    fn remove_node(&mut self, instance_id: &str) -> Result<bool, String> {
        let (set, data) = open_node(instance_id)?;
        // Remove the device from every hardware profile.
        let params = SP_REMOVEDEVICE_PARAMS {
            ClassInstallHeader: SP_CLASSINSTALL_HEADER {
                cbSize: size_of::<SP_CLASSINSTALL_HEADER>() as u32,
                InstallFunction: DIF_REMOVE,
            },
            Scope: DI_REMOVEDEVICE_GLOBAL,
            HwProfile: 0,
        };
        unsafe {
            SetupDiSetClassInstallParamsW(
                set.0,
                Some(&raw const data),
                Some(&raw const params.ClassInstallHeader),
                size_of::<SP_REMOVEDEVICE_PARAMS>() as u32,
            )
        }
        .map_err(|e| err("SetupDiSetClassInstallParams", e))?;
        unsafe { SetupDiCallClassInstaller(DIF_REMOVE, set.0, Some(&raw const data)) }.map_err(|e| err("removing the node", e))?;

        // Windows says whether the removal waits for a restart.
        let mut install: SP_DEVINSTALL_PARAMS_W = unsafe { std::mem::zeroed() };
        install.cbSize = size_of::<SP_DEVINSTALL_PARAMS_W>() as u32;
        let pending = unsafe { SetupDiGetDeviceInstallParamsW(set.0, Some(&raw const data), &mut install) }.is_ok()
            && install.Flags.0 & (DI_NEEDREBOOT.0 | DI_NEEDRESTART.0) != 0;
        Ok(pending)
    }

    fn uninstall_package(&mut self, oem_name: &str, force: bool) -> Result<bool, String> {
        let flags = if force { SUOI_FORCEDELETE } else { 0 };
        if unsafe { SetupUninstallOEMInfW(&HSTRING::from(oem_name), flags, None) }.as_bool() {
            return Ok(false);
        }
        let e = windows::core::Error::from_thread();
        if is_win32(&e, ERROR_FILE_NOT_FOUND) {
            return Ok(false); // already gone
        }
        Err(e.to_string())
    }

    fn service_present(&mut self) -> Result<bool, String> {
        Ok(open_service(SERVICE_QUERY_STATUS)?.is_some())
    }

    fn delete_service(&mut self) -> Result<bool, String> {
        // The right to delete is `DELETE` (0x10000); the status right tells
        // whether the driver is still loaded, which defers the deletion.
        const DELETE: u32 = 0x0001_0000;
        let Some(svc) = open_service(DELETE | SERVICE_QUERY_STATUS)? else { return Ok(false) };
        let mut status = SERVICE_STATUS::default();
        let running = unsafe { QueryServiceStatus(svc.0, &mut status) }.is_ok() && status.dwCurrentState != SERVICE_STOPPED;
        unsafe { DeleteService(svc.0) }.map_err(|e| err("DeleteService", e))?;
        Ok(running)
    }
}

/// The file name a package in the store was built from, if the file reads.
fn original_name(path: &HSTRING) -> Option<String> {
    let spec = PCWSTR(path.as_ptr()).0 as *const c_void;
    let mut needed = 0u32;
    unsafe {
        // With no buffer the call reports the size it needs.
        let _ = SetupGetInfInformationW(spec, INFINFO_INF_NAME_IS_ABSOLUTE, None, 0, Some(&raw mut needed));
    }
    if needed == 0 {
        return None;
    }
    // u64 elements keep the buffer aligned for the structure written into it.
    let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
    let info = buf.as_mut_ptr() as *mut SP_INF_INFORMATION;
    unsafe { SetupGetInfInformationW(spec, INFINFO_INF_NAME_IS_ABSOLUTE, Some(info), needed, Some(&raw mut needed)) }.ok()?;
    let mut original: SP_ORIGINAL_FILE_INFO_W = unsafe { std::mem::zeroed() };
    original.cbSize = size_of::<SP_ORIGINAL_FILE_INFO_W>() as u32;
    unsafe { SetupQueryInfOriginalFileInformationW(info, 0, None, &mut original) }.ok()?;
    Some(utf16_until_nul(&original.OriginalInfName))
}
