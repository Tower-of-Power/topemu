// SPDX-License-Identifier: MPL-2.0
//! Seiko Instruments S-3511A real-time clock
//!
//! ## Used in
//!
//! RTC-equipped Game Boy Advance Game Paks and WonderSwan cartridges. \[3]\[4]
//!
//! ## Overview
//!
//! A 32,768 Hz oscillator drives a battery-backed calendar and the frequency
//! divider. The three-wire serial interface consists of active-high CS, SCK
//! and bidirectional SIO. SIO and the independent INT output are open-drain.
//! Owners supply ticks per second and advance time explicitly. Cartridge
//! clocks, GPIO directions, mapper busy/ready bits and pull-ups belong to the
//! owner. \[1] pp. 1–3, 8, 17.
//!
//! ## Register / port map
//!
//! Wire order is `0110 C2 C1 C0 R/W` (R/W = 1 for reads). Payload bytes
//! travel least-significant bit first. \[1] pp. 3–8; \[2] Table 10.
//!
//! | C2:C1:C0 | Wire byte (MSB first) | Payload | Operation |
//! |---|---|---|---|
//! | 000 | 60 / 61 | — | Reset on either direction |
//! | 001 | 62 / 63 | 1 byte | Status: POWER 7, 24-hour 6, alarm 5, minute 3, frequency 1 |
//! | 010 | 64 / 65 | 7 bytes | Year, month, day, weekday, hour, minute, second |
//! | 011 | 66 / 67 | 3 bytes | Hour, minute, second |
//! | 100 | 68 | 2 bytes | Write INT: hour/minute or low/high frequency mask |
//! | 101 | 6A / 6B | — | Unassigned in \[2] |
//! | 110 | 6C | — | Factory TEST start |
//! | 111 | 6E | — | Factory TEST end |
//!
//! ## Behaviour and quirks
//!
//! 1. SCK idles high for transfers. The sender presents command bits at
//!    falling edges and the receiver decodes the command on rising edge
//!    eight. Payload bits follow from the next falling edge. CS low stops
//!    communication and releases SIO. Clocks after the specified transfer
//!    length are ignored. \[1] pp. 2–5, 24.
//! 2. Table 2 uses the WonderSwan table's numbering. Reversing only the
//!    three index bits gives the implementation labels in the GBA table
//!    (status 001 becomes 100, time 011 becomes 110, INT 100 becomes 001).
//!    This explains the numbers. Sending the GBA labels unchanged in an
//!    MSB-first frame would select different operations. Both first-bit-in-
//!    bit-7 and first-bit-in-bit-0 byte representations can send the same
//!    wire sequence. \[1] p. 5; \[3]\[4].
//! 3. Calendar writes normalize invalid BCD to zero, or one for month and
//!    day. A valid day outside its month advances to the first of the next
//!    month. An invalid second is visible until the second carry, which
//!    clears it and increments the minute. The weekday is an independent
//!    modulo-seven counter. Calendar years are 2000–2099. Hours are 00–11
//!    plus PM in 12-hour mode or 00–23 in 24-hour mode. In both formats bit 7
//!    reads high from noon, and 24-hour writes ignore that bit. \[1] pp. 6, 10.
//! 4. POWER and TEST are read-only fields. Cold power-on initializes
//!    status to 82h, INT to 8000h (1 Hz), and date to year 00, January 1,
//!    weekday 0, midnight. Reset restores that date, clears TEST, and
//!    zeros status and INT. A low-voltage sample sets POWER and suspends
//!    further sampling. Status read reports the latch and resumes sampling.
//!    A later healthy sample can clear POWER. The latch updates at the end
//!    of the sampling pulse, about 15.6 ms after mid-second. The model
//!    samples the owner's voltage level at that point. \[1] pp. 7, 9–10, 13.
//! 5. INT mode is selected by status bits 3 and 1 (00 alarm or disabled,
//!    01 frequency, 10 minute edge, 11 minute steady). Bit 5 enables the
//!    alarm in mode 00. The alarm compares the written packed hour and
//!    minute, including PM, and latches low on the matching minute. A
//!    time-only write can also latch the midnight alarm when it clears the
//!    time register before setting the new time. \[1] p. 27 (FAQ 17S35004).
//!    The minute edge latches low on minute carry and can assert again if
//!    re-enabled within 10 ms of that carry. The steady mode goes low on
//!    minute carry and high at second 30. Re-enable while its pulse is
//!    still low can expose it again. The interrupt register is write-only.
//!    Frequency mode ANDs the waveforms selected by bits 0–15 at
//!    32768 Hz, 16384 Hz, ..., 1 Hz. INT low is asserted. \[1] pp. 8–12.
//! 6. TEST start/end are reserved for factory use. The datasheet documents
//!    the readable TEST flag in second bit 7 and clearing it by test end
//!    or reset. There is no documented forced-IRQ strobe. \[1] pp. 5–6, 9, 14.
//!
//! ## Saved state and ADR-0069 interface
//!
//! Saved embedded inside each owner's chunk until a second family saves it
//! (currently WonderSwan `WSRT 2`). When a second family saves [`S3511a`],
//! assign it a shared chunk tag and append its row to `schemas/shared.lock`.
//!
//! Owners following ADR-0069 use [`S3511a::set_date`] to load a start date
//! without incrementing the guest write counter, [`S3511a::advance_seconds`]
//! for constant-time catch-up across powered-off intervals, and
//! [`S3511a::date_writes`] to detect guest date/time writes.
//!
//! ## Known unknowns
//!
//! - U-3540 — Factory test entry/exit direction and effects beyond the TEST flag.
//! - U-3542 — Command 101 appears as a second INT setting in \[1] Table 2, despite
//!   the single INT register. This model follows the seven-command table
//!   in \[2] and leaves 101 unassigned.
//! - U-3541 — Divider phase on writes/reset, mid-transfer latching, aborted writes,
//!   hour-mode switches, and INT mode-transition edges need silicon
//!   confirmation, including the point within a time write when the
//!   midnight alarm can assert. The model keeps divider phase continuous,
//!   snapshots reads at decode, commits full writes together, preserves the
//!   represented time across hour-mode changes, and clears the interrupt
//!   latch when leaving its mode.
//!
//! ## References
//!
//! 1. Seiko Instruments, [S-3511A Series datasheet](https://abcelectronique.org/composants/telechargement_datasheet.php?id=836836&part-number=S-3511ASeries),
//!    printed pages. Primary source, high confidence except where noted.
//! 2. Seiko Instruments, [S-3511A Rev. 1.4_00, Japanese edition](https://datasheet.datasheetarchive.com/originals/crawler/sii-ic.com/bf80611a1e46209952e5e74e5f84cad9.pdf#page=10),
//!    Table 10. Primary source, high confidence except where noted.
//! 3. TopEmu GBA RTC, `crates/top-cart/src/gba/cart/rtc.rs:16–43`.
//!    Source for implementation conventions, not a hardware reference.
//! 4. TopEmu WonderSwan RTC, `crates/top-wswan/src/rtc.rs:17–46`, and
//!    [WSdev Real-Time Clock](https://ws.nesdev.org/wiki/Real-Time_Clock).
//!    Source for implementation conventions, single-source board evidence.

