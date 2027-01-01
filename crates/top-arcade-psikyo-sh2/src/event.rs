// SPDX-License-Identifier: MPL-2.0
//! Owners of events and pins, and the trace.
//!
//! # Behaviour and quirks
//! 1. `Owner` lists who acts at one tick, in order. A source can only
//!    change its own pin. The CPU sees the pins after every source of the
//!    tick has settled (model, U-6501 to U-6504).
//! 2. Level 12 belongs to the YMF278B and level 4 to the video chip. The
//!    higher pending level drives the pins and a release shows the other
//!    one. The CPU alone decides what it accepts. Single-source \[1].
//! 3. The trace never changes the board. Two runs with and without a
//!    listener reach the same state.
//!
//! # References
//! - \[1] `docs/research/psikyo-sh2/README.md` §1, raster and interrupts.
//! - `docs/research/psikyo-sh2/plan.md` §3, tie order.

use top_bus::{CycleKind, Size};
use top_state::pod_struct;

/// Who acts at a tick. The order of the variants is the order of the ties.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum Owner {
    /// A beat already granted reaches its strobe, once.
    Grant = 0,
    /// A programming cycle of the EEPROM ends.
    Serial = 1,
    /// Timers, loads and samples of the YMF278B.
    Sound = 2,
    /// A line starts, or vertical blank.
    Display = 3,
    /// Interrupt and reset levels are computed from their sources.
    Pins = 4,
    /// The DMAC of the CPU asks for the bus.
    Dma = 5,
    Cpu = 6,
}

impl Owner {
    pub const ORDER: [Self; 7] = [
        Self::Grant,
        Self::Serial,
        Self::Sound,
        Self::Display,
        Self::Pins,
        Self::Dma,
        Self::Cpu,
    ];
}

/// An external interrupt source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Irq {
    VerticalBlank,
    Sound,
}

impl Irq {
    #[must_use]
    pub const fn owner(self) -> Owner {
        match self {
            Self::VerticalBlank => Owner::Display,
            Self::Sound => Owner::Sound,
        }
    }

    #[must_use]
    pub const fn level(self) -> u8 {
        match self {
            Self::VerticalBlank => 4,
            Self::Sound => 12,
        }
    }

    const fn bit(self) -> u8 {
        match self {
            Self::VerticalBlank => 1,
            Self::Sound => 2,
        }
    }
}

/// Sources that hold their request. Nothing here knows the CPU mask.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Pending {
    sources: u8,
}

pod_struct!(Pending { 1 => sources: u8 => 0..4 });

impl Pending {
    pub const NONE: Self = Self { sources: 0 };

    #[must_use]
    pub const fn with(self, source: Irq, asserted: bool) -> Self {
        let sources = if asserted {
            self.sources | source.bit()
        } else {
            self.sources & !source.bit()
        };
        Self { sources }
    }

    #[must_use]
    pub const fn has(self, source: Irq) -> bool {
        self.sources & source.bit() != 0
    }

    /// Level on the interrupt pins, 0 when no source asks.
    #[must_use]
    pub const fn level(self) -> u8 {
        if self.has(Irq::Sound) {
            Irq::Sound.level()
        } else if self.has(Irq::VerticalBlank) {
            Irq::VerticalBlank.level()
        } else {
            0
        }
    }
}

/// One observed event, reported with its tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// A beat crossed the external pins. Master 0 is the CPU, 1 the DMAC.
    Strobe {
        master: u8,
        kind: CycleKind,
        address: u32,
        size: Size,
        data: u32,
    },
    /// An EEPROM programming cycle reached the cells.
    SerialCommit,
    /// A visible row starts.
    Row(u16),
    /// Entry to vertical blank.
    VerticalBlank,
    /// The level on the interrupt pins changed.
    Level(u8),
}

impl Event {
    #[must_use]
    pub const fn owner(self) -> Owner {
        match self {
            Self::Strobe { .. } => Owner::Grant,
            Self::SerialCommit => Owner::Serial,
            Self::Row(_) | Self::VerticalBlank => Owner::Display,
            Self::Level(_) => Owner::Pins,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ties_follow_the_declared_order() {
        assert!(Owner::ORDER.is_sorted());
        for source in [Irq::VerticalBlank, Irq::Sound] {
            assert!(Owner::Grant < source.owner());
            assert!(source.owner() < Owner::Pins);
        }
        assert!(Owner::Pins < Owner::Dma);
        assert!(Owner::Dma < Owner::Cpu);
        assert!(Event::VerticalBlank.owner() < Event::Level(4).owner());
    }

    #[test]
    fn a_release_shows_the_source_that_still_waits() {
        let both = Pending::NONE
            .with(Irq::VerticalBlank, true)
            .with(Irq::Sound, true);
        assert_eq!(both.level(), 12);
        assert_eq!(both.with(Irq::Sound, false).level(), 4);
        assert_eq!(both.with(Irq::VerticalBlank, false).level(), 12);
        assert_eq!(
            both.with(Irq::Sound, false).with(Irq::VerticalBlank, false),
            Pending::NONE
        );
        assert_eq!(Pending::NONE.level(), 0);
    }
}
