// SPDX-License-Identifier: MPL-2.0
//! Interrupt control (crate header, quirks 3 and 4).
//!
//! The scheme is `official (family)` \[1]. The sources, their bits and
//! their vectors on the SM8521 are `single-source (MAME)` \[4].

use top_state::Pod;

/// Entries of the vector table at `1000h`.
pub const VECTORS: u8 = 16;
/// Maskable priority levels. Level 1 is the highest.
pub const MASKABLE_LEVELS: u8 = 14;

/// The interrupt sources of the SM8521, in priority order.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Source {
    Dma,
    Timer0,
    External,
    Uart,
    Lcd,
    Timer1,
    Clock,
    Port,
    Watchdog,
    IllegalInstruction,
}

impl Source {
    /// The maskable sources, highest priority first.
    pub const MASKABLE: [Self; 8] = [
        Self::Dma,
        Self::Timer0,
        Self::External,
        Self::Uart,
        Self::Lcd,
        Self::Timer1,
        Self::Clock,
        Self::Port,
    ];

    /// The entry of the vector table.
    #[must_use]
    pub const fn vector(self) -> u8 {
        match self {
            Self::Dma => 0,
            Self::Timer0 => 1,
            Self::External => 3,
            Self::Uart => 4,
            Self::Lcd => 7,
            Self::Timer1 => 9,
            Self::Clock => 11,
            Self::Port => 13,
            Self::Watchdog => 14,
            Self::IllegalInstruction => 15,
        }
    }

    /// The register (0 or 1) and the bit mask of a maskable source in
    /// the enable and request registers.
    ///
    /// Vectors 0..7 are bits 7..0 of register 0. Vectors 8..13 are bits
    /// 7..2 of register 1.
    #[must_use]
    pub const fn request_bit(self) -> Option<(usize, u8)> {
        let vector = self.vector();
        if vector >= MASKABLE_LEVELS {
            return None;
        }
        Some(((vector >> 3) as usize, 0x80 >> (vector & 7)))
    }
}

/// How many priority levels the PS0 interrupt mask lets through.
///
/// The data book's table gives codes `001` to `101` as 14, 12, 10, 8 and
/// 6 levels. It prints the last two rows with the same code; `110` = 4
/// and `111` = 2 agree with the reference. The row for `000` is blank in
/// the copy read; the reference lets every level through \[4].
#[must_use]
pub const fn recognised_levels(mask: u8) -> u8 {
    match mask & 7 {
        0 => MASKABLE_LEVELS,
        code => 16 - 2 * code,
    }
}

/// The enable registers IE0 and IE1 and the request registers IF0 and
/// IF1. All are zero here after reset; two undefined bits of IF1 read as
/// ones on the family parts.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Pod)]
pub struct InterruptControl {
    #[id(1)]
    pub enable: [u8; 2],
    #[id(2)]
    pub request: [u8; 2],
}

impl InterruptControl {
    /// Set the request bit of a maskable source.
    pub fn raise(&mut self, source: Source) {
        if let Some((register, mask)) = source.request_bit() {
            self.request[register] |= mask;
        }
    }

    /// Clear the request bit of a maskable source.
    pub fn acknowledge(&mut self, source: Source) {
        if let Some((register, mask)) = source.request_bit() {
            self.request[register] &= !mask;
        }
    }

    /// Whether an enabled request is pending in either register. The
    /// PS0 mask and the master enable do not count here.
    #[must_use]
    pub const fn pending(self) -> bool {
        (self.enable[0] & self.request[0]) | (self.enable[1] & self.request[1]) != 0
    }

    /// The source the core accepts now, if any: enabled, requested, at a
    /// level the PS0 mask lets through, with PS1 bit 0 set.
    #[must_use]
    pub fn accepted(self, ps0: u8, ps1: u8) -> Option<Source> {
        if ps1 & 1 == 0 {
            return None;
        }
        let levels = recognised_levels(ps0);
        Source::MASKABLE.into_iter().find(|source| {
            source.vector() < levels
                && source.request_bit().is_some_and(|(register, mask)| {
                    self.enable[register] & self.request[register] & mask != 0
                })
        })
    }
}
