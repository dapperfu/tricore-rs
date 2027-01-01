//! Direct memory access controller.
//!
//! Sources: TC37x User's Manual Appendix V2.0.0, chapter 18 (offsets, access modes, channel
//! count); iLLD IfxDma_regdef.h, IfxDma.h and IfxDma_Dma.c (fields, codes, sequences); the AURIX
//! code examples DMA_*, UART_DMA_Transfer and the Safety Lite Kit. The family manual is not
//! available locally. Facts that come from knowledge of the architecture, and assumptions, are
//! named in `capabilities`.
mod channel;
mod crc;
mod engine;
mod registers;

use crate::reg::{Fault, Lanes, extract};
use channel::{Channel, tsr};
use engine::{ENGINES, Engine};
use registers::Reg;
use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime, TickClock};
use sim_periph::{
    Capability, CapabilityStatus, Clock, Ctx, IrqLine, Peripheral, Port, ResetKind, StateError,
    Token,
};
use tricore_memory::{Access, BusError, Width};

/// Nominal time of one DMA move in fSPB cycles. It is not the chip's.
///
/// Reference: the Safety Lite Kit example accepts 11 to 19 timestamp counts for 16 moves.
pub const MOVE_CYCLES: u64 = 12;
/// fSPB cycles for one count of DMA_TIME. Family manual not available locally.
pub const TIMESTAMP_DIVIDER: u64 = 16;

const PARTITIONS: usize = 4;
/// Lines 0 to 127 are the channels. The error lines of the resource partitions follow.
const IRQ_ERROR: u16 = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmaConfig {
    /// At most 128.
    pub channels: u8,
}

impl DmaConfig {
    pub const TC33X: Self = DmaConfig { channels: 64 };
    pub const TC36X: Self = DmaConfig { channels: 64 };
    pub const TC37X: Self = DmaConfig { channels: 128 };
    pub const TC38X: Self = DmaConfig { channels: 128 };
    pub const TC39X: Self = DmaConfig { channels: 128 };
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    clc: u32,
    accen: [u32; PARTITIONS],
    mode: [u32; PARTITIONS],
    patterns: [u32; 2],
    channels: Vec<Channel>,
    /// TSR.CH of all channels, so that arbitration looks at requesting channels only.
    requests: u128,
    engines: [Engine; ENGINES],
    /// On-chip debug suspend.
    frozen: bool,
    clock: Option<Rate>,
    /// DMA_TIME at the start of `time_clock`, which is absent while fSPB is off.
    time_base: u32,
    time_clock: Option<TickClock>,
}

impl State {
    fn new(channels: u8) -> Self {
        State {
            clc: 0,
            accen: [u32::MAX; PARTITIONS],
            mode: [0; PARTITIONS],
            patterns: [0; 2],
            channels: vec![Channel::default(); usize::from(channels)],
            requests: 0,
            engines: Default::default(),
            frozen: false,
            clock: None,
            time_base: 0,
            time_clock: None,
        }
    }
}

/// Purpose: Move data between bus addresses on software and hardware requests, without a CPU.
/// Rationale: Two move engines each work on one channel, one bus access at a time, so a transaction interleaves with the CPUs in virtual time.
/// Assumptions: The device answers each bus access through `bus_complete` with the same id.
/// Constraints: Timing is nominal. Unknown modes stop with a diagnostic.
/// Requirements: None
/// Plans: 75@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: TC37x User's Manual Appendix V2.0.0, chapter 18; iLLD IfxDma.h
pub struct Dma {
    st: State,
}

impl Dma {
    pub fn new(cfg: DmaConfig) -> Self {
        Dma {
            st: State::new(cfg.channels.min(128)),
        }
    }

    /// The resource partition of bus access `id` and whether it is a supervisor access
    /// (DMA_MODEr), for the device to build the bus attributes.
    pub fn bus_master(&self, id: u32) -> (u8, bool) {
        let channel = self.st.engines[(id & 1) as usize].channel;
        let partition = self.channel(channel).hrr;
        (partition as u8, self.st.mode[partition as usize] != 0)
    }

