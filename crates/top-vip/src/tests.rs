// SPDX-License-Identifier: MPL-2.0
//! Each test pins rules of the module headers against the documentation.

use alloc::{boxed::Box, vec, vec::Vec};

use super::{
    origin::{Origin, OriginBlock, Placed},
    *,
};

fn cold() -> Vip {
    Vip::new(MemId {
        path: [2, 0, 0, 0],
        key: 1,
    })
}

const LEFT_ON: u16 = 0x8000;
const RIGHT_ON: u16 = 0x4000;
const BOTH: u16 = LEFT_ON | RIGHT_ON;
const END: u16 = 0x40;
const OVER: u16 = 0x80;

const fn at(register: u32) -> u32 {
    REGISTERS + register
}

/// A chip with useful palettes and three characters: 1 is solid value 1, 2
/// has value 3 in its top left pixel only, 3 has value `x & 3` in column x.
/// World 30 ends the drawing.
fn chip() -> Vip {
    let mut vip = cold();
    for row in 0..8 {
        vip.write(0x6010 + row * 2, 0x5555);
        vip.write(0x6030 + row * 2, 0xe4e4);
    }
    vip.write(0x6020, 3);
    for palette in 0..4 {
        vip.write(at(0x60) + palette * 2, 0xe4);
        vip.write(at(0x68) + palette * 2, 0xe4);
    }
    world(&mut vip, 30, &[END]);
    vip
}

fn world(vip: &mut Vip, index: u32, words: &[u16]) {
    for (offset, &word) in (0..).step_by(2).zip(words) {
        vip.write(WORLD_ATTRIBUTES + index * 32 + offset, word);
    }
}

fn cell(vip: &mut Vip, map: u32, column: u32, row: u32, value: u16) {
    vip.write(
        BACKGROUND + map * BACKGROUND_MAP_BYTES + (row * 64 + column) * 2,
        value,
    );
}

fn object(vip: &mut Vip, index: u32, words: [u16; 4]) {
    for (offset, word) in (0..).step_by(2).zip(words) {
        vip.write(OBJECT_ATTRIBUTES + index * 8 + offset, word);
    }
}

fn draw(vip: &mut Vip) {
    for block in 0..DRAW_BLOCKS {
        vip.draw_block(block, &mut Untraced(|_: &Column| {}));
    }
}

/// A pixel of the pair a cold chip draws into.
fn pixel(vip: &Vip, right: bool, x: u16, y: u8) -> u8 {
    let buffers = if right {
        RIGHT_FRAME_BUFFER
    } else {
        LEFT_FRAME_BUFFER
    };
    vip.frame_buffer_pixel(buffers[1], x, y)
}

fn quiet(vip: &mut Vip, clocks: u32) {
    vip.run(clocks, |_| {});
}

#[test]
fn memory_map_and_mirrors() {
    assert_eq!(decode(0x3_ffff), Target::Memory(0x3_ffff));
    assert_eq!(decode(0x4_0000), Target::Unmapped);
    assert_eq!(decode(0x5_e000), Target::Unmapped);
    assert_eq!(decode(0x6_0000), Target::Unmapped);
    for (mirror, table) in [
        (0x7_8000, 0x0_6000),
        (0x7_a000, 0x0_e000),
        (0x7_c000, 0x1_6000),
        (0x7_ffff, 0x1_ffff),
    ] {
        assert_eq!(decode(mirror), Target::Memory(table));
    }
    assert_eq!(decode(0x8_6000), Target::Memory(0x6000));
}

#[test]
fn register_addresses() {
    for (offset, register) in [
        (0x00, Register::Intpnd),
        (0x02, Register::Intenb),
        (0x04, Register::Intclr),
        (0x20, Register::Dpstts),
        (0x22, Register::Dpctrl),
        (0x24, Register::Brightness(0)),
        (0x28, Register::Brightness(2)),
        (0x2a, Register::Rest),
        (0x2e, Register::Frmcyc),
        (0x30, Register::Cta),
        (0x40, Register::Xpstts),
        (0x42, Register::Xpctrl),
        (0x44, Register::Ver),
        (0x48, Register::Spt(0)),
        (0x4e, Register::Spt(3)),
        (0x60, Register::Gplt(0)),
        (0x66, Register::Gplt(3)),
        (0x68, Register::Jplt(0)),
        (0x6e, Register::Jplt(3)),
        (0x70, Register::Bkcol),
    ] {
        assert_eq!(decode(at(offset)), Target::Register(register));
    }
    for unused in [0x06, 0x2c, 0x46, 0x50, 0x72] {
        assert_eq!(decode(at(unused)), Target::Unmapped);
    }
    assert_eq!(cold().read(at(0x44)), 2);
}

