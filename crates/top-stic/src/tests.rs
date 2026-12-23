// SPDX-License-Identifier: MPL-2.0
//! Structure checks worked by hand from the register and word maps in
//! lib.rs.

use crate::{
    background::{Backdrop, Cell, Source, colour_stack, foreground_background},
    decode::{self, Target},
    object,
    registers::{Mode, Registers},
    timing::{Timing, Window},
};

#[test]
fn unimplemented_bits_read_as_one() {
    let registers = Registers::COLD;
    assert_eq!(registers.peek(0x00), 0x3800);
    assert_eq!(registers.peek(0x10), 0x0000);
    assert_eq!(registers.peek(0x20), 0x3fff);
    assert_eq!(registers.peek(0x32), 0x3ffc);
}

#[test]
fn writes_keep_only_implemented_bits() {
    let mut registers = Registers::COLD;
    registers.write(0x28, 0xffff);
    assert_eq!(registers.raw[0x28], 0x000f);
    assert_eq!(registers.peek(0x28), 0x3fff);
    assert_eq!(registers.validate(), Ok(()));
}

#[test]
fn strobes_act_by_access_direction() {
    let mut registers = Registers::COLD;
    registers.write(0x20, 0);
    assert!(registers.display_enable);
    registers.write(0x21, 0);
    assert_eq!(registers.mode, Mode::ForegroundBackground);
    assert_eq!(registers.read(0x21), 0x3fff);
    assert_eq!(registers.mode, Mode::ColourStack);
}

#[test]
fn an_object_never_reports_itself() {
    let mut registers = Registers::COLD;
    registers.collide(2, 0x03ff);
    assert_eq!(registers.raw[0x1a], 0x03fb);
}

#[test]
fn address_aliases() {
    assert_eq!(decode::read(0x0021), Some(Target::Register(0x21)));
    assert_eq!(decode::read(0x0061), Some(Target::Register(0x21)));
    assert_eq!(decode::read(0x4021), Some(Target::ModeStrobe));
    assert_eq!(decode::read(0x4000), None);
    assert_eq!(decode::read(0x3000), Some(Target::Grom(0)));
    assert_eq!(decode::read(0x3a05), Some(Target::Gram(5)));
    assert_eq!(decode::write(0x4028), Some(Target::Register(0x28)));
    assert_eq!(decode::write(0x0068), None);
    assert_eq!(decode::write(0x3800), Some(Target::Gram(0)));
    assert_eq!(decode::write(0x7805), Some(Target::Gram(5)));
    assert_eq!(decode::write(0xf9ff), Some(Target::Gram(0x01ff)));
    assert_eq!(decode::write(0x3000), None);
}

#[test]
fn colour_stack_words() {
    assert_eq!(
        colour_stack(0x0000),
        Cell::Card {
            source: Source::Grom,
            index: 0,
            foreground: 0,
            backdrop: Backdrop::Stack { advance: false },
        }
    );
    assert_eq!(
        colour_stack(0x2807),
        Cell::Card {
            source: Source::Gram,
            index: 0,
            foreground: 7,
            backdrop: Backdrop::Stack { advance: true },
        }
    );
    assert_eq!(colour_stack(0x168f), Cell::Squares([7, 1, 2, 3]));
    assert_eq!(colour_stack(0x368f), Cell::Squares([7, 1, 2, 7]));
}

#[test]
fn foreground_background_word() {
    assert_eq!(
        foreground_background(0x3e2a),
        Cell::Card {
            source: Source::Gram,
            index: 5,
            foreground: 2,
            backdrop: Backdrop::Colour(15),
        }
    );
}

#[test]
fn frame_windows() {
    let timing = Timing::NTSC;
    assert_eq!(timing.cycles_per_frame(), 14_934);
    assert_eq!(timing.window(0), Window::Registers);
    assert_eq!(timing.window(2900), Window::Graphics);
    assert_eq!(timing.window(3796), Window::Display);
    assert_eq!(Timing::PAL.cycles_per_frame(), 19_968);
}

#[test]
fn object_fields() {
    let decoded = object::decode(0x0700 | 20, 0x0f80 | 30, 0x3800 | (9 << 3) | 5);
    assert_eq!(decoded.x, 20);
    assert!(decoded.interacts && decoded.visible && decoded.double_width);
    assert_eq!(decoded.y, 30);
    assert!(decoded.tall && decoded.mirror_x && decoded.mirror_y);
    assert_eq!(decoded.height_shift, 3);
    assert_eq!(decoded.source, Source::Gram);
    assert_eq!(decoded.card, 9);
    assert_eq!(decoded.foreground, 13);
    assert!(decoded.behind);
}
