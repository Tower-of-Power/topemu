// SPDX-License-Identifier: MPL-2.0
//! Shared device-stop payload and the set of hardware hypotheses it reports.
//!
//! A device defines its own default hypotheses and the policy that selects
//! them. This module only carries the identifiers and the reported errors.

use crate::HackId;

/// Independently selectable hypotheses, also used to report observed firings.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct HackSet(u32);

impl core::fmt::Debug for HackSet {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut ids = f.debug_set();
        let mut bits = self.0;
        while bits != 0 {
            ids.entry(&format_args!("HACK-{:04}", bits.trailing_zeros() + 1));
            bits &= bits - 1;
        }
        ids.finish()
    }
}

impl HackSet {
    /// No hypothesis enabled.
    pub const STRICT: Self = Self(0);

    /// Build a set from a mask where bit `n` stands for registry ID `n + 1`.
    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }
    #[must_use]
    pub const fn with(self, id: HackId, enabled: bool) -> Self {
        let bit = 1 << (id as u32 - 1);
        Self((self.0 & !bit) | ((enabled as u32) * bit))
    }
    #[must_use]
    pub const fn used(self, id: HackId) -> bool {
        self.0 & (1 << (id as u32 - 1)) != 0
    }
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// The original MD state and configuration fields use a 16-bit mask.
    ///
    /// # Panics
    /// Panics if a hypothesis requires a bit outside that format.
    #[must_use]
    pub const fn legacy_bits(self) -> u16 {
        assert!(
            self.0 <= u16::MAX as u32,
            "hack mask does not fit the MD state format"
        );
        let [lo, hi, ..] = self.0.to_le_bytes();
        u16::from_le_bytes([lo, hi])
    }

    /// Check that every hypothesis in this set is enabled.
    ///
    /// # Errors
    /// Returns [`DeviceError::DisabledHacks`] with the missing hypotheses.
    pub fn require(self, enabled: Self) -> Result<(), DeviceError> {
        let missing = Self(self.0 & !enabled.0);
        if missing == Self::STRICT {
            Ok(())
        } else {
            Err(DeviceError::DisabledHacks(missing))
        }
    }
}

/// Why a device cannot continue past an edge.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum DeviceError {
    UnknownClock,
    DisabledHacks(HackSet),
    DmaCopyCd4Clear,
    Slot,
    LegacySchedule,
    UnsupportedPlaneSize,
    DebugMode,
    DebugWrite {
        selector: u8,
        word: u16,
        master: u8,
        pc: Option<u32>,
        required: HackSet,
    },
    PsgOverride(u16),
    PbcTransferBusy,
    /// Exact mode has no result for a CPU that runs off its hardware clock.
    CpuClockMultiplier,
}
