// SPDX-License-Identifier: MPL-2.0
//! The core, its peripherals and the memories on one bus (crate header,
//! memory map and quirks 2, 8 and 9).

use alloc::{boxed::Box, vec};

use top_sm85::{Access, Bus, Layout, Sm85, Standby, Step};
use top_sm8521::{
    dma::{DmaBus, Space},
    file::{FILE_LEN, MAX_ADVANCE, MAX_TICKS, PORT_DATA, RegisterFile},
    interrupt::Source,
    watchdog::Expiry,
};

use crate::{
    cartridge::Cartridge,
    input::{Inputs, sense},
    map::{EXTERNAL_ROM_LEN, INTERNAL_ROM_LEN, Region, VIDEO_RAM_LEN, VIDEO_RAM_START, region},
    profile::Model,
};

/// Bytes of internal RAM from address zero \[11]. The first 80h are the
/// cells behind the register file, which only the register window reaches.
pub const INTERNAL_RAM_LEN: usize = 0x400;
/// Bytes of extended RAM \[11].
pub const EXTENDED_RAM_LEN: usize = 0x2000;
/// What nothing drives reads as. The reference gives zero \[11].
const OPEN: u8 = 0;
/// System-clock cycles charged for a byte that is no instruction, as the
/// reference does \[11].
const TRAP_CYCLES: u32 = 2;

fn zeroed<const N: usize>() -> Box<[u8; N]> {
    let Ok(array) = vec![0; N].into_boxed_slice().try_into() else {
        unreachable!("the slice was made with N bytes")
    };
    array
}

/// Everything the core reaches through its bus.
#[derive(Clone, Debug)]
pub struct Memory {
    pub registers: RegisterFile,
    pub ram: Box<[u8; INTERNAL_RAM_LEN]>,
    pub video: Box<[u8; VIDEO_RAM_LEN]>,
    pub extended: Box<[u8; EXTENDED_RAM_LEN]>,
    /// What the host holds now.
    pub inputs: Inputs,
    model: Model,
    internal_rom: Box<[u8; INTERNAL_ROM_LEN]>,
    system_rom: Box<[u8]>,
    slots: [Option<Cartridge>; 2],
}

impl Memory {
    /// The cartridge that port P3 selects, if a slot is selected and
    /// holds one.
    #[must_use]
    pub fn selected_cartridge(&self) -> Option<&Cartridge> {
        let slot = match self.registers.port_level(3) >> 6 {
            1 => 0,
            2 => 1,
            _ => return None,
        };
        self.slots[slot].as_ref()
    }

    /// A byte of the external bus: the system ROM below 256 KiB, the
    /// selected cartridge above. An empty slot reads `FFh` (`inferred`).
    #[must_use]
    pub fn external(&self, address: usize) -> u8 {
        if address < EXTERNAL_ROM_LEN {
            self.system_rom[address]
        } else {
            self.selected_cartridge()
                .map_or(0xff, |cartridge| cartridge.read(address))
        }
    }

    /// The registers as the core reads them: the ten sense lines drive
    /// the pins of P0 and the two low pins of P1. A select line that is
    /// not an output selects nothing.
    fn register(&mut self, address: u16) -> u8 {
        let index = usize::from(address);
        if index != PORT_DATA && index != PORT_DATA + 1 {
            return self.registers.read(address);
        }
        let [low_select, high_select] = [1, 2].map(|port| self.registers.port_level(port));
        let select = u16::from_be_bytes([high_select, low_select]);
        let [high, low] = sense(select, self.inputs).to_be_bytes();
        if index == PORT_DATA {
            self.registers.read_port(0, low)
        } else {
            self.registers.read_port(1, 0xfc | high)
        }
    }
}

