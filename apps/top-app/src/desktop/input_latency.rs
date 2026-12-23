// SPDX-License-Identifier: MPL-2.0
//! Input latency in the session diagnostic log: one line for each few seconds
//! in which a control changed. The recorder has the same numbers per picture.
use std::time::Duration;
use top_runtime::performance::latency::Latency;

const PERIOD: Duration = Duration::from_secs(5);
/// More pictures than [`PERIOD`] has on any display the core locks to.
const LIMIT: usize = 2048;

#[derive(Default)]
pub(super) struct Window {
    start: Option<Duration>,
    to_latch: Vec<f64>,
    to_return: Vec<f64>,
    to_submit: Vec<f64>,
    missed: usize,
}

impl Window {
    /// Add one presented picture. Returns the line of a period that ended.
    pub(super) fn push(&mut self, now: Duration, latency: &Latency) -> Option<String> {
        for (values, value) in [
            (&mut self.to_latch, latency.dequeue_to_latch_ms),
            (&mut self.to_return, latency.dequeue_to_return_ms),
            (&mut self.to_submit, latency.latch_to_submit_ms),
        ] {
            if values.len() < LIMIT {
                values.extend(value);
            }
        }
        self.missed += usize::from(latency.missed_latch == Some(true));
        let start = *self.start.get_or_insert(now);
        if now.saturating_sub(start) < PERIOD {
            return None;
        }
        self.finish()
    }

    /// Close the period. A period without a control change has no line.
    pub(super) fn finish(&mut self) -> Option<String> {
        let mut period = std::mem::take(self);
        if period.to_return.is_empty() {
            return None;
        }
        Some(format!(
            "Input latency: {} control changes shown, {} missed a latch | p50/p95/p99 ms: read to latch {}, read to swap return {}, latch to submit {}",
            period.to_return.len(),
            period.missed,
            percentiles(&mut period.to_latch),
            percentiles(&mut period.to_return),
            percentiles(&mut period.to_submit),
        ))
    }
}

/// Nearest-rank percentiles, as `top-perf` prints them.
fn percentiles(values: &mut [f64]) -> String {
    values.sort_by(f64::total_cmp);
    let rank = |percent: usize| {
        let rank = (values.len() * percent).div_ceil(100).saturating_sub(1);
        values
            .get(rank)
            .map_or_else(|| "n/a".to_owned(), |value| format!("{value:.2}"))
    };
    format!("{}/{}/{}", rank(50), rank(95), rank(99))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(change: Option<f64>, missed: bool) -> Latency {
        Latency {
            input_publication: Some(1),
            input_change: change.map(|_| 1),
            dequeue_to_latch_ms: change,
            dequeue_to_return_ms: change.map(|ms| ms + 16.),
            missed_latch: change.map(|_| missed),
            ..Latency::default()
        }
    }

    #[test]
    fn a_period_with_changes_gets_one_line_and_a_quiet_one_none() {
        let mut window = Window::default();
        let at = Duration::from_secs;
        assert_eq!(window.push(at(1), &picture(None, false)), None);
        assert_eq!(window.push(at(6), &picture(None, false)), None);

        assert_eq!(window.push(at(7), &picture(Some(2.), false)), None);
        assert_eq!(window.push(at(8), &picture(Some(6.), true)), None);
        assert_eq!(
            window.push(at(12), &picture(None, false)).unwrap(),
            "Input latency: 2 control changes shown, 1 missed a latch | p50/p95/p99 ms: read to latch 2.00/6.00/6.00, read to swap return 18.00/22.00/22.00, latch to submit n/a/n/a/n/a"
        );
        assert_eq!(window.finish(), None, "the period was closed");
        assert_eq!(window.push(at(20), &picture(Some(1.), false)), None);
        assert!(window.finish().is_some(), "a game that closes mid-period");
    }
}
