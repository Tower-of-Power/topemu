// SPDX-License-Identifier: MPL-2.0
//! Seiko Instruments S-3511A three-wire real-time clock.
//!
//! ## Used in
//!
//! RTC Game Paks including Pokémon Ruby/Sapphire/Emerald, Boktai and Sennen
//! Kazoku. GPIO wiring is described in [`super::gpio`]. \[1]\[2]\[3]
//!
//! ## Overview
//!
//! A battery-backed calendar advances independently of the serial clock.
//! In TopEmu initialize calendar time from a session-supplied epoch/calendar
//! and advance it by emulated time (16,777,216 master cycles per second).
//! The read command snapshots a consistent value for the entire transfer.
//! The Game Pak IRQ signal is separate from the GPIO data lines. \[1]\[2]
//!
//! ## Register / port map
//!
//! GPIO bit 0 is SCK, bit 1 is bidirectional SIO, and bit 2 is active-high
//! CS. The command column is the canonical byte as sent MSB first. Payload
//! bytes always transfer LSB first. \[1]\[2]\[3]
//!
//! | Register index | Write / read command | Bytes | Meaning |
//! |---:|---|---:|---|
//! | 0 | 60 / 61 | 0 | Force reset strobe |
//! | 1 | 62 / 63 | 0 in baseline | Undocumented |
//! | 2 | 64 / 65 | 7 | Year, month, day, weekday, hour, minute, second |
//! | 3 | 66 / 67 | 0 | Force IRQ strobe |
//! | 4 | 68 / 69 | 1 | Control/status |
//! | 5 | 6A / 6B | 0 in baseline | Undocumented |
//! | 6 | 6C / 6D | 3 | Hour, minute, second |
//! | 7 | 6E / 6F | 0 in baseline | Free/undocumented |
//!
//! ## Behaviour and quirks
//!
//! 1. **Framing and edges (single-source NanoBoyAdvance, \[2]\[4]).**
//!    Set SCK/SIO/CS to output (direction 7h). Start with CS low and SCK
//!    high, then assert CS. This starts a new command. Keep CS high through
//!    the packet. Present SIO before each SCK rising edge and clock eight
//!    command bits. Interpreted MSB first, the command is 60h plus twice
//!    the register index plus one for a read. If first bit is captured in
//!    bit 0, the equivalent is low nibble 6h, bits 6:4 register and bit 7
//!    read. NanoBoyAdvance also recognizes a captured upper nibble 6h by
//!    reversing that byte first, including its precedence if both nibbles
//!    are 6h. Example: the ordinary sequence 01101001 is control read;
//!    the first-bit-in-bit-0 representation is 96h. Capture data writes
//!    one bit at a time on SCK rising edges, low bit of each byte first.
//!    For reads release SIO (direction 5h) after the command, then clock
//!    each reply bit and read it while SCK is high. NanoBoyAdvance changes
//!    SIO on SCK rising, mGBA on falling. CS low ends/aborts the packet.
//!    Baseline SIO reads as zero with CS low. Extra clocks after the
//!    payload have no documented useful effect (U-2660).
//! 2. **Control (single-source NanoBoyAdvance, hardware differences in
//!    \[1]\[2]).** Bits 1, 3, 5 and 6 are writable and read back. Bit 1
//!    is associated with IRQ duty/hold and bit 5 has unknown purpose. Bit
//!    3 enables minute IRQ mode on the chip (30-second duty documented).
//!    Bit 6 selects 24-hour mode. Bit 7 is the hardware power-loss flag,
//!    cleared by reading control per GBATEK. Bits 0, 2 and 4 read as zero.
//!    Baseline powers up with 40h set, latches but does not schedule bit 3,
//!    and keeps power-loss zero. Hardware battery short reports 82h.
//! 3. **Date/time and strobes (single-source NanoBoyAdvance, documented
//!    variations, \[1]\[2]\[4]\[5]).** The calendar bytes are packed
//!    BCD, most significant nibble tens, least significant units. Year
//!    00–99 denotes 2000–2099 in host conversion, month 01–12, day 01–31
//!    subject to month/leap year, weekday 00–06 (Sunday zero), minute and
//!    second 00–59. In 24-hour mode NanoBoyAdvance returns 00–23 BCD.
//!    Hardware documentation uses hour bit 7 as PM in 12-hour mode,
//!    while Mesen2 sets it in both modes. NanoBoyAdvance uses hour modulo
//!    12 and folds the afternoon flag into the pre-BCD integer (OR 40h
//!    before BCD conversion). For example 13:xx returns 65h in 12-hour
//!    mode there, versus 81h with the documented bit-7 encoding. Keep
//!    the baseline byte rule for differential comparison.
//!
//!    Force-reset write clears control bits in NanoBoyAdvance and preserves
//!    its clock source. Force-IRQ write raises the Game Pak IRQ once.
//!    Date/time and time writes consume the required bytes with no calendar
//!    effect in NanoBoyAdvance. Mesen2 accepts those writes. Hardware
//!    reset clears date/time to zero except day/month to 01h and may
//!    strobe on either direction. Unsupported-register reads and reads of
//!    write strobes have no stable reference behavior (U-2660). Use no
//!    side effect in the baseline. GBATEK reports `FFh` for unused commands,
//!    suitable as idle high for an unsupported reply while selected.
//!
//! ## Independent test vectors
//!
//! 1. Start at 2024-02-29 Thursday 13:05:09 in 24-hour mode. Send bits
//!    01100101 with CS high, then read 56 bits with SIO released. The bytes
//!    decoded LSB first are 24 02 29 04 13 05 09h. The first eight wire bits
//!    are 00100100. A 6Dh read instead returns 13 05 09h. Advance a second
//!    mid-transfer and require the in-flight response to retain 09h.
//! 2. Write 68h then payload bits 01010100 (2Ah LSB first). Read back with
//!    69h, expecting 2Ah. A time read at 13:05:09 now starts with 65h on
//!    the NBA contract. Write 60h with no payload, and read control as 00h.
//! 3. Send seven command bits, drop CS, then start a full 66h command.
//!    There is exactly one Game Pak IRQ. Idle with CS low yields SIO=0.
//! 4. Starting at 2024-02-29 Thursday 23:59:59, advance 16,777,216 cycles.
//!    Date/time read in 24-hour mode returns 24 03 01 05 00 00 00h.
//!
//! ## Known unknowns
//!
//! - U-2660 — Exact PM flag/mode, write and reset semantics, unused
//!   registers, signal race/windows, and periodic IRQ timing. Use the
//!   defined baseline for observable behavior and emulated time.
//!
//! ## References
//!
//! 1. [GBATEK](https://problemkaputt.de/gbatek.htm#gbacartrealtimeclockrtc),
//!    `gbatek.htm:4316–4376`.
//! 2. [NanoBoyAdvance], `src/nba/src/hw/rom/gpio/rtc.cc:19–239` and
//!    `src/nba/include/nba/rom/gpio/rtc.hh:30–36,56–66,94–103`.
//! 3. [NanoBoyAdvance], `src/platform/core/src/game_db.cc:20–26,42–43,59–68` (RTC boards).
//! 4. [mGBA], `src/gba/cart/gpio.c:159–327`.
//! 5. [Mesen2], `Core/GBA/Cart/GbaRtc.cpp:78–159,161–235`.
//!
//! [NanoBoyAdvance]: https://github.com/nba-emu/NanoBoyAdvance/tree/55b5cf0ae3d929582ac5bfd486558173502b8354
//! [Mesen2]: https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2
//! [mGBA]: https://github.com/mgba-emu/mgba/tree/c63a312f61a6e48ba3d10b63aa6e9344f0f7801c

