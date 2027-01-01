use proptest::prelude::*;
use sim_kernel::SimTime;
use sim_nets::{
    Condition, Drive, Driver, EndpointId, Fault, FaultId, LinkId, Logic, NetError, NetGraph, NetId,
    NetState, Node, Strength, resolve,
};
use std::collections::BTreeSet;

const T0: SimTime = SimTime::ZERO;
const L: Drive = Drive::strong(false);
const H: Drive = Drive::strong(true);

fn t(ps: u64) -> SimTime {
    SimTime(ps)
}
fn level(g: &NetGraph, n: NetId) -> Logic {
    g.net_state(n).unwrap().digital().unwrap()
}

struct Two {
    g: NetGraph,
    a: NetId,
    b: NetId,
    ea: EndpointId,
    eb: EndpointId,
    wire: LinkId,
}
fn two() -> Two {
    let mut g = NetGraph::new();
    let a = g.add_net("a").unwrap();
    let b = g.add_net("b").unwrap();
    let ea = g.add_endpoint("ea", Some(a)).unwrap();
    let eb = g.add_endpoint("eb", Some(b)).unwrap();
    let wire = g.add_link("wire", a, b).unwrap();
    Two {
        g,
        a,
        b,
        ea,
        eb,
        wire,
    }
}

/// Reference: e200-rs requirements PAD-011, PAD-018
#[test]
fn releasing_a_stimulus_uncovers_the_other_driver() {
    let mut g = NetGraph::new();
    let n = g.add_net("n").unwrap();
    let mcu = g.add_endpoint("mcu", Some(n)).unwrap();
    let ext = g.add_endpoint("ext", Some(n)).unwrap();
    g.set_drive(T0, mcu, Drive::weak(true)).unwrap();
    g.set_drive(T0, ext, L).unwrap();
    assert_eq!(level(&g, n), Logic::Low);
    assert_eq!(g.drive(mcu), Some(Drive::weak(true)));
    g.set_drive(T0, ext, Drive::Released).unwrap();
    assert_eq!(level(&g, n), Logic::High);
}

/// Reference: e200-rs requirements PAD-014, PAD-030
#[test]
fn contention_is_reported_with_time_and_drivers() {
    let Two {
        mut g,
        a,
        ea,
        eb,
        wire,
        ..
    } = two();
    g.set_link(T0, wire, true).unwrap();
    g.set_drive(t(5), ea, H).unwrap();
    let u = g.set_drive(t(7), eb, L).unwrap();
    assert_eq!(u.reports.len(), 1);
    assert_eq!(u.reports[0].time, t(7));
    assert_eq!(u.reports[0].net, a);
    assert_eq!(u.reports[0].condition, Some(Condition::Contention));
    assert_eq!(
        u.reports[0].drivers,
        [Driver::Endpoint(ea), Driver::Endpoint(eb)]
    );
    let u = g.set_drive(t(9), eb, L).unwrap();
    assert!(u.changes.is_empty() && u.reports.is_empty());
    let u = g.set_drive(t(9), eb, H).unwrap();
    assert_eq!(u.reports[0].condition, None);
    assert_eq!(level(&g, a), Logic::High);
}

/// Reference: e200-rs requirements PAD-019, PAD-020, PAD-027
#[test]
fn links_join_and_separate_nets() {
    let Two {
        mut g,
        a,
        b,
        ea,
        eb,
        wire,
    } = two();
    g.set_drive(T0, ea, H).unwrap();
    assert_eq!(level(&g, b), Logic::HighZ);
    let u = g.set_link(t(1), wire, true).unwrap();
    assert_eq!(u.changes.len(), 1);
    assert_eq!(u.changes[0].node, Node::Net(b));
    assert_eq!(g.joined_nets(b), [a, b]);
    assert_eq!(g.endpoint_state(eb).unwrap().digital(), Some(Logic::High));
    let u = g.set_drive(t(2), ea, L).unwrap();
    let nodes: Vec<_> = u.changes.iter().map(|c| c.node).collect();
    assert_eq!(nodes, [Node::Net(a), Node::Net(b)]);
    let (f, u) = g.apply_fault(t(3), Fault::OpenLink(wire)).unwrap();
    assert_eq!(u.changes.len(), 1);
    assert_eq!(level(&g, b), Logic::HighZ);
    g.remove_fault(t(4), f).unwrap();
    assert_eq!(level(&g, b), Logic::Low);
    g.set_link(t(5), wire, false).unwrap();
    assert_eq!(level(&g, b), Logic::HighZ);
}

