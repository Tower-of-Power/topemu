// SPDX-License-Identifier: MPL-2.0
//! Processor, instruction dispatch and effective-address sequencer.
//!
//! The machine calls [`Cpu::run_with_ipl`] or [`Cpu::run`] and
//! [`Cpu::complete_waiting_transfer`]. For interrupt acknowledge, AVEC
//! and BERR use [`Cpu::autovector_interrupt`] and [`Cpu::reject_interrupt`].
//! For a breakpoint acknowledge with no responder the board calls
//! [`Cpu::reject_breakpoint`] in place of completing a read.
//! The open transfer lives in [`Cpu::bus`]. A cut saves [`Cpu`]; resume
//! continues from those bytes and never restarts an instruction or a
//! transfer. (ADR-0057 section 5.)
//!
//! A transfer runs its minimum clocks first, then waits for a grant.
//! [`Cpu::complete_waiting_transfer`] is the clock at which the device
//! sees the access. It closes the cycle and, if bytes remain, opens the
//! next cycle of the same operand. (ADR-0057 sections 5.2 and 5.3.)
//!
//! [`Cpu::run`] returns early when a transfer opens or the external
//! [`Cpu::reset_output`] changes. A later call while a transfer still
//! waits lets the clocks pass and does the
//! internal work that can overlap the wait; the bus stays blocked.
//! `run` does not stop when the open transfer starts to wait, so the
//! machine must bound `n` with the `clocks_left` of the opened transfer.
//!
//! Internal sequencer steps use [`INTERNAL_STEP_CLOCKS`]. That count is
//! not in the timing specification; C-21 will replace it. Transfer length
//! is [`crate::bus::TRANSFER_CLOCKS`].
//!
//! [`Cpu::begin_reset`] starts the reset exception. The registers take
//! the reset values, then
//! the two long words at addresses 0 and 4 become the interrupt stack
//! pointer and the program counter. Reset fills all three pipe stages
//! before executing the first opcode (official \[1] §6.1.1, pp. 6-4–6-5,
//! fig. 6-1). [`Cpu::take_exception`] and [`Cpu::take_interrupt`]
//! stack the frames described in [`crate::exception`]. [`Cpu::begin_rte`]
//! consumes throwaway frames and restores formats `$0`, `$2` and `$9`.
//! General bus fault recovery belongs to C-17.
//!
//! [`Cpu::pending`] holds the saved fields those later steps need. Each
//! field names its step in [`crate::pending`]. `reset_step` and the
//! exception frame fields are in use, as are the `CAS2` operand latches.
//!
//! [`Cpu::rmw_locked`] is true while a read-modify-write sequence holds
//! the bus, including the clocks between the read and the write when no
//! transfer is open. The machine reads that flag; whether Alice respects
//! the lock is `U-4908`. (ADR-0057 section 5.)
//!
//! # Known gaps
//!
//! 1. A resolve step costs one clock more when it overlaps a transfer;
//!    C-21 replaces these counts.
//! 2. Dispatch covers bit, bit-field, decimal, program control, atomic,
//!    bounds-check, system-control, module and F-line instructions. Other
//!    families stay at the head of the pipe until their executors are
//!    connected. See also the timing limits in `U-4908`.

mod dispatch;
mod frames;
mod interrupts;

use top_state::pod_struct;

use crate::bus::BusUnit;
use crate::ea::{self, Effective, Mode, Size};
use crate::ext::Extension;
use crate::state::{Cache, Registers};

/// Clocks of one internal sequencer step. Citation missing: C-21.
pub const INTERNAL_STEP_CLOCKS: u8 = 1;

/// Words an address can take. C-3 needs two. C-4 needs five: the full
/// extension, a long base displacement and a long outer displacement.
const TAKEN_WORDS: usize = 5;

/// Place of the sequencer.
const PLACE_DISPATCH: u8 = 0;
const PLACE_RESOLVE: u8 = 1;
const PLACE_DONE: u8 = 2;
const PLACE_UNSUPPORTED: u8 = 3;

