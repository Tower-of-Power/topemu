// SPDX-License-Identifier: MPL-2.0
//! Sibling Sunsoft `5B` PSG expansion-audio unit wired into `top-core::nes`.
//!
//! # Overview
//!
//! Mapper 69 (`Fme7Board` in `top-cart`) decodes `$C000–$DFFF` register select
//! and `$E000–$FFFF` register data writes and emits [`AudioStrobe`](top_cart::nes::board::AudioStrobe)
//! events only when board capability enables expansion audio (`69.1`, UNIF
//! `SUNSOFT-5B`, or verified board evidence). Because `tools/arch_lint.py`
//! forbids chip-to-chip dependencies (`top-cart -> top-ay`), `top-core::nes`
//! owns this sibling [`AyChip`] (`AyVariant::Sunsoft5b`) instance per ADR-0029
//! §§1.1, 6.1 and `S-NES-EXP` §4.2.
//!
//! # Register / port map
//!
//! ```text
//! W  $C000–$DFFF  8-bit PSG register selector latch (nonzero upper nibble inhibits writes)
//! W  $E000–$FFFF  PSG data write to selected register $00–$0D (R14/R15 absent on 5B)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Clocking** (`S-NES-EXP` §4.2, `top-ay` §1). Advances one CPU `M2` cycle
//!    per `AudioStrobe::TickM2`, using `AyVariant::Sunsoft5b`'s fixed internal
//!    divide-by-2 pre-divider (tone toggle every `16P` M2, noise shift every
//!    `32P` M2, 32-step envelope advance every `16P` M2).
//! 2. **Logarithmic DAC scaling** (`S-NES-EXP` §7, `top-ay` §4, `U-1159`).
//!    `top-ay` emits three gate-scaled channel levels in `0..=32_767` with exact
//!    sum `mix` in `0..=98_301`. Rounding `(mix + 1) / 3` maps the unweighted
//!    3-channel sum monotonically onto signed Q15 `0..=32_767` with provisional
//!    positive relative polarity before `#749` `ExpansionAudioRouting` and the
//!    canonical 48 kHz box integrator + Q16 DC-blocking HPF.
//! 3. **Soft reset** (`U-1151`, `top-ay` §5). Preserves PSG register latches
//!    and generator phases across console warm reset absent a cartridge-local
//!    reset event.
//!
//! # Known unknowns
//!
//! - `U-1150` (`docs/unknowns/U-1150-nes-ay-low-level-dac-and-phase.md`)
//! - `U-1151` (`docs/unknowns/U-1151-nes-5b-decode-and-reset.md`)
//! - `U-1159` (`docs/unknowns/U-1159-nes-expansion-mixer-calibration.md`)
//!
//! # References
//!
//! 1. `crates/top-cart/src/nes/expansion.rs:278-299,483-536` (`S-NES-EXP` §§4, 7).
//! 2. `crates/top-ay/src/lib.rs:21-126` (`top-ay` specification).
//! 3. `docs/adr/0029-nes-family.md:38,287-304` (ADR-0029 sibling `top-ay` ownership & mixer).

#![deny(clippy::float_arithmetic)]

use top_ay::{AyChip, AyOutput, AySnapshot, AyVariant};
use top_cart::nes::fme7::Sunsoft5bState;
use top_state::StateError;

/// Scale the unweighted 3-channel Sunsoft `5B` digital sum (`0..=98_301`) to a
/// signed Q15 expansion-audio stem (`0..=32_767`, positive relative polarity
/// per `S-NES-EXP` §7 and `U-1159`).
#[must_use]
pub fn scale_sunsoft5b(output: AyOutput) -> i16 {
    i16::try_from((output.mix + 1) / 3).unwrap_or(i16::MAX)
}

/// Sibling Sunsoft `5B` PSG synthesizer driven by mapper 69 [`AudioStrobe`](top_cart::nes::board::AudioStrobe)s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sunsoft5bAudio {
    chip: AyChip,
}

impl Sunsoft5bAudio {
    /// Deterministic cold-boot Sunsoft `5B` PSG unit.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            chip: AyChip::cold(AyVariant::Sunsoft5b),
        }
    }

    /// Decode a `$C000–$FFFF` CPU register strobe forwarded by an audible `5B` board.
    pub fn write_reg(&mut self, addr: u16, value: u8) {
        match addr {
            0xc000..=0xdfff => self.chip.write_select(value),
            0xe000..=0xffff => self.chip.write_data(value),
            _ => {}
        }
    }

    /// Advance the `5B` PSG by one CPU `M2` cycle.
    pub fn tick_m2(&mut self) {
        let _ = self.chip.tick_m2(1);
    }

    /// Current signed Q15 mixed expansion-audio stem (`0..=32_767`).
    #[must_use]
    pub fn audio_sample(&self) -> i16 {
        scale_sunsoft5b(self.chip.output())
    }

    /// Current per-channel gate-scaled digital DAC levels and unweighted sum.
    #[must_use]
    pub fn output(&self) -> AyOutput {
        self.chip.output()
    }

    /// Side-effect-free view of the underlying `top-ay` PSG chip.
    #[must_use]
    pub const fn chip(&self) -> &AyChip {
        &self.chip
    }

    /// Handle console warm reset (Sunsoft `5B` retains PSG state per `U-1151`).
    pub fn on_console_soft_reset(&mut self) {
        self.chip.on_console_soft_reset();
    }

    /// Capture canonical `NESC` (v8+) Sunsoft `5B` scalar state.
    #[must_use]
    pub const fn save_state(&self) -> Sunsoft5bState {
        ay_to_sunsoft5b(self.chip.snapshot())
    }

    /// Validate a serialized `NESC` (v8+) Sunsoft `5B` snapshot before committing.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if the variant tag, register widths,
    /// prescaler phases, LFSR, envelope invariants, or held channel outputs fail
    /// `top-ay` validation.
    pub fn validate_state(state: &Sunsoft5bState) -> Result<(), StateError> {
        sunsoft5b_to_ay(state).validate_for(AyVariant::Sunsoft5b)
    }

    /// Atomically validate and restore a Sunsoft `5B` snapshot.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] without mutating `self` if `state`
    /// fails validation.
    pub fn load_state(&mut self, state: &Sunsoft5bState) -> Result<(), StateError> {
        self.chip.restore(&sunsoft5b_to_ay(state))
    }
}

const fn sunsoft5b_to_ay(state: &Sunsoft5bState) -> AySnapshot {
    AySnapshot {
        variant: state.variant,
        selector: state.selector,
        regs: state.regs,
        clock_div_phase: state.clock_div_phase,
        prescaler: state.prescaler,
        tone_elapsed: state.tone_elapsed,
        tone_bits: state.tone_bits,
        noise_elapsed: state.noise_elapsed,
        lfsr: state.lfsr,
        env_elapsed: state.env_elapsed,
        env_level: state.env_level,
        env_rising: state.env_rising,
        env_holding: state.env_holding,
        held: state.held,
    }
}

const fn ay_to_sunsoft5b(snap: AySnapshot) -> Sunsoft5bState {
    Sunsoft5bState {
        variant: snap.variant,
        selector: snap.selector,
        regs: snap.regs,
        clock_div_phase: snap.clock_div_phase,
        prescaler: snap.prescaler,
        tone_elapsed: snap.tone_elapsed,
        tone_bits: snap.tone_bits,
        noise_elapsed: snap.noise_elapsed,
        lfsr: snap.lfsr,
        env_elapsed: snap.env_elapsed,
        env_level: snap.env_level,
        env_rising: snap.env_rising,
        env_holding: snap.env_holding,
        held: snap.held,
    }
}
