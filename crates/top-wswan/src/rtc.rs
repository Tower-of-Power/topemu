// SPDX-License-Identifier: MPL-2.0
//! Seiko S-3511A clock and the serial port of the Bandai 2003 in front of it.
//!
//! Staged here until integration, like [`crate::cart`]. The Game Boy Advance
//! cartridges carry the same chip on their own wiring, so the chip is a
//! candidate for a shared part (plan decision D7).
//!
//! ## Register map
//!
//! | Port | Read | Write |
//! |---|---|---|
//! | `0xCA` | bit 7 ready, bit 4 busy, bits 3..0 command | bits 4..0 command |
//! | `0xCB` | byte from the chip | byte for the chip |
//!
//! The commands are [`RtcCommand`]. The date is seven bytes in the order of
//! [`rtc_field`], BCD except the weekday.
//!
//! ## Behaviour and quirks
//!
//! 1. **Transaction.** A command starts eight bits of command and then the
//!    payload, at one bit per cartridge clock (384 kHz). Ready comes after
//!    every byte and at the end. The next byte moves only after port `0xCB`
//!    was written or read, and that access clears ready. The first byte to
//!    send is taken from the port when the command has gone out \[1].
//!    `single-source (WSdev)`; that nothing pauses between two bytes is
//!    `inferred`.
//! 2. **Invalid commands** end the transaction; bit 4 then reads as written
//!    \[1]. `single-source (WSdev)`.
//! 3. **No chip.** Every byte reads `0xFF` \[1]. `single-source (WSdev)`.
//! 4. **Bad values.** A bad year, weekday, hour or minute is stored as zero,
//!    a bad month or day as one. A bad second is kept and rolls over after a
//!    second. A day past the end of its month becomes the first of the next
//!    month \[2]. `single-source (WSdev)`.
//! 5. **Hour.** Bit 7 is set from noon on, in both hour modes. The 24-hour
//!    mode ignores it in a write \[2]. `single-source (WSdev)`.
//! 6. **Interrupt.** In the alarm and once-per-minute modes the chip latches
//!    its output until it is turned off; the steady minute mode also lets go
//!    at second 30. In the frequency mode the output is low while a selected
//!    divider bit is low \[2]. `single-source (WSdev)`. Bits 0 and 15 of the
//!    alarm word select 32768 Hz and 1 Hz, as in the table of the page; the
//!    text speaks of 15 bits (U-4381).
//! 7. **Command 9** writes `0xFFFF` to the alarm register, because the chip
//!    takes the idle line for data \[2]. `single-source (WSdev)`.
//! 8. **Time base.** The second is 3 072 000 processor clocks, although the
//!    chip has its own crystal, so a run repeats exactly. A date, a time and
//!    a reset leave the running second alone (U-4381).
//!
//! ## Known unknowns
//!
//! - U-4381: divider bits, divider reset, and the output when the interrupt
//!   mode changes.
//!
//! ## References
//!
//! 1. `WSdev` wiki, "Bandai 2003", <https://ws.nesdev.org/wiki/Bandai_2003>
//! 2. `WSdev` wiki, "Real-Time Clock",
//!    <https://ws.nesdev.org/wiki/Real-Time_Clock>

use top_state::Pod;

use crate::cart::{
    RTC_24_HOURS, RTC_POWER_LOST, RTC_POWER_ON_ALARM, RTC_POWER_ON_CONFIGURATION, RtcCommand,
    rtc_field,
};

/// Processor clocks of a second.
const SECOND: u64 = 3_072_000;
/// The once-per-minute modes trigger during the first 10 ms of a minute.
const MINUTE_PULSE: u64 = SECOND / 100;
/// Processor clocks of a byte on the serial line, eight cartridge clocks.
pub const BYTE_CLOCKS: u64 = 64;

/// Configuration bits that exist besides the power flag.
const WRITABLE: u8 = 0x6A;
const MODE_FREQUENCY: u8 = 0x02;
const MODE_MINUTE: u8 = 0x08;
const MODE_ALARM: u8 = 0x20;

/// Date and time. Binary, except the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct DateTime {
    /// Years since 2000.
    #[id(1)]
    pub year: u8,
    #[id(2)]
    pub month: u8,
    #[id(3)]
    pub day: u8,
    /// Counts by itself; by convention zero is a Sunday.
    #[id(4)]
    pub weekday: u8,
    /// `0..=23` in both hour modes.
    #[id(5)]
    pub hour: u8,
    #[id(6)]
    pub minute: u8,
    /// BCD, because the chip keeps an impossible value.
    #[id(7)]
    pub second: u8,
}

