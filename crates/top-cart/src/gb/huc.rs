// SPDX-License-Identifier: MPL-2.0
//! `HuC1` and `HuC3` — Hudson Soft memory bank controllers with IR transceiver, RTC and piezo speaker.
//!
//! # Used in
//!
//! Hudson Soft Game Boy and Game Boy Color cartridges:
//! - **`HuC1`** (`$FF`, `HuC1` / `HuC1A`, up to 1 MiB ROM / 32 KiB SRAM + IR):
//!   *Pokémon Card GB* (Japan, DMG), *Bomberman Quest*, *Robopon* precursors,
//!   *Nectaris GB* \[1]\[2]\[6].
//! - **`HuC3`** (`$FE`, `HuC-3`, PCBs `DMG-UEDT-01`, `DMG-UFDT-*`, `DMG-UGDU-01`,
//!   up to 2 MiB ROM / 32 KiB SRAM + CR2025 + 32.768 kHz RTC + IR + piezo tone
//!   speaker): *Pocket Family GB* / *GB2*, *Robopon Sun/Star/Moon/Comic*
//!   \[1]\[2]\[4]\[6].
//!
//! # Overview
//!
//! **`HuC1`** provides 6-bit ROM banking (64 × 16 KiB = 1 MiB), 2-bit SRAM
//! banking (4 × 8 KiB = 32 KiB), and an infrared LED/photodiode transceiver
//! multiplexed into `$A000–$BFFF`. Unlike MBC1, `HuC1` has no RAM write-disable
//! gate: `$0000–$1FFF` switches solely between RAM mode and IR mode \[1]\[2].
//!
//! **`HuC3`** expands ROM banking to 7 bits (128 × 16 KiB = 2 MiB) and embeds a
//! 4-bit microcontroller (internal program ROM undumped) with 256 nibbles of
//! internal state managing a minute-resolution real-time clock, event alarms,
//! infrared communication, and a 4-tone piezo speaker \[1]\[2]\[4].
//!
//! # Register / port map
//!
//! ## `HuC1` (`$FF`)
//!
//! ```text
//! CPU window    Dir  Name     Bits  Reset  Function
//! $0000-$1FFF   W    IR_SEL   3..0  $0     (val & $0F) == $0E selects IR mode; any other value selects RAM mode
//! $2000-$3FFF   W    ROMB     5..0  $01*   6-bit ROM bank for $4000-$7FFF (*see note 1)
//! $4000-$5FFF   W    RAMB     1..0* $0     RAM bank for $A000-$BFFF (*SameBoy stores 3 bits; 2 bits = 32 KiB)
//! $6000-$7FFF   W    -        -     -      Ignored (no MBC1 mode select)
//! $A000-$BFFF   R/W  RAM/IR   -     -      RAM mode: read/write SRAM (always enabled)
//!                                          IR mode:  W bit 0 = IR LED (1=on, 0=off); R = $C1 (light) / $C0 (dark)
//! ```
//!
//! ## `HuC3` (`$FE`)
//!
//! ```text
//! CPU window    Dir  Name     Bits  Reset  Function
//! $0000-$1FFF   W    MODE     3..0  $0     Selects $A000-$BFFF mode:
//!                                            $0 = SRAM read-only
//!                                            $A = SRAM read/write
//!                                            $B = RTC command/argument mailbox (W: [6:4]=cmd, [3:0]=arg)
//!                                            $C = RTC command/response mailbox (R: [6:4]=cmd, [3:0]=res; bit 7=1)
//!                                            $D = RTC semaphore (R: bit 0 = 1 ready / 0 busy; W: bit 0 = 0 execute)
//!                                            $E = IR transceiver (W: bit 0 = LED; R: bit 0 = sensor)
//!                                            other = unmapped (open bus / $01; see note 4)
//! $2000-$3FFF   W    ROMB     6..0  $01    7-bit ROM bank for $4000-$7FFF (0 maps bank 0)
//! $4000-$5FFF   W    RAMB     3..0  $0     SRAM bank (at least 2 bits = 32 KiB; SameBoy stores 4 bits)
//! $6000-$7FFF   W    -        -     -      Ignored (games write $01 at startup with no known effect)
//! $A000-$BFFF   R/W  PORT     -     -      SRAM or selected HuC3 I/O register (A12..A0 ignored in I/O modes)
//! ```
//!
//! ## `HuC3` RTC MCU command protocol (4-bit mailbox)
//!
//! ```text
//! Cmd (bits 6:4)  Arg (bits 3:0)  Action on semaphore commit (mode $D write with bit 0 == 0)
//! $1              ignored         Read nibble at mcu[idx] into response[3:0]; idx = (idx + 1) & $FF
//! $2              $0              Observed in Pocket Family GB2; purpose unknown (U-2060)
//! $3              nibble          Write nibble to mcu[idx]; idx = (idx + 1) & $FF
//! $4              lo              idx = (idx & $F0) | lo
//! $5              hi              idx = (idx & $0F) | (hi << 4)
//! $6              $0              Latch live clock (minutes $10-$12, days $13-$15) into $00-$06
//! $6              $1              Copy $00-$06 into live clock and shift event time to preserve delta
//! $6              $2              Status request: returns $1 in response low nibble (required to boot)
//! $6              $E              Executing twice triggers piezo tone generator (if mcu[$27] == 1)
//! ```
//!
//! ## Known `HuC3` MCU nibble locations (little-endian nibbles)
//!
//! ```text
//! Index     Nibbles  Purpose
//! $00-$06   7        Latched / staging I/O buffer for reading or writing current time
//! $10-$12   3        Live minute-of-day counter (12-bit, 0..1439, wraps at 1440)
//! $13-$15   3 (4*)   Live day counter (*SameBoy stores 16-bit days across 4 nibbles $03-$06)
//! $26       1        Tone selection (bits 1..0 -> 4 tones)
//! $27       1        Tone generator enable (1 = enabled, all 4 bits checked)
//! $58-$5A   3        Event / alarm time minutes (12-bit)
//! $5B-$5E   3..4     Event / alarm time days
//! $5F       1        Event / alarm enabled flag (bit 0 in SameBoy)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **`HuC1` RAM/IR switching and bank limits.**
//!    - Writing any byte with low nibble `$0E` to `$0000–$1FFF` switches
//!      `$A000–$BFFF` to the IR register; any other value selects always-writable
//!      SRAM (consensus (`SameBoy`, Pan Docs, mGBA) \[1]\[2]\[4]). *Divergence:*
//!      Gambatte (`cartridge.cpp:544-565`) and ares (`board/huc1.cpp:36-53`)
//!      mistakenly treat `$0000–$1FFF` as an MBC1 `$0A` RAM write-enable and
//!      `$6000–$7FFF` as a mode select \[3]\[5].
//!    - *Divergence (bank 0):* `SameBoy` (`Core/mbc.c:127`) and mGBA
//!      (`licensed.c:75`) allow bank `0` in `$4000–$7FFF` without `0 -> 1`
//!      translation, whereas ares (`board/huc1.cpp:41`) forces `0 -> 1`.
//!      `TopEmu` follows SameBoy/mGBA (`0 -> 0`) and tracks hardware check in
//!      U-2059.
//!    - In IR mode, writing bit 0 drives the cartridge IR LED (`1` = on, `0` =
//!      off); reading returns `$C1` if IR light is detected (including the
//!      cartridge's own LED loopback or peer IR input) or `$C0` otherwise
//!      \[1]\[2]. `SameBoy` models a deterministic IR receiver warmup (32,000
//!      8 MHz cycles) and ambient-adaptation decay (23,000 cycles) in
//!      `Core/timing.c:130-191` \[1].
//!
//! 2. **`HuC3` RTC execution model and reference divergences.**
//!    Real `HuC3` software executes commands via a 9-step handshake: poll `$D`
//!    until bit 0 == 1 -> write cmd+arg to `$B` -> write `$FE` (bit 0 = 0) to
//!    `$D` -> poll `$D` until bit 0 == 1 -> read result from `$C` \[2].
//!    - *Divergence:*
//!      - **`SameBoy`** (`Core/memory.c:993-1054`) executes commands immediately
//!        on writes to mode `$B` (ignoring the `$D` commit strobe), stores
//!        only scalar `minutes`, `days`, `alarm_minutes`, `alarm_days`, and
//!        `alarm_enabled` (dropping the rest of the 256-nibble MCU memory and
//!        tone generator), and handles `$6` by setting `access_flags` so mode
//!        `$C` returns `1` when `access_flags == 2` \[1].
//!      - **mGBA** (`src/gb/mbc/huc-3.c:55-156`) implements the full
//!        256-nibble MCU register array, executes commands on mode `$D` commit,
//!        sets bit 7 high on `$C` reads (matching Pan Docs disconnected `D7`),
//!        and invokes a tone/alarm callback on extended command `$6E` when
//!        `mcu[$27] == 1` \[4].
//!      - **Gambatte** (`huc3.cpp:1-189`) implements an older partial shift
//!        model and injects a hardcoded Sony remote IR pulse stream \[3].
//!      - **ares** (`board/huc3.cpp:1-77`) implements ROM/RAM banking only and
//!        returns `$01` on disabled RAM without emulating RTC, IR or speaker \[5].
//!    - **Contract:** `TopEmu` implements the **256-nibble MCU register file**
//!      with mode `$D` semaphore commit (Pan Docs + mGBA \[2]\[4]), minute-of-day
//!      rollover at 1,440 minutes (60 ticks/hour × 24 hours, driven strictly by
//!      the core scheduler time base: 60 s = 60 × 16,777,216 ticks), IR
//!      transceiver in mode `$E` (sharing the deterministic IR model with
//!      HuC1/CGB `RP`), and tone-trigger output events on extended command `$6E`
//!      (double-trigger per Pan Docs \[2]). Remaining undumped MCU details are
//!      tracked in U-2060.
//!
//! 3. **`HuC3` speaker / tone generator output.**
//!    The `HuC3` piezo speaker is a transient audio/effect output (selecting one
//!    of 4 tones via `mcu[$26] & 3` when `mcu[$27] == 1` and extended command
//!    `$6E` is triggered). Exact synthesized waveforms/frequencies are unknown
//!    (U-2060); `top-core` emits a deterministic tone event `(tone_id, trigger)`
//!    rather than wall-clock alarms.
//!
//! 4. **`HuC3` mode `$0` and invalid modes.**
//!    Mode `$0` exposes SRAM read-only (writes ignored; consensus \[1]\[2]\[3]\[4]).
//!    Mode `$A` exposes SRAM read/write. Mode `$D` reads with bit 0 == `1` when
//!    ready. Reads in unmapped modes (`$1–$9`, `$F`) return open bus per Pan
//!    Docs (`SameBoy` returns `$01`, mGBA returns `$FF`; tracked in U-2060).
//!
//! 5. **Durable representation (distinct from MBC3).**
//!    `HuC3` does **not** use the 44/48-byte MBC3 RTC footer. Its durable state
//!    comprises the battery-backed SRAM (typically 32 KiB) plus the 256-nibble
//!    MCU state (128 packed bytes, capturing live clock, event/alarm, and tone
//!    registers) and a 64-bit little-endian Unix anchor timestamp (136-byte
//!    suffix interoperable with mGBA `GBMBCHuC3SaveBuffer`, with import/export
//!    conversion for `SameBoy`'s 17-byte `GB_huc3_rtc_time_t` suffix). See
//!    `top_cart::gb` for exact layout and clock-regression rules.
//!
//! # Known unknowns
//!
//! - `U-2059` — `HuC1` ROM bank 0 mapping, exact RAM bank bit width, and IR receiver timing.
//! - `U-2060` — `HuC3` undumped 4-bit MCU protocol (command `$2`, unknown locations, semaphore busy cycles, tone waveforms, unmapped mode reads).
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at `ea667ad79a`](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/mbc.c:126-133`, `Core/memory.c:377-417,895-911,993-1054,1261-1269`,
//!    `Core/timing.c:130-191,416-425`, `Core/gb.h:76-82,427-445`, `Core/gb.c:836-868,1007-1025`.
//! 2. `GBDev` contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/HuC1.md:1-53`, `src/HuC3.md:1-166`.
//! 3. Sindre Aamås and libretro contributors, [gambatte-libretro at `c29be25df4`](https://github.com/libretro/gambatte-libretro/tree/c29be25df4e65241cb91830f138e2ef93a4cbdbd),
//!    `libgambatte/src/mem/cartridge.cpp:533-606`, `libgambatte/src/mem/huc3.cpp:1-189`.
//! 4. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc/licensed.c:57-84`, `src/gb/mbc/huc-3.c:1-212`, `include/mgba/internal/gb/mbc.h:47-50`.
//! 5. ares contributors, [ares at `f14ca4059b`](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558),
//!    `ares/gb/cartridge/board/huc1.cpp:1-85`, `ares/gb/cartridge/board/huc3.cpp:1-77`.
//! 6. MAME 0.289 software lists (`gameboy.xml`, `gbcolor.xml`, CC0-1.0), `HuC1` and `HuC3` PCB entries.

use top_state::Pod;
use top_time::GbTimebase;

use super::{ClockWrite, MapperKind};

const MINUTE: u64 = 60 * GbTimebase::TICKS_PER_SECOND;
const DAY: u64 = 1440;
const CYCLE: u64 = DAY * 65536;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Registers {
    #[id(1)]
    pub rom_bank: u8,
    #[id(2)]
    pub ram_bank: u8,
    #[id(3)]
    pub mode: u8,
    #[id(4)]
    pub ir_out: bool,
    #[id(5)]
    pub ir_in: bool,
    #[id(6)]
    pub mcu: [u8; 256],
    #[id(7)]
    index: u8,
    #[id(8)]
    mailbox: u8,
    #[id(9)]
    response: u8,
    #[id(10)]
    tone_armed: bool,
    #[id(11)]
    pub tone: Option<u8>,
    #[id(12)]
    phase: u64,
}

impl Registers {
    pub const COLD: Self = Self {
        rom_bank: 1,
        ram_bank: 0,
        mode: 0,
        ir_out: false,
        ir_in: false,
        mcu: [0; 256],
        index: 0,
        mailbox: 0,
        response: 0,
        tone_armed: false,
        tone: None,
        phase: 0,
    };

    #[must_use]
    pub fn valid(&self, mapper: MapperKind) -> bool {
        if mapper == MapperKind::Huc1 {
            return self.rom_bank < 64
                && self.ram_bank < 4
                && matches!(self.mode, 0 | 0xe)
                && *self
                    == Self {
                        rom_bank: self.rom_bank,
                        ram_bank: self.ram_bank,
                        mode: self.mode,
                        ir_out: self.ir_out,
                        ir_in: self.ir_in,
                        ..Self::COLD
                    };
        }
        self.rom_bank < 128
            && self.ram_bank < 16
            && self.mode < 16
            && self.mailbox < 128
            && self.response < 128
            && self.mcu.iter().all(|&n| n < 16)
            && self.tone.is_none_or(|tone| tone < 4)
            && self.phase < MINUTE
    }

    pub fn reset(&mut self) {
        *self = Self {
            mcu: self.mcu,
            phase: self.phase,
            ir_in: self.ir_in,
            ..Self::COLD
        };
    }

    pub fn write_rom(&mut self, mapper: MapperKind, addr: u16, value: u8) {
        let huc1 = mapper == MapperKind::Huc1;
        match addr {
            0..=0x1fff => {
                self.mode = if huc1 && value & 15 != 0xe {
                    0
                } else {
                    value & 15
                };
            }
            0x2000..=0x3fff => self.rom_bank = value & if huc1 { 63 } else { 127 },
            0x4000..=0x5fff => self.ram_bank = value & if huc1 { 3 } else { 15 },
            _ => {}
        }
    }

    #[must_use]
    pub fn read_port(&self, mapper: MapperKind) -> Option<u8> {
        match self.mode {
            0xc => Some(0x80 | self.response),
            0xd => Some(1), // U-2060: commit completes immediately.
            0xe if mapper == MapperKind::Huc1 => Some(0xc0 | u8::from(self.ir_in || self.ir_out)),
            0xe => Some(u8::from(self.ir_in)), // U-2068: upper bits.
            _ => None,
        }
    }

    pub fn write_port(&mut self, value: u8) -> ClockWrite {
        match self.mode {
            0xb => self.mailbox = value & 0x7f,
            0xd if value & 1 == 0 => return self.execute(),
            0xe => self.ir_out = value & 1 != 0,
            _ => {}
        }
        ClockWrite::Nothing
    }

    /// Whether a cell counts by itself, or only holds a copy of such cells on
    /// its way in or out.
    #[must_use]
    pub const fn counts(index: usize) -> bool {
        matches!(index, 0..=6 | 0x10..=0x16)
    }

    fn execute(&mut self) -> ClockWrite {
        let arg = self.mailbox & 15;
        let index = usize::from(self.index);
        let mut result = arg;
        let mut wrote = ClockWrite::Nothing;
        match self.mailbox >> 4 {
            1 => {
                result = self.mcu[index];
                self.index = self.index.wrapping_add(1);
            }
            3 => {
                wrote = match index {
                    0x10..=0x16 => ClockWrite::Date,
                    0..=6 => ClockWrite::Nothing,
                    _ if self.mcu[index] == arg => ClockWrite::Nothing,
                    _ => ClockWrite::Data,
                };
                self.mcu[index] = arg;
                self.index = self.index.wrapping_add(1);
            }
            4 => self.index = (self.index & 0xf0) | arg,
            5 => self.index = (self.index & 15) | (arg << 4),
            6 => (result, wrote) = self.extended(arg),
            _ => {} // U-2060: unknown commands.
        }
        self.response = (self.mailbox & 0x70) | result;
        if self.mailbox != 0x6e {
            self.tone_armed = false;
        }
        wrote
    }

    fn extended(&mut self, arg: u8) -> (u8, ClockWrite) {
        match arg {
            0 => {
                self.mcu.copy_within(0x10..0x17, 0);
                (arg, ClockWrite::Nothing)
            }
            1 => {
                let old = self.time(0x10);
                let new = self.time(0);
                let alarm = (self.time(0x58) + CYCLE + new - old) % CYCLE;
                self.mcu.copy_within(..7, 0x10);
                self.set_time(0x58, alarm);
                self.phase = 0;
                (arg, ClockWrite::Date)
            }
            2 => (1, ClockWrite::Nothing),
            0xe => {
                if self.tone_armed && self.mcu[0x27] == 1 {
                    self.tone = Some(self.mcu[0x26] & 3);
                }
                self.tone_armed = !self.tone_armed;
                (arg, ClockWrite::Nothing)
            }
            _ => (arg, ClockWrite::Nothing),
        }
    }

    fn time(&self, index: usize) -> u64 {
        let field = |start: usize, len: usize| {
            (0..len).rev().fold(0, |value, offset| {
                (value << 4) | u64::from(self.mcu[start + offset])
            })
        };
        (field(index, 3) + DAY * field(index + 3, 4)) % CYCLE
    }

    fn set_time(&mut self, index: usize, time: u64) {
        let minutes = (time % DAY).to_le_bytes();
        let days = (time / DAY).to_le_bytes();
        self.mcu[index..index + 7].copy_from_slice(&[
            minutes[0] & 15,
            minutes[0] >> 4,
            minutes[1],
            days[0] & 15,
            days[0] >> 4,
            days[1] & 15,
            days[1] >> 4,
        ]);
    }

    pub fn tick(&mut self, ticks: u64) -> bool {
        let phase = self.phase + ticks % MINUTE;
        self.phase = phase % MINUTE;
        self.advance_minutes(ticks / MINUTE + phase / MINUTE)
    }

    pub fn advance(&mut self, seconds: u64) -> bool {
        self.tick(seconds % 60 * GbTimebase::TICKS_PER_SECOND) | self.advance_minutes(seconds / 60)
    }

    fn advance_minutes(&mut self, minutes: u64) -> bool {
        if minutes == 0 {
            return false;
        }
        let old = self.time(0x10);
        let new = (old + minutes % CYCLE) % CYCLE;
        let distance = (self.time(0x58) + CYCLE - old) % CYCLE;
        let distance = if distance == 0 { CYCLE } else { distance };
        if minutes >= distance && self.mcu[0x5f] & 1 != 0 && self.mcu[0x27] == 1 {
            self.tone = Some(self.mcu[0x26] & 3);
        }
        self.set_time(0x10, new);
        new != old
    }

    pub fn import(&mut self, mcu: [u8; 256]) {
        self.mcu = mcu;
        self.phase = 0;
    }
}
