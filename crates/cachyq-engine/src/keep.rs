//! The keep rule of a whole-mixer change (chapter 20 §11.1).

use cachyq_protocol::{BusId, BusState, StripState};

use crate::modargs::{bus_args, strip_args};

/// The modules of the old mixer that the new one can keep running.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Kept {
    pub strips: Vec<u32>,
    pub buses: Vec<BusId>,
}

/// Which old modules have exactly the argument text a new module would get.
/// With `keep_nothing` (restart engine), none.
pub fn kept_modules(
    old_strips: &[StripState],
    old_buses: &[BusState],
    new_strips: &[StripState],
    new_buses: &[BusState],
    keep_nothing: bool,
) -> Kept {
    if keep_nothing {
        return Kept::default();
    }
    // Node names are part of the text, so equal text means the same id.
    let new_strip_args: Vec<String> = new_strips.iter().map(strip_args).collect();
    let new_bus_args: Vec<String> = new_buses.iter().map(bus_args).collect();
    Kept {
        strips: old_strips.iter().filter(|s| new_strip_args.contains(&strip_args(s))).map(|s| s.id).collect(),
        buses: old_buses.iter().filter(|b| new_bus_args.contains(&bus_args(b))).map(|b| b.id).collect(),
    }
}
