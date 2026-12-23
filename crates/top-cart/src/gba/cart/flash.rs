// SPDX-License-Identifier: MPL-2.0
//! Game Pak parallel Flash, 512 Kibit and 1 Mibit.
//!
//! ## Used in
//!
//! Retail GBA boards with 64 KiB or 128 KiB programmable backup storage.
//!
//! ## Overview
//!
//! Flash is an asynchronous byte-wide device. The host sees one 64 KiB bank
//! at a time. Unlock sequences distinguish commands from data. The command
//! parser, ID mode, erase arm and selected bank are volatile. A fresh array
//! and an erased array contain `FFh`. \[1]\[2]
//!
//! ## Register / port map
//!
//! | CPU address | Function |
//! |---|---|
//! | 0E00xxxx | Array byte xxxx in current bank |
//! | 0E000000 / 0E000001 | Manufacturer / device in ID mode |
//! | 0E005555 / 0E002AAA | Unlock addresses U1 / U2 |
//! | 0E00n000 | 4 KiB sector n target |
//!
//! ## Behaviour and quirks
//!
//! 1. **Parser (single-source NanoBoyAdvance for state details, documented
//!    command patterns, \[1]\[2]).** Reset selects bank 0, array read mode,
//!    and Idle with no erase armed. Reads leave the command state alone.
//!    Array index is `bank * 0x10000 + (address & 0xFFFF)`. The table uses
//!    U1/U2 as full CPU addresses above after the bus maps the 0F mirror to
//!    the 0E region. Other 0E address bits are ignored for array reads and
//!    program targets. The reference checks the full normalized address for
//!    unlock, erase and bank commands.
//!
//!    | State | Write address:data / condition | Result and next state |
//!    |---|---|---|
//!    | Idle | U1:AA | Await second unlock |
//!    | Idle | Other | Ignore, stay Idle |
//!    | Await second unlock | U2:55 | Await command |
//!    | Await second unlock | Other | Ignore, still await second unlock |
//!    | Await command | U1:90 | Enable ID reads, Idle |
//!    | Await command | U1:F0 | Return to array reads, Idle |
//!    | Await command | U1:80 | Arm erase, Idle (requires a second unlock) |
//!    | Await command | U1:10 | If armed, erase entire array across all banks and disarm. Idle either way |
//!    | Await command | 0E00n000:30 and armed | Erase selected bank's 4 KiB sector n, disarm, Idle |
//!    | Await command | U1:A0 | Await program byte |
//!    | Await command | U1:B0 | Await bank byte on 128 KiB, otherwise Idle |
//!    | Await command | Other | No array change. Wrong address keeps waiting in NanoBoyAdvance. Unsupported U1 opcode recovery is U-2656 |
//!    | Await program byte | Any backup address | Program exactly one byte at current bank and low 16-bit offset, Idle |
//!    | Await bank byte | 0E000000:data | Select bank data bit 0, Idle |
//!    | Await bank byte | Other | Leave bank alone, Idle |
//!
//!    ID and erase arm are independent latches in the reference. ID reads
//!    replace only offsets 0000h and 0001h, with other reads still selecting
//!    array bytes. ID F0 is the unlocked command. Mesen2 also accepts a
//!    standalone F0 and mirrors the ID pair. The Macronix 1CC2h timeout
//!    termination documented by GBATEK is a chip-specific standalone F0 at U1.
//!    Unrecognized traffic must never cause a host assertion.
//! 2. **Chip IDs and nominal geometry (documented, \[1]\[2]\[3]\[4]).**
//!    The composite ID prints device before manufacturer. The byte order in
//!    the following table is the order read from the bus. WAITCNT values are
//!    wait clocks for write/read in the hardware guide.
//!
//!    | Chip | KiB | Manufacturer / device | Geometry | Waits W/R |
//!    |---|---:|---|---|---|
//!    | SST 39LVF512 | 64 | BF/D4 | 16 × 4 KiB | 3/2 |
//!    | Macronix MX29L512 | 64 | C2/1C | 16 × 4 KiB | 8/3 |
//!    | Panasonic MN63F805MNP | 64 | 32/1B | 16 × 4 KiB | 4/2 |
//!    | Atmel AT29LV512 | 64 | 1F/3D | 512 × 128 B erase/program pages | 8/8 |
//!    | Sanyo LE26FV10N1TS | 128 | 62/13 | Two banks, 4 KiB model sectors | Unknown |
//!    | Macronix MX29L010 | 128 | C2/09 | Two banks, 4 KiB model sectors | Unknown |
//!
//!    Default IDs are SST (64 KiB) and Macronix C2/09 (128 KiB) per
//!    NanoBoyAdvance. mGBA and Mesen2 report Panasonic and Sanyo. The Atmel
//!    variant uses U1:AA, U2:55, U1:A0 then 128 data writes starting at a
//!    128-byte boundary. It erases and replaces the page and polls its last
//!    byte for equality. It supports whole-chip erase, with no 4 KiB sector
//!    erase. This is documented hardware behavior outside the default model.
//! 3. **Program physics and completion (divergence, \[1]\[2]\[3]\[4]).**
//!    On hardware byte programming requires an erased target and cannot
//!    restore cleared bits. Mesen2 ANDs the byte with the old value.
//!    NanoBoyAdvance and mGBA replace the byte. Use NanoBoyAdvance's
//!    replacement semantics for the baseline. Its program, sector erase and
//!    chip erase all commit immediately (zero extra cycles after the last
//!    bus write, no busy status). Real software polls the target byte for
//!    programmed data, a sector address for `FFh` after erase, or offset zero
//!    for `FFh` after chip erase. Hardware data polling complements DQ7 while
//!    busy and can toggle DQ6 on successive reads. DQ5 indicates a timeout
//!    on relevant chips. mGBA's approximation schedules 650 master cycles
//!    for byte program and 30,000 for sector erase, returns complemented
//!    DQ7 with other bits zero in its settling-sector check, and applies
//!    chip erase immediately. Those estimates and that polling simplification
//!    are comparison evidence. Exact busy/status windows are U-2657.
//! 4. **Timings reported by the hardware guide (documented, \[1]\[3]).**
//!    The SST byte program average is about 20 µs. Reported sector erase
//!    observations in mGBA are about 20,500 master cycles for SST and
//!    2,000–30,000 for Macronix C2/09. The following SDK-style polling
//!    timeouts in ms are bounds for software, distinct from busy durations.
//!
//!    | Chip | Program / sector erase / chip erase timeout |
//!    |---|---|
//!    | SST BF/D4 | 10 / 40 / 200 |
//!    | Macronix C2/1C | 10 / 2000 / 2000 |
//!    | Panasonic 32/1B | 10 / 500 / 500 |
//!    | Atmel 1F/3D | 40 (page erase/program) / — / 40 |
//!    | Sanyo 62/13, Macronix C2/09 | Unknown in GBATEK |
//!
//! ## Independent test vectors
//!
//! 1. Fresh 64 and 128 KiB arrays, preseed offsets 0, 1, 4 to 55, 66, 77h.
//!    Apply U1:AA, U2:55, U1:90. Reads at 0,1,4 are BF,D4,77h or C2,09,77h
//!    respectively. U1:AA, U2:55, U1:F0 restores 55,66,77h.
//! 2. Start with bank 0 offset 1234h=F0h and bank 1 offset 1234h=FFh.
//!    Unlock/B0, 0E000000:01, unlock/A0, 0E001234:5A. Read 5Ah immediately.
//!    Unlock/B0 and 0E000000:00 returns to F0h. Unlock/A0 and program 0Fh
//!    there, giving 0Fh on the baseline and 00h on an AND-only model.
//! 3. Seed bank 1 offsets 0FFFh, 1000h, 1FFFh, 2000h and bank 0 offset
//!    1000h to 00h. Select bank 1 and issue unlock/80, then unlock and
//!    0E001000:30. Read 00h, `FFh`, `FFh`, 00h in bank 1 and 00h in bank 0.
//!    Issue unlock/80, unlock/10 and expect `FFh` at all five locations.
//! 4. From Idle, a lone 30h at a sector address leaves data intact.
//!    U1:AA, U2:00, U2:55, U1:A0, then target:69 programs 69h on the
//!    reference parser. Unlock/B0 has no effect on a 64 KiB array.
//!
//! ## Known unknowns
//!
//! - U-2656 — Malformed sequence recovery, nonstandard aliases and ID
//!   mirrors per chip. Keep reference-valid sequences and ignore unsupported
//!   opcodes safely.
//! - U-2657 — Chip-specific busy lengths, polling bits and 128 KiB physical
//!   sector geometry. Keep immediate completion and modeled geometry by
//!   default.
//!
//! ## References
//!
//! 1. [GBATEK](https://problemkaputt.de/gbatek.htm#gbacartbackupflashrom),
//!    `gbatek.htm:4110–4226`.
//! 2. [NanoBoyAdvance], `src/nba/src/hw/rom/backup/flash.cc:18–142` and
//!    `src/nba/include/nba/rom/rom.hh:199–209`.
//! 3. [mGBA], `src/gba/savedata.c:23–31,377–483,779–800`,
//!    `include/mgba/internal/gba/savedata.h:48–55`.
//! 4. [Mesen2], `Core/GBA/Cart/GbaFlash.h:44–157`.
//!
//! [NanoBoyAdvance]: https://github.com/nba-emu/NanoBoyAdvance/tree/55b5cf0ae3d929582ac5bfd486558173502b8354
//! [Mesen2]: https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2
//! [mGBA]: https://github.com/mgba-emu/mgba/tree/c63a312f61a6e48ba3d10b63aa6e9344f0f7801c

