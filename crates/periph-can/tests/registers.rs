//! Access rules, counters, state and the cost of an idle node.

mod support;
use periph_can::{Mcmcan, McmcanConfig};
use sim_kernel::{Rate, SimTime};
use sim_periph::{Clock, Ctx, IrqLine, Peripheral, Port, Requester, ResetKind};
use support::*;
use tricore_memory::{BusErrorKind, Width};

const CLC: u32 = 0x8000;
const KRSTCLR: u32 = 0x80EC;
const KRST1: u32 = 0x80F0;
const KRST0: u32 = 0x80F4;
const ACCEN0: u32 = 0x80FC;

fn module(index: u8) -> Rig {
    Rig::bare(McmcanConfig::new(index, index == 0))
}
fn is_unsupported(result: Result<impl Sized, tricore_memory::BusError>) -> bool {
    matches!(
        result.map_err(|e| e.kind),
        Err(BusErrorKind::Unsupported { .. })
    )
}
fn is_denied(result: Result<impl Sized, tricore_memory::BusError>) -> bool {
    matches!(result.map_err(|e| e.kind), Err(BusErrorKind::Denied))
}

/// IfxCan_PinMap has TXD<module><node> and RXD<module><node><input>.
#[test]
fn signal_names_follow_the_pin_map() {
    let can0 = Mcmcan::new(McmcanConfig::new(0, true));
    let can1 = Mcmcan::new(McmcanConfig::new(1, false));
    assert_eq!(can0.port("TXD03"), Some(Port(3)));
    assert_eq!(can0.port("RXD00A"), Some(Port(16)));
    assert_eq!(can0.port("RXD02E"), Some(Port(16 + 16 + 4)));
    assert_eq!(can1.port("TXD13"), Some(Port(3)));
    for name in [
        "TXD13", "TXD04", "TXD0", "TXD00A", "RXD00", "RXD00I", "RXD00AB", "", "TXé",
    ] {
        assert_eq!(can0.port(name), None, "{name}");
    }
    assert_eq!(can0.irq_line("INT15"), Some(IrqLine(15)));
    for name in ["INT16", "INT01", "INT", "SR0"] {
        assert_eq!(can0.irq_line(name), None, "{name}");
    }
}

#[test]
fn the_module_is_closed_until_clc_enables_it() {
    let mut rig = module(0);
    assert_eq!(rig.read(CLC), 3);
    assert!(is_denied(rig.try_read(at(0, CCCR))));
    assert!(is_denied(rig.try_read(0)));
    rig.write(CLC, 0);
    assert_eq!(rig.read(CLC), 0);
    assert_eq!(rig.read(at(0, CCCR)), 1);
    assert!(is_unsupported(rig.try_write(at(0, CCCR), 1)), "no clock");
}

#[test]
fn endinit_guards_the_system_registers() {
    let mut rig = module(0);
    rig.requester = Requester {
        endinit_open: false,
        safety_open: false,
        ..Requester::OPEN
    };
    for register in [CLC, KRST0, KRST1, KRSTCLR, ACCEN0] {
        assert!(is_denied(rig.try_write(register, 0)), "{register:X}");
    }
    assert_eq!(rig.read(CLC), 3);
}

/// `IfxCan_resetModule`.
#[test]
fn kernel_reset_sets_its_status() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.write(0x10, 0x1234_5678);
    rig.write(KRST0, 1);
    assert_eq!(rig.read(KRST0), 1);
    rig.write(KRST1, 1);
    assert_eq!(rig.read(KRST0), 2);
    rig.write(KRSTCLR, 1);
    assert_eq!(rig.read(KRST0), 0);
    assert_eq!(rig.get(0, CCCR), 1);
    assert_eq!(rig.read(MCR), 0);
    assert_eq!(rig.read(0x10), 0x1234_5678, "the RAM keeps its content");
}

