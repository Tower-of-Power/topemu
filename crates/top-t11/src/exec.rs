// SPDX-License-Identifier: MPL-2.0
//! The instruction set. `BYTE` selects the byte form of an instruction.

use crate::cpu::{
    Bus, CARRY, NEGATIVE, OVERFLOW, PC, T11, TRACE, VECTOR_ILLEGAL, VECTOR_RESERVED, ZERO,
};
use crate::timing;

const CONDITIONS: u8 = NEGATIVE | ZERO | OVERFLOW | CARRY;

/// An operand field: mode in bits 5:3, register in bits 2:0.
const FIELD: u16 = 0o77;

const fn mask<const BYTE: bool>() -> u16 {
    if BYTE { 0xff } else { 0xffff }
}

const fn sign<const BYTE: bool>() -> u16 {
    if BYTE { 0x80 } else { 0x8000 }
}

const fn when(condition: bool, flag: u8) -> u8 {
    if condition { flag } else { 0 }
}

const fn index(field: u16) -> usize {
    (field & 7) as usize
}

const fn mode(field: u16) -> usize {
    (field >> 3 & 7) as usize
}

const fn is_register(field: u16) -> bool {
    field & 0o70 == 0
}

const fn low(value: u16) -> u8 {
    value.to_le_bytes()[0]
}

impl T11 {
    #[inline]
    pub(crate) fn execute<B: Bus>(&mut self, bus: &mut B, opcode: u16) -> u32 {
        match opcode >> 12 {
            0o00 | 0o10 => self.short_group(bus, opcode),
            0o01 => self.move_operand::<B, false>(bus, opcode),
            0o11 => self.move_operand::<B, true>(bus, opcode),
            0o02 | 0o03 => self.compare::<B, false>(bus, opcode),
            0o12 | 0o13 => self.compare::<B, true>(bus, opcode),
            0o04 | 0o05 | 0o06 | 0o16 => self.combine::<B, false>(bus, opcode),
            0o14 | 0o15 => self.combine::<B, true>(bus, opcode),
            0o07 => match opcode >> 9 & 7 {
                4 => self.exclusive_or(bus, opcode),
                7 => self.count_and_branch(opcode),
                _ => self.trap(bus, VECTOR_RESERVED),
            },
            _ => self.trap(bus, VECTOR_RESERVED),
        }
    }

    fn trap<B: Bus>(&mut self, bus: &mut B, vector: u16) -> u32 {
        self.enter(bus, vector);
        timing::TRAP
    }

    /// The address of a memory operand, with its register side effects.
    #[inline]
    fn address<B: Bus, const BYTE: bool>(&mut self, bus: &mut B, field: u16) -> u16 {
        let register = index(field);
        let size = if BYTE && register < 6 { 1 } else { 2 };
        let value = self.registers[register];
        match mode(field) {
            1 => value,
            2 => {
                self.registers[register] = value.wrapping_add(size);
                value
            }
            3 => {
                self.registers[register] = value.wrapping_add(2);
                bus.read(value & !1)
            }
            4 => {
                let address = value.wrapping_sub(size);
                self.registers[register] = address;
                address
            }
            5 => {
                let address = value.wrapping_sub(2);
                self.registers[register] = address;
                bus.read(address & !1)
            }
            // Modes 6 and 7. Callers never ask for the address of a register.
            deferred => {
                let offset = self.fetch(bus);
                // PC has moved past the index word by now.
                let address = self.registers[register].wrapping_add(offset);
                if deferred == 6 {
                    address
                } else {
                    bus.read(address & !1)
                }
            }
        }
    }

    /// The address of an operand, or `None` for a register.
    #[inline]
    fn place<B: Bus, const BYTE: bool>(&mut self, bus: &mut B, field: u16) -> Option<u16> {
        (!is_register(field)).then(|| self.address::<B, BYTE>(bus, field))
    }

    #[inline]
    fn register<const BYTE: bool>(&self, field: u16) -> u16 {
        self.registers[index(field)] & mask::<BYTE>()
    }

    #[inline]
    fn load<B: Bus, const BYTE: bool>(bus: &mut B, address: u16) -> u16 {
        let word = bus.read(address & !1);
        if !BYTE {
            word
        } else if address & 1 == 0 {
            word & 0xff
        } else {
            word >> 8
        }
    }

    #[inline]
    fn store<B: Bus, const BYTE: bool>(bus: &mut B, address: u16, value: u16) {
        if BYTE {
            let lanes = if address & 1 == 0 { 0x00ff } else { 0xff00 };
            bus.write(address & !1, (value & 0xff) * 0x0101, lanes);
        } else {
            bus.write(address & !1, value, 0xffff);
        }
    }

