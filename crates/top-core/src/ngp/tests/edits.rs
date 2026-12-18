// SPDX-License-Identifier: MPL-2.0
//! Debugger edits of the K2GE aperture and of the cartridge flash
//! (`docs/debug-mutation.md` §§4.3.2 and 4.3.3). Everything here is project-authored bytes.
use super::super::mutation::{
    NgpFlashChange, NgpFlashError, NgpFlashWrite, NgpVideoChange, NgpVideoError, NgpVideoWrite,
};
use super::*;
use top_cart::ngp::Timing;
use top_k2ge::Access;

fn video(offset: u64, bytes: &[u8]) -> NgpVideoWrite {
    NgpVideoWrite {
        offset,
        bytes: bytes.to_vec(),
    }
}

fn flash(select: usize, offset: u64, bytes: &[u8]) -> NgpFlashWrite {
    NgpFlashWrite {
        select,
        offset,
        bytes: bytes.to_vec(),
    }
}

/// The reset stub has programmed the chip selects and the cartridge loop is running.
fn ready(model: Model) -> System<Ngp> {
    let mut s = hello(model);
    run(&mut s, 16_384);
    s
}

#[test]
fn video_edits_store_what_the_chip_stores_and_report_both_images() {
    let mut s = ready(Model::Ngpc);
    let epoch = s.ngp_debug_epoch();
    // A tile-map byte, an odd palette byte (the chip keeps its low nibble) and a repeat
    // address of the sprite selectors (the chip stores it at the selector it aliases).
    let changes = s
        .ngp_debug_write_video(&[
            video(0x1000, &[1, 2, 3]),
            video(0x201, &[0xff]),
            video(0xc45, &[7]),
        ])
        .unwrap();
    assert_eq!(
        changes,
        [
            NgpVideoChange {
                offset: 0x201,
                before: vec![0],
                after: vec![0x0f],
            },
            NgpVideoChange {
                offset: 0xc05,
                before: vec![0],
                after: vec![7],
            },
            NgpVideoChange {
                offset: 0x1000,
                before: vec![0, 0, 0],
                after: vec![1, 2, 3],
            },
        ]
    );
    let aperture = s.ngp_video().aperture;
    assert_eq!(aperture[0x1000..0x1003], [1, 2, 3]);
    assert_eq!((aperture[0x201], aperture[0xc05]), (0x0f, 7));
    assert_eq!(s.ngp_debug_epoch(), epoch + 1);
    // Storing what is already there changes nothing and counts nothing.
    assert!(
        s.ngp_debug_write_video(&[video(0x1000, &[1, 2, 3]), video(0xc45, &[7])])
            .unwrap()
            .is_empty()
    );
    assert_eq!(s.ngp_debug_epoch(), epoch + 1);
    // A restore puts exactly the stored images back, and only those.
    s.ngp_debug_restore_video(&[video(0x1000, &[0, 0, 0])])
        .unwrap();
    assert_eq!(s.ngp_video().aperture[0x1000..0x1003], [0, 0, 0]);
    assert_eq!(
        s.ngp_debug_restore_video(&[video(0x201, &[0xff])]),
        Err(NgpVideoError::Unavailable),
        "the chip would store $0F"
    );
    assert_eq!(
        s.ngp_debug_restore_video(&[video(0xc45, &[7])]),
        Err(NgpVideoError::Unavailable),
        "the chip would store the selector, not the repeat"
    );
}

