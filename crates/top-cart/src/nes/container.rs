// SPDX-License-Identifier: MPL-2.0
//! Byte-level media classification and cartridge framing, `S-NES-BOARD` §§1–2.

#![deny(clippy::float_arithmetic)]

use alloc::{boxed::Box, vec::Vec};
use core::{fmt, str};

use super::board::Mirroring;

const KIB: usize = 1024;
const DISK_ID: &[u8] = b"\x01*NINTENDO-HVC*";

/// The cartridge envelope that supplied the evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NesContainer {
    Ines1,
    Nes2,
    Unif,
    Headerless,
}

/// Clock family advertised or requested independently of the console wiring.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Timing {
    Ntsc,
    Pal,
    MultiRegion,
    Dendy,
}

/// Physical console wiring. `Nes` and `Famicom` select the stock front-loader
/// and RF Famicom respectively when run with NTSC timing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Console {
    Nes,
    Nes101,
    Famicom,
    AvFamicom,
}

/// Console class encoded by the cartridge envelope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsoleClass {
    Regular,
    VsSystem {
        ppu: Option<u8>,
        hardware: Option<u8>,
    },
    PlayChoice10,
    Extended(u8),
}

/// Fixed nametable wiring or an explicit indication of board-controlled mirroring.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Nametables {
    Fixed(Mirroring),
    MapperControlled,
}

/// Selective hardware evidence. `None` leaves that field to lower-priority evidence.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HardwareFields {
    pub timing: Option<Timing>,
    pub console: Option<Console>,
    pub mapper: Option<u16>,
    pub submapper: Option<u8>,
    pub mirroring: Option<Nametables>,
    pub prg_ram_bytes: Option<usize>,
    pub prg_nvram_bytes: Option<usize>,
    pub chr_ram_bytes: Option<usize>,
    pub chr_nvram_bytes: Option<usize>,
    pub battery: Option<bool>,
    pub bus_conflicts: Option<bool>,
    pub expansion_audio: Option<bool>,
    pub default_expansion_device: Option<u8>,
}

/// Exact envelope evidence, retained even when a higher precedence field wins.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Header<'a> {
    Ines1 { raw: [u8; 16], dirty: bool },
    Nes2 { raw: [u8; 16] },
    Unif(UnifHeader<'a>),
}

/// UNIF diagnostic metadata and source locations in stream order.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UnifHeader<'a> {
    pub revision: u32,
    pub board_name: &'a str,
    pub title: Option<&'a str>,
    pub dump_info: Option<&'a [u8; 204]>,
    pub chunks: Vec<UnifChunk>,
}

/// A chunk's FourCC, offset of its framing, and declared data length.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnifChunk {
    pub id: [u8; 4],
    pub offset: usize,
    pub length: u32,
}

/// Borrowed ROM chips in ascending address order within each region.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RomChips<'a> {
    pub prg: Vec<&'a [u8]>,
    pub chr: Vec<&'a [u8]>,
}

impl RomChips<'_> {
    /// Total PRG-ROM size.
    #[must_use]
    pub fn prg_len(&self) -> usize {
        self.prg.iter().map(|chip| chip.len()).sum()
    }

    /// Total CHR-ROM size.
    #[must_use]
    pub fn chr_len(&self) -> usize {
        self.chr.iter().map(|chip| chip.len()).sum()
    }
}

/// Validated cartridge framing. Trainer and miscellaneous ROMs are separate
/// from the canonical PRG + CHR payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CartridgeImage<'a> {
    pub header: Header<'a>,
    pub fields: HardwareFields,
    pub class: ConsoleClass,
    pub chips: RomChips<'a>,
    pub trainer: &'a [u8],
    pub misc_rom_count: u8,
    pub tail: &'a [u8],
}

/// Disk envelope routed to the FDS loader for block-level validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiskKind {
    FwNesHeadered,
    FwNesHeaderless,
    Qd,
}

/// Non-executable audio/study container signatures.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioKind {
    Nsf,
    Nsfe,
    Stbx,
}

/// Routing metadata for media outside cartridge execution.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OtherMedia {
    Disk { kind: DiskKind, sides: usize },
    Audio(AudioKind),
}

/// Signature/structure classification. Headerless bytes still require a hash match.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Container<'a> {
    Cartridge(Box<CartridgeImage<'a>>),
    Headerless(&'a [u8]),
    Other(OtherMedia),
}

/// A malformed envelope. Byte offsets refer to the original input.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImageError {
    Truncated { expected: u64, actual: usize },
    ZeroPrgRom,
    RomExponent { offset: u8, exponent: u8 },
    RomSizeOverflow,
    RamShift15 { offset: u8, high_nibble: bool },
    MissingMiscRoms { count: u8, available: usize },
    MissingUnifBoard,
    InvalidUnifChunk(UnifChunk),
    InvalidDisk,
    AmbiguousDisk,
    InvalidInesConsole(u8),
}

