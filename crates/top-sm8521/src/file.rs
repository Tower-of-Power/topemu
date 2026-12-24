// SPDX-License-Identifier: MPL-2.0
//! The register file `0010h..007Fh` and the peripherals behind it (crate
//! header, register map and quirks 12 and 13).

use top_state::Pod;

use crate::{
    clock::{ClockControl, HALF_TICKS_PER_SUB_PERIOD},
    dma::Dma,
    interrupt::{InterruptControl, Source},
    lcd::LcdControl,
    mmu::Mmu,
    sound::{Output, Sound},
    timer::{ClockTimer, Timer},
};

/// Bytes from address zero to the end of the register file.
pub const FILE_LEN: usize = 0x80;
/// Port data register P0. P1, P2 and P3 follow it.
pub const PORT_DATA: usize = 0x14;
/// The watchdog control register.
pub const WATCHDOG_CONTROL: usize = 0x5f;

const SGC: usize = 0x40;
const SGDA: usize = 0x4e;

/// One named register.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Register {
    pub address: u8,
    pub name: &'static str,
    /// The value after reset. The ports, the interrupt registers and
    /// CKC are `official (family)` \[1]; URTT, URTS and WDTC are
    /// `single-source (MAME)` \[4]; the other zeros are `inferred`.
    pub reset: u8,
    /// Whether a write is kept as written. The others hide a bit or
    /// change on their own.
    pub plain: bool,
}

const fn plain(address: u8, name: &'static str, reset: u8) -> Register {
    Register {
        address,
        name,
        reset,
        plain: true,
    }
}

const fn special(address: u8, name: &'static str) -> Register {
    Register {
        address,
        name,
        reset: 0,
        plain: false,
    }
}

/// The registers this crate answers, in address order. The two waves at
/// `0060h` and `0070h` are memory and are not listed. The core answers
/// SYS, SPH, SPL, PS0 and PS1 itself.
pub const REGISTERS: [Register; 48] = [
    plain(0x10, "IE0", 0),
    plain(0x11, "IE1", 0),
    plain(0x12, "IF0", 0),
    plain(0x13, "IF1", 0),
    plain(0x14, "P0", 0xff),
    plain(0x15, "P1", 0xff),
    plain(0x16, "P2", 0xff),
    plain(0x17, "P3", 0),
    plain(0x1a, "CKC", 0),
    plain(0x20, "P0C", 0),
    plain(0x21, "P1C", 0),
    plain(0x22, "P2C", 0),
    plain(0x23, "P3C", 0),
    plain(0x24, "MMU0", 0),
    plain(0x25, "MMU1", 0),
    plain(0x26, "MMU2", 0),
    plain(0x27, "MMU3", 0),
    plain(0x28, "MMU4", 0),
    plain(0x2b, "URTT", 0xff),
    plain(0x2c, "URTR", 0),
    plain(0x2d, "URTS", 0x42),
    plain(0x2e, "URTC", 0),
    plain(0x30, "LCDC", 0),
    plain(0x31, "LCH", 0),
    special(0x32, "LCV"),
    plain(0x34, "DMC", 0),
    plain(0x35, "DMX1", 0),
    plain(0x36, "DMY1", 0),
    plain(0x37, "DMDX", 0),
    plain(0x38, "DMDY", 0),
    plain(0x39, "DMX2", 0),
    plain(0x3a, "DMY2", 0),
    plain(0x3b, "DMPL", 0),
    special(0x3c, "DMBR"),
    plain(0x3d, "DMVP", 0),
    plain(0x40, "SGC", 0),
    plain(0x42, "SG0L", 0),
    plain(0x44, "SG1L", 0),
    plain(0x46, "SG0TH", 0),
    plain(0x47, "SG0TL", 0),
    plain(0x48, "SG1TH", 0),
    plain(0x49, "SG1TL", 0),
    plain(0x4a, "SG2L", 0),
    plain(0x4c, "SG2TH", 0),
    plain(0x4d, "SG2TL", 0),
    plain(0x4e, "SGDA", 0),
    plain(0x5e, "WDT", 0),
    plain(0x5f, "WDTC", 0x38),
];

/// The timer registers. They are apart from [`REGISTERS`] because a
/// write to one changes the count another one reads.
pub const TIMER_REGISTERS: [Register; 5] = [
    special(0x50, "TM0C"),
    special(0x51, "TM0D"),
    special(0x52, "TM1C"),
    special(0x53, "TM1D"),
    special(0x54, "CLKT"),
];

/// The register file with the peripherals it controls.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct RegisterFile {
    /// Registers with no behaviour yet, and reserved addresses: a read
    /// gives the last write \[4]. Indexed by address.
    #[id(1)]
    pub cells: [u8; FILE_LEN],
    #[id(2)]
    pub interrupts: InterruptControl,
    #[id(3)]
    pub clock: ClockControl,
    #[id(4)]
    pub mmu: Mmu,
    #[id(5)]
    pub lcd: LcdControl,
    #[id(6)]
    pub dma: Dma,
    #[id(7)]
    pub timers: [Timer; 2],
    #[id(8)]
    pub clock_timer: ClockTimer,
    /// Half ticks since the last sub-oscillator period.
    #[id(9)]
    pub sub_phase: u32,
    #[id(10)]
    pub sound: Sound,
}

