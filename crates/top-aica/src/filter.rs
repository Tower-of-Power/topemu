// SPDX-License-Identifier: MPL-2.0
//! # Two-pole resonant low-pass filter of a slot
//!
//! **Used in:** Yamaha AICA (Sega Dreamcast).
//!
//! ## Overview
//!
//! Every slot scales its signed 16-bit interpolated sample by 16 into a signed
//! 20-bit stream and passes it through [`LowPass`], a two-pole resonant
//! low-pass filter driven by the 13-bit cutoff from
//! [`crate::envelope::Filter`] and the 5-bit resonance `Q` of register `28`.
//! When bypassed, the 20-bit sample reaches the mixer unchanged.
//!
//! ## Register map
//!
//! Fields read from [`SlotRegs`] (offsets within each `80`-byte slot block;
//! official \[5] §8.4.5 except bit 5):
//!
//! | Offset | Bits | Field |
//! |---|---|---|
//! | `28` | 5 | Filter bypass (`LPCTL` / `LPOFF`; consensus \[3]\[6]) |
//! | `28` | 4..0 | Filter resonance `Q` (0..31) |
//! | `2C..=3C` | 12..0 | Filter envelope levels `FLV0`..`FLV4` |
//! | `40`, `44` | 12..8, 4..0 | Filter attack, decay 1, decay 2 and release rates |
//!
//! ## Behaviour and quirks
//!
//! 1. **Pass-through and bypass.** Setting bit 5 of register `28` skips both
//!    filtering and cutoff-envelope motion (`consensus` \[3]\[6]). Setting
//!    `Q = 4` with all five levels `FLV0..=FLV4 >= 0x1FF8` is the documented
//!    pass-through setting (official \[5] §8.4.5) and likewise skips filtering
//!    and cutoff motion (`single-source` \[6]). While bypassed, filter history
//!    and carry stay as they were; lifting bypass mid-note resumes from the
//!    retained history and frozen cutoff until key-on or voice end resets
//!    them.
//! 2. **Difference equation.** Let `x` be the signed 20-bit input (`sample << 4`)
//!    and `p`, `r` the last two signed 20-bit outputs, newest first. With
//!    coefficients `A` and `D` scaled by `2^30`, the unrounded response is
//!    `2p - r - A(x + p) - D(p - r) + carry`. Notice the negative input term:
//!    at DC the active filter settles to `-x`, inverting phase relative to a
//!    bypassed slot (`single-source` \[6]).
//! 3. **Coefficients.** For 13-bit cutoff `c`, let `e = c >> 9` (`0..=15`) and
//!    `m = 512 + (c & 0x1FF)` (`512..=1023`). The 30-fractional-bit numerator
//!    of `A` is `floor(m * 2^(2e) * floor((m - 1) / 8) / 2^17)`. The numerator
//!    of `D` starts from `base = m * 2^(e + 5)` and adds `base * prop`
//!    truncated toward zero, where `prop` is 0 at `Q = 4`, rises by `1/8` per
//!    step down to `Q = 0`, falls by `1/16` per step to `Q = 12`, then `1/32`
//!    to `Q = 20` and `1/64` through `Q = 31` (`single-source` \[6]).
//! 4. **Rounding, carry and clamping.** The 30-fractional-bit sum is floored
//!    toward negative infinity; its discarded non-negative fraction is carried
//!    into the next sample unless `e == 0`, where incoming carry is dropped.
//!    The integer result is clamped to signed 20 bits (`-524_288..=524_287`)
//!    before being fed back as the new `p` (`single-source` \[6]).
//! 5. **Key-on reset.** History `p`, `r` and `carry` clear to zero at key-on
//!    (`single-source` \[6]).
//!
//! ## Known unknowns
//!
//! - U-5252: exact hardware pole locations, rounding, saturation and sweep
//!   step pattern of the AICA filter.
//!
//! ## References
//!
//! References \[1]–\[6] are those of the crate header, plus the R-04 summary in
//! `docs/research/dc/aica.md` (section "Filter").

use top_state::pod_struct;

use crate::slot::SlotRegs;

/// Fractional bits of the filter coefficients `A` and `D` and the carry state.
pub const FRACTION_BITS: u32 = 30;
/// Bit shift converting a signed 16-bit slot sample to a signed 20-bit filter
/// sample.
pub const SAMPLE_SHIFT: u32 = 4;
/// Minimum signed 20-bit filter sample (`-2^19`).
pub const MIN_SAMPLE: i32 = -(1 << 19);
/// Maximum signed 20-bit filter sample (`2^19 - 1`).
pub const MAX_SAMPLE: i32 = (1 << 19) - 1;

