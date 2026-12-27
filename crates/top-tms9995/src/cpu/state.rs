// SPDX-License-Identifier: MPL-2.0
//! T995 v1. The execution sequencer has no generated tables. Its tags
//! below are permanent wire numbers, independent of Rust discriminants.
//! Each tag and operand occupies one word, depth first, with zero padding.
//! The longest continuation is a memory request with a saved high byte
//! followed by a context save. Decode the opcode again from its word.

use top_state::{MemBlock, Pod, StateError, Stateful};

use super::{
    Boundary, Config, Context, Field, Frame, Instruction, Interrupt, Next, Op, Operand,
    Peripherals, Registers, Request, Run, Tms9995, Transfer, Width, Writeback,
};
use crate::{External, Phase};

type Writer<'a> = core::slice::IterMut<'a, u16>;
type Reader<'a> = core::slice::Iter<'a, u16>;

trait Latch: Sized {
    fn write(self, words: &mut Writer<'_>);
    fn read(words: &mut Reader<'_>) -> Option<Self>;
}

impl Latch for u16 {
    fn write(self, words: &mut Writer<'_>) {
        *words.next().expect("fixed continuation capacity") = self;
    }

    fn read(words: &mut Reader<'_>) -> Option<Self> {
        words.next().copied()
    }
}

impl Latch for u8 {
    fn write(self, words: &mut Writer<'_>) {
        u16::from(self).write(words);
    }

    fn read(words: &mut Reader<'_>) -> Option<Self> {
        Self::try_from(u16::read(words)?).ok()
    }
}

impl Latch for bool {
    fn write(self, words: &mut Writer<'_>) {
        u16::from(self).write(words);
    }

    fn read(words: &mut Reader<'_>) -> Option<Self> {
        match u16::read(words)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}

impl<T: Latch> Latch for Option<T> {
    fn write(self, words: &mut Writer<'_>) {
        self.is_some().write(words);
        if let Some(value) = self {
            value.write(words);
        }
    }

    fn read(words: &mut Reader<'_>) -> Option<Self> {
        Some(if bool::read(words)? {
            Some(T::read(words)?)
        } else {
            None
        })
    }
}

// One declaration covers both directions, including the order of every
// payload. The exhaustive write match catches newly added continuations.
macro_rules! tagged {
    ($ty:ty { $($tag:literal => $variant:ident $(($($arg:ident),+))? $({$($field:ident),+})?),+ $(,)? }) => {
        impl Latch for $ty {
            fn write(self, words: &mut Writer<'_>) {
                match self {
                    $(Self::$variant $(($($arg),+))? $({$($field),+})? => {
                        u16::write($tag, words);
                        $($($arg.write(words);)+)?
                        $($($field.write(words);)+)?
                    })+
                }
            }

            fn read(words: &mut Reader<'_>) -> Option<Self> {
                Some(match u16::read(words)? {
                    $($tag => {
                        $($(let $arg = Latch::read(words)?;)+)?
                        Self::$variant $(($($arg),+))? $({ $($field: Latch::read(words)?),+ })?
                    })+
                    _ => return None,
                })
            }
        }
    };
}

macro_rules! fields {
    ($ty:ty { $($field:ident),+ }) => {
        impl Latch for $ty {
            fn write(self, words: &mut Writer<'_>) {
                let Self { $($field),+ } = self;
                $($field.write(words);)+
            }

            fn read(words: &mut Reader<'_>) -> Option<Self> {
                Some(Self { $($field: Latch::read(words)?),+ })
            }
        }
    };
}

fields!(Registers { wp, pc, st });
fields!(Frame { context, saved });
fields!(Transfer {
    request,
    high,
    phase
});
fields!(Field {
    bit,
    index,
    data,
    address
});

tagged!(Interrupt {
    0 => Reset, 1 => Mid, 2 => Nmi, 3 => Int1, 4 => Overflow, 5 => Decrementer, 6 => Int4,
});
tagged!(External { 2 => Idle, 3 => Rset, 5 => Ckon, 6 => Ckof, 7 => Lrex });
tagged!(Phase { 0 => Start, 1 => Continue });
tagged!(Width { 1 => Byte, 2 => Word });
tagged!(Request {
    0 => Memory { address, width, data, iaq },
    1 => Cru { bit, output },
    2 => External(code),
});
tagged!(Boundary { 0 => Instruction(word), 1 => Interrupt(irq) });
tagged!(Context { 0 => Interrupt(irq), 1 => Blwp(addr), 2 => Xop { number, address } });
tagged!(Operand { 0 => Source, 1 => Destination(src) });
tagged!(Writeback { 0 => None, 1 => One(addr, width, data), 2 => Pair(addr, high, low) });
tagged!(Run {
    0 => Reset, 1 => Start(irq), 2 => Idle, 3 => Delay(clocks, next),
    4 => Transfer(transfer, next), 5 => End,
});
tagged!(Next {
    0 => Fetch(write), 1 => Prefetched(write), 2 => StoreSecond(addr, value),
    3 => Done, 4 => Immediate, 5 => Register, 6 => Indirect(operand),
    7 => Offset(operand, reg), 8 => Index(operand, offset), 9 => Pointer(operand, reg),
    10 => Increment(operand, reg, addr), 11 => Address(operand, addr),
    12 => Source, 13 => Destination(src, addr), 14 => Unary(addr), 15 => Execute,
    16 => Nested(word), 17 => ShiftCount, 18 => Shift(count), 19 => LowWord(src, addr, high),
    20 => Base(addr, data), 21 => Bit(field), 22 => Control, 23 => Vector(context),
    24 => NewWorkspace(context), 25 => NewPc(context, wp), 26 => Save(frame, index),
    27 => RestoreStatus, 28 => RestorePc, 29 => RestoreWorkspace,
});

/// Complete clock boundary including internal RAM, timer and pending pins.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Scalars {
    #[id(1)]
    registers: [u16; 3],
    #[id(2)]
    chip: Peripherals,
    #[id(3)]
    run: [u16; 18],
    #[id(4)]
    current: [u16; 2],
    #[id(5)]
    instruction: u16,
    #[id(6)]
    prefetched: Option<u16>,
    #[id(7)]
    auto_wait: bool,
    #[id(8)]
    nmi_during_mid: bool,
}

impl Tms9995 {
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let mut run = [0; 18];
        let mut current = [0; 2];
        self.run.write(&mut run.iter_mut());
        self.current.write(&mut current.iter_mut());
        Scalars {
            registers: [self.regs.wp, self.regs.pc, self.regs.st],
            chip: self.chip,
            run,
            current,
            instruction: self.instruction.word,
            prefetched: self.prefetched,
            auto_wait: self.auto_wait,
            nmi_during_mid: self.nmi_during_mid,
        }
    }

    fn restored(s: &Scalars, config: Config) -> Option<Self> {
        let [wp, pc, st] = s.registers;
        let mut words = s.run.iter();
        let cpu = Self {
            config,
            regs: Registers { wp, pc, st },
            chip: s.chip,
            run: Run::read(&mut words)?,
            current: Boundary::read(&mut s.current.iter())?,
            instruction: Instruction::new(s.instruction),
            prefetched: s.prefetched,
            auto_wait: s.auto_wait,
            nmi_during_mid: s.nmi_during_mid,
        };
        (words.all(|&word| word == 0) && (wp | pc) & 1 == 0 && cpu.chip.valid() && cpu.valid_run())
            .then_some(cpu)
    }

    fn valid_run(&self) -> bool {
        let fetched = self.prefetched.is_some();
        let next = match self.run {
            Run::Reset => return !fetched,
            Run::Start(irq) => return fetched == (irq != Some(Interrupt::Reset)),
            Run::Idle => return fetched && self.instruction.op == Op::Idle,
            Run::Delay(1..=27, next @ Next::Fetch(_))
            | Run::Delay(1..=8, next @ Next::Vector(_))
            | Run::Delay(1, next @ (Next::Address(..) | Next::Increment(..) | Next::Nested(_))) => {
                next
            }
            Run::End | Run::Delay(_, _) => return false,
            Run::Transfer(transfer, next) => {
                if !valid_transfer(transfer, next) {
                    return false;
                }
                next
            }
        };
        fetched == matches!(next, Next::StoreSecond(..) | Next::Done)
            && valid_next(next, self.instruction)
    }
}

fn valid_transfer(t: Transfer, next: Next) -> bool {
    match t.request {
        Request::Memory {
            address,
            width,
            data,
            iaq,
        } => {
            address == width.address(address)
                && (!iaq || width == Width::Word && data.is_none())
                && iaq == matches!(next, Next::Prefetched(_))
                && !matches!(
                    next,
                    Next::Fetch(_)
                        | Next::Vector(_)
                        | Next::Increment(..)
                        | Next::Nested(_)
                        | Next::Bit(_)
                        | Next::Control
                )
                && (!Peripherals::internal(address) || !t.busy())
                && t.high
                    .is_none_or(|byte| width == Width::Word && (data.is_none() || byte == 0))
        }
        Request::Cru { bit, .. } => {
            t.high.is_none() && matches!(next, Next::Bit(field) if field.bit == bit)
        }
        Request::External(_) => t.high.is_none() && matches!(next, Next::Control),
    }
}

fn valid_context(context: Context) -> bool {
    !matches!(context, Context::Xop { number: 16.., .. })
}

// Check opcode-dependent continuations before they can dispatch to the
// ALU, address a CRU bit, shift a field or index the interrupt frame.
fn valid_next(next: Next, ins: Instruction) -> bool {
    let op = ins.op;
    let dual = ins.word >= 0x4000;
    let binary = dual
        || matches!(
            op,
            Op::Coc | Op::Czc | Op::Xor | Op::Mpy | Op::Mpys | Op::Div | Op::Divs
        );
    let unary = matches!(
        op,
        Op::Swpb | Op::Inv | Op::Neg | Op::Abs | Op::Inc | Op::Inct | Op::Dec | Op::Dect | Op::Stcr
    );
    let shift = matches!(op, Op::Sra | Op::Srl | Op::Sla | Op::Src);
    let immediate = matches!(op, Op::Li | Op::Ai | Op::Andi | Op::Ori | Op::Ci);
    let serial = matches!(op, Op::Sbo | Op::Sbz | Op::Tb | Op::Ldcr | Op::Stcr);
    match next {
        Next::Indirect(operand)
        | Next::Offset(operand, _)
        | Next::Index(operand, _)
        | Next::Pointer(operand, _)
        | Next::Increment(operand, ..)
        | Next::Address(operand, _) => match operand {
            Operand::Source => {
                binary
                    || unary
                    || matches!(
                        op,
                        Op::B | Op::Bl | Op::Blwp | Op::Xop | Op::X | Op::Clr | Op::Seto | Op::Ldcr
                    )
            }
            Operand::Destination(_) => dual,
        },
        Next::Immediate => immediate || matches!(op, Op::Lwpi | Op::Limi),
        Next::Register => matches!(op, Op::Lst | Op::Lwp),
        Next::Source => binary || op == Op::Ldcr,
        Next::Destination(..) => binary || immediate,
        Next::Unary(_) => unary,
        Next::Execute | Next::Nested(_) => op == Op::X,
        Next::ShiftCount => shift,
        Next::Shift(count) => shift && (1..=16).contains(&count),
        Next::LowWord(..) => matches!(op, Op::Div | Op::Divs),
        Next::Base(..) => serial,
        Next::Bit(field) => serial && field.bit < 0x8000 && field.index < ins.count(),
        Next::Control => matches!(op, Op::Idle | Op::Rset | Op::Ckon | Op::Ckof | Op::Lrex),
        Next::Vector(context) | Next::NewWorkspace(context) | Next::NewPc(context, _) => {
            valid_context(context)
        }
        Next::Save(frame, index) => valid_context(frame.context) && (13..=16).contains(&index),
        Next::RestoreStatus | Next::RestorePc | Next::RestoreWorkspace => op == Op::Rtwp,
        Next::Fetch(_) | Next::Prefetched(_) | Next::StoreSecond(..) | Next::Done => true,
    }
}

impl Stateful for Tms9995 {
    type Scalars = Scalars;
    type Config = Config;
    const CHUNK: [u8; 4] = *b"T995";
    const VERSION: u16 = 1;

