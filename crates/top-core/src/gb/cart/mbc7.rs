// SPDX-License-Identifier: MPL-2.0
//! MBC7 — Nintendo memory bank controller with ADXL202E 2-axis accelerometer and 93LC56/93LC66 Microwire EEPROM.
//!
//! # Used in
//!
//! Game Boy Color tilt-sensing cartridges (cartridge type `$22`, `$0149 = $00`):
//! - *Kirby Tilt 'n' Tumble* (USA) / *Korokoro Kirby* (Japan) — PCB `DMG-A40-01`
//!   with 1 MiB ROM, Analog Devices `ADXL202E`, and 256-byte (`93LC56`, 128 × 16-bit)
//!   EEPROM \[1]\[2]\[4]\[5].
//! - *Command Master* (Japan) — PCB `DMG-A47-01` with 2 MiB ROM, `ADXL202E`,
//!   and 512-byte (`93LC66`, 256 × 16-bit) EEPROM \[4]\[5].
//!
//! Despite header `$22` historically naming "RUMBLE", no licensed MBC7 board
//! includes a rumble motor \[2]\[5].
//!
//! # Overview
//!
//! MBC7 exposes standard 16 KiB ROM banking at `$4000–$7FFF` (up to 128 banks /
//! 2 MiB) and replaces directly mapped external SRAM at `$A000–$AFFF` with a
//! dual-gated register block controlling an `ADXL202E` 2-axis accelerometer
//! and a bit-banged 4-wire Microwire serial EEPROM (`93LC56` or `93LC66` wired
//! in 16-bit `ORG=1` mode) \[1]\[2]\[3]\[4].
//!
//! # Register / port map
//!
//! ```text
//! CPU window    Dir  Name        Bits  Reset  Function
//! $0000-$1FFF   W    RAM_EN1     7..0  $00    Primary gate: $0A enables, any other value disables
//! $2000-$3FFF   W    ROMB        7..0  $01    ROM bank for $4000-$7FFF (see note 1)
//! $4000-$5FFF   W    RAM_EN2     7..0  $00    Secondary gate: $40 enables, any other value disables
//! $6000-$7FFF   W    -           -     -      Ignored
//! $A000-$AFFF   R/W  REGS        -     -      Decoded by addr[7:4] (bits 11..8 and 3..0 ignored); gated by EN1 & EN2
//! $B000-$BFFF   R/W  Unused      -     -      Reads return $FF; writes ignored
//! ```
//!
//! ## Register block (`$A000–$AFFF`, selected by `(addr >> 4) & $0F`)
//!
//! ```text
//! Nibble  Dir  Name        Reset   Function
//! $0      W    ACCEL_CLR   -       Write $55 to erase/arm latch (resets X/Y latch to $8000)
//! $1      W    ACCEL_LAT   -       Write $AA while armed to sample & latch X/Y accelerometer values
//! $2      R    ACCEL_XL    $00     Latched X low byte  (initial $8000; center $81D0; lower=right, higher=left)
//! $3      R    ACCEL_XH    $80     Latched X high byte
//! $4      R    ACCEL_YL    $00     Latched Y low byte  (initial $8000; center $81D0; lower=bottom, higher=top)
//! $5      R    ACCEL_YH    $80     Latched Y high byte
//! $6      R    ACCEL_Z?    $00     Always reads $00
//! $7      R    UNUSED      $FF     Always reads $FF
//! $8      R/W  EEPROM      $01     Bit 7=CS (R/W), Bit 6=CLK (R/W), Bit 1=DI (R/W), Bit 0=DO (R only)
//! $9-$F   R    UNUSED      $FF     Always reads $FF; writes ignored
//! ```
//!
//! ## 93LC56 / 93LC66 Microwire command table (16-bit `ORG=1` mode)
//!
//! Commands are shifted MSB-first into `DI` on rising edges of `CLK` while
//! `CS == 1`, preceded by a start bit `1` (10 command+address bits after start
//! bit on 93LC56/93LC66: 2-bit opcode + 8-bit address/sub-opcode; on 93LC56
//! `A7` is don't-care, on 93LC66 `A7..A0` addresses all 256 words) \[1]\[2]\[4]:
//!
//! ```text
//! Start + 10-bit frame   Mnemonic  Action
//! 1  10  A7 A6..A0       READ      Shift out 16-bit word at A[7:0] (A[6:0] on 93LC56) MSB-first on DO
//! 1  00  11 xxxxxx       EWEN      Enable erase/write operations (disabled at power-on)
//! 1  00  00 xxxxxx       EWDS      Disable erase/write operations
//! 1  01  A7 A6..A0       WRITE     Shift in 16 data bits MSB-first; write word if EWEN active
//! 1  11  A7 A6..A0       ERASE     Fill word at address with $FFFF if EWEN active
//! 1  00  10 xxxxxx       ERAL      Fill entire EEPROM with $FFFF if EWEN active
//! 1  00  01 xxxxxx       WRAL      Shift in 16 data bits MSB-first; fill entire EEPROM if EWEN active
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **Dual RAM gate and ROM banking.**
//!    Both `RAM_EN1` (`$0000–$1FFF == $0A`) and `RAM_EN2` (`$4000–$5FFF == $40`)
//!    must be active to read or write `$A000–$AFFF`; otherwise reads return
//!    `$FF` and writes are ignored (consensus \[1]\[2]\[3]\[4]).
//!    - *Divergence (gates):* SameBoy (`Core/memory.c:882-887`) and mGBA
//!      (`mbc/mbc.c:340-366`) check full byte `value == $0A` for `RAM_EN1`;
//!      ares checks `(value & $0F) == $0A` and clears `RAM_EN2` whenever
//!      `RAM_EN1` is cleared \[4]. TopEmu follows SameBoy (`value == $0A` and
//!      independent `EN1`/`EN2` flags).
//!    - *Divergence (ROM bank 0):* SameBoy (`Core/mbc.c:102-104`) and mGBA
//!      (`mbc/mbc.c:352`) allow bank `0` directly (`0 -> 0`), whereas ares
//!      (`board/mbc7.cpp:62`) translates `0 -> 1`; Pan Docs notes bank `0`
//!      needs hardware confirmation (U-2057). TopEmu follows SameBoy (`0 -> 0`).
//!
//! 2. **Accelerometer latch protocol and host tilt input contract.**
//!    - Writing `$55` to `$Ax0x` arms the latch (`latch_ready = true`) and
//!      resets `x_latch` and `y_latch` to `$8000` (SameBoy `Core/memory.c:1129-1135`,
//!      Pan Docs `MBC7.md:32-37`). Writing `$AA` to `$Ax1x` while armed latches
//!      the current X/Y acceleration and disarms the latch (`latch_ready = false`);
//!      subsequent `$AA` writes without an intervening `$55` leave the latched
//!      values unchanged (consensus \[1]\[2]\[3]).
//!      *Divergence:* ares resets X/Y to `$81D0` on `$55` instead of `$8000`
//!      \[4]; SameBoy (`Core/memory.c:1138`) checks `value == $AA` without
//!      gating on `latch_ready` (still setting `latch_ready = false`). TopEmu
//!      enforces the hardware armed-only `$55 -> $AA` sequence with `$8000`
//!      reset.
//!    - **Host tilt input contract (deterministic):** The host session supplies
//!      signed normalized acceleration `(tilt_x, tilt_y)` in units of standard
//!      gravity (`g`, deterministic fixed-point or bounded `f32` clamped to
//!      `[-4.0, +4.0]`):
//!      - `tilt_x = 0.0, tilt_y = 0.0` (flat) latches `$81D0` on both axes.
//!      - `+1.0 g` shifts the reading by `+$70` (`112` counts):
//!        `latch = clamp(0x81D0 + round(0x70 * tilt), 0x0000, 0xFFFF)`
//!        (SameBoy `Core/memory.c:1140-1141`, Pan Docs `MBC7.md:27-30,47-53`).
//!      - Sign convention: lower X = tilt right, higher X = tilt left (`+tilt_x`
//!        = left); lower Y = tilt bottom/down, higher Y = tilt top/up (`+tilt_y`
//!        = up) \[2].
//!    - **1.2 ms `PHI` sampling constraint:** Real ADXL202E hardware relies on
//!      the cartridge `PHI` clock for ~1.2 ms after latching; entering `HALT`
//!      too soon stops `PHI` and injects noise \[2]. Core emulation latches
//!      cleanly on `$AA` and tracks physical `PHI`-stop noise in U-2057.
//!
//! 3. **93LC56 / 93LC66 Microwire EEPROM protocol.**
//!    - Writing `$Ax8x` updates `CS` (bit 7), `CLK` (bit 6), and `DI` (bit 1);
//!      bit 0 (`DO`) is read-only. Lowering `CS` (`1 -> 0`) resets the command
//!      shift register to idle; rising `CLK` (`0 -> 1`) while `CS == 1` shifts
//!      one bit in on `DI` and advances `DO` \[1]\[2]\[3]\[4].
//!    - After a valid `WRITE`, `ERASE`, `ERAL` or `WRAL` (only when `EWEN` is
//!      active), `DO` reports busy (`0`) for a settling period before returning
//!      RDY (`1`) on subsequent clocks/polls (SameBoy `Core/memory.c:1187-1231`
//!      uses shift-out `0` bits in `read_bits` to model settling; ares clocks
//!      `M93LCx6` at ~1 kHz) \[1]\[4].
//!    - **Capacity selection:** `93LC56` (256 bytes, 7-bit word address
//!      `cmd & $7F`, *Kirby Tilt 'n' Tumble* / *Korokoro Kirby*) vs `93LC66`
//!      (512 bytes, 8-bit word address `cmd & $FF`, *Command Master*). The
//!      header does not encode EEPROM capacity; `top_cart::gb` selects `256`
//!      vs `512` bytes from the fact table (or header title fallback `CMASTER`
//!      + `KCEJ`, defaulting to 256 bytes) \[4]\[5].
//!    - *Note on SameBoy `WRAL` bugs:* SameBoy (`Core/memory.c:1221,1228`)
//!      loops `0..0x7F` (missing word 127) and clears `eeprom_command` before
//!      testing `eeprom_command & 0x100` for settling time \[1]. TopEmu fills
//!      all `word_count` words (`128` or `256`) on `WRAL` and `ERAL`.
//!    - *Divergence (`$Ax8x` unused bits 5..2):* SameBoy (`Core/memory.c:366-367`)
//!      reads bits `5..2` as `0`; ares (`board/mbc7.cpp:150-153`) reads them
//!      as `1`; mGBA echoes written bits. TopEmu follows SameBoy (`0`) and
//!      tracks hardware verification in U-2057.
//!
//! 4. **EEPROM durability and `.sav` byte order.**
//!    EEPROM contents are durable (non-volatile, initialized to `$FF` when
//!    blank; `EWEN` write-enable latch is volatile and resets to disabled on
//!    power-on). **Endianness divergence:** SameBoy stores 16-bit EEPROM words
//!    little-endian (`LE16`, `Core/memory.c:1166,1214`), whereas mGBA stores
//!    them big-endian (`BE16`, `mbc/mbc.c:526-527,540-541`). See `top_cart::gb`
//!    for canonical storage and `.sav` import/export byte-order handling
//!    (U-2057).
//!
//! # Known unknowns
//!
//! - `U-2057` — MBC7 ROM bank 0 mapping, `$Ax8x` unused bits `5..2`, 1.2 ms `PHI`-halt noise, and `.sav` word endianness.
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at `ea667ad79a`](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/mbc.c:102-104,193-195,269-274`, `Core/memory.c:356-370,881-887,1124-1237`.
//! 2. GBDev contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/MBC7.md:1-145` (citing endrift GBDev thread #448 and Microchip 93LC56 datasheet).
//! 3. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc.c:404-408`, `src/gb/mbc/mbc.c:339-562`.
//! 4. ares contributors, [ares at `f14ca4059b`](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558),
//!    `ares/gb/cartridge/board/mbc7.cpp:1-216`, `mia/medium/game-boy.cpp:283-294`.
//! 5. MAME 0.289 software list (`gbcolor.xml`, CC0-1.0), `commandm`, `kirbytlt`, `korokoro` (`DMG-A40-01` / `DMG-A47-01`).

use top_state::{MemBlock, Pod};

const CENTER: i32 = 0x81d0;
const CLEARED: u16 = 0x8000;
const GATE_1: u8 = 1;
const GATE_2: u8 = 2;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
enum Phase {
    #[default]
    Start = 0,
    Command = 1,
    Write = 2,
    WriteAll = 3,
    Read = 4,
    Busy = 5,
    Done = 6,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(super) struct Registers {
    #[id(1)]
    pub rom_bank: u8,
    #[id(2)]
    gates: u8,
    #[id(3)]
    pub tilt: [i16; 2],
    #[id(4)]
    latched: [u16; 2],
    #[id(5)]
    latch_ready: bool,
    #[id(6)]
    serial: Serial,
}

impl Default for Registers {
    fn default() -> Self {
        Self {
            rom_bank: 1,
            gates: 0,
            tilt: [0; 2],
            latched: [CLEARED; 2],
            latch_ready: false,
            serial: Serial::default(),
        }
    }
}

impl Registers {
    pub(super) const fn enabled(&self) -> bool {
        self.gates == (GATE_1 | GATE_2)
    }

    pub(super) fn write_rom(&mut self, addr: u16, value: u8) {
        match addr {
            0..=0x1fff => self.gates = (self.gates & !GATE_1) | u8::from(value == 0x0a),
            0x2000..=0x3fff => self.rom_bank = value & 0x7f,
            0x4000..=0x5fff => {
                self.gates = (self.gates & !GATE_2) | (u8::from(value == 0x40) << 1);
            }
            _ => {}
        }
    }

    pub(super) fn read(&self, addr: u16) -> u8 {
        if addr >= 0xb000 || !self.enabled() {
            return 0xff;
        }
        let reg = usize::from((addr >> 4) & 0x0f);
        match reg {
            2..=5 => self.latched[(reg - 2) / 2].to_le_bytes()[reg % 2],
            6 => 0,
            8 => self.serial.lines | u8::from(self.serial.output),
            _ => 0xff,
        }
    }

    pub(super) fn write(&mut self, mem: &mut MemBlock, addr: u16, value: u8) -> bool {
        if addr >= 0xb000 || !self.enabled() {
            return false;
        }
        match ((addr >> 4) & 0x0f, value) {
            (0, 0x55) => {
                self.latch_ready = true;
                self.latched = [CLEARED; 2];
            }
            (1, 0xaa) if self.latch_ready => {
                self.latched = self.tilt.map(sensor);
                self.latch_ready = false;
            }
            (8, _) => return self.serial.write(mem, value),
            _ => {}
        }
        false
    }

    pub(super) fn valid(&self, bytes: usize) -> bool {
        self.rom_bank <= 0x7f
            && self.gates <= (GATE_1 | GATE_2)
            && (!self.latch_ready || self.latched == [CLEARED; 2])
            && self.serial.valid(bytes)
    }
}

fn sensor(sample: i16) -> u16 {
    let scaled = i32::from(sample) * 112;
    // Round to the nearest count, with ties away from zero.
    let rounded = (scaled + scaled.signum() * 4096) / 8192;
    u16::try_from((CENTER + rounded).clamp(0, i32::from(u16::MAX))).unwrap_or_default()
}

const CS: u8 = 0x80;
const CLK: u8 = 0x40;
const DI: u8 = 0x02;
const PINS: u8 = CS | CLK | DI;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Serial {
    #[id(1)]
    lines: u8,
    #[id(2)]
    output: bool,
    #[id(3)]
    writable: bool,
    #[id(4)]
    phase: Phase,
    #[id(5)]
    shift: u16,
    #[id(6)]
    bits: u8,
    #[id(7)]
    address: u8,
}

impl Default for Serial {
    fn default() -> Self {
        Self {
            lines: 0,
            output: true,
            writable: false,
            phase: Phase::Start,
            shift: 0,
            bits: 0,
            address: 0,
        }
    }
}

impl Serial {
    fn write(&mut self, mem: &mut MemBlock, value: u8) -> bool {
        let lines = value & PINS;
        let old = core::mem::replace(&mut self.lines, lines);
        if lines & CS == 0 {
            self.begin(Phase::Start);
            self.output = true;
        } else if lines & CLK != 0 && old & CLK == 0 {
            return self.clock(mem, lines & DI != 0);
        }
        false
    }

    fn begin(&mut self, phase: Phase) {
        self.phase = phase;
        self.shift = 0;
        self.bits = 0;
        self.address = 0;
    }

    fn clock(&mut self, mem: &mut MemBlock, bit: bool) -> bool {
        match self.phase {
            Phase::Start if bit => self.begin(Phase::Command),
            Phase::Command | Phase::Write | Phase::WriteAll => {
                self.shift = (self.shift << 1) | u16::from(bit);
                self.bits += 1;
                if self.phase == Phase::Command && self.bits == 10 {
                    return self.command(mem);
                }
                if self.bits == 16 {
                    let all = self.phase == Phase::WriteAll;
                    return self.program(mem, self.address, self.shift, all);
                }
            }
            Phase::Read => {
                self.output = self.shift & 0x8000 != 0;
                self.shift <<= 1;
                self.bits -= 1;
                if self.bits == 0 {
                    self.phase = Phase::Done;
                }
            }
            Phase::Busy => {
                self.phase = Phase::Done;
                self.output = true;
            }
            Phase::Start | Phase::Done => {}
        }
        false
    }

    fn command(&mut self, mem: &mut MemBlock) -> bool {
        let [low, opcode] = self.shift.to_le_bytes();
        let mask = if mem.len() == 512 { 0xff } else { 0x7f };
        let address = low & mask;
        self.begin(Phase::Done);
        match opcode {
            1 => {
                self.phase = Phase::Write;
                self.address = address;
            }
            2 => {
                self.phase = Phase::Read;
                self.bits = 16;
                self.shift = word_at(mem, usize::from(address) * 2);
            }
            3 => return self.program(mem, address, u16::MAX, false),
            _ => match low >> 6 {
                0 => self.writable = false,
                1 => self.phase = Phase::WriteAll,
                2 => return self.program(mem, 0, u16::MAX, true),
                _ => self.writable = true,
            },
        }
        false
    }

    fn program(&mut self, mem: &mut MemBlock, address: u8, word: u16, all: bool) -> bool {
        let enabled = self.writable;
        self.begin(if enabled { Phase::Busy } else { Phase::Done });
        if !enabled {
            return false;
        }
        // Programming settles on the next selected clock. Reads observe DO
        // without advancing the deterministic serial protocol.
        self.output = false;
        let bytes = word.to_le_bytes();
        let mut changed = false;
        let range = if all {
            0..mem.len()
        } else {
            let start = usize::from(address) * 2;
            start..start + 2
        };
        for offset in range.step_by(2) {
            if word_at(mem, offset) != word {
                changed |= mem.write(offset, &bytes);
            }
        }
        changed
    }

    fn valid(&self, bytes: usize) -> bool {
        if self.lines & !PINS != 0 {
            return false;
        }
        let idle = self.phase == Phase::Start && self.output;
        if self.lines & CS == 0 && !idle {
            return false;
        }
        match self.phase {
            Phase::Start | Phase::Busy | Phase::Done => {
                self.bits == 0 && self.shift == 0 && self.address == 0
            }
            Phase::Command => self.bits < 10 && self.shift < (1 << self.bits) && self.address == 0,
            Phase::Write | Phase::WriteAll => {
                self.bits < 16
                    && self.shift < (1 << self.bits)
                    && usize::from(self.address) < bytes / 2
                    && (self.phase != Phase::WriteAll || self.address == 0)
            }
            Phase::Read => (1..=16).contains(&self.bits) && self.address == 0,
        }
    }
}

fn word_at(mem: &MemBlock, offset: usize) -> u16 {
    u16::from_le_bytes([mem.bytes()[offset], mem.bytes()[offset + 1]])
}
