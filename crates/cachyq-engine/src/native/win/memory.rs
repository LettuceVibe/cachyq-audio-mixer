//! Locking the process's memory into its working set (the
//! `CACHYQ_TEST_LOCK_MEMORY` test switch): a trial of whether Windows
//! leaves locked pages alone when it combines pages of identical content.

use std::ffi::c_void;

use windows::Win32::System::Memory::{
    SetProcessWorkingSetSizeEx, VirtualLock, VirtualQuery, MEMORY_BASIC_INFORMATION, MEM_COMMIT, MEM_PRIVATE,
    PAGE_READWRITE, QUOTA_LIMITS_HARDWS_MAX_DISABLE, QUOTA_LIMITS_HARDWS_MIN_ENABLE,
};
use windows::Win32::System::Threading::GetCurrentProcess;

/// What [`lock_all`] did.
#[derive(Debug, Default, Clone, Copy)]
pub struct Locked {
    /// Regions and bytes locked.
    pub regions: usize,
    pub bytes: usize,
    /// Regions and bytes the system refused to lock.
    pub refused: usize,
    pub refused_bytes: usize,
    /// Whether the working-set minimum could be raised first.
    pub quota_raised: bool,
}

/// Locks every committed, private, read-write region the process has at
/// this moment. Memory committed later is not covered.
pub fn lock_all() -> Locked {
    let mut found: Vec<(usize, usize)> = Vec::new();
    let mut at = 0usize;
    loop {
        let mut info = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: a plain out-parameter of the stated size; any address may be asked about.
        let got = unsafe { VirtualQuery(Some(at as *const c_void), &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) };
        if got == 0 || info.RegionSize == 0 {
            break;
        }
        if info.State == MEM_COMMIT && info.Type == MEM_PRIVATE && info.Protect == PAGE_READWRITE {
            found.push((info.BaseAddress as usize, info.RegionSize));
        }
        match (info.BaseAddress as usize).checked_add(info.RegionSize) {
            Some(next) => at = next,
            None => break,
        }
    }
    let total: usize = found.iter().map(|r| r.1).sum();
    let mut out = Locked::default();
    // The lock quota is the working-set minimum: raise it past what is to be locked.
    let minimum = total + (64 << 20);
    // SAFETY: the pseudo-handle of this process and plain numbers.
    out.quota_raised = unsafe {
        SetProcessWorkingSetSizeEx(
            GetCurrentProcess(),
            minimum,
            minimum + (256 << 20),
            QUOTA_LIMITS_HARDWS_MIN_ENABLE | QUOTA_LIMITS_HARDWS_MAX_DISABLE,
        )
    }
    .is_ok();
    for (base, size) in found {
        // SAFETY: a region the system just reported as committed and
        // read-write; if it was freed since, the call fails and says so.
        if unsafe { VirtualLock(base as *const c_void, size) }.is_ok() {
            out.regions += 1;
            out.bytes += size;
        } else {
            out.refused += 1;
            out.refused_bytes += size;
        }
    }
    out
}
