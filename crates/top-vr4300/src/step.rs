// SPDX-License-Identifier: MPL-2.0
//! The step loop: interrupt check, fetch, execution and exception entry for
//! one instruction. The rules marked (S) are `hardware-verified` \[3].
//!
//! - An instruction either completes or raises one exception. When it
//!   raises, none of its results are written, except the cause bits of
//!   `FCR31` (module `fpu`).
//! - A branch in the delay slot of a taken branch computes its target and
//!   its return address from the first branch's target, because that is the
//!   next address in the pipeline (S, `src/tests/jumps`).
//! - A jump writes its return address even when the fetch of its delay slot
//!   or of its target then faults (S, `src/tests/tlb/exceptions.rs`).
//! - Address errors load `BadVAddr`, `Context` and `XContext`; translation
//!   exceptions load `EntryHi` as well (S,
//!   `src/tests/address_error_exception`, `src/tests/tlb/exceptions.rs`).
//! - Outside kernel mode with 32-bit addressing, the 64-bit integer
//!   instructions are reserved (S, `src/tests/privilege`).
//!
//! # Parts
//!
//! [`Cpu::part`] stops after each request on the bus, and [`Cpu::step`] joins
//! the parts of an instruction. There are at most three requests: the fetch,
//! the write-back of the data line that has to leave, and the access or fill.
//! What is left of the instruction is in [`Pending`], which is saved state.
//!
//! - After the fetch, only the instruction word is kept. Nothing else of the
//!   instruction has happened yet.
//! - After a write-back the instruction starts again from its word. The line
//!   is clean now, so the same request does not come twice, and no register
//!   has changed that would make a difference.
//! - Interrupts are looked at before the fetch only.
//! - `Count` advances by a bus wait when the processor resumes, before the
//!   instruction can read or write CP0. The final part accounts for its own
//!   clocks, including exception entry (crate quirk 4 and [`crate::EXCEPTION_CLOCKS`]).
//!
//! [`Cpu::try_cached_instruction`] is the bus-free case of [`Cpu::part`].
//! Between instructions, with no pending interrupt, a cached kernel window
//! hit needs no port for integer execution, a CP0 read, or an aligned plain
//! load or store that also hits there. Both paths use the same units, cache
//! lanes and retirement. A refusal leaves the whole part to [`Cpu::part`],
//! including any exception entry, eviction or wait.
//!
//! Not here yet: the watch exception, and coprocessor 2, whose instructions
//! stop the step with [`Step::Unsupported`] when enabled.

use top_state::pod_struct;

use crate::blocks::{Decoded, DecodedBlocks};
use crate::bus::{Bus, Port, Timing};
use crate::cache::{DataCache, InstructionCache, Place};
use crate::cp0::{Register, status};
use crate::decode::{AccessRule, Unit};
use crate::interlock::Interlock;
use crate::segment::{Cache, Mode, Segment, segment};
use crate::{
    Cp0, Delay, Exception, Op, Registers, Tlb, Vector, alu, branch, decode, fpu, memory, opcode,
    rd, rt,
};

/// Bits of `Context` that a fault writes: the page pair number, 22..4.
const CONTEXT_BAD_PAGE: u64 = 0x007f_fff0;
/// Bits of `XContext` that a fault writes: region and page pair, 32..4.
const X_CONTEXT_BAD_PAGE: u64 = 0x0001_ffff_fff0;
/// Region and page pair number of an address, in the layout of `EntryHi`.
const PAGE_PAIR: u64 = 0xc000_00ff_ffff_e000;
/// `Config.K0` value for an uncached first direct segment.
const K0_UNCACHED: u32 = 2;

/// Chunk name of [`Cpu`] in a saved state, registered in `schemas/n64.lock`.
pub const CPU_CHUNK: [u8; 4] = *b"N6CP";
/// Version of the layout of [`Cpu`].
pub const CPU_VERSION: u16 = 1;

/// Clocks of one turn of the loop of [`Cpu::idle_turns`].
pub const IDLE_CLOCKS: u32 = 2;

/// What one step did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[must_use]
pub enum Step {
    /// Pipeline clocks including interlocks and waits, excluding any
    /// clocks already returned by [`Part::Wait`].
    Done(u32),
    /// The exception was taken. The final part costs [`crate::EXCEPTION_CLOCKS`].
    Exception(Exception),
    /// The instruction did not execute. Its fetch may already have taken place.
    Unsupported(u32),
}

/// What one part of an instruction did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[must_use]
pub enum Part {
    /// The part made a request, which took this many pipeline clocks. The
    /// instruction is not finished.
    Wait(u32),
    /// The instruction is finished. The clocks are those that no part
    /// reported before.
    End(Step),
}

