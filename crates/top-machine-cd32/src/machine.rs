// SPDX-License-Identifier: MPL-2.0
//! The machine: the chips, the memories, and what the host does to them.

use alloc::boxed::Box;
use core::fmt;

use top_aga::alice::Alice;
use top_aga::lisa::chip::Lisa;
use top_akiko::eeprom::{Eeprom, WRITE_TIME_MS};
use top_akiko::{ChunkyToPlanar, EEPROM_BYTES, I2cLines};
use top_bus::DevicePath;
use top_cd32::firmware::ROM_BYTES;
use top_cd32::port::{self, CiaPort, Device, Held, Port};
use top_cd32::{CHIP_RAM_BYTES, Standard};
use top_cia8520::CiaState;
use top_m68020::cpu::Cpu;
use top_paula::PaulaState;
use top_state::{MemBlock, MemClass, MemId, StateError, pod_struct};
use top_time::{Cd32Standard, Cd32Timebase};

use crate::slot;
use crate::state::{self, Parameters};
use crate::video::Capture;

/// Index of CIA-A in [`Machine::cias`].
pub(crate) const CIA_A: usize = 0;
/// Index of CIA-B in [`Machine::cias`].
pub(crate) const CIA_B: usize = 1;

/// Colour clocks in an E clock.
pub(crate) const E_CLOCK: u8 = 5;

/// Lines between two vertical counts of Akiko (crate note 7).
pub(crate) const COUNT_LINES: u16 = 313;

/// What a console needs to start: the two ROMs, which the caller has
/// identified ([`crate::firmware`]).
#[derive(Clone, Debug)]
pub struct Launch {
    pub standard: Standard,
    pub kickstart: Box<[u8]>,
    pub extended: Box<[u8]>,
}

/// Why a console does not start.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LaunchError {
    /// A ROM has another length than [`ROM_BYTES`]. Holds its length.
    RomSize(usize),
    /// The kernel does not take the layout of the state.
    State(StateError),
}

impl fmt::Display for LaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RomSize(length) => {
                write!(f, "a ROM has {length} bytes instead of {ROM_BYTES}")
            }
            Self::State(error) => write!(f, "state layout: {error:?}"),
        }
    }
}

impl core::error::Error for LaunchError {}

/// The path names no controller port, or there is no such device in it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PathError;

/// The transfer that waits for an interface adapter.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct AdapterAccess {
    /// Steps to the one that begins with the end of the transfer, that one
    /// included. 0 for no transfer.
    pub left: u8,
    /// The word read from the register.
    pub data: u16,
}

pod_struct!(AdapterAccess {
    1 => left: u8 => 0..12,
    2 => data: u16,
});

impl AdapterAccess {
    /// The state after reset.
    pub(crate) const RESET: Self = Self { left: 0, data: 0 };
}

impl Default for AdapterAccess {
    fn default() -> Self {
        Self::RESET
    }
}

/// The board without its chips.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Board {
    /// The tick of the next step.
    pub next: u64,
    /// Colour clocks from the last edge of the E clock to the next step.
    pub e_phase: u8,
    /// The Kickstart ROM answers at address 0.
    pub overlay: bool,
    /// Levels of the two fire pins, in the bits of CIA-A port A.
    pub fire: u8,
    /// Bits read from the identification port.
    pub identification: u8,
    pub adapter: AdapterAccess,
}

pod_struct!(Board {
    1 => next: u64,
    2 => e_phase: u8 => 0..5,
    3 => overlay: bool,
    4 => fire: u8,
    5 => identification: u8 => 0..9,
    6 => adapter: AdapterAccess,
});

/// The parts of Akiko that are there.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Akiko {
    pub converter: ChunkyToPlanar,
    pub lines: I2cLines,
    /// Lines since the last vertical count.
    pub count: u16,
}

pod_struct!(Akiko {
    1 => converter: ChunkyToPlanar,
    2 => lines: I2cLines,
    3 => count: u16 => 0..313,
});

impl Akiko {
    const fn reset() -> Self {
        Self {
            converter: ChunkyToPlanar::new(),
            lines: I2cLines::released(),
            count: 0,
        }
    }
}

