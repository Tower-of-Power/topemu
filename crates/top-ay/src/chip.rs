// SPDX-License-Identifier: MPL-2.0
//! AY-3-8910, YM2149F, and Sunsoft 5B PSG digital engine and bus interface.

use top_state::StateError;

use crate::state::{AySnapshot, AyVariant, LFSR_SEED, TONE_PERIOD_ZERO_AY38914};
use crate::tables::{compute_outputs, reg_mask};

/// Gate-scaled digital channel levels and integer sum emitted by [`AyChip`].
///
/// Each channel ranges over `0..=32_767` (nominal logarithmic scale, U-1150).
/// `mix` is the exact integer sum `u32::from(a) + u32::from(b) + u32::from(c)` (`0..=98_301`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AyOutput {
    /// Channel A digital DAC level (`0..=32_767`).
    pub a: u16,
    /// Channel B digital DAC level (`0..=32_767`).
    pub b: u16,
    /// Channel C digital DAC level (`0..=32_767`).
    pub c: u16,
    /// Unweighted integer sum of channels A, B, and C (`0..=98_301`).
    pub mix: u32,
}

impl AyOutput {
    /// Builds an [`AyOutput`] from the three channel levels `[A, B, C]`.
    #[must_use]
    pub fn from_channels(channels: [u16; 3]) -> Self {
        let [a, b, c] = channels;
        Self {
            a,
            b,
            c,
            mix: u32::from(a) + u32::from(b) + u32::from(c),
        }
    }

    /// Returns the three channel levels as `[a, b, c]`.
    #[must_use]
    pub const fn channels(self) -> [u16; 3] {
        [self.a, self.b, self.c]
    }
}

/// Complete AY-3-8910 / YM2149F / Sunsoft 5B programmable sound generator.
///
/// Uses caller-fed clock stepping (`tick_clock` / `tick_m2`), pure integer
/// outputs, and atomic snapshot restoration without `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AyChip {
    variant: AyVariant,
    selector: u8,
    regs: [u8; 16],
    clock_div_phase: u8,
    prescaler: u8,
    tone_elapsed: [u16; 3],
    tone_bits: u8,
    noise_elapsed: u8,
    lfsr: u32,
    env_elapsed: u32,
    env_level: u8,
    env_rising: bool,
    env_holding: bool,
    held: [u16; 3],
}

impl AyChip {
    /// Constructs a deterministic cold-boot PSG for `variant`.
    ///
    /// Zeroes registers, selector, prescaler phases, elapsed counters, tone
    /// bits, and held outputs; seeds the 17-bit noise LFSR with `1`; and holds
    /// the envelope at `0` until an `R13` shape write.
    #[must_use]
    pub const fn cold(variant: AyVariant) -> Self {
        Self {
            variant,
            selector: 0,
            regs: [0; 16],
            clock_div_phase: 0,
            prescaler: 0,
            tone_elapsed: [0; 3],
            tone_bits: 0,
            noise_elapsed: 0,
            lfsr: LFSR_SEED,
            env_elapsed: 0,
            env_level: 0,
            env_rising: false,
            env_holding: true,
            held: [0; 3],
        }
    }

    /// Constructs a PSG from a validated [`AySnapshot`].
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if `snap` fails validation.
    pub fn from_snapshot(snap: &AySnapshot) -> Result<Self, StateError> {
        snap.validate()?;
        let variant = AyVariant::from_tag(snap.variant)?;
        Ok(Self {
            variant,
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
        })
    }

    /// Applies an asserted hardware chip reset (standalone `/RESET` or
    /// cartridge-local reset), preserving only the chip variant.
    pub fn reset_hardware(&mut self) {
        *self = Self::cold(self.variant);
    }

    /// Handles a console soft reset.
    ///
    /// Standalone AY-3-8910 and YM2149F chips reset immediately. The integrated
    /// Sunsoft 5B preserves all PSG state across console soft reset absent a
    /// cartridge-local reset event (U-1151).
    pub fn on_console_soft_reset(&mut self) {
        if !self.variant.is_sunsoft_5b() {
            self.reset_hardware();
        }
    }

