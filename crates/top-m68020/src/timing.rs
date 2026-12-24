// SPDX-License-Identifier: MPL-2.0
//! Instruction timing: case counts, overlap, and wait states.
//!
//! The manufacturer publishes best case (`BC`), cache case (`CC`) and
//! worst case (`WC`) for each instruction, with the reads, instruction
//! accesses and writes in parentheses. The tables assume aligned
//! long-word operands, a 32-bit bus and transfers of 3 clocks. They bound
//! a program; they do not give one absolute time. (Official \[1] section
//! 8.2.)
//!
//! The overlap rule of the timing specification reproduces the cached
//! examples of table 8-1. `WC` is not used: a miss is a transfer on the
//! bus, not a table lookup. Tail values other than the two checked
//! against example 3 are `U-4908`.
//!
//! Examples 1 and 2 of section 8.1.5 need the prefetch pipe and the
//! instruction families of C-5 and C-6; they are not run here.

/// One published timing case.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Case {
    /// Clocks of the case.
    pub clocks: u8,
    /// Operand reads.
    pub reads: u8,
    /// Instruction-stream accesses.
    pub fetches: u8,
    /// Operand writes.
    pub writes: u8,
}

impl Case {
    /// Builds a case from the four published numbers.
    #[must_use]
    pub const fn new(clocks: u8, reads: u8, fetches: u8, writes: u8) -> Self {
        Self {
            clocks,
            reads,
            fetches,
            writes,
        }
    }

    /// True when the instruction makes a data transfer.
    #[must_use]
    pub const fn transfers(self) -> bool {
        self.reads != 0 || self.writes != 0
    }
}

/// Best, cache and worst cases of one table row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Row {
    /// Best case.
    pub best: Case,
    /// Cache case.
    pub cache: Case,
    /// Worst case.
    pub worst: Case,
}

/// Head, tail and the cache-case clocks of one instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Shape {
    /// Clocks at the start that can hide behind the previous write.
    pub head: u8,
    /// Clocks of the last write that remain when the sequencer is done.
    pub tail: u8,
    /// Cache-case clocks, address rows already added.
    pub cache: u8,
    /// True when the instruction makes a data transfer.
    pub transfers: bool,
    /// True when the instruction ends with a write.
    pub ends_with_write: bool,
}

impl Shape {
    /// Derives head from the best and cache cases. (Timing specification
    /// section 4.)
    #[must_use]
    pub const fn from_row(row: Row, tail: u8) -> Self {
        let transfers = row.cache.transfers();
        let head = if row.cache.clocks == row.best.clocks {
            0
        } else if transfers {
            row.cache.clocks - row.best.clocks
        } else {
            row.cache.clocks
        };
        Self {
            head,
            tail,
            cache: row.cache.clocks,
            transfers,
            ends_with_write: row.cache.writes != 0,
        }
    }
}

/// Saved overlap: clocks left of the last write.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Overlap {
    /// What remains of the previous write.
    pub pending: u8,
}

/// Result of applying one instruction to [`Overlap`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Step {
    /// Clocks attributed to the instruction.
    pub time: u8,
    /// Overlap after the instruction.
    pub overlap: Overlap,
}

impl Overlap {
    /// Applies the overlap rule. `wait` is the extra clocks of stretched
    /// transfers. (Timing specification section 4.)
    #[must_use]
    pub const fn apply(self, shape: Shape, wait: u8) -> Step {
        let hidden = if shape.head < self.pending {
            shape.head
        } else {
            self.pending
        };
        let time = shape.cache + wait - hidden;
        let pending = if !shape.transfers && shape.head != 0 {
            self.pending - hidden
        } else if shape.ends_with_write {
            shape.tail + wait
        } else {
            0
        };
        Step {
            time,
            overlap: Self { pending },
        }
    }
}

/// `MOVE.L Dn,(An)+`. Best 4, cache 4, worst 6. Tail 2 from example 3.
/// (Official \[1] table 8-2 and section 8.2.6; timing specification
/// section 4.)
pub const MOVE_DN_POSTINC: Row = Row {
    best: Case::new(4, 0, 0, 1),
    cache: Case::new(4, 0, 0, 1),
    worst: Case::new(6, 0, 1, 1),
};

/// `ADD.L Dn,Dn`. Best 0, cache 2, worst 3. (Official \[1] table 8-2 and
/// section 8.2.8, `ADD EA,Dn` with a register source.)
pub const ADD_DN_DN: Row = Row {
    best: Case::new(0, 0, 0, 0),
    cache: Case::new(2, 0, 0, 0),
    worst: Case::new(3, 0, 1, 0),
};

/// `MOVE.L (An),-(An)`. Best 6, cache 7, worst 9. Tail 1 from example 3.
/// (Official \[1] table 8-2 and section 8.2.6.)
pub const MOVE_IND_PREDEC: Row = Row {
    best: Case::new(6, 1, 0, 1),
    cache: Case::new(7, 1, 0, 1),
    worst: Case::new(9, 1, 1, 1),
};

/// Tail of `MOVE.L Dn,(An)+` chosen so example 3 matches. (Timing
/// specification section 4.)
pub const TAIL_MOVE_DN_POSTINC: u8 = 2;
/// Tail of `MOVE.L (An),-(An)` chosen so example 3 matches.
pub const TAIL_MOVE_IND_PREDEC: u8 = 1;
