// SPDX-License-Identifier: MPL-2.0
//! Row-level tests for `crates/top-cart/src/lib.rs` (review R3c). Each test
//! names the table row it pins; `tests/cartridge.rs` holds the broader
//! scenario tests. Synthetic images only.

use std::num::{NonZeroU32, NonZeroU64};

use top_bus::{CycleKind, CycleReq, Device, LineId, LineSink, Size, Target};
use top_cart::{
    Board, CartError, CartScalars, Cartridge, Driven, Eeprom, Flash, Format, HeaderRule, Image,
    ImageError, Lane, LockOnMedia, Mapper, ParallelKind, ParallelSave, Part, ProfileReason,
    Provenance, Save, SaveGate, SectorRegion, Selection, SelectionError, Wiring,
};
use top_state::{Form, MachineIdentity, Scratch, Stateful, Synced, decode, encode, size_bound};
use top_time::Time;

const T: Time = Time::md(0);
const WINDOW: u32 = 0x8_0000;
const RAM: u32 = 0x20_0000;
const REG: u32 = 0xa1_30f0;
const OPEN: Driven = Driven { data: 0, mask: 0 };

fn board(mapper: Mapper) -> Board {
    Board {
        mapper,
        ..Board::linear(1000)
    }
}

fn cart(rom: &[u8], board: Board) -> Cartridge {
    Cartridge::new(Image::load(rom, Format::Raw).unwrap(), board, *b"rows").unwrap()
}

fn tagged(pages: u8, page_size: usize) -> Vec<u8> {
    let mut rom = Vec::new();
    for page in 0..pages {
        rom.resize(rom.len() + page_size, page);
    }
    rom
}

fn req(addr: u32, size: Size, kind: CycleKind, data: u16) -> CycleReq {
    CycleReq {
        addr,
        size,
        kind,
        data: u32::from(data),
        ..CycleReq::default()
    }
}

fn byte(cart: &mut Cartridge, addr: u32, data: u8) {
    cart.apply(&req(addr, Size::Byte, CycleKind::Write, u16::from(data)), T);
}

fn word(cart: &mut Cartridge, addr: u32, data: u16) {
    cart.apply(&req(addr, Size::Word, CycleKind::Write, data), T);
}

fn read(cart: &Cartridge, addr: u32, size: Size) -> Driven {
    cart.read_driven(&req(addr, size, CycleKind::Read, 0), T)
}

/// Samples and then applies a read, as the bus does at the effect edge.
fn read_word(cart: &mut Cartridge, addr: u32) -> u16 {
    let req = req(addr, Size::Word, CycleKind::Read, 0);
    let value = cart.read_driven(&req, T).data;
    cart.apply(&req, T);
    value
}

fn value(cart: &Cartridge, addr: u32) -> u16 {
    read(cart, addr, Size::Byte).data
}

fn selected(image: &Image) -> Selection {
    Board::select(image, 1000, None, None)
}

fn raw(bytes: &[u8]) -> Image {
    Image::load(bytes, Format::Raw).unwrap()
}

fn save(start: u32, end: u32, lane: Lane, bytes: u32, gate: SaveGate, other_rom: bool) -> Save {
    Save::Parallel(ParallelSave {
        start,
        end,
        lane,
        bytes,
        gate,
        kind: ParallelKind::Sram,
        retained: true,
        other_lane_rom: other_rom,
    })
}

const STANDARD: SaveGate = SaveGate::Standard {
    protect_wired: true,
};

// ---------------------------------------------------------------- loader

/// File normalization, copier row: the prefix needs both the shifted
/// signature and a length congruent to `$200` modulo `$400`.
#[test]
fn copier_prefix_needs_signature_and_length_congruence() {
    let mut file = vec![0; 0x700];
    file[0x300..0x304].copy_from_slice(b"SEGA");
    let image = Image::load(&file, Format::Auto).unwrap();
    assert_eq!(image.format(), Format::Raw);
    assert_eq!(image.bytes().len(), 0x700);
    file.truncate(0x600);
    let image = Image::load(&file, Format::Auto).unwrap();
    assert_eq!(image.format(), Format::CopierRaw);
    assert_eq!(image.bytes().len(), 0x400);
    assert_eq!(&image.bytes()[0x100..0x104], b"SEGA");
    // An explicit copier format on a file shorter than the prefix is malformed.
    assert_eq!(
        Image::load(&[0; 0x1ff], Format::CopierRaw).unwrap_err(),
        ImageError::Container
    );
}

/// File normalization: images below 1 KiB are probed through a mirror,
/// larger ones are not; the payload keeps its physical length.
#[test]
fn sub_kilobyte_probe_mirrors_without_padding() {
    let mut small = vec![0; 0x80];
    small[..4].copy_from_slice(b"ESAG");
    let image = Image::load(&small, Format::Auto).unwrap();
    assert_eq!(image.format(), Format::Swapped);
    assert_eq!(&image.bytes()[..4], b"SEGA");
    assert_eq!(image.bytes().len(), 0x80);
    let mut large = vec![0; 0x400];
    large[..4].copy_from_slice(b"ESAG");
    assert_eq!(
        Image::load(&large, Format::Auto).unwrap().format(),
        Format::Raw
    );
}

fn smd_file(count: u8, one: u8, two: u8, kind: u8, body: &[u8]) -> Vec<u8> {
    let mut file = vec![0; 0x200];
    file[..3].copy_from_slice(&[count, one, two]);
    file[8..11].copy_from_slice(&[0xaa, 0xbb, kind]);
    file.extend(body);
    file
}

/// File normalization, SMD row: header bytes 0, 1, 2 and 8–10 and whole
/// blocks are validated; an identified malformed container is an error.
#[test]
fn smd_header_fields_are_validated() {
    let body = vec![0; 0x4000];
    assert!(Image::load(&smd_file(1, 3, 0, 6, &body), Format::Auto).is_ok());
    for file in [
        smd_file(1, 2, 0, 6, &body),
        smd_file(1, 3, 0x20, 6, &body),
        smd_file(2, 3, 0, 6, &body),
        smd_file(1, 3, 0, 7, &body),
        smd_file(0, 3, 0, 6, &[]),
        smd_file(1, 3, 0, 6, &body[1..]),
    ] {
        assert_eq!(
            Image::load(&file, Format::Auto).unwrap_err(),
            ImageError::Container
        );
    }
    assert_eq!(
        Image::load(&body[1..], Format::BareSmd).unwrap_err(),
        ImageError::Container
    );
    assert_eq!(Image::split_smd(&[]).unwrap_err(), ImageError::PartChain);
    assert_eq!(
        Image::split_smd(&[&body]).unwrap_err(),
        ImageError::PartChain
    );
}

/// ROM header `$18E`: the sum covers complete words from `$200`; an odd
/// trailer is preserved but not summed.
#[test]
fn checksum_skips_unmatched_trailer() {
    let mut rom = vec![0; 0x203];
    rom[0x200..].copy_from_slice(&[0x01, 0x02, 0x03]);
    assert_eq!(raw(&rom).checksum(), 0x0102);
    assert_eq!(raw(&rom).bytes().len(), 0x203);
    assert_eq!(raw(&[0xff; 0x1ff]).checksum(), 0);
}

/// ROM header table: field offsets used by tools and profile identity.
#[test]
fn header_fields_read_their_offsets() {
    let mut rom = vec![b' '; 0x200];
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    rom[0x180..0x18e].copy_from_slice(b"GM 00001009-01");
    rom[0x1a0..0x1a8].copy_from_slice(&[0, 0, 0, 0, 0, 0x07, 0xff, 0xff]);
    let image = raw(&rom);
    let header = image.header().unwrap();
    assert_eq!(header.system(), b"SEGA MEGA DRIVE ");
    assert_eq!(header.product(), b"00001009");
    assert_eq!(header.rom_range(), (0, 0x7_ffff));
    assert!(raw(&rom[..0x1ff]).header().is_none());
}

// ------------------------------------------------- header and selection

fn declaration(start: u32, end: u32, flags: u8, kind: u8) -> Vec<u8> {
    let mut rom = vec![0; 0x200];
    rom[0x1b0..0x1b4].copy_from_slice(&[b'R', b'A', flags, kind]);
    rom[0x1b4..0x1b8].copy_from_slice(&start.to_be_bytes());
    rom[0x1b8..0x1bc].copy_from_slice(&end.to_be_bytes());
    rom
}

/// External memory layout `$1B2`/`$1B3`: lane codes, retention bit,
/// fixed bits and device type.
#[test]
fn ram_declaration_lane_codes_retention_and_fixed_bits() {
    let parse = |flags, kind, start, end| {
        raw(&declaration(start, end, flags, kind))
            .header()
            .unwrap()
            .parallel_save()
    };
    for (flags, lane, first, last, bytes, retained) in [
        (0xe0, Lane::Both, RAM, RAM + 0x3fff, 0x4000, true),
        (0xa0, Lane::Both, RAM, RAM + 0x3fff, 0x4000, false),
        (0xf0, Lane::Even, RAM, RAM + 0x3ffe, 0x2000, true),
        (0xf8, Lane::Odd, RAM + 1, RAM + 0x3fff, 0x2000, true),
    ] {
        let p = parse(flags, 0x20, RAM, RAM + 0x3fff).unwrap();
        assert_eq!(
            (p.lane, p.start, p.end, p.bytes, p.retained),
            (lane, first, last, bytes, retained),
            "{flags:#x}"
        );
        assert_eq!(p.gate, STANDARD);
    }
    // Sega's odd example spans: $200001–$20FFFF is 32 KiB.
    assert_eq!(
        parse(0xf8, 0x20, RAM + 1, RAM + 0xffff).unwrap().bytes,
        0x8000
    );
    for (flags, kind) in [
        (0xe8, 0x20),
        (0xe1, 0x20),
        (0x60, 0x20),
        (0xe0, 0x40),
        (0xe0, 0x21),
    ] {
        assert_eq!(
            parse(flags, kind, RAM, RAM + 0x3fff),
            None,
            "{flags:#x} {kind:#x}"
        );
        assert_eq!(
            selected(&raw(&declaration(RAM, RAM + 0x3fff, flags, kind))),
            Selection::Board(Board {
                provenance: Provenance::SaveDisabled,
                ..board(Mapper::Linear)
            })
        );
    }
    let mut other = declaration(RAM, RAM + 0x3fff, 0xe0, 0x20);
    other[0x1b1] = b'B';
    assert_eq!(raw(&other).header().unwrap().parallel_save(), None);
    assert_eq!(
        selected(&raw(&other)),
        Selection::Board(board(Mapper::Linear))
    );
}

/// External memory `$1B2` bit 6 clear: a volatile profile keeps working RAM
/// but has nothing to persist.
#[test]
fn volatile_declaration_is_not_persisted() {
    let image = raw(&declaration(RAM, RAM + 0x3fff, 0xa0, 0x20));
    let Selection::Board(chosen) = selected(&image) else {
        panic!("volatile RAM declaration selects a board")
    };
    let mut cart = Cartridge::new(image, chosen, *b"rows").unwrap();
    word(&mut cart, REG, 1);
    word(&mut cart, RAM, 0x1234);
    assert_eq!(read(&cart, RAM, Size::Word).data, 0x1234);
    assert!(cart.export_save().is_empty());
    assert_eq!(cart.import_save(&[]), Ok(()));
    assert_eq!(cart.import_save(&[0]), Err(CartError::SaveLength));
}

/// Cartridge selection and D11: marker strings select boards only within
/// their size limits; other ambiguous declarations request a profile.
#[test]
fn marker_strings_size_limits_and_unresolved_saves() {
    let marked = |marker: &[u8], len: usize| {
        let mut rom = vec![b' '; len];
        rom[0x100..0x100 + marker.len()].copy_from_slice(marker);
        raw(&rom)
    };
    for (marker, len, mapper, rule) in [
        (
            b"SEGA SSF".as_slice(),
            0x200,
            Mapper::Ssf,
            HeaderRule::SsfMarker,
        ),
        (
            b"SEGA SSF2",
            0x80_0000,
            Mapper::MegaSdSsf2,
            HeaderRule::MegaSdSsf2,
        ),
        (
            b"SEGA MEGASD",
            0x40_0000,
            Mapper::MegaSdWritable,
            HeaderRule::MegaSdWritable,
        ),
    ] {
        assert_eq!(
            selected(&marked(marker, len)),
            Selection::Board(Board {
                provenance: Provenance::HeaderDefault(rule),
                ..board(mapper)
            })
        );
    }
    for (marker, capacity) in [
        (b"SEGA SSF2".as_slice(), 0x80_0000),
        (b"SEGA MEGASD", 0x40_0000),
    ] {
        let bytes = capacity + 1;
        assert_eq!(selected(&marked(marker, bytes)), Selection::NeedsProfile);
    }
    assert_eq!(
        selected(&raw(&[0; 16])),
        Selection::Board(board(Mapper::Linear))
    );
    // The flash declaration affects saves. The SPI board also needs a mapper profile.
    let mut flash = declaration(RAM, RAM + 0xffff, 0xf8, 0x20);
    flash[0x1b0..0x1b2].copy_from_slice(b"FL");
    let image = raw(&flash);
    assert_eq!(
        selected(&image),
        Selection::Board(Board {
            provenance: Provenance::SaveDisabled,
            ..board(Mapper::Linear)
        })
    );
    let override_board = Board {
        save: save(RAM + 1, RAM + 31, Lane::Odd, 16, STANDARD, true),
        ..board(Mapper::Linear)
    };
    assert_eq!(
        Board::select(&image, 1000, Some(override_board), None),
        Selection::Board(Board {
            provenance: Provenance::Explicit,
            ..override_board
        })
    );
    let mut spi = vec![b' '; 0x200];
    spi[0x183..0x18b].copy_from_slice(b"T-574000");
    assert_eq!(selected(&raw(&spi)), Selection::NeedsProfile);
    let mut stale_ram = declaration(RAM + 1, RAM + 0xff, 0xf8, 0x20);
    stale_ram[0x183..0x18b].copy_from_slice(b"T-574000");
    assert_eq!(selected(&raw(&stale_ram)), Selection::NeedsProfile);
    // A supplied profile still resolves the family (U-0263).
    let profile = board(Mapper::Linear);
    assert_eq!(
        Board::select(&raw(&stale_ram), 1000, Some(profile), None),
        Selection::Board(Board {
            provenance: Provenance::Explicit,
            ..profile
        })
    );
    assert_eq!(
        Board::select(&raw(&stale_ram), 1000, None, Some(profile)),
        Selection::Board(Board {
            provenance: Provenance::Revision,
            ..profile
        })
    );
}

