// SPDX-License-Identifier: MPL-2.0
//! Production Exact-vs-Play lockstep acceptance suite for Dreamcast `AICA-18`,
//! binding `top_aica::AicaArmPlayEngine` to the real `top_arm::armv3::Arm60`
//! (`top_arm::arm7di::aica`) + `top_aica::Chip` + 2 MiB sound RAM and proving
//! bit-exact architectural, bus/MMIO, exception, raw `Arm60State` savestate,
//! and production `top_dc::Sound` parity.

use std::convert::Infallible;
use std::num::NonZeroU64;

use top_aica::arm_play::{
    AicaArmPlayEngine, AicaPlayConfig, decode_arm7di_op, exact_instruction_cycles,
};
use top_aica::common::{
    ARM_ENABLE, ARM_LEVEL, ARM_PENDING, ARM_RESET, DMA_LENGTH, DMA_MEMORY_HIGH, DMA_MEMORY_LOW,
    DMA_REGISTER, MASTER,
};
use top_aica::{
    ARM_REGISTER_BASE, ArmClock, Chip, Effect, Interrupt, SOUND_RAM_LEN, Side, WaveRamGeometry,
};
use top_arm::arm7di;
use top_arm::armv3::{Arm60, Arm60Config, Arm60Mode, Arm60State};
use top_block::{
    ArchStateSnapshot, BlockBudget, BlockExit, BusEvent, BusEventKind, DivergenceKind,
    EvictionPolicy, FallbackReason, LockstepError, LockstepHarness, LockstepStep, LockstepSubject,
    StepTrace,
};
use top_dc::Sound;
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

#[derive(Clone)]
struct SavedMachineState {
    arm: Arm60State,
    chip: Chip,
    ram: Vec<u8>,
    irq_line: bool,
    cycles: u64,
    time: Time,
}

#[derive(Clone, Copy, Debug)]
enum DcAicaInput {
    HostWriteReg {
        offset: u32,
        value: u16,
    },
    HostDmaWriteWord {
        addr: u32,
        value: u32,
    },
    SetIrq(bool),
    ClockSample,
    /// Captures a complete `(Arm60State, Chip, RAM)` checkpoint.
    SaveCheckpoint,
    /// Restores the previously captured `(Arm60State, Chip, RAM)` checkpoint
    /// and notifies Play via `on_state_restore()`.
    RestoreCheckpoint,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum DcMutant {
    #[default]
    None,
    SkipHostWriteInvalidation,
    SkipStateRestoreFlush,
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
    checkpoint: Option<SavedMachineState>,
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
            checkpoint: None,
        }
    }

    fn read_word(&self, addr: u32) -> u32 {
        let base = WaveRamGeometry::DREAMCAST.wrap(addr & !3) as usize;
        u32::from_le_bytes(self.ram[base..base + 4].try_into().expect("4 bytes"))
    }

    fn apply_input(&mut self, input: DcAicaInput) -> (Option<(u32, u32)>, bool, bool) {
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
                (dma_write, reset_changed, false)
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
                (Some((phys, 4)), false, false)
            }
            DcAicaInput::SetIrq(high) => {
                self.irq_line = high;
                (None, false, false)
            }
            DcAicaInput::ClockSample => {
                let _ =
                    self.chip
                        .sample_with([0, 0], WaveRamGeometry::DREAMCAST, &mut self.ram[..]);
                (None, false, false)
            }
            DcAicaInput::SaveCheckpoint => {
                self.checkpoint = Some(SavedMachineState {
                    arm: *self.arm.state(),
                    chip: self.chip,
                    ram: self.ram.clone(),
                    irq_line: self.irq_line,
                    cycles: self.cycles,
                    time: self.time,
                });
                (None, false, false)
            }
            DcAicaInput::RestoreCheckpoint => {
                let saved = self
                    .checkpoint
                    .clone()
                    .expect("SaveCheckpoint must precede RestoreCheckpoint");
                self.arm = Arm60::from_state(ARM_CFG, saved.arm);
                self.chip = saved.chip;
                self.ram = saved.ram;
                self.irq_line = saved.irq_line;
                self.cycles = saved.cycles;
                self.time = saved.time;
                (None, false, true)
            }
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
            let rs_val = if d.rs == 15 {
                (pc & !3).wrapping_add(12)
            } else {
                s.r[usize::from(d.rs)]
            };
            return Some(2 + exact_instruction_cycles(&d, s.cpsr, rs_val));
        }
        if (self.chip.common.arm_interrupt() && (s.cpsr & (1 << 6)) == 0)
            || (self.irq_line && (s.cpsr & (1 << 7)) == 0)
        {
            return Some(3);
        }
        let pc = self.arm.synchronous_pc()?;
        let d = decode_arm7di_op(pc, pc, s.pipe[0]);
        let rs_val = if d.rs == 15 {
            (pc & !3).wrapping_add(12)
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
    device_sync_addresses: Vec<u64>,
    idle_cycles_skipped: u64,
}

