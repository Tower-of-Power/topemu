// SPDX-License-Identifier: MPL-2.0
//! MBC6 — Nintendo split-bank memory bank controller with 8 Mbit NOR flash (`DMG-MBC6`, `MX29F008TC-14`).
//!
//! # Used in
//!
//! Exclusively in *Net de Get: Minigame @ 100* (Japan, PCB `DMG-A32-01`:
//! `U1 MBC6`, `U2 1 MiB Mask ROM`, `U3 Macronix MX29F008TC-14 8 Mbit Flash`,
//! `U4 W24257S-70LL 32 KiB SRAM`, `U5 MM1134`) \[2]\[4]\[5]. Cartridge type
//! code `$20`.
//!
//! # Overview
//!
//! MBC6 halves the conventional ROM and SRAM banking windows to provide two
//! independently switchable 8 KiB ROM/Flash banks (`$4000–$5FFF` Bank A and
//! `$6000–$7FFF` Bank B, 128 banks = 1 MiB each) and two independently
//! switchable 4 KiB SRAM banks (`$A000–$AFFF` RAM Bank A and `$B000–$BFFF`
//! RAM Bank B, 8 banks = 32 KiB total). Each 8 KiB window can independently
//! map either Mask ROM or the writable 1 MiB Macronix `MX29F008TC-14`
//! (Nintendo Power GB Memory-class) NOR flash chip, which stores downloaded
//! minigames alongside a 256-byte hidden region \[2]\[3]\[4].
//!
//! SameBoy does not implement MBC6 (`Core/mbc.c:1-40` leaves `$20` unmapped
//! as `GB_NO_MBC`), and mGBA/ares emulate banking without flash programming.
//! The flash command state machine therefore adopts Pan Docs / endrift /
//! `iceboy` hardware documentation as primary evidence \[2].
//!
//! # Register / port map
//!
//! ```text
//! CPU window    Dir  Name        Bits  Reset  Function
//! $0000-$03FF   W    RAMG        7..0  $00    RAM enable: $0A enables SRAM, $00 (else) disables
//! $0400-$07FF   W    RAMB_A      2..0  $0     4 KiB SRAM bank for $A000-$AFFF (0..7)
//! $0800-$0BFF   W    RAMB_B      2..0  $0     4 KiB SRAM bank for $B000-$BFFF (0..7)
//! $0C00-$0FFF   W    FLASH_EN    0     $0     Flash /CE gate: 1 = flash enabled, 0 = disabled
//! $1000-$1FFF*  W    FLASH_WP    0     $0     Flash /WP pin: 1 = allow erase/program of sector 0 & hidden region
//! $2000-$27FF   W    BANK_A      6..0  $02    8 KiB ROM or Flash bank number for $4000-$5FFF (0..127)
//! $2800-$2FFF   W    SEL_A       3     $0     Bank A medium: $00 = ROM, $08 (bit 3 = 1) = Flash
//! $3000-$37FF   W    BANK_B      6..0  $03    8 KiB ROM or Flash bank number for $6000-$7FFF (0..127)
//! $3800-$3FFF   W    SEL_B       3     $0     Bank B medium: $00 = ROM, $08 (bit 3 = 1) = Flash
//! $4000-$5FFF   R/W  WIN_A       7..0  -      ROM bank A (R) or Flash bank A (R/W when FLASH_EN=1 & SEL_A=1)
//! $6000-$7FFF   R/W  WIN_B       7..0  -      ROM bank B (R) or Flash bank B (R/W when FLASH_EN=1 & SEL_B=1)
//! $A000-$AFFF   R/W  SRAM_A      7..0  -      Selected 4 KiB SRAM bank A (open bus when RAMG=0)
//! $B000-$BFFF   R/W  SRAM_B      7..0  -      Selected 4 KiB SRAM bank B (open bus when RAMG=0)
//! ```
//!
//! `*` Pan Docs notes `$1000` for `FLASH_WP`; ares decodes `$1000–$1FFF` and
//! mGBA decodes `$1000–$13FF` (see U-2056).
//!
//! ## Macronix `MX29F008TC-14` flash command table
//!
//! Commands are written directly through Bank A (`X=4, Y=5`) or Bank B
//! (`X=6, Y=7`) while `FLASH_EN == 1` and the target window selects Flash.
//! Unlock addresses `$5555` and `$2AAA` map to Flash bank 2 (`2:Y555`) and
//! Flash bank 1 (`1:XAAA`) respectively \[2]:
//!
//! ```text
//! Cycle 1     Cycle 2     Cycle 3     Cycle 4     Cycle 5     Cycle 6       Operation
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$80  2:Y555=$AA  1:XAAA=$55  sec:????=$30  Erase 128 KiB sector -> $FF
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$80  2:Y555=$AA  1:XAAA=$55  2:Y555=$10    Erase chip (sectors 1..7 + sec 0 if unprot)
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$60  2:Y555=$AA  1:XAAA=$55  2:Y555=$04    Erase 256 B hidden region* -> $FF
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$90  -           -           -             JEDEC ID mode ($XXX0=$C2, $XXX1=$81)
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$77  2:Y555=$AA  1:XAAA=$55  2:Y555=$77    Read 256 B hidden region
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$A0  [128 B page writes + commit != $F0]   Program 128 B aligned page
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$60  2:Y555=$AA  1:XAAA=$55  2:Y555=$E0    Program hidden region* (128 B pages)
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$60  2:Y555=$AA  1:XAAA=$55  2:Y555=$40    Unprotect sector 0* (non-volatile)
//! 2:Y555=$AA  1:XAAA=$55  2:Y555=$60  2:Y555=$AA  1:XAAA=$55  2:Y555=$20    Protect sector 0* (non-volatile)
//! ?:????=$F0  -           -           -           -           -             Exit ID / hidden / status -> Read Array
//! ```
//!
//! `*` Requires `FLASH_WP == 1` (`/WP` high) in addition to `FLASH_EN == 1`.
//!
//! # Behaviour and quirks
//!
//! 1. **Split ROM/Flash and SRAM windows.**
//!    `$0000–$3FFF` is always fixed to the first 16 KiB of Mask ROM (8 KiB
//!    banks 0 and 1). Bank A (`$4000–$5FFF`) and Bank B (`$6000–$7FFF`) select
//!    independent 8 KiB banks from either ROM or Flash. RAM Bank A
//!    (`$A000–$AFFF`) and RAM Bank B (`$B000–$BFFF`) select independent 4 KiB
//!    banks from the 32 KiB SRAM (consensus \[2]\[3]\[4]).
//!    - *Divergence:* At reset, mGBA initializes ROM half-banks to `2` and `3`
//!      (mapping contiguous bytes `$4000–$7FFF`) \[3] (`src/gb/mbc.c:557-560`),
//!      whereas ares resets both region bank registers to `0` \[4]. TopEmu
//!      defaults Bank A = `2` and Bank B = `3` (matching contiguous bank 1 on
//!      power-on), and RAM Bank A = `0`, RAM Bank B = `0`.
//!
//! 2. **Flash chip enable (`FLASH_EN`) vs write protect (`FLASH_WP`).**
//!    - When `FLASH_EN == 0`, the flash `/CE` pin is inactive: reads from a
//!      window with `SEL == 1` return `$FF` (open bus) and writes are ignored
//!      (single-source (Pan Docs) \[2]).
//!    - `FLASH_WP` controls only the flash `/WP` pin, protecting **sector 0**
//!      (the first 128 KiB, banks `0..15`) and the **256-byte hidden region**.
//!      Sectors `1..7` remain erasable and programmable whenever `FLASH_EN == 1`,
//!      even with `FLASH_WP == 0` \[2].
//!    - Sector 0 has a second, **non-volatile** protection latch toggled via
//!      the Protect (`$20`) and Unprotect (`$40`) commands while `FLASH_WP == 1`.
//!      Both `FLASH_WP == 1` and non-volatile sector-0 unprotected are needed
//!      to modify sector 0 \[2].
//!
//! 3. **Page programming, sector erase and status polling.**
//!    - The 1 MiB flash comprises **eight 128 KiB sectors** (16 × 8 KiB banks
//!      each; sector `s` begins at 8 KiB bank `s * 16`). Sector erase (`$30`)
//!      erases the sector containing the cycle-6 write address to `$FF`. Chip
//!      erase (`$10`) erases sectors `1..7`, erases sector 0 only if
//!      unprotected by both `FLASH_WP` and the non-volatile latch, and **never**
//!      erases the 256-byte hidden region \[2].
//!    - Programming (`$A0` or hidden `$E0`) buffers up to 128 bytes aligned
//!      within a 128-byte page (`addr & !0x7F`), then commits on a final write
//!      (any value except `$F0`) to the last address. NOR flash writes can only
//!      clear `1 -> 0` (`flash[a] &= byte`); restoring `0 -> 1` requires sector
//!      erase \[2].
//!    - After erase, program, or (un-)protect commands, reading flash returns
//!      a status byte until `$F0` exits to read-array mode: bit 7 (`$80`) =
//!      ready/done, bit 4 (`$10`) = timeout, bit 1 (`$02`) = sector 0
//!      protected \[2]. Exact hardware busy-cycle latencies and Sharp vs
//!      Macronix status differences are tracked in U-2056.
//!
//! 4. **Durable representation (cross-reference to `top_cart::gb`).**
//!    MBC6 has two distinct non-volatile arrays plus metadata:
//!    - 32 KiB battery-backed SRAM (`W24257S-70LL`),
//!    - 1 MiB NOR flash (`MX29F008TC-14`, initialized to `$FF` when blank),
//!    - 256-byte hidden flash region (initialized to `$FF` when blank),
//!    - 1-bit non-volatile sector-0 protection flag (default `false`).
//!    `top_cart::gb` specifies the versioned durable container and import/export
//!    interoperability with mGBA's concatenated `32 KiB SRAM + 1 MiB Flash`
//!    and ares's split `.ram` + `.flash` files.
//!
//! # Known unknowns
//!
//! - `U-2051` — Open-bus decay duration on disabled-RAM reads.
//! - `U-2056` — MBC6 flash program/erase durations, `$1000` `/WP` decode width, and status toggle bits.
//!
//! # References
//!
//! 1. Lior Halphon, [SameBoy at `ea667ad79a`](https://github.com/LIJI32/SameBoy/tree/ea667ad79aa28409f034b1fd6da7304e1844750d),
//!    `Core/mbc.c:1-40` (confirms MBC6 is unsupported in SameBoy).
//! 2. GBDev contributors, [Pan Docs at `728441ad54`](https://github.com/gbdev/pandocs/tree/728441ad545534989550d3f6c39782af43800b3b),
//!    `src/MBC6.md:1-178` (citing endrift GBDev thread #544 and `iceboy` NP GB Memory documentation).
//! 3. Jeffrey Pfau and contributors, [mGBA at `568c431e0d`](https://github.com/mgba-emu/mgba/tree/568c431e0dbd32c1a1ef24230a423d6414178195),
//!    `src/gb/mbc.c:66-108,244-272,394-403,556-561`, `src/gb/mbc/mbc.c:252-337`.
//! 4. ares contributors, [ares at `f14ca4059b`](https://github.com/ares-emulator/ares/tree/f14ca4059b788e1f8e57ccafa98d70b0bdfcb558),
//!    `ares/gb/cartridge/board/mbc6.cpp:1-137`.
//! 5. MAME 0.289 software list (`gbcolor.xml`, CC0-1.0), `netdeget` (`DMG-A32-01` PCB inventory).

