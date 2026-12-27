// SPDX-License-Identifier: MPL-2.0
//! The machine: the processor, the board and their clock.

use alloc::boxed::Box;
use core::fmt;

use top_cuda::{Kept, Power};
use top_disc::{DiscSet, Lid, MediaFault};
use top_pippin::{
    memory::{Memory, MemoryError, MemoryIds},
    model::Model,
};
use top_ppc::{Cpu, Exception, Insn, Observer, Op, Registers, Step, cost};
use top_state::MemId;
use top_time::{PippinTimebase, Time, civil::CivilTime};

use crate::{
    PROCESSOR_REVISION,
    board::{Board, ProcessorBus},
    disc::Disc,
    observe::{BusEvent, Part, ignore},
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

/// Everything a console starts with.
pub struct Launch<'a> {
    pub model: Model,
    /// Mebibytes of the memory module, 0 for none.
    pub module_mib: usize,
    pub rom: Box<[u8]>,
    /// The discs of the title.
    pub discs: DiscSet,
    /// Tray at power-on. By default it is closed with the first disc,
    /// if any. A power cycle keeps the physical tray as it was.
    pub tray: Option<Lid>,
    /// What the battery kept. A new console has an empty parameter memory.
    pub kept: Option<&'a Kept>,
    /// What the flash storage holds, 128 KiB in the order of the chip. A new
    /// console has an erased one (crate note 30).
    pub flash: Option<&'a [u8]>,
    /// Date and time at tick zero, for a clock that does not go on from
    /// `kept` (ADR-0069 §3).
    pub now: CivilTime,
    /// Seconds that the clock of `kept` ran since it was saved. With `None`
    /// it takes `now` instead. Means nothing without `kept`.
    pub away: Option<u64>,
}

impl Launch<'_> {
    /// A new console with its stock memory expansion (`0` MiB on `Atmark`
    /// and `@WORLD`; `2` MiB on `Kmp2000`, giving 8 MiB combined).
    #[must_use]
    pub fn new(model: Model, rom: Box<[u8]>, now: CivilTime) -> Self {
        Self {
            model,
            module_mib: model.default_expansion_mib(),
            rom,
            discs: DiscSet::default(),
            tray: None,
            kept: None,
            flash: None,
            now,
            away: None,
        }
    }
}

/// Why a machine was not built.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildError {
    /// The memory of this model is not known (U-5022), or no memory module
    /// has this many mebibytes.
    Memory { model: Model, module_mib: usize },
    /// The ROM image does not have 4 MiB.
    RomSize,
    /// The image of the flash storage does not have 128 KiB.
    FlashSize,
    /// A disc of the set has no tracks.
    EmptyDisc,
    /// The tray names a disc outside this set.
    InvalidTray,
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Memory { model, module_mib } => write!(
                f,
                "the memory of the {model:?} with a module of {module_mib} MiB is not known"
            ),
            Self::RomSize => f.write_str("the ROM image does not have 4 MiB"),
            Self::FlashSize => f.write_str("the image of the flash storage does not have 128 KiB"),
            Self::InvalidTray => f.write_str("the disc on the tray is not in this set"),
            Self::EmptyDisc => f.write_str("a disc of the set has no tracks"),
        }
    }
}

impl core::error::Error for BuildError {}

/// Why a machine did not go on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Stop {
    /// Something that is not modelled (crate note 6).
    Refused(Refused),
    /// The host could not read the disc. The processor did not go on, but the
    /// devices may have. The machine gives this error until a state is loaded.
    Disc(MediaFault),
    /// Emulated time has reached its end (ADR-0058 §2). The machine did not
    /// change.
    Horizon,
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(refused) => refused.fmt(f),
            Self::Disc(fault) => write!(f, "the disc cannot be read: {}", fault.reason),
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
    /// The processor stands still (crate notes 8 and 22).
    pub(crate) halted: bool,
    /// The last refusal. It is a report and not a part of the state.
    pub(crate) refused: Option<Refused>,
    /// The machine stands inside a refused part, until a state is loaded.
    pub(crate) broken: bool,
}

