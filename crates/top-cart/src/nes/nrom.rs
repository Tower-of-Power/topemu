// SPDX-License-Identifier: MPL-2.0
//! Minimal validated iNES / NES 2.0 NROM (mapper 0) loader (`S-NES-BOARD` §§1, 6.1).
//!
//! Full multi-container and tier-1/2 board resolution lands in `#624`–`#667`.
//! Core1 accepts only validated mapper-0 NROM images and refuses every foreign
//! container, non-zero mapper, trainer, Vs. System, PlayChoice-10, extended
//! console, and truncated or oversized payload with typed errors.

#![deny(clippy::float_arithmetic)]

use alloc::boxed::Box;
use core::fmt;
use sha2::{Digest, Sha256};
use top_state::{MemBlock, MemClass, MemId};

use super::board::{AudioStrobe, CpuReadResult, Mirroring, NesBoardTrait, ciram_index};

/// Policy controlling optional `$6000–$7FFF` PRG-RAM on NROM carts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum NromPrgRamPolicy {
    /// Allocate PRG-RAM only when declared by the iNES / NES 2.0 header.
    HeaderOnly = 0,
    /// Always provide 8 KiB PRG-RAM at `$6000–$7FFF` (for Blargg `$6000` test ROMs).
    Always8KiB = 1,
    /// Never map PRG-RAM at `$6000–$7FFF` (`$6000–$7FFF` returns open bus).
    Never = 2,
}

/// Typed validation errors returned by [`NromBoard::from_ines`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NromLoadError {
    /// Image is shorter than the 16-byte iNES header.
    TooShort,
    /// Missing `NES\x1A` container magic.
    InvalidMagic,
    /// Non-regular console type (`Vs. System`, `PlayChoice-10`, or NES 2.0 extended).
    UnsupportedConsole { kind: u8 },
    /// Mapper number other than NROM (`0`).
    UnsupportedMapper { mapper: u16 },
    /// NES 2.0 submapper other than `0`.
    UnsupportedSubmapper { submapper: u8 },
    /// 512-byte trainer is not supported by Core1 NROM.
    TrainerNotSupported,
    /// NES 2.0 miscellaneous ROMs are not supported by Core1 NROM.
    MiscRomsNotSupported { count: u8 },
    /// PRG-ROM length is neither 16 KiB (`NROM-128`) nor 32 KiB (`NROM-256`).
    InvalidPrgSize { bytes: usize },
    /// CHR-ROM length is neither 0 (8 KiB CHR-RAM) nor 8 KiB (CHR-ROM).
    InvalidChrSize { bytes: usize },
    /// Invalid NES 2.0 RAM shift nibble (`15`).
    InvalidRamShift { nibble: u8 },
    /// Image has fewer bytes than declared by the header.
    TruncatedImage { expected: usize, actual: usize },
    /// Image has unexpected trailing bytes past PRG-ROM + CHR-ROM.
    OversizedImage { expected: usize, actual: usize },
}

impl fmt::Display for NromLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::TooShort => f.write_str("image shorter than 16-byte iNES header"),
            Self::InvalidMagic => f.write_str("missing NES\\x1A iNES header magic"),
            Self::UnsupportedConsole { kind } => {
                write!(
                    f,
                    "unsupported NES console type {kind} (Vs./PC10/extended refused)"
                )
            }
            Self::UnsupportedMapper { mapper } => {
                write!(
                    f,
                    "unsupported mapper {mapper}; Core1 supports NROM (0) only"
                )
            }
            Self::UnsupportedSubmapper { submapper } => {
                write!(f, "unsupported NROM submapper {submapper}")
            }
            Self::TrainerNotSupported => f.write_str("512-byte iNES trainer is not supported"),
            Self::MiscRomsNotSupported { count } => {
                write!(f, "NES 2.0 miscellaneous ROMs ({count}) are not supported")
            }
            Self::InvalidPrgSize { bytes } => {
                write!(
                    f,
                    "invalid NROM PRG-ROM size {bytes} (expected 16 KiB or 32 KiB)"
                )
            }
            Self::InvalidChrSize { bytes } => {
                write!(f, "invalid NROM CHR-ROM size {bytes} (expected 0 or 8 KiB)")
            }
            Self::InvalidRamShift { nibble } => {
                write!(f, "invalid NES 2.0 RAM shift nibble {nibble}")
            }
            Self::TruncatedImage { expected, actual } => {
                write!(
                    f,
                    "truncated iNES image: expected {expected} bytes, got {actual}"
                )
            }
            Self::OversizedImage { expected, actual } => {
                write!(
                    f,
                    "oversized iNES image: expected {expected} bytes, got {actual}"
                )
            }
        }
    }
}

