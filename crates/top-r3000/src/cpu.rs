// SPDX-License-Identifier: MPL-2.0
//! Instruction-step engine: semantics, the two delays and exception entry.
//! Note numbers refer to the specification in the crate header.

use crate::{
    CACHE_CONTROL, Class, Op, Word,
    cop0::{self, Excode},
    decode, icache,
    state::{Load, Snapshot},
};
use top_state::StateError;

/// Cycles of a divide (note 6).
pub(crate) const DIVIDE_CYCLES: u32 = 36;

/// Cache control bit 2: tag test mode (note 11).
const BCC_TAG_TEST: u32 = 1 << 2;

/// Cache control bits 9..8: instruction cache refill size (note 10).
const BCC_REFILL_SIZE: u32 = 3 << 8;

/// Cache control bit 11: instruction cache enabled (note 10).
const BCC_CACHE_ENABLE: u32 = 1 << 11;

/// Width of a data access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Width {
    Byte,
    Half,
    Word,
}

impl Width {
    /// The bits of a value of this width.
    #[must_use]
    pub const fn mask(self) -> u32 {
        match self {
            Self::Byte => 0xff,
            Self::Half => 0xffff,
            Self::Word => u32::MAX,
        }
    }

    /// Address bits that must be zero for an aligned access.
    const fn alignment(self) -> u32 {
        match self {
            Self::Byte => 0,
            Self::Half => 1,
            Self::Word => 3,
        }
    }
}

/// The board answered an access with a bus error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BusFault;

/// The board's memory and devices. Addresses are virtual: the board applies
/// the fixed segment mapping. The board owns time: it counts the wait cycles
/// of each access itself. The core never calls it while the cache is
/// isolated, and never for the cache control word.
pub trait Bus {
    /// Reads the instruction word at `address`, a multiple of four.
    ///
    /// # Errors
    /// Returns [`BusFault`] when nothing answers at `address`.
    fn fetch(&mut self, address: u32) -> Result<u32, BusFault>;

    /// Reads a value of `width` at an aligned `address`, in the low bits of
    /// the result.
    ///
    /// # Errors
    /// Returns [`BusFault`] when nothing answers at `address`.
    fn load(&mut self, address: u32, width: Width) -> Result<u32, BusFault>;

    /// Writes a value of `width` at an aligned `address`. `value` is the
    /// whole source register, not shifted and not masked: this core drives
    /// all 32 bits during a byte or halfword store, and some devices latch
    /// them all (note 14). Memory takes the low bits.
    ///
    /// # Errors
    /// Returns [`BusFault`] when nothing answers at `address`.
    fn store(&mut self, address: u32, width: Width, value: u32) -> Result<(), BusFault>;

    /// Writes the bytes of the aligned word at `address` that `mask`
    /// selects (`0xff` per selected byte), taken from the same positions of
    /// `value`. Used by `SWL` and `SWR` (note 4).
    ///
    /// # Errors
    /// Returns [`BusFault`] when nothing answers at `address`.
    fn store_partial(&mut self, address: u32, value: u32, mask: u32) -> Result<(), BusFault>;

    /// Ends an instruction of [`Cpu::run`] that took `cycles`, without the
    /// waits that the board counted itself. Returns whether the next one can
    /// start before the board does anything else, with the interrupt line as
    /// it is.
    fn spend(&mut self, cycles: u32) -> bool {
        let _ = cycles;
        false
    }
}

/// Coprocessor 2 as the core sees it.
pub trait Coprocessor {
    /// Reads data register `index` (`MFC2`, `SWC2`).
    fn read_data(&mut self, index: u8) -> u32;
    /// Writes data register `index` (`MTC2`, `LWC2`).
    fn write_data(&mut self, index: u8, value: u32);
    /// Reads control register `index` (`CFC2`).
    fn read_control(&mut self, index: u8) -> u32;
    /// Writes control register `index` (`CTC2`).
    fn write_control(&mut self, index: u8, value: u32);
    /// Runs a command given its 25-bit operand and returns its cycles.
    fn command(&mut self, operand: u32) -> u8;
}

