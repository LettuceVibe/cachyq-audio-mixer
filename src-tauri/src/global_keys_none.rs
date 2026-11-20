//! The Easy route's global keys where the shell registers none (chapter 70
//! §3, decision 10: not part of the first Windows release). "Get global
//! keys" answers as it does on a Linux desktop without a portal: not
//! registered, nothing bound, so the page's own in-window listener is the
//! only one. The type names match `global_keys` (the Linux one), which the
//! commands and the setup use.

use cachyq_protocol::EasyRoute;
use serde::Serialize;
use tauri::AppHandle;

/// Whether the desktop took the shortcuts, and which ones it bound.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Status {
    pub portal: bool,
    pub bound: Vec<String>,
}

/// Holds nothing; registers nothing.
pub struct GlobalKeys;

impl GlobalKeys {
    pub fn start(_app: AppHandle, _route: EasyRoute) -> Self {
        log::info!("global keys: not registered on this platform; keys act in the window only");
        GlobalKeys
    }

    pub fn rebind(&self, _route: EasyRoute) {}

    pub fn status(&self) -> Status {
        Status::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answer is the one a Linux desktop without registration gives.
    #[test]
    fn the_status_is_not_registered_and_nothing_bound() {
        let status = Status::default();
        assert!(!status.portal);
        assert!(status.bound.is_empty());
        assert_eq!(serde_json::to_string(&status).unwrap(), r#"{"portal":false,"bound":[]}"#);
    }
}