use top_state::Pod;
use top_time::{
    GbaCut, GbaTimebase,
    civil::{CivilTime, ClockAct},
};

const SECONDS_PER_DAY: u64 = 86_400;
/// Days in 2000 through 2099, after which the two-digit year repeats.
const CENTURY_DAYS: u64 = 36_525;
const MASTER_PER_SECOND: u32 = 16_777_216;
const CONTROL_WRITABLE: u8 = 0x6a;
const CONTROL_24_HOUR: u8 = 0x40;

const SCK: u8 = 1;
const SIO: u8 = 2;
const CS: u8 = 4;

/// Calendar, control and subsecond phase at power-on. A session captures this
/// from the host before construction; the core never reads a clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RtcSeed {
    /// Years since 2000.
    pub year: u8,
    pub month: u8,
    pub day: u8,
    /// Sunday is zero.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// Writable control bits 1, 3, 5 and 6.
    pub control: u8,
    /// Master cycles already elapsed in the current second.
    pub subsecond: u32,
}

impl Default for RtcSeed {
    fn default() -> Self {
        Self {
            year: 0,
            month: 1,
            day: 1,
            weekday: 6,
            hour: 0,
            minute: 0,
            second: 0,
            control: CONTROL_24_HOUR,
            subsecond: 0,
        }
    }
}

