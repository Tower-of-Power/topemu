// SPDX-License-Identifier: MPL-2.0
//! Jaguar CD storage — `93C46`, `AT29C010` and `Am29F010`.
//!
//! # Used in
//!
//! The Jaguar CD adapter and the optional Memory Track pass-through cartridge.
//!
//! # Overview
//!
//! Butch exposes the unit EEPROM's Microwire pins. The Memory Track
//! has separate program ROM and 128 KiB flash. The guest runs the supplied
//! cartridge ROM and issues physical flash commands. Both chips use deadlines
//! on the board's Jaguar tick grid for self-timed operations.
//!
//! # Register / port map
//!
//! ```text
//! Address                   Access   Function
//! DFFF2C (longword bits)     R/W      W: CS# 0, SK 1, DI 2; R: DO 3
//! 800000 + 4n (upper word)  R/W      Flash byte n in bits 7:0
//! 815554 / 80AAA8           W        Flash unlock addresses (AA / 55)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. Active-low EEPROM select follows Butch note 10. Only rising SK
//!    while selected clocks DI. The unit keeps its own 16-bit 93C46 array
//!    and write-enable latch through console and mechanism resets. Blank
//!    cells read all ones and the host can supply an initial image. \[1]\[2]
//! 2. CD ROM select takes priority in its window. When pass-through is
//!    selected, 16-bit ROMWIDTH selects the flash window and other widths
//!    expose the cartridge ROM. This width selection and unused-lane
//!    readback are provisional (U-2866). \[1]
//! 3. AT29C010 loads a 128-byte page with a 150 µs inter-byte timeout,
//!    followed by a 10 ms erase/program interval. The guest supplies a
//!    whole page. Unloaded positions in a short page are erased in this
//!    model. Writes to another page during a load are ignored. ID entry
//!    and exit each take 10 ms. \[1]\[3]
//! 4. `Am29F010` programs bits from one to zero in 14 µs and erases a 16 KiB
//!    sector or the chip in 1 s. Busy reads complement DQ7 and toggle DQ6
//!    on each data-lane read. Atmel complements I/O7 of the last loaded
//!    byte during programming. These intervals are deterministic choices
//!    from the specifications. \[1]\[3]\[4]
//!
//! # Known unknowns
//!
//! - U-2865 — EEPROM signaling, factory data and ready/busy cycles.
//! - U-2866 — Physical flash selection, lanes and ROM-to-RAM handoff.
//!
//! # References
//!
//! 1. `crates/top-butch/src/lib.rs:285` (note 10) and `:316` (note 11).
//! 2. `crates/top-cart/src/microwire.rs:57` (EEPROM protocol and timing).
//! 3. Atmel, *AT29C010: 1-Megabit (128K × 8) 5-Volt Only CMOS Flash*,
//!    command, product ID and timing tables (Butch reference 10).
//! 4. AMD, *`Am29F010`: 1 Megabit (128 K × 8-Bit) CMOS 5.0 Volt-Only
//!    Uniform Sector Flash Memory*, command and status tables (Butch reference 11).

use top_cart::microwire::{Continuation, Eeprom, Part, Timing};
use top_state::{MemBlock, MemClass, MemId, Pod};

use super::{SaveImage, SaveKind, bus::Beat, cdunit::NVM_CHUNK};

const FLASH_LEN: usize = 0x2_0000;
const PAGE_LEN: usize = 128;
const SECTOR_LEN: usize = 0x4000;
const UNLOCK1: u32 = 0x5555;
const UNLOCK2: u32 = 0x2aaa;
const CS_N: u8 = 1;
const SK: u8 = 2;
const DI: u8 = 4;
const DO: u8 = 8;

/// Flash chip mounted on the Memory Track cartridge.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum MemoryTrack {
    At29c010 = 1,
    Am29f010 = 2,
}

