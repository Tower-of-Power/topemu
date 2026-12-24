// SPDX-License-Identifier: MPL-2.0
//! The four parallel ports (crate header, quirk 18).
//!
//! `official` \[2] pp. 29, 30. A control register has two bits for each
//! pair of pins: input, input with pull-up, output, open-drain output.

/// The pins of a port that its control register makes outputs.
#[must_use]
pub const fn outputs(control: u8) -> u8 {
    let high = control & 0b1010_1010;
    high | (high >> 1)
}

/// The level of the pins when nothing outside drives them. An input
/// without a pull-up floats; it is high here (`inferred`).
#[must_use]
pub const fn level(latch: u8, control: u8) -> u8 {
    latch | !outputs(control)
}

/// What the data register reads: the latch for outputs, the pins for
/// inputs.
#[must_use]
pub const fn read(latch: u8, control: u8, pins: u8) -> u8 {
    let outputs = outputs(control);
    (latch & outputs) | (pins & !outputs)
}
