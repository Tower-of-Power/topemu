// SPDX-License-Identifier: MPL-2.0
//! # Flash ROM
//!
//! ## Overview
//!
//! The board holds its region, its serial number and the player's settings in
//! a Fujitsu MBM29F002TC (5 V, first board) or MBM29LV002TC (3.3 V, later
//! boards). The part has 256 KiB, but its top address line is tied high, so
//! the console sees the upper 128 KiB. (part and wiring: single source \[2],
//! confidence medium; the sector table of the part fits the five partitions
//! exactly; size on the bus: official \[3] §4.1.3)
//!
//! [`Flash`] is the command machine. The array belongs to the owner, who calls
//! [`Flash::settle`] with the current time before each access. Time is in
//! nanoseconds from any fixed start.
//!
//! ## Sectors
//!
//! | Offset | Size | Contents |
//! |---|---|---|
//! | `0_0000` | 64 KiB | network and browser data |
//! | `1_0000` | 32 KiB | data of programs |
//! | `1_8000` | 8 KiB | reserved |
//! | `1_A000` | 8 KiB | factory data, write protected |
//! | `1_C000` | 16 KiB | system settings |
//!
//! (sizes: official \[1] Table 4; contents: consensus, homebrew library
//! `KallistiOS`; an 8 KiB protected area: official \[3] §4.1.3; which one:
//! single source \[2])
//!
//! ## Commands
//!
//! Every command starts with `AA` to `555` and `55` to `2AA`. Only the low 11
//! address bits count. (official \[1] Table 6, confidence high)
//!
//! | Third write to `555` | Then | Effect |
//! |---|---|---|
//! | `F0` | | back to the array; `F0` alone does the same |
//! | `90` | | identification: 0 maker, 1 device, 2 sector protection |
//! | `A0` | byte to its address | program |
//! | `80` | `AA`, `55`, `10` to `555` | erase the chip |
//! | `80` | `AA`, `55`, `30` to a sector | erase the sector |
//!
//! ## Behaviour and quirks
//!
//! 1. A write that does not fit the sequence goes back to the array. (official
//!    \[1], confidence high)
//! 2. Programming only clears bits. Trying to set one never ends: status bit 5
//!    comes after the time limit, and `F0` frees the chip. (official \[1],
//!    confidence high)
//! 3. An erase waits 50 µs for more sectors. Each further `30` restarts the
//!    wait; another command cancels everything. (official \[1], confidence high)
//! 4. During an operation reads give status: bit 7 is the inverse of the
//!    programmed bit or 0, bit 6 changes with each read, bit 5 is the time
//!    limit, bit 3 says that the wait for more sectors is over, and bit 2
//!    changes with each read of an erasing sector. (official \[1] Table 7,
//!    confidence high)
//! 5. `B0` suspends a sector erase, so that other sectors can be read and
//!    programmed; `30` resumes it. (official \[1], confidence high)
//! 6. A protected sector keeps its data: programming seems to work for 2 µs, an
//!    erase of only protected sectors for 100 µs. (official \[1], confidence
//!    high)
//! 7. A byte takes 8 µs and a sector 1 s, the typical values. (official \[1])
//!
//! ## Known unknowns
//!
//! U-5284 for the device code and the status bits without a definition, U-5282
//! for the contents.
//!
//! ## References
//!
//! 1. Fujitsu, *MBM29F002TC/MBM29F002BC*, data sheet DS05-20868-3E.
//! 2. MAME, `src/mame/sega/dccons.cpp`, notes on the flash ROM.
//! 3. Sega Enterprises, *Dreamcast / `Dev.Box` System Architecture*, developer
//!    documentation, 2 September 1999.

use top_state::Pod;

/// Maker code of Fujitsu.
pub const MAKER: u8 = 0x04;
/// Device code of the MBM29LV002TC (U-5284).
pub const DEVICE: u8 = 0x40;

/// Wait for further sectors before an erase begins.
pub const ERASE_WAIT_NS: u64 = 50_000;
/// Erase of one sector.
pub const ERASE_NS: u64 = 1_000_000_000;
/// Programming of one byte.
pub const PROGRAM_NS: u64 = 8_000;
/// Limit after which status bit 5 reports a failed program operation.
pub const PROGRAM_LIMIT_NS: u64 = 150_000;
/// Length of a program operation on a protected sector.
pub const PROTECTED_PROGRAM_NS: u64 = 2_000;
/// Length of an erase of only protected sectors.
pub const PROTECTED_ERASE_NS: u64 = 100_000;

