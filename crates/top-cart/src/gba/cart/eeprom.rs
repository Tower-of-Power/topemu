// SPDX-License-Identifier: MPL-2.0
//! Game Pak serial EEPROM (9853 / 9854, 512 B / 8 KiB).
//!
//! ## Used in
//!
//! EEPROM-equipped GBA boards, including Super Mario Advance and Boktai.
//!
//! ## Overview
//!
//! The cart decodes a ROM-space chip select, with one serial bit on D0 per
//! halfword beat. This is a fixed protocol with eight-byte blocks. The clock
//! for write completion is elapsed GBA master cycles. \[1]\[2]
//!
//! ## Register / port map
//!
//! | Board ROM size | WS2 CPU address for one serial bit |
//! |---|---|
//! | At most 16 MiB | 0D000000–0DFFFFFF |
//! | Greater than 16 MiB | 0DFFFF00–0DFFFFFF |
//! | Stable address across both layouts | 0DFFFF00 |
//!
//! ## Behaviour and quirks
//!
//! 1. **Bus and DMA (documented, with NanoBoyAdvance divergences, \[1]\[3]\[4]).**
//!    Use DMA3, 16-bit transfers, with one bit per halfword in bit 0.
//!    The canonical burst increments addresses on both ends with WS2 set
//!    by software to 8/8 waits. Write-ready polling uses CPU LDRH at
//!    0DFFFF00h. The
//!    selected EEPROM aperture wins over ROM. Physically documented selection
//!    is WS2, but NanoBoyAdvance decodes the aperture after removing the
//!    wait-state window number, so offsets alias in WS0 and WS1 on its model.
//!    Mesen2 confines EEPROM to WS2. Use NanoBoyAdvance aliases for the
//!    baseline, with the same device state as WS2. It also consumes bits on
//!    CPU accesses, supplies zero on unused data lanes, and consumes two
//!    bits for a word read/write (low halfword first). Mesen2 supplies CPU
//!    open bus on unused lanes. Physical framing and lane details are
//!    U-2658.
//! 2. **Serial states (documented, with NanoBoyAdvance implementation
//!    contract, \[1]\[2]).** Transmit the fields left to right, MSB first
//!    for address and each payload byte. The large device clocks 14 address
//!    bits but uses only the low 10. Normal software sends zero for the high
//!    four. Convert a block number into an array offset by multiplying by 8.
//!
//!    | Stage | Input or output | Next stage |
//!    |---|---|---|
//!    | Command | Two written bits 11 / 10 | Receive address for read / write |
//!    | Command | Two written bits 00 / 01 | Discard pair, wait for a new command |
//!    | Receive address | 6 / 14 written bits | Receive stop for read, receive payload for write |
//!    | Receive payload | 64 written bits in increasing byte order | Receive stop for write |
//!    | Receive stop for read | One written bit, normally 0 | Four dummy reads, then 64 payload reads |
//!    | Receive stop for write | One written bit, normally 0 | Busy for 101,400 master cycles |
//!    | Read reply | Four zeros, then the 64 payload bits | Return to command after the last bit |
//!    | Busy | Reads return 0 and writes are ignored | Command once timer expires |
//!    | Any other read outside the reply | Return 1 | No state change |
//!
//!    Writes during a read reply are ignored. The baseline accepts either
//!    stop bit and replaces the old bytes as the payload comes in. It clears
//!    the old block when the write address is complete, then fills bits in
//!    serial order. There is no separate erase command. The first cycle with
//!    elapsed time at least 101,400 after the stop beat is ready. GBATEK
//!    reports about 108,368 cycles (roughly 6.5 ms) and mGBA uses 115,000.
//! 3. **Width evidence (single-source NanoBoyAdvance, \[2]\[4]; TopEmu
//!    policy, ADR-0034 D6).** Only explicit configuration or the catalog
//!    fixes the address width. The length of a DMA3 command to the aperture
//!    is diagnostic evidence: 9 (read request) or 73 (write) indicates 6
//!    bits, 17 or 81 indicates 14 bits. A 68-beat readback or a CPU poll
//!    conveys no width. NanoBoyAdvance applies the hint to resize
//!    provisional backing. TopEmu never does: an unresolved device has no
//!    backing, reads return 1 and writes are ignored.
//!
//! ## Independent test vectors
//!
//! 1. An EEPROM-equipped 16 MiB image selects the device at 0D000000h.
//!    An image of 16 MiB + 2 bytes only selects it from 0DFFFF00h.
//!    In the baseline, the latter also selects at 09FFFF00h / 0BFFFF00h.
//! 2. On the small chip, start with FF-filled backing and write a 73-beat
//!    command: 10, address 101011, bytes 80 01 A5 5A 12 34 00 FF, stop 0.
//!    Offset 158h contains those eight bytes. A poll at stop+101,399
//!    cycles yields 0 and one at stop+101,400 yields 1. Then send
//!    11 101011 0. Read four zeros, then 10000000, 00000001, 10100101,
//!    01011010, 00010010, 00110100, 00000000, 11111111. The next read is 1.
//! 3. On the large chip, issue a 17-beat read request with
//!    address bits 00000100000001. The first payload byte comes from
//!    0808h. Seeding it with 96h yields 10010110 after the four dummy bits.
//!    The same low ten bits with nonzero upper four alias the same block.
//! 4. During a write busy window, serial 11 does not begin a read. After
//!    completion, an isolated 01 is discarded and a subsequent proper
//!    read request starts normally.
//!
//! ## Known unknowns
//!
//! - U-2658 — Physical select/bus lane behavior outside WS2 and on split
//!   or interrupted bursts, and how an incomplete write affects on-chip data.
//!   Use the reference bit-level and timing contracts pending measurements.
//!
//! ## References
//!
//! 1. [GBATEK](https://problemkaputt.de/gbatek.htm#gbacartbackupeeprom),
//!    `gbatek.htm:4022–4104`.
//! 2. [NanoBoyAdvance], `src/nba/src/hw/rom/backup/eeprom.cc:10–159`.
//! 3. [Mesen2], `Core/GBA/Cart/GbaCart.cpp:46–54,110–123` (WS2 decode
//!    and unused bits) and [mGBA], `src/gba/savedata.c:23–31,507–581` (timing).
//! 4. [NanoBoyAdvance], `src/nba/include/nba/rom/rom.hh:35–46,118–218`,
//!    `src/nba/src/bus/bus.cc:143–157,244–259` and
//!    `src/nba/src/hw/dma/dma.cc:371–384`.
//!
//! [NanoBoyAdvance]: https://github.com/nba-emu/NanoBoyAdvance/tree/55b5cf0ae3d929582ac5bfd486558173502b8354
//! [Mesen2]: https://github.com/SourMesen/Mesen2/tree/b9fa69ddc6d0a331fb103fdb5eef6904305703c2
//! [mGBA]: https://github.com/mgba-emu/mgba/tree/c63a312f61a6e48ba3d10b63aa6e9344f0f7801c

