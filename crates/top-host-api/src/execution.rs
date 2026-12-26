// SPDX-License-Identifier: MPL-2.0
//! The session's execution contract (ADR-0076 §§1–3). Kernel observation and
//! resource-table policies do not select a profile.

use alloc::vec::Vec;

/// Player selection. Never hash this discriminant or use it as a file tag.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ExecutionProfile {
    #[default]
    Exact,
    Play,
    Fast,
}

impl ExecutionProfile {
    /// Stable spelling for the player's preference.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Play => "play",
            Self::Fast => "fast",
        }
    }
}

/// A table available to the schedule, even before its first guard succeeds.
/// The family freezes the bytes at launch. An absent optional table has no row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExecutionData {
    pub key: &'static str,
    pub version: u32,
    pub sha256: [u8; 32],
}

/// The part of the machine fingerprint shared by File, Slot, Positional,
/// movie and peer admission. The family still binds the rest of the machine
/// (epoch, schema, firmware, media, boot and options).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExecutionIdentity {
    /// The model, including switches proved to preserve all of its cuts.
    Exact,
    /// One permanent schedule tag. Parameters have a family-defined canonical
    /// byte order. Data rows are in declaration order, with unique keys.
    Scheduled {
        tag: &'static str,
        version: u32,
        parameters: Vec<u8>,
        data: Vec<ExecutionData>,
    },
}

impl ExecutionIdentity {
    #[must_use]
    pub const fn tag(&self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Scheduled { tag, .. } => tag,
        }
    }
}

/// A Proved-only Play selection may share the Exact identity. A claim still
/// depends on the selection. Only the identity binds a restore or a replay.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExecutionReport {
    pub selected: ExecutionProfile,
    pub identity: ExecutionIdentity,
}

impl ExecutionReport {
    pub const EXACT: Self = Self {
        selected: ExecutionProfile::Exact,
        identity: ExecutionIdentity::Exact,
    };

    /// Check the combination before publishing evidence or admitting a claim.
    #[must_use]
    pub fn valid(&self) -> bool {
        match &self.identity {
            ExecutionIdentity::Exact => self.selected != ExecutionProfile::Fast,
            ExecutionIdentity::Scheduled { tag, data, .. } => {
                self.selected != ExecutionProfile::Exact
                    && !tag.is_empty()
                    && *tag != "exact"
                    && data.iter().enumerate().all(|(i, row)| {
                        !row.key.is_empty() && !data[..i].iter().any(|other| other.key == row.key)
                    })
            }
        }
    }
}

/// Evidence for the immediate lighter choice on this board (ADR-0076 §6).
/// The messages are parameterless Fluent IDs in the family's catalogue.
/// Name the expected saving and every observable approximation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExecutionAlternative {
    pub report: ExecutionReport,
    pub saving: &'static str,
    pub differences: &'static [&'static str],
}
