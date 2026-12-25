// SPDX-License-Identifier: MPL-2.0
//! # Intel 80386SX timing
//!
//! Page numbers refer to the Intel manuals in the [crate references](crate#references).
//!
//! 1. **Clock model** (official, \[2], pp. 10, 80). Counts are processor
//!    clocks (two CLK2 periods each), with the instruction ready to execute,
//!    no waits, HOLD delays or exceptions. Add one clock to an effective
//!    address that uses two general registers. Add one clock per data wait
//!    state. Table notation uses `r/m` for register/memory counts, `=` for
//!    the same count in both columns, and `—` for a missing count. `m` counts
//!    the components of the next executed instruction: each prefix, opcode,
//!    ModR/M and SIB byte counts once, and each whole displacement and
//!    immediate field counts once. `n` counts actual string iterations.
//!    Intel estimates that fetch stalls put program totals about 5% above
//!    these counts on average (\[2], p. 80). This is an estimate, not a
//!    per-instruction surcharge.
//! 2. **Bus and alignment** (official, \[2], pp. 43, 45–55, 80). A byte or
//!    even word needs one transfer. An odd word needs two byte transfers,
//!    an even doubleword needs two word transfers, and an odd doubleword
//!    needs one word and two byte transfers. Each enabled byte lane comes
//!    from the corresponding half of the 16-bit bus. Split data and port
//!    transfers hold off HOLD acknowledgment through the last fragment.
//!    An unpipelined cycle
//!    takes T1 then T2 at minimum; READY# ends the cycle and additional
//!    states accommodate waits. With NA# and a pending request, T2P
//!    presents the next address before the current data phase completes.
//!    From idle the transition takes T1–T2–T2P, then pipelined cycles may
//!    use just T1P–T2P. A cycle ending in T2 or T2I leaves the next address
//!    unpipelined. For the starred table entries add 2/4 clocks for an odd
//!    word or even doubleword and 4/8 for an odd doubleword (single/double
//!    asterisk). The marks reproduce Intel's adjustments, including where
//!    they differ between modes or are absent from similar forms.
//! 3. **Prefetch** (official, \[2], pp. 6, 10, 36, 55, 80 and \[5],
//!    pp. 2-2–2-4). The raw queue holds 16 bytes, separate from the decoded
//!    instruction queue (three entries in the DX pipeline). The SX fetch
//!    unit is two bytes. A pending
//!    data request has priority at bus arbitration. Prefetch requests
//!    fill otherwise available slots until the decode and prefetch queues
//!    fill. A taken transfer restarts the stream at its destination. Intel
//!    specifies a jump after changing the paging mode to discard queued
//!    bytes fetched under the old translation. The `prefetch` module has the
//!    clocks of the queue and of the decoder.
//! 4. **Instruction counts** (official, \[2], table 9-1, pp. 81–94) are in
//!    [`table`], with the page of each. The first column also applies in
//!    virtual 8086 mode where permitted, except for port operations and
//!    transfers through protected gates.
//!
//! 5. **Timing qualifiers** (official, \[2], pp. 81–94). Protected port
//!    timing pairs are for CPL ≤ IOPL / CPL > IOPL with I/O permitted by
//!    the bitmap. Virtual 8086 scalar IN/OUT (immediate, DX) take 26/27
//!    and 24/25 clocks, respectively. Virtual INS/OUTS take 29/28 clocks.
//!    Intel gives no separate virtual REP INS/OUTS count: use that for
//!    CPL > IOPL (inferred). A denied
//!    port raises #GP. For a virtual 8086 denial use the INT3 delivery
//!    count (\[2], p. 86).
//!    For LDS/LES/LFS/LGS/LSS the protected pair describes the two
//!    pointer widths (inferred from the split offset transfer).
//!    Memory XCHG locks automatically.
//!
//!    Multiply uses early-out timing. The official rule for nonzero
//!    multiplier `m` is `max(ceil(log2(abs(m))), 3) + b` (\[1],
//!    pp. 17-63, 17-116; \[2], pp. 83, 94). The SX register/memory
//!    constants are 9/12 without immediate and 10/11 with immediate.
//!    At `m=0` the data sheet gives `3+b`, and the formula gives the same at
//!    `m=1`. At `abs(m)=2^k` use `max(k, 3) + b` (inferred: the SX sheet
//!    prints no sign for the rounding up).
//!    Inferred alignment rule for the printed doubleword memory multiply
//!    ranges: the two clocks for the even-address split are already in
//!    the range. Add zero for an even address and two more for an odd
//!    one. Apply the usual star adjustment to narrower forms.
//!
//!    The SX STD cells are blank. Use two clocks as an inference from
//!    the DX PRM (\[1], p. 17-162; \[2], p. 82).
//!
//!    The SX has no real-mode count for RET. Use `12+m` for a near return,
//!    the protected SX count, because the DX PRM gives one near count for
//!    both modes. Use the DX count `18+m` for a far return (inferred,
//!    \[1], `RET`). A LOOP that falls through takes the printed `11+m`,
//!    with `m` of the next instruction (inferred). U-4727.
//!
//! 6. **Protected gate and task counts** (official, \[2], pp. 87, 91–92)
//!    are in [`table`] too. A blank cell takes the count of a direct far
//!    `CALL` between the same kinds of task, and a switch out of virtual
//!    8086 mode without a count that of a 386 task (inferred, U-4727).
//!
//! 7. **Exception and interrupt entry** (inferred, \[2], pp. 56,
//!    86, 91). Use the INT3 count for delivery in the same mode and
//!    through the same gate: 33 in real mode, 71/111 for same/inner
//!    level, 223 from virtual 8086 to ring 0, and the INT3 task row
//!    for a matching task transition. A virtual 8086 port denial is
//!    the official case (p. 86). The count estimates entry, not time spent
//!    reaching a fault or waiting for INTR to become eligible. INTR
//!    has a separate pair of external acknowledge cycles (crate rule
//!    13). Any additional clock cost of pushing an error code, and
//!    the overlap of INTA with entry, remain unmeasured.
//!
//! 8. **Use of the counts** (inferred). The processor works on its bus cycles
//!    from the start of an instruction, and the rest of the count passes after
//!    the last one: the internal order is not documented. An instruction never
//!    takes less than its bus cycles, but it does not wait for the end of a
//!    write to memory (rule 5 of [`crate::access`]). Wait states come on top, and so do the
//!    reads and writes of the page tables, which the assumptions of \[2, p. 80]
//!    do not name, and the time that a data cycle waits for a fetch or for the
//!    write of the instruction before. One star adds the extra cycles of the
//!    operand with the most
//!    of them, and two stars those of all operands: a read and a write of the
//!    same place. The `m` of a transfer is the time that the decoder needs for
//!    the next instruction, so it gets longer with wait states. An event that
//!    comes in between does not pay it.
//! 9. **Repeated strings** (inferred): each element pays its part, and the last
//!    one the constant too, as does an instruction with a count of zero.
//!    What an element needs for its bus cycles beyond its part comes off the
//!    next one, unless an event comes between them. A wait for the write of the
//!    element before it does not.
//! 10. **Bit scan**: the unit is a bit tested before the set one. A source of
//!     zero counts all its bits (inferred, U-4727).
//! 11. **Faults** (inferred, U-4726): an instruction that faults takes the bus
//!     cycles it has done, and the entry its count behind them. So does each
//!     entry that fails itself. The count of `BOUND` includes the reads of the
//!     bounds. When the new task of a switch raises the fault, the switch has
//!     its whole count first.
//!
//! # Known unknowns
//!
//! - U-4721 covers the sequence of split transfers. U-4725,
//!   U-4726 and U-4727 cover the gaps below. U-4737 covers the queue.
//! - Clock counts for blank entries are unknown. This includes real RET and many far task switches. Neither reference distinguishes LOOP
//!   fall-through timing (\[1], p. 17-104 and \[2], p. 89).
//! - Measure multiply clocks at exact powers of two, and
//!   verify whether the doubleword memory ranges already include the
//!   aligned split cost.
//! - Measure exception and hardware interrupt delivery for each gate
//!   class, including the cost of pushing an error code and INTA overlap.
//!   The INT3 proxy is sourced for a denied port only.