use top_cart::gb::{MBC6_FLASH_BYTES, MBC6_HIDDEN_BYTES, MBC6_SRAM_BYTES};
use top_state::{MemBlock, Pod};

const SECTOR: usize = MBC6_FLASH_BYTES / 8;
const PAGE: usize = 128;
const UNLOCK1: usize = 0x5555;
const UNLOCK2: usize = 0x2aaa;
const ARRAY: usize = MBC6_SRAM_BYTES;
const HIDDEN: usize = ARRAY + MBC6_FLASH_BYTES;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Pod)]
#[repr(u8)]
enum FlashMode {
    #[default]
    Array = 0,
    Id = 1,
    Hidden = 2,
    Status = 3,
    Program = 4,
    ProgramHidden = 5,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(super) struct Registers {
    #[id(1)]
    pub rom_banks: [u8; 2],
    #[id(2)]
    pub ram_banks: [u8; 2],
    #[id(3)]
    pub ram_enabled: bool,
    #[id(4)]
    gates: u8,
    #[id(5)]
    pub protected: bool,
    #[id(6)]
    mode: FlashMode,
    #[id(7)]
    unlock: u8,
    #[id(8)]
    extended: u8,
    #[id(9)]
    last_byte: Option<u32>,
    #[id(10)]
    buffer: [u8; PAGE],
    #[id(11)]
    timeout: bool,
}

impl Default for Registers {
    fn default() -> Self {
        Self {
            rom_banks: [2, 3],
            ram_banks: [0; 2],
            ram_enabled: false,
            gates: 0,
            protected: false,
            mode: FlashMode::Array,
            unlock: 0,
            extended: 0,
            last_byte: None,
            buffer: [0xff; PAGE],
            timeout: false,
        }
    }
}

impl Registers {
    pub fn valid(&self) -> bool {
        let programming = matches!(self.mode, FlashMode::Program | FlashMode::ProgramHidden);
        self.rom_banks.iter().all(|&bank| bank < 128)
            && self.ram_banks.iter().all(|&bank| bank < 8)
            && self.gates < 16
            && self.unlock <= 2
            && matches!(self.extended, 0 | 0x60 | 0x77 | 0x80)
            && ((self.unlock == 0 && self.extended == 0) || self.mode == FlashMode::Array)
            && self.last_byte.is_none_or(|address| {
                programming
                    && usize::try_from(address).is_ok_and(|index| {
                        index
                            < if self.mode == FlashMode::ProgramHidden {
                                MBC6_HIDDEN_BYTES
                            } else {
                                MBC6_FLASH_BYTES
                            }
                    })
            })
            && (self.last_byte.is_some() || self.buffer == [0xff; PAGE])
            && (!self.timeout || self.mode == FlashMode::Status)
    }