/// The part of an instruction that is still to do.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pending {
    /// The instruction word is known.
    fetched: bool,
    word: u32,
    /// Clocks reported by the last wait, still owed to the timer.
    waited: u32,
}

impl Default for Pending {
    fn default() -> Self {
        Self::blank()
    }
}

impl Pending {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            fetched: false,
            word: 0,
            waited: 0,
        }
    }
}

pod_struct!(Pending { 1 => fetched: bool, 2 => word: u32, 3 => waited: u32 });

/// An exception with the data that its entry needs.
#[derive(Clone, Copy)]
struct Fault {
    exception: Exception,
    vector: Vector,
    coprocessor: u32,
}

impl From<Exception> for Fault {
    fn from(exception: Exception) -> Self {
        Self {
            exception,
            vector: Vector::General,
            coprocessor: 0,
        }
    }
}

/// Why an instruction did not complete.
enum Stop {
    Fault(Fault),
    Unsupported,
    /// The request of this part is made and another one is needed.
    More,
}

impl From<Fault> for Stop {
    fn from(fault: Fault) -> Self {
        Self::Fault(fault)
    }
}

impl From<Exception> for Stop {
    fn from(exception: Exception) -> Self {
        Self::Fault(exception.into())
    }
}

/// Where execution continues.
#[derive(Clone, Copy)]
enum Flow {
    Next,
    /// A branch: the delay state is already set.
    Branch {
        run_slot: bool,
    },
    /// Return from an exception, without a delay slot.
    Return(u64),
}

/// The processor: registers, system control, translation buffer and caches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cpu {
    pub registers: Registers,
    pub cp0: Cp0,
    pub tlb: Tlb,
    pub instructions: InstructionCache,
    pub data: DataCache,
    pub interlock: Interlock,
    pub pending: Pending,
}

impl Default for Cpu {
    fn default() -> Self {
        Self::blank()
    }
}

impl Cpu {
    /// The value before anything has happened.
    fn blank() -> Self {
        Self {
            registers: Registers::blank(),
            cp0: Cp0::blank(),
            tlb: Tlb::blank(),
            instructions: InstructionCache::default(),
            data: DataCache::default(),
            interlock: Interlock::blank(),
            pending: Pending::blank(),
        }
    }
}

pod_struct!(Cpu {
    1 => registers: Registers, 2 => cp0: Cp0, 3 => tlb: Tlb,
    4 => instructions: InstructionCache, 5 => data: DataCache, 6 => interlock: Interlock,
    7 => pending: Pending,
});

impl Cpu {
    /// Power-on state: cold reset, at the reset vector.
    #[must_use]
    pub fn new(prid: u32) -> Self {
        let mut cpu = Self::default();
        cpu.cp0.prid = prid;
        cpu.cp0.cold_reset();
        cpu.registers.pc = crate::RESET_VECTOR;
        cpu
    }

    /// Whether the next part starts a new instruction.
    #[must_use]
    pub const fn between_instructions(&self) -> bool {
        !self.pending.fetched
    }

    /// A soft reset between two instructions (the reset button).
    pub fn soft_reset(&mut self) {
        let address = self.error_address();
        self.registers.pc = self.cp0.soft_reset(address);
        self.registers.delay = Delay::None;
        self.pending = Pending::default();
    }

    /// A non-maskable interrupt between two instructions.
    pub fn non_maskable_interrupt(&mut self) {
        let address = self.error_address();
        self.registers.pc = self.cp0.non_maskable_interrupt(address);
        self.registers.delay = Delay::None;
        self.pending = Pending::default();
    }

    /// What `ErrorEPC` records: the next instruction, or the branch before
    /// it when that one is in a delay slot (`official` \[1] figure 6-13).
    const fn error_address(&self) -> u64 {
        match self.registers.delay {
            Delay::None => self.registers.pc,
            Delay::Taken | Delay::NotTaken => self.registers.pc.wrapping_sub(4),
        }
    }

    /// How many turns of a loop that does nothing can be left out with
    /// [`Cpu::skip_idle`], if no line changes in that time. The loop is a
    /// branch to itself with an empty delay slot, both in the instruction
    /// cache; the processor is between the two. 0 anywhere else.
    #[must_use]
    pub fn idle_turns(&self) -> u32 {
        let registers = &self.registers;
        if registers.delay != Delay::Taken
            || registers.branch_target != registers.pc.wrapping_sub(4)
        {
            return 0;
        }
        self.quiet_turns()
    }

