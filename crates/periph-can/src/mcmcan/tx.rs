//! Transmit buffers, transmit FIFO or queue, and the transmit event FIFO.

use super::fifo::{Put, RingConfig};
use super::layout::*;
use super::node::{Env, Node};
use super::ram::{
    FdUse, HEADER, OutOfRam, TxElement, control_word, data_size, first_word, tx_element,
};
use serde::{Deserialize, Serialize};
use sim_periph::Ctx;

/// Request state of the transmit buffers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requests {
    /// TXBRP, TXBCR, TXBTO and TXBCF.
    pub pending: u32,
    pub cancel: u32,
    pub occurred: u32,
    pub cancelled: u32,
    /// Transmit FIFO: get index and number of elements, relative to its first buffer.
    get: u32,
    fill: u32,
    /// Buffer offered to the protocol engine, and its content.
    pub offered: Option<(u32, TxElement)>,
    pub sending: Option<(u32, TxElement)>,
}

/// Partition of the buffers by TXBC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Partition {
    dedicated: u32,
    shared: u32,
    queue: bool,
}

/// Mask of the lowest `n` bits.
fn low(n: u32) -> u32 {
    1u32.checked_shl(n).map_or(u32::MAX, |b| b - 1)
}

impl Partition {
    fn has_fifo(&self) -> bool {
        self.shared != 0 && !self.queue
    }
    fn all(&self) -> u32 {
        low(self.dedicated + self.shared)
    }
}

impl Node {
    fn partition(&self) -> Partition {
        let txbc = self.get(TXBC);
        let dedicated = bits(txbc, 16, 6).min(32);
        Partition {
            dedicated,
            shared: bits(txbc, 24, 6).min(32 - dedicated),
            queue: bit(txbc, 30),
        }
    }

    /// TXFQS.
    pub(super) fn tx_fifo_status(&self) -> u32 {
        let p = self.partition();
        if p.shared == 0 {
            return 0;
        }
        if p.queue {
            let free = !self.tx.pending & p.all() & !low(p.dedicated);
            return if free == 0 {
                1 << 21
            } else {
                free.trailing_zeros() << 16
            };
        }
        let put = (self.tx.get + self.tx.fill) % p.shared;
        (p.shared - self.tx.fill.min(p.shared))
            | (p.dedicated + self.tx.get) << 8
            | (p.dedicated + put) << 16
            | u32::from(self.tx.fill >= p.shared) << 21
    }

    /// TXBAR.
    pub(super) fn add_requests(&mut self, buffers: u32, ctx: &mut Ctx) {
        let p = self.partition();
        // A request for a buffer that is pending already is ignored.
        let mut new = buffers & p.all() & !self.tx.pending;
        if p.has_fifo() {
            let mut queued = 0;
            while self.tx.fill < p.shared {
                let put = p.dedicated + (self.tx.get + self.tx.fill) % p.shared;
                if new & !queued & 1 << put == 0 {
                    break;
                }
                queued |= 1 << put;
                self.tx.fill += 1;
            }
            let fifo = new & !low(p.dedicated);
            if fifo != queued {
                ctx.unsupported("MCMCAN TXBAR request outside the order of the transmit FIFO");
                new = new & low(p.dedicated) | queued;
            }
        }
        self.tx.pending |= new;
        self.tx.occurred &= !new;
        self.tx.cancelled &= !new;
    }

    /// TXBCR.
    pub(super) fn cancel_requests(&mut self, buffers: u32, ctx: &mut Ctx) {
        let asked = buffers & self.tx.pending;
        let busy = self.tx.sending.map_or(0, |(b, _)| 1 << b);
        self.tx.cancel |= asked & busy;
        self.finish(asked & !busy, false, true, ctx);
    }

