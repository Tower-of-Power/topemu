// SPDX-License-Identifier: MPL-2.0
//! The sequencer, the excitation source and the sample clock.

use top_state::{Pod, StateError};

use crate::{
    SpeechMemory,
    filter::{self, amplitude},
    microcode::{A, AI, MODE_PRECISE, MODE_TWELVE, P, PI, Update},
};

/// Samples in a period of noise or silence.
const FLAT_PERIOD: u8 = 64;
/// Instructions the sequencer may finish in one sample. The real fetch time
/// is not known (U-4306); the limit keeps a loop of branches from hanging
/// the caller.
const INSTRUCTIONS_PER_SAMPLE: u8 = 32;
const NOISE_SEED: u16 = 1;
const NOISE_TAPS: u16 = 0x4001;

/// What the sequencer is collecting from the stream.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
#[repr(u8)]
enum Stage {
    Instruction = 0,
    /// The low byte of a branch address.
    Address = 1,
    /// The data field of the register in `field`.
    Data = 2,
}

/// The speech processor.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Pod)]
pub struct Sp0256 {
    #[id(1)]
    registers: [u8; 16],
    /// Last two outputs of each filter stage, newest first.
    #[id(2)]
    memory: [i16; 12],
    #[id(3)]
    noise: u16,
    /// Pitch periods left, counting the current one.
    #[id(4)]
    periods: u8,
    /// Samples left in the current period.
    #[id(5)]
    samples: u8,
    #[id(6)]
    stage: Stage,
    /// Bits collected so far, first bit lowest.
    #[id(7)]
    shift: u16,
    #[id(8)]
    collected: u8,
    /// Opcode in bits 7:4 and immediate in bits 3:0.
    #[id(9)]
    instruction: u8,
    #[id(10)]
    field: u8,
    #[id(11)]
    update: Update,
    #[id(12)]
    mode: u8,
    /// Repeat bits 5:4 for the next parameter instruction.
    #[id(13)]
    repeat_high: u8,
    /// Repeat count of the chain whose data is being read.
    #[id(14)]
    repeat: u8,
    #[id(15)]
    page: u8,
    #[id(16)]
    in_subroutine: bool,
    #[id(17)]
    halted: bool,
    #[id(18)]
    command: u8,
    #[id(19)]
    command_waiting: bool,
}

impl Sp0256 {
    /// Tag of the chip's state in every machine that has one. The layout is
    /// registered in `schemas/shared.lock`.
    pub const CHUNK: [u8; 4] = *b"S256";
    pub const VERSION: u16 = 1;

    /// The chip after reset: halted, silent, page 1.
    pub const COLD: Self = Self {
        registers: [0; 16],
        memory: [0; 12],
        noise: NOISE_SEED,
        periods: 0,
        samples: 0,
        stage: Stage::Instruction,
        shift: 0,
        collected: 0,
        instruction: 0,
        field: 0,
        update: Update::NONE,
        mode: 0,
        repeat_high: 0,
        repeat: 0,
        page: 1,
        in_subroutine: false,
        halted: true,
        command: 0,
        command_waiting: false,
    };

    /// The reset input.
    pub fn reset(&mut self) {
        *self = Self::COLD;
    }

    /// The host loads a command. It is lost, and the result is `false`, when
    /// the previous one has not been taken yet.
    pub fn command(&mut self, command: u8) -> bool {
        if self.command_waiting {
            return false;
        }
        self.command = command;
        self.command_waiting = true;
        true
    }

    /// The load request output: the chip can take a command.
    #[must_use]
    pub const fn ready(&self) -> bool {
        !self.command_waiting
    }

    /// The standby output: nothing is playing and no command waits.
    #[must_use]
    pub const fn standby(&self) -> bool {
        self.halted && !self.command_waiting
    }

    /// The sixteen parameter registers in load order (lib.rs).
    #[must_use]
    pub const fn registers(&self) -> &[u8; 16] {
        &self.registers
    }

    /// Runs one sample period and returns the converter level.
    pub fn sample<M: SpeechMemory>(&mut self, memory: &mut M) -> i8 {
        let mut first = false;
        if self.samples == 0 {
            if self.periods != 0 {
                self.finish_period();
            }
            if self.periods == 0 && !self.sequence(memory) {
                return 0;
            }
            self.samples = match self.registers[P] {
                0 => FLAT_PERIOD,
                period => period,
            };
            self.memory = [0; 12];
            first = true;
        }
        self.samples -= 1;
        let input = self.excite(first);
        let output = filter::run(&self.registers[2..14], &mut self.memory, input);
        i8::try_from((output >> 4).clamp(-128, 127)).unwrap_or(0)
    }

    fn excite(&mut self, first: bool) -> i16 {
        let level = amplitude(self.registers[A]);
        if self.registers[P] != 0 {
            return if first { level } else { 0 };
        }
        let bit = self.noise & 1 != 0;
        self.noise >>= 1;
        if bit {
            self.noise ^= NOISE_TAPS;
            level
        } else {
            -level
        }
    }

