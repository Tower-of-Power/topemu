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

use alloc::boxed::Box;
use sha2::{Digest, Sha256};
use top_core::{Time, a7800::Config};
use top_host_api::{CoreSession, DebugError, EventError, HostEvent, StateContext};
use top_state::StateHash;

use super::{A7800Movie, A7800Session, input};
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

/// The end of a recorded run, which a verification must reproduce.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct A7800Sealed {
    pub cut: Time,
    pub state: StateHash,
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

pub(super) struct Verification {
    movie: A7800Movie,
    cursor: usize,
    end: A7800Sealed,
}

const CLAIMED: &str = "Leave the active Atari 7800 claim first.";
const MEDIA: &str = "An Atari 7800 claim requires catalogued content on stock firmware.";
const STANDARD: &str =
    "A forced television standard is machine-altering and refused under Atari 7800 claims.";
const SEED: &str =
    "A non-default power-on seed is machine-altering and refused under Atari 7800 claims.";
const CHEATS: &str = "Cheats are machine-altering and refused under Atari 7800 claims.";
const BUSY: &str = "Stop recording, prediction and debugging before entering an Atari 7800 claim.";
const APPROVAL: &str = "No Atari 7800 build, title and configuration is approved for Hardcore.";
const PEER: &str = "An Atari 7800 Ranked claim requires a peer with identical cold inputs.";
const VERIFY: &str = "Atari 7800 Verify replays a sealed movie; use start_verification.";
const MOVIE: &str = "The movie does not start at this Atari 7800 cold boot.";

impl A7800Session {
    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.integrity_gate.active_claim()
    }

    /// Writes from outside the machine, which end claim eligibility.
    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.integrity_gate.outside_writes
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
        } else if self.movie.is_some() || self.speculative || self.debug_active() {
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

    /// Enter `Hardcore`, or `Ranked` with the identity agreed with the peer.
    ///
    /// # Errors
    /// Refuses `Verify`, a machine-altering option, unqualified content, a
    /// timeline that is not an untouched cold boot, a foreign ranked peer and
    /// an unapproved Hardcore profile.
    pub fn enter_integrity_claim(
        &mut self,
        claim: IntegrityClaim,
        peer: Option<A7800ClaimIdentity>,
    ) -> Result<(), DebugError> {
        self.enter_claim_approved_by(claim, peer, HARDCORE_APPROVALS)
    }

    pub(super) fn enter_claim_approved_by(
        &mut self,
        claim: IntegrityClaim,
        peer: Option<A7800ClaimIdentity>,
        approvals: &[HardcoreApproval],
    ) -> Result<(), DebugError> {
        if claim == IntegrityClaim::Verify {
            return Err(DebugError::IntegrityOption(VERIFY));
        }
        self.check_claim_entry()?;
        if claim == IntegrityClaim::Ranked {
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

    /// Start a `Verify` claim. The session feeds itself the movie's input as
    /// the host runs it; poll [`Self::verification_result`].
    ///
    /// # Errors
    /// Refuses what a claim entry refuses and a movie that does not start at
    /// this session's cold boot. A verifying session never writes a save store.
    pub fn start_verification(
        &mut self,
        movie: A7800Movie,
        end: A7800Sealed,
    ) -> Result<(), DebugError> {
        self.check_claim_entry()?;
        let cold = self
            .save_bytes(StateContext::File)
            .map_err(|_| DebugError::Refused)?;
        let controllers = self.system.a7800_cartridge().configuration().controllers;
        if movie.identity != self.replay_identity()
            || movie.start_cut != self.cut()
            || movie.start != cold
            || movie.entries().iter().any(|entry| {
                input::board_input(&entry.event)
                    .and_then(|input| input::validate_device(controllers, input))
                    .is_err()
            })
        {
            return Err(DebugError::IntegrityOption(MOVIE));
        }
        if let Some(battery) = &mut self.battery {
            battery.detached = true;
        }
        if let Some(store) = &mut self.eeprom {
            store.detached = true;
        }
        self.detach_hsc();
        self.verification = Some(Box::new(Verification {
            movie,
            cursor: 0,
            end,
        }));
        self.start_claim(IntegrityClaim::Verify);
        Ok(())
    }

    /// Submit the movie input accepted at the current cut. `false` ends the
    /// claim: the run skipped a recorded cut or passed the sealed end.
    pub(super) fn feed_verification(&mut self) -> bool {
        let Some(mut verification) = self.verification.take() else {
            return true;
        };
        let now = self.cut().edge;
        let mut on_course = now <= verification.end.cut.edge;
        while on_course
            && let Some(entry) = verification.movie.entries().get(verification.cursor)
            && entry.accepted_at.edge <= now
        {
            on_course = entry.accepted_at.edge == now
                && input::board_input(&entry.event)
                    .and_then(|input| self.system.a7800_submit_input(entry.at, input))
                    .is_ok();
            verification.cursor += 1;
        }
        if on_course {
            self.verification = Some(verification);
        } else {
            self.leave_integrity_claim();
        }
        on_course
    }

    /// Whether the sealed end has been reached, so no further field may run.
    pub(super) fn verification_ended(&self) -> bool {
        self.verification
            .as_ref()
            .is_some_and(|run| self.cut().edge >= run.end.cut.edge)
    }

    /// `Ok(false)` while the replay runs, `Ok(true)` once it reproduced the
    /// sealed end.
    ///
    /// # Errors
    /// Reports and ends a failed verification.
    pub fn verification_result(&mut self) -> Result<bool, DebugError> {
        if !self.feed_verification() {
            return Err(DebugError::Refused);
        }
        let Some(run) = &self.verification else {
            return Err(DebugError::Refused);
        };
        let (end, complete) = (run.end, run.cursor == run.movie.entries().len());
        if self.cut() != end.cut {
            return Ok(false);
        }
        if complete && self.state_hash().ok() == Some(end.state) {
            Ok(true)
        } else {
            self.leave_integrity_claim();
            Err(DebugError::Refused)
        }
    }

    /// A debugger or tool is about to change the machine: end any claim and
    /// spend the cold boot.
    pub fn record_debug_mutation(&mut self) {
        self.leave_integrity_claim();
        self.integrity_gate.record_outside_write();
    }

    /// End the claim. A new one needs a new cold boot.
    pub fn leave_integrity_claim(&mut self) {
        self.verification = None;
        self.ranked_peer = None;
        self.integrity_gate.leave();
    }
}
