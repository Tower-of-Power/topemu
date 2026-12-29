// SPDX-License-Identifier: MPL-2.0

use std::{num::NonZeroU64, vec};

use top_bus::{CycleKind, CycleReq, Device, Size};
use top_cart::{
    Board, CartError, CartScalars, Cartridge, Driven, Eeprom, Flash, FlashBank, Format, HeaderRule,
    Image, ImageError, Lane, LockOnMedia, Mapper, ParallelKind, ParallelSave, Part, Provenance,
    Save, SaveGate, SectorRegion, Selection, SlotPath, Wiring,
};
use top_state::{Form, MachineIdentity, Scratch, Stateful, Synced, decode, encode, size_bound};
use top_time::Time;

const T: Time = Time::md(0);
const WINDOW: u32 = 0x8_0000;
const RAM: u32 = 0x20_0000;
const REG: u32 = 0xa1_30f0;

fn board(mapper: Mapper) -> Board {
    Board {
        mapper,
        ..Board::linear(1000)
    }
}

fn cart(rom: &[u8], board: Board) -> Cartridge {
    Cartridge::new(Image::load(rom, Format::Raw).unwrap(), board, *b"test").unwrap()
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

fn write(cart: &mut Cartridge, addr: u32, size: Size, data: u16) {
    cart.apply(&req(addr, size, CycleKind::Write, data), T);
}

fn byte(cart: &mut Cartridge, addr: u32, data: u8) {
    write(cart, addr, Size::Byte, u16::from(data));
}

fn word(cart: &mut Cartridge, addr: u32, data: u16) {
    write(cart, addr, Size::Word, data);
}

fn read(cart: &Cartridge, addr: u32, size: Size) -> Driven {
    cart.read_driven(&req(addr, size, CycleKind::Read, 0), T)
}

fn read_word(cart: &mut Cartridge, addr: u32) -> u16 {
    let req = req(addr, Size::Word, CycleKind::Read, 0);
    let value = cart.read_driven(&req, T).data;
    cart.apply(&req, T);
    value
}

fn value(cart: &Cartridge, addr: u32) -> u16 {
    read(cart, addr, Size::Byte).data
}

fn xband_board() -> Board {
    Board {
        save: Save::Parallel(ParallelSave {
            start: RAM,
            end: RAM + 0xffff,
            bytes: 0x10000,
            lane: Lane::Both,
            gate: SaveGate::Always,
            kind: ParallelKind::Sram,
            retained: true,
            other_lane_rom: false,
        }),
        ..board(Mapper::Xband)
    }
}

// single-source (XBAND hardware backup utility): exact D2 address/strobe.
#[test]
fn xband_exchanges_rom_and_retained_sram_on_the_low_strobe() {
    let mut cart = cart(&vec![0xab; WINDOW as usize], xband_board());
    assert!(cart.linear_rom(0).is_none());
    assert!(cart.linear_rom(RAM).is_none());
    assert_eq!(read_word(&mut cart, 0), 0xabab);
    byte(&mut cart, RAM + 0xfffe, 0x12);
    byte(&mut cart, RAM + 0xffff, 0x34);
    byte(&mut cart, 0x3b_fe02, 4);
    assert_eq!(read_word(&mut cart, RAM + 0xfffe), 0x1234);
    word(&mut cart, 0x3b_fe02, 4);
    assert_eq!(read_word(&mut cart, 0xfffe), 0x1234);
    assert_eq!(read_word(&mut cart, RAM + WINDOW - 2), 0xabab);
    assert_eq!(read(&cart, 0x10000, Size::Word).mask, 0);
    assert!(cart.debug_port(0x3b_c1bd));
    assert_eq!(read(&cart, 0x3b_c1bc, Size::Word).mask, 0);
    word(&mut cart, 0xfffe, 0x5678);
    byte(&mut cart, 0x3b_fe03, 0);
    assert_eq!(read_word(&mut cart, RAM + 0xfffe), 0x5678);
    byte(&mut cart, 0x3b_fe03, 4);
    cart.reset();
    assert_eq!(read_word(&mut cart, 0xfffe), 0xabab);
    assert_eq!(&cart.export_save()[0xfffe..], &[0x56, 0x78]);
    assert_eq!(read_word(&mut cart, RAM + 0xfffe), 0x5678);
}

// single-source (`crates/top-cart/src/xband.rs`, behaviour note 10): reset header and selector writes.
#[test]
fn xband_pass_through_keeps_the_game_save_and_modem_sram_independent() {
    let game_board = Board {
        save: Save::Parallel(ParallelSave {
            start: RAM,
            end: RAM + 3,
            bytes: 4,
            lane: Lane::Both,
            gate: SaveGate::Standard {
                protect_wired: true,
            },
            kind: ParallelKind::Sram,
            retained: true,
            other_lane_rom: false,
        }),
        ..Board::linear(1000)
    };
    let mount = |offline| {
        Cartridge::new_xband(
            Image::from_raw(vec![0xab; WINDOW as usize].into_boxed_slice()),
            xband_board(),
            Image::from_raw(vec![0xcd; 0x40_0000].into_boxed_slice()),
            game_board,
            offline,
            *b"test",
        )
        .unwrap()
    };
    let mut standalone = cart(&vec![0xab; WINDOW as usize], xband_board());
    word(&mut standalone, RAM, 0x1234);
    assert_eq!(standalone.export_save().len(), 0x10000);

    let mut cart = mount(true);
    assert_eq!(cart.rom_run(0x100, 16), None, "two boards share the bus");
    assert_eq!(read_word(&mut cart, 0), 0xabab);
    assert_eq!(read_word(&mut cart, 8), 0xabab);
    assert_eq!(read_word(&mut cart, 0x100), 0xcdcd);
    assert_eq!(read_word(&mut cart, 0x200), 0xabab);
    word(&mut cart, RAM, 0x1234);
    word(&mut cart, 0x3b_fe02, 4);
    assert_eq!(read_word(&mut cart, 0), 0x1234);
    assert_eq!(read_word(&mut cart, RAM), 0xabab);
    byte(&mut cart, 0x3b_fe02, 0);
    assert_eq!(read_word(&mut cart, 0), 0x1234);
    byte(&mut cart, 0x3b_fe03, 0x10);
    assert_eq!(read_word(&mut cart, 0x100), 0xabab);
    byte(&mut cart, 0x3b_fe03, 0);
    assert_eq!(read_word(&mut cart, 0x200), 0xcdcd);
    assert_eq!(read_word(&mut cart, 0x39_fffe), 0xcdcd);
    assert_eq!(read_word(&mut cart, 0x3c_0000), 0xcdcd);
    for address in [0x3a_0000, 0x3b_c196, 0x3b_c1bc, 0x3b_fe02, 0x3b_fffe] {
        assert_eq!(read_word(&mut cart, address), 0xcdcd);
    }
    assert_eq!(read_word(&mut cart, RAM), 0xcdcd);
    byte(&mut cart, REG + 1, 1);
    word(&mut cart, RAM, 0x5678);
    assert_eq!(read_word(&mut cart, RAM), 0x5678);
    assert_eq!(&cart.export_save()[..2], &[0x12, 0x34]);
    assert_eq!(cart.export_save().len(), 0x10000);
    assert_eq!(
        cart.unit_save(SlotPath::THROUGH).unwrap(),
        &[0x56, 0x78, 0, 0]
    );
    byte(&mut cart, 0x3b_fe03, 4);
    assert_eq!(read_word(&mut cart, 0), 0x1234);
    assert_eq!(
        read(&cart, 0x3b_c1bd, Size::Byte),
        Driven { data: 8, mask: 8 }
    );
    assert_eq!(read(&cart, 0x3b_c1bc, Size::Byte).mask, 0);
    assert_eq!(
        read(&cart, 0x3b_c196, Size::Word),
        Driven {
            data: 0,
            mask: 0x80
        }
    );

    let mut strict = mount(false);
    assert_eq!(read(&strict, 0x3b_c1bd, Size::Byte).mask, 0);
    assert_eq!(read(&strict, 0x3b_c197, Size::Byte).mask, 0);
    strict
        .import_unit_save(
            SlotPath::THROUGH,
            cart.unit_save(SlotPath::THROUGH).unwrap(),
        )
        .unwrap();
    strict.import_save(standalone.export_save()).unwrap();
    assert_eq!(strict.export_save(), standalone.export_save());
    assert_eq!(
        strict.unit_save(SlotPath::THROUGH),
        cart.unit_save(SlotPath::THROUGH)
    );
    strict.reset();
    assert_eq!(read_word(&mut strict, RAM), 0x1234);
    byte(&mut strict, 0x3b_fe03, 0);
    byte(&mut strict, REG + 1, 1);
    assert_eq!(read_word(&mut strict, RAM), 0x5678);
}

#[test]
fn predicate_peeks_refuse_mapper_read_effects_and_controller_windows() {
    let pier = cart(&[0; 1024], board(Mapper::PierSolar { boot_offset: 0 }));
    for (address, refused) in [
        (0xffff, false),
        (0x10000, true),
        (0x1ffff, true),
        (0x20000, false),
    ] {
        assert_eq!(pier.debug_port(address), refused);
    }
    let jcart = cart(
        &[0; 1024],
        Board {
            jcart: true,
            ..Board::linear(1000)
        },
    );
    assert!(jcart.debug_port(0x38_0001));
    assert!(!jcart.debug_port(0x37_ffff));
}

#[test]
fn loader_probes_and_preserves_declared_fields() {
    let mut raw = vec![0; 0x400];
    raw[0x100..0x104].copy_from_slice(b"SEGA");
    raw[0x18e..0x190].copy_from_slice(&[0xbe, 0xef]);
    raw[0x200..0x204].copy_from_slice(&[0xff, 0xff, 0x12, 0x35]);
    let image = Image::load(&raw, Format::Auto).unwrap();
    assert_eq!(image.format(), Format::Raw);
    assert_eq!(image.header().unwrap().rom_range(), (0, 0));
    assert_eq!(image.header().unwrap().stored_checksum(), 0xbeef);
    assert_eq!(image.checksum(), 0x1234);
    assert_eq!(image.bytes(), raw);

    let mut swapped = raw.clone();
    for pair in swapped.chunks_exact_mut(2) {
        pair.swap(0, 1);
    }
    swapped.push(0xa5);
    raw.push(0xa5);
    assert_eq!(Image::load(&swapped, Format::Auto).unwrap().bytes(), raw);
    swapped.pop();
    raw.pop();
    for (payload, fmt) in [(&raw, Format::CopierRaw), (&swapped, Format::CopierSwapped)] {
        let mut headered = vec![0; 0x200];
        headered.extend(payload);
        let image = Image::load(&headered, Format::Auto).unwrap();
        assert_eq!(image.format(), fmt);
        assert_eq!(image.bytes(), raw);
        headered[0x100..0x104].copy_from_slice(b"SEGA");
        assert_eq!(
            Image::load(&headered, Format::Auto).unwrap().bytes(),
            headered
        );
    }
    assert_eq!(
        Image::load(&[0; 0x600], Format::Auto)
            .unwrap()
            .bytes()
            .len(),
        0x600
    );
    let small = b"ESAG";
    let image = Image::load(small, Format::Auto).unwrap();
    assert_eq!(
        (image.format(), image.bytes()),
        (Format::Swapped, b"SEGA".as_slice())
    );
    assert!(Image::load(&[], Format::Auto).unwrap().bytes().is_empty());
    assert_eq!(
        Image::load(&[0, 0, 0, 0, 0x12, 0x34, 0], Format::Mdx)
            .unwrap()
            .bytes(),
        &[0x52, 0x74]
    );
    assert!(Image::load(&[0; 4], Format::Mdx).is_err());
}

fn interleave(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for block in raw.chunks_exact(0x4000) {
        for lane in [1, 0] {
            out.extend(block.iter().skip(lane).step_by(2));
        }
    }
    out
}

fn smd(blocks: u8, more: bool, body: &[u8]) -> Vec<u8> {
    let mut file = vec![0; 0x200];
    file[..3].copy_from_slice(&[blocks, 3, if more { 0x40 } else { 0 }]);
    file[8..11].copy_from_slice(&[0xaa, 0xbb, 6]);
    file.extend(body);
    file
}

#[test]
fn smd_lanes_headers_and_part_chain() {
    let mut raw = vec![0xaa; 0x4000];
    raw[0x100..0x104].copy_from_slice(b"SEGA");
    raw[0x3ffe..].copy_from_slice(&[0x12, 0x34]);
    let mut other = vec![0xbb; 0x4000];
    other[..2].copy_from_slice(&[0x56, 0x78]);
    let mut combined = raw.clone();
    combined.extend(&other);
    let interleaved = interleave(&combined);
    let file = smd(2, false, &interleaved);
    for (bytes, fmt) in [(&file, Format::Smd), (&interleaved, Format::BareSmd)] {
        let image = Image::load(bytes, Format::Auto).unwrap();
        assert_eq!(image.format(), fmt);
        assert_eq!(image.bytes(), combined);
    }
    let mut nonstandard = file.clone();
    nonstandard[..0x200].fill(0);
    assert_eq!(
        Image::load(&nonstandard, Format::Auto).unwrap().bytes(),
        combined
    );
    let mut first = smd(1, true, &interleaved[..0x4000]);
    let last = smd(1, false, &interleaved[0x4000..]);
    assert_eq!(
        Image::split_smd(&[&first, &last]).unwrap().bytes(),
        combined
    );
    assert_eq!(
        Image::load(&first, Format::Auto).unwrap_err(),
        ImageError::PartChain
    );
    assert!(Image::split_smd(&[&last, &first]).is_err());
    assert!(Image::split_smd(&[&first, &nonstandard]).is_err());
    first[10] = 7;
    assert_eq!(
        Image::load(&first, Format::Auto).unwrap_err(),
        ImageError::Container
    );
    assert!(Image::load(&file[..file.len() - 1], Format::Auto).is_err());
    assert!(Image::load(&other, Format::BareSmd).is_ok());
}

#[test]
fn system_name_reads_the_payload_the_loader_decodes() {
    let mut raw = vec![0x11; 0x8000];
    raw[0x100..0x110].copy_from_slice(b"SEGA 32X        ");
    let swap = |bytes: &[u8]| -> Vec<u8> { bytes.chunks(2).flat_map(|p| [p[1], p[0]]).collect() };
    let copier = |body: &[u8]| -> Vec<u8> {
        let mut file = vec![0; 0x200];
        file.extend(body);
        file
    };
    let interleaved = interleave(&raw);
    for (file, format) in [
        (raw.clone(), Format::Raw),
        (swap(&raw), Format::Swapped),
        (copier(&raw), Format::CopierRaw),
        (copier(&swap(&raw)), Format::CopierSwapped),
        (smd(2, false, &interleaved), Format::Smd),
        (interleaved.clone(), Format::BareSmd),
    ] {
        let image = Image::load(&file, Format::Auto).unwrap();
        assert_eq!(image.format(), format);
        let decoded: [u8; 16] = image.header().unwrap().system().try_into().unwrap();
        let len = file.len() as u64;
        assert_eq!(Image::system_name(&file, len), Some(decoded), "{format:?}");
        // A scan reads only a prefix: the first SMD block is enough, and
        // the copier prefix is found from the file's length, whatever the
        // prefix's own length (reference 341: a 32 KiB prefix of a copier image).
        for prefix in [0x4200, 0x4400, 0x8000] {
            assert_eq!(
                Image::system_name(&file[..file.len().min(prefix)], len),
                Some(decoded),
                "{format:?} prefix {prefix:#x}"
            );
        }
    }
    assert_eq!(Image::system_name(&raw[..0x108], 0x8000), None);
}

fn declaration(start: u32, end: u32, flags: u8, kind: u8) -> Vec<u8> {
    let mut raw = vec![0; 0x200];
    raw[0x1b0..0x1b4].copy_from_slice(&[b'R', b'A', flags, kind]);
    raw[0x1b4..0x1b8].copy_from_slice(&start.to_be_bytes());
    raw[0x1b8..0x1bc].copy_from_slice(&end.to_be_bytes());
    raw
}

#[test]
fn false_headers_are_hints_and_explicit_identity_wins() {
    let from =
        |s, e, flags, kind| Image::load(&declaration(s, e, flags, kind), Format::Raw).unwrap();
    let no_device = from(0xff_0000, 0xff_ffff, 0xe0, 0x20);
    let Selection::Board(selected) = Board::select(&no_device, 1000, None, None) else {
        panic!()
    };
    assert_eq!(selected.save, Save::None);
    for (start, end) in [(0x80_0000, 0x80_ffff), (RAM, RAM - 1), (RAM, 0x22_0000)] {
        let fixed = from(start, end, 0xf8, 0x20)
            .header()
            .unwrap()
            .parallel_save()
            .unwrap();
        assert_eq!(
            (fixed.start, fixed.end, fixed.bytes, fixed.lane),
            (RAM + 1, RAM + 0xffff, 0x8000, Lane::Odd)
        );
    }
    let serial = from(RAM, RAM, 0xe8, 0x40);
    assert_eq!(
        Board::select(&serial, 1000, None, None),
        Selection::Board(Board {
            provenance: Provenance::SaveDisabled,
            ..board(Mapper::Linear)
        })
    );
    let known = Board {
        save: Save::Eeprom(Eeprom::new(Part::X24c01, Wiring::Sega, 0, 1000)),
        ..board(Mapper::Linear)
    };
    let misleading = from(RAM, RAM + 0xffff, 0xe0, 0x20);
    assert_eq!(
        Board::select(&misleading, 1000, None, Some(known)),
        Selection::Board(Board {
            provenance: Provenance::Revision,
            ..known
        })
    );
    assert_eq!(
        Board::select(&no_device, 1000, Some(known), Some(selected)),
        Selection::Board(Board {
            provenance: Provenance::Explicit,
            ..known
        })
    );

    for (marker, expected, rule) in [
        (
            b"SEGA SSF2".as_slice(),
            Mapper::MegaSdSsf2,
            HeaderRule::MegaSdSsf2,
        ),
        (
            b"SEGA MEGASD",
            Mapper::MegaSdWritable,
            HeaderRule::MegaSdWritable,
        ),
    ] {
        let mut raw = vec![b' '; 0x200];
        raw[0x100..0x100 + marker.len()].copy_from_slice(marker);
        assert_eq!(
            Board::select(&Image::load(&raw, Format::Raw).unwrap(), 1000, None, None),
            Selection::Board(Board {
                provenance: Provenance::HeaderDefault(rule),
                ..board(expected)
            })
        );
    }
    let mut wrong = declaration(RAM, RAM + 0xffff, 0xe0, 0x20);
    wrong[0x100..0x110].copy_from_slice(b"SEGA SSF        ");
    let wrong = Image::load(&wrong, Format::Raw).unwrap();
    let corrected = Board {
        mapper: Mapper::Ssf,
        save: Save::Parallel(wrong.header().unwrap().parallel_save().unwrap()),
        ..selected
    };
    assert_eq!(
        Board::select(&wrong, 1000, None, Some(corrected)),
        Selection::Board(Board {
            provenance: Provenance::Revision,
            ..corrected
        })
    );
}

#[test]
fn sf_selection_uses_type_and_product_together() {
    let mut raw = [b' '; 0x200];
    raw[0x120..0x126].copy_from_slice(b"SF-001");
    for (suffix, mapper) in [
        (b"001", Mapper::Sf001),
        (b"002", Mapper::Sf002),
        (b"004", Mapper::Sf004),
    ] {
        raw[0x180..0x182].copy_from_slice(b"GM");
        raw[0x188..0x18b].copy_from_slice(suffix);
        assert_eq!(
            Board::select(&Image::load(&raw, Format::Raw).unwrap(), 1000, None, None),
            Selection::Board(board(Mapper::Linear))
        );
        raw[0x180..0x182].copy_from_slice(b"SF");
        assert_eq!(
            Board::select(&Image::load(&raw, Format::Raw).unwrap(), 1000, None, None),
            Selection::Board(Board {
                provenance: Provenance::HeaderDefault(HeaderRule::SfProduct),
                ..board(mapper)
            })
        );
    }
}

#[test]
fn linear_holes_masks_and_unbounded_image() {
    let mut rom = vec![0; 0x200_0001];
    rom[0x200_0000] = 0x97;
    let image = Image::load(&rom, Format::Auto).unwrap();
    assert_eq!(image.bytes().len(), rom.len());
    assert_eq!(image.bytes().last(), Some(&0x97));
    assert!(matches!(Board::select(&image, 1000, None, None),
        Selection::Board(b) if b.mapper == Mapper::SsfWide8));
    let mut linear = cart(&[0xab, 0xcd, 0xef], board(Mapper::Linear));
    word(&mut linear, 0, 0x5544);
    assert_eq!(
        read(&linear, 0, Size::Word),
        Driven {
            data: 0xabcd,
            mask: 0xffff
        }
    );
    assert_eq!(
        read(&linear, 2, Size::Word),
        Driven {
            data: 0xef00,
            mask: 0xff00
        }
    );
    assert_eq!(read(&linear, 4, Size::Word).mask, 0);
    let mirror = cart(
        &[0xab, 0xcd],
        Board {
            rom_mask: 1,
            ..board(Mapper::Linear)
        },
    );
    assert_eq!(read(&mirror, 0x3f_fffe, Size::Word).data, 0xabcd);
}

#[test]
fn standard_ssf_all_selectors_and_reset() {
    let rom = tagged(64, WINDOW as usize);
    let mut cart = cart(&rom, board(Mapper::Ssf));
    for window in 0u8..8 {
        assert_eq!(value(&cart, u32::from(window) * WINDOW), u16::from(window));
    }
    for window in 1..8 {
        let port = REG + 2 * window;
        for bank in 0u8..=255 {
            byte(&mut cart, port + 1, bank);
            assert_eq!(value(&cart, window * WINDOW), u16::from(bank & 63));
        }
        byte(&mut cart, port, 2);
        assert_eq!(value(&cart, window * WINDOW), 63);
        word(&mut cart, port, 0xff04);
        assert_eq!(value(&cart, window * WINDOW), 4);
        assert_eq!(read(&cart, port, Size::Word).mask, 0);
    }
    word(&mut cart, REG, 63);
    assert_eq!(value(&cart, 0), 0);
    cart.reset();
    assert_eq!(value(&cart, 7 * WINDOW), 7);
}

fn parallel(start: u32, end: u32, lane: Lane, gate: SaveGate) -> Save {
    Save::Parallel(ParallelSave {
        start,
        end,
        lane,
        bytes: 4,
        gate,
        kind: ParallelKind::Sram,
        retained: true,
        other_lane_rom: false,
    })
}

#[test]
fn parallel_save_strobes_protect_mirrors_and_fram() {
    for (lane, first, last, driven, data) in [
        (Lane::Both, RAM, RAM + 31, 0xffff, 0x1234),
        (Lane::Even, RAM, RAM + 30, 0xff00, 0x1200),
        (Lane::Odd, RAM + 1, RAM + 31, 0xff, 0x34),
    ] {
        for wired in [false, true] {
            let Save::Parallel(mut save) = parallel(
                first,
                last,
                lane,
                SaveGate::Standard {
                    protect_wired: wired,
                },
            ) else {
                unreachable!()
            };
            if !wired {
                save.kind = ParallelKind::Fram;
            }
            let mut cart = cart(
                &tagged(8, WINDOW as usize),
                Board {
                    save: Save::Parallel(save),
                    ..board(Mapper::Ssf)
                },
            );
            for mode in [0, 2] {
                word(&mut cart, REG, mode);
                assert_eq!(read(&cart, RAM, Size::Word).data, 0x0404);
            }
            word(&mut cart, REG, 1);
            word(&mut cart, RAM + 8, 0x1234);
            assert_eq!(read(&cart, RAM, Size::Word), Driven { data, mask: driven });
            word(&mut cart, REG + 8, 6);
            word(&mut cart, REG, 3);
            word(&mut cart, RAM, 0);
            assert_eq!(
                read(&cart, RAM, Size::Word).data,
                if wired { data } else { 0 }
            );
            word(&mut cart, REG, 0);
            assert_eq!(value(&cart, RAM), 6);
            assert!(cart.import_save(&[1, 2]).is_err());
            cart.import_save(&[1, 2, 3, 4]).unwrap();
            cart.reset();
            assert_eq!(cart.export_save(), &[1, 2, 3, 4]);
            assert_eq!(value(&cart, RAM), 4);
        }
    }
}

#[test]
fn extended_ssf_modes_and_backup_windows() {
    let rom = tagged(32, WINDOW as usize);
    for (mapper, bank, offset, capacity) in [
        (Mapper::EverDriveX, 31, 0x4_0000, 0x4_0000),
        (Mapper::EverDriveV2, 28, 0, 0x8000),
        (Mapper::EverDrivePro, 31, 0, 0x8_0000),
    ] {
        let mut cart = cart(&rom, board(mapper));
        word(&mut cart, REG, 0x7003);
        assert_eq!(value(&cart, 0), 0);
        byte(&mut cart, REG + 1, 7);
        assert_eq!(
            value(&cart, 0),
            if mapper == Mapper::EverDrivePro { 7 } else { 0 }
        );
        word(&mut cart, REG, 0xf003);
        assert!(cart.everdrive_led());
        assert_eq!(cart.everdrive_x_32x_mode(), mapper != Mapper::EverDrivePro);
        assert_eq!(value(&cart, 0), 3);
        word(&mut cart, 0, 0x4567);
        assert_eq!(read(&cart, 0, Size::Word).data, 0x4567);
        word(&mut cart, REG + 8, bank);
        word(&mut cart, RAM + offset, 0x1357);
        word(&mut cart, RAM + offset + capacity - 2, 0x2468);
        assert_eq!(&cart.export_save()[..2], &[0x13, 0x57]);
        assert_eq!(&cart.export_save()[capacity as usize - 2..], &[0x24, 0x68]);
        word(&mut cart, REG, 0x8003);
        word(&mut cart, RAM + offset, 0);
        assert_eq!(read(&cart, RAM + offset, Size::Word).data, 0x1357);
        if mapper == Mapper::EverDrivePro {
            word(&mut cart, REG, 0x8803);
            assert!(cart.aperture_swapped());
            assert_eq!(read(&cart, 0, Size::Word).mask, 0);
            assert_eq!(read(&cart, 0x40_0000, Size::Word).data, 0x4567);
        }
        cart.reset();
        assert_eq!(value(&cart, WINDOW), 1);
        assert!(!cart.everdrive_led());
    }
}

#[test]
fn megasd_register_widths_and_special_window() {
    let rom = tagged(16, WINDOW as usize);
    let mut enhanced = cart(&rom, board(Mapper::MegaSdSsf2));
    byte(&mut enhanced, REG + 1, 10);
    assert_eq!(value(&enhanced, 0), 0);
    word(&mut enhanced, REG, 0xa000);
    byte(&mut enhanced, REG + 1, 10);
    assert_eq!(value(&enhanced, 0), 0);
    byte(&mut enhanced, REG, 0xa0);
    for n in 0..7 {
        byte(&mut enhanced, REG + 1 + n * 2, 0xf9);
        assert_eq!(value(&enhanced, n * WINDOW), 9);
    }
    word(&mut enhanced, REG, 0x00a0);
    assert_eq!(value(&enhanced, 0), 0);
    byte(&mut enhanced, REG + 15, 0x80);
    word(&mut enhanced, 7 * WINDOW, 0x1234);
    assert_eq!(read(&enhanced, 7 * WINDOW, Size::Word).data, 0x1234);
    assert_eq!(read(&enhanced, 7 * WINDOW + 0x4000, Size::Word).mask, 0);
    byte(&mut enhanced, REG + 15, 0x81);
    assert!(enhanced.megasd_pcm_selected());
    assert_eq!(read(&enhanced, 7 * WINDOW, Size::Word).mask, 0);
    enhanced.reset();
    assert_eq!(value(&enhanced, 7 * WINDOW), 7);
    let mut writable = cart(&rom[..0x40_0000], board(Mapper::MegaSdWritable));
    byte(&mut writable, REG + 15, 0x57);
    word(&mut writable, 0, 0x7654);
    byte(&mut writable, REG + 15, 0x56);
    word(&mut writable, 0, 0);
    assert_eq!(read(&writable, 0, Size::Word).data, 0x7654);
}

#[test]
fn lock_on_patch_top_and_forwarded_save() {
    // Pages 0x00-0x1f are the base chip and 0x20-0x23 the patch chip.
    let chips = tagged(0x24, 0x1_0000);
    for (top_pages, expected) in [(0x20, [0x80, 0x90]), (0x40, [0xa0, 0xb0]), (0, [0, 0])] {
        let media = LockOnMedia::new(Image::load(&chips, Format::Raw).unwrap(), None).unwrap();
        let unit = media.board(1000);
        let mut cart = if top_pages == 0 {
            Cartridge::new(media.into_image(), unit, *b"test").unwrap()
        } else {
            let top: Vec<u8> = tagged(top_pages, 0x1_0000)
                .iter()
                .map(|page| page + 0x80)
                .collect();
            let top_board = Board {
                save: parallel(
                    RAM + 1,
                    RAM + 31,
                    Lane::Odd,
                    SaveGate::Standard {
                        protect_wired: true,
                    },
                ),
                ..board(Mapper::Linear)
            };
            Cartridge::new_lock_on(
                media.into_image(),
                unit,
                Image::load(&top, Format::Raw).unwrap(),
                top_board,
                *b"test",
            )
            .unwrap()
        };
        let present = top_pages != 0;
        assert_eq!([RAM, 0x30_0000].map(|addr| value(&cart, addr)), expected);
        assert_eq!(
            read(&cart, RAM, Size::Byte).mask,
            if present { 255 } else { 0 }
        );
        assert!(cart.linear_rom(RAM - 2).is_some());
        assert!(cart.linear_rom(RAM).is_none());
        word(&mut cart, REG, 1);
        assert_eq!(
            cart.selects_save(&req(RAM, Size::Word, CycleKind::Write, 0)),
            present
        );
        word(&mut cart, RAM, 0x54);
        assert_eq!(value(&cart, RAM + 1), if present { 0x54 } else { 0 });
        assert_eq!(cart.unit_save(SlotPath::EDGE), None);
        assert_eq!(cart.unit_save(SlotPath::THROUGH).is_some(), present);
        for mirror in 0..4 {
            assert_eq!(value(&cart, 0x30_0000 + mirror * 0x4_0000), 0x20);
        }
        // The upper unit has the write-protect latch too.
        word(&mut cart, REG, 3);
        word(&mut cart, RAM, 0x55);
        assert_eq!(value(&cart, RAM + 1), if present { 0x54 } else { 0 });
        cart.reset();
        assert_eq!(value(&cart, 0), 0);
        assert_eq!([RAM, 0x30_0000].map(|addr| value(&cart, addr)), expected);
    }
}

#[test]
fn lock_on_without_its_patch_chip_leaves_that_window_open() {
    let base = tagged(0x20, 0x1_0000);
    let media = LockOnMedia::new(Image::load(&base, Format::Raw).unwrap(), None).unwrap();
    let unit = media.board(1000);
    let mut cart = Cartridge::new_lock_on(
        media.into_image(),
        unit,
        Image::load(&vec![0x5a; 0x20_0000], Format::Raw).unwrap(),
        board(Mapper::Linear),
        *b"test",
    )
    .unwrap();
    assert_eq!(value(&cart, 0x30_0000), 0x5a);
    word(&mut cart, REG, 1);
    assert_eq!(read(&cart, 0x30_0000, Size::Word).mask, 0);
    assert_eq!(value(&cart, 0x2f_ffff), 0x5a);
}

#[test]
fn lock_on_refuses_boards_that_need_the_console_slot() {
    let blank = |bytes| Image::load(&vec![0; bytes], Format::Raw).unwrap();
    let unit = LockOnMedia::new(blank(0x20_0000), None)
        .unwrap()
        .board(1000);
    let jcart = Board {
        jcart: true,
        ..board(Mapper::Linear)
    };
    for (unit, top_board) in [
        (unit, jcart),
        (unit, board(Mapper::Ssf)),
        (unit, unit),
        (board(Mapper::Linear), board(Mapper::Linear)),
    ] {
        assert_eq!(
            Cartridge::new_lock_on(blank(0x20_0000), unit, blank(0x400), top_board, *b"test").err(),
            Some(CartError::Board)
        );
    }
}

// The fused board keeps its identity bytes until ADR-0041 step 9 removes it.
#[test]
fn superseded_lock_on_board_keeps_its_identity_bytes() {
    struct Bytes(Vec<u8>);
    impl top_state::Put for Bytes {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }
    let identity = |mapper| {
        let mut bytes = Bytes(Vec::new());
        board(mapper).describe_identity(&mut bytes);
        bytes.0
    };
    let tail = [0, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0x03, 0xe8, 0, 0];
    let expected = |mapper: &[u8]| [&b"MDPCB\0\x01"[..], mapper, &tail].concat();
    assert_eq!(
        identity(Mapper::LockOn {
            top_present: true,
            top_mask: 0x3f_ffff,
        }),
        expected(&[9, 1, 0, 0x3f, 0xff, 0xff])
    );
    for patch in [false, true] {
        assert_eq!(
            identity(Mapper::LockOnUnit { patch }),
            expected(&[29, u8::from(patch)])
        );
    }
}

#[test]
fn realtec_two_reference_decoders() {
    // Reference-model only (G3 / P2).
    let rom = tagged(16, 0x1_0000);
    let mut pins = cart(&rom, board(Mapper::RealtecPins));
    for addr in [0, 0x2000, 0x3f_e000] {
        assert_eq!(value(&pins, addr), 7);
    }
    byte(&mut pins, 0x40_2000, 3);
    byte(&mut pins, 0x40_4000, 2);
    byte(&mut pins, 0x40_0001, 1);
    assert_eq!(value(&pins, 0), 7);
    byte(&mut pins, 0x40_0000, 1);
    for page in 0..64 {
        assert_eq!(value(&pins, page << 16), 4 + (page & 1) as u16);
    }
    byte(&mut pins, 0x40_4000, 0);
    assert_eq!(value(&pins, 0), 4);
    pins.reset();
    assert_eq!(value(&pins, 0), 7);

    let mut span = cart(&rom, board(Mapper::RealtecSpan));
    assert_eq!(value(&span, 0), 15);
    byte(&mut span, 0x40_4000, 3);
    byte(&mut span, 0x40_2000, 2);
    assert_eq!(value(&span, 0), 6);
    assert_eq!(value(&span, 0x3_0000), 9);
    assert_eq!(value(&span, 0x4_0000), 6);
    byte(&mut span, 0x40_0000, 2);
    assert_eq!(value(&span, 0), 15);
    span.reset();
    assert_eq!(value(&span, 0), 15);
}

#[test]
fn write_selected_multicarts() {
    // Reference-model only (G4 / P2).
    let rom = tagged(96, 0x1_0000);
    let mut base = cart(&rom, board(Mapper::MulticartBase));
    word(&mut base, 0xa1_303e, 0xffff);
    assert_eq!(value(&base, 0), 62);
    assert_eq!(value(&base, 0x10_0000), 78);
    assert_eq!(read(&base, 0x22_0000, Size::Byte).mask, 0);
    base.reset();
    assert_eq!(value(&base, 0), 0);

    let mut rotate = cart(&rom, board(Mapper::MulticartRotate));
    byte(&mut rotate, 0xa1_303e, 0xff);
    assert_eq!(value(&rotate, 0), 0);
    byte(&mut rotate, 0xa1_303f, 0);
    assert_eq!(value(&rotate, 0), 63);
    assert_eq!(value(&rotate, 0x1_0000), 0);
    byte(&mut rotate, 0xa1_3061, 0);
    assert_eq!(value(&rotate, 0), 63);
    rotate.reset();
    assert_eq!(value(&rotate, 0), 0);

    let mut golden = cart(&rom, board(Mapper::Golden250));
    word(&mut golden, 0x8_9000, 0x0041);
    assert_eq!(value(&golden, 0), 20);
    assert_eq!(value(&golden, 0xc_0000), 0);
    golden.reset();
    assert_eq!(value(&golden, 0), 0);

    let mut wd = cart(
        &rom,
        Board {
            save: parallel(RAM, 0x3f_ffff, Lane::Both, SaveGate::Mapper),
            ..board(Mapper::Wd1601)
        },
    );
    byte(&mut wd, 0xa1_3003, 0xff);
    assert_eq!(value(&wd, 0), 0);
    word(&mut wd, 0xa1_3002, 0xffff);
    assert_eq!(value(&wd, 0), 32);
    word(&mut wd, RAM, 0x9876);
    assert_eq!(read(&wd, RAM + 0x2000, Size::Word).data, 0x9876);
}

#[test]
fn read_selected_multicarts_effect_after_sampling() {
    // Reference-model only (G4).
    let rom = tagged(128, 0x1_0000);
    for (mapper, expected) in [(Mapper::Radica64, 5), (Mapper::Radica128, 4)] {
        let mut cart = cart(&rom, board(mapper));
        assert_eq!(read(&cart, 0xa1_300a, Size::Word).data, 0xffff);
        assert_eq!(value(&cart, 0), 0);
        assert_eq!(read_word(&mut cart, 0xa1_300a), 0xffff);
        assert_eq!(value(&cart, 0), expected);
        assert_eq!(value(&cart, 0x4_0000), expected);
        cart.reset();
        assert_eq!(value(&cart, 0), 0);
    }
    let mut many = cart(&rom, board(Mapper::Multicart1800 { menu: 3 }));
    for (line, expected) in [(2, 16), (4, 8), (16, 4), (32, 2)] {
        assert_eq!(read_word(&mut many, 0xa1_3000 + line), 3);
        assert_eq!(value(&many, 0), expected);
    }
}

// official (S29GL064N data sheet): commands, geometry and the CFI words. The
// accesses are the ones that the devkit's save library makes.
#[test]
fn flash_header_board_answers_the_devkit_library() {
    let mut rom = vec![0; 0x400];
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    rom[0x1b0..0x1bc].copy_from_slice(b"FL\0\x20\0\x3e\0\0\0\x3f\xff\xff");
    let image = Image::load(&rom, Format::Raw).unwrap();
    let flash = image.header().unwrap().flash_save().unwrap();
    let mut cart = cart(
        &rom,
        Board {
            save: Save::Flash(flash),
            ..board(Mapper::Linear)
        },
    );
    assert_eq!(cart.export_save(), vec![0xff; 0x2_0000]);

    word(&mut cart, 0xaa, 0x98);
    let cfi = |cart: &mut Cartridge, at: u32| read_word(cart, 2 * at) & 0xff;
    for (at, value) in [
        (0x10, 0x51),
        (0x11, 0x52),
        (0x12, 0x59),
        (0x13, 0x02),
        (0x15, 0x40),
        (0x27, 0x17),
        (0x2c, 0x02),
        (0x2d, 0x07),
        (0x2f, 0x20),
        (0x31, 0x7e),
        (0x34, 0x01),
        (0x40, 0x50),
        (0x4f, 0x02),
        (0x50, 0x01),
    ] {
        assert_eq!(cfi(&mut cart, at), value, "CFI word {at:#x}");
    }
    word(&mut cart, 0, 0xf0);

    let command = |cart: &mut Cartridge, value| {
        word(cart, 0xaaa, 0xaa);
        word(cart, 0x554, 0x55);
        word(cart, 0xaaa, value);
    };
    for at in [0x3e_0000, 0x3f_fffe] {
        command(&mut cart, 0xa0);
        word(&mut cart, at, 0x1234);
        assert_eq!(read_word(&mut cart, at), 0x1234);
    }
    assert_eq!(cart.export_save()[..2], [0x12, 0x34]);
    // An erase clears its own 64 KiB sector only.
    command(&mut cart, 0x80);
    word(&mut cart, 0xaaa, 0xaa);
    word(&mut cart, 0x554, 0x55);
    word(&mut cart, 0x3e_0000, 0x30);
    assert_eq!(read_word(&mut cart, 0x3e_0000), 0xffff);
    assert_eq!(read_word(&mut cart, 0x3f_fffe), 0x1234);
}

// hw-measured (RetroShock `2in1fdcs`): the reset line toggles the ROM enables.
#[test]
fn codemasters_pair_changes_rom_on_each_reset() {
    let pair = board(Mapper::Codemasters2In1 { split: WINDOW });
    let rom = tagged(3, WINDOW as usize);
    let mut cart = cart(&rom, pair);
    assert_eq!(value(&cart, 0), 0);
    assert_eq!(read(&cart, WINDOW, Size::Word).mask, 0);
    // No write reaches the selection.
    word(&mut cart, 0, 1);
    word(&mut cart, REG, 1);
    assert_eq!(value(&cart, 0), 0);
    cart.reset();
    assert_eq!(value(&cart, 0), 1);
    assert_eq!(value(&cart, 2 * WINDOW - 1), 2);
    assert_eq!(read(&cart, 2 * WINDOW, Size::Word).mask, 0);
    cart.reset();
    assert_eq!(value(&cart, 0), 0);

    let identity = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 0,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let make = |id| {
        let cart = Cartridge::new(Image::load(&rom, Format::Raw).unwrap(), pair, *b"test");
        Synced::new(cart.unwrap(), NonZeroU64::new(id).unwrap(), &identity).unwrap()
    };
    let mut original = make(1);
    let mut restored = make(2);
    original.sys.reset();
    let mut scratch = Scratch::new(CartScalars::power_on());
    let mut state = vec![0; size_bound(&original)];
    encode(&original, Form::Positional, &mut state, &mut scratch).unwrap();
    decode(&mut restored, Form::Positional, &state, &mut scratch).unwrap();
    assert_eq!(value(&restored.sys, 0), 1);

    // Both ROMs are needed, and the first is a whole part.
    for (split, bytes) in [(WINDOW, WINDOW), (0, WINDOW), (0x6_0000, 2 * WINDOW)] {
        let image = Image::load(&vec![0; bytes as usize], Format::Raw).unwrap();
        assert!(matches!(
            Cartridge::new(image, board(Mapper::Codemasters2In1 { split }), *b"test"),
            Err(CartError::Board)
        ));
    }
}

#[test]
fn sf_board_controls_and_reset() {
    // Reference-model only (G5 / P3).
    let rom = tagged(64, 0x1_0000);
    let mut sf1 = cart(
        &rom,
        Board {
            save: parallel(0x3c_0001, 0x3f_ffff, Lane::Odd, SaveGate::Mapper),
            ..board(Mapper::Sf001)
        },
    );
    byte(&mut sf1, 0x01_e01, 0x80);
    assert_eq!(value(&sf1, 0), 56);
    assert_eq!(value(&sf1, 0x4_0000), 4);
    byte(&mut sf1, 0x3c_0001, 0x43);
    assert_eq!(value(&sf1, 0x3c_0009), 0x43);
    byte(&mut sf1, 0xe00, 0x60);
    byte(&mut sf1, 0xe00, 0x80);
    assert_eq!(read(&sf1, 0, Size::Word).mask, 0);
    sf1.reset();
    assert_eq!(value(&sf1, 0), 0);
    assert_eq!(value(&sf1, 0x3c_0001), 60);

    let mut sf2 = cart(&rom, board(Mapper::Sf002));
    word(&mut sf2, 0xe00, 0x0080);
    assert_eq!(value(&sf2, RAM), 0);
    assert_eq!(value(&sf2, 0x3b_0000), 27);
    assert_eq!(value(&sf2, 0x3c_0000), 60);
    sf2.reset();
    assert_eq!(value(&sf2, RAM), 32);

    let mut sf4 = cart(
        &rom,
        Board {
            save: parallel(0x3c_0000, 0x3f_ffff, Lane::Both, SaveGate::Mapper),
            ..board(Mapper::Sf004)
        },
    );
    assert_eq!(value(&sf4, 0x4_0000), 0);
    byte(&mut sf4, 0xf00, 0x7f);
    assert_eq!(read_word(&mut sf4, 0xa1_3000), 0x70);
    assert_eq!(value(&sf4, 0x4_0000), 28);
    byte(&mut sf4, 0xe00, 0xc0);
    assert_eq!(value(&sf4, 0), 28);
    assert_eq!(value(&sf4, 0x4_0000), 0);
    word(&mut sf4, 0x3c_0000, 0x1234);
    byte(&mut sf4, 0xd00, 0x80);
    assert_eq!(read_word(&mut sf4, 0x3c_0000), 0);
    word(&mut sf4, 0x3c_0000, 0x5678);
    byte(&mut sf4, 0xe00, 0x40);
    byte(&mut sf4, 0xf00, 0);
    word(&mut sf4, 0x3c_0000, 0);
    assert_eq!(read_word(&mut sf4, 0x3c_0000), 0x5678);
    assert_eq!(read_word(&mut sf4, 0xa1_3000), 0x70);
    sf4.reset();
    assert_eq!(read_word(&mut sf4, 0xa1_3000), 0);
    assert_eq!(value(&sf4, 0x3c_0000), 60);
}

#[test]
fn jcart_shared_th_and_eeprom_drive() {
    // Reference-model only (L2 / I1).
    let mut cart = cart(
        &[],
        Board {
            jcart: true,
            save: Save::Eeprom(Eeprom::new(Part::At24c08, Wiring::Codemasters, 0, 1000)),
            ..board(Mapper::Linear)
        },
    );
    let port = 0x38_fffe;
    cart.jcart_pad(0, 0x0a, 0x1b);
    cart.jcart_pad(1, 0x2c, 0x3d);
    assert_eq!(
        read(&cart, port, Size::Word),
        Driven {
            data: 0x3ddb,
            mask: 0x7fff
        }
    );
    word(&mut cart, port, 0x0100);
    assert_eq!(value(&cart, port), 0x2c);
    assert_eq!(value(&cart, port + 1), 0x8a);
    byte(&mut cart, port, 1);
    assert!(cart.jcart_th());
    byte(&mut cart, port + 1, 0);
    assert!(!cart.jcart_th());
    word(&mut cart, 0x30_0000, 2);
    assert_eq!(value(&cart, port + 1), 0x0a);
}

struct I2c<'a> {
    cart: &'a mut Cartridge,
    wiring: Wiring,
    edge: u64,
}

