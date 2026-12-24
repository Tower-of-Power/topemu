// SPDX-License-Identifier: MPL-2.0
//! Memory access through the segment registers.
//!
//! An operand passes three steps: the segment check, the linear address, and
//! the bus cycles at the physical address. Paging sits between the last two
//! and is not here yet, so [`Port`] takes physical addresses.
//!
//! # Rules
//!
//! 1. **Checks** \[1, 6.3.1]: an access must fit the limit and have the right
//!    type. A write needs a writable data segment; a data read needs any
//!    segment except execute-only code. An empty hidden part, as a null
//!    selector leaves it, allows nothing. Real mode makes the same checks on
//!    the same hidden parts \[6]; its usual values allow everything below
//!    64 KiB.
//! 2. **Faults** \[1, 9.8]: exception 12 through `SS`, else 13, both with error
//!    code 0. Real mode raises the same vectors \[1, 14.1] and pushes no code.
//! 3. **Real-mode loads** change the selector and the base only \[6]. A far
//!    jump also sets the access rights of `CS` \[1, 14.5]; a program restores
//!    its limit before it leaves protected mode \[6]. That the D/B bits stay
//!    is `inferred`. The first load of `CS` ends the state after reset, in
//!    which the base is `FFFF0000h`.
//! 4. **Physical addresses** have 24 bits on the SX \[2]. The sum of base and
//!    offset does not wrap at 1 MiB \[1, 14.1]; a gate on address line 20 is
//!    the board's.
//! 5. **Clocks**: a bus cycle takes two clocks \[2, 5.4] plus the board's wait
//!    clocks. [`Port`] counts both, so each cycle tells the board how far into
//!    the instruction it is. Clocks without a bus cycle come from
//!    [`Port::idle`].
//! 6. **Bus holds** \[2, 5.1, HOLD latencies]: the processor gives the bus
//!    away between operands, not between the cycles of one operand, and not
//!    inside a locked sequence. [`Port`] tells the board through
//!    [`Bus::hold_allowed`].
//! 7. **Ports**: an I/O operand is cut into cycles as a memory operand is. One
//!    that runs past port `FFFFh` does not wrap: the 386EX puts `10000h` and
//!    up on its address pins (`single-source (SingleStepTests)`).
//!
//! [`Port::read`] and [`Port::write`] need an operand that is contiguous in
//! physical memory. With paging on, an operand that crosses a page has two
//! frames: the paging ticket translates and checks both before the first
//! cycle, and adds the transfer for them here.

use top_x86::Width;

use crate::bus::{Bus, Purpose, cycles};
use crate::descriptor::Kind;
use crate::exception::Exception;
use crate::regs::{ADDRESS_MASK, REAL_ACCESS, Registers, Seg, Segment, gpr};

/// Clocks of a bus cycle without wait states.
pub const CYCLE_CLOCKS: u32 = 2;

/// Clocks between the two cycles of an interrupt acknowledge \[2, 5.4].
const ACKNOWLEDGE_IDLE: u32 = 4;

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
            // `CS` has a data type in real mode, and keeps it after the switch
            // to protected mode until the first far jump.
            (Kind::Code { .. } | Kind::Data { .. }, Intent::Execute) => true,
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
        if segment.allows(intent) && segment.contains(offset, bytes) {
            return Ok(segment.base.wrapping_add(offset));
        }
        Err(Fault::new(match seg {
            Seg::Ss => Exception::Stack,
            _ => Exception::GeneralProtection,
        }))
    }

    /// The segment register that a load gives in real mode.
    #[must_use]
    pub const fn real_segment(&self, seg: Seg, selector: u16) -> Segment {
        let mut segment = self.seg[seg as usize];
        segment.selector = selector;
        segment.base = (selector as u32) << 4;
        if matches!(seg, Seg::Cs) {
            segment.access = REAL_ACCESS;
        }
        segment
    }

    /// Load a segment register as real mode does.
    pub const fn load_real(&mut self, seg: Seg, selector: u16) {
        self.seg[seg as usize] = self.real_segment(seg, selector);
    }

    /// Bits of the stack pointer in use: `ESP` or `SP`, by the B bit of `SS`.
    #[must_use]
    pub const fn stack_mask(&self) -> u32 {
        if self.seg[Seg::Ss as usize].big {
            u32::MAX
        } else {
            0xffff
        }
    }

    /// Stack pointer as an offset in `SS`.
    #[must_use]
    pub const fn stack_pointer(&self) -> u32 {
        self.gpr[gpr::ESP] & self.stack_mask()
    }

    /// Change the part of the stack pointer that is in use.
    pub const fn set_stack_pointer(&mut self, pointer: u32) {
        let mask = self.stack_mask();
        self.gpr[gpr::ESP] = (self.gpr[gpr::ESP] & !mask) | (pointer & mask);
    }

    /// Check the slot that a push from `pointer` writes. Returns its linear
    /// address and the stack pointer after the push.
    ///
    /// # Errors
    ///
    /// Exception 12.
    pub fn push_slot(&self, pointer: u32, width: Width) -> Result<(u32, u32), Fault> {
        let after = pointer.wrapping_sub(width.bytes()) & self.stack_mask();
        let slot = self.linear(Seg::Ss, after, width.bytes(), Intent::Write)?;
        Ok((slot, after))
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
    locked: bool,
}