/// First offset and size of the sectors that the console sees.
pub const SECTORS: [(u32, u32); 5] = [
    (0, 0x1_0000),
    (0x1_0000, 0x8000),
    (0x1_8000, 0x2000),
    (0x1_A000, 0x2000),
    (0x1_C000, 0x4000),
];

/// Bit of the protected sector in a sector set.
const PROTECTED: u8 = 1 << 3;
/// Every visible sector.
const ALL: u8 = 0x1F;
/// Sectors of the part that the console does not see. A chip erase takes them
/// too.
const HIDDEN: u64 = 2;

/// Position in a command sequence.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Phase {
    #[default]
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

/// The operation that runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Busy {
    #[default]
    Idle = 0,
    Program = 1,
    /// A program operation that tries to set a bit (quirk 2).
    Stuck = 2,
    /// Waiting for further sectors.
    Wait = 3,
    Erase = 4,
    ChipErase = 5,
}

/// The command machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Flash {
    #[id(1)]
    phase: Phase,
    #[id(2)]
    busy: Busy,
    /// End of the running operation; for a stuck one, its time limit.
    #[id(3)]
    until: u64,
    /// Reads give the identification.
    #[id(4)]
    identify: bool,
    /// Offset and value of the program operation.
    #[id(5)]
    address: u32,
    #[id(6)]
    value: u8,
    /// Sectors of the erase, as a set.
    #[id(7)]
    sectors: u8,
    /// The erase is suspended, with `left` still to run.
    #[id(8)]
    suspended: bool,
    #[id(9)]
    left: u64,
    /// Last state of status bits 6 and 2.
    #[id(10)]
    toggle: u8,
}

impl Flash {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            phase: Phase::Start,
            busy: Busy::Idle,
            until: 0,
            identify: false,
            address: 0,
            value: 0,
            sectors: 0,
            suspended: false,
            left: 0,
            toggle: 0,
        }
    }
}

impl Default for Flash {
    fn default() -> Self {
        Self::blank()
    }
}

/// The sector at `offset`, as a set of one.
fn sector(offset: u32) -> u8 {
    SECTORS
        .iter()
        .position(|&(first, size)| offset.wrapping_sub(first) < size)
        .map_or(0, |index| 1 << index)
}

impl Flash {
    /// Whether the times can belong to an operation at `now`. A saved state is
    /// checked with it.
    #[must_use]
    pub const fn is_valid(&self, now: u64) -> bool {
        let longest = ERASE_WAIT_NS + 8 * ERASE_NS;
        self.left <= longest && self.until <= now.saturating_add(longest)
    }

    /// Brings the chip to time `now` and applies finished operations to
    /// `array`, the visible 128 KiB. Returns true when `array` changed.
    pub fn settle(&mut self, now: u64, array: &mut [u8]) -> bool {
        if self.busy == Busy::Wait && now >= self.until {
            self.busy = Busy::Erase;
            self.until += Self::erase_time(self.sectors);
        }
        if now < self.until {
            return false;
        }
        match self.busy {
            Busy::Idle | Busy::Stuck | Busy::Wait => return false,
            Busy::Program => {
                self.busy = Busy::Idle;
                if sector(self.address) & PROTECTED != 0 {
                    return false;
                }
                if let Some(cell) = array.get_mut(self.address as usize) {
                    *cell &= self.value;
                }
            }
            Busy::Erase | Busy::ChipErase => {
                self.busy = Busy::Idle;
                let sectors = core::mem::take(&mut self.sectors) & !PROTECTED;
                if sectors == 0 {
                    return false;
                }
                for (offset, cell) in (0..).zip(array) {
                    if sector(offset) & sectors != 0 {
                        *cell = 0xFF;
                    }
                }
            }
        }
        true
    }

    /// The time at which [`Flash::settle`] has work, if any.
    #[must_use]
    pub const fn deadline(&self) -> Option<u64> {
        match self.busy {
            Busy::Idle | Busy::Stuck => None,
            _ => Some(self.until),
        }
    }

    /// Reads the byte at `offset` at time `now`.
    pub fn read(&mut self, now: u64, offset: u32, array: &[u8]) -> u8 {
        if self.busy != Busy::Idle {
            return self.status(now, offset);
        }
        if self.identify {
            return match offset & 3 {
                0 => MAKER,
                1 => DEVICE,
                2 => u8::from(sector(offset) & PROTECTED != 0),
                _ => 0,
            };
        }
        if self.suspended && sector(offset) & self.sectors != 0 {
            self.toggle ^= 1 << 2;
            return 0xC0 | (self.toggle & (1 << 2));
        }
        array.get(offset as usize).copied().unwrap_or(0xFF)
    }

