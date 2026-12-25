// SPDX-License-Identifier: MPL-2.0
//! Pixel path of the video interface.

#![allow(
    clippy::cast_possible_truncation,
    clippy::decimal_bitwise_operands,
    reason = "test data is cut from random numbers, and dots are counted in decimal"
)]

use top_n64::scan::{DOTS, Scan};
use top_n64::vi::{Register, Vi, ctrl};
use top_rdp::{Dram, TextureSource};

const BYTES: usize = 0x1_0000;

/// Main memory of 64 KiB; the rest reads zero.
struct Memory {
    halves: Vec<(u16, u8)>,
    /// It has a fast way for halfwords in a row.
    fast: bool,
}

impl TextureSource for Memory {
    fn read(&mut self, _: u32) -> [u8; 8] {
        unreachable!("the video interface reads halfwords")
    }
}

impl Dram for Memory {
    fn read_half(&mut self, address: u32) -> (u16, u8) {
        let index = address as usize / 2;
        self.halves.get(index).copied().unwrap_or_default()
    }

    fn read_halves(&mut self, address: u32, halves: &mut [(u16, u8)]) -> bool {
        let index = address as usize / 2;
        let found = self.halves.get(index..index + halves.len());
        if let Some(found) = found.filter(|_| self.fast) {
            halves.copy_from_slice(found);
        }
        self.fast && found.is_some()
    }

    fn write_half(&mut self, address: u32, value: u16, hidden: u8) {
        self.halves[address as usize / 2] = (value, hidden);
    }

    fn write_byte(&mut self, _: u32, _: u8, _: bool) {
        unreachable!("the video interface does not write")
    }
}

/// The registers of a picture of 24 lines and 160 dots at the NTSC position.
fn picture(control: u32, width: u32, x_scale: u32, y_scale: u32) -> Vi {
    let mut vi = Vi::default();
    for (register, value) in [
        (Register::Ctrl, control),
        (Register::Width, width),
        (Register::VTotal, 525),
        (Register::HVideo, 108 << 16 | 268),
        (Register::VVideo, 37 << 16 | 85),
        (Register::XScale, x_scale),
        (Register::YScale, y_scale),
    ] {
        vi.write(register as u32, value);
    }
    vi
}

/// The lines of the next whole field.
fn field(vi: &mut Vi, memory: &mut Memory) -> Vec<[u32; DOTS]> {
    // The active lines are latched at the start of a field.
    while vi.active_lines == 0 || vi.get(Register::VCurrent) > 1 {
        vi.next_line();
    }
    let mut scan = Scan::default();
    (0..263)
        .map(|_| {
            let mut dots = [0; DOTS];
            scan.line(vi, memory, &mut dots);
            vi.next_line();
            dots
        })
        .collect()
}

/// Random words, the same as in the program that made [`DIGESTS`].
struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

