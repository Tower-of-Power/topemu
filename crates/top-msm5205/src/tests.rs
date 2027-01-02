// SPDX-License-Identifier: MPL-2.0
//! Hand-computed codes and clock counts. No sample data.

use super::*;

fn edges(chip: &mut Msm5205, clocks: u16) -> (u16, u16) {
    let mut count = (0, 0);
    for _ in 0..clocks {
        match chip.clock() {
            Some(true) => count.0 += 1,
            Some(false) => count.1 += 1,
            None => {}
        }
    }
    count
}

#[test]
fn step_table_follows_the_published_ratio() {
    // floor(16 * 11^i / 10^i), exact in integers for the first entries.
    let (mut num, mut den) = (16_u128, 1_u128);
    for &step in &STEPS[..30] {
        assert_eq!(u128::from(step.unsigned_abs()), num / den);
        num *= 11;
        den *= 10;
    }
}

#[test]
fn codes_add_separately_truncated_terms() {
    let mut d = Decoder::RESET;
    d.decode(7, Overflow::Saturate);
    assert_eq!(
        d,
        Decoder {
            signal: 30,
            step: 8
        }
    );
    // Step 34: 4 + 34 + 17 + 8.
    d.decode(15, Overflow::Saturate);
    assert_eq!(
        d,
        Decoder {
            signal: -33,
            step: 16
        }
    );
    d.decode(0, Overflow::Saturate);
    assert_eq!(
        d,
        Decoder {
            signal: -24,
            step: 15
        }
    );
}

#[test]
fn the_board_selects_how_twelve_bits_overflow() {
    let top = Decoder {
        signal: 2040,
        step: 0,
    };
    let (mut held, mut wrapped) = (top, top);
    held.decode(7, Overflow::Saturate);
    wrapped.decode(7, Overflow::Wrap);
    assert_eq!((held.signal, wrapped.signal), (2047, -2026));
    let bottom = Decoder {
        signal: -2048,
        step: 48,
    };
    let (mut held, mut wrapped) = (bottom, bottom);
    held.decode(15, Overflow::Saturate);
    wrapped.decode(15, Overflow::Wrap);
    assert_eq!((held.signal, wrapped.signal), (-2048, -862));
    assert_eq!((held.step, wrapped.step), (48, 48));
}

#[test]
fn dividers_give_96_48_and_64_clocks() {
    for (pins, period) in [(4, 96), (5, 48), (6, 64)] {
        let mut chip = Msm5205::new(pins);
        assert_eq!(edges(&mut chip, period * 10), (10, 10));
        assert!(chip.valid());
    }
    let mut chip = Msm5205::new(7);
    assert_eq!(edges(&mut chip, 960), (0, 0));
}

#[test]
fn a_code_is_taken_six_clocks_after_vck_falls() {
    let mut chip = Msm5205::new(5);
    chip.write(7);
    edges(&mut chip, 48);
    assert!(!chip.vck());
    edges(&mut chip, 5);
    assert_eq!(chip.output(), 0);
    edges(&mut chip, 1);
    assert_eq!(chip.output(), 28);
    // Reset acts only at the next capture.
    chip.set_reset(true);
    edges(&mut chip, 47);
    assert_eq!(chip.output(), 28);
    edges(&mut chip, 1);
    assert_eq!(chip.output(), 0);
}

#[test]
fn a_slave_follows_vck_and_a_master_ignores_it() {
    let mut chip = Msm5205::new(7);
    chip.write(7);
    chip.set_vck(true);
    edges(&mut chip, 20);
    chip.set_vck(false);
    edges(&mut chip, 6);
    assert_eq!(chip.output(), 28);
    chip.set_pins(4);
    chip.set_vck(true);
    assert!(!chip.vck());
}

#[test]
fn three_bit_codes_use_the_upper_lanes() {
    let mut chip = Msm5205::new(3);
    chip.write(3);
    chip.set_vck(true);
    chip.set_vck(false);
    edges(&mut chip, 6);
    // Code 6 at step 16: 2 + 16 + 8.
    assert_eq!(chip.output(), 24);
    assert!(chip.valid());
}
