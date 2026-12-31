// SPDX-License-Identifier: MPL-2.0
//! D6 timing, console, and board resolution with per-field evidence.
//!
//! Resolution describes supported wiring. Mounting a resolved image is a
//! separate operation that selects an implemented board.

#![deny(clippy::float_arithmetic)]

use alloc::{boxed::Box, string::String, vec::Vec};
use core::fmt;
use sha2::{Digest, Sha256};

use super::{
    board::Mirroring,
    container::{
        self, Console, ConsoleClass, Container, HardwareFields, Header, ImageError, Nametables,
        NesContainer, OtherMedia, RomChips, Timing,
    },
    corrections::{self, Correction, Matches, TableError},
    discrete::{DiscreteBoard, DiscreteConfig, DiscreteLoadError, DiscreteVariant},
    fme7::{Fme7Board, Fme7Config, Fme7LoadError},
    mmc1::{Mmc1Board, Mmc1Config, Mmc1LoadError, Mmc1Variant},
    mmc3::{Mmc3Board, Mmc3Config, Mmc3LoadError, Mmc3Revision},
    mmc5::{Mmc5Board, Mmc5Config, Mmc5LoadError, Mmc5Revision, valid_mmc5_ram_geometry},
    mmc24::{Mmc24Board, Mmc24Config, Mmc24LoadError, Mmc24Variant},
    n163::{N163AudioLevel, N163Board, N163Config, N163LoadError},
    nrom::{NromBoard, NromLoadError, NromPrgRamPolicy},
    save::{BatteryRam, SaveKey},
    tier2::MCU_ROM_BYTES,
    vrc6::{Vrc6Board, Vrc6Config, Vrc6LoadError, Vrc6Variant},
    vrc7::{Vrc7Board, Vrc7Config, Vrc7LoadError, Vrc7Variant},
    vrc24::{Vrc24Board, Vrc24Config, Vrc24LoadError, Vrc24Variant},
};

mod families;

const KIB: usize = 1024;

/// Where a resolved field came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Provenance {
    Explicit,
    HashVerified { issue: u32 },
    CompatibilityException { issue: u32 },
    Nes2Header,
    UnifBoard,
    Ines1Header,
    Inferred(Inference),
    Default,
}

impl Provenance {
    /// User-facing source label, including the ADR-0015 compatibility label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Explicit => "explicit choice",
            Self::HashVerified { .. } => "verified board evidence",
            Self::CompatibilityException { .. } => corrections::COMPATIBILITY_LABEL,
            Self::Nes2Header => "NES 2.0 header",
            Self::UnifBoard => "UNIF metadata",
            Self::Ines1Header => "iNES 1.0 header",
            Self::Inferred(_) => "inferred",
            Self::Default => "deterministic default",
        }
    }
}

/// The reason a value was inferred.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Inference {
    LegacyHeader,
    LegacyBoard,
    LegacyRam,
    AmbiguousNtscConsole,
    MultiRegionNtsc,
    SubmapperZero,
}

/// A field and whether a lower-priority source supplied a different value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Resolved<T> {
    pub value: T,
    pub provenance: Provenance,
    pub conflicting_hints: bool,
}

impl<T> Resolved<T> {
    const fn new(value: T, provenance: Provenance) -> Self {
        Self {
            value,
            provenance,
            conflicting_hints: false,
        }
    }
}

/// Board metadata selected independently of the console form factor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BoardProfile {
    pub mapper: Resolved<u16>,
    pub submapper: Resolved<u8>,
    pub mirroring: Resolved<Nametables>,
    pub prg_ram_bytes: Resolved<usize>,
    pub prg_nvram_bytes: Resolved<usize>,
    pub chr_ram_bytes: Resolved<usize>,
    pub chr_nvram_bytes: Resolved<usize>,
    pub battery: Resolved<bool>,
    pub bus_conflicts: Resolved<bool>,
    pub expansion_audio: Resolved<bool>,
    pub default_expansion_device: Resolved<u8>,
}

/// Warnings that do not prevent profile resolution.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Diagnostic {
    DirtyINesHeader,
    TrailingBytes { count: usize },
    UnsupportedPeripheral { code: u8, provenance: Provenance },
    UnconfirmedPrgBattery,
    UnsupportedExpansionAudio,
}

/// Typed refusal of console classes that require a different machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnsupportedConsole {
    VsSystem {
        ppu: Option<u8>,
        hardware: Option<u8>,
    },
    PlayChoice10,
    Extended(u8),
}

/// Incompatible board or runtime geometry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GeometryError {
    HeaderlessLength,
    PrgRom { bytes: usize },
    ChrRom { bytes: usize },
    PrgMemory { ram: usize, nvram: usize },
    ChrMemory { ram: usize, nvram: usize },
    Mirroring(Nametables),
    Trainer,
    BusConflicts,
}

/// A staged loader refusal suitable for scan diagnostics and retry UI.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LoadError {
    InvalidImage(ImageError),
    ForeignUnidentified,
    OtherMedia(OtherMedia),
    InvalidCorrection(TableError),
    UnsupportedConsole(UnsupportedConsole),
    UnsupportedBoard {
        mapper: u16,
        submapper: u8,
    },
    UnsupportedUnifBoard(String),
    UnsupportedSubmapper {
        mapper: u16,
        submapper: u8,
    },
    UnsupportedMiscRoms {
        count: u8,
    },
    /// Mapper 355 needs the 1024-byte program of its `PIC16C54` as one
    /// miscellaneous ROM.
    MicrocontrollerRom {
        count: u8,
        bytes: usize,
    },
    Geometry(GeometryError),
    Nrom(NromLoadError),
}

impl fmt::Display for LoadError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidImage(error) => fmt::Display::fmt(error, out),
            Self::ForeignUnidentified => out.write_str(
                "NES cartridge needs an iNES, NES 2.0 or UNIF header or a known payload SHA-256",
            ),
            Self::UnsupportedConsole(UnsupportedConsole::VsSystem { .. }) => {
                out.write_str("Nintendo Vs. System is unsupported (#315)")
            }
            Self::UnsupportedConsole(UnsupportedConsole::PlayChoice10) => {
                out.write_str("Nintendo PlayChoice-10 is unsupported (#316)")
            }
            Self::Nrom(error) => fmt::Display::fmt(error, out),
            Self::UnsupportedBoard { mapper, submapper } => {
                out.write_str("NES cartridge refused: ")?;
                if let Some(name) = families::unsupported_board(*mapper) {
                    write!(out, "{name}, ")?;
                }
                write!(out, "mapper {mapper}.{submapper} is unsupported")
            }
            Self::UnsupportedSubmapper { mapper, submapper } => {
                out.write_str("NES cartridge refused: ")?;
                if let Some(name) = families::unsupported_variant(*mapper, *submapper) {
                    write!(out, "{name}, ")?;
                }
                write!(
                    out,
                    "submapper {submapper} of mapper {mapper} is unsupported"
                )
            }
            Self::MicrocontrollerRom { count, bytes } => write!(
                out,
                "NES cartridge refused: Hwang Shinwei 3D-BLOCK, mapper 355 needs the PIC16C54 \
                 program as one NES 2.0 miscellaneous ROM of 1024 bytes; \
                 the image has {count} of them and {bytes} bytes"
            ),
            other => write!(out, "NES cartridge refused: {other:?}"),
        }
    }
}

impl core::error::Error for LoadError {}

/// A cartridge profile or an explicit route to another loader.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Load<'a> {
    Cartridge(Box<ResolvedCartridge<'a>>),
    Other(OtherMedia),
}

/// Validated input and selected hardware. Bytes remain borrowed from the input.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedCartridge<'a> {
    pub container: NesContainer,
    pub header: Option<Header<'a>>,
    pub header_fields: HardwareFields,
    pub explicit: HardwareFields,
    pub corrections: Matches<'static>,
    pub payload_sha256: [u8; 32],
    pub container_sha256: [u8; 32],
    pub chips: RomChips<'a>,
    pub trainer: &'a [u8],
    /// Program of the cartridge microcontroller (mapper 355), otherwise absent.
    pub mcu_rom: Option<&'a [u8; MCU_ROM_BYTES]>,
    pub timing: Resolved<Timing>,
    pub effective_timing: Resolved<Timing>,
    pub console: Resolved<Console>,
    pub board: BoardProfile,
    pub diagnostics: Vec<Diagnostic>,
    battery_ram: Option<BatteryRam>,
    internal_battery_ram: Option<BatteryRam>,
}

