// SPDX-License-Identifier: MPL-2.0
//! RAM-Cart and Corina writable media (quirk 9 and the tier 2 table).

use alloc::{collections::BTreeMap, sync::Arc};

use top_state::{Get, Pod, StateError};

use super::state::{self, StateBytes};
use super::{Claims, Driven, Scheme, Select, cartridge::WINDOW};

const PAGE: usize = 256;

/// Copy-on-write pages. Absent pages use the original payload, or zeroes
/// for on-board SRAM. Rewind snapshots share every unchanged page.
#[derive(Clone, Debug, Default)]
pub(super) struct Writable {
    pages: BTreeMap<usize, Arc<[u8; PAGE]>>,
}

impl Writable {
    pub(super) fn read(&self, base: &[u8], offset: usize) -> u8 {
        self.pages.get(&(offset / PAGE)).map_or_else(
            || base.get(offset).copied().unwrap_or(0),
            |page| page[offset % PAGE],
        )
    }

    pub(super) fn write(&mut self, base: &[u8], offset: usize, value: u8) {
        let start = offset & !(PAGE - 1);
        let page = self.pages.entry(offset / PAGE).or_insert_with(|| {
            let mut page = [0; PAGE];
            if let Some(bytes) = base.get(start..start + PAGE) {
                page.copy_from_slice(bytes);
            }
            Arc::new(page)
        });
        Arc::make_mut(page)[offset % PAGE] = value;
    }

    pub(super) fn save(&self, out: &mut StateBytes) {
        state::put_len(self.pages.len(), out);
        for (&key, page) in &self.pages {
            state::put_len(key, out);
            page.as_ref().put(out);
        }
    }

    pub(super) fn load(&mut self, input: &mut &[u8], capacity: usize) -> Result<(), StateError> {
        let count = state::get_len(input)?;
        let pages = capacity / PAGE;
        if count > pages {
            return Err(StateError::InvalidScalar);
        }
        let mut previous = None;
        self.pages.clear();
        for _ in 0..count {
            let key = state::get_len(input)?;
            if key >= pages || previous >= Some(key) {
                return Err(StateError::InvalidScalar);
            }
            previous = Some(key);
            self.pages.insert(key, Arc::new(input.get()?));
        }
        Ok(())
    }
}

/// Physical RAM-Cart switch and jumper settings supplied by the mount.
/// Module is the A/B/C switch value with additional module bits above it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent physical switches and jumpers"
)]
pub struct RamCartOptions {
    pub write_protected: bool,
    pub half_select: bool,
    pub double_128k: bool,
    pub module: u8,
    pub d500_only: bool,
    pub readback: bool,
}

