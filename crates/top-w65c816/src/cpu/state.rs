// SPDX-License-Identifier: MPL-2.0
//! Canonical in-flight CPU state shared by cycle hosts.

use super::{ADDRESS_MASK, Cpu, Effect, Interrupt, Stage, Transfer};
use crate::{
    CycleKind, CycleProposal, Dormant, InterruptLines, Registers,
    decode::{Mode, OPCODES, Op},
};
use top_state::{Get, Pod, Put, StateError, pod_enum, pod_struct};

pod_enum!(Mode: u8 {
    Imp = 0, Acc = 1, Imm = 2, Dir = 3, DirX = 4, DirY = 5, Ind = 6, IndX = 7,
    IndY = 8, LongInd = 9, LongIndY = 10, Abs = 11, AbsX = 12, AbsY = 13, Long = 14,
    LongX = 15, Stack = 16, StackY = 17, Rel = 18, RelLong = 19, AbsInd = 20,
    AbsIndLong = 21, AbsIndX = 22, Move = 23, Byte = 24, Word = 25,
});
pod_enum!(Op: u8 {
    Adc = 0, And = 1, Asl = 2, Bcc = 3, Bcs = 4, Beq = 5, Bit = 6, Bmi = 7,
    Bne = 8, Bpl = 9, Bra = 10, Brk = 11, Brl = 12, Bvc = 13, Bvs = 14, Clc = 15,
    Cld = 16, Cli = 17, Clv = 18, Cmp = 19, Cop = 20, Cpx = 21, Cpy = 22, Dec = 23,
    Dex = 24, Dey = 25, Eor = 26, Inc = 27, Inx = 28, Iny = 29, Jml = 30, Jmp = 31,
    Jsl = 32, Jsr = 33, Lda = 34, Ldx = 35, Ldy = 36, Lsr = 37, Mvn = 38, Mvp = 39,
    Nop = 40, Ora = 41, Pea = 42, Pei = 43, Per = 44, Pha = 45, Phb = 46, Phd = 47,
    Phk = 48, Php = 49, Phx = 50, Phy = 51, Pla = 52, Plb = 53, Pld = 54, Plp = 55,
    Plx = 56, Ply = 57, Rep = 58, Rol = 59, Ror = 60, Rti = 61, Rtl = 62, Rts = 63,
    Sbc = 64, Sec = 65, Sed = 66, Sei = 67, Sep = 68, Sta = 69, Stp = 70, Stx = 71,
    Sty = 72, Stz = 73, Tax = 74, Tay = 75, Tcd = 76, Tcs = 77, Tdc = 78, Trb = 79,
    Tsb = 80, Tsc = 81, Tsx = 82, Txa = 83, Txs = 84, Txy = 85, Tya = 86, Tyx = 87,
    Wai = 88, Wdm = 89, Xba = 90, Xce = 91,
});
pod_enum!(Interrupt: u8 { Abort = 0, Nmi = 1, Irq = 2, Reset = 3, Brk = 4, Cop = 5 });
pod_enum!(Stage: u8 {
    Boundary = 0, Opcode = 1, Operands = 2, Pointer = 3, Data = 4, Modify = 5,
    RmwFinish = 6, Implied = 7, Status = 8, Target = 9, Pull = 10, JslBank = 11,
    JslPush = 12, JsrHigh = 13, MoveWrite = 14, MoveFinish = 15, Frame = 16,
    Vector = 17, Dormant = 18, Wake = 19, Retire = 20,
});
pod_enum!(CycleKind: u8 {
    ValidProgramFetch = 0, ValidProgramRead = 1, ValidDataRead = 2, ValidDataWrite = 3,
    VectorPull = 4, DummyRead = 5, DummyWrite = 6, Internal = 7,
});
pod_enum!(Dormant: u8 { Running = 0, WaitingForInterrupt = 1, Stopped = 2 });

pod_struct!(Registers {
    1 => a: u16, 2 => x: u16, 3 => y: u16, 4 => s: u16, 5 => d: u16,
    6 => pc: u16, 7 => k: u8, 8 => dbr: u8, 9 => p: u8, 10 => e: bool,
});
pod_struct!(InterruptLines {
    1 => nmi: bool, 2 => irq: bool, 3 => irq_lock: bool, 4 => abort: bool, 5 => reset: bool,
});
pod_struct!(CycleProposal {
    1 => kind: CycleKind, 2 => addr: u32, 3 => data: u8, 4 => vda: bool, 5 => vpa: bool,
    6 => mlb: bool, 7 => emulation: bool, 8 => m_flag: bool, 9 => x_flag: bool,
});
pod_struct!(Transfer {
    1 => kind: CycleKind, 2 => addr: u32, 3 => data: u8, 4 => lock: bool,
    5 => program_dummy: bool, 6 => effect: Effect,
});
pod_struct!(Cpu {
    1 => regs: Registers, 2 => checkpoint: Registers, 3 => op: Op, 4 => mode: Mode,
    5 => bytes: [u8; 4], 6 => addr: u32, 7 => high_addr: u32, 8 => target: u16,
    9 => stage: Stage, 10 => interrupt: Option<Interrupt>, 11 => queue: [Transfer; 8],
    12 => head: u8, 13 => len: u8, 14 => proposal: Option<CycleProposal>,
    15 => last_address: u32, 16 => lines: InterruptLines, 17 => nmi_edges: u64,
    18 => nmi_accepted: u64, 19 => abort_pending: bool, 20 => reset_pending: bool,
    21 => accepted: Option<Interrupt>, 22 => dormant: Dormant,
});

