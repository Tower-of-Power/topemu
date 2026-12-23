// SPDX-License-Identifier: MPL-2.0
mod execute;

use top_state::{MemBlock, Pod, StateError, Stateful};

use crate::{
    IRQ1_VECTOR, IRQ2_VECTOR, Io, NMI_VECTOR, RESET_VECTOR, TIMER_VECTOR,
    alu::{B, I, T},
    bus::{
        Access, AccessKind, Bus, Direction, Event, Lines, Memory, MemoryRun, Phase, Progress, Read,
        Retirement, Target, Transfer,
    },
    micro::{Decode, Guard, Micro, Step},
    tables::{BLOCK_BYTE, BLOCK_FINISH, DECODE, IRQ},
};

static DECODED: [Decode; 256] = DECODE;

/// CPU clock divider, in CPU master-clock units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum Speed {
    #[default]
    Low = 0,
    High = 1,
}

impl Speed {
    #[must_use]
    pub const fn ticks(self) -> u8 {
        match self {
            Self::Low => crate::SLOW_CYCLE_TICKS,
            Self::High => crate::FAST_CYCLE_TICKS,
        }
    }
}

/// Architectural register image. B is synthesized only for stack writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Registers {
    #[id(1)]
    pub a: u8,
    #[id(2)]
    pub x: u8,
    #[id(3)]
    pub y: u8,
    #[id(4)]
    pub s: u8,
    #[id(5)]
    pub p: u8,
    #[id(6)]
    pub pc: u16,
    #[id(7)]
    pub mpr: [u8; 8],
}

impl Default for Registers {
    fn default() -> Self {
        Self {
            a: 0,
            x: 0,
            y: 0,
            s: 0,
            p: I,
            pc: 0,
            mpr: [0; 8],
        }
    }
}

/// Start of the on-chip and video register page.
const IO_PAGE: u32 = 0x1f_e000;