impl core::error::Error for NromLoadError {}

const INES_MAGIC: [u8; 4] = *b"NES\x1a";
const HEADER_LEN: usize = 16;
const PRG_16K: usize = 16 * 1024;
const PRG_32K: usize = 32 * 1024;
const CHR_8K: usize = 8 * 1024;
const PRG_RAM_8K: usize = 8 * 1024;

/// Memory block path reserved for cartridge RAM blocks.
const CART_MEM_PATH: [u8; 4] = [3, 0, 0, 0];
const CART_PRG_RAM_KEY: u8 = 1;
const CART_CHR_RAM_KEY: u8 = 2;

/// Validated NROM (mapper 0) cartridge image and optional RAM blocks.
pub struct NromBoard {
    prg_rom: Box<[u8]>,
    chr_rom: Option<Box<[u8]>>,
    chr_ram: Option<MemBlock>,
    prg_ram: Option<MemBlock>,
    mirroring: Mirroring,
    battery: bool,
    confirmed_prg_ram: Option<Box<[u8]>>,
    payload_sha256: [u8; 32],
}

impl NromBoard {
    /// Parse and validate an iNES 1.0 or NES 2.0 NROM image.
    ///
    /// # Errors
    /// Returns a typed [`NromLoadError`] if the header, console type, mapper,
    /// geometry, or image length is invalid or unsupported.
    pub fn from_ines(bytes: &[u8], ram_policy: NromPrgRamPolicy) -> Result<Self, NromLoadError> {
        let header = parse_ines_header(bytes)?;
        let prg_bytes = header.prg_bytes;
        let chr_bytes = header.chr_bytes;

        let expected = HEADER_LEN + prg_bytes + chr_bytes;
        if bytes.len() < expected {
            return Err(NromLoadError::TruncatedImage {
                expected,
                actual: bytes.len(),
            });
        }
        if bytes.len() > expected {
            return Err(NromLoadError::OversizedImage {
                expected,
                actual: bytes.len(),
            });
        }

        let prg_slice = &bytes[HEADER_LEN..HEADER_LEN + prg_bytes];
        let chr_slice = &bytes[HEADER_LEN + prg_bytes..expected];
        let mut hasher = Sha256::new();
        hasher.update(prg_slice);
        hasher.update(chr_slice);
        let payload_sha256: [u8; 32] = hasher.finalize().into();

        let prg_ram_bytes = match ram_policy {
            NromPrgRamPolicy::HeaderOnly => header.header_prg_ram,
            NromPrgRamPolicy::Always8KiB => PRG_RAM_8K,
            NromPrgRamPolicy::Never => 0,
        };
        let prg_ram = (prg_ram_bytes > 0).then(|| {
            let class = if header.battery {
                MemClass::Durable
            } else {
                MemClass::Volatile
            };
            MemBlock::new(
                MemId {
                    path: CART_MEM_PATH,
                    key: CART_PRG_RAM_KEY,
                },
                class,
                prg_ram_bytes,
            )
        });

        let (chr_rom, chr_cram) = if chr_bytes == 0 {
            (
                None,
                Some(MemBlock::new(
                    MemId {
                        path: CART_MEM_PATH,
                        key: CART_CHR_RAM_KEY,
                    },
                    MemClass::Volatile,
                    CHR_8K,
                )),
            )
        } else {
            (Some(Box::<[u8]>::from(chr_slice)), None)
        };

        let confirmed_prg_ram = prg_ram
            .as_ref()
            .filter(|_| header.battery)
            .map(|ram| Box::<[u8]>::from(ram.bytes()));

        Ok(Self {
            prg_rom: Box::<[u8]>::from(prg_slice),
            chr_rom,
            chr_ram: chr_cram,
            prg_ram,
            mirroring: header.mirroring,
            battery: header.battery,
            confirmed_prg_ram,
            payload_sha256,
        })
    }

