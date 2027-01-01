// SPDX-License-Identifier: MPL-2.0
//! PlayStation interrupt controller (`I_STAT`, `I_MASK`).
//!
//! # Used in
//!
//! - Every console model, inside the CPU package.
//! - The arcade boards around the same package, which wire devices of their
//!   own to the line of bit 10.
//!
//! # Overview
//!
//! Eleven request lines from the board's devices are latched into a status
//! register and gated by a mask register. The OR of the gated bits drives
//! the single external interrupt input of the CPU, which appears as bit 10
//! of its cause register \[1] (`doc (psx-spx)`).
//!
//! # Register / port map
//!
//! | Address | Name | Read | Write |
//! |---|---|---|---|
//! | `0x1f80_1070` | `I_STAT` | latched requests | a zero bit acknowledges; a one bit leaves the request |
//! | `0x1f80_1074` | `I_MASK` | mask | mask |
//!
//! | Bit | Source |
//! |---:|---|
//! | 0 | vertical blank |
//! | 1 | graphics |
//! | 2 | CD-ROM |
//! | 3 | DMA |
//! | 4, 5, 6 | timers 0, 1, 2 |
//! | 7 | controller and memory card |
//! | 8 | serial port |
//! | 9 | sound |
//! | 10 | light pen, also the expansion port |
//! | 11–15 | always zero |
//!
//! # Behaviour and quirks
//!
//! 1. A status bit is set by the rising edge of its source, not by its
//!    level: a source that stays active does not set the bit again after an
//!    acknowledge \[1].
//! 2. Writing `I_STAT` ANDs the register with the written value \[1].
//! 3. The mask does not stop a request from being latched; it only gates
//!    the CPU line \[1].
//! 4. An expansion device that holds the line of bit 10 low after an
//!    acknowledge raises no second request. It has to release the line first,
//!    which follows from quirk 1.
//! 5. The upper 16 bits read as bus garbage \[1]. [`InterruptController`]
//!    returns zero there; the board may add its open-bus value.
//!
//! # Known unknowns
//!
//! None in this module.
//!
//! # References
//!
//! 1. `psx-spx`, "Interrupts", <https://psx-spx.consoledev.net/interrupts/>.
//!    Community specification.

use top_state::pod_struct;

/// The bits of `I_STAT` and `I_MASK` that exist.
pub const SOURCE_MASK: u16 = 0x07ff;

/// An interrupt source; the discriminant is its bit number \[1].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Source {
    VBlank = 0,
    Gpu = 1,
    Cdrom = 2,
    Dma = 3,
    Timer0 = 4,
    Timer1 = 5,
    Timer2 = 6,
    Controller = 7,
    Serial = 8,
    Spu = 9,
    Lightpen = 10,
}

impl Source {
    /// The line that the expansion connector brings out. It is the one that
    /// a light pen uses (register table).
    pub const EXPANSION: Self = Self::Lightpen;

    /// Every source in bit order.
    pub const ALL: [Self; 11] = [
        Self::VBlank,
        Self::Gpu,
        Self::Cdrom,
        Self::Dma,
        Self::Timer0,
        Self::Timer1,
        Self::Timer2,
        Self::Controller,
        Self::Serial,
        Self::Spu,
        Self::Lightpen,
    ];

    /// The register bit of this source.
    #[must_use]
    pub const fn bit(self) -> u16 {
        1 << (self as u8)
    }
}

/// The two registers and the last level seen on each source line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InterruptController {
    stat: u16,
    mask: u16,
    lines: u16,
}

pod_struct!(InterruptController {
    1 => stat: u16 => 0..0x0800,
    2 => mask: u16 => 0..0x0800,
    3 => lines: u16 => 0..0x0800,
});

impl Default for InterruptController {
    fn default() -> Self {
        Self::new()
    }
}

impl InterruptController {
    /// The state with nothing requested and everything masked.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            stat: 0,
            mask: 0,
            lines: 0,
        }
    }

    /// Sets the level of a source line. A rising edge latches the request
    /// (quirk 1).
    pub fn set_line(&mut self, source: Source, level: bool) {
        let bit = source.bit();
        if level && self.lines & bit == 0 {
            self.stat |= bit;
        }
        if level {
            self.lines |= bit;
        } else {
            self.lines &= !bit;
        }
    }

    /// Latches a request from a source that only pulses its line.
    pub fn pulse(&mut self, source: Source) {
        self.stat |= source.bit();
    }

    /// Reads `I_STAT` (quirk 5).
    #[must_use]
    pub fn read_stat(&self) -> u32 {
        u32::from(self.stat)
    }

    /// Reads `I_MASK` (quirk 5).
    #[must_use]
    pub fn read_mask(&self) -> u32 {
        u32::from(self.mask)
    }

    /// Writes `I_STAT`: zero bits acknowledge (quirk 2).
    pub fn write_stat(&mut self, value: u32) {
        self.stat &= (value & u32::from(SOURCE_MASK)) as u16;
    }

    /// Writes `I_MASK`.
    pub fn write_mask(&mut self, value: u32) {
        self.mask = (value & u32::from(SOURCE_MASK)) as u16;
    }

    /// The level of the CPU's external interrupt input (quirk 3).
    #[must_use]
    pub const fn cpu_line(&self) -> bool {
        self.stat & self.mask != 0
    }
}
