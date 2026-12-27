// SPDX-License-Identifier: MPL-2.0
//! Instruction-stepped executor of the `PowerPC` 603: the exact
//! interpreter's first cut (plan decision D2).
//!
//! One call to [`Cpu::step`] runs one part of an instruction, with at most
//! one access outside the processor (note 11). [`Cpu::run_instruction`]
//! runs all the parts of one. Implemented: integer arithmetic and logic,
//! rotates and shifts, compares, condition register logic, branches, traps,
//! system call and `rfi`, register moves, byte / halfword / word loads and
//! stores with their update, indexed and byte-reversed forms, `lmw` /
//! `stmw`, the string instructions, `lwarx` / `stwcx.`, the TLB
//! instructions, `dcbz`, floating point (`fpu`), the trace exception and
//! the instruction address breakpoint.
//!
//! Not implemented, reported as [`Step::Unimplemented`]: the bus transfer
//! of `eciwx` / `ecowx`, and loads and stores to a direct-store segment. Not
//! modelled: instruction timing (the executor counts instructions only;
//! `timing` has the table), the caches (the cache instructions other than
//! `dcbz` only translate their address) and little-endian mode.
//!
//! Numbered notes:
//!
//! 1. A divide by zero, and `0x8000_0000 / -1`, leave an undefined value in
//!    `rD` \[2] ch. 8. This executor writes zero, as the reference emulator
//!    does for every model but the 601 \[7]. What the 603 leaves is U-5009.
//! 2. An access that crosses a page boundary translates both pages before
//!    any byte moves, so a miss on the second page leaves memory untouched.
//!    Whether the 603 can store to the first page before faulting on the
//!    second is U-5010.
//! 3. `rfi` restores the `MSR` bits listed in `reg::msr::SAVED` and clears
//!    `TGPR` and `POW` \[2] p. 8-155.
//! 4. The string instructions move one byte in each part, so an exception
//!    part of the way through leaves the registers or the memory already
//!    moved changed; the architecture allows this and the instruction is
//!    restarted from its beginning \[2] ch. 8. A load string whose range
//!    of registers includes `rA` or `rB` is an invalid form; this executor
//!    performs it as written (U-5006).
//! 5. A bus error on an instruction fetch stops the processor: the 603
//!    repeats the fetch before it takes the machine check, and the second
//!    error arrives while the first is pending \[3] p. C-21.
//! 6. `stwcx.` stores whenever a reservation exists, whatever its address,
//!    and translates its address as a store in either case \[1] p. 2-38,
//!    table 5-8.
//! 7. The cache instructions translate: `dcbst`, `dcbf` and `icbi` as
//!    loads, `dcbi` and `dcbz` as stores. `dcbt` and `dcbtst` take a TLB
//!    miss, which loads the entry, and ignore a protection violation \[1]
//!    p. 5-22, table 5-8, \[2] ch. 8. All do nothing in a direct-store
//!    segment \[3] p. C-18.
//! 8. `lmw`, `stmw`, `lwarx` and `stwcx.` need a word-aligned address. The
//!    two multiples report the address plus 4 in `DAR` \[1] p. 4-29.
//! 9. Trace: with `MSR[SE]` set, every instruction that completes except
//!    `rfi` and `isync`; with `MSR[BE]` set, every branch, taken or not. An
//!    instruction that raises another exception is not traced \[1] p. 4-10,
//!    4-32, \[2] p. 6-33. The bits that count are those in force when the
//!    instruction started, so an `mtmsr` that sets `SE` is not traced and
//!    the instruction after it is; the manuals do not state this.
//! 10. The breakpoint is taken before the instruction at the address in
//!     `IABR` bits 0-29 while bit 30 is set, and precedes every exception of
//!     that instruction but those of its fetch \[1] p. 4-8, 4-35. It is in
//!     force at once after `mtspr`; the hardware needs a context
//!     synchronising instruction in between \[1] p. 4-36.
//! 11. The first part takes a pending interrupt, or fetches and decodes. An
//!     instruction that moves no data also ends there. Each later part moves
//!     one datum: a register of `lmw` / `stmw`, a byte of a string or of an
//!     access that crosses a page, a word of `dcbz`, or the whole datum of
//!     any other load or store. [`Transfer`] holds what is needed to go on.
//!     Interrupts wait for the end of the instruction. `stwcx.` tests its
//!     reservation in the part that stores.

use top_state::Pod;

use crate::bus::{Access, Bus, Size};
use crate::decode::{Insn, Op, decode, rotate_mask};
use crate::exception::{Exception, Fault, ProgramCause, TlbMiss, alignment, dsisr, isi};
use crate::mmu::{self, Tlb};
use crate::observe::Observer;
use crate::reg::{
    EAR_IMPLEMENTED, PVR_603_VERSION, Registers, cr, fpscr, hid0, iabr, msr, spr, xer,
};

/// Bytes a reservation covers \[1] p. 2-37.
pub(crate) const RESERVATION: u32 = 32;

/// Input levels and pending requests sampled at instruction boundaries
/// (crate header, note 7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent pins and latches"
)]
pub struct Lines {
    /// Level of the external interrupt input.
    #[id(1)]
    pub external: bool,
    /// Level of the system management interrupt input.
    #[id(2)]
    pub system_management: bool,
    /// Set when the decrementer passes from zero to all ones; cleared when
    /// the exception is taken.
    #[id(3)]
    pub decrementer: bool,
    #[id(4)]
    soft_reset_asserted: bool,
    #[id(5)]
    soft_reset_pending: bool,
}

impl Lines {
    /// Drive `SRESET` (`true` pulls the pin low). A falling edge stays
    /// pending even if the pin is released before the instruction ends.
    pub fn set_soft_reset(&mut self, asserted: bool) {
        self.soft_reset_pending |= asserted && !self.soft_reset_asserted;
        self.soft_reset_asserted = asserted;
    }
}

/// An instruction that moves data, between two of its parts (note 11). All
/// fields are zero between instructions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Transfer {
    /// An instruction is open; the registers are those of its middle.
    #[id(1)]
    pub active: bool,
    /// The instruction.
    #[id(2)]
    pub word: u32,
    /// Data moved so far.
    #[id(3)]
    pub index: u32,
    /// First address of an instruction that moves several data: effective,
    /// or physical for `dcbz`. It is saved because the data can replace the
    /// registers it came from.
    #[id(4)]
    pub address: u32,
    /// Bytes loaded so far of a datum that crosses a page.
    #[id(5)]
    pub value: u64,
}

impl Transfer {
    /// No instruction is open.
    pub const IDLE: Self = Self {
        active: false,
        word: 0,
        index: 0,
        address: 0,
        value: 0,
    };

