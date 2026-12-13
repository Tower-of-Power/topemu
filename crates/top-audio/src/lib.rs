// SPDX-License-Identifier: MPL-2.0
//! Integer board audio projection onto the ADR-0005 sample grid.
//!
//! # PSG mixing
//!
//! The Mega Drive mixer uses the US Model 1 VA3 headphone recording as
//! its midband target for discrete YM2612 and Sega PSG. The PSG feeds a
//! mono stem, with its DAC profile independent of the selected board mix
//! \[1]\[2]. FM, mono PSG, stereo Mega CD audio and stereo 32X PWM remain
//! individually routed. An absent expansion supplies zero. Board
//! profiles may describe source gains, pre-mix and output filters,
//! mix stages and output gains, with bypass for comparison (model
//! interface, U-0007). The PSG low-pass and fractional sample timing
//! follow the canonical audio projection \[2].
//!
//! ## Baseline relative level
//!
//! The ratios are left-channel FM fundamental divided by left-channel
//! PSG fundamental using the same recording gain. The FM patch is panned
//! left, a different piano patch plays on the right, and the isolated
//! PSG tone is mono at attenuation 0. Pairing close frequencies reduces
//! output-filter sensitivity. Recording rows are hw-measured for the
//! named specimens \[3]. Projection ratios use the original PCM units.
//!
//! | Recording or projection | 506 Hz / 502 Hz | 1012 Hz / 1008 Hz | 1517 Hz / 1512 Hz |
//! |---|---:|---:|---:|
//! | A-MD1UTVA3-M192, US Model 1 VA3 headphones | 1.168 | 1.181 | 1.231 |
//! | A-MD1JJVA6_M192, JP Model 1 VA6 headphones | 1.238 | 1.252 | 1.296 |
//! | A-MD2UCVA18_M192, US Model 2 VA1.8 AV | 1.288 | 1.349 | 1.393 |
//! | Development FM ×32, former PSG 32767/4000 | 0.0972 | 0.0985 | 0.0980 |
//! | Same FM, PSG 32767/48000 | 1.166 | 1.182 | 1.176 |
//!
//! See [`MdAudioMix::VA3`] for the measurement and fit. The board mix
//! profiles \[2] also supply the host schema's gain table.
//!
//! ## Board levels, filters and outputs
//!
//! - GPGX uses its own PSG units and 1.5× preamp for VA4 MD1
//!   (`core/sound/psg.c:47–50`). ares uses gain 0.625 on the four-channel
//!   average after selecting a 20 Hz high-pass and 2840 Hz low-pass
//!   (`ares/md/vdp/psg.cpp:4–8,17–32`). These are single-source model
//!   tunings in different gain domains \[5]\[6]. A `SpritesMind` estimate gives
//!   0.0431/1.0/0.0468 without a reproducible revision, load or reference-node
//!   derivation (single-source \[7]). Remaining calibration is U-0007.
//! - Sega's PAL-G audio check specifies a stereo headphone output and
//!   slider (official \[8]). `MDFourier` compares VA3 stereo headphones
//!   with mono AV (§5.2), Nomad headphones with AV (§5.7), and CDX
//!   headphones with line (§5.10), hw-measured for the tested units
//!   and settings \[3]. The responses require connector-specific transfer
//!   functions beyond a gain difference. Compare matched board, connector,
//!   settings and capture procedure, and sweep gain and clipping under
//!   known loads (U-0134).
//! - The 32X service manual distinguishes PWM from the adapter output
//!   path in its block diagram and audio circuitry (official \[9]).
//!   The user manual treats the external mixing cable as an output/setup
//!   choice (official \[10]). `MDFourier` §5.14 finds different CD-DA
//!   responses on VA3 and Model 2 VA1.8 (hw-measured for those two
//!   configurations \[3]). Identify the measured connector and setup.
//!   To compare expansion gains and responses, isolate CD-DA, PCM and PWM
//!   per connector with MD audio silenced (U-0007).
//!
//! ## Known unknowns
//!
//! - [U-0007] — Board and per-source routing, gain, DC coupling, load and broadband transfer.
//! - [U-0134] — Absolute gain and clipping at the headphone and AV outputs under known loads.
//!
//! ## References
//!
//! 1. Tower of Power, [Sega PSG device][device], including the MD board population survey.
//! 2. Tower of Power, [ADR-0005 §4][canonical] and [MD board mix profiles][profiles].
//! 3. `MDFourier` project, [measurement report §5](https://junkerhq.net/MDFourier/files/mdfourier.pdf),
//!    [board and connector identification, Table 5.1](https://junkerhq.net/MDFourier/mdfourier.html),
//!    [2020-06-14 MD/Sega CD recording set](https://junkerhq.net/MDFourier/)
//!    and [recording archive](https://junkerhq.net/MDFourier/files/MDFourier-Genesis-SegaCD-Recordings-14062020.zip).
//! 4. Artemio Urbina, [240p Test Suite generator, 2020-06-14 tree at 5f55ddaa9daa](https://github.com/ArtemioUrbina/240pTestSuite/blob/5f55ddaa9daafef48aded7b09dd98102657bc44b/240psuite/Genesis/240p/mdfourier.c).
//! 5. Eke-Eke, [Genesis Plus GX at 2499cd3e3d](https://github.com/ekeeke/Genesis-Plus-GX/tree/2499cd3e3d).
//! 6. ares authors, [ares at 1875ec6ec4](https://github.com/ares-emulator/ares/tree/1875ec6ec4).
//! 7. `SpritesMind` contributors, [schematic gain estimate](https://gendev.spritesmind.net/forum/viewtopic.php?p=10975).
//! 8. Sega, [PAL-G maintenance manual, audio check](https://gamesx.com/files/Mega_Drive_Maintenance_Manual_-_PAL-G%2C_August%2C_1992%2C_Rev._A.pdf).
//! 9. Sega, [32X service manual No. 012](https://segaretro.org/images/b/bd/Genesis32XUSManual.pdf).
//! 10. Sega, [32X user manual, audio connections](https://manualzz.com/doc/6987801/sega-genesis-32x-system-video-game-user-manual).
//!
//! [device]: archived source
//! [canonical]: archived source
//! [profiles]: archived source
//! [U-0007]: archived source
//! [U-0134]: archived source
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod fm;
pub mod md;
mod ngcd;
pub mod sms;
pub use ngcd::NgcdMixer;
mod pcm;
pub use fm::FmReconstruction;
pub use pcm::PcmInput;
mod psg;
pub mod pwm;
pub mod rf5c164;
pub use psg::{PsgFilter, PsgMixer, StemHistory};
pub use pwm::PwmReconstruction;

