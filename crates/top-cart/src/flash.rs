// SPDX-License-Identifier: MPL-2.0
//! Mega Drive NOR flash-save boards — CFI x16 parts, FL declarations, T-5740 SPI EEPROM and the `MegaWiFi` window.
//!
//! # Used in
//!
//! Homebrew and late Mega Drive / Genesis boards putting writable NOR flash or SPI EEPROM in ROM//TIME space.
//!
//! # Overview
//!
//! A write to ROM space on these boards is a flash command, never a discarded ROM write. Command behaviour is
//! the JEDEC/CFI two-step unlock followed by program, sector erase, autoselect or CFI query.
//!
//! # Register / port map
//!
//!
//!```text
//! Offset | Value | Meaning
//! `$1B0–$1B1` | `"FL"` | AMD-compatible CFI NOR flash-save declaration (replaces `"RA"`)
//! `$1B2–$1B3` | `$0020` | Fixed marker word (`0x0020`)
//! `$1B4–$1B7` | `save_start` | Inclusive even byte address of the first save sector
//! `$1B8–$1BB` | `save_end` | Inclusive odd byte address of the second adjacent save sector
//!```
//!
//! # Behaviour and quirks
//!
//! 1. **CFI NOR layouts, T-5740 SPI board, `MegaWiFi` window, Microwire negative result.**
//!
//! Homebrew and late boards put writable NOR flash in the ROM
//! window instead of a masked ROM, so a write to ROM space on those boards
//! is a flash command, never a discarded ROM write. The reference models
//! two CFI NOR parts and three board layouts (\[1\]): a 4 MiB Flashkit-class
//! board on the first part; a flash-save layout on the second part where
//! the save lives in the last 64 KiB bank of the same device, with the
//! upper half of an 8 MiB device unreachable; and the same flash-save
//! layout combined with a flat 64 Mbit extension into the upper window.
//! The `FL` declaration at `$1B0` (above) selects the second part with the
//! header start/end as the save span (\[4\]). Command behaviour is the
//! JEDEC/CFI two-step unlock followed by program, sector erase,
//! autoselect or CFI query; programming only clears bits, an erased cell
//! reads as all-ones, and the reference completes program and erase
//! instantly. Part numbers, command addresses and sector geometry are
//! per-device data. Confidence: `single-source` for the board layouts and
//! the instant-completion simplification (\[1\]); the unlock sequence and
//! program-only-clears behaviour are properties of the named NOR parts.
//!
//! Two further serial boards from the same draft verify and leave the
//! research queue. A product code in the `T-5740` family selects an SPI
//! EEPROM board: writes go through the `/TIME` write path and the device
//! answers on the `/TIME` read path; the reference device is a 25-series
//! 512 Kbit-class SPI EEPROM (\[1\]). A `MegaWiFi` homebrew board pairs the NOR
//! model above with a network register window at `$A130C0–$A130CF`; only
//! that window is cartridge behaviour here — the network protocol belongs
//! to the peripheral spec (\[3\]). Confidence: `single-source` each.
//!
//! Microwire 93Cxx does not verify as a Mega Drive save device. The
//! reference does contain a complete 93C46-class Microwire machine —
//! data on D0, clock on D1, chip-select on D2, 64 words of 16 bits,
//! write-enable gating erase and write — but in that source only
//! Master System / Game Gear boards select it, and the Mega Drive titles formerly associated with it use the I²C J-Cart wiring in the same
//! source's database (\[2\], \[5\]). No MD wiring is therefore specified. Whether
//! any MD board fits a Microwire part is
//! [U-0260]; see D10.
//!
//! 2. **The part for an `FL` declaration.**
//!
//! The header names no chip. `Header::flash_save` fits the `S29GL064N` model 04,
//! which is what the reference uses for every such header (\[8\],
//! `single-source`). BlastEm does not handle the marker. The values come from the
//! data sheet (\[9\], `official`):
//!
//! ```text
//! Item           | Value
//! Capacity       | 8 MiB. This board wires the lower 4 MiB only
//! Sectors        | 8 of 8 KiB, then 127 of 64 KiB
//! Autoselect     | word $00 = $0001, $01 = $227E, $0E = $2210, $0F = $2200
//! Unlock         | $AA to word $555, $55 to word $2AA
//! CFI            | $98 to word $55; table at words $10-$50
//! ```
//!
//! - The devkit library reads CFI words `$10–$4F` and never the autoselect words
//!   (\[10\]). It wants the save area to be exactly two adjacent sectors of one
//!   size. A header made for a top-boot chip can fail that test here, as it would
//!   on a real cartridge with this chip.
//! - Program and erase finish at once, as in the reference (\[1\]).
//! - The player selects this board in the Cartridge board menu. It is not the
//!   default because the whole array goes into every savestate, and because all ROM
//!   reads leave the fast path.
//!
//!
//! # Known unknowns
//!
//! - [U-0265] — CFI part data for FL declarations.
//! - [U-0263] — T-5740 SPI wiring and part selection.
//! - [U-0266] — `MegaWiFi` window decode, peer interface and NOR descriptor.
//! - [U-0260] — whether any Mega Drive board fits a Microwire 93Cxx part.
//!
//! # References
//!
//! 1. CFI NOR parts and layouts, T-5740 SPI EEPROM board | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/flash_cfi.c, `flash_cfi.h`, `md_cart.c` (CFI and T-5740 selection), `eeprom_spi.h` | `single-source`
//!
//! 2. 93C46 Microwire machine and its Master System / Game Gear-only selection | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/eeprom_93c.c, `eeprom_93c.h`, `sms_cart.c` | `single-source`
//!
//! 3. `MegaWiFi` NOR pairing and `$A130C0–$A130CF` window; Realtec word-lane positions cross-check | ref: blastem@1935a96:romdb.c, megawifi.c | `single-source`
//!
//! 4. SRAM header corrections, fill choices, other flash convention | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/sram.c:48–155 | `single-source`
//!
//! 5. EEPROM part and board map, phase and generic lane wrappers | ref: Genesis-Plus-GX@2499cd3:core/cart_hw/eeprom_i2c.c:65–155, 178–264, 286–618, 623–890; [author's Genesis Serial EEPROM notes](https://krikzz.com/pub/support/everdrive-md/v2/gen_eeprom.pdf) | `single-source` for PCB/part mapping
//!
//! 6. Jesús Alonso (`doragasu`), *SGDK Flash Save Manager README* (`https://github.com/Stephane-D/SGDK/blob/394ceb05e28f86d29725397a4c58cf7b99fe63a4/src/ext/flash-save/README.md`, commit `394ceb0`, 2026-01-29) | `official` (devkit/hardware author)
//!
//! 7. Jesús Alonso (`doragasu`), *Flatmap64* cartridge hardware README (`https://gitlab.com/doragasu/flatmap64/-/blob/7cbf3ca5ecba14c668f87765fb7a05601dfb894a/README.md`, commit `7cbf3ca5`, 2025-02-05) | `official` (hardware author)
//!
//! 8. Part chosen for every `FL` header | ref: Genesis-Plus-GX@6f6d34f4:core/cart_hw/sram.c:138–152, `flash_cfi.c`:91–108 | `single-source`
//!
//! 9. Cypress/Infineon, *S29GL064N, S29GL032N* data sheet, 001-98525 Rev *B, Tables 8, 10, 13–17 and 19 | `official`
//!
//! 10. SGDK@d63c5bd2:src/ext/flash-save/ (`flash.c`:68–172, 208–241; `saveman.c`:114–140) | `official` for what the library needs
//!
//! [U-0260]: archived source
//! [U-0263]: archived source
//! [U-0265]: archived source
//! [U-0266]: archived source

