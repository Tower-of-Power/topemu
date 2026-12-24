// SPDX-License-Identifier: MPL-2.0
//! Interrupt controller of the SCC68070.
//!
//! # Overview
//!
//! The chip has decoded interrupt pins instead of the MC68000's three
//! encoded priority lines, two latched inputs, and on-chip sources whose
//! level is programmable. Official \[1] §5.7, §5.11, §9.
//!
//! # Register map
//!
//! | Register | Bits 6–4 | Bits 2–0 | Bits 7 and 3 |
//! |---|---|---|---|
//! | `LIR` | level of `INT1` | level of `INT2` | write 1 to reset the pending latch of the field beside it; read 0 |
//! | `PICR1` | level of I²C | level of the timer | same |
//! | `PICR2` | level of UART receive | level of UART transmit | same |
//!
//! A level of 0 switches the source off. The DMA channels carry their level
//! in their own channel control register.
//!
//! # Behaviour and quirks
//!
//! 1. **External pins.** `IN2`, `IN4`, `IN5` and `NMI` (level 7), each with
//!    its own acknowledge output. The device supplies a vector or asks for
//!    the autovector (25–31). A request must be held until acknowledged.
//!    That the pins request levels 2, 4 and 5 is inferred from their names.
//! 2. **Latched inputs.** `INT1` and `INT2` latch on an edge: after the
//!    pending latch is reset the input must toggle again. They always use
//!    the on-chip vector.
//! 3. **On-chip vector.** `56 + level`, chosen by level and not by source.
//! 4. **Priority inside one level.** External pin, `INT1`, `INT2`, timer,
//!    UART receive, UART transmit, I²C, DMA 1, DMA 2. The position of I²C
//!    comes from the 1985 advance data \[2] (medium confidence).
//! 5. **Spurious interrupts.** Changing a level without writing the pending
//!    reset can cause a spurious interrupt. The exact condition is not
//!    documented ([U-4604]); this model raises none.
//!
//! # Known unknowns
//!
//! - [U-4604]: spurious interrupt on a level change.
//!
//! # References
//!
//! - \[1] Philips Semiconductors, *SCC68070 Product specification*, April
//!   1993, §5.7, §5.11, §9.
//! - \[2] Philips, *SCC68070* advance data, November 1985.
//!
//! [U-4604]: ../../../docs/unknowns/U-4604-cdi-scc68070-spurious-interrupt.md

use top_state::pod_struct;

/// Level fields and pending-reset bits shared by the three registers.
pub const LEVEL_HIGH: u8 = 0x70;
pub const LEVEL_LOW: u8 = 0x07;
pub const RESET_HIGH: u8 = 0x80;
pub const RESET_LOW: u8 = 0x08;

/// On-chip interrupt sources in priority order inside one level (quirk 4).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    Int1,
    Int2,
    Timer,
    UartReceive,
    UartTransmit,
    I2c,
    Dma1,
    Dma2,
}

impl Source {
    /// All sources, highest priority first.
    pub const ALL: [Self; 8] = [
        Self::Int1,
        Self::Int2,
        Self::Timer,
        Self::UartReceive,
        Self::UartTransmit,
        Self::I2c,
        Self::Dma1,
        Self::Dma2,
    ];

    /// Bit of this source in the pending mask.
    #[must_use]
    pub const fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// Registers and pending latches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Interrupts {
    lir: u8,
    picr1: u8,
    picr2: u8,
    /// One bit per [`Source`].
    pending: u8,
}

pod_struct!(Interrupts {
    1 => lir: u8,
    2 => picr1: u8,
    3 => picr2: u8,
    4 => pending: u8,
});

/// Which of the three priority registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PriorityRegister {
    Lir,
    Picr1,
    Picr2,
}

impl PriorityRegister {
    /// The sources in the high and the low level field.
    #[must_use]
    pub const fn sources(self) -> (Source, Source) {
        match self {
            Self::Lir => (Source::Int1, Source::Int2),
            Self::Picr1 => (Source::I2c, Source::Timer),
            Self::Picr2 => (Source::UartReceive, Source::UartTransmit),
        }
    }
}

impl Default for Interrupts {
    fn default() -> Self {
        Self::RESET
    }
}

impl Interrupts {
    /// Every source off and nothing pending.
    pub const RESET: Self = Self {
        lir: 0,
        picr1: 0,
        picr2: 0,
        pending: 0,
    };

    /// Reads a priority register: the reset bits read 0.
    #[must_use]
    pub const fn read(&self, register: PriorityRegister) -> u8 {
        let value = match register {
            PriorityRegister::Lir => self.lir,
            PriorityRegister::Picr1 => self.picr1,
            PriorityRegister::Picr2 => self.picr2,
        };
        value & (LEVEL_HIGH | LEVEL_LOW)
    }

    /// Writes a priority register: stores both levels and applies the
    /// pending resets.
    pub const fn write(&mut self, register: PriorityRegister, value: u8) {
        let (high, low) = register.sources();
        if value & RESET_HIGH != 0 {
            self.pending &= !high.bit();
        }
        if value & RESET_LOW != 0 {
            self.pending &= !low.bit();
        }
        let levels = value & (LEVEL_HIGH | LEVEL_LOW);
        match register {
            PriorityRegister::Lir => self.lir = levels,
            PriorityRegister::Picr1 => self.picr1 = levels,
            PriorityRegister::Picr2 => self.picr2 = levels,
        }
    }

    /// Latches a request from an on-chip source or a latched input edge.
    pub const fn request(&mut self, source: Source) {
        self.pending |= source.bit();
    }

    /// Withdraws a request whose cause was cleared at its origin.
    pub const fn withdraw(&mut self, source: Source) {
        self.pending &= !source.bit();
    }

    /// Programmed level of a source; the DMA levels come from the channel
    /// control registers.
    #[must_use]
    pub const fn level(&self, source: Source, dma_levels: [u8; 2]) -> u8 {
        match source {
            Source::Int1 => (self.lir & LEVEL_HIGH) >> 4,
            Source::Int2 => self.lir & LEVEL_LOW,
            Source::I2c => (self.picr1 & LEVEL_HIGH) >> 4,
            Source::Timer => self.picr1 & LEVEL_LOW,
            Source::UartReceive => (self.picr2 & LEVEL_HIGH) >> 4,
            Source::UartTransmit => self.picr2 & LEVEL_LOW,
            Source::Dma1 => dma_levels[0] & 7,
            Source::Dma2 => dma_levels[1] & 7,
        }
    }

    /// The pending on-chip request with the highest level, and inside that
    /// level the highest priority (quirk 4). `None` when nothing is pending
    /// at a level above 0.
    #[must_use]
    pub fn highest(&self, dma_levels: [u8; 2]) -> Option<(u8, Source)> {
        let mut best: Option<(u8, Source)> = None;
        for source in Source::ALL {
            if self.pending & source.bit() == 0 {
                continue;
            }
            let level = self.level(source, dma_levels);
            if level != 0 && best.is_none_or(|(top, _)| level > top) {
                best = Some((level, source));
            }
        }
        best
    }
}