/// `IfxCan_ramInit`: a rising RINIT clears the message RAM.
#[test]
fn ram_initialization_clears_the_ram() {
    let mut rig = Rig::new();
    rig.write(0x10, 5);
    let mcr = rig.read(MCR);
    rig.write(MCR, mcr | 3 << 30);
    rig.write(MCR, mcr | 3 << 30 | 1 << 29);
    assert_eq!(rig.read(0x10), 0);
    assert_eq!(rig.read(MCR) >> 28 & 1, 0, "not busy");
}

#[test]
fn each_module_has_its_own_ram_and_registers() {
    let mut rig = module(1);
    rig.init_module();
    rig.write(0x3FFC, 7);
    assert!(is_denied(rig.try_write(0x4000, 7)));
    assert!(is_denied(rig.try_read(0x8034)), "BUFADR is in CAN0 only");
    assert!(is_denied(rig.try_read(at(0, 0x200))), "no TTCAN");
    let mut rig = Rig::new();
    rig.write(0x7FFC, 7);
    assert!(is_unsupported(rig.try_read(at(0, 0x200))));
    assert!(is_denied(rig.try_read(at(1, 0x200))));
}

#[test]
fn bytes_and_halves_reach_their_lanes() {
    let mut rig = Rig::new();
    rig.write(0x20, 0x4433_2211);
    let byte = rig.act(|can, ctx| can.read(0x22, Width::Byte, ctx));
    assert_eq!(byte, Ok(0x33));
    rig.act(|can, ctx| can.write(at(0, GRINT1) + 2, Width::Half, 0xABCD, ctx))
        .expect("write");
    assert_eq!(rig.get(0, GRINT1), 0xABCD_0000);
    let crossing = rig.act(|can, ctx| can.read(at(0, GRINT1) + 1, Width::Half, ctx));
    assert!(is_denied(crossing));
}

#[test]
fn configuration_needs_init_and_cce() {
    let mut rig = Rig::new();
    let reset = rig.get(0, NBTP);
    rig.set(0, NBTP, 0);
    assert_eq!(rig.get(0, NBTP), reset);
    // CCE in the same write as the first INIT has no effect. INIT is set after reset.
    rig.set(0, CCCR, 0);
    rig.set(0, CCCR, 3);
    assert_eq!(rig.get(0, CCCR), 1);
    rig.set(0, CCCR, 3);
    rig.set(0, NBTP, 0);
    assert_eq!(rig.get(0, NBTP), 0);
}

#[test]
fn unmodeled_functions_stop_with_a_name() {
    let mut rig = Rig::new();
    rig.open(0);
    for (register, value) in [
        (0x8034, 1),
        (MCR, 1 << 27),
        (at(0, 0x020), 1 << 18),
        (at(0, NPCR), 1 << 9),
        (at(0, TSCC), 2),
    ] {
        assert!(
            is_unsupported(rig.try_write(register, value)),
            "{register:X}"
        );
    }
    assert!(is_unsupported(rig.try_read(0x8008)));
}

/// 65536 bit times of 2 us are 131 ms.
#[test]
fn the_timestamp_counts_bit_times_and_marks_the_frame() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.configure(0, &[(TSCC, 1)]);
    rig.loop_back(0);
    rig.init_node(1, false);
    rig.configure(1, &[(TSCC, 1)]);
    rig.loop_back(1);
    rig.run_bits(100);
    rig.set(1, TSCV, 0);
    assert_eq!(rig.get(1, TSCV), 0);
    rig.run_bits(50);
    assert_eq!(rig.get(1, TSCV), 50);
    rig.send(0, 0, 0x100, [0; 2]);
    rig.run_bits(150);
    let stamp = rig.read(ram(1) + FIFO0 + 4) & 0xFFFF;
    assert!((50..=52).contains(&stamp), "{stamp}");
    rig.run_bits(65_536 - 201);
    assert_eq!(rig.get(1, IR) >> 16 & 1, 0);
    rig.run_bits(2);
    assert_eq!(rig.get(1, IR) >> 16 & 1, 1);
    assert_eq!(rig.get(1, TSCV), 1);
}

