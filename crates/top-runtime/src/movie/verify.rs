// SPDX-License-Identifier: MPL-2.0
//! Playing a movie under `IntegrityClaim::Verify` (ADR-0042 §2.11 V6, ADR-0005
//! §10.2): what the movie must be before its first field, and how the claim
//! stands.
use std::fmt;

use top_host_api::{
    DebugError, ExecutionReport, HostEventKind, IntegrityClaim, refused_class, wire::Entry,
};
use top_session::VerifyHold;
use top_workbench::{BenchEvent, BenchMovie, Manifest, MovieStart, Position, Record};

/// The execution profile that a verification replays (ADR-0042 V2).
const EXACT: &str = "exact";

/// Why a movie does not play under the claim. Nothing has run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VerifyRefusal {
    /// It starts from a state, and no state of a movie is loaded here.
    Start,
    /// The movie has zero turns: nothing ran to verify.
    Empty,
    /// Its first anchor is not at the start.
    FirstAnchor,
    /// The log says that something it does not hold changed the machine.
    Taint,
    /// The log loads a state into the machine.
    Import,
    /// The log turns cheats on.
    Cheats,
    /// The movie or the machine has a setting that alters the machine.
    Altered,
    /// It was recorded on this execution profile, which is not `exact`.
    Profile(String),
    /// This machine has no gate that keeps other input out.
    NoGate,
    /// The machine does not enter the claim.
    Session(DebugError),
}

impl fmt::Display for VerifyRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Start => "a verification starts at power-on",
            Self::Empty => "nothing to verify",
            Self::FirstAnchor => "the movie has no anchor at its start",
            Self::Taint => "the movie is tainted",
            Self::Import => "the movie loads a state",
            Self::Cheats => "the movie turns cheats on",
            Self::Altered => "a setting alters the machine",
            Self::Profile(profile) => {
                return write!(f, "the movie is of the profile {profile}, not of {EXACT}");
            }
            Self::NoGate => "this system cannot verify movies yet",
            Self::Session(DebugError::IntegrityOption(reason)) => reason,
            Self::Session(DebugError::IntegrityRequiresColdBoot) => {
                "the claim needs an untouched start"
            }
            Self::Session(error) => {
                return write!(f, "the machine does not enter the claim: {error:?}");
            }
        })
    }
}

impl std::error::Error for VerifyRefusal {}

/// What the movie itself must be. The machine is compared elsewhere, and so
/// are the law and the behaviour epoch.
pub(crate) fn preconditions(movie: &BenchMovie) -> Result<(), VerifyRefusal> {
    if !matches!(movie.start, MovieStart::PowerOn { .. }) {
        return Err(VerifyRefusal::Start);
    }
    if movie.end <= movie.start.turns() {
        return Err(VerifyRefusal::Empty);
    }
    let start = Position {
        turns: 0,
        records: 0,
    };
    if movie.anchors.first().is_none_or(|first| first.at != start) {
        return Err(VerifyRefusal::FirstAnchor);
    }
    for record in movie.log.records() {
        match record {
            Record::Taint { .. } => return Err(VerifyRefusal::Taint),
            Record::Bench {
                event: BenchEvent::Import { .. },
                ..
            } => return Err(VerifyRefusal::Import),
            Record::Input { event, .. } if matches!(&event.kind, HostEventKind::Cheats { codes } if !codes.is_empty()) =>
            {
                return Err(VerifyRefusal::Cheats);
            }
            Record::Input { .. } | Record::Bench { .. } => {}
        }
    }
    if let Manifest::Bound { seats, .. } = &movie.manifest {
        for row in seats {
            if row.law.profile != EXACT {
                return Err(VerifyRefusal::Profile(row.law.profile.clone()));
            }
            standard(&row.entries)?;
        }
    }
    Ok(())
}

/// Check the live selection in addition to the already compared law. A
/// Proved-only Play recording may be verified when replayed on Exact.
pub(crate) fn live_seat(
    execution: Option<&ExecutionReport>,
    entries: &[Entry],
) -> Result<(), VerifyRefusal> {
    top_session::execution::admit_claim(execution, IntegrityClaim::Verify, entries).map_err(
        |error| match error {
            top_session::execution::ClaimRefusal::Settings => VerifyRefusal::Altered,
            top_session::execution::ClaimRefusal::ExactRequired => {
                VerifyRefusal::Session(error.into())
            }
        },
    )
}

/// A standard list has no entry that alters the machine.
fn standard(entries: &[Entry]) -> Result<(), VerifyRefusal> {
    match refused_class(IntegrityClaim::Verify, entries) {
        Some(_) => Err(VerifyRefusal::Altered),
        None => Ok(()),
    }
}

/// How the claim of a playback stands, in [`super::MovieStatus`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verification {
    /// The machine takes its input from the movie only, and nothing differed
    /// so far.
    Held,
    /// The whole movie was reproduced under the claim.
    Verified,
    /// The claim is over: the machine differed, or not everything was
    /// compared. The playback goes on as an ordinary one and proves nothing.
    Failed,
}

/// The claim of a playback, with the right to feed the session.
#[derive(Default)]
pub(crate) enum Claim {
    /// It was never asked for.
    #[default]
    None,
    Held(VerifyHold),
    /// Held to the end. The session stays under the claim until it goes live.
    Verified(VerifyHold),
    Failed,
}

impl Claim {
    pub(crate) const fn hold(&self) -> Option<&VerifyHold> {
        match self {
            Self::Held(hold) | Self::Verified(hold) => Some(hold),
            Self::None | Self::Failed => None,
        }
    }

    /// Give the hold back to the session. What was under a claim and lost it
    /// stays marked.
    pub(crate) fn release(&mut self) -> Option<VerifyHold> {
        match std::mem::take(self) {
            Self::None => None,
            Self::Held(hold) | Self::Verified(hold) => {
                *self = Self::Failed;
                Some(hold)
            }
            Self::Failed => {
                *self = Self::Failed;
                None
            }
        }
    }

    pub(crate) fn confirm(&mut self) {
        *self = match std::mem::take(self) {
            Self::Held(hold) => Self::Verified(hold),
            other => other,
        };
    }

    pub(crate) const fn status(&self) -> Option<Verification> {
        match self {
            Self::None => None,
            Self::Held(_) => Some(Verification::Held),
            Self::Verified(_) => Some(Verification::Verified),
            Self::Failed => Some(Verification::Failed),
        }
    }
}