    /// Latches the 8-bit register selector (`$C000–$DFFF` on Sunsoft 5B, or
    /// address-latch write on standalone chips).
    ///
    /// Retains all 8 bits, including nonzero upper nibbles that inhibit
    /// subsequent data-port writes.
    pub fn write_select(&mut self, value: u8) {
        self.selector = value;
    }

    /// Writes `value` to the currently selected register (`$E000–$FFFF` on
    /// Sunsoft 5B, or data-write bus cycle on standalone chips).
    ///
    /// Writes are ignored when `(selector & 0xf0) != 0` or when targeting
    /// absent registers (`R14`/`R15` on `Sunsoft5b`). Writing `R13` always
    /// resets elapsed envelope time, ends any hold, and starts from the
    /// selected attack endpoint.
    pub fn write_data(&mut self, value: u8) {
        if (self.selector & 0xf0) != 0 {
            return;
        }
        let reg = self.selector & 0x0f;
        let mask = reg_mask(self.variant, reg);
        if mask == 0 {
            return;
        }
        let masked = value & mask;
        self.regs[usize::from(reg)] = masked;
        if reg == 0x0d {
            let attack = (masked & 0x04) != 0;
            self.env_elapsed = 0;
            self.env_holding = false;
            self.env_rising = attack;
            self.env_level = if attack { 0 } else { self.variant.env_max() };
        }
        self.refresh_outputs();
    }

    /// Convenience helper that latches `reg` via [`Self::write_select`] and
    /// writes `value` via [`Self::write_data`].
    pub fn write_register(&mut self, reg: u8, value: u8) {
        self.write_select(reg);
        self.write_data(value);
    }

    /// Reads the currently selected register on standalone AY-3-8910 / YM2149F
    /// chips when `(selector & 0xf0) == 0`.
    ///
    /// Returns `None` on `Sunsoft5b` (the 5B PSG ports do not drive CPU reads)
    /// and when the latched selector has a nonzero upper nibble.
    #[must_use]
    pub fn read_data(&self) -> Option<u8> {
        if self.variant.is_sunsoft_5b() || (self.selector & 0xf0) != 0 {
            return None;
        }
        Some(self.regs[usize::from(self.selector)])
    }

    /// Reads the selected register as [`Self::read_data`] does, with the levels
    /// on the pins of the two I/O ports.
    ///
    /// A port whose `R7` direction bit is `0` is an input and reads `port_a` or
    /// `port_b`. A port set as output reads its register.
    #[must_use]
    pub fn read_data_with_ports(&self, port_a: u8, port_b: u8) -> Option<u8> {
        let stored = self.read_data()?;
        Some(match self.selector {
            0x0e if self.regs[7] & 0x40 == 0 => port_a,
            0x0f if self.regs[7] & 0x80 == 0 => port_b,
            _ => stored,
        })
    }

    /// Returns the chip and clock-strapping variant.
    #[must_use]
    pub const fn variant(&self) -> AyVariant {
        self.variant
    }

    /// Returns the full 8-bit latched register selector without side effects.
    #[must_use]
    pub const fn selector(&self) -> u8 {
        self.selector
    }

    /// Side-effect-free inspection of register `index` (`0..=15`).
    #[must_use]
    pub fn peek_register(&self, index: u8) -> Option<u8> {
        if index >= 16 {
            return None;
        }
        Some(self.regs[usize::from(index)])
    }

    /// Side-effect-free view of the masked 16-register file (`R0..=R15`).
    #[must_use]
    pub const fn registers(&self) -> &[u8; 16] {
        &self.regs
    }

    /// Returns the current held digital channel outputs and integer sum.
    #[must_use]
    pub fn output(&self) -> AyOutput {
        AyOutput::from_channels(self.held)
    }

    /// Returns the current 17-bit noise LFSR word (`1..=0x1_ffff`).
    #[must_use]
    pub const fn lfsr(&self) -> u32 {
        self.lfsr
    }

    /// Returns the current envelope code (`0..=15` on `Ay38910`, `0..=31` on `Ym2149f`/`Sunsoft5b`).
    #[must_use]
    pub const fn env_level(&self) -> u8 {
        self.env_level
    }

