// SPDX-License-Identifier: MPL-2.0
//! Processor state, reset, the machine-cycle sequencer, the timer/counter
//! and interrupt entry. Note numbers refer to the crate header.

use top_state::{MemBlock, Pod, StateError, Stateful};

use crate::{
    TIMER_PRESCALE, VECTOR_EXTERNAL, VECTOR_RESET, VECTOR_TIMER,
    bus::{Bus, Fetch, Inputs, ProgramSource},
    table::TABLE,
};

/// PSW bit 7: carry.
pub(crate) const PSW_CY: u8 = 0x80;
/// PSW bit 6: auxiliary carry.
pub(crate) const PSW_AC: u8 = 0x40;
/// PSW bit 5: user flag F0.
pub(crate) const PSW_F0: u8 = 0x20;
/// PSW bit 4: register bank select.
pub(crate) const PSW_BS: u8 = 0x10;
/// PSW bit 3: not implemented, reads 1. Kept 0 in [`Registers::psw`].
pub(crate) const PSW_ONE: u8 = 0x08;
/// PSW bits 2–0: stack pointer.
pub(crate) const PSW_SP: u8 = 0x07;

/// First RAM location of the stack (note 5).
const STACK_BASE: u8 = 8;
/// First RAM location of register bank 1.
const BANK1_BASE: u8 = 24;
/// Prescaler value that `STRT T` sets: the next cycle makes it 0 without
/// counting (note 8).
pub(crate) const PRESCALER_START: u8 = 0xff;
/// Bytes of RAM kept in the state, the largest of the supported parts.
pub const RAM_MAX: usize = 128;

/// Supported parts. They differ in internal ROM and RAM size only.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Model {
    /// 1 KiB ROM, 64 bytes RAM.
    I8048 = 0,
    /// No ROM, 64 bytes RAM.
    I8035 = 1,
    /// 2 KiB ROM, 128 bytes RAM.
    I8049 = 2,
    /// No ROM, 128 bytes RAM.
    I8039 = 3,
}

impl Model {
    /// Bytes of internal program memory; fetches below this address use
    /// no `PSEN` strobe.
    #[must_use]
    pub const fn rom_len(self) -> u16 {
        match self {
            Self::I8048 => 0x400,
            Self::I8049 => 0x800,
            Self::I8035 | Self::I8039 => 0,
        }
    }

    /// Bytes of internal data memory.
    #[must_use]
    pub const fn ram_len(self) -> usize {
        match self {
            Self::I8048 | Self::I8035 => 64,
            Self::I8049 | Self::I8039 => 128,
        }
    }

    /// Mask applied to an indirect RAM address: the upper bits of `@Ri`
    /// are ignored (crate reference \[1] ch. 4 for the 64-byte parts;
    /// inferred for the 128-byte parts).
    #[must_use]
    pub const fn ram_mask(self) -> u8 {
        match self {
            Self::I8048 | Self::I8035 => 0x3f,
            Self::I8049 | Self::I8039 => 0x7f,
        }
    }
}

/// What clocks the timer/counter (note 8).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum TimerMode {
    /// After reset or `STOP TCNT`.
    Stopped = 0,
    /// `STRT T`: machine cycles through the ÷32 prescaler.
    Timer = 1,
    /// `STRT CNT`: high-to-low transitions of T1.
    Counter = 2,
}

/// Position of the sequencer between machine cycles.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Phase {
    /// The next cycle fetches an opcode or starts an interrupt entry.
    Fetch = 0,
    /// The next cycle is the second cycle of the instruction in
    /// [`Registers::opcode`].
    Second = 1,
    /// The next cycle is the second cycle of an interrupt entry.
    Entry = 2,
}

