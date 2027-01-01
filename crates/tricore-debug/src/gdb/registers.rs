//! The registers that the debugger sees.
//!
//! The GDB port for TriCore is published only as GPL source, which was not opened. The numbers
//! 0 to 43 and the feature name are from own knowledge of that port and are not verified against
//! it. The target description names every register, so a GDB that reads it does not depend on
//! the built-in order.

use super::target::Register;
use std::fmt::Write;

struct Csfr {
    name: &'static str,
    /// `None` for a register of older cores that TC1.6.2 does not have.
    offset: Option<u16>,
    kind: &'static str,
}

const fn csfr(name: &'static str, offset: u16, kind: &'static str) -> Csfr {
    Csfr {
        name,
        offset: Some(offset),
        kind,
    }
}
const fn absent(name: &'static str) -> Csfr {
    Csfr {
        name,
        offset: None,
        kind: "uint32",
    }
}

/// Registers in the `g` packet: D0 to D15, A0 to A15 and the first registers of the table.
pub const GENERAL: usize = 44;
pub const PC: usize = 36;

/// Registers from number 32 on.
///
/// Reference: iLLD BaseSw/Infra/Sfr/TC37x/IfxCpu_reg.h, for the offsets
const CSFRS: [Csfr; 27] = [
    csfr("lcx", 0xFE3C, "uint32"),
    csfr("fcx", 0xFE38, "uint32"),
    csfr("pcxi", 0xFE00, "uint32"),
    csfr("psw", 0xFE04, "uint32"),
    csfr("pc", 0xFE08, "code_ptr"),
    csfr("icr", 0xFE2C, "uint32"),
    csfr("isp", 0xFE28, "data_ptr"),
    csfr("btv", 0xFE24, "data_ptr"),
    csfr("biv", 0xFE20, "data_ptr"),
    csfr("syscon", 0xFE14, "uint32"),
    absent("pmucon0"),
    absent("dmucon"),
    // Not in the `g` packet. GDB reads these one by one.
    csfr("cpu_id", 0xFE18, "uint32"),
    csfr("core_id", 0xFE1C, "uint32"),
    csfr("compat", 0x9400, "uint32"),
    csfr("pcon0", 0x920C, "uint32"),
    csfr("dcon0", 0x9040, "uint32"),
    csfr("pstr", 0x9200, "uint32"),
    csfr("piear", 0x9210, "data_ptr"),
    csfr("pietr", 0x9214, "uint32"),
    csfr("dstr", 0x9010, "uint32"),
    csfr("datr", 0x9018, "uint32"),
    csfr("deadd", 0x901C, "data_ptr"),
    csfr("diear", 0x9020, "data_ptr"),
    csfr("dietr", 0x9024, "uint32"),
    csfr("ccnt", 0xFC04, "uint32"),
    csfr("icnt", 0xFC08, "uint32"),
];
pub const COUNT: usize = 32 + CSFRS.len();

/// What a register number means. The inner value is `None` for a register without a value.
pub fn register(n: usize) -> Option<Option<Register>> {
    match n {
        0..16 => Some(Some(Register::D(n as u8))),
        16..32 => Some(Some(Register::A(n as u8 - 16))),
        _ => CSFRS.get(n - 32).map(|r| r.offset.map(Register::Csfr)),
    }
}

pub fn target_xml() -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE target SYSTEM \"gdb-target.dtd\">\n\
         <target version=\"1.0\">\n<feature name=\"org.gnu.gdb.tricore.core\">\n",
    );
    for n in 0..COUNT {
        let (name, kind) = match n {
            0..16 => (format!("d{n}"), "uint32"),
            // A11 is the return address.
            27 => ("a11".into(), "code_ptr"),
            16..32 => (format!("a{}", n - 16), "data_ptr"),
            _ => match CSFRS.get(n - 32) {
                Some(r) => (r.name.into(), r.kind),
                None => break,
            },
        };
        let group = match n {
            0..32 | PC => "general",
            _ => "system",
        };
        // Writing to a String cannot fail.
        let _ = writeln!(
            xml,
            "<reg name=\"{name}\" bitsize=\"32\" regnum=\"{n}\" type=\"{kind}\" group=\"{group}\"/>"
        );
    }
    xml + "</feature>\n</target>\n"
}