#[test]
fn the_timeout_counter_expires() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.set(0, IE, 1 << 18);
    rig.set(0, GRINT2, 3 << 20);
    rig.configure(0, &[(TOCC, 100 << 16 | 1)]);
    rig.run_bits(40);
    assert_eq!(rig.get(0, TOCV), 60);
    rig.set(0, TOCV, 0);
    assert_eq!(rig.get(0, TOCV), 100);
    rig.run_bits(99);
    assert!(rig.services.is_empty());
    rig.run_bits(2);
    assert_eq!(rig.lines(), [3]);
}

/// Timeout on FIFO 0: it starts with the first message and stops with the last read.
#[test]
fn the_timeout_counter_watches_a_fifo() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.loop_back(0);
    rig.init_node(1, false);
    rig.configure(1, &[(TOCC, 50 << 16 | 2 << 1 | 1)]);
    rig.loop_back(1);
    rig.run_bits(500);
    assert_eq!(rig.get(1, IR) >> 18 & 1, 0, "empty");
    for read in [true, false] {
        rig.send(0, 0, 0x100, [0; 2]);
        rig.wait(200, |rig| rig.get(1, RXF0S) & 0x7F != 0);
        rig.run_bits(30);
        if read {
            assert_eq!(rig.take_fifo0(1), Some(0x100));
        }
        rig.run_bits(100);
        assert_eq!(rig.get(1, IR) >> 18 & 1 != 0, !read);
    }
}

#[test]
fn a_quiet_bus_costs_no_events() {
    let mut rig = Rig::new();
    for node in 0..4 {
        rig.init_node(node, true);
    }
    rig.run_bits(20);
    // One event for each node: the end of the bus integration.
    assert_eq!(rig.events, 4);
    assert!(rig.queue.is_empty());
}

#[test]
fn clock_stop_waits_for_the_node() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.loop_back(0);
    rig.init_node(1, false);
    rig.loop_back(1);
    rig.run_bits(12);
    rig.send(0, 0, 1, [0; 2]);
    rig.modify(0, CCCR, 0, 1 << 4);
    assert_eq!(rig.get(0, CCCR) >> 3 & 1, 0);
    rig.run_bits(150);
    assert_eq!(rig.get(0, CCCR) & 0x19, 0x19, "INIT, CSA and CSR");
    assert_eq!(rig.get(0, TXBTO), 1);
    rig.modify(0, CCCR, 1 << 4, 0);
    rig.modify(0, CCCR, 1, 0);
    assert_eq!(rig.get(0, CCCR) & 0x19, 0);
}

/// A stopped clock freezes the frame on the pin, and the rest follows later.
#[test]
fn a_frame_survives_a_clock_stop() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.loop_back(0);
    rig.init_node(1, false);
    rig.loop_back(1);
    rig.run_bits(12);
    rig.send(0, 0, 0x155, [1, 2]);
    rig.run_bits(50);
    rig.act(|can, ctx| can.clock_changed(Clock::Can, None, ctx));
    assert!(rig.queue.is_empty());
    rig.run_bits(1000);
    rig.act(|can, ctx| can.clock_changed(Clock::Can, Rate::hz(CAN_HZ), ctx));
    rig.run_bits(100);
    assert_eq!(rig.take_fifo0(1), Some(0x155));
}

