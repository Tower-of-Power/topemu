// SPDX-License-Identifier: MPL-2.0
//! # Sound: the AICA, its processor and its memory
//!
//! ## Overview
//!
//! [`Sound`] runs the ARM7DI together with the [`Chip`] that contains it. The
//! two share the 2 MiB of sound memory, which the owner holds. For each output
//! sample the processor gets its clocks first, and then the chip gives the
//! sample.
//!
//! The census uses [`Sound::sample_play`] in place of [`Sound::sample`]
//! only with an immutable ARM driver, no external memory writes and no
//! tracing. It retains the model's sample boundary and executes a final
//! instruction directly when it straddles that boundary.
//!
//! [`Sound::sample_direct`] is the fast path of a normal run: the processor
//! goes through `top_arm::armv3::Arm60::run_direct`, which makes the same bus
//! cycles as the model. The guards are in the header of that file. Class:
//! Proved (`tests/sound.rs`). Off switch: [`Sound::sample`].
//!
//! ## Behaviour and quirks
//!
//! 1. **Reset.** The processor stands still while bit 0 of `2C00` is set. When
//!    it is cleared, the processor starts at address 0. (official \[1] §4.2.2,
//!    confidence high)
//! 2. **Interrupt.** The chip has one interrupt output for its processor. It
//!    is the fast interrupt. (consensus \[4], whose driver handles only that
//!    one, confidence medium; U-5253)
//! 3. **Time.** The processor has 512 clocks for each output sample, and every
//!    bus cycle takes one. (provisional, U-5250) An instruction that runs past
//!    a sample shortens the next one.
//! 4. **DMA inside the chip.** Registers `2880` to `288C` copy 32-bit words
//!    between the sound memory and the registers, in either direction, or
//!    clear the destination. (official \[1] §8.4.5, confidence high) It takes
//!    no time here, and a length of 0 copies nothing. (provisional, U-5259)
//! 5. **Closed memory.** Bits 2 and 3 of `2880` close the sound memory to the
//!    sound processor and to the main processor. A closed read gives zero and
//!    a closed write is lost. (official \[1] that they do, confidence high;
//!    the value is provisional, U-5253)
//!
//! ## Known unknowns
//!
//! U-5250, U-5253, U-5259.
//!
//! References are those of the crate header.

use top_aica::arm_bus::register_byte;
use top_aica::{ArmClock, ArmTarget, Chip, Effect, Side, SoundMemory};
use top_arm::armv3::{Arm60, Arm60Config, Arm60Observer, Arm60State, DirectBus};
use top_arm::{Bus, Cycle, Dir, Kind, Lines, Size, arm7di};
use top_state::{StateError, Stateful, pod_struct};

use crate::traffic::{Instruction, Log};

/// The processor. It is the only master of its bus.
const ARM: Arm60Config = arm7di::aica(0);
/// Clocks of the processor for each output sample (quirk 3).
const CLOCKS: u32 = ArmClock::AUDIO_BLOCK.per_sample;
/// The DMA writes zeros (bit 15 of `2888`).
const DMA_CLEAR: u16 = 0x8000;
/// The DMA goes from the registers to the memory (bit 15 of `288C`).
const DMA_TO_MEMORY: u16 = 0x8000;

/// The sound chip with its processor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sound {
    chip: Chip,
    arm: Arm60State,
    /// Clocks that the processor has used of the next sample.
    ahead: u32,
}

/// Everything in the sound chip but its processor, which has a saved form of
/// its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SoundState {
    chip: Chip,
    ahead: u32,
}

pod_struct!(SoundState {
    1 => chip: Chip,
    2 => ahead: u32 => 0..0x400,
});

impl Sound {
    /// After a reset the processor is held.
    pub const RESET: Self = Self {
        chip: Chip::RESET,
        arm: Arm60::power_on(ARM),
        ahead: 0,
    };

    /// The two parts of a saved state.
    #[must_use]
    pub const fn state(&self) -> (SoundState, Arm60State) {
        let Self { chip, arm, ahead } = *self;
        (SoundState { chip, ahead }, arm)
    }

