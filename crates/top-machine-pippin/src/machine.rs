// SPDX-License-Identifier: MPL-2.0
//! The machine: the processor, the board and their clock.

use alloc::boxed::Box;
use core::fmt;

use top_pippin::{
    memory::{Memory, MemoryError, MemoryIds},
    model::Model,
};
use top_ppc::{Cpu, Insn, Observer, Op, Registers, Step, cost};
use top_state::MemId;
use top_time::{PippinTimebase, Time};

use crate::{
    PROCESSOR_REVISION,
    board::Board,
    reach::{Refusal, Refused},
    state::{Parameters, power_on},
};

/// Clocks to enter an exception (crate note 3).
const EXCEPTION: u32 = 3;
/// Clocks of one round while the processor stands still.
const HALTED: u32 = 4;
/// Core clocks in one step of the time base.
const TIME_BASE: u64 = PippinTimebase::TIME_BASE_STEP / PippinTimebase::CORE_CLOCK;

const MEMORY_IDS: MemoryIds = MemoryIds {
    ram: MemId {
        path: [0, 0, 0, 0],
        key: 1,
    },
    frame_buffer: MemId {
        path: [2, 0, 0, 0],
        key: 1,
    },
};

/// Why a machine was not built.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildError {
    /// The memory of this model is not known (U-5022), or no memory module
    /// has this many mebibytes.
    Memory { model: Model, module_mib: usize },
    /// The ROM image does not have 4 MiB.
    RomSize,
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Memory { model, module_mib } => write!(
                f,
                "the memory of the {model:?} with a module of {module_mib} MiB is not known"
            ),
            Self::RomSize => f.write_str("the ROM image does not have 4 MiB"),
        }
    }
}

impl core::error::Error for BuildError {}

/// Why a machine did not go on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stop {
    /// Something that is not modelled (crate note 6).
    Refused(Refused),
    /// Emulated time has reached its end (ADR-0058 §2). The machine did not
    /// change.
    Horizon,
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refused) => refused.fmt(f),
            Self::Horizon => f.write_str("the emulated clock has reached its end"),
        }
    }
}

impl core::error::Error for Stop {}

/// The word of the instruction that runs.
struct Word(u32);

impl Observer for Word {
    fn instruction(&mut self, _: &Registers, word: u32) {
        self.0 = word;
    }
}

/// The assembled console.
pub struct Machine {
    pub(crate) params: Parameters,
    pub(crate) cpu: Cpu,
    pub(crate) board: Board,
    /// Core clocks since power on, at the end of the last part.
    pub(crate) clock: u64,
    /// Clocks already spent on the open instruction.
    pub(crate) spent: u32,
    /// The processor is in the checkstop state.
    pub(crate) halted: bool,
    /// The last refusal. It is a report and not a part of the state.
    pub(crate) refused: Option<Refused>,
    /// The machine stands inside a refused part, until a state is loaded.
    pub(crate) broken: bool,
}

impl Machine {
    /// A console with a memory module of `module_mib` mebibytes, 0 for none.
    /// The caller has identified the ROM image; only its size is checked
    /// here.
    ///
    /// # Errors
    /// Refuses a model or a module whose memory is not known, and an image
    /// of another size.
    pub fn new(model: Model, module_mib: usize, rom: Box<[u8]>) -> Result<Self, BuildError> {
        let unknown = BuildError::Memory { model, module_mib };
        let banks = model.banks(module_mib).ok_or(unknown)?;
        let params = Parameters::new(model, banks, &rom);
        let mut memory = Memory::new(MEMORY_IDS, banks, rom).map_err(|error| match error {
            MemoryError::RomSize => BuildError::RomSize,
            MemoryError::RamSize => unknown,
        })?;
        power_on(memory.ram_mut());
        power_on(memory.frame_buffer_mut());
        Ok(Self {
            params,
            cpu: Cpu::new(PROCESSOR_REVISION),
            board: Board::new(memory),
            clock: 0,
            spent: 0,
            halted: false,
            refused: None,
            broken: false,
        })
    }

    #[must_use]
    pub const fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    #[must_use]
    pub const fn board(&self) -> &Board {
        &self.board
    }

    /// Core clocks since power on.
    #[must_use]
    pub const fn clock(&self) -> u64 {
        self.clock
    }

