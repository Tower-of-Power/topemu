// SPDX-License-Identifier: MPL-2.0
//! ADR-0005 integrity admission of the standalone GBA session (ADR-0034,
//! "Admission modes").
//!
//! One boot profile is admitted: the stock BIOS, identified by digest, run
//! through its intro. Claims use the session's single integrity gate, so
//! every existing mutation path (user states, rewind, debugger, live cheats)
//! is refused until the caller leaves the claim. Leaving it, or loading any
//! external state, ends the cold timeline for good.
//!
//! # Outcomes
//!
//! | Situation | Open play, Inspect | Hardcore | Ranked | Verify |
//! | --- | --- | --- | --- | --- |
//! | Stock BIOS with intro, cartridge | allowed | admitted | admitted | admitted |
//! | Open BIOS, direct cart or multiboot entry | allowed | refused | refused | refused |
//! | No cartridge, multiboot payload | allowed | refused | refused | refused |
//! | Unresolved EEPROM, Video Pak, GPIO device other than the clock | allowed | refused | refused | refused |
//! | Developer log port or hack (`extensions_sha256`) | allowed | refused | refused | refused |
//! | Live cheats or any outside write | allowed, reported | refused | refused | refused |
//! | Cable pins, sensor or card input (linked or unqualified device) | allowed | refused | refused | movie refused |
//! | Linked composition (`GBLK`) | its own machine | no claim | no claim | no claim |
//!
//! A refusal leaves ordinary play available. The integrity report marks an
//! altered machine, a non-stock boot and a developer device as
//! [`EnhancementClass::MachineAltering`](top_host_api::EnhancementClass), which
//! limits achievements to softcore. A claim made here is not a public
//! submission: build and content approval stay with the host's policy.

use alloc::{string::String, vec::Vec};
use core::fmt::Write as _;

use sha2::{Digest, Sha256 as Hasher};
use top_core::gba::{
    BiosImage, CartInput, GbaBoot, GbaConfig, GbaContent, GbaExt, GbaInput, MediaId,
    STOCK_BIOS_SHA256, SaveHardware, Sha256,
    cart::{GpioReadback, RtcSeed},
};
use top_host_api::{CoreSession, EnhancementClass, IntegrityReport};
use top_state::StateHash;

use super::{GbaMovie, GbaMovieError, GbaMutation, GbaSession};
use crate::IntegrityClaim;

