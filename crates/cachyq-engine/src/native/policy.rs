//! The undocumented policy interfaces, detected once and guarded
//! (chapter 70 §2.8).
//!
//! Per-app routing has no cleared source in the first Windows release, so it
//! is unavailable without detection. The takeover's default-endpoint call is
//! detected at start-up; after that every call is checked, a failure marks
//! the takeover unavailable for the rest of the run (logged once), and a call
//! that faults is caught and treated the same way. Nothing here may end the
//! engine.

use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;

use crate::steps::{Availability, PolicyReport};

use super::seams::{PolicyError, PolicyPort, Role};

pub struct Policy {
    port: Box<dyn PolicyPort>,
    report: Arc<PolicyReport>,
}

impl Policy {
    pub fn new(port: Box<dyn PolicyPort>, report: Arc<PolicyReport>) -> Self {
        Policy { port, report }
    }

    /// Detection at start-up, once. `no_policy` is the test switch
    /// `CACHYQ_NO_POLICY=1`: both are reported unavailable.
    pub fn detect(&mut self, no_policy: bool) {
        let build = self.port.windows_build();
        if no_policy {
            log::info!("policy: CACHYQ_NO_POLICY is set");
        }
        let routing = !no_policy
            && panic::catch_unwind(AssertUnwindSafe(|| self.port.routing_available())).unwrap_or_else(|_| {
                log::error!("policy: detecting per-app routing faulted");
                false
            });
        if routing {
            self.report.set_routing(Availability::Available);
            log::info!("policy: per-app routing available on Windows build {build}");
        } else {
            self.report.set_routing(Availability::Unavailable);
            log::info!("policy: per-app routing unavailable on Windows build {build} (moves are remembered and held, not made)");
        }
        let found = if no_policy {
            false
        } else {
            match panic::catch_unwind(AssertUnwindSafe(|| self.port.detect())) {
                Ok(found) => found,
                Err(_) => {
                    log::error!("policy: detecting the default-endpoint interface faulted");
                    false
                }
            }
        };
        if found {
            self.report.set_takeover(Availability::Available);
            log::info!("policy: takeover available on Windows build {build}");
        } else {
            self.report.set_takeover(Availability::Unavailable);
            log::warn!("policy: takeover unavailable on Windows build {build}");
        }
    }

    pub fn routing_available(&self) -> bool {
        self.report.routing() == Availability::Available
    }

    pub fn takeover_available(&self) -> bool {
        self.report.takeover() == Availability::Available
    }

    /// Makes `endpoint_id` the default for each of `roles`. False when the
    /// takeover is unavailable or the call did not work.
    pub fn set_default(&mut self, endpoint_id: &str, roles: &[Role]) -> bool {
        if !self.takeover_available() {
            return false;
        }
        let port = &mut self.port;
        match panic::catch_unwind(AssertUnwindSafe(|| port.set_default(endpoint_id, roles))) {
            Ok(Ok(())) => true,
            Ok(Err(PolicyError::Failed(why))) => {
                self.give_up(&format!("the default-endpoint call failed ({why})"));
                false
            }
            Err(_) => {
                self.give_up("the default-endpoint call faulted");
                false
            }
        }
    }

    /// Marks the takeover unavailable for the rest of the run. Only the
    /// first failure gets here: afterwards no call is made.
    fn give_up(&mut self, what: &str) {
        self.report.set_takeover(Availability::Unavailable);
        log::error!("policy: {what}; the takeover is unavailable for the rest of this run");
    }

    /// Notes a routing command that could not be carried out.
    pub fn routing_asked(&self) {
        self.report.note_routing_asked();
    }
}
