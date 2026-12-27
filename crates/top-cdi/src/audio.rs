// SPDX-License-Identifier: MPL-2.0
//! # CD-i Audio Mixing Control Unit (attenuator and stereo mixer)
//!
//! ## Used in
//!
//! Philips CD-i players (Mono-I and later boards), between the CDIC / audio
//! decoding path and the canonical 48 kHz output stage (`top_audio::cdi`).
//! Wired by `top-machine-cdi`.
//!
//! ## Overview
//!
//! The Green Book Audio Mixing Control Unit \[1] is a 2×2 stereo routing and
//! attenuation matrix (`L → L`, `L → R`, `R → R`, `R → L`) with per-path
//! attenuation in 1 dB steps from `0` dB (unity) through `127` dB and a
//! per-path mute bit (bit 7). It controls stereo volume and balance as well as
//! mono panning across both outputs, and mixes 44.1 kHz ADPCM (from
//! `top-xa-adpcm`) and 44.1 kHz CD-DA streams before final saturation to
//! signed 16-bit PCM.
//!
//! All gain calculations use deterministic integer fixed-point arithmetic
//! (`Q2.30`) with no floating-point operations so output is identical on every
//! host.
//!
//! ## Control map
//!
//! The four control bytes follow the Green Book IV.6.3 and SLAVE channel C
//! wire order (`[LL, LR, RR, RL]`):
//!
//! | Index | Constant | Path |
//! |---|---|---|
//! | 0 | [`LEFT_TO_LEFT`] | left input → left output |
//! | 1 | [`LEFT_TO_RIGHT`] | left input → right output |
//! | 2 | [`RIGHT_TO_RIGHT`] | right input → right output |
//! | 3 | [`RIGHT_TO_LEFT`] | right input → left output |
//!
//! Each control byte is formatted as follows (`official` \[1]):
//!
//! | Bits | Meaning |
//! |---|---|
//! | 7 | `1` mutes this path (gain `0`); `0` enables attenuation in bits 6–0 |
//! | 6–0 | attenuation in 1 dB steps (`0` = 0 dB unity, `127` = −127 dB) |
//!
//! Global output mute (`muted`) is controlled separately by SLAVE channel C
//! commands `0x82` (mute) and `0x83` (unmute) (`single-source` \[2]).
//!
//! ## Behaviour and quirks
//!
//! 1. **Stream mixing and routing order.** At 44.1 kHz, the resampled ADPCM
//!    pair (which carries overshoot headroom beyond 16 bits, `top-xa-adpcm`
//!    quirk 3) and the CD-DA pair are summed per side in wide signed integers
//!    before applying the 2×2 matrix (`choice`, [U-4647]). Output left is
//!    `LL(L) + RL(R)` and output right is `LR(L) + RR(R)` (`official` \[1]).
//!    Each channel saturates once to signed 16-bit (`i16::MIN..=i16::MAX`)
//!    after routing, preserving headroom and opposite-sign cancellation until
//!    the output stage.
//! 2. **Attenuation table and rounding.** Each active code `d` in `0..=127`
//!    maps to the exact nearest `Q2.30` integer representation of
//!    `10^(-d/20) * 2^30`, computed at compile time from a `Q60` integer
//!    recurrence (0 ULP error across all 128 steps relative to exact decimal
//!    rounding; `0 dB` is exact `1 << 30`, `127 dB` is `480`). Rounding after
//!    each 2×2 channel sum is symmetric nearest-integer (half away from zero),
//!    so `apply([-l, -r]) == -apply([l, r])` with no DC bias (`choice`,
//!    [U-4647]). Reference \[2] uses an empirical 45-entry table where steps
//!    45 and above are silent; actual Mono-I hardware quantization and floor
//!    behaviour are tracked in [U-4647] and [U-4679].
//! 3. **Reset state.** Power-on and board reset clear global mute and set
//!    straight-through unity stereo (`[0, ATTENUATION_MUTE, 0,
//!    ATTENUATION_MUTE]`) (`choice`, [U-4647], [U-4679]). Reference \[2]
//!    starts with all four paths open at 0 dB (`cdicdic.cpp:1472`), summing
//!    both channels into both outputs until software programs the attenuator.
//! 4. **Master mute.** Global mute (`muted = true`) forces `[0, 0]` output
//!    without modifying the four stored path control bytes; clearing it
//!    restores the active routing immediately (`single-source` \[2]).
//! 5. **CD-DA through the attenuator.** Green Book IV figure IV.2 and §6.3
//!    route both ADPCM and CD-DA through the Audio Mixing Control Unit
//!    (`official` \[1]). Reference \[2] applies attenuation to ADPCM only
//!    ([U-4679]).
//! 6. **SLAVE command low nibble.** SLAVE channel C accepts 5-byte
//!    attenuation messages with command bytes `0xC0..=0xCF` (`single-source`
//!    \[2]). How Mono-I firmware encodes per-channel mute flags in bits 3–0
//!    of the command byte is not confirmed on hardware ([U-4647]).
//!
//! ## Known unknowns
//!
//! - [U-4647]: Mono-I hardware step quantization, 45+ dB floor vs full
//!   0–127 dB range, rounding rule, SLAVE `0xC0..=0xCF` low-nibble mute bits,
//!   and ADPCM/CD-DA mixing saturation point.
//! - [U-4648]: Mono-I DAC, oversampling digital filter, analogue low-pass,
//!   DC blocking and de-emphasis placement downstream of the attenuator.
//! - [U-4679]: order of attenuator, de-emphasis and converter after the CDIC,
//!   and power-on routing.
//!
//! ## References
//!
//! - \[1] Philips, *CD-i Full Functional Specification* (Green Book),
//!   chapter IV figure IV.2 and §6.3 (Audio Mixing Control Unit).
//!   <https://icdia.co.uk/docs/GRNBK/BY_NUMBER/chap4>
//! - \[2] MAME at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`:
//!   `src/mame/philips/cdislavehle.cpp:38-46`, `:245-260`,
//!   `src/mame/philips/cdicdic.cpp:351-496`, `:1472`. Behaviour read; no code
//!   taken.
//!
//! [U-4647]: ../../../docs/unknowns/U-4647-cdi-attenuator-and-mixer.md
//! [U-4648]: ../../../docs/unknowns/U-4648-cdi-dac-and-output-filter.md
//! [U-4679]: ../../../docs/unknowns/U-4679-cdi-audio-path-after-the-cdic.md

