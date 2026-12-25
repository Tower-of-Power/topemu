// SPDX-License-Identifier: MPL-2.0
//! Boundary tests of the Neo Geo achievements memory map (#960) on
//! project-authored bytes: a tiny 68000 program storing marker bytes at the
//! edges and midpoint of the 64 KiB work RAM.

use super::{
    Board, Cartridge, NEOGEO_ACHIEVEMENT_CONSOLE_ID, NEOGEO_ACHIEVEMENT_GUEST_BASE,
    NEOGEO_ACHIEVEMENT_LEN, NeoGeoSession, neogeo_achievement_guest, neogeo_achievement_offset,
    tests::{
        BASE_CAL, boot_aes, boot_mvs_with_saves, run_one_field, synthetic_firmware_exec, words,
    },
};
use crate::IntegrityClaim;
use alloc::vec;
use top_core::neogeo::prelude::*;
use top_core::neogeo::{NeoGeoDebugMemory, board::WORK_RAM_BYTES};
use top_host_api::clock::ClockChoice;

/// Guest 68000 work RAM addresses that straddle every edge and midpoint of the
/// 64 KiB map, paired with distinct marker bytes.
///
/// The synthetic BIOS places the stack pointer at `$10F300`, so markers at
/// `$10FFFE` and `$10FFFF` stay clear of stack frames.
const MARKERS: [(u32, u8); 8] = [
    (0x0010_0000, 0xa5),
    (0x0010_0001, 0xb2),
    (0x0010_7fff, 0xc3),
    (0x0010_8000, 0xd4),
    (0x0010_8001, 0xe5),
    (0x0010_fffe, 0xf6),
    (0x0010_ffff, 0x17),
    (0x0010_0100, 0x28),
];

/// A cartridge whose 68000 program stores every marker byte into work RAM,
/// writes a big-endian word at `$100200`, kicks the watchdog, and loops.
fn marker_cartridge() -> Cartridge {
    let mut p = vec![0; 0x10_0000];
    p[0x100..0x107].copy_from_slice(b"NEO-GEO");
    for vector in [0x64, 0x68, 0x6c] {
        p[vector..vector + 4].copy_from_slice(&0x0000_0200u32.to_be_bytes());
    }
    let mut code = vec![0x46fc, 0x2000]; // MOVE #$2000,SR
    for (address, value) in MARKERS {
        let hi = u16::try_from(address >> 16).unwrap();
        let lo = u16::try_from(address & 0xffff).unwrap();
        // MOVE.B #value,address.l
        code.extend([0x13fc, u16::from(value), hi, lo]);
    }
    // MOVE.W #$1234,$00100200.l (big-endian word: $12 at offset $200, $34 at $201)
    code.extend([0x33fc, 0x1234, 0x0010, 0x0200]);
    // Kick watchdog and spin: MOVE.B #0,$300001.l (8 bytes); BRA.S -10 (PC = loop + 10)
    code.extend([0x13fc, 0x0000, 0x0030, 0x0001, 0x60f6]);
    words(&mut p, 0x120, &code);
    // Minimal interrupt handler: acknowledge all IRQ flops and return.
    words(&mut p, 0x200, &[0x33fc, 0x0007, 0x003c, 0x000c, 0x4e73]);
    Cartridge {
        p: p.into_boxed_slice(),
        s: vec![0; 0x2_0000].into_boxed_slice(),
        m1: vec![0x76; 0x1_0000].into_boxed_slice(),
        va: vec![0; 0x100].into_boxed_slice(),
        vb: Some(vec![0; 0x100].into_boxed_slice()),
        c: vec![0; 0x100].into_boxed_slice(),
        ..Cartridge::default()
    }
}

fn boot_marked_aes() -> NeoGeoSession {
    let mut session = NeoGeoSession::boot(
        Board::Aes,
        synthetic_firmware_exec(Board::Aes),
        Some(marker_cartridge()),
    )
    .unwrap();
    let _ = run_one_field(&mut session);
    session
}

#[test]
fn offsets_and_guest_addresses_agree_at_every_edge() {
    assert_eq!(NEOGEO_ACHIEVEMENT_CONSOLE_ID, 27);
    assert_eq!(NEOGEO_ACHIEVEMENT_GUEST_BASE, 0x0010_0000);
    assert_eq!(NEOGEO_ACHIEVEMENT_LEN, 0x1_0000);
    assert_eq!(NEOGEO_ACHIEVEMENT_LEN as usize, WORK_RAM_BYTES);

    for (offset, guest) in [
        (0x0000, 0x0010_0000),
        (0x0001, 0x0010_0001),
        (0x7fff, 0x0010_7fff),
        (0x8000, 0x0010_8000),
        (0xfffe, 0x0010_fffe),
        (0xffff, 0x0010_ffff),
    ] {
        assert_eq!(neogeo_achievement_guest(offset), Some(guest));
        assert_eq!(neogeo_achievement_offset(guest), Some(offset));
    }

    // One past either end, mirrors, and unrelated regions must not map.
    assert_eq!(neogeo_achievement_guest(0x1_0000), None);
    assert_eq!(neogeo_achievement_guest(u32::MAX), None);
    for guest in [
        0x0000_0000,
        0x000f_ffff,
        0x0011_0000,
        0x001f_ffff,
        0x0020_0000,
        0x0030_0000,
        0x0040_0000,
        0x0080_0000,
        0x00c0_0000,
        0x00d0_0000,
        0x00ff_0000,
    ] {
        assert_eq!(neogeo_achievement_offset(guest), None, "{guest:#x}");
    }
}

