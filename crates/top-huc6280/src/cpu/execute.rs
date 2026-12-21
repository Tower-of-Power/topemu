// SPDX-License-Identifier: MPL-2.0
use super::{Cpu, Program, Speed};
use crate::{
    IRQ2_VECTOR, Mode, STACK_PAGE, ZERO_PAGE,
    alu::{self, B, C, D, I, N, T, V, Z},
    bus::{Access, AccessKind, Direction, Target},
    micro::{Guard, Micro},
    tables::Operation,
};

impl Cpu {
    fn bit(&self) -> u8 {
        (self.state.opcode >> 4) & 7
    }

    fn taken(&self) -> bool {
        let p = self.state.registers.p;
        match self.decode().operation {
            Operation::Bcc => p & C == 0,
            Operation::Bcs => p & C != 0,
            Operation::Beq => p & Z != 0,
            Operation::Bne => p & Z == 0,
            Operation::Bmi => p & N != 0,
            Operation::Bpl => p & N == 0,
            Operation::Bvc => p & V == 0,
            Operation::Bvs => p & V != 0,
            Operation::Bbr => self.state.data & (1 << self.bit()) == 0,
            Operation::Bbs => self.state.data & (1 << self.bit()) != 0,
            Operation::Bra => true,
            _ => false,
        }
    }

    pub(super) fn guard(&self, guard: Guard) -> bool {
        match guard {
            Guard::Always => true,
            Guard::Taken => self.taken(),
            Guard::T => self.state.t_latch,
            Guard::DecimalNoT => self.state.registers.p & D != 0 && !self.state.t_latch,
            Guard::DecimalT => self.state.registers.p & D != 0 && self.state.t_latch,
        }
    }

    fn word(&self, offset: usize) -> u16 {
        u16::from_le_bytes([self.state.operands[offset], self.state.operands[offset + 1]])
    }

    fn zp_pointer(&self) -> u8 {
        if self.decode().opcode.mode == Mode::Ix {
            self.state.operands[0].wrapping_add(self.state.registers.x)
        } else {
            self.state.operands[0]
        }
    }

    fn effective(&self) -> u16 {
        use Mode::{Abs, Ai, Ax, Axi, Ay, Ia, Iax, Ix, Iy, Iz, Izx, Zi, Zp, Zr, Zx, Zy};
        let regs = self.state.registers;
        let [lo, hi, ..] = self.state.operands;
        match self.decode().opcode.mode {
            Zp | Zr => ZERO_PAGE + u16::from(lo),
            Zx => ZERO_PAGE + u16::from(lo.wrapping_add(regs.x)),
            Zy => ZERO_PAGE + u16::from(lo.wrapping_add(regs.y)),
            Iz => ZERO_PAGE + u16::from(hi),
            Izx => ZERO_PAGE + u16::from(hi.wrapping_add(regs.x)),
            Abs | Ai => self.word(0),
            Ax | Axi => self.word(0).wrapping_add(u16::from(regs.x)),
            Ay => self.word(0).wrapping_add(u16::from(regs.y)),
            Ia => self.word(1),
            Iax => self.word(1).wrapping_add(u16::from(regs.x)),
            Ix | Zi => u16::from_le_bytes(self.state.pointer),
            Iy => u16::from_le_bytes(self.state.pointer).wrapping_add(u16::from(regs.y)),
            _ => unreachable!("micro-op has no data address"),
        }
    }

    fn vector(&self) -> u16 {
        if self.state.program == Program::Interrupt {
            self.state.vector
        } else {
            IRQ2_VECTOR
        }
    }

    fn operand(&self) -> u8 {
        if self.decode().opcode.mode == Mode::Imm {
            self.state.operands[0]
        } else {
            self.state.data
        }
    }

    fn modified(&self) -> (u8, u8) {
        let regs = self.state.registers;
        let dec = self.decode();
        let byte = if dec.opcode.mode == Mode::Acc {
            regs.a
        } else {
            self.state.data
        };
        alu::modify(dec.operation, regs.p, regs.a, byte, self.bit())
    }

    fn store(&self) -> u8 {
        let r = self.state.registers;
        match self.decode().operation {
            Operation::Sta | Operation::Pha => r.a,
            Operation::Stx | Operation::Phx => r.x,
            Operation::Sty | Operation::Phy => r.y,
            Operation::Php => r.p | B,
            Operation::Stz => 0,
            _ => unreachable!("micro-op has no store register"),
        }
    }