/// Host-selected source gains and enables. These are separate from clock history.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MdAudioMix {
    pub fm_percent: u8,
    pub psg_percent: u8,
    /// Low six bits select the FM channels. Bit 6 selects DAC output.
    pub fm_enabled: u8,
    /// Tone 0–2 followed by noise.
    pub psg_enabled: u8,
}

impl MdAudioMix {
    /// Reference input gains fitted to the US Model 1 VA3 headphone
    /// capture \[3]. The original fit averaged FM slot pins at 32 PCM
    /// units per pin unit and scaled filtered PSG by 32767/48000 PCM
    /// units per milli-level. One PSG channel at attenuation 0 spanned
    /// 682 PCM units. The canonical output scales both by 79/15 before
    /// quantization \[2].
    ///
    /// To reproduce the recording ratios, decode the June 2020 files \[3]
    /// at 48 kHz stereo. Mark the first rising sync edge. FM starts 40
    /// NTSC fields later and lasts 96 notes of 20 fields each. Pair FM
    /// blocks 43, 55 and 62 (zero-based) with PSG blocks 0, 1 and 2. Use
    /// fields 5 inclusive through 11 exclusive in each block. Remove the
    /// mean, apply a Hann window, zero-pad to 131072 points and find the
    /// largest FFT magnitude bin within 3% of the fundamental without
    /// peak interpolation. Scale by 2 / window sum. At the middle pair
    /// the VA3 left channel gives FM and PSG amplitudes 0.06607 and
    /// 0.05594 relative to digital full scale (hw-measured \[3]).
    ///
    /// For the projection comparison, drive OPN2 with the generator's
    /// patches, note order, pan and 16-field key holds \[4]. Sum the
    /// discrete pins in each 24-slot frame and apply the board FM gain.
    /// The left fundamentals are 506.8, 513.5 and 511.2 PCM units. The
    /// former PSG gain gives a 50% square between 0 and 8191.75, whose
    /// fundamental is 2 × 8191.75 / π, about 5215, in the low-pass
    /// passband. The first two VA3 ratios require dividing the former
    /// PSG gain by 12.015 and 11.995. The held-out third pair lands about
    /// 0.4 dB below VA3. The relative fit is single-source. U-0007 covers
    /// absolute voltage, loading, broadband response and other boards.
    pub const VA3: Self = Self {
        fm_percent: 100,
        psg_percent: 100,
        fm_enabled: 0x7f,
        psg_enabled: 0xf,
    };
}