use top_state::pod_struct;

/// Index of the left-input to left-output attenuator byte (`L → L`).
pub const LEFT_TO_LEFT: usize = 0;
/// Index of the left-input to right-output attenuator byte (`L → R`).
pub const LEFT_TO_RIGHT: usize = 1;
/// Index of the right-input to right-output attenuator byte (`R → R`).
pub const RIGHT_TO_RIGHT: usize = 2;
/// Index of the right-input to left-output attenuator byte (`R → L`).
pub const RIGHT_TO_LEFT: usize = 3;

/// Bit 7 of a Green Book IV.6.3 attenuation control byte: mutes the path.
pub const ATTENUATION_MUTE: u8 = 0x80;
/// Largest unmuted attenuation value in decibels (bits 6–0).
pub const ATTENUATION_MAX_DB: u8 = 0x7f;
/// Number of active 1 dB steps (`0..=127`).
pub const ATTENUATION_LEVELS: usize = 128;

/// Fractional bits of fixed-point linear gains (`Q2.30`).
pub const GAIN_SHIFT: u32 = 30;
/// Unity linear gain (`0 dB`) in `Q2.30`.
pub const GAIN_UNITY: i64 = 1_i64 << GAIN_SHIFT;

/// Internal fractional bits for the compile-time gain table recurrence.
const TABLE_SHIFT: u32 = 60;
/// Exact rounded `10^(-1/20) * 2^60` for 1 dB steps.
const DECIBEL_STEP_Q60: u128 = 1_027_542_372_575_421_786;

