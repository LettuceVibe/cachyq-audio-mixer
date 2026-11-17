//! The WebKitGTK rendering settings for NVIDIA (chapter 30 §7.11; revised
//! by owner request, 2026-11-17).
//!
//! The first workaround turned WebKitGTK's DMA-BUF renderer off
//! (`WEBKIT_DISABLE_DMABUF_RENDERER=1`). On NVIDIA that blanks the
//! transparent window on hover. The settings tested on an NVIDIA machine
//! under Wayland (2026-11, the owner's hand-patched bundle) keep the DMA-BUF
//! renderer, pass its frames through shared memory, and paint with Skia on
//! the CPU to keep the read-back cost down. Each variable the person already
//! set, even to an empty value, is left alone; other GPUs get nothing.

use std::fs;
use std::path::Path;

/// The PCI vendor id of NVIDIA, as the DRM sysfs files spell it.
const NVIDIA_VENDOR: &str = "0x10de";

/// The variables set on NVIDIA and their values, in the order they are set.
pub const NVIDIA_ENV: [(&str, &str); 3] = [
    ("WEBKIT_DISABLE_DMABUF_RENDERER", "0"),
    ("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1"),
    ("WEBKIT_SKIA_ENABLE_CPU_RENDERING", "1"),
];

/// The variables to set, with their values. `current` gives the present value
/// of a variable (`None` when unset); `root` is the file-system root to look
/// for the NVIDIA signs under (`/` outside tests). Empty on other GPUs.
pub fn env_overrides(current: impl Fn(&str) -> Option<String>, root: &Path) -> Vec<(&'static str, &'static str)> {
    if !has_nvidia(root) {
        return Vec::new();
    }
    NVIDIA_ENV.into_iter().filter(|(name, _)| current(name).is_none()).collect()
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
