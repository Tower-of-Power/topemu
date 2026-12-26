// SPDX-License-Identifier: MPL-2.0
//! Auto HDR for opaque game pixels. All light here is linear Rec.709 relative
//! to SDR paper white until the final encoding. The presentation backend owns
//! display discovery, swapchain selection and the platform's white scale.
//!
//! See `docs/research/auto-hdr.md` for the derivation, sources and beam order.
#![forbid(unsafe_code)]

/// Absolute reference white in cd/m² (ITU-R BT.2408-7 §2.1).
pub const DEFAULT_PAPER_WHITE_NITS: f32 = 203.0;

const PIVOT: f32 = 0.45;
const LUMINANCE: [f32; 3] = [0.2126, 0.7152, 0.0722];
const SRGB: [f32; 4] = [0.04045, 12.92, 0.055, 2.4];

// Linear D65 primaries, one destination channel per row (BT.2087).
const TO_REC2020: [[f32; 3]; 3] = [
    [0.627_403_9, 0.329_283, 0.043_313_1],
    [0.069_097_3, 0.919_540_4, 0.011_362_3],
    [0.016_391_4, 0.088_013_3, 0.895_595_3],
];

// BT.2100-3 Table 4. All five fractions are exact even in the shader's f32.
const PQ_MAX_NITS: f32 = 10_000.0;
const PQ: [f32; 5] = [
    2610.0 / 16384.0,
    2523.0 / 32.0,
    3424.0 / 4096.0,
    2413.0 / 128.0,
    2392.0 / 128.0,
];

/// Fraction of the display's extra light available to SDR highlights.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AutoHdrMode {
    #[default]
    Off,
    Subtle,
    Balanced,
    Vivid,
}

/// The encoding of the actual presentation surface, independent of user intent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HdrOutputSpace {
    #[default]
    Sdr,
    ExtendedLinear,
    Hdr10Pq,
}

/// Display preferences. An unset paper white uses the reference white
/// (native white on EDR). An explicit peak can only lower the display limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HdrSettings {
    pub mode: AutoHdrMode,
    pub paper_white_nits: Option<u16>,
    pub peak_nits: Option<u16>,
}

/// Display light in cd/m². On a relative EDR display use paper white times
/// the reported headroom as the peak, and keep the output relative.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HdrCalibration {
    pub paper_white_nits: f32,
    pub peak_nits: f32,
}

impl Default for HdrCalibration {
    fn default() -> Self {
        Self {
            paper_white_nits: DEFAULT_PAPER_WHITE_NITS,
            peak_nits: DEFAULT_PAPER_WHITE_NITS,
        }
    }
}

/// Resolved once per change of mode, paper white or display headroom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HdrParams {
    paper_white_nits: f32,
    headroom: f32,
    extra: f32,
}

impl HdrParams {
    /// Invalid calibration or no light above paper white disables expansion.
    #[must_use]
    pub fn new(mode: AutoHdrMode, calibration: HdrCalibration) -> Self {
        let HdrCalibration {
            paper_white_nits,
            peak_nits,
        } = calibration;
        let valid_white = (1.0..=PQ_MAX_NITS).contains(&paper_white_nits);
        let headroom = if valid_white && peak_nits.is_finite() {
            (peak_nits.min(PQ_MAX_NITS) / paper_white_nits).max(1.0)
        } else {
            1.0
        };
        let strength = match mode {
            AutoHdrMode::Off => 0.0,
            AutoHdrMode::Subtle => 0.25,
            AutoHdrMode::Balanced => 0.5,
            AutoHdrMode::Vivid => 1.0,
        };
        Self {
            paper_white_nits: if valid_white {
                paper_white_nits
            } else {
                DEFAULT_PAPER_WHITE_NITS
            },
            headroom,
            extra: strength * (headroom - 1.0),
        }
    }

    /// Display peak as a multiple of SDR paper white, before preset strength.
    #[must_use]
    pub const fn headroom(self) -> f32 {
        self.headroom
    }

