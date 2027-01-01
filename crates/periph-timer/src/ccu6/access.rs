//! The register map of the CCU6.
use super::{Ccu6, Ccu6Unit, State, flag};
use crate::clock::NEVER;
use crate::kernel::{KernelAction, KernelReg};
use crate::regs::{Fault, Lanes, bit, extract, field};
use sim_periph::Ctx;
use tricore_memory::Width;

/// Whether a register shows a running counter.
pub fn counts(offset: u32) -> bool {
    matches!(offset & !3, 0x20 | 0x50)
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

const MONITOR: Fault = Fault::Unsupported("CCU6 input monitoring and lost indicator");

impl Ccu6 {
    pub(super) fn load_register(&self, offset: u32, width: Width) -> Result<u32, Fault> {
        extract(offset, width, self.load_word(offset & !3)?)
    }
    fn load_word(&self, offset: u32) -> Result<u32, Fault> {
        let s = &self.state;
        if let Some(reg) = kernel_reg(offset) {
            return Ok(s.kernel.read(reg));
        }
        let n = (offset >> 2 & 3) as usize;
        Ok(match offset {
            // T12, T13 and the multi-channel mode are available.
            0x04 => 7,
            0x08 => return Err(Fault::Unsupported("CCU6_ID value")),
            0x0C if self.unit == Ccu6Unit::Ccu60 => s.mosel,
            0x10 | 0x14 => s.pisel[n],
            0x1C => 0,
            0x20 => s.t12.value & 0xFFFF,
            0x24 => s.t12.period,
            0x28 => {
                let running = s.dead.iter().zip(12..).filter(|(end, _)| **end != NEVER);
                s.dtc | running.map(|(_, k)| 1 << k).sum::<u32>()
            }
            0x30..0x3C => s.active.compare[n],
            0x40..0x4C => s.shadow.compare[n],
            0x50 => s.t13.value & 0xFFFF,
            0x54 => s.t13.period,
            0x58 => s.active.compare[3],
            0x5C => s.shadow.compare[3],
            0x60 => {
                let states = [0, 1, 2, 6].into_iter().zip(s.state);
                let states: u32 = states.map(|(k, on)| u32::from(on) << k).sum();
                states | s.hall << 3 | s.active.passive << 8
            }
            0x64 | 0x78 | 0xA4 | 0xA8 => 0,
            0x68 => s.msel,
            0x70 => s.tctr0(),
            0x74 => s.tctr2,
            0x80 => s.modctr,
            0x84 => s.trpctr,
            0x88 => s.active.level,
            0x8C => s.mcmouts,
            0x90 => s.mcmout,
            0x94 => s.mcmctr,
            0x98 | 0x9C => return Err(MONITOR),
            0xA0 => s.is,
            0xAC => s.inp,
            0xB0 => s.ien,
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
        if offset == 0x0C && self.unit == Ccu6Unit::Ccu61 {
            return Err(Fault::Denied);
        }
        self.state.store_word(offset, lanes, ctx)?;
        // Without a running timer an enabled shadow transfer is done at once.
        if !self.state.t12.running {
            self.state.transfer_t12();
        }
        if !self.state.t13.running {
            self.state.transfer_t13();
        }
        self.state.refresh_inputs(ctx);
        Ok(())
    }
}

impl State {
    fn tctr0(&self) -> u32 {
        let timer =
            |t: &super::Counter| t.clock() | u32::from(t.running) << 4 | u32::from(t.transfer) << 5;
        timer(&self.t12)
            | u32::from(self.t12.down) << 6
            | u32::from(self.t12.center) << 7
            | timer(&self.t13) << 8
    }

    fn store_word(&mut self, offset: u32, lanes: Lanes, ctx: &mut Ctx) -> Result<(), Fault> {
        let n = (offset >> 2 & 3) as usize;
        let now = self.now;
        match offset {
            0x0C => self.mosel = lanes.merge(self.mosel, 0x1FF),
            0x10 => self.pisel[0] = lanes.merge(self.pisel[0], 0xFFFF),
            0x14 => {
                self.pisel[1] = lanes.merge(self.pisel[1], 0xFF);
                self.t12.set_source(field(self.pisel[1], 2, 2), now);
                self.t13.set_source(field(self.pisel[1], 4, 2), now);
            }
            0x1C if lanes.data == 0 => {}
            0x1C => return Err(Fault::Unsupported("CCU6 suspend sensitivity (KSCSR)")),
            // The counters accept a value only while they stand.
            0x20 if !self.t12.running => {
                self.t12.value = lanes.merge(self.t12.value, 0xFFFF);
                self.t12.down &= self.t12.center;
            }
            0x50 if !self.t13.running => self.t13.value = lanes.merge(self.t13.value, 0xFFFF),
            0x24 => self.t12.period_shadow = lanes.merge(self.t12.period_shadow, 0xFFFF),
            0x54 => self.t13.period_shadow = lanes.merge(self.t13.period_shadow, 0xFFFF),
            0x28 => self.dtc = lanes.merge(self.dtc, 0x7FF),
            0x40..0x4C => self.shadow.compare[n] = lanes.merge(self.shadow.compare[n], 0xFFFF),
            0x5C => self.shadow.compare[3] = lanes.merge(self.shadow.compare[3], 0xFFFF),
            0x60 => {
                self.shadow.passive = lanes.merge(self.shadow.passive << 8, 0xFF00) >> 8;
            }
            0x64 => self.modify_states(lanes.data),
            0x68 => {
                let msel = lanes.merge(self.msel, 0xFFFF);
                for n in 0..3 {
                    match field(msel, 4 * n, 4) {
                        0..=8 => {}
                        9 => return Err(Fault::Unsupported("CCU6 hysteresis-like mode")),
                        10..=14 => return Err(Fault::Unsupported("CCU6 multi-input capture")),
                        _ => return Err(Fault::Unsupported("a reserved CCU6 channel mode")),
                    }
                }
                self.msel = msel;
            }
            0x70 => {
                let v = lanes.merge(self.tctr0(), 0x0F8F);
                self.t12.center = bit(v, 7);
                self.t12.down &= self.t12.center;
                self.t12.set_clock(field(v, 0, 4), now);
                self.t13.set_clock(field(v, 8, 4), now);
            }
            0x74 => {
                self.tctr2 = lanes.merge(self.tctr2, 0xF7F);
                self.t12.single = bit(self.tctr2, 0);
                self.t13.single = bit(self.tctr2, 1);
            }
            0x78 => self.control(lanes.data, ctx),
            0x80 => self.modctr = lanes.merge(self.modctr, 0xBFBF),
            0x84 => self.trpctr = lanes.merge(self.trpctr, 0xFF07),
            0x88 => self.shadow.level = lanes.merge(self.shadow.level, 0xBF),
            0x8C => {
                self.mcmouts = lanes.merge(self.mcmouts, 0x3F3F);
                if bit(lanes.data, 7) {
                    self.mcmout = self.mcmout & 0x3F00 | self.mcmouts & 0x3F;
                }
                if bit(lanes.data, 15) {
                    self.mcmout = self.mcmout & 0x7F | self.mcmouts & 0x3F00;
                }
            }
            0x94 => {
                let v = lanes.merge(self.mcmctr, 0x737);
                if v & 0x700 != 0 {
                    return Err(Fault::Unsupported("CCU6 STE12U, STE12D and STE13U"));
                }
                self.mcmctr = v;
            }
            0x98 | 0x9C => return Err(MONITOR),
            0xA4 => self.set_flags(lanes.data, ctx),
            0xA8 => self.is &= !(lanes.data & 0xF7FF),
            0xAC => self.inp = lanes.merge(self.inp, 0x3FFF),
            0xB0 => self.ien = lanes.merge(self.ien, 0xF7FF),
            // Read-only, or a counter that runs: the write has no effect.
            0x04 | 0x20 | 0x50 | 0x30..0x3C | 0x58 | 0x90 | 0xA0 => {}
            _ => return Err(Fault::Denied),
        }
        Ok(())
    }

    /// CMPMODIF. Set and reset together toggle the bit.
    fn modify_states(&mut self, data: u32) {
        for (n, k) in [0, 1, 2, 6].into_iter().enumerate() {
            let on = match (bit(data, k), bit(data, k + 8)) {
                (true, true) => !self.state[n],
                (true, false) => true,
                (false, true) => false,
                _ => continue,
            };
            if n < 3 {
                self.set_state(n, on);
            } else {
                self.state[n] = on;
            }
        }
    }
    /// TCTR4. Setting and resetting a bit together has no effect.
    fn control(&mut self, data: u32, ctx: &mut Ctx) {
        let pair = |set: u32, clear: u32| match (bit(data, set), bit(data, clear)) {
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        };
        if let Some(on) = pair(6, 7) {
            self.t12.transfer = on;
        }
        if let Some(on) = pair(14, 15) {
            self.t13.transfer = on;
        }
        if !self.t12.running {
            self.transfer_t12();
        }
        if !self.t13.running {
            self.transfer_t13();
        }
        if bit(data, 2) {
            self.t12.value = 0;
            self.t12.down = false;
        }
        if bit(data, 10) {
            self.t13.value = 0;
        }
        if bit(data, 3) {
            self.dead = [NEVER; 3];
        }
        match pair(1, 0) {
            Some(true) => self.start_t12(ctx),
            Some(false) => self.t12.running = false,
            None => {}
        }
        match pair(9, 8) {
            Some(true) => self.start_t13(ctx),
            Some(false) => self.t13.running = false,
            None => {}
        }
        if bit(data, 5) && self.t12.running && self.t12.source == 1 {
            self.count_t12(1, ctx);
        }
        if bit(data, 13) && self.t13.running && self.t13.source == 1 {
            self.count_t13(1, ctx);
        }
    }
    /// ISS: sets flags like the hardware does, with their interrupts.
    fn set_flags(&mut self, data: u32, ctx: &mut Ctx) {
        for k in (0..16).filter(|k| bit(data, *k)) {
            match k {
                flag::TRPS => self.sample_hall(ctx),
                _ => self.raise(k, ctx),
            }
        }
        if bit(data, flag::IDLE) {
            self.mcmout &= !0x3F;
        }
    }
}
