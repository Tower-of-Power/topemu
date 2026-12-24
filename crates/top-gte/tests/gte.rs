// SPDX-License-Identifier: MPL-2.0
//! Register forms and commands against the document the crate header cites.
//! Expected values were worked out by hand from the documented formulas.

use top_gte::{Gte, Op, RECIPROCAL, Snapshot, divide};
use top_state::{Pod, Put};

const SF: u32 = 1 << 19;
const LM: u32 = 1 << 10;
/// Diagonal matrix with ones (4 integer bits, 12 fraction bits).
const IDENTITY: [i16; 9] = [0x1000, 0, 0, 0, 0x1000, 0, 0, 0, 0x1000];

const ROTATION: u8 = 0;
const LIGHT: u8 = 8;
const COLOUR: u8 = 16;

fn halves(low: i16, high: i16) -> u32 {
    u32::from_le_bytes([
        low.to_le_bytes()[0],
        low.to_le_bytes()[1],
        high.to_le_bytes()[0],
        high.to_le_bytes()[1],
    ])
}

fn word(value: i32) -> u32 {
    u32::from_ne_bytes(value.to_ne_bytes())
}

fn matrix(gte: &mut Gte, base: u8, m: [i16; 9]) {
    for (index, pair) in (0u8..).zip(m.chunks(2)) {
        let high = pair.get(1).copied().unwrap_or(0);
        gte.write_control(base + index, halves(pair[0], high));
    }
}

fn vector(gte: &mut Gte, index: u8, v: [i16; 3]) {
    gte.write_data(index * 2, halves(v[0], v[1]));
    gte.write_data(index * 2 + 1, halves(v[2], 0));
}

/// IR0 to IR3.
fn ir(gte: &mut Gte, values: [i16; 4]) {
    for (index, value) in (8u8..).zip(values) {
        gte.write_data(index, halves(value, 0));
    }
}

fn mac(gte: &Gte) -> [i32; 4] {
    [24, 25, 26, 27].map(|index| i32::from_ne_bytes(gte.read_data(index).to_ne_bytes()))
}

fn ir_read(gte: &Gte) -> [i32; 4] {
    [8, 9, 10, 11].map(|index| i32::from_ne_bytes(gte.read_data(index).to_ne_bytes()))
}

fn flags(gte: &Gte) -> u32 {
    gte.read_control(31)
}

fn colours(gte: &Gte) -> [u32; 3] {
    [20, 21, 22].map(|index| gte.read_data(index))
}

#[test]
fn opcodes_and_cycles_match_the_document() {
    let table = [
        (0x01, "RTPS", 15),
        (0x06, "NCLIP", 8),
        (0x0c, "OP", 6),
        (0x10, "DPCS", 8),
        (0x11, "INTPL", 8),
        (0x12, "MVMVA", 8),
        (0x13, "NCDS", 19),
        (0x14, "CDP", 13),
        (0x16, "NCDT", 44),
        (0x1b, "NCCS", 17),
        (0x1c, "CC", 11),
        (0x1e, "NCS", 14),
        (0x20, "NCT", 30),
        (0x28, "SQR", 5),
        (0x29, "DCPL", 8),
        (0x2a, "DPCT", 17),
        (0x2d, "AVSZ3", 5),
        (0x2e, "AVSZ4", 6),
        (0x30, "RTPT", 23),
        (0x3d, "GPF", 5),
        (0x3e, "GPL", 5),
        (0x3f, "NCCT", 39),
    ];
    for opcode in 0..0x40u8 {
        let expected = table.iter().find(|row| row.0 == opcode);
        let op = Op::from_opcode(opcode);
        assert_eq!(op.map(Op::name), expected.map(|row| row.1));
        assert_eq!(op.map(Op::cycles), expected.map(|row| row.2));
        let ran = Gte::new().command(u32::from(opcode));
        assert_eq!(ran.cycles, expected.map_or(0, |row| row.2));
    }
}