impl Pod for Effect {
    const WIRE: u8 = <[u8; 4]>::WIRE;
    const WIRE_LEN: usize = 4;

    fn put<W: Put>(&self, writer: &mut W) {
        let wire = match *self {
            Self::None => [0, 0, 0, 0],
            Self::Program(slot) => [1, slot.to_le_bytes()[0], 0, 0],
            Self::Read(slot) => [2, slot.to_le_bytes()[0], 0, 0],
            Self::Stack { next, read } => {
                let [lo, hi] = next.to_le_bytes();
                [3, lo, hi, read.map_or(0, |slot| slot.to_le_bytes()[0] + 1)]
            }
            Self::StatusPull(next) => {
                let [lo, hi] = next.to_le_bytes();
                [4, lo, hi, 0]
            }
        };
        wire.put(writer);
    }

    fn get<R: Get>(&mut self, reader: &mut R) -> Result<(), StateError> {
        *self = match reader.get()? {
            [0, 0, 0, 0] => Self::None,
            [1, slot @ 0..=3, 0, 0] => Self::Program(usize::from(slot)),
            [2, slot @ 0..=3, 0, 0] => Self::Read(usize::from(slot)),
            [3, lo, hi, read @ 0..=4] => Self::Stack {
                next: u16::from_le_bytes([lo, hi]),
                read: read.checked_sub(1).map(usize::from),
            },
            [4, lo, hi, 0] => Self::StatusPull(u16::from_le_bytes([lo, hi])),
            _ => return Err(StateError::InvalidScalar),
        };
        Ok(())
    }

    fn describe<W: Put>(writer: &mut W) {
        writer.put(b"w65c816.transfer-effect.v1");
        <[u8; 4]>::describe(writer);
    }
}

impl Cpu {
    /// Validates queue bounds and the board's in-flight pin receipt.
    #[must_use]
    pub fn valid_continuation(&self, pending: Option<CycleProposal>) -> bool {
        let mut regs = self.regs;
        regs.normalize();
        let mut checkpoint = self.checkpoint;
        checkpoint.normalize();
        let stage = self.stage;
        let idle = stage == Stage::Boundary;
        let frame = matches!(stage, Stage::Frame | Stage::Vector);
        let queue_shape = if idle {
            self.head == 0 && self.len == 0 && pending.is_none()
        } else {
            self.head < self.len
        };
        (!idle || regs == self.regs)
            && checkpoint == self.checkpoint
            && usize::from(self.len) <= self.queue.len()
            && queue_shape
            && (frame == self.interrupt.is_some())
            && self.valid_stage()
            && self
                .queue
                .iter()
                .all(|transfer| transfer.addr <= ADDRESS_MASK)
            && self.last_address <= ADDRESS_MASK
            && self.addr <= ADDRESS_MASK
            && self.high_addr <= ADDRESS_MASK
            && pending == self.proposal
            && pending.is_none_or(|proposal| {
                let transfer = if stage == Stage::Implied && self.sample_interrupt().is_some() {
                    Self::dummy_program(self.program_address())
                } else {
                    self.queue[usize::from(self.head)]
                };
                transfer.proposal(self.proposal_regs(), self.last_address) == proposal
            })
    }

    fn valid_stage(&self) -> bool {
        use Op::{
            Adc, And, Asl, Bit, Clc, Cld, Cli, Clv, Cmp, Cpx, Cpy, Dec, Dex, Dey, Eor, Inc, Inx,
            Iny, Jsl, Jsr, Lda, Ldx, Ldy, Lsr, Mvn, Mvp, Nop, Ora, Pla, Plb, Pld, Plp, Plx, Ply,
            Rep, Rol, Ror, Rti, Rtl, Rts, Sbc, Sec, Sed, Sei, Sep, Stp, Tax, Tay, Tcd, Tcs, Tdc,
            Tsc, Tsx, Txa, Txs, Txy, Tya, Tyx, Wai, Xba, Xce,
        };
        match self.stage {
            Stage::Implied => match self.mode {
                Mode::Acc => matches!(self.op, Asl | Lsr | Rol | Ror | Inc | Dec),
                Mode::Imp => matches!(
                    self.op,
                    Clc | Cld
                        | Cli
                        | Clv
                        | Sec
                        | Sed
                        | Sei
                        | Txa
                        | Tya
                        | Tax
                        | Tyx
                        | Tsx
                        | Dex
                        | Inx
                        | Tay
                        | Txy
                        | Dey
                        | Iny
                        | Tcd
                        | Tdc
                        | Tsc
                        | Tcs
                        | Txs
                        | Xce
                        | Nop
                ),
                _ => false,
            },
            Stage::Status => matches!(self.op, Rep | Sep | Xba),
            Stage::Pull => matches!(self.op, Pla | Plp | Plx | Ply | Plb | Pld | Rti | Rtl | Rts),
            Stage::Data => {
                self.op.modify()
                    || matches!(
                        self.op,
                        Adc | And | Bit | Cmp | Cpx | Cpy | Eor | Lda | Ldx | Ldy | Ora | Sbc
                    )
            }
            Stage::Modify | Stage::RmwFinish => self.op.modify(),
            Stage::Operands => OPCODES.contains(&(self.op, self.mode)),
            Stage::JslBank | Stage::JslPush => self.op == Jsl,
            Stage::JsrHigh => self.op == Jsr && self.mode == Mode::AbsIndX,
            Stage::MoveWrite | Stage::MoveFinish => matches!(self.op, Mvn | Mvp),
            Stage::Dormant => matches!(self.op, Wai | Stp),
            _ => true,
        }
    }
}