/// An exception that the step entered.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Exception {
    pub code: Excode,
    /// The address stored in `EPC`.
    pub epc: u32,
    /// The handler address execution continues at.
    pub vector: u32,
}

/// What one call of [`Cpu::step`] did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Step {
    /// Address of the instruction.
    pub pc: u32,
    /// The instruction word, or zero when the fetch itself failed.
    pub word: u32,
    /// Cycles of the core itself, without bus waits (note 13).
    pub cycles: u32,
    pub exception: Option<Exception>,
}

/// A synchronous exception raised inside an instruction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Fault {
    code: Excode,
    bad_address: Option<u32>,
}

impl Fault {
    const fn new(code: Excode) -> Self {
        Self {
            code,
            bad_address: None,
        }
    }

    const fn address(code: Excode, address: u32) -> Self {
        Self {
            code,
            bad_address: Some(address),
        }
    }
}

/// Register write, delayed load and extra cycles of a completed instruction.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Effect {
    write: Option<(u8, u32)>,
    load: Option<Load>,
    cycles: u32,
}

/// Where the instruction sits.
#[derive(Clone, Copy, Debug)]
struct At {
    pc: u32,
    word: u32,
    in_slot: bool,
    taken: bool,
}

/// The CPU. The board calls [`Cpu::step`] once per instruction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cpu {
    s: Snapshot,
}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}

impl Cpu {
    /// A CPU in its reset state.
    #[must_use]
    pub const fn new() -> Self {
        Self { s: Snapshot::RESET }
    }

    /// Applies a reset. The external interrupt line keeps its level.
    pub fn reset(&mut self) {
        self.s = Snapshot {
            irq_line: self.s.irq_line,
            ..Snapshot::RESET
        };
    }

    /// Address of the next instruction.
    #[must_use]
    pub const fn pc(&self) -> u32 {
        self.s.pc
    }

    /// The general registers.
    #[must_use]
    pub const fn registers(&self) -> &[u32; 32] {
        &self.s.gpr
    }

    /// `HI` and `LO`.
    #[must_use]
    pub const fn hi_lo(&self) -> (u32, u32) {
        (self.s.hi, self.s.lo)
    }

    /// Reads a coprocessor-0 register as `MFC0` would; `None` for a
    /// register whose move traps.
    #[must_use]
    pub const fn cop0(&self, index: u8) -> Option<u32> {
        cop0::read(&self.s, index)
    }

    /// The complete state.
    #[must_use]
    pub const fn snapshot(&self) -> &Snapshot {
        &self.s
    }

    /// Replaces the state.
    ///
    /// # Errors
    /// Rejects a snapshot that fails [`Snapshot::validate`]; the CPU is
    /// then unchanged.
    pub fn restore(&mut self, snapshot: &Snapshot) -> Result<(), StateError> {
        snapshot.validate()?;
        self.s = *snapshot;
        Ok(())
    }

    /// Continues at `address`, as a debugger or a program loader asks. A
    /// pending branch is dropped; a load in flight still lands.
    pub fn set_pc(&mut self, address: u32) {
        self.s.pc = address;
        self.s.next_pc = address.wrapping_add(4);
        self.s.slot = false;
        self.s.slot_taken = false;
    }

    /// Start freshly installed code at a debugger cut. Retire the old
    /// program's last load before the loader sets the entry registers.
    /// No instruction from the replaced image may survive in the cache.
    pub fn start_program(&mut self, address: u32) {
        let pending = self.s.load.take();
        self.retire_load(pending, None);
        self.set_pc(address);
        self.s.cache = icache::ICache::EMPTY;
    }

    /// Whether the next instruction is in a delay slot, and whether the branch
    /// before it was taken.
    #[must_use]
    pub const fn delay_slot(&self) -> Option<bool> {
        if self.s.slot {
            Some(self.s.slot_taken)
        } else {
            None
        }
    }

