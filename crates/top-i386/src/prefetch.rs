// SPDX-License-Identifier: MPL-2.0
//! The prefetch queue and the time that decoding takes.
//!
//! # Rules
//!
//! The manuals give the size of the queue, the priority of data and the count
//! `m` of a transfer. The clocks below come from the bus recordings of a 386EX
//! (`single-source (SingleStepTests)`); that they hold for the SX is `inferred`
//! (U-4737).
//!
//! 1. **Unit** \[2, p. 80]: the SX fetches aligned words, one bus cycle each.
//!    The 386EX fetches aligned doublewords in two cycles, and no byte of one
//!    is usable before the second ends. [`Bus::FETCH_UNIT`] selects this.
//! 2. **Room**: the queue holds 16 bytes \[2, p. 10] behind the instruction in
//!    execution. While they do not fill it, fetches follow each other whenever
//!    the bus is free.
//! 3. **Priority** \[2, p. 55]: a data cycle that waits goes first. The bus is
//!    kept for it from the start of an instruction that has one. A fetch
//!    that has begun runs to its end, and the instruction gets longer by the
//!    clocks that it waits.
//! 4. **Decoding** runs beside the execution. A component (rule 1 of
//!    [`crate::timing`]) takes one clock, after the one before it and at the
//!    earliest three clocks after its last byte has arrived. An instruction
//!    starts when it is decoded and the one before it is complete.
//! 5. **Transfer**: the queue is emptied and fetching starts at the target, 5
//!    clocks before the end of the count without its `m`. The first component
//!    is then decoded one clock behind that end, which gives the `m` of the
//!    data sheet if no wait state comes in between. For a count without `m`,
//!    such as an entry into a handler, one word is fetched 10 clocks before the
//!    end and the rest from one clock before it, behind the writes of the frame.
//!    So only this word is decoded in time (`inferred` for a switch of tasks and
//!    a return to an outer level). For `IRET` it is 2: the
//!    recordings need these clocks, and the data sheet does not name them. A
//!    `LOOP` that falls through is a transfer too.
//! 6. **Stop**: a transfer that is certain ends the fetches of the old stream
//!    one clock before it starts, and `HLT` two clocks after its start.
//! 7. **Limits** (`inferred`): fetches stop at the limit of `CS`, and at a page
//!    without a translation in the cache. The walk comes when the decoder needs
//!    a byte of that page. A load of a control or test register counts for the
//!    fetches behind its instruction.
//! 8. **Old bytes**: a write to memory does not change the queue, and neither
//!    does a change of paging \[2, p. 36]. Only a transfer empties it. The
//!    elements of a repeated string run from the same bytes.
//!
//! Page numbers refer to the [crate references](crate#references).

use top_state::Pod;

use crate::access::{CYCLE_CLOCKS, Span};
use crate::bus::{Bus, Purpose};
use crate::regs::ADDRESS_MASK;

/// Bytes that are fetched behind the instruction in execution.
const SIZE: u32 = 16;

/// Words from the first byte of the longest instruction to the end of the
/// queue behind it.
const WORDS: usize = 16;

/// Bytes of the longest instruction.
const LONGEST: u32 = 15;

/// More clocks than any time of the queue is ahead of the step. It leaves room
/// for the sums of a step.
pub(crate) const FAR: u32 = 1 << 30;

/// Clocks from the arrival of a byte to the start of its decoding.
const DECODE_DELAY: i32 = 3;

/// Clocks from the start of a fetch at the target to the end of the count, for
/// a transfer with `m`.
pub(crate) const LEAD_TRANSFER: u32 = 5;
/// The same for a count without `m`, and for the first word only.
pub(crate) const LEAD_ENTRY: u32 = 10;
/// The same for `IRET`.
pub(crate) const LEAD_RETURN: u32 = 2;

/// Queue contents and times. Clocks count from the start of the current step
/// and are negative for what is behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub(crate) struct Queue {
    /// Code words, by bits 1 to 4 of their linear address.
    #[id(1)]
    words: [u16; WORDS],
    /// Clock at which the decoder can use each word.
    #[id(2)]
    usable: [i32; WORDS],
    /// Linear address of the next instruction. The bytes from here on are kept.
    #[id(3)]
    head: u32,
    /// Linear address from which the room counts: the end of the last
    /// instruction. It differs from `head` between the elements of a repeated
    /// string.
    #[id(4)]
    behind: u32,
    /// Linear address of the next fetch.
    #[id(5)]
    next: u32,
    /// Clock at which the last component was decoded.
    #[id(6)]
    decoded: i32,
    /// Clock at which the bus is free. Never before the step, because a step
    /// does not see the difference and equal processors must have equal states.
    #[id(7)]
    free: i32,
}

/// The code that can be fetched without a fault or a page walk.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    /// Linear address of the first byte.
    pub start: u32,
    pub length: u32,
    /// Its physical place.
    pub span: Span,
}

impl Window {
    pub const NONE: Self = Self {
        start: 0,
        length: 0,
        span: Span::new(0, 0),
    };
}