use top_state::{MemBlock, pod_enum};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectorRegion {
    pub count: u16,
    pub bytes_per_sector: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlashBank {
    /// Odd byte on /TIME.
    pub register: u32,
    pub select: u8,
    pub window_start: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flash {
    pub bytes: u32,
    pub aperture: u32,
    /// Use the image's upper quadrant as independent ROM, even if the
    /// flash die has physical but unmapped bytes at the same offsets.
    pub upper_rom: bool,
    pub unlock: [u32; 2],
    pub query_address: u32,
    pub autoselect: &'static [(u32, u16)],
    pub query: &'static [(u32, u16)],
    pub sectors: &'static [SectorRegion],
    pub save_start: u32,
    pub save_end: u32,
    pub bank: Option<FlashBank>,
}

/// `S29GL064N` model 04: the CFI table, from word `$10`.
const S29GL064N_QUERY: [u16; 0x41] = [
    0x51, 0x52, 0x59, 0x02, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, // $10
    0x27, 0x36, 0x00, 0x00, 0x07, 0x07, 0x0a, 0x00, 0x03, 0x05, 0x04, 0x00, // $1B
    0x17, 0x02, 0x00, 0x05, 0x00, 0x02, // $27
    0x07, 0x00, 0x20, 0x00, 0x7e, 0x00, 0x00, 0x01, // $2D
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // $35
    0x50, 0x52, 0x49, 0x31, 0x33, 0x10, 0x02, 0x01, 0x00, 0x08, 0x00, 0x00, 0x02, 0xb5, 0xc5, 0x02,
    0x01, // $40
];

const fn query_words(table: &[u16; 0x41]) -> [(u32, u16); 0x41] {
    let mut words = [(0, 0); 0x41];
    let mut i = 0;
    let mut word = 0x10;
    while i < words.len() {
        words[i] = (word, table[i]);
        i += 1;
        word += 1;
    }
    words
}

impl Flash {
    /// The board of an `FL` header: an `S29GL064N` with its lower half wired.
    pub(crate) fn s29gl064n(save_start: u32, save_end: u32) -> Self {
        const QUERY: &[(u32, u16)] = &query_words(&S29GL064N_QUERY);
        Self {
            bytes: 0x80_0000,
            aperture: 0x40_0000,
            upper_rom: false,
            unlock: [0x555, 0x2aa],
            query_address: 0x55,
            autoselect: &[(0, 0x0001), (1, 0x227e), (0x0e, 0x2210), (0x0f, 0x2200)],
            query: QUERY,
            sectors: &[
                SectorRegion {
                    count: 8,
                    bytes_per_sector: 0x2000,
                },
                SectorRegion {
                    count: 127,
                    bytes_per_sector: 0x1_0000,
                },
            ],
            save_start,
            save_end,
            bank: None,
        }
    }

    pub(crate) fn valid(self) -> bool {
        self.bytes != 0
            && self.bytes <= 0x80_0000
            && self.aperture <= self.bytes
            && (!self.upper_rom || self.aperture <= 0x40_0000)
            && self.aperture != 0
            && self.aperture & 1 == 0
            && self.bytes & 1 == 0
            && self.save_start <= self.save_end
            && self.save_end < self.bytes
            && self
                .sectors
                .iter()
                .all(|r| r.count != 0 && r.bytes_per_sector != 0)
            && self.sectors.iter().try_fold(0u32, |total, r| {
                total.checked_add(u32::from(r.count).checked_mul(r.bytes_per_sector)?)
            }) == Some(self.bytes)
            && self.bank.is_none_or(|bank| {
                (0xa1_3001..=0xa1_30ff).contains(&bank.register)
                    && bank.register & 1 != 0
                    && (bank.window_start | self.save_start) & 1 == 0
                    && self.save_end & 1 == 1
                    && bank
                        .window_start
                        .checked_add(self.save_end - self.save_start)
                        .is_some_and(|end| end < self.aperture)
            })
    }

    pub(crate) fn translate(self, addr: u32, selected: bool) -> Option<u32> {
        if addr >= self.aperture {
            return None;
        }
        if let Some(bank) = self.bank.filter(|_| selected)
            && let Some(offset) = addr.checked_sub(bank.window_start)
            && offset <= self.save_end - self.save_start
        {
            return Some(self.save_start + offset);
        }
        Some(addr)
    }

    fn sector(self, addr: u32) -> Option<(usize, usize)> {
        let mut at = 0;
        for region in self.sectors {
            let size = region.bytes_per_sector;
            let end = at + u32::from(region.count) * size;
            if addr < end {
                return Some(((at + (addr - at) / size * size) as usize, size as usize));
            }
            at = end;
        }
        None
    }
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub(crate) enum Mode {
    Array,
    Unlock1,
    Unlock2,
    Program,
    Erase1,
    Erase2,
    Erase3,
    Id,
    Query,
}
pod_enum!(Mode: u8 { Array = 0, Unlock1 = 1, Unlock2 = 2, Program = 3, Erase1 = 4,
    Erase2 = 5, Erase3 = 6, Id = 7, Query = 8 });

impl Mode {
    pub(crate) fn read(self, address: u32, cfg: Flash, mem: &MemBlock) -> Option<u8> {
        let table = match self {
            Self::Id => cfg.autoselect,
            Self::Query => cfg.query,
            _ => return mem.get(address as usize),
        };
        let word = table
            .iter()
            .find(|&&(slot, _)| slot == address / 2)
            .map_or(0, |&(_, value)| value);
        word.to_be_bytes().get((address & 1) as usize).copied()
    }

    pub(crate) fn write(
        &mut self,
        address: u32,
        data: u16,
        mask: u16,
        cfg: Flash,
        mem: &mut MemBlock,
    ) {
        if matches!(self, Self::Program) {
            for (lane, (&value, &enabled)) in data
                .to_be_bytes()
                .iter()
                .zip(&mask.to_be_bytes())
                .enumerate()
            {
                let i = address as usize + lane;
                if enabled != 0
                    && let Some(old) = mem.get(i)
                {
                    let _ = mem.set(i, old & value);
                }
            }
            *self = Self::Array;
            return;
        }
        if mask.to_le_bytes()[0] == 0 {
            return;
        }
        let command = data.to_le_bytes()[0];
        let word = address / 2;
        let [first, second] = cfg.unlock;
        *self = match (*self, command) {
            (_, 0xf0) => Self::Array,
            (Self::Array | Self::Unlock1 | Self::Unlock2, 0xaa) if word == first => Self::Unlock1,
            (Self::Unlock1, 0x55) if word == second => Self::Unlock2,
            (Self::Unlock2, 0xa0) if word == first => Self::Program,
            (Self::Unlock2, 0x80) if word == first => Self::Erase1,
            (Self::Unlock2, 0x90) if word == first => Self::Id,
            (Self::Array | Self::Unlock2, 0x98) if word == cfg.query_address => Self::Query,
            (Self::Erase1, 0xaa) if word == first => Self::Erase2,
            (Self::Erase2, 0x55) if word == second => Self::Erase3,
            (Self::Erase3, 0x30) => {
                if let Some((start, len)) = cfg.sector(address) {
                    let _ = mem.fill(start, len, 0xff);
                }
                Self::Array
            }
            (Self::Erase3, 0x10) if word == first => {
                let _ = mem.fill(0, mem.len(), 0xff);
                Self::Array
            }
            (Self::Id | Self::Query, _) => *self,
            _ => Self::Array,
        };
    }
}
