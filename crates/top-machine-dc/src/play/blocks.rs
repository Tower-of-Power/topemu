// SPDX-License-Identifier: MPL-2.0
//! The block loop on a borrowed [`Machine`], and the guard that lets the
//! kernel keep the machine while the host keeps the caches.
//!
//! # Model and guard
//!
//! [`DcBlockRunner::run_blocks`] replaces the reference loop of
//! `crate::machine` for one pass. The guards of a single block are in the
//! header of [`super`]. This file adds the guard of the caches between passes.
//!
//! A cached block is a copy of guest memory. Inside a pass every write reaches
//! the invalidation of the engine. Between two passes the kernel owns the
//! machine, and any of these can change memory: a reference pass, the debugger,
//! a state that is loaded, a rewind, the power switch. [`DcBlockRunner::follow`]
//! therefore compares the instance, epoch and cut of the machine with those
//! that the last block pass left. Any difference drops every cached block.
//! A pass that did not reach its target leaves nothing to compare with, so the
//! next one also starts empty.
//!
//! Input at a cut changes none of the three. A controller, a memory unit and
//! the lid write no memory that a block can be built from. The session still
//! clears the caches for a memory unit and the lid ([`DcBlockRunner::clear`]).
//!
//! `MachineAccess::patch_page` also changes none of the three, and it does write
//! memory. The Dreamcast has no caller of it. A future one, such as cheats or a
//! host mirror, must call [`DcBlockRunner::clear`] after the write.
//!
//! A caller other than the session that keeps one runner across
//! `Dc::power_cycle` must call [`DcBlockRunner::clear`] too: the new system
//! starts its epoch at zero again, so the three can match by chance.
//!
//! # Host code
//!
//! [`DcBlockRunner::set_native_blocks`] gives the engine a backend that runs
//! cached blocks as host code (`top_sh7750::play::native`). Without one, or
//! after it failed, the cached interpreter runs every block. Host code belongs
//! to a cached block and leaves with it. Everything above that drops the cached
//! blocks therefore frees all host code too, and nothing of it is in a state.
//!
//! # References
//!
//! - `docs/adr/0095-foundation-b-block-execution-and-lockstep.md` §§3.4, 7
//! - `docs/adr/0076-execution-profiles-and-downgrade.md` §§3, 7
//! - `crates/top-core/src/access.rs` (`HistoryStamp`)

use alloc::boxed::Box;

use top_block::{BlockBudget, BlockDriver, BlockExit, ScheduledStep};
use top_bus::av::FrameSink;
use top_core::HistoryStamp;
use top_dc::map;
use top_dc::traffic::Instruction;
use top_holly::bus_dma::Channel;
use top_sh7750::play::{FastMemTable, NativeBlocks, Sh4PlayConfig, Sh4PlayEngine};
use top_sh7750::{Event, Sh7750};
use top_time::{DcTimebase, Time};

use super::{
    BOUNDARY_GUARD_CYCLES, CORE_NZ, DEFAULT_MAX_BLOCK_CYCLES, DEFAULT_MAX_BLOCK_INSNS, DcFastBus,
    DcPlayMemoryPolicy, DcPlayRunSummary, dc_fast_mem_table,
};
use crate::events::SoundRun;
use crate::machine::{Caller, Halt, Machine};
use crate::schedule::CORE;

/// What identifies the contents of the machine between two passes.
type Seen = (u64, u64, Time);

/// The host's half of a block run: engine, caches and memory tables. None of
/// it is machine state, and losing it at any time costs only speed.
pub struct DcBlockRunner {
    pub(super) engine: Sh4PlayEngine,
    pub(super) census_arm: Option<Box<top_aica::AicaArmPlayEngine>>,
    driver: BlockDriver,
    table_idle: FastMemTable,
    table_drive_dma: FastMemTable,
    max_block_cycles: u64,
    max_block_insns: u32,
    seen: Option<Seen>,
}

impl Default for DcBlockRunner {
    fn default() -> Self {
        Self::new(Sh4PlayConfig::new())
    }
}

impl DcBlockRunner {
    #[must_use]
    pub fn new(config: Sh4PlayConfig) -> Self {
        Self {
            engine: Sh4PlayEngine::new(config),
            census_arm: None,
            driver: BlockDriver::new(),
            table_idle: dc_fast_mem_table(false),
            table_drive_dma: dc_fast_mem_table(true),
            max_block_cycles: DEFAULT_MAX_BLOCK_CYCLES,
            max_block_insns: DEFAULT_MAX_BLOCK_INSNS,
            seen: None,
        }
    }

    /// Counters of the engine since power on.
    #[must_use]
    pub const fn engine(&self) -> &Sh4PlayEngine {
        &self.engine
    }

    /// Runs cached blocks as host code with `backend`, or with `None` leaves
    /// all of them to the cached interpreter. The result is the same, so this
    /// can change between any two passes.
    pub fn set_native_blocks(&mut self, backend: Option<Box<dyn NativeBlocks>>) {
        self.engine.set_native_enabled(backend.is_some());
        self.engine.set_native_blocks(backend);
    }