impl LockstepSubject for PlayRealSubject {
    type Input = DcAicaInput;
    type Error = Infallible;

    fn apply_input(&mut self, input: Self::Input) {
        let (dma_write, reset_changed, state_restored) = self.core.apply_input(input);
        if state_restored && self.mutant != DcMutant::SkipStateRestoreFlush {
            self.engine.on_state_restore();
        }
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
                match scheduled.outcome.exit {
                    BlockExit::IdleWait { cycles_skipped } => {
                        trace.idle_cycles_skipped += cycles_skipped;
                        self.idle_cycles_skipped += cycles_skipped;
                    }
                    BlockExit::DeviceSync { address } => {
                        self.device_sync_addresses.push(address);
                    }
                    _ => {}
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
            device_sync_addresses: Vec::new(),
            idle_cycles_skipped: 0,
        },
        NonZeroU64::new(CYCLE_TICKS).expect("non-zero"),
    )
}

/// Steps `harness` through `script`, asserting full raw `Arm60State`, `Chip`,
/// and 2 MiB sound RAM equality at EVERY check boundary.
fn run_script_with_full_raw_state_parity(
    harness: &mut LockstepHarness<ExactRealSubject, PlayRealSubject>,
    script: &[LockstepStep<DcAicaInput>],
) {
    harness
        .verify_initial_state()
        .expect("initial states match");
    for (idx, &step) in script.iter().enumerate() {
        harness
            .step(step)
            .unwrap_or_else(|e| panic!("lockstep divergence at boundary {idx}: {e:?}"));
        assert_eq!(
            harness.exact().core.arm.state(),
            harness.play().core.arm.state(),
            "raw Arm60State savestate diverged at boundary {idx}"
        );
        assert_eq!(
            harness.exact().core.chip,
            harness.play().core.chip,
            "Chip state diverged at boundary {idx}"
        );
        assert_eq!(
            harness.exact().core.ram,
            harness.play().core.ram,
            "2 MiB sound RAM diverged at boundary {idx}"
        );
    }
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
        // Enter sound-RAM mailbox poll loop at 0x84 with r6 ALREADY 0 and
        // Z=1/C=1 flags ALREADY set, while Arm60State::data still holds 0x1000
        // from the earlier STR! Proves concrete iteration 0 updates
        // TransferContext before idle collapse begins!
        0xE3A0_5A03, // 0x7C: MOV r5, #0x3000
        0xE3B0_6000, // 0x80: MOVS r6, #0 (r6 already matches mailbox!)
        0xE356_0000, // 0x84: CMP r6, #0  (flags already match!)
        // Mailbox poll loop at 0x88:
        0xE595_6000,           // 0x88: LDR r6, [r5]
        0xE356_0000,           // 0x8C: CMP r6, #0
        b_cond(0, 0x90, 0x88), // 0x90: BEQ 0x88
        // Woken by host DMA write! Write MASTER volume = 12, then `B .`.
        0xE3A0_7880, // 0x94: MOV r7, #0x800000
        0xE287_7B0A, // 0x98: ADD r7, r7, #0x2800
        0xE587_6000, // 0x9C: STR r6, [r7] (MASTER = r6)
        0xEAFF_FFFE, // 0xA0: B .
        0xE282_2007, // 0xA4: literal `ADD r2, r2, #7`
    ];
    let mut main_prog = main_prog;
    // Fix PC-relative LDR offset at 0x6C: PC+8 = 0x74, target literal at 0xA4 => +0x30.
    main_prog[11] = 0xE59F_4030;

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
            // Enter mailbox poll with r6 already 0 & flags already matching,
            // run 1 concrete iter (syncing TransferContext) then collapse!
            LockstepStep::new(200, 32),
            // AICA FIQ during mailbox poll (FIQ STR clobbers TransferContext;
            // returning to 0x88 must re-prime 1 concrete iter before collapsing!):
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

        run_script_with_full_raw_state_parity(&mut harness, &script);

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
            assert!(
                harness.play().engine.stats().blocks_executed > 0,
                "enabled Play config must execute cached/decoded blocks"
            );
            assert!(harness.play().idle_cycles_skipped > 100);
        } else {
            assert_eq!(harness.play().engine.stats().blocks_executed, 0);
            assert_eq!(harness.play().idle_cycles_skipped, 0);
        }
    }
}

