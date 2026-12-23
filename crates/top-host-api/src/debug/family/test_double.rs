// SPDX-License-Identifier: MPL-2.0
//! Test-only family, registered through the same table as the real ones.

use crate::{DebugError, Probe};

pub trait TestDoubleProbeExt: Probe {
    fn level(&self) -> u8;
    /// # Errors
    /// Refuses a level the double does not accept.
    fn set_level(&mut self, level: u8) -> Result<(), DebugError>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TestDoubleCommand {
    SetLevel(u8),
    EditLevel(u8),
}

impl TestDoubleCommand {
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        matches!(self, Self::EditLevel(_))
    }

    /// # Errors
    /// Forwards the double's refusal.
    pub fn apply(self, probe: &mut dyn TestDoubleProbeExt) -> Result<(), DebugError> {
        match self {
            Self::SetLevel(level) | Self::EditLevel(level) => probe.set_level(level),
        }
    }
}
