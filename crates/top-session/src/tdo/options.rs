// SPDX-License-Identifier: MPL-2.0
//! 3DO ADR-0005 option schema, replay identity, and integrity claim policy (ADR-0026).

use alloc::{format, vec, vec::Vec};
use top_core::{
    System,
    tdo::{
        Tdo, TdoCdSpeed, TdoCdSpeedQualification, TdoCelSpeed, TdoClockMultiplier, TdoConfig,
        TdoDisc, TdoExecutionProfile, TdoFirmware, TdoFirmwareClass, TdoProfile, prelude::*,
        tdo_cd_speed_qualification,
    },
};
use top_enhance::Scale;
use top_host_api::{EnhancementClass, EventError, OptionCategory, OptionDef, OptionValue};

use crate::IntegrityClaim;

/// Stable option key for 3DO flow-controlled CD speed (ADR-0026).
pub const TDO_CD_SPEED_KEY: &str = "tdo_cd_speed";
/// Stable option key for 3DO ARM60 + bus clock multiplier (ADR-0026).
pub const TDO_ARM_CLOCK_KEY: &str = "tdo_arm_clock";
/// Stable option key for 3DO MADAM CEL timing policy (ADR-0026).
pub const TDO_CEL_SPEED_KEY: &str = "tdo_cel_speed";
/// Stable option key for higher-internal-resolution 3DO CEL rendering (ADR-0044).
pub const TDO_CEL_RESOLUTION_KEY: &str = "tdo_cel_resolution";

/// Key of the execution profile in the settings and in the integrity report.
/// The report lists it only for Play: a movie recorded on Exact has no such
/// entry, and one more entry would make it refuse to play.
pub const TDO_EXECUTION_KEY: &str = "tdo_execution";

/// Informational note shown beside flow-controlled Fast CD options.
pub const TDO_FAST_CD_WARNING: &str = "Flow-controlled Fast CD accelerates data sector production only; MSF/TOC stay in 75-frame units and CD-DA keeps native 1× cadence.";

/// Explicit claim refusal reason when flow-controlled Fast CD is enabled.
pub const TDO_CD_SPEED_CLAIM_REFUSAL: &str = "Flow-controlled Fast CD is a machine-altering enhancement and is refused under Hardcore, Ranked, and Verify.";
/// Explicit claim refusal reason when an admitted ARM60 overclock is enabled.
pub const TDO_ARM_OVERCLOCK_CLAIM_REFUSAL: &str = "ARM60 overclock is a machine-altering enhancement and is refused under Hardcore, Ranked, and Verify.";
/// Explicit claim refusal reason when Fast CEL is enabled (even with zero CEL draws).
pub const TDO_FAST_CEL_CLAIM_REFUSAL: &str = "Fast CEL is a machine-altering enhancement and is refused under Hardcore, Ranked, and Verify even before any CEL draw occurs.";
/// Explicit claim refusal reason when the machine runs the Play execution profile.
pub const TDO_PLAY_PROFILE_CLAIM_REFUSAL: &str = "The Play execution profile services devices on a coarser schedule and is refused under Hardcore, Ranked, and Verify.";
/// Refusal of a debugger operation that needs the Exact schedule (ADR-0026).
pub const TDO_PLAY_PROFILE_DEBUG_REFUSAL: &str = "The 3DO debugger needs the Exact execution profile, and this game runs on Play. Set Execution profile to Exact for this game and open it again.";
/// Explicit claim refusal reason when `-norsa` patched firmware is loaded.
pub const TDO_PATCHED_NORSA_CLAIM_REFUSAL: &str = "PatchedNoRsa firmware is machine-altering for claim admission and is refused under Hardcore, Ranked, and Verify.";
/// Explicit claim refusal reason when non-stock `OpenFirmware` / synthetic firmware is loaded.
pub const TDO_OPEN_FIRMWARE_CLAIM_REFUSAL: &str = "OpenFirmware is a separate non-stock machine identity and is refused for stock Hardcore, Ranked, and Verify claims.";
/// Explicit claim refusal reason when the project's open boot ROM is loaded.
pub const TDO_TOPEMU_OPEN_ROM_CLAIM_REFUSAL: &str = "The TopEmu open boot ROM loads media without a signature check. It is a separate non-stock machine identity and is refused for Hardcore, Ranked, and Verify claims.";
/// Explicit claim refusal reason when run-ahead, movies, or a detached/private timeline is active.
pub const TDO_RUN_AHEAD_CLAIM_REFUSAL: &str =
    "3DO stock claims require a live timeline without prediction or movies.";
