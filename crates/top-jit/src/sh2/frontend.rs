// SPDX-License-Identifier: MPL-2.0
//! Cuts a region out of SH-2 code and turns it into an [`IrBlock`].
//!
//! # Region
//!
//! [`Region::plan`] starts at an address and follows the code: the next
//! instruction, and the static targets of `BT`, `BF`, `BT/S`, `BF/S` and `BRA`.
//! It stops before an instruction that [`form_of`] does not know and at the
//! limits below. A call, a return or a jump through a register leaves the
//! region. A region has one entry, and loops inside it do not leave it.
//!
//! # Code
//!
//! The instructions are cut into segments. A segment ends with a load, a store
//! or a branch, before a new cache line, and before a target of a branch. Its
//! code is: check that the clocks for all of it are left, subtract them, run the
//! register instructions, then the memory access or the branch.
//!
//! The code calls three helpers, and their contract is in [`super::Session`]:
//!
//! | Helper | Arguments | Result |
//! |---|---|---|
//! | [`FETCH`] | index of the line in [`Region::lines`] | 0, or 1 to leave |
//! | [`LOAD`] | address, size | the value, or [`LOAD_FAILED`] |
//! | [`STORE`] | address, value, size | 0, or 1 to leave |
//!
//! [`FETCH`] is called where the interpreter would look a line up: at the entry,
//! at the first instruction of each line, and after a jump to another line.
//!
//! # Where the code can leave
//!
//! Every exit leaves the registers as the interpreter has them before one
//! instruction, and says which one ([`Exit::decode`]). The word of the last
//! instruction that retired is in `Registers::pc`, which the code never needs as
//! an address. An access that failed was already paid one clock for its issue.
//! The exit says so, and the caller gives it back.

use core::mem::offset_of;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use top_bus::Size;
use top_sh_int as sh;
use top_sh7604::decode::{Instruction as I, decode};
use top_sh7604::isa::Registers;

use crate::context::{ExitKind, HelperId};
use crate::ir::{Cond, IrBlock, IrOp, IrValidateError, LabelId, VReg, Width};
use crate::sh_int::{
    BranchOp, BranchTarget, IntOp, Layout, ShIntEmitter, branch8_target, branch12_target,
};

/// Most instructions of one region, slots not counted.
const MAX_STEPS: usize = 96;
/// Most cache lines of one region.
const MAX_LINES: usize = 32;

/// Makes a line of the region the one that the code runs from.
pub(crate) const FETCH: HelperId = HelperId::Custom0;
/// Reads an operand.
pub(crate) const LOAD: HelperId = HelperId::Custom1;
/// Writes an operand.
pub(crate) const STORE: HelperId = HelperId::Custom2;

/// Result of [`LOAD`] when the access did not happen. A value has 32 bits.
pub(crate) const LOAD_FAILED: u64 = 1 << 32;

/// What the code finds in `Registers::pc` until an instruction retires.
pub(crate) const NO_WORD: u32 = u32::MAX;

// The guest pointer of the code is a `*mut Registers`, so every offset below is
// one aligned `u32` in it.
const OFF_LAST_WORD: u32 = offset(offset_of!(Registers, pc));
const OFF_VBR: u32 = offset(offset_of!(Registers, vbr));

/// Where the registers of the shared instructions are.
pub(crate) const LAYOUT: Layout = Layout {
    r: offset(offset_of!(Registers, r)),
    sr: offset(offset_of!(Registers, sr)),
    pr: offset(offset_of!(Registers, pr)),
    gbr: offset(offset_of!(Registers, gbr)),
    mach: offset(offset_of!(Registers, mach)),
    macl: offset(offset_of!(Registers, macl)),
};

#[allow(clippy::cast_possible_truncation)]
const fn offset(bytes: usize) -> u32 {
    assert!(bytes < size_of::<Registers>() && bytes % 4 == 0);
    bytes as u32
}

/// Offset of `Rn` (`0..16`).
#[allow(clippy::cast_possible_truncation)]
const fn reg(n: usize) -> u32 {
    LAYOUT.r + 4 * n as u32
}

/// How an access forms its address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Address {
    Register(usize),
    PreDecrement(usize),
    PostIncrement(usize),
    /// `R0 + Rn`.
    Indexed(usize),
    Displaced(usize, u32),
    Global(u32),
    /// From the instruction after the next one.
    Relative(u32),
}

