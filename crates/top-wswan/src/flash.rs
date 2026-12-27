// SPDX-License-Identifier: MPL-2.0
//! Fujitsu MBM29DL400TC, the 512 KiB flash of the development cartridge.
//!
//! Staged here until integration, like [`crate::cart`]. The part replaces the
//! ROM of a 2003 board. Its commands go through the save window while port
//! `0xCE` bit 0 is set, one byte at a time, because the system chip drops
//! writes to the ROM area \[2]\[3].
//!
//! ## Command map
//!
//! Commands of the byte mode; the first writes are `0xAA` to `0xAAA` and
//! `0x55` to `0x555`, and only address bits 11..0 count \[1]:
//!
//! | Then | Command |
//! |---|---|
//! | `0xF0` anywhere, no unlock needed | back to reading |
//! | `0x90` to `0xAAA` | codes of the bank addressed |
//! | `0xA0` to `0xAAA`, byte to its address | program |
//! | `0x80` to `0xAAA`, unlock again, `0x10` to `0xAAA` | erase the chip |
//! | `0x80` to `0xAAA`, unlock again, `0x30` to a sector | erase the sector |
//! | `0xB0` / `0x30`, no unlock needed | suspend / resume a sector erase |
//! | `0x20` to `0xAAA` | fast mode: `0xA0` + byte programs, `0x90` + `0xF0` leaves |
//!
//! ## Behaviour and quirks
//!
//! `official` \[1] unless marked.
//!
//! 1. **Two banks.** Bytes `0x00000-0x5FFFF` and `0x60000-0x7FFFF`. A busy
//!    bank reads as status, the other one as data.
//! 2. **Status.** Bit 7 is the inverse of the programmed bit 7, or zero in an
//!    erase. Bit 6 toggles with every read. Bit 3 is set once an erase no
//!    longer takes sectors. Bit 2 toggles in reads of a sector being erased
//!    and is one elsewhere.
//! 3. **Durations** are the typical ones: 8 us for a byte, one second for a
//!    sector plus the programming of its bytes before it. The sector erase
//!    waits 50 us for more sectors.
//! 4. **Protected sectors** do not change; status shows for 2 us after a
//!    program and 100 us after an erase that has only such sectors.
//! 5. **Programming clears bits only.** The sheet lets the part hang or
//!    report success when a zero should become a one. Here it succeeds
//!    (U-4382).
//! 6. A wrong sequence returns the part to reading.
//!
//! The sector protection commands need 12 V on a pin and do not exist here.
//!
//! ## Known unknowns
//!
//! - U-4382: programming a one over a zero, odd addresses in the code mode,
//!   the time a suspend takes.
//!
//! ## References
//!
//! 1. Fujitsu, *MBM29DL400TC/BC* data sheet, tables 5.1, 6, 8 and 9, and
//!    "Erase and programming performance"
//! 2. `WSdev` wiki, "WonderWitch/Flash",
//!    <https://ws.nesdev.org/wiki/WonderWitch/Flash>
//! 3. `WSdev` wiki, "Bandai 2003", <https://ws.nesdev.org/wiki/Bandai_2003>

use top_state::{MemBlock, Pod};

/// Bytes of the part.
pub const BYTES: usize = 0x8_0000;
/// Sectors the development cartridge protects: the last 64 KiB \[2].
pub const DEVELOPMENT_PROTECTION: u16 = 0x3C00;

/// First byte of each sector, and the end of the last one.
const SECTOR_STARTS: [u32; 15] = [
    0x0_0000, 0x1_0000, 0x2_0000, 0x3_0000, 0x4_0000, 0x5_0000, 0x6_0000, 0x6_4000, 0x6_C000,
    0x6_E000, 0x7_0000, 0x7_2000, 0x7_4000, 0x7_C000, 0x8_0000,
];
const ALL_SECTORS: u16 = 0x3FFF;
/// Sectors of the bank at `0x00000`.
const LOW_BANK: u16 = 0x003F;

// Durations in processor clocks.
const PROGRAM: u64 = 25;
const PROGRAM_PROTECTED: u64 = 6;
const ERASE_WINDOW: u64 = 154;
const ERASE_PROTECTED: u64 = 307;
const ERASE_SECTOR: u64 = 3_072_000;

/// Number of the sector that holds `offset`.
fn sector(offset: u32) -> usize {
    SECTOR_STARTS[1..].partition_point(|&start| start <= offset)
}

const fn low_bank(offset: u32) -> bool {
    offset < 0x6_0000
}

const fn sectors_of_bank(low: bool) -> u16 {
    if low { LOW_BANK } else { !LOW_BANK }
}

