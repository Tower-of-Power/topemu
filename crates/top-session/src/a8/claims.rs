// SPDX-License-Identifier: MPL-2.0
//! Session-side integrity admission (ADR-0005 §10 and ADR-0039 §7).

use top_core::cartridge::a8::Provenance;

use super::{A8FirmwareOrigin, A8Identity, A8Seed, A8Session};
use crate::IntegrityClaim;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A8Operation {
    LiveInput,
    PeerInput,
    Load,
    Rewind,
    Predict,
    Unpaced,
    DebugTrace,
    DebugAttach,
    Mutation,
    InformedPresentation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum A8RefusalReason {
    Execution(crate::execution::ClaimRefusal),
    Cheats,
    Firmware,
    CartridgeProvenance,
    UserSeed,
    RequiresColdBoot,
    RequiresMovie,
    RequiresApprovedDriver,
    RequiresSealedInput,
    RequiresConfirmedPeer,
    PublicLoad,
    PublicRewind,
    Prediction,
    Pace,
    DebugAttachment,
    Mutation,
    InformedPresentation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A8Refusal {
    pub claim: Option<IntegrityClaim>,
    pub reason: A8RefusalReason,
}

impl A8Session {
    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.integrity_gate.active_claim()
    }

    /// Check eligibility before entering a restricted epoch.
    ///
    /// # Errors
    /// Reports the firmware, media, seed, cold-entry or driver requirement.
    pub fn check_claim(&self, claim: IntegrityClaim) -> Result<(), A8Refusal> {
        let refusal = |reason| A8Refusal {
            claim: Some(claim),
            reason,
        };
        if !self.cheats.is_empty() {
            return Err(refusal(A8RefusalReason::Cheats));
        }
        check_identity(&self.staging.identity, claim).map_err(refusal)?;
        if self.integrity_gate.check_entry(self.cut().edge).is_err()
            || self.staging.recording.is_some()
            || self.staging.playback.is_some()
            || self.active_integrity_claim().is_some()
        {
            return Err(refusal(A8RefusalReason::RequiresColdBoot));
        }
        if self
            .staging
            .inspect
            .as_ref()
            .is_some_and(|inspect| inspect.obs.stopping())
        {
            return Err(refusal(A8RefusalReason::DebugAttachment));
        }
        if self.staging.ahead.is_some() {
            return Err(refusal(A8RefusalReason::Prediction));
        }
        crate::execution::admit_claim(
            top_host_api::CoreSession::execution(self).as_ref(),
            claim,
            &top_host_api::entry_list(&[], &top_host_api::CoreSession::integrity(self)),
        )
        .map_err(|error| refusal(A8RefusalReason::Execution(error)))
    }

    /// Restricted local drivers must enter through an approved host driver.
    /// Verify enters through a sealed movie.
    ///
    /// # Errors
    /// Reports ineligibility or the required admission path.
    pub fn enter_integrity_claim(&self, claim: IntegrityClaim) -> Result<(), A8Refusal> {
        self.check_claim(claim)?;
        Err(A8Refusal {
            claim: Some(claim),
            reason: match claim {
                IntegrityClaim::Verify => A8RefusalReason::RequiresMovie,
                _ => A8RefusalReason::RequiresApprovedDriver,
            },
        })
    }

    pub fn leave_integrity_claim(&mut self) {
        if self.active_integrity_claim() == Some(IntegrityClaim::Verify) {
            self.staging.playback = None;
        }
        self.integrity_gate.leave();
    }

    /// Check authority at the operation's dispatch cut.
    ///
    /// # Errors
    /// Returns the active claim and the reason it disallows the operation.
    pub fn check_operation(&self, operation: A8Operation) -> Result<(), A8Refusal> {
        let claim = self.active_integrity_claim();
        let sealed = self.staging.playback.is_some();
        let reason = match operation {
            A8Operation::LiveInput if sealed => A8RefusalReason::RequiresSealedInput,
            A8Operation::PeerInput => A8RefusalReason::RequiresConfirmedPeer,
            A8Operation::Load if sealed || claim.is_some() => A8RefusalReason::PublicLoad,
            A8Operation::Rewind if sealed || claim.is_some() => A8RefusalReason::PublicRewind,
            A8Operation::Predict if sealed || claim.is_some() => A8RefusalReason::Prediction,
            A8Operation::Unpaced
                if matches!(
                    claim,
                    Some(IntegrityClaim::Hardcore | IntegrityClaim::Ranked)
                ) =>
            {
                A8RefusalReason::Pace
            }
            A8Operation::DebugTrace
                if matches!(
                    claim,
                    Some(IntegrityClaim::Hardcore | IntegrityClaim::Ranked)
                ) =>
            {
                A8RefusalReason::DebugAttachment
            }
            A8Operation::DebugAttach if sealed || claim.is_some() => {
                A8RefusalReason::DebugAttachment
            }
            A8Operation::Mutation if sealed || claim.is_some() => A8RefusalReason::Mutation,
            A8Operation::InformedPresentation if claim.is_some() => {
                A8RefusalReason::InformedPresentation
            }
            _ => return Ok(()),
        };
        Err(A8Refusal { claim, reason })
    }
}

pub(super) fn check_identity(
    identity: &A8Identity,
    claim: IntegrityClaim,
) -> Result<(), A8RefusalReason> {
    if !matches!(identity.firmware_origin, A8FirmwareOrigin::Stock { .. }) {
        return Err(A8RefusalReason::Firmware);
    }
    if claim != IntegrityClaim::Verify {
        if identity
            .cartridge
            .is_some_and(|cart| cart.provenance != Provenance::Hash)
        {
            return Err(A8RefusalReason::CartridgeProvenance);
        }
        if matches!(identity.seed, A8Seed::User(_)) {
            return Err(A8RefusalReason::UserSeed);
        }
    }
    Ok(())
}