#[test]
fn byte_writes_to_registers_are_odd() {
    let mut vip = cold();
    vip.write_byte(at(0x48), 0x0234);
    assert_eq!(vip.read(at(0x48)), 0x234);
    vip.write_byte(at(0x49), 0x0201);
    assert_eq!(vip.read(at(0x48)), 0x100);
    vip.write_byte(0x2_0001, 0x1234);
    assert_eq!(vip.read(0x2_0000), 0x3400);
}

#[test]
fn resets_clear_their_interrupts() {
    let mut state = VipState {
        intpnd: interrupt::ALL,
        intenb: interrupt::ALL,
        ..VipState::COLD
    };
    state.xpctrl = drawing::XPEN;
    let mut vip = cold();
    vip.restore(state);
    assert!(vip.interrupt());
    vip.write(at(0x42), drawing::XPRST | drawing::XPEN);
    assert_eq!(vip.read(at(0x00)), 0x001f);
    assert_eq!(vip.read(at(0x40)) & drawing::XPEN, 0);
    vip.write(at(0x04), interrupt::SCANERR);
    assert_eq!(vip.read(at(0x00)), 0x001e);
    vip.write(at(0x22), display::DPRST);
    assert_eq!(vip.read(at(0x00)), 0);
    assert_eq!(vip.read(at(0x02)), 0);
}

#[test]
fn display_frame_sequence() {
    let mut vip = cold();
    vip.write(at(0x22), display::DISP | display::SYNCE);
    // The enable counts from the next frame.
    quiet(&mut vip, LEFT_START);
    assert_eq!(vip.read(at(0x20)) & 0x3c, 0);
    quiet(&mut vip, FRAME_CLOCKS - LEFT_START);
    assert_ne!(vip.read(at(0x00)) & interrupt::FRAMESTART, 0);
    vip.write(at(0x04), interrupt::ALL);
    let busy = 0x3c;
    let status = |vip: &Vip| vip.read(at(0x20));
    assert_eq!(status(&vip) & display::FCLK, display::FCLK);
    quiet(&mut vip, 59_999);
    assert_eq!(status(&vip) & busy, 0);
    quiet(&mut vip, 1);
    assert_eq!(status(&vip) & busy, display::L0BSY);
    quiet(&mut vip, 100_000);
    assert_eq!(status(&vip) & busy, 0);
    assert_eq!(vip.read(at(0x00)), interrupt::LFBEND);
    quiet(&mut vip, 40_000);
    assert_eq!(status(&vip) & display::FCLK, 0);
    quiet(&mut vip, 60_000);
    assert_eq!(status(&vip) & busy, display::R0BSY);
    quiet(&mut vip, 100_000);
    assert_eq!(vip.read(at(0x00)), interrupt::LFBEND | interrupt::RFBEND);
    quiet(&mut vip, 40_000);
    assert_eq!(status(&vip) & display::FCLK, display::FCLK);
    assert_ne!(vip.read(at(0x00)) & interrupt::FRAMESTART, 0);
}

#[test]
fn game_frames_follow_frmcyc() {
    let mut vip = cold();
    vip.write(at(0x2e), 2);
    let mut starts = Vec::new();
    for _ in 0..7 {
        quiet(&mut vip, FRAME_CLOCKS);
        starts.push(vip.read(at(0x00)) & interrupt::GAMESTART != 0);
        vip.write(at(0x04), interrupt::ALL);
    }
    assert_eq!(starts, [true, false, false, true, false, false, true]);
}

