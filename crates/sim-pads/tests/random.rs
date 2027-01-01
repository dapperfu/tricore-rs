//! Random use of two devices that share wires, compared with a full update after each step.
use sim_kernel::SimTime;
use sim_nets::{Drive, EndpointId, Fault, FaultId, LinkId, Logic, Rails, Thresholds};
use sim_pads::{
    BankId, DriveReason, DriverMode, Fabric, FabricUpdate, InputDef, InputId, InputLevel,
    InputSelect, InputSource, Lvds, LvdsElectrical, OutputSource, PadBank, PadConfig, PadDef,
    PadElectrical, PadEvent, PadId, PadKind, Pull, SignalId, UnresolvedPolicy,
};
use std::collections::BTreeMap;

const PADS: u32 = 8;
const SIGNALS: u32 = 6;
const INPUTS: u32 = 6;

struct Random(u64);
impl Random {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 20) % u64::from(n)) as u32
    }
    fn flag(&mut self) -> bool {
        self.below(2) == 1
    }
    fn pick<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.below(all.len() as u32) as usize]
    }
    fn drive(&mut self) -> Drive {
        match self.below(8) {
            0 => Drive::Released,
            1 => Drive::weak(self.flag()),
            2 => Drive::analog(i64::from(self.below(34)) * 100_000),
            _ => Drive::strong(self.flag()),
        }
    }
    fn config(&mut self) -> PadConfig {
        PadConfig {
            select: self.below(4) as u8,
            invert: self.below(4) == 0,
            output_enable: self.flag(),
            input_enable: self.below(4) != 0,
            mode: self.pick(&[
                DriverMode::PushPull,
                DriverMode::PushPull,
                DriverMode::OpenDrain,
                DriverMode::HighZ,
            ]),
            pull_enable: self.flag(),
            pull: self.pick(&[Pull::Up, Pull::Down]),
            hysteresis: self.flag(),
            input_level: self.below(2) as u8,
            lvds: self.pick(&[
                Lvds::Off,
                Lvds::Off,
                Lvds::Transmit { amplitude: 1 },
                Lvds::Receive { terminated: true },
            ]),
            analog_enable: self.below(4) == 0,
            safe_mode_output: self.flag(),
            drive_strength: 0,
            slew: 0,
        }
    }
}

fn limits(low: i64, high: i64) -> Thresholds {
    Thresholds::new(low, high).unwrap()
}

/// Each signal reaches several pads and inputs, and each pad has several signals.
fn bank(r: &mut Random, delays: bool) -> PadBank {
    let mut bank = PadBank::new(delays);
    for n in 0..PADS {
        let source = |k: u32| OutputSource {
            signal: SignalId((n + k) % SIGNALS),
            needs_enable: k == 0,
            complement: k == 2,
        };
        let level = InputLevel {
            thresholds: limits(1_320_000, 1_881_000),
            hysteresis: limits(1_155_000, 2_211_000),
            pull_up_max: 80,
            pull_down_max: 105,
        };
        bank.add_pad(PadDef {
            name: format!("P{n}"),
            kind: if n == PADS - 1 {
                PadKind::Unbonded
            } else {
                PadKind::Drivable
            },
            domain: "VEXT".into(),
            electrical: PadElectrical {
                levels: BTreeMap::from([(0, level)]),
                rails: Rails {
                    low: 0,
                    high: 3_300_000,
                },
                lvds: Some(LvdsElectrical {
                    offset: 1_200_000,
                    swing: [200_000, 300_000, 400_000, 500_000],
                    thresholds: limits(-100_000, 100_000),
                }),
                analog: n % 2 == 0,
                filter: u64::from(n % 3) * 4,
                input_delay: 3,
                output_delay: 5,
                unresolved: r.pick(&[
                    UnresolvedPolicy::Unknown,
                    UnresolvedPolicy::Low,
                    UnresolvedPolicy::Hold,
                ]),
                disabled_level: Logic::Unknown,
            },
            reset: PadConfig::default(),
            sources: (0..3).map(|k| (k as u8, source(k))).collect(),
            fault_drive: false,
        })
        .unwrap();
    }
    let pads: Vec<PadId> = bank.pads().collect();
    bank.add_pair(pads[0], pads[1]).unwrap();
    for n in 0..INPUTS {
        let pad = |k: u32| InputSource::Pad(pads[((n + k) % PADS) as usize]);
        let sources = [pad(0), pad(1), InputSource::Signal(SignalId(n % SIGNALS))];
        bank.add_input(InputDef {
            name: format!("I{n}"),
            reset: InputSelect::default(),
            sources: (0..).zip(sources).collect(),
        })
        .unwrap();
    }
    bank
}

