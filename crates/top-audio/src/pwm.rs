// SPDX-License-Identifier: MPL-2.0
//! Canonical 32X level-stream reconstruction. See docs/specs/32x/pwm.md.
use top_state::pod_struct;

mod chip;
pub use chip::{Programming, Pwm, PwmPort, PwmView};

#[path = "pwm_coefficients.rs"]
mod coefficients;

const ONE: i64 = 1 << 40;
const S: u64 = 7;

/// Q40 signal history, Q48 biquad coefficients and exact rational clock phase.
/// The device-rate adaptive converter is a separate host concern.
#[derive(Clone, Copy)]
pub struct PwmReconstruction {
    sample_at: u64,
    source_at: u64,
    next: u64,
    period: u16,
    source: [i16; 2],
    previous: [i64; 2],
    dc: [i64; 2],
    sections: [[[i64; 2]; 3]; 2],
    history: [[i64; 4]; 2],
}
pod_struct!(PwmReconstruction {
    1 => sample_at: u64, 2 => source_at: u64, 3 => next: u64,
    4 => period: u16, 6 => source: [i16; 2],
    7 => previous: [i64; 2], 8 => dc: [i64; 2],
    9 => sections: [[[i64; 2]; 3]; 2], 10 => history: [[i64; 4]; 2],
});

impl Default for PwmReconstruction {
    fn default() -> Self {
        Self::new(0)
    }
}

fn product(value: i64, coefficient: i64) -> i64 {
    i64::try_from(i128::from(value) * i128::from(coefficient) / (1i128 << 48)).unwrap()
}

impl PwmReconstruction {
    #[must_use]
    pub const fn new(at: u64) -> Self {
        Self {
            sample_at: at,
            source_at: at,
            next: (at / S + 4095) * S,
            period: 4095,
            source: [0; 2],
            previous: [0; 2],
            dc: [0; 2],
            sections: [[[0; 2]; 3]; 2],
            history: [[0; 4]; 2],
        }
    }

    #[must_use]
    pub const fn grid(&self) -> u64 {
        self.sample_at
    }

    fn coefficients(&self, pal: bool) -> Option<[[i64; 5]; 3]> {
        let index = usize::from(self.period - 1);
        if pal {
            coefficients::PAL.get(index).copied()
        } else {
            coefficients::NTSC.get(index).copied()
        }
    }

    fn consume(&mut self, at: u64, pal: bool) {
        let coefficients = self.coefficients(pal);
        for channel in 0..2 {
            let input = i64::from(self.source[channel]) * ONE / i64::from(self.period);
            self.dc[channel] = input - self.previous[channel] + self.dc[channel] * 999 / 1000;
            self.previous[channel] = input;
            // Clip only here; the DC history above retains its unclipped value.
            let mut value = self.dc[channel].clamp(-ONE, ONE);
            if let Some(coefficients) = coefficients {
                for (state, [b0, b1, b2, a1, a2]) in
                    self.sections[channel].iter_mut().zip(coefficients)
                {
                    let output = product(value, b0) + state[0];
                    state[0] = product(value, b1) - product(output, a1) + state[1];
                    state[1] = product(value, b2) - product(output, a2);
                    value = output;
                }
            }
            self.history[channel].rotate_left(1);
            self.history[channel][3] = value;
        }
        self.source_at = at;
        self.next = at.saturating_add(u64::from(self.period) * S);
    }

    fn before(&mut self, at: u64, pal: bool) {
        while self.next < at {
            self.consume(self.next, pal);
        }
    }

    fn rate(&mut self, at: u64, period: u16) {
        assert!((1..4096).contains(&period));
        if self.period != period {
            self.period = period;
            self.sections = [[[0; 2]; 3]; 2];
            self.history = [[0; 4]; 2];
            self.source_at = at / S * S;
            self.next = self.source_at + u64::from(period) * S;
        }
    }