    pub(super) fn access(&self, micro: Micro) -> Option<Access> {
        use AccessKind::{Data, Dummy, Opcode, Operand, Stack, Vector};
        use Direction::{Read, Write};
        let regs = self.state.registers;
        let pc = regs.pc;
        let stack_push = |value| (STACK_PAGE + u16::from(regs.s), Stack, Write(value));
        let stack_pull = || (STACK_PAGE + u16::from(regs.s.wrapping_add(1)), Stack, Read);
        let (address, kind, direction) = match micro {
            Micro::Fetch => (pc, Opcode, Read),
            Micro::O0 | Micro::O1 | Micro::O2 | Micro::O3 | Micro::O4 | Micro::O5 => {
                (pc, Operand, Read)
            }
            Micro::Dummy | Micro::SpeedDummy => (pc, Dummy, Read),
            Micro::Idle => return None,
            Micro::PointerLow => (ZERO_PAGE + u16::from(self.zp_pointer()), Data, Read),
            Micro::PointerHigh => (
                ZERO_PAGE + u16::from(self.zp_pointer().wrapping_add(1)),
                Data,
                Read,
            ),
            Micro::ReadData | Micro::JumpLow => (self.effective(), Data, Read),
            Micro::JumpHigh => (self.effective().wrapping_add(1), Data, Read),
            Micro::WriteData => (self.effective(), Data, Write(self.store())),
            Micro::WriteModified => (self.effective(), Data, Write(self.modified().0)),
            Micro::TRead => (ZERO_PAGE + u16::from(regs.x), Data, Read),
            Micro::TWrite => {
                let (value, _) = alu::accumulator(
                    self.decode().operation,
                    regs.p,
                    self.state.t_data,
                    self.operand(),
                );
                (ZERO_PAGE + u16::from(regs.x), Data, Write(value))
            }
            Micro::PushPcHigh => stack_push(pc.to_le_bytes()[1]),
            Micro::PushPcLow => stack_push(pc.to_le_bytes()[0]),
            Micro::PushReturnHigh => stack_push(pc.wrapping_sub(1).to_le_bytes()[1]),
            Micro::PushReturnLow => stack_push(pc.wrapping_sub(1).to_le_bytes()[0]),
            Micro::PushBreak => stack_push(regs.p | B),
            Micro::PushInterrupt => stack_push(regs.p & !B),
            Micro::PushRegister => stack_push(self.store()),
            Micro::PushX => stack_push(regs.x),
            Micro::PushY => stack_push(regs.y),
            Micro::PushA => stack_push(regs.a),
            Micro::PullRegister
            | Micro::PullStatus
            | Micro::PullLow
            | Micro::PullHigh
            | Micro::PullPcHigh
            | Micro::PullX
            | Micro::PullA
            | Micro::PullY => stack_pull(),
            Micro::VectorLow => (self.vector(), Vector, Read),
            Micro::VectorHigh => (self.vector().wrapping_add(1), Vector, Read),
            Micro::Strobe => {
                let port = match self.decode().operation {
                    Operation::St0 => 0,
                    Operation::St1 => 2,
                    Operation::St2 => 3,
                    _ => unreachable!("invalid VDC strobe operation"),
                };
                return Some(Access {
                    target: Target::VdcPort(port),
                    kind: AccessKind::VdcStrobe,
                    direction: Write(self.state.operands[0]),
                });
            }
            Micro::BlockRead => (self.block_source(), AccessKind::BlockRead, Read),
            Micro::BlockWrite => (
                self.block_destination(),
                AccessKind::BlockWrite,
                Write(self.state.data),
            ),
        };
        Some(self.mapped(address, kind, direction))
    }