#[test]
fn register_widths() {
    let mut gte = Gte::new();
    for index in 0..32u8 {
        gte.write_data(index, 0x1200_8900);
    }
    // Signed halves extend, unsigned ones do not, pairs keep both halves.
    for (index, value) in [
        (0, 0x1200_8900),
        (1, 0xffff_8900),
        (6, 0x1200_8900),
        (7, 0x0000_8900),
        (8, 0xffff_8900),
        (16, 0x0000_8900),
        (23, 0x1200_8900),
        (24, 0x1200_8900),
        (30, 0x1200_8900),
    ] {
        assert_eq!(gte.read_data(index), value, "data {index}");
    }
    assert_eq!(flags(&gte), 0, "register writes set no flag");
    for index in 0..31u8 {
        gte.write_control(index, 0x1200_8900);
    }
    for (index, value) in [
        (0, 0x1200_8900),
        (4, 0xffff_8900),
        (5, 0x1200_8900),
        (12, 0xffff_8900),
        (20, 0xffff_8900),
        (24, 0x1200_8900),
        // H is unsigned but reads back sign-extended.
        (26, 0xffff_8900),
        (27, 0xffff_8900),
        (28, 0x1200_8900),
        (30, 0xffff_8900),
    ] {
        assert_eq!(gte.read_control(index), value, "control {index}");
    }
}

#[test]
fn screen_fifo_and_its_mirror() {
    let mut gte = Gte::new();
    for (index, value) in [(12, 1), (13, 2), (14, 3)] {
        gte.write_data(index, value);
    }
    assert_eq!(gte.read_data(15), 3);
    gte.write_data(15, 4);
    assert_eq!([12, 13, 14, 15].map(|i| gte.read_data(i)), [2, 3, 4, 4]);
}

#[test]
fn colour_conversion_registers() {
    let mut gte = Gte::new();
    gte.write_data(28, 0x7c1f);
    assert_eq!(ir_read(&gte), [0, 0xf80, 0, 0xf80]);
    assert_eq!((gte.read_data(28), gte.read_data(29)), (0x7c1f, 0x7c1f));
    // Values outside the five-bit range saturate on the way out.
    ir(&mut gte, [0, -1, 0x2000, 0x80]);
    assert_eq!(gte.read_data(29), 0x07e0);
    gte.write_data(29, 0);
    assert_eq!(gte.read_data(29), 0x07e0);
}

#[test]
fn leading_bit_count() {
    let mut gte = Gte::new();
    for (value, count) in [
        (0, 32),
        (0xffff_ffff, 32),
        (1, 31),
        (0x8000_0000, 1),
        (0x00ff_0000, 8),
        (0xff00_ffff, 8),
    ] {
        gte.write_data(30, value);
        assert_eq!(gte.read_data(31), count, "{value:#x}");
    }
}

#[test]
fn flag_register_write() {
    let mut gte = Gte::new();
    gte.write_control(31, 0xffff_ffff);
    assert_eq!(flags(&gte), 0xffff_f000);
    // Bits 22..19 and 12 do not raise the summary bit; bit 31 itself is
    // not writable.
    gte.write_control(31, 0x8078_1000);
    assert_eq!(flags(&gte), 0x0078_1000);
    for bit in [13, 18, 23, 30] {
        gte.write_control(31, 1 << bit);
        assert_eq!(flags(&gte), (1 << 31) | (1 << bit));
    }
}

#[test]
fn reciprocal_table_samples() {
    for (index, value) in [
        (0x00, 0xff),
        (0x01, 0xfd),
        (0x08, 0xef),
        (0x1f, 0xc8),
        (0x40, 0x99),
        (0x7f, 0x55),
        (0x80, 0x54),
        (0xbf, 0x24),
        (0xc0, 0x24),
        (0xf4, 0x05),
        (0xff, 0x00),
        (0x100, 0x00),
    ] {
        assert_eq!(RECIPROCAL[index], value, "{index:#x}");
    }
}

#[test]
fn division_edges() {
    assert_eq!(divide(0, 0), None);
    assert_eq!(divide(2, 1), None);
    assert_eq!(divide(0, 1), Some(0));
    assert_eq!(divide(1, 1), Some(0x1_0000));
    assert_eq!(divide(500, 1000), Some(0x8000));
    // Limited without an overflow.
    assert_eq!(divide(0xfe3f, 0x7f20), Some(0x1_ffff));
    assert_eq!(divide(0xf015, 0x780b), Some(0x1_ffff));
}

