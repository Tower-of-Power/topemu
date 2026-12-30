// SPDX-License-Identifier: MPL-2.0
//! System control, CP0 register numbers and exception entry (notes 1–3).
use crate::regs::sign;
use top_state::Pod;

pub const INDEX: usize = 0;
pub const RANDOM: usize = 1;
pub const LO0: usize = 2;
pub const LO1: usize = 3;
pub const CONTEXT: usize = 4;
pub const MASK: usize = 5;
pub const WIRED: usize = 6;
pub const BAD_ADDR: usize = 8;
pub const COUNT: usize = 9;
pub const ENTRY_HI: usize = 10;
pub const COMPARE: usize = 11;
pub const STATUS: usize = 12;
pub const CAUSE: usize = 13;
pub const EPC: usize = 14;
pub const PRID: usize = 15;
pub const CONFIG: usize = 16;
pub const LL_ADDR: usize = 17;
/// Reserved on this implementation. Writes have no effect (note 3).
pub const WATCH_LO: usize = 18;
/// Reserved on this implementation. Writes have no effect (note 3).
pub const WATCH_HI: usize = 19;
pub const XCONTEXT: usize = 20;
pub const ECC: usize = 26;
pub const CACHE_ERR: usize = 27;
pub const TAG_LO: usize = 28;
pub const TAG_HI: usize = 29;
pub const ERROR_EPC: usize = 30;

pub const EXL: u64 = 2;
pub const ERL: u64 = 4;
pub const BEV: u64 = 1 << 22;
pub const FR: u64 = 1 << 26;
pub const CU1: u64 = 1 << 29;
pub const BE: u64 = 1 << 15;
pub const BD: u64 = 1 << 31;
pub(crate) const VPN: u64 = 0xc000_00ff_ffff_e000;
pub(crate) const PFN: u64 = 0x3fff_ffff;
const FIXED_CONFIG: u64 = (1 << 17) | (2 << 9) | (2 << 6) | (3 << 4);
const IP7: u64 = 1 << 15;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Cp0 {
    #[id(1)]
    pub(crate) r: [u64; 32],
    #[id(2)]
    phase: bool,
    #[id(3)]
    armed: bool,
    #[id(4)]
    timer: bool,
    #[id(5)]
    pins: u8,
    #[id(6)]
    pub(crate) mode: u16,
}