impl fmt::Display for ImageError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "invalid NES image: {self:?}")
    }
}

impl core::error::Error for ImageError {}

/// Inspect bytes without consulting filenames or creating a machine.
///
/// # Errors
/// Returns the malformed field or size for a recognized but invalid envelope.
pub fn parse(bytes: &[u8]) -> Result<Container<'_>, ImageError> {
    if bytes.starts_with(b"NES\x1a") {
        return parse_ines(bytes).map(|image| Container::Cartridge(Box::new(image)));
    }
    if bytes.starts_with(b"UNIF") {
        return parse_unif(bytes).map(|image| Container::Cartridge(Box::new(image)));
    }
    if bytes.starts_with(b"FDS\x1a") || bytes.starts_with(DISK_ID) {
        return disk(bytes).map(Container::Other);
    }
    for (magic, kind) in [
        (&b"NESM\x1a"[..], AudioKind::Nsf),
        (&b"NSFE"[..], AudioKind::Nsfe),
        (&b"STBX"[..], AudioKind::Stbx),
    ] {
        if bytes.starts_with(magic) {
            return Ok(Container::Other(OtherMedia::Audio(kind)));
        }
    }
    Ok(Container::Headerless(bytes))
}

fn prefix<const N: usize>(bytes: &[u8]) -> Result<[u8; N], ImageError> {
    bytes.first_chunk().copied().ok_or(ImageError::Truncated {
        expected: u64::try_from(N).unwrap_or(u64::MAX),
        actual: bytes.len(),
    })
}

fn parse_ines(bytes: &[u8]) -> Result<CartridgeImage<'_>, ImageError> {
    let raw = prefix::<16>(bytes)?;
    let nes2 = raw[7] & 0x0c == 0x08;
    let dirty = !nes2 && (raw[7] & 0x0c != 0 || raw[12..] != [0; 4]);
    let flags = raw[6];
    let mirroring = if flags & 8 != 0 {
        Mirroring::FourScreen
    } else if flags & 1 != 0 {
        Mirroring::Vertical
    } else {
        Mirroring::Horizontal
    };
    let mut fields = HardwareFields {
        mapper: Some(u16::from(flags >> 4) | if dirty { 0 } else { u16::from(raw[7] & 0xf0) }),
        mirroring: Some(Nametables::Fixed(mirroring)),
        battery: Some(flags & 2 != 0),
        ..HardwareFields::default()
    };
    let (header, class, prg, chr, misc_rom_count) = if nes2 {
        let class = nes2_fields(raw, &mut fields)?;
        let prg = nes2_size(raw[4], raw[9] & 15, 16 * 1024, 4)?;
        let chr = nes2_size(raw[5], raw[9] >> 4, 8 * 1024, 5)?;
        (Header::Nes2 { raw }, class, prg, chr, raw[14] & 3)
    } else {
        let class = if dirty {
            ConsoleClass::Regular
        } else {
            fields.timing = Some(if raw[9] & 1 == 0 {
                Timing::Ntsc
            } else {
                Timing::Pal
            });
            // Zero is a legacy default-size hint. It does not declare a RAM chip.
            fields.prg_ram_bytes = (raw[8] != 0).then(|| usize::from(raw[8]) * 8 * KIB);
            match raw[7] & 3 {
                0 => ConsoleClass::Regular,
                1 => ConsoleClass::VsSystem {
                    ppu: None,
                    hardware: None,
                },
                2 => ConsoleClass::PlayChoice10,
                bits => return Err(ImageError::InvalidInesConsole(bits)),
            }
        };
        let prg_units = if raw[4] == 0 { 256 } else { u64::from(raw[4]) };
        (
            Header::Ines1 { raw, dirty },
            class,
            prg_units * 16 * 1024,
            u64::from(raw[5]) * 8 * 1024,
            0,
        )
    };
    split_ines(bytes, header, fields, class, (prg, chr), misc_rom_count)
}

