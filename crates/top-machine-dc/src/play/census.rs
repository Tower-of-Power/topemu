// SPDX-License-Identifier: MPL-2.0
//! Media-free Dreamcast workload for PERF-10. One field is 1/60 second
//! on the board grid. The harness selects two entry points in immutable
//! synthetic boot memory, only between complete steps. Both run with AT on.
//!
//! Model and guards: compare every cut to `Machine::run`, including raw audio
//! and the canonical state. Only the register-only translated loop can use
//! a host block engine. Its code and mappings never change. The RAM/SQ
//! phase uses the DMA-aware cached runner. The ARM image is immutable,
//! with no external writes, reset or trace after setup. Only this fixture
//! opts into ARM blocks. The host renders an independent frozen scene.
//!
//! References: crates/top-machine-dc/src/play.rs:1-74,
//! crates/top-dc/src/sound.rs:1-35, crates/top-sh7750/src/mmu.rs:395-418.

use alloc::{boxed::Box, vec};
use core::num::NonZeroU64;
use top_aica::{
    AicaArmPlayEngine,
    common::{ARM_RESET, MASTER},
};
use top_block::{BlockBudget, BlockDriver, ScheduledStep};
use top_sh7750::{
    Sh7750,
    peripherals::ccn::{MMUCR, MMUCR_AT, MMUCR_URC_SHIFT, PTEH, PTEL, PTEL_D, PTEL_PR, PTEL_V},
    play::FastMemoryStats,
};
use top_state::{HashCache, Scratch, StateHash, Synced};
use top_time::{DcTimebase, Time, civil::CivilTime};

use super::{DcFastBus, DcPlayMemoryPolicy, DcPlayRunner};
use crate::{Halt, Machine, Setup, machine::Caller, schedule::CORE};

pub const FIELD_TICKS: u64 = DcTimebase::TICKS_PER_SECOND / 60;
const MEMORY_TICKS: u64 = 125_000 * CORE;
const HOT: u32 = 0x0040_0000;
const MEMORY: u32 = HOT + 0x100;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Exact,
    Cached,
    Native,
}

/// Per-run caches stay attached to one machine and never enter its state.
pub struct Census {
    mode: Mode,
    runner: DcPlayRunner<Synced<Machine>>,
    cache: HashCache,
    scratch: Scratch<Machine>,
}

impl Census {
    /// Build a test machine without any external firmware.
    ///
    /// # Panics
    /// If the fixed image, register addresses or machine identity become invalid.
    #[must_use]
    pub fn new(mode: Mode) -> Self {
        let mut boot = vec![0; top_dc::map::BOOT_ROM_LEN as usize];
        // 30 ADDs and BRA back to the start with an ADD delay slot.
        let mut hot = [0x7001_u16; 32];
        hot[30] = 0xafe0;
        // MOV.L R0,@R1 / MOV.L @R1,R2 / MOV.L R2,@R3 / PREF @R3
        // PREF @R4 (zero end-of-list packet) / BRA back / ADD #1,R0.
        let memory = [0x2102, 0x6212, 0x2322, 0x0383, 0x0483, 0xaff9, 0x7001];
        for (offset, words) in [(0, hot.as_slice()), (0x100, memory.as_slice())] {
            for (dst, op) in boot[offset..].chunks_exact_mut(2).zip(words) {
                dst.copy_from_slice(&op.to_le_bytes());
            }
        }
        let mut machine = Machine::new(Setup {
            profile: crate::ConsoleProfile::default(),
            boot: boot.into(),
            flash: None,
            discs: crate::DiscSet::default(),
            date: CivilTime::new(0).unwrap(),
            power: top_state::file::PowerOn::default(),
        })
        .unwrap();
        let regs = &mut machine.chip.cpu.regs;
        regs.r[1] = 0x8c00_2000;
        regs.r[3] = 0xe000_0000;
        regs.r[4] = 0xe000_0420;
        let mmu = &mut machine.chip.on_chip.mmu;
        for (slot, (logical, physical)) in (0_u32..).zip([
            (HOT, 0),
            (0xe000_0000, 0x0c00_4000),
            (0xe000_0400, 0x1000_0000),
        ]) {
            mmu.write(MMUCR, slot << MMUCR_URC_SHIFT).unwrap();
            mmu.write(PTEH, logical).unwrap();
            mmu.write(PTEL, physical | PTEL_V | PTEL_PR | PTEL_D)
                .unwrap();
            mmu.load();
        }
        mmu.write(MMUCR, MMUCR_AT).unwrap();

        // ARM7DI sets the mixer master volume through MMIO, then waits in B .
        let ram = &mut machine.console.memory.sound;
        for (offset, word) in (0..).step_by(4).zip([
            0xe3a0_0880_u32,
            0xe280_0b0a,
            0xe3a0_100f,
            0xe5c0_1000,
            0xeaff_fffe,
        ]) {
            assert!(ram.write(offset, &word.to_le_bytes()));
        }
        assert!(ram.write(0x1000, &[0, 0x20, 0, 0xe0]));
        for (offset, value) in [
            (MASTER, 0),
            (4, 0x1000),
            (12, 2),
            (16, 31),
            (20, 0x3fff),
            (0x24, 0xf00),
            (0x28, 0x20),
            (0, 0xc200),
            (ARM_RESET, 0),
        ] {
            machine.console.board.sound.write(offset, value, ram);
        }
        let identity = machine.identity();
        let synced = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
        let mut scratch = Scratch::new(synced.sys.scalars());
        let cache = HashCache::new(&synced, &mut scratch);
        let mut runner = DcPlayRunner::with_defaults(synced);
        if mode == Mode::Native {
            runner.blocks.census_arm = Some(Box::new(AicaArmPlayEngine::default()));
        }
        Self {
            mode,
            runner,
            cache,
            scratch,
        }
    }