/// Saved sequencer state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sequencer {
    /// EA extension words during resolution. During dispatch the prefix
    /// (operation word and any instruction extensions) comes first, then
    /// any saved operand words.
    pub words: [u16; TAKEN_WORDS],
    /// Address of each taken word.
    pub word_addresses: [u32; TAKEN_WORDS],
    /// Number of taken words.
    pub word_count: u8,
    /// [`PLACE_DISPATCH`], [`PLACE_RESOLVE`], [`PLACE_DONE`] or
    /// [`PLACE_UNSUPPORTED`].
    pub place: u8,
    /// Six-bit EA mode during resolution, or the execution step while
    /// dispatching an instruction.
    pub mode_field: u8,
    /// Operand size: 1, 2 or 4.
    pub size: u8,
    /// Address computed so far.
    pub address: u32,
    /// Operand or immediate computed so far. During resolution this
    /// holds the instruction prefix to resume, zero for a standalone EA.
    pub operand: u32,
    /// Clocks left in the current internal step.
    pub clocks_left: u8,
    /// How many extension words are still needed.
    pub words_needed: u8,
}

pod_struct!(Sequencer {
    1 => words: [u16; TAKEN_WORDS],
    2 => word_addresses: [u32; TAKEN_WORDS],
    3 => word_count: u8 => 0..6,
    4 => place: u8 => 0..4,
    5 => mode_field: u8 => 0..64,
    6 => size: u8 => 1..5,
    7 => address: u32,
    8 => operand: u32,
    9 => clocks_left: u8,
    10 => words_needed: u8 => 0..6,
});

impl Sequencer {
    /// Idle sequencer.
    #[must_use]
    pub const fn idle() -> Self {
        Self {
            words: [0; TAKEN_WORDS],
            word_addresses: [0; TAKEN_WORDS],
            word_count: 0,
            place: PLACE_DISPATCH,
            mode_field: 0,
            size: 1,
            address: 0,
            operand: 0,
            clocks_left: 0,
            words_needed: 0,
        }
    }
}

/// Outcome of [`Cpu::run`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Run {
    /// Clocks consumed, at most the requested count.
    pub clocks: u32,
    /// True when a transfer waits for a grant.
    pub waiting: bool,
}

/// The 68EC020 with its saved continuation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cpu {
    /// Programmer-visible registers.
    pub registers: Registers,
    /// Instruction cache. Lookup is not connected until C-19.
    pub cache: Cache,
    /// Sequencer continuation.
    pub sequencer: Sequencer,
    /// Bus-unit continuation.
    pub bus: BusUnit,
    /// Fields later steps save. See [`crate::pending::Pending`].
    pub pending: crate::pending::Pending,
}

pod_struct!(Cpu {
    1 => registers: Registers,
    2 => cache: Cache,
    3 => sequencer: Sequencer,
    4 => bus: BusUnit,
    5 => pending: crate::pending::Pending,
});

impl Cpu {
    /// Reset state with the pipe empty at `pc`.
    #[must_use]
    pub const fn new(pc: u32) -> Self {
        let mut registers = Registers::reset();
        registers.pc = pc;
        Self {
            registers,
            cache: Cache::empty(),
            sequencer: Sequencer::idle(),
            bus: BusUnit::reset(pc),
            pending: crate::pending::Pending::idle(),
        }
    }

    /// The transfer that waits for a grant, if any.
    #[must_use]
    pub fn waiting_transfer(&self) -> Option<crate::bus::Transfer> {
        self.bus.waiting()
    }

    /// True while a read-modify-write sequence holds the bus.
    #[must_use]
    pub const fn rmw_locked(&self) -> bool {
        self.bus.rmw_lock
    }

    /// Takes the read-modify-write lock. Used by `TAS`, `CAS` and `CAS2`.
    pub fn lock_rmw(&mut self) {
        self.bus.lock_rmw();
    }

    /// Releases the read-modify-write lock.
    pub fn unlock_rmw(&mut self) {
        self.bus.unlock_rmw();
    }

