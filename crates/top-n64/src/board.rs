// SPDX-License-Identifier: MPL-2.0
//! The board: all devices of the console on one address map, and the three
//! units that use it.
//!
//! 1. The processor reaches everything through [`ProcessorBus`]. The signal
//!    processor sees its own registers and those of the display processor,
//!    and its transfers move main memory. The display processor reads its
//!    commands from main memory or from data memory.
//! 2. No unit takes the bus from another. The machine runs one unit at a
//!    time in the order of its clock, and an access is over when it returns.
//! 3. Outside main memory the companion chip ignores the size of an access
//!    (`doc-verified` \[1], *Memory map*; `hardware-verified` \[7],
//!    `sp_memory/mod.rs`). A read gives the whole word, from which the
//!    processor takes its part; the cartridge bus gives the wrong word for
//!    some addresses, see [`Pi::read_bus`]. A write stores the whole word on the bus,
//!    and of a 64-bit store the upper half.
//! 4. A request that no device answers stops the processor for good, see
//!    [`crate::map::ANSWERS`] and [`Stop`].
//! 5. A processor clock count comes with each access as far as it is known:
//!    5 clocks for a register of the companion chip and 2 for one of the
//!    MIPS interface, as the page says "5-6" and "about 2" (`doc-verified`
//!    \[1], *Memory map*), and the bus time of a cartridge read. The PIF
//!    adds no wait here (U-5166).
//! 6. A fill or write-back in RDRAM stalls the processor for 48 processor
//!    clocks for an instruction line or 40 for a data line (`single-source
//!    (ares)` \[24]). These are whole transfers, including the processor's
//!    share of a miss. A dirty replacement pays for both transfers. Hits
//!    make no bus request. Uncached RDRAM fetches, loads and stores add no
//!    wait in this model, as in \[24]. The actual latencies, including
//!    contention and the effect of the write buffer, remain U-5103.
//!
//! The span test registers of the display processor and the seven words after
//! the signal processor's program counter read zero and ignore writes, and a
//! write of five to seven bytes keeps its upper word only (U-5169). A read of
//! the PIF waits for the end of a write there (`doc-verified` \[1], *Memory
//! map*): the read ends the write, and the machine must not end it again. The
//! length of that wait is part of U-5166.
//!
//! The PIF can stop the processor too, see [`crate::pif::Failure`]. The rest of
//! the console goes on as with rule 4.

use top_bus::work::{Serial, Workers};
use top_joybus::{Answer, Reply, Request as JoybusRequest};
use top_rdp::command::MAX_WORDS;
use top_rdp::dp::{CommandBuffer, CommandSource};
use top_rdp::{BatchQueue, Dp, Opcode, Pipeline, Prepared};
use top_rsp::{Core, Interface, Memory, Program, Sp, Step, Timing};
use top_state::pod_struct;
use top_vr4300::{Access, Bus};

use crate::ai::Ai;
use crate::map::{Region, Request, decode, sp_memory_offset};
use crate::mi::{Interrupt, Mi, Source};
use crate::pi::{CartridgeBus, Pi};
use crate::pif::Pif;
use crate::ram::Ram;
use crate::rdram::Rdram;
use crate::si::{Activity, Si};
use crate::vi::Vi;

/// Clocks of a companion chip register (rule 5).
const REGISTER_CLOCKS: u32 = 5;
/// Clocks of a MIPS interface register (rule 5).
const MI_CLOCKS: u32 = 2;

/// Time in units that the machine chooses. It sets this before each part that
/// may read it; it is not saved.
#[derive(Clone, Copy, Debug)]
pub struct Time {
    pub now: u64,
    /// Units in one RCP cycle, not 0.
    pub cycle: u64,
}

impl Default for Time {
    fn default() -> Self {
        Self { now: 0, cycle: 1 }
    }
}

impl Time {
    /// The free-running clock counter behind `DP_CLOCK`. [`Dp::clock`] holds
    /// its value at the last clear.
    #[allow(clippy::cast_possible_truncation, reason = "the counter wraps")]
    const fn counter(self) -> u32 {
        (self.now / self.cycle) as u32
    }
}