    /// Register changes update the source for its next period. Disabled/stopped
    /// hardware still drives the reconstruction producer (without draining FIFOs).
    pub fn configure(
        &mut self,
        at: u64,
        period: u16,
        source: [i16; 2],
        next: Option<u64>,
        pal: bool,
    ) {
        self.before(at, pal);
        self.rate(at, period);
        self.source = source;
        if let Some(next) = next {
            if self.next != next {
                // Enabling a stopped timer restarts its S-clock period.
                // Re-anchor interpolation too, rather than extrapolating
                // beyond the four-point interval during the extended gap.
                self.source_at = next - u64::from(period) * S;
                self.next = next;
            }
        }
    }

    /// One actual FIFO consumption edge, including a held width on underrun.
    pub fn frame(&mut self, at: u64, period: u16, source: [i16; 2], pal: bool) {
        self.before(at, pal);
        self.rate(at, period);
        self.source = source;
        self.consume(at, pal);
    }

    /// Four-point Hermite shape with full difference tangents, delayed two
    /// source periods so that no future guest event or host-buffer lookahead is needed.
    ///
    /// # Panics
    /// If time goes backwards or the state has not passed validation.
    #[must_use]
    pub fn sample(&mut self, at: u64, pal: bool) -> [i32; 2] {
        self.level(at, pal).map(|value| {
            // Interpolation overshoot is retained for the final wide mixer sum.
            i32::try_from(i128::from(value) * 32768 / i128::from(ONE)).unwrap()
        })
    }

    fn level(&mut self, at: u64, pal: bool) -> [i64; 2] {
        assert!(at >= self.sample_at);
        while self.next <= at {
            self.consume(self.next, pal);
        }
        self.sample_at = at;
        let duration = u64::from(self.period) * S;
        let phase =
            i64::try_from((u128::from(at - self.source_at) << 40) / u128::from(duration)).unwrap();
        let multiply = |a: i64, b: i64| {
            i64::try_from(i128::from(a) * i128::from(b) / i128::from(ONE)).unwrap()
        };
        self.history.map(|[a, b, c, d]| {
            let slope_b = c - a;
            let slope_c = d - b;
            let quadratic = 3 * (c - b) - 2 * slope_b - slope_c;
            let cubic = 2 * (b - c) + slope_b + slope_c;
            b + multiply(
                phase,
                slope_b + multiply(phase, quadratic + multiply(phase, cubic)),
            )
        })
    }

    #[must_use]
    pub fn valid(&self, grid: u64, cut: u64) -> bool {
        (1..4096).contains(&self.period)
            && self.sample_at == grid
            && grid <= cut
            && self.next > grid
            && self.source_at <= cut
            && self.next > self.source_at
            && self.next - self.source_at <= u64::from(self.period) * S
            && self.source.iter().all(|v| (-2048..2048).contains(v))
            && self
                .previous
                .iter()
                .all(|v| v.unsigned_abs() <= 2048 * ONE as u64)
            && self
                .dc
                .iter()
                .all(|v| v.unsigned_abs() <= 4096 * ONE as u64)
            && self
                .sections
                .iter()
                .flatten()
                .flatten()
                .chain(self.history.iter().flatten())
                .all(|v| v.unsigned_abs() <= 8 * ONE as u64)
    }
}

#[cfg(test)]
#[allow(clippy::float_arithmetic, clippy::cast_precision_loss)]
mod tests {
    use super::*;

    #[test]
    fn reenabled_timer_reanchors_the_cubic_interval_on_the_sh_clock() {
        let mut audio = PwmReconstruction::new(0);
        audio.configure(0, 4095, [73; 2], None, false);
        let at = 4095 * S - 1;
        let next = (at / S + 4095) * S;
        audio.configure(at, 4095, [73; 2], Some(next), false);
        assert_eq!(audio.source_at, at / S * S);
        assert_eq!(audio.next - audio.source_at, 4095 * S);
        assert!(audio.valid(0, at));
        let _ = audio.sample(next - 1, false);
        assert!(audio.valid(next - 1, next - 1));
    }

