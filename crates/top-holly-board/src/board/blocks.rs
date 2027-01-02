// SPDX-License-Identifier: MPL-2.0
//! The SH-4 of the board in cached blocks (`docs/process/FAST-PATHS.md`,
//! Proved).
//!
//! # Model
//!
//! [`HollyBoard::part_cpu_free`] runs the processor one part at a time, and the
//! scheduler of the cabinet looks for work after each. [`HollyBoard::run_blocks`]
//! gives the same result for a run of linked blocks (`top_sh7750::play`) that
//! ends before the next event. The scheduler calls it where it would call the
//! other, with the clocks left to that event, and runs one part when it returns
//! `None`. Main RAM is read and written without the bus, and every other access
//! goes to the same [`FreeExternal`](super::free::FreeExternal) as in a part, at
//! the tick of its part.
//!
//! # Guards
//!
//! 1. **Event and cut boundary.** An instruction that starts in a block ends all
//!    its parts before the limit. The longest has [`BOUNDARY_GUARD_CYCLES`]
//!    parts, a delayed branch with two accesses in its slot, so a pass stops
//!    that many clocks, less one, before the limit. A part always follows a
//!    pass, and the board at a cut is the same as without blocks. With an
//!    interrupt to accept, asleep or between two parts there is no pass.
//! 2. **Work for the scheduler.** A pass ends with the instruction that reaches
//!    a device or an on-chip register, or that raises an exception, and
//!    [`BlockPass::touched`] gives the tick of that access. Requests, DMA and the
//!    next event can have changed only there ([`super::free`]).
//!    For an exception on an access it is the start of the step, a few clocks
//!    before the access. That is enough, because the access reached nothing: no
//!    request is new, and an event that has a time keeps it.
//! 3. **Free reads.** The three device reads of [`super::free`] leave everything
//!    as it was and do not end a pass. They stay free in the whole pass, because
//!    it ends before the next event.
//! 4. **Two accesses in one instruction.** The scheduler works between the two
//!    parts. So a block ends before such an instruction when one of its
//!    addresses can reach a device (`Sh4FastBlockExecutor::exact_access_pairs`),
//!    and the parts run one by one.
//! 5. **Code that changes.** A block is a copy of memory. The engine sees what
//!    the processor writes in a pass. Everything else that writes main RAM goes
//!    on a list ([`Written`]): the parts outside a pass, Maple, the DMA of Holly
//!    and of the SH-4. A loaded state, a reset, mutable access from outside
//!    (debugger, rewind, patch) and a write to the boot window put all of memory
//!    on it. The next pass takes the list first and drops the blocks that it
//!    names. The boot window is a source of blocks only while
//!    [`BoardEndpoints::boot_reads_array`] holds and the G1 bus is free, and a
//!    flash changes its contents only after a write and before it holds again.
//! 6. **Address translation.** A block is found by program counter, mode and
//!    physical address, and stays inside one page of the smallest size. So a
//!    change of the MMU by a part outside a pass cannot bring back a block of
//!    another page.
//!
//! # Between two blocks
//!
//! The blocks of a pass are linked (`Sh4FastBlockExecutor::linked`), a promise
//! that the board has nothing to do between two of them. This is all that the
//! cabinet and the board do after a part, and why a pass can leave it out:
//!
//! 1. *Run the event that is due.* None is: the pass ends before the next one
//!    (guard 1).
//! 2. *Bring up the free clocks, and with them the interrupt lines.* Only an
//!    access that touches needs them, and it brings them up itself. The lines
//!    follow at the end of the pass, which is that access (guard 2).
//! 3. *Serve requests, start and go on with DMA, drive the pins of the EEPROM,
//!    compute the next event.* All of it depends on registers of a device or of
//!    the chip, and only an access that touches changes those (guard 2).
//! 4. *Accept an interrupt.* There was none to accept at the start, and the
//!    lines stay. A new `SR` can let one in, and the engine ends the run there.
//! 5. *Sleep.* A block ends before `SLEEP`, and the parts run it.
//! 6. *Drop the blocks on the list of guard 5.* In a pass the list grows by a
//!    store that goes through the bus, which the engine has seen itself, or in
//!    an access that touches.
//!
//! `FastMemoryBus::needs_board` is "touched", so an access ends the run also
//! where the memory policy calls the address memory. That is the boot window
//! when a read of it is not free.
//!
//! The blocks and the list are not in a state. Without a [`HollyBlockRunner`]
//! nothing here runs, and the list only notes that something changed.
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §§2–4, 7
//! - `docs/adr/0076-execution-profiles-and-downgrade.md` §§3, 7
//! - `crates/top-machine-dc/src/play.rs` and `play/blocks.rs`, the same loop for
//!   the Dreamcast.

