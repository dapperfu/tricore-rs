use serde::{Deserialize, Serialize};

/// Devices whose port registers are known from their user manual appendix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Family {
    /// TC33x and TC32x.
    Tc33x,
    Tc36x,
    Tc37x,
    Tc38x,
    /// TC39x, B step.
    Tc39x,
}

/// Who takes over a pin when its PCSR.SEL bit is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Controller {
    /// The EVADC may switch the pulls for its pull-down and multiplexer diagnostics.
    Evadc,
    /// Fast RGMII, RMII or MII output of the Ethernet module.
    Ethernet,
    /// The standby controller drives and configures the pin.
    Scr,
    /// The SMU may override the configuration of its fault signaling pin.
    Smu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LvdsKind {
    Receive,
    Transmit,
    /// Only the pad supply bit exists.
    Supply,
}

/// One LPCR register and the pad pair it controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LvdsControl {
    /// The x of LPCRx.
    pub index: u8,
    pub kind: LvdsKind,
    /// Both pins of the pair.
    pub pins: (u8, u8),
}

/// What one port module of a device implements. Masks have one bit per pin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortDef {
    pub number: u8,
    /// Pins with register bits. This is the port width, not the set of pins on the package.
    pub pins: u16,
    /// Pins on the package. The startup software leaves the others disabled in PDISC.
    pub bonded: u16,
    /// Inputs shared with the EVADC (P40, P41): analog after startup.
    pub analog: bool,
    /// Pins without an output driver.
    pub input_only: u16,
    /// Pins that come out of reset in tri-state even when HWCFG6 selects pull-ups.
    pub no_reset_pull: u16,
    /// Pins with an ESR bit.
    pub stop_bits: u16,
    /// Pins that emergency stop cannot switch off although their ESR bit exists. Add P32.0 and
    /// P32.1 on a board that uses the EVRC regulator.
    pub stop_exempt: u16,
    /// Pins with a PCSR.SEL bit, by the module that the bit selects.
    pub controllers: Vec<(Controller, u16)>,
    pub lvds: Vec<LvdsControl>,
    /// ID.MODREV. The manuals give no value, so this is 1, the first revision.
    pub revision: u8,
}

const ALL: u16 = 0xFFFF;
const ETHERNET: u16 = 0b0101_1111;
const SCR: u16 = !(1 << 8);
const SMU: u16 = 1 << 8;

const TC33X: &[(u8, u8)] = &[
    (0, 16),
    (2, 12),
    (10, 12),
    (11, 16),
    (13, 4),
    (14, 12),
    (15, 12),
    (20, 16),
    (21, 8),
    (22, 8),
    (23, 8),
    (32, 8),
    (33, 16),
    (34, 4),
    (40, 12),
];
const TC36X: &[(u8, u8)] = &[
    (0, 16),
    (2, 12),
    (10, 12),
    (11, 16),
    (12, 4),
    (13, 4),
    (14, 12),
    (15, 12),
    (20, 16),
    (21, 8),
    (22, 4),
    (23, 8),
    (32, 8),
    (33, 16),
    (40, 12),
];
const TC37X: &[(u8, u8)] = &[
    (0, 16),
    (1, 8),
    (2, 12),
    (10, 12),
    (11, 16),
    (12, 4),
    (13, 4),
    (14, 12),
    (15, 12),
    (20, 16),
    (21, 8),
    (22, 12),
    (23, 8),
    (32, 8),
    (33, 16),
    (34, 8),
    (40, 16),
];
/// The TC38x has the ports of the TC39x.
const TC39X: &[(u8, u8)] = &[
    (0, 16),
    (1, 16),
    (2, 16),
    (10, 16),
    (11, 16),
    (12, 4),
    (13, 16),
    (14, 16),
    (15, 16),
    (20, 16),
    (21, 8),
    (22, 12),
    (23, 8),
    (24, 16),
    (25, 16),
    (26, 4),
    (30, 16),
    (31, 16),
    (32, 8),
    (33, 16),
    (34, 8),
    (40, 16),
    (41, 12),
];

