// SPDX-License-Identifier: MPL-2.0
use serde::{Deserialize, Serialize};

// Match the two PSG conversion slopes in top-audio (MdProjection::Reference
// versus PsgMixer). Apply the ratio to the whole 8-bit board mix so its
// FM/PSG balance, canonical PCM and saved master volume stay unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioFamily {
    MegaDrive,
    Sega8Bit,
}

impl AudioFamily {
    pub(super) const fn makeup(self) -> f64 {
        match self {
            Self::MegaDrive => 1.0,
            Self::Sega8Bit => 79.0 / 15.0,
        }
    }
}

/// Desktop output gain, independent of canonical PCM and machine state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct MasterVolume {
    percent: u16,
    pub muted: bool,
}

impl Default for MasterVolume {
    fn default() -> Self {
        Self::new(100, false)
    }
}

impl MasterVolume {
    #[allow(clippy::trivially_copy_pass_by_ref)] // serde skip predicate signature
    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
    #[must_use]
    pub const fn new(percent: u16, muted: bool) -> Self {
        Self {
            percent: if percent > 200 { 200 } else { percent },
            muted,
        }
    }
    #[must_use]
    pub fn percent(self) -> u16 {
        self.percent.min(200)
    }
    #[must_use]
    pub fn step(self, up: bool) -> Self {
        Self::new(
            if up {
                self.percent().saturating_add(5)
            } else {
                self.percent().saturating_sub(5)
            },
            self.muted,
        )
    }
    #[must_use]
    pub fn decibels(self) -> f64 {
        20.0 * (f64::from(self.percent()) / 100.0).log10()
    }
    #[must_use]
    pub fn readout(self) -> String {
        if self.percent() == 0 {
            "0% (−∞ dB)".into()
        } else {
            format!("{}% ({:+.1} dB)", self.percent(), self.decibels())
        }
    }
    pub(super) fn packed(self) -> u32 {
        u32::from(self.percent()) | (u32::from(self.muted) << 16)
    }
    pub(super) fn unpacked(bits: u32) -> Self {
        Self::new(u16::try_from(bits & 0xffff).unwrap(), bits & 0x10000 != 0)
    }
    pub(super) fn gain(self, family: AudioFamily) -> f64 {
        if self.muted {
            0.0
        } else {
            f64::from(self.percent()) / 100.0 * family.makeup()
        }
    }
    #[cfg(test)]
    pub(super) fn sample(self, sample: i16, family: AudioFamily) -> i16 {
        output_sample(sample, self.gain(family))
    }
}

/// The same transfer at every gain makes output magnitude monotone in the
/// slider, including 50→51%. Net unity is exact below the knee; samples above
/// 0.8 full scale after family makeup and volume are compressed at every
/// slider level to avoid a gain-boundary jump.
pub(super) fn output_sample(sample: i16, gain: f64) -> i16 {
    let value = f64::from(sample) * gain;
    let magnitude = value.abs() / 32768.0;
    let excess = (magnitude - 0.8).max(0.0);
    let value = if excess == 0.0 {
        value
    } else {
        value.signum() * (0.8 + 0.2 * excess / (0.2 + excess)) * 32768.0
    };
    #[allow(clippy::cast_possible_truncation)]
    {
        value as i16
    }
}

