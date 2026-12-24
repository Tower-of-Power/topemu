// SPDX-License-Identifier: MPL-2.0
//! AMD `Am29F010`: 128 KiB of 5 V flash memory in eight equal sectors.
//!
//! # Used in
//!
//! Any board with this chip. The owner connects the address and data lines,
//! and says how many of its ticks make a microsecond.
//!
//! # Overview
//!
//! Reads give the array. A sequence of writes is a command, which the chip
//! then carries out on its own while reads give its status. The array is in
//! the order of the chip, and so are the bits of each byte.
//!
//! [`Flash::run`] brings the chip to a tick. An owner calls it at each
//! [`Flash::next`], and before an access.
//!
//! # Commands
//!
//! Every sequence but the last four rows starts with `AA` to `555` and `55`
//! to `2AA`. Only address bits 10 to 0 count there (note 1).
//!
//! ```text
//! third write to 555   then                          effect
//! F0                                                 back to the array
//! 90                                                 identification
//! A0                   a byte to its address         program
//! 80                   AA to 555, 55 to 2AA, 10 to 555    erase the chip
//! 80                   AA to 555, 55 to 2AA, 30 to a sector  erase the sector
//!
//! alone, any address
//! F0                   back to the array
//! 30, to a sector      one more sector, while the chip waits for it
//! B0                   suspend the erase of sectors
//! 30                   resume it
//! ```
//!
//! Identification: address bits 7 to 0 select 0 maker, 1 device, 2 protection
//! of the sector.
//!
//! # Status
//!
//! ```text
//! bit 7   inverse of the programmed bit 7; 0 while erasing;
//!         1 in a suspended sector
//! bit 6   changes with each read; stands still in a suspended sector
//! bit 5   the operation went past its time limit
//! bit 3   the wait for further sectors is over
//! ```
//!
//! All of the above is `official` \[1].
//!
//! # Behaviour and quirks
//!
//! 1. The first revisions name `5555` and `2AAA` and the later ones `555` and
//!    `2AA`. A decoder of eleven bits takes both, and this one does.
//!    (`official` \[1] for the later ones, `reference` \[2] for the first.)
//! 2. A write that does not fit its sequence goes back to the array.
//!    (`official`.) It does not start a new sequence (`choice`).
//! 3. Programming only clears bits. The data sheet leaves two ways for a
//!    program operation that would have to set one: to end as if it were done, or
//!    to stop with bit 5 set until `F0`. This model does the second, after
//!    the longest time of an operation, and the bits that could be cleared
//!    are clear (`choice`).
//! 4. The chip waits 50 µs for further sectors, counted again from each one.
//!    `B0` ends the wait and suspends; any other command goes back to the
//!    array and nothing is erased. (`official`.)
//! 5. While it works the chip ignores writes, but for `B0` during the erase of
//!    sectors. (`official`.) The suspension comes at once (`choice`: the data
//!    sheet says at most 20 µs), and what was left of the erase is left when
//!    it resumes (`choice`).
//! 6. While an erase is suspended the other sectors can be read and
//!    programmed. (`official`.) A program operation in a suspended sector and
//!    a further erase have no effect (`choice`: the data sheet does not allow
//!    them).
//! 7. An operation takes the typical time: 7 µs for a byte, 1 s for an erase,
//!    of any number of sectors. (`official`. The longest are 300 µs and 15 s.)
//!    The array changes at the end (`choice`).
//! 8. Status bits without a definition read 0 (`choice`).
//! 9. No sector is protected, as the chip leaves the factory (`official`).
//!    Protection needs a voltage that a board does not have.
//! 10. The chip has no reset line. (`official`.)
//!
//! # References
//!
//! 1. AMD, *`Am29F010B`, 1 Megabit (128 K x 8-bit) CMOS 5.0 Volt-only, Uniform
//!    Sector Flash Memory*, data sheet 22336, revision C, 28 November 2000,
//!    pages 9 to 18, 24 and 28; the same tables in the sheet of the `Am29F010A`.
//! 2. MAME, `src/devices/machine/intelfsh.cpp:268-269, 880-1080`.

#![no_std]
#![forbid(unsafe_code)]

use top_state::{MemBlock, MemClass, MemId, Pod};

/// Bytes in the array.
pub const BYTES: usize = 0x2_0000;
/// Address bits that the chip has.
const ADDRESS: u32 = 0x1_FFFF;
/// Bytes in a sector.
pub const SECTOR_BYTES: usize = 0x4000;
/// What an erased byte holds.
pub const ERASED: u8 = 0xFF;
/// Maker code of AMD.
pub const MAKER: u8 = 0x01;
/// Device code.
pub const DEVICE: u8 = 0x20;

/// Times in microseconds (notes 3, 4 and 7).
const PROGRAM: u64 = 7;
const PROGRAM_LIMIT: u64 = 300;
const WAIT: u64 = 50;
const ERASE: u64 = 1_000_000;