impl Machine {
    /// A console at tick zero. The caller has identified the ROM image; only
    /// its size is checked here.
    ///
    /// # Errors
    /// Refuses a model or a module whose memory is not known, and an image
    /// of another size.
    pub fn new(launch: Launch<'_>) -> Result<Self, BuildError> {
        let Launch {
            model,
            module_mib,
            rom,
            discs,
            tray,
            kept,
            flash,
            now,
            away,
        } = launch;
        if discs.discs().iter().any(|disc| disc.tracks().is_empty()) {
            return Err(BuildError::EmptyDisc);
        }
        let unknown = BuildError::Memory { model, module_mib };
        let banks = model.banks(module_mib).ok_or(unknown)?;
        let params = Parameters::new(model, banks, &rom, discs.discs());
        let mut memory = Memory::new(MEMORY_IDS, banks, rom).map_err(|error| match error {
            MemoryError::RomSize => BuildError::RomSize,
            MemoryError::RamSize => unknown,
        })?;
        power_on(memory.ram_mut());
        power_on(memory.frame_buffer_mut());
        let disc = Disc::new(discs, tray).ok_or(BuildError::InvalidTray)?;
        let mut board = Board::new(memory, disc);
        if flash.is_some_and(|image| !board.flash.set_image(image)) {
            return Err(BuildError::FlashSize);
        }
        let cuda = &mut board.desktop.cuda;
        if let Some(kept) = kept {
            cuda.restore(kept);
        }
        match (kept, away) {
            (Some(_), Some(away)) => cuda.advance(away),
            _ => cuda.set_date(now),
        }
        Ok(Self {
            params,
            cpu: Cpu::new(PROCESSOR_REVISION),
            board,
            clock: 0,
            spent: 0,
            halted: false,
            refused: None,
            broken: false,
        })
    }

    #[must_use]
    pub const fn model(&self) -> Model {
        self.params.model()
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

    /// Whether the processor stands still: in the checkstop state (crate note
    /// 8), or because the console is off (crate note 22).
    #[must_use]
    pub const fn is_halted(&self) -> bool {
        self.halted
    }

    /// What the machine refuses to do next, if its last run ended there.
    #[must_use]
    pub fn refused(&self) -> Option<Refused> {
        self.refused.filter(|refused| refused.clock == self.clock)
    }

    /// Presses the reset button (crate note 9), which also starts a console
    /// that is off.
    pub fn reset(&mut self) {
        self.board.settle(self.now().edge);
        self.cpu.reset();
        self.board.reset();
        self.spent = 0;
        self.halted = false;
        self.refused = None;
        self.broken = false;
    }

    /// Brings every device to tick `now`, at a cut.
    ///
    /// # Errors
    /// The host could not read the disc. The machine then gives this error
    /// until a state is loaded.
    pub(crate) fn settle(&mut self, now: u64) -> Result<(), MediaFault> {
        self.board.settle(now);
        self.board.fault.clone().map_or(Ok(()), Err)
    }

    /// Runs one part of a step (crate note 1).
    ///
    /// # Errors
    /// [`Stop`]. After a disc error or a refusal the machine stands inside the part and
    /// gives the same error until a state is loaded.
    pub fn advance(&mut self) -> Result<(), Stop> {
        self.advance_with(&mut ignore)
    }

    /// The caller retains events only for the prefix that commits.
    pub(crate) fn advance_with(&mut self, record: &mut impl FnMut(BusEvent)) -> Result<(), Stop> {
        if let Some(fault) = &self.board.fault {
            return Err(Stop::Disc(fault.clone()));
        }
        if self.broken
            && let Some(refused) = self.refused
        {
            return Err(Stop::Refused(refused));
        }
        if self.now().edge >= PippinTimebase::HORIZON {
            return Err(Stop::Horizon);
        }
        let pc = self.cpu.reg.pc;
        let clocks = self.part(record);
        if let Some(fault) = &self.board.fault {
            return Err(Stop::Disc(fault.clone()));
        }
        let clocks = clocks.map_err(|refusal| {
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
    fn part(&mut self, record: &mut impl FnMut(BusEvent)) -> Result<u32, Refusal> {
        let now = self.now().edge;
        self.board.run_devices(now);
        if self.board.fault.is_some() {
            // [`Self::advance`] reports it.
            return Ok(0);
        }
        self.board.sound.run(now);
        if let Some(power) = self.board.desktop.cuda.take_power() {
            // Crate note 22.
            self.reset();
            if power == Power::Off {
                self.halted = true;
                self.board.desktop.off = true;
            }
        }
        let mut trace = Part {
            at: self.now(),
            pc: self.cpu.reg.pc,
            record,
        };
        let cpu = &mut self.cpu;
        self.board
            .serve_channels(&mut trace, |address, bytes| cpu.snoop_write(address, bytes));
        if let Some(refusal) = self.board.refusal.take() {
            return Err(refusal);
        }
        if self.halted {
            return Ok(HALTED);
        }

        self.cpu.lines.external = self.board.interrupts.output();
        let mut word = Word(self.cpu.open_word().unwrap_or_default());
        let mut bus = ProcessorBus {
            board: &mut self.board,
            trace: &mut trace,
        };
        let step = self.cpu.step_observed(&mut bus, &mut word);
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
            Step::Traced(op) => {
                self.board
                    .history
                    .exception(trace.at, Exception::Trace, &self.cpu.reg);
                self.rest(op, word.0) + EXCEPTION
            }
            Step::Exception(cause) => {
                self.board.history.exception(trace.at, cause, &self.cpu.reg);
                EXCEPTION
            }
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