/// Where the command sequence stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Step {
    #[default]
    Start = 0,
    Unlock = 1,
    Command = 2,
    /// The next write is the byte to program.
    Byte = 3,
    EraseStart = 4,
    EraseUnlock = 5,
    EraseCommand = 6,
    LeaveFast = 7,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
struct Program {
    #[id(1)]
    offset: u32,
    #[id(2)]
    value: u8,
    #[id(3)]
    until: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
struct Erase {
    #[id(1)]
    sectors: u16,
    #[id(2)]
    chip: bool,
    /// More sectors are taken until then.
    #[id(3)]
    window: u64,
    #[id(4)]
    until: u64,
    /// Clocks left when the erase was suspended.
    #[id(5)]
    suspended: Option<u64>,
}

/// State of the part. The content is the ROM image of the cartridge. Times
/// are processor clocks since power-on and never go back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Flash {
    /// One bit per sector that cannot change.
    #[id(1)]
    pub protected: u16,
    #[id(2)]
    step: Step,
    /// The bank that answers with codes: true for the low one.
    #[id(3)]
    codes: Option<bool>,
    #[id(4)]
    fast: bool,
    #[id(5)]
    program: Option<Program>,
    #[id(6)]
    erase: Option<Erase>,
    /// Status bits 6 and 2 as last read.
    #[id(7)]
    toggles: u8,
}

impl Default for Flash {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Flash {
    /// Idle, reading as memory, no sector protected.
    pub const POWER_ON: Self = Self {
        protected: 0,
        step: Step::Start,
        codes: None,
        fast: false,
        program: None,
        erase: None,
        toggles: 0,
    };
}

fn read_byte(memory: &MemBlock, offset: u32) -> u8 {
    memory.bytes()[offset as usize]
}

impl Flash {
    #[must_use]
    pub fn new(protected: u16) -> Self {
        Self {
            protected,
            ..Self::default()
        }
    }

    /// Whether the part can be in this state after [`Self::run`] at `time`.
    #[must_use]
    pub fn valid(&self, time: u64) -> bool {
        // Longer than any operation, and far from an overflow.
        let near = |until: u64| until > time && until - time <= 32 * ERASE_SECTOR;
        self.toggles & !0x44 == 0
            && self
                .program
                .is_none_or(|program| (program.offset as usize) < BYTES && near(program.until))
            && self.erase.is_none_or(|erase| match erase.suspended {
                Some(left) => left <= 32 * ERASE_SECTOR,
                None => near(erase.until) && erase.window <= erase.until,
            })
    }

    /// Nothing but plain data can be read.
    #[must_use]
    pub const fn is_quiet(&self) -> bool {
        self.program.is_none() && self.erase.is_none() && self.codes.is_none()
    }

    /// Whether a byte program operation is active.
    #[must_use]
    pub const fn is_programming(&self) -> bool {
        self.program.is_some()
    }

    /// Whether a sector or chip erase operation is active (including suspended).
    #[must_use]
    pub const fn is_erasing(&self) -> bool {
        self.erase.is_some()
    }

    /// Whether fast unlock-bypass mode is enabled.
    #[must_use]
    pub const fn is_fast(&self) -> bool {
        self.fast
    }

    /// Completes what is over at `time`.
    pub fn run(&mut self, time: u64, memory: &mut MemBlock) {
        if let Some(program) = self.program
            && program.until <= time
        {
            if self.protected & 1 << sector(program.offset) == 0 {
                let value = read_byte(memory, program.offset) & program.value;
                let stored = memory.set(program.offset as usize, value);
                debug_assert!(stored);
            }
            self.program = None;
        }
        if let Some(erase) = self.erase
            && erase.suspended.is_none()
            && erase.until <= time
        {
            for (number, range) in SECTOR_STARTS.windows(2).enumerate() {
                if erase.sectors & !self.protected & 1 << number != 0 {
                    let bytes = (range[1] - range[0]) as usize;
                    let stored = memory.fill(range[0] as usize, bytes, 0xFF);
                    debug_assert!(stored);
                }
            }
            self.erase = None;
        }
    }

    fn erase_clocks(&self, sectors: u16) -> u64 {
        let clocks: u64 = SECTOR_STARTS
            .windows(2)
            .enumerate()
            .filter(|(number, _)| sectors & !self.protected & 1 << number != 0)
            .map(|(_, range)| ERASE_SECTOR + u64::from(range[1] - range[0]) * PROGRAM)
            .sum();
        clocks.max(ERASE_PROTECTED)
    }

