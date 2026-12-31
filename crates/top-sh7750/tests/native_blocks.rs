// SPDX-License-Identifier: MPL-2.0
//! Contract tests of `top_sh7750::play::native` with a backend that has no
//! native code (`support::FakeNative`).
//!
//! 1. Whatever removes a block from the cache frees its handle, exactly once.
//! 2. A backend that refuses, is full, fails or gives a block back changes no
//!    result.
//! 3. A flush of the whole cache in the middle of a run frees everything once,
//!    after the run.
//! 4. Instructions of blocks, of single steps and of skipped idle loops are
//!    counted apart.
//! 5. The switch, a copy of the engine and a new backend leave no handle
//!    behind.
//!
//! `lockstep_play.rs` runs its whole suite a second time on the same backend.

mod support;

use std::num::NonZeroU64;

use support::{FakeNative, NO_COMPILE, NO_RUN, Plan, SharedLedger};
use top_block::{BlockBudget, BlockDriver, FallbackReason, ScheduledStep};
use top_sh7750::chip::{BURST, External, Sh7750};
use top_sh7750::peripherals::ccn::{CCR, CCR_ICI};
use top_sh7750::play::{CodeMemoryPolicy, NativeStatus, Sh4PlayConfig, Sh4PlayEngine};
#[cfg(debug_assertions)]
use top_sh7750::play::{
    CompiledBlock, NativeBlocks, NativeCompile, NativeContext, NativeFailure, NativeHandle,
};
use top_sh7750::regs::{RESET_PC, sr};
use top_time::{DcTimebase, Time};

const VERSION: u32 = 0x0402_05C1;
const RAM: u32 = 0x0C00_0000;
const RAM_SIZE: usize = 0x1_0000;
/// Cached P1 view of the RAM.
const P1: u32 = 0x8C00_0000;

const LOOP: u32 = 0x1000;
const OTHER: u32 = 0x1800;
const PATCHER: u32 = 0x2000;
/// A branch to itself.
const IDLE: u32 = 0x2800;
const DATA: u32 = 0x8000;

const NOP: u16 = 0x0009;
const JMP_R6: u16 = 0x462B;
const JMP_R7: u16 = 0x472B;
/// `MOV.L R0, @R4`
const STORE_R0: u16 = 0x2402;
/// `MOV.W R5, @R4`
const STORE_WORD_R5: u16 = 0x2451;

/// `ADD #value, Rn`
const fn add(register: u16, value: u8) -> u16 {
    0x7000 | (register << 8) | value as u16
}

/// `BRA` to `words` instructions before itself.
const fn bra_back(words: u16) -> u16 {
    0xA000 | (0x1000 - words - 2)
}

#[derive(Clone, Debug)]
struct Ram(Vec<u8>);

impl Ram {
    fn at(address: u32) -> usize {
        usize::try_from(address - RAM).expect("address in RAM")
    }

    fn bytes<const N: usize>(&self, address: u32) -> [u8; N] {
        let at = Self::at(address);
        self.0[at..at + N].try_into().expect("N bytes")
    }

    fn put(&mut self, address: u32, bytes: &[u8]) {
        let at = Self::at(address);
        self.0[at..at + bytes.len()].copy_from_slice(bytes);
    }

    fn program(&mut self, offset: u32, words: &[u16]) {
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        self.put(RAM + offset, &bytes);
    }
}

impl External for Ram {
    fn read8(&mut self, address: u32) -> u8 {
        self.bytes::<1>(address)[0]
    }
    fn read16(&mut self, address: u32) -> u16 {
        u16::from_le_bytes(self.bytes(address))
    }
    fn read32(&mut self, address: u32) -> u32 {
        u32::from_le_bytes(self.bytes(address))
    }
    fn read_burst(&mut self, address: u32) -> [u8; BURST] {
        self.bytes(address)
    }
    fn write8(&mut self, address: u32, value: u8) {
        self.put(address, &[value]);
    }
    fn write16(&mut self, address: u32, value: u16) {
        self.put(address, &value.to_le_bytes());
    }
    fn write32(&mut self, address: u32, value: u32) {
        self.put(address, &value.to_le_bytes());
    }
    fn write_burst(&mut self, address: u32, data: &[u8; BURST]) {
        self.put(address, data);
    }
}