impl ResolvedCartridge<'_> {
    /// Confirmed non-volatile PRG-RAM geometry, when available.
    #[must_use]
    pub const fn battery_ram(&self) -> Option<BatteryRam> {
        self.battery_ram
    }

    /// Confirmed non-volatile internal chip RAM (such as Namco 163 128-byte sound RAM).
    #[must_use]
    pub const fn internal_battery_ram(&self) -> Option<BatteryRam> {
        self.internal_battery_ram
    }

    /// Whether a higher-priority field overrode incompatible metadata.
    #[must_use]
    pub const fn conflicting_hints(&self) -> bool {
        let board = &self.board;
        self.timing.conflicting_hints
            || self.console.conflicting_hints
            || board.mapper.conflicting_hints
            || board.submapper.conflicting_hints
            || board.mirroring.conflicting_hints
            || board.prg_ram_bytes.conflicting_hints
            || board.prg_nvram_bytes.conflicting_hints
            || board.chr_ram_bytes.conflicting_hints
            || board.chr_nvram_bytes.conflicting_hints
            || board.battery.conflicting_hints
            || board.bus_conflicts.conflicting_hints
            || board.expansion_audio.conflicting_hints
            || board.default_expansion_device.conflicting_hints
    }

    /// Materialize a Core1 NROM board through its existing validated constructor.
    /// The temporary envelope expresses the resolved wiring around unchanged ROM chips.
    ///
    /// # Errors
    /// Rejects geometry or wiring the existing NROM board cannot represent.
    pub fn to_nrom(&self) -> Result<NromBoard, LoadError> {
        let mapper = self.board.mapper.value;
        let submapper = self.board.submapper.value;
        if mapper != 0 {
            return Err(LoadError::UnsupportedBoard { mapper, submapper });
        }
        if submapper != 0 {
            return Err(LoadError::UnsupportedSubmapper { mapper, submapper });
        }
        validate_nrom(&self.board, &self.chips)?;
        if !self.trainer.is_empty() {
            return Err(LoadError::Geometry(GeometryError::Trainer));
        }
        let mut header = [0; 16];
        header[..4].copy_from_slice(b"NES\x1a");
        header[4] = if self.chips.prg_len() == 16 * KIB {
            1
        } else {
            2
        };
        header[5] = u8::from(self.chips.chr_len() != 0);
        header[6] = match self.board.mirroring.value {
            Nametables::Fixed(Mirroring::Horizontal) => 0,
            Nametables::Fixed(Mirroring::Vertical) => 1,
            Nametables::Fixed(Mirroring::FourScreen) => 8,
            other => {
                return Err(LoadError::Geometry(GeometryError::Mirroring(other)));
            }
        } | (u8::from(self.board.prg_nvram_bytes.value != 0) << 1);
        header[7] = 8;
        header[10] = nrom_ram_shift(self.board.prg_ram_bytes.value)
            | (nrom_ram_shift(self.board.prg_nvram_bytes.value) << 4);
        header[11] = nrom_ram_shift(self.board.chr_ram_bytes.value);
        let mut image = Vec::from(header);
        for chip in self.chips.prg.iter().chain(&self.chips.chr) {
            image.extend_from_slice(chip);
        }
        NromBoard::from_ines(&image, NromPrgRamPolicy::HeaderOnly).map_err(LoadError::Nrom)
    }

    /// Materialize a resolved `MMC2` or `MMC4` board and its cartridge RAM.
    ///
    /// # Errors
    /// Refuses other mappers, incompatible wiring and invalid ROM or RAM geometry.
    pub fn to_mmc24(&self) -> Result<Mmc24Board, LoadError> {
        let board = &self.board;
        let mapper = board.mapper.value;
        let submapper = board.submapper.value;
        let variant = Mmc24Variant::from_mapper(mapper)
            .ok_or(LoadError::UnsupportedBoard { mapper, submapper })?;
        validate_mapper(mapper, submapper)?;
        validate_geometry(
            board,
            &self.chips,
            self.trainer,
            memory_aperture(mapper, submapper),
        )?;
        let mirroring = match board.mirroring.value {
            Nametables::MapperControlled => Mirroring::Vertical,
            Nametables::Fixed(mirroring) => mirroring,
        };
        let ram = board.prg_ram_bytes.value;
        let nvram = board.prg_nvram_bytes.value;
        let trainer = if self.trainer.is_empty() {
            None
        } else {
            Some(
                self.trainer
                    .try_into()
                    .map_err(|_| LoadError::Geometry(GeometryError::Trainer))?,
            )
        };
        Mmc24Board::new(
            self.chips.prg.concat().into_boxed_slice(),
            self.chips.chr.concat().into_boxed_slice(),
            Mmc24Config {
                variant,
                mirroring,
                prg_ram_len: ram.max(nvram),
                battery: nvram != 0,
                payload_sha256: self.payload_sha256,
            },
            trainer,
        )
        .map_err(|error| {
            LoadError::Geometry(match error {
                Mmc24LoadError::PrgRom => GeometryError::PrgRom {
                    bytes: self.chips.prg_len(),
                },
                Mmc24LoadError::ChrRom => GeometryError::ChrRom {
                    bytes: self.chips.chr_len(),
                },
                Mmc24LoadError::PrgRam => GeometryError::PrgMemory { ram, nvram },
                Mmc24LoadError::Trainer => GeometryError::Trainer,
                Mmc24LoadError::Mirroring => GeometryError::Mirroring(board.mirroring.value),
            })
        })
    }

    /// Materialize a resolved discrete board and its cartridge RAM.
    ///
    /// # Errors
    /// Refuses other mappers, incompatible wiring and invalid ROM or RAM geometry.
    pub fn to_discrete(&self) -> Result<DiscreteBoard, LoadError> {
        let mut board = self.board.clone();
        let mapper = board.mapper.value;
        let prg = self.chips.prg_len();
        let chr = self.chips.chr_len();
        let submapper = infer_submapper(mapper, board.submapper.value, chr);
        board.submapper.value = submapper;
        validate_mapper(mapper, submapper)?;
        let variant = match (mapper, submapper) {
            (2, _) => DiscreteVariant::Uxrom,
            (3, _) => DiscreteVariant::Cnrom,
            (7, _) => DiscreteVariant::Axrom,
            (11, _) => DiscreteVariant::ColorDreams,
            (34, 1) => DiscreteVariant::Nina001,
            (34, 2) => DiscreteVariant::Bnrom,
            (66, _) => DiscreteVariant::Gxrom,
            (71, 0) => DiscreteVariant::Bf9093,
            (71, 1) => DiscreteVariant::Bf9097,
            _ => return Err(LoadError::UnsupportedBoard { mapper, submapper }),
        };
        validate_geometry(
            &board,
            &self.chips,
            self.trainer,
            memory_aperture(mapper, submapper),
        )?;
        let mirroring = match board.mirroring.value {
            _ if variant.controls_mirroring() => Mirroring::OneScreenLow,
            Nametables::Fixed(mirroring) => mirroring,
            other @ Nametables::MapperControlled => {
                return Err(LoadError::Geometry(GeometryError::Mirroring(other)));
            }
        };
        let ram = board.prg_ram_bytes.value;
        let nvram = board.prg_nvram_bytes.value;
        let chr_ram = board.chr_ram_bytes.value;
        let chr_nvram = board.chr_nvram_bytes.value;
        let trainer = if self.trainer.is_empty() {
            None
        } else {
            Some(
                self.trainer
                    .try_into()
                    .map_err(|_| LoadError::Geometry(GeometryError::Trainer))?,
            )
        };
        DiscreteBoard::new(
            self.chips.prg.concat().into_boxed_slice(),
            self.chips.chr.concat().into_boxed_slice(),
            DiscreteConfig {
                variant,
                submapper,
                mirroring,
                prg_ram_len: ram.max(nvram),
                chr_ram_len: chr_ram,
                battery: board.battery.value || nvram != 0,
                bus_conflicts: board.bus_conflicts.value,
                payload_sha256: self.payload_sha256,
            },
            trainer,
        )
        .map_err(|err| {
            LoadError::Geometry(match err {
                DiscreteLoadError::PrgRom => GeometryError::PrgRom { bytes: prg },
                DiscreteLoadError::ChrRom => GeometryError::ChrRom { bytes: chr },
                DiscreteLoadError::PrgRam => GeometryError::PrgMemory { ram, nvram },
                DiscreteLoadError::ChrRam => GeometryError::ChrMemory {
                    ram: chr_ram,
                    nvram: chr_nvram,
                },
                DiscreteLoadError::Trainer => GeometryError::Trainer,
                DiscreteLoadError::BusConflicts => GeometryError::BusConflicts,
            })
        })
    }

    /// Materialize a resolved mapper 1 or 155 board and its cartridge RAM.
    ///
    /// # Errors
    /// Refuses other mappers, incompatible wiring and invalid ROM or RAM geometry.
    pub fn to_mmc1(&self) -> Result<Mmc1Board, LoadError> {
        let board = &self.board;
        let mapper = board.mapper.value;
        let submapper = board.submapper.value;
        if !is_mmc1(mapper) {
            return Err(LoadError::UnsupportedBoard { mapper, submapper });
        }
        validate_mapper(mapper, submapper)?;
        validate_geometry(
            board,
            &self.chips,
            self.trainer,
            memory_aperture(mapper, submapper),
        )?;
        let ram = board.prg_ram_bytes.value;
        let nvram = board.prg_nvram_bytes.value;
        let chr_ram = board.chr_ram_bytes.value;
        let chr_nvram = board.chr_nvram_bytes.value;
        let prg = self.chips.prg_len();
        let chr = self.chips.chr_len();
        let board_name = if let Some(Header::Unif(header)) = &self.header {
            unif_board_suffix(header.board_name)
        } else {
            ""
        };
        let variant = mmc1_variant(mapper, submapper, board_name, prg, ram + nvram);
        let trainer = if self.trainer.is_empty() {
            None
        } else {
            Some(
                self.trainer
                    .try_into()
                    .map_err(|_| LoadError::Geometry(GeometryError::Trainer))?,
            )
        };
        Mmc1Board::new(
            self.chips.prg.concat().into_boxed_slice(),
            self.chips.chr.concat().into_boxed_slice(),
            Mmc1Config {
                variant,
                prg_ram_len: ram,
                prg_nvram_len: nvram,
                chr_ram_len: chr_ram,
                payload_sha256: self.payload_sha256,
            },
            trainer,
        )
        .map_err(|err| {
            LoadError::Geometry(match err {
                Mmc1LoadError::PrgRom => GeometryError::PrgRom { bytes: prg },
                Mmc1LoadError::ChrRom => GeometryError::ChrRom { bytes: chr },
                Mmc1LoadError::PrgRam => GeometryError::PrgMemory { ram, nvram },
                Mmc1LoadError::ChrRam => GeometryError::ChrMemory {
                    ram: chr_ram,
                    nvram: chr_nvram,
                },
                Mmc1LoadError::Trainer => GeometryError::Trainer,
            })
        })
    }

    /// Materialize a resolved mapper 4 or 206 cartridge.
    ///
    /// # Errors
    /// Refuses unsupported mappers, submappers, wiring and chip geometry.
    pub fn to_mmc3(&self) -> Result<Mmc3Board, LoadError> {
        let board = &self.board;
        let mapper = board.mapper.value;
        let submapper = board.submapper.value;
        validate_mapper(mapper, submapper)?;
        let revision = match (mapper, submapper) {
            (4, 0) => Mmc3Revision::Standard,
            (4, 1) => Mmc3Revision::Mmc6,
            (4, 3) => Mmc3Revision::McAcc,
            (4, 4) => Mmc3Revision::Alternate,
            (206, 0) => Mmc3Revision::DxRom,
            (206, 1) => Mmc3Revision::DxRomFixed,
            _ => return Err(LoadError::UnsupportedBoard { mapper, submapper }),
        };
        validate_geometry(
            board,
            &self.chips,
            self.trainer,
            memory_aperture(mapper, submapper),
        )?;
        let mirroring = match board.mirroring.value {
            Nametables::Fixed(mirroring) => mirroring,
            Nametables::MapperControlled => Mirroring::Vertical,
        };
        let ram = board.prg_ram_bytes.value;
        let nvram = board.prg_nvram_bytes.value;
        let chr_ram = board.chr_ram_bytes.value;
        let chr_nvram = board.chr_nvram_bytes.value;
        let trainer = if self.trainer.is_empty() {
            None
        } else {
            Some(
                self.trainer
                    .try_into()
                    .map_err(|_| LoadError::Geometry(GeometryError::Trainer))?,
            )
        };
        Mmc3Board::new(
            self.chips.prg.concat().into_boxed_slice(),
            self.chips.chr.concat().into_boxed_slice(),
            Mmc3Config {
                revision,
                mirroring,
                prg_ram_len: ram.max(nvram),
                chr_ram_len: chr_ram.max(chr_nvram),
                prg_battery: nvram != 0,
                chr_battery: chr_nvram != 0,
                payload_sha256: self.payload_sha256,
            },
            trainer,
        )
        .map_err(|error| {
            LoadError::Geometry(match error {
                Mmc3LoadError::PrgRom => GeometryError::PrgRom {
                    bytes: self.chips.prg_len(),
                },
                Mmc3LoadError::ChrRom => GeometryError::ChrRom {
                    bytes: self.chips.chr_len(),
                },
                Mmc3LoadError::PrgRam => GeometryError::PrgMemory { ram, nvram },
                Mmc3LoadError::ChrRam => GeometryError::ChrMemory {
                    ram: chr_ram,
                    nvram: chr_nvram,
                },
                Mmc3LoadError::Mirroring => GeometryError::Mirroring(board.mirroring.value),
                Mmc3LoadError::Trainer => GeometryError::Trainer,
            })
        })
    }

    /// Materialize the mapper 69 control board for resolved `FME-7` or `5B` wiring.
    ///
    /// # Errors
    /// Refuses other mappers, incompatible wiring and invalid ROM or RAM geometry.
    pub fn to_fme7(&self) -> Result<Fme7Board, LoadError> {
        let board = &self.board;
        let mapper = board.mapper.value;
        let submapper = board.submapper.value;
        if mapper != 69 {
            return Err(LoadError::UnsupportedBoard { mapper, submapper });
        }
        validate_mapper(mapper, submapper)?;
        validate_geometry(
            board,
            &self.chips,
            self.trainer,
            memory_aperture(mapper, submapper),
        )?;
        let mirroring = match board.mirroring.value {
            Nametables::MapperControlled => Mirroring::Vertical,
            Nametables::Fixed(mirroring) => mirroring,
        };
        let ram = board.prg_ram_bytes.value;
        let nvram = board.prg_nvram_bytes.value;
        let chr_ram = board.chr_ram_bytes.value;
        let trainer = if self.trainer.is_empty() {
            None
        } else {
            Some(
                self.trainer
                    .try_into()
                    .map_err(|_| LoadError::Geometry(GeometryError::Trainer))?,
            )
        };
        Fme7Board::new(
            self.chips.prg.concat().into_boxed_slice(),
            self.chips.chr.concat().into_boxed_slice(),
            Fme7Config {
                mirroring,
                prg_ram_len: ram + nvram,
                chr_ram_len: chr_ram,
                battery: nvram != 0,
                bus_conflicts: board.bus_conflicts.value,
                expansion_audio: board.expansion_audio.value,
                payload_sha256: self.payload_sha256,
            },
            trainer,
        )
        .map_err(|err| {
            LoadError::Geometry(match err {
                Fme7LoadError::PrgRom => GeometryError::PrgRom {
                    bytes: self.chips.prg_len(),
                },
                Fme7LoadError::ChrRom => GeometryError::ChrRom {
                    bytes: self.chips.chr_len(),
                },
                Fme7LoadError::PrgRam => GeometryError::PrgMemory { ram, nvram },
                Fme7LoadError::ChrRam => GeometryError::ChrMemory {
                    ram: chr_ram,
                    nvram: board.chr_nvram_bytes.value,
                },
                Fme7LoadError::Trainer => GeometryError::Trainer,
                Fme7LoadError::Mirroring => GeometryError::Mirroring(board.mirroring.value),
            })
        })
    }

    /// Materialize a resolved Konami board from its ROM chips and RAM geometry.
    ///
    /// # Errors
    /// Refuses other mappers, incompatible wiring and invalid ROM or RAM geometry.
    pub fn to_vrc24(&self) -> Result<Vrc24Board, LoadError> {
        let board = &self.board;
        let mapper = board.mapper.value;
        let submapper = board.submapper.value;
        validate_mapper(mapper, submapper)?;
        let variant = Vrc24Variant::from_mapper(mapper, submapper)
            .ok_or(LoadError::UnsupportedBoard { mapper, submapper })?;
        validate_geometry(
            board,
            &self.chips,
            self.trainer,
            memory_aperture(mapper, submapper),
        )?;
        let trainer = if self.trainer.is_empty() {
            None
        } else {
            Some(
                self.trainer
                    .try_into()
                    .map_err(|_| LoadError::Geometry(GeometryError::Trainer))?,
            )
        };
        let ram = board.prg_ram_bytes.value;
        let nvram = board.prg_nvram_bytes.value;
        Vrc24Board::new(
            self.chips.prg.concat().into_boxed_slice(),
            self.chips.chr.concat().into_boxed_slice(),
            Vrc24Config {
                variant,
                mirroring: vrc_mirroring(board.mirroring.value),
                prg_ram_len: ram.max(nvram),
                chr_ram_len: board.chr_ram_bytes.value,
                battery: nvram != 0,
                payload_sha256: self.payload_sha256,
            },
            trainer,
        )
        .map_err(|error| {
            LoadError::Geometry(match error {
                Vrc24LoadError::PrgRom => GeometryError::PrgRom {
                    bytes: self.chips.prg_len(),
                },
                Vrc24LoadError::ChrRom => GeometryError::ChrRom {
                    bytes: self.chips.chr_len(),
                },
                Vrc24LoadError::PrgRam => GeometryError::PrgMemory { ram, nvram },
                Vrc24LoadError::ChrRam => GeometryError::ChrMemory {
                    ram: board.chr_ram_bytes.value,
                    nvram: board.chr_nvram_bytes.value,
                },
                Vrc24LoadError::Mirroring => GeometryError::Mirroring(board.mirroring.value),
                Vrc24LoadError::Trainer => GeometryError::Trainer,
            })
        })
    }

    /// Materialize a resolved Konami `VRC6a` / `VRC6b` board and expansion synth.
    ///
    /// # Errors
    /// Refuses other mappers, incompatible wiring and invalid ROM or RAM geometry.
    pub fn to_vrc6(&self) -> Result<Vrc6Board, LoadError> {
        let board = &self.board;
        let mapper = board.mapper.value;
        let submapper = board.submapper.value;
        validate_mapper(mapper, submapper)?;
        let variant = Vrc6Variant::from_mapper(mapper)
            .ok_or(LoadError::UnsupportedBoard { mapper, submapper })?;
        validate_geometry(
            board,
            &self.chips,
            self.trainer,
            memory_aperture(mapper, submapper),
        )?;
        let trainer = if self.trainer.is_empty() {
            None
        } else {
            Some(
                self.trainer
                    .try_into()
                    .map_err(|_| LoadError::Geometry(GeometryError::Trainer))?,
            )
        };
        let ram = board.prg_ram_bytes.value;
        let nvram = board.prg_nvram_bytes.value;
        Vrc6Board::new(
            self.chips.prg.concat().into_boxed_slice(),
            self.chips.chr.concat().into_boxed_slice(),
            Vrc6Config {
                variant,
                mirroring: vrc_mirroring(board.mirroring.value),
                prg_ram_len: ram.max(nvram),
                chr_ram_len: board.chr_ram_bytes.value,
                battery: nvram != 0,
                expansion_audio: board.expansion_audio.value,
                payload_sha256: self.payload_sha256,
            },
            trainer,
        )
        .map_err(|error| {
            LoadError::Geometry(match error {
                Vrc6LoadError::PrgRom => GeometryError::PrgRom {
                    bytes: self.chips.prg_len(),
                },
                Vrc6LoadError::ChrRom => GeometryError::ChrRom {
                    bytes: self.chips.chr_len(),
                },
                Vrc6LoadError::PrgRam => GeometryError::PrgMemory { ram, nvram },
                Vrc6LoadError::ChrRam => GeometryError::ChrMemory {
                    ram: board.chr_ram_bytes.value,
                    nvram: board.chr_nvram_bytes.value,
                },
                Vrc6LoadError::Mirroring => GeometryError::Mirroring(board.mirroring.value),
                Vrc6LoadError::Trainer => GeometryError::Trainer,
            })
        })
    }

    /// Materialize a resolved Namco 163 (mapper 19) board and wavetable synth.
    ///
    /// # Errors
    /// Refuses other mappers, unsupported submappers, incompatible wiring, and invalid ROM or RAM geometry.
    pub fn to_n163(&self) -> Result<N163Board, LoadError> {
        let board = &self.board;
        let mapper = board.mapper.value;
        let submapper = board.submapper.value;
        if mapper != 19 {
            return Err(LoadError::UnsupportedBoard { mapper, submapper });
        }
        validate_mapper(mapper, submapper)?;
        let audio_level = N163AudioLevel::from_submapper(submapper)
            .ok_or(LoadError::UnsupportedSubmapper { mapper, submapper })?;
        validate_geometry(
            board,
            &self.chips,
            self.trainer,
            memory_aperture(mapper, submapper),
        )?;
        let mirroring = match board.mirroring.value {
            Nametables::MapperControlled => Mirroring::Vertical,
            Nametables::Fixed(mirroring) => mirroring,
        };
        let ram = board.prg_ram_bytes.value;
        let nvram = board.prg_nvram_bytes.value;
        let chr_ram = board.chr_ram_bytes.value;
        let trainer = if self.trainer.is_empty() {
            None
        } else {
            Some(
                self.trainer
                    .try_into()
                    .map_err(|_| LoadError::Geometry(GeometryError::Trainer))?,
            )
        };
        N163Board::new(
            self.chips.prg.concat().into_boxed_slice(),
            self.chips.chr.concat().into_boxed_slice(),
            N163Config {
                audio_level,
                mirroring,
                prg_ram_len: ram.max(nvram),
                chr_ram_len: chr_ram,
                prg_battery: nvram != 0,
                sound_ram_battery: board.battery.value,
                expansion_audio: board.expansion_audio.value,
                payload_sha256: self.payload_sha256,
            },
            trainer,
        )
        .map_err(|error| {
            LoadError::Geometry(match error {
                N163LoadError::PrgRom => GeometryError::PrgRom {
                    bytes: self.chips.prg_len(),
                },
                N163LoadError::ChrRom => GeometryError::ChrRom {
                    bytes: self.chips.chr_len(),
                },
                N163LoadError::PrgRam => GeometryError::PrgMemory { ram, nvram },
                N163LoadError::ChrRam => GeometryError::ChrMemory {
                    ram: chr_ram,
                    nvram: board.chr_nvram_bytes.value,
                },
                N163LoadError::Mirroring => GeometryError::Mirroring(board.mirroring.value),
                N163LoadError::Trainer => GeometryError::Trainer,
            })
        })
    }

    /// Materialize a resolved Konami VRC7 (mapper 85) board.
    ///
    /// # Errors
    /// Refuses other mappers, unsupported submappers, incompatible wiring, and
    /// invalid ROM or RAM geometry.
    pub fn to_vrc7(&self) -> Result<Vrc7Board, LoadError> {
        let board = &self.board;
        let mapper = board.mapper.value;
        let submapper = board.submapper.value;
        if mapper != 85 {
            return Err(LoadError::UnsupportedBoard { mapper, submapper });
        }
        validate_mapper(mapper, submapper)?;
        let variant = Vrc7Variant::from_submapper(submapper)
            .ok_or(LoadError::UnsupportedSubmapper { mapper, submapper })?;
        validate_geometry(
            board,
            &self.chips,
            self.trainer,
            memory_aperture(mapper, submapper),
        )?;
        let mirroring = match board.mirroring.value {
            Nametables::MapperControlled => Mirroring::Vertical,
            Nametables::Fixed(mirroring) => mirroring,
        };
        let ram = board.prg_ram_bytes.value;
        let nvram = board.prg_nvram_bytes.value;
        let chr_ram = board.chr_ram_bytes.value;
        let trainer = if self.trainer.is_empty() {
            None
        } else {
            Some(
                self.trainer
                    .try_into()
                    .map_err(|_| LoadError::Geometry(GeometryError::Trainer))?,
            )
        };
        Vrc7Board::new(
            self.chips.prg.concat().into_boxed_slice(),
            self.chips.chr.concat().into_boxed_slice(),
            Vrc7Config {
                variant,
                mirroring,
                prg_ram_len: ram.max(nvram),
                chr_ram_len: chr_ram,
                battery: nvram != 0,
                expansion_audio: board.expansion_audio.value,
                payload_sha256: self.payload_sha256,
            },
            trainer,
        )
        .map_err(|error| {
            LoadError::Geometry(match error {
                Vrc7LoadError::PrgRom => GeometryError::PrgRom {
                    bytes: self.chips.prg_len(),
                },
                Vrc7LoadError::ChrRom => GeometryError::ChrRom {
                    bytes: self.chips.chr_len(),
                },
                Vrc7LoadError::PrgRam => GeometryError::PrgMemory { ram, nvram },
                Vrc7LoadError::ChrRam => GeometryError::ChrMemory {
                    ram: chr_ram,
                    nvram: board.chr_nvram_bytes.value,
                },
                Vrc7LoadError::Mirroring => GeometryError::Mirroring(board.mirroring.value),
                Vrc7LoadError::Trainer => GeometryError::Trainer,
            })
        })
    }

    /// Materialize a resolved `MMC5` / `ExROM` (mapper 5) board and audio synth.
    ///
    /// # Errors
    /// Refuses other mappers, unsupported submappers, incompatible wiring, and invalid ROM or RAM geometry.
    pub fn to_mmc5(&self) -> Result<Mmc5Board, LoadError> {
        let board = &self.board;
        let mapper = board.mapper.value;
        let submapper = board.submapper.value;
        if mapper != 5 {
            return Err(LoadError::UnsupportedBoard { mapper, submapper });
        }
        validate_mapper(mapper, submapper)?;
        validate_geometry(
            board,
            &self.chips,
            self.trainer,
            memory_aperture(mapper, submapper),
        )?;
        let mirroring = match board.mirroring.value {
            Nametables::MapperControlled => Mirroring::Vertical,
            Nametables::Fixed(mirroring) => mirroring,
        };
        let ram = board.prg_ram_bytes.value;
        let nvram = board.prg_nvram_bytes.value;
        let chr_ram = board.chr_ram_bytes.value;
        let trainer = if self.trainer.is_empty() {
            None
        } else {
            Some(
                self.trainer
                    .try_into()
                    .map_err(|_| LoadError::Geometry(GeometryError::Trainer))?,
            )
        };
        Mmc5Board::new(
            self.chips.prg.concat().into_boxed_slice(),
            self.chips.chr.concat().into_boxed_slice(),
            Mmc5Config {
                revision: Mmc5Revision::Mmc5,
                mirroring,
                prg_ram_len: ram,
                prg_nvram_len: nvram,
                chr_ram_len: chr_ram,
                split_sl_wiring: true,
                expansion_audio: board.expansion_audio.value,
                payload_sha256: self.payload_sha256,
            },
            trainer,
        )
        .map_err(|error| {
            LoadError::Geometry(match error {
                Mmc5LoadError::PrgRom => GeometryError::PrgRom {
                    bytes: self.chips.prg_len(),
                },
                Mmc5LoadError::ChrRom => GeometryError::ChrRom {
                    bytes: self.chips.chr_len(),
                },
                Mmc5LoadError::PrgRam => GeometryError::PrgMemory { ram, nvram },
                Mmc5LoadError::ChrRam => GeometryError::ChrMemory {
                    ram: chr_ram,
                    nvram: board.chr_nvram_bytes.value,
                },
                Mmc5LoadError::Mirroring => GeometryError::Mirroring(board.mirroring.value),
                Mmc5LoadError::Trainer => GeometryError::Trainer,
            })
        })
    }
}