    /// Takes the parts of a saved state.
    ///
    /// # Errors
    /// Refuses values that the chip or its processor cannot have.
    pub fn restore(&mut self, state: &SoundState, arm: &Arm60State) -> Result<(), StateError> {
        Arm60::validate(arm, &ARM)?;
        if !state.chip.is_valid() {
            return Err(StateError::InvalidScalar);
        }
        *self = Self {
            chip: state.chip,
            arm: *arm,
            ahead: state.ahead,
        };
        Ok(())
    }

    /// The chip, for a viewer and for the interrupt outputs.
    #[must_use]
    pub const fn chip(&self) -> &Chip {
        &self.chip
    }

    /// The state of the processor, for a viewer.
    #[must_use]
    pub const fn arm(&self) -> &Arm60State {
        &self.arm
    }

    /// A detached copy for inspecting the instruction pipeline and register
    /// banks with the same configuration as the running ARM7DI.
    #[must_use]
    pub const fn arm_snapshot(&self) -> Arm60 {
        Arm60::from_state(ARM, self.arm)
    }

    /// One byte on the ARM7DI bus, respecting memory inhibits and the ARM
    /// side of the register window. Does not acknowledge a monitor read.
    #[must_use]
    pub fn peek_arm_byte(&self, address: u32, memory: &[u8]) -> u8 {
        match ArmTarget::of(address) {
            ArmTarget::Memory(at) if self.chip.common.memory_readable(Side::Arm) => {
                load::<1>(memory, at)[0]
            }
            ArmTarget::Register(at) => register_byte(self.chip.peek(Side::Arm, at & !3), at),
            ArmTarget::Memory(_) | ArmTarget::Open => 0,
        }
    }

    /// The main processor reads the register at `offset`.
    pub fn read(&mut self, offset: u32) -> u16 {
        self.chip.read(Side::Main, offset)
    }

    /// The main processor writes the register at `offset`.
    pub fn write<M: SoundMemory + ?Sized>(&mut self, offset: u32, value: u16, memory: &mut M) {
        match self.chip.write(Side::Main, offset, value, memory.bytes()) {
            Effect::StartDma => run_dma(&mut self.chip, memory),
            Effect::HoldArm => self.hold(),
            Effect::ReleaseArm | Effect::None => {}
        }
    }

    /// The main processor reads a byte of the sound memory (quirk 5).
    #[must_use]
    pub fn read_memory(&self, offset: u32, memory: &[u8]) -> u8 {
        if self.chip.common.memory_readable(Side::Main) {
            memory.get(offset as usize).copied().unwrap_or(0)
        } else {
            0
        }
    }

    /// The main processor writes a byte of the sound memory (quirk 5).
    pub fn write_memory<M: SoundMemory + ?Sized>(&self, offset: u32, value: u8, memory: &mut M) {
        if self.chip.common.memory_writable(Side::Main) {
            memory.store(offset as usize, &[value]);
        }
    }

    /// Runs one output sample. `external` is the sample of the disc drive,
    /// left and right; so is the result.
    pub fn sample<M: SoundMemory + ?Sized>(
        &mut self,
        external: [i16; 2],
        memory: &mut M,
    ) -> [i16; 2] {
        self.sample_with_trace(external, memory, 0, &mut Log::default())
    }

    /// The same as [`Self::sample`] with the processor on its fast path.
    pub fn sample_direct<M: SoundMemory + ?Sized>(
        &mut self,
        external: [i16; 2],
        memory: &mut M,
    ) -> [i16; 2] {
        if self.chip.common.arm_reset {
            self.hold();
        } else {
            let mut arm = self.arm_snapshot();
            let mut bus = ArmBus {
                chip: &mut self.chip,
                memory,
                clocks: self.ahead,
            };
            arm.run_direct(&mut bus);
            self.ahead = bus.clocks - CLOCKS;
            self.arm = *arm.state();
        }
        self.chip.sample(external, memory)
    }

