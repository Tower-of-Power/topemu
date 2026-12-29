// SPDX-License-Identifier: MPL-2.0
//! Virtual set, physical tag. The four resident bits also describe the
//! restart window of a critical-doubleword-first data fill (note 2).
use crate::bus::{D_FILL, I_FILL, Port, Request, STORE};
use crate::cp0::{ECC, STATUS, TAG_LO};
use crate::cpu::{Cpu, Fault};
use crate::tlb::{Access, Mapping};
use top_state::Pod;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct Line {
    #[id(1)]
    base: u64,
    #[id(2)]
    words: [u64; 4],
    #[id(3)]
    resident: u8,
    #[id(4)]
    dirty: bool,
    #[id(5)]
    parity: u8,
}
impl Line {
    const EMPTY: Self = Self {
        base: 0,
        words: [0; 4],
        resident: 0,
        dirty: false,
        parity: 0,
    };
    fn tag(&self) -> u64 {
        let state = if self.resident == 0 {
            0
        } else if self.dirty {
            3
        } else {
            2
        };
        (self.base >> 12 << 8) | (state << 6)
    }
    fn parity(&mut self) {
        self.parity = (self.tag().count_ones() & 1) as u8;
    }
    fn flush(&mut self, port: &mut Port) {
        if self.dirty && self.resident != 0 {
            port.flush(self.base, self.words);
            self.dirty = false;
            self.parity();
        }
    }
    fn install(&mut self, pa: u64) {
        self.base = pa & !31;
        self.resident = 0;
        self.dirty = false;
        self.parity();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Cache {
    #[id(1)]
    lines: [Line; 512],
    #[id(2)]
    next: [bool; 256],
}
fn set(va: u64) -> usize {
    ((va >> 5) & 255) as usize
}
fn beat(pa: u64) -> usize {
    ((pa >> 3) & 3) as usize
}

impl Cache {
    #[allow(
        clippy::large_stack_arrays,
        reason = "The two ways are inline cache SRAM in the fixed-size Pod snapshot."
    )]
    pub const EMPTY: Self = Self {
        lines: [Line::EMPTY; 512],
        next: [false; 256],
    };
    pub fn cancel_fill(&mut self) {
        for line in &mut self.lines {
            if line.resident != 15 {
                line.resident = 0;
                line.parity();
            }
        }
    }

    pub fn valid(&self, port: &Port, kind: u8) -> bool {
        self.lines.iter().enumerate().all(|(slot, l)| {
            let filling = port.req.kind == kind && usize::from(port.slot) == slot;
            let beats = if filling {
                let mut expected = 0;
                let next = beat(port.req.address);
                for i in 1..=usize::from(port.req.beat) {
                    expected |= 1 << ((next + 4 - i) & 3);
                }
                l.base == port.req.address & !31 && l.resident == expected
            } else {
                matches!(l.resident, 0 | 15)
            };
            beats
                && (!l.dirty || kind == D_FILL)
                && l.base < 1 << 36
                && l.base.trailing_zeros() >= 5
                && (l.resident == 0 || (l.base >> 5) & 127 == (slot as u64 >> 1) & 127)
                && l.parity <= 1
                && (!l.dirty || l.resident == 15)
        })
    }
    pub fn receive(&mut self, slot: usize, addr: u64, data: u64) {
        let line = &mut self.lines[slot];
        line.words[beat(addr)] = data;
        line.resident |= 1 << beat(addr);
        line.parity();
    }
    fn hit(&self, va: u64, pa: u64) -> Option<usize> {
        let first = 2 * set(va);
        (first..first + 2).find(|&i| {
            let l = &self.lines[i];
            l.resident != 0 && l.base == pa & !31
        })
    }
    fn victim(&self, va: u64) -> usize {
        let first = 2 * set(va);
        (first..first + 2)
            .find(|&i| self.lines[i].resident == 0)
            .unwrap_or(first + usize::from(self.next[set(va)]))
    }
    fn allocate(&mut self, port: &mut Port, va: u64, pa: u64, fetch: bool) {
        let i = self.victim(va);
        let line = &mut self.lines[i];
        line.flush(port);
        if port.idle() {
            line.install(pa);
            self.next[set(va)] = i & 1 == 0;
            port.fill(i, pa, if fetch { I_FILL } else { D_FILL });
        }
    }
    pub fn access(
        &mut self,
        port: &mut Port,
        va: u64,
        map: Mapping,
        req: Request,
    ) -> Result<u64, Fault> {
        let fetch = req.is_fetch();
        let store = req.kind == STORE;
        let through = map.policy < 2;
        let Some(i) = self.hit(va, req.address) else {
            if port.idle() {
                if store && map.policy == 0 {
                    port.req = req;
                    return Ok(0);
                }
                self.allocate(port, va, req.address, fetch);
            }
            return Err(Fault::Wait);
        };
        let line = &mut self.lines[i];
        let word = beat(req.address);
        if (line.resident != 15 && (fetch || store || line.resident & (1 << word) == 0))
            || (store && through && !port.idle())
        {
            return Err(Fault::Wait);
        }
        let shift = (req.address & 7) * 8;
        if store {
            let lanes = byte_mask(req.mask) << shift;
            line.words[word] = (line.words[word] & !lanes) | ((req.data << shift) & lanes);
            if through {
                port.req = req;
            } else {
                line.dirty = true;
                line.parity();
            }
        } else if fetch {
            self.next[set(va)] = i & 1 == 0;
        }
        Ok((line.words[word] >> shift) & byte_mask(req.mask))
    }
}