use core::num::NonZeroU64;

use top_block::{BlockBudget, BlockExit, BlockScheduler, BlockStepOutcome};
use top_holly::bus_dma::Channel;
use top_holly::poll;
use top_sh7750::chip::{BURST, External, Owed};
use top_sh7750::play::{
    CodeMemoryPolicy, FastMemTable, FastMemoryBus, FastRegionKind, Sh4PlayConfig, Sh4PlayEngine,
};
use top_time::Time;

use super::free::{FreeClocks, FreeExternal, plain};
use super::{HollyBoard, boot_content};
use crate::endpoints::BoardEndpoints;
use crate::map::{PHYSICAL_MASK, Target, decode};
use crate::profile::BoardProfile;

/// Start of the main RAM window, which holds the RAM several times.
const AREA3_RAM_START: u32 = 0x0C00_0000;
/// Exclusive end of the main RAM window.
const AREA3_RAM_END: u32 = 0x1000_0000;

/// Backing slot for main RAM inside [`FastMemTable`].
const SLOT_MAIN_RAM: u8 = 0;

/// Parts of the longest step: a delayed branch, its slot, and two accesses.
pub const BOUNDARY_GUARD_CYCLES: u64 = 4;

/// Maximum core clocks of one pass.
const DEFAULT_MAX_BLOCK_CYCLES: u64 = 4096;

/// Maximum instructions of one pass.
const DEFAULT_MAX_BLOCK_INSNS: u32 = 4096;

/// Spans that [`Written`] keeps apart.
const SPANS: usize = 8;

/// Main RAM that something other than a block wrote since the last pass.
#[derive(Debug)]
pub(super) struct Written {
    /// Everything can have changed, and the spans say nothing.
    all: bool,
    count: usize,
    /// Offset in main RAM and length.
    spans: [(u32, u32); SPANS],
}

impl Written {
    pub(super) const EVERYTHING: Self = Self {
        all: true,
        count: 0,
        spans: [(0, 0); SPANS],
    };

    /// `length` bytes at `at` changed.
    pub(super) fn record(&mut self, at: u32, length: usize) {
        if self.all {
            return;
        }
        let Ok(length) = u32::try_from(length) else {
            return self.record_all();
        };
        if let Some((start, before)) = self.spans[..self.count].last_mut()
            && start.checked_add(*before) == Some(at)
            && let Some(both) = before.checked_add(length)
        {
            *before = both;
        } else if let Some(span) = self.spans.get_mut(self.count) {
            *span = (at, length);
            self.count += 1;
        } else {
            self.all = true;
        }
    }

    pub(super) const fn record_all(&mut self) {
        self.all = true;
    }

    fn take(&mut self) -> Self {
        core::mem::replace(
            self,
            Self {
                all: false,
                count: 0,
                spans: [(0, 0); SPANS],
            },
        )
    }
}

/// What the block engine may do at an address of the board.
#[derive(Clone, Copy, Debug)]
struct HollyPlayMemoryPolicy<'a> {
    profile: &'a BoardProfile,
    /// The boot window is plain memory, and the G1 bus is free.
    boot_is_memory: bool,
}

const fn in_main_ram(phys: u32) -> bool {
    AREA3_RAM_START <= phys && phys < AREA3_RAM_END
}