    /// Execute the same 512-clock sample as [`Self::sample`] with the
    /// transient ARM block cache. The caller must notify the engine of
    /// external RAM writes and resets, and use Exact when tracing.
    ///
    /// # Panics
    /// If the ARM executor violates the block scheduler contract.
    pub fn sample_play<M: SoundMemory + ?Sized>(
        &mut self,
        external: [i16; 2],
        memory: &mut M,
        engine: &mut top_aica::AicaArmPlayEngine,
        tick: u64,
    ) -> [i16; 2] {
        use top_block::BlockBudget;
        use top_time::{DcTimebase, Time};

        if self.chip.common.arm_reset {
            engine.reset();
            self.hold();
            return self.chip.sample(external, memory);
        }
        let mut arm = self.arm_snapshot();
        let period = core::num::NonZeroU64::new(DcTimebase::AUDIO_CLOCK).unwrap();
        let mut clocks = u64::from(self.ahead);
        let mut host = crate::sound_play::DcAicaArmHost::new(&mut arm, &mut self.chip, memory);
        while clocks < u64::from(CLOCKS) {
            let start = tick.saturating_sub((u64::from(CLOCKS) - clocks) * period.get());
            let budget = BlockBudget::new(Time::dc(start), period, u64::from(CLOCKS) - clocks, 64);
            let step = engine.step(&mut host, budget).expect("ARM block schedule");
            if step.outcome.cycles_consumed != 0 {
                clocks += step.outcome.cycles_consumed;
                continue;
            }
            // One instruction straddles the sample. Carry its excess just
            // as run_arm does, including writes made by the final step.
            let last = host.step_arm_once();
            if let Some((addr, len)) = last.arm_ram_write {
                engine.notify_arm_ram_write(addr, len);
            }
            if let Some((addr, len)) = last.dma_ram_write {
                engine.notify_host_ram_write(addr, len);
            }
            clocks += last.cycles;
        }
        self.ahead = u32::try_from(clocks - u64::from(CLOCKS)).expect("single ARM instruction");
        self.arm = *arm.state();
        self.chip.sample(external, memory)
    }

    pub(crate) fn sample_with_trace<M: SoundMemory + ?Sized>(
        &mut self,
        external: [i16; 2],
        memory: &mut M,
        tick: u64,
        log: &mut Log<Instruction>,
    ) -> [i16; 2] {
        if self.chip.common.arm_reset {
            self.hold();
        } else {
            self.run_arm(memory, tick, log);
        }
        self.chip.sample(external, memory)
    }

    /// Puts the processor back to its start.
    const fn hold(&mut self) {
        self.arm = Arm60::power_on(ARM);
        self.ahead = 0;
    }

    fn run_arm<M: SoundMemory + ?Sized>(
        &mut self,
        memory: &mut M,
        tick: u64,
        log: &mut Log<Instruction>,
    ) {
        let mut arm = self.arm_snapshot();
        let mut bus = ArmBus {
            chip: &mut self.chip,
            memory,
            clocks: self.ahead,
        };
        while let Some(lines) = bus.lines() {
            if log.capacity() == 0 {
                arm.step_bus(&mut bus, lines);
            } else {
                let mut issued = Issued::default();
                let mut fetch = Fetch {
                    bus: &mut bus,
                    opcode: arm.synchronous_opcode(),
                };
                arm.step_bus_observed(&mut fetch, lines, &mut issued);
                if let (Some(pc), Some(opcode)) = (issued.pc, fetch.opcode) {
                    log.record(|| Instruction { tick, pc, opcode });
                }
            }
        }
        self.ahead = bus.clocks - CLOCKS;
        self.arm = *arm.state();
    }
}

/// Interrupt entry can replace the instruction at the head of the pipeline.
#[derive(Default)]
struct Issued {
    pc: Option<u32>,
}

impl Arm60Observer for Issued {
    fn insn(&mut self, pc: u32, _: u64) {
        self.pc = Some(pc);
    }
}

/// Normally the word is already prefetched. On release from reset the first
/// fetch of the initial refill supplies it during the step itself.
struct Fetch<'a, B> {
    bus: &'a mut B,
    opcode: Option<u32>,
}

impl<B: Bus> Bus for Fetch<'_, B> {
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        let result = self.bus.cycle(cycle, value);
        if cycle.fetch {
            self.opcode.get_or_insert(result);
        }
        result
    }
}