fn split_ines<'a>(
    bytes: &'a [u8],
    header: Header<'a>,
    fields: HardwareFields,
    class: ConsoleClass,
    (prg, chr): (u64, u64),
    misc_rom_count: u8,
) -> Result<CartridgeImage<'a>, ImageError> {
    if prg == 0 {
        return Err(ImageError::ZeroPrgRom);
    }
    let raw = match header {
        Header::Ines1 { raw, .. } | Header::Nes2 { raw } => raw,
        Header::Unif(_) => unreachable!(),
    };
    let start = if raw[6] & 4 == 0 { 16 } else { 528 };
    let prg_end = prg.checked_add(start).ok_or(ImageError::RomSizeOverflow)?;
    let end = prg_end
        .checked_add(chr)
        .ok_or(ImageError::RomSizeOverflow)?;
    let truncated = ImageError::Truncated {
        expected: end,
        actual: bytes.len(),
    };
    let end = usize::try_from(end).map_err(|_| truncated)?;
    if bytes.len() < end {
        return Err(truncated);
    }
    let prg_end = usize::try_from(prg_end).map_err(|_| truncated)?;
    let start = usize::try_from(start).map_err(|_| truncated)?;
    let tail = &bytes[end..];
    if tail.len() < usize::from(misc_rom_count) {
        return Err(ImageError::MissingMiscRoms {
            count: misc_rom_count,
            available: tail.len(),
        });
    }
    Ok(CartridgeImage {
        header,
        fields,
        class,
        misc_rom_count,
        tail,
        trainer: &bytes[16..start],
        chips: RomChips {
            prg: alloc::vec![&bytes[start..prg_end]],
            chr: if chr == 0 {
                Vec::new()
            } else {
                alloc::vec![&bytes[prg_end..end]]
            },
        },
    })
}

fn nes2_fields(raw: [u8; 16], fields: &mut HardwareFields) -> Result<ConsoleClass, ImageError> {
    fields.mapper = fields
        .mapper
        .map(|mapper| mapper | (u16::from(raw[8] & 15) << 8));
    fields.submapper = Some(raw[8] >> 4);
    fields.prg_ram_bytes = Some(ram_shift(raw[10] & 15, 10, false)?);
    fields.prg_nvram_bytes = Some(ram_shift(raw[10] >> 4, 10, true)?);
    fields.chr_ram_bytes = Some(ram_shift(raw[11] & 15, 11, false)?);
    fields.chr_nvram_bytes = Some(ram_shift(raw[11] >> 4, 11, true)?);
    fields.timing = Some(match raw[12] & 3 {
        0 => Timing::Ntsc,
        1 => Timing::Pal,
        2 => Timing::MultiRegion,
        _ => Timing::Dendy,
    });
    fields.default_expansion_device = Some(raw[15] & 0x7f);
    Ok(match (raw[7] & 3, raw[13] & 15) {
        (1, ppu) => ConsoleClass::VsSystem {
            ppu: Some(ppu),
            hardware: Some(raw[13] >> 4),
        },
        (2, _) => ConsoleClass::PlayChoice10,
        (3, code @ 1..=15) => ConsoleClass::Extended(code),
        _ => ConsoleClass::Regular,
    })
}

fn nes2_size(lo: u8, hi: u8, unit: u64, offset: u8) -> Result<u64, ImageError> {
    if hi != 15 {
        return Ok(((u64::from(hi) << 8) | u64::from(lo)) * unit);
    }
    let exponent = lo >> 2;
    if exponent >= 60 {
        return Err(ImageError::RomExponent { offset, exponent });
    }
    let multiplier = u64::from((lo & 3) * 2 + 1);
    (1u64 << exponent)
        .checked_mul(multiplier)
        .ok_or(ImageError::RomSizeOverflow)
}

fn ram_shift(nibble: u8, offset: u8, high_nibble: bool) -> Result<usize, ImageError> {
    match nibble {
        0 => Ok(0),
        15 => Err(ImageError::RamShift15 {
            offset,
            high_nibble,
        }),
        n => Ok(64 << n),
    }
}

#[derive(Default)]
struct UnifParts<'a> {
    prg: [Option<&'a [u8]>; 16],
    chr: [Option<&'a [u8]>; 16],
    header: UnifHeader<'a>,
    fields: HardwareFields,
}

fn parse_unif(bytes: &[u8]) -> Result<CartridgeImage<'_>, ImageError> {
    let raw = prefix::<32>(bytes)?;
    let mut parts = UnifParts::default();
    parts.header.revision = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
    let mut offset = 32;
    while offset < bytes.len() {
        let remaining = &bytes[offset..];
        let Some(&[a, b, c, d, l0, l1, l2, l3]) = remaining.first_chunk::<8>() else {
            return Err(ImageError::Truncated {
                expected: u64::try_from(offset).unwrap_or(u64::MAX).saturating_add(8),
                actual: bytes.len(),
            });
        };
        let chunk = UnifChunk {
            id: [a, b, c, d],
            offset,
            length: u32::from_le_bytes([l0, l1, l2, l3]),
        };
        let Some((data, rest)) = usize::try_from(chunk.length)
            .ok()
            .and_then(|len| remaining[8..].split_at_checked(len))
        else {
            return Err(ImageError::InvalidUnifChunk(chunk));
        };
        parts
            .add(chunk, data)
            .ok_or(ImageError::InvalidUnifChunk(chunk))?;
        parts.header.chunks.push(chunk);
        offset = bytes.len() - rest.len();
    }
    if parts.header.board_name.is_empty() {
        return Err(ImageError::MissingUnifBoard);
    }
    let prg: Vec<_> = parts.prg.into_iter().flatten().collect();
    if prg.iter().all(|chip| chip.is_empty()) {
        return Err(ImageError::ZeroPrgRom);
    }
    let chr = parts.chr.into_iter().flatten().collect();
    Ok(CartridgeImage {
        header: Header::Unif(parts.header),
        fields: parts.fields,
        class: ConsoleClass::Regular,
        chips: RomChips { prg, chr },
        trainer: &[],
        misc_rom_count: 0,
        tail: &[],
    })
}