/// A load or a store between memory and one register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Memory {
    store: bool,
    size: Size,
    address: Address,
    /// Offset of the register.
    register: u32,
}

/// What the code generator knows about an instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Form {
    Int(IntOp),
    Branch(BranchOp),
    Memory(Memory),
    Mova,
    LdcVbr,
    StcVbr,
}

impl Form {
    /// Whether the result depends on the address of the instruction.
    const fn is_relative(self) -> bool {
        matches!(
            self,
            Self::Mova
                | Self::Memory(Memory {
                    address: Address::Relative(_),
                    ..
                })
        )
    }
}

/// The form of `word`, or `None` if the interpreter has to run it: an access
/// that reads and writes, `MAC`, what writes SR, and every exception.
#[allow(clippy::too_many_lines)]
fn form_of(word: u16) -> Option<Form> {
    use Address as A;
    use Size::{Byte, Long, Word};

    let n = sh::rn(word);
    let m = sh::rm(word);
    let disp4 = sh::disp4(word);
    let disp8 = sh::imm8(word);
    let load = |size, address, register| {
        Form::Memory(Memory {
            store: false,
            size,
            address,
            register,
        })
    };
    let store = |size, address, register| {
        Form::Memory(Memory {
            store: true,
            size,
            address,
            register,
        })
    };
    let op = decode(word);
    if let Some(branch) = branch_op(op) {
        return Some(Form::Branch(branch));
    }
    if let Some(int) = int_op(op) {
        return Some(Form::Int(int));
    }
    Some(match op {
        I::LoadB => load(Byte, A::Register(m), reg(n)),
        I::LoadW => load(Word, A::Register(m), reg(n)),
        I::LoadL => load(Long, A::Register(m), reg(n)),
        I::PopB => load(Byte, A::PostIncrement(m), reg(n)),
        I::PopW => load(Word, A::PostIncrement(m), reg(n)),
        I::PopL => load(Long, A::PostIncrement(m), reg(n)),
        I::LoadIndexB => load(Byte, A::Indexed(m), reg(n)),
        I::LoadIndexW => load(Word, A::Indexed(m), reg(n)),
        I::LoadIndexL => load(Long, A::Indexed(m), reg(n)),
        I::LoadDispB => load(Byte, A::Displaced(m, disp4), reg(0)),
        I::LoadDispW => load(Word, A::Displaced(m, 2 * disp4), reg(0)),
        I::LoadDispL => load(Long, A::Displaced(m, 4 * disp4), reg(n)),
        I::LoadGlobalB => load(Byte, A::Global(disp8), reg(0)),
        I::LoadGlobalW => load(Word, A::Global(2 * disp8), reg(0)),
        I::LoadGlobalL => load(Long, A::Global(4 * disp8), reg(0)),
        I::LoadPcW => load(Word, A::Relative(2 * disp8), reg(n)),
        I::LoadPcL => load(Long, A::Relative(4 * disp8), reg(n)),
        I::PopGbr => load(Long, A::PostIncrement(n), LAYOUT.gbr),
        I::PopVbr => load(Long, A::PostIncrement(n), OFF_VBR),
        I::PopMach => load(Long, A::PostIncrement(n), LAYOUT.mach),
        I::PopMacl => load(Long, A::PostIncrement(n), LAYOUT.macl),
        I::PopPr => load(Long, A::PostIncrement(n), LAYOUT.pr),
        I::StoreB => store(Byte, A::Register(n), reg(m)),
        I::StoreW => store(Word, A::Register(n), reg(m)),
        I::StoreL => store(Long, A::Register(n), reg(m)),
        I::PushB => store(Byte, A::PreDecrement(n), reg(m)),
        I::PushW => store(Word, A::PreDecrement(n), reg(m)),
        I::PushL => store(Long, A::PreDecrement(n), reg(m)),
        I::StoreIndexB => store(Byte, A::Indexed(n), reg(m)),
        I::StoreIndexW => store(Word, A::Indexed(n), reg(m)),
        I::StoreIndexL => store(Long, A::Indexed(n), reg(m)),
        I::StoreDispB => store(Byte, A::Displaced(m, disp4), reg(0)),
        I::StoreDispW => store(Word, A::Displaced(m, 2 * disp4), reg(0)),
        I::StoreDispL => store(Long, A::Displaced(n, 4 * disp4), reg(m)),
        I::StoreGlobalB => store(Byte, A::Global(disp8), reg(0)),
        I::StoreGlobalW => store(Word, A::Global(2 * disp8), reg(0)),
        I::StoreGlobalL => store(Long, A::Global(4 * disp8), reg(0)),
        I::PushSr => store(Long, A::PreDecrement(n), LAYOUT.sr),
        I::PushGbr => store(Long, A::PreDecrement(n), LAYOUT.gbr),
        I::PushVbr => store(Long, A::PreDecrement(n), OFF_VBR),
        I::PushMach => store(Long, A::PreDecrement(n), LAYOUT.mach),
        I::PushMacl => store(Long, A::PreDecrement(n), LAYOUT.macl),
        I::PushPr => store(Long, A::PreDecrement(n), LAYOUT.pr),
        I::Mova => Form::Mova,
        I::LdcVbr => Form::LdcVbr,
        I::StcVbr => Form::StcVbr,
        _ => return None,
    })
}