/// Lowest level in `FLV0..=FLV4` that selects documented pass-through with
/// `Q = 4` (quirk 1).
const PASS_THROUGH_LEVEL: u16 = 0x1FF8;
/// Resonance value that selects documented pass-through (quirk 1).
const PASS_THROUGH_RESONANCE: u16 = 4;
/// Mask for the 30-bit fractional carry.
const FRACTION_MASK: i64 = (1_i64 << FRACTION_BITS) - 1;

/// Signed resonance adjustment proportions in 64ths of the damping base,
/// indexed by the 5-bit resonance `Q` (quirk 3).
#[rustfmt::skip]
const Q_ADJUST_64: [i8; 32] = [
     32,  24,  16,   8,   0,  -4,  -8, -12,
    -16, -20, -24, -28, -32, -34, -36, -38,
    -40, -42, -44, -46, -48, -49, -50, -51,
    -52, -53, -54, -55, -56, -57, -58, -59,
];

/// Whether the filter and its cutoff envelope are bypassed for `regs`
/// (quirk 1).
#[must_use]
pub fn is_bypassed(regs: &SlotRegs) -> bool {
    regs.filter_off()
        || (regs.resonance() == PASS_THROUGH_RESONANCE
            && (0..5).all(|level| regs.filter_level(level) >= PASS_THROUGH_LEVEL))
}

/// Computes the 30-fractional-bit filter coefficients `(A, D)` for a 13-bit
/// `cutoff` and 5-bit `resonance` (quirk 3).
#[must_use]
pub fn coefficients(cutoff: u16, resonance: u16) -> (i64, i64) {
    let cutoff = cutoff & 0x1FFF;
    let exponent = u32::from(cutoff >> 9);
    let mantissa = 512_i64 + i64::from(cutoff & 0x1FF);
    let a = ((mantissa * ((mantissa - 1) / 8)) << (2 * exponent)) >> 17;
    let base = mantissa << (exponent + 5);
    let adjust = i64::from(Q_ADJUST_64[usize::from(resonance & 0x1F)]);
    let d = base + (base * adjust) / 64;
    (a, d)
}

/// Per-slot state of the two-pole low-pass filter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LowPass {
    /// Most recent signed 20-bit output (`p`).
    y1: i32,
    /// Previous signed 20-bit output (`r`).
    y2: i32,
    /// Discarded non-negative 30-bit fraction carried into the next sample.
    carry: u32,
}

pod_struct!(LowPass {
    1 => y1: i32 => MIN_SAMPLE..(MAX_SAMPLE + 1),
    2 => y2: i32 => MIN_SAMPLE..(MAX_SAMPLE + 1),
    3 => carry: u32 => 0..(1 << FRACTION_BITS),
});

impl LowPass {
    /// Cleared history at reset and key-on (quirk 5).
    pub const RESET: Self = Self {
        y1: 0,
        y2: 0,
        carry: 0,
    };

    /// Most recent signed 20-bit output (`p`).
    #[must_use]
    pub const fn y1(&self) -> i32 {
        self.y1
    }

    /// Previous signed 20-bit output (`r`).
    #[must_use]
    pub const fn y2(&self) -> i32 {
        self.y2
    }

    /// Discarded 30-bit fractional carry queued for the next sample.
    #[must_use]
    pub const fn carry(&self) -> u32 {
        self.carry
    }

    /// Advances the filter by one output sample for a signed 20-bit `input`,
    /// 13-bit `cutoff` and 5-bit `resonance`, returning the clamped signed
    /// 20-bit output (quirks 2–4).
    pub fn step(&mut self, input: i32, cutoff: u16, resonance: u16) -> i32 {
        let cutoff = cutoff & 0x1FFF;
        let (coeff_a, coeff_d) = coefficients(cutoff, resonance);
        let sample = i64::from(input);
        let prev = i64::from(self.y1);
        let prev2 = i64::from(self.y2);
        let incoming = if cutoff < (1 << 9) {
            0
        } else {
            i64::from(self.carry)
        };
        let raw = ((2 * prev - prev2) << FRACTION_BITS)
            - coeff_a * (sample + prev)
            - coeff_d * (prev - prev2)
            + incoming;
        let floored = raw >> FRACTION_BITS;
        let carry = u32::try_from(raw & FRACTION_MASK).unwrap_or(0);
        let clamped = i32::try_from(floored.clamp(i64::from(MIN_SAMPLE), i64::from(MAX_SAMPLE)))
            .unwrap_or_default();
        self.y2 = self.y1;
        self.y1 = clamped;
        self.carry = carry;
        clamped
    }
}
