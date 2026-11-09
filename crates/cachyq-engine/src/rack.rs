//! Rack-order bookkeeping on the engine side (chapter 30 §2.7).

use cachyq_protocol::{BusId, RackOrder};

/// Drops unknown ids and repeats from every list (first occurrence kept).
pub fn prune(_order: &RackOrder, _strips: &[u32], _buses: &[BusId]) -> RackOrder {
    todo!("B2: chapter 30 §2.7")
}

/// Removes a strip from the order and from the folded list.
pub fn forget_strip(_order: &mut RackOrder, _id: u32) {
    todo!("B2: chapter 30 §2.7")
}

/// Removes a bus from the order and from the folded list.
pub fn forget_bus(_order: &mut RackOrder, _id: BusId) {
    todo!("B2: chapter 30 §2.7")
}