impl ResolvedCartridge<'_> {
    /// Mount a tier-2 board from the resolved chips and immutable wiring.
    ///
    /// # Errors
    /// Refuses unsupported mappers, submappers and invalid chip geometry.
    pub fn to_tier2(&self) -> Result<super::tier2::Tier2Board, LoadError> {
        let board = &self.board;
        let mapper = board.mapper.value;
        let submapper = board.submapper.value;
        let profile = super::tier2::geometry::profile(mapper)
            .ok_or(LoadError::UnsupportedBoard { mapper, submapper })?;
        validate_mapper(mapper, submapper)?;
        profile.validate(
            board,
            self.chips.prg_len(),
            self.chips.chr_len(),
            self.trainer,
        )?;
        let mirroring = tier2_cold_mirroring(mapper, submapper, board.mirroring.value);
        let (prg_ram, extra_prg_ram) = if mapper == 164 {
            (board.prg_nvram_bytes.value, board.prg_ram_bytes.value)
        } else {
            (
                board.prg_ram_bytes.value.max(board.prg_nvram_bytes.value),
                0,
            )
        };
        let mut mounted = super::tier2::Tier2Board::new(
            self.chips.prg.concat().into_boxed_slice(),
            self.chips.chr.concat().into_boxed_slice(),
            super::tier2::WiringProfile {
                mapper,
                submapper,
                mirroring,
                conflicts: board.bus_conflicts.value,
                prg_ram,
                extra_prg_ram,
                prg_battery: board.prg_nvram_bytes.value != 0,
                chr_ram: board.chr_ram_bytes.value,
                chr_nvram: board.chr_nvram_bytes.value,
                payload_sha256: self.payload_sha256,
            },
            self.trainer,
        )?;
        if let Some(program) = self.mcu_rom {
            mounted.mount_mcu_rom(program);
        }
        Ok(mounted)
    }
}