/// A read of a display processor register, by its index.
fn read_display(display: &Dp, time: Time, index: u32) -> u32 {
    if index & 7 == top_rdp::dp::CLOCK {
        time.counter().wrapping_sub(display.clock) & top_rdp::dp::COUNTER_MASK
    } else {
        display.read(index)
    }
}

/// A write to a display processor register, by its index.
fn write_display(display: &mut Dp, time: Time, index: u32, value: u32) {
    display.write(index, value);
    let clear = top_rdp::dp::command::CLEAR_CLOCK;
    if index & 7 == top_rdp::dp::STATUS && value & clear != 0 {
        display.clock = time.counter();
    }
}

/// The signal processor with its two memories.
#[derive(Clone, Debug)]
pub struct SignalProcessor {
    pub core: Core,
    pub timing: Timing,
    /// Not state, see [`Program`].
    pub program: Program,
    pub interface: Sp,
    pub data: Memory,
    pub instructions: Memory,
}

impl Default for SignalProcessor {
    fn default() -> Self {
        Self {
            core: Core::default(),
            timing: Timing::default(),
            program: Program::default(),
            interface: Sp::default(),
            data: [0; top_rsp::MEMORY_BYTES],
            instructions: [0; top_rsp::MEMORY_BYTES],
        }
    }
}

/// The display processor.
#[derive(Clone, Debug, Default)]
pub struct DisplayProcessor {
    pub interface: Dp,
    pub commands: CommandBuffer,
    pub pipeline: Pipeline,
    /// Not state.
    pub prepared: Prepared,
    /// Not state: horizontal-band render queue, always empty at a cut (Q4).
    pub batch: BatchQueue,
}

/// The request that stopped the processor.
///
/// The processor waits for an answer that never comes, so its instruction
/// does not end. The rest of the console goes on: the machine gives the
/// processor no more steps and keeps the time of the other units, so the
/// picture stands still and each field still ends.
///
/// Only power helps ("requiring a hard reset", `doc-verified` \[1], *Memory
/// map*). The reset button gives the processor an interrupt that cannot be
/// masked and resets nothing else (`doc-verified` \[6]); the processor takes
/// that between two instructions, so the button does not help (`derived`).
/// The machine therefore keeps this through a reset.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Stop {
    /// Address of the instruction, as the machine gave it in
    /// [`ProcessorBus::program_counter`].
    pub program_counter: u64,
    pub address: u32,
    /// The [`Request`], or 0 while the processor runs.
    pub request: u8,
}

impl Default for Stop {
    fn default() -> Self {
        Self::blank()
    }
}

impl Stop {
    /// The value before anything has happened.
    const fn blank() -> Self {
        Self {
            program_counter: 0,
            address: 0,
            request: 0,
        }
    }
}

impl Stop {
    /// What the processor asked for, or `None` while it runs.
    #[must_use]
    pub const fn request(&self) -> Option<Request> {
        Request::from_saved(self.request)
    }
}

pod_struct!(Stop { 1 => program_counter: u64, 2 => address: u32, 3 => request: u8 });

/// Every device of the console except the processor and what is plugged in.
#[derive(Debug)]
pub struct Board {
    pub ram: Rdram,
    pub mi: Mi,
    pub vi: Vi,
    pub ai: Ai,
    pub pi: Pi,
    pub si: Si,
    pub signal: SignalProcessor,
    pub display: DisplayProcessor,
    pub pif: Pif,
    pub stop: Stop,
    /// The present time, for the clock counter of the display processor.
    pub time: Time,
}

