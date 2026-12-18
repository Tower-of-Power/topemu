// SPDX-License-Identifier: MPL-2.0
//! The running cartridge (header sections 3 to 9): the address space of the program, the
//! stepping and timing rules, power-on and the savestate image.
//!
//! The cartridge state outside the three RAM-like regions is serialised, field by field, into
//! one small [`MemBlock`] after every change. Blocks exist only for ELF cartridges and the
//! framework restores them before the scalars, so an ordinary Atari 2600 savestate keeps its
//! identity and bytes and an ELF one needs no new chunk.

use alloc::{boxed::Box, vec::Vec};
use top_cortexm::{Access, Bus, Cpu, HostContext, Profile, State, Stop};
use top_state::{MemBlock, MemClass, MemId, file::PowerOn};

use super::load::{self, Linked, LoadOptions, PAGE};
use super::queue::{BLOCK_LEN, Entry, Queue};

/// Start and length of the host function stub page (header section 3).
pub(super) const STUB_BASE: u32 = 0x1000;
pub(super) const STUB_LEN: u32 = 0x1000;
/// The stack region and the address its stack pointer starts at.
pub(super) const STACK_BASE: u32 = 0x4000;
pub(super) const STACK_LEN: usize = 0x8000;
pub(super) const STACK_TOP: u32 = STACK_BASE + STACK_LEN as u32;
/// The host tables page: `ColorLookup` at +0 and `ReverseByte` at +$200.
pub(super) const TABLE_BASE: u32 = 0x0040_0000;
/// The peripheral window; every access is a program fault.
pub(super) const PERIPHERAL_BASE: u32 = 0xf000_0000;
const PERIPHERAL_LEN: u32 = 0x1000;
/// Value of LR at the start of every call; the fetch of this address (bit 0 cleared) ends it.
pub(super) const RETURN_SENTINEL: u32 = 0xffff_dead;
/// Bytes of the argument block at the top of the stack for `elf_main`.
const ARGUMENT_BYTES: u32 = 24;

/// Queue back-pressure limit and the run-ahead window in 6507 cycles (header sections 5.6, 6.3).
pub(super) const BACKPRESSURE: usize = 10;
const SKIP_LEAD: i128 = 3;
const RUN_LEAD: i128 = 6;
/// Arm clock of the hardware and of the fast profile, in Hz.
const HARDWARE_HZ: u32 = 168_000_000;
const FAST_HZ: u32 = 300_000_000;

pub(super) const BLOCK_NONE: u8 = 0;
pub(super) const BLOCK_QUEUE: u8 = 1;
pub(super) const BLOCK_READ: u8 = 2;
pub(super) const READ_IDLE: u8 = 0;
pub(super) const READ_WAITING: u8 = 1;
pub(super) const READ_DONE: u8 = 2;

const STATE_LEN: usize = 320;
const STATE_VERSION: u8 = 1;

/// Why the Arm stopped for good (header section 8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultCause {
    /// A load, store or fetch outside every region.
    Unmapped {
        /// The address the bus refused.
        address: u32,
        /// The kind of access.
        access: Access,
    },
    /// An access to the GPIO window, which is not modelled.
    Peripheral {
        /// The address the program used.
        address: u32,
    },
    /// An undefined or unimplemented encoding.
    Undefined {
        /// The encoding, as in [`Stop::Undefined`].
        op: u32,
    },
    /// A branch that would leave Thumb state, or a call through an even pointer.
    InvalidState {
        /// The target as the instruction produced it.
        target: u32,
    },
    /// A load or store that needs natural alignment.
    Unaligned {
        /// The unaligned address.
        address: u32,
    },
    /// `SVC`.
    Svc(u8),
    /// `BKPT`.
    Bkpt(u8),
    /// `elf_main` returned.
    ReturnedFromMain,
    /// A push into a full queue.
    QueueOverflow,
    /// A host function the cartridge does not implement (slot index).
    UnsupportedHostFunction(u8),
    /// A restored image that fails its checks.
    CorruptState,
}

impl FaultCause {
    fn code(self) -> (u8, u32, u8) {
        let access = |a: Access| match a {
            Access::Fetch => 0,
            Access::Read => 1,
            Access::Write => 2,
        };
        match self {
            Self::Unmapped { address, access: a } => (1, address, access(a)),
            Self::Peripheral { address } => (2, address, 0),
            Self::Undefined { op } => (3, op, 0),
            Self::InvalidState { target } => (4, target, 0),
            Self::Unaligned { address } => (5, address, 0),
            Self::Svc(n) => (6, 0, n),
            Self::Bkpt(n) => (7, 0, n),
            Self::ReturnedFromMain => (8, 0, 0),
            Self::QueueOverflow => (9, 0, 0),
            Self::UnsupportedHostFunction(n) => (10, 0, n),
            Self::CorruptState => (11, 0, 0),
        }
    }

