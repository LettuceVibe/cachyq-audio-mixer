//! The WebKitGTK DMA-BUF workaround for NVIDIA (chapter 30 §7.11).

use std::fs;
use std::path::Path;

/// The PCI vendor id of NVIDIA, as the DRM sysfs files spell it.
const NVIDIA_VENDOR: &str = "0x10de";

/// The value to give `WEBKIT_DISABLE_DMABUF_RENDERER`, or `None` to leave it
/// as it is. `current` is its value now; `root` is the file-system root to
/// look for the NVIDIA signs under (`/` outside tests).
pub fn dmabuf_override(current: Option<&str>, root: &Path) -> Option<&'static str> {
    // Any value the person set, even an empty one, is theirs.
    if current.is_some() {
        return None;
    }
    has_nvidia(root).then_some("1")
}

fn has_nvidia(root: &Path) -> bool {
    if root.join("proc/driver/nvidia/version").exists() {
        return true;
    }
    let Ok(cards) = fs::read_dir(root.join("sys/class/drm")) else {
        return false;
    };
    cards.flatten().any(|card| {
        fs::read_to_string(card.path().join("device/vendor")).is_ok_and(|v| v.trim().eq_ignore_ascii_case(NVIDIA_VENDOR))
    })
}
