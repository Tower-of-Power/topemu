// SPDX-License-Identifier: MPL-2.0
//! Fujitsu MBM29F016A SIMMs, cartridge FRAM and motherboard settings.
//!
//! # Register / port map
//! ```text
//! 06000000/06800000 program, four x8 chips per position
//! 04200000          data, two x8 chips, +88 selects one half of a pair
//! 03000001          odd FRAM bytes
//! 05001080          settings writes, +100 select, +200 status, +202 data
//! ```
//!
//! # Behaviour and quirks
//! 1. Unlock AA/555, 55/2AA then command/555 on each connected chip.
//!    90 reports 04/AD, A0 takes one data byte, 80 repeats unlock before
//!    30 sector or 10 chip erase. F0 exits identification. Poll D6 and
//!    erase D2 until the configured deadline. Program replaces a byte
//!    per the comparison model (single-source, U-5683).
//! 2. All readers share the same cells. Character, palette and audio read
//!    the array directly. PCM exchanges adjacent bytes. Missing pairs read FF.
//! 3. EEPROM reads latch the addressed word. The apparent erase port has
//!    no proven effect. FRAM is optional and has a separate save lifetime.
//!
//! # Known unknowns
//! U-5682 FRAM population, U-5683 polling and latency, U-5685 erase and busy.
//!
//! # References
//! - `docs/research/cps3/README.md:177–257,313–321` (single-source),
//!   MAME ec9abd86c6c9029f67e9cf4908ef5426b78d3eab,
//!   src/mame/capcom/cps3.cpp:1411–1536,1697–1746,2350–2380 and
//!   src/devices/machine/intelfsh.cpp:640–736,778–848,926–958.
//! - `docs/research/cps3/plan.md:121–154` and
//!   `crates/top-state/src/memory.rs:229–318` (patch format).

use crate::{Board, CLOCK, Error, block};
use alloc::{boxed::Box, vec::Vec};
use top_state::{MemBlock, MemClass, MemId, Pod, xxh64};

pub const CHIP_BYTES: usize = 2 * 1024 * 1024;
const SECTOR: usize = 65536;
const PARTS: usize = 40;
const PROGRAM: u8 = 8;
const SECTOR_ERASE: u8 = 9;
const CHIP_ERASE: u8 = 10;

pub struct Chip {
    /// Physical positions 1..=6, counting chips from zero in each.
    pub slot: u8,
    pub chip: u8,
    pub bytes: Box<[u8]>,
}

impl Chip {
    fn index(&self) -> Option<usize> {
        let n = usize::from(self.chip);
        match self.slot {
            1..=2 if n < 4 => Some(usize::from(self.slot - 1) * 4 + n),
            3..=6 if n < 8 => Some(8 + usize::from(self.slot - 3) * 8 + n),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Pod, PartialEq, Eq)]
struct Command {
    #[id(1)]
    mode: u8,
    #[id(2)]
    offset: u32,
    #[id(3)]
    value: u8,
    #[id(4)]
    toggle: bool,
    #[id(5)]
    due: u64,
}

impl Command {
    const IDLE: Self = Self {
        mode: 0,
        offset: 0,
        value: 0,
        toggle: false,
        due: 0,
    };

    fn write(&mut self, addr: u32, byte: u8, now: u64, delays: [u32; 3]) {
        if self.due != 0 {
            return;
        }
        let a = addr & 0x7ff;
        self.mode = match (self.mode, a, byte) {
            (4, _, _) => PROGRAM,
            (_, _, 0xf0) => 0,
            (0, 0x555, 0xaa) => 1,
            (1, 0x2aa, 0x55) => 2,
            (2, 0x555, 0x90) | (3, _, _) => 3,
            (2, 0x555, 0xa0) => 4,
            (2, 0x555, 0x80) => 5,
            (5, 0x555, 0xaa) => 6,
            (6, 0x2aa, 0x55) => 7,
            (7, _, 0x30) => SECTOR_ERASE,
            (7, 0x555, 0x10) => CHIP_ERASE,
            _ => 0,
        };
        if self.mode >= PROGRAM {
            self.offset = addr;
            self.value = byte;
            self.due = now + CLOCK * u64::from(delays[usize::from(self.mode - PROGRAM)]);
        }
    }
}

#[derive(Clone, Copy, Pod)]
pub struct FlashState {
    #[id(1)]
    commands: [Command; PARTS],
    #[id(2)]
    pub(super) latch: u16,
    #[id(3)]
    pub(super) next: u64,
}

impl FlashState {
    pub(super) fn valid(&self, population: u64, tick: u64, delays: [u32; 3]) -> bool {
        self.next == self.deadline()
            && self.commands.iter().enumerate().all(|(i, c)| {
                if population & (1 << i) == 0 {
                    return *c == Command::IDLE;
                }
                if c.mode < PROGRAM {
                    return c.due == 0 && !c.toggle && c.offset == 0 && c.value == 0;
                }
                c.mode <= CHIP_ERASE
                    && c.due != 0
                    && (c.mode != SECTOR_ERASE || c.value == 0x30)
                    && (c.mode != CHIP_ERASE || (c.value == 0x10 && c.offset & 0x7ff == 0x555))
                    && c.offset < 0x20_0000
                    && c.due >= tick
                    && c.due % CLOCK == 0
                    && c.due - tick < CLOCK * u64::from(delays[usize::from(c.mode - PROGRAM)])
            })
    }