/// The complete state of the part.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[allow(clippy::struct_excessive_bools, reason = "independent chip latches")]
pub struct Registers {
    #[id(1)]
    pub model: Model,
    /// Accumulator.
    #[id(2)]
    pub a: u8,
    /// Program counter, 12 bits.
    #[id(3)]
    pub pc: u16,
    /// Program status word with bit 3 kept 0; reads set it (note 5).
    #[id(4)]
    pub psw: u8,
    /// User flag F1.
    #[id(5)]
    pub f1: bool,
    /// Memory bank flip-flop set by `SEL MB1` (note 3).
    #[id(6)]
    pub dbf: bool,
    /// Timer/counter register.
    #[id(7)]
    pub timer: u8,
    /// Timer-mode prescaler, 0 to 31, or [`PRESCALER_START`] in the cycle
    /// after `STRT T`.
    #[id(8)]
    pub prescaler: u8,
    #[id(9)]
    pub timer_mode: TimerMode,
    /// Timer flag tested and cleared by `JTF` (note 7).
    #[id(10)]
    pub timer_flag: bool,
    /// Latched timer interrupt request (note 7).
    #[id(11)]
    pub timer_request: bool,
    /// `EN I` is in effect.
    #[id(12)]
    pub external_enabled: bool,
    /// `EN TCNTI` is in effect.
    #[id(13)]
    pub timer_enabled: bool,
    /// An interrupt is in service until `RETR` (note 6).
    #[id(14)]
    pub in_service: bool,
    /// Port 1 output latch.
    #[id(15)]
    pub p1: u8,
    /// Port 2 output latch.
    #[id(16)]
    pub p2: u8,
    /// `BUS` output latch written by `OUTL BUS,A`.
    #[id(17)]
    pub bus_latch: u8,
    /// T0 outputs the state clock (`ENT0 CLK`).
    #[id(18)]
    pub t0_clock: bool,
    /// Level of T1 in the previous machine cycle, for the counter edge.
    #[id(19)]
    pub t1_previous: bool,
    /// `INT` was low in the last cycle of the previous instruction.
    #[id(20)]
    pub int_sampled: bool,
    #[id(21)]
    pub phase: Phase,
    /// Opcode of the instruction in progress or last completed.
    #[id(22)]
    pub opcode: u8,
    /// Address of that opcode.
    #[id(23)]
    pub origin: u16,
    /// Internal data memory. Parts with 64 bytes use the lower half.
    #[id(24)]
    pub ram: [u8; RAM_MAX],
    /// The timer request was set before the last cycle of the previous
    /// instruction (note 6).
    #[id(25)]
    pub timer_sampled: bool,
    /// Outcome of a conditional jump, sampled in its first cycle (note 13).
    #[id(26)]
    pub condition: bool,
}

impl Registers {
    /// State after power is applied and reset released. RAM, A, the carry
    /// flags and the timer value are not defined by reset (note 11);
    /// they start at zero so that a run is reproducible.
    #[must_use]
    pub const fn power_on(model: Model) -> Self {
        Self {
            model,
            a: 0,
            pc: VECTOR_RESET,
            psw: 0,
            f1: false,
            dbf: false,
            timer: 0,
            prescaler: 0,
            timer_mode: TimerMode::Stopped,
            timer_flag: false,
            timer_request: false,
            external_enabled: false,
            timer_enabled: false,
            in_service: false,
            p1: 0xff,
            p2: 0xff,
            bus_latch: 0xff,
            t0_clock: false,
            t1_previous: false,
            int_sampled: false,
            phase: Phase::Fetch,
            opcode: 0,
            origin: VECTOR_RESET,
            ram: [0; RAM_MAX],
            timer_sampled: false,
            condition: false,
        }
    }

    /// The PSW as a program reads it, with bit 3 set.
    #[must_use]
    pub const fn psw_read(&self) -> u8 {
        self.psw | PSW_ONE
    }

    /// The stack pointer, 0 to 7.
    #[must_use]
    pub const fn stack_pointer(&self) -> u8 {
        self.psw & PSW_SP
    }

    /// The carry flag.
    #[must_use]
    pub const fn carry(&self) -> bool {
        self.psw & PSW_CY != 0
    }

    /// The auxiliary carry flag.
    #[must_use]
    pub const fn aux_carry(&self) -> bool {
        self.psw & PSW_AC != 0
    }

    /// RAM address of register 0 of the selected bank.
    #[must_use]
    pub const fn bank_base(&self) -> u8 {
        if self.psw & PSW_BS == 0 {
            0
        } else {
            BANK1_BASE
        }
    }
}

/// What one machine cycle did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Step {
    /// First cycle of a two-cycle instruction: the opcode was fetched.
    Fetched { address: u16, opcode: u8 },
    /// The instruction that started at `address` finished in this cycle.
    Completed { address: u16, opcode: u8 },
    /// First cycle of an interrupt entry: the return address was stored
    /// and the program counter loaded with `vector`.
    InterruptEntry { vector: u16 },
    /// Second cycle of an interrupt entry.
    InterruptEntered,
}

/// An MCS-48 processor.
pub struct Mcs48 {
    model: Model,
    pub(crate) state: Registers,
}

impl Mcs48 {
    /// Builds a part in its power-on state.
    #[must_use]
    pub const fn new(model: Model) -> Self {
        Self {
            model,
            state: Registers::power_on(model),
        }
    }

    /// The part this core models.
    #[must_use]
    pub const fn model(&self) -> Model {
        self.model
    }

    /// The current state.
    #[must_use]
    pub const fn registers(&self) -> &Registers {
        &self.state
    }

    /// Whether the next cycle starts an instruction or an interrupt entry.
    #[must_use]
    pub const fn at_instruction_boundary(&self) -> bool {
        matches!(self.state.phase, Phase::Fetch)
    }