#[test]
fn board_profile_boundaries_and_standard_ssf_banks() {
    const MIB: usize = 0x10_0000;
    let ssf_default = Selection::Board(Board {
        provenance: Provenance::HeaderDefault(HeaderRule::LargeSsf),
        ..board(Mapper::Ssf)
    });
    for (len, expected) in [
        (4 * MIB, Selection::Board(Board::linear(1000))),
        (4 * MIB + 1, ssf_default),
        (8 * MIB, ssf_default),
        (8 * MIB + 1, ssf_default),
        (16 * MIB, ssf_default),
        (16 * MIB + 1, ssf_default),
        (32 * MIB, ssf_default),
        (
            32 * MIB + 1,
            Selection::Board(Board {
                provenance: Provenance::Unverified(Some(HeaderRule::WideSsfCompatibility)),
                ..board(Mapper::SsfWide8)
            }),
        ),
    ] {
        let mut bytes = vec![0; len];
        bytes[0x100..0x110].copy_from_slice(b"SEGA DOA        ");
        bytes[len - 1] = 0x5a;
        let image = raw(&bytes);
        let selection = selected(&image);
        assert_eq!(selection, expected, "size {len}");
        if let Selection::Board(chosen) = selection {
            let mut cart = Cartridge::new(image, chosen, *b"rows").unwrap();
            let bank = u8::try_from((len - 1) / WINDOW as usize).unwrap();
            if matches!(chosen.mapper, Mapper::Ssf | Mapper::SsfWide8) {
                byte(&mut cart, REG + 3, bank);
                let offset = u32::try_from((len - 1) % WINDOW as usize).unwrap();
                assert_eq!(value(&cart, WINDOW + offset), 0x5a);
            }
        }
    }

    let mut bytes = declaration(RAM, RAM + 0xffff, 0xe0, 0x20);
    bytes[0x100..0x110].copy_from_slice(b"SEGA SSF        ");
    let Selection::Board(chosen) = selected(&raw(&bytes)) else {
        panic!("SGDK declaration selects standard SSF and parallel RAM");
    };
    assert_eq!(chosen.mapper, Mapper::Ssf);
    assert_eq!(
        chosen.provenance,
        Provenance::HeaderDefault(HeaderRule::SsfMarker)
    );
    assert!(matches!(chosen.save, Save::Parallel(_)));
}

