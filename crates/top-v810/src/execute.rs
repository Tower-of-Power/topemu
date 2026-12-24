// SPDX-License-Identifier: MPL-2.0
//! Operand capture, integer operations, and word transfer sequencing.

use crate::{
    Bus, Class, Core, Event, Halt, Instruction, Op, Path, Phase, Profile, Space, Width, WordBus,
    bus::{Transfer, Use},
    condition, float,
    profile::Own,
    psw,
};

pub(crate) fn width(op: Op) -> Width {
    match op {
        Op::LdB | Op::StB | Op::InB | Op::OutB => Width::Byte,
        Op::LdH | Op::StH | Op::InH | Op::OutH => Width::Half,
        _ => Width::Word,
    }
}

fn add(a: u32, b: u32) -> (u32, u32) {
    let (result, carry) = a.overflowing_add(b);
    let overflow = (!(a ^ b) & (a ^ result)) >> 31 != 0;
    (result, alu_flags(result, carry, overflow))
}

fn subtract(a: u32, b: u32) -> (u32, u32) {
    let (result, borrow) = a.overflowing_sub(b);
    let overflow = ((a ^ b) & (a ^ result)) >> 31 != 0;
    (result, alu_flags(result, borrow, overflow))
}

fn alu_flags(value: u32, carry: bool, overflow: bool) -> u32 {
    psw::sign_zero(value) | (u32::from(carry) * psw::CY) | (u32::from(overflow) * psw::OV)
}

fn shift(op: Op, a: u32, count: u32) -> (u32, u32) {
    let count = count & 31;
    let (result, outgoing) = match op {
        Op::Shl | Op::ShlImm => (a << count, a.wrapping_shr(32 - count)),
        Op::Shr | Op::ShrImm => (a >> count, a.wrapping_shr(count.wrapping_sub(1))),
        _ => (
            ((a as i32) >> count) as u32,
            a.wrapping_shr(count.wrapping_sub(1)),
        ),
    };
    (
        result,
        alu_flags(result, count != 0 && outgoing & 1 != 0, false),
    )
}

impl<P: Profile> Core<P> {
    pub(crate) fn prepare(&mut self, bus: &impl Bus) {
        let i = self.instruction();
        self.s.frame.a = self.s.gpr[usize::from(i.y())];
        self.s.frame.b = self.s.gpr[usize::from(i.x())];
        self.s.frame.aux = self.s.gpr[30];
        self.s.frame.next_pc = self.next_pc();
        let form = i.op.form();
        self.s.clocks = form.clocks;
        self.s.phase = Phase::Execute;
        match form.path {
            Path::Branch | Path::Redirect => {
                if form.path == Path::Redirect || condition(i.condition(), self.s.psw) {
                    let target = i.branch_target(self.s.pc).unwrap_or(self.s.frame.b & !1);
                    self.s.frame.next_pc = target;
                    self.s.clocks = 3 + u8::from(self.cache_active(bus) && target & 2 != 0);
                }
            }
            Path::Load | Path::Store | Path::Input | Path::Output | Path::Interlocked => {
                self.prepare_data(bus, i);
            }
            Path::Search | Path::String => self.s.phase = Phase::StringStart,
            Path::Simple | Path::Abortable | Path::Cache => {}
        }
    }

    fn prepare_data(&mut self, bus: &impl Bus, i: Instruction) {
        let path = i.op.form().path;
        let width = width(i.op);
        let raw_address = self.s.frame.b.wrapping_add_signed(i.imm16());
        let addr = raw_address & !(width.bytes() - 1);
        self.s.frame.address = addr;
        self.s.phase = Phase::Data;
        if path == Path::Input && raw_address != addr {
            self.s.frame.result = width.mask();
            self.s.phase = Phase::DataCommit;
            return;
        }
        let space = if matches!(path, Path::Input | Path::Output) {
            Space::Io
        } else {
            Space::Memory
        };
        let write = matches!(path, Path::Store | Path::Output);
        let split = width == Width::Word && bus.word_bus(space, addr, write) == WordBus::Split16;
        let (kind, before, after) = match path {
            Path::Load => (
                Use::Load,
                1,
                match self.s.previous {
                    Class::Long => 0,
                    Class::Load => {
                        if split {
                            3
                        } else {
                            1
                        }
                    }
                    _ => {
                        if split {
                            4
                        } else {
                            2
                        }
                    }
                },
            ),
            Path::Input => (Use::Load, if split { 5 } else { 3 }, 0),
            Path::Store | Path::Output => {
                let repeated = matches!(
                    (path, self.s.previous),
                    (Path::Store, Class::Store) | (Path::Output, Class::Out)
                );
                (
                    Use::Store,
                    1,
                    if repeated {
                        if split { 3 } else { 1 }
                    } else {
                        0
                    },
                )
            }
            Path::Interlocked => (Use::CaxiRead, 26, 0),
            _ => unreachable!("only data forms can issue an operand transfer"),
        };
        self.s.clocks = after;
        self.transfer(Transfer::new(
            kind,
            addr,
            width,
            split,
            before,
            0,
            if write {
                self.s.frame.a & width.mask()
            } else {
                0
            },
        ));
        if let Some(transfer) = &mut self.s.transfer {
            transfer.space = space;
        }
    }