/// Explicit claim refusal reason when higher-internal-resolution CEL rendering is enabled.
pub const TDO_CEL_RESOLUTION_CLAIM_REFUSAL: &str = "CEL internal resolution is an informed presentation enhancement and is refused under Hardcore, Ranked, and Verify.";

/// Immutable cold-boot settings resolved for a live 3DO session (ADR-0026, ADR-0005).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedTdoSettings {
    pub profile: TdoProfile,
    pub firmware_class: TdoFirmwareClass,
    pub cd_speed: TdoCdSpeed,
    pub multiplier: TdoClockMultiplier,
    pub cel_speed: TdoCelSpeed,
    pub execution: TdoExecutionProfile,
    pub cd_qualification: TdoCdSpeedQualification,
}

impl ResolvedTdoSettings {
    /// Resolves settings and per-board CD speed qualification from `config` and `firmware_class`.
    #[must_use]
    pub const fn from_config(config: TdoConfig, firmware_class: TdoFirmwareClass) -> Self {
        Self {
            profile: config.profile,
            firmware_class,
            cd_speed: config.cd_speed,
            multiplier: config.multiplier,
            cel_speed: config.cel_speed,
            execution: config.execution,
            cd_qualification: tdo_cd_speed_qualification(config.profile, firmware_class),
        }
    }

    /// Checks ADR-0005 / ADR-0026 claim eligibility for `Hardcore`, `Ranked`, or `Verify`.
    ///
    /// Returns `None` when the resolved configuration is stock-eligible (`Native` CD,
    /// `1×` ARM, `Exact` CEL and execution, `Stock` firmware), or the explicit refusal reason for
    /// the first disqualifying machine-altering or non-stock option.
    #[must_use]
    pub const fn claim_refusal_reason(&self, _claim: IntegrityClaim) -> Option<&'static str> {
        if self.cd_speed.is_enhanced() {
            return Some(TDO_CD_SPEED_CLAIM_REFUSAL);
        }
        if self.multiplier.is_overclock() {
            return Some(TDO_ARM_OVERCLOCK_CLAIM_REFUSAL);
        }
        if self.cel_speed.is_fast() {
            return Some(TDO_FAST_CEL_CLAIM_REFUSAL);
        }
        if matches!(self.execution, TdoExecutionProfile::Play) {
            return Some(TDO_PLAY_PROFILE_CLAIM_REFUSAL);
        }
        match self.firmware_class {
            TdoFirmwareClass::Stock => None,
            TdoFirmwareClass::PatchedNoRsa => Some(TDO_PATCHED_NORSA_CLAIM_REFUSAL),
            TdoFirmwareClass::OpenFirmware => Some(TDO_OPEN_FIRMWARE_CLAIM_REFUSAL),
            TdoFirmwareClass::TopEmuOpenRom => Some(TDO_TOPEMU_OPEN_ROM_CLAIM_REFUSAL),
        }
    }

    /// Collects every active claim refusal reason across all resolved options.
    #[must_use]
    pub fn all_claim_refusal_reasons(&self) -> Vec<&'static str> {
        let mut reasons = Vec::new();
        if self.cd_speed.is_enhanced() {
            reasons.push(TDO_CD_SPEED_CLAIM_REFUSAL);
        }
        if self.multiplier.is_overclock() {
            reasons.push(TDO_ARM_OVERCLOCK_CLAIM_REFUSAL);
        }
        if self.cel_speed.is_fast() {
            reasons.push(TDO_FAST_CEL_CLAIM_REFUSAL);
        }
        if self.execution == TdoExecutionProfile::Play {
            reasons.push(TDO_PLAY_PROFILE_CLAIM_REFUSAL);
        }
        match self.firmware_class {
            TdoFirmwareClass::Stock => {}
            TdoFirmwareClass::PatchedNoRsa => reasons.push(TDO_PATCHED_NORSA_CLAIM_REFUSAL),
            TdoFirmwareClass::OpenFirmware => reasons.push(TDO_OPEN_FIRMWARE_CLAIM_REFUSAL),
            TdoFirmwareClass::TopEmuOpenRom => reasons.push(TDO_TOPEMU_OPEN_ROM_CLAIM_REFUSAL),
        }
        reasons
    }

    /// Builds the option schema for this resolved session, marking active
    /// machine-altering options with [`EnhancementClass::MachineAltering`].
    #[must_use]
    pub fn option_schema(&self) -> (Vec<OptionCategory>, Vec<OptionDef>) {
        let (categories, mut defs) = tdo_option_schema(self.profile, self.firmware_class);
        for def in &mut defs {
            let is_enhanced = match def.key.as_str() {
                TDO_CD_SPEED_KEY => self.cd_speed.is_enhanced(),
                TDO_ARM_CLOCK_KEY => self.multiplier.is_overclock(),
                TDO_CEL_SPEED_KEY => self.cel_speed.is_fast(),
                _ => false,
            };
            if is_enhanced {
                def.enhancement = Some(EnhancementClass::MachineAltering);
            }
        }
        (categories, defs)
    }

    /// Looks up the active option value key for `OptionSet::value`.
    #[must_use]
    pub fn value(&self, key: &str) -> Option<&'static str> {
        match key {
            TDO_CD_SPEED_KEY => Some(self.cd_speed.key()),
            TDO_ARM_CLOCK_KEY => Some(self.multiplier.key()),
            TDO_CEL_SPEED_KEY => Some(self.cel_speed.key()),
            _ => None,
        }
    }
}

