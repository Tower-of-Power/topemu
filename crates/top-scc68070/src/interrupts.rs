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
//! 5. **Pending latch.** A source latches its request when its event happens.
//!    Writing the pending reset clears the latch and leaves the device's
//!    status alone (official \[1] Tables 45 and 47), so a flag that is still
//!    set does not latch again by itself (inferred, as in \[3]). The
//!    acknowledge cycle clears the latch too \[3] (medium). A serial request
//!    is withdrawn when its cause is served at the device (reading or writing
//!    the data register) \[3]. A DMA channel has no latch to reset: it
//!    requests until its operation-complete flag is cleared.
//! 6. **Spurious interrupts.** Changing a level without writing the pending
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
//! - \[3] MAME at commit `6d6de13e5f388ada44a7a1aa39e3ea1d6876563a`,
//!   `src/devices/machine/scc68070.cpp:547-581` (acknowledge), `:719-840`
//!   (pending resets).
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

/// The pins that request while they are held (quirk 1).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pin {
    In2,
    In4,
    In5,
    Nmi,
}

impl Pin {
    pub const ALL: [Self; 4] = [Self::In2, Self::In4, Self::In5, Self::Nmi];

    /// Interrupt level the pin asks for.
    #[must_use]
    pub const fn level(self) -> u8 {
        match self {
            Self::In2 => 2,
            Self::In4 => 4,
            Self::In5 => 5,
            Self::Nmi => 7,
        }
    }

    const fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// Who asks for an interrupt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Origin {
    /// The device behind the pin answers the acknowledge cycle with a vector
    /// or asks for the autovector.
    Pin(Pin),
    /// The chip supplies vector `56 + level`.
    OnChip(Source),
}

/// Registers and pending latches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Interrupts {
    lir: u8,
    picr1: u8,
    picr2: u8,
    /// One bit per [`Source`].
    pending: u8,
    /// Device conditions seen last, one bit per [`Source`].
    conditions: u8,
    /// Pins held active, one bit per [`Pin`].
    pins: u8,
}

pod_struct!(Interrupts {
    1 => lir: u8,
    2 => picr1: u8,
    3 => picr2: u8,
    4 => pending: u8,
    5 => conditions: u8,
    6 => pins: u8,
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
        conditions: 0,
        pins: 0,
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

    /// Follows a device condition: the request latches when it becomes true
    /// and is withdrawn when it becomes false (quirk 5).
    pub const fn follow(&mut self, source: Source, condition: bool) {
        let bit = source.bit();
        if condition == (self.conditions & bit != 0) {
            return;
        }
        self.conditions ^= bit;
        if condition {
            self.request(source);
        } else {
            self.withdraw(source);
        }
    }

    /// `INT1` or `INT2` has this state now. The request latches on the edge
    /// into the active state only and stays when the input goes away
    /// (quirk 2).
    pub const fn latched_input(&mut self, source: Source, active: bool) {
        let bit = source.bit();
        if active && self.conditions & bit == 0 {
            self.request(source);
        }
        if active {
            self.conditions |= bit;
        } else {
            self.conditions &= !bit;
        }
    }

    /// An external pin has this state now.
    pub const fn set_pin(&mut self, pin: Pin, active: bool) {
        if active {
            self.pins |= pin.bit();
        } else {
            self.pins &= !pin.bit();
        }
    }

    /// The request with the highest level over the whole chip. A pin wins
    /// inside its level (quirk 4).
    #[must_use]
    pub fn request_for(&self, dma_levels: [u8; 2]) -> Option<(u8, Origin)> {
        let on_chip = self.highest(dma_levels);
        let floor = on_chip.map_or(0, |(level, _)| level);
        Pin::ALL
            .into_iter()
            .rev()
            .find(|pin| self.pins & pin.bit() != 0 && pin.level() >= floor)
            .map(|pin| (pin.level(), Origin::Pin(pin)))
            .or_else(|| on_chip.map(|(level, source)| (level, Origin::OnChip(source))))
    }

    /// Who answers an acknowledge cycle for `level`, `None` when the request
    /// has gone. A pin wins inside its level (quirk 4).
    #[must_use]
    pub fn origin_at(&self, level: u8, dma_levels: [u8; 2]) -> Option<Origin> {
        let pin = Pin::ALL
            .into_iter()
            .find(|pin| self.pins & pin.bit() != 0 && pin.level() == level);
        let pending = |source: &Source| {
            self.pending & source.bit() != 0 && self.level(*source, dma_levels) == level
        };
        pin.map(Origin::Pin)
            .or_else(|| Source::ALL.into_iter().find(pending).map(Origin::OnChip))
            .filter(|_| level != 0)
    }

    /// The processor acknowledged `source` (quirk 5).
    pub const fn acknowledge(&mut self, source: Source) {
        if !matches!(source, Source::Dma1 | Source::Dma2) {
            self.withdraw(source);
        }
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
