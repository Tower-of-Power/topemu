// SPDX-License-Identifier: MPL-2.0
//! Architectural effects from S-SH2. Each requested access captures its address
//! and data before yielding. Re-entry advances to the next operand.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
use crate::decode::{Instruction as I, decode};
use top_bus::{CycleKind, Size};
use top_state::pod_struct;

// Shared by line predecode and the exhaustive architectural dispatch.
macro_rules! register_forms {
    () => {
        I::MovImm
            | I::Mov
            | I::Movt
            | I::SwapB
            | I::SwapW
            | I::Xtrct
            | I::Add
            | I::Sub
            | I::AddImm
            | I::Addc
            | I::Subc
            | I::Negc
            | I::Addv
            | I::Subv
            | I::Neg
            | I::Eq
            | I::EqImm
            | I::Hs
            | I::Hi
            | I::Ge
            | I::Gt
            | I::Pz
            | I::Pl
            | I::Str
            | I::Dt
            | I::Extub
            | I::Extuw
            | I::Extsb
            | I::Extsw
            | I::Div0u
            | I::Div0s
            | I::Div1
            | I::And
            | I::Xor
            | I::Or
            | I::Tst
            | I::Not
            | I::Andi
            | I::Xori
            | I::Ori
            | I::Tsti
            | I::Shll
            | I::Shal
            | I::Rotl
            | I::Rotcl
            | I::Shlr
            | I::Shar
            | I::Rotr
            | I::Rotcr
            | I::Shll2
            | I::Shll8
            | I::Shll16
            | I::Shlr2
            | I::Shlr8
            | I::Shlr16
            | I::Clrt
            | I::Sett
            | I::Nop
    };
}
pub(crate) const fn register_only(op: I) -> bool {
    matches!(op, register_forms!())
}

// These share a sequential register effect, but not the ordinary register
// drain's timing and interrupt rules. LDC Rm,SR can unmask a sampled IRQ.
macro_rules! internal_forms {
    () => {
        I::Mulu
            | I::Muls
            | I::Mul
            | I::Dmulu
            | I::Dmuls
            | I::Clrmac
            | I::StcSr
            | I::StcGbr
            | I::StcVbr
            | I::StsPr
            | I::StsMach
            | I::StsMacl
            | I::LdcGbr
            | I::LdcVbr
            | I::LdsPr
            | I::LdsMach
            | I::LdsMacl
    };
}
pub(crate) const fn internal(op: I) -> bool {
    matches!(op, internal_forms!())
}

macro_rules! store_forms {
    () => {
        I::StoreB
            | I::StoreW
            | I::StoreL
            | I::PushB
            | I::PushW
            | I::PushL
            | I::StoreIndexB
            | I::StoreIndexW
            | I::StoreIndexL
            | I::StoreDispB
            | I::StoreDispW
            | I::StoreDispL
            | I::StoreGlobalB
            | I::StoreGlobalW
            | I::StoreGlobalL
    };
}

pub(crate) const fn store(op: I) -> bool {
    matches!(op, store_forms!())
}

