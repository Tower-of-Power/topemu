// SPDX-License-Identifier: MPL-2.0
//! Sega mapper latches, cartridge RAM and explicit/hash-selected boards (system §2.3). Citations refer to the numbered references in `crates/top-core/src/sms/mod.rs`.
//!
//! #### 2.3 Sega mapper and cartridge RAM
//!
//! The three write-only page latches are $FFFD (slot 0 after its fixed KiB), $FFFE (slot 1) and $FFFF (slot 2). $FFFC selects RAM and, on a shift-capable board, page group. The documented 315-5235 reset control is zero and initial pages are 0, 1, 2. The 315-5208 reset is unverified. SRAM capability of the 512 KiB 315-5365 remains open. \[5], “Registers”, \[6], [U-0456] (single-source for 315-5235, unknown for the other reset/capability).
//!
//! | $FFFC bits | Behaviour |
//! |---|---|
//! | 1–0 | On the shift-capable 512 KiB board, values 0, 1, 2, 3 select offsets 0, 24, 16, 8 pages respectively. Changing only control leaves the old shift active. The next write to any page register applies the pending shift to all slots together, leaving $0000–$03FF fixed. GPGX updates slot 2 earlier. \[5], “ROM bank shifting”, `ref: Genesis-Plus-GX@2499cd3:core/cart_hw/sms_cart.c:1394-1397,1420-1423` (single-source each). Demo uses shifting only at exactly 512 KiB on its generic board, zero shift otherwise. |
//! | 2 | Selects one of two 16 KiB SRAM banks for slot 2 only. The upper CPU window always uses SRAM bank zero. \[5], “RAM mapping” (single-source) |
//! | 3 | SRAM aperture at $8000–$BFFF replaces slot 2 ROM while set. ROM page selection is retained. \[5], “RAM mapping” (single-source) |
//! | 4 | Enables cartridge SRAM at $C000–$FFFF. The documented warning concerns electrical contention with console WRAM. \[5], “RAM mapping”, [U-0456] (single-source) |
//! | 5–7 | Bits 5–6 unused. Bit 7 enables writes on certain development media. Demo ROM is immutable. \[5], “Registers” and “ROM Write” (single-source) |
//!
//! **Demo bus contract.** The generic Sega profile supplies 32 KiB of battery SRAM, filled with $FF on first use or restored from its saved contents. A declared board can specify absent SRAM, 8, 16 or 32 KiB. Mirror SRAM byte offsets modulo the installed size, including across both banks on small chips. These defaults and the contention result below are project choices. Evidence for independent WRAM storage and selected-cartridge mapper strobes: `ref: mame@14a711c:src/mame/sega/sms_m.cpp:530-631` (single-source), [U-0441], [U-0456].
//!
//! * On SMS2 the cartridge participates only with $3E bit 6 clear. On GG it always participates. With cartridge deselected there are no cartridge reads, writes or mapper strobes. With BIOS absent and no selected medium, $0000–$BFFF reads $FF.
//! * In slot 2, a selected cartridge with control bit 3 set directs reads/writes to its selected SRAM bank. Without fitted SRAM that aperture reads $FF and drops writes. With bit 3 clear it reads the selected ROM page and drops writes.
//! * In $C000–$FFFF select internal WRAM if $3E bit 4 is clear. Independently select SRAM bank zero if the cart participates, has SRAM and mapper control bit 4 is set. With a single responder, read/write that RAM. With neither, read $FF and drop the storage write. With both, read WRAM and store the byte in both RAMs. This deterministic read priority models an unresolved electrical case.
//! * At every write, determine storage responders from the **pre-write** state. Store once in each, then latch the value in the selected cartridge only at the four exact addresses $FFFC–$FFFF. This also applies when neither RAM responded. Reads there follow the upper-window rule. Writes at $DFFC–$DFFF can update RAM but never strobe the mapper. WRAM mirrors every 8 KiB, while a 16 KiB SRAM bank distinguishes those two address ranges.
//!
//! #### Other boards (explicit or hash-selected)
//!
//! | Board | Windows, writes and evidence |
//! |---|---|
//! | Codemasters | Three switchable 16 KiB pages, initial 0/1/0. \[5] describes writes throughout each slot, including slot 0, where \[1] §2 described a fixed lower 32 KiB (single-source accounts). Demo override uses full-slot writes, including the first KiB. On the 8 KiB SRAM board, a slot 1 write with bit 7 set enables SRAM while preserving the previous slot 1 page. Clearing it selects a new page using low seven bits. The ROM-only profile uses all eight bits. While enabled, $A000–$BFFF reads/writes SRAM and a write there does not change slot 2. $8000–$9FFF still selects slot 2 on writes. MAME preserves slot 1 on enable but uses exact register addresses, while ares changes slot 1 on enable. \[5], `ref: ares@99a40a4:ares/ms/cartridge/board/codemasters.cpp:18-58`, `ref: mame@14a711c:src/devices/bus/sega8/rom.cpp:346-351,799-827`, [U-0457] (consensus for reset, unknown for write decode and enable side effects) |
//! | Korean A / B | A fixes pages 0/1 and changes slot 2. Select exact $A000 and initial page 2 provisionally (MAME). ares starts slot 2 at page 0 and accepts the $A000–$BFFF window. B uses $4000 and $8000 for slots 1 and 2 and also accepts Sega $FFFC–$FFFF strobes. `ref: mame@14a711c:src/devices/bus/sega8/rom.cpp:389-394,1002-1011`, `ref: ares@99a40a4:ares/ms/cartridge/board/korea.cpp:15-30`, `ref: Genesis-Plus-GX@2499cd3:core/cart_hw/sms_cart.c:2241-2273` (single-source per variant) |
//! | MSX/Zemina and Nemesis | Six 8 KiB windows. Provisionally start with consecutive pages 0–5 as in MAME. ares instead starts the four switchable windows at pages 0–3. Writes at $0000, $0001, $0002, $0003 select the windows starting at $8000, $A000, $4000, $6000 respectively. Nemesis fixes the first window at the final page. Nemesis 2 uses the ordinary layout. \[5], `ref: mame@14a711c:src/devices/bus/sega8/rom.cpp:353-372,881-906`, `ref: ares@99a40a4:ares/ms/cartridge/board/zemina.cpp:18-44` (consensus for window layout, single-source per reset model) |
//! | 4-Pak | Start with 16 KiB pages 0/1/2. Writes to $3FFE and $7FFF select slots 0 and 1. Slot 2 uses the last $BFFF byte plus the contribution of bits 5–4 of the $3FFE byte (0, 16, 32 or 48 pages). Recalculate it on either $3FFE or $BFFF. The stored contributions start at zero in ares. `ref: ares@99a40a4:ares/ms/cartridge/board/pak4.cpp:19-45`, [U-0446] (single-source) |
//! | Janggun | First 16 KiB fixed. Four 8 KiB windows begin at $4000/$6000/$8000/$A000, each selected at its base with low six bits. $FFFE/$FFFF select 16 KiB pairs at $4000/$8000 and also reach enabled WRAM. Reports differ on byte reversal for both single- and paired-window writes. \[5], [U-0446] (single-source for published map, unknown for reversal) |
//! | Hi-Com | $FFFF selects a 32 KiB bank for $0000–$7FFF. Provisional selection wraps modulo the number of 32 KiB banks for complete-bank images, page zero at start. Use $FF for missing bytes and $8000–$BFFF. For a partial final bank use the rounded-up bank count and return $FF beyond the payload. MAME instead exposes the first 16 KiB of the image in that last window. `ref: mame@14a711c:src/devices/bus/sega8/rom.cpp:981-993`, `ref: ares@99a40a4:ares/ms/cartridge/board/hicom.cpp:13-28` (single-source each) |
//! | GG 93C46 | Sega page registers plus serial interface at $8000. Writes present chip select, clock, data-in on bits 2, 1, 0. For the explicit profile use $FFFC bit 3 as the window enable and bit 7 to reset the interface. On reads return select on bit 2, one on bit 1, data-out on bit 0 and zero above. `MiSTer` also responds while chip select is active and returns the previous write's upper bits. [U-0459] (unknown for disputed read gate and bus bits) |
//!
//!
//! [U-0441]: archived source
//! [U-0446]: archived source
//! [U-0456]: archived source
//! [U-0457]: archived source
//! [U-0459]: archived source
use top_state::pod_struct;