use top_state::{MemBlock, Pod};

use super::FlashId;

/// First unlock address, also the command address.
const U1: u32 = 0x0e00_5555;
/// Second unlock address.
const U2: u32 = 0x0e00_2aaa;
const BASE: u32 = 0x0e00_0000;
const BANK: usize = 0x1_0000;
const SECTOR: usize = 0x1000;

/// Command parser position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum FlashStage {
    #[default]
    Idle = 0,
    Unlock = 1,
    Command = 2,
    Program = 3,
    Bank = 4,
}

/// Volatile chip state. The array lives in the cartridge's backup block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Flash {
    #[id(1)]
    stage: FlashStage,
    #[id(2)]
    bank: u8,
    #[id(3)]
    id_mode: bool,
    #[id(4)]
    erase_armed: bool,
}

impl Flash {
    /// Reset selects bank 0, array reads and Idle with no erase armed
    /// (note 1).
    pub(super) const COLD: Self = Self {
        stage: FlashStage::Idle,
        bank: 0,
        id_mode: false,
        erase_armed: false,
    };

    pub(super) const fn valid(self, banks: u8) -> bool {
        self.bank < banks
    }

    fn index(self, address: u32) -> usize {
        usize::from(self.bank) * BANK + (address & 0xffff) as usize
    }