impl I2c<'_> {
    fn set(&mut self, addr: u32, size: Size, value: u16) {
        self.edge += 1;
        self.cart.apply(
            &req(addr, size, CycleKind::Write, value),
            Time::md(self.edge),
        );
    }

    fn lines(&mut self, clock: bool, data: bool) {
        let clock = u16::from(clock);
        let data = u16::from(data);
        match self.wiring {
            Wiring::Sega => self.set(RAM + 1, Size::Byte, clock * 2 + data),
            Wiring::Ea => self.set(RAM + 1, Size::Byte, (clock << 6) | (data << 7)),
            Wiring::Acclaim16 => self.set(RAM, Size::Word, clock * 2 + data),
            Wiring::Acclaim32 => {
                if clock == 0 {
                    self.set(RAM, Size::Byte, clock);
                }
                self.set(RAM + 1, Size::Byte, data);
                if clock == 1 {
                    self.set(RAM, Size::Byte, clock);
                }
            }
            Wiring::Codemasters => self.set(0x30_0000, Size::Word, clock * 2 + data),
        }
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

    fn sample(&self) -> bool {
        value(
            self.cart,
            if self.wiring == Wiring::Codemasters {
                0x38_0001
            } else {
                RAM + 1
            },
        ) != 0
    }

    fn send(&mut self, data: u8) -> bool {
        for bit in (0..8).rev() {
            let data = data & (1 << bit) != 0;
            self.lines(false, data);
            self.lines(true, data);
        }
        self.lines(false, true);
        self.lines(true, true);
        let ack = !self.sample();
        self.lines(false, true);
        ack
    }

    fn receive(&mut self, ack: bool) -> u8 {
        let mut byte = 0;
        for _ in 0..8 {
            self.lines(true, true);
            byte = byte << 1 | u8::from(self.sample());
            self.lines(false, true);
        }
        self.lines(false, !ack);
        self.lines(true, !ack);
        self.lines(false, true);
        byte
    }
}