    /// Whether the next cycle starts an interrupt entry instead of the
    /// instruction at PC (note 6).
    #[must_use]
    pub const fn takes_interrupt(&self) -> bool {
        self.at_instruction_boundary() && self.pending_vector().is_some()
    }

    /// Applies `RESET` (note 11). A, CY, AC, RAM and the timer value keep
    /// their contents.
    pub fn reset(&mut self) {
        let s = &mut self.state;
        s.pc = VECTOR_RESET;
        // Stack pointer, register bank and F0 are cleared; CY and AC stay.
        s.psw &= PSW_CY | PSW_AC;
        s.f1 = false;
        s.dbf = false;
        s.prescaler = 0;
        s.timer_mode = TimerMode::Stopped;
        s.timer_flag = false;
        s.timer_request = false;
        s.external_enabled = false;
        s.timer_enabled = false;
        s.in_service = false;
        s.p1 = 0xff;
        s.p2 = 0xff;
        s.bus_latch = 0xff;
        s.t0_clock = false;
        s.int_sampled = false;
        s.timer_sampled = false;
        s.phase = Phase::Fetch;
        s.origin = VECTOR_RESET;
    }

    /// Copies the state out.
    #[must_use]
    pub const fn snapshot(&self) -> Registers {
        self.state
    }

    /// Replaces the state.
    ///
    /// # Errors
    /// Rejects a state of another model or one the part cannot be in.
    pub fn restore(&mut self, state: &Registers) -> Result<(), StateError> {
        Self::validate(state, &self.model)?;
        self.state = *state;
        Ok(())
    }

    /// Runs one machine cycle (15 oscillator periods).
    ///
    /// The cycle samples the input pins and either fetches an opcode
    /// (executing it if it is a one-cycle instruction), finishes a
    /// two-cycle instruction, or performs one cycle of an interrupt entry.
    /// A `MOVX` or expander strobe ends before the pins are sampled.
    /// The timer/counter advances after the opcode fetch and the sample of
    /// a jump condition, and before the rest (note 13).
    pub fn cycle<B: Bus>(&mut self, bus: &mut B) -> Step {
        if matches!(self.state.phase, Phase::Second) {
            self.execute_strobe(TABLE[usize::from(self.state.opcode)], bus);
        }
        let inputs = bus.inputs();
        let timer_request = self.state.timer_request;
        match self.state.phase {
            Phase::Entry => {
                self.tick_timer(inputs);
                self.state.phase = Phase::Fetch;
                Step::InterruptEntered
            }
            Phase::Fetch => {
                if let Some(vector) = self.pending_vector() {
                    self.enter_interrupt(vector);
                    self.tick_timer(inputs);
                    return Step::InterruptEntry { vector };
                }
                let address = self.state.pc;
                let opcode = self.fetch(bus, Fetch::Opcode);
                self.state.origin = address;
                self.state.opcode = opcode;
                let entry = TABLE[usize::from(opcode)];
                if entry.cycles == 1 {
                    self.tick_timer(inputs);
                    self.execute_single(opcode, bus);
                    self.state.int_sampled = inputs.int_low;
                    self.state.timer_sampled = timer_request;
                    Step::Completed { address, opcode }
                } else {
                    self.state.condition = self.sample_condition(entry, inputs);
                    self.tick_timer(inputs);
                    self.execute_first_half(entry, bus);
                    self.state.phase = Phase::Second;
                    Step::Fetched { address, opcode }
                }
            }
            Phase::Second => {
                let opcode = self.state.opcode;
                self.tick_timer(inputs);
                self.execute_double(opcode, bus);
                self.state.phase = Phase::Fetch;
                self.state.int_sampled = inputs.int_low;
                self.state.timer_sampled = timer_request;
                Step::Completed {
                    address: self.state.origin,
                    opcode,
                }
            }
        }
    }

    /// Advances the timer/counter by one machine cycle (notes 7 and 8).
    fn tick_timer(&mut self, inputs: Inputs) {
        let s = &mut self.state;
        let count = match s.timer_mode {
            TimerMode::Stopped => false,
            TimerMode::Timer => {
                s.prescaler = s.prescaler.wrapping_add(1);
                let count = s.prescaler == TIMER_PRESCALE;
                if count {
                    s.prescaler = 0;
                }
                count
            }
            TimerMode::Counter => s.t1_previous && !inputs.t1,
        };
        s.t1_previous = inputs.t1;
        if count {
            s.timer = s.timer.wrapping_add(1);
            if s.timer == 0 {
                s.timer_flag = true;
                if s.timer_enabled {
                    s.timer_request = true;
                }
            }
        }
    }

    /// The vector of the interrupt to take before the next instruction,
    /// if any (note 6). The external request has priority.
    const fn pending_vector(&self) -> Option<u16> {
        let s = &self.state;
        if s.in_service {
            None
        } else if s.external_enabled && s.int_sampled {
            Some(VECTOR_EXTERNAL)
        } else if s.timer_request && s.timer_sampled {
            Some(VECTOR_TIMER)
        } else {
            None
        }
    }