impl Queue {
    /// Empty, and at no address: the first instruction restarts it.
    pub const fn new() -> Self {
        Self {
            words: [0; WORDS],
            usable: [0; WORDS],
            head: 0,
            behind: 0,
            next: 0,
            decoded: 0,
            free: 0,
        }
    }

    /// Whether a loaded queue can be: its addresses are as close together as an
    /// instruction and the room behind it allow, and its times are near.
    pub fn valid(&self) -> bool {
        let first = self.head & !3;
        let instruction = self.behind.wrapping_sub(self.head);
        let room = self.behind.wrapping_sub(first).wrapping_add(SIZE);
        let near = |time: &i32| time.max(&0).unsigned_abs() < FAR;
        instruction <= LONGEST
            && self.next % 2 == 0
            && self.next.wrapping_sub(first) <= room
            && self.usable.iter().all(near)
            && near(&self.decoded)
            && near(&self.free)
            && self.free >= 0
    }

    /// Clock of the step at which the bus is free.
    pub fn free(&self) -> u32 {
        self.free.max(0) as u32
    }

    /// Empty the queue and go on at a linear address.
    pub fn restart<B: Bus>(&mut self, linear: u32) {
        self.head = linear;
        self.behind = linear;
        self.next = linear & !(B::FETCH_UNIT - 1);
        self.decoded = i32::MIN;
    }

    pub const fn head(&self) -> u32 {
        self.head
    }

    pub const fn next(&self) -> u32 {
        self.next
    }

    /// The next instruction is an element of a string that is decoded already.
    pub const fn repeats(&self) -> bool {
        self.head != self.behind
    }

    const fn slot(linear: u32) -> usize {
        (linear / 2) as usize % WORDS
    }

    /// The byte at a linear address behind `head`, if its unit is complete.
    pub fn byte<B: Bus>(&self, linear: u32) -> Option<u8> {
        // Both distances are from a word that is never behind `next`.
        let first = self.head & !3;
        let complete = self.next & !(B::FETCH_UNIT - 1);
        (linear.wrapping_sub(first) < complete.wrapping_sub(first))
            .then(|| self.words[Self::slot(linear)].to_le_bytes()[linear as usize % 2])
    }

    /// Decode a component whose last byte is at a linear address.
    pub fn component(&mut self, last: u32) {
        let usable = self.usable[Self::slot(last)];
        self.decoded = self.decoded.max(usable).saturating_add(1);
    }

    /// Clock at which the decoder has done all its components.
    pub fn decoded(&self) -> u32 {
        self.decoded.max(0) as u32
    }

    /// The instruction that ends before this linear address starts.
    pub const fn execute(&mut self, end: u32) {
        self.behind = end;
    }

    /// The instruction is complete, with no element left.
    pub const fn release(&mut self) {
        self.head = self.behind;
    }

    /// Whether the unit of the next word has room and is in the window.
    pub const fn wants<B: Bus>(&self, window: &Window) -> bool {
        let first = self.head & !3;
        let end = self.behind.wrapping_sub(first) + SIZE;
        let unit = self.next.wrapping_sub(first) & !(B::FETCH_UNIT - 1);
        unit + B::FETCH_UNIT <= end && self.next.wrapping_sub(window.start) < window.length
    }

    /// Fetch the next word at this clock. Returns the clock at which the bus is
    /// free again.
    pub fn fetch<B: Bus>(&mut self, bus: &mut B, window: &Window, clock: u32) -> u32 {
        let at = window.span.after(self.next.wrapping_sub(window.start)) & ADDRESS_MASK;
        let reply = bus.read(at, true, Purpose::Fetch, clock);
        let end = clock
            .saturating_add(CYCLE_CLOCKS)
            .saturating_add(reply.wait);
        let usable = i32::try_from(end).unwrap_or(i32::MAX);
        self.words[Self::slot(self.next)] = reply.value;
        // The last word of a unit makes the whole unit usable.
        for word in 0..=self.next % B::FETCH_UNIT / 2 {
            let slot = Self::slot(self.next.wrapping_sub(2 * word));
            self.usable[slot] = usable.saturating_add(DECODE_DELAY);
        }
        self.next = self.next.wrapping_add(2);
        end
    }

    /// End a step of this many clocks.
    pub fn end(&mut self, clocks: u32, free: u32) {
        for time in self.usable.iter_mut().chain([&mut self.decoded]) {
            *time = time.saturating_sub_unsigned(clocks);
        }
        // The difference of two clocks is small in one direction only.
        self.free = i32::try_from(i64::from(free) - i64::from(clocks))
            .unwrap_or(0)
            .max(0);
    }

    /// Let clocks pass between two steps.
    pub fn rest(&mut self, clocks: u32) {
        let times = self.usable.iter_mut();
        for time in times.chain([&mut self.decoded, &mut self.free]) {
            *time = time.saturating_sub_unsigned(clocks);
        }
        self.free = self.free.max(0);
    }
}

#[cfg(test)]
mod tests;
