//! Keeps a simulation from getting ahead of the clock on the wall.
//!
//! Purpose: Let host tools with time limits, such as XCP masters, work with a simulated device.
//! Rationale: It waits between slices of a run only, so the guest cannot notice it.
//! Requirements: None
//! Plans: 36@plans/20270101_023010_examples-gcc-socketcan-dbc.md

use sim_kernel::SimTime;
use std::time::{Duration, Instant};

/// A smaller delay is made up for. After a longer one the pace starts again. Making up for more
/// would let periodic frames arrive too fast for some time, which a host tool sees as a fault.
const SLACK: Duration = Duration::from_millis(20);

/// Waits after each slice until as much real time has passed.
#[derive(Default)]
pub struct WallClock {
    /// Virtual time of the last call, and when it is due.
    last: Option<(SimTime, Instant)>,
    lost: Duration,
}

impl WallClock {
    /// Real time by which the simulation fell behind for good.
    pub fn lost(&self) -> Duration {
        self.lost
    }

    /// Sleeps until virtual time `now` is due.
    pub fn keep(&mut self, now: SimTime) {
        let wait = self.wait(now, Instant::now());
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
    }

    /// How long to wait at virtual time `now` and real time `wall`.
    ///
    /// Time that passes while virtual time stands still does not count, as in front of a
    /// debugger or between two requests of a client. The same holds after a restored snapshot.
    fn wait(&mut self, now: SimTime, wall: Instant) -> Duration {
        let (last, due) = self.last.unwrap_or((now, wall));
        let due = match now.0.checked_sub(last.0) {
            None | Some(0) => due.max(wall),
            // Rounded up, or virtual time would get ahead.
            Some(ps) => due + Duration::from_nanos(ps.div_ceil(1000)),
        };
        let behind = wall.saturating_duration_since(due);
        let due = match behind > SLACK {
            true => {
                self.lost += behind;
                wall
            }
            false => due,
        };
        self.last = Some((now, due));
        due.saturating_duration_since(wall)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000_000;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn virtual_time_waits_for_real_time() {
        let (mut c, t) = (WallClock::default(), Instant::now());
        assert_eq!(c.wait(SimTime(0), t), ms(0));
        assert_eq!(c.wait(SimTime(10 * MS), t + ms(2)), ms(8));
        // 5 ms late, and the next slice makes up for it.
        assert_eq!(c.wait(SimTime(20 * MS), t + ms(25)), ms(0));
        assert_eq!(c.wait(SimTime(30 * MS), t + ms(26)), ms(4));
        assert_eq!(c.wait(SimTime(30 * MS + 1), t + ms(30)).as_nanos(), 1);
        assert_eq!(c.lost(), ms(0));
    }

    #[test]
    fn a_slow_computer_loses_time_and_does_not_rush() {
        let (mut c, t) = (WallClock::default(), Instant::now());
        c.wait(SimTime(0), t);
        assert_eq!(c.wait(SimTime(MS), t + ms(301)), ms(0));
        assert_eq!(c.lost(), ms(300));
        assert_eq!(c.wait(SimTime(2 * MS), t + ms(301)), ms(1));
    }

    #[test]
    fn standing_still_and_going_back_cost_nothing() {
        let (mut c, t) = (WallClock::default(), Instant::now());
        c.wait(SimTime(5 * MS), t);
        c.wait(SimTime(5 * MS), t + ms(9000));
        assert_eq!(c.wait(SimTime(6 * MS), t + ms(9000)), ms(1));
        assert_eq!(c.wait(SimTime(0), t + ms(20_000)), ms(0));
        assert_eq!(c.wait(SimTime(MS), t + ms(20_000)), ms(1));
        assert_eq!(c.lost(), ms(0));
    }
}