/// How far a command sequence has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Step {
    Start = 0,
    /// After `AA`.
    First = 1,
    /// After `55`.
    Second = 2,
    /// After `A0`.
    Program = 3,
    /// After `80`.
    Erase = 4,
    /// After `80`, `AA`.
    EraseFirst = 5,
    /// After `80`, `AA`, `55`.
    EraseSecond = 6,
}

/// What the chip does on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Work {
    Idle = 0,
    Program = 1,
    /// A program operation that would have to set a bit (note 3).
    Stuck = 2,
    /// The same past its time limit.
    Failed = 3,
    /// Waits for further sectors.
    Wait = 4,
    Erase = 5,
    EraseChip = 6,
}

/// The chip without its array.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct State {
    #[id(1)]
    step: Step,
    #[id(2)]
    work: Work,
    /// Tick at which the work ends.
    #[id(3)]
    until: u64,
    /// Reads give the identification.
    #[id(4)]
    identify: bool,
    /// Address and value of the last program operation.
    #[id(5)]
    address: u32,
    #[id(6)]
    value: u8,
    /// Sectors of the erase, one bit each.
    #[id(7)]
    sectors: u8,
    /// The erase is suspended, with this many ticks still to run.
    #[id(8)]
    suspended: bool,
    #[id(9)]
    left: u64,
    /// Status bit 6 of the last read.
    #[id(10)]
    toggle: bool,
}

impl State {
    const fn new() -> Self {
        Self {
            step: Step::Start,
            work: Work::Idle,
            until: 0,
            identify: false,
            address: 0,
            value: 0,
            sectors: 0,
            suspended: false,
            left: 0,
            toggle: false,
        }
    }

    /// Tick of the next change that the chip makes on its own.
    #[must_use]
    pub const fn next(&self) -> Option<u64> {
        match self.work {
            Work::Idle | Work::Failed => None,
            _ => Some(self.until),
        }
    }

    /// Whether a chip with `microsecond` ticks in a microsecond can be in
    /// this state at tick `now`.
    #[must_use]
    pub fn is_valid(&self, microsecond: u64, now: u64) -> bool {
        let longest = match self.work {
            Work::Idle | Work::Failed => u64::MAX,
            Work::Program => PROGRAM * microsecond,
            Work::Stuck => PROGRAM_LIMIT * microsecond,
            Work::Wait => WAIT * microsecond,
            Work::Erase | Work::EraseChip => ERASE * microsecond,
        };
        let erases = matches!(self.work, Work::Wait | Work::Erase | Work::EraseChip);
        self.until.saturating_sub(now) <= longest
            && (self.address as usize) < BYTES
            && self.left <= ERASE * microsecond
            // Work starts from the last step of a sequence.
            && (self.work == Work::Idle || self.step == Step::Start && !self.identify)
            && !(erases && self.suspended)
            && (self.sectors != 0) == (erases || self.suspended)
    }
}

/// The sector of an address, as a set of one.
const fn sector(address: u32) -> u8 {
    1 << ((address & ADDRESS) as usize / SECTOR_BYTES)
}

/// The chip.
pub struct Flash {
    state: State,
    array: MemBlock,
    /// Ticks in a microsecond.
    microsecond: u64,
}

impl Flash {
    /// An erased chip.
    #[must_use]
    pub fn new(array: MemId, microsecond: u64) -> Self {
        let mut array = MemBlock::new(array, MemClass::Durable, BYTES);
        let filled = array.fill(0, BYTES, ERASED);
        debug_assert!(filled, "the block has the size of the chip");
        Self {
            state: State::new(),
            array,
            microsecond,
        }
    }

    /// Puts an image in the array. Returns `false` for one of another size.
    pub fn set_image(&mut self, image: &[u8]) -> bool {
        image.len() == BYTES && self.array.write(0, image)
    }

    /// The array, in the order of the chip.
    #[must_use]
    pub const fn array(&self) -> &MemBlock {
        &self.array
    }

    /// The array, for a saved state.
    pub const fn array_mut(&mut self) -> &mut MemBlock {
        &mut self.array
    }

    #[must_use]
    pub const fn state(&self) -> State {
        self.state
    }

    /// Takes a state that [`State::is_valid`] accepts.
    pub const fn load_state(&mut self, state: State) {
        self.state = state;
    }

    /// As [`State::next`].
    #[must_use]
    pub const fn next(&self) -> Option<u64> {
        self.state.next()
    }

    /// Runs the chip to tick `now` and the changes on it.
    pub fn run(&mut self, now: u64) {
        while self.next().is_some_and(|next| next <= now) {
            self.change();
        }
    }