#![no_std]
#![forbid(unsafe_code)]

mod calendar;

use calendar::Calendar;
use core::num::NonZeroU32;
use top_state::Pod;
use top_time::civil::CivilTime;

const POWER: u8 = 0x80;
const HOUR_24: u8 = 0x40;
const ALARM: u8 = 0x20;
const MINUTE: u8 = 0x08;
const FREQUENCY: u8 = 0x02;
const WRITABLE: u8 = HOUR_24 | ALARM | MINUTE | FREQUENCY;

const TICK_RATE_LIMIT: u64 = 1 << 32;

const COMMAND: u8 = 0;
const READ: u8 = 1;
const WRITE: u8 = 2;
const DONE: u8 = 3;

/// Byte packing for an owner that drives eight serial clocks at a time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BitOrder {
    /// The byte's bit 7 is sent or received first.
    MostSignificantFirst,
    /// The byte's bit 0 is sent or received first.
    LeastSignificantFirst,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Interrupt {
    Disabled,
    Alarm,
    Frequency,
    MinuteEdge,
    MinuteSteady,
}

/// Clock and serial transaction state, including all in-flight signals.
///
/// Owners may encode and decode it with [`Pod`] even with CS asserted.
/// Advance the clock before changing pins when these actions share a tick.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct S3511a {
    #[id(1)]
    #[range(1..TICK_RATE_LIMIT)]
    ticks_per_second: u64,
    #[id(2)]
    #[range(0..TICK_RATE_LIMIT)]
    phase: u64,
    #[id(3)]
    calendar: Calendar,
    #[id(4)]
    status: u8,
    #[id(5)]
    int_register: u16,
    #[id(6)]
    supply: VoltageDetector,
    #[id(7)]
    irq_latch: bool,
    #[id(8)]
    minute_carry: bool,
    #[id(9)]
    steady_low: bool,
    #[id(10)]
    serial: Serial,
    /// Guest writes that loaded the date or time counters (ADR-0069 K3).
    #[id(11)]
    date_writes: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct VoltageDetector {
    #[id(1)]
    below_threshold: bool,
    #[id(2)]
    sampling: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Serial {
    #[id(1)]
    cs: bool,
    #[id(2)]
    sck: bool,
    #[id(3)]
    sio_low: bool,
    #[id(4)]
    #[range(0..4)]
    stage: u8,
    #[id(5)]
    command: u8,
    #[id(6)]
    #[range(0..57)]
    bits: u8,
    #[id(7)]
    #[range(0..57)]
    length: u8,
    #[id(8)]
    data: [u8; 7],
}

impl Serial {
    const IDLE: Self = Self {
        cs: false,
        sck: true,
        sio_low: false,
        stage: COMMAND,
        command: 0,
        bits: 0,
        length: 0,
        data: [0; 7],
    };

    const fn valid(self) -> bool {
        self.stage < 4 && self.bits <= 56 && self.length <= 56
    }
}

impl Default for S3511a {
    /// Power-on state on the chip's native 32,768 Hz crystal grid.
    /// Allows embedding `Option<S3511a>` inside `Pod` state records.
    fn default() -> Self {
        const CRYSTAL_HZ: NonZeroU32 = match NonZeroU32::new(32_768) {
            Some(rate) => rate,
            None => unreachable!(),
        };
        Self::new(CRYSTAL_HZ)
    }
}

impl S3511a {
    /// Power on a fresh chip, with the calibration output active.
    #[must_use]
    pub const fn new(ticks_per_second: NonZeroU32) -> Self {
        Self {
            ticks_per_second: ticks_per_second.get() as u64,
            phase: 0,
            calendar: Calendar::RESET,
            status: POWER | FREQUENCY,
            int_register: 0x8000,
            supply: VoltageDetector {
                below_threshold: false,
                sampling: false,
            },
            irq_latch: false,
            minute_carry: false,
            steady_low: false,
            serial: Serial::IDLE,
            date_writes: 0,
        }
    }

    /// Whether the chip state satisfies its internal invariants.
    #[must_use]
    pub const fn valid(&self) -> bool {
        self.ticks_per_second >= 1
            && self.ticks_per_second < TICK_RATE_LIMIT
            && self.phase < self.ticks_per_second
            && self.calendar.valid()
            && self.status & !(POWER | WRITABLE) == 0
            && self.serial.valid()
    }

    /// The owner's tick rate in ticks per second.
    #[must_use]
    pub const fn ticks_per_second(&self) -> u64 {
        self.ticks_per_second
    }

    /// Ticks elapsed within the current second.
    #[must_use]
    pub const fn phase(&self) -> u64 {
        self.phase
    }

    /// The status register (including the read-only POWER latch in bit 7).
    #[must_use]
    pub const fn status(&self) -> u8 {
        self.status
    }

    /// The write-only 16-bit INT register (alarm time or frequency mask).
    #[must_use]
    pub const fn int_register(&self) -> u16 {
        self.int_register
    }

    /// The seven calendar bytes in the current hour mode.
    #[must_use]
    pub const fn calendar_bytes(&self) -> [u8; 7] {
        self.calendar.bytes(self.is_24_hour())
    }

    /// Number of guest writes that loaded the date or time counters
    /// (ADR-0069 K3). Session initialization via [`Self::set_date`] does not
    /// increment it.
    #[must_use]
    pub const fn date_writes(&self) -> u64 {
        self.date_writes
    }

    /// Set the calendar date and time from a session start record (ADR-0069).
    /// Dates before 2000 clamp to 2000-01-01 00:00:00 and years wrap modulo
    /// 100. Status, INT register, interrupt latch, subsecond phase, serial
    /// state and [`Self::date_writes`] are preserved.
    pub fn set_date(&mut self, now: CivilTime) {
        let civil = now.max(CivilTime::Y2000).civil();
        self.calendar.set_civil(civil);
        self.minute_carry = false;
        self.steady_low = false;
    }

    /// Set whether the supply is below the voltage detector's threshold.
    /// Detection occurs during subsequent advancement of emulated time.
    pub const fn set_voltage_low(&mut self, below_threshold: bool) {
        self.supply.below_threshold = below_threshold;
    }

    /// Advance the oscillator and calendar by ticks on the owner's grid.
    pub fn advance(&mut self, ticks: u64) {
        let rate = self.ticks_per_second;
        let phase = self.phase % rate;
        let elapsed = phase + ticks % rate;
        self.phase = elapsed % rate;
        self.sample_supply(phase, ticks);
        self.advance_calendar_seconds(ticks / rate + elapsed / rate);
    }

    /// Advance the calendar by whole seconds in constant time (ADR-0069 S5),
    /// matching `seconds` single-second carries including alarm, minute and
    /// voltage-detector latches. Subsecond phase is preserved.
    pub fn advance_seconds(&mut self, seconds: u64) {
        if seconds == 0 {
            return;
        }
        self.sample_supply(self.phase % self.ticks_per_second, self.ticks_per_second);
        self.advance_calendar_seconds(seconds);
    }

    fn advance_calendar_seconds(&mut self, mut seconds: u64) {
        if seconds == 0 {
            return;
        }
        let to_minute = match calendar::decimal(self.calendar.second) {
            Some(0) => 0,
            Some(second) if second < 60 => u64::from(60 - second),
            _ => 1,
        };
        if to_minute > 0 {
            if seconds <= to_minute {
                for _ in 0..seconds {
                    self.second_carry();
                }
                return;
            }
            for _ in 0..to_minute {
                self.second_carry();
            }
            seconds -= to_minute;
        }
        let whole_minutes = seconds / 60;
        let rem_seconds = seconds % 60;
        if whole_minutes > 0 {
            match self.interrupt() {
                Interrupt::Alarm => {
                    if let Some(target) = alarm_target(self.int_register, self.is_24_hour()) {
                        let current = self.calendar.minute_of_day();
                        let distance = if target > current {
                            target - current
                        } else {
                            1440 - current + target
                        };
                        self.irq_latch |= whole_minutes >= distance;
                    }
                    self.steady_low = false;
                }
                Interrupt::MinuteEdge => {
                    self.irq_latch = true;
                    self.steady_low = false;
                }
                Interrupt::MinuteSteady => self.steady_low = true,
                Interrupt::Disabled | Interrupt::Frequency => self.steady_low = false,
            }
            self.calendar.advance_minutes(whole_minutes);
            self.minute_carry = true;
        }
        for _ in 0..rem_seconds {
            self.second_carry();
        }
    }

    fn sample_supply(&mut self, phase: u64, ticks: u64) {
        // Figure 13: the pulse begins at 1/2 s and ends 1/64 s later.
        let rate = self.ticks_per_second;
        let latch_tick = (33 * rate).div_ceil(64);
        let until_latch = if phase < latch_tick {
            latch_tick - phase
        } else {
            rate - phase + latch_tick
        };
        if self.supply.sampling && ticks >= until_latch {
            self.status = (self.status & !POWER) | (u8::from(self.supply.below_threshold) << 7);
            self.supply.sampling = !self.supply.below_threshold;
        }
    }

    fn second_carry(&mut self) {
        self.minute_carry = self.calendar.tick();
        if self.calendar.second == 0x30 {
            self.steady_low = false;
        }
        if self.minute_carry {
            match self.interrupt() {
                Interrupt::Alarm => {
                    let alarm_time = self.int_register.to_le_bytes();
                    self.irq_latch |= alarm_time
                        == [
                            self.calendar.hour_byte(self.is_24_hour()),
                            self.calendar.minute_byte(),
                        ];
                }
                Interrupt::MinuteEdge => self.irq_latch = true,
                Interrupt::MinuteSteady => self.steady_low = true,
                Interrupt::Disabled | Interrupt::Frequency => {}
            }
        }
    }

    const fn is_24_hour(&self) -> bool {
        self.status & HOUR_24 != 0
    }

    const fn interrupt(&self) -> Interrupt {
        match self.status & (MINUTE | FREQUENCY) {
            FREQUENCY => Interrupt::Frequency,
            MINUTE => Interrupt::MinuteEdge,
            0 if self.status & ALARM != 0 => Interrupt::Alarm,
            0 => Interrupt::Disabled,
            _ => Interrupt::MinuteSteady,
        }
    }

    /// Whether the open-drain INT output pulls its pin low.
    #[must_use]
    pub fn int_low(&self) -> bool {
        match self.interrupt() {
            Interrupt::Disabled => false,
            Interrupt::Alarm | Interrupt::MinuteEdge => self.irq_latch,
            Interrupt::MinuteSteady => self.steady_low,
            Interrupt::Frequency => {
                let divider = (self.phase << 16) / self.ticks_per_second;
                let mask = u64::from(self.int_register);
                divider & mask != mask
            }
        }
    }

    fn write_status(&mut self, data: u8) {
        let old_mode = self.interrupt();
        self.status = (self.status & POWER) | (data & WRITABLE);
        let mode = self.interrupt();
        if mode != old_mode {
            self.irq_latch = mode == Interrupt::MinuteEdge
                && self.minute_carry
                && self.phase * 100 < self.ticks_per_second;
        }
    }

    /// Whether the open-drain SIO output pulls its pin low.
    #[must_use]
    pub const fn sio_low(&self) -> bool {
        self.serial.sio_low
    }

    /// Set chip select, serial clock, and the logic level presented by the
    /// owner on SIO. Change SIO before or with a falling SCK edge.
    pub fn set_pins(&mut self, cs: bool, sck: bool, sio: bool) {
        if !cs || !self.serial.cs {
            self.serial = Serial {
                cs,
                sck,
                ..Serial::IDLE
            };
            return;
        }
        let was_high = self.serial.sck;
        self.serial.sck = sck;
        if was_high && !sck {
            self.serial_fall(sio);
        } else if !was_high && sck && self.serial.stage == COMMAND && self.serial.bits == 8 {
            self.decode_command();
        }
    }

    /// Clock one byte with CS already high and SCK high at entry and exit.
    /// Returned bits are sampled on rising SCK with an assumed pull-up.
    /// The owner advances time between bytes or uses [`Self::set_pins`]
    /// directly when time must pass between individual edges.
    pub fn transfer_byte(&mut self, data: u8, order: BitOrder) -> u8 {
        let active = self.serial.cs;
        let send = match order {
            BitOrder::MostSignificantFirst => data.reverse_bits(),
            BitOrder::LeastSignificantFirst => data,
        };
        let mut received = 0;
        for bit in 0..8 {
            let sio = send & (1 << bit) != 0;
            self.set_pins(active, false, sio);
            self.set_pins(active, true, sio);
            received |= u8::from(!self.sio_low()) << bit;
        }
        match order {
            BitOrder::MostSignificantFirst => received.reverse_bits(),
            BitOrder::LeastSignificantFirst => received,
        }
    }

    fn serial_fall(&mut self, sio: bool) {
        if self.serial.stage == COMMAND && self.serial.bits < 8 {
            self.serial.command = (self.serial.command << 1) | u8::from(sio);
            self.serial.bits += 1;
            return;
        }
        self.serial.sio_low = false;
        let bits = self.serial.bits;
        if bits >= self.serial.length || bits >= 56 {
            return;
        }
        let byte = usize::from(bits / 8);
        let mask = 1 << (bits % 8);
        self.serial.bits += 1;
        if self.serial.stage == READ {
            self.serial.sio_low = self.serial.data[byte] & mask == 0;
        } else if self.serial.stage == WRITE {
            self.serial.data[byte] |= u8::from(sio) * mask;
            if self.serial.bits == self.serial.length {
                self.commit_write();
            }
        }
    }

    fn decode_command(&mut self) {
        let command = self.serial.command;
        self.serial.bits = 0;
        self.serial.stage = DONE;
        if command >> 4 != 6 {
            return;
        }
        let read = command & 1 != 0;
        let length = match (command >> 1 & 7, read) {
            (0, _) => {
                self.reset_registers();
                return;
            }
            (1, _) => 8,
            (2, _) => 56,
            (3, _) => 24,
            (4, false) => 16,
            (6 | 7, false) => {
                self.calendar.test = command == 0x6c;
                return;
            }
            _ => return,
        };
        self.serial.length = length;
        self.serial.stage = if read { READ } else { WRITE };
        if read {
            self.snapshot_read();
        }
    }

    fn snapshot_read(&mut self) {
        match self.serial.command {
            0x63 => {
                self.serial.data[0] = self.status;
                self.supply.sampling = true;
            }
            0x65 | 0x67 => {
                self.serial.data = self.calendar.bytes(self.is_24_hour());
                if self.serial.command == 0x67 {
                    self.serial.data.copy_within(4..7, 0);
                }
            }
            _ => {}
        }
    }

    fn commit_write(&mut self) {
        let data = self.serial.data;
        match self.serial.command {
            0x62 => self.write_status(data[0]),
            0x64 => {
                self.calendar
                    .write_date([data[0], data[1], data[2], data[3]]);
                self.write_time([data[4], data[5], data[6]]);
                self.date_writes = self.date_writes.wrapping_add(1);
            }
            0x66 => {
                // Seiko FAQ 17S35004: the transient zero time can match midnight.
                if self.interrupt() == Interrupt::Alarm && self.int_register == 0 {
                    self.irq_latch = true;
                }
                self.write_time([data[0], data[1], data[2]]);
                self.date_writes = self.date_writes.wrapping_add(1);
            }
            0x68 => self.int_register = u16::from_le_bytes([data[0], data[1]]),
            _ => {}
        }
    }

    fn write_time(&mut self, data: [u8; 3]) {
        self.calendar.write_time(data, self.is_24_hour());
        self.minute_carry = false;
        self.steady_low = false;
    }

    const fn reset_registers(&mut self) {
        self.calendar = Calendar::RESET;
        self.status = 0;
        self.int_register = 0;
        self.supply.sampling = true;
        self.irq_latch = false;
        self.minute_carry = false;
        self.steady_low = false;
    }
}

/// Convert the packed alarm register to a minute of the day (0..1440) when it
/// matches a reachable hour/minute encoding in the active hour mode.
fn alarm_target(int_register: u16, hour_24: bool) -> Option<u64> {
    let [alarm_hour, alarm_minute] = int_register.to_le_bytes();
    let minute = calendar::decimal(alarm_minute).filter(|&minute| minute < 60)?;
    let pm = alarm_hour & 0x80 != 0;
    let raw_hour = calendar::decimal(alarm_hour & 0x7f)?;
    let hour = if hour_24 {
        if pm && (12..24).contains(&raw_hour) || !pm && raw_hour < 12 {
            raw_hour
        } else {
            return None;
        }
    } else if raw_hour < 12 {
        raw_hour + if pm { 12 } else { 0 }
    } else {
        return None;
    };
    Some(u64::from(hour) * 60 + u64::from(minute))
}

#[cfg(test)]
mod tests;
