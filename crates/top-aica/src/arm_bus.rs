// SPDX-License-Identifier: MPL-2.0
//! # Bus and clock of the sound processor
//!
//! ## Overview
//!
//! The ARM7DI of the chip shares the sound memory and the registers with the
//! main processor. This module decodes its addresses and picks the bytes of a
//! transfer. The registers are in [`crate::common`] and [`crate::slot`]; the
//! processor and the memory belong to the owner.
//!
//! ## Memory map
//!
//! | Address | Contents |
//! |---|---|
//! | `0000_0000..=007F_FFFF` | sound memory: 2 MiB repeated on Dreamcast, full 8 MiB on NAOMI |
//! | `0080_0000..=0080_7FFF` | registers |
//!
//! (official \[5] §4.2.2.1, confidence high; 8 MiB NAOMI population
//! single-source \[7]\[8])
//!
//! ## Behaviour and quirks
//!
//! 1. On Dreamcast the 2 MiB wave RAM repeats four times over `0000_0000..=007F_FFFF`;
//!    on NAOMI and NAOMI 2 the full 8 MiB is uniquely addressed without aliasing.
//!    The 16 MiB map repeats across the 32-bit address space. (inferred, U-5251;
//!    8 MiB NAOMI decode single-source \[7]\[8])
//! 2. The clock block at `0071_0000` of the main processor's map is out of the
//!    ARM's reach. (official \[5] §4.2.3, confidence high)
//! 3. A register occupies the low 16 bits of its 32-bit word; the rest reads
//!    zero. A byte store changes one byte of the register. (inferred, U-5253;
//!    the manual describes only the word accesses of the main processor)
//! 4. The audio block runs from 22.5792 MHz, 512 clocks for each output
//!    sample. (official \[5] §4.2.2, confidence high) That the processor has
//!    the same clock is not documented (U-5250), so its rate is a parameter.
//!
//! References are those of the crate header.

use crate::ARM_REGISTER_BASE;
use crate::geometry::WaveRamGeometry;

/// The two processors that reach the chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Side {
    /// The sound processor inside the chip.
    Arm,
    /// The main processor of the console, or DMA on its behalf.
    Main,
}

/// Bytes of the register window.
const REGISTER_LEN: u32 = 0x8000;
/// Address bits that select something (quirk 1).
const ADDRESS_MASK: u32 = 0x00FF_FFFF;

/// What an address of the sound processor selects.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArmTarget {
    /// Byte offset in the sound memory.
    Memory(u32),
    /// Byte offset in the register block.
    Register(u32),
    /// Nothing; reads give zero, which is provisional (U-5251).
    Open,
}

impl ArmTarget {
    /// Decodes an address of the sound processor using the Dreamcast 2 MiB
    /// wave RAM geometry. The low two bits stay in the offset.
    #[must_use]
    pub const fn of(address: u32) -> Self {
        Self::of_with(address, WaveRamGeometry::DREAMCAST)
    }

    /// Decodes an address of the sound processor for `geometry`.
    /// The low two bits stay in the offset.
    #[must_use]
    pub const fn of_with(address: u32, geometry: WaveRamGeometry) -> Self {
        let address = address & ADDRESS_MASK;
        if address < ARM_REGISTER_BASE {
            Self::Memory(geometry.wrap(address))
        } else if address - ARM_REGISTER_BASE < REGISTER_LEN {
            Self::Register(address - ARM_REGISTER_BASE)
        } else {
            Self::Open
        }
    }
}

/// The byte at `offset` of a register that holds `value`.
#[must_use]
pub const fn register_byte(value: u16, offset: u32) -> u8 {
    let bytes = value.to_le_bytes();
    match offset & 3 {
        0 => bytes[0],
        1 => bytes[1],
        _ => 0,
    }
}

/// The new value of a register that holds `old` after a byte store at
/// `offset`.
#[must_use]
pub const fn with_register_byte(old: u16, offset: u32, byte: u8) -> u16 {
    let [low, high] = old.to_le_bytes();
    match offset & 3 {
        0 => u16::from_le_bytes([byte, high]),
        1 => u16::from_le_bytes([low, byte]),
        _ => old,
    }
}

/// The rate of the sound processor, as clocks for each output sample.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArmClock {
    /// Processor clocks in one output sample.
    pub per_sample: u32,
}

impl ArmClock {
    /// The clock of the audio block (quirk 4).
    pub const AUDIO_BLOCK: Self = Self { per_sample: 512 };

    /// The clock at which output sample `sample` is due.
    #[must_use]
    pub const fn sample_due(self, sample: u64) -> u64 {
        sample * self.per_sample as u64
    }

    /// The number of the output sample that is current at `clock`.
    ///
    /// # Panics
    /// When the rate is zero.
    #[must_use]
    pub const fn sample_at(self, clock: u64) -> u64 {
        clock / self.per_sample as u64
    }
}
