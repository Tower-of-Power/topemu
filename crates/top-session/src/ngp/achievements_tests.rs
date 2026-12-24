// SPDX-License-Identifier: MPL-2.0
//! Boundary tests of the achievement map (#342) on project-authored bytes:
//! the paired reset stub and a tiny guest program that stores marker bytes.
use super::{
    NGP_ACHIEVEMENT_GUEST_BASE, NGP_ACHIEVEMENT_LEN, NgpFirmwareClass, NgpSession,
    ngp_achievement_guest, ngp_achievement_offset,
    tests::{bios, boot_with, cart, cartridge, run_retained_field},
};
use crate::IntegrityClaim;
use alloc::vec;
use top_core::ngp::{Model, NgpEditExt, NgpExt, NgpMemory};
use top_host_api::clock::{CivilTime, ClockChoice};

/// Guest addresses that straddle every edge of the map, with their markers.
const MARKERS: [(u32, u8); 8] = [
    (0x4000, 0xa5),
    (0x6bff, 0xb2),
    (0x6c00, 0xc3),
    (0x6fff, 0xd4),
    (0x7000, 0xe5),
    (0x7001, 0xf6),
    (0x7ffe, 0x17),
    (0x7fff, 0x28),
];

/// A session whose cartridge stores every marker, then loops, run for a field.
fn marked(clock: ClockChoice) -> NgpSession {
    // The reset stub parks the stack pointer at $6C00, so an interrupt frame
    // pushed from the idle loop would overwrite $6BFC..$6BFF. Move the stack
    // to $6800 first (the stub's own `LD XSP,imm32` encoding) so the markers
    // at both sides of $6C00 survive.
    let mut program = vec![0x47, 0x00, 0x68, 0, 0];
    for (address, value) in MARKERS {
        let [low, high, ..] = address.to_le_bytes();
        program.extend([0xf1, low, high, 0, value]);
    }
    program.extend([0x68, 0xfe]);
    let game = cartridge(cart(b"TOPEMU GAME1", &program));
    let mut session = boot_with(Model::Ngpc, bios(false), game, clock, None);
    run_retained_field(&mut session);
    session
}

#[test]
fn offsets_and_guest_addresses_agree_at_every_edge() {
    assert_eq!(NGP_ACHIEVEMENT_GUEST_BASE, 0x4000);
    assert_eq!(NGP_ACHIEVEMENT_LEN, 0x4000);
    for (offset, guest) in [
        (0x0000, 0x4000),
        (0x0001, 0x4001),
        (0x2bff, 0x6bff),
        (0x2c00, 0x6c00),
        (0x2fff, 0x6fff),
        (0x3000, 0x7000),
        (0x3fff, 0x7fff),
    ] {
        assert_eq!(ngp_achievement_guest(offset), Some(guest));
        assert_eq!(ngp_achievement_offset(guest), Some(offset));
    }
    // One past either end, and the neighbours the map must not reach.
    assert_eq!(ngp_achievement_guest(0x4000), None);
    assert_eq!(ngp_achievement_guest(u32::MAX), None);
    for guest in [0, 0x80, 0x3fff, 0x8000, 0x8800, 0x20_0000, 0xff_0000] {
        assert_eq!(ngp_achievement_offset(guest), None, "{guest:#x}");
    }
    // The map is the two stores end to end.
    assert_eq!(
        NgpMemory::Work.len() + NgpMemory::Shared.len(),
        NGP_ACHIEVEMENT_LEN as usize
    );
    assert_eq!(
        NgpMemory::Work.base() as usize + NgpMemory::Work.len(),
        NgpMemory::Shared.base() as usize
    );
}

#[test]
fn guest_stores_land_at_their_offsets_across_the_work_to_shared_seam() {
    let session = marked(ClockChoice::Fixed(CivilTime::Y2000));
    for (guest, value) in MARKERS {
        let offset = ngp_achievement_offset(guest).unwrap();
        assert_eq!(
            session.read_achievement_byte(offset),
            Some(value),
            "guest {guest:#x} is offset {offset:#x}"
        );
    }
    // The last work byte and the first shared byte are adjacent offsets.
    let mut seam = [0; 2];
    session.read_achievement_memory(0x2fff, &mut seam).unwrap();
    assert_eq!(seam, [0xd4, 0xe5]);
    // A longer read starts in work RAM and ends in shared RAM, in guest order.
    let mut across = [0; 4];
    session
        .read_achievement_memory(0x2ffe, &mut across)
        .unwrap();
    assert_eq!(across[1..], [0xd4, 0xe5, 0xf6]);
    assert_eq!(across[0], session.system.ngp_peek(0x6ffe));
    // A word is composed little endian from the same bytes.
    let word = u16::from_le_bytes([seam[0], seam[1]]);
    assert_eq!(word, 0xe5d4);
}

