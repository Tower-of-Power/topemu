// SPDX-License-Identifier: MPL-2.0
//! Cartridge real-time clock on joybus channel 4 (commands `0x06` to `0x08`).
//!
//! # Used in
//!
//! - Nintendo 64 cartridges carrying the battery-backed real-time clock on
//!   joybus channel 4 (optionally alongside an EEPROM).
//!
//! # Overview
//!
//! The clock is addressed through its own joybus commands (`0x06` info, `0x07`
//! read block, `0x08` write block) so it can coexist with an EEPROM on channel
//! 4 without responding to command `0x00` (`doc-verified` \[1]). It exposes
//! four 8-byte blocks (index masked to its low two bits) and tracks civil time
//! in packed BCD without reading any host clock (ADR-0069).
//!
//! # Register / port map
//!
//! ```text
//! Block  Name     Layout
//! 0      control  byte 0: bit 0 = WP block 1, bit 1 = WP block 2, bits 7..2 = 0
//!                 byte 1: bit 7 = preserved flag (U-5199), bits 2..1 = stop,
//!                         bits 6..3 and bit 0 = 0
//!                 bytes 2..7: always 0
//! 1      RAM      8 arbitrary battery-backed bytes
//! 2      time     packed BCD:
//!                   [0] seconds   (0x00..=0x59)
//!                   [1] minutes   (0x00..=0x59)
//!                   [2] hours     (0x00..=0x23) | 0x80
//!                   [3] day       (0x01..=0x31)
//!                   [4] weekday   (0x00..=0x06, Sunday = 0)
//!                   [5] month     (0x01..=0x12)
//!                   [6] year      (0x00..=0x99)
//!                   [7] century   (0x00 = 1900s, 0x01 = 2000s)
//! 3      unused   reads 0, writes ignored (U-5199)
//! ```
//!
//! Status byte returned by `0x06` (third byte), `0x07` (ninth byte), and `0x08`
//! (only byte): bit 7 (`0x80`) stopped, bit 1 (`0x02`) crystal failure, bit 0
//! (`0x01`) battery failure (`doc-verified` \[1]).
//!
//! # Behaviour and quirks
//!
//! 1. **Block addressing.** Only bits 1..0 of the block byte are decoded; the
//!    upper six bits are ignored (`doc-verified` \[1]).
//! 2. **Write protection.** Block 0 byte 0 bit 0 (`0x01`) blocks writes to
//!    block 1; bit 1 (`0x02`) blocks writes to block 2 (`doc-verified` \[1]).
//! 3. **Stop bits.** If either bit 1 (`0x02`) or bit 2 (`0x04`) of block 0
//!    byte 1 is set, the clock stops counting and status bit 7 (`0x80`) is set
//!    (`doc-verified` \[1]).
//! 4. **24-hour marker.** Block 2 byte 2 (hours) carries bit 7 (`0x80`) set
//!    when formatted by the clock (`doc-verified` \[1]).
//! 5. **Date range.** Host dates and elapsed-time advances clamp to
//!    `2099-12-31 23:59:59` (century `0..=1`, ADR-0069 Q4). [`Clock::advance`]
//!    computes the new date in constant time rather than stepping once per
//!    second (ADR-0069 S5).
//! 6. **Date-write counter.** Every accepted guest write to block 2 increments
//!    [`Clock::date_writes`] so the session layer can detect guest time changes
//!    (ADR-0069 K3). [`Clock::set_date`] and [`Clock::advance`] do not
//!    increment it.
//!
//! # Known unknowns
//!
//! - U-5199: writes to block 2 while running, invalid BCD handling, write
//!   latency, control byte 1 bit 7, power-on contents, century values above 1,
//!   and block 3 / absent-clock responses.
//!
//! # References
//!
//! 1. N64brew wiki, *Joybus Protocol*,
//!    <https://n64brew.dev/wiki/Joybus_Protocol>. Read 2026-12-25.

use top_state::pod_struct;
use top_time::civil::{Civil, CivilTime};

use crate::command::{Command, clock_status, identifier};
use crate::frame::Reply;

/// Bytes in one cartridge clock block.
pub const CLOCK_BLOCK_BYTES: usize = 8;

/// Number of addressable cartridge clock blocks (index masked to 2 bits).
pub const CLOCK_BLOCKS: usize = 4;