#[test]
fn video_refusals_name_the_chip_class_and_apply_nothing() {
    let mut s = ready(Model::Ngpc);
    let epoch = s.ngp_debug_epoch();
    let before = s.ngp_video().aperture.to_vec();
    for (offset, access) in [
        (0x000, Access::Scalar),
        (0x006, Access::Scalar),
        (0x7e0, Access::Scalar),
        (0x008, Access::ReadOnly),
        (0x009, Access::ReadOnly),
        (0x010, Access::ReadOnly),
        (0x7fe, Access::ReadOnly),
        (0x100, Access::Reserved),
        (0x7e2, Access::Privileged),
        (0x7f0, Access::Privileged),
        (0x013, Access::Absent),
        (0x500, Access::Absent),
    ] {
        assert_eq!(
            s.ngp_debug_write_video(&[video(offset, &[0x5a])]),
            Err(NgpVideoError::Refused { offset, access }),
            "{offset:#x}"
        );
    }
    // One byte the chip stores and one it does not: the whole batch is refused.
    assert_eq!(
        s.ngp_debug_write_video(&[video(0x012, &[5, 6])]),
        Err(NgpVideoError::Refused {
            offset: 0x013,
            access: Access::Absent,
        })
    );
    assert_eq!(
        s.ngp_debug_write_video(&[video(0x3fff, &[1, 2])]),
        Err(NgpVideoError::InvalidTarget)
    );
    assert_eq!(
        s.ngp_debug_write_video(&[video(0x1000, &[1, 2]), video(0x1001, &[3])]),
        Err(NgpVideoError::InvalidTarget)
    );
    assert_eq!(s.ngp_video().aperture, before);
    assert_eq!(s.ngp_debug_epoch(), epoch);

    // The colour apertures do not exist on the monochrome chip.
    let mut mono = ready(Model::Ngp);
    for offset in [0x200, 0x7e2, 0xc00, 0xc40] {
        assert_eq!(
            mono.ngp_debug_write_video(&[video(offset, &[1])]),
            Err(NgpVideoError::Refused {
                offset,
                access: Access::Absent,
            }),
            "{offset:#x}"
        );
    }
}

#[test]
fn a_video_edit_changes_the_next_pixels_and_keeps_the_columns_already_drawn() {
    let mut s = hello(Model::Ngpc);
    run(&mut s, 100_000);
    let line = usize::from(s.ngp_video().raster.line);
    assert!((5..150).contains(&line), "a visible line is being drawn");
    // Background colour 7 (the reset index) is the RGB word at `$83EE`.
    let changes = s
        .ngp_debug_write_video(&[video(0x3ee, &[0x34, 0x02])])
        .unwrap();
    assert_eq!(changes.len(), 1);
    let drawn = usize::from(s.ngp_video().raster.rendered);
    assert!(
        0 < drawn && drawn < 160,
        "the cut falls inside the line: {drawn}"
    );
    run(&mut s, 104_000);
    let frame = s.ngp_frame().pixels();
    let row = |n: usize| &frame[n * 160..(n + 1) * 160];
    assert!(row(line)[..drawn].iter().all(|&p| p == 0));
    assert!(row(line)[drawn..].iter().all(|&p| p == 0x0234));
    assert!(row(line + 1).iter().all(|&p| p == 0x0234));
    assert!(row(line - 5).iter().all(|&p| p == 0), "finished lines stay");
}

#[test]
fn flash_edits_write_cells_report_both_images_and_freeze_the_durable_images() {
    let mut s = ready(Model::Ngpc);
    assert_eq!(s.ngp_flash_locate(0x20_0100), Some((0, 0x100)));
    assert_eq!(
        s.ngp_flash_locate(0x28_0100),
        Some((0, 0x100)),
        "a 512 KiB array repeats through the window"
    );
    assert_eq!(s.ngp_flash_locate(0x80_0000), None, "no second chip");
    assert_eq!(s.ngp_flash_locate(0x4000), None, "RAM is not a chip");

    let held_before = s.ngp_capture(7);
    let epoch = s.ngp_debug_epoch();
    // A write that changes nothing is admitted and freezes nothing.
    assert!(
        s.ngp_debug_write_flash(&[flash(0, 0x1000, &[0xff])])
            .unwrap()
            .is_empty()
    );
    assert!(!s.ngp_flash_held());
    let changes = s
        .ngp_debug_write_flash(&[flash(0, 0x1000, &[0x12, 0x34])])
        .unwrap();
    assert_eq!(
        changes,
        [NgpFlashChange {
            select: 0,
            offset: 0x1000,
            before: vec![0xff, 0xff],
            after: vec![0x12, 0x34],
        }]
    );
    assert_eq!(s.ngp_flash_array(0).unwrap()[0x1000..0x1002], [0x12, 0x34]);
    assert_eq!(s.ngp_peek(0x20_1000), 0x12);
    assert_eq!(s.ngp_debug_epoch(), epoch + 1);
    assert!(s.ngp_flash_held());

    // The array differs from the cartridge as loaded, and the durable images do not move.
    assert!(s.ngp_flash_view()[0].as_ref().unwrap().blocks[0].dirty);
    let held_after = s.ngp_capture(7);
    assert_eq!(
        held_after.cart.as_ref().unwrap().body,
        held_before.cart.as_ref().unwrap().body
    );
    assert!(s.ngp_flash_save().unwrap().records.is_empty());
    // The pair is frozen together: a guest write to the battery RAM does not reach it either.
    poke(&mut s, 0x4010, 0x77);
    assert_eq!(s.ngp_capture(7).profile.work[0x10], 0);
    assert_eq!(s.ngp_console_profile().work[0x10], 0x77);
}

