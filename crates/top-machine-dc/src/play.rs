// SPDX-License-Identifier: MPL-2.0
//! Dreamcast Play execution path: concrete [`DcPlayMemoryPolicy`], direct-RAM
//! [`DcFastBus`], DMA-coherent event dispatch, and [`DcPlayRunner`] (`PERF-04`).
//!
//! # Model replaced and guards (`docs/process/FAST-PATHS.md`)
//!
//! This module is a **Proved** fast path derived directly from Exact
//! [`crate::Machine::run_until`], [`crate::Machine::part`], and
//! [`crate::console::Console`]:
//!
//! - **Dreamcast memory policy ([`DcPlayMemoryPolicy`]):** Whitelists only
//!   Area 3 main RAM (`0x0C00_0000..=0x0FFF_FFFF`, 16 MiB mirrored 4×) and
//!   Area 0 Boot ROM (`0x0000_0000..=0x001F_FFFF`, ONLY while G1 drive DMA is
//!   idle) as executable and non-MMIO. All Holly, PVR2, TA FIFO/YUV/Texture,
//!   VRAM, G1/G2, AICA registers/RTC/Sound RAM, Flash ROM, Maple, Modem,
//!   Expansion, unmapped, and Area 7 windows are strictly fail-safe
//!   (`is_executable = false`, `is_mmio = true`), routing to the slow
//!   [`Console`] bus and terminating blocks with `BlockExit::DeviceSync`.
//! - **Direct-RAM fast page table ([`DcFastBus`]):** Maps Area 3 main RAM
//!   (`ReadWrite`, preserving ADR-0071 `MemBlock` 4 KiB dirty-page stamps) and
//!   Boot ROM (`ReadOnly` when G1 drive DMA is idle) through
//!   [`top_sh7750::FastMemTable`] with zero per-access `Console::reach`,
//!   `Board::*`, `map::decode`, or `Memory::lend` overhead. `PREF @Rn` Store
//!   Queue 32-byte bursts targeting Area 3 execute as a single direct 32-byte
//!   copy into main RAM, while Area 4 TA FIFO (`0x1000_0000`), YUV, and VRAM
//!   bursts forward cleanly through [`External::write_burst`] and trigger
//!   `DeviceSync`. When [`FastMemoryConfig::enabled`] is `false`, `DcFastBus`
//!   installs an empty table and disables `peek16`, guaranteeing zero
//!   direct-RAM table hits (`FAST-PATHS.md` rule 4).
//! - **Single-machine cache ownership:** [`DcPlayRunner`] owns its [`Machine`]
//!   (or [`Synced<Machine>`] via [`DcMachineSlot`]) directly, making it
//!   impossible to execute cached blocks compiled for one `Machine` instance
//!   against another without relying on non-deterministic host pointers.
//!   Replacing the owned machine or performing arbitrary `&mut Machine` edits
//!   through [`DcPlayRunner::with_machine_mut`] unconditionally flushes the
//!   transient block cache and code-page bitmap.
//! - **Event & cut boundary guard (ADR-0095 §2.2, §2.6):** Play blocks run
//!   only while strictly more than [`BOUNDARY_GUARD_CYCLES`] (4 core clocks,
//!   exceeding the maximum 4-part SH-4 step) remain before `min(target, due)`,
//!   with no mid-step continuation, no acceptable interrupt, no sleep state,
//!   and no SH-4 instruction traffic recording. Every boundary, cut, sleep,
//!   interrupt, and mid-step continuation runs through Exact
//!   [`Sh4PlayEngine::step_part_with_policy`] so savestate cuts, `mid_step()`
//!   resumptions, `TAS.B` `holds_bus()`, and `top_state` hashes stay 100%
//!   bit-identical to Exact [`Machine`].
//! - **DMA coherence:** Every Holly bus DMA (G1/G2/PVR2), Maple reply/timeout,
//!   and SH-4 DMAC write notifies [`Sh4PlayEngine::notify_dma_write_with_policy`]
//!   using the live `drive_dma_busy` policy (or `invalidate_all` for Area 7/P4
//!   DMAC writes or resets).
//! - **Master off-switch:** [`DcPlayRunner::disabled`] or
//!   [`FastMemoryConfig::disabled`] disables Play blocks or direct RAM cleanly.
//!
//! # Savestate and determinism invariants (ADR-0095 §3.4)
//!
//! [`DcPlayRunner`] holds its block cache and code-page bitmap as transient
//! runtime state outside [`Machine`]. Zero fields are added to `Machine`,
//! `Scalars`, or `schemas/dc.lock`. Call [`DcPlayRunner::on_state_restore`]
//! whenever a savestate or rewind checkpoint is loaded.
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §§2–4
//! - `docs/process/FAST-PATHS.md`
//! - `crates/top-dc/src/map.rs` (`decode`, physical address map)
//! - `crates/top-machine-dc/src/machine.rs` (`Machine::run_inner`, `Machine::part`)
//! - `crates/top-machine-dc/src/console.rs` (`Console::reach`, `External for Console`)
//! - `crates/top-machine-dc/src/events.rs` (`Console::events_with_dma`)

pub mod census;

use alloc::vec::Vec;
use core::num::NonZeroU64;

use top_block::{BlockBudget, BlockDriver, BlockExit, FallbackReason};
use top_bus::av::FrameSink;
use top_dc::map;
use top_dc::traffic::Instruction;
use top_disc::{LidAction, LidError};
use top_holly::bus_dma::Channel;
use top_maple::{ControllerCondition, VmuButtons};
use top_sh7750::chip::{BURST, External, Owed};
use top_sh7750::play::{
    CodeMemoryPolicy, FastMemTable, FastMemoryBus, FastMemoryConfig, FastMemoryStats,
    FastRegionKind, Sh4PlayConfig, Sh4PlayEngine, Sh4PlayStats,
};
use top_sh7750::{Event, Sh7750};
use top_state::{HashCache, Scratch, StateError, StateHash, Synced, hash};
use top_time::{DcTimebase, Time};

