//! The WebKitGTK DMA-BUF workaround for NVIDIA (chapter 30 §7.11).

use std::path::Path;

/// The value to give `WEBKIT_DISABLE_DMABUF_RENDERER`, or `None` to leave it
/// as it is. `current` is its value now; `root` is the file-system root to
/// look for the NVIDIA signs under (`/` outside tests).
pub fn dmabuf_override(_current: Option<&str>, _root: &Path) -> Option<&'static str> {
    todo!("B3: chapter 30 §7.11")
}