/// The shared form of a branch.
const fn branch_op(op: I) -> Option<BranchOp> {
    Some(match op {
        I::Bt => BranchOp::Bt,
        I::Bf => BranchOp::Bf,
        I::Bts => BranchOp::Bts,
        I::Bfs => BranchOp::Bfs,
        I::Bra => BranchOp::Bra,
        I::Bsr => BranchOp::Bsr,
        I::Braf => BranchOp::Braf,
        I::Bsrf => BranchOp::Bsrf,
        I::Jmp => BranchOp::Jmp,
        I::Jsr => BranchOp::Jsr,
        I::Rts => BranchOp::Rts,
        _ => return None,
    })
}

/// The shared form of an instruction that only reads and writes registers.
#[allow(clippy::too_many_lines)]
const fn int_op(op: I) -> Option<IntOp> {
    Some(match op {
        I::MovImm => IntOp::MovImm,
        I::Mov => IntOp::Mov,
        I::Movt => IntOp::Movt,
        I::SwapB => IntOp::SwapB,
        I::SwapW => IntOp::SwapW,
        I::Xtrct => IntOp::Xtrct,
        I::Add => IntOp::Add,
        I::AddImm => IntOp::AddImm,
        I::Sub => IntOp::Sub,
        I::Addc => IntOp::Addc,
        I::Addv => IntOp::Addv,
        I::Subc => IntOp::Subc,
        I::Subv => IntOp::Subv,
        I::Negc => IntOp::Negc,
        I::Neg => IntOp::Neg,
        I::Eq => IntOp::CmpEq,
        I::EqImm => IntOp::CmpEqImm,
        I::Hs => IntOp::CmpHs,
        I::Hi => IntOp::CmpHi,
        I::Ge => IntOp::CmpGe,
        I::Gt => IntOp::CmpGt,
        I::Pz => IntOp::CmpPz,
        I::Pl => IntOp::CmpPl,
        I::Str => IntOp::CmpStr,
        I::Dt => IntOp::Dt,
        I::Extub => IntOp::ExtuB,
        I::Extuw => IntOp::ExtuW,
        I::Extsb => IntOp::ExtsB,
        I::Extsw => IntOp::ExtsW,
        I::Div0u => IntOp::Div0u,
        I::Div0s => IntOp::Div0s,
        I::Div1 => IntOp::Div1,
        I::Tst => IntOp::Tst,
        I::And => IntOp::And,
        I::Xor => IntOp::Xor,
        I::Or => IntOp::Or,
        I::Not => IntOp::Not,
        I::Tsti => IntOp::TstImm,
        I::Andi => IntOp::AndImm,
        I::Xori => IntOp::XorImm,
        I::Ori => IntOp::OrImm,
        I::Shll => IntOp::Shll,
        I::Shlr => IntOp::Shlr,
        I::Shal => IntOp::Shal,
        I::Shar => IntOp::Shar,
        I::Rotl => IntOp::Rotl,
        I::Rotr => IntOp::Rotr,
        I::Rotcl => IntOp::Rotcl,
        I::Rotcr => IntOp::Rotcr,
        I::Shll2 => IntOp::Shll2,
        I::Shlr2 => IntOp::Shlr2,
        I::Shll8 => IntOp::Shll8,
        I::Shlr8 => IntOp::Shlr8,
        I::Shll16 => IntOp::Shll16,
        I::Shlr16 => IntOp::Shlr16,
        I::Clrt => IntOp::Clrt,
        I::Sett => IntOp::Sett,
        I::Nop => IntOp::Nop,
        I::Mulu => IntOp::MuluW,
        I::Muls => IntOp::MulsW,
        I::Mul => IntOp::MulL,
        I::Dmulu => IntOp::DmuluL,
        I::Dmuls => IntOp::DmulsL,
        I::Clrmac => IntOp::Clrmac,
        I::StcSr => IntOp::StcSr,
        I::StcGbr => IntOp::StcGbr,
        I::StsPr => IntOp::StsPr,
        I::StsMach => IntOp::StsMach,
        I::StsMacl => IntOp::StsMacl,
        I::LdcGbr => IntOp::LdcGbr,
        I::LdsPr => IntOp::LdsPr,
        I::LdsMach => IntOp::LdsMach,
        I::LdsMacl => IntOp::LdsMacl,
        _ => return None,
    })
}