impl<'a> UnifParts<'a> {
    fn add(&mut self, chunk: UnifChunk, data: &'a [u8]) -> Option<()> {
        match &chunk.id {
            b"MAPR" if self.header.board_name.is_empty() => {
                let name = unif_string(data)?;
                if name.is_empty() {
                    return None;
                }
                self.header.board_name = name;
            }
            b"MIRR" => {
                let value = match data {
                    [0] => Nametables::Fixed(Mirroring::Horizontal),
                    [1] => Nametables::Fixed(Mirroring::Vertical),
                    [2] => Nametables::Fixed(Mirroring::OneScreenLow),
                    [3] => Nametables::Fixed(Mirroring::OneScreenHigh),
                    [4] => Nametables::Fixed(Mirroring::FourScreen),
                    [5] => Nametables::MapperControlled,
                    _ => return None,
                };
                set_once(&mut self.fields.mirroring, value)?;
            }
            b"BATR" => {
                let &[flag] = data else { return None };
                set_once(&mut self.fields.battery, flag != 0)?;
            }
            b"TVCI" => {
                let timing = match data {
                    [0] => Timing::Ntsc,
                    [1] => Timing::Pal,
                    [2] => Timing::MultiRegion,
                    _ => return None,
                };
                set_once(&mut self.fields.timing, timing)?;
            }
            b"NAME" => set_once(&mut self.header.title, unif_string(data)?)?,
            b"DINF" => set_once(&mut self.header.dump_info, data.try_into().ok()?)?,
            b"MAPR" => return None,
            [b'P', b'R', b'G', digit] => set_once(&mut self.prg[hex_index(*digit)?], data)?,
            [b'C', b'H', b'R', digit] => set_once(&mut self.chr[hex_index(*digit)?], data)?,
            _ => {}
        }
        Some(())
    }
}

fn set_once<T>(slot: &mut Option<T>, value: T) -> Option<()> {
    if slot.is_some() {
        return None;
    }
    *slot = Some(value);
    Some(())
}

fn hex_index(ascii: u8) -> Option<usize> {
    match ascii {
        b'0'..=b'9' => Some(usize::from(ascii - b'0')),
        b'A'..=b'F' => Some(usize::from(ascii - b'A' + 10)),
        _ => None,
    }
}

fn unif_string(data: &[u8]) -> Option<&str> {
    let nul = data.iter().position(|&byte| byte == 0)?;
    if data[nul..].iter().any(|&byte| byte != 0) {
        return None;
    }
    str::from_utf8(&data[..nul]).ok().map(str::trim)
}

fn disk(bytes: &[u8]) -> Result<OtherMedia, ImageError> {
    const FWNES_SIDE: usize = 65_500;
    const QD_SIDE: usize = 65_536;
    // S-NES-FDS §6: block 1 occupies 56 bytes, followed by two CRC bytes in QD.
    const FW_BLOCK2_OFFSET: usize = 56;
    const QD_BLOCK2_OFFSET: usize = 58;
    if bytes.starts_with(b"FDS\x1a") {
        let raw = prefix::<16>(bytes)?;
        let sides = usize::from(raw[4]);
        if sides == 0 || raw[5..] != [0; 11] || bytes.len() != 16 + sides * FWNES_SIDE {
            return Err(ImageError::InvalidDisk);
        }
        return Ok(OtherMedia::Disk {
            kind: DiskKind::FwNesHeadered,
            sides,
        });
    }
    let fw = bytes.len().is_multiple_of(FWNES_SIDE) && bytes.get(FW_BLOCK2_OFFSET) == Some(&2);
    let qd = bytes.len().is_multiple_of(QD_SIDE) && bytes.get(QD_BLOCK2_OFFSET) == Some(&2);
    let (kind, side_len) = match (fw, qd) {
        (true, false) => (DiskKind::FwNesHeaderless, FWNES_SIDE),
        (false, true) => (DiskKind::Qd, QD_SIDE),
        (true, true) => return Err(ImageError::AmbiguousDisk),
        (false, false) => return Err(ImageError::InvalidDisk),
    };
    Ok(OtherMedia::Disk {
        kind,
        sides: bytes.len() / side_len,
    })
}