    /// [`Cpu::idle_turns`] behind its first test.
    fn quiet_turns(&self) -> u32 {
        let (slot, start) = (self.registers.pc, self.registers.branch_target);
        let (Some(0), Some(word)) = (self.cached_word(slot), self.cached_word(start)) else {
            return 0;
        };
        // The slot changes no register, so the branch goes the same way again
        // unless it wrote one.
        let again =
            branch::evaluate(&self.registers, decode(word), word, start).is_some_and(|outcome| {
                outcome.taken && outcome.target == start && outcome.link.is_none()
            });
        if !again
            || self.pending != Pending::default()
            || self.interlock != Interlock::default()
            || self.cp0.interrupt_pending()
        {
            return 0;
        }
        self.cp0.quiet_clocks() / IDLE_CLOCKS
    }

    /// Leaves out turns of an idle loop, no more than [`Cpu::idle_turns`].
    /// Each has two instructions and takes [`IDLE_CLOCKS`].
    pub fn skip_idle(&mut self, turns: u32) {
        let clocks = turns * IDLE_CLOCKS;
        self.cp0.skip_random(2 * turns);
        self.cp0.advance(clocks);
    }

    /// The word at an address in a cached window, if the cache holds it.
    fn cached_word(&self, address: u64) -> Option<u32> {
        let Some(Segment::Direct { physical, cache }) = segment(self.cp0.status, address) else {
            return None;
        };
        let cached = match cache {
            Cache::Used => true,
            Cache::NotUsed => false,
            Cache::Configured => self.cp0.config & 7 != K0_UNCACHED,
        };
        let place = Place {
            index: address as u32,
            physical,
            cached,
        };
        cached.then(|| self.instructions.peek(place)).flatten()
    }

    /// Executes one instruction, or takes the interrupt that is pending. An
    /// instruction that parts have begun is finished.
    pub fn step(&mut self, bus: &mut impl Bus) -> Step {
        let mut waited = 0_u32;
        loop {
            match self.part(bus) {
                Part::Wait(clocks) => waited = waited.saturating_add(clocks),
                Part::End(Step::Done(clocks)) => return Step::Done(waited.saturating_add(clocks)),
                Part::End(step) => return step,
            }
        }
    }

    /// Executes one instruction up to its next request on the bus. Makes at
    /// most one request.
    pub fn part(&mut self, bus: &mut impl Bus) -> Part {
        self.part_with_blocks(bus, None)
    }

    /// Complete one instruction without a bus and return its clocks.
    /// On `None` nothing changed. Call [`Self::part`] to run the part.
    pub fn try_cached_instruction(&mut self) -> Option<u32> {
        let pc = self.registers.pc;
        if self.pending.fetched || pc & 3 != 0 || self.cp0.interrupt_pending() {
            return None;
        }
        let place = self.kernel_window(pc).filter(|p| p.cached)?;
        let word = self.instructions.peek(place)?;
        let decoded = Decoded::new(word);
        self.check_access(decoded.info.access).ok()?;
        let next = self.next_pc();
        let mut timing = Timing::default();
        let flow = match decoded.info.unit {
            Unit::Load | Unit::Store => {
                self.cached_access(decoded, &mut timing)?;
                Flow::Next
            }
            Unit::Other if matches!(decoded.info.op, Op::Mfc0 | Op::Dmfc0) => {
                self.system(decoded.info.op, word);
                Flow::Next
            }
            Unit::Other | Unit::FloatAccess => return None,
            // Overflow and traps leave registers unchanged. The ordinary
            // part takes the fault with the original PC and delay state.
            _ => self.integer(decoded, next).ok()?,
        };
        Some(self.retire(decoded, next, flow, self.full(), &timing))
    }

    fn cached_access(&mut self, decoded: Decoded, timing: &mut Timing) -> Option<()> {
        let Decoded { word, info } = decoded;
        let bytes = memory::size(info.op)?;
        if matches!(info.op, Op::Ll | Op::Lld | Op::Sc | Op::Scd) {
            return None;
        }
        let address = memory::effective_address(&self.registers, word);
        if address & (bytes - 1) != 0 {
            return None;
        }
        let place = self.kernel_window(address).filter(|p| p.cached)?;
        let at = self.data.hit(place)?;
        timing.data_cache = true;
        if info.unit == Unit::Load {
            let raw = self.data.read_at(at, place.physical, bytes as u32);
            self.registers.set(rt(word), memory::extend(info.op, raw));
        } else {
            let value = self.registers.get(rt(word));
            self.data.write_at(at, place.physical, bytes as u32, value);
            timing.stored = true;
        }
        Some(())
    }