/// Immutable movie, replay, and netplay compatibility identity for a 3DO session (ADR-0026).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TdoReplayIdentity {
    pub machine: [u8; 16],
    pub behaviour_epoch: u32,
    pub schema: u64,
    pub profile: TdoProfile,
    pub firmware_class: TdoFirmwareClass,
    pub rom1_sha256: [u8; 32],
    pub rom2_sha256: Option<[u8; 32]>,
    pub disc_manifest_sha256: Option<[u8; 32]>,
    pub cd_speed: TdoCdSpeed,
    pub multiplier: TdoClockMultiplier,
    pub cel_speed: TdoCelSpeed,
}

impl TdoReplayIdentity {
    /// Captures the complete replay/netplay identity from a booted system and media.
    #[must_use]
    pub fn from_parts(
        system: &System<Tdo>,
        firmware: &TdoFirmware,
        disc: Option<&TdoDisc>,
    ) -> Self {
        let (machine, behaviour_epoch, schema) = system.tdo_state_identity();
        let config = system.tdo_config();
        let disc_manifest_sha256 = disc.map(TdoDisc::manifest_digest);
        Self {
            machine,
            behaviour_epoch,
            schema,
            profile: config.profile,
            firmware_class: firmware.class(),
            rom1_sha256: firmware.rom1_sha256(),
            rom2_sha256: firmware.rom2_sha256(),
            disc_manifest_sha256,
            cd_speed: config.cd_speed,
            multiplier: config.multiplier,
            cel_speed: config.cel_speed,
        }
    }
}

/// Shared 3DO option schema for desktop and headless hosts (ADR-0026, ADR-0005).
#[must_use]
pub fn tdo_option_schema(
    profile: TdoProfile,
    firmware_class: TdoFirmwareClass,
) -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let categories = vec![
        OptionCategory {
            key: "general".into(),
            label: "General".into(),
            description:
                "3DO CD speed, ARM60 clock multiplier, and MADAM CEL timing (changes require reboot)."
                    .into(),
        },
        OptionCategory {
            key: "video".into(),
            label: "Video".into(),
            description: "3DO presentation enhancements.".into(),
        },
    ];
    let defs = vec![
        tdo_cd_speed_option(profile, firmware_class),
        tdo_arm_clock_option(),
        tdo_cel_speed_option(),
        tdo_cel_resolution_option(),
    ];
    (categories, defs)
}