    pub fn reset(&mut self) {
        *self = Self {
            protected: self.protected,
            ..Self::default()
        };
    }

    pub fn write(&mut self, mem: &mut MemBlock, addr: u16, value: u8) -> bool {
        match addr {
            0..=0x03ff => self.ram_enabled = value == 0x0a,
            0x0400..=0x07ff => self.ram_banks[0] = value & 7,
            0x0800..=0x0bff => self.ram_banks[1] = value & 7,
            0x0c00..=0x0fff => self.gates = (self.gates & !1) | (value & 1),
            0x1000..=0x1fff => self.gates = (self.gates & !2) | ((value & 1) << 1),
            0x2000..=0x27ff => self.rom_banks[0] = value & 127,
            0x2800..=0x2fff => self.gates = (self.gates & !4) | ((value & 8) >> 1),
            0x3000..=0x37ff => self.rom_banks[1] = value & 127,
            0x3800..=0x3fff => self.gates = (self.gates & !8) | (value & 8),
            0x4000..=0x7fff => {
                let (window, offset) = self.window(addr);
                if self.flash_selected(window) && self.gates & 1 != 0 {
                    return self.command(mem, offset, value);
                }
            }
            _ => {}
        }
        false
    }

    pub fn window(self, addr: u16) -> (usize, usize) {
        let window = usize::from(addr >= 0x6000);
        let offset = usize::from(self.rom_banks[window]) * 0x2000 + usize::from(addr & 0x1fff);
        (window, offset)
    }

