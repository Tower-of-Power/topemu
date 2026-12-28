// SPDX-License-Identifier: MPL-2.0
//! The cartridge boards a player can choose for one game (frontend Q94).
//!
//! "Auto" is the loader's own selection: explicit metadata, then the
//! revision profiles, then the header (`top_cart::Board::select`). Every
//! other choice is an explicit board built from `Board`, `Save` and `Mapper` and
//! handed to the loader as [`MdOptions::cartridge_board`], which wins over
//! the header. The bounded wide-SSF compatibility fallback is automatic for
//! otherwise unidentified images over 32 MiB through 128 MiB, including partial banks.
//!
//! [`MdOptions::cartridge_board`]: top_core::MdOptions::cartridge_board
use alloc::{borrow::ToOwned, format, string::String};
use top_core::{
    MdLoadError,
    cartridge::{
        Board, CartError, Eeprom, Format, Header, Image, Lane, Mapper, ParallelKind, ParallelSave,
        Part, Save, SaveGate, Wiring,
    },
    cartridge_ticks_per_ms,
};

/// The two ROMs of the only Codemasters two-game cartridge, one after the other.
const CODEMASTERS_FIRST_ROM: u32 = 0x8_0000;
const CODEMASTERS_PAIR_BYTES: usize = 0x18_0000;

/// The key of the loader's own selection.
pub const AUTO_BOARD: &str = "auto";

/// One entry of [`BOARD_CHOICES`]: a stable key for the config and the
/// label a menu shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BoardChoice {
    pub key: &'static str,
    pub label: &'static str,
    kind: Kind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Auto,
    Rom,
    HeaderSram,
    Ssf,
    SsfWide8,
    CodemastersPair,
    PierSolar,
    HeaderFlash,
    /// A built mapper that no header names, without a save.
    Plain(Mapper),
    Wd1601,
    Eeprom(Wiring, Part),
}

const fn choice(key: &'static str, label: &'static str, kind: Kind) -> BoardChoice {
    BoardChoice { key, label, kind }
}

