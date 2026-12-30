// SPDX-License-Identifier: MPL-2.0
//! Native Neo Geo CD field delivery and confirmed memory-card ownership.
//!
//! # Rewind in play (ADR-0071 §5.5, #4428)
//!
//! **2026-12-28.** Program A (Japanese single-disc action game) meets both
//! numerical limits on x86-64. The two-host decision remains open. ARM64
//! lacks an authorized host with the disc, and the play interval still
//! needs independent confirmation. The §5.4 default stays on for ten seconds.
//!
//! Release `2b3ba85a8764ea5d38dcf07836913c1f7179c0ed`, rustc 1.98.1,
//! Linux 7.3.8-4-omarchy, Ryzen 5 PRO 4650GE, CPU 3, under background load.
//! Each run measured 1,200 fields. Pairs are p50 / p99.
//!
//! | Run | Stamped pages | Changed pages | Packed bytes | Capture µs | p99 of field | Projected seconds in 512 MiB |
//! | --- | ---: | ---: | ---: | ---: | ---: | ---: |
//! | A, x86-64 | 85 / 87 | 53 / 80 | 11,596 / 59,837 | 65.301 / 782.915 | 4.666% | 200.722 |
//! | Synthetic control, x86-64 | 2 / 16 | 1 / 15 | 369 / 977 | 11.035 / 43.302 | 0.258% | 11,352.719 |
//!
//! A retained all 20.134 seconds at field resolution in 59,712,521 bytes
//! (6,516,736 mirror + 53,195,785 steps). USER ran at field 1,547. The
//! 68000 PC was in program RAM at all 1,200 cuts. In successive groups of
//! 400 fields starting at 5,400, 5,800 and 6,200, video differed from neutral
//! on 399, 373 and 383 fields. Final state `4e182f260303dce9`. The control
//! (#4691, 120 warmup fields, no disc) ended at `f9b2855d15919ea7`.
//!
//! - Stock CDZ BIOS SHA-1 `b0f1c4fa8d4492a04431805f6537138b842b549f`
//! - Zoom ROM SHA-1 `5992277debadeb64d1c1c64b0a92d9293eaf7e4a`
//! - CHD SHA-1 `54b61f3db19c34313a86377b09bab765bc491c49`
//! - Redump data-track SHA-1 `05ab7f35a0c71213ee3073b80257d86484b3722e`
//! - Disc identity `5c47d90e9757b743f6c616aba9a5e3bbd3f79124f4afff0509dc27f4b674c706`
//!
//! Run the same release build and inputs on both hosts:
//!
//! ```text
//! top-bench ngcd-rewind --disc IMAGE --bios SYSTEM --zoom ZOOM --warmup 5400 --fields 1200
//! ```
//!
//! Use a stock BIOS and a raw Mode 1 disc. Record the system and zoom SHA-1,
//! Redump data-track SHA-1 and disc identity under an anonymous program label.
//! The drive runs at native speed with default options and a fresh card.
//! Warmup pulses P1 Start + A for ten fields every 180 fields from field
//! 180, omitting Start in the final 1,200. To replace warmup input, repeat
//! `--input FIELD:PAD:START` in increasing order (zero-based decimal field,
//! hexadecimal native P1 masks held until the next change, as in `top-run`).
//! Measurement alternates right and left every 60 fields, pressing A for
//! fields 0–4 and B for 15–19 of each 30-field cycle.
//!
//! Require USER entry during warmup, then program RAM execution and a video
//! response to input in each third against independent neutral replays.
//! Confirm the interval is gameplay separately. A responsive menu can pass
//! these checks. Compare final state hashes and activity counts across hosts.
//! Report nearest-rank p50/p99 stamped and changed pages, packed record bytes
//! and capture time. Packing and replay are outside the timer. The 512 MiB
//! projection charges the peak committed mirror once and the mean complete
//! step including joins. Report actual retained seconds separately. Both
//! hosts must fit five seconds with p99 capture at most 5% of a field.

use alloc::{boxed::Box, format, string::String, vec, vec::Vec};
use core::num::{NonZeroU8, NonZeroU64};
use sha2::{Digest, Sha256};
use top_core::ngcd::prelude::*;
use top_core::{
    DiagnosticMachine as _, Play, ProfiledPlay, Slot, SubmitError, System, av,
    ngcd::{
        Board, CARD_LEN, CdSpeed, DECODER_TIMING_REVISION, HARDCORE_PROTECTION_NOTICE, Input, Ngcd,
        NgcdMachine, NgcdTimebase as Grid, Profile, ProtectionMode, ProtectionStatus, Region,
        SPEED_QUALIFICATION_LABEL, native_only_reason, qualified_speeds,
    },
    profile::{Callbacks, Hooks, SampleState, Stage},
};
use top_host_api::{
    AddressSpace, Aperture, AudioSink, AvInfo, ControlError, CoreInfo, CoreSession, DebugError,
    DeviceFault, Diagnostic, Effect, EffectKind, EnhancementClass, EventError, ExecutionPhase,
    FieldInfo, FrameOutputs, FrameRef, HostEvent, HostEventKind, IntegrityReport, LayerTap, Level,
    MediaControl, MemoryDescriptor, MemoryMap, Message, MessageLevel, MessageTarget, MessageType,
    OptionCategory, OptionDef, OptionSet, OptionValue, Parity, PcmBatch, PixelFormat, PortDevice,
    PortSet, Probe, Ratio, ResetKind, RunControl, RunOutcome, SessionCaps, SourceId, StateContext,
    StateError, StateSink, StateSource, StateToken, StopReason, Time, VideoOut, VideoStandard,
};

use crate::{
    FrameDigests, IntegrityClaim, NgcdPresentation, Pcm, SaveWrite, WriteAck,
    debug::neo::NeoDebugger, history::recovery_point, persistence::SaveRam,
    settings::fired_video_hack_titles, system::stopped,
};

pub(crate) mod capture;
mod debug;
#[cfg(test)]
mod debug_tests;
mod state;
#[cfg(test)]
mod tests;