/// A camera at distance 1000 with a projection plane at 500, so everything
/// is drawn at half size around (160, 120).
fn camera() -> Gte {
    let mut gte = Gte::new();
    matrix(&mut gte, ROTATION, IDENTITY);
    gte.write_control(7, 1000);
    gte.write_control(24, 160 << 16);
    gte.write_control(25, 120 << 16);
    gte.write_control(26, 500);
    gte.write_control(27, 0x100);
    gte
}

#[test]
fn perspective_single() {
    let mut gte = camera();
    vector(&mut gte, 0, [100, -50, 0]);
    gte.command(0x01 | SF);
    assert_eq!(gte.read_data(14), halves(210, 95));
    assert_eq!(gte.read_data(19), 1000);
    assert_eq!(mac(&gte), [0x80_0000, 100, -50, 1000]);
    assert_eq!(ir_read(&gte), [0x800, 100, -50, 1000]);
    assert_eq!(flags(&gte), 0);
}

#[test]
fn perspective_triple() {
    let mut gte = camera();
    vector(&mut gte, 0, [100, 0, 0]);
    vector(&mut gte, 1, [0, 100, 0]);
    vector(&mut gte, 2, [0, 0, 1000]);
    gte.write_data(19, 7);
    gte.command(0x30 | SF);
    let points = [halves(210, 120), halves(160, 170), halves(160, 120)];
    assert_eq!([12, 13, 14].map(|i| gte.read_data(i)), points);
    assert_eq!(
        [16, 17, 18, 19].map(|i| gte.read_data(i)),
        [7, 1000, 1000, 2000]
    );
}

#[test]
fn perspective_behind_the_camera() {
    let mut gte = camera();
    vector(&mut gte, 0, [100, 0, -2000]);
    gte.command(0x01 | SF);
    // SZ3 saturates to 0, the division overflows to 0x1ffff, SX2 =
    // 100 * 0x1ffff / 0x10000 + 160 = 359.
    assert_eq!(gte.read_data(19), 0);
    assert_eq!(gte.read_data(14), halves(359, 120));
    // 0x100 * 0x1ffff / 0x1000 = 0x1fff, limited to 0x1000.
    assert_eq!(ir_read(&gte)[0], 0x1000);
    assert_eq!(flags(&gte), (1 << 31) | (1 << 18) | (1 << 17) | (1 << 12));
}

#[test]
fn perspective_third_flag_ignores_lm() {
    // Without the shift IR3 saturates from MAC3, but its flag looks at the
    // sum shifted by 12, which is 1000 here.
    let mut gte = camera();
    gte.command(0x01);
    assert_eq!(ir_read(&gte)[3], 0x7fff);
    assert_eq!(flags(&gte) & (1 << 22), 0);
    // A negative depth with `lm`: IR3 is zero and the flag stays clear.
    let mut gte = camera();
    gte.write_control(7, word(-1000));
    gte.command(0x01 | SF | LM);
    assert_eq!(ir_read(&gte)[3], 0);
    assert_eq!(flags(&gte) & (1 << 22), 0);
}

#[test]
fn screen_saturation() {
    let mut gte = camera();
    vector(&mut gte, 0, [0x7000, -0x7000, 0]);
    gte.command(0x01 | SF);
    assert_eq!(gte.read_data(14), halves(0x3ff, -0x400));
    assert_eq!(flags(&gte), (1 << 31) | (1 << 14) | (1 << 13));
}

#[test]
fn intermediate_limits_per_axis() {
    // Each axis has one flag for both limits; the third does not raise the
    // summary bit. The colour FIFO saturates along.
    let bits = [(24, 21, 1 << 31), (23, 20, 1 << 31), (22, 19, 0)];
    for (axis, (bit, colour, error)) in bits.into_iter().enumerate() {
        let expected = (1 << bit) | (1 << colour) | error;
        for (input, lm, limit) in [
            (0x7fff, 0, 0x7fff),
            (0x7fff, LM, 0x7fff),
            (-0x7fff, 0, -0x8000),
            (-0x7fff, LM, 0),
        ] {
            let mut gte = Gte::new();
            let mut values = [0x100, 0, 0, 0];
            values[axis + 1] = input;
            ir(&mut gte, values);
            gte.command(0x3d | lm);
            assert_eq!(ir_read(&gte)[axis + 1], limit, "{axis} {input}");
            assert_eq!(flags(&gte), expected, "{axis} {input}");
        }
    }
}