/// Digests of the pictures of [`matches_the_reference`], made with the
/// software renderer named in the crate header. They cover both formats, all
/// four modes, and the filters and scales in random combinations.
#[rustfmt::skip]
const DIGESTS: [u64; 96] = [
    0x7734_f843_93f6_b9cf,
    0x0580_e1e5_b6f9_4ffe,
    0xc791_7bd4_e4fe_14c5,
    0x5906_3cff_c4a6_1dfe,
    0x4814_6fd8_0c73_f445,
    0xad38_1a9a_78b0_9807,
    0xb8d8_4b86_dfac_9f77,
    0x3a24_bfce_b69b_2f83,
    0x80f6_d548_9165_589f,
    0x53a5_280b_dc65_217f,
    0x3e4c_5a99_e0f6_dcaf,
    0x74ef_ed8e_9f0a_1cf6,
    0xa504_3388_3e0b_50fe,
    0x542d_12ea_63f7_0e31,
    0x5c09_8dea_0b8a_34f3,
    0xa990_e896_b048_c4b9,
    0x099e_0155_9a69_4ed9,
    0x59ec_0b07_26f2_ff27,
    0x0b36_a621_43bb_c1da,
    0xad84_b34b_ee8d_a552,
    0x2043_6025_93a8_ed09,
    0x51ea_3b34_e25c_9371,
    0x9d95_67dd_48a9_2f47,
    0x1d7d_0c99_0445_7afc,
    0x18a2_bbf5_26bc_b5b7,
    0x60f8_2279_0f0b_bf97,
    0x7a9d_e1d8_2a1b_4ec9,
    0x538a_0180_86ab_e227,
    0xef05_c8c1_08fd_f4e5,
    0x56b4_7037_2a63_8e0f,
    0x2ed3_f665_e54a_b989,
    0x8466_7a99_9d2b_a6dc,
    0xbe91_b9b4_5cce_fa29,
    0x6ca7_862c_0bec_708f,
    0xbb88_a961_57e6_61e1,
    0x0ae6_29a0_2692_346d,
    0xaa4c_f434_986e_7209,
    0x3d26_7550_ed39_2fcb,
    0x45dd_0442_a759_2d77,
    0x36b8_6ef3_5c1b_5959,
    0xcbe4_c5d4_36bb_d4aa,
    0xb431_e2cb_a18b_bd95,
    0xee42_2b7e_45ec_1d0b,
    0xa938_63d0_8fdf_6d47,
    0x2359_bf09_70e3_182b,
    0x0716_6d63_0709_3b95,
    0xfee3_8b85_431f_8e1d,
    0x588c_a028_d02e_cacf,
    0x5a54_fcfd_71ae_298c,
    0xb52f_ff27_aac3_8077,
    0xe21d_2500_72c2_4f63,
    0xd905_ff60_9f06_9b79,
    0x45d6_cef2_2df4_c24f,
    0xd1aa_fbc3_108c_f5f3,
    0xe663_ad1e_caf6_a8be,
    0x3e0c_3f4b_4533_9b11,
    0xd723_9336_4908_33b3,
    0xd599_dc0f_1e9e_78c2,
    0x9843_a4dd_7956_504a,
    0x6294_46ad_9363_be19,
    0x5fde_000e_85b7_2415,
    0x693c_1ce7_2ff6_8185,
    0x3217_d043_896b_04a5,
    0x1e15_73b6_02cc_cc63,
    0x6366_aba5_18c1_7417,
    0xa531_77a1_aa1a_f538,
    0x654d_57a7_8428_816d,
    0x03d3_8c03_f001_7a58,
    0x9835_5dd8_8235_b3e7,
    0x709f_899b_f673_a20f,
    0x99a7_2f37_f31c_dcdd,
    0x2f7c_cac8_0bc0_ba6f,
    0xfb15_97ec_2890_20fb,
    0x39b9_f997_7690_c2a5,
    0x8aba_a624_807e_7f31,
    0xefac_b5fa_92d9_6608,
    0xa7d4_da0a_162f_d785,
    0x3e9f_c2ca_b3f8_cca5,
    0x2d34_87ca_fcae_8f99,
    0xb2f8_f715_170b_a6b5,
    0x3c74_af60_3bb5_fb1f,
    0x5eaa_f750_8858_3d04,
    0x1d4d_5337_992d_ccc2,
    0xf2f6_a516_622b_3a7c,
    0x4260_506b_d498_6e1c,
    0xec20_52bb_e355_fbdf,
    0xc726_9c37_ac41_a7f7,
    0x7d13_fcd0_c1fb_8532,
    0xbd53_9ad6_c3cd_20ad,
    0x864a_e907_eee0_df83,
    0x92a4_d615_8d76_6fdd,
    0xaacd_f129_68a4_8c0b,
    0x9b27_8fd1_25fc_3da1,
    0x138c_5edc_f04e_e593,
    0x9ffc_d210_fe3e_b7d9,
    0x149f_8c96_d33d_4d1f,
];

