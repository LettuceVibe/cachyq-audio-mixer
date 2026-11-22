//! The control handle and its six requests, as thin as possible so that the
//! checks can also send what a correct client never would.

use cachyq_vad_contract as contract;
use contract::{code, CreateIn, CreateOut, EndpointIn, HelloIn, HelloOut, MapOut, Name, RemoveAllOut, StatusOut};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_MODE, OPEN_EXISTING};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::IO::DeviceIoControl;

/// Win32 error codes the driver's refusals arrive as.
pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_SHARING_VIOLATION: u32 = 32;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_BUSY: u32 = 170;
pub const ERROR_NOT_ENOUGH_QUOTA: u32 = 1816;

pub struct Control(HANDLE);

// The handle is only ever used through `&self` requests the driver serialises.
unsafe impl Send for Control {}
// Requests may come from several threads at once: the driver takes them one at a time.
unsafe impl Sync for Control {}

fn win32(e: windows::core::Error) -> u32 {
    (e.code().0 as u32) & 0xFFFF
}

impl Control {
    /// Opens the control device. `Err` carries the Win32 error.
    pub fn open() -> Result<Control, u32> {
        let path: Vec<u16> = contract::CONTROL_DEVICE_PATH.encode_utf16().chain(Some(0)).collect();
        let handle = unsafe {
            CreateFileW(
                PCWSTR(path.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_MODE(0),
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        };
        handle.map(Control).map_err(win32)
    }

    /// One request with any input and output bytes. Returns the bytes the
    /// driver said it wrote.
    pub fn raw(&self, code: u32, input: &[u8], output: &mut [u8]) -> Result<u32, u32> {
        let mut got = 0u32;
        let result = unsafe {
            DeviceIoControl(
                self.0,
                code,
                (!input.is_empty()).then_some(input.as_ptr().cast()),
                input.len() as u32,
                (!output.is_empty()).then_some(output.as_mut_ptr().cast()),
                output.len() as u32,
                Some(&mut got),
                None,
            )
        };
        result.map(|_| got).map_err(win32)
    }

    fn call<I: Copy, O: Copy>(&self, code: u32, input: &I) -> Result<O, u32> {
        let mut out = vec![0u8; size_of::<O>()];
        let got = self.raw(code, bytes_of(input), &mut out)?;
        if got as usize != size_of::<O>() {
            return Err(u32::MAX);
        }
        Ok(unsafe { std::ptr::read_unaligned(out.as_ptr().cast::<O>()) })
    }

    pub fn hello(&self, version: u32, epoch_qpc: i64) -> Result<HelloOut, u32> {
        self.call(code::HELLO, &HelloIn { contract_version: version, reserved: 0, epoch_qpc })
    }

    pub fn create(&self, input: &CreateIn) -> Result<u32, u32> {
        self.call::<_, CreateOut>(code::CREATE_ENDPOINT, input).map(|o| o.endpoint)
    }

    pub fn map(&self, endpoint: u32) -> Result<MapOut, u32> {
        self.call(code::MAP_ENDPOINT, &EndpointIn { endpoint })
    }

    pub fn remove(&self, endpoint: u32) -> Result<(), u32> {
        self.raw(code::REMOVE_ENDPOINT, bytes_of(&EndpointIn { endpoint }), &mut []).map(|_| ())
    }

    pub fn remove_all(&self) -> Result<u32, u32> {
        let mut out = [0u8; size_of::<RemoveAllOut>()];
        self.raw(code::REMOVE_ALL, &[], &mut out)?;
        Ok(u32::from_ne_bytes(out))
    }

    pub fn status(&self, endpoint: u32) -> Result<StatusOut, u32> {
        self.call(code::STATUS, &EndpointIn { endpoint })
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// A record's bytes, as the request carries them.
pub fn bytes_of<T: Copy>(value: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts((value as *const T).cast::<u8>(), size_of::<T>()) }
}

pub fn create_in(kind: contract::EndpointKind, key: &str, name: &str) -> CreateIn {
    CreateIn { kind: kind as u32, key: Name::encode(key).expect("a valid key"), name: Name::encode(name).expect("a valid name") }
}

pub fn qpc() -> i64 {
    let mut q = 0i64;
    unsafe {
        let _ = QueryPerformanceCounter(&mut q);
    }
    q
}

pub fn qpc_frequency() -> i64 {
    let mut f = 0i64;
    unsafe {
        let _ = QueryPerformanceFrequency(&mut f);
    }
    f
}

/// Milliseconds between two counter values.
pub fn ms_between(from: i64, to: i64) -> f64 {
    (to - from) as f64 * 1000.0 / qpc_frequency() as f64
}