    /// Whether the executor can leave this state, with `xer` in the register.
    pub(crate) fn reachable(&self, xer: u32) -> bool {
        if !self.active {
            return *self == Self::IDLE;
        }
        let i = Insn(self.word);
        let op = decode(self.word);
        if !moves_data(op) {
            return false;
        }
        if self.index == 0 {
            return self.address == 0 && self.value == 0;
        }
        let (count, alignment) = match op {
            Op::Lmw | Op::Stmw => (32 - i.d() as u32, 4),
            Op::Lswi | Op::Stswi => (immediate_count(i), 1),
            Op::Lswx | Op::Stswx => (xer & xer::COUNT, 1),
            Op::Dcbz => (BLOCK_WORDS, 32),
            // Aligned to its size, so it never crosses a page.
            Op::Lwarx
            | Op::Stwcx
            | Op::Lfs
            | Op::Lfsu
            | Op::Lfsx
            | Op::Lfsux
            | Op::Stfs
            | Op::Stfsu
            | Op::Stfsx
            | Op::Stfsux
            | Op::Stfiwx => return false,
            // An access that crosses a page, one byte at a time.
            _ => {
                let size = datum(op).bytes();
                let loaded = if is_store(op) { 0 } else { 8 * self.index };
                return self.index < size && self.address == 0 && self.value >> loaded == 0;
            }
        };
        self.index < count && self.address % alignment == 0 && self.value == 0
    }
}

/// Words that `dcbz` clears.
const BLOCK_WORDS: u32 = 8;

/// Byte count of `lswi` and `stswi`: 0 means 32.
const fn immediate_count(i: Insn) -> u32 {
    if i.b() == 0 { 32 } else { i.b() as u32 }
}

/// Register and shift of byte `index` of a string.
const fn string_place(i: Insn, index: u32) -> (usize, u32) {
    ((i.d() + index as usize / 4) & 31, 24 - 8 * (index % 4))
}

/// Whether the instruction makes data accesses, which run in parts of their
/// own (note 11).
const fn moves_data(op: Op) -> bool {
    use Op as O;
    is_store(op)
        || matches!(
            op,
            O::Lbz
                | O::Lbzu
                | O::Lbzx
                | O::Lbzux
                | O::Lhz
                | O::Lhzu
                | O::Lhzx
                | O::Lhzux
                | O::Lha
                | O::Lhau
                | O::Lhax
                | O::Lhaux
                | O::Lhbrx
                | O::Lwz
                | O::Lwzu
                | O::Lwzx
                | O::Lwzux
                | O::Lwbrx
                | O::Lwarx
                | O::Lmw
                | O::Lswi
                | O::Lswx
                | O::Lfs
                | O::Lfsu
                | O::Lfsx
                | O::Lfsux
                | O::Lfd
                | O::Lfdu
                | O::Lfdx
                | O::Lfdux
        )
}

const fn is_store(op: Op) -> bool {
    use Op as O;
    matches!(
        op,
        O::Stb
            | O::Stbu
            | O::Stbx
            | O::Stbux
            | O::Sth
            | O::Sthu
            | O::Sthx
            | O::Sthux
            | O::Sthbrx
            | O::Stw
            | O::Stwu
            | O::Stwx
            | O::Stwux
            | O::Stwbrx
            | O::Stwcx
            | O::Stmw
            | O::Stswi
            | O::Stswx
            | O::Stfs
            | O::Stfsu
            | O::Stfsx
            | O::Stfsux
            | O::Stfd
            | O::Stfdu
            | O::Stfdx
            | O::Stfdux
            | O::Stfiwx
            | O::Dcbz
    )
}

/// Size of one datum of a load or store that is not a multiple.
const fn datum(op: Op) -> Size {
    use Op as O;
    match op {
        O::Lbz | O::Lbzu | O::Lbzx | O::Lbzux | O::Stb | O::Stbu | O::Stbx | O::Stbux => Size::Byte,
        O::Lhz
        | O::Lhzu
        | O::Lhzx
        | O::Lhzux
        | O::Lha
        | O::Lhau
        | O::Lhax
        | O::Lhaux
        | O::Lhbrx
        | O::Sth
        | O::Sthu
        | O::Sthx
        | O::Sthux
        | O::Sthbrx => Size::Half,
        O::Lfd | O::Lfdu | O::Lfdx | O::Lfdux | O::Stfd | O::Stfdu | O::Stfdx | O::Stfdux => {
            Size::Double
        }
        _ => Size::Word,
    }
}

/// Result of one [`Cpu::step`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The instruction is not complete: the next call runs its next part.
    /// `pc` still points at it.
    Continues(Op),
    /// The instruction completed.
    Executed(Op),
    /// The instruction completed and the trace exception was taken after
    /// it; `pc` is at the vector.
    Traced(Op),
    /// An exception was taken; `pc` is at its vector.
    Exception(Exception),
    /// This executor does not implement the instruction, or its access to
    /// a direct-store segment. `pc` still points at it. Only a multiple or
    /// string transfer that enters such a segment has moved data.
    Unimplemented(Op),
    /// The processor stops: a machine check with `MSR[ME]` clear, or a bus
    /// error on an instruction fetch (note 5).
    Checkstop,
}

pub(crate) enum Flow {
    /// The instruction has more parts.
    Continues,
    Next,
    Jump(u32),
    Unimplemented,
}

/// A `PowerPC` 603.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cpu {
    pub reg: Registers,
    pub itlb: Tlb,
    pub dtlb: Tlb,
    pub lines: Lines,
    /// The instruction in progress between two calls of [`Self::step`].
    pub(crate) transfer: Transfer,
    /// Lower half of the processor version register (U-5001).
    pub revision: u16,
}

impl Cpu {
    /// A processor in its hard-reset state.
    #[must_use]
    pub const fn new(revision: u16) -> Self {
        Self {
            reg: Registers::reset(),
            itlb: Tlb::new(),
            dtlb: Tlb::new(),
            lines: Lines {
                external: false,
                system_management: false,
                decrementer: false,
                soft_reset_asserted: false,
                soft_reset_pending: false,
            },
            transfer: Transfer::IDLE,
            revision,
        }
    }

    /// Hard reset.
    pub fn reset(&mut self) {
        *self = Self::new(self.revision);
    }

    /// Advance the time base and the decrementer by `ticks` steps (one
    /// step is four bus clocks, `reg::BUS_CLOCKS_PER_TIMEBASE_TICK`).
    pub fn advance_timebase(&mut self, ticks: u64) {
        self.reg.tb = self.reg.tb.wrapping_add(ticks);
        if ticks > u64::from(self.reg.dec) {
            self.lines.decrementer = true;
        }
        self.reg.dec = self.reg.dec.wrapping_sub(ticks as u32);
    }

    /// Another device writes `bytes` bytes at a physical address.
    /// A write into the reserved block clears the reservation.
    pub fn snoop_write(&mut self, address: u32, bytes: u32) {
        let block = |address: u32| address & !(RESERVATION - 1);
        let first = block(address);
        let last = block(address.wrapping_add(bytes.saturating_sub(1)));
        if self.reg.reserve_address.wrapping_sub(first) <= last.wrapping_sub(first) {
            self.reg.reserve_valid = false;
        }
    }

    /// Whether the next [`Self::step`] starts an instruction. Interrupts are
    /// taken, and the program counter may be changed from outside, only
    /// then.
    #[must_use]
    pub const fn at_boundary(&self) -> bool {
        !self.transfer.active
    }

    /// The instruction in progress between two parts, if one is.
    #[must_use]
    pub const fn open_word(&self) -> Option<u32> {
        if self.transfer.active {
            Some(self.transfer.word)
        } else {
            None
        }
    }

    /// Execute one instruction with all its parts, or take one pending
    /// interrupt. For a host that has nothing to do between two accesses.
    /// Never returns [`Step::Continues`].
    pub fn run_instruction<B: Bus>(&mut self, bus: &mut B) -> Step {
        loop {
            let step = self.step(bus);
            if !matches!(step, Step::Continues(_)) {
                return step;
            }
        }
    }

