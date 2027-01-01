// SPDX-License-Identifier: MPL-2.0
//! Atari slapstic, parts 137412-103 to 137412-110.
//!
//! **Used in**: Atari System 2 (105 *Paperboy*, 107 *720 Degrees*, 108
//! *Super Sprint*, 109 *Championship Sprint*, 110 *APB*), and the same parts
//! in Atari System 1 and *Gauntlet* hardware (103, 104, 106).
//!
//! # Overview
//!
//! A 20-pin custom chip that watches the address bus and drives two bank
//! select outputs. There is no data connection: a program chooses a bank by
//! the addresses it touches, in an order that differs from part to part. A
//! copied program without the chip, or with the chip of another game, sees
//! the wrong bank. \[1] 70-190
//!
//! # Connection
//!
//! | Pins | Function |
//! | --- | --- |
//! | A13..A0 | address; on a 16-bit bus they are CPU address bits 14:1 |
//! | /CS | the access is in the region of the chip |
//! | CLK | the access is complete |
//! | BS1, BS0 | the bank |
//!
//! [`Slapstic::access`] is one clock: an address and the select. The owner
//! must feed **every** access of the processor, in order, because one of the
//! sequences breaks on any access in between.
//!
//! # Sequences
//!
//! All start with a selected access to address 0, which *arms* the chip.
//! "Selected" means with /CS low. The addresses are in the table `SECRETS`.
//!
//! 1. **Direct**: armed, then a selected access to one of the four bank
//!    addresses. Other accesses may come in between.
//! 2. **Alternate**: armed, then (a) any access, selected or not, whose low
//!    seven bits match; (b) at once, a selected access to one address; (c) at
//!    once, a selected access to one of four consecutive addresses, which
//!    picks the bank; (d) some time later, a selected access to any of the
//!    four bank addresses, which applies it.
//! 3. **Bitwise**: armed, then (a) a selected access to a block of sixteen
//!    addresses; (b) a selected access to any bank address, which copies the
//!    bank to a work register; (c) any number of selected accesses in the
//!    block, each of which changes one bit; (d) a selected access to the
//!    eight addresses after the block, which applies the work register.
//!
//! # Behaviour and quirks
//!
//! 1. Power-up selects bank 3. \[1] 270-469 (single-source).
//! 2. A selected access to address 0 in the middle of a sequence starts
//!    over. \[1] 971-1260 (single-source).
//! 3. A wrong access at (b) or (c) of the alternate sequence returns to the
//!    armed state, not to the idle one. \[1] 1010-1075 (single-source).
//! 4. The four bit-changing addresses swap meaning after every change: on
//!    odd changes they are clear 0, set 0, clear 1, set 1; on even ones, set
//!    1, clear 1, set 0, clear 0. \[1] 1180-1222 (single-source).
//! 5. When an address fits two sequences, a bank address wins over the
//!    alternate one, and that over the bitwise one. \[1] 942-967
//!    (single-source).
//! 6. The bank is held in dynamic cells and is lost a few seconds after the
//!    clock stops. \[1] 183-190 (single-source). Not modelled: a processor
//!    that runs never stops the clock.
//!
//! # Known unknowns
//!
//! - How each board drives /CS is a property of the board. For Atari System 2
//!   it is [U-6541](../../../docs/unknowns/U-6541-atarisy2-slapstic-wiring.md).
//! - Parts 101 and 102 accept (b) only outside their region, and parts 111
//!   to 118 add a number to the bank instead of changing bits. They have no
//!   user here and are not modelled.
//!
//! # References
//!
//! No official description is known.
//!
//! - \[1] MAME 0.284, commit `7b4d4c14e943847628522d5b9ea053600ac4faf1`,
//!   `src/mame/atari/slapstic.cpp`: description 70-190, tables 270-469,
//!   states 848-1260. Read for behaviour and for the secret addresses,
//!   which are contents of the chips. No code copied.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests;

use top_state::{Pod, StateError};

/// The address pins.
const PINS: u16 = 0x3fff;

/// The addresses one part listens to.
struct Secret {
    /// Address of bank 0. The bank number is in the two bits at `shift`.
    bank: u16,
    shift: u32,
    /// Alternate sequence: the low seven bits of the first access.
    begin: u16,
    /// Alternate sequence: the second access.
    confirm: u16,
    /// Alternate sequence: bank 0 of the third access.
    choose: u16,
    /// Bitwise sequence: the block of sixteen addresses.
    block: u16,
}

impl Secret {
    const fn new(bank: u16, shift: u32, sequence: [u16; 3], block: u16) -> Self {
        let [begin, confirm, choose] = sequence;
        Self {
            bank,
            shift,
            begin,
            confirm,
            choose,
            block,
        }
    }

    /// The bank whose direct address this is.
    const fn direct(&self, address: u16) -> Option<u8> {
        if address & !(3 << self.shift) == self.bank {
            Some((address >> self.shift & 3).to_le_bytes()[0])
        } else {
            None
        }
    }
}

