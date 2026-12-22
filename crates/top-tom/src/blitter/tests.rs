// SPDX-License-Identifier: MPL-2.0

use super::{Action, Blitter, Slot, Transfer, registers::halves};

fn write(blitter: &mut Blitter, offset: u32, data: u32) {
    let (high, low) = halves(data);
    blitter.write_word(offset, high, 0xffff, true);
    blitter.write_word(offset + 2, low, 0xffff, true);
}

const FLAGS: u32 = 3 << 3 | 3 << 11;
const PIXEL: u32 = 1 << 16;
const COPY: u32 = 12 << 21 | 1;
const PATTERN: u32 = 1 << 16;

fn expect_transfer(blitter: &Blitter, slot: Slot, address: u32, width: u8, write: Option<u64>) {
    assert_eq!(
        blitter.action(),
        Action::Transfer(Transfer {
            slot,
            address,
            width,
            write
        })
    );
}

#[test]
fn masked_phrase_copy_keeps_source_alignment_and_background_after_restore() {
    let mut blitter = Blitter::default();
    write(&mut blitter, 0x00, 0x187);
    write(&mut blitter, 0x04, FLAGS);
    write(&mut blitter, 0x0c, 2);
    write(&mut blitter, 0x24, 0x100);
    write(&mut blitter, 0x28, FLAGS);
    write(&mut blitter, 0x3c, 0x1_0003);
    write(&mut blitter, 0x38, COPY);
    assert_eq!(blitter.status(), 0x3_1020);
    expect_transfer(&blitter, Slot::Source, 0x100, 8, None);
    assert!(!blitter.complete(0x1112_1314_1516_1718));
    expect_transfer(&blitter, Slot::Destination, 0x180, 8, None);
    assert!(!blitter.complete(0xb0b1_b2b3_b4b5_b6b7));
    assert_eq!(blitter.action(), Action::Tick);
    let mut restored = Blitter::from_image(&blitter.image()).unwrap();

    // A programmed pointer/command write is visible in storage but cannot
    // change the transfer. Active pointer writeback wins at completion.
    write(&mut restored, 0x0c, 0x5555);
    write(&mut restored, 0x38, PATTERN);
    assert_eq!(restored.read_word(0x06), 2);
    assert_eq!(restored.read_word(0x0e), 0x5555);
    assert!(!restored.complete(0));
    expect_transfer(
        &restored,
        Slot::Colour,
        0x180,
        8,
        Some(0xb0b1_1112_13b5_b6b7),
    );
    assert!(restored.complete(0));
    assert_eq!(restored.read_word(0x06), 8);
    assert_eq!(restored.read_word(0x2e), 8);
    assert_eq!(restored.status(), 0x805);
}

#[test]
fn packed_pixel_rmw_shifts_big_endian_nibbles() {
    let mut blitter = Blitter::default();
    let flags = FLAGS ^ (1 << 3);
    write(&mut blitter, 0x04, flags | PIXEL);
    write(&mut blitter, 0x0c, 1);
    write(&mut blitter, 0x24, 0x80);
    write(&mut blitter, 0x28, flags | PIXEL);
    write(&mut blitter, 0x3c, 0x1_0001);
    write(&mut blitter, 0x38, COPY);
    expect_transfer(&blitter, Slot::Source, 0x80, 1, None);
    assert!(!blitter.complete(0xa7));
    expect_transfer(&blitter, Slot::Destination, 0, 1, None);
    assert!(!blitter.complete(0x53));
    assert_eq!(blitter.action(), Action::Tick);
    assert!(!blitter.complete(0));
    expect_transfer(&blitter, Slot::Colour, 0, 1, Some(0x5a));
    assert!(blitter.complete(0));
}

#[test]
fn additive_colour_has_priority_over_pattern_and_carry_gates_select_vj_formulas() {
    for (controls, result) in [(0, 0x11ff), (1 << 15, 0x11ff), (1 << 14, 0x1202)] {
        let mut blitter = Blitter::default();
        write(&mut blitter, 0x04, (4 << 3) | (2 << 11) | PIXEL);
        write(&mut blitter, 0x3c, 0x1_0001);
        write(&mut blitter, 0x40, 0x0103);
        write(&mut blitter, 0x48, 0x10ff);
        write(&mut blitter, 0x68, 0xacdc);
        write(&mut blitter, 0x38, PATTERN | (1 << 17) | controls);
        // CRY adds the chroma nibbles independently, clamps intensity.
        expect_transfer(&blitter, Slot::Colour, 0, 2, Some(result));
        assert!(blitter.complete(0));
    }
}

