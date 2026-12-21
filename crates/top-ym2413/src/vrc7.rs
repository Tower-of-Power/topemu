// SPDX-License-Identifier: MPL-2.0
//! Konami VRC7 (DS1001) OPLL audio synthesizer variant.
//!
//! # Overview
//!
//! Shares the 18-step operator, envelope, LFO, and log-sin/exponent pipeline
//! of [`Ym2413`](super::Ym2413) while applying the DS1001 silicon differences
//! specified in `S-NES-EXP` §2.2:
//!
//! - Uses the 15 silicon-dumped VRC7 fixed instrument patches (patches 1–15)
//!   plus the writable user instrument 0 (`$00–$07`).
//! - Emits six two-operator melody channels (`0..=5`) in series on `MO` with
//!   the nonnegative active-slot `+1` pedestal, muting `MO` during modulator
//!   and unused slots and holding `RO` permanently at `0`.
//! - Forces the internal DS1001 rhythm slot schedule on so percussion is never
//!   exposed through `$0E`.
//! - Supports `$E000.6` sound reset, which silences output, clears audio
//!   registers, and resets tremolo (AM) phase while preserving vibrato phase.
//!
//! # References
//!
//! - `S-NES-EXP` §2.2, `crates/top-cart/src/nes/expansion.rs:186-207`.
//! - `crates/top-ym2413/src/lib.rs:650-653,761-762,775-784`.
//! - `crates/top-ym2413/src/rom.rs`.

#![deny(clippy::float_arithmetic)]

use top_state::pod_struct;

use super::{CHANNEL, OutputSource, STEPS, Ym2413, carrier, rom::VRC7_INSTRUMENTS};

/// Complete Konami VRC7 (DS1001) OPLL digital image.
///
/// Separate from [`Ym2413`] so SMS/Mark III `SOPL` v1 state layout and
/// behaviour stay byte-identical.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vrc7Opll {
    chip: Ym2413,
}

impl Default for Vrc7Opll {
    fn default() -> Self {
        Self::cold()
    }
}

pod_struct!(Vrc7Opll { 1 => chip: Ym2413 });

impl Vrc7Opll {
    /// Deterministic cold-boot DS1001 digital image (rhythm schedule forced on).
    #[must_use]
    pub fn cold() -> Self {
        Self {
            chip: Ym2413::cold_vrc7(),
        }
    }

    /// Reinstall the cold digital image.
    pub fn reset(&mut self) {
        *self = Self::cold();
    }

    /// Operator step due on the next [`Self::clock`] call (`0..18`).
    #[must_use]
    pub const fn step(&self) -> u8 {
        self.chip.step()
    }

    /// Present an OPLL register-select strobe (`$9010`) in the current step.
    pub fn write_address(&mut self, addr: u8) {
        self.chip.write_address(addr);
    }

    /// Present an OPLL register-data strobe (`$9030`) in the current step.
    pub fn write_data(&mut self, data: u8) {
        self.chip.write_data(data);
    }

    /// Apply VRC7 `$E000.6` sound silence/reset: clear audio registers and
    /// tremolo phase while preserving vibrato phase (`S-NES-EXP` §2.2).
    pub fn apply_sound_reset(&mut self) {
        self.chip.apply_vrc7_sound_reset();
    }

    /// Hold tremolo (AM) phase at zero while `$E000.6` stays asserted.
    pub fn clear_tremolo(&mut self) {
        self.chip.clear_vrc7_tremolo();
    }

    /// Advance one 4-master-clock operator step and return the latched `MO` pin
    /// code (`-256..=+256` with `+1` pedestal on active melody slots, `0` on
    /// inactive slots; `RO` is permanently `0`).
    pub fn clock(&mut self) -> i16 {
        self.chip.clock_core_with_patches::<true>(None)[0]
    }

    /// Advance one operator step using an optional custom 18-patch ROM table
    /// (e.g. from an `NSFe` `VRC7` chunk).
    pub fn clock_with_patches(&mut self, custom_rom: Option<&[[u8; 8]; 18]>) -> i16 {
        self.chip.clock_core_with_patches::<true>(custom_rom)[0]
    }