    /// Starts the reset exception. Any open transfer is abandoned. Trace
    /// is cleared, the processor enters supervisor interrupt mode with
    /// mask 7, `VBR` and `CACR` clear, and the cache is emptied. The two
    /// vector reads follow on later [`Self::run`] calls. Data registers
    /// and `A0..A6` keep their values. The live user or master stack
    /// pointer is saved before `A7` becomes the interrupt stack.
    /// Condition codes keep their values: the reset sequence does not
    /// name them. (Official \[1] section 6.1.1.)
    pub fn begin_reset(&mut self) {
        let ccr = self.registers.sr & 0x001F;
        self.registers
            .set_sr(ccr | crate::state::SR_S | crate::state::SR_I);
        self.registers.vbr = 0;
        self.registers.cacr = 0;
        self.registers.stopped = false;
        self.cache = crate::state::Cache::empty();
        self.sequencer = Sequencer::idle();
        self.bus.transfer = None;
        self.bus.unlock_rmw();
        self.bus.pipe = crate::bus::Pipe::empty(0);
        let ipl = self.pending.ipl;
        let ipl_previous = self.pending.ipl_previous;
        self.pending = crate::pending::Pending::idle();
        self.pending.ipl = ipl;
        self.pending.ipl_previous = ipl_previous;
        self.pending.reset_step = crate::pending::RESET_SSP;
    }

    /// Completes the waiting cycle and, if bytes remain, opens the next
    /// cycle of the same operand. `port` is the width the device answered.
    /// `read_data` is the data bus: a 32-bit port uses all bits, a 16-bit
    /// port uses `D31..D16`, an 8-bit port uses `D31..D24`. Ignored on a
    /// write. On a write the machine takes the bytes of this cycle from
    /// [`crate::bus::Transfer::cycle_write_bytes`]. The device sees the
    /// access once, here. (ADR-0057 sections 5.2 and 5.3; official \[1]
    /// section 5.2.1.)
    pub fn complete_waiting_transfer(&mut self, read_data: u32, port: crate::bus::Port) {
        if self.pending.exception_step == crate::pending::EXCEPTION_ACK {
            self.vectored_interrupt(read_data, port);
            return;
        }
        let Some(transfer) = self.bus.transfer.as_mut() else {
            return;
        };
        if !transfer.waiting {
            return;
        }
        let moved = crate::bus::cycle_bytes(transfer.address, transfer.bytes_left, port);
        if !transfer.write {
            let piece = read_piece(read_data, transfer.address, moved, port);
            let already = u32::from(transfer.size - transfer.bytes_left);
            let shift = 8 * (u32::from(transfer.size) - already - u32::from(moved));
            transfer.data |= piece << shift;
        }
        transfer.address = transfer.address.wrapping_add(u32::from(moved));
        transfer.bytes_left -= moved;
        if transfer.bytes_left == 0 {
            self.finish_transfer();
        } else {
            transfer.waiting = false;
            transfer.clocks_left = crate::bus::TRANSFER_CLOCKS;
        }
    }

    /// Starts resolving `mode` of `size`. Extension words are taken from
    /// the pipe; `PC` must already point at the first of them.
    pub fn start_effective_address(&mut self, mode: Mode, size: Size) {
        self.sequencer = Sequencer::idle();
        self.sequencer.place = PLACE_RESOLVE;
        self.sequencer.mode_field = mode_field(mode);
        self.sequencer.size = match size {
            Size::Byte => 1,
            Size::Word => 2,
            Size::Long => 4,
        };
        self.sequencer.words_needed = words_needed(mode, size);
        self.sequencer.clocks_left = INTERNAL_STEP_CLOCKS;
    }

    /// The resolved address, once [`Self::effective_ready`].
    #[must_use]
    pub fn effective(&self) -> Option<Effective> {
        if self.sequencer.place != PLACE_DONE {
            return None;
        }
        let mode = Mode::decode(u16::from(self.sequencer.mode_field))?;
        Some(match mode {
            Mode::DataRegister(register) => Effective::DataRegister(register),
            Mode::AddressRegister(register) => Effective::AddressRegister(register),
            Mode::Immediate => Effective::Immediate(self.sequencer.operand),
            _ => Effective::Memory(self.sequencer.address),
        })
    }

    /// True when the last [`Self::start_effective_address`] has finished.
    #[must_use]
    pub const fn effective_ready(&self) -> bool {
        self.sequencer.place == PLACE_DONE
    }