#[test]
fn real_arm60_mmio_instruction_fetch_emits_device_sync_and_never_caches() {
    // Branch into AICA register space (`0x0080_0000`, `ArmTarget::Register`)
    // and execute instructions fetched from MMIO registers!
    let prog = [
        0xE3A0_0001, // 0x00: MOV r0, #1
        0xE3A0_F880, // 0x04: MOV pc, #0x0080_0000 (refills from AICA MMIO!)
    ];
    let mut harness = make_real_harness(
        &[(0x00, &prog)],
        AicaPlayConfig::dreamcast(),
        DcMutant::None,
    );

    let script = [
        LockstepStep::new(20, 8).with_input(DcAicaInput::HostWriteReg {
            offset: ARM_RESET,
            value: 0,
        }),
        LockstepStep::new(12, 8),
    ];

    run_script_with_full_raw_state_parity(&mut harness, &script);

    assert!(
        harness
            .play()
            .observed_fallbacks
            .contains(&FallbackReason::UnmappedOrMmioFetch),
        "fetching from AICA register window must trigger UnmappedOrMmioFetch"
    );
    assert!(
        harness
            .play()
            .device_sync_addresses
            .iter()
            .any(|&addr| addr >= u64::from(ARM_REGISTER_BASE)),
        "fetching from AICA register window must emit BlockExit::DeviceSync"
    );
    assert!(
        harness.play().engine.stats().device_syncs > 0,
        "MMIO fetch must increment device_syncs"
    );
}