    /// An operand that is only read.
    #[inline]
    fn operand<B: Bus, const BYTE: bool>(&mut self, bus: &mut B, field: u16) -> u16 {
        match self.place::<B, BYTE>(bus, field) {
            None => self.register::<BYTE>(field),
            Some(address) => Self::load::<B, BYTE>(bus, address),
        }
    }

    /// Reads an operand, replaces it with the result of `change`.
    #[inline]
    fn modify<B: Bus, const BYTE: bool>(
        &mut self,
        bus: &mut B,
        field: u16,
        place: Option<u16>,
        change: impl FnOnce(&mut Self, u16) -> u16,
    ) {
        match place {
            None => {
                let old = self.register::<BYTE>(field);
                let new = change(self, old);
                let register = &mut self.registers[index(field)];
                *register = *register & !mask::<BYTE>() | new;
            }
            Some(address) => {
                let old = Self::load::<B, BYTE>(bus, address);
                let new = change(self, old);
                Self::store::<B, BYTE>(bus, address, new);
            }
        }
    }

    /// Sets N and Z from a result, and V and C from `rest`.
    #[inline]
    fn set_conditions<const BYTE: bool>(&mut self, result: u16, rest: u8) {
        self.status = self.status & !CONDITIONS
            | when(result & sign::<BYTE>() != 0, NEGATIVE)
            | when(result == 0, ZERO)
            | rest;
    }

    /// Both operands of a two-operand instruction: the source value and the
    /// place of the destination. A register source is read last (quirk 4).
    #[inline]
    fn operands<B: Bus, const BYTE: bool>(
        &mut self,
        bus: &mut B,
        opcode: u16,
    ) -> (u16, Option<u16>) {
        let source = opcode >> 6 & FIELD;
        if is_register(source) {
            let place = self.place::<B, BYTE>(bus, opcode);
            (self.register::<BYTE>(source), place)
        } else {
            let value = self.operand::<B, BYTE>(bus, source);
            (value, self.place::<B, BYTE>(bus, opcode))
        }
    }

    /// `MOV`, `MOVB`. A byte that reaches a register fills it with its sign.
    fn move_operand<B: Bus, const BYTE: bool>(&mut self, bus: &mut B, opcode: u16) -> u32 {
        let (value, place) = self.operands::<B, BYTE>(bus, opcode);
        match place {
            None => {
                let high = if BYTE && value & 0x80 != 0 { 0xff00 } else { 0 };
                self.registers[index(opcode)] = value | high;
            }
            Some(address) => {
                bus.read_ahead(address & !1);
                Self::store::<B, BYTE>(bus, address, value);
            }
        }
        self.set_conditions::<BYTE>(value, self.status & CARRY);
        timing::SOURCE[mode(opcode >> 6)] + timing::MODIFY[mode(opcode)]
    }

    /// `CMP`, `BIT`.
    fn compare<B: Bus, const BYTE: bool>(&mut self, bus: &mut B, opcode: u16) -> u32 {
        let (source, place) = self.operands::<B, BYTE>(bus, opcode);
        let other = match place {
            None => self.register::<BYTE>(opcode),
            Some(address) => Self::load::<B, BYTE>(bus, address),
        };
        if opcode & 0x1000 == 0 {
            let result = source.wrapping_sub(other) & mask::<BYTE>();
            let overflow = (source ^ other) & (source ^ result) & sign::<BYTE>() != 0;
            let rest = when(overflow, OVERFLOW) | when(source < other, CARRY);
            self.set_conditions::<BYTE>(result, rest);
        } else {
            self.set_conditions::<BYTE>(source & other, self.status & CARRY);
        }
        timing::SOURCE[mode(opcode >> 6)] + timing::COMPARE[mode(opcode)]
    }

    /// `BIC`, `BIS`, `ADD`, `SUB`.
    fn combine<B: Bus, const BYTE: bool>(&mut self, bus: &mut B, opcode: u16) -> u32 {
        let (source, place) = self.operands::<B, BYTE>(bus, opcode);
        self.modify::<B, BYTE>(bus, opcode, place, |cpu, old| {
            let (result, rest) = match opcode >> 12 {
                0o04 | 0o14 => (old & !source, cpu.status & CARRY),
                0o05 | 0o15 => (old | source, cpu.status & CARRY),
                0o06 => {
                    let (result, carry) = old.overflowing_add(source);
                    let overflow = !(old ^ source) & (old ^ result) & 0x8000 != 0;
                    (result, when(overflow, OVERFLOW) | when(carry, CARRY))
                }
                _ => {
                    let (result, borrow) = old.overflowing_sub(source);
                    let overflow = (old ^ source) & (old ^ result) & 0x8000 != 0;
                    (result, when(overflow, OVERFLOW) | when(borrow, CARRY))
                }
            };
            cpu.set_conditions::<BYTE>(result, rest);
            result
        });
        timing::SOURCE[mode(opcode >> 6)] + timing::MODIFY[mode(opcode)]
    }

