// SPDX-License-Identifier: MPL-2.0
//! Unit tests for the bit-plane shifters and the colours of the bit planes.

extern crate std;

use std::vec::Vec;

use super::color::{Look, Mode, playfields, sprite_base};
use super::shift::{Control, Resolution, Shifters, repeated, scroll};
use super::*;

const WIDTHS: [(u16, u16); 4] = [(0, 16), (BPL32, 32), (BPAGEM, 32), (BPL32 | BPAGEM, 64)];
/// `BPLCON0` for one plane in each resolution, and the length of a pixel.
const RESOLUTIONS: [(u16, u16); 3] = [(0x1000, 4), (0x1000 | HIRES, 2), (0x1000 | SHRES, 1)];

/// Runs `count` pixels from `start` and returns the plane bits.
fn run(shifters: &mut Shifters, start: u16, count: u16, control: Control) -> Vec<u8> {
    (start..start + count)
        .map(|counter| shifters.step(counter, control))
        .collect()
}

/// `BPLCON1` with the same scroll value for both playfields.
fn both(value: u16) -> u16 {
    let field = ((value & 0xC0) << 4) | ((value & 3) << 8) | ((value >> 2) & 0x0F);
    field | (field << 4)
}

#[test]
fn scroll_bits_are_spread_over_the_register() {
    assert_eq!(scroll(0x0000), [0, 0]);
    assert_eq!(scroll(0x000F), [0x3C, 0]);
    assert_eq!(scroll(0x00F0), [0, 0x3C]);
    assert_eq!(scroll(0x0300), [3, 0]);
    assert_eq!(scroll(0x0C00), [0xC0, 0]);
    assert_eq!(scroll(0x3000), [0, 3]);
    assert_eq!(scroll(0xC000), [0, 0xC0]);
    for value in 0..=255_u8 {
        assert_eq!(scroll(both(u16::from(value))), [value; 2]);
    }
}

/// The check in the header of [`super`]: a fetch from `DDFSTRT` = `$38`
/// starts at the normal `DIWSTRT`.
#[test]
fn the_normal_fetch_starts_at_the_normal_window() {
    let mut shifters = Shifters::default();
    shifters.write(0, repeated(0x8001, 0), 0);
    let control = Control::new(0x1000, 0, 0);
    let line = run(&mut shifters, 0x7C * 4, 32 * 4, control);
    let lit: Vec<_> = (0..line.len()).filter(|&at| line[at] != 0).collect();
    let first = (0x81 - 0x7C) * 4;
    let expected: Vec<_> = (first..first + 4).chain(first + 60..first + 64).collect();
    assert_eq!(lit, expected);
}

#[test]
fn every_scroll_value_moves_the_word_in_each_width_and_resolution() {
    for (fmode, bits) in WIDTHS {
        for (bplcon0, length) in RESOLUTIONS {
            let period = bits * length;
            for value in 0..256 {
                let mut shifters = Shifters::default();
                shifters.write(0, (1 << 63) | (1 << (64 - bits)), fmode);
                let control = Control::new(bplcon0, both(value), fmode);
                let line = run(&mut shifters, 0, 2 * period + 8, control);
                let first = value % period + 4;
                let last = first + (bits - 1) * length;
                for (at, &pixel) in (0..).zip(&line) {
                    let lit = (first..first + length).contains(&at)
                        || (last..last + length).contains(&at);
                    assert_eq!(pixel, u8::from(lit), "{bits} {length} {value} {at}");
                }
            }
        }
    }
}

#[test]
fn the_playfields_scroll_apart() {
    let mut shifters = Shifters::default();
    for plane in (0..8).rev() {
        shifters.write(plane, 1 << 63, BPL32 | BPAGEM);
    }
    let control = Control::new(BPU3, 0x0002 | 0x0050, BPL32 | BPAGEM);
    let line = run(&mut shifters, 0, 64, control);
    for (at, &pixel) in (0..).zip(&line) {
        let expected = match at {
            12..=15 => 0x55,
            24..=27 => 0xAA,
            _ => 0,
        };
        assert_eq!(pixel, expected, "{at}");
    }
}

