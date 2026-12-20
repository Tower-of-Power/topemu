// SPDX-License-Identifier: MPL-2.0
//! R-SM83 §1 forms. The initial fetch selects a base form. The CB fetch
//! selects a second form without passing through an instruction boundary.

#[derive(Clone, Copy)]
pub(crate) enum FetchAction {
    None,
    Move,
    Alu,
    IncDec,
    Rotate,
    Daa,
    Cpl,
    Scf,
    Ccf,
    JumpHl,
    Di,
    Ei,
    Lock,
}

#[derive(Clone, Copy)]
pub(crate) enum Address {
    Pair,
    Hl,
    Wz,
    WzNext,
    HighC,
}

#[derive(Clone, Copy)]
pub(crate) enum ReadAction {
    A,
    Reg,
    Alu,
    IncDec,
    Cb,
}

#[derive(Clone, Copy)]
pub(crate) enum Source {
    A,
    Reg,
    Byte,
    SpLow,
    SpHigh,
}

#[derive(Clone, Copy)]
pub(crate) enum WordAction {
    LoadPair,
    Address,
    Conditional,
}

#[derive(Clone, Copy)]
pub(crate) enum Immediate {
    Low,
    High(WordAction),
    Reg,
    Byte,
    Alu,
    Relative,
    HighPage,
}

#[derive(Clone, Copy)]
pub(crate) enum Idle {
    None,
    IncDecPair,
    AddHl,
    Relative,
    Jump,
    Return(bool),
    ReturnCheck,
    AddSp,
    LoadHlSp,
    LoadSpHl,
}

#[derive(Clone, Copy)]
pub(crate) enum Push {
    Pair,
    Call,
    Restart,
}

#[derive(Clone, Copy)]
pub(crate) enum Pop {
    Pair,
    Return,
}

#[derive(Clone, Copy)]
pub(crate) enum Step {
    Fetch,
    Immediate(Immediate),
    Read(Address, ReadAction),
    Write(Address, Source),
    Idle(Idle),
    PreparePush,
    PushHigh(Push),
    PushLow(Push),
    PopLow,
    PopHigh(Pop),
    CbFetch,
    Halt,
    Stop,
    DispatchFetch,
    DispatchPc,
    DispatchSp,
    DispatchHigh,
    DispatchLow,
}

#[derive(Clone, Copy)]
pub(crate) struct Form {
    pub fetch: FetchAction,
    pub tail: &'static [Step],
}

const fn on_fetch(fetch: FetchAction) -> Form {
    Form { fetch, tail: &[] }
}

const fn after_fetch(tail: &'static [Step]) -> Form {
    Form {
        fetch: FetchAction::None,
        tail,
    }
}

use self::{Address as Addr, FetchAction as Fetch, Idle as Internal, Immediate as Imm};

const RET: &[Step] = &[
    Step::PopLow,
    Step::PopHigh(Pop::Return),
    Step::Idle(Internal::Return(false)),
];
const RETI: &[Step] = &[
    Step::PopLow,
    Step::PopHigh(Pop::Return),
    Step::Idle(Internal::Return(true)),
];
const RET_CC: &[Step] = &[
    Step::Idle(Internal::ReturnCheck),
    Step::PopLow,
    Step::PopHigh(Pop::Return),
    Step::Idle(Internal::Return(false)),
];
const JP: &[Step] = &[
    Step::Immediate(Imm::Low),
    Step::Immediate(Imm::High(WordAction::Conditional)),
    Step::Idle(Internal::Jump),
];
const JR: &[Step] = &[
    Step::Immediate(Imm::Relative),
    Step::Idle(Internal::Relative),
];
const CALL: &[Step] = &[
    Step::Immediate(Imm::Low),
    Step::Immediate(Imm::High(WordAction::Conditional)),
    Step::PreparePush,
    Step::PushHigh(Push::Call),
    Step::PushLow(Push::Call),
];

pub(crate) const DISPATCH: [Step; 5] = [
    Step::DispatchFetch,
    Step::DispatchPc,
    Step::DispatchSp,
    Step::DispatchHigh,
    Step::DispatchLow,
];
pub(crate) const WAKE: [Step; 2] = [Step::Idle(Internal::None); 2];

const fn low(op: u8) -> Form {
    match op {
        0x00 => on_fetch(Fetch::None),
        0x08 => after_fetch(&[
            Step::Immediate(Imm::Low),
            Step::Immediate(Imm::High(WordAction::Address)),
            Step::Write(Addr::Wz, Source::SpLow),
            Step::Write(Addr::WzNext, Source::SpHigh),
        ]),
        0x10 => after_fetch(&[Step::Stop]),
        0x18 | 0x20 | 0x28 | 0x30 | 0x38 => after_fetch(JR),
        0x27 => on_fetch(Fetch::Daa),
        0x2f => on_fetch(Fetch::Cpl),
        0x37 => on_fetch(Fetch::Scf),
        0x3f => on_fetch(Fetch::Ccf),
        0x34 | 0x35 => after_fetch(&[
            Step::Read(Addr::Hl, ReadAction::IncDec),
            Step::Write(Addr::Hl, Source::Byte),
        ]),
        0x36 => after_fetch(&[
            Step::Immediate(Imm::Byte),
            Step::Write(Addr::Hl, Source::Byte),
        ]),
        _ => match op & 0x0f {
            0x01 => after_fetch(&[
                Step::Immediate(Imm::Low),
                Step::Immediate(Imm::High(WordAction::LoadPair)),
            ]),
            0x02 => after_fetch(&[Step::Write(Addr::Pair, Source::A)]),
            0x03 | 0x0b => after_fetch(&[Step::Idle(Internal::IncDecPair)]),
            0x04 | 0x05 | 0x0c | 0x0d => on_fetch(Fetch::IncDec),
            0x06 | 0x0e => after_fetch(&[Step::Immediate(Imm::Reg)]),
            0x07 | 0x0f => on_fetch(Fetch::Rotate),
            0x09 => after_fetch(&[Step::Idle(Internal::AddHl)]),
            0x0a => after_fetch(&[Step::Read(Addr::Pair, ReadAction::A)]),
            _ => panic!("missing low SM83 opcode"),
        },
    }
}