/// What the processor sees of the chip.
struct ArmBus<'a, M: SoundMemory + ?Sized> {
    chip: &'a mut Chip,
    memory: &'a mut M,
    clocks: u32,
}

impl<M: SoundMemory + ?Sized> ArmBus<'_, M> {
    #[inline]
    fn read(&mut self, address: u32, size: Size) -> u32 {
        let byte = size == Size::Byte;
        match ArmTarget::of(address) {
            ArmTarget::Memory(_) if !self.chip.common.memory_readable(Side::Arm) => 0,
            ArmTarget::Memory(at) if byte => u32::from(load::<1>(self.memory.bytes(), at)[0]),
            ArmTarget::Memory(at) => u32::from_le_bytes(load(self.memory.bytes(), at & !3)),
            ArmTarget::Register(at) => {
                let value = self.chip.read(Side::Arm, at & !3);
                if byte {
                    u32::from(register_byte(value, at))
                } else {
                    u32::from(value)
                }
            }
            ArmTarget::Open => 0,
        }
    }

    fn write(&mut self, address: u32, size: Size, value: u32) {
        let bytes = value.to_le_bytes();
        let byte = size == Size::Byte;
        match ArmTarget::of(address) {
            ArmTarget::Memory(_) if !self.chip.common.memory_writable(Side::Arm) => {}
            ArmTarget::Memory(at) => {
                if byte {
                    self.memory.store(at as usize, &bytes[..1]);
                } else {
                    self.memory.store((at & !3) as usize, &bytes);
                }
            }
            ArmTarget::Register(at) => {
                let effect = if byte {
                    self.chip.write_arm_byte(at, bytes[0], self.memory.bytes())
                } else {
                    let word = u16::from_le_bytes([bytes[0], bytes[1]]);
                    self.chip
                        .write(Side::Arm, at & !3, word, self.memory.bytes())
                };
                // The processor cannot hold or release itself.
                if effect == Effect::StartDma {
                    run_dma(self.chip, self.memory);
                }
            }
            ArmTarget::Open => {}
        }
    }
}

impl<M: SoundMemory + ?Sized> Bus for ArmBus<'_, M> {
    #[inline]
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        self.clocks += 1;
        match (cycle.kind, cycle.dir) {
            (Kind::I, _) => 0,
            (_, Dir::Read) => self.read(cycle.address, cycle.size),
            (_, Dir::Write) => {
                self.write(cycle.address, cycle.size, value);
                0
            }
        }
    }
}

impl<M: SoundMemory + ?Sized> DirectBus for ArmBus<'_, M> {
    /// Until the processor has used the clocks of the sample (quirk 3).
    #[inline]
    fn lines(&mut self) -> Option<Lines> {
        (self.clocks < CLOCKS).then(|| Lines {
            irq: false,
            fiq: self.chip.common.arm_interrupt(),
        })
    }
}

/// `N` bytes of the memory from `at`. Past the end there are zeros.
fn load<const N: usize>(memory: &[u8], at: u32) -> [u8; N] {
    let mut bytes = [0; N];
    if let Some(found) = memory.get(at as usize..at as usize + N) {
        bytes.copy_from_slice(found);
    }
    bytes
}

/// The whole DMA inside the chip (quirk 4).
pub(crate) fn run_dma<M: SoundMemory + ?Sized>(chip: &mut Chip, memory: &mut M) {
    let [high, low, register, length] = chip.common.dma;
    let start = (u32::from(high >> 9) << 16) | u32::from(low);
    let first = u32::from(register & 0x7FFC);
    let clear = register & DMA_CLEAR != 0;
    for step in (0..u32::from(length & 0x7FFC)).step_by(4) {
        let (at, offset) = (start + step, first + step);
        if length & DMA_TO_MEMORY != 0 {
            let value = if clear {
                0
            } else {
                chip.read(Side::Main, offset)
            };
            memory.store(at as usize, &u32::from(value).to_le_bytes());
        } else {
            let [a, b, ..] = if clear {
                [0; 4]
            } else {
                load(memory.bytes(), at)
            };
            chip.write(
                Side::Main,
                offset,
                u16::from_le_bytes([a, b]),
                memory.bytes(),
            );
        }
    }
    chip.common.dma_done();
}