    fn deadline(&self) -> u64 {
        self.commands
            .iter()
            .map(|c| c.due)
            .filter(|&t| t != 0)
            .min()
            .unwrap_or(u64::MAX)
    }
}

pub(super) struct Storage {
    /// Host invalidation only. Restore invalidates the exported patch too.
    pub(super) revision: u64,
    pub(super) regs: FlashState,
    pub(super) population: u64,
    pub(super) cells: MemBlock,
    pub(super) eeprom: MemBlock,
    pub(super) fram: Option<MemBlock>,
}

impl Storage {
    pub(super) fn new(mut chips: Vec<Chip>, fram: bool) -> Result<Self, Error> {
        if chips.len() > PARTS {
            return Err(Error::InvalidChip);
        }
        chips.sort_unstable_by_key(Chip::index);
        let mut population = 0_u64;
        let mut bytes = Vec::with_capacity(chips.len() * CHIP_BYTES);
        for chip in chips {
            let bit = 1 << chip.index().ok_or(Error::InvalidChip)?;
            if chip.bytes.len() != CHIP_BYTES {
                return Err(Error::InvalidChip);
            }
            if population & bit != 0 {
                return Err(Error::DuplicateChip);
            }
            population |= bit;
            bytes.extend_from_slice(&chip.bytes);
        }
        Ok(Self {
            revision: 0,
            regs: FlashState {
                commands: [Command::IDLE; PARTS],
                latch: 0,
                next: u64::MAX,
            },
            population,
            cells: MemBlock::media_backed(
                MemId {
                    path: [5, 0, 0, 0],
                    key: 1,
                },
                bytes.into_boxed_slice(),
            ),
            eeprom: block(5, 2, MemClass::Durable, 128),
            fram: fram.then(|| block(5, 3, MemClass::Durable, 512)),
        })
    }

    fn base(&self, index: usize) -> Option<usize> {
        let bit = 1_u64.checked_shl(u32::try_from(index).ok()?)?;
        (self.population & bit != 0)
            .then(|| (self.population & (bit - 1)).count_ones() as usize * CHIP_BYTES)
    }

    pub(super) fn settle(&mut self, at: u64) {
        if at < self.regs.next {
            return;
        }
        for i in 0..PARTS {
            let cmd = self.regs.commands[i];
            if cmd.due != 0 && cmd.due <= at {
                if let Some(base) = self.base(i) {
                    let pos = base + cmd.offset as usize;
                    match cmd.mode {
                        PROGRAM => assert!(self.cells.set(pos, cmd.value)),
                        SECTOR_ERASE => assert!(self.cells.fill(pos & !(SECTOR - 1), SECTOR, 0xff)),
                        _ => assert!(self.cells.fill(base, CHIP_BYTES, 0xff)),
                    }
                }
                self.regs.commands[i] = Command::IDLE;
                self.revision = self.revision.wrapping_add(1);
            }
        }
        self.regs.next = self.regs.deadline();
    }

    // Data-bus byte addresses include the 4 MiB bias.
    fn data_lane(addr: u32) -> Option<(usize, u32)> {
        let offset = addr.checked_sub(0x40_0000)?;
        if offset >= 0x400_0000 {
            return None;
        }
        let chip = 8 + (offset >> 22) * 2 + (offset & 1);
        Some((chip as usize, (offset >> 1) & 0x1f_ffff))
    }

    pub(super) fn data(&self, address: u32) -> u8 {
        Self::data_lane(address)
            .and_then(|(i, offset)| self.cells.get(self.base(i)? + offset as usize))
            .unwrap_or(0xff)
    }

