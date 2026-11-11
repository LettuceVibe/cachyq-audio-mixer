//! The toolkit's own resize band is switched off (chapter 30 §7.19).
//!
//! tao (Tauri 2's windowing layer) connects its own motion, press and touch
//! handlers to the GTK top-level of an undecorated window. Inside a band of
//! 5 × the GDK scale factor along every edge, they set an outward resize
//! cursor and start a resize. Only the grips in the outer margin may resize
//! (chapter 50 §5.13; on Linux started by the shell, chapter 30 §7.20), and
//! the band is wider than the margin, so it would reach over the mixer. So
//! the shell's handlers, connected first, answer "stop" for exactly the
//! events tao would act on.
//!
//! These handlers sit on the top-level and see only the events the web view
//! leaves. The band the owner met over the web view was Tauri's own, on the
//! web view itself, which `webview_band` removes (chapter 30 §7.21); this
//! module stays for the events the page leaves unhandled.
//!
//! The band is copied from tao 0.37.2 (the version in `Cargo.lock`):
//! `src/platform_impl/linux/event_loop.rs`, the `WireUpEvents` handlers, which
//! take `border = scale_factor * 5` and call `crate::window::hit_test` with
//! the window's edges. If tao's formula changes, this one follows.

/// The kind of event the top-level saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Motion,
    Press(u32),
    TouchBegin,
    /// A touch update, end or cancel.
    OtherTouch,
    Release,
}

/// The window as tao's handlers check it.
#[derive(Debug, Clone, Copy)]
pub struct Window {
    pub width: i32,
    pub height: i32,
    pub scale: i32,
    pub decorated: bool,
    pub resizable: bool,
    pub maximized: bool,
}

/// The band's width in logical px.
pub fn band(scale: i32) -> i32 {
    scale * 5
}

/// Whether the point (top-level coordinates, logical px) lies in tao's band.
pub fn in_band(w: &Window, x: f64, y: f64) -> bool {
    let (x, y) = (x.trunc() as i32, y.trunc() as i32);
    let b = band(w.scale);
    x < b || x >= w.width - b || y < b || y >= w.height - b
}

/// Whether the shell stops the event: exactly when tao's handler would act.
pub fn stops(w: &Window, kind: Kind, x: f64, y: f64) -> bool {
    if w.decorated || !w.resizable || w.maximized {
        return false;
    }
    matches!(kind, Kind::Motion | Kind::Press(1) | Kind::TouchBegin) && in_band(w, x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: Window = Window { width: 808, height: 428, scale: 2, decorated: false, resizable: true, maximized: false };

    #[test]
    fn p33_the_edge_band() {
        for (x, y) in [(0.0, 200.0), (9.0, 200.0), (9.9, 200.0), (798.0, 200.0), (400.0, 0.0), (400.0, 9.0), (400.0, 418.0)] {
            assert!(stops(&W, Kind::Motion, x, y), "motion at ({x}, {y}) stops");
        }
        for (x, y) in [(10.0, 200.0), (797.9, 200.0), (400.0, 10.0), (400.0, 417.0), (400.0, 200.0)] {
            assert!(!stops(&W, Kind::Motion, x, y), "motion at ({x}, {y}) propagates");
        }
        assert!(stops(&W, Kind::Press(1), 0.0, 200.0));
        assert!(!stops(&W, Kind::Press(3), 0.0, 200.0));
        assert!(stops(&W, Kind::TouchBegin, 803.0, 423.0));
        assert!(!stops(&W, Kind::OtherTouch, 803.0, 423.0));
        assert!(!stops(&W, Kind::Release, 0.0, 200.0));

        let one = Window { scale: 1, ..W };
        assert!(stops(&one, Kind::Motion, 4.0, 200.0));
        assert!(!stops(&one, Kind::Motion, 5.0, 200.0));

        for w in [Window { maximized: true, ..W }, Window { decorated: true, ..W }, Window { resizable: false, ..W }] {
            assert!(!stops(&w, Kind::Motion, 0.0, 200.0), "{w:?}");
        }
    }
}