use super::{Board, SgWiring};

pub(super) const PAGE_SIZE: usize = 0x4000;
const PAGE_MASK: usize = PAGE_SIZE - 1;

/// Connected Sega page bits, plus the 512 KiB board's deferred page shift.
/// Eight bits are the demo's compatibility extension.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum SegaWiring {
    Pages3 = 1,
    Pages5,
    Pages5Shift,
    Pages6,
    Pages8,
}

impl SegaWiring {
    pub(super) const fn for_payload(bytes: u64) -> Self {
        match bytes {
            0..=0x2_0000 => Self::Pages3,
            0x8_0000 => Self::Pages5Shift,
            0x2_0001..=0x7_ffff => Self::Pages5,
            0x8_0001..=0x10_0000 => Self::Pages6,
            _ => Self::Pages8,
        }
    }

    pub(super) const fn mask(self) -> u8 {
        match self {
            Self::Pages3 => 0x07,
            Self::Pages5 | Self::Pages5Shift => 0x1f,
            Self::Pages6 => 0x3f,
            Self::Pages8 => 0xff,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mapper {
    Linear,
    Sega(SegaWiring),
    Codemasters,
    Korean,
    Msx,
    Nemesis,
    FourPak,
    HiCom,
    Sg(SgWiring, bool),
    SgPaged(SegaWiring),
}

/// The pending shift is encoded in the control byte. The applied shift
/// changes only on a write to one of the three page registers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Latches {
    control: u8,
    pages: [u8; 3],
    shift: u8,
}

pod_struct!(Latches { 1 => control: u8, 2 => pages: [u8; 3], 3 => shift: u8 });

impl Latches {
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            control: 0,
            pages: [0, 1, 2],
            shift: 0,
        }
    }