    pub(crate) fn caxi_write(&mut self, bus: &impl Bus, word: u32) {
        let address = self.s.frame.address;
        let split = bus.word_bus(Space::Memory, address, true) == WordBus::Split16;
        self.s.frame.result = word;
        let value = if self.s.frame.a == word {
            self.s.frame.aux
        } else {
            word
        };
        self.transfer(Transfer::new(
            Use::CaxiWrite,
            address,
            Width::Word,
            split,
            0,
            0,
            value,
        ));
    }

    pub(crate) fn data_complete(&mut self, transfer: Transfer, data: u32) {
        self.s.phase = Phase::DataCommit;
        if transfer.use_ == Use::Load {
            self.s.frame.result = match self.instruction().op {
                Op::LdB => (i32::from(data as i8)) as u32,
                Op::LdH => (i32::from(data as i16)) as u32,
                _ => data,
            };
        }
    }

    pub(crate) fn commit_data(&mut self) {
        let i = self.instruction();
        let result = self.s.frame.result;
        if i.op == Op::Caxi {
            self.flags(psw::ARITH, subtract(self.s.frame.a, result).1);
        }
        if matches!(
            i.op.form().path,
            Path::Load | Path::Input | Path::Interlocked
        ) {
            self.write(i.y(), result);
        }
        self.finish(self.next_pc());
    }

    pub(crate) fn execute(&mut self) -> Option<Event> {
        let i = self.instruction();
        let (a, b) = (self.s.frame.a, self.s.frame.b);
        match i.op {
            Op::IllegalShort | Op::IllegalLong => {
                return self.fault(0xff90, 0xffff_ff90, self.s.pc, true);
            }
            Op::Trap => {
                return self.fault(
                    0xffa0 + u16::from(i.x()),
                    0xffff_ffa0 + u32::from(i.x() & 16),
                    self.next_pc(),
                    true,
                );
            }
            Op::Reti => {
                let (pc, status) = if self.s.psw & psw::NP != 0 {
                    (self.s.fepc, self.s.fepsw)
                } else {
                    (self.s.eipc, self.s.eipsw)
                };
                self.s.psw = status;
                self.finish(pc);
                return None;
            }
            Op::Halt => self.s.halt = Halt::Normal,
            Op::Jal => self.write(31, self.next_pc()),
            Op::Bcond | Op::Jmp | Op::Jr => {}
            Op::Ldsr => {
                if self.load_system(i.x(), a) {
                    return None;
                }
            }
            Op::Stsr => self.write(i.y(), self.system_register(i.x())),
            Op::Mul | Op::Mulu => self.multiply(i, a, b),
            Op::Div | Op::Divu => {
                if b == 0 {
                    return self.fault(0xff80, 0xffff_ff80, self.s.pc, true);
                }
                self.divide(i, a, b);
            }
            Op::Cmpf
            | Op::CvtWs
            | Op::CvtSw
            | Op::Addf
            | Op::Subf
            | Op::Mulf
            | Op::Divf
            | Op::TrncSw => {
                let outcome = float::execute(i.op, a, b);
                if let Some(value) = outcome.value {
                    self.write(i.y(), value);
                }
                if let Some((mask, flags)) = outcome.flags {
                    self.flags(mask, flags);
                }
                self.s.psw |= outcome.sticky;
                if let Some(code) = outcome.trap {
                    return self.fault(code, 0xffff_ff60, self.s.pc, true);
                }
            }
            Op::Cli | Op::Sei | Op::Xb | Op::Xh | Op::Rev | Op::Mpyhw if P::NINTENDO => {
                self.nintendo(i, a, b);
            }
            _ => self.alu(i, a, b),
        }
        self.finish(self.s.frame.next_pc);
        None
    }