#[test]
fn a_plane_switched_off_shows_the_rest_of_its_word() {
    let mut shifters = Shifters::default();
    shifters.write(1, repeated(0xFFFF, 0), 0);
    shifters.write(0, repeated(0xFFFF, 0), 0);
    let two = Control::new(0x2000, 0, 0);
    let one = Control::new(0x1000, 0, 0);
    let mut line = run(&mut shifters, 0, 32, two);
    shifters.write(0, repeated(0xFFFF, 0), 0);
    line.extend(run(&mut shifters, 32, 96, one));
    assert!(line[4..68].iter().all(|&pixel| pixel == 3));
    assert!(line[68..].iter().all(|&pixel| pixel == 1));
}

#[test]
fn the_other_planes_wait_for_plane_1() {
    let mut shifters = Shifters::default();
    let control = Control::new(0x2000, 0, 0);
    shifters.write(1, repeated(0xFFFF, 0), 0);
    assert!(run(&mut shifters, 0, 64, control).iter().all(|&p| p == 0));
    shifters.write(0, 0, 0);
    // Too late for this copy.
    shifters.write(1, 0, 0);
    assert_eq!(run(&mut shifters, 64, 8, control)[4..], [2; 4]);
}

#[test]
fn the_width_changes_with_the_next_word() {
    let mut shifters = Shifters::default();
    shifters.write(0, repeated(0xFFFF, 0), 0);
    assert_eq!(shifters.width, 0);
    shifters.write(1, 0, BPL32);
    assert_eq!(shifters.width, 0);
    shifters.write(0, 0, BPL32);
    assert_eq!(shifters.width, 1);
    shifters.write(0, 0, BPL32 | BPAGEM);
    assert_eq!(shifters.width, 2);
}

#[test]
fn a_change_of_resolution_changes_the_length_of_the_next_pixels() {
    let mut shifters = Shifters::default();
    shifters.write(0, repeated(0xA000, 0), 0);
    let mut line = run(&mut shifters, 0, 4, Control::new(0x1000, 0, 0));
    line.extend(run(&mut shifters, 4, 12, Control::new(0x9000, 0, 0)));
    assert_eq!(line, [0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 1, 1, 0, 0, 0, 0]);
}

#[test]
fn too_many_planes_load_nothing() {
    for (bplcon0, fmode, planes) in [
        (0x4000 | HIRES, 0, 4),
        (0x5000 | HIRES, 0, 0),
        (BPU3 | HIRES, BPL32, 8),
        (0x2000 | SHRES, 0, 2),
        (0x3000 | SHRES, 0, 0),
        (0x4000 | SHRES, BPAGEM, 4),
        (0x5000 | SHRES, BPAGEM, 0),
        (BPU3 | SHRES, BPL32 | BPAGEM, 8),
        (BPU3, 0, 8),
    ] {
        assert_eq!(Control::new(bplcon0, 0, fmode).planes, planes);
    }
    assert_eq!(Resolution::new(HIRES | SHRES), Resolution::SuperHigh);
}

#[test]
fn a_written_word_fills_the_width() {
    assert_eq!(repeated(0x1234, 0), 0x1234_0000_0000_0000);
    assert_eq!(repeated(0x1234, BPL32), 0x1234_1234_0000_0000);
    assert_eq!(repeated(0x1234, BPAGEM), 0x1234_1234_0000_0000);
    assert_eq!(repeated(0x1234, 3), 0x1234_1234_1234_1234);
}

/// A table in which entry `n` is `n` in all three components.
fn ramp() -> Palette {
    let mut palette = Palette::black();
    for (number, entry) in (0_u32..).zip(&mut palette.entry) {
        *entry = number * 0x0001_0101;
    }
    palette
}

/// The entry a pixel shows, for the modes that show one of [`ramp`].
fn entry(look: Look, pixel: u8) -> u32 {
    let color = look.color(pixel, &ramp(), &mut 0);
    assert_eq!(color, (color & 0xFF) * 0x0001_0101);
    color & 0xFF
}