    /// SHA-256 of the canonical PRG + CHR payload (excluding the 16-byte header).
    #[must_use]
    pub const fn payload_sha256(&self) -> [u8; 32] {
        self.payload_sha256
    }

    /// Hardwired nametable mirroring.
    #[must_use]
    pub const fn mirroring(&self) -> Mirroring {
        self.mirroring
    }

    /// Whether the header declared battery-backed memory.
    #[must_use]
    pub const fn battery(&self) -> bool {
        self.battery
    }

    /// PRG-ROM byte length (`16_384` or `32_768`).
    #[must_use]
    pub fn prg_len(&self) -> usize {
        self.prg_rom.len()
    }

    /// Whether the cartridge uses writable 8 KiB CHR-RAM rather than CHR-ROM.
    #[must_use]
    pub const fn has_chr_ram(&self) -> bool {
        self.chr_ram.is_some()
    }

    /// PRG-RAM byte length (`0`, or up to `8_192`).
    #[must_use]
    pub fn prg_ram_len(&self) -> usize {
        self.prg_ram.as_ref().map_or(0, MemBlock::len)
    }

    /// Side-effect-free CPU read from `$6000–$FFFF`. Returns `None` on open bus.
    #[must_use]
    pub fn peek_prg(&self, addr: u16) -> Option<u8> {
        match addr {
            0x6000..=0x7fff => self.prg_ram.as_ref().map(|ram| {
                let offset = usize::from(addr - 0x6000) % ram.len();
                ram.get(offset).unwrap_or(0)
            }),
            _ => self.prg_rom_byte(self.prg_rom_offset(addr)?),
        }
    }

    /// CPU read from `$6000–$FFFF` (NROM has no read side effects).
    #[must_use]
    pub fn read_prg(&self, addr: u16) -> Option<u8> {
        self.peek_prg(addr)
    }

    /// CPU write to `$6000–$FFFF` (writes PRG-RAM if present; ROM writes ignored).
    pub fn write_prg(&mut self, addr: u16, value: u8) {
        if let Some(ram) = self
            .prg_ram
            .as_mut()
            .filter(|_| (0x6000..=0x7fff).contains(&addr))
        {
            let offset = usize::from(addr - 0x6000) % ram.len();
            let written = ram.set(offset, value);
            debug_assert!(written);
        }
    }

    /// Side-effect-free PPU read from `$0000–$1FFF`.
    #[must_use]
    pub fn peek_chr(&self, addr14: u16) -> u8 {
        let offset = usize::from(addr14 & 0x1fff);
        if let Some(rom) = &self.chr_rom {
            rom[offset]
        } else if let Some(ram) = &self.chr_ram {
            ram.get(offset).unwrap_or(0)
        } else {
            0
        }
    }

    /// PPU write to `$0000–$1FFF` (effective only when CHR-RAM is populated).
    pub fn write_chr(&mut self, addr14: u16, value: u8) {
        if let Some(ram) = &mut self.chr_ram {
            let offset = usize::from(addr14 & 0x1fff);
            let written = ram.set(offset, value);
            debug_assert!(written);
        }
    }

    /// Immutable access to optional PRG-RAM block (for `Stateful::blocks` and tests).
    #[must_use]
    pub const fn prg_ram_block(&self) -> Option<&MemBlock> {
        self.prg_ram.as_ref()
    }