    /// First cycle of an interrupt entry: a `CALL` to the vector with
    /// bit 11 clear. Entry length is U-4203.
    fn enter_interrupt(&mut self, vector: u16) {
        self.push();
        self.state.pc = vector;
        self.state.in_service = true;
        if vector == VECTOR_TIMER {
            self.state.timer_request = false;
        }
        self.state.phase = Phase::Entry;
    }

    /// Reads the program byte at PC and increments the low 11 bits of PC
    /// (note 3).
    pub(crate) fn fetch<B: Bus>(&mut self, bus: &mut B, kind: Fetch) -> u8 {
        let address = self.state.pc;
        let data = self.read_program(bus, address, kind);
        self.state.pc = (address & 0x800) | (address.wrapping_add(1) & 0x7ff);
        data
    }

    /// Reads a program byte without touching PC.
    pub(crate) fn read_program<B: Bus>(&self, bus: &mut B, address: u16, kind: Fetch) -> u8 {
        let source = if address < self.model.rom_len() {
            ProgramSource::Internal
        } else {
            ProgramSource::External
        };
        bus.program(address & 0x0fff, kind, source)
    }

    /// Reads internal RAM; address bits above the part's size are ignored.
    pub(crate) fn ram(&self, address: u8) -> u8 {
        self.state.ram[usize::from(address & self.model.ram_mask())]
    }

    /// Writes internal RAM.
    pub(crate) fn set_ram(&mut self, address: u8, data: u8) {
        self.state.ram[usize::from(address & self.model.ram_mask())] = data;
    }

    /// Reads register `r` (0 to 7) of the selected bank.
    pub(crate) fn reg(&self, r: u8) -> u8 {
        self.ram(self.state.bank_base() + (r & 7))
    }

    /// Writes register `r` (0 to 7) of the selected bank.
    pub(crate) fn set_reg(&mut self, r: u8, data: u8) {
        self.set_ram(self.state.bank_base() + (r & 7), data);
    }

    /// Stores PC and PSW bits 7–4 on the stack and increments the stack
    /// pointer modulo 8 (note 5).
    pub(crate) fn push(&mut self) {
        let sp = self.state.stack_pointer();
        let base = STACK_BASE + 2 * sp;
        let [low, high] = self.state.pc.to_le_bytes();
        self.set_ram(base, low);
        self.set_ram(base + 1, (self.state.psw & 0xf0) | (high & 0x0f));
        self.state.psw = (self.state.psw & !PSW_SP) | ((sp + 1) & PSW_SP);
    }

    /// Decrements the stack pointer and restores PC, and PSW bits 7–4
    /// when `with_psw` is set (`RETR`).
    pub(crate) fn pop(&mut self, with_psw: bool) {
        let sp = self.state.stack_pointer().wrapping_sub(1) & PSW_SP;
        let base = STACK_BASE + 2 * sp;
        let low = self.ram(base);
        let high = self.ram(base + 1);
        // Bit 11 stays 0 while an interrupt is in service (note 3).
        let high_mask = if self.state.in_service { 0x07 } else { 0x0f };
        self.state.pc = u16::from_le_bytes([low, high & high_mask]);
        let mut psw = (self.state.psw & !PSW_SP) | sp;
        if with_psw {
            psw = (psw & 0x0f) | (high & 0xf0);
        }
        self.state.psw = psw;
    }

    /// Sets or clears PSW bits.
    pub(crate) fn set_flag(&mut self, mask: u8, on: bool) {
        if on {
            self.state.psw |= mask;
        } else {
            self.state.psw &= !mask;
        }
    }
}

impl Stateful for Mcs48 {
    type Scalars = Registers;
    type Config = Model;
    const CHUNK: [u8; 4] = *b"MC48";
    const VERSION: u16 = 1;

    fn config(&self) -> &Model {
        &self.model
    }
    fn save_scalars(&self, out: &mut Registers) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &Registers) {
        self.state = *src;
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(s: &Registers, model: &Model) -> Result<(), StateError> {
        if s.model != *model {
            return Err(StateError::Identity);
        }
        let second_of_single =
            matches!(s.phase, Phase::Second) && TABLE[usize::from(s.opcode)].cycles != 2;
        let ram_beyond_part = s.ram[model.ram_len()..].iter().any(|&byte| byte != 0);
        if s.pc > 0x0fff
            || s.origin > 0x0fff
            || s.psw & PSW_ONE != 0
            || (s.prescaler >= TIMER_PRESCALE && s.prescaler != PRESCALER_START)
            || (s.timer_request && !s.timer_enabled)
            || second_of_single
            || ram_beyond_part
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}