    /// The load that the next instruction does not see yet (note 3).
    #[must_use]
    pub const fn load_in_flight(&self) -> Option<Load> {
        self.s.load
    }

    /// Cycles until the multiply and divide unit is free (note 6).
    #[must_use]
    pub const fn multiply_cycles_left(&self) -> u32 {
        self.s.muldiv_left
    }

    /// The cache control word (note 10).
    #[must_use]
    pub const fn cache_control(&self) -> u32 {
        self.s.bcc
    }

    /// The word that a fetch from `address` finds in the instruction cache.
    /// `None` if the fetch goes to the bus.
    #[must_use]
    pub fn cached_word(&self, address: u32) -> Option<u32> {
        if icache::cached(address) && self.s.bcc & BCC_CACHE_ENABLE != 0 {
            self.s.cache.lookup(address)
        } else {
            None
        }
    }

    /// Whether the next step enters the interrupt handler with the interrupt
    /// line at `line` (note 7).
    #[must_use]
    pub const fn takes_interrupt(&self, line: bool) -> bool {
        cop0::interrupt_pending_at(&self.s, line)
    }

    /// Replaces a general register, for a debugger. A load on its way to the
    /// register is dropped. Register 0 stays zero.
    pub fn set_register(&mut self, index: u8, value: u32) {
        if self.s.load.is_some_and(|load| load.reg == index & 31) {
            self.s.load = None;
        }
        self.set_reg(index, value);
    }

    /// Replaces `HI` and `LO`, for a debugger.
    pub const fn set_hi_lo(&mut self, hi: u32, lo: u32) {
        self.s.hi = hi;
        self.s.lo = lo;
    }

    /// Writes a coprocessor-0 register as `MTC0` would, for a debugger.
    pub const fn set_cop0(&mut self, index: u8, value: u32) {
        cop0::write(&mut self.s, index, value);
    }

    /// Sets the level of the external interrupt line (`CAUSE` bit 10).
    pub fn set_irq(&mut self, asserted: bool) {
        self.s.irq_line = asserted;
    }

    /// Executes instructions until [`Bus::spend`] asks for a stop, at least
    /// one. Each is a [`Cpu::step`]. Returns their number.
    pub fn run<B: Bus, C: Coprocessor>(&mut self, bus: &mut B, cop2: &mut C) -> u32 {
        let mut steps = 1;
        loop {
            let cycles = self.step(bus, cop2).cycles;
            if !bus.spend(cycles) {
                return steps;
            }
            steps += 1;
        }
    }

    /// Executes one instruction, or enters one exception.
    pub fn step<B: Bus, C: Coprocessor>(&mut self, bus: &mut B, cop2: &mut C) -> Step {
        let mut at = At {
            pc: self.s.pc,
            word: 0,
            in_slot: self.s.slot,
            taken: self.s.slot_taken,
        };
        let pending = self.s.load.take();
        let word = match self.fetch(bus, at.pc) {
            Ok(word) => word,
            Err(fault) => {
                self.retire_load(pending, None);
                // An interrupt has priority over a failed fetch (note 8).
                let fault = if cop0::interrupt_pending(&self.s) {
                    Fault::new(Excode::Interrupt)
                } else {
                    fault
                };
                return self.raise(fault, at, self.s.next_pc, 1);
            }
        };
        at.word = word;
        let op = decode(Word(word));
        if cop0::interrupt_pending(&self.s) {
            // Note 7: a coprocessor-2 command still runs before the entry.
            let mut cycles = 1;
            if op == Op::Cop2Command && self.s.sr & cop0::SR_CU2 != 0 {
                cycles += u32::from(cop2.command(Word(word).command()));
            }
            self.retire_load(pending, None);
            return self.raise(Fault::new(Excode::Interrupt), at, self.s.next_pc, cycles);
        }
        self.s.pc = self.s.next_pc;
        self.s.next_pc = self.s.next_pc.wrapping_add(4);
        self.s.slot = false;
        self.s.slot_taken = false;
        match self.execute(bus, cop2, op, at, pending) {
            Ok(effect) => {
                self.retire_load(pending, effect.load);
                if let Some((reg, value)) = effect.write {
                    self.set_reg(reg, value);
                }
                self.s.load = effect.load;
                Step {
                    pc: at.pc,
                    word,
                    cycles: self.settle(1 + effect.cycles),
                    exception: None,
                }
            }
            Err(fault) => {
                self.retire_load(pending, None);
                self.raise(fault, at, self.s.pc, 1)
            }
        }
    }

