// SPDX-License-Identifier: MPL-2.0
//! Production Exact-vs-Play lockstep acceptance suite for Dreamcast `AICA-18`,
//! binding `top_aica::AicaArmPlayEngine` to the real `top_arm::armv3::Arm60`
//! (`top_arm::arm7di::aica`) + `top_aica::Chip` + 2 MiB sound RAM and proving
//! bit-exact architectural, bus/MMIO, exception, AND raw `Arm60State` savestate
//! parity!

use std::convert::Infallible;
use std::num::NonZeroU64;

use top_aica::arm_play::{
    AicaArmPlayEngine, AicaPlayConfig, decode_arm7di_op, exact_instruction_cycles,
};
use top_aica::common::{ARM_ENABLE, ARM_LEVEL, ARM_PENDING, ARM_RESET, MASTER};
use top_aica::{Chip, Effect, Interrupt, SOUND_RAM_LEN, Side, WaveRamGeometry};
use top_arm::arm7di;
use top_arm::armv3::{Arm60, Arm60Config, Arm60Mode};
use top_block::{
    ArchStateSnapshot, BlockBudget, BlockExit, BusEvent, BusEventKind, DivergenceKind,
    EvictionPolicy, FallbackReason, LockstepError, LockstepHarness, LockstepStep, LockstepSubject,
    StepTrace,
};
use top_dc::sound_play::{AicaArmTraceLog, DcAicaArmHost, snapshot_arm7di};
use top_time::{DcTimebase, Time};

const ARM_CFG: Arm60Config = arm7di::aica(0);
const CYCLE_TICKS: u64 = DcTimebase::AUDIO_CLOCK;

const fn b_off(pc: u32, target: u32, link: bool) -> u32 {
    let delta = target.wrapping_sub(pc.wrapping_add(8));
    let imm24 = (delta >> 2) & 0x00FF_FFFF;
    0xEA00_0000 | (if link { 1 << 24 } else { 0 }) | imm24
}

const fn b_cond(cond: u32, pc: u32, target: u32) -> u32 {
    let delta = target.wrapping_sub(pc.wrapping_add(8));
    let imm24 = (delta >> 2) & 0x00FF_FFFF;
    (cond << 28) | 0x0A00_0000 | imm24
}

#[derive(Clone, Copy, Debug)]
enum DcAicaInput {
    HostWriteReg { offset: u32, value: u16 },
    HostDmaWriteWord { addr: u32, value: u32 },
    SetIrq(bool),
    ClockSample,
    SimulateStateRestore,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum DcMutant {
    #[default]
    None,
    SkipHostWriteInvalidation,
    IgnoreForcedFallback,
}

struct RealDcAicaCore {
    arm: Arm60,
    chip: Chip,
    ram: Vec<u8>,
    irq_line: bool,
    cycles: u64,
    time: Time,
    trace: AicaArmTraceLog,
}

impl RealDcAicaCore {
    fn new(program: &[(u32, &[u32])]) -> Self {
        let mut ram = vec![0; SOUND_RAM_LEN as usize];
        for &(addr, words) in program {
            for (i, &w) in words.iter().enumerate() {
                let off = u32::try_from(i).expect("program length fits u32") * 4;
                let base = WaveRamGeometry::DREAMCAST.wrap(addr + off) as usize;
                ram[base..base + 4].copy_from_slice(&w.to_le_bytes());
            }
        }
        Self {
            arm: Arm60::new(ARM_CFG),
            chip: Chip::RESET,
            ram,
            irq_line: false,
            cycles: 0,
            time: Time::dc(0),
            trace: AicaArmTraceLog::default(),
        }
    }

    fn read_word(&self, addr: u32) -> u32 {
        let base = WaveRamGeometry::DREAMCAST.wrap(addr & !3) as usize;
        u32::from_le_bytes(self.ram[base..base + 4].try_into().expect("4 bytes"))
    }