    /// One part as in [`Self::part`], optionally reusing the decode of an
    /// instruction cache line. No block can extend a part or defer a check.
    pub fn part_with_blocks(
        &mut self,
        bus: &mut impl Bus,
        blocks: Option<&mut DecodedBlocks>,
    ) -> Part {
        let mut port = Port::new(bus);
        let decoded = if self.pending.fetched {
            // A timer match during a fetch cannot preempt the instruction
            // that made it. Its CP0 access must nevertheless see that time.
            self.cp0.advance(self.pending.waited);
            Decoded::new(self.pending.word)
        } else {
            if self.cp0.interrupt_pending() {
                return Part::End(self.enter(Exception::Interrupt.into()));
            }
            let (word, place) = match self.fetch(&mut port) {
                Ok(fetched) => fetched,
                Err(fault) => return Part::End(self.enter(fault)),
            };
            self.pending = Pending {
                fetched: true,
                word,
                waited: 0,
            };
            if port.used {
                if place.cached
                    && let Some(blocks) = blocks
                {
                    blocks.fill(&self.instructions, place);
                }
                return self.wait(port.timing.clocks);
            }
            match blocks {
                Some(blocks) => blocks.at(&self.instructions, place, word),
                None => Decoded::new(word),
            }
        };
        let next = self.next_pc();
        let full = self.full();
        let flow = match self.execute(&mut port, decoded, next) {
            Ok(flow) => flow,
            Err(Stop::More) => return self.wait(port.timing.clocks),
            Err(Stop::Fault(fault)) => return Part::End(self.enter(fault)),
            Err(Stop::Unsupported) => {
                self.pending = Pending::default();
                return Part::End(Step::Unsupported(decoded.word));
            }
        };
        let clocks = self.retire(decoded, next, flow, full, &port.timing);
        Part::End(Step::Done(clocks))
    }

    fn next_pc(&self) -> u64 {
        if self.registers.delay == Delay::Taken {
            self.registers.branch_target
        } else {
            self.registers.pc.wrapping_add(4)
        }
    }

    /// The register layout is the one before execution, even for MTC0 Status.
    fn retire(
        &mut self,
        decoded: Decoded,
        next: u64,
        flow: Flow,
        full: bool,
        timing: &Timing,
    ) -> u32 {
        self.registers.pc = match flow {
            Flow::Branch { run_slot: true } => next,
            Flow::Branch { run_slot: false } => next.wrapping_add(4),
            Flow::Next => {
                self.registers.delay = Delay::None;
                next
            }
            Flow::Return(address) => {
                self.registers.delay = Delay::None;
                address
            }
        };
        let own = u32::from(self.interlock.holds(decoded.word, full))
            + u32::from(self.interlock.stored && timing.data_cache);
        self.interlock = Interlock::after(decoded.word, full, timing.stored);
        let clocks = u32::from(decoded.info.clocks)
            .saturating_add(own)
            .saturating_add(timing.clocks);
        self.cp0.step_random();
        self.cp0.advance(clocks);
        self.pending = Pending::default();
        clocks
    }

    /// Ends a part whose request took `clocks`.
    const fn wait(&mut self, clocks: u32) -> Part {
        self.pending.waited = clocks;
        Part::Wait(clocks)
    }

    fn enter(&mut self, fault: Fault) -> Step {
        self.cp0.advance(crate::EXCEPTION_CLOCKS);
        let in_delay_slot = self.registers.delay != Delay::None;
        self.registers.pc = self.cp0.enter(
            fault.exception,
            fault.vector,
            self.registers.pc,
            in_delay_slot,
            fault.coprocessor,
        );
        self.registers.delay = Delay::None;
        self.interlock = Interlock::default();
        self.pending = Pending::default();
        Step::Exception(fault.exception)
    }

    /// Whether the current mode uses 64-bit addressing.
    const fn is_wide(&self) -> bool {
        Mode::from_status(self.cp0.status).is_wide(self.cp0.status)
    }

    /// Whether all 32 floating-point registers are 64 bits wide.
    const fn full(&self) -> bool {
        self.cp0.status & status::FR != 0
    }

    /// Loads the registers that describe a faulting address.
    fn record_address(&mut self, address: u64) {
        let page = (address >> 13) << 4;
        let cp0 = &mut self.cp0;
        cp0.bad_vaddr = address;
        cp0.context = (cp0.context & !CONTEXT_BAD_PAGE) | (page & CONTEXT_BAD_PAGE);
        cp0.x_context =
            (cp0.x_context & !X_CONTEXT_BAD_PAGE) | (page & 0x7fff_fff0) | ((address >> 62) << 31);
    }

    fn address_error(&mut self, address: u64, store: bool) -> Fault {
        self.record_address(address);
        if store {
            Exception::AddressStore.into()
        } else {
            Exception::AddressLoad.into()
        }
    }

