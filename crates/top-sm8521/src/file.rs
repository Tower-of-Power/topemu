// SPDX-License-Identifier: MPL-2.0
//! The register file `0010h..007Fh` and the peripherals behind it (crate
//! header, register map and quirks 12 and 13).

use top_state::Pod;

use crate::{
    clock::{ClockControl, HALF_TICKS_PER_SUB_PERIOD, RESET_WARM_UP_PERIODS},
    dma::Dma,
    interrupt::{InterruptControl, Source},
    lcd::LcdControl,
    mmu::Mmu,
    port,
    sound::{self, Sound, WaveData},
    timer::{ClockTimer, Timer},
    uart::Uart,
    watchdog::{WATCHDOG_KEPT, WATCHDOG_RESET, Watchdog},
};

/// Bytes from address zero to the end of the register file.
pub const FILE_LEN: usize = 0x80;
/// Port data register P0. P1, P2 and P3 follow it.
pub const PORT_DATA: usize = 0x14;
/// Port control register P0C. P1C, P2C and P3C follow it.
pub const PORT_CONTROL: usize = 0x20;

/// One named register.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Register {
    pub address: u8,
    pub name: &'static str,
    /// What a read gives after reset with nothing connected: the initial
    /// value of the data sheet \[2] pp. 21, 22, with undefined bits zero.
    /// The port data registers read their pins, which are high.
    pub reset: u8,
    /// The bits that read back what was written. The others read as after
    /// reset or change on their own.
    pub kept: u8,
}

const fn plain(address: u8, name: &'static str, reset: u8) -> Register {
    Register {
        address,
        name,
        reset,
        kept: 0xff,
    }
}