/// Exact `Q2.30` linear gains for `0..=127` dB attenuation (quirk 2).
const GAINS: [i64; ATTENUATION_LEVELS] = {
    let mut gains = [0; ATTENUATION_LEVELS];
    let mut gain: u128 = 1 << TABLE_SHIFT;
    let mut step = 0;
    while step < ATTENUATION_LEVELS {
        let rounded = (gain + (1 << (TABLE_SHIFT - GAIN_SHIFT - 1))) >> (TABLE_SHIFT - GAIN_SHIFT);
        let [b0, b1, b2, b3, b4, b5, b6, b7, ..] = rounded.to_le_bytes();
        gains[step] = i64::from_le_bytes([b0, b1, b2, b3, b4, b5, b6, b7]);
        gain = (gain * DECIBEL_STEP_Q60 + (1 << (TABLE_SHIFT - 1))) >> TABLE_SHIFT;
        step += 1;
    }
    gains
};

/// Symmetric nearest-integer right shift by [`GAIN_SHIFT`] (half away from zero).
const fn round_gain(sum: i64) -> i64 {
    let half = 1_i64 << (GAIN_SHIFT - 1);
    if sum >= 0 {
        (sum + half) >> GAIN_SHIFT
    } else {
        -(((-sum) + half) >> GAIN_SHIFT)
    }
}

/// Symmetric nearest-integer right shift by [`GAIN_SHIFT`] for wide `i128` sums.
const fn round_gain_wide(sum: i128) -> i128 {
    let half = 1_i128 << (GAIN_SHIFT - 1);
    if sum >= 0 {
        (sum + half) >> GAIN_SHIFT
    } else {
        -(((-sum) + half) >> GAIN_SHIFT)
    }
}

/// Saturates a mixed sample to signed 16-bit PCM (`i16::MIN..=i16::MAX`).
#[must_use]
pub fn clamp_i16(value: i64) -> i16 {
    i16::try_from(value.clamp(i64::from(i16::MIN), i64::from(i16::MAX))).unwrap_or_default()
}

/// Four-channel stereo attenuator and channel-routing matrix (Green Book IV.6.3).
///
/// Control bytes are stored in Green Book / SLAVE wire order:
/// `[left_to_left, left_to_right, right_to_right, right_to_left]`.
/// Bit 7 (`0x80`) mutes a path; bits 6–0 select `0..=127` dB attenuation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Attenuator {
    /// Global output mute (SLAVE `0x82` / `0x83`), independent of `steps`.
    pub muted: bool,
    /// Per-path control bytes in `[LL, LR, RR, RL]` order.
    pub steps: [u8; 4],
}

pod_struct!(Attenuator {
    1 => muted: bool,
    2 => steps: [u8; 4],
});

impl Attenuator {
    /// Straight-through stereo at 0 dB with both cross-paths muted (quirk 3).
    pub const RESET: Self = Self {
        muted: false,
        steps: [0, ATTENUATION_MUTE, 0, ATTENUATION_MUTE],
    };

    /// All four paths individually muted, with global mute clear.
    pub const SILENT: Self = Self {
        muted: false,
        steps: [ATTENUATION_MUTE; 4],
    };

    /// Creates an unmuted attenuator from explicit `[LL, LR, RR, RL]` codes.
    #[must_use]
    pub const fn new(
        left_to_left: u8,
        left_to_right: u8,
        right_to_right: u8,
        right_to_left: u8,
    ) -> Self {
        Self {
            muted: false,
            steps: [left_to_left, left_to_right, right_to_right, right_to_left],
        }
    }

    /// Control byte for left input to left output (`L → L`).
    #[must_use]
    pub const fn left_to_left(self) -> u8 {
        self.steps[LEFT_TO_LEFT]
    }

    /// Control byte for left input to right output (`L → R`).
    #[must_use]
    pub const fn left_to_right(self) -> u8 {
        self.steps[LEFT_TO_RIGHT]
    }