#[test]
fn flash_refusals_leave_the_array_and_the_durable_images_alone() {
    let mut s = ready(Model::Ngpc);
    let epoch = s.ngp_debug_epoch();
    let array = s.ngp_flash_array(0).unwrap().to_vec();
    for (writes, error) in [
        (vec![flash(1, 0, &[1])], NgpFlashError::Absent),
        (vec![flash(2, 0, &[1])], NgpFlashError::InvalidTarget),
        (
            vec![flash(0, 0x7_ffff, &[1, 2])],
            NgpFlashError::InvalidTarget,
        ),
        (
            vec![flash(0, 0x100, &[1, 2]), flash(0, 0x101, &[3])],
            NgpFlashError::InvalidTarget,
        ),
    ] {
        assert_eq!(s.ngp_debug_write_flash(&writes), Err(error));
    }
    // Protect block 1 through the device, as a guest would, then try to edit it.
    let base = 0x20_0000;
    for (address, value) in [
        (base + 0x5555, 0xaa),
        (base + 0x2aaa, 0x55),
        (base + 0x5555, 0x9a),
        (base + 0x5555, 0xaa),
        (base + 0x2aaa, 0x55),
        (base + 0x1_0010, 0x9a),
    ] {
        poke(&mut s, address, value);
    }
    assert_eq!(s.machine.sys.flash.locks(0) & 2, 2);
    for writes in [
        vec![flash(0, 0x1_0020, &[0])],
        // The range reaches into the locked block from the unlocked one before it.
        vec![flash(0, 0xffff, &[0, 0])],
    ] {
        assert_eq!(
            s.ngp_debug_write_flash(&writes),
            Err(NgpFlashError::Protected)
        );
    }
    assert_eq!(s.ngp_flash_array(0).unwrap(), array);
    assert_eq!(s.ngp_debug_epoch(), epoch);
    assert!(!s.ngp_flash_held());
    // Only a changed byte needs its block unlocked: the byte in the locked block already holds
    // $FF, so a range that spans the boundary and changes only the unlocked side is admitted.
    s.ngp_debug_write_flash(&[flash(0, 0xffff, &[0, 0xff])])
        .unwrap();
    assert_eq!(s.ngp_flash_array(0).unwrap()[0xffff], 0);
    // The unlocked blocks still take edits, and the lock bits do not move.
    s.ngp_debug_write_flash(&[flash(0, 0x2_0020, &[0])])
        .unwrap();
    assert_eq!(s.machine.sys.flash.locks(0), 2);
}

#[test]
fn a_busy_chip_refuses_a_flash_edit_until_the_operation_completes() {
    const SCRIPT: Timing = Timing {
        scope: None,
        program: Some(3_000),
        erase_8k: Some(40_000),
        erase_64k: Some(90_000),
    };
    let (bios, cart) = guest_media(&[0x68, 0xfe]);
    let mut s = System::ngp_testboot_timed(
        Model::Ngpc,
        bios.into(),
        cart.into(),
        SCRIPT,
        NonZeroU64::MIN,
    )
    .unwrap();
    run(&mut s, 16_384);
    let base = 0x20_0000;
    for (address, value) in [
        (base + 0x5555, 0xaa),
        (base + 0x2aaa, 0x55),
        (base + 0x5555, 0xa0),
        (base + 0x2000, 0x00),
    ] {
        poke(&mut s, address, value);
    }
    assert!(s.machine.sys.flash.busy(0));
    assert_eq!(
        s.ngp_debug_write_flash(&[flash(0, 0x3000, &[1])]),
        Err(NgpFlashError::Busy)
    );
    let deadline = s.machine.sys.flash.deadline().unwrap();
    run(&mut s, deadline + 1);
    assert!(!s.machine.sys.flash.busy(0));
    s.ngp_debug_write_flash(&[flash(0, 0x3000, &[1])]).unwrap();
}
