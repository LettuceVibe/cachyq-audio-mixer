//! Group L: routes, port matching and reconciling against a fake graph model
//! (chapter 90 §3.3; chapter 20 §7).

use cachyq_engine::linking::*;

fn port(id: u32, node: u32, direction: Direction, channel: &str) -> PortInfo {
    PortInfo { id, node, direction, channel: channel.into() }
}

fn outs(node: u32, list: &[(u32, &str)]) -> Vec<PortInfo> {
    list.iter().map(|&(id, ch)| port(id, node, Direction::Out, ch)).collect()
}

fn ins(node: u32, list: &[(u32, &str)]) -> Vec<PortInfo> {
    list.iter().map(|&(id, ch)| port(id, node, Direction::In, ch)).collect()
}

fn matched(o: &[PortInfo], i: &[PortInfo]) -> Vec<(u32, u32)> {
    let mut m = match_ports(o, i);
    m.sort_unstable();
    m
}

#[test]
fn l01_port_matching_table() {
    // FL, FR → FL, FR
    assert_eq!(matched(&outs(1, &[(10, "FL"), (11, "FR")]), &ins(2, &[(20, "FL"), (21, "FR")])), [(10, 20), (11, 21)]);
    // FR (10), FL (11) → FL (20), FR (21): channel wins over order
    assert_eq!(matched(&outs(1, &[(10, "FR"), (11, "FL")]), &ins(2, &[(20, "FL"), (21, "FR")])), [(10, 21), (11, 20)]);
    // MONO → FL, FR: fan-out
    assert_eq!(matched(&outs(1, &[(10, "MONO")]), &ins(2, &[(20, "FL"), (21, "FR")])), [(10, 20), (10, 21)]);
    // FL only → FL, FR
    assert_eq!(matched(&outs(1, &[(10, "FL")]), &ins(2, &[(20, "FL"), (21, "FR")])), [(10, 20)]);
    // FL, FR → UNK, UNK: index pairing
    assert_eq!(matched(&outs(1, &[(10, "FL"), (11, "FR")]), &ins(2, &[(20, "UNK"), (21, "UNK")])), [(10, 20), (11, 21)]);
    // FL, FR → UNK ×3: counts differ
    assert_eq!(
        matched(&outs(1, &[(10, "FL"), (11, "FR")]), &ins(2, &[(20, "UNK"), (21, "UNK"), (22, "UNK")])),
        Vec::<(u32, u32)>::new()
    );
    // UNK, UNK → UNK, UNK: the accepted cross product
    assert_eq!(
        matched(&outs(1, &[(10, "UNK"), (11, "UNK")]), &ins(2, &[(20, "UNK"), (21, "UNK")])),
        [(10, 20), (10, 21), (11, 20), (11, 21)]
    );
    // FL → nothing
    assert_eq!(matched(&outs(1, &[(10, "FL")]), &[]), Vec::<(u32, u32)>::new());
}

#[test]
fn l02_two_strips_into_one_input() {
    let input = ins(9, &[(90, "FL")]);
    assert_eq!(matched(&outs(1, &[(10, "FL")]), &input), [(10, 90)]);
    assert_eq!(matched(&outs(2, &[(20, "FL")]), &input), [(20, 90)]);
}

#[test]
fn l03_route_set() {
    let mut r = RouteSet::new();
    r.add("a", "b");
    r.add("a", "b");
    assert_eq!(r.len(), 1);
    assert!(r.contains("a", "b"));
    assert!(!r.contains("b", "a"), "(a, b) and (b, a) are two routes");
    r.add("b", "a");
    assert_eq!(r.len(), 2);
    r.remove("a", "b");
    r.remove("b", "a");
    assert!(r.is_empty());
}

/// Node 1 "out" with FL 10 / FR 11; node 2 "in" with FL 20 / FR 21.
fn stereo_model() -> GraphModel {
    let mut m = GraphModel::default();
    m.add_node(1, "out");
    m.add_node(2, "in");
    m.add_port(10, 1, Direction::Out, "FL");
    m.add_port(11, 1, Direction::Out, "FR");
    m.add_port(20, 2, Direction::In, "FL");
    m.add_port(21, 2, Direction::In, "FR");
    m
}

fn routes(list: &[(&str, &str)]) -> RouteSet {
    let mut r = RouteSet::new();
    for (a, b) in list {
        r.add(a, b);
    }
    r
}

fn sorted(mut v: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    v.sort_unstable();
    v
}