impl Default for RegisterFile {
    /// The state after a hardware reset.
    fn default() -> Self {
        let mut cells = [0; FILE_LEN];
        cells[PORT_DATA..PORT_DATA + 3].fill(0xff);
        cells[0x2b] = 0xff;
        cells[0x2d] = 0x42;
        cells[WATCHDOG_CONTROL] = 0x38;
        Self {
            cells,
            interrupts: InterruptControl::default(),
            clock: ClockControl::default(),
            mmu: Mmu::default(),
            lcd: LcdControl::default(),
            dma: Dma::default(),
            timers: [Timer::default(); 2],
            clock_timer: ClockTimer::default(),
            sub_phase: 0,
            sound: Sound::default(),
        }
    }
}

impl RegisterFile {
    /// Read a register. Bits 15..7 of the address are ignored.
    ///
    /// The port data registers give the output latch; the board puts the
    /// level of its input lines over it.
    #[must_use]
    pub fn read(&self, address: u16) -> u8 {
        let index = usize::from(address) % FILE_LEN;
        match index {
            0x10 | 0x11 => self.interrupts.enable[index - 0x10],
            0x12 | 0x13 => self.interrupts.request[index - 0x12],
            0x1a => self.clock.register,
            0x24..=0x28 => self.mmu.registers[index - 0x24],
            0x30 => self.lcd.control,
            0x31 => self.lcd.horizontal,
            0x32 => self.lcd.vertical,
            0x34 => self.dma.control,
            0x35 | 0x36 => self.dma.source[index - 0x35],
            0x37 | 0x38 => self.dma.size[index - 0x37],
            0x39 | 0x3a => self.dma.destination[index - 0x39],
            0x3b => self.dma.palette,
            0x3c => self.dma.bank,
            0x3d => self.dma.pages,
            0x50 => self.timers[0].control,
            0x51 => self.timers[0].count,
            0x52 => self.timers[1].control,
            0x53 => self.timers[1].count,
            0x54 => self.clock_timer.register,
            _ => self.cells[index],
        }
    }

    /// Write a register. Bits 15..7 of the address are ignored.
    pub fn write(&mut self, address: u16, value: u8) {
        let index = usize::from(address) % FILE_LEN;
        match index {
            0x10 | 0x11 => self.interrupts.enable[index - 0x10] = value,
            0x12 | 0x13 => self.interrupts.request[index - 0x12] = value,
            0x1a => self.clock.register = value,
            0x24..=0x28 => self.mmu.registers[index - 0x24] = value,
            0x30 => self.lcd.control = value,
            0x31 => self.lcd.horizontal = value,
            // Bit 7 is the blank flag. It reads zero here (U-4430).
            0x32 => self.lcd.vertical = value & 0x7f,
            0x34 => self.dma.control = value,
            0x35 | 0x36 => self.dma.source[index - 0x35] = value,
            0x37 | 0x38 => self.dma.size[index - 0x37] = value,
            0x39 | 0x3a => self.dma.destination[index - 0x39] = value,
            0x3b => self.dma.palette = value,
            0x3c => self.dma.bank = value & 0x7f,
            0x3d => self.dma.pages = value,
            0x50 => self.timers[0].write_control(value),
            0x51 => self.timers[0].write_limit(value),
            0x52 => self.timers[1].write_control(value),
            0x53 => self.timers[1].write_limit(value),
            0x54 => self.clock_timer.write(value),
            _ => {
                if index == SGDA {
                    self.sound.write_dac(self.cells[SGC], value);
                }
                self.cells[index] = value;
            }
        }
    }

    /// Advance the peripherals by system-clock cycles, raise the requests
    /// that come due, and return the time in main-oscillator periods.
    ///
    /// Callers keep `cycles` at or below [`MAX_ADVANCE`].
    pub fn advance(&mut self, cycles: u32) -> u32 {
        let ticks = cycles * self.clock.ticks();
        for (timer, source) in self.timers.iter_mut().zip([Source::Timer0, Source::Timer1]) {
            if timer.advance(cycles) != 0 {
                self.interrupts.raise(source);
            }
        }
        self.advance_sub(ticks);
        ticks
    }

    /// Advance only what the sub oscillator drives, by main-oscillator
    /// periods. This is all that runs while STOP holds the main clock.
    pub fn advance_sub(&mut self, ticks: u32) {
        let elapsed = self.sub_phase + 2 * ticks;
        self.sub_phase = elapsed % HALF_TICKS_PER_SUB_PERIOD;
        if self
            .clock_timer
            .advance(elapsed / HALF_TICKS_PER_SUB_PERIOD)
            != 0
        {
            self.interrupts.raise(Source::Clock);
        }
    }

    /// Play the sound of the last `ticks` main-oscillator periods, as
    /// [`RegisterFile::advance`] returned them. Each change of the output
    /// goes to `sink` with its offset in ticks.
    pub fn play(&mut self, ticks: u32, sink: impl FnMut(u32, Output)) {
        self.sound.play(&self.cells, ticks, sink);
    }

    /// System-clock cycles until a timer next raises a request, or `None`
    /// when no timer runs.
    #[must_use]
    pub fn until_request(&self) -> Option<u32> {
        let clock = self.clock_timer.until_count().map(|periods| {
            (periods * HALF_TICKS_PER_SUB_PERIOD - self.sub_phase).div_ceil(2 * self.clock.ticks())
        });
        [
            self.timers[0].until_match(),
            self.timers[1].until_match(),
            clock,
        ]
        .into_iter()
        .flatten()
        .min()
    }
}

/// The longest single call of [`RegisterFile::advance`], in cycles.
pub const MAX_ADVANCE: u32 = 0x1_0000;
