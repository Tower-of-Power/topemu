// SPDX-License-Identifier: MPL-2.0
use crate::{Space, Z80};

pub(super) const fn hi(word: u16) -> u8 {
    word.to_be_bytes()[0]
}

pub(super) const fn lo(word: u16) -> u8 {
    word.to_le_bytes()[0]
}

pub(super) const fn pair(high: u8, low: u8) -> u16 {
    u16::from_be_bytes([high, low])
}

impl Z80 {
    pub(super) fn y(&self) -> u8 {
        (self.st.opcode >> 3) & 7
    }

    pub(super) fn z(&self) -> u8 {
        self.st.opcode & 7
    }

    pub(super) fn pair_field(&self) -> u8 {
        self.y() >> 1
    }

    pub(super) fn indexed(&self) -> bool {
        matches!(
            self.st.space,
            Space::Dd | Space::Fd | Space::Ddcb | Space::Fdcb
        )
    }

    pub(super) fn indexed_cb(&self) -> bool {
        matches!(self.st.space, Space::Ddcb | Space::Fdcb)
    }

    pub(super) fn index_or_hl(&self) -> u16 {
        let r = &self.st.regs;
        match self.st.space {
            Space::Dd | Space::Ddcb => r.ix,
            Space::Fd | Space::Fdcb => r.iy,
            Space::Base | Space::Cb | Space::Ed => r.hl,
        }
    }

    pub(super) fn set_index_or_hl(&mut self, value: u16) {
        let r = &mut self.st.regs;
        match self.st.space {
            Space::Dd | Space::Ddcb => r.ix = value,
            Space::Fd | Space::Fdcb => r.iy = value,
            Space::Base | Space::Cb | Space::Ed => r.hl = value,
        }
    }

    pub(super) fn reg_pair(&self, field: u8, af: bool) -> u16 {
        let r = &self.st.regs;
        match field & 3 {
            0 => r.bc,
            1 => r.de,
            2 => self.index_or_hl(),
            _ if af => pair(r.a, r.f),
            _ => r.sp,
        }
    }

    pub(super) fn set_reg_pair(&mut self, field: u8, af: bool, value: u16) {
        let r = &mut self.st.regs;
        match field & 3 {
            0 => r.bc = value,
            1 => r.de = value,
            2 => self.set_index_or_hl(value),
            _ if af => [r.a, r.f] = value.to_be_bytes(),
            _ => r.sp = value,
        }
    }

    pub(super) fn reg_byte(&self, field: u8, redirect: bool) -> u8 {
        let r = &self.st.regs;
        let hl = if redirect { self.index_or_hl() } else { r.hl };
        match field & 7 {
            0 => hi(r.bc),
            1 => lo(r.bc),
            2 => hi(r.de),
            3 => lo(r.de),
            4 => hi(hl),
            5 => lo(hl),
            6 => self.st.byte,
            _ => r.a,
        }
    }

    pub(super) fn set_reg_byte(&mut self, field: u8, redirect: bool, value: u8) {
        let r = &mut self.st.regs;
        match field & 7 {
            0 => r.bc = pair(value, lo(r.bc)),
            1 => r.bc = pair(hi(r.bc), value),
            2 => r.de = pair(value, lo(r.de)),
            3 => r.de = pair(hi(r.de), value),
            4 | 5 => {
                let hl = if redirect {
                    self.index_or_hl()
                } else {
                    self.st.regs.hl
                };
                let value = if field & 1 == 0 {
                    pair(value, lo(hl))
                } else {
                    pair(hi(hl), value)
                };
                if redirect {
                    self.set_index_or_hl(value);
                } else {
                    self.st.regs.hl = value;
                }
            }
            6 => self.st.byte = value,
            _ => r.a = value,
        }
    }

    pub(super) fn indirect_hl(&self) -> u16 {
        if self.indexed() {
            self.st.regs.wz
        } else {
            self.st.regs.hl
        }
    }

    pub(super) fn indexed_address(&mut self, displacement: u8) {
        self.st.regs.wz = self.index_or_hl().wrapping_add_signed(signed(displacement));
    }

    pub(super) fn push(&mut self, value: u8) {
        let r = &mut self.st.regs;
        r.sp = r.sp.wrapping_sub(1);
        self.st.addr = r.sp;
        self.st.write = value;
    }
}

pub(super) const fn signed(byte: u8) -> i16 {
    let signed = i8::from_ne_bytes([byte]);
    // The byte is the two's-complement displacement on the instruction stream.
    signed as i16
}
