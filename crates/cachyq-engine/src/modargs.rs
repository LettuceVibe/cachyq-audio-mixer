//! The argument text of each filter-chain module (chapter 20 §2), and the
//! placeholder sink's properties (chapter 20 §11.2).

use cachyq_protocol::{BusState, StripState};

/// The filter-chain arguments for a strip, as SPA-JSON text.
pub fn strip_args(_strip: &StripState) -> String {
    todo!("B2: chapter 20 §2.1–§2.3")
}

/// The filter-chain arguments for a bus, as SPA-JSON text.
pub fn bus_args(_bus: &BusState) -> String {
    todo!("B2: chapter 20 §2.1, §2.2, §2.4")
}

/// Properties of the placeholder sink, in the order they are given.
pub fn hold_sink_props() -> Vec<(String, String)> {
    todo!("B2: chapter 20 §11.2")
}