use top_state::{pod_enum, pod_struct};

pub const RATE: u32 = 48_000;
const PSG_GAIN_NUMERATOR: i32 = 32_767;
const PSG_GAIN_DENOMINATOR: i32 = 48_000;

/// Canonical MD output contract, retained across File loads and rewind.
/// Unlike source percentages, this is emulation state and replay compatibility.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum MdProjection {
    /// Pre-MACH-v5 raw-slot averaging at the original reference scale.
    RawSlots = 0,
    /// MACH v5 complete-frame reconstruction at the original scale.
    CompleteFrames = 1,
    /// Adopted digital slope; FM and PSG increase together by 79/15.
    Reference = 2,
}

pod_enum!(MdProjection: u8 { RawSlots = 0, CompleteFrames = 1, Reference = 2 });

/// HACK-0020: interpret the vendor menu's 80% default as linear amplitude
/// relative to a full-scale signed-16-bit expansion input. This is not a
/// measured MegaSD-to-console analog gain.
pub const MEGASD_GAIN_PERCENT: i32 = 80;
#[must_use]
pub fn megasd_expansion(frame: [i32; 2]) -> [i32; 2] {
    frame.map(|v| v * MEGASD_GAIN_PERCENT / 100)
}

/// Clock and box-filter history for a discrete YM2612 plus Sega PSG.
/// The relative PSG gain fits the VA3 headphone midband measurement
/// in the PSG board spec. Each PCM frame averages reconstructed OPN2 frames
/// (raw slots for legacy Files), mixes filtered PSG and saturates once.
#[derive(Clone, Copy)]
pub struct MdMixer {
    at: u64,
    index: u64,
    sum: [i32; 2],
    count: u16,
}

pod_struct!(MdMixer { 1 => at: u64, 2 => index: u64, 3 => sum: [i32; 2], 4 => count: u16 });

#[must_use]
pub fn grid_tick(index: u64, hz: u64) -> u64 {
    let edge = u128::from(index) * u128::from(hz) / u128::from(RATE);
    u64::try_from(edge).unwrap_or(u64::MAX)
}

