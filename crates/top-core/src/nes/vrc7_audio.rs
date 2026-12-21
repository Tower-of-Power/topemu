// SPDX-License-Identifier: MPL-2.0
//! Sibling Konami VRC7 OPLL synthesizer clocked on its independent 3.579545 MHz
//! ceramic resonator (`S-NES-EXP` §2.2–§2.3, ADR-0029 §3).
//!
//! # Overview
//!
//! `Vrc7Board` in `top-cart` emits write-only [`AudioStrobe`] events without
//! depending on `top-ym2413`. `top-core::nes` owns this sibling unit whenever
//! the resolved board populates the VRC7 resonator and audio mix path
//! (`expansion_audio == true`).
//!
//! Each 4-master-clock [`Vrc7Opll`] operator step advances on an exact rational
//! ratio of `DomainId::Nes` half-master ticks (zero floating point):
//! - NTSC: `48 / 1` ticks per operator step (`864` ticks per 18-step sample).
//! - PAL / Dendy: `7_803_169 / 131_250` ticks per operator step (`23_409_507 / 21_875`
//!   ticks per 18-step sample).
//!
//! # Quirks
//!
//! 1. **Write cooldown** (`S-NES-EXP` §2.3, `U-1153`). Allow 12 VRC7 master
//!    clocks (3 operator steps, 6 NTSC CPU cycles) after `$9010` address writes
//!    and 84 master clocks (21 operator steps, 42 NTSC CPU cycles) after `$9030`
//!    data writes. Premature strobes during cooldown are discarded provisionally.
//! 2. **Sound silence/reset (`$E000.6`)** (`S-NES-EXP` §2.2). Asserting bit 6
//!    silences the stem, clears OPLL registers and tremolo phase while keeping
//!    vibrato phase alive, and ignores `$9010`/`$9030` strobes while asserted.
//! 3. **Signed Q15 scaling** (`S-NES-EXP` §7, `U-1159`). Centered 6-channel
//!    melody sums (`-1536..=+1530`, removing the nonnegative active-slot `+1`
//!    pedestal) scale by positive integer gain `16` into signed Q15 before
//!    console expansion-audio routing (`ExpansionAudioRouting`).
//!
//! # References
//!
//! - `S-NES-EXP` §2.2–§2.3 & §7, `crates/top-cart/src/nes/expansion.rs:186-224,498-503`.
//! - `docs/adr/0029-nes-family.md:173-201,231,375` (`NVRC` v1, witness row 11).
//! - `docs/unknowns/U-1153-nes-vrc7-clock-and-board-gate.md`.

#![deny(clippy::float_arithmetic)]

use top_cart::nes::vrc7::{VRC7_AUDIO_ADDR_PORT, VRC7_AUDIO_CTRL_PORT, VRC7_AUDIO_DATA_PORT};
use top_state::{Pod, StateError};
use top_time::NesTimingProfile;
use top_ym2413::{CLOCKS_PER_STEP, OutputSource, STEPS, Vrc7Opll};

use super::AudioStrobe;

/// File chunk tag for VRC7 independent resonator and OPLL continuation.
pub const NVRC_CHUNK: [u8; 4] = *b"NVRC";
/// Initial VRC7 resonator + OPLL chunk layout version (`NVRC` v1).
pub const NVRC_VERSION: u16 = 1;

const NTSC_STEP_NUM: u64 = 48;
const NTSC_STEP_DEN: u64 = 1;
const PAL_STEP_NUM: u64 = 7_803_169;
const PAL_STEP_DEN: u64 = 131_250;

const ADDR_BUSY_CLOCKS: u8 = 12;
const DATA_BUSY_CLOCKS: u8 = 84;
const SOUND_DISABLE_BIT: u8 = 0x40;

/// Integer gain scaling centered 6-channel VRC7 sums into signed Q15.
pub(crate) const VRC7_GAIN: i16 = 16;
const MAX_PARTIAL: i16 = 6 * 256;
const MAX_STEM: i16 = MAX_PARTIAL * VRC7_GAIN;

/// Exact rational `(P_step, Q_step)` half-master ticks per 4-clock OPLL step.
#[must_use]
pub const fn step_ratio(timing: NesTimingProfile) -> (u64, u64) {
    match timing {
        NesTimingProfile::Ntsc => (NTSC_STEP_NUM, NTSC_STEP_DEN),
        NesTimingProfile::Pal | NesTimingProfile::Dendy => (PAL_STEP_NUM, PAL_STEP_DEN),
    }
}

