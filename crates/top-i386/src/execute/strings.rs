// SPDX-License-Identifier: MPL-2.0
//! String instructions with their repeat prefixes, `IN` and `OUT`.
//!
//! # Register and port map
//!
//! - Address size selects SI/ESI for the source, DI/EDI for the destination,
//!   and CX/ECX for the repeat count.
//! - Operand width selects AL, AX or EAX for accumulator forms.
//! - DX selects the port unless IN or OUT supplies an immediate byte.
//!
//! # Rules
//!
//! 1. String sources use DS or the segment override. Destinations always use
//!    ES. DF selects subtraction or addition of the element size on the
//!    indexes used. With 16-bit addresses the indexes wrap at 64 KiB and
//!    the upper halves of ESI, EDI and ECX stay. \[1, `MOVS`, `CMPS`,
//!    `SCAS`, `LODS`, `STOS`, `INS`, `OUTS`, `REP`]
//! 2. CMPS subtracts destination memory from source memory. SCAS subtracts
//!    destination memory from the accumulator. Both update the CMP flags.
//!    The other operations leave flags alone. \[1, `CMPS`, `SCAS`, `MOVS`,
//!    `LODS`, `STOS`, `INS`, `OUTS`, `IN`, `OUT`]
//! 3. MOVS checks and reads its source before it checks its destination.
//!    CMPS checks and reads its destination (`ES:DI`) first, then its source.
//!    INS checks its destination before the port read. \[3]
//!    \[1, `MOVS`, `CMPS`, `INS`]
//! 4. REP with a zero count skips the element and its checks, including
//!    port permission (inferred for the permission check). Otherwise each
//!    step executes one element and decrements the count without changing
//!    flags itself. Keep EIP on the first prefix if another element is due.
//!    CMPS and SCAS continue on set ZF for F3h and clear ZF for F2h, using
//!    the flags just produced. The operation listing reverses the ZF tests;
//!    the prose and opcode table give the conditions used here. \[1, `REP`]
//! 5. F2h repeats the non-comparing strings like F3h \[3]; the clock table of
//!    \[2] gives them that prefix too. IN and OUT ignore repeat prefixes
//!    (inferred). \[1, `REP`, `IN`, `OUT`]
//! 6. A fault leaves EIP at the prefix, with count and indexes describing
//!    the remaining work. Flags stay as the last completed element left
//!    them \[3], see crate rule 23. \[1, `REP`]
//! 7. A byte immediate port number is zero-extended. Narrow accumulator
//!    writes preserve the rest of EAX. Protected mode with CPL > IOPL and
//!    virtual 8086 mode at any IOPL ask the permission bitmap first.
//!    \[1, `IN`, `OUT`, `INS`, `OUTS`]
//! 8. The word at `66h` of a 386 task state segment is the offset of the
//!    bitmap in that segment. The bit of a port is bit `port % 8` of byte
//!    `port / 8`. All the bits of an operand must be clear, and a port behind
//!    the limit of the segment counts as set: exception 13 with code 0
//!    \[1, 8.3.2]\[2, 4.5]. A 286 task state segment has no bitmap, so it
//!    refuses every port (`inferred`).
//! 9. The bitmap is read as a word, whatever the port. This is `inferred` from
//!    the byte of ones that \[2, 4.5] wants behind the map and inside the
//!    limit; so the ports of the last byte inside the limit are refused.
//!    \[1, 8.3.2] has an example that allows them (U-4734).
//!
//! # Known unknowns
//!
//! - U-4728: whether the SX agrees with the 386EX on the flags after a fault
//!   in a repeated CMPS or SCAS and on a repeated instruction that overwrites
//!   itself. Here each element fetches the instruction again, so it changes
//!   at once; the 386EX goes on with the bytes it had fetched.
//! - U-4734: the ports of the last byte of the task state segment.
//!
//! # References
//!
//! 1. Intel, *80386 Programmer's Reference Manual*, chapter 17, instruction
//!    pages named above. See also crate rules 23 and 25.
//! 2. Intel, *Intel386 SX Microprocessor* data sheet (240187-008),
//!    instruction clock table, pp. 81-94.
//! 3. `single-source (SingleStepTests)`: every vector of a 386EX agrees.

use top_x86::{Width, ZF, sub};

use super::{Checked, Effect, Execution, Target, UNKNOWN, require};
use crate::access::Intent;
use crate::bus::Bus;
use crate::decode::Repeat;
use crate::descriptor::Kind;
use crate::regs::{DF, Mode, Seg, gpr};
use crate::timing::Case;

const ACCUMULATOR: Target = Target::Register(gpr::EAX as u8);

/// Field of a 386 task state segment with the offset of the port bitmap.
const MAP_BASE: u32 = 0x66;