    fn from_code(code: u8, arg: u32, small: u8) -> Option<Self> {
        let access = |n: u8| match n {
            0 => Some(Access::Fetch),
            1 => Some(Access::Read),
            2 => Some(Access::Write),
            _ => None,
        };
        Some(match code {
            1 => Self::Unmapped {
                address: arg,
                access: access(small)?,
            },
            2 => Self::Peripheral { address: arg },
            3 => Self::Undefined { op: arg },
            4 => Self::InvalidState { target: arg },
            5 => Self::Unaligned { address: arg },
            6 => Self::Svc(small),
            7 => Self::Bkpt(small),
            8 => Self::ReturnedFromMain,
            9 => Self::QueueOverflow,
            10 => Self::UnsupportedHostFunction(small),
            11 => Self::CorruptState,
            _ => return None,
        })
    }

    /// The fault a core stop stands for.
    pub(super) fn of(stop: Stop) -> Self {
        match stop {
            Stop::Fault { address, access } => {
                if (PERIPHERAL_BASE..PERIPHERAL_BASE + PERIPHERAL_LEN).contains(&address) {
                    Self::Peripheral { address }
                } else {
                    Self::Unmapped { address, access }
                }
            }
            Stop::Undefined { op, .. } => Self::Undefined { op },
            Stop::InvalidState { target } => Self::InvalidState { target },
            Stop::Unaligned { address } => Self::Unaligned { address },
            Stop::Svc(n) => Self::Svc(n),
            Stop::Bkpt(n) => Self::Bkpt(n),
            // A blocked step is never a fault; the caller filters it.
            Stop::Blocked => Self::CorruptState,
        }
    }
}

/// The fault record kept for the debugger (header section 8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    /// The cause.
    pub cause: FaultCause,
    /// The program counter when the Arm stopped.
    pub pc: u32,
    /// The register file when the Arm stopped.
    pub registers: [u32; 16],
}

/// Which call the Arm is in (header section 2.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// A pre-init array function, by index.
    PreInit(usize),
    /// An init array function, by index.
    Init(usize),
    /// `elf_main`.
    Main,
    /// The Arm stopped.
    Faulted,
}

/// What a debugger can see of the cartridge (header section 9, note 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ElfDebug {
    /// R0 to R14 and the next program counter.
    pub registers: [u32; 16],
    /// The composite `xPSR`.
    pub xpsr: u32,
    /// The call in progress.
    pub stage: Stage,
    /// The fault record, once the Arm has stopped.
    pub fault: Option<Fault>,
    /// Entries in the queue.
    pub queue_len: usize,
    /// The oldest entry.
    pub queue_head: Option<Entry>,
    /// Whether the cartridge drives the bus.
    pub driving: bool,
    /// The byte it drives.
    pub drive_byte: u8,
    /// Stores ignored because they hit a read-only region.
    pub ignored_writes: u32,
    /// Cycles at which the head matched the address but was not due.
    pub late_cycles: u32,
    /// Arm cycles retired.
    pub arm_cycles: u64,
}

/// User options of the cartridge (header section 6.1, U-3111, U-3112).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ElfOptions {
    /// Run every instruction in one cycle at 300 MHz (Stella's abstract rate) instead of the
    /// Cortex-M4 cycle table at the 168 MHz of the hardware.
    pub fast: bool,
    /// Accept the `Armv7-M` relocations.
    pub tier1: bool,
}

impl Default for ElfOptions {
    fn default() -> Self {
        Self {
            fast: false,
            tier1: true,
        }
    }
}

impl ElfOptions {
    const fn hertz(self) -> u32 {
        if self.fast { FAST_HZ } else { HARDWARE_HZ }
    }

    const fn profile(self) -> Profile {
        if self.fast {
            Profile::Unit
        } else {
            Profile::M4
        }
    }
}