#[test]
fn guest_stores_land_at_their_offsets_in_guest_order() {
    let session = boot_marked_aes();
    for (guest, value) in MARKERS {
        let offset = neogeo_achievement_offset(guest).unwrap();
        assert_eq!(
            session.read_achievement_byte(offset),
            Some(value),
            "guest {guest:#x} is offset {offset:#x}"
        );
    }

    // Midpoint bytes are adjacent offsets with no hole.
    let mut seam = [0; 2];
    session.read_achievement_memory(0x7fff, &mut seam).unwrap();
    assert_eq!(seam, [0xc3, 0xd4]);

    // 68000 big-endian word stored at $100200 keeps guest byte order.
    let mut word_bytes = [0; 2];
    session
        .read_achievement_memory(0x0200, &mut word_bytes)
        .unwrap();
    assert_eq!(word_bytes, [0x12, 0x34]);
    assert_eq!(u16::from_be_bytes(word_bytes), 0x1234);
}

#[test]
fn the_whole_map_equals_the_guest_work_ram_view() {
    let session = boot_marked_aes();
    let mut map = vec![0; NEOGEO_ACHIEVEMENT_LEN as usize];
    session.read_achievement_memory(0, &mut map).unwrap();
    let work = session.system.neogeo_debug_memory(NeoGeoDebugMemory::Work);
    assert_eq!(map.as_slice(), work);
    for offset in (0..NEOGEO_ACHIEVEMENT_LEN).step_by(257) {
        let guest = NEOGEO_ACHIEVEMENT_GUEST_BASE + offset;
        assert_eq!(
            Some(map[usize::try_from(offset).unwrap()]),
            session.system.neogeo_debug_main_byte(guest),
            "offset {offset:#x}"
        );
    }
}

#[test]
fn reads_past_the_end_are_refused_whole() {
    let session = boot_marked_aes();
    let mut out = [0x5a; 4];
    assert_eq!(session.read_achievement_memory(0xfffc, &mut out), Some(()));
    assert_eq!(out[2..], [0xf6, 0x17]);

    let mut out = [0x5a; 4];
    assert_eq!(session.read_achievement_memory(0xfffd, &mut out), None);
    assert_eq!(out, [0x5a; 4], "a refused read leaves out untouched");

    assert_eq!(session.read_achievement_byte(0xffff), Some(0x17));
    assert_eq!(session.read_achievement_byte(0x1_0000), None);
    assert_eq!(session.read_achievement_byte(u32::MAX), None);

    // Empty read at the end is valid; past it is refused.
    assert_eq!(session.read_achievement_memory(0x1_0000, &mut []), Some(()));
    assert_eq!(session.read_achievement_memory(0x1_0001, &mut []), None);
    // Offset near u32::MAX cannot wrap into the map.
    assert_eq!(session.read_achievement_memory(u32::MAX, &mut [0; 2]), None);
}

#[test]
fn hardcore_is_admitted_on_both_boards_and_the_map_stays_readable() {
    for mut session in vec![
        boot_aes(),
        boot_mvs_with_saves(ClockChoice::Fixed(BASE_CAL)),
    ]
    .into_boxed_slice()
    {
        assert!(session.read_achievement_byte(0).is_some());
        session
            .enter_integrity_claim(IntegrityClaim::Hardcore)
            .unwrap();
        assert_eq!(
            session.active_integrity_claim(),
            Some(IntegrityClaim::Hardcore)
        );
        assert!(session.integrity_mode());

        let before = session.cut();
        assert!(session.read_achievement_byte(0).is_some());
        assert_eq!(session.cut(), before);
        assert_eq!(
            session.active_integrity_claim(),
            Some(IntegrityClaim::Hardcore)
        );

        let _ = run_one_field(&mut session);
        assert_eq!(
            session.active_integrity_claim(),
            Some(IntegrityClaim::Hardcore)
        );
        assert_ne!(session.cut(), before);
        assert!(session.read_achievement_byte(0xffff).is_some());
        assert_eq!(session.read_achievement_byte(NEOGEO_ACHIEVEMENT_LEN), None);
    }
}
