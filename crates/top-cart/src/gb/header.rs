// SPDX-License-Identifier: MPL-2.0

use super::{
    BoardOverride, CgbSupport, Diagnostics, MapperKind as M, Peripherals, PreferredModel,
    Provenance, ResolveError, RtcKind, UnsupportedMapper,
};

const HEADER: core::ops::Range<usize> = 0x100..0x150;

#[allow(
    clippy::struct_excessive_bools,
    reason = "parsed header capability flags"
)]
#[derive(Clone, Copy)]
pub(super) struct Header {
    pub cgb_flag: u8,
    pub checksum: u8,
    pub sgb: bool,
    kind: u8,
    rom: u8,
    ram: u8,
    valid_checksum: bool,
    recognized: bool,
    tail_menu: bool,
    present: bool,
}

impl Header {
    pub fn parse(head: &[u8], tail: Option<&[u8; 0x50]>) -> Self {
        let header = tail
            .map(<[u8; 0x50]>::as_slice)
            .or_else(|| head.get(HEADER));
        let raw = header.unwrap_or(&[0; 0x50]);
        let checksum = raw[0x4d];
        Self {
            cgb_flag: raw[0x43],
            checksum,
            sgb: raw[0x46] == 3 && raw[0x4b] == 0x33,
            kind: raw[0x47],
            rom: raw[0x48],
            ram: raw[0x49],
            present: header.is_some(),
            valid_checksum: raw[0x34..0x4d]
                .iter()
                .fold(0u8, |sum, &b| sum.wrapping_sub(b).wrapping_sub(1))
                == checksum,
            recognized: has_logo(raw),
            tail_menu: tail.is_some(),
        }
    }

    pub const fn cgb(self) -> CgbSupport {
        CgbSupport::from_flag(self.cgb_flag)
    }

    pub const fn preferred_model(self, sgb: bool) -> PreferredModel {
        if self.cgb().native_mode() {
            if self.cgb_flag & 0x40 == 0 {
                PreferredModel::CgbDual
            } else {
                PreferredModel::Cgb
            }
        } else if sgb {
            PreferredModel::Sgb
        } else {
            PreferredModel::Dmg
        }
    }

    pub fn diagnostics(self, len: usize) -> Diagnostics {
        let declared = match self.rom {
            code @ 0..=8 => Some(0x8000 << code),
            0x52 => Some(72 * 0x4000),
            0x53 => Some(80 * 0x4000),
            0x54 => Some(96 * 0x4000),
            _ => None,
        };
        Diagnostics {
            bad_header_checksum: self.present && !self.valid_checksum,
            invalid_rom_size_code: self.present && declared.is_none(),
            invalid_ram_size_code: self.present && self.ram > 5,
            contradictory_rom_size: declared
                .is_some_and(|declared| self.present && declared != len),
            nonstandard_cgb: matches!(self.cgb(), CgbSupport::NonStandardBit7(_)),
            ..Diagnostics::default()
        }
    }
}

pub(super) fn recognize(
    head: &[u8],
    len: usize,
    header: Header,
    extension: Option<&str>,
) -> Result<(), ResolveError> {
    if foreign(head) {
        return Err(ResolveError::Foreign);
    }
    if !header.present {
        return Err(ResolveError::TruncatedHeader);
    }
    if header.recognized
        || sachen(head).is_some()
        || wisdom_tree(head, header, len)
        || (header.valid_checksum && extension.is_some_and(is_extension))
    {
        Ok(())
    } else {
        Err(ResolveError::Foreign)
    }
}

fn is_extension(extension: &str) -> bool {
    ["gb", "gbc", "cgb", "sgb"]
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known))
}

fn foreign(head: &[u8]) -> bool {
    [
        b"NES\x1a".as_slice(),
        b"PK\x03\x04",
        b"7z\xbc\xaf\x27\x1c",
        b"Rar!",
        b"\x1f\x8b",
        b"\x89PNG",
    ]
    .iter()
    .any(|magic| head.starts_with(magic))
        || head.get(4..12) == Some(b"\x24\xff\xae\x51\x69\x9a\xa2\x21")
        || head.get(0x100..0x104) == Some(b"SEGA")
        || [0x1ff0, 0x3ff0, 0x7ff0]
            .into_iter()
            .any(|at| head.get(at..at + 8) == Some(b"TMR SEGA"))
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let low = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & low);
        }
    }
    !crc
}

fn has_logo(header: &[u8]) -> bool {
    // The verified top half also identifies cartridges with a modified lower
    // half. Store its checksum instead of embedding logo bytes.
    header
        .get(4..0x1c)
        .is_some_and(|logo| crc32(logo) == 0x776b_6f9f)
}

pub(super) fn mmm01(tail: &[u8]) -> bool {
    has_logo(tail) && matches!(tail[0x47], 0x0b..=0x0d | 0x11)
}