    /// Runs for at most `clocks` processor clocks. Returns early when a
    /// transfer opens or [`Self::reset_output`] changes.
    /// A call made while a transfer already waits spends clocks and
    /// overlaps internal work. Hold IPL at the last sampled level.
    pub fn run(&mut self, clocks: u32) -> Run {
        self.run_with_ipl(clocks, self.pending.ipl_previous)
    }

    /// As [`Self::run`], with IPL2..0 driven at the given level (0..=7)
    /// for each clock consumed. Opening a request that costs zero clocks
    /// does not advance the input synchronizer.
    pub fn run_with_ipl(&mut self, clocks: u32, level: u8) -> Run {
        let level = level & 7;
        let mut used = 0;
        while used < clocks {
            if let Some(transfer) = self.bus.transfer.as_mut() {
                if !transfer.waiting && transfer.clocks_left > 0 {
                    transfer.clocks_left -= 1;
                    if transfer.clocks_left == 0 {
                        transfer.waiting = true;
                    }
                }
                self.sample_ipl(level);
                self.overlap_internal();
                used += 1;
                continue;
            }
            if self.try_exception() {
                if self.bus.transfer.is_some() {
                    return Run {
                        clocks: used,
                        waiting: self.bus.waiting().is_some(),
                    };
                }
                continue;
            }
            if self.try_reset_read() {
                if self.bus.transfer.is_some() {
                    return Run {
                        clocks: used,
                        waiting: self.bus.waiting().is_some(),
                    };
                }
                continue;
            }
            let reset = self.reset_output();
            if self.sequencer.place == PLACE_DISPATCH && self.dispatch(level) {
                used += 1;
                if self.bus.transfer.is_some() || reset != self.reset_output() {
                    break;
                }
                continue;
            }
            if self.try_prefetch() {
                if self.bus.transfer.is_some() {
                    return Run {
                        clocks: used,
                        waiting: self.bus.waiting().is_some(),
                    };
                }
                continue;
            }
            if self.sequencer.place == PLACE_RESOLVE {
                if self.sequencer.clocks_left > 0 {
                    self.sequencer.clocks_left -= 1;
                    self.sample_ipl(level);
                    used += 1;
                    continue;
                }
                if !self.step_resolve() {
                    return Run {
                        clocks: used,
                        waiting: self.bus.waiting().is_some(),
                    };
                }
                continue;
            }
            self.sample_ipl(level);
            if self.registers.stopped && self.sequencer.place == PLACE_DISPATCH {
                self.boundary();
            }
            used += 1;
        }
        Run {
            clocks: used,
            waiting: self.bus.waiting().is_some(),
        }
    }

    /// Internal work that does not need the bus.
    fn overlap_internal(&mut self) {
        if self.sequencer.place != PLACE_RESOLVE {
            return;
        }
        if self.sequencer.clocks_left > 0 {
            self.sequencer.clocks_left -= 1;
            return;
        }
        let _ = self.step_resolve();
    }

    fn finish_transfer(&mut self) {
        let Some(transfer) = self.bus.transfer.take() else {
            return;
        };
        if !transfer.write && transfer.purpose == crate::bus::PURPOSE_PREFETCH {
            self.bus.pipe.holding = transfer.data;
            self.bus.pipe.holding_address =
                transfer.address.wrapping_sub(u32::from(transfer.size)) & !3;
            self.bus.pipe.holding_valid = true;
            self.take_holding_words();
            if self.sequencer.place == PLACE_DISPATCH
                && self.sequencer.mode_field == dispatch::EXCEPTION_PREFETCH
                && !self.bus.pipe.has_room()
            {
                self.sequencer = Sequencer::idle();
                self.boundary();
            }
            return;
        }
        if !transfer.write && self.pending.reset_step == crate::pending::RESET_SSP {
            self.registers.isp = transfer.data;
            self.registers.a[7] = transfer.data;
            self.pending.reset_step = crate::pending::RESET_PC;
            return;
        }
        if !transfer.write && self.pending.reset_step == crate::pending::RESET_PC {
            self.registers.pc = transfer.data;
            self.pending.reset_step = crate::pending::RESET_IDLE;
            self.bus.pipe = crate::bus::Pipe::empty(transfer.data);
            self.sequencer.mode_field = dispatch::EXCEPTION_PREFETCH;
            return;
        }
        if self.finish_exception_transfer(transfer) {
            return;
        }
        if !transfer.write
            && transfer.purpose == crate::bus::PURPOSE_DATA
            && self.sequencer.place == PLACE_RESOLVE
        {
            self.finish_indirect(transfer.data);
        } else if transfer.write {
            self.finish_instruction_write();
        } else if self.in_instruction() {
            self.sequencer.operand = transfer.data;
        }
    }