/// A five-millisecond, frame-counted linear ramp. Retargeting starts from the
/// current interpolated gain; both stereo samples share each step.
pub(super) struct GainRamp {
    current: f64,
    target: f64,
    left: u32,
    length: u32,
}
impl GainRamp {
    pub(super) fn new(gain: f64, length: u32) -> Self {
        Self {
            current: gain,
            target: gain,
            left: 0,
            length: length.max(1),
        }
    }
    pub(super) fn target(&mut self, gain: f64) {
        if self.target.to_bits() != gain.to_bits() {
            self.target = gain;
            self.left = self.length;
        }
    }
    pub(super) fn next(&mut self) -> f64 {
        if self.left != 0 {
            self.current += (self.target - self.current) / f64::from(self.left);
            self.left -= 1;
        }
        self.current
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gain_and_readout() {
        assert_eq!(
            MasterVolume::new(50, false).sample(3000, AudioFamily::Sega8Bit),
            7900
        );
        assert_eq!(
            MasterVolume::new(100, false).sample(3000, AudioFamily::Sega8Bit),
            15800
        );
        assert!((MasterVolume::new(50, false).decibels() + 6.0206).abs() < 0.0001);
        assert_eq!(MasterVolume::default().readout(), "100% (+0.0 dB)");
        assert_eq!(MasterVolume::new(0, false).readout(), "0% (−∞ dB)");
        assert!((MasterVolume::new(200, false).decibels() - 6.0206).abs() < 0.0001);
    }
    #[test]
    fn standalone_psg_matches_the_md_reference_at_default_volume() {
        // Canonical PCM at 1000 and 4000 milli-levels, respectively.
        // PsgMixer truncates before host gain, losing less than one input count.
        for (sms, md) in [(682, 3595), (2730, 14381)] {
            let volume = MasterVolume::default();
            let out = volume.sample(sms, AudioFamily::Sega8Bit);
            assert!(out.abs_diff(volume.sample(md, AudioFamily::MegaDrive)) <= 6);
        }
    }

    #[test]
    fn linear_below_the_knee_and_bounded_at_every_slider_level() {
        // Multiples of 15 project to whole counts up to the last step below the knee.
        for step in -331..=331 {
            assert_eq!(
                MasterVolume::default().sample(step * 15, AudioFamily::Sega8Bit),
                step * 79
            );
        }
        for sample in i16::MIN..=i16::MAX {
            if i32::from(sample).abs() <= 26214 {
                assert_eq!(
                    MasterVolume::new(100, false).sample(sample, AudioFamily::MegaDrive),
                    sample
                );
            }
            assert_eq!(
                MasterVolume::new(50, false).sample(sample, AudioFamily::MegaDrive),
                sample / 2
            );
            for percent in [0, 25, 50, 51, 100, 150, 200] {
                let boosted =
                    MasterVolume::new(percent, false).sample(sample, AudioFamily::Sega8Bit);
                assert!(boosted > i16::MIN && boosted < i16::MAX);
            }
            assert_eq!(
                MasterVolume::new(200, true).sample(sample, AudioFamily::Sega8Bit),
                0
            );
        }
    }
    #[test]
    fn slider_gain_is_monotone_including_fifty_to_fifty_one_percent() {
        // Every integer slider level and every positive i16 sample; the
        // transfer is odd, so negative magnitudes follow the same ordering.
        for sample in 0..=i16::MAX {
            let mut last = 0;
            for percent in 0..=200 {
                let output =
                    MasterVolume::new(percent, false).sample(sample, AudioFamily::Sega8Bit);
                assert!(output >= last, "sample={sample} percent={percent}");
                assert_eq!(
                    MasterVolume::new(percent, false).sample(-sample, AudioFamily::Sega8Bit),
                    -output
                );
                last = output;
            }
        }
    }
    #[test]
    #[allow(clippy::float_cmp)] // These dyadic ramp steps must be exact.
    fn ramp_retargets_without_jumps_and_reaches_mute() {
        let mut ramp = GainRamp::new(1.0, 4);
        ramp.target(2.0);
        assert_eq!(ramp.next(), 1.25);
        assert_eq!(ramp.next(), 1.5);
        ramp.target(0.0);
        assert_eq!(ramp.next(), 1.125);
        assert_eq!(ramp.next(), 0.75);
        assert_eq!(ramp.next(), 0.375);
        assert_eq!(ramp.next(), 0.0);
        assert_eq!(ramp.next(), 0.0);
    }
    #[test]
    fn measured_loud_case_output_peaks() {
        // The soft knee is odd and monotone, so applying it to the measured
        // absolute core peak gives the peak over that entire PCM recording.
        for (percent, expected, negative) in [(100, 29490, 29491), (200, 31831, 31831)] {
            let volume = MasterVolume::new(percent, false);
            let peak = volume.sample(i16::MAX, AudioFamily::MegaDrive);
            assert_eq!(peak, expected);
            assert_eq!(volume.sample(i16::MIN, AudioFamily::MegaDrive), -negative);
            assert_eq!(volume.sample(-i16::MAX, AudioFamily::MegaDrive), -peak);
            let mut last = i16::MIN;
            for sample in i16::MIN..=i16::MAX {
                let output = volume.sample(sample, AudioFamily::MegaDrive);
                assert!(output >= last);
                last = output;
            }
            println!(
                "VA3 loud synthetic at {percent}% after MD unity makeup/limiter: positive={peak}, negative=-{negative} ({:.4} dBFS)",
                20.0 * (f64::from(peak) / 32768.0).log10()
            );
        }
    }
    #[test]
    fn steps_and_clamps() {
        assert_eq!(MasterVolume::default().step(true).percent(), 105);
        assert_eq!(MasterVolume::default().step(false).percent(), 95);
        assert_eq!(MasterVolume::new(198, false).step(true).percent(), 200);
        assert_eq!(MasterVolume::new(2, false).step(false).percent(), 0);
        assert_eq!(MasterVolume::new(999, false).percent(), 200);
    }
}