#[test]
fn launch_strobes_diagnostic_and_phrase_hang() {
    let mut blitter = Blitter::default();
    write(&mut blitter, 0x3c, 0x1_0001);
    write(&mut blitter, 0x38, PATTERN | (1 << 7));
    blitter.write_word(0x3a, 0, 0x00ff, true);
    assert_eq!(blitter.action(), Action::Idle);

    // Every deferred B_CMD control is reported individually.
    for bit in [1, 4, 5, 12, 13, 18, 19, 20, 25, 26, 27, 28, 30] {
        let cmd = PATTERN | 1 << bit;
        write(&mut blitter, 0x38, cmd);
        assert_eq!(blitter.action(), Action::Idle);
        let diagnostic = blitter.unsupported().unwrap();
        assert_eq!(diagnostic.command, cmd);
        assert_eq!(diagnostic.command_bits, 1 << bit);
        assert_eq!(Blitter::from_image(&blitter.image()), Some(blitter));
    }

    write(&mut blitter, 0x38, PATTERN);
    for _ in 0..3 {
        assert!(matches!(blitter.action(), Action::Transfer(_)));
        assert!(!blitter.complete(0));
        assert_eq!(blitter.status() >> 16, 1);
    }
    assert!(blitter.unsupported().is_some());
}

#[test]
fn aliases_follow_phrase_halves_with_partial_writes() {
    let mut blitter = Blitter::default();
    write(&mut blitter, 0x68, 0x1122_3344);
    write(&mut blitter, 0x6c, 0x5566_7788);
    write(&mut blitter, 0x88, 0x00ab_cdef);
    blitter.write_word(0x8a, 0x0300, 0xff00, true);
    assert_eq!(blitter.read_word(0x6c), 0x55ab);
    assert_eq!(blitter.read_word(0x44), 0x03ef);
    assert_eq!(blitter.read_word(0x8a), 0x03ef);
    assert_eq!(blitter.read_word(0x68), 0x1122);
    write(&mut blitter, 0x8c, 0x789a_bcde);
    assert_eq!(blitter.read_word(0x5a), 0x789a);
    assert_eq!(blitter.read_word(0x62), 0xbcde);
}

#[test]
fn extra_read_uses_wrapped_lookup_but_final_outer_steps_publish_unmasked_pointers() {
    let mut blitter = Blitter::default();
    write(&mut blitter, 0x00, 0x200);
    write(&mut blitter, 0x04, FLAGS | PIXEL | (1 << 18));
    write(&mut blitter, 0x10, 2);
    write(&mut blitter, 0x14, 2);
    write(&mut blitter, 0x18, 0xffff);
    write(&mut blitter, 0x24, 0x100);
    write(&mut blitter, 0x28, FLAGS | PIXEL | (1 << 15));
    write(&mut blitter, 0x2c, 7);
    write(&mut blitter, 0x30, 0x1_0008);
    write(&mut blitter, 0x34, 3);
    write(&mut blitter, 0x3c, 0x1_0001);
    write(
        &mut blitter,
        0x38,
        (12 << 21) | (1 << 2) | (1 << 8) | (1 << 10),
    );
    expect_transfer(&blitter, Slot::ExtraSource, 0x100, 1, None);
    assert!(!blitter.complete(0xbe));
    assert_eq!(blitter.action(), Action::Tick);
    assert!(!blitter.complete(0));
    expect_transfer(&blitter, Slot::Colour, 0x200, 1, Some(0xbe));
    assert!(!blitter.complete(0));
    for _ in 0..2 {
        assert_eq!(blitter.action(), Action::Tick);
        assert!(!blitter.complete(0));
    }
    assert_eq!(blitter.action(), Action::Tick);
    assert!(blitter.complete(0));
    assert_eq!(blitter.read_word(0x04), 1);
    assert_eq!(blitter.read_word(0x06), 4);
    assert_eq!(blitter.read_word(0x1a), 1);
    assert_eq!(blitter.read_word(0x2c), 2);
    assert_eq!(blitter.read_word(0x2e), 12);
}