#[allow(clippy::cast_possible_truncation)] // The board aperture is 320×224.
const DIMENSIONS: (u32, u32) = (
    top_core::ngcd::VIDEO_WIDTH as u32,
    top_core::ngcd::VIDEO_HEIGHT as u32,
);
const WIDTH: u32 = DIMENSIONS.0;
const HEIGHT: u32 = DIMENSIONS.1;
const ASPECT: Ratio = ratio(4, 3);
const PCM_RATE: Ratio = ratio(48_000, 1);
const FPS: Ratio = ratio(Grid::FIELD_RATE.0 as u64, Grid::FIELD_RATE.1 as u64);
const TICKS_PER_SECOND: NonZeroU64 = NonZeroU64::new(Grid::TICKS_PER_SECOND).unwrap();
const JOYPAD: u32 = 1;

const fn ratio(numerator: u64, denominator: u64) -> Ratio {
    Ratio {
        numerator,
        denominator: NonZeroU64::new(denominator).unwrap(),
    }
}

/// Canonical shared-card basename, independent of title, BIOS and drive options.
#[must_use]
pub fn ngcd_card_filename(profile: Profile) -> String {
    let board = match profile.board {
        Board::Front => "front",
        Board::EarlyTop => "early-top",
        Board::LateTop => "late-top",
        Board::Cdz => "cdz",
    };
    let strap = match profile.region {
        Region::Japan => "jp",
        Region::Usa => "us",
        Region::Europe => "eu",
    };
    format!("ngcd-{board}-{strap}.srm")
}

/// Stable option keys shared by desktop and libretro NGCD hosts (ADR-0016).
pub const NGCD_SPEED_OPTION_KEY: &str = "ngcd_cd_speed";
pub const NGCD_PROTECTION_OPTION_KEY: &str = "ngcd_copy_protection";

pub const NGCD_FAST_CD_WARNING: &str =
    "8× and As fast as possible can break FMV/streaming games; use 4× for those.";

const SPEED_CLAIM_REFUSAL: &str = "Above-native CD speed is a machine-altering enhancement and is refused under Hardcore, Ranked, and Verify.";
const UNIVERSE_CLAIM_REFUSAL: &str = "Universe BIOS is refused under Hardcore, Ranked, and Verify because its guest menu can enable cheats or suppress sector checks after boot.";
const DIAGNOSTIC_CLAIM_REFUSAL: &str = "Diagnostic firmware, board overrides, and region-strap overrides are refused under Hardcore, Ranked, and Verify.";
const EVIDENCE_UNAVAILABLE_CLAIM_REFUSAL: &str =
    "Required copy-protection evidence was unavailable on the mounted disc.";

pub use top_core::ngcd::{
    NgcdFirmwareClass, UNIVERSE_CDZ_CARD_PREP_FIELDS, UNIVERSE_CDZ_CARD_PREP_INPUTS,
    UniverseCardPrepError, is_blank_card, prepare_universe_cdz_card,
};

/// Immutable cold-boot settings resolved for a live NGCD session (ADR-0016).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedNgcdSettings {
    pub profile: Profile,
    pub firmware_class: NgcdFirmwareClass,
    pub speed: CdSpeed,
    pub protection: ProtectionMode,
    pub qualified_speeds: Vec<CdSpeed>,
    pub native_only_reason: Option<&'static str>,
    pub protection_rules_sha256: [u8; 32],
    pub dma_cost_revision: u8,
    pub decoder_timing_revision: u8,
}

impl ResolvedNgcdSettings {
    #[must_use]
    pub fn from_system(system: &System<Ngcd>, firmware_class: NgcdFirmwareClass) -> Self {
        let profile = system.ngcd_profile();
        let system_sha256 = system.ngcd_firmware_identity().system_sha256;
        Self {
            profile,
            firmware_class,
            speed: system.ngcd_speed(),
            protection: system.ngcd_protection_mode(),
            qualified_speeds: qualified_speeds(profile.board, system_sha256),
            native_only_reason: native_only_reason(profile.board, system_sha256),
            protection_rules_sha256: system.ngcd_protection_rules_digest(),
            dma_cost_revision: system.ngcd_dma_cost_revision(),
            decoder_timing_revision: DECODER_TIMING_REVISION,
        }
    }

    /// Display label for the resolved speed, annotating above-native rates per ADR-0016.
    #[must_use]
    pub fn speed_label(&self) -> String {
        let base = self.speed.label(self.profile.board);
        if self.speed.is_enhanced() && !self.speed.flow_controlled() {
            format!("{base} ({SPEED_QUALIFICATION_LABEL})")
        } else {
            base.into()
        }
    }

    /// Check ADR-0005 / ADR-0016 admission for `Hardcore`, `Ranked`, or `Verify`.
    /// Returns the exact disqualifying reason when refused, or `None` when eligible.
    #[must_use]
    pub const fn claim_refusal_reason(&self, _claim: IntegrityClaim) -> Option<&'static str> {
        if self.speed.is_enhanced() {
            return Some(SPEED_CLAIM_REFUSAL);
        }
        if self.protection.bypass_enabled() {
            return Some(HARDCORE_PROTECTION_NOTICE);
        }
        match self.firmware_class {
            NgcdFirmwareClass::Stock => None,
            NgcdFirmwareClass::Universe => Some(UNIVERSE_CLAIM_REFUSAL),
            NgcdFirmwareClass::DiagnosticOverride => Some(DIAGNOSTIC_CLAIM_REFUSAL),
        }
    }

    /// Build the shared desktop/libretro option schema for this resolved board/BIOS row.
    #[must_use]
    pub fn option_schema(&self) -> (Vec<OptionCategory>, Vec<OptionDef>) {
        let categories = vec![OptionCategory {
            key: "general".into(),
            label: "General".into(),
            description:
                "Emulated CD drive data rate and copy-protection handling (changes require reboot)."
                    .into(),
        }];
        let mut defs = [
            ngcd_speed_option(
                Some(self.profile.board),
                self.qualified_speeds.iter().copied(),
                self.native_only_reason,
            ),
            ngcd_protection_option(),
        ];
        for (def, enhanced) in defs
            .iter_mut()
            .zip([self.speed.is_enhanced(), self.protection.bypass_enabled()])
        {
            if enhanced {
                def.enhancement = Some(EnhancementClass::MachineAltering);
            }
        }
        (categories, Vec::from(defs))
    }
}