    /// Run one part of an instruction, with at most one access to `bus`, or
    /// take one pending interrupt (note 11).
    pub fn step<B: Bus>(&mut self, bus: &mut B) -> Step {
        self.step_observed(bus, &mut ())
    }

    /// [`Self::step`], reported to `observer`.
    pub fn step_observed<B: Bus, O: Observer>(&mut self, bus: &mut B, observer: &mut O) -> Step {
        let step = self.advance(bus, observer);
        match step {
            Step::Exception(exception) => observer.exception(&self.reg, exception),
            Step::Traced(_) => observer.exception(&self.reg, Exception::Trace),
            Step::Continues(_) | Step::Executed(_) | Step::Unimplemented(_) | Step::Checkstop => {}
        }
        step
    }

    fn advance<B: Bus, O: Observer>(&mut self, bus: &mut B, observer: &mut O) -> Step {
        let pc = self.reg.pc;
        if self.transfer.active {
            let word = self.transfer.word;
            return self.part(bus, decode(word), Insn(word), pc);
        }
        if let Some(exception) = self.pending() {
            exception.enter(&mut self.reg, pc);
            return Step::Exception(exception);
        }
        let word = match self.fetch(bus, pc) {
            Ok(word) => word,
            // A fetch never reports a fault that needs the instruction.
            Err(fault) => return self.fail(fault, Op::Illegal, pc),
        };
        // Note 10.
        if self.reg.iabr & iabr::ENABLE != 0 && (self.reg.iabr ^ pc) & iabr::ADDRESS == 0 {
            return self.take(Exception::InstructionBreakpoint, pc);
        }
        observer.instruction(&self.reg, word);
        let op = decode(word);
        if moves_data(op) {
            self.transfer = Transfer {
                active: true,
                word,
                ..Transfer::IDLE
            };
            return Step::Continues(op);
        }
        self.part(bus, op, Insn(word), pc)
    }

    /// Execute `op`, or its next part. An open instruction leaves `MSR` as
    /// it was at its start until it completes.
    fn part<B: Bus>(&mut self, bus: &mut B, op: Op, i: Insn, pc: u32) -> Step {
        let started = self.reg.msr;
        let flow = self.execute(bus, op, i, pc);
        if !matches!(flow, Ok(Flow::Continues)) {
            self.transfer = Transfer::IDLE;
        }
        match flow {
            Ok(Flow::Continues) => Step::Continues(op),
            Ok(Flow::Next) => self.complete(op, started, pc.wrapping_add(4)),
            Ok(Flow::Jump(target)) => self.complete(op, started, target),
            Ok(Flow::Unimplemented) => Step::Unimplemented(op),
            Err(fault) => self.fail(fault, op, pc),
        }
    }

    /// The instruction `op`, started with the state `started`, is done and
    /// `next` follows it.
    fn complete(&mut self, op: Op, started: u32, next: u32) -> Step {
        const MODES: u32 = msr::FE0 | msr::FE1;
        self.reg.pc = next;
        // `exception` header, note 1.
        if matches!(op, Op::Mtmsr | Op::Rfi)
            && started & MODES == 0
            && self.reg.msr & MODES != 0
            && self.reg.fpscr & fpscr::FEX != 0
        {
            let exception = Exception::Program(ProgramCause::PendingFloatingPoint);
            exception.enter(&mut self.reg, next);
            return Step::Exception(exception);
        }
        // Note 9.
        let single = started & msr::SE != 0 && !matches!(op, Op::Rfi | Op::Isync);
        let branch = started & msr::BE != 0 && matches!(op, Op::B | Op::Bc | Op::Bclr | Op::Bcctr);
        if single || branch {
            Exception::Trace.enter(&mut self.reg, next);
            return Step::Traced(op);
        }
        Step::Executed(op)
    }

    fn fail(&mut self, fault: Fault, op: Op, pc: u32) -> Step {
        match fault {
            Fault::Exception(exception) => self.take(exception, pc),
            Fault::DirectStore | Fault::Attributes => Step::Unimplemented(op),
            Fault::Checkstop => Step::Checkstop,
        }
    }

    /// Take one pending edge or sample an enabled level (crate note 7).
    fn pending(&mut self) -> Option<Exception> {
        if self.lines.soft_reset_pending {
            self.lines.soft_reset_pending = false;
            return Some(Exception::SystemReset);
        }
        if self.reg.msr & msr::EE == 0 {
            return None;
        }
        if self.lines.system_management {
            return Some(Exception::SystemManagement);
        }
        if self.lines.external {
            return Some(Exception::External);
        }
        if self.lines.decrementer {
            self.lines.decrementer = false;
            return Some(Exception::Decrementer);
        }
        None
    }

    /// Take a synchronous exception raised by the instruction at `pc`.
    fn take(&mut self, exception: Exception, pc: u32) -> Step {
        if exception == Exception::MachineCheck && self.reg.msr & msr::ME == 0 {
            return Step::Checkstop;
        }
        let resume = if exception.resumes_after() {
            pc.wrapping_add(4)
        } else {
            pc
        };
        exception.enter(&mut self.reg, resume);
        Step::Exception(exception)
    }

    /// Translate an effective address (`mmu` header).
    ///
    /// # Errors
    /// The DSI, ISI or TLB miss exception the access raises, or
    /// [`Fault::DirectStore`].
    pub fn translate(&mut self, ea: u32, access: Access) -> Result<u32, Fault> {
        self.resolve(ea, access, 0)
    }

    /// Translate; memory with any of the storage attributes `refused` is
    /// [`Fault::Attributes`]. The order of the checks is \[1] table 4-3.
    fn resolve(&mut self, ea: u32, access: Access, refused: u32) -> Result<u32, Fault> {
        let instruction = access == Access::Fetch;
        let write = access == Access::Write;
        let enable = if instruction { msr::IR } else { msr::DR };
        if self.reg.msr & enable == 0 {
            return Ok(ea);
        }
        let supervisor = self.reg.supervisor();
        let bats = if instruction {
            &self.reg.ibat
        } else {
            &self.reg.dbat
        };
        if let Some(hit) = mmu::bat_lookup(bats, ea, supervisor) {
            return if !hit.permission.allows(write) {
                Err(Self::protection(ea, instruction, write).into())
            } else if hit.attributes & refused != 0 {
                Err(Fault::Attributes)
            } else {
                Ok(hit.physical)
            };
        }
        let segment = self.reg.sr[(ea >> 28) as usize];
        if instruction && segment & (mmu::SR_T | mmu::SR_N) != 0 {
            return Err(Exception::Isi {
                srr1: isi::NO_EXECUTE,
            }
            .into());
        }
        if segment & mmu::SR_T != 0 {
            return Err(Fault::DirectStore);
        }
        let vsid = segment & mmu::SR_VSID;
        let key_bit = if supervisor { mmu::SR_KS } else { mmu::SR_KP };
        let key = segment & key_bit != 0;
        let (found, way) = {
            let tlb = if instruction {
                &mut self.itlb
            } else {
                &mut self.dtlb
            };
            (tlb.lookup(vsid, ea), tlb.victim_way(ea))
        };
        if let Some(entry) = found {
            if entry.pte_low & refused != 0 {
                return Err(Fault::Attributes);
            }
            if !mmu::page_permission(key, entry.pte_low & mmu::PTE_PP).allows(write) {
                return Err(Self::protection(ea, instruction, write).into());
            }
            // Crate header, note 2: a store through an entry whose changed
            // bit is clear goes to the store-miss handler.
            if !write || entry.pte_low & mmu::PTE_C != 0 {
                return Ok((entry.pte_low & mmu::PTE_RPN) | (ea & 0xFFF));
            }
        }
        let hash = mmu::primary_hash(vsid, ea);
        self.reg.hash1 = mmu::pteg_address(self.reg.sdr1, hash);
        self.reg.hash2 = mmu::pteg_address(self.reg.sdr1, !hash & 0x0007_FFFF);
        let compare = mmu::compare_word(vsid, ea);
        if instruction {
            self.reg.imiss = ea;
            self.reg.icmp = compare;
        } else {
            self.reg.dmiss = ea;
            self.reg.dcmp = compare;
        }
        Err(Exception::TlbMiss(TlbMiss {
            instruction,
            store: write,
            way,
        })
        .into())
    }

