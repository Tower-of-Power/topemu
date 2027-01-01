// SPDX-License-Identifier: MPL-2.0
//! The console window's regular line about how fast the game runs: each second
//! while it is below full speed, and now and then at full speed.
//!
//! The desktop reads the status the emulation thread publishes anyway.
use std::{
    fmt::Write as _,
    time::{Duration, Instant},
};

use top_activity::Level;
use top_runtime::Status;

/// The published speed covers the last second, so the first one after a start
/// or a pause is not whole.
const SETTLE: Duration = Duration::from_secs(2);
const SLOW: Duration = Duration::from_secs(1);
const FULL: Duration = Duration::from_secs(10);
/// The part of full speed from which the game is on time.
const ON_TIME: f64 = 0.98;

#[derive(Default)]
pub(super) struct SpeedLine {
    /// Absent while the game does not run at its own pace.
    running: Option<Running>,
}

struct Running {
    since: Instant,
    told: Instant,
    underruns: u64,
    dropped: u64,
}

impl SpeedLine {
    pub(super) fn report(&mut self, status: &Status) {
        if !top_activity::enabled() {
            return;
        }
        if let Some((level, line)) = self.line(status, Instant::now()) {
            top_activity::report(level, top_activity::Area::Game, format_args!("{line}"));
        }
    }

    fn line(&mut self, status: &Status, now: Instant) -> Option<(Level, String)> {
        let own_pace = !status.paused && !status.rewinding && status.fast_forward.is_none();
        let Some(rate) = status.content_rate.filter(|_| own_pace) else {
            self.running = None;
            return None;
        };
        let audio = &status.audio;
        let running = self.running.get_or_insert(Running {
            since: now,
            told: now,
            underruns: audio.underruns,
            dropped: audio.dropped,
        });
        let slow = status.speed < ON_TIME;
        let due = if slow { SLOW } else { FULL };
        if now.saturating_duration_since(running.since) < SETTLE
            || now.saturating_duration_since(running.told) < due
        {
            return None;
        }
        #[allow(clippy::cast_precision_loss)] // Rates are far below 2^52.
        let full = rate.numerator as f64 / rate.denominator.get() as f64;
        let fields = full * status.speed;
        let mut line = format!(
            "Speed: {fields:.1} of {full:.1} fields per second ({:.0} %)",
            status.speed * 100.
        );
        if fields > 0. {
            let _ = write!(line, ", {:.1} ms per field", 1000. / fields);
        }
        let gaps = audio.underruns.saturating_sub(running.underruns);
        let dropped = audio.dropped.saturating_sub(running.dropped);
        let _ = write!(
            line,
            "; sound: {} of {} samples waiting, {gaps} gaps",
            audio.fill, audio.target
        );
        if dropped > 0 {
            let _ = write!(line, ", {dropped} samples dropped");
        }
        running.told = now;
        running.underruns = audio.underruns;
        running.dropped = audio.dropped;
        let level = if slow { Level::Warn } else { Level::Debug };
        Some((level, line))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU64;
    use top_host_api::Ratio;

    fn status(speed: f64) -> Status {
        Status {
            speed,
            content_rate: Some(Ratio {
                numerator: 60,
                denominator: NonZeroU64::MIN,
            }),
            ..Status::default()
        }
    }

    /// The seconds of a minute at which a line comes.
    fn told(status: &Status) -> Vec<u64> {
        let start = Instant::now();
        let mut lines = SpeedLine::default();
        (0..=240_u64)
            .filter(|quarter| {
                let now = start + Duration::from_millis(quarter * 250);
                lines.line(status, now).is_some()
            })
            .map(|quarter| quarter / 4)
            .collect()
    }

    #[test]
    fn a_slow_game_is_told_each_second_and_a_fast_one_now_and_then() {
        assert_eq!(told(&status(0.5)), (2..=60).collect::<Vec<_>>());
        assert_eq!(told(&status(1.)), [10, 20, 30, 40, 50, 60]);
    }

    #[test]
    fn a_line_has_the_speed_and_what_happened_to_the_sound() {
        let start = Instant::now();
        let mut lines = SpeedLine::default();
        let mut status = status(0.5);
        status.audio.underruns = 7;
        assert!(lines.line(&status, start).is_none());
        status.audio.underruns = 10;
        let (level, line) = lines
            .line(&status, start + Duration::from_secs(2))
            .expect("two seconds have passed");
        assert_eq!(level, Level::Warn);
        assert_eq!(
            line,
            "Speed: 30.0 of 60.0 fields per second (50 %), 33.3 ms per field; \
             sound: 0 of 0 samples waiting, 3 gaps"
        );
    }

    #[test]
    fn a_pause_starts_the_wait_again() {
        let start = Instant::now();
        let second = Duration::from_secs(1);
        let mut lines = SpeedLine::default();
        let slow = status(0.5);
        assert!(lines.line(&slow, start).is_none());
        let paused = Status {
            paused: true,
            ..slow
        };
        assert!(lines.line(&paused, start + second * 5).is_none());
        assert!(lines.line(&slow, start + second * 6).is_none());
        assert!(lines.line(&slow, start + second * 7).is_none());
        assert!(lines.line(&slow, start + second * 8).is_some());
    }

    #[test]
    fn a_stopped_game_has_no_time_per_field() {
        let start = Instant::now();
        let mut lines = SpeedLine::default();
        lines.line(&status(0.), start);
        let (_, line) = lines
            .line(&status(0.), start + Duration::from_secs(2))
            .expect("two seconds have passed");
        assert!(line.starts_with("Speed: 0.0 of 60.0 fields per second (0 %); sound"));
    }
}