pub mod table;

use top_x86::Width;

use crate::decode::{Instruction, Place};
use crate::table::Map;
use table::{
    CALL_TASK, CALL_TASK_MEMORY, ENTRIES, INSTRUCTIONS, JUMP_TASK, JUMP_TASK_MEMORY, RETURN_TASK,
    Tasks,
};

/// Clocks for each bus cycle beyond those of an aligned word.
const SPLIT_CLOCKS: u32 = 2;

/// A kind of task, in the order of the columns of [`Tasks`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    /// With a 286 task state segment.
    Narrow,
    /// With a 386 task state segment.
    Wide,
    /// In virtual 8086 mode.
    Virtual,
}

/// What an instruction or an entry did, where that decides its count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    /// Nothing special. For an entry: in real mode.
    Usual,
    /// A conditional jump that jumped.
    Taken,
    /// A port access that the bitmap of the task decided.
    Bitmap,
    /// `LSL` of a segment with a limit in pages.
    Pages,
    /// `ENTER` with level 1.
    FirstLevel,
    /// `ENTER` with a higher level.
    Nested,
    /// Through a gate to the same level.
    SameGate,
    /// Through a gate to an inner level.
    InnerGate,
    /// The same with parameters to copy.
    InnerCopy,
    /// Return to an outer level.
    Outer,
    /// Return to virtual 8086 mode.
    ToVirtual,
    /// Entry from virtual 8086 mode.
    FromVirtual,
    /// Task switch, from the first to the second.
    Switch(Task, Task),
}