#[test]
fn colour_limits_per_channel() {
    for (axis, bit) in [21, 20, 19].into_iter().enumerate() {
        for (input, byte, flag) in [
            (0xff0, 0xff, 0),
            (0x1000, 0xff, 1 << bit),
            (0, 0, 0),
            (-16, 0, 1 << bit),
        ] {
            let mut gte = Gte::new();
            let mut values = [0x1000, 0, 0, 0];
            values[axis + 1] = input;
            ir(&mut gte, values);
            gte.command(0x3d | SF);
            assert_eq!(colours(&gte)[2], byte << (8 * axis), "{axis} {input}");
            assert_eq!(flags(&gte), flag, "{axis} {input}");
        }
    }
}

#[test]
fn projection_limits() {
    // The far side of the depth range.
    let mut gte = camera();
    gte.write_control(7, 0x2_0000);
    gte.command(0x01 | SF);
    assert_eq!(gte.read_data(19), 0xffff);
    assert_eq!(flags(&gte), (1 << 31) | (1 << 22) | (1 << 18));
    // The other two screen edges.
    let mut gte = camera();
    vector(&mut gte, 0, [-0x7000, 0x7000, 0]);
    gte.command(0x01 | SF);
    assert_eq!(gte.read_data(14), halves(-0x400, 0x3ff));
    assert_eq!(flags(&gte), (1 << 31) | (1 << 14) | (1 << 13));
    // A negative depth cue stops at zero.
    let mut gte = camera();
    gte.write_control(27, halves(-0x100, 0));
    gte.command(0x01 | SF);
    assert_eq!(ir_read(&gte)[0], 0);
    assert_eq!(flags(&gte), 1 << 12);
    // The 32-bit accumulator has one flag for each side.
    for (dqa, dqb, bit) in [(0x100, 0x7fff_ffff, 16), (-0x100, 0x8000_0000, 15)] {
        let mut gte = camera();
        gte.write_control(27, halves(dqa, 0));
        gte.write_control(28, dqb);
        gte.command(0x01 | SF);
        assert_eq!(flags(&gte) & (3 << 15), 1 << bit);
        assert_ne!(flags(&gte) & (1 << 31), 0);
    }
}

#[test]
fn accumulator_limits_per_axis() {
    for axis in 0..3u8 {
        for (input, translation, bit) in [(1, 0x7fff_ffff, 30), (-1, 0x8000_0000, 27)] {
            let mut gte = Gte::new();
            let mut rows = [0; 9];
            rows[usize::from(axis) * 3] = 0x7fff;
            matrix(&mut gte, ROTATION, rows);
            vector(&mut gte, 0, [input, 0, 0]);
            gte.write_control(5 + axis, translation);
            gte.command(0x12 | SF);
            assert_eq!(flags(&gte) & 0x7e00_0000, 1 << (bit - axis));
        }
    }
}

#[test]
fn normal_clip_and_average_depth() {
    let mut gte = Gte::new();
    for (index, x, y) in [(12, 0, 0), (13, 10, 0), (14, 0, 10)] {
        gte.write_data(index, halves(x, y));
    }
    gte.command(0x06);
    assert_eq!(mac(&gte)[0], 100);
    gte.write_data(13, halves(0, 10));
    gte.write_data(14, halves(10, 0));
    gte.command(0x06);
    assert_eq!(mac(&gte)[0], -100);

    for (index, z) in [(16, 0x40), (17, 0x10), (18, 0x20), (19, 0x30)] {
        gte.write_data(index, z);
    }
    gte.write_control(29, 0x100);
    gte.write_control(30, 0x100);
    gte.command(0x2d);
    assert_eq!((mac(&gte)[0], gte.read_data(7)), (0x6000, 6));
    gte.command(0x2e);
    assert_eq!((mac(&gte)[0], gte.read_data(7)), (0xa000, 10));
    gte.write_control(29, word(-1));
    gte.command(0x2d);
    assert_eq!((mac(&gte)[0], gte.read_data(7)), (-0x60, 0));
    assert_eq!(flags(&gte), (1 << 31) | (1 << 18));
}