    fn reg(&self, index: u8) -> u32 {
        self.s.gpr[usize::from(index & 31)]
    }

    fn set_reg(&mut self, index: u8, value: u32) {
        if index & 31 != 0 {
            self.s.gpr[usize::from(index & 31)] = value;
        }
    }

    /// Note 3: the previous instruction's load lands now, unless this
    /// instruction loads the same register again.
    fn retire_load(&mut self, pending: Option<Load>, next: Option<Load>) {
        let lands = pending.filter(|load| next.is_none_or(|next| next.reg != load.reg));
        if let Some(load) = lands {
            self.set_reg(load.reg, load.value);
        }
    }

    /// Advances the multiply and divide unit by the cycles just spent.
    fn settle(&mut self, cycles: u32) -> u32 {
        self.s.muldiv_left = self.s.muldiv_left.saturating_sub(cycles);
        cycles
    }

    /// Note 8. `resume` is where execution would have continued after a
    /// delay slot; after a taken branch it is recorded in `TAR`.
    fn raise(&mut self, fault: Fault, at: At, resume: u32, cycles: u32) -> Step {
        let epc = if at.in_slot {
            if at.taken {
                self.s.tar = resume;
            }
            at.pc.wrapping_sub(4)
        } else {
            at.pc
        };
        let vector = cop0::vector(self.s.sr);
        self.s.cause = cop0::cause_on_entry(
            self.s.cause,
            fault.code,
            Word(at.word),
            at.in_slot,
            at.taken,
        );
        self.s.sr = cop0::push_mode(self.s.sr);
        self.s.epc = epc;
        if let Some(address) = fault.bad_address {
            self.s.badvaddr = address;
        }
        self.s.pc = vector;
        self.s.next_pc = vector.wrapping_add(4);
        self.s.slot = false;
        self.s.slot_taken = false;
        self.s.load = None;
        Step {
            pc: at.pc,
            word: at.word,
            cycles: self.settle(cycles),
            exception: Some(Exception {
                code: fault.code,
                epc,
                vector,
            }),
        }
    }

    fn user_violation(&self, address: u32) -> bool {
        self.s.sr & cop0::SR_KUC != 0 && address >= 0x8000_0000
    }

    fn isolated(&self) -> bool {
        self.s.sr & cop0::SR_ISC != 0
    }

    /// Notes 9 and 10.
    fn fetch<B: Bus>(&mut self, bus: &mut B, pc: u32) -> Result<u32, Fault> {
        if pc & 3 != 0 || self.user_violation(pc) {
            return Err(Fault::address(Excode::AddressLoad, pc));
        }
        if !(icache::cached(pc) && self.s.bcc & BCC_CACHE_ENABLE != 0) {
            return bus.fetch(pc).map_err(|_| Fault::new(Excode::BusFetch));
        }
        if let Some(word) = self.s.cache.lookup(pc) {
            return Ok(word);
        }
        // Refill from the missing word to the end of its line (U-4503).
        let first = bus.fetch(pc).map_err(|_| Fault::new(Excode::BusFetch))?;
        self.s.cache.claim(pc);
        self.s.cache.fill(pc, first);
        let mut address = pc.wrapping_add(4);
        // A two-word refill shortens only a miss on the first word.
        let short = self.s.bcc & BCC_REFILL_SIZE == 0 && pc % 16 == 0;
        let end = if short { 8 } else { 0 };
        while address & 0xf != end {
            let Ok(word) = bus.fetch(address) else {
                break;
            };
            self.s.cache.fill(address, word);
            address = address.wrapping_add(4);
        }
        Ok(first)
    }

