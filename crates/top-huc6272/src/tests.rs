// SPDX-License-Identifier: MPL-2.0
use super::*;
use top_state::{Pod, Put, StateError};

const LINE: u64 = CLOCKS_PER_LINE as u64;
const DISPLAY: u64 = FIRST_ACTIVE_RASTER as u64 * LINE;
const NOP: u16 = 0x100;

fn select(king: &mut King, reg: u8) {
    assert!(king.write_port(0, u16::from(reg)));
}

fn reg(king: &mut King, reg: u8, value: u16) {
    select(king, reg);
    assert!(king.write_port(4, value));
}

fn wide(king: &mut King, reg_index: u8, high: u16, low: u16) {
    reg(king, reg_index, low);
    assert!(king.write_port(6, high));
}

fn program(king: &mut King, slots: &[(usize, u16)]) {
    reg(king, 0x15, 0);
    reg(king, 0x13, 0);
    for index in 0..BG_PROGRAM_SLOTS {
        reg(
            king,
            0x14,
            slots
                .iter()
                .find(|&&(slot, _)| slot == index)
                .map_or(NOP, |&(_, code)| code),
        );
    }
    reg(king, 0x15, 1);
}

fn put(king: &mut King, page: usize, bank: usize, offset: usize, word: u16) {
    let index = (page * KRAM_BANKS + bank) * KRAM_WORDS_PER_BANK_PAGE + offset;
    assert!(king.kram_mut().set16w(index, word));
}

fn pixel(king: &King, layer: usize, x: usize) -> BgPixel {
    king.bg_layer(layer).unwrap().pixel(x)
}

fn yuv(y: u8, u: u8, v: u8) -> BgPixel {
    BgPixel::Yuv { y, u, v }
}

fn display_end(king: &mut King) {
    king.step(DISPLAY + u64::from(ACTIVE_START) + 1024);
}

#[test]
fn reset_mirrors_byte_lanes_and_readback_aliases() {
    // Measured R10–R15 aliases and reference byte strobes (U-1724).
    let mut king = King::power_on();
    let zero = KramAddress::new(KramPage::Zero, KramBank::A, 0);
    assert_eq!(king.peek_kram(zero), 0xffff);
    select(&mut king, 5);
    assert_eq!(king.read_port(4), Some(8));
    select(&mut king, 7);
    assert_eq!(king.read_port(4), Some(0xff));
    select(&mut king, 0x0a);
    assert_eq!((king.peek_port(4), king.peek_port(6)), (0xffff, 3));
    wide(&mut king, 0x0a, 0xffff, 9);
    assert_eq!((king.peek_port(4), king.peek_port(6)), (8, 3));

    assert!(king.write_port8(0xf8, 0x90));
    assert!(king.write_port8(0xfc, 0x23));
    assert!(king.write_port8(0xfd, 0x41));
    assert_eq!(
        (king.peek_port(0xfe), king.peek_port8(0xfd)),
        (0x4100, 0x41)
    );
    for raw in 0x90..=0x95 {
        select(&mut king, raw);
        assert_eq!(king.peek_port(0xf8), u16::from(raw & 0x7f));
        assert_eq!(king.read_port(4), Some(0x4100));
        assert_eq!(king.read_port(6), Some(0x4100));
    }
    wide(&mut king, 0x0f, 0xffff, 0xffff);
    assert_eq!((king.peek_port(4), king.peek_port(6)), (0x1111, 0));
    reg(&mut king, 0x61, 0xffff);
    assert_eq!(king.peek_port(4), 1);
    put(&mut king, 0, 0, 0, 0x1234);
    king.reset();
    assert_eq!(
        (king.peek_port(0), king.peek_port(4), king.peek_kram(zero)),
        (0, 0, 0xffff)
    );
}

