// SPDX-License-Identifier: MPL-2.0
//! Coupled Ricoh resistor-ladder DACs (S-NES-APU §8, ADR-0029 §5.2).

use top_bus::av::SourceId;

/// Canonical AV source for the native NES APU.
pub const NES_APU_SOURCE: SourceId = SourceId::NesApu;

/// Exact rounded Q15 output for the sum of the two pulse DAC codes.
pub const PULSE_LUT: [u16; 31] = [
    0, 382, 754, 1118, 1474, 1821, 2160, 2491, 2815, 3132, 3442, 3745, 4042, 4332, 4616, 4895,
    5167, 5434, 5696, 5953, 6204, 6450, 6692, 6929, 7162, 7390, 7614, 7834, 8050, 8262, 8470,
];

/// Native digital channel levels before the two non-linear DACs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApuStems {
    /// Pulse 1 DAC code (0–15).
    pub pulse1: u8,
    /// Pulse 2 DAC code (0–15).
    pub pulse2: u8,
    /// Triangle DAC code (0–15).
    pub triangle: u8,
    /// Noise DAC code (0–15).
    pub noise: u8,
    /// DMC DAC code (0–127).
    pub dmc: u8,
}

pub(crate) fn tnd(stems: ApuStems) -> u16 {
    let n = 277_111_758 * u64::from(stems.triangle.min(15))
        + 186_242_826 * u64::from(stems.noise.min(15))
        + 100_706_707 * u64::from(stems.dmc.min(127));
    let denominator = 227_979_843_306_600 + 10_000 * n;
    u16::try_from((523_583_893 * n + denominator / 2) / denominator).unwrap_or(u16::MAX)
}

/// Mix both native DAC pins and an optional board-scaled, signed Q15 input.
/// The board supplies zero when its cartridge audio return is disconnected.
#[must_use]
pub fn mix(stems: ApuStems, expansion: i16) -> i32 {
    let pulse = usize::from(stems.pulse1.min(15) + stems.pulse2.min(15));
    i32::from(PULSE_LUT[pulse]) + i32::from(tnd(stems)) + i32::from(expansion)
}
