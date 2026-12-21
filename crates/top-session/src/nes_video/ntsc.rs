// SPDX-License-Identifier: MPL-2.0
//! Presentation-class integer fixed-point NTSC / PAL composite video filter
//! (ADR-0005, ADR-0029 §5.1, `S-NES-PPU` §10).
//!
//! Synthesizes each scanline's composite waveform directly from the canonical
//! `PixelCode` dot stream and exact raster-derived subcarrier phase
//! (`carrier_phase_at_dot`), then demodulates luminance (`Y`) and quadrature
//! chroma (`I`/`Q` for NTSC `RP2C02G`, `U`/`V` for PAL `RP2C07`/`UA6538`)
//! strictly in Q14/Q15 integer fixed-point arithmetic (zero floating point).
//!
//! Because one full colour-subcarrier cycle spans 12 half-master ticks while
//! each NTSC dot spans 8 ticks (`2/3` cycle) and each scanline advances phase
//! by `+4 mod 12`, flat colour regions cancel the carrier cleanly while sharp
//! horizontal transitions exhibit authentic phase-dependent dot crawl, chroma
//! crosstalk, and narrower `Q` chroma bandwidth.

use alloc::boxed::Box;

use top_core::{
    av::PixelCode,
    nes::{NesVideoMetadata, PpuRevision, carrier_phase_at_dot},
};

use super::palette_data::{
    ATTEN_Q15, BLACK_RAW_Q14, HIGH_RAW_Q14, LOW_RAW_Q14, NTSC_DEMOD_I_Q14, NTSC_DEMOD_Q_Q14,
    PAL_DEMOD_U_Q14, PAL_DEMOD_V_Q14,
};

/// Active NES picture width in PPU dots (`1..=256`).
pub(super) const ACTIVE_WIDTH: usize = 256;
/// Border/padding dots on each side of the active picture for filter support.
pub(super) const PAD_DOTS: usize = 4;
/// Total dots per padded scanline fed into the composite filter.
pub(super) const LINE_DOTS: usize = ACTIVE_WIDTH + 2 * PAD_DOTS;

const Q14_ONE: i32 = 1 << 14;
const Q14_HALF: i32 = 1 << 13;
const Q15_HALF: i32 = 1 << 14;
const MAX_SUBDOTS: usize = 10;
const MAX_SAMPLES: usize = LINE_DOTS * MAX_SUBDOTS;

// Rec. 601 YIQ -> RGB matrix coefficients scaled by Q14 (`16_384`).
const YIQ_R_I_Q14: i64 = 15_668; // +0.9563
const YIQ_R_Q_Q14: i64 = 10_174; // +0.6210
const YIQ_G_I_Q14: i64 = -4_458; // -0.2721
const YIQ_G_Q_Q14: i64 = -10_607; // -0.6474
const YIQ_B_I_Q14: i64 = -18_137; // -1.1070
const YIQ_B_Q_Q14: i64 = 27_928; // +1.7046

// Rec. 601 YUV -> RGB matrix coefficients scaled by Q14 (`16_384`).
const YUV_R_V_Q14: i64 = 18_675; // +1.13983
const YUV_G_U_Q14: i64 = -6_466; // -0.39465
const YUV_G_V_Q14: i64 = -9_513; // -0.58060
const YUV_B_U_Q14: i64 = 33_294; // +2.03211

/// Presentation-class composite video filter selection (ADR-0005, ADR-0029 §5.1).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum NtscFilter {
    /// Direct RGB lookup through the active [`super::NesPalette`] without composite modulation.
    #[default]
    Off,
    /// Integer fixed-point composite modulator and demodulator driven by
    /// raster-derived subcarrier phase (`carrier_phase_at_dot`).
    Composite,
}

/// Reusable heap-backed scanline workspace for the composite filter.
pub(super) struct CompositeScratch {
    samples: Box<[i16; MAX_SAMPLES]>,
    phases: Box<[u8; MAX_SAMPLES]>,
}

impl CompositeScratch {
    pub(super) fn new() -> Self {
        Self {
            samples: Box::new([0; MAX_SAMPLES]),
            phases: Box::new([0; MAX_SAMPLES]),
        }
    }
}

