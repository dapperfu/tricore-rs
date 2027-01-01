//! Port modules connected to real pads and nets, driven with the sequences of IfxPort.c.
use periph_port::{
    Driver, Family, PadSource, PadSpec, PadType, PortDef, PortModule, SELECT_CONTROLLER,
    build_bank, port_pin, set_supply, sink,
};
use sim_kernel::SimTime;
use sim_nets::{Condition, Drive, Fault, Logic, NetValue, Report};
use sim_pads::{
    BankId, DriveReason, Fabric, FabricUpdate, PadEvent, PadId, PadKind, PadStatus, SignalId,
};
use sim_periph::{Ctx, Effect, Peripheral, Port, Requester, ResetKind};
use std::collections::BTreeMap;
use tricore_memory::Width;

const T: SimTime = SimTime::ZERO;
const H: Drive = Drive::strong(true);
const L: Drive = Drive::strong(false);
const Z: Drive = Drive::Released;
const UP: Drive = Drive::resistor(true);

// IfxPort_Mode
const INPUT_NO_PULL: u32 = 0x00;
const INPUT_PULL_DOWN: u32 = 0x08;
const INPUT_PULL_UP: u32 = 0x10;
const PUSH_PULL: u32 = 0x80;
const OPEN_DRAIN: u32 = 0xC0;
fn alt(n: u32) -> u32 {
    n << 3
}

/// Signal of source `select` of a pin. Pins 0 and 1 share their alternate functions, and pin 1
/// carries the complement.
fn signal(pin: u8, select: u8) -> SignalId {
    let pin = if select > 0 && pin == 1 { 0 } else { pin };
    SignalId(u32::from(select) * 100 + u32::from(pin))
}

fn specs(number: u8, pins: u8) -> Vec<PadSpec> {
    let analog = number == 40;
    (0..pins)
        .map(|pin| PadSpec {
            name: format!("P{number:02}.{pin}"),
            kind: if analog {
                PadKind::InputOnly
            } else {
                PadKind::Drivable
            },
            pad_type: if analog {
                PadType::ClassS
            } else {
                PadType::Fast
            },
            domain: if analog { "VDDM" } else { "VEXT" }.into(),
            analog,
            rgmii_input: false,
            lvds_partner: (number == 13 || number == 21)
                .then(|| format!("P{number:02}.{}", pin ^ 1)),
            sources: (0..=SELECT_CONTROLLER)
                .map(|s| {
                    let source = PadSource {
                        signal: signal(pin, s),
                        complement: pin == 1 && s > 0,
                    };
                    (s, source)
                })
                .collect(),
        })
        .collect()
}