#[allow(
    clippy::match_same_arms,
    reason = "each board keeps its own arm, so that two boards never share a line"
)]
fn tier2_cold_mirroring(mapper: u16, submapper: u8, hint: Nametables) -> Mirroring {
    match (mapper, submapper, hint) {
        (547, _, _) => Mirroring::Vertical,
        (27 | 28, _, _) => Mirroring::OneScreenLow,
        (285, _, _) => Mirroring::Vertical,
        (32, 1, _) => Mirroring::OneScreenLow,
        (78, 0 | 1, _) => Mirroring::OneScreenLow,
        (105, _, _) => Mirroring::OneScreenLow,
        (152, _, _) => Mirroring::OneScreenLow,
        // The console RAM follows PPU A10, whatever the header says.
        (77 | 96, _, _) => Mirroring::Vertical,
        // Both chips start with their nametable register at zero.
        (67 | 112, _, _) => Mirroring::Vertical,
        (154, _, _) => Mirroring::OneScreenLow,
        (89, _, _) => Mirroring::OneScreenLow,
        (97, _, _) => Mirroring::Horizontal,
        (95 | 158 | 544, _, _) => Mirroring::OneScreenLow,
        (83 | 264, _, _) => Mirroring::Vertical,
        (90 | 209 | 211, _, _) => Mirroring::Vertical,
        (156, _, _) => Mirroring::OneScreenLow,
        (104 | 117 | 164 | 168 | 257 | 560, _, _) => Mirroring::Vertical,
        (208, 0, _) => Mirroring::Vertical,
        (514, _, _) => Mirroring::Horizontal,
        (518, _, _) => Mirroring::Vertical,
        (519, _, _) => Mirroring::Vertical,
        (41, _, _) => Mirroring::Vertical,
        (228, _, _) => Mirroring::Vertical,
        (172, _, _) => Mirroring::Horizontal,
        (210, 2, _) => Mirroring::OneScreenLow,
        (178, _, _) => Mirroring::Vertical,
        (177 | 227 | 242, _, _) => Mirroring::Vertical,
        (126 | 422 | 534, _, _) => Mirroring::Vertical,
        (167 | 188, _, _) => Mirroring::Horizontal,
        (234, _, _) => Mirroring::Vertical,
        (252 | 253 | 298 | 542, _, _) => Mirroring::Vertical,
        (552 | 555, _, _) => Mirroring::Horizontal,
        (137..=139 | 141 | 150 | 243, _, _) => Mirroring::Vertical,
        (_, _, Nametables::Fixed(mirroring)) => mirroring,
        (_, _, Nametables::MapperControlled) => Mirroring::Vertical,
    }
}

/// Mapper 155 is mapper 1 with the `MMC1A` revision of the chip.
const fn is_mmc1(mapper: u16) -> bool {
    matches!(mapper, 1 | 155)
}

fn mmc1_variant(mapper: u16, submapper: u8, board: &str, prg: usize, ram: usize) -> Mmc1Variant {
    if mapper == 155 {
        return Mmc1Variant::Mmc1a;
    }
    if submapper == 5 {
        return Mmc1Variant::Serom;
    }
    match board {
        "SNROM" => Mmc1Variant::Snrom,
        "SOROM" => Mmc1Variant::Sorom,
        "SUROM" => Mmc1Variant::Surom,
        "SXROM" => Mmc1Variant::Sxrom,
        _ if ram > 16 * KIB || (prg > 256 * KIB && ram > 8 * KIB) => Mmc1Variant::Sxrom,
        _ if prg > 256 * KIB => Mmc1Variant::Surom,
        _ if ram > 8 * KIB => Mmc1Variant::Sorom,
        _ => Mmc1Variant::Standard,
    }
}

const fn nrom_ram_shift(bytes: usize) -> u8 {
    match bytes {
        2048 => 5,
        4096 => 6,
        8192 => 7,
        _ => 0,
    }
}

/// Resolve a byte buffer using the production correction table.
///
/// # Errors
/// Returns a typed invalid image, unsupported hardware, or unmatched headerless image.
pub fn load<'a>(bytes: &'a [u8], explicit: &HardwareFields) -> Result<Load<'a>, LoadError> {
    load_with_tables(bytes, explicit, corrections::TABLE, corrections::HEADERLESS)
}

pub(super) fn load_with_tables<'a>(
    bytes: &'a [u8],
    explicit: &HardwareFields,
    headered: &'static [Correction],
    headerless: &'static [Correction],
) -> Result<Load<'a>, LoadError> {
    let input = match container::parse(bytes).map_err(LoadError::InvalidImage)? {
        Container::Other(route) => return Ok(Load::Other(route)),
        Container::Cartridge(image) => Parsed::from_cartridge(*image, headered)?,
        Container::Headerless(raw) => Parsed::from_headerless(raw, headerless)?,
    };
    resolve(input, explicit, Sha256::digest(bytes).into())
        .map(|cart| Load::Cartridge(Box::new(cart)))
}

struct Parsed<'a> {
    container: NesContainer,
    header: Option<Header<'a>>,
    fields: HardwareFields,
    matches: Matches<'static>,
    digest: [u8; 32],
    chips: RomChips<'a>,
    trainer: &'a [u8],
    misc_rom_count: u8,
    /// Everything after CHR-ROM: miscellaneous ROMs or unknown bytes.
    tail: &'a [u8],
    diagnostics: Vec<Diagnostic>,
}

impl<'a> Parsed<'a> {
    fn from_cartridge(
        image: container::CartridgeImage<'a>,
        table: &'static [Correction],
    ) -> Result<Self, LoadError> {
        validate_console(image.class)?;
        let mut diagnostics = Vec::new();
        if image.misc_rom_count == 0 && !image.tail.is_empty() {
            diagnostics.push(Diagnostic::TrailingBytes {
                count: image.tail.len(),
            });
        }
        let container = match image.header {
            Header::Ines1 { dirty, .. } => {
                if dirty {
                    diagnostics.push(Diagnostic::DirtyINesHeader);
                }
                NesContainer::Ines1
            }
            Header::Nes2 { .. } => NesContainer::Nes2,
            Header::Unif(_) => NesContainer::Unif,
        };
        let digest = corrections::payload_sha256(&image.chips);
        let matches = corrections::lookup(table, digest).map_err(LoadError::InvalidCorrection)?;
        Ok(Self {
            container,
            header: Some(image.header),
            fields: image.fields,
            matches,
            digest,
            chips: image.chips,
            trainer: image.trainer,
            misc_rom_count: image.misc_rom_count,
            tail: image.tail,
            diagnostics,
        })
    }

    fn from_headerless(raw: &'a [u8], table: &'static [Correction]) -> Result<Self, LoadError> {
        let digest = Sha256::digest(raw).into();
        let matches = corrections::lookup(table, digest).map_err(LoadError::InvalidCorrection)?;
        let layout = matches
            .board
            .and_then(|row| row.headerless)
            .ok_or(LoadError::ForeignUnidentified)?;
        if layout.prg_bytes.checked_add(layout.chr_bytes) != Some(raw.len()) {
            return Err(LoadError::Geometry(GeometryError::HeaderlessLength));
        }
        let (prg, chr) = raw.split_at(layout.prg_bytes);
        Ok(Self {
            container: NesContainer::Headerless,
            header: None,
            fields: HardwareFields::default(),
            matches,
            digest,
            chips: RomChips {
                prg: alloc::vec![prg],
                chr: if chr.is_empty() {
                    Vec::new()
                } else {
                    alloc::vec![chr]
                },
            },
            trainer: &[],
            misc_rom_count: 0,
            tail: &[],
            diagnostics: Vec::new(),
        })
    }
}

fn validate_console(class: ConsoleClass) -> Result<(), LoadError> {
    let unsupported = match class {
        ConsoleClass::Regular => return Ok(()),
        ConsoleClass::VsSystem { ppu, hardware } => UnsupportedConsole::VsSystem { ppu, hardware },
        ConsoleClass::PlayChoice10 => UnsupportedConsole::PlayChoice10,
        ConsoleClass::Extended(code) => UnsupportedConsole::Extended(code),
    };
    Err(LoadError::UnsupportedConsole(unsupported))
}

struct Inputs<'a> {
    explicit: &'a HardwareFields,
    matches: Matches<'static>,
    header: &'a HardwareFields,
    source: Provenance,
}