    /// Removes requests from the pending set.
    fn finish(&mut self, buffers: u32, sent: bool, cancelled: bool, ctx: &mut Ctx) {
        self.tx.pending &= !buffers;
        self.tx.cancel &= !buffers;
        let mut flags = 0;
        if sent {
            self.tx.occurred |= buffers;
            if buffers & self.get(TXBTIE) != 0 {
                flags |= ir::TC;
            }
        }
        if cancelled {
            self.tx.cancelled |= buffers;
            if buffers & self.get(TXBCIE) != 0 {
                flags |= ir::TCF;
            }
        }
        let p = self.partition();
        if p.has_fifo() && self.tx.fill != 0 {
            while self.tx.fill != 0 && self.tx.pending & 1 << (p.dedicated + self.tx.get) == 0 {
                self.tx.get = (self.tx.get + 1) % p.shared;
                self.tx.fill -= 1;
            }
            if self.tx.fill == 0 {
                flags |= ir::TFE;
            }
        }
        self.raise(flags, ctx);
    }

    /// The transmission that was on the bus has ended.
    pub(super) fn attempt_ended(&mut self, success: bool, env: &mut Env) -> Result<(), OutOfRam> {
        let Some((buffer, element)) = self.tx.sending.take() else {
            return Ok(());
        };
        let mask = 1 << buffer;
        let single_shot = bit(self.get(CCCR), 6);
        let cancelled = self.tx.cancel & mask != 0;
        if success {
            self.finish(mask, true, cancelled, env.ctx);
            if element.event {
                self.store_event(&element, cancelled || single_shot, env)?;
            }
        } else if cancelled || single_shot {
            self.finish(mask, false, true, env.ctx);
        }
        Ok(())
    }

    pub(super) fn event_ring(&self) -> RingConfig {
        RingConfig {
            overwrite: false,
            ..RingConfig::new(self.get(TXEFC), 32)
        }
    }

    fn store_event(
        &mut self,
        element: &TxElement,
        in_spite_of_cancel: bool,
        env: &mut Env,
    ) -> Result<(), OutOfRam> {
        let config = self.event_ring();
        let was_empty = self.tx_events.is_empty();
        let (index, fill) = match self.tx_events.put(&config) {
            Put::Lost => {
                self.raise(ir::TEFL, env.ctx);
                return Ok(());
            }
            Put::Stored { index, fill } => (index, fill),
        };
        let kind = if in_spite_of_cancel { 2 } else { 1 };
        let at = config.start + index * HEADER;
        env.ram.set_word(at, first_word(&element.frame))?;
        env.ram.set_word(
            at + 4,
            u32::from(element.marker) << 24
                | kind << 22
                | control_word(&element.frame)
                | u32::from(self.stamp),
        )?;
        let mut flags = ir::TEFN;
        if fill == config.watermark {
            flags |= ir::TEFW;
        }
        if fill == config.size {
            flags |= ir::TEFF;
        }
        self.raise(flags, env.ctx);
        if was_empty {
            self.fifo_filled(1, env.cycle);
        }
        Ok(())
    }

    /// Purpose: Pick the frame for the next arbitration: the lowest identifier among the dedicated
    /// buffers, the oldest FIFO element and the queue, then the lowest buffer number.
    /// Assumptions: Bosch M_CAN user's manual, transmit handling; not available locally.
    pub(super) fn candidate(&self, env: &Env) -> Result<Option<(u32, TxElement)>, OutOfRam> {
        if self.tx.pending == 0 {
            return Ok(None);
        }
        let p = self.partition();
        let mut open = self.tx.pending;
        if p.has_fifo() {
            open &= low(p.dedicated);
            if self.tx.fill != 0 {
                open |= self.tx.pending & 1 << (p.dedicated + self.tx.get);
            }
        }
        let cccr = self.get(CCCR);
        let fd = bit(cccr, 8).then(|| FdUse {
            iso: !bit(cccr, 15),
            brs: bit(cccr, 9),
            error_passive: self.engine.errors.passive(),
        });
        let size = data_size(self.get(TXESC));
        let start = self.get(TXBC) & 0xFFFC;
        let mut best: Option<(u32, TxElement)> = None;
        for buffer in (0..32).filter(|b| open >> b & 1 != 0) {
            let at = start + buffer * (HEADER + size);
            let element = tx_element(env.ram, at, size, fd)?;
            let key = element.frame.arbitration_key();
            if best.is_none_or(|(_, b)| key < b.frame.arbitration_key()) {
                best = Some((buffer, element));
            }
        }
        Ok(best)
    }
}
