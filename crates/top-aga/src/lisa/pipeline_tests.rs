// SPDX-License-Identifier: MPL-2.0
//! Unit tests for Lisa's R-5 register-to-pixel pipeline delays (ticket L-12).

extern crate std;

use std::vec::Vec;

use super::chip::Lisa;
use super::pipeline::{
    CAPACITY, DELAY_BPL_DATA, DELAY_BPL1_PLANES, DELAY_BPL1_SPRITES, DELAY_BPLAM, DELAY_BPLCON,
    DELAY_COLOR, DELAY_DIW, DELAY_EHB, DELAY_FMODE, DELAY_LINE_RESET, DELAY_SPRITE_ARM,
    DELAY_SPRITE_BANK, DELAY_SPRITE_DATA, DELAY_SPRITE_POS, PipelineEntry, WriteKind,
};
use super::shift;
use super::*;
use crate::regs::{Reg, SpriteField};
use crate::sprites::SSCAN2;

/// Steps `count` super-high-resolution pixels and returns their 24-bit colours.
fn sample(lisa: &mut Lisa, count: usize) -> Vec<u32> {
    (0..count).map(|_| lisa.step_pixel()).collect()
}

/// Steps enough pixels for every pending write in `lisa` to retire.
fn settle(lisa: &mut Lisa) {
    for _ in 0..=usize::from(DELAY_EHB) {
        lisa.step_pixel();
    }
    assert!(lisa.pipeline.is_empty());
}

/// Encodes horizontal `SPRxPOS` and `SPRxCTL` fields for a super-high-res pixel.
fn sprite_pos_ctl(position: u16) -> (u16, u16) {
    let control = ((position >> 2) & 1) | ((position & 3) << 3);
    (position >> 3, control)
}

#[test]
fn color_write_takes_effect_at_delay_10_and_honors_preceding_bplcon3() {
    let mut lisa = Lisa::new();

    // Slot 0: write high half of COLOR00 (bank 0, LOCT = 0).
    lisa.write(Reg::color(0), 0x0123);
    assert_eq!(lisa.palette.rgb(0), 0x0011_2233);
    assert_eq!(lisa.visible_rgb(0), 0);
    let mut pixels = lisa.step_slot().to_vec();

    // Slot 1: set LOCT for the colour clock before the low-half write.
    lisa.write(Reg::BPLCON3, BPLCON3_RESET | LOCT);
    pixels.extend_from_slice(&lisa.step_slot());

    // Slot 2: write low half of COLOR00 (uses LOCT from slot 1).
    lisa.write(Reg::color(0), 0x0456);
    assert_eq!(lisa.palette.rgb(0), 0x0014_2536);
    pixels.extend_from_slice(&lisa.step_slot());
    pixels.extend_from_slice(&lisa.step_slot());

    // Pixels 0..10: pre-write black; 10..26: doubled high half; 26..32: 24-bit.
    assert!(pixels[..usize::from(DELAY_COLOR)].iter().all(|&c| c == 0));
    assert!(
        pixels[usize::from(DELAY_COLOR)..16 + usize::from(DELAY_COLOR)]
            .iter()
            .all(|&c| c == 0x0011_2233)
    );
    assert!(
        pixels[16 + usize::from(DELAY_COLOR)..]
            .iter()
            .all(|&c| c == 0x0014_2536)
    );

    // Back-to-back writes to the same COLOR00 on consecutive slots keep FIFO order.
    lisa.write(Reg::BPLCON3, BPLCON3_RESET);
    settle(&mut lisa);
    lisa.write(Reg::color(0), 0x0F00);
    let mut back_to_back = lisa.step_slot().to_vec();
    lisa.write(Reg::color(0), 0x00F0);
    back_to_back.extend_from_slice(&lisa.step_slot());
    back_to_back.extend_from_slice(&lisa.step_slot());
    assert!(back_to_back[..10].iter().all(|&c| c == 0x0014_2536));
    assert!(back_to_back[10..18].iter().all(|&c| c == 0x00FF_0000));
    assert!(back_to_back[18..].iter().all(|&c| c == 0x0000_FF00));

    // Preceding BPLCON2 RDRAM blocks a COLORxx write in the next slot.
    lisa.write(Reg::BPLCON2, RDRAM);
    lisa.step_slot();
    lisa.write(Reg::color(0), 0x000F);
    let blocked = sample(&mut lisa, 16);
    assert!(blocked.iter().all(|&c| c == 0x0000_FF00));
    assert_eq!(lisa.palette.rgb(0), 0x0000_FF00);
    assert_eq!(lisa.read(Reg::color(0)), Some(0x00F0));
}