/// What the machine plugs into the board for a run of the processor.
pub struct ProcessorBus<'a, C> {
    pub board: &'a mut Board,
    pub cartridge: &'a mut C,
    /// Boot ROM of the PIF, empty when there is no image. The PIF hides it,
    /// see [`Pif::boot_rom_visible`]; it reads as zero then (`reference`
    /// \[10], `ares/n64/pif/io.cpp`).
    pub boot_rom: &'a [u8],
    /// RCP cycles until the processor write on the cartridge bus is over and
    /// [`Pi::finish_write`] is due. Set by such a write; the machine takes it.
    pub cartridge_write: Option<u32>,
    /// Address of the instruction that runs. The machine sets it before each
    /// step; [`Stop`] keeps it.
    pub program_counter: u64,
    /// A request went to something other than main memory. The machine takes
    /// it: a unit may have work now.
    pub reached_device: bool,
    /// Executor used if a processor access settles a queued display batch.
    pub workers: &'a dyn Workers,
    /// Processor clocks of the last request.
    clocks: u32,
}

impl<C: core::fmt::Debug> core::fmt::Debug for ProcessorBus<'_, C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ProcessorBus")
            .field("board", &self.board)
            .field("cartridge", &self.cartridge)
            .field("boot_rom", &self.boot_rom)
            .field("cartridge_write", &self.cartridge_write)
            .field("program_counter", &self.program_counter)
            .field("reached_device", &self.reached_device)
            .field("clocks", &self.clocks)
            .finish_non_exhaustive()
    }
}

/// Registers that the signal processor core sees.
struct CoreRegisters<'a> {
    signal: &'a mut Sp,
    display: &'a mut Dp,
    mi: &'a mut Mi,
    time: Time,
    /// The core wrote a register.
    written: bool,
}

impl Interface for CoreRegisters<'_> {
    fn read(&mut self, index: u32) -> u32 {
        if index < 8 {
            self.signal.read(index)
        } else {
            read_display(self.display, self.time, index)
        }
    }

    fn write(&mut self, index: u32, value: u32) {
        self.written = true;
        if index < 8 {
            let request = self.signal.write(index, value);
            self.mi.signal(Source::Sp, request.into());
        } else {
            write_display(self.display, self.time, index, value);
        }
    }
}

/// Where the display processor reads its commands.
struct Commands<'a> {
    ram: &'a mut Rdram,
    data: &'a Memory,
}

impl CommandSource for Commands<'_> {
    fn word(&mut self, data: bool, address: u32) -> u64 {
        let mut bytes = [0; 8];
        if data {
            let start = (address & 0xff8) as usize;
            bytes.copy_from_slice(&self.data[start..start + 8]);
        } else {
            Ram::read(self.ram, address, &mut bytes);
        }
        u64::from_be_bytes(bytes)
    }
}

impl From<top_rsp::Interrupt> for Interrupt {
    fn from(request: top_rsp::Interrupt) -> Self {
        match request {
            top_rsp::Interrupt::Unchanged => Self::Unchanged,
            top_rsp::Interrupt::Raise => Self::Raise,
            top_rsp::Interrupt::Clear => Self::Clear,
        }
    }
}

impl Board {
    /// The board after power-up. The PIF waits for [`Pif::power_on`], which
    /// needs to know the cartridge.
    #[must_use]
    pub fn new(expansion_pak: bool) -> Self {
        Self {
            ram: Rdram::new(expansion_pak),
            mi: Mi::default(),
            vi: Vi::default(),
            ai: Ai::default(),
            pi: Pi::default(),
            si: Si::default(),
            signal: SignalProcessor::default(),
            display: DisplayProcessor::default(),
            pif: Pif::default(),
            stop: Stop::default(),
            time: Time::default(),
        }
    }

    /// Whether the processor waits for an answer that never comes (rule 4) or
    /// the PIF keeps it from running. [`Board::stop`] and [`Pif::failure`]
    /// tell which.
    #[must_use]
    pub const fn stopped(&self) -> bool {
        self.stop.request != 0 || self.pif.failure().is_some()
    }

    /// Whether the signal processor core runs.
    #[must_use]
    pub const fn signal_running(&self) -> bool {
        self.signal.interface.status & top_rsp::sp::status::HALT == 0
    }