/// RAM only. `mirror` moves the canonical address, as another board would.
#[derive(Clone, Copy, Debug, Default)]
struct Board {
    mirror: u32,
}

impl CodeMemoryPolicy for Board {
    fn is_executable(&self, _phys_addr: u32) -> bool {
        true
    }
    fn is_mmio(&self, _phys_addr: u32) -> bool {
        false
    }
    fn canonical_phys(&self, phys_addr: u32) -> u32 {
        phys_addr | self.mirror
    }
}

/// One SH-4 with its engine and its own RAM.
struct Rig {
    chip: Sh7750,
    ram: Ram,
    engine: Sh4PlayEngine,
    driver: BlockDriver,
    board: Board,
}

impl Rig {
    /// The chip stands at `start`. Four programs are in RAM: a loop, a pair of
    /// blocks that jump to each other through R6 and R7, one that patches
    /// itself, and one that waits.
    fn new(start: u32, config: Sh4PlayConfig) -> Self {
        let mut ram = Ram(vec![0; RAM_SIZE]);
        // Straight-line code, a store in the middle, a branch with a slot.
        ram.program(
            LOOP,
            &[
                add(0, 1),
                add(1, 2),
                STORE_R0,
                add(2, 3),
                bra_back(4),
                add(3, 1),
            ],
        );
        ram.program(OTHER, &[add(0, 5), JMP_R7, NOP]);
        ram.program(OTHER + 0x400, &[add(1, 7), JMP_R6, NOP]);
        // The store changes the instruction after it.
        ram.program(
            PATCHER,
            &[add(1, 1), STORE_WORD_R5, add(0, 1), bra_back(3), NOP],
        );
        ram.program(IDLE, &[bra_back(0), NOP]);

        let mut chip = Sh7750::power_on(0, VERSION);
        chip.cpu.regs.set_sr(sr::MD);
        chip.cpu.regs.pc = P1 + start;
        chip.cpu.regs.r[4] = P1 + DATA;
        chip.cpu.regs.r[6] = P1 + OTHER;
        chip.cpu.regs.r[7] = P1 + OTHER + 0x400;
        if start == PATCHER {
            chip.cpu.regs.r[4] = P1 + PATCHER + 4;
            chip.cpu.regs.r[5] = u32::from(add(0, 9));
        }
        Self {
            chip,
            ram,
            engine: Sh4PlayEngine::new(config),
            driver: BlockDriver::new(),
            board: Board::default(),
        }
    }

    fn native(start: u32, plan: Plan) -> (Self, SharedLedger) {
        Self::native_with(start, plan, Sh4PlayConfig::new())
    }

    fn native_with(start: u32, plan: Plan, config: Sh4PlayConfig) -> (Self, SharedLedger) {
        let mut rig = Self::new(start, config.with_native(true));
        let (backend, ledger) = FakeNative::boxed(plan);
        rig.engine.set_native_blocks(Some(backend));
        (rig, ledger)
    }

    fn step_within(&mut self, cycles: u64, instructions: u32) -> ScheduledStep {
        let budget = BlockBudget::new(
            Time::dc(0),
            NonZeroU64::new(DcTimebase::CORE_CLOCK).expect("nonzero"),
            cycles,
            instructions,
        );
        let mut executor = self
            .engine
            .bind_with_policy(&mut self.chip, &mut self.ram, self.board);
        self.driver
            .step(&mut executor, budget)
            .expect("the engine keeps the block contract")
    }

    fn step(&mut self) -> ScheduledStep {
        self.step_within(100, 64)
    }
}

/// Steps both and compares what each step did and what it left behind.
fn assert_same_step(native: &mut Rig, reference: &mut Rig, cycles: u64, instructions: u32) {
    let ours = native.step_within(cycles, instructions);
    let theirs = reference.step_within(cycles, instructions);
    assert_eq!(ours, theirs);
    assert_eq!(native.chip, reference.chip);
    assert!(native.ram.0 == reference.ram.0, "RAM differs");
}

