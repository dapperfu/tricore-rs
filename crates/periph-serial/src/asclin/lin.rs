//! LIN frames: break, sync and identifier, then the response with its checksum.

use super::tx::Kind;
use super::*;
use crate::character::Character;
use crate::wave::Pulses;

const SYNC: u8 = 0x55;
/// A slave recognizes a break after 11 bit times (LIN 2.1, section 2.3.1.1). A master uses it
/// for its own break.
const BREAK_BITS: u64 = 11;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Receive {
    /// Waits for a break.
    #[default]
    Idle,
    /// The break is long enough and still on.
    Break,
    Sync,
    Identifier,
    /// The length may still change after the header, so this counts up.
    Response {
        received: u8,
    },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Lin {
    receive: Receive,
    /// When the line went low. It is still low.
    low_since: Option<SimTime>,
    break_armed: bool,
    /// Bit times since the break began.
    span: Option<Timeline>,
    header_due: Option<u64>,
    response_due: Option<u64>,
    /// Protected identifier of the current frame.
    identifier: u8,
    sent_sum: Checksum,
    received_sum: Checksum,
    /// Response bytes sent so far, while a response goes out.
    sending: Option<u8>,
}

/// Sum with the carry added back (LIN 2.1, section 2.3.1.5).
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
struct Checksum(u8);

impl Checksum {
    fn add(&mut self, byte: u8) {
        let (sum, carry) = self.0.overflowing_add(byte);
        self.0 = sum + u8::from(carry);
    }
    fn byte(self) -> u8 {
        !self.0
    }
}

/// Whether the parity bits 6 and 7 match the identifier (LIN 2.1, section 2.3.1.3).
fn parity_valid(protected: u8) -> bool {
    let bit = |i: u8| protected >> i & 1;
    let p0 = bit(0) ^ bit(1) ^ bit(2) ^ bit(4);
    let p1 = 1 ^ bit(1) ^ bit(3) ^ bit(4) ^ bit(5);
    bit(6) == p0 && bit(7) == p1
}

impl Asclin {
    fn first_sum(&self) -> Checksum {
        let mut sum = Checksum::default();
        if self.st.r.datcon & CSM != 0 {
            sum.add(self.st.lin.identifier);
        }
        sum
    }
    /// Response bytes with the hardware checksum.
    fn response_bytes(&self) -> u8 {
        self.data_bits() + u8::from(self.lin_con(CSEN))
    }

    pub(super) fn arm_lin(&mut self, ctx: &mut Ctx) {
        let header = self.st.r.flags & THRQ != 0;
        let response = self.st.r.flags & TRRQ != 0;
        if self.st.lin.sending.is_none() && !header && !response || !self.ready_to_send(ctx) {
            return;
        }
        if self.st.lin.sending.is_some() {
            self.arm_response_byte(ctx);
        } else if header {
            self.arm_header(ctx);
        } else if self.lin_con(MS) || matches!(self.st.lin.receive, Receive::Response { .. }) {
            self.st.r.flags &= !TRRQ;
            self.st.lin.sending = Some(0);
            self.st.lin.sent_sum = self.first_sum();
            self.arm_response_byte(ctx);
        }
    }

    fn arm_header(&mut self, ctx: &mut Ctx) {
        if !self.lin_con(MS) {
            return ctx.unsupported("ASCLIN LIN header request in slave mode");
        }
        let (time, start) = self.start_point(self.idle_ticks(), ctx.now());
        let Some(identifier) = self.take(1, ctx) else {
            return;
        };
        let identifier = identifier as u8;
        if self.framecon(PEN) && !parity_valid(identifier) {
            return ctx.unsupported("ASCLIN FRAMECON.PEN with a LIN identifier without parity");
        }
        self.st.r.flags &= !THRQ;
        let format = self.character();
        let delay = |lsb| field(self.st.r.framecon, lsb, 3) as u8;
        let mut line = 0;
        let mut len = self.st.r.btimer as u8;
        let mut append = |pattern: u64, bits: u8| {
            line |= u128::from(pattern) << len;
            len += bits;
        };
        append((1 << delay(12)) - 1, delay(12));
        append(format.encode(u16::from(SYNC)), format.len());
        append((1 << delay(6)) - 1, delay(6));
        append(format.encode(u16::from(identifier)), format.len());
        let period = self.period();
        let begin = time.time(start).unwrap_or(ctx.now());
        self.start(time, Kind::Header(Pulses::new(start, period, line, len)));
        self.st.lin.identifier = identifier;
        self.begin_frame(begin, ctx);
    }

    /// The header timer runs from the start of the break.
    fn begin_frame(&mut self, begin: SimTime, ctx: &mut Ctx) {
        let limit = u64::from(self.st.r.htimer) * self.period();
        let lin = &mut self.st.lin;
        lin.span = None;
        lin.response_due = None;
        lin.header_due = (limit > 0).then_some(limit);
        ctx.cancel(T_RESPONSE);
        self.st.lin.span = Some(Timeline::new(begin, self.ticks()));
        self.schedule_timeouts(ctx);
    }
    fn schedule_timeouts(&self, ctx: &mut Ctx) {
        let lin = &self.st.lin;
        for (due, token) in [(lin.header_due, T_HEADER), (lin.response_due, T_RESPONSE)] {
            let at = due.and_then(|tick| lin.span.as_ref()?.time(tick));
            match at {
                Some(at) => ctx.schedule(at.max(ctx.now()), token),
                None => ctx.cancel(token),
            }
        }
    }
    pub(super) fn retime_lin(&mut self, rate: Option<Rate>, ctx: &mut Ctx) {
        if let Some(span) = &mut self.st.lin.span {
            span.change(ctx.now(), rate);
            self.schedule_timeouts(ctx);
        }
    }
    pub(super) fn header_timeout(&mut self, ctx: &mut Ctx) {
        if self.st.lin.header_due.take().is_some() {
            self.st.lin.receive = Receive::Idle;
            self.raise(HT, ctx);
        }
    }
    pub(super) fn response_timeout(&mut self, ctx: &mut Ctx) {
        if self.st.lin.response_due.take().is_some() {
            self.st.lin.receive = Receive::Idle;
            self.raise(RT, ctx);
        }
    }

    pub(super) fn header_sent(&mut self, ctx: &mut Ctx) {
        self.raise(TH | TC, ctx);
    }

    fn arm_response_byte(&mut self, ctx: &mut Ctx) {
        let sent = self.st.lin.sending.unwrap_or(0);
        let checksum = sent + 1 >= self.response_bytes() && self.lin_con(CSEN);
        let (time, start) = self.start_point(self.idle_ticks(), ctx.now());
        let byte = if checksum {
            self.st.lin.sent_sum.byte()
        } else if let Some(byte) = self.take(1, ctx) {
            self.st.lin.sent_sum.add(byte as u8);
            byte as u8
        } else {
            return;
        };
        let format = self.character();
        let line = u128::from(format.encode(u16::from(byte)));
        let pulses = Pulses::new(start, self.period(), line, format.len());
        self.start(time, Kind::Response(pulses));
    }
    pub(super) fn response_byte_sent(&mut self, ctx: &mut Ctx) {
        let sent = self.st.lin.sending.unwrap_or(0) + 1;
        self.st.lin.sending = (sent < self.response_bytes()).then_some(sent);
        if self.st.lin.sending.is_none() {
            self.raise(TR | TC, ctx);
        }
    }
    pub(super) fn abort_lin(&mut self) {
        self.st.lin.sending = None;
        self.st.lin.receive = Receive::Idle;
        self.st.r.flags &= !(THRQ | TRRQ);
    }

    /// Time at which a low level becomes a break.
    fn break_time(&self, since: SimTime) -> Option<SimTime> {
        let bits = match u64::from(self.st.r.btimer) {
            0 => BREAK_BITS,
            own if self.lin_con(MS) => own.min(BREAK_BITS),
            limit => limit,
        };
        Timeline::new(since, self.ticks()).time(bits * self.period())
    }
    pub(super) fn lin_edge(&mut self, level: bool, ctx: &mut Ctx) {
        if level {
            // A break that ends at this very moment is long enough.
            self.check_break(ctx);
            self.st.lin.low_since = None;
            if self.st.lin.receive == Receive::Break {
                self.st.lin.receive = Receive::Sync;
            }
            return;
        }
        self.st.lin.low_since = Some(ctx.now());
        if !self.st.lin.break_armed
            && let Some(at) = self.break_time(ctx.now())
        {
            self.st.lin.break_armed = true;
            ctx.schedule(at, T_BREAK);
        }
        let expects = matches!(
            self.st.lin.receive,
            Receive::Sync | Receive::Identifier | Receive::Response { .. }
        );
        if expects && self.st.rx.is_none() {
            self.begin_character(ctx);
        }
    }
    pub(super) fn check_break(&mut self, ctx: &mut Ctx) {
        let Some(since) = self.st.lin.low_since else {
            self.st.lin.break_armed = false;
            return;
        };
        let Some(at) = self.break_time(since) else {
            self.st.lin.break_armed = false;
            return;
        };
        if at > ctx.now() {
            return ctx.schedule(at, T_BREAK);
        }
        self.st.lin.break_armed = false;
        if self.st.lin.receive == Receive::Break {
            return;
        }
        self.st.rx = None;
        ctx.cancel(T_RX);
        self.st.lin.receive = Receive::Break;
        if !self.lin_con(MS) {
            self.raise(BD, ctx);
            self.begin_frame(since, ctx);
        }
    }

    pub(super) fn lin_character(
        &mut self,
        character: Character,
        end: (Timeline, u64),
        ctx: &mut Ctx,
    ) {
        if character.framing_error {
            self.st.lin.receive = Receive::Idle;
            return self.raise(FE, ctx);
        }
        let byte = character.data as u8;
        self.st.lin.receive = match self.st.lin.receive {
            Receive::Sync if byte == SYNC => Receive::Identifier,
            Receive::Identifier => {
                if self.st.tx.is_none() {
                    self.st.free = Some(end);
                }
                self.header_received(byte, ctx)
            }
            Receive::Response { received } => self.response_received(byte, received + 1, ctx),
            _ => Receive::Idle,
        };
        // A response may have waited for this header.
        self.kick(ctx);
    }

    fn header_received(&mut self, identifier: u8, ctx: &mut Ctx) -> Receive {
        self.st.lin.identifier = identifier;
        self.st.lin.header_due = None;
        ctx.cancel(T_HEADER);
        if self.framecon(PEN) && !parity_valid(identifier) {
            self.raise(LP, ctx);
        }
        self.deliver(u16::from(identifier), 1, ctx);
        self.raise(RH, ctx);
        if self.st.r.datcon & HO != 0 {
            return Receive::Idle;
        }
        let limit = u64::from(field(self.st.r.datcon, 16, 8)) * self.period();
        let from = match &self.st.lin.span {
            Some(span) if self.st.r.datcon & RM != 0 => span.tick(ctx.now()),
            _ => 0,
        };
        self.st.lin.response_due = (limit > 0).then_some(from + limit);
        self.schedule_timeouts(ctx);
        self.st.lin.received_sum = self.first_sum();
        Receive::Response { received: 0 }
    }

    fn response_received(&mut self, byte: u8, received: u8, ctx: &mut Ctx) -> Receive {
        let last = received >= self.response_bytes();
        let checksum = last && self.lin_con(CSEN);
        if checksum {
            if byte != self.st.lin.received_sum.byte() {
                self.raise(LC, ctx);
            }
        } else {
            self.st.lin.received_sum.add(byte);
        }
        if !checksum || self.lin_con(CSI) {
            self.deliver(u16::from(byte), 1, ctx);
        }
        if !last {
            return Receive::Response { received };
        }
        self.st.lin.response_due = None;
        ctx.cancel(T_RESPONSE);
        self.raise(RR, ctx);
        Receive::Idle
    }
}
