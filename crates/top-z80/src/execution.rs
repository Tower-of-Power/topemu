// SPDX-License-Identifier: MPL-2.0
use crate::actions::{Action, Op, Phase};
use crate::alu::{C, H, N, PV, S, WordAlu, X, XY, Z, flag, parity, szp, szxy};
use crate::operands::{hi, lo, pair, signed};
use crate::{Cond, Silicon, Z80};

const fn taken(test: bool) -> Cond {
    if test { Cond::Taken } else { Cond::Fallthrough }
}

const fn repeat(test: bool) -> Cond {
    if test { Cond::Repeat } else { Cond::Final }
}

impl Z80 {
    fn condition(&self, field: u8) -> bool {
        let mask = [Z, C, PV, S][usize::from((field >> 1) & 3)];
        (self.st.regs.f & mask != 0) == (field & 1 != 0)
    }

    /// Set up addresses, data and path selection before a known timed phase.
    /// The byte produced by the phase is consumed separately at retirement.
    #[allow(clippy::too_many_lines)]
    pub(super) fn prepare(&mut self, Action(op, phase): Action) -> Cond {
        let r = self.st.regs;
        match phase {
            Phase::SelectCall => return taken(self.condition(self.y())),
            Phase::SelectRelative => {
                return taken(if op.is_djnz() {
                    hi(r.bc) != 0
                } else {
                    self.condition(self.y() & 3)
                });
            }
            Phase::SelectCompare => {
                self.block_compare();
                return repeat(self.st.regs.bc != 0 && self.st.regs.f & Z == 0);
            }
            Phase::Compare => self.block_compare(),
            Phase::BlockSource => self.st.addr = r.hl,
            Phase::BlockDestination => self.prepare_block_destination(op),
            Phase::SelectTransfer => {
                self.prepare_block_destination(op);
                return repeat(r.bc != 1);
            }
            Phase::SelectInput => {
                self.prepare_block_destination(op);
                return repeat(hi(r.bc) != 1);
            }
            Phase::Data => {
                self.st.addr = if op.is_load_byte() {
                    self.byte_load_address()
                } else {
                    self.indirect_hl()
                }
            }
            Phase::DataLow | Phase::DataHigh | Phase::StackPointerLow | Phase::StackPointerHigh => {
                self.st.addr = r.wz;
            }
            Phase::StoreLow => {
                self.st.addr = r.wz;
                self.st.write = lo(self.reg_pair(self.pair_field(), false));
            }
            Phase::StoreHigh => {
                self.st.addr = r.wz;
                self.st.write = hi(self.reg_pair(self.pair_field(), false));
            }
            Phase::Store => {
                self.st.addr = if op.is_load_byte() {
                    self.byte_load_address()
                } else {
                    self.indirect_hl()
                };
                self.st.write = if op.is_load_byte() {
                    match self.st.opcode {
                        0x02 | 0x12 | 0x32 => r.a,
                        0x36 => self.st.byte,
                        _ => self.reg_byte(self.z(), false),
                    }
                } else {
                    self.st.byte
                };
            }
            Phase::StackLow => self.st.addr = r.sp,
            Phase::StackHigh => {
                self.st.addr = if op.is_exchange_stack() {
                    r.sp.wrapping_add(1)
                } else {
                    r.sp
                }
            }
            Phase::PushHigh => {
                let value = self.stack_push_word(op);
                self.push(hi(value));
            }
            Phase::PushLow => {
                let value = self.stack_push_word(op);
                self.push(lo(value));
            }
            Phase::ExchangeWriteFirst => {
                // §9.2: SP points to the high byte until the first write.
                self.st.addr = r.sp;
                self.st.write = hi(self.index_or_hl());
            }
            Phase::ExchangeWriteSecond => {
                self.st.addr = r.sp;
                self.st.write = lo(self.index_or_hl());
            }
            Phase::PortData => {
                self.st.addr = if op.is_in_immediate() {
                    self.st.word
                } else {
                    r.bc
                }
            }
            Phase::PortStore if op.is_out_immediate() => {
                self.st.addr = self.st.word;
                self.st.write = r.a;
            }
            Phase::PortStore if op.is_out_bc() => {
                self.st.addr = r.bc;
                self.st.write = if self.y() == 6 {
                    flag(self.cfg.silicon == Silicon::Cmos, 0xff)
                } else {
                    self.reg_byte(self.y(), false)
                };
            }
            Phase::PortStore => self.prepare_block_output(),
            Phase::SelectOutput => {
                self.prepare_block_output();
                return repeat(hi(self.st.regs.bc) != 0);
            }
            Phase::VectorLow => self.st.addr = pair(r.i, self.st.byte),
            Phase::VectorHigh => self.st.addr = self.st.addr.wrapping_add(1),
            Phase::AluLow => self.prepare_word_alu(op, Self::word_low),
            Phase::AluHigh => self.prepare_word_alu(op, Self::word_high),
            Phase::IndexAddress => self.indexed_address(self.st.byte),
            Phase::RelativeTarget => {
                let target = r.pc.wrapping_add_signed(signed(self.st.byte));
                self.st.regs.pc = target;
                self.st.regs.wz = target;
            }
            Phase::Rewind => self.block_rewind(op),
            Phase::RotateDigits => self.rotate_digits(op.is_rld()),
            Phase::Assert => {
                self.st.regs.pc = 0;
                self.st.regs.i = 0;
                self.st.regs.r = 0;
                self.st.regs.wz = 0;
                self.st.regs.iff1 = false;
                self.st.regs.iff2 = false;
                self.st.regs.im = 0;
                self.st.regs.ei = false;
                self.st.regs.p = false;
                self.st.regs.q = 0;
            }
            Phase::Displacement
            | Phase::DummyOpcode
            | Phase::IgnoreVector
            | Phase::Immediate
            | Phase::ImmediateHigh
            | Phase::ImmediateLow
            | Phase::IndexedOpcode
            | Phase::Opcode
            | Phase::PrefixByte
            | Phase::RelativeOffset
            | Phase::SelectReturn
            | Phase::VectorByte => {}
        }
        Cond::Next
    }

