// SPDX-License-Identifier: MPL-2.0
//! Console models, television standards and the firmware each needs.
//!
//! # NTSC models and address map
//!
//! 1. Every board boots at `$1000` from its own 4096-word Executive. Sears
//!    changes the title screen. The Intellivision II Executive checks the
//!    cartridge header and can reject older software. Both behaviours follow
//!    from executing that ROM (consensus \[1]). The II alone also drives
//!    `$0400..=$04FF` from the first 256 words of its combined image.
//! 2. All three use the same GROM at `$3000..=$37FF` and the STIC border
//!    colour and extension registers at `$002C` and `$0032`. The II's
//!    AY-3-8900-1 changes analogue video and adds an external input
//!    (single source \[1]). There is no established difference in register
//!    behaviour or measured model-specific border size. Use the same NTSC
//!    aperture for all three (project decision \[2]).
//!
//! # Known unknowns
//!
//! U-4304 covers the II image identity, U-4305 and U-4318 cover PAL timing
//! and output, U-4308 covers the header test and chip differences, and U-4314
//! covers the extent of the visible border.
//!
//! # References
//!
//! - \[1] `docs/research/intv/hardware.md:268-270,315-324,355-357,441-446,473-475`.
//! - \[2] ADR-0050 §§3, 6 and `crates/top-machine-intv/src/lib.rs:53-63`.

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
    /// 39 375 000 / 11 Hz crystal (3 579 545 Hz on the project grid),
    /// 262 lines of 57 machine cycles.
    #[default]
    Ntsc,
    /// 4 MHz crystal, 312 lines of 64 machine cycles on the 16 MHz reference
    /// grid (ADR-0050 §2, U-4305, U-4318).
    Pal,
}

/// Crystal periods (STIC pixels) per processor machine cycle.
pub const CRYSTAL_PER_CYCLE: u64 = 4;
/// Crystal periods per sound chip clock.
pub const CRYSTAL_PER_PSG_CLOCK: u64 = 2;
/// Nominal NTSC crystal on the project grid, in hertz.
pub const NTSC_CRYSTAL_HZ: u64 = 3_579_545;
/// Nominal PAL crystal, in hertz.
pub const PAL_CRYSTAL_HZ: u64 = 4_000_000;
/// Reference-grid ticks per crystal period on an NTSC board (plan D3).
pub const NTSC_TICKS_PER_CRYSTAL: u64 = 45;
/// Reference-grid ticks per machine cycle on an NTSC board.
pub const NTSC_TICKS_PER_CYCLE: u64 = NTSC_TICKS_PER_CRYSTAL * CRYSTAL_PER_CYCLE;
/// Reference-grid ticks per NTSC frame: 262 lines of 57 machine cycles.
pub const NTSC_TICKS_PER_FRAME: u64 = 262 * 57 * NTSC_TICKS_PER_CYCLE;
/// Reference-grid ticks per crystal period on a PAL board (ADR-0050 §2:
/// 16 MHz grid / 4 MHz crystal).
pub const PAL_TICKS_PER_CRYSTAL: u64 = 4;
/// Reference-grid ticks per machine cycle on a PAL board (1 MHz).
pub const PAL_TICKS_PER_CYCLE: u64 = PAL_TICKS_PER_CRYSTAL * CRYSTAL_PER_CYCLE;
/// Reference-grid ticks per PAL frame: 312 lines of 64 machine cycles.
pub const PAL_TICKS_PER_FRAME: u64 = 312 * 64 * PAL_TICKS_PER_CYCLE;

impl VideoStandard {
    /// Nominal board crystal frequency on the reference grid, in hertz.
    #[must_use]
    pub const fn crystal_hz(self) -> u64 {
        match self {
            Self::Ntsc => NTSC_CRYSTAL_HZ,
            Self::Pal => PAL_CRYSTAL_HZ,
        }
    }

    /// Reference-grid ticks per crystal period (one STIC pixel).
    #[must_use]
    pub const fn ticks_per_crystal(self) -> u64 {
        match self {
            Self::Ntsc => NTSC_TICKS_PER_CRYSTAL,
            Self::Pal => PAL_TICKS_PER_CRYSTAL,
        }
    }

    /// Reference-grid ticks per second.
    #[must_use]
    pub const fn ticks_per_second(self) -> u64 {
        self.crystal_hz() * self.ticks_per_crystal()
    }

    /// Reference-grid ticks per CP1610 machine cycle.
    #[must_use]
    pub const fn ticks_per_cycle(self) -> u64 {
        self.ticks_per_crystal() * CRYSTAL_PER_CYCLE
    }

    /// Machine cycles per scan line.
    #[must_use]
    pub const fn cycles_per_line(self) -> u16 {
        match self {
            Self::Ntsc => 57,
            Self::Pal => 64,
        }
    }

    /// Scan lines per frame.
    #[must_use]
    pub const fn lines_per_frame(self) -> u16 {
        match self {
            Self::Ntsc => 262,
            Self::Pal => 312,
        }
    }