    fn alu(&mut self, i: Instruction, a: u32, b: u32) {
        let imm = u32::from(i.extension);
        let signed_imm = i.imm5() as u32;
        let (value, flags, mask) = match i.op {
            Op::Mov => (b, 0, 0),
            Op::MovImm => (signed_imm, 0, 0),
            Op::Movea => (b.wrapping_add_signed(i.imm16()), 0, 0),
            Op::Movhi => (b.wrapping_add(imm << 16), 0, 0),
            Op::Setf => (u32::from(condition(i.x(), self.s.psw)), 0, 0),
            Op::Add
            | Op::AddImm
            | Op::Addi
            | Op::Sub
            | Op::Cmp
            | Op::CmpImm
            | Op::Shl
            | Op::Shr
            | Op::Sar
            | Op::ShlImm
            | Op::ShrImm
            | Op::SarImm => {
                let (value, flags) = match i.op {
                    Op::Add => add(a, b),
                    Op::AddImm => add(a, signed_imm),
                    Op::Addi => add(b, i.imm16() as u32),
                    Op::Sub | Op::Cmp => subtract(a, b),
                    Op::CmpImm => subtract(a, signed_imm),
                    Op::Shl | Op::Shr | Op::Sar => shift(i.op, a, b),
                    _ => shift(i.op, a, u32::from(i.x())),
                };
                (value, flags, psw::ARITH)
            }
            _ => {
                let value = match i.op {
                    Op::Or => a | b,
                    Op::And => a & b,
                    Op::Xor => a ^ b,
                    Op::Not => !b,
                    Op::Ori => b | imm,
                    Op::Andi => b & imm,
                    Op::Xori => b ^ imm,
                    _ => unreachable!("the phase engine routes only ALU instructions here"),
                };
                (value, psw::sign_zero(value), psw::Z | psw::S | psw::OV)
            }
        };
        if !matches!(i.op, Op::Cmp | Op::CmpImm) {
            self.write(i.y(), value);
        }
        self.flags(mask, flags);
    }

    /// The six instructions of the NVC profile (spec "Profiles"). None of
    /// them changes an arithmetic flag.
    fn nintendo(&mut self, i: Instruction, a: u32, b: u32) {
        let value = match i.op {
            Op::Cli => return self.flags(psw::ID, 0),
            Op::Sei => return self.flags(psw::ID, psw::ID),
            Op::Xb => (a & 0xffff_0000) | u32::from((a as u16).swap_bytes()),
            Op::Xh => a.rotate_left(16),
            Op::Rev => b.reverse_bits(),
            _ => a.wrapping_mul((((b << 15) as i32) >> 15) as u32),
        };
        self.write(i.y(), value);
    }

    fn multiply(&mut self, i: Instruction, a: u32, b: u32) {
        let (product, overflow) = if i.op == Op::Mul {
            let value = i64::from(a as i32) * i64::from(b as i32);
            (value as u64, i32::try_from(value).is_err())
        } else {
            let value = u64::from(a) * u64::from(b);
            (value, u32::try_from(value).is_err())
        };
        self.write(30, (product >> 32) as u32);
        self.write(i.y(), product as u32);
        self.flags(
            psw::Z | psw::S | psw::OV,
            alu_flags(product as u32, false, overflow),
        );
    }

    fn divide(&mut self, i: Instruction, a: u32, b: u32) {
        let (quotient, remainder, overflow) = if i.op == Op::Div {
            let (a, b) = (a as i32, b as i32);
            let (q, overflow) = a.overflowing_div(b);
            (q as u32, a.wrapping_rem(b) as u32, overflow)
        } else {
            (a / b, a % b, false)
        };
        self.write(30, remainder);
        self.write(i.y(), quotient);
        self.flags(
            psw::Z | psw::S | psw::OV,
            alu_flags(quotient, false, overflow),
        );
    }

    // True when the instruction has more work after the LDSR clock.
    pub(crate) fn load_system(&mut self, id: u8, value: u32) -> bool {
        match id {
            0 => self.s.eipc = value & !1,
            1 => self.s.eipsw = value & psw::MASK,
            2 => self.s.fepc = value & !1,
            3 => self.s.fepsw = value & psw::MASK,
            5 => self.s.psw = value & psw::MASK,
            24 => {
                self.s.ice = value & 2 != 0;
                match value & 0x31 {
                    1 => self.s.cache.clear(value),
                    command @ (0x10 | 0x20) => {
                        self.start_maintenance(value & 0xffff_ff00, command == 0x20);
                        return true;
                    }
                    _ => {}
                }
            }
            25 => self.s.adtre = value & !1,
            _ => self.own.load(id, value),
        }
        false
    }
}