#[test]
fn flatmap64_follows_rom_end_size_and_save_declaration() {
    let mut bytes = vec![0; 0x80_0001];
    bytes[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    bytes[0x1a4..0x1a8].copy_from_slice(&0x7f_ffff_u32.to_be_bytes());
    bytes[0x1b0..0x1bc].copy_from_slice(b"  \xf8\x20\x00\x20\x00\x00\x00\x20\xff\xff");
    bytes[0x40_0000] = 0x5a;
    bytes[0x7f_ffff] = 0xc3;
    let flat = Board {
        provenance: Provenance::HeaderDefault(HeaderRule::Flatmap64),
        ..board(Mapper::Flatmap64)
    };
    assert_eq!(
        selected(&raw(&bytes[..0x40_0000])),
        Selection::Board(Board::linear(1000))
    );
    assert_eq!(selected(&raw(&bytes[..0x40_0001])), Selection::Board(flat));
    assert_eq!(selected(&raw(&bytes[..0x80_0000])), Selection::Board(flat));
    let mut cart = cart(&bytes[..0x80_0000], flat);
    byte(&mut cart, REG + 3, 5);
    assert_eq!(value(&cart, 0x40_0000), 0x5a);
    assert_eq!(value(&cart, 0x7f_ffff), 0xc3);
    assert_eq!(read(&cart, 0x80_0000, Size::Word), OPEN);
    assert!(matches!(selected(&raw(&bytes)), Selection::Board(b) if b.mapper == Mapper::Ssf));

    bytes[0x1b0..0x1bc].copy_from_slice(&declaration(RAM + 1, RAM + 1, 0xe8, 0x40)[0x1b0..0x1bc]);
    assert!(
        matches!(selected(&raw(&bytes[..0x80_0000])), Selection::Board(b) if b.mapper == Mapper::Ssf)
    );
}

/// crates/top-cart/src/board.rs §6.2 rule 3: `SEGA SSF` selects standard SSF up to the
/// 6-bit 32 MiB ceiling and needs a profile one byte past it (no truncation).
#[test]
fn ssf_marker_keeps_six_bit_boundary_and_accepts_partial_wide_tail() {
    const MIB: usize = 0x10_0000;
    let mut bytes = vec![0; 32 * MIB + 1];
    bytes[0x100..0x110].copy_from_slice(b"SEGA SSF        ");
    bytes[32 * MIB - 1] = 0x5a;
    let marked = Board {
        provenance: Provenance::HeaderDefault(HeaderRule::SsfMarker),
        ..board(Mapper::Ssf)
    };
    assert_eq!(selected(&raw(&bytes[..32 * MIB])), Selection::Board(marked));
    assert!(matches!(selected(&raw(&bytes)), Selection::Board(b) if b.mapper == Mapper::SsfWide8));
    let mut cart = cart(&bytes[..32 * MIB], marked);
    byte(&mut cart, REG + 15, 63);
    assert_eq!(value(&cart, 8 * WINDOW - 1), 0x5a);
}

/// crates/top-cart/src/board.rs §6.2 rule 4: the Flatmap64 test is the full ROM end
/// `$007FFFFF` plus the two marker bytes; `FL` takes Flatmap64 and then rule
/// 5's save-disabled fallback, and any other marker keeps Flatmap64.
#[test]
fn flatmap64_rom_end_is_exact_and_fl_disables_saves() {
    let mut bytes = vec![0; 0x80_0000];
    bytes[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    for end in [0x3f_ffff_u32, 0x7f_fffe, 0x80_0000, 0xff_ffff, u32::MAX] {
        bytes[0x1a4..0x1a8].copy_from_slice(&end.to_be_bytes());
        assert_eq!(
            selected(&raw(&bytes)),
            Selection::Board(Board {
                provenance: Provenance::HeaderDefault(HeaderRule::LargeSsf),
                ..board(Mapper::Ssf)
            }),
            "ROM end {end:#x}"
        );
    }
    bytes[0x1a4..0x1a8].copy_from_slice(&0x7f_ffff_u32.to_be_bytes());
    bytes[0x1b0..0x1bc].copy_from_slice(b"FL\x00\x20\x00\x7d\x00\x00\x00\x7e\xff\xff");
    assert_eq!(
        selected(&raw(&bytes)),
        Selection::Board(Board {
            provenance: Provenance::SaveDisabled,
            ..board(Mapper::Flatmap64)
        })
    );
    bytes[0x1b0..0x1b2].copy_from_slice(b"XX");
    assert!(
        matches!(selected(&raw(&bytes)), Selection::Board(b) if b.mapper == Mapper::Flatmap64 && b.save == Save::None)
    );
}

/// A supplied board is held to its mapper's address capacity: the image
/// that exactly fills it loads, one byte more is an explicit error.
#[test]
fn explicit_board_capacity_edges_per_mapper() {
    const MIB: usize = 0x10_0000;
    let image = vec![0; 32 * MIB + 1];
    for (mapper, capacity) in [
        (Mapper::Linear, 4 * MIB),
        (Mapper::Svp, 4 * MIB),
        (Mapper::Sf001, 4 * MIB),
        (Mapper::Sf002, 4 * MIB),
        (Mapper::Sf004, 4 * MIB),
        (Mapper::MegaSdWritable, 4 * MIB),
        (Mapper::MegaSdSsf2, 8 * MIB),
        (Mapper::Flatmap64, 8 * MIB),
        (Mapper::EverDriveX, 16 * MIB),
        (Mapper::EverDriveV2, 16 * MIB),
        (Mapper::EverDrivePro, 16 * MIB),
        (Mapper::Ssf, 32 * MIB),
    ] {
        let explicit = board(mapper);
        assert_eq!(
            Board::select(&raw(&image[..capacity]), 1000, Some(explicit), None),
            Selection::Board(Board {
                provenance: Provenance::Explicit,
                ..explicit
            }),
            "{mapper:?}"
        );
        let bytes = capacity + 1;
        assert_eq!(
            Board::select(&raw(&image[..bytes]), 1000, None, Some(explicit)),
            Selection::ImageTooLarge { bytes, capacity },
            "{mapper:?}"
        );
    }
}

/// Flash boards and narrowed ROM address lines set their own capacity, and
/// Flatmap64 carries no save, J-Cart or MD+ hardware.
#[test]
fn flash_rom_mask_capacities_and_flatmap64_board_shape() {
    let image = vec![0; 0x80_0001];
    let check = |explicit: Board, capacity: usize| {
        assert!(matches!(
            Board::select(&raw(&image[..capacity]), 1000, Some(explicit), None),
            Selection::Board(_)
        ));
        let bytes = capacity + 1;
        assert_eq!(
            Board::select(&raw(&image[..bytes]), 1000, Some(explicit), None),
            Selection::ImageTooLarge { bytes, capacity }
        );
    };
    let bank = Some(top_cart::FlashBank {
        register: REG + 1,
        select: 1,
        window_start: 0x30_0000,
    });
    let flash_board = |flash| Board {
        save: Save::Flash(flash),
        ..board(Mapper::Linear)
    };
    check(
        flash_board(Flash {
            bank,
            bytes: 0x40_0000,
            aperture: 0x20_0000,
            ..flash()
        }),
        0x40_0000,
    );
    check(
        flash_board(Flash {
            bank,
            bytes: 0x80_0000,
            upper_rom: true,
            ..flash()
        }),
        0x80_0000,
    );
    check(
        Board {
            rom_mask: 0xf_ffff,
            ..board(Mapper::Ssf)
        },
        0x10_0000,
    );

    let rom = vec![0; 0x200];
    for shape in [
        Board {
            save: save(
                RAM + 1,
                RAM + 0x3fff,
                Lane::Odd,
                0x2000,
                SaveGate::Always,
                true,
            ),
            ..board(Mapper::Flatmap64)
        },
        Board {
            jcart: true,
            ..board(Mapper::Flatmap64)
        },
        Board {
            md_plus: true,
            ..board(Mapper::Flatmap64)
        },
    ] {
        assert_eq!(
            Cartridge::new(raw(&rom), shape, *b"rows").err(),
            Some(CartError::Board)
        );
    }
}

/// Provenance names the rule that chose the board: the mapper rule when
/// the mapper is not linear, otherwise the save rule.
#[test]
fn header_default_provenance_names_the_deciding_rule() {
    let image = raw(&declaration(RAM, RAM + 0x3fff, 0xe0, 0x20));
    assert!(matches!(
        selected(&image),
        Selection::Board(b) if b.provenance == Provenance::HeaderDefault(HeaderRule::ParallelRam)
            && matches!(b.save, Save::Parallel(_))
    ));
    let mut ssf_eeprom = declaration(RAM + 1, RAM + 1, 0xe8, 0x40);
    ssf_eeprom[0x100..0x110].copy_from_slice(b"SEGA SSF        ");
    assert!(matches!(
        selected(&raw(&ssf_eeprom)),
        Selection::Board(b) if b.provenance == Provenance::HeaderDefault(HeaderRule::SsfMarker)
            && b.save == Save::Eeprom(Eeprom::new(Part::X24c01, Wiring::Sega, 0, 1000))
    ));
}

#[test]
fn sega_eeprom_declaration_checks_address_shape_and_retention() {
    for flags in [0xe8, 0xa8] {
        let image = raw(&declaration(RAM + 1, RAM + 1, flags, 0x40));
        let Selection::Board(chosen) = selected(&image) else {
            panic!("standard Sega EEPROM shape");
        };
        let expected = Eeprom::new(Part::X24c01, Wiring::Sega, 0, 1000);
        assert_eq!(chosen.save, Save::Eeprom(expected));
        assert_eq!(
            chosen.provenance,
            Provenance::HeaderDefault(HeaderRule::SegaEeprom)
        );
        let cart = Cartridge::new(image, chosen, *b"rows").unwrap();
        assert_eq!(cart.export_save().len(), 128);
        assert_eq!(read(&cart, RAM, Size::Word), Driven { data: 1, mask: 1 });
    }
    for (start, end, flags, kind) in [
        (0x03_0d41, 0x03_0d41, 0xe8, 0x40),
        (RAM + 1, RAM + 3, 0xe8, 0x40),
        (RAM + 1, RAM + 1, 0xe0, 0x40),
        (RAM, RAM, 0xf8, 0x20),
        (RAM + 1, RAM + 1, 0xf0, 0x20),
        (0x7f_0001, 0x7f_0000, 0xf8, 0x20),
    ] {
        assert_eq!(
            selected(&raw(&declaration(start, end, flags, kind))),
            Selection::Board(Board {
                provenance: Provenance::SaveDisabled,
                ..board(Mapper::Linear)
            })
        );
    }
    let wram = raw(&declaration(0xff_0000, 0xff_ffff, 0xe0, 0x20));
    assert_eq!(selected(&wram), Selection::Board(Board::linear(1000)));
}

#[test]
fn explicit_board_capacity_errors_do_not_fall_through() {
    let image = raw(&vec![0; 0x40_0001]);
    let explicit = Board::linear(1000);
    let revision = Some(board(Mapper::Ssf));
    let bytes = 0x40_0001;
    let capacity = 0x40_0000;
    assert_eq!(
        Board::select(&image, 1000, Some(explicit), revision),
        Selection::ImageTooLarge { bytes, capacity }
    );
    assert_eq!(
        Cartridge::new(image, explicit, *b"rows").err(),
        Some(CartError::ImageTooLarge { bytes, capacity })
    );
}

#[test]
fn board_identity_preserves_existing_tags_and_ignores_provenance() {
    #[derive(Default)]
    struct Identity(Vec<u8>);
    impl top_state::Put for Identity {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }
    let legacy = b"MDPCB\0\x01\0\0\xff\xff\xff\xff\0\0\0\x03\xe8\0\0";
    for provenance in [
        Provenance::PlainLinear,
        Provenance::Explicit,
        Provenance::Revision,
        Provenance::Exception,
        Provenance::HeaderDefault(HeaderRule::ParallelRam),
    ] {
        let board = Board {
            provenance,
            ..Board::linear(1000)
        };
        let mut identity = Identity::default();
        board.describe_identity(&mut identity);
        assert_eq!(identity.0, legacy);
        assert_eq!(board.fingerprint(0), top_state::xxh64(0, legacy));
    }
    let mut flat = Identity::default();
    board(Mapper::Flatmap64).describe_identity(&mut flat);
    let mut expected = *legacy;
    expected[7] = 25;
    assert_eq!(flat.0, expected);
    let mut wide = Identity::default();
    board(Mapper::SsfWide8).describe_identity(&mut wide);
    expected[7] = 26;
    assert_eq!(wide.0, expected);

    let mut identity = Identity::default();
    let board = Board {
        save: Save::Eeprom(Eeprom::new(Part::X24c01, Wiring::Sega, 0, 1000)),
        ..Board::linear(1000)
    };
    board.describe_identity(&mut identity);
    assert_eq!(&identity.0[8..16], &[2, 0, 0, 0, 0, 0, 0x13, 0x88]);
    assert_eq!(board.fingerprint(0), top_state::xxh64(0, &identity.0));
}

#[test]
fn explained_selection_reports_mapping_failures_and_supplied_board_capacity() {
    let explained = |image: &Image| Board::select_explained(image, 1000, None, None);
    let marked = |marker: &[u8], len: usize| {
        let mut rom = vec![b' '; len];
        rom[0x100..0x100 + marker.len()].copy_from_slice(marker);
        raw(&rom)
    };
    let mut spi = declaration(RAM + 1, RAM + 0xff, 0xf8, 0x20);
    spi[0x183..0x18b].copy_from_slice(b"T-574000");
    for (image, reason) in [
        (raw(&spi), ProfileReason::SerialEeprom),
        (
            marked(b"SEGA SSF2", 0x80_0002),
            ProfileReason::ExtendedMapper,
        ),
        (
            marked(b"SEGA MEGASD", 0x40_0002),
            ProfileReason::ExtendedMapper,
        ),
    ] {
        assert_eq!(explained(&image), Err(SelectionError::NeedsProfile(reason)));
        assert_eq!(selected(&image), Selection::NeedsProfile);
    }
    let ssf = marked(b"SEGA SSF", 0x40_0002);
    let inferred = explained(&ssf).unwrap();
    assert_eq!(inferred.mapper, Mapper::Ssf);
    assert_eq!(
        inferred.provenance,
        Provenance::HeaderDefault(HeaderRule::SsfMarker)
    );
    assert_eq!(Selection::Board(inferred), selected(&ssf));
    assert_eq!(
        Board::select_explained(&ssf, 1000, Some(board(Mapper::Linear)), None),
        Err(SelectionError::ImageTooLarge {
            bytes: 0x40_0002,
            capacity: 0x40_0000
        })
    );

    let mut flash = declaration(RAM, RAM + 0xffff, 0xf8, 0x20);
    flash[0x1b0..0x1b2].copy_from_slice(b"FL");
    let image = raw(&flash);
    let safe = explained(&image).unwrap();
    assert_eq!(safe.save, Save::None);
    assert_eq!(safe.provenance, Provenance::SaveDisabled);
    assert_eq!(Selection::Board(safe), selected(&image));
    let explicit =
        Board::select_explained(&raw(&spi), 1000, Some(board(Mapper::Linear)), None).unwrap();
    assert_eq!(explicit.mapper, Mapper::Linear);
    assert_eq!(explicit.provenance, Provenance::Explicit);
}

// ------------------------------------------------ standard mapper, SRAM

#[test]
fn address_selected_sram_requires_verified_wiring() {
    let bytes = declaration(RAM + 1, RAM + 0xff, 0xf8, 0x20);
    let image = raw(&bytes);
    let Selection::Board(header) = selected(&image) else {
        panic!("valid SRAM declaration");
    };
    let Save::Parallel(mut parallel) = header.save else {
        panic!("parallel save");
    };
    assert_eq!(parallel.gate, STANDARD);
    parallel.gate = SaveGate::Always;
    let revision = Board {
        save: Save::Parallel(parallel),
        ..header
    };
    assert_eq!(
        Board::select(&image, 1000, None, Some(revision)),
        Selection::Board(Board {
            provenance: Provenance::Revision,
            ..revision
        })
    );
    assert_eq!(
        Board::select(&image, 1000, Some(header), Some(revision)),
        Selection::Board(Board {
            provenance: Provenance::Explicit,
            ..header
        })
    );

    let mut standard = cart(&bytes, header);
    let mut address_selected = cart(&bytes, revision);
    for cart in [&mut standard, &mut address_selected] {
        byte(cart, RAM + 1, 0x5a);
    }
    assert_eq!(read(&standard, RAM + 1, Size::Byte), OPEN);
    assert_eq!(value(&address_selected, RAM + 1), 0x5a);
    assert_eq!(address_selected.export_save()[0], 0x5a);
}

/// Standard mapper: a bank beyond populated ROM is a decode miss unless
/// the board's wired lines alias it.
#[test]
fn ssf_bank_beyond_rom_follows_wired_lines() {
    let rom = tagged(2, WINDOW as usize);
    let mut open = cart(&rom, board(Mapper::Ssf));
    byte(&mut open, REG + 3, 5);
    assert_eq!(read(&open, WINDOW, Size::Word).mask, 0);
    let mut wired = cart(
        &rom,
        Board {
            rom_mask: 0xf_ffff,
            ..board(Mapper::Ssf)
        },
    );
    byte(&mut wired, REG + 3, 5);
    assert_eq!(value(&wired, WINDOW), 1);
}

/// Parallel save: `$A130F1` is the odd byte; a lone even byte or the high
/// half of a word does not reach the RAM control.
#[test]
fn ram_control_is_the_odd_lane_only() {
    let mut cart = cart(
        &tagged(8, WINDOW as usize),
        Board {
            save: save(RAM, RAM + 31, Lane::Both, 32, STANDARD, false),
            ..board(Mapper::Ssf)
        },
    );
    byte(&mut cart, REG, 1);
    assert_eq!(value(&cart, RAM), 4);
    word(&mut cart, REG, 0x0100);
    assert_eq!(value(&cart, RAM), 4);
    byte(&mut cart, REG + 1, 1);
    assert_eq!(value(&cart, RAM), 0);
}

/// Parallel save wiring table: the other lane is resolved by the board, as
/// ROM or as no driver; writes reach only the wired lane.
#[test]
fn single_lane_ram_leaves_other_lane_to_board_decode() {
    for (lane, first, last, ram_mask, ram_data) in [
        (Lane::Odd, RAM + 1, RAM + 31, 0x00ff, 0x0034),
        (Lane::Even, RAM, RAM + 30, 0xff00, 0x1200),
    ] {
        for other_rom in [false, true] {
            let mut cart = cart(
                &tagged(8, WINDOW as usize),
                Board {
                    save: save(first, last, lane, 16, SaveGate::Always, other_rom),
                    ..board(Mapper::Linear)
                },
            );
            word(&mut cart, RAM, 0x1234);
            let rom = 0x0404 & !ram_mask;
            assert_eq!(
                read(&cart, RAM, Size::Word),
                if other_rom {
                    Driven {
                        data: ram_data | rom,
                        mask: 0xffff,
                    }
                } else {
                    Driven {
                        data: ram_data,
                        mask: ram_mask,
                    }
                }
            );
            assert_eq!(
                cart.export_save()[0],
                if lane == Lane::Odd { 0x34 } else { 0x12 }
            );
        }
    }
}

/// Parallel save wiring, both lanes: byte writes preserve the other lane.
#[test]
fn both_lane_byte_writes_preserve_other_lane() {
    let mut cart = cart(
        &[],
        Board {
            save: save(
                RAM,
                RAM + 0xffff,
                Lane::Both,
                0x1_0000,
                SaveGate::Always,
                false,
            ),
            ..board(Mapper::Linear)
        },
    );
    word(&mut cart, RAM + 0x10, 0x1234);
    byte(&mut cart, RAM + 0x11, 0x56);
    assert_eq!(read(&cart, RAM + 0x10, Size::Word).data, 0x1256);
    byte(&mut cart, RAM + 0x10, 0x78);
    assert_eq!(read(&cart, RAM + 0x10, Size::Word).data, 0x7856);
    assert_eq!(&cart.export_save()[0x10..0x12], &[0x78, 0x56]);
    assert_eq!(read(&cart, RAM - 2, Size::Word).mask, 0);
}

/// Parallel save: an always-selected device bypasses `$A130F1` entirely.
#[test]
fn always_selected_ram_ignores_the_standard_latch() {
    let mut cart = cart(
        &tagged(8, WINDOW as usize),
        Board {
            save: save(
                RAM + 1,
                RAM + 0xffff,
                Lane::Odd,
                0x8000,
                SaveGate::Always,
                false,
            ),
            ..board(Mapper::Ssf)
        },
    );
    word(&mut cart, RAM, 0x0042);
    assert_eq!(value(&cart, RAM + 1), 0x42);
    word(&mut cart, REG, 3);
    word(&mut cart, RAM, 0x0043);
    assert_eq!(value(&cart, RAM + 1), 0x43);
    word(&mut cart, REG, 0);
    assert_eq!(value(&cart, RAM + 1), 0x43);
}

/// Parallel save: structurally invalid board ranges are rejected as board
/// metadata rather than guessed.
#[test]
fn invalid_parallel_descriptors_are_rejected() {
    for bad in [
        save(RAM, RAM + 31, Lane::Odd, 16, STANDARD, false),
        save(RAM + 1, RAM + 31, Lane::Even, 16, STANDARD, false),
        save(RAM + 32, RAM, Lane::Both, 16, STANDARD, false),
        save(RAM, 0x80_0000, Lane::Both, 16, STANDARD, false),
        save(RAM, RAM + 31, Lane::Both, 0, STANDARD, false),
    ] {
        let result = Cartridge::new(
            raw(&[]),
            Board {
                save: bad,
                ..board(Mapper::Linear)
            },
            *b"rows",
        );
        assert_eq!(result.err(), Some(CartError::Board));
    }
    let lock = Board {
        mapper: Mapper::LockOn {
            top_present: true,
            top_mask: 0x40_0000,
        },
        ..Board::linear(1000)
    };
    assert_eq!(
        Cartridge::new(raw(&[]), lock, *b"rows").err(),
        Some(CartError::Board)
    );
    assert_eq!(
        Cartridge::new(raw(&[]), Board::linear(0), *b"rows").err(),
        Some(CartError::Board)
    );
}

// ------------------------------------------------------------ EverDrive

const EVERDRIVES: [Mapper; 3] = [
    Mapper::EverDriveX,
    Mapper::EverDriveV2,
    Mapper::EverDrivePro,
];

/// K1/K2/K7 selector and write gates with synthetic capacity metadata.
#[test]
fn flash_cart_psram_capacity_is_independent_of_image_length() {
    let rom = [0x12, 0x34];
    for (mapper, gate, writable) in [
        (Mapper::EverDriveX, REG, 0xa000),
        (Mapper::EverDriveV2, REG, 0xa000),
        (Mapper::EverDrivePro, REG, 0xa000),
        (Mapper::MegaSdSsf2, REG, 0x00a0),
        (Mapper::MegaSdWritable, REG + 14, 0x0057),
    ] {
        let legacy = board(mapper);
        let profiled = Board {
            psram_bytes: NonZeroU32::new(WINDOW + 2),
            ..legacy
        };
        assert_ne!(profiled.fingerprint(0), legacy.fingerprint(0));
        let larger = Board {
            psram_bytes: NonZeroU32::new(WINDOW + 4),
            ..legacy
        };
        assert_ne!(profiled.fingerprint(0), larger.fingerprint(0));
        let mut unknown = cart(&rom, legacy);
        word(&mut unknown, gate, writable);
        word(&mut unknown, WINDOW, 0x5678);
        assert_eq!(read(&unknown, WINDOW, Size::Word), OPEN);

        let mut populated = cart(&rom, profiled);
        assert!(populated.linear_rom(0).is_none());
        assert_eq!(populated.rom_run(0, 2), None);
        assert_eq!(read_word(&mut populated, 0), 0x1234);
        word(&mut populated, WINDOW, 0x5678);
        assert_eq!(read_word(&mut populated, WINDOW), 0);
        word(&mut populated, gate, writable);
        word(&mut populated, WINDOW, 0x5678);
        word(&mut populated, WINDOW + 2, 0x9abc);
        assert_eq!(read_word(&mut populated, WINDOW), 0x5678);
        assert_eq!(read(&populated, WINDOW + 2, Size::Word), OPEN);
        let mut restored = restore_cart(populated, cart(&rom, profiled));
        assert_eq!(read_word(&mut restored, WINDOW), 0x5678);
        assert_eq!(read(&restored, WINDOW + 2, Size::Word), OPEN);
    }
}

#[test]
fn flash_cart_psram_capacity_must_fit_the_image_and_mapper() {
    for (mapper, capacity) in [
        (Mapper::Linear, 4),
        (Mapper::EverDrivePro, 1),
        (Mapper::EverDriveV2, 0x100_0001),
        (Mapper::MegaSdSsf2, 0x80_0001),
        (Mapper::MegaSdWritable, 0x40_0001),
    ] {
        let profiled = Board {
            psram_bytes: NonZeroU32::new(capacity),
            ..board(mapper)
        };
        let expected = if mapper == Mapper::EverDrivePro {
            CartError::ImageTooLarge {
                bytes: 2,
                capacity: 1,
            }
        } else {
            CartError::Board
        };
        assert_eq!(
            Cartridge::new(raw(&[0x12, 0x34]), profiled, *b"rows").err(),
            Some(expected)
        );
    }
    for (mapper, capacity) in [
        (Mapper::EverDriveV2, 0x100_0000),
        (Mapper::MegaSdSsf2, 0x80_0000),
        (Mapper::MegaSdWritable, 0x40_0000),
        (Mapper::EverDrivePro, 2),
    ] {
        let profiled = Board {
            psram_bytes: NonZeroU32::new(capacity),
            ..board(mapper)
        };
        assert!(Cartridge::new(raw(&[0x12, 0x34]), profiled, *b"rows").is_ok());
    }
}

/// Extended SSF: banks are D4–D0; an accepted CTRL0 write stores only
/// D14–D11 as control; D11 swaps only on PRO; D13 clear protects ROM.
#[test]
fn everdrive_bank_width_control_field_and_protect() {
    let rom = tagged(32, WINDOW as usize);
    for mapper in EVERDRIVES {
        let mut cart = cart(&rom, board(mapper));
        // Bank 31 is backup on PRO, so probe the field width with 30.
        word(&mut cart, REG + 2, 0x00fe);
        assert_eq!(value(&cart, WINDOW), 30, "{mapper:?}");
        word(&mut cart, REG, 0x87e5);
        assert_eq!(value(&cart, 0), 5);
        assert!(!cart.everdrive_led() && !cart.everdrive_x_32x_mode() && !cart.aperture_swapped());
        word(&mut cart, 0x10_0000, 0x1234);
        assert_eq!(value(&cart, 0x10_0000), 2);
        word(&mut cart, REG, 0x8800);
        assert_eq!(cart.aperture_swapped(), mapper == Mapper::EverDrivePro);
        word(&mut cart, REG, 0xc000);
        assert_eq!(cart.everdrive_x_32x_mode(), mapper != Mapper::EverDrivePro);
        assert!(!cart.everdrive_led());
    }
}

/// Extended SSF: PRO's HDL accepts the odd-byte alias for every window on
/// the low strobe; even bytes never update; X-series takes words only.
#[test]
fn everdrive_byte_strobes() {
    let rom = tagged(32, WINDOW as usize);
    for mapper in EVERDRIVES {
        let mut cart = cart(&rom, board(mapper));
        byte(&mut cart, REG + 3, 9);
        byte(&mut cart, REG + 4, 9);
        assert_eq!(
            value(&cart, WINDOW),
            if mapper == Mapper::EverDrivePro { 9 } else { 1 },
            "{mapper:?}"
        );
        assert_eq!(value(&cart, 2 * WINDOW), 2);
        byte(&mut cart, REG + 1, 0x80 | 4);
        assert!(!cart.everdrive_led());
    }
}

/// Extended SSF backup windows: X-series exposes only the upper 256 KiB of
/// bank 31, v2 only the first 32 KiB of bank 28, PRO all of bank 31.
#[test]
fn everdrive_backup_subwindows_and_rom_around_them() {
    let rom = tagged(32, WINDOW as usize);
    for (mapper, bank, backup, rom_at) in [
        (Mapper::EverDriveX, 31, 0x4_0000, Some(0)),
        (Mapper::EverDriveV2, 28, 0, Some(0x8000)),
        (Mapper::EverDrivePro, 31, 0, None),
    ] {
        let mut cart = cart(&rom, board(mapper));
        word(&mut cart, REG + 8, bank);
        word(&mut cart, REG, 0xa000);
        word(&mut cart, RAM + backup, 0xbeef);
        assert_eq!(read(&cart, RAM + backup, Size::Word).data, 0xbeef);
        assert_eq!(&cart.export_save()[..2], &[0xbe, 0xef]);
        if let Some(offset) = rom_at {
            assert_eq!(value(&cart, RAM + offset), bank, "{mapper:?}");
        } else {
            assert_eq!(value(&cart, RAM + WINDOW - 1), 0);
        }
        word(&mut cart, REG + 8, 4);
        assert_eq!(value(&cart, RAM + backup), 4);
    }
}

/// PRO EDIO `$A130D8/DA`: bit 31 permits an indirect write, the pointer
/// advances either way, and `$01000000` addresses the parallel save.
#[test]
fn pro_indirect_access_gates_writes_on_bit_31() {
    let mut cart = cart(
        &[0x12, 0x34],
        Board {
            save: save(RAM, RAM + 15, Lane::Both, 16, STANDARD, false),
            ..board(Mapper::EverDrivePro)
        },
    );
    let address = |cart: &mut Cartridge, at: u32| {
        for b in at.to_le_bytes() {
            byte(cart, 0xa1_30db, b);
        }
    };
    address(&mut cart, 0x0100_0000);
    byte(&mut cart, 0xa1_30d9, 0x66);
    byte(&mut cart, 0xa1_30d9, 0x77);
    assert_eq!(&cart.export_save()[..2], &[0, 0]);
    address(&mut cart, 0x8100_0001);
    byte(&mut cart, 0xa1_30d9, 0x55);
    assert_eq!(&cart.export_save()[..3], &[0, 0x55, 0]);
    address(&mut cart, 0x8100_0000);
    assert_eq!(read_word(&mut cart, 0xa1_30d8), 0);
    assert_eq!(read_word(&mut cart, 0xa1_30d8), 0x55);
    address(&mut cart, 0x0000_0001);
    assert_eq!(read_word(&mut cart, 0xa1_30d8), 0x34);
}

/// EDIO and X-series registers decode only on their own boards.
#[test]
fn flash_cart_registers_decode_only_on_their_boards() {
    let ssf = cart(&[], board(Mapper::Ssf));
    for port in [0xa1_30d0, 0xa1_30d2, 0xa1_30d4, 0xa1_30d6, 0xa1_30e4] {
        assert_eq!(read(&ssf, port, Size::Word).mask, 0, "{port:#x}");
    }
    let x = cart(&[], board(Mapper::EverDriveX));
    assert_eq!(read(&x, 0xa1_30d0, Size::Word).mask, 0);
    assert_eq!(read(&x, 0xa1_30d2, Size::Word).mask, 0);
    assert_eq!(read(&x, 0xa1_30e4, Size::Word).mask, 0x4007);
}

/// PRO MD+: any other key value disables the overlay. `MegaSD` MD+ reads
/// `BATE`, the key back and a constant idle command value.
#[test]
fn md_plus_key_and_megasd_variant() {
    let mut pro = cart(
        &[],
        Board {
            md_plus: true,
            ..board(Mapper::EverDrivePro)
        },
    );
    word(&mut pro, 0x3_f7fa, 0xcd54);
    assert_eq!(read_word(&mut pro, 0x3_f7f6), 0x5241);
    assert_eq!(read(&pro, 0x3_f7fa, Size::Word).mask, 0);
    word(&mut pro, 0x3_f7fa, 0xcd55);
    assert_eq!(read(&pro, 0x3_f7f6, Size::Word).mask, 0);
    word(&mut pro, 0x3_f7fe, 0x1000);
    assert_eq!(pro.md_plus_command(), None);
    let plain = cart(&[], board(Mapper::EverDrivePro));
    assert_eq!(plain.md_plus_buffer(), None);

    let mut mega = cart(
        &[],
        Board {
            md_plus: true,
            ..board(Mapper::MegaSdSsf2)
        },
    );
    word(&mut mega, 0x3_f7fa, 0xcd54);
    assert_eq!(read_word(&mut mega, 0x3_f7f6), 0x4241);
    assert_eq!(read_word(&mut mega, 0x3_f7f8), 0x5445);
    assert_eq!(read_word(&mut mega, 0x3_f7fa), 0xcd54);
    word(&mut mega, 0x3_f7fe, 0x1100);
    assert_eq!(mega.md_plus_command(), Some(0x1100));
    assert_eq!(read_word(&mut mega, 0x3_f7fe), 0);
}

// -------------------------------------------------------------- MegaSD

/// `MegaSD` enhanced SSF2: unlock without D5 permits window 0 changes but
/// not writes; `$A130FF` other values select ROM through D3–D0.
#[test]
fn megasd_unlock_write_enable_and_window_seven_rom() {
    let rom = tagged(16, WINDOW as usize);
    let mut cart = cart(&rom, board(Mapper::MegaSdSsf2));
    word(&mut cart, REG, 0x0080);
    byte(&mut cart, REG + 1, 3);
    assert_eq!(value(&cart, 0), 3);
    word(&mut cart, 0x10_0000, 0x1234);
    assert_eq!(value(&cart, 0x10_0000), 2);
    word(&mut cart, REG, 0x00a0);
    assert_eq!(value(&cart, 0), 0);
    word(&mut cart, 0x10_0000, 0xabcd);
    assert_eq!(read(&cart, 0x10_0000, Size::Word).data, 0xabcd);
    word(&mut cart, REG, 0);
    byte(&mut cart, REG + 1, 5);
    assert_eq!(value(&cart, 0), 0);
    byte(&mut cart, REG + 15, 0x2c);
    assert_eq!(value(&cart, 7 * WINDOW), 12);
    assert!(!cart.megasd_pcm_selected());
}

// ------------------------------------------------------ lock-on, J-Cart

/// Lock-on: D0 clear shows the top cartridge's upper half at `$300000`;
/// the base 2 MiB never changes; D0 set patches only `$300000–$3FFFFF`.
#[test]
fn lock_on_window_decode_by_d0() {
    let media = LockOnMedia::new(raw(&tagged(0x24, 0x1_0000)), None).unwrap();
    let unit = media.board(1000);
    let top: Vec<u8> = tagged(0x40, 0x1_0000)
        .iter()
        .map(|page| page + 0x80)
        .collect();
    let top_board = board(Mapper::Linear);
    let mut cart =
        Cartridge::new_lock_on(media.into_image(), unit, raw(&top), top_board, *b"rows").unwrap();
    for d0 in [false, true] {
        word(&mut cart, REG, u16::from(d0));
        assert_eq!(value(&cart, 0x1f_0000), 0x1f);
        assert_eq!(value(&cart, 0x2f_0000), 0xaf);
        assert_eq!(value(&cart, 0x30_0000), if d0 { 0x20 } else { 0xb0 });
        assert_eq!(value(&cart, 0x3f_ffff), if d0 { 0x23 } else { 0xbf });
    }
}

/// J-Cart: without an EEPROM, D7 has no driver and D15 none either; console
/// reset returns TH to its idle level.
#[test]
fn jcart_without_eeprom_and_reset() {
    let mut cart = cart(
        &[],
        Board {
            jcart: true,
            ..board(Mapper::Linear)
        },
    );
    cart.jcart_pad(0, 0x01, 0x02);
    cart.jcart_pad(1, 0x04, 0x08);
    assert_eq!(
        read(&cart, 0x3f_fffe, Size::Word),
        Driven {
            data: 0x0842,
            mask: 0x7f7f
        }
    );
    word(&mut cart, 0x38_0000, 0);
    assert_eq!(read(&cart, 0x38_fffe, Size::Word).data, 0x0401);
    word(&mut cart, 0x37_fffe, 1);
    assert!(!cart.jcart_th());
    cart.reset();
    assert!(cart.jcart_th());
    cart.jcart_pad(2, 0, 0);
}

// ------------------------------------------------------------------ I²C

struct I2c<'a> {
    cart: &'a mut Cartridge,
    edge: u64,
}

impl I2c<'_> {
    fn lines(&mut self, clock: bool, data: bool) {
        self.edge += 1;
        let value = u16::from(clock) * 2 + u16::from(data);
        self.cart.apply(
            &req(RAM + 1, Size::Byte, CycleKind::Write, value),
            Time::md(self.edge),
        );
    }

    fn start(&mut self) {
        self.lines(false, true);
        self.lines(true, true);
        self.lines(true, false);
    }

    fn stop(&mut self) {
        self.lines(false, false);
        self.lines(true, false);
        self.lines(true, true);
    }

    fn send(&mut self, data: u8) -> bool {
        for bit in (0..8).rev() {
            let data = data & (1 << bit) != 0;
            self.lines(false, data);
            self.lines(true, data);
        }
        self.lines(false, true);
        self.lines(true, true);
        let ack = value(self.cart, RAM + 1) & 1 == 0;
        self.lines(false, true);
        ack
    }
}

