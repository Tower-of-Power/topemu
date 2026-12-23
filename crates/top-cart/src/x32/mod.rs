// SPDX-License-Identifier: MPL-2.0
//! Kernel-free parts of the Mega `EverDrive` PRO cartridge on 32X and 32X CD.
//!
//! The cartridge specification, bank mapper and bus delivery are in
//! `crates/top-core/src/x32/pro.rs`, which owns one instance of each part here.
//! The live Irem M92 window needs a chip crate and is in
//! `crates/top-x32/src/m92.rs`.
//!
//! | Part of the cartridge | Module |
//! |---|---|
//! | `CartFX-HUR` FPGA renderer | [`cartfx`] |
//! | ORFX FPGA renderer | [`orfx`] |
//! | EDIO virtual SD card | `edio` |
//! | MD+ music | `music` |
//!
//! `edio` and `music` hash their media identity, so they need one of the
//! features that bring in `sha2`.

pub mod cartfx;
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub mod edio;
#[cfg(any(feature = "board-exceptions", feature = "identify"))]
pub mod music;
pub mod orfx;

/// Bank registers after reset: window `n` selects bank `n`.
pub const IDENTITY_MAP: [u8; 8] = [0, 1, 2, 3, 4, 5, 6, 7];

/// Mapper control bit that lets the console write to the cartridge memory.
pub const WRITE_ENABLE: u8 = 4;

/// An FPGA model identified by the mounted configuration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FpgaModel {
    #[default]
    Ssf,
    IremM92,
    Orfx,
    CartFxHur,
}

impl FpgaModel {
    /// Identify the board bitstream without loading it as an executable.
    #[must_use]
    pub fn from_sha1(sha1: [u8; 20]) -> Self {
        // `crates/top-core/src/x32/pro.rs` note 7, observation O.
        const M92: [u8; 20] = [
            0xb9, 0x7c, 0x69, 0xdd, 0xa9, 0x7f, 0xd9, 0x05, 0x12, 0x9e, 0x92, 0x97, 0x8d, 0xaa,
            0x58, 0x8e, 0x20, 0xfe, 0xca, 0x56,
        ];
        // Board images only, never ROM identities. See the `orfx` and `cartfx` headers.
        const ORFX: [u8; 20] = [
            0xa5, 0x20, 0xef, 0x38, 0x14, 0x5f, 0xfb, 0xc5, 0x2, 0x7c, 0x66, 0x11, 0x69, 0xaa, 0x9,
            0x7b, 0x62, 0x19, 0x41, 0xb5,
        ];
        const HUR: [u8; 20] = [
            0x33, 0x86, 0x5b, 0xa2, 0x3e, 0x4f, 0x9e, 0xe6, 0x6b, 0x41, 0xff, 0xd5, 0xc9, 0xbe,
            0xdf, 0x74, 0x32, 0xda, 0xce, 0x65,
        ];
        match sha1 {
            M92 => Self::IremM92,
            ORFX => Self::Orfx,
            HUR => Self::CartFxHur,
            _ => Self::Ssf,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProLoadError {
    UnsupportedFpga(FpgaModel),
    LiveM92PlayOnly,
    RendererPlayOnly,
    ProgramTooLarge,
    InvalidSdCard,
    InvalidMusicPack,
}

impl core::fmt::Display for ProLoadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::UnsupportedFpga(FpgaModel::IremM92) =>
                "The live Irem M92 board requires a standalone 32X cartridge.",
            Self::RendererPlayOnly => "The PRO graphics accelerator requires Play with Strict video off.",
            Self::UnsupportedFpga(_) => "Unsupported Mega EverDrive PRO FPGA model.",
            Self::LiveM92PlayOnly =>
                "Live Irem M92 requires the 32X Play profile with Strict video off.",
            Self::ProgramTooLarge => "The program exceeds the 16 MiB Mega EverDrive PRO capacity.",
            Self::InvalidSdCard => "The Mega EverDrive PRO virtual SD card exceeds its limits or contains invalid paths.",
            Self::InvalidMusicPack => "The Mega EverDrive PRO MD+ pack has invalid tracks or exceeds its size limit.",
        })
    }
}

impl core::error::Error for ProLoadError {}
