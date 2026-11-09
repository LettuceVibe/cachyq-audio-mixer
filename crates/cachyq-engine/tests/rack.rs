//! Group R, pure part: pruning and forgetting rack-order entries
//! (chapter 90 §3.8; chapter 30 §2.7). R-03 runs the whole engine
//! (`tests/whole_engine.rs`).

use cachyq_engine::rack::{forget_bus, forget_strip, prune};
use cachyq_protocol::{BusId, RackGroup, RackOrder};

#[test]
fn r01_pruning_vector() {
    let (a1, a2, b1, b2) = (BusId::a(1), BusId::a(2), BusId::b(1), BusId::b(2));
    let order = RackOrder {
        groups: vec![RackGroup::Virtual, RackGroup::Virtual, RackGroup::Buses],
        strips: vec![7, 4, 2, 7, 5],
        buses: vec![b2, b1, a2, b2],
        folded_strips: vec![4, 5, 5],
        folded_buses: vec![b1, a1],
    };
    let pruned = prune(&order, &[2, 5, 7], &[a1, a2, b2]);
    assert_eq!(
        pruned,
        RackOrder {
            groups: vec![RackGroup::Virtual, RackGroup::Buses],
            strips: vec![7, 2, 5],
            buses: vec![b2, a2],
            folded_strips: vec![5],
            folded_buses: vec![a1],
        }
    );
}

#[test]
fn r02_forgetting_a_strip_and_a_bus() {
    let (a1, b1) = (BusId::a(1), BusId::b(1));
    let mut order = RackOrder {
        groups: vec![],
        strips: vec![1, 2, 3],
        buses: vec![a1, b1],
        folded_strips: vec![2, 3],
        folded_buses: vec![a1, b1],
    };
    forget_strip(&mut order, 2);
    forget_bus(&mut order, a1);
    assert_eq!(order.strips, vec![1, 3]);
    assert_eq!(order.folded_strips, vec![3]);
    assert_eq!(order.buses, vec![b1]);
    assert_eq!(order.folded_buses, vec![b1]);
}
