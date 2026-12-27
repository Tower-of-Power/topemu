// SPDX-License-Identifier: MPL-2.0
//! Memory access through the segment registers.
//!
//! An operand passes three steps: the segment check, which gives the linear
//! address, the translation of [`crate::translate`], and the bus cycles.
//! [`Port`] takes physical addresses.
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
//!    [`Port::idle`]: [`crate::timing`] has the counts. The first cycle of an
//!    instruction starts one clock after the instruction, or two if its address
//!    takes two registers. A write to memory is posted: the processor goes on
//!    one clock after the first cycle has started, and the next cycle waits for
//!    the last to end. A read and a port access end first. (All
//!    `single-source (SingleStepTests)`, from a 386EX, U-4737.)
//! 6. **Bus holds** \[2, 5.1, HOLD latencies]: the processor gives the bus
//!    away between operands, not between the cycles of one operand, and not
//!    inside a locked sequence. [`Port`] tells the board through
//!    [`Bus::hold_allowed`].
//! 7. **Ports**: an I/O operand is cut into cycles as a memory operand is. One
//!    that runs past port `FFFFh` does not wrap: the 386EX puts `10000h` and
//!    up on its address pins (`single-source (SingleStepTests)`).
//!
//! With paging on, an operand that crosses a page has two frames. [`Span`]
//! holds both, and the cycles are cut as if they were neighbours.

use core::mem;

use top_x86::Width;

use crate::bus::{Bus, Purpose, cycles};
use crate::descriptor::Kind;
use crate::exception::Exception;
use crate::prefetch::{Queue, Window};
use crate::regs::{ADDRESS_MASK, REAL_ACCESS, Registers, Seg, Segment, gpr};
use crate::timing::Splits;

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

    /// Linear address of the next instruction, without a check.
    #[must_use]
    pub const fn code(&self) -> u32 {
        self.seg[Seg::Cs as usize].base.wrapping_add(self.eip)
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

/// Physical place of an operand, optionally carrying its source linear address
/// for debugger watchpoints. Equality compares only the physical span.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    /// Address of the first byte.
    first: u32,
    /// Address of the page that follows the one of the first byte.
    next: u32,
    /// Exact linear address of the first byte, when translated from one.
    linear: Option<u32>,
}

impl PartialEq for Span {
    fn eq(&self, other: &Self) -> bool {
        self.first == other.first && self.next == other.next
    }
}

impl Eq for Span {}

impl Span {
    /// Bits of the offset in a page.
    const OFFSET: u32 = 0xfff;

    /// An operand that starts at `first` and goes on, after the end of that
    /// page, at `next`.
    #[must_use]
    pub const fn new(first: u32, next: u32) -> Self {
        Self {
            first,
            next,
            linear: None,
        }
    }

    /// Attach the linear address of the first byte to this span.
    #[must_use]
    pub const fn with_linear(mut self, linear: u32) -> Self {
        self.linear = Some(linear);
        self
    }

    /// Address of the byte that would be at `address` if the pages followed
    /// each other in memory.
    const fn place(self, address: u32) -> u32 {
        if (address ^ self.first) & !Self::OFFSET == 0 {
            address
        } else {
            self.next | address & Self::OFFSET
        }
    }

    /// Address of the byte this far behind the first.
    pub(crate) const fn after(self, distance: u32) -> u32 {
        self.place(self.first.wrapping_add(distance))
    }
}

/// An operand that is contiguous in physical memory.
impl From<u32> for Span {
    fn from(first: u32) -> Self {
        Self::new(first, (first | Self::OFFSET).wrapping_add(1))
    }
}

/// Where a count starts.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Mark {
    clock: u32,
    apart: u32,
    spent: u32,
}