impl CodeMemoryPolicy for HollyPlayMemoryPolicy<'_> {
    #[inline]
    fn is_executable(&self, phys_addr: u32) -> bool {
        in_main_ram(phys_addr & PHYSICAL_MASK)
            || self.boot_is_memory && matches!(decode(phys_addr, self.profile), Target::Boot(_))
    }

    #[inline]
    fn is_mmio(&self, phys_addr: u32) -> bool {
        !in_main_ram(phys_addr & PHYSICAL_MASK) && !plain(phys_addr, self.profile)
    }

    #[inline]
    fn is_free_read(&self, phys_addr: u32) -> bool {
        match decode(phys_addr, self.profile) {
            Target::Boot(_) => self.boot_is_memory,
            Target::SystemBus(at) => poll::system_bus(at),
            Target::GraphicsCore(at) => poll::graphics_core(at),
            _ => false,
        }
    }

    #[inline]
    fn canonical_phys(&self, phys_addr: u32) -> u32 {
        let phys = phys_addr & PHYSICAL_MASK;
        if in_main_ram(phys) {
            AREA3_RAM_START | (phys & self.profile.main_ram_mask())
        } else {
            phys
        }
    }
}

/// Main RAM of `profile` in all its images, readable, writable and executable.
/// Everything else goes to the bus.
fn holly_fast_mem_table(profile: &BoardProfile) -> FastMemTable {
    let mut table = FastMemTable::new();
    let _ = table.register(
        SLOT_MAIN_RAM,
        FastRegionKind::ReadWrite,
        AREA3_RAM_START,
        AREA3_RAM_END,
        profile.main_ram_len,
        true,
    );
    table
}

/// The host's half of a block run: engine, blocks and memory table. None of it
/// is machine state, and losing it at any time costs only speed. It stays with
/// one board, which keeps the list of what changed.
#[derive(Debug)]
pub struct HollyBlockRunner {
    engine: Sh4PlayEngine,
    table: FastMemTable,
    profile: BoardProfile,
}

impl HollyBlockRunner {
    /// A runner for boards of `profile`. It starts without blocks.
    #[must_use]
    pub fn new(profile: BoardProfile) -> Self {
        Self {
            engine: Sh4PlayEngine::new(Sh4PlayConfig::new()),
            table: holly_fast_mem_table(&profile),
            profile,
        }
    }

    /// Counters of the engine.
    #[must_use]
    pub const fn engine(&self) -> &Sh4PlayEngine {
        &self.engine
    }

    /// Drops the blocks of memory that changed since the last pass.
    fn follow(&mut self, written: &Written, policy: &HollyPlayMemoryPolicy<'_>) {
        if written.all {
            let _ = self.engine.invalidate_all();
            return;
        }
        for &(at, length) in &written.spans[..written.count] {
            let _ = self
                .engine
                .notify_dma_write_with_policy(AREA3_RAM_START + at, length, policy);
        }
    }
}

/// What a pass of [`HollyBoard::run_blocks`] did.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockPass {
    /// Core clocks from the time of [`HollyBoard::move_to`] to the next step.
    pub cycles: u64,
    /// The tick of an access after which requests, DMA and the next event may
    /// have changed, like [`super::FreePart::touched`]. For an exception, the
    /// start of its step.
    pub touched: Option<u64>,
}

/// The board as a block sees it.
struct HollyFastBus<'a, 'c, 't, E: BoardEndpoints> {
    external: FreeExternal<'a, 'c, E>,
    table: &'t FastMemTable,
    boot_is_memory: bool,
    block_start_tick: u64,
    core: u64,
    cycle_offset: u64,
    part_offset: u64,
}

impl<E: BoardEndpoints> HollyFastBus<'_, '_, '_, E> {
    /// The board gets the tick of the part that makes the access.
    #[inline]
    fn sync_now(&mut self) -> &mut Self {
        let now = self.block_start_tick + (self.cycle_offset + self.part_offset) * self.core;
        // An access that reached a device settled the clocks at its tick, and
        // no other one may follow in the same pass.
        debug_assert!(!self.external.touched || self.external.bus.now == now);
        self.external.bus.now = now;
        self
    }

    #[inline]
    fn main_ram<const N: usize>(&self, phys: u32) -> Option<[u8; N]> {
        #[allow(clippy::cast_possible_truncation)]
        let hit = self.table.lookup(phys, N as u32)?;
        self.external
            .bus
            .mem
            .main_ram
            .bytes()
            .get(hit.offset..hit.offset + N)?
            .try_into()
            .ok()
    }

    /// The engine notes the write itself, so it does not go on the list.
    #[inline]
    fn set_main_ram(&mut self, phys: u32, data: &[u8]) -> bool {
        #[allow(clippy::cast_possible_truncation)]
        let Some(hit) = self.table.lookup(phys, data.len() as u32) else {
            return false;
        };
        self.external.bus.mem.main_ram.write(hit.offset, data)
    }
}