    /// Runs one instruction of the signal processor. Returns its RCP clocks, 0
    /// for the second one of a pair, and whether it wrote a register or
    /// stopped: only then can another unit have new work.
    pub fn step_signal(&mut self) -> (u32, bool) {
        let signal = &mut self.signal;
        let mut registers = CoreRegisters {
            signal: &mut signal.interface,
            display: &mut self.display.interface,
            mi: &mut self.mi,
            time: self.time,
            written: false,
        };
        let (step, clocks) = signal.core.step_timed(
            &mut signal.timing,
            &mut signal.program,
            &signal.instructions,
            &mut signal.data,
            &mut registers,
        );
        let written = registers.written;
        if step == Step::Break && signal.interface.on_break() {
            self.mi.raise(Source::Sp);
        }
        (clocks, written || step == Step::Break)
    }

    /// Flushes any queued display-processor lines across `workers` (Q3).
    pub fn settle_display(&mut self, workers: &dyn Workers) {
        if !self.display.batch.is_empty() {
            let display = &mut self.display;
            display
                .batch
                .flush(&mut display.pipeline.rasterizer, &mut self.ram, workers);
        }
    }

    /// Flushes the queued display batch if `[address, address + len)` overlaps
    /// any queued colour or depth rows (Q3.1, Q3.2, Q3.4).
    pub fn settle_display_if(&mut self, address: u32, len: u32, workers: &dyn Workers) {
        if self.display.batch.touches(address, len) {
            self.settle_display(workers);
        }
    }

    /// Moves the active transfer of the signal processor, settling any
    /// overlapping queued display lines first.
    pub fn transfer_signal_queued(&mut self, workers: &dyn Workers) -> bool {
        if !self.display.batch.is_empty() {
            let transfer = self.signal.interface.active;
            let row = transfer.row_bytes();
            let stride = row.saturating_add(transfer.skip());
            let span = transfer
                .rows()
                .saturating_sub(1)
                .saturating_mul(stride)
                .saturating_add(row);
            self.settle_display_if(transfer.ram, span, workers);
        }
        self.transfer_signal()
    }

    /// Moves the active transfer of the signal processor. Returns whether
    /// the next one is active then.
    pub fn transfer_signal(&mut self) -> bool {
        let signal = &mut self.signal;
        signal
            .interface
            .transfer(&mut signal.data, &mut signal.instructions, &mut self.ram)
    }

    /// Fetches and begins one command of the display processor while keeping
    /// any queued render batch consistent with command reads and texture loads.
    pub fn step_display_queued(&mut self, workers: &dyn Workers) -> Option<(Opcode, u32)> {
        if !self.display.batch.is_empty()
            && self.display.interface.status & top_rdp::dp::status::XBUS == 0
        {
            let current = self.display.interface.current;
            let limit = self.display.interface.limit;
            let max_bytes = u32::try_from(MAX_WORDS * 8).unwrap_or(u32::MAX);
            let words_left = if limit >= current {
                (limit - current).min(max_bytes)
            } else {
                max_bytes
            };
            self.settle_display_if(current, words_left.max(8), workers);
        }
        let display = &mut self.display;
        let mut source = Commands {
            ram: &mut self.ram,
            data: &self.signal.data,
        };
        let (opcode, words) = display.commands.next(&mut display.interface, &mut source)?;
        let mut command = [0; MAX_WORDS];
        let command = &mut command[..words.len()];
        command.copy_from_slice(words);
        let clocks =
            display
                .pipeline
                .begin_queued(command, &mut self.ram, &mut display.batch, workers);
        Some((opcode, clocks))
    }

    /// Draws or queues one line of the primitive in work and returns its cost
    /// in RCP clocks, or `None` when it is finished or there is none.
    pub fn line_display_queued(&mut self, workers: &dyn Workers) -> Option<u32> {
        let display = &mut self.display;
        if workers.width() <= 1 && display.batch.is_empty() {
            return display.pipeline.line(&mut self.ram, &mut display.prepared);
        }
        display.pipeline.line_queued(
            &mut self.ram,
            &mut display.prepared,
            &mut display.batch,
            workers,
        )
    }