    /// Control byte for right input to right output (`R → R`).
    #[must_use]
    pub const fn right_to_right(self) -> u8 {
        self.steps[RIGHT_TO_RIGHT]
    }

    /// Control byte for right input to left output (`R → L`).
    #[must_use]
    pub const fn right_to_left(self) -> u8 {
        self.steps[RIGHT_TO_LEFT]
    }

    /// Whether bit 7 mutes an individual attenuator path.
    #[must_use]
    pub const fn is_path_muted(code: u8) -> bool {
        code & ATTENUATION_MUTE != 0
    }

    /// Active attenuation in decibels (`0..=127`), or `None` when muted.
    #[must_use]
    pub const fn attenuation_db(code: u8) -> Option<u8> {
        if Self::is_path_muted(code) {
            None
        } else {
            Some(code & ATTENUATION_MAX_DB)
        }
    }

    /// `Q2.30` linear gain for a single 8-bit Green Book attenuation code.
    #[must_use]
    pub fn gain(code: u8) -> i64 {
        if Self::is_path_muted(code) {
            0
        } else {
            GAINS[usize::from(code & ATTENUATION_MAX_DB)]
        }
    }

    /// Replaces the four `[LL, LR, RR, RL]` control bytes without altering
    /// global mute.
    pub const fn set_steps(&mut self, steps: [u8; 4]) {
        self.steps = steps;
    }

    /// Sets global output mute without disturbing the four path control bytes.
    pub const fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Restores the reset routing (`[0, 0x80, 0, 0x80]`, unmuted).
    pub const fn reset(&mut self) {
        *self = Self::RESET;
    }

    /// Applies the four routing gains to one stereo pair without clamping.
    ///
    /// Any `[i32; 2]` input fits inside `i64` with full `Q2.30` headroom:
    /// `2 * |i32::MIN| * 2^30 + 2^29 = 2^62 + 2^29 < i64::MAX`.
    #[must_use]
    pub fn apply(self, [left, right]: [i32; 2]) -> [i64; 2] {
        if self.muted {
            return [0; 2];
        }
        let ll = Self::gain(self.steps[LEFT_TO_LEFT]);
        let lr = Self::gain(self.steps[LEFT_TO_RIGHT]);
        let rr = Self::gain(self.steps[RIGHT_TO_RIGHT]);
        let rl = Self::gain(self.steps[RIGHT_TO_LEFT]);
        let (left, right) = (i64::from(left), i64::from(right));
        [
            round_gain(left * ll + right * rl),
            round_gain(left * lr + right * rr),
        ]
    }

    /// Applies the four routing gains to a wide `[i64; 2]` stereo pair using
    /// `i128` intermediates so arbitrary inputs cannot overflow, saturating
    /// only to `i64`.
    #[must_use]
    pub fn apply_wide(self, [left, right]: [i64; 2]) -> [i64; 2] {
        if self.muted {
            return [0; 2];
        }
        let ll = i128::from(Self::gain(self.steps[LEFT_TO_LEFT]));
        let lr = i128::from(Self::gain(self.steps[LEFT_TO_RIGHT]));
        let rr = i128::from(Self::gain(self.steps[RIGHT_TO_RIGHT]));
        let rl = i128::from(Self::gain(self.steps[RIGHT_TO_LEFT]));
        let (left, right) = (i128::from(left), i128::from(right));
        [
            round_gain_wide(left * ll + right * rl),
            round_gain_wide(left * lr + right * rr),
        ]
        .map(|sum| i64::try_from(sum).unwrap_or(if sum < 0 { i64::MIN } else { i64::MAX }))
    }

    /// Applies the four routing gains and saturates once to signed 16-bit PCM.
    #[must_use]
    pub fn apply_clamped(self, input: [i32; 2]) -> [i16; 2] {
        self.apply(input).map(clamp_i16)
    }