    /// Expand linear SDR in [0, 1]. The cubic adds light with zero slope at
    /// both ends. Weighting the increment by RGB / max(RGB) preserves hue
    /// and limits the brightest channel to the available headroom.
    #[must_use]
    pub fn expand_pixel_linear(self, rgb: [f32; 3]) -> [f32; 3] {
        if self.extra == 0.0 {
            return rgb;
        }
        let rgb = rgb.map(|c| nonnegative(c).min(1.0));
        let y = dot(LUMINANCE, rgb);
        if y <= PIVOT {
            return rgb;
        }
        let t = ((y - PIVOT) / (1.0 - PIVOT)).min(1.0);
        let extra = self.extra * (t * t * (3.0 - 2.0 * t)).min(1.0);
        let peak = max_channel(rgb); // Positive because Y exceeds the pivot.
        rgb.map(|c| c + (c / peak) * extra)
    }

    /// Relative extended linear RGB. A beam or mask may have introduced
    /// over-range light after expansion. Limit it with one gain for all
    /// channels. Multiply by the platform white scale once at presentation.
    #[must_use]
    pub fn encode_extended_linear(self, rgb: [f32; 3]) -> [f32; 3] {
        let rgb = rgb.map(nonnegative);
        let peak = max_channel(rgb);
        if peak > self.headroom {
            rgb.map(|c| (c / peak) * self.headroom)
        } else {
            rgb
        }
    }

    /// Normalized HDR10 RGB before quantization. Convert primaries in
    /// linear light and evaluate the reference PQ curve in double precision.
    #[must_use]
    pub fn encode_hdr10_pq(self, rgb: [f32; 3]) -> [f64; 3] {
        rec709_to_rec2020(self.encode_extended_linear(rgb))
            .map(|c| pq_encode(f64::from(c) * f64::from(self.paper_white_nits)))
    }

    /// Fragment constants in eight contiguous four-float rows. Rows are
    /// (pivot, maximum extra, headroom, paper white in nits), luminance,
    /// sRGB (breakpoint, divisor, offset, power), PQ (m1, m2, c1, c2),
    /// PQ (c3, peak nits), then the three Rec.2020 matrix rows.
    #[must_use]
    pub const fn shader_uniforms(self) -> [[f32; 4]; 8] {
        const fn padded([r, g, b]: [f32; 3]) -> [f32; 4] {
            [r, g, b, 0.0]
        }
        let [m1, m2, c1, c2, c3] = PQ;
        [
            [PIVOT, self.extra, self.headroom, self.paper_white_nits],
            padded(LUMINANCE),
            SRGB,
            [m1, m2, c1, c2],
            [c3, PQ_MAX_NITS, 0.0, 0.0],
            padded(TO_REC2020[0]),
            padded(TO_REC2020[1]),
            padded(TO_REC2020[2]),
        ]
    }
}

fn nonnegative(c: f32) -> f32 {
    if c.is_finite() { c.max(0.0) } else { 0.0 }
}

fn max_channel([r, g, b]: [f32; 3]) -> f32 {
    r.max(g).max(b)
}

fn dot([wr, wg, wb]: [f32; 3], [r, g, b]: [f32; 3]) -> f32 {
    wr * r + wg * g + wb * b
}

/// Full-range sRGB to linear Rec.709.
#[must_use]
pub fn decode_srgb(rgb: [u8; 3]) -> [f32; 3] {
    let [threshold, divisor, offset, power] = SRGB;
    rgb.map(|c| {
        let v = f32::from(c) / 255.0;
        if v <= threshold {
            v / divisor
        } else {
            ((v + offset) / (1.0 + offset)).powf(power)
        }
    })
}

/// Full-range CRT power law with ideal black (BT.1886, gamma 2.4).
#[must_use]
pub fn decode_crt(rgb: [u8; 3]) -> [f32; 3] {
    rgb.map(|c| (f32::from(c) / 255.0).powf(2.4))
}

/// Change primaries in linear light, with D65 white in both spaces.
#[must_use]
pub fn rec709_to_rec2020(rgb: [f32; 3]) -> [f32; 3] {
    TO_REC2020.map(|row| dot(row, rgb))
}

/// ST 2084 inverse EOTF from absolute display light to a normalized code.
/// Choose code zero for black, including the sub-code floor of the formula.
#[must_use]
pub fn pq_encode(nits: f64) -> f64 {
    if !nits.is_finite() || nits <= 0.0 {
        return 0.0;
    }
    let [m1, m2, c1, c2, c3] = PQ.map(f64::from);
    let u = (nits / f64::from(PQ_MAX_NITS)).min(1.0).powf(m1);
    ((c1 + c2 * u) / (1.0 + c3 * u)).powf(m2)
}

