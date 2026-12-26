// SPDX-License-Identifier: MPL-2.0
//! Clocks of a program: register latency, stalls and dual issue
//! (`doc-verified` \[4]).
//!
//! - Every instruction takes one clock. The next reader of its result waits:
//!   a vector register is ready after four clocks, whoever writes it, and a
//!   scalar register after three when it comes from data memory or from a
//!   coprocessor. Other scalar results are ready for the next instruction.
//! - A taken branch loses one clock after its delay slot.
//! - An instruction that writes data memory waits one clock when an
//!   instruction exactly two clocks before it read data memory. The moves to
//!   and from the coprocessors count as both kinds.
//! - A scalar and a vector instruction that follow each other run in the same
//!   clock, in either order. An instruction is in one pair only. These do not
//!   pair:
//!   - a delay slot;
//!   - the target of a taken branch with the instruction after it, unless the
//!     target is aligned to 8 bytes;
//!   - two instructions of which the first writes a vector register that the
//!     second reads or writes. The same holds for the control registers, and
//!     every vector instruction that uses one counts as writing it.
//! - Pairs are chosen before stalls. When one of a pair waits, both wait.
//! - The instructions on a single element have the number of the destination
//!   element where the others have their first source register. As the second
//!   of a pair they conflict on the register with that number.
//!
//! The source does not say these things, and the choice here is part of
//! U-5122: a branch that is not taken loses no clock; an instruction does not
//! wait for the earlier write of a register that it only writes; the control
//! registers have no latency.

use alloc::{boxed::Box, vec};

use top_state::{pod_enum, pod_struct};

use crate::MEMORY_BYTES;
use crate::decode::{LoadStore as Form, Op, VectorOp as V, decode, vd, vs, vt};

/// Clocks until a vector register is ready.
const VECTOR_LATENCY: u64 = 4;
/// Clocks until a scalar register loaded from outside the core is ready.
const LOAD_LATENCY: u64 = 3;

const VCO: u8 = 1;
const VCC: u8 = 2;
const VCE: u8 = 4;

/// Use of data memory. The coprocessor moves count as both.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Access {
    #[default]
    None,
    Read,
    Write,
    Both,
}

impl Access {
    const fn reads(self) -> bool {
        matches!(self, Self::Read | Self::Both)
    }

    const fn writes(self) -> bool {
        matches!(self, Self::Write | Self::Both)
    }
}

/// What one instruction uses. Registers are bit masks.
#[derive(Clone, Copy, Debug, Default)]
struct Use {
    /// Runs in the vector unit.
    vector: bool,
    reads: u32,
    writes: u32,
    /// The scalar result comes late.
    late: bool,
    vector_reads: u32,
    vector_writes: u32,
    control_reads: u8,
    control_writes: u8,
    /// Register that the pair check wrongly sees as a source.
    phantom: u32,
    memory: Access,
    branches: bool,
}

/// The vector registers of a load or store.
const fn transfer_registers(form: Form, word: u32) -> u32 {
    match form {
        Form::Transpose => 0xff << (vt(word) & !7),
        _ => 1 << vt(word),
    }
}

/// Control registers that a vector instruction reads or writes.
const fn controls(op: V) -> u8 {
    match op {
        V::Vadd | V::Vsub | V::Vaddc | V::Vsubc => VCO,
        V::Vlt | V::Veq | V::Vne | V::Vge | V::Vmrg => VCO | VCC,
        V::Vcl | V::Vch | V::Vcr => VCO | VCC | VCE,
        _ => 0,
    }
}

const fn control(index: u32) -> u8 {
    match index & 3 {
        0 => VCO,
        1 => VCC,
        _ => VCE,
    }
}