/// The durable cold inputs of a run. Every value is fixed at construction and
/// does not follow the machine as it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaClaimEvidence {
    /// The effective cartridge image, after any imported patch.
    pub content: MediaId,
    pub bios_sha256: Sha256,
    /// Resolved backup chip.
    pub save_hardware: SaveHardware,
    /// Digest of the cold backup bytes. A board without backup hashes nothing.
    pub initial_save_sha256: Sha256,
    pub rtc: RtcSeed,
    /// Fingerprint of media, BIOS, resolved wiring and state schema.
    pub machine: [u8; 16],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaClaimError {
    /// The machine or its current state does not qualify.
    Refused(&'static str),
    RequiresColdBoot,
    /// The agreed evidence differs from this session's cold inputs.
    Evidence,
    Movie(GbaMovieError),
    /// A verification run did not reach the sealed end state.
    Mismatch,
}

/// Admission facts that only construction can see.
#[derive(Clone, Copy)]
pub(super) struct Qualification {
    stock_intro: bool,
    peripherals: bool,
}

impl Qualification {
    pub(super) fn of(config: &GbaConfig) -> Self {
        let cartridge = &config.cartridge;
        Self {
            stock_intro: config.identity.boot == GbaBoot::StockIntro(STOCK_BIOS_SHA256),
            peripherals: !cartridge.video_pak
                && cartridge
                    .gpio
                    .is_none_or(|gpio| gpio.rtc && gpio.readback == GpioReadback::Device),
        }
    }
}

const BOOT: &str = "A GBA claim requires the stock BIOS run through its intro.";
const CONTENT: &str = "A GBA claim requires a cartridge with a resolved save type.";
const PERIPHERAL: &str = "This cartridge peripheral is not qualified for a GBA claim.";
const DEVELOPER: &str = "Developer log ports and hacks are refused under a GBA claim.";
const CHEATS: &str = "Cheats are refused under a GBA claim.";
const VERIFY: &str = "GBA Verify replays a sealed movie; use start_verification.";
const MOVIE: &str = "A verified GBA movie holds only buttons and resets.";
const CLAIMED: &str = "Leave the active GBA claim first.";
const BUSY: &str = "Stop recording, playback and debugging before entering a GBA claim.";

const fn bios_digest(boot: GbaBoot) -> Sha256 {
    match boot.image() {
        BiosImage::Stock(hash) | BiosImage::Open(hash) => hash,
    }
}

/// Input that a claimed standalone machine may take.
pub(super) const fn claim_input(input: GbaInput) -> bool {
    !matches!(
        input,
        GbaInput::ExternalSio(_)
            | GbaInput::Cartridge(CartInput::Sensors(_) | CartInput::CardScan(_))
    )
}

/// The sealed movie being verified and the state it must end on.
#[derive(Clone, Copy)]
pub(super) struct Verification {
    expected: StateHash,
}

impl GbaSession {
    /// The cold evidence of this session, or `None` without a cartridge.
    #[must_use]
    pub fn claim_evidence(&self) -> Option<GbaClaimEvidence> {
        let identity = self.identity();
        let GbaContent::Cartridge(content) = identity.content else {
            return None;
        };
        Some(GbaClaimEvidence {
            content,
            bios_sha256: bios_digest(identity.boot),
            save_hardware: identity.save_hardware,
            initial_save_sha256: Hasher::digest(self.cold.save.as_deref().unwrap_or(&[])).into(),
            rtc: self.cold.rtc,
            machine: self.system.gba_fingerprint(),
        })
    }

    /// Why the machine can never hold `claim`, or why it cannot right now.
    /// Cold-boot state is checked by the entry points.
    #[must_use]
    pub fn claim_refusal(&self) -> Option<&'static str> {
        let identity = self.identity();
        if !self.qualification.stock_intro {
            Some(BOOT)
        } else if !matches!(identity.content, GbaContent::Cartridge(_))
            || identity.save_hardware == SaveHardware::EepromUnresolved
        {
            Some(CONTENT)
        } else if !self.qualification.peripherals {
            Some(PERIPHERAL)
        } else if identity.extensions_sha256 != [0; 32] {
            Some(DEVELOPER)
        } else if self.live_cheats() {
            Some(CHEATS)
        } else {
            None
        }
    }

    fn check_claim_entry(&self) -> Result<(), GbaClaimError> {
        if let Some(reason) = self.claim_refusal() {
            return Err(GbaClaimError::Refused(reason));
        }
        if self.gate.active_claim().is_some() {
            return Err(GbaClaimError::Refused(CLAIMED));
        }
        if self.recording.is_some() || self.replay.is_some() || self.debugger.is_some() {
            return Err(GbaClaimError::Refused(BUSY));
        }
        if self.gate.is_tainted(self.cut().edge())
            || self.system.gba_last_input_seq().is_some()
            || self.inspected
            || self.saves_detached
        {
            return Err(GbaClaimError::RequiresColdBoot);
        }
        Ok(())
    }

    fn start_claim(&mut self, claim: IntegrityClaim) {
        self.prediction = None;
        self.history = None;
        self.verification = None;
        self.gate.enter(claim);
    }

    /// Enter `Hardcore` or `Ranked` on an untouched cold boot. `evidence` is
    /// what the caller recorded or, for Ranked, agreed with its peer.
    ///
    /// # Errors
    /// Refuses `Verify`, an unqualified machine, a session that already ran or
    /// was touched, and evidence that does not match the cold inputs.
    pub fn enter_integrity_claim(
        &mut self,
        claim: IntegrityClaim,
        evidence: &GbaClaimEvidence,
    ) -> Result<(), GbaClaimError> {
        if claim == IntegrityClaim::Verify {
            return Err(GbaClaimError::Refused(VERIFY));
        }
        self.check_claim_entry()?;
        if self.claim_evidence() != Some(*evidence) {
            return Err(GbaClaimError::Evidence);
        }
        crate::execution::check_session(self, claim)
            .map_err(|_| GbaClaimError::Refused(crate::execution::SETTINGS_REFUSED))?;
        self.start_claim(claim);
        Ok(())
    }

    /// Start a `Verify` claim that replays `movie` from this cold boot and
    /// must end on `expected`. Poll [`Self::verification_result`].
    ///
    /// # Errors
    /// Refuses what [`Self::enter_integrity_claim`] refuses, a movie with
    /// cheats or device input, and a movie from other cold inputs.
    pub fn start_verification(
        &mut self,
        movie: GbaMovie,
        expected: StateHash,
    ) -> Result<(), GbaClaimError> {
        self.check_claim_entry()?;
        if movie.events.iter().any(|event| match event.mutation {
            GbaMutation::Input(input) => !claim_input(input.input),
            GbaMutation::Cheats(_) | GbaMutation::CheatProgram(_) => true,
            GbaMutation::Clock(_) => false,
        }) {
            return Err(GbaClaimError::Refused(MOVIE));
        }
        crate::execution::check_session(self, IntegrityClaim::Verify)
            .map_err(|_| GbaClaimError::Refused(crate::execution::SETTINGS_REFUSED))?;
        self.start_playback(movie).map_err(GbaClaimError::Movie)?;
        self.start_claim(IntegrityClaim::Verify);
        self.verification = Some(Verification { expected });
        Ok(())
    }

    /// `Ok(false)` while the replay runs, `Ok(true)` once it reached the
    /// sealed end state.
    ///
    /// # Errors
    /// Reports and ends a failed verification.
    pub fn verification_result(&mut self) -> Result<bool, GbaClaimError> {
        let Some(verification) = self.verification else {
            return Err(GbaClaimError::Mismatch);
        };
        if !self.playback_finished() {
            return Ok(false);
        }
        if self.state_hash().ok() == Some(verification.expected) {
            Ok(true)
        } else {
            self.leave_integrity_claim();
            Err(GbaClaimError::Mismatch)
        }
    }

    /// The effective image a Hardcore achievement lookup must hash, or `None`
    /// when this machine cannot hold a claim. `Some` says nothing about the
    /// cold boot; the claim entry checks that.
    #[must_use]
    pub fn hardcore_lookup_image(&self) -> Option<&[u8]> {
        if self.claim_refusal().is_some() {
            return None;
        }
        CoreSession::memory(self).view(2)
    }

    /// Writes made from outside the machine since power-on.
    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.gate.outside_writes
    }

    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.gate.active_claim()
    }

    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.gate.forced
    }

    /// `true` enters Hardcore with this session's own evidence.
    ///
    /// # Errors
    /// Same as [`Self::enter_integrity_claim`], and refuses while a Ranked or
    /// Verify claim is active.
    pub fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), GbaClaimError> {
        if !enabled {
            self.leave_integrity_claim();
            return Ok(());
        }
        match self.gate.active_claim() {
            Some(IntegrityClaim::Hardcore) => return Ok(()),
            Some(_) => return Err(GbaClaimError::Refused(CLAIMED)),
            None => {}
        }
        let evidence = self
            .claim_evidence()
            .ok_or(GbaClaimError::Refused(CONTENT))?;
        self.enter_integrity_claim(IntegrityClaim::Hardcore, &evidence)
    }

    /// End the claim. A new one needs a new cold boot.
    pub fn leave_integrity_claim(&mut self) {
        self.verification = None;
        self.gate.leave();
    }

    pub(super) fn integrity_report(&self) -> IntegrityReport {
        let identity = self.identity();
        let boot = match identity.boot {
            GbaBoot::StockIntro(_) => "stock-intro",
            GbaBoot::OpenIntro(_) => "open-intro",
            GbaBoot::DirectCart { .. } => "direct-cart",
            GbaBoot::DirectMultiboot { .. } => "direct-multiboot",
        };
        let mut report = IntegrityReport {
            options: Vec::from([
                (String::from("gba.boot"), String::from(boot)),
                (
                    String::from("gba.bios_sha256"),
                    hex(&bios_digest(identity.boot)),
                ),
            ]),
            ..IntegrityReport::default()
        };
        if self.live_cheats()
            || !self.qualification.stock_intro
            || identity.extensions_sha256 != [0; 32]
            || self.gate.outside_writes != 0
        {
            report.enhancements.push(EnhancementClass::MachineAltering);
        }
        report
    }

    /// Stands in for the stock image, which tests cannot ship.
    #[cfg(test)]
    pub(super) fn admit_synthetic_boot(&mut self) {
        self.qualification.stock_intro = true;
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

#[cfg(test)]
mod tests;