#[test]
fn bplcon4_splits_sprite_bank_at_delay_6_and_bplam_at_delay_14() {
    let mut lisa = Lisa::new();
    // Palette: entry 0x01 (plane without BPLAM), 0x41 (plane with BPLAM=0x40),
    // 0x11 (sprite 0 bank 1, pixel 1), 0x21 (sprite 0 bank 2, pixel 1).
    lisa.palette.entry[0x01] = 0x0010_0001;
    lisa.palette.entry[0x41] = 0x0020_0041;
    lisa.palette.entry[0x11] = 0x0030_0011;
    lisa.palette.entry[0x21] = 0x0040_0021;

    // 1. Sprite bank changes at exact delay 6 while BPLAM waits until delay 14.
    lisa.write(Reg::BPLCON0, 0x1000);
    lisa.write(Reg::BPLCON2, 4 << 3); // all sprites in front of playfield
    lisa.write(Reg::BPLCON3, BPLCON3_RESET | BRDSPRT);
    lisa.write(Reg::DIWSTRT, 0x2C00);
    lisa.write(Reg::DIWSTOP, 0x2CFF);
    lisa.write(Reg::BPLCON4, 0x0011);
    settle(&mut lisa);
    lisa.window.open = true;
    lisa.window.planes = true;
    lisa.window.sprites = true;
    // Arm sprite 0 directly so it continuously emits pixel 1 across the window.
    lisa.sprites.shifter_a[0] = u64::MAX;
    lisa.sprites.delay = 0x0001_0001_0001_0001;
    lisa.shifters.shifter[0] = u64::MAX;
    lisa.shifters.delay = 0x0101_0101;

    lisa.write(Reg::BPLCON4, 0x4021);
    let sprite_pixels = sample(&mut lisa, 16);
    assert!(
        sprite_pixels[..usize::from(DELAY_SPRITE_BANK)]
            .iter()
            .all(|&c| c == 0x0030_0011)
    );
    assert!(
        sprite_pixels[usize::from(DELAY_SPRITE_BANK)..]
            .iter()
            .all(|&c| c == 0x0040_0021)
    );
    assert_eq!(lisa.control[4], 0x4021);

    // 2. Without a sprite covering the playfield, BPLAM flips at exact delay 14.
    lisa.sprites.shifter_a[0] = 0;
    lisa.sprites.delay = 0;
    lisa.shifters.shifter[0] = u64::MAX;
    lisa.shifters.delay = 0x0101_0101;
    lisa.write(Reg::BPLCON4, 0x0011);
    settle(&mut lisa);
    lisa.shifters.shifter[0] = u64::MAX;
    lisa.shifters.delay = 0x0101_0101;

    lisa.write(Reg::BPLCON4, 0x4021);
    let plane_pixels = sample(&mut lisa, 20);
    assert!(
        plane_pixels[..usize::from(DELAY_BPLAM)]
            .iter()
            .all(|&c| c == 0x0010_0001)
    );
    assert!(
        plane_pixels[usize::from(DELAY_BPLAM)..]
            .iter()
            .all(|&c| c == 0x0020_0041)
    );

    // 3. Back-to-back BPLCON4 writes 1 slot apart tie at pixel 14 in FIFO order.
    lisa.write(Reg::BPLCON4, 0x1122);
    lisa.step_slot();
    lisa.write(Reg::BPLCON4, 0x3344);
    sample(&mut lisa, 6);
    assert_eq!(lisa.control[4], 0x4022);
    lisa.step_pixel(); // pixel 14 from write 1, pixel 6 from write 2
    assert_eq!(lisa.control[4], 0x1144);
    sample(&mut lisa, 8);
    assert_eq!(lisa.control[4], 0x3344);
}