impl Bus for Memory {
    fn read(&mut self, address: u16, access: Access) -> u8 {
        let index = usize::from(address);
        match region(address) {
            Region::Internal if index < FILE_LEN && access != Access::Register => {
                self.register(address)
            }
            Region::Internal if index < INTERNAL_RAM_LEN => self.ram[index],
            // The core cannot read video RAM; one title depends on it [11].
            Region::Internal | Region::VideoRam => OPEN,
            Region::InternalRom | Region::Window(_) => self
                .registers
                .mmu
                .external_address(address)
                .map_or(self.internal_rom[index % INTERNAL_ROM_LEN], |external| {
                    self.external(external)
                }),
            Region::Extended => self.extended[index % EXTENDED_RAM_LEN],
        }
    }

    fn write(&mut self, address: u16, value: u8, access: Access) {
        let index = usize::from(address);
        match region(address) {
            Region::Internal if index < FILE_LEN && access != Access::Register => {
                self.registers.write(address, value);
            }
            Region::Internal if index < INTERNAL_RAM_LEN => self.ram[index] = value,
            Region::Internal | Region::InternalRom | Region::Window(_) => {}
            Region::VideoRam => self.video[usize::from(address - VIDEO_RAM_START)] = value,
            Region::Extended => self.extended[index % EXTENDED_RAM_LEN] = value,
        }
    }
}

/// The offsets come from a unit that keeps them inside each space.
impl DmaBus for Memory {
    fn read(&mut self, space: Space, offset: u32) -> u8 {
        let offset = offset as usize;
        match space {
            Space::VideoRam => self.video[offset % VIDEO_RAM_LEN],
            Space::ExtendedRam => self.extended[offset % EXTENDED_RAM_LEN],
            Space::External => self.external(offset),
        }
    }

    fn write(&mut self, space: Space, offset: u32, value: u8) {
        let offset = offset as usize;
        match space {
            Space::VideoRam => self.video[offset % VIDEO_RAM_LEN] = value,
            Space::ExtendedRam => self.extended[offset % EXTENDED_RAM_LEN] = value,
            Space::External => {}
        }
    }
}

/// The core stopped on an instruction that no source explains (U-4422).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Unsupported {
    pub address: u16,
    pub opcode: u8,
}

/// How long one step took.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct Elapsed {
    /// Main-oscillator periods.
    pub periods: u32,
    /// Whether the main oscillator ran, which drives the LCD controller
    /// and the sound generator.
    pub main: bool,
}

/// Why the firmware images are refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum FirmwareError {
    /// The length of the internal ROM.
    Internal(usize),
    /// The length of the system ROM.
    External(usize),
}

/// The console without its picture and sound output.
#[derive(Clone, Debug)]
pub struct Board {
    pub cpu: Sm85,
    pub memory: Memory,
}

impl Board {
    /// A console after power-on, with empty slots.
    ///
    /// The images are matched by length only; the host checks digests
    /// ([`crate::profile::FIRMWARE`]).
    ///
    /// # Errors
    /// Refuses an image of the wrong length.
    pub fn new(
        model: Model,
        internal_rom: Box<[u8]>,
        system_rom: Box<[u8]>,
    ) -> Result<Self, FirmwareError> {
        let internal_rom = internal_rom
            .try_into()
            .map_err(|rom: Box<[u8]>| FirmwareError::Internal(rom.len()))?;
        if system_rom.len() != EXTERNAL_ROM_LEN {
            return Err(FirmwareError::External(system_rom.len()));
        }
        Ok(Self {
            cpu: Sm85::new(Layout::SM8500_SERIES),
            memory: Memory {
                registers: RegisterFile::default(),
                ram: zeroed(),
                video: zeroed(),
                extended: zeroed(),
                inputs: Inputs::default(),
                model,
                internal_rom,
                system_rom,
                slots: [None, None],
            },
        })
    }

    /// Put a cartridge in a slot, or empty it. Returns false when the
    /// model has no such slot.
    pub fn set_cartridge(&mut self, slot: u8, cartridge: Option<Cartridge>) -> bool {
        if slot >= self.memory.model.slots() {
            return false;
        }
        self.memory.slots[usize::from(slot)] = cartridge;
        true
    }

