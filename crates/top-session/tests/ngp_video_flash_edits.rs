// SPDX-License-Identifier: MPL-2.0
//! Mutation contract for the Pocket's video aperture and cartridge flash
//! (`docs/debug-mutation.md` §§4.3.2 and 4.3.3). Project-authored bytes only: the paired
//! reset stub, which programs the chip selects, and a cartridge that loops.
use core::num::NonZeroU64;
use top_core::{
    System, Time,
    ngp::{BIOS_LEN, Model, NgpExt},
};
use top_host_api::{DebugError, MutationChange, MutationOrigin, NgpProbeExt, Probe};
use top_session::{
    NGP_FLASH0, NGP_FLASH1, NGP_VIDEO, NGP_WORK_RAM, NgpDebugSession, NgpRun, TLCS900H_SPACE,
};

fn session(model: Model) -> NgpDebugSession {
    let mut bios = vec![0xff; BIOS_LEN];
    let reset = [
        6, 7, 0x47, 0, 0x6c, 0, 0, 0x08, 0x3c, 0x20, 0x08, 0x3d, 0xff, 0x08, 0x3e, 0x80, 0x08,
        0x3f, 0x7f, 0x08, 0x5c, 0xff, 0x08, 0x5d, 0xff, 0x08, 0x68, 0x17, 0x08, 0x69, 0x17, 0x08,
        0x6a, 0x10, 0xf1, 0, 0x40, 0, 0, 0xe2, 0x1c, 0, 0x20, 0x20, 0xb0, 0xd8,
    ];
    bios[..reset.len()].copy_from_slice(&reset);
    bios[0xff00..0xff04].copy_from_slice(&[0, 0, 0xff, 0]);
    let mut cart = vec![0xff; 0x8_0000];
    cart[..64].fill(0);
    cart[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
    cart[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
    cart[35] = 16;
    cart[36..48].copy_from_slice(b"TOPEMU EDITS");
    cart[64..66].copy_from_slice(&[0x68, 0xfe]); // JR T,$
    NgpDebugSession::new(
        System::ngp_testboot(model, bios.into(), cart.into(), NonZeroU64::MIN).unwrap(),
    )
}

/// A session whose reset stub has programmed the chip selects.
fn ready(model: Model) -> NgpDebugSession {
    let mut session = session(model);
    let target = Time::ngp(16_384);
    assert!(matches!(session.run_until(target), NgpRun::Reached(cut) if cut == target));
    session
}

fn byte(session: &NgpDebugSession, space: top_host_api::AddressSpace, address: u64) -> u8 {
    let mut out = [0];
    session.peek(space, address, &mut out).unwrap();
    out[0]
}

fn reason(result: Result<(), DebugError>) -> &'static str {
    match result {
        Err(DebugError::RefusedBecause(reason)) => reason,
        other => panic!("expected a refusal with a reason, got {other:?}"),
    }
}

#[test]
fn video_edits_store_what_the_chip_stores_through_both_addresses() {
    let mut session = ready(Model::Ngpc);
    assert_eq!(session.memory_len(NGP_VIDEO), Some(0x4000));
    assert!(
        session
            .address_spaces()
            .contains(&(NGP_VIDEO, "K2GE aperture"))
    );
    session.edit_memory(NGP_VIDEO, 0x1000, &[1, 2, 3]).unwrap();
    assert_eq!(byte(&session, NGP_VIDEO, 0x1001), 2);
    assert_eq!(session.outside_writes(), 1);
    let entry = session
        .mutation_transcript()
        .unwrap()
        .entries
        .pop()
        .unwrap();
    assert_eq!(entry.origin, MutationOrigin::UserEdit);
    assert_eq!(
        entry.changes,
        [MutationChange::Memory {
            space: NGP_VIDEO,
            address: 0x1000,
            before: vec![0, 0, 0],
            after: vec![1, 2, 3],
        }]
    );
    // The main CPU's map reaches the same storage at `$8000`, and the chip's own rules apply
    // to what is stored: the odd palette byte keeps a nibble, and a selector repeat address
    // is recorded at the selector it aliases.
    session.edit_memory(TLCS900H_SPACE, 0x9000, &[9]).unwrap();
    assert_eq!(byte(&session, NGP_VIDEO, 0x1000), 9);
    session
        .edit_memory(TLCS900H_SPACE, 0x8201, &[0xff])
        .unwrap();
    assert_eq!(byte(&session, NGP_VIDEO, 0x201), 0x0f);
    session.edit_memory(TLCS900H_SPACE, 0x8c45, &[7]).unwrap();
    let entry = session
        .mutation_transcript()
        .unwrap()
        .entries
        .pop()
        .unwrap();
    assert!(matches!(
        &entry.changes[..],
        [MutationChange::Memory { space, address: 0xc05, before, after }]
            if *space == NGP_VIDEO && before == &[0] && after == &[7]
    ));
    assert_eq!(byte(&session, NGP_VIDEO, 0xc05), 7);
    // Storing what is stored counts nothing.
    let writes = session.outside_writes();
    session.edit_memory(NGP_VIDEO, 0x1000, &[9]).unwrap();
    assert_eq!(session.outside_writes(), writes);
}

#[test]
fn video_refusals_name_why_the_chip_would_not_take_the_byte() {
    let mut session = ready(Model::Ngpc);
    for (offset, needle) in [
        (0x000_u64, "scalar"),
        (0x006, "scalar"),
        (0x008, "read-only"),
        (0x7fe, "read-only"),
        (0x100, "reserved"),
        (0x7e2, "privileged"),
        (0x7f0, "U-1340"),
        (0x500, "No K2GE"),
    ] {
        let physical = reason(session.edit_memory(NGP_VIDEO, offset, &[0x5a]));
        assert!(physical.contains(needle), "{offset:#x}: {physical}");
        let logical = reason(session.edit_memory(TLCS900H_SPACE, 0x8000 + offset, &[0x5a]));
        assert_eq!(logical, physical, "{offset:#x}");
    }
    // A range the chip takes in part is refused whole, and a range mixing RAM with video is.
    assert!(
        reason(session.edit_memory(NGP_VIDEO, 0x012, &[5, 6])).contains("No K2GE"),
        "the second byte is unmapped"
    );
    assert_eq!(byte(&session, NGP_VIDEO, 0x012), 0);
    assert_eq!(
        session.edit_memory(TLCS900H_SPACE, 0x7fff, &[1, 2]),
        Err(DebugError::Refused)
    );
    assert_eq!(
        session.edit_memory(NGP_VIDEO, 0x3fff, &[1, 2]),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(session.outside_writes(), 0);
    assert!(session.mutation_transcript().unwrap().entries.is_empty());

    // The monochrome chip has no colour apertures.
    let mut mono = ready(Model::Ngp);
    assert!(reason(mono.edit_memory(NGP_VIDEO, 0x200, &[1])).contains("No K2GE"));
    // Freezes and searches stay on RAM.
    assert_eq!(
        session.add_freeze(NGP_VIDEO, 0, 1),
        Err(DebugError::Unsupported)
    );
}

#[test]
fn video_edits_undo_and_redo_with_the_stored_images() {
    let mut session = ready(Model::Ngpc);
    session.edit_memory(NGP_VIDEO, 0x1000, &[1]).unwrap();
    session.edit_memory(NGP_VIDEO, 0x1000, &[2]).unwrap();
    session.undo_mutation().unwrap();
    assert_eq!(byte(&session, NGP_VIDEO, 0x1000), 1);
    session.redo_mutation().unwrap();
    assert_eq!(byte(&session, NGP_VIDEO, 0x1000), 2);
    // A later edit of the byte makes an older head stale.
    session.undo_mutation().unwrap();
    session.edit_memory(NGP_VIDEO, 0x1000, &[9]).unwrap();
    assert_eq!(session.redo_mutation(), Err(DebugError::Unavailable));
    assert_eq!(byte(&session, NGP_VIDEO, 0x1000), 9);

    // The stored images are what undo and redo put back, not the submitted bytes.
    session.edit_memory(NGP_VIDEO, 0x201, &[0xff]).unwrap();
    session.undo_mutation().unwrap();
    assert_eq!(byte(&session, NGP_VIDEO, 0x201), 0);
    session.redo_mutation().unwrap();
    assert_eq!(byte(&session, NGP_VIDEO, 0x201), 0x0f);
    session.edit_memory(NGP_VIDEO, 0xc45, &[7]).unwrap();
    session.undo_mutation().unwrap();
    assert_eq!(byte(&session, NGP_VIDEO, 0xc05), 0);
    session.redo_mutation().unwrap();
    assert_eq!(byte(&session, NGP_VIDEO, 0xc05), 7);
}

#[test]
fn flash_edits_reach_the_array_through_both_addresses_and_undo() {
    let mut session = ready(Model::Ngpc);
    assert_eq!(byte(&session, NGP_FLASH0, 0x1000), 0xff);
    let view = session.ngp_view().unwrap();
    assert_eq!(view.flash.chips[0].as_ref().unwrap().dirty_blocks(), 0);

    session
        .edit_memory(NGP_FLASH0, 0x1000, &[0x12, 0x34])
        .unwrap();
    assert_eq!(byte(&session, NGP_FLASH0, 0x1001), 0x34);
    assert_eq!(byte(&session, TLCS900H_SPACE, 0x20_1000), 0x12);
    let entry = session
        .mutation_transcript()
        .unwrap()
        .entries
        .pop()
        .unwrap();
    assert_eq!(
        entry.changes,
        [MutationChange::Memory {
            space: NGP_FLASH0,
            address: 0x1000,
            before: vec![0xff, 0xff],
            after: vec![0x12, 0x34],
        }]
    );
    // The main CPU's map reaches the same cells through the chip selects as programmed, and a
    // 512 KiB array repeats through its window.
    session
        .edit_memory(TLCS900H_SPACE, 0x20_1002, &[0x56])
        .unwrap();
    session
        .edit_memory(TLCS900H_SPACE, 0x28_1003, &[0x78])
        .unwrap();
    assert_eq!(byte(&session, NGP_FLASH0, 0x1002), 0x56);
    assert_eq!(byte(&session, NGP_FLASH0, 0x1003), 0x78);
    let view = session.ngp_view().unwrap();
    assert_eq!(view.flash.chips[0].as_ref().unwrap().dirty_blocks(), 1);
    assert_eq!(session.outside_writes(), 3);

    // Undo and redo follow the head rule and the value match.
    session.undo_mutation().unwrap();
    assert_eq!(byte(&session, NGP_FLASH0, 0x1003), 0xff);
    session.redo_mutation().unwrap();
    assert_eq!(byte(&session, NGP_FLASH0, 0x1003), 0x78);
    session.undo_mutation().unwrap();
    session.edit_memory(NGP_FLASH0, 0x1003, &[0x01]).unwrap();
    assert_eq!(session.redo_mutation(), Err(DebugError::Unavailable));
    session.undo_mutation().unwrap();
    assert_eq!(byte(&session, NGP_FLASH0, 0x1003), 0xff);
    assert_eq!(byte(&session, NGP_FLASH0, 0x1000), 0x12);
}

#[test]
fn flash_refusals_say_why_and_change_nothing() {
    let mut session = ready(Model::Ngpc);
    assert!(
        reason(session.edit_memory(NGP_FLASH1, 0, &[1])).contains("No flash chip"),
        "the cartridge has one chip"
    );
    assert_eq!(
        session.edit_memory(NGP_FLASH0, 0x7_ffff, &[1, 2]),
        Err(DebugError::InvalidTarget)
    );
    // A chip select nothing answers, the I/O page and the BIOS are never byte pokes.
    for address in [0x80_0000_u64, 0x50, 0xff_0000] {
        assert_eq!(
            session.edit_memory(TLCS900H_SPACE, address, &[1]),
            Err(DebugError::Refused),
            "{address:#x}"
        );
    }
    assert_eq!(
        session.add_freeze(NGP_FLASH0, 0, 1),
        Err(DebugError::Unsupported)
    );
    assert_eq!(session.outside_writes(), 0);
    assert!(session.mutation_transcript().unwrap().entries.is_empty());
    // RAM edits are unaffected.
    session.edit_memory(NGP_WORK_RAM, 0x10, &[3]).unwrap();
    assert_eq!(session.outside_writes(), 1);
}
