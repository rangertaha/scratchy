//! The one way a loop of the workspace keeps time: an interval whose
//! missed ticks are delayed, not burst.
//!
//! `tokio::time::interval` fires the ticks a slow body missed back to back
//! (`MissedTickBehavior::Burst`, its default): a tick that took two
//! minutes against a period of fifteen seconds is followed by eight more
//! at once, each loading the store again with no rest between. Every loop
//! here builds its interval through [`every`] or [`every_from`], which
//! wait a whole period after a late tick
//! (`MissedTickBehavior::Delay`); `tests/it/one_interval.rs` fails on an
//! interval built any other way.

use std::time::Duration;

use tokio::time::{Instant, Interval, MissedTickBehavior};

/// An interval of `period` whose first tick is at once, each late tick
/// followed by a whole `period` before the next.
#[must_use]
pub fn every(period: Duration) -> Interval {
    delayed(tokio::time::interval(period))
}

/// As [`every`], its first tick at `start`.
#[must_use]
pub fn every_from(start: Instant, period: Duration) -> Interval {
    delayed(tokio::time::interval_at(start, period))
}

/// `interval` with its missed ticks delayed.
fn delayed(mut interval: Interval) -> Interval {
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    interval
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Proves a body slower than the period is followed by a whole period,
    /// not by the ticks it missed: over 50 s of paused time at 10 s a
    /// tick, a first body of 25 s leaves ticks at 0, 25, 35 and 45 s, where
    /// a burst would add two at 25 s and one at 30 s.
    #[tokio::test(start_paused = true)]
    async fn a_late_tick_waits_a_whole_period() {
        let start = Instant::now();
        let mut ticks = every(Duration::from_secs(10));
        let mut at = Vec::new();
        loop {
            ticks.tick().await;
            let since = Instant::now().duration_since(start).as_secs();
            if since > 50 {
                break;
            }
            at.push(since);
            if at.len() == 1 {
                tokio::time::sleep(Duration::from_secs(25)).await;
            }
        }
        assert_eq!(at, vec![0, 25, 35, 45]);
    }
}
