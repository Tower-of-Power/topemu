// SPDX-License-Identifier: MPL-2.0
//! Checks of the open images and of the choice to use them. The boot itself
//! is tested on the machine (`top-machine-intv`).

use alloc::{vec, vec::Vec};

use crate::{
    open_firmware::{EXECUTIVE, GROM, starts_here},
    profile::Model,
};

fn card(number: usize) -> &'static [u8] {
    &GROM[number * 8..][..8]
}

#[test]
fn the_stub_fits_the_socket_and_has_the_documented_entries() {
    // The Executive ROM drives ten bits.
    assert!(EXECUTIVE.iter().all(|word| *word < 0x400));
    let at = |address: usize| EXECUTIVE[address - 0x1000];
    // $1000: JD $1040.
    assert_eq!([at(0x1000), at(0x1001), at(0x1002)], [4, 0x0312, 0x40]);
    // $1004: PSHR R0. $1014: PULR R0, the saved flags.
    assert_eq!([at(0x1004), at(0x1014)], [0x0270, 0x02b0]);
    // A call to a service that is not there stops the processor.
    assert!(EXECUTIVE[0xf0..].iter().all(|word| *word == 0));
}

#[test]
fn characters_are_at_their_codes_and_all_different() {
    assert_eq!(card(0), [0; 8]);
    // "A", "0" and "_" as drawn in the source.
    assert_eq!(card(33), [0x10, 0x28, 0x44, 0x44, 0x7c, 0x44, 0x44, 0]);
    assert_eq!(card(16), [0x38, 0x4c, 0x54, 0x54, 0x54, 0x64, 0x38, 0]);
    assert_eq!(card(63), [0, 0, 0, 0, 0, 0, 0, 0x7c]);
    assert_eq!(card(95), [0x7c; 8]);
    for number in 0..95 {
        // A free column on each side keeps neighbours apart.
        assert!(card(number).iter().all(|row| row & 0x83 == 0), "{number}");
        assert!((0..number).all(|other| card(other) != card(number)));
    }
}