use crate::console::Console;
use crate::machine::{Caller, Halt, Machine, VmuError, VmuMount};
use crate::schedule::CORE;

/// Start of Dreamcast Area 3 main RAM (16 MiB mirrored 4× across
/// `0x0C00_0000..=0x0FFF_FFFF`).
pub const AREA3_RAM_START: u32 = 0x0C00_0000;
/// Exclusive end of Dreamcast Area 3 main RAM window.
pub const AREA3_RAM_END: u32 = 0x1000_0000;

/// Start of Dreamcast Area 0 Boot ROM (2 MiB).
pub const BOOT_ROM_START: u32 = 0x0000_0000;
/// Exclusive end of Dreamcast Area 0 Boot ROM.
pub const BOOT_ROM_END: u32 = map::BOOT_ROM_LEN;

/// Backing slot for Dreamcast 16 MiB Main RAM inside [`FastMemTable`].
const SLOT_MAIN_RAM: u8 = 0;
/// Backing slot for Dreamcast 2 MiB Boot ROM inside [`FastMemTable`].
const SLOT_BOOT_ROM: u8 = 1;

/// Maximum SH-4 core clocks reserved before `min(target, due)` so every
/// instruction retired inside a Play block finishes all of its parts (at most
/// 4 parts for a delayed branch + 2-access slot) strictly before an event or
/// savestate cut, leaving exact boundary cuts to `Machine::part`.
const BOUNDARY_GUARD_CYCLES: u64 = 4;

/// Non-zero SH-4 core clock period in Dreamcast domain ticks.
const CORE_NZ: NonZeroU64 = match NonZeroU64::new(CORE) {
    Some(v) => v,
    None => unreachable!(),
};

/// Default maximum core cycles executed per [`BlockDriver::step`] invocation.
const DEFAULT_MAX_BLOCK_CYCLES: u64 = 4096;

/// Default maximum instructions retired per [`BlockDriver::step`] invocation.
const DEFAULT_MAX_BLOCK_INSNS: u32 = 4096;

/// Canonicalises a 29-bit Dreamcast physical address so all four 16 MiB Area 3
/// mirrors (`0x0C00_0000..=0x0FFF_FFFF`) fold onto `0x0C00_0000..=0x0CFF_FFFF`.
#[inline]
#[must_use]
pub const fn dc_canonical_phys(phys_addr: u32) -> u32 {
    let phys = phys_addr & map::PHYSICAL_MASK;
    if phys >= AREA3_RAM_START && phys < AREA3_RAM_END {
        AREA3_RAM_START | (phys & (map::MAIN_RAM_LEN - 1))
    } else {
        phys
    }
}

/// Concrete Dreamcast [`CodeMemoryPolicy`] for SH-4 Play block execution.
///
/// Strictly fail-safe: only Area 3 main RAM (`0x0C00_0000..=0x0FFF_FFFF`) and
/// Area 0 Boot ROM (`0x0000_0000..=0x001F_FFFF`, while G1 drive DMA is idle)
/// are marked executable and non-MMIO. Every Holly, PVR2, TA FIFO, VRAM, G1,
/// G2, AICA, Maple, Flash, Modem, Expansion, unmapped, and Area 7 address is
/// treated as non-executable observable MMIO (`DeviceSync`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DcPlayMemoryPolicy {
    /// True while Holly's G1 GD-ROM DMA channel is busy (which gates Boot ROM
    /// reads with `G1_ROM_FLASH_ACCESS_DURING_DMA` and returns `0`).
    pub drive_dma_busy: bool,
}

impl DcPlayMemoryPolicy {
    /// Creates a policy reflecting the current G1 drive DMA state.
    #[must_use]
    pub const fn new(drive_dma_busy: bool) -> Self {
        Self { drive_dma_busy }
    }

    /// Creates a policy for normal execution with G1 drive DMA idle.
    #[must_use]
    pub const fn idle() -> Self {
        Self {
            drive_dma_busy: false,
        }
    }
}

impl CodeMemoryPolicy for DcPlayMemoryPolicy {
    #[inline]
    fn is_executable(&self, phys_addr: u32) -> bool {
        let phys = phys_addr & map::PHYSICAL_MASK;
        if (AREA3_RAM_START..AREA3_RAM_END).contains(&phys) {
            return true;
        }
        if phys < BOOT_ROM_END {
            return !self.drive_dma_busy;
        }
        false
    }

    #[inline]
    fn is_mmio(&self, phys_addr: u32) -> bool {
        let phys = phys_addr & map::PHYSICAL_MASK;
        if (AREA3_RAM_START..AREA3_RAM_END).contains(&phys) {
            return false;
        }
        if phys < BOOT_ROM_END {
            return self.drive_dma_busy;
        }
        true
    }

    #[inline]
    fn canonical_phys(&self, phys_addr: u32) -> u32 {
        dc_canonical_phys(phys_addr)
    }
}

/// Builds Dreamcast's [`FastMemTable`] for the given G1 drive DMA state.
///
/// - Slot 0 (`SLOT_MAIN_RAM`): Area 3 `0x0C00_0000..0x1000_0000` (16 MiB RAM,
///   4× mirrored, `ReadWrite`, executable).
/// - Slot 1 (`SLOT_BOOT_ROM`): Area 0 `0x0000_0000..0x0020_0000` (2 MiB ROM,
///   `ReadOnly`, executable), registered ONLY when `!drive_dma_busy`.
/// - All MMIO, VRAM, TA FIFO/YUV/Texture, AICA Sound RAM, Flash, Expansion,
///   and Area 7 addresses remain unmapped (`SLOW_SLOT`) and route cleanly to
///   [`Console`].
#[must_use]
pub fn dc_fast_mem_table(drive_dma_busy: bool) -> FastMemTable {
    let mut table = FastMemTable::new();
    let _ = table.register(
        SLOT_MAIN_RAM,
        FastRegionKind::ReadWrite,
        AREA3_RAM_START,
        AREA3_RAM_END,
        map::MAIN_RAM_LEN,
        true,
    );
    if !drive_dma_busy {
        let _ = table.register(
            SLOT_BOOT_ROM,
            FastRegionKind::ReadOnly,
            BOOT_ROM_START,
            BOOT_ROM_END,
            map::BOOT_ROM_LEN,
            true,
        );
    }
    table
}

