//! The running Windows build, for the policy detection's log line (chapter
//! 70 §2.8). The default-endpoint call itself is made by the helper process
//! (`native::helper_policy`); this crate does not link `com-policy-config`.

/// The running Windows build, from the registry value Windows keeps it in.
pub fn windows_build() -> u32 {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_build_is_read() {
        assert!(windows_build() >= 22000, "Windows 11 or later: {}", windows_build());
    }
}
