// SPDX-License-Identifier: MPL-2.0
//! The!Cart's configuration aperture, compatibility modes and writable RAM.
//! See quirk 8 and U-3359 for the adopted flash and EEPROM profile.

use crate::microwire::{Eeprom, Part, Timing};
use top_state::{MemId, Pod, Put, StateError};

use super::state::{self, StateBytes};

use super::{Claims, Driven, Select, cartridge::WINDOW, ram::Writable};

pub(super) struct TheCart {
    registers: [u8; 9],
    locked: bool,
    sic: u8,
    oss_page: u8,
    ram: Writable,
    eeprom: Eeprom,
}

impl Default for TheCart {
    fn default() -> Self {
        Self {
            registers: [0, 0, 1, 0, 0, 0, 1, 0, 0x82],
            locked: false,
            sic: 0,
            oss_page: 1,
            ram: Writable::default(),
            eeprom: new_eeprom(),
        }
    }
}

pub(super) struct Mapping {
    pub(super) index: usize,
    pub(super) ram: bool,
    pub(super) writable: bool,
}

impl TheCart {
    fn bank(&self, first: usize) -> usize {
        usize::from(u16::from_le_bytes([
            self.registers[first],
            self.registers[first + 1],
        ]))
    }

    fn set_low(&mut self, mask: u16, bank: usize) {
        let bank = (self.bank(0) & !usize::from(mask)) | bank;
        let [lo, hi, ..] = bank.to_le_bytes();
        self.registers[0] = lo;
        self.registers[1] = hi;
    }

    fn mode(&self) -> u8 {
        self.registers[6]
    }

    fn register(&self, offset: u16) -> bool {
        !self.locked && (0xa0..=0xaf).contains(&offset)
    }

    pub(super) fn claims(&self) -> Claims {
        Claims::new(
            self.mapping(Select::Lower, 0).is_some(),
            self.mapping(Select::Upper, 0).is_some(),
        )
    }

    pub(super) fn mapping(&self, select: Select, offset: usize) -> Option<Mapping> {
        let lower = select == Select::Lower;
        let primary = self.registers[2] != 0;
        let secondary = self.registers[5] != 0;
        let bank = self.bank(0);
        let mode = self.mode();
        let (index, control) = match mode {
            0x20 if lower && secondary => (self.bank(3) * WINDOW + offset, self.registers[7] >> 2),
            0x21 | 0x22 | 0x23 | 0x28..=0x2f if primary => (
                ((bank & !1) + usize::from(!lower)) * WINDOW + offset,
                self.registers[7],
            ),
            0x24 if if lower {
                self.sic & 0x20 != 0
            } else {
                self.sic & 0x40 == 0
            } =>
            {
                if !primary {
                    return None;
                }
                (
                    ((bank & !1) + usize::from(!lower)) * WINDOW + offset,
                    self.registers[7],
                )
            }
            0x30..=0x35 | 0x38..=0x3d if primary => {
                let mask = (4 << (mode & 7)) - 1;
                let bank = if lower { bank } else { bank | mask };
                (bank * WINDOW + offset, self.registers[7])
            }
            0x04 if !lower && primary => {
                let page = if offset < 0x1000 {
                    usize::from(self.oss_page)
                } else {
                    0
                };
                (
                    (bank & !1) * WINDOW + page * 0x1000 + (offset & 0xfff),
                    self.registers[7],
                )
            }
            0x01..=0x03 | 0x08..=0x0a | 0x0c..=0x0d | 0x20 if !lower && primary => {
                (bank * WINDOW + offset, self.registers[7])
            }
            _ => return None,
        };
        let ram = control & 2 != 0;
        Some(Mapping {
            index: if ram { index % (64 * WINDOW) } else { index },
            ram,
            writable: control & 1 != 0,
        })
    }

    pub(super) fn read_ram(&self, index: usize) -> u8 {
        self.ram.read(&[], index)
    }

    pub(super) fn write_ram(&mut self, index: usize, value: u8) {
        self.ram.write(&[], index, value);
    }

    pub(super) fn control_value(&self, offset: u16) -> Driven {
        if self.register(offset) {
            let value = match offset {
                0xa0..=0xa7 => self.registers[usize::from(offset - 0xa0)],
                0xa8 => self.registers[8] & 0x7f | (u8::from(self.eeprom.data_out()) << 7),
                _ => 0xff,
            };
            return Driven::byte(value);
        }
        let value = match (self.mode(), offset) {
            (0x24, 0..=0x1f) => self.sic,
            _ if self.address_mode(offset) => 0xff,
            _ => return Driven::OPEN,
        };
        Driven::byte(value)
    }

    fn address_mode(&self, offset: u16) -> bool {
        match self.mode() {
            0x02 => offset < 0x20,
            0x03 => offset < 0x90,
            0x08 => offset >= 0xe0,
            0x09 => (0xd0..0xe0).contains(&offset),
            0x0a => (0x70..0x80).contains(&offset),
            0x04 | 0x0d | 0x22 => true,
            _ => false,
        }
    }

    pub(super) fn control(&mut self, offset: u16, value: Option<u8>, now: u64) {
        if self.register(offset) {
            if let Some(value) = value {
                self.write_register(offset, value, now);
            }
            return;
        }
        if self.address_mode(offset) {
            self.address_strobe(offset);
        } else if let Some(value) = value {
            self.data_strobe(offset, value);
        }
    }