/// Runs `steps` blocks from `start` against the interpreter alone.
fn same_as_interpreter(start: u32, plan: Plan, steps: usize) -> (Rig, SharedLedger) {
    let (mut native, ledger) = Rig::native(start, plan);
    let mut reference = Rig::new(start, Sh4PlayConfig::new());
    for _ in 0..steps {
        assert_same_step(&mut native, &mut reference, 100, 64);
    }
    (native, ledger)
}

#[test]
fn a_block_runs_as_host_code_and_equals_the_interpreter() {
    let (rig, ledger) = same_as_interpreter(LOOP, Plan::default(), 10);
    let ledger = ledger.borrow();
    assert_eq!((ledger.compiles, ledger.runs), (1, 10));
    // Per pass: three additions, the branch and its slot. The store is stepped.
    assert_eq!((ledger.own, ledger.stepped), (50, 10));
    let stats = rig.engine.native_stats();
    assert_eq!((stats.compiled, stats.runs), (1, 10));
    assert_eq!(rig.engine.native_status(), NativeStatus::Active);
    assert_eq!(rig.chip.cpu.regs.r[..4], [10, 20, 30, 10]);
}

#[test]
fn blocks_single_steps_and_idle_loops_are_counted_apart() {
    let (mut rig, ledger) = Rig::native(LOOP, Plan::default());
    // What the steps report: blocks, single steps, idle loops.
    let mut wanted = [0; 3];
    let mut count = |step: ScheduledStep| {
        let kind = if step.idle_collapsed {
            2
        } else {
            usize::from(step.fell_back_to_exact)
        };
        wanted[kind] += u64::from(step.outcome.instructions_retired);
    };
    for _ in 0..3 {
        count(rig.step());
    }
    rig.engine
        .set_forced_fallback(Some(FallbackReason::ForcedByTest));
    count(rig.step());
    count(rig.step());
    rig.engine.set_forced_fallback(None);
    rig.chip.cpu.regs.pc = P1 + IDLE;
    for _ in 0..3 {
        count(rig.step());
    }

    assert!(wanted[0] >= 18 && wanted[2] > 0, "{wanted:?}");
    assert_eq!(wanted[1], 2);
    let stats = rig.engine.stats();
    let counted = [
        stats.block_instructions,
        stats.exact_instructions,
        stats.idle_instructions,
    ];
    assert_eq!(counted, wanted);
    // Host code runs in blocks, so its share is a share of the first count.
    let native = rig.engine.native_stats().instructions;
    assert_eq!(native, ledger.borrow().own);
    assert!((15..counted[0]).contains(&native), "{native}");
}

#[test]
fn every_budget_ends_where_the_interpreter_ends() {
    for start in [LOOP, OTHER, PATCHER] {
        for cycles in 1..=16 {
            for instructions in 1..=8 {
                let (mut native, _ledger) = Rig::native(start, Plan::default());
                let mut reference = Rig::new(start, Sh4PlayConfig::new());
                for _ in 0..6 {
                    assert_same_step(&mut native, &mut reference, cycles, instructions);
                }
            }
        }
    }
}

#[test]
fn a_block_that_leaves_the_cache_frees_its_handle_once() {
    type Removal = fn(&mut Sh4PlayEngine) -> usize;
    let removals: [(&str, Removal); 5] = [
        ("write", |engine| engine.invalidate_write(RAM + LOOP, 2)),
        ("DMA", |engine| engine.notify_dma_write(RAM + LOOP, 32)),
        ("cache line", |engine| engine.invalidate_icbi(RAM + LOOP)),
        // Untranslated code has address space 0.
        ("address space", |engine| engine.invalidate_asid(0)),
        ("write across pages", |engine| {
            engine.invalidate_write(RAM + LOOP - 4, 8)
        }),
    ];
    for (name, remove) in removals {
        let (mut rig, ledger) = Rig::native(LOOP, Plan::default());
        rig.step();
        assert_eq!(ledger.borrow().live.len(), 1, "{name}");

        assert_eq!(remove(&mut rig.engine), 1, "{name}");
        assert!(ledger.borrow().live.is_empty(), "{name}");
        assert_eq!(ledger.borrow().released, [0], "{name}");
        // The backend would panic if the handle came again.
        assert_eq!(remove(&mut rig.engine), 0, "{name}");
        assert_eq!(ledger.borrow().clears, 0, "{name}");

        rig.step();
        assert_eq!(ledger.borrow().compiles, 2, "{name}: compiled again");
        assert_eq!(rig.engine.native_stats().released, 1, "{name}");
    }
}