    fn apply_input(&mut self, input: DcAicaInput) -> (Option<(u32, u32)>, bool) {
        match input {
            DcAicaInput::HostWriteReg { offset, value } => {
                let eff = self.chip.write_with(
                    Side::Main,
                    offset,
                    value,
                    WaveRamGeometry::DREAMCAST,
                    &self.ram,
                );
                let mut dma_write = None;
                let mut reset_changed = false;
                match eff {
                    Effect::StartDma => {
                        let req = self.chip.common.dma_request();
                        self.chip
                            .run_dma(WaveRamGeometry::DREAMCAST, &mut self.ram[..]);
                        if req.to_memory && req.length > 0 {
                            dma_write = Some((req.memory_address, req.length));
                        }
                    }
                    Effect::HoldArm => {
                        self.arm = Arm60::new(ARM_CFG);
                        reset_changed = true;
                    }
                    Effect::ReleaseArm => {
                        reset_changed = true;
                    }
                    Effect::None => {}
                }
                (dma_write, reset_changed)
            }
            DcAicaInput::HostDmaWriteWord { addr, value } => {
                self.chip.write_memory_u32(
                    Side::Main,
                    addr,
                    value,
                    WaveRamGeometry::DREAMCAST,
                    &mut self.ram[..],
                );
                let phys = WaveRamGeometry::DREAMCAST.wrap(addr & !3);
                self.trace.bus_events.push(BusEvent {
                    cycle: self.cycles,
                    kind: BusEventKind::DmaWrite,
                    address: u64::from(phys),
                    width: 4,
                    value: u64::from(value),
                });
                (Some((phys, 4)), false)
            }
            DcAicaInput::SetIrq(high) => {
                self.irq_line = high;
                (None, false)
            }
            DcAicaInput::ClockSample => {
                let _ =
                    self.chip
                        .sample_with([0, 0], WaveRamGeometry::DREAMCAST, &mut self.ram[..]);
                (None, false)
            }
            DcAicaInput::SimulateStateRestore => (None, false),
        }
    }

    fn next_exact_cost(&self) -> Option<u64> {
        if self.chip.common.arm_reset {
            return None;
        }
        let s = self.arm.state();
        if !self.arm.is_at_boundary() {
            let pc = self.arm.synchronous_pc()?;
            let word = if self.chip.common.memory_readable(Side::Arm) {
                self.read_word(pc)
            } else {
                0
            };
            let d = decode_arm7di_op(pc, pc, word);
            return Some(2 + exact_instruction_cycles(&d, s.cpsr, s.r[usize::from(d.rs)]));
        }
        if (self.chip.common.arm_interrupt() && (s.cpsr & (1 << 6)) == 0)
            || (self.irq_line && (s.cpsr & (1 << 7)) == 0)
        {
            return Some(3);
        }
        let pc = self.arm.synchronous_pc()?;
        let d = decode_arm7di_op(pc, pc, s.pipe[0]);
        let rs_val = if d.rs == 15 {
            pc.wrapping_add(12)
        } else {
            s.r[usize::from(d.rs)]
        };
        Some(exact_instruction_cycles(&d, s.cpsr, rs_val))
    }

    fn snapshot(&self) -> ArchStateSnapshot {
        snapshot_arm7di(&self.arm, &self.chip, self.cycles, self.time)
    }
}

struct ExactRealSubject {
    core: RealDcAicaCore,
}

impl LockstepSubject for ExactRealSubject {
    type Input = DcAicaInput;
    type Error = Infallible;

    fn apply_input(&mut self, input: Self::Input) {
        let _ = self.core.apply_input(input);
    }

    fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
        let mut remaining = budget.max_cycles;
        if budget.max_instructions > 0 {
            while remaining > 0 {
                let Some(next_cost) = self.core.next_exact_cost() else {
                    break;
                };
                if next_cost > remaining {
                    break;
                }
                let cycles_before = self.core.cycles;
                let mut host = DcAicaArmHost::new(
                    &mut self.core.arm,
                    &mut self.core.chip,
                    &mut self.core.ram[..],
                )
                .with_cycles(cycles_before)
                .with_trace(&mut self.core.trace);
                host.irq_line = self.core.irq_line;
                let res = host.step_arm_once();
                self.core.cycles = host.cycles;
                self.core.time = Time::dc(self.core.time.edge + res.cycles * CYCLE_TICKS);
                if res.cycles == 0 {
                    break;
                }
                remaining = remaining.saturating_sub(res.cycles);
            }
        }
        let (bus_events, exceptions) = self.core.trace.take();
        Ok(StepTrace {
            snapshot: self.core.snapshot(),
            bus_events,
            exceptions,
            fell_back_to_exact: false,
            fallback_reason: None,
            fallback_reasons: Vec::new(),
            idle_cycles_skipped: 0,
        })
    }

    fn snapshot(&self) -> ArchStateSnapshot {
        self.core.snapshot()
    }
}

struct PlayRealSubject {
    core: RealDcAicaCore,
    engine: AicaArmPlayEngine,
    mutant: DcMutant,
    observed_fallbacks: Vec<FallbackReason>,
}

impl LockstepSubject for PlayRealSubject {
    type Input = DcAicaInput;
    type Error = Infallible;

