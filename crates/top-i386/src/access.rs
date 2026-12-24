// SPDX-License-Identifier: MPL-2.0
//! Memory access through the segment registers.
//!
//! An operand passes three steps: the segment check, the linear address, and
//! the bus cycles at the physical address. Paging sits between the last two
//! and is not here yet, so [`Port`] takes physical addresses.
//!
//! # Rules
//!
//! 1. **Checks** \[1, 6.3.1]: outside real mode an access also needs the right
//!    type. A write needs a writable data segment; a data read needs any
//!    segment except execute-only code. An empty hidden part, as a null
//!    selector leaves it, allows nothing.
//! 2. **Faults** \[1, 9.8]: exception 12 through `SS`, else 13, both with error
//!    code 0. Real mode raises the same vectors \[1, 14.1] and pushes no code.
//! 3. **Real-mode loads** change the selector and the base. The limit stays:
//!    \[1, 14.5] tells programs to load 64 KiB limits before they leave
//!    protected mode. The same section says that
//!    the far jump after the switch sets the access rights of `CS`. That
//!    the limit, the access byte of the other registers and the D/B bits
//!    stay is `inferred`. The first load of `CS` ends the state after reset, in which
//!    the base is `FFFF0000h`.
//! 4. **Physical addresses** have 24 bits on the SX \[2]. The sum of base and
//!    offset does not wrap at 1 MiB \[1, 14.1]; a gate on address line 20 is
//!    the board's.
//! 5. **Clocks**: a bus cycle takes two clocks \[2, 5.4] plus the board's wait
//!    clocks. [`Port`] counts both, so each cycle tells the board how far into
//!    the instruction it is. Clocks without a bus cycle come from
//!    [`Port::idle`].

use top_x86::Width;

use crate::bus::{Bus, Purpose, cycles};
use crate::descriptor::Kind;
use crate::exception::Exception;
use crate::regs::{ADDRESS_MASK, Mode, REAL_ACCESS, Registers, Seg, Segment};

/// Clocks of a bus cycle without wait states.
pub const CYCLE_CLOCKS: u32 = 2;

/// An exception that an instruction raises.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    /// Which exception.
    pub exception: Exception,
    /// Error code, for the exceptions that have one in protected mode.
    pub code: u16,
}

impl Fault {
    /// A fault with error code 0.
    #[must_use]
    pub const fn new(exception: Exception) -> Self {
        Self { exception, code: 0 }
    }
}

/// What an instruction does with an operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    /// Fetch instruction bytes.
    Execute,
    /// Read data.
    Read,
    /// Write data, or read it to write it back.
    Write,
}

impl Segment {
    /// Whether the type of the segment allows the access.
    #[must_use]
    pub const fn allows(&self, intent: Intent) -> bool {
        match (self.kind(), intent) {
            // `CS` holds a data type after a switch from real mode. The type
            // was checked when the register was loaded, not at each fetch.
            (_, Intent::Execute) => true,
            (Kind::Data { .. }, Intent::Read) => true,
            (Kind::Data { writable, .. }, Intent::Write) => writable,
            (Kind::Code { readable, .. }, Intent::Read) => readable,
            _ => false,
        }
    }
}

impl Registers {
    /// Linear address of an operand of `bytes` bytes (at least 1), after the
    /// segment check.
    ///
    /// # Errors
    ///
    /// Exception 12 for `SS` and 13 for the other segments.
    pub const fn linear(
        &self,
        seg: Seg,
        offset: u32,
        bytes: u32,
        intent: Intent,
    ) -> Result<u32, Fault> {
        let segment = &self.seg[seg as usize];
        let typed = matches!(self.mode(), Mode::Real) || segment.allows(intent);
        if typed && segment.contains(offset, bytes) {
            return Ok(segment.base.wrapping_add(offset));
        }
        Err(Fault::new(match seg {
            Seg::Ss => Exception::Stack,
            _ => Exception::GeneralProtection,
        }))
    }

    /// Load a segment register as real mode does.
    pub const fn load_real(&mut self, seg: Seg, selector: u16) {
        let segment = &mut self.seg[seg as usize];
        segment.selector = selector;
        segment.base = (selector as u32) << 4;
        if matches!(seg, Seg::Cs) {
            segment.access = REAL_ACCESS;
        }
    }

    /// General register or part of one, by its 3-bit field. The value is
    /// zero-extended.
    #[must_use]
    pub const fn general(&self, field: u8, width: Width) -> u32 {
        match width {
            Width::Byte => self.byte(field) as u32,
            Width::Word | Width::Dword => self.gpr[(field & 7) as usize] & width.mask(),
        }
    }

    /// Write a general register or part of one; the other bits stay.
    pub const fn set_general(&mut self, field: u8, width: Width, value: u32) {
        let index = (field & 7) as usize;
        match width {
            Width::Byte => self.set_byte(field, value as u8),
            Width::Word => self.set_word(index, value as u16),
            Width::Dword => self.gpr[index] = value,
        }
    }
}

/// The bus during one instruction.
#[derive(Debug)]
pub struct Port<'a, B: Bus> {
    bus: &'a mut B,
    clock: u32,
    waits: u32,
}

impl<'a, B: Bus> Port<'a, B> {
    /// Start an instruction.
    pub const fn new(bus: &'a mut B) -> Self {
        Self {
            bus,
            clock: 0,
            waits: 0,
        }
    }

    /// Clocks since the instruction started.
    #[must_use]
    pub const fn clock(&self) -> u32 {
        self.clock
    }

    /// The part of [`Self::clock`] that the board added.
    #[must_use]
    pub const fn waits(&self) -> u32 {
        self.waits
    }

    /// Let clocks pass without a bus cycle.
    pub const fn idle(&mut self, clocks: u32) {
        self.clock += clocks;
    }

    const fn finish(&mut self, wait: u32) {
        self.clock += CYCLE_CLOCKS + wait;
        self.waits += wait;
    }

    /// Read an operand at a physical address.
    pub fn read(&mut self, address: u32, width: Width, purpose: Purpose) -> u32 {
        let mut value = 0;
        for cycle in cycles(address, width.bytes()) {
            let at = cycle.address & ADDRESS_MASK;
            let reply = self.bus.read(at, cycle.word, purpose, self.clock);
            self.finish(reply.wait);
            let part = if cycle.word { 0xffff } else { 0xff } & u32::from(reply.value);
            value |= part << (8 * cycle.address.wrapping_sub(address));
        }
        value
    }

    /// Write an operand at a physical address.
    pub fn write(&mut self, address: u32, value: u32, width: Width, purpose: Purpose) {
        for cycle in cycles(address, width.bytes()) {
            let at = cycle.address & ADDRESS_MASK;
            let part = value >> (8 * cycle.address.wrapping_sub(address));
            let part = part as u16 & if cycle.word { 0xffff } else { 0xff };
            let wait = self.bus.write(at, part, cycle.word, purpose, self.clock);
            self.finish(wait);
        }
    }
}

#[cfg(test)]
mod tests;