#[test]
fn the_whole_map_equals_the_guest_view_with_no_hole() {
    let session = marked(ClockChoice::Fixed(CivilTime::Y2000));
    let mut map = vec![0; NGP_ACHIEVEMENT_LEN as usize];
    session.read_achievement_memory(0, &mut map).unwrap();
    for (offset, byte) in map.iter().enumerate() {
        let guest = NGP_ACHIEVEMENT_GUEST_BASE + u32::try_from(offset).unwrap();
        assert_eq!(*byte, session.system.ngp_peek(guest), "offset {offset:#x}");
    }
    // The same bytes, stitched from the two stores the host map lends.
    let work = session.system.ngp_memory(NgpMemory::Work);
    let shared = session.system.ngp_memory(NgpMemory::Shared);
    assert_eq!(map[..work.len()], *work);
    assert_eq!(map[work.len()..], *shared);
}

#[test]
fn reads_past_the_end_are_refused_whole() {
    let session = marked(ClockChoice::Fixed(CivilTime::Y2000));
    let mut out = [0x5a; 4];
    // Ends exactly on the last byte: admitted. One byte further: refused.
    assert_eq!(session.read_achievement_memory(0x3ffc, &mut out), Some(()));
    assert_eq!(out[3], 0x28);
    let mut out = [0x5a; 4];
    assert_eq!(session.read_achievement_memory(0x3ffd, &mut out), None);
    assert_eq!(out, [0x5a; 4], "a refused read leaves the buffer alone");
    assert_eq!(session.read_achievement_byte(0x3fff), Some(0x28));
    assert_eq!(session.read_achievement_byte(0x4000), None);
    assert_eq!(session.read_achievement_byte(u32::MAX), None);
    // An empty read at the end is a valid empty range; past it is not.
    assert_eq!(session.read_achievement_memory(0x4000, &mut []), Some(()));
    assert_eq!(session.read_achievement_memory(0x4001, &mut []), None);
    // An offset near u32::MAX cannot wrap into the map.
    assert_eq!(session.read_achievement_memory(u32::MAX, &mut [0; 2]), None);
}

#[test]
fn hardcore_is_admitted_with_the_map_and_the_map_stays_readable_under_it() {
    let mut session = boot_with(
        Model::Ngpc,
        bios(false),
        cartridge(cart(b"TOPEMU GAME1", &[0x68, 0xfe])),
        ClockChoice::Fixed(CivilTime::Y2000),
        None,
    );
    session.identity.firmware = NgpFirmwareClass::Stock;
    // The map exists before the claim and the claim is admitted on the cold boot.
    assert!(session.read_achievement_byte(0).is_some());
    session
        .enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    assert_eq!(
        session.active_integrity_claim(),
        Some(IntegrityClaim::Hardcore)
    );
    assert!(session.integrity_mode());
    // The evaluator reads at the confirmed cut with no debugger authority, and
    // the read neither leaves the claim nor moves the machine.
    let before = session.cut();
    assert!(session.read_achievement_byte(0).is_some());
    assert_eq!(session.cut(), before);
    assert_eq!(
        session.active_integrity_claim(),
        Some(IntegrityClaim::Hardcore)
    );
    run_retained_field(&mut session);
    assert_eq!(
        session.active_integrity_claim(),
        Some(IntegrityClaim::Hardcore)
    );
    assert_ne!(session.cut(), before);
    assert!(session.read_achievement_byte(0x3fff).is_some());
    assert_eq!(session.read_achievement_byte(NGP_ACHIEVEMENT_LEN), None);
}

#[test]
fn trait_impl_reports_console_clamps_end_and_preserves_claim() {
    use top_host_api::{AchievementConsole, AchievementMemory};

    let marked_session = marked(ClockChoice::Fixed(CivilTime::Y2000));
    assert_eq!(
        marked_session.achievement_console(),
        Some(AchievementConsole::NeoGeoPocket)
    );
    let mut tail = [0x5au8; 4];
    assert_eq!(
        AchievementMemory::read_achievement_memory(&marked_session, 0x3ffe, &mut tail),
        2
    );
    assert_eq!(tail, [0x17, 0x28, 0x5a, 0x5a]);
    assert_eq!(
        AchievementMemory::read_achievement_memory(&marked_session, NGP_ACHIEVEMENT_LEN, &mut tail),
        0
    );
    assert_eq!(
        AchievementMemory::read_achievement_byte(&marked_session, 0x3fff),
        Some(0x28)
    );

    // Hardcore entry requires a fresh cold boot (cut.edge == 0).
    let mut cold = boot_with(
        Model::Ngpc,
        bios(false),
        cartridge(cart(b"TOPEMU GAME1", &[0x68, 0xfe])),
        ClockChoice::Fixed(CivilTime::Y2000),
        None,
    );
    cold.identity.firmware = NgpFirmwareClass::Stock;
    cold.enter_integrity_claim(IntegrityClaim::Hardcore)
        .unwrap();
    let before = cold.cut();
    assert!(AchievementMemory::read_achievement_byte(&cold, 0).is_some());
    assert_eq!(cold.cut(), before);
    assert_eq!(
        cold.active_integrity_claim(),
        Some(IntegrityClaim::Hardcore)
    );
}