#[test]
fn drawing_pass_reports_its_blocks() {
    let mut vip = chip();
    vip.write(at(0x42), drawing::XPEN | (5 << 8));
    quiet(&mut vip, FRAME_CLOCKS);
    // The pass draws the pair that is not shown.
    let status = vip.read(at(0x40));
    assert_eq!(status, drawing::SBOUT | drawing::XPEN | drawing::F0BSY);
    quiet(&mut vip, SBOUT_CLOCKS);
    assert_eq!(vip.read(at(0x40)) & drawing::SBOUT, 0);
    quiet(&mut vip, 5 * BLOCK_CLOCKS - SBOUT_CLOCKS - 1);
    assert_eq!(vip.read(at(0x00)) & interrupt::SBHIT, 0);
    quiet(&mut vip, 1);
    assert_ne!(vip.read(at(0x00)) & interrupt::SBHIT, 0);
    assert_eq!(vip.read(at(0x40)) & drawing::SB_MASK, 5 << 8);
    quiet(&mut vip, 23 * BLOCK_CLOCKS - 1);
    assert_eq!(vip.read(at(0x00)) & interrupt::XPEND, 0);
    quiet(&mut vip, 1);
    assert_ne!(vip.read(at(0x00)) & interrupt::XPEND, 0);
    assert_eq!(vip.read(at(0x40)), drawing::XPEN);
}

#[test]
fn a_pass_still_running_at_the_next_game_frame_is_overtime() {
    let mut vip = cold();
    vip.restore(VipState {
        xpctrl: drawing::XPEN,
        phase: FRAME_CLOCKS - 1,
        drawing_busy: true,
        ..VipState::COLD
    });
    quiet(&mut vip, 1);
    assert_ne!(vip.read(at(0x40)) & drawing::OVERTIME, 0);
    assert_ne!(vip.read(at(0x00)) & interrupt::TIMEERR, 0);
    assert_eq!(vip.state().shown, 0);
}

#[test]
fn light_follows_pulses_rest_and_column_time() {
    let plain = ColumnEntry(0x003c); // one pulse, 61 units of 200 ns
    assert_eq!(plain.units(), 2_440);
    assert_eq!(light(0, [32, 64, 32], 0, plain), 0);
    assert_eq!(light(1, [32, 64, 32], 0, plain), 32);
    assert_eq!(light(2, [32, 64, 32], 0, plain), 64);
    assert_eq!(light(3, [32, 64, 32], 0, plain), 128);
    // Four pulses.
    assert_eq!(light(1, [32, 64, 32], 10, ColumnEntry(0x033c)), 128);
    // 40 units of time: one pulse of 20 with 5 of rest, then 15 more.
    assert_eq!(light(1, [20, 0, 0], 5, ColumnEntry(0xff00)), 35);
    // The rest itself fills the end of the column.
    assert_eq!(light(1, [20, 0, 0], 30, ColumnEntry(0xff00)), 20);
    assert_eq!(light(2, [20, 0, 0], 0, ColumnEntry(0xffff)), 0);
    // Level 2 waits for the first part: 20 dark, 10 lit, then 10 dark.
    assert_eq!(light(2, [20, 10, 0], 0, ColumnEntry(0xff00)), 10);
}

#[test]
fn scan_out_reads_the_table_downwards() {
    let mut vip = cold();
    for index in 0..256 {
        // The repeat count of the left table names the entry.
        vip.write(COLUMN_TABLE + index * 2, 0x00ff | (low(index) << 8));
        vip.write(COLUMN_TABLE + 512 + index * 2, 0x00ff);
    }
    // Rows 0 and 5 of every column of both shown buffers.
    for x in 0..384 {
        vip.write(x * 64, 0x0401);
        vip.write(0x1_0000 + x * 64, 0x0401);
    }
    vip.write(at(0x24), 1);
    let control = display::DISP | display::SYNCE;
    vip.write(at(0x22), control);
    quiet(&mut vip, FRAME_CLOCKS);
    let mut columns = Vec::new();
    vip.run(FRAME_CLOCKS, |column| columns.push(*column));
    assert_eq!(columns.len(), 768);
    for (index, column) in columns.iter().enumerate() {
        assert_eq!(column.right, index >= 384);
        assert_eq!(usize::from(column.x), index % 384);
        let expected = if column.right { 1 } else { 176 - column.x / 4 };
        let light = column.light();
        assert_eq!([light[0], light[5], light[1]], [expected, expected, 0]);
    }
    // LOCK keeps the first entry for the whole picture.
    vip.write(at(0x22), control | display::LOCK);
    let mut last = 0;
    vip.run(LEFT_END, |column| last = column.light()[0]);
    assert_eq!(last, 176);
}