/// What causes an entry into an interrupt procedure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// `INT n`.
    Immediate,
    /// `INT 3` in one byte. `F1h` counts as it (`inferred`).
    Breakpoint,
    /// `INTO`.
    Overflow,
    /// `BOUND`.
    Bound,
    /// Another exception or an interrupt from outside. It has no count of its
    /// own (rule 7).
    Event,
}

/// Extra bus cycles of the data operands of an instruction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Splits {
    /// Of the operand with the most.
    pub largest: u32,
    /// Of all.
    pub total: u32,
}

/// One count of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clocks {
    /// With a register operand.
    pub register: u16,
    /// With a memory operand.
    pub memory: u16,
    /// For each unit; the row says of what.
    pub each: u16,
    /// Stars of the table: which extra bus cycles count.
    pub stars: u8,
    /// The components of the next instruction count too: `m`.
    pub next: bool,
}

/// Counts with a register and with a memory operand.
const fn split(register: u16, memory: u16) -> Clocks {
    Clocks {
        register,
        memory,
        each: 0,
        stars: 0,
        next: false,
    }
}

impl Clocks {
    const fn star(self) -> Self {
        Self { stars: 1, ..self }
    }

    const fn stars(self) -> Self {
        Self { stars: 2, ..self }
    }

    const fn each(self, each: u16) -> Self {
        Self { each, ..self }
    }

    const fn next(self) -> Self {
        Self { next: true, ..self }
    }

    /// The part that does not depend on the units.
    #[must_use]
    pub fn constant(&self, instruction: &Instruction) -> u32 {
        match instruction.modrm.map(|modrm| modrm.place) {
            Some(Place::Memory(address)) => {
                u32::from(self.memory) + u32::from(address.two_registers())
            }
            _ => self.register.into(),
        }
    }

    /// The part for units and extra bus cycles.
    #[must_use]
    pub fn variable(&self, units: u32, splits: Splits) -> u32 {
        let extra = match self.stars {
            0 => 0,
            1 => splits.largest,
            _ => splits.total,
        };
        u32::from(self.each) * units + SPLIT_CLOCKS * extra
    }
}

/// Counts of an instruction.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    /// Name, for people.
    pub name: &'static str,
    map: Map,
    /// The opcodes that give `opcode` under `mask`.
    opcode: u8,
    mask: u8,
    /// Register fields, one bit each.
    fields: u8,
    size: Option<Width>,
    repeated: bool,
    /// The case for which it counts.
    pub case: Case,
    /// Printed page of \[2].
    pub page: u8,
    /// In real and in virtual 8086 mode.
    pub real: Option<Clocks>,
    /// In protected mode.
    pub protected: Option<Clocks>,
}

const fn row(
    name: &'static str,
    map: Map,
    opcode: u8,
    mask: u8,
    page: u8,
    real: Clocks,
    protected: Clocks,
) -> Row {
    Row {
        real: Some(real),
        ..only(name, map, opcode, mask, page, protected)
    }
}

/// One count for every mode.
const fn both(name: &'static str, map: Map, opcode: u8, mask: u8, page: u8, clocks: Clocks) -> Row {
    row(name, map, opcode, mask, page, clocks, clocks)
}