const fn high(op: u8) -> Form {
    match op {
        0xc0 | 0xc8 | 0xd0 | 0xd8 => after_fetch(RET_CC),
        0xc9 => after_fetch(RET),
        0xd9 => after_fetch(RETI),
        0xc1 | 0xd1 | 0xe1 | 0xf1 => after_fetch(&[Step::PopLow, Step::PopHigh(Pop::Pair)]),
        0xc5 | 0xd5 | 0xe5 | 0xf5 => after_fetch(&[
            Step::PreparePush,
            Step::PushHigh(Push::Pair),
            Step::PushLow(Push::Pair),
        ]),
        0xc2 | 0xc3 | 0xca | 0xd2 | 0xda => after_fetch(JP),
        0xc4 | 0xcc | 0xcd | 0xd4 | 0xdc => after_fetch(CALL),
        0xc6 | 0xce | 0xd6 | 0xde | 0xe6 | 0xee | 0xf6 | 0xfe => {
            after_fetch(&[Step::Immediate(Imm::Alu)])
        }
        0xc7 | 0xcf | 0xd7 | 0xdf | 0xe7 | 0xef | 0xf7 | 0xff => after_fetch(&[
            Step::PreparePush,
            Step::PushHigh(Push::Restart),
            Step::PushLow(Push::Restart),
        ]),
        0xcb => after_fetch(&[Step::CbFetch]),
        0xe0 => after_fetch(&[
            Step::Immediate(Imm::HighPage),
            Step::Write(Addr::Wz, Source::A),
        ]),
        0xf0 => after_fetch(&[
            Step::Immediate(Imm::HighPage),
            Step::Read(Addr::Wz, ReadAction::A),
        ]),
        0xe2 => after_fetch(&[Step::Write(Addr::HighC, Source::A)]),
        0xf2 => after_fetch(&[Step::Read(Addr::HighC, ReadAction::A)]),
        0xea => after_fetch(&[
            Step::Immediate(Imm::Low),
            Step::Immediate(Imm::High(WordAction::Address)),
            Step::Write(Addr::Wz, Source::A),
        ]),
        0xfa => after_fetch(&[
            Step::Immediate(Imm::Low),
            Step::Immediate(Imm::High(WordAction::Address)),
            Step::Read(Addr::Wz, ReadAction::A),
        ]),
        0xe8 => after_fetch(&[
            Step::Immediate(Imm::Byte),
            Step::Idle(Internal::None),
            Step::Idle(Internal::AddSp),
        ]),
        0xf8 => after_fetch(&[Step::Immediate(Imm::Byte), Step::Idle(Internal::LoadHlSp)]),
        0xf9 => after_fetch(&[Step::Idle(Internal::LoadSpHl)]),
        0xe9 => on_fetch(Fetch::JumpHl),
        0xf3 => on_fetch(Fetch::Di),
        0xfb => on_fetch(Fetch::Ei),
        0xd3 | 0xdb | 0xdd | 0xe3 | 0xe4 | 0xeb | 0xec | 0xed | 0xf4 | 0xfc | 0xfd => {
            on_fetch(Fetch::Lock)
        }
        _ => panic!("missing high SM83 opcode"),
    }
}

const fn base_form(op: u8) -> Form {
    match op {
        0x00..=0x3f => low(op),
        0x76 => after_fetch(&[Step::Halt]),
        0x40..=0x7f if op & 7 == 6 => after_fetch(&[Step::Read(Addr::Hl, ReadAction::Reg)]),
        0x70..=0x77 => after_fetch(&[Step::Write(Addr::Hl, Source::Reg)]),
        0x40..=0x7f => on_fetch(Fetch::Move),
        0x80..=0xbf if op & 7 == 6 => after_fetch(&[Step::Read(Addr::Hl, ReadAction::Alu)]),
        0x80..=0xbf => on_fetch(Fetch::Alu),
        0xc0..=0xff => high(op),
    }
}

const fn cb_tail(op: u8) -> &'static [Step] {
    if op & 7 != 6 {
        &[]
    } else if op & 0xc0 == 0x40 {
        &[Step::Read(Addr::Hl, ReadAction::Cb)]
    } else {
        &[
            Step::Read(Addr::Hl, ReadAction::Cb),
            Step::Write(Addr::Hl, Source::Byte),
        ]
    }
}

pub(crate) static BASE: [Form; 256] = {
    let mut table = [on_fetch(Fetch::None); 256];
    let mut opcode = 0u8;
    loop {
        table[opcode as usize] = base_form(opcode);
        if opcode == u8::MAX {
            break;
        }
        opcode += 1;
    }
    table
};

pub(crate) static CB: [&[Step]; 256] = {
    let mut table = [&[] as &[Step]; 256];
    let mut opcode = 0u8;
    loop {
        table[opcode as usize] = cb_tail(opcode);
        if opcode == u8::MAX {
            break;
        }
        opcode += 1;
    }
    table
};
