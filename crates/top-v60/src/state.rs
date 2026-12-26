// SPDX-License-Identifier: MPL-2.0
//! Snapshot includes pin inputs, decoder, operands and the unfinished strobe.

use crate::{IS, Kind, V60, Variant, bus::Transfer};
use top_state::{MemBlock, StateError, Stateful, pod_enum, pod_struct};

/// Programmer-visible values. The active stack pointer lives in r31.
/// The bank in `pr` receives its value when PSW selects a different stack.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Registers {
    pub r: [u32; 32],
    pub pc: u32,
    pub psw: u32,
    pub pr: [u32; 29],
}

pod_struct!(Registers {
    1 => r: [u32; 32],
    2 => pc: u32,
    3 => psw: u32,
    4 => pr: [u32; 29],
});

/// The action to perform once every enabled lane has been accepted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(super) enum Phase {
    Idle,
    Stopped,
    Opcode,
    Format,
    Branch,
    LoopReg,
    Mode,
    Indexed,
    Literal,
    Disp,
    Indirect,
    Double,
    Outer,
    Pointer,
    Load,
    Length,
    Write,
    Swap,
    Input,
    Output,
    Pop,
    RestoreFp,
    ReturnPc,
    ReturnPsw,
    ReturnAp,
    Call,
    Link,
    PushMask,
    PopMask,
    Detail,
    Code,
    SavePsw,
    SavePc,
    Vector,
    Ack,
    StringRead,
    StringWrite,
    StringCompare,
    Field,
}

pod_enum!(Phase: u8 {
    Idle = 0,
    Stopped = 1,
    Opcode = 2,
    Format = 3,
    Branch = 4,
    LoopReg = 5,
    Mode = 6,
    Indexed = 7,
    Literal = 8,
    Disp = 9,
    Indirect = 10,
    Double = 11,
    Outer = 12,
    Pointer = 13,
    Load = 14,
    Length = 15,
    Write = 16,
    Swap = 17,
    Input = 18,
    Output = 19,
    Pop = 20,
    RestoreFp = 21,
    ReturnPc = 22,
    ReturnPsw = 23,
    ReturnAp = 24,
    Call = 25,
    Link = 26,
    PushMask = 27,
    PopMask = 28,
    Detail = 29,
    Code = 30,
    SavePsw = 31,
    SavePc = 32,
    Vector = 33,
    Ack = 34,
    StringRead = 35,
    StringWrite = 36,
    StringCompare = 37,
    Field = 38,
});

/// Keep both locations even after loading values, for exchange and RMW.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Operand {
    pub value: u64,
    pub address: u32,
    pub register: Option<u8>,
    pub length: u32,
    pub bit: u8,
}

impl Operand {
    const EMPTY: Self = Self {
        value: 0,
        address: 0,
        register: None,
        length: 0,
        bit: 0,
    };
}

pod_struct!(Operand {
    1 => value: u64,
    2 => address: u32,
    3 => register: Option<u8>,
    4 => length: u32,
    5 => bit: u8 => 0..8,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Flight {
    pub phase: Phase,
    pub bus: Transfer,
    pub next: u32,
    pub op: u8,
    pub format: u8,
    pub args: [Operand; 2],
    pub second: bool,
    pub offset: u32,
    pub counter: u32,
    pub saved: u32,
    pub vector: u16,
}

impl Flight {
    pub const IDLE: Self = Self {
        phase: Phase::Idle,
        bus: Transfer::IDLE,
        next: 0,
        op: 0,
        format: 0,
        args: [Operand::EMPTY; 2],
        second: false,
        offset: 0,
        counter: 0,
        saved: 0,
        vector: 0,
    };
}

pod_struct!(Flight {
    1 => phase: Phase,
    2 => bus: Transfer,
    3 => next: u32,
    4 => op: u8,
    5 => format: u8,
    6 => args: [Operand; 2],
    7 => second: bool,
    8 => offset: u32,
    9 => counter: u32,
    10 => saved: u32,
    11 => vector: u16 => 0..320,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Inputs {
    pub int: bool,
    pub nmi: bool,
    pub edge: bool,
}

pod_struct!(Inputs {
    1 => int: bool,
    2 => nmi: bool,
    3 => edge: bool,
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    pub(super) variant: Variant,
    pub(super) regs: Registers,
    pub(super) flight: Flight,
    pub(super) inputs: Inputs,
    pub(super) halted: bool,
}

pod_struct!(State {
    1 => variant: Variant,
    2 => regs: Registers,
    3 => flight: Flight,
    4 => inputs: Inputs,
    5 => halted: bool,
});

impl State {
    pub(super) fn reset(variant: Variant) -> Self {
        let mut pr = [0; 29];
        pr[7] = 0x70;
        pr[8] = 0xe000;
        pr[9] = variant.pir();
        pr[15] = 0xf002;
        Self {
            variant,
            regs: Registers {
                r: [0; 32],
                pc: 0xffff_fff0,
                psw: IS,
                pr,
            },
            flight: Flight::IDLE,
            inputs: Inputs {
                int: false,
                nmi: false,
                edge: false,
            },
            halted: false,
        }
    }

    fn valid(&self) -> bool {
        let f = &self.flight;
        let t = f.bus;
        if self.regs.pr[9] != self.variant.pir()
            || f.vector >= 320
            || f.args
                .iter()
                .any(|a| a.bit >= 8 || a.register.is_some_and(|r| r >= 32))
        {
            return false;
        }
        let Some(kind) = f.phase.kind() else {
            return match f.phase {
                Phase::Idle => *f == Flight::IDLE,
                _ => !self.halted && t == Transfer::IDLE,
            };
        };
        let (width, _) = self.pins(kind);
        if self.halted
            || !matches!(t.bytes, 1 | 2 | 4 | 8)
            || t.done >= t.bytes
            || (t.done > 0 && t.address.wrapping_add(u32::from(t.done)) % width != 0)
            || (!matches!(kind, Kind::Write | Kind::IoWrite) && t.data >> (8 * t.done) != 0)
        {
            return false;
        }
        if kind == Kind::Fetch && t.address.wrapping_add(u32::from(t.bytes)) != f.next {
            return false;
        }
        self.valid_phase()
    }
}

impl Stateful for V60 {
    type Scalars = State;
    type Config = Variant;
    const CHUNK: [u8; 4] = *b"V60 ";
    const VERSION: u16 = 1;

    fn config(&self) -> &Variant {
        &self.variant
    }

    fn save_scalars(&self, out: &mut State) {
        *out = self.state;
    }

    fn load_scalars(&mut self, source: &State) {
        self.state = *source;
    }

    fn validate(state: &State, variant: &Variant) -> Result<(), StateError> {
        if state.variant != *variant {
            Err(StateError::Identity)
        } else if state.valid() {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}