    fn check(&self, address: u32, alignment: u32, code: Excode) -> Result<(), Fault> {
        if address & alignment != 0 || self.user_violation(address) {
            Err(Fault::address(code, address))
        } else {
            Ok(())
        }
    }

    fn load<B: Bus>(&self, bus: &mut B, address: u32, width: Width) -> Result<u32, Fault> {
        self.check(address, width.alignment(), Excode::AddressLoad)?;
        if self.isolated() {
            // Note 11; sub-word reads are U-4504.
            let word = if self.s.bcc & BCC_TAG_TEST != 0 {
                self.s.cache.read_tag(address)
            } else {
                self.s.cache.peek(address)
            };
            return Ok((word >> ((address & 3) * 8)) & width.mask());
        }
        if address == CACHE_CONTROL {
            return Ok(self.s.bcc);
        }
        bus.load(address, width)
            .map(|value| value & width.mask())
            .map_err(|_| Fault::new(Excode::BusData))
    }

    fn store<B: Bus>(
        &mut self,
        bus: &mut B,
        address: u32,
        width: Width,
        value: u32,
    ) -> Result<(), Fault> {
        self.check(address, width.alignment(), Excode::AddressStore)?;
        if self.isolated() {
            let shift = (address & 3) * 8;
            self.isolated_store(address, value << shift, width.mask() << shift);
            return Ok(());
        }
        if address == CACHE_CONTROL {
            self.s.bcc = value;
            return Ok(());
        }
        bus.store(address, width, value)
            .map_err(|_| Fault::new(Excode::BusData))
    }

    fn store_partial<B: Bus>(
        &mut self,
        bus: &mut B,
        address: u32,
        value: u32,
        mask: u32,
    ) -> Result<(), Fault> {
        self.check(address, 0, Excode::AddressStore)?;
        if self.isolated() {
            self.isolated_store(address, value, mask);
            return Ok(());
        }
        bus.store_partial(address & !3, value, mask)
            .map_err(|_| Fault::new(Excode::BusData))
    }

    /// Note 11 (U-4504).
    fn isolated_store(&mut self, address: u32, value: u32, mask: u32) {
        if self.s.bcc & BCC_TAG_TEST != 0 {
            self.s.cache.write_tag(address, value);
        } else {
            self.s.cache.poke(address, value, mask);
        }
    }

    fn execute<B: Bus, C: Coprocessor>(
        &mut self,
        bus: &mut B,
        cop2: &mut C,
        op: Op,
        at: At,
        pending: Option<Load>,
    ) -> Result<Effect, Fault> {
        let word = Word(at.word);
        match op.class() {
            Class::Arithmetic => self.arithmetic(op, word),
            Class::Control => {
                if matches!(op, Op::Bc2f | Op::Bc2t) {
                    self.require_cop2()?;
                }
                Ok(self.control(op, word))
            }
            Class::Memory => self.memory(bus, cop2, op, word, pending),
            Class::Coprocessor => self.coprocessor(cop2, op, word),
            Class::Trap => Err(match op {
                Op::Syscall => Fault::new(Excode::Syscall),
                Op::Break => Fault::new(Excode::Breakpoint),
                Op::CoprocessorUnusable(_) => Fault::new(Excode::CoprocessorUnusable),
                _ => Fault::new(Excode::Reserved),
            }),
        }
    }

