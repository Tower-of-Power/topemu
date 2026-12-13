// SPDX-License-Identifier: MPL-2.0
//! Reconstruct complete OPN2 multiplex frames before host rate conversion.

use top_state::pod_struct;

const SLOTS: u8 = 24;
const SOURCES: usize = 7;
type Frame = [[i16; 2]; SOURCES];

/// A completed frame supplies a constant level over the next 24 native slots.
/// Areas retain the sum of pin codes (24 times the average), avoiding rounding
/// individual channels or native slots before the final PCM division.
#[derive(Clone, Copy)]
pub struct FmReconstruction {
    seeded: bool,
    slots: u8,
    native_slot: u8,
    partial: Frame,
    held: Frame,
    area_slots: u8,
    area: [[i32; 2]; SOURCES],
}

pod_struct!(FmReconstruction {
    1 => seeded: bool, 2 => slots: u8 => 0..24, 3 => partial: Frame,
    4 => held: Frame, 5 => area_slots: u8 => 0..24, 6 => area: [[i32; 2]; SOURCES], 7 => native_slot: u8 => 0..24,
});

impl FmReconstruction {
    /// Placeholder used only while decoding a pre-v5 File. The load seeds
    /// the reconstruction from the restored chip phase before execution.
    pub const MISSING: Self = Self {
        seeded: false,
        slots: 0,
        native_slot: 0,
        partial: [[0; 2]; SOURCES],
        held: [[0; 2]; SOURCES],
        area_slots: 0,
        area: [[0; 2]; SOURCES],
    };
    // Reset FM is zero code, both sides enabled: every pin slot is +3.
    const PEDESTAL: Frame = [[12; 2], [12; 2], [12; 2], [12; 2], [12; 2], [12; 2], [0; 2]];
    pub const POWER: Self = Self {
        seeded: true,
        held: Self::PEDESTAL,
        ..Self::MISSING
    };

    #[must_use]
    pub const fn needs_seed(&self) -> bool {
        !self.seeded
    }

    /// Missing history warms up in the new projection, at the chip's phase.
    pub fn seed_missing(&mut self, slot: u8) {
        if self.needs_seed() {
            *self = Self::POWER;
            for i in 0..slot {
                let source = [1, 5, 3, 0, 4, 2][usize::from(i / 4)];
                for level in &mut self.partial[source] {
                    *level += 3;
                }
            }
            self.slots = slot;
            self.native_slot = slot;
        }
    }

    #[must_use]
    pub const fn phase_matches(&self, slot: u8) -> bool {
        self.needs_seed() || self.native_slot == slot
    }

    /// Reset changes future pins, not samples already collected by the
    /// converter. Keep the unfinished frame and its fill phase, while
    /// restarting the separately tracked chip phase at slot zero.
    pub fn reset(&mut self) {
        self.integrate();
        self.held = Self::PEDESTAL;
        self.native_slot = 0;
    }

    pub fn slot(&mut self, source: usize, pins: [i16; 2]) {
        for (sum, pin) in self.partial[source].iter_mut().zip(pins) {
            *sum += pin;
        }
        self.area_slots += 1;
        self.slots += 1;
        self.native_slot = (self.native_slot + 1) % SLOTS;
        if self.slots == SLOTS {
            self.integrate();
            self.held = core::mem::replace(&mut self.partial, [[0; 2]; SOURCES]);
            self.slots = 0;
        }
    }

    fn integrate(&mut self) {
        for (area, frame) in self.area.iter_mut().zip(self.held) {
            for (sum, level) in area.iter_mut().zip(frame) {
                *sum += i32::from(level) * i32::from(self.area_slots);
            }
        }
        self.area_slots = 0;
    }

    /// Finish an output interval, applying current mutes to its entire history.
    pub fn finish(&mut self, enabled: u8) -> [i32; 2] {
        self.integrate();
        let mut sum = [0; 2];
        for (source, area) in core::mem::replace(&mut self.area, [[0; 2]; SOURCES])
            .into_iter()
            .enumerate()
        {
            if enabled & (1 << source) != 0 {
                for (out, level) in sum.iter_mut().zip(area) {
                    *out += level;
                }
            }
        }
        sum
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        if self.needs_seed() {
            return self.slots == 0
                && self.native_slot == 0
                && self.area_slots == 0
                && self.partial.iter().flatten().all(|&v| v == 0)
                && self.held.iter().flatten().all(|&v| v == 0)
                && self.area.iter().flatten().all(|&v| v == 0);
        }
        self.slots < SLOTS
            && self.native_slot < SLOTS
            && self.area_slots <= self.slots
            && self
                .partial
                .iter()
                .flatten()
                .all(|v| v.unsigned_abs() <= 768 * u16::from(self.slots))
            && self
                .held
                .iter()
                .flatten()
                .all(|v| v.unsigned_abs() <= 768 * u16::from(SLOTS))
            && self
                .area
                .iter()
                .flatten()
                .all(|v| v.unsigned_abs() <= 768 * u32::from(SLOTS) * 28)
    }
}

#[cfg(test)]
#[allow(clippy::float_arithmetic, clippy::cast_precision_loss)]
mod tests {
    extern crate std;
    use super::*;
    use crate::{MdAudioMix, MdMixer};

    const HZ: u64 = 161_079_525;
    const SLOT: u64 = 126;