/// The bus during one instruction.
#[derive(Debug)]
pub struct Port<'a, B: Bus> {
    bus: &'a mut B,
    clock: u32,
    waits: u32,
    /// The part of `clock` that is not in the count of an instruction.
    apart: u32,
    splits: Splits,
    /// The instruction does not ask for a data cycle before this clock.
    asked: u32,
    /// Clock at which the last bus cycle ends.
    free: u32,
    /// How much of the time until then is not in the count of the instruction:
    /// the fetches, the cycles of the last instruction, and wait states.
    foreign: u32,
    /// The prefetch queue. Without one, an instruction is ready when it starts,
    /// as the counts of the manual assume.
    pub(crate) queue: Option<Queue>,
    /// Code that the queue may fetch.
    pub(crate) window: Window,
    /// Clock up to which the fetches are done.
    fetched: u32,
    /// Nothing more is fetched before the next transfer.
    stopped: bool,
    /// Bus clocks behind us that belong to the next count: what an element of a
    /// repeated string took beyond its part, and the reads of a `BOUND` that
    /// calls its handler.
    pub(crate) spent: u32,
    locked: bool,
    #[cfg(feature = "census")]
    census: Option<&'a mut crate::census::Census>,
}

impl<'a, B: Bus> Port<'a, B> {
    /// Start an instruction.
    pub const fn new(bus: &'a mut B) -> Self {
        Self {
            bus,
            clock: 0,
            waits: 0,
            apart: 0,
            splits: Splits {
                largest: 0,
                total: 0,
            },
            asked: 0,
            free: 0,
            foreign: 0,
            queue: None,
            window: Window::NONE,
            fetched: 0,
            stopped: false,
            spent: 0,
            locked: false,
            #[cfg(feature = "census")]
            census: None,
        }
    }

    /// Start an instruction and record its activity in the supplied census.
    #[cfg(feature = "census")]
    pub const fn counted(bus: &'a mut B, census: &'a mut crate::census::Census) -> Self {
        Self {
            census: Some(census),
            ..Self::new(bus)
        }
    }