    /// Opens the next reset vector read, if one is due.
    fn try_reset_read(&mut self) -> bool {
        if self.pending.reset_step == crate::pending::RESET_IDLE || self.bus.transfer.is_some() {
            return false;
        }
        let address = if self.pending.reset_step == crate::pending::RESET_SSP {
            0
        } else {
            4
        };
        self.bus.open(BusUnit::read_request(
            address,
            Size::Long,
            crate::bus::FC_SUPERVISOR_PROGRAM,
        ));
        true
    }

    fn take_holding_words(&mut self) {
        while self.bus.pipe.has_room() {
            let address = self.bus.pipe.next_address;
            let Some(word) = self.bus.pipe.holding_word(address) else {
                break;
            };
            self.bus.pipe.push(word, address);
            self.bus.pipe.next_address = address.wrapping_add(2);
        }
    }

    /// True when a prefetch made progress or opened a transfer.
    fn try_prefetch(&mut self) -> bool {
        if self.registers.stopped
            || self.pending.reset_step != crate::pending::RESET_IDLE
            || self.pending.exception_step != crate::pending::EXCEPTION_IDLE
            || self.bus.rmw_lock
            || self.bus.transfer.is_some()
            || !self.bus.pipe.has_room()
        {
            return false;
        }
        let address = self.bus.pipe.next_address;
        if self.bus.pipe.holding_word(address).is_some() {
            self.take_holding_words();
            return true;
        }
        let aligned_address = address & !3;
        self.bus.open(BusUnit::prefetch_request(
            aligned_address,
            BusUnit::program_space(&self.registers),
        ));
        true
    }

    fn take_word(&mut self) -> Option<(u16, u32)> {
        let (word, address) = self.bus.pipe.pop()?;
        self.registers.pc = address.wrapping_add(2);
        Some((word, address))
    }

    /// False when the sequencer must wait for a word or a transfer.
    /// A prefetch may stay open: taking a word and computing an address
    /// do not need the bus. A pointer read does, so that step waits.
    fn step_resolve(&mut self) -> bool {
        if self
            .bus
            .transfer
            .as_ref()
            .is_some_and(|transfer| transfer.purpose == crate::bus::PURPOSE_DATA)
        {
            return false;
        }
        if usize::from(self.sequencer.word_count) < usize::from(self.sequencer.words_needed) {
            let Some((word, address)) = self.take_word() else {
                return false;
            };
            let index = usize::from(self.sequencer.word_count);
            self.sequencer.words[index] = word;
            self.sequencer.word_addresses[index] = address;
            self.sequencer.word_count += 1;
            self.note_full_words();
            self.sequencer.clocks_left = INTERNAL_STEP_CLOCKS;
            return true;
        }
        let prefix = self.sequencer.operand;
        self.compute_effective();
        if self.sequencer.place == PLACE_DONE {
            self.resume_instruction(prefix);
        }
        self.bus.transfer.is_none()
    }

    /// After the first word of an indexed mode, a full extension may
    /// need further displacement words.
    fn note_full_words(&mut self) {
        if self.sequencer.word_count != 1 {
            return;
        }
        let Some(mode) = Mode::decode(u16::from(self.sequencer.mode_field)) else {
            return;
        };
        if !mode.has_index_extension() {
            return;
        }
        match Extension::decode(self.sequencer.words[0]) {
            Some(Extension::Full {
                base_displacement,
                indirect,
                ..
            }) => {
                self.sequencer.words_needed = 1 + ea::full_extra_words(base_displacement, indirect);
            }
            Some(Extension::Brief { .. }) => {}
            None => self.sequencer.place = PLACE_UNSUPPORTED,
        }
    }

