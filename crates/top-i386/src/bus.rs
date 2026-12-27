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
///
/// The cycles come in the order of their time, also from one instruction to the
/// next. But the processor does not wait for the end of a write, so the last
/// cycles of an instruction can start after its end. Then the board has brought
/// its devices past that end when the instruction is over.
pub trait Bus {
    /// Bytes of one instruction fetch: 2 on the SX. The value 4 gives the two
    /// cycles in a row of a 386EX, for a comparison with its recordings.
    const FETCH_UNIT: u32 = 2;

    /// Read a byte (`word` clear) or a word at a 24-bit physical address.
    fn read(&mut self, address: u32, word: bool, purpose: Purpose, clock: u32) -> Reply;

    /// Like [`Self::read`], also carrying the exact linear address when known.
    fn read_linear(
        &mut self,
        address: u32,
        _linear: Option<u32>,
        word: bool,
        purpose: Purpose,
        clock: u32,
    ) -> Reply {
        self.read(address, word, purpose, clock)
    }

    /// Write a byte or a word. Returns the wait clocks.
    fn write(&mut self, address: u32, value: u16, word: bool, purpose: Purpose, clock: u32) -> u32;

    /// Like [`Self::write`], also carrying the exact linear address when known.
    fn write_linear(
        &mut self,
        address: u32,
        _linear: Option<u32>,
        value: u16,
        word: bool,
        purpose: Purpose,
        clock: u32,
    ) -> u32 {
        self.write(address, value, word, purpose, clock)
    }

    /// Read a byte or a word from the 64 KiB I/O space. An operand that runs
    /// past port `FFFFh` gives `10000h` to `10002h`: address line 16 is high,
    /// and what answers is up to the board.
    fn port_in(&mut self, port: u32, word: bool, clock: u32) -> Reply;

    /// Write a byte or a word to the I/O space, with the addresses of
    /// [`Self::port_in`]. Returns the wait clocks.
    fn port_out(&mut self, port: u32, value: u16, word: bool, clock: u32) -> u32;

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

/// Cut an operand of 1, 2 or 4 bytes into bus cycles. A byte or an aligned
/// word takes one cycle and a doubleword at an even address two; an odd
/// address adds one to a word or doubleword.
///
/// An operand that crosses a doubleword boundary starts with the part above
/// it. Each part runs from its lowest address up. This is the order of the
/// 386EX (`single-source (SingleStepTests)`, U-4721).
///
/// The addresses are not masked, and they go on behind a page boundary: the
/// caller replaces those of the second page.
pub fn cycles(address: u32, bytes: u32) -> impl Iterator<Item = Cycle> {
    let low = bytes.min(4 - address % 4);
    run(address.wrapping_add(low), bytes - low).chain(run(address, low))
}

/// Cycles of the bytes on one side of a doubleword boundary.
fn run(address: u32, bytes: u32) -> impl Iterator<Item = Cycle> {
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
        let order = |address, bytes| {
            let mut all = [None; 4];
            for (slot, c) in all.iter_mut().zip(cycles(address, bytes)) {
                *slot = Some((c.address, c.word));
            }
            all
        };
        let (byte, word) = (|at| Some((at, false)), |at| Some((at, true)));
        assert_eq!(order(4, 4), [word(4), word(6), None, None]);
        assert_eq!(order(5, 2), [byte(5), byte(6), None, None]);
        assert_eq!(order(1, 4), [byte(4), byte(1), word(2), None]);
        assert_eq!(order(2, 4), [word(4), word(2), None, None]);
        assert_eq!(order(3, 4), [word(4), byte(6), byte(3), None]);
        assert_eq!(order(3, 2), [byte(4), byte(3), None, None]);
        let wrapped = [word(0), byte(2), byte(u32::MAX), None];
        assert_eq!(order(u32::MAX, 4), wrapped);
    }
}