/// Reference: e200-rs requirements PAD-027
#[test]
fn a_disconnected_endpoint_sees_only_itself() {
    let mut g = NetGraph::new();
    let n = g.add_net("n").unwrap();
    let pad = g.add_endpoint("pad", Some(n)).unwrap();
    let ext = g.add_endpoint("ext", Some(n)).unwrap();
    g.set_drive(T0, pad, Drive::weak(true)).unwrap();
    g.set_drive(T0, ext, L).unwrap();
    let (f, u) = g.apply_fault(t(1), Fault::Disconnect(pad)).unwrap();
    // The net stays Low; only the pad's own view moves to its pull-up.
    assert_eq!(u.changes.len(), 1);
    assert_eq!(u.changes[0].node, Node::Endpoint(pad));
    assert_eq!(g.endpoint_state(pad).unwrap().digital(), Some(Logic::High));
    assert!(g.observers(Node::Net(n)).eq([ext]));
    // Drives keep being recorded behind the broken wire.
    let u = g.set_drive(t(2), pad, Drive::weak(false)).unwrap();
    assert_eq!(u.changes[0].node, Node::Endpoint(pad));
    let u = g.remove_fault(t(3), f).unwrap();
    assert_eq!(u.changes.len(), 1);
    assert_eq!(u.changes[0].node, Node::Endpoint(pad));
    assert_eq!(g.endpoint_state(pad), g.net_state(n));
}

/// A worn output still drives a free net, loses against a healthy output, and fights a resistor.
#[test]
fn a_weak_driver_drives_alone_but_loses_against_a_healthy_one() {
    let mut g = NetGraph::new();
    let n = g.add_net("n").unwrap();
    let pad = g.add_endpoint("pad", Some(n)).unwrap();
    let other = g.add_endpoint("other", Some(n)).unwrap();
    g.set_drive(T0, pad, H).unwrap();
    let (weak, _) = g.apply_fault(t(1), Fault::WeakEndpoint(pad)).unwrap();
    assert_eq!(level(&g, n), Logic::High);
    assert_eq!(g.drive(pad), Some(H));
    g.set_drive(t(2), other, L).unwrap();
    assert_eq!(level(&g, n), Logic::Low);
    g.set_drive(t(3), other, Drive::resistor(false)).unwrap();
    assert_eq!(level(&g, n), Logic::Unknown);
    g.set_drive(t(4), other, Drive::weak(false)).unwrap();
    assert_eq!(level(&g, n), Logic::High);
    g.set_drive(t(5), other, L).unwrap();
    g.remove_fault(t(6), weak).unwrap();
    assert_eq!(level(&g, n), Logic::Unknown);
}

/// Reference: e200-rs requirements PAD-028, PAD-029
#[test]
fn stuck_faults_overlay_and_restore() {
    let mut g = NetGraph::new();
    let n = g.add_net("n").unwrap();
    let pad = g.add_endpoint("pad", Some(n)).unwrap();
    g.set_drive(T0, pad, L).unwrap();
    let stuck = Fault::StuckEndpoint {
        endpoint: pad,
        high: true,
    };
    let (high, _) = g.apply_fault(t(1), stuck).unwrap();
    assert_eq!(level(&g, n), Logic::High);
    assert_eq!(g.drive(pad), Some(L));
    let (rail, u) = g
        .apply_fault(
            t(2),
            Fault::StuckNet {
                net: n,
                high: false,
            },
        )
        .unwrap();
    assert_eq!(level(&g, n), Logic::Unknown);
    assert_eq!(
        u.reports[0].drivers,
        [Driver::Endpoint(pad), Driver::Fault(rail)]
    );
    g.remove_fault(t(3), high).unwrap();
    assert_eq!(level(&g, n), Logic::Low);
    g.remove_fault(t(4), rail).unwrap();
    g.set_drive(t(5), pad, Drive::Released).unwrap();
    assert_eq!(level(&g, n), Logic::HighZ);
    assert_eq!(
        g.remove_fault(t(6), rail),
        Err(NetError::UnknownFault(rail))
    );
}

/// Reference: e200-rs requirements PAD-004
#[test]
fn names_are_unique_and_aliases_resolve() {
    let Two { mut g, a, ea, .. } = two();
    g.add_alias("J1.3", ea).unwrap();
    assert_eq!(g.endpoint_id("J1.3"), Some(ea));
    assert_eq!(g.endpoint_name(ea), Some("ea"));
    assert_eq!(g.net_id("a"), Some(a));
    assert_eq!(g.net_id("ea"), None);
    assert_eq!(
        g.add_net("J1.3"),
        Err(NetError::DuplicateName("J1.3".into()))
    );
    g.set_drive(t(5), ea, H).unwrap();
    assert!(matches!(
        g.set_drive(t(4), ea, L),
        Err(NetError::InPast { .. })
    ));
}

