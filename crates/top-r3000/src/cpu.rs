// SPDX-License-Identifier: MPL-2.0
//! Instruction-step engine: semantics, the two delays and exception entry.
//! Note numbers refer to the specification in the crate header.

use crate::{
    CACHE_CONTROL, Op, Word,
    cop0::{self, Excode},
    decode,
    icache::{self, Ready},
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

/// Where the instruction sits.
#[derive(Clone, Copy, Debug)]
struct At {
    pc: u32,
    word: u32,
    in_slot: bool,
    taken: bool,
}

/// The CPU. The board calls [`Cpu::step`] once per instruction.
///
/// Only the snapshot is state. The other fields follow from it, and each
/// change of the cache, `SR`, `CAUSE`, the interrupt line or the cache control
/// word brings them up to date.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cpu {
    s: Snapshot,
    ready: Ready,
    /// Kernel mode, cache enabled and no interrupt to take. A fetch then only
    /// has to find its address in `ready`.
    plain: bool,
    /// Kernel mode, cache not isolated. An aligned access then goes to the
    /// board, if it is not for the cache control word.
    direct: bool,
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
        let mut cpu = Self {
            s: Snapshot::RESET,
            ready: Ready::EMPTY,
            plain: false,
            direct: false,
        };
        cpu.follow_mode();
        cpu
    }

    /// Applies a reset. The external interrupt line keeps its level.
    pub fn reset(&mut self) {
        self.s = Snapshot {
            irq_line: self.s.irq_line,
            ..Snapshot::RESET
        };
        self.follow();
    }

    /// Brings the derived fields up to date with a new snapshot.
    fn follow(&mut self) {
        self.ready = Ready::of(&self.s.cache);
        self.follow_mode();
    }

    /// The same after a change outside the cache contents.
    const fn follow_mode(&mut self) {
        let kernel = self.s.sr & cop0::SR_KUC == 0;
        self.plain =
            kernel && self.s.bcc & BCC_CACHE_ENABLE != 0 && !cop0::interrupt_pending(&self.s);
        self.direct = kernel && !self.isolated();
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
        self.follow();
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
        self.land();
        self.set_pc(address);
        self.s.cache = icache::ICache::EMPTY;
        self.ready = Ready::EMPTY;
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
    #[inline]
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
        self.follow_mode();
    }

    /// Sets the level of the external interrupt line (`CAUSE` bit 10).
    pub fn set_irq(&mut self, asserted: bool) {
        self.s.irq_line = asserted;
        self.follow_mode();
    }

    /// Executes instructions until [`Bus::spend`] asks for a stop, at least
    /// one. Each is a [`Cpu::step`]. Returns their number.
    pub fn run<B: Bus, C: Coprocessor>(&mut self, bus: &mut B, cop2: &mut C) -> u32 {
        self.repeat(bus, cop2, false).0
    }

    /// Executes one instruction, or enters one exception.
    pub fn step<B: Bus, C: Coprocessor>(&mut self, bus: &mut B, cop2: &mut C) -> Step {
        self.repeat(bus, cop2, true).1
    }

    /// The only loop over instructions, so that the code of an instruction
    /// exists once and inside it. Returns how many ran, and the last.
    fn repeat<B: Bus, C: Coprocessor>(
        &mut self,
        bus: &mut B,
        cop2: &mut C,
        once: bool,
    ) -> (u32, Step) {
        let mut steps = 1;
        loop {
            let step = self.instruction(bus, cop2);
            if once || !bus.spend(step.cycles) {
                return (steps, step);
            }
            steps += 1;
        }
    }

    #[inline]
    fn instruction<B: Bus, C: Coprocessor>(&mut self, bus: &mut B, cop2: &mut C) -> Step {
        let pc = self.s.pc;
        let (in_slot, taken) = (self.s.slot, self.s.slot_taken);
        let index = icache::word_index(pc);
        // Without bit 31, the first two segments have their physical address
        // and no other address has one that the cache can hold.
        let (word, op) = if self.plain && self.ready.keys[index] == pc & 0x7fff_ffff {
            (Word(self.s.cache.data[index]), self.ready.ops[index])
        } else {
            match self.begin(bus, cop2, pc) {
                Ok(word) => (word, decode(word)),
                Err(step) => return step,
            }
        };
        self.s.pc = self.s.next_pc;
        self.s.next_pc = self.s.next_pc.wrapping_add(4);
        self.s.slot = false;
        self.s.slot_taken = false;
        match self.execute(bus, cop2, op, word) {
            Ok(cycles) => Step {
                pc,
                word: word.0,
                cycles: self.settle(1 + cycles),
                exception: None,
            },
            Err(fault) => {
                let at = At {
                    pc,
                    word: word.0,
                    in_slot,
                    taken,
                };
                self.raise(fault, at, self.s.pc, 1)
            }
        }
    }

    /// Notes 7 to 10: the start of any instruction that is not in the cache
    /// or needs a look at the mode or the interrupts. Returns its word, or
    /// the exception that was entered instead.
    #[inline(never)]
    fn begin<B: Bus, C: Coprocessor>(
        &mut self,
        bus: &mut B,
        cop2: &mut C,
        pc: u32,
    ) -> Result<Word, Step> {
        let mut at = At {
            pc,
            word: 0,
            in_slot: self.s.slot,
            taken: self.s.slot_taken,
        };
        at.word = match self.cached_word(pc) {
            // A cached word can still be out of reach (note 9).
            Some(word) if self.check(pc, 3, Excode::AddressLoad).is_ok() => word,
            _ => match self.fetch(bus, pc) {
                Ok(word) => word,
                Err(fault) => {
                    self.land();
                    // An interrupt has priority over a failed fetch (note 8).
                    let fault = if cop0::interrupt_pending(&self.s) {
                        Fault::new(Excode::Interrupt)
                    } else {
                        fault
                    };
                    return Err(self.raise(fault, at, self.s.next_pc, 1));
                }
            },
        };
        let word = Word(at.word);
        if cop0::interrupt_pending(&self.s) {
            // Note 7: a coprocessor-2 command still runs before the entry.
            let mut cycles = 1;
            if decode(word) == Op::Cop2Command && self.s.sr & cop0::SR_CU2 != 0 {
                cycles += u32::from(cop2.command(word.command()));
            }
            self.land();
            let fault = Fault::new(Excode::Interrupt);
            return Err(self.raise(fault, at, self.s.next_pc, cycles));
        }
        Ok(word)
    }

    #[inline]
    fn reg(&self, index: u8) -> u32 {
        self.s.gpr[usize::from(index & 31)]
    }

    /// Writes a general register. Register 0 stays zero.
    #[inline]
    fn set_reg(&mut self, index: u8, value: u32) {
        self.s.gpr[usize::from(index & 31)] = value;
        self.s.gpr[0] = 0;
    }

    /// Note 3: the load of the instruction before lands.
    #[inline]
    fn land(&mut self) -> Option<Load> {
        let pending = self.s.load.take();
        if let Some(load) = pending {
            self.set_reg(load.reg, load.value);
        }
        pending
    }

    /// Note 3: sends `value` to register `reg`, where it lands after the next
    /// instruction. `seen` is what this instruction read there. A load of the
    /// instruction before to the same register never lands.
    #[inline]
    fn send(&mut self, reg: u8, seen: u32, value: u32) {
        self.set_reg(reg, seen);
        self.s.load = Some(Load::new(reg, value));
    }

    /// Advances the multiply and divide unit by the cycles just spent.
    #[inline]
    fn settle(&mut self, cycles: u32) -> u32 {
        if self.s.muldiv_left != 0 {
            self.s.muldiv_left = self.s.muldiv_left.saturating_sub(cycles);
        }
        cycles
    }

    /// Note 8. `resume` is where execution would have continued after a
    /// delay slot; after a taken branch it is recorded in `TAR`.
    #[cold]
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
        self.follow_mode();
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

    #[inline]
    fn user_violation(&self, address: u32) -> bool {
        self.s.sr & cop0::SR_KUC != 0 && address >= 0x8000_0000
    }

    #[inline]
    const fn isolated(&self) -> bool {
        self.s.sr & cop0::SR_ISC != 0
    }

    /// Notes 9 and 10: a fetch that the cache does not answer.
    fn fetch<B: Bus>(&mut self, bus: &mut B, pc: u32) -> Result<u32, Fault> {
        self.check(pc, 3, Excode::AddressLoad)?;
        let first = bus.fetch(pc).map_err(|_| Fault::new(Excode::BusFetch))?;
        if !(icache::cached(pc) && self.s.bcc & BCC_CACHE_ENABLE != 0) {
            return Ok(first);
        }
        // Refill from the missing word to the end of its line (U-4503).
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
        self.ready.update(&self.s.cache, pc);
        Ok(first)
    }

    #[inline]
    fn check(&self, address: u32, alignment: u32, code: Excode) -> Result<(), Fault> {
        if address & alignment != 0 || self.user_violation(address) {
            Err(Fault::address(code, address))
        } else {
            Ok(())
        }
    }

    #[inline]
    fn load<B: Bus>(&self, bus: &mut B, address: u32, width: Width) -> Result<u32, Fault> {
        if self.direct && address & width.alignment() == 0 && address != CACHE_CONTROL {
            Self::load_bus(bus, address, width)
        } else {
            self.load_checked(bus, address, width)
        }
    }

    #[inline]
    fn load_bus<B: Bus>(bus: &mut B, address: u32, width: Width) -> Result<u32, Fault> {
        bus.load(address, width)
            .map(|value| value & width.mask())
            .map_err(|_| Fault::new(Excode::BusData))
    }

    /// A load with every rule about its address and the cache.
    #[inline(never)]
    fn load_checked<B: Bus>(&self, bus: &mut B, address: u32, width: Width) -> Result<u32, Fault> {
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
        Self::load_bus(bus, address, width)
    }

    #[inline]
    fn store<B: Bus>(
        &mut self,
        bus: &mut B,
        address: u32,
        width: Width,
        value: u32,
    ) -> Result<(), Fault> {
        if self.direct && address & width.alignment() == 0 && address != CACHE_CONTROL {
            Self::store_bus(bus, address, width, value)
        } else {
            self.store_checked(bus, address, width, value)
        }
    }

    #[inline]
    fn store_bus<B: Bus>(bus: &mut B, address: u32, width: Width, value: u32) -> Result<(), Fault> {
        bus.store(address, width, value)
            .map_err(|_| Fault::new(Excode::BusData))
    }

    /// A store with every rule about its address and the cache.
    #[inline(never)]
    fn store_checked<B: Bus>(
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
            self.follow_mode();
            return Ok(());
        }
        Self::store_bus(bus, address, width, value)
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
        self.ready.update(&self.s.cache, address);
    }

    /// Runs the instruction `word`, with `pc` already at the next one. The
    /// operands are read before the load of the instruction before lands
    /// (note 3). Returns the cycles beyond the first.
    #[inline]
    #[allow(
        clippy::too_many_lines,
        reason = "one arm for each operation of the instruction set"
    )]
    fn execute<B: Bus, C: Coprocessor>(
        &mut self,
        bus: &mut B,
        cop2: &mut C,
        op: Op,
        word: Word,
    ) -> Result<u32, Fault> {
        let rs = self.reg(word.rs());
        let rt = self.reg(word.rt());
        let pending = self.land();
        let address = rs.wrapping_add(word.simm());
        match op {
            // Note 5.
            Op::Sll => self.set_reg(word.rd(), rt << word.shamt()),
            Op::Srl => self.set_reg(word.rd(), rt >> word.shamt()),
            Op::Sra => self.set_reg(word.rd(), ((rt as i32) >> word.shamt()) as u32),
            Op::Sllv => self.set_reg(word.rd(), rt << (rs & 31)),
            Op::Srlv => self.set_reg(word.rd(), rt >> (rs & 31)),
            Op::Srav => self.set_reg(word.rd(), ((rt as i32) >> (rs & 31)) as u32),
            Op::Add => self.set_reg(word.rd(), add_trapping(rs, rt)?),
            Op::Addu => self.set_reg(word.rd(), rs.wrapping_add(rt)),
            Op::Sub => self.set_reg(word.rd(), subtract_trapping(rs, rt)?),
            Op::Subu => self.set_reg(word.rd(), rs.wrapping_sub(rt)),
            Op::And => self.set_reg(word.rd(), rs & rt),
            Op::Or => self.set_reg(word.rd(), rs | rt),
            Op::Xor => self.set_reg(word.rd(), rs ^ rt),
            Op::Nor => self.set_reg(word.rd(), !(rs | rt)),
            Op::Slt => self.set_reg(word.rd(), signed_less(rs, rt)),
            Op::Sltu => self.set_reg(word.rd(), u32::from(rs < rt)),
            Op::Addi => self.set_reg(word.rt(), add_trapping(rs, word.simm())?),
            Op::Addiu => self.set_reg(word.rt(), rs.wrapping_add(word.simm())),
            Op::Slti => self.set_reg(word.rt(), signed_less(rs, word.simm())),
            Op::Sltiu => self.set_reg(word.rt(), u32::from(rs < word.simm())),
            Op::Andi => self.set_reg(word.rt(), rs & word.imm()),
            Op::Ori => self.set_reg(word.rt(), rs | word.imm()),
            Op::Xori => self.set_reg(word.rt(), rs ^ word.imm()),
            Op::Lui => self.set_reg(word.rt(), word.imm() << 16),

            // Note 6. The move from `HI` or `LO` waits for a running multiply
            // or divide.
            Op::Mfhi | Op::Mflo => {
                let value = if op == Op::Mfhi { self.s.hi } else { self.s.lo };
                self.set_reg(word.rd(), value);
                return Ok(core::mem::take(&mut self.s.muldiv_left));
            }
            Op::Mthi => self.s.hi = rs,
            Op::Mtlo => self.s.lo = rs,
            Op::Mult | Op::Multu | Op::Div | Op::Divu => self.multiply_divide(op, rs, rt),

            // Note 2.
            Op::J => self.jump(word),
            Op::Jal => {
                self.set_reg(31, self.s.next_pc);
                self.jump(word);
            }
            Op::Jr => self.branch(true, rs),
            Op::Jalr => {
                self.set_reg(word.rd(), self.s.next_pc);
                self.branch(true, rs);
            }
            Op::Beq => self.branch_relative(rs == rt, word),
            Op::Bne => self.branch_relative(rs != rt, word),
            Op::Blez => self.branch_relative(rs as i32 <= 0, word),
            Op::Bgtz => self.branch_relative(rs as i32 > 0, word),
            Op::Bltz => self.branch_relative((rs as i32) < 0, word),
            Op::Bgez => self.branch_relative(rs as i32 >= 0, word),
            Op::Bltzal => {
                self.set_reg(31, self.s.next_pc);
                self.branch_relative((rs as i32) < 0, word);
            }
            Op::Bgezal => {
                self.set_reg(31, self.s.next_pc);
                self.branch_relative(rs as i32 >= 0, word);
            }
            // The condition is always false (note 12).
            Op::Bc2f | Op::Bc2t => {
                self.require_cop2()?;
                self.branch_relative(op == Op::Bc2f, word);
            }

            // Notes 3, 4, 9 and 11.
            Op::Lb => {
                let byte = self.load(bus, address, Width::Byte)?;
                self.send(word.rt(), rt, (byte ^ 0x80).wrapping_sub(0x80));
            }
            Op::Lbu => {
                let byte = self.load(bus, address, Width::Byte)?;
                self.send(word.rt(), rt, byte);
            }
            Op::Lh => {
                let half = self.load(bus, address, Width::Half)?;
                self.send(word.rt(), rt, (half ^ 0x8000).wrapping_sub(0x8000));
            }
            Op::Lhu => {
                let half = self.load(bus, address, Width::Half)?;
                self.send(word.rt(), rt, half);
            }
            Op::Lw => {
                let value = self.load(bus, address, Width::Word)?;
                self.send(word.rt(), rt, value);
            }
            Op::Lwl | Op::Lwr => {
                // Note 4: merge with the value still in flight, if any.
                let current = pending
                    .filter(|load| load.reg == word.rt())
                    .map_or(rt, |load| load.value);
                let memory = self.load(bus, address & !3, Width::Word)?;
                self.send(word.rt(), rt, merge_load(op, address, current, memory));
            }
            Op::Sb => self.store(bus, address, Width::Byte, rt)?,
            Op::Sh => self.store(bus, address, Width::Half, rt)?,
            Op::Sw => self.store(bus, address, Width::Word, rt)?,
            Op::Swl => {
                let shift = (3 - (address & 3)) * 8;
                self.store_partial(bus, address, rt >> shift, u32::MAX >> shift)?;
            }
            Op::Swr => {
                let shift = (address & 3) * 8;
                self.store_partial(bus, address, rt << shift, u32::MAX << shift)?;
            }
            Op::Lwc2 => {
                self.require_cop2()?;
                let data = self.load(bus, address, Width::Word)?;
                cop2.write_data(word.rt(), data);
            }
            Op::Swc2 => {
                self.require_cop2()?;
                let data = cop2.read_data(word.rt());
                self.store(bus, address, Width::Word, data)?;
            }

            // Note 12.
            Op::Mfc0 => {
                // Registers 16 to 31 answer in every mode.
                if word.rd() < 16 {
                    self.require_cop0()?;
                }
                let value = cop0::read(&self.s, word.rd()).ok_or(Fault::new(Excode::Reserved))?;
                self.send(word.rt(), rt, value);
            }
            Op::Mtc0 => {
                self.require_cop0()?;
                cop0::write(&mut self.s, word.rd(), rt);
                self.follow_mode();
            }
            Op::Rfe => {
                self.require_cop0()?;
                self.s.sr = cop0::pop_mode(self.s.sr);
                self.follow_mode();
            }
            Op::Mfc2 => {
                self.require_cop2()?;
                self.send(word.rt(), rt, cop2.read_data(word.rd()));
            }
            Op::Cfc2 => {
                self.require_cop2()?;
                self.send(word.rt(), rt, cop2.read_control(word.rd()));
            }
            Op::Mtc2 => {
                self.require_cop2()?;
                cop2.write_data(word.rd(), rt);
            }
            Op::Ctc2 => {
                self.require_cop2()?;
                cop2.write_control(word.rd(), rt);
            }
            Op::Cop2Command => {
                self.require_cop2()?;
                return Ok(u32::from(cop2.command(word.command())));
            }

            Op::Syscall => return Err(Fault::new(Excode::Syscall)),
            Op::Break => return Err(Fault::new(Excode::Breakpoint)),
            Op::CoprocessorUnusable(_) => return Err(Fault::new(Excode::CoprocessorUnusable)),
            Op::Reserved => return Err(Fault::new(Excode::Reserved)),
        }
        Ok(0)
    }

    /// Note 6.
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
    #[inline]
    fn branch(&mut self, taken: bool, target: u32) {
        self.s.slot = true;
        self.s.slot_taken = taken;
        if taken {
            self.s.next_pc = target;
        }
    }

    /// A branch with the signed word offset of `word`.
    #[inline]
    fn branch_relative(&mut self, taken: bool, word: Word) {
        self.branch(taken, self.s.pc.wrapping_add(word.simm() << 2));
    }

    /// A jump inside the 256 MiB segment of the delay slot.
    #[inline]
    fn jump(&mut self, word: Word) {
        self.branch(true, (self.s.pc & 0xf000_0000) | (word.target() << 2));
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

#[inline]
fn signed_less(a: u32, b: u32) -> u32 {
    u32::from((a as i32) < (b as i32))
}

#[inline]
fn add_trapping(a: u32, b: u32) -> Result<u32, Fault> {
    (a as i32)
        .checked_add(b as i32)
        .map(|sum| sum as u32)
        .ok_or(Fault::new(Excode::Overflow))
}

#[inline]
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
#[inline]
fn merge_load(op: Op, address: u32, current: u32, memory: u32) -> u32 {
    if op == Op::Lwl {
        let shift = (3 - (address & 3)) * 8;
        (current & !(u32::MAX << shift)) | (memory << shift)
    } else {
        let shift = (address & 3) * 8;
        (current & !(u32::MAX >> shift)) | (memory >> shift)
    }
}