/// Modulate and demodulate one padded visible scanline (`dots[PAD_DOTS..PAD_DOTS+256]`
/// correspond to PPU dots `1..=256`) using exact subcarrier phase from
/// [`carrier_phase_at_dot`].
pub(super) fn filter_scanline(
    scratch: &mut CompositeScratch,
    dots: &[PixelCode; LINE_DOTS],
    meta: NesVideoMetadata,
    line_offset: u16,
    omitted_dots_before: u8,
    out_rgb: &mut [[u8; 3]; ACTIVE_WIDTH],
) {
    let rev = PpuRevision::from_timing(meta.timing);
    let subdots = usize::from(rev.dot_phase_advance());
    let is_pal = rev != PpuRevision::Rp2c02g;

    // Anchor exact subcarrier phase at active pixel x=0 (PPU dot 1) via core's
    // zero-array phase formula, then step back by PAD_DOTS to start dots[0].
    let (dot1_phase, pal_v) = carrier_phase_at_dot(meta, line_offset, 1, omitted_dots_before);
    let back = (PAD_DOTS * subdots) % 12;
    let mut phase = (usize::from(dot1_phase) + 12 - back) % 12;

    let mut write_idx = 0usize;
    for &code in dots {
        let blank = (code.0 & PixelCode::SOURCE_BLANK) != 0;
        let color6 = u8::try_from(code.0 & 0x3f).unwrap_or(0);
        let emphasis = u8::try_from((code.0 >> 6) & 0x07).unwrap_or(0);
        for _ in 0..subdots {
            scratch.samples[write_idx] = if is_pal {
                sample_pal_q14(color6, emphasis, blank, phase, pal_v)
            } else {
                sample_ntsc_q14(color6, emphasis, blank, phase)
            };
            scratch.phases[write_idx] = u8::try_from(phase).unwrap_or(0);
            phase = if phase == 11 { 0 } else { phase + 1 };
            write_idx += 1;
        }
    }

    let half_dot = subdots / 2;
    for (x, dst) in out_rgb.iter_mut().enumerate() {
        let center = (x + PAD_DOTS) * subdots + half_dot;
        *dst = if is_pal {
            demodulate_pal_pixel(&scratch.samples, &scratch.phases, center, pal_v)
        } else {
            demodulate_ntsc_pixel(&scratch.samples, &scratch.phases, center)
        };
    }
}

#[must_use]
const fn in_color_phase(phase: usize, chroma: usize) -> bool {
    ((phase + chroma) % 12) < 6
}

#[must_use]
const fn reflect_pal_chroma(chroma: usize) -> usize {
    let reflected = (16 - chroma) % 12;
    if reflected == 0 { 12 } else { reflected }
}

#[must_use]
fn sample_ntsc_q14(color6: u8, emphasis_rgb: u8, blank: bool, phase: usize) -> i16 {
    if blank {
        return 0;
    }
    let chroma = usize::from(color6 & 0x0f);
    if chroma >= 0x0e {
        return 0;
    }
    let luma = usize::from((color6 >> 4) & 0x03);
    let mut level = i32::from(match chroma {
        0x00 => HIGH_RAW_Q14[luma],
        0x0d => LOW_RAW_Q14[luma],
        _ if in_color_phase(phase, chroma) => HIGH_RAW_Q14[luma],
        _ => LOW_RAW_Q14[luma],
    });
    let attenuated = ((emphasis_rgb & 0x01) != 0 && in_color_phase(phase, 0))
        || ((emphasis_rgb & 0x02) != 0 && in_color_phase(phase, 4))
        || ((emphasis_rgb & 0x04) != 0 && in_color_phase(phase, 8));
    if attenuated {
        level = (level * i32::from(ATTEN_Q15) + Q15_HALF) >> 15;
    }
    let sig = level - i32::from(BLACK_RAW_Q14);
    i16::try_from(sig).unwrap_or(0)
}

#[must_use]
fn sample_pal_q14(color6: u8, emphasis_rgb: u8, blank: bool, phase: usize, pal_v: bool) -> i16 {
    if blank {
        return 0;
    }
    let chroma = usize::from(color6 & 0x0f);
    if chroma >= 0x0e {
        return 0;
    }
    let luma = usize::from((color6 >> 4) & 0x03);
    let mut level = i32::from(match chroma {
        0x00 => HIGH_RAW_Q14[luma],
        0x0d => LOW_RAW_Q14[luma],
        _ => {
            let eff = if pal_v {
                reflect_pal_chroma(chroma)
            } else {
                chroma
            };
            if in_color_phase(phase, eff) {
                HIGH_RAW_Q14[luma]
            } else {
                LOW_RAW_Q14[luma]
            }
        }
    });
    let (r_phase, g_phase) = if pal_v { (4, 0) } else { (0, 4) };
    let attenuated = ((emphasis_rgb & 0x01) != 0 && in_color_phase(phase, r_phase))
        || ((emphasis_rgb & 0x02) != 0 && in_color_phase(phase, g_phase))
        || ((emphasis_rgb & 0x04) != 0 && in_color_phase(phase, 8));
    if attenuated {
        level = (level * i32::from(ATTEN_Q15) + Q15_HALF) >> 15;
    }
    let sig = level - i32::from(BLACK_RAW_Q14);
    i16::try_from(sig).unwrap_or(0)
}