impl DateTime {
    /// The date after power-on and after a reset.
    pub const FIRST: Self = Self {
        year: 0,
        month: 1,
        day: 1,
        weekday: 0,
        hour: 0,
        minute: 0,
        second: 0,
    };

    /// Whether the chip can hold these values.
    #[must_use]
    pub const fn valid(self) -> bool {
        self.year < 100
            && matches!(self.month, 1..=12)
            && matches!(self.day, 1..=31)
            && self.weekday < 7
            && self.hour < 24
            && self.minute < 60
            && self.second < 0x80
    }

    const fn month_days(self) -> u8 {
        match self.month {
            4 | 6 | 9 | 11 => 30,
            2 if self.year % 4 == 0 => 29,
            2 => 28,
            _ => 31,
        }
    }

    const fn next_month(&mut self) {
        self.day = 1;
        self.month += 1;
        if self.month > 12 {
            self.month = 1;
            self.year = (self.year + 1) % 100;
        }
    }

    const fn tick(&mut self) {
        match from_bcd(self.second) {
            Some(second) if second < 59 => {
                self.second = bcd(second + 1);
                return;
            }
            _ => self.second = 0,
        }
        self.minute += 1;
        if self.minute < 60 {
            return;
        }
        self.minute = 0;
        self.hour += 1;
        if self.hour < 24 {
            return;
        }
        self.hour = 0;
        self.weekday = (self.weekday + 1) % 7;
        self.day += 1;
        if self.day > self.month_days() {
            self.next_month();
        }
    }
}

const fn bcd(value: u8) -> u8 {
    ((value / 10) << 4) | (value % 10)
}

const fn from_bcd(value: u8) -> Option<u8> {
    if value >> 4 < 10 && value & 0x0F < 10 {
        Some((value >> 4) * 10 + (value & 0x0F))
    } else {
        None
    }
}

/// The BCD value if it lies in `low..=high`, else `low`.
const fn bounded(value: u8, low: u8, high: u8) -> u8 {
    match from_bcd(value) {
        Some(value) if value >= low && value <= high => value,
        _ => low,
    }
}

/// The clock chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Clock {
    #[id(1)]
    pub date: DateTime,
    #[id(2)]
    pub configuration: u8,
    /// The alarm register in the order the bytes are sent.
    #[id(3)]
    pub alarm: [u8; 2],
    #[id(4)]
    latched: bool,
    /// Time at which the running second began.
    #[id(5)]
    second_start: u64,
}

impl Default for Clock {
    /// A chip whose battery was just fitted.
    fn default() -> Self {
        Self {
            date: DateTime::FIRST,
            configuration: RTC_POWER_ON_CONFIGURATION,
            alarm: RTC_POWER_ON_ALARM.to_le_bytes(),
            latched: false,
            second_start: 0,
        }
    }
}

impl Clock {
    fn run(&mut self, until: u64) {
        while until >= self.second_start + SECOND {
            self.second_start += SECOND;
            self.date.tick();
            self.trigger(self.second_start);
        }
    }

    const fn hour_byte(&self) -> u8 {
        let hour = self.date.hour;
        let afternoon = if hour >= 12 { 0x80 } else { 0 };
        let shown = if self.configuration & RTC_24_HOURS != 0 {
            hour
        } else {
            hour % 12
        };
        bcd(shown) | afternoon
    }

    /// Follows the conditions of the latched interrupt modes.
    fn trigger(&mut self, time: u64) {
        let mode = self.configuration;
        if mode & MODE_MINUTE != 0 {
            if self.date.second == 0 && time.saturating_sub(self.second_start) < MINUTE_PULSE {
                self.latched = true;
            } else if mode & MODE_FREQUENCY != 0 && self.date.second >= 0x30 {
                self.latched = false;
            }
        } else if mode & MODE_FREQUENCY != 0 || mode & MODE_ALARM == 0 {
            self.latched = false;
        } else if self.alarm[0] & 0xBF == self.hour_byte()
            && self.alarm[1] & 0x7F == bcd(self.date.minute)
        {
            self.latched = true;
        }
    }

