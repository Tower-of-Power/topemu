// SPDX-License-Identifier: MPL-2.0
//! Cheat application on a synthetic Mega Drive image: a Game Genie ROM
//! word substitution seen through the cartridge read path, and one
//! field of PAR/RAM writes through the page-import barrier. The image
//! is built here word by word; no game data is involved. The SVP cases
//! use a synthetic image with the `SV` header mark and an all-zero
//! internal ROM; no system firmware is embedded.

use core::num::NonZeroU64;

use top_core::{
    Board, Inspect, MasterSlot, Md, MdMemoryRegion, MdOptions, Play, RunOutcome, Silent, System,
    TableKind, Time, cartridge::Format,
};

#[allow(dead_code)]
mod support;
use support::{emit, header, machine, write};

fn rom_word(md: &top_core::System<top_core::Md>, address: u32) -> u16 {
    u16::from_be_bytes([
        md.debug_byte(MasterSlot::M68000, address).unwrap(),
        md.debug_byte(MasterSlot::M68000, address + 1).unwrap(),
    ])
}

#[test]
fn game_genie_word_replaces_the_rom_read() {
    let mut rom = header();
    // BRA.S * at 0x100, then padding to the published example address.
    emit(&mut rom, &[0x6000, 0xfffe]);
    rom.resize(0x1_0000, 0x11);
    rom[0x9c76] = 0x12;
    rom[0x9c77] = 0x34;
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    assert_eq!(rom_word(&md, 0x9c76), 0x1234);

    // SCRA-BJX0 is the published example for 0x009C76 := 0x5478.
    let patch = top_cheats::decode(
        top_cheats::System::MegaDrive,
        top_cheats::Kind::GameGenie,
        "SCRA-BJX0",
    )
    .unwrap();
    md.set_cheats(&top_cheats::Patches::from_patches([patch]));
    assert_eq!(rom_word(&md, 0x9c76), 0x5478);
    // Neighbouring words keep the stored bytes.
    assert_eq!(rom_word(&md, 0x9c74), 0x1111);

    // Clearing the set restores the stock read path.
    md.set_cheats(&top_cheats::Patches::new());
    assert_eq!(rom_word(&md, 0x9c76), 0x1234);
}

/// Exercise normal Play and the exact scheduler through field cuts,
/// including a cheat toggle after the scheduler has cached its decode.
#[test]
fn game_genie_word_is_fetched_by_the_cpu() {
    let mut rom = header();
    // MOVE.W #$1111,$FF0000 (immediate at 0x102) / BRA.S $100
    write(&mut rom, 0x00ff_0000, 0x1111, true);
    emit(&mut rom, &[0x60f6]);
    let patches = top_cheats::Patches::from_patches([top_cheats::Patch::RomWord {
        address: 0x102,
        value: 0xbeef,
    }]);
    let empty = top_cheats::Patches::new();
    let mut play = machine(Board::EARLY_NTSC, &rom, 3);
    let mut exact = machine(Board::EARLY_NTSC, &rom, 4);
    for (set, expected) in [
        (&empty, [0x11, 0x11]),
        (&patches, [0xbe, 0xef]),
        (&empty, [0x11, 0x11]),
    ] {
        play.set_cheats(set);
        exact.set_cheats(set);
        let cut = Time::md(play.predict_field().unwrap().end);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(
                &mut Inspect::trace(Silent, TableKind::Exact),
                cut,
                &mut exact.slot()
            ),
            RunOutcome::Reached(cut)
        );
        for (label, system) in [("play", &play), ("exact", &exact)] {
            let work = system.memory(MdMemoryRegion::WorkRam).unwrap();
            assert_eq!(&work[0..2], &expected, "{label}");
        }
    }
}

#[test]
fn ram_codes_write_work_ram_once_per_application() {
    let mut rom = header();
    emit(&mut rom, &[0x6000, 0xfffe]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 2);
    let patches = top_cheats::Patches::from_patches([
        top_cheats::decode(
            top_cheats::System::MegaDrive,
            top_cheats::Kind::Par,
            "FF0010:ABCD",
        )
        .unwrap(),
        top_cheats::decode(
            top_cheats::System::MegaDrive,
            top_cheats::Kind::Ram,
            "FF0020:01",
        )
        .unwrap(),
    ]);
    md.set_cheats(&patches);
    assert!(md.apply_cheat_ram(&patches));
    let work = md.memory(MdMemoryRegion::WorkRam).unwrap();
    assert_eq!(&work[0x10..0x12], &[0xAB, 0xCD]);
    assert_eq!(work[0x20], 0x01);
    // Applying again writes the same values: no further change.
    assert!(!md.apply_cheat_ram(&patches));
}

#[test]
fn md_ram_word_at_region_end_is_skipped_whole() {
    let mut rom = header();
    emit(&mut rom, &[0x60fe]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 5);
    let patches = top_cheats::Patches::from_patches([
        top_cheats::Patch::RamWord {
            address: 0xff_ffff,
            value: 0xaabb,
        },
        top_cheats::Patch::RamWord {
            address: 0xa0_1fff,
            value: 0xccdd,
        },
    ]);
    assert!(!md.apply_cheat_ram(&patches));
}

fn svp_machine(mut rom: Vec<u8>, id: u64) -> System<Md> {
    rom.resize(rom.len().max(0x800), 0);
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    System::load_image(
        Board::EARLY_NTSC,
        &rom,
        Format::Raw,
        Box::new([]),
        &[0; 2048],
        MdOptions::default(),
        NonZeroU64::new(id).unwrap(),
    )
    .unwrap()
}