    const fn protection(ea: u32, instruction: bool, write: bool) -> Exception {
        if instruction {
            Exception::Isi {
                srr1: isi::PROTECTION,
            }
        } else {
            let store = if write { dsisr::STORE } else { 0 };
            Exception::Dsi {
                dar: ea,
                dsisr: dsisr::PROTECTION | store,
            }
        }
    }

    /// Resolve a fetch, including the guarded storage check, without
    /// reading the bus. Like [`Self::translate`], this updates the TLB
    /// replacement state and miss registers. Inspect a clone for debugging.
    ///
    /// # Errors
    /// The instruction storage or instruction TLB miss exception.
    pub fn fetch_address(&mut self, pc: u32) -> Result<u32, Fault> {
        // Guarded memory cannot be executed \[1] table 5-3.
        match self.resolve(pc, Access::Fetch, mmu::PTE_G) {
            Err(Fault::Attributes) => Err(Exception::Isi {
                srr1: isi::NO_EXECUTE,
            }
            .into()),
            other => other,
        }
    }

    fn fetch<B: Bus>(&mut self, bus: &mut B, pc: u32) -> Result<u32, Fault> {
        let physical = self.fetch_address(pc)?;
        // Note 5.
        bus.read(physical, Size::Word, Access::Fetch)
            .map(|word| word as u32)
            .map_err(|_| Fault::Checkstop)
    }

    /// Count one more datum moved. True while fewer than `count` are.
    const fn more(&mut self, count: u32) -> bool {
        self.transfer.index += 1;
        self.transfer.index < count
    }

    /// [`Self::load_wide`] for at most a word.
    fn load<B: Bus>(&mut self, bus: &mut B, ea: u32, size: Size) -> Result<Option<u32>, Fault> {
        self.load_wide(bus, ea, size)
            .map(|value| value.map(|value| value as u32))
    }

    /// Load a word or a byte that cannot cross a page.
    fn load_whole<B: Bus>(&mut self, bus: &mut B, ea: u32, size: Size) -> Result<u32, Fault> {
        let physical = self.translate(ea, Access::Read)?;
        bus.read(physical, size, Access::Read)
            .map(|value| value as u32)
            .map_err(|_| Exception::MachineCheck.into())
    }

    /// Load `size` bytes from an effective address. `None` while a datum
    /// that crosses a page has bytes left for the next part.
    pub(crate) fn load_wide<B: Bus>(
        &mut self,
        bus: &mut B,
        ea: u32,
        size: Size,
    ) -> Result<Option<u64>, Fault> {
        let bytes = size.bytes();
        if (ea & 0xFFF) + bytes <= 0x1000 {
            let physical = self.translate(ea, Access::Read)?;
            return bus
                .read(physical, size, Access::Read)
                .map(Some)
                .map_err(|_| Exception::MachineCheck.into());
        }
        let offset = self.transfer.index;
        if offset == 0 {
            // Note 2: translate both pages first.
            self.translate(ea, Access::Read)?;
            self.translate(ea.wrapping_add(bytes - 1), Access::Read)?;
        }
        let byte = self.load_whole(bus, ea.wrapping_add(offset), Size::Byte)?;
        self.transfer.value = (self.transfer.value << 8) | u64::from(byte & 0xFF);
        Ok((!self.more(bytes)).then_some(self.transfer.value))
    }

    /// Store at most a word: the low `size` bytes of `value`. False while
    /// bytes are left for the next part.
    fn store<B: Bus>(
        &mut self,
        bus: &mut B,
        ea: u32,
        size: Size,
        value: u32,
    ) -> Result<bool, Fault> {
        self.store_wide(bus, ea, size, u64::from(value))
    }

    /// Store the low `size` bytes of `value`. False while a datum that
    /// crosses a page has bytes left for the next part.
    pub(crate) fn store_wide<B: Bus>(
        &mut self,
        bus: &mut B,
        ea: u32,
        size: Size,
        value: u64,
    ) -> Result<bool, Fault> {
        let bytes = size.bytes();
        if (ea & 0xFFF) + bytes <= 0x1000 {
            let physical = self.translate(ea, Access::Write)?;
            return bus
                .write(physical, size, value)
                .map(|()| true)
                .map_err(|_| Exception::MachineCheck.into());
        }
        let offset = self.transfer.index;
        if offset == 0 {
            self.translate(ea, Access::Write)?;
            self.translate(ea.wrapping_add(bytes - 1), Access::Write)?;
        }
        let physical = self.translate(ea.wrapping_add(offset), Access::Write)?;
        let byte = (value >> (8 * (bytes - 1 - offset))) & 0xFF;
        bus.write(physical, Size::Byte, byte)
            .map_err(|_| Exception::MachineCheck)?;
        Ok(!self.more(bytes))
    }

    /// The refusal of a direct-store segment by the reservation and external
    /// control instructions \[1] table 5-4, \[3] p. C-18.
    const fn wrong_access(ea: u32, write: bool) -> Exception {
        let store = if write { dsisr::STORE } else { 0 };
        Exception::Dsi {
            dar: ea,
            dsisr: dsisr::WRONG_ACCESS | store,
        }
    }

    /// `rA` as a base register: zero when the field is 0.
    pub(crate) const fn base(&self, i: Insn) -> u32 {
        if i.a() == 0 { 0 } else { self.reg.gpr[i.a()] }
    }

    /// First address and byte count of a string instruction: `NB` (0 means
    /// 32) for the immediate forms, `XER` bits 25-31 for the indexed forms.
    fn string_operands(&self, i: Insn, immediate: bool) -> (u32, u32) {
        if immediate {
            (self.base(i), immediate_count(i))
        } else {
            let ea = self.base(i).wrapping_add(self.reg.gpr[i.b()]);
            (ea, self.reg.xer & xer::COUNT)
        }
    }

    /// First address of `lmw` and `stmw` (note 8).
    fn multiple_address(&self, i: Insn) -> Result<u32, Exception> {
        let ea = self.base(i).wrapping_add(i.simm());
        if ea.trailing_zeros() >= 2 {
            Ok(ea)
        } else {
            Err(alignment(i.0, ea.wrapping_add(4)))
        }
    }