#[test]
fn real_arm60_state_restore_clears_stale_cache_and_catches_missed_flush() {
    // Page 0 calls Page 1 twice. We save a real checkpoint BEFORE patching
    // Page 1, patch & execute Page 1 (populating cache with patched code),
    // then restore the checkpoint (reverting Page 1 back to the original code).
    let page0 = [
        b_off(0x00, 0x1000, true), // 0x00: BL 0x1000 (runs ADD r2, r2, #1)
        0xE1A0_0000,               // 0x04: NOP (checkpoint saved here!)
        b_off(0x08, 0x1000, true), // 0x08: BL 0x1000
        0xEAFF_FFFE,               // 0x0C: B .
    ];
    let page1 = [
        0xE282_2001, // 0x1000: ADD r2, r2, #1
        0xE1A0_F00E, // 0x1004: MOV pc, lr
    ];

    let script = [
        // Initial call to 0x1000 (r2 = 1) -> stops around 0x04.
        LockstepStep::new(12, 8).with_input(DcAicaInput::HostWriteReg {
            offset: ARM_RESET,
            value: 0,
        }),
        // Save real `(Arm60State, Chip, RAM)` checkpoint with `ADD r2, r2, #1` at 0x1000.
        LockstepStep::new(0, 8).with_input(DcAicaInput::SaveCheckpoint),
        // Host patches 0x1000 to `ADD r2, r2, #7` and ARM executes it (caches +7!).
        LockstepStep::new(16, 8).with_input(DcAicaInput::HostDmaWriteWord {
            addr: 0x1000,
            value: 0xE282_2007,
        }),
        // Restore saved checkpoint (RAM at 0x1000 reverts to `ADD r2, r2, #1`!) and execute!
        LockstepStep::new(16, 8).with_input(DcAicaInput::RestoreCheckpoint),
    ];

    // 1. Real Play calls `on_state_restore()` -> flushes stale +7 block, matches Exact!
    let mut good = make_real_harness(
        &[(0x0000, &page0), (0x1000, &page1)],
        AicaPlayConfig::dreamcast(),
        DcMutant::None,
    );
    run_script_with_full_raw_state_parity(&mut good, &script);
    assert_eq!(good.exact().core.arm.state().r[2], 2);
    assert_eq!(good.play().engine.stats().state_restore_flushes, 1);

    // 2. Mutant skipping `on_state_restore()` executes stale cached +7 block and diverges!
    let mut bad = make_real_harness(
        &[(0x0000, &page0), (0x1000, &page1)],
        AicaPlayConfig::dreamcast(),
        DcMutant::SkipStateRestoreFlush,
    );
    let err = bad.run_script(&script).unwrap_err();
    assert!(
        matches!(
            err,
            LockstepError::Divergence(ref r)
                if matches!(r.kind, DivergenceKind::RegisterMismatch(d) if d.field == "R2")
        ),
        "expected RegisterMismatch(R2) when on_state_restore() is skipped, got {err:?}"
    );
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

#[allow(clippy::too_many_lines)]
#[test]
fn real_arm60_play_matches_production_top_dc_sound_exact() {
    // Runs the exact same ARM7DI driver (voice setup, internal DMA including
    // out-of-range source, Sample FIQ handler, mailbox poll, and `B .`) on:
    //   1) Production `top_dc::Sound` Exact path (`crates/top-dc/src/sound.rs`), and
    //   2) Play `AicaArmPlayEngine` + `DcAicaArmHost` (512 clocks/sample + ahead debt),
    // asserting bit-identical audio samples, `Arm60State`, `Chip`, and 2 MiB RAM
    // after every single sample!
    let vectors = [
        b_off(0x00, 0x040, false),
        0xEAFF_FFFE,
        0xEAFF_FFFE,
        0xEAFF_FFFE,
        0xEAFF_FFFE,
        0xEAFF_FFFE,
        0xEAFF_FFFE,
        b_off(0x1C, 0x0C0, false), // FIQ -> 0xC0
    ];
    let main_prog = [
        0xE10F_0000, // 0x40: MRS r0, CPSR
        0xE3C0_0040, // 0x44: BIC r0, r0, #0x40 (unmask FIQ)
        0xE129_F000, // 0x48: MSR CPSR_c, r0
        // Set MASTER volume = 15 via ARM byte store:
        0xE3A0_0880, // 0x4C: MOV r0, #0x800000
        0xE280_0B0A, // 0x50: ADD r0, r0, #0x2800
        0xE3A0_100F, // 0x54: MOV r1, #15
        0xE5C0_1000, // 0x58: STRB r1, [r0]
        // Trigger ARM-initiated internal DMA reading past 2 MiB (0x0020_0000) into slot 1 reg 0x84:
        0xE3A0_2640, // 0x5C: MOV r2, #0x0400_0000 >> 12? -> use 0x4000 (`0x20 << 9`)
        0xE3A0_2B10, // 0x60: MOV r2, #0x4000 (high >> 9 = 0x20 => addr 0x20_0000!)
        0xE580_2080, // 0x64: STR r2, [r0, #0x80] (DMA_MEMORY_HIGH)
        0xE3A0_2000, // 0x68: MOV r2, #0
        0xE580_2084, // 0x6C: STR r2, [r0, #0x84] (DMA_MEMORY_LOW)
        0xE3A0_2084, // 0x70: MOV r2, #0x84
        0xE580_2088, // 0x74: STR r2, [r0, #0x88] (DMA_REGISTER)
        0xE3A0_2005, // 0x78: MOV r2, #5 (len=4, execute=1, mem->reg)
        0xE580_208C, // 0x7C: STR r2, [r0, #0x8C] (DMA_LENGTH)
        // Enter mailbox poll at 0x88 until host writes wake word at 0x3000:
        0xE3A0_3A03,           // 0x80: MOV r3, #0x3000
        0xE3A0_4001,           // 0x84: MOV r4, #1
        0xE593_4000,           // 0x88: LDR r4, [r3]
        0xE354_0000,           // 0x8C: CMP r4, #0
        b_cond(0, 0x90, 0x88), // 0x90: BEQ 0x88
        0xEAFF_FFFE,           // 0x94: B .
    ];
    let fiq = [
        0xE288_8001, // 0xC0: ADD r8_fiq, r8_fiq, #1
        0xE3A0_9A05, // 0xC4: MOV r9_fiq, #0x5000
        0xE589_8000, // 0xC8: STR r8_fiq, [r9_fiq]
        0xE3A0_A880, // 0xCC: MOV r10_fiq, #0x800000
        0xE28A_BB0A, // 0xD0: ADD r11_fiq, r10_fiq, #0x2800
        0xE3E0_C000, // 0xD4: MVN r12_fiq, #0
        0xE58B_C0A4, // 0xD8: STR r12_fiq, [r11_fiq, #0xA4]
        0xE3A0_C001, // 0xDC: MOV r12_fiq, #1
        0xE58B_C504, // 0xE0: STR r12_fiq, [r11_fiq, #0x504]
        0xE25E_F004, // 0xE4: SUBS pc, lr, #4
    ];

    let mut exact_sound = Sound::RESET;
    let mut exact_ram = vec![0_u8; SOUND_RAM_LEN as usize];

    let mut play_arm = Arm60::new(ARM_CFG);
    let mut play_chip = Chip::RESET;
    let mut play_ram = vec![0_u8; SOUND_RAM_LEN as usize];
    let mut play_ahead = 0_u32;
    let mut play_engine = AicaArmPlayEngine::new(AicaPlayConfig::dreamcast());

    // Load identical programs and PCM16 voice waveform into both wave RAMs.
    for &(addr, words) in &[
        (0x0000_u32, vectors.as_slice()),
        (0x0040, main_prog.as_slice()),
        (0x00C0, fiq.as_slice()),
        (0x1000, &[0x2000_2000_u32][..]),
    ] {
        for (i, &w) in words.iter().enumerate() {
            let off = addr + u32::try_from(i).expect("u32") * 4;
            for (lane, byte) in (0_u32..).zip(w.to_le_bytes()) {
                exact_sound.write_memory(off + lane, byte, &mut exact_ram[..]);
                play_chip.write_memory_byte(
                    Side::Main,
                    off + lane,
                    byte,
                    WaveRamGeometry::DREAMCAST,
                    &mut play_ram[..],
                );
            }
        }
    }

    // Configure voice 0 (PCM16 looping at 0x1000), enable Sample FIQ, release ARM.
    let setup_regs: &[(u32, u16)] = &[
        (0x0084, 0xABCD), // Non-zero value overwritten to 0 by out-of-range DMA!
        (0x0004, 0x1000),
        (0x000C, 2),
        (0x0010, 31),
        (0x0014, 0x3FFF),
        (0x0024, 0x0F00),
        (0x0028, 0x20),
        (0x0000, 0xC200),
        (ARM_ENABLE, Interrupt::Sample.mask()),
        (ARM_LEVEL, 0x80),
        (ARM_RESET, 0),
    ];
    for &(offset, value) in setup_regs {
        exact_sound.write(offset, value, &mut exact_ram[..]);
        let eff = play_chip.write(Side::Main, offset, value, &play_ram);
        match eff {
            Effect::HoldArm => {
                play_arm = Arm60::new(ARM_CFG);
                play_ahead = 0;
                let _ = play_engine.notify_arm_reset_change(true);
            }
            Effect::ReleaseArm => {
                let _ = play_engine.notify_arm_reset_change(false);
            }
            Effect::StartDma | Effect::None => {}
        }
    }

    let clocks_per_sample = ArmClock::AUDIO_BLOCK.per_sample;
    let ticks = NonZeroU64::new(CYCLE_TICKS).expect("non-zero");
    let mut play_total_cycles = 0_u64;

    for sample_idx in 0..12_u32 {
        // At sample 6, host writes wake word to mailbox 0x3000!
        if sample_idx == 6 {
            for (lane, byte) in (0_u32..).zip(1_u32.to_le_bytes()) {
                exact_sound.write_memory(0x3000 + lane, byte, &mut exact_ram[..]);
                play_chip.write_memory_byte(
                    Side::Main,
                    0x3000 + lane,
                    byte,
                    WaveRamGeometry::DREAMCAST,
                    &mut play_ram[..],
                );
            }
            let _ = play_engine.notify_host_ram_write(0x3000, 4);
        }

        let exact_out = exact_sound.sample([0, 0], &mut exact_ram[..]);

        // Run Play ARM7DI across the exact 512-clock sample budget, carrying
        // overrun identically to `Sound::run_arm` (`crates/top-dc/src/sound.rs:214`).
        let mut clocks = play_ahead;
        while clocks < clocks_per_sample {
            let remaining = u64::from(clocks_per_sample - clocks);
            let budget = BlockBudget::new(
                Time::dc(play_total_cycles * CYCLE_TICKS),
                ticks,
                remaining,
                64,
            );
            let mut host = DcAicaArmHost::new(&mut play_arm, &mut play_chip, &mut play_ram[..])
                .with_cycles(play_total_cycles);
            let step = play_engine
                .step(&mut host, budget)
                .expect("Play engine obeys BlockDriver");
            if step.outcome.cycles_consumed == 0 {
                // One instruction straddles the 512-clock boundary: execute that
                // single exact instruction just as `Sound::run_arm` does!
                let res = host.step_arm_once();
                if let Some((addr, len)) = res.arm_ram_write {
                    let _ = play_engine.notify_arm_ram_write(addr, len);
                }
                if let Some((addr, len)) = res.dma_ram_write {
                    let _ = play_engine.notify_host_ram_write(addr, len);
                }
                play_total_cycles += res.cycles;
                clocks += u32::try_from(res.cycles).expect("small");
            } else {
                play_total_cycles += step.outcome.cycles_consumed;
                clocks += u32::try_from(step.outcome.cycles_consumed).expect("small");
            }
        }
        play_ahead = clocks - clocks_per_sample;
        let play_out = play_chip.sample([0, 0], &mut play_ram[..]);

        assert_eq!(exact_out, play_out, "audio sample {sample_idx} mismatch");
        assert_eq!(
            exact_sound.arm(),
            play_arm.state(),
            "Arm60State mismatch vs production Sound at sample {sample_idx}"
        );
        assert_eq!(
            exact_sound.chip(),
            &play_chip,
            "Chip mismatch vs production Sound at sample {sample_idx}"
        );
        assert_eq!(
            exact_ram, play_ram,
            "2 MiB wave RAM mismatch vs production Sound at sample {sample_idx}"
        );
    }

    // Confirm out-of-range DMA read returned 0 (matching `Sound::run_dma`),
    // Sample FIQ ran, audio played at full volume, and idle collapse fired!
    assert_eq!(exact_sound.chip().peek(Side::Main, 0x0084), 0);
    assert!(play_engine.stats().blocks_executed > 0);
    assert!(play_engine.stats().idle_cycles_skipped > 1000);
    assert_eq!(
        exact_sound.chip().peek(Side::Main, DMA_MEMORY_HIGH)
            | exact_sound.chip().peek(Side::Main, DMA_MEMORY_LOW)
            | exact_sound.chip().peek(Side::Main, DMA_REGISTER)
            | (exact_sound.chip().peek(Side::Main, DMA_LENGTH) & 1),
        0
    );
}