impl<E: BoardEndpoints> External for HollyFastBus<'_, '_, '_, E> {
    fn read8(&mut self, address: u32) -> u8 {
        self.sync_now().external.read8(address)
    }

    fn read16(&mut self, address: u32) -> u16 {
        self.sync_now().external.read16(address)
    }

    fn fetch16(&mut self, address: u32) -> u16 {
        self.sync_now().external.fetch16(address)
    }

    fn fetch_cached16(&mut self, address: u32) -> u16 {
        self.sync_now().external.fetch_cached16(address)
    }

    fn read_cached8(&mut self, address: u32) -> u8 {
        self.sync_now().external.read_cached8(address)
    }

    fn read_cached16(&mut self, address: u32) -> u16 {
        self.sync_now().external.read_cached16(address)
    }

    fn read_cached32(&mut self, address: u32) -> u32 {
        self.sync_now().external.read_cached32(address)
    }

    fn peek16(&self, address: u32) -> Option<u16> {
        if let Some(word) = self.fast_fetch16(address) {
            return Some(word);
        }
        match decode(address, &self.external.bus.profile) {
            Target::Boot(at) if self.boot_is_memory => Some(u16::from_le_bytes(boot_content(
                at,
                &*self.external.endpoints,
            ))),
            _ => None,
        }
    }

    fn set_block_cycle_offset(&mut self, cycles: u64) {
        self.cycle_offset = cycles;
    }

    fn read32(&mut self, address: u32) -> u32 {
        self.sync_now().external.read32(address)
    }

    fn read_burst(&mut self, address: u32) -> [u8; BURST] {
        self.sync_now().external.read_burst(address)
    }

    fn write8(&mut self, address: u32, value: u8) {
        self.sync_now().external.write8(address, value);
    }

    fn write16(&mut self, address: u32, value: u16) {
        self.sync_now().external.write16(address, value);
    }

    fn write32(&mut self, address: u32, value: u32) {
        self.sync_now().external.write32(address, value);
    }

    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        self.sync_now().external.write_burst(address, data);
    }

    fn device_write(&mut self, channel: usize, data: &[u8]) {
        self.sync_now().external.device_write(channel, data);
    }

    fn owed(&mut self) -> Owed {
        self.sync_now().external.owed()
    }
}

impl<E: BoardEndpoints> FastMemoryBus for HollyFastBus<'_, '_, '_, E> {
    #[inline]
    fn fast_read8(&self, phys: u32) -> Option<u8> {
        self.main_ram(phys).map(u8::from_le_bytes)
    }

    #[inline]
    fn fast_read16(&self, phys: u32) -> Option<u16> {
        self.main_ram(phys).map(u16::from_le_bytes)
    }

    #[inline]
    fn fast_read32(&self, phys: u32) -> Option<u32> {
        self.main_ram(phys).map(u32::from_le_bytes)
    }

    /// The word at the lower address is the high half.
    #[inline]
    fn fast_read64(&self, phys: u32) -> Option<u64> {
        self.main_ram(phys)
            .map(|bytes| u64::from_le_bytes(bytes).rotate_left(32))
    }

    #[inline]
    fn fast_fetch16(&self, phys: u32) -> Option<u16> {
        self.fast_read16(phys)
    }

    #[inline]
    fn fast_write8(&mut self, phys: u32, value: u8) -> bool {
        self.set_main_ram(phys, &[value])
    }

    #[inline]
    fn fast_write16(&mut self, phys: u32, value: u16) -> bool {
        self.set_main_ram(phys, &value.to_le_bytes())
    }

    #[inline]
    fn fast_write32(&mut self, phys: u32, value: u32) -> bool {
        self.set_main_ram(phys, &value.to_le_bytes())
    }

    #[inline]
    fn fast_write64(&mut self, phys: u32, value: u64) -> bool {
        self.set_main_ram(phys, &value.rotate_left(32).to_le_bytes())
    }

    #[inline]
    fn fast_write_burst(&mut self, phys: u32, data: &[u8; BURST]) -> bool {
        self.set_main_ram(phys, data)
    }

    #[inline]
    fn set_access_part_offset(&mut self, part_cycles: u64) {
        self.part_offset = part_cycles;
    }

    #[inline]
    fn needs_board(&self) -> bool {
        self.external.touched
    }
}