pub(crate) fn byte_mask(mask: u8) -> u64 {
    let mut bits = 0;
    for b in 0..8 {
        if mask & (1 << b) != 0 {
            bits |= 255_u64 << (8 * b);
        }
    }
    bits
}

impl Cpu {
    pub(crate) fn cache_op(&mut self, op: u32, va: u64) -> Result<(), Fault> {
        if !self.port.idle() {
            return Err(Fault::Wait);
        }
        if self.port.explicit_fill {
            self.port.explicit_fill = false;
            return Ok(());
        }
        let instruction = op.trailing_zeros() >= 2;
        if op & 3 > 1 {
            return Ok(());
        }
        let indexed = op < 12 || op == 20;
        let pa = if op < 12 {
            0
        } else {
            self.translate(va, Access::Load)?.pa
        };
        let cache = if instruction {
            &mut self.icache
        } else {
            &mut self.dcache
        };
        let hit = cache.hit(va, pa);
        let slot = if indexed {
            set(va) * 2 + ((va >> 13) & 1) as usize
        } else if let Some(i) = hit {
            i
        } else if op == 13 {
            cache.victim(va)
        } else {
            return Ok(());
        };
        let line = &mut cache.lines[slot];
        let tag = self.cp0.r[TAG_LO];
        match op {
            4 | 5 => {
                self.cp0.r[TAG_LO] =
                    line.tag() | (u64::from(cache.next[set(va)]) << 2) | u64::from(line.parity);
                self.cp0.r[ECC] = u64::from(line.parity);
            }
            8 | 9 => {
                line.base = (tag >> 8 << 12) | (va & 0xfe0);
                line.resident = if tag & 0xc0 == 0 { 0 } else { 15 };
                line.dirty = !instruction && tag & 0xc0 == 0xc0;
                cache.next[set(va)] = tag & 4 != 0;
                if self.cp0.r[STATUS] & (1 << 17) == 0 {
                    line.parity();
                } else {
                    line.parity = (tag & 1) as u8;
                }
            }
            13 => {
                if hit.is_none() {
                    line.flush(&mut self.port);
                    line.install(pa);
                    cache.next[set(va)] = slot & 1 == 0;
                }
                line.resident = 15;
                line.dirty = true;
                line.parity();
            }
            20 => {
                line.install(pa);
                self.port.fill(slot, pa, I_FILL);
                self.port.explicit_fill = true;
                return Err(Fault::Wait);
            }
            0 | 1 | 16 | 17 | 21 | 24 | 25 => {
                if matches!(op, 1 | 21 | 25) {
                    line.flush(&mut self.port);
                }
                if op == 24 && line.resident != 0 {
                    self.port.flush(line.base, line.words);
                }
                if op < 24 {
                    line.resident = 0;
                    line.dirty = false;
                    line.parity();
                }
            }
            _ => {}
        }
        Ok(())
    }
}