const fn month_days(year: u64, month: u64) -> u64 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 => 29,
        2 => 28,
        _ => 31,
    }
}

fn low_byte(value: u64) -> u8 {
    value.to_le_bytes()[0]
}

const fn bcd(value: u8) -> u8 {
    ((value / 10) << 4) | (value % 10)
}

const fn from_bcd(value: u8) -> Option<u8> {
    if value >> 4 < 10 && value & 0x0f < 10 {
        Some((value >> 4) * 10 + (value & 0x0f))
    } else {
        None
    }
}

impl RtcSeed {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.year < 100
            && (1..=12).contains(&self.month)
            && self.day >= 1
            && u64::from(self.day) <= month_days(u64::from(self.year), u64::from(self.month))
            && self.weekday < 7
            && self.hour < 24
            && self.minute < 60
            && self.second < 60
            && self.control & !CONTROL_WRITABLE == 0
            && self.subsecond < MASTER_PER_SECOND
    }

    /// The chip as it is after someone set it to `date`. A date before 2000
    /// becomes 2000-01-01 00:00:00, and the year keeps its last two digits.
    #[must_use]
    pub fn from_civil(date: CivilTime) -> Self {
        let date = date.max(CivilTime::Y2000).civil();
        Self {
            year: low_byte(u64::from(date.year % 100)),
            month: date.month,
            day: date.day,
            weekday: date.weekday,
            hour: date.hour,
            minute: date.minute,
            second: date.second,
            ..Self::default()
        }
    }

    /// Seconds since 2000-01-01 00:00:00 in this calendar.
    fn seconds(&self) -> u64 {
        let year = u64::from(self.year);
        let months: u64 = (1..u64::from(self.month))
            .map(|month| month_days(year, month))
            .sum();
        let days = year * 365 + year.div_ceil(4) + months + u64::from(self.day) - 1;
        days * SECONDS_PER_DAY
            + u64::from(self.hour) * 3600
            + u64::from(self.minute) * 60
            + u64::from(self.second)
    }

    /// Replace the calendar with the one at `total` seconds since 2000. The
    /// weekday is supplied because it counts independently of the date.
    fn at_seconds(self, total: u64, weekday: u8) -> Self {
        let days = total / SECONDS_PER_DAY % CENTURY_DAYS;
        let time = total % SECONDS_PER_DAY;
        let mut year = days / 1461 * 4;
        let mut rest = days % 1461;
        if rest >= 366 {
            rest -= 366;
            year += 1 + rest / 365;
            rest %= 365;
        }
        let mut month = 1;
        while rest >= month_days(year, month) {
            rest -= month_days(year, month);
            month += 1;
        }
        Self {
            year: low_byte(year),
            month: low_byte(month),
            day: low_byte(rest + 1),
            weekday,
            hour: low_byte(time / 3600),
            minute: low_byte(time / 60 % 60),
            second: low_byte(time % 60),
            ..self
        }
    }

    /// The calendar after `seconds` of battery time.
    #[must_use]
    pub fn advanced_by(self, seconds: u64) -> Self {
        let from = self.seconds();
        let total = from.saturating_add(seconds);
        let days = total / SECONDS_PER_DAY - from / SECONDS_PER_DAY;
        self.at_seconds(total, low_byte((u64::from(self.weekday) + days % 7) % 7))
    }

    /// The seven BCD bytes of a date/time read, in the selected hour mode.
    #[must_use]
    pub fn calendar_bytes(&self) -> [u8; 7] {
        let hour = if self.control & CONTROL_24_HOUR != 0 {
            self.hour
        } else {
            (self.hour % 12) | if self.hour >= 12 { 64 } else { 0 }
        };
        [
            bcd(self.year),
            bcd(self.month),
            bcd(self.day),
            bcd(self.weekday),
            bcd(hour),
            bcd(self.minute),
            bcd(self.second),
        ]
    }

    /// Decode saved date/time bytes. Returns `None` for an impossible calendar.
    #[must_use]
    pub fn from_calendar_bytes(bytes: [u8; 7], control: u8) -> Option<Self> {
        let [year, month, day, weekday, hour, minute, second] = bytes;
        let control = control & CONTROL_WRITABLE;
        let hour = if control & CONTROL_24_HOUR != 0 {
            from_bcd(hour & 0x3f)?
        } else {
            // Accept the documented bit 7 PM flag and the added-64 form.
            let (value, pm) = if hour & 0x80 != 0 {
                (from_bcd(hour & 0x3f)?, true)
            } else {
                let value = from_bcd(hour)?;
                (value % 64, value >= 64)
            };
            if value >= 12 {
                return None;
            }
            value + if pm { 12 } else { 0 }
        };
        let seed = Self {
            year: from_bcd(year)?,
            month: from_bcd(month)?,
            day: from_bcd(day)?,
            weekday: from_bcd(weekday)?,
            hour,
            minute: from_bcd(minute)?,
            second: from_bcd(second & 0x7f)?,
            control,
            subsecond: 0,
        };
        seed.is_valid().then_some(seed)
    }
}