/// One instruction at its address.
#[derive(Clone, Copy, Debug)]
struct Placed {
    pc: u32,
    word: u16,
    form: Form,
}

/// One instruction of a region, with the slot if it is a delayed branch.
#[derive(Clone, Copy, Debug)]
struct Step {
    op: Placed,
    slot: Option<Placed>,
}

impl Step {
    /// The line that the last instruction of a taken branch runs from.
    fn last_line(&self) -> u32 {
        line_of(self.slot.map_or(self.op.pc, |slot| slot.pc))
    }

    /// Where the branch goes if that does not depend on a register.
    fn static_target(&self) -> Option<u32> {
        let Form::Branch(op) = self.op.form else {
            return None;
        };
        match op {
            BranchOp::Bt | BranchOp::Bf | BranchOp::Bts | BranchOp::Bfs => {
                Some(branch8_target(self.op.pc, self.op.word))
            }
            BranchOp::Bra | BranchOp::Bsr => Some(branch12_target(self.op.pc, self.op.word)),
            _ => None,
        }
    }
}

const fn line_of(pc: u32) -> u32 {
    pc & !15
}

/// The code of one cache line that a region was made from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Line {
    pub(crate) address: u32,
    bytes: u128,
    /// The bits of `bytes` that hold instructions of the region. The rest can
    /// change: data often shares a line with code.
    mask: u128,
}

impl Line {
    /// Whether `bytes` still hold the code.
    pub(crate) fn matches(&self, bytes: [u8; 16]) -> bool {
        (u128::from_be_bytes(bytes) ^ self.bytes) & self.mask == 0
    }
}

/// A piece of guest code that becomes one piece of host code.
#[derive(Clone, Debug)]
pub(crate) struct Region {
    entry: u32,
    steps: BTreeMap<u32, Step>,
    lines: Vec<Line>,
}

/// Reads code while a region is planned.
struct Reader<F> {
    peek: F,
    lines: BTreeMap<u32, Option<[u8; 16]>>,
}

impl<F: FnMut(u32) -> Option<[u8; 16]>> Reader<F> {
    fn word(&mut self, pc: u32) -> Option<u16> {
        // Only the cached space has lines.
        if pc >> 29 != 0 {
            return None;
        }
        let line = line_of(pc);
        if !self.lines.contains_key(&line) {
            if self.lines.len() == MAX_LINES {
                return None;
            }
            let bytes = (self.peek)(line);
            self.lines.insert(line, bytes);
        }
        let bytes = self.lines[&line]?;
        let at = (pc & 0xe) as usize;
        Some(u16::from_be_bytes([bytes[at], bytes[at + 1]]))
    }

    fn placed(&mut self, pc: u32) -> Option<Placed> {
        let word = self.word(pc)?;
        let form = form_of(word)?;
        Some(Placed { pc, word, form })
    }

    /// The instruction at `pc`, if the code generator can do all of it.
    fn step(&mut self, pc: u32) -> Option<Step> {
        let op = self.placed(pc)?;
        let mut step = Step { op, slot: None };
        if let Form::Branch(branch) = op.form
            && !matches!(branch, BranchOp::Bt | BranchOp::Bf)
        {
            let slot = self.placed(pc.wrapping_add(2))?;
            if matches!(slot.form, Form::Branch(_)) {
                return None;
            }
            // In a slot the base is the target, which has to be known here.
            if slot.form.is_relative() && step.static_target().is_none() {
                return None;
            }
            step.slot = Some(slot);
        }
        Some(step)
    }
}

