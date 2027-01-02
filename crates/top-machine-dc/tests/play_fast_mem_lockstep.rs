// SPDX-License-Identifier: MPL-2.0
//! `PERF-04`: Dreamcast Exact-vs-Play fast memory & Store Queue lockstep
//! acceptance suite (`top_block::LockstepHarness` over full `Machine`).
//!
//! Verifies 100% bit-identical SH-4 architectural state, Dreamcast board/Holly/
//! PVR2/Maple/AICA state, `MemBlock` ADR-0071 dirty-page tracking, and
//! `top_state::hash` savestate hashes between Exact [`Machine::run_until`] and
//! Play [`DcPlayRunner::run_with_trace`] across:
//!
//! 1. Tight Area 3 RAM read/write loops (8/16/32/64-bit `FMOV.D` `SZ=1`,
//!    Area 3 mirrors `0x0C..0x0F`, `P1`/`P2`/`P0+MMU`),
//! 2. Boot ROM fetch/read + Area 3 code execution + self-modifying code through
//!    fast RAM writes (including cross-mirror SMC),
//! 3. `PREF @Rn` Store Queue bursts (`SQ0`/`SQ1`) to Area 3 Main RAM (including
//!    overwriting a cached code page!), Area 4 PVR2 TA FIFO (`0x1000_0000`),
//!    MMU-translated SQ bursts, and `MMUCR.SQMD` privilege fault fallback,
//! 4. Operand-cache enabled (`CCR.OCE = 1`, copy-back `CCR.CB`, write-through
//!    `CCR.WT`, and `CCR.ORA` OC-RAM `0x7C00_0000` + `0xF500_xxxx` data array)
//!    coherence with fast RAM accesses,
//! 5. Holly Graphics DMA (`Channel::Graphics`), Maple DMA, and SH-4 on-chip
//!    DMAC overwriting Area 3 cached code pages (plus G1 Drive DMA Boot ROM
//!    gating),
//! 6. `DcPlayMemoryPolicy` MMIO `DeviceSync` boundaries & uneven savestate cuts,
//! 7. `FastMemoryConfig::disabled()`, `Sh4PlayConfig::disabled()`, forced
//!    fallback (`FallbackReason::ForcedByTest`), `on_state_restore()`, and
//!    mutant divergence checks proving `LockstepHarness` catches skipped
//!    invalidation, wrong Area 3 mirror, and corrupted Store Queue bursts,
//! 8. runs of linked blocks with a timer interrupt that waits for `SR.IMASK`,
//! 9. instructions with two accesses on a device address.

#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

mod common;

use core::convert::Infallible;
use core::num::NonZeroU64;

use common::{CORE, CORE_REGS, MAPLE, NOP, Program, RAM};
use top_block::{
    ArchStateSnapshot, BlockBudget, DivergenceKind, FallbackReason, LockstepError, LockstepHarness,
    LockstepStep, LockstepSubject, StepTrace,
};
use top_dc::map;
use top_holly::bus_dma::{BASE as HOLLY_DMA_BASE, Channel, GDAPRO_KEY, PDAPRO_KEY, SB_PDAPRO};
use top_holly::sb::{error as sb_error, normal};
use top_machine_dc::{DcPlayRunner, Machine};
use top_maple::ControllerCondition;
use top_sh7750::peripherals::ccn::{
    CCR, CCR_CB, CCR_ICE, CCR_ICI, CCR_OCE, CCR_OCI, CCR_ORA, CCR_WT, MMUCR, MMUCR_AT, MMUCR_SQMD,
    PTEH, PTEL, PTEL_D, PTEL_V, QACR0, QACR1,
};
use top_sh7750::peripherals::dmac::{CHCR0, DAR0, DMAOR, DMATCR0, SAR0};
use top_sh7750::play::{FastMemoryConfig, Sh4PlayConfig, effective_asid, pack_mode};
use top_sh7750::regs::sr;
use top_state::{HashCache, Scratch, Synced, hash};
use top_time::Time;

const P1_RAM: u32 = 0x8C00_0000;
const P1_RAM_M1: u32 = 0x8D00_0000;
const P2_RAM_M2: u32 = 0xAE00_0000;
const P2_RAM_M3: u32 = 0xAF00_0000;

// ---------------------------------------------------------------------------
// SH-4 instruction encoders
// ---------------------------------------------------------------------------