/// Two devices, and what the test may do with them.
struct Rig {
    f: Fabric,
    banks: Vec<BankId>,
    pads: Vec<PadId>,
    inputs: Vec<InputId>,
    links: Vec<LinkId>,
    faults: Vec<FaultId>,
    wakes: Vec<(SimTime, BankId, PadId)>,
}

impl Rig {
    fn new(r: &mut Random, delays: bool) -> Self {
        let mut f = Fabric::new();
        let mut add = |r: &mut Random, name| {
            let bank = bank(r, delays);
            f.add_bank(SimTime::ZERO, name, bank).unwrap().0
        };
        let banks = vec![add(r, "a"), add(r, "b")];
        let bank = f.bank(banks[0]).unwrap();
        let pads = bank.pads().collect::<Vec<_>>();
        let names = (0..INPUTS).map(|n| bank.input_id(&format!("I{n}")).unwrap());
        let inputs = names.collect();
        let links = (0..PADS as usize - 1)
            .map(|n| {
                let end = |bank, pad: usize| f.net(banks[bank], pads[pad]).unwrap();
                let (a, b) = (end(0, n), end(1, n / 2));
                f.nets_mut().add_link(&format!("w{n}"), a, b).unwrap()
            })
            .collect();
        Rig {
            f,
            banks,
            pads,
            inputs,
            links,
            faults: Vec::new(),
            wakes: Vec::new(),
        }
    }

    fn step(&mut self, r: &mut Random, now: SimTime) -> FabricUpdate {
        let (bank, pad) = (r.pick(&self.banks), r.pick(&self.pads));
        let bonded = self.pads[r.below(PADS - 1) as usize];
        let f = &mut self.f;
        match r.below(20) {
            0..=8 => f.set_signal(now, bank, SignalId(r.below(SIGNALS)), r.drive()),
            9..=11 => f.configure(now, bank, pad, r.config()),
            12..=13 => f.stimulate(now, bank, bonded, r.drive(), DriveReason::Stimulus),
            14 => {
                let select = InputSelect {
                    select: r.below(4) as u8,
                    invert: r.flag(),
                };
                f.select_input(now, bank, r.pick(&self.inputs), select)
            }
            15 => {
                let link = r.pick(&self.links);
                let update = f.nets_mut().set_link(now, link, r.flag()).unwrap();
                f.propagate(update)
            }
            16 => {
                // Several drivers at one instant, some of them more than once.
                let pins: Vec<EndpointId> = f.nets().endpoints().collect();
                let ext = |e: &EndpointId| f.nets().endpoint_name(*e).unwrap().ends_with(":ext");
                let pins: Vec<EndpointId> = pins.into_iter().filter(ext).collect();
                let drives: Vec<_> = (0..4).map(|_| (r.pick(&pins), r.drive())).collect();
                let update = f.nets_mut().set_drives(now, &drives).unwrap();
                f.propagate(update)
            }
            17 if self.faults.len() < 3 => {
                let (endpoint, high) = (f.pin(bank, pad).unwrap(), r.flag());
                let net = f.net(bank, bonded).unwrap();
                let fault = match r.below(5) {
                    0 => Fault::Disconnect(endpoint),
                    1 => Fault::StuckEndpoint { endpoint, high },
                    2 => Fault::WeakEndpoint(endpoint),
                    3 => Fault::StuckNet { net, high },
                    _ => Fault::Short(net, f.net(self.banks[0], self.pads[0]).unwrap()),
                };
                f.apply_fault(now, fault).map(|(id, update)| {
                    self.faults.push(id);
                    update
                })
            }
            17 | 18 if !self.faults.is_empty() => {
                let n = r.below(self.faults.len() as u32) as usize;
                f.remove_fault(now, self.faults.swap_remove(n))
            }
            18 => f.set_safe_mode(now, bank, r.flag()),
            _ if r.below(40) == 0 => f.reset(now, bank),
            _ => f.set_signal(now, bank, SignalId(r.below(SIGNALS)), r.drive()),
        }
        .unwrap()
    }

