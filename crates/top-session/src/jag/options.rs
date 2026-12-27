// SPDX-License-Identifier: MPL-2.0
//! Jaguar launch options and shared state, movie and peer admission.

use alloc::{vec, vec::Vec};
use sha2::{Digest, Sha256};
use top_core::jag::{CartridgeBoard, CdSpeed, ClockScale, ExecutionProfile, JagOptions};
use top_host_api::{
    CoreSession, DebugError, EnhancementClass, OptionCategory, OptionDef, OptionValue,
    StateContext, StateError,
};

use super::{JagSession, RUN_AHEAD_KEY};
use crate::{IntegrityClaim, execution::PeerEvidence, state::Buffer};
use top_enhance::Scale;

pub const OBJECT_RESOLUTION_KEY: &str = "jag_object_resolution";
pub const OBJECT_RESOLUTION_CLAIM_REFUSAL: &str =
    "Higher Jaguar object resolution uses informed presentation.";

/// Host-only samples per Object Processor dot. Never part of `JagOptions`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ObjectResolution {
    #[default]
    Native,
    Two,
    Four,
}

impl ObjectResolution {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "off" => Some(Self::Native),
            "2x" => Some(Self::Two),
            "4x" => Some(Self::Four),
            _ => None,
        }
    }

    pub(super) const fn key(self) -> &'static str {
        match self {
            Self::Native => "off",
            Self::Two => "2x",
            Self::Four => "4x",
        }
    }

    pub(super) const fn scale(self) -> Option<Scale> {
        match self {
            Self::Native => None,
            Self::Two => Some(Scale::Two),
            Self::Four => Some(Scale::Four),
        }
    }
}

pub const CD_SPEED_KEY: &str = "jag_cd_speed";
pub const CLOCK_SCALE_KEY: &str = "jag_clock_scale";
pub const IDLE_LOOP_KEY: &str = "jag_idle_loop_skip";
pub use top_host_api::JAG_EXECUTION_PROFILE_KEY as EXECUTION_PROFILE_KEY;

pub const CD_SPEED_CLAIM_REFUSAL: &str = "Jaguar CD speed override changes the machine.";
pub const CLOCK_SCALE_CLAIM_REFUSAL: &str = "Jaguar 5/4 clock scaling changes the machine.";
pub const IDLE_LOOP_CLAIM_REFUSAL: &str = "Jaguar idle-loop skipping changes the machine.";
pub const PLAY_CLAIM_REFUSAL: &str = "Jaguar Play changes the machine.";
pub const UNQUALIFIED_CLAIM_REFUSAL: &str =
    "This Jaguar firmware and media row is not qualified for integrity claims.";

pub const SIDELOAD_CLAIM_REFUSAL: &str =
    "A Jaguar development sideload cannot be used in integrity mode.";

pub const OPEN_BOOT_CLAIM_REFUSAL: &str = "The TopEmu boot ROM cannot be used in integrity mode.";

pub const DEVELOPMENT_BOARD_CLAIM_REFUSAL: &str =
    "A Jaguar development cartridge cannot be used in integrity mode.";

pub(super) const MACHINES_CATEGORY: &str = "jag_machine";

/// Compatibility key for a Jaguar movie or a private netplay handshake.
/// The fingerprint also covers firmware, media, power-on seed and clocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JagReplayIdentity {
    pub machine: [u8; 16],
    pub behaviour_epoch: u32,
    pub schema: u64,
    pub options: JagOptions,
    pub initial_saves: [[u8; 32]; 3],
}

impl JagSession {
    /// Change the presentation of the next whole field.
    ///
    /// # Errors
    /// An integrity epoch forbids informed presentation.
    pub fn set_object_resolution(
        &mut self,
        resolution: ObjectResolution,
    ) -> Result<(), DebugError> {
        if resolution != ObjectResolution::Native && self.integrity_mode() {
            return Err(DebugError::IntegrityOption(OBJECT_RESOLUTION_CLAIM_REFUSAL));
        }
        self.object_resolution = resolution;
        Ok(())
    }

    pub(super) fn initial_save_digests(&self) -> [[u8; 32]; 3] {
        self.saves
            .each_ref()
            .map(|save| save.as_ref().map_or([0; 32], |save| save.initial_digest))
    }

