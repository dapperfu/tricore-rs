//! Value change dump of a trace, for any waveform viewer.

use crate::wave::{Level, Trace};
use sim_kernel::SimTime;
use std::fmt::Write;

/// Short identifier made of the printable characters `!` to `~`.
fn code(mut n: usize) -> String {
    let mut out = String::new();
    loop {
        out.push(char::from(b'!' + (n % 94) as u8));
        n /= 94;
        if n == 0 {
            return out;
        }
        n -= 1;
    }
}

/// Viewers split names at blanks and read brackets and dots as structure.
fn clean(name: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    name.replace(|c| !plain(c), "_")
}

struct Codes {
    logic: String,
    contention: String,
    volts: Option<String>,
}

impl Codes {
    fn write(&self, out: &mut String, level: Level) {
        let logic = match level {
            Level::Low => '0',
            Level::High => '1',
            Level::HighZ => 'z',
            Level::Unknown | Level::Contention | Level::Analog(_) => 'x',
        };
        // Writing to a String cannot fail.
        let _ = writeln!(out, "{logic}{}", self.logic);
        let fight = u8::from(level == Level::Contention);
        let _ = writeln!(out, "{fight}{}", self.contention);
        if let (Some(code), Level::Analog(uv)) = (&self.volts, level) {
            let sign = if uv < 0 { "-" } else { "" };
            let v = uv.unsigned_abs();
            let _ = writeln!(out, "r{sign}{}.{:06} {code}", v / 1_000_000, v % 1_000_000);
        }
    }
}

/// Purpose: Show a run in a waveform viewer.
/// Rationale: Every net has a wire and a `_contention` wire, because VCD has no value for
/// drivers that fight. A net that carried a voltage also has a `_volts` real, which keeps the
/// last voltage while the net is digital.
/// Constraints: No date section, so equal runs give equal files.
/// Requirements: None
/// Plans: 84@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: IEEE Std 1364-2005, clause 18.2
/// Reference: e200-rs crates/sim-trace/src/vcd.rs
pub fn to_vcd(trace: &Trace, end: SimTime) -> String {
    let mut out = "$timescale 1 ps $end\n$scope module board $end\n".to_owned();
    let mut next = 0;
    let mut var = |out: &mut String, kind: &str, name: String| {
        let id = code(next);
        next += 1;
        let _ = writeln!(out, "$var {kind} {id} {name} $end");
        id
    };
    let codes: Vec<Codes> = trace
        .waves
        .iter()
        .map(|w| {
            let name = clean(&w.name);
            let mut levels = w.changes.iter().map(|c| c.1).chain([w.initial]);
            let analog = levels.any(|l| matches!(l, Level::Analog(_)));
            Codes {
                logic: var(&mut out, "wire 1", name.clone()),
                contention: var(&mut out, "wire 1", format!("{name}_contention")),
                volts: analog.then(|| var(&mut out, "real 64", format!("{name}_volts"))),
            }
        })
        .collect();
    out += "$upscope $end\n$enddefinitions $end\n";

    let mut now = trace
        .waves
        .iter()
        .map(|w| w.start)
        .min()
        .unwrap_or_default();
    let _ = writeln!(out, "#{}\n$dumpvars", now.0);
    for (codes, wave) in codes.iter().zip(&trace.waves) {
        codes.write(&mut out, wave.initial);
    }
    out += "$end\n";
    let mut changes: Vec<_> = (codes.iter().zip(&trace.waves))
        .flat_map(|(codes, w)| w.changes.iter().map(move |c| (c.0, codes, c.1)))
        .collect();
    // Stable, so several changes of one net at one time keep their order.
    changes.sort_by_key(|c| c.0);
    let mut stamp = |out: &mut String, time: SimTime| {
        if time > now {
            now = time;
            let _ = writeln!(out, "#{}", time.0);
        }
    };
    for (time, codes, level) in changes {
        stamp(&mut out, time);
        codes.write(&mut out, level);
    }
    stamp(&mut out, trace.full().unwrap_or(end));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wave::Wave;

    #[test]
    fn two_nets_in_time_order() {
        let mut trace = Trace::default();
        let mut a = Wave::new("P00.5", SimTime(0), Level::High);
        a.changes = vec![(SimTime(20), Level::Contention)];
        let mut b = Wave::new("AN0", SimTime(0), Level::HighZ);
        b.changes = vec![(SimTime(10), Level::Analog(1_650_000))];
        trace.waves = vec![a, b];
        let text = to_vcd(&trace, SimTime(30));
        let want = "$timescale 1 ps $end\n$scope module board $end\n\
            $var wire 1 ! P00_5 $end\n$var wire 1 \" P00_5_contention $end\n\
            $var wire 1 # AN0 $end\n$var wire 1 $ AN0_contention $end\n\
            $var real 64 % AN0_volts $end\n$upscope $end\n$enddefinitions $end\n\
            #0\n$dumpvars\n1!\n0\"\nz#\n0$\n$end\n\
            #10\nx#\n0$\nr1.650000 %\n#20\nx!\n1\"\n#30\n";
        assert_eq!(text, want);
    }

    #[test]
    fn codes_are_distinct() {
        let all: std::collections::BTreeSet<_> = (0..20_000).map(code).collect();
        assert_eq!(all.len(), 20_000);
    }
}