/// Run one field in Play and the same field in the exact scheduler and
/// return the first `N` work RAM bytes of each.
fn field<const N: usize>(play: &mut System<Md>, exact: &mut System<Md>) -> [[u8; N]; 2] {
    let cut = Time::md(play.predict_field().unwrap().end);
    assert_eq!(
        play.run_until(&mut Play, cut, &mut play.slot()),
        RunOutcome::Reached(cut)
    );
    assert_eq!(
        exact.run_until(
            &mut Inspect::trace(Silent, TableKind::Exact),
            cut,
            &mut exact.slot()
        ),
        RunOutcome::Reached(cut)
    );
    [play, exact].map(|system| {
        system.memory(MdMemoryRegion::WorkRam).unwrap()[..N]
            .try_into()
            .unwrap()
    })
}

/// The SVP serves the ROM window from its own copy; the patch still
/// replaces the word the 68000 fetches there, and toggles off again.
#[test]
fn svp_game_genie_word_is_fetched_by_the_cpu() {
    let mut rom = header();
    // MOVE.W #$1111,$FF0000 (immediate at 0x102) / BRA.S $100
    write(&mut rom, 0x00ff_0000, 0x1111, true);
    emit(&mut rom, &[0x60f6]);
    let patches = top_cheats::Patches::from_patches([top_cheats::Patch::RomWord {
        address: 0x102,
        value: 0xbeef,
    }]);
    let empty = top_cheats::Patches::new();
    let mut play = svp_machine(rom.clone(), 6);
    let mut exact = svp_machine(rom, 7);
    for (set, expected) in [
        (&empty, [0x11, 0x11]),
        (&patches, [0xbe, 0xef]),
        (&empty, [0x11, 0x11]),
    ] {
        assert!(play.set_cheats(set).rom);
        assert!(exact.set_cheats(set).rom);
        assert_eq!(field::<2>(&mut play, &mut exact), [expected; 2]);
    }
}

/// VDP DMA from the SVP ROM window passes the SVP's one-word source
/// latch: two beats from 0x400 deliver [initial latch, data(0x400)].
/// The patch matches the bus address of a beat, so a code at 0x402
/// replaces the second delivered word and a code at 0x400 the first.
#[test]
fn svp_game_genie_replaces_the_dma_beat_at_its_address() {
    let mut rom = header();
    for control in [
        0x8114, // mode 5, DMA enabled, display off
        0x8f02, // auto-increment 2
        0x9302, 0x9400, // two words
        0x9500, 0x9602, 0x9700, // 68000 source 0x400 (in words, 0x200)
        0x4000, 0x0080, // VRAM write at 0 with DMA
        0x0000, 0x0000, // VRAM read at 0
    ] {
        write(&mut rom, 0x00c0_0004, control, true);
    }
    // MOVE.W $C00000,$FF0000 / MOVE.W $C00000,$FF0002 / BRA.S *
    emit(
        &mut rom,
        &[
            0x33f9, 0x00c0, 0, 0x00ff, 0, 0x33f9, 0x00c0, 0, 0x00ff, 2, 0x60fe,
        ],
    );
    assert!(rom.len() <= 0x1c8);
    rom.resize(0x800, 0);
    rom[0x400..0x406].copy_from_slice(&[0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc]);
    let patch = |address| {
        top_cheats::Patches::from_patches([top_cheats::Patch::RomWord {
            address,
            value: 0xbeef,
        }])
    };
    for (id, set, expected) in [
        (8, top_cheats::Patches::new(), [0, 0, 0x12, 0x34]),
        (10, patch(0x402), [0, 0, 0xbe, 0xef]),
        (12, patch(0x400), [0xbe, 0xef, 0x12, 0x34]),
    ] {
        let mut play = svp_machine(rom.clone(), id);
        let mut exact = svp_machine(rom.clone(), id + 1);
        assert!(play.set_cheats(&set).rom);
        assert!(exact.set_cheats(&set).rom);
        assert_eq!(field::<4>(&mut play, &mut exact), [expected; 2], "{set:?}");
    }
}

/// Byte reads take the matching half of the patched word (even address
/// the high byte, odd the low byte), and the overlay stops at the ROM
/// window: a code aimed at SVP DRAM (`0x300000`) leaves DRAM reads alone.
#[test]
fn svp_game_genie_byte_halves_and_window_edge() {
    let mut rom = header();
    emit(
        &mut rom,
        &[
            0x33fc, 0x1234, 0x0030, 0x0000, // MOVE.W #$1234,$300000
            0x13f9, 0x0000, 0x0400, 0x00ff, 0x0000, // MOVE.B $400,$FF0000
            0x13f9, 0x0000, 0x0401, 0x00ff, 0x0001, // MOVE.B $401,$FF0001
            0x33f9, 0x0030, 0x0000, 0x00ff, 0x0002, // MOVE.W $300000,$FF0002
            0x60fe, // BRA.S *
        ],
    );
    assert!(rom.len() <= 0x1c8);
    rom.resize(0x800, 0);
    rom[0x400..0x402].copy_from_slice(&[0x56, 0x78]);
    let patches = top_cheats::Patches::from_patches([
        top_cheats::Patch::RomWord {
            address: 0x400,
            value: 0xbeef,
        },
        top_cheats::Patch::RomWord {
            address: 0x30_0000,
            value: 0xbeef,
        },
    ]);
    for (id, set, expected) in [
        (14, top_cheats::Patches::new(), [0x56, 0x78, 0x12, 0x34]),
        (16, patches, [0xbe, 0xef, 0x12, 0x34]),
    ] {
        let mut play = svp_machine(rom.clone(), id);
        let mut exact = svp_machine(rom.clone(), id + 1);
        assert!(play.set_cheats(&set).rom);
        assert!(exact.set_cheats(&set).rom);
        assert_eq!(field::<4>(&mut play, &mut exact), [expected; 2], "{set:?}");
    }
}
