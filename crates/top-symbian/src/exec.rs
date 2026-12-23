// SPDX-License-Identifier: MPL-2.0
//! Executive call dispatch (crate header, "Call map", quirks 1 to 3).
//!
//! The table is data: number, name, handler. The dispatch knows nothing about any call. It
//! is generic over the kernel type so that this file does not fix what a kernel is.

/// The registers of the calling thread at the trap, as the processor core holds them. A
/// handler reads its arguments from here and writes its results here; which registers carry
/// what is the handler's knowledge (crate header, quirk 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TrapFrame {
    /// R0 to R15 of the calling thread. `r[15]` is the address execution resumes at.
    pub r: [u32; 16],
    /// The status register of the calling thread.
    pub cpsr: u32,
}

/// What the machine does after a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// The calling thread continues from the frame.
    Resume,
    /// The calling thread waits; the scheduler picks another.
    Block,
    /// The calling thread ended.
    Exit,
    /// No handler exists for this number. The machine reports it and stops the thread; it
    /// never invents a result.
    Unimplemented(u32),
}

/// A native handler of one executive call.
pub type Handler<K> = fn(&mut K, &mut TrapFrame) -> Outcome;

/// One executive call.
pub struct ExecEntry<K: 'static> {
    /// The number as it appears at the trap.
    pub number: u32,
    /// A name for traces, in our own words.
    pub name: &'static str,
    pub handler: Handler<K>,
}

/// The executive calls of one kernel generation, sorted by number.
pub struct ExecTable<K: 'static> {
    entries: &'static [ExecEntry<K>],
}

impl<K: 'static> ExecTable<K> {
    /// Wrap a table. `entries` must be sorted by number, without duplicates; the lookup is a
    /// binary search and does not check.
    #[must_use]
    pub const fn new(entries: &'static [ExecEntry<K>]) -> Self {
        Self { entries }
    }

    /// Number of calls in the table.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entry of `number`, when the table has it.
    #[must_use]
    pub fn entry(&self, number: u32) -> Option<&'static ExecEntry<K>> {
        let index = self
            .entries
            .binary_search_by_key(&number, |entry| entry.number)
            .ok()?;
        self.entries.get(index)
    }

    /// Run the handler of `number` on `kernel` with the caller's `frame`.
    pub fn dispatch(&self, kernel: &mut K, number: u32, frame: &mut TrapFrame) -> Outcome {
        if let Some(entry) = self.entry(number) {
            (entry.handler)(kernel, frame)
        } else {
            Outcome::Unimplemented(number)
        }
    }
}

/// The comment field of a software interrupt instruction: bits 23:0 of an ARM opcode, bits
/// 7:0 of a Thumb opcode (crate header, quirk 1). Whether this field is the executive call
/// number on this kernel is an assumption (quirk 2; U-5340).
#[must_use]
pub const fn swi_comment(opcode: u32, thumb: bool) -> u32 {
    if thumb {
        opcode & 0xFF
    } else {
        opcode & 0x00FF_FFFF
    }
}

/// Number of executive calls of the first-generation kernel that have a sourced
/// specification. Zero: none is documented publicly (U-5340).
pub const EKA1_CALLS: usize = 0;

/// The table of the first-generation kernel. Empty until research supplies numbers and
/// meanings (crate header, quirk 2); no entry is invented.
#[must_use]
pub const fn eka1_table<K: 'static>() -> ExecTable<K> {
    ExecTable::new(&[])
}