    fn prepare_block_destination(&mut self, op: Op) {
        let r = self.st.regs;
        self.st.addr = if op.is_block_transfer() { r.de } else { r.hl };
        self.st.write = self.st.byte;
    }

    fn prepare_block_output(&mut self) {
        self.st.regs.bc = self.st.regs.bc.wrapping_sub(0x100);
        self.st.addr = self.st.regs.bc;
        self.st.write = self.st.byte;
    }

    fn stack_push_word(&mut self, op: Op) -> u16 {
        if op.is_im1() {
            self.st.regs.wz = 0x0038;
        }
        if op.is_push() {
            self.reg_pair(self.pair_field(), true)
        } else {
            self.st.regs.pc
        }
    }

    fn prepare_word_alu(&mut self, op: Op, run: fn(&mut Self, WordAlu)) {
        match op {
            Op::Word(alu) => run(self, alu),
            Op::Byte(_)
            | Op::Cb(_)
            | Op::RotateA(_)
            | Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Call
            | Op::Ccf
            | Op::Cpl
            | Op::Daa
            | Op::DecByte
            | Op::DecWord
            | Op::Di
            | Op::Djnz
            | Op::Ei
            | Op::ExchangeAf
            | Op::ExchangeDeHl
            | Op::ExchangeStack
            | Op::Exx
            | Op::Halt
            | Op::HaltIdle
            | Op::Im
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IncWord
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadAToSpecial
            | Op::LoadByte
            | Op::LoadSpecialToA
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Neg
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Rst
            | Op::Scf => {}
        }
    }

