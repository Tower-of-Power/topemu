// SPDX-License-Identifier: MPL-2.0
//! Program-control instruction sequencing on the MC68EC020 instruction and
//! data paths.
//!
//! # Operand fields
//!
//! ```text
//! BRA     0110 0000 d8:8      [; d16 if d8=$00 | d32 if d8=$FF]
//! BSR     0110 0001 d8:8      [; d16 if d8=$00 | d32 if d8=$FF]
//! Bcc     0110 cc:4 d8:8      [; d16 if d8=$00 | d32 if d8=$FF]  (cc = 2..15)
//! DBcc    0101 cc:4 1100 1 Dn:3;  word 1: d16
//! Scc     0101 cc:4 11 EA:6
//! JMP     0100 1110 11 EA:6
//! JSR     0100 1110 10 EA:6
//! RTS     0100 1110 0111 0101
//! RTR     0100 1110 0111 0111
//! RTD     0100 1110 0111 0100;  word 1: d16
//! LINK.W  0100 1110 0101 0 An:3;  word 1: d16
//! LINK.L  0100 1000 0000 1 An:3;  words 1..2: d32
//! UNLK    0100 1110 0101 1 An:3
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. `BRA`, `BSR` and `Bcc` add the sign-extended 8-, 16- or 32-bit
//!    displacement to `instruction_pc + 2`. Only a taken transfer discards
//!    the queued instruction pipe and qualifies `SR.T0` change-of-flow
//!    trace — even when the taken target equals the fall-through PC. An
//!    untaken `Bcc` keeps the prefetched words and never faults on an odd
//!    displacement. `BSR` pushes the post-extension PC (`+2`, `+4` or `+6`)
//!    in `DATA` space before transferring control. (Official \[1] §6.1.7,
//!    table 6-2 and \[2] pp. 4-22, 4-58, 4-60.)
//! 2. `DBcc` tests `cc` first; when true it falls through to
//!    `instruction_pc + 4` without decrementing `Dn`. When false it
//!    decrements only bits `15..0` of `Dn`, preserves bits `31..16`, and
//!    branches to `instruction_pc + 2 + sign_ext(d16)` unless the new low
//!    word is `$FFFF`. Neither fall-through path flushes the pipe, triggers
//!    `SR.T0`, or faults on an odd displacement. (Official \[2] p. 4-89.)
//! 3. `Scc` writes `$FF` (condition true) or `$00` (condition false) to a
//!    data-alterable byte operand without modifying `CCR`. On `Dn`, only
//!    bits `7..0` change. On memory, the 68020 writes one byte in `DATA`
//!    space with no dummy read, and `(A7)+` / `-(A7)` step by two.
//!    (Official \[1] §8.2.11 and \[2] §§2.2.4–2.2.5, p. 4-172.)
//! 4. `JMP` and `JSR` accept only control addressing modes (`(An)`,
//!    `(d16,An)`, brief/full `(d8,An,Xn)`, `(xxx).W`, `(xxx).L`, `(d16,PC)`
//!    and brief/full `(d8,PC,Xn)`). Non-indirect modes issue no operand
//!    reads; memory-indirect modes read the 32-bit pointer in `PROGRAM`
//!    space for PC-relative modes and `DATA` space otherwise. `JSR`
//!    evaluates its effective address before pushing the full
//!    post-extension PC onto `(A7)`. (Official \[1] §8.2.5, §8.2.16 and
//!    \[2] pp. 4-105–4-106.)
//! 5. `RTS` pops a 32-bit PC from `(A7)+`. `RTR` pops a 16-bit word into
//!    `CCR` (bits `4..0` only, leaving `SR` bits `15..8` and `7..5`
//!    untouched) and then pops the 32-bit PC (`A7` advances by 6). `RTD`
//!    pops the 32-bit PC first and then adds the sign-extended 16-bit
//!    displacement to `A7`. All three read in `DATA` space, flush the pipe
//!    and qualify `SR.T0`. (Official \[2] pp. 4-166–4-169.)
//! 6. `LINK.W` and `LINK.L` push `An` to `A7 - 4` in `DATA` space, copy
//!    `A7 - 4` into `An`, and add the signed 16- or 32-bit displacement to
//!    `A7`; for `An = A7`, this implementation samples the pre-decrement
//!    `A7` (`U-4975`). `UNLK` reads the saved long from `(An)` in `DATA`
//!    space, sets `A7 = An + 4` and loads `An` with the popped value (so
//!    `UNLK A7` replaces `A7` directly with the popped value). Neither
//!    instruction modifies `CCR` or qualifies `SR.T0`. (Official \[2]
//!    pp. 4-109, 4-194.)
//! 7. A taken control transfer to an odd target address completes all stack
//!    and register side effects (`BSR`/`JSR` push, `DBcc` decrement,
//!    `RTS`/`RTR`/`RTD` pops, `RTR` `CCR` load, `RTD` displacement) and
//!    then takes the address error exception (vector 3, format `$A`, SSW
//!    `$3000`, saved PC = odd target) before issuing any target fetch and
//!    without taking a trace exception. (Official \[1] §§6.1.2–6.1.3,
//!    p. 6-6, §6.2.1, pp. 6-21–6-22 and table 6-5, p. 6-27.)
//!
//! # Known unknowns
//!
//! `U-4975` covers program-control instruction clock counts, pipeline
//! refill / Jump-EA overlap tails, and silicon verification of the value
//! pushed by `LINK A7`. `U-4908` covers overlap and Chip RAM waits. Bus
//! errors during data transfers and fault recovery belong to C-17.
//!
//! # References
//!
//! - \[1] Motorola, *MC68020 / MC68EC020 Microprocessors User's Manual*,
//!   M68020UM/AD Rev. 2.
//! - \[2] Motorola, *M68000 Family Programmer's Reference Manual*,
//!   M68000PM/AD Rev. 1.