#[test]
fn l04_reconcile_against_a_fake_model() {
    let model = stereo_model();
    let mut linker = Linker::new();
    let r = routes(&[("out", "in"), ("out", "missing")]);
    let first = linker.reconcile(&model, &r);
    assert_eq!(sorted(first.create), [(10, 20), (11, 21)], "a route with a missing node creates nothing");
    assert!(first.release.is_empty());
    assert_eq!(sorted(linker.held()), [(10, 20), (11, 21)]);

    let again = linker.reconcile(&model, &r);
    assert_eq!(again, LinkActions::default(), "nothing changed, nothing to do");

    let dropped = linker.reconcile(&model, &RouteSet::new());
    assert_eq!(sorted(dropped.release), [(10, 20), (11, 21)], "held links no longer wanted are dropped");
    assert!(dropped.create.is_empty());
    assert!(linker.held().is_empty());

    // A link already present between the same two ports is not created again.
    let mut with_link = stereo_model();
    with_link.add_link(LinkInfo { id: 99, out_node: 1, out_port: 10, in_node: 2, in_port: 20 });
    let mut fresh = Linker::new();
    let acts = fresh.reconcile(&with_link, &routes(&[("out", "in")]));
    assert_eq!(acts.create, [(11, 21)]);
}

#[test]
fn l05_ports_arriving_one_by_one() {
    let mut m = GraphModel::default();
    m.add_node(1, "out");
    m.add_node(2, "in");
    m.add_port(20, 2, Direction::In, "FL");
    m.add_port(21, 2, Direction::In, "FR");
    let r = routes(&[("out", "in")]);
    let mut linker = Linker::new();
    m.add_port(10, 1, Direction::Out, "FL");
    let a = linker.reconcile(&m, &r);
    assert_eq!(a.create, [(10, 20)], "never FL→FR while FR has not arrived");
    m.add_port(11, 1, Direction::Out, "FR");
    let b = linker.reconcile(&m, &r);
    assert_eq!(b.create, [(11, 21)]);
    assert!(b.release.is_empty());
    assert_eq!(sorted(linker.held()), [(10, 20), (11, 21)]);
}

#[test]
fn l06_negotiation_heals_the_cross_links() {
    let mut m = GraphModel::default();
    m.add_node(1, "out");
    m.add_node(2, "in");
    m.add_port(10, 1, Direction::Out, "UNK");
    m.add_port(11, 1, Direction::Out, "UNK");
    m.add_port(20, 2, Direction::In, "UNK");
    m.add_port(21, 2, Direction::In, "UNK");
    let r = routes(&[("out", "in")]);
    let mut linker = Linker::new();
    assert_eq!(linker.reconcile(&m, &r).create.len(), 4);
    // The input negotiates: its ports now report FL, FR.
    m.remove_global(20);
    m.remove_global(21);
    m.add_port(20, 2, Direction::In, "FL");
    m.add_port(21, 2, Direction::In, "FR");
    let acts = linker.reconcile(&m, &r);
    assert_eq!(sorted(acts.release), [(10, 21), (11, 20)]);
    assert!(acts.create.is_empty());
    assert_eq!(sorted(linker.held()), [(10, 20), (11, 21)]);
}

#[test]
fn l07_removed_ports_and_unannounced_links() {
    let mut m = stereo_model();
    let r = routes(&[("out", "in")]);
    let mut linker = Linker::new();
    linker.reconcile(&m, &r);
    // Nothing announced yet, both ports present: an unrelated removal keeps it.
    m.add_node(7, "other");
    m.remove_global(7);
    assert_eq!(linker.global_removed(7, &m), Removal::Unrelated);
    assert_eq!(linker.held().len(), 2);
    // A port goes away: its link is forgotten, with no destroy request.
    m.remove_global(11);
    assert_eq!(linker.global_removed(11, &m), Removal::Forgotten);
    assert_eq!(linker.held(), [(10, 20)]);
    let acts = linker.reconcile(&m, &r);
    assert!(acts.release.is_empty(), "the server already destroyed it");
    assert!(acts.create.is_empty());
}

#[test]
fn l08_links_removed_by_others_come_back() {
    let mut m = stereo_model();
    let r = routes(&[("out", "in")]);
    let mut linker = Linker::new();
    linker.reconcile(&m, &r);
    let mut next_global = 100;
    for round in 0..5 {
        let g = next_global;
        next_global += 1;
        m.add_link(LinkInfo { id: g, out_node: 1, out_port: 10, in_node: 2, in_port: 20 });
        linker.link_announced(10, 20, g);
        m.remove_global(g); // someone else destroyed it
        assert_eq!(linker.global_removed(g, &m), Removal::RemovedByOther, "round {round}");
        let acts = linker.reconcile(&m, &r);
        assert_eq!(acts.create, [(10, 20)], "round {round}: recreated once");
    }
    // A link the engine dropped itself is not recreated.
    let g = next_global;
    m.add_link(LinkInfo { id: g, out_node: 1, out_port: 11, in_node: 2, in_port: 21 });
    linker.link_announced(11, 21, g);
    let only_left = routes(&[]);
    let acts = linker.reconcile(&m, &only_left);
    assert!(acts.release.contains(&(11, 21)));
    m.remove_global(g);
    assert_ne!(linker.global_removed(g, &m), Removal::RemovedByOther);
    assert!(linker.reconcile(&m, &only_left).create.is_empty());
}