    fn write_register(&mut self, offset: u16, value: u8, now: u64) {
        let index = usize::from(offset - 0xa0);
        match index {
            0 | 1 | 3 | 4 => {
                self.registers[index] = if index % 3 == 1 { value & 0x3f } else { value };
                self.registers[if index < 3 { 2 } else { 5 }] = 1;
            }
            2 | 5 => self.registers[index] = value & 1,
            6 => self.registers[index] = value & 0x3f,
            7 => self.registers[index] = value & 0xf,
            8 => {
                if value & 2 != 0 {
                    self.eeprom.select();
                } else if self.registers[8] & 1 == 0 && value & 1 != 0 {
                    self.eeprom.clock(value & 0x80 != 0, now);
                    self.eeprom.advance(now);
                }
                self.registers[8] = value & 0x83;
            }
            15 => self.locked = true,
            _ => {}
        }
    }

    fn address_strobe(&mut self, offset: u16) {
        let mode = self.mode();
        let a = usize::from(offset);
        let (mask, bank, enabled) = match mode {
            0x02 => (0xf, a & 0xf, a & 0x10 == 0),
            0x03 => (0x7f, a & 0x7f, a < 0x80),
            0x04 => {
                self.oss_page = match a & 9 {
                    0 => 1,
                    1 => 3,
                    9 => 2,
                    _ => self.oss_page,
                };
                return;
            }
            0x08 => (
                0xf,
                7 - (a & 7) + usize::from(a & 0x10 == 0) * 8,
                a & 8 == 0,
            ),
            0x09 | 0x0a => (7, 7 - (a & 7), a & 8 == 0),
            0x0d => (7, a & 7, a & 8 == 0),
            0x22 => (0xff, (a & 0x7f) * 2, a & 0x80 == 0),
            _ => return,
        };
        self.select_bank(mask, bank, enabled);
    }

    fn data_strobe(&mut self, offset: u16, value: u8) {
        let data = usize::from(value);
        let mode = self.mode();
        let (mask, bank, enabled) = match mode {
            0x0c => (0xf, data & 0xf, data & 0x80 == 0),
            0x23 => {
                self.registers[2] = 0;
                return;
            }
            0x24 if offset < 0x20 => {
                self.sic = value;
                (0x3f, (data & 31) * 2, true)
            }
            0x28..=0x2f => {
                let mask = (2 << (mode & 7)) - 1;
                (mask, (data * 2) & usize::from(mask), value & 0x80 == 0)
            }
            0x30..=0x35 | 0x38..=0x3d => {
                let mask = (4 << (mode & 7)) - 1;
                (
                    mask,
                    data & usize::from(mask),
                    mode < 0x38 || value & 0x80 != 0,
                )
            }
            _ => return,
        };
        self.select_bank(mask, bank, enabled);
    }

    fn select_bank(&mut self, mask: u16, bank: usize, enabled: bool) {
        if enabled {
            self.set_low(mask, bank);
        }
        self.registers[2] = u8::from(enabled);
    }

    pub(super) fn save(&self, out: &mut StateBytes) {
        self.registers.put(out);
        self.locked.put(out);
        self.sic.put(out);
        self.oss_page.put(out);
        self.ram.save(out);
        self.eeprom.continuation().put(out);
        out.put(self.eeprom.memory.bytes());
    }

    pub(super) fn load(&mut self, input: &mut &[u8], cut: u64) -> Result<(), StateError> {
        self.registers = state::get(input)?;
        self.locked = state::get(input)?;
        self.sic = state::get(input)?;
        self.oss_page = state::get(input)?;
        let masks = [0xff, 0x3f, 1, 0xff, 0x3f, 1, 0x3f, 0xf, 0x83];
        if self
            .registers
            .iter()
            .zip(masks)
            .any(|(&reg, mask)| reg & !mask != 0)
            || !(1..=3).contains(&self.oss_page)
        {
            return Err(StateError::InvalidScalar);
        }
        self.ram.load(input, 64 * WINDOW)?;
        let continuation: crate::microwire::Continuation = state::get(input)?;
        if !continuation.valid_at(Some(Part::C46), cut, 0) {
            return Err(StateError::InvalidScalar);
        }
        self.eeprom.restore(continuation);
        if !self
            .eeprom
            .memory
            .write(0, state::take(input, Part::C46.bytes())?)
        {
            return Err(StateError::Layout);
        }
        Ok(())
    }

    pub(super) fn advance(&mut self, now: u64) {
        self.eeprom.advance(now);
    }

    pub(super) fn reset(&mut self) {
        self.registers = Self::default().registers;
        self.locked = false;
        self.sic = 0;
        self.oss_page = 1;
        self.eeprom.select();
    }
}

impl Clone for TheCart {
    fn clone(&self) -> Self {
        let mut eeprom = new_eeprom();
        let copied = eeprom.memory.write(0, self.eeprom.memory.bytes());
        debug_assert!(copied);
        eeprom.restore(self.eeprom.continuation());
        Self {
            registers: self.registers,
            locked: self.locked,
            sic: self.sic,
            oss_page: self.oss_page,
            ram: self.ram.clone(),
            eeprom,
        }
    }
}

impl core::fmt::Debug for TheCart {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        out.debug_struct("TheCart")
            .field("registers", &self.registers)
            .field("locked", &self.locked)
            .finish_non_exhaustive()
    }
}

fn new_eeprom() -> Eeprom {
    Eeprom::new(
        Part::C46,
        Timing {
            write: 0,
            erase: 0,
            bulk: 0,
        },
        MemId {
            path: [0; 4],
            key: 0,
        },
    )
}