/// A part, by the last three digits of its number.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
#[repr(u8)]
pub enum Part {
    P103 = 103,
    P104 = 104,
    P105 = 105,
    P106 = 106,
    P107 = 107,
    P108 = 108,
    P109 = 109,
    P110 = 110,
}

/// By part, from 103. Two pairs of parts listen to the same addresses.
const SECRETS: [Secret; 8] = [
    Secret::new(0x0040, 4, [0x2d, 0x3d14, 0x3d24], 0x34c0),
    Secret::new(0x0020, 3, [0x69, 0x3735, 0x3764], 0x3d90),
    Secret::new(0x0010, 2, [0x3d, 0x0092, 0x00a4], 0x35b0),
    Secret::new(0x0008, 1, [0x2b, 0x0052, 0x0064], 0x3da0),
    Secret::new(0x0018, 1, [0x6b, 0x3d52, 0x3d64], 0x00a0),
    Secret::new(0x0028, 1, [0x1f, 0x3772, 0x3764], 0x0060),
    Secret::new(0x0008, 1, [0x2b, 0x0052, 0x0064], 0x3da0),
    Secret::new(0x0040, 4, [0x2d, 0x3d14, 0x3d24], 0x34c0),
];

/// What the next access can do.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
#[repr(u8)]
enum Stage {
    Idle = 0,
    Armed = 1,
    /// Alternate sequence, before (b).
    Confirm = 2,
    /// Alternate sequence, before (c).
    Choose = 3,
    /// Alternate sequence, before (d).
    Apply = 4,
    /// Bitwise sequence, before (b).
    Copy = 5,
    /// Bitwise sequence, before an odd change.
    Odd = 6,
    /// Bitwise sequence, before an even change.
    Even = 7,
}

/// The chip.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Slapstic {
    #[id(1)]
    part: Part,
    #[id(2)]
    stage: Stage,
    #[id(3)]
    bank: u8,
    /// The bank a sequence is preparing.
    #[id(4)]
    work: u8,
}

impl Slapstic {
    /// Tag of the chip's state in every machine that has one. The layout is
    /// registered in `schemas/shared.lock`.
    pub const CHUNK: [u8; 4] = *b"SLAP";
    pub const VERSION: u16 = 1;

    /// The chip after power-up.
    #[must_use]
    pub const fn new(part: Part) -> Self {
        Self {
            part,
            stage: Stage::Idle,
            bank: 3,
            work: 0,
        }
    }

    /// The bank select outputs.
    #[inline]
    #[must_use]
    pub const fn bank(&self) -> u8 {
        self.bank
    }

    /// Whether only a selected access to address 0 can have an effect. An
    /// owner that knows an access is another one can skip it.
    #[inline]
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.stage == Stage::Idle
    }

    /// One access of the processor.
    #[inline]
    pub fn access(&mut self, address: u16, selected: bool) {
        if !self.is_idle() || selected && address & PINS == 0 {
            self.follow(address & PINS, selected);
        }
    }

    fn follow(&mut self, address: u16, selected: bool) {
        let secret = &SECRETS[usize::from(self.part as u8 - Part::P103 as u8)];
        let direct = secret.direct(address).filter(|_| selected);
        let block = selected && address & !0x0f == secret.block;
        self.stage = match self.stage {
            Stage::Armed => {
                if let Some(bank) = direct {
                    self.bank = bank;
                    Stage::Idle
                } else if address & 0x7f == secret.begin {
                    Stage::Confirm
                } else if block {
                    Stage::Copy
                } else {
                    Stage::Armed
                }
            }
            _ if selected && address == 0 => Stage::Armed,
            Stage::Confirm if selected && address == secret.confirm => Stage::Choose,
            Stage::Choose if selected && address & !3 == secret.choose => {
                self.work = (address & 3).to_le_bytes()[0];
                Stage::Apply
            }
            Stage::Confirm | Stage::Choose => Stage::Armed,
            Stage::Apply if direct.is_some() => self.apply(),
            Stage::Copy if direct.is_some() => {
                self.work = self.bank;
                Stage::Odd
            }
            Stage::Odd if block => {
                self.change(address & 3);
                Stage::Even
            }
            Stage::Even if block => {
                self.change(!address & 3);
                Stage::Odd
            }
            Stage::Odd | Stage::Even if selected && address & !7 == secret.block + 0x10 => {
                self.apply()
            }
            waiting => waiting,
        };
    }

    fn apply(&mut self) -> Stage {
        self.bank = self.work;
        Stage::Idle
    }

    /// Changes one bit of the work register: clear 0, set 0, clear 1, set 1.
    /// The codes of an even change are these with all bits inverted.
    fn change(&mut self, code: u16) {
        let bit = if code & 2 == 0 { 1 } else { 2 };
        if code & 1 == 0 {
            self.work &= !bit;
        } else {
            self.work |= bit;
        }
    }

    /// Checks the invariants a restored state must satisfy.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] when the part is not the one on
    /// the board, or a bank has more than two bits.
    pub fn validate(&self, part: Part) -> Result<(), StateError> {
        if self.part == part && self.bank < 4 && self.work < 4 {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}
