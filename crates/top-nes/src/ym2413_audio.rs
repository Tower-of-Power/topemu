// SPDX-License-Identifier: MPL-2.0
//! Sibling `YM2413` (`K-663A` OPLL clone) synthesizer clocked on an independent
//! 3.579545 MHz resonator for Family Noraebang (NES 2.0 mapper `515.0`).
//!
//! # Overview
//!
//! `Tier2Board` (mapper `515.0` in `top-cart`) decodes write-only `$6000`
//! (register index) and `$6001` (register data) strobes without depending on
//! `top-ym2413`, preserving the chip-layer isolation enforced by
//! `tools/arch_lint.py`. `top-core::nes` owns this sibling [`Ym2413Audio`]
//! unit whenever mapper `515.0` is mounted and schedules its 4-master-clock
//! operator steps on the exact rational `DomainId::Nes` half-master ratio
//! shared with [`super::vrc7_audio::step_ratio`]:
//! - NTSC: `48 / 1` ticks per operator step (`864` ticks per 18-step sample).
//! - PAL / Dendy: `7_803_169 / 131_250` ticks per operator step.
//!
//! Unlike the Konami `VRC7` (`DS1001`) part, the `K-663A` on Family Noraebang
//! uses the full original Yamaha `YM2413` instrument ROM, all 9 melody
//! channels, and the 5-voice rhythm generator (`$0E` bit 5) \[1]\[2]\[3].
//!
//! # Quirks
//!
//! 1. **Pin pedestal cancellation (`top-audio` / `top-ym2413` contract \[3]).**
//!    `Ym2413::clock()` returns multiplexed `[mo, ro]` pin codes where the
//!    inactive pin carries the shared `±1` sign pedestal and the active pin
//!    carries the voice excursion. Taking `if mo.abs() >= ro.abs() { mo - ro } else { ro - mo }`
//!    recovers exact zero on idle slots and signed `-255..=+255` excursions on
//!    every active melody or percussion slot.
//! 2. **Signed Q15 scaling (`U-3915`, `U-1159`).** Across an 18-step frame,
//!    rhythm mode activates up to 16 slots (`6` melody + `10` percussion), so
//!    clamping the accumulated frame sum to `-4080..=+4080` and multiplying by
//!    [`YM2413_GAIN`] (`8`) maps cleanly into signed Q15 (`-32_640..=+32_640`)
//!    without clipping before console expansion-audio routing.
//! 3. **Bus commits (`top-ym2413` §Bus \[3]).** Register writes forward
//!    directly to [`Ym2413::write_address`] and [`Ym2413::write_data`], relying
//!    on `top-ym2413`'s own strobe-edge and channel-slot commit state machine.
//! 4. **Savestate layout (`NOPL` v1).** Mounted mapper `515.0` boards attach an
//!    optional `NOPL` v1 chunk at path `[10, 0, 0, 0]`, leaving `NESB` v7,
//!    `NESC` v13, and `NVRC` v1 byte-identical for all other boards.
//!
//! # Known unknowns
//!
//! - `U-3915` (`docs/unknowns/U-3915-nes-family-noraebang-515.md`): exact
//!   `K-663A` clock source, patch-ROM equivalence, analog `KA22134` mix/filter
//!   gains, and write-wait behaviour.
//! - `U-0481`: `YM2413` `/CS=0, /WE=1, A0=0` test-data readout.
//!
//! # References
//!
//! 1. `NESdev` Wiki,
//!    [NES 2.0 Mapper 515](https://www.nesdev.org/w/index.php?title=NES_2.0_Mapper_515&oldid=22771).
//! 2. `NESdev` Forums,
//!    [Family Noraebang thread (`t=16124`)](https://forums.nesdev.org/viewtopic.php?t=16124).
//! 3. `crates/top-ym2413/src/lib.rs:1762-1935`,
//!    `crates/top-audio/src/sms/fm.rs:1-83`, and
//!    `crates/top-nes/src/vrc7_audio.rs:1-185`.

#![deny(clippy::float_arithmetic)]

use top_cart::nes::{
    board::AudioStrobe,
    tier2::{NORAEBANG_YM2413_ADDR_PORT, NORAEBANG_YM2413_DATA_PORT},
};
use top_state::{Pod, StateError};
use top_time::NesTimingProfile;
use top_ym2413::{STEPS, Ym2413};

use super::vrc7_audio::step_ratio;

/// File chunk tag for Family Noraebang independent `YM2413` resonator and OPLL state.
pub const NOPL_CHUNK: [u8; 4] = *b"NOPL";
/// Initial `NOPL` chunk layout version (`NOPL` v1).
pub const NOPL_VERSION: u16 = 1;

/// Integer gain scaling centered 18-step `YM2413` melody+rhythm sums into signed Q15.
pub const YM2413_GAIN: i16 = 8;
const MAX_SLOT_EXCURSION: u16 = 255;
// In rhythm mode up to 6 melody and 10 percussion slots drive a signal in one 18-step frame.
const MAX_PARTIAL: i16 = 16 * 255;
const MAX_STEM: i16 = MAX_PARTIAL * YM2413_GAIN;