impl Inputs<'_> {
    fn pick<T: Copy + Eq>(
        &self,
        field: impl Fn(&HardwareFields) -> Option<T>,
        fallback: Resolved<T>,
        header_source: Provenance,
    ) -> Resolved<T> {
        let values = [
            field(self.explicit).map(|value| Resolved::new(value, Provenance::Explicit)),
            self.matches.board.and_then(|row| {
                field(&row.fields).map(|value| {
                    Resolved::new(
                        value,
                        Provenance::HashVerified {
                            issue: row.tracking_issue,
                        },
                    )
                })
            }),
            self.matches.compatibility.and_then(|row| {
                field(&row.fields).map(|value| {
                    Resolved::new(
                        value,
                        Provenance::CompatibilityException {
                            issue: row.tracking_issue,
                        },
                    )
                })
            }),
            field(self.header).map(|value| Resolved::new(value, header_source)),
        ];
        let mut candidates = values.into_iter().flatten();
        let mut selected = candidates.next().unwrap_or(fallback);
        selected.conflicting_hints = candidates.any(|candidate| candidate.value != selected.value);
        selected
    }

    fn field<T: Copy + Eq>(
        &self,
        field: impl Fn(&HardwareFields) -> Option<T>,
        fallback: T,
    ) -> Resolved<T> {
        self.pick(
            field,
            Resolved::new(fallback, Provenance::Default),
            self.source,
        )
    }
}

fn resolve<'a>(
    mut input: Parsed<'a>,
    explicit: &HardwareFields,
    container_sha256: [u8; 32],
) -> Result<ResolvedCartridge<'a>, LoadError> {
    let source = match input.container {
        NesContainer::Ines1 => Provenance::Ines1Header,
        NesContainer::Nes2 => Provenance::Nes2Header,
        NesContainer::Unif => Provenance::UnifBoard,
        NesContainer::Headerless => Provenance::Default,
    };
    let mut fields = input.fields;
    if let Some(Header::Unif(unif)) = &input.header {
        unif_board(unif.board_name, &mut fields);
    }
    fields.console = fields
        .console
        .or_else(|| fields.default_expansion_device.and_then(device_console));
    // iNES uses one size byte for the PRG memory selected by the battery flag.
    if input.container == NesContainer::Ines1 && fields.battery == Some(true) {
        fields.prg_nvram_bytes = fields.prg_ram_bytes.take();
    }
    let inputs = Inputs {
        explicit,
        matches: input.matches,
        header: &fields,
        source,
    };
    let timing = inputs.pick(
        |f| f.timing,
        Resolved::new(Timing::Ntsc, Provenance::Default),
        legacy(source, Inference::LegacyHeader),
    );
    let effective_timing = if timing.value == Timing::MultiRegion {
        Resolved::new(
            Timing::Ntsc,
            Provenance::Inferred(Inference::MultiRegionNtsc),
        )
    } else {
        timing
    };
    let board = resolve_board(&inputs, &input)?;
    let mcu_rom = microcontroller_rom(board.mapper.value, input.misc_rom_count, input.tail)?;
    let console = inputs.pick(
        |f| f.console,
        default_console(effective_timing.value, board.expansion_audio.value),
        source,
    );
    let family_basic_available = matches!(board.default_expansion_device.value, 0x20 | 0x23)
        && matches!(console.value, Console::Famicom | Console::AvFamicom)
        && effective_timing.value == Timing::Ntsc;
    if board.default_expansion_device.value > 1 && !family_basic_available {
        input.diagnostics.push(Diagnostic::UnsupportedPeripheral {
            code: board.default_expansion_device.value,
            provenance: board.default_expansion_device.provenance,
        });
    }
    let battery_ram = battery_region(&board, input.digest);
    let internal_battery_ram = internal_battery_region(&board, input.digest);
    if board.battery.value
        && battery_ram.is_none()
        && internal_battery_ram.is_none()
        && board.chr_nvram_bytes.value == 0
    {
        input.diagnostics.push(Diagnostic::UnconfirmedPrgBattery);
    }
    Ok(ResolvedCartridge {
        container: input.container,
        header: input.header,
        header_fields: fields,
        explicit: *explicit,
        corrections: input.matches,
        payload_sha256: input.digest,
        container_sha256,
        chips: input.chips,
        trainer: input.trainer,
        mcu_rom,
        timing,
        effective_timing,
        console,
        board,
        diagnostics: input.diagnostics,
        battery_ram,
        internal_battery_ram,
    })
}

/// Take the miscellaneous ROM of the one supported board that has it.
fn microcontroller_rom(
    mapper: u16,
    count: u8,
    tail: &[u8],
) -> Result<Option<&[u8; MCU_ROM_BYTES]>, LoadError> {
    match (mapper, count) {
        (355, 1) if let Ok(program) = tail.try_into() => Ok(Some(program)),
        (355, _) => Err(LoadError::MicrocontrollerRom {
            count,
            bytes: tail.len(),
        }),
        (_, 0) => Ok(None),
        _ => Err(LoadError::UnsupportedMiscRoms { count }),
    }
}

fn device_console(device: u8) -> Option<Console> {
    match device {
        0x02 | 0x0b | 0x0c | 0x0f => Some(Console::Nes),
        0x03 | 0x0d | 0x0e | 0x10 | 0x12..=0x17 | 0x20 | 0x21 | 0x23 => Some(Console::Famicom),
        _ => None,
    }
}

fn default_console(timing: Timing, expansion_audio: bool) -> Resolved<Console> {
    match timing {
        Timing::Dendy => Resolved::new(Console::Famicom, Provenance::Default),
        Timing::Pal => Resolved::new(Console::Nes, Provenance::Default),
        _ => Resolved::new(
            if expansion_audio {
                Console::Famicom
            } else {
                Console::Nes
            },
            Provenance::Inferred(Inference::AmbiguousNtscConsole),
        ),
    }
}

const fn legacy(source: Provenance, inference: Inference) -> Provenance {
    if matches!(source, Provenance::Ines1Header) {
        Provenance::Inferred(inference)
    } else {
        source
    }
}

fn resolve_board(inputs: &Inputs<'_>, input: &Parsed<'_>) -> Result<BoardProfile, LoadError> {
    let mapper = inputs.pick(
        |f| f.mapper,
        Resolved::new(u16::MAX, Provenance::Default),
        legacy(inputs.source, Inference::LegacyBoard),
    );
    if mapper.provenance == Provenance::Default
        && let Some(Header::Unif(header)) = &input.header
    {
        return Err(LoadError::UnsupportedUnifBoard(String::from(
            header.board_name,
        )));
    }
    let submapper = resolve_submapper(inputs, input, mapper.value);
    validate_mapper(mapper.value, submapper.value)?;
    let cap = memory_aperture(mapper.value, submapper.value);
    let battery = inputs.field(|f| f.battery, false);
    let (prg_ram_bytes, prg_nvram_bytes) =
        resolve_prg_memory(inputs, input, mapper.value, submapper.value, battery.value);
    let (legacy_chr, legacy_chr_nvram) =
        if matches!(input.container, NesContainer::Ines1 | NesContainer::Unif)
            && (input.chips.chr_len() == 0
                || matches!(
                    mapper.value,
                    74 | 77 | 119 | 165 | 191 | 192 | 194 | 195 | 252 | 253 | 262
                ))
        {
            match mapper.value {
                13 => (16 * KIB, 0),
                96 => (32 * KIB, 0),
                168 => (32 * KIB, 32 * KIB),
                513 => (0, 32 * KIB),
                74 | 191 | 194 | 252 | 253 => (2 * KIB, 0),
                165 | 192 => (4 * KIB, 0),
                224 | 268 => (256 * KIB, 0),
                _ => (8 * KIB, 0),
            }
        } else {
            (0, 0)
        };
    let mut board = BoardProfile {
        mapper,
        submapper,
        battery,
        prg_nvram_bytes,
        mirroring: resolve_mirroring(inputs, input, mapper.value, submapper.value),
        prg_ram_bytes,
        chr_ram_bytes: inputs.pick(|f| f.chr_ram_bytes, inferred_ram(legacy_chr), inputs.source),
        chr_nvram_bytes: inputs.pick(
            |f| f.chr_nvram_bytes,
            inferred_ram(legacy_chr_nvram),
            inputs.source,
        ),
        bus_conflicts: inputs.pick(
            |f| f.bus_conflicts,
            default_bus_conflicts(mapper.value, submapper),
            inputs.source,
        ),
        expansion_audio: inputs.pick(
            |f| f.expansion_audio,
            default_expansion_audio(mapper.value, submapper),
            inputs.source,
        ),
        default_expansion_device: inputs.field(|f| f.default_expansion_device, 0),
    };
    resolve_vrc_legacy_battery(&mut board, input.container);
    validate_geometry(&board, &input.chips, input.trainer, cap)?;
    Ok(board)
}

fn resolve_mirroring(
    inputs: &Inputs<'_>,
    input: &Parsed<'_>,
    mapper: u16,
    submapper: u8,
) -> Resolved<Nametables> {
    let mut resolved = inputs.field(|f| f.mirroring, default_mirroring(mapper, submapper));
    if mapper == 78
        && input.container == NesContainer::Ines1
        && resolved.provenance == Provenance::Ines1Header
        && resolved.value == Nametables::Fixed(Mirroring::FourScreen)
    {
        resolved.value = Nametables::MapperControlled;
        resolved.provenance = Provenance::Inferred(Inference::LegacyBoard);
    }
    if (mapper, submapper) == (32, 1) {
        resolved.value = Nametables::Fixed(Mirroring::OneScreenLow);
    }
    resolved
}

fn resolve_submapper(inputs: &Inputs<'_>, input: &Parsed<'_>, mapper: u16) -> Resolved<u8> {
    let mut submapper = inputs.pick(
        |f| f.submapper,
        Resolved::new(
            0,
            if input.container == NesContainer::Ines1 {
                Provenance::Inferred(Inference::LegacyBoard)
            } else {
                Provenance::Default
            },
        ),
        inputs.source,
    );
    if mapper == 34 && submapper.value == 0 {
        submapper.value = infer_submapper(mapper, submapper.value, input.chips.chr_len());
        submapper.provenance = Provenance::Inferred(Inference::SubmapperZero);
    }
    if submapper.value == 0
        && matches!(mapper, 21 | 23 | 25 | 85)
        && !matches!(submapper.provenance, Provenance::Inferred(_))
    {
        submapper.provenance = Provenance::Inferred(Inference::SubmapperZero);
    }
    if submapper.value == 0 {
        let inferred = Provenance::Inferred(Inference::SubmapperZero);
        match mapper {
            16 | 94 | 180 => submapper.provenance = inferred,
            257 => {
                submapper.value = if input.chips.prg_len() < 512 * KIB {
                    1
                } else {
                    2
                };
                submapper.provenance = inferred;
            }
            78 => {
                let holy_diver = input.container == NesContainer::Ines1
                    && inputs.header.mirroring == Some(Nametables::Fixed(Mirroring::FourScreen));
                submapper.value = if holy_diver { 3 } else { 1 };
                submapper.provenance = inferred;
            }
            // The trimmed dump of this 4-in-1 cartridge has no outer latch.
            191 if input.container == NesContainer::Ines1 && input.chips.chr_len() == 256 * KIB => {
                submapper.value = 1;
                submapper.provenance = inferred;
            }
            210 => {
                let battery = inputs.field(|f| f.battery, false).value;
                let ram = inputs.field(|f| f.prg_ram_bytes, 0).value;
                let nvram = inputs.field(|f| f.prg_nvram_bytes, 0).value;
                submapper.value = if battery || ram != 0 || nvram != 0 {
                    1
                } else {
                    2
                };
                submapper.provenance = inferred;
            }
            _ => {}
        }
    }
    submapper
}