fn low(value: u32) -> u16 {
    u16::from(value.to_le_bytes()[0])
}

#[test]
fn nothing_is_shown_without_sync() {
    let mut vip = cold();
    vip.write(at(0x22), display::DISP);
    let mut columns = 0;
    vip.run(2 * FRAME_CLOCKS, |_| columns += 1);
    assert_eq!(columns, 0);
}

#[test]
fn run_does_not_depend_on_the_split() {
    let record = |splits: &[u32]| {
        let mut vip = chip();
        world(&mut vip, 31, &[BOTH, 3, 0, 4, 0, 0, 0, 100, 60]);
        cell(&mut vip, 0, 0, 0, 1);
        vip.write(at(0x22), display::DISP | display::SYNCE);
        vip.write(at(0x42), drawing::XPEN);
        vip.write(at(0x24), 9);
        vip.write(COLUMN_TABLE + 350, 0x003c);
        let mut columns = Vec::new();
        let mut left = 3 * FRAME_CLOCKS;
        for &split in splits.iter().cycle() {
            let clocks = split.min(left);
            vip.run(clocks, |column| columns.push(*column));
            left -= clocks;
            if left == 0 {
                break;
            }
        }
        (columns, *vip.state())
    };
    assert_eq!(record(&[FRAME_CLOCKS]), record(&[7, 1, 1_999, 261, 60_001]));
}

#[test]
fn backdrop_changes_after_the_first_block() {
    let mut vip = chip();
    vip.write(at(0x70), 2);
    vip.write(at(0x42), drawing::XPEN);
    quiet(&mut vip, FRAME_CLOCKS);
    quiet(&mut vip, 130_000);
    let shown = LEFT_FRAME_BUFFER[0];
    assert_eq!(vip.frame_buffer_pixel(shown, 10, 7), 0);
    assert_eq!(vip.frame_buffer_pixel(shown, 10, 8), 2);
    assert_eq!(vip.frame_buffer_pixel(shown, 383, 223), 2);
    // The rows below the picture are not touched.
    assert_eq!(vip.frame_buffer_pixel(shown, 10, 224), 0);
}

#[test]
fn normal_world_position_size_and_parallax() {
    let mut vip = chip();
    for column in 0..64 {
        for row in 0..64 {
            cell(&mut vip, 0, column, row, 1);
        }
    }
    // GX 20, GP 3, GY 10, W 15 (16 wide), H 3 (raised to 8 high).
    world(&mut vip, 31, &[BOTH, 20, 3, 10, 0, 0, 0, 15, 3]);
    draw(&mut vip);
    for (right, left_edge) in [(false, 17), (true, 23)] {
        assert_eq!(pixel(&vip, right, left_edge - 1, 10), 0);
        assert_eq!(pixel(&vip, right, left_edge, 10), 1);
        assert_eq!(pixel(&vip, right, left_edge + 15, 17), 1);
        assert_eq!(pixel(&vip, right, left_edge + 16, 17), 0);
        assert_eq!(pixel(&vip, right, left_edge, 9), 0);
        assert_eq!(pixel(&vip, right, left_edge, 18), 0);
    }
}

#[test]
fn source_position_flips_and_palettes() {
    let mut vip = chip();
    cell(&mut vip, 0, 1, 1, 0x4002); // palette 1, pixel at the top left
    cell(&mut vip, 0, 2, 1, 0x7002); // both flips: at the bottom right
    vip.write(at(0x62), 0x80); // value 3 gives level 2
    // MX 8, MP 1, MY 8.
    world(&mut vip, 31, &[BOTH, 0, 0, 0, 8, 1, 8, 31, 15]);
    draw(&mut vip);
    assert_eq!(pixel(&vip, false, 1, 0), 2);
    assert_eq!(pixel(&vip, true, 0, 0), 0);
    assert_eq!(pixel(&vip, false, 16, 7), 2);
    assert_eq!(pixel(&vip, true, 14, 7), 2);
}