    /// Architectural effects that require the result of this phase.
    #[allow(clippy::too_many_lines)]
    pub(super) fn complete(&mut self, Action(op, phase): Action, data: u8) -> Option<Cond> {
        let r = self.st.regs;
        match phase {
            Phase::Opcode => self.execute_opcode(op),
            Phase::SelectReturn => {
                self.begin_instruction(op);
                return Some(taken(self.condition(self.y())));
            }
            Phase::Immediate => match op {
                Op::Byte(alu) => self.alu_byte(alu, data),
                Op::LoadByte if self.y() != 6 => self.set_reg_byte(self.y(), true, data),
                Op::InImmediate | Op::OutImmediate => self.st.word = pair(r.a, data),
                // LD (HL/IX+d/IY+d),n: the shared commit already latched n.
                Op::Word(_)
                | Op::Cb(_)
                | Op::RotateA(_)
                | Op::BlockCompare
                | Op::BlockInput
                | Op::BlockOutput
                | Op::BlockTransfer
                | Op::Call
                | Op::Ccf
                | Op::Cpl
                | Op::Daa
                | Op::DecByte
                | Op::DecWord
                | Op::Di
                | Op::Djnz
                | Op::Ei
                | Op::ExchangeAf
                | Op::ExchangeDeHl
                | Op::ExchangeStack
                | Op::Exx
                | Op::Halt
                | Op::HaltIdle
                | Op::Im
                | Op::Im0Rst
                | Op::Im1
                | Op::Im2
                | Op::InBc
                | Op::IncByte
                | Op::IncWord
                | Op::IndexCb
                | Op::Jp
                | Op::Jr
                | Op::LoadAToSpecial
                | Op::LoadByte
                | Op::LoadSpecialToA
                | Op::LoadStackPointer
                | Op::LoadWord
                | Op::Neg
                | Op::Nmi
                | Op::Nop
                | Op::OutBc
                | Op::Pop
                | Op::Prefix
                | Op::Push
                | Op::Reset
                | Op::Ret
                | Op::RetConditional
                | Op::ReturnInterrupt
                | Op::Rld
                | Op::Rrd
                | Op::Rst
                | Op::Scf => {}
            },
            Phase::ImmediateLow | Phase::SelectCall | Phase::VectorLow => {
                self.st.word = u16::from(data);
            }
            Phase::ImmediateHigh => {
                let value = pair(data, lo(self.st.word));
                self.st.word = value;
                match op {
                    Op::Jp => {
                        self.st.regs.wz = value;
                        if self.st.opcode == 0xc3 || self.condition(self.y()) {
                            self.st.regs.pc = value;
                        }
                    }
                    Op::LoadWord if self.z() == 1 => {
                        self.set_reg_pair(self.pair_field(), false, value);
                    }
                    Op::Byte(_)
                    | Op::Word(_)
                    | Op::Cb(_)
                    | Op::RotateA(_)
                    | Op::BlockCompare
                    | Op::BlockInput
                    | Op::BlockOutput
                    | Op::BlockTransfer
                    | Op::Call
                    | Op::Ccf
                    | Op::Cpl
                    | Op::Daa
                    | Op::DecByte
                    | Op::DecWord
                    | Op::Di
                    | Op::Djnz
                    | Op::Ei
                    | Op::ExchangeAf
                    | Op::ExchangeDeHl
                    | Op::ExchangeStack
                    | Op::Exx
                    | Op::Halt
                    | Op::HaltIdle
                    | Op::Im
                    | Op::Im0Rst
                    | Op::Im1
                    | Op::Im2
                    | Op::InBc
                    | Op::InImmediate
                    | Op::IncByte
                    | Op::IncWord
                    | Op::IndexCb
                    | Op::Jr
                    | Op::LoadAToSpecial
                    | Op::LoadByte
                    | Op::LoadSpecialToA
                    | Op::LoadStackPointer
                    | Op::LoadWord
                    | Op::Neg
                    | Op::Nmi
                    | Op::Nop
                    | Op::OutBc
                    | Op::OutImmediate
                    | Op::Pop
                    | Op::Prefix
                    | Op::Push
                    | Op::Reset
                    | Op::Ret
                    | Op::RetConditional
                    | Op::ReturnInterrupt
                    | Op::Rld
                    | Op::Rrd
                    | Op::Rst
                    | Op::Scf => self.st.regs.wz = value,
                }
            }
            Phase::Displacement
                if op.is_index_cb() || (op.is_load_byte() && self.st.opcode == 0x36) =>
            {
                self.indexed_address(data);
            }
            Phase::Data => match op {
                Op::Byte(alu) => self.alu_byte(alu, data),
                Op::Cb(cb) => {
                    let value = self.cb(cb, data, true);
                    self.st.byte = value;
                    if self.indexed_cb() && !cb.is_bit() && self.z() != 6 {
                        self.set_reg_byte(self.z(), false, value);
                    }
                }
                Op::IncByte | Op::DecByte => {
                    self.st.byte = self.inc_dec_byte(data, op.is_dec_byte());
                }
                Op::LoadByte => {
                    if self.st.opcode < 0x40 {
                        self.st.regs.a = data;
                        self.st.regs.wz = self.st.addr.wrapping_add(1);
                    } else {
                        self.set_reg_byte(self.y(), false, data);
                    }
                }
                Op::Word(_)
                | Op::RotateA(_)
                | Op::BlockCompare
                | Op::BlockInput
                | Op::BlockOutput
                | Op::BlockTransfer
                | Op::Call
                | Op::Ccf
                | Op::Cpl
                | Op::Daa
                | Op::DecWord
                | Op::Di
                | Op::Djnz
                | Op::Ei
                | Op::ExchangeAf
                | Op::ExchangeDeHl
                | Op::ExchangeStack
                | Op::Exx
                | Op::Halt
                | Op::HaltIdle
                | Op::Im
                | Op::Im0Rst
                | Op::Im1
                | Op::Im2
                | Op::InBc
                | Op::InImmediate
                | Op::IncWord
                | Op::IndexCb
                | Op::Jp
                | Op::Jr
                | Op::LoadAToSpecial
                | Op::LoadSpecialToA
                | Op::LoadStackPointer
                | Op::LoadWord
                | Op::Neg
                | Op::Nmi
                | Op::Nop
                | Op::OutBc
                | Op::OutImmediate
                | Op::Pop
                | Op::Prefix
                | Op::Push
                | Op::Reset
                | Op::Ret
                | Op::RetConditional
                | Op::ReturnInterrupt
                | Op::Rld
                | Op::Rrd
                | Op::Rst
                | Op::Scf => {}
            },
            Phase::Store if op.is_load_byte() && self.st.opcode < 0x34 => {
                self.st.regs.wz = pair(r.a, lo(self.st.addr).wrapping_add(1));
            }
            Phase::DataLow | Phase::StackPointerLow | Phase::StoreLow => {
                self.st.word = u16::from(data);
                self.st.regs.wz = r.wz.wrapping_add(1);
            }
            Phase::DataHigh => {
                self.set_reg_pair(self.pair_field(), false, pair(data, lo(self.st.word)));
            }
            Phase::StackPointerHigh => self.st.regs.sp = pair(data, lo(self.st.word)),
            Phase::StackLow => {
                self.st.word = u16::from(data);
                if op.is_exchange_stack() {
                    self.st.regs.wz = pair(hi(r.wz), data);
                } else {
                    self.st.regs.sp = r.sp.wrapping_add(1);
                }
            }
            Phase::StackHigh => {
                let value = pair(data, lo(self.st.word));
                if op.is_exchange_stack() {
                    self.st.regs.wz = value;
                    self.st.regs.sp = r.sp.wrapping_add(1);
                } else {
                    self.st.regs.sp = r.sp.wrapping_add(1);
                    if op.is_pop() {
                        self.set_reg_pair(self.pair_field(), true, value);
                    } else {
                        self.st.regs.pc = value;
                        self.st.regs.wz = value;
                        if op.is_return_interrupt() {
                            self.st.regs.iff1 = r.iff2;
                        }
                    }
                }
            }
            Phase::ExchangeWriteFirst => self.st.regs.sp = r.sp.wrapping_sub(1),
            Phase::ExchangeWriteSecond => self.set_index_or_hl(r.wz),
            Phase::PushLow => match op {
                Op::Call | Op::Rst | Op::Im0Rst | Op::Im1 | Op::Nmi => self.st.regs.pc = r.wz,
                Op::Byte(_)
                | Op::Word(_)
                | Op::Cb(_)
                | Op::RotateA(_)
                | Op::BlockCompare
                | Op::BlockInput
                | Op::BlockOutput
                | Op::BlockTransfer
                | Op::Ccf
                | Op::Cpl
                | Op::Daa
                | Op::DecByte
                | Op::DecWord
                | Op::Di
                | Op::Djnz
                | Op::Ei
                | Op::ExchangeAf
                | Op::ExchangeDeHl
                | Op::ExchangeStack
                | Op::Exx
                | Op::Halt
                | Op::HaltIdle
                | Op::Im
                | Op::Im2
                | Op::InBc
                | Op::InImmediate
                | Op::IncByte
                | Op::IncWord
                | Op::IndexCb
                | Op::Jp
                | Op::Jr
                | Op::LoadAToSpecial
                | Op::LoadByte
                | Op::LoadSpecialToA
                | Op::LoadStackPointer
                | Op::LoadWord
                | Op::Neg
                | Op::Nop
                | Op::OutBc
                | Op::OutImmediate
                | Op::Pop
                | Op::Prefix
                | Op::Push
                | Op::Reset
                | Op::Ret
                | Op::RetConditional
                | Op::ReturnInterrupt
                | Op::Rld
                | Op::Rrd
                | Op::Scf => {}
            },
            Phase::PortData if op.is_in_bc() => {
                if self.y() != 6 {
                    self.set_reg_byte(self.y(), false, data);
                }
                self.set_flags(szp(data) | (r.f & C));
                self.st.regs.wz = self.st.addr.wrapping_add(1);
            }
            Phase::PortData if op.is_in_immediate() => {
                self.st.regs.a = data;
                self.st.regs.wz = self.st.word.wrapping_add(1);
            }
            Phase::PortStore if op.is_out_immediate() => {
                self.st.regs.wz = pair(hi(self.st.word), lo(self.st.word).wrapping_add(1));
            }
            Phase::PortStore if op.is_out_bc() => self.st.regs.wz = r.bc.wrapping_add(1),
            Phase::BlockDestination | Phase::SelectTransfer | Phase::SelectInput => {
                if op.is_block_transfer() {
                    self.block_transfer();
                } else {
                    self.block_io(true);
                }
            }
            Phase::PortStore | Phase::SelectOutput => self.block_io(false),
            Phase::IndexedOpcode => self.begin_instruction(op),
            Phase::IgnoreVector => self.st.regs.wz = u16::from(data),
            Phase::VectorByte if op.is_im0_rst() => self.st.regs.wz = u16::from(data & 0x38),
            Phase::DummyOpcode if op.is_nmi() => self.st.regs.wz = 0x0066,
            Phase::PrefixByte if matches!(self.st.opcode, 0xdd | 0xfd) => self.st.regs.q = 0,
            Phase::VectorHigh => {
                let handler = pair(data, lo(self.st.word));
                self.st.regs.wz = handler;
                self.st.regs.pc = handler;
            }
            Phase::AluHigh
            | Phase::AluLow
            | Phase::Assert
            | Phase::BlockSource
            | Phase::Compare
            | Phase::Displacement
            | Phase::DummyOpcode
            | Phase::IndexAddress
            | Phase::PortData
            | Phase::PrefixByte
            | Phase::PushHigh
            | Phase::RelativeOffset
            | Phase::RelativeTarget
            | Phase::Rewind
            | Phase::RotateDigits
            | Phase::SelectCompare
            | Phase::SelectRelative
            | Phase::Store
            | Phase::StoreHigh
            | Phase::VectorByte => {}
        }
        None
    }