    /// Fetches and begins one command of the display processor. Returns it
    /// with its cost in RCP clocks, or `None` when there is none to run. The
    /// machine raises the interrupt when the time of a `SyncFull` is over, and
    /// draws a primitive with [`Board::line_display`].
    pub fn step_display(&mut self) -> Option<(Opcode, u32)> {
        let display = &mut self.display;
        let mut source = Commands {
            ram: &mut self.ram,
            data: &self.signal.data,
        };
        let (opcode, words) = display.commands.next(&mut display.interface, &mut source)?;
        let mut command = [0; MAX_WORDS];
        let command = &mut command[..words.len()];
        command.copy_from_slice(words);
        Some((opcode, display.pipeline.begin(command, &mut self.ram)))
    }

    /// Draws one line of the primitive in work and returns its cost in RCP
    /// clocks, or `None` when it is finished or there is none.
    pub fn line_display(&mut self) -> Option<u32> {
        let display = &mut self.display;
        display.pipeline.line(&mut self.ram, &mut display.prepared)
    }

    /// Ends the work of the serial interface, with the part that the PIF does
    /// before a block read and after a write. `device` answers on the joybus.
    pub fn finish_serial(
        &mut self,
        device: impl FnMut(usize, JoybusRequest<'_>, &mut Reply) -> Answer,
    ) {
        let activity = self.si.activity();
        if activity == Activity::ToMemory {
            self.pif.before_block_read(device);
        }
        let request = self.si.finish(&mut self.pif.ram, &mut self.ram);
        if matches!(activity, Activity::ToPif | Activity::Write) {
            self.pif.written();
        }
        self.mi.signal(Source::Si, request);
    }

    /// The word for a request to the companion chip itself.
    fn read_register(&mut self, region: Region, address: u32) -> u32 {
        let index = address >> 2;
        match region {
            Region::SpMemory => {
                let start = (address & 0xffc) as usize;
                let bytes = &self.signal_memory(address)[start..start + 4];
                u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
            }
            Region::SpRegisters => self.signal.interface.read(index),
            Region::SpProgramCounter if address & 0x1c == 0 => self.signal.core.registers.pc,
            Region::DpCommand => read_display(&self.display.interface, self.time, index),
            Region::Mi => self.mi.read(address),
            Region::Vi => self.vi.read(index),
            Region::Ai => self.ai.read(index),
            Region::Pi => self.pi.read(index & 15, self.mi.pending(Source::Pi)),
            Region::Ri => self.ram.read_interface(address),
            Region::Si => self.si.read(index & 7, self.mi.pending(Source::Si)),
            _ => 0,
        }
    }

    /// Writes a word to a register of the companion chip, as the processor
    /// does.
    pub fn write_device(&mut self, address: u32, word: u32) {
        self.write_register(decode(address), address, word);
    }

    fn write_register(&mut self, region: Region, address: u32, word: u32) {
        let index = address >> 2;
        let (source, request) = match region {
            Region::SpMemory => {
                let start = (address & 0xffc) as usize;
                self.signal_memory(address)[start..start + 4].copy_from_slice(&word.to_be_bytes());
                return;
            }
            Region::SpRegisters => {
                let request = self.signal.interface.write(index, word);
                (Source::Sp, request.into())
            }
            Region::SpProgramCounter if address & 0x1c == 0 => {
                return self.signal.core.set_pc(word);
            }
            Region::DpCommand => {
                return write_display(&mut self.display.interface, self.time, index, word);
            }
            Region::Mi => return self.mi.write(address, word),
            Region::Vi => (Source::Vi, self.vi.write(index, word)),
            Region::Ai => (Source::Ai, self.ai.write(index, word)),
            Region::Pi => (Source::Pi, self.pi.write(index & 15, word)),
            Region::Ri => return self.ram.write_interface(address, word),
            Region::Si => (Source::Si, self.si.write(index & 7, word)),
            _ => return,
        };
        self.mi.signal(source, request);
    }

    /// The memory of the signal processor that an address selects.
    const fn signal_memory(&mut self, address: u32) -> &mut Memory {
        if sp_memory_offset(address) & 0x1000 == 0 {
            &mut self.signal.data
        } else {
            &mut self.signal.instructions
        }
    }
}

impl<'a, C: CartridgeBus> ProcessorBus<'a, C> {
    pub const fn new(board: &'a mut Board, cartridge: &'a mut C, boot_rom: &'a [u8]) -> Self {
        Self {
            board,
            cartridge,
            boot_rom,
            cartridge_write: None,
            program_counter: 0,
            reached_device: false,
            workers: &Serial,
            clocks: 0,
        }
    }