#[test]
fn square_and_cross_product() {
    let mut gte = Gte::new();
    ir(&mut gte, [0, -3, 4, 200]);
    gte.command(0x28);
    assert_eq!(mac(&gte), [0, 9, 16, 40_000]);
    assert_eq!(ir_read(&gte), [0, 9, 16, 0x7fff]);
    assert_eq!(flags(&gte), 1 << 22);

    matrix(&mut gte, ROTATION, [1, 0, 0, 0, 2, 0, 0, 0, 3]);
    ir(&mut gte, [0, 4, 5, 6]);
    gte.command(0x0c);
    assert_eq!(mac(&gte), [0, -3, 6, -3]);
    ir(&mut gte, [0, 4, 5, 6]);
    gte.command(0x0c | LM);
    assert_eq!(ir_read(&gte), [0, 0, 6, 0]);
    assert_eq!(flags(&gte), (1 << 31) | (1 << 24) | (1 << 22));
}

fn multiply(gte: &mut Gte, matrix: u32, vector: u32, translation: u32) -> [i32; 3] {
    gte.command(0x12 | (matrix << 17) | (vector << 15) | (translation << 13));
    let [_, x, y, z] = mac(gte);
    [x, y, z]
}

#[test]
fn matrix_multiply_selectors() {
    let mut gte = Gte::new();
    matrix(&mut gte, ROTATION, [1, 2, 3, 4, 5, 6, 7, 8, 9]);
    matrix(&mut gte, LIGHT, [1, 0, 0, 0, 1, 0, 0, 0, 1]);
    matrix(&mut gte, COLOUR, [0, 0, 1, 0, 1, 0, 1, 0, 0]);
    gte.write_control(5, 1);
    gte.write_control(14, 1);
    gte.write_control(21, 1);
    vector(&mut gte, 0, [1, 1, 1]);
    vector(&mut gte, 1, [10, 20, 30]);
    vector(&mut gte, 2, [1, 10, 100]);
    assert_eq!(multiply(&mut gte, 0, 0, 0), [0x1006, 15, 24]);
    assert_eq!(multiply(&mut gte, 1, 1, 1), [10, 0x1014, 30]);
    assert_eq!(multiply(&mut gte, 2, 1, 3), [30, 20, 10]);
    // IR holds the last result.
    assert_eq!(multiply(&mut gte, 2, 3, 3), [10, 20, 30]);
    // The far colour: only the last two products remain.
    assert_eq!(multiply(&mut gte, 0, 2, 2), [320, 650, 980]);
    // The unassigned matrix.
    gte.write_data(6, 1);
    ir(&mut gte, [7, 0, 0, 0]);
    vector(&mut gte, 0, [1, 2, 3]);
    assert_eq!(multiply(&mut gte, 3, 0, 3), [37, 18, 30]);
}

/// Identity light and colour matrices, a normal of (0.5, 0.25, 0.125).
fn lit() -> Gte {
    let mut gte = Gte::new();
    matrix(&mut gte, LIGHT, IDENTITY);
    matrix(&mut gte, COLOUR, IDENTITY);
    vector(&mut gte, 0, [0x800, 0x400, 0x200]);
    vector(&mut gte, 1, [0x400, 0x400, 0x400]);
    vector(&mut gte, 2, [0x200, 0x200, 0x200]);
    ir(&mut gte, [0, 0x800, 0x400, 0x200]);
    gte.write_data(6, 0x2080_8080);
    for (index, far) in [(21, 0x100), (22, 0x200), (23, 0x2000)] {
        gte.write_control(index, far);
    }
    gte
}