    fn translate(&mut self, address: u64, store: bool) -> Result<Place, Fault> {
        if let Some(place) = self.kernel_window(address) {
            return Ok(place);
        }
        self.translate_any(address, store)
    }

    /// The two fixed windows of kernel mode, where most programs live.
    fn kernel_window(&self, address: u64) -> Option<Place> {
        let low = address as u32;
        if address == low as i32 as u64
            && low >> 30 == 2
            && Mode::from_status(self.cp0.status) == Mode::Kernel
        {
            return Some(Place {
                index: low,
                physical: low & 0x1fff_ffff,
                cached: low >> 29 == 4 && self.cp0.config & 7 != K0_UNCACHED,
            });
        }
        None
    }

    /// [`Cpu::translate`] for every address.
    fn translate_any(&mut self, address: u64, store: bool) -> Result<Place, Fault> {
        match segment(self.cp0.status, address) {
            None => return Err(self.address_error(address, store)),
            Some(Segment::Direct { physical, cache }) => {
                let cached = match cache {
                    Cache::Used => true,
                    Cache::NotUsed => false,
                    Cache::Configured => self.cp0.config & 7 != K0_UNCACHED,
                };
                return Ok(Place {
                    index: address as u32,
                    physical,
                    cached,
                });
            }
            Some(Segment::Mapped) => {}
        }
        match self.tlb.translate(address, self.cp0.entry_hi, store) {
            Ok(page) => Ok(Place {
                index: address as u32,
                physical: page.physical,
                cached: page.cached,
            }),
            Err(fault) => {
                self.record_address(address);
                self.cp0.entry_hi = (self.cp0.entry_hi & 0xff) | (address & PAGE_PAIR);
                let vector = match (fault.miss, self.is_wide()) {
                    (false, _) => Vector::General,
                    (true, false) => Vector::Refill32,
                    (true, true) => Vector::Refill64,
                };
                Err(Fault {
                    vector,
                    ..fault.exception.into()
                })
            }
        }
    }

    fn fetch(&mut self, port: &mut Port<'_, impl Bus>) -> Result<(u32, Place), Fault> {
        let pc = self.registers.pc;
        if pc & 3 != 0 {
            return Err(self.address_error(pc, false));
        }
        let place = self.translate(pc, false)?;
        let word = if place.cached {
            self.instructions.fetch(port, place)
        } else {
            port.fetch(place.physical)
        };
        Ok((word, place))
    }

    fn read(
        &mut self,
        port: &mut Port<'_, impl Bus>,
        place: Place,
        bytes: u32,
    ) -> Result<u64, Stop> {
        if place.cached {
            port.timing.data_cache = true;
            self.data.read(port, place, bytes).ok_or(Stop::More)
        } else {
            Ok(port.read(place.physical, bytes))
        }
    }

    fn write(
        &mut self,
        port: &mut Port<'_, impl Bus>,
        place: Place,
        bytes: u32,
        value: u64,
    ) -> Result<(), Stop> {
        if place.cached {
            port.timing.data_cache = true;
            port.timing.stored = true;
            self.data.write(port, place, bytes, value).ok_or(Stop::More)
        } else {
            port.write(place.physical, bytes, value);
            Ok(())
        }
    }

    /// `CACHE`: bits 17..16 select the cache and bits 20..18 the operation.
    /// The address is translated for the index operations as well.
    fn maintain(&mut self, port: &mut Port<'_, impl Bus>, word: u32) -> Result<(), Fault> {
        let address = memory::effective_address(&self.registers, word);
        let place = self.translate(address, false)?;
        let (which, code) = (rt(word) & 3, rt(word) >> 2);
        let tag_lo = &mut self.cp0.tag_lo;
        match which {
            0 => self.instructions.operate(port, code, place, tag_lo),
            1 => {
                port.timing.data_cache = true;
                self.data.operate(port, code, place, tag_lo);
            }
            _ => {}
        }
        Ok(())
    }

    /// Raises the exceptions that depend on the mode and on the enabled
    /// coprocessors.
    fn check_access(&self, rule: AccessRule) -> Result<(), Fault> {
        let status = self.cp0.status;
        let (unit, enable) = match rule {
            AccessRule::Any => return Ok(()),
            AccessRule::Double => {
                let mode = Mode::from_status(status);
                return if mode == Mode::Kernel || mode.is_wide(status) {
                    Ok(())
                } else {
                    Err(Exception::ReservedInstruction.into())
                };
            }
            AccessRule::Cop0 if Mode::from_status(status) == Mode::Kernel => return Ok(()),
            AccessRule::Cop0 => (0, status::CU0),
            AccessRule::Cop1 => (1, status::CU1),
            AccessRule::Cop2 => (2, status::CU2),
        };
        if status & enable != 0 {
            return Ok(());
        }
        Err(Fault {
            coprocessor: unit,
            ..Exception::CoprocessorUnusable.into()
        })
    }