impl Region {
    /// Plans the region that starts at `entry`. `peek` gives the 16 bytes of a
    /// line of the cached space, or `None` where no code can be read.
    ///
    /// Returns `None` if the first instruction is not for host code.
    pub(crate) fn plan(entry: u32, peek: impl FnMut(u32) -> Option<[u8; 16]>) -> Option<Self> {
        if entry & 1 != 0 {
            return None;
        }
        let mut reader = Reader {
            peek,
            lines: BTreeMap::new(),
        };
        let mut steps = BTreeMap::new();
        let mut open = VecDeque::from([entry]);
        while let Some(start) = open.pop_front() {
            let mut pc = start;
            while steps.len() < MAX_STEPS && !steps.contains_key(&pc) {
                let Some(step) = reader.step(pc) else { break };
                steps.insert(pc, step);
                if let Form::Branch(op) = step.op.form {
                    let followed = !matches!(op, BranchOp::Bsr);
                    if let Some(target) = step.static_target().filter(|_| followed) {
                        open.push_back(target);
                    }
                    if !is_conditional(op) {
                        break;
                    }
                }
                pc = pc.wrapping_add(2);
            }
        }
        if steps.is_empty() {
            return None;
        }
        let mut masks: BTreeMap<u32, u128> = BTreeMap::new();
        for step in steps.values() {
            for pc in core::iter::once(step.op.pc).chain(step.slot.map(|slot| slot.pc)) {
                *masks.entry(line_of(pc)).or_default() |= 0xffff << (112 - 8 * (pc & 0xe));
            }
        }
        let lines = masks
            .into_iter()
            .map(|(address, mask)| Line {
                address,
                bytes: u128::from_be_bytes(
                    reader.lines[&address].expect("a line that an instruction came from"),
                ),
                mask,
            })
            .collect();
        Some(Self {
            entry,
            steps,
            lines,
        })
    }

    /// The code that the host code depends on.
    pub(crate) fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// Instructions of the region, without the slots.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.steps.len()
    }

    /// Builds the host code as IR.
    ///
    /// # Errors
    /// Returns [`IrValidateError`] if the result is not valid IR, which would be
    /// a defect of this module.
    pub(crate) fn lower(&self) -> Result<IrBlock, IrValidateError> {
        Lowering::new(self).run()
    }
}

const fn is_conditional(op: BranchOp) -> bool {
    matches!(
        op,
        BranchOp::Bt | BranchOp::Bf | BranchOp::Bts | BranchOp::Bfs
    )
}

// `exit_aux`: the address of the next instruction in the low half if it is a
// slot, and these flags.
/// The next instruction is a slot, and `next_pc` is where its branch goes.
const IN_SLOT: u64 = 1 << 32;
/// The access of the next instruction did not happen, but its issue was paid.
const FAILED: u64 = 1 << 33;
/// The word of the last instruction that retired is in the top 16 bits.
const HAS_WORD: u64 = 1 << 34;
const WORD_SHIFT: u32 = 48;

/// Where the host code left the region.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Exit {
    /// The next instruction.
    pub(crate) pc: u32,
    /// Where the branch goes, if the next instruction is its slot.
    pub(crate) slot: Option<u32>,
    /// The issue of the next instruction was paid and has to be given back.
    pub(crate) unpaid: bool,
    /// The last instruction that retired, if it is not in `Registers::pc`.
    pub(crate) word: Option<u16>,
}

impl Exit {
    #[allow(clippy::cast_possible_truncation)]
    pub(crate) fn decode(next_pc: u64, aux: u64) -> Self {
        let in_slot = aux & IN_SLOT != 0;
        Self {
            pc: if in_slot { aux as u32 } else { next_pc as u32 },
            slot: in_slot.then_some(next_pc as u32),
            unpaid: aux & FAILED != 0,
            word: (aux & HAS_WORD != 0).then_some((aux >> WORD_SHIFT) as u16),
        }
    }
}

/// The instruction that the code is at, for an exit before it.
#[derive(Clone, Copy)]
struct Place {
    pc: u32,
    /// The target of its branch if it is a slot.
    target: Option<BranchTarget>,
    /// The instruction before it, if the code did not write its word yet.
    previous: Option<u16>,
}