#[test]
fn a_saved_frame_continues_in_another_instance() {
    let mut rig = Rig::new();
    rig.init_node(0, true);
    rig.loop_back(0);
    rig.init_node(1, true);
    rig.loop_back(1);
    rig.run_bits(12);
    rig.send(0, 0, 0x155, [1, 2]);
    rig.run_bits(50);
    let state = rig.can.save();
    let mut copy = Mcmcan::new(McmcanConfig::new(0, true));
    copy.load(&state).expect("state");
    assert_eq!(copy.save(), state);
    rig.can = copy;
    rig.run_bits(100);
    assert_eq!(rig.take_fifo0(1), Some(0x155));

    let mut other = Mcmcan::new(McmcanConfig::new(1, false));
    assert!(other.load(&state).is_err(), "RAM of another size");
    assert!(other.load(&state[1..]).is_err());
}

#[test]
fn a_ram_area_outside_the_ram_is_reported() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.loop_back(0);
    rig.init_node(1, false);
    rig.configure(1, &[(RXF0C, 4 << 16 | 0xFFF0)]);
    rig.loop_back(1);
    rig.send(0, 0, 1, [0; 2]);
    rig.run_bits(150);
    assert_eq!(rig.unsupported.len(), 1, "{:?}", rig.unsupported);
}

/// No register value may panic.
mod arbitrary_writes {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn never_panic(
            writes in proptest::collection::vec((0u32..0x450, any::<u32>(), 0u64..40), 1..120)
        ) {
            let mut rig = Rig::new();
            rig.init_node(0, true);
            rig.init_node(1, true);
            for (word, value, bits) in writes {
                let _ = rig.try_write(0x8000 + 4 * word, value);
                let _ = rig.try_write(4 * word, value);
                let _ = rig.try_read(0x8000 + 4 * word);
                let _ = rig.can.peek(0x8000 + 4 * word, Width::Word);
                rig.run_bits(bits);
            }
        }

        /// Any configuration, with traffic between two nodes.
        #[test]
        fn configured_nodes_never_panic(
            values in proptest::collection::vec(any::<u32>(), 2 * 20),
            modes in any::<[u32; 2]>(),
            ram in proptest::collection::vec(any::<u32>(), 64),
        ) {
            const CONFIG: [u32; 20] = [
                NBTP, DBTP, TDCR, TSCC, TOCC, GFC, SIDFC, XIDFC, RXF0C, RXF1C, RXBC, RXESC, TXBC,
                TXESC, TXEFC, TXBTIE, TXBCIE, IE, GRINT1, GRINT2,
            ];
            let mut rig = Rig::new();
            for (i, &word) in (0u32..).zip(&ram) {
                rig.write(4 * i, word);
            }
            for node in 0..2 {
                rig.init_node(node, true);
                rig.open(node);
                for (register, value) in CONFIG.iter().zip(&values[20 * node..]) {
                    let _ = rig.try_write(at(node, *register), *value);
                }
                // One short bit time for both, so that frames get through.
                rig.set(node, NBTP, values[0] & 0x0603_0F07);
                rig.set(node, DBTP, values[1] & 0x0081_0733);
                rig.modify(node, CCCR, 0, modes[node] & 0xF3E0);
                rig.close(node);
                rig.loop_back(node);
            }
            rig.run_bits(200);
            for value in &values[..10] {
                for node in 0..2 {
                    let _ = rig.try_write(at(node, TXBAR), *value);
                    let _ = rig.try_write(at(node, TXBCR), *value >> 16);
                    let _ = rig.try_write(at(node, RXF0A), *value & 0x3F);
                }
                rig.run_bits(100);
            }
        }
    }
}

#[test]
fn an_application_reset_releases_the_pins() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.configure(0, &[]);
    rig.open(0);
    rig.modify(0, CCCR, 0, 1 << 7);
    rig.set(0, TEST, 2 << 5);
    assert!(!rig.txd[0], "TEST.TX drives the pin dominant");
    rig.act(|can, ctx| can.reset(ResetKind::Application, ctx));
    assert!(rig.txd[0]);
    let mut ctx = Ctx::new(SimTime::from_ps(0));
    let clc = rig.can.read(CLC, Width::Word, &mut ctx);
    assert_eq!(clc, Ok(3));
}