#[derive(Clone, Copy)]
struct EepromCase {
    part: Part,
    wiring: Wiring,
    control: u8,
    addr_bytes: &'static [u8],
    addr: usize,
    wrapped: usize,
}

const EEPROM_CASES: [EepromCase; 9] = [
    EepromCase {
        part: Part::X24c01,
        wiring: Wiring::Sega,
        control: 0x06,
        addr_bytes: &[],
        addr: 3,
        wrapped: 0,
    },
    EepromCase {
        part: Part::X24c01,
        wiring: Wiring::Ea,
        control: 0xfe,
        addr_bytes: &[],
        addr: 127,
        wrapped: 124,
    },
    EepromCase {
        part: Part::X24c02,
        wiring: Wiring::Acclaim16,
        control: 0xa8,
        addr_bytes: &[0xff],
        addr: 255,
        wrapped: 252,
    },
    EepromCase {
        part: Part::At24c01,
        wiring: Wiring::Acclaim32,
        control: 0xa8,
        addr_bytes: &[0xff],
        addr: 127,
        wrapped: 120,
    },
    EepromCase {
        part: Part::At24c02,
        wiring: Wiring::Acclaim32,
        control: 0xa8,
        addr_bytes: &[0x7f],
        addr: 127,
        wrapped: 120,
    },
    EepromCase {
        part: Part::At24c04,
        wiring: Wiring::Acclaim32,
        control: 0xaa,
        addr_bytes: &[0xff],
        addr: 511,
        wrapped: 496,
    },
    EepromCase {
        part: Part::At24c08,
        wiring: Wiring::Codemasters,
        control: 0xae,
        addr_bytes: &[0xff],
        addr: 1023,
        wrapped: 1008,
    },
    EepromCase {
        part: Part::At24c16,
        wiring: Wiring::Codemasters,
        control: 0xae,
        addr_bytes: &[0xff],
        addr: 2047,
        wrapped: 2032,
    },
    EepromCase {
        part: Part::C24c65,
        wiring: Wiring::Codemasters,
        control: 0xa8,
        addr_bytes: &[0x1f, 0xff],
        addr: 8191,
        wrapped: 0,
    },
];