    fn exclusive_or<B: Bus>(&mut self, bus: &mut B, opcode: u16) -> u32 {
        let place = self.place::<B, false>(bus, opcode);
        let source = self.registers[index(opcode >> 6)];
        self.modify::<B, false>(bus, opcode, place, |cpu, old| {
            cpu.set_conditions::<false>(old ^ source, cpu.status & CARRY);
            old ^ source
        });
        timing::SINGLE[mode(opcode)]
    }

    /// `SOB`.
    fn count_and_branch(&mut self, opcode: u16) -> u32 {
        let counter = &mut self.registers[index(opcode >> 6)];
        *counter = counter.wrapping_sub(1);
        if *counter != 0 {
            self.registers[PC] = self.registers[PC].wrapping_sub((opcode & 0o77) * 2);
        }
        timing::LOOP
    }

    /// Codes whose upper four bits are 0 or 10 octal.
    fn short_group<B: Bus>(&mut self, bus: &mut B, opcode: u16) -> u32 {
        match opcode >> 8 {
            0x00 => self.control(bus, opcode),
            0x01..=0x07 | 0x80..=0x87 => self.branch(opcode),
            0x08 | 0x09 => self.call(bus, opcode),
            0x0a..=0x0c => self.single::<B, false>(bus, opcode),
            0x8a..=0x8c => self.single::<B, true>(bus, opcode),
            0x0d if opcode & 0o300 == 0o300 => self.sign_extend(bus, opcode),
            0x8d if opcode & 0o300 == 0o000 => self.move_to_status(bus, opcode),
            0x8d if opcode & 0o300 == 0o300 => self.move_from_status(bus, opcode),
            0x88 => self.trap(bus, 0o30),
            0x89 => self.trap(bus, 0o34),
            _ => self.trap(bus, VECTOR_RESERVED),
        }
    }

    fn branch(&mut self, opcode: u16) -> u32 {
        let n = self.status & NEGATIVE != 0;
        let z = self.status & ZERO != 0;
        let v = self.status & OVERFLOW != 0;
        let c = self.status & CARRY != 0;
        // Each pair of codes is a condition and its opposite. Bit 8 is set
        // when the branch wants the condition; `BR` has no opposite.
        let condition = match opcode >> 9 {
            0x00 => true,
            0x01 => z,
            0x02 => n != v,
            0x03 => z || n != v,
            0x40 => n,
            0x41 => c || z,
            0x42 => v,
            _ => c,
        };
        if condition == (opcode & 0x100 != 0) {
            let words = (opcode & 0xff ^ 0x80).wrapping_sub(0x80);
            self.registers[PC] = self.registers[PC].wrapping_add(words.wrapping_mul(2));
        }
        timing::BRANCH
    }

    fn call<B: Bus>(&mut self, bus: &mut B, opcode: u16) -> u32 {
        if is_register(opcode) {
            return self.trap(bus, VECTOR_ILLEGAL);
        }
        let target = self.address::<B, false>(bus, opcode);
        let link = index(opcode >> 6);
        self.push(bus, self.registers[link]);
        self.registers[link] = self.registers[PC];
        self.registers[PC] = target;
        timing::CALL[mode(opcode)]
    }

    /// Codes 0 to 377 octal.
    fn control<B: Bus>(&mut self, bus: &mut B, opcode: u16) -> u32 {
        match opcode {
            0o000 => {
                self.halt(bus);
                timing::HALT
            }
            0o001 => {
                self.waiting = true;
                timing::WAIT
            }
            0o002 | 0o006 => self.return_from_interrupt(bus, opcode),
            0o003 => self.trap(bus, 0o14),
            0o004 => self.trap(bus, 0o20),
            0o005 => {
                bus.bus_clear();
                timing::RESET
            }
            0o007 => {
                self.registers[0] = 4;
                timing::PROCESSOR_TYPE
            }
            0o100..=0o107 => self.trap(bus, VECTOR_ILLEGAL),
            0o110..=0o177 => {
                self.registers[PC] = self.address::<B, false>(bus, opcode);
                timing::JUMP[mode(opcode)]
            }
            0o200..=0o207 => {
                let link = index(opcode);
                self.registers[PC] = self.registers[link];
                self.registers[link] = self.pull(bus);
                timing::RETURN
            }
            0o240..=0o277 => {
                let chosen = low(opcode) & CONDITIONS;
                if opcode & 0o20 == 0 {
                    self.status &= !chosen;
                } else {
                    self.status |= chosen;
                }
                timing::CONDITION
            }
            0o300..=0o377 => self.swap_bytes(bus, opcode),
            _ => self.trap(bus, VECTOR_RESERVED),
        }
    }

