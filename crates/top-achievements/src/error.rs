// SPDX-License-Identifier: MPL-2.0
//! Error types returned by `top-achievements`.

use core::fmt;

use top_rcheevos::RcError;
use top_rcheevos::hash::HashError;

/// Error returned by [`crate::AchievementsService`] and helper modules.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AchievementsError {
    /// Error propagated from `top-rcheevos` (`rc_client`).
    Client(RcError),
    /// Error propagated from content hashing (`rc_hash`).
    Hash(HashError),
    /// The active system has no `RetroAchievements` console ID (for example Mega LD).
    UnsupportedConsole,
    /// Disc import or sector reading failed through `top-content`.
    Disc(String),
    /// A virtual or patched entry lacked resolved bytes (ADR-0005 §10.5).
    VirtualContentRefused {
        /// Human-readable reason the entry was refused.
        reason: String,
    },
    /// Caller supplied an invalid parameter (for example an empty or bad key).
    InvalidArgument(String),
    /// Transport or configuration error in the HTTPS worker.
    Transport(String),
    /// Badge cache validation, eviction, or filesystem error.
    BadgeCache(String),
    /// The background HTTP worker thread exited unexpectedly.
    WorkerDisconnected,
    /// Content or core configuration is ineligible for achievements.
    Ineligible(String),
    /// Operation is forbidden while Hardcore mode is active.
    HardcoreRestricted(String),
}

impl fmt::Display for AchievementsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Client(err) => write!(f, "rcheevos client error: {err}"),
            Self::Hash(err) => write!(f, "content hashing error: {err}"),
            Self::UnsupportedConsole => {
                f.write_str("system has no supported RetroAchievements console ID")
            }
            Self::Disc(msg) => write!(f, "disc reader error: {msg}"),
            Self::VirtualContentRefused { reason } => {
                write!(f, "virtual/patched content refused: {reason}")
            }
            Self::InvalidArgument(msg) => write!(f, "invalid argument: {msg}"),
            Self::Transport(msg) => write!(f, "HTTP transport error: {msg}"),
            Self::BadgeCache(msg) => write!(f, "badge cache error: {msg}"),
            Self::WorkerDisconnected => f.write_str("HTTP worker thread disconnected"),
            Self::Ineligible(reason) => write!(f, "ineligible for achievements: {reason}"),
            Self::HardcoreRestricted(reason) => {
                write!(f, "operation restricted in Hardcore mode: {reason}")
            }
        }
    }
}

impl std::error::Error for AchievementsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Client(err) => Some(err),
            Self::Hash(err) => Some(err),
            Self::UnsupportedConsole
            | Self::Disc(_)
            | Self::VirtualContentRefused { .. }
            | Self::InvalidArgument(_)
            | Self::Transport(_)
            | Self::BadgeCache(_)
            | Self::WorkerDisconnected
            | Self::Ineligible(_)
            | Self::HardcoreRestricted(_) => None,
        }
    }
}

impl From<RcError> for AchievementsError {
    fn from(value: RcError) -> Self {
        Self::Client(value)
    }
}

impl From<HashError> for AchievementsError {
    fn from(value: HashError) -> Self {
        Self::Hash(value)
    }
}