impl MdMixer {
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            at: 0,
            index: 0,
            sum: [0; 2],
            count: 0,
        }
    }

    #[must_use]
    pub const fn at(&self) -> u64 {
        self.at
    }

    #[must_use]
    pub const fn index(&self) -> u64 {
        self.index
    }

    #[must_use]
    pub fn next_tick(&self, hz: u64) -> u64 {
        grid_tick(self.index, hz)
    }

    pub fn advance_to(&mut self, at: u64, clocks: impl FnOnce(u64, &mut Self)) {
        debug_assert!(at >= self.at);
        clocks(at - self.at, self);
        self.at = at;
    }

    pub fn fm_slot(&mut self, pins: [i16; 2]) {
        for (sum, pin) in self.sum.iter_mut().zip(pins) {
            *sum += i32::from(pin);
        }
        self.count += 1;
    }

    pub fn sample(&mut self, psg_milli: i32) -> (u64, [i16; 2]) {
        self.sample_with_expansion(psg_milli, [0; 2])
    }

    pub fn sample_with_expansion(
        &mut self,
        psg_milli: i32,
        expansion: [i32; 2],
    ) -> (u64, [i16; 2]) {
        self.sample_mix(psg_milli, expansion, MdAudioMix::VA3, self.sum)
    }

    #[must_use]
    pub const fn fm_sum(&self) -> [i32; 2] {
        self.sum
    }

    /// Legacy raw-slot conversion. New boards use `sample_projected_mix`
    /// with their saved contract, or `sample_frame_mix` for the reference level.
    pub fn sample_mix(
        &mut self,
        psg_milli: i32,
        expansion: [i32; 2],
        mix: MdAudioMix,
        fm_sum: [i32; 2],
    ) -> (u64, [i16; 2]) {
        self.sample_projected_mix(psg_milli, expansion, mix, fm_sum, MdProjection::RawSlots)
    }

    /// Complete-frame FM areas use 24 times the pin-average units.
    pub fn sample_frame_mix(
        &mut self,
        psg_milli: i32,
        expansion: [i32; 2],
        mix: MdAudioMix,
        fm_sum: [i32; 2],
    ) -> (u64, [i16; 2]) {
        self.sample_projected_mix(psg_milli, expansion, mix, fm_sum, MdProjection::Reference)
    }

    /// Convert FM and PSG into pre-expansion, pre-clamp stereo units and advance
    /// the frame index, so expansion stems can be added when their producers catch up.
    pub fn sample_projected_base(
        &mut self,
        psg_milli: i32,
        mix: MdAudioMix,
        fm_sum: [i32; 2],
        projection: MdProjection,
    ) -> (u64, [i64; 2]) {
        let count = i64::from(self.count.max(1));
        let (fm_numerator, fm_divisor, psg_numerator, psg_divisor) = match projection {
            MdProjection::RawSlots => (32, 1, 32_767, 48_000),
            MdProjection::CompleteFrames => (32, 24, 32_767, 48_000),
            MdProjection::Reference => (2528, 15 * 24, 2_588_593, 720_000),
        };
        // Truncate each rational source conversion once, then its percentage.
        // Expansion sources retain their own units; cancellation precedes clamp.
        let psg = i64::from(psg_milli) * psg_numerator / psg_divisor;
        let base = core::array::from_fn(|i| {
            let fm = i64::from(fm_sum[i]) * fm_numerator / (count * fm_divisor);
            fm * i64::from(mix.fm_percent) / 100 + psg * i64::from(mix.psg_percent) / 100
        });
        let index = self.index;
        self.sum = [0; 2];
        self.count = 0;
        self.index += 1;
        (index, base)
    }

    /// Add expansion stereo units to a pre-expansion base sample and clamp once.
    #[must_use]
    pub fn mix_expansion(base: [i64; 2], expansion: [i32; 2]) -> [i16; 2] {
        core::array::from_fn(|i| {
            let mixed = base[i] + i64::from(expansion[i]);
            i16::try_from(mixed).unwrap_or(if mixed < 0 { i16::MIN } else { i16::MAX })
        })
    }

    /// Mix the projected YM2612/PSG base with the three 32X CD expansion stems.
    /// Each stem uses signed i16 output units, with headroom before the final clamp.
    #[must_use]
    pub fn mix_cd_pwm(base: [i64; 2], pcm: [i32; 2], cdda: [i32; 2], pwm: [i32; 2]) -> [i16; 2] {
        core::array::from_fn(|i| {
            let mixed = base[i] + i64::from(pcm[i]) + i64::from(cdda[i]) + i64::from(pwm[i]);
            i16::try_from(mixed).unwrap_or(if mixed < 0 { i16::MIN } else { i16::MAX })
        })
    }

    /// Convert using the saved canonical contract (md/audio-mix-profiles.md).
    /// Frame contracts expect integrated complete-frame sums, retaining ×24.
    pub fn sample_projected_mix(
        &mut self,
        psg_milli: i32,
        expansion: [i32; 2],
        mix: MdAudioMix,
        fm_sum: [i32; 2],
        projection: MdProjection,
    ) -> (u64, [i16; 2]) {
        let (index, base) = self.sample_projected_base(psg_milli, mix, fm_sum, projection);
        (index, Self::mix_expansion(base, expansion))
    }

    #[must_use]
    pub fn valid(&self, hz: u64) -> bool {
        self.count <= 28
            && self.next_tick(hz) >= self.at
            && self
                .sum
                .iter()
                .all(|s| s.abs_diff(0) <= u32::from(self.count) * 768)
    }
}

#[cfg(test)]
mod mix_tests {
    use super::*;