/// I²C protocol: a repeated START after data bytes abandons the staged
/// page; nothing is programmed and no deadline is scheduled.
#[test]
fn repeated_start_abandons_staged_page() {
    let mut cart = cart(
        &[],
        Board {
            save: Save::Eeprom(Eeprom::new(Part::X24c01, Wiring::Sega, 0, 1000)),
            ..board(Mapper::Linear)
        },
    );
    let mut bus = I2c {
        cart: &mut cart,
        edge: 0,
    };
    bus.start();
    assert!(bus.send(0x06));
    assert!(bus.send(0x11));
    bus.start();
    bus.stop();
    assert_eq!(bus.cart.next_output_change(), Time::md(u64::MAX));
    bus.cart.advance_to(Time::md(1 << 40));
    assert_eq!(bus.cart.export_save()[3], 0xff);
}

/// Sega and EA wirings: an even-byte-only write drives nothing; the decode
/// is `$200000–$3FFFFF`; reads below it are ROM.
#[test]
fn sega_and_ea_lines_take_the_odd_byte() {
    for (wiring, sda, scl) in [(Wiring::Sega, 1u8, 2u8), (Wiring::Ea, 0x80, 0x40)] {
        let mut cart = cart(
            &[0x5a],
            Board {
                save: Save::Eeprom(Eeprom::new(Part::X24c01, wiring, 0, 1000)),
                rom_mask: 0,
                ..board(Mapper::Linear)
            },
        );
        assert_eq!(value(&cart, RAM + 1), u16::from(sda));
        assert_eq!(read(&cart, RAM, Size::Byte).mask, 0);
        byte(&mut cart, RAM, 0);
        assert_eq!(value(&cart, RAM + 1), u16::from(sda), "{wiring:?}");
        byte(&mut cart, 0x1f_ffff, scl);
        assert_eq!(value(&cart, 0x3f_ffff), u16::from(sda));
        byte(&mut cart, 0x3f_ffff, scl);
        assert_eq!(value(&cart, RAM + 1), 0);
        assert_eq!(value(&cart, 0x1f_ffff), 0x5a);
    }
}

#[test]
fn linear_eeprom_rom_prefix_matches_board_reads_up_to_the_serial_window() {
    for wiring in [
        Wiring::Sega,
        Wiring::Ea,
        Wiring::Acclaim16,
        Wiring::Acclaim32,
        Wiring::Codemasters,
    ] {
        let cart = cart(
            &[0x15, 0xac, 0x58],
            Board {
                rom_mask: 3,
                save: Save::Eeprom(Eeprom::new(Part::X24c01, wiring, 0, 1000)),
                ..board(Mapper::Linear)
            },
        );
        for addr in [0, 1, 2, 3, RAM - 2, RAM - 1] {
            for size in [Size::Byte, Size::Word] {
                let beat = req(addr, size, CycleKind::Fetch, 0);
                assert_eq!(
                    cart.linear_rom(addr).unwrap().read(&beat),
                    cart.read_driven(&beat, T)
                );
            }
        }
        assert!(cart.linear_rom(RAM).is_none());
        assert!(cart.linear_rom(0x3f_ffff).is_none());
    }
}

/// Codemasters wiring: lines in `$300000–$37FFFF`, SDA read on D7 in
/// `$380000–$3FFFFF`; each window is ROM for the other direction.
#[test]
fn codemasters_write_and_read_windows_are_split() {
    let mut cart = cart(
        &[0x5a],
        Board {
            save: Save::Eeprom(Eeprom::new(Part::At24c08, Wiring::Codemasters, 0, 1000)),
            rom_mask: 0,
            ..board(Mapper::Linear)
        },
    );
    assert_eq!(
        read(&cart, 0x38_0000, Size::Word),
        Driven {
            data: 0x80,
            mask: 0x80
        }
    );
    assert_eq!(value(&cart, 0x30_0001), 0x5a);
    word(&mut cart, 0x38_0000, 2);
    assert_eq!(value(&cart, 0x38_0001), 0x80);
    byte(&mut cart, 0x37_fffe, 2);
    assert_eq!(value(&cart, 0x38_0001), 0);
}

/// Acclaim 32-Mbit wiring: only a word write moves the D0 read mux; byte
/// writes still drive lines; the decode ends at `$2FFFFF`; reset selects ROM.
#[test]
fn acclaim_32_mbit_mux() {
    let mut cart = cart(
        &[0xa5],
        Board {
            save: Save::Eeprom(Eeprom::new(Part::At24c02, Wiring::Acclaim32, 0, 1000)),
            rom_mask: 0,
            ..board(Mapper::Linear)
        },
    );
    assert_eq!(read(&cart, RAM, Size::Word).data, 0xa5a5);
    word(&mut cart, 0x30_0000, 0x0100);
    assert_eq!(read(&cart, RAM, Size::Word).data, 0xa5a5);
    word(&mut cart, RAM, 0x0100);
    assert_eq!(read(&cart, RAM, Size::Word), Driven { data: 0, mask: 1 });
    byte(&mut cart, RAM + 1, 1);
    assert_eq!(read(&cart, RAM, Size::Word), Driven { data: 1, mask: 1 });
    byte(&mut cart, RAM, 1);
    assert_eq!(read(&cart, 0x2f_fffe, Size::Word).mask, 1);
    assert_eq!(read(&cart, 0x30_0000, Size::Word).data, 0xa5a5);
    cart.reset();
    assert_eq!(read(&cart, RAM, Size::Word).data, 0xa5a5);
    word(&mut cart, RAM, 0x0101);
    assert_eq!(read(&cart, RAM, Size::Word).data, 0xa5a5);
}

/// Acclaim 16-Mbit wiring: D1 SCL, D0 SDA from either byte's payload; SDA
/// reads back on D1.
#[test]
fn acclaim_16_mbit_lines() {
    let mut cart = cart(
        &[],
        Board {
            save: Save::Eeprom(Eeprom::new(Part::X24c02, Wiring::Acclaim16, 0, 1000)),
            ..board(Mapper::Linear)
        },
    );
    assert_eq!(read(&cart, RAM, Size::Word), Driven { data: 2, mask: 2 });
    byte(&mut cart, RAM, 2);
    assert_eq!(read(&cart, RAM, Size::Word).data, 0);
    byte(&mut cart, RAM + 1, 3);
    assert_eq!(read(&cart, RAM, Size::Word).data, 2);
}

// ---------------------------------------------------------------- CFI

static SECTORS: [SectorRegion; 2] = [
    SectorRegion {
        count: 8,
        bytes_per_sector: 0x2000,
    },
    SectorRegion {
        count: 63,
        bytes_per_sector: 0x1_0000,
    },
];
static ID: [(u32, u16); 1] = [(0, 0x00c2)];

fn flash() -> Flash {
    Flash {
        bytes: 0x40_0000,
        aperture: 0x40_0000,
        upper_rom: false,
        unlock: [0x555, 0x2aa],
        query_address: 0x55,
        autoselect: &ID,
        query: &[],
        sectors: &SECTORS,
        save_start: 0x3f_0000,
        save_end: 0x3f_ffff,
        bank: None,
    }
}

fn program(cart: &mut Cartridge, at: u32, data: u16) {
    word(cart, 0xaaa, 0xaa);
    word(cart, 0x554, 0x55);
    word(cart, 0xaaa, 0xa0);
    word(cart, at, data);
}