    /// The interrupt output is active.
    fn interrupt(&self, time: u64) -> bool {
        if self.configuration & (MODE_MINUTE | MODE_FREQUENCY) == MODE_FREQUENCY {
            // 65536 steps in a second: bit 0 is the crystal, bit 15 is 1 Hz.
            let divider = (time.saturating_sub(self.second_start) * 8 / 375) as u16;
            !divider & u16::from_le_bytes(self.alarm) != 0
        } else {
            self.latched
        }
    }

    fn date_bytes(&self) -> [u8; 7] {
        let date = &self.date;
        [
            bcd(date.year),
            bcd(date.month),
            bcd(date.day),
            date.weekday,
            self.hour_byte(),
            bcd(date.minute),
            date.second,
        ]
    }

    /// `bytes` are hour, minute and second.
    fn set_time(&mut self, bytes: &[u8]) {
        self.date.hour = if self.configuration & RTC_24_HOURS != 0 {
            bounded(bytes[0] & 0x3F, 0, 23)
        } else {
            bounded(bytes[0] & 0x1F, 0, 11) + if bytes[0] & 0x80 != 0 { 12 } else { 0 }
        };
        self.date.minute = bounded(bytes[1] & 0x7F, 0, 59);
        self.date.second = bytes[2] & 0x7F;
    }

    fn set_date(&mut self, bytes: [u8; 7]) {
        self.date.year = bounded(bytes[rtc_field::YEAR], 0, 99);
        self.date.month = bounded(bytes[rtc_field::MONTH] & 0x1F, 1, 12);
        self.date.day = bounded(bytes[rtc_field::DAY] & 0x3F, 1, 31);
        self.date.weekday = bounded(bytes[rtc_field::WEEKDAY] & 0x07, 0, 6);
        if self.date.day > self.date.month_days() {
            self.date.next_month();
        }
        self.set_time(&bytes[rtc_field::HOUR..]);
    }

    /// What the chip sends for `command`.
    fn send(&mut self, command: RtcCommand) -> [u8; 7] {
        let mut bytes = [0xFF; 7];
        match command {
            RtcCommand::ReadConfiguration => {
                bytes[0] = self.configuration;
                self.configuration &= !RTC_POWER_LOST;
            }
            RtcCommand::ReadDateTime => bytes = self.date_bytes(),
            RtcCommand::ReadTime => {
                bytes[..3].copy_from_slice(&self.date_bytes()[rtc_field::HOUR..]);
            }
            _ => {}
        }
        bytes
    }

    /// Carries out `command` once its payload is complete.
    fn execute(&mut self, command: RtcCommand, bytes: [u8; 7], time: u64) {
        match command {
            RtcCommand::Reset => {
                self.date = DateTime::FIRST;
                self.configuration = 0;
                self.alarm = [0; 2];
            }
            RtcCommand::WriteConfiguration => {
                self.configuration = (self.configuration & RTC_POWER_LOST) | (bytes[0] & WRITABLE);
            }
            RtcCommand::WriteDateTime => self.set_date(bytes),
            RtcCommand::WriteTime => self.set_time(&bytes[..3]),
            RtcCommand::WriteAlarm => self.alarm = [bytes[0], bytes[1]],
            RtcCommand::Nonsense(9) => self.alarm = [0xFF; 2],
            _ => {}
        }
        self.trigger(time);
    }
}

/// Where a transaction stands. Its command is the one in the port.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Phase {
    #[default]
    Idle = 0,
    /// The command byte goes out.
    Command = 1,
    /// A payload byte moves.
    Payload = 2,
    /// Ready for the program's next access to the data port.
    Program = 3,
}

/// Ports `0xCA` and `0xCB` of the 2003. Times are processor clocks since
/// power-on and never go back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Interface {
    /// The chip, if the board has one.
    #[id(1)]
    pub clock: Option<Clock>,
    /// Command and busy bit.
    #[id(2)]
    command: u8,
    #[id(3)]
    ready: bool,
    #[id(4)]
    data: u8,
    #[id(5)]
    phase: Phase,
    /// When the byte that is moving is complete.
    #[id(6)]
    due: u64,
    #[id(7)]
    position: u8,
    #[id(8)]
    payload: [u8; 7],
}