#[test]
fn world_order_eyes_end_and_dummy() {
    let mut vip = chip();
    cell(&mut vip, 0, 0, 0, 1);
    cell(&mut vip, 1, 0, 0, 3);
    let place = [0, 0, 0, 0, 0, 0, 7, 7];
    let with = |control: u16| {
        let mut words = [control; 9];
        words[1..].copy_from_slice(&place);
        words
    };
    world(&mut vip, 31, &with(LEFT_ON));
    world(&mut vip, 30, &with(0)); // skipped
    world(&mut vip, 29, &with(BOTH | 1)); // drawn over world 31
    world(&mut vip, 28, &with(BOTH | END)); // not drawn
    draw(&mut vip);
    let row = |right| [0, 1, 2, 3].map(|x| pixel(&vip, right, x, 0));
    // Value 0 of character 3 leaves what is below.
    assert_eq!(row(false), [1, 1, 2, 3]);
    assert_eq!(row(true), [0, 1, 2, 3]);
}

#[test]
fn backgrounds_repeat_or_use_the_overplane_cell() {
    let mut vip = chip();
    cell(&mut vip, 0, 63, 0, 1);
    cell(&mut vip, 2, 5, 0, 3);
    let overplane = 2 * 0x1000 + 5;
    let mut words = [BOTH, 0, 0, 0, 0x1ff8, 0, 0, 15, 7, 0, overplane];
    world(&mut vip, 31, &words); // MX -8
    draw(&mut vip);
    assert_eq!(pixel(&vip, false, 0, 0), 1);
    assert_eq!(pixel(&vip, false, 9, 0), 0);
    words[0] |= OVER;
    world(&mut vip, 31, &words);
    draw(&mut vip);
    assert_eq!([0, 1, 2, 3].map(|x| pixel(&vip, false, x, 0)), [0, 1, 2, 3]);
    assert_eq!(pixel(&vip, false, 9, 0), 0);
}

#[test]
fn map_arrangement_and_base_rounding() {
    // The first cell of each map tells its number in unary: map n has
    // character 1 in row n.
    let mut vip = chip();
    for map in 0..8 {
        for column in 0..64 {
            cell(&mut vip, map, column, map, 1);
        }
    }
    let map_at = |vip: &mut Vip, control: u16, column: u16, row: u16| {
        world(
            vip,
            31,
            &[BOTH | control, 0, 0, 0, column * 512, 0, row * 512, 7, 63],
        );
        draw(vip);
        (0..8).find(|map| pixel(vip, false, 0, map * 8) == 1)
    };
    // 4 by 2 maps.
    let wide = (2 << 10) | (1 << 8);
    assert_eq!(map_at(&mut vip, wide, 3, 0), Some(3));
    assert_eq!(map_at(&mut vip, wide, 1, 1), Some(5));
    // Base 7 of a 2 by 1 background is rounded down to 6.
    assert_eq!(map_at(&mut vip, (1 << 10) | 7, 0, 0), Some(6));
    // 4 by 4 maps repeat 2 by 4 of them.
    let large = (2 << 10) | (2 << 8);
    let rows = [0, 1, 2, 3]
        .map(|row| [0, 1, 2, 3].map(|column| map_at(&mut vip, large, column, row).unwrap_or(99)));
    assert_eq!(
        rows,
        [[0, 1, 0, 1], [2, 3, 2, 3], [4, 5, 4, 5], [6, 7, 6, 7]]
    );
}