    fn apply_input(&mut self, input: Self::Input) {
        if matches!(input, DcAicaInput::SimulateStateRestore) {
            self.engine.on_state_restore();
            return;
        }
        let (dma_write, reset_changed) = self.core.apply_input(input);
        if let Some((addr, len)) = dma_write {
            if self.mutant != DcMutant::SkipHostWriteInvalidation {
                let _ = self.engine.notify_host_ram_write(addr, len);
            }
        }
        if reset_changed {
            let _ = self
                .engine
                .notify_arm_reset_change(self.core.chip.common.arm_reset);
        }
    }

    fn run_to_horizon(&mut self, budget: BlockBudget) -> Result<StepTrace, Self::Error> {
        let mut remaining = budget.max_cycles;
        let mut trace = StepTrace::from_snapshot(self.core.snapshot());

        if budget.max_instructions > 0 {
            while remaining > 0 {
                let step_budget = BlockBudget::new(
                    self.core.time,
                    budget.cycle_ticks,
                    remaining,
                    budget.max_instructions,
                )
                .with_idle_collapse(budget.allow_idle_collapse);

                let scheduled = {
                    let mut host = DcAicaArmHost::new(
                        &mut self.core.arm,
                        &mut self.core.chip,
                        &mut self.core.ram[..],
                    )
                    .with_cycles(self.core.cycles)
                    .with_trace(&mut self.core.trace);
                    host.irq_line = self.core.irq_line;
                    let res = self
                        .engine
                        .step(&mut host, step_budget)
                        .expect("AicaArmPlayEngine obeys BlockDriver contract");
                    self.core.cycles = host.cycles;
                    res
                };

                self.core.time = scheduled.outcome.end_time;
                if let Some(reason) = scheduled.fallback_reason {
                    trace.record_fallback(reason);
                    self.observed_fallbacks.push(reason);
                    if self.engine.forced_fallback() == Some(reason) {
                        self.engine.set_forced_fallback(None);
                    }
                }
                if let BlockExit::IdleWait { cycles_skipped } = scheduled.outcome.exit {
                    trace.idle_cycles_skipped += cycles_skipped;
                }
                if scheduled.outcome.cycles_consumed == 0
                    && scheduled.outcome.instructions_retired == 0
                {
                    break;
                }
                remaining = remaining.saturating_sub(scheduled.outcome.cycles_consumed);
            }
        }

        let (bus_events, exceptions) = self.core.trace.take();
        trace.snapshot = self.core.snapshot();
        trace.bus_events = bus_events;
        trace.exceptions = exceptions;
        Ok(trace)
    }

    fn snapshot(&self) -> ArchStateSnapshot {
        self.core.snapshot()
    }

    fn set_forced_fallback(&mut self, reason: Option<FallbackReason>) {
        if self.mutant == DcMutant::IgnoreForcedFallback {
            self.engine.set_forced_fallback(None);
        } else {
            self.engine.set_forced_fallback(reason);
        }
    }
}

fn make_real_harness(
    program: &[(u32, &[u32])],
    config: AicaPlayConfig,
    mutant: DcMutant,
) -> LockstepHarness<ExactRealSubject, PlayRealSubject> {
    LockstepHarness::new(
        ExactRealSubject {
            core: RealDcAicaCore::new(program),
        },
        PlayRealSubject {
            core: RealDcAicaCore::new(program),
            engine: AicaArmPlayEngine::new(config),
            mutant,
            observed_fallbacks: Vec::new(),
        },
        NonZeroU64::new(CYCLE_TICKS).expect("non-zero"),
    )
}