    fn render(mut code: impl FnMut(u64) -> i16, source: usize) -> std::vec::Vec<i16> {
        let mut reconstruction = FmReconstruction::POWER;
        let mut mixer = MdMixer::power_on();
        let mut slot = 0;
        let mut out = std::vec::Vec::new();
        for _ in 0..48_000 {
            let at = mixer.next_tick(HZ);
            while (slot + 1) * SLOT <= at {
                // One channel's active YM2612 pin slot in each 24-slot frame.
                let pin = if slot % 24 == 7 { code(slot / 24) } else { 0 };
                reconstruction.slot(source, [pin; 2]);
                mixer.fm_slot([0; 2]);
                slot += 1;
            }
            let sum = reconstruction.finish(0x7f);
            out.push(mixer.sample_frame_mix(0, [0; 2], MdAudioMix::VA3, sum).1[0]);
            assert!(reconstruction.valid());
        }
        out
    }

    #[test]
    fn constant_dac_has_no_multiplex_carrier_after_settling() {
        // The pin duty and signed code come from the top-opn2 header, note 7; this is a
        // rate-conversion invariant, not an analogue output-level golden.
        for code in [-768, -3, 0, 3, 765] {
            let pcm = render(|_| code, 6);
            assert!(
                pcm[100..]
                    .iter()
                    .all(|&sample| i64::from(sample) == i64::from(code) * 316 / 45)
            );
        }
    }

    fn amplitude(pcm: &[i16], frequency: f64) -> f64 {
        let (mut real, mut imaginary) = (0.0, 0.0);
        for (i, &sample) in pcm.iter().enumerate() {
            let angle = core::f64::consts::TAU * frequency * i as f64 / 48_000.0;
            real += f64::from(sample) * angle.cos();
            imaginary += f64::from(sample) * angle.sin();
        }
        (real * real + imaginary * imaginary).sqrt() * 2.0 / pcm.len() as f64
    }

    #[test]
    #[allow(clippy::cast_possible_truncation)]
    fn fm_sine_rejects_the_multiplex_carrier_image() {
        let frequency = HZ as f64 / (24.0 * SLOT as f64 * 64.0);
        let pcm = render(
            |frame| (700.0 * (core::f64::consts::TAU * frame as f64 / 64.0).sin()).round() as i16,
            0,
        );
        let settled = &pcm[1000..];
        let fundamental = amplitude(settled, frequency);
        let carrier = HZ as f64 / (24.0 * SLOT as f64) - 48_000.0;
        assert!(fundamental > 900.0, "fundamental {fundamental}");
        for image in [carrier - frequency, carrier, carrier + frequency] {
            let image = amplitude(settled, image);
            assert!(
                image < fundamental / 200.0,
                "image {image}, fundamental {fundamental}"
            );
        }
    }

    #[test]
    #[allow(clippy::cast_possible_truncation)]
    fn frame_hold_response_and_delay_are_explicit_without_compensation() {
        // Measure the frame hold at its native slot rate, independently of
        // the additional 48 kHz interval integration. Native frame levels
        // are timestamped at their frame start. This is a projection test,
        // not an analogue filter measurement.
        let rate = HZ as f64 / SLOT as f64;
        for (frequency, expected_db) in [
            (1000, -0.005),
            (10000, -0.51),
            (15000, -1.16),
            (20000, -2.12),
        ] {
            let check_delay = frequency == 1000;
            let frequency = f64::from(frequency);
            let mut reconstruction = FmReconstruction::POWER;
            let (mut real, mut imaginary, mut count) = (0.0, 0.0, 0_u32);
            for frame in 0..16384_u32 {
                let angle = core::f64::consts::TAU * frequency * f64::from(frame * 24) / rate;
                let code = (700.0 * angle.sin()).round() as i16;
                for slot in 0..24_u32 {
                    reconstruction.slot(0, if slot == 7 { [code; 2] } else { [0; 2] });
                    let output = f64::from(reconstruction.finish(1)[0]);
                    if frame >= 8 {
                        let at = (f64::from(frame * 24 + slot) + 0.5) / rate;
                        let angle = core::f64::consts::TAU * frequency * at;
                        real += output * angle.cos();
                        imaginary += output * angle.sin();
                        count += 1;
                    }
                }
            }
            let amplitude = 2.0 * real.hypot(imaginary) / f64::from(count);
            let db = 20.0 * (amplitude / 700.0).log10();
            assert!((db - expected_db).abs() < 0.03, "{frequency} Hz: {db} dB");
            if check_delay {
                let delay_us =
                    (-real).atan2(imaginary) / (core::f64::consts::TAU * frequency) * 1e6;
                assert!((delay_us - 28.16).abs() < 0.3, "delay {delay_us} us");
            }
        }
    }

    #[test]
    fn reset_keeps_partial_input_and_prior_area_but_holds_the_pedestal() {
        let mut a = FmReconstruction::POWER;
        for i in 0..24 {
            a.slot(0, if i == 7 { [3, -3] } else { [0; 2] });
        }
        a.finish(0x7f);
        for _ in 0..12 {
            a.slot(0, [2, -2]);
        }
        a.reset();
        assert_eq!(a.partial[0], [24, -24]);
        assert_eq!(a.slots, 12);
        assert!(a.phase_matches(0));
        for _ in 0..12 {
            a.slot(0, [3; 2]);
        }
        assert_eq!(a.held[0], [60, 12]);
        // Pre-reset held source 0: ±3 × 12; post-reset pedestal: 12 × 12.
        assert_eq!(a.finish(1), [180, 108]);
        assert!(a.phase_matches(12));
        assert!(a.valid());
    }

    #[test]
    fn power_and_midframe_reset_have_no_pedestal_dip() {
        let mut a = FmReconstruction::POWER;
        for i in 0..83 {
            if i == 37 {
                a.reset();
            }
            a.slot(0, [3; 2]);
            assert_eq!(a.finish(0x7f), [72; 2]);
        }
    }
}