fn erase(cart: &mut Cartridge, at: u32, command: u16) {
    for step in [0x80, command] {
        word(cart, 0xaaa, 0xaa);
        word(cart, 0x554, 0x55);
        word(
            cart,
            if command == 0x10 || step == 0x80 {
                0xaaa
            } else {
                at
            },
            step,
        );
    }
}

/// NOR flash-save: a wrong unlock address programs nothing; sector erase
/// follows the descriptor's geometry and reset returns to array.
#[test]
fn cfi_unlock_geometry_and_reset() {
    let flash_board = Board {
        save: Save::Flash(flash()),
        ..board(Mapper::Linear)
    };
    let mut cart = cart(&[0x12, 0x34], flash_board);
    word(&mut cart, 0xaaa, 0xaa);
    word(&mut cart, 0x556, 0x55);
    word(&mut cart, 0xaaa, 0xa0);
    word(&mut cart, 0x100, 0);
    assert_eq!(read_word(&mut cart, 0x100), 0xffff);
    program(&mut cart, 0x100, 0);
    assert_eq!(read_word(&mut cart, 0x100), 0);
    for at in [0x2000, 0x1_0000, 0x2_0000] {
        program(&mut cart, at, 0x00ff);
    }
    // Sector 0 is 8 KiB, so erasing it leaves $2000 programmed.
    erase(&mut cart, 0x100, 0x30);
    assert_eq!(read_word(&mut cart, 0), 0xffff);
    assert_eq!(read_word(&mut cart, 0x2000), 0x00ff);
    // The first 64 KiB sector starts at $10000.
    erase(&mut cart, 0x1_fffe, 0x30);
    assert_eq!(read_word(&mut cart, 0x1_0000), 0xffff);
    assert_eq!(read_word(&mut cart, 0x2_0000), 0x00ff);
    word(&mut cart, 0xaaa, 0xaa);
    word(&mut cart, 0x554, 0x55);
    word(&mut cart, 0xaaa, 0x90);
    assert_eq!(read_word(&mut cart, 0), 0x00c2);
    cart.reset();
    assert_eq!(read_word(&mut cart, 0), 0xffff);
}

/// NOR flash-save: descriptors whose geometry does not cover the part, or
/// a flash board on a non-linear mapper, are rejected.
#[test]
fn invalid_flash_descriptors_are_rejected() {
    static SHORT: [SectorRegion; 1] = [SectorRegion {
        count: 1,
        bytes_per_sector: 0x1_0000,
    }];
    for bad in [
        Board {
            save: Save::Flash(Flash {
                sectors: &SHORT,
                ..flash()
            }),
            ..board(Mapper::Linear)
        },
        Board {
            save: Save::Flash(Flash {
                save_end: 0x40_0000,
                ..flash()
            }),
            ..board(Mapper::Linear)
        },
        Board {
            save: Save::Flash(flash()),
            ..board(Mapper::Ssf)
        },
    ] {
        assert_eq!(
            Cartridge::new(raw(&[]), bad, *b"rows").err(),
            Some(CartError::Board)
        );
    }
}

// ------------------------------------------------- unlicensed / custom

/// Realtec pin model: each force-mask bit replaces one of page bits 1–2.
#[test]
fn realtec_force_mask_bits_are_independent() {
    let rom = tagged(16, 0x1_0000);
    let mut cart = cart(&rom, board(Mapper::RealtecPins));
    byte(&mut cart, 0x40_2000, 1);
    byte(&mut cart, 0x40_4000, 3);
    byte(&mut cart, 0x40_0000, 1);
    for (page, expected) in [(0, 2), (4, 6), (5, 7), (8, 2), (13, 7)] {
        assert_eq!(value(&cart, page << 16), expected, "page {page}");
    }
    byte(&mut cart, 0x40_2000, 0);
    assert_eq!(value(&cart, 0), 2);
}

/// Radica 128 KiB: the upper 2 MiB stays linear. 1800-in-1: only a word
/// read selects or drives the menu strap.
#[test]
fn radica_upper_half_and_1800_word_only() {
    let rom = tagged(64, 0x1_0000);
    let mut radica = cart(&rom, board(Mapper::Radica128));
    assert_eq!(read_word(&mut radica, 0xa1_300a), 0xffff);
    assert_eq!(value(&radica, 0), 4);
    assert_eq!(value(&radica, RAM), 0x20);
    let mut many = cart(&rom, board(Mapper::Multicart1800 { menu: 1 }));
    let probe = req(0xa1_3022, Size::Byte, CycleKind::Read, 0);
    assert_eq!(many.read_driven(&probe, T).mask, 0);
    many.apply(&probe, T);
    assert_eq!(value(&many, 0), 0);
    assert_eq!(read_word(&mut many, 0xa1_3022), 1);
    assert_eq!(value(&many, 0), 2 * 9);
    assert!(Cartridge::new(raw(&[]), board(Mapper::Multicart1800 { menu: 4 }), *b"rows").is_err());
}

/// SF-001/002/004: registers decode only in the low 64 KiB at offsets whose
/// A11–A8 match; other writes leave the map unchanged.
#[test]
fn sf_register_address_filters() {
    let rom = tagged(64, 0x1_0000);
    let mut sf1 = cart(&rom, board(Mapper::Sf001));
    for addr in [0xd01, 0xf01, 0x1_0e01] {
        byte(&mut sf1, addr, 0x80);
        assert_eq!(value(&sf1, 0), 0, "{addr:#x}");
    }
    byte(&mut sf1, 0xfe01, 0x80);
    assert_eq!(value(&sf1, 0), 56);
    let mut sf2 = cart(&rom, board(Mapper::Sf002));
    for addr in [0xd00, 0x1_0e00] {
        byte(&mut sf2, addr, 0x80);
        assert_eq!(value(&sf2, RAM), 32, "{addr:#x}");
    }
    byte(&mut sf2, 0x3e00, 0x80);
    assert_eq!(value(&sf2, RAM), 0);
    let mut sf4 = cart(&rom, board(Mapper::Sf004));
    byte(&mut sf4, 0x1_0f00, 0x70);
    assert_eq!(read_word(&mut sf4, 0xa1_3000), 0);
    byte(&mut sf4, 0x2f00, 0x70);
    assert_eq!(read_word(&mut sf4, 0xa1_3000), 0x70);
}

/// SF-001 D6: reads are undriven while register writes still work until
/// D5 locks.
#[test]
fn sf001_read_disable_before_lock() {
    let rom = tagged(64, 0x1_0000);
    let mut cart = cart(&rom, board(Mapper::Sf001));
    byte(&mut cart, 0xe00, 0x40);
    assert_eq!(read(&cart, 0x10_0000, Size::Word).mask, 0);
    byte(&mut cart, 0xe00, 0x80);
    assert_eq!(value(&cart, 0), 56);
    byte(&mut cart, 0xe00, 0x20);
    byte(&mut cart, 0xe00, 0x80);
    assert_eq!(value(&cart, 0), 0);
}

// ---------------------------------------------------------- fuzz / totality

fn xorshift(seed: u32) -> impl FnMut() -> u32 {
    let mut state = seed;
    move || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    }
}

fn low_byte(value: u32) -> u8 {
    value.to_le_bytes()[0]
}

const FORMATS: [Format; 8] = [
    Format::Auto,
    Format::Raw,
    Format::Swapped,
    Format::CopierRaw,
    Format::CopierSwapped,
    Format::Smd,
    Format::BareSmd,
    Format::Mdx,
];

/// Loader totality: arbitrary bytes with planted signatures, every format,
/// split chains and header-driven selection never panic.
#[test]
fn loader_and_selection_are_total_on_arbitrary_input() {
    let mut next = xorshift(0x9e37_79b9);
    for _ in 0..3000 {
        let len = match next() % 6 {
            0 => (next() % 16) as usize,
            1 => 0x200 + (next() % 16) as usize,
            2 => 0x400 + 0x200 * (next() % 3) as usize,
            3 => 0x200 + 0x4000 * (1 + (next() % 2) as usize),
            4 => 0x4000 * (1 + (next() % 2) as usize),
            _ => (next() % 0x9000) as usize,
        };
        let mut bytes: Vec<u8> = (0..len).map(|_| low_byte(next())).collect();
        let plants: [(usize, &[u8]); 9] = [
            (0x100, b"SEGA"),
            (0x100, b"ESAG"),
            (0x300, b"SEGA"),
            (8, &[0xaa, 0xbb, 6]),
            (8, &[0xaa, 0xbb, 7]),
            (0x280, b"EA"),
            (0x2280, b"SG"),
            (0x1b0, b"RA"),
            (0x100, b"SEGA SSF2"),
        ];
        for (at, tag) in plants {
            if next() % 3 == 0 && at + tag.len() <= bytes.len() {
                bytes[at..at + tag.len()].copy_from_slice(tag);
            }
        }
        if bytes.len() >= 3 && next() % 2 == 0 {
            bytes[1] = 3;
            bytes[2] = if next() % 2 == 0 { 0 } else { 0x40 };
        }
        for format in FORMATS {
            let Ok(image) = Image::load(&bytes, format) else {
                continue;
            };
            let _ = image.checksum();
            if let Some(header) = image.header() {
                let _ = (
                    header.parallel_save(),
                    header.rom_range(),
                    header.save_range(),
                );
            }
            if let Selection::Board(chosen) = selected(&image)
                && let Ok(cart) = Cartridge::new(image, chosen, *b"fuzz")
            {
                for addr in [0, 0x100, RAM, RAM + 1, 0x3f_ffff] {
                    let driven = read(&cart, addr, Size::Word);
                    assert_eq!(driven.data & !driven.mask, 0);
                }
            }
        }
        let split = (next() % 0x8000) as usize;
        let _ = Image::split_smd(&[
            &bytes[..split.min(bytes.len())],
            &bytes[split.min(bytes.len())..],
        ]);
    }
}

fn eeprom(part: Part, wiring: Wiring) -> Save {
    Save::Eeprom(Eeprom::new(part, wiring, 0, 1000))
}

static WIDE: [SectorRegion; 1] = [SectorRegion {
    count: 128,
    bytes_per_sector: 0x1_0000,
}];

fn every_board() -> Vec<Board> {
    let mappers = [
        Mapper::Linear,
        Mapper::Ssf,
        Mapper::EverDriveX,
        Mapper::EverDriveV2,
        Mapper::EverDrivePro,
        Mapper::EverDriveCdRam128,
        Mapper::EverDriveCdRam256,
        Mapper::MegaSdSsf2,
        Mapper::MegaSdWritable,
        Mapper::LockOn {
            top_present: true,
            top_mask: 0x1f_ffff,
        },
        Mapper::RealtecPins,
        Mapper::RealtecSpan,
        Mapper::MulticartBase,
        Mapper::MulticartRotate,
        Mapper::Radica64,
        Mapper::Radica128,
        Mapper::Multicart1800 { menu: 2 },
        Mapper::Golden250,
        Mapper::Wd1601,
        Mapper::Sf001,
        Mapper::Sf002,
        Mapper::Sf004,
    ];
    let saves = [
        Save::None,
        save(RAM + 1, RAM + 0x3fff, Lane::Odd, 0x2000, STANDARD, true),
        save(
            0x3c_0000,
            0x3f_ffff,
            Lane::Both,
            0x2000,
            SaveGate::Mapper,
            false,
        ),
        eeprom(Part::X24c01, Wiring::Sega),
        eeprom(Part::X24c01, Wiring::Ea),
        eeprom(Part::X24c02, Wiring::Acclaim16),
        eeprom(Part::At24c16, Wiring::Acclaim32),
        eeprom(Part::C24c65, Wiring::Codemasters),
    ];
    let mut boards = Vec::new();
    for (i, mapper) in mappers.into_iter().enumerate() {
        for (j, save) in saves.into_iter().enumerate() {
            boards.extend([board(PIER), board(PAPRIUM)]);
            boards.push(Board {
                save,
                jcart: (i + j) % 3 == 0,
                md_plus: (i + j) % 4 == 0,
                x_math: true,
                ..board(mapper)
            });
        }
    }
    boards.push(Board {
        save: Save::Flash(Flash {
            bank: Some(top_cart::FlashBank {
                register: REG + 1,
                select: 1,
                window_start: 0x30_0000,
            }),
            aperture: 0x40_0000,
            bytes: 0x40_0000,
            ..flash()
        }),
        ..board(Mapper::Linear)
    });
    boards.push(Board {
        save: Save::Flash(Flash {
            bytes: 0x80_0000,
            upper_rom: true,
            sectors: &WIDE,
            save_start: 0x7f_0000,
            save_end: 0x7f_ffff,
            bank: Some(top_cart::FlashBank {
                register: REG + 1,
                select: 2,
                window_start: 0x3f_0000,
            }),
            ..flash()
        }),
        ..board(Mapper::Linear)
    });
    boards
}

fn random_beat(next: &mut impl FnMut() -> u32) -> CycleReq {
    let pick = next();
    let addr = match pick % 9 {
        0 => 0xa1_3000 | (next() & 0xff),
        1 => 0xa1_30d0 | (next() & 0x3f),
        2 => RAM | (next() & 0x1f_ffff),
        3 => next() & 0xffff,
        4 => 0x40_0000 | ((next() & 3) << 13),
        5 => 0x3_f7f0 | (next() & 0x80f),
        6 => 0x40_0000 | (next() & 0x3f_ffff),
        7 => 0xaaa | (next() & 0x1),
        _ => next(),
    };
    let kinds = [
        CycleKind::Read,
        CycleKind::Write,
        CycleKind::Fetch,
        CycleKind::RmwRead,
        CycleKind::RmwWrite,
        CycleKind::Iack,
        CycleKind::Pin,
    ];
    let size = [Size::Byte, Size::Word, Size::Long][(pick >> 8) as usize % 3];
    let data = u16::try_from(next() & 0xffff).unwrap();
    req(addr, size, kinds[(pick >> 12) as usize % kinds.len()], data)
}

/// Guest data cannot panic the device, produce driven bits outside the
/// mask, or leave scalars that fail validation, on any board.
#[test]
fn every_board_survives_random_bus_traffic() {
    let mut next = xorshift(0x1357_9bdf);
    let image: Vec<u8> = (0..0x2_0000).map(|_| low_byte(next())).collect();
    let mut scalars = CartScalars::power_on();
    for board in every_board() {
        let mut cart = Cartridge::new(raw(&image), board, *b"fuzz").unwrap();
        for _ in 0..30 {
            cart.peer_push(low_byte(next()));
        }
        for edge in 1..1500u64 {
            let time = Time::md(edge * 37);
            let beat = random_beat(&mut next);
            cart.advance_to(time);
            let driven = cart.read_driven(&beat, time);
            assert_eq!(driven.data & !driven.mask, 0, "{board:?} {beat:?}");
            if beat.size == Size::Byte {
                assert_eq!(driven.mask & 0xff00, 0);
            }
            cart.apply(&beat, time);
            match next() % 64 {
                0 => cart.reset(),
                1 => {
                    let _ = cart.peer_pop();
                    cart.peer_clear_busy(6);
                    cart.md_plus_ack(0x1234);
                    cart.peer_spi_complete(0x55aa, true);
                }
                2 => {
                    let _ = cart.import_save(&vec![0x5a; cart.export_save().len()]);
                }
                _ => {}
            }
            cart.save_scalars(&mut scalars);
            Cartridge::validate(&scalars, cart.config()).unwrap();
        }
    }
}