fn vector_use(op: V, word: u32) -> Use {
    let base = Use {
        vector: true,
        control_reads: controls(op),
        control_writes: controls(op),
        ..Use::default()
    };
    match op {
        V::Vnop => Use {
            phantom: 1 << vs(word),
            ..base
        },
        V::Vnull => base,
        V::Vrcp | V::Vrcpl | V::Vrcph | V::Vmov | V::Vrsq | V::Vrsql | V::Vrsqh => Use {
            phantom: 1 << vs(word),
            vector_reads: 1 << vt(word),
            vector_writes: 1 << vd(word),
            ..base
        },
        _ => Use {
            vector_reads: 1 << vs(word) | 1 << vt(word),
            vector_writes: 1 << vd(word),
            ..base
        },
    }
}

/// The moves between the scalar unit and a coprocessor.
fn move_use(op: Op, word: u32) -> Use {
    let (t, d) = (1 << vt(word), 1 << vs(word));
    let moves = Use {
        memory: Access::Both,
        ..Use::default()
    };
    match op {
        Op::Mfc0 => Use {
            writes: t,
            late: true,
            ..moves
        },
        Op::Mtc0 => Use { reads: t, ..moves },
        Op::Mfc2 => Use {
            writes: t,
            late: true,
            vector_reads: d,
            ..moves
        },
        Op::Mtc2 => Use {
            reads: t,
            vector_writes: d,
            ..moves
        },
        Op::Cfc2 => Use {
            writes: t,
            late: true,
            control_reads: control(vs(word)),
            ..moves
        },
        Op::Ctc2 => Use {
            reads: t,
            control_writes: control(vs(word)),
            ..moves
        },
        _ => moves,
    }
}

/// The registers and the kind of one instruction.
fn analyse(op: Op, word: u32) -> Use {
    let (s, t, d) = (1 << (word >> 21 & 31), 1 << vt(word), 1 << vs(word));
    let base = Use::default();
    let mut out = match op {
        Op::Rsvd | Op::Break | Op::J => base,
        Op::Sll | Op::Srl | Op::Sra => Use {
            reads: t,
            writes: d,
            ..base
        },
        Op::Sllv
        | Op::Srlv
        | Op::Srav
        | Op::Add
        | Op::Addu
        | Op::Sub
        | Op::Subu
        | Op::And
        | Op::Or
        | Op::Xor
        | Op::Nor
        | Op::Slt
        | Op::Sltu => Use {
            reads: s | t,
            writes: d,
            ..base
        },
        Op::Jr | Op::Bltz | Op::Bgez | Op::Blez | Op::Bgtz => Use { reads: s, ..base },
        Op::Jalr => Use {
            reads: s,
            writes: d,
            ..base
        },
        Op::Bltzal | Op::Bgezal => Use {
            reads: s,
            writes: 1 << 31,
            ..base
        },
        Op::Jal => Use {
            writes: 1 << 31,
            ..base
        },
        Op::Beq | Op::Bne => Use {
            reads: s | t,
            ..base
        },
        Op::Addi | Op::Addiu | Op::Slti | Op::Sltiu | Op::Andi | Op::Ori | Op::Xori => Use {
            reads: s,
            writes: t,
            ..base
        },
        Op::Lui => Use { writes: t, ..base },
        Op::Lb | Op::Lh | Op::Lw | Op::Lbu | Op::Lhu | Op::Lwu => Use {
            reads: s,
            writes: t,
            late: true,
            memory: Access::Read,
            ..base
        },
        Op::Sb | Op::Sh | Op::Sw => Use {
            reads: s | t,
            memory: Access::Write,
            ..base
        },
        op @ (Op::Mfc0 | Op::Mtc0 | Op::Mfc2 | Op::Mtc2 | Op::Cfc2 | Op::Ctc2) => {
            move_use(op, word)
        }
        Op::Load(form) => Use {
            reads: s,
            vector_writes: transfer_registers(form, word),
            memory: Access::Read,
            ..base
        },
        Op::Store(form) => Use {
            reads: s,
            vector_reads: transfer_registers(form, word),
            memory: Access::Write,
            ..base
        },
        Op::Vector(op) => vector_use(op, word),
    };
    out.branches = is_branch(op);
    // Register 0 is always ready.
    out.reads &= !1;
    out.writes &= !1;
    out
}