use top_state::{MemBlock, Pod};
use top_time::{GbaCut, GbaTimebase};

/// Write completion time in master cycles from the stop beat.
const BUSY_CYCLES: u64 = 101_400;
const DUMMY_BITS: u8 = 4;
const PAYLOAD_BITS: u8 = 64;

/// Position in the serial transaction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum EepromStage {
    /// Waiting for the first command bit.
    #[default]
    Command = 0,
    /// Waiting for the second command bit.
    Select = 1,
    Address = 2,
    Payload = 3,
    StopRead = 4,
    StopWrite = 5,
    Reply = 6,
    Busy = 7,
}

/// Serial protocol state. The blocks live in the cartridge's backup block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Eeprom {
    #[id(1)]
    stage: EepromStage,
    #[id(2)]
    first: bool,
    #[id(3)]
    read_request: bool,
    #[id(4)]
    bits: u8,
    #[id(5)]
    address: u16,
    #[id(6)]
    busy_until: u64,
}

impl Eeprom {
    /// Serial interface at power-on: waiting for a command, with no transfer
    /// and no write in progress (note 2).
    pub(super) const COLD: Self = Self {
        stage: EepromStage::Command,
        first: false,
        read_request: false,
        bits: 0,
        address: 0,
        busy_until: 0,
    };

