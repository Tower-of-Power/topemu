// SPDX-License-Identifier: MPL-2.0
//! A GDBIOS block written for TopEmu.
//!
//! The block of the real cartridge comes from its firmware and is not
//! published. This one offers the same functions to a program and does their
//! work through a service port that only this board model has. It stands in for
//! firmware the user cannot supply and is no evidence about the hardware.
//!
//! ```text
//! $F16008  Long: the argument before a call, the result after it
//! $F1600C  Word: the number of the function to run
//! $F1600E  Word: a character for the connected computer, in the low byte
//! ```
//!
//! 1. Every other function stores D0, writes its number and loads D0. The board runs
//!    it on the write, so a function never waits.
//! 2. Functions 3 to 6 work as published. There is no memory card: function 9
//!    returns 0, and the serial numbers and every file function fail with -1.
//!    Function 26 hands its string over byte by byte. The others do nothing
//!    and return 0: the GPU read handler, the console reset and the LED.
//! 3. An entry of the table is code, here a branch to the function. `official`,
//!    \[1\] in [`super`].
//! 4. A caller that passes a 16-bit argument leaves the high half of D0
//!    undefined, so function 4 looks at the low half only. `official`, same.

use alloc::{boxed::Box, vec::Vec};

use super::GameDrive;

pub(super) const ARGUMENT_HIGH: u32 = 0xf1_6008;
pub(super) const ARGUMENT_LOW: u32 = 0xf1_600a;
pub(super) const CALL: u32 = 0xf1_600c;
pub(super) const TEXT: u32 = 0xf1_600e;

const VERSION: u16 = 0x0100;
const FUNCTIONS: u16 = 26;
/// Text for the connected computer, the last function.
const PRINT: u16 = 26;
const TABLE_END: u16 = 4 * (FUNCTIONS + 1);
const STUB_LEN: u16 = 22;

/// The block that command `$80` returns.
#[must_use]
pub fn block() -> Box<[u8]> {
    let mut words = Vec::from([VERSION, FUNCTIONS]);
    for function in 1..=FUNCTIONS {
        let stub = TABLE_END + (function - 1) * STUB_LEN;
        // BRA.W, whose displacement counts from its second word.
        words.extend([0x6000, stub - (4 * function + 2)]);
    }
    for function in 1..=FUNCTIONS {
        if function == PRINT {
            words.extend([0x1018, 0x6708]); // MOVE.B (A0)+,D0; BEQ to the RTS
            words.extend([0x33c0, 0x00f1, 0x600e]); // MOVE.W D0,$F1600E
            words.extend([0x60f4, 0x4e75]); // BRA to the start; RTS
            words.extend([0x4e71; 4]); // NOP up to the length of a stub
            continue;
        }
        words.extend([0x23c0, 0x00f1, 0x6008]); // MOVE.L D0,$F16008
        words.extend([0x33fc, function, 0x00f1, 0x600c]); // MOVE.W #n,$F1600C
        words.extend([0x2039, 0x00f1, 0x6008]); // MOVE.L $F16008,D0
        words.push(0x4e75); // RTS
    }
    words.into_iter().flat_map(u16::to_be_bytes).collect()
}

impl GameDrive {
    /// Run a function with its argument in the service port.
    pub(super) fn call(&mut self, function: u16) {
        let argument = self.state.service;
        let [high, low] =
            [argument >> 16, argument & 0xffff].map(|half| u16::try_from(half).unwrap_or_default());
        self.state.service = match function {
            3 => u32::from(VERSION),
            4 => {
                self.enable_writes(low != 0);
                0
            }
            5 => {
                self.set_page(high, low);
                0
            }
            6 => {
                for page in 0..6 {
                    let bank = (argument >> (4 * u32::from(page))) & 15;
                    self.set_page(page, u16::try_from(bank).unwrap_or_default());
                }
                0
            }
            7 | 8 | 10..=17 | 20..=23 => u32::MAX,
            _ => 0,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_branches_to_its_own_function() {
        let block = block();
        let word = |at: usize| u16::from_be_bytes([block[at], block[at + 1]]);
        assert_eq!(block.len(), 680);
        assert_eq!([word(0), word(2)], [0x0100, 26]);
        for function in 1..=26 {
            let entry = 4 * function;
            assert_eq!(word(entry), 0x6000);
            let stub = entry + 2 + usize::from(word(entry + 2));
            if function == usize::from(PRINT) {
                // Both branches count from the word behind them.
                assert_eq!([word(stub + 2), word(stub + 10)], [0x6708, 0x60f4]);
                assert_eq!(word(stub + 12), 0x4e75);
                continue;
            }
            assert_eq!(usize::from(word(stub + 8)), function);
            assert_eq!(word(stub + 20), 0x4e75);
        }
    }
}