    pub(super) fn commit(&mut self, micro: Micro, value: u8) {
        use Micro::{
            BlockRead, Fetch, JumpHigh, JumpLow, PointerHigh, PointerLow, PullA, PullHigh, PullLow,
            PullPcHigh, PullRegister, PullStatus, PullX, PullY, PushA, PushBreak, PushInterrupt,
            PushPcHigh, PushPcLow, PushRegister, PushReturnHigh, PushReturnLow, PushX, PushY,
            ReadData, SpeedDummy, TRead, VectorHigh, VectorLow,
        };
        let operation = self.decode().operation;
        let regs = &mut self.state.registers;
        if let Some(slot) = micro.operand() {
            regs.pc = regs.pc.wrapping_add(1);
            self.state.operands[slot] = value;
            return;
        }
        match micro {
            Fetch => {
                self.state.opcode = value;
                regs.pc = regs.pc.wrapping_add(1);
            }
            SpeedDummy => {
                self.state.speed = if operation == Operation::Csh {
                    Speed::High
                } else {
                    Speed::Low
                }
            }
            ReadData | BlockRead => self.state.data = value,
            TRead => self.state.t_data = value,
            PointerLow | JumpLow | VectorLow | PullLow => self.state.pointer[0] = value,
            PointerHigh | PullHigh => self.state.pointer[1] = value,
            JumpHigh | VectorHigh | PullPcHigh => {
                self.state.pointer[1] = value;
                regs.pc = u16::from_le_bytes(self.state.pointer);
            }
            PullStatus => regs.p = value & !B,
            PullRegister => match operation {
                Operation::Plp => regs.p = value & !B,
                Operation::Pla => {
                    regs.a = value;
                    regs.p = alu::nz(regs.p, value);
                }
                Operation::Plx => {
                    regs.x = value;
                    regs.p = alu::nz(regs.p, value);
                }
                Operation::Ply => {
                    regs.y = value;
                    regs.p = alu::nz(regs.p, value);
                }
                _ => unreachable!("invalid register pull"),
            },
            PullA => regs.a = value,
            PullX => regs.x = value,
            PullY => regs.y = value,
            _ => {}
        }
        match micro {
            PushPcHigh | PushPcLow | PushReturnHigh | PushReturnLow | PushRegister | PushA
            | PushX | PushY => {
                regs.s = regs.s.wrapping_sub(1);
            }
            PushBreak | PushInterrupt => {
                regs.s = regs.s.wrapping_sub(1);
                regs.p = (regs.p | I) & !(D | T);
            }
            PullRegister | PullStatus | PullLow | PullHigh | PullPcHigh | PullX | PullA | PullY => {
                regs.s = regs.s.wrapping_add(1);
            }
            _ => {}
        }
    }

    pub(super) fn complete_opcode(&mut self) {
        use Operation::{
            Adc, And, Asl, Bbr, Bbs, Bcc, Bcs, Beq, Bit, Bmi, Bne, Bpl, Bra, Bsr, Bvc, Bvs, Cla,
            Clc, Cld, Cli, Clv, Clx, Cly, Cmp, Cpx, Cpy, Dec, Dex, Dey, Eor, Inc, Inx, Iny, Jmp,
            Jsr, Lda, Ldx, Ldy, Lsr, Ora, Rmb, Rol, Ror, Rts, Sax, Say, Sbc, Sec, Sed, Sei, Set,
            Smb, Sxy, Tam, Tax, Tay, Tma, Trb, Tsb, Tst, Tsx, Txa, Txs, Tya,
        };
        let dec = self.decode();
        let r = self.state.registers;
        let result = &mut self.state.registers;
        // Actions that need more of the CPU state take a fresh borrow in their arm.
        match dec.operation {
            Cla => result.a = 0,
            Clx => result.x = 0,
            Cly => result.y = 0,
            Sxy => core::mem::swap(&mut result.x, &mut result.y),
            Sax => core::mem::swap(&mut result.a, &mut result.x),
            Say => core::mem::swap(&mut result.a, &mut result.y),
            Clc => result.p &= !C,
            Cld => result.p &= !D,
            Cli => result.p &= !I,
            Clv => result.p &= !V,
            Sec => result.p |= C,
            Sed => result.p |= D,
            Sei => result.p |= I,
            Set => result.p |= T,
            Tax => {
                result.x = r.a;
                result.p = alu::nz(r.p, r.a);
            }
            Tay => {
                result.y = r.a;
                result.p = alu::nz(r.p, r.a);
            }
            Tsx => {
                result.x = r.s;
                result.p = alu::nz(r.p, r.s);
            }
            Txa => {
                result.a = r.x;
                result.p = alu::nz(r.p, r.x);
            }
            Tya => {
                result.a = r.y;
                result.p = alu::nz(r.p, r.y);
            }
            Txs => result.s = r.x,
            Dex => {
                result.x = r.x.wrapping_sub(1);
                result.p = alu::nz(r.p, result.x);
            }
            Dey => {
                result.y = r.y.wrapping_sub(1);
                result.p = alu::nz(r.p, result.y);
            }
            Inx => {
                result.x = r.x.wrapping_add(1);
                result.p = alu::nz(r.p, result.x);
            }
            Iny => {
                result.y = r.y.wrapping_add(1);
                result.p = alu::nz(r.p, result.y);
            }
            Jmp if dec.opcode.mode == Mode::Abs => self.state.registers.pc = self.effective(),
            Jsr => self.state.registers.pc = self.word(0),
            Rts => result.pc = u16::from_le_bytes(self.state.pointer).wrapping_add(1),
            Bsr | Bbr | Bbs | Bcc | Bcs | Beq | Bmi | Bne | Bpl | Bra | Bvc | Bvs => {
                if dec.operation == Bsr || self.taken() {
                    let slot = usize::from(dec.opcode.mode == Mode::Zr);
                    let offset = i16::from(i8::from_ne_bytes([self.state.operands[slot]]));
                    self.state.registers.pc = r.pc.wrapping_add_signed(offset);
                }
            }
            Tam | Tma => self.complete_mapper(dec.operation),
            Asl | Dec | Inc | Lsr | Rmb | Rol | Ror | Smb | Trb | Tsb => {
                let (value, p) = self.modified();
                self.state.registers.p = p;
                if dec.opcode.mode == Mode::Acc {
                    self.state.registers.a = value;
                }
            }
            Adc | And | Eor | Ora | Sbc | Bit | Cmp | Cpx | Cpy | Lda | Ldx | Ldy | Tst => {
                self.complete_read(dec.operation);
            }
            _ => {}
        }
    }