/// What the device crate does: one port, its pads, and the effects carried between them.
struct Rig {
    module: PortModule,
    fabric: Fabric,
    bank: BankId,
    pads: Vec<PadId>,
    specs: Vec<PadSpec>,
    reports: Vec<Report>,
}
impl Rig {
    fn with(def: PortDef, volts: i64) -> Self {
        let (number, pins) = (def.number, 16 - def.pins.leading_zeros() as u8);
        let specs = specs(number, pins);
        let supplies = BTreeMap::from([("VEXT".into(), volts), ("VDDM".into(), 5_000_000)]);
        let bank = build_bank(&specs, &supplies, false).unwrap();
        let pads = specs
            .iter()
            .map(|s| bank.pad_id(&s.name).unwrap())
            .collect();
        let mut fabric = Fabric::new();
        let (bank, _) = fabric.add_bank(T, "mcu", bank).unwrap();
        let mut rig = Rig {
            module: PortModule::new(def),
            fabric,
            bank,
            pads,
            specs,
            reports: Vec::new(),
        };
        rig.run(|m, ctx| m.reset(ResetKind::PowerOn, ctx));
        rig
    }
    fn new(number: u8) -> Self {
        Self::with(
            PortDef::new(Family::Tc37x, number, 0xFFFF).unwrap(),
            5_000_000,
        )
    }
    fn run(&mut self, op: impl FnOnce(&mut PortModule, &mut Ctx)) {
        let mut ctx = Ctx::with_requester(T, Requester::OPEN);
        op(&mut self.module, &mut ctx);
        for effect in ctx.into_effects() {
            let update = match effect {
                Effect::ConfigurePad { pin, config } => {
                    let pad = self.pads[usize::from(pin)];
                    self.fabric.configure(T, self.bank, pad, config)
                }
                Effect::Output { port, drive } => {
                    let id = signal(port.0 as u8, 0);
                    self.fabric.set_signal(T, self.bank, id, drive)
                }
                other => panic!("{other:?}"),
            };
            self.settle(update.unwrap());
        }
    }
    fn settle(&mut self, update: FabricUpdate) {
        self.reports.extend(update.reports);
        for (_, event) in update.pads {
            if let PadEvent::Level { pad, level } = event {
                let pin = self.pads.iter().position(|p| *p == pad).unwrap() as u16;
                let mut ctx = Ctx::new(T);
                self.module.input(Port(pin), level, &mut ctx);
                assert!(ctx.effects().is_empty());
            }
        }
    }
    /// LDMST: one read and one write of the whole word.
    fn ldmst(&mut self, offset: u32, mask: u32, value: u32) {
        self.run(|m, ctx| {
            let old = m.read(offset, Width::Word, ctx).unwrap();
            let new = old & !mask | value & mask;
            m.write(offset, Width::Word, new, ctx).unwrap();
        });
    }
    fn store(&mut self, offset: u32, value: u32) {
        self.run(|m, ctx| m.write(offset, Width::Word, value, ctx).unwrap());
    }
    /// IfxPort_setPinMode, which clears PDISC first on P40.
    fn mode(&mut self, pin: u32, mode: u32) {
        if self.module.def().analog {
            self.ldmst(0x60, 1 << pin, 0);
        }
        let shift = pin % 4 * 8;
        self.ldmst(0x10 + pin / 4 * 4, 0xFF << shift, mode << shift);
    }
    /// IfxPort_setPinState.
    fn high(&mut self, pin: u32) {
        self.store(0x04, 1 << pin);
    }
    fn low(&mut self, pin: u32) {
        self.store(0x04, 1 << 16 << pin);
    }
    fn toggle(&mut self, pin: u32) {
        self.store(0x04, 0x1_0001 << pin);
    }
    /// IfxPort_setPinPadDriver.
    fn pad_driver(&mut self, pin: u32, driver: u32) {
        let shift = pin % 8 * 4;
        self.ldmst(0x40 + pin / 8 * 4, 0xF << shift, driver << shift);
    }
    /// IfxPort_getPinState.
    fn pin(&mut self, pin: u32) -> bool {
        let mut value = 0;
        self.run(|m, ctx| value = m.read(0x24, Width::Word, ctx).unwrap());
        value >> pin & 1 != 0
    }
    fn stop(&mut self, on: bool) {
        self.run(|m, ctx| m.trigger(sink::EMERGENCY_STOP, on, ctx));
    }
    fn alternate(&mut self, pin: u8, select: u8, drive: Drive) {
        let id = signal(pin, select);
        let update = self.fabric.set_signal(T, self.bank, id, drive).unwrap();
        self.settle(update);
    }
    fn ext(&mut self, pin: usize, drive: Drive) {
        let why = DriveReason::Stimulus;
        let pad = self.pads[pin];
        let update = self.fabric.stimulate(T, self.bank, pad, drive, why);
        self.settle(update.unwrap());
    }
    fn status(&self, pin: usize) -> PadStatus {
        let bank = self.fabric.bank(self.bank).unwrap();
        bank.status(self.pads[pin]).unwrap()
    }
    fn net(&self, pin: usize) -> NetValue {
        self.status(pin).net.value
    }
}
fn is(l: Logic) -> NetValue {
    NetValue::Digital(l)
}

/// An LED output that is set, cleared and toggled.
#[test]
fn blink() {
    let mut r = Rig::new(0);
    assert_eq!(r.net(5), is(Logic::High), "pull-up after reset");
    r.high(5);
    r.mode(5, PUSH_PULL);
    for _ in 0..2 {
        assert_eq!((r.net(5), r.pin(5)), (is(Logic::High), true));
        r.low(5);
        assert_eq!((r.net(5), r.pin(5)), (is(Logic::Low), false));
        r.toggle(5);
    }
    // The neighbors still are inputs with pull-up.
    assert_eq!((r.net(4), r.net(6)), (is(Logic::High), is(Logic::High)));
}

#[test]
fn a_button_with_pull_up() {
    let mut r = Rig::new(0);
    r.mode(7, INPUT_PULL_UP);
    assert!(r.pin(7));
    r.ext(7, L);
    assert!(!r.pin(7));
    r.ext(7, Z);
    assert!(r.pin(7));
    r.mode(7, INPUT_PULL_DOWN);
    assert!(!r.pin(7));
    r.mode(7, INPUT_NO_PULL);
    assert_eq!(r.net(7), is(Logic::HighZ));
    assert_eq!(r.status(7).unresolved, Some(is(Logic::HighZ)));
}