#[allow(clippy::too_many_lines)]
#[test]
fn real_arm60_lockstep_loops_idle_mailbox_smc_mmio_fiq_and_savestate_parity() {
    let mailbox = 0x3000_u32;
    let vectors = [
        b_off(0x00, 0x040, false), // Reset -> 0x40
        0xEAFF_FFFE,
        b_off(0x08, 0x100, false), // SWI -> 0x100
        0xEAFF_FFFE,
        0xEAFF_FFFE,
        0xEAFF_FFFE,
        b_off(0x18, 0x140, false), // IRQ -> 0x140
        b_off(0x1C, 0x180, false), // FIQ -> 0x180
    ];
    let main_prog = [
        0xE10F_0000, // 0x40: MRS r0, CPSR
        0xE3C0_00C0, // 0x44: BIC r0, r0, #0xC0
        0xE129_F000, // 0x48: MSR CPSR_c, r0
        0xE3A0_D902, // 0x4C: MOV sp, #0x8000
        0xE3A0_0004, // 0x50: MOV r0, #4
        0xE3A0_1000, // 0x54: MOV r1, #0
        // Loop at 0x58:
        0xE281_1003,               // 0x58: ADD r1, r1, #3
        b_off(0x5C, 0x1000, true), // 0x5C: BL 0x1000 (Page 1: r2 += 1)
        0xE250_0001,               // 0x60: SUBS r0, r0, #1
        b_cond(1, 0x64, 0x58),     // 0x64: BNE 0x58
        // ARM self-modifies Page 1 (`0x1000`) to `ADD r2, r2, #7`!
        0xE3A0_3A01,               // 0x68: MOV r3, #0x1000
        0xE59F_402C,               // 0x6C: LDR r4, [pc, #0x2C] -> 0xA0
        0xE583_4000,               // 0x70: STR r4, [r3]
        b_off(0x74, 0x1000, true), // 0x74: BL 0x1000 (must run patched r2 += 7!)
        // SWI test:
        0xEF00_0007, // 0x78: SWI #7
        // Enter sound-RAM mailbox poll loop at 0x84:
        0xE3A0_5A03,           // 0x7C: MOV r5, #0x3000
        0xE3A0_60FF,           // 0x80: MOV r6, #0xFF
        0xE595_6000,           // 0x84: LDR r6, [r5]
        0xE356_0000,           // 0x88: CMP r6, #0
        b_cond(0, 0x8C, 0x84), // 0x8C: BEQ 0x84
        // Woken by host DMA write! Write MASTER volume = 12, then `B .`.
        0xE3A0_7880, // 0x90: MOV r7, #0x800000
        0xE287_7B0A, // 0x94: ADD r7, r7, #0x2800
        0xE587_6000, // 0x98: STR r6, [r7] (MASTER = r6)
        0xEAFF_FFFE, // 0x9C: B .
        0xE282_2007, // 0xA0: literal `ADD r2, r2, #7`
    ];
    let swi = [
        0xE288_8005, // 0x100: ADD r8, r8, #5
        0xE1B0_F00E, // 0x104: MOVS pc, lr
    ];
    let irq = [
        0xE289_9001, // 0x140: ADD r9, r9, #1
        0xE25E_F004, // 0x144: SUBS pc, lr, #4
    ];
    let fiq = [
        0xE288_8001, // 0x180: ADD r8_fiq, r8_fiq, #1
        0xE3A0_A880, // 0x184: MOV r10_fiq, #0x800000
        0xE28A_BB0A, // 0x188: ADD r11_fiq, r10_fiq, #0x2800
        0xE3E0_C000, // 0x18C: MVN r12_fiq, #0
        0xE58B_C0A4, // 0x190: STR r12_fiq, [r11_fiq, #0xA4]
        0xE3A0_C001, // 0x194: MOV r12_fiq, #1
        0xE58B_C504, // 0x198: STR r12_fiq, [r11_fiq, #0x504]
        0xE25E_F004, // 0x19C: SUBS pc, lr, #4
    ];
    let page1 = [
        0xE282_2001, // 0x1000: ADD r2, r2, #1
        0xE1A0_F00E, // 0x1004: MOV pc, lr
    ];

    let program: &[(_, &[u32])] = &[
        (0x0000, &vectors),
        (0x0040, &main_prog),
        (0x0100, &swi),
        (0x0140, &irq),
        (0x0180, &fiq),
        (0x1000, &page1),
    ];

    for config in [
        AicaPlayConfig::dreamcast(),
        AicaPlayConfig::dreamcast()
            .with_cache_capacity(2)
            .with_eviction_policy(EvictionPolicy::Fifo),
        AicaPlayConfig::dreamcast().with_cache_capacity(0),
        AicaPlayConfig::disabled(),
    ] {
        let mut harness = make_real_harness(program, config, DcMutant::None);
        let script = [
            LockstepStep::new(10, 8).with_input(DcAicaInput::HostWriteReg {
                offset: ARM_ENABLE,
                value: Interrupt::Software.mask() | Interrupt::Sample.mask(),
            }),
            LockstepStep::new(10, 8).with_input(DcAicaInput::HostWriteReg {
                offset: ARM_LEVEL,
                value: 0xFF,
            }),
            LockstepStep::new(100, 16).with_input(DcAicaInput::HostWriteReg {
                offset: ARM_RESET,
                value: 0,
            }),
            // Forced fallback mid-loop:
            LockstepStep::new(40, 16).with_forced_fallback(FallbackReason::ForcedByTest),
            // Level-sensitive IRQ pulse (long enough for 1 entry+return):
            LockstepStep::new(10, 16).with_input(DcAicaInput::SetIrq(true)),
            LockstepStep::new(80, 16).with_input(DcAicaInput::SetIrq(false)),
            // Simulate savestate restore mid-run:
            LockstepStep::new(200, 32).with_input(DcAicaInput::SimulateStateRestore),
            // AICA FIQ during mailbox poll idle collapse:
            LockstepStep::new(160, 32).with_input(DcAicaInput::ClockSample),
            // Host DMA wakes mailbox with value 12 -> sets AICA MASTER = 12, enters `B .`:
            LockstepStep::new(120, 32).with_input(DcAicaInput::HostDmaWriteWord {
                addr: mailbox,
                value: 12,
            }),
            // Second FIQ during `B .` idle collapse:
            LockstepStep::new(100, 32).with_input(DcAicaInput::HostWriteReg {
                offset: ARM_PENDING,
                value: Interrupt::Software.mask(),
            }),
        ];

        let summary = harness
            .run_script(&script)
            .expect("real Arm60 Exact-vs-Play lockstep must pass bit-for-bit");

        // Verify raw Pod savestate parity: Arm60State, Chip, and 2 MiB sound RAM!
        assert_eq!(
            harness.exact().core.arm.state(),
            harness.play().core.arm.state(),
            "raw Arm60State savestate bytes must be 100% identical to Exact!"
        );
        assert_eq!(harness.exact().core.chip, harness.play().core.chip);
        assert_eq!(harness.exact().core.ram, harness.play().core.ram);

        assert_eq!(harness.exact().core.arm.state().r[1], 12);
        assert_eq!(harness.exact().core.arm.state().r[2], 11); // 4*1 + 7
        assert_eq!(harness.exact().core.arm.state().r[8], 5);
        assert_eq!(harness.exact().core.arm.state().r[9], 1);
        assert_eq!(
            harness.exact().core.arm.reg_in(Arm60Mode::Fiq32, 8),
            Some(2)
        );
        assert_eq!(harness.exact().core.chip.common.master, 12);
        assert_eq!(harness.exact().core.chip.peek(Side::Main, MASTER), 0);
        if config.enabled {
            assert!(summary.idle_cycles_skipped > 100);
        } else {
            assert_eq!(summary.idle_cycles_skipped, 0);
        }
    }
}

