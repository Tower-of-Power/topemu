// SPDX-License-Identifier: MPL-2.0
//! Variant selection, canonical `Pod` scalar snapshot, validation, and digests.

use top_state::{Pod, StateError, Xxh64};

use crate::tables::{compute_outputs, reg_mask};

/// Snapshot wire tag for [`AyVariant::Ay38910`].
pub const VARIANT_AY38910: u8 = 0;
/// Snapshot wire tag for [`AyVariant::Ym2149f`] with `/SEL` high (direct clock).
pub const VARIANT_YM2149F_SEL_HIGH: u8 = 1;
/// Snapshot wire tag for [`AyVariant::Ym2149f`] with `/SEL` low (divide-by-2 clock).
pub const VARIANT_YM2149F_SEL_LOW: u8 = 2;
/// Snapshot wire tag for [`AyVariant::Sunsoft5b`] (fixed M2 divide-by-2, no GPIO).
pub const VARIANT_SUNSOFT_5B: u8 = 3;
/// Snapshot wire tag for [`AyVariant::Ay38914`].
pub const VARIANT_AY38914: u8 = 4;

pub(crate) const LFSR_SEED: u32 = 1;
pub(crate) const LFSR_MASK: u32 = 0x1_ffff;
pub(crate) const TONE_PERIOD_MAX: u16 = 0x0fff;
/// Period an AY-3-8914 tone counter runs when its register holds zero.
pub(crate) const TONE_PERIOD_ZERO_AY38914: u16 = 0x1000;
pub(crate) const NOISE_PERIOD_MAX: u8 = 0x1f;
pub(crate) const ENV_PERIOD_MAX_STANDALONE: u32 = 131_070;
pub(crate) const ENV_PERIOD_MAX_5B: u32 = 65_535;
pub(crate) const PRESCALER_PERIOD: u8 = 16;
pub(crate) const TONE_BITS_MASK: u8 = 0x07;

/// PSG silicon and clock-strapping variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AyVariant {
    /// General Instrument AY-3-8910 (direct clock, 16-step envelope/DAC, GPIO present).
    Ay38910,
    /// Yamaha YM2149F (32-step envelope/DAC, GPIO present, optional `/SEL` divide-by-2).
    Ym2149f {
        /// When `true`, `/SEL` is held low and divides the input clock by 2.
        sel_low: bool,
    },
    /// Sunsoft 5B integrated PSG (fixed M2 divide-by-2, 32-step envelope/DAC, no GPIO).
    Sunsoft5b,
    /// General Instrument AY-3-8914 (as the AY-3-8910, with 6-bit level registers and
    /// tone period zero counting 4096). Registers keep the AY-3-8910 numbers.
    Ay38914,
}

impl AyVariant {
    /// Encodes this variant into its canonical snapshot tag (`0..=4`).
    #[must_use]
    pub const fn to_tag(self) -> u8 {
        match self {
            Self::Ay38910 => VARIANT_AY38910,
            Self::Ym2149f { sel_low: false } => VARIANT_YM2149F_SEL_HIGH,
            Self::Ym2149f { sel_low: true } => VARIANT_YM2149F_SEL_LOW,
            Self::Sunsoft5b => VARIANT_SUNSOFT_5B,
            Self::Ay38914 => VARIANT_AY38914,
        }
    }