    /// Notes 5 and 6.
    fn arithmetic(&mut self, op: Op, word: Word) -> Result<Effect, Fault> {
        let rs = self.reg(word.rs());
        let rt = self.reg(word.rt());
        let mut effect = Effect::default();
        match op {
            Op::Mfhi | Op::Mflo => {
                // The move waits for a running multiply or divide.
                effect.cycles = self.s.muldiv_left;
                self.s.muldiv_left = 0;
                let value = if op == Op::Mfhi { self.s.hi } else { self.s.lo };
                effect.write = Some((word.rd(), value));
            }
            Op::Mthi => self.s.hi = rs,
            Op::Mtlo => self.s.lo = rs,
            Op::Mult | Op::Multu | Op::Div | Op::Divu => self.multiply_divide(op, rs, rt),
            _ => effect.write = Some(alu(op, word, rs, rt)?),
        }
        Ok(effect)
    }

    fn multiply_divide(&mut self, op: Op, rs: u32, rt: u32) {
        let (hi, lo, cycles) = match op {
            Op::Mult => {
                let product = i64::from(rs as i32) * i64::from(rt as i32);
                let magnitude = if (rs as i32) < 0 { !rs } else { rs };
                (
                    (product >> 32) as u32,
                    product as u32,
                    multiply_cycles(magnitude),
                )
            }
            Op::Multu => {
                let product = u64::from(rs) * u64::from(rt);
                ((product >> 32) as u32, product as u32, multiply_cycles(rs))
            }
            Op::Div => {
                let (quotient, remainder) = divide_signed(rs, rt);
                (remainder, quotient, DIVIDE_CYCLES)
            }
            _ => {
                let (quotient, remainder) = divide_unsigned(rs, rt);
                (remainder, quotient, DIVIDE_CYCLES)
            }
        };
        self.s.hi = hi;
        self.s.lo = lo;
        self.s.muldiv_left = cycles;
    }

    /// Note 2. Runs with `pc` already at the next instruction, which is the
    /// delay slot, or the first target when this branch is in a delay slot.
    fn control(&mut self, op: Op, word: Word) -> Effect {
        let rs = self.reg(word.rs());
        let rt = self.reg(word.rt());
        let slot = self.s.pc;
        let link = self.s.next_pc;
        let relative = slot.wrapping_add(word.simm() << 2);
        let absolute = (slot & 0xf000_0000) | (word.target() << 2);
        let negative = (rs as i32) < 0;
        let mut effect = Effect::default();
        let (taken, target) = match op {
            Op::J => (true, absolute),
            Op::Jal => {
                effect.write = Some((31, link));
                (true, absolute)
            }
            Op::Jr => (true, rs),
            Op::Jalr => {
                effect.write = Some((word.rd(), link));
                (true, rs)
            }
            Op::Beq => (rs == rt, relative),
            Op::Bne => (rs != rt, relative),
            Op::Blez => (negative || rs == 0, relative),
            Op::Bgtz => (!negative && rs != 0, relative),
            Op::Bltz => (negative, relative),
            Op::Bgez => (!negative, relative),
            // The condition is always false.
            Op::Bc2f => (true, relative),
            Op::Bc2t => (false, relative),
            Op::Bltzal => {
                effect.write = Some((31, link));
                (negative, relative)
            }
            _ => {
                effect.write = Some((31, link));
                (!negative, relative)
            }
        };
        self.s.slot = true;
        self.s.slot_taken = taken;
        if taken {
            self.s.next_pc = target;
        }
        effect
    }