    pub(super) const fn reset(mapper: Mapper) -> Self {
        let mut state = Self::power_on();
        match mapper {
            Mapper::Codemasters | Mapper::FourPak => state.pages[2] = 0,
            Mapper::Msx | Mapper::Nemesis => {
                state.pages = [2, 3, 4];
                state.shift = 5;
            }
            _ => {}
        }
        state
    }

    // The existing scalar fields also hold the non-Sega latches. The board
    // identity determines their interpretation. MSX uses the shift byte as
    // its fourth page and 4-Pak uses control to mark a slot 2 recomputation.
    pub(super) fn write(&mut self, mapper: Mapper, sram: bool, address: u16, value: u8) {
        match (mapper, address) {
            (Mapper::Sega(wiring), _) | (Mapper::SgPaged(wiring), 0xfffd..=0xffff) => {
                self.strobe(wiring, address, value);
            }
            (Mapper::Codemasters, 0x0000..=0x3fff) | (Mapper::HiCom, 0xffff) => {
                self.pages[0] = value;
            }
            (Mapper::Codemasters, 0x4000..=0x7fff) => {
                self.control = u8::from(sram && value & 0x80 != 0);
                if self.control == 0 {
                    self.pages[1] = if sram { value & 0x7f } else { value };
                }
            }
            (Mapper::Codemasters, 0x8000..=0xbfff) if !self.codemasters_ram(address) => {
                self.pages[2] = value;
            }
            (Mapper::Korean, 0xa000) | (Mapper::Msx | Mapper::Nemesis, 0x0000) => {
                self.pages[2] = value;
            }
            (Mapper::Msx | Mapper::Nemesis, 0x0001) => self.shift = value,
            (Mapper::Msx | Mapper::Nemesis, 0x0002..=0x0003) => {
                self.pages[usize::from(address - 2)] = value;
            }
            (Mapper::FourPak, 0x3ffe) => {
                self.pages[0] = value;
                self.control = 1;
            }
            (Mapper::FourPak, 0x7fff) => self.pages[1] = value,
            (Mapper::FourPak, 0xbfff) => {
                self.pages[2] = value;
                self.control = 1;
            }
            _ => {}
        }
    }

    pub(super) const fn codemasters_ram(self, address: u16) -> bool {
        self.control != 0 && address >= 0xa000 && address < 0xc000
    }

