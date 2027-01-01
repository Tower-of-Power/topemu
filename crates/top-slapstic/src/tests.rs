// SPDX-License-Identifier: MPL-2.0
//! Each sequence, by the addresses listed in the reference (lib.rs).

use std::format;
use std::vec::Vec;

use crate::{Part, Slapstic};

/// Bank addresses, then the two fixed accesses of the alternate sequence
/// and its bank 0, then the bitwise block.
type Row = (Part, [u16; 4], [u16; 3], u16);

const ROWS: [Row; 8] = [
    (
        Part::P103,
        [0x40, 0x50, 0x60, 0x70],
        [0x2d, 0x3d14, 0x3d24],
        0x34c0,
    ),
    (
        Part::P104,
        [0x20, 0x28, 0x30, 0x38],
        [0x69, 0x3735, 0x3764],
        0x3d90,
    ),
    (
        Part::P105,
        [0x10, 0x14, 0x18, 0x1c],
        [0x3d, 0x0092, 0x00a4],
        0x35b0,
    ),
    (
        Part::P106,
        [0x08, 0x0a, 0x0c, 0x0e],
        [0x2b, 0x0052, 0x0064],
        0x3da0,
    ),
    (
        Part::P107,
        [0x18, 0x1a, 0x1c, 0x1e],
        [0x6b, 0x3d52, 0x3d64],
        0x00a0,
    ),
    (
        Part::P108,
        [0x28, 0x2a, 0x2c, 0x2e],
        [0x1f, 0x3772, 0x3764],
        0x0060,
    ),
    (
        Part::P109,
        [0x08, 0x0a, 0x0c, 0x0e],
        [0x2b, 0x0052, 0x0064],
        0x3da0,
    ),
    (
        Part::P110,
        [0x40, 0x50, 0x60, 0x70],
        [0x2d, 0x3d14, 0x3d24],
        0x34c0,
    ),
];

fn select(chip: &mut Slapstic, addresses: &[u16]) {
    for &address in addresses {
        chip.access(address, true);
    }
}

#[test]
fn power_up_selects_bank_three() {
    for (part, ..) in ROWS {
        assert_eq!(Slapstic::new(part).bank(), 3);
    }
}

#[test]
fn direct_sequence() {
    for (part, banks, ..) in ROWS {
        for (number, address) in (0..).zip(banks) {
            let mut chip = Slapstic::new(part);
            select(&mut chip, &[banks[1]]);
            assert_eq!(chip.bank(), 3, "not armed");
            chip.access(0, false);
            select(&mut chip, &[banks[1]]);
            assert_eq!(chip.bank(), 3, "address 0 without select");
            // Other accesses may come in between, and the bank address needs
            // the select.
            select(&mut chip, &[0, 0x1234]);
            chip.access(banks[1], false);
            assert_eq!(chip.bank(), 3);
            select(&mut chip, &[0x2001, address]);
            assert_eq!(chip.bank(), number, "{part:?}");
            assert!(chip.is_idle());
        }
    }
}

#[test]
fn only_exact_bank_addresses_count() {
    for (part, banks, ..) in ROWS {
        for address in 1..0x4000 {
            let mut chip = Slapstic::new(part);
            select(&mut chip, &[0, address]);
            let expected = banks.iter().position(|&bank| bank == address);
            assert_eq!(usize::from(chip.bank()), expected.unwrap_or(3));
        }
    }
}

#[test]
fn alternate_sequence() {
    for (part, banks, [begin, confirm, choose], _) in ROWS {
        for bank in 0..4u8 {
            let mut chip = Slapstic::new(part);
            select(&mut chip, &[0]);
            // The first access needs no select and has seven bits.
            chip.access(0x1f80 | begin, false);
            select(&mut chip, &[confirm, choose + u16::from(bank)]);
            assert_eq!(chip.bank(), 3);
            select(&mut chip, &[0x1111]);
            chip.access(banks[2], false);
            assert_eq!(chip.bank(), 3);
            select(&mut chip, &[banks[usize::from(bank ^ 1)]]);
            assert_eq!(chip.bank(), bank, "{part:?}");
            assert!(chip.is_idle());
        }
    }
}

