//! Rack-order bookkeeping on the engine side (chapter 30 §2.7).

use cachyq_protocol::{BusId, RackOrder};

/// Keeps the first occurrence of each item that `keep` accepts.
fn dedup_keep<T: PartialEq + Copy>(items: &[T], keep: impl Fn(&T) -> bool) -> Vec<T> {
    let mut out: Vec<T> = Vec::with_capacity(items.len());
    for x in items {
        if keep(x) && !out.contains(x) {
            out.push(*x);
        }
    }
    out
}

/// Drops unknown ids and repeats from every list (first occurrence kept).
pub fn prune(order: &RackOrder, strips: &[u32], buses: &[BusId]) -> RackOrder {
    RackOrder {
        groups: dedup_keep(&order.groups, |_| true),
        strips: dedup_keep(&order.strips, |s| strips.contains(s)),
        buses: dedup_keep(&order.buses, |b| buses.contains(b)),
        folded_strips: dedup_keep(&order.folded_strips, |s| strips.contains(s)),
        folded_buses: dedup_keep(&order.folded_buses, |b| buses.contains(b)),
    }
}

/// Removes a strip from the order and from the folded list.
pub fn forget_strip(order: &mut RackOrder, id: u32) {
    order.strips.retain(|&s| s != id);
    order.folded_strips.retain(|&s| s != id);
}

/// Removes a bus from the order and from the folded list.
pub fn forget_bus(order: &mut RackOrder, id: BusId) {
    order.buses.retain(|&b| b != id);
    order.folded_buses.retain(|&b| b != id);
}
