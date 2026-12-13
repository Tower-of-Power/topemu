// SPDX-License-Identifier: MPL-2.0
//! # MC68000 data-operand instructions: shifts, bit operations and CLR
//!
//! Spec sections 5.3.5-5.3.7 (see `execute/mod.rs` for the opcode map,
//! addressing modes and per-instruction bus sequences).
//! #### 5.3.5 Shifts and Rotates (`ASL`, `ASR`, `LSL`, `LSR`, `ROL`, `ROR`, `ROXL`, `ROXR`)
//!
//! - **Shift count**:
//!   - Immediate form (`i = 0`): `count = (opcode[11:9] == 0) ? 8 : opcode[11:9]` (`1..8`).
//!   - Register form (`i = 1`): `count = Dc & 63` (`0..63` — modulo 64, NOT modulo operand width!).
//!   - Memory form (`.W` only): `count = 1`.
//! - **Flags when `count == 0`** (possible only in register form) (`official`, `MC68000PRM`; `consensus`, `ref: fx68k@0602ee4:fx68kAlu.sv:331-339`; `ref: Moira@67e7a46:MoiraALU_cpp.h:158-307`):
//!   - `X`: **unaffected** for ALL eight shift/rotate instructions.
//!   - `N`, `Z`: set according to the (unshifted) operand value.
//!   - `V`: cleared (`0`) for ALL eight instructions.
//!   - `C`: cleared (`0`) for `ASL`, `ASR`, `LSL`, `LSR`, `ROL`, `ROR`; **set to `X`** (`C = X`) for `ROXL` and `ROXR`!
//! - **Flags when `count > 0`**:
//!   - `ASL`: `C = X` = the last bit shifted out of the MSB. `C` is `0` only when `count > width`. When `count == width`, `C` is the operand's original bit 0. **`V = 1` if the sign bit changed on any single-bit step**, otherwise `0`. `ASL.B #8` of a low byte `$01` produces result `$00`, `X = C = V = Z = 1`, `N = 0`: step 8 shifts the original bit 0 out of bit 7 (`ref: SingleStepTests/m68000@64b2531:v1/ASL.b.json.bin` case 1899, opcode `$E107`, CCR `$17`; precise `ref: Moira@67e7a46`, 22 clocks).
//!   - `ASR`: `C = X` = last bit shifted out of bit 0 (equals original MSB if `count >= width`); `V = 0` always (sign bit never changes during arithmetic right shift).
//!   - `LSL` / `LSR`: `C = X` = last bit shifted out (`0` if `count > width`); `V = 0`.
//!   - `ROL` / `ROR`: `X` **unaffected**; `C` = last bit rotated out (wrapped around); `V = 0`.
//!   - `ROXL` / `ROXR`: 9/17/33-bit rotate through `X`; `C = X` = final bit shifted into `X`; `V = 0`.
//! - **Timing**:
//!   - Register form: `6 + 2 * count` (`.B`/`.W`) or `8 + 2 * count` (`.L`), bus usage `np n*(1+count)` (`.B`/`.W`) or `np n*(2+count)` (`.L`). Note: the `np` prefetch happens **before** the shift-count idle cycles!
//!   - Memory form (`.W`): `8(1/1) + EA_read` (`[EA_read] np nw`).
//!
//! #### 5.3.6 Bit Manipulation (`BTST`, `BCHG`, `BCLR`, `BSET`)
//!
//! - **Bit index modulo**:
//!   - Destination is `Dn` (32-bit operation): `bit = bit_num & 31` (`0..31`).
//!   - Destination is memory (8-bit operation): `bit = bit_num & 7` (`0..7`).
//! - **Flags**: Only `Z` is affected (`Z = !((operand >> bit) & 1)`, tested BEFORE modifying the bit). `X, N, V, C` are unaffected.
//! - **Bit-number-dependent register timing** (`hw-measured` / microcode: `ref: mame@460cd42:m68000-sip.cpp` `bclr_dd_ds_ip`, `bchg_dd_ds_ip`, `bset_dd_ds_ip`, `btst_dd_ds_ip`; `ref: Moira@67e7a46:MoiraALU_cpp.h:867-879`; YACHT lines 228–315):
//!   - `BTST Dn, Dm`: **6 clocks** always (`np n`). `BTST #imm, Dm`: **10 clocks** always (`np np n`).
//!   - `BCHG`/`BSET Dn, Dm`: **6 clocks** (`np n`) if `(bit & 31) < 16`, **8 clocks** (`np nn`) if `(bit & 31) >= 16`.
//!   - `BCHG`/`BSET #imm, Dm`: **10 clocks** (`np np n`) if `(bit & 31) < 16`, **12 clocks** (`np np nn`) if `(bit & 31) >= 16`.
//!   - `BCLR Dn, Dm`: **8 clocks** (`np nn`) if `(bit & 31) < 16`, **10 clocks** (`np nn n`) if `(bit & 31) >= 16`.
//!   - `BCLR #imm, Dm`: **12 clocks** (`np np nn`) if `(bit & 31) < 16`, **14 clocks** (`np np nn n`) if `(bit & 31) >= 16`.
//!   - *(UM Table **8-8**, not 8-9, states those register figures as maxima. The `< 16` forms are 2 clocks shorter. Table 8-9 is the branch table.)*
//! - **`BTST Dn, #imm`**: Legal (`0000 rrr 100 111 100`). The immediate is the low byte of the extension word and `bit = Dn & 7`. Clocks are **`10(2/0)`**: two program reads, then one 2-clock idle (`np np n`). Not 8. All 58 records of this encoding in `ref: SingleStepTests/m68000@64b2531:v1/BTST.json.bin` are length 10 with pattern `r4 r4 n2`, including `$053C` case 371. Precise `ref: Moira@67e7a46` reproduces 10 clocks for `$013C`. Moira's **approximate** timing table still says 8; do not copy that table. `BTST #imm, #imm` (`$083C`) is illegal (vector 4). Static `BTST #imm, Dn` stays `10(2/0)`.
//!
//! #### 5.3.7 `CLR` Dummy Read
//!
//! On the MC68000 (unlike 68010+), `CLR.B/W/L <mem>` **reads the destination memory location first** (`nr` or `nR nr`), then prefetches (`np`), then writes `0` (`nw` or `nw nW`) (`official`, `MC68000PRM p. 4-70`; `ref: mame@460cd42:m68000-sip.cpp` `clr_w_ais_ip`). On Mega Drive, executing `CLR` against write-only hardware ports (e.g., VDP control/data ports or Z80/I/O registers) triggers an actual bus read cycle with all side effects (such as clearing VDP write-pending latch or triggering unacknowledged DTACK stalls!).
use super::{Cond, Entry, Kind, Mode, Scalars, Size, Store, sign_byte, sign_word};
use crate::alu::{self, Op, Z};

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum ArithmeticDirection {
    ToDn,
    FromDn,
    Address,
    Quick,
    Unary,
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum BitStep {
    S1,
    S2,
    S3,
    S4,
    S5,
    S6,
}

impl BitStep {
    const fn ordinal(self) -> u8 {
        match self {
            BitStep::S1 => 1,
            BitStep::S2 => 2,
            BitStep::S3 => 3,
            BitStep::S4 => 4,
            BitStep::S5 => 5,
            BitStep::S6 => 6,
        }
    }
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum CmpmStep {
    S1,
    S2,
    S3,
    S4,
    S5,
}

impl CmpmStep {
    const fn reads_source(self, size: Size) -> bool {
        match self {
            CmpmStep::S1 => true,
            CmpmStep::S2 => matches!(size, Size::Long),
            CmpmStep::S3 | CmpmStep::S4 | CmpmStep::S5 => false,
        }
    }
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum ExtendStep {
    S1,
    S2,
    S3,
    S4,
    S5,
    S6,
    S7,
    S8,
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum ImmediateStep {
    S1,
    S2,
    S3,
    S4,
    S5,
    S6,
    S7,
    S8,
    S9,
}

impl ImmediateStep {
    const fn ordinal(self) -> u8 {
        match self {
            ImmediateStep::S1 => 1,
            ImmediateStep::S2 => 2,
            ImmediateStep::S3 => 3,
            ImmediateStep::S4 => 4,
            ImmediateStep::S5 => 5,
            ImmediateStep::S6 => 6,
            ImmediateStep::S7 => 7,
            ImmediateStep::S8 => 8,
            ImmediateStep::S9 => 9,
        }
    }
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum MoveStep {
    S1,
    S2,
    S3,
    S4,
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum MovepStep {
    S1,
    S2,
    S3,
    S4,
    S5,
    S6,
}

impl MovepStep {
    const fn ordinal(self) -> u8 {
        match self {
            MovepStep::S1 => 1,
            MovepStep::S2 => 2,
            MovepStep::S3 => 3,
            MovepStep::S4 => 4,
            MovepStep::S5 => 5,
            MovepStep::S6 => 6,
        }
    }
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum StatusImmediateStep {
    S1,
    S5,
}

// tablegen: selector
#[derive(Clone, Copy)]
pub(crate) enum TasStep {
    S1,
    S2,
    S3,
    S4,
    S5,
    S6,
}

impl TasStep {
    const fn ordinal(self) -> u8 {
        match self {
            TasStep::S1 => 1,
            TasStep::S2 => 2,
            TasStep::S3 => 3,
            TasStep::S4 => 4,
            TasStep::S5 => 5,
            TasStep::S6 => 6,
        }
    }
}

impl Scalars {
    pub(crate) fn move_data(&mut self, entry: &Entry, kind: Kind, step: MoveStep) -> Cond {
        let mode = entry.dst;
        let reg = self.high_reg();
        if mode == Some(Mode::Dn) {
            let value = self.source(entry);
            self.stage_reg(reg, entry.size, value);
            self.result_flags = Some(alu::logic(self.sr, value, entry.size));
        } else if mode == Some(Mode::An) {
            let value = self.source(entry);
            self.stage_reg(
                reg | 8,
                Size::Long,
                if entry.size == Size::Word {
                    sign_word(value as u16)
                } else {
                    value
                },
            );
        } else if kind.is_memory_write() {
            let value = if mode == Some(Mode::Predecrement) {
                self.temp
            } else {
                self.source(entry)
            };
            let reg = reg | 8;
            let first = entry.size != Size::Long
                || if mode == Some(Mode::Predecrement) {
                    kind.is_write_low()
                } else {
                    kind.is_write_high()
                };
            if first {
                if matches!(mode, Some(Mode::Indirect | Mode::Postincrement)) {
                    self.ea = self.reg(reg);
                } else if mode == Some(Mode::Predecrement) {
                    self.ea = self.reg(reg).wrapping_sub(Self::offset(entry.size, reg));
                } else if mode == Some(Mode::AbsoluteLong) && entry.segments[1].len == 1 {
                    self.ea |= u32::from(self.irc);
                }
                self.result_flags = Some(alu::logic(self.sr, value, entry.size));
            }
            self.memory_write(kind, value);
            if entry.size != Size::Long || !first {
                if mode == Some(Mode::Predecrement) {
                    self.commit_reg(reg, self.ea);
                } else if mode == Some(Mode::Postincrement) {
                    self.commit_reg(reg, self.ea.wrapping_add(Self::offset(entry.size, reg)));
                }
            }
        } else if step.is_s1() && mode == Some(Mode::Predecrement) {
            // The source latch survives the early prefetch.
            self.temp = self.source(entry);
        }
        Cond::Next
    }

    pub(crate) fn moveq(&mut self) -> Cond {
        let value = sign_byte(self.ird);
        self.stage_reg(self.high_reg(), Size::Long, value);
        self.result_flags = Some(alu::logic(self.sr, value, Size::Long));
        Cond::Next
    }

    pub(crate) fn arithmetic(
        &mut self,
        entry: &Entry,
        kind: Kind,
        op: Op,
        direction: ArithmeticDirection,
    ) -> Cond {
        let low = self.low_reg();
        let high = self.high_reg();
        let address =
            direction.is_address() || (direction.is_quick() && entry.ea == Some(Mode::An));
        let destination_reg = match direction {
            ArithmeticDirection::ToDn => Some(high),
            ArithmeticDirection::Address => Some(high | 8),
            ArithmeticDirection::FromDn
            | ArithmeticDirection::Quick
            | ArithmeticDirection::Unary => match entry.ea {
                Some(Mode::Dn) => Some(low),
                Some(Mode::An) => Some(low | 8),
                _ => None,
            },
        };
        if kind.is_fetch() {
            let dst = if direction.is_unary() {
                self.source(entry)
            } else {
                destination_reg.map_or(self.operand, |reg| self.reg(reg))
            };
            let mut src = match direction {
                ArithmeticDirection::Address | ArithmeticDirection::ToDn => self.source(entry),
                ArithmeticDirection::FromDn => self.reg(high),
                ArithmeticDirection::Quick => self.quick(),
                ArithmeticDirection::Unary => 0,
            };
            if direction.is_address() && entry.size == Size::Word {
                src = sign_word(src as u16);
            }
            let size = if address { Size::Long } else { entry.size };
            let (value, sr) = alu::binary(op, size, self.sr, dst, src);
            if !address || op.is_compare() {
                self.result_flags = Some(sr);
            }
            if !op.is_compare_or_tst()
                && let Some(reg) = destination_reg
            {
                self.stage_reg(reg, size, value);
            }
            self.temp = value;
        } else if kind.is_memory_write() {
            self.memory_write(kind, self.temp);
        }
        Cond::Next
    }

    pub(crate) fn immediate(
        &mut self,
        entry: &Entry,
        kind: Kind,
        step: ImmediateStep,
        op: Op,
    ) -> Cond {
        let words = if entry.size == Size::Long { 2 } else { 1 };
        let latches_immediate = match step {
            ImmediateStep::S1 => true,
            ImmediateStep::S2 => entry.size == Size::Long,
            ImmediateStep::S3
            | ImmediateStep::S4
            | ImmediateStep::S5
            | ImmediateStep::S6
            | ImmediateStep::S7
            | ImmediateStep::S8
            | ImmediateStep::S9 => false,
        };
        if latches_immediate {
            self.temp = (self.temp << 16) | u32::from(self.irc);
            return Cond::Next;
        }
        let reg = self.low_reg();
        let mode = entry.ea;
        let ea_step = step.ordinal() - words;
        let idle = u8::from(matches!(
            mode,
            Some(Mode::Predecrement | Mode::Index | Mode::PcIndex)
        ));
        let extensions = Self::ext_count(mode);
        match kind {
            Kind::Idle | Kind::ReadByte | Kind::ReadWord | Kind::ReadHigh | Kind::ReadLow => {
                if mode != Some(Mode::Dn) {
                    self.ea_read_at(entry, kind, 0, false);
                }
            }
            Kind::Fetch if ea_step <= idle + extensions => {
                self.extension(mode, reg, ea_step - idle);
            }
            Kind::Fetch => {
                let dst = self.source(entry);
                let (value, sr) = alu::binary(op, entry.size, self.sr, dst, self.temp);
                self.result_flags = Some(sr);
                if mode == Some(Mode::Dn) && !op.is_compare() {
                    self.stage_reg(reg, entry.size, value);
                }
                self.temp = value;
            }
            Kind::WriteByte | Kind::WriteWord | Kind::WriteLow | Kind::WriteHigh => {
                self.memory_write(kind, self.temp);
            }
            Kind::Pin
            | Kind::StopEnter
            | Kind::SupervisorFetch
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => {}
        }
        Cond::Next
    }

    pub(crate) fn status_imm(&mut self, step: StatusImmediateStep, op: Op, full: bool) -> Cond {
        if step.is_s1() {
            self.temp = u32::from(self.irc);
        }
        if step.is_s5() {
            let word = self.temp as u16;
            let sr = match op {
                Op::And => self.sr & word,
                Op::Or => self.sr | word,
                Op::Xor => self.sr ^ word,
                Op::Add
                | Op::Sub
                | Op::Compare
                | Op::Neg
                | Op::Negx
                | Op::Not
                | Op::Clr
                | Op::Tst
                | Op::Addx
                | Op::Subx
                | Op::Abcd
                | Op::Sbcd => self.sr,
            };
            self.load_status(sr, full);
        }
        Cond::Next
    }

    pub(crate) fn load_status(&mut self, value: u16, full: bool) {
        self.set_sr(if full {
            value
        } else {
            (self.sr & !0x1f) | (value & 0x1f)
        });
        // §3.2: reread the next opcode into IRC. The second fetch shifts it into IR.
        self.target = self.au.wrapping_sub(2);
    }

    pub(crate) fn move_from_sr(&mut self, entry: &Entry, kind: Kind) -> Cond {
        if entry.ea == Some(Mode::Dn) && kind.is_idle() {
            self.stage_reg(self.low_reg(), Size::Word, u32::from(self.sr));
        } else if kind.is_write_word() {
            self.memory_write(kind, u32::from(self.sr));
        }
        Cond::Next
    }

    pub(crate) fn tas(&mut self, entry: &Entry, kind: Kind, step: TasStep) -> Cond {
        match kind {
            Kind::Fetch if entry.ea == Some(Mode::Dn) => {
                let byte = self.source(entry);
                self.result_flags = Some(alu::logic(self.sr, byte, Size::Byte));
                self.stage_reg(self.low_reg(), Size::Byte, byte | 0x80);
            }
            Kind::RmwWrite => {
                self.set_sr(alu::logic(self.sr, self.operand, Size::Byte));
                self.memory_write(kind, self.operand | 0x80);
                if entry.ea == Some(Mode::Postincrement) {
                    let reg = self.low_reg() | 8;
                    self.commit_reg(reg, self.ea.wrapping_add(Self::offset(Size::Byte, reg)));
                }
            }
            Kind::Fetch
                if step.ordinal()
                    > Self::ext_count(entry.ea) + u8::from(entry.ea == Some(Mode::Index)) => {}
            Kind::Idle
            | Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ReadByte
            | Kind::ReadWord
            | Kind::ReadHigh
            | Kind::ReadLow
            | Kind::WriteByte
            | Kind::WriteWord
            | Kind::WriteHigh
            | Kind::WriteLow
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle => {
                let extension = step
                    .ordinal()
                    .saturating_sub(u8::from(entry.ea == Some(Mode::Index)));
                self.ea_read_at(entry, kind, extension, true);
            }
        }
        Cond::Next
    }

    pub(crate) fn bit(
        &mut self,
        entry: &Entry,
        kind: Kind,
        step: BitStep,
        immediate: bool,
        select: bool,
    ) -> Cond {
        let mode = entry.ea;
        let test = self.ird & 0xc0 == 0;
        let reg = self.low_reg();
        let idle = u8::from(matches!(
            mode,
            Some(Mode::Predecrement | Mode::Index | Mode::PcIndex)
        ));
        if immediate && step.is_s1() {
            self.temp = u32::from(self.irc);
            return Cond::Next;
        }
        let extension = step.ordinal().saturating_sub(1 + idle);
        if immediate && mode != Some(Mode::Dn) {
            if kind.is_byte_read_or_idle() {
                return self.ea_read_at(entry, kind, 0, false);
            }
            if kind.is_fetch() && (1..=Self::ext_count(mode)).contains(&extension) {
                self.extension(mode, reg, extension);
                return Cond::Next;
            }
        }
        let bit = if immediate {
            self.temp
        } else {
            self.reg(self.high_reg())
        } & if mode == Some(Mode::Dn) { 31 } else { 7 };
        if kind.is_fetch() || kind.is_write_byte() {
            let mask = 1 << bit;
            let value = self.source(entry);
            self.result_flags = Some((self.sr & !Z) | if value & mask == 0 { Z } else { 0 });
            let result = match (self.ird >> 6) & 3 {
                1 => value ^ mask,
                2 => value & !mask,
                3 => value | mask,
                _ => value,
            };
            if kind.is_write_byte() {
                self.memory_write(kind, result);
            } else if !test && mode == Some(Mode::Dn) {
                self.stage_reg(reg, Size::Long, result);
            }
        }
        if !select {
            Cond::Next
        } else if bit >= 16 {
            Cond::BitAtLeast16
        } else {
            Cond::BitBelow16
        }
    }

    pub(crate) fn extend(&mut self, size: Size, swap: bool) -> Cond {
        let reg = self.low_reg();
        let old = self.reg(reg);
        let value = if swap {
            old.rotate_left(16)
        } else if size == Size::Word {
            sign_byte(old as u16)
        } else {
            sign_word(old as u16)
        };
        self.stage_reg(reg, size, value);
        self.result_flags = Some(alu::logic(self.sr, value, size));
        Cond::Next
    }

    pub(crate) fn exg(&mut self, hi_address: bool, lo_address: bool) -> Cond {
        let hi = self.high_reg() | (u8::from(hi_address) << 3);
        let lo = self.low_reg() | (u8::from(lo_address) << 3);
        let high = self.reg(hi);
        self.stage_reg(hi, Size::Long, self.reg(lo));
        self.commit_reg(lo, high);
        Cond::Next
    }

    pub(crate) fn movep(&mut self, size: Size, kind: Kind, step: MovepStep, load: bool) -> Cond {
        if step.is_s1() {
            self.ea = self
                .reg(self.low_reg() | 8)
                .wrapping_add(sign_word(self.irc));
        } else if kind.is_fetch() {
            if load {
                self.stage_reg(self.high_reg(), size, self.operand);
            }
        } else {
            let index = u32::from(step.ordinal() - 2);
            self.addr = self.ea.wrapping_add(index * 2);
            if load {
                self.store = Store::MovepByte.raw();
            } else {
                self.out = self.reg(self.high_reg()) >> (8 * (size.bytes() - 1 - index));
            }
        }
        Cond::Next
    }

    pub(crate) fn extend_pair(
        &mut self,
        size: Size,
        kind: Kind,
        step: ExtendStep,
        op: Op,
        memory: bool,
    ) -> Cond {
        let src = self.low_reg();
        let dst = self.high_reg();
        if !memory {
            if step.is_s1() {
                let (value, sr) = alu::binary(op, size, self.sr, self.reg(dst), self.reg(src));
                self.stage_reg(dst, size, value);
                self.result_flags = Some(sr);
            }
            return Cond::Next;
        }
        match kind {
            Kind::Idle if size == Size::Long => {
                self.ea = self.reg(src | 8).wrapping_sub(4);
            }
            Kind::Idle => self.predecrement(src | 8, size),
            Kind::ReadByte | Kind::ReadWord if step.is_s2() => {
                self.addr = self.ea;
                self.store = Store::Operand.raw();
            }
            Kind::ReadByte | Kind::ReadWord => {
                self.temp = self.operand;
                self.predecrement(dst | 8, size);
                self.addr = self.ea;
                self.store = Store::Operand.raw();
            }
            Kind::ReadLow => {
                if step.is_s4() {
                    self.temp = self.operand;
                    self.ea = self.reg(dst | 8).wrapping_sub(4);
                }
                self.commit_reg(if step.is_s4() { dst } else { src } | 8, self.ea);
                self.addr = self.ea.wrapping_add(2);
                self.store = Store::Operand.raw();
            }
            Kind::ReadHigh => {
                // The low word was read first.
                self.addr = self.ea;
            }
            Kind::WriteByte | Kind::WriteWord | Kind::WriteLow => {
                let dst_value = if size == Size::Long {
                    (self.data << 16) | self.operand
                } else {
                    self.operand
                };
                let (value, sr) = alu::binary(op, size, self.sr, dst_value, self.temp);
                self.result_flags = Some(sr);
                self.temp = value;
                self.memory_write(kind, value);
            }
            Kind::WriteHigh => self.memory_write(kind, self.temp),
            Kind::Fetch if size == Size::Long && step.is_s7() => {}
            Kind::Pin
            | Kind::StopEnter
            | Kind::Fetch
            | Kind::SupervisorFetch
            | Kind::ProgramByte
            | Kind::ProgramWord
            | Kind::ProgramHigh
            | Kind::ProgramLow
            | Kind::SupervisorReadWord
            | Kind::FramePcLow
            | Kind::FrameSr
            | Kind::FramePcHigh
            | Kind::FrameIr
            | Kind::FrameAddrLow
            | Kind::FrameSsw
            | Kind::FrameAddrHigh
            | Kind::VectorHigh
            | Kind::VectorLow
            | Kind::ResetVector
            | Kind::Iack
            | Kind::RmwRead
            | Kind::RmwIdle
            | Kind::RmwWrite => {}
        }
        if size == Size::Long && step.is_s4() {
            self.temp |= self.data << 16;
        }
        Cond::Next
    }

    pub(crate) fn cmpm(&mut self, size: Size, kind: Kind, step: CmpmStep) -> Cond {
        let source = step.reads_source(size);
        let reg = (if source {
            self.low_reg()
        } else {
            self.high_reg()
        }) | 8;
        if kind.is_fetch() {
            let (_, sr) = alu::binary(Op::Compare, size, self.sr, self.operand, self.temp);
            self.result_flags = Some(sr);
        } else {
            if if size == Size::Long {
                step.is_s3()
            } else {
                step.is_s2()
            } {
                self.temp = self.operand;
            }
            let base = self.reg(reg);
            let low = kind.is_read_low();
            self.addr = base.wrapping_add(if low { 2 } else { 0 });
            self.store = if low {
                Store::OperandLow
            } else if kind.is_read_high() {
                Store::OperandHigh
            } else {
                Store::Operand
            }
            .raw();
            if !kind.is_read_high() {
                self.commit_reg(reg, base.wrapping_add(Self::offset(size, reg)));
            }
        }
        Cond::Next
    }

    pub(crate) fn shift_start(&mut self, entry: &Entry, memory: bool) -> Cond {
        let count = if memory {
            1
        } else if self.ird & 0x20 == 0 {
            self.quick() as u8
        } else {
            self.reg(self.high_reg()) as u8 & 63
        };
        let op = if memory {
            (self.ird >> 9) & 3
        } else {
            (self.ird >> 3) & 3
        };
        let (value, sr) = alu::shift(
            entry.size,
            self.sr,
            if memory {
                self.source(entry)
            } else {
                self.reg(self.low_reg())
            },
            count,
            op,
            self.ird & 0x100 != 0,
        );
        self.result_flags = Some(sr);
        if memory {
            self.temp = value;
        } else {
            self.count = count;
            self.stage_reg(self.low_reg(), entry.size, value);
        }
        Cond::Next
    }

    pub(crate) fn shift_write(&mut self, kind: Kind) -> Cond {
        self.memory_write(kind, self.temp);
        Cond::Next
    }

    pub(crate) fn multiply(&mut self, entry: &Entry, signed: bool) -> Cond {
        let reg = self.high_reg();
        let src = self.source(entry) as u16;
        let dst = self.reg(reg) as u16;
        let value = if signed {
            self.count = (src ^ (src << 1)).count_ones() as u8;
            sign_word(dst).wrapping_mul(sign_word(src))
        } else {
            self.count = src.count_ones() as u8;
            u32::from(dst) * u32::from(src)
        };
        self.result_flags = Some(alu::logic(self.sr, value, Size::Long));
        self.stage_reg(reg, Size::Long, value);
        Cond::Next
    }

    pub(crate) fn divide(&mut self, entry: &Entry, signed: bool) -> Cond {
        let reg = self.high_reg();
        let src = self.source(entry) as u16;
        let (value, sr, idles) = alu::divide(self.sr, self.reg(reg), src, signed);
        if src == 0 {
            self.temp = u32::from(sr);
            return Cond::Zero;
        }
        self.count = idles - 1;
        self.result_flags = Some(sr);
        if let Some(value) = value {
            self.stage_reg(reg, Size::Long, value);
        }
        Cond::Nonzero
    }
}

impl Scalars {
    pub(crate) fn nbcd(&mut self, entry: &Entry, kind: Kind) -> Cond {
        if kind.is_fetch() {
            let (value, sr) = alu::binary(Op::Sbcd, Size::Byte, self.sr, 0, self.source(entry));
            self.result_flags = Some(sr);
            self.temp = value;
            if entry.ea == Some(Mode::Dn) {
                self.stage_reg(self.low_reg(), Size::Byte, value);
            }
        } else if kind.is_write_byte() {
            self.memory_write(kind, self.temp);
        }
        Cond::Next
    }
}

impl MoveStep {
    pub(crate) const fn is_s1(self) -> bool {
        match self {
            MoveStep::S1 => true,
            MoveStep::S2 | MoveStep::S3 | MoveStep::S4 => false,
        }
    }
}

impl ArithmeticDirection {
    pub(crate) const fn is_address(self) -> bool {
        match self {
            ArithmeticDirection::Address => true,
            ArithmeticDirection::ToDn
            | ArithmeticDirection::FromDn
            | ArithmeticDirection::Quick
            | ArithmeticDirection::Unary => false,
        }
    }

    pub(crate) const fn is_quick(self) -> bool {
        match self {
            ArithmeticDirection::Quick => true,
            ArithmeticDirection::ToDn
            | ArithmeticDirection::FromDn
            | ArithmeticDirection::Address
            | ArithmeticDirection::Unary => false,
        }
    }

    pub(crate) const fn is_unary(self) -> bool {
        match self {
            ArithmeticDirection::Unary => true,
            ArithmeticDirection::ToDn
            | ArithmeticDirection::FromDn
            | ArithmeticDirection::Address
            | ArithmeticDirection::Quick => false,
        }
    }
}

impl StatusImmediateStep {
    pub(crate) const fn is_s1(self) -> bool {
        match self {
            StatusImmediateStep::S1 => true,
            StatusImmediateStep::S5 => false,
        }
    }

    pub(crate) const fn is_s5(self) -> bool {
        match self {
            StatusImmediateStep::S5 => true,
            StatusImmediateStep::S1 => false,
        }
    }
}

impl BitStep {
    pub(crate) const fn is_s1(self) -> bool {
        match self {
            BitStep::S1 => true,
            BitStep::S2 | BitStep::S3 | BitStep::S4 | BitStep::S5 | BitStep::S6 => false,
        }
    }
}

impl MovepStep {
    pub(crate) const fn is_s1(self) -> bool {
        match self {
            MovepStep::S1 => true,
            MovepStep::S2 | MovepStep::S3 | MovepStep::S4 | MovepStep::S5 | MovepStep::S6 => false,
        }
    }
}

impl ExtendStep {
    pub(crate) const fn is_s1(self) -> bool {
        match self {
            ExtendStep::S1 => true,
            ExtendStep::S2
            | ExtendStep::S3
            | ExtendStep::S4
            | ExtendStep::S5
            | ExtendStep::S6
            | ExtendStep::S7
            | ExtendStep::S8 => false,
        }
    }

    pub(crate) const fn is_s2(self) -> bool {
        match self {
            ExtendStep::S2 => true,
            ExtendStep::S1
            | ExtendStep::S3
            | ExtendStep::S4
            | ExtendStep::S5
            | ExtendStep::S6
            | ExtendStep::S7
            | ExtendStep::S8 => false,
        }
    }

    pub(crate) const fn is_s4(self) -> bool {
        match self {
            ExtendStep::S4 => true,
            ExtendStep::S1
            | ExtendStep::S2
            | ExtendStep::S3
            | ExtendStep::S5
            | ExtendStep::S6
            | ExtendStep::S7
            | ExtendStep::S8 => false,
        }
    }

    pub(crate) const fn is_s7(self) -> bool {
        match self {
            ExtendStep::S7 => true,
            ExtendStep::S1
            | ExtendStep::S2
            | ExtendStep::S3
            | ExtendStep::S4
            | ExtendStep::S5
            | ExtendStep::S6
            | ExtendStep::S8 => false,
        }
    }
}

impl CmpmStep {
    pub(crate) const fn is_s3(self) -> bool {
        match self {
            CmpmStep::S3 => true,
            CmpmStep::S1 | CmpmStep::S2 | CmpmStep::S4 | CmpmStep::S5 => false,
        }
    }

    pub(crate) const fn is_s2(self) -> bool {
        match self {
            CmpmStep::S2 => true,
            CmpmStep::S1 | CmpmStep::S3 | CmpmStep::S4 | CmpmStep::S5 => false,
        }
    }
}