/// Snapshot decoding: corrupted positional states are rejected or restore
/// a device that still runs without panicking.
#[test]
fn corrupted_snapshots_are_rejected_or_safe() {
    let identity = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 0,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let mut next = xorshift(0x2468_ace1);
    for board in [
        Board {
            save: eeprom(Part::C24c65, Wiring::Codemasters),
            jcart: true,
            ..board(Mapper::Linear)
        },
        Board {
            md_plus: true,
            x_math: true,
            ..board(Mapper::EverDrivePro)
        },
        board(Mapper::RealtecSpan),
        board(Mapper::Sf004),
        board(PIER),
        board(PAPRIUM),
    ] {
        let make = |id| {
            Synced::new(
                Cartridge::new(raw(&tagged(4, 0x1_0000)), board, *b"snap").unwrap(),
                NonZeroU64::new(id).unwrap(),
                &identity,
            )
            .unwrap()
        };
        let mut original = make(1);
        for edge in 1..400u64 {
            let beat = random_beat(&mut next);
            original.sys.apply(&beat, Time::md(edge * 11));
        }
        original.set_cut(Time::md(5000));
        let mut scratch = Scratch::new(CartScalars::power_on());
        let mut state = vec![0; size_bound(&original)];
        encode(&original, Form::Positional, &mut state, &mut scratch).unwrap();
        let scalar_span = state.len().min(4096);
        for _ in 0..400 {
            let mut corrupt = state.clone();
            for _ in 0..=(next() % 3) {
                let at = next() as usize % scalar_span;
                corrupt[at] ^= low_byte(next()) | 1;
            }
            let mut restored = make(2);
            if decode(&mut restored, Form::Positional, &corrupt, &mut scratch).is_ok() {
                for edge in 1..64u64 {
                    let time = Time::md(5000 + edge * 13);
                    let beat = random_beat(&mut next);
                    restored.sys.advance_to(time);
                    let driven = restored.sys.read_driven(&beat, time);
                    assert_eq!(driven.data & !driven.mask, 0);
                    restored.sys.apply(&beat, time);
                }
            }
        }
    }
}

// ----------------------------------------------------- compatibility boards

const PIER: Mapper = Mapper::PierSolar {
    boot_offset: 0x8000,
};
const PAPRIUM: Mapper = Mapper::PapriumReplacement {
    cpu: 0,
    sdram_bytes: 256,
};
const SPI_PINS: u32 = 0xa1_3009;
const SPI_OUT: u32 = 0xa1_300b;

fn pier_open(cart: &mut Cartridge) {
    for _ in 0..3 {
        cart.apply(&req(0x1_0000, Size::Byte, CycleKind::Read, 0), T);
    }
}

#[test] // P5, single-source compatibility model.
fn pier_solar_boot_slice_and_completed_byte_reads() {
    let mut rom = tagged(6, 0x8000);
    rom[0x8001] = 0x7c;
    rom[0xc001] = 0x4e;
    let mut cart = cart(&rom, board(PIER));
    for addr in [1, 0x8001, 0x20_0001, 0x3f_8001] {
        assert!(cart.linear_rom(addr).is_none());
        assert_eq!(value(&cart, addr), 0x7c);
    }
    assert_eq!(value(&cart, 0x20_4001), 0x4e);

    // Samples, word reads and byte reads outside the range do not count.
    for _ in 0..4 {
        assert_eq!(value(&cart, 0x1_0000), 1);
        assert_eq!(read_word(&mut cart, 0x1_0000), 0x017c);
        for addr in [0xffff, 0x2_0000] {
            cart.apply(&req(addr, Size::Byte, CycleKind::Read, 0), T);
        }
    }
    for addr in [0x1_0000, 0x1_0001, 0x1_ffff] {
        let beat = req(addr, Size::Byte, CycleKind::Read, 0);
        assert_eq!(
            cart.read_driven(&beat, T).data,
            if addr == 0x1_0001 { 0x7c } else { 1 }
        );
        cart.apply(&beat, T);
    }
    assert_eq!(value(&cart, 0x1_0000), 2);
    assert_eq!(value(&cart, 0x2_0000), 4);
    cart.reset();
    assert_eq!(value(&cart, 1), 0x7c);
    pier_open(&mut cart);
    assert_eq!(value(&cart, 1), 0);
}

#[test] // P5, single-source compatibility model.
fn pier_solar_bank_windows_and_control_strobes() {
    let mut rom = tagged(10, WINDOW as usize);
    rom[(8 * WINDOW + 0x1234) as usize] = 0xb6;
    let mut cart = cart(&rom, board(PIER));
    pier_open(&mut cart);
    word(&mut cart, 0xa1_3002, 0x0809);
    assert_eq!(value(&cart, 5 * WINDOW), 5);
    byte(&mut cart, 0xa1_3000, 2);
    byte(&mut cart, 0xa1_3003, 9);
    assert_eq!(value(&cart, 5 * WINDOW), 5);

    word(&mut cart, 0xa1_3000, 0x0002);
    byte(&mut cart, 0xa1_3002, 9);
    assert_eq!(value(&cart, 5 * WINDOW), 5);
    word(&mut cart, 0xa1_3002, 0x0308);
    byte(&mut cart, 0xa1_3005, 2);
    byte(&mut cart, 0xa1_3007, 1);
    assert_eq!(value(&cart, 5 * WINDOW - 1), 4);
    assert_eq!(value(&cart, 5 * WINDOW), 8);
    assert_eq!(value(&cart, 5 * WINDOW + 0x1234), 0xb6);
    assert_eq!(value(&cart, 6 * WINDOW), 2);
    assert_eq!(value(&cart, 7 * WINDOW), 1);
    // A selector has four bits, and bank 15 is outside this image.
    byte(&mut cart, 0xa1_3007, 0x23);
    assert_eq!(value(&cart, 7 * WINDOW), 3);
    byte(&mut cart, 0xa1_3007, 0x2f);
    assert_eq!(read(&cart, 7 * WINDOW, Size::Word).mask, 0);
    byte(&mut cart, 0xa1_3001, 1);
    byte(&mut cart, 0xa1_3005, 3);
    assert_eq!(value(&cart, 6 * WINDOW), 2);
    cart.reset();
    pier_open(&mut cart);
    assert_eq!(value(&cart, 5 * WINDOW), 5);
}

fn spi_select(cart: &mut Cartridge, selected: bool) {
    byte(cart, SPI_PINS, if selected { 4 } else { 12 });
}

fn spi_bit(cart: &mut Cartridge, outgoing: u8) -> u8 {
    byte(cart, SPI_PINS, 4 | outgoing);
    byte(cart, SPI_PINS, 6 | outgoing);
    u8::try_from(value(cart, SPI_OUT)).unwrap()
}

fn spi_send(cart: &mut Cartridge, bytes: &[u8]) {
    for &data in bytes {
        for bit in (0..8).rev() {
            spi_bit(cart, (data >> bit) & 1);
        }
    }
}

fn spi_receive(cart: &mut Cartridge) -> u8 {
    (0..8).fold(0, |value, _| (value << 1) | spi_bit(cart, 0))
}

fn spi_command(cart: &mut Cartridge, bytes: &[u8]) {
    spi_select(cart, true);
    spi_send(cart, bytes);
    spi_select(cart, false);
}

#[test] // P5/P6, single-source compatibility model.
fn pier_spi_strobes_hold_and_chip_select_framing() {
    let mut cart = cart(&[0; 1], board(PIER));
    assert_eq!(
        read(&cart, SPI_OUT - 1, Size::Word),
        Driven { data: 1, mask: 1 }
    );
    assert_eq!(read(&cart, SPI_OUT - 1, Size::Byte).mask, 0);
    assert_eq!(read(&cart, SPI_OUT + 2, Size::Byte).mask, 0);

    spi_select(&mut cart, true);
    spi_send(&mut cart, &[5]);
    // Hold pauses even while the clock runs. An even-byte write cannot release it.
    for _ in 0..3 {
        byte(&mut cart, SPI_PINS, 0);
        byte(&mut cart, SPI_PINS - 1, 6);
        byte(&mut cart, SPI_PINS, 2);
        assert_eq!(value(&cart, SPI_OUT), 1);
    }
    word(&mut cart, SPI_PINS - 1, 0x0006); // Still high: no edge.
    assert_eq!(value(&cart, SPI_OUT), 1);
    word(&mut cart, SPI_PINS - 1, 0xff04);
    word(&mut cart, SPI_PINS - 1, 0xff06);
    assert_eq!(value(&cart, SPI_OUT), 0);
    spi_select(&mut cart, false);
    assert_eq!(value(&cart, SPI_OUT), 1);

    // Clocks with CS high cannot enter the next frame; deselect drops partial opcodes.
    for _ in 0..8 {
        byte(&mut cart, SPI_PINS, 12);
        byte(&mut cart, SPI_PINS, 14);
    }
    spi_select(&mut cart, true);
    for _ in 0..3 {
        spi_bit(&mut cart, 1);
    }
    spi_select(&mut cart, false);
    spi_select(&mut cart, true);
    spi_bit(&mut cart, 0);
    byte(&mut cart, SPI_PINS - 1, 0);
    byte(&mut cart, SPI_PINS, 6); // Clock must still be high.
    for bit in [0, 0, 0, 0, 1, 1, 0] {
        spi_bit(&mut cart, bit);
    }
    spi_select(&mut cart, false);
    spi_select(&mut cart, true);
    spi_send(&mut cart, &[5]);
    assert_eq!(spi_receive(&mut cart), 2);
}

#[test] // P6, single-source compatibility model.
fn pier_spi_write_gate_page_wrap_and_sequential_read() {
    let mut cart = cart(&[0], board(PIER));
    assert_eq!(cart.export_save().len(), 0x1_0000);
    spi_command(&mut cart, &[2, 0xff, 0xff, 0x12]);
    assert_eq!(cart.export_save()[0xffff], 0xff);
    spi_command(&mut cart, &[6]);
    spi_select(&mut cart, true);
    spi_send(&mut cart, &[2, 0xff, 0xff, 0xa6, 0xc5, 0x39]);
    assert_eq!(cart.export_save()[0xffff], 0xa6); // Visible before CS rises.
    assert_eq!(&cart.export_save()[0xff80..0xff82], &[0xc5, 0x39]);
    spi_select(&mut cart, false);
    spi_command(&mut cart, &[2, 0x00, 0x00, 0xbd, 0x42]);
    spi_command(&mut cart, &[4]);
    spi_command(&mut cart, &[2, 0x00, 0x00, 0]);
    cart.reset();

    spi_select(&mut cart, true);
    spi_send(&mut cart, &[3, 0xff, 0xff]);
    for expected in [0xa6, 0xbd, 0x42] {
        assert_eq!(spi_receive(&mut cart), expected);
    }
    let mut data = vec![0; 0x1_0000];
    data[123] = 0x71;
    cart.import_save(&data).unwrap();
    assert_eq!(cart.export_save()[123], 0x71);
}

#[test] // P6, single-source compatibility model.
fn pier_spi_status_and_each_protection_boundary() {
    let mut cart = cart(&[0], board(PIER));
    for (bp, first_protected) in [(0, 0x1_0000), (4, 0xc000), (8, 0x8000), (12, 0)] {
        cart.import_save(&vec![0xff; 0x1_0000]).unwrap();
        spi_command(&mut cart, &[6]);
        spi_command(&mut cart, &[1, bp | 0xf1]);
        spi_select(&mut cart, true);
        spi_send(&mut cart, &[5]);
        assert_eq!(spi_receive(&mut cart), bp | 2);
        spi_select(&mut cart, false);
        for addr in [0_u16, 0x7fff, 0x8000, 0xbfff, 0xc000, 0xffff] {
            let [hi, lo] = addr.to_be_bytes();
            spi_command(&mut cart, &[2, hi, lo, 0x69]);
            let i = usize::from(addr);
            assert_eq!(
                cart.export_save()[i],
                if i < first_protected { 0x69 } else { 0xff }
            );
        }
    }
}

#[test] // W1, single-source public replacement.
fn paprium_shared_ram_is_lane_writable_and_reseeded_on_reset() {
    let mut rom = vec![0x9c; 0x1_0002];
    rom[0x1fff..0x2002].copy_from_slice(&[0x45, 0x23, 0x67]);
    let mut cart = cart(&rom, board(PAPRIUM));
    for addr in [0x1ffe, 0x2000, 0x1_0000] {
        assert!(cart.linear_rom(addr).is_none());
    }
    assert_eq!(read_word(&mut cart, 0x1ffe), 0x9c45);
    assert_eq!(read_word(&mut cart, 0x2000), 0x2367);
    byte(&mut cart, 0x1fff, 0xe7);
    byte(&mut cart, 0x1ffe, 0xcb);
    word(&mut cart, 0x100, 0x2468);
    word(&mut cart, 0x2000, 0);
    assert_eq!(read_word(&mut cart, 0x1ffe), 0xcbe7);
    assert_eq!(read_word(&mut cart, 0x100), 0x2468);
    assert_eq!(read_word(&mut cart, 0x2000), 0x2367);
    assert!(cart.paprium_write_shared(0x100, &[0x57, 0x64]));
    assert_eq!(&cart.paprium_shared().unwrap()[0x100..0x102], &[0x57, 0x64]);
    assert!(!cart.paprium_write_shared(0x1fff, &[0, 0]));
    cart.reset();
    assert_eq!(read_word(&mut cart, 0x1ffe), 0x9c45);
    assert_eq!(read_word(&mut cart, 0x100), 0x9c9c);
}

#[test] // W1, single-source public replacement.
fn paprium_command_strobe_service_bits_and_responses() {
    let mut cart = cart(&[0; 1], board(PAPRIUM));
    word(&mut cart, 0x1fe4, 0x1101);
    word(&mut cart, 0x1fe6, 0x2033);
    word(&mut cart, 0x1fea, 0);
    byte(&mut cart, 0x1fea, 0x12);
    byte(&mut cart, 0x1feb, 0x34);
    word(&mut cart, 0x1fe8, 0xffff);
    assert_eq!(cart.paprium_take_command(), None);
    assert!(!cart.paprium_complete(0));
    assert_eq!(read_word(&mut cart, 0x1fea), 0x1234);

    word(&mut cart, 0x1fea, 0x00aa);
    assert_eq!(read_word(&mut cart, 0x1fe4), 0x1101);
    assert_eq!(cart.paprium_take_command(), Some(0x00aa));
    assert_eq!(cart.paprium_take_command(), None);
    assert_eq!(read_word(&mut cart, 0x1fe4), 0x1105);
    assert_eq!(read_word(&mut cart, 0x1fe6), 0x6033);
    assert_eq!(read_word(&mut cart, 0x1fea), 0x00aa);
    assert!(cart.paprium_complete(0xcafe));
    assert_eq!(read_word(&mut cart, 0x1fea), 0x00ff);
    assert_eq!(read_word(&mut cart, 0x1fe4), 0x1101);
    assert_eq!(read_word(&mut cart, 0x1fe6), 0x2033);

    for command in [0xdb90, 0xdf01, 0xe002] {
        word(&mut cart, 0x1fea, command);
        assert_eq!(cart.paprium_take_command(), Some(command));
        assert!(cart.paprium_complete(command & 0xff));
        assert_eq!(read_word(&mut cart, 0x1fea), command & 0xff);
    }
}

