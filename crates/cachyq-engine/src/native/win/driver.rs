//! The driver port on Windows (chapter 70 §1.3, §1.5): the control device
//! `\\.\cachyqvad` and its six requests, contract version 1.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU8, Ordering};

use cachyq_vad_contract as contract;
use contract::{code, CreateIn, CreateOut, EndpointIn, EndpointLayout, HelloIn, HelloOut, MapOut, RemoveAllOut, StatusOut};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_MODE, OPEN_EXISTING};
use windows::Win32::System::IO::DeviceIoControl;

use super::com::wide;
use crate::native::seams::{DriverError, DriverPort, Mapping, OpenError};

/// The Win32 errors the driver's answers arrive as.
pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_PATH_NOT_FOUND: u32 = 3;
pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_NOT_READY: u32 = 21;
pub const ERROR_SHARING_VIOLATION: u32 = 32;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_BUSY: u32 = 170;
pub const ERROR_NOT_ENOUGH_QUOTA: u32 = 1816;

/// What a failed open means to the engine.
pub fn open_error(win32: u32, text: &str) -> OpenError {
    match win32 {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => OpenError::Missing,
        ERROR_SHARING_VIOLATION => OpenError::InUse,
        _ => OpenError::Other(format!("{text} (Win32 {win32})")),
    }
}

/// What a refused request means to the engine.
pub fn request_error(win32: u32, text: &str) -> DriverError {
    match win32 {
        ERROR_BUSY => DriverError::Busy,
        ERROR_INVALID_PARAMETER => DriverError::Refused(format!("invalid parameter (Win32 {win32})")),
        ERROR_NOT_ENOUGH_QUOTA => DriverError::Refused(format!("the endpoint limit is reached (Win32 {win32})")),
        ERROR_NOT_READY => DriverError::Refused(format!("the driver's device is gone (Win32 {win32})")),
        ERROR_INVALID_HANDLE => DriverError::Failed(format!("{text} (Win32 {win32})")),
        _ => DriverError::Refused(format!("{text} (Win32 {win32})")),
    }
}

fn win32_of(e: &windows::core::Error) -> u32 {
    (e.code().0 as u32) & 0xFFFF
}

/// The control handle, while open.
#[derive(Default)]
pub struct WinDriver {
    handle: Option<isize>,
}

impl WinDriver {
    pub fn new() -> WinDriver {
        WinDriver::default()
    }

    fn handle(&self) -> Result<HANDLE, DriverError> {
        self.handle.map(|h| HANDLE(h as *mut c_void)).ok_or_else(|| DriverError::Failed("no handle".into()))
    }

    /// One request. Answers the bytes the driver wrote.
    fn raw(&self, code: u32, input: &[u8], output: &mut [u8]) -> Result<u32, DriverError> {
        let h = self.handle()?;
        let mut got = 0u32;
        // SAFETY: both buffers live through the call and their lengths are
        // passed with them; the request is synchronous.
        let r = unsafe {
            DeviceIoControl(
                h,
                code,
                (!input.is_empty()).then_some(input.as_ptr().cast()),
                input.len() as u32,
                (!output.is_empty()).then_some(output.as_mut_ptr().cast()),
                output.len() as u32,
                Some(&mut got),
                None,
            )
        };
        r.map(|_| got).map_err(|e| request_error(win32_of(&e), &e.message()))
    }

    fn call<I: Copy, O: Copy>(&self, code: u32, input: &I) -> Result<O, DriverError> {
        let mut out = vec![0u8; size_of::<O>()];
        let got = self.raw(code, bytes_of(input), &mut out)?;
        if got as usize != size_of::<O>() {
            return Err(DriverError::Refused(format!("an answer of {got} bytes, not {}", size_of::<O>())));
        }
        // SAFETY: `out` holds exactly one `O`, a plain `repr(C)` record.
        Ok(unsafe { std::ptr::read_unaligned(out.as_ptr().cast::<O>()) })
    }

    /// Whether the open handle would be inherited by a child process (it
    /// must not be: the driver's clean-up follows the last handle).
    pub fn inheritable(&self) -> Option<bool> {
        use windows::Win32::Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT};
        let h = self.handle().ok()?;
        let mut flags = 0u32;
        // SAFETY: `h` is this object's open handle.
        unsafe { GetHandleInformation(h, &mut flags) }.ok()?;
        Some(flags & HANDLE_FLAG_INHERIT.0 != 0)
    }
}

/// A record's bytes, as the request carries them.
fn bytes_of<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: any `repr(C)` record of plain integers can be read as bytes.
    unsafe { std::slice::from_raw_parts((value as *const T).cast::<u8>(), size_of::<T>()) }
}

