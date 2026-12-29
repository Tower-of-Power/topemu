// SPDX-License-Identifier: MPL-2.0
//! Motorola MC6809 indexed addressing postbyte decoder.
//!
//! Extra cycle counts match Motorola MC6809/MC6809E Data Sheet Table 1 \[1]
//! and M6809PM/AD \[2].

use crate::alu::sign_extend_8;
use crate::cpu::{M6809, M6809Bus};

impl M6809 {
    /// Fetches and decodes an indexed addressing postbyte, returning the
    /// resolved 16-bit effective address.
    ///
    /// Every extra bus read and internal cycle required by the indexed mode
    /// is accounted through `self`'s bus helpers before returning.
    pub(crate) fn resolve_indexed(&mut self, bus: &mut impl M6809Bus) -> u16 {
        let pb = self.fetch8(bus);

        // Bit 7 clear: 5-bit signed constant offset (-16..=+15), never indirect (+1 cycle).
        if pb & 0x80 == 0 {
            let base = self.index_reg(pb);
            let raw = pb & 0x1F;
            let byte = if raw & 0x10 != 0 { raw | 0xE0 } else { raw };
            self.internal(bus, 1);
            return base.wrapping_add(sign_extend_8(byte));
        }

        let indirect = (pb & 0x10) != 0;
        let mode = pb & 0x0F;

        // Extended indirect [n16] (pb & 0x1F == 0x1F): +5 cycles (2 addr reads + 1 int + 2 ptr reads).
        // Non-indirect 0x8F/0xAF/0xCF/0xEF (undocumented): 2 addr reads (+2 cycles).
        if mode == 0x0F {
            let addr = self.fetch16(bus);
            if indirect {
                self.internal(bus, 1);
                return self.read16(bus, addr);
            }
            return addr;
        }

        let ea = match mode {
            // ,R+ (post-increment by 1): +2 cycles
            0x00 => {
                let r = self.index_reg(pb);
                self.set_index_reg(pb, r.wrapping_add(1));
                self.internal(bus, 2);
                r
            }
            // ,R++ (post-increment by 2): +3 cycles
            0x01 => {
                let r = self.index_reg(pb);
                self.set_index_reg(pb, r.wrapping_add(2));
                self.internal(bus, 3);
                r
            }
            // ,-R (pre-decrement by 1): +2 cycles
            0x02 => {
                let r = self.index_reg(pb).wrapping_sub(1);
                self.set_index_reg(pb, r);
                self.internal(bus, 2);
                r
            }
            // ,--R (pre-decrement by 2): +3 cycles
            0x03 => {
                let r = self.index_reg(pb).wrapping_sub(2);
                self.set_index_reg(pb, r);
                self.internal(bus, 3);
                r
            }
            // B,R (signed 8-bit B offset): +1 cycle
            0x05 => {
                let base = self.index_reg(pb);
                let off = sign_extend_8(self.st.b);
                self.internal(bus, 1);
                base.wrapping_add(off)
            }
            // A,R (signed 8-bit A offset): +1 cycle
            0x06 => {
                let base = self.index_reg(pb);
                let off = sign_extend_8(self.st.a);
                self.internal(bus, 1);
                base.wrapping_add(off)
            }
            // n8,R (signed 8-bit immediate offset): +1 cycle (1 fetch)
            0x08 => {
                let base = self.index_reg(pb);
                let off = sign_extend_8(self.fetch8(bus));
                base.wrapping_add(off)
            }
            // n16,R (signed 16-bit immediate offset): +4 cycles (2 fetches + 2 internal)
            0x09 => {
                let base = self.index_reg(pb);
                let off = self.fetch16(bus);
                self.internal(bus, 2);
                base.wrapping_add(off)
            }
            // D,R (16-bit D accumulator offset): +4 cycles (4 internal)
            0x0B => {
                let base = self.index_reg(pb);
                let off = self.st.d();
                self.internal(bus, 4);
                base.wrapping_add(off)
            }
            // n8,PC (signed 8-bit PC-relative offset): +1 cycle (1 fetch)
            0x0C => {
                let off = sign_extend_8(self.fetch8(bus));
                self.st.pc.wrapping_add(off)
            }
            // n16,PC (signed 16-bit PC-relative offset): +5 cycles (2 fetches + 3 internal)
            0x0D => {
                let off = self.fetch16(bus);
                self.internal(bus, 3);
                self.st.pc.wrapping_add(off)
            }
            // 0x04 (,R zero offset) and undocumented modes 0x07, 0x0A, 0x0E: +0 cycles.
            _ => self.index_reg(pb),
        };

        if indirect {
            // Indirect pointer dereference adds +3 cycles (1 internal + 2 bus reads).
            self.internal(bus, 1);
            self.read16(bus, ea)
        } else {
            ea
        }
    }

    #[inline]
    fn index_reg(&self, pb: u8) -> u16 {
        match (pb >> 5) & 0x03 {
            0 => self.st.x,
            1 => self.st.y,
            2 => self.st.u,
            _ => self.st.s,
        }
    }

    #[inline]
    fn set_index_reg(&mut self, pb: u8, val: u16) {
        match (pb >> 5) & 0x03 {
            0 => self.st.x = val,
            1 => self.st.y = val,
            2 => self.st.u = val,
            _ => self.st.s = val,
        }
    }
}