impl HollyBoard {
    /// Runs the SH-4 from the time of [`Self::move_to`] in cached blocks, like
    /// [`Self::part_cpu_free`] over and over, and `available` core clocks at
    /// most. Nothing may be due before they are over, and the interrupt lines
    /// must be up to date.
    ///
    /// Returns `None`, with nothing done, when the processor has to go on with
    /// a part. Any of the free clocks can be behind after a pass.
    pub fn run_blocks<E: BoardEndpoints>(
        &mut self,
        runner: &mut HollyBlockRunner,
        endpoints: &mut E,
        free: FreeClocks<'_>,
        available: u64,
    ) -> Option<BlockPass> {
        let clocks = self.bus.profile.clocks;
        let core = NonZeroU64::new(clocks.core_ticks)?;
        if available <= BOUNDARY_GUARD_CYCLES
            || self.sh4.cpu.mid_step()
            || self.sh4.cpu.asleep()
            || self.sh4.has_acceptable_interrupt()
        {
            return None;
        }

        let profile = runner.profile;
        let policy = HollyPlayMemoryPolicy {
            profile: &profile,
            boot_is_memory: endpoints.boot_reads_array() && !self.bus.bus_dma.busy(Channel::Drive),
        };
        runner.follow(&self.bus.mem.written.take(), &policy);

        let start = self.bus.now;
        let safe_cycles = (available - (BOUNDARY_GUARD_CYCLES - 1)).min(DEFAULT_MAX_BLOCK_CYCLES);
        let mut budget = BlockBudget::new(
            Time {
                domain: clocks.domain,
                edge: start,
            },
            core,
            safe_cycles,
            DEFAULT_MAX_BLOCK_INSNS,
        );
        budget.allow_idle_collapse = runner.engine.config().allow_idle_collapse;

        let mut bus = HollyFastBus {
            external: FreeExternal::new(&mut self.bus, endpoints, free),
            table: &runner.table,
            boot_is_memory: policy.boot_is_memory,
            block_start_tick: start,
            core: core.get(),
            cycle_offset: 0,
            part_offset: 0,
        };
        let mut executor = runner
            .engine
            .bind_fast(&mut self.sh4, &mut bus, policy)
            .linked()
            .exact_access_pairs();
        let outcome = step(&mut executor, budget);
        let touched = bus.external.finish();

        if outcome.cycles_consumed == 0 {
            debug_assert!(!touched);
            self.bus.now = start;
            return None;
        }
        let touched = if touched {
            // Nothing follows the access that reached a device.
            Some(self.bus.now)
        } else if matches!(outcome.exit, BlockExit::Exception { .. }) {
            let step = u64::from(self.sh4.cpu.clocks().max(1)).min(outcome.cycles_consumed);
            Some(start + (outcome.cycles_consumed - step) * core.get())
        } else {
            None
        };
        if let Some(tick) = touched {
            self.bus.now = tick;
            self.sync_lines(endpoints);
        }
        Some(BlockPass {
            cycles: outcome.cycles_consumed,
            touched,
        })
    }
}

/// One step of `top_block::BlockDriver`, without its exact fallback: that one
/// runs an instruction whole, and this board runs the parts.
fn step<S: BlockScheduler<Error = core::convert::Infallible>>(
    executor: &mut S,
    budget: BlockBudget,
) -> BlockStepOutcome {
    let key = executor.current_key();
    if let Some(reason) = executor.forced_fallback_reason(key, 0) {
        return BlockStepOutcome::fallback(key, budget, reason);
    }
    if budget.allow_idle_collapse
        && let Some(hint) = executor.detect_idle_loop(key, budget)
    {
        let skipped = hint.collapse_cycles_within(budget.max_cycles, budget.max_instructions);
        if skipped > 0 {
            let Ok(outcome) = executor.advance_idle(hint, skipped, budget);
            return outcome;
        }
    }
    let Ok(outcome) = executor.execute_block(key, budget);
    outcome
}