    /// Decodes a canonical snapshot variant tag (`0..=4`).
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] when `tag` is outside `0..=4`.
    pub const fn from_tag(tag: u8) -> Result<Self, StateError> {
        match tag {
            VARIANT_AY38910 => Ok(Self::Ay38910),
            VARIANT_YM2149F_SEL_HIGH => Ok(Self::Ym2149f { sel_low: false }),
            VARIANT_YM2149F_SEL_LOW => Ok(Self::Ym2149f { sel_low: true }),
            VARIANT_SUNSOFT_5B => Ok(Self::Sunsoft5b),
            VARIANT_AY38914 => Ok(Self::Ay38914),
            _ => Err(StateError::InvalidScalar),
        }
    }

    /// Returns `true` when the input clock passes through a divide-by-2 pre-divider.
    #[must_use]
    pub const fn divides_input_by_two(self) -> bool {
        matches!(self, Self::Ym2149f { sel_low: true } | Self::Sunsoft5b)
    }

    /// Returns the maximum envelope code (`15` for `Ay38910`/`Ay38914`, `31` for `Ym2149f`/`Sunsoft5b`).
    #[must_use]
    pub const fn env_max(self) -> u8 {
        match self {
            Self::Ay38910 | Self::Ay38914 => 15,
            Self::Ym2149f { sel_low: _ } | Self::Sunsoft5b => 31,
        }
    }

    /// Returns the maximum architectural envelope prescaled-tick target.
    #[must_use]
    pub(crate) const fn max_env_target(self) -> u32 {
        match self {
            Self::Ay38910 | Self::Ay38914 | Self::Ym2149f { sel_low: _ } => {
                ENV_PERIOD_MAX_STANDALONE
            }
            Self::Sunsoft5b => ENV_PERIOD_MAX_5B,
        }
    }

    /// Returns the longest tone period in prescaled ticks.
    #[must_use]
    pub(crate) const fn max_tone_period(self) -> u16 {
        match self {
            Self::Ay38914 => TONE_PERIOD_ZERO_AY38914,
            Self::Ay38910 | Self::Ym2149f { sel_low: _ } | Self::Sunsoft5b => TONE_PERIOD_MAX,
        }
    }

    /// Returns `true` for the Sunsoft 5B integrated PSG variant.
    #[must_use]
    pub const fn is_sunsoft_5b(self) -> bool {
        matches!(self, Self::Sunsoft5b)
    }

    /// Returns `true` for the standalone `Ym2149f` variant (either `/SEL` state).
    #[must_use]
    pub const fn is_ym2149f(self) -> bool {
        matches!(self, Self::Ym2149f { sel_low: _ })
    }
}

/// Canonical serializable scalar state for `top-ay` (`NEXP` v1 and standalone saves).
///
/// Intentionally omits `Default` (ADR-0007 C6). Construct cold snapshots via
/// [`AySnapshot::cold`] or capture live state with [`crate::AyChip::snapshot`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct AySnapshot {
    /// Encoded chip/clock variant tag (`0..=4`).
    #[id(1)]
    pub variant: u8,
    /// Full 8-bit latched register selector (retains upper nibble including invalid values).
    #[id(2)]
    pub selector: u8,
    /// Register file (`R0..=R15`), masked to variant-supported widths.
    #[id(3)]
    pub regs: [u8; 16],
    /// Input divide-by-2 phase residue (`0..=1` when divided; `0` otherwise).
    #[id(4)]
    pub clock_div_phase: u8,
    /// Internal `F`-clock prescaler residue (`0..=15`).
    #[id(5)]
    pub prescaler: u8,
    /// Elapsed `÷8` tone prescaled ticks for channels A, B, and C (`0..=4094`, `0..=4095` on `Ay38914`).
    #[id(6)]
    pub tone_elapsed: [u16; 3],
    /// Tone square-wave output bits (`bit 0 = A`, `bit 1 = B`, `bit 2 = C`; `0..=7`).
    #[id(7)]
    pub tone_bits: u8,
    /// Elapsed `÷16` noise prescaled ticks (`0..=30`).
    #[id(8)]
    pub noise_elapsed: u8,
    /// 17-bit noise LFSR state (`1..=0x1_ffff`; bit 0 is the noise output).
    #[id(9)]
    pub lfsr: u32,
    /// Elapsed envelope prescaled ticks (`< max_env_target`).
    #[id(10)]
    pub env_elapsed: u32,
    /// Current envelope DAC code (`0..=15` on `Ay38910`; `0..=31` on `Ym2149f`/`Sunsoft5b`).
    #[id(11)]
    pub env_level: u8,
    /// Envelope ramp direction (`true` = ascending, `false` = descending).
    #[id(12)]
    pub env_rising: bool,
    /// Envelope hold latch (`true` = held at `env_level` until an `R13` shape write).
    #[id(13)]
    pub env_holding: bool,
    /// Held gate-scaled digital channel outputs `[A, B, C]` (`0..=32_767`).
    #[id(14)]
    pub held: [u16; 3],
}