    /// Writes `value` to `offset` at time `now`. `array` tells whether a
    /// program operation can succeed.
    pub fn write(&mut self, now: u64, offset: u32, value: u8, array: &[u8]) {
        match self.busy {
            Busy::Idle => self.command(now, offset, value, array),
            Busy::Stuck if value == 0xF0 && now >= self.until => self.busy = Busy::Idle,
            Busy::Wait if value == 0x30 => {
                self.sectors |= sector(offset);
                self.until = now + ERASE_WAIT_NS;
            }
            Busy::Wait | Busy::Erase if value == 0xB0 => {
                self.left = match self.busy {
                    Busy::Wait => Self::erase_time(self.sectors),
                    _ => self.until.saturating_sub(now),
                };
                self.busy = Busy::Idle;
                self.suspended = true;
            }
            Busy::Wait => {
                self.busy = Busy::Idle;
                self.sectors = 0;
            }
            Busy::Program | Busy::Stuck | Busy::Erase | Busy::ChipErase => {}
        }
    }

    fn command(&mut self, now: u64, offset: u32, value: u8, array: &[u8]) {
        let phase = core::mem::take(&mut self.phase);
        self.phase = match (phase, offset & 0x7FF, value) {
            (Phase::Start, 0x555, 0xAA) => Phase::First,
            (Phase::First, 0x2AA, 0x55) => Phase::Second,
            (Phase::Second, 0x555, 0xA0) => Phase::Program,
            (Phase::Second, 0x555, 0x80) if !self.suspended => Phase::Erase,
            (Phase::Erase, 0x555, 0xAA) => Phase::EraseFirst,
            (Phase::EraseFirst, 0x2AA, 0x55) => Phase::EraseSecond,
            (Phase::Second, 0x555, 0x90) => {
                self.identify = true;
                return;
            }
            (Phase::Program, ..) => {
                self.program(now, offset, value, array);
                return;
            }
            (Phase::EraseSecond, 0x555, 0x10) => {
                self.sectors = ALL;
                self.start(
                    Busy::ChipErase,
                    now,
                    Self::erase_time(ALL) + HIDDEN * ERASE_NS,
                );
                return;
            }
            (Phase::EraseSecond, _, 0x30) => {
                self.sectors = sector(offset);
                self.start(Busy::Wait, now, ERASE_WAIT_NS);
                return;
            }
            (Phase::Start, _, 0x30) if self.suspended => {
                self.suspended = false;
                self.start(Busy::Erase, now, self.left);
                return;
            }
            _ => {
                self.identify = false;
                return;
            }
        };
    }

    fn program(&mut self, now: u64, offset: u32, value: u8, array: &[u8]) {
        let old = array.get(offset as usize).copied().unwrap_or(0xFF);
        let target = sector(offset);
        self.address = offset;
        self.value = value;
        if self.suspended && target & self.sectors != 0 {
            // The data sheet forbids it; the write has no effect here.
            return;
        }
        if target & PROTECTED != 0 {
            self.start(Busy::Program, now, PROTECTED_PROGRAM_NS);
        } else if old & value == value {
            self.start(Busy::Program, now, PROGRAM_NS);
        } else {
            self.start(Busy::Stuck, now, PROGRAM_LIMIT_NS);
        }
    }

    const fn start(&mut self, busy: Busy, now: u64, length: u64) {
        self.busy = busy;
        self.until = now + length;
        self.identify = false;
        self.toggle = 0;
    }

    const fn erase_time(sectors: u8) -> u64 {
        match (sectors & !PROTECTED).count_ones() {
            0 => PROTECTED_ERASE_NS,
            count => count as u64 * ERASE_NS,
        }
    }

    /// Status bits of the running operation (quirk 4).
    fn status(&mut self, now: u64, offset: u32) -> u8 {
        self.toggle ^= 1 << 6;
        match self.busy {
            Busy::Program | Busy::Stuck => {
                let limit = u8::from(now >= self.until) << 5;
                (!self.value & 0x80) | (self.toggle & (1 << 6)) | limit | (1 << 2)
            }
            _ => {
                if sector(offset) & self.sectors != 0 {
                    self.toggle ^= 1 << 2;
                }
                self.toggle | (u8::from(self.busy != Busy::Wait) << 3)
            }
        }
    }
}