/// Serial packet position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum RtcStage {
    #[default]
    Command = 0,
    Write = 1,
    Read = 2,
    /// Selected with nothing to send: SIO idles high.
    Float = 3,
    /// A finished write or strobe: the chip drives nothing.
    Ignore = 4,
}

/// Battery calendar and serial interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Rtc {
    /// Seconds since 2000 at power-on.
    #[id(1)]
    origin: u64,
    /// Master cycles into that second.
    #[id(2)]
    phase: u32,
    #[id(3)]
    weekday_bias: u8,
    #[id(4)]
    control: u8,
    #[id(5)]
    stage: RtcStage,
    #[id(6)]
    selected: bool,
    #[id(7)]
    clock: bool,
    #[id(8)]
    output: bool,
    #[id(9)]
    command: u8,
    #[id(10)]
    bits: u8,
    #[id(11)]
    data: [u8; 7],
}

const fn payload_bytes(command: u8) -> u8 {
    match command >> 1 & 7 {
        2 => 7,
        4 => 1,
        6 => 3,
        _ => 0,
    }
}

impl Rtc {
    /// Interface at power-on with no calendar, as on a board without an RTC.
    /// [`Self::new`] sets the calendar and control of a fitted chip.
    pub(super) const COLD: Self = Self {
        // 2000-01-01 with no control bit set.
        origin: 0,
        phase: 0,
        weekday_bias: 0,
        control: 0,
        // CS is low, so the interface waits for a command and drives
        // nothing. This is also the state [`Self::deselect`] restores.
        stage: RtcStage::Command,
        selected: false,
        clock: false,
        output: false,
        command: 0,
        bits: 0,
        data: [0; 7],
    };

    pub(super) fn new(seed: RtcSeed) -> Self {
        let origin = seed.seconds();
        let days = origin / SECONDS_PER_DAY;
        Self {
            origin,
            phase: seed.subsecond,
            weekday_bias: low_byte((u64::from(seed.weekday) + 7 - days % 7) % 7),
            control: seed.control,
            ..Self::COLD
        }
    }

    pub(super) fn valid(&self) -> bool {
        let bits = match self.stage {
            RtcStage::Command => self.bits < 8,
            RtcStage::Write | RtcStage::Read => self.bits < payload_bytes(self.command) * 8,
            RtcStage::Float | RtcStage::Ignore => true,
        };
        bits && self.phase < MASTER_PER_SECOND
            && self.weekday_bias < 7
            && self.control & !CONTROL_WRITABLE == 0
    }

    fn elapsed_edges(&self, at: GbaCut) -> u64 {
        at.edge()
            .saturating_add(u64::from(self.phase) * GbaTimebase::MASTER_CYCLE)
    }

    /// The running calendar at a cut.
    pub(super) fn now(&self, at: GbaCut) -> RtcSeed {
        let edges = self.elapsed_edges(at);
        let total = self.origin + edges / GbaTimebase::TICKS_PER_SECOND;
        let weekday = (total / SECONDS_PER_DAY + u64::from(self.weekday_bias)) % 7;
        let subsecond = edges % GbaTimebase::TICKS_PER_SECOND / GbaTimebase::MASTER_CYCLE;
        let [a, b, c, d, ..] = subsecond.to_le_bytes();
        RtcSeed {
            control: self.control,
            subsecond: u32::from_le_bytes([a, b, c, d]),
            ..RtcSeed::default()
        }
        .at_seconds(total, low_byte(weekday))
    }

