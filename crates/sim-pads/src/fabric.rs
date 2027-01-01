use crate::bank::{PadBank, PadError, PadEvent};
use crate::config::{
    DriveReason, InputId, InputSelect, PadConfig, PadElectrical, PadId, PadKind, SignalId,
};
use serde::{Deserialize, Serialize};
use sim_kernel::SimTime;
use sim_nets::{
    Change, Drive, EndpointId, Fault, FaultId, NetGraph, NetId, NetState, Report, Update,
};
use std::collections::BTreeMap;

/// The pads of one device in a [`Fabric`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct BankId(u32);

impl BankId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// Everything one operation changed at one time, settled.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FabricUpdate {
    pub time: SimTime,
    pub changes: Vec<Change>,
    pub reports: Vec<Report>,
    pub pads: Vec<(BankId, PadEvent)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Bank {
    pads: PadBank,
    pins: Vec<EndpointId>,
    /// Where external stimulus drives. `None` for an unbonded pad.
    stimulus: Vec<Option<EndpointId>>,
}

/// One net graph with the pads of every device on it.
///
/// Each bonded pad gets the net `<device>.<pad>` with the endpoints `<device>.<pad>:pad` and
/// `<device>.<pad>:ext`. Boards connect pads by linking these nets. An unbonded pad has only the
/// first endpoint, on no net.
///
/// Reference: e200-rs requirements PAD-001, PAD-003, PAD-018, PAD-020, PAD-021, TIME-006
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Fabric {
    nets: NetGraph,
    banks: Vec<Bank>,
    owners: BTreeMap<EndpointId, (BankId, PadId)>,
}

impl Fabric {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a device and applies the reset configuration of its pads. With an empty device name
    /// the nets have the plain names of the pads.
    pub fn add_bank(
        &mut self,
        now: SimTime,
        device: &str,
        pads: PadBank,
    ) -> Result<(BankId, FabricUpdate), PadError> {
        let id = BankId(u32::try_from(self.banks.len()).map_err(|_| PadError::Full)?);
        let mut bank = Bank {
            pins: Vec::new(),
            stimulus: Vec::new(),
            pads,
        };
        for pad in bank.pads.pads() {
            let def = bank.pads.def(pad).ok_or(PadError::UnknownPad(pad))?;
            let name = match device {
                "" => def.name.clone(),
                _ => format!("{device}.{}", def.name),
            };
            let net = match def.kind {
                PadKind::Unbonded => None,
                _ => Some(self.nets.add_net(&name)?),
            };
            let pin = self.nets.add_endpoint(&format!("{name}:pad"), net)?;
            let ext = net.map(|n| self.nets.add_endpoint(&format!("{name}:ext"), Some(n)));
            bank.pins.push(pin);
            bank.stimulus.push(ext.transpose()?);
            self.owners.insert(pin, (id, pad));
        }
        self.banks.push(bank);
        let update = self.reset(now, id)?;
        Ok((id, update))
    }

    pub fn nets(&self) -> &NetGraph {
        &self.nets
    }
    /// For adding nets, links and endpoints. Pass the update of any operation that returns one
    /// to [`Fabric::propagate`], or the pads miss it.
    pub fn nets_mut(&mut self) -> &mut NetGraph {
        &mut self.nets
    }
    pub fn bank(&self, id: BankId) -> Option<&PadBank> {
        self.banks.get(id.index()).map(|b| &b.pads)
    }
    /// The endpoint of a pad, for faults and diagnosis.
    pub fn pin(&self, bank: BankId, pad: PadId) -> Option<EndpointId> {
        self.banks.get(bank.index())?.pins.get(pad.index()).copied()
    }

    /// The net of a bonded pad, for shorts and for links to other parts of a board.
    pub fn net(&self, bank: BankId, pad: PadId) -> Option<NetId> {
        self.nets.attached_net(self.pin(bank, pad)?)
    }

    /// Applies an electrical fault, such as `Fault::WeakEndpoint(pin)` or a short between two
    /// nets, and settles every pad that sees it.
    pub fn apply_fault(
        &mut self,
        now: SimTime,
        fault: Fault,
    ) -> Result<(FaultId, FabricUpdate), PadError> {
        let (id, update) = self.nets.apply_fault(now, fault)?;
        Ok((id, self.propagate(update)?))
    }
    pub fn remove_fault(&mut self, now: SimTime, id: FaultId) -> Result<FabricUpdate, PadError> {
        let update = self.nets.remove_fault(now, id)?;
        self.propagate(update)
    }

