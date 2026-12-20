// SPDX-License-Identifier: MPL-2.0

use crate::cpu::{
    C, H, Halt, I, N, P, Reg,
    Reg::{A, Psw, Sp, X, Y},
    V, Z,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Index {
    None,
    X,
    Y,
}

#[derive(Clone, Copy)]
pub(crate) enum Offset {
    Zero,
    Operand,
    Next,
}

#[derive(Clone, Copy)]
pub(crate) enum Address {
    Idle,
    Pc,
    Immediate,
    Direct(Offset, Index),
    PostX,
    Absolute(Index, u8),
    Pointer(Index),
    Bit,
    Push,
    Pull,
    Vector(u16),
}

#[derive(Clone, Copy)]
pub(crate) enum Value {
    Register(Reg),
    Data,
    Source,
    PcLo,
    PcHi,
}

#[derive(Clone, Copy)]
pub(crate) enum Slot {
    Lo,
    Hi,
    PtrLo,
    PtrHi,
    Data,
    Source,
}

#[derive(Clone, Copy)]
pub(crate) enum Binary {
    Or,
    And,
    Xor,
    Compare,
    Adc,
    Sbc,
}

#[derive(Clone, Copy)]
pub(crate) enum Modify {
    Asl,
    Rol,
    Lsr,
    Ror,
    Dec,
    Inc,
    Swap,
    Set(u8, bool),
    DecrementNoFlags,
}

#[derive(Clone, Copy)]
pub(crate) enum Bit {
    Or(bool),
    And(bool),
    Xor,
    Load,
    Store,
    Toggle,
}

#[derive(Clone, Copy)]
pub(crate) enum WordOp {
    Add,
    Sub,
    Compare,
    Load,
}

#[derive(Clone, Copy)]
pub(crate) enum Condition {
    Always,
    Flag(u8, bool),
    Bit(u8, bool),
    NotEqual,
    Nonzero,
    DecrementY,
}

#[derive(Clone, Copy)]
pub(crate) enum Word {
    Absolute,
    Page,
    Read,
}

#[derive(Clone, Copy)]
pub(crate) enum Effect {
    None,
    Latch(Slot),
    Load(Reg),
    Pull(Reg),
    Transfer(Reg, Reg),
    Flags(u8, bool),
    ToggleCarry,
    Binary(Binary, Option<Reg>),
    Modify(Modify, Option<Reg>),
    TestSet(bool),
    Bit(Bit),
    Word(WordOp),
    WordStep { increment: bool, high: bool },
    Branch(Condition),
    Relative,
    JumpImmediate,
    JumpPointer(Word),
    Break,
    Div,
    Mul,
    Decimal(bool),
    Halt(Halt),
}

#[derive(Clone, Copy)]
pub(crate) struct Row {
    pub(crate) address: Address,
    pub(crate) write: Option<Value>,
    pub(crate) effect: Effect,
}

#[derive(Clone, Copy)]
pub(crate) struct Program {
    // DIV has the longest fixed sequence: fetch plus eleven rows.
    pub(crate) rows: [Row; 11],
    pub(crate) len: usize,
}

use Address::{Absolute, Direct, Idle, Immediate, Pc, Pointer, PostX, Pull, Push, Vector};
use Effect::{Latch, Load, Transfer};
use Index::None as Unindexed;
use Offset::{Next, Operand, Zero};
use Slot::{Hi, Lo, PtrHi, PtrLo};
use Value::Register;

const DP: Address = Direct(Operand, Unindexed);
const DP_NEXT: Address = Direct(Next, Unindexed);
const DP_X: Address = Direct(Zero, Index::X);
const DP_Y: Address = Direct(Zero, Index::Y);
const ABS: Address = Absolute(Unindexed, 0);

impl Program {
    const EMPTY: Self = Self {
        rows: [Row {
            address: Idle,
            write: None,
            effect: Effect::None,
        }; 11],
        len: 0,
    };

    const fn row(mut self, address: Address, write: Option<Value>, effect: Effect) -> Self {
        self.rows[self.len] = Row {
            address,
            write,
            effect,
        };
        self.len += 1;
        self
    }

    const fn read(self, address: Address, effect: Effect) -> Self {
        self.row(address, None, effect)
    }

    const fn dummy(self, address: Address) -> Self {
        self.read(address, Effect::None)
    }

    const fn write(self, address: Address, value: Value) -> Self {
        self.row(address, Some(value), Effect::None)
    }

    const fn idle(self, effect: Effect) -> Self {
        self.row(Idle, None, effect)
    }

    const fn wait(mut self, count: u8) -> Self {
        let mut i = 0;
        while i < count {
            self = self.idle(Effect::None);
            i += 1;
        }
        self
    }

    const fn immediate(self, effect: Effect) -> Self {
        self.read(Immediate, effect)
    }

    const fn absolute(self) -> Self {
        self.immediate(Latch(Lo)).immediate(Latch(Hi))
    }

    const fn push_pc(self) -> Self {
        self.write(Push, Value::PcHi).write(Push, Value::PcLo)
    }

    const fn relative(self, condition: Condition) -> Self {
        self.immediate(Effect::Branch(condition))
            .wait(1)
            .idle(Effect::Relative)
    }
}

const START: Program = Program::EMPTY;
const IMPLIED: Program = START.dummy(Pc);

#[derive(Clone, Copy)]
enum Mode {
    Immediate,
    Direct(Index),
    Absolute(Index),
    IndirectX,
    IndexedIndirect,
    IndirectIndexed,
}

impl Mode {
    // Emit operand/pointer cycles and return the final effective address.
    const fn prepare(self, program: Program, store: bool) -> (Program, Address) {
        match self {
            Self::Immediate => (program, Immediate),
            Self::Direct(index) => (
                program.immediate(Latch(Lo)).wait(indexed(index)),
                Direct(Operand, index),
            ),
            Self::Absolute(index) => (program.absolute().wait(indexed(index)), Absolute(index, 0)),
            Self::IndirectX => (program.dummy(Pc), DP_X),
            Self::IndexedIndirect => (
                program
                    .immediate(Latch(Lo))
                    .wait(1)
                    .read(Direct(Operand, Index::X), Latch(PtrLo))
                    .read(Direct(Next, Index::X), Latch(PtrHi)),
                Pointer(Unindexed),
            ),
            Self::IndirectIndexed => (
                // U-1553: the read form and the store form place the idle
                // on opposite sides of the pointer fetch.
                program
                    .immediate(Latch(Lo))
                    .wait(if store { 0 } else { 1 })
                    .read(DP, Latch(PtrLo))
                    .read(DP_NEXT, Latch(PtrHi))
                    .wait(if store { 1 } else { 0 }),
                Pointer(Index::Y),
            ),
        }
    }

    const fn read(self, effect: Effect) -> Program {
        let (program, address) = self.prepare(START, false);
        program.read(address, effect)
    }

    const fn store(self, reg: Reg) -> Program {
        let (program, address) = self.prepare(START, true);
        program.dummy(address).write(address, Register(reg))
    }

    const fn modify(self, modify: Modify) -> Program {
        let (program, address) = self.prepare(START, false);
        program
            .read(address, Effect::Modify(modify, None))
            .write(address, Value::Data)
    }
}

const fn indexed(index: Index) -> u8 {
    match index {
        Unindexed => 0,
        Index::X | Index::Y => 1,
    }
}

const DP_MODE: Mode = Mode::Direct(Unindexed);
const ABS_MODE: Mode = Mode::Absolute(Unindexed);
const DP_X_MODE: Mode = Mode::Direct(Index::X);
const DP_Y_MODE: Mode = Mode::Direct(Index::Y);

const fn accumulator_mode(opcode: u8) -> Mode {
    match opcode & 0x1f {
        0x04 => DP_MODE,
        0x05 => ABS_MODE,
        0x06 => Mode::IndirectX,
        0x07 => Mode::IndexedIndirect,
        0x08 => Mode::Immediate,
        0x14 => DP_X_MODE,
        0x15 => Mode::Absolute(Index::X),
        0x16 => Mode::Absolute(Index::Y),
        0x17 => Mode::IndirectIndexed,
        _ => panic!("invalid accumulator mode"),
    }
}

const fn binary_instruction(opcode: u8, op: Binary) -> Program {
    let source = Latch(Slot::Source);
    let effect = Effect::Binary(op, None);
    let (program, destination) = match opcode & 0x1f {
        0x09 => (
            START
                .immediate(Latch(Lo))
                .read(DP, source)
                .immediate(Latch(Lo)),
            DP,
        ),
        0x18 => (START.immediate(source).immediate(Latch(Lo)), DP),
        0x19 => (IMPLIED.read(DP_Y, source), DP_X),
        _ => return accumulator_mode(opcode).read(Effect::Binary(op, Some(A))),
    };
    let program = program.read(destination, effect);
    if matches!(op, Binary::Compare) {
        // Use the §1.2 bus sequence: the direct-to-direct form has an
        // internal cycle after the destination read, for six cycles total.
        program.wait(1)
    } else {
        program.write(destination, Value::Data)
    }
}

const fn bit_instruction(opcode: u8) -> Program {
    let op = match opcode >> 5 {
        0 => Bit::Or(false),
        1 => Bit::Or(true),
        2 => Bit::And(false),
        3 => Bit::And(true),
        4 => Bit::Xor,
        5 => Bit::Load,
        6 => Bit::Store,
        _ => Bit::Toggle,
    };
    let program = START.absolute().read(Address::Bit, Effect::Bit(op));
    match op {
        Bit::Or(_) | Bit::Xor => program.wait(1),
        Bit::Store => program.wait(1).write(Address::Bit, Value::Data),
        Bit::Toggle => program.write(Address::Bit, Value::Data),
        Bit::And(_) | Bit::Load => program,
    }
}

const fn word_read(op: WordOp) -> Program {
    START
        .immediate(Latch(Lo))
        .read(DP, Latch(Slot::Data))
        .wait(if matches!(op, WordOp::Compare) { 0 } else { 1 })
        .read(DP_NEXT, Effect::Word(op))
}

const fn word_step(increment: bool) -> Program {
    START
        .immediate(Latch(Lo))
        .read(
            DP,
            Effect::WordStep {
                increment,
                high: false,
            },
        )
        .write(DP, Value::Data)
        .read(
            DP_NEXT,
            Effect::WordStep {
                increment,
                high: true,
            },
        )
        .write(DP_NEXT, Value::Data)
}

const fn compare_branch(mode: Mode) -> Program {
    let (program, address) = mode.prepare(START, false);
    program
        .read(address, Latch(Slot::Data))
        .wait(1)
        .relative(Condition::NotEqual)
}

const fn test_modify(set: bool) -> Program {
    START
        .absolute()
        .read(ABS, Effect::TestSet(set))
        .dummy(ABS)
        .write(ABS, Value::Data)
}

const fn pull_pc(program: Program) -> Program {
    program
        .read(Pull, Latch(PtrLo))
        .read(Pull, Effect::JumpPointer(Word::Read))
}

const fn implied(effect: Effect) -> Program {
    START.read(Pc, effect)
}

const fn decode(opcode: u8) -> Program {
    let low = opcode & 0x0f;
    if low == 1 {
        let vector = 0xffde - 2 * u16::from_le_bytes([opcode >> 4, 0]);
        return IMPLIED
            .wait(1)
            .push_pc()
            .wait(1)
            .read(Vector(vector), Latch(PtrLo))
            .read(Vector(vector + 1), Effect::JumpPointer(Word::Read));
    }
    if low == 2 || low == 3 {
        let bit = 1 << (opcode >> 5);
        let set = opcode & 0x10 == 0;
        return if low == 2 {
            DP_MODE.modify(Modify::Set(bit, set))
        } else {
            START
                .immediate(Latch(Lo))
                .read(DP, Latch(Slot::Data))
                .wait(1)
                .relative(Condition::Bit(bit, set))
        };
    }
    if opcode < 0xc0 && matches!(low, 4..=9) {
        let binary = match opcode >> 5 {
            0 => Binary::Or,
            1 => Binary::And,
            2 => Binary::Xor,
            3 => Binary::Compare,
            4 => Binary::Adc,
            _ => Binary::Sbc,
        };
        return binary_instruction(opcode, binary);
    }
    if opcode < 0xc0 && matches!(low, 0x0b | 0x0c) {
        let modify = match opcode >> 5 {
            0 => Modify::Asl,
            1 => Modify::Rol,
            2 => Modify::Lsr,
            3 => Modify::Ror,
            4 => Modify::Dec,
            _ => Modify::Inc,
        };
        return match opcode & 0x1f {
            0x0b => DP_MODE.modify(modify),
            0x0c => ABS_MODE.modify(modify),
            0x1b => DP_X_MODE.modify(modify),
            _ => implied(Effect::Modify(modify, Some(A))),
        };
    }

    if opcode & 0x1f == 0x0a {
        return bit_instruction(opcode);
    }
    decode_individual(opcode)
}

// Keep the irregular opcodes in matrix order for comparison with §1.1.
#[allow(clippy::too_many_lines)]
const fn decode_individual(opcode: u8) -> Program {
    match opcode {
        0x00 => IMPLIED,
        0x0d => IMPLIED.write(Push, Register(Psw)).wait(1),
        0x0e => test_modify(true),
        // U-1553: the corpus records the cycle-2 dummy read.
        0x0f => IMPLIED
            .push_pc()
            .write(Push, Register(Psw))
            .wait(1)
            .read(Vector(0xffde), Latch(PtrLo))
            .read(Vector(0xffdf), Effect::Break),
        0x10 => START.relative(Condition::Flag(N, false)),
        0x1a => word_step(false),
        0x1d => implied(Effect::Modify(Modify::Dec, Some(X))),
        0x1e => ABS_MODE.read(Effect::Binary(Binary::Compare, Some(X))),
        0x1f => START
            .absolute()
            .wait(1)
            .read(Absolute(Index::X, 0), Latch(PtrLo))
            .read(Absolute(Index::X, 1), Effect::JumpPointer(Word::Read)),
        0x20 => implied(Effect::Flags(P, false)),
        0x2d => IMPLIED.write(Push, Register(A)).wait(1),
        0x2e => compare_branch(DP_MODE),
        0x2f => START.relative(Condition::Always),
        0x30 => START.relative(Condition::Flag(N, true)),
        0x3a => word_step(true),
        0x3d => implied(Effect::Modify(Modify::Inc, Some(X))),
        0x3e => DP_MODE.read(Effect::Binary(Binary::Compare, Some(X))),
        0x3f => START
            .absolute()
            .wait(1)
            .push_pc()
            .wait(1)
            .idle(Effect::JumpPointer(Word::Absolute)),
        0x40 => implied(Effect::Flags(P, true)),
        0x4d => IMPLIED.write(Push, Register(X)).wait(1),
        0x4e => test_modify(false),
        0x4f => START
            .immediate(Latch(Lo))
            .wait(1)
            .push_pc()
            .idle(Effect::JumpPointer(Word::Page)),
        0x50 => START.relative(Condition::Flag(V, false)),
        0x5a => word_read(WordOp::Compare),
        0x5d => implied(Transfer(A, X)),
        0x5e => ABS_MODE.read(Effect::Binary(Binary::Compare, Some(Y))),
        0x5f => START.immediate(Latch(Lo)).immediate(Effect::JumpImmediate),
        0x60 => implied(Effect::Flags(C, false)),
        0x6d => IMPLIED.write(Push, Register(Y)).wait(1),
        0x6e => START
            .immediate(Latch(Lo))
            .read(DP, Effect::Modify(Modify::DecrementNoFlags, None))
            .write(DP, Value::Data)
            .relative(Condition::Nonzero),
        0x6f => pull_pc(IMPLIED.wait(1)),
        0x70 => START.relative(Condition::Flag(V, true)),
        0x7a => word_read(WordOp::Add),
        0x7d => implied(Transfer(X, A)),
        0x7e => DP_MODE.read(Effect::Binary(Binary::Compare, Some(Y))),
        0x7f => pull_pc(IMPLIED.wait(1).read(Pull, Effect::Pull(Psw))),
        0x80 => implied(Effect::Flags(C, true)),
        0x8d => START.immediate(Load(Y)),
        0x8e => IMPLIED.wait(1).read(Pull, Effect::Pull(Psw)),
        0x8f => START
            .immediate(Latch(Slot::Source))
            .immediate(Latch(Lo))
            .dummy(DP)
            .write(DP, Value::Source),
        0x90 => START.relative(Condition::Flag(C, false)),
        0x9a => word_read(WordOp::Sub),
        0x9d => implied(Transfer(Sp, X)),
        0x9e => IMPLIED.wait(9).idle(Effect::Div),
        0x9f => IMPLIED.wait(2).idle(Effect::Modify(Modify::Swap, Some(A))),
        0xa0 => IMPLIED.idle(Effect::Flags(I, true)),
        0xad => START.immediate(Effect::Binary(Binary::Compare, Some(Y))),
        0xae => IMPLIED.wait(1).read(Pull, Effect::Pull(A)),
        0xaf => IMPLIED.wait(1).write(PostX, Register(A)),
        0xb0 => START.relative(Condition::Flag(C, true)),
        0xba => word_read(WordOp::Load),
        0xbd => implied(Transfer(X, Sp)),
        0xbe => IMPLIED.idle(Effect::Decimal(false)),
        0xbf => IMPLIED.read(PostX, Load(A)).wait(1),
        0xc0 => IMPLIED.idle(Effect::Flags(I, false)),
        0xc4..=0xc7 | 0xd4..=0xd7 => accumulator_mode(opcode).store(A),
        0xc8 => START.immediate(Effect::Binary(Binary::Compare, Some(X))),
        0xc9 => ABS_MODE.store(X),
        0xcb => DP_MODE.store(Y),
        0xcc => ABS_MODE.store(Y),
        0xcd => START.immediate(Load(X)),
        0xce => IMPLIED.wait(1).read(Pull, Effect::Pull(X)),
        0xcf => IMPLIED.wait(6).idle(Effect::Mul),
        0xd0 => START.relative(Condition::Flag(Z, false)),
        0xd8 => DP_MODE.store(X),
        0xd9 => DP_Y_MODE.store(X),
        0xda => START
            .immediate(Latch(Lo))
            .dummy(DP)
            .write(DP, Register(A))
            .write(DP_NEXT, Register(Y)),
        0xdb => DP_X_MODE.store(Y),
        0xdc => implied(Effect::Modify(Modify::Dec, Some(Y))),
        0xdd => implied(Transfer(Y, A)),
        0xde => compare_branch(DP_X_MODE),
        0xdf => IMPLIED.idle(Effect::Decimal(true)),
        0xe0 => implied(Effect::Flags(V | H, false)),
        0xe4..=0xe8 | 0xf4..=0xf7 => accumulator_mode(opcode).read(Load(A)),
        0xe9 => ABS_MODE.read(Load(X)),
        0xeb => DP_MODE.read(Load(Y)),
        0xec => ABS_MODE.read(Load(Y)),
        0xed => IMPLIED.idle(Effect::ToggleCarry),
        0xee => IMPLIED.wait(1).read(Pull, Effect::Pull(Y)),
        0xef => IMPLIED.idle(Effect::Halt(Halt::Sleep)),
        0xf0 => START.relative(Condition::Flag(Z, true)),
        0xf8 => DP_MODE.read(Load(X)),
        0xf9 => DP_Y_MODE.read(Load(X)),
        0xfa => START
            .immediate(Latch(Lo))
            .read(DP, Latch(Slot::Source))
            .immediate(Latch(Lo))
            .write(DP, Value::Source),
        0xfb => DP_X_MODE.read(Load(Y)),
        0xfc => implied(Effect::Modify(Modify::Inc, Some(Y))),
        0xfd => implied(Transfer(A, Y)),
        0xfe => IMPLIED.wait(1).relative(Condition::DecrementY),
        0xff => IMPLIED.idle(Effect::Halt(Halt::Stop)),
        _ => panic!("missing SPC700 opcode"),
    }
}

pub(crate) static PROGRAMS: [Program; 256] = {
    let mut programs = [Program::EMPTY; 256];
    let mut opcode = 0_usize;
    while opcode < programs.len() {
        programs[opcode] = decode(opcode.to_le_bytes()[0]);
        opcode += 1;
    }
    programs
};