    /// The present time.
    #[must_use]
    pub const fn now(&self) -> Time {
        Time::pippin(self.clock * PippinTimebase::CORE_CLOCK)
    }

    /// Whether the processor is in the checkstop state (crate note 8).
    #[must_use]
    pub const fn is_halted(&self) -> bool {
        self.halted
    }

    /// What the machine refuses to do next, if its last run ended there.
    #[must_use]
    pub fn refused(&self) -> Option<Refused> {
        self.refused.filter(|refused| refused.clock == self.clock)
    }

    /// Writes a register of the clock generator, as its serial bus does. The
    /// program has no way to it until the Cuda joins the machine. Returns
    /// `false` when there is no register with this number.
    pub fn program_clock(&mut self, register: u8, value: u8) -> bool {
        let now = self.now().edge;
        self.board.run_raster(now);
        let before = self.board.generator.clock();
        let known = self.board.generator.write(register, value);
        let after = self.board.generator.clock();
        if before != after {
            self.board.beam.retime(now, before, after);
        }
        known
    }

    /// Presses the reset button (crate note 9).
    pub fn reset(&mut self) {
        self.board.run_raster(self.now().edge);
        self.cpu.reset();
        self.board.reset();
        self.spent = 0;
        self.halted = false;
        self.refused = None;
        self.broken = false;
    }

    /// Runs one part of a step (crate note 1).
    ///
    /// # Errors
    /// [`Stop`]. After a refusal the machine stands inside the part and
    /// gives the same error until a state is loaded.
    pub fn advance(&mut self) -> Result<(), Stop> {
        if self.broken
            && let Some(refused) = self.refused
        {
            return Err(Stop::Refused(refused));
        }
        if self.now().edge >= PippinTimebase::HORIZON {
            return Err(Stop::Horizon);
        }
        let pc = self.cpu.reg.pc;
        let clocks = self.part().map_err(|refusal| {
            let refused = Refused {
                refusal,
                pc,
                clock: self.clock,
            };
            self.refused = Some(refused);
            self.broken = true;
            Stop::Refused(refused)
        })?;
        let before = self.clock;
        self.clock += u64::from(clocks);
        if !self.halted {
            self.cpu
                .advance_timebase(self.clock / TIME_BASE - before / TIME_BASE);
        }
        Ok(())
    }

    /// One round of the order in crate note 1. Returns its clocks.
    fn part(&mut self) -> Result<u32, Refusal> {
        self.board.run_raster(self.now().edge);
        let cpu = &mut self.cpu;
        self.board
            .serve_channels(|address, bytes| cpu.snoop_write(address, bytes));
        if let Some(refusal) = self.board.refusal.take() {
            return Err(refusal);
        }
        if self.halted {
            return Ok(HALTED);
        }

        self.cpu.lines.external = self.board.interrupts.output();
        let mut word = Word(self.cpu.open_word().unwrap_or_default());
        let step = self.cpu.step_observed(&mut self.board, &mut word);
        for (address, bytes) in self.board.stored.iter_mut().filter_map(Option::take) {
            self.cpu.snoop_write(address, bytes);
        }
        if let Some(refusal) = self.board.refusal.take() {
            return Err(refusal);
        }
        let clocks = match step {
            Step::Continues(_) => {
                self.spent += 1;
                return Ok(1);
            }
            Step::Executed(op) => self.rest(op, word.0),
            Step::Traced(op) => self.rest(op, word.0) + EXCEPTION,
            Step::Exception(_) => EXCEPTION,
            Step::Unimplemented(_) => return Err(Refusal::Instruction(word.0)),
            Step::Checkstop => {
                self.halted = true;
                HALTED
            }
        };
        self.spent = 0;
        Ok(clocks)
    }

    /// Clocks that `op` takes after those already spent on it, at least one.
    fn rest(&self, op: Op, word: u32) -> u32 {
        let total = cost(op, Insn(word)).map_or(1, |cost| {
            let words = if cost.per_word { self.spent } else { 0 };
            u32::from(cost.latency) + words
        });
        total.saturating_sub(self.spent).max(1)
    }

    /// Runs until at least `clocks` core clocks have passed.
    ///
    /// # Errors
    /// [`Stop`].
    pub fn run(&mut self, clocks: u64) -> Result<(), Stop> {
        let end = self.clock.saturating_add(clocks);
        while self.clock < end {
            self.advance()?;
        }
        Ok(())
    }
}
