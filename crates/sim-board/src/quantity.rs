//! Times, voltages and frequencies as text.

use sim_kernel::SimTime;

/// Digits after the decimal point that fit: a multiple of `10^-places`.
fn decimal(text: &str, places: u32) -> Option<u64> {
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let part = part.trim_end_matches('0');
    if whole.is_empty() || !digits(whole) || !digits(part) || part.len() > places as usize {
        return None;
    }
    let scale = 10u64.checked_pow(places)?;
    let low = if part.is_empty() {
        0
    } else {
        part.parse::<u64>().ok()? * 10u64.pow(places - part.len() as u32)
    };
    whole
        .parse::<u64>()
        .ok()?
        .checked_mul(scale)?
        .checked_add(low)
}

/// A number and a unit: `2s`, `1.5ms`, `10us`, `5ns`, `1ps`.
pub fn parse_time(text: &str) -> Option<SimTime> {
    // `s` is the end of all others, so it comes last.
    let units = [("ms", 9), ("us", 6), ("ns", 3), ("ps", 0), ("s", 12)];
    let (number, places) = units
        .iter()
        .find_map(|(unit, places)| Some((text.strip_suffix(unit)?, *places)))?;
    decimal(number, places).map(SimTime)
}

/// Microvolts from `1.65V`, `1650mV` or `1.65`.
pub fn parse_volts(text: &str) -> Option<i64> {
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text),
    };
    let value = match (text.strip_suffix("mV"), text.strip_suffix('V')) {
        (Some(milli), _) => decimal(milli, 3),
        (None, volts) => decimal(volts.unwrap_or(text), 6),
    };
    i64::try_from(value?).ok().map(|uv| sign * uv)
}

/// Hertz from `500k`, `1M`, `500000`, each with or without `Hz`.
pub fn parse_hertz(text: &str) -> Option<u64> {
    let text = text.strip_suffix("Hz").unwrap_or(text);
    match (text.strip_suffix('k'), text.strip_suffix('M')) {
        (Some(n), _) => decimal(n, 3),
        (_, Some(n)) => decimal(n, 6),
        _ => decimal(text, 0),
    }
}

fn trimmed(text: String) -> String {
    if !text.contains('.') {
        return text;
    }
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The exact time in the largest unit that leaves a whole part: `1.5 ms`.
pub fn time(at: SimTime) -> String {
    let (unit, places) = match at.0 {
        0 => return "0 s".into(),
        1..1_000 => ("ps", 0),
        1_000..1_000_000 => ("ns", 3),
        1_000_000..1_000_000_000 => ("us", 6),
        1_000_000_000..1_000_000_000_000 => ("ms", 9),
        _ => ("s", 12),
    };
    let scale = 10u64.pow(places);
    let (whole, part) = (at.0 / scale, at.0 % scale);
    let width = places as usize;
    format!("{} {unit}", trimmed(format!("{whole}.{part:0width$}")))
}

pub fn volts(microvolts: i64) -> String {
    let sign = if microvolts < 0 { "-" } else { "" };
    let v = microvolts.unsigned_abs();
    let text = trimmed(format!("{}.{:06}", v / 1_000_000, v % 1_000_000));
    format!("{sign}{text} V")
}

pub fn hertz(value: f64) -> String {
    let (scaled, unit) = match value {
        v if v >= 1e6 => (v / 1e6, "MHz"),
        v if v >= 1e3 => (v / 1e3, "kHz"),
        v => (v, "Hz"),
    };
    format!("{} {unit}", trimmed(format!("{scaled:.4}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_exact_or_refused() {
        for (text, ps) in [
            ("2s", 2_000_000_000_000),
            ("1.5ms", 1_500_000_000),
            ("10us", 10_000_000),
            ("0.5ns", 500),
            ("7ps", 7),
        ] {
            assert_eq!(parse_time(text), Some(SimTime(ps)), "{text}");
        }
        for text in ["", "5", "s", "-1s", "0.5ps", "1e3s", "99999999s", ".5s"] {
            assert_eq!(parse_time(text), None, "{text}");
        }
        assert_eq!(time(SimTime(1_500_000_000)), "1.5 ms");
        assert_eq!(time(SimTime(2_000_000_000_000)), "2 s");
        assert_eq!(time(SimTime(999)), "999 ps");
    }

    #[test]
    fn voltages_and_frequencies() {
        assert_eq!(parse_volts("1.65"), Some(1_650_000));
        assert_eq!(parse_volts("3V"), Some(3_000_000));
        assert_eq!(parse_volts("-250mV"), Some(-250_000));
        assert_eq!(parse_volts("V"), None);
        assert_eq!(volts(1_650_000), "1.65 V");
        assert_eq!(volts(-500_000), "-0.5 V");
        assert_eq!(parse_hertz("500k"), Some(500_000));
        assert_eq!(parse_hertz("0.5MHz"), Some(500_000));
        assert_eq!(parse_hertz("115200"), Some(115_200));
        assert_eq!(hertz(1000.0), "1 kHz");
        assert_eq!(hertz(2.5), "2.5 Hz");
    }
}
