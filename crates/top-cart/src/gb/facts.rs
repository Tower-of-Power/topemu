// SPDX-License-Identifier: MPL-2.0

use super::{
    BoardOverride, CgbSupport, LibraryLabel, MapperKind, Peripherals, PreferredModel, ResolveError,
    UnsupportedMapper,
};

const TABLE: &str = include_str!("fact_table.tsv");

/// Full-image SHA-1 of *Gyogun Tanchiki: Pocket Sonar* (DMG-P-AHWJ, 512 KiB).
pub const POCKET_SONAR_SHA1: [u8; 20] = [
    0x78, 0x8c, 0xdf, 0x14, 0x84, 0x31, 0xb8, 0x2b, 0x53, 0x08, 0xc6, 0x8b, 0x3e, 0x45, 0xb1, 0x33,
    0xa7, 0x07, 0x41, 0x96,
];

/// Exact full-image length of *Gyogun Tanchiki: Pocket Sonar* (32 × 16 KiB banks).
pub const POCKET_SONAR_ROM_BYTES: usize = 524_288;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Classification {
    Tier1(MapperKind),
    Tier2(MapperKind),
    KnownUnsupported(MapperKind),
    Unknown,
}

/// One reviewed catalogue row, including its source revision and media scope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fact {
    pub sha1: [u8; 20],
    pub rom_bytes: usize,
    pub mapper_name: &'static str,
    pub mapper: Option<MapperKind>,
    pub ram_bytes: usize,
    pub battery: bool,
    pub rtc: Option<super::RtcKind>,
    pub peripherals: Peripherals,
    pub sgb: bool,
    pub preferred_model: PreferredModel,
    pub set: &'static str,
    pub evidence: &'static str,
}

impl Fact {
    #[must_use]
    pub const fn classification(self) -> Classification {
        match self.mapper {
            Some(mapper) if mapper.tier1() => Classification::Tier1(mapper),
            Some(mapper) if mapper.tier2() => Classification::Tier2(mapper),
            Some(mapper) => Classification::KnownUnsupported(mapper),
            None => Classification::Unknown,
        }
    }

    pub(super) fn wiring(self) -> Result<BoardOverride, ResolveError> {
        let mapper =
            self.mapper
                .ok_or(ResolveError::UnsupportedMapper(UnsupportedMapper::Fact(
                    self.mapper_name,
                )))?;
        Ok(BoardOverride {
            mapper,
            ram_bytes: self.ram_bytes,
            battery: self.battery,
        })
    }

    pub(super) const fn label(self, fallback: CgbSupport) -> LibraryLabel {
        let bytes = self.set.as_bytes();
        if bytes.len() == 2 && bytes[0] == b'G' && bytes[1] == b'B' {
            LibraryLabel::GameBoy
        } else if bytes.len() == 3 && bytes[0] == b'G' && bytes[1] == b'B' && bytes[2] == b'C' {
            LibraryLabel::GameBoyColor
        } else {
            fallback.label()
        }
    }
}

fn rows() -> impl Iterator<Item = &'static str> {
    TABLE
        .lines()
        .skip_while(|line| line.starts_with('#'))
        .skip(1)
}

/// Read every row in the pinned catalogue, in digest order. An invalid row
/// appears as an error carrying its original text.
pub fn inventory() -> impl Iterator<Item = Result<Fact, &'static str>> {
    rows().map(|line| parse(line).ok_or(line))
}

#[must_use]
pub fn lookup(sha1: [u8; 20]) -> Option<Fact> {
    let mut hex = [0; 40];
    let digits = b"0123456789abcdef";
    for (byte, pair) in sha1.into_iter().zip(hex.chunks_exact_mut(2)) {
        pair.copy_from_slice(&[
            digits[usize::from(byte >> 4)],
            digits[usize::from(byte & 15)],
        ]);
    }
    let line = rows().find(|line| line.as_bytes().starts_with(&hex))?;
    parse(line)
}

#[must_use]
pub fn classify(sha1: [u8; 20]) -> Classification {
    lookup(sha1).map_or(Classification::Unknown, Fact::classification)
}

