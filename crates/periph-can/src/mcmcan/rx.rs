//! Acceptance filters and storage of received frames.

use super::fifo::{Put, RingConfig};
use super::layout::*;
use super::node::{Env, Node};
use super::ram::{HEADER, MessageRam, OutOfRam, data_size};
use crate::frame::CanFrame;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Fifo(usize),
    Buffer(u32),
}

/// What the filter list decided about a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Verdict {
    target: Option<Target>,
    priority: bool,
    /// Index of the matching element. `None` for a frame that matched none.
    filter: Option<u32>,
}

/// One filter element in the common form of standard and extended lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Filter {
    /// SFEC or EFEC, as `IfxCan_FilterElementConfiguration`.
    action: u32,
    /// SFT or EFT, as `IfxCan_FilterType`.
    kind: u32,
    id1: u32,
    id2: u32,
}

impl Filter {
    fn read(ram: &MessageRam, list: u32, index: u32, extended: bool) -> Result<Self, OutOfRam> {
        if extended {
            let (f0, f1) = (ram.word(list + 8 * index)?, ram.word(list + 8 * index + 4)?);
            Ok(Filter {
                action: bits(f0, 29, 3),
                kind: bits(f1, 30, 2),
                id1: bits(f0, 0, 29),
                id2: bits(f1, 0, 29),
            })
        } else {
            let s0 = ram.word(list + 4 * index)?;
            Ok(Filter {
                action: bits(s0, 27, 3),
                kind: bits(s0, 30, 2),
                id1: bits(s0, 16, 11),
                id2: bits(s0, 0, 11),
            })
        }
    }

    fn matches(&self, id: u32, mask: u32, extended: bool) -> bool {
        let masked = id & mask;
        match (self.action, self.kind) {
            (0, _) => false,
            // Storage in a dedicated buffer compares one identifier. The type is ignored.
            (7, _) => masked == self.id1,
            (_, 0) => (self.id1..=self.id2).contains(&masked),
            (_, 1) => masked == self.id1 || masked == self.id2,
            (_, 2) => masked & self.id2 == self.id1 & self.id2,
            // Range without XIDAM for extended frames, disabled for standard frames.
            _ => extended && (self.id1..=self.id2).contains(&id),
        }
    }
}

impl Node {
    /// Purpose: Decide where a received frame goes: the first matching element wins, then the
    /// rule for frames that match none.
    /// Assumptions: The Bosch M_CAN user's manual is not available locally. From knowledge of it
    /// come: a full dedicated buffer does not match, XIDAM applies to all extended filter types
    /// but one, and "set priority" alone stores nothing.
    /// Reference: iLLD IfxCan.h (filter enumerations), MCMCAN_Filtering_1_KIT_TC375_LK
    fn filter(&self, frame: &CanFrame, env: &mut Env) -> Result<Verdict, OutOfRam> {
        let gfc = self.get(GFC);
        let x = frame.extended;
        let reject = Verdict {
            target: None,
            priority: false,
            filter: None,
        };
        if frame.remote && bit(gfc, if x { 0 } else { 1 }) {
            return Ok(reject);
        }
        let list = self.get(if x { XIDFC } else { SIDFC });
        let size = bits(list, 16, 8).min(if x { 64 } else { 128 });
        let mask = if x { self.get(XIDAM) } else { 0x7FF };
        for index in 0..size {
            let f = Filter::read(env.ram, list & 0xFFFC, index, x)?;
            if !f.matches(frame.id, mask, x) {
                continue;
            }
            let fifo = Some(Target::Fifo(usize::from(f.action & 3 == 2)));
            let target = match f.action {
                1 | 2 | 5 | 6 => fifo,
                7 if bits(f.id2, 9, 2) != 0 => {
                    env.ctx.unsupported("MCMCAN debug message filter");
                    None
                }
                7 if self.ndat >> (f.id2 & 63) & 1 != 0 => continue,
                7 => Some(Target::Buffer(f.id2 & 63)),
                _ => None,
            };
            return Ok(Verdict {
                target,
                priority: matches!(f.action, 4..=6),
                filter: Some(index),
            });
        }
        Ok(Verdict {
            target: match bits(gfc, if x { 2 } else { 4 }, 2) {
                0 => Some(Target::Fifo(0)),
                1 => Some(Target::Fifo(1)),
                _ => None,
            },
            ..reject
        })
    }

    pub(super) fn rx_ring(&self, n: usize) -> RingConfig {
        RingConfig::new(self.get(if n == 0 { RXF0C } else { RXF1C }), 64)
    }

    /// A valid frame arrived.
    pub(super) fn receive(&mut self, frame: &CanFrame, env: &mut Env) -> Result<(), OutOfRam> {
        let verdict = self.filter(frame, env)?;
        let r1 = match verdict.filter {
            Some(index) => index << 24,
            None => 1 << 31,
        } | u32::from(self.stamp);
        // Message storage indicator and buffer index for HPMS.
        let mut stored = 0;
        match verdict.target {
            Some(Target::Fifo(n)) => {
                let config = self.rx_ring(n);
                let was_empty = self.rx[n].is_empty();
                match self.rx[n].put(&config) {
                    Put::Lost => {
                        stored = 1 << 6;
                        self.raise(ir::RF0L << (4 * n), env.ctx);
                    }
                    Put::Stored { index, fill } => {
                        let size = data_size(self.get(RXESC) >> (4 * n));
                        let at = config.start + index * (HEADER + size);
                        env.ram.store(at, size, frame, r1)?;
                        stored = (2 + n as u32) << 6 | index;
                        let mut flags = ir::RF0N;
                        if fill == config.watermark {
                            flags |= ir::RF0W;
                        }
                        if fill == config.size {
                            flags |= ir::RF0F;
                        }
                        self.raise(flags << (4 * n), env.ctx);
                        if was_empty {
                            self.fifo_filled(2 + n as u32, env.cycle);
                        }
                    }
                }
            }
            Some(Target::Buffer(index)) => {
                let size = data_size(self.get(RXESC) >> 8);
                let at = (self.get(RXBC) & 0xFFFC) + index * (HEADER + size);
                env.ram.store(at, size, frame, r1)?;
                self.ndat |= 1 << index;
                self.raise(ir::DRX, env.ctx);
            }
            None => {}
        }
        if verdict.priority {
            let index = verdict.filter.unwrap_or(0);
            self.hpms = u32::from(frame.extended) << 15 | index << 8 | stored;
            self.raise(ir::HPM, env.ctx);
        }
        Ok(())
    }
}
