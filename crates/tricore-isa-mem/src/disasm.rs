use crate::op::{Atomic, Cache, Context, Data, Mode, Op};
use tricore_base::Operands;

/// Assembler text, as `objdump` prints it. No operation of this group is relative to `pc`.
pub fn disassemble(op: Op, o: &Operands, _pc: u32) -> String {
    let (a, b, c) = (address(o.a), address(o.b), address(o.c));
    match op {
        Op::Load(data, mode) => {
            let location = location(mode, o, bare_zero(data, true));
            format!("ld.{} {},{location}", suffix(data), register(data, o.a))
        }
        Op::Store(data, mode) => {
            let location = location(mode, o, bare_zero(data, false));
            format!("st.{} {location},{}", suffix(data), register(data, o.a))
        }
        Op::StoreBit => format!("st.t {:#x},{},{}", o.imm, o.pos, o.n),
        Op::Atomic(kind, mode) => {
            let (name, data) = match kind {
                Atomic::SwapW => ("swap.w", Data::W),
                Atomic::SwapmskW => ("swapmsk.w", Data::D),
                Atomic::CmpswapW => ("cmpswap.w", Data::D),
                Atomic::Ldmst => ("ldmst", Data::D),
            };
            format!(
                "{name} {},{}",
                location(mode, o, false),
                register(data, o.a)
            )
        }
        Op::Cache(kind, mode) => {
            let name = match kind {
                Cache::AddressW => "cachea.w",
                Cache::AddressWi => "cachea.wi",
                Cache::AddressI => "cachea.i",
                Cache::IndexW => "cachei.w",
                Cache::IndexWi => "cachei.wi",
                Cache::IndexI => "cachei.i",
            };
            format!("{name} {}", location(mode, o, false))
        }
        Op::Context(kind, mode) => {
            let name = match kind {
                Context::Ldlcx => "ldlcx",
                Context::Lducx => "lducx",
                Context::Stlcx => "stlcx",
                Context::Stucx => "stucx",
            };
            format!("{name} {}", location(mode, o, false))
        }
        Op::Lea(mode) => format!("lea {a},{}", location(mode, o, false)),
        Op::Lha => format!("lha {a},{:#x}", o.imm),
        Op::MovA => format!("mov.a {c},%d{}", o.b),
        Op::MovAConst => format!("mov.a {c},{}", o.imm),
        Op::MovAa => format!("mov.aa {c},{b}"),
        Op::MovD => format!("mov.d %d{},{b}", o.c),
        Op::MovhA => format!("movh.a {c},{}", o.imm),
        Op::AddA => format!("add.a {c},{a},{b}"),
        Op::AddATwo => format!("add.a {c},{b}"),
        Op::AddAConst => format!("add.a {c},{}", o.imm),
        Op::SubA => format!("sub.a {c},{a},{b}"),
        Op::SubSp => format!("sub.a {c},{}", o.imm),
        Op::AddihA => format!("addih.a {c},{a},{}", o.imm),
        Op::AddscA => format!("addsc.a {c},{b},%d{},{}", o.a, o.n),
        Op::AddscAt => format!("addsc.at {c},{b},%d{}", o.a),
        Op::EqA => format!("eq.a %d{},{a},{b}", o.c),
        Op::NeA => format!("ne.a %d{},{a},{b}", o.c),
        Op::LtA => format!("lt.a %d{},{a},{b}", o.c),
        Op::GeA => format!("ge.a %d{},{a},{b}", o.c),
        Op::EqzA => format!("eqz.a %d{},{a}", o.c),
        Op::NezA => format!("nez.a %d{},{a}", o.c),
    }
}

fn address(register: u8) -> String {
    match register {
        10 => "%sp".into(),
        n => format!("%a{n}"),
    }
}

fn suffix(data: Data) -> &'static str {
    match data {
        Data::B => "b",
        Data::Bu => "bu",
        Data::H => "h",
        Data::Hu => "hu",
        Data::W => "w",
        Data::D => "d",
        Data::A => "a",
        Data::Da => "da",
        Data::Q => "q",
    }
}

fn register(data: Data, n: u8) -> String {
    match data {
        Data::A | Data::Da => address(n),
        Data::D => format!("%e{n}"),
        _ => format!("%d{n}"),
    }
}

/// objdump leaves out a zero offset in the BO format of the types that had no shorter form.
fn bare_zero(data: Data, load: bool) -> bool {
    match data {
        Data::D | Data::Da | Data::Q => true,
        Data::B | Data::Hu => load,
        _ => false,
    }
}

fn location(mode: Mode, o: &Operands, bare_zero: bool) -> String {
    let (b, offset) = (address(o.b), o.imm);
    match mode {
        Mode::Absolute => format!("{offset:#x}"),
        Mode::Short if offset == 0 && bare_zero => format!("[{b}]"),
        Mode::Short | Mode::Base => format!("[{b}]{offset}"),
        Mode::Register => format!("[{b}]"),
        Mode::PostIncrement => format!("[{b}+]{offset}"),
        Mode::PostStep => format!("[{b}+]"),
        Mode::PreIncrement => format!("[+{b}]{offset}"),
        Mode::Circular => format!("[{b}+c]{offset}"),
        Mode::BitReverse => format!("[{b}+r]"),
        Mode::Index => format!("[{b}+i]"),
    }
}