#[test]
fn real_arm60_mutant_catches_missed_host_dma_invalidation_and_ignored_fallback() {
    // 1. Missed host DMA invalidation on real Arm60:
    let page0 = [
        b_off(0x00, 0x2000, true), // call Page 2 (caches `ADD r2, r2, #2`)
        0xE1A0_0000,
        0xE1A0_0000,
        b_off(0x0C, 0x2000, true), // call Page 2 after host DMA patches it!
        0xEAFF_FFFE,
    ];
    let page2 = [0xE282_2002, 0xE1A0_F00E];
    let mut harness = make_real_harness(
        &[(0x0000, &page0), (0x2000, &page2)],
        AicaPlayConfig::dreamcast(),
        DcMutant::SkipHostWriteInvalidation,
    );
    let err = harness
        .run_script(&[
            LockstepStep::new(10, 8).with_input(DcAicaInput::HostWriteReg {
                offset: ARM_RESET,
                value: 0,
            }),
            LockstepStep::new(30, 8).with_input(DcAicaInput::HostDmaWriteWord {
                addr: 0x2000,
                value: 0xE282_2009,
            }),
        ])
        .unwrap_err();
    assert!(
        matches!(
            err,
            LockstepError::Divergence(ref r)
                if matches!(r.kind, DivergenceKind::RegisterMismatch(d) if d.field == "R2")
        ),
        "expected RegisterMismatch(R2) on missed host DMA invalidation, got {err:?}"
    );

    // 2. Ignored ForcedByTest fallback on real Arm60:
    let prog = [0xE281_1001, 0xEAFF_FFFE];
    let mut harness = make_real_harness(
        &[(0x00, &prog)],
        AicaPlayConfig::dreamcast(),
        DcMutant::IgnoreForcedFallback,
    );
    let err = harness
        .run_script(&[
            LockstepStep::new(8, 8).with_input(DcAicaInput::HostWriteReg {
                offset: ARM_RESET,
                value: 0,
            }),
            LockstepStep::new(10, 8).with_forced_fallback(FallbackReason::ForcedByTest),
        ])
        .unwrap_err();
    assert!(
        matches!(
            err,
            LockstepError::Divergence(ref r)
                if r.kind == DivergenceKind::ForcedFallbackNotTaken {
                    requested: FallbackReason::ForcedByTest
                }
        ),
        "expected ForcedFallbackNotTaken, got {err:?}"
    );
}
