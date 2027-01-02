// SPDX-License-Identifier: MPL-2.0
//! Colour PROMs and bit planes, as all boards of the family use them.
//!
//! Resistors of 1000, 470 and 220 Ω give a gun three bits, and 470 and 220 Ω
//! two bits. The sprite colours have another 470 Ω to ground on each gun. The
//! levels are relative to full scale without that load. Single-source, MAME
//! `f34f02505e32c1993c6a782b6814232cbfc74e36`, `src/mame/irem/m52.cpp:163-283`
//! and `m58.cpp:92-186`.

/// Output of one gun for the set bits of `value`. The weights are in units of
/// 1/256.
fn gun(value: u8, weights: &[u32]) -> u8 {
    let sum: u32 = (0..)
        .zip(weights)
        .map(|(bit, weight)| u32::from((value >> bit) & 1) * weight)
        .sum();
    ((sum + 128) >> 8).to_le_bytes()[0]
}

const THREE: [u32; 3] = [8_508, 18_101, 38_671];
const TWO: [u32; 2] = [20_814, 44_466];

/// Red in the low three bits, then green, then two bits of blue.
pub(crate) fn colour_bgr(prom: u8) -> [u8; 3] {
    [
        gun(prom, &THREE),
        gun(prom >> 3, &THREE),
        gun(prom >> 6, &TWO),
    ]
}

/// Blue in the low three bits, then green, then two bits of red.
pub(crate) fn colour_rgb(prom: u8) -> [u8; 3] {
    let [blue, green, red] = colour_bgr(prom);
    [red, green, blue]
}

/// The order of [`colour_rgb`] with the load to ground.
pub(crate) fn sprite_colour(prom: u8) -> [u8; 3] {
    const THREE: [u32; 3] = [6_661, 14_172, 30_276];
    const TWO: [u32; 2] = [15_782, 33_716];
    [
        gun(prom >> 6, &TWO),
        gun(prom >> 3, &THREE),
        gun(prom, &THREE),
    ]
}

/// A pixel from its planes, the high plane first. Column 0 is bit 7.
pub(crate) fn pixel<const PLANES: usize>(planes: [u8; PLANES], column: usize) -> u8 {
    let shift = 7 - column;
    planes
        .into_iter()
        .fold(0, |ink, plane| ink << 1 | ((plane >> shift) & 1))
}
