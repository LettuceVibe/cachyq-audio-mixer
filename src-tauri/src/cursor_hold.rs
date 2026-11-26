//! Puts the mouse cursor back where a knob turn began (Windows).
//!
//! The page locks the pointer while a knob is turned (Pointer Lock API). On
//! WebView2 the lock hides the cursor but does not keep it still: it keeps
//! moving with the mouse, so when the lock ends it shows up somewhere else.
//! The page asks the shell to note the cursor's place when the press begins,
//! to pin the cursor there while the lock holds (the system clips it to one
//! pixel; the page then reads the mouse's raw movement, which keeps coming),
//! and to release it and set it back when the turn is over. Other platforms keep the
//! pointer in place themselves, so there both calls do nothing.

#[cfg(windows)]
mod imp {
    use std::sync::Mutex;
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{ClipCursor, GetCursorPos, SetCursorPos};

    static NOTED: Mutex<Option<POINT>> = Mutex::new(None);

    pub fn note() {
        let mut p = POINT::default();
        // SAFETY: `p` is a valid POINT for the call to fill in.
        let at = unsafe { GetCursorPos(&mut p) }.ok().map(|_| p);
        *NOTED.lock().unwrap_or_else(|e| e.into_inner()) = at;
    }

    pub fn clip() {
        let at = *NOTED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = at {
            let r = RECT { left: p.x, top: p.y, right: p.x + 1, bottom: p.y + 1 };
            // SAFETY: `r` is a valid RECT for the call.
            let _ = unsafe { ClipCursor(Some(&r)) };
        }
    }

    pub fn unclip() {
        // SAFETY: a null rectangle lifts the clip.
        let _ = unsafe { ClipCursor(None) };
    }

    pub fn restore() {
        let at = NOTED.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(p) = at {
            // SAFETY: plain call with screen coordinates.
            let _ = unsafe { SetCursorPos(p.x, p.y) };
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn note() {}
    pub fn clip() {}
    pub fn unclip() {}
    pub fn restore() {}
}

/// Notes where the cursor is now.
#[tauri::command]
pub fn note_cursor() {
    imp::note();
}

/// Pins the cursor to the place last noted (the system lets it move nowhere).
#[tauri::command]
pub fn clip_cursor() {
    imp::clip();
}

/// Lifts the pin.
#[tauri::command]
pub fn unclip_cursor() {
    imp::unclip();
}

/// Moves the cursor to the place last noted (once; a second call does nothing).
#[tauri::command]
pub fn restore_cursor() {
    imp::restore();
}