/// Every choice, "Auto" first. The serial EEPROM entries are the PCB
/// families and parts of crates/top-cart/src/lib.rs's EEPROM table.
pub const BOARD_CHOICES: &[BoardChoice] = &[
    choice(AUTO_BOARD, "Auto (from the header)", Kind::Auto),
    choice("rom", "ROM only, no save", Kind::Rom),
    choice("sram", "SRAM at the header's range", Kind::HeaderSram),
    choice("ssf", "SSF bank-switching mapper", Kind::Ssf),
    choice(
        "ssf-wide8",
        "Wide SSF mapper (unverified compatibility)",
        Kind::SsfWide8,
    ),
    choice(
        "codemasters-2in1",
        "Codemasters two games, changed by reset",
        Kind::CodemastersPair,
    ),
    choice(
        "pier-solar",
        "Pier Solar (8 MiB + SPI EEPROM)",
        Kind::PierSolar,
    ),
    choice(
        "flash-header",
        "Flash save at the header's range (homebrew)",
        Kind::HeaderFlash,
    ),
    // Reference models of unlicensed boards (`top_cart` `mapper` module, rule 5,
    // U-0165). The loader never infers them.
    choice(
        "realtec-pins",
        "Realtec board, two address lines forced",
        Kind::Plain(Mapper::RealtecPins),
    ),
    choice(
        "realtec-span",
        "Realtec board, base and size registers",
        Kind::Plain(Mapper::RealtecSpan),
    ),
    choice(
        "multicart-base",
        "Multicart, start address from the write address",
        Kind::Plain(Mapper::MulticartBase),
    ),
    choice(
        "multicart-rotate",
        "Multicart, 64 KiB pages from the write address",
        Kind::Plain(Mapper::MulticartRotate),
    ),
    choice(
        "multicart-1800",
        "1800-in-1 multicart",
        Kind::Plain(Mapper::Multicart1800 { menu: 3 }),
    ),
    choice(
        "golden-250",
        "Golden Mega 250-in-1 multicart",
        Kind::Plain(Mapper::Golden250),
    ),
    choice(
        "radica-64",
        "Radica TV game, 64 KiB pages",
        Kind::Plain(Mapper::Radica64),
    ),
    choice(
        "radica-128",
        "Radica TV game, 128 KiB pages",
        Kind::Plain(Mapper::Radica128),
    ),
    choice(
        "wd1601",
        "WD1601 board, two halves and 8 KiB SRAM",
        Kind::Wd1601,
    ),
    choice(
        "eeprom-sega-x24c01",
        "Serial EEPROM, Sega board, X24C01",
        Kind::Eeprom(Wiring::Sega, Part::X24c01),
    ),
    choice(
        "eeprom-ea-x24c01",
        "Serial EEPROM, EA board, X24C01",
        Kind::Eeprom(Wiring::Ea, Part::X24c01),
    ),
    choice(
        "eeprom-acclaim16-x24c02",
        "Serial EEPROM, Acclaim 16-Mbit board, X24C02",
        Kind::Eeprom(Wiring::Acclaim16, Part::X24c02),
    ),
    choice(
        "eeprom-acclaim32-24c02",
        "Serial EEPROM, Acclaim 32-Mbit board, 24C02",
        Kind::Eeprom(Wiring::Acclaim32, Part::At24c02),
    ),
    choice(
        "eeprom-acclaim32-24c04",
        "Serial EEPROM, Acclaim 32-Mbit board, 24C04",
        Kind::Eeprom(Wiring::Acclaim32, Part::At24c04),
    ),
    choice(
        "eeprom-acclaim32-24c16",
        "Serial EEPROM, Acclaim 32-Mbit board, 24C16",
        Kind::Eeprom(Wiring::Acclaim32, Part::At24c16),
    ),
    choice(
        "eeprom-acclaim32-24c65",
        "Serial EEPROM, Acclaim 32-Mbit board, 24C65",
        Kind::Eeprom(Wiring::Acclaim32, Part::C24c65),
    ),
    choice(
        "eeprom-codemasters-24c08",
        "Serial EEPROM, Codemasters board, 24C08",
        Kind::Eeprom(Wiring::Codemasters, Part::At24c08),
    ),
    choice(
        "eeprom-codemasters-24c16",
        "Serial EEPROM, Codemasters board, 24C16",
        Kind::Eeprom(Wiring::Codemasters, Part::At24c16),
    ),
    choice(
        "eeprom-codemasters-24c65",
        "Serial EEPROM, Codemasters board, 24C65",
        Kind::Eeprom(Wiring::Codemasters, Part::C24c65),
    ),
];

/// The choice with this key. An unknown key, such as one a later build
/// wrote, is `None`; the caller keeps it in the file and uses "Auto".
#[must_use]
pub fn board_choice(key: &str) -> Option<&'static BoardChoice> {
    BOARD_CHOICES.iter().find(|choice| choice.key == key)
}