/// Shared drive controls. Append the Fast group independently of qualification.
#[must_use]
pub fn ngcd_speed_option(
    board: Option<Board>,
    qualified: impl IntoIterator<Item = CdSpeed>,
    native_only: Option<&str>,
) -> OptionDef {
    let values = qualified
        .into_iter()
        .chain(CdSpeed::FLOW_CONTROLLED)
        .map(|speed| {
            let label = board.map_or_else(
                || match speed {
                    CdSpeed::Native => "Native".into(),
                    CdSpeed::Max => "As fast as possible".into(),
                    speed if speed.flow_controlled() => {
                        format!("{} (Fast)", speed.key().replace('x', "×"))
                    }
                    _ => speed.key().replace('x', "×"),
                },
                |board| speed.label(board).into(),
            );
            OptionValue {
                key: speed.key().into(),
                label,
            }
        })
        .collect();
    let qualification = native_only.map_or_else(
        || format!("1.25× and 1.5× are {SPEED_QUALIFICATION_LABEL}."),
        String::from,
    );
    let description = format!(
        "{NGCD_FAST_CD_WARNING} {qualification} Hardcore, Ranked and Verify require Native."
    );
    OptionDef {
        key: NGCD_SPEED_OPTION_KEY.into(),
        label: "CD speed".into(),
        description,
        category: Some("general".into()),
        values,
        default: CdSpeed::Native.key().into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

#[must_use]
pub fn ngcd_protection_option() -> OptionDef {
    OptionDef {
        key: NGCD_PROTECTION_OPTION_KEY.into(),
        label: "Copy protection".into(),
        description: format!(
            "Off helps copies and homebrew boot. On enforces the console's copy-protection checks. {HARDCORE_PROTECTION_NOTICE} Ranked and Verify also require Protection On."
        ),
        category: Some("general".into()),
        values: [
            (ProtectionMode::Off, "Off (default)"),
            (ProtectionMode::On, "On"),
        ]
        .into_iter()
        .map(|(mode, label)| OptionValue {
            key: mode.key().into(),
            label: label.into(),
        })
        .collect(),
        default: ProtectionMode::Off.key().into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

/// Immutable replay/peer compatibility plus the card at cold boot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NgcdReplayIdentity {
    pub machine: [u8; 16],
    pub behaviour_epoch: u32,
    pub schema: u64,
    pub manifest: Box<[[u8; 32]]>,
    pub initial_card_sha256: [u8; 32],
    pub initial_disc: Option<u8>,
    pub speed: CdSpeed,
    pub protection: ProtectionMode,
    pub protection_rules_sha256: [u8; 32],
    pub dma_cost_revision: u8,
    pub decoder_timing_revision: u8,
    pub firmware_class: NgcdFirmwareClass,
}

#[allow(clippy::struct_excessive_bools)]
pub struct NgcdSession {
    pub(crate) system: System<Ngcd>,
    pub(crate) states: Box<state::States>,
    /// The recovery point of a run that cannot use the mirror of the history.
    pub(crate) recovery: Option<Box<Slot<NgcdMachine>>>,
    /// Endpoint check for an armed run, allocated on the first one.
    endpoint: Option<Box<Slot<NgcdMachine>>>,
    pub(crate) debug: NeoDebugger,
    prediction: Option<Box<Prediction>>,
    run_ahead: Option<NonZeroU8>,
    picture: Picture,
    pcm: Pcm,
    profiling: Option<Callbacks>,
    digests: Option<FrameDigests>,
    saves: SaveRam,
    card_detached: bool,
    card_notice: bool,
    confirmable: Option<Time>,
    speculative: bool,
    identity: NgcdReplayIdentity,
    settings: ResolvedNgcdSettings,
    option_categories: Vec<OptionCategory>,
    option_defs: Vec<OptionDef>,
    pub(crate) integrity_claim: Option<IntegrityClaim>,
    pub(crate) cold_boot_invalidated: bool,
    claim_ended_reason: Option<&'static str>,
    initial_card: Box<[u8]>,
    info: CoreInfo,
    caps: SessionCaps,
    ports: [PortDevice; 1],
}

pub fn ngcd_default_hypotheses() -> impl Iterator<Item = &'static str> {
    fired_video_hack_titles(top_core::ngcd::DEFAULT_HYPOTHESES.bits()).map(|(_, title)| title)
}

pub const NGCD_RUN_AHEAD_KEY: &str = "ngcd_run_ahead";

impl top_core::DiagnosticMachine for NgcdSession {
    fn set_diagnostics(&mut self, enabled: bool) {
        self.system.set_diagnostics(enabled);
    }

    fn suspend_diagnostics(&mut self, suspended: bool) {
        self.system.suspend_diagnostics(suspended);
    }

    fn drain_diagnostics(&mut self, sink: &mut dyn FnMut(top_core::DiagnosticEvent)) -> u64 {
        self.system.drain_diagnostics(sink)
    }

    fn diagnostic_drive(&self) -> Option<top_core::DriveStatus> {
        self.system.diagnostic_drive()
    }
}

impl NgcdSession {
    /// Boot a native session with firmware and media already admitted by the host.
    ///
    /// # Errors
    /// Rejects an invalid starting disc or manifest.
    pub fn boot(
        profile: Profile,
        firmware: top_core::ngcd::Firmware,
        card: Option<&[u8; CARD_LEN]>,
        discs: Box<[top_core::ngcd::Disc]>,
        inserted: Option<u8>,
    ) -> Result<Self, top_core::StateError> {
        System::ngcd_boot_with_media(profile, firmware, card, NonZeroU64::MIN, discs, inserted)
            .map(Self::from_ngcd_system)
    }

    /// Boot with the host's resolved drive options and physical region override.
    ///
    /// # Errors
    /// Rejects unavailable drive speeds and invalid starting discs or manifests.
    pub fn boot_with_options(
        profile: Profile,
        firmware: top_core::ngcd::Firmware,
        card: Option<&[u8; CARD_LEN]>,
        discs: Box<[top_core::ngcd::Disc]>,
        inserted: Option<u8>,
        options: top_core::ngcd::NgcdOptions,
        strap_override: bool,
    ) -> Result<Self, top_core::ngcd::NgcdBootError> {
        let system = System::ngcd_boot_with_options(
            profile,
            firmware,
            card,
            NonZeroU64::MIN,
            discs,
            inserted,
            options,
        )?;
        Ok(if strap_override {
            Self::from_ngcd_system_with_firmware_class(
                system,
                NgcdFirmwareClass::DiagnosticOverride,
            )
        } else {
            Self::from_ngcd_system(system)
        })
    }

    /// Construct a session from a freshly booted board and its loaded profile card,
    /// deriving the ADR-0016 firmware admission class from `(board, normalized system_sha256)`.
    #[must_use]
    pub fn from_ngcd_system(system: System<Ngcd>) -> Self {
        let derived = top_core::ngcd::classify_firmware(
            system.ngcd_profile().board,
            system.ngcd_firmware_identity().system_sha256,
        );
        Self::from_ngcd_system_with_firmware_class(system, derived)
    }

    /// Construct a session from a freshly booted board with an explicit firmware class
    /// for ADR-0005 integrity admission. A recognized Universe BIOS hash is always
    /// classified as `NgcdFirmwareClass::Universe` even if the caller passes `Stock`.
    #[must_use]
    pub fn from_ngcd_system_with_firmware_class(
        system: System<Ngcd>,
        firmware_class: NgcdFirmwareClass,
    ) -> Self {
        let derived = top_core::ngcd::classify_firmware(
            system.ngcd_profile().board,
            system.ngcd_firmware_identity().system_sha256,
        );
        let firmware_class = if derived == NgcdFirmwareClass::Universe {
            NgcdFirmwareClass::Universe
        } else {
            firmware_class
        };
        let initial_card: Box<[_]> = system.ngcd_card().into();
        let (machine, behaviour_epoch, schema) = system.ngcd_state_identity();
        let settings = ResolvedNgcdSettings::from_system(&system, firmware_class);
        let (option_categories, option_defs) = settings.option_schema();
        let identity = NgcdReplayIdentity {
            machine,
            behaviour_epoch,
            schema,
            manifest: system.ngcd_media_manifest().collect(),
            initial_card_sha256: Sha256::digest(&initial_card).into(),
            initial_disc: system.ngcd_tray().1,
            speed: settings.speed,
            protection: settings.protection,
            protection_rules_sha256: settings.protection_rules_sha256,
            dma_cost_revision: settings.dma_cost_revision,
            decoder_timing_revision: settings.decoder_timing_revision,
            firmware_class,
        };
        let mut debug = NeoDebugger::default();
        debug.exec.obs.ngcd = Some(capture::Capture::new(system.cut()));
        Self {
            states: Box::new(state::States::new(&system)),
            recovery: None,
            endpoint: None,
            debug,
            saves: SaveRam::new(&initial_card),
            initial_card,
            system,
            prediction: None,
            run_ahead: None,
            picture: Picture::new(),
            pcm: Pcm {
                first: 0,
                frames: Vec::with_capacity(crate::system::PCM),
                complete: true,
            },
            profiling: None,
            digests: None,
            card_detached: false,
            card_notice: false,
            confirmable: None,
            speculative: false,
            identity,
            settings,
            option_categories,
            option_defs,
            integrity_claim: None,
            cold_boot_invalidated: false,
            claim_ended_reason: None,
            info: CoreInfo {
                name: "TopEmu · Neo Geo CD".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Neo Geo CD".into()],
                content_types: vec!["disc".into()],
            },
            caps: SessionCaps {
                timestamped_input: true,
                determinism_claim: true,
                preserves_state_on_load_failure: true,
                ..SessionCaps::default()
            },
            ports: [PortDevice {
                id: JOYPAD,
                label: "Neo Geo Pad".into(),
            }],
        }
    }

    #[must_use]
    pub const fn resolved_settings(&self) -> &ResolvedNgcdSettings {
        &self.settings
    }

    #[must_use]
    pub fn protection_status(&self) -> ProtectionStatus {
        self.system.ngcd_protection_status()
    }

    #[must_use]
    pub const fn active_integrity_claim(&self) -> Option<IntegrityClaim> {
        self.integrity_claim
    }

    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.integrity_claim.is_some()
    }

    #[must_use]
    pub const fn claim_ended_reason(&self) -> Option<&'static str> {
        self.claim_ended_reason
    }

    /// Delegate to [`Self::enter_integrity_claim`] with
    /// [`IntegrityClaim::Hardcore`] or [`Self::leave_integrity_claim`].
    ///
    /// # Errors
    /// Same as [`Self::enter_integrity_claim`].
    pub fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            if self.integrity_claim.is_some() {
                return Ok(());
            }
            self.enter_integrity_claim(IntegrityClaim::Hardcore)
        } else {
            self.leave_integrity_claim();
            Ok(())
        }
    }

    /// Admit an ADR-0005 integrity claim (`Hardcore`, `Ranked`, or `Verify`).
    ///
    /// # Errors
    /// Refuses above-native speed, Protection Off (even with zero firings),
    /// Universe or diagnostic firmware overrides, unavailable protection evidence,
    /// or a non-cold-boot timeline.
    pub fn enter_integrity_claim(&mut self, claim: IntegrityClaim) -> Result<(), DebugError> {
        if let Some(reason) = self.settings.claim_refusal_reason(claim) {
            return Err(DebugError::IntegrityOption(reason));
        }
        if self
            .system
            .ngcd_protection_status()
            .any_evidence_unavailable()
        {
            return Err(DebugError::IntegrityOption(
                EVIDENCE_UNAVAILABLE_CLAIM_REFUSAL,
            ));
        }
        if self.cold_boot_invalidated || self.cut().edge != 0 {
            return Err(DebugError::IntegrityRequiresColdBoot);
        }
        crate::execution::admit_without_run_ahead(self, claim, |s| &mut s.run_ahead)?;
        self.integrity_claim = Some(claim);
        self.claim_ended_reason = None;
        self.prediction = None;
        self.states.rewind = None;
        self.system.ngcd_clear_hold_68000();
        self.system
            .ngcd_set_ym2610_preview_mix(top_core::ngcd::StemMask::ALL, false);
        self.debug.ym2610_mix = top_host_api::Ym2610MixControl::default();
        self.debug.reset();
        Ok(())
    }

    pub fn leave_integrity_claim(&mut self) {
        if self.integrity_claim.take().is_some() {
            self.cold_boot_invalidated = true;
        }
    }

    #[must_use]
    pub const fn cut(&self) -> Time {
        self.system.cut()
    }

    #[must_use]
    pub const fn ticks_per_second(&self) -> NonZeroU64 {
        TICKS_PER_SECOND
    }

    #[must_use]
    pub fn profile(&self) -> Profile {
        self.system.ngcd_profile()
    }

    #[must_use]
    pub const fn replay_identity(&self) -> &NgcdReplayIdentity {
        &self.identity
    }

    #[must_use]
    pub fn initial_card(&self) -> &[u8] {
        &self.initial_card
    }

    #[must_use]
    pub fn card(&self) -> &[u8] {
        self.system.ngcd_card()
    }

    /// Apply a frontend-owned `SAVE_RAM` image without confirming a durable write.
    /// Ignored while an integrity claim is active.
    pub fn import_libretro_card(&mut self, bytes: &[u8; CARD_LEN]) {
        if self.integrity_claim.is_some() {
            return;
        }
        if !self.card_detached && self.card() != bytes {
            self.system.import_ngcd_card(bytes);
            self.debug.reset_ngcd_capture(self.cut());
            if self.cut().edge != 0 {
                self.cold_boot_invalidated = true;
            }
        }
    }

    /// Restore a frontend state using the frontend's current primary card.
    ///
    /// # Errors
    /// Refuses invalid or incompatible states before altering the card or timeline.
    pub fn load_libretro_state(
        &mut self,
        ctx: StateContext,
        bytes: &[u8],
        primary: &[u8; CARD_LEN],
    ) -> Result<(), StateError> {
        self.load_bytes_with_primary(ctx, bytes, Some(primary))
    }

    #[must_use]
    pub fn persisted_save(&self) -> &[u8] {
        &self.saves.persisted
    }

    #[must_use]
    pub fn primary_card(&self) -> &[u8] {
        &self.saves.confirmed
    }

    #[must_use]
    pub const fn card_detached(&self) -> bool {
        self.card_detached
    }

    /// Keep all future card writes private after a user restore or store conflict.
    pub fn detach_card(&mut self) {
        if !self.card_detached {
            self.card_detached = true;
            self.card_notice = true;
        }
    }

    /// Deliver the notice even when the host is paused at a load or save conflict.
    pub fn take_card_notice(&mut self) -> Option<Effect> {
        core::mem::take(&mut self.card_notice).then(|| Effect {
            time: self.cut(),
            source: SourceId(0),
            ordinal: 0,
            kind: EffectKind::Message(Message {
                text: "The memory card is private to this session. Card progress is kept in savestates. Reopen the console to resume the shared card.".into(),
                duration_ms: 6_000,
                priority: 1,
                level: MessageLevel::Warn,
                target: MessageTarget::All,
                kind: MessageType::Notification,
                progress: -1,
            }),
        })
    }

    /// Confirm the current completed field, including a replay accepted by the host.
    pub fn confirm_card(&mut self) -> bool {
        if self.card_detached || self.confirmable != Some(self.cut()) {
            return false;
        }
        self.saves.confirm(self.system.ngcd_card());
        true
    }

    pub fn save_write(&mut self) -> Option<&SaveWrite> {
        if self.card_detached {
            return None;
        }
        self.saves.offer()
    }

    pub fn acknowledge_save(&mut self, id: u64, ack: WriteAck) -> bool {
        self.saves.acknowledge(id, ack)
    }

    /// Queue a native input on the NGCD grid in acceptance order.
    ///
    /// # Errors
    /// Refuses past or foreign ticks, a full queue, or invalid controls/media.
    pub fn submit_input(&mut self, at: Time, input: Input) -> Result<(), EventError> {
        self.system.submit_ngcd(at, input).map_err(event_error)
    }

    #[must_use]
    pub fn tray(&self) -> (bool, Option<u8>) {
        self.system.ngcd_tray()
    }

    #[must_use]
    pub fn requested_tray(&self) -> (bool, Option<u8>) {
        self.system.ngcd_requested_tray()
    }

    #[must_use]
    pub fn presentation(&self) -> NgcdPresentation<'_> {
        NgcdPresentation {
            digital: self.system.ngcd_video(),
        }
    }

    #[must_use]
    pub fn retained_picture(&self) -> Option<FrameRef<'_>> {
        self.picture.frame()
    }

    #[must_use]
    pub const fn digests(&self) -> Option<FrameDigests> {
        self.digests
    }

    #[must_use]
    pub fn fired_hypotheses(&self) -> u32 {
        self.system.ngcd_fired_hacks().bits()
    }

    /// Select a run-ahead depth, or `None` to disable prediction. Non-zero
    /// depths are ignored while an integrity claim is active; the
    /// `NGCD_RUN_AHEAD_KEY` host event returns `Err(EventError::Refused)`.
    pub fn set_run_ahead(&mut self, depth: Option<NonZeroU8>) {
        if depth.is_some() && self.integrity_claim.is_some() {
            return;
        }
        self.run_ahead = depth;
        self.recovery = None;
        if depth.is_none() {
            self.prediction = None;
        }
    }

    /// The author's names and source lines for both CPUs, shown by the debugger
    /// (T-NEO-DBG8). Display data: the machine never reads them.
    pub fn symbols(&mut self) -> &mut top_probe::symbols::Symbols {
        &mut self.debug.symbols
    }

    /// Install host profiling callbacks outside saved state.
    pub fn set_profiling(&mut self, hooks: Option<Callbacks>) {
        self.profiling = hooks;
    }

    #[allow(clippy::too_many_lines)] // Keep field execution and output publication together.
    fn advance_field(&mut self, ctl: RunControl, sink: &mut dyn AudioSink) -> RunOutcome {
        let cut = self.cut();
        let Some(target) = next_field(cut) else {
            return RunOutcome::Stopped(stopped(cut, cut));
        };
        let start = target.edge - Grid::FIELD;
        let first = start.div_ceil(Grid::OUTPUT_PAIR);
        if self.pcm.first != first {
            self.pcm.first = first;
            self.pcm.frames.clear();
            self.pcm.complete = cut.edge == start;
        }
        self.confirmable = None;
        self.speculative |= ctl.phase == ExecutionPhase::Speculative;
        self.digests = None;
        self.picture.info = None;
        let has_preview = self.system.ngcd_has_preview_mix();
        let mut audio = OutputAudio {
            capture: &mut self.pcm,
            sink: (ctl.audio && !has_preview).then_some(&mut *sink),
        };
        let recovery = recovery_point(
            &mut self.states.rewind,
            &mut self.recovery,
            &self.system,
            !self.speculative,
        );
        let played = if self.debug.armed() {
            let endpoint = self
                .endpoint
                .get_or_insert_with(|| Box::new(self.system.slot()));
            debug_play(
                &mut self.system,
                &mut self.debug,
                (recovery, endpoint),
                target,
                &mut audio,
            )
        } else {
            play(
                &mut self.system,
                recovery,
                target,
                &mut audio,
                self.profiling,
            )
        };
        if let Some((first, frames)) = self.system.ngcd_take_preview_audio()
            && ctl.audio
        {
            sink.push(PcmBatch {
                first,
                frames: &frames,
                rate: PCM_RATE,
            });
        }
        // A debugger stop on the field's last edge still finishes the field.
        let mut stop = played.err();
        if let Some(reason) = &mut stop {
            if reason.cut != target || reason.stops.is_empty() || !reason.device_errors.is_empty() {
                return RunOutcome::Stopped(stop.unwrap());
            }
            reason.field_finalized = true;
        }
        if self.integrity_claim.is_some()
            && self
                .system
                .ngcd_protection_status()
                .any_evidence_unavailable()
        {
            self.integrity_claim = None;
            self.cold_boot_invalidated = true;
            self.claim_ended_reason = Some(EVIDENCE_UNAVAILABLE_CLAIM_REFUSAL);
        }
        let info = field_info(target);
        let digital = self.system.ngcd_video();
        {
            let _output = self.profiling.map(|hooks| hooks.scope(Stage::NgcdOutput));
            self.digests = self.pcm.digest().map(|aud1| FrameDigests {
                vid2: digital.digest(),
                aud1,
            });
            if ctl.video {
                self.picture.render(digital, info);
            }
        }
        if !self.speculative {
            self.confirmable = Some(target);
        }
        if ctl.phase == ExecutionPhase::Retained {
            self.confirm_card();
        }
        if ctl.phase == ExecutionPhase::Retained
            && self.integrity_claim.is_none()
            && self.debug.has_freezes()
        {
            let cut = self.cut();
            self.debug.apply_freezes(&mut self.system, cut);
        }
        let boundary = self.debug.field_boundary(&self.system, target, info.index);
        if !boundary.is_empty() {
            let reason = stop.get_or_insert_with(|| stopped(target, target));
            reason.stops.extend(boundary);
            reason.field_finalized = true;
        }
        stop.map_or(RunOutcome::FrameDone, |mut reason| {
            reason.step_pending = self.debug.step_pending();
            RunOutcome::Stopped(reason)
        })
    }

    fn predict(&mut self, depth: NonZeroU8) -> bool {
        let prediction = self.prediction.get_or_insert_with(|| {
            Box::new(Prediction {
                slot: None,
                picture: Picture::new(),
            })
        });
        // One hidden field starts at the confirmed cut, so its recovery point is
        // that cut too, and one slot serves both. A further field starts at a
        // hidden cut, which the mirror must not hold (ADR-0071 M1).
        let one = depth.get() == 1;
        let point = recovery_point(
            &mut self.states.rewind,
            &mut self.recovery,
            &self.system,
            one,
        );
        let mut confirmed = if one {
            prediction.slot = None;
            None
        } else {
            let slot = prediction.slot.get_or_insert_with(|| self.system.slot());
            Some(slot)
        };
        let slot = confirmed.as_deref_mut().unwrap_or(&mut *point);
        if self.system.save(slot).is_err() {
            return false;
        }
        self.system.suspend_diagnostics(true);
        let complete = (0..depth.get()).all(|_| {
            next_field(self.system.cut()).is_some_and(|target| {
                matches!(
                    self.system.run_until(&mut Play, target, &mut *point),
                    top_core::RunOutcome::Reached(cut) if cut == target
                )
            })
        });
        if complete {
            prediction
                .picture
                .render(self.system.ngcd_video(), field_info(self.system.cut()));
        }
        self.system
            .load(confirmed.unwrap_or(point))
            .expect("restore native NGCD prediction");
        self.system.suspend_diagnostics(false);
        complete
    }

    pub(crate) fn restored_timeline(&mut self) {
        self.system.ngcd_clear_hold_68000();
        self.debug.loaded();
        self.debug.reset_ngcd_capture(self.cut());
        self.confirmable = None;
        self.speculative = false;
        self.digests = None;
        self.pcm.first = u64::MAX;
        self.picture.info = None;
        if self.slot_ready() {
            self.picture
                .render(self.system.ngcd_video(), field_info(self.cut()));
        }
    }
}