    #[test]
    fn cd_pwm_mixes_all_five_stems_before_clipping() {
        let mut mixer = MdMixer::power_on();
        mixer.fm_slot([765, -768]);
        let (_, base) = mixer.sample_projected_base(
            1000,
            MdAudioMix::VA3,
            mixer.fm_sum(),
            MdProjection::RawSlots,
        );
        assert_eq!(
            MdMixer::mix_cd_pwm(base, [9001, -9502], [125, -125], [-5000, 4000]),
            [29288, -29521]
        );
        assert_eq!(
            MdMixer::mix_cd_pwm(base, [9001, -9502], [125, -125], [5000, -4000]),
            [i16::MAX, i16::MIN]
        );
        assert_eq!(
            MdMixer::mix_cd_pwm(
                base,
                [i32::MAX, i32::MIN],
                [16000, -16000],
                [i32::MIN, i32::MAX],
            ),
            [i16::MAX, i16::MIN]
        );
        assert_eq!(
            MdMixer::mix_cd_pwm(
                base,
                [i32::MAX, i32::MIN],
                [500, -500],
                [i32::MIN, i32::MAX],
            ),
            [25661, -24395]
        );
    }
    #[test]
    fn source_gains_precede_single_stereo_saturation() {
        let render = |fm_percent, psg_percent, expansion| {
            let mix = MdAudioMix {
                fm_percent,
                psg_percent,
                ..MdAudioMix::VA3
            };
            let mut mixer = MdMixer::power_on();
            mixer.fm_slot([765, -768]);
            mixer.sample_mix(1000, expansion, mix, mixer.fm_sum()).1
        };
        assert_eq!(render(100, 100, [0; 2]), [25162, -23894]);
        assert_eq!(render(0, 100, [0; 2]), [682; 2]);
        assert_eq!(render(100, 0, [0; 2]), [24480, -24576]);
        assert_eq!(render(0, 0, [0; 2]), [0; 2]);
        assert_eq!(render(200, 200, [0; 2]), [i16::MAX, i16::MIN]);
        assert_eq!(render(200, 200, [i32::MAX, i32::MIN]), [i16::MAX, i16::MIN]);
        assert_eq!(render(200, 200, [-30000, 30000]), [20324, -17788]);
    }

    #[test]
    fn muted_stems_keep_slot_count_and_filter_the_enabled_sum() {
        let mut history = StemHistory::EMPTY;
        let mut filter = PsgFilter::SILENT;
        let mut at = 0;
        filter.advance(0, 46080, |step| {
            at += step;
            history.psg_sample(at, [10, 20, 30, 40]);
            100
        });
        for i in 0..4 {
            assert_eq!(
                history.psg_level(at, 15 ^ (1 << i), &filter),
                100 - 10 * (i + 1)
            );
        }
        assert_eq!(history.psg_level(at, 0, &filter), 0);
        for i in 0..7 {
            let mut mixer = MdMixer::power_on();
            for ch in 0u8..7 {
                let pins = [i16::from(ch) + 1; 2];
                history.fm_slot(usize::from(ch), pins);
                mixer.fm_slot(pins);
            }
            let kept = history.finish_fm(127 ^ (1 << i), mixer.fm_sum());
            assert_eq!(
                mixer.sample_mix(0, [0; 2], MdAudioMix::VA3, kept).1,
                [i16::try_from((28 - i - 1) * 32 / 7).unwrap(); 2]
            );
        }
    }
}

#[cfg(test)]
mod megasd_mix_tests {
    use super::{MdAudioMix, MdMixer, megasd_expansion};
    #[test]
    fn megasd_gain_enters_the_existing_single_saturation_sum() {
        let mut mixer = MdMixer::power_on();
        mixer.fm_slot([768, -768]);
        let (_, output) = mixer.sample_with_expansion(0, megasd_expansion([20000, -20000]));
        assert_eq!(output, [i16::MAX, i16::MIN]);
        let mut mixer = MdMixer::power_on();
        mixer.fm_slot([10, -10]);
        let (_, output) = mixer.sample_mix(
            0,
            megasd_expansion([1000, -1000]),
            MdAudioMix::VA3,
            mixer.fm_sum(),
        );
        assert_eq!(output, [1120, -1120]);
    }
}