#[derive(Clone, Debug)]
enum Op {
    Drive(usize, Drive),
    /// Several drivers at one instant. The last one of an endpoint counts.
    Drives(Vec<(usize, Drive)>),
    Link(usize, bool),
    Attach(usize, Option<usize>),
    Fault(u8, usize, usize, bool),
    Unfault(usize),
}
const NETS: usize = 6;
const ENDS: usize = 9;
const LINKS: usize = 6;

fn any_drive() -> impl Strategy<Value = Drive> {
    prop_oneof![
        Just(Drive::Released),
        any::<bool>().prop_map(Drive::strong),
        any::<bool>().prop_map(Drive::weak),
        any::<bool>().prop_map(Drive::resistor),
        (0..3i64).prop_map(Drive::analog),
        Just(Drive::Active {
            level: sim_nets::Level::Unknown,
            strength: Strength::Weak
        }),
    ]
}
fn any_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (0..ENDS, any_drive()).prop_map(|(e, d)| Op::Drive(e, d)),
        3 => proptest::collection::vec((0..ENDS, any_drive()), 0..5).prop_map(Op::Drives),
        2 => (0..LINKS, any::<bool>()).prop_map(|(l, c)| Op::Link(l, c)),
        1 => (0..ENDS, proptest::option::of(0..NETS)).prop_map(|(e, n)| Op::Attach(e, n)),
        2 => (0..6u8, 0..ENDS, 0..NETS, any::<bool>())
            .prop_map(|(k, a, b, h)| Op::Fault(k, a, b, h)),
        2 => (0..8usize).prop_map(Op::Unfault),
    ]
}

