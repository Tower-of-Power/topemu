// SPDX-License-Identifier: MPL-2.0
//! Small programs in the place of the boot ROM.
#![allow(dead_code)] // Not every test file uses everything.

use top_dc::{ConsoleProfile, ConsoleRegion};
use top_machine_dc::{DiscSet, Machine, Setup};
use top_state::file::{FillProfile, PowerOn};
use top_time::civil::CivilTime;
use top_time::{DcTimebase, Time};

/// The programs count from zero.
pub const EMPTY: PowerOn = PowerOn {
    seed: 0,
    profile: FillProfile::Zeros,
};
pub const CORE: u64 = DcTimebase::CORE_CLOCK;
pub const SECOND: u64 = DcTimebase::TICKS_PER_SECOND;
/// Offset of the constants in the program.
pub const POOL: usize = 0x300;
pub const RAM: u32 = 0xAC00_0000;
pub const NORMAL: u32 = 0xA05F_6900;
/// Mask of the normal interrupts at level 6.
pub const MASK_6: u32 = 0xA05F_6930;
pub const MAPLE: u32 = 0xA05F_6C00;
pub const CORE_REGS: u32 = 0xA05F_8000;
pub const SLEEP: u16 = 0x001B;
pub const NOP: u16 = 0x0009;

/// Puts instructions and constants in a boot ROM.
pub struct Program {
    rom: Vec<u8>,
    /// Where the next instruction goes.
    pub at: usize,
    constants: usize,
}

impl Program {
    pub fn new() -> Self {
        Self {
            rom: vec![0; 0x20_0000],
            at: 0,
            constants: 0,
        }
    }

    pub fn code(&mut self, words: &[u16]) -> &mut Self {
        for word in words {
            self.rom[self.at..self.at + 2].copy_from_slice(&word.to_le_bytes());
            self.at += 2;
        }
        self
    }

    /// Puts words at an offset, for the program to read.
    pub fn data(&mut self, offset: usize, words: &[u32]) -> &mut Self {
        for (place, word) in self.rom[offset..].chunks_exact_mut(4).zip(words) {
            place.copy_from_slice(&word.to_le_bytes());
        }
        self
    }

    /// `register` = `value`, one instruction.
    pub fn set(&mut self, register: u16, value: u32) -> &mut Self {
        let place = POOL + 4 * self.constants;
        self.constants += 1;
        self.rom[place..place + 4].copy_from_slice(&value.to_le_bytes());
        let distance = (place - ((self.at & !3) + 4)) / 4;
        self.code(&[0xD000 | register << 8 | u16::try_from(distance).unwrap()])
    }

    /// Stores longwords, with r0 and r1.
    pub fn store(&mut self, writes: &[(u32, u32)]) -> &mut Self {
        for &(address, value) in writes {
            self.set(0, value).set(1, address).code(&[0x2102]);
        }
        self
    }

    /// Stores halfwords, with r0 and r1.
    pub fn store16(&mut self, writes: &[(u32, u32)]) -> &mut Self {
        for &(address, value) in writes {
            self.set(0, value).set(1, address).code(&[0x2101]);
        }
        self
    }

    /// Lets interrupts in, with the vectors at `base`.
    pub fn listen(&mut self, base: u32) -> &mut Self {
        self.set(0, base)
            .code(&[0x402E])
            .set(0, 0x4000_0000)
            .code(&[0x400E])
    }

    /// Sleeps for ever.
    pub fn halt(&mut self) -> &mut Self {
        // sleep; bra -2; nop
        self.code(&[SLEEP, 0xAFFD, NOP])
    }

    pub fn machine(&self) -> Machine {
        self.with(ConsoleProfile::retail(ConsoleRegion::Japan))
    }

    pub fn with(&self, profile: ConsoleProfile) -> Machine {
        Machine::new(self.setup(profile)).unwrap()
    }

    pub fn setup(&self, profile: ConsoleProfile) -> Setup {
        Setup {
            profile,
            boot: self.rom.clone().into(),
            flash: None,
            discs: DiscSet::default(),
            date: CivilTime::new(1_000_000_000).unwrap(),
            power: EMPTY,
        }
    }
}

pub fn run(machine: &mut Machine, target: u64) {
    machine.run_until(Time::dc(target)).unwrap();
}

/// The longword at an offset of main memory.
pub fn word(machine: &Machine, offset: usize) -> u32 {
    let bytes = &machine.main_memory()[offset..offset + 4];
    u32::from_le_bytes(bytes.try_into().unwrap())
}
