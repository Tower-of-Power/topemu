// SPDX-License-Identifier: MPL-2.0
//! Operands and costs resolved when a Play instruction is decoded.

use super::{Decoded, Op, instruction_cost};
use crate::{Kind, Width};

#[derive(Clone, Copy)]
pub(super) enum Form {
    Alu,
    Control,
    Branch,
    Literal,
    Plain(Kind),
    Memory,
}

#[derive(Clone, Copy)]
pub(super) struct Instruction {
    pub decoded: Decoded,
    pub registers: [[u8; 2]; 2],
    pub form: Form,
    pub cost: u64,
    pub writes_memory: bool,
}

impl Instruction {
    pub(super) fn new(decoded: Decoded) -> Self {
        let op = decoded.op;
        let form = match op {
            Op::Load => Form::Plain(Kind::Read),
            Op::Store => Form::Plain(Kind::Write),
            Op::Loadb
            | Op::Loadw
            | Op::Loadp
            | Op::Load14
            | Op::Load15
            | Op::Load14q
            | Op::Load15q
            | Op::Storeb
            | Op::Storew
            | Op::Storep
            | Op::Store14
            | Op::Store15
            | Op::Store14q
            | Op::Store15q => Form::Memory,
            Op::Movei => Form::Literal,
            Op::Jump | Op::Jr => Form::Branch,
            Op::Resmac
            | Op::Imacn
            | Op::Div
            | Op::Move
            | Op::Moveq
            | Op::Moveta
            | Op::Movefa
            | Op::Movepc
            | Op::Mmult
            | Op::Nop
            | Op::Reserved => Form::Control,
            _ => Form::Alu,
        };
        let source = if op == Op::Movefa {
            decoded.a ^ 32
        } else {
            decoded.a
        };
        Self {
            decoded,
            registers: [[source, decoded.b], [source ^ 32, decoded.b | 32]],
            form,
            cost: instruction_cost(op),
            writes_memory: matches!(
                op,
                Op::Store
                    | Op::Storeb
                    | Op::Storew
                    | Op::Storep
                    | Op::Store14
                    | Op::Store15
                    | Op::Store14q
                    | Op::Store15q
            ),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Operand {
    pub address: u32,
    pub kind: Kind,
    pub width: Width,
    pub data: u64,
}

use super::{ADDRESS, Cpu, Memory, PlayAccess, PlayMemory, ResultLatch};
use crate::Variant;

impl Cpu {
    #[inline]
    pub(super) fn turn_registers(&self, inst: Instruction) -> [u8; 2] {
        inst.registers[usize::from(self.active_bank())]
    }

    pub(super) fn turn_operand(&self, inst: Instruction, pc: u32, slot: bool) -> Option<Operand> {
        let [src, dst] = self.turn_registers(inst);
        let source = self.register(src);
        let value = self.register(dst);
        match inst.form {
            Form::Plain(kind) => {
                let mut address = source & ADDRESS;
                if kind == Kind::Read || self.variant() == Variant::Dsp || self.own_sram(address) {
                    address &= !3;
                }
                Some(Operand {
                    address,
                    kind,
                    width: Width::Long,
                    data: u64::from(value),
                })
            }
            Form::Memory => self
                .memory_for(
                    inst.decoded,
                    source,
                    value,
                    ResultLatch {
                        pc,
                        register: dst,
                        ..ResultLatch::default()
                    },
                    slot,
                )
                .map(|(m, _)| Operand {
                    address: m.address,
                    kind: m.kind,
                    width: m.width,
                    data: m.data,
                }),
            _ => None,
        }
    }

    #[expect(
        clippy::option_option,
        reason = "Distinguish a sync point from an instruction with no memory operand"
    )]
    pub(super) fn turn_prepare(
        &self,
        bus: &impl PlayMemory,
        pc: u32,
        inst: Instruction,
    ) -> Option<Option<Operand>> {
        match inst.form {
            Form::Literal => [2, 4]
                .into_iter()
                .all(|d| {
                    self.peek_play_code(bus, pc.wrapping_add(d) & ADDRESS)
                        .is_some()
                })
                .then_some(None),
            Form::Plain(_) | Form::Memory => {
                let m = self.turn_operand(inst, pc, false)?;
                let quiet = self.own_sram(m.address)
                    || (m.kind == Kind::Read
                        && self.local_device(m.address)
                        && bus.stable_local_read(m.address, m.width))
                    || (!self.local_device(m.address)
                        && self.control_offset(m.address).is_none()
                        && bus.quiet_operand(m.address, m.width, m.kind)
                        // An adjacent WAW MOVEI can need literal fetches
                        // past the end of SRAM.
                        && (!self.own_sram(pc.wrapping_add(2) & ADDRESS)
                            || self.own_sram(pc.wrapping_add(6) & ADDRESS)));
                quiet.then_some(Some(m))
            }
            _ => Some(None),
        }
    }

    pub(super) fn turn_access(
        &mut self,
        bus: &mut impl PlayMemory,
        m: Operand,
        slot: bool,
    ) -> (u64, u64, bool) {
        let own = self.own_sram(m.address);
        if own && m.width == Width::Long {
            let row = ((m.address - self.variant().sram_base()) >> 2) as usize & 2047;
            if m.kind == Kind::Write {
                let bytes = m.data.to_le_bytes();
                let value = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                self.st.sram[row] = value;
                bus.sram_write(m.address, value);
            }
            return (u64::from(self.st.sram[row]), 0, false);
        }
        if own || self.control_offset(m.address).is_some() {
            let data = self.service_local(Memory {
                address: m.address,
                kind: m.kind,
                width: m.width,
                data: m.data,
                slot,
                ..Memory::default()
            });
            if own && m.kind == Kind::Write {
                self.play_mirror(bus, m.address);
                if m.width == Width::Phrase {
                    self.play_mirror(bus, m.address + 4);
                }
            }
            return (data, 0, false);
        }
        let local_device = self.local_device(m.address);
        let access = PlayAccess {
            variant: self.variant(),
            address: m.address,
            kind: m.kind,
            width: m.width,
            data: m.data,
            local_device,
        };
        let reply = bus.transfer(self, access);
        let mask = match m.width {
            Width::Byte => 0xff,
            Width::Word => 0xffff,
            Width::Long => 0xffff_ffff,
            Width::Phrase => u64::MAX,
        };
        (reply.data & mask, reply.clocks, !local_device)
    }
}