#[test]
fn xband_game_eeprom_finishes_programming_while_deselected() {
    let wiring = Wiring::Acclaim16;
    let game_board = Board {
        save: Save::Eeprom(Eeprom::new(Part::X24c02, wiring, 0, 1000)),
        ..board(Mapper::Linear)
    };
    let mut cart = Cartridge::new_xband(
        Image::from_raw(vec![0xab; WINDOW as usize].into_boxed_slice()),
        xband_board(),
        Image::from_raw(vec![0xcd; 0x400].into_boxed_slice()),
        game_board,
        true,
        *b"test",
    )
    .unwrap();
    word(&mut cart, RAM, 0x1234);
    let mut i2c = I2c {
        cart: &mut cart,
        wiring,
        edge: 0,
    };
    i2c.set(0x3b_fe02, Size::Word, 0);
    i2c.start();
    assert!(i2c.send(0xa0));
    assert!(i2c.send(0x12));
    assert!(i2c.send(0x34));
    i2c.stop();
    i2c.set(0x3b_fe02, Size::Word, 4);

    let done = cart.next_output_change();
    assert_ne!(done.edge, u64::MAX);
    cart.advance_to(Time::md(done.edge - 1));
    assert_eq!(cart.unit_save(SlotPath::THROUGH).unwrap()[0x12], 0xff);
    cart.advance_to(done);
    assert_eq!(cart.unit_save(SlotPath::THROUGH).unwrap()[0x12], 0x34);
    assert_eq!(read_word(&mut cart, 0), 0x1234);
}