    fn config(&self) -> &Config {
        &self.config
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        *self = Self::restored(s, self.config).expect("validated T995 state");
    }

    fn validate(s: &Scalars, config: &Config) -> Result<(), StateError> {
        Self::restored(s, *config)
            .map(|_| ())
            .ok_or(StateError::InvalidScalar)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, _: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _: F) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_cycles_cannot_resume_compute_cru_or_external_operations() {
        let read = Transfer::new(Request::Memory {
            address: 0x0202,
            width: Width::Word,
            data: None,
            iaq: false,
        });
        assert!(valid_transfer(read, Next::Immediate));
        for next in [
            Next::Fetch(Writeback::None),
            Next::Vector(Context::Interrupt(Interrupt::Nmi)),
            Next::Increment(Operand::Source, 0xf000, 0x0400),
            Next::Nested(0x0340),
            Next::Bit(Field {
                bit: 0,
                index: 0,
                data: 0,
                address: 0,
            }),
            Next::Control,
        ] {
            assert!(!valid_transfer(read, next), "{next:?}");
        }
    }

    #[test]
    fn reject_prefetch_on_reset_and_transfer_continuations_in_compute_clocks() {
        let config = Config::default();
        let mut cpu = Tms9995::power_on(config);
        cpu.run = Run::Start(Some(Interrupt::Reset));
        assert_eq!(Tms9995::validate(&cpu.scalars(), &config), Ok(()));
        cpu.prefetched = Some(0x0340);
        assert_eq!(
            Tms9995::validate(&cpu.scalars(), &config),
            Err(StateError::InvalidScalar)
        );
        cpu.prefetched = None;
        for (opcode, next) in [
            (0x0340, Next::Control),
            (0x0200, Next::Prefetched(Writeback::None)),
            (
                0x3000,
                Next::Bit(Field {
                    bit: 0,
                    index: 0,
                    data: 0,
                    address: 0,
                }),
            ),
        ] {
            cpu.instruction = Instruction::new(opcode);
            cpu.run = Run::Delay(1, next);
            assert_eq!(
                Tms9995::validate(&cpu.scalars(), &config),
                Err(StateError::InvalidScalar)
            );
        }
    }

    #[test]
    fn rejects_invalid_tags_padding_timer_and_execution_phase() {
        let config = Config::default();
        let cold = Tms9995::power_on(config).scalars();
        for (index, word) in [(0, 99), (17, 1), (0, 5), (0, 1)] {
            let mut saved = cold;
            saved.run[index] = word;
            assert_eq!(
                Tms9995::validate(&saved, &config),
                Err(StateError::InvalidScalar)
            );
        }
        let mut saved = cold;
        saved.chip.count = 1;
        assert_eq!(
            Tms9995::validate(&saved, &config),
            Err(StateError::InvalidScalar)
        );
    }
}