    /// Uses `workers` if a processor access must settle queued display lines.
    #[must_use]
    pub const fn with_workers(mut self, workers: &'a dyn Workers) -> Self {
        self.workers = workers;
        self
    }

    /// The device of a request, or `None` when the processor stops there.
    fn select(&mut self, address: u32, request: Request) -> Option<Region> {
        let region = decode(address);
        self.reached_device |= region != Region::Rdram;
        self.clocks = match region {
            Region::Rdram | Region::RdramRegisters | Region::PifRom | Region::PifRam => 0,
            Region::Mi => MI_CLOCKS,
            _ => REGISTER_CLOCKS,
        };
        if self.board.stopped() {
            return None;
        }
        if !region.answers(request) {
            self.board.stop = Stop {
                program_counter: self.program_counter,
                address,
                request: request as u8,
            };
            return None;
        }
        Some(region)
    }

    /// The word for a request outside main memory. Only the cartridge bus
    /// uses the low bits of the address.
    fn read_word(&mut self, region: Region, address: u32) -> u32 {
        match region {
            Region::RdramRegisters => self.board.ram.read_register(address),
            Region::PifRom => {
                self.wait_for_serial();
                if !self.board.pif.boot_rom_visible() {
                    return 0;
                }
                let start = (address & 0x7fc) as usize;
                self.boot_rom.get(start..start + 4).map_or(0, |bytes| {
                    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
                })
            }
            Region::PifRam => {
                self.wait_for_serial();
                let start = (address & 0x3c) as usize;
                let bytes = &self.board.pif.ram[start..start + 4];
                u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
            }
            Region::DiskDrive
            | Region::DiskRom
            | Region::CartridgeSave
            | Region::CartridgeRom
            | Region::CartridgeBus => {
                let (word, cycles) = self.board.pi.read_bus(self.cartridge, address);
                // Three processor clocks last two RCP cycles.
                self.clocks = (3 * cycles).div_ceil(2);
                word
            }
            _ => self.board.read_register(region, address),
        }
    }

    /// A read of the PIF waits until a processor write there is over.
    fn wait_for_serial(&mut self) {
        if self.board.si.activity() == Activity::Write {
            self.board
                .settle_display_if(self.board.si.dram_address, 64, self.workers);
            // A write asks nothing of the devices.
            self.board.finish_serial(|_, _, _| Answer::NoDevice);
        }
    }