impl MemoryTrack {
    /// Stable save namespace for this chip variant.
    #[must_use]
    pub const fn save_suffix(self) -> &'static str {
        match self {
            Self::At29c010 => "at29c010",
            Self::Am29f010 => "am29f010",
        }
    }

    const fn id(self) -> [u8; 2] {
        match self {
            Self::At29c010 => [0x1f, 0xd5],
            Self::Am29f010 => [0x01, 0x20],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Phase {
    #[default]
    Idle = 0,
    Unlock2 = 1,
    Command = 2,
    Program = 3,
    LoadPage = 4,
    ProgramPage = 5,
    ProgramByte = 6,
    EraseUnlock1 = 7,
    EraseUnlock2 = 8,
    EraseCommand = 9,
    EraseSector = 10,
    EraseChip = 11,
    EnterId = 12,
    ExitId = 13,
}

#[derive(Clone, Copy, Pod)]
struct FlashState {
    #[id(1)]
    phase: Phase,
    #[id(2)]
    product_id: bool,
    #[id(3)]
    deadline: Option<u64>,
    #[id(4)]
    address: u32,
    #[id(5)]
    data: u8,
    #[id(6)]
    toggle: bool,
    #[id(7)]
    page: [u8; PAGE_LEN],
    #[id(8)]
    generation: u64,
}

impl Default for FlashState {
    fn default() -> Self {
        Self {
            phase: Phase::Idle,
            product_id: false,
            deadline: None,
            address: 0,
            data: 0,
            toggle: false,
            page: [0xff; PAGE_LEN],
            generation: 0,
        }
    }
}

impl FlashState {
    fn valid_at(&self, part: MemoryTrack, cut: u64, rate: u64) -> bool {
        let max_micros = match (self.phase, part) {
            (Phase::LoadPage, MemoryTrack::At29c010) => 150,
            (Phase::ProgramPage | Phase::EnterId | Phase::ExitId, MemoryTrack::At29c010) => 10_000,
            (Phase::ProgramByte, MemoryTrack::Am29f010) => 14,
            (Phase::EraseSector | Phase::EraseChip, MemoryTrack::Am29f010) => 1_000_000,
            (
                Phase::EraseUnlock1 | Phase::EraseUnlock2 | Phase::EraseCommand,
                MemoryTrack::Am29f010,
            )
            | (Phase::Idle | Phase::Unlock2 | Phase::Command | Phase::Program, _) => 0,
            _ => return false,
        };
        (self.address as usize) < FLASH_LEN
            && (!self.toggle
                || matches!(
                    self.phase,
                    Phase::ProgramByte | Phase::EraseSector | Phase::EraseChip
                ))
            && match self.deadline {
                None => max_micros == 0,
                Some(at) => {
                    max_micros != 0
                        && at < u64::MAX
                        && at
                            .checked_sub(cut)
                            .is_some_and(|remaining| remaining <= ticks(rate, max_micros))
                }
            }
    }
}

fn ticks(rate: u64, micros: u64) -> u64 {
    // All intervals are at most one second on the stock Jaguar grid.
    u64::try_from((u128::from(rate) * u128::from(micros)).div_ceil(1_000_000)).unwrap_or(u64::MAX)
}

struct Flash {
    part: MemoryTrack,
    state: FlashState,
    rate: u64,
    memory: MemBlock,
}

impl Flash {
    fn new(part: MemoryTrack, rate: u64) -> Self {
        let mut memory = MemBlock::new(
            MemId {
                path: NVM_CHUNK.1,
                key: 17,
            },
            MemClass::Durable,
            FLASH_LEN,
        );
        let filled = memory.fill(0, FLASH_LEN, 0xff);
        debug_assert!(filled);
        Self {
            part,
            state: FlashState::default(),
            rate,
            memory,
        }
    }

    fn schedule(&mut self, phase: Phase, at: u64, micros: u64) {
        self.state.phase = phase;
        self.state.deadline = Some(
            at.saturating_add(ticks(self.rate, micros))
                .min(u64::MAX - 1),
        );
    }

    fn advance(&mut self, at: u64) {
        while let Some(due) = self.state.deadline.filter(|&due| due <= at) {
            let address = self.state.address as usize;
            let changed = match self.state.phase {
                Phase::LoadPage => {
                    self.schedule(Phase::ProgramPage, due, 10_000);
                    continue;
                }
                Phase::ProgramPage => {
                    let start = address & !(PAGE_LEN - 1);
                    let page = self.state.page;
                    self.replace(start, &page)
                }
                Phase::ProgramByte => {
                    let data = self.memory.bytes()[address] & self.state.data;
                    self.replace(address, &[data])
                }
                Phase::EraseSector => self.erase(address & !(SECTOR_LEN - 1), SECTOR_LEN),
                Phase::EraseChip => self.erase(0, FLASH_LEN),
                Phase::EnterId | Phase::ExitId => {
                    self.state.product_id = self.state.phase == Phase::EnterId;
                    false
                }
                _ => unreachable!("only timed flash operations have deadlines"),
            };
            self.state = FlashState {
                generation: self.state.generation.wrapping_add(u64::from(changed)),
                product_id: self.state.product_id,
                ..FlashState::default()
            };
        }
    }

    fn replace(&mut self, start: usize, bytes: &[u8]) -> bool {
        if self.memory.bytes()[start..start + bytes.len()] == *bytes {
            return false;
        }
        let written = self.memory.write(start, bytes);
        debug_assert!(written);
        true
    }

    fn erase(&mut self, start: usize, len: usize) -> bool {
        if self.memory.bytes()[start..start + len]
            .iter()
            .all(|&b| b == 0xff)
        {
            return false;
        }
        let written = self.memory.fill(start, len, 0xff);
        debug_assert!(written);
        true
    }

    fn read(&mut self, address: usize) -> u8 {
        let base = self.memory.bytes()[address];
        match self.state.phase {
            Phase::ProgramPage => (base & 0x7f) | (!self.state.data & 0x80),
            Phase::ProgramByte | Phase::EraseSector | Phase::EraseChip => {
                self.state.toggle = !self.state.toggle;
                let dq7 = if self.state.phase == Phase::ProgramByte {
                    !self.state.data & 0x80
                } else {
                    0
                };
                (base & 0x3f) | dq7 | (u8::from(self.state.toggle) << 6)
            }
            _ if self.state.product_id => self
                .part
                .id()
                .as_slice()
                .get(address)
                .copied()
                .unwrap_or(0xff),
            _ => base,
        }
    }

    fn write(&mut self, address: u32, data: u8, at: u64) {
        let atmel = self.part == MemoryTrack::At29c010;
        let phase = self.state.phase;
        if phase == Phase::LoadPage || (phase == Phase::Program && atmel) {
            if phase == Phase::Program
                || address as usize / PAGE_LEN == self.state.address as usize / PAGE_LEN
            {
                self.state.page[address as usize % PAGE_LEN] = data;
                self.state.address = address;
                self.state.data = data;
                self.schedule(Phase::LoadPage, at, 150);
            }
            return;
        }
        if self.state.deadline.is_some() {
            return;
        }
        if phase == Phase::Program {
            self.state.address = address;
            self.state.data = data;
            self.schedule(Phase::ProgramByte, at, 14);
            return;
        }

        self.state.phase = match (phase, address, data) {
            (_, _, 0xf0) if !atmel => {
                self.state.product_id = false;
                Phase::Idle
            }
            (Phase::Idle, UNLOCK1, 0xaa) => Phase::Unlock2,
            (Phase::Unlock2, UNLOCK2, 0x55) => Phase::Command,
            (Phase::Command, UNLOCK1, 0x90 | 0xf0) if atmel => {
                let mode = if data == 0x90 {
                    Phase::EnterId
                } else {
                    Phase::ExitId
                };
                self.schedule(mode, at, 10_000);
                return;
            }
            (Phase::Command, UNLOCK1, 0x90) => {
                self.state.product_id = true;
                Phase::Idle
            }
            (Phase::Command, UNLOCK1, 0xa0) if !self.state.product_id => Phase::Program,
            (Phase::Command, UNLOCK1, 0x80) if !atmel && !self.state.product_id => {
                Phase::EraseUnlock1
            }
            (Phase::EraseUnlock1, UNLOCK1, 0xaa) => Phase::EraseUnlock2,
            (Phase::EraseUnlock2, UNLOCK2, 0x55) => Phase::EraseCommand,
            (Phase::EraseCommand, UNLOCK1, 0x10) | (Phase::EraseCommand, _, 0x30) => {
                let phase = if data == 0x10 {
                    Phase::EraseChip
                } else {
                    Phase::EraseSector
                };
                self.state.address = address;
                self.schedule(phase, at, 1_000_000);
                return;
            }
            _ => Phase::Idle,
        };
    }

    fn access(&mut self, beat: Beat, offset: u32, write: bool, at: u64) -> u64 {
        self.advance(at);
        let mut packed = 0;
        for i in 0..beat.len {
            let byte = offset + u32::from(i);
            let data_lane = byte & 3 == 1;
            if write {
                if data_lane && beat.byte_enable & (0x80 >> i) != 0 {
                    self.write(byte / 4, beat.data[usize::from(i)], at);
                }
            } else {
                let value = match byte & 3 {
                    0 => 0,
                    1 => self.read((byte / 4) as usize),
                    _ => 0xff,
                };
                packed = (packed << 8) | u64::from(value);
            }
        }
        packed
    }
}

#[derive(Clone, Copy, Default, Pod)]
pub(super) struct NvmState {
    #[id(1)]
    eeprom: Continuation,
    #[id(2)]
    pins: u8,
    #[id(3)]
    flash: Option<FlashState>,
}

impl NvmState {
    pub fn valid_at(&self, part: Option<MemoryTrack>, cut: u64, rate: u64) -> bool {
        self.pins <= 7
            && self.eeprom.valid_at(
                Some(Part::C46),
                cut,
                Timing::from_ticks_per_second(rate).bulk,
            )
            && match (&self.flash, part) {
                (Some(flash), Some(part)) => flash.valid_at(part, cut, rate),
                (None, None) => true,
                _ => false,
            }
    }
}

pub(super) struct Nvm {
    pub eeprom: Eeprom,
    pins: u8,
    flash: Option<Flash>,
}

impl Nvm {
    pub fn new(part: Option<MemoryTrack>, rate: u64) -> Self {
        Self {
            eeprom: Eeprom::new(
                Part::C46,
                Timing::from_ticks_per_second(rate),
                MemId {
                    path: NVM_CHUNK.1,
                    key: 16,
                },
            ),
            pins: CS_N,
            flash: part.map(|part| Flash::new(part, rate)),
        }
    }

    pub fn reset(&mut self) {
        self.eeprom.select();
        self.pins = CS_N;
    }

    pub fn state(&self) -> NvmState {
        NvmState {
            eeprom: self.eeprom.continuation(),
            pins: self.pins,
            flash: self.flash.as_ref().map(|flash| flash.state),
        }
    }

    pub fn restore(&mut self, state: NvmState) {
        self.eeprom.restore(state.eeprom);
        self.pins = state.pins;
        if let (Some(flash), Some(saved)) = (&mut self.flash, state.flash) {
            flash.state = saved;
        }
    }

    pub fn deadline(&self) -> Option<u64> {
        self.eeprom
            .deadline()
            .into_iter()
            .chain(self.flash.as_ref().and_then(|flash| flash.state.deadline))
            .min()
    }

    pub fn advance(&mut self, at: u64) {
        self.eeprom.advance(at);
        if let Some(flash) = &mut self.flash {
            flash.advance(at);
        }
    }

    pub fn eeprom_register(&mut self, value: u8, mask: u8, write: bool, at: u64) -> u8 {
        self.eeprom.advance(at);
        if write && mask != 0 {
            let pins = value & (CS_N | SK | DI);
            if (self.pins ^ pins) & CS_N != 0 {
                self.eeprom.select();
            }
            if pins & CS_N == 0 && pins & SK != 0 && self.pins & SK == 0 {
                self.eeprom.clock(pins & DI != 0, at);
            }
            self.pins = pins;
        }
        let ready = self.pins & CS_N != 0 || self.eeprom.data_out();
        u8::from(ready) * DO
    }

    pub fn flash_access(&mut self, beat: Beat, offset: u32, write: bool, at: u64) -> Option<u64> {
        let flash = self.flash.as_mut()?;
        ((offset.checked_add(u32::from(beat.len))? as usize) <= FLASH_LEN * 4)
            .then(|| flash.access(beat, offset, write, at))
    }

    pub fn flash_memory(&self) -> Option<&MemBlock> {
        self.flash.as_ref().map(|flash| &flash.memory)
    }

    pub fn flash_memory_mut(&mut self) -> Option<&mut MemBlock> {
        self.flash.as_mut().map(|flash| &mut flash.memory)
    }

    pub fn save_image(&self, kind: SaveKind) -> Option<SaveImage<'_>> {
        let (generation, memory) = match kind {
            SaveKind::CdUnit => (self.eeprom.continuation().generation, &self.eeprom.memory),
            SaveKind::MemoryTrack => {
                let flash = self.flash.as_ref()?;
                (flash.state.generation, &flash.memory)
            }
            SaveKind::Cartridge => return None,
        };
        Some(SaveImage {
            generation,
            bytes: memory.bytes(),
        })
    }

    pub fn seed_save(&mut self, kind: SaveKind, bytes: &[u8]) -> bool {
        let memory = match kind {
            SaveKind::CdUnit => Some(&mut self.eeprom.memory),
            SaveKind::MemoryTrack => self.flash_memory_mut(),
            SaveKind::Cartridge => None,
        };
        memory.is_some_and(|memory| bytes.len() == memory.len() && memory.write(0, bytes))
    }
}
