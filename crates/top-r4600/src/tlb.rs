// SPDX-License-Identifier: MPL-2.0
//! Paired joint translations and 4 KiB instruction and data lookasides.
use crate::cp0::{CONFIG, Cp0, ENTRY_HI, INDEX, LO0, LO1, MASK, PFN, RANDOM, VPN};
use crate::cpu::{Cpu, Fault};
use crate::regs::sign;
use top_state::Pod;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Entry {
    #[id(1)]
    hi: u64,
    #[id(2)]
    lo: [u64; 2],
    #[id(3)]
    mask: u64,
    #[id(4)]
    present: bool,
}
impl Entry {
    const EMPTY: Self = Self {
        hi: 0,
        lo: [0; 2],
        mask: 0,
        present: false,
    };
    fn matches(self, key: u64) -> bool {
        let diff = self.hi ^ key;
        self.present
            && diff & VPN & !self.mask == 0
            && (self.lo[0] & 1 != 0 || diff.trailing_zeros() >= 8)
    }
    fn valid(self) -> bool {
        self.hi & !(VPN | 255) == 0
            && self.mask & !0x01ff_e000 == 0
            && (self.lo[0] | self.lo[1]) <= PFN
            && (self.lo[0] ^ self.lo[1]) & 1 == 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Tlb {
    #[id(1)]
    entries: [Entry; 48],
    // Packed page + ASID, MRU first. Bit 11 marks a resident page.
    #[id(2)]
    instruction: [u64; 2],
    #[id(3)]
    data: [u64; 4],
    #[id(4)]
    older_pair: bool,
}
impl Tlb {
    pub(crate) const EMPTY: Self = Self {
        entries: [Entry::EMPTY; 48],
        instruction: [0; 2],
        data: [0; 4],
        older_pair: false,
    };
    fn find(&self, key: u64) -> Option<usize> {
        self.entries.iter().position(|e| e.matches(key))
    }
    pub(crate) fn operation(&mut self, cp: &mut Cp0, func: u32) {
        let r = &mut cp.r;
        let index = (r[if func == 6 { RANDOM } else { INDEX }] & 63) as usize;
        match func {
            8 => r[INDEX] = self.find(r[ENTRY_HI]).map_or(1 << 31, |i| i as u64),
            1 if index < 48 => {
                let entry = self.entries[index];
                r[ENTRY_HI] = entry.hi;
                r[MASK] = entry.mask;
                [r[LO0], r[LO1]] = entry.lo;
            }
            2 | 6 if index < 48 => {
                let global = r[LO0] & r[LO1] & 1;
                let mask = r[MASK];
                self.entries[index] = Entry {
                    hi: r[ENTRY_HI] & !mask,
                    lo: [(r[LO0] & !1) | global, (r[LO1] & !1) | global],
                    mask,
                    present: true,
                };
                self.instruction = [0; 2];
                self.data = [0; 4];
                self.older_pair = false;
            }
            _ => {}
        }
    }
    fn touch(&mut self, key: u64, fetch: bool) -> bool {
        if fetch {
            let hit = self.instruction.contains(&key);
            if self.instruction[0] != key {
                self.instruction = [key, self.instruction[0]];
            }
            return hit;
        }
        let found = self.data.iter().position(|&tag| tag == key);
        let pair = found.map_or(usize::from(self.older_pair), |i| i / 2);
        self.older_pair = pair == 0;
        let first = pair * 2;
        if self.data[first] != key {
            self.data[first + 1] = self.data[first];
            self.data[first] = key;
        }
        found.is_some()
    }
    pub(crate) fn valid(&self) -> bool {
        self.entries.iter().all(|e| e.valid())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Mapping {
    pub pa: u64,
    pub policy: u8,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    Fetch,
    Load,
    Store,
}

impl Cpu {
    pub(crate) fn address_error(&mut self, va: u64, access: Access) -> Fault {
        self.cp0.fault_address(va, false);
        Fault::Code(if access == Access::Store { 5 } else { 4 })
    }
    pub(crate) fn translate(&mut self, va: u64, access: Access) -> Result<Mapping, Fault> {
        let mode = self.cp0.privilege();
        let extended = self.cp0.extended();
        let compat = sign(va as u32) == va;
        let direct = |pa, policy| Ok(Mapping { pa, policy });
        if compat {
            match (va as u32) >> 29 {
                0..=3 => {}
                4 | 5 if mode == 0 => {
                    let policy = if va & (1 << 29) == 0 {
                        (self.cp0.r[CONFIG] & 7) as u8
                    } else {
                        2
                    };
                    return direct(va & 0x1fff_ffff, policy);
                }
                6 if mode <= 1 => {}
                7 if mode == 0 => {}
                _ => return Err(self.address_error(va, access)),
            }
        } else {
            let local = va & 0x3fff_ffff_ffff_ffff;
            match va >> 62 {
                0 if extended && local < 1 << 40 => {}
                1 if extended && mode <= 1 && local < 1 << 40 => {}
                2 if extended && mode == 0 && va & 0x07ff_fff0_0000_0000 == 0 => {
                    return direct(va & 0x000f_ffff_ffff, ((va >> 59) & 7) as u8);
                }
                3 if extended && mode == 0 && local <= 0x00ff_7fff_ffff => {}
                _ => return Err(self.address_error(va, access)),
            }
        }
        let key = (va & !0xfff) | (self.cp0.r[ENTRY_HI] & 255);
        let store = access == Access::Store;
        let code = if store { 3 } else { 2 };
        let Some(index) = self.tlb.find(key) else {
            self.cp0.fault_address(va, true);
            return Err(Fault::Miss(code));
        };
        let entry = self.tlb.entries[index];
        let offset = (entry.mask >> 1) | 0xfff;
        let lo = entry.lo[usize::from(va & (offset + 1) != 0)];
        if lo & 2 == 0 || (store && lo & 4 == 0) {
            self.cp0.fault_address(va, true);
            return Err(Fault::Code(if lo & 2 == 0 { code } else { 1 }));
        }
        let fetch = access == Access::Fetch;
        if !self.tlb.touch(key | 0x800, fetch) {
            if fetch && !self.redirected {
                self.timing.hold = 1;
            }
            return Err(Fault::Wait);
        }
        direct(
            ((lo >> 6 << 12) & !offset) | (va & offset),
            ((lo >> 3) & 7) as u8,
        )
    }
}
