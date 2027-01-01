//! Recognizes the command sequences in the writes to the data flash range at 0xAF000000.
use serde::{Deserialize, Serialize};
use tricore_memory::Width;

/// Commands with the arguments as written. Addresses and counts are unchecked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    ResetToRead,
    ClearStatus,
    ResumeProtection,
    /// True for program flash.
    EnterPageMode(bool),
    LoadPage(u64),
    Write {
        addr: u32,
        burst: bool,
        once: bool,
    },
    Erase {
        addr: u32,
        sectors: u32,
    },
    VerifySectors {
        addr: u32,
        sectors: u32,
    },
    VerifyPage(u32),
    VerifyWordline(u32),
    ResumeErase {
        addr: u32,
        sectors: u32,
    },
    DisableProtection {
        block: u32,
        password: [u32; 8],
    },
    /// A command of the driver without a model.
    Unmodeled(&'static str),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// The sequence needs more cycles.
    More,
    Ready(Command),
    /// The write fits no sequence.
    Wrong,
}

const SINGLE: u32 = 0x5554;
const LOAD_LOW: u32 = 0x55F0;
const LOAD_HIGH: u32 = 0x55F4;
const ADDRESS: u32 = 0xAA50;
const COUNT: u32 = 0xAA58;
const CODE: u32 = 0xAAA8;
const PASSWORD: u32 = 0x553C;

/// The cycles of an unfinished sequence, as offset and data.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decoder {
    cycles: Vec<(u32, u32)>,
}

impl Decoder {
    pub fn clear(&mut self) {
        self.cycles.clear();
    }

    /// Takes one write. A finished or wrong sequence leaves the decoder empty.
    pub fn take(&mut self, offset: u32, width: Width, data: u64) -> Step {
        let step = match width {
            Width::Double if offset == LOAD_LOW && self.cycles.is_empty() => {
                Step::Ready(Command::LoadPage(data))
            }
            Width::Word => {
                self.cycles.push((offset, data as u32));
                decode(&self.cycles)
            }
            _ => Step::Wrong,
        };
        if step != Step::More {
            self.clear();
        }
        step
    }
}

fn decode(cycles: &[(u32, u32)]) -> Step {
    match *cycles {
        [(SINGLE, code)] => single(code),
        [(LOAD_LOW, low), (LOAD_HIGH, high)] => {
            Step::Ready(Command::LoadPage(u64::from(high) << 32 | u64::from(low)))
        }
        [(ADDRESS, addr), (COUNT, count), (CODE, group), (CODE, code)] => {
            long(addr, count, group, code)
        }
        [(LOAD_LOW, _)]
        | [(ADDRESS, _)]
        | [(ADDRESS, _), (COUNT, _)]
        | [(ADDRESS, _), (COUNT, _), (CODE, _)] => Step::More,
        [(PASSWORD, block), ref rest @ ..] if rest.iter().all(|c| c.0 == PASSWORD) => {
            let mut password = [0; 8];
            for (word, cycle) in password.iter_mut().zip(rest) {
                *word = cycle.1;
            }
            if rest.len() < password.len() {
                Step::More
            } else {
                Step::Ready(Command::DisableProtection { block, password })
            }
        }
        _ => Step::Wrong,
    }
}

fn single(code: u32) -> Step {
    Step::Ready(match code {
        0xF0 => Command::ResetToRead,
        0xFA => Command::ClearStatus,
        0xF5 => Command::ResumeProtection,
        0x50 => Command::EnterPageMode(true),
        0x5D => Command::EnterPageMode(false),
        _ => return Step::Wrong,
    })
}

fn long(addr: u32, count: u32, group: u32, code: u32) -> Step {
    let write = |burst, once| Command::Write { addr, burst, once };
    Step::Ready(match (group, code) {
        (0xA0, 0xAA) => write(false, false),
        (0xA0, 0xA8) => write(false, true),
        (0xA0, 0xA6) => write(true, false),
        (0xA0, 0xA4) => write(true, true),
        (0x80, 0x50) => Command::Erase {
            addr,
            sectors: count,
        },
        (0x80, 0x5F) => Command::VerifySectors {
            addr,
            sectors: count,
        },
        (0x80, 0x56) => Command::VerifyPage(addr),
        (0x80, 0x58) => Command::VerifyWordline(addr),
        (0x70, 0xCC) => Command::ResumeErase {
            addr,
            sectors: count,
        },
        (0xA0, 0xAC) => Command::Unmodeled("replace logical sector"),
        (0x60, 0x11) => Command::Unmodeled("user margin count"),
        (0x60, 0x12) => Command::Unmodeled("user Vth count"),
        (0x60, 0x14) => Command::Unmodeled("user content count"),
        _ => return Step::Wrong,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(writes: &[(u32, u32)]) -> Vec<Step> {
        let mut d = Decoder::default();
        writes
            .iter()
            .map(|(at, v)| d.take(*at, Width::Word, (*v).into()))
            .collect()
    }

    #[test]
    fn four_cycles_make_a_command_with_its_arguments() {
        let steps = run(&[
            (0xAA50, 0xA00E_0000),
            (0xAA58, 3),
            (0xAAA8, 0x80),
            (0xAAA8, 0x50),
        ]);
        assert_eq!(steps[..3], [Step::More, Step::More, Step::More]);
        let erase = Command::Erase {
            addr: 0xA00E_0000,
            sectors: 3,
        };
        assert_eq!(steps[3], Step::Ready(erase));
    }

    #[test]
    fn both_load_forms_give_the_same_doubleword() {
        let halves = run(&[(0x55F0, 0x89AB_CDEF), (0x55F4, 0x0123_4567)]);
        let load = Command::LoadPage(0x0123_4567_89AB_CDEF);
        assert_eq!(halves[1], Step::Ready(load));
        let mut d = Decoder::default();
        let whole = d.take(0x55F0, Width::Double, 0x0123_4567_89AB_CDEF);
        assert_eq!(whole, Step::Ready(load));
    }

    #[test]
    fn a_password_needs_eight_words() {
        let mut writes = vec![(0x553C, 16)];
        writes.extend((1..=8).map(|w| (0x553C, w)));
        let steps = run(&writes);
        assert!(steps[..8].iter().all(|s| *s == Step::More));
        let command = Command::DisableProtection {
            block: 16,
            password: [1, 2, 3, 4, 5, 6, 7, 8],
        };
        assert_eq!(steps[8], Step::Ready(command));
    }

    #[test]
    fn a_wrong_cycle_ends_the_sequence() {
        let steps = run(&[(0xAA50, 0), (0x5554, 0xF0), (0x5554, 0xF0)]);
        assert_eq!(steps[1], Step::Wrong);
        assert_eq!(steps[2], Step::Ready(Command::ResetToRead));
        assert_eq!(
            run(&[(0x5554, 0x11), (0x10_0000, 0)]),
            [Step::Wrong, Step::Wrong]
        );
        assert_eq!(
            Decoder::default().take(0x5554, Width::Byte, 0xF0),
            Step::Wrong
        );
    }
}
