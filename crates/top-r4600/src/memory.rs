// SPDX-License-Identifier: MPL-2.0
//! Byte lanes, aligned transfers and unaligned left/right merges. Stores
//! drive byte enables directly, including on side-effecting device ports.
use crate::bus::{FETCH, LOAD, Request, STORE};
use crate::cache::byte_mask;
use crate::cp0::{CU1, FR, LL_ADDR, STATUS};
use crate::cpu::{Cpu, Fault};
use crate::regs::sign;
use crate::tlb::{Access, Mapping};

fn swap(value: u64, width: u8, be: bool) -> u64 {
    if be {
        value.swap_bytes() >> (64 - 8 * width)
    } else {
        value
    }
}
fn mask(width: u8) -> u8 {
    ((1_u16 << width) - 1) as u8
}

fn store_lanes(mut data: u64, width: u8, shift: u8, left: bool, be: bool) -> (u64, u8) {
    let mut enables = mask(width);
    if left {
        data >>= shift;
        enables >>= shift / 8;
    } else {
        data <<= shift;
        enables = (enables << (shift / 8)) & mask(width);
    }
    if be {
        enables = enables.reverse_bits() >> (8 - width);
    }
    (swap(data & byte_mask(mask(width)), width, be), enables)
}

impl Cpu {
    fn transfer(&mut self, va: u64, map: Mapping, req: Request) -> Result<u64, Fault> {
        if map.policy == 2 {
            if let Some(value) = self.port.result.take() {
                return Ok(value & byte_mask(req.mask));
            }
            if self.port.idle() {
                self.port.req = req;
                if req.is_write() {
                    return Ok(0);
                }
            }
            return Err(Fault::Wait);
        }
        let cache = if req.is_fetch() {
            &mut self.icache
        } else {
            &mut self.dcache
        };
        cache.access(&mut self.port, va, map, req)
    }
    pub(crate) fn fetch(&mut self) -> Result<u32, Fault> {
        let pc = self.regs.pc;
        if pc & 3 != 0 {
            return Err(self.address_error(pc, Access::Fetch));
        }
        let map = self.translate(pc, Access::Fetch)?;
        let req = Request {
            address: map.pa,
            width: 4,
            mask: 15,
            data: 0,
            beat: 0,
            kind: FETCH,
        };
        let raw = self.transfer(pc, map, req)?;
        Ok(swap(raw, 4, self.cp0.big_endian()) as u32)
    }
    pub(crate) fn memory(&mut self, op: u32, rt: u32, va: u64) -> Result<(), Fault> {
        let float = matches!(op, 49 | 53 | 57 | 61);
        let status = self.cp0.r[STATUS];
        if float && status & CU1 == 0 {
            return Err(Fault::Cop(1));
        }
        let fr = status & FR != 0;
        let width = match op {
            32 | 36 | 40 => 1,
            33 | 37 | 41 => 2,
            26 | 27 | 44 | 45 | 52 | 53 | 55 | 60 | 61 | 63 => 8,
            34 | 35 | 38 | 39 | 42 | 43 | 46 | 48 | 49 | 56 | 57 => 4,
            50 | 54 | 58 | 62 => return Err(self.unsupported_cop(2)),
            _ => return Err(Fault::Code(10)),
        };
        if !float && (width == 8 || op == 39) && !self.cp0.wide() {
            return Err(Fault::Code(10));
        }
        let store = matches!(op, 40..=46 | 56 | 57 | 60 | 61 | 63);
        let conditional = matches!(op, 56 | 60);
        let merge = matches!(op, 26 | 27 | 34 | 38 | 42 | 44..=46);
        let left = matches!(op, 26 | 34 | 42 | 44);
        let access = if store { Access::Store } else { Access::Load };
        let offset = va as u8 & (width - 1);
        if !merge && offset != 0 {
            return Err(self.address_error(va, access));
        }
        let map = self.translate(va, access)?;
        // RE mirrors virtual byte lanes within each physical doubleword.
        // Transfer bytes still use the bus strap. Mirror the offset inside
        // a merge separately so byte enables address the same bytes as SB.
        let reverse = self.cp0.privilege() == 2 && status & (1 << 25) != 0;
        let lane_xor = if reverse { 8 - width } else { 0 };
        let address = (map.pa & !u64::from(width - 1)) ^ u64::from(lane_xor);
        if conditional && self.regs.reservation != Some(address) {
            self.regs.reservation = None;
            self.regs.set(rt, 0);
            return Ok(());
        }
        let be = self.cp0.big_endian();
        let shift = if !merge {
            0
        } else if left == (be ^ reverse) {
            offset * 8
        } else {
            (width - 1 - offset) * 8
        };
        let data = if float {
            self.fpu.read(rt, width == 8, fr)
        } else {
            self.regs.get(rt)
        };
        let (payload, enables) = store_lanes(data, width, shift, left, be);
        let req = Request {
            address,
            width,
            mask: if store { enables } else { mask(width) },
            data: if store { payload } else { 0 },
            beat: 0,
            kind: if store { STORE } else { LOAD },
        };
        let raw = self.transfer(va, map, req)?;
        if store {
            self.regs.reservation = None;
            if conditional {
                self.regs.set(rt, 1);
            }
            return Ok(());
        }
        let mut value = swap(raw, width, be);
        if float {
            self.fpu.write(rt, width == 8, fr, value);
            self.timing.fp_write(rt, width == 8, fr, 2);
            return Ok(());
        }
        if merge {
            let all = byte_mask(mask(width));
            value = if left {
                (value << shift) | (data & !(all << shift))
            } else {
                (value >> shift) | (data & !(all >> shift))
            };
        }
        if matches!(op, 48 | 52) {
            self.regs.reservation = Some(address);
            self.cp0.r[LL_ADDR] = address >> 4;
        }
        self.regs.set(
            rt,
            match op {
                32 => i64::from(value as i8) as u64,
                33 => i64::from(value as i16) as u64,
                34 | 35 | 38 | 48 => sign(value as u32),
                _ => value,
            },
        );
        self.timing.load(rt);
        Ok(())
    }
}