impl DriverPort for WinDriver {
    fn open(&mut self) -> Result<(), OpenError> {
        if self.handle.is_some() {
            return Ok(());
        }
        let path = wide(contract::CONTROL_DEVICE_PATH);
        // No sharing: the driver allows one handle. No security attributes:
        // the handle is not inheritable.
        // SAFETY: `path` is a zero-terminated UTF-16 string.
        let opened = unsafe {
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
        match opened {
            Ok(h) => {
                self.handle = Some(h.0 as isize);
                Ok(())
            }
            Err(e) => Err(open_error(win32_of(&e), &e.message())),
        }
    }

    fn hello(&mut self, req: &HelloIn) -> Result<HelloOut, DriverError> {
        self.call(code::HELLO, req)
    }

    fn create(&mut self, req: &CreateIn) -> Result<CreateOut, DriverError> {
        self.call(code::CREATE_ENDPOINT, req)
    }

    fn map(&mut self, endpoint: u32) -> Result<Mapping, DriverError> {
        let out: MapOut = self.call(code::MAP_ENDPOINT, &EndpointIn { endpoint })?;
        let len = out.length as usize;
        if len != EndpointLayout::LEN || out.address % contract::PAGE as u64 != 0 {
            return Err(DriverError::Refused(format!(
                "a mapping of {len} bytes at {:#x}, not {} page-aligned bytes",
                out.address,
                EndpointLayout::LEN
            )));
        }
        let base = NonNull::new(out.address as usize as *mut u8).ok_or_else(|| DriverError::Refused("a null mapping".into()))?;
        // Windows enters a page of a new view into this process when it is
        // first used, for writing when it is first written. That costs a
        // page fault each, and it is paid here, on the control thread, so
        // the audio thread's first block with the endpoint pays none.
        for at in (0..len).step_by(contract::PAGE) {
            // SAFETY: the driver mapped `len` writable bytes at `base`, and
            // `at` is below `len`. The driver may write the same byte at any
            // time; an atomic "or" with zero changes nothing and loses none
            // of its writes.
            unsafe {
                AtomicU8::from_ptr(base.as_ptr().add(at)).fetch_or(0, Ordering::Relaxed);
            }
        }
        Ok(Mapping { base, len })
    }

    fn remove(&mut self, endpoint: u32) -> Result<(), DriverError> {
        self.raw(code::REMOVE_ENDPOINT, bytes_of(&EndpointIn { endpoint }), &mut []).map(|_| ())
    }

    fn remove_all(&mut self) -> Result<u32, DriverError> {
        let mut out = [0u8; size_of::<RemoveAllOut>()];
        self.raw(code::REMOVE_ALL, &[], &mut out)?;
        Ok(u32::from_ne_bytes(out))
    }

    fn status(&mut self, endpoint: u32) -> Result<StatusOut, DriverError> {
        self.call(code::STATUS, &EndpointIn { endpoint })
    }

    fn close(&mut self) {
        if let Some(h) = self.handle.take() {
            // SAFETY: the handle was opened by `open` and is closed once.
            unsafe {
                let _ = CloseHandle(HANDLE(h as *mut c_void));
            }
        }
    }
}

impl Drop for WinDriver {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drivers_win32_codes_mean_what_its_notes_say() {
        assert_eq!(open_error(2, "x"), OpenError::Missing);
        assert_eq!(open_error(32, "x"), OpenError::InUse);
        assert!(matches!(open_error(5, "Access is denied."), OpenError::Other(t) if t.contains("Win32 5")));
        assert_eq!(request_error(170, "x"), DriverError::Busy);
        assert!(matches!(request_error(1816, "x"), DriverError::Refused(t) if t.contains("limit")));
        assert!(matches!(request_error(21, "x"), DriverError::Refused(t) if t.contains("gone")));
        assert!(matches!(request_error(87, "x"), DriverError::Refused(t) if t.contains("invalid parameter")));
        assert!(matches!(request_error(6, "x"), DriverError::Failed(_)));
    }

    #[test]
    fn without_the_driver_the_open_says_missing() {
        // On a machine without the driver only; the VM with it installed
        // answers differently, so the check is skipped there.
        if std::env::var("CACHYQ_TEST_DRIVER").as_deref() == Ok("1") {
            return;
        }
        let mut d = WinDriver::new();
        if let Err(e) = d.open() {
            assert_eq!(e, OpenError::Missing);
        } else {
            assert_eq!(d.inheritable(), Some(false), "the control handle is never inherited");
            d.close();
        }
    }
}
