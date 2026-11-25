//! What the control thread's Windows seams share: a place in the
//! multithreaded apartment, and reading the strings COM hands back.
//!
//! The seams are made on whatever thread spawns the engine and used only on
//! the control thread, so each makes its COM objects there, the first time
//! it is called, and keeps them until the control thread drops it.

use windows::core::PWSTR;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED};

/// The calling thread's place in the multithreaded apartment, left again
/// when dropped.
pub struct Apartment {
    entered: bool,
}

impl Apartment {
    pub fn enter() -> Apartment {
        // SAFETY: balanced by CoUninitialize in Drop when it succeeded.
        let entered = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
        Apartment { entered }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.entered {
            // SAFETY: this thread entered the apartment in `enter`.
            unsafe { CoUninitialize() };
        }
    }
}

/// A string COM allocated for the caller: read, then freed.
///
/// # Safety
/// `p` is null or a string from `CoTaskMemAlloc` that nobody else frees.
pub unsafe fn take_string(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    let s = String::from_utf16_lossy(p.as_wide());
    CoTaskMemFree(Some(p.0 as *const _));
    s
}

/// A UTF-16 string with its terminating zero, for a call that wants one.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