    /// Mixes one 44.1 kHz ADPCM stereo pair (with resampler headroom) and one
    /// 44.1 kHz CD-DA stereo pair through the attenuator without clamping.
    ///
    /// Both streams are summed in wide signed integers before the 2×2 matrix
    /// so intermediate overshoots and opposite-sign cancellations are never
    /// prematurely clipped (quirk 1).
    #[must_use]
    pub fn mix_unclamped(self, adpcm: [i32; 2], cdda: [i16; 2]) -> [i64; 2] {
        if self.muted {
            return [0; 2];
        }
        let ll = Self::gain(self.steps[LEFT_TO_LEFT]);
        let lr = Self::gain(self.steps[LEFT_TO_RIGHT]);
        let rr = Self::gain(self.steps[RIGHT_TO_RIGHT]);
        let rl = Self::gain(self.steps[RIGHT_TO_LEFT]);
        // Max magnitude per side is |i32::MIN| + |i16::MIN| = 2^31 + 2^15.
        // Sum of two scaled paths is at most 2^62 + 2^46 < i64::MAX.
        let left = i64::from(adpcm[0]) + i64::from(cdda[0]);
        let right = i64::from(adpcm[1]) + i64::from(cdda[1]);
        [
            round_gain(left * ll + right * rl),
            round_gain(left * lr + right * rr),
        ]
    }

    /// Mixes one 44.1 kHz ADPCM stereo pair and one 44.1 kHz CD-DA stereo pair
    /// through the attenuator and saturates once to signed 16-bit PCM.
    #[must_use]
    pub fn mix(self, adpcm: [i32; 2], cdda: [i16; 2]) -> [i16; 2] {
        self.mix_unclamped(adpcm, cdda).map(clamp_i16)
    }
}

/// Mixes one 44.1 kHz ADPCM stereo pair and one 44.1 kHz CD-DA stereo pair
/// through `attenuator`, saturating once to signed 16-bit PCM.
#[must_use]
pub fn mix_streams(adpcm: [i32; 2], cdda: [i16; 2], attenuator: Attenuator) -> [i16; 2] {
    attenuator.mix(adpcm, cdda)
}

#[cfg(test)]
mod tests {
    extern crate alloc;

    use alloc::vec::Vec;
    use top_state::{Pod, Put};

    use super::*;

    struct Buf(Vec<u8>);

    impl Put for Buf {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }

    #[test]
    fn gain_table_is_strictly_monotonic_from_unity_to_127_db() {
        assert_eq!(Attenuator::gain(0), GAIN_UNITY);
        assert_eq!(Attenuator::gain(1), 956_973_408);
        assert_eq!(Attenuator::gain(6), 538_145_694);
        assert_eq!(Attenuator::gain(20), 107_374_182);
        assert_eq!(Attenuator::gain(40), 10_737_418);
        assert_eq!(Attenuator::gain(44), 6_774_853);
        assert_eq!(Attenuator::gain(45), 6_038_094);
        assert_eq!(Attenuator::gain(60), 1_073_742);
        assert_eq!(Attenuator::gain(80), 107_374);
        assert_eq!(Attenuator::gain(90), 33_955);
        assert_eq!(Attenuator::gain(96), 17_018);
        assert_eq!(Attenuator::gain(ATTENUATION_MAX_DB), 480);

        for db in 0..ATTENUATION_MAX_DB {
            let current = Attenuator::gain(db);
            let next = Attenuator::gain(db + 1);
            assert!(
                current > next && next > 0,
                "step {db} ({current}) -> {} ({next})",
                db + 1
            );
            assert_eq!(Attenuator::attenuation_db(db), Some(db));
            assert!(!Attenuator::is_path_muted(db));
        }
        assert_eq!(
            Attenuator::attenuation_db(ATTENUATION_MAX_DB),
            Some(ATTENUATION_MAX_DB)
        );
    }