    /// Read a normalized `0E00xxxx` address. Reads leave the parser alone.
    pub(super) fn read(self, address: u32, id: FlashId, array: &MemBlock) -> u8 {
        match address & 0xffff {
            0 if self.id_mode => id.manufacturer,
            1 if self.id_mode => id.device,
            _ => array.get(self.index(address)).unwrap_or(0xff),
        }
    }

    /// Feed one write. Program and erase commit immediately (U-2657).
    pub(super) fn write(&mut self, address: u32, value: u8, banks: u8, array: &mut MemBlock) {
        match self.stage {
            FlashStage::Idle => {
                if address == U1 && value == 0xaa {
                    self.stage = FlashStage::Unlock;
                }
            }
            FlashStage::Unlock => {
                if address == U2 && value == 0x55 {
                    self.stage = FlashStage::Command;
                }
            }
            FlashStage::Command => self.command(address, value, banks, array),
            FlashStage::Program => {
                let _ = array.set(self.index(address), value);
                self.stage = FlashStage::Idle;
            }
            FlashStage::Bank => {
                if address == BASE {
                    self.bank = value & 1;
                }
                self.stage = FlashStage::Idle;
            }
        }
    }

    fn command(&mut self, address: u32, value: u8, banks: u8, array: &mut MemBlock) {
        let sector = address & !0xf000 == BASE;
        if self.erase_armed && value == 0x30 && sector {
            let _ = array.fill(self.index(address), SECTOR, 0xff);
            self.erase_armed = false;
            self.stage = FlashStage::Idle;
            return;
        }
        // A write elsewhere keeps the chip waiting for its command.
        if address != U1 {
            return;
        }
        self.stage = FlashStage::Idle;
        match value {
            0x90 => self.id_mode = true,
            0xf0 => self.id_mode = false,
            0x80 => self.erase_armed = true,
            0x10 => {
                if self.erase_armed {
                    let _ = array.fill(0, array.len(), 0xff);
                    self.erase_armed = false;
                }
            }
            0xa0 => self.stage = FlashStage::Program,
            0xb0 if banks > 1 => self.stage = FlashStage::Bank,
            // Unsupported opcodes change nothing (U-2656).
            _ => {}
        }
    }
}
