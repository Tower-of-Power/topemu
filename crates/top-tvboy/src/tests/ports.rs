// SPDX-License-Identifier: MPL-2.0
//! Electrical returns, MCU overrides and sync signals.

use super::*;
use Button::{A, Down, Left, Pause, Right, StartB, Up};
use top_mc6847::{FS_LOW_START_LINE, HSYNC_START_DOT};

const FS: u64 = FS_LOW_START_LINE as u64 * LINE_TICKS;

#[test]
fn each_contact_only_pulls_its_column_low_on_a_selected_row() {
    for (button, row, bit) in [
        (A, 1, 2),
        (StartB, 1, 4),
        (Pause, 1, 8),
        (Up, 2, 2),
        (Down, 2, 4),
        (Left, 2, 8),
        (Right, 2, 16),
    ] {
        let mut inputs = Inputs::default();
        inputs.set_button(button, true);
        for p1 in 0..=3 {
            let low = if p1 & row == 0 { bit } else { 0 };
            assert_eq!(inputs.returns(p1), 0x1e ^ low);
        }
        inputs.set_button(button, false);
        assert_eq!(inputs, Inputs::default());
    }
}

#[test]
fn firmware_scans_both_rows_and_preserves_simultaneous_directions() {
    for part in PARTS {
        let mut b = board(
            part,
            &[
                0x96, 3, 0x97, 0x80, // rows floating
                0x86, 3, 0x97, 0, // both low
                0x96, 3, 0x97, 0x81, // save combined returns
                0x86, 2, 0x97, 2, // actions
                0x96, 3, 0x97, 0x82, // save actions
                0x86, 1, 0x97, 2, // directions
                0x96, 3, 0x97, 0x83,
            ],
        );
        for button in [A, Pause, Down, Left, Right] {
            b.inputs.set_button(button, true);
        }
        run(&mut b, 48 * E_TICKS);
        assert_eq!(b.peek(0x80), 0xde);
        assert_eq!(b.peek(0x81), 0xc0);
        assert_eq!(b.peek(0x82), 0xd4);
        assert_eq!(b.peek(0x83), 0xc2);
    }
}

#[test]
fn a_contact_change_at_falling_e_affects_that_read_only() {
    let mut b = board(Mc6801U4, &[0x86, 1, 0x97, 0, 0x96, 3, 0xd6, 3]);
    let first = 10 * E_TICKS - CLOCK_TICKS;
    run(&mut b, first);
    assert_eq!(b.mcu().signals().phase, Phase::Sample);
    b.inputs.set_button(Pause, true);
    run(&mut b, first + 1);
    b.inputs.set_button(Pause, false);
    run(&mut b, 13 * E_TICKS);
    assert_eq!(b.mcu().registers().d(), 0xd6de);
    // P10 going low while scanning also reached the U4 capture input.
    assert_ne!(b.peek(0x19) & 0x80, 0);
    assert_eq!(b.peek(0x1f), 9);
}

#[test]
fn u4_compare_owns_the_stick_row_only_while_enabled_and_driven() {
    let mut b = board(
        Mc6801U4,
        &[
            0x86, 0x40, 0x97, 0x17, // OE2 low level, P11 still input
            0x86, 2, 0x97, 2, 0x97, 0, // high data latch, enable P11
            0x96, 3, 0x97, 0x80, // save returns under compare control
            0x86, 0, 0x97, 0x17, // release compare, latch drives high
            0x96, 3, 0x97, 0x81,
        ],
    );
    b.inputs.set_button(Right, true);
    run(&mut b, 12 * E_TICKS);
    assert_eq!(b.peek(3), 0xde);
    run(&mut b, 40 * E_TICKS);
    assert_eq!(b.peek(0x80), 0xce);
    assert_eq!(b.peek(0x81), 0xde);
}

#[test]
fn p2_outputs_and_serial_takeover_override_closed_returns() {
    for part in PARTS {
        let mut b = board(
            part,
            &[
                0x86, 3, 0x97, 0, // both rows
                0x86, 4, 0x97, 3, 0x97, 1, // P22 high
                0x86, 2, 0x97, 0x11, // SCI transmit idle mark drives P24
                0x96, 3,
            ],
        );
        for button in [A, StartB, Pause, Right] {
            b.inputs.set_button(button, true);
        }
        run(&mut b, 7 * E_TICKS);
        assert_eq!(b.peek(3), 0xc0);
        run(&mut b, 15 * E_TICKS);
        assert_eq!(b.peek(3), 0xc4);
        run(&mut b, 23 * E_TICKS);
        assert_eq!(b.mcu().registers().a, 0xd4);
    }
}

#[test]
fn p17_tracks_horizontal_sync_unless_the_mcu_drives_it() {
    let mut b = board(Hd6801V0P, &[]);
    let fall = u64::from(HSYNC_START_DOT) * DOT_TICKS;
    run(&mut b, fall);
    assert_eq!(b.peek(2) & 0x80, 0x80);
    run(&mut b, fall + 1);
    assert_eq!(b.peek(2) & 0x80, 0);
    run(&mut b, LINE_TICKS);
    assert_eq!(b.peek(2) & 0x80, 0);
    run(&mut b, LINE_TICKS + 1);
    assert_eq!(b.peek(2) & 0x80, 0x80);
    let mut driven = board(Mc6801U4, &[0x86, 0x80, 0x97, 2, 0x97, 0]);
    run(&mut driven, fall + 1);
    assert!(driven.vdg().signals().hs_low);
    assert_eq!(driven.peek(2) & 0x80, 0x80);
}

#[test]
fn falling_fs_wakes_wait_and_the_pulse_expires_between_dots() {
    assert_eq!(IRQ_TICKS, 396_900);
    for part in PARTS {
        let mut b = board(part, &[0x8e, 0, 0xff, 0x0e, 0x3e]); // LDS, CLI, WAI
        run(&mut b, FS);
        assert!(!b.irq1_low());
        assert_eq!(b.mcu().execution(), Execution::Waiting);
        run(&mut b, FS + 1);
        assert!(b.irq1_low());
        run(&mut b, FS + IRQ_TICKS);
        assert!(b.irq1_low());
        assert_eq!(b.peek(0x80), 0x55);
        assert_eq!(b.mcu().registers().sp, 0xf8);
        run(&mut b, FS + IRQ_TICKS + 1);
        assert!(!b.irq1_low());
        assert!(b.vdg().signals().fs_low);
    }
}

#[test]
fn unmasking_during_low_fs_does_not_resurrect_an_expired_irq() {
    let mut b = board(
        Mc6801U4,
        &[
            0x8e, 0, 0xff, 0x86, 1, 0x97, 0, // select actions
            0x96, 3, 0x85, 2, 0x26, 0xfa, // wait for A with interrupts masked
            0x0e, 0x3e, // CLI, WAI
        ],
    );
    run(&mut b, FS + IRQ_TICKS + 1);
    b.inputs.set_button(A, true);
    run(&mut b, FS + 2 * LINE_TICKS);
    assert!(b.vdg().signals().fs_low);
    assert_eq!(b.mcu().execution(), Execution::Waiting);
    assert_eq!(b.peek(0x80), 0);
    run(&mut b, FIELD_TICKS + FS + LINE_TICKS);
    assert_eq!(b.peek(0x80), 0x55);
}
