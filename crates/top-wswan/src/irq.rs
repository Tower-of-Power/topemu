// SPDX-License-Identifier: MPL-2.0
//! Interrupt controller. See crate header quirks 2 and 3 (\[5]\[17]).

use top_state::Pod;

/// The eight sources. The discriminant is the bit number in ports `0xB2`,
/// `0xB4` and `0xB6` and the offset added to the vector base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Source {
    SerialSend = 0,
    Key = 1,
    Cartridge = 2,
    SerialReceive = 3,
    LineMatch = 4,
    VblankTimer = 5,
    Vblank = 6,
    HblankTimer = 7,
}

/// How a source requests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One request when the condition becomes true.
    Edge,
    /// Requests for as long as the condition holds.
    Level,
}

impl Source {
    /// Bit mask of the source.
    #[must_use]
    pub const fn mask(self) -> u8 {
        1 << (self as u8)
    }

    /// Edge or level \[5]\[17]. The page states the kind for sources 0, 1, 2
    /// and 4; the others follow the test documentation (`test-measured`):
    /// timers, vertical blank, line match and key are edge latched, serial
    /// and cartridge follow their line.
    #[must_use]
    pub const fn kind(self) -> Kind {
        match self {
            Self::SerialSend | Self::Cartridge | Self::SerialReceive => Kind::Level,
            Self::Key | Self::LineMatch | Self::VblankTimer | Self::Vblank | Self::HblankTimer => {
                Kind::Edge
            }
        }
    }
}

/// Mask of the level sources.
pub const LEVEL_MASK: u8 =
    Source::SerialSend.mask() | Source::Cartridge.mask() | Source::SerialReceive.mask();

/// Controller state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Controller {
    /// Vector base, bits 7..3 of the value written to port `0xB0`.
    #[id(1)]
    base: u8,
    /// Port `0xB2`.
    #[id(2)]
    enable: u8,
    /// Port `0xB4`.
    #[id(3)]
    pending: u8,
    /// Current state of the level lines.
    #[id(4)]
    levels: u8,
}

impl Default for Controller {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Controller {
    /// Nothing enabled, pending or asserted.
    pub const POWER_ON: Self = Self {
        base: 0,
        enable: 0,
        pending: 0,
        levels: 0,
    };

    /// Reports an edge. A disabled source does not latch (quirk 2).
    pub fn raise(&mut self, source: Source) {
        self.pending |= source.mask() & self.enable;
    }

    /// Sets the line of a level source. An asserted, enabled line latches at
    /// once.
    pub fn set_level(&mut self, source: Source, asserted: bool) {
        if asserted {
            self.levels |= source.mask();
        } else {
            self.levels &= !source.mask();
        }
        self.latch_levels();
    }

    fn latch_levels(&mut self) {
        self.pending |= self.levels & self.enable & LEVEL_MASK;
    }

    /// Write to port `0xB0`: bits 2..0 are not stored.
    pub fn write_base(&mut self, value: u8) {
        self.base = value & 0xF8;
    }

    /// Read of port `0xB0`: the base with the number of the highest pending
    /// source in bits 2..0 (zero when nothing is pending).
    #[must_use]
    pub fn read_vector(&self) -> u8 {
        self.base | self.highest()
    }

    fn highest(self) -> u8 {
        if self.pending == 0 {
            0
        } else {
            7 - self.pending.leading_zeros() as u8
        }
    }

    /// Write to port `0xB2`. Enabling a source whose level line is asserted
    /// latches it. Disabling does not clear a pending bit.
    pub fn write_enable(&mut self, value: u8) {
        self.enable = value;
        self.latch_levels();
    }

    /// Vector base written to port `0xB0`, bits 7..3.
    #[must_use]
    pub const fn base(&self) -> u8 {
        self.base
    }

    /// Current asserted level-source lines (bits 0, 2 and 3).
    #[must_use]
    pub const fn levels(&self) -> u8 {
        self.levels
    }

    /// Read of port `0xB2`.
    #[must_use]
    pub const fn enable(&self) -> u8 {
        self.enable
    }

    /// Read of port `0xB4`.
    #[must_use]
    pub const fn pending(&self) -> u8 {
        self.pending
    }

    /// Write to port `0xB6`: each one bit clears a pending bit. A level
    /// source that still holds latches again at once.
    pub fn acknowledge(&mut self, value: u8) {
        self.pending &= !value;
        self.latch_levels();
    }

    /// The request line to the processor and the vector it would take. The
    /// line is taken to follow the pending bits without a second mask by the
    /// enable port, because a source disabled after it latched stays pending
    /// (`inferred` from \[5]\[17]).
    #[must_use]
    pub fn pending_vector(&self) -> Option<u8> {
        (self.pending != 0).then(|| self.read_vector())
    }
}
