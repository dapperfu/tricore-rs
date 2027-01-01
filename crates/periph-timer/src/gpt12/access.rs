//! The register map of the GPT12.
use super::{Gpt12, T2, T3, T4, T6, mode};
use crate::kernel::{KernelAction, KernelReg};
use crate::regs::{Fault, Lanes, extract, field};
use sim_periph::Ctx;
use tricore_memory::Width;

/// Whether a register shows a running counter.
pub fn counts(offset: u32) -> bool {
    (0x34..0x48).contains(&offset)
}

fn kernel_reg(offset: u32) -> Option<KernelReg> {
    Some(match offset {
        0x00 => KernelReg::Clc,
        0xE8 => KernelReg::Suspend,
        0xEC => KernelReg::ResetClear,
        0xF0 => KernelReg::Reset1,
        0xF4 => KernelReg::Reset0,
        0xFC => KernelReg::Access0,
        _ => return None,
    })
}

/// Writable bits of T2CON to T6CON. The rotation direction is read-only.
const CON_BITS: [u32; 5] = [0x73FF, 0x7FFF, 0x7FFF, 0xF7FF, 0xDFFF];

/// Rejects reserved modes. A reserved edge selection counts nothing, because drivers change the
/// mode and the selection one after the other.
fn check_con(n: usize, con: u32) -> Result<(), Fault> {
    let mode = field(con, 3, 3);
    let allowed = match n {
        T2 | T4 => true,
        T3 => !matches!(mode, mode::RELOAD | mode::CAPTURE),
        _ => mode <= mode::GATED_HIGH,
    };
    if !allowed {
        return Err(Fault::Unsupported("a reserved GPT12 timer mode"));
    }
    Ok(())
}

impl Gpt12 {
    pub(super) fn load_register(&self, offset: u32, width: Width) -> Result<u32, Fault> {
        extract(offset, width, self.load_word(offset & !3)?)
    }
    fn load_word(&self, offset: u32) -> Result<u32, Fault> {
        let s = &self.state;
        if let Some(reg) = kernel_reg(offset) {
            return Ok(s.kernel.read(reg));
        }
        Ok(match offset {
            0x04 => s.pisel,
            0x08 => return Err(Fault::Unsupported("GPT12_ID value")),
            0x10..0x24 => s.timers[(offset - 0x10) as usize / 4].con,
            0x30 => s.caprel,
            0x34..0x48 => s.timers[(offset - 0x34) as usize / 4].value,
            _ => return Err(Fault::Denied),
        })
    }
    pub(super) fn store_register(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), Fault> {
        let lanes = Lanes::new(offset, width, data)?;
        let offset = offset & !3;
        if let Some(reg) = kernel_reg(offset) {
            match self.state.kernel.write(reg, lanes, ctx)? {
                KernelAction::None => {}
                KernelAction::ClockGate => self.gate(ctx),
                KernelAction::Reset => self.clear(false, ctx),
            }
            return Ok(());
        }
        let s = &mut self.state;
        match offset {
            0x04 => {
                let pisel = lanes.merge(s.pisel, 0xFFFF);
                if field(pisel, 14, 2) > 1 {
                    return Err(Fault::Unsupported("CAPIN inputs C and D"));
                }
                s.pisel = pisel;
                s.refresh_inputs(ctx);
            }
            0x10..0x24 => {
                let n = (offset - 0x10) as usize / 4;
                let con = lanes.merge(s.timers[n].con, CON_BITS[n]);
                check_con(n, con)?;
                // Software changes of a toggle latch do not count or reload the other timers.
                s.timers[n].con = con;
                if matches!(n, T3 | T6) {
                    s.show_outputs(false, ctx);
                }
                s.restart();
            }
            0x30 => s.caprel = lanes.merge(s.caprel, 0xFFFF),
            0x34..0x48 => {
                let timer = &mut s.timers[(offset - 0x34) as usize / 4];
                timer.value = lanes.merge(timer.value, 0xFFFF);
            }
            _ => return Err(Fault::Denied),
        }
        Ok(())
    }
}