#[test]
fn bpl1dat_enables_sprites_at_8_planes_at_14_and_copies_holding_at_16() {
    let mut lisa = Lisa::new();
    lisa.palette.entry[0] = 0x0011_1111; // border / background
    lisa.palette.entry[1] = 0x0022_2222; // plane 1
    lisa.palette.entry[0x11] = 0x0033_3333; // sprite 0
    lisa.write(Reg::BPLCON0, 0x1000);
    lisa.write(Reg::BPLCON2, 0); // sprites behind playfield
    settle(&mut lisa);
    lisa.window.open = true;
    lisa.window.planes = false;
    lisa.window.sprites = false;
    // Keep sprite 0 and shifter 0 emitting pixel 1 so view.sprites / view.planes show directly.
    lisa.sprites.shifter_a[0] = u64::MAX;
    lisa.sprites.delay = 0x0001_0001_0001_0001;
    lisa.shifters.shifter[0] = u64::MAX;
    lisa.shifters.delay = 0x0101_0101;
    lisa.shifters.data[1] = 0xAAAA_0000_0000_0000;
    lisa.shifters.holding = [0; 8];
    lisa.counter = 0x104; // not aligned with period 64 so holding stays visible

    lisa.plane_data(0, 0x5555_0000_0000_0000);
    let mut shown = Vec::new();
    for pixel in 0..20 {
        shown.push(lisa.step_pixel());
        assert_eq!(
            lisa.window.sprites,
            pixel >= usize::from(DELAY_BPL1_SPRITES),
            "sprites enable at pixel {pixel}"
        );
        assert_eq!(
            lisa.window.planes,
            pixel >= usize::from(DELAY_BPL1_PLANES),
            "planes enable at pixel {pixel}"
        );
        let copied = lisa.shifters.holding[0] == 0x5555_0000_0000_0000
            && lisa.shifters.holding[1] == 0xAAAA_0000_0000_0000;
        assert_eq!(
            copied,
            pixel >= usize::from(DELAY_BPL_DATA),
            "holding copy at pixel {pixel}"
        );
    }
    // 0..8 border; 8..14 sprite visible (planes still off); 14.. playfield covers sprite.
    assert!(shown[..8].iter().all(|&c| c == 0x0011_1111));
    assert!(shown[8..14].iter().all(|&c| c == 0x0033_3333));
    assert!(shown[14..].iter().all(|&c| c == 0x0022_2222));
}

#[test]
fn back_to_back_bitplane_blocks_do_not_corrupt_previous_bpl1dat_copy() {
    let mut lisa = Lisa::new();
    lisa.write(Reg::BPLCON0, BPU3);
    settle(&mut lisa);
    lisa.counter = 0x104; // avoid shifter reload during the check

    // Block 1: BPL8DAT in slot $38, ..., BPL1DAT in slot $3F.
    lisa.plane_data(7, 0x1111_0000_0000_0000);
    for _ in 0..7 {
        lisa.step_slot();
    }
    lisa.plane_data(0, 0x2222_0000_0000_0000);
    lisa.step_slot();

    // Block 2 begins immediately in slot $40 with a new BPL8DAT while block 1's
    // BPL1DAT is still 8 pixels short of its delay-16 holding copy.
    lisa.plane_data(7, 0x9999_0000_0000_0000);
    lisa.step_slot();
    assert_eq!(lisa.shifters.holding[7], 0);

    // Slot $41 pixel 0 (delay 16 from $3F): block 1 copies its own BPL8DAT.
    lisa.step_pixel();
    assert_eq!(lisa.shifters.holding[0], 0x2222_0000_0000_0000);
    assert_eq!(lisa.shifters.holding[7], 0x1111_0000_0000_0000);
    assert_eq!(lisa.shifters.data[7], 0x1111_0000_0000_0000);

    // Slot $42 pixel 0 (delay 16 from $40): block 2's BPL8DAT lands in data[7].
    sample(&mut lisa, 8);
    assert_eq!(lisa.shifters.data[7], 0x9999_0000_0000_0000);
    assert_eq!(lisa.shifters.holding[7], 0x1111_0000_0000_0000);
}