impl CoreSession for NgcdSession {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(top_host_api::ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }
    fn caps(&self) -> &SessionCaps {
        &self.caps
    }
    fn av_info(&self) -> AvInfo {
        AvInfo {
            width: WIDTH,
            height: HEIGHT,
            max_width: WIDTH,
            max_height: HEIGHT,
            aspect: ASPECT,
            fps: FPS,
            sample_rate: PCM_RATE,
        }
    }
    fn options(&mut self) -> &mut dyn OptionSet {
        self
    }
    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }
    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        Some(self)
    }
    fn memory(&self) -> &dyn MemoryMap {
        self
    }
    fn levels(&self) -> Option<&[Level]> {
        None
    }
    fn probe(&mut self) -> Option<&mut dyn Probe> {
        if self.integrity_mode() {
            None
        } else {
            Some(self)
        }
    }
    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        let at = ev.at.unwrap_or(self.cut());
        match ev.kind {
            HostEventKind::Pad { port, buttons } => {
                let port = u8::try_from(port).map_err(|_| EventError::Unsupported)?;
                let (pressed, start_select) = pad_bits(buttons);
                self.system
                    .submit_ngcd_pad(at, port, pressed, start_select)
                    .map_err(event_error)
            }
            HostEventKind::Option { key, value } if key == NGCD_RUN_AHEAD_KEY => {
                let depth = match value.as_str() {
                    "0" => None,
                    "1" => NonZeroU8::new(1),
                    "2" => NonZeroU8::new(2),
                    _ => return Err(EventError::Unsupported),
                };
                if depth.is_some() && self.integrity_claim.is_some() {
                    return Err(EventError::Refused);
                }
                self.set_run_ahead(depth);
                Ok(())
            }
            HostEventKind::Reset(ResetKind::Soft) => self.submit_input(at, Input::Reset),
            HostEventKind::DiscEjected(open) => self.submit_input(at, Input::TrayOpen(open)),
            HostEventKind::DiscIndex(index) => self.submit_input(
                at,
                Input::Insert(u8::try_from(index).map_err(|_| EventError::Unsupported)?),
            ),
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        let result = self.advance_field(ctl, out.audio);
        let retained = result == RunOutcome::FrameDone && ctl.phase == ExecutionPhase::Retained;
        if retained && let Some(notice) = self.take_card_notice() {
            out.effects.stage(notice);
        }
        let prediction = ctl.video
            && retained
            && self.integrity_claim.is_none()
            && self.run_ahead.is_some_and(|depth| self.predict(depth));
        let frame = if prediction {
            self.prediction
                .as_ref()
                .and_then(|prediction| prediction.picture.frame())
        } else {
            self.retained_picture()
        };
        out.video = frame.map_or(VideoOut::None, VideoOut::Software);
        result
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        self.save_bytes(ctx, sink)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        let StateSource::Bytes(input) = src else {
            return Err(StateError::Unsupported);
        };
        self.load_bytes(ctx, input)
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, kind: ResetKind) -> Result<(), EventError> {
        self.push_event(HostEvent {
            at: None,
            kind: HostEventKind::Reset(kind),
        })
    }

    fn integrity(&self) -> IntegrityReport {
        let mut options = vec![
            (
                NGCD_SPEED_OPTION_KEY.into(),
                self.settings.speed.key().into(),
            ),
            (
                NGCD_PROTECTION_OPTION_KEY.into(),
                self.settings.protection.key().into(),
            ),
            (
                "ngcd_firmware_class".into(),
                self.settings.firmware_class.as_str().into(),
            ),
            (
                "ngcd_dma_cost_revision".into(),
                format!("{}", self.settings.dma_cost_revision),
            ),
        ];
        if self
            .system
            .ngcd_protection_status()
            .any_evidence_unavailable()
        {
            options.push((
                "ngcd_protection_evidence_unavailable".into(),
                format!(
                    "0x{:02x}",
                    self.system.ngcd_protection_status().unavailable_layers
                ),
            ));
        }
        let mut enhancements = Vec::new();
        if self.settings.speed.is_enhanced() || self.settings.protection.bypass_enabled() {
            enhancements.push(EnhancementClass::MachineAltering);
        }
        IntegrityReport {
            options,
            hacks: fired_video_hack_titles(self.system.ngcd_configured_hacks().bits())
                .map(|(key, _)| key.into())
                .collect(),
            enhancements,
        }
    }
}