    pub fn reset(&mut self, now: SimTime, bank: BankId) -> Result<FabricUpdate, PadError> {
        self.apply(now, bank, |b| b.reset(now))
    }
    pub fn configure(
        &mut self,
        now: SimTime,
        bank: BankId,
        pad: PadId,
        config: PadConfig,
    ) -> Result<FabricUpdate, PadError> {
        self.apply(now, bank, |b| b.configure(now, pad, config))
    }
    pub fn set_electrical(
        &mut self,
        now: SimTime,
        bank: BankId,
        pad: PadId,
        electrical: PadElectrical,
    ) -> Result<FabricUpdate, PadError> {
        self.apply(now, bank, |b| b.set_electrical(now, pad, electrical))
    }
    pub fn select_input(
        &mut self,
        now: SimTime,
        bank: BankId,
        input: InputId,
        config: InputSelect,
    ) -> Result<FabricUpdate, PadError> {
        self.apply(now, bank, |b| b.select_input(input, config))
    }
    pub fn set_signal(
        &mut self,
        now: SimTime,
        bank: BankId,
        signal: SignalId,
        drive: Drive,
    ) -> Result<FabricUpdate, PadError> {
        self.apply(now, bank, |b| b.set_signal(now, signal, drive))
    }
    pub fn set_safe_mode(
        &mut self,
        now: SimTime,
        bank: BankId,
        on: bool,
    ) -> Result<FabricUpdate, PadError> {
        self.apply(now, bank, |b| b.set_safe_mode(now, on))
    }
    pub fn wake(
        &mut self,
        now: SimTime,
        bank: BankId,
        pad: PadId,
    ) -> Result<FabricUpdate, PadError> {
        self.apply(now, bank, |b| b.wake(now, pad))
    }

    /// Drives a pad from outside, or releases it with [`Drive::Released`]. The device's own
    /// contribution is untouched.
    ///
    /// Reference: e200-rs requirements PAD-018, PAD-031
    pub fn stimulate(
        &mut self,
        now: SimTime,
        bank: BankId,
        pad: PadId,
        drive: Drive,
        reason: DriveReason,
    ) -> Result<FabricUpdate, PadError> {
        let b = self.banks.get(bank.index()).ok_or(PadError::UnknownBank)?;
        if drive != Drive::Released {
            b.pads.check_external_drive(pad, reason)?;
        }
        let ext = b
            .stimulus
            .get(pad.index())
            .ok_or(PadError::UnknownPad(pad))?;
        let Some(ext) = *ext else {
            // No pin exists, so not even a fault model can drive it.
            b.pads.check_external_drive(pad, DriveReason::Stimulus)?;
            return Err(PadError::UnknownPad(pad));
        };
        let update = self.nets.set_drive(now, ext, drive)?;
        self.propagate(update)
    }

    /// Passes net changes to the input side of every pad that observes them.
    pub fn propagate(&mut self, update: Update) -> Result<FabricUpdate, PadError> {
        let mut out = FabricUpdate {
            time: update.time,
            changes: Vec::new(),
            reports: Vec::new(),
            pads: Vec::new(),
        };
        self.deliver(update, Vec::with_capacity(8), &mut out)?;
        Ok(out)
    }

    /// Shows the settled nets to `pins` and to every pad whose view changed, once each.
    fn deliver(
        &mut self,
        update: Update,
        mut pins: Vec<EndpointId>,
        out: &mut FabricUpdate,
    ) -> Result<(), PadError> {
        for c in &update.changes {
            pins.extend(self.nets.observers(c.node));
        }
        pins.sort_unstable();
        pins.dedup();
        let mut events = Vec::new();
        for pin in pins {
            let Some(&(bank, pad)) = self.owners.get(&pin) else {
                continue;
            };
            let state = self.nets.endpoint_state(pin).unwrap_or(NetState::FLOATING);
            let owner = &mut self.banks[bank.index()].pads;
            // An input change never changes a drive, so one pass settles everything.
            owner.show(update.time, pad, state, &mut events)?;
            out.pads.extend(events.drain(..).map(|e| (bank, e)));
        }
        out.changes.extend(update.changes);
        out.reports.extend(update.reports);
        Ok(())
    }

    fn apply(
        &mut self,
        now: SimTime,
        id: BankId,
        op: impl FnOnce(&mut PadBank) -> Result<Vec<PadEvent>, PadError>,
    ) -> Result<FabricUpdate, PadError> {
        let bank = self
            .banks
            .get_mut(id.index())
            .ok_or(PadError::UnknownBank)?;
        // Rejects a time in the past before the pads change.
        self.nets.set_drives(now, &[])?;
        let events = op(&mut bank.pads)?;
        let drives: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                PadEvent::Drive { pad, drive } => Some((bank.pins[pad.index()], *drive)),
                _ => None,
            })
            .collect();
        let mut out = FabricUpdate {
            time: now,
            changes: Vec::new(),
            reports: Vec::new(),
            pads: events.into_iter().map(|e| (id, e)).collect(),
        };
        if !drives.is_empty() {
            let update = self.nets.set_drives(now, &drives)?;
            let pins = drives.iter().map(|d| d.0).collect();
            self.deliver(update, pins, &mut out)?;
        }
        Ok(out)
    }
}