#[test]
fn matches_the_reference() {
    let mut wrong = Vec::new();
    for (case, wanted) in (0..).zip(DIGESTS) {
        let mut random = Random(0x9e37_79b9 + case);
        for _ in 0..8 {
            random.next();
        }
        let mask = if case & 1 == 0 { 0xe739 } else { 0xffff };
        let covered = random.next() & 3;
        let halves = (0..BYTES / 2)
            .map(|index| {
                let bits = random.next();
                let mut value = (bits & mask) as u16;
                let mut ninth = (bits >> 16 & 3) as u8;
                if bits >> 18 & 3 <= covered {
                    value |= if index & 1 == 0 { 1 } else { 0xe1 };
                    ninth = 3;
                }
                (value, ninth)
            })
            .collect();
        let mut memory = Memory { halves, fast: true };

        let bits = random.next();
        let (deep, mode) = (case >> 1 & 1, case >> 2 & 3);
        let width = (random.next() % 64 + 16) & !3;
        let mut control = 2
            | deep
            | (bits & 1) << 3
            | (bits >> 1 & 1) << 4
            | mode << ctrl::AA_MODE_SHIFT
            | (bits >> 2 & 1) << 16;
        let origin = 0x400 + (random.next() & 0x3ff8);
        let mut x_scale = random.next() % 0x700 + 0x100;
        let mut x_offset = random.next() & 0xfff;
        let mut y_scale = random.next() % 0xc00 + 1;
        let mut y_offset = random.next() & 0x3ff;
        if case % 5 == 0 {
            y_scale = 0x400;
        }
        if case % 7 == 0 {
            x_scale = 0x200;
        }
        if case % 11 == 0 {
            (x_offset, y_offset) = (0, 0);
        }
        if mode == 3 && deep == 0 && x_scale <= 0x200 {
            // The reference reads other neighbours here.
            control &= !(ctrl::DIVOT | ctrl::DEDITHER);
        }
        let mut vi = picture(
            control,
            width,
            x_offset << 16 | x_scale,
            y_offset << 16 | y_scale,
        );
        vi.write(Register::Origin as u32, origin);

        // The two ways to read a row show the same.
        let lines = field(&mut vi, &mut memory);
        memory.fast = false;
        assert!(lines == field(&mut vi, &mut memory), "case {case}");

        let mut digest = 0xcbf2_9ce4_8422_2325_u64;
        for dots in &lines[18..42] {
            for dot in &dots[108..268] {
                for byte in &dot.to_be_bytes()[1..] {
                    digest = (digest ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3);
                }
            }
        }
        if digest != wanted {
            wrong.push((case, control));
        }
    }
    assert!(wrong.is_empty(), "cases and control registers: {wrong:x?}");
}

#[test]
fn active_area() {
    let mut memory = Memory {
        halves: vec![(0xffff, 3); BYTES / 2],
        fast: true,
    };
    let mut vi = picture(ctrl::TYPE_16 | ctrl::AA_MODE, 160, 0x400, 0x400);
    let lines = field(&mut vi, &mut memory);
    let lit = |dots: &[u32; DOTS]| dots.iter().filter(|dot| **dot != 0).count();
    assert_eq!(lines.iter().filter(|dots| lit(dots) != 0).count(), 24);
    assert_eq!(lit(&lines[17]), 0);
    assert_eq!(lit(&lines[18]), 160 - 15);
    assert_eq!(lines[18][115], 0);
    assert_eq!(lines[18][116], 0x00f8_f8f8);
    assert_eq!(lines[41][260], 0x00f8_f8f8);
    assert_eq!(lines[41][261], 0);

    // No area, and an area that ends before it starts.
    for area in [0, 268 << 16 | 108, 1023 << 16 | 1023] {
        vi.write(Register::HVideo as u32, area);
        let lines = field(&mut vi, &mut memory);
        assert!(lines.iter().all(|dots| lit(dots) == 0));
    }
    // The widest area with the largest scale stays in bounds.
    vi.write(Register::HVideo as u32, 1023);
    vi.write(Register::XScale as u32, 0x0fff_0fff);
    vi.write(Register::Ctrl as u32, ctrl::TYPE_32 | ctrl::DIVOT);
    field(&mut vi, &mut memory);
}