fn resolve_prg_memory(
    inputs: &Inputs<'_>,
    input: &Parsed<'_>,
    mapper: u16,
    submapper: u8,
    battery: bool,
) -> (Resolved<usize>, Resolved<usize>) {
    if let Some(memory) = tier2_legacy_memory(inputs, input, mapper, submapper, battery) {
        return memory;
    }
    let cap = memory_aperture(mapper, submapper);
    let nina = (mapper, submapper) == (34, 1);
    let mmc6 = (mapper, submapper) == (4, 1);
    let legacy_prg = if mmc6 {
        KIB
    } else if (input.container == NesContainer::Ines1
        && cap.is_some()
        && matches!(mapper, 1 | 4 | 5 | 9 | 10 | 19 | 69 | 155))
        || (nina && matches!(input.container, NesContainer::Ines1 | NesContainer::Unif))
    {
        8 * KIB
    } else {
        0
    };
    let legacy_mmc1 = is_mmc1(mapper) && input.container == NesContainer::Ines1;
    let legacy_mmc5 = mapper == 5 && input.container == NesContainer::Ines1;
    let legacy_mmc24 = matches!(mapper, 9 | 10) && input.container == NesContainer::Ines1;
    let legacy_n163 = mapper == 19 && input.container == NesContainer::Ines1;
    let legacy_battery = battery
        && (nina
            || legacy_mmc1
            || legacy_mmc5
            || legacy_mmc24
            || legacy_n163
            || (mmc6 && input.container == NesContainer::Unif));
    let mut prg_nvram_bytes = inputs.pick(
        |f| f.prg_nvram_bytes,
        inferred_ram(if legacy_battery { legacy_prg } else { 0 }),
        inputs.source,
    );
    let mut prg_ram_bytes = inputs.pick(
        |f| f.prg_ram_bytes,
        inferred_ram(if prg_nvram_bytes.value == 0 {
            legacy_prg
        } else {
            0
        }),
        inputs.source,
    );
    if mapper == 4
        && input.container == NesContainer::Ines1
        && battery
        && prg_nvram_bytes.provenance == Provenance::Default
        && matches!(
            prg_ram_bytes.provenance,
            Provenance::Ines1Header | Provenance::Inferred(Inference::LegacyRam)
        )
    {
        prg_nvram_bytes = prg_ram_bytes;
        prg_ram_bytes = inferred_ram(0);
    }
    if mmc6 && prg_ram_bytes.value == 0 && prg_nvram_bytes.value == 0 {
        if battery {
            prg_nvram_bytes = inferred_ram(KIB);
        } else {
            prg_ram_bytes = inferred_ram(KIB);
        }
    }
    // The legacy header reports total PRG memory with a single battery flag.
    // Infer the two chips of an iNES SOROM or MMC5 ETROM profile from that shared size.
    if (legacy_mmc1 && input.chips.prg_len() <= 256 * KIB || legacy_mmc5)
        && prg_nvram_bytes.provenance == Provenance::Ines1Header
        && prg_nvram_bytes.value == 16 * KIB
        && prg_ram_bytes.provenance == Provenance::Default
    {
        prg_nvram_bytes = inferred_ram(8 * KIB);
        prg_ram_bytes = inferred_ram(8 * KIB);
    }
    (prg_ram_bytes, prg_nvram_bytes)
}

#[allow(
    clippy::match_same_arms,
    reason = "each board keeps its own arm, so that two boards never share a line"
)]
fn tier2_legacy_memory(
    inputs: &Inputs<'_>,
    input: &Parsed<'_>,
    mapper: u16,
    submapper: u8,
    battery: bool,
) -> Option<(Resolved<usize>, Resolved<usize>)> {
    let legacy = matches!(input.container, NesContainer::Ines1 | NesContainer::Unif);
    let (ram, nvram) = match (mapper, submapper) {
        (16, 0) => (0, 256),
        (157, _) if legacy => (0, usize::from(battery) * 128),
        (159, _) => (0, 128),
        (16, 5) if legacy => (0, usize::from(battery) * 256),
        (80 | 207, _) if legacy => split_memory(128, battery),
        (514, _) => (8 * KIB, 0),
        (552, _) => split_memory(5 * KIB, battery),
        (153, _) if legacy => (0, 8 * KIB),
        (73, _) if legacy => split_memory(8 * KIB, battery),
        (190, _) if legacy => split_memory(8 * KIB, battery),
        (246, _) if legacy => split_memory(2 * KIB, battery),
        (74 | 192, _) if legacy => split_memory(8 * KIB, battery),
        (195, _) if legacy => split_memory(8 * KIB, battery),
        (176, _) if legacy => split_memory(8 * KIB, battery),
        (191 | 194 | 245 | 249, _) if legacy => split_memory(8 * KIB, battery),
        (156 | 518, _) if legacy => split_memory(8 * KIB, battery),
        (198, _) if legacy => (4 * KIB, 8 * KIB),
        (199, _) if legacy => split_memory(32 * KIB, battery),
        (224 | 268, _) if legacy => split_memory(8 * KIB, battery),
        (210, 1) if legacy => split_memory(2 * KIB, battery),
        (162 | 163, _) if legacy => split_memory(8 * KIB, battery),
        (164, _) if legacy => (0, 512),
        (165, _) if legacy => split_memory(8 * KIB, battery),
        (167, _) if legacy => split_memory(8 * KIB, battery),
        (178, 0) if legacy => split_memory(32 * KIB, battery),
        (105, _) if input.container == NesContainer::Ines1 => split_memory(8 * KIB, battery),
        (118, _) if input.container == NesContainer::Ines1 => split_memory(8 * KIB, battery),
        (18 | 32 | 68, _) if legacy && battery => (0, 8 * KIB),
        (90 | 209 | 211, _) if legacy && battery => (0, 8 * KIB),
        (177 | 240 | 241, _) if legacy => split_memory(8 * KIB, battery),
        (227 | 242, _) if legacy && battery => (0, 8 * KIB),
        (252 | 253, _) if legacy => split_memory(8 * KIB, battery),
        _ => return None,
    };
    // These boards use specific chip capacities. iNES 1.0 units cannot
    // represent the sub-8 KiB chips.
    let mut hints = *inputs.header;
    if input.container == NesContainer::Ines1
        && matches!(
            mapper,
            16 | 80 | 153 | 157 | 159 | 164 | 198 | 207 | 210 | 246
        )
    {
        hints.prg_ram_bytes = None;
        hints.prg_nvram_bytes = None;
    }
    // The Subor Karaoke census header omits the board's work RAM.
    if mapper == 514 && hints.prg_ram_bytes == Some(0) {
        hints.prg_ram_bytes = None;
    }
    if mapper == 552 {
        x1_017_memory_hints(&mut hints);
    }
    if (mapper, submapper) == (16, 0) && hints.prg_nvram_bytes == Some(0) {
        hints.prg_nvram_bytes = None;
    }
    let inputs = Inputs {
        explicit: inputs.explicit,
        matches: inputs.matches,
        header: &hints,
        source: inputs.source,
    };
    Some((
        inputs.pick(|f| f.prg_ram_bytes, inferred_ram(ram), inputs.source),
        inputs.pick(|f| f.prg_nvram_bytes, inferred_ram(nvram), inputs.source),
    ))
}

/// Headers cannot state the 5 KiB inside the Taito X1-017. Read 8 KiB as that
/// chip, and no memory at all as "not stated".
fn x1_017_memory_hints(hints: &mut HardwareFields) {
    let fields = [&mut hints.prg_ram_bytes, &mut hints.prg_nvram_bytes];
    let stated = fields.iter().any(|bytes| bytes.unwrap_or(0) != 0);
    for bytes in fields {
        *bytes = match *bytes {
            Some(size) if size == 8 * KIB => Some(5 * KIB),
            other if stated => other,
            _ => None,
        };
    }
}

const fn split_memory(size: usize, battery: bool) -> (usize, usize) {
    if battery { (0, size) } else { (size, 0) }
}

fn inferred_ram(bytes: usize) -> Resolved<usize> {
    Resolved::new(
        bytes,
        if bytes == 0 {
            Provenance::Default
        } else {
            Provenance::Inferred(Inference::LegacyRam)
        },
    )
}

const fn infer_submapper(mapper: u16, submapper: u8, chr_len: usize) -> u8 {
    match (mapper, submapper, chr_len) {
        (34, 0, 0) => 2,
        (34, 0, _) => 1,
        _ => submapper,
    }
}

fn default_bus_conflicts(mapper: u16, submapper: Resolved<u8>) -> Resolved<bool> {
    if super::tier2::geometry::always_conflicts(mapper) {
        return Resolved::new(true, Provenance::Default);
    }
    if !matches!(mapper, 2 | 3 | 7 | 11 | 34 | 66 | 94 | 180)
        || (mapper == 34 && submapper.value == 1)
    {
        return Resolved::new(false, Provenance::Default);
    }
    match submapper.value {
        1 => Resolved::new(false, submapper.provenance),
        2 => Resolved::new(true, submapper.provenance),
        _ => Resolved::new(mapper == 11, Provenance::Inferred(Inference::SubmapperZero)),
    }
}

const fn default_expansion_audio(mapper: u16, submapper: Resolved<u8>) -> Resolved<bool> {
    match mapper {
        19 if submapper.value == 2 => Resolved::new(false, submapper.provenance),
        5 | 19 | 24 | 26 | 515 => Resolved::new(true, Provenance::Default),
        69 => match submapper.value {
            1 => Resolved::new(true, submapper.provenance),
            2 => Resolved::new(false, submapper.provenance),
            _ => Resolved::new(false, Provenance::Inferred(Inference::SubmapperZero)),
        },
        85 => match submapper.value {
            2 => Resolved::new(true, submapper.provenance),
            1 => Resolved::new(false, submapper.provenance),
            _ => Resolved::new(false, Provenance::Inferred(Inference::SubmapperZero)),
        },
        _ => Resolved::new(false, Provenance::Default),
    }
}

const fn default_mirroring(mapper: u16, submapper: u8) -> Nametables {
    if mapper == 32 && submapper == 1 {
        return Nametables::Fixed(Mirroring::OneScreenLow);
    }
    if matches!(mapper, 13 | 96) {
        return Nametables::Fixed(Mirroring::Vertical);
    }
    if super::tier2::geometry::mapper_mirroring(mapper, submapper) {
        return Nametables::MapperControlled;
    }
    if matches!(
        (mapper, submapper),
        (
            1 | 4 | 5 | 7 | 9 | 10 | 19 | 21 | 22 | 23 | 24 | 25 | 26 | 69 | 85 | 155,
            _
        ) | (71, 1)
    ) {
        Nametables::MapperControlled
    } else {
        Nametables::Fixed(Mirroring::Horizontal)
    }
}

fn validate_mapper(mapper: u16, submapper: u8) -> Result<(), LoadError> {
    let supported = match mapper {
        0 | 5 | 9 | 10 | 22 | 24 | 26 | 155 => submapper == 0,
        1 => matches!(submapper, 0 | 5),
        2 | 3 | 7 | 11 | 21 | 34 | 66 | 69 | 85 => submapper <= 2,
        4 => matches!(submapper, 0 | 1 | 3 | 4 | 5),
        19 => matches!(submapper, 0 | 2..=5),
        23 | 25 => submapper <= 3,
        71 | 206 => submapper <= 1,
        _ => super::tier2::geometry::profile(mapper)
            .ok_or(LoadError::UnsupportedBoard { mapper, submapper })?
            .supports(submapper),
    };
    if !supported {
        return Err(LoadError::UnsupportedSubmapper { mapper, submapper });
    }
    Ok(())
}

fn unif_board_suffix(name: &str) -> &str {
    ["NES-", "HVC-", "UNL-", "BTL-", "BMC-"]
        .into_iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(name)
}