/// OUT holds the value of a pin while another function or the input mode is selected.
#[test]
fn alternate_functions_reach_the_pin_only_when_selected() {
    let mut r = Rig::new(33);
    r.high(9);
    for n in 1..=7u8 {
        r.alternate(9, n, L);
        assert_ne!(r.status(9).source, Some(signal(9, n)));
        r.mode(9, PUSH_PULL | alt(n.into()));
        assert_eq!(r.status(9).source, Some(signal(9, n)));
        assert_eq!(r.net(9), is(Logic::Low), "ALT{n}");
        r.alternate(9, n, H);
        assert_eq!(r.net(9), is(Logic::High), "ALT{n}");
        r.alternate(9, n, L);
        r.mode(9, PUSH_PULL);
        assert_eq!(r.net(9), is(Logic::High));
    }
}

#[test]
fn open_drain_needs_the_external_pull() {
    let mut r = Rig::new(15);
    r.high(4);
    r.mode(4, OPEN_DRAIN);
    assert_eq!(r.net(4), is(Logic::HighZ));
    r.ext(4, UP);
    assert!(r.pin(4));
    r.low(4);
    assert!(!r.pin(4));
    // Another open-drain device holds the bus low: no contention, and IN shows it.
    r.high(4);
    r.ext(4, L);
    assert!(!r.pin(4));
    assert!(r.reports.is_empty());
    // The same with an alternate function, as for an I2C data line.
    r.ext(4, UP);
    r.alternate(4, 2, L);
    r.mode(4, OPEN_DRAIN | alt(2));
    assert!(!r.pin(4));
    r.alternate(4, 2, H);
    assert!(r.pin(4));
}

#[test]
fn contention_is_reported_and_visible() {
    let mut r = Rig::new(2);
    r.high(0);
    r.mode(0, PUSH_PULL);
    r.ext(0, L);
    assert_eq!(r.reports[0].condition, Some(Condition::Contention));
    assert!(r.status(0).net.contention);
    assert_eq!(r.status(0).level, Logic::Unknown);
    r.ext(0, Z);
    assert_eq!(r.reports[1].condition, None);
    assert!(r.pin(0));
}

/// A shorted neighbor and a worn driver show in IN, although OUT is right.
#[test]
fn faults_show_in_the_read_back() {
    let mut r = Rig::new(2);
    r.high(0);
    r.mode(0, PUSH_PULL);
    r.mode(1, INPUT_NO_PULL);
    let net = |r: &Rig, pin: usize| r.fabric.net(r.bank, r.pads[pin]).unwrap();
    let short = Fault::Short(net(&r, 0), net(&r, 1));
    let (id, u) = r.fabric.apply_fault(T, short).unwrap();
    r.settle(u);
    assert!(r.pin(1));
    let u = r.fabric.remove_fault(T, id).unwrap();
    r.settle(u);
    let pin = r.fabric.pin(r.bank, r.pads[0]).unwrap();
    let stuck = Fault::StuckEndpoint {
        endpoint: pin,
        high: false,
    };
    let (id, u) = r.fabric.apply_fault(T, stuck).unwrap();
    r.settle(u);
    assert!(!r.pin(0));
    assert_eq!(r.status(0).drive, H);
    let u = r.fabric.remove_fault(T, id).unwrap();
    r.settle(u);
    let (_, u) = r.fabric.apply_fault(T, Fault::WeakEndpoint(pin)).unwrap();
    r.settle(u);
    assert!(r.pin(0));
    r.ext(0, L);
    assert!(!r.pin(0));
}

#[test]
fn emergency_stop_switches_enabled_pins_to_their_reset_state() {
    let mut r = Rig::new(33);
    for pin in [0, 1, 8] {
        r.mode(pin, PUSH_PULL);
    }
    // IfxPort_setESR. P33.8 has no emergency stop.
    r.ldmst(0x50, 1 << 0 | 1 << 8, 1 << 0 | 1 << 8);
    r.stop(true);
    assert_eq!(r.net(0), is(Logic::High), "pull-up");
    assert!(!r.status(0).config.output_enable);
    assert_eq!((r.net(1), r.net(8)), (is(Logic::Low), is(Logic::Low)));
    // IOCR is not considered, and keeps its value.
    r.mode(0, INPUT_PULL_DOWN);
    assert_eq!(r.net(0), is(Logic::High));
    r.mode(0, PUSH_PULL | alt(1));
    r.run(|m, ctx| m.trigger(sink::TRISTATE, true, ctx));
    assert_eq!(r.net(0), is(Logic::HighZ));
    r.alternate(0, 1, L);
    r.stop(false);
    assert_eq!(r.net(0), is(Logic::Low));
}