const fn partial(address: u8, name: &'static str, reset: u8, kept: u8) -> Register {
    Register {
        address,
        name,
        reset,
        kept,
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
    partial(0x14, "P0", 0xff, 0),
    partial(0x15, "P1", 0xff, 0),
    partial(0x16, "P2", 0xff, 0),
    partial(0x17, "P3", 0xff, 0),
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
    partial(0x2c, "URTR", 0, 0),
    partial(0x2d, "URTS", 0x02, 0),
    plain(0x2e, "URTC", 0),
    plain(0x30, "LCC", 0),
    plain(0x31, "LCH", 0),
    partial(0x32, "LCV", 0, 0x7f),
    plain(0x34, "DMC", 0),
    plain(0x35, "DMX1", 0),
    plain(0x36, "DMY1", 0),
    plain(0x37, "DMDX", 0),
    plain(0x38, "DMDY", 0),
    plain(0x39, "DMX2", 0),
    plain(0x3a, "DMY2", 0),
    plain(0x3b, "DMPL", 0),
    partial(0x3c, "DMBR", 0, 0x7f),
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
    partial(0x5e, "WDT", 0, 0),
    partial(0x5f, "WDTC", WATCHDOG_RESET, WATCHDOG_KEPT),
];

/// The timer registers. They are apart from [`REGISTERS`] because a
/// write to one changes the count another one reads.
pub const TIMER_REGISTERS: [Register; 5] = [
    plain(0x50, "TM0C", 0),
    partial(0x51, "TM0D", 0, 0),
    plain(0x52, "TM1C", 0),
    partial(0x53, "TM1D", 0, 0),
    partial(0x54, "CLKT", 0, 0xc0),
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
    /// Half main-oscillator periods since the last sub-oscillator period.
    #[id(9)]
    pub sub_phase: u32,
    #[id(10)]
    pub sound: Sound,
    #[id(11)]
    pub uart: Uart,
    #[id(12)]
    pub watchdog: Watchdog,
}

impl RegisterFile {
    /// The state after a hardware reset.
    #[must_use]
    pub const fn reset() -> Self {
        let mut cells = [0; FILE_LEN];
        cells[0x2b] = 0xff;
        Self {
            cells,
            interrupts: InterruptControl::RESET,
            clock: ClockControl::reset(),
            mmu: Mmu::RESET,
            lcd: LcdControl::RESET,
            dma: Dma::RESET,
            timers: [Timer::RESET; 2],
            clock_timer: ClockTimer::RESET,
            sub_phase: 0,
            sound: Sound::RESET,
            uart: Uart::RESET,
            watchdog: Watchdog::RESET,
        }
    }
}

impl RegisterFile {
    /// Whether a restored state is one that a step of the board can leave.
    /// It keeps the arithmetic of the peripherals in range.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.clock.warm_up <= RESET_WARM_UP_PERIODS
            && self.mmu.is_valid()
            && self.lcd.is_valid()
            && self.dma.bank < 0x80
            && self.timers.iter().all(|timer| timer.is_valid())
            && self.clock_timer.is_valid()
            && self.sub_phase < HALF_TICKS_PER_SUB_PERIOD
            && self.sound.is_valid()
            && self.uart.is_valid()
            && self.watchdog.is_valid()
    }

    /// The level of the pins of port 0..3 when nothing outside drives
    /// them.
    #[must_use]
    pub fn port_level(&self, number: usize) -> u8 {
        port::level(
            self.cells[PORT_DATA + number],
            self.cells[PORT_CONTROL + number],
        )
    }

    /// What the data register of port 0..3 reads while its pins have the
    /// level `pins`.
    #[must_use]
    pub fn read_port(&self, number: usize, pins: u8) -> u8 {
        port::read(
            self.cells[PORT_DATA + number],
            self.cells[PORT_CONTROL + number],
            pins,
        )
    }

    /// Read a register as the core does. Bits 15..7 of the address are
    /// ignored. The two UART registers change when they are read.
    pub fn read(&mut self, address: u16) -> u8 {
        match usize::from(address) % FILE_LEN {
            0x2c => self.uart.read_data(),
            0x2d => self.uart.read_status(),
            _ => self.peek(address),
        }
    }

    /// The value of a register, without the effects of a read.
    ///
    /// The port data registers read as with nothing connected; the board
    /// gives the level of its lines to [`RegisterFile::read_port`].
    #[must_use]
    pub fn peek(&self, address: u16) -> u8 {
        let index = usize::from(address) % FILE_LEN;
        match index {
            0x14..=0x17 => self.read_port(index - PORT_DATA, 0xff),
            0x2c => self.uart.received(),
            0x2d => self.uart.status(),
            0x2e => self.uart.control(),
            0x5e => self.watchdog.count(),
            0x5f => self.watchdog.control(),
            0x10 | 0x11 => self.interrupts.enable[index - 0x10],
            0x12 | 0x13 => self.interrupts.request[index - 0x12],
            0x1a => self.clock.register,
            0x24..=0x28 => self.mmu.registers[index - 0x24],
            0x30 => self.lcd.control,
            0x31 => self.lcd.horizontal,
            0x32 => self.lcd.read_vertical(),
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
            0x54 => self.clock_timer.read(),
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
            0x24..=0x28 => self.mmu.write(index - 0x24, value),
            0x30 => self.lcd.control = value,
            0x31 => self.lcd.horizontal = value,
            0x2c | 0x2d | 0x5e => {}
            0x2e => self.uart.write_control(value),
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
            0x5f => self.watchdog.write_control(value),
            // A wave can be written only while its channel is off.
            0x60..=0x7f if self.cells[sound::CONTROL] & (1 << ((index >> 4) & 1)) != 0 => {}
            _ => {
                if index == 0x2b {
                    self.uart.write_data(value);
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
        self.run(ticks, self.clock.main_runs());
        ticks
    }

    /// Advance the peripherals by main-oscillator periods. With `main`
    /// false the main oscillator is stopped, and only what the sub
    /// oscillator drives goes on.
    ///
    /// Callers keep `ticks` at or below [`MAX_TICKS`].
    pub fn run(&mut self, ticks: u32, main: bool) {
        self.run_with_serial(ticks, main, |_, _| {});
    }

    /// Like [`Self::run`], reporting each timer-driven transition of
    /// `TxDB` with its offset in main-oscillator periods, 1..=`ticks`.
    pub fn run_with_serial(&mut self, ticks: u32, main: bool, tx: impl FnMut(u32, bool)) {
        self.run_except_timer0(ticks, main);
        if main {
            self.run_timer0(ticks, tx);
        }
    }

    /// Run the clocks independent of timer 0. A cabled board splits
    /// [`Self::run_timer0`] at changes of the external receive pin.
    /// Finish both parts before letting the processor see any requests.
    pub fn run_except_timer0(&mut self, ticks: u32, main: bool) {
        let elapsed = self.sub_phase + 2 * ticks;
        self.sub_phase = elapsed % HALF_TICKS_PER_SUB_PERIOD;
        let periods = elapsed / HALF_TICKS_PER_SUB_PERIOD;
        if self.clock_timer.advance(periods) != 0 {
            self.interrupts.raise(Source::Clock);
        }
        let ticks = if main { ticks } else { 0 };
        self.watchdog.advance(ticks, periods);
        if self.timers[1].advance(ticks) != 0 {
            self.interrupts.raise(Source::Timer1);
        }
        if self.lcd.advance(ticks) != 0 {
            self.interrupts.raise(Source::Lcd);
        }
    }

    /// Advance timer 0 and its UART together for `ticks` running main
    /// periods with a stable receive pin. Offsets start at one.
    pub fn run_timer0(&mut self, ticks: u32, mut tx: impl FnMut(u32, bool)) {
        let timer = self.timers[0];
        let matches = self.timers[0].advance(ticks);
        if matches != 0 {
            self.interrupts.raise(Source::Timer0);
        }
        if self
            .uart
            .advance_with_tx(matches, |index, high| tx(timer.match_offset(index), high))
        {
            self.interrupts.raise(Source::Uart);
        }
    }

    /// Sample data and time constants before the processor runs a step.
    #[must_use]
    pub fn wave_data(&self) -> [WaveData; 2] {
        core::array::from_fn(|channel| WaveData::read(channel, &self.cells))
    }

    /// Play `ticks` main-oscillator periods with unchanged wave data.
    /// For a CPU step that may write it, use [`Self::play_from`].
    pub fn play(&mut self, ticks: u32, sink: impl FnMut(u32, u16)) {
        self.play_from(&self.wave_data(), ticks, sink);
    }

    /// Play a step using [`Self::wave_data`] from its start. Changes of
    /// the output go to `sink` with their offsets in main periods and new
    /// levels, 0..=[`sound::MAX_LEVEL`]. Latch writes at the end, even
    /// with zero periods when the main oscillator is stopped.
    pub fn play_from(&mut self, before: &[WaveData; 2], ticks: u32, sink: impl FnMut(u32, u16)) {
        self.sound.play(before, &self.cells, ticks, sink);
    }

    /// Main-oscillator periods until an enabled request can next come up
    /// or the watchdog expires, or `None` when nothing of the kind is on
    /// its way. `main` is as for [`RegisterFile::run`].
    ///
    /// While the serial port is busy, each match of timer 0 counts.
    #[must_use]
    pub fn until_request(&self, main: bool) -> Option<u32> {
        let enabled = |source: Source| {
            source
                .request_bit()
                .is_some_and(|(register, mask)| self.interrupts.enable[register] & mask != 0)
        };
        let sub = |periods: Option<u32>| {
            periods
                .map(|periods| (periods * HALF_TICKS_PER_SUB_PERIOD - self.sub_phase).div_ceil(2))
        };
        let clock = sub(self.clock_timer.until_request()).filter(|_| enabled(Source::Clock));
        let timer0 = self.timers[0].until_match();
        let driven = [
            timer0.filter(|_| enabled(Source::Timer0) || self.uart.busy()),
            self.timers[1]
                .until_match()
                .filter(|_| enabled(Source::Timer1)),
            self.lcd.until_blank().filter(|_| enabled(Source::Lcd)),
            self.watchdog.until_main(),
        ];
        [clock, sub(self.watchdog.until_sub())]
            .into_iter()
            .chain(driven.into_iter().filter(|_| main))
            .flatten()
            .min()
            .map(|ticks| ticks.max(1))
    }
}

/// The longest single call of [`RegisterFile::advance`], in cycles.
pub const MAX_ADVANCE: u32 = 0x1_0000;
/// The longest single call of [`RegisterFile::run`], in main-oscillator
/// periods.
pub const MAX_TICKS: u32 = MAX_ADVANCE * HALF_TICKS_PER_SUB_PERIOD;