impl OptionSet for NgcdSession {
    fn categories(&self) -> &[OptionCategory] {
        &self.option_categories
    }
    fn schema(&self) -> &[OptionDef] {
        &self.option_defs
    }
    fn value(&self, key: &str) -> Option<&str> {
        match key {
            NGCD_SPEED_OPTION_KEY => Some(self.settings.speed.key()),
            NGCD_PROTECTION_OPTION_KEY => Some(self.settings.protection.key()),
            _ => None,
        }
    }
}

impl PortSet for NgcdSession {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if port < 2 { &self.ports } else { &[] }
    }

    fn device(&self, port: u32) -> Option<u32> {
        (port < 2).then_some(JOYPAD)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }
}

impl MediaControl for NgcdSession {
    fn ejected(&self) -> bool {
        self.tray().0
    }
    fn image_count(&self) -> u32 {
        u32::try_from(self.identity.manifest.len()).unwrap()
    }
    fn image_index(&self) -> u32 {
        self.tray().1.map_or(self.image_count(), u32::from)
    }

    fn set_ejected(&mut self, ejected: bool) -> Result<(), ControlError> {
        self.submit_input(self.cut(), Input::TrayOpen(ejected))
            .map_err(control_error)
    }

    fn set_image_index(&mut self, index: u32) -> Result<(), ControlError> {
        self.submit_input(
            self.cut(),
            Input::Insert(u8::try_from(index).map_err(|_| ControlError::Invalid)?),
        )
        .map_err(control_error)
    }
}