#[must_use]
fn demodulate_ntsc_pixel(
    samples: &[i16; MAX_SAMPLES],
    phases: &[u8; MAX_SAMPLES],
    center: usize,
) -> [u8; 3] {
    // 12-tap luma and I low-pass (1 exact subcarrier cycle: 0 carrier ripple on flat regions).
    let mut y_sum = 0i32;
    let mut i_sum = 0i32;
    for k in (center - 6)..(center + 6) {
        let s = i32::from(samples[k]);
        let p = usize::from(phases[k]);
        y_sum += s;
        i_sum += (s * i32::from(NTSC_DEMOD_I_Q14[p])) >> 14;
    }

    // 24-tap narrower Q low-pass (2 exact subcarrier cycles, authentic NTSC Q bandwidth).
    let mut q_sum = 0i32;
    for k in (center - 12)..(center + 12) {
        let s = i32::from(samples[k]);
        let p = usize::from(phases[k]);
        q_sum += (s * i32::from(NTSC_DEMOD_Q_Q14[p])) >> 14;
    }

    let y = i64::from(round_div(y_sum, 12));
    let i_val = i64::from(round_div(i_sum, 12));
    let q_val = i64::from(round_div(q_sum, 24));

    let r = y + ((YIQ_R_I_Q14 * i_val + YIQ_R_Q_Q14 * q_val + i64::from(Q14_HALF)) >> 14);
    let g = y + ((YIQ_G_I_Q14 * i_val + YIQ_G_Q_Q14 * q_val + i64::from(Q14_HALF)) >> 14);
    let b = y + ((YIQ_B_I_Q14 * i_val + YIQ_B_Q_Q14 * q_val + i64::from(Q14_HALF)) >> 14);

    [clamp_q14_to_u8(r), clamp_q14_to_u8(g), clamp_q14_to_u8(b)]
}

#[must_use]
fn demodulate_pal_pixel(
    samples: &[i16; MAX_SAMPLES],
    phases: &[u8; MAX_SAMPLES],
    center: usize,
    pal_v: bool,
) -> [u8; 3] {
    let mut y_sum = 0i32;
    let mut u_sum = 0i32;
    let mut v_sum = 0i32;
    for k in (center - 6)..(center + 6) {
        let sample = i32::from(samples[k]);
        let phase = usize::from(phases[k]);
        y_sum += sample;
        u_sum += (sample * i32::from(PAL_DEMOD_U_Q14[phase])) >> 14;
        let v_weight = i32::from(PAL_DEMOD_V_Q14[phase]);
        let signed_v = if pal_v { -v_weight } else { v_weight };
        v_sum += (sample * signed_v) >> 14;
    }

    let y = i64::from(round_div(y_sum, 12));
    let u = i64::from(round_div(u_sum, 12));
    let v = i64::from(round_div(v_sum, 12));

    let red = y + ((YUV_R_V_Q14 * v + i64::from(Q14_HALF)) >> 14);
    let green = y + ((YUV_G_U_Q14 * u + YUV_G_V_Q14 * v + i64::from(Q14_HALF)) >> 14);
    let blue = y + ((YUV_B_U_Q14 * u + i64::from(Q14_HALF)) >> 14);

    [
        clamp_q14_to_u8(red),
        clamp_q14_to_u8(green),
        clamp_q14_to_u8(blue),
    ]
}

#[must_use]
const fn round_div(num: i32, den: i32) -> i32 {
    if num >= 0 {
        (num + den / 2) / den
    } else {
        (num - den / 2) / den
    }
}

#[must_use]
fn clamp_q14_to_u8(val: i64) -> u8 {
    if val <= 0 {
        return 0;
    }
    if val >= i64::from(Q14_ONE) {
        return u8::MAX;
    }
    let scaled = (val * 255 + i64::from(Q14_HALF)) >> 14;
    u8::try_from(scaled).unwrap_or(u8::MAX)
}
