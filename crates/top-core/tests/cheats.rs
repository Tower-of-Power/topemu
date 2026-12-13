// SPDX-License-Identifier: MPL-2.0
//! Cheat application on a synthetic Mega Drive image: a Game Genie ROM
//! word substitution seen through the cartridge read path, and one
//! field of PAR/RAM writes through the page-import barrier. The image
//! is built here word by word; no game data is involved.

use top_core::{
    Board, Inspect, MasterSlot, MdMemoryRegion, Play, RunOutcome, Silent, TableKind, Time,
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