    /// The end of a pitch period: the two interpolation registers act.
    fn finish_period(&mut self) {
        self.periods -= 1;
        self.registers[A] = self.registers[A].wrapping_add(self.registers[AI]);
        self.registers[P] = self.registers[P].wrapping_add(self.registers[PI]);
    }

    /// Collects `count` bits, first bit lowest. `None` when the memory has
    /// run dry; what arrived is kept.
    fn take<M: SpeechMemory>(&mut self, memory: &mut M, count: u8) -> Option<u8> {
        while self.collected < count {
            let bit = memory.bit()?;
            self.shift |= u16::from(bit) << self.collected;
            self.collected += 1;
        }
        let value = self.shift.to_le_bytes()[0];
        self.shift = 0;
        self.collected = 0;
        Some(value)
    }

    /// Runs instructions until one starts a sound. `false` when the chip is
    /// halted, the memory has run dry or the sample's time is used up.
    fn sequence<M: SpeechMemory>(&mut self, memory: &mut M) -> bool {
        for _ in 0..INSTRUCTIONS_PER_SAMPLE {
            if self.halted {
                if !self.command_waiting {
                    return false;
                }
                self.start_command(memory);
            }
            match self.step(memory) {
                Some(true) => return true,
                Some(false) => {}
                None => return false,
            }
        }
        false
    }

    fn start_command<M: SpeechMemory>(&mut self, memory: &mut M) {
        self.halted = false;
        self.command_waiting = false;
        self.in_subroutine = false;
        self.registers = [0; 16];
        self.update = Update::NONE;
        memory.load(0x1000 | u16::from(self.command) << 1);
    }

    /// Runs or continues one instruction. `Some(true)` when it started a
    /// sound, `None` when the memory ran dry.
    fn step<M: SpeechMemory>(&mut self, memory: &mut M) -> Option<bool> {
        if self.stage == Stage::Instruction {
            self.instruction = self.take(memory, 8)?;
        }
        let immediate = self.instruction & 0x0f;
        match self.instruction >> 4 {
            0 if immediate == 0 => self.give_back(memory),
            0 => self.page = reverse(immediate) >> 4,
            1 => {
                self.repeat_high = (immediate & 3) << 4;
                self.mode = immediate >> 2;
            }
            op @ (13 | 14) => {
                self.stage = Stage::Address;
                let low = reverse(self.take(memory, 8)?);
                self.stage = Stage::Instruction;
                let high = self.page << 4 | reverse(immediate) >> 4;
                if op == 13 {
                    memory.save_return();
                    self.in_subroutine = true;
                }
                memory.load(u16::from_be_bytes([high, low]));
            }
            op => return self.parameters(memory, op, immediate),
        }
        Some(false)
    }

    /// The return instruction outside a subroutine ends the command.
    fn give_back<M: SpeechMemory>(&mut self, memory: &mut M) {
        if self.in_subroutine {
            self.in_subroutine = false;
            memory.load_return();
        } else {
            self.halted = true;
            self.registers = [0; 16];
        }
    }

    fn parameters<M: SpeechMemory>(
        &mut self,
        memory: &mut M,
        op: u8,
        immediate: u8,
    ) -> Option<bool> {
        if self.stage == Stage::Instruction {
            self.update.join(Update::of(op, self.mode));
            self.repeat = self.repeat_high | immediate;
            self.repeat_high = 0;
            if self.repeat == 0 {
                return Some(false);
            }
            self.update.apply_clear(&mut self.registers);
            self.field = 0;
            self.stage = Stage::Data;
        }
        while let Some(index) = self.update.next(self.field) {
            let width = self.update.width(index, self.mode);
            let data = self.take(memory, width)?;
            self.update
                .store(&mut self.registers, index, self.mode, data);
            self.field = index + 1;
        }
        if op == 15 {
            self.registers[P] = FLAT_PERIOD;
        }
        self.stage = Stage::Instruction;
        self.update = Update::NONE;
        self.periods = self.repeat;
        Some(true)
    }

    /// Command waiting for the sequencer, if the load latch is occupied.
    #[must_use]
    pub fn pending_command(&self) -> Option<u8> {
        self.command_waiting.then_some(self.command)
    }

    /// Whether a return will use the address saved on the serial bus.
    #[must_use]
    pub const fn in_subroutine(&self) -> bool {
        self.in_subroutine
    }

    /// Checks the invariants a restored state must satisfy.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] when a counter or latch holds a
    /// value the chip cannot reach.
    pub fn validate(&self) -> Result<(), StateError> {
        let valid = self.collected < 8
            && self.shift >> self.collected == 0
            && self.field <= 16
            && self.mode & !(MODE_PRECISE | MODE_TWELVE) == 0
            && self.repeat_high & !0x30 == 0
            && self.repeat < 64
            && self.periods < 64
            && (1..16).contains(&self.page)
            && self.noise != 0
            && (self.samples == 0 || self.periods != 0);
        if valid {
            Ok(())
        } else {
            Err(StateError::InvalidScalar)
        }
    }
}

const fn reverse(value: u8) -> u8 {
    value.reverse_bits()
}