    #[test]
    fn bit_7_mutes_every_path_code_and_global_mute_preserves_steps() {
        for code in ATTENUATION_MUTE..=u8::MAX {
            assert!(Attenuator::is_path_muted(code), "{code:#04x}");
            assert_eq!(Attenuator::attenuation_db(code), None, "{code:#04x}");
            assert_eq!(Attenuator::gain(code), 0, "{code:#04x}");
        }
        assert_eq!(Attenuator::SILENT.apply([32_767, -32_768]), [0, 0]);

        let mut atten = Attenuator::new(6, 20, 1, 40);
        let unmuted = atten.apply([10_000, -5_000]);
        atten.set_muted(true);
        assert_eq!(atten.apply([10_000, -5_000]), [0, 0]);
        assert_eq!(atten.mix([10_000, -5_000], [5_000, 5_000]), [0, 0]);
        assert_eq!(atten.steps, [6, 20, 1, 40]);
        atten.set_muted(false);
        assert_eq!(atten.apply([10_000, -5_000]), unmuted);
    }

    #[test]
    fn unity_and_decibel_steps_are_exact_and_odd_symmetric() {
        let reset = Attenuator::RESET;
        assert_eq!(
            reset.apply([i32::from(i16::MIN), i32::from(i16::MAX)]),
            [i64::from(i16::MIN), i64::from(i16::MAX)]
        );
        assert_eq!(
            reset.apply_clamped([i32::from(i16::MIN), i32::from(i16::MAX)]),
            [i16::MIN, i16::MAX]
        );

        let atten = Attenuator::new(6, ATTENUATION_MUTE, 1, ATTENUATION_MUTE);
        assert_eq!(atten.apply([10_000, 1_000]), [5_012, 891]);
        assert_eq!(atten.apply([-10_000, -1_000]), [-5_012, -891]);

        let deep = Attenuator::new(45, ATTENUATION_MUTE, 60, ATTENUATION_MUTE);
        assert_eq!(deep.apply([32_767, 10_000]), [184, 10]);
        assert_eq!(deep.apply([-32_767, -10_000]), [-184, -10]);

        let very_deep = Attenuator::new(90, ATTENUATION_MUTE, 96, ATTENUATION_MUTE);
        assert_eq!(very_deep.apply([32_767, 32_767]), [1, 1]);
        assert_eq!(very_deep.apply([-32_767, -32_767]), [-1, -1]);

        let floor = Attenuator::new(127, ATTENUATION_MUTE, 127, ATTENUATION_MUTE);
        assert_eq!(floor.apply([32_767, 1_200_000]), [0, 1]);
        assert_eq!(floor.apply([-32_767, -1_200_000]), [0, -1]);
    }

    #[test]
    fn four_channel_matrix_routes_and_cross_mixes_independently() {
        let pair = [10_000, 2_000];
        // Swap left and right.
        let swap = Attenuator::new(ATTENUATION_MUTE, 0, ATTENUATION_MUTE, 0);
        assert_eq!(swap.apply(pair), [2_000, 10_000]);
        // Pan left input to both outputs.
        let left_mono = Attenuator::new(0, 0, ATTENUATION_MUTE, ATTENUATION_MUTE);
        assert_eq!(left_mono.apply(pair), [10_000, 10_000]);
        // Pan right input to both outputs.
        let right_mono = Attenuator::new(ATTENUATION_MUTE, ATTENUATION_MUTE, 0, 0);
        assert_eq!(right_mono.apply(pair), [2_000, 2_000]);
        // Isolate each path at -20 dB (1/10).
        let mute = ATTENUATION_MUTE;
        assert_eq!(
            Attenuator::new(20, mute, mute, mute).apply(pair),
            [1_000, 0]
        );
        assert_eq!(
            Attenuator::new(mute, 20, mute, mute).apply(pair),
            [0, 1_000]
        );
        assert_eq!(Attenuator::new(mute, mute, 20, mute).apply(pair), [0, 200]);
        assert_eq!(Attenuator::new(mute, mute, mute, 20).apply(pair), [200, 0]);
        // All four paths active simultaneously: LL=-20, LR=-40, RR=-6, RL=-1.
        let matrix = Attenuator::new(20, 40, 6, 1);
        assert_eq!(
            (
                matrix.left_to_left(),
                matrix.left_to_right(),
                matrix.right_to_right(),
                matrix.right_to_left(),
            ),
            (20, 40, 6, 1)
        );
        assert_eq!(matrix.apply(pair), [2_783, 1_102]);
    }

