//! Handlers for frequent instructions, chosen once when the instruction is decoded.
//!
//! Each one is the `execute` of its group with a constant operation, so the compiler removes the
//! selection and the semantics stay in one place.
//!
//! Requirements: None
//! Plans: 39@plans/20270101_152202_faster-cpu-execution.md
use crate::env::CoreEnv;
use tricore_base::{Env, Flow, Operands, Regs, Trap};
use tricore_isa::{Insn, Op};
use tricore_isa_alu as alu;
use tricore_isa_bits as bits;
use tricore_isa_flow as flow;
use tricore_isa_mac as mac;
use tricore_isa_mem as mem;
use tricore_isa_mem::{Data, Mode};
use tricore_memory::{Bus, Width};

/// Returns the next PC. `None` means that nothing was done and that `execute` has to decide.
pub(crate) type Quick = fn(&Insn, &mut Regs) -> Option<u32>;

/// Fills lines without a handler.
pub(crate) fn none(_: &Insn, _: &mut Regs) -> Option<u32> {
    None
}

/// For operations that use registers only.
struct Nothing;

const NEVER: Trap = Trap::IOPC;

impl Env for Nothing {
    fn read(&mut self, _: &Regs, _: u32, _: Width) -> Result<u64, Trap> {
        Err(NEVER)
    }
    fn write(&mut self, _: &Regs, _: u32, _: Width, _: u64) -> Result<(), Trap> {
        Err(NEVER)
    }
    fn modify(&mut self, _: &Regs, _: u32, _: &mut dyn FnMut(u32) -> u32) -> Result<u32, Trap> {
        Err(NEVER)
    }
    fn read_context(&mut self, _: u32) -> Result<u32, Trap> {
        Err(NEVER)
    }
    fn write_context(&mut self, _: u32, _: u32) -> Result<(), Trap> {
        Err(NEVER)
    }
    fn read_csfr(&mut self, _: &Regs, _: u16) -> Result<u32, Trap> {
        Err(NEVER)
    }
    fn write_csfr(&mut self, _: &mut Regs, _: u16, _: u32) -> Result<(), Trap> {
        Err(NEVER)
    }
}

#[inline(always)]
fn next(result: Result<Flow, Trap>, insn: &Insn, pc: u32) -> Option<u32> {
    match result {
        Ok(Flow::Next) => Some(pc.wrapping_add(insn.len.into())),
        Ok(Flow::Jump(target)) => Some(target),
        _ => None,
    }
}

/// Compares an operation with a list and gives the handler of the equal one.
macro_rules! handlers {
    ($op:expr, $group:ident, $($constant:expr),+ $(,)?) => {{
        $(if $op == const { $constant } {
            let handler: Quick = |insn, regs| {
                let pc = regs.pc;
                let (o, len) = (&insn.operands, u32::from(insn.len));
                next($group::execute(const { $constant }, o, len, regs, &mut Nothing), insn, pc)
            };
            return Some(handler);
        })+
    }};
}

fn alu_handler(op: alu::Op) -> Option<Quick> {
    use alu::{Arith, Combine, Cond, Form, Kind, Lane, Logic, Op, Range};
    // Execution only asks the form for the place of the second source.
    let form = if op.form.immediate() {
        Form::CAImm
    } else {
        Form::CAB
    };
    let op = Op {
        kind: op.kind,
        form,
    };
    macro_rules! both {
        ($($kind:expr),+ $(,)?) => {
            handlers!(op, alu, $(
                Op { kind: $kind, form: Form::CAB },
                Op { kind: $kind, form: Form::CAImm },
            )+)
        };
    }
    both!(
        Kind::Mov,
        Kind::Arith(Arith::Add, Lane::W, Range::Wrap),
        Kind::Arith(Arith::Sub, Lane::W, Range::Wrap),
        Kind::Arith(Arith::Rsub, Lane::W, Range::Wrap),
        Kind::Logic(Logic::And),
        Kind::Logic(Logic::Or),
        Kind::Logic(Logic::Xor),
        Kind::Logic(Logic::Andn),
        Kind::Compare(Combine::Replace, Cond::Eq),
        Kind::Compare(Combine::Replace, Cond::Ne),
        Kind::Compare(Combine::Replace, Cond::Lt),
        Kind::Compare(Combine::Replace, Cond::LtU),
        Kind::Compare(Combine::Replace, Cond::Ge),
        Kind::Compare(Combine::Replace, Cond::GeU),
        Kind::Select { when: true },
        Kind::Select { when: false },
        Kind::ConditionalMove { when: true },
        Kind::ConditionalMove { when: false },
    );
    None
}

fn bits_handler(op: bits::Op) -> Option<Quick> {
    use bits::{Count, Field, Op, Shift, Unary, Value};
    handlers!(
        op,
        bits,
        Op::Shift(Shift::Logical, Count::Reg),
        Op::Shift(Shift::Logical, Count::Const),
        Op::Shift(Shift::Logical, Count::Short),
        Op::Shift(Shift::Arithmetic, Count::Reg),
        Op::Shift(Shift::Arithmetic, Count::Const),
        Op::Shift(Shift::Arithmetic, Count::Short),
        Op::Extract {
            signed: false,
            field: Field::Const
        },
        Op::Extract {
            signed: true,
            field: Field::Const
        },
        Op::Insert(Value::Reg, Field::Const),
        Op::Insert(Value::Const, Field::Const),
        Op::ExtractDouble(Field::Const),
        Op::Unary(Unary::LeadingZeros),
    );
    None
}