/// A form that only protected mode has.
const fn only(
    name: &'static str,
    map: Map,
    opcode: u8,
    mask: u8,
    page: u8,
    protected: Clocks,
) -> Row {
    Row {
        name,
        map,
        opcode,
        mask,
        fields: 0xff,
        size: None,
        repeated: false,
        case: Case::Usual,
        page,
        real: None,
        protected: Some(protected),
    }
}

impl Row {
    const fn field(self, field: u8) -> Self {
        self.fields(1 << field)
    }

    const fn fields(self, fields: u8) -> Self {
        Self { fields, ..self }
    }

    const fn size(self, size: Width) -> Self {
        Self {
            size: Some(size),
            ..self
        }
    }

    const fn case(self, case: Case) -> Self {
        Self { case, ..self }
    }

    const fn repeated(self) -> Self {
        Self {
            repeated: true,
            ..self
        }
    }

    const fn has(&self, map: Map, opcode: u8) -> bool {
        self.map as u8 == map as u8 && opcode & self.mask == self.opcode
    }

    fn fits(&self, instruction: &Instruction, case: Case) -> bool {
        let i = instruction;
        let field = i.modrm.map_or(0, |modrm| modrm.field);
        let size = if i.operand32 {
            Width::Dword
        } else {
            Width::Word
        };
        self.has(i.map, i.opcode)
            && self.fields & 1 << field != 0
            && self.size.is_none_or(|only| only == size)
            && (!self.repeated || i.prefixes.repeat.is_some())
            && self.case == case
    }
}

/// First row of each opcode, for both maps.
const FIRST: [[u8; 256]; 2] = [first_rows(Map::One), first_rows(Map::Two)];

const _: () = assert!(INSTRUCTIONS.len() < 0xff);

const fn first_rows(map: Map) -> [u8; 256] {
    let mut first = [INSTRUCTIONS.len() as u8; 256];
    let mut row = INSTRUCTIONS.len();
    while row > 0 {
        row -= 1;
        let mut opcode = 0;
        while opcode < 256 {
            if INSTRUCTIONS[row].has(map, opcode as u8) {
                first[opcode] = row as u8;
            }
            opcode += 1;
        }
    }
    first
}

/// The row of an instruction, unless it switched the task.
#[must_use]
pub fn find(instruction: &Instruction, case: Case) -> Option<&'static Row> {
    let first = FIRST[instruction.map as usize][usize::from(instruction.opcode)];
    INSTRUCTIONS[usize::from(first)..]
        .iter()
        .find(|row| row.fits(instruction, case))
}

/// Count of an instruction. `protected` is the mode in which it started.
#[must_use]
pub fn instruction(instruction: &Instruction, case: Case, protected: bool) -> Option<Clocks> {
    if let Case::Switch(from, to) = case {
        let table = match (instruction.opcode, instruction.modrm.map(|m| m.field)) {
            (0xcf, _) => &RETURN_TASK,
            (0xea, _) => &JUMP_TASK,
            (_, None) => &[[None; 3]; 3],
            (_, Some(5)) => &JUMP_TASK_MEMORY,
            _ => &CALL_TASK_MEMORY,
        };
        let clocks = task(table, from, to);
        return Some(split(clocks, clocks));
    }
    let row = find(instruction, case)?;
    if protected { row.protected } else { row.real }
}

/// Count of an entry into an interrupt procedure.
#[must_use]
pub fn entry(source: Source, case: Case) -> u32 {
    let row = ENTRIES
        .iter()
        .find(|row| row.source == source)
        .unwrap_or(&ENTRIES[Source::Breakpoint as usize]);
    let clocks = match case {
        Case::SameGate => row.same,
        Case::InnerGate => row.inner,
        Case::FromVirtual => row.from_virtual,
        Case::Switch(from, to) => task(&row.tasks, from, to),
        _ => row.real,
    };
    clocks.into()
}

/// Count of a task switch, with the choice of rule 6 for a blank cell.
fn task(table: &Tasks, from: Task, to: Task) -> u16 {
    let (row, column) = (from as usize, to as usize);
    let protected = row.min(Task::Wide as usize);
    table[row][column]
        .or(table[protected][column])
        .unwrap_or(CALL_TASK[protected][column])
}

#[cfg(test)]
mod tests;