use super::{
    BusUnit, Cpu, EXECUTE, JUMP_AFTER_PUSH, Mnemonic, PLACE_UNSUPPORTED, READ_DESTINATION,
    READ_OPERAND, Size, low_word,
};
use crate::bus::Pipe;
use crate::exception::{Frame, Vector};
use crate::exec_control::{self, ControlOutcome};

impl Cpu {
    pub(super) fn control(&mut self, op: u16, mnemonic: Mnemonic) {
        let [_, high, low, ..] = self.sequencer.words;
        let disp = i16::from_be_bytes(high.to_be_bytes());
        let start = self.pending.instruction_address;
        let step = self.sequencer.mode_field;
        let space = BusUnit::data_space(&self.registers);
        match mnemonic {
            Mnemonic::Bsr | Mnemonic::Jsr if step == JUMP_AFTER_PUSH => {
                self.jump(self.sequencer.address);
            }
            Mnemonic::Bra | Mnemonic::Bsr | Mnemonic::Bcc if step == EXECUTE => {
                let target = exec_control::decode_branch_displacement(op, Some(high), Some(low))
                    .and_then(|offset| {
                        exec_control::branch_target(mnemonic, op, start, offset, self.registers.sr)
                    });
                match target {
                    Ok(Some(pc)) if mnemonic == Mnemonic::Bsr => self.call(pc),
                    Ok(Some(pc)) => self.jump(pc),
                    Ok(None) => self.retire(),
                    Err(_) => self.sequencer.place = PLACE_UNSUPPORTED,
                }
            }
            Mnemonic::Dbcc if step == EXECUTE => {
                if let Some(pc) = exec_control::dbcc_target(op, start, disp, &mut self.registers) {
                    self.jump(pc);
                } else {
                    self.retire();
                }
            }
            Mnemonic::Scc if step == EXECUTE => self.set_condition(op),
            Mnemonic::Jmp if step == EXECUTE => self.jump(self.sequencer.address),
            Mnemonic::Jsr if step == EXECUTE => self.call(self.sequencer.address),
            Mnemonic::Rtr if step == EXECUTE => {
                self.read_operand(self.registers.a[7], Size::Word, space, READ_OPERAND);
            }
            Mnemonic::Rtr if step == READ_OPERAND => {
                self.registers.set_ccr(low_word(self.sequencer.operand));
                self.registers.a[7] = self.registers.a[7].wrapping_add(2);
                self.read_operand(self.registers.a[7], Size::Long, space, READ_DESTINATION);
            }
            Mnemonic::Rts | Mnemonic::Rtd if step == EXECUTE => {
                self.read_operand(self.registers.a[7], Size::Long, space, READ_OPERAND);
            }
            Mnemonic::Rts | Mnemonic::Rtd if step == READ_OPERAND => {
                let extra = if mnemonic == Mnemonic::Rtd {
                    i32::from(disp)
                } else {
                    0
                };
                self.registers.a[7] = self.registers.a[7].wrapping_add_signed(4 + extra);
                self.jump(self.sequencer.operand);
            }
            Mnemonic::Rtr if step == READ_DESTINATION => {
                self.registers.a[7] = self.registers.a[7].wrapping_add(4);
                self.jump(self.sequencer.operand);
            }
            Mnemonic::Link | Mnemonic::LinkLong if step == EXECUTE => {
                let offset = if mnemonic == Mnemonic::LinkLong {
                    let [a, b] = high.to_be_bytes();
                    let [c, d] = low.to_be_bytes();
                    i32::from_be_bytes([a, b, c, d])
                } else {
                    i32::from(disp)
                };
                let (sp, saved) = exec_control::link_frame(&mut self.registers, op, offset);
                self.write_operand(sp, Size::Long, saved);
            }
            Mnemonic::Unlk if step == EXECUTE => {
                let frame = self.registers.a[usize::from(op & 7)];
                self.read_operand(frame, Size::Long, space, READ_OPERAND);
            }
            Mnemonic::Unlk if step == READ_OPERAND => {
                exec_control::unlink_frame(&mut self.registers, op, self.sequencer.operand);
                self.retire();
            }
            _ => self.sequencer.place = PLACE_UNSUPPORTED,
        }
    }

    fn call(&mut self, target: u32) {
        self.sequencer.address = target;
        let sp = self.registers.a[7].wrapping_sub(4);
        self.registers.a[7] = sp;
        self.write_then(sp, Size::Long, self.registers.pc, JUMP_AFTER_PUSH);
    }

    pub(super) fn jump(&mut self, target: u32) {
        let start = self.pending.instruction_address;
        match exec_control::set_pc_checked(&mut self.registers, target, start) {
            ControlOutcome::Ok => {
                self.bus.pipe = Pipe::empty(target);
                self.trace_flow();
                self.retire();
            }
            ControlOutcome::AddressError { .. } => {
                self.take_exception(Vector::ADDRESS_ERROR, Frame::ShortBusFault, target, start);
            }
        }
    }

    fn set_condition(&mut self, op: u16) {
        let mut write = None;
        let result = exec_control::execute_scc(
            op,
            self.registers.pc,
            self.target(op),
            &mut self.registers,
            |address, byte| write = Some((address, byte)),
        );
        if result.is_err() {
            self.sequencer.place = PLACE_UNSUPPORTED;
        } else if let Some((address, byte)) = write {
            self.write_operand(address, Size::Byte, u32::from(byte));
        } else {
            self.retire();
        }
    }
}