/// ST 2084 display EOTF from a normalized code to cd/m².
#[must_use]
pub fn pq_decode(code: f64) -> f64 {
    if !code.is_finite() || code <= 0.0 {
        return 0.0;
    }
    let [m1, m2, c1, c2, c3] = PQ.map(f64::from);
    let v = code.min(1.0).powf(1.0 / m2);
    let u = (v - c1).max(0.0) / (c2 - c3 * v);
    f64::from(PQ_MAX_NITS) * u.powf(1.0 / m1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODES: [AutoHdrMode; 4] = [
        AutoHdrMode::Off,
        AutoHdrMode::Subtle,
        AutoHdrMode::Balanced,
        AutoHdrMode::Vivid,
    ];

    fn params(mode: AutoHdrMode, peak_nits: f32) -> HdrParams {
        HdrParams::new(
            mode,
            HdrCalibration {
                paper_white_nits: 200.0,
                peak_nits,
            },
        )
    }

    fn identical(actual: [f32; 3], expected: [f32; 3]) {
        assert_eq!(actual.map(f32::to_bits), expected.map(f32::to_bits));
    }

    fn close(actual: [f32; 3], expected: [f32; 3]) {
        for (a, b) in actual.into_iter().zip(expected) {
            assert!((a - b).abs() < 1e-6, "{actual:?} vs {expected:?}");
        }
    }

    #[test]
    fn sdr_decoding_straddles_the_srgb_breakpoint() {
        close(
            decode_srgb([10, 11, 128]),
            [0.003_035_27, 0.003_346_54, 0.215_860_5],
        );
        close(decode_crt([0, 128, 255]), [0.0, 0.191_253, 1.0]);
        identical(decode_srgb([0, 255, 0]), [0.0, 1.0, 0.0]);
    }

    #[test]
    fn off_and_no_headroom_are_bit_exact() {
        for mode in MODES {
            for peak in [100.0, 200.0, 1000.0] {
                if mode != AutoHdrMode::Off && peak > 200.0 {
                    continue;
                }
                let hdr = params(mode, peak);
                for code in 0..=255 {
                    let rgb = decode_srgb([code, 255, 255 - code]);
                    identical(hdr.expand_pixel_linear(rgb), rgb);
                }
            }
        }
    }

    #[test]
    fn both_eight_bit_ramps_increase_strictly_and_stay_bounded() {
        for mode in MODES {
            for peak in [200.0, 201.0, 1000.0, 10_000.0] {
                let hdr = params(mode, peak);
                for decode in [decode_srgb, decode_crt] {
                    let mut previous = -1.0;
                    for code in 0..=255 {
                        let input = decode([code; 3]);
                        let output = hdr.expand_pixel_linear(input);
                        let y = output[0];
                        identical(output, [y; 3]);
                        assert!(y > previous && y <= hdr.headroom(), "{mode:?} {code}");
                        if input[0] <= PIVOT {
                            identical(output, input);
                        }
                        previous = y;
                    }
                }
            }
        }
    }

    #[test]
    fn pivot_preserves_midtones_and_joins_with_unit_slope() {
        let hdr = params(AutoHdrMode::Vivid, 1000.0);
        for rgb in [[0.0; 3], [0.18; 3], [PIVOT; 3], [0.8, 0.3, 0.1]] {
            identical(hdr.expand_pixel_linear(rgb), rgb);
        }
        let grey = |y| hdr.expand_pixel_linear([y; 3])[0];
        let step = 0.0001;
        let slope = (grey(PIVOT + step) - grey(PIVOT)) / step;
        assert!((slope - 1.0).abs() < 0.01);
        close(hdr.expand_pixel_linear([0.725; 3]), [2.725; 3]);
        let end_slope = (grey(1.0) - grey(1.0 - step)) / step;
        assert!((end_slope - 1.0).abs() < 0.01);
    }

    #[test]
    fn presets_use_their_fraction_of_spare_light() {
        for (mode, endpoint) in MODES.into_iter().zip([1.0, 2.0, 3.0, 5.0]) {
            let hdr = params(mode, 1000.0);
            identical(hdr.expand_pixel_linear([1.0; 3]), [endpoint; 3]);
        }
    }

    #[test]
    fn saturated_colours_preserve_channel_ratios_and_black_channels() {
        let hdr = params(AutoHdrMode::Vivid, 1000.0);
        for rgb in [
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 0.65, 0.01],
            [0.01, 0.85, 1.0],
            [0.95, 0.99, 0.2],
        ] {
            let output = hdr.expand_pixel_linear(rgb);
            let peak = max_channel(output);
            assert!(peak <= hdr.headroom());
            if dot(LUMINANCE, rgb) <= PIVOT {
                identical(output, rgb);
            } else {
                assert!(peak > max_channel(rgb));
                close(output.map(|c| c / peak), rgb.map(|c| c / max_channel(rgb)));
            }
        }
    }

    #[test]
    fn invalid_calibration_disables_boost_and_peak_is_capped() {
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for hdr in [
                params(AutoHdrMode::Vivid, bad),
                HdrParams::new(
                    AutoHdrMode::Vivid,
                    HdrCalibration {
                        paper_white_nits: bad,
                        peak_nits: 1000.0,
                    },
                ),
            ] {
                identical(hdr.expand_pixel_linear([1.0; 3]), [1.0; 3]);
                assert!(
                    hdr.shader_uniforms()
                        .iter()
                        .flatten()
                        .all(|c| c.is_finite())
                );
            }
        }
        let hdr = params(AutoHdrMode::Vivid, f32::MAX);
        identical(hdr.expand_pixel_linear([1.0; 3]), [50.0; 3]);
        let bad = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY];
        identical(hdr.expand_pixel_linear(bad), [0.0; 3]);
        assert!(hdr.encode_hdr10_pq(bad).into_iter().all(f64::is_finite));
    }

    #[test]
    fn extended_linear_preserves_white_and_limits_beam_overflow_together() {
        let hdr = params(AutoHdrMode::Vivid, 1000.0);
        identical(hdr.encode_extended_linear([1.0; 3]), [1.0; 3]);
        identical(hdr.encode_extended_linear([5.0; 3]), [5.0; 3]);
        identical(
            hdr.encode_extended_linear([8.0, 4.0, 2.0]),
            [5.0, 2.5, 1.25],
        );
    }

    #[test]
    fn pq_matches_absolute_light_and_round_trips() {
        for (nits, code) in [
            (0.0, 0.0),
            (100.0, 0.508_078_421_517),
            (1000.0, 0.751_827_096_247),
            (10_000.0, 1.0),
        ] {
            let signal = pq_encode(nits);
            assert!((signal - code).abs() < 1e-10);
            assert!((pq_decode(signal) - nits).abs() < 1e-7);
        }
        for code in 1..=1023 {
            let signal = f64::from(code) / 1023.0;
            assert!((pq_encode(pq_decode(signal)) - signal).abs() < 1e-10);
        }
    }

    #[test]
    fn rec2020_preserves_d65_and_precedes_pq() {
        close(rec709_to_rec2020([1.0; 3]), [1.0; 3]);
        let hdr = params(AutoHdrMode::Vivid, 1000.0);
        let white = hdr.encode_hdr10_pq(hdr.expand_pixel_linear([1.0; 3]));
        for code in white {
            assert!((pq_decode(code) - 1000.0).abs() < 0.001);
        }
        let red = hdr.encode_hdr10_pq([1.0, 0.0, 0.0]);
        for (code, weight) in red.into_iter().zip([0.627_403_9, 0.069_097_3, 0.016_391_4]) {
            assert!((pq_decode(code) - 200.0 * weight).abs() < 0.0001);
        }
    }

    #[test]
    fn shader_rows_match_reference_units_and_matrix_order() {
        let hdr = params(AutoHdrMode::Balanced, 1000.0);
        let rows = hdr.shader_uniforms();
        assert_eq!(size_of_val(&rows), 128);
        let [pivot, extra, headroom, white] = rows[0];
        identical([pivot, extra, headroom], [0.45, 2.0, 5.0]);
        assert_eq!(white.to_bits(), 200.0_f32.to_bits());
        let [r, g, b, _] = rows[1];
        identical([r, g, b], LUMINANCE);
        assert_eq!(rows[2].map(f32::to_bits), SRGB.map(f32::to_bits));
        let [m1, m2, c1, c2] = rows[3];
        let [c3, peak, _, _] = rows[4];
        assert_eq!([m1, m2, c1, c2, c3].map(f32::to_bits), PQ.map(f32::to_bits));
        assert_eq!(peak.to_bits(), 10_000.0_f32.to_bits());
        for (row, expected) in rows[5..].iter().zip(TO_REC2020) {
            let &[r, g, b, _] = row;
            identical([r, g, b], expected);
        }
    }
}