impl MemoryMap for NgcdSession {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        const CARD: MemoryDescriptor = MemoryDescriptor {
            space: AddressSpace(u32::from_be_bytes(*b"CARD")),
            start: 0,
            len: CARD_LEN as u64,
            read_only: true,
            big_endian: false,
        };
        &[CARD]
    }
    fn view(&self, region: usize) -> Option<&[u8]> {
        (region == 0).then(|| self.primary_card())
    }
}

struct Prediction {
    /// The confirmed cut, while more than one hidden field runs.
    slot: Option<Slot<NgcdMachine>>,
    picture: Picture,
}

struct Picture {
    pixels: Vec<[u8; 4]>,
    info: Option<FieldInfo>,
}

impl Picture {
    fn new() -> Self {
        Self {
            pixels: vec![[0; 4]; (WIDTH * HEIGHT) as usize],
            info: None,
        }
    }

    fn render(&mut self, digital: top_core::ngcd::Surface<'_>, info: FieldInfo) {
        for (dst, pixel) in self
            .pixels
            .iter_mut()
            .zip((NgcdPresentation { digital }).colors())
        {
            *dst = pixel.to_ne_bytes();
        }
        self.info = Some(info);
    }

    fn frame(&self) -> Option<FrameRef<'_>> {
        Some(FrameRef {
            pixels: self.pixels.as_flattened(),
            width: WIDTH,
            height: HEIGHT,
            pitch: WIDTH * 4,
            format: PixelFormat::Xrgb8888,
            aspect: ASPECT,
            field: Some(self.info.as_ref()?),
        })
    }
}