    fn byte_load_address(&self) -> u16 {
        match self.st.opcode {
            0x02 | 0x0a => self.st.regs.bc,
            0x12 | 0x1a => self.st.regs.de,
            0x32 | 0x3a => self.st.regs.wz,
            _ => self.indirect_hl(),
        }
    }

    fn begin_instruction(&mut self, op: Op) {
        if !op.is_scf_or_ccf() {
            self.st.regs.q = 0;
        }
        self.st.regs.p = false;
        self.st.regs.ei = false;
    }

    #[allow(clippy::too_many_lines)]
    fn execute_opcode(&mut self, op: Op) {
        self.begin_instruction(op);
        let r = self.st.regs;
        let code = self.st.opcode;
        match op {
            Op::Byte(alu) if code < 0xc0 && self.z() != 6 => {
                self.alu_byte(alu, self.reg_byte(self.z(), true));
            }
            Op::Cb(cb) if self.z() != 6 => {
                let value = self.cb(cb, self.reg_byte(self.z(), false), false);
                if !cb.is_bit() {
                    self.set_reg_byte(self.z(), false, value);
                }
            }
            Op::LoadByte if (0x40..0x80).contains(&code) && self.y() != 6 && self.z() != 6 => {
                self.set_reg_byte(self.y(), true, self.reg_byte(self.z(), true));
            }
            Op::IncByte | Op::DecByte if self.y() != 6 => {
                let value = self.inc_dec_byte(self.reg_byte(self.y(), true), op.is_dec_byte());
                self.set_reg_byte(self.y(), true, value);
            }
            Op::IncWord | Op::DecWord => {
                let field = self.pair_field();
                let old = self.reg_pair(field, false);
                let value = if op.is_inc_word() {
                    old.wrapping_add(1)
                } else {
                    old.wrapping_sub(1)
                };
                self.set_reg_pair(field, false, value);
            }
            Op::RotateA(rotate) => self.rotate_a(rotate),
            Op::Daa => self.daa(),
            Op::Neg => self.neg(),
            Op::Scf | Op::Ccf => self.carry_flags(op.is_ccf()),
            Op::Cpl => {
                self.st.regs.a = !r.a;
                self.set_flags((r.f & !XY) | (!r.a & XY) | H | N);
            }
            Op::Djnz => self.st.regs.bc = r.bc.wrapping_sub(0x100),
            Op::Jp if code == 0xe9 => self.st.regs.pc = self.index_or_hl(),
            Op::LoadStackPointer if code == 0xf9 => self.st.regs.sp = self.index_or_hl(),
            Op::ExchangeAf => {
                self.st.regs.af_alt = pair(r.a, r.f);
                [self.st.regs.a, self.st.regs.f] = r.af_alt.to_be_bytes();
            }
            Op::ExchangeDeHl => {
                // §5.4: the prefix is consumed, and HL is not redirected.
                self.st.regs.de = r.hl;
                self.st.regs.hl = r.de;
            }
            Op::Exx => {
                self.st.regs.bc = r.bc_alt;
                self.st.regs.de = r.de_alt;
                self.st.regs.hl = r.hl_alt;
                self.st.regs.bc_alt = r.bc;
                self.st.regs.de_alt = r.de;
                self.st.regs.hl_alt = r.hl;
            }
            Op::Rst => self.st.regs.wz = u16::from(code & 0x38),
            Op::Di | Op::Ei => {
                let enable = op.is_ei();
                self.st.regs.iff1 = enable;
                self.st.regs.iff2 = enable;
                self.st.regs.ei = enable;
            }
            Op::Im => {
                self.st.regs.im = match self.y() & 3 {
                    2 => 1,
                    3 => 2,
                    _ => 0,
                }
            }
            Op::LoadAToSpecial => {
                if code == 0x47 {
                    self.st.regs.i = r.a;
                } else {
                    self.st.regs.r = r.a;
                }
            }
            Op::LoadSpecialToA => {
                let value = if code == 0x57 { r.i } else { r.r };
                self.st.regs.a = value;
                self.st.regs.p = true;
                self.set_flags(szxy(value) | flag(r.iff2, PV) | (r.f & C));
            }
            Op::BlockCompare
            | Op::BlockInput
            | Op::BlockOutput
            | Op::BlockTransfer
            | Op::Byte(_)
            | Op::Call
            | Op::Cb(_)
            | Op::DecByte
            | Op::ExchangeStack
            | Op::Halt
            | Op::HaltIdle
            | Op::Im0Rst
            | Op::Im1
            | Op::Im2
            | Op::InBc
            | Op::InImmediate
            | Op::IncByte
            | Op::IndexCb
            | Op::Jp
            | Op::Jr
            | Op::LoadByte
            | Op::LoadStackPointer
            | Op::LoadWord
            | Op::Nmi
            | Op::Nop
            | Op::OutBc
            | Op::OutImmediate
            | Op::Pop
            | Op::Prefix
            | Op::Push
            | Op::Reset
            | Op::Ret
            | Op::RetConditional
            | Op::ReturnInterrupt
            | Op::Rld
            | Op::Rrd
            | Op::Word(_) => {}
        }
    }