#[test]
fn an_access_in_between_breaks_the_alternate_sequence() {
    for (part, banks, [begin, confirm, choose], _) in ROWS {
        for broken in [
            [begin, 0x1111, confirm, choose],
            [begin, confirm, 0x1111, choose],
        ] {
            let mut chip = Slapstic::new(part);
            select(&mut chip, &[0]);
            select(&mut chip, &broken);
            // Back to armed, so a bank address acts as a direct one.
            select(&mut chip, &[banks[1]]);
            assert_eq!(chip.bank(), 1, "{part:?}");
        }
        // The second and third need the select.
        let mut chip = Slapstic::new(part);
        select(&mut chip, &[0, begin]);
        chip.access(confirm, false);
        select(&mut chip, &[choose, banks[2]]);
        assert_eq!(chip.bank(), 2, "{part:?}");
    }
}

#[test]
fn bitwise_sequence() {
    for (part, banks, _, block) in ROWS {
        // From bank 3: clear 0 (odd), clear 1 (even), set 0 (odd).
        let mut chip = Slapstic::new(part);
        select(&mut chip, &[0, block + 9, 0x1111, banks[0]]);
        assert_eq!(chip.bank(), 3);
        select(&mut chip, &[block, 0x1111, block + 4 + 1, block + 8 + 1]);
        assert_eq!(chip.bank(), 3);
        select(&mut chip, &[block + 0x15]);
        assert_eq!(chip.bank(), 1, "{part:?}");

        // From bank 1: set 1 (odd), clear 0 (even), clear 1 (odd), set 1,
        // (even), set 0 (odd), set 0 (even), clear 0 (odd).
        select(&mut chip, &[0, block, banks[3]]);
        for (code, bank) in [(3, 3), (3, 2), (2, 0), (0, 2), (1, 3), (2, 3), (0, 2)] {
            select(&mut chip, &[block + code]);
            let mut copy = chip;
            select(&mut copy, &[block + 0x10]);
            assert_eq!(copy.bank(), bank, "{part:?} {code}");
        }
    }
}

#[test]
fn address_zero_starts_over() {
    for (part, banks, [begin, confirm, choose], block) in ROWS {
        let sequences: [&[u16]; 5] = [
            &[begin],
            &[begin, confirm],
            &[begin, confirm, choose],
            &[block],
            &[block, banks[0], block],
        ];
        for sequence in sequences {
            let mut chip = Slapstic::new(part);
            select(&mut chip, &[0]);
            select(&mut chip, sequence);
            select(&mut chip, &[0, banks[2]]);
            assert_eq!(chip.bank(), 2, "{part:?} {sequence:x?}");
        }
    }
}

/// An idle chip ignores everything but the selected address 0, which is
/// what lets a board skip it.
#[test]
fn idle_ignores_other_accesses() {
    for (part, ..) in ROWS {
        let cold = Slapstic::new(part);
        for address in 0..0x4000 {
            let mut chip = cold;
            chip.access(address, false);
            assert_eq!(chip, cold);
            chip.access(address, true);
            assert_eq!(chip == cold, address != 0);
        }
    }
}

#[test]
fn state_layout_is_registered() {
    let lock = include_str!("../../../schemas/shared.lock");
    let digest = top_state::file::layout::<Slapstic>();
    let row = format!("534c4150 {} {digest:016x}", Slapstic::VERSION);
    assert!(lock.lines().any(|entry| entry == row), "{row}");
}

struct Wire(Vec<u8>);

impl top_state::Put for Wire {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

#[test]
fn state_round_trip() {
    use top_state::Pod;

    let mut chip = Slapstic::new(Part::P105);
    select(&mut chip, &[0, 0x3d, 0x92, 0xa5]);
    let mut wire = Wire(Vec::new());
    chip.put(&mut wire);
    let mut restored = Slapstic::new(Part::P110);
    restored.get(&mut wire.0.as_slice()).unwrap();
    assert_eq!(restored, chip);
    assert!(restored.validate(Part::P105).is_ok());
    assert!(restored.validate(Part::P107).is_err());
    select(&mut restored, &[0x10]);
    assert_eq!(restored.bank(), 1);
}