/// Borrowing [`FastMemoryBus`] adapter over Dreamcast's [`Console`].
///
/// Fast-path hits in Area 3 main RAM and Boot ROM (when `!drive_dma_busy` and
/// `fast_mem_enabled`) bypass `Console::reach`, `Board::*`, `map::decode`, and
/// `Memory::lend` completely, while preserving ADR-0071 `MemBlock` 4 KiB
/// dirty-page stamps on writes. When `fast_mem_enabled` is `false`, the fast
/// table is empty and `peek16` returns `None`, honouring the master off-switch
/// (`FAST-PATHS.md` rule 4). Slow-path MMIO, P4 register, VRAM, and Area 4 TA
/// FIFO accesses synchronise `console.now` to the exact SH-4 part tick before
/// delegating to [`Console`].
pub struct DcFastBus<'a> {
    console: &'a mut Console,
    table: FastMemTable,
    fast_mem_enabled: bool,
    block_start_tick: u64,
    cycle_offset: u64,
    part_offset: u64,
}

impl<'a> DcFastBus<'a> {
    /// Creates a new fast-bus view over `console` starting at
    /// `block_start_tick`.
    ///
    /// When `fast_mem_enabled` is `false`, installs an empty [`FastMemTable`]
    /// and disables `peek16` so zero direct-RAM table accesses occur.
    #[must_use]
    pub fn new(
        console: &'a mut Console,
        block_start_tick: u64,
        table: FastMemTable,
        fast_mem_enabled: bool,
    ) -> Self {
        Self {
            console,
            table: if fast_mem_enabled {
                table
            } else {
                FastMemTable::new()
            },
            fast_mem_enabled,
            block_start_tick,
            cycle_offset: 0,
            part_offset: 0,
        }
    }

    #[inline]
    fn sync_now(&mut self) {
        self.console.now = self
            .block_start_tick
            .saturating_add((self.cycle_offset.saturating_add(self.part_offset)) * CORE);
    }

    #[inline]
    fn slice_for_slot(&self, slot: u8) -> Option<&[u8]> {
        match slot {
            SLOT_MAIN_RAM => Some(self.console.memory.main.bytes()),
            SLOT_BOOT_ROM => Some(&self.console.memory.boot),
            _ => None,
        }
    }
}

impl External for DcFastBus<'_> {
    fn read8(&mut self, address: u32) -> u8 {
        self.sync_now();
        self.console.read8(address)
    }

    fn read16(&mut self, address: u32) -> u16 {
        self.sync_now();
        self.console.read16(address)
    }

    fn fetch16(&mut self, address: u32) -> u16 {
        self.sync_now();
        self.console.fetch16(address)
    }

    fn peek16(&self, address: u32) -> Option<u16> {
        if !self.fast_mem_enabled {
            return None;
        }
        self.fast_fetch16(address)
    }

    fn set_block_cycle_offset(&mut self, cycles: u64) {
        self.cycle_offset = cycles;
    }

    fn read32(&mut self, address: u32) -> u32 {
        self.sync_now();
        self.console.read32(address)
    }

    fn read_burst(&mut self, address: u32) -> [u8; BURST] {
        self.sync_now();
        self.console.read_burst(address)
    }

    fn write8(&mut self, address: u32, value: u8) {
        self.sync_now();
        self.console.write8(address, value);
    }

    fn write16(&mut self, address: u32, value: u16) {
        self.sync_now();
        self.console.write16(address, value);
    }

    fn write32(&mut self, address: u32, value: u32) {
        self.sync_now();
        self.console.write32(address, value);
    }

    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        self.sync_now();
        self.console.write_burst(address, data);
    }

    fn device_write(&mut self, channel: usize, data: &[u8]) {
        self.sync_now();
        self.console.device_write(channel, data);
    }

    fn device_read(&mut self, channel: usize, data: &mut [u8]) {
        self.sync_now();
        self.console.device_read(channel, data);
    }

    fn scif_sent(&mut self, byte: u8) {
        self.console.scif_sent(byte);
    }

    fn sci_sent(&mut self, byte: u8, multiprocessor: bool) {
        self.console.sci_sent(byte, multiprocessor);
    }

    fn owed(&mut self) -> Owed {
        self.sync_now();
        self.console.owed()
    }
}

