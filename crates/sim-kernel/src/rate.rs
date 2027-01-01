use crate::{SimTime, TimeOverflow};
use serde::{Deserialize, Serialize};

const PS_PER_S: u128 = 1_000_000_000_000;

/// An exact clock frequency in hertz, held as a reduced fraction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rate {
    num: u64,
    den: u64,
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Rate {
    /// `num / den` hertz. Returns `None` for a zero numerator or denominator.
    pub fn new(num: u64, den: u64) -> Option<Self> {
        if num == 0 || den == 0 {
            return None;
        }
        let g = gcd(num, den);
        Some(Rate {
            num: num / g,
            den: den / g,
        })
    }
    pub fn hz(hz: u64) -> Option<Self> {
        Self::new(hz, 1)
    }
    pub fn numerator(self) -> u64 {
        self.num
    }
    pub fn denominator(self) -> u64 {
        self.den
    }
    pub fn divided_by(self, by: u64) -> Option<Self> {
        self.scale(1, by)
    }
    pub fn multiplied_by(self, by: u64) -> Option<Self> {
        self.scale(by, 1)
    }
    /// Multiplies by `m / d`. Returns `None` on zero or overflow.
    pub fn scale(self, m: u64, d: u64) -> Option<Self> {
        if m == 0 || d == 0 {
            return None;
        }
        let g1 = gcd(self.num, d);
        let g2 = gcd(m, self.den);
        Self::new(
            (self.num / g1).checked_mul(m / g2)?,
            (self.den / g2).checked_mul(d / g1)?,
        )
    }
}

/// Converts between tick counts and time for one clock, measured from an epoch.
///
/// Purpose: Keep clock phase exact over any number of ticks.
/// Rationale: Each edge is computed from the epoch, so the rounding error never exceeds 1 ps.
/// Reference: e200-rs requirements TIME-003
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Saved", into = "Saved")]
pub struct TickClock {
    epoch: SimTime,
    rate: Rate,
    /// Picoseconds per tick as a reduced fraction, if it fits. Usual clocks give small numbers,
    /// so that most conversions need no 128-bit division.
    period: Option<(u64, u64)>,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    epoch: SimTime,
    rate: Rate,
}

impl From<Saved> for TickClock {
    fn from(s: Saved) -> Self {
        TickClock::new(s.epoch, s.rate)
    }
}

impl From<TickClock> for Saved {
    fn from(c: TickClock) -> Self {
        Saved {
            epoch: c.epoch,
            rate: c.rate,
        }
    }
}

impl TickClock {
    pub fn new(epoch: SimTime, rate: Rate) -> Self {
        let common = gcd(PS_PER_S as u64, rate.num);
        let ps = (PS_PER_S as u64 / common).checked_mul(rate.den);
        TickClock {
            epoch,
            rate,
            period: ps.map(|ps| (ps, rate.num / common)),
        }
    }
    pub fn rate(&self) -> Rate {
        self.rate
    }
    pub fn epoch(&self) -> SimTime {
        self.epoch
    }
    /// Time of edge `n`. Edge 0 is the epoch. Rounds up to the next picosecond.
    pub fn edge(&self, n: u64) -> Result<SimTime, TimeOverflow> {
        if let Some((ps, ticks)) = self.period
            && let Some(scaled) = n.checked_mul(ps)
        {
            return self.epoch.after(scaled.div_ceil(ticks));
        }
        let scaled = u128::from(n)
            .checked_mul(PS_PER_S)
            .and_then(|v| v.checked_mul(u128::from(self.rate.den)))
            .ok_or(TimeOverflow)?;
        let ps = scaled.div_ceil(u128::from(self.rate.num));
        self.epoch
            .after(u64::try_from(ps).map_err(|_| TimeOverflow)?)
    }
    /// Number of edges after the epoch at or before `t`. Zero before the epoch.
    pub fn ticks_at(&self, t: SimTime) -> u64 {
        let Some(dt) = t.since(self.epoch) else {
            return 0;
        };
        if let Some((ps, ticks)) = self.period
            && let Some(scaled) = dt.checked_mul(ticks)
        {
            return scaled / ps;
        }
        let div = PS_PER_S * u128::from(self.rate.den);
        let whole = u128::from(dt).checked_mul(u128::from(self.rate.num));
        // dt and num are both 64-bit, so the product always fits in 128 bits.
        whole.map_or(u64::MAX, |v| u64::try_from(v / div).unwrap_or(u64::MAX))
    }
}