/// The save chip, without its contents.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SaveChip {
    pub chip: Eeprom,
    /// Steps left of the write inside the chip.
    pub left: u32,
}

pod_struct!(SaveChip {
    1 => chip: Eeprom,
    2 => left: u32,
});

/// The assembled console.
pub struct Machine {
    pub(crate) params: Parameters,
    pub(crate) board: Board,
    pub(crate) cpu: Cpu,
    pub(crate) alice: Alice,
    pub(crate) lisa: Lisa,
    pub(crate) paula: PaulaState,
    pub(crate) cias: [CiaState; 2],
    pub(crate) akiko: Akiko,
    pub(crate) save_chip: SaveChip,
    pub(crate) ports: [Port; 2],
    pub(crate) held: [Held; 2],
    pub(crate) ram: MemBlock,
    pub(crate) save: MemBlock,
    pub(crate) kickstart: Box<[u8]>,
    pub(crate) extended: Box<[u8]>,
}

impl Machine {
    /// Switches a console on, with nothing in the controller ports.
    ///
    /// # Errors
    /// Refuses a ROM of another size.
    pub fn new(launch: Launch) -> Result<Self, LaunchError> {
        let Launch {
            standard,
            kickstart,
            extended,
        } = launch;
        for rom in [&kickstart, &extended] {
            if rom.len() != ROM_BYTES {
                return Err(LaunchError::RomSize(rom.len()));
            }
        }
        let id = |path| MemId { path, key: 1 };
        let mut ram = MemBlock::new(id(state::BOARD), MemClass::Volatile, CHIP_RAM_BYTES);
        state::fill(&mut ram);
        let mut save = MemBlock::new(id(state::SAVE), MemClass::Durable, EEPROM_BYTES);
        // An erased chip.
        let filled = save.fill(0, EEPROM_BYTES, 0xFF);
        debug_assert!(filled, "the range is the whole block");
        let mut machine = Self {
            params: Parameters::new(standard, &kickstart, &extended),
            board: Board {
                next: 0,
                e_phase: 0,
                overlay: true,
                fire: 0,
                identification: 0,
                adapter: AdapterAccess::default(),
            },
            cpu: reset_processor(Cpu::new(0)),
            alice: Alice::new(standard),
            lisa: Lisa::new(),
            paula: PaulaState::reset(),
            cias: [CiaState::reset(); 2],
            akiko: Akiko::reset(),
            save_chip: SaveChip {
                chip: Eeprom::new(),
                left: 0,
            },
            ports: [Port::default(); 2],
            held: [Held::NOTHING; 2],
            ram,
            save,
            kickstart,
            extended,
        };
        machine.connect();
        Ok(machine)
    }

    /// The reset button (crate note 9).
    pub(crate) fn reset(&mut self) {
        self.board = Board {
            overlay: true,
            identification: 0,
            adapter: AdapterAccess::default(),
            ..self.board
        };
        self.cpu = reset_processor(self.cpu);
        self.alice = Alice::new(self.params.standard());
        self.lisa = Lisa::new();
        self.paula = PaulaState::reset();
        self.cias = [CiaState::reset(); 2];
        self.akiko = Akiko::reset();
        self.save_lines();
        self.connect();
    }

    #[must_use]
    pub const fn cpu(&self) -> &Cpu {
        &self.cpu
    }

    #[must_use]
    pub const fn alice(&self) -> &Alice {
        &self.alice
    }

    #[must_use]
    pub const fn lisa(&self) -> &Lisa {
        &self.lisa
    }

    #[must_use]
    pub const fn paula(&self) -> &PaulaState {
        &self.paula
    }

    /// The contents of Chip RAM.
    #[must_use]
    pub fn chip_ram(&self) -> &[u8] {
        self.ram.bytes()
    }

    /// The contents of the save memory.
    #[must_use]
    pub fn save_bytes(&self) -> &[u8] {
        self.save.bytes()
    }

    /// Replaces the contents of the save memory. Returns `false` and changes
    /// nothing if the length is another one.
    #[must_use]
    pub(crate) fn set_save_bytes(&mut self, bytes: &[u8]) -> bool {
        bytes.len() == EEPROM_BYTES && self.save.write(0, bytes)
    }

