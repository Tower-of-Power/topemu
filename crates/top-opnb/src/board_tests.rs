// SPDX-License-Identifier: MPL-2.0
//! Board-contract fixtures for the shared chip (I-NG-SHARE1, #872).
//!
//! Every expected value is written out by hand from the chip header (sections
//! 1 to 4 and 8.1), in raw ticks, and never read back from the code under
//! test. Neo Geo CD has 882 ticks per YM input clock (its 8,056,000 Hz input
//! on a 7,105,392,000 Hz grid), and the chip divides that clock by 32 for the
//! SSG counter, by 144 for the FM and Timer A update and by 432 for the
//! ADPCM-A nibble.

extern crate alloc;

use super::*;
use alloc::vec::Vec;

const YM: u64 = 882;
const SSG: u64 = 32 * YM;
const FM: u64 = 144 * YM;
const ADPCM: u64 = 432 * YM;

fn reg(chip: &mut Opnb, bank: u8, address: u8, data: u8) {
    chip.write(4 + 2 * bank, address);
    chip.write(5 + 2 * bank, data);
}

fn run_to(chip: &mut Opnb, at: u64) {
    while chip.next() < at {
        let edge = chip.next();
        chip.service(edge, &[]);
    }
}

#[test]
fn cd_update_periods_in_ticks() {
    assert_eq!((SSG, FM, ADPCM), (28_224, 127_008, 381_024));
    assert_eq!(
        (FM_PERIOD, SSG_PERIOD, ADPCM_PERIOD),
        (127_008, 28_224, 381_024)
    );
    let mut chip = Opnb::power_on(0);
    let mut edges = Vec::new();
    while chip.next() <= 127_008 {
        let at = chip.next();
        let stems = chip.service(at, &[]);
        edges.push((at, stems.ssg.is_some(), stems.dac.is_some()));
    }
    assert_eq!(
        edges,
        [
            (28_224, true, false),
            (56_448, true, false),
            (84_672, true, false),
            (112_896, true, false),
            (127_008, false, true),
        ]
    );
    // Power-on edges are one period after the origin, so a later origin shifts them.
    let chip = Opnb::power_on(1_000);
    assert_eq!(chip.next(), 1_000 + 28_224);
}

#[test]
fn cd_continuation_is_valid_within_one_period() {
    let chip = Opnb::power_on(0);
    assert!(chip.valid_at(0));
    assert!(chip.valid_at(28_224));
    assert!(!chip.valid_at(28_225));
    assert!(!chip.valid_at(127_009));
}

/// Timer A counts FM updates, and its flag is a sticky request that the board
/// sees on the IRQ line until `$27` bit 4 resets it. A preload of 1,023 makes
/// the first expiry one update after the load.
#[test]
fn timer_a_irq_rises_at_the_update_edge_and_clears_by_the_reset_bit() {
    let mut chip = Opnb::power_on(0);
    reg(&mut chip, 0, 0x24, 0xff);
    reg(&mut chip, 0, 0x25, 3);
    reg(&mut chip, 0, 0x27, 0x05);
    run_to(&mut chip, 127_008 - 1);
    assert!(!chip.irq());
    assert_eq!(chip.read(4) & 3, 0);
    chip.service(127_008, &[]);
    assert!(chip.irq());
    assert_eq!(chip.read(4) & 3, 1);
    // The flag is sticky until the reset bit is written.
    run_to(&mut chip, 200_000);
    assert!(chip.irq());
    reg(&mut chip, 0, 0x27, 0x15);
    assert!(!chip.irq());
    assert_eq!(chip.read(4) & 3, 0);
    // The counter keeps running, so the next update raises it again.
    run_to(&mut chip, 254_016 - 1);
    assert!(!chip.irq());
    chip.service(254_016, &[]);
    assert!(chip.irq());
}