#[test]
fn shapes_follow_their_description() {
    assert_eq!(card(96), [0, 0, 0, 0, 0, 0, 0, 0xff]);
    assert_eq!(card(102)[0..2], [0, 0xff]);
    assert_eq!(card(103), [0x80; 8]);
    assert_eq!(card(109), [0xfe; 8]);
    assert_eq!(card(110), [0xff, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(card(125), [0x01; 8]);
    assert_eq!(card(126), [0; 8]);
    assert_eq!(card(127), [0xf0, 0xf0, 0xf0, 0xf0, 0, 0, 0, 0]);
    assert_eq!(card(141), [0xff; 8]);
    // Lines up and right.
    assert_eq!(card(145), [0x18, 0x18, 0x18, 0x1f, 0x1f, 0, 0, 0]);
    assert_eq!(card(158), [0x80, 0xc0, 0xe0, 0xf0, 0xf8, 0xfc, 0xfe, 0xff]);
    assert_eq!(card(161), [0xff, 0x7f, 0x3f, 0x1f, 0x0f, 0x07, 0x03, 0x01]);
    assert_eq!(card(165), [0x18, 0x18, 0x3c, 0x3c, 0x7e, 0x7e, 0xff, 0xff]);
    assert_eq!(card(169), [0x3c, 0x7e, 0xff, 0xff, 0xff, 0xff, 0x7e, 0x3c]);
    assert_eq!(card(171), [0xff, 0x81, 0x81, 0x81, 0x81, 0x81, 0x81, 0xff]);
    assert_eq!(card(173), [0xaa, 0x55, 0xaa, 0x55, 0xaa, 0x55, 0xaa, 0x55]);
    assert!(GROM[178 * 8..].iter().all(|row| *row == 0));
    // Mirrored pairs.
    let mirrored =
        |number: usize| -> Vec<u8> { card(number).iter().map(|row| row.reverse_bits()).collect() };
    let turned = |number: usize| -> Vec<u8> { card(number).iter().rev().copied().collect() };
    for (left, right) in [(158, 159), (160, 161), (162, 163), (168, 166)] {
        assert_eq!(mirrored(left), card(right));
    }
    assert_eq!(turned(165), card(167));
    for symmetric in [169, 170, 171, 172] {
        assert_eq!(mirrored(symmetric), card(symmetric));
        assert_eq!(turned(symmetric), card(symmetric));
    }
}

fn starts_on(model: Model, base: u16, image: &[u16]) -> bool {
    starts_here(model, |address| {
        let offset = address.checked_sub(base)?;
        image.get(usize::from(offset)).copied()
    })
}

/// A cartridge at `$5000` that starts on the stub, with `code` in it.
fn header(code: &[u16]) -> Vec<u16> {
    let mut image = vec![0; 0x40];
    // An empty title at $5014 and code after it: MOVR R5, R7.
    image[0xa..0xd].copy_from_slice(&[0x14, 0x50, 0x03c0]);
    image[0x14..0x17].copy_from_slice(&[126, 0, 0x00af]);
    image[0x20..0x20 + code.len()].copy_from_slice(code);
    image
}

#[test]
fn only_a_cartridge_that_needs_no_stock_code_starts_here() {
    let starts = |base, image: &[u16]| starts_on(Model::MasterComponent, base, image);
    assert!(!starts(0x5000, &[]));
    assert!(starts(0x5000, &header(&[])));
    // Without code after the title the Executive has to run the game.
    let mut plain = header(&[]);
    plain[0xc] = 0x0340;
    assert!(!starts(0x5000, &plain));
    // The flag alone is not enough: HLT after the title, a title that is not
    // in the cartridge, and one without an end.
    for (at, words) in [
        (0x16, [0, 0]),
        (0xa, [0x00, 0x60]),
        (0xa, [0xff, 0xff]),
        (0xa, [0x3f, 0x50]),
    ] {
        let mut broken = header(&[]);
        broken[at..at + 2].copy_from_slice(&words);
        assert!(!starts(0x5000, &broken), "{at:#x} {words:x?}");
    }

    // Boot ROM needs no header, but it must hold an instruction.
    for base in [0x7000, 0x4800] {
        assert!(starts(base, &[0x0002, 0x0017]));
        assert!(!starts(base, &[0x0000, 0x0017]));
        assert!(!starts(base, &[0x0400, 0x0017]));
        assert!(!starts(base, &[0x0004, 0x0118, 0x02bc]));
    }
}

#[test]
fn every_direct_jump_into_the_stock_code_counts() {
    const CONSOLES: [Model; 3] = [Model::MasterComponent, Model::Sears, Model::IntellivisionII];
    let none: &[Model] = &[];
    let all = &CONSOLES[..];
    // Only the Intellivision II has ROM at $0400-$04FF.
    let others = &CONSOLES[..2];
    // The link register R4, R5, R6 or none, and the interrupt enable left
    // alone, set or cleared: JSR, JSRE, JSRD, J, JE and JD.
    for link in 0..4 {
        for interrupts in 0..3 {
            for (target, consoles) in [
                (0x1001, none),
                (0x1abc, none),
                (0x1fff, none),
                // The graphics ROM also holds Executive code.
                (0x3000, none),
                (0x36a8, none),
                (0x37ff, none),
                (0x0400, others),
                (0x0423, others),
                (0x04ff, others),
                (0x0500, all),
                // The reset and the interrupt return.
                (0x1000, all),
                (0x1014, all),
                (0x2000, all),
                (0x3800, all),
                (0x5abc, all),
            ] {
                let high = (link << 8) | ((target >> 8) & 0xfc) | interrupts;
                let code = [0x0004, high, target & 0x3ff];
                for model in CONSOLES {
                    let starts = starts_on(model, 0x5000, &header(&code));
                    assert_eq!(starts, consoles.contains(&model), "{model:?} {code:x?}");
                }
            }
        }
    }
    // JSR R4, $1ABC and JSR R6, $1ABC as words, and JSR R5, $1ABC with upper
    // bits, which do not reach the decoder.
    for code in [
        [0x0004, 0x0018, 0x02bc],
        [0x0004, 0x0218, 0x02bc],
        [0xfc04, 0xfd18, 0xfebc],
    ] {
        assert!(!starts_on(Model::MasterComponent, 0x5000, &header(&code)));
    }
}