fn tier2_unif_board(name: &str) -> Option<(u16, u8)> {
    if let Some(number) = name.strip_prefix("JALECO-JF-")
        && number.len() == 2
        && number
            .parse::<u8>()
            .is_ok_and(|number| (23..=40).contains(&number))
    {
        return Some((18, 0));
    }
    Some(match name {
        "BANDAI-FCG-1" | "BANDAI-FCG-2" => (16, 4),
        "BANDAI-LZ93D50" => (16, 5),
        "BANDAI-FCG-3" => (153, 0),
        "BANDAI-74*161/161/32" => (70, 0),
        "BANDAI-74*161/161/32A" => (152, 0),
        "IREM-G101" => (32, 0),
        "IREM-G101A" => (32, 1),
        "IREM-H3001" => (65, 0),
        "IREM-IF-12" => (78, 3),
        "JALECO-JF-05" | "JALECO-JF-06" | "JALECO-JF-07" | "JALECO-JF-08" | "JALECO-JF-09"
        | "JALECO-JF-10" => (87, 0),
        "JALECO-JF-11" | "JALECO-JF-14" => (140, 0),
        "JALECO-JF-13" => (86, 0),
        "JALECO-JF-17" => (72, 0),
        "UNL-H2288" => (123, 0),
        "UNL-SHERO" => (262, 0),
        "UNL-KOF97" => (263, 0),
        "UNL-SL1632" => (14, 0),
        "UNL-DRAGONFIGHTER" => (292, 0),
        "UNL-TF1201" => (298, 0),
        "UNL-8237" => (215, 0),
        "UNL-8237A" => (215, 1),
        "UNL-SA-9602B" => (513, 0),
        "UNL-Sachen-8259A" => (141, 0),
        "UNL-Sachen-8259B" => (138, 0),
        "UNL-Sachen-8259C" => (139, 0),
        "UNL-Sachen-8259D" => (137, 0),
        "UNL-Sachen-74LS374N" => (150, 0),
        "JALECO-JF-16" => (78, 1),
        "TAITO-TC0190" => (33, 0),
        "TAITO-TC0690" => (48, 0),
        "TAITO-X1-005" => (80, 0),
        "TAITO-X1-005A" => (207, 0),
        "TENGEN-800032" => (64, 0),
        "SUNSOFT-1" => (184, 0),
        "SUNSOFT-2" => (93, 0),
        "SUNSOFT-4" => (68, 0),
        "KONAMI-VRC-1" => (75, 0),
        "AVE-NINA-03" | "AVE-NINA-06" => (79, 0),
        "NAMCO-3433" | "NAMCO-3443" => (88, 0),
        "NAMCO-3453" => (154, 0),
        "NAMCO-175" => (210, 1),
        "NAMCO-340" => (210, 2),
        "HVC-UN1ROM" => (94, 0),
        "HVC-UNROMA" => (180, 0),
        "CAMERICA-BF9096" => (232, 0),
        "CAMERICA-BF9096A" => (232, 1),
        "ACTION53" => (28, 0),
        "UNL-22211" => (132, 0),
        "UNL-YOKO" => (264, 0),
        "UNL-DANCE2000" => (518, 0),
        "UNL-RT-01" => (328, 0),
        "3D-BLOCK" => (355, 0),
        "UNL-EH8813A" => (519, 0),
        "BMC-GF-401CD" => (285, 1),
        "DREAMTECH01" => (521, 0),
        "UNL-PCI556" => (38, 0),
        "UNL-SA-72008" => (133, 0),
        "COOLBOY" => (268, 0),
        "MINDKIDS" => (268, 1),
        _ => return None,
    })
}

fn unif_board(name: &str, fields: &mut HardwareFields) {
    let (mapper, submapper, audio) = match name {
        "NES-SEROM" | "NES-SHROM" | "NES-SH1ROM" => (1, 5, None),
        "NES-TKSROM" | "NES-TLSROM" => (118, 0, None),
        "NES-TQROM" => (119, 0, None),
        "CAMERICA-BF9097" => (71, 1, None),
        "AVE-NINA-001" => (34, 1, None),
        "NES-BNROM" => (34, 2, None),
        "SUNSOFT-5B" => (69, 0, Some(true)),
        "SUNSOFT-FME-7" => (69, 0, Some(false)),
        "NAMCOT-163" | "HVC-NAMCOT-163" | "NES-NAMCOT-163" => (19, 0, Some(true)),
        "KONAMI-VRC-7" | "KONAMI-VRC-7A" => (85, 2, Some(true)),
        "KONAMI-VRC-7B" => (85, 1, Some(false)),
        _ => {
            let Some((mapper, submapper)) =
                tier2_unif_board(name).or_else(|| canonical_unif_board(unif_board_suffix(name)))
            else {
                return;
            };
            (mapper, submapper, None)
        }
    };
    fields.mapper = Some(mapper);
    fields.submapper = Some(submapper);
    fields.expansion_audio = audio;
    if name.starts_with("HVC-") {
        fields.console = Some(Console::Famicom);
    }
    let board = name
        .strip_prefix("NES-")
        .or_else(|| name.strip_prefix("HVC-"))
        .unwrap_or(name);
    if matches!(board, "TR1ROM" | "TVROM" | "DRROM" | "UNL-SHERO") && fields.mirroring.is_none() {
        fields.mirroring = Some(Nametables::Fixed(Mirroring::FourScreen));
    }
    // Only MAPR variants with positively specified memory layouts imply save RAM.
    let suffix = unif_board_suffix(name);
    let board = if matches!(
        suffix,
        "SNROM" | "SOROM" | "SUROM" | "SXROM" | "EKROM" | "ETROM" | "EWROM"
    ) {
        suffix
    } else {
        board
    };
    let prg_ram = if matches!(
        board,
        "TKSROM" | "SNROM" | "SUROM" | "PEEOROM" | "FJROM" | "FKROM" | "EKROM"
    ) {
        8 * KIB
    } else if matches!(board, "SXROM" | "EWROM") {
        32 * KIB
    } else if matches!(board, "SOROM" | "ETROM") {
        16 * KIB
    } else {
        return;
    };
    match (board, fields.battery) {
        ("SOROM" | "ETROM", Some(true)) => {
            fields.prg_ram_bytes = Some(8 * KIB);
            fields.prg_nvram_bytes = Some(8 * KIB);
        }
        (_, Some(true)) | ("FKROM", None) => fields.prg_nvram_bytes = Some(prg_ram),
        _ => fields.prg_ram_bytes = Some(prg_ram),
    }
}

fn canonical_unif_board(board: &str) -> Option<(u16, u8)> {
    Some(match board {
        "NROM" | "NROM-128" | "NROM-256" | "RROM" => (0, 0),
        "SEROM" | "SHROM" | "SH1ROM" => (1, 5),
        "SAROM" | "SBROM" | "SCROM" | "SC1ROM" | "SFROM" | "SF1ROM" | "SFEXPROM" | "SGROM"
        | "SIROM" | "SJROM" | "SKROM" | "SLROM" | "SL1ROM" | "SL2ROM" | "SL3ROM" | "SLRROM"
        | "SMROM" | "SNROM" | "SOROM" | "SUROM" | "SXROM" => (1, 0),
        "UNROM" | "UOROM" => (2, 0),
        "CNROM" => (3, 0),
        "CPROM" => (13, 0),
        "HKROM" => (4, 1),
        "MC-ACC" | "ACCLAIM-MC-ACC" => (4, 3),
        "MMC3A" => (4, 4),
        "TBROM" | "TCROM" | "TEROM" | "TFROM" | "TGROM" | "TKROM" | "TLROM" | "TL1ROM"
        | "TL2ROM" | "TNROM" | "TR1ROM" | "TSROM" | "TVROM" => (4, 0),
        "ELROM" | "EKROM" | "ETROM" | "EWROM" | "EXROM" => (5, 0),
        "ANROM" | "AMROM" | "AOROM" => (7, 0),
        "PNROM" | "PEEOROM" => (9, 0),
        "FJROM" | "FKROM" => (10, 0),
        "TKSROM" | "TLSROM" => (118, 0),
        "TQROM" => (119, 0),
        "MHROM" | "GNROM" => (66, 0),
        "DRROM" | "DE1ROM" => (206, 0),
        _ => return None,
    })
}

// The decoded PRG-memory window and maximum populated bytes. MMC6 decodes its
// own 1 KiB chip at $7000 with mirrors and separate protection halves.
const fn memory_aperture(mapper: u16, submapper: u8) -> Option<(u16, u16, usize)> {
    match super::tier2::geometry::profile(mapper) {
        Some(profile) if profile.supports(submapper) => {
            return super::tier2::geometry::memory_aperture(mapper, submapper);
        }
        _ => {}
    }
    let capacity = match (mapper, submapper) {
        (4, 1) => return Some((0x7000, 0x1000, KIB)),
        (1, 0) => 32 * KIB,
        (5, _) => 128 * KIB,
        (69, _) => 512 * KIB,
        (0 | 4 | 9 | 10 | 19 | 21 | 22 | 23 | 24 | 25 | 26 | 85 | 155, _) | (34, 1) => 8 * KIB,
        _ => return None,
    };
    Some((0x6000, 0x2000, capacity))
}

fn battery_region(board: &BoardProfile, payload_sha256: [u8; 32]) -> Option<BatteryRam> {
    let bytes = board.prg_nvram_bytes.value;
    let (aperture_start, aperture_bytes, _) =
        memory_aperture(board.mapper.value, board.submapper.value)?;
    (bytes != 0).then(|| {
        BatteryRam::new(SaveKey {
            payload_sha256,
            mapper: board.mapper.value,
            submapper: board.submapper.value,
            aperture_start,
            aperture_bytes,
            bytes,
        })
    })
}

fn internal_battery_region(board: &BoardProfile, payload_sha256: [u8; 32]) -> Option<BatteryRam> {
    if board.mapper.value == 157 {
        // A single adapter is shared by all subcartridges. Its namespace
        // must be independent of the inserted program's payload digest.
        return Some(BatteryRam::new(SaveKey {
            payload_sha256: Sha256::digest(b"Bandai Datach main unit").into(),
            mapper: 157,
            submapper: 0,
            aperture_start: 0x6000,
            aperture_bytes: 0x2000,
            bytes: 256,
        }));
    }
    (board.mapper.value == 19 && board.battery.value).then(|| {
        BatteryRam::new(SaveKey {
            payload_sha256,
            mapper: board.mapper.value,
            submapper: board.submapper.value,
            aperture_start: 0x4800,
            aperture_bytes: 0x0800,
            bytes: 128,
        })
    })
}

const fn vrc_mirroring(mirroring: Nametables) -> Mirroring {
    match mirroring {
        Nametables::Fixed(mode) => mode,
        Nametables::MapperControlled => Mirroring::Vertical,
    }
}

fn resolve_vrc_legacy_battery(board: &mut BoardProfile, container: NesContainer) {
    if container != NesContainer::Ines1
        || !matches!(board.mapper.value, 21 | 22 | 23 | 24 | 25 | 26 | 85)
        || !board.battery.value
        || board.prg_nvram_bytes.provenance != Provenance::Default
    {
        return;
    }
    let bytes = match board.prg_ram_bytes.provenance {
        Provenance::Default => 8 * KIB,
        Provenance::Ines1Header => board.prg_ram_bytes.value,
        _ => return,
    };
    let inferred = Provenance::Inferred(Inference::LegacyRam);
    board.prg_ram_bytes = Resolved::new(0, inferred);
    board.prg_nvram_bytes = Resolved::new(bytes, inferred);
}

fn validate_vrc24_wiring(board: &BoardProfile, variant: Vrc24Variant) -> Result<(), LoadError> {
    let ram = board.prg_ram_bytes.value;
    let nvram = board.prg_nvram_bytes.value;
    if ram != 0 && nvram != 0 {
        return Err(LoadError::Geometry(GeometryError::PrgMemory { ram, nvram }));
    }
    if board.chr_nvram_bytes.value != 0 {
        return Err(LoadError::Geometry(GeometryError::ChrMemory {
            ram: board.chr_ram_bytes.value,
            nvram: board.chr_nvram_bytes.value,
        }));
    }
    if !variant.supports_mirroring(vrc_mirroring(board.mirroring.value)) {
        return Err(LoadError::Geometry(GeometryError::Mirroring(
            board.mirroring.value,
        )));
    }
    if board.bus_conflicts.value {
        return Err(LoadError::Geometry(GeometryError::BusConflicts));
    }
    Ok(())
}

