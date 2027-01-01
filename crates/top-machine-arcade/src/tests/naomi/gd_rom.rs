// SPDX-License-Identifier: MPL-2.0
//! A media board that starts with its game in memory, on the G1 bus. The game
//! is a ramp from this file, as [`naomi::retained::image`] would return it.

use super::{
    MILLISECOND, P2_CART, P2_G1, P2_RAM_LO, Sh4Asm, boot_from_ram_trampoline, cabinet,
    cart_m2::{emit_dma, emit_pio_word, serial_image},
    declared_game, emit_done, main_ram_word, run, run_until_done,
};
use crate::{
    Arcade, ArcadeExt, ChdEntry, ChdKind, GameDef, LoadOp, LoadedRegions, REGISTRY, RomEntry,
    RomFlags, RomSetDef, Signature, assemble_regions,
    drivers::naomi::{CART_SERIAL_OPTION, DIMM_CONTENTS_OPTION, Saves},
};
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_arcade::romset::naomi as sets;
use top_arcade_naomi::cart::{
    ADDR_AUTO_ADVANCE_BIT, REG_MAILBOX_FIRST, REG_MAILBOX_LAST, REG_PIO_ADDR_HI,
};
use top_holly::bus_dma::{GDAPRO_KEY, ProtectionRange, SB_GDAPRO};
use top_state::{StateError, file::Directory};

/// A game that does not fill a power of two.
const GAME_BYTES: u8 = 0x60;

fn game() -> Vec<u8> {
    (1..=GAME_BYTES).collect()
}

/// A set with a disc, and its regions without the contents of the disc.
fn gd_set(boot: &[u8], pic: bool, serial: bool) -> (&'static GameDef, LoadedRegions) {
    let image = serial_image();
    let mut regions = vec![
        sets::boot_eprom_region(),
        sets::mie_program_region(sets::MIE_PROGRAM_BYTES),
    ];
    let mut parts: Vec<(&str, _, &[u8])> = vec![
        ("boot", sets::BOOT_EPROM, boot),
        ("mie", sets::MIE_PROGRAM, sets::DIAGNOSTIC_MIE_BYTES),
    ];
    if pic {
        regions.push(sets::security_pic_region(sets::discs::PIC_IMAGE_BYTES));
    }
    if serial {
        regions.push(sets::cart_serial_region());
        parts.push(("serial", sets::CART_SERIAL, &image));
    }
    let entries: Vec<_> = parts
        .iter()
        .map(|&(name, region, bytes)| {
            let sig = Signature::of(bytes);
            RomEntry {
                name,
                region,
                offset: 0,
                length: bytes.len(),
                sha1: sig.sha1,
                crc32: sig.crc32,
                op: LoadOp::Raw,
                flags: RomFlags::NONE,
            }
        })
        .collect();
    let game = declared_game(RomSetDef {
        regions: Box::leak(regions.into_boxed_slice()),
        entries: Box::leak(entries.into_boxed_slice()),
        disks: Box::leak(Box::new([ChdEntry {
            region: sets::GD_DISK,
            name: "disc",
            sha1: [7; 20],
            kind: ChdKind::GdRom,
            flags: RomFlags::NONE,
            writable: false,
        }])),
        ..RomSetDef::empty("naomi_diag_gd")
    });
    let files: Vec<_> = parts
        .iter()
        .map(|&(name, _, bytes)| (name, bytes))
        .collect();
    let layout = REGISTRY.resolve(game.set).unwrap();
    let regions = assemble_regions(&layout, files.as_slice()).unwrap();
    (game, regions)
}

fn start(
    game: &'static GameDef,
    regions: &LoadedRegions,
) -> Result<top_core::System<Arcade>, StateError> {
    Arcade::from_naomi(game, regions, 1, Saves::default(), NonZeroU64::MIN)
}