#[test]
fn an_unrelated_write_keeps_the_handle() {
    let (mut rig, ledger) = Rig::native(LOOP, Plan::default());
    rig.step();
    assert_eq!(rig.engine.invalidate_write(RAM + DATA, 4), 0);
    rig.step();
    assert_eq!(ledger.borrow().compiles, 1);
    assert!(ledger.borrow().released.is_empty());
}

#[test]
fn an_evicted_block_frees_its_handle() {
    let config = Sh4PlayConfig::new().with_cache_capacity(1);
    let (mut rig, ledger) = Rig::native_with(OTHER, Plan::default(), config);
    for _ in 0..4 {
        rig.step();
        assert_eq!(ledger.borrow().live.len(), 1);
    }
    assert_eq!(ledger.borrow().released, [0, 1, 2]);
}

#[test]
fn a_replaced_block_frees_its_handle() {
    let (mut rig, ledger) = Rig::native(LOOP, Plan::default());
    rig.step();
    // The same key now means another physical address.
    rig.board.mirror = 0x0100_0000;
    rig.step();
    assert_eq!(rig.engine.cache().len(), 1);
    assert_eq!(ledger.borrow().released, [0]);
    assert_eq!(ledger.borrow().live.len(), 1);
    assert_eq!(ledger.borrow().compiles, 2);
}

#[test]
fn a_flush_frees_all_handles_at_once() {
    type Flush = fn(&mut Sh4PlayEngine);
    let flushes: [(&str, Flush); 3] = [
        ("reset", Sh4PlayEngine::reset),
        ("state restore", Sh4PlayEngine::on_state_restore),
        ("global invalidation", |engine| {
            let _ = engine.invalidate_all();
        }),
    ];
    for (name, flush) in flushes {
        let (mut rig, ledger) = Rig::native(OTHER, Plan::default());
        rig.step();
        rig.step();
        assert_eq!(ledger.borrow().live.len(), 2, "{name}");
        flush(&mut rig.engine);
        assert!(ledger.borrow().live.is_empty(), "{name}");
        assert_eq!(ledger.borrow().clears, 1, "{name}");
        assert!(ledger.borrow().released.is_empty(), "{name}");
        rig.step();
        assert_eq!(ledger.borrow().compiles, 3, "{name}");
    }
}

#[test]
fn a_block_that_patches_itself_is_freed_after_its_run() {
    // The ledger stays borrowed during a run, so a release inside it panics.
    let (rig, ledger) = same_as_interpreter(PATCHER, Plan::default(), 6);
    assert!(!ledger.borrow().released.is_empty());
    assert_eq!(ledger.borrow().live.len(), rig.engine.cache().len());
    assert_eq!(rig.chip.cpu.regs.r[0] % 9, 0, "the patched word ran");
}

/// The first pass flushes the whole cache from inside the native run of the
/// block that is running. The ledger stays borrowed during a run, so a `clear`
/// inside it panics.
fn flushed_during_its_run(prepare: fn(&mut Rig)) -> (Rig, Rig, SharedLedger) {
    let (mut native, ledger) = Rig::native(LOOP, Plan::default());
    let mut reference = Rig::new(LOOP, Sh4PlayConfig::new());
    prepare(&mut native);
    prepare(&mut reference);
    assert_same_step(&mut native, &mut reference, 100, 64);
    {
        let ledger = ledger.borrow();
        assert_eq!((ledger.compiles, ledger.runs), (1, 1));
        assert_eq!(ledger.clears, 1, "all handles go at once");
        assert!(ledger.released.is_empty(), "none goes a second time");
        assert!(ledger.live.is_empty());
    }
    assert!(native.engine.cache().is_empty());
    assert_eq!(native.engine.native_status(), NativeStatus::Active);
    (native, reference, ledger)
}