    #[cfg(feature = "census")]
    pub(crate) fn note<'n>(&mut self, note: impl FnOnce() -> crate::census::Note<'n>) {
        if let Some(census) = self.census.as_deref_mut() {
            census.record(note());
        }
    }

    /// Clocks since the instruction started.
    #[must_use]
    pub const fn clock(&self) -> u32 {
        self.clock
    }

    /// The clocks that the board added to the cycles so far, without those of
    /// the instruction fetches.
    #[must_use]
    pub const fn waits(&self) -> u32 {
        self.waits
    }

    /// Let clocks pass without a bus cycle.
    pub const fn idle(&mut self, clocks: u32) {
        self.clock += clocks;
    }

    /// Start to count: an instruction, or the entry into a handler.
    pub(crate) fn mark(&mut self) -> Mark {
        self.splits = Splits::default();
        Mark {
            clock: self.clock,
            apart: self.apart,
            spent: mem::take(&mut self.spent),
        }
    }

    /// Let the clocks of a count pass that the bus cycles since the mark have
    /// not used.
    pub(crate) const fn settle(&mut self, mark: Mark, count: u32) {
        self.idle(count.saturating_sub(self.used(mark)));
    }

    /// Clocks of the count since the mark that have passed.
    pub(crate) const fn used(&self, mark: Mark) -> u32 {
        self.clock - mark.clock - (self.apart - mark.apart) + mark.spent
    }

    /// Extra cycles of the data operands since the mark.
    pub(crate) const fn splits(&self) -> Splits {
        self.splits
    }

    /// Do work whose clocks no count has.
    pub(crate) fn aside<T>(&mut self, work: impl FnOnce(&mut Self) -> T) -> T {
        self.prefetch(self.clock);
        self.clock = self.clock.max(self.asked);
        // The bus is kept for the work from here on.
        self.fetched = self.fetched.max(self.clock);
        let before = (self.clock, self.apart);
        let result = work(self);
        self.apart = before.1 + (self.clock - before.0);
        self.foreign = u32::MAX;
        result
    }

    /// Start a step with the queue as the last one left it.
    pub(crate) fn load(&mut self, queue: Queue) {
        self.free = queue.free();
        self.foreign = u32::MAX;
        self.queue = Some(queue);
    }

    /// End the step. Returns the queue.
    pub(crate) fn unload(&mut self) -> Option<Queue> {
        self.prefetch(self.clock);
        let mut queue = self.queue.take()?;
        queue.end(self.clock, self.free);
        Some(queue)
    }

    /// Wait until the instruction is decoded, and start it. `end` is the linear
    /// address behind it. `late` clocks pass before its first data cycle beyond
    /// the usual one. `leaves`: it is a transfer that is certain.
    pub(crate) fn begin(&mut self, end: u32, late: u32, leaves: bool) {
        self.decoded();
        self.prefetch(self.clock.saturating_sub(leaves.into()));
        self.stopped |= leaves;
        if let Some(queue) = &mut self.queue {
            queue.execute(end);
        }
        self.asked = self.clock + 1 + late;
        self.foreign = u32::MAX;
    }

    /// Wait until the bytes read so far are decoded.
    pub(crate) fn decoded(&mut self) {
        if let Some(queue) = &self.queue {
            self.clock = self.clock.max(queue.decoded());
        }
    }

    /// Fetch no more of the current stream from this clock on.
    pub(crate) fn stop(&mut self, clock: u32) {
        self.prefetch(clock);
        self.stopped = true;
    }

    /// Empty the queue and fetch from another linear address, starting `lead`
    /// clocks before now.
    pub(crate) fn restart(&mut self, linear: u32, lead: u32) {
        self.prefetch(self.clock.saturating_sub(lead));
        self.stopped = false;
        if let Some(queue) = &mut self.queue {
            queue.restart::<B>(linear);
        }
    }

    /// Fetch until the queue has the next byte.
    pub(crate) fn supply(&mut self) {
        loop {
            self.fetch_word();
            if self
                .queue
                .is_none_or(|queue| queue.next() % B::FETCH_UNIT == 0)
            {
                break;
            }
        }
    }

    /// After a restart: fetch one word, and the rest from the clock before now.
    pub(crate) fn supply_one(&mut self) {
        if self.queue.is_some_and(|q| q.wants::<B>(&self.window)) {
            self.fetch_word();
        }
        self.fetched = self.fetched.max(self.clock - 1);
    }

    fn fetch_word(&mut self) {
        if let Some(queue) = &mut self.queue {
            let clock = self.free.max(self.fetched);
            self.free = queue.fetch(self.bus, &self.window, clock);
            self.foreign = u32::MAX;
        }
    }

    /// Do the fetches that start before a clock.
    fn prefetch(&mut self, until: u32) {
        if let Some(queue) = &mut self.queue
            && !self.locked
            && !self.stopped
        {
            loop {
                let clock = self.free.max(self.fetched);
                if clock >= until || !queue.wants::<B>(&self.window) {
                    break;
                }
                self.free = queue.fetch(self.bus, &self.window, clock);
                self.foreign = u32::MAX;
            }
        }
        self.fetched = self.fetched.max(until);
    }

    /// Wait for the bus to start a data cycle.
    fn acquire(&mut self) {
        self.prefetch(self.clock);
        self.clock = self.clock.max(self.asked);
        let delay = self.free.saturating_sub(self.clock);
        self.clock += delay;
        self.apart += delay.min(self.foreign);
        self.foreign = 0;
    }

    /// Start or end a sequence that keeps the bus: a `LOCK` prefix, `XCHG`
    /// with memory, and the accesses that the processor locks by itself.
    pub fn lock(&mut self, on: bool) {
        self.prefetch(self.clock);
        self.locked = on;
        self.bus.hold_allowed(!on, self.clock.max(self.free));
    }

    /// Keep the bus for a sequence inside an instruction, which may have it
    /// already.
    pub(crate) fn locked<T>(&mut self, work: impl FnOnce(&mut Self) -> T) -> T {
        if self.locked {
            return work(self);
        }
        self.lock(true);
        let result = work(self);
        self.lock(false);
        result
    }

    /// Keep the bus for an operand of several cycles.
    fn keep(&mut self, address: u32, width: Width, on: bool) {
        if !self.locked && cycles(address, width.bytes()).nth(1).is_some() {
            self.bus.hold_allowed(!on, self.clock.max(self.free));
        }
    }

    const fn finish(&mut self, wait: u32) {
        self.clock += CYCLE_CLOCKS + wait;
        self.free = self.clock;
        self.waits += wait;
        self.apart += wait;
    }

    /// Count the cycles of a data operand beyond the first.
    fn operand(&mut self, address: u32, width: Width) {
        let extra = cycles(address, width.bytes()).skip(1).count() as u32;
        self.splits.largest = self.splits.largest.max(extra);
        self.splits.total += extra;
    }

    /// Read the aligned word of code around a physical address, without a queue
    /// and without clocks.
    pub(crate) fn fetch(&mut self, span: Span) -> u32 {
        let at = span.first & !1 & ADDRESS_MASK;
        u32::from(self.bus.read(at, true, Purpose::Fetch, self.clock).value)
    }

    /// Read an operand at a physical address.
    pub fn read(&mut self, span: impl Into<Span>, width: Width, purpose: Purpose) -> u32 {
        let span = span.into();
        let address = span.first;
        if purpose == Purpose::Data {
            self.operand(address, width);
        }
        let mut value = 0;
        self.acquire();
        self.keep(address, width, true);
        for cycle in cycles(address, width.bytes()) {
            let at = span.place(cycle.address) & ADDRESS_MASK;
            let linear_at = span
                .linear
                .map(|lin| lin.wrapping_add(cycle.address.wrapping_sub(address)));
            let reply = self
                .bus
                .read_linear(at, linear_at, cycle.word, purpose, self.clock);
            self.finish(reply.wait);
            let part = if cycle.word { 0xffff } else { 0xff } & u32::from(reply.value);
            value |= part << (8 * cycle.address.wrapping_sub(address));
        }
        self.keep(address, width, false);
        value
    }

    /// Write an operand at a physical address.
    pub fn write(&mut self, span: impl Into<Span>, value: u32, width: Width, purpose: Purpose) {
        let span = span.into();
        let address = span.first;
        if purpose == Purpose::Data {
            self.operand(address, width);
        }
        self.acquire();
        self.keep(address, width, true);
        self.free = self.clock;
        for cycle in cycles(address, width.bytes()) {
            let at = span.place(cycle.address) & ADDRESS_MASK;
            let linear_at = span
                .linear
                .map(|lin| lin.wrapping_add(cycle.address.wrapping_sub(address)));
            let part = value >> (8 * cycle.address.wrapping_sub(address));
            let part = part as u16 & if cycle.word { 0xffff } else { 0xff };
            let wait = self
                .bus
                .write_linear(at, linear_at, part, cycle.word, purpose, self.free);
            self.free += CYCLE_CLOCKS + wait;
            self.waits += wait;
            self.foreign += wait;
        }
        self.clock += 1;
        self.keep(address, width, false);
    }

    /// Take the vector of a maskable interrupt: two locked cycles, and the
    /// vector in the low byte of the second \[2, 5.4].
    pub(crate) fn acknowledge(&mut self) -> u8 {
        self.lock(true);
        self.acquire();
        let first = self.bus.interrupt_acknowledge(false, self.clock);
        self.finish(first.wait);
        self.idle(ACKNOWLEDGE_IDLE);
        let second = self.bus.interrupt_acknowledge(true, self.clock);
        self.finish(second.wait);
        self.lock(false);
        second.value as u8
    }

    /// Read an operand from the I/O space, cut into cycles as in memory.
    pub fn input(&mut self, address: u32, width: Width) -> u32 {
        self.operand(address, width);
        let mut value = 0;
        self.acquire();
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
    pub fn output(&mut self, address: u32, value: u32, width: Width) {
        self.operand(address, width);
        self.acquire();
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