    fn complete_read(&mut self, op: Operation) {
        use Operation::{Adc, And, Bit, Cmp, Cpx, Cpy, Eor, Lda, Ldx, Ldy, Ora, Sbc, Tst};
        let value = self.operand();
        let r = &mut self.state.registers;
        match op {
            Lda => {
                r.a = value;
                r.p = alu::nz(r.p, value);
            }
            Ldx => {
                r.x = value;
                r.p = alu::nz(r.p, value);
            }
            Ldy => {
                r.y = value;
                r.p = alu::nz(r.p, value);
            }
            Cmp => r.p = alu::compare(r.p, r.a, value),
            Cpx => r.p = alu::compare(r.p, r.x, value),
            Cpy => r.p = alu::compare(r.p, r.y, value),
            Bit => r.p = alu::bit_test(r.p, value, r.a & value == 0),
            Tst => r.p = alu::bit_test(r.p, value, self.state.operands[0] & value == 0),
            Adc | And | Eor | Ora | Sbc => {
                let redirected = op != Sbc && self.state.t_latch;
                let input = if redirected { self.state.t_data } else { r.a };
                let (result, p) = alu::accumulator(op, r.p, input, value);
                r.p = p;
                if !redirected {
                    r.a = result;
                }
            }
            _ => unreachable!("invalid data read operation"),
        }
    }

    fn complete_mapper(&mut self, op: Operation) {
        let mask = self.state.operands[0];
        let r = &mut self.state.registers;
        if mask == 0 {
            if op == Operation::Tma {
                r.a = self.state.mpr_latch;
            }
        } else if op == Operation::Tam {
            for (i, bank) in r.mpr.iter_mut().enumerate() {
                if mask & (1 << i) != 0 {
                    *bank = r.a;
                }
            }
            self.state.mpr_latch = r.a;
        } else {
            let mut selected = 0;
            for (i, &bank) in r.mpr.iter().enumerate() {
                if mask & (1 << i) != 0 {
                    selected |= bank;
                }
            }
            r.a = selected;
            self.state.mpr_latch = selected;
        }
    }

    pub(super) fn begin_block(&mut self) {
        let length = self.word(4);
        self.state.block = super::Block {
            source: self.word(0),
            destination: self.word(2),
            remaining: if length == 0 {
                65_536
            } else {
                u32::from(length)
            },
            odd: false,
        };
    }

    fn block_source(&self) -> u16 {
        let block = self.state.block;
        block.source.wrapping_add(u16::from(
            block.odd && self.decode().operation == Operation::Tai,
        ))
    }

    fn block_destination(&self) -> u16 {
        let block = self.state.block;
        block.destination.wrapping_add(u16::from(
            block.odd && self.decode().operation == Operation::Tia,
        ))
    }

    pub(super) fn advance_block(&mut self) {
        use Operation::{Tai, Tdd, Tia, Tii, Tin};
        let operation = self.decode().operation;
        let block = &mut self.state.block;
        if operation != Tai {
            let delta = if operation == Tdd { -1 } else { 1 };
            block.source = block.source.wrapping_add_signed(delta);
        }
        match operation {
            Tdd => block.destination = block.destination.wrapping_sub(1),
            Tai | Tii => block.destination = block.destination.wrapping_add(1),
            Tia | Tin => {}
            _ => unreachable!("invalid block operation"),
        }
        block.odd = !block.odd;
        block.remaining -= 1;
    }
}