    /// The level that Paula gives the processor, 0 to 6.
    #[must_use]
    pub const fn interrupt_level(&self) -> u8 {
        self.paula.interrupt_level()
    }

    /// The device in a controller port, `DevicePath::port(0)` or `port(1)`.
    #[must_use]
    pub fn device(&self, path: DevicePath) -> Option<Device> {
        self.ports[port_index(path).ok()?].device()
    }

    /// Plugs a device into a controller port, or takes out what is there.
    pub(crate) fn plug(
        &mut self,
        path: DevicePath,
        device: Option<Device>,
    ) -> Result<(), PathError> {
        let index = port_index(path)?;
        self.ports[index].plug(device);
        self.held[index] = Held::NOTHING;
        self.connect();
        Ok(())
    }

    /// Sets what the player holds on the device in a port.
    pub(crate) fn set_held(&mut self, path: DevicePath, held: Held) -> Result<(), PathError> {
        let index = port_index(path)?;
        if self.ports[index].device().is_none() {
            return Err(PathError);
        }
        self.held[index] = held;
        self.connect();
        Ok(())
    }

    /// Moves the mouse in a port, right and down positive.
    pub(crate) fn move_mouse(
        &mut self,
        path: DevicePath,
        movement: [i16; 2],
    ) -> Result<(), PathError> {
        let index = port_index(path)?;
        if self.ports[index].device() != Some(Device::Mouse) {
            return Err(PathError);
        }
        self.ports[index].move_mouse(movement);
        Ok(())
    }

    /// Brings the pins of the controller ports to their levels.
    pub(crate) fn connect(&mut self) {
        let cia = &self.cias[CIA_A];
        self.board.fire = port::connect(
            &mut self.ports,
            self.held,
            CiaPort {
                data: cia.port[0],
                direction: cia.direction[0],
            },
            &mut self.lisa.joy,
            &mut self.paula.pot,
        );
    }

    /// Gives the save chip the levels that Akiko leaves on its lines.
    pub(crate) fn save_lines(&mut self) {
        let Some(memory) = self.save.bytes().first_chunk::<EEPROM_BYTES>() else {
            unreachable!("the block has this length");
        };
        let lines = self.akiko.lines;
        let SaveChip { chip, left } = &mut self.save_chip;
        chip.lines(lines.clock_level(), lines.data_level(false), memory);
        if chip.writing() && *left == 0 {
            *left = write_steps(self.params.time());
        }
    }

    pub(crate) const fn time(&self) -> Cd32Timebase {
        self.params.time()
    }

    /// Runs the steps before `target` (crate note 1). `each` is called after
    /// each of them with its tick.
    pub(crate) fn run(
        &mut self,
        target: u64,
        mut output: Option<&mut Capture<'_>>,
        mut each: impl FnMut(u64),
    ) {
        while self.board.next < target {
            let now = self.board.next;
            slot::step_with_output(self, output.as_deref_mut());
            each(now);
        }
    }
}

/// The processor before the two vector reads of a reset.
fn reset_processor(mut cpu: Cpu) -> Cpu {
    cpu.begin_reset();
    cpu
}

/// Steps in a write inside the save chip, the last one begun included.
pub(crate) fn write_steps(time: Cd32Timebase) -> u32 {
    let ticks = Cd32Timebase::TICKS_PER_SECOND / 1000 * u64::from(WRITE_TIME_MS);
    let steps = ticks.div_ceil(time.colour_clock());
    u32::try_from(steps).unwrap_or(u32::MAX)
}

fn port_index(path: DevicePath) -> Result<usize, PathError> {
    match usize::try_from(path.port) {
        Ok(index @ 0..2) if path.sockets == [0; 3] => Ok(index),
        _ => Err(PathError),
    }
}

/// The timebase of a console.
pub(crate) const fn timebase(standard: Standard) -> Cd32Timebase {
    Cd32Timebase::new(match standard {
        Standard::Pal => Cd32Standard::Pal,
        Standard::Ntsc => Cd32Standard::Ntsc,
    })
}