fn next_field(cut: Time) -> Option<Time> {
    (cut.edge / Grid::FIELD + 1)
        .checked_mul(Grid::FIELD)
        .map(Time::ngcd)
}

const fn field_info(end: Time) -> FieldInfo {
    FieldInfo {
        index: end.edge / Grid::FIELD - 1,
        start: Time::ngcd(end.edge - Grid::FIELD),
        end,
        parity: Parity::Progressive,
        aligned: true,
        start_cut: None,
        complete: true,
        standard: VideoStandard::Ntsc,
        aperture: Aperture::FullRaster,
    }
}

fn play(
    system: &mut System<Ngcd>,
    recovery: &mut Slot<NgcdMachine>,
    target: Time,
    audio: &mut impl av::AudioSink,
    profiling: Option<Callbacks>,
) -> Result<(), StopReason> {
    let outcome = if let Some(hooks) = profiling {
        let _core = hooks.scope(Stage::Scheduler);
        if let Some(callbacks) = hooks.sampling {
            let state = SampleState::new(callbacks);
            let outcome = system.run_ngcd_with_audio(
                &mut ProfiledPlay(state.hooks()),
                target,
                recovery,
                audio,
            );
            state.finish();
            outcome
        } else {
            system.run_ngcd_with_audio(&mut ProfiledPlay(hooks), target, recovery, audio)
        }
    } else {
        system.run_ngcd_with_audio(&mut Play, target, recovery, audio)
    };
    settle(system, target, outcome)
}