    // Single-source (ares), reference 603. Constant widths must remove DC, including
    // the signed wrap and values which the old duty path clipped.
    #[test]
    fn constants_settle_without_a_carrier_and_zero_is_immediately_silent() {
        for raw in [0, 1, 524, 2047, -2048, -1] {
            let mut audio = PwmReconstruction::new(0);
            audio.configure(0, 1046, [raw; 2], None, false);
            for i in 0..=20_001 {
                let output = audio.sample(i * 1046 * S, false);
                if raw == 0 || i >= 20_000 {
                    assert_eq!(output, [0; 2], "raw={raw} period={i}");
                }
            }
            assert!(
                audio
                    .dc
                    .iter()
                    .all(|n| n.unsigned_abs() < (ONE / 100_000_000) as u64)
            );
            // Every host sample in a whole settled second is zero, a stronger
            // carrier-absence assertion than an FFT-bin threshold.
            let begin = 20_002 * 1046 * S;
            for i in 0..48_000 {
                assert_eq!(
                    audio.sample(begin + i * 161_079_525 / 48_000, false),
                    [0; 2]
                );
            }
        }
    }

    #[test]
    fn underrun_holds_the_input_and_source_changes_preserve_dc_history() {
        let mut implicit = PwmReconstruction::new(0);
        implicit.configure(0, 1046, [524, -73], None, false);
        let mut explicit = implicit;
        for i in 1..=200 {
            let at = i * 1046 * S;
            explicit.frame(at, 1046, [524, -73], false);
            assert_eq!(implicit.sample(at, false), explicit.sample(at, false));
        }
        let dc = implicit.dc;
        implicit.configure(201 * 1046 * S, 4095, [0; 2], None, false);
        assert_ne!(implicit.dc, [0; 2]);
        assert_eq!(implicit.history, [[0; 4]; 2]);
        assert!(implicit.dc[0].unsigned_abs() <= dc[0].unsigned_abs());
    }

    // Independent floating reference: direct-form-I IIR and Hermite basis
    // functions rather than the production transposed sections/Horner form.
    #[test]
    #[allow(clippy::too_many_lines)]
    fn square_signed_wrap_and_lowpass_match_reference_within_one_hundredth_pcm_unit() {
        let mut worst = 0.0f64;
        for pal in [false, true] {
            let hz = if pal { 159_610_272 } else { 161_079_525 };
            for period in [1u16, 2, 7, 237, 239, 240, 1046, 4095] {
                let mut audio = PwmReconstruction::new(0);
                audio.configure(0, period, [0; 2], None, pal);
                let fp = hz as f64 / (7.0 * f64::from(period));
                let coefficients = (fp >= 96_000.0).then(|| {
                    [1.0, 3.0, 5.0].map(|k| {
                        let q = 1.0 / (2.0 * (k * core::f64::consts::PI / 12.0).cos());
                        let angle = 2.0 * core::f64::consts::PI * 22_000.0 / fp;
                        let alpha = angle.sin() / (2.0 * q);
                        let c = angle.cos();
                        [
                            (1.0 - c) / 2.0,
                            1.0 - c,
                            (1.0 - c) / 2.0,
                            -2.0 * c,
                            1.0 - alpha,
                        ]
                        .map(|v| v / (1.0 + alpha))
                    })
                });
                let mut previous = 0.0;
                let mut dc = 0.0;
                let mut filters = [[0.0; 4]; 3];
                let mut history = [0.0; 4];
                let mut next_grid = 1u64;
                for i in 1u64..=4000 {
                    let at = i * u64::from(period) * S;
                    // A unit input swing (1→1047), plus signed wrap and clip recovery.
                    let raw: i16 = match i / 22 % 6 {
                        0 | 2 => 1,
                        1 | 3 => 1047,
                        4 => 2047,
                        _ => -2048,
                    };
                    // Output samples before this input use only earlier history.
                    while crate::grid_tick(next_grid, hz) < at {
                        let tick = crate::grid_tick(next_grid, hz);
                        let phase = (tick - (i - 1) * u64::from(period) * S) as f64
                            / (u64::from(period) * S) as f64;
                        let [a, b, c, d] = history;
                        let expected = ((2.0 * phase.powi(3) - 3.0 * phase.powi(2) + 1.0) * b
                            + (phase.powi(3) - 2.0 * phase.powi(2) + phase) * (c - a)
                            + (-2.0 * phase.powi(3) + 3.0 * phase.powi(2)) * c
                            + (phase.powi(3) - phase.powi(2)) * (d - b))
                            * 32768.0;
                        let actual = audio.level(tick, pal)[0] as f64 * 32768.0 / ONE as f64;
                        let error = (actual - expected).abs();
                        assert!(
                            error < 0.01,
                            "pal={pal} P={period} i={i} actual={actual} expected={expected}"
                        );
                        worst = worst.max(error);
                        next_grid += 1;
                    }
                    audio.frame(at, period, [raw; 2], pal);
                    let input = f64::from(raw) / f64::from(period);
                    dc = input - previous + 0.999 * dc;
                    previous = input;
                    let mut value = dc.clamp(-1.0, 1.0);
                    if let Some(coefficients) = coefficients {
                        for (state, [b0, b1, b2, a1, a2]) in filters.iter_mut().zip(coefficients) {
                            let output = b0 * value + b1 * state[0] + b2 * state[1]
                                - a1 * state[2]
                                - a2 * state[3];
                            *state = [value, state[0], output, state[2]];
                            value = output;
                        }
                    }
                    history.rotate_left(1);
                    history[3] = value;
                }
            }
        }
        assert!(worst < 0.01, "before PCM quantization: {worst}");
    }

