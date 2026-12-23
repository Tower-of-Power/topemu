// SPDX-License-Identifier: MPL-2.0
//! Which part of the chip a processor address reaches (lib.rs address map).
//!
//! The chip decodes only part of the address, which creates the aliases. The
//! access windows of the frame sequence are applied by the caller.

/// What a processor access addresses.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Target {
    /// A register, by index 0..=63.
    Register(u8),
    /// The mode-select strobe through one of its high aliases on a read.
    /// The mode changes; what the read returns is U-4302.
    ModeStrobe,
    /// A byte of the character ROM, by offset.
    Grom(u16),
    /// A byte of the character RAM, by offset 0..=511.
    Gram(u16),
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "the value is masked to six bits"
)]
const fn register_index(address: u16) -> u8 {
    (address & 0x3f) as u8
}

/// The target of a read at `address`, if the chip answers it.
#[must_use]
pub const fn read(address: u16) -> Option<Target> {
    match address {
        0x0000..=0x007f => Some(Target::Register(register_index(address))),
        0x4021 | 0x8021 | 0xc021 => Some(Target::ModeStrobe),
        0x3000..=0x37ff => Some(Target::Grom(address & 0x07ff)),
        0x3800..=0x3fff => Some(Target::Gram(address & 0x01ff)),
        _ => None,
    }
}

/// The target of a write at `address`, if the chip takes it.
#[must_use]
pub const fn write(address: u16) -> Option<Target> {
    if address & 0x3fc0 == 0 {
        Some(Target::Register(register_index(address)))
    } else if address & 0x3800 == 0x3800 {
        Some(Target::Gram(address & 0x01ff))
    } else {
        None
    }
}