    fn flash_selected(self, window: usize) -> bool {
        self.gates & (4 << window) != 0
    }

    pub fn flash_read(&self, mem: &MemBlock, window: usize, offset: usize) -> Option<u8> {
        if !self.flash_selected(window) {
            return None;
        }
        Some(if self.gates & 1 == 0 {
            0xff
        } else {
            match self.mode {
                FlashMode::Id => {
                    if offset & 1 == 0 {
                        0xc2
                    } else {
                        0x81
                    }
                }
                FlashMode::Hidden => mem.get(HIDDEN + (offset & 255)).unwrap_or(0xff),
                FlashMode::Status => {
                    0x80 | (u8::from(self.timeout) << 4)
                        | (u8::from(!self.sector_zero_writable()) << 1)
                }
                _ => mem.get(ARRAY + offset).unwrap_or(0xff),
            }
        })
    }

    fn sector_zero_writable(self) -> bool {
        self.gates & 2 != 0 && !self.protected
    }

    fn command(&mut self, mem: &mut MemBlock, offset: usize, value: u8) -> bool {
        if value == 0xf0 {
            self.mode = FlashMode::Array;
            self.unlock = 0;
            self.extended = 0;
            self.clear_page();
            self.timeout = false;
            return false;
        }
        match self.mode {
            FlashMode::Program | FlashMode::ProgramHidden => {
                return self.program(mem, offset, value);
            }
            FlashMode::Array => {}
            _ => return false,
        }
        match (self.unlock, offset, value) {
            (0, UNLOCK1, 0xaa) => self.unlock = 1,
            (1, UNLOCK2, 0x55) => self.unlock = 2,
            (2, _, _) => {
                self.unlock = 0;
                let extended = core::mem::take(&mut self.extended);
                return self.execute(mem, extended, offset, value);
            }
            _ => {
                self.unlock = 0;
                self.extended = 0;
            }
        }
        false
    }

