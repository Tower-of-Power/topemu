// SPDX-License-Identifier: MPL-2.0
//! Auto HDR for opaque game pixels. In linear Rec.709, a gentle toe holds
//! shadows down. A cubic above 0.55 of a 90% peak / 10% BT.2087 luminance
//! blend lets even blue highlights through. Spare light approaches a preset
//! ceiling exponentially. Stretching channel differences at fixed peak keeps
//! the hue direction and fits both Display P3 and Rec.2020 (BT.2100).
//! Extended sRGB can represent these colours with signed components.
//! Shell pixels bypass the entire transform, including game white scaling.
//!
//! See `docs/research/auto-hdr.md` for the derivation, sources and beam order.
#![forbid(unsafe_code)]

/// Absolute reference white in cd/m² (ITU-R BT.2408-7 §2.1).
pub const DEFAULT_PAPER_WHITE_NITS: f32 = 203.0;

const KNEE: f32 = 0.55;
const LUMA_WEIGHT: f32 = 0.1;
const LUMINANCE: [f32; 3] = [0.2126, 0.7152, 0.0722];
const SRGB: [f32; 4] = [0.04045, 12.92, 0.055, 2.4];
// Componentwise lower bound on every row of both primary conversions.
// For nonnegative RGB this much neutral light can safely be subtracted.
const GAMUT_FLOOR: [f32; 3] = [0.016, 0.072, 0.0];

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