impl Place {
    fn exit_op(&self, flags: u64) -> IrOp {
        let mut aux = flags;
        if let Some(word) = self.previous {
            aux |= HAS_WORD | u64::from(word) << WORD_SHIFT;
        }
        let kind = ExitKind::Branch;
        match self.target {
            None => IrOp::Exit {
                kind,
                next_pc: u64::from(self.pc),
                aux,
            },
            Some(target) => {
                let aux = aux | IN_SLOT | u64::from(self.pc);
                match target {
                    BranchTarget::Static(target) => IrOp::Exit {
                        kind,
                        next_pc: u64::from(target),
                        aux,
                    },
                    BranchTarget::Dynamic(next_pc) => IrOp::ExitDynamic { kind, next_pc, aux },
                }
            }
        }
    }
}

/// The two ways into an instruction that a branch of the region goes to.
#[derive(Clone, Copy)]
struct Labels {
    /// From the same line.
    near: LabelId,
    /// From another line: looks the line up first.
    far: LabelId,
}

struct Lowering<'a> {
    region: &'a Region,
    int: ShIntEmitter,
    /// Addresses in the order of the code. It starts with the entry.
    order: Vec<u32>,
    labels: BTreeMap<u32, Labels>,
    /// Targets of the jumps between lines.
    far: BTreeSet<u32>,
    /// Targets whose `far` label is bound where the instruction is.
    bound: BTreeSet<u32>,
    /// Exits that are out of the way of the code.
    cold: Vec<(LabelId, IrOp)>,
}

impl<'a> Lowering<'a> {
    fn new(region: &'a Region) -> Self {
        let mut int = ShIntEmitter::new(LAYOUT, true);
        let steps = &region.steps;
        let order: Vec<u32> = steps
            .range(region.entry..)
            .chain(steps.range(..region.entry))
            .map(|(&pc, _)| pc)
            .collect();
        let leaders: BTreeSet<u32> = region
            .steps
            .values()
            .filter_map(Step::static_target)
            .filter(|target| region.steps.contains_key(target))
            .chain([region.entry])
            .collect();
        let labels = leaders
            .into_iter()
            .map(|pc| {
                let near = int.b.label();
                let far = int.b.label();
                (pc, Labels { near, far })
            })
            .collect();
        Self {
            region,
            int,
            order,
            labels,
            far: BTreeSet::new(),
            bound: BTreeSet::new(),
            cold: Vec::new(),
        }
    }

    fn run(mut self) -> Result<IrBlock, IrValidateError> {
        let mut at = 0;
        // Whether the code before `at` runs on into it.
        let mut falls = false;
        while let Some(&pc) = self.order.get(at) {
            let labels = self.labels.get(&pc).copied();
            if !falls || line_of(pc) == pc {
                if let Some(labels) = labels {
                    self.int.b.bind_label(labels.far);
                    self.bound.insert(pc);
                }
                self.fetch(Place {
                    pc,
                    target: None,
                    previous: None,
                });
            }
            if let Some(labels) = labels {
                self.int.b.bind_label(labels.near);
            }
            (at, falls) = self.segment(at);
        }
        // The code runs on into the other targets. They get their look-up here.
        let stubs: Vec<u32> = self.far.difference(&self.bound).copied().collect();
        for pc in stubs {
            let labels = self.labels[&pc];
            self.int.b.bind_label(labels.far);
            self.fetch(Place {
                pc,
                target: None,
                previous: None,
            });
            self.int.b.push(IrOp::Jump {
                target: labels.near,
            });
        }
        for (label, exit) in core::mem::take(&mut self.cold) {
            self.int.b.bind_label(label);
            self.int.b.push(exit);
        }
        self.int.b.build()
    }