    /// Returns `true` while the envelope generator is held.
    #[must_use]
    pub const fn env_holding(&self) -> bool {
        self.env_holding
    }

    /// Returns the 3-bit tone square-wave state (`bit 0 = A`, `bit 1 = B`, `bit 2 = C`).
    #[must_use]
    pub const fn tone_bits(&self) -> u8 {
        self.tone_bits
    }

    /// Returns the effective tone period of channel `ch` (`0..=2`), applying
    /// the variant's zero-period rule (`4096` on `Ay38914`, `1` on other
    /// variants). Returns `None` for out-of-range channel indices.
    #[must_use]
    pub fn effective_tone_period(&self, ch: u8) -> Option<u16> {
        (ch < 3).then(|| self.tone_period(ch))
    }

    /// Returns the effective 5-bit noise period (`1..=31`).
    #[must_use]
    pub fn effective_noise_period(&self) -> u8 {
        self.noise_period()
    }

    /// Returns the raw 16-bit envelope period register (`R11 | (R12 << 8)`).
    #[must_use]
    pub fn envelope_period(&self) -> u16 {
        u16::from(self.regs[11]) | (u16::from(self.regs[12]) << 8)
    }

    /// Returns `true` while the envelope generator is rising.
    #[must_use]
    pub const fn env_rising(&self) -> bool {
        self.env_rising
    }

    /// Advances the chip by `cycles` external input clock cycles and returns
    /// the resulting held digital output.
    ///
    /// Honors the `/SEL` divide-by-2 pre-divider on `Ym2149f { sel_low: true }`
    /// and the permanent M2 divide-by-2 pre-divider on `Sunsoft5b`.
    pub fn tick_clock(&mut self, cycles: u64) -> AyOutput {
        let f_ticks = if self.variant.divides_input_by_two() {
            let phase = self.clock_div_phase;
            let odd = (cycles & 1) != 0;
            let carry = u64::from(phase == 1 && odd);
            self.clock_div_phase = u8::from((phase == 1) ^ odd);
            (cycles >> 1) + carry
        } else {
            cycles
        };

        let mut rem = f_ticks;
        let mut stepped = false;
        while rem > 0 {
            let to_next = 4 - (self.prescaler & 3);
            let step = u64::from(to_next);
            if rem < step {
                // `rem` is strictly in `1..=3` and stays within the current 4-tick bucket.
                self.prescaler += rem.to_le_bytes()[0];
                break;
            }
            rem -= step;
            self.prescaler = (self.prescaler + to_next) & 0x0f;
            self.on_quarter_prescaler_edge();
            stepped = true;
        }

        if stepped {
            self.refresh_outputs();
        }
        self.output()
    }

    /// Advances the chip by `cycles` CPU `M2` cycles and returns the resulting
    /// held digital output.
    ///
    /// On `Sunsoft5b`, `M2` is the chip's input clock (permanently divided by 2).
    pub fn tick_m2(&mut self, cycles: u64) -> AyOutput {
        self.tick_clock(cycles)
    }

    /// Captures the complete canonical state into an [`AySnapshot`].
    #[must_use]
    pub const fn snapshot(&self) -> AySnapshot {
        AySnapshot {
            variant: self.variant.to_tag(),
            selector: self.selector,
            regs: self.regs,
            clock_div_phase: self.clock_div_phase,
            prescaler: self.prescaler,
            tone_elapsed: self.tone_elapsed,
            tone_bits: self.tone_bits,
            noise_elapsed: self.noise_elapsed,
            lfsr: self.lfsr,
            env_elapsed: self.env_elapsed,
            env_level: self.env_level,
            env_rising: self.env_rising,
            env_holding: self.env_holding,
            held: self.held,
        }
    }