#[test]
fn sprite_data_at_6_position_and_ctl_at_14_and_arm_at_16() {
    let mut lisa = Lisa::new();
    let (pos, ctl) = sprite_pos_ctl(0x123);

    // SPR0POS / SPR0CTL take effect at exact delay 14 (including disarming).
    lisa.sprites.armed = 1;
    lisa.write(Reg::sprite(0, SpriteField::Position), pos);
    lisa.write(Reg::sprite(0, SpriteField::Control), ctl | 0x0080);
    for pixel in 0..16 {
        lisa.step_pixel();
        let active = pixel >= usize::from(DELAY_SPRITE_POS);
        assert_eq!(lisa.sprites.position[0] == 0x123, active, "pos {pixel}");
        assert_eq!(lisa.sprites.attached == 1, active, "attached {pixel}");
        assert_eq!(lisa.sprites.armed == 0, active, "disarm {pixel}");
    }

    // SPR0DATA latches pattern at exact delay 6 and arms at exact delay 16.
    lisa.sprite_data(0, false, 0xAAAA_0000_0000_0000);
    lisa.sprite_data(0, true, 0x5555_0000_0000_0000);
    for pixel in 0..18 {
        lisa.step_pixel();
        assert_eq!(
            lisa.sprites.data_a[0] == 0xAAAA_0000_0000_0000,
            pixel >= usize::from(DELAY_SPRITE_DATA),
            "data_a {pixel}"
        );
        assert_eq!(
            lisa.sprites.data_b[0] == 0x5555_0000_0000_0000,
            pixel >= usize::from(DELAY_SPRITE_DATA),
            "data_b {pixel}"
        );
        assert_eq!(
            lisa.sprites.armed == 1,
            pixel >= usize::from(DELAY_SPRITE_ARM),
            "arm {pixel}"
        );
    }

    // FIFO tie: FMODE written in slot c (delay 14) applies before SPR1DATA written
    // in slot c + 1 (delay 6), so the 16-bit word repeats across 32 bits.
    lisa.write(Reg::FMODE, SPR32);
    lisa.step_slot();
    lisa.write(Reg::sprite(1, SpriteField::DataA), 0x1234);
    sample(&mut lisa, usize::from(DELAY_SPRITE_DATA));
    assert_eq!(lisa.fmode, 0);
    assert_eq!(lisa.sprites.data_a[1], 0);
    lisa.step_pixel(); // c*8 + 14 == (c+1)*8 + 6
    assert_eq!(lisa.fmode, SPR32);
    assert_eq!(lisa.sprites.data_a[1], 0x1234_1234_0000_0000);
    assert_eq!(lisa.sprites.armed & 2, 0);
    sample(&mut lisa, usize::from(DELAY_SPRITE_ARM - DELAY_SPRITE_DATA));
    assert_eq!(lisa.sprites.armed & 2, 2);
}