/// The scalar state of the cartridge outside the core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Scalars {
    /// Units the Arm spent computing.
    pub core: i128,
    /// Signed shift from `core` to the bus clock.
    pub offset: i128,
    /// Ticks per second of the console the times are counted for (0 before the first cycle).
    pub h: u64,
    /// Remainders of the last change of `h`.
    pub rem_core: u64,
    pub rem_offset: u64,
    pub next: u16,
    pub driving: bool,
    pub drive: u8,
    pub stage: u32,
    pub in_call: bool,
    pub block: u8,
    pub read_state: u8,
    pub read_addr: u16,
    pub read_byte: u8,
    pub read_nop: bool,
    pub rng: u64,
    pub ignored: u32,
    pub late: u32,
    pub fault: Option<Fault>,
}

impl Scalars {
    fn power_on(seed: u64) -> Self {
        Self {
            core: 0,
            offset: 0,
            h: 0,
            rem_core: 0,
            rem_offset: 0,
            next: 0,
            driving: false,
            drive: 0,
            stage: 0,
            in_call: false,
            block: BLOCK_NONE,
            read_state: READ_IDLE,
            read_addr: 0,
            read_byte: 0,
            read_nop: false,
            rng: seed | 1,
            ignored: 0,
            late: 0,
            fault: None,
        }
    }

    /// Next output of the deterministic generator: 31 bits, never negative (header section 4.4,
    /// note 8).
    pub(super) fn random(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as u32
    }
}

/// The memory system of the program: the regions of header section 3 and the host call hook.
pub(super) struct Memory<'a> {
    pub text: &'a [u8],
    pub rodata: &'a [u8],
    pub tables: &'a [u8],
    pub data: &'a mut MemBlock,
    pub stack: &'a mut MemBlock,
    pub queue: &'a mut Queue,
    pub st: &'a mut Scalars,
    /// The cause of a fault that the stop alone does not tell.
    pub cause: Option<FaultCause>,
}

impl Memory<'_> {
    fn read_byte(&self, address: u32) -> Option<u8> {
        let slice = |base: u32, bytes: &[u8]| {
            let offset = address.checked_sub(base)? as usize;
            bytes.get(offset).copied()
        };
        match address {
            STUB_BASE..=0x1fff => Some(if address & 1 == 0 { 0x70 } else { 0x47 }),
            STACK_BASE..STACK_TOP => self.stack.get((address - STACK_BASE) as usize),
            load::TEXT_BASE..=0x001f_ffff => slice(load::TEXT_BASE, self.text),
            load::DATA_BASE..=0x002f_ffff => self.data.get((address - load::DATA_BASE) as usize),
            load::RODATA_BASE..=0x003f_ffff => slice(load::RODATA_BASE, self.rodata),
            TABLE_BASE..=0x0040_0fff => slice(TABLE_BASE, self.tables),
            _ => None,
        }
    }

    /// Writes one byte. `Err` when unmapped; a read-only region ignores the store.
    fn write_byte(&mut self, address: u32, value: u8) -> Result<(), ()> {
        match address {
            STACK_BASE..STACK_TOP => {
                assert!(self.stack.set((address - STACK_BASE) as usize, value));
                Ok(())
            }
            load::DATA_BASE..=0x002f_ffff => {
                if self.data.set((address - load::DATA_BASE) as usize, value) {
                    Ok(())
                } else {
                    Err(())
                }
            }
            _ if self.read_byte(address).is_some() => {
                self.st.ignored = self.st.ignored.wrapping_add(1);
                Ok(())
            }
            _ => Err(()),
        }
    }

    fn refuse(address: u32, access: Access) -> Stop {
        Stop::Fault { address, access }
    }

    fn read_n(&self, address: u32, bytes: usize) -> Result<u32, Stop> {
        let mut value = 0;
        for i in 0..bytes {
            let at = address.wrapping_add(i as u32);
            let byte = self
                .read_byte(at)
                .ok_or_else(|| Self::refuse(at, Access::Read))?;
            value |= u32::from(byte) << (8 * i);
        }
        Ok(value)
    }

    fn write_n(&mut self, address: u32, value: u32, bytes: usize) -> Result<(), Stop> {
        for i in 0..bytes {
            let at = address.wrapping_add(i as u32);
            self.write_byte(at, (value >> (8 * i)) as u8)
                .map_err(|()| Self::refuse(at, Access::Write))?;
        }
        Ok(())
    }

    /// Reads a byte for a host library function (`memcpy`).
    pub(super) fn host_read(&self, address: u32) -> Result<u8, Stop> {
        self.read_byte(address)
            .ok_or_else(|| Self::refuse(address, Access::Read))
    }

    /// Writes a byte for a host library function (`memset`, `memcpy`).
    pub(super) fn host_write(&mut self, address: u32, value: u8) -> Result<(), Stop> {
        self.write_byte(address, value)
            .map_err(|()| Self::refuse(address, Access::Write))
    }
}