    fn channels(&self) -> u8 {
        self.st.channels.len() as u8
    }
    // Channel numbers come from `Reg::decode`, `trigger` or the request set, which all check them.
    fn channel(&self, c: u8) -> &Channel {
        &self.st.channels[usize::from(c)]
    }
    fn channel_mut(&mut self, c: u8) -> &mut Channel {
        &mut self.st.channels[usize::from(c)]
    }
    fn running(&self) -> bool {
        self.st.clc & 1 == 0 && self.st.clock.is_some()
    }
    fn timestamp(&self, now: SimTime) -> u32 {
        let ticks = self.st.time_clock.map_or(0, |t| t.ticks_at(now));
        self.st.time_base.wrapping_add(ticks as u32)
    }
    fn start_time(&mut self, base: u32, now: SimTime) {
        self.st.time_base = base;
        self.st.time_clock = self
            .st
            .clock
            .and_then(|r| r.divided_by(TIMESTAMP_DIVIDER))
            .map(|r| TickClock::new(now, r));
    }
}

impl Peripheral for Dma {
    fn port(&self, _name: &str) -> Option<Port> {
        None
    }
    /// `CH0` to `CH127` and `ERR0` to `ERR3`.
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        let number = |prefix: &str, count: u16| {
            let n: u16 = name.strip_prefix(prefix)?.parse().ok()?;
            (n < count).then_some(n)
        };
        number("CH", self.channels().into())
            .or_else(|| number("ERR", PARTITIONS as u16).map(|n| IRQ_ERROR + n))
            .map(IrqLine)
    }
    fn clocks(&self) -> Vec<Clock> {
        vec![Clock::Spb]
    }
    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        // The module has no KRST registers.
        if kind == ResetKind::Module {
            return;
        }
        for c in 0..self.channels() {
            self.abort(c, ctx);
        }
        let (clock, frozen) = (self.st.clock, self.st.frozen);
        self.st = State {
            clock,
            frozen,
            ..State::new(self.channels())
        };
        self.start_time(0, ctx.now());
    }
    fn read(&mut self, offset: u32, width: Width, ctx: &mut Ctx) -> Result<u32, BusError> {
        Reg::decode(offset, self.channels())
            .ok_or(Fault::Denied)
            .and_then(|r| self.value(r, ctx.now()))
            .and_then(|v| extract(offset, width, v).ok_or(Fault::Denied))
            .map_err(|f| f.at(offset, width, Access::Read))
    }
    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        Reg::decode(offset, self.channels())
            .zip(Lanes::new(offset, width, data))
            .ok_or(Fault::Denied)
            .and_then(|(r, w)| self.store(r, w, ctx))
            .map_err(|f| f.at(offset, width, Access::Write))
    }
    /// DMA_TIME needs the current time, so it has no side-effect-free read here.
    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        let reg = Reg::decode(offset, self.channels()).filter(|&r| r != Reg::Time)?;
        extract(offset, width, self.value(reg, SimTime::ZERO).ok()?)
    }
    fn steady(&self, offset: u32, _width: Width) -> bool {
        Reg::decode(offset, self.channels()) != Some(Reg::Time)
    }
    fn event(&mut self, token: Token, ctx: &mut Ctx) {
        self.start_move(token.0 as usize, ctx);
    }
    fn clock_changed(&mut self, clock: Clock, rate: Option<Rate>, ctx: &mut Ctx) {
        if clock != Clock::Spb {
            return;
        }
        let was_running = self.running();
        let time = self.timestamp(ctx.now());
        self.st.clock = rate;
        self.start_time(time, ctx.now());
        self.clock_gate(was_running, ctx);
    }
    /// A hardware request from the interrupt router. `sink` is the channel, which is SRPN.
    fn trigger(&mut self, sink: u16, level: bool, ctx: &mut Ctx) {
        match u8::try_from(sink).ok().filter(|&c| c < self.channels()) {
            Some(_) if !level => {}
            // A daisy chained channel listens to its neighbour instead.
            Some(c) if self.channel(c).daisy_chained() => {}
            Some(c) => self.hardware_request(c, ctx),
            None => ctx.unsupported(format!("SRC.SRPN {sink} selects a missing DMA channel")),
        }
    }
    fn bus_complete(&mut self, id: u32, result: Result<u64, BusError>, ctx: &mut Ctx) {
        self.complete(id, result, ctx);
    }
    fn freeze(&mut self, frozen: bool, ctx: &mut Ctx) {
        self.st.frozen = frozen;
        self.arbitrate(ctx);
    }
    fn capabilities(&self) -> Vec<Capability> {
        use CapabilityStatus::{Modeled, Partial, Unsupported};
        [
            (
                "DMA transactions and transfers",
                Modeled,
                "Software and hardware requests, block, single and continuous modes, circular buffers, per iLLD. Arbitration after each transfer, highest channel first: family manual not available locally",
            ),
            (
                "DMA request lost (TSR.TRL)",
                Modeled,
                "Set by a request while TSR.CH is set. A hardware request with HTRE = 0 is dropped. Family manual not available locally",
            ),
            (
                "DMA daisy chain",
                Modeled,
                "The end of a transaction of channel c + 1 requests channel c if its HTRE is set. Family manual not available locally",
            ),
            (
                "DMA shadow addresses",
                Modeled,
                "An address written during a transaction waits in SHADR and is used by the next one. SHADR 0 means none. Without a transaction the write goes directly to SADR or DADR: family manual not available locally",
            ),
            (
                "DMA linked lists",
                Partial,
                "Linked, accumulated and safe lists. Conditional lists are unsupported. ELER also enables the interrupt of SLLER, which is an assumption",
            ),
            (
                "DMA checksums",
                Modeled,
                "CRC-32 over each data word with its most significant byte first, per two code examples. CHCFGR.SWAP and moves above 32 bits (ascending words) have no local example",
            ),
            (
                "DMA bus errors",
                Partial,
                "SER, DER, SPBER, SRIER, DLLER and LEC. After an error the transaction goes on, and a failed read suppresses its write: family manual not available locally. RAMER never occurs",
            ),
            (
                "DMA timing and DMA_TIME",
                Partial,
                "Nominal: 12 fSPB cycles for a move, 16 for a count of DMA_TIME. Family manual not available locally",
            ),
            (
                "DMA resource partitions",
                Partial,
                "HRR selects the error line and MODE the access mode. ACCEN is stored, not enforced: master tags are not modeled",
            ),
            (
                "DMA reset values",
                Partial,
                "0, and all ones for ACCENr0. Family manual not available locally",
            ),
            (
                "DMA pattern detection, double buffering, OTSS, DMA_ID",
                Unsupported,
                "Not described well enough in local sources",
            ),
        ]
        .map(|(feature, status, note)| Capability {
            feature: feature.into(),
            status,
            note: note.into(),
        })
        .into()
    }
    fn save(&self) -> Vec<u8> {
        // Integers, options and vectors always encode.
        postcard::to_stdvec(&self.st).unwrap_or_default()
    }
    fn load(&mut self, state: &[u8]) -> Result<(), StateError> {
        let st: State = postcard::from_bytes(state).map_err(|e| StateError(e.to_string()))?;
        let n = self.st.channels.len();
        let valid = st.channels.len() == n
            && st.engines.iter().all(|e| usize::from(e.channel) < n)
            && st.requests.checked_shr(n as u32).unwrap_or(0) == 0
            && st.channels.iter().all(|c| (c.hrr as usize) < PARTITIONS)
            && st.channels.iter().all(|c| c.tsr & tsr::CH == 0);
        if !valid {
            return Err(StateError("DMA of another device".into()));
        }
        self.st = st;
        Ok(())
    }
}