#[test]
fn a_store_that_flushes_the_cache_ends_the_run_cleanly() {
    let (mut native, mut reference, ledger) = flushed_during_its_run(|rig| {
        // The store of the loop writes `CCR.ICI`.
        rig.chip.cpu.regs.r[0] = CCR_ICI - 1;
        rig.chip.cpu.regs.r[4] = CCR;
    });
    assert_eq!(native.chip.cpu.regs.pc, P1 + LOOP + 6, "after the store");
    for _ in 0..4 {
        assert_same_step(&mut native, &mut reference, 100, 64);
    }
    assert!(ledger.borrow().compiles >= 2, "compiled again");
    assert_eq!(ledger.borrow().live.len(), native.engine.cache().len());
}

#[test]
fn a_chip_reset_ends_the_run_cleanly() {
    let (native, _reference, _ledger) = flushed_during_its_run(|rig| {
        // An address error while exceptions are blocked resets the chip.
        rig.chip.cpu.regs.set_sr(sr::MD | sr::BL);
        rig.chip.cpu.regs.r[4] += 1;
    });
    assert_eq!(native.chip.cpu.regs.pc, RESET_PC);
}

/// Reports the store in the middle of the loop as done without running it.
#[cfg(debug_assertions)]
#[derive(Debug)]
struct RetiresAStore;

#[cfg(debug_assertions)]
impl NativeBlocks for RetiresAStore {
    fn compile(&mut self, _block: &CompiledBlock) -> Result<NativeCompile, NativeFailure> {
        Ok(NativeCompile::Ready(NativeHandle(0)))
    }
    fn run(
        &mut self,
        _handle: NativeHandle,
        context: &mut NativeContext<'_>,
    ) -> Result<(), NativeFailure> {
        context.retire(3);
        Ok(())
    }
    fn release(&mut self, _handle: NativeHandle) {}
    fn clear(&mut self) {}
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "only register instructions can be retired")]
fn a_backend_that_retires_a_store_is_stopped() {
    let mut rig = Rig::new(LOOP, Sh4PlayConfig::new().with_native(true));
    rig.engine.set_native_blocks(Some(Box::new(RetiresAStore)));
    rig.step();
}

#[test]
fn a_refused_block_stays_with_the_interpreter_and_is_asked_once() {
    let plan = Plan {
        refuse: true,
        ..Plan::default()
    };
    let (mut rig, ledger) = same_as_interpreter(LOOP, plan, 5);
    assert_eq!((ledger.borrow().compiles, ledger.borrow().runs), (1, 0));
    assert_eq!(rig.engine.native_stats().refused, 1);
    assert_eq!(rig.engine.native_status(), NativeStatus::Active);
    // Nothing to free.
    assert_eq!(rig.engine.invalidate_write(RAM + LOOP, 2), 1);
    assert!(ledger.borrow().released.is_empty());
}

#[test]
fn a_full_backend_is_cleared_and_asked_again() {
    let one = Plan {
        room: Some(1),
        ..Plan::default()
    };
    let (_rig, ledger) = same_as_interpreter(OTHER, one, 6);
    // The first block fits. Each block after it needs a clear and a retry.
    assert_eq!(ledger.borrow().compiles, 11);
    assert_eq!(ledger.borrow().clears, 5);
    assert_eq!(ledger.borrow().live.len(), 1);

    // Full even when empty counts as refused.
    let none = Plan {
        room: Some(0),
        ..Plan::default()
    };
    let (rig, ledger) = same_as_interpreter(LOOP, none, 3);
    assert_eq!((ledger.borrow().compiles, ledger.borrow().clears), (2, 1));
    assert_eq!(rig.engine.native_stats().refused, 1);
}

#[test]
fn a_backend_that_fails_after_some_blocks_changes_no_result() {
    for start in [LOOP, OTHER, PATCHER] {
        for blocks in 0..5 {
            let plan = Plan {
                fail_run: Some(blocks),
                ..Plan::default()
            };
            let (mut rig, ledger) = same_as_interpreter(start, plan, 8);
            assert_eq!(rig.engine.native_status(), NativeStatus::Failed(NO_RUN));
            assert_eq!(ledger.borrow().runs, blocks + 1, "not called again");
            assert!(ledger.borrow().live.is_empty(), "everything is freed");
            // Later removals have nobody to tell.
            let _ = rig.engine.invalidate_all();
            rig.step();
            assert_eq!(rig.engine.native_status(), NativeStatus::Failed(NO_RUN));
        }
    }
}

