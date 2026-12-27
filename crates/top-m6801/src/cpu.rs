// SPDX-License-Identifier: MPL-2.0
//! One continuation per E cycle. Read-only inspection of the continuation
//! gives address and direction before either side commits a transfer.

use crate::Variant;
use crate::alu::{I, Registers};

/// Observable execution state, separate from the oscillator phase.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Execution {
    Fetch,
    Instruction(u8),
    Vector(u16),
    Waiting,
    AddressTest,
    Unassigned(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Frame {
    A,
    B,
    X,
    Pc,
    All,
}

impl Frame {
    // The full push frame in bus order is PCL PCH XL XH A B CCR.
    fn limits(self) -> (u8, u8) {
        match self {
            Self::A => (4, 4),
            Self::B => (5, 5),
            Self::X => (2, 3),
            Self::Pc => (0, 1),
            Self::All => (0, 6),
        }
    }

    fn push(self) -> Step {
        Step::Push(self, self.limits().0)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Step {
    Fetch,
    Inherent,
    Delay(u8),
    StackRead,
    Offset,
    Relative,
    Direct,
    Extended,
    AddressLow,
    Calculate,
    Target,
    Read,
    High,
    Low,
    Arithmetic,
    Store,
    StoreHigh,
    StoreLow,
    ModifyRead,
    Modify,
    WriteBack,
    Probe(Frame),
    Push(Frame, u8),
    Pull(Frame, u8),
    Interrupt(u8),
    Dispatch,
    VectorHigh,
    VectorLow,
    Wait,
    Sweep,
    Stopped,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, top_state::Pod)]
#[repr(u8)]
enum Nmi {
    Disarmed = 0,
    Held = 1,
    Armed = 2,
    Pending = 3,
}

mod state;
pub(crate) use state::Continuation;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Core {
    pub regs: Registers,
    step: Step,
    op: u8,
    address: u16,
    operand: u16,
    vector: u16,
    nmi: Nmi,
}

impl Core {
    pub fn reset(part: Variant) -> Self {
        Self {
            regs: Registers {
                a: 0,
                b: 0,
                x: 0,
                sp: 0,
                pc: 0,
                cc: 0xc0 | I,
            },
            step: Step::VectorHigh,
            op: 0,
            address: 0,
            operand: 0,
            vector: 0xfffe,
            nmi: if part == Variant::Mc6801U4 {
                Nmi::Disarmed
            } else {
                Nmi::Armed
            },
        }
    }

    pub fn nmi_edge(&mut self) {
        self.nmi = match self.nmi {
            Nmi::Disarmed | Nmi::Held => Nmi::Held,
            _ => Nmi::Pending,
        };
    }

    fn arm_nmi(&mut self) {
        self.nmi = match self.nmi {
            Nmi::Held | Nmi::Pending => Nmi::Pending,
            _ => Nmi::Armed,
        };
    }

    pub fn execution(&self) -> Execution {
        match self.step {
            Step::Fetch => Execution::Fetch,
            Step::Sweep => Execution::AddressTest,
            Step::Stopped => Execution::Unassigned(self.op),
            Step::Wait => Execution::Waiting,
            _ if self.vector != 0 => Execution::Vector(self.vector),
            _ => Execution::Instruction(self.op),
        }
    }

    fn frame_byte(&self, index: u8) -> u8 {
        let r = self.regs;
        let [pl, ph] = r.pc.to_le_bytes();
        let [xl, xh] = r.x.to_le_bytes();
        [pl, ph, xl, xh, r.a, r.b, r.cc][usize::from(index)]
    }

    fn pull(&mut self, index: u8, data: u8) {
        let r = &mut self.regs;
        r.sp = r.sp.wrapping_add(1);
        match index {
            6 => r.cc = data | 0xc0,
            5 => r.b = data,
            4 => r.a = data,
            3 | 1 => self.operand = u16::from(data) << 8,
            2 => r.x = self.operand | u16::from(data),
            0 => r.pc = self.operand | u16::from(data),
            _ => unreachable!(),
        }
    }

    pub fn bus(&self) -> (u16, Option<u8>) {
        let r = self.regs;
        let addr = self.address;
        match self.step {
            Step::Inherent
            | Step::Fetch
            | Step::Offset
            | Step::Direct
            | Step::Relative
            | Step::Extended
            | Step::AddressLow
            | Step::Interrupt(_)
            | Step::Sweep => (r.pc, None),
            Step::Probe(_) | Step::StackRead | Step::Dispatch | Step::Wait => (r.sp, None),
            Step::Push(_, index) => (r.sp, Some(self.frame_byte(index))),
            Step::Pull(_, _) => (r.sp.wrapping_add(1), None),
            Step::VectorHigh => (self.vector, None),
            Step::VectorLow => (self.vector.wrapping_add(1), None),
            Step::Target | Step::Read | Step::High | Step::ModifyRead => (addr, None),
            Step::Low => (addr.wrapping_add(1), None),
            Step::Store => (addr, Some(r.accumulator(self.op))),
            Step::StoreHigh => (addr, Some(r.store_word(self.op).to_be_bytes()[0])),
            Step::StoreLow => (
                addr.wrapping_add(1),
                Some(r.store_word(self.op).to_be_bytes()[1]),
            ),
            Step::WriteBack => (addr, Some(self.operand.to_le_bytes()[0])),
            Step::Delay(_) | Step::Calculate | Step::Arithmetic | Step::Modify | Step::Stopped => {
                (0xffff, None)
            }
        }
    }

    fn advance_pc(&mut self) {
        self.regs.pc = self.regs.pc.wrapping_add(1);
    }

    fn decode(&mut self, op: u8) -> Step {
        self.op = op;
        self.advance_pc();
        match op {
            0x20..=0x2f | 0x8d => Step::Relative,
            0x4e | 0x5e => Step::Sweep,
            0x40..=0x7f if matches!(op & 15, 1 | 2 | 5 | 11) => Step::Stopped,
            0x01 | 0x04..=0x11 | 0x16 | 0x17 | 0x19 | 0x1b | 0x30..=0x5f => Step::Inherent,
            0x60..=0x6f | 0xa0..=0xaf | 0xe0..=0xef => Step::Offset,
            0x70..=0x7f | 0xb0..=0xbf | 0xf0..=0xff => Step::Extended,
            0x90..=0x9f | 0xd0..=0xdf => Step::Direct,
            0x80..=0x86 | 0x88..=0x8c | 0x8e | 0xc0..=0xc6 | 0xc8..=0xcc | 0xce => {
                self.address = self.regs.pc;
                self.addressed()
            }
            _ => Step::Stopped,
        }
    }

    fn addressed(&mut self) -> Step {
        if self.op < 0x80 {
            if self.op & 15 == 14 {
                self.regs.pc = self.address;
                return Step::Fetch;
            }
            return Step::ModifyRead;
        }
        match self.op & 0xcf {
            0x8d => Step::Target,
            0x87 | 0xc7 => Step::Store,
            0x8f | 0xcd | 0xcf => Step::StoreHigh,
            0x83 | 0x8c | 0x8e | 0xc3 | 0xcc | 0xce => Step::High,
            _ => Step::Read,
        }
    }

    fn inherent(&mut self) -> Step {
        match self.op {
            0x04 | 0x05 | 0x08 | 0x09 | 0x35 | 0x3a => Step::Delay(1),
            0x30 | 0x31 | 0x34 => Step::StackRead,
            0x32 => Step::Probe(Frame::A),
            0x33 => Step::Probe(Frame::B),
            0x36 => Frame::A.push(),
            0x37 => Frame::B.push(),
            0x38 => Step::Probe(Frame::X),
            0x39 => Step::Probe(Frame::Pc),
            0x3b => Step::Probe(Frame::All),
            0x3c => Frame::X.push(),
            0x3d => Step::Delay(8),
            0x3e => Frame::All.push(),
            0x3f => {
                self.vector = 0xfffa;
                Frame::All.push()
            }
            _ => {
                self.regs.inherent(self.op);
                Step::Fetch
            }
        }
    }

    fn push(&mut self, frame: Frame, index: u8) -> Step {
        self.regs.sp = self.regs.sp.wrapping_sub(1);
        if index < frame.limits().1 {
            return Step::Push(frame, index + 1);
        }
        match frame {
            Frame::Pc => {
                self.regs.pc = self.address;
                Step::Fetch
            }
            Frame::All if self.vector == 0 => Step::Wait,
            Frame::All => Step::Dispatch,
            _ => Step::Fetch,
        }
    }

    fn calculate(&mut self) -> Step {
        if (0x20..=0x2f).contains(&self.op) {
            if self.regs.branch(self.op) {
                self.regs.pc = self.address;
            }
            Step::Fetch
        } else {
            self.addressed()
        }
    }

    fn operand_cycle(&mut self, data: u8) -> Step {
        if self.op & 0xb0 == 0x80 && matches!(self.step, Step::Read | Step::High | Step::Low) {
            self.advance_pc();
        }
        match self.step {
            Step::Read => self.regs.byte(self.op, data),
            Step::High => {
                self.operand = u16::from(data) << 8;
                return Step::Low;
            }
            Step::Low => {
                self.operand |= u16::from(data);
                if matches!(self.op & 0xcf, 0x83 | 0x8c | 0xc3) {
                    return Step::Arithmetic;
                }
                self.regs.word(self.op, self.operand);
                if self.op & 0xcf == 0x8e {
                    self.arm_nmi();
                }
            }
            Step::Arithmetic => self.regs.word(self.op, self.operand),
            Step::Store => self.regs.nz8(self.regs.accumulator(self.op)),
            Step::StoreHigh => return Step::StoreLow,
            Step::StoreLow => self.regs.nz16(self.regs.store_word(self.op)),
            Step::ModifyRead => {
                self.operand = u16::from(data);
                return Step::Modify;
            }
            Step::Modify => {
                let value = self.regs.unary(self.op, self.operand.to_le_bytes()[0]);
                self.operand = u16::from(value);
                if self.op & 15 == 13 {
                    return Step::Delay(0);
                }
                return Step::WriteBack;
            }
            Step::WriteBack => {}
            _ => unreachable!(),
        }
        Step::Fetch
    }

    fn transfer(&mut self, data: u8) -> Step {
        match self.step {
            Step::Fetch => self.decode(data),
            Step::Inherent => self.inherent(),
            Step::Delay(0) => Step::Fetch,
            Step::Delay(1) | Step::StackRead => {
                self.regs.inherent(self.op);
                if self.op == 0x35 {
                    self.arm_nmi();
                }
                Step::Fetch
            }
            Step::Delay(left) => Step::Delay(left - 1),
            Step::Direct | Step::AddressLow => {
                self.advance_pc();
                let high = if self.step == Step::Direct {
                    0
                } else {
                    self.address
                };
                self.address = high | u16::from(data);
                self.addressed()
            }
            Step::Extended => {
                self.advance_pc();
                self.address = u16::from(data) << 8;
                Step::AddressLow
            }
            Step::Offset | Step::Relative => {
                self.advance_pc();
                self.address = if self.step == Step::Relative {
                    self.regs
                        .pc
                        .wrapping_add_signed(i16::from(i8::from_ne_bytes([data])))
                } else {
                    self.regs.x.wrapping_add(u16::from(data))
                };
                Step::Calculate
            }
            Step::Calculate => self.calculate(),
            Step::Target => Frame::Pc.push(),
            Step::Probe(frame) => Step::Pull(frame, frame.limits().1),
            Step::Push(frame, index) => self.push(frame, index),
            Step::Pull(frame, index) => {
                self.pull(index, data);
                if index == frame.limits().0 {
                    Step::Fetch
                } else {
                    Step::Pull(frame, index - 1)
                }
            }
            Step::Interrupt(1) => Frame::All.push(),
            Step::Interrupt(_) => Step::Interrupt(1),
            Step::Dispatch => {
                self.regs.cc |= I;
                Step::VectorHigh
            }
            Step::VectorHigh => {
                self.operand = u16::from(data) << 8;
                Step::VectorLow
            }
            Step::VectorLow => {
                self.regs.pc = self.operand | u16::from(data);
                self.vector = 0;
                Step::Fetch
            }
            Step::Sweep => {
                self.advance_pc();
                Step::Sweep
            }
            Step::Wait | Step::Stopped => self.step,
            _ => self.operand_cycle(data),
        }
    }

    pub fn complete(&mut self, data: u8, irq: Option<u16>) {
        // Figure 17 resolves priority after the frame is on the stack.
        // SWI has a fixed destination. A pending maskable entry can be
        // promoted without pushing a second frame.
        if self.step == Step::Dispatch && self.vector < 0xfffa {
            if self.nmi == Nmi::Pending {
                self.nmi = Nmi::Armed;
                self.vector = 0xfffc;
            } else if let Some(vector) = irq {
                self.vector = self.vector.max(vector);
            }
        }
        let old_mask = self.regs.cc & I != 0;
        let vectoring = self.step == Step::VectorLow;
        self.step = self.transfer(data);
        if !matches!(self.step, Step::Fetch | Step::Wait) {
            return;
        }
        let masked = match self.op {
            0x06 => true,
            0x0e => old_mask,
            _ => self.regs.cc & I != 0,
        };
        if self.nmi == Nmi::Pending {
            self.nmi = Nmi::Armed;
            self.vector = 0xfffc;
        } else if let Some(vector) = irq.filter(|_| !masked && !vectoring) {
            self.vector = vector;
        } else {
            return;
        }
        self.step = if self.step == Step::Wait {
            Step::Dispatch
        } else {
            Step::Interrupt(2)
        };
    }
}