    fn write_word(&mut self, region: Region, address: u32, word: u32) {
        match region {
            Region::RdramRegisters => {
                self.board.settle_display(self.workers);
                let repeated = self.board.mi.take_repeat(address).unwrap_or(0);
                self.board.ram.write_register(address, word, repeated);
            }
            Region::PifRam => {
                let board = &mut *self.board;
                board.si.write_pif(&mut board.pif.ram, address, word);
            }
            // The interface does not know that nothing takes the word.
            Region::PifRom | Region::PifReserved => self.board.si.write_nothing(),
            Region::DiskDrive
            | Region::DiskRom
            | Region::CartridgeSave
            | Region::CartridgeRom
            | Region::CartridgeBus => {
                let cycles = self.board.pi.write_bus(self.cartridge, address, word);
                self.cartridge_write = cycles.or(self.cartridge_write);
            }
            _ => {
                if region == Region::Ri {
                    self.board.settle_display(self.workers);
                }
                self.board.write_register(region, address, word);
            }
        }
    }
}

impl<C: CartridgeBus> Bus for ProcessorBus<'_, C> {
    fn read(&mut self, physical: u32, bytes: u32) -> u64 {
        let request = if bytes == 8 {
            Request::WideRead
        } else {
            Request::Read
        };
        let Some(region) = self.select(physical, request) else {
            return 0;
        };
        if region == Region::Rdram {
            self.board.settle_display_if(physical, bytes, self.workers);
            let board = &mut *self.board;
            return board.ram.processor_read(&board.mi, physical, bytes);
        }
        let word = self.read_word(region, physical);
        if bytes == 8 {
            let low = self.read_word(region, physical | 4);
            return u64::from(word) << 32 | u64::from(low);
        }
        let unused = 8 * (4 - bytes - (physical & 3));
        u64::from(word >> unused & (u32::MAX >> (32 - 8 * bytes)))
    }

    fn write(&mut self, physical: u32, bytes: u32, value: u64) {
        let Some(region) = self.select(physical, Request::Write) else {
            return;
        };
        if region == Region::Rdram {
            if !self.board.display.batch.is_empty() {
                if self.board.mi.mode & crate::mi::state::REPEAT != 0 {
                    self.board
                        .settle_display_if(physical & !0x7ff, 0x800, self.workers);
                } else {
                    self.board.settle_display_if(physical, bytes, self.workers);
                }
            }
            let board = &mut *self.board;
            return board
                .ram
                .processor_write(&mut board.mi, physical, bytes, value);
        }
        let word = if bytes > 4 {
            let lanes = value << (8 * (8 - bytes - (physical & 7)));
            (lanes >> 32) as u32
        } else {
            crate::ram::bus_word(physical, (value & 0xffff_ffff) as u32, bytes)
        };
        self.write_word(region, physical, word);
    }

    fn read_line(&mut self, physical: u32, line: &mut [u64]) {
        if self.select(physical, Request::LineRead).is_none() {
            line.fill(0);
            return;
        }
        self.board.settle_display_if(
            physical,
            u32::try_from(line.len().saturating_mul(8)).unwrap_or(u32::MAX),
            self.workers,
        );
        let board = &mut *self.board;
        for (address, value) in (physical..).step_by(8).zip(line) {
            *value = board.ram.processor_read(&board.mi, address, 8);
        }
    }

    fn write_line(&mut self, physical: u32, line: &[u64]) {
        if self.select(physical, Request::LineWrite).is_none() {
            return;
        }
        if !self.board.display.batch.is_empty() {
            if self.board.mi.mode & crate::mi::state::REPEAT != 0 {
                self.board
                    .settle_display_if(physical & !0x7ff, 0x800, self.workers);
            } else {
                self.board.settle_display_if(
                    physical,
                    u32::try_from(line.len().saturating_mul(8)).unwrap_or(u32::MAX),
                    self.workers,
                );
            }
        }
        let board = &mut *self.board;
        if board.mi.mode & crate::mi::state::REPEAT != 0 {
            // The repeated write takes the last 8 bytes of the line.
            if let Some(value) = line.last() {
                board
                    .ram
                    .processor_write(&mut board.mi, physical, 8, *value);
            }
            return;
        }
        for (address, value) in (physical..).step_by(8).zip(line) {
            board.ram.processor_write(&mut board.mi, address, 8, *value);
        }
    }

    fn clocks(&mut self, access: Access, physical: u32) -> u32 {
        // Only main memory answers line requests (rule 6). Keep the device
        // timing for a request that stopped the processor instead.
        if decode(physical) != Region::Rdram {
            return self.clocks;
        }
        match access {
            Access::InstructionFill | Access::InstructionWriteBack => 48,
            Access::DataFill | Access::DataWriteBack => 40,
            Access::Fetch | Access::Read(_) | Access::Write(_) => 0,
        }
    }
}