    fn execute(
        &mut self,
        port: &mut Port<'_, impl Bus>,
        decoded: Decoded,
        next: u64,
    ) -> Result<Flow, Stop> {
        let Decoded { word, info } = decoded;
        self.check_access(info.access)?;
        let op = info.op;
        let known = match info.unit {
            Unit::Load => self.load(port, op, word)?,
            Unit::Store => self.store(port, op, word)?,
            Unit::FloatAccess => self.float_access(port, op, word)?,
            Unit::Other if opcode(word) == 17 => {
                let full = self.full();
                fpu::execute(&mut self.registers, full, op, word)?
            }
            Unit::Other => return self.control(port, op, word),
            _ => return self.integer(decoded, next),
        };
        debug_assert!(known, "the unit of {op:?} does not know it");
        Ok(Flow::Next)
    }

    fn integer(&mut self, decoded: Decoded, next: u64) -> Result<Flow, Stop> {
        let Decoded { word, info } = decoded;
        let op = info.op;
        // The branch module counts from the address before the delay slot.
        let origin = next.wrapping_sub(4);
        let known = match info.unit {
            Unit::Branch => {
                let Some(outcome) = branch::evaluate(&self.registers, op, word, origin) else {
                    return Err(Stop::Unsupported);
                };
                let run_slot = branch::apply(&mut self.registers, outcome, origin);
                return Ok(Flow::Branch { run_slot });
            }
            Unit::Arithmetic => alu::arithmetic(&mut self.registers, op, word)?,
            Unit::Logic => alu::logic(&mut self.registers, op, word),
            Unit::Shift => alu::shift(&mut self.registers, op, word),
            Unit::Multiply => alu::multiply_divide(&mut self.registers, op, word),
            Unit::Trap => branch::trap(&self.registers, op, word)?,
            _ => unreachable!("not an integer unit"),
        };
        debug_assert!(known, "the unit of {op:?} does not know it");
        Ok(Flow::Next)
    }

    /// System control and the instructions that only raise an exception.
    fn control(&mut self, port: &mut Port<'_, impl Bus>, op: Op, word: u32) -> Result<Flow, Stop> {
        match op {
            Op::Syscall => return Err(Exception::Syscall.into()),
            Op::Break => return Err(Exception::Breakpoint.into()),
            Op::Rsvd => return Err(Exception::ReservedInstruction.into()),
            Op::Eret => {
                self.registers.ll_bit = false;
                return Ok(Flow::Return(self.cp0.eret()));
            }
            Op::Cache => self.maintain(port, word)?,
            // Accesses complete in order, so there is nothing to wait for.
            Op::Sync | Op::Cop0Invalid => {}
            _ => {
                if !self.system(op, word) {
                    return Err(Stop::Unsupported);
                }
            }
        }
        Ok(Flow::Next)
    }

    /// Moves to and from CP0 and the translation buffer instructions.
    fn system(&mut self, op: Op, word: u32) -> bool {
        let register = Register::from_index(rd(word));
        let value = self.registers.get(rt(word));
        match op {
            Op::Mfc0 => {
                let value = self.cp0.read(register) as u32;
                self.registers.set_word(rt(word), value);
            }
            Op::Dmfc0 => {
                let value = self.cp0.read(register);
                self.registers.set(rt(word), value);
            }
            Op::Mtc0 => self.cp0.write(register, value as i32 as u64),
            Op::Dmtc0 => self.cp0.write(register, value),
            Op::Tlbr => self.tlb.read_entry(self.cp0.index & 0x3f, &mut self.cp0),
            Op::Tlbwi => self.tlb.write_entry(self.cp0.index & 0x3f, &self.cp0),
            Op::Tlbwr => self.tlb.write_entry(self.cp0.random, &self.cp0),
            Op::Tlbp => {
                self.cp0.index = self.tlb.find(self.cp0.entry_hi).unwrap_or(1 << 31);
            }
            _ => return false,
        }
        true
    }