    pub(super) const fn valid(&self) -> bool {
        let limit = match self.stage {
            EepromStage::Address => 14,
            EepromStage::Payload => PAYLOAD_BITS,
            EepromStage::Reply => DUMMY_BITS + PAYLOAD_BITS,
            _ => u8::MAX,
        };
        // The address keeps at most ten significant bits once complete.
        self.bits < limit && self.address < 0x4000
    }

    pub(super) const fn deadline(&self) -> Option<GbaCut> {
        match self.stage {
            EepromStage::Busy => Some(GbaCut::new(self.busy_until)),
            _ => None,
        }
    }

    /// Finish a write whose busy window has elapsed.
    pub(super) fn settle(&mut self, at: GbaCut) {
        if self.stage == EepromStage::Busy && at.edge() >= self.busy_until {
            *self = Self::COLD;
        }
    }

    /// Abandon a transaction. A write already in progress keeps running.
    pub(super) fn reset(&mut self) {
        if self.stage != EepromStage::Busy {
            *self = Self::COLD;
        }
    }

    fn offset(&self, bit: u8) -> usize {
        usize::from(self.address & 0x3ff) * 8 + usize::from(bit / 8)
    }

    /// The level a read would see, without consuming a reply bit.
    pub(super) fn peek(&self, blocks: &MemBlock) -> u16 {
        match self.stage {
            EepromStage::Busy => 0,
            EepromStage::Reply => match self.bits.checked_sub(DUMMY_BITS) {
                Some(bit) => {
                    let byte = blocks.get(self.offset(bit)).unwrap_or(0xff);
                    u16::from(byte >> (7 - bit % 8) & 1)
                }
                None => 0,
            },
            _ => 1,
        }
    }

    pub(super) fn read(&mut self, blocks: &MemBlock) -> u16 {
        let level = self.peek(blocks);
        if self.stage == EepromStage::Reply {
            self.bits += 1;
            if self.bits == DUMMY_BITS + PAYLOAD_BITS {
                self.stage = EepromStage::Command;
                self.bits = 0;
            }
        }
        level
    }

    pub(super) fn write(&mut self, at: GbaCut, bit: bool, width: u8, blocks: &mut MemBlock) {
        match self.stage {
            EepromStage::Command => {
                self.first = bit;
                self.stage = EepromStage::Select;
            }
            EepromStage::Select => {
                if self.first {
                    self.read_request = bit;
                    self.stage = EepromStage::Address;
                    self.address = 0;
                    self.bits = 0;
                } else {
                    self.stage = EepromStage::Command;
                }
            }
            EepromStage::Address => {
                self.address = self.address << 1 | u16::from(bit);
                self.bits += 1;
                if self.bits >= width {
                    self.address &= 0x3ff;
                    self.bits = 0;
                    if self.read_request {
                        self.stage = EepromStage::StopRead;
                    } else {
                        let _ = blocks.fill(self.offset(0), 8, 0);
                        self.stage = EepromStage::Payload;
                    }
                }
            }
            EepromStage::Payload => {
                let offset = self.offset(self.bits);
                if bit && let Some(byte) = blocks.get(offset) {
                    let _ = blocks.set(offset, byte | 0x80 >> (self.bits % 8));
                }
                self.bits += 1;
                if self.bits == PAYLOAD_BITS {
                    self.bits = 0;
                    self.stage = EepromStage::StopWrite;
                }
            }
            // Either stop bit is accepted.
            EepromStage::StopRead => {
                self.bits = 0;
                self.stage = EepromStage::Reply;
            }
            EepromStage::StopWrite => {
                self.busy_until = at
                    .edge()
                    .saturating_add(BUSY_CYCLES * GbaTimebase::MASTER_CYCLE);
                self.stage = EepromStage::Busy;
            }
            EepromStage::Reply | EepromStage::Busy => {}
        }
    }
}