#[test]
fn emergency_stop_spares_lvds_and_exempt_pins() {
    let mut r = Rig::new(13);
    r.mode(0, PUSH_PULL);
    r.mode(1, PUSH_PULL);
    r.store(0x50, 0b11);
    // IfxPort_setPinModeLVDS: PS, TX_EN, TX_PD = 0.
    r.ldmst(0xA0, 0x4280, 0x0280);
    r.stop(true);
    assert!(matches!(r.net(0), NetValue::Analog(_)));
    r.ldmst(0xA0, 0x0200, 0);
    assert_eq!(r.net(0), is(Logic::High), "stopped in CMOS mode");

    let mut def = PortDef::new(Family::Tc37x, 32, 0xFFFF).unwrap();
    def.stop_exempt = 0b11;
    let mut r = Rig::with(def, 5_000_000);
    r.mode(0, PUSH_PULL);
    r.store(0x50, 0b1);
    r.stop(true);
    assert_eq!(r.net(0), is(Logic::Low));
}

#[test]
fn pdisc_turns_the_digital_pad_off() {
    let mut r = Rig::new(0);
    r.mode(3, PUSH_PULL);
    r.ldmst(0x60, 1 << 3, 1 << 3);
    assert_eq!(r.net(3), is(Logic::HighZ));
    assert!(!r.pin(3));
    r.mode(3, INPUT_PULL_UP);
    assert_eq!(r.net(3), is(Logic::HighZ), "no pull either");
    r.ldmst(0x60, 1 << 3, 0);
    assert!(r.pin(3));
}

/// P40 starts analog. IfxPort_setPinMode enables the digital input next to the ADC channel.
#[test]
fn an_analog_port_pin() {
    let mut r = Rig::new(40);
    r.ext(1, Drive::analog(4_000_000));
    assert_eq!(r.status(1).analog, Some(4_000_000));
    assert!(!r.pin(1));
    r.mode(1, INPUT_NO_PULL);
    // 0.7 of 5 V is 3.5 V.
    assert!(r.pin(1));
    assert_eq!(r.status(1).analog, Some(4_000_000));
    r.ext(1, Drive::analog(1_000_000));
    assert!(!r.pin(1));
    // No output driver exists.
    r.ext(1, Z);
    r.mode(1, PUSH_PULL);
    assert_eq!(r.net(1), is(Logic::HighZ));
}

/// The pull-down diagnosis of the EVADC needs PCSR.SEL and an enabled pad.
#[test]
fn evadc_diagnosis_pulls() {
    let mut r = Rig::new(40);
    r.run(|m, ctx| m.trigger(sink::EVADC_PULL_DOWN + 1, true, ctx));
    r.ldmst(0x64, 1 << 1, 1 << 1);
    assert_eq!(r.net(1), is(Logic::HighZ), "PDISC is set");
    r.ldmst(0x60, 1 << 1, 0);
    assert_eq!(r.net(1), is(Logic::Low));
    r.run(|m, ctx| {
        m.trigger(sink::EVADC_PULL_DOWN + 1, false, ctx);
        m.trigger(sink::EVADC_PULL_UP + 1, true, ctx);
    });
    assert_eq!(r.net(1), is(Logic::High));
    r.ldmst(0x64, 1 << 1, 0);
    assert_eq!(r.net(1), is(Logic::HighZ));
}

#[test]
fn the_smu_overrides_its_pin_while_pcsr_allows_it() {
    let mut r = Rig::new(33);
    r.alternate(8, SELECT_CONTROLLER, H);
    assert_eq!(r.net(8), is(Logic::HighZ));
    r.run(|m, ctx| m.trigger(sink::SMU_OUTPUT, true, ctx));
    assert_eq!(r.net(8), is(Logic::High));
    r.ldmst(0x64, 1 << 8, 0);
    assert_eq!(r.net(8), is(Logic::HighZ));
}

/// 2.5 V between the limits of the automotive level, and above the 2.0 V of TTL.
#[test]
fn the_pad_driver_selects_level_and_strength() {
    let mut r = Rig::new(20);
    r.mode(0, INPUT_NO_PULL);
    // The reset pull-up left the input high, so start from a low level.
    r.ext(0, L);
    r.ext(0, Drive::analog(2_500_000));
    assert!(!r.pin(0));
    assert_eq!(r.status(0).config.drive_strength, 2);
    // ttlSpeed1, then cmosAutomotiveSpeed2.
    r.pad_driver(0, 8);
    assert!(r.pin(0));
    r.pad_driver(0, 1);
    assert_eq!(r.status(0).config.drive_strength, 1);
    // 2.2 V is exactly 0.44 of the supply, the highest low level.
    r.ext(0, Drive::analog(2_200_000));
    assert!(!r.pin(0));
    // Inside the hysteresis the level stays.
    r.ext(0, Drive::analog(3_400_000));
    assert!(!r.pin(0));
    r.ext(0, Drive::analog(3_500_000));
    assert!(r.pin(0));
    r.ext(0, Drive::analog(2_300_000));
    assert!(r.pin(0));
}

