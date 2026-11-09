//! The keep rule of a whole-mixer change (chapter 20 §11.1).

use cachyq_protocol::{BusId, BusState, StripState};

/// The modules of the old mixer that the new one can keep running.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Kept {
    pub strips: Vec<u32>,
    pub buses: Vec<BusId>,
}

/// Which old modules have exactly the argument text a new module would get.
/// With `keep_nothing` (restart engine), none.
pub fn kept_modules(
    _old_strips: &[StripState],
    _old_buses: &[BusState],
    _new_strips: &[StripState],
    _new_buses: &[BusState],
    _keep_nothing: bool,
) -> Kept {
    todo!("B2: chapter 20 §11.1")
}
