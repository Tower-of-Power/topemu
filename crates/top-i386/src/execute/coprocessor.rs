// SPDX-License-Identifier: MPL-2.0
//! `WAIT` and the coprocessor escapes, on a board without a coprocessor.
//!
//! 1. **`WAIT`** \[2, table 2.6]: exception 7 when `MP` and `TS` are both set.
//! 2. **Escapes** \[2, table 2.6]: exception 7 when `EM` or `TS` is set,
//!    whatever `MP` is. The exception comes before the check of a memory
//!    operand, and in every mode and at every level.
//! 3. **No coprocessor** \[2, 5.1 and 7.1]: resistors inside the processor
//!    keep `BUSY#`, `ERROR#` and `PEREQ` inactive when nothing drives them. So
//!    an untrapped `WAIT` ends at once, no escape waits or raises exception
//!    16, and no operand moves between memory and the coprocessor: that takes
//!    a request on `PEREQ`. A program that looks for a coprocessor with
//!    `FNSTSW` or `FNSTCW` finds its memory unchanged.
//! 4. **`FNSTSW AX`** reads the operand port `8000FCh` into `AX` (`inferred`,
//!    U-4730), so the board decides what an absent coprocessor answers. The
//!    data sheet allows the instruction in such a test.
//!
//! Not modelled: the write of the opcode to port `8000F8h` \[2, 5.7], because
//! nothing listens there, and the limit check of the memory operand of an
//! untrapped escape (U-4730).
//!
//! \[2] Intel, *Intel386 SX Microprocessor*, 240187-008.

use top_x86::Width;

use super::{Checked, Execution};
use crate::access::Fault;
use crate::bus::Bus;
use crate::decode::Place;
use crate::exception::Exception;
use crate::regs::{CR0_EM, CR0_MP, CR0_TS, gpr};

/// Port through which operands go to and from the coprocessor.
const OPERAND_PORT: u32 = 0x0080_00fc;

const WAIT: u8 = 0x9b;

impl<B: Bus> Execution<'_, '_, B> {
    pub(super) fn coprocessor(&mut self) -> Checked<()> {
        let opcode = self.instruction.opcode;
        let cr0 = self.registers.cr0;
        let trapped = if opcode == WAIT {
            cr0 & CR0_MP != 0 && cr0 & CR0_TS != 0
        } else {
            cr0 & (CR0_EM | CR0_TS) != 0
        };
        if trapped {
            return Err(Fault::new(Exception::CoprocessorNotAvailable).into());
        }
        // FNSTSW AX is DF E0.
        let register = self.instruction.modrm.map(|modrm| modrm.place) == Some(Place::Register(0));
        if opcode == 0xdf && self.field() == 4 && register {
            let status = self.port.input(OPERAND_PORT, Width::Word);
            self.registers
                .set_general(gpr::EAX as u8, Width::Word, status);
        }
        self.advance();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
