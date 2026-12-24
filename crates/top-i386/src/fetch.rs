// SPDX-License-Identifier: MPL-2.0
//! Instruction fetch through the code segment.
//!
//! # Rules
//!
//! 1. Each instruction byte must be inside the limit of `CS`, else exception
//!    13 \[1, 9.8.13]. The check is per byte, so an instruction that ends at
//!    the limit runs. The offset does not wrap after `FFFF_FFFFh`: like a data
//!    operand, an instruction that needs more bytes faults (`inferred`).
//! 2. An undefined encoding raises exception 6. An instruction of more than
//!    15 bytes raises exception 13 with error code 0 \[1, 9.8.13].
//! 3. A page fault comes at the first byte that is in the page, so an
//!    instruction that ends before it runs \[2, p. 19]. The reads of the page
//!    tables are data cycles and take their clocks.
//! 4. The bus delivers code in aligned words \[2, p. 80].
//!
//! # Not modelled yet
//!
//! The 16-byte prefetch queue comes with its own ticket. Until then each
//! instruction reads its words from memory when it starts, and these reads
//! take no clocks. A store into the next bytes of code is therefore visible at
//! once.

use crate::access::{Fault, Intent, Port};
use crate::bus::Bus;
use crate::decode::{Instruction, Source, Stop, decode};
use crate::exception::Exception;
use crate::paging::Access;
use crate::regs::{Registers, Seg};
use crate::translate::{Tlb, translate};

/// Instruction bytes from `CS:EIP` on.
struct Code<'r, 'p, 'b, B: Bus> {
    registers: &'r mut Registers,
    tlb: &'r mut Tlb,
    port: &'p mut Port<'b, B>,
    /// Offset of the next byte; nothing after the last offset.
    offset: Option<u32>,
    /// Linear address and content of the last word read.
    word: Option<(u32, u32)>,
}

impl<B: Bus> Source for Code<'_, '_, '_, B> {
    type Fault = Fault;

    fn next(&mut self) -> Result<u8, Fault> {
        let offset = self
            .offset
            .ok_or(Fault::new(Exception::GeneralProtection))?;
        let address = self.registers.linear(Seg::Cs, offset, 1, Intent::Execute)?;
        let start = address & !1;
        let word = match self.word {
            Some((at, word)) if at == start => word,
            _ => {
                let access = Access {
                    write: false,
                    user: self.registers.cpl() == 3,
                };
                let at = translate(self.registers, self.tlb, self.port, address, 1, access)?;
                self.port.fetch(at)
            }
        };
        self.word = Some((start, word));
        self.offset = offset.checked_add(1);
        Ok((word >> (8 * (address & 1))) as u8)
    }
}

/// Fetch and decode the instruction at `CS:EIP`. No register changes but `CR2`,
/// by a page fault.
///
/// # Errors
///
/// The exception to raise with the address of this instruction.
pub fn fetch<B: Bus>(
    registers: &mut Registers,
    tlb: &mut Tlb,
    port: &mut Port<'_, B>,
) -> Result<Instruction, Fault> {
    let offset = Some(registers.eip);
    let big = registers.seg[Seg::Cs as usize].big;
    let mut code = Code {
        registers,
        tlb,
        port,
        offset,
        word: None,
    };
    decode(&mut code, big).map_err(|stop| match stop {
        Stop::Undefined => Fault::new(Exception::InvalidOpcode),
        Stop::TooLong => Fault::new(Exception::GeneralProtection),
        Stop::Fetch(fault) => fault,
    })
}

#[cfg(test)]
mod tests;
