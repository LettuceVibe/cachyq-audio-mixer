//! A look at the driver's audio filters from outside, as any program may:
//! the review's question whether the driver's own answer to the pin-name
//! request can be made to write where it must not.

use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA, SP_DEVICE_INTERFACE_DETAIL_DATA_W,
};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_MODE, OPEN_EXISTING};
use windows::Win32::System::Memory::{VirtualAlloc, VirtualFree, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_NOACCESS, PAGE_READONLY};
use windows::Win32::System::IO::DeviceIoControl;

const KSCATEGORY_AUDIO: GUID = GUID::from_u128(0x6994ad04_93ef_11d0_a3cc_00a0c9223196);
const KSPROPSETID_PIN: GUID = GUID::from_u128(0x8c134960_51ad_11cf_878a_94f801c10000);
const KSPROPERTY_PIN_NAME: u32 = 12;
const KSPROPERTY_TYPE_GET: u32 = 1;
/// `CTL_CODE(FILE_DEVICE_KS, 0, METHOD_NEITHER, FILE_ANY_ACCESS)`.
const IOCTL_KS_PROPERTY: u32 = 0x002F_0003;

#[repr(C)]
struct KspPin {
    set: GUID,
    id: u32,
    flags: u32,
    pin: u32,
    reserved: u32,
}

/// The interface paths of the driver's audio filters that are present.
pub fn filters() -> Vec<String> {
    let mut found = Vec::new();
    unsafe {
        let Ok(set) = SetupDiGetClassDevsW(Some(&KSCATEGORY_AUDIO), PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE) else {
            return found;
        };
        let mut index = 0;
        loop {
            let mut data = SP_DEVICE_INTERFACE_DATA { cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInterfaces(set, None, &KSCATEGORY_AUDIO, index, &mut data).is_err() {
                break;
            }
            index += 1;
            let mut need = 0u32;
            let _ = SetupDiGetDeviceInterfaceDetailW(set, &data, None, 0, Some(&mut need), None);
            if need == 0 {
                continue;
            }
            // u64 storage keeps the detail record aligned.
            let mut storage = vec![0u64; (need as usize).div_ceil(8) + 1];
            let detail = storage.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &data, Some(detail), need, None, None).is_ok() {
                let path = PCWSTR(std::ptr::addr_of!((*detail).DevicePath) as *const u16).to_string().unwrap_or_default();
                if path.to_ascii_lowercase().contains("cachyqvad") {
                    found.push(path);
                }
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    found
}

fn open(path: &str) -> Option<HANDLE> {
    let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        CreateFileW(PCWSTR(wide.as_ptr()), (GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_MODE(0), None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()
    }
}

/// Asks for a pin's name with the answer to go to `out`. Returns the bytes
/// written, or the Win32 error.
unsafe fn pin_name(filter: HANDLE, pin: u32, out: *mut core::ffi::c_void, out_len: u32) -> Result<u32, u32> {
    let request = KspPin { set: KSPROPSETID_PIN, id: KSPROPERTY_PIN_NAME, flags: KSPROPERTY_TYPE_GET, pin, reserved: 0 };
    let mut got = 0u32;
    DeviceIoControl(
        filter,
        IOCTL_KS_PROPERTY,
        Some(&request as *const KspPin as *const _),
        size_of::<KspPin>() as u32,
        Some(out),
        out_len,
        Some(&mut got),
        None,
    )
    .map(|_| got)
    .map_err(|e| (e.code().0 as u32) & 0xFFFF)
}

pub struct Probe {
    pub filter: String,
    pub pin: u32,
    /// The name the pin answers with into a good buffer.
    pub name: Result<String, u32>,
    /// What the same request does with an answer buffer that cannot be
    /// read or written, and with one that can only be read.
    pub into_no_access: Result<u32, u32>,
    pub into_read_only: Result<u32, u32>,
}

/// Runs the three requests on both pins of every filter of the driver.
pub fn probe_pin_names() -> Vec<Probe> {
    let mut out = Vec::new();
    for filter in filters() {
        let Some(handle) = open(&filter) else { continue };
        for pin in 0..2 {
            unsafe {
                let mut good = [0u16; 128];
                let name = pin_name(handle, pin, good.as_mut_ptr() as *mut _, 256)
                    .map(|bytes| String::from_utf16_lossy(&good[..(bytes as usize / 2).saturating_sub(1)]));
                let no_access = VirtualAlloc(None, 4096, MEM_RESERVE | MEM_COMMIT, PAGE_NOACCESS);
                let read_only = VirtualAlloc(None, 4096, MEM_RESERVE | MEM_COMMIT, PAGE_READONLY);
                let into_no_access = pin_name(handle, pin, no_access, 256);
                let into_read_only = pin_name(handle, pin, read_only, 256);
                let _ = VirtualFree(no_access, 0, MEM_RELEASE);
                let _ = VirtualFree(read_only, 0, MEM_RELEASE);
                out.push(Probe { filter: filter.clone(), pin, name, into_no_access, into_read_only });
            }
        }
        unsafe {
            let _ = CloseHandle(handle);
        }
    }
    out
}