impl Bus for Memory<'_> {
    fn fetch16(&mut self, ctx: &mut HostContext<'_>, address: u32) -> Result<u16, Stop> {
        let executable = matches!(
            address,
            STUB_BASE..=0x1fff
                | load::TEXT_BASE..=0x001f_ffff
                | load::DATA_BASE..=0x002f_ffff
                | load::RODATA_BASE..=0x003f_ffff
        );
        if !executable {
            return Err(Self::refuse(address, Access::Fetch));
        }
        if (STUB_BASE..STUB_BASE + STUB_LEN).contains(&address) && address % 4 == 0 {
            let slot = (address - STUB_BASE) / 4;
            self.host_call(slot, ctx, address)?;
            // `BX LR` returns to the caller with ordinary timing (header section 4.2).
            return Ok(0x4770);
        }
        let low = self
            .read_byte(address)
            .ok_or_else(|| Self::refuse(address, Access::Fetch))?;
        let high = self
            .read_byte(address + 1)
            .ok_or_else(|| Self::refuse(address + 1, Access::Fetch))?;
        Ok(u16::from_le_bytes([low, high]))
    }

    fn read8(&mut self, address: u32) -> Result<u8, Stop> {
        self.read_n(address, 1).map(|v| v as u8)
    }

    fn read16(&mut self, address: u32) -> Result<u16, Stop> {
        self.read_n(address, 2).map(|v| v as u16)
    }

    fn read32(&mut self, address: u32) -> Result<u32, Stop> {
        self.read_n(address, 4)
    }

    fn write8(&mut self, address: u32, value: u8) -> Result<(), Stop> {
        self.write_n(address, u32::from(value), 1)
    }

    fn write16(&mut self, address: u32, value: u16) -> Result<(), Stop> {
        self.write_n(address, u32::from(value), 2)
    }

    fn write32(&mut self, address: u32, value: u32) -> Result<(), Stop> {
        self.write_n(address, value, 4)
    }
}

/// The ELF cartridge: the linked program, the Arm core, its memory and the bus queue.
pub struct Runtime {
    pub(super) cpu: Cpu,
    pub(super) st: Scalars,
    link: Linked,
    tables: Box<[u8]>,
    pub(super) data: MemBlock,
    pub(super) stack: MemBlock,
    pub(super) queue: Queue,
    state: MemBlock,
    options: ElfOptions,
    path: [u8; 4],
    /// Tick of the cycle in progress (refreshed before every cycle, so not state).
    at: u64,
    dirty: bool,
}

impl Runtime {
    /// Links `image` and powers the cartridge on.
    ///
    /// # Errors
    /// Every loader error.
    pub fn new(
        image: &[u8],
        options: ElfOptions,
        path: [u8; 4],
        power: PowerOn,
    ) -> Result<Self, load::ElfError> {
        let link = load::link(
            image,
            LoadOptions {
                tier1: options.tier1,
            },
        )?;
        let id = |key| MemId { path, key };
        let data = MemBlock::new(id(4), MemClass::Volatile, link.data.len());
        let mut runtime = Self {
            cpu: Cpu::new(options.profile()),
            st: Scalars::power_on(0),
            tables: build_tables(0),
            link,
            data,
            stack: MemBlock::new(id(5), MemClass::Volatile, STACK_LEN),
            queue: Queue::new(MemBlock::new(id(6), MemClass::Volatile, BLOCK_LEN)),
            state: MemBlock::new(id(3), MemClass::Volatile, STATE_LEN),
            options,
            path,
            at: 0,
            dirty: false,
        };
        runtime.power_on(image, power);
        Ok(runtime)
    }

    /// The options in force.
    #[must_use]
    pub const fn options(&self) -> ElfOptions {
        self.options
    }

    /// Replaces the options. They take effect at the next power cycle.
    pub fn set_options(&mut self, options: ElfOptions) {
        self.options = options;
    }

    /// Every block of the cartridge, for the savestate.
    pub fn blocks(&self, mut f: impl FnMut(&MemBlock)) {
        f(&self.state);
        f(&self.data);
        f(&self.stack);
        f(&self.queue.block);
    }

    /// Every block of the cartridge, mutably.
    pub fn blocks_mut(&mut self, mut f: impl FnMut(&mut MemBlock)) {
        f(&mut self.state);
        f(&mut self.data);
        f(&mut self.stack);
        f(&mut self.queue.block);
    }