#[test]
fn naomi_reads_the_game_of_a_disc_from_the_memory_of_the_media_board() {
    let word = |at: u32| {
        let low = u32::from(u8::try_from(at).unwrap()) + 1;
        low | (low + 1) << 8
    };
    let reads = [
        (0, word(0)),
        (0x5E, word(0x5E)),
        // Past the end of the game, up to the next power of two.
        (0x60, 0),
        (0x80, word(0)),
        (0x1000_0020, word(0x20)),
    ];
    let mut asm = Sh4Asm::new();
    for (slot, (at, _)) in (0..).zip(reads) {
        let dest = P2_RAM_LO + 0x8000 + slot * 4;
        emit_pio_word(&mut asm, ADDR_AUTO_ADVANCE_BIT | at, dest);
    }
    for (slot, mailbox) in (0..).zip([REG_MAILBOX_FIRST, REG_MAILBOX_LAST]) {
        asm.mov_l_imm(0, P2_CART + u32::from(mailbox));
        asm.load16(3, 0);
        asm.mov_l_imm(5, P2_RAM_LO + 0x8100 + slot * 4);
        asm.store16(5, 3);
        asm.flush_pool();
    }
    asm.write32(
        P2_G1 + SB_GDAPRO,
        ProtectionRange::encode(GDAPRO_KEY, 0x40, 0x5F),
    );
    emit_dma(&mut asm, ADDR_AUTO_ADVANCE_BIT | 0x20, 0x0C00_9000);
    emit_done(&mut asm);

    let (set, regions) = gd_set(&boot_from_ram_trampoline(None, &asm.finish()), true, true);
    let regions = regions.with_disk_contents(sets::GD_DISK, game()).unwrap();
    let mut system = start(set, &regions).unwrap();
    run_until_done(&mut system);

    for (slot, (at, expected)) in (0..).zip(reads) {
        let read = main_ram_word(&system, 0x0C00_8000 + slot * 4) & 0xFFFF;
        assert_eq!(read, expected, "{at:08x}");
    }
    for slot in 0..2 {
        let read = main_ram_word(&system, 0x0C00_8100 + slot * 4) & 0xFFFF;
        assert_eq!(read, 0xFFFF);
    }
    let ram = cabinet(&system).board().main_ram().bytes();
    assert_eq!(ram[0x9000..0x9020], game()[0x20..0x40]);
}

#[test]
fn naomi_refuses_a_gd_rom_set_without_its_parts() {
    let code = [0x09, 0x00];
    let refused = |option| Some(StateError::IncompatibleOption(option));
    let with_game =
        |regions: LoadedRegions| regions.with_disk_contents(sets::GD_DISK, game()).unwrap();
    let (set, regions) = gd_set(&code, true, true);
    assert_eq!(start(set, &regions).err(), refused(DIMM_CONTENTS_OPTION));
    assert!(start(set, &with_game(regions)).is_ok());
    let (set, regions) = gd_set(&code, false, true);
    let regions = with_game(regions);
    assert_eq!(start(set, &regions).err(), refused(DIMM_CONTENTS_OPTION));
    let (set, regions) = gd_set(&code, true, false);
    let regions = with_game(regions);
    assert_eq!(start(set, &regions).err(), refused(CART_SERIAL_OPTION));
}

#[test]
fn a_state_belongs_to_the_game_of_the_disc() {
    let boot = |bytes: Vec<u8>| {
        let (set, regions) = gd_set(&[0x09, 0x00], true, true);
        let regions = regions.with_disk_contents(sets::GD_DISK, bytes).unwrap();
        start(set, &regions).unwrap()
    };
    let mut first = boot(game());
    run(&mut first, MILLISECOND);
    let mut scratch = first.state_scratch();
    let (size, count) = first.arcade_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = first
        .arcade_save_file(&mut file, &mut scratch, &[])
        .unwrap();
    let mut load = |bytes| {
        let mut directory = Directory::new(count);
        boot(bytes).arcade_load_file(&file[..len], &mut scratch, &mut directory)
    };
    assert!(load(game()).is_ok());
    let mut other = game();
    other[0] = 0;
    assert!(load(other).is_err());
}