    fn compute_effective(&mut self) {
        let Some(mode) = Mode::decode(u16::from(self.sequencer.mode_field)) else {
            self.sequencer.place = PLACE_DONE;
            return;
        };
        let size = size_from_bytes(self.sequencer.size);
        match mode {
            Mode::DataRegister(_) | Mode::AddressRegister(_) => {}
            Mode::Indirect(register) => {
                self.sequencer.address = self.registers.a[usize::from(register)];
            }
            Mode::PostIncrement(register) => {
                let address = self.registers.a[usize::from(register)];
                self.sequencer.address = address;
                self.registers.a[usize::from(register)] =
                    address.wrapping_add(ea::step_bytes(register, size));
            }
            Mode::PreDecrement(register) => {
                let address = self.registers.a[usize::from(register)]
                    .wrapping_sub(ea::step_bytes(register, size));
                self.registers.a[usize::from(register)] = address;
                self.sequencer.address = address;
            }
            Mode::Displacement(register) => {
                let displacement = ea::sign_extend_word(self.sequencer.words[0]);
                self.sequencer.address =
                    self.registers.a[usize::from(register)].wrapping_add(displacement);
            }
            Mode::Indexed(register) => {
                if !self.resolve_indexed(self.registers.a[usize::from(register)], false) {
                    return;
                }
            }
            Mode::AbsoluteShort => {
                self.sequencer.address = ea::sign_extend_word(self.sequencer.words[0]);
            }
            Mode::AbsoluteLong => {
                self.sequencer.address =
                    (u32::from(self.sequencer.words[0]) << 16) | u32::from(self.sequencer.words[1]);
            }
            Mode::PcDisplacement => {
                let displacement = ea::sign_extend_word(self.sequencer.words[0]);
                self.sequencer.address =
                    self.sequencer.word_addresses[0].wrapping_add(displacement);
            }
            Mode::PcIndexed => {
                if !self.resolve_indexed(self.sequencer.word_addresses[0], true) {
                    return;
                }
            }
            Mode::Immediate => {
                self.sequencer.operand = match size {
                    Size::Byte => u32::from(self.sequencer.words[0] & 0x00FF),
                    Size::Word => u32::from(self.sequencer.words[0]),
                    Size::Long => {
                        (u32::from(self.sequencer.words[0]) << 16)
                            | u32::from(self.sequencer.words[1])
                    }
                };
            }
        }
        self.sequencer.place = PLACE_DONE;
    }

    /// Resolves an indexed mode. False when a memory-indirect read is
    /// open, or when the extension is reserved (`U-4960`).
    fn resolve_indexed(&mut self, base: u32, program: bool) -> bool {
        match Extension::decode(self.sequencer.words[0]) {
            Some(Extension::Brief {
                index,
                displacement,
            }) => {
                let [byte] = displacement.to_be_bytes();
                let fill = if displacement < 0 { 0xFF } else { 0 };
                let disp = u32::from_be_bytes([fill, fill, fill, byte]);
                self.sequencer.address = base
                    .wrapping_add(disp)
                    .wrapping_add(ea::scaled_index(index, &self.registers));
                true
            }
            Some(Extension::Full {
                index,
                base_suppressed,
                base_displacement,
                indirect,
            }) => {
                let (base_disp, _) =
                    ea::take_displacement(&self.sequencer.words, 1, base_displacement);
                let base = if base_suppressed { 0 } else { base };
                let index = index.map_or(0, |index| ea::scaled_index(index, &self.registers));
                let start = base.wrapping_add(base_disp);
                match indirect {
                    crate::ext::Indirect::None => {
                        self.sequencer.address = start.wrapping_add(index);
                        true
                    }
                    crate::ext::Indirect::PreIndexed(_) => {
                        let _ = self.open_indirect(start.wrapping_add(index), program);
                        false
                    }
                    crate::ext::Indirect::PostIndexed(_) | crate::ext::Indirect::Unindexed(_) => {
                        let _ = self.open_indirect(start, program);
                        false
                    }
                }
            }
            None => {
                self.sequencer.place = PLACE_UNSUPPORTED;
                false
            }
        }
    }

