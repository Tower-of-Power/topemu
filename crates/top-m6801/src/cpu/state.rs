// SPDX-License-Identifier: MPL-2.0
//! Name a bus step by its position in the instruction or interrupt entry.
//! The sequence of steps is independent of operand values. Walking a private
//! decoder bounds stack indices, delays and ALU operations by construction.
//! No bus, peripheral, interrupt sampler or live register participates.

use super::{Core, Frame, Nmi, Registers, Step, Variant};
use top_state::{Pod, StateError};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Continuation {
    #[id(1)]
    regs: Registers,
    #[id(2)]
    op: u8,
    #[id(3)]
    address: u16,
    #[id(4)]
    operand: u16,
    #[id(5)]
    vector: u16,
    #[id(6)]
    nmi: Nmi,
    #[id(7)]
    cycle: u8,
}

// Fetch is cycle zero. Once a vector is selected, count instead from
// interrupt entry, from SWI's first push, or from the reset vector read.
// An interrupt accepted in WAI joins the same sequence at Dispatch.
fn sequence(op: u8, vector: u16) -> impl Iterator<Item = Step> {
    let mut decoder = Core::reset(Variant::Mc6801U4);
    decoder.op = op;
    decoder.vector = vector;
    let mut next = match vector {
        0 => Some(Step::Fetch),
        0xfffe if op == 0 => Some(Step::VectorHigh),
        0xfffa if op == 0x3f => Some(Frame::All.push()),
        0xfff0 | 0xfff2 | 0xfff4 | 0xfff6 | 0xfff8 | 0xfffc => Some(Step::Interrupt(2)),
        _ => None,
    };
    core::iter::from_fn(move || {
        let step = next?;
        decoder.step = step;
        let following = decoder.transfer(if step == Step::Fetch { op } else { 0 });
        next = (following != step && following != Step::Fetch && decoder.vector == vector)
            .then_some(following);
        Some(step)
    })
}

impl Core {
    pub(crate) fn snapshot(&self) -> Continuation {
        let (cycle, _) = (0_u8..)
            .zip(sequence(self.op, self.vector))
            .find(|&(_, step)| step == self.step)
            .expect("live continuation belongs to its opcode or vector");
        Continuation {
            regs: self.regs,
            op: self.op,
            address: self.address,
            operand: self.operand,
            vector: self.vector,
            nmi: self.nmi,
            cycle,
        }
    }

    pub(crate) fn from_snapshot(part: Variant, s: &Continuation) -> Result<Self, StateError> {
        if s.regs.cc & 0xc0 != 0xc0
            || (part == Variant::Hd6801V0P && matches!(s.nmi, Nmi::Disarmed | Nmi::Held))
        {
            return Err(StateError::InvalidScalar);
        }
        let step = sequence(s.op, s.vector)
            .nth(usize::from(s.cycle))
            .ok_or(StateError::InvalidScalar)?;
        Ok(Self {
            regs: s.regs,
            step,
            op: s.op,
            address: s.address,
            operand: s.operand,
            vector: s.vector,
            nmi: s.nmi,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_u4_can_defer_an_nmi_after_reset() {
        let u4 = Variant::Mc6801U4;
        let v0p = Variant::Hd6801V0P;
        let mut motorola = Core::reset(u4);
        let mut hitachi = Core::reset(v0p);
        for edge in [false, true] {
            if edge {
                motorola.nmi_edge();
                hitachi.nmi_edge();
            }
            let deferred = motorola.snapshot();
            assert_eq!(Core::from_snapshot(u4, &deferred), Ok(motorola.clone()));
            assert_eq!(
                Core::from_snapshot(v0p, &deferred),
                Err(StateError::InvalidScalar)
            );
            assert_eq!(
                Core::from_snapshot(v0p, &hitachi.snapshot()),
                Ok(hitachi.clone())
            );
        }
    }

    #[test]
    fn every_opcode_resumes_at_each_bus_step() {
        let part = Variant::Mc6801U4;
        for op in 0..=u8::MAX {
            let mut cpu = Core::reset(part);
            cpu.complete(0xf0, None);
            cpu.complete(0, None);
            for cycle in 0..16 {
                let mut saved = cpu.snapshot();
                assert_eq!(Core::from_snapshot(part, &saved), Ok(cpu.clone()));
                saved.cycle = u8::MAX;
                assert_eq!(
                    Core::from_snapshot(part, &saved),
                    Err(StateError::InvalidScalar)
                );
                cpu.complete(if cycle == 0 { op } else { 0x55 }, None);
                if cpu.step == Step::Fetch {
                    break;
                }
            }
        }
    }
}