    /// Purpose: Find an update that a short path has left out.
    /// Rationale: To give a pad, an input or an endpoint the setting that it has updates it in
    /// full, and that must change nothing.
    /// Requirements: None
    /// Plans: 34@plans/20270101_161436_faster-pins-and-wires.md
    fn check(&self, now: SimTime) {
        let mut full = self.f.clone();
        let quiet =
            |u: &FabricUpdate| u.changes.is_empty() && u.reports.is_empty() && u.pads.is_empty();
        for end in self.f.nets().endpoints() {
            let net = self.f.nets().attached_net(end);
            let update = full.nets_mut().attach(now, end, net).unwrap();
            assert!(update.changes.is_empty() && update.reports.is_empty());
        }
        for bank in &self.banks {
            let pads = self.f.bank(*bank).unwrap();
            for pad in &self.pads {
                let status = pads.status(*pad).unwrap();
                let seen = self
                    .f
                    .nets()
                    .endpoint_state(self.f.pin(*bank, *pad).unwrap());
                assert_eq!(Some(status.net), seen);
                let update = full.configure(now, *bank, *pad, status.config).unwrap();
                assert!(quiet(&update), "{} {update:?}", status.name);
            }
            for input in &self.inputs {
                let select = pads.input_select(*input).unwrap();
                let update = full.select_input(now, *bank, *input, select).unwrap();
                assert!(quiet(&update), "{update:?}");
            }
        }
    }
}

/// Runs random steps and gives each update to `see`.
fn run(seed: u64, steps: u32, see: &mut dyn FnMut(&Rig, SimTime, &FabricUpdate)) {
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut rig = Rig::new(&mut r, seed.is_multiple_of(2));
    let mut now = SimTime::ZERO;
    for _ in 0..steps {
        let until = SimTime(now.0 + u64::from(r.below(6)));
        // Delayed changes come at their time.
        while let Some(n) = (0..rig.wakes.len())
            .filter(|n| rig.wakes[*n].0 <= until)
            .min_by_key(|n| rig.wakes[*n])
        {
            let (at, bank, pad) = rig.wakes.remove(n);
            now = now.max(at);
            let update = rig.f.wake(now, bank, pad).unwrap();
            rig.note(&update);
            see(&rig, now, &update);
        }
        now = until;
        let update = rig.step(&mut r, now);
        rig.note(&update);
        see(&rig, now, &update);
    }
}

impl Rig {
    fn note(&mut self, update: &FabricUpdate) {
        for (bank, event) in &update.pads {
            if let PadEvent::Wake { pad, at } = event {
                self.wakes.push((*at, *bank, *pad));
            }
        }
    }
}

/// Requirements: None
/// Plans: 34@plans/20270101_161436_faster-pins-and-wires.md
#[test]
fn short_paths_leave_nothing_out() {
    let (mut changes, mut reports, mut inputs) = (0, 0, 0);
    for seed in 1..=40 {
        run(seed, 250, &mut |rig, now, update| {
            changes += update.changes.len();
            reports += update.reports.len();
            let input = |e: &&(BankId, PadEvent)| matches!(e.1, PadEvent::Input { .. });
            inputs += update.pads.iter().filter(input).count();
            rig.check(now);
        });
    }
    assert!(
        changes > 3000 && reports > 1000 && inputs > 1000,
        "{changes} {reports} {inputs}"
    );
}