pub(crate) const fn branch(op: I) -> bool {
    matches!(
        op,
        I::Bra
            | I::Bsr
            | I::Braf
            | I::Bsrf
            | I::Jmp
            | I::Jsr
            | I::Rts
            | I::Bt
            | I::Bf
            | I::Bts
            | I::Bfs
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    pub r: [u32; 16],
    pub pc: u32,
    pub sr: u32,
    pub pr: u32,
    pub gbr: u32,
    pub vbr: u32,
    pub mach: u32,
    pub macl: u32,
}
pod_struct!(Registers {1=>r:[u32;16],2=>pc:u32,3=>sr:u32,4=>pr:u32,5=>gbr:u32,6=>vbr:u32,7=>mach:u32,8=>macl:u32});

#[derive(Clone, Copy, Debug)]
pub struct IsaHypotheses {
    /// U-0182. Saturating MAC.W sets MACH bit zero.
    pub macw_overflow_flag: bool,
    /// U-0045. Present the logical second MAC operand to the bus first.
    pub reverse_mac_bus: bool,
    /// U-0183. The untaken conditional delayed branch establishes a slot.
    pub untaken_slot: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Operand {
    pub kind: CycleKind,
    pub size: Size,
    pub address: u32,
    pub data: u32,
}
pod_struct!(Operand {
    1 => kind: CycleKind,
    2 => size: Size,
    3 => address: u32,
    4 => data: u32,
});

impl Operand {
    /// Blank target for decoding a saved access, which overwrites every
    /// field. No access is in progress at power-on.
    const BLANK: Self = Self {
        kind: CycleKind::Read,
        size: Size::Byte,
        address: 0,
        data: 0,
    };
}

impl Default for Operand {
    #[inline]
    fn default() -> Self {
        Self::BLANK
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Access(Operand),
    Retire {
        slots: u16,
        slot_target: Option<u32>,
    },
    Exception {
        vector: u8,
        saved_pc: u32,
    },
    Sleep,
}
fn access(kind: CycleKind, size: Size, address: u32, data: u32) -> Action {
    Action::Access(Operand {
        kind,
        size,
        address,
        data,
    })
}
fn read(size: Size, address: u32) -> Action {
    access(CycleKind::Read, size, address, 0)
}
fn write(size: Size, address: u32, data: u32) -> Action {
    access(CycleKind::Write, size, address, data)
}
#[derive(Clone, Copy)]
pub(crate) struct Load {
    size: Size,
    mode: LoadMode,
}

#[derive(Clone, Copy)]
enum LoadMode {
    Indirect,
    PostIncrement,
    Indexed,
    Displacement,
    ShortDisplacement,
    Global,
    PcRelative,
}

impl Load {
    #[inline]
    pub(crate) const fn decode(op: I) -> Option<Self> {
        use LoadMode as M;
        use Size as S;
        let (size, mode) = match op {
            I::LoadB => (S::Byte, M::Indirect),
            I::LoadW => (S::Word, M::Indirect),
            I::LoadL => (S::Long, M::Indirect),
            I::PopB => (S::Byte, M::PostIncrement),
            I::PopW => (S::Word, M::PostIncrement),
            I::PopL => (S::Long, M::PostIncrement),
            I::LoadIndexB => (S::Byte, M::Indexed),
            I::LoadIndexW => (S::Word, M::Indexed),
            I::LoadIndexL => (S::Long, M::Indexed),
            I::LoadDispB => (S::Byte, M::ShortDisplacement),
            I::LoadDispW => (S::Word, M::ShortDisplacement),
            I::LoadDispL => (S::Long, M::Displacement),
            I::LoadGlobalB => (S::Byte, M::Global),
            I::LoadGlobalW => (S::Word, M::Global),
            I::LoadGlobalL => (S::Long, M::Global),
            I::LoadPcW => (S::Word, M::PcRelative),
            I::LoadPcL => (S::Long, M::PcRelative),
            _ => return None,
        };
        Some(Self { size, mode })
    }

    #[inline]
    pub(crate) fn address(self, regs: &Registers, word: u16, base: u32) -> Operand {
        use LoadMode as M;
        let source = regs.r[usize::from(word >> 4 & 15)];
        let scale = self.size as u32;
        let imm = u32::from(word as u8);
        let address = match self.mode {
            M::Indirect | M::PostIncrement => source,
            M::Indexed => source.wrapping_add(regs.r[0]),
            M::Displacement | M::ShortDisplacement => source.wrapping_add((imm & 15) * scale),
            M::Global => regs.gbr.wrapping_add(imm * scale),
            M::PcRelative => {
                let base = if self.size == Size::Long {
                    base & !3
                } else {
                    base
                };
                base.wrapping_add(imm * scale)
            }
        };
        Operand {
            kind: CycleKind::Read,
            size: self.size,
            address,
            data: 0,
        }
    }

    #[inline]
    pub(crate) fn postincrement(self, regs: &mut Registers, word: u16, address: u32) {
        if matches!(self.mode, LoadMode::PostIncrement) && (word >> 4 & 15) != (word >> 8 & 15) {
            regs.r[usize::from(word >> 4 & 15)] = address.wrapping_add(self.size as u32);
        }
    }

    #[inline]
    pub(crate) fn writeback(self, regs: &mut Registers, word: u16, value: u32) {
        let dest = if matches!(self.mode, LoadMode::ShortDisplacement | LoadMode::Global) {
            0
        } else {
            usize::from(word >> 8 & 15)
        };
        regs.r[dest] = sign(value, self.size);
    }
}

fn sign(v: u32, s: Size) -> u32 {
    match s {
        Size::Byte => v as i8 as u32,
        Size::Word => v as i16 as u32,
        Size::Long => v,
    }
}
impl Registers {
    fn t(&mut self, flag: bool) {
        self.sr = (self.sr & !1) | u32::from(flag);
    }
    fn divide_step(&mut self, n: usize, m: usize) {
        let sign = self.r[n] >> 31;
        let mode = (self.sr >> 9) & 1;
        let subtract = (self.sr >> 8) & 1 == mode;
        self.r[n] = (self.r[n] << 1) | (self.sr & 1);
        let (result, event) = if subtract {
            self.r[n].overflowing_sub(self.r[m])
        } else {
            self.r[n].overflowing_add(self.r[m])
        };
        self.r[n] = result;
        let q = sign ^ u32::from(event) ^ mode;
        self.sr = (self.sr & !0x101) | (q << 8) | u32::from(q == mode);
    }
    fn mac(&mut self, word: bool, left: u32, right: u32, h: IsaHypotheses) {
        let value = |v: u32| {
            if word {
                i64::from(v as i16)
            } else {
                i64::from(v as i32)
            }
        };
        let product = value(left) * value(right);
        let acc = (u64::from(self.mach) << 32 | u64::from(self.macl)) as i64;
        if word && self.sr & 2 != 0 {
            let sum = i64::from(self.macl as i32) + product;
            let clamped = sum.clamp(i64::from(i32::MIN), i64::from(i32::MAX));
            if h.macw_overflow_flag && sum != clamped {
                self.mach |= 1;
            }
            self.macl = clamped as u32;
        } else {
            let sum = if self.sr & 2 != 0 {
                acc.saturating_add(product)
                    .clamp(-(1_i64 << 47), (1_i64 << 47) - 1)
            } else {
                acc.wrapping_add(product)
            };
            self.mach = (sum >> 32) as u32;
            self.macl = sum as u32;
        }
    }
    #[inline]
    pub(crate) fn branch_flow(
        &mut self,
        op: I,
        word: u16,
        untaken_slot: bool,
    ) -> (u32, Option<u32>, u16) {
        let next = self.pc.wrapping_add(2);
        let base = self.pc.wrapping_add(4);
        match op {
            I::Bt | I::Bf | I::Bts | I::Bfs => {
                let taken = (self.sr & 1 != 0) == matches!(op, I::Bt | I::Bts);
                let dest = base.wrapping_add((word as i8 as u32).wrapping_mul(2));
                match op {
                    I::Bt | I::Bf if taken => (dest, None, 3),
                    I::Bts | I::Bfs if taken => (next, Some(dest), 2),
                    I::Bts | I::Bfs if untaken_slot => (next, Some(base), 1),
                    _ => (next, None, 1),
                }
            }
            _ => {
                if matches!(op, I::Bsr | I::Bsrf | I::Jsr) {
                    self.pr = base;
                }
                let rn = usize::from(word >> 8 & 15);
                let dest = match op {
                    I::Bra | I::Bsr => base.wrapping_add(((word << 4) as i16 >> 3) as u32),
                    I::Bsrf | I::Braf => base.wrapping_add(self.r[rn]),
                    I::Rts => self.pr,
                    _ => self.r[rn],
                };
                (next, Some(dest), 2)
            }
        }
    }

    /// One-slot register effects with sequential flow. The caller owns the PC,
    /// delay-slot resolution and pipeline accounting.
    #[inline(never)]
    pub(crate) fn register_effect(&mut self, op: I, word: u16) {
        self.apply_register_form(op, word);
    }

    // Only the register drain embeds the dispatch in its hot loop.
    #[inline(always)]
    #[allow(
        clippy::inline_always,
        clippy::too_many_lines,
        clippy::many_single_char_names
    )]
    pub(crate) fn apply_register_form(&mut self, op: I, word: u16) {
        let n = usize::from(word >> 8 & 15);
        let m = usize::from(word >> 4 & 15);
        let (a, b) = (self.r[n], self.r[m]);
        let t = self.sr & 1;
        let imm = u32::from(word as u8);
        let signed = imm as i8 as u32;
        match op {
            I::MovImm => self.r[n] = signed,
            I::Mov => self.r[n] = b,
            I::Movt => self.r[n] = t,
            I::SwapB => self.r[n] = (b & 0xffff_0000) | u32::from((b as u16).swap_bytes()),
            I::SwapW => self.r[n] = b.rotate_left(16),
            I::Xtrct => self.r[n] = (b << 16) | (a >> 16),
            I::Add => self.r[n] = a.wrapping_add(b),
            I::Sub => self.r[n] = a.wrapping_sub(b),
            I::AddImm => self.r[n] = a.wrapping_add(signed),
            I::Addc => {
                let s = u64::from(a) + u64::from(b) + u64::from(t);
                self.r[n] = s as u32;
                self.t(s >> 32 != 0);
            }
            I::Subc | I::Negc => {
                let lhs = if matches!(op, I::Negc) { 0 } else { a };
                self.r[n] = lhs.wrapping_sub(b).wrapping_sub(t);
                self.t(u64::from(lhs) < u64::from(b) + u64::from(t));
            }
            I::Addv | I::Subv => {
                let (v, overflow) = if matches!(op, I::Addv) {
                    (a as i32).overflowing_add(b as i32)
                } else {
                    (a as i32).overflowing_sub(b as i32)
                };
                self.r[n] = v as u32;
                self.t(overflow);
            }
            I::Neg => self.r[n] = b.wrapping_neg(),
            I::Eq => self.t(a == b),
            I::EqImm => self.t(self.r[0] == signed),
            I::Hs => self.t(a >= b),
            I::Hi => self.t(a > b),
            I::Ge => self.t(a as i32 >= b as i32),
            I::Gt => self.t(a as i32 > b as i32),
            I::Pz => self.t(a as i32 >= 0),
            I::Pl => self.t(a as i32 > 0),
            I::Str => self.t((a ^ b).to_ne_bytes().contains(&0)),
            I::Dt => {
                self.r[n] = a.wrapping_sub(1);
                self.t(a == 1);
            }
            I::Extub => self.r[n] = b & 255,
            I::Extuw => self.r[n] = b & 65535,
            I::Extsb => self.r[n] = sign(b, Size::Byte),
            I::Extsw => self.r[n] = sign(b, Size::Word),
            I::Div0u => self.sr &= !0x301,
            I::Div0s => {
                self.sr =
                    (self.sr & !0x301) | ((a >> 31) << 8) | ((b >> 31) << 9) | ((a ^ b) >> 31);
            }
            I::Div1 => self.divide_step(n, m),
            I::And => self.r[n] = a & b,
            I::Xor => self.r[n] = a ^ b,
            I::Or => self.r[n] = a | b,
            I::Tst => self.t(a & b == 0),
            I::Not => self.r[n] = !b,
            I::Andi => self.r[0] &= imm,
            I::Xori => self.r[0] ^= imm,
            I::Ori => self.r[0] |= imm,
            I::Tsti => self.t(self.r[0] & imm == 0),
            I::Shll | I::Shal | I::Rotl | I::Rotcl => {
                let bit = a >> 31;
                self.r[n] = (a << 1)
                    | match op {
                        I::Rotl => bit,
                        I::Rotcl => t,
                        _ => 0,
                    };
                self.t(bit != 0);
            }
            I::Shlr | I::Shar | I::Rotr | I::Rotcr => {
                self.r[n] = (a >> 1)
                    | match op {
                        I::Rotr => a << 31,
                        I::Rotcr => t << 31,
                        I::Shar => a & 0x8000_0000,
                        _ => 0,
                    };
                self.t(a & 1 != 0);
            }
            I::Shll2 => self.r[n] = a << 2,
            I::Shll8 => self.r[n] = a << 8,
            I::Shll16 => self.r[n] = a << 16,
            I::Shlr2 => self.r[n] = a >> 2,
            I::Shlr8 => self.r[n] = a >> 8,
            I::Shlr16 => self.r[n] = a >> 16,
            I::Clrt => self.t(false),
            I::Sett => self.t(true),
            I::Nop => {}
            _ => unreachable!("register_forms selects this handler"),
        }
    }
    /// Apply a CPU-internal effect. The architectural dispatcher consumes the
    /// slot count. Play charges one issue and resolves the delay slot itself.
    #[inline]
    pub(crate) fn apply_internal_form(&mut self, op: I, word: u16) -> u16 {
        let n = usize::from(word >> 8 & 15);
        let m = usize::from(word >> 4 & 15);
        let (a, b) = (self.r[n], self.r[m]);
        match op {
            I::Mulu => self.macl = (a & 65535) * (b & 65535),
            I::Muls => self.macl = (i32::from(a as i16) * i32::from(b as i16)) as u32,
            I::Mul => {
                self.macl = a.wrapping_mul(b);
                return 2;
            }
            I::Dmulu | I::Dmuls => {
                let prod = if matches!(op, I::Dmuls) {
                    (i64::from(a as i32) * i64::from(b as i32)) as u64
                } else {
                    u64::from(a) * u64::from(b)
                };
                self.mach = (prod >> 32) as u32;
                self.macl = prod as u32;
                return 2;
            }
            I::Clrmac => {
                self.mach = 0;
                self.macl = 0;
            }
            I::LdcGbr => self.gbr = a,
            I::LdcVbr => self.vbr = a,
            I::LdsPr => self.pr = a,
            I::LdsMach => self.mach = a,
            I::LdsMacl => self.macl = a,
            I::StcSr => self.r[n] = self.sr,
            I::StcGbr => self.r[n] = self.gbr,
            I::StcVbr => self.r[n] = self.vbr,
            I::StsPr => self.r[n] = self.pr,
            I::StsMacl => self.r[n] = self.macl,
            I::StsMach => self.r[n] = self.mach,
            _ => unreachable!("internal_forms selects this handler"),
        }
        1
    }

    /// PC remains at the opcode until retirement. `beat` counts completed
    /// operands only; the master separately tracks a posted or granted operand.
    #[allow(clippy::too_many_lines, clippy::many_single_char_names)]
    pub fn execute(
        &mut self,
        word: u16,
        slot: Option<u32>,
        beat: u8,
        values: [u32; 2],
        h: IsaHypotheses,
    ) -> Action {
        self.execute_decoded(decode(word), word, slot, beat, values, h)
    }
    #[inline]
    #[allow(clippy::many_single_char_names)]
    pub(crate) fn store_operand(&mut self, op: I, word: u16) -> Operand {
        let n = usize::from(word >> 8 & 15);
        let m = usize::from(word >> 4 & 15);
        let a = self.r[n];
        let b = self.r[m];
        let imm = u32::from(word as u8);
        let size = match op {
            I::StoreB | I::PushB | I::StoreIndexB | I::StoreDispB | I::StoreGlobalB => Size::Byte,
            I::StoreW | I::PushW | I::StoreIndexW | I::StoreDispW | I::StoreGlobalW => Size::Word,
            _ => Size::Long,
        };
        let scale = size as u32;
        let disp = u32::from(word & 15) * scale;
        let (addr, data) = match op {
            I::PushB | I::PushW | I::PushL => {
                self.r[n] = a.wrapping_sub(scale);
                (self.r[n], b)
            }
            I::StoreIndexB | I::StoreIndexW | I::StoreIndexL => (self.r[0].wrapping_add(a), b),
            I::StoreDispB | I::StoreDispW => (b.wrapping_add(disp), self.r[0]),
            I::StoreDispL => (a.wrapping_add(disp), b),
            I::StoreGlobalB | I::StoreGlobalW | I::StoreGlobalL => {
                (self.gbr.wrapping_add(imm * scale), self.r[0])
            }
            _ => (a, b),
        };
        Operand {
            kind: CycleKind::Write,
            size,
            address: addr,
            data: data
                & match size {
                    Size::Byte => 255,
                    Size::Word => 65535,
                    Size::Long => u32::MAX,
                },
        }
    }

    #[allow(clippy::too_many_lines, clippy::many_single_char_names)]
    pub(crate) fn execute_decoded(
        &mut self,
        op: I,
        word: u16,
        slot: Option<u32>,
        beat: u8,
        values: [u32; 2],
        h: IsaHypotheses,
    ) -> Action {
        let n = usize::from(word >> 8 & 15);
        let m = usize::from(word >> 4 & 15);
        let a = self.r[n];
        let imm = u32::from(word as u8);
        let p = self.pc;
        let next = p.wrapping_add(2);
        let base = slot.map_or(p.wrapping_add(4), |v| v.wrapping_add(2));
        let mut after = slot.unwrap_or(next);
        let mut target = None;
        let mut slots = 1;
        if let Some(dest) = slot {
            if matches!(
                op,
                I::Bra
                    | I::Bsr
                    | I::Braf
                    | I::Bsrf
                    | I::Jsr
                    | I::Jmp
                    | I::Rts
                    | I::Rte
                    | I::Bt
                    | I::Bf
                    | I::Bts
                    | I::Bfs
                    | I::Trapa
                    | I::Illegal
            ) {
                return Action::Exception {
                    vector: 6,
                    saved_pc: dest,
                };
            }
        }
        match op {
            register_forms!() => self.register_effect(op, word),
            internal_forms!() => slots = self.apply_internal_form(op, word),
            I::Macw | I::Macl => {
                let short = matches!(op, I::Macw);
                let size = if short { Size::Word } else { Size::Long };
                if beat < 2 {
                    let reg = if (beat == 0) == h.reverse_mac_bus {
                        m
                    } else {
                        n
                    };
                    let pointer = self.r[reg];
                    let addr = if n == m && h.reverse_mac_bus {
                        if beat == 0 {
                            pointer.wrapping_add(size as u32)
                        } else {
                            pointer.wrapping_sub(size as u32)
                        }
                    } else {
                        pointer
                    };
                    self.r[reg] = pointer.wrapping_add(size as u32);
                    return read(size, addr);
                }
                self.mac(short, values[0], values[1], h);
                slots = 3;
            }
            I::Bt
            | I::Bf
            | I::Bts
            | I::Bfs
            | I::Bra
            | I::Bsr
            | I::Bsrf
            | I::Braf
            | I::Jmp
            | I::Jsr
            | I::Rts => {
                (after, target, slots) = self.branch_flow(op, word, h.untaken_slot);
            }
            I::Rte => {
                if beat < 2 {
                    let sp = self.r[15];
                    self.r[15] = sp.wrapping_add(4);
                    return read(Size::Long, sp);
                }
                self.sr = values[1] & 0x3f3;
                target = Some(values[0]);
                slots = 4;
            }
            I::Trapa => {
                return Action::Exception {
                    vector: imm as u8,
                    saved_pc: next,
                };
            }
            I::Illegal => {
                return Action::Exception {
                    vector: 4,
                    saved_pc: p,
                };
            }
            I::Sleep => {
                self.pc = after;
                return Action::Sleep;
            }
            I::LdcSr => self.sr = a & 0x3f3,
            I::PushSr | I::PushGbr | I::PushVbr | I::PushPr | I::PushMacl | I::PushMach => {
                slots = if matches!(op, I::PushSr | I::PushGbr | I::PushVbr) {
                    2
                } else {
                    1
                };
                if beat == 0 {
                    self.r[n] = a.wrapping_sub(4);
                    return write(
                        Size::Long,
                        self.r[n],
                        match op {
                            I::PushSr => self.sr,
                            I::PushGbr => self.gbr,
                            I::PushVbr => self.vbr,
                            I::PushPr => self.pr,
                            I::PushMacl => self.macl,
                            _ => self.mach,
                        },
                    );
                }
            }
            I::PopSr | I::PopGbr | I::PopVbr | I::PopPr | I::PopMach | I::PopMacl => {
                if beat == 0 {
                    self.r[n] = a.wrapping_add(4);
                    return read(Size::Long, a);
                }
                slots = if matches!(op, I::PopSr | I::PopGbr | I::PopVbr) {
                    3
                } else {
                    1
                };
                match op {
                    I::PopSr => self.sr = values[0] & 0x3f3,
                    I::PopGbr => self.gbr = values[0],
                    I::PopVbr => self.vbr = values[0],
                    I::PopPr => self.pr = values[0],
                    I::PopMach => self.mach = values[0],
                    _ => self.macl = values[0],
                }
            }
            I::Mova => self.r[0] = (base & !3).wrapping_add(imm * 4),
            I::TstByte | I::AndByte | I::XorByte | I::OrByte | I::Tas => {
                let tas = matches!(op, I::Tas);
                let address = if tas {
                    a
                } else {
                    self.gbr.wrapping_add(self.r[0])
                };
                if beat == 0 {
                    return access(
                        if tas {
                            CycleKind::RmwRead
                        } else {
                            CycleKind::Read
                        },
                        Size::Byte,
                        address,
                        0,
                    );
                }
                slots = if tas { 4 } else { 3 };
                if beat == 1 {
                    let v = values[0] & 255;
                    let out = match op {
                        I::AndByte => v & imm,
                        I::XorByte => v ^ imm,
                        I::OrByte => v | imm,
                        I::Tas => {
                            self.t(v == 0);
                            v | 128
                        }
                        _ => {
                            self.t(v & imm == 0);
                            v
                        }
                    };
                    if !matches!(op, I::TstByte) {
                        return access(
                            if tas {
                                CycleKind::RmwWrite
                            } else {
                                CycleKind::Write
                            },
                            Size::Byte,
                            address,
                            out,
                        );
                    }
                }
            }
            I::LoadB
            | I::LoadW
            | I::LoadL
            | I::PopB
            | I::PopW
            | I::PopL
            | I::LoadIndexB
            | I::LoadIndexW
            | I::LoadIndexL
            | I::LoadDispB
            | I::LoadDispW
            | I::LoadDispL
            | I::LoadPcW
            | I::LoadPcL
            | I::LoadGlobalB
            | I::LoadGlobalW
            | I::LoadGlobalL => {
                let load = Load::decode(op).expect("load form");
                if beat == 0 {
                    let operand = load.address(self, word, base);
                    load.postincrement(self, word, operand.address);
                    return Action::Access(operand);
                }
                load.writeback(self, word, values[0]);
            }
            store_forms!() => {
                if beat == 0 {
                    return Action::Access(self.store_operand(op, word));
                }
            }
        }
        self.pc = after;
        Action::Retire {
            slots,
            slot_target: target,
        }
    }
}
