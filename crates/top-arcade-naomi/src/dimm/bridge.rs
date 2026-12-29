// SPDX-License-Identifier: MPL-2.0
//! Address translation and sparse, copy-on-write PCI memory. See the
//! parent specification for the two namespaces and aperture selection.

use super::{Density, Error, Ide};
use alloc::{collections::BTreeMap, sync::Arc};
use top_sh7750::External;

pub(super) const GAME: u32 = 0x1000_0000;
const LOCAL: u32 = 0x7000_0000;
const SHARED: u32 = 0x7800_0000;
const MASK: u32 = 0xfff;

#[derive(Clone, Debug, Eq, PartialEq)]
struct Page {
    bytes: [u8; 4096],
    authorised: [u64; 64],
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Ram(BTreeMap<u32, Arc<Page>>);

impl Ram {
    fn read(&self, addr: u32) -> u8 {
        self.0
            .get(&(addr & !MASK))
            .map_or(0, |p| p.bytes[(addr & MASK) as usize])
    }

    pub(super) fn host(&self, addr: u32, density: Density) -> Result<u8, Error> {
        if addr >= density.bytes() {
            return Err(Error::Density);
        }
        let addr = GAME + addr;
        let page = self.0.get(&(addr & !MASK)).ok_or(Error::NotReady)?;
        let at = (addr & MASK) as usize;
        if page.authorised[at / 64] & (1 << (at % 64)) == 0 {
            return Err(Error::NotReady);
        }
        Ok(page.bytes[at])
    }

    pub(super) fn write(&mut self, addr: u32, byte: u8, authorised: bool) {
        let page = self.0.entry(addr & !MASK).or_insert_with(|| {
            Arc::new(Page {
                bytes: [0; 4096],
                authorised: [0; 64],
            })
        });
        let page = Arc::make_mut(page);
        let at = (addr & MASK) as usize;
        page.bytes[at] = byte;
        let bit = 1 << (at % 64);
        if authorised {
            page.authorised[at / 64] |= bit;
        } else {
            page.authorised[at / 64] &= !bit;
        }
    }

    pub(super) fn revoke(&mut self) {
        for (_, page) in self.0.range_mut(GAME..LOCAL) {
            Arc::make_mut(page).authorised.fill(0);
        }
    }