    fn load(&mut self, port: &mut Port<'_, impl Bus>, op: Op, word: u32) -> Result<bool, Stop> {
        let address = memory::effective_address(&self.registers, word);
        let old = self.registers.get(rt(word));
        let value = match op {
            Op::Lb | Op::Lbu | Op::Lh | Op::Lhu | Op::Lw | Op::Lwu | Op::Ld | Op::Ll | Op::Lld => {
                if memory::check_alignment(op, address).is_err() {
                    return Err(self.address_error(address, false).into());
                }
                let place = self.translate(address, false)?;
                if matches!(op, Op::Ll | Op::Lld) {
                    self.registers.ll_bit = true;
                    self.cp0.ll_addr = place.physical >> 4;
                }
                let bytes = memory::size(op).unwrap_or(8) as u32;
                memory::extend(op, self.read(port, place, bytes)?)
            }
            Op::Lwl | Op::Lwr => {
                let mut place = self.translate(address, false)?;
                place.physical &= !3;
                let data = self.read(port, place, 4)? as u32;
                if op == Op::Lwl {
                    memory::load_word_left(address, old, data)
                } else {
                    memory::load_word_right(address, old, data)
                }
            }
            Op::Ldl | Op::Ldr => {
                let mut place = self.translate(address, false)?;
                place.physical &= !7;
                let data = self.read(port, place, 8)?;
                if op == Op::Ldl {
                    memory::load_double_left(address, old, data)
                } else {
                    memory::load_double_right(address, old, data)
                }
            }
            _ => return Ok(false),
        };
        self.registers.set(rt(word), value);
        Ok(true)
    }

    fn store(&mut self, port: &mut Port<'_, impl Bus>, op: Op, word: u32) -> Result<bool, Stop> {
        let address = memory::effective_address(&self.registers, word);
        let value = self.registers.get(rt(word));
        // First byte written relative to the address, count, and value.
        let (back, bytes, value) = match op {
            Op::Sb | Op::Sh | Op::Sw | Op::Sd | Op::Sc | Op::Scd => {
                if memory::check_alignment(op, address).is_err() {
                    return Err(self.address_error(address, true).into());
                }
                (0, memory::size(op).unwrap_or(8) as u32, value)
            }
            // From the address to the end of the unit: upper bytes.
            Op::Swl => {
                let skip = address as u32 & 3;
                (0, 4 - skip, u64::from(value as u32 >> (8 * skip)))
            }
            Op::Sdl => {
                let skip = address as u32 & 7;
                (0, 8 - skip, value >> (8 * skip))
            }
            // From the start of the unit to the address: lower bytes.
            Op::Swr => (address as u32 & 3, (address as u32 & 3) + 1, value),
            Op::Sdr => (address as u32 & 7, (address as u32 & 7) + 1, value),
            _ => return Ok(false),
        };
        let mut place = self.translate(address, true)?;
        place.physical -= back;
        let conditional = matches!(op, Op::Sc | Op::Scd);
        if !conditional || self.registers.ll_bit {
            self.write(port, place, bytes, value)?;
        }
        if conditional {
            let stored = u64::from(self.registers.ll_bit);
            self.registers.set(rt(word), stored);
        }
        Ok(true)
    }