impl<B: Bus> Execution<'_, '_, B> {
    pub(super) fn strings(&mut self) -> Checked<()> {
        let opcode = self.instruction.opcode;
        let width = self.width();
        if opcode >= 0xe4 {
            return self.accumulator_io(opcode, width);
        }

        let address_width = if self.instruction.address32 {
            Width::Dword
        } else {
            Width::Word
        };
        let repeat = self.instruction.prefixes.repeat;
        let count = self.registers.general(gpr::ECX as u8, address_width);
        if repeat.is_some() && count == 0 {
            self.advance();
            return Ok(());
        }

        self.units = 1;
        let operation = opcode & !1;
        let compares = matches!(operation, 0xa6 | 0xae);
        match operation {
            0xa4 | 0xaa | 0xac => self.string_move(operation, width, address_width)?,
            0xa6 | 0xae => self.string_compare(operation, width, address_width)?,
            0x6c | 0x6e => self.string_io(operation, width, address_width)?,
            _ => return Err(UNKNOWN),
        }

        let delta = if self.registers.flag(DF) {
            width.bytes().wrapping_neg()
        } else {
            width.bytes()
        };
        if matches!(operation, 0x6e | 0xa4 | 0xa6 | 0xac) {
            self.update_index(gpr::ESI as u8, address_width, delta);
        }
        if matches!(operation, 0x6c | 0xa4 | 0xa6 | 0xaa | 0xae) {
            self.update_index(gpr::EDI as u8, address_width, delta);
        }

        if let Some(prefix) = repeat {
            let remaining = count - 1;
            self.registers
                .set_general(gpr::ECX as u8, address_width, remaining);
            if remaining != 0 && (!compares || self.registers.flag(ZF) == (prefix == Repeat::Equal))
            {
                self.effect = Effect::KeepRestart;
                self.more = true;
                return Ok(());
            }
        }
        self.advance();
        Ok(())
    }

    fn string_source(&mut self, width: Width, address_width: Width) -> Checked<Target> {
        let segment = self.instruction.prefixes.segment.unwrap_or(Seg::Ds);
        let offset = self.registers.general(gpr::ESI as u8, address_width);
        self.locate(segment, offset, width, Intent::Read)
    }

    fn string_destination(
        &mut self,
        width: Width,
        address_width: Width,
        intent: Intent,
    ) -> Checked<Target> {
        let offset = self.registers.general(gpr::EDI as u8, address_width);
        self.locate(Seg::Es, offset, width, intent)
    }

    fn update_index(&mut self, field: u8, address_width: Width, delta: u32) {
        let index = self.registers.general(field, address_width);
        self.registers
            .set_general(field, address_width, index.wrapping_add(delta));
    }

    fn string_move(&mut self, operation: u8, width: Width, address_width: Width) -> Checked<()> {
        let source = if operation == 0xaa {
            ACCUMULATOR
        } else {
            self.string_source(width, address_width)?
        };
        let value = self.load(source, width);
        let destination = if operation == 0xac {
            ACCUMULATOR
        } else {
            self.string_destination(width, address_width, Intent::Write)?
        };
        self.store(destination, value, width);
        Ok(())
    }

    fn string_compare(&mut self, operation: u8, width: Width, address_width: Width) -> Checked<()> {
        let destination = self.string_destination(width, address_width, Intent::Read)?;
        let rhs = self.load(destination, width);
        let source = if operation == 0xae {
            ACCUMULATOR
        } else {
            self.string_source(width, address_width)?
        };
        let lhs = self.load(source, width);
        self.registers.eflags = sub(self.registers.eflags, lhs, rhs, false, width).flags;
        Ok(())
    }

    fn check_port_permission(&mut self, port: u16, width: Width) -> Checked<()> {
        let r = &self.registers;
        let open = match r.mode() {
            Mode::Real => true,
            Mode::Protected => r.cpl() <= r.iopl(),
            Mode::Virtual8086 => false,
        };
        if open {
            return Ok(());
        }
        self.case = Case::Bitmap;
        let task = r.tr;
        let wide = matches!(task.kind(), Kind::Tss { wide: true, .. });
        require(wide && task.contains(MAP_BASE, 2))?;
        let map = self.read_system(task.base.wrapping_add(MAP_BASE), Width::Word)?;
        let at = map + u32::from(port / 8);
        require(task.contains(at, 2))?;
        let bits = self.read_system(task.base.wrapping_add(at), Width::Word)?;
        let tested = ((1 << width.bytes()) - 1) << (port % 8);
        require(bits & tested == 0)
    }

    fn port_transfer(&mut self, port: u16, operand: Target, width: Width, input: bool) {
        if input {
            let value = self.port.input(port.into(), width);
            self.store(operand, value, width);
        } else {
            let value = self.load(operand, width);
            self.port.output(port.into(), value, width);
        }
    }

    fn accumulator_io(&mut self, opcode: u8, width: Width) -> Checked<()> {
        let port = if opcode < 0xec {
            self.instruction.immediate as u16
        } else {
            self.registers.gpr[gpr::EDX] as u16
        };
        self.check_port_permission(port, width)?;
        self.port_transfer(port, ACCUMULATOR, width, opcode & 2 == 0);
        self.advance();
        Ok(())
    }

    fn string_io(&mut self, operation: u8, width: Width, address_width: Width) -> Checked<()> {
        let port = self.registers.gpr[gpr::EDX] as u16;
        self.check_port_permission(port, width)?;
        let input = operation == 0x6c;
        let operand = if input {
            self.string_destination(width, address_width, Intent::Write)?
        } else {
            self.string_source(width, address_width)?
        };
        self.port_transfer(port, operand, width, input);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