    fn start_erase(&mut self, sectors: u16, chip: bool, time: u64) {
        let window = if chip { time } else { time + ERASE_WINDOW };
        self.codes = None;
        self.erase = Some(Erase {
            sectors,
            chip,
            window,
            until: window + self.erase_clocks(sectors),
            suspended: None,
        });
    }

    /// A write while the part erases.
    fn write_erasing(&mut self, erase: Erase, offset: u32, value: u8, time: u64) {
        if value == 0xB0 && !erase.chip {
            let left = erase.until - erase.window.max(time);
            self.erase = Some(Erase {
                suspended: Some(left),
                ..erase
            });
        } else if time < erase.window {
            if value == 0x30 {
                self.start_erase(erase.sectors | 1 << sector(offset), false, time);
            } else {
                self.erase = None;
            }
        }
    }

    /// A write to the part.
    pub fn write(&mut self, offset: u32, value: u8, time: u64, memory: &mut MemBlock) {
        self.run(time, memory);
        if self.program.is_some() {
            return;
        }
        if let Some(erase) = self.erase
            && erase.suspended.is_none()
        {
            self.write_erasing(erase, offset, value, time);
            return;
        }
        let step = core::mem::take(&mut self.step);
        self.step = match (step, offset & 0xFFF, value) {
            (Step::Byte, ..) => {
                let locked = self.protected & 1 << sector(offset) != 0;
                self.codes = None;
                self.program = Some(Program {
                    offset,
                    value,
                    until: time + if locked { PROGRAM_PROTECTED } else { PROGRAM },
                });
                Step::Start
            }
            (Step::LeaveFast, _, 0xF0) => {
                self.fast = false;
                Step::Start
            }
            (Step::Start, _, 0xA0) if self.fast => Step::Byte,
            (Step::Start, _, 0x90) if self.fast => Step::LeaveFast,
            (Step::Start, 0xAAA, 0xAA) if !self.fast => Step::Unlock,
            (Step::Unlock, 0x555, 0x55) => Step::Command,
            (Step::Command, 0xAAA, 0xA0) => Step::Byte,
            (Step::Command, 0xAAA, 0x80) if self.erase.is_none() => Step::EraseStart,
            (Step::EraseStart, 0xAAA, 0xAA) => Step::EraseUnlock,
            (Step::EraseUnlock, 0x555, 0x55) => Step::EraseCommand,
            (Step::Command, 0xAAA, 0x90) => {
                self.codes = Some(low_bank(offset));
                Step::Start
            }
            (Step::Command, 0xAAA, 0x20) => {
                self.fast = true;
                Step::Start
            }
            (Step::EraseCommand, 0xAAA, 0x10) => {
                self.start_erase(ALL_SECTORS, true, time);
                Step::Start
            }
            (Step::EraseCommand, _, 0x30) => {
                self.start_erase(1 << sector(offset), false, time);
                Step::Start
            }
            (Step::Start, _, 0x30) if self.erase.is_some() => {
                if let Some(erase) = &mut self.erase {
                    erase.window = time;
                    erase.until = time + erase.suspended.take().unwrap_or(0);
                }
                Step::Start
            }
            _ => {
                self.codes = None;
                Step::Start
            }
        };
    }

    /// Bit 6 or 2 of the status, inverted from its last read.
    const fn toggle(&mut self, bit: u8) -> u8 {
        self.toggles ^= bit;
        self.toggles & bit
    }

    /// A read of the part.
    pub fn read(&mut self, offset: u32, time: u64, memory: &mut MemBlock) -> u8 {
        self.run(time, memory);
        let low = low_bank(offset);
        let number = sector(offset);
        let erasing = self
            .erase
            .is_some_and(|erase| erase.sectors & 1 << number != 0);
        if let Some(program) = self.program
            && low_bank(program.offset) == low
        {
            let bit_2 = if erasing { self.toggle(0x04) } else { 0x04 };
            return !program.value & 0x80 | self.toggle(0x40) | bit_2;
        }
        if let Some(erase) = self.erase {
            if erase.suspended.is_some() {
                if erasing {
                    return 0xC0 | self.toggle(0x04);
                }
            } else if erase.sectors & sectors_of_bank(low) != 0 {
                let bit_2 = if erasing { self.toggle(0x04) } else { 0x04 };
                let closed = if time >= erase.window { 0x08 } else { 0 };
                return self.toggle(0x40) | closed | bit_2;
            }
        }
        if self.codes == Some(low) {
            // Address lines 6, 1 and 0 of the word.
            return match offset >> 1 & 0x43 {
                0 => 0x04,
                1 => 0x0C,
                2 => u8::from(self.protected & 1 << number != 0),
                _ => 0,
            };
        }
        read_byte(memory, offset)
    }
}