#[test]
fn bplcon0_to_3_and_diw_take_effect_at_delay_16() {
    let mut lisa = Lisa::new();
    lisa.write(Reg::BPLCON0, 0x1000 | HIRES | ECSENA);
    lisa.write(Reg::BPLCON1, 0x0044);
    lisa.write(Reg::BPLCON2, PF2PRI | (3 << 3) | 2);
    lisa.write(Reg::BPLCON3, BPLCON3_RESET | BRDRBLNK);
    lisa.write(Reg::DIWSTRT, 0x2C81);
    lisa.write(Reg::DIWSTOP, 0x2CC1);
    lisa.write(Reg::DIWHIGH, 0x2018);

    // Still at reset values through pixel 15.
    sample(&mut lisa, usize::from(DELAY_BPLCON));
    assert_eq!(lisa.control[0], 0);
    assert_eq!(lisa.control[1], 0);
    assert_eq!(lisa.control[2], 0);
    assert_eq!(lisa.control[3], BPLCON3_RESET);
    assert_eq!((lisa.window.start, lisa.window.stop), (0, 0));

    // All land together on pixel 16.
    lisa.step_pixel();
    assert_eq!(lisa.control[0], 0x1000 | HIRES | ECSENA);
    assert_eq!(lisa.control[1], 0x0044);
    assert_eq!(lisa.control[2], PF2PRI | (3 << 3) | 2);
    assert_eq!(lisa.control[3], BPLCON3_RESET | BRDRBLNK);
    assert_eq!(
        (lisa.window.start, lisa.window.stop),
        (0x81 * 4 + 3, 0x1C1 * 4)
    );
    assert_eq!(DELAY_BPLCON, DELAY_DIW);
}

#[test]
fn ehb_changes_at_delay_18_two_pixels_after_bplcon0_and_bplcon2() {
    let mut lisa = Lisa::new();
    lisa.palette.entry[0x01] = 0x0080_4020; // halved -> 0x0040_2010
    lisa.palette.entry[0x21] = 0x00EE_DDCC; // indexed entry 33
    lisa.write(Reg::BPLCON0, 0x6000);
    lisa.write(Reg::BPLCON2, 0);
    settle(&mut lisa);
    assert!(lisa.ehb());

    let prime_pixel = |lisa: &mut Lisa| {
        lisa.window.open = true;
        lisa.window.planes = true;
        lisa.shifters.shifter = [0; 8];
        lisa.shifters.shifter[0] = u64::MAX;
        lisa.shifters.shifter[5] = u64::MAX;
        lisa.shifters.delay = 0x2121_2121;
    };

    // 1. BPLCON2 sets KILLEHB: PF2PRI applies at 16, EHB turns off at 18.
    prime_pixel(&mut lisa);
    lisa.write(Reg::BPLCON2, KILLEHB | PF2PRI);
    let mut shown = Vec::new();
    for pixel in 0..22 {
        shown.push(lisa.step_pixel());
        assert_eq!(
            lisa.control[2] & PF2PRI != 0,
            pixel >= usize::from(DELAY_BPLCON),
            "pf2pri at {pixel}"
        );
        assert_eq!(
            lisa.ehb(),
            pixel < usize::from(DELAY_EHB),
            "ehb off at {pixel}"
        );
    }
    assert!(shown[..18].iter().all(|&c| c == 0x0040_2010));
    assert!(shown[18..].iter().all(|&c| c == 0x00EE_DDCC));

    // 2. BPLCON2 clears KILLEHB: EHB turns back on at exact pixel 18.
    prime_pixel(&mut lisa);
    lisa.write(Reg::BPLCON2, 0);
    let shown = sample(&mut lisa, 22);
    assert!(shown[..18].iter().all(|&c| c == 0x00EE_DDCC));
    assert!(shown[18..].iter().all(|&c| c == 0x0040_2010));

    // 3. BPLCON0 changes 6 -> 5 planes: control[0] at 16, EHB off at 18.
    prime_pixel(&mut lisa);
    lisa.write(Reg::BPLCON0, 0x5000);
    let shown = sample(&mut lisa, 22);
    assert!(shown[..18].iter().all(|&c| c == 0x0040_2010));
    assert!(shown[18..].iter().all(|&c| c == 0x00EE_DDCC));

    // 4. BPLCON0 changes 5 -> 6 planes: control[0] at 16, EHB on at 18.
    prime_pixel(&mut lisa);
    lisa.write(Reg::BPLCON0, 0x6000);
    let shown = sample(&mut lisa, 22);
    assert!(shown[..18].iter().all(|&c| c == 0x00EE_DDCC));
    assert!(shown[18..].iter().all(|&c| c == 0x0040_2010));

    // 5. Leaving HAM6 for 6-plane EHB: HAM stops at 16 (Indexed at 16..17), EHB on at 18.
    lisa.write(Reg::BPLCON0, 0x6000 | HAM);
    settle(&mut lisa);
    assert!(!lisa.ehb());
    prime_pixel(&mut lisa);
    lisa.held = 0x0000_0000;
    lisa.write(Reg::BPLCON0, 0x6000);
    let shown = sample(&mut lisa, 22);
    // In HAM6, pixel 0x21 has code 2 (modify red to 0x11) -> 0x0011_0000.
    assert!(shown[..16].iter().all(|&c| c == 0x0011_0000));
    assert_eq!(&shown[16..18], &[0x00EE_DDCC, 0x00EE_DDCC]);
    assert!(shown[18..].iter().all(|&c| c == 0x0040_2010));
}