impl BoardChoice {
    /// The explicit board this choice stands for, or `None` for "Auto".
    ///
    /// # Errors
    /// The image cannot be decoded, or it does not fit the choice: a header
    /// that declares no such save, or the wrong size for a fixed layout
    /// (`CartError::Board`).
    pub fn board(
        &self,
        bytes: &[u8],
        format: Format,
        pal: bool,
    ) -> Result<Option<Board>, MdLoadError> {
        let ticks = cartridge_ticks_per_ms(pal);
        let rom = Board::linear(ticks);
        Ok(Some(match self.kind {
            Kind::Auto => return Ok(None),
            Kind::Rom => rom,
            Kind::HeaderSram => Board {
                save: Save::Parallel(
                    header_sram(bytes, format)?.ok_or(MdLoadError::Cartridge(CartError::Board))?,
                ),
                ..rom
            },
            Kind::Ssf | Kind::SsfWide8 => Board {
                mapper: if self.kind == Kind::SsfWide8 {
                    Mapper::SsfWide8
                } else {
                    Mapper::Ssf
                },
                save: header_sram(bytes, format)?.map_or(Save::None, Save::Parallel),
                ..rom
            },
            Kind::PierSolar => {
                // All five profiles use the same 16 banks and first boot slice.
                let image = Image::load(bytes, format).map_err(MdLoadError::Image)?;
                if image.bytes().len() != 0x80_0000 {
                    return Err(MdLoadError::Cartridge(CartError::Board));
                }
                Board {
                    mapper: Mapper::PierSolar { boot_offset: 0 },
                    ..rom
                }
            }
            Kind::CodemastersPair => {
                let image = Image::load(bytes, format).map_err(MdLoadError::Image)?;
                if image.bytes().len() != CODEMASTERS_PAIR_BYTES {
                    return Err(MdLoadError::Cartridge(CartError::Board));
                }
                Board {
                    mapper: Mapper::Codemasters2In1 {
                        split: CODEMASTERS_FIRST_ROM,
                    },
                    ..rom
                }
            }
            Kind::HeaderFlash => {
                let image = Image::load(bytes, format).map_err(MdLoadError::Image)?;
                let flash = image
                    .header()
                    .and_then(Header::flash_save)
                    .ok_or(MdLoadError::Cartridge(CartError::Board))?;
                Board {
                    save: Save::Flash(flash),
                    ..rom
                }
            }
            Kind::Plain(mapper) => Board { mapper, ..rom },
            Kind::Wd1601 => Board {
                mapper: Mapper::Wd1601,
                save: Save::Parallel(ParallelSave {
                    start: 0x20_0000,
                    end: 0x3f_ffff,
                    lane: Lane::Both,
                    bytes: 0x2000,
                    gate: SaveGate::Mapper,
                    kind: ParallelKind::Sram,
                    retained: true,
                    other_lane_rom: false,
                }),
                ..rom
            },
            Kind::Eeprom(wiring, part) => Board {
                save: Save::Eeprom(Eeprom::new(part, wiring, 0, ticks)),
                ..rom
            },
        }))
    }
}

fn header_sram(
    bytes: &[u8],
    format: Format,
) -> Result<Option<top_core::cartridge::ParallelSave>, MdLoadError> {
    let image = Image::load(bytes, format).map_err(MdLoadError::Image)?;
    Ok(image
        .header()
        .and_then(top_core::cartridge::Header::parallel_save))
}

/// The board the loader runs this image on, for an explicit `choice` or
/// none: the same selection the loader makes, so a shell can show it and
/// refuse before it starts a game that would be refused.
///
/// # Errors
/// What the loader returns for a board it cannot select.
pub fn select_board(
    bytes: &[u8],
    format: Format,
    pal: bool,
    explicit: Option<Board>,
) -> Result<Board, MdLoadError> {
    let image = Image::load(bytes, format).map_err(MdLoadError::Image)?;
    Board::select_explained(&image, cartridge_ticks_per_ms(pal), explicit, None)
        .map_err(MdLoadError::from)
}