    /// Power cycle: relinks from the pristine image and starts the console-side sequence of
    /// header section 7.
    pub fn power_on(&mut self, image: &[u8], power: PowerOn) {
        let path = self.path;
        let tier1 = self.options.tier1;
        if let Ok(link) = load::link(image, LoadOptions { tier1 }) {
            self.link = link;
        }
        if self.data.len() == self.link.data.len() {
            assert!(self.data.write(0, &self.link.data));
        }
        assert!(self.stack.fill(0, STACK_LEN, 0));
        let mut seed = 0_u64;
        for i in 0..8 {
            seed = seed << 8 | u64::from(power.byte(path, 3, 1, i));
        }
        self.cpu = Cpu::new(self.options.profile());
        self.st = Scalars::power_on(seed ^ 0x9e37_79b9_7f4a_7c15);
        self.queue.clear();
        self.at = 0;
        self.start_sequence();
        self.dirty = true;
        self.sync();
    }

    /// Queues the reset vector and the console-side start-up of header section 7.
    fn start_sequence(&mut self) {
        let mut memory = Memory {
            text: &self.link.text,
            rodata: &self.link.rodata,
            tables: &self.tables,
            data: &mut self.data,
            stack: &mut self.stack,
            queue: &mut self.queue,
            st: &mut self.st,
            cause: None,
        };
        memory.start_sequence();
    }

    fn arm_hz(&self) -> i128 {
        i128::from(self.options.hertz())
    }

    /// Units of one 6507 cycle.
    fn cycle_units(&self) -> i128 {
        135 * self.arm_hz()
    }

    fn arm_time(&self) -> i128 {
        self.st.core + self.st.offset
    }

    /// Called before every cycle with its strobe tick and the tick rate of the console.
    pub fn clock(&mut self, at: u64, ticks_per_second: u64) {
        self.at = at;
        if ticks_per_second != self.st.h {
            self.retime(ticks_per_second);
        }
    }

    /// Changes H: every time keeps denoting the same duration (header section 6.2, note 4).
    fn retime(&mut self, new: u64) {
        let old = self.st.h;
        if old != 0 && new != 0 {
            let rescale = |value: i128, remainder: u64| {
                let total = value * i128::from(new) + i128::from(remainder);
                (
                    total.div_euclid(i128::from(old)),
                    total.rem_euclid(i128::from(old)) as u64,
                )
            };
            let (core, rem_core) = rescale(self.st.core, self.st.rem_core);
            let (offset, rem_offset) = rescale(self.st.offset, self.st.rem_offset);
            self.st.core = core;
            self.st.offset = offset;
            self.st.rem_core = rem_core;
            self.st.rem_offset = rem_offset;
            // A stamp is the core time of a call, which is a whole number of Arm cycles, so it is a
            // multiple of the old H and the division below is exact: no remainder to carry.
            for i in 0..self.queue.len() {
                if let Some(mut entry) = self.queue.get(i) {
                    entry.stamp = (entry.stamp * i128::from(new)).div_euclid(i128::from(old));
                    self.queue.set(i, entry);
                }
            }
        }
        self.st.h = new;
        self.tables = build_tables(video_type(new));
        self.dirty = true;
    }

    /// The pin address seen on the bus: runs the Arm, then consumes one queue entry.
    pub fn address(&mut self, pin_address: u16) {
        let e = i128::from(self.at) * self.arm_hz();
        self.run_arm(e);
        self.consume(e, pin_address & 0x1fff);
        self.sync();
    }

    /// Byte of a read with A12 high: the drive, or the previous bus value.
    #[must_use]
    pub const fn read(&self, residue: u8) -> u8 {
        if self.st.driving {
            self.st.drive
        } else {
            residue
        }
    }

    /// The byte the cartridge drives, if it drives.
    #[must_use]
    pub const fn drive(&self) -> Option<u8> {
        if self.st.driving {
            Some(self.st.drive)
        } else {
            None
        }
    }

    /// The resolved byte of the cycle: completes a blocked read (header section 5.4 and 4.4).
    pub fn data(&mut self, pin_address: u16, data_read: bool, byte: u8) {
        if self.st.read_state == READ_WAITING
            && data_read
            && self.queue.is_empty()
            && pin_address & 0x1fff == self.st.read_addr
        {
            let e = i128::from(self.at) * self.arm_hz();
            self.st.read_byte = byte;
            self.st.read_state = READ_DONE;
            self.st.offset = e - self.st.core;
            self.st.block = BLOCK_NONE;
            self.dirty = true;
            self.sync();
        }
    }