    /// Reference-grid ticks per scan line.
    #[must_use]
    pub const fn ticks_per_line(self) -> u64 {
        self.cycles_per_line() as u64 * self.ticks_per_cycle()
    }

    /// Reference-grid ticks per STIC frame.
    #[must_use]
    pub const fn ticks_per_frame(self) -> u64 {
        self.lines_per_frame() as u64 * self.ticks_per_line()
    }
}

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

/// How sure an identity is.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Confidence {
    /// Two independent sources publish the value.
    Consensus,
    /// One source publishes the value.
    Single,
}

/// Order of the two bytes of a word in an image file.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum ByteOrder {
    HighFirst,
    LowFirst,
}

impl ByteOrder {
    /// The word two file bytes hold.
    #[must_use]
    pub const fn word(self, pair: [u8; 2]) -> u16 {
        match self {
            Self::HighFirst => u16::from_be_bytes(pair),
            Self::LowFirst => u16::from_le_bytes(pair),
        }
    }
}

/// A known firmware image file.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct FirmwareIdentity {
    pub role: FirmwareRole,
    /// The model the image belongs to; `None` when every model uses it.
    pub model: Option<Model>,
    /// SHA-1 of the image file, lower-case hexadecimal.
    pub sha1: &'static str,
    /// Size of the file.
    pub bytes: usize,
    /// Byte order of the words, for images that hold words.
    pub order: ByteOrder,
    /// Where the image answers on the bus, or 0 inside the speech chip.
    pub address: u16,
    pub confidence: Confidence,
}

const fn identity(
    role: FirmwareRole,
    model: Option<Model>,
    sha1: &'static str,
    bytes: usize,
    address: u16,
) -> FirmwareIdentity {
    FirmwareIdentity {
        role,
        model,
        sha1,
        bytes,
        order: ByteOrder::HighFirst,
        address,
        confidence: Confidence::Single,
    }
}

/// The published identities. Only the combined Intellivision II image still
/// awaits comparison with an owner-supplied image (U-4304). The original
/// Executive and the GROM are in both \[1] and \[2], the others only in \[2].
///
/// The Intellivision II image is one mask ROM: the 256 words of the
/// extension, then the 4096 words of the Executive, low byte first. It is
/// listed under the Executive and serves both roles. The ECS ROM is three
/// images, one for each paged segment.
///
/// - \[1] libretro documentation, "`FreeIntv`" page. <https://docs.libretro.com/library/freeintv/>
/// - \[2] MAME, `src/mame/mattel/intv.cpp` lines 549-574, `src/mame/mattel/stic.cpp` line 498, `src/devices/bus/intv/ecs.cpp` lines 112-116, `src/devices/bus/intv/voice.cpp` line 87. The byte orders follow from how `src/emu/romload.cpp` loads them.
pub const FIRMWARE: [FirmwareIdentity; 8] = [
    FirmwareIdentity {
        confidence: Confidence::Consensus,
        ..identity(
            FirmwareRole::Executive,
            Some(Model::MasterComponent),
            "5a65b922b562cb1f57dab51b73151283f0e20c7a",
            0x2000,
            0x1000,
        )
    },
    identity(
        FirmwareRole::Executive,
        Some(Model::Sears),
        "834339de056d42a35571cae7fd5b04d1344001e9",
        0x2000,
        0x1000,
    ),
    FirmwareIdentity {
        order: ByteOrder::LowFirst,
        ..identity(
            FirmwareRole::Executive,
            Some(Model::IntellivisionII),
            "fb821a643b7714ed4c812553cd3f668766fd44ab",
            0x2200,
            0x0400,
        )
    },
    FirmwareIdentity {
        confidence: Confidence::Consensus,
        ..identity(
            FirmwareRole::Grom,
            None,
            "f9608bb4ad1cfe3640d02844c7ad8e0bcd974917",
            0x0800,
            0x3000,
        )
    },
    identity(
        FirmwareRole::EcsRom,
        None,
        "083a3e7405b8f8b4b8a5003ca9c31b8d824b535c",
        0x2000,
        0x2000,
    ),
    identity(
        FirmwareRole::EcsRom,
        None,
        "eda44a8476fdada1ae90fba0d0287611e2efa074",
        0x2000,
        0x7000,
    ),
    identity(
        FirmwareRole::EcsRom,
        None,
        "b3c14955f56c57e6f0d8fbb695771946cfcf6582",
        0x2000,
        0xe000,
    ),
    identity(
        FirmwareRole::SpeechRom,
        None,
        "618563e512ff5665183664f52270fa9606c9d289",
        0x0800,
        0,
    ),
];

/// The identities `model` needs for `role`.
pub fn identities(
    model: Model,
    role: FirmwareRole,
) -> impl Iterator<Item = &'static FirmwareIdentity> {
    FIRMWARE
        .iter()
        .filter(move |known| known.role == role && known.model.is_none_or(|owner| owner == model))
}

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
    /// Currently every [`VideoStandard`] variant is runnable.
    pub const fn check(self) -> Result<(), LaunchError> {
        match self.video {
            VideoStandard::Ntsc | VideoStandard::Pal => Ok(()),
        }
    }
}
