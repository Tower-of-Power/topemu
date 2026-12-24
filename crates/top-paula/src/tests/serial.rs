// SPDX-License-Identifier: MPL-2.0
//! The serial port.

extern crate std;

use std::vec::Vec;

use super::super::*;
use crate::serial::{SERDATR_OVRUN, SERDATR_RBF, SERDATR_RXD, SERDATR_TBE, SERDATR_TSRE};

/// Runs with the output connected to the input. Returns the clocks at which
/// `source` was requested, and clears it each time.
fn loopback(paula: &mut PaulaState, clocks: u32, source: u16) -> Vec<u32> {
    let mut seen = Vec::new();
    let mut now = 0;
    while now < clocks {
        paula.serial.set_receive_pin(paula.serial_output());
        now += paula.run(clocks - now);
        if paula.intreq & source != 0 {
            paula.write_intreq(source);
            seen.push(now);
        }
    }
    paula.serial.set_receive_pin(paula.serial_output());
    seen
}

#[test]
fn a_loopback_sends_and_receives_at_two_rates() {
    // 9600 baud on PAL, and the rate of MIDI.
    for period in [368, 113] {
        let bit = u32::from(period) + 1;
        let mut paula = PaulaState::reset();
        paula.serial.period = period;
        assert_eq!(paula.serdatr(), SERDATR_TBE | SERDATR_TSRE | SERDATR_RXD);
        paula.write_serdat(0x0100 | 0xA5);
        paula.write_serdat(0x0100 | 0x3C);
        // The second word waits in the buffer.
        assert_eq!(paula.serdatr() & (SERDATR_TBE | SERDATR_TSRE), 0);
        // The middle of the stop bit, and one clock for the request.
        let received = loopback(&mut paula, 10 * bit, INT_RBF);
        assert_eq!(received, [9 * bit + bit / 2 + 1]);
        assert_eq!(paula.serial.received, 0x01A5);
        assert_eq!(paula.serdatr() & (SERDATR_TBE | SERDATR_TSRE), SERDATR_TBE);
        let received = loopback(&mut paula, 10 * bit, INT_RBF);
        assert_eq!(received, [9 * bit + bit / 2 + 1]);
        assert_eq!(paula.serdatr(), 0x3800 | 0x013C);
    }
}

#[test]
fn nine_data_bits() {
    let mut paula = PaulaState::reset();
    paula.serial.period = 0x8000 | 0x63;
    for word in [0x0355, 0x02AA] {
        paula.write_serdat(word);
        assert_eq!(loopback(&mut paula, 1100, INT_RBF), [1051]);
        assert_eq!(paula.serial.received, word);
    }
}

#[test]
fn the_buffer_is_empty_again_at_the_start_of_each_word() {
    let mut paula = PaulaState::reset();
    paula.serial.period = 99;
    paula.write_serdat(0x01FF);
    assert_eq!(loopback(&mut paula, 10, INT_TBE), [1]);
    paula.write_serdat(0x01FF);
    assert_eq!(loopback(&mut paula, 2000, INT_TBE), [991]);
    assert_eq!(paula.serdatr() & SERDATR_TSRE, SERDATR_TSRE);
}

#[test]
fn the_highest_set_bit_ends_a_word() {
    for (word, bits) in [(0x0000, 1), (0x0001, 2), (0x0100, 10), (0x8000, 17)] {
        let mut paula = PaulaState::reset();
        paula.serial.period = 9;
        paula.write_serdat(word);
        let mut clocks = 0;
        while paula.serdatr() & SERDATR_TSRE == 0 {
            clocks += paula.run(1);
        }
        assert_eq!(clocks, bits * 10, "{word:#x}");
        assert!(paula.serial_output());
    }
}

#[test]
fn a_word_that_is_not_taken_is_lost() {
    let mut paula = PaulaState::reset();
    paula.serial.period = 9;
    for (word, flags) in [(0x0111, SERDATR_RBF), (0x0122, SERDATR_RBF | SERDATR_OVRUN)] {
        paula.write_serdat(word);
        let _ = loopback(&mut paula, 110, 0);
        assert_eq!(paula.serdatr() & 0xC3FF, flags | word);
    }
    paula.write_intreq(INT_RBF);
    assert_eq!(paula.serdatr() & 0xC3FF, 0x0122);
}

#[test]
fn a_break_holds_the_output_low() {
    let mut paula = PaulaState::reset();
    assert!(paula.serial_output());
    paula.write_adkcon(SET_CLR | ADK_UARTBRK);
    assert!(!paula.serial_output());
    paula.serial.set_receive_pin(false);
    assert_eq!(paula.serdatr() & SERDATR_RXD, 0);
}