#[test]
fn i2c_protocol_for_every_address_width_and_wiring() {
    for case in EEPROM_CASES {
        let EepromCase {
            part,
            wiring,
            control,
            addr_bytes,
            addr,
            wrapped,
        } = case;
        let cfg = Eeprom::new(part, wiring, 4, 1000);
        let mut cart = cart(
            &[0b1010_0101],
            Board {
                save: Save::Eeprom(cfg),
                rom_mask: 0,
                ..board(Mapper::Linear)
            },
        );
        if wiring == Wiring::Acclaim32 {
            assert_eq!(read(&cart, RAM, Size::Word).data, 0xa5a5);
            word(&mut cart, RAM, 0);
        }
        let mut i2c = I2c {
            cart: &mut cart,
            wiring,
            edge: 0,
        };
        if part != Part::X24c01 {
            i2c.start();
            let wrong = if part == Part::At24c16 {
                0xb0
            } else {
                control ^ 8
            };
            assert!(!i2c.send(wrong));
            i2c.stop();
        }
        i2c.start();
        assert!(i2c.send(control), "{part:?} control");
        for &a in addr_bytes {
            assert!(i2c.send(a), "{part:?} address");
        }
        assert!(i2c.send(0x69));
        assert!(i2c.send(0x5a));
        i2c.stop();
        let ticks = u64::from(cfg.page_ticks);
        let stop_edge = i2c.edge - u64::from(wiring == Wiring::Acclaim32);
        let first_page = Time::md(stop_edge + ticks);
        assert_eq!(i2c.cart.next_output_change(), first_page);
        assert_eq!(i2c.cart.export_save()[addr], 0xff);
        i2c.start();
        assert!(!i2c.send(control), "{part:?} busy");
        i2c.stop();
        i2c.cart.advance_to(Time::md(first_page.edge - 1));
        assert_eq!(i2c.cart.export_save()[addr], 0xff);
        i2c.cart.advance_to(first_page);
        assert_eq!(i2c.cart.export_save()[addr], 0x69);
        i2c.edge = first_page.edge;
        if part == Part::C24c65 {
            assert_eq!(i2c.cart.export_save()[wrapped], 0xff);
            i2c.edge += ticks;
            assert_eq!(i2c.cart.next_output_change(), Time::md(i2c.edge));
            i2c.cart.advance_to(Time::md(i2c.edge));
        }
        assert_eq!(i2c.cart.export_save()[wrapped], 0x5a);
        i2c.start();
        if !addr_bytes.is_empty() {
            assert!(i2c.send(control));
            for &a in addr_bytes {
                assert!(i2c.send(a));
            }
            i2c.start();
        }
        assert!(i2c.send(control | 1), "{part:?} read");
        assert_eq!(i2c.receive(true), 0x69, "{part:?} first byte");
        let next = (addr + 1) % usize::from(part.capacity());
        assert_eq!(
            i2c.receive(false),
            i2c.cart.export_save()[next],
            "{part:?} sequential"
        );
        assert!(i2c.sample());
        i2c.stop();
        i2c.cart.reset();
        assert_eq!(i2c.cart.export_save()[addr], 0x69);
    }
}

static SECTORS: [SectorRegion; 1] = [SectorRegion {
    count: 128,
    bytes_per_sector: 0x1_0000,
}];
static QUERY: [(u32, u16); 3] = [(0x10, 0x51), (0x11, 0x52), (0x12, 0x59)];
static ID: [(u32, u16); 2] = [(0, 0x12), (1, 0x3456)];

#[test]
fn cfi_program_erase_query_id_and_last_bank() {
    // Synthetic part identity, with the reference instant completion.
    let flash = Flash {
        bytes: 0x80_0000,
        aperture: 0x40_0000,
        upper_rom: true,
        unlock: [0x555, 0x2aa],
        query_address: 0x55,
        autoselect: &ID,
        query: &QUERY,
        sectors: &SECTORS,
        save_start: 0x7f_0000,
        save_end: 0x7f_ffff,
        bank: Some(FlashBank {
            register: REG + 1,
            select: 0x42,
            window_start: 0x3f_0000,
        }),
    };
    let mut rom = vec![0xff; 0x40_0002];
    rom[0x40_0000..].copy_from_slice(&[0xf0, 0x80]);
    let mut cart = cart(
        &rom,
        Board {
            save: Save::Flash(flash),
            ..board(Mapper::Linear)
        },
    );
    assert_eq!(read_word(&mut cart, 0x40_0000), 0xf080);
    let unlock = |cart: &mut Cartridge| {
        word(cart, 0xaaa, 0xaa);
        word(cart, 0x554, 0x55);
    };
    let target = 0x3f_1234;
    word(&mut cart, REG, 0x42);
    for data in [0xa55a, 0x5678] {
        unlock(&mut cart);
        word(&mut cart, 0xaaa, 0xa0);
        word(&mut cart, target, data);
    }
    assert_eq!(read_word(&mut cart, target), 0x0458);
    assert_eq!(&cart.export_save()[0x1234..0x1236], &[0x04, 0x58]);
    word(&mut cart, REG, 0);
    assert_eq!(read_word(&mut cart, target), 0xffff);
    word(&mut cart, REG, 0x42);
    unlock(&mut cart);
    word(&mut cart, 0xaaa, 0x90);
    assert_eq!(read_word(&mut cart, 0), 0x12);
    assert_eq!(read_word(&mut cart, 2), 0x3456);
    word(&mut cart, 0, 0xf0);
    word(&mut cart, 0xaa, 0x98);
    for (addr, value) in QUERY {
        assert_eq!(read_word(&mut cart, addr * 2), value);
    }
    word(&mut cart, 0, 0xf0);
    unlock(&mut cart);
    word(&mut cart, 0xaaa, 0x80);
    unlock(&mut cart);
    word(&mut cart, target, 0x30);
    assert_eq!(read_word(&mut cart, target), 0xffff);
    assert_eq!(&cart.export_save()[0x1234..0x1236], &[0xff; 2]);
}

#[test]
fn pro_edio_register_table_and_md_plus_queue() {
    let mut cart = cart(
        &[0x12, 0x34],
        Board {
            md_plus: true,
            ..board(Mapper::EverDrivePro)
        },
    );
    assert_eq!(read_word(&mut cart, 0xa1_30d2), 0xc000);
    assert!(cart.peer_push(0x25));
    assert_eq!(read(&cart, 0xa1_30d1, Size::Byte).data, 0x25);
    assert_eq!(read_word(&mut cart, 0xa1_30d2), 0x4001);
    assert_eq!(read_word(&mut cart, 0xa1_30d0), 0x25);
    byte(&mut cart, 0xa1_30d0, 0x42);
    byte(&mut cart, 0xa1_30d1, 0x18);
    assert_eq!(cart.peer_pop(), Some(0x18));
    assert_eq!(cart.peer_pop(), None);
    for _ in 0..2048 {
        assert!(cart.peer_push(1));
    }
    assert!(!cart.peer_push(2));
    assert_eq!(read_word(&mut cart, 0xa1_30d2), 0x4000);
    for _ in 0..2048 {
        assert_eq!(read_word(&mut cart, 0xa1_30d0), 1);
    }
    assert_eq!(read_word(&mut cart, 0xa1_30d2), 0xc000);
    word(&mut cart, 0xa1_30d4, 7);
    assert_eq!(read_word(&mut cart, 0xa1_30d4), 0x55a6);
    cart.peer_game_mode(false);
    cart.peer_clear_busy(2);
    assert_eq!(read_word(&mut cart, 0xa1_30d4), 0x55ad);
    let timer = req(0xa1_30d6, Size::Word, CycleKind::Read, 0);
    assert_eq!(cart.read_driven(&timer, Time::md(65_538_000)).data, 2);
    for address_byte in [0, 0, 0, 0] {
        byte(&mut cart, 0xa1_30db, address_byte);
    }
    assert_eq!(read_word(&mut cart, 0xa1_30d8), 0x12);
    assert_eq!(read_word(&mut cart, 0xa1_30d8), 0x34);
    for address_byte in [0, 0, 8, 0x81] {
        byte(&mut cart, 0xa1_30db, address_byte);
    }
    byte(&mut cart, 0xa1_30d9, 0x9a);
    assert_eq!(cart.export_save()[0], 0x9a);
    word(&mut cart, 0xa1_30dc, 0);
    assert!(cart.take_menu_strobe());
    assert!(!cart.take_menu_strobe());
    byte(&mut cart, 0xa1_30de, 0x12);
    byte(&mut cart, 0xa1_30df, 0x34);
    assert_eq!(read_word(&mut cart, 0xa1_30de), 0x1234);

    word(&mut cart, 0x3_f7fa, 0xcd54);
    assert_eq!(read_word(&mut cart, 0x3_f7f6), 0x5241);
    assert_eq!(read_word(&mut cart, 0x3_f7f8), 0x5445);
    word(&mut cart, 0x3_f800, 0x3141);
    assert_eq!(&cart.md_plus_buffer().unwrap()[..2], &[0x31, 0x41]);
    for command in 1..=3 {
        word(&mut cart, 0x3_f7fe, command);
    }
    assert_eq!(read_word(&mut cart, 0x3_f7fe), 0xffff);
    assert_eq!(cart.md_plus_command(), Some(1));
    cart.md_plus_ack(0x6789);
    assert_eq!(read_word(&mut cart, 0x3_f7fc), 0x6789);
    assert_eq!(cart.md_plus_command(), Some(3));
    cart.md_plus_ack(0);
    assert_eq!(read_word(&mut cart, 0x3_f7fe), 0);
    cart.reset();
    assert_eq!(read(&cart, 0x3_f7f6, Size::Word).mask, 0);
}