/// A board in a player's words: the mapper, then the save.
#[must_use]
pub fn describe_board(board: &Board) -> String {
    // The SPI device belongs to the mapper, so the separate save is None.
    if matches!(board.mapper, Mapper::PierSolar { .. }) {
        return "Pier Solar, SPI EEPROM 64 KiB".to_owned();
    }
    let mapper = match board.mapper {
        Mapper::Linear => "ROM".to_owned(),
        Mapper::Ssf => "SSF mapper".to_owned(),
        Mapper::SsfWide8 => "Wide SSF mapper, compatibility profile".to_owned(),
        Mapper::MegaSdSsf2 => "SSF2 mapper".to_owned(),
        Mapper::MegaSdWritable => "MegaSD mapper".to_owned(),
        Mapper::Xband => "XBAND modem cartridge".to_owned(),
        Mapper::Svp => "ROM with SVP chip".to_owned(),
        Mapper::Codemasters2In1 { .. } => "Two ROMs changed by reset".to_owned(),
        Mapper::Multicart1800 { .. } => "1800-in-1 multicart".to_owned(),
        other => format!("{other:?} mapper"),
    };
    let save = match board.save {
        Save::None => "no save".to_owned(),
        Save::Parallel(parallel) => {
            let kind = match parallel.kind {
                ParallelKind::Sram => "SRAM",
                ParallelKind::Fram => "FRAM",
                ParallelKind::ParallelEeprom => "parallel EEPROM",
            };
            let lane = match parallel.lane {
                top_core::cartridge::Lane::Odd => ", odd bytes",
                top_core::cartridge::Lane::Even => ", even bytes",
                top_core::cartridge::Lane::Both => "",
            };
            format!(
                "{kind} {} at ${:06X}–${:06X}{lane}",
                size(parallel.bytes),
                parallel.start,
                parallel.end
            )
        }
        Save::Eeprom(eeprom) => format!(
            "serial EEPROM {} ({} wiring)",
            part(eeprom.part),
            wiring(eeprom.wiring)
        ),
        Save::Flash(_) => "flash save".to_owned(),
    };
    if board.mapper == Mapper::SsfWide8 {
        format!("{mapper}, {save}. Not verified on hardware.")
    } else {
        format!("{mapper}, {save}")
    }
}

/// A board in a few words, for a status chip: "ROM", "SRAM", "SSF + EEPROM".
#[must_use]
pub fn short_board(board: &Board) -> String {
    if matches!(board.mapper, Mapper::PierSolar { .. }) {
        return "Pier Solar + SPI EEPROM".to_owned();
    }
    let mapper = match board.mapper {
        Mapper::Linear => None,
        Mapper::Ssf => Some("SSF".to_owned()),
        Mapper::SsfWide8 => Some("Wide SSF (unverified)".to_owned()),
        Mapper::MegaSdSsf2 => Some("SSF2".to_owned()),
        Mapper::MegaSdWritable => Some("MegaSD".to_owned()),
        Mapper::Xband => Some("XBAND".to_owned()),
        Mapper::Svp => Some("SVP".to_owned()),
        Mapper::Codemasters2In1 { .. } => Some("2 in 1".to_owned()),
        Mapper::Multicart1800 { .. } => Some("1800 in 1".to_owned()),
        other => Some(format!("{other:?}")),
    };
    let save = match board.save {
        Save::None => None,
        Save::Parallel(parallel) => Some(match parallel.kind {
            ParallelKind::Sram => "SRAM",
            ParallelKind::Fram => "FRAM",
            ParallelKind::ParallelEeprom => "EEPROM",
        }),
        Save::Eeprom(_) => Some("EEPROM"),
        Save::Flash(_) => Some("flash"),
    };
    match (mapper, save) {
        (None, None) => "ROM".to_owned(),
        (None, Some(save)) => save.to_owned(),
        (Some(mapper), None) => mapper,
        (Some(mapper), Some(save)) => format!("{mapper} + {save}"),
    }
}

fn size(bytes: u32) -> String {
    if bytes >= 1024 && bytes % 1024 == 0 {
        format!("{} KiB", bytes / 1024)
    } else {
        format!("{bytes} bytes")
    }
}

const fn part(part: Part) -> &'static str {
    match part {
        Part::X24c01 => "X24C01",
        Part::X24c02 => "X24C02",
        Part::At24c01 => "24C01",
        Part::At24c02 => "24C02",
        Part::At24c04 => "24C04",
        Part::At24c08 => "24C08",
        Part::At24c16 => "24C16",
        Part::C24c65 => "24C65",
        Part::C24c256 => "24C256",
    }
}