    pub(super) fn mapped_offset(
        self,
        mapper: Mapper,
        address: u16,
        len: usize,
        wrap_mask: usize,
    ) -> usize {
        const SMALL_PAGE: usize = PAGE_SIZE / 2;
        const LARGE_PAGE: usize = PAGE_SIZE * 2;
        let offset = usize::from(address);
        let slot = offset / PAGE_SIZE;
        match mapper {
            Mapper::Sg(SgWiring::SplitRom, _) if len <= 0x4000 => match offset {
                0..=0x7fff => offset % 0x2000,
                0x8000..=0x9fff => offset - 0x6000,
                _ => len,
            },
            Mapper::Sg(..) | Mapper::Linear => offset,
            Mapper::Sega(wiring) | Mapper::SgPaged(wiring) => {
                self.rom_offset(wiring, address, wrap_mask)
            }
            Mapper::Codemasters | Mapper::Korean => {
                (usize::from(self.pages[slot]) & wrap_mask) * PAGE_SIZE + offset % PAGE_SIZE
            }
            Mapper::FourPak => {
                let page = if slot != 2 {
                    usize::from(self.pages[slot])
                } else if self.control == 0 {
                    2
                } else {
                    usize::from(self.pages[2]) + usize::from(self.pages[0] & 0x30)
                };
                (page & wrap_mask) * PAGE_SIZE + offset % PAGE_SIZE
            }
            Mapper::Msx | Mapper::Nemesis => {
                let page = match offset / SMALL_PAGE {
                    0 if mapper == Mapper::Nemesis => len.div_ceil(SMALL_PAGE).saturating_sub(1),
                    0 => 0,
                    1 => 1,
                    5 => usize::from(self.shift),
                    window => usize::from(self.pages[window - 2]),
                };
                (page & wrap_mask) * SMALL_PAGE + offset % SMALL_PAGE
            }
            Mapper::HiCom if offset < LARGE_PAGE => {
                let banks = len.div_ceil(LARGE_PAGE).max(1);
                (usize::from(self.pages[0]) % banks) * LARGE_PAGE + offset
            }
            Mapper::HiCom => len,
        }
    }

    #[must_use]
    pub fn valid_for(self, board: Board) -> bool {
        match board.mapper() {
            Mapper::Linear | Mapper::Sg(..) => self == Self::power_on(),
            Mapper::SgPaged(_) => self.shift == 0 && self.control == 0,
            Mapper::Sega(SegaWiring::Pages5Shift) => matches!(self.shift, 0 | 8 | 16 | 24),
            Mapper::Sega(_) => self.shift == 0,
            Mapper::Codemasters => {
                let ram = board.geometry().is_some();
                self.control <= u8::from(ram) && (!ram || self.pages[1] < 0x80) && self.shift == 0
            }
            Mapper::Msx | Mapper::Nemesis => self.control == 0,
            Mapper::Korean => self.control == 0 && self.pages[..2] == [0, 1] && self.shift == 0,
            Mapper::FourPak => {
                self.shift == 0
                    && (self.control == 1
                        || (self.control == 0 && self.pages[0] == 0 && self.pages[2] == 0))
            }
            Mapper::HiCom => self.control == 0 && self.pages[1..] == [1, 2] && self.shift == 0,
        }
    }

    pub(super) fn strobe(&mut self, wiring: SegaWiring, address: u16, value: u8) {
        match address {
            0xfffc => self.control = value,
            0xfffd..=0xffff => {
                self.pages[usize::from(address - 0xfffd)] = value;
                if wiring == SegaWiring::Pages5Shift {
                    self.shift = [0, 24, 16, 8][usize::from(self.control & 3)];
                }
            }
            _ => {}
        }
    }

    pub(super) const fn slot_two_ram(self) -> bool {
        self.control & 8 != 0
    }

    pub(super) const fn upper_ram(self) -> bool {
        self.control & 16 != 0
    }

    pub(super) const fn slot_two_offset(self, address: u16) -> usize {
        let bank = ((self.control >> 2) & 1) as usize;
        bank * PAGE_SIZE + (address as usize & PAGE_MASK)
    }

    pub(super) fn rom_offset(self, wiring: SegaWiring, address: u16, wrap_mask: usize) -> usize {
        let offset = usize::from(address);
        if offset < 0x0400 {
            return offset;
        }
        let page = self.pages[offset / PAGE_SIZE].wrapping_add(self.shift) & wiring.mask();
        (usize::from(page) & wrap_mask) * PAGE_SIZE + (offset & PAGE_MASK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sms::BoardChoice;

    #[test]
    fn cartridge_latches_reject_impossible_extended_mapper_state() {
        for key in [
            "sms-codemasters",
            "sms-codemasters-sram",
            "sms-korean",
            "sms-msx",
            "sms-nemesis",
            "sms-4-pak",
            "sms-hi-com",
        ] {
            let board = BoardChoice::parse_key(key).unwrap().select(0x10000).board;
            let good = Latches::reset(board.mapper());
            assert!(good.valid_for(board), "{key} power-on");
            let mut bad = good;
            bad.control = 0xff;
            assert!(!bad.valid_for(board), "{key} control");
        }
    }
}