#[test]
fn cpu_kram_strobes_wait_and_preserve_bank_and_page_on_signed_wrap() {
    let mut king = King::power_on();
    reg(&mut king, 0x61, 1);
    // B, page 1, start at zero, step -1. The signed step occupies bits 27:18.
    wide(&mut king, 0x0d, 0x8ffe, 0);
    select(&mut king, 0x0e);
    assert!(king.write_port(4, 0xbeef));
    let end = KramAddress::new(KramPage::One, KramBank::B, 0x1_ffff);
    assert_eq!(king.peek_kram(end.advance(1)), 0xffff);
    assert_eq!(king.peek_port(0), 0x020e);
    assert!(!king.write_port(6, 0xabcd));
    select(&mut king, 0x0d);
    assert_eq!(king.read_port(4), None);
    select(&mut king, 0x38);
    assert!(!king.write_port(4, 0x0100));
    king.step(2);
    assert_eq!(king.peek_kram(end.advance(1)), 0xbeef);
    assert_eq!(king.register_latch(0x0d), 0x8fff_ffff);
    select(&mut king, 0x0e);
    assert!(king.write_port(6, 0x34cd));
    king.step(4);
    assert_eq!(king.peek_kram(end), 0x34cd);
    assert_eq!(king.register_latch(0x0d), 0x8fff_fffe);

    // Independent read pointer, +1, starts at the last word.
    wide(&mut king, 0x0c, 0x8007, 0xffff);
    select(&mut king, 0x0e);
    assert_eq!(king.peek_port(6), 0x34cd);
    assert_eq!(king.read_port8(7), None);
    assert_eq!(king.register_latch(0x0c), 0x8007_ffff);
    king.step(4);
    assert_eq!(king.read_port8(7), Some(0x34));
    assert_eq!(king.register_latch(0x0c), 0x8006_0000);
    assert_eq!(king.read_port(4), None);
    king.step(4);
    assert_eq!(king.read_port(4), Some(0xbeef));

    // Minimum and maximum signed steps preserve page and bank.
    wide(&mut king, 0x0d, 0x8802, 0);
    select(&mut king, 0x0e);
    assert!(king.write_port(4, 0));
    assert_eq!(king.register_latch(0x0d), 0x8803_fe00);
    king.step(4);
    wide(&mut king, 0x0d, 0x87ff, 0xff00);
    select(&mut king, 0x0e);
    assert!(king.write_port(4, 0));
    assert_eq!(king.register_latch(0x0d), 0x87fe_00ff);
}

#[test]
fn kram_geometry_and_engine_pages() {
    let mut king = King::power_on();
    let address = KramAddress::new(KramPage::One, KramBank::B, 0x1_0123);
    put(&mut king, 0, 1, 0x123, 0x0102);
    put(&mut king, 1, 1, 0x1_0123, 0x0304);
    assert_eq!(king.peek_kram(address), 0x0102);
    reg(&mut king, 0x61, 1);
    assert_eq!(king.peek_kram(address), 0x0304);
    reg(&mut king, 0x0f, 0x1011);
    assert_eq!(king.kram_page(KramClient::Rainbow), KramPage::One);
    assert_eq!(king.kram_page(KramClient::SoundBox), KramPage::Zero);
    assert_eq!(king.kram_page(KramClient::Scsi), KramPage::One);
    assert_eq!(address.advance(-0x1_0124).offset(), 0x1_ffff);
}

#[test]
fn irq_peeks_and_independent_source_acknowledgements() {
    let mut king = King::power_on();
    reg(&mut king, 0x40, 2);
    reg(&mut king, 0x44, 1);
    reg(&mut king, 0x08, 3);
    reg(&mut king, 0x0b, 3);
    reg(&mut king, 0x51, 2);
    reg(&mut king, 0x52, 4);
    king.step(LINE - 1);
    assert!(!king.irq_level());
    king.step(1);
    king.capture_subcode(0xf3);
    king.set_scsi_bus(0x45, 0x40);
    king.signal_scsi_irq();
    king.complete_scsi_dma();
    king.signal_sound(0xf);
    assert!(king.irq_level());
    assert_eq!(king.peek_port(0), 0x3c52);
    assert_eq!(king.peek_port(2), 0xf340);
    assert_eq!(king.read_port(2), Some(0xf340));
    assert_eq!(king.read_port8(1), Some(0x3c));
    assert_eq!(king.peek_port(0), 0x2452);
    select(&mut king, 8);
    assert_eq!(king.read_port(4), Some(0xf3));
    assert_eq!(king.peek_port(2), 0x0040);

    select(&mut king, 0x0b);
    assert_eq!(king.peek_port(4), 1);
    assert_eq!(king.read_port(4), Some(1));
    assert_eq!(king.peek_port(0), 0x440b);
    select(&mut king, 0x53);
    assert_eq!(king.read_port(4), Some(15));
    assert_eq!(king.peek_port(0), 0x4053);
    king.set_scsi_bus(0, 0x80);
    select(&mut king, 7);
    assert_eq!(king.read_port(4), Some(0xff));
    assert!(king.irq_level());
    king.set_scsi_bus(0, 0);
    assert!(king.irq_level());
    assert_eq!(king.read_port(4), Some(0xff));
    assert!(!king.irq_level());

    reg(&mut king, 0x44, 2);
    king.step(LINE);
    assert!(king.irq_level());
    reg(&mut king, 0x40, 2);
    assert!(!king.irq_level());

    reg(&mut king, 0x0b, 1);
    king.complete_scsi_dma();
    king.signal_sound(6);
    assert!(!king.irq_level());
    assert_eq!(king.peek_port(4), 1);
    select(&mut king, 0x53);
    assert_eq!(king.peek_port(4), 6);
}