    /// Atomically validates `snap` against this chip's variant and hardware
    /// bounds before mutating any field of `self`.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] without mutating `self` if `snap`
    /// has a mismatched variant or any invalid register, phase, LFSR, envelope,
    /// or held-output value.
    pub fn restore(&mut self, snap: &AySnapshot) -> Result<(), StateError> {
        snap.validate_for(self.variant)?;
        self.selector = snap.selector;
        self.regs = snap.regs;
        self.clock_div_phase = snap.clock_div_phase;
        self.prescaler = snap.prescaler;
        self.tone_elapsed = snap.tone_elapsed;
        self.tone_bits = snap.tone_bits;
        self.noise_elapsed = snap.noise_elapsed;
        self.lfsr = snap.lfsr;
        self.env_elapsed = snap.env_elapsed;
        self.env_level = snap.env_level;
        self.env_rising = snap.env_rising;
        self.env_holding = snap.env_holding;
        self.held = snap.held;
        Ok(())
    }

    /// Returns a deterministic XXH64 digest of the chip's complete canonical state.
    #[must_use]
    pub fn digest(&self) -> u64 {
        self.snapshot().digest()
    }

    fn tone_period(&self, ch: u8) -> u16 {
        let base = usize::from(ch) * 2;
        let raw = u16::from(self.regs[base]) | (u16::from(self.regs[base + 1] & 0x0f) << 8);
        if raw == 0 && self.variant == AyVariant::Ay38914 {
            TONE_PERIOD_ZERO_AY38914
        } else {
            raw.max(1)
        }
    }

    fn noise_period(&self) -> u8 {
        (self.regs[6] & 0x1f).max(1)
    }

    fn env_target(&self) -> u32 {
        let raw = u32::from(self.regs[11]) | (u32::from(self.regs[12]) << 8);
        match self.variant {
            AyVariant::Ay38910 | AyVariant::Ay38914 | AyVariant::Ym2149f { sel_low: _ } => {
                if raw == 0 { 1 } else { raw * 2 }
            }
            AyVariant::Sunsoft5b => raw.max(1),
        }
    }

    fn on_quarter_prescaler_edge(&mut self) {
        let eighth_edge = self.prescaler.trailing_zeros() >= 3;
        let sixteenth_edge = self.prescaler == 0;

        if eighth_edge {
            for ch in 0u8..3 {
                let idx = usize::from(ch);
                let period = self.tone_period(ch);
                self.tone_elapsed[idx] += 1;
                if self.tone_elapsed[idx] >= period {
                    self.tone_elapsed[idx] = 0;
                    self.tone_bits ^= 1u8 << ch;
                }
            }
        }

        if sixteenth_edge {
            let period = self.noise_period();
            self.noise_elapsed += 1;
            if self.noise_elapsed >= period {
                self.noise_elapsed = 0;
                let feedback = (self.lfsr ^ (self.lfsr >> 3)) & 1;
                self.lfsr = (self.lfsr >> 1) | (feedback << 16);
            }
        }

        if self.variant.is_ym2149f() || eighth_edge {
            let target = self.env_target();
            self.env_elapsed += 1;
            if self.env_elapsed >= target {
                self.env_elapsed = 0;
                self.step_envelope();
            }
        }
    }

    fn step_envelope(&mut self) {
        if self.env_holding {
            return;
        }
        let max = self.variant.env_max();
        let at_end = if self.env_rising {
            if self.env_level < max {
                self.env_level += 1;
                false
            } else {
                true
            }
        } else if self.env_level > 0 {
            self.env_level -= 1;
            false
        } else {
            true
        };

        if !at_end {
            return;
        }

        let shape = self.regs[13];
        let continue_flag = (shape & 0x08) != 0;
        let alternate = (shape & 0x02) != 0;
        let hold = (shape & 0x01) != 0;

        if !continue_flag {
            self.env_level = 0;
            self.env_holding = true;
            return;
        }

        if hold {
            if alternate {
                self.env_level = if self.env_rising { 0 } else { max };
            }
            self.env_holding = true;
        } else if alternate {
            self.env_rising = !self.env_rising;
        } else {
            self.env_level = if self.env_rising { 0 } else { max };
        }
    }

    fn refresh_outputs(&mut self) {
        self.held = compute_outputs(
            self.variant,
            &self.regs,
            self.tone_bits,
            (self.lfsr & 1) != 0,
            self.env_level,
        );
    }
}