/// Block 0 byte 0: write-protect bit for block 1 (RAM).
const WP_SRAM: u8 = 0x01;
/// Block 0 byte 0: write-protect bit for block 2 (date/time).
const WP_TIME: u8 = 0x02;
/// Writable bits in block 0 byte 0.
const CTRL0_MASK: u8 = WP_SRAM | WP_TIME;

/// Block 0 byte 1: bits that stop the clock when either is set.
const STOP_MASK: u8 = 0x06;
/// Block 0 byte 1: writable bit whose silicon function is undocumented (U-5199).
const CTRL1_UNKNOWN: u8 = 0x80;
/// Writable bits in block 0 byte 1.
const CTRL1_MASK: u8 = CTRL1_UNKNOWN | STOP_MASK;

/// Bit 7 set on the BCD hours byte in block 2.
const HOUR_FLAG: u8 = 0x80;

/// Maximum date represented with century `0..=1`: `2099-12-31 23:59:59`.
const MAX_SECONDS: u64 = 4_102_444_799;

/// `2000-01-01 00:00:00` (Saturday) in packed BCD block 2 format.
const Y2000_BCD: [u8; CLOCK_BLOCK_BYTES] = [0x00, 0x00, HOUR_FLAG, 0x01, 0x06, 0x01, 0x00, 0x01];

/// State of the Nintendo 64 cartridge real-time clock.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Clock {
    /// Block 0 bytes 0 and 1 (bytes 2..7 always read 0).
    pub control: [u8; 2],
    /// Block 1: 8 bytes of battery-backed RAM.
    pub sram: [u8; CLOCK_BLOCK_BYTES],
    /// Block 2: packed BCD date and time bytes.
    pub time: [u8; CLOCK_BLOCK_BYTES],
    /// Count of accepted guest writes to block 2 (ADR-0069 K3).
    pub date_writes: u64,
}

impl Default for Clock {
    fn default() -> Self {
        Self::blank()
    }
}

impl Clock {
    /// Power-on default at `2000-01-01 00:00:00`, running and unprotected.
    #[must_use]
    pub const fn blank() -> Self {
        Self {
            control: [0; 2],
            sram: [0; CLOCK_BLOCK_BYTES],
            time: Y2000_BCD,
            date_writes: 0,
        }
    }

    /// Whether either stop bit is set in block 0 byte 1.
    #[must_use]
    pub const fn stopped(&self) -> bool {
        self.control[1] & STOP_MASK != 0
    }

    /// The status byte returned by commands `0x06`, `0x07`, and `0x08`.
    #[must_use]
    pub const fn status(&self) -> u8 {
        if self.stopped() {
            clock_status::STOPPED
        } else {
            0
        }
    }

    /// Count of accepted guest writes to block 2 (ADR-0069 K3).
    #[must_use]
    pub const fn date_writes(&self) -> u64 {
        self.date_writes
    }

    /// Loads block 2 from a [`CivilTime`], clamping dates after
    /// `2099-12-31 23:59:59`. Does not increment [`Self::date_writes`].
    pub fn set_date(&mut self, now: CivilTime) {
        let clamped = if now.seconds() > MAX_SECONDS {
            CivilTime::new(MAX_SECONDS).unwrap_or(CivilTime::Y2000)
        } else {
            now
        };
        let date = clamped.civil();
        let since_1900 = date.year.saturating_sub(1900);
        let century = since_1900 / 100;
        let year = since_1900 % 100;
        self.time = [
            to_bcd(date.second),
            to_bcd(date.minute),
            HOUR_FLAG | to_bcd(date.hour),
            to_bcd(date.day),
            to_bcd(date.weekday),
            to_bcd(date.month),
            to_bcd(year as u8),
            to_bcd(century as u8),
        ];
    }

    /// Decodes block 2 as a [`CivilTime`], returning `None` if any BCD digit
    /// or calendar field is invalid or outside `1970..=2099`.
    #[must_use]
    pub fn date(&self) -> Option<CivilTime> {
        let second = from_bcd(self.time[0])?;
        let minute = from_bcd(self.time[1])?;
        let hour = from_bcd(self.time[2] & !HOUR_FLAG)?;
        let day = from_bcd(self.time[3])?;
        let weekday = from_bcd(self.time[4])?;
        let month = from_bcd(self.time[5])?;
        let year = u16::from(from_bcd(self.time[6])?);
        let century = u16::from(from_bcd(self.time[7])?);
        if century > 1 {
            return None;
        }
        let full_year = 1900 + century * 100 + year;
        CivilTime::from_civil(&Civil {
            year: full_year,
            month,
            day,
            weekday,
            hour,
            minute,
            second,
        })
    }

