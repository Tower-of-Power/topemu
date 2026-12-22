// SPDX-License-Identifier: MPL-2.0
use super::Cpu;
use crate::Variant;
use crate::state::{ADDRESS, DivideMode, GO, IMASK, STEP};

impl Cpu {
    pub(super) fn control_offset(&self, address: u32) -> Option<u32> {
        let offset = address.wrapping_sub(self.variant().control_base()) & !3;
        let last = if self.variant() == Variant::Dsp {
            0x20
        } else {
            0x1c
        };
        (offset <= last).then_some(offset)
    }

    /// Side-effect-free SRAM/control read using the containing long. Also
    /// exposes the GPU register file through its debugger readback aperture.
    #[must_use]
    #[expect(
        clippy::cast_sign_loss,
        reason = "D_MACHI sign-extends the accumulator high byte"
    )]
    pub fn read_local(&self, address: u32) -> Option<u32> {
        let address = address & ADDRESS;
        if self.own_sram(address) {
            let row = ((address - self.variant().sram_base()) >> 2) as usize;
            return Some(self.st.sram[row & 2047]);
        }
        if self.variant() == Variant::Gpu && (0xf0_2000..0xf0_2100).contains(&address) {
            return Some(self.register(((address & 0xff) >> 2) as u8));
        }
        Some(match self.control_offset(address)? {
            0 => self.flags(),
            4 => self.st.mtxc,
            8 => self.st.mtxa,
            12 => self.st.endian,
            16 => self.pc(),
            20 => {
                let ctrl = if self.st.step_go {
                    self.st.ctrl & !STEP
                } else {
                    self.st.ctrl
                };
                ctrl | 0x2000
                    | (u32::from(self.st.irq & 31) << 6)
                    | (u32::from(self.st.irq & 32) << 11)
            }
            24 => {
                if self.variant() == Variant::Gpu {
                    self.st.hidata
                } else {
                    self.st.modulo
                }
            }
            28 => self.st.remain,
            32 => (self.st.acc >> 32) as u32,
            _ => return None,
        })
    }

    /// A native host long write at its effect edge. Tom's +0x8000
    /// write-only aperture aliases the SRAM and control ports.
    pub fn write_local(&mut self, address: u32, value: u32) -> bool {
        self.write_local_inner(self.host_write_address(address), value, false, false)
    }

    fn host_write_address(&self, address: u32) -> u32 {
        if self.variant() == Variant::Gpu && (0xf0_a000..0xf0_c000).contains(&address) {
            (address & ADDRESS) - 0x8000
        } else {
            address & ADDRESS
        }
    }

    pub(super) fn write_local_inner(
        &mut self,
        address: u32,
        value: u32,
        own: bool,
        slot: bool,
    ) -> bool {
        if self.own_sram(address) {
            let index = ((address - self.variant().sram_base()) >> 2) as usize;
            self.st.sram[index & 2047] = value;
            self.decoded.invalidate(index);
            return true;
        }
        match self.control_offset(address) {
            Some(0) => {
                let bank = self.active_bank();
                let dsp = self.variant() == Variant::Dsp;
                let mask = if dsp { 0x1_c1f7 } else { 0xc1f7 };
                self.st.flags = (value & mask) | (self.st.flags & value & IMASK);
                let clear = (((value >> 9) & 31) as u8) | (((value >> 12) & 32) as u8);
                let clear = clear & self.variant().irq_mask();
                self.st.irq &= !clear;
                self.irq_cleared |= clear;
                self.st.old_bank = (own && !slot).then_some(bank);
            }
            Some(4) => self.st.mtxc = value & 31,
            Some(8) => self.st.mtxa = value & 0x0ffc,
            Some(12) => {
                let mask = if self.variant() == Variant::Gpu { 7 } else { 5 };
                if (self.st.endian ^ value) & 4 != 0 {
                    self.flush_fetch(self.pc());
                }
                self.st.endian = value & mask;
            }
            Some(16) => {
                self.flush_fetch(value);
                self.st.redirect = None;
                self.st.immediate = None;
                self.st.refill = 0;
            }
            Some(20) => {
                let was_running = self.st.ctrl & GO != 0;
                self.st.ctrl = value & (GO | STEP | (1 << 11));
                self.st.step_go = value & 16 != 0 && value & STEP != 0;
                self.st.cpu_irq |= value & 2 != 0;
                if value & 4 != 0 && (self.variant() == Variant::Gpu || value & GO != 0) {
                    self.assert_irq(0);
                }
                if was_running && value & GO == 0 {
                    self.flush_fetch(self.pc());
                }
            }
            Some(24) => {
                if self.variant() == Variant::Gpu {
                    self.st.hidata = value;
                } else {
                    self.st.modulo = value;
                }
            }
            Some(28) => {
                self.st.divctrl = if value & 1 == 0 {
                    DivideMode::Integer
                } else {
                    DivideMode::Fixed
                };
            }
            Some(32) => {}
            _ => return false,
        }
        true
    }

    /// Host 16-bit read with the `END.BIG_IO` half-order latch.
    pub fn host_read_word(&mut self, address: u32) -> Option<u16> {
        let value = self.read_local(address)?;
        if address & 2 != 0 {
            return Some(self.st.io_read);
        }
        let ordered = if self.st.endian & 1 != 0 {
            value
        } else {
            value.rotate_left(16)
        };
        self.st.io_read = (ordered & 0xffff) as u16;
        Some((ordered >> 16) as u16)
    }

    /// Host 16-bit write. The first half latches and the second commits.
    pub fn host_write_word(&mut self, address: u32, value: u16) -> bool {
        let address = address & ADDRESS;
        if !self.own_sram(address) && self.control_offset(address).is_none() {
            return false;
        }
        if address & 2 == 0 {
            self.st.io_write = value;
            return true;
        }
        let ordered = (u32::from(self.st.io_write) << 16) | u32::from(value);
        let combined = if self.st.endian & 1 != 0 {
            ordered
        } else {
            ordered.rotate_left(16)
        };
        self.write_local_inner(address & !3, combined, false, false)
    }
}