/// Selects a ceiling for additional highlight light and chroma.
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
    toe: f32,
    chroma: f32,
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
        let (ceiling, chroma) = match mode {
            AutoHdrMode::Off => (0.0, 0.0),
            AutoHdrMode::Subtle => (0.5, 0.025),
            AutoHdrMode::Balanced => (1.2, 0.05),
            AutoHdrMode::Vivid => (2.2, 0.08),
        };
        // 1 - exp(-x) <= x. Resolve once, retaining small headroom changes.
        let spare = headroom - 1.0;
        let extra = if ceiling > 0.0 {
            (-ceiling * (-spare / ceiling).exp_m1()).min(spare)
        } else {
            0.0
        };
        Self {
            paper_white_nits: if valid_white {
                paper_white_nits
            } else {
                DEFAULT_PAPER_WHITE_NITS
            },
            headroom,
            extra,
            toe: 0.05 * extra.min(1.0),
            chroma: chroma * (2.0 * extra).min(1.0),
        }
    }

    /// Display peak as a multiple of SDR paper white, before preset strength.
    #[must_use]
    pub const fn headroom(self) -> f32 {
        self.headroom
    }

    /// Expand linear SDR in [0, 1]. Peak stays within headroom. The chroma
    /// stretch multiplies all channel differences by the same positive gain.
    #[must_use]
    pub fn expand_pixel_linear(self, rgb: [f32; 3]) -> [f32; 3] {
        if self.extra == 0.0 {
            return rgb;
        }
        let rgb = rgb.map(|c| nonnegative(c).min(1.0));
        let peak = max_channel(rgb);
        let dark = 1.0 - peak;
        let base = 1.0 - self.toe * dark * dark;
        let drive = peak - LUMA_WEIGHT * (peak - dot(LUMINANCE, rgb));
        if drive <= KNEE {
            return rgb.map(|c| c * base);
        }
        let t = ((drive - KNEE) / (1.0 - KNEE)).min(1.0);
        let highlight = t * t * t;
        let target = peak * base + self.extra * highlight;
        let unit = rgb.map(|c| c / peak);
        let saturation = 1.0 - unit[0].min(unit[1]).min(unit[2]);
        let stretch = (self.chroma * saturation * highlight).min(dot(GAMUT_FLOOR, unit));
        unit.map(|c| (c + (c - 1.0) * stretch) * target)
    }

    /// Relative extended linear RGB. Limit beam overflow with one gain,
    /// retaining signed wide-gamut components. Scale game white once at
    /// presentation.
    #[must_use]
    pub fn encode_extended_linear(self, rgb: [f32; 3]) -> [f32; 3] {
        let rgb = rgb.map(|c| if c.is_finite() { c } else { 0.0 });
        let peak = max_channel(rgb);
        if peak <= self.headroom {
            return rgb;
        }
        rgb.map(|c| (c / peak) * self.headroom)
    }

    /// Normalized HDR10 RGB before quantization. Convert primaries in
    /// linear light and evaluate the reference PQ curve in double precision.
    #[must_use]
    pub fn encode_hdr10_pq(self, rgb: [f32; 3]) -> [f64; 3] {
        rec709_to_rec2020(self.encode_extended_linear(rgb))
            .map(|c| pq_encode(f64::from(c) * f64::from(self.paper_white_nits)))
    }

    /// Fragment constants in nine contiguous four-float rows. Rows are
    /// (knee, maximum extra, headroom, paper white in nits), luminance and weight,
    /// sRGB (breakpoint, divisor, offset, power), PQ (m1, m2, c1, c2),
    /// (c3, peak nits, toe, chroma), three Rec.2020 rows and the gamut floor.
    #[must_use]
    pub const fn shader_uniforms(self) -> [[f32; 4]; 9] {
        const fn padded([r, g, b]: [f32; 3]) -> [f32; 4] {
            [r, g, b, 0.0]
        }
        let [m1, m2, c1, c2, c3] = PQ;
        [
            [KNEE, self.extra, self.headroom, self.paper_white_nits],
            [LUMINANCE[0], LUMINANCE[1], LUMINANCE[2], LUMA_WEIGHT],
            SRGB,
            [m1, m2, c1, c2],
            [c3, PQ_MAX_NITS, self.toe, self.chroma],
            padded(TO_REC2020[0]),
            padded(TO_REC2020[1]),
            padded(TO_REC2020[2]),
            padded(GAMUT_FLOOR),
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
                        if input[0] <= KNEE {
                            assert!(y <= input[0] && y >= 0.95 * input[0]);
                        }
                        previous = y;
                    }
                }
            }
        }
    }

    #[test]
    fn shadows_and_midtones_hold_their_contrast_and_skies_stay_near_sdr() {
        let hdr = params(AutoHdrMode::Vivid, 1600.0);
        identical(hdr.expand_pixel_linear([0.0; 3]), [0.0; 3]);
        for code in 1..=128 {
            let rgb = decode_srgb([code, code / 2, code / 4]);
            let out = hdr.expand_pixel_linear(rgb);
            assert!(out[0] < rgb[0] && out[0] >= 0.95 * rgb[0]);
            close(out.map(|c| c / out[0]), rgb.map(|c| c / rgb[0]));
        }
        let grey = |y| hdr.expand_pixel_linear([y; 3])[0];
        let step = 0.0001;
        let left = grey(KNEE) - grey(KNEE - step);
        let right = grey(KNEE + step) - grey(KNEE);
        assert!(((left - right) / step).abs() < 0.01);
        let sky = decode_srgb([145, 180, 204]);
        assert!((hdr.expand_pixel_linear(sky)[2] - sky[2]).abs() < 0.01);
    }

    #[test]
    fn white_rolls_off_at_the_preset_ceiling_on_high_headroom_displays() {
        for (mode, ceiling) in MODES.into_iter().zip([1.0_f32, 1.5, 2.2, 3.2]) {
            let mut last = 1.0;
            for peak in [200.0, 201.0, 400.0, 800.0, 1200.0, 1600.0, 10_000.0] {
                let hdr = params(mode, peak);
                let white = hdr.expand_pixel_linear([1.0; 3])[0];
                assert!(white >= last && white <= ceiling.min(hdr.headroom()));
                if peak >= 1200.0 {
                    assert!(white >= 0.92 * ceiling);
                }
                last = white;
            }
        }
    }

    #[test]
    fn saturated_highlights_expand_without_rotating_hue() {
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
            let hue = |c: [f32; 3]| {
                let min = c[0].min(c[1]).min(c[2]);
                c.map(|v| (v - min) / (max_channel(c) - min))
            };
            for &mode in &MODES[1..] {
                let hdr = params(mode, 1600.0);
                let output = hdr.expand_pixel_linear(rgb);
                let peak = max_channel(output);
                assert!(peak > 1.0 && peak <= hdr.headroom());
                close(hue(output), hue(rgb));
            }
        }
    }

    #[test]
    fn chroma_can_leave_srgb_but_fits_display_p3_and_rec2020_without_clipping() {
        // D65 linear sRGB -> Display P3, derived from CSS Color 4 primaries.
        let p3 = [
            [0.822_462, 0.177_538, 0.0],
            [0.033_194, 0.966_806, 0.0],
            [0.017_083, 0.072_397, 0.910_52],
        ];
        let hdr = params(AutoHdrMode::Vivid, 1600.0);
        let gold = hdr.expand_pixel_linear([1.0, 0.65, 0.01]);
        assert!(gold[2] < 0.0);
        identical(hdr.encode_extended_linear(gold), gold);
        let codes = [0, 16, 100, 160, 200, 230, 250, 255];
        for r in codes {
            for g in codes {
                for b in codes {
                    let out = hdr.expand_pixel_linear(decode_srgb([r, g, b]));
                    for row in p3.into_iter().chain(TO_REC2020) {
                        assert!((0.0..=hdr.headroom()).contains(&dot(row, out)));
                    }
                }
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
        assert_eq!(hdr.headroom().to_bits(), 50.0_f32.to_bits());
        close(hdr.expand_pixel_linear([1.0; 3]), [3.2; 3]);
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
        let white = hdr.encode_hdr10_pq([hdr.headroom(); 3]);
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
        assert_eq!(size_of_val(&rows), 144);
        let [knee, extra, headroom, white] = rows[0];
        identical([knee, extra, headroom], [0.55, hdr.extra, 5.0]);
        assert_eq!(white.to_bits(), 200.0_f32.to_bits());
        let [r, g, b, weight] = rows[1];
        identical([r, g, b], LUMINANCE);
        assert_eq!(weight.to_bits(), LUMA_WEIGHT.to_bits());
        assert_eq!(rows[2].map(f32::to_bits), SRGB.map(f32::to_bits));
        let [m1, m2, c1, c2] = rows[3];
        let [c3, peak, toe, chroma] = rows[4];
        identical([toe, chroma, 0.0], [0.05, 0.05, 0.0]);
        assert_eq!([m1, m2, c1, c2, c3].map(f32::to_bits), PQ.map(f32::to_bits));
        assert_eq!(peak.to_bits(), 10_000.0_f32.to_bits());
        for (row, expected) in rows[5..]
            .iter()
            .zip(TO_REC2020.into_iter().chain([GAMUT_FLOOR]))
        {
            let &[r, g, b, _] = row;
            identical([r, g, b], expected);
        }
    }
}