fn mbc1m(head: &[u8], len: usize) -> bool {
    let logo = head.get(0x104..0x134);
    let at = |bank: usize| head.get(bank + 0x104..bank + 0x134);
    len >= 0x44000
        && logo.is_some_and(|logo| crc32(logo) == 0x4619_5417)
        && at(0x40000) == logo
        && (len < 0x100000 || at(0x80000) == logo || at(0xc0000) == logo)
}

fn sachen(head: &[u8]) -> Option<M> {
    let signature = |base: usize| {
        head.get(base + 0x04) == Some(&0xce)
            && head.get(base + 0x44) == Some(&0xed)
            && head.get(base + 0x14) == Some(&0x66)
    };
    if head.get(HEADER).is_some_and(has_logo) {
        return None;
    }
    if signature(0x180) {
        Some(M::SachenMmc2)
    } else if signature(0x100)
        || head.get(0x184..0x1b4).is_some_and(|logo| {
            matches!(logo.iter().map(|&b| u16::from(b)).sum::<u16>(), 5542 | 7484)
        })
    {
        Some(M::SachenMmc1)
    } else {
        None
    }
}

fn wisdom_tree(head: &[u8], h: Header, len: usize) -> bool {
    let zero = |range| {
        head.get(range)
            .is_some_and(|bytes: &[u8]| bytes.iter().all(|&b| b == 0))
    };
    let marker = || {
        head[..head.len().min(super::HEAD)]
            .windows(11)
            .any(|w| w.starts_with(b"WISDOM") && w.ends_with(b"TREE"))
    };
    (h.kind == 0xc0 && head.get(0x14a) == Some(&0xd1))
        || (h.kind == 0
            && h.rom == 0
            && len > 0x8000
            && (head.get(0x134..0x13f) == Some(b"WISDOM TREE")
                || (h.checksum == 0xe7 && zero(0xf0..0x100) && zero(0x134..0x14c) && marker())))
}

pub(super) fn wiring(
    head: &[u8],
    len: usize,
    h: Header,
    d: &mut Diagnostics,
) -> Result<(BoardOverride, Provenance), ResolveError> {
    if !h.present {
        return Err(ResolveError::TruncatedHeader);
    }
    let tail = matches!(h.kind, 0x0b..=0x0d) || h.tail_menu;
    let structural = if tail {
        Some(M::Mmm01)
    } else if wisdom_tree(head, h, len) {
        Some(M::WisdomTree)
    } else {
        sachen(head)
    };
    let mapper = structural.map_or_else(|| header_mapper(h.kind), Ok)?;
    let ram_bytes = match mapper {
        M::RomOnly | M::WisdomTree => 0,
        M::RomRam => ram_size(h.ram)?.min(8192),
        M::Mbc2 => 512,
        M::Mbc6 => 32768,
        M::Mbc7
            if head.get(0x134..0x13b) == Some(b"CMASTER")
                && head.get(0x13f..0x143) == Some(b"KCEJ") =>
        {
            512
        }
        M::Mbc7 => 256,
        M::Tama5 => 32,
        _ => ram_size(h.ram)?,
    };
    d.legacy_2k_ram = h.ram == 1 && ram_bytes == 2048;
    d.contradictory_ram = ram_bytes != 0 && matches!(h.kind, 1 | 0x0b | 0x0f | 0x11 | 0x19 | 0x1c);
    let resolved = match mapper {
        M::RomOnly if len > super::HEAD => {
            d.contradictory_rom_size = true;
            M::Mbc3
        }
        M::Mbc1 if mbc1m(head, len) => M::Mbc1m,
        M::Mbc3 if len > 0x20_0000 || ram_bytes > 32768 => M::Mbc30,
        M::Mbc3Rtc if len > 0x20_0000 || ram_bytes > 32768 => M::Mbc30Rtc,
        M::Mbc7 if ram_bytes == 512 => M::Mbc7Wide,
        other => other,
    };
    let battery = matches!(
        h.kind,
        3 | 6 | 9 | 0x0d | 0x0f | 0x10 | 0x13 | 0x1b | 0x1e | 0x20 | 0x22 | 0xfc..=0xff
    );
    let provenance = if structural.is_some() || resolved != mapper {
        Provenance::Heuristic
    } else {
        Provenance::Header
    };
    Ok((
        BoardOverride {
            mapper: resolved,
            ram_bytes,
            battery,
        },
        provenance,
    ))
}