#[test]
fn h_bias_moves_rows_for_each_eye() {
    let mut vip = chip();
    for row in 0..2 {
        cell(&mut vip, 0, 1, row, 2);
    }
    let base = 0x3000_u16;
    let parameters = BACKGROUND + u32::from(base) * 2;
    // Row 0: left +8, right +6. Row 8: left -8 in 13 bits.
    vip.write(parameters, 8);
    vip.write(parameters + 2, 6);
    vip.write(parameters + 32, 0x1ff8);
    let mode = BOTH | 0x1000;
    world(&mut vip, 31, &[mode, 0, 0, 0, 0, 0, 0, 31, 15, base]);
    draw(&mut vip);
    assert_eq!(pixel(&vip, false, 0, 0), 3);
    assert_eq!(pixel(&vip, true, 2, 0), 3);
    assert_eq!(pixel(&vip, false, 16, 8), 3);
    // With an odd base both eyes read the odd halfword.
    world(&mut vip, 31, &[mode, 0, 0, 0, 0, 0, 0, 31, 15, base | 1]);
    draw(&mut vip);
    assert_eq!(pixel(&vip, false, 2, 0), 3);
    assert_eq!(pixel(&vip, true, 2, 0), 3);
}

#[test]
fn affine_steps_and_parallax() {
    let mut vip = chip();
    cell(&mut vip, 0, 1, 0, 2);
    let base = 0x3000_u16;
    let parameters = BACKGROUND + u32::from(base) * 2;
    let row = |vip: &mut Vip, words: [u16; 5]| {
        for (offset, word) in (0..).step_by(2).zip(words) {
            vip.write(parameters + offset, word);
        }
        world(vip, 31, &[BOTH | 0x2000, 0, 0, 0, 0, 0, 0, 31, 0, base]);
        draw(vip);
    };
    // From column 4 in half steps, column 8 is reached at output 8 and 9.
    row(&mut vip, [4 << 3, 0, 0, 0x100, 0]);
    let hits = |vip: &Vip, right| {
        (0..32)
            .filter(|&x| pixel(vip, right, x, 0) == 3)
            .collect::<Vec<_>>()
    };
    assert_eq!(hits(&vip, false), [8, 9]);
    assert_eq!(hits(&vip, true), [8, 9]);
    // An affine world can be one row high.
    assert_eq!(pixel(&vip, false, 8, 1), 0);
    // A positive parallax moves the right eye only.
    row(&mut vip, [4 << 3, 2, 0, 0x100, 0]);
    assert_eq!(hits(&vip, false), [8, 9]);
    assert_eq!(hits(&vip, true), [6, 7]);
    // A negative one moves the left eye only.
    row(&mut vip, [4 << 3, 0xffff, 0, 0x100, 0]);
    assert_eq!(hits(&vip, false), [7, 8]);
    assert_eq!(hits(&vip, true), [8, 9]);
    // Steps down leave the row of the pixel at once.
    row(&mut vip, [8 << 3, 0, 0, 0, 0x200]);
    assert_eq!(hits(&vip, false), [0]);
}

#[test]
fn object_groups_order_and_edges() {
    let mut vip = chip();
    let shown = |x: u16, y: u16, character: u16| [x, BOTH, y, character];
    object(&mut vip, 0, shown(50, 0, 1));
    object(&mut vip, 1, shown(100, 0, 1));
    object(&mut vip, 2, shown(100, 0, 3));
    object(&mut vip, 3, shown(0x3fc, 0xfc, 1)); // -4, -4
    object(&mut vip, 4, [200, BOTH | 5, 30, 0x2002]); // parallax, flip
    vip.write(at(0x48), 0); // group 0: object 0
    vip.write(at(0x4a), 0); // group 1 runs from 0 down through all
    vip.write(at(0x4c), 0);
    vip.write(at(0x4e), 4); // group 3: objects 4 down to 1
    world(&mut vip, 31, &[LEFT_ON | 0x3000]);
    draw(&mut vip);
    assert_eq!(pixel(&vip, false, 50, 0), 0);
    // Object 1 is drawn last and covers object 2, in both eyes.
    assert_eq!(pixel(&vip, false, 102, 0), 1);
    assert_eq!(pixel(&vip, true, 102, 0), 1);
    assert_eq!(pixel(&vip, false, 3, 3), 1);
    assert_eq!(pixel(&vip, false, 4, 3), 0);
    assert_eq!(pixel(&vip, false, 202, 30), 3);
    assert_eq!(pixel(&vip, true, 212, 30), 3);
}