#[test]
fn fmode_delay_14_and_bitplane_width_waits_for_next_bpl1dat() {
    let mut lisa = Lisa::new();
    lisa.write(Reg::FMODE, BPL32 | SPR32 | SSCAN2);
    sample(&mut lisa, usize::from(DELAY_FMODE));
    assert_eq!(lisa.fmode, 0);
    assert_eq!(lisa.shifters.width, 0);
    lisa.step_pixel();
    assert_eq!(lisa.fmode, BPL32 | SPR32 | SSCAN2);
    assert_eq!(lisa.shifters.width, 0);

    // Bit-plane width updates only when the next BPL1DAT reaches delay 16.
    lisa.plane_data(0, 0x8000_0000_0000_0000);
    sample(&mut lisa, usize::from(DELAY_BPL_DATA));
    assert_eq!(lisa.shifters.width, 0);
    lisa.step_pixel();
    assert_eq!(lisa.shifters.width, 1);
}

/// R-5 manual verification check: a line strobe in slot `$E2` resets Lisa's
/// horizontal counter at slot `$03`, and a `DDFSTRT` = `$38` fetch delivering
/// `BPL1DAT` in slot `$3F` puts its first visible pixel at normal `DIWSTRT` = `$81`.
#[test]
fn normal_ddfstrt_38_fetch_lands_first_pixel_at_diwstrt_81() {
    let mut lisa = Lisa::new();
    lisa.palette.entry[0] = 0x0000_0010;
    lisa.palette.entry[1] = 0x00FF_FFFF;
    lisa.write(Reg::BPLCON0, 0x1000);
    lisa.write(Reg::DIWSTRT, 0x2C81);
    lisa.write(Reg::DIWSTOP, 0x2CC1);
    settle(&mut lisa);

    // Line strobe in slot $E2 resets counter to 0 at start of slot $03 (32 SHRES later).
    lisa.write(Reg::STRHOR, 0);
    assert_eq!(lisa.line_reset, 1_u64 << DELAY_LINE_RESET);
    for _ in 0..4 {
        lisa.step_slot();
    }
    assert_eq!(lisa.line_reset, 1);

    // Step slots $03..=$4B, delivering BPL1DAT in slot $3F.
    let mut lit_counters = Vec::new();
    for slot in 0x03_u16..=0x4B {
        if slot == 0x3F {
            lisa.plane_data(0, shift::repeated(0x8001, 0));
        }
        let pixels = lisa.step_slot();
        let base = (slot - 0x03) * 8;
        assert_eq!(lisa.counter, base + 8);
        for (offset, rgb) in pixels.into_iter().enumerate() {
            if rgb == 0x00FF_FFFF {
                lit_counters.push(base + u16::try_from(offset).unwrap());
            }
        }
    }

    // First bit (bit 15) appears at $81 * 4 .. $81 * 4 + 4; last bit (bit 0) at +60..+64.
    let first = 0x81 * 4;
    let expected: Vec<u16> = (first..first + 4).chain(first + 60..first + 64).collect();
    assert_eq!(lit_counters, expected);
}