    /// Mutable access to optional PRG-RAM block.
    pub const fn prg_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        self.prg_ram.as_mut()
    }

    /// Immutable access to optional CHR-RAM block.
    #[must_use]
    pub const fn chr_ram_block(&self) -> Option<&MemBlock> {
        self.chr_ram.as_ref()
    }

    /// Mutable access to optional CHR-RAM block.
    pub const fn chr_ram_block_mut(&mut self) -> Option<&mut MemBlock> {
        self.chr_ram.as_mut()
    }
}

impl NesBoardTrait for NromBoard {
    fn write_cpu(&mut self, addr: u16, value: u8, _m2_cycle: u64) -> Option<AudioStrobe> {
        self.write_prg(addr, value);
        None
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        if addr14 < 0x2000 {
            self.write_chr(addr14, value);
        } else {
            ciram[ciram_index(addr14, self.mirroring) & 0x07ff] = value;
        }
    }

    fn prg_rom_len(&self) -> usize {
        self.prg_len()
    }

    fn prg_rom_byte(&self, offset: usize) -> Option<u8> {
        self.prg_rom.get(offset).copied()
    }

    fn prg_rom_offset(&self, addr: u16) -> Option<usize> {
        let offset = addr.checked_sub(0x8000)?;
        Some(usize::from(offset) % self.prg_rom_len())
    }

    fn peek_cpu(&self, addr: u16, _open_bus: u8) -> CpuReadResult {
        self.peek_prg(addr)
            .map_or(CpuReadResult::OpenBus, CpuReadResult::Driven)
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        if addr14 < 0x2000 {
            self.peek_chr(addr14)
        } else {
            ciram[ciram_index(addr14, self.mirroring) & 0x07ff]
        }
    }

    fn nvram_dirty(&self) -> bool {
        self.confirmed_prg_ram
            .as_deref()
            .zip(self.prg_ram.as_ref())
            .is_some_and(|(confirmed, current)| confirmed != current.bytes())
    }

    fn clear_nvram_dirty(&mut self) {
        if let Some((confirmed, current)) = self
            .confirmed_prg_ram
            .as_deref_mut()
            .zip(self.prg_ram.as_ref())
        {
            confirmed.copy_from_slice(current.bytes());
        }
    }

    fn mirroring(&self) -> Mirroring {
        self.mirroring
    }
}

struct ParsedInesHeader {
    prg_bytes: usize,
    chr_bytes: usize,
    header_prg_ram: usize,
    mirroring: Mirroring,
    battery: bool,
}

