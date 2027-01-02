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
use top_sh_int as sh;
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

    /// The register that receives the value.
    #[inline]
    pub(crate) fn destination(self, word: u16) -> usize {
        if matches!(self.mode, LoadMode::ShortDisplacement | LoadMode::Global) {
            0
        } else {
            usize::from(word >> 8 & 15)
        }
    }

    /// The registers that form the address, one bit each.
    pub(crate) fn sources(self, word: u16) -> u16 {
        let source = 1 << (word >> 4 & 15);
        match self.mode {
            LoadMode::Global | LoadMode::PcRelative => 0,
            LoadMode::Indexed => source | 1,
            _ => source,
        }
    }

    #[inline]
    pub(crate) fn writeback(self, regs: &mut Registers, word: u16, value: u32) {
        regs.r[self.destination(word)] = sign(value, self.size);
    }
}

/// The registers that form the address of a store, one bit each, and the one
/// that holds its data. They follow [`Registers::store_operand`].
pub(crate) fn store_registers(op: I, word: u16) -> (u16, usize) {
    let n = 1 << (word >> 8 & 15);
    let m = usize::from(word >> 4 & 15);
    match op {
        I::StoreIndexB | I::StoreIndexW | I::StoreIndexL => (n | 1, m),
        I::StoreDispB | I::StoreDispW => (1 << m, 0),
        I::StoreGlobalB | I::StoreGlobalW | I::StoreGlobalL => (0, 0),
        _ => (n, m),
    }
}