#[test]
fn an_early_replicated_line_repeats_its_first_pixels() {
    let mut memory = Memory {
        halves: vec![(0xffff, 3); BYTES / 2],
        fast: true,
    };
    // Two dots show one pixel. 32 pixels of 32 bits, and 64 of 16 bits.
    for (depth, copy, limit) in [(ctrl::TYPE_32, 64, 64), (ctrl::TYPE_16, 128, 128)] {
        let mut vi = picture(depth | ctrl::AA_MODE, 160, 0x200, 0x400);
        for start in [40, limit - 1, limit] {
            vi.write(Register::HVideo as u32, start << 16 | 500);
            let line = field(&mut vi, &mut memory)[18];
            for dot in start + 8..493 {
                let garbage = start < limit && ((dot - start) / copy) & 1 != 0;
                assert_eq!(line[dot as usize] == 0, garbage, "{depth} {start} {dot}");
            }
        }
    }
}

#[test]
fn both_fields_use_the_same_line_numbers() {
    // Pins a choice of the model, not a console result: U-5162.
    let mut memory = Memory {
        halves: vec![(0xffff, 3); BYTES / 2],
        fast: true,
    };
    let mode = ctrl::TYPE_16 | ctrl::AA_MODE | ctrl::SERRATE;
    let mut vi = picture(mode, 160, 0x400, 0x400);
    vi.write(Register::VTotal as u32, 524);
    field(&mut vi, &mut memory);
    for parity in [0, 1] {
        let mut lines = 0;
        while vi.get(Register::VCurrent) != parity {
            vi.next_line();
            lines += 1;
            assert!(lines < 1000, "no field {parity}");
        }
        let lines = field(&mut vi, &mut memory);
        let lit = (0..263).filter(|line| lines[*line][200] != 0);
        assert!(lit.eq(18..42), "field {parity}");
    }
}

#[test]
fn the_position_goes_on_when_registers_change() {
    // Each row of the frame buffer has its number as the colour.
    let halves = (0..BYTES / 2)
        .map(|index| (((index / 16) as u16) << 1 | 1, 3))
        .collect();
    let mut memory = Memory { halves, fast: true };
    let mut vi = picture(ctrl::TYPE_16 | ctrl::AA_MODE, 16, 0, 0x400);
    // A scale of zero shows the first pixel of the row on the whole line,
    // and an active area from dot 128 on avoids rule 10.
    vi.write(Register::HVideo as u32, 128 << 16 | 268);
    while vi.active_lines == 0 || vi.get(Register::VCurrent) > 1 {
        vi.next_line();
    }
    let mut scan = Scan::default();
    let mut rows = Vec::new();
    for line in 0..28 {
        if line == 20 {
            // Half the scale, another offset, a buffer 16 rows further.
            vi.write(Register::YScale as u32, 0x0200_0200);
            vi.write(Register::Origin as u32, 16 * 32);
        }
        let mut dots = [0; DOTS];
        scan.line(&vi, &mut memory, &mut dots);
        if line >= 18 {
            rows.push(dots[200] >> 3);
        }
        vi.next_line();
    }
    assert_eq!(rows, [0, 1, 18, 18, 19, 19, 20, 20, 21, 21]);
}

#[test]
fn gamma_dither_changes_the_lowest_bits() {
    let mut memory = Memory {
        halves: vec![(0x8421, 3); BYTES / 2],
        fast: true,
    };
    let mode = ctrl::TYPE_16 | ctrl::AA_MODE;
    let mut vi = picture(mode | ctrl::GAMMA_DITHER, 160, 0x400, 0x400);
    let shades = |vi: &mut Vi, memory: &mut Memory| {
        let lines = field(vi, memory);
        let mut shades: Vec<_> = lines[18][116..261].iter().map(|dot| dot & 0xff).collect();
        shades.sort_unstable();
        shades.dedup();
        shades
    };
    assert_eq!(shades(&mut vi, &mut memory), [0x80, 0x81]);
    vi.write(Register::Ctrl as u32, mode | ctrl::GAMMA);
    // 2 * sqrt(0x80 * 64)
    assert_eq!(shades(&mut vi, &mut memory), [180]);
}