/// Complete serializable continuation of the sibling VRC7 OPLL unit (`NVRC` v1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Vrc7AudioState {
    #[id(1)]
    pub resonator_step: u64,
    #[id(2)]
    pub floor_tick: u64,
    #[id(3)]
    pub phase_rem: u32,
    #[id(4)]
    pub write_busy_clocks: u8,
    #[id(5)]
    pub addr_latch: u8,
    #[id(6)]
    pub sound_disable: bool,
    #[id(7)]
    pub partial_sum: i16,
    #[id(8)]
    pub held_stem: i16,
    #[id(9)]
    pub opll: Vrc7Opll,
}

impl Default for Vrc7AudioState {
    fn default() -> Self {
        Self::cold()
    }
}

impl Vrc7AudioState {
    /// Cold-boot resonator origin (`step = 0`, `tick = 0`) and DS1001 image.
    #[must_use]
    pub fn cold() -> Self {
        Self {
            resonator_step: 0,
            floor_tick: 0,
            phase_rem: 0,
            write_busy_clocks: 0,
            addr_latch: 0,
            sound_disable: false,
            partial_sum: 0,
            held_stem: 0,
            opll: Vrc7Opll::cold(),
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
    /// invalid cooldown counts, out-of-range stems, or malformed OPLL state.
    pub fn validate_shape(&self, timing: NesTimingProfile) -> Result<(), StateError> {
        let (p_step, q_step) = step_ratio(timing);
        let lhs = u128::from(self.floor_tick) * u128::from(q_step) + u128::from(self.phase_rem);
        let rhs = u128::from(self.resonator_step) * u128::from(p_step);
        let step_matches = self.resonator_step % u64::from(STEPS) == u64::from(self.opll.step());
        let muted_consistent = !self.sound_disable
            || (self.held_stem == 0
                && self.partial_sum == 0
                && self.write_busy_clocks == 0
                && self.addr_latch == 0);
        if u64::from(self.phase_rem) < q_step
            && lhs == rhs
            && step_matches
            && self.write_busy_clocks <= DATA_BUSY_CLOCKS
            && self.write_busy_clocks.is_multiple_of(CLOCKS_PER_STEP)
            && (-MAX_PARTIAL..=MAX_PARTIAL).contains(&self.partial_sum)
            && (-MAX_STEM..=MAX_STEM).contains(&self.held_stem)
            && muted_consistent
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
        let prev_due = (prev_exact + u128::from(q_step) - 1) / u128::from(q_step);
        if prev_due >= u128::from(cut) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Live sibling VRC7 OPLL audio unit owned by [`NesMachine`](super::NesMachine).
///
/// The `obs_*` fields are non-serialized debugger-only mirrors updated solely
/// during `Inspect` stepping so `Play` has zero overhead and `NVRC` v1 `Pod`
/// layout stays byte-identical.
pub(crate) struct Vrc7Audio {
    state: Vrc7AudioState,
    obs_step: u64,
    obs_partial: [i16; 6],
    obs_held: [i16; 6],
}

impl Vrc7Audio {
    #[must_use]
    pub(crate) fn cold() -> Self {
        Self {
            state: Vrc7AudioState::cold(),
            obs_step: 0,
            obs_partial: [0; 6],
            obs_held: [0; 6],
        }
    }

    #[must_use]
    pub(crate) const fn due_tick(&self) -> u64 {
        self.state.due_tick()
    }

    #[must_use]
    pub(crate) const fn held_sample(&self) -> i16 {
        self.state.held_stem
    }

    #[must_use]
    pub(crate) const fn save_state(&self) -> Vrc7AudioState {
        self.state
    }

    pub(crate) fn load_state(&mut self, state: Vrc7AudioState) {
        self.state = state;
        self.obs_step = u64::MAX;
        self.obs_partial = [0; 6];
        self.obs_held = [0; 6];
    }

    /// Side-effect-free centered output codes (`-256..=+255`) for all 6 VRC7 melody channels.
    ///
    /// Returns the exact held per-channel breakdown when tracked in lockstep
    /// during `Inspect`, or runs a pure stack-copy dry-run over one 18-step
    /// OPLL frame when peeked after `Play` or `load_state`.
    #[must_use]
    pub(crate) fn channel_outputs(&self) -> [i16; 6] {
        if self.state.sound_disable {
            return [0; 6];
        }
        if self.obs_step == self.state.resonator_step {
            let sum = self
                .obs_held
                .into_iter()
                .fold(0i16, i16::saturating_add)
                .clamp(-MAX_PARTIAL, MAX_PARTIAL);
            if sum.saturating_mul(VRC7_GAIN) == self.state.held_stem {
                return self.obs_held;
            }
        }
        let mut probe = self.state.opll;
        let mut channels = [0i16; 6];
        for _ in 0..STEPS {
            let src = probe.output_source();
            let mo = probe.clock();
            if let Some(OutputSource::Melody(ch)) = src
                && let Some(slot) = channels.get_mut(usize::from(ch))
            {
                *slot = if mo > 0 { mo - 1 } else { mo };
            }
        }
        channels
    }

    /// Advance one 4-master-clock VRC7 operator step at its scheduled tick (`Play` fast path).
    pub(crate) fn step(&mut self, timing: NesTimingProfile) {
        let _ = self.step_inner(timing);
    }

    /// Advance one 4-master-clock VRC7 operator step and record per-channel stems (`Inspect` only).
    pub(crate) fn step_observed(&mut self, timing: NesTimingProfile) {
        if self.obs_step != self.state.resonator_step {
            self.obs_partial = [0; 6];
            self.obs_held = [0; 6];
        }
        let src = self.state.opll.output_source();
        let mo = self.step_inner(timing);
        self.obs_step = self.state.resonator_step;
        if self.state.sound_disable {
            self.obs_partial = [0; 6];
            self.obs_held = [0; 6];
            return;
        }
        if let Some(OutputSource::Melody(ch)) = src
            && let Some(slot) = self.obs_partial.get_mut(usize::from(ch))
        {
            *slot = if mo > 0 { mo - 1 } else { mo };
        }
        if self.state.opll.step() == 0 {
            self.obs_held = self.obs_partial;
            self.obs_partial = [0; 6];
        }
    }

    fn step_inner(&mut self, timing: NesTimingProfile) -> i16 {
        let (p_step, q_step) = step_ratio(timing);
        let sum = u64::from(self.state.phase_rem) + p_step;
        self.state.floor_tick = self.state.floor_tick.saturating_add(sum / q_step);
        self.state.phase_rem = u32::try_from(sum % q_step).unwrap_or(0);
        self.state.resonator_step = self.state.resonator_step.saturating_add(1);

        self.state.write_busy_clocks = self.state.write_busy_clocks.saturating_sub(CLOCKS_PER_STEP);

        let mo = self.state.opll.clock();
        if self.state.sound_disable {
            self.state.opll.clear_tremolo();
            self.state.partial_sum = 0;
            self.state.held_stem = 0;
        } else {
            let centered = if mo > 0 { mo - 1 } else { mo };
            self.state.partial_sum = self.state.partial_sum.saturating_add(centered);
            if self.state.opll.step() == 0 {
                let sum = self.state.partial_sum.clamp(-MAX_PARTIAL, MAX_PARTIAL);
                self.state.partial_sum = 0;
                self.state.held_stem = sum.saturating_mul(VRC7_GAIN);
            }
        }
        mo
    }

    /// Commit a board-forwarded `$9010`, `$9030`, or `$E000` audio strobe at Phase 4.
    pub(crate) fn write_strobe(&mut self, strobe: AudioStrobe) {
        if let AudioStrobe::WriteReg { addr, value } = strobe {
            match addr {
                VRC7_AUDIO_CTRL_PORT => {
                    let disable = (value & SOUND_DISABLE_BIT) != 0;
                    self.state.sound_disable = disable;
                    if disable {
                        self.state.opll.apply_sound_reset();
                        self.state.write_busy_clocks = 0;
                        self.state.addr_latch = 0;
                        self.state.partial_sum = 0;
                        self.state.held_stem = 0;
                        self.obs_partial = [0; 6];
                        self.obs_held = [0; 6];
                    }
                }
                VRC7_AUDIO_ADDR_PORT => {
                    if !self.state.sound_disable && self.state.write_busy_clocks == 0 {
                        self.state.addr_latch = value;
                        self.state.opll.write_address(value);
                        self.state.write_busy_clocks = ADDR_BUSY_CLOCKS;
                    }
                }
                VRC7_AUDIO_DATA_PORT => {
                    if !self.state.sound_disable && self.state.write_busy_clocks == 0 {
                        self.state.opll.write_data(value);
                        self.state.write_busy_clocks = DATA_BUSY_CLOCKS;
                    }
                }
                _ => {}
            }
        }
    }
}
