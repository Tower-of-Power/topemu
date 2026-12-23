// SPDX-License-Identifier: MPL-2.0
//! Where the core thread's time goes per field, for the log.
use std::{fmt, time::Duration};
use top_runtime::diagnostics::FieldParts;

/// Counts per 0.1 ms, with one last bin for anything longer, so a whole run
/// costs the same memory as ten seconds.
struct Histogram {
    bins: Box<[u32]>,
    count: u32,
    longest: Duration,
}

const BIN_US: u128 = 100;
const BINS: usize = 1001;

impl Default for Histogram {
    fn default() -> Self {
        Self {
            bins: vec![0; BINS].into(),
            count: 0,
            longest: Duration::ZERO,
        }
    }
}

impl Histogram {
    fn add(&mut self, value: Duration) {
        let bin = usize::try_from(value.as_micros() / BIN_US).unwrap_or(usize::MAX);
        let bin = &mut self.bins[bin.min(BINS - 1)];
        *bin = bin.saturating_add(1);
        self.count = self.count.saturating_add(1);
        self.longest = self.longest.max(value);
    }

    /// Nearest rank, reported as the middle of its bin in milliseconds.
    fn percentile(&self, p: u32) -> f64 {
        let rank = u64::from(self.count) * u64::from(p);
        let mut seen = 0;
        let bin = self.bins.iter().position(|&n| {
            seen += u64::from(n) * 100;
            n != 0 && seen >= rank
        });
        match bin {
            Some(bin) if bin < BINS - 1 => (f64::from(u32::try_from(bin).unwrap()) + 0.5) / 10.0,
            _ => self.longest.as_secs_f64() * 1000.0,
        }
    }
}

#[derive(Default)]
pub(super) struct FieldTimes {
    parts: [Histogram; 8],
    slips: u64,
    lost: Duration,
}

impl FieldTimes {
    const NAMES: [&'static str; 8] = [
        "interval", "busy", "machine", "disc", "rewind", "audio", "other", "wait",
    ];

    pub(super) fn add(&mut self, parts: &FieldParts) {
        let values = [
            parts.interval(),
            parts.busy(),
            parts.machine,
            parts.disc,
            parts.rewind,
            parts.audio,
            parts.other,
            parts.wait,
        ];
        for (histogram, value) in self.parts.iter_mut().zip(values) {
            histogram.add(value);
        }
    }

    pub(super) fn slip(&mut self, late: Duration) {
        self.slips += 1;
        self.lost += late;
    }

    pub(super) fn is_empty(&self) -> bool {
        self.parts[0].count == 0
    }

    pub(super) fn slips(&self) -> (u64, Duration) {
        (self.slips, self.lost)
    }
}

/// `interval 16.65/17.05 | busy … ms`, p50 and p99 of each part. The
/// percentiles are taken part by part, so they do not add up; the fields do.
impl fmt::Display for FieldTimes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, (name, histogram)) in Self::NAMES.iter().zip(&self.parts).enumerate() {
            let separator = if i == 0 { "" } else { " | " };
            write!(
                f,
                "{separator}{name} {:.2}/{:.2}",
                histogram.percentile(50),
                histogram.percentile(99)
            )?;
        }
        f.write_str(" ms")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_that_is_late_only_with_its_rewind_capture_reads_as_late() {
        let ms = Duration::from_millis;
        let mut times = FieldTimes::default();
        for field in 0..100 {
            times.add(&FieldParts {
                machine: ms(12),
                rewind: ms(if field == 50 { 9 } else { 6 }),
                ..FieldParts::default()
            });
        }
        let text = times.to_string();
        assert!(text.starts_with("interval 18.05/18.05 | busy 18.05/18.05 | machine 12.05/12.05"));
        assert!(text.contains(" | rewind 6.05/6.05 | "), "{text}");
        times.add(&FieldParts {
            machine: Duration::from_secs(2),
            ..FieldParts::default()
        });
        times.add(&FieldParts {
            machine: Duration::from_secs(2),
            ..FieldParts::default()
        });
        assert!(times.to_string().contains("machine 12.05/2000.00"));
    }
}
