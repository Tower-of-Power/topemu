// SPDX-License-Identifier: MPL-2.0
//! Board interface of the processor.

/// Why the processor makes a memory access. A board can use it for its wait
/// states and a debugger for its watchpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// Instruction bytes for the prefetch queue.
    Fetch,
    /// Program data.
    Data,
    /// Interrupt table entry, descriptor, task state or page table entry.
    System,
}

/// What the board gives the processor. One call is one bus cycle.
///
/// The data bus has 16 bits. A word cycle always has an even address; a byte
/// cycle may have any address. [`cycles`] cuts an operand into cycles.
///
/// `clock` is the number of processor clocks the current instruction has used
/// before the cycle. The board brings its devices up to that point first. The
/// return value of each method carries the wait clocks that the board adds.
pub trait Bus {
    /// Read a byte (`word` clear) or a word at a 24-bit physical address.
    fn read(&mut self, address: u32, word: bool, purpose: Purpose, clock: u32) -> Reply;

    /// Write a byte or a word. Returns the wait clocks.
    fn write(&mut self, address: u32, value: u16, word: bool, purpose: Purpose, clock: u32) -> u32;

    /// Read a byte or a word from the 64 KiB I/O space.
    fn port_in(&mut self, port: u16, word: bool, clock: u32) -> Reply;

    /// Write a byte or a word to the I/O space. Returns the wait clocks.
    fn port_out(&mut self, port: u16, value: u16, word: bool, clock: u32) -> u32;

    /// Whether the processor answers a bus hold from now on. It refuses one
    /// between the cycles of an operand and inside a locked sequence. A board
    /// whose DMA shares the bus must not run it while this is false. The state
    /// at the start of an instruction is `true`.
    fn hold_allowed(&mut self, allowed: bool, clock: u32);

    /// One of the two acknowledge cycles of a maskable interrupt, with four
    /// idle clocks between them \[2, figure 5.13]. The processor ignores the
    /// data of the first (`second` clear) and takes the vector from the low
    /// byte of the second.
    fn interrupt_acknowledge(&mut self, second: bool, clock: u32) -> Reply;
}

/// Answer to a read cycle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reply {
    /// Data. A byte is in the low half.
    pub value: u16,
    /// Clocks the board adds to the cycle.
    pub wait: u32,
}

/// One bus cycle of an operand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cycle {
    /// Address of the first byte of the cycle.
    pub address: u32,
    /// Word cycle; otherwise a byte.
    pub word: bool,
}

/// Cut an operand of 1, 2 or 4 bytes into bus cycles, lowest address first.
/// A byte or an aligned word takes one cycle and a doubleword at an even
/// address two; an odd address adds one to a word or doubleword. The order for an odd address is U-4721.
///
/// The addresses are not masked: with paging on, the caller translates each
/// page of an operand that crosses a page boundary.
pub fn cycles(address: u32, bytes: u32) -> impl Iterator<Item = Cycle> {
    let mut done = 0;
    core::iter::from_fn(move || {
        if done >= bytes {
            return None;
        }
        let at = address.wrapping_add(done);
        let word = at & 1 == 0 && bytes - done >= 2;
        done += if word { 2 } else { 1 };
        Some(Cycle { address: at, word })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(address: u32, bytes: u32) -> usize {
        cycles(address, bytes).count()
    }

    #[test]
    fn odd_addresses_cost_a_cycle() {
        assert_eq!((count(0, 1), count(1, 1)), (1, 1));
        assert_eq!((count(0, 2), count(1, 2)), (1, 2));
        assert_eq!((count(2, 4), count(3, 4)), (2, 3));
    }

    #[test]
    fn order_and_width() {
        let mut c = cycles(3, 4).map(|c| (c.address, c.word));
        assert_eq!(c.next(), Some((3, false)));
        assert_eq!(c.next(), Some((4, true)));
        assert_eq!(c.next(), Some((6, false)));
        assert_eq!(c.next(), None);
    }
}
