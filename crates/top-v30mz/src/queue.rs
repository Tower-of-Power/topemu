// SPDX-License-Identifier: MPL-2.0
//! The prefetch queue.
//!
//! 1. **Size and order.** Sixteen bytes, filled in address order from the last
//!    transfer on \[9]. `single-source (Mesen2)`.
//! 2. **When it fills.** Only in the clocks in which the instruction does not
//!    use the bus \[9]. `single-source (Mesen2)`.
//! 3. **A fetch takes one clock** and the wait state of the memory. It brings a
//!    word from an even address of a 16-bit memory, and else a byte \[9].
//!    `single-source (Mesen2)`.
//! 4. **Restart.** A transfer ends with its first fetch. The next
//!    [`RESTART_CLOCKS`] bring nothing, also those in which the instruction uses
//!    the bus. An instruction takes a byte as soon as the queue holds one, and
//!    a taken short jump reads its displacement in its third clock. The rule is
//!    fitted to measurements: with it 400 of the 401 rows of \[7] agree with the
//!    console. The other is one of the two of `LDS AX, [BX+SI]`. The closest
//!    rule, where the bytes behind the opcode wait for two in the queue,
//!    disagrees with two rows more; the others tried, with 40 or more (U-4360). The rows are
//!    `hw-measured`, the rule is `single-source`. \[9] waits for two bytes
//!    instead, has no pause, and counts the loop of \[7] right only through an
//!    `IN` one clock longer than the console's.
//! 5. **Contents.** The queue holds bytes, not addresses. A program that writes
//!    over bytes already fetched runs the old ones \[9].
//!    `single-source (Mesen2)`.
//!
//! Citation numbers are those of the crate header.

use top_state::Pod;

use crate::{
    bus::{Bus, Fetched},
    regs::Registers,
};

/// Clocks without a fetch after the first one behind a transfer.
pub const RESTART_CLOCKS: u8 = 2;

const SIZE: u8 = 16;

/// Bytes fetched ahead of the running instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Queue {
    #[id(1)]
    bytes: [u8; SIZE as usize],
    /// Segment and offset of the next fetch.
    #[id(2)]
    segment: u16,
    #[id(3)]
    offset: u16,
    /// Place of the oldest byte.
    #[id(4)]
    head: u8,
    #[id(5)]
    len: u8,
    /// Clocks the running fetch has had.
    #[id(6)]
    clocks: u8,
    /// Clocks left without a fetch behind a transfer.
    #[id(7)]
    pause: u8,
}

impl Queue {
    pub(crate) const EMPTY: Self = Self::at(0, 0);

    /// An empty queue in front of a transfer target.
    pub(crate) const fn at(segment: u16, offset: u16) -> Self {
        Self {
            bytes: [0; SIZE as usize],
            segment,
            offset,
            head: 0,
            len: 0,
            clocks: 0,
            pause: 0,
        }
    }

    /// Whether a queue can be in this state.
    pub(crate) const fn valid(&self) -> bool {
        self.head < SIZE && self.len <= SIZE && self.pause <= RESTART_CLOCKS
    }

    /// Bytes ready.
    #[must_use]
    pub const fn len(&self) -> u8 {
        self.len
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(crate) const fn is_full(&self) -> bool {
        self.len == SIZE
    }

    /// Whether the oldest byte is the one at this address.
    pub(crate) const fn holds(&self, segment: u16, offset: u16) -> bool {
        self.segment == segment && self.offset.wrapping_sub(self.len as u16) == offset
    }

    /// Starts over at an address that no transfer reached: after power-on, or
    /// when the host moved `CS:IP`. The queue is full at once, so the first
    /// instructions take their own counts.
    pub(crate) fn preload<B: Bus>(&mut self, bus: &mut B, segment: u16, offset: u16) {
        *self = Self::at(segment, offset);
        while self.len < SIZE {
            let fetched = bus.fetch(Registers::physical(self.segment, self.offset));
            self.store(fetched);
        }
    }

    /// Starts over behind a transfer, with the first fetch done. Returns the
    /// wait state of that fetch.
    pub(crate) fn restart<B: Bus>(&mut self, bus: &mut B, segment: u16, offset: u16) -> u32 {
        *self = Self::at(segment, offset);
        let fetched = bus.fetch(Registers::physical(segment, offset));
        self.store(fetched);
        self.pause = RESTART_CLOCKS;
        fetched.wait
    }

    /// Clocks in which the instruction uses the bus.
    pub(crate) const fn pass(&mut self, clocks: u32) {
        self.pause = (self.pause as u32).saturating_sub(clocks) as u8;
    }

    /// Lets the bus fetch for this many clocks. A full queue does not start a
    /// fetch, so its clocks are lost.
    #[inline(never)]
    pub(crate) fn fill<B: Bus>(&mut self, bus: &mut B, clocks: u32) {
        let paused = clocks.min(u32::from(self.pause));
        self.pause -= paused as u8;
        let mut clocks = u32::from(self.clocks) + clocks - paused;
        while self.len < SIZE && clocks != 0 {
            let fetched = bus.fetch(Registers::physical(self.segment, self.offset));
            let cost = 1 + fetched.wait;
            if clocks < cost {
                self.clocks = clocks as u8;
                return;
            }
            clocks -= cost;
            self.store(fetched);
        }
        self.clocks = 0;
    }

    #[inline]
    const fn store(&mut self, fetched: Fetched) {
        self.put(fetched.low);
        if let Some(high) = fetched.high
            && self.len < SIZE
        {
            self.put(high);
        }
    }

    const fn put(&mut self, byte: u8) {
        self.bytes[(self.head.wrapping_add(self.len) % SIZE) as usize] = byte;
        self.len += 1;
        self.offset = self.offset.wrapping_add(1);
    }

    pub(crate) const fn take(&mut self) -> u8 {
        let byte = self.bytes[self.head as usize];
        self.head = (self.head + 1) % SIZE;
        self.len -= 1;
        byte
    }
}