#[test]
fn object_worlds_step_through_the_groups() {
    let mut vip = chip();
    for group in 0..4_u16 {
        let index = u32::from(group);
        object(&mut vip, index, [group * 10, BOTH, 0, 1]);
        vip.write(at(0x48) + index * 2, group);
    }
    world(&mut vip, 31, &[BOTH | 0x3000]);
    world(&mut vip, 30, &[0x3000]); // a dummy world takes no group
    world(&mut vip, 29, &[BOTH | 0x3000]);
    world(&mut vip, 28, &[END]);
    draw(&mut vip);
    let seen = [0, 10, 20, 30].map(|x| pixel(&vip, false, x, 0));
    assert_eq!(seen, [0, 0, 1, 1]);
}

/// Everything a tracer is told, put back into the shape of the picture.
struct Record {
    passes: Vec<u8>,
    blocks: usize,
    dots: [Vec<Origin>; 2],
    columns: Vec<Column>,
}

impl Record {
    fn new() -> Self {
        let dots = usize::from(WIDTH) * usize::from(HEIGHT);
        Self {
            passes: Vec::new(),
            blocks: 0,
            dots: [vec![Origin::default(); dots], vec![Origin::default(); dots]],
            columns: Vec::new(),
        }
    }

    fn dot(&self, right: bool, x: usize, y: usize) -> Origin {
        self.dots[usize::from(right)][y * usize::from(WIDTH) + x]
    }
}

impl Tracer for Record {
    fn column(&mut self, column: &Column) {
        self.columns.push(*column);
    }

    fn pass(&mut self, pair: u8, vip: &Vip) {
        assert_ne!(pair, vip.state().shown);
        self.passes.push(pair);
    }

    fn block(&mut self, _: u8, right: bool, block: u8, rows: &OriginBlock) {
        self.blocks += 1;
        let start = usize::from(block) * BLOCK_ROWS * usize::from(WIDTH);
        let dots = &mut self.dots[usize::from(right)][start..];
        dots[..rows.len() * usize::from(WIDTH)].copy_from_slice(rows.as_flattened());
    }
}

/// A scene with a background of flipped cells, an object and a hole.
fn scene() -> Vip {
    let mut vip = chip();
    // World 31 shows map 0 from row 0 on. Its cell 0 is character 3 flipped
    // both ways in palette 1, its cell 1 character 2 in palette 2.
    cell(&mut vip, 0, 0, 0, 0x7003);
    cell(&mut vip, 0, 1, 0, 0x8002);
    world(&mut vip, 31, &[BOTH, 0, 0, 0, 0, 0, 0, 15, 7]);
    // World 30 draws object 5, on the left eye only, over it.
    world(&mut vip, 30, &[BOTH | 0x3000]);
    world(&mut vip, 29, &[END]);
    vip.write(at(0x4e), 5);
    vip.write(at(0x4c), 4);
    object(&mut vip, 5, [12, LEFT_ON, 4, 0xc001]);
    vip.write(at(0x70), 2);
    vip.write(at(0x42), drawing::XPEN);
    vip.write(at(0x22), display::DISP | display::SYNCE);
    vip.write(at(0x24), 9);
    vip
}

#[test]
fn origins_say_what_drew_each_dot() {
    let mut vip = scene();
    let mut record = Record::new();
    vip.run_traced(2 * FRAME_CLOCKS, &mut record);
    assert_eq!(record.passes, [0, 1]);
    // The run ends on a frame edge, where the second pass draws its first
    // block.
    assert_eq!(record.blocks, 2 * (usize::from(DRAW_BLOCKS) + 1));
    let origin = |x, y| record.dot(false, x, y);

    // Column 0 of the flipped cell is column 7 of the character, row 7.
    let dot = origin(0, 0);
    assert_eq!(dot.placed(), Some(Placed::Map(0)));
    assert_eq!(
        [dot.value(), dot.level(), dot.palette(), dot.world()],
        [3, 3, 1, 31]
    );
    assert_eq!((dot.character(), dot.pixel()), (3, 63));
    // Its column 4 is transparent: the backdrop shows through.
    let dot = origin(3, 1);
    assert_eq!(dot.placed(), Some(Placed::Map(0)));
    assert_eq!((dot.value(), dot.level(), dot.pixel()), (0, 2, 52));
    let dot = origin(8, 0);
    assert_eq!(dot.placed(), Some(Placed::Map(1)));
    assert_eq!((dot.palette(), dot.character(), dot.pixel()), (2, 2, 0));

    // The object covers the background, and only in its own eye.
    let dot = origin(12, 4);
    assert_eq!(dot.placed(), Some(Placed::Object(5)));
    assert_eq!(
        [dot.value(), dot.level(), dot.palette(), dot.world()],
        [1, 1, 3, 30]
    );
    assert_eq!((dot.character(), dot.pixel()), (1, 0));
    assert_eq!(record.dot(true, 12, 4).placed(), Some(Placed::Map(1)));

    // Nothing reaches the rest.
    assert_eq!(origin(200, 100), Origin::backdrop(2));
}

