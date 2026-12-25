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
//! 5. The bytes come from the prefetch queue, whose rules are in
//!    `prefetch.rs`. The limit counts when the decoder takes a byte, not when
//!    the queue fetches it.
//!
//! A [`Port`] that no [`crate::Cpu`] has given a queue reads the words from
//! memory when the instruction starts, in no time.

use crate::access::{Fault, Intent, Port, Span};
use crate::bus::Bus;
use crate::decode::{Instruction, Source, Stop, decode};
use crate::exception::Exception;
use crate::paging::{Access, FRAME, physical};
use crate::prefetch::{LEAD_ENTRY, Queue, Window};
use crate::regs::{CR0_PG, Registers, Seg};
use crate::translate::{Tlb, translate};

/// Instruction bytes from `CS:EIP` on.
struct Code<'r, 'p, 'b, B: Bus> {
    registers: &'r mut Registers,
    tlb: &'r mut Tlb,
    port: &'p mut Port<'b, B>,
    /// Offset of the next byte; nothing after the last offset.
    offset: Option<u32>,
    /// Linear address of the last byte.
    last: u32,
    /// Linear address and content of the last word read without a queue.
    word: Option<(u32, u32)>,
    /// The bytes were decoded for an earlier element of a repeated string.
    again: bool,
}

impl<B: Bus> Code<'_, '_, '_, B> {
    /// Byte at a linear address inside the limit.
    fn byte(&mut self, address: u32) -> Result<u8, Fault> {
        if let Some(byte) = self.port.queue.as_ref().and_then(|q| q.byte::<B>(address)) {
            return Ok(byte);
        }
        let start = address & !1;
        let word = match self.word {
            Some((at, word)) if at == start => word,
            _ => {
                self.port.decoded();
                let access = Access {
                    write: false,
                    user: self.registers.cpl() == 3,
                };
                let at = translate(self.registers, self.tlb, self.port, address, 1, access)?;
                if self.port.queue.is_some() {
                    aim(self.registers, self.tlb, self.port);
                    self.port.supply();
                    let queue = self.port.queue.as_ref();
                    return Ok(queue.and_then(|q| q.byte::<B>(address)).unwrap_or_default());
                }
                self.port.fetch(at)
            }
        };
        self.word = Some((start, word));
        Ok((word >> (8 * (address & 1))) as u8)
    }
}

impl<B: Bus> Source for Code<'_, '_, '_, B> {
    type Fault = Fault;

    fn next(&mut self) -> Result<u8, Fault> {
        let offset = self
            .offset
            .ok_or(Fault::new(Exception::GeneralProtection))?;
        let address = self.registers.linear(Seg::Cs, offset, 1, Intent::Execute)?;
        let byte = self.byte(address)?;
        self.last = address;
        self.offset = offset.checked_add(1);
        Ok(byte)
    }

    fn component(&mut self) {
        if let Some(queue) = &mut self.port.queue
            && !self.again
        {
            queue.component(self.last);
        }
    }
}

/// Bytes that the queue can fetch in one instruction, at most.
const AHEAD: u32 = 32;

/// Tell the queue which code it may fetch from its next address on: up to the
/// limit of `CS`, and in pages whose translation is in the cache.
fn aim<B: Bus>(registers: &Registers, tlb: &Tlb, port: &mut Port<'_, B>) {
    let Some(queue) = &port.queue else {
        return;
    };
    let start = queue.next();
    let segment = &registers.seg[Seg::Cs as usize];
    // The limit counts from the instruction, which is inside: the next fetch can
    // be past the last address. The first unit after a transfer can start before
    // its target.
    let head = queue.head();
    let skipped = head.wrapping_sub(start);
    let (skipped, ahead) = if skipped < B::FETCH_UNIT {
        (skipped, 0)
    } else {
        (0, start.wrapping_sub(head))
    };
    let inside = match segment.limit.checked_sub(head.wrapping_sub(segment.base)) {
        Some(rest) => (rest.saturating_add(1).saturating_add(skipped)).saturating_sub(ahead),
        None => 0,
    };
    let (span, mapped) = if registers.cr0 & CR0_PG == 0 {
        (start.into(), u32::MAX)
    } else {
        let user = registers.cpl() == 3;
        let rest = FRAME.wrapping_neg() - (start & !FRAME);
        let first = tlb.peek(start, user).map(|frame| physical(frame, start));
        let second = || tlb.peek(start.wrapping_add(rest), user);
        match first {
            None => (start.into(), 0),
            Some(first) if rest >= AHEAD => (first.into(), rest),
            Some(first) => match second() {
                None => (first.into(), rest),
                Some(second) => (Span::new(first, second), u32::MAX),
            },
        }
    };
    port.window = Window {
        start,
        length: inside.min(mapped),
        span,
    };
}

/// Empty the queue and go on at `CS:EIP`, `lead` clocks before now.
pub(crate) fn restart<B: Bus>(registers: &Registers, tlb: &Tlb, port: &mut Port<'_, B>, lead: u32) {
    port.restart(registers.code(), lead);
    aim(registers, tlb, port);
    if lead == LEAD_ENTRY {
        port.supply_one();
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
    let start = registers.code();
    // Somebody else than the processor may have changed `CS:EIP`.
    if port.queue.as_ref().is_some_and(|q| q.head() != start) {
        port.restart(start, 0);
    }
    aim(registers, tlb, port);
    let again = port.queue.as_ref().is_some_and(Queue::repeats);
    let offset = Some(registers.eip);
    let big = registers.seg[Seg::Cs as usize].big;
    let mut code = Code {
        registers,
        tlb,
        port,
        offset,
        last: 0,
        word: None,
        again,
    };
    decode(&mut code, big).map_err(|stop| {
        port.decoded();
        match stop {
            Stop::Undefined => Fault::new(Exception::InvalidOpcode),
            Stop::TooLong => Fault::new(Exception::GeneralProtection),
            Stop::Fetch(fault) => fault,
        }
    })
}

#[cfg(test)]
mod tests;