impl Cp0 {
    pub(crate) fn new(mode: u16) -> Self {
        let mut r = [0; 32];
        r[PRID] = 0x2020;
        r[STATUS] = ERL | BEV;
        r[RANDOM] = 47;
        r[COMPARE] = u64::from(u32::MAX);
        r[CONFIG] = FIXED_CONFIG | ((u64::from(mode) & 256) << 7) | 3;
        Self {
            r,
            phase: false,
            armed: false,
            timer: false,
            pins: 0,
            mode,
        }
    }
    #[must_use]
    pub fn read(&self, reg: usize) -> u64 {
        self.r[reg & 31]
    }
    pub fn write(&mut self, reg: usize, value: u64) {
        let reg = reg & 31;
        let mask = match reg {
            INDEX => 0x8000_003f,
            LO0 | LO1 => PFN,
            CONTEXT => !0x7f_ffff,
            MASK => 0x01ff_e000,
            WIRED => {
                self.r[RANDOM] = 47;
                self.r[WIRED] = (value & 63).min(47);
                return;
            }
            COUNT | LL_ADDR => 0xffff_ffff,
            ENTRY_HI => VPN | 255,
            COMPARE => {
                self.timer = false;
                self.armed = true;
                self.refresh();
                0xffff_ffff
            }
            STATUS => 0xfe57_ffff,
            CAUSE => 0x300,
            EPC | ERROR_EPC => u64::MAX,
            CONFIG => 7,
            XCONTEXT => !0x1_ffff_ffff,
            ECC => 255,
            TAG_LO => 0xffff_ffc5,
            _ => 0,
        };
        self.r[reg] = (self.r[reg] & !mask) | (value & mask);
    }
    fn refresh(&mut self) {
        self.r[CAUSE] = (self.r[CAUSE] & !0xfc00)
            | (u64::from(self.pins & 63) << 10)
            | if self.timer { IP7 } else { 0 };
    }
    pub(crate) fn tick(&mut self, pins: u8) {
        self.pins = pins & 63;
        self.phase = !self.phase;
        if !self.phase {
            self.r[COUNT] = (self.r[COUNT] + 1) & 0xffff_ffff;
            if self.armed && self.mode & 0x800 == 0 && self.r[COUNT] == self.r[COMPARE] {
                self.timer = true;
            }
        }
        self.refresh();
        self.r[RANDOM] = if self.r[RANDOM] <= self.r[WIRED] {
            47
        } else {
            self.r[RANDOM] - 1
        };
    }
    pub(crate) fn pending(&self) -> bool {
        self.r[STATUS] & self.r[CAUSE] & 0xff00 != 0
    }
    pub(crate) fn privilege(&self) -> u64 {
        let s = self.r[STATUS];
        if s & (EXL | ERL) == 0 {
            (s >> 3) & 3
        } else {
            0
        }
    }
    pub(crate) fn extended(&self) -> bool {
        let bit = match self.privilege() {
            0 => 7,
            1 => 6,
            _ => 5,
        };
        self.r[STATUS] & (1 << bit) != 0
    }
    pub(crate) fn wide(&self) -> bool {
        self.privilege() == 0 || self.extended()
    }
    #[must_use]
    pub fn big_endian(&self) -> bool {
        self.r[CONFIG] & BE != 0
    }
    pub(crate) fn fault_address(&mut self, addr: u64, tlb: bool) {
        self.r[BAD_ADDR] = addr;
        if tlb {
            self.r[CONTEXT] = (self.r[CONTEXT] & !0x7f_ffff) | ((addr >> 9) & 0x7f_fff0);
            self.r[XCONTEXT] = (self.r[XCONTEXT] & !0x1_ffff_ffff)
                | ((addr >> 31) & 0x1_8000_0000)
                | ((addr >> 9) & 0x7fff_fff0);
            self.r[ENTRY_HI] = (addr & VPN) | (self.r[ENTRY_HI] & 255);
        }
    }
    pub(crate) fn enter(&mut self, pc: u64, slot: bool, code: u8, cop: u8, miss: bool) -> u64 {
        let nested = self.r[STATUS] & EXL != 0;
        if !nested {
            self.r[EPC] = pc.wrapping_sub(if slot { 4 } else { 0 });
            self.r[CAUSE] = (self.r[CAUSE] & !BD) | if slot { BD } else { 0 };
        }
        self.r[CAUSE] =
            (self.r[CAUSE] & !0x3000_007c) | (u64::from(code) << 2) | (u64::from(cop) << 28);
        let base = if self.r[STATUS] & BEV == 0 {
            0x8000_0000
        } else {
            0xbfc0_0200
        };
        let offset = if nested || !miss {
            0x180
        } else if self.extended() && sign(self.r[BAD_ADDR] as u32) != self.r[BAD_ADDR] {
            0x80
        } else {
            0
        };
        self.r[STATUS] |= EXL;
        sign(base + offset)
    }
    pub(crate) fn eret(&mut self) -> u64 {
        if self.r[STATUS] & ERL == 0 {
            self.r[STATUS] &= !EXL;
            self.r[EPC]
        } else {
            self.r[STATUS] &= !ERL;
            self.r[ERROR_EPC]
        }
    }
    pub(crate) fn valid(&self) -> bool {
        let mut copy = *self;
        copy.refresh();
        let r = &self.r;
        let fixed = Self::new(self.mode);
        copy == *self
            && self.pins < 64
            && r[WIRED] <= r[RANDOM]
            && r[RANDOM] < 48
            && r[PRID] == 0x2020
            && (r[CONFIG] & !7) == (fixed.r[CONFIG] & !7)
            && r[INDEX] & !0x8000_003f == 0
            && (r[COUNT] | r[COMPARE] | r[LL_ADDR]) <= 0xffff_ffff
            && r[ENTRY_HI] & !(VPN | 255) == 0
            && (r[LO0] | r[LO1]) <= PFN
            && r[MASK] & !0x01ff_e000 == 0
            && r[STATUS] & !0xfe57_ffff == 0
            && r[CAUSE] & !0xb000_ff7c == 0
            && r[TAG_LO] & !0xffff_ffc5 == 0
            && r[ECC] <= 255
            && [
                7, WATCH_LO, WATCH_HI, 21, 22, 23, 24, 25, CACHE_ERR, TAG_HI, 31,
            ]
            .iter()
            .all(|&index| r[index] == 0)
    }
}
