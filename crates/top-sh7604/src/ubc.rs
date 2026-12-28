// SPDX-License-Identifier: MPL-2.0
//! H §6 table 6.1. Breakpoints compare the CPU's logical address.
//! Official, Hitachi SH7604 Hardware Manual rev. 4.0, table 6.1 p. 109
//! and appendix B.1 pp. 568–569. BAR, BAMR, BDR and BDMR expose the
//! high word at the base address and the low word two bytes later.
use top_bus::{CycleKind, Size};
// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum Sample {
    Transfer(u32),
    ReadAddress,
    ReadData(u32),
}
#[derive(Clone, Copy, Debug)]
pub struct Ubc {
    address: [u32; 2],
    mask: [u32; 2],
    condition: [u16; 2],
    data: u32,
    data_mask: u32,
    control: u16,
    armed: bool,
}
top_state::pod_struct!(Ubc {
    1 => address: [u32; 2],
    2 => mask: [u32; 2],
    3 => condition: [u16; 2],
    4 => data: u32,
    5 => data_mask: u32,
    6 => control: u16,
    7 => armed: bool,
});
impl Ubc {
    pub(crate) const POWER: Self = Self {
        address: [0; 2],
        mask: [0; 2],
        condition: [0; 2],
        data: 0,
        data_mask: 0,
        control: 0,
        armed: false,
    };
    pub(crate) fn access(
        &mut self,
        offset: u32,
        size: Size,
        write: bool,
        value: u32,
    ) -> Option<u32> {
        let i = usize::from(offset >= 0x60);
        let reg = match offset {
            0x40 | 0x42 | 0x60 | 0x62 => &mut self.address[i],
            0x44 | 0x46 | 0x64 | 0x66 => &mut self.mask[i],
            0x70 | 0x72 => &mut self.data,
            0x74 | 0x76 => &mut self.data_mask,
            0x48 | 0x68 | 0x78 => {
                let word = if offset == 0x78 {
                    &mut self.control
                } else {
                    &mut self.condition[i]
                };
                if write {
                    *word = u16::from_le_bytes([value.to_le_bytes()[0], value.to_le_bytes()[1]]);
                }
                return Some(u32::from(*word));
            }
            _ => return None,
        };
        if size == Size::Word {
            let shift = if offset & 2 == 0 { 16 } else { 0 };
            if write {
                *reg = (*reg & !(0xffff << shift)) | ((value & 0xffff) << shift);
            }
            return Some((*reg >> shift) & 0xffff);
        }
        if write {
            *reg = value;
        }
        Some(*reg)
    }
    pub(crate) fn enabled(&self) -> bool {
        self.condition != [0; 2]
    }
    pub(crate) const fn data_enabled(&self) -> bool {
        self.control & 8 != 0
    }
    /// With no condition programmed in either channel nothing is compared
    /// and no flag is set: the common case, decided at the call site.
    #[inline]
    pub(crate) fn compare(
        &mut self,
        addr: u32,
        kind: CycleKind,
        size: Size,
        sample: Sample,
        peripheral: bool,
        after: bool,
    ) -> bool {
        self.condition != [0; 2]
            && self.compare_channels(addr, kind, size, sample, peripheral, after)
    }
    #[inline(never)]
    fn compare_channels(
        &mut self,
        addr: u32,
        kind: CycleKind,
        size: Size,
        sample: Sample,
        peripheral: bool,
        after: bool,
    ) -> bool {
        for i in 0..2 {
            let data_enabled = i == 1 && self.control & 8 != 0;
            let data = match sample {
                Sample::Transfer(value) => value,
                Sample::ReadAddress if data_enabled => continue,
                Sample::ReadAddress => 0,
                Sample::ReadData(value) if data_enabled => value,
                Sample::ReadData(_) => continue,
            };
            let bit = if i == 0 { 10 } else { 2 };
            if (self.control & (1 << bit) != 0) != after {
                continue;
            }
            let b = self.condition[i];
            if (addr ^ self.address[i]) & !self.mask[i] != 0
                || b >> (6 + u8::from(peripheral)) & 1 == 0
                || b >> (4 + u8::from(!matches!(kind, CycleKind::Fetch))) & 1 == 0
                || b >> (2 + u8::from(kind.is_write())) & 1 == 0
                || (b & 3 != 0
                    && b & 3
                        != match size {
                            Size::Byte => 1,
                            Size::Word => 2,
                            Size::Long => 3,
                        })
            {
                continue;
            }
            if i == 1
                && ((self.control & 8 != 0 && (data ^ self.data) & !self.data_mask != 0)
                    || (self.control & 16 != 0 && !self.armed))
            {
                continue;
            }
            self.control |= 1 << ((if i == 0 { 15 } else { 7 }) - u8::from(peripheral));
            if i == 0 && self.control & 16 != 0 {
                self.armed = true;
            } else {
                self.armed = false;
                return true;
            }
        }
        false
    }
}