    pub(super) fn descriptor(&self, address: u32) -> Result<[u32; 2], Error> {
        if address & 3 != 0
            || !matches!(address, 0x7000_0000..=0x70ff_fff8 | 0x7800_0000..=0x783f_fff8)
        {
            return Err(Error::Descriptor);
        }
        let word = |base| u32::from_le_bytes([0, 1, 2, 3].map(|i| self.read(base + i)));
        Ok([word(address), word(address + 4)])
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Bridge {
    pub ram: Ram,
    pub mailbox: [u16; 5],
    pages: [u8; 8],
    config: u32,
    control: u32,
    sdram: u32,
    pub reset: bool,
    bars: [u32; 3],
    pub density: Density,
}

impl Bridge {
    pub fn new(density: Density) -> Self {
        Self {
            ram: Ram::default(),
            mailbox: [0, 0, 0, 0, 0x101],
            pages: [0; 8],
            config: 0,
            control: 0,
            sdram: 0,
            reset: false,
            bars: [0x1c0, 0x3b0, 0xcc00],
            density,
        }
    }

    pub fn valid(&self, density: Density) -> bool {
        self.density == density
            && self
                .bars
                .iter()
                .enumerate()
                .all(|(i, &bar)| bar == bar & bar_mask(i))
            && self.ram.0.keys().all(|&a| {
                a & MASK == 0 && (local_ram(a) || (GAME..GAME + density.bytes()).contains(&a))
            })
    }

    fn decode(&self, addr: u32) -> Result<Target, Error> {
        let pci = match addr {
            0..=0x001f_ffff => return Ok(Target::Flash),
            0x0400_0010..=0x0400_0017 => return Ok(Target::Pages((addr & 7) as usize)),
            0x0400_001c..=0x0400_001f => return Ok(Target::Config),
            0x0c00_0000..=0x0cff_ffff => LOCAL + (addr & 0xff_ffff),
            0x1000_0000..=0x103f_ffff => SHARED + (addr & 0x3f_ffff),
            0x1400_0000..=0x1bff_ffff => {
                let index = ((addr - 0x1400_0000) >> 24) as usize;
                let mut page = self.pages[index];
                if page < 0xc0 {
                    page &= 0x7f;
                }
                let offset = addr & 0xff_ffff;
                if page == 0 && self.config & (1 << (index / 4)) != 0 {
                    return match offset {
                        0x1000..=0x1003 => Ok(Target::Id),
                        0x1010..=0x101b => Ok(Target::Bar(((offset - 0x1010) / 4) as usize)),
                        _ => Err(Error::InvalidPort),
                    };
                }
                (u32::from(page) << 24) | offset
            }
            _ => return Err(Error::InvalidPort),
        };
        match pci {
            0x14..=0x27 if pci & 3 < 2 => Ok(Target::Mailbox(((pci - 0x14) / 4) as usize)),
            0x28..=0x2b => Ok(Target::Control),
            0x2c..=0x2f => Ok(Target::Sdram),
            GAME..=0x4fff_ffff if pci - GAME >= self.density.bytes() => Err(Error::Density),
            GAME..=0x4fff_ffff if self.control & 2 != 0 => Ok(Target::Mode),
            GAME..=0x4fff_ffff => Ok(Target::Memory(pci)),
            _ if local_ram(pci) => Ok(Target::Memory(pci)),
            0xc000_0000..=0xc000_ffff => {
                for (i, &bar) in self.bars.iter().enumerate() {
                    let offset = (pci & 0xffff).wrapping_sub(bar);
                    if offset < [32, 32, 16][i] {
                        return Ok(Target::Ide(i, offset));
                    }
                }
                Err(Error::InvalidPort)
            }
            _ => Err(Error::InvalidPort),
        }
    }
}

fn bar_mask(index: usize) -> u32 {
    if index != 0 { 0xfff0 } else { 0xffe0 }
}
fn local_ram(addr: u32) -> bool {
    matches!(addr, 0x7000_0000..=0x70ff_ffff | 0x7800_0000..=0x783f_ffff)
}

enum Target {
    Flash,
    Pages(usize),
    Config,
    Memory(u32),
    Mailbox(usize),
    Control,
    Sdram,
    Mode,
    Id,
    Bar(usize),
    Ide(usize, u32),
}

/// The CPU cannot retry a synchronous external transaction. Capture the
/// first fault and suppress subsequent strobes in the same part.
pub(super) struct Local<'a> {
    pub bridge: &'a mut Bridge,
    pub ide: &'a mut Ide,
    pub firmware: &'a [u8],
    pub fault: Option<Error>,
}

impl Local<'_> {
    pub fn access(&mut self, addr: u32, width: usize, write: Option<u32>) -> Result<u32, Error> {
        if !matches!(width, 1 | 2 | 4) || addr as usize % width != 0 {
            return Err(Error::InvalidPort);
        }
        let b = &mut *self.bridge;
        let shift = (addr & 3) * 8;
        let mask = u32::MAX >> (32 - width * 8);
        let merge =
            |old: u32| write.map_or(old, |w| (old & !(mask << shift)) | ((w & mask) << shift));
        let reg = match b.decode(addr)? {
            Target::Flash => {
                let mut bytes = [0; 4];
                bytes[..width]
                    .copy_from_slice(&self.firmware[addr as usize..addr as usize + width]);
                return Ok(u32::from_le_bytes(bytes));
            }
            Target::Memory(base) => {
                let mut bytes = [0; 4];
                for (addr, byte) in (base..).zip(&mut bytes[..width]) {
                    if let Some(value) = write {
                        b.ram
                            .write(addr, value.to_le_bytes()[(addr - base) as usize], false);
                    } else {
                        *byte = b.ram.read(addr);
                    }
                }
                return Ok(u32::from_le_bytes(bytes));
            }
            Target::Pages(at) => {
                let mut bytes = [0; 4];
                let pages = &mut b.pages[at..at + width];
                if let Some(value) = write {
                    pages.copy_from_slice(&value.to_le_bytes()[..width]);
                }
                bytes[..width].copy_from_slice(pages);
                return Ok(u32::from_le_bytes(bytes));
            }
            Target::Config => &mut b.config,
            Target::Control => {
                if b.control & 1 == 0 && merge(b.control) & 1 != 0 {
                    b.reset = true;
                }
                &mut b.control
            }
            Target::Sdram => &mut b.sdram,
            Target::Mode => return write.map(|_| 0).ok_or(Error::InvalidPort),
            Target::Mailbox(i) => {
                let word = &mut b.mailbox[i];
                let bytes = merge(u32::from(*word)).to_le_bytes();
                *word = u16::from_le_bytes([bytes[0], bytes[1]]);
                return Ok((u32::from(*word) >> shift) & mask);
            }
            Target::Id => return Ok((0x189d_11db >> shift) & mask),
            Target::Bar(i) => {
                if write.is_some() {
                    b.bars[i] = merge(b.bars[i]) & bar_mask(i);
                }
                return Ok(((b.bars[i] | 1) >> shift) & mask);
            }
            Target::Ide(i, offset) => return self.ide.access(i, offset, width, write, b),
        };
        *reg = merge(*reg);
        Ok((*reg >> shift) & mask)
    }

    fn cycle(&mut self, addr: u32, width: usize, value: Option<u32>) -> u32 {
        if self.fault.is_some() {
            return u32::MAX;
        }
        self.access(addr, width, value).unwrap_or_else(|e| {
            self.fault = Some(e);
            u32::MAX
        })
    }
}

impl External for Local<'_> {
    fn read8(&mut self, a: u32) -> u8 {
        self.cycle(a, 1, None).to_le_bytes()[0]
    }
    fn read16(&mut self, a: u32) -> u16 {
        let [l, h, ..] = self.cycle(a, 2, None).to_le_bytes();
        u16::from_le_bytes([l, h])
    }
    fn read32(&mut self, a: u32) -> u32 {
        self.cycle(a, 4, None)
    }
    fn write8(&mut self, a: u32, v: u8) {
        self.cycle(a, 1, Some(v.into()));
    }
    fn write16(&mut self, a: u32, v: u16) {
        self.cycle(a, 2, Some(v.into()));
    }
    fn write32(&mut self, a: u32, v: u32) {
        self.cycle(a, 4, Some(v));
    }
    fn read_burst(&mut self, a: u32) -> [u8; 32] {
        let mut bytes = [0; 32];
        for (addr, byte) in (a..).zip(&mut bytes) {
            *byte = self.read8(addr);
        }
        bytes
    }
    fn write_burst(&mut self, a: u32, data: &[u8; 32]) {
        for (addr, &byte) in (a..).zip(data) {
            self.write8(addr, byte);
        }
    }
}