    fn direction(&self) -> i16 {
        if self.st.opcode & 8 == 0 { 1 } else { -1 }
    }

    fn block_transfer(&mut self) {
        let delta = self.direction();
        let r = &mut self.st.regs;
        r.hl = r.hl.wrapping_add_signed(delta);
        r.de = r.de.wrapping_add_signed(delta);
        r.bc = r.bc.wrapping_sub(1);
        let sum = r.a.wrapping_add(self.st.byte);
        let flags = (r.f & (S | Z | C)) | flag(r.bc != 0, PV) | (sum & X) | ((sum & 2) << 4);
        self.set_flags(flags);
    }

    fn block_compare(&mut self) {
        let delta = self.direction();
        let r = &mut self.st.regs;
        let byte = self.st.byte;
        let difference = r.a.wrapping_sub(byte);
        let half = (r.a ^ byte ^ difference) & H;
        let adjusted = difference.wrapping_sub(half >> 4);
        r.hl = r.hl.wrapping_add_signed(delta);
        r.wz = r.wz.wrapping_add_signed(delta);
        r.bc = r.bc.wrapping_sub(1);
        let flags = (r.f & C)
            | (szxy(difference) & (S | Z))
            | half
            | N
            | flag(r.bc != 0, PV)
            | (adjusted & X)
            | ((adjusted & 2) << 4);
        self.set_flags(flags);
    }