    /// Advances the calendar by `seconds` in constant time when running
    /// (ADR-0069 S5). Does nothing while stopped, when `seconds == 0`, or if
    /// block 2 does not decode to a valid date. Does not increment
    /// [`Self::date_writes`].
    pub fn advance(&mut self, seconds: u64) {
        if self.stopped() || seconds == 0 {
            return;
        }
        let Some(current) = self.date() else {
            return;
        };
        let next = current.seconds().saturating_add(seconds).min(MAX_SECONDS);
        if let Some(time) = CivilTime::new(next) {
            self.set_date(time);
        }
    }

    /// Advances the calendar by one second if running.
    pub fn tick_second(&mut self) {
        self.advance(1);
    }

    /// Answers a joybus command: writes the reply to `reply` and returns its
    /// length, or `None` for any command other than `0x06`, `0x07`, or `0x08`
    /// (or a wrong transfer length).
    pub fn answer(&mut self, sent: &[u8], reply: &mut Reply) -> Option<usize> {
        let command = Command::decode(*sent.first()?)?;
        if sent.len() != command.sent() {
            return None;
        }
        match command {
            Command::ClockInfo => {
                let [high, low] = identifier::CLOCK.to_be_bytes();
                reply[..3].copy_from_slice(&[high, low, self.status()]);
            }
            Command::ReadClock => {
                let block = self.read_block(sent[1]);
                reply[..CLOCK_BLOCK_BYTES].copy_from_slice(&block);
                reply[CLOCK_BLOCK_BYTES] = self.status();
            }
            Command::WriteClock => {
                let mut data = [0u8; CLOCK_BLOCK_BYTES];
                data.copy_from_slice(&sent[2..2 + CLOCK_BLOCK_BYTES]);
                self.write_block(sent[1], data);
                reply[0] = self.status();
            }
            Command::Info
            | Command::Reset
            | Command::ControllerState
            | Command::ReadPak
            | Command::WritePak
            | Command::ReadEeprom
            | Command::WriteEeprom
            | Command::ReadKeyboard => return None,
        }
        Some(command.received())
    }

    /// Reads one of the four blocks, ignoring the upper six bits of `index`.
    #[must_use]
    pub const fn read_block(&self, index: u8) -> [u8; CLOCK_BLOCK_BYTES] {
        match index & 0x03 {
            0 => [self.control[0], self.control[1], 0, 0, 0, 0, 0, 0],
            1 => self.sram,
            2 => self.time,
            _ => [0; CLOCK_BLOCK_BYTES],
        }
    }

    /// Writes one of the four blocks, ignoring the upper six bits of `index`
    /// and enforcing the write-protect bits in block 0 byte 0.
    pub fn write_block(&mut self, index: u8, data: [u8; CLOCK_BLOCK_BYTES]) {
        match index & 0x03 {
            0 => {
                self.control[0] = data[0] & CTRL0_MASK;
                self.control[1] = data[1] & CTRL1_MASK;
            }
            1 => {
                if self.control[0] & WP_SRAM == 0 {
                    self.sram = data;
                }
            }
            2 => {
                if self.control[0] & WP_TIME == 0 {
                    self.time = data;
                    self.date_writes = self.date_writes.saturating_add(1);
                }
            }
            _ => {}
        }
    }
}

const fn to_bcd(value: u8) -> u8 {
    ((value / 10) << 4) | (value % 10)
}

const fn from_bcd(byte: u8) -> Option<u8> {
    let high = byte >> 4;
    let low = byte & 0x0f;
    if high > 9 || low > 9 {
        None
    } else {
        Some(high * 10 + low)
    }
}

pod_struct!(Clock {
    1 => control: [u8; 2],
    2 => sram: [u8; CLOCK_BLOCK_BYTES],
    3 => time: [u8; CLOCK_BLOCK_BYTES],
    4 => date_writes: u64,
});