    /// Notes 3, 4, 9 and 11.
    fn memory<B: Bus, C: Coprocessor>(
        &mut self,
        bus: &mut B,
        cop2: &mut C,
        op: Op,
        word: Word,
        pending: Option<Load>,
    ) -> Result<Effect, Fault> {
        let address = self.reg(word.rs()).wrapping_add(word.simm());
        let rt = word.rt();
        let value = self.reg(rt);
        let mut effect = Effect::default();
        match op {
            Op::Lb => {
                let byte = self.load(bus, address, Width::Byte)?;
                effect.load = Some(Load::new(rt, (byte ^ 0x80).wrapping_sub(0x80)));
            }
            Op::Lbu => effect.load = Some(Load::new(rt, self.load(bus, address, Width::Byte)?)),
            Op::Lh => {
                let half = self.load(bus, address, Width::Half)?;
                effect.load = Some(Load::new(rt, (half ^ 0x8000).wrapping_sub(0x8000)));
            }
            Op::Lhu => effect.load = Some(Load::new(rt, self.load(bus, address, Width::Half)?)),
            Op::Lw => effect.load = Some(Load::new(rt, self.load(bus, address, Width::Word)?)),
            Op::Lwl | Op::Lwr => {
                // Note 4: merge with the value still in flight, if any.
                let current = pending
                    .filter(|load| load.reg == rt)
                    .map_or(value, |load| load.value);
                let memory = self.load(bus, address & !3, Width::Word)?;
                effect.load = Some(Load::new(rt, merge_load(op, address, current, memory)));
            }
            Op::Sb => self.store(bus, address, Width::Byte, value)?,
            Op::Sh => self.store(bus, address, Width::Half, value)?,
            Op::Sw => self.store(bus, address, Width::Word, value)?,
            Op::Swl => {
                let shift = (3 - (address & 3)) * 8;
                self.store_partial(bus, address, value >> shift, u32::MAX >> shift)?;
            }
            Op::Swr => {
                let shift = (address & 3) * 8;
                self.store_partial(bus, address, value << shift, u32::MAX << shift)?;
            }
            Op::Lwc2 => {
                self.require_cop2()?;
                let data = self.load(bus, address, Width::Word)?;
                cop2.write_data(rt, data);
            }
            _ => {
                self.require_cop2()?;
                let data = cop2.read_data(rt);
                self.store(bus, address, Width::Word, data)?;
            }
        }
        Ok(effect)
    }

    /// Note 12.
    fn coprocessor<C: Coprocessor>(
        &mut self,
        cop2: &mut C,
        op: Op,
        word: Word,
    ) -> Result<Effect, Fault> {
        let rt = word.rt();
        let rd = word.rd();
        let value = self.reg(rt);
        let mut effect = Effect::default();
        match op {
            Op::Mfc0 => {
                // Registers 16 to 31 answer in every mode (note 12).
                if rd < 16 {
                    self.require_cop0()?;
                }
                let read = cop0::read(&self.s, rd).ok_or(Fault::new(Excode::Reserved))?;
                effect.load = Some(Load::new(rt, read));
            }
            Op::Mtc0 => {
                self.require_cop0()?;
                cop0::write(&mut self.s, rd, value);
            }
            Op::Rfe => {
                self.require_cop0()?;
                self.s.sr = cop0::pop_mode(self.s.sr);
            }
            Op::Mfc2 => {
                self.require_cop2()?;
                effect.load = Some(Load::new(rt, cop2.read_data(rd)));
            }
            Op::Cfc2 => {
                self.require_cop2()?;
                effect.load = Some(Load::new(rt, cop2.read_control(rd)));
            }
            Op::Mtc2 => {
                self.require_cop2()?;
                cop2.write_data(rd, value);
            }
            Op::Ctc2 => {
                self.require_cop2()?;
                cop2.write_control(rd, value);
            }
            _ => {
                self.require_cop2()?;
                effect.cycles = u32::from(cop2.command(word.command()));
            }
        }
        Ok(effect)
    }

    fn require_cop0(&self) -> Result<(), Fault> {
        if self.s.sr & cop0::SR_KUC == 0 || self.s.sr & cop0::SR_CU0 != 0 {
            Ok(())
        } else {
            Err(Fault::new(Excode::CoprocessorUnusable))
        }
    }

    fn require_cop2(&self) -> Result<(), Fault> {
        if self.s.sr & cop0::SR_CU2 != 0 {
            Ok(())
        } else {
            Err(Fault::new(Excode::CoprocessorUnusable))
        }
    }
}

