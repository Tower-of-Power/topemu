// SPDX-License-Identifier: MPL-2.0
//! Bandai TAMA5 — Game Boy bus interface for TAMA6 (`TMP47C243M` 4-bit MCU) and Toshiba `TC8521AM` RTC.
//!
//! # Used in
//!
//! Exclusively in *Game de Hakken!! Tamagotchi Osutchi to Mesutchi* (Japan,
//! cartridge type `$FD`, PCB `BANDAI 020309E4-01-1`: `U1 TAMA7` 512 KiB Mask
//! ROM, `U2 TAMA5` cartridge bus interface, `U3 TAMA6` Toshiba `TMP47C243M`
//! 4-bit MCU with undumped 2048 × 8-bit internal program ROM, `U4 TC8521AM`
//! 4-bit BCD RTC, `U5 M62021P` battery controller) \[2]\[3]\[4].
//!
//! # Overview
//!
//! Unlike standard MBCs that decode writes to `$0000–$7FFF`, TAMA5 performs
//! **all** banking, internal RAM access, and RTC communication through a
//! 2-byte index/data register pair at `$A000–$BFFF` (decoded solely by `A0`)
//! \[2]\[3]. Because the `TMP47C243M` internal program ROM is undumped, all
//! emulators use high-level emulation (HLE) of the TAMA6 command protocol.
//! `SameBoy` (`Core/mbc.c:36`) and Gambatte do not implement TAMA5; mGBA
//! (`src/gb/mbc/tama5.c`) and ares (`ares/gb/cartridge/board/tama.cpp`) are
//! the primary references \[1]\[2]\[3].
//!
//! # Register / port map
//!
//! ```text
//! CPU window           Dir  Name     Bits  Reset  Function
//! $0000-$3FFF          R    ROM0     7..0  -      Fixed 16 KiB ROM bank 0
//! $4000-$7FFF          R    ROM1     7..0  -      Switchable 16 KiB ROM bank (5-bit, 0..31 = 512 KiB)
//! $A000-$BFFF (A0=1)   W    INDEX    3..0  $0     Selects 4-bit TAMA5 register ($00-$0D); reads return $FF
//! $A000-$BFFF (A0=0)   R/W  DATA     3..0  -      Reads/writes 4-bit value of selected reg (R high nibble = $F)
//! ```
//!
//! ## TAMA5 4-bit register bank (selected via `$A001`)
//!
//! ```text
//! Reg  Dir  Name        Bits  Function
//! $00  W    BANK_LO     3..0  ROM bank bits 3..0
//! $01  W    BANK_HI     0*    ROM bank bit 4 (*mGBA accepts bits 3..0; 512 KiB ROM uses 5 bits)
//! $04  W    WRITE_LO    3..0  Command / RAM / RTC write payload low nibble (bits 3..0)
//! $05  W    WRITE_HI    3..0  Command / RAM / RTC write payload high nibble (bits 7..4)
//! $06  W    ADDR_HI     3..0  Bits 3..1 = command mode (0..7); bit 0 = address bit 4
//! $07  W    ADDR_LO     3..0  Address bits 3..0; writing $07 EXECUTES the command in mode/addr/data
//! $0A  R    ACTIVE/RDY  3..0  Status: returns $F1 when TAMA6 is ready ($F0 | ready)
//! $0C  R    READ_LO     3..0  Command / RAM / RTC read result low nibble ($F0 | lo)
//! $0D  R    READ_HI     3..0  Command / RAM / RTC read result high nibble ($F0 | hi)
//! ```
//!
//! ## TAMA6 command modes (`$06` bits `3..1`, committed on write to `$07`)
//!
//! ```text
//! Mode  Address (5-bit)  Payload ($05:$04)  Operation
//! $0    $00-$1F          byte               Write 1 byte to 32-byte TAMA6 internal save RAM
//! $1    $00-$1F          -                  Read 1 byte from 32-byte TAMA6 internal save RAM -> $0C/$0D
//! $2    $00              -                  Disable RTC timer (clears TC8521AM timer-enable bit 3)
//! $2    $01              -                  Enable RTC timer (resets seconds to 0, sets timer-enable bit 3)
//! $2    $04              BCD min            Write RTC minutes (BCD $00-$59)
//! $2    $05              BCD hour           Write RTC hours (BCD; 12h or 24h per page 1 reg $0A)
//! $2    $06              -                  Read RTC minutes (mGBA) / reset RTC readout cursor (ares)
//! $2    $07              -                  Read RTC hours (mGBA)
//! $2    $10 / $11        -                  Disable / enable RTC alarm (page control bit 2)
//! $4    $00/$02/$04/$06  hi=val, lo=reg     Write 4-bit nibble `hi` to TC8521AM page 0/1/2/3 register `lo` ($0-$C)
//! $4    $01/$03/$05/$07  lo=reg             Read 4-bit nibble from TC8521AM page 0/1/2/3 register `lo` ($0-$D) -> $0C
//! ```
//!
//! ## Toshiba `TC8521AM` RTC page layout (4 pages × 16 × 4-bit nibbles)
//!
//! ```text
//! Reg  Page 0 (Timer, BCD)     Mask  Page 1 (Alarm / Config)   Mask  Pages 2 & 3
//! $0   Seconds ones (0-9)      $F    -                         $0    Free RAM nibbles (4-bit each)
//! $1   Seconds tens (0-5)      $7    -                         $0    Free RAM nibbles
//! $2   Minutes ones (0-9)      $F    Alarm min ones            $F    Free RAM nibbles
//! $3   Minutes tens (0-5)      $7    Alarm min tens            $7    Free RAM nibbles
//! $4   Hours ones (0-9)        $F    Alarm hour ones           $F    Free RAM nibbles
//! $5   Hours tens (0-2 / AM/PM)$3    Alarm hour tens           $3    Free RAM nibbles
//! $6   Day of week (0-6)       $7    Alarm weekday             $7    Free RAM nibbles
//! $7   Day ones (0-9)          $F    Alarm day ones            $F    Free RAM nibbles
//! $8   Day tens (0-3)          $3    Alarm day tens            $3    Free RAM nibbles
//! $9   Month ones (0-9)        $F    -                         $0    Free RAM nibbles
//! $A   Month tens (0-1)        $1    12/24-hour mode (bit 0)   $1    Free RAM nibbles
//! $B   Year ones (0-9)         $F    Leap year counter (0..3)  $3    Free RAM nibbles
//! $C   Year tens (0-9)         $F    -                         $0    Free RAM nibbles
//! $D   Mode/Page control       $F    Bit 3=Timer En, Bit 2=Alarm En, Bits 1..0=Page ID (0..3)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **ROM banking via `$A000/$A001` (not `$0000–$7FFF`).**
//!    Writing `$00` or `$01` to `$A001` selects the low or high ROM bank
//!    register, and writing `$A000` updates the active 16 KiB bank at
//!    `$4000–$7FFF` (`bank_lo | (bank_hi << 4)`). Bank `0` maps bank `0` (no
//!    `0 -> 1` translation); writes to `$0000–$7FFF` have no effect
//!    (consensus (mGBA, ares) \[2]\[3]).
//!
//! 2. **4-bit command handshaking and ready flag (`$0A`).**
//!    Before issuing commands, the ROM polls register `$0A` until bit 0 reads
//!    `1` (`$F1`). In mGBA (`tama5.c:308`), reading `$0A` always returns `$F1`;
//!    in ares (`tama.cpp:228-231`), `$0A` returns `$F0` until `$0A` has been
//!    selected at least once on `$A001`, after which `ready = true`. Because
//!    the game selects `$0A` immediately before polling `$A000`, both behave
//!    identically in practice; exact physical TAMA6 busy latency is tracked in
//!    U-2061.
//!
//! 3. **BCD calendar RTC (`TC8521AM`) and known reference bugs.**
//!    The `TC8521AM` is a full BCD calendar clock tracking seconds, minutes,
//!    hours (12-hour with AM/PM in bit 1 of tens digit when `page1[$A].0 == 0`,
//!    or 24-hour when `page1[$A].0 == 1`), day of week (`0..6`), day of month
//!    (`1..28/29/30/31` with 4-year leap cycle `leap_year == 0` -> Feb 29),
//!    month (`1..12`), and 2-digit year (`00..99`) \[2]\[3].
//!    - *Reference bugs to avoid:*
//!      - mGBA (`src/gb/mbc/tama5.c:340-352`) has a copy-paste bug where mode
//!        `$4` reads of pages 1, 2, and 3 (`addr_lo == 3, 5, 7`) erroneously
//!        return `rtcTimerPage[reg]` instead of `rtcAlarmPage`, `rtcFreePage0`,
//!        and `rtcFreePage1` \[2]! `TopEmu` must return the addressed page.
//!      - ares (`ares/gb/cartridge/board/tama.cpp:280`) has a bug where
//!        `tickMinute()` calls `tickDay()` instead of `tickHour()`, and
//!        `days[6]` (July) is `30` instead of `31` (`tama.cpp:299`) \[3]!
//!        `TopEmu` must use the standard calendar table `[31, 28/29, 31, 30, 31,
//!        30, 31, 31, 30, 31, 30, 31]` and advance `second -> minute -> hour
//!        -> day -> month -> year`.
//!    - Inside `top-core`, the RTC ticks strictly from the 2^24 Hz core
//!      scheduler (1 second = 16,777,216 ticks) when timer-enable (`bit 3`) is
//!      set.
//!
//! 4. **Durable storage (32-byte RAM + TC8521AM pages, distinct from MBC3).**
//!    The board has no external SRAM chip (`dataarea name="nvram"` is absent
//!    in MAME's PCB inventory); durable game state lives in the **32 bytes**
//!    of TAMA6 internal battery-backed RAM (modes `0`/`1`, addresses `$00–$1F`)
//!    plus the **4 × 16-nibble (32 packed bytes) `TC8521AM` RTC pages**
//!    (including free-RAM pages 2 and 3, timer enable, 12/24h mode, and leap
//!    year) and a 64-bit little-endian anchor timestamp (total 32 + 40 = 72
//!    bytes, compatible with mGBA `GBMBCTAMA5SaveBuffer`; never uses 44/48-byte
//!    MBC3 footers). See `top_cart::gb`.
//!
//! # Known unknowns
//!
//! - `U-2061` — Undumped TAMA6 `TMP47C243M` 2 KiB internal ROM: complete mode `$2` command set, busy latency, and cartridge buzzer/alarm output.
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at `ea667ad79a`](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/mbc.c:36` (confirms TAMA5 is unsupported in `SameBoy`).
//! 2. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc.c:419-426`, `src/gb/mbc/tama5.c:1-433`, `include/mgba/internal/gb/mbc.h:52-58`.
//! 3. ares contributors, [ares at `f14ca4059b`](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558),
//!    `ares/gb/cartridge/board/tama.cpp:1-348`.
//! 4. MAME 0.289 software list (`gameboy.xml`, CC0-1.0), `tamaosu` (`BANDAI 020309E4-01-1` IC inventory).

use top_state::{MemBlock, Pod};
use top_time::{GbTimebase, civil::Civil};

use super::ClockWrite;

const SECOND: u64 = GbTimebase::TICKS_PER_SECOND;
const TIMER_MASKS: [u8; 13] = [15, 7, 15, 7, 15, 3, 7, 15, 3, 15, 1, 15, 15];
const ALARM_MASKS: [u8; 13] = [0, 0, 15, 7, 15, 3, 7, 15, 3, 0, 1, 3, 0];
const MONTHS: [u64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Registers {
    #[id(1)]
    index: u8,
    #[id(2)]
    pub rom_bank: u8,
    #[id(3)]
    payload: u8,
    #[id(4)]
    command: u8,
    #[id(5)]
    response: u8,
    #[id(6)]
    ready: bool,
    #[id(7)]
    pub clock: Clock,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Clock {
    #[id(1)]
    pub pages: [u8; 64],
    #[id(2)]
    phase: u64,
}

impl Clock {
    #[must_use]
    pub const fn cold() -> Self {
        let mut pages = [0; 64];
        pages[7] = 1;
        pages[9] = 1;
        pages[0x1a] = 1;
        Self { pages, phase: 0 }
    }
}

impl Registers {
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            index: 0,
            rom_bank: 0,
            payload: 0,
            command: 0,
            response: 0,
            ready: false,
            clock: Clock::cold(),
        }
    }

    #[must_use]
    pub fn valid(&self) -> bool {
        self.index < 16
            && self.rom_bank < 32
            && self.command < 16
            && self.clock.phase < SECOND
            && self
                .clock
                .pages
                .iter()
                .enumerate()
                .all(|(index, &value)| value & !page_mask(index) == 0)
    }

    #[must_use]
    pub const fn read(self, addr: u16) -> u8 {
        if addr & 1 != 0 {
            return 0xff;
        }
        match self.index {
            0xa => {
                if self.ready {
                    0xf1
                } else {
                    0xf0
                }
            }
            0xc => 0xf0 | (self.response & 15),
            0xd => 0xf0 | (self.response >> 4),
            _ => 0xff,
        }
    }

    pub fn write(&mut self, ram: &mut MemBlock, addr: u16, value: u8) -> ClockWrite {
        let value = value & 15;
        if addr & 1 != 0 {
            self.index = value;
            self.ready |= value == 0xa;
            return ClockWrite::Nothing;
        }
        match self.index {
            0 => self.rom_bank = (self.rom_bank & 16) | value,
            1 => self.rom_bank = (self.rom_bank & 15) | ((value & 1) << 4),
            4 => self.payload = (self.payload & 0xf0) | value,
            5 => self.payload = (self.payload & 15) | (value << 4),
            6 => self.command = value,
            7 => return self.execute(usize::from(((self.command & 1) << 4) | value), ram),
            _ => {}
        }
        ClockWrite::Nothing
    }

    fn execute(&mut self, addr: usize, ram: &mut MemBlock) -> ClockWrite {
        match self.command >> 1 {
            0 if ram.get(addr) != Some(self.payload) && ram.set(addr, self.payload) => {
                return ClockWrite::Data;
            }
            1 => self.response = ram.get(addr).unwrap_or(0xff),
            2 => return self.clock.control(addr, self.payload, &mut self.response),
            4 if addr < 8 => {
                let reg = usize::from(self.payload & 15);
                let index = (addr / 2) * 16 + reg;
                if addr & 1 != 0 && reg <= 13 {
                    self.response = self.clock.pages[if reg == 13 { 13 } else { index }];
                } else if addr & 1 == 0 && reg <= 12 {
                    return self.clock.write(index, self.payload >> 4);
                }
            }
            _ => {} // U-2061: other MCU commands are undumped.
        }
        ClockWrite::Nothing
    }
}

fn page_mask(index: usize) -> u8 {
    match (index / 16, index % 16) {
        (0, reg @ 0..=12) => TIMER_MASKS[reg],
        (1, reg @ 0..=12) => ALARM_MASKS[reg],
        _ => 15,
    }
}

impl Clock {
    /// Whether a cell counts by itself: the date and the leap year counter.
    #[must_use]
    pub const fn counts(index: usize) -> bool {
        matches!(index, 0..=12 | 0x1b)
    }

    /// Set the date. The clock keeps its 12 or 24 hours, its alarm and its
    /// memory, and it runs or stands still as before. The year has two digits.
    pub fn set_date(&mut self, date: &Civil) {
        self.write_decimal(0, date.second.into());
        self.write_decimal(2, date.minute.into());
        self.set_hour(date.hour.into());
        self.pages[6] = date.weekday;
        self.write_decimal(7, date.day.into());
        self.write_decimal(9, date.month.into());
        self.write_decimal(11, u64::from(date.year % 100));
        self.pages[0x1b] = (date.year % 4).to_le_bytes()[0];
        self.phase = 0;
    }

    fn write(&mut self, index: usize, value: u8) -> ClockWrite {
        let hour = self.hour();
        let value = value & page_mask(index);
        let changed = self.pages[index] != value;
        self.pages[index] = value;
        // The hour cells read differently after a change of 12 or 24 hours.
        if Self::counts(index) || self.hour() != hour {
            ClockWrite::Date
        } else if changed {
            ClockWrite::Data
        } else {
            ClockWrite::Nothing
        }
    }

    fn control(&mut self, addr: usize, payload: u8, reply: &mut u8) -> ClockWrite {
        let prior = self.pages;
        match addr {
            0 => self.pages[13] &= !8,
            1 => {
                self.phase = 0;
                self.pages[..2].fill(0);
                self.pages[13] |= 8;
            }
            4 => self.write_bcd(2, payload),
            5 => self.write_bcd(4, payload),
            6 => *reply = self.read_bcd(2),
            7 => *reply = self.read_bcd(4),
            0x10 => self.pages[13] &= !4,
            0x11 => self.pages[13] |= 4,
            _ => {}
        }
        if matches!(addr, 1 | 4 | 5) {
            ClockWrite::Date
        } else if self.pages == prior {
            ClockWrite::Nothing
        } else {
            ClockWrite::Data
        }
    }

    fn read_bcd(&self, index: usize) -> u8 {
        self.pages[index] | (self.pages[index + 1] << 4)
    }

    fn write_bcd(&mut self, index: usize, value: u8) {
        self.write(index, value & 15);
        self.write(index + 1, value >> 4);
    }

    fn decimal(&self, index: usize) -> u64 {
        u64::from(self.pages[index]) + u64::from(self.pages[index + 1]) * 10
    }

    fn write_decimal(&mut self, index: usize, value: u64) {
        self.pages[index] = (value % 10).to_le_bytes()[0];
        self.pages[index + 1] = (value / 10).to_le_bytes()[0];
    }

    fn hour(&self) -> u64 {
        if self.pages[0x1a] & 1 != 0 {
            self.decimal(4).min(23)
        } else {
            (u64::from(self.pages[4]) + 10 * u64::from(self.pages[5] & 1)) % 12
                + 12 * u64::from(self.pages[5] >> 1)
        }
    }

    fn set_hour(&mut self, hour: u64) {
        if self.pages[0x1a] & 1 != 0 {
            self.write_decimal(4, hour);
        } else {
            self.write_decimal(4, (hour + 11) % 12 + 1);
            self.pages[5] |= ((hour / 12) << 1).to_le_bytes()[0];
        }
    }

    pub fn tick(&mut self, ticks: u64) -> bool {
        if self.pages[13] & 8 == 0 {
            return false;
        }
        let phase = self.phase + ticks % SECOND;
        self.phase = phase % SECOND;
        self.advance(ticks / SECOND + phase / SECOND)
    }

    pub fn advance(&mut self, seconds: u64) -> bool {
        if self.pages[13] & 8 == 0 || seconds == 0 {
            return false;
        }
        let old = self.pages;
        let time = self.decimal(0).min(59) + self.decimal(2).min(59) * 60 + self.hour() * 3600;
        let time = time + seconds % 86400;
        self.write_decimal(0, time % 60);
        self.write_decimal(2, (time / 60) % 60);
        self.set_hour((time / 3600) % 24);
        let days = seconds / 86400 + time / 86400;
        if days != 0 {
            self.advance_days(days);
        }
        self.pages != old
    }

    fn advance_days(&mut self, days: u64) {
        self.pages[6] = ((u64::from(self.pages[6]) + days) % 7).to_le_bytes()[0];
        let mut month = usize::try_from(self.decimal(9).clamp(1, 12) - 1).unwrap_or(0);
        let mut year = self.decimal(11) % 100;
        let mut leap = self.pages[0x1b];
        let mut day = self.decimal(7).clamp(1, month_len(month, leap)) - 1;
        // A four-year cycle returns to the same month, day and leap counter.
        year = (year + (days / 1461 % 25) * 4) % 100;
        day += days % 1461;
        while day >= month_len(month, leap) {
            day -= month_len(month, leap);
            month += 1;
            if month == 12 {
                month = 0;
                year = (year + 1) % 100;
                leap = (leap + 1) & 3;
            }
        }
        self.write_decimal(7, day + 1);
        self.write_decimal(9, u64::try_from(month).unwrap_or(0) + 1);
        self.write_decimal(11, year);
        self.pages[0x1b] = leap;
    }

    pub fn import(&mut self, mut pages: [u8; 64]) {
        for (index, value) in pages.iter_mut().enumerate() {
            *value &= page_mask(index);
        }
        *self = Self { pages, phase: 0 };
    }
}

fn month_len(month: usize, leap: u8) -> u64 {
    MONTHS[month] + u64::from(month == 1 && leap == 0)
}