/// Translate one byte address. Crossing an 8 KiB page selects another MPR.
#[must_use]
pub const fn translate(mpr: &[u8; 8], logical: u16) -> u32 {
    ((mpr[(logical >> 13) as usize] as u32) << 13) | ((logical & 0x1fff) as u32)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum Program {
    #[default]
    Fetch = 0,
    Opcode = 1,
    Interrupt = 2,
    BlockByte = 3,
    BlockFinish = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
struct Block {
    #[id(1)]
    source: u16,
    #[id(2)]
    destination: u16,
    #[id(3)]
    remaining: u32,
    #[id(4)]
    odd: bool,
}

impl Block {
    /// No block transfer in progress. The instruction loads each field from its
    /// operands before the first byte moves.
    const IDLE: Self = Self {
        source: 0,
        destination: 0,
        remaining: 0,
        odd: false,
    };
}

/// Complete CPU continuation. The board saves its memory, pins and devices
/// at the same cut. Restoring this image performs no bus access.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct Snapshot {
    #[id(1)]
    registers: Registers,
    #[id(2)]
    speed: Speed,
    #[id(3)]
    io: Io,
    #[id(4)]
    mpr_latch: u8,
    #[id(5)]
    program: Program,
    #[id(6)]
    row: u8,
    #[id(7)]
    opcode: u8,
    #[id(8)]
    instruction_pc: u16,
    #[id(9)]
    operands: [u8; 6],
    #[id(10)]
    pointer: [u8; 2],
    #[id(11)]
    data: u8,
    #[id(12)]
    t_data: u8,
    #[id(13)]
    t_latch: bool,
    #[id(14)]
    irq_sample: u8,
    #[id(15)]
    nmi_level: bool,
    #[id(16)]
    nmi_pending: bool,
    #[id(17)]
    vector: u16,
    #[id(18)]
    block: Block,
    #[id(19)]
    phase: Phase,
    #[id(20)]
    remaining_ticks: u32,
    #[id(21)]
    post_wait: u32,
    #[id(22)]
    effect_data: u8,
}

impl Snapshot {
    /// The deterministic power-cycle image of specification section 1. Zeros
    /// for state that RESET leaves undefined follow the reference (U-1600).
    fn power_on() -> Self {
        Self {
            registers: Registers::default(),
            speed: Speed::Low,
            io: Io::default(),
            mpr_latch: 0,
            // At an instruction boundary. The fetch writes the row, opcode,
            // address, operands and data latches before the program reads them.
            program: Program::Fetch,
            row: 0,
            opcode: 0,
            instruction_pc: 0,
            operands: [0; 6],
            pointer: [0; 2],
            data: 0,
            t_data: 0,
            t_latch: false,
            block: Block::IDLE,
            // Every request is clear and none has been sampled or accepted.
            irq_sample: 0,
            nmi_level: false,
            nmi_pending: false,
            vector: 0,
            // No bus cycle has started.
            phase: Phase::Start,
            remaining_ticks: 0,
            post_wait: 0,
            effect_data: 0,
        }
    }
}

impl Default for Snapshot {
    fn default() -> Self {
        Self::power_on()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cpu {
    state: Snapshot,
}

impl Cpu {
    /// Start at an instruction boundary with a supplied register image.
    /// Use `reset` to initialize through the board's reset vector.
    #[must_use]
    pub fn from_registers(mut registers: Registers, speed: Speed) -> Self {
        registers.p &= !B;
        Self {
            state: Snapshot {
                registers,
                speed,
                ..Snapshot::default()
            },
        }
    }

    /// Initialize to the deterministic power-on image and read the two
    /// translated reset-vector bytes in order, outside the CPU cycle stream.
    pub fn reset(&mut self, bus: &mut impl Bus) {
        *self = Self::default();
        let low = self.reset_read(bus, RESET_VECTOR);
        let high = self.reset_read(bus, RESET_VECTOR.wrapping_add(1));
        self.state.registers.pc = u16::from_le_bytes([low, high]);
    }

    fn reset_read(&self, bus: &mut impl Bus, address: u16) -> u8 {
        let access = self.mapped(address, AccessKind::ResetVector, Direction::Read);
        Self::transfer(bus, access).data
    }

    #[must_use]
    pub const fn registers(&self) -> Registers {
        self.state.registers
    }

    #[must_use]
    pub const fn speed(&self) -> Speed {
        self.state.speed
    }

    #[must_use]
    pub const fn io(&self) -> &Io {
        &self.state.io
    }

    #[must_use]
    pub const fn snapshot(&self) -> Snapshot {
        self.state
    }

    /// # Errors
    /// Rejects inconsistent positions and invalid register images.
    pub fn restore(&mut self, snapshot: &Snapshot) -> Result<(), StateError> {
        Self::validate(snapshot, &())?;
        self.state = *snapshot;
        Ok(())
    }

    #[must_use]
    pub const fn phase(&self) -> Phase {
        self.state.phase
    }

    /// Master clocks the CPU can take in one step without changing phase,
    /// sampling an interrupt or reaching a bus effect.
    #[must_use]
    pub const fn idle_ticks(&self) -> u32 {
        match self.state.phase {
            Phase::Nominal | Phase::ReadWait | Phase::Contention | Phase::WriteWait => {
                self.state.remaining_ticks.saturating_sub(1)
            }
            Phase::Start | Phase::Effect | Phase::Finish => 0,
        }
    }

    #[must_use]
    pub const fn at_instruction_boundary(&self) -> bool {
        matches!(self.state.program, Program::Fetch) && matches!(self.state.phase, Phase::Start)
    }

    /// Update the debugger's register image at a fetch boundary.
    ///
    /// # Errors
    /// Rejects a write during an instruction or while dispatch is pending.
    pub fn set_registers(&mut self, mut registers: Registers) -> Result<(), StateError> {
        if !self.at_instruction_boundary() {
            return Err(StateError::InvalidScalar);
        }
        registers.p &= !B;
        self.state.registers = registers;
        Ok(())
    }

    /// Architectural registers at the cut. During a nominal opcode fetch the
    /// transfer flag has moved to its instruction latch but is still editable.
    #[must_use]
    pub const fn debug_registers(&self) -> Registers {
        let mut registers = self.state.registers;
        if self.editable_fetch() && self.state.t_latch {
            registers.p |= T;
        }
        registers
    }

    const fn editable_fetch(&self) -> bool {
        matches!(self.state.program, Program::Fetch) && matches!(self.state.phase, Phase::Nominal)
    }

    /// Edit before the opcode strobe, at the retained fetch cut. The current
    /// nominal cycle keeps its start edge and the new PC/MPR drives its strobe.
    ///
    /// # Errors
    /// Refuses a cut inside an instruction, interrupt or already decoded wait.
    pub fn set_debug_registers(&mut self, mut registers: Registers) -> Result<(), StateError> {
        if !self.editable_fetch() {
            return self.set_registers(registers);
        }
        self.state.t_latch = registers.p & T != 0;
        self.state.instruction_pc = registers.pc;
        registers.p &= !(B | T);
        self.state.registers = registers;
        Ok(())
    }

    /// Access for the current nominal cycle, if it has a bus effect and
    /// that effect is still outstanding. Safe to inspect repeatedly.
    #[must_use]
    pub fn pending_access(&self) -> Option<Access> {
        if matches!(self.state.phase, Phase::WriteWait | Phase::Finish) {
            return None;
        }
        self.access(self.step_at()?.0)
    }

    /// Whether the current nominal cycle has a bus effect, done or not.
    #[must_use]
    pub fn cycle_has_access(&self) -> bool {
        self.step_at().is_some_and(|step| step.0 != Micro::Idle)
    }

    /// Advance one phase, charging at most `budget` master clocks.
    /// Zero-budget calls can progress phases that consume no time. A
    /// timed phase remains pending when called with zero budget.
    ///
    /// # Panics
    /// Panics if the active microprogram position is invalid. The public
    /// constructors and checked restore path establish that invariant.
    pub fn step(&mut self, bus: &mut impl Bus, budget: u32) -> Progress {
        let micro = self.step_at().expect("active microprogram position").0;
        let (ticks, event) = match self.state.phase {
            Phase::Start => {
                self.start();
                (0, Event::Pending)
            }
            Phase::Nominal | Phase::ReadWait | Phase::Contention | Phase::WriteWait => {
                (self.clock(bus, micro, budget), Event::Pending)
            }
            Phase::Effect => (0, self.effect(bus, micro)),
            Phase::Finish => (0, self.finish(bus, micro)),
        };
        Progress { ticks, event }
    }

    fn start(&mut self) {
        if self.state.program == Program::Fetch {
            self.state.t_latch = self.state.registers.p & T != 0;
            self.state.registers.p &= !T;
            self.state.instruction_pc = self.state.registers.pc;
        }
        self.wait(Phase::Nominal, u32::from(self.speed().ticks()));
    }

    /// Run whole bus cycles while they fit in `budget`, touch only `memory`
    /// and no interrupt starts. It leaves the state that [`Self::step`]
    /// leaves at the same clock, with the next cycle already started.
    /// `lines` must hold for the whole budget.
    pub fn run_memory(&mut self, memory: &mut impl Memory, lines: Lines, budget: u32) -> MemoryRun {
        let mut run = MemoryRun::default();
        while self.state.phase == Phase::Nominal {
            let ticks = self.state.remaining_ticks;
            if ticks > budget - run.ticks {
                break;
            }
            let Some(Step(micro, _)) = self.step_at() else {
                break;
            };
            let data = match self.access(micro) {
                None => 0,
                Some(Access {
                    target: Target::Mapped { physical, .. },
                    direction,
                    ..
                }) if physical < IO_PAGE => {
                    let data = match direction {
                        Direction::Read => memory.load(physical),
                        Direction::Write(data) => memory.store(physical, data).then_some(data),
                    };
                    let Some(data) = data else { break };
                    run.transfers += 1;
                    data
                }
                Some(_) => break,
            };
            run.ticks += ticks;
            self.state.io.advance(ticks);
            self.track_nmi(lines);
            self.sample(lines);
            self.commit(micro, data);
            let event = if self.state.program == Program::Fetch {
                self.select(Program::Opcode);
                Event::Pending
            } else {
                self.next_step()
            };
            self.start();
            match event {
                Event::Retired(Retirement::Instruction { .. })
                    if self.state.program == Program::Interrupt =>
                {
                    run.interrupt = Some(true);
                    break;
                }
                Event::Retired(Retirement::Interrupt { .. }) => {
                    run.interrupt = Some(false);
                    break;
                }
                _ => {}
            }
        }
        run
    }

    fn clock(&mut self, bus: &mut impl Bus, micro: Micro, budget: u32) -> u32 {
        let ticks = budget.min(self.state.remaining_ticks);
        if ticks == 0 {
            return 0;
        }
        bus.advance(ticks);
        self.state.io.advance(ticks);
        self.state.remaining_ticks -= ticks;
        let lines = bus.lines();
        self.track_nmi(lines);
        if self.state.remaining_ticks == 0 {
            match self.state.phase {
                Phase::Nominal => {
                    self.sample(lines);
                    let mut wait = 0;
                    if let Some(access) = self.access(micro) {
                        wait = bus.fixed_wait(access, self.speed());
                        if matches!(access.direction, Direction::Write(_)) {
                            self.state.post_wait = wait;
                            wait = 0;
                        }
                    }
                    if wait == 0 {
                        self.state.phase = Phase::Effect;
                    } else {
                        self.wait(Phase::ReadWait, wait);
                    }
                }
                Phase::WriteWait => {
                    self.sample(lines);
                    self.state.phase = Phase::Finish;
                }
                _ => self.state.phase = Phase::Effect,
            }
        }
        ticks
    }

    fn effect(&mut self, bus: &mut impl Bus, micro: Micro) -> Event {
        let Some(access) = self.access(micro) else {
            self.state.phase = Phase::Finish;
            return Event::Internal;
        };
        if bus.contend(access) {
            self.wait(Phase::Contention, 3);
            return Event::Pending;
        }
        let transfer = match access.target {
            Target::Mapped {
                physical: physical @ 0x1f_e800..=0x1f_f7ff,
                ..
            } if bus.decode_io() => self.io_transfer(bus, access, physical),
            _ => Self::transfer(bus, access),
        };
        self.track_nmi(bus.lines());
        self.state.effect_data = transfer.data;
        let post = core::mem::take(&mut self.state.post_wait);
        if post == 0 {
            self.state.phase = Phase::Finish;
        } else {
            self.wait(Phase::WriteWait, post);
        }
        Event::Access(transfer)
    }

    fn transfer(bus: &mut impl Bus, access: Access) -> Transfer {
        match access.direction {
            Direction::Read => {
                let read = bus.read(access);
                Self::report(bus, access, read)
            }
            Direction::Write(data) => {
                bus.write(access);
                Self::report(bus, access, Read::Driven(data))
            }
        }
    }

    fn io_transfer(&mut self, bus: &mut impl Bus, access: Access, physical: u32) -> Transfer {
        match access.direction {
            Direction::Read => {
                let mut open = false;
                let data = self.state.io.read(physical, bus.lines(), || {
                    let result = bus.read(access);
                    open = matches!(result, Read::OpenBus(_));
                    result.value()
                });
                let read = if open {
                    Read::OpenBus(data)
                } else {
                    Read::Driven(data)
                };
                Self::report(bus, access, read)
            }
            Direction::Write(data) => {
                if self.state.io.write(physical, data) {
                    bus.write(access);
                }
                Self::report(bus, access, Read::Driven(data))
            }
        }
    }

    fn report(bus: &mut impl Bus, access: Access, read: Read) -> Transfer {
        let transfer = Transfer {
            access,
            data: read.value(),
            open_bus: matches!(read, Read::OpenBus(_)),
        };
        bus.observe(transfer);
        transfer
    }

    fn wait(&mut self, phase: Phase, ticks: u32) {
        self.state.phase = phase;
        self.state.remaining_ticks = ticks;
    }

    fn track_nmi(&mut self, lines: Lines) {
        self.state.nmi_pending |= lines.nmi && !self.state.nmi_level;
        self.state.nmi_level = lines.nmi;
    }

    fn sample(&mut self, lines: Lines) {
        self.state.irq_sample = if self.state.registers.p & I == 0 {
            self.state.io.eligible(lines)
        } else {
            0
        };
    }

    fn finish(&mut self, bus: &impl Bus, micro: Micro) -> Event {
        self.track_nmi(bus.lines());
        self.commit(micro, self.state.effect_data);
        self.state.effect_data = 0;
        self.state.phase = Phase::Start;
        match self.state.program {
            Program::Fetch => {
                self.select(Program::Opcode);
                Event::Pending
            }
            _ => self.next_step(),
        }
    }

    fn next_step(&mut self) -> Event {
        let mut row = self.state.row + 1;
        while let Some(&Step(_, guard)) = self.steps().get(usize::from(row)) {
            if self.guard(guard) {
                self.state.row = row;
                return Event::Pending;
            }
            row += 1;
        }
        match self.state.program {
            Program::Opcode if self.decode().opcode.mode == crate::Mode::Blk => {
                self.begin_block();
                self.select(Program::BlockByte);
                Event::Pending
            }
            Program::BlockByte => {
                self.advance_block();
                if self.state.block.remaining == 0 {
                    self.select(Program::BlockFinish);
                } else {
                    self.select(Program::BlockByte);
                }
                Event::Pending
            }
            Program::Interrupt => {
                let vector = self.state.vector;
                self.select(Program::Fetch);
                Event::Retired(Retirement::Interrupt { vector })
            }
            _ => {
                self.complete_opcode();
                self.retire_opcode()
            }
        }
    }

    fn retire_opcode(&mut self) -> Event {
        let vector = if self.decode().operation == crate::tables::Operation::Brk {
            None
        } else {
            self.interrupt_vector()
        };
        if let Some(vector) = vector {
            self.state.vector = vector;
            self.select(Program::Interrupt);
        } else {
            self.select(Program::Fetch);
        }
        Event::Retired(Retirement::Instruction {
            pc: self.state.instruction_pc,
            opcode: self.state.opcode,
        })
    }

    fn interrupt_vector(&mut self) -> Option<u16> {
        let sampled = self.state.irq_sample;
        if core::mem::take(&mut self.state.nmi_pending) {
            Some(NMI_VECTOR)
        } else if sampled & 4 != 0 && self.state.io.timer_eligible() {
            Some(TIMER_VECTOR)
        } else if sampled & 2 != 0 {
            Some(IRQ1_VECTOR)
        } else if sampled & 1 != 0 {
            Some(IRQ2_VECTOR)
        } else {
            None
        }
    }

    fn select(&mut self, program: Program) {
        self.state.program = program;
        self.state.row = 0;
    }

    fn decode(&self) -> &'static Decode {
        &DECODED[usize::from(self.state.opcode)]
    }

    fn steps(&self) -> &'static [Step] {
        match self.state.program {
            Program::Fetch => &[Step(Micro::Fetch, Guard::Always)],
            Program::Opcode => self.decode().steps,
            Program::Interrupt => IRQ,
            Program::BlockByte => BLOCK_BYTE,
            Program::BlockFinish => BLOCK_FINISH,
        }
    }

    fn step_at(&self) -> Option<Step> {
        self.steps().get(usize::from(self.state.row)).copied()
    }

    fn mapped(&self, logical: u16, kind: AccessKind, direction: Direction) -> Access {
        Access {
            target: Target::Mapped {
                logical,
                physical: translate(&self.state.registers.mpr, logical),
            },
            kind,
            direction,
        }
    }
}

impl Stateful for Cpu {
    type Scalars = Snapshot;
    type Config = ();
    const CHUNK: [u8; 4] = *b"6280";
    const VERSION: u16 = 1;

    fn config(&self) -> &() {
        &()
    }
    fn save_scalars(&self, out: &mut Snapshot) {
        *out = self.state;
    }
    fn load_scalars(&mut self, src: &Snapshot) {
        self.state = *src;
    }
    fn blocks<F: FnMut(&MemBlock)>(&self, _f: F) {}
    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, _f: F) {}

    fn validate(state: &Snapshot, (): &()) -> Result<(), StateError> {
        let cpu = Self { state: *state };
        let Step(micro, guard) = cpu.step_at().ok_or(StateError::InvalidScalar)?;
        let timed = matches!(
            state.phase,
            Phase::Nominal | Phase::ReadWait | Phase::Contention | Phase::WriteWait
        );
        if state.registers.p & B != 0
            || !state.io.valid()
            || state.irq_sample >= 8
            || !cpu.guard(guard)
            || timed != (state.remaining_ticks > 0)
            || (state.phase != Phase::Effect
                && state.phase != Phase::Contention
                && state.post_wait != 0)
        {
            return Err(StateError::InvalidScalar);
        }
        let access = cpu.access(micro);
        let write = access.is_some_and(|access| matches!(access.direction, Direction::Write(_)));
        if state.post_wait != 0 && !write {
            return Err(StateError::InvalidScalar);
        }
        let phase_ok = match state.phase {
            Phase::Start | Phase::Effect | Phase::Finish => true,
            Phase::Nominal => state.remaining_ticks <= u32::from(state.speed.ticks()),
            Phase::ReadWait => access.is_some_and(|access| access.direction == Direction::Read),
            Phase::Contention => access.is_some() && state.remaining_ticks <= 3,
            Phase::WriteWait => write,
        };
        let program_ok = match state.program {
            Program::Interrupt => matches!(
                state.vector,
                NMI_VECTOR | TIMER_VECTOR | IRQ1_VECTOR | IRQ2_VECTOR
            ),
            Program::BlockByte => {
                cpu.decode().opcode.mode == crate::Mode::Blk
                    && (1..=65_536).contains(&state.block.remaining)
            }
            Program::BlockFinish => {
                cpu.decode().opcode.mode == crate::Mode::Blk && state.block.remaining == 0
            }
            _ => true,
        };
        if phase_ok && program_ok {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}