    /// Loads and stores of floating-point registers.
    fn float_access(
        &mut self,
        port: &mut Port<'_, impl Bus>,
        op: Op,
        word: u32,
    ) -> Result<bool, Stop> {
        let store = match op {
            Op::Lwc1 | Op::Ldc1 => false,
            Op::Swc1 | Op::Sdc1 => true,
            _ => return Ok(false),
        };
        let address = memory::effective_address(&self.registers, word);
        if memory::check_alignment(op, address).is_err() {
            return Err(self.address_error(address, store).into());
        }
        let place = self.translate(address, store)?;
        let (full, index) = (self.full(), rt(word));
        match op {
            Op::Lwc1 => {
                let value = self.read(port, place, 4)? as u32;
                fpu::write_word(&mut self.registers, full, index, value);
            }
            Op::Ldc1 => {
                let value = self.read(port, place, 8)?;
                fpu::write_double(&mut self.registers, full, index, value);
            }
            Op::Swc1 => {
                let value = u64::from(fpu::read_word(&self.registers, full, index));
                self.write(port, place, 4, value)?;
            }
            _ => {
                let value = fpu::read_double(&self.registers, full, index);
                self.write(port, place, 8, value)?;
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Use the same decoded words across every combination of exception
    /// level, mode, address width and CU0..2. Only Status changes.
    #[test]
    fn decoded_access_rules_follow_live_status() {
        let mut cpu = Cpu::default();
        let words = [
            0x0022_1821, // ADDU
            0x0022_182d, // DADDU
            0xdc23_0000, // LD
            0x4003_4800, // MFC0
            0xbc20_0000, // CACHE
            0x4504_0000, // reserved COP1 branch
            0xc423_0000, // LWC1
            0xf823_0000, // SDC2
        ];
        let rules = words.map(|word| Decoded::new(word).info.access);
        for bits in 0..1024 {
            let value = (bits & 127) << 1 | (bits >> 7) << 28;
            cpu.cp0.status = value;
            let mode = Mode::from_status(value);
            let kernel = mode == Mode::Kernel;
            let narrow =
                (!kernel && !mode.is_wide(value)).then_some((Exception::ReservedInstruction, 0));
            let disabled = |unit| {
                let allowed = value & (status::CU0 << unit) != 0 || (unit == 0 && kernel);
                (!allowed).then_some((Exception::CoprocessorUnusable, unit))
            };
            let expected = [
                None,
                narrow,
                narrow,
                disabled(0),
                disabled(0),
                disabled(1),
                disabled(1),
                disabled(2),
            ];
            for ((word, rule), fault) in words.into_iter().zip(rules).zip(expected) {
                let actual = cpu.check_access(rule).err().map(|f| {
                    assert_eq!(f.vector, Vector::General);
                    (f.exception, f.coprocessor)
                });
                assert_eq!(actual, fault, "word {word:08x}, status {value:08x}");
            }
        }
    }

    /// Every row of the instruction maps goes to the one unit that knows it.
    #[test]
    fn each_operation_reaches_the_unit_that_knows_it() {
        let rows = (0..64_u32).map(|row| row << 26);
        let words = rows.flat_map(|row| {
            let functions = (0..64_u32).map(move |code| row | code);
            let fields = (0..1024_u32).map(move |code| row | code << 16);
            functions.chain(fields)
        });
        // The coprocessor rows use both parts of the word at once.
        let coprocessors = (0..1_u32 << 18).map(|code| {
            let (row, field, function) = (16 | code >> 16, code >> 6 & 0x3ff, code & 63);
            row << 26 | field << 16 | function
        });
        for word in words.chain(coprocessors) {
            let op = decode(word);
            let mut registers = Registers::blank();
            let known = [
                (
                    Unit::Branch,
                    branch::evaluate(&registers, op, word, 0).is_some(),
                ),
                (
                    Unit::Arithmetic,
                    alu::arithmetic(&mut registers, op, word) != Ok(false),
                ),
                (Unit::Logic, alu::logic(&mut registers, op, word)),
                (Unit::Shift, alu::shift(&mut registers, op, word)),
                (
                    Unit::Multiply,
                    alu::multiply_divide(&mut registers, op, word),
                ),
                (Unit::Trap, branch::trap(&registers, op, word) != Ok(false)),
            ];
            for (unit, known) in known {
                assert_eq!(Unit::of(op) == unit, known, "{op:?} in {unit:?}");
            }
            let row = opcode(word);
            let access = match row {
                26 | 27 | 32..=39 | 48 | 52 | 55 => Some(Unit::Load),
                40..=46 | 56 | 60 | 63 => Some(Unit::Store),
                49 | 53 | 57 | 61 => Some(Unit::FloatAccess),
                _ => None,
            };
            for unit in [Unit::Load, Unit::Store, Unit::FloatAccess] {
                assert_eq!(Unit::of(op) == unit, access == Some(unit), "{op:?}");
            }
            if Unit::of(op) == Unit::Other && row == 17 {
                let known = fpu::execute(&mut registers, true, op, word) != Ok(false);
                assert!(known, "{op:?} in the floating-point unit");
            }
        }
    }

    /// The short way for the kernel windows gives what the segments say.
    #[test]
    fn the_short_translation_equals_the_segments() {
        let edges = [
            0x7fff_ffff_u64,
            0x8000_0000,
            0x8000_1234,
            0x9fff_ffff,
            0xa000_0000,
            0xbfc0_0000,
            0xbfff_ffff,
            0xc000_0000,
        ];
        for low in edges {
            for address in [low, low | 0xffff_ffff_0000_0000] {
                for bits in [0, status::ERL, status::EXL, status::KX, 1 << 3, 2 << 3] {
                    for config in [0, 2, 3] {
                        let mut cpu = Cpu::default();
                        cpu.cp0.status = bits;
                        cpu.cp0.config = config;
                        let mut other = cpu;
                        let short = cpu.translate(address, false);
                        let long = other.translate_any(address, false);
                        let same = match (short, long) {
                            (Ok(short), Ok(long)) => {
                                (short.index, short.physical, short.cached)
                                    == (long.index, long.physical, long.cached)
                            }
                            (Err(short), Err(long)) => short.exception == long.exception,
                            _ => false,
                        };
                        assert!(same, "{address:x} {bits:x} {config}");
                        assert_eq!(cpu, other);
                    }
                }
            }
        }
    }
}
