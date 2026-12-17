// SPDX-License-Identifier: MPL-2.0
//! Operand actions. Only the engine issues cycles or advances a program.
#![allow(clippy::many_single_char_names)]
use super::{Act, Decode, Instruction, Mode, Operand, Path, Registers, mask, short, sx};
const S: u8 = 128;
const Z: u8 = 64;
const H: u8 = 16;
const V: u8 = 4;
const N: u8 = 2;
const C: u8 = 1;
fn flag(test: bool, bit: u8) -> u8 {
    if test { bit } else { 0 }
}
fn sz(x: u32, w: u8) -> u8 {
    flag(x & (1 << (w * 8 - 1)) != 0, S) | flag(x & mask(w) == 0, Z)
}
fn parity(x: u32, w: u8) -> u8 {
    sz(x, w) | flag(w != 4 && (x & mask(w)).count_ones() % 2 == 0, V)
}
impl Registers {
    fn flags(&self) -> u8 {
        self.sr as u8
    }
    fn set(&mut self, f: u8) {
        self.sr = (self.sr & 0xff00) | u16::from(f & 0xd7);
    }
    fn update(&mut self, bits: u8, value: u8) {
        self.set((self.flags() & !bits) | (value & bits));
    }
    fn condition(&self, cc: u8) -> bool {
        let f = self.flags();
        let lt = (f & S != 0) ^ (f & V != 0);
        let yes = match cc & 7 {
            0 => false,
            1 => lt,
            2 => lt || f & Z != 0,
            3 => f & (Z | C) != 0,
            4 => f & V != 0,
            5 => f & S != 0,
            6 => f & Z != 0,
            _ => f & C != 0,
        };
        yes ^ (cc & 8 != 0)
    }
    pub(super) fn address(&mut self, d: &Decode) -> u32 {
        let [lead, b, c, e, ..] = d.bytes;
        let base = self.read(short(lead, 4), 4);
        let r = self.read(b, 4);
        match d.prefix().mode {
            Mode::Base | Mode::Short | Mode::Extended => 0,
            Mode::Ind => base,
            Mode::Disp8 => base.wrapping_add(b as i8 as u32),
            Mode::Abs8 => u32::from(b),
            Mode::Abs16 => u32::from(u16::from_le_bytes([b, c])),
            Mode::Abs24 => u32::from_le_bytes([b, c, e, 0]),
            Mode::ExtInd => r,
            Mode::Disp16 => r.wrapping_add(i16::from_le_bytes([c, e]) as u32),
            Mode::Index8 | Mode::Index16 => {
                let w = if b == 3 { 1 } else { 2 };
                self.read(c, 4).wrapping_add(sx(self.read(e, w), w))
            }
            Mode::Pre | Mode::Post => {
                let step = [1, 2, 4, 0][usize::from(b & 3)];
                let pre = d.prefix().mode == Mode::Pre;
                let next = if pre {
                    r.wrapping_sub(step)
                } else {
                    r.wrapping_add(step)
                };
                self.write(b, 4, next);
                if pre { next } else { r }
            }
            Mode::Ldar => d
                .start
                .wrapping_add(4)
                .wrapping_add(i16::from_le_bytes([c, e]) as u32),
        }
    }
    fn value(&self, d: &Decode, i: Instruction<'_>, o: Operand) -> u32 {
        match o {
            Operand::Reg | Operand::Short | Operand::A | Operand::Wa => {
                self.read(i.reg(o), i.form.width)
            }
            // Even short codes multiply the named byte, then store into
            // the enclosing word just like odd codes (§6.4, U-1305).
            Operand::Wide | Operand::Pair
                if i.form.width == 1 && matches!(i.form.act, Act::Mul | Act::Muls) =>
            {
                self.read(i.reg(o), 1)
            }
            Operand::Wide | Operand::Pair => self.read(i.reg(o), 2 * i.form.width),
            Operand::Mem
            | Operand::Direct
            | Operand::Fixed
            | Operand::Source
            | Operand::Pointer => d.data,
            Operand::Flags => u32::from(self.flags()),
            Operand::Status => u32::from(self.sr),
            Operand::Small => u32::from(i.small()),
            Operand::Nibble => i.imm() & 15,
            Operand::Address => d.ea,
            Operand::Rel8 => sx(i.imm(), 1),
            Operand::Rel16 => sx(i.imm(), 2),
            Operand::Literal if i.form.act == Act::Ldx => u32::from(i.bytes[4]),
            Operand::Literal if i.form.left == Operand::Direct => i.imm() >> 8,
            _ => i.imm(),
        }
    }
    fn store(&mut self, d: &mut Decode, i: Instruction<'_>, o: Operand, v: u32) {
        match o {
            Operand::Flags => self.set(v as u8),
            Operand::Status => self.set_sr(v as u16),
            Operand::Mem | Operand::Direct | Operand::Fixed | Operand::Dest => d.data = v,
            Operand::Wide | Operand::Pair => self.write(i.reg(o), i.form.width * 2, v),
            _ => self.write(i.reg(o), i.form.width, v),
        }
    }
    pub(super) fn select(&mut self, d: &mut Decode) {
        let copy = *d;
        let Some(i) = copy.instruction() else { return };
        let f = i.form;
        d.other = match f.path {
            Path::Mask => i.small() == 7,
            Path::Index => self.read(0xe0, 1) & 8 != 0,
            Path::Branch if f.act == Act::Djnz => {
                let r = i.reg(Operand::Reg);
                let new = self.read(r, f.width).wrapping_sub(1) & mask(f.width);
                self.write(r, f.width, new);
                new == 0
            }
            Path::Branch => !self.condition(i.opcode()),
            _ => false,
        };
        d.target = match f.act {
            Act::Jr | Act::Djnz => self.pc.wrapping_add(sx(i.imm(), 1)),
            Act::Jrl | Act::Calr => self.pc.wrapping_add(sx(i.imm(), 2)),
            Act::Jp | Act::Call if i.prefix.mode == Mode::Base => i.imm(),
            _ => d.ea,
        };
        match f.act {
            Act::Swi => d.vector = i.small() * 4,
            Act::Unlk => self.index[3] = self.read(i.reg(Operand::Reg), 4),
            Act::Ldx => d.ea = u32::from(d.bytes[2]),
            Act::Ld if f.left == Operand::Direct => d.ea = i.imm() & 255,
            Act::Ldi | Act::Ldir | Act::Ldd | Act::Lddr => {
                d.ea = self.read(i.reg(Operand::Source), 4);
                d.target = self.read(i.reg(Operand::Dest), 4);
            }
            Act::Cpi | Act::Cpir | Act::Cpd | Act::Cpdr => {
                d.ea = self.read(i.reg(Operand::Pointer), 4);
            }
            _ => {}
        }
    }
    pub(super) fn shift_count(&self, i: Instruction<'_>) -> u8 {
        if i.form.left == Operand::Mem {
            return 1;
        }
        let count = if i.form.left == Operand::A {
            self.read(0xe0, 1)
        } else {
            i.imm()
        } & 15;
        if count == 0 { 16 } else { count as u8 }
    }
    fn arithmetic(&mut self, x: u32, y: u32, w: u8, sub: bool, carry: bool) -> u32 {
        let c = u32::from(carry && self.flags() & C != 0);
        let m = mask(w);
        let sign = (m >> 1) + 1;
        let r = if sub {
            x.wrapping_sub(y).wrapping_sub(c)
        } else {
            x.wrapping_add(y).wrapping_add(c)
        } & m;
        let out = if sub {
            u64::from(x) < u64::from(y) + u64::from(c)
        } else {
            u64::from(x) + u64::from(y) + u64::from(c) > u64::from(m)
        };
        let overflow = (x ^ r) & (if sub { x ^ y } else { !(x ^ y) }) & sign != 0;
        self.set(
            sz(r, w)
                | flag(out, C)
                | flag(sub, N)
                | flag(overflow, V)
                | flag(w != 4 && (x ^ y ^ r) & 16 != 0, H),
        );
        r
    }
    fn adjust(&mut self, x: u32) -> u32 {
        let f = self.flags();
        let correction = if f & H != 0 || x & 15 > 9 { 6 } else { 0 }
            + if f & C != 0 || x > 0x99 { 0x60 } else { 0 };
        let y = if f & N != 0 {
            x.wrapping_sub(correction)
        } else {
            x + correction
        };
        self.set((f & (N | C)) | parity(y, 1) | flag(y > 255, C) | ((x ^ y) as u8 & H));
        y
    }
    fn divide(&mut self, x: u32, y: u32, w: u8, signed: bool) -> u32 {
        let m = mask(w);
        let bits = w * 8;
        if y == 0 {
            self.update(V, V);
            return ((x & m) << bits) | (!(x >> bits) & m);
        }
        let (num, den, lo, hi) = if signed {
            (
                i64::from(sx(x, w * 2) as i32),
                i64::from(sx(y, w) as i32),
                -i64::from(m / 2) - 1,
                i64::from(m / 2),
            )
        } else {
            (i64::from(x), i64::from(y), 0, i64::from(m))
        };
        let q = num / den;
        self.update(V, flag(!(lo..=hi).contains(&q), V));
        (q as u32 & m) | (((num % den) as u32) << bits)
    }
    fn block(&mut self, d: &mut Decode, i: Instruction<'_>, compare: bool, down: bool) {
        let w = i.form.width;
        let c = self.flags() & C;
        if compare {
            self.arithmetic(self.read(0xe0, w), d.data, w, true, false);
            self.update(C, c);
        } else {
            self.update(H | N, 0);
        }
        let step = if down {
            0u32.wrapping_sub(u32::from(w))
        } else {
            u32::from(w)
        };
        let src = i.reg(if compare {
            Operand::Pointer
        } else {
            Operand::Source
        });
        self.write(src, 4, d.ea.wrapping_add(step));
        if !compare {
            self.write(i.reg(Operand::Dest), 4, d.target.wrapping_add(step));
        }
        let count = self.read(0xe4, 2).wrapping_sub(1) & 65535;
        self.write(0xe4, 2, count);
        self.update(V, flag(count != 0, V));
        d.other = i.form.path == Path::Element && (count == 0 || compare && self.flags() & Z != 0);
    }
    fn rotate(&mut self, mut x: u32, i: Instruction<'_>) -> u32 {
        let w = i.form.width;
        let top = w * 8 - 1;
        let mut c = u32::from(self.flags() & C);
        let count = self.shift_count(i);
        let op = i.form.act;
        macro_rules! step {
            ($n:literal) => {
                if count >= $n {
                    let old = c;
                    if matches!(op, Act::Rrc | Act::Rr | Act::Sra | Act::Srl) {
                        c = x & 1;
                        x = (x >> 1)
                            | (match op {
                                Act::Rrc => c,
                                Act::Rr => old,
                                Act::Sra => x >> top,
                                _ => 0,
                            } << top);
                    } else {
                        c = x >> top;
                        x = ((x << 1) & mask(w))
                            | match op {
                                Act::Rlc => c,
                                Act::Rl => old,
                                _ => 0,
                            };
                    }
                }
            };
        }
        step!(1);
        step!(2);
        step!(3);
        step!(4);
        step!(5);
        step!(6);
        step!(7);
        step!(8);
        step!(9);
        step!(10);
        step!(11);
        step!(12);
        step!(13);
        step!(14);
        step!(15);
        step!(16);
        self.set(parity(x, w) | c as u8);
        x
    }
    fn bit_op(&mut self, d: &mut Decode, i: Instruction<'_>, index: u32, x: u32) {
        // High A indices suppress byte operations (§4.6). Immediate indices
        // alias within the operand width (§6.4, U-1305).
        if i.form.width == 1 && i.form.left == Operand::A && index & 8 != 0 {
            return;
        }
        let bit = 1 << (index & if i.form.width == 1 { 7 } else { 15 });
        let f = self.flags();
        let set = x & bit != 0;
        let c = f & C != 0;
        let op = i.form.act;
        if matches!(op, Act::Bit | Act::Tset) {
            self.set((f & C) | H | flag(!set, Z));
        }
        let v = match op {
            Act::Bit => return,
            Act::Res => x & !bit,
            Act::Set | Act::Tset => x | bit,
            Act::Chg => x ^ bit,
            Act::Stcf => {
                if c {
                    x | bit
                } else {
                    x & !bit
                }
            }
            _ => {
                self.update(
                    C,
                    flag(
                        match op {
                            Act::Andcf => set && c,
                            Act::Orcf => set || c,
                            Act::Xorcf => set ^ c,
                            _ => set,
                        },
                        C,
                    ),
                );
                return;
            }
        };
        self.store(d, i, i.form.right, v);
    }
    fn modulo(x: u32, m: u32, s: u32, down: bool) -> u32 {
        let residue = x & m;
        match (down, residue) {
            (true, 0) => x + m,
            (true, _) => x.wrapping_sub(s),
            (false, n) if n == m => x.wrapping_sub(m),
            _ => x + s,
        }
    }
    fn scan(&mut self, x: u32, back: bool) {
        self.update(V, flag(x == 0, V));
        if x != 0 {
            self.write(0xe0, 1, if back { x.ilog2() } else { x.trailing_zeros() });
        }
    }
    fn nibble(&mut self, x: u32, right: bool) -> u32 {
        let a = self.read(0xe0, 1);
        let (new, mem) = if right {
            ((a & 0xf0) | (x & 15), ((a & 15) << 4) | (x >> 4))
        } else {
            ((a & 0xf0) | (x >> 4), (x << 4) | (a & 15))
        };
        self.write(0xe0, 1, new);
        self.set((self.flags() & C) | parity(new, 1));
        mem
    }
    fn inc_dec(&mut self, x: u32, count: u32, i: Instruction<'_>, down: bool) -> u32 {
        let old = self.flags();
        let w = i.form.width;
        let r = self.arithmetic(x, if count == 0 { 8 } else { count }, w, down, false);
        if w != 1 && i.form.right == Operand::Reg {
            self.set(old);
        } else {
            self.update(C, old);
        }
        r
    }
    #[allow(clippy::too_many_lines)] // One separately sealed arm per ISA action.
    pub(super) fn apply(&mut self, d: &mut Decode) {
        let copy = *d;
        let Some(i) = copy.instruction() else { return };
        let form = i.form;
        let w = form.width;
        let l = form.left;
        let r = form.right;
        let x = self.value(d, i, l);
        let y = self.value(d, i, r);
        let f = self.flags();
        #[allow(clippy::match_same_arms)]
        let result = match form.act {
            // tablegen: Adc
            Act::Adc => self.arithmetic(x, y, w, false, true),
            // tablegen: And
            Act::And => {
                let z = x & y;
                self.set(parity(z, w) | H);
                z
            }
            // tablegen: Andcf
            Act::Andcf => {
                self.bit_op(d, i, x, y);
                return;
            }
            // tablegen: Bit
            Act::Bit => {
                self.bit_op(d, i, x, y);
                return;
            }
            // tablegen: Bs1b
            Act::Bs1b => {
                self.scan(y, true);
                return;
            }
            // tablegen: Bs1f
            Act::Bs1f => {
                self.scan(y, false);
                return;
            }
            // tablegen: Call
            Act::Call => return,
            // tablegen: Calr
            Act::Calr => return,
            // tablegen: Ccf
            Act::Ccf => {
                self.update(H | N | C, !f & C);
                return;
            }
            // tablegen: Chg
            Act::Chg => {
                self.bit_op(d, i, x, y);
                return;
            }
            // tablegen: Cp
            Act::Cp => {
                self.arithmetic(x, y, w, true, false);
                return;
            }
            // tablegen: Cpd
            Act::Cpd => {
                self.block(d, i, true, true);
                return;
            }
            // tablegen: Cpdr
            Act::Cpdr => {
                self.block(d, i, true, true);
                return;
            }
            // tablegen: Cpi
            Act::Cpi => {
                self.block(d, i, true, false);
                return;
            }
            // tablegen: Cpir
            Act::Cpir => {
                self.block(d, i, true, false);
                return;
            }
            // tablegen: Cpl
            Act::Cpl => {
                self.set(f | N | H);
                !x
            }
            // tablegen: Daa
            Act::Daa => self.adjust(x),
            // tablegen: Dec
            Act::Dec => {
                let z = self.inc_dec(y, x, i, true);
                self.store(d, i, r, z);
                return;
            }
            // tablegen: Decf
            Act::Decf => {
                let bank = self.bank().wrapping_sub(1) & 3;
                self.set_sr((self.sr & !0x300) | (u16::from(bank) << 8));
                return;
            }
            // tablegen: Div
            Act::Div => self.divide(x, y, w, false),
            // tablegen: Divs
            Act::Divs => self.divide(x, y, w, true),
            // tablegen: Djnz
            Act::Djnz => return,
            // tablegen: Ei
            Act::Ei => {
                self.sr = (self.sr & !0x7000) | ((x as u16) << 12);
                return;
            }
            // tablegen: Ex
            Act::Ex => {
                if l == Operand::Flags {
                    self.set(self.f_alt);
                    self.f_alt = f;
                    return;
                }
                self.store(d, i, r, x);
                y
            }
            // tablegen: Exts
            Act::Exts => sx(x, w / 2),
            // tablegen: Extz
            Act::Extz => x & mask(w / 2),
            // tablegen: Halt
            Act::Halt => return,
            // tablegen: Inc
            Act::Inc => {
                let z = self.inc_dec(y, x, i, false);
                self.store(d, i, r, z);
                return;
            }
            // tablegen: Incf
            Act::Incf => {
                self.set_sr(self.sr.wrapping_add(256));
                return;
            }
            // tablegen: Jp
            Act::Jp => return,
            // tablegen: Jr
            Act::Jr => return,
            // tablegen: Jrl
            Act::Jrl => return,
            // tablegen: Ld
            Act::Ld => y,
            // tablegen: Lda
            Act::Lda => d.ea,
            // tablegen: Ldar
            Act::Ldar => d.ea,
            // tablegen: Ldc
            Act::Ldc => {
                if l == Operand::Control {
                    self.control(i.imm() as u8, w, Some(y));
                    return;
                }
                self.control(i.imm() as u8, w, None)
            }
            // tablegen: Ldcf
            Act::Ldcf => {
                self.bit_op(d, i, x, y);
                return;
            }
            // tablegen: Ldd
            Act::Ldd => {
                self.block(d, i, false, true);
                return;
            }
            // tablegen: Lddr
            Act::Lddr => {
                self.block(d, i, false, true);
                return;
            }
            // tablegen: Ldf
            Act::Ldf => {
                self.set_sr((self.sr & !0x300) | (((x & 3) as u16) << 8));
                return;
            }
            // tablegen: Ldi
            Act::Ldi => {
                self.block(d, i, false, false);
                return;
            }
            // tablegen: Ldir
            Act::Ldir => {
                self.block(d, i, false, false);
                return;
            }
            // tablegen: Ldx
            Act::Ldx => y,
            // tablegen: Link
            Act::Link => {
                let sp = self.index[3];
                self.store(d, i, l, sp);
                self.index[3] = sp.wrapping_add(y);
                return;
            }
            // tablegen: Mdec1
            Act::Mdec1 => {
                self.store(d, i, r, Self::modulo(y, x, 1, true));
                return;
            }
            // tablegen: Mdec2
            Act::Mdec2 => {
                self.store(d, i, r, Self::modulo(y, x, 2, true));
                return;
            }
            // tablegen: Mdec4
            Act::Mdec4 => {
                self.store(d, i, r, Self::modulo(y, x, 4, true));
                return;
            }
            // tablegen: Minc1
            Act::Minc1 => {
                self.store(d, i, r, Self::modulo(y, x, 1, false));
                return;
            }
            // tablegen: Minc2
            Act::Minc2 => {
                self.store(d, i, r, Self::modulo(y, x, 2, false));
                return;
            }
            // tablegen: Minc4
            Act::Minc4 => {
                self.store(d, i, r, Self::modulo(y, x, 4, false));
                return;
            }
            // tablegen: Mirr
            Act::Mirr => u32::from((x as u16).reverse_bits()),
            // tablegen: Mul
            Act::Mul => (x & mask(w)).wrapping_mul(y),
            // tablegen: Mula
            Act::Mula => {
                let product = sx(d.product, 2).wrapping_mul(sx(d.data, 2));
                let sum = self.arithmetic(x, product, 4, false, false);
                self.update(N | H | C, f);
                self.write(0xec, 4, self.read(0xec, 4).wrapping_sub(2));
                sum
            }
            // tablegen: Muls
            Act::Muls => sx(x, w).wrapping_mul(sx(y, w)),
            // tablegen: Neg
            Act::Neg => self.arithmetic(0, x, w, true, false),
            // tablegen: Nop
            Act::Nop => return,
            // tablegen: Or
            Act::Or => {
                let z = x | y;
                self.set(parity(z, w));
                z
            }
            // tablegen: Orcf
            Act::Orcf => {
                self.bit_op(d, i, x, y);
                return;
            }
            // tablegen: Paa
            Act::Paa => x.wrapping_add(x & 1),
            // tablegen: Pop
            Act::Pop => d.data,
            // tablegen: Push
            Act::Push => {
                d.data = x;
                return;
            }
            // tablegen: Rcf
            Act::Rcf => {
                self.update(H | N | C, 0);
                return;
            }
            // tablegen: Res
            Act::Res => {
                self.bit_op(d, i, x, y);
                return;
            }
            // tablegen: Ret
            Act::Ret => return,
            // tablegen: Retd
            Act::Retd => {
                self.index[3] = self.index[3].wrapping_add(x);
                return;
            }
            // tablegen: Reti
            Act::Reti => {
                self.intnest = self.intnest.wrapping_sub(1);
                return;
            }
            // tablegen: Rl
            Act::Rl => {
                let dest = if l == Operand::Mem { l } else { r };
                let z = self.rotate(if l == Operand::Mem { x } else { y }, i);
                self.store(d, i, dest, z);
                return;
            }
            // tablegen: Rlc
            Act::Rlc => {
                let dest = if l == Operand::Mem { l } else { r };
                let z = self.rotate(if l == Operand::Mem { x } else { y }, i);
                self.store(d, i, dest, z);
                return;
            }
            // tablegen: Rld
            Act::Rld => {
                d.data = self.nibble(d.data, false);
                return;
            }
            // tablegen: Rr
            Act::Rr => {
                let dest = if l == Operand::Mem { l } else { r };
                let z = self.rotate(if l == Operand::Mem { x } else { y }, i);
                self.store(d, i, dest, z);
                return;
            }
            // tablegen: Rrc
            Act::Rrc => {
                let dest = if l == Operand::Mem { l } else { r };
                let z = self.rotate(if l == Operand::Mem { x } else { y }, i);
                self.store(d, i, dest, z);
                return;
            }
            // tablegen: Rrd
            Act::Rrd => {
                d.data = self.nibble(d.data, true);
                return;
            }
            // tablegen: Sbc
            Act::Sbc => self.arithmetic(x, y, w, true, true),
            // tablegen: Scc
            Act::Scc => {
                self.store(d, i, r, u32::from(self.condition(i.opcode())));
                return;
            }
            // tablegen: Scf
            Act::Scf => {
                self.update(H | N | C, C);
                return;
            }
            // tablegen: Set
            Act::Set => {
                self.bit_op(d, i, x, y);
                return;
            }
            // tablegen: Sla
            Act::Sla => {
                let dest = if l == Operand::Mem { l } else { r };
                let z = self.rotate(if l == Operand::Mem { x } else { y }, i);
                self.store(d, i, dest, z);
                return;
            }
            // tablegen: Sll
            Act::Sll => {
                let dest = if l == Operand::Mem { l } else { r };
                let z = self.rotate(if l == Operand::Mem { x } else { y }, i);
                self.store(d, i, dest, z);
                return;
            }
            // tablegen: Sra
            Act::Sra => {
                let dest = if l == Operand::Mem { l } else { r };
                let z = self.rotate(if l == Operand::Mem { x } else { y }, i);
                self.store(d, i, dest, z);
                return;
            }
            // tablegen: Srl
            Act::Srl => {
                let dest = if l == Operand::Mem { l } else { r };
                let z = self.rotate(if l == Operand::Mem { x } else { y }, i);
                self.store(d, i, dest, z);
                return;
            }
            // tablegen: Stcf
            Act::Stcf => {
                self.bit_op(d, i, x, y);
                return;
            }
            // tablegen: Sub
            Act::Sub => self.arithmetic(x, y, w, true, false),
            // tablegen: Swi
            Act::Swi => return,
            // tablegen: Tset
            Act::Tset => {
                self.bit_op(d, i, x, y);
                return;
            }
            // tablegen: Unlk
            Act::Unlk => return,
            // tablegen: Xor
            Act::Xor => {
                let z = x ^ y;
                self.set(parity(z, w));
                z
            }
            // tablegen: Xorcf
            Act::Xorcf => {
                self.bit_op(d, i, x, y);
                return;
            }
            // tablegen: Zcf
            Act::Zcf => {
                self.update(H | N | C, flag(f & Z == 0, C));
                return;
            }
            // tablegen: Add
            Act::Add => self.arithmetic(x, y, w, false, false),
            // tablegen: end
        };
        self.store(d, i, l, result);
    }
}