    /// Change the calendar at a cut, as the player asked for it. The control
    /// bits and the serial interface stay.
    pub(super) fn change(&mut self, at: GbaCut, act: ClockAct) {
        const CENTURY: u64 = CENTURY_DAYS * SECONDS_PER_DAY;
        match act {
            ClockAct::Set(date) => {
                let seed = RtcSeed::from_civil(date);
                let into = at.edge() % GbaTimebase::TICKS_PER_SECOND;
                let left = (GbaTimebase::TICKS_PER_SECOND - into) / GbaTimebase::MASTER_CYCLE;
                let [a, b, c, d, ..] = left.to_le_bytes();
                self.phase = u32::from_le_bytes([a, b, c, d]) % MASTER_PER_SECOND;
                // `origin` counts from power-on, so a machine that ran for
                // longer than the date is old begins some centuries later. The
                // calendar reads the same.
                let ran = self.elapsed_edges(at) / GbaTimebase::TICKS_PER_SECOND;
                let date = seed.seconds();
                let total = date + ran.saturating_sub(date).div_ceil(CENTURY) * CENTURY;
                self.origin = total - ran;
                let weekday = u64::from(seed.weekday) + 7 - total / SECONDS_PER_DAY % 7;
                self.weekday_bias = low_byte(weekday % 7);
            }
            // Date and weekday together repeat after seven centuries.
            ClockAct::Advance(seconds) => self.origin += seconds % (7 * CENTURY),
        }
    }

    /// Console reset releases CS. The battery calendar keeps running.
    pub(super) fn deselect(&mut self) {
        self.stage = RtcStage::Command;
        self.selected = false;
        self.clock = false;
        self.output = false;
        self.command = 0;
        self.bits = 0;
        self.data = [0; 7];
    }

    /// The GPIO levels this chip drives.
    pub(super) const fn drive(&self) -> u8 {
        if self.selected && self.output { SIO } else { 0 }
    }

    /// Sample new pin levels. Returns true for a Game Pak IRQ strobe.
    pub(super) fn pins(&mut self, at: GbaCut, pins: u8) -> bool {
        let clock = pins & SCK != 0;
        if pins & CS == 0 {
            self.deselect();
            self.clock = clock;
            return false;
        }
        if !self.selected {
            self.deselect();
            self.selected = true;
            self.clock = clock;
            return false;
        }
        let rising = clock && !self.clock;
        self.clock = clock;
        if !rising {
            return false;
        }
        let input = pins & SIO != 0;
        match self.stage {
            RtcStage::Command => {
                self.command = self.command << 1 | u8::from(input);
                self.bits += 1;
                if self.bits == 8 {
                    return self.execute(at);
                }
            }
            RtcStage::Write => {
                self.data[usize::from(self.bits / 8)] |= u8::from(input) << (self.bits % 8);
                self.bits += 1;
                if self.bits == payload_bytes(self.command) * 8 {
                    // Calendar writes are consumed without effect (U-2660).
                    if self.command >> 1 & 7 == 4 {
                        self.control = self.data[0] & CONTROL_WRITABLE;
                    }
                    self.stage = RtcStage::Ignore;
                }
            }
            RtcStage::Read => {
                let byte = self.data[usize::from(self.bits / 8)];
                self.output = byte >> (self.bits % 8) & 1 != 0;
                self.bits += 1;
                if self.bits == payload_bytes(self.command) * 8 {
                    self.stage = RtcStage::Float;
                }
            }
            RtcStage::Float => self.output = true,
            RtcStage::Ignore => {}
        }
        false
    }

    fn execute(&mut self, at: GbaCut) -> bool {
        // A packet sent in reverse bit order is recognized by its low nibble.
        if self.command & 0x0f == 6 {
            self.command = self.command.reverse_bits();
        }
        self.bits = 0;
        self.stage = RtcStage::Ignore;
        if self.command >> 4 != 6 {
            return false;
        }
        let register = self.command >> 1 & 7;
        let read = self.command & 1 != 0;
        match (register, read) {
            (0, false) => self.control = 0,
            (3, false) => return true,
            (2 | 4 | 6, false) => self.stage = RtcStage::Write,
            (2 | 4 | 6, true) => {
                let calendar = self.now(at).calendar_bytes();
                match register {
                    2 => self.data = calendar,
                    4 => self.data[0] = self.control,
                    _ => self.data[..3].copy_from_slice(&calendar[4..]),
                }
                self.stage = RtcStage::Read;
            }
            (_, true) => {
                self.stage = RtcStage::Float;
                self.output = true;
            }
            (_, false) => {}
        }
        false
    }
}