    fn consume(&mut self, e: i128, address: u16) {
        let Some(head) = self.queue.front() else {
            return;
        };
        if address & head.mask != head.address {
            return;
        }
        if head.stamp + self.st.offset > e {
            self.st.late = self.st.late.wrapping_add(1);
            self.dirty = true;
            return;
        }
        self.queue.pop_front();
        self.st.offset = e - head.stamp;
        if head.release {
            self.st.driving = false;
        } else {
            self.st.driving = true;
            self.st.drive = head.value;
        }
        if self.st.block == BLOCK_QUEUE && self.queue.len() < BACKPRESSURE {
            self.st.block = BLOCK_NONE;
        }
        self.dirty = true;
    }

    fn run_arm(&mut self, e: i128) {
        if self.st.fault.is_some() || self.st.h == 0 {
            return;
        }
        let cycle = self.cycle_units();
        if self.arm_time() >= e + SKIP_LEAD * cycle {
            return;
        }
        let goal = e + RUN_LEAD * cycle;
        let hz = i128::from(self.st.h);
        while self.queue.len() < BACKPRESSURE
            && self.arm_time() < goal
            && self.st.block != BLOCK_READ
            && self.st.fault.is_none()
        {
            self.st.block = BLOCK_NONE;
            if !self.st.in_call && !self.begin_call() {
                break;
            }
            let mut memory = Memory {
                text: &self.link.text,
                rodata: &self.link.rodata,
                tables: &self.tables,
                data: &mut self.data,
                stack: &mut self.stack,
                queue: &mut self.queue,
                st: &mut self.st,
                cause: None,
            };
            let result = self.cpu.step(&mut memory);
            let cause = memory.cause.take();
            self.dirty = true;
            match result {
                Ok(cycles) => {
                    self.st.core += i128::from(cycles) * hz;
                    if self.cpu.registers()[15] == RETURN_SENTINEL & !1 {
                        self.returned();
                    }
                }
                Err(Stop::Blocked) => break,
                Err(stop) => {
                    self.fail(cause.unwrap_or_else(|| FaultCause::of(stop)));
                    break;
                }
            }
        }
    }

    /// The call ended: next function, or a fault when `elf_main` returned.
    fn returned(&mut self) {
        self.st.in_call = false;
        if self.st.stage as usize >= self.link.init.len() {
            self.fail(FaultCause::ReturnedFromMain);
        } else {
            self.st.stage += 1;
        }
    }

    /// Sets the registers of the call `stage` names. False when a fault stopped the Arm.
    fn begin_call(&mut self) -> bool {
        loop {
            let stage = self.st.stage as usize;
            let (target, sp, r0) = if let Some(&pointer) = self.link.init.get(stage) {
                if pointer == 0 {
                    self.st.stage += 1;
                    continue;
                }
                (pointer, STACK_TOP, 0)
            } else {
                let sp = STACK_TOP - ARGUMENT_BYTES;
                self.write_arguments(sp);
                (self.link.entry, sp, sp)
            };
            if target & 1 == 0 {
                self.fail(FaultCause::InvalidState { target });
                return false;
            }
            self.cpu.set_register(0, r0);
            self.cpu.set_register(13, sp);
            self.cpu.set_register(14, RETURN_SENTINEL);
            self.cpu.set_register(15, target & !1);
            self.st.in_call = true;
            self.dirty = true;
            return true;
        }
    }