const fn wiring(wiring: Wiring) -> &'static str {
    match wiring {
        Wiring::Sega => "Sega",
        Wiring::Ea => "EA",
        Wiring::Acclaim16 => "Acclaim 16-Mbit",
        Wiring::Acclaim32 => "Acclaim 32-Mbit",
        Wiring::Codemasters => "Codemasters",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{vec, vec::Vec};
    use top_core::cartridge::{Cartridge, HeaderRule, Provenance};

    fn header(save: Option<(&[u8; 4], u32, u32)>) -> Vec<u8> {
        let mut rom = vec![0; 0x400];
        rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        if let Some((tag, start, end)) = save {
            rom[0x1b0..0x1b4].copy_from_slice(tag);
            rom[0x1b4..0x1b8].copy_from_slice(&start.to_be_bytes());
            rom[0x1b8..0x1bc].copy_from_slice(&end.to_be_bytes());
        }
        rom
    }

    #[test]
    fn keys_are_unique_and_auto_is_first() {
        assert_eq!(BOARD_CHOICES[0].key, AUTO_BOARD);
        for (i, a) in BOARD_CHOICES.iter().enumerate() {
            assert!(
                BOARD_CHOICES[i + 1..].iter().all(|b| b.key != a.key),
                "{}",
                a.key
            );
            assert_eq!(board_choice(a.key), Some(a));
        }
        assert_eq!(board_choice("future-board"), None);
    }

    #[test]
    fn a_choice_overrides_the_header_default() {
        let eeprom = header(Some((b"RA\xe8\x40", 0x20_0001, 0x20_0001)));
        let inferred = select_board(&eeprom, Format::Auto, false, None).unwrap();
        assert_eq!(
            inferred.provenance,
            Provenance::HeaderDefault(HeaderRule::SegaEeprom)
        );
        let sega = board_choice("eeprom-ea-x24c01").unwrap();
        let chosen = sega.board(&eeprom, Format::Auto, false).unwrap();
        let board = select_board(&eeprom, Format::Auto, false, chosen).unwrap();
        assert_eq!(board.provenance, Provenance::Explicit);
        assert_ne!(board.save, inferred.save);
        assert_eq!(
            describe_board(&board),
            "ROM, serial EEPROM X24C01 (EA wiring)"
        );
        // The board carries the region's clock, as the loader's does.
        assert_eq!(board.ticks_per_ms, cartridge_ticks_per_ms(false));
        let pal = sega.board(&eeprom, Format::Auto, true).unwrap().unwrap();
        assert_eq!(pal.ticks_per_ms, cartridge_ticks_per_ms(true));
        // "SRAM at the header's range" needs a standard SRAM declaration.
        assert_eq!(
            board_choice("sram")
                .unwrap()
                .board(&eeprom, Format::Auto, false),
            Err(MdLoadError::Cartridge(CartError::Board))
        );
    }

    #[test]
    fn pier_solar_override_requires_the_release_size_and_names_the_internal_save() {
        let choice = board_choice("pier-solar").unwrap();
        let mut rom = header(None);
        assert_eq!(
            choice.board(&rom, Format::Raw, false),
            Err(MdLoadError::Cartridge(CartError::Board))
        );
        rom.resize(0x80_0000, 0);
        let chosen = choice.board(&rom, Format::Raw, false).unwrap();
        let board = select_board(&rom, Format::Raw, false, chosen).unwrap();
        assert_eq!(board.provenance, Provenance::Explicit);
        assert_eq!(board.mapper, Mapper::PierSolar { boot_offset: 0 });
        assert_eq!(describe_board(&board), "Pier Solar, SPI EEPROM 64 KiB");
        assert_eq!(short_board(&board), "Pier Solar + SPI EEPROM");
    }

    #[test]
    fn the_codemasters_pair_takes_only_both_roms_together() {
        let choice = board_choice("codemasters-2in1").unwrap();
        let mut both = header(None);
        assert_eq!(
            choice.board(&both, Format::Auto, false),
            Err(MdLoadError::Cartridge(CartError::Board))
        );
        both.resize(0x18_0000, 0);
        let board = choice.board(&both, Format::Auto, false).unwrap().unwrap();
        assert_eq!(board.mapper, Mapper::Codemasters2In1 { split: 0x8_0000 });
        assert_eq!(describe_board(&board), "Two ROMs changed by reset, no save");
        assert_eq!(short_board(&board), "2 in 1");
        assert!(select_board(&both, Format::Auto, false, Some(board)).is_ok());
    }

    #[test]
    fn unlicensed_boards_load_and_are_never_inferred() {
        let rom = header(None);
        let automatic = select_board(&rom, Format::Auto, false, None).unwrap();
        assert_eq!(automatic.mapper, Mapper::Linear);
        for (key, mapper) in [
            ("realtec-pins", Mapper::RealtecPins),
            ("realtec-span", Mapper::RealtecSpan),
            ("multicart-base", Mapper::MulticartBase),
            ("multicart-rotate", Mapper::MulticartRotate),
            ("multicart-1800", Mapper::Multicart1800 { menu: 3 }),
            ("golden-250", Mapper::Golden250),
            ("radica-64", Mapper::Radica64),
            ("radica-128", Mapper::Radica128),
            ("wd1601", Mapper::Wd1601),
        ] {
            let choice = board_choice(key).unwrap();
            let board = choice.board(&rom, Format::Auto, false).unwrap().unwrap();
            assert_eq!(board.mapper, mapper);
            assert_eq!(board.save != Save::None, mapper == Mapper::Wd1601);
            let selected = select_board(&rom, Format::Auto, false, Some(board)).unwrap();
            assert_eq!(selected.save, board.save);
            let image = Image::load(&rom, Format::Auto).unwrap();
            assert!(Cartridge::new(image, board, *b"test").is_ok());
        }
    }

    #[test]
    fn the_flash_save_needs_the_header_declaration() {
        let choice = board_choice("flash-header").unwrap();
        for refused in [
            header(None),
            header(Some((b"FL\0\x20", 0x3e_0000, 0x40_ffff))),
            header(Some((b"FL\0\x20", 0x3e_0001, 0x3f_ffff))),
        ] {
            assert_eq!(
                choice.board(&refused, Format::Auto, false),
                Err(MdLoadError::Cartridge(CartError::Board))
            );
        }
        let rom = header(Some((b"FL\0\x20", 0x3e_0000, 0x3f_ffff)));
        let board = choice.board(&rom, Format::Auto, false).unwrap().unwrap();
        assert_eq!(describe_board(&board), "ROM, flash save");
        assert!(select_board(&rom, Format::Auto, false, Some(board)).is_ok());
    }

    #[test]
    fn auto_is_the_loaders_selection_and_sram_follows_the_header() {
        let sram = header(Some((b"RA\xf8\x20", 0x20_0001, 0x20_3fff)));
        let auto = board_choice(AUTO_BOARD).unwrap();
        assert_eq!(auto.board(&sram, Format::Auto, false), Ok(None));
        let inferred = select_board(&sram, Format::Auto, false, None).unwrap();
        assert_eq!(
            describe_board(&inferred),
            "ROM, SRAM 8 KiB at $200001–$203FFF, odd bytes"
        );
        let chosen = board_choice("sram")
            .unwrap()
            .board(&sram, Format::Auto, false);
        assert_eq!(
            chosen.unwrap().unwrap().fingerprint(0),
            inferred.fingerprint(0)
        );
        let ssf = board_choice("ssf")
            .unwrap()
            .board(&sram, Format::Auto, false)
            .unwrap()
            .unwrap();
        assert_eq!(ssf.mapper, Mapper::Ssf);
        assert_eq!(ssf.save, inferred.save);
        let rom = board_choice("rom")
            .unwrap()
            .board(&sram, Format::Auto, false)
            .unwrap()
            .unwrap();
        assert_eq!(describe_board(&rom), "ROM, no save");
        assert_eq!(short_board(&rom), "ROM");
        assert_eq!(short_board(&inferred), "SRAM");
        assert_eq!(short_board(&ssf), "SSF + SRAM");
    }
}