impl Default for Interface {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Interface {
    /// No chip fitted and no transaction.
    pub const POWER_ON: Self = Self {
        clock: None,
        command: 0,
        ready: false,
        data: 0,
        phase: Phase::Idle,
        due: 0,
        position: 0,
        payload: [0; 7],
    };
}

impl Interface {
    #[must_use]
    pub fn new(clock: Option<Clock>) -> Self {
        Self {
            clock,
            ..Self::default()
        }
    }

    /// Whether the port can be in this state after [`Self::run`] at `time`.
    #[must_use]
    pub fn valid(&self, time: u64) -> bool {
        let moving = matches!(self.phase, Phase::Command | Phase::Payload);
        let transaction = RtcCommand::from_port(self.command).is_some_and(|command| {
            self.phase == Phase::Command || self.position < command.payload_bytes()
        });
        self.command < 0x20
            && (self.phase == Phase::Idle || transaction)
            && (!moving || self.due > time && self.due - time <= BYTE_CLOCKS)
            && self.clock.is_none_or(|clock| {
                clock.date.valid()
                    && clock.second_start <= time
                    && time - clock.second_start < SECOND
            })
    }

    /// Lets the time up to `until` pass.
    pub fn run(&mut self, until: u64) {
        while matches!(self.phase, Phase::Command | Phase::Payload) && self.due <= until {
            let time = self.due;
            self.run_clock(time);
            self.byte_done(time);
        }
        self.run_clock(until);
    }

    fn run_clock(&mut self, until: u64) {
        if let Some(clock) = &mut self.clock {
            clock.run(until);
        }
    }

    fn byte_done(&mut self, time: u64) {
        let Some(command) = RtcCommand::from_port(self.command) else {
            self.phase = Phase::Idle;
            return;
        };
        match self.phase {
            Phase::Command => {
                if command.payload_bytes() == 0 {
                    self.finish(command, time);
                    return;
                }
                if command.is_read() {
                    self.payload = match &mut self.clock {
                        Some(clock) => clock.send(command),
                        None => [0xFF; 7],
                    };
                } else {
                    self.payload[0] = self.data;
                }
                self.position = 0;
                self.phase = Phase::Payload;
                self.due = time + BYTE_CLOCKS;
            }
            Phase::Payload => {
                if command.is_read() {
                    self.data = self.payload[usize::from(self.position)];
                }
                self.position += 1;
                self.ready = true;
                if self.position == command.payload_bytes() {
                    self.finish(command, time);
                } else {
                    self.phase = Phase::Program;
                }
            }
            Phase::Idle | Phase::Program => {}
        }
    }

    fn finish(&mut self, command: RtcCommand, time: u64) {
        if let Some(clock) = &mut self.clock {
            clock.execute(command, self.payload, time);
        }
        self.command &= 0x0F;
        self.ready = true;
        self.phase = Phase::Idle;
    }

    /// Reads port `0xCA`.
    pub fn read_status(&mut self, time: u64) -> u8 {
        self.run(time);
        self.command | u8::from(self.ready) << 7
    }

    /// Writes port `0xCA`.
    pub fn write_command(&mut self, value: u8, time: u64) {
        self.run(time);
        self.command = value & 0x1F;
        self.ready = false;
        self.due = time + BYTE_CLOCKS;
        self.phase = if RtcCommand::from_port(value).is_some() {
            Phase::Command
        } else {
            Phase::Idle
        };
    }

    /// Reads port `0xCB`.
    pub fn read_data(&mut self, time: u64) -> u8 {
        self.run(time);
        self.data_access(true, time);
        self.data
    }

    /// Writes port `0xCB`.
    pub fn write_data(&mut self, value: u8, time: u64) {
        self.run(time);
        self.data = value;
        self.data_access(false, time);
    }

    fn data_access(&mut self, read: bool, time: u64) {
        let direction = RtcCommand::from_port(self.command).map(RtcCommand::is_read);
        match self.phase {
            Phase::Idle => self.ready = false,
            Phase::Program if direction == Some(read) => {
                if !read {
                    self.payload[usize::from(self.position)] = self.data;
                }
                self.ready = false;
                self.due = time + BYTE_CLOCKS;
                self.phase = Phase::Payload;
            }
            _ => {}
        }
    }

    /// Level of the cartridge interrupt at `time`, which [`Self::run`] has
    /// reached.
    #[must_use]
    pub fn interrupt(&self, time: u64) -> bool {
        self.clock
            .as_ref()
            .is_some_and(|clock| clock.interrupt(time))
    }
}