/// Alias matching `top-state` scalar naming conventions.
pub type AyScalars = AySnapshot;

impl AySnapshot {
    /// Builds the deterministic cold-boot snapshot for `variant`.
    #[must_use]
    pub const fn cold(variant: AyVariant) -> Self {
        Self {
            variant: variant.to_tag(),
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

    /// Validates all variant tags, register bit widths, prescaler residues,
    /// counter bounds, LFSR non-zero invariant, envelope shape consistency,
    /// and held channel outputs.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if any field violates hardware bounds.
    pub fn validate(&self) -> Result<(), StateError> {
        let variant = AyVariant::from_tag(self.variant)?;

        for reg in 0u8..16 {
            let mask = reg_mask(variant, reg);
            if (self.regs[usize::from(reg)] & !mask) != 0 {
                return Err(StateError::InvalidScalar);
            }
        }

        let max_div_phase = u8::from(variant.divides_input_by_two());
        if self.clock_div_phase > max_div_phase || self.prescaler >= PRESCALER_PERIOD {
            return Err(StateError::InvalidScalar);
        }

        if self
            .tone_elapsed
            .iter()
            .any(|&elapsed| elapsed >= variant.max_tone_period())
            || self.tone_bits > TONE_BITS_MASK
            || self.noise_elapsed >= NOISE_PERIOD_MAX
            || self.lfsr == 0
            || self.lfsr > LFSR_MASK
            || self.env_elapsed >= variant.max_env_target()
        {
            return Err(StateError::InvalidScalar);
        }

        if !validate_envelope_state(
            variant,
            self.regs[13],
            self.env_level,
            self.env_rising,
            self.env_holding,
        ) {
            return Err(StateError::InvalidScalar);
        }

        let expected_held = compute_outputs(
            variant,
            &self.regs,
            self.tone_bits,
            (self.lfsr & 1) != 0,
            self.env_level,
        );
        if self.held != expected_held {
            return Err(StateError::InvalidScalar);
        }

        Ok(())
    }

    /// Validates this snapshot and verifies that its variant matches `expected`.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if the variant mismatches or any
    /// scalar field is out of bounds.
    pub fn validate_for(&self, expected: AyVariant) -> Result<(), StateError> {
        if self.variant != expected.to_tag() {
            return Err(StateError::InvalidScalar);
        }
        self.validate()
    }

    /// Computes a deterministic XXH64 digest over the canonical `Pod` encoding.
    #[must_use]
    pub fn digest(&self) -> u64 {
        let mut hasher = Xxh64::new(0);
        self.put(&mut hasher);
        hasher.finish()
    }
}

fn validate_envelope_state(
    variant: AyVariant,
    shape: u8,
    env_level: u8,
    env_rising: bool,
    env_holding: bool,
) -> bool {
    let max = variant.env_max();
    if env_level > max {
        return false;
    }

    let continue_flag = (shape & 0x08) != 0;
    let attack = (shape & 0x04) != 0;
    let alternate = (shape & 0x02) != 0;
    let hold = (shape & 0x01) != 0;

    if !continue_flag {
        if env_rising != attack {
            return false;
        }
        return !env_holding || env_level == 0;
    }

    if hold {
        if env_rising != attack {
            return false;
        }
        if env_holding {
            let expected_level = if attack ^ alternate { max } else { 0 };
            return env_level == expected_level;
        }
        return true;
    }

    if env_holding {
        return false;
    }

    alternate || env_rising == attack
}