    #[test]
    fn mixer_combines_adpcm_and_cdda_with_headroom_and_single_saturation() {
        // Resampler overshoot + CD-DA attenuated by -6 dB must not clip early.
        let half = Attenuator::new(6, ATTENUATION_MUTE, 6, ATTENUATION_MUTE);
        assert_eq!(
            mix_streams([40_000, -40_000], [10_000, -10_000], half),
            [25_059, -25_059]
        );
        // Opposite-sign cross-routing cancels an intermediate overshoot before
        // final saturation: L_in = 50_000, R_in = -30_000 => L_out = 20_000.
        let cancel = Attenuator::new(0, ATTENUATION_MUTE, 0, 0);
        assert_eq!(
            cancel.mix([25_000, -30_000], [25_000, 0]),
            [20_000, -30_000]
        );
        // Full mono sum cancels opposite channels cleanly.
        let mono_sum = Attenuator::new(0, 0, 0, 0);
        assert_eq!(mono_sum.mix([30_000, -30_000], [10_000, -10_000]), [0, 0]);
        // Same-sign overload saturates cleanly to signed 16-bit rails.
        assert_eq!(
            mono_sum.mix([20_000, 20_000], [10_000, 10_000]),
            [i16::MAX, i16::MAX]
        );
        assert_eq!(
            mono_sum.mix([-20_000, -20_000], [-10_000, -10_000]),
            [i16::MIN, i16::MIN]
        );
        // Extreme i32 + i16 inputs never wrap or panic.
        assert_eq!(
            mono_sum.mix([i32::MAX, i32::MAX], [i16::MAX, i16::MAX]),
            [i16::MAX, i16::MAX]
        );
        assert_eq!(
            mono_sum.mix([i32::MIN, i32::MIN], [i16::MIN, i16::MIN]),
            [i16::MIN, i16::MIN]
        );
        assert_eq!(
            mono_sum.apply_wide([i64::MAX, i64::MAX]),
            [i64::MAX, i64::MAX]
        );
        assert_eq!(
            mono_sum.apply_wide([i64::MIN, i64::MIN]),
            [i64::MIN, i64::MIN]
        );
    }

    #[test]
    fn reset_and_pod_round_trip_preserve_attenuator_state() {
        let mut atten = Attenuator::new(12, 0x80, 34, 0xff);
        atten.set_muted(true);

        // Positional Pod round-trip.
        let mut raw = Buf(Vec::new());
        atten.put(&mut raw);
        assert_eq!(raw.0.len(), Attenuator::WIRE_LEN);
        let mut slice = raw.0.as_slice();
        let mut decoded = Attenuator::RESET;
        decoded.get(&mut slice).unwrap();
        assert!(slice.is_empty());
        assert_eq!(decoded, atten);

        // File Pod round-trip.
        let mut file_buf = Buf(Vec::new());
        atten.put_file(&mut file_buf);
        assert_eq!(file_buf.0.len(), Attenuator::FILE_LEN);
        let mut file_slice = file_buf.0.as_slice();
        let mut file_decoded = Attenuator::RESET;
        file_decoded.get_file(&mut file_slice).unwrap();
        assert!(file_slice.is_empty());
        assert_eq!(file_decoded, atten);

        // Reset restores unity straight-through with muted cross-paths.
        atten.reset();
        assert_eq!(atten, Attenuator::RESET);
        assert!(!atten.muted);
        assert_eq!(atten.steps, [0, ATTENUATION_MUTE, 0, ATTENUATION_MUTE]);
    }
}