    fn execute(&mut self, mem: &mut MemBlock, extended: u8, offset: usize, value: u8) -> bool {
        let wp_high = self.gates & 2 != 0;
        match (extended, offset, value) {
            (0, UNLOCK1, 0x60 | 0x77 | 0x80) => self.extended = value,
            (0, UNLOCK1, 0x90) => self.mode = FlashMode::Id,
            (0, UNLOCK1, 0xa0) => self.mode = FlashMode::Program,
            (0x77, UNLOCK1, 0x77) => self.mode = FlashMode::Hidden,
            (0x60, UNLOCK1, 0xe0) if wp_high => self.mode = FlashMode::ProgramHidden,
            (0x60, UNLOCK1, 0x04) => return self.erase(mem, HIDDEN, MBC6_HIDDEN_BYTES, wp_high),
            (0x60, UNLOCK1, 0x20 | 0x40) => {
                self.complete(wp_high);
                if wp_high {
                    let protect = value == 0x20;
                    return core::mem::replace(&mut self.protected, protect) != protect;
                }
            }
            (0x80, UNLOCK1, 0x10) => {
                let skip = if self.sector_zero_writable() {
                    0
                } else {
                    SECTOR
                };
                return self.erase(mem, ARRAY + skip, MBC6_FLASH_BYTES - skip, true);
            }
            (0x80, _, 0x30) => {
                let sector = offset & !(SECTOR - 1);
                return self.erase(
                    mem,
                    ARRAY + sector,
                    SECTOR,
                    sector != 0 || self.sector_zero_writable(),
                );
            }
            _ => {}
        }
        false
    }

    fn complete(&mut self, allowed: bool) {
        self.mode = FlashMode::Status;
        self.timeout = !allowed;
    }

    fn erase(&mut self, mem: &mut MemBlock, start: usize, len: usize, allowed: bool) -> bool {
        self.complete(allowed);
        allowed
            && mem.bytes()[start..start + len]
                .iter()
                .any(|&byte| byte != 0xff)
            && mem.fill(start, len, 0xff)
    }

    fn clear_page(&mut self) {
        self.last_byte = None;
        self.buffer = [0xff; PAGE];
    }

    fn program(&mut self, mem: &mut MemBlock, offset: usize, value: u8) -> bool {
        let hidden = self.mode == FlashMode::ProgramHidden;
        let offset = if hidden { offset & 255 } else { offset };
        let page = offset & !(PAGE - 1);
        let last = u32::try_from(offset).unwrap_or_default();
        if self.last_byte == Some(last) {
            let allowed = if hidden {
                self.gates & 2 != 0
            } else {
                page >= SECTOR || self.sector_zero_writable()
            };
            self.complete(allowed);
            let start = if hidden { HIDDEN } else { ARRAY } + page;
            let mut changed = false;
            if allowed {
                for (index, &mask) in self.buffer.iter().enumerate() {
                    let old = mem.bytes()[start + index];
                    changed |= old != old & mask && mem.set(start + index, old & mask);
                }
            }
            self.clear_page();
            return changed;
        }
        if self
            .last_byte
            .is_some_and(|prior| usize::try_from(prior).unwrap_or_default() / PAGE != offset / PAGE)
        {
            self.clear_page();
            self.complete(false); // U-2056: cross-page writes.
            return false;
        }
        self.buffer[offset & (PAGE - 1)] &= value;
        self.last_byte = Some(last);
        false
    }
}