#[test]
fn a_backend_that_fails_to_compile_changes_no_result() {
    let plan = Plan {
        fail_compile: Some(1),
        ..Plan::default()
    };
    let (rig, ledger) = same_as_interpreter(OTHER, plan, 6);
    let status = rig.engine.native_status();
    assert_eq!(status, NativeStatus::Failed(NO_COMPILE));
    assert_eq!((ledger.borrow().compiles, ledger.borrow().runs), (2, 1));
    assert!(ledger.borrow().live.is_empty());
}

#[test]
fn the_interpreter_finishes_a_block_that_is_given_back() {
    for start in [LOOP, OTHER, PATCHER] {
        for instructions in 0..=5 {
            let plan = Plan {
                give_back_after: Some(instructions),
                ..Plan::default()
            };
            let (rig, _ledger) = same_as_interpreter(start, plan, 6);
            assert_eq!(rig.engine.native_status(), NativeStatus::Active);
        }
    }
}

#[test]
fn host_code_is_off_by_default_and_can_be_switched() {
    let mut rig = Rig::new(LOOP, Sh4PlayConfig::new());
    assert_eq!(rig.engine.native_status(), NativeStatus::Absent);
    let (backend, ledger) = FakeNative::boxed(Plan::default());
    rig.engine.set_native_blocks(Some(backend));
    assert_eq!(rig.engine.native_status(), NativeStatus::Off);
    rig.step();
    assert_eq!(ledger.borrow().compiles, 0);

    rig.engine.set_native_enabled(true);
    assert_eq!(rig.engine.native_status(), NativeStatus::Active);
    rig.step();
    assert_eq!((ledger.borrow().compiles, ledger.borrow().runs), (1, 1));

    // Off keeps the host code, and still frees it when the block goes.
    rig.engine.set_native_enabled(false);
    rig.step();
    assert_eq!(ledger.borrow().runs, 1);
    assert_eq!(ledger.borrow().live.len(), 1);
    assert_eq!(rig.engine.invalidate_write(RAM + LOOP, 2), 1);
    assert!(ledger.borrow().live.is_empty());
}

#[test]
fn a_block_that_is_not_cached_gets_no_host_code() {
    let config = Sh4PlayConfig::new().with_cache_capacity(0);
    let (mut rig, ledger) = Rig::native_with(LOOP, Plan::default(), config);
    rig.step();
    rig.step();
    assert_eq!(ledger.borrow().compiles, 0);
}

#[test]
fn a_copy_of_the_engine_owns_no_host_code() {
    let (mut rig, ledger) = Rig::native(LOOP, Plan::default());
    rig.step();

    let mut copy = rig.engine.clone();
    assert_eq!(copy.native_status(), NativeStatus::Absent);
    let _ = copy.invalidate_all();
    drop(copy);
    assert_eq!(ledger.borrow().live.len(), 1);
    assert_eq!(ledger.borrow().clears, 0);

    // A backend of the copy does not get the handles of the original.
    let original = std::mem::replace(&mut rig.engine, Sh4PlayEngine::with_defaults());
    rig.engine = original.clone();
    let (backend, second) = FakeNative::boxed(Plan::default());
    rig.engine.set_native_blocks(Some(backend));
    rig.step();
    assert_eq!((second.borrow().compiles, second.borrow().runs), (1, 1));
    assert_eq!(ledger.borrow().runs, 1);
}

#[test]
fn a_new_backend_starts_without_the_handles_of_the_old_one() {
    let (mut rig, first) = Rig::native(OTHER, Plan::default());
    rig.step();
    rig.step();
    let (backend, second) = FakeNative::boxed(Plan::default());
    rig.engine.set_native_blocks(Some(backend));
    assert!(first.borrow().live.is_empty());
    rig.step();
    assert_eq!((second.borrow().compiles, second.borrow().runs), (1, 1));
    // The block that did not run again holds a slot of the first backend.
    let _ = rig.engine.invalidate_asid(0);
    assert_eq!(second.borrow().released, [0]);

    rig.step();
    rig.engine.set_native_blocks(None);
    assert!(second.borrow().live.is_empty());
    assert_eq!(rig.engine.native_status(), NativeStatus::Absent);
    rig.step();
}