#[test]
fn xseries_math_spi_and_usb_registers() {
    let mut cart = cart(
        &[],
        Board {
            x_math: true,
            ..board(Mapper::EverDriveX)
        },
    );
    word(&mut cart, 0xa1_30d0, 1);
    word(&mut cart, 0xa1_30d2, 2);
    word(&mut cart, 0xa1_30d4, 0);
    word(&mut cart, 0xa1_30d6, 3);
    assert_eq!(read_word(&mut cart, 0xa1_30d0), 3);
    assert_eq!(read_word(&mut cart, 0xa1_30d2), 6);
    word(&mut cart, 0xa1_30d8, 0);
    word(&mut cart, 0xa1_30da, 3);
    assert_eq!(read_word(&mut cart, 0xa1_30d0), 1);
    assert_eq!(read_word(&mut cart, 0xa1_30d2), 2);
    assert!(cart.peer_push(0x47));
    assert_eq!(read_word(&mut cart, 0xa1_30e4), 7);
    assert_eq!(read_word(&mut cart, 0xa1_30e2), 0x47);
    word(&mut cart, 0xa1_30e2, 0x76);
    assert_eq!(cart.peer_pop(), Some(0x76));
    word(&mut cart, 0xa1_30e0, 0xabcd);
    assert_eq!(cart.pending_spi(), Some((0xcd, 0)));
    assert_eq!(read_word(&mut cart, 0xa1_30e4), 2);
    cart.peer_spi_complete(0xdeaf, false);
    assert_eq!(read_word(&mut cart, 0xa1_30e0), 0xaf);
    word(&mut cart, 0xa1_30e6, 7);
    word(&mut cart, 0xa1_30e0, 0xabcd);
    assert_eq!(cart.pending_spi(), Some((0xabcd, 7)));
    cart.peer_spi_complete(0x4916, true);
    assert_eq!(read_word(&mut cart, 0xa1_30e4), 0x4003);
    assert_eq!(read_word(&mut cart, 0xa1_30e0), 0x4916);
    assert_eq!(cart.pending_spi(), Some((0xffff, 7)));
}

#[test]
fn fuzz_random_images_and_bus_beats_round_trip() {
    let mut seed = 0xb423_a157u32;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    };
    let identity = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 0,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    for mapper in [
        Mapper::Linear,
        Mapper::Ssf,
        Mapper::EverDrivePro,
        Mapper::MegaSdSsf2,
        Mapper::RealtecPins,
        Mapper::Sf004,
        Mapper::Radica128,
        Mapper::LockOn {
            top_present: false,
            top_mask: 0,
        },
    ] {
        for format in [
            Format::Auto,
            Format::Raw,
            Format::CopierRaw,
            Format::Swapped,
            Format::Smd,
            Format::BareSmd,
            Format::Mdx,
        ] {
            let mut bytes = vec![0; (next() & 0x1fff) as usize];
            for b in &mut bytes {
                *b = next().to_le_bytes()[0];
            }
            let Ok(image) = Image::load(&bytes, format) else {
                continue;
            };
            let board = Board {
                save: Save::Eeprom(Eeprom::new(Part::At24c08, Wiring::Codemasters, 0, 1000)),
                ..board(mapper)
            };
            let make = |id| {
                Synced::new(
                    Cartridge::new(
                        Image::load(image.bytes(), Format::Raw).unwrap(),
                        board,
                        *b"test",
                    )
                    .unwrap(),
                    NonZeroU64::new(id).unwrap(),
                    &identity,
                )
                .unwrap()
            };
            let mut original = make(1);
            let mut restored = make(2);
            let mut scratch = Scratch::new(CartScalars::power_on());
            let mut scalars = CartScalars::power_on();
            let mut first = vec![0; size_bound(&original)];
            let mut second = first.clone();
            for edge in 1..900 {
                let time = Time::md(edge * 43);
                let beat = random_beat(&mut next);
                apply_beat(&mut original, &beat, time);
                original.sys.save_scalars(&mut scalars);
                Cartridge::validate(&scalars, original.sys.config()).unwrap();
                if edge % 300 == 0 {
                    encode(&original, Form::Positional, &mut first, &mut scratch).unwrap();
                    decode(&mut restored, Form::Positional, &first, &mut scratch).unwrap();
                    assert_eq!(
                        apply_beat(&mut original, &beat, time),
                        apply_beat(&mut restored, &beat, time)
                    );
                    encode(&original, Form::Positional, &mut first, &mut scratch).unwrap();
                    encode(&restored, Form::Positional, &mut second, &mut scratch).unwrap();
                    assert_eq!(first, second);
                    assert_eq!(original.sys.export_save(), restored.sys.export_save());
                }
            }
        }
    }
}

fn random_beat(next: &mut impl FnMut() -> u32) -> CycleReq {
    let random = next();
    let addr = match random & 7 {
        0 => 0xa1_3000 | (next() & 255),
        1 => 0x30_0000 | (next() & 0x7_ffff),
        2 => 0x38_0000 | (next() & 0x7_ffff),
        3 => next() & 0xffff,
        4 => 0x40_0000 | ((next() & 3) << 13),
        _ => next(),
    };
    let size = match (random >> 5) % 3 {
        0 => Size::Byte,
        1 => Size::Word,
        _ => Size::Long,
    };
    let data = u16::try_from(next() & 0x7fff).unwrap();
    req(
        addr,
        size,
        if random & 0x100 == 0 {
            CycleKind::Read
        } else {
            CycleKind::Write
        },
        data,
    )
}

fn apply_beat(machine: &mut Synced<Cartridge>, req: &CycleReq, time: Time) -> Driven {
    machine.sys.advance_to(time);
    let read = machine.sys.read_driven(req, time);
    machine.sys.apply(req, time);
    machine.set_cut(time);
    read
}

// Gate array §8, single-source for the ID mirror and compatibility
// choices for initial protection and the undriven lane (U-0223).
#[test]
fn mega_cd_backup_sizes_lanes_mirrors_and_persistence() {
    use top_cart::CdBackupSize;
    for invalid in [0, 4, 12, 513, 1024] {
        assert!(CdBackupSize::from_kib(invalid).is_none());
    }
    for (id, kib) in (0u16..).zip([8, 16, 32, 64, 128, 256, 512]) {
        let size = CdBackupSize::from_kib(kib).unwrap();
        let pcb = board(Mapper::CdBackup(size));
        let mut unit = cart(&[], pcb);
        let len = usize::from(kib) * 1024;
        assert_eq!(unit.export_save(), vec![0; len]);
        assert!(!unit.acknowledges(0xc0_0022));
        for addr in [0x40_0000, 0x5f_fffe] {
            assert_eq!(
                read(&unit, addr, Size::Word),
                Driven {
                    data: id,
                    mask: 0xff
                }
            );
            assert_eq!(read(&unit, addr, Size::Byte).mask, 0);
            assert_eq!(value(&unit, addr + 1), id);
        }
        byte(&mut unit, 0x70_0000, 1);
        byte(&mut unit, 0x60_0001, 0x55);
        assert_eq!(value(&unit, 0x60_0001), 0);
        word(&mut unit, 0x70_0000, 0xff03);
        assert_eq!(value(&unit, 0x7f_ffff), 1);
        word(&mut unit, 0x60_0000, 0x1234);
        byte(&mut unit, 0x60_0000, 0x88);
        byte(&mut unit, 0x6f_ffff, 0x56);
        let span = u32::from(kib) * 2048;
        assert_eq!(value(&unit, 0x70_0001 - span), 0x34);
        assert_eq!(value(&unit, 0x60_0000 + span - 1), 0x56);
        assert_eq!(read(&unit, 0x60_0000, Size::Word).mask, 0xff);
        byte(&mut unit, 0x7f_ffff, 2);
        byte(&mut unit, 0x60_0001, 0x77);
        assert_eq!(value(&unit, 0x70_0001), 0);
        unit.reset();
        let mut fresh = cart(&[], pcb);
        fresh.import_save(unit.export_save()).unwrap();
        assert_eq!(fresh.import_save(&[0]), Err(CartError::SaveLength));
        let mut expected = vec![0; len];
        expected[0] = 0x34;
        expected[len - 1] = 0x56;
        assert_eq!(fresh.export_save(), expected);
    }
}

#[test]
fn pro_cd_ram_ids_mirrors_protect_and_acknowledge() {
    for (mapper, id, len) in [
        (Mapper::EverDriveCdRam128, 0x0404, 0x2_0000),
        (Mapper::EverDriveCdRam256, 0x0505, 0x4_0000),
    ] {
        let mut cart = cart(&[], board(mapper));
        assert!(cart.acknowledges(0xc0_0022));
        assert!(!cart.acknowledges(0xc0_0024));
        assert_eq!(read_word(&mut cart, 0x40_0000), id);
        assert_eq!(read_word(&mut cart, 0x4f_fffe), id);
        assert_eq!(read(&cart, 0x50_0000, Size::Word).mask, 0);
        assert_eq!(cart.export_save().len(), len as usize);
        byte(&mut cart, 0x70_0000, 1);
        word(&mut cart, 0x60_0000, 0xff1a);
        assert_eq!(read_word(&mut cart, 0x60_0000), 0);
        word(&mut cart, 0x70_0000, 1);
        word(&mut cart, 0x60_0000, 0xff26);
        assert_eq!(read_word(&mut cart, 0x60_0000 + 2 * len), 0x26);
        cart.reset();
        byte(&mut cart, 0x60_0001, 0);
        assert_eq!(read_word(&mut cart, 0x60_0000), 0x26);
    }
}

#[test]
fn cfi_patch_persists_changes_outside_the_save_span_and_rejects_invalid_bytes() {
    let flash = Flash {
        bytes: 0x80_0000,
        aperture: 0x40_0000,
        upper_rom: false,
        unlock: [0x555, 0x2aa],
        query_address: 0x55,
        autoselect: &ID,
        query: &QUERY,
        sectors: &SECTORS,
        save_start: 0x3f_0000,
        save_end: 0x3f_ffff,
        bank: None,
    };
    let board = Board {
        save: Save::Flash(flash),
        ..board(Mapper::Linear)
    };
    let programmed = cart(&tagged(1, WINDOW as usize), board);
    assert_eq!(read(&programmed, 0, Size::Word).mask, 0xffff);
    assert_eq!(programmed.rom_run(0, 16), None, "flash is not plain ROM");
    let mut original = cart(&[], board);
    let mut restored = cart(&[], board);
    assert_eq!(read(&original, 0x40_0000, Size::Word).mask, 0);
    word(&mut original, 0xaaa, 0xaa);
    word(&mut original, 0x554, 0x55);
    word(&mut original, 0xaaa, 0xa0);
    word(&mut original, 0x200, 0x1234);
    let mut patch = original.export_flash_patch().unwrap();
    assert_eq!(patch.len(), 0x80_4000);
    assert!(original.export_save().iter().all(|&b| b == 0xff));
    restored.import_flash_patch(&patch).unwrap();
    assert_eq!(read_word(&mut restored, 0x200), 0x1234);
    *patch.last_mut().unwrap() = 1;
    assert!(restored.import_flash_patch(&patch).is_err());
    assert_eq!(read_word(&mut restored, 0x200), 0x1234);
}

/// KM28C16 on the odd lane: 1000 ticks per ms, so the load window is 100 ticks
/// and the write cycle 2000.
fn parallel_eeprom_board() -> Board {
    Board {
        save: Save::Parallel(ParallelSave {
            start: RAM + 1,
            end: RAM + 0xfff,
            bytes: 2048,
            lane: Lane::Odd,
            gate: SaveGate::Always,
            kind: ParallelKind::ParallelEeprom,
            retained: true,
            other_lane_rom: true,
        }),
        ..board(Mapper::Linear)
    }
}

fn byte_at(cart: &mut Cartridge, addr: u32, data: u8, edge: u64) {
    cart.apply(
        &req(addr, Size::Byte, CycleKind::Write, u16::from(data)),
        Time::md(edge),
    );
}

// official (KM28C16 data sheet, page write and DATA polling).
#[test]
fn parallel_eeprom_programs_one_page_after_the_write_cycle() {
    let mut cart = cart(&tagged(1, WINDOW as usize), parallel_eeprom_board());
    // No `$A130F1` write: the board has no latch for it.
    assert_eq!(
        read(&cart, RAM + 1, Size::Byte),
        Driven {
            data: 0xff,
            mask: 0xff
        }
    );
    // Any order within a page; a byte loaded twice keeps the later value.
    byte_at(&mut cart, RAM + 0x47, 0x11, 0);
    byte_at(&mut cart, RAM + 0x41, 0x92, 100);
    byte_at(&mut cart, RAM + 0x47, 0x13, 200);
    assert_eq!(cart.next_output_change(), Time::md(2200));
    // Seven pins float at every address while D7 reads inverted.
    for addr in [RAM + 0x47, RAM + 1, RAM + 0xfff] {
        assert_eq!(
            read(&cart, addr, Size::Byte),
            Driven {
                data: 0x80,
                mask: 0x80
            }
        );
    }
    byte_at(&mut cart, RAM + 0x43, 0xe5, 300);
    assert_eq!(
        read(&cart, RAM + 1, Size::Byte),
        Driven {
            data: 0,
            mask: 0x80
        }
    );
    // The page closed 100 ticks after the last byte.
    byte_at(&mut cart, RAM + 0x45, 0x77, 401);
    assert_eq!(cart.next_output_change(), Time::md(2300));
    cart.advance_to(Time::md(2299));
    assert_eq!(cart.export_save()[0x20], 0xff);
    cart.advance_to(Time::md(2300));
    assert_eq!(&cart.export_save()[0x20..0x24], &[0x92, 0xe5, 0xff, 0x13]);
    assert_eq!(cart.next_output_change(), Time::md(u64::MAX));
    assert_eq!(value(&cart, RAM + 0x41), 0x92);
    // A write at the end of a cycle starts the next one.
    byte_at(&mut cart, RAM + 0xfff, 0x5a, 3000);
    byte_at(&mut cart, RAM + 1, 0xa5, 5000);
    assert_eq!(cart.export_save()[0x7ff], 0x5a);
    assert_eq!(cart.next_output_change(), Time::md(7000));
}