#[test]
fn the_mode_follows_the_control_bits() {
    for (bplcon0, bplcon2, mode) in [
        (0x5000, 0, Mode::Indexed),
        (0x6000, 0, Mode::HalfBrite),
        (0x6000 | HIRES, 0, Mode::HalfBrite),
        (0x6000, KILLEHB, Mode::Indexed),
        (0x7000, 0, Mode::Indexed),
        (BPU3, 0, Mode::Indexed),
        (0x6000 | DPF, 0, Mode::Dual),
        (BPU3 | DPF | SHRES, 0, Mode::Dual),
        (0x6000 | HAM, 0, Mode::Ham6),
        (0x7000 | HAM, 0, Mode::Ham8),
        (0x5000 | HAM, KILLEHB, Mode::Ham6),
        (0x6000 | HAM | DPF, 0, Mode::Ham6),
        (BPU3 | HAM, 0, Mode::Ham8),
        (BPU3 | HAM | SHRES, 0, Mode::Ham8),
    ] {
        assert_eq!(Mode::new(bplcon0, bplcon2), mode, "{bplcon0:04X}");
    }
}

#[test]
fn half_brite_halves_the_first_32_entries() {
    let half = Look::new(0x6000, 0, BPLCON3_RESET, BPLCON4_RESET);
    let full = Look::new(0x6000, KILLEHB, BPLCON3_RESET, BPLCON4_RESET);
    assert_eq!(entry(half, 0x1F), 0x1F);
    assert_eq!(entry(half, 0x3E), 0x0F);
    assert_eq!(entry(full, 0x3E), 0x3E);
    // The halves of the components do not mix.
    let mut palette = Palette::black();
    palette.entry[1] = 0x00FF_FFFF;
    assert_eq!(half.color(0x21, &palette, &mut 0), 0x007F_7F7F);
}

#[test]
fn playfields_take_every_second_plane() {
    assert_eq!(playfields(0x55), [15, 0]);
    assert_eq!(playfields(0xAA), [0, 15]);
    assert_eq!(playfields(0x01), [1, 0]);
    assert_eq!(playfields(0x20), [0, 4]);
    assert_eq!(playfields(0xC0), [8, 8]);
}

#[test]
fn the_playfield_in_front_hides_the_other() {
    let bplcon0 = BPU3 | DPF;
    let first = Look::new(bplcon0, 0, BPLCON3_RESET, BPLCON4_RESET);
    let second = Look::new(bplcon0, PF2PRI, BPLCON3_RESET, BPLCON4_RESET);
    // Playfield 1 has number 1 and playfield 2 has number 3.
    let pixel = 0b1011;
    assert_eq!(playfields(pixel), [1, 3]);
    assert_eq!((entry(first, pixel), entry(second, pixel)), (1, 11));
    for look in [first, second] {
        assert_eq!(entry(look, 0b0001), 1);
        assert_eq!(entry(look, 0b1010), 11);
        assert_eq!(entry(look, 0), 0);
    }
    // A priority field above 4 changes nothing here.
    let high = Look::new(bplcon0, 0x003F, BPLCON3_RESET, BPLCON4_RESET);
    assert_eq!(high, first);
}

#[test]
fn the_second_playfield_has_eight_offsets() {
    for (field, offset) in (0..).zip([0, 2, 4, 8, 16, 32, 64, 128]) {
        let look = Look::new(BPU3 | DPF, 0, field << 10, 0);
        assert_eq!(entry(look, 0b0010), offset + 1);
        assert_eq!(entry(look, 0b0001), 1);
    }
}

#[test]
fn ham6_changes_one_component() {
    let look = Look::new(0x6000 | HAM, 0, BPLCON3_RESET, BPLCON4_RESET);
    let palette = ramp();
    let mut held = 0x0012_3456;
    assert_eq!(look.color(0x1A, &palette, &mut held), 0x0012_34AA);
    assert_eq!(look.color(0x2B, &palette, &mut held), 0x00BB_34AA);
    assert_eq!(look.color(0x3C, &palette, &mut held), 0x00BB_CCAA);
    assert_eq!(look.color(0x0F, &palette, &mut held), 0x000F_0F0F);
    assert_eq!(held, 0x000F_0F0F);
}

