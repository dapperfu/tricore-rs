use crate::{Drive, NetState, Strength, resolve};
use serde::{Deserialize, Serialize};
use sim_kernel::SimTime;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

macro_rules! handle {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub struct $name(u32);
        impl $name {
            pub fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}
handle!(
    /// A net. Valid only for the graph that created it.
    NetId
);
handle!(
    /// A point where one device terminal, stimulus or component drives and observes a net.
    EndpointId
);
handle!(
    /// A two-terminal connection between nets: a wire, jumper or closed switch.
    LinkId
);
handle!(
    /// An applied fault.
    FaultId
);

/// Where a state is observed. An endpoint with no net, or with a broken wire, is a node of its
/// own and sees only its own contribution, such as a pad's internal pull.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Node {
    Net(NetId),
    Endpoint(EndpointId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Driver {
    Endpoint(EndpointId),
    /// The fault driver of [`Fault::StuckNet`].
    Fault(FaultId),
}

/// Electrical faults. They overlay the graph and never change the configured drives, links or
/// attachments, so removing one restores whatever the graph would be without it.
///
/// Reference: e200-rs requirements PAD-027, PAD-028, PAD-029
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Fault {
    /// Broken wire at an endpoint.
    Disconnect(EndpointId),
    /// Broken wire between two nets.
    OpenLink(LinkId),
    Short(NetId, NetId),
    /// The endpoint's own contribution is replaced by a strong level. The latest one wins.
    StuckEndpoint {
        endpoint: EndpointId,
        high: bool,
    },
    /// A worn or current-limited output: a strong contribution of this endpoint only counts like
    /// a resistor, so any healthy output wins against it. A stuck fault hides this one.
    WeakEndpoint(EndpointId),
    /// Short to a supply: an additional strong driver. It contends with other strong drivers.
    StuckNet {
        net: NetId,
        high: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub node: Node,
    pub before: NetState,
    pub after: NetState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Condition {
    /// Conflicting drivers of equal strength.
    Contention,
    /// A winning driver has an unknown level.
    UnknownDriver,
}

/// A contention or unknown-driver condition that began, changed its drivers, or ended.
/// Isolated endpoints are not reported here: their receiver sees the unresolved value.
///
/// Reference: e200-rs requirements PAD-030
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub time: SimTime,
    /// The affected net. Of several joined nets, the one created first.
    pub net: NetId,
    /// `None` when the condition ended.
    pub condition: Option<Condition>,
    /// The winning drivers, in creation order.
    pub drivers: Vec<Driver>,
}

/// Everything one operation changed at one time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    pub time: SimTime,
    /// Net changes in creation order, then endpoints that moved between nodes.
    pub changes: Vec<Change>,
    pub reports: Vec<Report>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetError {
    DuplicateName(String),
    UnknownNet(NetId),
    UnknownEndpoint(EndpointId),
    UnknownLink(LinkId),
    UnknownFault(FaultId),
    /// The operation is earlier than the previous one.
    InPast {
        last: SimTime,
        requested: SimTime,
    },
    Full,
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateName(n) => write!(f, "electrical name {n:?} is already used"),
            Self::UnknownNet(id) => write!(f, "no net with handle {}", id.0),
            Self::UnknownEndpoint(id) => write!(f, "no endpoint with handle {}", id.0),
            Self::UnknownLink(id) => write!(f, "no link with handle {}", id.0),
            Self::UnknownFault(id) => write!(f, "fault {} is not applied", id.0),
            Self::InPast { last, requested } => {
                write!(
                    f,
                    "net change at {requested} is before the last one at {last}"
                )
            }
            Self::Full => f.write_str("too many electrical items for 32-bit handles"),
        }
    }
}
impl std::error::Error for NetError {}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Net {
    name: String,
    endpoints: BTreeSet<EndpointId>,
    links: BTreeSet<LinkId>,
    /// First net of the joined group this net belongs to.
    group: NetId,
    state: NetState,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Endpoint {
    name: String,
    net: Option<NetId>,
    drive: Drive,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Link {
    name: String,
    ends: (NetId, NetId),
    closed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Named {
    Net(NetId),
    Endpoint(EndpointId),
    Link(LinkId),
}

/// Nets, their endpoints, the links between nets, and the applied faults.
///
/// Names are the stable identifiers. Handles are dense indices in creation order.
///
/// Reference: e200-rs requirements PAD-011, PAD-018, PAD-019, PAD-020, PAD-023
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NetGraph {
    nets: Vec<Net>,
    endpoints: Vec<Endpoint>,
    links: Vec<Link>,
    names: BTreeMap<String, Named>,
    faults: BTreeMap<FaultId, Fault>,
    next_fault: u32,
    /// Nets of each joined group, by first net.
    groups: BTreeMap<NetId, Vec<NetId>>,
    conditions: BTreeMap<NetId, (Condition, Vec<Driver>)>,
    last: SimTime,
}

fn next_id(len: usize) -> Result<u32, NetError> {
    u32::try_from(len).map_err(|_| NetError::Full)
}

impl NetGraph {
    pub fn new() -> Self {
        Self::default()
    }

    fn claim(&mut self, name: &str, item: Named) -> Result<(), NetError> {
        if self.names.contains_key(name) {
            return Err(NetError::DuplicateName(name.to_owned()));
        }
        self.names.insert(name.to_owned(), item);
        Ok(())
    }

    pub fn add_net(&mut self, name: &str) -> Result<NetId, NetError> {
        let id = NetId(next_id(self.nets.len())?);
        self.claim(name, Named::Net(id))?;
        self.nets.push(Net {
            name: name.to_owned(),
            endpoints: BTreeSet::new(),
            links: BTreeSet::new(),
            group: id,
            state: NetState::FLOATING,
        });
        self.groups.insert(id, vec![id]);
        Ok(id)
    }

    /// Adds a released endpoint, on `net` or unconnected.
    pub fn add_endpoint(&mut self, name: &str, net: Option<NetId>) -> Result<EndpointId, NetError> {
        if let Some(n) = net {
            self.net(n)?;
        }
        let id = EndpointId(next_id(self.endpoints.len())?);
        self.claim(name, Named::Endpoint(id))?;
        self.endpoints.push(Endpoint {
            name: name.to_owned(),
            net,
            drive: Drive::Released,
        });
        if let Some(n) = net {
            self.nets[n.index()].endpoints.insert(id);
        }
        Ok(id)
    }

    /// Adds an open link. Close it with [`NetGraph::set_link`].
    pub fn add_link(&mut self, name: &str, a: NetId, b: NetId) -> Result<LinkId, NetError> {
        self.net(a)?;
        self.net(b)?;
        let id = LinkId(next_id(self.links.len())?);
        self.claim(name, Named::Link(id))?;
        self.links.push(Link {
            name: name.to_owned(),
            ends: (a, b),
            closed: false,
        });
        for n in [a, b] {
            self.nets[n.index()].links.insert(id);
        }
        Ok(id)
    }

    /// Gives an endpoint another name, such as a package pin or connector position.
    ///
    /// Reference: e200-rs requirements PAD-004
    pub fn add_alias(&mut self, alias: &str, endpoint: EndpointId) -> Result<(), NetError> {
        self.endpoint(endpoint)?;
        self.claim(alias, Named::Endpoint(endpoint))
    }

    pub fn net_id(&self, name: &str) -> Option<NetId> {
        match self.names.get(name) {
            Some(Named::Net(id)) => Some(*id),
            _ => None,
        }
    }
    /// Finds an endpoint by its name or an alias.
    pub fn endpoint_id(&self, name: &str) -> Option<EndpointId> {
        match self.names.get(name) {
            Some(Named::Endpoint(id)) => Some(*id),
            _ => None,
        }
    }
    pub fn link_id(&self, name: &str) -> Option<LinkId> {
        match self.names.get(name) {
            Some(Named::Link(id)) => Some(*id),
            _ => None,
        }
    }
    pub fn net_name(&self, id: NetId) -> Option<&str> {
        self.nets.get(id.index()).map(|n| n.name.as_str())
    }
    pub fn endpoint_name(&self, id: EndpointId) -> Option<&str> {
        self.endpoints.get(id.index()).map(|e| e.name.as_str())
    }
    pub fn link_name(&self, id: LinkId) -> Option<&str> {
        self.links.get(id.index()).map(|l| l.name.as_str())
    }
    pub fn nets(&self) -> impl Iterator<Item = NetId> + use<> {
        (0..self.nets.len() as u32).map(NetId)
    }
    pub fn endpoints(&self) -> impl Iterator<Item = EndpointId> + use<> {
        (0..self.endpoints.len() as u32).map(EndpointId)
    }
    pub fn faults(&self) -> impl Iterator<Item = (FaultId, Fault)> + '_ {
        self.faults.iter().map(|(id, f)| (*id, *f))
    }

    pub fn net_state(&self, id: NetId) -> Option<NetState> {
        self.nets.get(id.index()).map(|n| n.state)
    }
    /// The state an endpoint observes.
    pub fn endpoint_state(&self, id: EndpointId) -> Option<NetState> {
        self.endpoint(id).ok()?;
        Some(match self.connected_net(id) {
            Some(n) => self.nets[n.index()].state,
            None => resolve([self.effective_drive(id)?]),
        })
    }
    /// The drive the owner set, regardless of faults.
    pub fn drive(&self, id: EndpointId) -> Option<Drive> {
        self.endpoints.get(id.index()).map(|e| e.drive)
    }
    /// The contribution after faults.
    pub fn effective_drive(&self, id: EndpointId) -> Option<Drive> {
        let own = self.drive(id)?;
        let stuck = self.faults.values().rev().find_map(|f| match f {
            Fault::StuckEndpoint { endpoint, high } if *endpoint == id => Some(*high),
            _ => None,
        });
        let weak = |f: &Fault| matches!(f, Fault::WeakEndpoint(e) if *e == id);
        Some(match stuck {
            Some(high) => Drive::strong(high),
            None if self.faults.values().any(weak) => own.limited(Strength::Resistor),
            None => own,
        })
    }
    /// The net an endpoint is attached to, regardless of faults.
    pub fn attached_net(&self, id: EndpointId) -> Option<NetId> {
        self.endpoints.get(id.index())?.net
    }
    /// The net an endpoint reaches, or `None` when unattached or behind a broken wire.
    pub fn connected_net(&self, id: EndpointId) -> Option<NetId> {
        let net = self.attached_net(id)?;
        let broken = |f: &Fault| matches!(f, Fault::Disconnect(e) if *e == id);
        (!self.faults.values().any(broken)).then_some(net)
    }
    /// The endpoints that observe `node`.
    pub fn observers(&self, node: Node) -> impl Iterator<Item = EndpointId> + '_ {
        let (own, net) = match node {
            Node::Endpoint(id) => (Some(id), None),
            Node::Net(id) => (None, self.nets.get(id.index())),
        };
        let on_net = net.into_iter().flat_map(|n| n.endpoints.iter().copied());
        let on_net = on_net.filter(|e| self.connected_net(*e).is_some());
        own.into_iter().chain(on_net)
    }
    /// Nets joined to `id` through closed links and shorts, itself included.
    pub fn joined_nets(&self, id: NetId) -> &[NetId] {
        self.nets
            .get(id.index())
            .and_then(|n| self.groups.get(&n.group))
            .map_or(&[], Vec::as_slice)
    }

    pub fn set_drive(
        &mut self,
        now: SimTime,
        endpoint: EndpointId,
        drive: Drive,
    ) -> Result<Update, NetError> {
        self.set_drives(now, &[(endpoint, drive)])
    }

    /// Changes several drivers at one instant without exposing intermediate states.
    ///
    /// Reference: e200-rs requirements TIME-006, PAD-013
    pub fn set_drives(
        &mut self,
        now: SimTime,
        drives: &[(EndpointId, Drive)],
    ) -> Result<Update, NetError> {
        for (e, _) in drives {
            self.endpoint(*e)?;
        }
        if now >= self.last
            && let Some(update) = self.drive_connected(now, drives)
        {
            return Ok(update);
        }
        let ends: Vec<_> = drives.iter().map(|(e, _)| *e).collect();
        self.mutate(now, &ends, &[], |g| {
            for (e, d) in drives {
                g.endpoints[e.index()].drive = *d;
            }
        })
    }

    /// Purpose: Change drivers without the maps and sets that a change of connections needs.
    /// Rationale: Only the groups of changed drivers can get another state. All nets of a group
    /// have one state, and only the first one has a condition.
    /// Constraints: Changes nothing and returns `None` if a changed endpoint reaches no net.
    /// Requirements: None
    /// Plans: 33@plans/20270101_161436_faster-pins-and-wires.md
    fn drive_connected(&mut self, now: SimTime, drives: &[(EndpointId, Drive)]) -> Option<Update> {
        let mut groups: Vec<NetId> = Vec::new();
        for (e, d) in drives {
            if self.endpoints[e.index()].drive != *d {
                let net = self.connected_net(*e)?;
                groups.push(self.nets[net.index()].group);
            }
        }
        groups.sort_unstable();
        groups.dedup();
        self.last = now;
        for (e, d) in drives {
            self.endpoints[e.index()].drive = *d;
        }
        let mut update = Update {
            time: now,
            changes: Vec::new(),
            reports: Vec::new(),
        };
        for first in &groups {
            let (after, condition) = self.resolve_group(*first);
            self.report(&mut update, *first, condition);
            let before = self.nets[first.index()].state;
            if before == after {
                continue;
            }
            for id in self.groups.get(first).into_iter().flatten() {
                self.nets[id.index()].state = after;
                update.changes.push(Change {
                    node: Node::Net(*id),
                    before,
                    after,
                });
            }
        }
        if groups.len() > 1 {
            update.changes.sort_unstable_by_key(|c| c.node);
        }
        Some(update)
    }

    /// Moves an endpoint to another net, or leaves it unconnected.
    pub fn attach(
        &mut self,
        now: SimTime,
        endpoint: EndpointId,
        net: Option<NetId>,
    ) -> Result<Update, NetError> {
        self.endpoint(endpoint)?;
        if let Some(n) = net {
            self.net(n)?;
        }
        self.mutate(now, &[endpoint], &[], |g| {
            if let Some(old) = g.endpoints[endpoint.index()].net.take() {
                g.nets[old.index()].endpoints.remove(&endpoint);
            }
            g.endpoints[endpoint.index()].net = net;
            if let Some(n) = net {
                g.nets[n.index()].endpoints.insert(endpoint);
            }
        })
    }

    /// Joins (`closed`) or separates the two nets of a link.
    pub fn set_link(
        &mut self,
        now: SimTime,
        link: LinkId,
        closed: bool,
    ) -> Result<Update, NetError> {
        let (a, b) = self.link(link)?.ends;
        self.mutate(now, &[], &[a, b], |g| {
            g.links[link.index()].closed = closed;
        })
    }

    pub fn apply_fault(
        &mut self,
        now: SimTime,
        fault: Fault,
    ) -> Result<(FaultId, Update), NetError> {
        let (ends, nets) = self.fault_scope(fault)?;
        let id = FaultId(self.next_fault);
        let next = self.next_fault.checked_add(1).ok_or(NetError::Full)?;
        let update = self.mutate(now, &ends, &nets, |g| {
            g.next_fault = next;
            g.faults.insert(id, fault);
        })?;
        Ok((id, update))
    }

    pub fn remove_fault(&mut self, now: SimTime, id: FaultId) -> Result<Update, NetError> {
        let fault = *self.faults.get(&id).ok_or(NetError::UnknownFault(id))?;
        let (ends, nets) = self.fault_scope(fault)?;
        self.mutate(now, &ends, &nets, |g| {
            g.faults.remove(&id);
        })
    }

    fn fault_scope(&self, fault: Fault) -> Result<(Vec<EndpointId>, Vec<NetId>), NetError> {
        Ok(match fault {
            Fault::Disconnect(endpoint)
            | Fault::StuckEndpoint { endpoint, .. }
            | Fault::WeakEndpoint(endpoint) => {
                self.endpoint(endpoint)?;
                (vec![endpoint], vec![])
            }
            Fault::OpenLink(l) => {
                let (a, b) = self.link(l)?.ends;
                (vec![], vec![a, b])
            }
            Fault::Short(a, b) => {
                self.net(a)?;
                self.net(b)?;
                (vec![], vec![a, b])
            }
            Fault::StuckNet { net, .. } => {
                self.net(net)?;
                (vec![], vec![net])
            }
        })
    }

    fn net(&self, id: NetId) -> Result<&Net, NetError> {
        self.nets.get(id.index()).ok_or(NetError::UnknownNet(id))
    }
    fn endpoint(&self, id: EndpointId) -> Result<&Endpoint, NetError> {
        self.endpoints
            .get(id.index())
            .ok_or(NetError::UnknownEndpoint(id))
    }
    fn link(&self, id: LinkId) -> Result<&Link, NetError> {
        self.links.get(id.index()).ok_or(NetError::UnknownLink(id))
    }

    /// Purpose: Apply one operation and re-resolve only the joined groups it touches.
    /// `nets` lists the nets whose connections may change.
    fn mutate(
        &mut self,
        now: SimTime,
        ends: &[EndpointId],
        nets: &[NetId],
        apply: impl FnOnce(&mut Self),
    ) -> Result<Update, NetError> {
        if now < self.last {
            return Err(NetError::InPast {
                last: self.last,
                requested: now,
            });
        }
        self.last = now;
        let view = |g: &Self, e: EndpointId| {
            (
                g.connected_net(e),
                g.endpoint_state(e).unwrap_or(NetState::FLOATING),
            )
        };
        let before: BTreeMap<_, _> = ends.iter().map(|e| (*e, view(self, *e))).collect();
        let mut dirty: BTreeSet<NetId> = BTreeSet::new();
        for n in nets
            .iter()
            .copied()
            .chain(before.values().filter_map(|b| b.0))
        {
            dirty.extend(self.joined_nets(n));
        }
        apply(self);
        if !nets.is_empty() {
            self.regroup(&dirty);
        }
        for n in ends.iter().filter_map(|e| self.connected_net(*e)) {
            dirty.extend(self.joined_nets(n));
        }

        let mut update = Update {
            time: now,
            changes: Vec::new(),
            reports: Vec::new(),
        };
        let mut group_state: BTreeMap<NetId, NetState> = BTreeMap::new();
        for id in dirty {
            let group = self.nets[id.index()].group;
            if group == id {
                let (state, condition) = self.resolve_group(id);
                group_state.insert(id, state);
                self.report(&mut update, id, condition);
            } else {
                self.report(&mut update, id, None);
            }
            // The first net of a group has the lowest handle, so it is resolved by now.
            let after = group_state[&group];
            let was = std::mem::replace(&mut self.nets[id.index()].state, after);
            if was != after {
                update.changes.push(Change {
                    node: Node::Net(id),
                    before: was,
                    after,
                });
            }
        }
        for (e, (net, was)) in before {
            let (net_now, after) = view(self, e);
            if (net != net_now || net_now.is_none()) && was != after {
                update.changes.push(Change {
                    node: Node::Endpoint(e),
                    before: was,
                    after,
                });
            }
        }
        Ok(update)
    }

    fn report(
        &mut self,
        update: &mut Update,
        net: NetId,
        condition: Option<(Condition, Vec<Driver>)>,
    ) {
        if self.conditions.get(&net) == condition.as_ref() {
            return;
        }
        let (kind, drivers) = condition.clone().unzip();
        match condition {
            Some(c) => self.conditions.insert(net, c),
            None => self.conditions.remove(&net),
        };
        update.reports.push(Report {
            time: update.time,
            net,
            condition: kind,
            drivers: drivers.unwrap_or_default(),
        });
    }

    /// Recomputes the joined groups of a closed set of nets.
    fn regroup(&mut self, dirty: &BTreeSet<NetId>) {
        let mut left = dirty.clone();
        for n in dirty {
            self.groups.remove(n);
        }
        let mut joins: BTreeMap<NetId, Vec<NetId>> = BTreeMap::new();
        for f in self.faults.values() {
            if let Fault::Short(a, b) = f {
                joins.entry(*a).or_default().push(*b);
                joins.entry(*b).or_default().push(*a);
            }
        }
        let open: BTreeSet<LinkId> = self
            .faults
            .values()
            .filter_map(|f| match f {
                Fault::OpenLink(l) => Some(*l),
                _ => None,
            })
            .collect();
        while let Some(first) = left.pop_first() {
            let mut members = vec![first];
            let mut next = 0;
            while let Some(&n) = members.get(next) {
                next += 1;
                let linked = self.nets[n.index()].links.iter().filter_map(|l| {
                    let link = &self.links[l.index()];
                    let (a, b) = link.ends;
                    (link.closed && !open.contains(l)).then_some(if a == n { b } else { a })
                });
                let shorted = joins.get(&n).into_iter().flatten().copied();
                members.extend(
                    linked
                        .chain(shorted)
                        .filter(|m| left.remove(m))
                        .collect::<Vec<_>>(),
                );
            }
            members.sort_unstable();
            for m in &members {
                self.nets[m.index()].group = first;
            }
            self.groups.insert(first, members);
        }
    }

    /// Every contribution to a joined group.
    fn contributions<'a>(
        &'a self,
        members: &'a [NetId],
    ) -> impl Iterator<Item = (Driver, Drive)> + 'a {
        let ends = members
            .iter()
            .flat_map(|n| &self.nets[n.index()].endpoints)
            .filter(|e| self.connected_net(**e).is_some())
            .filter_map(|e| Some((Driver::Endpoint(*e), self.effective_drive(*e)?)));
        let faults = self.faults.iter().filter_map(|(id, f)| match f {
            Fault::StuckNet { net, high } if members.binary_search(net).is_ok() => {
                Some((Driver::Fault(*id), Drive::strong(*high)))
            }
            _ => None,
        });
        ends.chain(faults)
    }

    fn resolve_group(&self, first: NetId) -> (NetState, Option<(Condition, Vec<Driver>)>) {
        let members = self.joined_nets(first);
        let state = resolve(self.contributions(members).map(|d| d.1));
        let kind = if state.contention {
            Condition::Contention
        } else if state.digital() == Some(crate::Logic::Unknown) {
            Condition::UnknownDriver
        } else {
            return (state, None);
        };
        let mut winners: Vec<Driver> = self
            .contributions(members)
            .filter(|(_, d)| matches!(d, Drive::Active { strength, .. } if Some(*strength) == state.strength))
            .map(|d| d.0)
            .collect();
        winners.sort_unstable();
        (state, Some((kind, winners)))
    }
}