#[test]
fn parallel_eeprom_takes_the_page_of_the_last_byte_and_only_its_lane() {
    let mut cart = cart(&tagged(1, WINDOW as usize), parallel_eeprom_board());
    byte_at(&mut cart, RAM + 3, 0x21, 0);
    byte_at(&mut cart, RAM + 0x40, 0x99, 10); // Even lane: no strobe.
    assert_eq!(cart.next_output_change(), Time::md(2000));
    byte_at(&mut cart, RAM + 0x81, 0x22, 20);
    cart.advance_to(Time::md(2020));
    assert_eq!(&cart.export_save()[..2], &[0xff, 0xff]);
    assert_eq!(&cart.export_save()[0x40..0x42], &[0x22, 0x21]);
    let saved = cart.export_save().to_vec();
    cart.import_save(&saved).unwrap();
    assert_eq!(cart.export_save(), saved);
}

#[test]
fn parallel_eeprom_write_survives_reset_and_a_snapshot() {
    let identity = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 0,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let make = |id| {
        let cart = cart(&[], parallel_eeprom_board());
        Synced::new(cart, NonZeroU64::new(id).unwrap(), &identity).unwrap()
    };
    let mut original = make(1);
    let mut restored = make(2);
    byte_at(&mut original.sys, RAM + 0x21, 0x4b, 0);
    byte_at(&mut original.sys, RAM + 0x3f, 0x00, 50);
    original.set_cut(Time::md(60));
    let mut scratch = Scratch::new(CartScalars::power_on());
    let mut state = vec![0; size_bound(&original)];
    encode(&original, Form::Positional, &mut state, &mut scratch).unwrap();
    decode(&mut restored, Form::Positional, &state, &mut scratch).unwrap();
    restored.sys.reset();
    let done = restored.sys.next_output_change();
    assert_eq!(done, Time::md(2050));
    assert_eq!(value(&restored.sys, RAM + 1), 0x80);
    restored.sys.advance_to(Time::md(done.edge - 1));
    assert_eq!(restored.sys.export_save()[0x10], 0xff);
    restored.sys.advance_to(done);
    original.sys.advance_to(done);
    assert_eq!(restored.sys.export_save()[0x10], 0x4b);
    assert_eq!(restored.sys.export_save()[0x1f], 0);
    assert_eq!(restored.sys.export_save(), original.sys.export_save());
}

#[test]
fn parallel_eeprom_refuses_boards_outside_its_part() {
    let good = parallel_eeprom_board();
    let Save::Parallel(save) = good.save else {
        unreachable!()
    };
    let refused = |board| {
        let image = Image::load(&[0; 0x200], Format::Raw).unwrap();
        matches!(
            Cartridge::new(image, board, *b"test"),
            Err(CartError::Board)
        )
    };
    assert!(!refused(good));
    let ssf = Board {
        mapper: Mapper::Ssf,
        ..good
    };
    assert!(refused(ssf));
    for changed in [
        ParallelSave {
            bytes: 4096,
            end: RAM + 0x1fff,
            ..save
        },
        ParallelSave {
            retained: false,
            ..save
        },
        ParallelSave {
            lane: Lane::Both,
            start: RAM,
            ..save
        },
    ] {
        assert!(refused(Board {
            save: Save::Parallel(changed),
            ..good
        }));
    }
}

fn eeprom_programming_snapshot() -> (Synced<Cartridge>, Synced<Cartridge>, Time) {
    let board = Board {
        save: Save::Eeprom(Eeprom::new(Part::X24c01, Wiring::Sega, 0, 1000)),
        ..board(Mapper::Linear)
    };
    let identity = MachineIdentity {
        fingerprint: [0; 16],
        behaviour_epoch: 0,
        tables: 0,
        continuations: &[],
        host_event_capacity: 0,
    };
    let make = |id| Synced::new(cart(&[], board), NonZeroU64::new(id).unwrap(), &identity).unwrap();
    let mut original = make(1);
    let mut restored = make(2);
    let mut i2c = I2c {
        cart: &mut original.sys,
        wiring: Wiring::Sega,
        edge: 0,
    };
    i2c.start();
    assert!(i2c.send(0x18));
    assert!(i2c.send(0x4b));
    i2c.stop();
    let cut = Time::md(i2c.edge + 1);
    original.set_cut(cut);
    let mut scratch = Scratch::new(CartScalars::power_on());
    let mut state = vec![0; size_bound(&original)];
    encode(&original, Form::Positional, &mut state, &mut scratch).unwrap();
    decode(&mut restored, Form::Positional, &state, &mut scratch).unwrap();
    let done = original.sys.next_output_change();
    assert_ne!(done, Time::md(u64::MAX));
    (original, restored, done)
}

#[test]
fn restored_programming_deadline_is_immediate_without_reset() {
    let (mut original, mut restored, done) = eeprom_programming_snapshot();
    assert_eq!(restored.sys.next_output_change(), done);
    restored.sys.advance_to(Time::md(done.edge - 1));
    assert_eq!(restored.sys.export_save()[12], 0xff);
    restored.sys.advance_to(done);
    original.sys.advance_to(done);
    assert_eq!(restored.sys.export_save()[12], 0x4b);
    assert_eq!(restored.sys.export_save(), original.sys.export_save());
}

#[test]
fn snapshot_during_eeprom_programming_survives_reset_and_completes() {
    let (mut original, mut restored, done) = eeprom_programming_snapshot();
    restored.sys.reset();
    assert_eq!(restored.sys.next_output_change(), done);
    restored.sys.advance_to(Time::md(done.edge - 1));
    assert_eq!(restored.sys.export_save()[12], 0xff);
    restored.sys.advance_to(done);
    original.sys.advance_to(done);
    assert_eq!(restored.sys.export_save()[12], 0x4b);
    assert_eq!(restored.sys.export_save(), original.sys.export_save());
}

/// crates/top-cart/src/lib.rs, ROM header, `$1F0–$1FF` (S1): letters and the later
/// hexadecimal bitfield, read for the library's Region column (reference 334).
#[test]
fn header_territories() {
    use top_cart::Territories as T;
    let read = |field: &[u8]| {
        let mut rom = vec![0u8; 0x400];
        rom[0x100..0x104].copy_from_slice(b"SEGA");
        rom[0x1f0..0x200].fill(b' ');
        rom[0x1f0..0x1f0 + field.len()].copy_from_slice(field);
        let image = Image::load(&rom, Format::Raw).unwrap();
        let header = image.header().unwrap();
        assert_eq!(header.territory().len(), 16);
        header.territories().map(|t| t.names().collect::<Vec<_>>())
    };
    assert_eq!(read(b"JUE"), Some(vec!["Japan", "USA", "Europe"]));
    assert_eq!(read(b"EUJ"), Some(vec!["Japan", "USA", "Europe"]));
    assert_eq!(read(b"U"), Some(vec!["USA"]));
    assert_eq!(read(b"j\0e"), Some(vec!["Japan", "Europe"]));
    // The bitfield: 1 Japan NTSC, 2 domestic PAL, 4 export NTSC, 8 export PAL.
    assert_eq!(read(b"4"), Some(vec!["USA"]));
    assert_eq!(read(b"A"), Some(vec!["Asia", "Europe"]));
    assert_eq!(read(b"F"), Some(vec!["Japan", "Asia", "USA", "Europe"]));
    // `E` alone is the letter, Europe, and not the digit 1110 in binary:
    // domestic PAL, export NTSC and export PAL.
    assert_eq!(read(b"E"), Some(vec!["Europe"]));
    for unknown in [&b""[..], b"0", b"JX", b"12", b"\xff"] {
        assert_eq!(read(unknown), None, "{unknown:?}");
    }
    assert_eq!(
        T::parse(b"5").map(T::bits),
        Some(T::JAPAN.bits() | T::EXPORT_NTSC.bits())
    );
}

/// A library reads the header from the start of the file only (reference 337). For
/// every layout `Format::Auto` detects, that header is the one a full load
/// gives, at any file length.
#[test]
fn header_from_prefix_matches_a_full_load() {
    use top_cart::{HEADER_PREFIX, header_from_prefix};
    let mut rom = vec![0u8; 0x8000];
    for (i, byte) in rom.iter_mut().enumerate() {
        *byte = u8::try_from((i * 7 + i / 255) % 256).unwrap();
    }
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    rom[0x1f0..0x1f3].copy_from_slice(b"JUE");
    let swapped: Vec<u8> = rom.chunks_exact(2).flat_map(|p| [p[1], p[0]]).collect();
    let copier = |payload: &[u8]| [vec![0u8; 0x200], payload.to_vec()].concat();
    let smd = |bare: bool| {
        let mut out = if bare { Vec::new() } else { vec![0u8; 0x200] };
        if !bare {
            out[..3].copy_from_slice(&[2, 3, 0]);
            out[8..11].copy_from_slice(&[0xaa, 0xbb, 6]);
        }
        for block in rom.chunks_exact(0x4000) {
            let mut interleaved = vec![0u8; 0x4000];
            for (i, pair) in block.chunks_exact(2).enumerate() {
                interleaved[0x2000 + i] = pair[0];
                interleaved[i] = pair[1];
            }
            out.extend_from_slice(&interleaved);
        }
        out
    };
    for (name, file) in [
        ("raw", rom.clone()),
        ("swapped", swapped.clone()),
        ("copier", copier(&rom)),
        ("copier swapped", copier(&swapped)),
        ("smd", smd(false)),
    ] {
        let image = Image::load(&file, Format::Auto).unwrap();
        let full = *image.header().unwrap().bytes();
        let prefix = &file[..HEADER_PREFIX.min(file.len())];
        assert_eq!(header_from_prefix(prefix, file.len()), Some(full), "{name}");
        assert_eq!(&full[0x1f0..0x1f3], b"JUE", "{name}");
    }
    // An SMD save file is not a cartridge.
    let mut save = smd(false);
    save[10] = 7;
    assert_eq!(header_from_prefix(&save[..HEADER_PREFIX], save.len()), None);
    // Too short to hold a header.
    assert_eq!(header_from_prefix(&rom[..0x100], 0x100), None);
}