#[test]
fn ham8_keeps_the_low_bits() {
    let look = Look::new(BPU3 | HAM, 0, BPLCON3_RESET, BPLCON4_RESET);
    let palette = ramp();
    let mut held = 0x0001_0203;
    assert_eq!(look.color(0xA9, &palette, &mut held), 0x0001_02AB);
    assert_eq!(look.color(0xFE, &palette, &mut held), 0x00FD_02AB);
    assert_eq!(look.color(0x07, &palette, &mut held), 0x00FD_06AB);
    assert_eq!(look.color(0xFC, &palette, &mut held), 0x003F_3F3F);
    // The mask changes the data ($A8 to $AC) and the code (1 to 2).
    let data = Look::new(BPU3 | HAM, 0, BPLCON3_RESET, 0x0400);
    let code = Look::new(BPU3 | HAM, 0, BPLCON3_RESET, 0x0300);
    assert_eq!(data.color(0xA9, &palette, &mut 0), 0x0000_00AC);
    assert_eq!(code.color(0xA9, &palette, &mut 0), 0x00A8_0000);
}

#[test]
fn ham_starts_from_the_border_and_from_other_modes() {
    let ham = Look::new(0x6000 | HAM, 0, BPLCON3_RESET, 0x0100);
    let indexed = Look::new(0x5000, 0, BPLCON3_RESET, 0);
    let mut palette = ramp();
    palette.entry[0] = 0x0011_2233;
    let mut held = 0x00FF_FFFF;
    assert_eq!(Look::border(&palette, &mut held), 0x0011_2233);
    // The mask turns data $E into $F.
    assert_eq!(ham.color(0x1E, &palette, &mut held), 0x0011_22FF);
    indexed.color(7, &palette, &mut held);
    assert_eq!(ham.color(0x21, &palette, &mut held), 0x0000_0707);
}

#[test]
fn the_mask_moves_the_entries_of_every_mode() {
    let look = |bplcon0| Look::new(bplcon0, 0, BPLCON3_RESET, 0x4011);
    assert_eq!(entry(look(0x5000), 3), 0x43);
    assert_eq!(entry(look(0x6000), 3), 0x43);
    assert_eq!(entry(look(BPU3 | DPF), 0), 0x40);
    assert_eq!(entry(look(BPU3 | DPF), 2), 0x49);
    assert_eq!(entry(look(0x6000 | HAM), 3), 0x43);
    assert_eq!(entry(look(BPU3 | HAM), 0x0C), 0x13);
    let half = Look::new(0x6000, 0, BPLCON3_RESET, 0x2000);
    assert_eq!((entry(half, 0x02), entry(half, 0x22)), (1, 2));
}

#[test]
fn sprites_have_their_own_banks() {
    for sprite in 0..8 {
        assert_eq!(sprite_base(BPLCON4_RESET, sprite, false), 16);
        let bank = if sprite % 2 == 0 { 0x50 } else { 0xE0 };
        assert_eq!(sprite_base(0xFF5E, sprite, false), bank);
        assert_eq!(sprite_base(0xFF5E, sprite, true), 0xE0);
    }
}

#[test]
fn the_table_can_be_read_back() {
    let mut palette = Palette::black();
    let bank = 0xA000;
    palette.write(0, bank, 5, 0x8ABC);
    palette.write(0, bank | LOCT, 5, 0x0123);
    assert_eq!(palette.rgb(5 * 32 + 5), 0x00A1_B2C3);
    assert_eq!(palette.read(0, bank, 5), None);
    assert_eq!(palette.read(RDRAM, bank, 5), Some(0x8ABC));
    assert_eq!(palette.read(RDRAM, bank | LOCT, 5), Some(0x0123));
    assert_eq!(palette.read(RDRAM, 0, 5), Some(0));
    let before = palette;
    palette.write(RDRAM, bank, 5, 0x0FFF);
    assert_eq!(palette, before);
}