#[test] // W1, single-source public replacement.
fn paprium_overlay_advances_only_on_completed_cpu_reads() {
    let mut cart = cart(&vec![0x75; 0x1_0002], board(PAPRIUM));
    assert!(cart.paprium_write_sdram(4, &[0xa4, 0xa5, 0xb6, 0xb7, 0xc8, 0xc9]));
    assert!(cart.paprium_set_pointer(4));
    word(&mut cart, 0x1fea, 0x8142);
    assert_eq!(cart.paprium_take_command(), Some(0x8142));
    assert_eq!(read_word(&mut cart, 0x2000), 0x7575);
    assert!(cart.paprium_complete(0));
    assert_eq!(read_word(&mut cart, 0x1ffe), 0x7575);
    assert_eq!(read_word(&mut cart, 0x1_0000), 0x7575);
    for _ in 0..2 {
        assert_eq!(read(&cart, 0xfffe, Size::Word).data, 0xa4a5);
    }
    cart.apply(
        &CycleReq {
            master: 1,
            ..req(0x2000, Size::Word, CycleKind::Read, 0)
        },
        T,
    );
    word(&mut cart, 0x2000, 0);
    assert_eq!(read_word(&mut cart, 0xfffe), 0xa4a5);

    let odd = req(0x2001, Size::Byte, CycleKind::Read, 0);
    assert_eq!(cart.read_driven(&odd, T).data, 0xb7);
    cart.apply(&odd, T);
    assert_eq!(read_word(&mut cart, 0x2000), 0xc8c9);
    assert_eq!(read(&cart, 0x2000, Size::Word).mask, 0xffff); // Populated zero.
    assert!(cart.paprium_set_pointer(255));
    assert_eq!(read(&cart, 0x2000, Size::Word).mask, 0xff00);
    assert_eq!(read_word(&mut cart, 0x2000), 0);
    assert_eq!(read(&cart, 0x2000, Size::Word).mask, 0);
    word(&mut cart, 0x1fea, 0x8401);
    assert_eq!(cart.paprium_take_command(), Some(0x8401));
    assert!(cart.paprium_complete(0));
    assert_eq!(read_word(&mut cart, 0x2000), 0x7575);
}

// --------------------------------------------------- documented model choices

#[test]
fn realtec_invalid_span_uses_boot_slice() {
    let rom = tagged(8, 0x1_0000);
    let mut cart = cart(&rom, board(Mapper::RealtecSpan));
    assert_eq!(read_word(&mut cart, 0), 0x0707);
    byte(&mut cart, 0x40_2000, 1);
    assert_eq!(read_word(&mut cart, 0), 0);
    byte(&mut cart, 0x40_4000, 4);
    assert_eq!(read_word(&mut cart, 0), 0x0707);
    byte(&mut cart, 0x40_4000, 3);
    assert_eq!(read_word(&mut cart, 0), 0x0606);
    byte(&mut cart, 0x40_2000, 2); // Valid base, but the span crosses the end.
    assert_eq!(read_word(&mut cart, 0), 0x0707);
    byte(&mut cart, 0x40_2000, 0);
    assert_eq!(read_word(&mut cart, 0), 0x0707);
}

#[test]
fn realtec_read_100_does_not_pulse_reset() {
    struct Lines(Vec<(LineId, u8, Time)>);
    impl LineSink for Lines {
        fn drive(&mut self, line: LineId, level: u8, at: Time) {
            self.0.push((line, level, at));
        }
    }

    let mut cart = cart(&tagged(8, 0x1_0000), board(Mapper::RealtecPins));
    let mut out = Lines(Vec::new());
    for edge in [0, 8, 16] {
        let effect = Time::md(edge);
        let beat = req(0x100, Size::Word, CycleKind::Read, 0);
        assert_eq!(cart.sample(&beat, effect).0, 0x0707);
        cart.change(&beat, effect, &mut out);
        cart.advance(Time::md(edge + 8), &mut out);
    }
    assert!(out.0.is_empty());
    assert_eq!(cart.next_output_change(), Time::md(u64::MAX));
}

#[test]
fn everdrive_empty_fifo_drives_low_lane_ff() {
    for (mapper, port) in [
        (Mapper::EverDrivePro, 0xa1_30d0),
        (Mapper::EverDriveX, 0xa1_30e2),
    ] {
        let mut cart = cart(&[0], board(mapper));
        let empty = Driven {
            data: 0xff,
            mask: 0xff,
        };
        assert_eq!(read(&cart, port, Size::Word), empty);
        assert!(cart.peer_push(0));
        assert_eq!(read_word(&mut cart, port), 0);
        assert_eq!(read(&cart, port, Size::Word), empty);
    }
}

#[test]
fn everdrive_console_reset_clears_edio_and_x_spi() {
    let mut pro = cart(&[0x99, 0], board(Mapper::EverDrivePro));
    pro.peer_game_mode(false);
    assert!(pro.peer_push(0x55));
    byte(&mut pro, 0xa1_30d1, 0x33);
    word(&mut pro, 0xa1_30d4, 6);
    word(&mut pro, 0xa1_30de, 0xa55a);
    word(&mut pro, 0xa1_30dc, 1);
    for addr_byte in [1, 0, 0, 0] {
        byte(&mut pro, 0xa1_30db, addr_byte);
    }
    assert_eq!(read_word(&mut pro, 0xa1_30d4), 0x55a7);
    assert_eq!(read(&pro, 0xa1_30d8, Size::Word).data, 0);
    pro.reset();
    assert_eq!(read_word(&mut pro, 0xa1_30d2), 0xc000);
    assert_eq!(pro.peer_pop(), None);
    assert_eq!(read_word(&mut pro, 0xa1_30d4), 0x55a0);
    assert_eq!(read_word(&mut pro, 0xa1_30de), 0);
    assert!(!pro.take_menu_strobe());
    assert_eq!(read(&pro, 0xa1_30d8, Size::Word).data, 0x99);

    let mut x = cart(&[0], board(Mapper::EverDriveX));
    x.peer_spi_complete(0x9856, true);
    byte(&mut x, 0xa1_30e7, 3);
    word(&mut x, 0xa1_30e0, 0x1234);
    assert_eq!(x.pending_spi(), Some((0x1234, 3)));
    assert_eq!(read_word(&mut x, 0xa1_30e4), 0x4002);
    x.reset();
    assert_eq!(x.pending_spi(), None);
    assert_eq!(
        read(&x, 0xa1_30e0, Size::Word),
        Driven {
            data: 0xff,
            mask: 0xff
        }
    );
    assert_eq!(read_word(&mut x, 0xa1_30e4), 3);
}

#[test]
fn everdrive_x_byte_writes_leave_bank_and_control() {
    let mut cart = cart(&tagged(4, WINDOW as usize), board(Mapper::EverDriveX));
    word(&mut cart, REG, 0x9002);
    word(&mut cart, REG + 2, 3);
    for addr in REG..REG + 4 {
        byte(&mut cart, addr, 0);
    }
    assert_eq!(value(&cart, 0), 2);
    assert_eq!(value(&cart, WINDOW), 3);
    assert!(cart.everdrive_led());
}

#[test]
fn cfi_chip_erase_is_immediate_and_covers_all_sectors() {
    let mut cart = cart(
        &[0x12, 0x34],
        Board {
            save: Save::Flash(flash()),
            ..board(Mapper::Linear)
        },
    );
    for addr in [0x2000, 0x2_0000] {
        program(&mut cart, addr, 0);
        assert_eq!(read_word(&mut cart, addr), 0);
    }
    erase(&mut cart, 0, 0x10);
    for addr in [0, 0x2000, 0x2_0000] {
        assert_eq!(read_word(&mut cart, addr), 0xffff);
    }
}

#[test]
fn everdrive_pro_timer_uses_integer_md_ticks_per_ms() {
    let cart = cart(
        &[0],
        Board {
            ticks_per_ms: 53_693,
            ..board(Mapper::EverDrivePro)
        },
    );
    let timer = req(0xa1_30d6, Size::Word, CycleKind::Read, 0);
    for (edge, value) in [
        (53_692, 0),
        (53_693, 1),
        (53_693 * 65_536 - 1, 0xffff),
        (53_693 * 65_536, 0),
    ] {
        assert_eq!(
            cart.read_driven(&timer, Time::md(edge)),
            Driven {
                data: value,
                mask: 0xffff
            }
        );
    }
}

fn restore_cart(original: Cartridge, replacement: Cartridge) -> Cartridge {
    let identity = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 0,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let mut original = Synced::new(original, NonZeroU64::MIN, &identity).unwrap();
    original.set_cut(T);
    let mut restored = Synced::new(replacement, NonZeroU64::new(2).unwrap(), &identity).unwrap();
    let mut scratch = Scratch::new(CartScalars::power_on());
    let mut state = vec![0; size_bound(&original)];
    encode(&original, Form::Positional, &mut state, &mut scratch).unwrap();
    decode(&mut restored, Form::Positional, &state, &mut scratch).unwrap();
    restored.sys
}

#[test] // P5/P6, single-source compatibility model.
fn pier_checkpoint_preserves_countdown_and_partial_spi_byte() {
    let rom = tagged(5, 0x8000);
    let mut original = cart(&rom, board(PIER));
    let trigger = req(0x1_0000, Size::Byte, CycleKind::Read, 0);
    original.apply(&trigger, T);
    original.apply(&trigger, T);
    spi_command(&mut original, &[6]);
    spi_select(&mut original, true);
    spi_send(&mut original, &[2, 0x12, 0x34, 0x9c]);
    for bit in [1, 0, 1] {
        spi_bit(&mut original, bit);
    }

    let mut restored = restore_cart(original, cart(&rom, board(PIER)));
    assert_eq!(value(&restored, 0), 1);
    restored.apply(&trigger, T);
    assert_eq!(value(&restored, 0), 0);
    for bit in [0, 1, 1, 0, 0] {
        spi_bit(&mut restored, bit);
    }
    assert_eq!(&restored.export_save()[0x1234..0x1236], &[0x9c, 0xac]);
}

#[test] // W1, single-source public replacement.
fn paprium_checkpoint_preserves_pointer_memory_and_in_flight_command() {
    let rom = vec![0; 0x1_0000];
    let mut original = cart(&rom, board(PAPRIUM));
    assert!(original.paprium_write_sdram(0, &[0x32, 0x54, 0x76, 0x98]));
    word(&mut original, 0x1fea, 0x8100);
    assert_eq!(original.paprium_take_command(), Some(0x8100));
    assert!(original.paprium_complete(0));
    assert_eq!(read_word(&mut original, 0x2000), 0x3254);
    word(&mut original, 0x1fea, 0x8400);
    assert_eq!(original.paprium_take_command(), Some(0x8400));

    let mut restored = restore_cart(original, cart(&rom, board(PAPRIUM)));
    assert_eq!(read_word(&mut restored, 0x2000), 0x7698);
    assert_eq!(read_word(&mut restored, 0x1fe4), 4);
    assert_eq!(read_word(&mut restored, 0x1fe6), 0x4000);
    assert!(restored.paprium_complete(0x1144));
    assert_eq!(read_word(&mut restored, 0x1fea), 0x1144);
    assert_eq!(read_word(&mut restored, 0x2000), 0);
}