#[allow(
    clippy::similar_names,
    reason = "fact columns rom_bytes and ram_bytes match Fact field names"
)]
fn parse(line: &'static str) -> Option<Fact> {
    let mut fields = line.split('\t');
    let hex = fields.next()?;
    if hex.len() != 40 {
        return None;
    }
    let mut sha1 = [0; 20];
    for (index, byte) in sha1.iter_mut().enumerate() {
        let start = index * 2;
        *byte = u8::from_str_radix(hex.get(start..start + 2)?, 16).ok()?;
    }
    let set = fields.next()?;
    let rom_bytes = fields.next()?.parse().ok()?;
    let mapper_name = fields.next()?;
    let mapper = mapper_name_to_kind(mapper_name);
    let ram_bytes = fields.next()?.parse().ok()?;
    let battery = bit(fields.next()?)?;
    let rtc = match fields.next()? {
        "none" => None,
        "mbc3" => Some(super::RtcKind::Mbc3),
        "huc3" => Some(super::RtcKind::Huc3),
        "tama5" => Some(super::RtcKind::Tama5),
        _ => return None,
    };
    let mut peripherals = mapper.map_or_else(Peripherals::default, super::header::peripherals);
    for flag in fields.next()?.split(',') {
        match flag {
            "none" | "eeprom" => {}
            "rumble" => peripherals.rumble = true,
            "ir" => peripherals.infrared = true,
            "speaker" => peripherals.speaker = true,
            "camera" => peripherals.camera = true,
            "printer" => peripherals.printer = true,
            "tilt" => peripherals.tilt = true,
            "flash1m" => peripherals.flash_bytes = 0x10_0000,
            _ => return None,
        }
    }
    let sgb = bit(fields.next()?)?;
    let preferred_model = match fields.next()? {
        "DMG" => PreferredModel::Dmg,
        "SGB" => PreferredModel::Sgb,
        "CGB" => PreferredModel::Cgb,
        "CGB_DUAL" => PreferredModel::CgbDual,
        _ => return None,
    };
    let evidence = fields.next()?;
    if fields.next().is_some() || !matches!(set, "GB" | "GBC" | "TEST") || evidence.is_empty() {
        return None;
    }
    let (mapper_name, mapper, ram_bytes, battery, preferred_model) =
        if sha1 == POCKET_SONAR_SHA1 && rom_bytes == POCKET_SONAR_ROM_BYTES {
            (
                "POCKET_SONAR",
                Some(MapperKind::PocketSonar),
                0,
                false,
                PreferredModel::Dmg,
            )
        } else {
            (mapper_name, mapper, ram_bytes, battery, preferred_model)
        };
    Some(Fact {
        sha1,
        rom_bytes,
        mapper_name,
        mapper,
        ram_bytes,
        battery,
        rtc,
        peripherals,
        sgb,
        preferred_model,
        set,
        evidence,
    })
}

fn bit(field: &str) -> Option<bool> {
    match field {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

fn mapper_name_to_kind(name: &str) -> Option<MapperKind> {
    use MapperKind as M;
    Some(match name {
        "ROM_ONLY" => M::RomOnly,
        "ROM_RAM" => M::RomRam,
        "MBC1" => M::Mbc1,
        "MBC1M" => M::Mbc1m,
        "MBC2" => M::Mbc2,
        "MBC3" => M::Mbc3,
        "MBC3_RTC" => M::Mbc3Rtc,
        "MBC30" => M::Mbc30,
        "MBC30_RTC" => M::Mbc30Rtc,
        "MBC5" => M::Mbc5,
        "MBC5_RUMBLE" => M::Mbc5Rumble,
        "MBC6" => M::Mbc6,
        "MBC7_2K" => M::Mbc7,
        "MBC7_4K" => M::Mbc7Wide,
        "CAMERA" => M::Camera,
        "HUC1" => M::Huc1,
        "HUC3" => M::Huc3,
        "TAMA5" => M::Tama5,
        "MMM01" => M::Mmm01,
        "POCKET_SONAR" => M::PocketSonar,
        "WISDOM_TREE" => M::WisdomTree,
        "SACHEN_MMC1" => M::SachenMmc1,
        "SACHEN_MMC2" => M::SachenMmc2,
        "LI_CHENG" => M::LiCheng,
        "BBD" => M::Bbd,
        "HITEK" => M::Hitek,
        "NT_OLD1" => M::NtOld1,
        "NT_OLD2" => M::NtOld2,
        "NT_NEW" => M::NtNew,
        "SINTAX" => M::Sintax,
        "M161" => M::M161,
        "UNL_UNSUPPORTED:chong" => M::Chong,
        "UNL_UNSUPPORTED:gbck003" => M::Gbck003,
        "UNL_UNSUPPORTED:ggb81" => M::Ggb81,
        "UNL_UNSUPPORTED:lasama" => M::Lasama,
        "UNL_UNSUPPORTED:liebao" => M::Liebao,
        "UNL_UNSUPPORTED:newgbchk" => M::NewGbChk,
        "UNL_UNSUPPORTED:rock8" => M::Rock8,
        "UNL_UNSUPPORTED:rocket" => M::Rocket,
        "UNL_UNSUPPORTED:slmulti" => M::SlMulti,
        "UNL_UNSUPPORTED:sm3sp" => M::Sm3Sp,
        "UNL_UNSUPPORTED:tfboot" => M::TfBoot,
        "UNL_UNSUPPORTED:vf001" => M::Vf001,
        "UNL_UNSUPPORTED:yong" => M::Yong,
        _ => return None,
    })
}