#[test]
fn overlapping_line_strobes_preserve_every_reset_for_short_programmed_lines() {
    for period in 1_usize..=4 {
        let mut lisa = Lisa::new();
        // STRLONG must not schedule or perturb a line reset.
        lisa.write(Reg::STRLONG, 0);
        assert_eq!(lisa.line_reset, 0);

        let mut resets = 0_usize;
        for slot in 0..20 {
            if slot % period == 0 {
                lisa.write(Reg::STRHOR, 0);
            }
            lisa.window.planes = true;
            lisa.window.sprites = true;
            lisa.step_slot();
            let expect_reset = slot >= 4 && (slot - 4) % period == 0;
            if expect_reset {
                assert_eq!(lisa.counter, 8, "period {period} slot {slot}");
                assert!(!lisa.window.planes && !lisa.window.sprites);
                resets += 1;
            } else {
                assert!(lisa.window.planes && lisa.window.sprites);
            }
        }
        assert_eq!(resets, 16_usize.div_ceil(period), "period {period}");
    }
}

#[test]
fn pipeline_overflow_flushes_oldest_and_validation_rejects_corrupt_entries() {
    let mut lisa = Lisa::new();
    // Push more than CAPACITY nonzero writes without stepping: oldest (1) is
    // flushed rather than silently dropped.
    for value in 1..=u16::try_from(CAPACITY + 1).unwrap() {
        lisa.write(Reg::BPLCON1, value);
    }
    assert_eq!(usize::from(lisa.pipeline.len), CAPACITY);
    assert_eq!(lisa.control[1], 1);
    assert!(lisa.is_valid());
    settle(&mut lisa);
    assert_eq!(lisa.control[1], u16::try_from(CAPACITY + 1).unwrap());

    // Invalid elapsed past max_delay for WriteKind::Color (max 10).
    let mut bad = Lisa::new();
    bad.pipeline.entries[0] = PipelineEntry {
        kind: WriteKind::Color,
        index: 0,
        elapsed: DELAY_COLOR + 1,
        data: 0,
    };
    bad.pipeline.len = 1;
    assert!(!bad.is_valid());

    // Invalid plane index (>= 8).
    let mut bad_plane = Lisa::new();
    bad_plane.pipeline.entries[0] = PipelineEntry::wide(WriteKind::PlaneDma, 8, 0);
    bad_plane.pipeline.len = 1;
    assert!(!bad_plane.is_valid());

    // Non-monotonic FIFO ages (newer entry older than earlier entry).
    let mut bad_order = Lisa::new();
    bad_order.pipeline.entries[0] = PipelineEntry {
        kind: WriteKind::Color,
        index: 0,
        elapsed: 2,
        data: 0,
    };
    bad_order.pipeline.entries[1] = PipelineEntry {
        kind: WriteKind::Color,
        index: 0,
        elapsed: 5,
        data: 0,
    };
    bad_order.pipeline.len = 2;
    assert!(!bad_order.is_valid());

    // Non-canonical trailing entry past len.
    let mut bad_tail = Lisa::new();
    bad_tail.pipeline.entries[1] = PipelineEntry::word(WriteKind::BplCon1, 0, 1);
    assert!(!bad_tail.is_valid());
}