    #[must_use]
    pub fn replay_identity(&self) -> JagReplayIdentity {
        let (machine, behaviour_epoch, schema) = self.system.jag_state_identity();
        JagReplayIdentity {
            machine,
            behaviour_epoch,
            schema,
            options: self.system.jag_options(),
            initial_saves: self.initial_save_digests(),
        }
    }

    /// Private peer handshake. Keep the published movie header unchanged.
    ///
    /// # Errors
    /// Requires an untouched Exact launch with no pending events or playback.
    pub fn netplay_identity(&self) -> Result<PeerEvidence<JagReplayIdentity>, StateError> {
        if self.local_play_only()
            || self.cut().edge != 0
            || self.private
            || self.field.is_some()
            || self.recording.is_some()
            || self.playback.is_some()
            || !self.events.is_empty()
        {
            return Err(StateError::Refused);
        }
        let mut opening = Buffer(Vec::new());
        self.save_bytes(StateContext::Netplay, &mut opening)?;
        let machine = self.replay_identity();
        Ok(PeerEvidence {
            machine,
            execution: self.execution().ok_or(StateError::Refused)?,
            initial_durable: Sha256::digest(machine.initial_saves.as_flattened()).into(),
            initial_state: top_state::xxh64(0, &opening.0),
        })
    }

    /// # Errors
    /// Reject mismatched machine, execution, save or opening-state evidence.
    pub fn check_peer(&self, peer: &PeerEvidence<JagReplayIdentity>) -> Result<(), StateError> {
        if self.local_play_only() || peer.execution != top_host_api::ExecutionReport::EXACT {
            return Err(StateError::Refused);
        }
        self.check_replay_identity(peer.machine)?;
        self.netplay_identity()?.check(Some(peer), false)
    }

    pub(super) fn check_replay_identity(&self, peer: JagReplayIdentity) -> Result<(), StateError> {
        let own = self.replay_identity();
        if peer.options != own.options {
            return Err(StateError::IncompatibleOption(super::STATE_SETTINGS));
        }
        if peer.initial_saves != own.initial_saves {
            return Err(StateError::IncompatibleOption(super::STATE_SAVES));
        }
        if peer != own {
            return Err(StateError::Incompatible);
        }
        Ok(())
    }

    /// Whether a Jaguar integrity claim is active. The qualification allow-list
    /// is empty, so every claim is refused before this gate can become active.
    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        false
    }

    /// Apply ADR-0005 admission. ADR-0035 starts with no qualified rows.
    ///
    /// # Errors
    /// Returns the development sideload or cartridge, the TopEmu boot ROM, the
    /// active machine-altering option, or the missing qualification.
    pub fn enter_integrity_claim(&self, _claim: IntegrityClaim) -> Result<(), DebugError> {
        Err(DebugError::IntegrityOption(
            if self.object_resolution != ObjectResolution::Native {
                OBJECT_RESOLUTION_CLAIM_REFUSAL
            } else if self.system.jag_is_sideload() {
                SIDELOAD_CLAIM_REFUSAL
            } else if development_board(self.system.jag_cartridge_board()).is_some() {
                DEVELOPMENT_BOARD_CLAIM_REFUSAL
            } else if self.system.jag_uses_open_boot() {
                OPEN_BOOT_CLAIM_REFUSAL
            } else {
                option_claim_refusal(self.system.jag_options()).unwrap_or(UNQUALIFIED_CLAIM_REFUSAL)
            },
        ))
    }
}

/// The integrity report's name for a board that a game was not sold on.
pub(super) const fn development_board(board: CartridgeBoard) -> Option<&'static str> {
    match board {
        CartridgeBoard::Standard => None,
        CartridgeBoard::Skunkboard => Some("skunkboard"),
        CartridgeBoard::GameDrive => Some("gamedrive"),
    }
}

pub(super) const fn option_claim_refusal(options: JagOptions) -> Option<&'static str> {
    if !matches!(options.cd_speed, CdSpeed::Native) {
        Some(CD_SPEED_CLAIM_REFUSAL)
    } else if matches!(options.clock_scale, ClockScale::FiveFour) {
        Some(CLOCK_SCALE_CLAIM_REFUSAL)
    } else if options.idle_loop_skip {
        Some(IDLE_LOOP_CLAIM_REFUSAL)
    } else if matches!(options.execution, ExecutionProfile::Play) {
        Some(PLAY_CLAIM_REFUSAL)
    } else {
        None
    }
}