fn header_mapper(code: u8) -> Result<M, ResolveError> {
    Ok(match code {
        0 => M::RomOnly,
        1..=3 => M::Mbc1,
        5 | 6 => M::Mbc2,
        8 | 9 => M::RomRam,
        0x0b..=0x0d => M::Mmm01,
        0x0f | 0x10 => M::Mbc3Rtc,
        0x11..=0x13 => M::Mbc3,
        0x15..=0x17 => M::Mbc4,
        0x19..=0x1b => M::Mbc5,
        0x1c..=0x1e => M::Mbc5Rumble,
        0x20 => M::Mbc6,
        0x22 => M::Mbc7,
        0xfc => M::Camera,
        0xfd => M::Tama5,
        0xfe => M::Huc3,
        0xff => M::Huc1,
        other => {
            return Err(ResolveError::UnsupportedMapper(UnsupportedMapper::Header(
                other,
            )));
        }
    })
}

fn ram_size(code: u8) -> Result<usize, ResolveError> {
    [0, 2048, 8192, 32768, 131_072, 65_536]
        .get(usize::from(code))
        .copied()
        .ok_or(ResolveError::InvalidRamSizeCode(code))
}

pub(super) const fn rtc(mapper: M) -> Option<RtcKind> {
    match mapper {
        M::Mbc3Rtc | M::Mbc30Rtc => Some(RtcKind::Mbc3),
        M::Huc3 => Some(RtcKind::Huc3),
        M::Tama5 => Some(RtcKind::Tama5),
        _ => None,
    }
}

pub(super) const fn peripherals(mapper: M) -> Peripherals {
    Peripherals {
        rumble: matches!(mapper, M::Mbc5Rumble | M::Mbc7 | M::Mbc7Wide | M::NtOld2),
        infrared: matches!(mapper, M::Huc1 | M::Huc3),
        speaker: matches!(mapper, M::Huc3),
        camera: matches!(mapper, M::Camera),
        printer: matches!(mapper, M::Camera),
        tilt: matches!(mapper, M::Mbc7 | M::Mbc7Wide),
        eeprom_bytes: match mapper {
            M::Mbc7 => 256,
            M::Mbc7Wide => 512,
            _ => 0,
        },
        flash_bytes: if matches!(mapper, M::Mbc6) {
            0x10_0000
        } else {
            0
        },
    }
}

pub(super) struct Gbx {
    pub rom_bytes: usize,
    pub mapper_data: [u8; 32],
    ram_bytes: usize,
    kind: [u8; 4],
    battery: bool,
    rumble: bool,
    timer: bool,
}

impl Gbx {
    pub fn parse(footer: &[u8; 64], len: usize) -> Option<Self> {
        let word = |at: usize| Some(u32::from_be_bytes(footer.get(at..at + 4)?.try_into().ok()?));
        let rom_bytes = usize::try_from(word(8)?).ok()?;
        if !footer.ends_with(b"GBX!")
            || word(48)? != 64
            || word(52)? != 1
            || rom_bytes < 0x150
            || rom_bytes.checked_add(64)? != len
        {
            return None;
        }
        Some(Self {
            rom_bytes,
            mapper_data: footer[16..48].try_into().ok()?,
            ram_bytes: usize::try_from(word(12)?).ok()?,
            kind: footer[..4].try_into().ok()?,
            battery: footer[4] != 0,
            rumble: footer[5] != 0,
            timer: footer[6] != 0,
        })
    }

    pub fn wiring(&self) -> Result<BoardOverride, ResolveError> {
        let mapper = match &self.kind {
            b"ROM\0" if self.ram_bytes != 0 => M::RomRam,
            b"ROM\0" => M::RomOnly,
            b"MBC1" => M::Mbc1,
            b"MB1M" => M::Mbc1m,
            b"MBC2" => M::Mbc2,
            b"MBC3" => match (
                self.timer,
                self.rom_bytes > 0x20_0000 || self.ram_bytes > 32768,
            ) {
                (false, false) => M::Mbc3,
                (false, true) => M::Mbc30,
                (true, false) => M::Mbc3Rtc,
                (true, true) => M::Mbc30Rtc,
            },
            b"MBC5" if self.rumble => M::Mbc5Rumble,
            b"MBC5" => M::Mbc5,
            b"MBC6" => M::Mbc6,
            b"MBC7" if self.ram_bytes == 512 => M::Mbc7Wide,
            b"MBC7" => M::Mbc7,
            b"MMM1" => M::Mmm01,
            b"HUC1" => M::Huc1,
            b"HUC3" => M::Huc3,
            b"TAM5" => M::Tama5,
            b"CAMR" => M::Camera,
            b"WISD" => M::WisdomTree,
            b"ROCK" => M::Rocket,
            _ => {
                return Err(ResolveError::UnsupportedMapper(UnsupportedMapper::Gbx(
                    self.kind,
                )));
            }
        };
        let ram_bytes = if mapper == M::Mbc2 {
            512
        } else {
            self.ram_bytes
        };
        Ok(BoardOverride {
            mapper,
            ram_bytes,
            battery: self.battery,
        })
    }
}