impl<'a, B: Bus> Port<'a, B> {
    /// Start an instruction.
    pub const fn new(bus: &'a mut B) -> Self {
        Self {
            bus,
            clock: 0,
            waits: 0,
            locked: false,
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

    /// Start or end a sequence that keeps the bus: a `LOCK` prefix, `XCHG`
    /// with memory, and the accesses that the processor locks by itself.
    pub fn lock(&mut self, on: bool) {
        self.locked = on;
        self.bus.hold_allowed(!on, self.clock);
    }

    /// Keep the bus for an operand of several cycles.
    fn keep(&mut self, address: u32, width: Width, on: bool) {
        if !self.locked && cycles(address, width.bytes()).nth(1).is_some() {
            self.bus.hold_allowed(!on, self.clock);
        }
    }

    const fn finish(&mut self, wait: u32) {
        self.clock += CYCLE_CLOCKS + wait;
        self.waits += wait;
    }

    /// Read an aligned word of code at a physical address. It takes no clocks:
    /// the counts of the manual assume that the instruction is already in the
    /// queue. The prefetch ticket adds the stalls.
    pub(crate) fn fetch(&mut self, address: u32) -> u32 {
        let at = address & ADDRESS_MASK;
        u32::from(self.bus.read(at, true, Purpose::Fetch, self.clock).value)
    }

    /// Read an operand at a physical address.
    pub fn read(&mut self, address: u32, width: Width, purpose: Purpose) -> u32 {
        let mut value = 0;
        self.keep(address, width, true);
        for cycle in cycles(address, width.bytes()) {
            let at = cycle.address & ADDRESS_MASK;
            let reply = self.bus.read(at, cycle.word, purpose, self.clock);
            self.finish(reply.wait);
            let part = if cycle.word { 0xffff } else { 0xff } & u32::from(reply.value);
            value |= part << (8 * cycle.address.wrapping_sub(address));
        }
        self.keep(address, width, false);
        value
    }

    /// Write an operand at a physical address.
    pub fn write(&mut self, address: u32, value: u32, width: Width, purpose: Purpose) {
        self.keep(address, width, true);
        for cycle in cycles(address, width.bytes()) {
            let at = cycle.address & ADDRESS_MASK;
            let part = value >> (8 * cycle.address.wrapping_sub(address));
            let part = part as u16 & if cycle.word { 0xffff } else { 0xff };
            let wait = self.bus.write(at, part, cycle.word, purpose, self.clock);
            self.finish(wait);
        }
        self.keep(address, width, false);
    }

    /// Take the vector of a maskable interrupt: two locked cycles, and the
    /// vector in the low byte of the second \[2, 5.4].
    pub(crate) fn acknowledge(&mut self) -> u8 {
        self.lock(true);
        let first = self.bus.interrupt_acknowledge(false, self.clock);
        self.finish(first.wait);
        self.idle(ACKNOWLEDGE_IDLE);
        let second = self.bus.interrupt_acknowledge(true, self.clock);
        self.finish(second.wait);
        self.lock(false);
        second.value as u8
    }

    /// Read an operand from the I/O space, cut into cycles as in memory.
    pub fn input(&mut self, first: u16, width: Width) -> u32 {
        let address = u32::from(first);
        let mut value = 0;
        self.keep(address, width, true);
        for cycle in cycles(address, width.bytes()) {
            let reply = self.bus.port_in(cycle.address, cycle.word, self.clock);
            self.finish(reply.wait);
            let part = if cycle.word { 0xffff } else { 0xff } & u32::from(reply.value);
            value |= part << (8 * cycle.address.wrapping_sub(address));
        }
        self.keep(address, width, false);
        value
    }

    /// Write an operand to the I/O space.
    pub fn output(&mut self, first: u16, value: u32, width: Width) {
        let address = u32::from(first);
        self.keep(address, width, true);
        for cycle in cycles(address, width.bytes()) {
            let part = value >> (8 * cycle.address.wrapping_sub(address));
            let part = part as u16 & if cycle.word { 0xffff } else { 0xff };
            let wait = self
                .bus
                .port_out(cycle.address, part, cycle.word, self.clock);
            self.finish(wait);
        }
        self.keep(address, width, false);
    }
}

#[cfg(test)]
mod tests;
