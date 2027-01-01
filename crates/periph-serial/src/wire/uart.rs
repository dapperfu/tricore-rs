//! Characters to level changes of a serial line, and back.

use crate::character::{Character, CharacterFormat};
use crate::sampler::{Plan, Sampler};
use crate::timeline::Timeline;
use crate::wave::Pulses;
use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime};
use std::collections::VecDeque;

/// Ticks per bit. The decoder samples in the middle.
const OVERSAMPLING: u64 = 16;

/// Turns the level changes of a line into characters.
///
/// Call [`edge`](Self::edge) at each level change and [`poll`](Self::poll) at
/// [`deadline`](Self::deadline). Each returns a character that is complete.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UartDecoder {
    format: CharacterFormat,
    /// `None` when the baud rate is out of range. Nothing is received then.
    tick: Option<Rate>,
    level: bool,
    rx: Option<Sampler>,
}

impl UartDecoder {
    /// The line starts at its idle level.
    pub fn new(baud: Rate, format: CharacterFormat) -> Self {
        UartDecoder {
            format,
            tick: baud.multiplied_by(OVERSAMPLING),
            level: true,
            rx: None,
        }
    }
    pub fn edge(&mut self, now: SimTime, level: bool) -> Option<Character> {
        let done = self.poll(now);
        let falls = self.level && !level;
        self.level = level;
        if falls && self.rx.is_none() && self.tick.is_some() {
            let plan = Plan {
                base: 0,
                period: OVERSAMPLING,
                point: OVERSAMPLING / 2,
                bits: self.format.len(),
                median: false,
            };
            self.rx = Some(Sampler::new(Timeline::new(now, self.tick), plan));
        }
        done
    }
    /// When the current character is complete.
    pub fn deadline(&self) -> Option<SimTime> {
        self.rx.as_ref()?.end()
    }
    pub fn poll(&mut self, now: SimTime) -> Option<Character> {
        let rx = self.rx.as_mut()?;
        rx.advance(now, self.level);
        if rx.false_start() {
            self.rx = None;
            return None;
        }
        let bits = rx.complete().then(|| rx.bits())?;
        self.rx = None;
        Some(self.format.decode(bits))
    }
}

/// Turns characters into the level changes of a line.
///
/// Call [`step`](Self::step) at [`deadline`](Self::deadline) until there is none.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UartEncoder {
    format: CharacterFormat,
    baud: Rate,
    queue: VecDeque<u16>,
    tx: Option<(Timeline, Pulses)>,
}

impl UartEncoder {
    pub fn new(baud: Rate, format: CharacterFormat) -> Self {
        UartEncoder {
            format,
            baud,
            queue: VecDeque::new(),
            tx: None,
        }
    }
    /// Queues a character. On an idle line it starts at `now`.
    pub fn send(&mut self, now: SimTime, data: u16) {
        self.queue.push_back(data);
        if self.tx.is_none() {
            self.begin(Timeline::new(now, Some(self.baud)), 0);
        }
    }
    /// Characters that have not started.
    pub fn waiting(&self) -> usize {
        self.queue.len()
    }
    fn begin(&mut self, time: Timeline, base: u64) {
        self.tx = self.queue.pop_front().map(|data| {
            let line = u128::from(self.format.encode(data));
            (time, Pulses::new(base, 1, line, self.format.len()))
        });
    }
    pub fn deadline(&self) -> Option<SimTime> {
        let (time, pulses) = self.tx.as_ref()?;
        time.time(pulses.next())
    }
    /// The level of the line from now on.
    pub fn step(&mut self, now: SimTime) -> bool {
        let mut level = true;
        while self.deadline().is_some_and(|at| at <= now) {
            let Some((time, pulses)) = &mut self.tx else {
                break;
            };
            match pulses.step() {
                Some(l) => level = l,
                None => {
                    let (time, end) = (*time, pulses.end());
                    self.begin(time, end);
                }
            }
        }
        level
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::Parity;

    const US: u64 = 1_000_000;
    fn us(t: u64) -> SimTime {
        SimTime(t * US)
    }
    fn baud() -> Rate {
        Rate::hz(100_000).unwrap()
    }

    /// 0x0F at 100 kBd, 10 us per bit: start, four ones, four zeros, stop.
    #[test]
    fn encoder_steps_only_at_level_changes() {
        let mut e = UartEncoder::new(baud(), CharacterFormat::EIGHT_N_ONE);
        e.send(us(5), 0x0F);
        let mut edges = vec![];
        while let Some(at) = e.deadline() {
            edges.push((at.0 / US, e.step(at)));
        }
        assert_eq!(
            edges,
            [(5, false), (15, true), (55, false), (95, true), (105, true)]
        );
    }

    #[test]
    fn decoder_reports_framing_and_parity() {
        let even = CharacterFormat {
            parity: Some(Parity::Even),
            ..CharacterFormat::EIGHT_N_ONE
        };
        // All low for 12 bits: data 0 with a good even parity and no stop bit.
        let mut d = UartDecoder::new(baud(), even);
        assert_eq!(d.edge(us(0), false), None);
        assert_eq!(d.deadline(), Some(us(105)));
        let c = d.edge(us(120), true).unwrap();
        assert_eq!((c.data, c.parity_error, c.framing_error), (0, false, true));
        // One data bit without its parity bit.
        assert_eq!(d.edge(us(200), false), None);
        assert_eq!(d.edge(us(210), true), None);
        assert_eq!(d.edge(us(220), false), None);
        let c = d
            .edge(us(300), true)
            .unwrap_or_else(|| d.poll(us(310)).unwrap());
        assert_eq!((c.data, c.parity_error, c.framing_error), (1, true, false));
    }

    #[test]
    fn decoder_ignores_a_short_pulse() {
        let mut d = UartDecoder::new(baud(), CharacterFormat::EIGHT_N_ONE);
        d.edge(us(0), false);
        d.edge(us(4), true);
        assert_eq!(d.poll(us(200)), None);
        assert_eq!(d.deadline(), None);
    }

    proptest::proptest! {
        #[test]
        fn what_is_sent_is_received(data: Vec<u8>, odd: bool, msb_first: bool, stop_bits in 1u8..3) {
            let format = CharacterFormat {
                data_bits: 8,
                parity: Some(if odd { Parity::Odd } else { Parity::Even }),
                stop_bits,
                msb_first,
            };
            let rate = Rate::hz(115_200).unwrap();
            let (mut e, mut d) = (UartEncoder::new(rate, format), UartDecoder::new(rate, format));
            data.iter().for_each(|b| e.send(us(1), u16::from(*b)));
            let (mut got, mut last) = (vec![], true);
            while let Some(at) = e.deadline() {
                let level = e.step(at);
                if level != last {
                    got.extend(d.edge(at, level));
                }
                last = level;
            }
            got.extend(d.deadline().and_then(|at| d.poll(at)));
            proptest::prop_assert!(got.iter().all(|c| !c.parity_error && !c.framing_error));
            let bytes: Vec<u8> = got.iter().map(|c| c.data as u8).collect();
            proptest::prop_assert_eq!(bytes, data);
        }
    }
}
