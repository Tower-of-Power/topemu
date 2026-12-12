// SPDX-License-Identifier: MPL-2.0
//! Integer board audio projection onto the ADR-0005 sample grid.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

mod fm;
mod ngcd;
pub use ngcd::NgcdMixer;
mod pcm;
pub use fm::FmReconstruction;
pub use pcm::PcmInput;
mod psg;
mod pwm;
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
    /// the frame index, so Mega CD Play slices can add deferred PCM/CD-DA stems.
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
