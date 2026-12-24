// SPDX-License-Identifier: MPL-2.0
//! Nominal integer DAC tables, register masks, and mixer gate evaluation.

use crate::state::AyVariant;

/// AY-3-8910 16-level nominal logarithmic DAC table (`0..=32_767`, ~3 dB/step, U-1150).
pub const AY_DAC_TABLE: [u16; 16] = [
    0, 260, 368, 519, 734, 1_036, 1_464, 2_067, 2_920, 4_125, 5_827, 8_231, 11_626, 16_422, 23_197,
    32_767,
];

/// YM2149F and Sunsoft 5B 32-level nominal logarithmic DAC table (`0..=32_767`, ~1.5 dB/step, U-1150).
///
/// Envelope levels `0` and `1` both map to silence (`0`). A nonzero fixed volume
/// nibble `n` (`1..=15`) indexes `2 * n + 1`, while fixed `0` maps to `0`.
pub const YM_DAC_TABLE: [u16; 32] = [
    0, 0, 219, 260, 309, 368, 437, 519, 617, 734, 872, 1_036, 1_232, 1_464, 1_740, 2_067, 2_457,
    2_920, 3_471, 4_125, 4_903, 5_827, 6_925, 8_231, 9_782, 11_626, 13_818, 16_422, 19_518, 23_197,
    27_570, 32_767,
];

const STANDALONE_REG_MASKS: [u8; 16] = [
    0xff, 0x0f, 0xff, 0x0f, 0xff, 0x0f, 0x1f, 0xff, 0x1f, 0x1f, 0x1f, 0xff, 0xff, 0x0f, 0xff, 0xff,
];

const AY38914_REG_MASKS: [u8; 16] = [
    0xff, 0x0f, 0xff, 0x0f, 0xff, 0x0f, 0x1f, 0xff, 0x3f, 0x3f, 0x3f, 0xff, 0xff, 0x0f, 0xff, 0xff,
];

const SUNSOFT_5B_REG_MASKS: [u8; 16] = [
    0xff, 0x0f, 0xff, 0x0f, 0xff, 0x0f, 0x1f, 0x3f, 0x1f, 0x1f, 0x1f, 0xff, 0xff, 0x0f, 0x00, 0x00,
];

/// Returns the writable/retained bit mask for register `reg` (`0..=15`) on `variant`.
///
/// Returns `0` for out-of-range indices (`>= 16`) and for absent registers
/// (`R14`/`R15` on `Sunsoft5b`).
#[must_use]
pub fn reg_mask(variant: AyVariant, reg: u8) -> u8 {
    if reg >= 16 {
        return 0;
    }
    let idx = usize::from(reg);
    match variant {
        AyVariant::Sunsoft5b => SUNSOFT_5B_REG_MASKS[idx],
        AyVariant::Ay38914 => AY38914_REG_MASKS[idx],
        AyVariant::Ay38910 | AyVariant::Ym2149f { sel_low: _ } => STANDALONE_REG_MASKS[idx],
    }
}

/// Evaluates the digital DAC output (`0..=32_767`) for one channel.
///
/// A closed gate selects DAC zero. Otherwise bit 4 of `vol_reg` selects the
/// envelope code (`env_level`) over the 4-bit fixed level (`vol_reg & 0x0f`).
/// On `Ay38914` bits 5:4 select the fixed level (`0`) or the envelope code
/// shifted right by two, one or zero places (`1`, `2`, `3`; U-4303).
#[must_use]
pub fn channel_dac(variant: AyVariant, vol_reg: u8, env_level: u8, gate_open: bool) -> u16 {
    if !gate_open {
        return 0;
    }
    let use_env = (vol_reg & 0x10) != 0;
    let fixed = vol_reg & 0x0f;
    match variant {
        AyVariant::Ay38910 => {
            let idx = if use_env { env_level & 0x0f } else { fixed };
            AY_DAC_TABLE[usize::from(idx)]
        }
        AyVariant::Ay38914 => {
            let idx = match (vol_reg >> 4) & 3 {
                0 => fixed,
                select => (env_level & 0x0f) >> (3 - select),
            };
            AY_DAC_TABLE[usize::from(idx)]
        }
        AyVariant::Ym2149f { sel_low: _ } | AyVariant::Sunsoft5b => {
            let idx = if use_env {
                env_level & 0x1f
            } else if fixed == 0 {
                0
            } else {
                fixed * 2 + 1
            };
            YM_DAC_TABLE[usize::from(idx)]
        }
    }
}

/// Computes the three gate-scaled digital channel levels `[A, B, C]`.
#[must_use]
pub(crate) fn compute_outputs(
    variant: AyVariant,
    regs: &[u8; 16],
    tone_bits: u8,
    noise_out: bool,
    env_level: u8,
) -> [u16; 3] {
    let mixer = regs[7];
    let mut out = [0u16; 3];
    for ch in 0u8..3 {
        let tone_out = ((tone_bits >> ch) & 1) != 0;
        let tone_disabled = ((mixer >> ch) & 1) != 0;
        let noise_disabled = ((mixer >> (ch + 3)) & 1) != 0;
        let gate_open = (tone_out || tone_disabled) && (noise_out || noise_disabled);
        let idx = usize::from(ch);
        out[idx] = channel_dac(variant, regs[8 + idx], env_level, gate_open);
    }
    out
}