    /// Translate the block that `dcbz` clears. `None` in a direct-store
    /// segment, where it does nothing (note 7). Memory that is write-through
    /// or not cached, and a locked data cache, raise the alignment exception
    /// \[1] table 5-4.
    fn block_to_clear(&mut self, i: Insn, ea: u32) -> Result<Option<u32>, Fault> {
        let locked = self.reg.hid0 & hid0::DLOCK != 0;
        match self.resolve(ea, Access::Write, mmu::PTE_W | mmu::PTE_I) {
            Ok(physical) if !locked => Ok(Some(physical & !31)),
            Ok(_) | Err(Fault::Attributes) => Err(alignment(i.0, ea).into()),
            Err(Fault::DirectStore) => Ok(None),
            Err(fault) => Err(fault),
        }
    }

    fn privileged(&self) -> Result<(), Exception> {
        if self.reg.supervisor() {
            Ok(())
        } else {
            Err(Exception::Program(ProgramCause::Privileged))
        }
    }

    /// `rD = a + b + carry_in` with the optional carry, overflow and record
    /// effects.
    #[allow(
        clippy::too_many_arguments,
        reason = "one flag per architectural side effect"
    )]
    fn add(
        &mut self,
        i: Insn,
        a: u32,
        b: u32,
        carry_in: u32,
        carry: bool,
        overflow: bool,
        record: bool,
    ) {
        let wide = u64::from(a) + u64::from(b) + u64::from(carry_in);
        let result = wide as u32;
        if carry {
            self.reg.set_carry(wide >> 32 != 0);
        }
        if overflow {
            self.reg
                .set_overflow((a ^ result) & (b ^ result) & 0x8000_0000 != 0);
        }
        self.reg.gpr[i.d()] = result;
        if record {
            self.reg.record(result);
        }
    }

    /// Write a logical or shift result to `rA`.
    fn logical(&mut self, i: Insn, result: u32, record: bool) {
        self.reg.gpr[i.a()] = result;
        if record {
            self.reg.record(result);
        }
    }

    fn compare_signed(&mut self, field: u32, a: i32, b: i32) {
        let order = match a.cmp(&b) {
            core::cmp::Ordering::Less => cr::LT,
            core::cmp::Ordering::Greater => cr::GT,
            core::cmp::Ordering::Equal => cr::EQ,
        };
        let so = u32::from(self.reg.xer & xer::SO != 0);
        self.reg.set_cr_field(field, order | so);
    }

    fn compare_unsigned(&mut self, field: u32, a: u32, b: u32) {
        let order = match a.cmp(&b) {
            core::cmp::Ordering::Less => cr::LT,
            core::cmp::Ordering::Greater => cr::GT,
            core::cmp::Ordering::Equal => cr::EQ,
        };
        let so = u32::from(self.reg.xer & xer::SO != 0);
        self.reg.set_cr_field(field, order | so);
    }

    /// Evaluate the `BO` / `BI` fields of a conditional branch. `count`
    /// is false for `bcctr`, which never decrements `CTR`.
    fn branch_taken(&mut self, i: Insn, count: bool) -> bool {
        let bo = i.d() as u32;
        let mut counter_ok = true;
        if count && bo & 4 == 0 {
            self.reg.ctr = self.reg.ctr.wrapping_sub(1);
            counter_ok = (self.reg.ctr != 0) != (bo & 2 != 0);
        }
        let condition_ok = bo & 16 != 0 || self.reg.cr_bit(i.a() as u32) == (bo & 8 != 0);
        counter_ok && condition_ok
    }

    fn trap(to: u32, a: u32, b: u32) -> Result<(), Exception> {
        let (sa, sb) = (a as i32, b as i32);
        let hit = (to & 16 != 0 && sa < sb)
            || (to & 8 != 0 && sa > sb)
            || (to & 4 != 0 && a == b)
            || (to & 2 != 0 && a < b)
            || (to & 1 != 0 && a > b);
        if hit {
            Err(Exception::Program(ProgramCause::Trap))
        } else {
            Ok(())
        }
    }

    fn read_spr(&self, number: u32) -> Result<u32, Exception> {
        if number & 0x10 != 0 {
            self.privileged()?;
        }
        let r = &self.reg;
        Ok(match number {
            spr::XER => r.xer,
            spr::LR => r.lr,
            spr::CTR => r.ctr,
            spr::DSISR => r.dsisr,
            spr::DAR => r.dar,
            spr::DEC => r.dec,
            spr::SDR1 => r.sdr1,
            spr::SRR0 => r.srr0,
            spr::SRR1 => r.srr1,
            spr::SPRG0..=spr::SPRG3 => r.sprg[(number - spr::SPRG0) as usize],
            spr::EAR => r.ear,
            spr::TBL_READ => r.tb as u32,
            spr::TBU_READ => (r.tb >> 32) as u32,
            spr::PVR => PVR_603_VERSION | u32::from(self.revision),
            528..=535 => {
                let index = (number - spr::IBAT0U) as usize;
                r.ibat[index / 2][index % 2]
            }
            536..=543 => {
                let index = (number - spr::DBAT0U) as usize;
                r.dbat[index / 2][index % 2]
            }
            spr::DMISS => r.dmiss,
            spr::DCMP => r.dcmp,
            spr::HASH1 => r.hash1,
            spr::HASH2 => r.hash2,
            spr::IMISS => r.imiss,
            spr::ICMP => r.icmp,
            spr::RPA => r.rpa,
            spr::HID0 => r.hid0,
            spr::IABR => r.iabr,
            _ => return Err(Exception::Program(ProgramCause::Illegal)),
        })
    }

    fn write_spr(&mut self, number: u32, value: u32) -> Result<(), Exception> {
        if number & 0x10 != 0 {
            self.privileged()?;
        }
        let r = &mut self.reg;
        match number {
            spr::XER => r.xer = value & xer::IMPLEMENTED,
            spr::LR => r.lr = value,
            spr::CTR => r.ctr = value,
            spr::DSISR => r.dsisr = value,
            spr::DAR => r.dar = value,
            spr::DEC => {
                // Bit 0 going from 0 to 1 is a request, written or counted
                // \[2] p. 6-32.
                self.lines.decrementer |= !r.dec & value & 0x8000_0000 != 0;
                r.dec = value;
            }
            spr::SDR1 => r.sdr1 = value,
            spr::SRR0 => r.srr0 = value,
            spr::SRR1 => r.srr1 = value,
            spr::SPRG0..=spr::SPRG3 => r.sprg[(number - spr::SPRG0) as usize] = value,
            spr::EAR => r.ear = value & EAR_IMPLEMENTED,
            spr::TBL_WRITE => r.tb = (r.tb & !0xFFFF_FFFF) | u64::from(value),
            spr::TBU_WRITE => r.tb = (r.tb & 0xFFFF_FFFF) | (u64::from(value) << 32),
            528..=535 => {
                let index = (number - spr::IBAT0U) as usize;
                r.ibat[index / 2][index % 2] = value;
            }
            536..=543 => {
                let index = (number - spr::DBAT0U) as usize;
                r.dbat[index / 2][index % 2] = value;
            }
            spr::DMISS => r.dmiss = value,
            spr::DCMP => r.dcmp = value,
            spr::HASH1 => r.hash1 = value,
            spr::HASH2 => r.hash2 = value,
            spr::IMISS => r.imiss = value,
            spr::ICMP => r.icmp = value,
            spr::RPA => r.rpa = value,
            spr::HID0 => r.hid0 = value,
            spr::IABR => r.iabr = value,
            _ => return Err(Exception::Program(ProgramCause::Illegal)),
        }
        Ok(())
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one arm per instruction, in table order"
    )]
    fn execute<B: Bus>(&mut self, bus: &mut B, op: Op, i: Insn, pc: u32) -> Result<Flow, Fault> {
        use Op as O;
        let (rs, ra, rb) = (
            self.reg.gpr[i.d()],
            self.reg.gpr[i.a()],
            self.reg.gpr[i.b()],
        );
        let ca = self.reg.carry();
        let (rc, oe) = (i.rc(), i.oe());
        match op {
            // The 603 decodes `tlbia` as illegal \[1] p. 5-17.
            O::Illegal | O::Tlbia => {
                return Err(Exception::Program(ProgramCause::Illegal).into());
            }

            // Integer arithmetic.
            O::Addi => self.reg.gpr[i.d()] = self.base(i).wrapping_add(i.simm()),
            O::Addis => self.reg.gpr[i.d()] = self.base(i).wrapping_add(i.uimm() << 16),
            O::Addic => self.add(i, ra, i.simm(), 0, true, false, false),
            O::AddicRc => self.add(i, ra, i.simm(), 0, true, false, true),
            O::Subfic => self.add(i, !ra, i.simm(), 1, true, false, false),
            O::Mulli => self.reg.gpr[i.d()] = ra.wrapping_mul(i.simm()),
            O::Add => self.add(i, ra, rb, 0, false, oe, rc),
            O::Addc => self.add(i, ra, rb, 0, true, oe, rc),
            O::Adde => self.add(i, ra, rb, ca, true, oe, rc),
            O::Addze => self.add(i, ra, 0, ca, true, oe, rc),
            O::Addme => self.add(i, ra, u32::MAX, ca, true, oe, rc),
            O::Subf => self.add(i, !ra, rb, 1, false, oe, rc),
            O::Subfc => self.add(i, !ra, rb, 1, true, oe, rc),
            O::Subfe => self.add(i, !ra, rb, ca, true, oe, rc),
            O::Subfze => self.add(i, !ra, 0, ca, true, oe, rc),
            O::Subfme => self.add(i, !ra, u32::MAX, ca, true, oe, rc),
            O::Neg => self.add(i, !ra, 0, 1, false, oe, rc),
            O::Mullw => {
                let product = i64::from(ra as i32) * i64::from(rb as i32);
                let result = product as u32;
                if oe {
                    self.reg.set_overflow(product != i64::from(result as i32));
                }
                self.reg.gpr[i.d()] = result;
                if rc {
                    self.reg.record(result);
                }
            }
            O::Mulhw => {
                let result = ((i64::from(ra as i32) * i64::from(rb as i32)) >> 32) as u32;
                self.reg.gpr[i.d()] = result;
                if rc {
                    self.reg.record(result);
                }
            }
            O::Mulhwu => {
                let result = ((u64::from(ra) * u64::from(rb)) >> 32) as u32;
                self.reg.gpr[i.d()] = result;
                if rc {
                    self.reg.record(result);
                }
            }
            O::Divw | O::Divwu => {
                let invalid = rb == 0 || (op == O::Divw && ra == 0x8000_0000 && rb == u32::MAX);
                // Note 1: the undefined quotient is written as zero.
                let result = if invalid {
                    0
                } else if op == O::Divw {
                    ((ra as i32) / (rb as i32)) as u32
                } else {
                    ra / rb
                };
                if oe {
                    self.reg.set_overflow(invalid);
                }
                self.reg.gpr[i.d()] = result;
                if rc {
                    self.reg.record(result);
                }
            }

            // Logic. The source is rS (bits 6-10), the target rA.
            O::Ori => self.logical(i, rs | i.uimm(), false),
            O::Oris => self.logical(i, rs | (i.uimm() << 16), false),
            O::Xori => self.logical(i, rs ^ i.uimm(), false),
            O::Xoris => self.logical(i, rs ^ (i.uimm() << 16), false),
            O::AndiRc => self.logical(i, rs & i.uimm(), true),
            O::AndisRc => self.logical(i, rs & (i.uimm() << 16), true),
            O::And => self.logical(i, rs & rb, rc),
            O::Andc => self.logical(i, rs & !rb, rc),
            O::Or => self.logical(i, rs | rb, rc),
            O::Orc => self.logical(i, rs | !rb, rc),
            O::Xor => self.logical(i, rs ^ rb, rc),
            O::Nor => self.logical(i, !(rs | rb), rc),
            O::Nand => self.logical(i, !(rs & rb), rc),
            O::Eqv => self.logical(i, !(rs ^ rb), rc),
            O::Extsb => self.logical(i, rs as u8 as i8 as i32 as u32, rc),
            O::Extsh => self.logical(i, rs as u16 as i16 as i32 as u32, rc),
            O::Cntlzw => self.logical(i, rs.leading_zeros(), rc),

            // Rotates and shifts.
            O::Rlwinm => {
                let mask = rotate_mask(i.c() as u32, i.me());
                self.logical(i, rs.rotate_left(i.b() as u32) & mask, rc);
            }
            O::Rlwnm => {
                let mask = rotate_mask(i.c() as u32, i.me());
                self.logical(i, rs.rotate_left(rb & 31) & mask, rc);
            }
            O::Rlwimi => {
                let mask = rotate_mask(i.c() as u32, i.me());
                self.logical(i, (rs.rotate_left(i.b() as u32) & mask) | (ra & !mask), rc);
            }
            O::Slw => {
                let count = rb & 0x3F;
                self.logical(i, if count > 31 { 0 } else { rs << count }, rc);
            }
            O::Srw => {
                let count = rb & 0x3F;
                self.logical(i, if count > 31 { 0 } else { rs >> count }, rc);
            }
            O::Sraw | O::Srawi => {
                let count = if op == O::Sraw {
                    rb & 0x3F
                } else {
                    i.b() as u32
                };
                let negative = rs & 0x8000_0000 != 0;
                let (result, lost) = if count > 31 {
                    (if negative { u32::MAX } else { 0 }, rs != 0)
                } else {
                    (
                        ((rs as i32) >> count) as u32,
                        rs & !(u32::MAX << count) != 0,
                    )
                };
                self.reg.set_carry(negative && lost);
                self.logical(i, result, rc);
            }

            // Compares.
            O::Cmpi => self.compare_signed(i.crfd(), ra as i32, i.simm() as i32),
            O::Cmpli => self.compare_unsigned(i.crfd(), ra, i.uimm()),
            O::Cmp => self.compare_signed(i.crfd(), ra as i32, rb as i32),
            O::Cmpl => self.compare_unsigned(i.crfd(), ra, rb),

            // Condition register.
            O::Crand
            | O::Cror
            | O::Crxor
            | O::Crnand
            | O::Crnor
            | O::Creqv
            | O::Crandc
            | O::Crorc => {
                let a = self.reg.cr_bit(i.a() as u32);
                let b = self.reg.cr_bit(i.b() as u32);
                let value = match op {
                    O::Crand => a & b,
                    O::Cror => a | b,
                    O::Crxor => a ^ b,
                    O::Crnand => !(a & b),
                    O::Crnor => !(a | b),
                    O::Creqv => !(a ^ b),
                    O::Crandc => a && !b,
                    _ => a || !b,
                };
                let mask = 0x8000_0000_u32 >> i.d();
                self.reg.cr = (self.reg.cr & !mask) | if value { mask } else { 0 };
            }
            O::Mcrf => {
                let value = (self.reg.cr >> (28 - 4 * i.crfs())) & 0xF;
                self.reg.set_cr_field(i.crfd(), value);
            }
            O::Mcrxr => {
                self.reg.set_cr_field(i.crfd(), self.reg.xer >> 28);
                self.reg.xer &= 0x0FFF_FFFF;
            }
            O::Mfcr => self.reg.gpr[i.d()] = self.reg.cr,
            O::Mtcrf => {
                let mut mask = 0;
                for field in 0..8_u32 {
                    if i.crm() & (0x80_u32 >> field) != 0 {
                        mask |= 0xF000_0000_u32 >> (4 * field);
                    }
                }
                self.reg.cr = (self.reg.cr & !mask) | (rs & mask);
            }

            // Branches.
            O::B => {
                let target = if i.aa() {
                    i.li()
                } else {
                    pc.wrapping_add(i.li())
                };
                if i.rc() {
                    self.reg.lr = pc.wrapping_add(4);
                }
                return Ok(Flow::Jump(target));
            }
            O::Bc => {
                let taken = self.branch_taken(i, true);
                if i.rc() {
                    self.reg.lr = pc.wrapping_add(4);
                }
                if taken {
                    let target = if i.aa() {
                        i.bd()
                    } else {
                        pc.wrapping_add(i.bd())
                    };
                    return Ok(Flow::Jump(target));
                }
            }
            O::Bclr | O::Bcctr => {
                let taken = self.branch_taken(i, op == O::Bclr);
                let register = if op == O::Bclr {
                    self.reg.lr
                } else {
                    self.reg.ctr
                };
                let target = register & !3;
                if i.rc() {
                    self.reg.lr = pc.wrapping_add(4);
                }
                if taken {
                    return Ok(Flow::Jump(target));
                }
            }

            // Traps and system linkage.
            O::Twi => Self::trap(i.d() as u32, ra, i.simm())?,
            O::Tw => Self::trap(i.d() as u32, ra, rb)?,
            O::Sc => return Err(Exception::SystemCall.into()),
            O::Rfi => {
                self.privileged()?;
                // Note 3.
                let keep = self.reg.msr & !(msr::SAVED | msr::TGPR | msr::POW);
                let target = self.reg.srr0 & !3;
                self.reg.set_msr(keep | (self.reg.srr1 & msr::SAVED));
                return Ok(Flow::Jump(target));
            }

            // Register moves.
            O::Mfmsr => {
                self.privileged()?;
                self.reg.gpr[i.d()] = self.reg.msr;
            }
            O::Mtmsr => {
                self.privileged()?;
                self.reg.set_msr(rs);
            }
            // The 603 ignores the bit that tells these two apart \[1]
            // p. 2-38.
            O::Mfspr | O::Mftb => self.reg.gpr[i.d()] = self.read_spr(i.spr())?,
            O::Mtspr => self.write_spr(i.spr(), rs)?,
            O::Mfsr => {
                self.privileged()?;
                self.reg.gpr[i.d()] = self.reg.sr[i.sr()];
            }
            O::Mtsr => {
                self.privileged()?;
                self.reg.sr[i.sr()] = rs;
            }
            O::Mfsrin => {
                self.privileged()?;
                self.reg.gpr[i.d()] = self.reg.sr[(rb >> 28) as usize];
            }
            O::Mtsrin => {
                self.privileged()?;
                self.reg.sr[(rb >> 28) as usize] = rs;
            }

            // Loads. Update forms write the address to rA afterwards.
            O::Lbz | O::Lbzu | O::Lhz | O::Lhzu | O::Lha | O::Lhau | O::Lwz | O::Lwzu => {
                let update = matches!(op, O::Lbzu | O::Lhzu | O::Lhau | O::Lwzu);
                let base = if update { ra } else { self.base(i) };
                let ea = base.wrapping_add(i.simm());
                let size = match op {
                    O::Lbz | O::Lbzu => Size::Byte,
                    O::Lwz | O::Lwzu => Size::Word,
                    _ => Size::Half,
                };
                let Some(mut value) = self.load(bus, ea, size)? else {
                    return Ok(Flow::Continues);
                };
                if matches!(op, O::Lha | O::Lhau) {
                    value = value as u16 as i16 as i32 as u32;
                }
                self.reg.gpr[i.d()] = value;
                if update {
                    self.reg.gpr[i.a()] = ea;
                }
            }
            O::Lbzx
            | O::Lbzux
            | O::Lhzx
            | O::Lhzux
            | O::Lhax
            | O::Lhaux
            | O::Lwzx
            | O::Lwzux
            | O::Lhbrx
            | O::Lwbrx => {
                let update = matches!(op, O::Lbzux | O::Lhzux | O::Lhaux | O::Lwzux);
                let base = if update { ra } else { self.base(i) };
                let ea = base.wrapping_add(rb);
                let size = match op {
                    O::Lbzx | O::Lbzux => Size::Byte,
                    O::Lwzx | O::Lwzux | O::Lwbrx => Size::Word,
                    _ => Size::Half,
                };
                let Some(mut value) = self.load(bus, ea, size)? else {
                    return Ok(Flow::Continues);
                };
                match op {
                    O::Lhax | O::Lhaux => value = value as u16 as i16 as i32 as u32,
                    O::Lhbrx => value = u32::from((value as u16).swap_bytes()),
                    O::Lwbrx => value = value.swap_bytes(),
                    _ => {}
                }
                self.reg.gpr[i.d()] = value;
                if update {
                    self.reg.gpr[i.a()] = ea;
                }
            }

            O::Lwarx => {
                let ea = self.base(i).wrapping_add(rb);
                if ea & 3 != 0 {
                    return Err(alignment(i.0, ea).into());
                }
                let physical = self
                    .translate(ea, Access::Read)
                    .map_err(|fault| fault.or_direct_store(Self::wrong_access(ea, false)))?;
                self.reg.gpr[i.d()] = self.load_whole(bus, ea, Size::Word)?;
                self.reg.reserve_address = physical & !(RESERVATION - 1);
                self.reg.reserve_valid = true;
            }

            // Stores.
            O::Stb | O::Stbu | O::Sth | O::Sthu | O::Stw | O::Stwu => {
                let update = matches!(op, O::Stbu | O::Sthu | O::Stwu);
                let base = if update { ra } else { self.base(i) };
                let ea = base.wrapping_add(i.simm());
                let size = match op {
                    O::Stb | O::Stbu => Size::Byte,
                    O::Sth | O::Sthu => Size::Half,
                    _ => Size::Word,
                };
                if !self.store(bus, ea, size, rs)? {
                    return Ok(Flow::Continues);
                }
                if update {
                    self.reg.gpr[i.a()] = ea;
                }
            }
            O::Stbx
            | O::Stbux
            | O::Sthx
            | O::Sthux
            | O::Stwx
            | O::Stwux
            | O::Sthbrx
            | O::Stwbrx => {
                let update = matches!(op, O::Stbux | O::Sthux | O::Stwux);
                let base = if update { ra } else { self.base(i) };
                let ea = base.wrapping_add(rb);
                let (size, value) = match op {
                    O::Stbx | O::Stbux => (Size::Byte, rs),
                    O::Sthx | O::Sthux => (Size::Half, rs),
                    O::Sthbrx => (Size::Half, u32::from((rs as u16).swap_bytes())),
                    O::Stwbrx => (Size::Word, rs.swap_bytes()),
                    _ => (Size::Word, rs),
                };
                if !self.store(bus, ea, size, value)? {
                    return Ok(Flow::Continues);
                }
                if update {
                    self.reg.gpr[i.a()] = ea;
                }
            }
            O::Stwcx => {
                let ea = self.base(i).wrapping_add(rb);
                if ea & 3 != 0 {
                    return Err(alignment(i.0, ea).into());
                }
                // Note 6.
                let reserved = self.reg.reserve_valid;
                self.translate(ea, Access::Write)
                    .map_err(|fault| fault.or_direct_store(Self::wrong_access(ea, true)))?;
                if reserved {
                    self.store(bus, ea, Size::Word, rs)?;
                }
                self.reg.reserve_valid = false;
                let so = u32::from(self.reg.xer & xer::SO != 0);
                let equal = if reserved { cr::EQ } else { 0 };
                self.reg.set_cr_field(0, equal | so);
            }
            O::Lmw => {
                let index = self.transfer.index;
                if index == 0 {
                    self.transfer.address = self.multiple_address(i)?;
                }
                let ea = self.transfer.address.wrapping_add(4 * index);
                self.reg.gpr[i.d() + index as usize] = self.load_whole(bus, ea, Size::Word)?;
                if self.more(32 - i.d() as u32) {
                    return Ok(Flow::Continues);
                }
            }
            O::Stmw => {
                let index = self.transfer.index;
                if index == 0 {
                    self.transfer.address = self.multiple_address(i)?;
                }
                let ea = self.transfer.address.wrapping_add(4 * index);
                let value = self.reg.gpr[i.d() + index as usize];
                self.store(bus, ea, Size::Word, value)?;
                if self.more(32 - i.d() as u32) {
                    return Ok(Flow::Continues);
                }
            }

            // Cache and synchronisation. The caches are not modelled.
            O::Sync | O::Isync | O::Eieio => {}
            O::Tlbsync => self.privileged()?,
            // Note 7.
            O::Dcbt | O::Dcbtst => {
                let ea = self.base(i).wrapping_add(rb);
                if let Err(miss @ Fault::Exception(Exception::TlbMiss(_))) =
                    self.translate(ea, Access::Read)
                {
                    return Err(miss);
                }
            }
            O::Dcbst | O::Dcbf | O::Icbi | O::Dcbi => {
                let access = if op == O::Dcbi {
                    self.privileged()?;
                    Access::Write
                } else {
                    Access::Read
                };
                let ea = self.base(i).wrapping_add(rb);
                match self.translate(ea, access) {
                    Ok(_) | Err(Fault::DirectStore) => {}
                    Err(fault) => return Err(fault),
                }
            }
            O::Dcbz => {
                let index = self.transfer.index;
                if index == 0 {
                    let ea = self.base(i).wrapping_add(rb);
                    match self.block_to_clear(i, ea)? {
                        Some(block) => self.transfer.address = block,
                        None => return Ok(Flow::Next),
                    }
                }
                bus.write(self.transfer.address + 4 * index, Size::Word, 0)
                    .map_err(|_| Exception::MachineCheck)?;
                if self.more(BLOCK_WORDS) {
                    return Ok(Flow::Continues);
                }
            }

            // External control. The transfer to the device is not modelled.
            O::Eciwx | O::Ecowx => {
                let ea = self.base(i).wrapping_add(rb);
                let write = op == O::Ecowx;
                if self.reg.ear >> 31 == 0 {
                    let store = if write { dsisr::STORE } else { 0 };
                    return Err(Exception::Dsi {
                        dar: ea,
                        dsisr: dsisr::EXTERNAL_CONTROL | store,
                    }
                    .into());
                }
                let access = if write { Access::Write } else { Access::Read };
                self.translate(ea, access)
                    .map_err(|fault| fault.or_direct_store(Self::wrong_access(ea, write)))?;
                return Ok(Flow::Unimplemented);
            }

            // Translation lookaside buffers.
            O::Tlbie => {
                self.privileged()?;
                self.itlb.invalidate(rb);
                self.dtlb.invalidate(rb);
            }
            O::Tlbld | O::Tlbli => {
                self.privileged()?;
                let way = self.reg.srr1 & crate::exception::tlb_miss::WAY != 0;
                if op == O::Tlbld {
                    self.dtlb.load(rb, way, self.reg.dcmp, self.reg.rpa);
                } else {
                    self.itlb.load(rb, way, self.reg.icmp, self.reg.rpa);
                }
            }

            // Floating point (`fpu`).
            O::Lfs
            | O::Lfsu
            | O::Lfd
            | O::Lfdu
            | O::Stfs
            | O::Stfsu
            | O::Stfd
            | O::Stfdu
            | O::Lfsx
            | O::Lfsux
            | O::Lfdx
            | O::Lfdux
            | O::Stfsx
            | O::Stfsux
            | O::Stfdx
            | O::Stfdux
            | O::Stfiwx
            | O::Fdivs
            | O::Fsubs
            | O::Fadds
            | O::Fres
            | O::Fmuls
            | O::Fmsubs
            | O::Fmadds
            | O::Fnmsubs
            | O::Fnmadds
            | O::Fdiv
            | O::Fsub
            | O::Fadd
            | O::Fsel
            | O::Fmul
            | O::Frsqrte
            | O::Fmsub
            | O::Fmadd
            | O::Fnmsub
            | O::Fnmadd
            | O::Fcmpu
            | O::Frsp
            | O::Fctiw
            | O::Fctiwz
            | O::Fcmpo
            | O::Mtfsb1
            | O::Fneg
            | O::Mcrfs
            | O::Mtfsb0
            | O::Fmr
            | O::Mtfsfi
            | O::Fnabs
            | O::Fabs
            | O::Mffs
            | O::Mtfsf => {
                if self.reg.msr & msr::FP == 0 {
                    return Err(Exception::FpUnavailable.into());
                }
                return self.float(bus, op, i);
            }

            // String instructions (note 4). Bytes fill each register from
            // its most significant end; the unused end of the last
            // register loaded is zero.
            O::Lswi | O::Lswx => {
                let (first, count) = self.string_operands(i, op == O::Lswi);
                let index = self.transfer.index;
                if index == 0 {
                    if count == 0 {
                        return Ok(Flow::Next);
                    }
                    self.transfer.address = first;
                }
                let ea = self.transfer.address.wrapping_add(index);
                let byte = self.load_whole(bus, ea, Size::Byte)?;
                let (register, shift) = string_place(i, index);
                let kept = if index % 4 == 0 {
                    0
                } else {
                    self.reg.gpr[register]
                };
                self.reg.gpr[register] = kept | byte << shift;
                if self.more(count) {
                    return Ok(Flow::Continues);
                }
            }
            O::Stswi | O::Stswx => {
                let (first, count) = self.string_operands(i, op == O::Stswi);
                let index = self.transfer.index;
                if index == 0 {
                    if count == 0 {
                        return Ok(Flow::Next);
                    }
                    self.transfer.address = first;
                }
                let ea = self.transfer.address.wrapping_add(index);
                let (register, shift) = string_place(i, index);
                let byte = (self.reg.gpr[register] >> shift) & 0xFF;
                self.store(bus, ea, Size::Byte, byte)?;
                if self.more(count) {
                    return Ok(Flow::Continues);
                }
            }
        }
        Ok(Flow::Next)
    }
}