pub(crate) fn sign(v: u32, s: Size) -> u32 {
    match s {
        Size::Byte => sh::exts_b(v),
        Size::Word => sh::exts_w(v),
        Size::Long => v,
    }
}
impl Registers {
    fn t(&mut self, flag: bool) {
        self.sr = (self.sr & !sh::sr::T) | u32::from(flag);
    }
    fn divide_step(&mut self, n: usize, m: usize) {
        let sign = self.r[n] >> 31;
        // SH-1/SH-2 manual §6.19 reads the divisor after the shift when m == n.
        self.r[n] = (self.r[n] << 1) | (self.sr & sh::sr::T);
        let (result, sr) = sh::div1_step(sign, self.r[n], self.r[m], self.sr);
        self.r[n] = result;
        self.sr = sr;
    }
    fn mac(&mut self, word: bool, left: u32, right: u32, h: IsaHypotheses) {
        let saturated = self.sr & sh::sr::S != 0;
        if word {
            if saturated {
                let (macl, overflow) = sh::mac_w_sat(self.macl, left, right);
                if h.macw_overflow_flag && overflow {
                    self.mach |= 1;
                }
                self.macl = macl;
            } else {
                (self.mach, self.macl) = sh::mac_w_unsat(self.mach, self.macl, left, right);
            }
        } else if saturated {
            // Kept separate from top-sh7750: SH-2 saturates the full 64-bit
            // accumulator into [-2^47, 2^47 - 1], while SH-4 sign-extends the
            // low 48 bits first (U-5206).
            let product = i64::from(left as i32) * i64::from(right as i32);
            let acc = (u64::from(self.mach) << 32 | u64::from(self.macl)) as i64;
            let sum = acc
                .saturating_add(product)
                .clamp(-(1_i64 << 47), (1_i64 << 47) - 1);
            self.mach = (sum >> 32) as u32;
            self.macl = sum as u32;
        } else {
            (self.mach, self.macl) = sh::mac_l_unsat(self.mach, self.macl, left, right);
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
        let n = sh::rn(word);
        let m = sh::rm(word);
        let (a, b) = (self.r[n], self.r[m]);
        // Read T and extend immediates only in the arms that need them.
        // Keeping all three live across this dispatch spills the fetch hint
        // when the register forms are inlined into a stretch.
        match op {
            I::MovImm => self.r[n] = sh::simm8(word) as u32,
            I::Mov => self.r[n] = b,
            I::Movt => self.r[n] = self.sr & sh::sr::T,
            I::SwapB => self.r[n] = sh::swap_b(b),
            I::SwapW => self.r[n] = sh::swap_w(b),
            I::Xtrct => self.r[n] = sh::xtrct(a, b),
            I::Add => self.r[n] = a.wrapping_add(b),
            I::Sub => self.r[n] = a.wrapping_sub(b),
            I::AddImm => self.r[n] = a.wrapping_add(sh::simm8(word) as u32),
            I::Addc => {
                let (v, carry) = sh::addc(a, b, self.sr & sh::sr::T != 0);
                self.r[n] = v;
                self.t(carry);
            }
            I::Subc | I::Negc => {
                let lhs = if matches!(op, I::Negc) { 0 } else { a };
                let (v, borrow) = sh::subc(lhs, b, self.sr & sh::sr::T != 0);
                self.r[n] = v;
                self.t(borrow);
            }
            I::Addv | I::Subv => {
                let (v, overflow) = if matches!(op, I::Addv) {
                    sh::addv(a, b)
                } else {
                    sh::subv(a, b)
                };
                self.r[n] = v;
                self.t(overflow);
            }
            I::Neg => self.r[n] = sh::neg(b),
            I::Eq => self.t(sh::cmp_eq(a, b)),
            I::EqImm => self.t(sh::cmp_eq(self.r[0], sh::simm8(word) as u32)),
            I::Hs => self.t(sh::cmp_hs(a, b)),
            I::Hi => self.t(sh::cmp_hi(a, b)),
            I::Ge => self.t(sh::cmp_ge(a, b)),
            I::Gt => self.t(sh::cmp_gt(a, b)),
            I::Pz => self.t(sh::cmp_pz(a)),
            I::Pl => self.t(sh::cmp_pl(a)),
            I::Str => self.t(sh::cmp_str(a, b)),
            I::Dt => {
                let (v, zero) = sh::dt(a);
                self.r[n] = v;
                self.t(zero);
            }
            I::Extub => self.r[n] = sh::extu_b(b),
            I::Extuw => self.r[n] = sh::extu_w(b),
            I::Extsb => self.r[n] = sh::exts_b(b),
            I::Extsw => self.r[n] = sh::exts_w(b),
            I::Div0u => self.sr = sh::div0u(self.sr),
            I::Div0s => self.sr = sh::div0s(a, b, self.sr),
            I::Div1 => self.divide_step(n, m),
            I::And => self.r[n] = a & b,
            I::Xor => self.r[n] = a ^ b,
            I::Or => self.r[n] = a | b,
            I::Tst => self.t(sh::tst(a, b)),
            I::Not => self.r[n] = !b,
            I::Andi => self.r[0] &= sh::imm8(word),
            I::Xori => self.r[0] ^= sh::imm8(word),
            I::Ori => self.r[0] |= sh::imm8(word),
            I::Tsti => self.t(sh::tst(self.r[0], sh::imm8(word))),
            I::Shll | I::Shal | I::Rotl | I::Rotcl => {
                let (v, carry) = match op {
                    I::Rotl => sh::rotl(a),
                    I::Rotcl => sh::rotcl(a, self.sr & sh::sr::T != 0),
                    _ => sh::shll(a),
                };
                self.r[n] = v;
                self.t(carry);
            }
            I::Shlr | I::Shar | I::Rotr | I::Rotcr => {
                let (v, carry) = match op {
                    I::Rotr => sh::rotr(a),
                    I::Rotcr => sh::rotcr(a, self.sr & sh::sr::T != 0),
                    I::Shar => sh::shar(a),
                    _ => sh::shlr(a),
                };
                self.r[n] = v;
                self.t(carry);
            }
            I::Shll2 => self.r[n] = sh::shll2(a),
            I::Shll8 => self.r[n] = sh::shll8(a),
            I::Shll16 => self.r[n] = sh::shll16(a),
            I::Shlr2 => self.r[n] = sh::shlr2(a),
            I::Shlr8 => self.r[n] = sh::shlr8(a),
            I::Shlr16 => self.r[n] = sh::shlr16(a),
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
        let n = sh::rn(word);
        let m = sh::rm(word);
        let (a, b) = (self.r[n], self.r[m]);
        match op {
            I::Mulu => self.macl = sh::mulu_w(a, b),
            I::Muls => self.macl = sh::muls_w(a, b),
            I::Mul => {
                self.macl = sh::mul_l(a, b);
                return 2;
            }
            I::Dmulu => {
                (self.mach, self.macl) = sh::dmulu_l(a, b);
                return 2;
            }
            I::Dmuls => {
                (self.mach, self.macl) = sh::dmuls_l(a, b);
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
    /// The access of a store. [`Self::predecrement`] applies its side effect.
    #[inline]
    #[allow(clippy::many_single_char_names)]
    pub(crate) fn store_operand(&self, op: I, word: u16) -> Operand {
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
            I::PushB | I::PushW | I::PushL => (a.wrapping_sub(scale), b),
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

    /// A store with predecrement leaves its address in the pointer.
    #[inline]
    pub(crate) fn predecrement(&mut self, op: I, word: u16, address: u32) {
        if matches!(op, I::PushB | I::PushW | I::PushL) {
            self.r[usize::from(word >> 8 & 15)] = address;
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
                            let (written, zero) = sh::tas_byte(v as u8);
                            self.t(zero);
                            u32::from(written)
                        }
                        _ => {
                            self.t(sh::tst(v, imm));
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
                    let operand = self.store_operand(op, word);
                    self.predecrement(op, word, operand.address);
                    return Action::Access(operand);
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