    /// Emits the segment that starts at `order[first]`. Returns where the next
    /// one starts and whether this one runs on into it.
    fn segment(&mut self, first: usize) -> (usize, bool) {
        let region = self.region;
        let start = self.order[first];
        let mut steps = vec![region.steps[&start]];
        let (last, next) = loop {
            let last = steps[steps.len() - 1];
            let next = last.op.pc.wrapping_add(2);
            let follows = self.order.get(first + steps.len()) == Some(&next);
            if matches!(last.op.form, Form::Memory(_) | Form::Branch(_))
                || !follows
                || line_of(next) == next
                || self.labels.contains_key(&next)
            {
                break (last, follows.then_some(next));
            }
            steps.push(region.steps[&next]);
        };

        // The slot of a branch that is always taken is a part of the segment. The
        // slot of a conditional branch costs its clock where the branch is taken,
        // but the clock has to be there.
        let near_slot = last
            .slot
            .is_some_and(|_| last.last_line() == line_of(last.op.pc));
        let conditional = matches!(last.op.form, Form::Branch(op) if is_conditional(op));
        #[allow(clippy::cast_possible_truncation)]
        let own = steps.len() as u32;
        let clocks = own + u32::from(near_slot && !conditional);
        self.int.b.push(IrOp::CheckBudget {
            min_cycles: own + u32::from(near_slot),
            exit_pc: u64::from(start),
        });
        self.int.b.push(IrOp::SubCycles {
            cycles: clocks,
            instructions: clocks,
        });

        for step in &steps[..steps.len() - 1] {
            self.straight(step.op, step.op.pc.wrapping_add(4));
        }
        let mut falls = true;
        if let Form::Branch(op) = last.op.form {
            self.branch(op, &last, near_slot);
            falls = is_conditional(op);
        } else {
            let place = Place {
                pc: last.op.pc,
                target: None,
                previous: steps.len().checked_sub(2).map(|i| steps[i].op.word),
            };
            self.instruction(last.op, last.op.pc.wrapping_add(4), place);
        }
        let at = first + steps.len();
        if falls && next.is_none() {
            self.go(line_of(last.op.pc), last.op.pc.wrapping_add(2));
            falls = false;
        }
        (at, falls)
    }

    /// Emits an instruction that is not a branch and writes its word.
    fn instruction(&mut self, op: Placed, base: u32, place: Place) {
        if let Form::Memory(memory) = op.form {
            self.memory(memory, base, place);
        } else {
            self.straight(op, base);
        }
        self.write_word(op.word);
    }

    /// Emits an instruction that only works on registers. `base` is the address
    /// that `MOVA` counts from.
    fn straight(&mut self, op: Placed, base: u32) {
        match op.form {
            Form::Int(int) => self.int.emit(int, op.word),
            Form::Mova => {
                let address = (base & !3).wrapping_add(4 * sh::imm8(op.word));
                let value = self.int.b.const_u32(address);
                self.int.store_r(0, value);
            }
            Form::LdcVbr => {
                let value = self.int.load_r(sh::rn(op.word));
                self.int.store_guest32(OFF_VBR, value);
            }
            Form::StcVbr => {
                let value = self.int.load_guest32(OFF_VBR);
                self.int.store_r(sh::rn(op.word), value);
            }
            Form::Memory(_) | Form::Branch(_) => {
                unreachable!("a segment ends with an access or a branch")
            }
        }
    }

    /// Emits a branch with its slot. The code goes on after it if the branch is
    /// conditional.
    fn branch(&mut self, op: BranchOp, step: &Step, near_slot: bool) {
        let Placed { pc, word, .. } = step.op;
        let Some(slot) = step.slot else {
            self.write_word(word);
            let not_taken = self.int.emit_not_taken_jump(op);
            self.go(line_of(pc), branch8_target(pc, word));
            self.int.b.bind_label(not_taken);
            return;
        };
        let not_taken = is_conditional(op).then(|| {
            self.write_word(word);
            self.int.emit_not_taken_jump(op)
        });
        let target = self.int.latch_branch_target(pc, op, word);
        let mut place = Place {
            pc: slot.pc,
            target: Some(target),
            previous: Some(word),
        };
        if !near_slot {
            if not_taken.is_none() {
                self.write_word(word);
            }
            place.previous = None;
            self.fetch(place);
        }
        if !near_slot || not_taken.is_some() {
            self.int.b.push(IrOp::SubCycles {
                cycles: 1,
                instructions: 1,
            });
        }
        let base = match target {
            BranchTarget::Static(target) => target.wrapping_add(2),
            // `Reader::step` lets no relative instruction through.
            BranchTarget::Dynamic(_) => 0,
        };
        self.instruction(slot, base, place);
        match target {
            BranchTarget::Static(target) => self.go(line_of(slot.pc), target),
            BranchTarget::Dynamic(_) => self.int.emit_branch_exit(target, 0),
        }
        if let Some(not_taken) = not_taken {
            self.int.b.bind_label(not_taken);
        }
    }

    /// Goes to `target` from an instruction in the line `from`.
    fn go(&mut self, from: u32, target: u32) {
        match self.labels.get(&target) {
            Some(labels) => {
                let target = if line_of(target) == from {
                    labels.near
                } else {
                    self.far.insert(target);
                    labels.far
                };
                self.int.b.push(IrOp::Jump { target });
            }
            None => self.int.emit_branch_exit(BranchTarget::Static(target), 0),
        }
    }