impl Family {
    /// Port numbers and widths.
    fn widths(self) -> &'static [(u8, u8)] {
        match self {
            Family::Tc33x => TC33X,
            Family::Tc36x => TC36X,
            Family::Tc37x => TC37X,
            Family::Tc38x | Family::Tc39x => TC39X,
        }
    }

    /// The port modules of this device, in ascending order.
    pub fn ports(self) -> impl Iterator<Item = u8> {
        self.widths().iter().map(|(number, _)| *number)
    }

    fn controllers(self, port: u8) -> Vec<(Controller, u16)> {
        use Controller::*;
        match (self, port) {
            (Family::Tc33x, 0 | 11) => Vec::new(),
            (_, 0) => vec![(Evadc, 0x0C00)],
            (_, 11) => vec![(Ethernet, ETHERNET)],
            // The TC36x has no controller bits for P33.14 and P33.15.
            (Family::Tc36x, 33) => vec![(Scr, SCR & 0x3FFF), (Smu, SMU)],
            (_, 33) => vec![(Scr, SCR), (Smu, SMU)],
            (_, 34) => vec![(Scr, 0x0002)],
            (Family::Tc36x, 40) => vec![(Evadc, 0x002E)],
            (Family::Tc37x, 40) => vec![(Evadc, 0x1C2E)],
            (Family::Tc38x | Family::Tc39x, 40) => vec![(Evadc, 0x9C2E)],
            _ => Vec::new(),
        }
    }

    fn lvds(self, port: u8) -> Vec<LvdsControl> {
        use LvdsKind::*;
        let list: &[(u8, LvdsKind)] = match (self, port) {
            (Family::Tc33x, 21) => &[(2, Supply)],
            (Family::Tc36x | Family::Tc37x, 13) => &[(0, Transmit), (1, Transmit)],
            (Family::Tc38x | Family::Tc39x, 13) => {
                &[(0, Transmit), (1, Transmit), (2, Transmit), (3, Transmit)]
            }
            (Family::Tc39x, 15) => &[(5, Transmit), (6, Transmit)],
            (Family::Tc33x, _) => &[],
            (_, 14) => &[(5, Receive)],
            (Family::Tc36x, 21) => &[(1, Receive), (2, Transmit)],
            (_, 21) => &[(0, Receive), (1, Receive), (2, Transmit)],
            (Family::Tc37x | Family::Tc38x | Family::Tc39x, 22) => &[(0, Transmit), (1, Transmit)],
            _ => &[],
        };
        list.iter()
            .map(|&(index, kind)| LvdsControl {
                index,
                kind,
                // The pair 2x and 2x+1, except P14.9 and P14.10 at P14_LPCR5.
                pins: match (port, index) {
                    (14, 5) => (9, 10),
                    _ => (2 * index, 2 * index + 1),
                },
            })
            .collect()
    }
}

impl PortDef {
    /// Purpose: Describe a port module from the register tables of the device appendix, so that a
    /// device definition only has to add which pins the package has.
    /// Requirements: None
    /// Plans: 73@plans/20270101_013114_tricore-emulator-parallel-build.md
    /// Plans: 31@plans/20270101_114755_tc36x-tc38x-device-models.md
    /// Reference: AURIX TC36x, TC37x and TC38x User's Manual V2.0.0, 14.2 and 14.3
    /// Reference: AURIX TC39x-B User's Manual V2.0.0, 14.2 and 14.3
    /// Reference: AURIX TC33x/TC32x User's Manual V2.0.0, 14.2 and 14.3
    pub fn new(family: Family, number: u8, bonded: u16) -> Option<Self> {
        let (_, width) = *family.widths().iter().find(|(n, _)| *n == number)?;
        let pins = ALL >> (16 - width);
        let analog = number >= 40;
        let (input_only, stop_bits, no_reset_pull, stop_exempt) = match number {
            20 => (1 << 2, ALL, 0, 1 << 2),
            21 => (0, !(1 << 2), 0, 0),
            33 => (0, !(1 << 8), 1 << 8, 0),
            _ if analog => (ALL, 0, ALL, 0),
            _ => (0, ALL, 0, 0),
        };
        Some(PortDef {
            number,
            pins,
            bonded: bonded & pins,
            analog,
            input_only: input_only & pins,
            no_reset_pull: no_reset_pull & pins,
            stop_bits: stop_bits & pins,
            stop_exempt,
            controllers: family.controllers(number),
            lvds: family.lvds(number),
            revision: 1,
        })
    }

    /// All PCSR.SEL bits.
    pub(crate) fn select_bits(&self) -> u16 {
        self.controllers.iter().fold(0, |all, (_, m)| all | m)
    }

    pub(crate) fn controlled_by(&self, who: Controller) -> u16 {
        self.controllers
            .iter()
            .filter(|(c, _)| *c == who)
            .fold(0, |all, (_, m)| all | m)
    }
}
