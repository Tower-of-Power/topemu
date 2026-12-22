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

    for (reg, flags, a1, a2) in [(0x04, 6 << 3, true, false), (0x28, 3 << 16, false, true)] {
        write(&mut blitter, reg, flags);
        write(&mut blitter, 0x38, PATTERN);
        assert_eq!(blitter.action(), Action::Idle);
        let diagnostic = blitter.unsupported().unwrap();
        assert_eq!(diagnostic.command, PATTERN);
        assert_eq!(
            (diagnostic.invalid_a1_flags, diagnostic.invalid_a2_flags),
            (a1, a2)
        );
        assert_eq!(Blitter::from_image(&blitter.image()), Some(blitter));
        write(&mut blitter, reg, 0);
    }

    write(&mut blitter, 0x38, PATTERN);
    for address in [0, 8, 16] {
        expect_transfer(&blitter, Slot::Colour, address, 8, Some(0));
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

const CRY: u32 = (4 << 3) | (2 << 11);
const GOURD: u32 = 1 << 12;
const GOURZ: u32 = 1 << 13;
const SRCENZ: u32 = 1 << 1;
const DSTENZ: u32 = 1 << 4;
const DSTWRZ: u32 = 1 << 5;
const Z_LESS: u32 = 1 << 18;
const Z_EQUAL: u32 = 1 << 19;
const Z_GREATER: u32 = 1 << 20;
const BKGWREN: u32 = 1 << 28;

#[test]
fn gouraud_phrase_samples_all_lanes_before_advancing() {
    // Spec note 8, single-source VJ stage order. Each lane needs its own
    // fraction carry and saturates without contaminating its neighbour.
    let mut blitter = Blitter::default();
    write(&mut blitter, 0x04, CRY);
    write(&mut blitter, 0x3c, 0x1_000c);
    write(&mut blitter, 0x68, 0x3300_447f);
    write(&mut blitter, 0x6c, 0x1140_22ff);
    for (reg, value) in [
        (0x7c, 0x7f_0000),
        (0x80, 0),
        (0x84, 0xff_8000),
        (0x88, 0x40_8000),
    ] {
        write(&mut blitter, reg, value);
    }
    write(&mut blitter, 0x70, 0x8000);
    write(&mut blitter, 0x38, PATTERN | GOURD);
    for (address, value) in [
        (0, 0x1140_22ff_3300_447f),
        (8, 0x1141_22ff_3300_447f),
        (16, 0x1141_22ff_3301_4480),
    ] {
        expect_transfer(&blitter, Slot::Colour, address, 8, Some(value));
        assert_eq!(blitter.complete(0), address == 16);
    }
}

#[test]
fn gouraud_clipped_pixel_still_advances_and_topben_controls_saturation() {
    for (topben, expected) in [(0, 0x00ff), (1 << 14, 0x0100)] {
        let mut blitter = Blitter::default();
        write(&mut blitter, 0x04, CRY | PIXEL | (1 << 19));
        write(&mut blitter, 0x08, 0x1_0001);
        write(&mut blitter, 0x0c, 1);
        write(&mut blitter, 0x3c, 0x1_0002);
        write(&mut blitter, 0x7c, 0xfe_c000);
        write(&mut blitter, 0x70, 0x1_8000);
        write(&mut blitter, 0x38, PATTERN | GOURD | (1 << 6) | topben);
        assert_eq!(blitter.action(), Action::Tick);
        assert!(!blitter.complete(0));
        expect_transfer(&blitter, Slot::Colour, 0, 2, Some(expected));
        assert!(blitter.complete(0));
    }
}

#[test]
fn source_shade_and_adder_overlap_follow_mux_order() {
    let shade = 1 << 30;
    let add = 1 << 17;
    let copy = COPY & !1;
    for (command, expected) in [
        (copy | shade, 0x5a02),
        (add | shade | GOURZ, 0x5a00),
        (add | GOURZ, 0xb414),
        (PATTERN | add | GOURD | shade, 0x22f5),
    ] {
        let mut blitter = Blitter::default();
        write(&mut blitter, 0x04, CRY | PIXEL);
        write(&mut blitter, 0x3c, 0x1_0001);
        write(&mut blitter, 0x40, 0x5a0a);
        write(&mut blitter, 0x68, 0x22fd);
        write(&mut blitter, 0x70, 0x00f8_0000);
        write(&mut blitter, 0x38, command);
        expect_transfer(&blitter, Slot::Colour, 0, 2, Some(expected));
        assert!(blitter.complete(0));
    }
}

#[test]
fn extra_depth_forces_normal_source_pair_and_keeps_each_address_until_z_retires() {
    let mut blitter = Blitter::default();
    write(&mut blitter, 0x04, CRY | PIXEL | (2 << 6));
    write(&mut blitter, 0x24, 0x100);
    // VJ ignores the high bit of the source Z offset (note 4).
    write(&mut blitter, 0x28, CRY | PIXEL | (5 << 6));
    write(&mut blitter, 0x3c, 0x1_0001);
    write(&mut blitter, 0x38, (COPY & !1) | (1 << 2) | SRCENZ | DSTWRZ);
    for (slot, address, data, status) in [
        (Slot::ExtraSource, 0x100, 0x1155, 0x1008),
        (Slot::ExtraSourceDepth, 0x108, 0x2233, 0x1010),
        (Slot::Source, 0x102, 0x4455, 0x1020),
        (Slot::SourceDepth, 0x10a, 0x6677, 0x1040),
    ] {
        assert_eq!(blitter.status(), 0x1_0000 | status);
        expect_transfer(&blitter, slot, address, 2, None);
        assert!(!blitter.complete(data));
    }
    assert_eq!(blitter.read_word(0x2e), 2);
    assert_eq!(blitter.action(), Action::Tick);
    assert!(!blitter.complete(0));
    expect_transfer(&blitter, Slot::Colour, 0, 2, Some(0x4455));
    assert!(!blitter.complete(0));
    assert_eq!(blitter.status(), 0x1400);
    assert_eq!(blitter.read_word(0x06), 0);
    expect_transfer(&blitter, Slot::DepthWrite, 16, 2, Some(0x6677));
    assert!(blitter.complete(0));
    assert_eq!(blitter.read_word(0x06), 1);
}

#[test]
fn pixel_z_predicates_use_unsigned_low_lane_and_background_only_replays_colour() {
    for (source, mode, hit) in [
        (0x7fff, Z_LESS, true),
        (0x8000, Z_EQUAL, true),
        (0xffff, Z_GREATER, true),
        (0xffff, Z_LESS | Z_EQUAL, false),
    ] {
        for background in [0, BKGWREN] {
            let mut blitter = Blitter::default();
            write(&mut blitter, 0x04, CRY | PIXEL | (1 << 6));
            write(&mut blitter, 0x3c, 0x1_0001);
            write(&mut blitter, 0x48, 0x4242);
            write(&mut blitter, 0x58, source);
            write(&mut blitter, 0x5c, 0x0123_4567);
            write(&mut blitter, 0x68, 0x99aa);
            write(
                &mut blitter,
                0x38,
                PATTERN | DSTENZ | DSTWRZ | mode | background,
            );
            expect_transfer(&blitter, Slot::DestinationDepth, 8, 2, None);
            assert!(!blitter.complete(0x8000));
            if !hit || background != 0 {
                assert_eq!(blitter.action(), Action::Tick);
                assert!(!blitter.complete(0));
                expect_transfer(
                    &blitter,
                    Slot::Colour,
                    0,
                    2,
                    Some(if hit { 0x4242 } else { 0x99aa }),
                );
            } else {
                assert_eq!(blitter.action(), Action::Tick);
            }
            assert!(!blitter.complete(0));
            assert_eq!(blitter.status(), 0x1400);
            if hit {
                assert_eq!(blitter.action(), Action::Tick);
            } else {
                expect_transfer(&blitter, Slot::DepthWrite, 8, 2, Some(u64::from(source)));
            }
            assert!(blitter.complete(0));
        }
    }
}

#[test]
fn preloaded_depth_alignment_shifts_in_fraction_on_a_source_colour_read() {
    let mut blitter = Blitter::default();
    write(&mut blitter, 0x04, CRY | (1 << 6));
    write(&mut blitter, 0x0c, 1);
    write(&mut blitter, 0x28, CRY);
    write(&mut blitter, 0x3c, 0x1_0003);
    write(&mut blitter, 0x58, 0x3333_4444);
    write(&mut blitter, 0x5c, 0x1111_2222);
    write(&mut blitter, 0x60, 0x0000_abcd);
    write(&mut blitter, 0x50, 0xeeee_ffff);
    write(&mut blitter, 0x54, 0xcccc_dddd);
    write(&mut blitter, 0x38, COPY | DSTWRZ);
    expect_transfer(&blitter, Slot::Source, 0, 8, None);
    assert!(!blitter.complete(0x1234_5678_9abc_def0));
    expect_transfer(&blitter, Slot::Destination, 0, 8, None);
    assert!(!blitter.complete(0x0102_0304_0506_0708));
    assert!(!blitter.complete(0)); // turnaround
    expect_transfer(&blitter, Slot::Colour, 0, 8, Some(0x0102_1234_5678_9abc));
    assert!(!blitter.complete(0));
    expect_transfer(
        &blitter,
        Slot::DepthWrite,
        8,
        8,
        Some(0xcccc_1111_2222_3333),
    );
    assert!(blitter.complete(0));
}

#[test]
fn gouraud_depth_saturates_words_and_keeps_wrapping_fractions() {
    // Both endpoints saturate while the fraction wraps. The first and third
    // lanes separate the signed gradient from its carry.
    for (gradient, expected) in [
        (0x0001_8000, 0x1236_ffff_8001_0001),
        (0xffff_8000, 0x1234_fffe_7fff_0000),
    ] {
        let mut blitter = Blitter::default();
        write(&mut blitter, 0x04, CRY | (1 << 6));
        write(&mut blitter, 0x3c, 0x1_0008);
        for (reg, value) in [
            (0x8c, 0x0000_0000),
            (0x90, 0x8000_0000),
            (0x94, 0xffff_0000),
            (0x98, 0x1234_8000),
        ] {
            write(&mut blitter, reg, value);
        }
        write(&mut blitter, 0x74, gradient);
        write(&mut blitter, 0x38, PATTERN | DSTWRZ | GOURZ);
        expect_transfer(&blitter, Slot::Colour, 0, 8, Some(0));
        assert!(!blitter.complete(0));
        expect_transfer(
            &blitter,
            Slot::DepthWrite,
            8,
            8,
            Some(0x1234_ffff_8000_0000),
        );
        let words = blitter.image();
        assert_eq!(Blitter::from_image(&words), Some(blitter));
        // Mutations of the continuation cannot manufacture unsupported slots,
        // hide a queued payload, or carry a pending write into another phase.
        for (index, value) in [(45, PATTERN | GOURZ), (73, 0), (73, 4), (70, 5 << 8)] {
            let mut changed = words;
            changed[index] = value;
            assert!(Blitter::from_image(&changed).is_none());
        }
        assert!(!blitter.complete(0));
        assert!(!blitter.complete(0));
        expect_transfer(&blitter, Slot::DepthWrite, 16, 8, Some(expected));
        assert!(blitter.complete(0));
    }
}

const CMPDST: u32 = 1 << 25;
const BCOMPEN: u32 = 1 << 26;
const DCOMPEN: u32 = 1 << 27;
const BUSHI: u32 = 1 << 29;

#[test]
fn pixel_font_reads_one_unaligned_byte_and_tests_post_decrement_bits() {
    let mut blitter = Blitter::default();
    write(&mut blitter, 0x04, CRY | PIXEL);
    write(&mut blitter, 0x24, 0x100);
    write(&mut blitter, 0x28, FLAGS | (2 << 16));
    write(&mut blitter, 0x30, 3);
    write(&mut blitter, 0x3c, 0x1_0008);
    write(&mut blitter, 0x68, 0x9abc);
    write(&mut blitter, 0x38, PATTERN | BCOMPEN | (1 << 2));

    expect_transfer(&blitter, Slot::ExtraSource, 0x103, 1, None);
    assert!(!blitter.complete(0xa5));
    assert_eq!(blitter.action(), Action::Tick); // read-to-write
    assert!(!blitter.complete(0));
    for pixel in 0..8 {
        if [0, 2, 5, 7].contains(&pixel) {
            expect_transfer(&blitter, Slot::Colour, 2 * pixel, 2, Some(0x9abc));
        } else {
            assert_eq!(blitter.action(), Action::Tick);
        }
        assert_eq!(blitter.complete(0), pixel == 7);
    }
    assert_eq!(blitter.read_word(0x06), 8);
    assert_eq!(blitter.read_word(0x2e), 3);
    assert_eq!(blitter.unsupported(), None);
}

#[test]
fn phrase_font_uses_shifted_high_byte_and_reads_merge_background() {
    let mut blitter = Blitter::default();
    write(&mut blitter, 0x04, FLAGS);
    write(&mut blitter, 0x0c, 2);
    write(&mut blitter, 0x24, 0x100);
    write(&mut blitter, 0x28, FLAGS);
    write(&mut blitter, 0x30, 1);
    write(&mut blitter, 0x3c, 0x1_0006);
    write(&mut blitter, 0x68, 0xa4a5_a6a7);
    write(&mut blitter, 0x6c, 0xa0a1_a2a3);
    write(&mut blitter, 0x38, PATTERN | BCOMPEN | (1 << 2));

    expect_transfer(&blitter, Slot::ExtraSource, 0x101, 8, None);
    assert!(!blitter.complete(0xb400_0000_0000_00ff));
    assert_eq!(Blitter::from_image(&blitter.image()), Some(blitter));
    expect_transfer(&blitter, Slot::Destination, 0, 8, None);
    assert!(!blitter.complete(0xb0b1_b2b3_b4b5_b6b7));
    assert_eq!(blitter.action(), Action::Tick);
    assert!(!blitter.complete(0));
    expect_transfer(&blitter, Slot::Colour, 0, 8, Some(0xb0b1_a2b3_a4a5_b6a7));
    assert!(blitter.complete(0));
}

#[test]
fn phrase_data_compare_combines_mixed_zero_key_bytes_and_z_lanes() {
    let mut blitter = Blitter::default();
    write(&mut blitter, 0x04, CRY | (1 << 6));
    write(&mut blitter, 0x3c, 0x1_0004);
    write(&mut blitter, 0x40, 0x5600_789b);
    write(&mut blitter, 0x44, 0x0034_ff56);
    write(&mut blitter, 0x68, 0x5678_789a);
    write(&mut blitter, 0x6c, 0x1234_3456);
    write(&mut blitter, 0x58, 0x3000_4000);
    write(&mut blitter, 0x5c, 0x1000_2000);
    write(&mut blitter, 0x50, 0x3333_4444);
    write(&mut blitter, 0x54, 0x1111_2000);
    write(&mut blitter, 0x38, PATTERN | DCOMPEN | Z_EQUAL | DSTWRZ);

    expect_transfer(&blitter, Slot::Destination, 0, 8, None);
    assert!(!blitter.complete(0xb0b1_b2b3_b4b5_b6b7));
    assert_eq!(blitter.action(), Action::Tick);
    assert!(!blitter.complete(0));
    expect_transfer(&blitter, Slot::Colour, 0, 8, Some(0xb0b1_b2b3_b4b5_789a));
    assert!(!blitter.complete(0));
    expect_transfer(
        &blitter,
        Slot::DepthWrite,
        8,
        8,
        Some(0x1111_2000_3333_4000),
    );
    assert!(blitter.complete(0));
}

#[test]
fn data_compare_uses_unshaded_source_or_true_destination_equality() {
    for (control, source, destination, expected) in [
        (0, 0x44, 0x73, 0x73), // Unshaded source matches, despite the +1 shade.
        (CMPDST, 0, 0, 1),     // Destination zero is not a wildcard.
        (CMPDST, 0x10, 0x44, 0x44),
    ] {
        let mut blitter = Blitter::default();
        write(&mut blitter, 0x04, FLAGS | PIXEL);
        write(&mut blitter, 0x3c, 0x1_0001);
        write(&mut blitter, 0x40, source);
        write(&mut blitter, 0x68, 0x44);
        write(&mut blitter, 0x70, 0x1_0000);
        write(
            &mut blitter,
            0x38,
            (COPY & !1) | DCOMPEN | control | BKGWREN | (1 << 30) | 8,
        );
        expect_transfer(&blitter, Slot::Destination, 0, 1, None);
        assert!(!blitter.complete(destination));
        assert_eq!(blitter.action(), Action::Tick);
        assert!(!blitter.complete(0));
        expect_transfer(&blitter, Slot::Colour, 0, 1, Some(expected));
        assert!(blitter.complete(0));
    }
}

#[test]
fn dsta2_uses_destination_x_for_a1_right_clip_mask_only_when_enabled() {
    for clip in [0, 1 << 6] {
        let mut blitter = Blitter::default();
        write(&mut blitter, 0x04, FLAGS);
        write(&mut blitter, 0x08, 0x1_000b);
        write(&mut blitter, 0x0c, 1);
        write(&mut blitter, 0x24, 0x100);
        write(&mut blitter, 0x28, FLAGS);
        write(&mut blitter, 0x30, 8);
        write(&mut blitter, 0x3c, 0x1_0008);
        write(&mut blitter, 0x48, 0xb4b5_b6b7);
        write(&mut blitter, 0x4c, 0xb0b1_b2b3);
        write(&mut blitter, 0x68, 0xa4a5_a6a7);
        write(&mut blitter, 0x6c, 0xa0a1_a2a3);
        write(&mut blitter, 0x38, PATTERN | BKGWREN | (1 << 11) | clip);

        let expected = if clip == 0 {
            0xa0a1_a2a3_a4a5_a6a7
        } else {
            0xa0a1_a2b3_b4b5_b6b7
        };
        expect_transfer(&blitter, Slot::Colour, 0x108, 8, Some(expected));
        assert!(blitter.complete(0));
    }
}

#[test]
fn collision_strobes_hold_or_retire_one_slot_with_abort_priority() {
    for compare in [BCOMPEN, DCOMPEN, Z_EQUAL] {
        let mut blitter = Blitter::default();
        write(&mut blitter, 0x04, CRY | PIXEL);
        write(&mut blitter, 0x0c, 1);
        write(&mut blitter, 0x3c, 0x1_0001);
        write(&mut blitter, 0x78, 4);
        write(&mut blitter, 0x38, PATTERN | compare | DSTWRZ);
        assert_eq!(blitter.action(), Action::Tick);
        assert!(!blitter.complete(0));
        assert_eq!(blitter.action(), Action::Stopped);
        assert_eq!(blitter.status(), 0x1_1202);
        assert_eq!(blitter.read_word(0x06), 1);

        // A byte write to the upper lane cannot strobe the low controls.
        blitter.write_word(0x7a, 7, 0xff00, true);
        assert_eq!(blitter.action(), Action::Stopped);
        write(&mut blitter, 0x0c, 0x5555);
        write(&mut blitter, 0x40, 0xffff);
        write(&mut blitter, 0x38, PATTERN | BKGWREN);
        assert_eq!(blitter.read_word(0x06), 1);
        assert_eq!(blitter.read_word(0x0e), 0x5555);
        assert_eq!(blitter.action(), Action::Stopped);
        assert!(!blitter.complete(0));

        let mut aborted = blitter;
        aborted.write_word(0x7a, 7, 0x00ff, true);
        assert_eq!(aborted.status(), 0x805);
        assert_eq!(aborted.read_word(0x06), 1);

        blitter.write_word(0x7a, 5, 0x00ff, true);
        assert_eq!(blitter.status(), 0x1_1200);
        assert_eq!(Blitter::from_image(&blitter.image()), Some(blitter));
        assert_eq!(blitter.action(), Action::Tick);
        assert!(!blitter.complete(0));
        assert_eq!(blitter.status(), 0x1400);
        assert_eq!(blitter.action(), Action::Tick);
        assert!(blitter.complete(0));
        assert_eq!(blitter.read_word(0x06), 2);
        assert_eq!(blitter.read_word(0x42), 0xffff);
    }
}

#[test]
fn collision_gate_requires_unit_x_add_and_compare_without_background() {
    for (flags, control) in [
        (FLAGS | PIXEL, 1 << 6), // Clipping alone.
        (FLAGS | PIXEL, BCOMPEN | BKGWREN),
        (FLAGS | (2 << 16), BCOMPEN), // Holding X is not XADD = 1.
        (FLAGS, BCOMPEN),             // Phrase mode.
    ] {
        let mut blitter = Blitter::default();
        write(&mut blitter, 0x04, flags);
        write(&mut blitter, 0x3c, 0x1_0008);
        write(&mut blitter, 0x78, 4);
        write(&mut blitter, 0x38, PATTERN | control);
        for _ in 0..8 {
            assert_ne!(blitter.action(), Action::Stopped);
            blitter.complete(0);
        }
        assert_eq!(blitter.action(), Action::Idle);
    }
}

#[test]
fn stopped_image_rejects_noncanonical_controls_phase_and_operands() {
    let mut blitter = Blitter::default();
    write(&mut blitter, 0x04, FLAGS | PIXEL);
    write(&mut blitter, 0x3c, 0x1_0002);
    write(&mut blitter, 0x78, 4);
    write(&mut blitter, 0x38, PATTERN | BCOMPEN);
    assert!(!blitter.complete(0));
    write(&mut blitter, 0x78, 0); // STOPEN is live and can clear while stopped.
    let words = blitter.image();
    assert_eq!(Blitter::from_image(&words), Some(blitter));
    for (index, value) in [
        (30, 1),     // Stored resume strobe.
        (32, FLAGS), // Phrase destination in stopped phase.
        (45, PATTERN | BKGWREN | BCOMPEN),
        (65, 2),             // Selected bit is now set.
        (70, (13 << 8) | 1), // Pixel shift without SRCEN.
        (70, 15 << 8),       // Reserved phase.
        (73, 1),             // Pending Z metadata while stopped.
    ] {
        let mut mutated = words;
        mutated[index] = value;
        assert!(Blitter::from_image(&mutated).is_none());
    }
}

#[test]
fn priority_and_active_operands_remain_latched_until_writeback() {
    let mut blitter = Blitter::default();
    write(&mut blitter, 0x04, FLAGS | PIXEL);
    write(&mut blitter, 0x3c, 0x1_0002);
    write(&mut blitter, 0x68, 0x55);
    write(&mut blitter, 0x38, PATTERN | BUSHI);

    write(&mut blitter, 0x38, PATTERN);
    write(&mut blitter, 0x88, 0x12_3456);
    write(&mut blitter, 0x68, 0x66);
    write(&mut blitter, 0x3c, 0x1_0001);
    write(&mut blitter, 0x00, 0x100);
    assert!(blitter.bushi());
    for x in 0..2 {
        expect_transfer(&blitter, Slot::Colour, x, 1, Some(0x55));
        assert_eq!(blitter.complete(0), x == 1);
    }

    assert_eq!(blitter.read_word(0x8a), 0x3456);
    assert_eq!(blitter.action(), Action::Idle);
    write(&mut blitter, 0x38, PATTERN);
    assert!(!blitter.bushi());
    expect_transfer(&blitter, Slot::Colour, 0x102, 1, Some(0x66));
    assert!(blitter.complete(0));
}