const fn is_branch(op: Op) -> bool {
    matches!(
        op,
        Op::J
            | Op::Jal
            | Op::Jr
            | Op::Jalr
            | Op::Beq
            | Op::Bne
            | Op::Blez
            | Op::Bgtz
            | Op::Bltz
            | Op::Bgez
            | Op::Bltzal
            | Op::Bgezal
    )
}

/// Whether two neighbours of different units may not run together.
const fn conflicts(first: &Use, second: &Use) -> bool {
    first.vector_writes & (second.vector_reads | second.vector_writes | second.phantom) != 0
        || first.control_writes & (second.control_reads | second.control_writes) != 0
}

/// The registers of a mask.
fn members(mut mask: u32) -> impl Iterator<Item = usize> {
    core::iter::from_fn(move || {
        let index = mask.trailing_zeros();
        mask &= mask.wrapping_sub(1);
        (index < 32).then_some(index as usize)
    })
}

/// Latest value among the registers of a mask. Only the store of a transposed
/// group reads more than two.
fn latest(ready: &[u64; 32], mask: u32) -> u64 {
    if mask == 0 {
        return 0;
    }
    let first = mask.trailing_zeros();
    let last = mask.ilog2();
    if mask == 1 << first | 1 << last {
        return ready[first as usize].max(ready[last as usize]);
    }
    members(mask).map(|index| ready[index]).max().unwrap_or(0)
}

/// Sets the registers of a mask. Only the load of a transposed group writes
/// more than one.
fn set_ready(ready: &mut [u64; 32], mask: u32, clock: u64) {
    if mask == 0 {
        return;
    }
    if mask.is_power_of_two() {
        ready[mask.trailing_zeros() as usize] = clock;
        return;
    }
    for index in members(mask) {
        ready[index] = clock;
    }
}

/// An instruction word with what follows from it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Decoded {
    word: u32,
    pub op: Op,
    uses: Use,
}

impl Decoded {
    fn new(word: u32) -> Self {
        let op = decode(word);
        Self {
            word,
            op,
            uses: analyse(op, word),
        }
    }
}

/// The instructions of the program, decoded. It is not state: an entry counts
/// only while its word is the one in the instruction memory, so nothing has to
/// drop it when that memory or the machine changes.
#[derive(Clone, Debug)]
pub struct Program {
    /// Opt in to the Proved multiply path in `Core::step_timed`. The default
    /// uses the scalar model. This switch changes no decoded word or timing.
    pub fast_multiplies: bool,
    entries: Box<[Decoded]>,
    /// Where the instruction that ran last is, if its entry still has it.
    last: usize,
    /// The instruction that ran last when its entry does not have it.
    lost: Decoded,
}

impl Default for Program {
    fn default() -> Self {
        let empty = Decoded::new(0);
        Self {
            fast_multiplies: false,
            entries: vec![empty; MEMORY_BYTES / 4].into(),
            last: 0,
            lost: empty,
        }
    }
}

impl Program {
    const fn entry(pc: u32) -> usize {
        pc as usize / 4 % (MEMORY_BYTES / 4)
    }

    /// The operation of `word`, which is at `pc`.
    pub(crate) fn at(&mut self, pc: u32, word: u32) -> Op {
        let entry = &mut self.entries[Self::entry(pc)];
        if entry.word != word {
            *entry = Decoded::new(word);
        }
        entry.op
    }

    /// The instruction `last`, which ran last, and the one at `pc`.
    fn pair(&mut self, last: u32, pc: u32) -> (&Decoded, &Decoded) {
        let now = Self::entry(pc);
        let before = core::mem::replace(&mut self.last, now);
        let kept = self.entries[before].word == last;
        if !kept && self.lost.word != last {
            self.lost = Decoded::new(last);
        }
        let first = if kept {
            &self.entries[before]
        } else {
            &self.lost
        };
        (first, &self.entries[now])
    }
}