    /// The reset button: the core and the peripherals. Memory keeps its
    /// content.
    pub fn reset(&mut self) {
        self.cpu.reset();
        self.memory.registers = RegisterFile::default();
    }

    /// Accept a request, then run one instruction, one block copy, or a
    /// stretch of standby, and return the time it took.
    ///
    /// Time is in main-oscillator periods. `budget` bounds a stretch of
    /// standby or of warm-up. A request ends it early, so waiting costs one
    /// call for each request. A stretch of HALT is at least one system-clock
    /// cycle long.
    ///
    /// # Errors
    /// Stops on an instruction that is not established.
    pub fn step(&mut self, budget: u32) -> Result<Elapsed, Unsupported> {
        match self.memory.registers.watchdog.take_expiry() {
            Some(Expiry::Reset) => self.reset(),
            Some(Expiry::Interrupt) => {
                self.leave_standby();
                self.cpu
                    .interrupt(&mut self.memory, Source::Watchdog.vector());
            }
            None => {}
        }
        if self.memory.registers.interrupts.pending() {
            self.leave_standby();
        }
        let memory = &mut self.memory;
        if memory.registers.clock.warm_up != 0 {
            let ticks = budget.clamp(1, memory.registers.clock.warm_up);
            memory.registers.clock.warm_up -= ticks;
            memory.registers.run(ticks, true);
            return Ok(Elapsed {
                periods: ticks,
                main: true,
            });
        }
        let main = memory.registers.clock.main_runs();
        let elapsed = |periods| Ok(Elapsed { periods, main });
        let registers = self.cpu.registers();
        if let Some(source) = memory
            .registers
            .interrupts
            .accepted(registers.ps0, registers.ps1)
        {
            memory.registers.interrupts.acknowledge(source);
            self.cpu.interrupt(memory, source.vector());
        }
        match self.cpu.step(memory) {
            Step::Done { cycles, .. } => {
                let ticks = memory.registers.advance(u32::from(cycles));
                if self.cpu.standby() == Standby::Stopped && memory.registers.clock.stop() {
                    // STOP changed the clock instead of stopping.
                    self.cpu.wake();
                }
                elapsed(ticks)
            }
            Step::Illegal { .. } => {
                self.cpu
                    .interrupt(memory, Source::IllegalInstruction.vector());
                elapsed(memory.registers.advance(TRAP_CYCLES))
            }
            Step::Unsupported { opcode } => Err(Unsupported {
                address: self.cpu.registers().pc,
                opcode,
            }),
            Step::Standby(Standby::Stopped) => {
                let limit = budget.clamp(1, MAX_TICKS);
                let ticks = memory
                    .registers
                    .until_request(false)
                    .map_or(limit, |request| request.min(limit));
                memory.registers.run(ticks, false);
                Ok(Elapsed {
                    periods: ticks,
                    main: false,
                })
            }
            Step::Standby(_) => {
                if memory.copy_block() {
                    return elapsed(0);
                }
                let clock = memory.registers.clock;
                let limit = (budget / clock.ticks()).clamp(1, MAX_ADVANCE);
                let cycles = memory
                    .registers
                    .until_request(clock.main_runs())
                    .map_or(limit, |request| request.div_ceil(clock.ticks()).min(limit));
                elapsed(memory.registers.advance(cycles))
            }
        }
    }

    /// Resume the core. After STOP the main oscillator warms up first.
    fn leave_standby(&mut self) {
        match self.cpu.standby() {
            Standby::Running => return,
            Standby::Stopped => self.memory.registers.clock.begin_warm_up(),
            Standby::Halted => {}
        }
        self.cpu.wake();
    }
}

impl Memory {
    /// Run a block copy that was started, and request its interrupt.
    fn copy_block(&mut self) -> bool {
        let mut dma = self.registers.dma;
        let line = self.registers.lcd.line_len();
        let ran = dma.run(self, line).is_some();
        if ran {
            self.registers.dma = dma;
            self.registers.interrupts.raise(Source::Dma);
        }
        ran
    }
}