#[test]
fn raster_compare_at_last_field_line_and_wrap() {
    let mut king = King::power_on();
    reg(&mut king, 0x40, 2);
    reg(&mut king, 0x44, 262);
    king.step(262 * LINE);
    assert_eq!((king.raster(), king.line_clock()), (0, 0));
    assert!(!king.irq_level());
    king.set_long_field(true);
    king.step(262 * LINE);
    assert_eq!(king.raster(), 262);
    assert!(king.irq_level());
    king.step(LINE);
    assert_eq!(king.raster(), 0);
}

#[test]
fn microprogram_wrap_nop_bit_and_load_while_stopped() {
    let mut king = King::power_on();
    reg(&mut king, 0x13, 15);
    reg(&mut king, 0x14, 0xffff);
    reg(&mut king, 0x14, 0x67);
    assert_eq!(king.register_latch(0x13), 1);
    assert_eq!(king.debug_view().program[15], 0x1ff);
    assert_eq!(king.debug_view().program[0], 0x67);
    reg(&mut king, 0x15, 1);
    reg(&mut king, 0x14, 0x55);
    assert_eq!(king.register_latch(0x13), 1);
    assert_eq!(king.debug_view().program[1], 0);
}

#[test]
fn all_bitmap_and_block_modes_decode_hand_selected_words() {
    type ModeCase = (u16, &'static [u16], [BgPixel; 2], [BgPixel; 2]);
    let cases: &[ModeCase] = &[
        (
            1,
            &[0x6000],
            [BgPixel::Indexed(1), BgPixel::Indexed(2)],
            [BgPixel::Indexed(0x29), BgPixel::Indexed(0x2a)],
        ),
        (
            2,
            &[0xc400, 0x1234],
            [BgPixel::Indexed(12), BgPixel::Indexed(4)],
            [BgPixel::Indexed(0xac), BgPixel::Indexed(0xa4)],
        ),
        (
            3,
            &[0xe100, 0x1357, 0, 0],
            [BgPixel::Indexed(0xe1), BgPixel::Transparent],
            [BgPixel::Indexed(0xe1), BgPixel::Transparent],
        ),
        (
            4,
            &[0xa53c, 0x00ff, 0, 0, 0, 0, 0, 0],
            [yuv(0xa5, 0x30, 0xc0), BgPixel::Transparent],
            [yuv(0xa5, 0x30, 0xc0), BgPixel::Transparent],
        ),
        (
            5,
            &[0x5172, 0x3c9d, 0, 0, 0, 0, 0, 0],
            [yuv(0x51, 0x3c, 0x9d), yuv(0x72, 0x3c, 0x9d)],
            [yuv(0x51, 0x3c, 0x9d), yuv(0x72, 0x3c, 0x9d)],
        ),
    ];
    for &(mode, words, bitmap, block) in cases {
        for indirect in [false, true] {
            let mut king = King::power_on();
            reg(&mut king, 0x61, 1);
            reg(&mut king, 0x0f, 0x10);
            reg(&mut king, 0x10, mode + if indirect { 8 } else { 0 });
            reg(&mut king, 0x12, 1);
            reg(&mut king, 0x20, 0x81);
            reg(&mut king, 0x21, 2);
            reg(&mut king, 0x2c, 0x45);
            reg(&mut king, 0x31, 9);
            let mut slots = std::vec::Vec::new();
            for (index, &word) in words.iter().enumerate() {
                slots.push((
                    index,
                    u16::try_from(index).unwrap() | if indirect { 8 } else { 0 },
                ));
                // Bitmap row 9 in a 16-pixel screen. Block code 3, tile row 1.
                let row = if indirect { 25 } else { 18 };
                put(&mut king, 1, 0, 2048 + row * words.len() + index, word);
            }
            if indirect {
                // B slot 6 leads the next group's A slot 0 by two dots.
                slots.push((14, 0x10));
                put(&mut king, 1, 1, 1026, 0xa003);
            }
            program(&mut king, &slots);
            display_end(&mut king);
            assert_eq!(
                [pixel(&king, 0, 0), pixel(&king, 0, 1)],
                if indirect { block } else { bitmap },
                "mode {mode}, block {indirect}"
            );
        }
    }
}

#[test]
fn per_dot_and_per_pair_bat_use_delayed_slots_and_whole_codes() {
    let mut king = King::power_on();
    reg(&mut king, 0x61, 1);
    reg(&mut king, 0x20, 0x81);
    reg(&mut king, 0x21, 0x7f);
    reg(&mut king, 0x2c, 0x33);
    reg(&mut king, 0x10, 14);
    program(
        &mut king,
        &[
            (0, 8),
            (1, 8),
            (2, 8),
            (3, 8),
            (4, 8),
            (5, 8),
            (6, 8),
            (7, 8),
            (8, 0x10),
            (9, 0x10),
            (10, 0x10),
            (11, 0x10),
            (12, 0x10),
            (13, 0x10),
            (14, 0x10),
            (15, 0x10),
        ],
    );
    // 0x1fc00 + 0x402 wraps to word 2, 0x1fc00 + 0x123 = 0x1fd23.
    put(&mut king, 0, 1, 1024, 0x402);
    put(&mut king, 0, 1, 1025, 0x123);
    put(&mut king, 0, 0, 2, 0x7e35);
    put(&mut king, 0, 0, 0x1_fd23, 0x0f91);
    display_end(&mut king);
    assert_eq!(pixel(&king, 0, 0), yuv(0x7e, 0x30, 0x50));
    assert_eq!(pixel(&king, 0, 1), yuv(0x0f, 0x90, 0x10));

    king.reset();
    reg(&mut king, 0x20, 0x80);
    reg(&mut king, 0x21, 1);
    reg(&mut king, 0x2c, 0x33);
    reg(&mut king, 0x30, 1);
    reg(&mut king, 0x10, 15);
    program(
        &mut king,
        &[
            (0, 8),
            (1, 9),
            (2, 8),
            (3, 9),
            (4, 8),
            (5, 9),
            (6, 8),
            (7, 9),
            (8, 0x10),
            (10, 0x10),
            (12, 0x10),
            (14, 0x10),
        ],
    );
    put(&mut king, 0, 1, 0, 5);
    put(&mut king, 0, 1, 1, 11);
    put(&mut king, 0, 1, 3, 3);
    put(&mut king, 0, 0, 1034, 0x3012);
    put(&mut king, 0, 0, 1035, 0x5678);
    put(&mut king, 0, 0, 1046, 0x9a00);
    put(&mut king, 0, 0, 1047, 0x3456);
    put(&mut king, 0, 0, 1030, 0x8161);
    put(&mut king, 0, 0, 1031, 0x0917);
    display_end(&mut king);
    assert_eq!(pixel(&king, 0, 0), yuv(0x12, 0x56, 0x78));
    assert_eq!(pixel(&king, 0, 1), yuv(0x9a, 0x34, 0x56));
    assert_eq!(pixel(&king, 0, 2), BgPixel::Transparent);
    assert_eq!(pixel(&king, 0, 6), yuv(0x61, 0x09, 0x17));
}

#[test]
fn four_planes_follow_priority_and_reserved_modes_are_transparent() {
    let mut king = King::power_on();
    reg(&mut king, 0x10, 0x1111);
    reg(&mut king, 0x12, 1 | (3 << 3) | (3 << 6) | (2 << 9));
    reg(&mut king, 0x21, 1);
    reg(&mut king, 0x25, 0x82);
    reg(&mut king, 0x29, 3);
    reg(&mut king, 0x2b, 0x84);
    program(&mut king, &[(0, 0), (8, 0x40), (1, 0x80), (9, 0xc0)]);
    for (bank, base, word) in [
        (0, 1, 0x4000),
        (1, 2, 0x8000),
        (0, 3, 0xc000),
        (1, 4, 0x5000),
    ] {
        put(&mut king, 0, bank, base * 1024, word);
    }
    display_end(&mut king);
    assert_eq!(
        core::array::from_fn::<_, 4, _>(|layer| pixel(&king, layer, 0)),
        [1, 2, 3, 1].map(BgPixel::Indexed)
    );
    assert_eq!(king.front_pixel(0), Some((2, 3, BgPixel::Indexed(3))));
    assert_eq!(king.front_pixel(1), Some((3, 2, BgPixel::Indexed(1))));
    reg(&mut king, 0x10, 0x8760);
    king.step(LINE);
    assert_eq!(king.front_pixel(0), None);
}

#[test]
fn malformed_program_uses_zero_and_base_bank_still_contends() {
    let mut king = King::power_on();
    reg(&mut king, 0x10, 9);
    reg(&mut king, 0x21, 0x80);
    reg(&mut king, 0x2c, 0x44);
    // Wrong program bank for CG. No BAT is available.
    program(&mut king, &[(0, 8), (9, 8)]);
    put(&mut king, 0, 1, 0, 0x4000);
    king.step(DISPLAY + 253);
    let b = KramAddress::new(KramPage::Zero, KramBank::B, 0);
    assert!(king.request_kram(KramClient::Scsi, b, KramOperation::Read));
    king.step(1);
    assert_eq!(king.take_kram_result(KramClient::Scsi), None);
    king.step(4);
    assert_eq!(king.take_kram_result(KramClient::Scsi), None);
    king.step(4);
    assert_eq!(king.take_kram_result(KramClient::Scsi), Some(0x4000));
    king.step(24);
    assert_eq!(pixel(&king, 0, 0), BgPixel::Indexed(1));
    assert_eq!(pixel(&king, 0, 1), BgPixel::Transparent);
}

#[test]
fn scroll_fine_phase_subscreen_and_latching() {
    let mut king = King::power_on();
    reg(&mut king, 0x10, 1);
    reg(&mut king, 0x12, 1);
    reg(&mut king, 0x23, 1);
    reg(&mut king, 0x2c, 0x4333); // sub 16×8, main 8×8.
    reg(&mut king, 0x16, 1);
    reg(&mut king, 0x30, 0x7ff); // -1
    program(&mut king, &[(0, 0)]);
    put(&mut king, 0, 0, 0, 0x8000);
    put(&mut king, 0, 0, 1, 0x8000);
    put(&mut king, 0, 0, 8, 0x8000);
    put(&mut king, 0, 0, 1025, 0x0003);
    king.step(DISPLAY);
    reg(&mut king, 0x30, 0);
    reg(&mut king, 0x12, 4);
    king.step(u64::from(ACTIVE_START));
    assert_eq!(king.bg_layer(0).unwrap().scroll, [-1, 0]);
    assert_eq!(king.front_pixel(0), Some((0, 1, BgPixel::Indexed(3))));
    king.step(32);
    assert_eq!(pixel(&king, 0, 1), BgPixel::Indexed(2));
    reg(&mut king, 0x16, 0);
    king.step(LINE);
    assert_eq!(king.bg_layer(0).unwrap().scroll, [0, 0]);
    assert_eq!(king.front_pixel(0), Some((0, 4, BgPixel::Indexed(2))));
    assert_eq!(pixel(&king, 0, 8), BgPixel::Transparent);
}

#[test]
fn rotated_indexed_bitmap_block_and_direct_dot() {
    let mut king = King::power_on();
    reg(&mut king, 0x10, 1);
    reg(&mut king, 0x12, 0x1001);
    reg(&mut king, 0x23, 1);
    reg(&mut king, 0x2c, 0x3333);
    reg(&mut king, 0x16, 1);
    reg(&mut king, 0x38, 0xff80); // A=-0.5
    reg(&mut king, 0x3b, 0x100);
    program(
        &mut king,
        &(0..8)
            .map(|phase| (phase, 0x20))
            .collect::<std::vec::Vec<_>>(),
    );
    put(&mut king, 0, 0, 0, 0x8000);
    put(&mut king, 0, 0, 1024, 0x0003);
    display_end(&mut king);
    assert_eq!(pixel(&king, 0, 0), BgPixel::Indexed(2));
    assert_eq!(pixel(&king, 0, 1), BgPixel::Indexed(3));
    assert_eq!(pixel(&king, 0, 2), BgPixel::Indexed(3));
    assert_eq!(pixel(&king, 0, 3), BgPixel::Transparent);

    for mode in [0x0a, 0x0b, 0x0c, 0x0e] {
        let mut king = King::power_on();
        let stride = match mode {
            0x0a => 2,
            0x0b => 4,
            _ => 8,
        };
        reg(&mut king, 0x10, mode);
        reg(&mut king, 0x12, 0x1001);
        reg(&mut king, 0x20, 0x80);
        reg(&mut king, 0x21, 1);
        reg(&mut king, 0x2c, 0x33);
        reg(&mut king, 0x39, 0x100);
        reg(&mut king, 0x3a, 0x100);
        reg(&mut king, 0x3c, 3);
        reg(&mut king, 0x3d, 1);
        reg(&mut king, 0x31, 2);
        // dx=-3, dy=1 for x=0, so a plain swap gives (4,-2).
        // Shift input x by four -> (4,2) and the next output dot gives (4,3).
        reg(&mut king, 0x30, 4);
        let slots: std::vec::Vec<_> = (0..8)
            .flat_map(|phase| [(phase, 0x28), (phase + 8, 0x30)])
            .collect();
        program(&mut king, &slots);
        let expected = if mode == 0x0e {
            put(&mut king, 0, 1, 20, 0x28);
            put(&mut king, 0, 0, 1024 + 0x28, 0x963c);
            yuv(0x96, 0x30, 0xc0)
        } else {
            put(&mut king, 0, 1, 0, 0xa003);
            put(&mut king, 0, 0, 1024 + 26 * stride + stride / 2, 0x963c);
            match mode {
                0x0a => BgPixel::Indexed(0xa9),
                0x0b => BgPixel::Indexed(0x96),
                _ => yuv(0x96, 0x30, 0xc0),
            }
        };
        display_end(&mut king);
        assert_eq!(pixel(&king, 0, 0), expected, "rotated mode {mode}");
        assert_eq!(king.bg_layer(0).unwrap().affine.unwrap().center, [3, 1]);
    }
}

#[test]
fn slot_priority_refresh_and_posted_write_visibility() {
    let mut king = King::power_on();
    reg(&mut king, 0x61, 1);
    reg(&mut king, 0x10, 1);
    reg(&mut king, 0x2c, 0xaa);
    program(
        &mut king,
        &(0..8).map(|phase| (phase, 0)).collect::<std::vec::Vec<_>>(),
    );
    let a = KramAddress::new(KramPage::Zero, KramBank::A, 0);
    let b = KramAddress::new(KramPage::Zero, KramBank::B, 0);
    king.step(DISPLAY + u64::from(ACTIVE_START));
    assert!(king.active_display());
    assert!(king.request_kram(KramClient::Rainbow, a, KramOperation::Read));
    assert!(king.request_kram(KramClient::Scsi, b, KramOperation::Write(0xbbbb)));
    assert!(king.request_kram(KramClient::SoundBox, a, KramOperation::Read));
    select(&mut king, 0x0e);
    assert!(king.write_port(4, 0xaaaa));
    king.step(1);
    assert_eq!(king.take_kram_result(KramClient::Scsi), Some(0xbbbb));
    assert_eq!(king.take_kram_result(KramClient::Rainbow), None);
    assert_eq!(king.take_kram_result(KramClient::SoundBox), None);
    assert_eq!(king.peek_kram(a), 0xffff);
    // The final regular group is fetched ahead of output, so Rainbow and CPU
    // can use the free display slots before SoundBox becomes eligible.
    king.step(1023);
    assert_eq!(king.take_kram_result(KramClient::Rainbow), Some(0xffff));
    assert_eq!(king.peek_kram(a), 0xaaaa);
    king.step(20);
    assert_eq!(king.take_kram_result(KramClient::SoundBox), None);
    king.step(1);
    assert_eq!(king.take_kram_result(KramClient::SoundBox), Some(0xaaaa));
}

#[derive(Default)]
struct Bytes(std::vec::Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn restore(king: &King) -> King {
    let mut chunk = Bytes::default();
    king.state().put_file(&mut chunk);
    let mut read = chunk.0.as_slice();
    let mut state = *King::power_on().state();
    state.get_file(&mut read).unwrap();
    assert!(read.is_empty());
    assert_eq!(
        state.get_file(&mut &chunk.0[..chunk.0.len() - 1]),
        Err(StateError::Truncated)
    );
    let mut copy = King::power_on();
    copy.load_state(state).unwrap();
    assert!(copy.kram_mut().write(0, king.kram().bytes()));
    copy
}

#[test]
fn restore_mid_fetch_preserves_bat_and_partial_cg_group() {
    let mut king = King::power_on();
    reg(&mut king, 0x10, 0x0a);
    reg(&mut king, 0x20, 0x80);
    reg(&mut king, 0x21, 1);
    reg(&mut king, 0x2c, 0x33);
    program(&mut king, &[(0, 8), (1, 9), (14, 0x10)]);
    put(&mut king, 0, 1, 0, 0x2003);
    put(&mut king, 0, 0, 1072, 0x1234);
    put(&mut king, 0, 0, 1073, 0x5678);
    king.step(DISPLAY + 254);
    let mut copy = restore(&king);
    for chip in [&mut king, &mut copy] {
        // Modify already captured BAT and CG. Neither value should be refetched.
        put(chip, 0, 1, 0, 0x9000);
        put(chip, 0, 0, 1072, 0);
        chip.step(40);
        assert_eq!(pixel(chip, 0, 0), BgPixel::Indexed(0x21));
        assert_eq!(pixel(chip, 0, 4), BgPixel::Indexed(0x25));
    }
}

#[test]
fn restore_midline_preserves_outputs_posted_write_latches_and_irq_edge() {
    let mut king = King::power_on();
    reg(&mut king, 0x10, 1);
    reg(&mut king, 0x12, 4);
    reg(&mut king, 0x2c, 0x44);
    reg(&mut king, 0x40, 2);
    reg(&mut king, 0x44, 23);
    program(&mut king, &[(0, 0)]);
    put(&mut king, 0, 0, 0, 0x8000);
    put(&mut king, 0, 0, 2, 0x4000);
    wide(&mut king, 0x0d, 0, 2);
    king.step(DISPLAY + u64::from(ACTIVE_START));
    reg(&mut king, 0x30, 1);
    select(&mut king, 0x0e);
    assert!(king.write_port(4, 0x3000));
    let mut copy = restore(&king);
    for chip in [&mut king, &mut copy] {
        assert_eq!(chip.front_pixel(0), Some((0, 4, BgPixel::Indexed(2))));
        assert_eq!(chip.peek_port(0), 0x020e);
        chip.step(LINE - u64::from(ACTIVE_START) - 1);
        assert!(!chip.irq_level());
        assert_eq!(chip.bg_layer(0).unwrap().scroll, [0, 0]);
        assert_eq!(
            chip.peek_kram(KramAddress::new(KramPage::Zero, KramBank::A, 2)),
            0x3000
        );
        chip.step(1);
        assert!(chip.irq_level());
        assert_eq!(chip.bg_layer(0).unwrap().scroll, [1, 0]);
    }
}

#[test]
fn blanking_prioritizes_each_client_and_captures_the_request_address() {
    let mut king = King::power_on();
    reg(&mut king, 0x61, 1);
    reg(&mut king, 0x0f, 0x1000);
    wide(&mut king, 0x0d, 0x8002, 0);
    let a = KramAddress::new(KramPage::One, KramBank::B, 0);
    put(&mut king, 1, 1, 0, 0x4321);
    assert!(king.request_kram(KramClient::Scsi, a, KramOperation::Write(0x4567)));
    assert!(king.request_kram(KramClient::Rainbow, a, KramOperation::Read));
    assert!(!king.request_kram(KramClient::Rainbow, a.advance(1), KramOperation::Read));
    assert!(king.request_kram(KramClient::SoundBox, a, KramOperation::Read));
    reg(&mut king, 0x0f, 0);
    select(&mut king, 0x0e);
    assert!(king.write_port(4, 0x89ab));
    king.step(2);
    assert_eq!(king.take_kram_result(KramClient::SoundBox), Some(0x4321));
    assert_eq!(king.take_kram_result(KramClient::Rainbow), None);
    king.step(4);
    assert_eq!(king.take_kram_result(KramClient::Rainbow), Some(0x4321));
    assert_eq!(king.take_kram_result(KramClient::Scsi), None);
    king.step(4);
    assert_eq!(king.take_kram_result(KramClient::Scsi), Some(0x4567));
    assert_eq!(king.peek_kram(a), 0x4567);
    king.step(4);
    assert_eq!(king.peek_kram(a), 0x89ab);
}

#[test]
fn base_and_matrix_changes_wait_for_hsync_but_mode_and_size_apply_immediately() {
    let mut king = King::power_on();
    reg(&mut king, 0x12, 0x1001);
    reg(&mut king, 0x38, 0x100);
    reg(&mut king, 0x3b, 0x100);
    reg(&mut king, 0x2c, 0x33);
    reg(&mut king, 0x10, 4);
    reg(&mut king, 0x21, 1);
    let slots: std::vec::Vec<_> = (0..8).map(|phase| (phase, 0x20)).collect();
    program(&mut king, &slots);
    put(&mut king, 0, 0, 1024, 0x5034);
    put(&mut king, 0, 0, 2048 + 3, 0x9678);
    king.step(DISPLAY);
    reg(&mut king, 0x38, 0);
    reg(&mut king, 0x3b, 0);
    reg(&mut king, 0x3c, 3);
    reg(&mut king, 0x21, 2);
    reg(&mut king, 0x2c, 0x44);
    reg(&mut king, 0x10, 2);
    assert_eq!(king.bg_layer(0).unwrap().mode, 2);
    assert_eq!(king.bg_layer(0).unwrap().main_size, [16, 16]);
    reg(&mut king, 0x10, 4);
    king.step(u64::from(ACTIVE_START));
    assert_eq!(pixel(&king, 0, 0), yuv(0x50, 0x30, 0x40));
    king.step(LINE);
    assert_eq!(pixel(&king, 0, 0), yuv(0x96, 0x70, 0x80));
}

#[path = "transfer_tests.rs"]
mod transfers;

#[test]
fn observed_line_fetches_match_the_passive_preview() {
    let mut king = King::power_on();
    reg(&mut king, 0x10, 1);
    reg(&mut king, 0x2c, 0x33);
    program(&mut king, &[(0, 0), (8, 0)]);
    put(&mut king, 0, 0, 0, 0x8000);
    king.board_raster(FIRST_ACTIVE_RASTER, true);
    let mut hits = [false; 2];
    king.board_latch_line_observed(Some(&mut |fetch| {
        if fetch.address.is_some() {
            if fetch.slot == 0 && fetch.bank_matches {
                hits[0] = true;
            }
            if fetch.slot == 8 && !fetch.bank_matches {
                hits[1] = true;
            }
        }
    }));
    assert_eq!(hits, [true; 2]);
    let row: [BgPixel; LINE_PIXELS] = core::array::from_fn(|x| pixel(&king, 0, x));
    let before_raster = king.raster();
    let mut preview = std::vec::Vec::new();
    king.debug_layer_preview(0, |pixel| preview.push(pixel));
    assert_eq!(&preview[..LINE_PIXELS], &row);
    assert_eq!(king.raster(), before_raster);
    assert_eq!(
        core::array::from_fn::<_, LINE_PIXELS, _>(|x| pixel(&king, 0, x)),
        row
    );
}