    /// Advance one operator step and return `[MO, RO]` (where `RO` is always `0`).
    pub fn clock_pins(&mut self) -> [i16; 2] {
        self.chip.clock_core_with_patches::<true>(None)
    }

    /// Active melody channel (`0..=5`) driving the `MO` code returned by the
    /// next [`Self::clock`] call, or `None` on muted modulator/unused slots.
    #[must_use]
    pub fn output_source(&self) -> Option<OutputSource> {
        let slot = (self.chip.step() + STEPS - 4) % STEPS;
        if carrier(slot) && slot < 12 {
            u8::try_from(CHANNEL[usize::from(slot)])
                .ok()
                .map(OutputSource::Melody)
        } else {
            None
        }
    }

    /// Validate all DS1001 register, pipeline, and pin invariants.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.chip.valid_vrc7()
    }

    /// Inspect one of the 15 fixed VRC7 silicon ROM patches (`1..=15`).
    #[must_use]
    #[allow(
        clippy::cast_lossless,
        reason = "From<u8> for usize is not const on stable Rust"
    )]
    pub const fn rom_patch(index: u8) -> Option<[u8; 8]> {
        if matches!(index, 1..=15) {
            Some(VRC7_INSTRUMENTS[(index - 1) as usize])
        } else {
            None
        }
    }

    /// Inspect the writable user instrument 0 registers (`$00–$07`).
    #[must_use]
    pub const fn user_patch(&self) -> [u8; 8] {
        self.chip.user_patch
    }

    /// Inspect the test register (`$0F`, low 4 bits).
    #[must_use]
    pub const fn test_reg(&self) -> u8 {
        self.chip.test
    }

    /// Inspect raw channel registers `(fnum_lo, control, instrument_volume)` for
    /// melody channel `0..=5`.
    #[must_use]
    #[allow(
        clippy::cast_lossless,
        reason = "From<u8> for usize is not const on stable Rust"
    )]
    pub const fn channel_regs(&self, channel: u8) -> Option<(u8, u8, u8)> {
        if channel < 6 {
            let ch = self.chip.channels[channel as usize];
            Some((ch.low, ch.control, ch.instrument_volume))
        } else {
            None
        }
    }

    /// Inspect tremolo (AM) LFO phase `(am_word, am_down, am_level)`.
    #[must_use]
    pub const fn tremolo_phase(&self) -> (u16, bool, u8) {
        (
            self.chip.lfo.am_word,
            self.chip.lfo.am_down,
            self.chip.lfo.am_level,
        )
    }

    /// Inspect vibrato LFO phase `(sample_counter, vibrato_position)`.
    #[must_use]
    pub const fn vibrato_phase(&self) -> (u16, u8) {
        (self.chip.lfo.sample, self.chip.lfo.vibrato)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rom::INSTRUMENTS;

    fn write_reg(chip: &mut Vrc7Opll, addr: u8, data: u8) {
        chip.write_address(addr);
        for _ in 0..3 {
            let _ = chip.clock();
        }
        chip.write_data(data);
        for _ in 0..21 {
            let _ = chip.clock();
        }
    }

    #[test]
    fn rom_patches_match_vrc7_silicon_table_and_differ_from_sms_ym2413() {
        assert_eq!(Vrc7Opll::rom_patch(0), None);
        assert_eq!(Vrc7Opll::rom_patch(16), None);
        assert_eq!(
            Vrc7Opll::rom_patch(1),
            Some([0x03, 0x21, 0x05, 0x06, 0xe8, 0x81, 0x42, 0x27])
        );
        assert_eq!(
            Vrc7Opll::rom_patch(15),
            Some([0x21, 0x72, 0x0d, 0x00, 0xc1, 0xd5, 0x56, 0x06])
        );
        // Every VRC7 melodic patch index differs from the SMS YM2413 table at the same slot.
        for index in 1..=15u8 {
            assert_ne!(
                Vrc7Opll::rom_patch(index).unwrap(),
                INSTRUMENTS[usize::from(index - 1)],
                "patch {index} must not reuse SMS YM2413 slot"
            );
        }
    }

    #[test]
    fn ds1001_emits_six_melody_channels_with_pedestal_and_suppresses_ro() {
        let mut chip = Vrc7Opll::cold();
        assert!(chip.valid());
        // First clock returns cold latch [0, 0].
        assert_eq!(chip.clock_pins(), [0, 0]);
        // Complete initial frame and verify steady-state silent frame:
        // active melody slots (producing 3, 4, 5, 9, 10, 11 -> returned on steps 7, 8, 9, 13, 14, 15)
        // emit +1 pedestal on MO; all other slots emit 0; RO is always 0.
        while chip.step() != 0 {
            assert_eq!(chip.clock_pins()[1], 0);
        }
        let mut active_steps = 0u8;
        for step in 0..STEPS {
            let src = chip.output_source();
            let [mo, ro] = chip.clock_pins();
            assert_eq!(ro, 0, "DS1001 RO must stay 0 on step {step}");
            if matches!(step, 7..=9 | 13..=15) {
                assert!(matches!(src, Some(OutputSource::Melody(0..=5))));
                assert_eq!(mo, 1, "silent melody slot must carry +1 pedestal");
                active_steps += 1;
            } else {
                assert_eq!(src, None);
                assert_eq!(mo, 0, "non-melody slot must mute MO");
            }
        }
        assert_eq!(active_steps, 6);

        // Attempting to write rhythm register $0E or channel 6 ($16/$26/$36) has no rhythm/ch6 output.
        write_reg(&mut chip, 0x0e, 0x3f);
        write_reg(&mut chip, 0x36, 0x10);
        write_reg(&mut chip, 0x16, 0x80);
        write_reg(&mut chip, 0x26, 0x18);
        for _ in 0..72 {
            let [mo, ro] = chip.clock_pins();
            assert_eq!(ro, 0);
            assert!(mo == 0 || mo == 1);
        }
        assert!(chip.valid());
    }

    #[test]
    fn sound_reset_clears_registers_and_tremolo_while_preserving_vibrato() {
        let mut chip = Vrc7Opll::cold();
        // Program user patch 0, channel 0 note, and fast LFO test bit 3 to advance both LFOs.
        write_reg(&mut chip, 0x00, 0x81);
        write_reg(&mut chip, 0x01, 0x41);
        write_reg(&mut chip, 0x04, 0xf0);
        write_reg(&mut chip, 0x05, 0xf0);
        write_reg(&mut chip, 0x30, 0x00);
        write_reg(&mut chip, 0x10, 0xab);
        write_reg(&mut chip, 0x20, 0x18);
        write_reg(&mut chip, 0x0f, 0x08);
        for _ in 0..400 {
            let _ = chip.clock();
        }
        let (am_word_before, _, am_level_before) = chip.tremolo_phase();
        let (vib_sample_before, vib_pos_before) = chip.vibrato_phase();
        assert_ne!((am_word_before, am_level_before), (0, 0));
        assert_ne!((vib_sample_before, vib_pos_before), (0, 0));
        assert_eq!(chip.user_patch()[0], 0x81);
        assert_eq!(chip.channel_regs(0), Some((0xab, 0x18, 0x00)));
        assert_eq!(chip.test_reg(), 0x08);

        // Assert $E000.6 sound reset: registers + tremolo cleared, vibrato preserved.
        chip.apply_sound_reset();
        assert!(chip.valid());
        assert_eq!(chip.user_patch(), [0; 8]);
        assert_eq!(chip.channel_regs(0), Some((0, 0, 0)));
        assert_eq!(chip.test_reg(), 0);
        assert_eq!(chip.tremolo_phase(), (0, false, 0));
        assert_eq!(chip.vibrato_phase(), (vib_sample_before, vib_pos_before));
    }

    #[test]
    fn sms_ym2413_layout_and_behavior_remain_unchanged() {
        let mut sms = Ym2413::default();
        assert!(sms.valid());
        assert_eq!(sms.clock(), [0, 0]);
        // On SMS YM2413 (no rhythm), all 9 melody channels are active and idle pins carry +1.
        for _ in 0..17 {
            let _ = sms.clock();
        }
        let mut saw_ch8 = false;
        for _ in 0..STEPS {
            if sms.output_source() == Some(OutputSource::Melody(8)) {
                saw_ch8 = true;
            }
            let [mo, ro] = sms.clock();
            assert_eq!((mo, ro), (1, 1));
        }
        assert!(saw_ch8);
    }
}