fn parse_ines_header(bytes: &[u8]) -> Result<ParsedInesHeader, NromLoadError> {
    if bytes.len() < HEADER_LEN {
        return Err(NromLoadError::TooShort);
    }
    if bytes[..4] != INES_MAGIC {
        return Err(NromLoadError::InvalidMagic);
    }

    let b4 = bytes[4];
    let b5 = bytes[5];
    let b6 = bytes[6];
    let b7 = bytes[7];
    let b8 = bytes[8];
    let b9 = bytes[9];
    let b10 = bytes[10];
    let b11 = bytes[11];
    let b14 = bytes[14];

    let is_nes2_tag = (b7 & 0x0c) == 0x08;
    let is_clean_ines1 = (b7 & 0x0c) == 0x00 && bytes[12..16] == [0; 4];

    let (prg_bytes, chr_bytes, mapper, submapper, header_prg_ram) = if is_nes2_tag {
        let console_kind = b7 & 0x03;
        if console_kind != 0 {
            return Err(NromLoadError::UnsupportedConsole { kind: console_kind });
        }
        let misc_roms = b14 & 0x03;
        if misc_roms != 0 {
            return Err(NromLoadError::MiscRomsNotSupported { count: misc_roms });
        }
        let prg = nes2_rom_size(b4, b9 & 0x0f, PRG_16K)
            .ok_or(NromLoadError::InvalidPrgSize { bytes: usize::MAX })?;
        let chr = nes2_rom_size(b5, b9 >> 4, CHR_8K)
            .ok_or(NromLoadError::InvalidChrSize { bytes: usize::MAX })?;
        let mapper = (u16::from(b8 & 0x0f) << 8) | u16::from(b7 & 0xf0) | u16::from(b6 >> 4);
        let submapper = b8 >> 4;
        let vol_prg = nes2_ram_shift(b10 & 0x0f)?;
        let nv_prg = nes2_ram_shift(b10 >> 4)?;
        let _ = nes2_ram_shift(b11 & 0x0f)?;
        let _ = nes2_ram_shift(b11 >> 4)?;
        let ram = vol_prg.max(nv_prg).min(PRG_RAM_8K);
        (prg, chr, mapper, submapper, ram)
    } else if is_clean_ines1 {
        let console_kind = b7 & 0x03;
        if console_kind != 0 {
            return Err(NromLoadError::UnsupportedConsole { kind: console_kind });
        }
        let prg_units = if b4 == 0 { 256usize } else { usize::from(b4) };
        let prg = prg_units.saturating_mul(PRG_16K);
        let chr = usize::from(b5).saturating_mul(CHR_8K);
        let mapper = u16::from((b7 & 0xf0) | (b6 >> 4));
        let ram = if (b6 & 0x02) != 0 || b8 != 0 {
            PRG_RAM_8K
        } else {
            0
        };
        (prg, chr, mapper, 0, ram)
    } else {
        // Archaic / dirty iNES header: sanitize bytes 7..15 per S-NES-BOARD §1.
        let prg_units = if b4 == 0 { 256usize } else { usize::from(b4) };
        let prg = prg_units.saturating_mul(PRG_16K);
        let chr = usize::from(b5).saturating_mul(CHR_8K);
        let mapper = u16::from(b6 >> 4);
        let ram = if (b6 & 0x02) != 0 { PRG_RAM_8K } else { 0 };
        (prg, chr, mapper, 0, ram)
    };

    if (b6 & 0x04) != 0 {
        return Err(NromLoadError::TrainerNotSupported);
    }
    if mapper != 0 {
        return Err(NromLoadError::UnsupportedMapper { mapper });
    }
    if submapper != 0 {
        return Err(NromLoadError::UnsupportedSubmapper { submapper });
    }
    if prg_bytes != PRG_16K && prg_bytes != PRG_32K {
        return Err(NromLoadError::InvalidPrgSize { bytes: prg_bytes });
    }
    if chr_bytes != 0 && chr_bytes != CHR_8K {
        return Err(NromLoadError::InvalidChrSize { bytes: chr_bytes });
    }

    let mirroring = if (b6 & 0x08) != 0 {
        Mirroring::FourScreen
    } else if (b6 & 0x01) != 0 {
        Mirroring::Vertical
    } else {
        Mirroring::Horizontal
    };
    let battery = (b6 & 0x02) != 0;

    Ok(ParsedInesHeader {
        prg_bytes,
        chr_bytes,
        header_prg_ram,
        mirroring,
        battery,
    })
}

fn nes2_rom_size(lsb: u8, msb_nibble: u8, unit: usize) -> Option<usize> {
    if msb_nibble == 0x0f {
        let exponent = u32::from(lsb >> 2);
        if exponent >= 60 {
            return None;
        }
        let multiplier = u64::from(lsb & 0x03) * 2 + 1;
        let bytes = multiplier.checked_shl(exponent)?;
        usize::try_from(bytes).ok()
    } else {
        let units = (usize::from(msb_nibble) << 8) | usize::from(lsb);
        units.checked_mul(unit)
    }
}

const fn nes2_ram_shift(nibble: u8) -> Result<usize, NromLoadError> {
    match nibble {
        0 => Ok(0),
        1..=14 => Ok(64usize << nibble),
        _ => Err(NromLoadError::InvalidRamShift { nibble }),
    }
}