#[test]
fn origins_follow_the_eye_the_wrap_and_what_lies_beneath() {
    let mut vip = chip();
    // World 31 is transparent everywhere: map 0 has character 0 only.
    world(&mut vip, 31, &[BOTH, 0, 0, 0, 0, 0, 0, 383, 223]);
    // World 30 starts at the last cell of map 1 and wraps to its first column.
    // It lies 4 dots to the left for the left eye and to the right for the
    // other one.
    cell(&mut vip, 1, 63, 63, 0x8001);
    let back = (-8_i16).cast_unsigned();
    world(&mut vip, 30, &[BOTH | 1, 100, 4, 48, back, 0, back, 15, 7]);
    // World 29 draws object 5, whose character has one opaque pixel, flipped
    // both ways.
    world(&mut vip, 29, &[BOTH | 0x3000]);
    world(&mut vip, 28, &[END]);
    vip.write(at(0x4e), 5);
    vip.write(at(0x4c), 4);
    object(&mut vip, 5, [20, BOTH, 48, 0x3002]);

    let [left, right] = [false, true].map(|right| Box::new(vip.compose::<Origin>(6, right)));
    for (rows, x) in [(&left, 96), (&right, 104)] {
        let dot = rows[0][x];
        assert_eq!(dot.placed(), Some(Placed::Map(8191)));
        assert_eq!((dot.pixel(), dot.palette(), dot.world()), (0, 2, 30));
        assert_eq!((rows[7][x + 7].pixel(), rows[7][x + 7].value()), (63, 1));
    }
    // Two transparent worlds: the farther one stays.
    let dot = left[0][104];
    assert_eq!(dot.placed(), Some(Placed::Map(6 * 64 + 13)));
    assert_eq!((dot.value(), dot.world()), (0, 31));

    // Pixel 0 of the object is its last dot. The others leave nothing.
    let dot = left[7][27];
    assert_eq!(dot.placed(), Some(Placed::Object(5)));
    assert_eq!((dot.character(), dot.pixel(), dot.value()), (2, 0, 3));
    let dot = left[0][20];
    assert_eq!(dot.placed(), Some(Placed::Map(6 * 64 + 2)));
    assert_eq!((dot.value(), dot.world()), (0, 31));
}

#[test]
fn a_traced_run_is_the_same_run() {
    let [mut plain, mut traced] = [scene(), scene()];
    let mut record = Record::new();
    let mut columns = Vec::new();
    for clocks in [70_001, 330_000, 2 * FRAME_CLOCKS] {
        plain.run(clocks, |column| columns.push(*column));
        traced.run_traced(clocks, &mut record);
        assert_eq!(plain.state(), traced.state());
        assert_eq!(plain.memory().bytes(), traced.memory().bytes());
    }
    assert_eq!(columns, record.columns);
    // The level of an origin is what the frame buffer holds.
    let pair = usize::from(traced.state().shown ^ 1);
    for (right, buffers) in [(false, LEFT_FRAME_BUFFER), (true, RIGHT_FRAME_BUFFER)] {
        for y in 0..224 {
            for x in 0..WIDTH {
                let level = traced.frame_buffer_pixel(buffers[pair], x, y);
                assert_eq!(record.dot(right, x.into(), y.into()).level(), level);
            }
        }
    }
}