    fn lane(address: u32, bank: u16) -> Option<(usize, u32)> {
        match address {
            0x0600_0000..=0x06ff_ffff => {
                let i = ((address >> 23) & 1) * 4 + (address & 3);
                Some((i as usize, (address >> 2) & 0x1f_ffff))
            }
            0x0420_0000..=0x043f_ffff if (2..=33).contains(&bank) => {
                Self::data_lane((u32::from(bank) << 21) | (address & 0x1f_ffff))
            }
            _ => None,
        }
    }

    pub(super) fn read(&mut self, address: u32, bank: u16) -> (u8, bool) {
        let Some((i, offset)) = Self::lane(address, bank) else {
            return (0xff, false);
        };
        let Some(base) = self.base(i) else {
            return (0xff, false);
        };
        let c = &mut self.regs.commands[i];
        let value = match c.mode {
            3 => match offset & 255 {
                0 => 4,
                1 => 0xad,
                _ => 0xff,
            },
            PROGRAM..=CHIP_ERASE => {
                c.toggle = !c.toggle;
                let mask = if c.mode == PROGRAM { 0x40 } else { 0x44 };
                let poll = if c.mode == PROGRAM {
                    !c.value & 0x80
                } else {
                    0
                };
                poll | if c.toggle { mask } else { 0 }
            }
            _ => return (self.cells.bytes()[base + offset as usize], true),
        };
        (value, false)
    }

    pub(super) fn write(&mut self, address: u32, bank: u16, value: u8, now: u64, delays: [u32; 3]) {
        if let Some((i, offset)) = Self::lane(address, bank)
            && self.base(i).is_some()
        {
            let c = &mut self.regs.commands[i];
            c.write(offset, value, now, delays);
            if c.due != 0 {
                self.regs.next = self.regs.next.min(c.due);
            }
        }
    }
}

/// A board-level image. The machine persists each role independently.
pub struct SaveImage {
    pub eeprom: [u8; 128],
    pub fram: Option<[u8; 512]>,
    pub patch: Vec<u8>,
    /// Mounted board fingerprint and checksum of its canonical XOR patch.
    pub base: u64,
    pub checksum: u64,
}

impl Board {
    #[must_use]
    pub fn settings(&self) -> &[u8] {
        self.flash.eeprom.bytes()
    }

    #[must_use]
    pub fn fram(&self) -> Option<&[u8]> {
        self.flash.fram.as_ref().map(MemBlock::bytes)
    }

    /// The SIMM flash memories in the order of the patch: what the chips of
    /// the set hold, and what is in them now.
    #[must_use]
    pub fn simm_cells(&self) -> (&[u8], &[u8]) {
        let cells = &self.flash.cells;
        (cells.base().unwrap_or_default(), cells.bytes())
    }

    /// Host cache token. This never contributes to machine identity or state.
    #[must_use]
    pub const fn flash_revision(&self) -> u64 {
        self.flash.revision
    }

    /// Attach the cabinet-owned settings independently of the cartridge.
    ///
    /// # Errors
    /// Rejects replacement after the first board tick.
    pub fn load_settings(&mut self, settings: &[u8; 128]) -> Result<(), Error> {
        if self.tick() != 0 || !self.flash.eeprom.write(0, settings) {
            return Err(Error::InvalidSave);
        }
        Ok(())
    }

    /// Only completed operations have reached the media patch.
    #[must_use]
    pub fn save_image(&self) -> SaveImage {
        let mut eeprom = [0; 128];
        eeprom.copy_from_slice(self.flash.eeprom.bytes());
        let fram = self.flash.fram.as_ref().map(|mem| {
            let mut image = [0; 512];
            image.copy_from_slice(mem.bytes());
            image
        });
        let patch = self.flash.cells.export_media_patch().unwrap_or_default();
        SaveImage {
            eeprom,
            fram,
            base: self.config.identity,
            checksum: xxh64(self.config.identity, &patch),
            patch,
        }
    }

    /// # Errors
    /// Refuses a foreign base, malformed patch or import after execution starts.
    pub fn load_image(&mut self, image: &SaveImage) -> Result<(), Error> {
        if image.base != self.config.identity || image.fram.is_some() != self.flash.fram.is_some() {
            return Err(Error::WrongBase);
        }
        if self.tick() != 0 || xxh64(image.base, &image.patch) != image.checksum {
            return Err(Error::InvalidSave);
        }
        self.flash
            .cells
            .import_media_patch(&image.patch)
            .map_err(|_| Error::InvalidSave)?;
        self.flash.revision = self.flash.revision.wrapping_add(1);
        self.load_settings(&image.eeprom)?;
        if let (Some(mem), Some(data)) = (&mut self.flash.fram, &image.fram)
            && !mem.write(0, data)
        {
            return Err(Error::InvalidSave);
        }
        Ok(())
    }
}
