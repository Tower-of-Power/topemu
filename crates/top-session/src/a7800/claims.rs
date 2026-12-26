// SPDX-License-Identifier: MPL-2.0
//! ADR-0005 §10 admission for the Atari 7800 session (ADR-0038, "Options,
//! diagnostics and performance").
//!
//! All claims need an untouched cold boot of catalogued content on the stock
//! firmware, with the TV standard the title's evidence names, the default
//! power-on seed and no cheats. Run-ahead is turned off on entry. Final
//! presentation stays admitted and outside identity. An explicit
//! "Hardware: 7800" choice for a 2600 title is board configuration: it is
//! bound by the identity and is not refused.
//!
//! Hardcore further needs an approval of the build, system, title and
//! configuration. The project has granted none, so [`HARDCORE_APPROVALS`] is
//! empty and every Hardcore entry is refused.

use sha2::{Digest, Sha256};
use top_core::a7800::{A7800Ext, A7800StateExt, Config};
use top_host_api::{CoreSession, DebugError, EventError, HostEvent};

use super::A7800Session;
use crate::IntegrityClaim;

/// One approved Hardcore profile. The table it sits in names the system.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct HardcoreApproval {
    pub build: &'static str,
    /// Title: the session content identity.
    pub title: [u8; 32],
    /// Configuration: the resolved machine fingerprint.
    pub configuration: [u8; 16],
}

pub(super) const HARDCORE_APPROVALS: &[HardcoreApproval] = &[];

/// The cold inputs Ranked peers must agree on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A7800ClaimIdentity {
    pub replay: [u8; 32],
    /// SHA-256 over the cold battery, HSC and EEPROM images.
    pub saves: [u8; 32],
}

/// Admission facts only construction can see.
#[derive(Clone, Copy, Debug)]
pub(super) struct Qualification {
    pub catalogued: bool,
    pub forced_standard: bool,
    pub stock_seed: bool,
}

impl Qualification {
    pub(super) fn unqualified() -> Self {
        Self {
            catalogued: false,
            forced_standard: false,
            stock_seed: true,
        }
    }

    pub(super) fn stock_seed(seed: u64) -> bool {
        seed == Config::default().seed
    }
}

const CLAIMED: &str = "Leave the active Atari 7800 claim first.";
const MEDIA: &str = "An Atari 7800 claim requires catalogued content on stock firmware.";
const STANDARD: &str =
    "A forced television standard is machine-altering and refused under Atari 7800 claims.";
const SEED: &str =
    "A non-default power-on seed is machine-altering and refused under Atari 7800 claims.";
const CHEATS: &str = "Cheats are machine-altering and refused under Atari 7800 claims.";
const BUSY: &str = "Stop prediction and debugging before entering an Atari 7800 claim.";
const APPROVAL: &str = "No Atari 7800 build, title and configuration is approved for Hardcore.";
const PEER: &str = "An Atari 7800 Ranked claim requires a peer with identical cold inputs.";
const NO_PEER: &str = "An Atari 7800 Verify claim has no peer.";

impl A7800Session {
    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.integrity_gate.active_claim()
    }

    #[must_use]
    pub fn claim_identity(&self) -> A7800ClaimIdentity {
        A7800ClaimIdentity {
            replay: self.replay_identity(),
            saves: {
                let mut hash = Sha256::new();
                for store in [
                    self.system.a7800_cartridge_battery(),
                    self.system.a7800_hsc_sram(),
                    self.system.a7800_eeprom(),
                ] {
                    let bytes = store.unwrap_or_default();
                    hash.update((bytes.len() as u64).to_le_bytes());
                    hash.update(bytes);
                }
                hash.finalize().into()
            },
        }
    }

    fn check_claim_entry(&self) -> Result<(), DebugError> {
        let refused = if self.active_integrity_claim().is_some() {
            CLAIMED
        } else if !self.qualification.catalogued {
            MEDIA
        } else if self.qualification.forced_standard {
            STANDARD
        } else if !self.qualification.stock_seed {
            SEED
        } else if !self.patches.is_empty() {
            CHEATS
        } else if self.speculative || self.debug_active() || self.has_debug_freezes() {
            BUSY
        } else if self.integrity_gate.is_tainted(self.cut().edge) || self.input_submitted {
            return Err(DebugError::IntegrityRequiresColdBoot);
        } else {
            return Ok(());
        };
        Err(DebugError::IntegrityOption(refused))
    }

    fn start_claim(&mut self, claim: IntegrityClaim) {
        self.set_run_ahead(None);
        self.predicted = None;
        self.clear_rewind();
        self.integrity_gate.enter(claim);
    }

    /// Enter `Hardcore`, `Verify`, or `Ranked` with the identity agreed with the
    /// peer. A movie enters `Verify` by [`crate::VerifyGate`], which also gives
    /// it the right to feed the session.
    ///
    /// # Errors
    /// Refuses a machine-altering option, unqualified content, a timeline that
    /// is not an untouched cold boot, a foreign ranked peer and an unapproved
    /// Hardcore profile.
    pub fn enter_integrity_claim(
        &mut self,
        claim: IntegrityClaim,
        peer: Option<A7800ClaimIdentity>,
    ) -> Result<(), DebugError> {
        self.enter_claim_approved_by(claim, peer, HARDCORE_APPROVALS)
    }

    /// The approval table is a parameter so tests can exercise a granted one;
    /// hosts reach only [`Self::enter_integrity_claim`].
    pub(super) fn enter_claim_approved_by(
        &mut self,
        claim: IntegrityClaim,
        peer: Option<A7800ClaimIdentity>,
        approvals: &[HardcoreApproval],
    ) -> Result<(), DebugError> {
        self.check_claim_entry()?;
        if claim == IntegrityClaim::Verify {
            if peer.is_some() {
                return Err(DebugError::IntegrityOption(NO_PEER));
            }
        } else if claim == IntegrityClaim::Ranked {
            if peer != Some(self.claim_identity()) {
                return Err(DebugError::IntegrityOption(PEER));
            }
        } else if peer.is_some()
            || !approvals.contains(&HardcoreApproval {
                build: env!("CARGO_PKG_VERSION"),
                title: self.content_identity,
                configuration: self.system.a7800_fingerprint(),
            })
        {
            return Err(DebugError::IntegrityOption(APPROVAL));
        }
        crate::execution::check_session(self, claim)?;
        self.ranked_peer = peer;
        self.start_claim(claim);
        Ok(())
    }

    /// Admit input confirmed by the peer named at Ranked entry.
    ///
    /// # Errors
    /// Refuses a foreign peer, an inactive Ranked claim or an invalid input.
    pub fn push_confirmed_peer_event(
        &mut self,
        peer: A7800ClaimIdentity,
        event: HostEvent,
    ) -> Result<(), EventError> {
        if self.active_integrity_claim() != Some(IntegrityClaim::Ranked)
            || self.ranked_peer != Some(peer)
        {
            return Err(EventError::Refused);
        }
        self.push_event(event)
    }

    /// End the claim. A new one needs a new cold boot.
    pub fn leave_integrity_claim(&mut self) {
        self.ranked_peer = None;
        self.integrity_gate.leave();
    }
}