    /// Run the translated ALU loop or the RAM/SQ loop to its field cut.
    /// The host supplies its native engine and returns None for cached execution.
    ///
    /// # Errors
    /// Propagates a machine halt, including an exhausted clock horizon.
    pub fn run_phase(
        &mut self,
        field: u32,
        memory: bool,
        caller: &mut impl Caller,
        mut native: impl FnMut(
            &mut BlockDriver,
            &mut Sh7750,
            &mut DcFastBus<'_>,
            DcPlayMemoryPolicy,
            BlockBudget,
        ) -> Option<ScheduledStep>,
    ) -> Result<(), Halt> {
        let end = u64::from(field)
            .checked_mul(FIELD_TICKS)
            .ok_or(Halt::Horizon)?;
        let target = Time::dc(
            end.checked_sub(if memory { 0 } else { MEMORY_TICKS })
                .ok_or(Halt::Horizon)?,
        );
        if !DcTimebase.is_live(target) || target.edge <= self.runner.machine().now().edge {
            return Err(Halt::Horizon);
        }
        // Finish a delayed branch or bus part left outstanding by the previous cut.
        while self.runner.machine().processor().cpu.mid_step() {
            let next = Time::dc(self.runner.machine().next + CORE);
            if self.mode == Mode::Exact {
                self.runner.owner.sys.run(next, &mut (), caller)?;
            } else {
                self.runner.run(next, &mut (), caller)?;
            }
        }
        self.runner.owner.sys.chip.cpu.regs.pc = if memory { MEMORY } else { HOT };
        match self.mode {
            Mode::Exact => self.runner.owner.sys.run(target, &mut (), caller)?,
            Mode::Native if !memory => {
                self.runner.blocks.run_blocks(
                    &mut self.runner.owner.sys,
                    target,
                    &mut (),
                    caller,
                    &mut native,
                    None,
                )?;
            }
            _ => self.runner.run(target, &mut (), caller)?,
        }
        self.runner.set_cut(target);
        Ok(())
    }

    /// Hash every saved component outside the measured interval.
    ///
    /// # Errors
    /// Propagates a state encoding error.
    pub fn state(&mut self) -> Result<StateHash, top_state::StateError> {
        self.runner.hash_state(&mut self.cache, &mut self.scratch)
    }

    #[must_use]
    pub fn fast_memory(&self) -> FastMemoryStats {
        self.runner.fast_mem_stats()
    }

    #[must_use]
    pub fn idle_clocks(&self) -> u64 {
        self.runner
            .blocks
            .census_arm
            .as_ref()
            .map_or(0, |arm| arm.stats().idle_cycles_skipped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::RefCell;

    #[derive(Default)]
    struct Samples(RefCell<alloc::vec::Vec<[i16; 2]>>);
    impl Caller for Samples {
        fn sample_end(&self, pcm: [i16; 2]) {
            self.0.borrow_mut().push(pcm);
        }
    }

    #[test]
    fn cached_and_arm_blocks_match_the_board_at_both_cuts() {
        let run = |mode| {
            let mut census = Census::new(mode);
            let mut samples = Samples::default();
            let mut hashes = [0; 2];
            for (i, memory) in [false, true].into_iter().enumerate() {
                census
                    .run_phase(1, memory, &mut samples, |_, _, _, _, _| None)
                    .unwrap();
                hashes[i] = census.state().unwrap();
            }
            if mode != Mode::Exact {
                let stats = census.fast_memory();
                assert!(
                    stats.sq_fast_ram_bursts > 0 && stats.sq_slow_bursts > 0,
                    "{stats:?}"
                );
                assert!(
                    stats.fast_reads > 0
                        && stats.fast_writes > 0
                        && stats.bitmap_skipped_invalidations > 0,
                    "{stats:?}"
                );
            }
            if mode == Mode::Native {
                assert!(census.idle_clocks() > 0);
            }
            let pcm = samples.0.into_inner();
            assert!(pcm.iter().any(|&v| v != [0, 0]));
            (hashes, pcm)
        };
        let exact = run(Mode::Exact);
        assert_eq!(exact, run(Mode::Cached));
        assert_eq!(exact, run(Mode::Native));
    }
}