#[test]
fn rom_runs_equal_their_bus_words_on_every_board_and_latch_state() {
    let sram = |start: u32, end: u32, gate| {
        Save::Parallel(ParallelSave {
            start,
            end,
            bytes: 0x8000,
            lane: Lane::Odd,
            gate,
            kind: ParallelKind::Sram,
            retained: true,
            other_lane_rom: false,
        })
    };
    let standard = SaveGate::Standard {
        protect_wired: false,
    };
    let mut resolved = 0;
    for mapper in [
        Mapper::Linear,
        Mapper::Ssf,
        Mapper::SsfWide8,
        Mapper::Sf002,
        Mapper::MulticartRotate,
    ] {
        for save in [
            Save::None,
            sram(RAM + 1, RAM + 0xffff, SaveGate::Always),
            sram(RAM + 1, RAM + 0xffff, standard),
            // A save aperture may start and end inside a cache line.
            sram(RAM + 5, RAM + 0x25, standard),
        ] {
            // Whole banks, then an image that ends inside a cache line.
            let banks = if matches!(mapper, Mapper::Linear | Mapper::Sf002) {
                8 // The largest image these boards take.
            } else {
                10
            };
            for bytes in [
                banks * WINDOW as usize,
                (banks - 1) * WINDOW as usize + 0x106,
            ] {
                let rom: Vec<u8> = (0..bytes)
                    .map(|i| (i ^ (i >> 7) ^ (i >> 17)).to_le_bytes()[0])
                    .collect();
                let mut cart = cart(
                    &rom,
                    Board {
                        save,
                        ..board(mapper)
                    },
                );
                for step in 0..4 {
                    match step {
                        1 => byte(&mut cart, REG + 1, 1),  // Open the save gate.
                        2 => byte(&mut cart, REG + 9, 9),  // Window 4.
                        3 => byte(&mut cart, REG + 15, 1), // Window 7.
                        _ => {}
                    }
                    for base in [
                        0,
                        0x100,
                        WINDOW - 16,
                        WINDOW,
                        RAM - 16,
                        RAM,
                        RAM + 0x20,
                        RAM + 0x30,
                        RAM + 0x100,
                        RAM + 0xfff0,
                        RAM + 0x1_0000,
                        7 * WINDOW,
                        8 * WINDOW - 16,
                        8 * WINDOW,
                    ] {
                        for len in [1, 2, 4, 16] {
                            for addr in (base..base + 16).step_by(len as usize) {
                                let Some(run) = cart.rom_run(addr, len) else {
                                    continue;
                                };
                                resolved += 1;
                                assert_eq!(run.len(), len as usize);
                                for (i, &expected) in (0_u32..).zip(run) {
                                    let request = req(addr + i, Size::Byte, CycleKind::Read, 0);
                                    let bus = cart.read_driven(&request, T);
                                    assert!(!cart.selects_save(&request));
                                    assert_eq!(
                                        (bus.data, bus.mask),
                                        (u16::from(expected), 0xff),
                                        "{mapper:?} {save:?} step {step} {:06x}",
                                        addr + i
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(
        resolved > 10_000,
        "the plain path must be exercised: {resolved}"
    );
}

#[test]
fn rom_runs_follow_the_bank_registers_and_refuse_odd_shapes() {
    let mut cart = cart(&tagged(8, WINDOW as usize), board(Mapper::Ssf));
    assert_eq!(cart.rom_run(4 * WINDOW, 16), Some(&[4; 16][..]));
    byte(&mut cart, REG + 9, 6);
    assert_eq!(cart.rom_run(4 * WINDOW, 16), Some(&[6; 16][..]));
    assert_eq!(cart.rom_run(2, 16), None);
    assert_eq!(cart.rom_run(0, 32), None);
    assert_eq!(cart.rom_run(0, 0), None);
    assert_eq!(cart.rom_run(8 * WINDOW, 2), None);
}

#[test]
fn rom_runs_leave_an_active_cheat_to_the_general_path() {
    let mut cart = cart(&tagged(1, WINDOW as usize), board(Mapper::Linear));
    assert!(cart.rom_run(0x100, 16).is_some());
    cart.set_cheats(top_cheats::Patches::from_patches([
        top_cheats::Patch::RomWord {
            address: 0x4000,
            value: 0x1234,
        },
    ]));
    assert!(cart.rom_patched());
    assert_eq!(cart.rom_run(0x100, 16), None);
    cart.set_cheats(top_cheats::Patches::new());
    assert!(cart.rom_run(0x100, 16).is_some());
}

#[test]
fn rom_runs_leave_an_open_save_aperture_to_the_general_path() {
    let save = ParallelSave {
        start: RAM + 5,
        end: RAM + 0x25,
        bytes: 0x100,
        lane: Lane::Odd,
        gate: SaveGate::Standard {
            protect_wired: false,
        },
        kind: ParallelKind::Sram,
        retained: true,
        other_lane_rom: false,
    };
    let mut cart = cart(
        &tagged(5, WINDOW as usize),
        Board {
            save: Save::Parallel(save),
            ..board(Mapper::Ssf)
        },
    );
    assert!(cart.rom_run(RAM, 16).is_some());
    byte(&mut cart, REG + 1, 1);
    for line in [RAM, RAM + 0x10, RAM + 0x20] {
        assert_eq!(cart.rom_run(line, 16), None);
        assert_eq!(cart.rom_run(line, 2), None);
    }
    assert!(cart.rom_run(RAM + 0x30, 16).is_some());
    assert!(cart.rom_run(RAM - 16, 16).is_some());
    byte(&mut cart, REG + 1, 0);
    assert!(cart.rom_run(RAM, 16).is_some());
}

#[test]
fn rom_runs_stop_at_the_end_of_the_image() {
    let bytes = WINDOW as usize + 0x106;
    let cart = cart(&vec![0x5a; bytes], board(Mapper::Linear));
    assert!(cart.rom_run(WINDOW + 0xf0, 16).is_some());
    // Whatever the padding holds, a resolved run equals its bus bytes.
    for addr in (WINDOW + 0x100..WINDOW + 0x120).step_by(2) {
        if let Some(run) = cart.rom_run(addr, 2) {
            assert_eq!(
                [value(&cart, addr), value(&cart, addr + 1)],
                [u16::from(run[0]), u16::from(run[1])]
            );
        }
    }
}

#[test]
fn rom_runs_leave_other_boards_and_serial_saves_to_the_general_path() {
    let rom = tagged(8, WINDOW as usize);
    for mapper in [Mapper::Sf002, Mapper::Flatmap64, Mapper::MulticartRotate] {
        assert_eq!(cart(&rom, board(mapper)).rom_run(0, 16), None, "{mapper:?}");
    }
    for changed in [
        Board {
            jcart: true,
            ..board(Mapper::Linear)
        },
        Board {
            md_plus: true,
            ..board(Mapper::Linear)
        },
    ] {
        assert_eq!(cart(&rom, changed).rom_run(0, 16), None, "{changed:?}");
    }
    let small = tagged(1, WINDOW as usize);
    assert_eq!(cart(&small, xband_board()).rom_run(0, 16), None);
    let serial = cart(
        &rom,
        Board {
            save: Save::Eeprom(Eeprom::new(Part::X24c01, Wiring::Sega, 0, 1000)),
            ..board(Mapper::Linear)
        },
    );
    assert!(serial.rom_run(RAM - 16, 16).is_some());
    assert_eq!(serial.rom_run(RAM, 16), None);
}

#[test]
fn debugger_follows_extended_slot_zero_and_excludes_device_and_padding_bytes() {
    use top_bus::observe::MdCartByte::{Program, Unbacked, Unknown};
    let fetch = |addr| req(addr, Size::Word, CycleKind::Fetch, 0);
    let mut extended = cart(&tagged(5, WINDOW as usize), board(Mapper::MegaSdSsf2));
    byte(&mut extended, REG, 0x80);
    byte(&mut extended, REG + 1, 4);
    assert_eq!(read(&extended, 0, Size::Word).data, 0x0404);
    assert_eq!(
        extended.debug_origins(&fetch(0)),
        [0, 1].map(|i| Program {
            offset: 4 * WINDOW + i,
            bank: Some(4),
        })
    );
    byte(&mut extended, REG + 15, 0x80);
    assert_eq!(extended.debug_origins(&fetch(7 * WINDOW)), [Unknown; 2]);
    byte(&mut extended, REG + 15, 0x81);
    assert_eq!(extended.debug_origins(&fetch(7 * WINDOW)), [Unbacked; 2]);
    byte(&mut extended, REG + 1, 12);
    assert_eq!(read(&extended, 0, Size::Word).mask, 0);
    assert_eq!(extended.debug_origins(&fetch(0)), [Unbacked; 2]);

    let mut wide = cart(
        &vec![0x42; 2 * WINDOW as usize + 1],
        board(Mapper::SsfWide8),
    );
    byte(&mut wide, REG + 3, 2);
    assert_eq!(read(&wide, WINDOW, Size::Word).data, 0x4200);
    assert_eq!(
        wide.debug_origins(&fetch(WINDOW)),
        [
            Program {
                offset: 2 * WINDOW,
                bank: Some(2)
            },
            Unbacked,
        ]
    );
}

#[test]
fn debugger_resolves_each_parallel_lane_and_ignores_protected_writes() {
    use top_bus::observe::MdCartByte::{IgnoredWrite, Program, Sram};
    let save = ParallelSave {
        start: WINDOW + 1,
        end: WINDOW + 7,
        bytes: 4,
        lane: Lane::Odd,
        gate: SaveGate::Standard {
            protect_wired: true,
        },
        kind: ParallelKind::Sram,
        retained: true,
        other_lane_rom: true,
    };
    let mut c = cart(
        &tagged(3, WINDOW as usize),
        Board {
            save: Save::Parallel(save),
            ..board(Mapper::Ssf)
        },
    );
    byte(&mut c, REG + 3, 2);
    byte(&mut c, REG + 1, 3);
    let read = req(WINDOW, Size::Word, CycleKind::Read, 0);
    assert_eq!(
        c.debug_origins(&read),
        [
            Program {
                offset: 2 * WINDOW,
                bank: Some(2)
            },
            Sram(0)
        ]
    );
    let write = req(WINDOW, Size::Word, CycleKind::Write, 0);
    assert_eq!(c.debug_origins(&write), [IgnoredWrite; 2]);
    byte(&mut c, REG + 1, 1);
    assert_eq!(c.debug_origins(&write), [IgnoredWrite, Sram(0)]);
    assert_eq!(
        c.debug_origins(&req(WINDOW + 3, Size::Byte, CycleKind::Write, 0))[0],
        Sram(1)
    );
}

#[test]
fn debugger_credits_pier_rom_before_and_after_the_unlock_read() {
    use top_bus::observe::MdCartByte::Program;
    let mut c = cart(
        &tagged(2, WINDOW as usize),
        board(Mapper::PierSolar {
            boot_offset: WINDOW,
        }),
    );
    let addr = 0x1_0000;
    let fetch = req(addr, Size::Word, CycleKind::Fetch, 0);
    let unlock = req(addr + 1, Size::Byte, CycleKind::Read, 0);
    assert!(c.debug_port(addr));
    for _ in 0..3 {
        assert_eq!(
            c.debug_origins(&fetch),
            [0, 1].map(|i| Program {
                offset: WINDOW + i,
                bank: Some(1)
            })
        );
        assert_eq!(read_word(&mut c, addr), 0x0101);
        assert_eq!(
            c.debug_origins(&unlock)[0],
            Program {
                offset: WINDOW + 1,
                bank: Some(1)
            }
        );
        assert_eq!(value(&c, addr + 1), 1);
        c.apply(&unlock, T);
    }
    assert_eq!(read_word(&mut c, addr), 0);
    assert_eq!(
        c.debug_origins(&fetch),
        [0, 1].map(|i| Program {
            offset: addr + i,
            bank: Some(0)
        })
    );
}

#[test]
fn debugger_distinguishes_serial_writes_from_rom_reads_on_the_same_pins() {
    use top_bus::observe::MdCartByte::{Program, Unbacked};
    for (part, wiring, addr) in [
        (Part::At24c08, Wiring::Codemasters, 0x30_0000),
        (Part::At24c02, Wiring::Acclaim32, RAM),
    ] {
        let c = cart(
            &[0xa5, 0x5a],
            Board {
                save: Save::Eeprom(Eeprom::new(part, wiring, 0, 1000)),
                rom_mask: 1,
                ..board(Mapper::Linear)
            },
        );
        assert_eq!(read(&c, addr, Size::Word).data, 0xa55a);
        assert_eq!(
            c.debug_origins(&req(addr, Size::Word, CycleKind::Read, 0)),
            [0, 1].map(|offset| Program { offset, bank: None })
        );
        assert_eq!(
            c.debug_origins(&req(addr, Size::Word, CycleKind::Write, 0)),
            [Unbacked; 2]
        );
    }
}

#[test]
fn debugger_uses_swapped_aperture_and_strobes_for_md_plus_writes() {
    use top_bus::observe::MdCartByte::{Program, Unbacked};
    let mut c = cart(
        &tagged(1, WINDOW as usize),
        Board {
            md_plus: true,
            ..board(Mapper::EverDrivePro)
        },
    );
    word(&mut c, REG, 0xa800);
    assert!(c.aperture_swapped());
    let control = 0x43_f7fa;
    let key = req(control, Size::Word, CycleKind::Write, 0xcd54);
    assert_eq!(c.debug_origins(&key), [Unbacked; 2]);
    assert_eq!(
        c.debug_origins(&req(control, Size::Byte, CycleKind::Write, 0))[0],
        Program {
            offset: 0x3_f7fa,
            bank: Some(0)
        }
    );
    c.apply(&key, T);
    assert_eq!(read_word(&mut c, control - 4), 0x5241);
    let command = req(control + 4, Size::Word, CycleKind::Write, 1);
    assert_eq!(c.debug_origins(&command), [Unbacked; 2]);
    c.apply(&command, T);
    assert_eq!(c.md_plus_command(), Some(1));
    assert_eq!(
        c.debug_origins(&req(control - 4, Size::Word, CycleKind::Write, 0)),
        [0, 1].map(|i| Program {
            offset: 0x3_f7f6 + i,
            bank: Some(0)
        })
    );
}
