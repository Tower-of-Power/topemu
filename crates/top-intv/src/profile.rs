// SPDX-License-Identifier: MPL-2.0
//! Console models, television standards and the firmware each needs.

/// Console models that differ for software. The Tandy model and the later
/// reissues use the Master Component electronics.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum Model {
    #[default]
    MasterComponent,
    /// Own Executive variant.
    Sears,
    /// Executive variant plus the extension ROM at `$0400` (U-4308).
    IntellivisionII,
}

impl Model {
    /// Whether the board carries the Executive extension ROM.
    #[must_use]
    pub const fn has_extension(self) -> bool {
        matches!(self, Self::IntellivisionII)
    }
}

/// Television standard of the board crystal.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum VideoStandard {
    /// 39 375 000 / 11 Hz crystal, 262 lines of 57 machine cycles.
    #[default]
    Ntsc,
    /// 4 MHz crystal, 312 lines of 64 machine cycles. Needs a reference
    /// domain of its own and is not runnable yet (plan KERNEL-GAP 1, U-4305).
    Pal,
}

/// Crystal periods (STIC pixels) per processor machine cycle.
pub const CRYSTAL_PER_CYCLE: u64 = 4;
/// Crystal periods per sound chip clock.
pub const CRYSTAL_PER_PSG_CLOCK: u64 = 2;
/// Reference-grid ticks per crystal period on an NTSC board (plan D3).
pub const NTSC_TICKS_PER_CRYSTAL: u64 = 45;
/// Reference-grid ticks per machine cycle on an NTSC board.
pub const NTSC_TICKS_PER_CYCLE: u64 = NTSC_TICKS_PER_CRYSTAL * CRYSTAL_PER_CYCLE;
/// Reference-grid ticks per NTSC frame: 262 lines of 57 machine cycles.
pub const NTSC_TICKS_PER_FRAME: u64 = 262 * 57 * NTSC_TICKS_PER_CYCLE;

/// The firmware images a launch can need.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum FirmwareRole {
    /// 4096 words at `$1000`. Always required.
    Executive,
    /// 2048 bytes at `$3000`. Always required.
    Grom,
    /// 256 words at `$0400`, Intellivision II only.
    ExecutiveExtension,
    /// 12 288 words in three paged segments, with the ECS attached.
    EcsRom,
    /// 2048 bytes inside the speech chip, with the Intellivoice attached.
    SpeechRom,
}

/// A known firmware image.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct FirmwareIdentity {
    pub role: FirmwareRole,
    pub model: Model,
    /// SHA-1 of the image file, lower-case hexadecimal. Word images are
    /// hashed as big-endian 16-bit words.
    pub sha1: &'static str,
    /// The value comes from one published source and has not been checked
    /// against an image (U-4304).
    pub provisional: bool,
}

/// Identities known so far. The Sears and Intellivision II Executives, the
/// ECS ROM and the speech ROM are missing (U-4304).
pub const FIRMWARE: [FirmwareIdentity; 2] = [
    FirmwareIdentity {
        role: FirmwareRole::Executive,
        model: Model::MasterComponent,
        sha1: "5a65b922b562cb1f57dab51b73151283f0e20c7a",
        provisional: true,
    },
    FirmwareIdentity {
        role: FirmwareRole::Grom,
        model: Model::MasterComponent,
        sha1: "f9608bb4ad1cfe3640d02844c7ad8e0bcd974917",
        provisional: true,
    },
];

/// Why a launch cannot start.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum LaunchError {
    /// A required image was not supplied or not identified.
    MissingFirmware(FirmwareRole),
    /// The board profile cannot run yet.
    UnsupportedStandard(VideoStandard),
}

/// A resolved board choice.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct BoardProfile {
    pub model: Model,
    pub video: VideoStandard,
    /// The Intellivoice is attached.
    pub voice: bool,
    /// The ECS is attached.
    pub ecs: bool,
}

impl BoardProfile {
    /// Checks that the profile can run on the current foundations.
    ///
    /// # Errors
    /// Returns [`LaunchError::UnsupportedStandard`] for PAL boards until
    /// their reference domain exists.
    pub const fn check(self) -> Result<(), LaunchError> {
        match self.video {
            VideoStandard::Ntsc => Ok(()),
            VideoStandard::Pal => Err(LaunchError::UnsupportedStandard(VideoStandard::Pal)),
        }
    }
}