    /// The argument block of `elf_main` (header section 4.1).
    fn write_arguments(&mut self, sp: u32) {
        let words = [video_type(self.st.h), self.options.hertz(), 0, 0, 0, 0];
        let mut bytes = [0_u8; ARGUMENT_BYTES as usize];
        for (chunk, word) in bytes.chunks_exact_mut(4).zip(words) {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        assert!(self.stack.write((sp - STACK_BASE) as usize, &bytes));
    }

    /// Stops the Arm for good: releases the bus, empties the queue, records the fault.
    pub(super) fn fail(&mut self, cause: FaultCause) {
        self.st.fault = Some(Fault {
            cause,
            pc: self.cpu.registers()[15],
            registers: *self.cpu.registers(),
        });
        self.st.driving = false;
        self.st.block = BLOCK_NONE;
        self.st.read_state = READ_IDLE;
        self.queue.clear();
        self.dirty = true;
    }

    /// A debugger's view.
    #[must_use]
    pub fn debug(&self) -> ElfDebug {
        let preinit = self.link.preinit;
        let at = self.st.stage as usize;
        let stage = if self.st.fault.is_some() {
            Stage::Faulted
        } else if at >= self.link.init.len() {
            Stage::Main
        } else if at < preinit {
            Stage::PreInit(at)
        } else {
            Stage::Init(at - preinit)
        };
        ElfDebug {
            registers: *self.cpu.registers(),
            xpsr: self.cpu.xpsr(),
            stage,
            fault: self.st.fault,
            queue_len: self.queue.len(),
            queue_head: self.queue.front(),
            driving: self.st.driving,
            drive_byte: self.st.drive,
            ignored_writes: self.st.ignored,
            late_cycles: self.st.late,
            arm_cycles: self.cpu.cycles(),
        }
    }

    /// A byte of the program's address space, with no side effect.
    #[must_use]
    pub fn memory(&self, address: u32) -> Option<u8> {
        let slice = |base: u32, bytes: &[u8]| {
            let offset = address.checked_sub(base)? as usize;
            bytes.get(offset).copied()
        };
        match address {
            STUB_BASE..=0x1fff => Some(if address & 1 == 0 { 0x70 } else { 0x47 }),
            STACK_BASE..STACK_TOP => self.stack.get((address - STACK_BASE) as usize),
            load::TEXT_BASE..=0x001f_ffff => slice(load::TEXT_BASE, &self.link.text),
            load::DATA_BASE..=0x002f_ffff => self.data.get((address - load::DATA_BASE) as usize),
            load::RODATA_BASE..=0x003f_ffff => slice(load::RODATA_BASE, &self.link.rodata),
            TABLE_BASE..=0x0040_0fff => slice(TABLE_BASE, &self.tables),
            _ => None,
        }
    }

    /// Arm time minus bus time at the last examined cycle, in units (debug and tests).
    #[must_use]
    pub fn arm_time_units(&self) -> i128 {
        self.arm_time()
    }

    /// Core time in units (debug and tests).
    #[must_use]
    pub const fn core_time_units(&self) -> i128 {
        self.st.core
    }

    /// Offset in units (debug and tests).
    #[must_use]
    pub const fn offset_units(&self) -> i128 {
        self.st.offset
    }

    // The savestate image -------------------------------------------------------------------

    /// Writes the serialised state into its block when it changed.
    pub(super) fn sync(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let mut w = Writer::new();
        w.u8(STATE_VERSION);
        let s = self.cpu.state();
        for r in s.r {
            w.u32(r);
        }
        w.u32(s.apsr);
        w.u8(s.itstate);
        w.u32(s.psp);
        w.u32(s.primask);
        w.u32(s.basepri);
        w.u32(s.faultmask);
        w.u32(s.control);
        w.u8(u8::from(s.excl_valid));
        w.u32(s.excl_addr);
        w.u8(s.last_load);
        w.u64(s.cycles);
        let t = &self.st;
        w.i128(t.core);
        w.i128(t.offset);
        w.u64(t.h);
        w.u64(t.rem_core);
        w.u64(t.rem_offset);
        w.u32(self.queue.head);
        w.u32(self.queue.len);
        w.u16(t.next);
        w.u8(u8::from(t.driving));
        w.u8(t.drive);
        w.u32(t.stage);
        w.u8(u8::from(t.in_call));
        w.u8(t.block);
        w.u8(t.read_state);
        w.u16(t.read_addr);
        w.u8(t.read_byte);
        w.u8(u8::from(t.read_nop));
        w.u64(t.rng);
        w.u32(t.ignored);
        w.u32(t.late);
        match t.fault {
            None => {
                w.u8(0);
                w.skip(1 + 4 + 1 + 4 + 64);
            }
            Some(fault) => {
                let (code, arg, small) = fault.cause.code();
                w.u8(1);
                w.u8(code);
                w.u32(arg);
                w.u8(small);
                w.u32(fault.pc);
                for r in fault.registers {
                    w.u32(r);
                }
            }
        }
        assert!(self.state.write(0, &w.buf));
    }

    /// Restores the live state from the blocks, which the framework restored first.
    pub fn restore(&mut self) {
        if !self.decode() {
            self.fail(FaultCause::CorruptState);
        }
        // The tables follow the tick rate.
        self.tables = build_tables(video_type(self.st.h));
        self.dirty = true;
        self.sync();
    }

    fn decode(&mut self) -> bool {
        let mut r = Reader::new(self.state.bytes());
        if r.u8() != STATE_VERSION {
            return false;
        }
        let mut s = State::reset();
        for reg in &mut s.r {
            *reg = r.u32();
        }
        s.apsr = r.u32();
        s.itstate = r.u8();
        s.psp = r.u32();
        s.primask = r.u32();
        s.basepri = r.u32();
        s.faultmask = r.u32();
        s.control = r.u32();
        s.excl_valid = r.u8() != 0;
        s.excl_addr = r.u32();
        s.last_load = r.u8();
        s.cycles = r.u64();
        if self.cpu.restore(&s).is_err() {
            return false;
        }
        let mut t = self.st;
        t.core = r.i128();
        t.offset = r.i128();
        t.h = r.u64();
        t.rem_core = r.u64();
        t.rem_offset = r.u64();
        let head = r.u32();
        let len = r.u32();
        t.next = r.u16();
        t.driving = r.u8() != 0;
        t.drive = r.u8();
        t.stage = r.u32();
        t.in_call = r.u8() != 0;
        t.block = r.u8();
        t.read_state = r.u8();
        t.read_addr = r.u16();
        t.read_byte = r.u8();
        t.read_nop = r.u8() != 0;
        t.rng = r.u64();
        t.ignored = r.u32();
        t.late = r.u32();
        let present = r.u8();
        let code = r.u8();
        let arg = r.u32();
        let small = r.u8();
        let pc = r.u32();
        let mut registers = [0; 16];
        for reg in &mut registers {
            *reg = r.u32();
        }
        t.fault = if present == 0 {
            None
        } else {
            let Some(cause) = FaultCause::from_code(code, arg, small) else {
                return false;
            };
            Some(Fault {
                cause,
                pc,
                registers,
            })
        };
        let ok = (head as usize) < super::queue::CAPACITY
            && (len as usize) <= super::queue::CAPACITY
            && t.next < 0x2000
            && t.stage as usize <= self.link.init.len()
            && t.block <= BLOCK_READ
            && t.read_state <= READ_DONE
            && t.read_addr < 0x2000
            && present <= 1
            && (t.fault.is_none() || t.stage as usize <= self.link.init.len());
        if !ok {
            return false;
        }
        self.queue.head = head;
        self.queue.len = len;
        self.st = t;
        true
    }

    /// The program counters of the pre-init functions, for the debugger.
    #[must_use]
    pub fn init_functions(&self) -> &[u32] {
        &self.link.init
    }
}

/// 0 NTSC, 1 PAL or SECAM, from the tick rate (header section 4.1 and section 9, note 2).
pub(super) const fn video_type(ticks_per_second: u64) -> u32 {
    match ticks_per_second {
        159_610_272 | 160_312_500 => 1,
        _ => 0,
    }
}

/// `ColorLookup` and `ReverseByte` (header section 4.4, note 10).
pub(super) fn build_tables(video: u32) -> Box<[u8]> {
    const NTSC: [u8; 16] = [0, 2, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 2, 2];
    const PAL: [u8; 16] = [0, 2, 2, 4, 6, 8, 10, 12, 13, 11, 9, 7, 5, 3, 2, 2];
    let map = if video == 1 { PAL } else { NTSC };
    let mut table = alloc::vec![0_u8; PAGE];
    for i in 0..=255_u8 {
        table[usize::from(i)] = map[usize::from(i >> 4)] << 4 | (i & 15);
        table[0x200 + usize::from(i)] = i.reverse_bits();
    }
    table.into_boxed_slice()
}

struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    fn new() -> Self {
        Self {
            buf: Vec::with_capacity(STATE_LEN),
        }
    }
    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn i128(&mut self, v: i128) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn skip(&mut self, n: usize) {
        self.buf.resize(self.buf.len() + n, 0);
    }
}

struct Reader<'a> {
    buf: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, at: 0 }
    }
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let mut out = [0; N];
        if let Some(src) = self.buf.get(self.at..self.at + N) {
            out.copy_from_slice(src);
        }
        self.at += N;
        out
    }
    fn u8(&mut self) -> u8 {
        self.take::<1>()[0]
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take())
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }
    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take())
    }
    fn i128(&mut self) -> i128 {
        i128::from_le_bytes(self.take())
    }
}

#[cfg(test)]
impl Runtime {
    /// Drops the console-side start-up so that a test sees only the program's own entries.
    pub(super) fn bare(&mut self) {
        self.queue.clear();
        self.st.next = 0x1000;
        self.st.driving = false;
        self.dirty = true;
    }
}