    #[test]
    fn chunking_and_stopped_short_periods_are_identical() {
        for period in [1, 2, 1046, 4095] {
            let mut whole = PwmReconstruction::new(0);
            whole.configure(0, period, [73, -31], None, true);
            let mut split = whole;
            for i in 0..1000 {
                let at = crate::grid_tick(i, 159_610_272);
                let expected = whole.sample(at, true);
                if i % 17 == 0 {
                    assert_eq!(split.sample(at, true), expected);
                }
            }
            assert_eq!(
                split.sample(crate::grid_tick(1000, 159_610_272), true),
                whole.sample(crate::grid_tick(1000, 159_610_272), true)
            );
        }
    }
}

#[cfg(test)]
#[allow(clippy::float_arithmetic, clippy::cast_precision_loss)]
mod coefficient_tests {
    use super::*;

    #[test]
    fn all_sections_are_stable_and_within_half_a_q48_unit() {
        for (table, hz) in [
            (&coefficients::NTSC[..], 161_079_525u64),
            (&coefficients::PAL[..], 159_610_272),
        ] {
            for (index, sections) in table.iter().enumerate() {
                let period = u32::try_from(index + 1).unwrap();
                let angle =
                    2.0 * core::f64::consts::PI * 22_000.0 * 7.0 * f64::from(period) / hz as f64;
                for (row, k) in sections.iter().zip([1.0, 3.0, 5.0]) {
                    let q = 1.0 / (2.0 * (k * core::f64::consts::PI / 12.0).cos());
                    let alpha = angle.sin() / (2.0 * q);
                    let c = angle.cos();
                    for (actual, value) in row.iter().zip([
                        (1.0 - c) / 2.0,
                        1.0 - c,
                        (1.0 - c) / 2.0,
                        -2.0 * c,
                        1.0 - alpha,
                    ]) {
                        assert!(
                            (*actual as f64 - value / (1.0 + alpha) * (1u64 << 48) as f64).abs()
                                <= 0.5
                        );
                    }
                    let [_, _, _, a1, a2] = *row;
                    assert!(a2.unsigned_abs() < (1u64 << 48));
                    assert!((1i64 << 48) + a1 + a2 > 0);
                    assert!((1i64 << 48) - a1 + a2 > 0);
                }
            }
        }
    }
}