impl Default for RamCartOptions {
    fn default() -> Self {
        Self {
            write_protected: true,
            half_select: false,
            double_128k: false,
            module: 0,
            d500_only: false,
            readback: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct RamCart {
    control: u8,
    module: u8,
    memory: Writable,
    pub(super) options: RamCartOptions,
}

impl RamCart {
    pub(super) fn claims(&self) -> Claims {
        Claims::new(
            self.control & 2 != 0,
            (self.control & 1 != 0) != self.options.write_protected,
        )
    }

    fn decodes_d500(&self, scheme: Scheme, offset: u16) -> bool {
        match scheme {
            Scheme::RamCart64 | Scheme::RamCart128 | Scheme::RamCart256 => true,
            Scheme::RamCart1024 => !self.options.d500_only || offset == 0,
            _ => offset == 0,
        }
    }

    fn module_mask(scheme: Scheme) -> u8 {
        match scheme {
            Scheme::RamCart8192 => 7,
            Scheme::RamCart16384 => 15,
            Scheme::RamCart32768 => 31,
            _ => 0,
        }
    }

    pub(super) fn control_value(&self, scheme: Scheme, offset: u16) -> Driven {
        let readable = match scheme {
            Scheme::RamCart64 | Scheme::RamCart128 => false,
            Scheme::RamCart256 | Scheme::RamCart1024 => self.options.readback,
            _ => true,
        };
        if readable && self.decodes_d500(scheme, offset) {
            Driven::byte(self.control)
        } else if offset == 1 && Self::module_mask(scheme) != 0 {
            Driven::byte(self.module)
        } else if self.decodes_d500(scheme, offset) {
            Driven::byte(0xff)
        } else {
            Driven::OPEN
        }
    }

    fn locked(&self, scheme: Scheme) -> bool {
        self.control & 4 != 0
            && (matches!(scheme, Scheme::RamCart64 | Scheme::RamCart128)
                || (scheme == Scheme::RamCart256 && self.options.double_128k))
    }

    pub(super) fn control(&mut self, scheme: Scheme, offset: u16, value: u8) {
        if self.decodes_d500(scheme, offset) && !self.locked(scheme) {
            self.control = value;
        } else if offset == 1 && Self::module_mask(scheme) != 0 {
            self.module = value & Self::module_mask(scheme);
        }
    }

    fn index(&self, scheme: Scheme, select: Select, offset: usize) -> usize {
        let low = usize::from((self.control >> 3) & 7);
        let d2 = usize::from(self.control & 4 != 0);
        let bank = match scheme {
            Scheme::RamCart64 => low & 3,
            Scheme::RamCart128 => low,
            Scheme::RamCart256 => {
                let half = usize::from(self.options.half_select)
                    ^ if self.options.double_128k { 0 } else { d2 };
                low + half * 8
            }
            Scheme::RamCart1024 | Scheme::RamCart2048 | Scheme::RamCart4096 => {
                low + usize::from(self.options.module) * 8
            }
            _ => {
                low + d2 * 8 + usize::from(self.control & 0xc0) / 4 + usize::from(self.module) * 64
            }
        };
        (bank % scheme.geometry().banks) * 2 * WINDOW + pair_offset(select, offset)
    }

    pub(super) fn read(&self, scheme: Scheme, base: &[u8], select: Select, offset: usize) -> u8 {
        self.memory.read(base, self.index(scheme, select, offset))
    }

    pub(super) fn write(
        &mut self,
        scheme: Scheme,
        base: &[u8],
        select: Select,
        offset: usize,
        value: u8,
    ) {
        if !self.options.write_protected {
            let index = self.index(scheme, select, offset);
            self.memory.write(base, index, value);
        }
    }

    pub(super) fn save(&self, out: &mut StateBytes) {
        self.control.put(out);
        self.module.put(out);
        self.memory.save(out);
    }

    pub(super) fn load(&mut self, input: &mut &[u8], scheme: Scheme) -> Result<(), StateError> {
        self.control = state::get(input)?;
        self.module = state::get(input)?;
        if self.module & !Self::module_mask(scheme) != 0 {
            return Err(StateError::InvalidScalar);
        }
        self.memory.load(input, scheme.geometry().bytes)
    }

    pub(super) fn reset(&mut self) {
        self.control = 0;
        self.module = 0;
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Corina {
    pub(super) latch: u8,
    sram: Writable,
    eeprom: Writable,
}

impl Corina {
    pub(super) fn claims(&self) -> Claims {
        let enabled = self.latch & 0x80 == 0 && self.latch & 0x60 != 0x60;
        Claims::new(enabled, enabled)
    }

    fn bank(&self) -> usize {
        usize::from(self.latch & 31) * 2 * WINDOW
    }

    pub(super) fn read(&self, base: &[u8], select: Select, offset: usize) -> u8 {
        let index = self.bank() + pair_offset(select, offset);
        match self.latch & 0x60 {
            0x20 if base.len() == 0x8_2000 => self.sram.read(&[], index),
            0x20 => base[0x8_0000 + index],
            0x40 => self.eeprom.read(&base[base.len() - WINDOW..], offset),
            _ => base[index],
        }
    }

    pub(super) fn write(&mut self, base: &[u8], select: Select, offset: usize, value: u8) {
        match self.latch & 0x60 {
            0x20 if base.len() == 0x8_2000 => {
                let index = self.bank() + pair_offset(select, offset);
                self.sram.write(&[], index, value);
            }
            0x40 => self
                .eeprom
                .write(&base[base.len() - WINDOW..], offset, value),
            _ => {}
        }
    }

    pub(super) fn save(&self, out: &mut StateBytes) {
        self.latch.put(out);
        self.sram.save(out);
        self.eeprom.save(out);
    }

    pub(super) fn load(&mut self, input: &mut &[u8], scheme: Scheme) -> Result<(), StateError> {
        self.latch = state::get(input)?;
        self.sram.load(
            input,
            if scheme == Scheme::Corina512 {
                0x8_0000
            } else {
                0
            },
        )?;
        self.eeprom.load(input, WINDOW)
    }
}

pub(super) const fn pair_offset(select: Select, offset: usize) -> usize {
    if matches!(select, Select::Upper) {
        WINDOW + offset
    } else {
        offset
    }
}