/// Complete serializable continuation of the sibling `YM2413` audio unit (`NOPL` v1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Ym2413AudioState {
    #[id(1)]
    pub resonator_step: u64,
    #[id(2)]
    pub floor_tick: u64,
    #[id(3)]
    pub phase_rem: u32,
    #[id(4)]
    pub partial_sum: i16,
    #[id(5)]
    pub held_stem: i16,
    #[id(6)]
    pub opll: Ym2413,
}

impl Default for Ym2413AudioState {
    fn default() -> Self {
        Self::cold()
    }
}

impl Ym2413AudioState {
    /// Cold-boot resonator origin (`step = 0`, `tick = 0`) and `Ym2413::COLD`.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            resonator_step: 0,
            floor_tick: 0,
            phase_rem: 0,
            partial_sum: 0,
            held_stem: 0,
            opll: Ym2413::COLD,
        }
    }

    /// Ceiling `DomainId::Nes` half-master tick at which `resonator_step` executes.
    #[must_use]
    pub const fn due_tick(&self) -> u64 {
        self.floor_tick
            .saturating_add(if self.phase_rem == 0 { 0 } else { 1 })
    }

    /// Validate structural invariants independently of the exclusive cut tick.
    ///
    /// # Errors
    /// Refuses out-of-range remainders, inconsistent rational step products,
    /// step/chip misalignment, out-of-range sums/stems, or malformed `YM2413` state.
    pub fn validate_shape(&self, timing: NesTimingProfile) -> Result<(), StateError> {
        let (p_step, q_step) = step_ratio(timing);
        let lhs = u128::from(self.floor_tick) * u128::from(q_step) + u128::from(self.phase_rem);
        let rhs = u128::from(self.resonator_step) * u128::from(p_step);
        let step_matches = self.resonator_step % u64::from(STEPS) == u64::from(self.opll.step());
        let partial_in_bounds =
            self.partial_sum.unsigned_abs() <= u16::from(self.opll.step()) * MAX_SLOT_EXCURSION;
        if u64::from(self.phase_rem) < q_step
            && lhs == rhs
            && step_matches
            && partial_in_bounds
            && (-MAX_STEM..=MAX_STEM).contains(&self.held_stem)
            && self.held_stem % YM2413_GAIN == 0
            && self.opll.valid()
        {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    /// Validate all structural invariants and alignment against the exclusive `cut`.
    ///
    /// # Errors
    /// Refuses states whose scheduled step lies behind `cut` or whose prior
    /// completed step has not yet passed `cut`.
    pub fn validate_at_cut(&self, timing: NesTimingProfile, cut: u64) -> Result<(), StateError> {
        self.validate_shape(timing)?;
        if self.due_tick() < cut {
            return Err(StateError::InvalidScalar);
        }
        if self.resonator_step == 0 {
            if cut != 0 {
                return Err(StateError::InvalidScalar);
            }
            return Ok(());
        }
        let (p_step, q_step) = step_ratio(timing);
        let prev_exact = u128::from(self.resonator_step - 1) * u128::from(p_step);
        let prev_due = prev_exact.div_ceil(u128::from(q_step));
        if prev_due >= u128::from(cut) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Live sibling `YM2413` (`K-663A`) audio unit owned by `top_core::nes::NesMachine`.
pub struct Ym2413Audio {
    state: Ym2413AudioState,
}

impl Ym2413Audio {
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            state: Ym2413AudioState::cold(),
        }
    }

    #[must_use]
    pub const fn due_tick(&self) -> u64 {
        self.state.due_tick()
    }

    #[must_use]
    pub const fn held_sample(&self) -> i16 {
        self.state.held_stem
    }

    #[must_use]
    pub const fn save_state(&self) -> Ym2413AudioState {
        self.state
    }

    pub fn load_state(&mut self, state: &Ym2413AudioState) {
        self.state = *state;
    }

    /// Advance one 4-master-clock `YM2413` operator step at its scheduled tick.
    pub fn step(&mut self, timing: NesTimingProfile) {
        let (p_step, q_step) = step_ratio(timing);
        let sum = u64::from(self.state.phase_rem) + p_step;
        self.state.floor_tick = self.state.floor_tick.saturating_add(sum / q_step);
        self.state.phase_rem = u32::try_from(sum % q_step).unwrap_or(0);
        self.state.resonator_step = self.state.resonator_step.saturating_add(1);

        let [mo, ro] = self.state.opll.clock();
        let excursion = if mo.abs() >= ro.abs() {
            mo - ro
        } else {
            ro - mo
        };
        self.state.partial_sum = self.state.partial_sum.saturating_add(excursion);
        if self.state.opll.step() == 0 {
            let sum = self.state.partial_sum.clamp(-MAX_PARTIAL, MAX_PARTIAL);
            self.state.partial_sum = 0;
            self.state.held_stem = sum.saturating_mul(YM2413_GAIN);
        }
    }

    /// Commit a board-forwarded `$6000` (index) or `$6001` (data) strobe at Phase 4.
    pub fn write_strobe(&mut self, strobe: AudioStrobe) {
        if let AudioStrobe::WriteReg { addr, value } = strobe {
            match addr {
                NORAEBANG_YM2413_ADDR_PORT => self.state.opll.write_address(value),
                NORAEBANG_YM2413_DATA_PORT => self.state.opll.write_data(value),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_reg(unit: &mut Ym2413Audio, timing: NesTimingProfile, reg: u8, val: u8) {
        unit.write_strobe(AudioStrobe::WriteReg {
            addr: NORAEBANG_YM2413_ADDR_PORT,
            value: reg,
        });
        for _ in 0..4 {
            unit.step(timing);
        }
        unit.write_strobe(AudioStrobe::WriteReg {
            addr: NORAEBANG_YM2413_DATA_PORT,
            value: val,
        });
        for _ in 0..24 {
            unit.step(timing);
        }
    }

    #[test]
    fn ym2413_audio_rational_clock_and_validation() {
        for timing in [
            NesTimingProfile::Ntsc,
            NesTimingProfile::Pal,
            NesTimingProfile::Dendy,
        ] {
            let mut unit = Ym2413Audio::cold();
            assert_eq!(unit.due_tick(), 0);
            assert!(unit.save_state().validate_at_cut(timing, 0).is_ok());

            for _ in 0..54 {
                let before = unit.due_tick();
                unit.step(timing);
                let after = unit.due_tick();
                assert!(after > before);
                assert!(unit.save_state().validate_at_cut(timing, after).is_ok());
                assert!(unit.save_state().validate_at_cut(timing, before).is_err());
                assert!(
                    unit.save_state()
                        .validate_at_cut(timing, after + 1)
                        .is_err()
                );
            }
        }
    }

    #[test]
    fn ym2413_audio_synthesizes_melody_and_rhythm_voices() {
        let timing = NesTimingProfile::Ntsc;
        let mut melody = Ym2413Audio::cold();
        // Piano (instrument 3), loudest volume (0), channel 1 key-on.
        write_reg(&mut melody, timing, 0x30, 0x30);
        write_reg(&mut melody, timing, 0x10, 0xac);
        write_reg(&mut melody, timing, 0x20, 0x18);
        let mut saw_melody = false;
        for _ in 0..720 {
            melody.step(timing);
            if melody.held_sample() != 0 {
                saw_melody = true;
            }
        }
        assert!(saw_melody, "melody channel should produce non-zero audio");
        assert!(melody.save_state().validate_shape(timing).is_ok());

        // Rhythm mode ($0E bit 5) + bass drum + snare + hi-hat on channels 7-9.
        let mut rhythm = Ym2413Audio::cold();
        write_reg(&mut rhythm, timing, 0x16, 0x20);
        write_reg(&mut rhythm, timing, 0x26, 0x05);
        write_reg(&mut rhythm, timing, 0x17, 0x50);
        write_reg(&mut rhythm, timing, 0x27, 0x05);
        write_reg(&mut rhythm, timing, 0x18, 0xc0);
        write_reg(&mut rhythm, timing, 0x28, 0x01);
        write_reg(&mut rhythm, timing, 0x36, 0x00);
        write_reg(&mut rhythm, timing, 0x37, 0x00);
        write_reg(&mut rhythm, timing, 0x38, 0x00);
        write_reg(&mut rhythm, timing, 0x0e, 0x3f);
        let mut saw_rhythm = false;
        for _ in 0..720 {
            rhythm.step(timing);
            if rhythm.held_sample() != 0 {
                saw_rhythm = true;
            }
        }
        assert!(saw_rhythm, "rhythm channels should produce non-zero audio");
        assert!(rhythm.save_state().validate_shape(timing).is_ok());
    }

    #[test]
    fn ym2413_audio_rejects_malformed_states() {
        let timing = NesTimingProfile::Ntsc;
        let mut unit = Ym2413Audio::cold();
        for _ in 0..5 {
            unit.step(timing);
        }
        let valid = unit.save_state();
        assert!(valid.validate_shape(timing).is_ok());

        let mut bad_rem = valid;
        bad_rem.phase_rem = 1;
        assert_eq!(
            bad_rem.validate_shape(timing),
            Err(StateError::InvalidScalar)
        );

        let mut bad_step = valid;
        bad_step.resonator_step += 1;
        assert_eq!(
            bad_step.validate_shape(timing),
            Err(StateError::InvalidScalar)
        );

        let mut bad_partial = valid;
        bad_partial.partial_sum = 5 * 255 + 1;
        assert_eq!(
            bad_partial.validate_shape(timing),
            Err(StateError::InvalidScalar)
        );

        let mut unaligned_sample = valid;
        unaligned_sample.held_stem = 3; // Not a multiple of YM2413_GAIN.
        assert_eq!(
            unaligned_sample.validate_shape(timing),
            Err(StateError::InvalidScalar)
        );

        let mut over_stem = valid;
        over_stem.held_stem = MAX_STEM + YM2413_GAIN;
        assert_eq!(
            over_stem.validate_shape(timing),
            Err(StateError::InvalidScalar)
        );
    }
}