    /// Looks up the line of the instruction at `place`.
    fn fetch(&mut self, place: Place) {
        let line = line_of(place.pc);
        let index = self
            .region
            .lines
            .binary_search_by_key(&line, |line| line.address)
            .expect("every instruction has its line");
        let index = self.int.b.const_u64(index as u64);
        let zero = self.int.b.const_u64(0);
        let left = self.call(FETCH, [index, zero, zero]);
        self.leave_if(Cond::Ne, left, zero, place.exit_op(0));
    }

    /// Emits a load or a store. Nothing is written if the access fails.
    fn memory(&mut self, memory: Memory, base: u32, place: Place) {
        let size = memory.size as u32;
        let address = match memory.address {
            Address::Register(n) | Address::PostIncrement(n) => self.int.load_r(n),
            Address::PreDecrement(n) => {
                let rn = self.int.load_r(n);
                self.add_const(rn, size.wrapping_neg())
            }
            Address::Indexed(n) => {
                let lhs = self.int.load_r(0);
                let rhs = self.int.load_r(n);
                let dst = self.int.b.vreg();
                self.int.b.push(IrOp::Add {
                    width: Width::W32,
                    dst,
                    lhs,
                    rhs,
                });
                dst
            }
            Address::Displaced(n, disp) => {
                let rn = self.int.load_r(n);
                self.add_const(rn, disp)
            }
            Address::Global(disp) => {
                let gbr = self.int.load_guest32(LAYOUT.gbr);
                self.add_const(gbr, disp)
            }
            Address::Relative(disp) => {
                let base = if memory.size == Size::Long {
                    base & !3
                } else {
                    base
                };
                self.int.b.const_u32(base.wrapping_add(disp))
            }
        };
        let size_arg = self.int.b.const_u32(size);
        if memory.store {
            let value = self.int.load_guest32(memory.register);
            let left = self.call(STORE, [address, value, size_arg]);
            let zero = self.int.b.const_u64(0);
            self.leave_if(Cond::Ne, left, zero, place.exit_op(FAILED));
            if let Address::PreDecrement(n) = memory.address {
                self.int.store_r(n, address);
            }
        } else {
            let value = self.call(LOAD, [address, size_arg, size_arg]);
            let failed = self.int.b.const_u64(LOAD_FAILED);
            self.leave_if(Cond::Uge, value, failed, place.exit_op(FAILED));
            // The order matters for `@Rn+,Rn`: the value wins.
            if let Address::PostIncrement(n) = memory.address {
                let after = self.add_const(address, size);
                self.int.store_r(n, after);
            }
            self.int.store_guest32(memory.register, value);
        }
    }

    fn add_const(&mut self, lhs: VReg, value: u32) -> VReg {
        if value == 0 {
            return lhs;
        }
        let rhs = self.int.b.const_u32(value);
        let dst = self.int.b.vreg();
        self.int.b.push(IrOp::Add {
            width: Width::W32,
            dst,
            lhs,
            rhs,
        });
        dst
    }

    fn call(&mut self, helper: HelperId, args: [VReg; 3]) -> VReg {
        let dst = self.int.b.vreg();
        self.int.b.push(IrOp::CallHelper {
            helper,
            dst: Some(dst),
            args,
        });
        dst
    }

    /// Leaves the region with `exit` if `lhs <cond> rhs`.
    fn leave_if(&mut self, cond: Cond, lhs: VReg, rhs: VReg, exit: IrOp) {
        let width = Width::W64;
        if matches!(exit, IrOp::ExitDynamic { .. }) {
            // Kept here, so that the target does not have to live until the end.
            let stay = self.int.b.label();
            let cond = match cond {
                Cond::Uge => Cond::Ult,
                _ => Cond::Eq,
            };
            self.int.b.push(IrOp::CondBranch {
                width,
                cond,
                lhs,
                rhs,
                target: stay,
            });
            self.int.b.push(exit);
            self.int.b.bind_label(stay);
        } else {
            let target = self.int.b.label();
            self.int.b.push(IrOp::CondBranch {
                width,
                cond,
                lhs,
                rhs,
                target,
            });
            self.cold.push((target, exit));
        }
    }

    fn write_word(&mut self, word: u16) {
        let value = self.int.b.const_u32(u32::from(word));
        self.int.store_guest32(OFF_LAST_WORD, value);
    }
}