/// What the branches before an instruction make of it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
enum Place {
    #[default]
    Plain = 0,
    /// Delay slot of a branch that is not taken.
    Slot = 1,
    /// Delay slot of a taken branch.
    TakenSlot = 2,
    /// Target of a taken branch.
    Target = 3,
}

pod_enum!(Place: u8 { Plain = 0, Slot = 1, TakenSlot = 2, Target = 3 });

/// Clock counter of the core. The state starts empty when a program starts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timing {
    /// Clock of the last instruction.
    pub clock: u64,
    /// First clock in which each register can be read.
    scalar_ready: [u64; 32],
    vector_ready: [u64; 32],
    /// Bit `n`: data memory was read `n` clocks before `clock`.
    loads: u8,
    /// The last instruction.
    last: u32,
    /// The last instruction can be the first of a pair.
    open: bool,
    next: Place,
}

impl Default for Timing {
    fn default() -> Self {
        Self::blank()
    }
}

impl Timing {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            clock: 0,
            scalar_ready: [0; 32],
            vector_ready: [0; 32],
            loads: 0,
            last: 0,
            open: false,
            next: Place::Plain,
        }
    }
}

pod_struct!(Timing {
    1 => clock: u64, 2 => scalar_ready: [u64; 32], 3 => vector_ready: [u64; 32], 4 => loads: u8,
    5 => last: u32, 6 => open: bool, 7 => next: Place,
});

impl Timing {
    /// Counts the instruction at `pc`, which [`Program::at`] has seen. `jumps`
    /// tells whether it is a branch that is taken. Returns the clocks since
    /// the last instruction: 0 for the second of a pair that does not wait.
    pub(crate) fn count(&mut self, program: &mut Program, pc: u32, jumps: bool) -> u32 {
        let (first, now) = program.pair(self.last, pc);
        let (first, word, now) = (&first.uses, now.word, &now.uses);
        let slot = matches!(self.next, Place::Slot | Place::TakenSlot);
        let target = self.next == Place::Target;
        let pairs = self.open && !slot && first.vector != now.vector && !conflicts(first, now);
        let mut clock = self.clock + u64::from(!pairs) + u64::from(target);
        clock = clock
            .max(latest(&self.scalar_ready, now.reads))
            .max(latest(&self.vector_ready, now.vector_reads));

        // When a pair waits, its first instruction moves along.
        let moved = pairs && clock > self.clock;
        let stores = now.memory.writes() || moved && first.memory.writes();
        let mut history = self.loads;
        if pairs && first.memory.reads() {
            history &= !1;
        }
        let distance = clock - self.clock;
        if stores && read_two_before(history, distance) {
            clock += 1;
            // A read one clock later can hold it once more.
            if read_two_before(history, distance + 1) {
                clock += 1;
            }
        }
        let distance = clock - self.clock;
        history = u32::try_from(distance)
            .ok()
            .and_then(|count| history.checked_shl(count))
            .unwrap_or(0);
        self.loads = history | u8::from(now.memory.reads() || pairs && first.memory.reads());
        self.clock = clock;
        if pairs && distance > 0 {
            self.write(first);
        }
        self.write(now);

        self.open = !(pairs || slot || target && pc & 7 != 0);
        self.next = match (now.branches, jumps) {
            (true, true) => Place::TakenSlot,
            (true, false) => Place::Slot,
            _ if self.next == Place::TakenSlot => Place::Target,
            _ => Place::Plain,
        };
        self.last = word;
        distance as u32
    }

    /// Notes the results of an instruction that runs in the current clock.
    fn write(&mut self, instruction: &Use) {
        let latency = if instruction.late { LOAD_LATENCY } else { 1 };
        set_ready(
            &mut self.scalar_ready,
            instruction.writes,
            self.clock + latency,
        );
        set_ready(
            &mut self.vector_ready,
            instruction.vector_writes,
            self.clock + VECTOR_LATENCY,
        );
    }
}

/// Whether memory was read two clocks before a clock that is `distance`
/// after the last instruction.
const fn read_two_before(history: u8, distance: u64) -> bool {
    distance <= 2 && history >> (2 - distance) & 1 != 0
}