#[test]
fn normal_colour_commands() {
    let mut gte = lit();
    gte.command(0x1e | SF | LM);
    assert_eq!(colours(&gte)[2], 0x2020_4080);
    let mut gte = lit();
    gte.command(0x20 | SF | LM);
    assert_eq!(colours(&gte), [0x2020_4080, 0x2040_4040, 0x2020_2020]);
    // A primary colour of 0x80 is one half.
    let mut gte = lit();
    gte.command(0x1b | SF | LM);
    assert_eq!(colours(&gte)[2], 0x2010_2040);
    let mut gte = lit();
    gte.command(0x3f | SF | LM);
    assert_eq!(colours(&gte), [0x2010_2040, 0x2020_2020, 0x2010_1010]);
    // The background colour is added after the light matrix.
    let mut gte = lit();
    gte.write_control(13, 0x100);
    gte.command(0x1e | SF | LM);
    assert_eq!(colours(&gte)[2], 0x2020_4090);
}

#[test]
fn commands_that_start_from_the_intermediate_vector() {
    let mut gte = lit();
    gte.command(0x1c | SF | LM);
    assert_eq!(colours(&gte)[2], 0x2010_2040);
    let mut gte = lit();
    gte.command(0x14 | SF | LM);
    assert_eq!(colours(&gte)[2], 0x2010_2040);
    let mut gte = lit();
    gte.command(0x29 | SF | LM);
    assert_eq!(colours(&gte)[2], 0x2010_2040);
}

#[test]
fn full_depth_cue_gives_the_far_colour() {
    for opcode in [0x10, 0x11, 0x13, 0x14, 0x29] {
        let mut gte = lit();
        gte.write_data(8, 0x1000);
        gte.command(opcode | SF | LM);
        assert_eq!(mac(&gte)[1..], [0x100, 0x200, 0x2000], "{opcode:#x}");
        assert_eq!(colours(&gte)[2], 0x20ff_2010, "{opcode:#x}");
        assert_eq!(flags(&gte), 1 << 19, "{opcode:#x}");
    }
    let mut gte = lit();
    gte.write_data(8, 0x1000);
    gte.command(0x16 | SF | LM);
    assert_eq!(colours(&gte), [0x20ff_2010; 3]);
}

#[test]
fn partial_depth_cue() {
    // Halfway from 0x100 to 0x300.
    let mut gte = Gte::new();
    ir(&mut gte, [0x800, 0x100, 0x100, 0x100]);
    for index in 21..24 {
        gte.write_control(index, 0x300);
    }
    gte.command(0x11 | SF);
    assert_eq!(ir_read(&gte), [0x800, 0x200, 0x200, 0x200]);
}

#[test]
fn depth_cue_of_the_colour_fifo() {
    let mut gte = Gte::new();
    gte.write_data(6, 0x5500_0000);
    for (index, colour) in [(20, 0x0011_2233), (21, 0x0044_5566), (22, 0x0077_8899)] {
        gte.write_data(index, colour);
    }
    gte.command(0x2a | SF);
    assert_eq!(colours(&gte), [0x5511_2233, 0x5544_5566, 0x5577_8899]);
}

#[test]
fn general_interpolation() {
    let mut gte = Gte::new();
    ir(&mut gte, [0x800, 0x100, 0x200, 0x300]);
    gte.command(0x3d | SF);
    assert_eq!(mac(&gte), [0, 0x80, 0x100, 0x180]);
    assert_eq!(colours(&gte)[2], 0x0018_1008);
    // The second form adds the accumulators.
    gte.command(0x3e | SF);
    assert_eq!(mac(&gte), [0, 0xc0, 0x180, 0x240]);
}

struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn state_round_trip() {
    let mut gte = lit();
    gte.command(0x13 | SF);
    let mut bytes = Bytes(Vec::new());
    gte.snapshot().put(&mut bytes);
    let mut snapshot = Snapshot::default();
    let mut reader = bytes.0.as_slice();
    snapshot.get(&mut reader).expect("same layout");
    assert!(reader.is_empty());
    let mut copy = Gte::new();
    copy.restore(snapshot).expect("valid state");
    assert_eq!(copy, gte);

    bytes.0[0] ^= 0x80;
    snapshot.get(&mut bytes.0.as_slice()).expect("same layout");
    assert!(copy.restore(snapshot).is_err());
    assert_eq!(copy, gte);
}