impl FastMemoryBus for DcFastBus<'_> {
    #[inline]
    fn fast_read8(&self, phys: u32) -> Option<u8> {
        let hit = self.table.lookup(phys, 1)?;
        self.slice_for_slot(hit.slot)?.get(hit.offset).copied()
    }

    #[inline]
    fn fast_read16(&self, phys: u32) -> Option<u16> {
        let hit = self.table.lookup(phys, 2)?;
        let bytes = self
            .slice_for_slot(hit.slot)?
            .get(hit.offset..hit.offset + 2)?;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    #[inline]
    fn fast_read32(&self, phys: u32) -> Option<u32> {
        let hit = self.table.lookup(phys, 4)?;
        let bytes = self
            .slice_for_slot(hit.slot)?
            .get(hit.offset..hit.offset + 4)?;
        Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    #[inline]
    fn fast_read64(&self, phys: u32) -> Option<u64> {
        let hit = self.table.lookup(phys, 8)?;
        let bytes = self
            .slice_for_slot(hit.slot)?
            .get(hit.offset..hit.offset + 8)?;
        let high = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let low = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        Some((u64::from(high) << 32) | u64::from(low))
    }

    #[inline]
    fn fast_fetch16(&self, phys: u32) -> Option<u16> {
        let hit = self.table.lookup(phys, 2)?;
        if !hit.executable {
            return None;
        }
        let bytes = self
            .slice_for_slot(hit.slot)?
            .get(hit.offset..hit.offset + 2)?;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    #[inline]
    fn fast_write8(&mut self, phys: u32, value: u8) -> bool {
        let Some(hit) = self.table.lookup(phys, 1) else {
            return false;
        };
        if hit.kind != FastRegionKind::ReadWrite || hit.slot != SLOT_MAIN_RAM {
            return false;
        }
        self.console.memory.main.set(hit.offset, value)
    }

    #[inline]
    fn fast_write16(&mut self, phys: u32, value: u16) -> bool {
        let Some(hit) = self.table.lookup(phys, 2) else {
            return false;
        };
        if hit.kind != FastRegionKind::ReadWrite || hit.slot != SLOT_MAIN_RAM {
            return false;
        }
        self.console
            .memory
            .main
            .write(hit.offset, &value.to_le_bytes())
    }

    #[inline]
    fn fast_write32(&mut self, phys: u32, value: u32) -> bool {
        let Some(hit) = self.table.lookup(phys, 4) else {
            return false;
        };
        if hit.kind != FastRegionKind::ReadWrite || hit.slot != SLOT_MAIN_RAM {
            return false;
        }
        self.console
            .memory
            .main
            .write(hit.offset, &value.to_le_bytes())
    }

    #[inline]
    fn fast_write64(&mut self, phys: u32, value: u64) -> bool {
        let Some(hit) = self.table.lookup(phys, 8) else {
            return false;
        };
        if hit.kind != FastRegionKind::ReadWrite || hit.slot != SLOT_MAIN_RAM {
            return false;
        }
        #[allow(clippy::cast_possible_truncation)]
        let high = (value >> 32) as u32;
        #[allow(clippy::cast_possible_truncation)]
        let low = value as u32;
        let mut buf = [0_u8; 8];
        buf[..4].copy_from_slice(&high.to_le_bytes());
        buf[4..].copy_from_slice(&low.to_le_bytes());
        self.console.memory.main.write(hit.offset, &buf)
    }

    #[inline]
    fn fast_write_burst(&mut self, phys: u32, data: &[u8; BURST]) -> bool {
        #[allow(clippy::cast_possible_truncation)]
        let Some(hit) = self.table.lookup(phys, BURST as u32) else {
            return false;
        };
        if hit.kind != FastRegionKind::ReadWrite || hit.slot != SLOT_MAIN_RAM {
            return false;
        }
        self.console.memory.main.write(hit.offset, data)
    }

    #[inline]
    fn set_access_part_offset(&mut self, part_cycles: u64) {
        self.part_offset = part_cycles;
    }
}

/// Owned container holding a single [`Machine`] instance bound to one
/// [`DcPlayRunner`] so cached compiled blocks can never cross machine
/// instances.
pub trait DcMachineSlot {
    /// Borrows the bound [`Machine`].
    fn machine(&self) -> &Machine;
    /// Mutably borrows the bound [`Machine`].
    fn machine_mut(&mut self) -> &mut Machine;
}

impl DcMachineSlot for Machine {
    #[inline]
    fn machine(&self) -> &Machine {
        self
    }

    #[inline]
    fn machine_mut(&mut self) -> &mut Machine {
        self
    }
}

impl DcMachineSlot for Synced<Machine> {
    #[inline]
    fn machine(&self) -> &Machine {
        &self.sys
    }

    #[inline]
    fn machine_mut(&mut self) -> &mut Machine {
        &mut self.sys
    }
}

/// Summary of one [`DcPlayRunner::run_with_trace`] interval (transient, never
/// serialised).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DcPlayRunSummary {
    /// Number of Play block steps executed during this interval.
    pub play_block_steps: u64,
    /// Number of Exact boundary/interrupt/sleep part steps executed.
    pub exact_part_steps: u64,
    /// `true` if any Play block step fell back to Exact.
    pub fell_back_to_exact: bool,
    /// Distinct fallback reasons observed in execution order.
    pub fallback_reasons: Vec<FallbackReason>,
    /// Total SH-4 core cycles skipped via proved idle-loop collapse.
    pub idle_cycles_skipped: u64,
    /// Total `BlockExit::DeviceSync` exits observed.
    pub device_sync_exits: u64,
}

/// Transient Dreamcast Play execution runner bound to a single owned
/// [`Machine`] (or [`Synced<Machine>`]), joining [`Sh4PlayEngine`],
/// [`BlockDriver`], [`DcPlayMemoryPolicy`], and [`DcFastBus`].
///
/// Owning the machine slot makes it impossible to execute blocks compiled for
/// one `Machine` instance against another without relying on non-deterministic
/// host pointer addresses. All block-cache and code-page-bitmap state remains
/// strictly outside [`Machine`] and `top-state` (`schemas/dc.lock` untouched).
pub struct DcPlayRunner<M: DcMachineSlot = Machine> {
    owner: M,
    engine: Sh4PlayEngine,
    census_arm: Option<alloc::boxed::Box<top_aica::AicaArmPlayEngine>>,
    driver: BlockDriver,
    table_idle: FastMemTable,
    table_drive_dma: FastMemTable,
    max_block_cycles: u64,
    max_block_insns: u32,
}

impl<M: DcMachineSlot> DcPlayRunner<M> {
    /// Creates a new Dreamcast Play runner bound exclusively to `owner` with
    /// explicit [`Sh4PlayConfig`].
    #[must_use]
    pub fn new(owner: M, config: Sh4PlayConfig) -> Self {
        Self {
            owner,
            engine: Sh4PlayEngine::new(config),
            census_arm: None,
            driver: BlockDriver::new(),
            table_idle: dc_fast_mem_table(false),
            table_drive_dma: dc_fast_mem_table(true),
            max_block_cycles: DEFAULT_MAX_BLOCK_CYCLES,
            max_block_insns: DEFAULT_MAX_BLOCK_INSNS,
        }
    }

    /// Creates a runner bound to `owner` with default enabled SH-4 Play +
    /// fast-memory settings.
    #[must_use]
    pub fn with_defaults(owner: M) -> Self {
        Self::new(owner, Sh4PlayConfig::new())
    }

    /// Creates a runner bound to `owner` with Play and fast-memory switched off
    /// (`FAST-PATHS.md` rule 4).
    #[must_use]
    pub fn disabled(owner: M) -> Self {
        Self::new(owner, Sh4PlayConfig::disabled())
    }

    /// Borrows the bound [`Machine`].
    #[must_use]
    pub fn machine(&self) -> &Machine {
        self.owner.machine()
    }

    /// Borrows the owned machine container (`Machine` or `Synced<Machine>`).
    #[must_use]
    pub const fn owner(&self) -> &M {
        &self.owner
    }

    /// Consumes this runner and returns the owned machine container, dropping
    /// all transient Play cache state.
    #[must_use]
    pub fn into_owner(self) -> M {
        self.owner
    }

    /// Replaces the owned machine container with `next`, unconditionally
    /// flushing all transient cached blocks and epochs so blocks compiled for
    /// the previous machine can never run on `next`.
    pub fn replace_owner(&mut self, next: M) -> M {
        self.engine.on_state_restore();
        core::mem::replace(&mut self.owner, next)
    }

    /// Flushes the transient block cache and then runs an arbitrary mutation
    /// `f` on the owned [`Machine`], ensuring cached blocks cannot survive even
    /// if `f` panics and unwinds.
    pub fn with_machine_mut<R>(&mut self, f: impl FnOnce(&mut Machine) -> R) -> R {
        self.engine.on_state_restore();
        f(self.owner.machine_mut())
    }

    /// Plugs or updates a controller on `port` (`0..4`) without invalidating
    /// cached blocks.
    pub fn set_controller(&mut self, port: usize, input: Option<ControllerCondition>) {
        self.owner.machine_mut().set_controller(port, input);
    }

    /// Attaches, replaces, or detaches a Visual Memory Unit without
    /// invalidating cached SH-4 blocks.
    ///
    /// # Errors
    /// Propagates [`VmuError`] from [`Machine::set_vmu`].
    pub fn set_vmu(
        &mut self,
        port: usize,
        socket: usize,
        mount: VmuMount<'_>,
    ) -> Result<(), VmuError> {
        self.owner.machine_mut().set_vmu(port, socket, mount)
    }

    /// Updates docked Visual Memory Unit buttons without invalidating cached
    /// SH-4 blocks.
    pub fn set_vmu_buttons(&mut self, port: usize, socket: usize, buttons: VmuButtons) -> bool {
        self.owner
            .machine_mut()
            .set_vmu_buttons(port, socket, buttons)
    }

    /// Moves the drive lid or swaps discs without invalidating cached SH-4
    /// blocks.
    ///
    /// # Errors
    /// Propagates [`LidError`] from [`Machine::move_lid`].
    pub fn move_lid(&mut self, action: LidAction) -> Result<(), LidError> {
        self.owner.machine_mut().move_lid(action)
    }

    /// Borrows the underlying [`Sh4PlayEngine`].
    #[must_use]
    pub const fn engine(&self) -> &Sh4PlayEngine {
        &self.engine
    }

    /// Mutably borrows the underlying [`Sh4PlayEngine`].
    pub fn engine_mut(&mut self) -> &mut Sh4PlayEngine {
        &mut self.engine
    }

    /// Returns cumulative SH-4 Play block execution and invalidation telemetry.
    #[must_use]
    pub const fn stats(&self) -> Sh4PlayStats {
        self.engine.stats()
    }

    /// Returns cumulative direct-RAM, Store Queue, and code-page bitmap stats.
    #[must_use]
    pub const fn fast_mem_stats(&self) -> FastMemoryStats {
        self.engine.fast_mem_stats()
    }

    /// Switches Play block execution on or off (`FAST-PATHS.md` rule 4).
    pub const fn set_enabled(&mut self, enabled: bool) {
        self.engine.set_enabled(enabled);
    }

    /// Updates the direct-RAM / Store Queue fast-memory configuration.
    pub const fn set_fast_memory_config(&mut self, cfg: FastMemoryConfig) {
        self.engine.set_fast_memory_config(cfg);
    }

    /// Arms or clears a deterministic forced guard-failure fallback
    /// (ADR-0095 §4.4).
    pub const fn set_forced_fallback(&mut self, reason: Option<FallbackReason>) {
        self.engine.set_forced_fallback(reason);
    }

    /// Drops all transient cached blocks and epochs on reset.
    pub fn reset(&mut self) {
        self.engine.reset();
    }

    /// Drops all transient cached blocks and epochs after loading a savestate
    /// or rewind checkpoint (ADR-0095 §3.4).
    pub fn on_state_restore(&mut self) {
        self.engine.on_state_restore();
    }

    /// Notifies the block cache of an external DMA write to physical address
    /// `[phys_addr, phys_addr + byte_len)`, canonicalising Area 3 mirrors under
    /// the machine's live G1 drive DMA state.
    pub fn notify_dma_write(&mut self, phys_addr: u32, byte_len: u32) -> usize {
        if byte_len == 0 {
            return 0;
        }
        let phys = phys_addr & map::PHYSICAL_MASK;
        if (phys >> 26) & 7 == 7 || phys_addr >= 0xE000_0000 {
            self.engine.invalidate_all()
        } else {
            let drive_dma_busy = self
                .owner
                .machine()
                .console
                .board
                .bus_dma
                .busy(Channel::Drive);
            let policy = DcPlayMemoryPolicy::new(drive_dma_busy);
            self.engine
                .notify_dma_write_with_policy(phys, byte_len, &policy)
        }
    }

    /// Runs the bound machine to `target` using the Play block engine and
    /// direct-RAM / Store Queue fast memory path.
    ///
    /// # Errors
    /// Propagates [`Halt`] identically to [`Machine::run_until`].
    pub fn run_until(&mut self, target: Time) -> Result<(), Halt> {
        self.run(target, &mut (), &mut ())
    }

    /// Runs the bound machine to `target` with `sink` and `caller`.
    ///
    /// # Errors
    /// Propagates [`Halt`] identically to [`Machine::run`].
    pub fn run(
        &mut self,
        target: Time,
        sink: &mut impl FrameSink,
        caller: &mut impl Caller,
    ) -> Result<(), Halt> {
        self.run_with_trace(target, sink, caller).map(|_| ())
    }

    /// Runs the bound machine to `target` and returns a [`DcPlayRunSummary`]
    /// for lockstep verification and diagnostics.
    ///
    /// # Errors
    /// Propagates [`Halt`] identically to [`Machine::run`].
    pub fn run_with_trace(
        &mut self,
        target: Time,
        sink: &mut impl FrameSink,
        caller: &mut impl Caller,
    ) -> Result<DcPlayRunSummary, Halt> {
        self.run_blocks(target, sink, caller, &mut |_, _, _, _, _| None)
    }

    #[allow(clippy::too_many_lines)]
    fn run_blocks(
        &mut self,
        target: Time,
        sink: &mut impl FrameSink,
        caller: &mut impl Caller,
        native: &mut impl FnMut(
            &mut BlockDriver,
            &mut Sh7750,
            &mut DcFastBus<'_>,
            DcPlayMemoryPolicy,
            BlockBudget,
        ) -> Option<top_block::ScheduledStep>,
    ) -> Result<DcPlayRunSummary, Halt> {
        if !DcTimebase.is_live(target) {
            return Err(Halt::Horizon);
        }
        let target = Machine::normalize(target.edge);
        let mut summary = DcPlayRunSummary::default();

        {
            let machine = self.owner.machine_mut();
            machine.console.pending.wanted = sink.wants_pixels();
            machine.console.aux_audio.clear();
            machine.console.aux_collect = machine.console.retain_aux && machine.console.has_vmu();
        }

        let mut result = Ok(());
        while self.owner.machine().next < target && result.is_ok() {
            let start = self.owner.machine().next;
            if start >= DcTimebase::HORIZON {
                result = Err(Halt::Horizon);
                break;
            }
            if self.owner.machine().due <= start {
                result = self.events_to_notifying(start, caller);
                if result.is_err() {
                    break;
                }
            }

            let can_play_info = {
                let machine = self.owner.machine();
                let limit = target.min(machine.due);
                let avail_cycles = limit.saturating_sub(machine.next) / CORE;
                let traffic_sh4 = machine.console.board.traffic.sh4.capacity() != 0;
                let can_play = avail_cycles > BOUNDARY_GUARD_CYCLES
                    && !machine.chip.cpu.mid_step()
                    && !machine.chip.cpu.asleep()
                    && !machine.chip.has_acceptable_interrupt()
                    && !traffic_sh4;
                (can_play, avail_cycles)
            };

            if can_play_info.0 {
                let avail_cycles = can_play_info.1;
                let safe_cycles =
                    (avail_cycles - (BOUNDARY_GUARD_CYCLES - 1)).min(self.max_block_cycles);
                let machine = self.owner.machine_mut();
                let mut budget = BlockBudget::new(
                    Time::dc(machine.next),
                    CORE_NZ,
                    safe_cycles,
                    self.max_block_insns,
                );
                budget.allow_idle_collapse = self.engine.config().allow_idle_collapse;

                let drive_dma_busy = machine.console.board.bus_dma.busy(Channel::Drive);
                let fast_mem_enabled = self.engine.fast_memory_config().enabled;
                let policy = DcPlayMemoryPolicy::new(drive_dma_busy);
                let table = if drive_dma_busy {
                    self.table_drive_dma
                } else {
                    self.table_idle
                };

                let scheduled = {
                    let mut bus =
                        DcFastBus::new(&mut machine.console, machine.next, table, fast_mem_enabled);
                    if let Some(step) = native(
                        &mut self.driver,
                        &mut machine.chip,
                        &mut bus,
                        policy,
                        budget,
                    ) {
                        step
                    } else {
                        let mut executor =
                            self.engine.bind_fast(&mut machine.chip, &mut bus, policy);
                        match self.driver.step(&mut executor, budget) {
                            Ok(step) => step,
                            Err(err) => {
                                let _ = err;
                                unreachable!("SH-4 Play block scheduler contract violated");
                            }
                        }
                    }
                };

                let outcome = scheduled.outcome;
                if scheduled.fell_back_to_exact {
                    summary.fell_back_to_exact = true;
                    if let Some(reason) = scheduled.fallback_reason {
                        summary.fallback_reasons.push(reason);
                    }
                }
                if let BlockExit::IdleWait { cycles_skipped } = outcome.exit {
                    summary.idle_cycles_skipped =
                        summary.idle_cycles_skipped.saturating_add(cycles_skipped);
                }
                if matches!(outcome.exit, BlockExit::DeviceSync { .. }) {
                    summary.device_sync_exits = summary.device_sync_exits.saturating_add(1);
                }

                if outcome.cycles_consumed > 0 {
                    summary.play_block_steps = summary.play_block_steps.saturating_add(1);
                    let end_tick = machine.next + outcome.cycles_consumed * CORE;
                    machine.next = end_tick;
                    machine.step = end_tick - machine.clocks();
                    let needs_refresh = machine.console.touched
                        || matches!(outcome.exit, BlockExit::DeviceSync { .. });
                    if needs_refresh && machine.refresh_for_caller(caller) {
                        self.engine.reset();
                    }
                    caller.step(machine.next);
                    if !machine.console.pending.is_empty() {
                        machine.console.deliver(sink);
                    }
                    continue;
                }
                // `cycles_consumed == 0` (e.g. unimplemented instruction or
                // tight single-step budget): fall through to Exact `part`.
            }

            result = self.exact_part_step(target, caller);
            if result.is_ok() {
                summary.exact_part_steps = summary.exact_part_steps.saturating_add(1);
                caller.step(self.owner.machine().next);
            }
            let machine = self.owner.machine_mut();
            if !machine.console.pending.is_empty() {
                machine.console.deliver(sink);
            }
        }

        if result.is_ok() {
            if let Some(last) = target.checked_sub(1) {
                result = self.events_to_notifying(last, caller);
            }
        }

        let machine = self.owner.machine_mut();
        let end = match result {
            Ok(()) => target,
            Err(Halt::Media(_)) => machine.before_event().edge,
            Err(_) => machine.next,
        };
        machine.console.sound_to(end);
        machine.console.deliver(sink);
        if machine.console.has_vmu() {
            machine.console.advance_vmus(end);
        }
        machine.cut = machine.cut.max(end);
        machine.console.aux_collect = false;
        if result.is_err() || !machine.console.retain_aux {
            machine.console.aux_audio.clear();
        }
        machine.console.pending.wanted = false;
        result.map(|()| summary)
    }

    fn events_to_notifying(&mut self, tick: u64, caller: &impl Caller) -> Result<(), Halt> {
        let engine = &mut self.engine;
        let machine = self.owner.machine_mut();
        let mut did_reset = false;
        let res = machine.events_to_for_caller(
            tick,
            caller,
            self.census_arm.as_deref_mut(),
            &mut |addr, len, drive_dma_busy| {
                let phys = addr & map::PHYSICAL_MASK;
                if (phys >> 26) & 7 == 7 || addr >= 0xE000_0000 {
                    let _ = engine.invalidate_all();
                } else {
                    let policy = DcPlayMemoryPolicy::new(drive_dma_busy);
                    let _ = engine.notify_dma_write_with_policy(phys, len, &policy);
                }
            },
            &mut || {
                did_reset = true;
            },
        );
        if did_reset {
            self.engine.reset();
        }
        res
    }

    fn exact_part_step(&mut self, target: u64, caller: &impl Caller) -> Result<(), Halt> {
        let start = self.owner.machine().next;
        if start >= DcTimebase::HORIZON {
            return Err(Halt::Horizon);
        }
        if self.owner.machine().due <= start {
            self.events_to_notifying(start, caller)?;
        }
        let machine = self.owner.machine_mut();
        if !machine.chip.cpu.mid_step() {
            machine.step = start;
            if machine.chip.interrupt().is_some() {
                machine.next = start + machine.clocks();
                return Ok(());
            }
            if machine.chip.cpu.asleep() {
                machine.next = Machine::normalize(machine.due).min(target);
                return Ok(());
            }
        }
        machine.console.now = start;
        let drive_dma_busy = machine.console.board.bus_dma.busy(Channel::Drive);
        let policy = DcPlayMemoryPolicy::new(drive_dma_busy);
        let (event, issued) =
            self.engine
                .step_part_with_policy(&mut machine.chip, &mut machine.console, &policy);
        match event {
            None => machine.next = start + CORE,
            Some(Event::Unimplemented(op)) => return Err(Halt::Unimplemented(op)),
            Some(_) => machine.next = start.max(machine.step + machine.clocks()),
        }
        if let Some((pc, word)) = issued {
            machine.console.board.traffic.sh4.record(|| Instruction {
                tick: start,
                pc,
                opcode: u32::from(word),
            });
        }
        if machine.console.touched && machine.refresh_for_caller(caller) {
            self.engine.reset();
        }
        Ok(())
    }
}

impl DcPlayRunner<Machine> {
    /// Consumes this runner and returns the owned [`Machine`].
    #[must_use]
    pub fn into_machine(self) -> Machine {
        self.owner
    }
}

impl DcPlayRunner<Synced<Machine>> {
    /// Updates the [`Synced`] cut marker without altering guest state or
    /// invalidating cached blocks.
    pub fn set_cut(&mut self, cut: Time) {
        self.owner.set_cut(cut);
    }

    /// Computes the canonical `top_state::hash` of the bound [`Synced<Machine>`]
    /// without mutating guest RAM/CPU or invalidating cached blocks.
    ///
    /// # Errors
    /// Propagates [`StateError`] from [`top_state::hash`].
    pub fn hash_state(
        &mut self,
        cache: &mut HashCache,
        scratch: &mut Scratch<Machine>,
    ) -> Result<StateHash, StateError> {
        hash(&mut self.owner, cache, scratch)
    }
}

/// Helper to read `Sh7750` register state for diagnostics (keeps `Sh7750`
/// import live when compiled without tests).
#[allow(dead_code)]
const fn _assert_chip_type(_: &Sh7750) {}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use top_dc::ConsoleProfile;
    use top_disc::DiscSet;
    use top_sh7750::chip::External;
    use top_sh7750::play::{CodeMemoryPolicy, FastMemoryConfig, FastRegionKind, Sh4PlayConfig};
    use top_state::file::PowerOn;
    use top_time::Time;
    use top_time::civil::CivilTime;

    use super::{
        AREA3_RAM_START, BOOT_ROM_START, DcFastBus, DcPlayMemoryPolicy, DcPlayRunner,
        SLOT_BOOT_ROM, SLOT_MAIN_RAM, dc_canonical_phys, dc_fast_mem_table,
    };
    use crate::machine::{Machine, Setup};
    use crate::schedule::CORE;

    #[test]
    fn dc_play_memory_policy_whitelists_ram_and_boot_rom_only() {
        let idle = DcPlayMemoryPolicy::idle();

        // Boot ROM executable and non-MMIO when G1 drive DMA is idle.
        assert!(idle.is_executable(0x0000_0000));
        assert!(idle.is_executable(0x001F_FFFE));
        assert!(!idle.is_mmio(0x0000_0000));
        assert!(!idle.is_mmio(0x001F_FFFE));

        // Area 3 Main RAM + all 4 mirrors executable and non-MMIO.
        for mirror in [0x0C00_0000_u32, 0x0D00_0000, 0x0E00_0000, 0x0F00_0000] {
            assert!(idle.is_executable(mirror));
            assert!(!idle.is_mmio(mirror));
            assert_eq!(dc_canonical_phys(mirror + 0x1234), 0x0C00_1234);
        }

        // Flash, Holly, Maple, GD-ROM, G1/G2, PVR2, AICA, VRAM, TA FIFO, Area 7:
        // strictly non-executable and MMIO (DeviceSync).
        for mmio_addr in [
            0x0020_0000_u32, // Flash
            0x005F_6800,     // Holly SB
            0x005F_6C00,     // Maple
            0x005F_7000,     // GD-ROM
            0x005F_7400,     // G1
            0x005F_7800,     // G2
            0x005F_7C00,     // PVR2 DMA
            0x005F_8000,     // PVR2 Core
            0x0060_0000,     // Modem
            0x0070_0000,     // AICA regs
            0x0071_0000,     // AICA RTC
            0x0080_0000,     // AICA Sound RAM
            0x0400_0000,     // VRAM 64-bit
            0x0500_0000,     // VRAM 32-bit
            0x1000_0000,     // TA Polygon FIFO
            0x1080_0000,     // TA YUV
            0x1100_0000,     // TA Texture
            0x1400_0000,     // Expansion
            0x1F00_0000,     // Area 7
        ] {
            assert!(
                !idle.is_executable(mmio_addr),
                "0x{mmio_addr:08X} must not be executable"
            );
            assert!(idle.is_mmio(mmio_addr), "0x{mmio_addr:08X} must be MMIO");
        }

        // During G1 drive DMA, Boot ROM becomes non-executable and MMIO so
        // `G1_ROM_FLASH_ACCESS_DURING_DMA` is never bypassed.
        let busy = DcPlayMemoryPolicy::new(true);
        assert!(!busy.is_executable(BOOT_ROM_START));
        assert!(busy.is_mmio(BOOT_ROM_START));
        assert!(busy.is_executable(AREA3_RAM_START));
        assert!(!busy.is_mmio(AREA3_RAM_START));
    }

    #[test]
    fn dc_fast_mem_table_maps_area3_and_gates_boot_rom_during_drive_dma() {
        let idle = dc_fast_mem_table(false);
        let ram = idle.lookup(0x0E12_3456, 4).expect("Area 3 mirror hits");
        assert_eq!(ram.slot, SLOT_MAIN_RAM);
        assert_eq!(ram.kind, FastRegionKind::ReadWrite);
        assert_eq!(ram.offset, 0x0012_3456);

        let rom = idle
            .lookup(0x0010_0004, 2)
            .expect("Boot ROM hits when idle");
        assert_eq!(rom.slot, SLOT_BOOT_ROM);
        assert_eq!(rom.kind, FastRegionKind::ReadOnly);
        assert_eq!(rom.offset, 0x0010_0004);

        // Non-RAM windows miss to slow path.
        assert!(idle.lookup(0x005F_8000, 4).is_none());
        assert!(idle.lookup(0x0400_0000, 4).is_none());
        assert!(idle.lookup(0x1000_0000, 32).is_none());
        assert!(idle.lookup(0x1F00_0000, 4).is_none());

        // When G1 drive DMA is busy, Boot ROM is removed from the fast table.
        let busy = dc_fast_mem_table(true);
        assert!(busy.lookup(0x0000_0000, 2).is_none());
        assert!(busy.lookup(0x0C00_0000, 4).is_some());
    }

    #[test]
    fn dc_fast_bus_gates_peek16_when_fast_memory_disabled() {
        let mut boot = vec![0_u8; top_dc::map::BOOT_ROM_LEN as usize];
        boot[0..2].copy_from_slice(&0x0009_u16.to_le_bytes());
        let mut machine = Machine::new(Setup {
            profile: ConsoleProfile::default(),
            boot: boot.into(),
            flash: None,
            discs: DiscSet::default(),
            date: CivilTime::new(0).unwrap(),
            power: PowerOn::default(),
        })
        .unwrap();

        let table = dc_fast_mem_table(false);
        {
            let enabled_bus = DcFastBus::new(&mut machine.console, 0, table, true);
            assert_eq!(enabled_bus.peek16(0x0000_0000), Some(0x0009));
        }
        {
            let disabled_bus = DcFastBus::new(&mut machine.console, 0, table, false);
            assert_eq!(disabled_bus.peek16(0x0000_0000), None);
        }
    }

    #[test]
    fn dc_play_runner_prevents_stale_blocks_across_machines_on_replace() {
        // Machine A Boot ROM: `ADD #1, R0; BRA -2; NOP`
        let mut boot_a = vec![0_u8; top_dc::map::BOOT_ROM_LEN as usize];
        let words_a: [u16; 3] = [0x7001, 0xAFFD, 0x0009];
        for (i, w) in words_a.iter().enumerate() {
            boot_a[i * 2..i * 2 + 2].copy_from_slice(&w.to_le_bytes());
        }
        // Machine B Boot ROM at the exact same PC `0xA000_0000`: `ADD #7, R0; BRA -2; NOP`
        let mut boot_b = vec![0_u8; top_dc::map::BOOT_ROM_LEN as usize];
        let words_b: [u16; 3] = [0x7007, 0xAFFD, 0x0009];
        for (i, w) in words_b.iter().enumerate() {
            boot_b[i * 2..i * 2 + 2].copy_from_slice(&w.to_le_bytes());
        }

        let make_machine = |boot: alloc::vec::Vec<u8>| {
            Machine::new(Setup {
                profile: ConsoleProfile::default(),
                boot: boot.into(),
                flash: None,
                discs: DiscSet::default(),
                date: CivilTime::new(0).unwrap(),
                power: PowerOn::default(),
            })
            .unwrap()
        };

        let mut runner = DcPlayRunner::new(
            make_machine(boot_a),
            Sh4PlayConfig::new().with_fast_memory(FastMemoryConfig::new()),
        );
        runner.run_until(Time::dc(30 * CORE)).unwrap();
        let r0_a = runner.machine().processor().cpu.regs.r[0];
        assert!(r0_a > 0 && r0_a < 20, "Machine A adds #1 per loop: {r0_a}");
        assert!(runner.stats().blocks_compiled > 0);

        // Replacing the owned machine MUST flush cached blocks from Machine A.
        let _old = runner.replace_owner(make_machine(boot_b));
        runner.run_until(Time::dc(30 * CORE)).unwrap();
        let r0_b = runner.machine().processor().cpu.regs.r[0];
        assert_eq!(
            r0_b,
            r0_a * 7,
            "Machine B must execute its own ADD #7 block, not Machine A's cached ADD #1"
        );
    }
}