/// The stock launch rows a settings window draws before a session exists. The
/// CD speed row offers only guest control: no CD firmware row is qualified for
/// a fixed override (ADR-0035).
#[must_use]
pub fn option_schema(cd_board: bool) -> (Vec<OptionCategory>, Vec<OptionDef>) {
    schema(JagOptions::default(), cd_board, false)
}

pub(super) fn values(options: JagOptions) -> [(&'static str, &'static str); 4] {
    [
        (CD_SPEED_KEY, options.cd_speed.key()),
        (CLOCK_SCALE_KEY, options.clock_scale.key()),
        (
            IDLE_LOOP_KEY,
            if options.idle_loop_skip { "on" } else { "off" },
        ),
        (
            EXECUTION_PROFILE_KEY,
            match options.execution {
                ExecutionProfile::Exact => "exact",
                ExecutionProfile::Play => "play",
            },
        ),
    ]
}

pub(super) fn schema(
    options: JagOptions,
    cd_board: bool,
    cd_override_available: bool,
) -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let categories = vec![OptionCategory {
        key: MACHINES_CATEGORY.into(),
        label: "Jaguar machine".into(),
        description: "Jaguar launch settings".into(),
    }];
    let mut defs = vec![definition(
        EXECUTION_PROFILE_KEY,
        "Execution profile",
        "Play is faster and is the right choice for playing. Exact follows the hardware timing step by step: it is much slower, and the timing debugger and integrity claims need it. Applies when the game is opened.",
        &[("exact", "Exact"), ("play", "Play")],
        options.execution == ExecutionProfile::Play,
    )];
    if cd_board {
        let mut choices = vec![("native", "Guest-controlled")];
        if cd_override_available {
            choices.extend([("1x", "Fixed 1×"), ("2x", "Fixed 2×")]);
        }
        defs.push(definition(
            CD_SPEED_KEY,
            "CD data speed",
            "A fixed override needs a qualified CD row and applies only to data. CD audio stays at 44.1 kHz.",
            &choices,
            options.cd_speed != CdSpeed::Native,
        ));
    }
    defs.push(definition(
        CLOCK_SCALE_KEY,
        "Console clock",
        "Scales the CPU, system bus, video and internal audio clocks together.",
        &[("1/1", "Stock (1/1)"), ("5/4", "5/4")],
        options.clock_scale != ClockScale::Stock,
    ));
    defs.push(definition(
        IDLE_LOOP_KEY,
        "Idle-loop skip",
        "Skips bus fetches for a 68000 self-branch in console ROM. This can change contention.",
        &[("off", "Off"), ("on", "On")],
        // An enhancement: the schema holds the class of a change away from
        // the default, whatever the value in use (ADR-0005 section 8.2).
        true,
    ));
    defs.push(OptionDef {
        key: RUN_AHEAD_KEY.into(),
        label: "Run-ahead".into(),
        description: "Show a predicted field while keeping audio and saves on the retained field."
            .into(),
        category: Some(MACHINES_CATEGORY.into()),
        values: [("0", "Off"), ("1", "1 field"), ("2", "2 fields")]
            .into_iter()
            .map(|(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: "0".into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::InformedPresentation),
    });
    defs.push(OptionDef {
        key: OBJECT_RESOLUTION_KEY.into(),
        label: "Scaled object resolution".into(),
        description: "Draw scaled Object Processor sprites at a higher resolution. Unverified lines keep their native pixels. Unavailable for integrity claims.".into(),
        category: Some(MACHINES_CATEGORY.into()),
        values: [("off", "Off"), ("2x", "2×"), ("4x", "4×")]
            .into_iter()
            .map(|(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: "off".into(),
        takes_effect_on_load: false,
        enhancement: Some(EnhancementClass::InformedPresentation),
    });
    (categories, defs)
}

fn definition(
    key: &str,
    label: &str,
    description: &str,
    choices: &[(&str, &str)],
    enhanced: bool,
) -> OptionDef {
    OptionDef {
        key: key.into(),
        label: label.into(),
        description: description.into(),
        category: Some(MACHINES_CATEGORY.into()),
        values: choices
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: choices[0].0.into(),
        takes_effect_on_load: true,
        enhancement: Some(if enhanced {
            EnhancementClass::MachineAltering
        } else {
            EnhancementClass::Configuration
        }),
    }
}