fn validate_vrc6_wiring(board: &BoardProfile) -> Result<(), LoadError> {
    let ram = board.prg_ram_bytes.value;
    let nvram = board.prg_nvram_bytes.value;
    if ram != 0 && nvram != 0 {
        return Err(LoadError::Geometry(GeometryError::PrgMemory { ram, nvram }));
    }
    if board.chr_nvram_bytes.value != 0 {
        return Err(LoadError::Geometry(GeometryError::ChrMemory {
            ram: board.chr_ram_bytes.value,
            nvram: board.chr_nvram_bytes.value,
        }));
    }
    if !Vrc6Variant::supports_mirroring(vrc_mirroring(board.mirroring.value)) {
        return Err(LoadError::Geometry(GeometryError::Mirroring(
            board.mirroring.value,
        )));
    }
    if board.bus_conflicts.value {
        return Err(LoadError::Geometry(GeometryError::BusConflicts));
    }
    Ok(())
}

fn validate_geometry(
    board: &BoardProfile,
    chips: &RomChips<'_>,
    trainer: &[u8],
    aperture: Option<(u16, u16, usize)>,
) -> Result<(), LoadError> {
    if let Some(profile) = super::tier2::geometry::profile(board.mapper.value)
        .filter(|profile| profile.supports(board.submapper.value))
    {
        return profile.validate(board, chips.prg_len(), chips.chr_len(), trainer);
    }
    let ram = board.prg_ram_bytes.value;
    let nvram = board.prg_nvram_bytes.value;
    if ram.saturating_add(nvram) > aperture.map_or(0, |(_, _, capacity)| capacity) {
        return Err(LoadError::Geometry(GeometryError::PrgMemory { ram, nvram }));
    }
    let mapper = board.mapper.value;
    let submapper = board.submapper.value;
    let discrete = matches!(mapper, 2 | 3 | 7 | 11 | 34 | 66 | 71);
    if matches!(mapper, 4 | 206) {
        validate_mmc3_wiring(board, trainer)?;
    }
    if mapper == 5 {
        validate_mmc5_wiring(board, trainer)?;
    }
    if let Some(variant) = Vrc24Variant::from_mapper(mapper, submapper) {
        validate_vrc24_wiring(board, variant)?;
    }
    if Vrc6Variant::from_mapper(mapper).is_some() {
        validate_vrc6_wiring(board)?;
    }
    if let Some(variant) = Mmc24Variant::from_mapper(mapper) {
        validate_mmc24_wiring(board, trainer, variant)?;
    }
    // Mappers 19, 69, and 85 mount at most one external PRG-RAM chip, either volatile or durable.
    if matches!(mapper, 19 | 69 | 85) && ram.min(nvram) != 0 {
        return Err(LoadError::Geometry(GeometryError::PrgMemory { ram, nvram }));
    }
    if (mapper, submapper) == (34, 1) && (ram.max(nvram) != 8 * KIB || ram.min(nvram) != 0) {
        return Err(LoadError::Geometry(GeometryError::PrgMemory { ram, nvram }));
    }
    if matches!(
        (mapper, submapper),
        (1 | 5 | 19 | 71 | 85 | 155, _) | (34, 1)
    ) && board.bus_conflicts.value
    {
        return Err(LoadError::Geometry(GeometryError::BusConflicts));
    }
    if discrete
        && !matches!((mapper, submapper), (7, _) | (71, 1))
        && board.mirroring.value == Nametables::MapperControlled
    {
        return Err(LoadError::Geometry(GeometryError::Mirroring(
            board.mirroring.value,
        )));
    }
    if matches!(mapper, 1 | 5 | 19 | 69 | 85 | 155)
        && board.mirroring.value == Nametables::Fixed(Mirroring::FourScreen)
    {
        return Err(LoadError::Geometry(GeometryError::Mirroring(
            board.mirroring.value,
        )));
    }
    let trainer_ram = if discrete { 8 * KIB } else { trainer.len() };
    let available_ram = if matches!(mapper, 1 | 5 | 155) {
        ram + nvram
    } else {
        ram.max(nvram)
    };
    if !trainer.is_empty() && available_ram < trainer_ram {
        return Err(LoadError::Geometry(GeometryError::Trainer));
    }
    if mapper == 0 {
        return validate_nrom(board, chips);
    }
    let prg = chips.prg_len();
    let (prg_min, prg_unit, prg_max) = match mapper {
        1 if submapper == 5 => (32, 32, 32),
        1 | 71 => (16, 16, 512),
        155 => (16, 16, 256),
        206 if submapper == 1 => (32, 32, 32),
        2 => (16, 16, 4096),
        3 => (16, 16, 32),
        4 | 19 | 69 | 85 => (32, 8, 512),
        5 => (32, 8, 1024),
        7 | 11 => (32, 32, 512),
        34 => (32, 32, if submapper == 1 { 64 } else { 8192 }),
        9 | 206 => (32, 8, 128),
        21 | 22 | 23 | 25 => (32, 8, 256),
        10 | 24 | 26 => (32, 16, 256),
        66 => (32, 32, 128),
        _ => return Err(LoadError::UnsupportedBoard { mapper, submapper }),
    };
    if !(prg_min * KIB..=prg_max * KIB).contains(&prg) || prg % (prg_unit * KIB) != 0 {
        return Err(LoadError::Geometry(GeometryError::PrgRom { bytes: prg }));
    }
    validate_chr(board, chips.chr_len())
}

fn validate_mmc3_wiring(board: &BoardProfile, trainer: &[u8]) -> Result<(), LoadError> {
    let mmc6 = (board.mapper.value, board.submapper.value) == (4, 1);
    let ram = board.prg_ram_bytes.value;
    let nvram = board.prg_nvram_bytes.value;
    if ram.min(nvram) != 0 || (mmc6 && ram.max(nvram) != KIB) {
        return Err(LoadError::Geometry(GeometryError::PrgMemory { ram, nvram }));
    }
    let ram = board.chr_ram_bytes.value;
    let nvram = board.chr_nvram_bytes.value;
    if ram.min(nvram) != 0 {
        return Err(LoadError::Geometry(GeometryError::ChrMemory { ram, nvram }));
    }
    if board.bus_conflicts.value {
        return Err(LoadError::Geometry(GeometryError::BusConflicts));
    }
    let mirroring = board.mirroring.value;
    if !(matches!(
        mirroring,
        Nametables::Fixed(Mirroring::Horizontal | Mirroring::Vertical | Mirroring::FourScreen)
    ) || (board.mapper.value == 4 && mirroring == Nametables::MapperControlled))
    {
        return Err(LoadError::Geometry(GeometryError::Mirroring(mirroring)));
    }
    if !trainer.is_empty() {
        let capacity = board.prg_ram_bytes.value.max(board.prg_nvram_bytes.value);
        if trainer.len() != 512
            || capacity < 512
            || (!mmc6 && 0x1000 % capacity + trainer.len() > capacity)
        {
            return Err(LoadError::Geometry(GeometryError::Trainer));
        }
    }
    Ok(())
}

fn validate_mmc24_wiring(
    board: &BoardProfile,
    trainer: &[u8],
    variant: Mmc24Variant,
) -> Result<(), LoadError> {
    let ram = board.prg_ram_bytes.value;
    let nvram = board.prg_nvram_bytes.value;
    if ram.min(nvram) != 0 || !variant.valid_prg_ram_len(ram.max(nvram)) {
        return Err(LoadError::Geometry(GeometryError::PrgMemory { ram, nvram }));
    }
    if board.bus_conflicts.value {
        return Err(LoadError::Geometry(GeometryError::BusConflicts));
    }
    if !matches!(
        board.mirroring.value,
        Nametables::MapperControlled
            | Nametables::Fixed(Mirroring::Horizontal | Mirroring::Vertical)
    ) {
        return Err(LoadError::Geometry(GeometryError::Mirroring(
            board.mirroring.value,
        )));
    }
    if !trainer.is_empty() && (trainer.len() != 512 || ram.max(nvram) == 0) {
        return Err(LoadError::Geometry(GeometryError::Trainer));
    }
    Ok(())
}

fn validate_mmc5_wiring(board: &BoardProfile, trainer: &[u8]) -> Result<(), LoadError> {
    let ram = board.prg_ram_bytes.value;
    let nvram = board.prg_nvram_bytes.value;
    if !valid_mmc5_ram_geometry(ram, nvram) {
        return Err(LoadError::Geometry(GeometryError::PrgMemory { ram, nvram }));
    }
    if !trainer.is_empty() && (trainer.len() != 512 || ram + nvram < 512) {
        return Err(LoadError::Geometry(GeometryError::Trainer));
    }
    Ok(())
}

fn validate_chr(board: &BoardProfile, chr: usize) -> Result<(), LoadError> {
    let mapper = board.mapper.value;
    let submapper = board.submapper.value;
    let ram = board.chr_ram_bytes.value;
    let nvram = board.chr_nvram_bytes.value;
    let memory = ram.saturating_add(nvram);
    let vrc24 = Vrc24Variant::from_mapper(mapper, submapper);
    let (unit, limit, required_rom) = match (mapper, submapper) {
        (2, _) => (8, 8, false),
        (7 | 71, _) | (34, 2) => (8, 0, false),
        (3, _) => (8, 2048, true),
        (5, _) => (1, 1024, false),
        (11, _) => (8, 128, false),
        (66, _) => (8, 32, true),
        (9 | 10 | 34, _) => (4, 128, true),
        (1 | 155, _) => (4, 128, false),
        (206, _) => (1, 64, true),
        (21 | 22 | 23 | 25, _) => (1, vrc24.map_or(0, Vrc24Variant::chr_rom_limit) / KIB, false),
        _ => (1, 256, false),
    };
    if chr > limit * KIB || chr % (unit * KIB) != 0 || (required_rom && chr == 0) {
        return Err(LoadError::Geometry(GeometryError::ChrRom { bytes: chr }));
    }
    if (nvram != 0
        && matches!(
            mapper,
            1 | 2 | 3 | 5 | 7 | 11 | 19 | 24 | 26 | 34 | 66 | 69 | 71 | 85 | 155
        ))
        || (chr == 0 && memory < 8 * KIB)
        || (chr != 0 && memory != 0)
        || (mapper == 11 && (memory > 128 * KIB || memory % (8 * KIB) != 0))
        || (matches!(mapper, 24 | 26) && memory % (KIB) != 0)
        || (limit <= 8 && memory > 8 * KIB)
        || memory > 256 * KIB
    {
        return Err(LoadError::Geometry(GeometryError::ChrMemory { ram, nvram }));
    }
    Ok(())
}

fn validate_nrom(board: &BoardProfile, chips: &RomChips<'_>) -> Result<(), LoadError> {
    let prg = chips.prg_len();
    if !matches!(prg, 16_384 | 32_768) {
        return Err(LoadError::Geometry(GeometryError::PrgRom { bytes: prg }));
    }
    let chr = chips.chr_len();
    let ram = board.chr_ram_bytes.value;
    let nvram = board.chr_nvram_bytes.value;
    if !matches!(chr, 0 | 8192) {
        return Err(LoadError::Geometry(GeometryError::ChrRom { bytes: chr }));
    }
    if nvram != 0 || ram != 8 * KIB - chr {
        return Err(LoadError::Geometry(GeometryError::ChrMemory { ram, nvram }));
    }
    let ram = board.prg_ram_bytes.value;
    let nvram = board.prg_nvram_bytes.value;
    if !matches!(ram.max(nvram), 0 | 2048 | 4096 | 8192) || ram.min(nvram) != 0 {
        return Err(LoadError::Geometry(GeometryError::PrgMemory { ram, nvram }));
    }
    let mirroring = board.mirroring.value;
    if !matches!(
        mirroring,
        Nametables::Fixed(Mirroring::Horizontal | Mirroring::Vertical | Mirroring::FourScreen)
    ) {
        return Err(LoadError::Geometry(GeometryError::Mirroring(mirroring)));
    }
    if board.bus_conflicts.value {
        return Err(LoadError::Geometry(GeometryError::BusConflicts));
    }
    Ok(())
}