/// Run to `target` on the stoppable path while a rule or step is armed.
fn debug_play(
    system: &mut System<Ngcd>,
    debug: &mut NeoDebugger,
    (recovery, endpoint): (&mut Slot<NgcdMachine>, &mut Slot<NgcdMachine>),
    target: Time,
    audio: &mut impl av::AudioSink,
) -> Result<(), StopReason> {
    use top_core::RunOutcome::{DeviceStopped, MediaFault, Reached, Stopped};
    debug.observe_from(system, system.cut());
    debug.exec.stopping = true;
    let outcome =
        system.run_ngcd_stoppable_with_audio(&mut debug.exec, target, recovery, endpoint, audio);
    let retained = matches!(
        outcome,
        Reached(_) | Stopped { .. } | DeviceStopped { .. } | MediaFault { .. }
    );
    debug.finish_run(system, system.cut(), retained);
    let (mut reason, stops) = match outcome {
        Stopped { cut, stops } => (stopped(cut, target), stops),
        DeviceStopped { cut, errors, stops } => {
            (crate::md::device_stop(cut, target, errors), stops)
        }
        other => return settle(system, target, other),
    };
    debug.project(system, stops, &mut reason);
    Err(reason)
}

fn settle<R>(
    system: &System<Ngcd>,
    target: Time,
    outcome: top_core::RunOutcome<R>,
) -> Result<(), StopReason> {
    use top_core::RunOutcome::{DeviceStopped, MediaFault, Reached, UnknownHardware};
    let stop = match outcome {
        Reached(cut) if cut == target => return Ok(()),
        DeviceStopped { cut, errors, .. } => crate::md::device_stop(cut, target, errors),
        MediaFault { cut, fault } => StopReason {
            device_errors: vec![DeviceFault {
                source: SourceId::MEDIA,
                code: fault.code,
                diagnostics: vec![Diagnostic::Media {
                    frame: fault.frame,
                    container: fault.container,
                    path: fault.path,
                    reason: fault.reason,
                }],
            }],
            ..stopped(cut, target)
        },
        UnknownHardware { cut, evidence } => StopReason {
            device_errors: vec![DeviceFault {
                source: SourceId(0),
                code: 0,
                diagnostics: vec![Diagnostic::Evidence(evidence)],
            }],
            ..stopped(cut, target)
        },
        _ => stopped(system.cut(), target),
    };
    Err(stop)
}

struct OutputAudio<'a> {
    capture: &'a mut Pcm,
    sink: Option<&'a mut dyn AudioSink>,
}

impl av::AudioSink for OutputAudio<'_> {
    fn push(&mut self, batch: av::PcmBatch<'_>) {
        if let Some(sink) = &mut self.sink {
            sink.push(PcmBatch {
                first: batch.first,
                frames: batch.frames,
                rate: PCM_RATE,
            });
        }
        self.capture.push(batch);
    }
}

const fn event_error(error: SubmitError) -> EventError {
    match error {
        SubmitError::Past => EventError::Past,
        SubmitError::Full => EventError::Full,
        SubmitError::Invalid => EventError::Unsupported,
    }
}

const fn control_error(error: EventError) -> ControlError {
    match error {
        EventError::Unsupported => ControlError::Invalid,
        _ => ControlError::Refused,
    }
}

fn pad_bits(buttons: u16) -> (u8, u8) {
    // RETRO_DEVICE_ID_JOYPAD order, mapped by button label.
    let mut pressed = 0;
    for (wire, id) in [4, 5, 6, 7, 8, 0, 1, 9].into_iter().enumerate() {
        pressed |= (u8::from(buttons & (1 << id) != 0)) << wire;
    }
    (
        pressed,
        u8::from(buttons & 8 != 0) | (u8::from(buttons & 4 != 0) << 1),
    )
}