    /// Makes the next change.
    fn change(&mut self) {
        let state = &mut self.state;
        match state.work {
            Work::Idle | Work::Failed => {}
            Work::Program | Work::Stuck => {
                state.work = if state.work == Work::Stuck {
                    Work::Failed
                } else {
                    Work::Idle
                };
                let at = state.address as usize;
                let old = self.array.get(at).unwrap_or(ERASED);
                let stored = self.array.set(at, old & state.value);
                debug_assert!(stored, "the address is inside the chip");
            }
            Work::Wait => {
                state.work = Work::Erase;
                state.until += ERASE * self.microsecond;
            }
            Work::Erase | Work::EraseChip => {
                state.work = Work::Idle;
                let sectors = core::mem::take(&mut state.sectors);
                for index in 0..BYTES / SECTOR_BYTES {
                    if sectors >> index & 1 != 0 {
                        let at = index * SECTOR_BYTES;
                        let erased = self.array.fill(at, SECTOR_BYTES, ERASED);
                        debug_assert!(erased, "the sector is inside the chip");
                    }
                }
            }
        }
    }

    /// Reads at the tick to which the chip has run.
    pub fn read(&mut self, address: u32) -> u8 {
        let state = &mut self.state;
        if state.work != Work::Idle {
            state.toggle = !state.toggle;
            let high = match state.work {
                Work::Program | Work::Stuck | Work::Failed => !state.value & 0x80,
                _ => 0,
            };
            return high
                | u8::from(state.toggle) << 6
                | u8::from(state.work == Work::Failed) << 5
                | u8::from(matches!(state.work, Work::Erase | Work::EraseChip)) << 3;
        }
        if state.identify {
            return match address & 0xFF {
                0 => MAKER,
                1 => DEVICE,
                // Also: 2, no protection (note 9).
                _ => 0,
            };
        }
        if state.suspended && sector(address) & state.sectors != 0 {
            return 0x80 | u8::from(state.toggle) << 6;
        }
        self.array
            .get((address & ADDRESS) as usize)
            .unwrap_or(ERASED)
    }

    /// Writes at tick `now`, to which the chip has run.
    pub fn write(&mut self, now: u64, address: u32, value: u8) {
        let state = &mut self.state;
        match (state.work, value) {
            (Work::Idle, _) => self.command(now, address, value),
            (Work::Failed, 0xF0) => state.work = Work::Idle,
            (Work::Wait, 0x30) => {
                state.sectors |= sector(address);
                state.until = now + WAIT * self.microsecond;
            }
            (Work::Wait | Work::Erase, 0xB0) => {
                state.left = if state.work == Work::Wait {
                    ERASE * self.microsecond
                } else {
                    state.until.saturating_sub(now)
                };
                state.work = Work::Idle;
                state.suspended = true;
            }
            (Work::Wait, _) => {
                state.work = Work::Idle;
                state.sectors = 0;
            }
            _ => {}
        }
    }

    fn command(&mut self, now: u64, address: u32, value: u8) {
        let state = &mut self.state;
        let step = core::mem::replace(&mut state.step, Step::Start);
        state.step = match (step, address & 0x7FF, value) {
            (Step::Start, 0x555, 0xAA) => Step::First,
            (Step::First, 0x2AA, 0x55) => Step::Second,
            (Step::Second, 0x555, 0xA0) => Step::Program,
            (Step::Second, 0x555, 0x80) if !state.suspended => Step::Erase,
            (Step::Erase, 0x555, 0xAA) => Step::EraseFirst,
            (Step::EraseFirst, 0x2AA, 0x55) => Step::EraseSecond,
            (Step::Second, 0x555, 0x90) => {
                state.identify = true;
                return;
            }
            // Every value is data here, F0 too, or it could not be stored.
            (Step::Program, ..) => return self.program(now, address, value),
            (Step::EraseSecond, 0x555, 0x10) => {
                state.sectors = 0xFF;
                return self.start(now, Work::EraseChip, ERASE);
            }
            (Step::EraseSecond, _, 0x30) => {
                state.sectors = sector(address);
                return self.start(now, Work::Wait, WAIT);
            }
            (Step::Start, _, 0x30) if state.suspended && !state.identify => {
                state.suspended = false;
                state.work = Work::Erase;
                state.until = now + state.left;
                return;
            }
            _ => {
                state.identify = false;
                return;
            }
        };
    }

    fn program(&mut self, now: u64, address: u32, value: u8) {
        let address = address & ADDRESS;
        self.state.identify = false;
        if self.state.suspended && sector(address) & self.state.sectors != 0 {
            return;
        }
        self.state.address = address;
        self.state.value = value;
        let old = self.array.get(address as usize).unwrap_or(ERASED);
        if old & value == value {
            self.start(now, Work::Program, PROGRAM);
        } else {
            self.start(now, Work::Stuck, PROGRAM_LIMIT);
        }
    }

    const fn start(&mut self, now: u64, work: Work, time: u64) {
        self.state.identify = false;
        self.state.work = work;
        self.state.until = now + time * self.microsecond;
    }
}

#[cfg(test)]
mod tests;