/// Authored bank stamps only; single-source compatibility policy, §6.
/// Large fixtures live under ~/.cache and are removed even if a test panics.
struct WideFixture(std::path::PathBuf);
impl WideFixture {
    fn new(bytes: usize) -> Self {
        use std::io::{Seek, SeekFrom, Write};
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::path::PathBuf::from(std::env::var_os("HOME").unwrap())
            .join(".cache")
            .join(format!(
                "top-wide8-{}-{}.bin",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
        let fixture = Self(path);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&fixture.0)
            .unwrap();
        file.set_len(bytes as u64).unwrap();
        for bank in 0..bytes / WINDOW as usize {
            for offset in [0, WINDOW as usize - 2] {
                file.seek(SeekFrom::Start((bank * WINDOW as usize + offset) as u64))
                    .unwrap();
                file.write_all(&[u8::try_from(bank).unwrap(); 2]).unwrap();
            }
        }
        file.seek(SeekFrom::Start(0x100)).unwrap();
        file.write_all(b"SEGA MEGA DRIVE ").unwrap();
        fixture
    }
    fn image(&self) -> Image {
        Image::from_raw(std::fs::read(&self.0).unwrap().into_boxed_slice())
    }
}
impl Drop for WideFixture {
    fn drop(&mut self) {
        std::fs::remove_file(&self.0).unwrap();
    }
}

#[test] // single-source: crates/top-cart/src/mapper.rs §6; not hardware verified.
fn wide_ssf_banks_aperture_and_snapshot() {
    let fixture = WideFixture::new(128 * 1024 * 1024);
    let profile = board(Mapper::SsfWide8);
    let mut cart = Cartridge::new(fixture.image(), profile, *b"wide").unwrap();
    for slot in 0..8 {
        assert_eq!(value(&cart, slot * WINDOW), u16::try_from(slot).unwrap());
    }
    for bank in [0_u8, 7, 8, 31, 32, 63, 64, 127, 255] {
        for slot in 1..8 {
            let start = slot * WINDOW;
            byte(&mut cart, REG + 2 * slot + 1, bank);
            for addr in [start, start + WINDOW - 2] {
                assert_eq!(read(&cart, addr, Size::Word).data, u16::from(bank) * 0x101);
            }
            word(&mut cart, REG + 2 * slot, u16::from(bank));
            assert_eq!(value(&cart, start), u16::from(bank));
            byte(&mut cart, REG + 2 * slot, 1); // even byte does not select
            word(&mut cart, REG + 2 * slot, 0x100); // no truncated word index
            assert_eq!(value(&cart, start), u16::from(bank));
        }
        word(&mut cart, REG, u16::from(bank));
        assert_eq!(value(&cart, 0), 0);
    }
    assert_eq!(read(&cart, 0x40_0000, Size::Word), OPEN);
    let mut restored = restore_in_place(cart);
    for slot in 1..8 {
        assert_eq!(value(&restored, slot * WINDOW), 255);
        word(
            &mut restored,
            REG + 2 * slot,
            64 + u16::try_from(slot).unwrap(),
        );
    }
    let restored = restore_in_place(restored);
    for slot in 1..8 {
        assert_eq!(
            value(&restored, slot * WINDOW),
            64 + u16::try_from(slot).unwrap()
        );
    }
}

#[test] // single-source mapper; standard SRAM is intentionally composed independently.
fn wide_ssf_missing_banks_and_sram_survive_remaps() {
    let fixture = WideFixture::new(9 * WINDOW as usize);
    let profile = Board {
        save: save(
            RAM + 1,
            RAM + 3,
            Lane::Odd,
            2,
            SaveGate::Standard {
                protect_wired: true,
            },
            true,
        ),
        ..board(Mapper::SsfWide8)
    };
    let mut cart = Cartridge::new(fixture.image(), profile, *b"wide").unwrap();
    word(&mut cart, REG + 8, 8);
    for bank in [9, 64, 255, 256] {
        word(&mut cart, REG + 8, bank);
        assert_eq!(value(&cart, RAM), 8);
    }
    byte(&mut cart, REG + 9, 255);
    assert_eq!(value(&cart, RAM), 8);
    byte(&mut cart, REG + 1, 1);
    byte(&mut cart, RAM + 1, 0x5a);
    for bank in [0, 7, 8] {
        word(&mut cart, REG + 8, bank);
        assert_eq!(value(&cart, RAM + 1), 0x5a);
        assert_eq!(value(&cart, RAM), bank);
        byte(&mut cart, REG + 1, 3);
        byte(&mut cart, RAM + 1, 0xff);
        assert_eq!(value(&cart, RAM + 1), 0x5a);
        byte(&mut cart, REG + 1, 0);
        assert_eq!(value(&cart, RAM + 1), bank);
        byte(&mut cart, REG + 1, 1);
    }
    byte(&mut cart, REG + 1, 3);
    let mut restored = restore_cart(
        cart,
        Cartridge::new(fixture.image(), profile, *b"wide").unwrap(),
    );
    byte(&mut restored, RAM + 1, 0xee);
    assert_eq!(value(&restored, RAM + 1), 0x5a);
    assert_eq!(restored.export_save(), &[0x5a, 0]);
}

#[test] // single-source compatibility selection is owner policy, not hardware detection.
fn wide_ssf_selection_boundaries_and_known_boards() {
    const MIB: usize = 1024 * 1024;
    // Load the largest fixture once, then shrink it for each boundary.
    let fixture = WideFixture::new(128 * MIB + 1);
    let mut image = fixture.image();
    for (bytes, expected) in [
        (128 * MIB + 1, None),
        (128 * MIB, Some(Mapper::SsfWide8)),
        (32 * MIB + WINDOW as usize, Some(Mapper::SsfWide8)),
        (32 * MIB + 1, Some(Mapper::SsfWide8)),
        (32 * MIB, Some(Mapper::Ssf)),
    ] {
        let mut backing = image.into_bytes();
        backing.truncate(bytes);
        image = Image::from_raw(backing.into_boxed_slice());
        match (selected(&image), expected) {
            (Selection::Board(b), Some(mapper)) => {
                assert_eq!(b.mapper, mapper);
                if mapper == Mapper::SsfWide8 {
                    assert_eq!(
                        b.provenance,
                        Provenance::Unverified(Some(HeaderRule::WideSsfCompatibility))
                    );
                }
            }
            (Selection::NeedsProfile, None) => {
                for explicit in [None, Some(board(Mapper::SsfWide8))] {
                    assert_eq!(
                        Board::select_explained(&image, 1000, explicit, None),
                        Err(SelectionError::NeedsProfile(
                            ProfileReason::WideSsfCapacityExceeded
                        ))
                    );
                }
            }
            other => panic!("{bytes}: {other:?}"),
        }
        let explicit = board(Mapper::SsfWide8);
        assert_eq!(
            Board::select_explained(&image, 1000, Some(explicit), None).is_ok(),
            bytes <= 128 * MIB
        );
    }
    for (marker, mapper, len) in [
        (b"SEGA SSF2".as_slice(), Mapper::MegaSdSsf2, 8 * MIB),
        (b"SEGA MEGASD".as_slice(), Mapper::MegaSdWritable, 4 * MIB),
        (b"SEGA SSF".as_slice(), Mapper::Ssf, 32 * MIB),
    ] {
        let fixture = WideFixture::new(len);
        let mut bytes = std::fs::read(&fixture.0).unwrap();
        bytes[0x100..0x110].fill(b' ');
        bytes[0x100..0x100 + marker.len()].copy_from_slice(marker);
        let image = Image::from_raw(bytes.into_boxed_slice());
        assert!(matches!(selected(&image), Selection::Board(b) if b.mapper == mapper));
        if len <= 16 * MIB {
            assert_eq!(
                Board::select_explained(&image, 1000, Some(board(Mapper::EverDrivePro)), None)
                    .unwrap()
                    .mapper,
                Mapper::EverDrivePro
            );
        }
    }
}

#[test] // single-source compatibility fallback; known hardware markers keep priority.
fn wide_ssf_fallback_honors_ssf_and_known_board_markers() {
    use std::io::{Seek, SeekFrom, Write};
    let fixture = WideFixture::new(65 * WINDOW as usize);
    for (marker, expected) in [
        (b"SEGA SSF        ", Some(Mapper::SsfWide8)),
        (b"SEGA SSF2       ", None),
        (b"SEGA MEGASD     ", None),
    ] {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .open(&fixture.0)
            .unwrap();
        file.seek(SeekFrom::Start(0x100)).unwrap();
        file.write_all(marker).unwrap();
        let selected = Board::select_explained(&fixture.image(), 1000, None, None);
        if let Some(mapper) = expected {
            assert_eq!(selected.unwrap().mapper, mapper);
        } else {
            assert_eq!(
                selected,
                Err(SelectionError::NeedsProfile(ProfileReason::ExtendedMapper))
            );
        }
    }
}

fn restore_in_place(cart: Cartridge) -> Cartridge {
    let identity = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 0,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let mut synced = Synced::new(cart, NonZeroU64::MIN, &identity).unwrap();
    synced.set_cut(T);
    let mut scratch = Scratch::new(CartScalars::power_on());
    let mut state = vec![0; size_bound(&synced)];
    encode(&synced, Form::Positional, &mut state, &mut scratch).unwrap();
    synced.sys.reset();
    decode(&mut synced, Form::Positional, &state, &mut scratch).unwrap();
    synced.sys
}

#[test] // single-source zero-fill basis; guard omission is explicit project policy (§6).
fn wide_ssf_partial_banks_preserve_input_and_drive_zero_without_guard() {
    use std::io::{Read, Seek, SeekFrom, Write};
    const MIB: usize = 1024 * 1024;
    for len in [
        32 * MIB + 1,
        32 * MIB + 2,
        32 * MIB + 3,
        32 * MIB + WINDOW as usize - 1,
        128 * MIB - 1,
    ] {
        let fixture = WideFixture::new(len);
        let tail = len % WINDOW as usize;
        let count = len.div_ceil(WINDOW as usize);
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&fixture.0)
            .unwrap();
        file.seek(SeekFrom::Start((len - tail) as u64)).unwrap();
        file.write_all(&[0x91]).unwrap();
        file.seek(SeekFrom::Start((len - 1) as u64)).unwrap();
        file.write_all(&[0xa7]).unwrap();
        let image = fixture.image();
        let hash = top_state::xxh64(0, image.bytes());
        let selected = Board::select_explained(&image, 1000, None, None).unwrap();
        let mut cart = Cartridge::new(image, selected, *b"tail").unwrap();
        assert_eq!(cart.config().image_bytes(), len);
        word(&mut cart, REG + 2, u16::try_from(count - 1).unwrap());
        let base = WINDOW;
        assert_eq!(value(&cart, base), if tail == 1 { 0xa7 } else { 0x91 });
        assert_eq!(value(&cart, base + u32::try_from(tail - 1).unwrap()), 0xa7);
        // Every missing byte is driven zero, including any location at which
        // the reference would insert its execution guard or rounded-length padding.
        for offset in tail..WINDOW as usize {
            let addr = base + u32::try_from(offset).unwrap();
            assert_eq!(
                read(&cart, addr, Size::Byte),
                Driven {
                    data: 0,
                    mask: 0xff
                }
            );
        }
        let aligned_eof = base + u32::try_from(tail & !1).unwrap();
        assert_eq!(
            read(&cart, aligned_eof, Size::Word),
            Driven {
                data: if tail & 1 != 0 { 0xa700 } else { 0 },
                mask: 0xffff,
            }
        );
        if tail + 2 <= WINDOW as usize {
            let padding = (tail + 1) & !1;
            assert_eq!(
                read(&cart, base + u32::try_from(padding).unwrap(), Size::Word),
                Driven {
                    data: 0,
                    mask: 0xffff
                }
            );
        }
        // Target::sample is the direct cartridge consumer, with normal lane masks.
        assert_eq!(
            cart.sample(&req(base + WINDOW - 1, Size::Byte, CycleKind::Read, 0), T)
                .0,
            0
        );
        word(&mut cart, REG + 2, u16::try_from(count).unwrap());
        assert_eq!(value(&cart, base), if tail == 1 { 0xa7 } else { 0x91 });
        cart = restore_in_place(cart);
        assert_eq!(value(&cart, base + WINDOW - 1), 0);
        assert_eq!(cart.config().image_bytes(), len);
        // Hash/length belong to the unchanged input, never to padded backing.
        assert_eq!(file.metadata().unwrap().len(), len as u64);
        file.seek(SeekFrom::Start(0)).unwrap();
        let mut actual = top_state::Xxh64::new(0);
        let mut chunk = [0; 8192];
        loop {
            let n = file.read(&mut chunk).unwrap();
            if n == 0 {
                break;
            }
            top_state::Put::put(&mut actual, &chunk[..n]);
        }
        assert_eq!(actual.finish(), hash);
    }
}

#[derive(Default)]
struct ScalarBytes(Vec<u8>);
impl top_state::Put for ScalarBytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}
fn scalar_bytes(cart: &Cartridge) -> Vec<u8> {
    let mut scalars = CartScalars::power_on();
    cart.save_scalars(&mut scalars);
    let mut bytes = ScalarBytes::default();
    top_state::Pod::put(&scalars, &mut bytes);
    bytes.0
}

#[test] // single-source bounds; reset fallback and atomic refusal are project policy.
fn wide_ssf_small_reset_and_invalid_restores_are_bounded_and_atomic() {
    use top_state::{Pod, Slot, StateError};
    let identity = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 0,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    for len in [1, WINDOW as usize, WINDOW as usize + 1, 2 * WINDOW as usize] {
        let count = len.div_ceil(WINDOW as usize);
        let profile = Board {
            save: save(RAM + 1, RAM + 3, Lane::Odd, 2, STANDARD, true),
            ..board(Mapper::SsfWide8)
        };
        let mut cart = cart(&vec![0xa7; len], profile);
        for _ in 0..2 {
            let banks = scalar_bytes(&cart);
            for (slot, &bank) in banks[..8].iter().enumerate() {
                assert_eq!(usize::from(bank), if slot < count { slot } else { 0 });
            }
            cart.reset();
        }
        let mut machine = Synced::new(cart, NonZeroU64::MIN, &identity).unwrap();
        machine.set_cut(T);
        let mut scratch = Scratch::new(CartScalars::power_on());
        let mut state = vec![0; size_bound(&machine)];
        let original = scalar_bytes(&machine.sys);
        for (slot, bank) in [(1, u8::try_from(count).unwrap()), (7, 255), (0, 1)] {
            let mut altered = original.clone();
            altered[slot] = bank;
            let mut invalid = CartScalars::power_on();
            invalid.get(&mut altered.as_slice()).unwrap();
            assert_eq!(
                Cartridge::validate(&invalid, machine.sys.config()),
                Err(StateError::InvalidScalar)
            );
            machine.sys.load_scalars(&invalid); // Deliberately author an invalid state fixture.
            let mut checkpoint = Slot::new(&machine, CartScalars::power_on());
            top_state::save(&mut machine, &mut checkpoint).unwrap();
            encode(&machine, Form::Positional, &mut state, &mut scratch).unwrap();
            machine.sys.reset();
            machine.sys.import_save(&[0x55, 0xaa]).unwrap();
            let before = scalar_bytes(&machine.sys);
            assert_eq!(
                decode(&mut machine, Form::Positional, &state, &mut scratch),
                Err(StateError::InvalidScalar)
            );
            assert_eq!(scalar_bytes(&machine.sys), before);
            assert_eq!(
                top_state::load(&mut machine, &mut checkpoint),
                Err(StateError::InvalidScalar)
            );
            assert_eq!(scalar_bytes(&machine.sys), before);
            assert_eq!(machine.sys.export_save(), &[0x55, 0xaa]);
        }
    }
}

#[test] // single-source compatibility identity: original bytes and chosen profile stay bound.
fn wide_ssf_restore_rejects_wrong_image_and_profile_without_mutation() {
    let mut input = vec![0xa7; WINDOW as usize + 1];
    let make = |bytes: Vec<u8>, mapper| {
        let profile = board(mapper);
        let mut fingerprint = [0; 16];
        fingerprint[..8].copy_from_slice(&top_state::xxh64(0, &bytes).to_le_bytes());
        fingerprint[8..].copy_from_slice(&profile.fingerprint(0).to_le_bytes());
        let identity = MachineIdentity {
            fingerprint,
            behaviour_epoch: 0,
            tables: 0,
            continuations: &[],
            host_event_capacity: 0,
        };
        let mut machine = Synced::new(cart(&bytes, profile), NonZeroU64::MIN, &identity).unwrap();
        machine.set_cut(T);
        machine
    };
    let original = make(input.clone(), Mapper::SsfWide8);
    let mut scratch = Scratch::new(CartScalars::power_on());
    let mut state = vec![0; size_bound(&original)];
    encode(&original, Form::Positional, &mut state, &mut scratch).unwrap();
    let mut wrong_profile = make(input.clone(), Mapper::Ssf);
    input[0] ^= 0xff;
    let mut wrong_image = make(input, Mapper::SsfWide8);
    for target in [&mut wrong_profile, &mut wrong_image] {
        let before = scalar_bytes(&target.sys);
        assert!(decode(target, Form::Positional, &state, &mut scratch).is_err());
        assert_eq!(scalar_bytes(&target.sys), before);
    }
}

#[test] // single-source partial-bank ROM and independent standard SRAM composition.
fn wide_ssf_sram_tail_fallback_and_unverified_save_disabled_headers() {
    use std::io::{Seek, SeekFrom, Write};
    let fixture = WideFixture::new(32 * 1024 * 1024 + 1);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .open(&fixture.0)
        .unwrap();
    for marker in [*b"FL\0\0", *b"RA\0\0"] {
        file.seek(SeekFrom::Start(0x1b0)).unwrap();
        file.write_all(&marker).unwrap();
        let image = fixture.image();
        let profile = Board::select_explained(&image, 1000, None, None).unwrap();
        assert_eq!(
            profile.provenance,
            Provenance::Unverified(Some(HeaderRule::WideSsfCompatibility))
        );
        assert_eq!(profile.save, Save::None);
    }
    let profile = Board {
        save: save(
            RAM + 1,
            RAM + 3,
            Lane::Odd,
            2,
            SaveGate::Standard {
                protect_wired: true,
            },
            true,
        ),
        ..board(Mapper::SsfWide8)
    };
    let mut cart = Cartridge::new(fixture.image(), profile, *b"tail").unwrap();
    word(&mut cart, REG + 8, 64);
    byte(&mut cart, REG + 1, 1);
    byte(&mut cart, RAM + 1, 0x5a);
    for bank in [0, 64] {
        word(&mut cart, REG + 8, bank);
        assert_eq!(value(&cart, RAM + 1), 0x5a);
        byte(&mut cart, REG + 1, 3);
        byte(&mut cart, RAM + 1, 0xee);
        assert_eq!(value(&cart, RAM + 1), 0x5a);
        byte(&mut cart, REG + 1, 1);
    }
    assert_eq!(value(&cart, RAM), 0); // Last bank's single original byte.
    byte(&mut cart, REG + 1, 0);
    assert_eq!(
        read(&cart, RAM + 1, Size::Byte),
        Driven {
            data: 0,
            mask: 0xff
        }
    );
    assert_eq!(
        read(&cart, RAM + 2, Size::Word),
        Driven {
            data: 0,
            mask: 0xffff
        }
    );
    cart = restore_in_place(cart);
    byte(&mut cart, REG + 1, 1);
    assert_eq!(value(&cart, RAM + 1), 0x5a);
    assert_eq!(cart.export_save(), &[0x5a, 0]);
}