    /// `RTI`, `RTT` (quirk 8).
    fn return_from_interrupt<B: Bus>(&mut self, bus: &mut B, opcode: u16) -> u32 {
        self.registers[PC] = self.pull(bus);
        self.status = low(self.pull(bus));
        if opcode == 0o006 {
            self.cancel_trace();
            return timing::RETURN_FROM_TRACE;
        }
        if self.status & TRACE != 0 {
            self.request_trace();
        }
        timing::RETURN_FROM_INTERRUPT
    }

    fn swap_bytes<B: Bus>(&mut self, bus: &mut B, opcode: u16) -> u32 {
        let place = self.place::<B, false>(bus, opcode);
        self.modify::<B, false>(bus, opcode, place, |cpu, old| {
            let result = old.swap_bytes();
            cpu.set_conditions::<true>(result & 0xff, 0);
            result
        });
        timing::SINGLE[mode(opcode)]
    }

    /// The one-operand group, `CLR` to `ASL`.
    fn single<B: Bus, const BYTE: bool>(&mut self, bus: &mut B, opcode: u16) -> u32 {
        let operation = opcode >> 6 & 0o77;
        if operation == 0o57 {
            let value = self.operand::<B, BYTE>(bus, opcode);
            self.set_conditions::<BYTE>(value, 0);
            return timing::TEST[mode(opcode)];
        }
        let place = self.place::<B, BYTE>(bus, opcode);
        self.modify::<B, BYTE>(bus, opcode, place, |cpu, old| {
            let (result, rest) = single_result::<BYTE>(operation, old, cpu.status & CARRY);
            cpu.set_conditions::<BYTE>(result, rest);
            result
        });
        timing::SINGLE[mode(opcode)]
    }

    /// `SXT`. Only Z and V change.
    fn sign_extend<B: Bus>(&mut self, bus: &mut B, opcode: u16) -> u32 {
        let place = self.place::<B, false>(bus, opcode);
        self.modify::<B, false>(bus, opcode, place, |cpu, _| {
            let result = if cpu.status & NEGATIVE != 0 {
                0xffff
            } else {
                0
            };
            cpu.set_conditions::<false>(result, cpu.status & CARRY);
            result
        });
        timing::SINGLE[mode(opcode)]
    }

    fn move_to_status<B: Bus>(&mut self, bus: &mut B, opcode: u16) -> u32 {
        let value = low(self.operand::<B, true>(bus, opcode));
        self.status = value & !TRACE | self.status & TRACE;
        timing::MOVE_TO_STATUS[mode(opcode)]
    }

    fn move_from_status<B: Bus>(&mut self, bus: &mut B, opcode: u16) -> u32 {
        let value = u16::from(self.status);
        match self.place::<B, true>(bus, opcode) {
            None => {
                let high = if value & 0x80 != 0 { 0xff00 } else { 0 };
                self.registers[index(opcode)] = value | high;
            }
            Some(address) => {
                bus.read_ahead(address & !1);
                Self::store::<B, true>(bus, address, value);
            }
        }
        self.set_conditions::<true>(value, self.status & CARRY);
        timing::SINGLE[mode(opcode)]
    }
}

/// Result of a one-operand instruction, with its V and C.
#[inline]
fn single_result<const BYTE: bool>(operation: u16, old: u16, carry: u8) -> (u16, u8) {
    let all = mask::<BYTE>();
    let top = sign::<BYTE>();
    let extra = u16::from(carry);
    let shifted = |result: u16, out: bool| {
        let overflow = (result & top != 0) != out;
        (result, when(overflow, OVERFLOW) | when(out, CARRY))
    };
    match operation {
        0o50 => (0, 0),
        0o51 => (!old & all, CARRY),
        0o52 => (
            old.wrapping_add(1) & all,
            carry | when(old == top - 1, OVERFLOW),
        ),
        0o53 => (
            old.wrapping_sub(1) & all,
            carry | when(old == top, OVERFLOW),
        ),
        0o54 => {
            let result = old.wrapping_neg() & all;
            let overflow = when(result == top, OVERFLOW);
            (result, overflow | when(result != 0, CARRY))
        }
        0o55 => {
            let overflow = when(extra != 0 && old == top - 1, OVERFLOW);
            let out = when(extra != 0 && old == all, CARRY);
            (old.wrapping_add(extra) & all, overflow | out)
        }
        0o56 => {
            let out = when(extra != 0 && old == 0, CARRY);
            let overflow = when(old == top, OVERFLOW);
            (old.wrapping_sub(extra) & all, overflow | out)
        }
        0o60 => shifted(old >> 1 | (extra * top), old & 1 != 0),
        0o61 => shifted((old << 1 | extra) & all, old & top != 0),
        0o62 => shifted(old >> 1 | old & top, old & 1 != 0),
        _ => shifted(old << 1 & all, old & top != 0),
    }
}