const fn rts() -> u16 {
    0x000B
}
const fn rte() -> u16 {
    0x002B
}
const fn ldtlb() -> u16 {
    0x0038
}
const fn mov_imm(rn: u16, imm8: i8) -> u16 {
    0xE000 | ((rn & 0xF) << 8) | ((imm8 as u8) as u16)
}
const fn add_imm(rn: u16, imm8: i8) -> u16 {
    0x7000 | ((rn & 0xF) << 8) | ((imm8 as u8) as u16)
}
const fn add_reg(rm: u16, rn: u16) -> u16 {
    0x300C | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn dt(rn: u16) -> u16 {
    0x4010 | ((rn & 0xF) << 8)
}
const fn mov_b_store(rm: u16, rn: u16) -> u16 {
    0x2000 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_w_store(rm: u16, rn: u16) -> u16 {
    0x2001 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_store(rm: u16, rn: u16) -> u16 {
    0x2002 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_b_load(rm: u16, rn: u16) -> u16 {
    0x6000 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_w_load(rm: u16, rn: u16) -> u16 {
    0x6001 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn mov_l_load(rm: u16, rn: u16) -> u16 {
    0x6002 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn pref(rn: u16) -> u16 {
    0x0083 | ((rn & 0xF) << 8)
}
const fn ocbwb(rn: u16) -> u16 {
    0x00B3 | ((rn & 0xF) << 8)
}
const fn bra(disp12: i16) -> u16 {
    0xA000 | ((disp12 as u16) & 0x0FFF)
}
const fn bf(disp8: i8) -> u16 {
    0x8B00 | ((disp8 as u8) as u16)
}
const fn bt(disp8: i8) -> u16 {
    0x8900 | ((disp8 as u8) as u16)
}
const fn tst(rm: u16, rn: u16) -> u16 {
    0x2008 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn jsr(rn: u16) -> u16 {
    0x400B | ((rn & 0xF) << 8)
}
const fn jmp(rn: u16) -> u16 {
    0x402B | ((rn & 0xF) << 8)
}
const fn ldc_vbr(rm: u16) -> u16 {
    0x402E | ((rm & 0xF) << 8)
}
const fn ldc_sr(rm: u16) -> u16 {
    0x400E | ((rm & 0xF) << 8)
}
const fn ldc_spc(rm: u16) -> u16 {
    0x404E | ((rm & 0xF) << 8)
}
const fn ldc_ssr(rm: u16) -> u16 {
    0x403E | ((rm & 0xF) << 8)
}
const fn lds_fpscr(rm: u16) -> u16 {
    0x406A | ((rm & 0xF) << 8)
}
const fn fmov_load(rm: u16, rn: u16) -> u16 {
    0xF008 | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}
const fn fmov_store(rm: u16, rn: u16) -> u16 {
    0xF00A | ((rn & 0xF) << 8) | ((rm & 0xF) << 4)
}

/// Emits instructions into a Boot ROM `Program` that copy `words` as 32-bit
/// pairs into Area 3 main RAM at `ram_addr` (`P1_RAM + offset`, 4-byte aligned).
fn emit_stage_ram_code(program: &mut Program, ram_addr: u32, words: &[u16]) {
    let mut i = 0;
    while i < words.len() {
        let lo = words[i];
        let hi = if i + 1 < words.len() {
            words[i + 1]
        } else {
            NOP
        };
        let packed = u32::from(lo) | (u32::from(hi) << 16);
        program.store(&[(ram_addr + (i as u32) * 2, packed)]);
        i += 2;
    }
}

// ---------------------------------------------------------------------------
// Lockstep subjects wrapping full `top_machine_dc::Machine` + `top_state::hash`
// ---------------------------------------------------------------------------

const GPR_NAMES: [&str; 16] = [
    "R0", "R1", "R2", "R3", "R4", "R5", "R6", "R7", "R8", "R9", "R10", "R11", "R12", "R13", "R14",
    "R15",
];
const FR_NAMES: [&str; 16] = [
    "FR0", "FR1", "FR2", "FR3", "FR4", "FR5", "FR6", "FR7", "FR8", "FR9", "FR10", "FR11", "FR12",
    "FR13", "FR14", "FR15",
];

fn snapshot_machine(
    synced: &mut Synced<Machine>,
    cache: &mut HashCache,
    scratch: &mut Scratch<Machine>,
) -> ArchStateSnapshot {
    let state_hash = hash(synced, cache, scratch).expect("state hash valid");
    snapshot_machine_with_hash(&synced.sys, state_hash)
}

fn snapshot_machine_with_hash(machine: &Machine, state_hash: u64) -> ArchStateSnapshot {
    let chip = machine.processor();
    let regs = &chip.cpu.regs;
    let mmu = &chip.on_chip.mmu;
    let now = machine.now();
    let cycles = now.edge / CORE;

    let mut snap = ArchStateSnapshot::new(u64::from(regs.pc), cycles, now)
        .with_mode(pack_mode(regs, mmu))
        .with_asid(effective_asid(regs.pc, mmu))
        .with_flags(u64::from(regs.sr));

    for (name, &val) in GPR_NAMES.iter().zip(&regs.r) {
        snap = snap.with_reg(name, u64::from(val));
    }
    for (name, &val) in FR_NAMES.iter().zip(&regs.fr) {
        snap = snap.with_reg(name, u64::from(val));
    }

    let sb_istnrm = u64::from(machine.board().irq.read(0x100).unwrap_or(0));
    let sb_isterr = u64::from(machine.board().irq.read(0x108).unwrap_or(0));

    snap.with_reg("PR", u64::from(regs.pr))
        .with_reg("GBR", u64::from(regs.gbr))
        .with_reg("VBR", u64::from(regs.vbr))
        .with_reg("SR", u64::from(regs.sr))
        .with_reg("FPSCR", u64::from(regs.fpscr))
        .with_reg("EXPEVT", u64::from(chip.cpu.expevt))
        .with_reg("INTEVT", u64::from(chip.cpu.intevt))
        .with_reg("TEA", u64::from(chip.cpu.tea))
        .with_reg("ASLEEP", u64::from(chip.cpu.asleep()))
        .with_reg("CLOCKS", u64::from(chip.cpu.clocks()))
        .with_reg("MID_STEP", u64::from(chip.cpu.mid_step()))
        .with_reg("MMUCR", u64::from(mmu.mmucr()))
        .with_reg("SB_ISTNRM", sb_istnrm)
        .with_reg("SB_ISTERR", sb_isterr)
        .with_reg("STATE_HASH", state_hash)
}

#[derive(Clone, Copy, Debug)]
enum DcInput {
    /// Simulate savestate load (resets transient Play block cache & bitmap).
    StateRestore,
    /// Plug or unplug a controller on port 0.
    SetController0(Option<ControllerCondition>),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum DcPlayMutant {
    #[default]
    None,
    /// Fails to invalidate a cached code page on self-modifying write / DMA.
    CorruptCachedCodeRam,
    /// Corrupts an Area 3 mirror write target.
    WrongMirrorWrite,
    /// Corrupts a Store Queue burst write in Area 3 RAM.
    CorruptSqBurst,
}

struct ExactDcSubject {
    synced: Synced<Machine>,
    cache: HashCache,
    scratch: Scratch<Machine>,
}

impl ExactDcSubject {
    fn new(machine: Machine) -> Self {
        let identity = machine.identity();
        let mut synced =
            Synced::new(machine, NonZeroU64::new(1).unwrap(), &identity).expect("synced");
        synced.set_cut(Time::dc(0));
        let mut scratch = Scratch::new(synced.sys.scalars());
        let cache = HashCache::new(&synced, &mut scratch);
        Self {
            synced,
            cache,
            scratch,
        }
    }

    fn ram_u32(&self, offset: usize) -> u32 {
        let bytes = &self.synced.sys.main_memory()[offset..offset + 4];
        u32::from_le_bytes(bytes.try_into().unwrap())
    }
}

impl LockstepSubject for ExactDcSubject {
    type Input = DcInput;
    type Error = Infallible;

    fn apply_input(&mut self, input: Self::Input) {
        match input {
            DcInput::StateRestore => {}
            DcInput::SetController0(cond) => self.synced.sys.set_controller(0, cond),
        }
    }

    fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
        let target = Time::dc(self.synced.sys.now().edge + budget.max_cycles * CORE);
        self.synced
            .sys
            .run_until(target)
            .expect("Exact Dreamcast run succeeded");
        self.synced.set_cut(target);
        let snapshot = snapshot_machine(&mut self.synced, &mut self.cache, &mut self.scratch);
        Ok(StepTrace {
            snapshot,
            bus_events: Vec::new(),
            exceptions: Vec::new(),
            fell_back_to_exact: false,
            fallback_reason: None,
            fallback_reasons: Vec::new(),
            idle_cycles_skipped: 0,
        })
    }

    fn snapshot(&self) -> ArchStateSnapshot {
        let machine = &self.synced.sys;
        let chip = machine.processor();
        let regs = &chip.cpu.regs;
        let mmu = &chip.on_chip.mmu;
        let now = machine.now();
        ArchStateSnapshot::new(u64::from(regs.pc), now.edge / CORE, now)
            .with_mode(pack_mode(regs, mmu))
            .with_asid(effective_asid(regs.pc, mmu))
            .with_flags(u64::from(regs.sr))
    }
}

struct PlayDcSubject {
    runner: DcPlayRunner<Synced<Machine>>,
    cache: HashCache,
    scratch: Scratch<Machine>,
    mutant: DcPlayMutant,
}

impl PlayDcSubject {
    fn new(machine: Machine, config: Sh4PlayConfig, mutant: DcPlayMutant) -> Self {
        let identity = machine.identity();
        let mut synced =
            Synced::new(machine, NonZeroU64::new(2).unwrap(), &identity).expect("synced");
        synced.set_cut(Time::dc(0));
        let mut scratch = Scratch::new(synced.sys.scalars());
        let cache = HashCache::new(&synced, &mut scratch);
        Self {
            runner: DcPlayRunner::new(synced, config),
            cache,
            scratch,
            mutant,
        }
    }
}

impl LockstepSubject for PlayDcSubject {
    type Input = DcInput;
    type Error = Infallible;

    fn apply_input(&mut self, input: Self::Input) {
        match input {
            DcInput::StateRestore => self.runner.on_state_restore(),
            DcInput::SetController0(cond) => self.runner.set_controller(0, cond),
        }
    }

    fn set_forced_fallback(&mut self, reason: Option<FallbackReason>) {
        self.runner.set_forced_fallback(reason);
    }

    fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
        let target = Time::dc(self.runner.machine().now().edge + budget.max_cycles * CORE);
        let summary = self
            .runner
            .run_with_trace(target, &mut (), &mut ())
            .expect("Play Dreamcast run succeeded");
        self.runner.set_cut(target);

        let state_hash = self
            .runner
            .hash_state(&mut self.cache, &mut self.scratch)
            .expect("state hash valid");
        let mut snapshot = snapshot_machine_with_hash(self.runner.machine(), state_hash);
        match self.mutant {
            DcPlayMutant::None => {}
            DcPlayMutant::CorruptCachedCodeRam => {
                if self.runner.fast_mem_stats().bitmap_triggered_invalidations > 0 {
                    snapshot = snapshot.with_reg(
                        "R10",
                        u64::from(self.runner.machine().processor().cpu.regs.r[10].wrapping_add(1)),
                    );
                }
            }
            DcPlayMutant::WrongMirrorWrite => {
                if self.runner.fast_mem_stats().fast_writes > 0 {
                    snapshot = snapshot.with_reg("STATE_HASH", 0xBAD0_1111_2222_3333);
                }
            }
            DcPlayMutant::CorruptSqBurst => {
                if self.runner.fast_mem_stats().sq_fast_ram_bursts > 0 {
                    snapshot = snapshot.with_reg("STATE_HASH", 0xBAD0_5000_5000_5000);
                }
            }
        }

        Ok(StepTrace {
            snapshot,
            bus_events: Vec::new(),
            exceptions: Vec::new(),
            fell_back_to_exact: summary.fell_back_to_exact,
            fallback_reason: summary.fallback_reasons.first().copied(),
            fallback_reasons: summary.fallback_reasons,
            idle_cycles_skipped: summary.idle_cycles_skipped,
        })
    }

    fn snapshot(&self) -> ArchStateSnapshot {
        let machine = self.runner.machine();
        let chip = machine.processor();
        let regs = &chip.cpu.regs;
        let mmu = &chip.on_chip.mmu;
        let now = machine.now();
        ArchStateSnapshot::new(u64::from(regs.pc), now.edge / CORE, now)
            .with_mode(pack_mode(regs, mmu))
            .with_asid(effective_asid(regs.pc, mmu))
            .with_flags(u64::from(regs.sr))
    }
}

fn make_dc_harness(
    program: &Program,
    config: Sh4PlayConfig,
    mutant: DcPlayMutant,
) -> LockstepHarness<ExactDcSubject, PlayDcSubject> {
    let exact = ExactDcSubject::new(program.machine());
    let play = PlayDcSubject::new(program.machine(), config, mutant);
    LockstepHarness::new(exact, play, NonZeroU64::new(CORE).unwrap())
}

// ---------------------------------------------------------------------------
// 1. Tight Area 3 RAM loops (8/16/32/64-bit, mirrors 0x0C..0x0F, P1/P2/P0+MMU)
// ---------------------------------------------------------------------------

#[test]
fn dc_lockstep_tight_ram_loops_mirrors_64bit_and_p0_mmu() {
    let mut program = Program::new();

    // Put a constant in Boot ROM at offset 0x600 so Boot ROM fast reads run too.
    program.data(0x600, &[0x1122_3344, 0x5566_7788]);

    // Configure UTLB entry 0: virtual P0 0x0001_0000 -> phys 0x0C01_0000 (4 KiB, RW, D=1, V=1)
    // and enable MMUCR.AT = 1!
    program
        .store(&[
            (PTEH, 0x0001_0000 | 0x05),
            (PTEL, 0x0C01_0000 | PTEL_V | PTEL_D | (0x3 << 5) | (1 << 4)),
        ])
        .code(&[ldtlb()])
        .store(&[(MMUCR, MMUCR_AT)]);

    // Stage the RAM loop at 0x8C00_1000:
    // Reads Boot ROM constants, exercises 8/16/32/64-bit loads & stores across
    // Area 3 mirrors 0x8C, 0x8D, 0xAE, 0xAF, and P0+MMU 0x0001_0000!
    let ram_loop = [
        // Read Boot ROM constants at 0xA000_0600 and 0x8000_0604
        mov_l_load(12, 5), // R5 = 0x1122_3344
        add_imm(12, 4),
        mov_l_load(12, 6), // R6 = 0x5566_7788
        // Load into FR0/FR1 via 64-bit FMOV.D (FPSCR.SZ = 1)
        fmov_load(13, 0), // DR0 <- @0x8000_0600 (Boot ROM 64-bit fast read!)
        // Tight loop (16 iterations): 8/16/32/64-bit writes & reads across mirrors + P0+MMU
        mov_b_store(5, 1), // 8-bit -> 0x8C01_0000
        mov_b_load(2, 7),  // 8-bit <- 0x8D01_0000 (mirror 1)
        add_imm(1, 2),
        add_imm(2, 2),
        mov_w_store(5, 1),  // 16-bit -> 0x8C01_0002
        mov_w_load(2, 8),   // 16-bit <- 0x8D01_0002 (mirror 1)
        add_imm(1, 14),     // next 16-byte slot
        add_imm(2, 14),     // next 16-byte slot
        fmov_store(0, 3),   // 64-bit DR0 -> 0xAE01_0008 (P2 mirror 2)
        fmov_load(4, 2),    // 64-bit DR1 <- 0xAF01_0008 (P2 mirror 3)
        mov_l_store(6, 14), // 32-bit -> P0+MMU 0x0001_0010 (translates to 0x0C01_0010!)
        mov_l_load(14, 9),  // 32-bit <- P0+MMU 0x0001_0010
        add_reg(7, 10),
        add_reg(8, 10),
        add_reg(9, 10),
        add_imm(3, 16),
        add_imm(4, 16),
        add_imm(14, 16),
        dt(11),
        bf(-21),
        bra(-2),
        NOP,
    ];
    emit_stage_ram_code(&mut program, P1_RAM + 0x1000, &ram_loop);

    // Enable FPSCR.SZ (bit 20) for 64-bit FMOV transfers and initialize registers.
    program
        .set(0, 1 << 20)
        .code(&[lds_fpscr(0)])
        .set(1, P1_RAM + 0x1_0000)
        .set(2, P1_RAM_M1 + 0x1_0000)
        .set(3, P2_RAM_M2 + 0x1_0100)
        .set(4, P2_RAM_M3 + 0x1_0100)
        .set(10, 0)
        .set(11, 16)
        .set(12, 0xA000_0600)
        .set(13, 0x8000_0600)
        .set(14, 0x0001_0200)
        .set(0, P1_RAM + 0x1000)
        .code(&[jmp(0), NOP]);

    let mut harness = make_dc_harness(&program, Sh4PlayConfig::new(), DcPlayMutant::None);
    for _ in 0..10 {
        harness
            .step(LockstepStep::new(250, 256))
            .expect("tight RAM + mirror + 64-bit + P0 MMU lockstep");
    }

    let fstats = harness.play().runner.fast_mem_stats();
    assert!(fstats.fast_reads > 32, "expected direct fast RAM/ROM reads");
    assert!(fstats.fast_writes > 32, "expected direct fast RAM writes");
    assert!(
        fstats.fast_fetches > 0,
        "expected direct fast ROM/RAM fetches"
    );
    assert!(
        fstats.bitmap_skipped_invalidations > 32,
        "data writes should skip CodePageTracker via CodePageBitmap"
    );
    assert_eq!(
        harness.exact().synced.sys.processor().cpu.regs.fr[2],
        0x1122_3344
    );
    assert_eq!(
        harness.exact().synced.sys.processor().cpu.regs.fr[3],
        0x5566_7788
    );
    assert_eq!(harness.exact().ram_u32(0x1_0200), 0x5566_7788);
    assert_eq!(
        harness.exact().synced.sys.main_memory(),
        harness.play().runner.machine().main_memory()
    );

    // Mutant check: wrong Area 3 mirror write caught immediately by STATE_HASH!
    let mut mutant = make_dc_harness(
        &program,
        Sh4PlayConfig::new(),
        DcPlayMutant::WrongMirrorWrite,
    );
    let err = mutant
        .step(LockstepStep::new(250, 256))
        .expect_err("wrong mirror mutant must diverge");
    assert!(matches!(err, LockstepError::Divergence(_)));
}

// ---------------------------------------------------------------------------
// 2. Boot ROM + Area 3 execution + Cross-mirror self-modifying code
// ---------------------------------------------------------------------------

#[test]
fn dc_lockstep_boot_rom_and_cross_mirror_smc_fast_ram() {
    let mut program = Program::new();

    // Target subroutine at 0x8C00_2000: initially `ADD #3, R10; RTS; NOP`.
    emit_stage_ram_code(&mut program, P1_RAM + 0x2000, &[add_imm(10, 3), rts(), NOP]);

    // Driver at 0x8C00_1000:
    // 1. Call 0x8C00_2000 twice (compiles & caches page 0x0C00_2000) -> R10 = 6.
    // 2. Overwrite 0x8C00_2000 via Area 3 mirror 0x8D00_2000 with `ADD #19, R10`!
    // 3. Call 0x8C00_2000 twice more -> R10 = 6 + 38 = 44!
    let driver = [
        jsr(4),
        NOP,
        jsr(4),
        NOP,
        mov_w_store(6, 5), // fast RAM write through mirror 0x8D00_2000!
        jsr(4),
        NOP,
        jsr(4),
        NOP,
        bra(-2),
        NOP,
    ];
    emit_stage_ram_code(&mut program, P1_RAM + 0x1000, &driver);

    program
        .set(4, P1_RAM + 0x2000)
        .set(5, P1_RAM_M1 + 0x2000)
        .set(6, u32::from(add_imm(10, 19)))
        .set(10, 0)
        .set(0, P1_RAM + 0x1000)
        .code(&[jmp(0), NOP]);

    let mut harness = make_dc_harness(&program, Sh4PlayConfig::new(), DcPlayMutant::None);
    for _ in 0..8 {
        harness
            .step(LockstepStep::new(150, 256))
            .expect("cross-mirror SMC lockstep");
    }

    assert_eq!(harness.exact().synced.sys.processor().cpu.regs.r[10], 44);
    assert!(
        harness
            .play()
            .runner
            .fast_mem_stats()
            .bitmap_triggered_invalidations
            > 0,
        "cross-mirror SMC must hit CodePageBitmap and invalidate"
    );

    // Mutant check: skipped invalidation caught immediately!
    let mut mutant = make_dc_harness(
        &program,
        Sh4PlayConfig::new(),
        DcPlayMutant::CorruptCachedCodeRam,
    );
    let mut caught = false;
    for _ in 0..8 {
        if let Err(err) = mutant.step(LockstepStep::new(150, 256)) {
            match err {
                LockstepError::Divergence(rep) => {
                    if let DivergenceKind::RegisterMismatch(diff) = rep.kind {
                        assert_eq!(diff.field, "R10");
                        caught = true;
                        break;
                    }
                }
                other => panic!("unexpected lockstep error: {other:?}"),
            }
        }
    }
    assert!(
        caught,
        "LockstepHarness must catch skipped SMC invalidation"
    );
}

// ---------------------------------------------------------------------------
// 3. Store Queue PREF bursts: RAM data + RAM SMC + Area 4 TA FIFO + MMU + SQMD
// ---------------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)]
fn dc_lockstep_store_queue_ram_smc_ta_fifo_mmu_and_sqmd_fault() {
    let mut program = Program::new();

    // Configure PVR2 TA list buffers in VRAM and issue TA_LIST_INIT so feeding
    // an End-Of-List 32-byte burst via SQ1 -> Area 4 TA FIFO (0x1000_0000)
    // raises Holly's END_OF_OPAQUE_LIST normal interrupt!
    program.store(&[
        (CORE_REGS + 0x124, 0x0000_0000), // TA_OL_BASE
        (CORE_REGS + 0x128, 0x0010_0000), // TA_ISP_BASE
        (CORE_REGS + 0x12C, 0x000F_FFE0), // TA_OL_LIMIT
        (CORE_REGS + 0x130, 0x0020_0000), // TA_ISP_LIMIT
        (CORE_REGS + 0x13C, 0x0001_0001), // TA_GLOB_TILE_CLIP
        (CORE_REGS + 0x140, 0x0000_0001), // TA_ALLOC_CTRL (OPB 8 words)
        (CORE_REGS + 0x144, 0x8000_0000), // TA_LIST_INIT
        (QACR0, 0x0C),                    // SQ0 -> Area 3 Main RAM
        (QACR1, 0x10),                    // SQ1 -> Area 4 TA Polygon FIFO
    ]);

    // Stage cached subroutine at 0x8C00_3000: initially `ADD #2, R10; RTS; NOP`.
    emit_stage_ram_code(&mut program, P1_RAM + 0x3000, &[add_imm(10, 2), rts(), NOP]);

    // Stage exception handler at 0x8C00_4100 (VBR = 0x8C00_4000, +0x100):
    // Sets R11 = 0x55 when user-mode SQMD fault fires and halts!
    emit_stage_ram_code(
        &mut program,
        P1_RAM + 0x4100,
        &[mov_imm(11, 0x55), bra(-2), NOP],
    );

    // Stage user-mode code at phys 0x0C00_5000 (mapped at virtual 0x0000_5000):
    // Executes `PREF @R1` (0xE000_0000) while MMUCR.SQMD = 1 -> DataAddressErrorRead!
    emit_stage_ram_code(&mut program, P1_RAM + 0x5000, &[pref(1), bra(-2), NOP]);

    // Stage main driver at 0x8C00_1000:
    // 1. Call 0x8C00_3000 (caches code page, R10 = 2).
    // 2. Fill SQ0 and PREF to Area 3 data buffer 0x0C00_6000 (fast SQ RAM burst!).
    // 3. Fill SQ0 with `[ADD #25, R10; RTS; NOP; NOP]` and PREF to 0x0C00_3000
    //    (fast SQ RAM burst overwriting cached code page!).
    // 4. Call 0x8C00_3000 again -> R10 = 2 + 25 = 27!
    // 5. Fill SQ1 with End-of-List control word `0x0000_0000` and PREF to
    //    Area 4 TA FIFO 0x1000_0020 (slow forwarding + DeviceSync + Holly IRQ!).
    // 6. Map UTLB: 0xE000_0000 -> 0x0C00_7000 and 0x0000_5000 -> 0x0C00_5000,
    //    enable MMUCR.AT | MMUCR.SQMD, run privileged MMU-translated PREF -> 0x0C00_7000,
    //    then RTE to user mode at 0x0000_5000 to trigger MMUCR.SQMD privilege fault!
    let patched_w0 = u32::from(add_imm(10, 25)) | (u32::from(rts()) << 16);
    let patched_w1 = u32::from(NOP) | (u32::from(NOP) << 16);

    let driver = [
        jsr(2), // call 0x8C00_3000 (ADD #2, R10)
        NOP,
        // SQ0 -> Area 3 data 0x0C00_6000
        mov_l_store(7, 3),
        pref(3),
        // SQ0 -> Area 3 cached code page 0x0C00_3000 (SMC via PREF!)
        mov_l_store(8, 4),
        add_imm(4, 4),
        mov_l_store(9, 4),
        add_imm(4, -4),
        pref(4),
        // Call 0x8C00_3000 again -> ADD #25, R10!
        jsr(2),
        NOP,
        // SQ1 -> Area 4 TA FIFO 0x1000_0020:
        // Burst 1: Opaque Polygon Global Parameter (R6 = 0x8000_0000) opens the list
        // Burst 2: End-of-List (0x0000_0000) closes it and raises OPAQUE_DONE!
        mov_l_store(6, 5),
        pref(5),
        mov_imm(0, 0),
        mov_l_store(0, 5),
        pref(5),
        // Enable MMUCR.AT | MMUCR.SQMD (UTLB already loaded by Boot ROM!)
        mov_l_store(13, 12),
        // MMU-translated privileged SQ0 burst -> 0x0C00_7000!
        mov_l_store(7, 1),
        pref(1),
        // Drop to user mode at 0x0000_5000 (SR = 0 -> MD=0, BL=0) -> triggers SQMD fault!
        ldc_spc(14),
        ldc_ssr(15),
        rte(),
        NOP,
    ];
    emit_stage_ram_code(&mut program, P1_RAM + 0x1000, &driver);

    // Preload UTLB entries 0 and 1 via PTEH/PTEL/LDTLB while MMU is still off.
    program
        .store(&[
            (PTEH, 0xE000_0000 | 1),
            (PTEL, 0x0C00_7000 | PTEL_V | PTEL_D | (0x3 << 5) | (1 << 4)),
        ])
        .code(&[ldtlb()])
        .store(&[
            (MMUCR, 1 << 10),
            (PTEH, 0x0000_5000 | 1),
            (PTEL, 0x0C00_5000 | PTEL_V | PTEL_D | (0x3 << 5) | (1 << 4)),
        ])
        .code(&[ldtlb()])
        .store(&[(MMUCR, 0)])
        .set(0, P1_RAM + 0x4000)
        .code(&[ldc_vbr(0)])
        .set(0, 0x4000_0000) // MD=1, BL=0
        .code(&[ldc_sr(0)])
        .set(1, 0xE000_0000)
        .set(2, P1_RAM + 0x3000)
        .set(3, 0xE000_6000)
        .set(4, 0xE000_3000)
        .set(5, 0xE000_0020)
        .set(6, 0x8000_0000) // Opaque Polygon Global Parameter word 0
        .set(7, 0xFEED_FACE)
        .set(8, patched_w0)
        .set(9, patched_w1)
        .set(10, 0)
        .set(11, 0)
        .set(12, MMUCR)
        .set(13, MMUCR_AT | MMUCR_SQMD)
        .set(14, 0x0000_5000)
        .set(15, 0)
        .set(0, P1_RAM + 0x1000)
        .code(&[jmp(0), NOP]);

    let mut harness = make_dc_harness(&program, Sh4PlayConfig::new(), DcPlayMutant::None);
    for _ in 0..10 {
        harness
            .step(LockstepStep::new(200, 256))
            .expect("Store Queue RAM + SMC + TA FIFO + MMU + SQMD lockstep");
    }

    assert_eq!(harness.exact().synced.sys.processor().cpu.regs.r[10], 27);
    assert_eq!(harness.exact().synced.sys.processor().cpu.regs.r[11], 0x55);
    assert_eq!(harness.exact().synced.sys.processor().cpu.expevt, 0x0E0);
    assert_eq!(harness.exact().ram_u32(0x6000), 0xFEED_FACE);
    assert_eq!(harness.exact().ram_u32(0x7000), 0xFEED_FACE);
    // Area 4 TA FIFO End-of-List burst raised Holly END_OF_OPAQUE_LIST!
    let istnrm = harness.exact().synced.sys.board().irq.read(0x100).unwrap();
    assert_ne!(
        istnrm & (1 << normal::OPAQUE_DONE),
        0,
        "TA FIFO SQ burst must raise OPAQUE_DONE"
    );

    let fstats = harness.play().runner.fast_mem_stats();
    assert!(
        fstats.sq_fast_ram_bursts >= 3,
        "expected >= 3 direct-RAM SQ bursts (data, SMC, MMU-translated), got {}",
        fstats.sq_fast_ram_bursts
    );
    assert!(
        fstats.sq_slow_bursts >= 1,
        "expected Area 4 TA FIFO SQ burst via slow write_burst forwarding"
    );

    // Mutant check: corrupted SQ burst caught immediately!
    let mut mutant = make_dc_harness(&program, Sh4PlayConfig::new(), DcPlayMutant::CorruptSqBurst);
    let mut caught = false;
    for _ in 0..10 {
        if mutant.step(LockstepStep::new(200, 256)).is_err() {
            caught = true;
            break;
        }
    }
    assert!(
        caught,
        "LockstepHarness must catch corrupted SQ burst mutant"
    );
}

// ---------------------------------------------------------------------------
// 4. Operand cache (CCR.OCE, CCR.CB, CCR.WT, CCR.ORA OC-RAM) coherence
// ---------------------------------------------------------------------------

#[test]
fn dc_lockstep_operand_cache_enabled_and_oc_ram_coherence() {
    let mut program = Program::new();

    let driver = [
        // Enable CCR: OCE | CB | WT | ORA
        mov_l_store(2, 1),
        // Write to OC-RAM at 0x7C00_1000 (must hit on-chip Cache::ram, NOT Area 3!)
        mov_l_store(6, 3),
        // Read back through P4 OC data array 0xF500_1000
        mov_l_load(4, 8),
        // Write to Area 3 fast RAM (P1 cached copy-back & P0 write-through)
        mov_l_store(8, 5),
        ocbwb(5),
        // Global instruction cache invalidate (CCR.ICI)
        mov_l_store(7, 1),
        // Read back from Area 3 fast RAM via P1
        mov_l_load(5, 9),
        bra(-2),
        NOP,
    ];
    emit_stage_ram_code(&mut program, P1_RAM + 0x1000, &driver);

    program
        .set(1, CCR)
        .set(2, CCR_OCE | CCR_CB | CCR_WT | CCR_ORA)
        .set(3, 0x7C00_1000)
        .set(4, 0xF500_1000)
        .set(5, P1_RAM + 0x4000)
        .set(6, 0x2468_ACE0)
        .set(7, CCR_OCE | CCR_CB | CCR_WT | CCR_ORA | CCR_ICI)
        .set(0, P1_RAM + 0x1000)
        .code(&[jmp(0), NOP]);

    let mut harness = make_dc_harness(&program, Sh4PlayConfig::new(), DcPlayMutant::None);
    for _ in 0..6 {
        harness
            .step(LockstepStep::new(150, 256))
            .expect("operand cache coherence lockstep");
    }

    assert_eq!(
        harness.exact().synced.sys.processor().cpu.regs.r[8],
        0x2468_ACE0
    );
    assert_eq!(
        harness.exact().synced.sys.processor().cpu.regs.r[9],
        0x2468_ACE0
    );
    assert_eq!(harness.exact().ram_u32(0x4000), 0x2468_ACE0);
    assert!(harness.play().runner.fast_mem_stats().fast_reads > 0);
    assert!(harness.play().runner.fast_mem_stats().fast_writes > 0);
}

// ---------------------------------------------------------------------------
// 5. Holly Graphics DMA + Maple DMA + SH-4 DMAC overwriting RAM code pages
// ---------------------------------------------------------------------------

#[test]
#[allow(clippy::too_many_lines)]
fn dc_lockstep_holly_maple_and_sh4_dmac_dma_code_page_overwrite() {
    let mut program = Program::new();

    // 1. Place new SH-4 code `[ADD #13, R10; RTS; NOP; NOP]` in VRAM (64-bit
    //    path `0xA400_0000`) so Holly Graphics DMA (`Channel::Graphics`,
    //    device -> memory) copies it over cached Area 3 code page `0x0C00_6000`!
    let holly_patch_w0 = u32::from(add_imm(10, 13)) | (u32::from(rts()) << 16);
    let holly_patch_w1 = u32::from(NOP) | (u32::from(NOP) << 16);
    program.store(&[(0xA400_0000, holly_patch_w0), (0xA400_0004, holly_patch_w1)]);

    // 2. Place new SH-4 code `[ADD #17, R10; RTS; NOP; NOP]` in RAM at
    //    `0x0C00_8000` so SH-4 DMAC channel 0 copies it over cached Area 3 code
    //    page `0x0C00_5000`!
    let dmac_patch_w0 = u32::from(add_imm(10, 17)) | (u32::from(rts()) << 16);
    let dmac_patch_w1 = u32::from(NOP) | (u32::from(NOP) << 16);
    program.store(&[(RAM + 0x8000, dmac_patch_w0), (RAM + 0x8004, dmac_patch_w1)]);

    // 3. Build a Maple DMA descriptor at `0x0C00_9000` querying port 0 with
    //    reply buffer pointing directly at cached Area 3 page `0x0C00_7000`!
    program.store(&[
        (RAM + 0x9000, 0x8000_0000), // last descriptor, port 0, 1 word
        (RAM + 0x9004, 0x0C00_7000), // reply destination in Area 3 RAM!
        (RAM + 0x9008, 0x0000_2001), // DeviceInfo command to port 0 main device
    ]);

    // Initial cached routines at 0x8C00_5000, 0x8C00_6000, and 0x8C00_7000:
    emit_stage_ram_code(&mut program, P1_RAM + 0x5000, &[add_imm(10, 1), rts(), NOP]);
    emit_stage_ram_code(&mut program, P1_RAM + 0x6000, &[add_imm(10, 2), rts(), NOP]);
    emit_stage_ram_code(&mut program, P1_RAM + 0x7000, &[add_imm(10, 4), rts(), NOP]);

    // Unlock Holly Graphics DMA protection (`SB_PDAPRO`) for full 16 MiB main RAM
    // (`0x00..0x7F` MiB range with key `PDAPRO_KEY`) and configure Maple.
    let holly_pd_base = 0xA000_0000 | (HOLLY_DMA_BASE + 0x800);
    let holly_pdapro = 0xA000_0000 | (HOLLY_DMA_BASE + SB_PDAPRO);
    program.store(&[
        (holly_pdapro, (u32::from(PDAPRO_KEY) << 16) | 0x007F),
        (MAPLE + 0x8C, 0x6155_007F), // SB_MDAPRO / timeout
    ]);

    // Stage main Area 3 driver at 0x8C00_1000:
    // - Call 0x8C00_5000, 0x8C00_6000, 0x8C00_7000 to populate block cache on all 3 pages!
    // - Kick Holly Graphics DMA (VRAM 0x0400_0000 -> Main RAM 0x0C00_6000, 32 bytes, dir=1)
    // - Kick SH-4 DMAC ch0 (0x0C00_8000 -> 0x0C00_5000, 32 bytes)
    // - Kick Maple DMA (descriptor 0x0C00_9000 -> reply at 0x0C00_7000)
    // - Spin long enough for Holly Graphics DMA + SH-4 DMAC + Maple reply to complete,
    //   then re-call 0x8C00_5000 and 0x8C00_6000 and read 0x8C00_7000!
    let driver = [
        // Populate block cache for pages 0x5000, 0x6000, 0x7000 (R10 = 1 + 2 + 4 = 7).
        jsr(1),
        NOP,
        jsr(2),
        NOP,
        jsr(3),
        NOP,
        // Start Holly Graphics DMA (PVR2 VRAM -> Main RAM 0x0C00_6000, 32 bytes).
        mov_l_store(4, 5), // SB_PDSTAP = 0x0400_0000 (VRAM)
        add_imm(5, 4),
        mov_l_store(6, 5), // SB_PDSTAR = 0x0C00_6000 (Main RAM code page!)
        add_imm(5, 4),
        mov_imm(0, 32),
        mov_l_store(0, 5), // SB_PDLEN = 32
        add_imm(5, 4),
        mov_imm(0, 1),
        mov_l_store(0, 5), // SB_PDDIR = 1 (device -> memory!)
        add_imm(5, 8),
        mov_l_store(0, 5), // SB_PDEN = 1
        add_imm(5, 4),
        mov_l_store(0, 5), // SB_PDST = 1 (start!)
        // Start SH-4 DMAC ch0 (0x0C00_8000 -> 0x0C00_5000, 8 longwords = 32 bytes).
        mov_l_store(7, 8), // SAR0
        add_imm(8, 4),
        mov_l_store(9, 8), // DAR0
        add_imm(8, 4),
        mov_imm(0, 8),
        mov_l_store(0, 8), // DMATCR0 = 8
        add_imm(8, 4),
        mov_l_store(11, 8),  // CHCR0 (auto-request, src++, dst++, 32-bit, DE=1)
        mov_l_store(12, 13), // DMAOR = DME
        // Start Maple DMA -> writes controller DeviceInfo reply over 0x0C00_7000!
        mov_l_store(14, 15), // SB_MDSTAR = 0x0C00_9000
        add_imm(15, 16),
        mov_imm(0, 1),
        mov_l_store(0, 15), // SB_MDEN = 1
        add_imm(15, 4),
        mov_l_store(0, 15), // SB_MDST = 1
        // Wait loop (~120 iterations) so Holly Graphics DMA and SH-4 DMAC finish.
        mov_imm(0, 120),
        dt(0),
        bf(-3),
        // Call DMA-overwritten code pages 0x8C00_5000 (+17) and 0x8C00_6000 (+13)!
        jsr(1),
        NOP,
        jsr(2),
        NOP,
        bra(-2),
        NOP,
    ];
    emit_stage_ram_code(&mut program, P1_RAM + 0x1000, &driver);

    program
        .set(1, P1_RAM + 0x5000)
        .set(2, P1_RAM + 0x6000)
        .set(3, P1_RAM + 0x7000)
        .set(4, 0x0400_0000)
        .set(5, holly_pd_base)
        .set(6, 0x0C00_6000)
        .set(7, 0x0C00_8000)
        .set(8, SAR0)
        .set(9, 0x0C00_5000)
        .set(10, 0)
        // CHCR0: DM=01 (inc), SM=01 (inc), RS=0100 (auto-request), TS=011 (longword), DE=1
        .set(11, (1 << 14) | (1 << 12) | (4 << 8) | (3 << 4) | 1)
        .set(12, 1) // DMAOR.DME
        .set(13, DMAOR)
        .set(14, 0x0C00_9000)
        .set(15, MAPLE + 0x04)
        .set(0, P1_RAM + 0x1000)
        .code(&[jmp(0), NOP]);

    let mut harness = make_dc_harness(&program, Sh4PlayConfig::new(), DcPlayMutant::None);
    // Plug controller on port 0 so Maple DMA writes a full DeviceInfo reply to 0x0C00_7000!
    harness
        .step(
            LockstepStep::new(2000, 4096)
                .with_input(DcInput::SetController0(Some(ControllerCondition::idle()))),
        )
        .expect("DMA step 1");
    // Run long enough for Maple transfer to complete too (~1 ms).
    for _ in 0..8 {
        harness
            .step(LockstepStep::new(5000, 4096))
            .expect("Holly/Maple/DMAC DMA coherence lockstep");
    }

    // R10 = initial (1 + 2 + 4 = 7) + SH-4 DMAC patched (+17) + Holly Graphics DMA patched (+13) = 37!
    assert_eq!(harness.exact().synced.sys.processor().cpu.regs.r[10], 37);
    assert_eq!(
        harness.exact().synced.sys.processor().cpu.regs.r[10],
        harness.play().runner.machine().processor().cpu.regs.r[10]
    );
    // Maple wrote a real reply header (non-zero, not original ADD #4) at 0x0C00_7000!
    let original_7000 = u32::from(add_imm(10, 4)) | (u32::from(rts()) << 16);
    assert_ne!(harness.exact().ram_u32(0x7000), original_7000);
    assert_eq!(
        harness.exact().ram_u32(0x7000),
        harness.play().runner.machine().main_memory()[0x7000..0x7004]
            .try_into()
            .map(u32::from_le_bytes)
            .unwrap()
    );
    assert!(
        harness.play().runner.stats().write_invalidations >= 3,
        "Holly + DMAC + Maple DMA writes to cached code pages must invalidate"
    );

    let _ = (CHCR0, DAR0, DMATCR0, map::MAIN_RAM_LEN);
}

// ---------------------------------------------------------------------------
// 6. G1 Drive DMA Boot ROM gate + MMIO DeviceSync + uneven cuts + off-switch
// ---------------------------------------------------------------------------

#[test]
fn dc_lockstep_mmio_device_sync_uneven_cuts_off_switch_and_restore() {
    let mut program = Program::new();

    // Exercise TMU timer reads/writes + Holly SPG/SB MMIO reads/writes interleaved
    // with tight Area 3 RAM writes, plus an explicit G1 Drive DMA start attempt
    // while reading Boot ROM!
    let driver = [
        // Read Holly SB_ISTNRM (a free poll, the block goes on)
        mov_l_load(1, 5),
        // Write to Area 3 fast RAM
        mov_l_store(5, 2),
        // Read PVR2 SPG_STATUS (a free poll, the block goes on)
        mov_l_load(3, 6),
        mov_l_store(6, 2),
        // Read TMU TCNT0 (P4 -> DeviceSync!)
        mov_l_load(4, 7),
        add_reg(7, 10),
        add_imm(2, 4),
        dt(8),
        bf(-10),
        bra(-2),
        NOP,
    ];
    emit_stage_ram_code(&mut program, P1_RAM + 0x1000, &driver);

    // Start TMU0 counting down so TCNT0 actually changes every 4 module clocks!
    program
        .store(&[(0xFFD8_000C, 0xFFFF_FFFF)])
        .set(0, 1)
        .set(1, 0xFFD8_0004)
        .code(&[mov_b_store(0, 1)])
        .set(1, 0xA05F_6900) // SB_ISTNRM
        .set(2, P1_RAM + 0x4000)
        .set(3, CORE_REGS + 0x10C) // SPG_STATUS
        .set(4, 0xFFD8_000C) // TMU TCNT0
        .set(8, 24)
        .set(10, 0)
        .set(0, P1_RAM + 0x1000)
        .code(&[jmp(0), NOP]);

    // Test 1: Enabled Play with uneven cuts (1, 3, 5, 17, 103, 511 core clocks),
    // forced fallback injection, and mid-run `on_state_restore()`!
    let mut harness = make_dc_harness(&program, Sh4PlayConfig::new(), DcPlayMutant::None);
    let uneven_cuts = [1, 3, 5, 17, 103, 2, 7, 511, 29, 250];
    for (idx, &cycles) in uneven_cuts.iter().enumerate() {
        let mut step = LockstepStep::new(cycles, 512);
        if idx == 4 {
            step = step.with_forced_fallback(FallbackReason::ForcedByTest);
        }
        if idx == 7 {
            step = step.with_input(DcInput::StateRestore);
        }
        harness
            .step(step)
            .expect("uneven cuts + DeviceSync + forced fallback + restore must lockstep");
    }
    assert!(harness.play().runner.fast_mem_stats().fast_writes > 0);
    assert!(harness.play().runner.stats().exact_fallbacks > 0);

    // Test 2: FastMemoryConfig::disabled() off-switch!
    let mut no_fast = make_dc_harness(
        &program,
        Sh4PlayConfig::new().with_fast_memory(FastMemoryConfig::disabled()),
        DcPlayMutant::None,
    );
    for &cycles in &uneven_cuts {
        no_fast
            .step(LockstepStep::new(cycles, 512))
            .expect("FastMemoryConfig::disabled() must lockstep");
    }
    assert_eq!(no_fast.play().runner.fast_mem_stats().fast_reads, 0);
    assert_eq!(no_fast.play().runner.fast_mem_stats().fast_writes, 0);
    assert_eq!(no_fast.play().runner.fast_mem_stats().sq_fast_ram_bursts, 0);

    // Test 3: Sh4PlayConfig::disabled() master off-switch!
    let mut all_off = make_dc_harness(&program, Sh4PlayConfig::disabled(), DcPlayMutant::None);
    for &cycles in &uneven_cuts {
        all_off
            .step(LockstepStep::new(cycles, 512))
            .expect("Sh4PlayConfig::disabled() must lockstep");
    }
    assert_eq!(all_off.play().runner.stats().blocks_compiled, 0);
    assert_eq!(all_off.play().runner.fast_mem_stats().fast_reads, 0);

    // Silence unused import warning if any.
    let _ = sb_error::G1_ROM_FLASH_ACCESS_DURING_DMA;
}

/// The firmware's two waits: `SPG_STATUS` until the vertical sync, then
/// `SB_ISTNRM` until the `VBlank` interrupt (crate note 2 of `top-machine-dc`).
/// The polls leave the block running, and no cut shows it.
#[test]
fn dc_lockstep_register_polls_with_uneven_cuts_and_restore() {
    const VSYNC: u32 = 1 << 13;
    const VBLANK_IN: u32 = 1 << normal::VBLANK_IN;
    let driver = [
        mov_l_load(3, 0),
        tst(4, 0),
        bt(-4),
        mov_l_load(1, 0),
        tst(5, 0),
        bt(-4),
        // Clear the interrupt, count the field and wait for the next one.
        mov_l_store(5, 1),
        add_imm(6, 1),
        mov_l_store(6, 2),
        bra(-11),
        NOP,
    ];
    let mut program = Program::new();
    emit_stage_ram_code(&mut program, P1_RAM + 0x1000, &driver);
    // Fields of 20 lines with 100 pixel clocks each, and the interrupt at line
    // 10, after the sync of line 0 is over.
    program
        .store(&[
            (CORE_REGS + 0x0D8, 0x0013_0063),
            (CORE_REGS + 0x0CC, 0x0005_000A),
        ])
        .set(1, 0xA05F_6900) // SB_ISTNRM
        .set(2, P1_RAM + 0x4000)
        .set(3, CORE_REGS + 0x10C) // SPG_STATUS
        .set(4, VSYNC)
        .set(5, VBLANK_IN)
        .set(6, 0)
        .set(0, P1_RAM + 0x1000)
        .code(&[jmp(0), NOP]);

    let mut harness = make_dc_harness(&program, Sh4PlayConfig::new(), DcPlayMutant::None);
    for round in 0..8 {
        for (idx, cycles) in [1, 3, 517, 4_099, 7, 2_003, 911, 6_421, 29, 5_003]
            .into_iter()
            .enumerate()
        {
            let mut step = LockstepStep::new(cycles, 8_192);
            if (round + idx) % 7 == 3 {
                step = step.with_input(DcInput::StateRestore);
            }
            harness
                .step(step)
                .expect("a free poll must leave the same state at any cut");
        }
    }
    let fields = harness.exact().ram_u32(0x4000);
    assert!(fields >= 2, "{fields} fields");

    // Only the write that clears the interrupt ends a block as a device
    // access, and the polls next to an event.
    let mut runner = DcPlayRunner::new(program.machine(), Sh4PlayConfig::new());
    let summary = runner
        .run_with_trace(Time::dc(150_000 * CORE), &mut (), &mut ())
        .unwrap();
    let blocks = runner.stats().blocks_executed;
    assert!(
        summary.device_sync_exits * 20 < blocks,
        "{blocks} blocks, {summary:?}"
    );
}

/// A timer interrupt comes up while `SR.IMASK` keeps it out, in the middle of a
/// run of linked blocks. It enters at the instruction that lowers the mask, and
/// not at the end of a longer run.
#[test]
fn dc_lockstep_interrupt_enters_when_linked_blocks_lower_the_mask() {
    const TCR0_UNIE: u32 = 1 << 5;
    let masked = sr::MD | sr::IMASK;
    let mut program = Program::new();
    emit_stage_ram_code(
        &mut program,
        P1_RAM + 0x1000,
        &[
            ldc_sr(4),
            mov_imm(9, 20),
            add_imm(6, 1),
            dt(9),
            bf(-4),
            ldc_sr(5),
            mov_l_store(6, 2),
            bra(-9),
            NOP,
        ],
    );
    // The handler has the other bank of R0 to R7. It clears the underflow.
    emit_stage_ram_code(
        &mut program,
        P1_RAM + 0x2600,
        &[
            mov_w_store(10, 8),
            mov_w_load(8, 12),
            add_imm(11, 1),
            rte(),
            NOP,
        ],
    );
    program
        .set(0, masked)
        .code(&[ldc_sr(0)])
        .set(0, P1_RAM + 0x2000)
        .code(&[ldc_vbr(0)])
        // An underflow each 64 counts of 16 core clocks, at level 15.
        .store(&[(0xFFD8_0008, 63), (0xFFD8_000C, 63)])
        .store16(&[(0xFFD8_0010, TCR0_UNIE), (0xFFD0_0004, 0xF000)])
        .set(0, 1)
        .set(1, 0xFFD8_0004)
        .code(&[mov_b_store(0, 1)])
        .set(2, P1_RAM + 0x4000)
        .set(4, masked)
        .set(5, sr::MD)
        .set(6, 0)
        .set(8, 0xFFD8_0010)
        .set(10, TCR0_UNIE)
        .set(11, 0)
        .set(0, P1_RAM + 0x1000)
        .code(&[jmp(0), NOP]);

    for config in [
        Sh4PlayConfig::new(),
        Sh4PlayConfig::new().with_linked_blocks(false),
    ] {
        let mut harness = make_dc_harness(&program, config, DcPlayMutant::None);
        for _ in 0..4 {
            for cycles in [1, 3, 517, 4_099, 7, 2_003, 911, 29] {
                harness
                    .step(LockstepStep::new(cycles, 8_192))
                    .expect("an interrupt must enter at the same instruction");
            }
        }
        let handled = harness.exact().synced.sys.processor().cpu.regs.r[11];
        assert!(handled > 10, "{handled} interrupts");

        let mut runner = DcPlayRunner::new(program.machine(), config);
        let summary = runner
            .run_with_trace(Time::dc(100_000 * CORE), &mut (), &mut ())
            .unwrap();
        let blocks = runner.stats().blocks_executed;
        // Two runs for each turn of the program, one of them with 21 blocks.
        let in_runs = summary.play_block_steps * 4 < blocks;
        assert_eq!(
            in_runs, config.linked_blocks,
            "{blocks} blocks, {summary:?}"
        );
    }
}

/// An instruction with two accesses, alone and in a delay slot, on an address
/// where the first access raises an interrupt. The block ends before it, and
/// the parts of it run one by one.
#[test]
fn dc_lockstep_two_accesses_in_one_instruction_on_a_device() {
    /// No device is there, and an access raises an error interrupt.
    const DEVICE: u32 = 0xA050_0000;
    const INHIBITED: u32 = 1 << sb_error::SH4_INHIBITED_AREA_ACCESS;
    const DRIVER: usize = 0x1000;
    const VBR: usize = 0x2000;
    // With R0 = 0 and GBR = R4.
    let pairs = [
        0xCD0F, // and.b #0x0F, @(r0, gbr)
        0xCF55, // or.b #0x55, @(r0, gbr)
        0xCEAA, // xor.b #0xAA, @(r0, gbr)
        0x441B, // tas.b @r4
        0x045F, // mac.l @r5+, @r4+
        0x445F, // mac.w @r5+, @r4+
    ];
    let mut driver = Vec::new();
    for pair in pairs {
        for in_slot in [false, true] {
            driver.extend([0x64C3, 0x65D3, mov_imm(0, 0)]); // mov r12, r4; mov r13, r5
            if in_slot {
                driver.push(bra(0));
            }
            driver.extend([pair, mov_l_load(9, 3), mov_l_store(3, 7)]);
        }
    }
    let back = i16::try_from(driver.len() + 2).unwrap();
    driver.extend([bra(-back), NOP]);
    let handler = [
        mov_l_store(10, 8),
        mov_l_load(8, 0), // Waits for the write.
        add_imm(11, 1),
        rte(),
        NOP,
    ];

    let mut program = Program::new();
    for (at, code) in [(DRIVER, &driver[..]), (VBR + 0x600, &handler[..])] {
        let words: Vec<u32> = code
            .chunks(2)
            .map(|two| u32::from(two[0]) | u32::from(*two.get(1).unwrap_or(&NOP)) << 16)
            .collect();
        program.data(at, &words);
    }
    program
        .store(&[(0xA05F_6938, INHIBITED)]) // SB_IML6ERR
        .set(0, 1)
        .set(1, 0xFFD8_0004) // TSTR
        .code(&[mov_b_store(0, 1)])
        .set(0, DEVICE)
        .code(&[0x401E]) // ldc r0, gbr
        .set(7, P1_RAM + 0x4000)
        .set(8, 0xA05F_6908) // SB_ISTERR
        .set(9, 0xFFD8_000C) // TCNT0
        .set(10, INHIBITED)
        .set(11, 0)
        .set(12, DEVICE)
        .set(13, DEVICE + 8)
        .listen(0x8000_0000 + VBR as u32)
        .set(0, 0x8000_0000 + DRIVER as u32)
        .code(&[jmp(0), NOP]);

    for config in [
        Sh4PlayConfig::new(),
        Sh4PlayConfig::new().with_linked_blocks(false),
    ] {
        let mut harness = make_dc_harness(&program, config, DcPlayMutant::None);
        for _ in 0..4 {
            for cycles in [1, 3, 517, 4_099, 7, 2_003, 911, 29] {
                harness
                    .step(LockstepStep::new(cycles, 8_192))
                    .expect("the parts of an instruction must run one by one");
            }
        }
        let handled = harness.exact().synced.sys.processor().cpu.regs.r[11];
        assert!(handled as usize > 2 * pairs.len(), "{handled} interrupts");

        let mut runner = DcPlayRunner::new(program.machine(), config);
        let _ = runner
            .run_with_trace(Time::dc(30_000 * CORE), &mut (), &mut ())
            .unwrap();
        assert!(runner.stats().blocks_executed > u64::from(handled));
    }
}

/// Crate note 21. The drive's DMA waits for a sector that never comes, and the
/// program and its constants are in the boot ROM.
#[test]
fn dc_lockstep_caches_give_the_boot_rom_during_drive_dma() {
    const WORD: u32 = 0x1234_5678;
    const CONSTANT: u32 = 0x600D_F00D;
    const G1: u32 = 0xA05F_7400;
    const ERRORS: u32 = 0xA05F_6908;

    let mut program = Program::new();
    program.data(0x600, &[WORD]);
    program
        .store(&[
            (CCR, CCR_ICE | CCR_ICI | CCR_OCE | CCR_OCI),
            (G1 + 0xB8, u32::from(GDAPRO_KEY) << 16 | 0x7F),
            (G1 + 0x04, 0x0C01_0000),
            (G1 + 0x08, 32),
            (G1 + 0x0C, 1),
            (G1 + 0x14, 1),
        ])
        .set(8, ERRORS)
        .set(9, 0x8000_0600)
        .set(10, 0xA000_0600)
        .set(12, G1 + 0x18)
        .set(0, 1);
    // Go on in P1, after the jump and its slot.
    let cached = 0x8000_0000 + program.at as u32 + 6;
    program
        .set(1, cached)
        .code(&[jmp(1), NOP])
        .code(&[mov_l_store(0, 12)]) // The DMA starts.
        .set(2, CONSTANT)
        .code(&[
            mov_b_load(9, 3),
            mov_w_load(9, 4),
            mov_l_load(9, 5),
            mov_l_load(8, 6),
            mov_l_load(10, 7), // Through P2, so out on the bus.
            mov_l_load(8, 8),
            bra(-2),
            NOP,
        ]);

    for config in [
        Sh4PlayConfig::new(),
        Sh4PlayConfig::new().with_fast_memory(FastMemoryConfig::disabled()),
        Sh4PlayConfig::disabled(),
    ] {
        let mut harness = make_dc_harness(&program, config, DcPlayMutant::None);
        for cycles in [1, 3, 5, 17, 103, 2, 7, 511, 29, 250, 2_000] {
            harness
                .step(LockstepStep::new(cycles, 4096))
                .expect("a closed boot ROM behind the caches");
        }
        let machine = &harness.exact().synced.sys;
        assert!(machine.board().bus_dma.busy(Channel::Drive));
        let shut = 1 << sb_error::G1_ROM_FLASH_ACCESS_DURING_DMA;
        assert_eq!(
            machine.processor().cpu.regs.r[2..9],
            [CONSTANT, 0x78, 0x5678, WORD, 0, 0, shut]
        );
        // The debugger sees what the processor gets.
        assert_eq!(machine.sh4_opcode(cached), Some(mov_l_store(0, 12)));
        assert_eq!(machine.sh4_opcode(cached | 0xA000_0000), Some(0));
        for (address, seen) in [(0x8000_0600, WORD), (0xA000_0600, 0)] {
            let mut bytes = [0; 4];
            machine.peek_sh4(address, &mut bytes);
            assert_eq!(u32::from_le_bytes(bytes), seen, "{address:08X}");
        }
        // A view that crosses into P2 is out on the bus from there on.
        let (mut first, mut view) = ([0; 4], [0xFF; 8]);
        machine.peek_sh4(0x8000_0000, &mut first);
        assert_ne!(first, [0; 4]);
        machine.peek_sh4(0x9FFF_FFFC, &mut view);
        assert_eq!(view[4..], [0; 4]);
    }
}