/// Register and immediate arithmetic: destination register and value.
fn alu(op: Op, word: Word, rs: u32, rt: u32) -> Result<(u8, u32), Fault> {
    let signed_less = |a: u32, b: u32| u32::from((a as i32) < (b as i32));
    Ok(match op {
        Op::Sll => (word.rd(), rt << word.shamt()),
        Op::Srl => (word.rd(), rt >> word.shamt()),
        Op::Sra => (word.rd(), ((rt as i32) >> word.shamt()) as u32),
        Op::Sllv => (word.rd(), rt << (rs & 31)),
        Op::Srlv => (word.rd(), rt >> (rs & 31)),
        Op::Srav => (word.rd(), ((rt as i32) >> (rs & 31)) as u32),
        Op::Add => (word.rd(), add_trapping(rs, rt)?),
        Op::Addu => (word.rd(), rs.wrapping_add(rt)),
        Op::Sub => (word.rd(), subtract_trapping(rs, rt)?),
        Op::Subu => (word.rd(), rs.wrapping_sub(rt)),
        Op::And => (word.rd(), rs & rt),
        Op::Or => (word.rd(), rs | rt),
        Op::Xor => (word.rd(), rs ^ rt),
        Op::Nor => (word.rd(), !(rs | rt)),
        Op::Slt => (word.rd(), signed_less(rs, rt)),
        Op::Sltu => (word.rd(), u32::from(rs < rt)),
        Op::Addi => (word.rt(), add_trapping(rs, word.simm())?),
        Op::Addiu => (word.rt(), rs.wrapping_add(word.simm())),
        Op::Slti => (word.rt(), signed_less(rs, word.simm())),
        Op::Sltiu => (word.rt(), u32::from(rs < word.simm())),
        Op::Andi => (word.rt(), rs & word.imm()),
        Op::Ori => (word.rt(), rs | word.imm()),
        Op::Xori => (word.rt(), rs ^ word.imm()),
        Op::Lui => (word.rt(), word.imm() << 16),
        _ => return Err(Fault::new(Excode::Reserved)),
    })
}

fn add_trapping(a: u32, b: u32) -> Result<u32, Fault> {
    (a as i32)
        .checked_add(b as i32)
        .map(|sum| sum as u32)
        .ok_or(Fault::new(Excode::Overflow))
}

fn subtract_trapping(a: u32, b: u32) -> Result<u32, Fault> {
    (a as i32)
        .checked_sub(b as i32)
        .map(|difference| difference as u32)
        .ok_or(Fault::new(Excode::Overflow))
}

/// Note 6: cycles of a multiply by the magnitude of its first operand.
const fn multiply_cycles(magnitude: u32) -> u32 {
    if magnitude < 0x800 {
        6
    } else if magnitude < 0x10_0000 {
        9
    } else {
        13
    }
}

/// Note 6: quotient and remainder of the signed divide.
fn divide_signed(rs: u32, rt: u32) -> (u32, u32) {
    let dividend = rs as i32;
    let divisor = rt as i32;
    if divisor == 0 {
        (if dividend < 0 { 1 } else { u32::MAX }, rs)
    } else if dividend == i32::MIN && divisor == -1 {
        (0x8000_0000, 0)
    } else {
        ((dividend / divisor) as u32, (dividend % divisor) as u32)
    }
}

/// Note 6: quotient and remainder of the unsigned divide.
fn divide_unsigned(rs: u32, rt: u32) -> (u32, u32) {
    rs.checked_div(rt)
        .map_or((u32::MAX, rs), |quotient| (quotient, rs % rt))
}

/// Note 4: the register value after `LWL` or `LWR`.
fn merge_load(op: Op, address: u32, current: u32, memory: u32) -> u32 {
    if op == Op::Lwl {
        let shift = (3 - (address & 3)) * 8;
        (current & !(u32::MAX << shift)) | (memory << shift)
    } else {
        let shift = (address & 3) * 8;
        (current & !(u32::MAX >> shift)) | (memory >> shift)
    }
}
