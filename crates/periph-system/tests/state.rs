//! Snapshots, and robustness against any access of a program.
mod common;
use common::*;
use periph_system::{Device, Pms, Scu as ScuModel, Stm as StmModel};
use proptest::prelude::*;
use sim_kernel::SimTime;
use sim_nets::Logic;
use sim_periph::{Ctx, Peripheral, Port, ResetKind, Token};
use tricore_memory::Width;

#[test]
fn a_restored_model_continues_alike() {
    let mut a = Board::new(Device::tc37x());
    a.ccu_initial_step();
    let (scu, pms, stm) = (a.scu.save(), a.pms.save(), a.stm[0].save());
    let mut s = ScuModel::new(Device::tc37x());
    let mut p = Pms::new(&Device::tc37x());
    let mut t = StmModel::new();
    s.load(&scu).unwrap();
    p.load(&pms).unwrap();
    t.load(&stm).unwrap();
    assert_eq!((s.save(), p.save(), t.save()), (scu, pms, stm));
    let later = a.now.after(us(77)).unwrap();
    for off in (0..0x400).step_by(4) {
        let read = |m: &mut dyn Peripheral| m.read(off, Width::Word, &mut Ctx::new(later));
        assert_eq!(read(&mut s), read(&mut a.scu), "{off:#x}");
        assert_eq!(read(&mut t), read(&mut a.stm[0]), "{off:#x}");
    }
}

#[test]
fn a_foreign_state_is_refused() {
    let small = ScuModel::new(Device::tc33x()).save();
    let mut s = ScuModel::new(Device::tc37x());
    assert!(s.load(&small).is_err());
    assert!(s.load(&[1, 2, 3]).is_err());
    let mut long = s.save();
    long.push(0);
    assert!(s.load(&long).is_err());
    assert!(
        Pms::new(&Device::tc37x())
            .load(&Pms::new(&Device::tc33x()).save())
            .is_err()
    );
}

fn step() -> impl Strategy<Value = (u8, u32, u32, u8)> {
    (0..6u8, 0..0x410u32, any::<u32>(), 0..3u8)
}

proptest! {
    #[test]
    fn no_access_panics(steps in prop::collection::vec(step(), 1..200)) {
        let mut models: [Box<dyn Peripheral>; 3] = [
            Box::new(ScuModel::new(Device::tc39x())),
            Box::new(Pms::new(&Device::tc33x())),
            Box::new(StmModel::new()),
        ];
        let widths = [Width::Byte, Width::Half, Width::Word, Width::Double];
        for (i, (op, off, data, kind)) in steps.into_iter().enumerate() {
            let mut ctx = Ctx::new(SimTime(i as u64 * 1_000_000_007));
            for m in &mut models {
                let width = widths[data as usize % 4];
                match op {
                    0 => { let _ = m.read(off, width, &mut ctx); }
                    1 | 2 => { let _ = m.write(off & !3, Width::Word, data, &mut ctx); }
                    3 => m.event(Token(data % 64), &mut ctx),
                    4 => m.input(Port(off as u16 % 80), Logic::from_bool(data & 1 != 0), &mut ctx),
                    _ => {
                        let kinds = [ResetKind::System, ResetKind::Application, ResetKind::Module];
                        m.reset(kinds[usize::from(kind)], &mut ctx);
                        m.trigger(off as u16, true, &mut ctx);
                    }
                }
                // What can be peeked equals what a read gives.
                if let Some(v) = m.peek(off & !3, Width::Word) {
                    prop_assert_eq!(m.read(off & !3, Width::Word, &mut ctx), Ok(v));
                }
            }
        }
    }
}
