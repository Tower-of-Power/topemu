// SPDX-License-Identifier: MPL-2.0
//! The core, its peripherals and the memories on one bus (crate header,
//! memory map and quirks 2, 8, 9 and 13).

use alloc::boxed::Box;

use top_sm85::{Access, Bus, Layout, Sm85, Standby, Step};
use top_sm8521::{
    dma::{DmaBus, Space},
    file::{FILE_LEN, MAX_ADVANCE, MAX_TICKS, PORT_DATA, RegisterFile},
    interrupt::Source,
    watchdog::Expiry,
};
use top_state::{MemBlock, MemClass, MemId};

use crate::{
    cartridge::Cartridge,
    input::Inputs,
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

/// The path of the memories in a saved state (ADR-0052 §3).
const PATH: [u8; 4] = [0; 4];

const fn id(key: u8) -> MemId {
    MemId { path: PATH, key }
}

/// Write a byte that the address decoder keeps inside the block.
fn store(block: &mut MemBlock, index: usize, value: u8) {
    let written = block.set(index, value);
    debug_assert!(written);
}

/// Everything the core reaches through its bus.
pub struct Memory {
    pub registers: RegisterFile,
    pub ram: MemBlock,
    pub video: MemBlock,
    pub extended: MemBlock,
    /// What the host holds now.
    pub inputs: Inputs,
    model: Model,
    internal_rom: Box<[u8; INTERNAL_ROM_LEN]>,
    system_rom: Box<[u8]>,
    slots: [Option<Cartridge>; 2],
}

impl Memory {
    /// Visit the three memories in saved order.
    pub fn blocks(&self, f: &mut impl FnMut(&MemBlock)) {
        f(&self.ram);
        f(&self.video);
        f(&self.extended);
    }

    /// Visit the three memories in saved order, to restore them.
    pub fn blocks_mut(&mut self, f: &mut impl FnMut(&mut MemBlock)) {
        f(&mut self.ram);
        f(&mut self.video);
        f(&mut self.extended);
    }

    /// Console model.
    #[must_use]
    pub const fn model(&self) -> Model {
        self.model
    }

    /// The 4 KiB internal mask ROM.
    #[must_use]
    pub const fn internal_rom(&self) -> &[u8; INTERNAL_ROM_LEN] {
        &self.internal_rom
    }

    /// The 256 KiB external system ROM.
    #[must_use]
    pub fn system_rom(&self) -> &[u8] {
        &self.system_rom
    }

    /// The cartridge fitted in `slot` (0 or 1), if any.
    #[must_use]
    pub fn cartridge(&self, slot: usize) -> Option<&Cartridge> {
        self.slots.get(slot).and_then(Option::as_ref)
    }

    /// The slot index selected by `P3[7:6]`, if valid for this model.
    #[must_use]
    pub fn selected_slot(&self) -> Option<u8> {
        let slot = match self.registers.port_level(3) >> 6 {
            1 => 0,
            2 => 1,
            _ => return None,
        };
        (slot < self.model.slots()).then_some(slot)
    }

    /// The cartridge that port P3 selects, if a slot is selected and
    /// holds one.
    #[must_use]
    pub fn selected_cartridge(&self) -> Option<&Cartridge> {
        self.selected_slot()
            .and_then(|slot| self.slots[usize::from(slot)].as_ref())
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

    /// Read port 0 or 1 with live key and touch sense lines.
    fn read_sensed_port(&self, port: usize) -> u8 {
        let pins = self
            .inputs
            .sense_pins(self.registers.port_level(1), self.registers.port_level(2));
        self.registers.read_port(port, pins[port])
    }

    /// The registers as the core reads them, without side effects (`URTR`
    /// and `URTS` are peeked without clearing status flags).
    #[must_use]
    pub fn peek_register(&self, address: u16) -> u8 {
        let index = usize::from(address);
        if index == PORT_DATA || index == PORT_DATA + 1 {
            return self.read_sensed_port(index - PORT_DATA);
        }
        self.registers.peek(address)
    }

    /// The registers as the core reads them: the ten sense lines drive
    /// the pins of P0 and the two low pins of P1. A select line that is
    /// not an output selects nothing.
    fn register(&mut self, address: u16) -> u8 {
        let index = usize::from(address);
        if index == PORT_DATA || index == PORT_DATA + 1 {
            return self.read_sensed_port(index - PORT_DATA);
        }
        self.registers.read(address)
    }
}

impl Bus for Memory {
    fn read(&mut self, address: u16, access: Access) -> u8 {
        let index = usize::from(address);
        match region(address) {
            Region::Internal if index < FILE_LEN && access != Access::Register => {
                self.register(address)
            }
            Region::Internal if index < INTERNAL_RAM_LEN => {
                if access == Access::Opcode {
                    self.registers.mmu.clear_boot_prefetch();
                }
                self.ram.bytes()[index]
            }
            // The core cannot read video RAM; one title depends on it [11].
            Region::Internal | Region::VideoRam => {
                if access == Access::Opcode {
                    self.registers.mmu.clear_boot_prefetch();
                }
                OPEN
            }
            // The boot-prefetch check sits inside the external-boot branch so
            // reads while internal ROM is active do not touch it.
            Region::InternalRom => match self.registers.mmu.external_address(address) {
                Some(_) if access == Access::Opcode && self.registers.mmu.take_boot_prefetch() => {
                    self.internal_rom[index % INTERNAL_ROM_LEN]
                }
                Some(external) => self.external(external),
                None => self.internal_rom[index % INTERNAL_ROM_LEN],
            },
            Region::Window(_) => {
                if access == Access::Opcode {
                    self.registers.mmu.clear_boot_prefetch();
                }
                match self.registers.mmu.external_address(address) {
                    Some(external) => self.external(external),
                    None => OPEN,
                }
            }
            Region::Extended => {
                if access == Access::Opcode {
                    self.registers.mmu.clear_boot_prefetch();
                }
                self.extended.bytes()[index % EXTENDED_RAM_LEN]
            }
        }
    }

    fn write(&mut self, address: u16, value: u8, access: Access) {
        let index = usize::from(address);
        match region(address) {
            Region::Internal if index < FILE_LEN && access != Access::Register => {
                self.registers.write(address, value);
            }
            Region::Internal if index < INTERNAL_RAM_LEN => store(&mut self.ram, index, value),
            Region::Internal | Region::InternalRom | Region::Window(_) => {}
            Region::VideoRam => store(
                &mut self.video,
                usize::from(address - VIDEO_RAM_START),
                value,
            ),
            Region::Extended => store(&mut self.extended, index % EXTENDED_RAM_LEN, value),
        }
    }
}

/// The offsets come from a unit that keeps them inside each space.
impl DmaBus for Memory {
    fn read(&mut self, space: Space, offset: u32) -> u8 {
        let offset = offset as usize;
        match space {
            Space::VideoRam => self.video.bytes()[offset % VIDEO_RAM_LEN],
            Space::ExtendedRam => self.extended.bytes()[offset % EXTENDED_RAM_LEN],
            Space::External => self.external(offset),
        }
    }

    fn write(&mut self, space: Space, offset: u32, value: u8) {
        let offset = offset as usize;
        match space {
            Space::VideoRam => store(&mut self.video, offset % VIDEO_RAM_LEN, value),
            Space::ExtendedRam => store(&mut self.extended, offset % EXTENDED_RAM_LEN, value),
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

/// Logic levels at the serial connector, seen from the console (quirk 13).
/// High is idle in both directions.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct SerialPins {
    /// What the external device drives on `RxDB`.
    pub rx: bool,
    /// What the console drives on `TxDB`.
    pub tx: bool,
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
                registers: RegisterFile::reset(),
                ram: MemBlock::new(id(1), MemClass::Volatile, INTERNAL_RAM_LEN),
                video: MemBlock::new(id(2), MemClass::Volatile, VIDEO_RAM_LEN),
                // The cell keeps it (quirk 7).
                extended: MemBlock::new(id(3), MemClass::Durable, EXTENDED_RAM_LEN),
                inputs: Inputs::NONE,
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

    /// Read a byte on the 16-bit CPU bus without side effects.
    ///
    /// Addresses `0000h..000Fh` follow the active register window in internal
    /// RAM, `Layout::SM8500_SERIES` answers from the core, `URTR`/`URTS` are
    /// peeked without clearing flags, and video RAM reads as zero as for the
    /// CPU.
    #[must_use]
    pub fn peek(&self, address: u16) -> u8 {
        if let Some(number) = u8::try_from(address).ok().filter(|&number| number < 16) {
            let cell = usize::from(self.cpu.register_address(number));
            return self.memory.ram.bytes()[cell];
        }
        let regs = self.cpu.registers();
        let layout = Layout::SM8500_SERIES;
        if address == layout.ps1 {
            return regs.ps1;
        }
        if address == layout.ps0 {
            return regs.ps0;
        }
        if address == layout.spl {
            return regs.spl;
        }
        if address == layout.sph {
            return regs.sph;
        }
        if address == layout.sys {
            return regs.sys;
        }
        let index = usize::from(address);
        match region(address) {
            Region::Internal if index < FILE_LEN => self.memory.peek_register(address),
            Region::Internal if index < INTERNAL_RAM_LEN => self.memory.ram.bytes()[index],
            Region::Internal | Region::VideoRam => OPEN,
            Region::InternalRom => match self.memory.registers.mmu.external_address(address) {
                Some(external) => self.memory.external(external),
                None => self.memory.internal_rom[index % INTERNAL_ROM_LEN],
            },
            Region::Window(_) => self
                .memory
                .registers
                .mmu
                .external_address(address)
                .map_or(OPEN, |external| self.memory.external(external)),
            Region::Extended => self.memory.extended.bytes()[index % EXTENDED_RAM_LEN],
        }
    }

    /// Read an instruction fetch byte without side effects, matching `Sm85::fetch`
    /// (`Bus::read` directly without register-window or core-register interception)
    /// and honouring the one-byte internal-ROM prefetch overlap when `is_opcode`
    /// is true at the current `PC`.
    #[must_use]
    pub fn peek_fetch(&self, address: u16, is_opcode: bool) -> u8 {
        let index = usize::from(address);
        match region(address) {
            Region::Internal if index < FILE_LEN => self.memory.peek_register(address),
            Region::InternalRom
                if is_opcode
                    && self.memory.registers.mmu.boot_prefetch
                    && address == self.cpu.registers().pc =>
            {
                self.memory.internal_rom[index % INTERNAL_ROM_LEN]
            }
            _ => self.peek(address),
        }
    }

    /// Sample the connector without reading or acknowledging a register.
    #[must_use]
    pub const fn serial_pins(&self) -> SerialPins {
        let uart = &self.memory.registers.uart;
        SerialPins {
            rx: uart.receive_pin,
            tx: uart.transmit_pin(),
        }
    }

    /// Drive the receive line until the next change. `None` releases it.
    pub fn set_serial_rx(&mut self, drive: Option<bool>) {
        self.memory.registers.uart.receive_pin = drive.unwrap_or(true);
    }

    /// The reset button resets the core and peripherals. Memory keeps its
    /// content and the external receive line keeps its level.
    pub fn reset(&mut self) {
        let rx = self.serial_pins().rx;
        self.cpu.reset();
        self.memory.registers = RegisterFile::reset();
        self.memory.registers.uart.receive_pin = rx;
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
        self.step_with_serial(budget, |_, _| {})
    }

    /// Like [`Self::step`], with each change the console drives on the
    /// serial connector. Offsets count main-oscillator periods. A CPU
    /// write or watchdog reset precedes the timer matches of this step
    /// (offset zero, ADR-0052 §4).
    ///
    /// # Errors
    /// Stops on an instruction that is not established.
    pub fn step_with_serial(
        &mut self,
        budget: u32,
        mut tx: impl FnMut(u32, bool),
    ) -> Result<Elapsed, Unsupported> {
        let elapsed = self.step_except_timer0(budget, |high| tx(0, high))?;
        if elapsed.main {
            self.memory.registers.run_timer0(elapsed.periods, tx);
        }
        Ok(elapsed)
    }

    /// Run one step except for timer 0 and the UART. Report a change
    /// driven by the CPU or a reset at the start of the step. The caller
    /// must run timer 0 for the elapsed main periods before the next step.
    ///
    /// # Errors
    /// Stops on an instruction that is not established.
    pub fn step_except_timer0(
        &mut self,
        budget: u32,
        tx: impl FnOnce(bool),
    ) -> Result<Elapsed, Unsupported> {
        let before = self.serial_pins().tx;
        let elapsed = self.begin_step(budget)?;
        let high = self.serial_pins().tx;
        if high != before {
            tx(high);
        }
        if elapsed.periods != 0 {
            self.memory
                .registers
                .run_except_timer0(elapsed.periods, elapsed.main);
        }
        Ok(elapsed)
    }

    /// Run the core and determine the interval the peripherals must cover.
    fn begin_step(&mut self, budget: u32) -> Result<Elapsed, Unsupported> {
        match self.memory.registers.watchdog.take_expiry() {
            Some(Expiry::Reset) => self.reset(),
            Some(Expiry::Interrupt) => {
                self.leave_standby();
                self.memory.registers.mmu.clear_boot_prefetch();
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
            return Ok(Elapsed {
                periods: ticks,
                main: true,
            });
        }
        // A clock change at STOP takes effect on the following step.
        let clock = memory.registers.clock;
        let elapsed = |cycles| {
            Ok(Elapsed {
                periods: cycles * clock.ticks(),
                main: clock.main_runs(),
            })
        };
        let registers = self.cpu.registers();
        if let Some(source) = memory
            .registers
            .interrupts
            .accepted(registers.ps0, registers.ps1)
        {
            memory.registers.interrupts.acknowledge(source);
            memory.registers.mmu.clear_boot_prefetch();
            self.cpu.interrupt(memory, source.vector());
        }
        match self.cpu.step(memory) {
            Step::Done { cycles, .. } => {
                if self.cpu.standby() == Standby::Stopped && memory.registers.clock.stop() {
                    // STOP changed the clock instead of stopping.
                    self.cpu.wake();
                }
                elapsed(u32::from(cycles))
            }
            Step::Illegal { .. } => {
                self.cpu
                    .interrupt(memory, Source::IllegalInstruction.vector());
                elapsed(TRAP_CYCLES)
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
                Ok(Elapsed {
                    periods: ticks,
                    main: false,
                })
            }
            Step::Standby(_) => {
                if memory.copy_block() {
                    return elapsed(0);
                }
                let limit = (budget / clock.ticks()).clamp(1, MAX_ADVANCE);
                let cycles = memory
                    .registers
                    .until_request(clock.main_runs())
                    .map_or(limit, |request| request.div_ceil(clock.ticks()).min(limit));
                elapsed(cycles)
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