    /// Drops every cached block and its host code.
    pub fn clear(&mut self) {
        self.engine.on_state_restore();
        self.seen = None;
    }

    /// Takes the machine as it is before a pass. Keeps the caches only if
    /// nothing ran or changed it since [`Self::leave`].
    pub(crate) fn follow(&mut self, stamp: HistoryStamp) {
        if self.seen.take() != Some(seen(stamp)) {
            self.engine.on_state_restore();
        }
    }

    /// Records the machine after a pass that reached its target.
    pub(crate) const fn leave(&mut self, stamp: HistoryStamp) {
        self.seen = Some(seen(stamp));
    }

    /// Runs `machine` to `target` like `Machine::run_with_stop` without a
    /// stop. `native` can take a block before the cached interpreter does.
    ///
    /// # Errors
    /// Returns the same [`Halt`] at the same tick as the reference loop.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn run_blocks(
        &mut self,
        machine: &mut Machine,
        target: Time,
        sink: &mut impl FrameSink,
        caller: &mut impl Caller,
        native: &mut impl FnMut(
            &mut BlockDriver,
            &mut Sh7750,
            &mut DcFastBus<'_>,
            DcPlayMemoryPolicy,
            BlockBudget,
        ) -> Option<ScheduledStep>,
        mut trace: Option<&mut DcPlayRunSummary>,
    ) -> Result<(), Halt> {
        if !DcTimebase.is_live(target) {
            return Err(Halt::Horizon);
        }
        let target = Machine::normalize(target.edge);
        machine.console.pending.wanted = sink.wants_pixels();
        machine.console.aux_audio.clear();
        machine.console.aux_collect = machine.console.retain_aux && machine.console.has_vmu();

        let mut result = Ok(());
        while machine.next < target && result.is_ok() {
            let start = machine.next;
            if start >= DcTimebase::HORIZON {
                result = Err(Halt::Horizon);
                break;
            }
            if machine.due <= start {
                result = self.events_to_notifying(machine, start, caller);
                if result.is_err() {
                    break;
                }
            }

            let can_play_info = {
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
                let mut budget = BlockBudget::new(
                    Time::dc(machine.next),
                    CORE_NZ,
                    safe_cycles,
                    self.max_block_insns,
                );
                budget.allow_idle_collapse = self.engine.config().allow_idle_collapse;

                let drive_dma_busy = machine.console.board.bus_dma.busy(Channel::Drive);
                let fast_mem_enabled = self.engine.fast_memory_config().enabled;
                let policy = DcPlayMemoryPolicy::new(drive_dma_busy)
                    .with_free_polls(machine.console.free_polls());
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
                        let mut executor = self
                            .engine
                            .bind_fast(&mut machine.chip, &mut bus, policy)
                            .linked();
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
                if let Some(trace) = trace.as_deref_mut() {
                    trace.note(&scheduled);
                }

                if outcome.cycles_consumed > 0 {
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
                        machine.console.deliver(sink, caller.renderer());
                    }
                    continue;
                }
                // `cycles_consumed == 0` (e.g. unimplemented instruction or
                // tight single-step budget): fall through to Exact `part`.
            }

            result = self.exact_part_step(machine, target, caller);
            if result.is_ok() {
                if let Some(trace) = trace.as_deref_mut() {
                    trace.exact_part_steps = trace.exact_part_steps.saturating_add(1);
                }
                caller.step(machine.next);
            }
            if !machine.console.pending.is_empty() {
                machine.console.deliver(sink, caller.renderer());
            }
        }

        if result.is_ok() {
            if let Some(last) = target.checked_sub(1) {
                result = self.events_to_notifying(machine, last, caller);
            }
        }

        let end = match result {
            Ok(()) => target,
            Err(Halt::Media(_)) => machine.before_event().edge,
            Err(_) => machine.next,
        };
        machine.console.settle_owed();
        machine.console.sound_to(end);
        machine.console.deliver(sink, caller.renderer());
        if machine.console.has_vmu() {
            machine.console.advance_vmus(end);
        }
        machine.cut = machine.cut.max(end);
        machine.console.aux_collect = false;
        if result.is_err() || !machine.console.retain_aux {
            machine.console.aux_audio.clear();
        }
        machine.console.pending.wanted = false;
        result
    }

    fn events_to_notifying(
        &mut self,
        machine: &mut Machine,
        tick: u64,
        caller: &impl Caller,
    ) -> Result<(), Halt> {
        let engine = &mut self.engine;
        let sound = self
            .census_arm
            .as_deref_mut()
            .map_or(SoundRun::Direct, SoundRun::Census);
        let mut did_reset = false;
        let res = machine.events_to_for_caller(
            tick,
            caller,
            sound,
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

    fn exact_part_step(
        &mut self,
        machine: &mut Machine,
        target: u64,
        caller: &impl Caller,
    ) -> Result<(), Halt> {
        let start = machine.next;
        if start >= DcTimebase::HORIZON {
            return Err(Halt::Horizon);
        }
        if machine.due <= start {
            self.events_to_notifying(machine, start, caller)?;
        }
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

const fn seen(stamp: HistoryStamp) -> Seen {
    (stamp.instance(), stamp.epoch(), stamp.cut())
}