/// Plain restatement of the graph, resolved from nothing after every step.
#[derive(Clone)]
struct Model {
    drives: Vec<Drive>,
    homes: Vec<Option<usize>>,
    links: Vec<(usize, usize, bool)>,
    faults: Vec<(FaultId, Fault)>,
}
impl Model {
    fn drive(&self, e: usize) -> Drive {
        let stuck = self.faults.iter().rev().find_map(|(_, f)| match f {
            Fault::StuckEndpoint { endpoint, high } if endpoint.index() == e => Some(*high),
            _ => None,
        });
        let weak = |f: &(FaultId, Fault)| matches!(f.1, Fault::WeakEndpoint(x) if x.index() == e);
        match (stuck, self.drives[e]) {
            (Some(high), _) => Drive::strong(high),
            (
                None,
                Drive::Active {
                    level,
                    strength: Strength::Strong,
                },
            ) if self.faults.iter().any(weak) => Drive::Active {
                level,
                strength: Strength::Resistor,
            },
            (None, own) => own,
        }
    }
    fn home(&self, e: usize) -> Option<usize> {
        let cut = |f: &(FaultId, Fault)| matches!(f.1, Fault::Disconnect(x) if x.index() == e);
        self.homes[e].filter(|_| !self.faults.iter().any(cut))
    }
    fn nets(&self) -> Vec<NetState> {
        let mut color: Vec<usize> = (0..NETS).collect();
        let mut join = |a: usize, b: usize| {
            let (from, to) = (color[a], color[b]);
            for c in color.iter_mut().filter(|c| **c == from) {
                *c = to;
            }
        };
        for (i, (a, b, closed)) in self.links.iter().enumerate() {
            let cut = |f: &(FaultId, Fault)| matches!(f.1, Fault::OpenLink(l) if l.index() == i);
            if *closed && !self.faults.iter().any(cut) {
                join(*a, *b);
            }
        }
        for (_, f) in &self.faults {
            if let Fault::Short(a, b) = f {
                join(a.index(), b.index());
            }
        }
        (0..NETS)
            .map(|n| {
                let ends = (0..ENDS)
                    .filter(|e| self.home(*e).is_some_and(|h| color[h] == color[n]))
                    .map(|e| self.drive(e));
                let rails = self.faults.iter().filter_map(|(_, f)| match f {
                    Fault::StuckNet { net, high } if color[net.index()] == color[n] => {
                        Some(Drive::strong(*high))
                    }
                    _ => None,
                });
                resolve(ends.chain(rails))
            })
            .collect()
    }
    fn view(&self, e: usize, nets: &[NetState]) -> NetState {
        self.home(e)
            .map_or_else(|| resolve([self.drive(e)]), |n| nets[n])
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    /// Incremental resolution equals full resolution, and each update names exactly what changed.
    /// Reference: e200-rs requirements PAD-013, PAD-020, PAD-027, PAD-028, PAD-029, SNAP-001
    #[test]
    fn incremental_equals_full(ops in proptest::collection::vec(any_op(), 1..60)) {
        let mut g = NetGraph::new();
        let nets: Vec<_> = (0..NETS).map(|i| g.add_net(&format!("n{i}")).unwrap()).collect();
        let ends: Vec<_> = (0..ENDS)
            .map(|i| g.add_endpoint(&format!("e{i}"), Some(nets[i % NETS])).unwrap())
            .collect();
        let ring: Vec<_> = (0..LINKS).map(|i| (i, (i + 1) % NETS, false)).collect();
        let links: Vec<_> = ring.iter().enumerate()
            .map(|(i, (a, b, _))| g.add_link(&format!("l{i}"), nets[*a], nets[*b]).unwrap())
            .collect();
        let mut m = Model {
            drives: vec![Drive::Released; ENDS],
            homes: (0..ENDS).map(|i| Some(i % NETS)).collect(),
            links: ring,
            faults: vec![],
        };
        for (step, op) in ops.into_iter().enumerate() {
            let now = t(step as u64);
            let old_nets = m.nets();
            let old = m.clone();
            let update = match op {
                Op::Drive(e, d) => { m.drives[e] = d; g.set_drive(now, ends[e], d).unwrap() }
                Op::Drives(all) => {
                    for (e, d) in &all { m.drives[*e] = *d; }
                    let all: Vec<_> = all.iter().map(|(e, d)| (ends[*e], *d)).collect();
                    g.set_drives(now, &all).unwrap()
                }
                Op::Link(l, c) => { m.links[l].2 = c; g.set_link(now, links[l], c).unwrap() }
                Op::Attach(e, n) => {
                    m.homes[e] = n;
                    g.attach(now, ends[e], n.map(|n| nets[n])).unwrap()
                }
                Op::Fault(k, a, b, high) => {
                    let fault = match k {
                        0 => Fault::Disconnect(ends[a]),
                        1 => Fault::OpenLink(links[a % LINKS]),
                        2 => Fault::Short(nets[a % NETS], nets[b]),
                        3 => Fault::StuckEndpoint { endpoint: ends[a], high },
                        4 => Fault::WeakEndpoint(ends[a]),
                        _ => Fault::StuckNet { net: nets[b], high },
                    };
                    let (id, u) = g.apply_fault(now, fault).unwrap();
                    m.faults.push((id, fault));
                    u
                }
                Op::Unfault(i) => {
                    if m.faults.is_empty() { continue; }
                    let (id, _) = m.faults.remove(i % m.faults.len());
                    g.remove_fault(now, id).unwrap()
                }
            };
            let new_nets = m.nets();
            for i in 0..NETS {
                prop_assert_eq!(g.net_state(nets[i]).unwrap(), new_nets[i]);
            }
            let changed: Vec<_> = update.changes.iter()
                .filter_map(|c| match c.node { Node::Net(n) => Some(n.index()), _ => None })
                .collect();
            let want: Vec<_> = (0..NETS).filter(|i| old_nets[*i] != new_nets[*i]).collect();
            prop_assert_eq!(changed, want);
            // Every endpoint whose view changed is told, and with the right value.
            let mut told = BTreeSet::new();
            for c in &update.changes {
                for e in g.observers(c.node) {
                    prop_assert_eq!(c.after, g.endpoint_state(e).unwrap());
                    told.insert(e.index());
                }
            }
            for (e, end) in ends.iter().enumerate() {
                let (before, after) = (old.view(e, &old_nets), m.view(e, &new_nets));
                prop_assert_eq!(g.endpoint_state(*end).unwrap(), after);
                prop_assert!(before == after || told.contains(&e), "endpoint {} not told", e);
            }
        }
        // A snapshot round trip keeps every bit and later behavior.
        let bytes = postcard::to_stdvec(&g).unwrap();
        let mut back: NetGraph = postcard::from_bytes(&bytes).unwrap();
        prop_assert_eq!(&postcard::to_stdvec(&back).unwrap(), &bytes);
        let end = t(1_000);
        for (id, _) in m.faults.drain(..) {
            prop_assert_eq!(g.remove_fault(end, id).unwrap(), back.remove_fault(end, id).unwrap());
        }
        // With every fault removed, only the configured graph remains.
        for (i, want) in m.nets().into_iter().enumerate() {
            prop_assert_eq!(g.net_state(nets[i]).unwrap(), want);
        }
    }
}