    /// Opens the long pointer read of a memory-indirect mode. False
    /// when a prefetch still holds the bus; the address stays ready
    /// and the read opens on a later step.
    fn open_indirect(&mut self, address: u32, program: bool) -> bool {
        self.sequencer.address = address;
        if self.bus.transfer.is_some() {
            return false;
        }
        let space = if program {
            BusUnit::program_space(&self.registers)
        } else {
            BusUnit::data_space(&self.registers)
        };
        self.bus
            .open(BusUnit::read_request(address, Size::Long, space));
        true
    }

    /// Adds the fetched pointer, the index of a postindexed mode and
    /// the outer displacement.
    fn finish_indirect(&mut self, pointer: u32) {
        let Some(Extension::Full {
            index,
            base_displacement,
            indirect,
            ..
        }) = Extension::decode(self.sequencer.words[0])
        else {
            self.sequencer.place = PLACE_UNSUPPORTED;
            return;
        };
        let (_, next) = ea::take_displacement(&self.sequencer.words, 1, base_displacement);
        let (outer, _) = ea::take_displacement(
            &self.sequencer.words,
            next,
            ea::outer_displacement(indirect),
        );
        let index = match indirect {
            crate::ext::Indirect::PostIndexed(_) => {
                index.map_or(0, |index| ea::scaled_index(index, &self.registers))
            }
            _ => 0,
        };
        self.sequencer.address = pointer.wrapping_add(index).wrapping_add(outer);
        self.sequencer.place = PLACE_DONE;
        self.resume_instruction(self.sequencer.operand);
    }
}

fn words_needed(mode: Mode, size: Size) -> u8 {
    match mode {
        Mode::Displacement(_)
        | Mode::Indexed(_)
        | Mode::AbsoluteShort
        | Mode::PcDisplacement
        | Mode::PcIndexed => 1,
        Mode::AbsoluteLong => 2,
        Mode::Immediate => {
            if size == Size::Long {
                2
            } else {
                1
            }
        }
        _ => 0,
    }
}

fn mode_field(mode: Mode) -> u8 {
    match mode {
        Mode::DataRegister(register) => register,
        Mode::AddressRegister(register) => 0x08 | register,
        Mode::Indirect(register) => 0x10 | register,
        Mode::PostIncrement(register) => 0x18 | register,
        Mode::PreDecrement(register) => 0x20 | register,
        Mode::Displacement(register) => 0x28 | register,
        Mode::Indexed(register) => 0x30 | register,
        Mode::AbsoluteShort => 0x38,
        Mode::AbsoluteLong => 0x39,
        Mode::PcDisplacement => 0x3A,
        Mode::PcIndexed => 0x3B,
        Mode::Immediate => 0x3C,
    }
}

/// The `moved` operand bytes of this cycle, right-aligned, taken from the
/// lanes the port uses. (Official \[1] section 5.2.1 and table 5-4.)
fn read_piece(bus: u32, address: u32, moved: u8, port: crate::bus::Port) -> u32 {
    let first_lane = match port {
        crate::bus::Port::Byte => 0,
        crate::bus::Port::Word => address & 1,
        crate::bus::Port::Long => address & 3,
    };
    let lanes = bus.to_be_bytes();
    let mut piece = 0;
    for index in 0..u32::from(moved) {
        let lane = usize::try_from(first_lane + index).unwrap_or(0);
        piece = (piece << 8) | u32::from(lanes[lane]);
    }
    piece
}

fn high_word(value: u32) -> u16 {
    let [hi, lo, _, _] = value.to_be_bytes();
    u16::from_be_bytes([hi, lo])
}

fn low_word(value: u32) -> u16 {
    let [_, _, hi, lo] = value.to_be_bytes();
    u16::from_be_bytes([hi, lo])
}

fn size_from_bytes(bytes: u8) -> Size {
    match bytes {
        2 => Size::Word,
        4 => Size::Long,
        _ => Size::Byte,
    }
}