    fn block_io(&mut self, input: bool) {
        let delta = self.direction();
        let data = self.st.byte;
        let r = &mut self.st.regs;
        r.hl = r.hl.wrapping_add_signed(delta);
        r.wz = r.bc.wrapping_add_signed(delta);
        if input {
            r.bc = r.bc.wrapping_sub(0x100);
        }
        let offset = if input {
            lo(r.bc.wrapping_add_signed(delta))
        } else {
            lo(r.hl)
        };
        let (sum, carry) = offset.overflowing_add(data);
        let b = hi(r.bc);
        self.set_flags(
            szxy(b) | flag(carry, C | H) | flag(data & S != 0, N) | flag(parity((sum & 7) ^ b), PV),
        );
    }

    fn block_rewind(&mut self, op: Op) {
        let r = &mut self.st.regs;
        r.pc = r.pc.wrapping_sub(2);
        r.wz = r.pc.wrapping_add(1);
        let mut flags = (r.f & !XY) | (hi(r.pc) & XY);
        if op.is_block_input_or_block_output() {
            let b = hi(r.bc);
            let (parity_source, half) = match flags & (C | N) {
                C => (b.wrapping_add(1), b & 15 == 15),
                bits if bits == C | N => (b.wrapping_sub(1), b.trailing_zeros() >= 4),
                _ => (b, false),
            };
            let parity = (flags & PV != 0) == parity(parity_source & 7);
            flags = (flags & !(H | PV)) | flag(half, H) | flag(parity, PV);
        }
        self.set_flags(flags);
    }
}