#[test]
fn levels_at_3_3_volts() {
    let def = PortDef::new(Family::Tc37x, 20, 0xFFFF).unwrap();
    let mut r = Rig::with(def, 3_300_000);
    r.mode(0, INPUT_NO_PULL);
    // Driver setting, highest low and lowest high level in microvolts: data sheet, table 3-8.
    for (driver, low, high) in [
        (0, 1_386_000, 2_310_000),
        (8, 500_000, 1_400_000),
        (12, 800_000, 2_000_000),
    ] {
        r.pad_driver(0, driver);
        for (uv, want) in [
            (low, false),
            (high - 1, false),
            (high, true),
            (low + 1, true),
            (low, false),
        ] {
            r.ext(0, Drive::analog(uv));
            assert_eq!(r.pin(0), want, "driver {driver}, {uv} uV");
        }
    }
    // The board turns the supply off.
    let specs = r.specs.clone();
    r.ext(0, Z);
    r.mode(0, PUSH_PULL);
    let updates = set_supply(&mut r.fabric, T, r.bank, &specs, "VEXT", 0).unwrap();
    updates.into_iter().for_each(|u| r.settle(u));
    assert_eq!(r.net(0), is(Logic::HighZ));
}

/// P13.0 is the negative line of the pair. VDIFFADJ = 01 is 325 mV around 1.2 V.
#[test]
fn lvds_transmit_and_receive() {
    let mut r = Rig::new(13);
    for pin in [0, 1] {
        r.mode(pin, PUSH_PULL | alt(3));
    }
    r.ldmst(0xA0, 0x4280, 0x0280);
    r.alternate(0, 3, H);
    assert_eq!(r.net(0), NetValue::Analog(1_362_500));
    assert_eq!(r.net(1), NetValue::Analog(1_037_500));

    let mut r = Rig::new(21);
    for pin in [0, 1] {
        r.mode(pin, PUSH_PULL);
    }
    // RX_EN alone must not leave the output drivers on, or they fight the sender.
    r.ldmst(0xA0, 0x0002, 0x0002);
    r.ext(0, Drive::analog(1_362_500));
    r.ext(1, Drive::analog(1_037_500));
    assert_eq!(
        (r.status(0).level, r.status(1).level),
        (Logic::High, Logic::Low)
    );
    r.ext(0, Drive::analog(1_037_500));
    r.ext(1, Drive::analog(1_362_500));
    assert_eq!(
        (r.status(0).level, r.status(1).level),
        (Logic::Low, Logic::High)
    );
}

#[test]
fn builder_errors_and_names() {
    let list = specs(13, 2);
    let none = BTreeMap::new();
    let error = |list: &[PadSpec], supplies| {
        build_bank(list, supplies, false)
            .map(|_| ())
            .unwrap_err()
            .to_string()
    };
    assert_eq!(
        error(&list, &none),
        "pad P13.0 needs the voltage of supply VEXT"
    );
    let supplies = BTreeMap::from([("VEXT".to_owned(), 5_000_000)]);
    assert_eq!(
        error(&list[..1], &supplies),
        "the LVDS partner P13.1 of pad P13.0 does not exist"
    );
    assert_eq!(port_pin("P33.9"), Some((33, 9)));
    assert_eq!(port_pin("P00.16"), None);
    assert_eq!(port_pin("AN11"), None);
}

/// Tables 113 to 115 of the TC37x manual.
#[test]
fn driver_settings() {
    use Driver::*;
    let table = [
        (
            PadType::Slow,
            [Some(Medium), Some(Medium), Some(Medium), Some(Medium)],
        ),
        (
            PadType::Fast,
            [Some(StrongSharp), Some(StrongMedium), Some(Medium), None],
        ),
        (
            PadType::RFast,
            [
                Some(StrongSharp),
                Some(StrongMedium),
                Some(Medium),
                Some(Rgmii),
            ],
        ),
        (PadType::ClassS, [None; 4]),
    ];
    for (pad, want) in table {
        assert_eq!([0, 1, 2, 3].map(|pd| pad.driver(pd)), want, "{pad:?}");
    }
}