/// Option definition for flow-controlled 3DO CD speed, bounded to the resolved board's ceiling.
#[must_use]
pub fn tdo_cd_speed_option(profile: TdoProfile, firmware_class: TdoFirmwareClass) -> OptionDef {
    let qual = tdo_cd_speed_qualification(profile, firmware_class);
    let values = qual
        .qualified
        .iter()
        .map(|&speed| OptionValue {
            key: speed.key().into(),
            label: speed.label().into(),
        })
        .collect();
    let description = match qual.restriction_reason {
        Some(reason) => {
            format!("{TDO_FAST_CD_WARNING} {reason} Hardcore, Ranked, and Verify require Native.")
        }
        None => format!("{TDO_FAST_CD_WARNING} Hardcore, Ranked, and Verify require Native."),
    };
    OptionDef {
        key: TDO_CD_SPEED_KEY.into(),
        label: "CD speed".into(),
        description,
        category: Some("general".into()),
        values,
        default: TdoCdSpeed::Native.key().into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

/// Option definition for the ADR-0026 admitted ARM60 + bus clock multipliers (`1×`, `6/5`..`4×`).
#[must_use]
pub fn tdo_arm_clock_option() -> OptionDef {
    let values = TdoClockMultiplier::ALL
        .iter()
        .map(|&mult| OptionValue {
            key: mult.key().into(),
            label: mult.label().into(),
        })
        .collect();
    OptionDef {
        key: TDO_ARM_CLOCK_KEY.into(),
        label: "ARM60 clock".into(),
        description: "Scales the ARM60 and MADAM/CLIO system-bus clocks together while keeping DSPP, raster, CD, and audio clocks stock. Hardcore, Ranked, and Verify require 1×.".into(),
        category: Some("general".into()),
        values,
        default: TdoClockMultiplier::X1.key().into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

/// Option definition for MADAM CEL timing (`Exact` stock vs `Fast` reduced latency).
#[must_use]
pub fn tdo_cel_speed_option() -> OptionDef {
    let values = TdoCelSpeed::ALL
        .iter()
        .map(|&speed| OptionValue {
            key: speed.key().into(),
            label: speed.label().into(),
        })
        .collect();
    OptionDef {
        key: TDO_CEL_SPEED_KEY.into(),
        label: "CEL timing".into(),
        description: "Exact uses stock per-CCB/packet/pixel/RMW timing. Fast reduces guest-visible CEL setup, pipeline, and pixel write latency while preserving pixel output. Hardcore, Ranked, and Verify require Exact.".into(),
        category: Some("general".into()),
        values,
        default: TdoCelSpeed::Exact.key().into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

/// Option definition for higher-internal-resolution 3DO CEL rendering (ADR-0044).
#[must_use]
pub fn tdo_cel_resolution_option() -> OptionDef {
    OptionDef {
        key: TDO_CEL_RESOLUTION_KEY.into(),
        label: "CEL internal resolution".into(),
        description: "Renders MADAM CEL edges at a higher internal resolution. Presentation-only; off by default and locked while an integrity claim is active.".into(),
        category: Some("video".into()),
        values: vec![
            OptionValue {
                key: "off".into(),
                label: "Off".into(),
            },
            OptionValue {
                key: "2x".into(),
                label: "2×".into(),
            },
            OptionValue {
                key: "4x".into(),
                label: "4×".into(),
            },
        ],
        default: "off".into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::InformedPresentation),
    }
}

pub(super) fn parse_cel_resolution(value: &str) -> Result<Option<Scale>, EventError> {
    match value {
        "off" => Ok(None),
        "2x" => Ok(Some(Scale::Two)),
        "4x" => Ok(Some(Scale::Four)),
        _ => Err(EventError::Unsupported),
    }
}

pub(super) const fn cel_resolution_key(scale: Option<Scale>) -> &'static str {
    match scale {
        None => "off",
        Some(Scale::Two) => "2x",
        Some(Scale::Four) => "4x",
    }
}