fn mac_handler(op: mac::Op) -> Option<Quick> {
    use mac::{Acc, Op, Source};
    macro_rules! word {
        ($($acc:ident $source:ident),+) => {
            handlers!(op, mac, $(Op::Integer {
                acc: Acc::$acc,
                source: Source::$source,
                signed: true,
                wide: false,
                saturate: false,
            }),+)
        };
    }
    word!(
        Load Register, Load Immediate, Load Short, Add Register, Add Immediate, Sub Register,
        Sub Immediate
    );
    None
}

fn flow_handler(op: flow::Op) -> Option<Quick> {
    use flow::{Cond, Op};
    handlers!(
        op,
        flow,
        Op::J,
        Op::Ja,
        Op::Ji,
        Op::Jl,
        Op::Loop,
        Op::Loopu,
        Op::Jump(Cond::Eq),
        Op::Jump(Cond::Ne),
        Op::Jump(Cond::Ge),
        Op::Jump(Cond::GeU),
        Op::Jump(Cond::Lt),
        Op::Jump(Cond::LtU),
        Op::JumpConst(Cond::Eq),
        Op::JumpConst(Cond::Ne),
        Op::JumpConst(Cond::Ge),
        Op::JumpConst(Cond::GeU),
        Op::JumpConst(Cond::Lt),
        Op::JumpConst(Cond::LtU),
        Op::JzD,
        Op::JnzD,
        Op::Jgez,
        Op::Jgtz,
        Op::Jlez,
        Op::Jltz,
        Op::JzT,
        Op::JnzT,
        Op::JeqA,
        Op::JneA,
        Op::JzA,
        Op::JnzA,
        Op::Nop,
    );
    None
}

fn address_handler(op: mem::Op) -> Option<Quick> {
    use mem::Op;
    handlers!(
        op,
        mem,
        Op::Lea(Mode::Base),
        Op::Lea(Mode::Short),
        Op::Lea(Mode::Absolute),
        Op::MovA,
        Op::MovAConst,
        Op::MovAa,
        Op::MovD,
        Op::MovhA,
        Op::AddA,
        Op::AddATwo,
        Op::AddAConst,
        Op::SubA,
        Op::AddihA,
        Op::AddscA,
        Op::EqA,
        Op::NeA,
    );
    None
}

/// The handler for an instruction that uses no memory, if it has one.
pub(crate) fn choose(op: Op) -> Option<Quick> {
    match op {
        Op::Alu(op) => alu_handler(op),
        Op::Bits(op) => bits_handler(op),
        Op::Mac(op) => mac_handler(op),
        Op::Flow(op) => flow_handler(op),
        Op::Mem(op) => address_handler(op),
        Op::Fpu(_) => None,
    }
}

/// Loads and stores. The bus is a type parameter, so a decoded instruction holds an index.
type Transfer<'b, B> =
    for<'a> fn(&'a Operands, &'a mut Regs, &'a mut CoreEnv<'b, B>) -> Option<Box<Trap>>;

const DATA: [Data; 7] = [
    Data::W,
    Data::A,
    Data::Bu,
    Data::B,
    Data::Hu,
    Data::H,
    Data::D,
];
const MODE: [Mode; 7] = [
    Mode::Base,
    Mode::Short,
    Mode::Register,
    Mode::PostIncrement,
    Mode::PostStep,
    Mode::PreIncrement,
    Mode::Absolute,
];

fn load<B: Bus + ?Sized, const D: usize, const M: usize>(
    o: &Operands,
    regs: &mut Regs,
    env: &mut CoreEnv<'_, B>,
) -> Option<Box<Trap>> {
    mem::load(const { DATA[D] }, const { MODE[M] }, o, regs, env)
        .err()
        .map(Box::new)
}
fn store<B: Bus + ?Sized, const D: usize, const M: usize>(
    o: &Operands,
    regs: &mut Regs,
    env: &mut CoreEnv<'_, B>,
) -> Option<Box<Trap>> {
    mem::store(const { DATA[D] }, const { MODE[M] }, o, regs, env)
        .err()
        .map(Box::new)
}

pub(crate) struct Transfers<'a, B: Bus + ?Sized>(std::marker::PhantomData<&'a B>);

macro_rules! modes {
    ($f:ident $d:literal) => {
        [
            $f::<B, $d, 0> as Transfer<'b, B>,
            $f::<B, $d, 1> as Transfer<'b, B>,
            $f::<B, $d, 2> as Transfer<'b, B>,
            $f::<B, $d, 3> as Transfer<'b, B>,
            $f::<B, $d, 4> as Transfer<'b, B>,
            $f::<B, $d, 5> as Transfer<'b, B>,
            $f::<B, $d, 6> as Transfer<'b, B>,
            $f::<B, $d, 0> as Transfer<'b, B>,
        ]
    };
}
macro_rules! all {
    ($f:ident) => {
        [modes!($f 0), modes!($f 1), modes!($f 2), modes!($f 3), modes!($f 4), modes!($f 5),
         modes!($f 6), modes!($f 0)]
    };
}

impl<'b, B: Bus + ?Sized> Transfers<'b, B> {
    const TABLE: [[[Transfer<'b, B>; 8]; 8]; 2] = [all!(load), all!(store)];

    #[inline(always)]
    pub fn get(index: u8) -> Transfer<'b, B> {
        let n = usize::from(index);
        Self::TABLE[n >> 6 & 1][n >> 3 & 7][n & 7]
    }
}

/// Index for `Transfers::get`.
pub(crate) fn transfer(op: Op) -> Option<u8> {
    let (store, data, mode) = match op {
        Op::Mem(mem::Op::Load(data, mode)) => (0, data, mode),
        Op::Mem(mem::Op::Store(data, mode)) => (1, data, mode),
        _ => return None,
    };
    let data = DATA.iter().position(|d| *d == data)?;
    let mode = MODE.iter().position(|m| *m == mode)?;
    Some((store << 6 | data << 3 | mode) as u8)
}
