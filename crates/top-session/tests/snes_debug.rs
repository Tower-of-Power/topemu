// SPDX-License-Identifier: MPL-2.0
//! Session tests for S-CPU, SPC700 and Super FX debugging.

use core::num::NonZeroU64;
use top_core::{
    System, Time,
    snes::{
        Board, CpuDormant, Memory, Snes, SnesDebugExt, SnesExt, SnesStateExt, SpcHalt,
        board::PowerOnPolicy,
        cart::{GsuRevision, Mapper},
    },
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, CdlConfig, CdlFlags, DebugError, MutationOrigin, Probe,
    RegisterPoke, Rule, RuleAction, RuleSelector, SourceId, StepUnit, StopDetail, StopReason,
    observe::StackFlow,
    snes::{
        ARAM, CGRAM, CPU, CPU_MASK, DSP, GSU, GSU_CACHE, GSU_LOGICAL, GSU_RAM, LOGICAL, OAM, ROM,
        SMP, SMP_LOGICAL, SMP_MASK, SRAM, VRAM, WRAM,
    },
};
use top_session::{SnesCallKind, SnesDebugSession, SnesWidthHint};

const LOROM: Mapper = Mapper::LoRom {
    lower_rom: false,
    full_sram: false,
};
const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

fn boot_rom(rom: Vec<u8>, sram_len: usize) -> SnesDebugSession {
    let system = System::<Snes>::snes_boot(
        Board::default(),
        LOROM,
        rom.into_boxed_slice(),
        sram_len,
        PowerOnPolicy::Zeroed,
        INSTANCE,
    )
    .unwrap();
    SnesDebugSession::new(system)
}

fn lorom_with_program(program: &[u8]) -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[..program.len()].copy_from_slice(program);
    rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    rom
}

fn set_vector(rom: &mut [u8], vector_addr: u16, target: u16) {
    let offset = usize::from(vector_addr - 0x8000);
    rom[offset..offset + 2].copy_from_slice(&target.to_le_bytes());
}

fn pc_rule(source: SourceId, pc: u32) -> Rule {
    Rule {
        source,
        selector: RuleSelector::Instruction { pc },
    }
}

fn execute_range_rule(source: SourceId, start: u64, end: u64) -> Rule {
    let space = if source == CPU { LOGICAL } else { SMP_LOGICAL };
    Rule {
        source,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(space),
            addresses: start..=end,
            kind: AccessKind::Execute,
            lanes: 0,
            phase: AccessPhase::Post,
            value: None,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

fn watch_rule(
    source: SourceId,
    start: u64,
    end: u64,
    kind: AccessKind,
    value: Option<u64>,
) -> Rule {
    let space = if source == CPU { LOGICAL } else { SMP_LOGICAL };
    Rule {
        source,
        selector: RuleSelector::Access {
            space: AccessSpace::Architectural(space),
            addresses: start..=end,
            kind,
            lanes: 1,
            phase: AccessPhase::Post,
            value,
            status: None,
            action: RuleAction::Stop,
        },
    }
}

fn expect_stop(session: &mut SnesDebugSession, target: Time) -> StopReason {
    session
        .run_until(target)
        .expect("run_until must succeed")
        .expect("expected a debugger stop")
}

#[test]
fn scpu_pc_execute_read_write_breakpoints_with_range_and_value_filters() {
    let program: &[u8] = &[
        0xa9, 0x42, // $8000: LDA #$42
        0x8d, 0x10, 0x00, // $8002: STA $0010
        0xa9, 0x99, // $8005: LDA #$99
        0x8d, 0x11, 0x00, // $8007: STA $0011
        0xad, 0x10, 0x00, // $800A: LDA $0010
        0xad, 0x11, 0x00, // $800D: LDA $0011
        0xea, // $8010: NOP
        0xdb, // $8011: STP
    ];
    let mut session = boot_rom(lorom_with_program(program), 0x2000);
    let end = Time::snes_master(20_000);

    let pc_id = session.set_rule(pc_rule(CPU, 0x00_8000)).unwrap();
    let wr_id = session
        .set_rule(watch_rule(
            CPU,
            0x00_0010,
            0x00_0011,
            AccessKind::Write,
            Some(0x99),
        ))
        .unwrap();
    let rd_id = session
        .set_rule(watch_rule(
            CPU,
            0x00_0010,
            0x00_0011,
            AccessKind::Read,
            Some(0x42),
        ))
        .unwrap();
    let ex_id = session
        .set_rule(execute_range_rule(CPU, 0x00_8010, 0x00_8015))
        .unwrap();

    let hit = expect_stop(&mut session, end);
    assert!(
        hit.stops
            .iter()
            .any(|s| s.rule_id == pc_id && s.detail == StopDetail::Instruction { pc: 0x00_8000 })
    );

    let hit = expect_stop(&mut session, end);
    assert!(hit.stops.iter().any(|s| {
        s.rule_id == wr_id
            && matches!(
                s.detail,
                StopDetail::Access {
                    address: 0x00_0011,
                    kind: AccessKind::Write,
                    value: Some(0x99),
                    ..
                }
            )
    }));

    let hit = expect_stop(&mut session, end);
    assert!(hit.stops.iter().any(|s| {
        s.rule_id == rd_id
            && matches!(
                s.detail,
                StopDetail::Access {
                    address: 0x00_0010,
                    kind: AccessKind::Read,
                    value: Some(0x42),
                    ..
                }
            )
    }));

    let hit = expect_stop(&mut session, end);
    assert!(hit.stops.iter().any(|s| {
        s.rule_id == ex_id
            && matches!(
                s.detail,
                StopDetail::Access {
                    address: 0x00_8010,
                    kind: AccessKind::Execute,
                    lanes: 0,
                    ..
                }
            )
    }));
}

#[test]
fn logical_cpu_watches_ignore_physical_dma_beats() {
    let dma_prog: &[u8] = &[
        0xa9, 0x20, 0x8d, 0x81, 0x21, // LDA #$20; STA $2181
        0xa9, 0x00, 0x8d, 0x82, 0x21, 0x8d, 0x83, 0x21, // LDA #$00; STA $2182; STA $2183
        0x8d, 0x00, 0x43, // STA $4300 (A->B, mode 0)
        0xa9, 0x80, 0x8d, 0x01, 0x43, // LDA #$80; STA $4301 (B-bus $2180)
        0xa9, 0x40, 0x8d, 0x02, 0x43, // LDA #$40; STA $4302
        0xa9, 0x80, 0x8d, 0x03, 0x43, // LDA #$80; STA $4303
        0xa9, 0x00, 0x8d, 0x04, 0x43, // LDA #$00; STA $4304 (A-bus $00:8040)
        0xa9, 0x02, 0x8d, 0x05, 0x43, // LDA #$02; STA $4305 (2 bytes)
        0xa9, 0x00, 0x8d, 0x06, 0x43, // LDA #$00; STA $4306
        0xa9, 0x01, 0x8d, 0x0b, 0x42, // LDA #$01; STA $420B (start DMA ch0)
        0xad, 0x20, 0x00, // LDA $0020
        0x8d, 0x22, 0x00, // STA $0022 (logical CPU write)
        0xdb, // STP
    ];
    let mut rom = lorom_with_program(dma_prog);
    rom[0x40] = 0x55;
    rom[0x41] = 0xaa;
    let mut session = boot_rom(rom, 0);
    let _ = session
        .set_rule(watch_rule(
            CPU,
            0x00_8040,
            0x00_8041,
            AccessKind::Read,
            None,
        ))
        .unwrap();
    let _ = session
        .set_rule(watch_rule(
            CPU,
            0x00_2180,
            0x00_2180,
            AccessKind::Write,
            None,
        ))
        .unwrap();
    let cpu_wr = session
        .set_rule(watch_rule(
            CPU,
            0x00_0022,
            0x00_0022,
            AccessKind::Write,
            Some(0x55),
        ))
        .unwrap();

    let hit = expect_stop(&mut session, Time::snes_master(20_000));
    assert_eq!(hit.stops.len(), 1);
    assert_eq!(hit.stops[0].rule_id, cpu_wr);
    assert_eq!(
        &session.system().snes_memory(Memory::Wram)[0x20..0x23],
        &[0x55, 0xaa, 0x55]
    );
}

#[test]
fn spc700_breakpoints_watches_and_execute_ranges() {
    let mut session = boot_rom(lorom_with_program(&[0xdb]), 0);
    let main_spc: &[u8] = &[
        0xe8, 0x11, // $0200: MOV A,#$11
        0xc4, 0x40, // $0202: MOV $40,A
        0xe8, 0x77, // $0204: MOV A,#$77
        0xc4, 0x41, // $0206: MOV $41,A
        0xe4, 0x40, // $0208: MOV A,$40
        0xe4, 0x41, // $020A: MOV A,$41
        0x00, // $020C: NOP
        0xff, // $020D: STOP
    ];
    session.edit_memory(ARAM, 0x0200, main_spc).unwrap();
    session
        .poke_register(RegisterPoke {
            master: SMP,
            name: "PC",
            value: 0x0200,
        })
        .unwrap();

    let end = Time::snes_apu(40_000);
    let pc_id = session.set_rule(pc_rule(SMP, 0x0200)).unwrap();
    let wr_id = session
        .set_rule(watch_rule(
            SMP,
            0x0040,
            0x0041,
            AccessKind::Write,
            Some(0x77),
        ))
        .unwrap();
    let rd_id = session
        .set_rule(watch_rule(
            SMP,
            0x0040,
            0x0041,
            AccessKind::Read,
            Some(0x11),
        ))
        .unwrap();
    let ex_id = session
        .set_rule(execute_range_rule(SMP, 0x020c, 0x020e))
        .unwrap();

    let hit = expect_stop(&mut session, end);
    assert!(
        hit.stops
            .iter()
            .any(|s| s.rule_id == pc_id && s.detail == StopDetail::Instruction { pc: 0x0200 })
    );

    let hit = expect_stop(&mut session, end);
    assert!(hit.stops.iter().any(|s| {
        s.rule_id == wr_id
            && matches!(
                s.detail,
                StopDetail::Access {
                    address: 0x0041,
                    kind: AccessKind::Write,
                    value: Some(0x77),
                    ..
                }
            )
    }));

    let hit = expect_stop(&mut session, end);
    assert!(hit.stops.iter().any(|s| {
        s.rule_id == rd_id
            && matches!(
                s.detail,
                StopDetail::Access {
                    address: 0x0040,
                    kind: AccessKind::Read,
                    value: Some(0x11),
                    ..
                }
            )
    }));

    let hit = expect_stop(&mut session, end);
    assert!(hit.stops.iter().any(|s| {
        s.rule_id == ex_id
            && matches!(
                s.detail,
                StopDetail::Access {
                    address: 0x020c,
                    kind: AccessKind::Execute,
                    ..
                }
            )
    }));
}

#[test]
fn spc700_step_run_to_over_out_sleep_and_stop() {
    let mut session = boot_rom(lorom_with_program(&[0xdb]), 0);
    session
        .edit_memory(
            ARAM,
            0x0200,
            &[
                0x3f, 0x30, 0x02, // $0200: CALL $0230
                0x3f, 0x30, 0x02, // $0203: CALL $0230
                0xef, // $0206: SLEEP
            ],
        )
        .unwrap();
    session
        .edit_memory(ARAM, 0x0230, &[0xe8, 0x55, 0xc4, 0x42, 0x6f]) // MOV A,#$55; MOV $42,A; RET
        .unwrap();
    session
        .poke_register(RegisterPoke {
            master: SMP,
            name: "PC",
            value: 0x0200,
        })
        .unwrap();

    let end = Time::snes_apu(40_000);
    let run_to = session
        .step(StepUnit::RunTo {
            master: SMP,
            pc: 0x0200,
        })
        .unwrap();
    let hit = expect_stop(&mut session, end);
    assert!(hit.stops.iter().any(|s| s.rule_id == run_to));

    // StepOver first CALL -> stops at $0203 with [$42] == 0x55.
    let over = session.step(StepUnit::Over { master: SMP }).unwrap();
    let hit = expect_stop(&mut session, end);
    assert!(hit.stops.iter().any(|s| s.rule_id == over));
    assert_eq!(session.system().snes_spc_pc(), 0x0203);
    assert_eq!(session.system().snes_spc_peek(0x0042), 0x55);

    // StepInto second CALL -> $0230, then StepOut -> $0206.
    let _ = session.step(StepUnit::Instruction { master: SMP }).unwrap();
    let _ = expect_stop(&mut session, end);
    assert_eq!(session.system().snes_spc_pc(), 0x0230);
    let out = session.step(StepUnit::Out { master: SMP }).unwrap();
    let hit = expect_stop(&mut session, end);
    assert!(hit.stops.iter().any(|s| s.rule_id == out));
    assert_eq!(session.system().snes_spc_pc(), 0x0206);

    // Step SLEEP -> halted cleanly without hanging on further runs.
    let sleep = session.step(StepUnit::Instruction { master: SMP }).unwrap();
    let hit = expect_stop(&mut session, end);
    assert!(hit.stops.iter().any(|s| s.rule_id == sleep));
    assert_eq!(session.system().snes_spc_halted(), Some(SpcHalt::Sleep));
    assert_eq!(session.run_until(end).unwrap(), None);

    // Separate STOP halt check.
    let mut stop_session = boot_rom(lorom_with_program(&[0xdb]), 0);
    stop_session.edit_memory(ARAM, 0x0200, &[0xff]).unwrap();
    stop_session
        .poke_register(RegisterPoke {
            master: SMP,
            name: "PC",
            value: 0x0200,
        })
        .unwrap();
    let _ = stop_session
        .step(StepUnit::Instruction { master: SMP })
        .unwrap();
    let _ = expect_stop(&mut stop_session, end);
    assert_eq!(stop_session.system().snes_spc_halted(), Some(SpcHalt::Stop));
}

#[test]
fn scpu_step_run_to_over_out_and_stp() {
    let mut rom = lorom_with_program(&[
        0x20, 0x20, 0x80, // $8000: JSR $8020
        0xa9, 0x33, // $8003: LDA #$33
        0x20, 0x30, 0x80, // $8005: JSR $8030
        0xdb, // $8008: STP
    ]);
    rom[0x20..0x24].copy_from_slice(&[0x20, 0x30, 0x80, 0x60]); // $8020: JSR $8030; RTS
    rom[0x30..0x32].copy_from_slice(&[0xe8, 0x60]); // $8030: INX; RTS
    let mut session = boot_rom(rom, 0);
    let end = Time::snes_master(20_000);

    let run_to = session
        .step(StepUnit::RunTo {
            master: CPU,
            pc: 0x00_8000,
        })
        .unwrap();
    let hit = expect_stop(&mut session, end);
    assert!(hit.stops.iter().any(|s| s.rule_id == run_to));

    let over = session.step(StepUnit::Over { master: CPU }).unwrap();
    let hit = expect_stop(&mut session, end);
    assert!(hit.stops.iter().any(|s| s.rule_id == over));
    assert_eq!(session.system().snes_pc(), 0x00_8003);
    assert_eq!(session.system().snes_registers().x, 1);

    let _ = session.step(StepUnit::Instruction { master: CPU }).unwrap();
    let _ = expect_stop(&mut session, end);
    assert_eq!(session.system().snes_pc(), 0x00_8005);
    assert_eq!(session.system().snes_registers().a & 0xff, 0x33);

    let _ = session.step(StepUnit::Instruction { master: CPU }).unwrap();
    let _ = expect_stop(&mut session, end);
    assert_eq!(session.system().snes_pc(), 0x00_8030);

    let out = session.step(StepUnit::Out { master: CPU }).unwrap();
    let hit = expect_stop(&mut session, end);
    assert!(hit.stops.iter().any(|s| s.rule_id == out));
    assert_eq!(session.system().snes_pc(), 0x00_8008);
    assert_eq!(session.system().snes_registers().x, 2);

    let stp = session.step(StepUnit::Instruction { master: CPU }).unwrap();
    let hit = expect_stop(&mut session, end);
    assert!(hit.stops.iter().any(|s| s.rule_id == stp));
    assert_eq!(session.system().snes_dormant(), CpuDormant::Stopped);
    assert_eq!(session.run_until(end).unwrap(), None);
}

#[test]
fn scpu_step_wai_wake_and_hardware_irq_entry() {
    let end = Time::snes_master(20_000);

    // Case 1: WAI woken by H-IRQ with I=1 resumes next PC without vectoring.
    let wai_i1 = lorom_with_program(&[
        0x78, // $8000: SEI
        0xa9, 0xc8, 0x8d, 0x07, 0x42, // $8001: LDA #$C8; STA $4207 (H-target = 200)
        0xa9, 0x00, 0x8d, 0x08, 0x42, // $8006: LDA #$00; STA $4208
        0xa9, 0x10, 0x8d, 0x00, 0x42, // $800B: LDA #$10; STA $4200 (H-IRQ enable)
        0xcb, // $8010: WAI
        0xa9, 0x77, // $8011: LDA #$77
        0xdb, // $8013: STP
    ]);
    let mut wai = boot_rom(wai_i1, 0);
    let _ = wai
        .step(StepUnit::RunTo {
            master: CPU,
            pc: 0x00_8010,
        })
        .unwrap();
    let _ = expect_stop(&mut wai, end);
    let _ = wai.step(StepUnit::Instruction { master: CPU }).unwrap();
    let _ = expect_stop(&mut wai, end);
    assert_eq!(wai.system().snes_dormant(), CpuDormant::WaitingForInterrupt);

    let wake = wai.step(StepUnit::Instruction { master: CPU }).unwrap();
    let hit = expect_stop(&mut wai, end);
    assert!(hit.stops.iter().any(|s| s.rule_id == wake));
    assert_eq!(wai.system().snes_dormant(), CpuDormant::Running);
    assert_eq!(wai.system().snes_pc(), 0x00_8011);
    assert_ne!(wai.system().snes_registers().a & 0xff, 0x77);

    // Case 2: WAI woken by H-IRQ with I=0 stops at IRQ handler entry, then StepOut via RTI.
    let mut wai_i0 = lorom_with_program(&[
        0x58, // $8000: CLI
        0xa9, 0xc8, 0x8d, 0x07, 0x42, // $8001: LDA #$C8; STA $4207
        0xa9, 0x00, 0x8d, 0x08, 0x42, // $8006: LDA #$00; STA $4208
        0xa9, 0x10, 0x8d, 0x00, 0x42, // $800B: LDA #$10; STA $4200
        0xcb, // $8010: WAI
        0xa9, 0x77, // $8011: LDA #$77
        0xdb, // $8013: STP
    ]);
    wai_i0[0x40..0x46].copy_from_slice(&[0xad, 0x11, 0x42, 0xa9, 0x99, 0x40]);
    set_vector(&mut wai_i0, 0xfffe, 0x8040);
    let mut irq = boot_rom(wai_i0, 0);
    let _ = irq
        .step(StepUnit::RunTo {
            master: CPU,
            pc: 0x00_8010,
        })
        .unwrap();
    let _ = expect_stop(&mut irq, end);
    let _ = irq.step(StepUnit::Instruction { master: CPU }).unwrap();
    let _ = expect_stop(&mut irq, end);

    let irq_step = irq.step(StepUnit::Instruction { master: CPU }).unwrap();
    let hit = expect_stop(&mut irq, end);
    assert!(hit.stops.iter().any(|s| {
        s.rule_id == irq_step
            && s.activity
                .as_ref()
                .is_some_and(|act| act.interrupt_accepted && act.exception_vector == Some(0xfe))
    }));
    assert_eq!(irq.system().snes_pc(), 0x00_8040);

    let out = irq.step(StepUnit::Out { master: CPU }).unwrap();
    let hit = expect_stop(&mut irq, end);
    assert!(hit.stops.iter().any(|s| s.rule_id == out));
    assert_eq!(irq.system().snes_pc(), 0x00_8011);
    assert_eq!(irq.system().snes_registers().a & 0xff, 0x99);
}

#[test]
fn scpu_step_brk_and_cop_exceptions() {
    let mut rom = lorom_with_program(&[
        0x18, 0xfb, // $8000: CLC; XCE
        0x00, 0x00, // $8002: BRK #$00
        0x02, 0x00, // $8004: COP #$00
        0xdb, // $8006: STP
    ]);
    rom[0x50..0x53].copy_from_slice(&[0xa9, 0xaa, 0x40]); // $8050: LDA #$AA; RTI
    rom[0x60..0x63].copy_from_slice(&[0xa9, 0xbb, 0x40]); // $8060: LDA #$BB; RTI
    set_vector(&mut rom, 0xffe6, 0x8050);
    set_vector(&mut rom, 0xffe4, 0x8060);
    let end = Time::snes_master(20_000);

    let mut session = boot_rom(rom, 0);
    let _ = session
        .step(StepUnit::RunTo {
            master: CPU,
            pc: 0x00_8002,
        })
        .unwrap();
    let _ = expect_stop(&mut session, end);
    let _ = session.step(StepUnit::Instruction { master: CPU }).unwrap();
    let _ = expect_stop(&mut session, end);
    assert_eq!(session.system().snes_pc(), 0x00_8050);

    let _ = session.step(StepUnit::Out { master: CPU }).unwrap();
    let _ = expect_stop(&mut session, end);
    assert_eq!(session.system().snes_pc(), 0x00_8004);
    assert_eq!(session.system().snes_registers().a & 0xff, 0xaa);

    let cop_over = session.step(StepUnit::Over { master: CPU }).unwrap();
    let hit = expect_stop(&mut session, end);
    assert!(hit.stops.iter().any(|s| s.rule_id == cop_over));
    assert_eq!(session.system().snes_pc(), 0x00_8006);
    assert_eq!(session.system().snes_registers().a & 0xff, 0xbb);
}

#[test]
fn observed_call_stack_scpu() {
    let mut rom = lorom_with_program(&[
        0x18, 0xfb, // $8000: CLC; XCE
        0x22, 0x20, 0x80, 0x00, // $8002: JSL $008020
        0xdb, // $8006: STP
    ]);
    rom[0x20..0x24].copy_from_slice(&[0x20, 0x30, 0x80, 0x6b]); // $8020: JSR $8030; RTL
    rom[0x30..0x33].copy_from_slice(&[0x00, 0x00, 0x60]); // $8030: BRK #$00; RTS
    rom[0x40..0x42].copy_from_slice(&[0xea, 0x40]); // $8040: NOP; RTI
    set_vector(&mut rom, 0xffe6, 0x8040);

    let mut session = boot_rom(rom, 0);
    assert!(!session.call_stack_tracking());
    assert!(session.call_stack(CPU).is_none());
    assert!(session.call_history(CPU).is_none());

    session.set_call_stack_tracking(true);
    let end = Time::snes_master(20_000);
    let _ = session
        .step(StepUnit::RunTo {
            master: CPU,
            pc: 0x00_8040,
        })
        .unwrap();
    let _ = expect_stop(&mut session, end);

    let frames = session.call_stack(CPU).unwrap();
    assert_eq!(frames.len(), 3);
    assert_eq!(frames[0].kind, SnesCallKind::LongCall);
    assert_eq!(frames[0].call_pc, 0x00_8002);
    assert_eq!(frames[0].target_pc, 0x00_8020);
    assert_eq!(frames[0].return_pc, 0x00_8006);
    assert_eq!(frames[1].kind, SnesCallKind::Call);
    assert_eq!(frames[1].target_pc, 0x00_8030);
    assert_eq!(frames[2].kind, SnesCallKind::SoftwareInterrupt(0x00));
    assert_eq!(frames[2].target_pc, 0x00_8040);

    let _ = session
        .step(StepUnit::RunTo {
            master: CPU,
            pc: 0x00_8006,
        })
        .unwrap();
    let _ = expect_stop(&mut session, end);
    assert!(session.call_stack(CPU).unwrap().is_empty());
    let history = session.call_history(CPU).unwrap();
    assert!(!history.approximate);
    assert_eq!(history.events.len(), 6);
    assert!(matches!(history.events[0].0.flow, StackFlow::Call { .. }));
    assert!(matches!(
        history.events[2].0.flow,
        StackFlow::Exception { .. }
    ));
    assert!(matches!(history.events[5].0.flow, StackFlow::Return { .. }));
}

#[test]
fn observed_call_stack_spc700() {
    let mut session = boot_rom(lorom_with_program(&[0xdb]), 0);
    session.set_call_stack_tracking(true);
    session
        .edit_memory(
            ARAM,
            0x0200,
            &[
                0x8f, 0x00, 0xf1, // $0200: MOV $F1,#$00 (disable IPL)
                0x3f, 0x20, 0x02, // $0203: CALL $0220
                0xff, // $0206: STOP
            ],
        )
        .unwrap();
    session
        .edit_memory(ARAM, 0x0220, &[0x4f, 0x10, 0x6f]) // $0220: PCALL $10; RET
        .unwrap();
    session
        .edit_memory(ARAM, 0xff10, &[0x11, 0x6f]) // $FF10: TCALL 1; RET
        .unwrap();
    session
        .edit_memory(ARAM, 0x0240, &[0x0f, 0x6f]) // $0240: BRK; RET
        .unwrap();
    session
        .edit_memory(ARAM, 0x0250, &[0x00, 0x7f]) // $0250: NOP; RETI
        .unwrap();
    session
        .edit_memory(ARAM, 0xffdc, &[0x40, 0x02, 0x50, 0x02])
        .unwrap();
    session
        .poke_register(RegisterPoke {
            master: SMP,
            name: "PC",
            value: 0x0200,
        })
        .unwrap();

    let end = Time::snes_apu(40_000);
    let _ = session
        .step(StepUnit::RunTo {
            master: SMP,
            pc: 0x0250,
        })
        .unwrap();
    let _ = expect_stop(&mut session, end);

    let frames = session.call_stack(SMP).unwrap();
    assert_eq!(frames.len(), 4);
    assert_eq!(frames[0].kind, SnesCallKind::Call);
    assert_eq!(frames[1].kind, SnesCallKind::PageCall);
    assert_eq!(frames[2].kind, SnesCallKind::TableCall(1));
    assert_eq!(frames[3].kind, SnesCallKind::SoftwareInterrupt(0x0f));

    let _ = session
        .step(StepUnit::RunTo {
            master: SMP,
            pc: 0x0206,
        })
        .unwrap();
    let _ = expect_stop(&mut session, end);
    assert!(session.call_stack(SMP).unwrap().is_empty());

    session.set_call_stack_tracking(false);
    assert!(session.call_stack(SMP).is_none());
    assert!(session.call_history(SMP).is_none());
}

#[test]
fn cdl_assisted_disassembly_scpu_width_hints() {
    let mut rom = lorom_with_program(&[
        0x18, 0xfb, // $8000: CLC; XCE
        0xc2, 0x30, // $8002: REP #$30 (M=0, X=0)
        0xa9, 0x34, 0x12, // $8004: LDA #$1234
        0xa2, 0x78, 0x56, // $8007: LDX #$5678
        0x8d, 0x00, 0x01, // $800A: STA $0100
        0x20, 0x30, 0x80, // $800D: JSR $8030 (16-bit)
        0xe2, 0x30, // $8010: SEP #$30 (M=1, X=1)
        0x20, 0x30, 0x80, // $8012: JSR $8030 (8-bit)
        0xdb, // $8015: STP
    ]);
    rom[0x30..0x32].copy_from_slice(&[0xea, 0x60]);

    let mut session = boot_rom(rom, 0);
    assert!(session.cdl_config().is_none());
    assert_eq!(session.cdl_read(ROM, 0, 1), Err(DebugError::Unavailable));
    assert_eq!(session.trace_cpus(), CPU_MASK.union(SMP_MASK));

    session
        .set_cdl_logging(Some(CdlConfig {
            cpus: CPU_MASK.union(SMP_MASK),
        }))
        .unwrap();
    let _ = session
        .step(StepUnit::RunTo {
            master: CPU,
            pc: 0x00_8015,
        })
        .unwrap();
    let _ = expect_stop(&mut session, Time::snes_master(20_000));

    assert_eq!(
        session.cdl_width_hint(0x00_8004),
        Some(SnesWidthHint::NATIVE_M16_X16)
    );
    let lines = session.listing(CPU, 0x00_8004, 2).unwrap();
    assert_eq!(lines[0].bytes, [0xa9, 0x34, 0x12]);
    assert_eq!(lines[0].text, "Lda #$1234");
    assert_eq!(lines[1].bytes, [0xa2, 0x78, 0x56]);
    assert_eq!(lines[1].text, "Ldx #$5678");

    let shared_hint = session.cdl_width_hint(0x00_8030).unwrap();
    assert!(shared_hint.is_ambiguous());
    assert_eq!(shared_hint.m_flag(), None);
    assert_eq!(shared_hint.x_flag(), None);

    assert_eq!(
        session.cdl_read(ROM, 0x04, 3).unwrap(),
        [CdlFlags::CODE, CdlFlags::OPERAND, CdlFlags::OPERAND]
    );
    assert_eq!(
        session.cdl_read(WRAM, 0x0100, 2).unwrap(),
        [CdlFlags::DATA_WRITE, CdlFlags::DATA_WRITE]
    );

    session.set_cdl_logging(None).unwrap();
    let fallback = session.listing(CPU, 0x00_8004, 1).unwrap();
    assert_eq!(fallback[0].bytes, [0xa9, 0x34]);
    assert_eq!(fallback[0].text, "Lda #$34");
}

#[test]
fn spc700_cdl_and_full_listing_parity() {
    let mut session = boot_rom(lorom_with_program(&[0xdb]), 0);
    session
        .edit_memory(
            ARAM,
            0x0200,
            &[
                0xe8, 0x00, // $0200: MOV A,#$00
                0xc5, 0x00, 0x02, // $0202: MOV $0200,A (modifies executed opcode)
                0xe4, 0x50, // $0205: MOV A,$50
                0xff, // $0207: STOP
            ],
        )
        .unwrap();
    session
        .poke_register(RegisterPoke {
            master: SMP,
            name: "PC",
            value: 0x0200,
        })
        .unwrap();
    session
        .set_cdl_logging(Some(CdlConfig { cpus: SMP_MASK }))
        .unwrap();

    let listing = session.listing(SMP, 0x0200, 4).unwrap();
    assert_eq!(listing[0].text, "MOV A,#$00");
    assert_eq!(listing[1].text, "MOV $0200,A");
    assert_eq!(listing[2].text, "MOV A,$50");
    assert_eq!(listing[3].text, "STOP");

    let _ = session.run_until(Time::snes_apu(20_000)).unwrap();
    let aram_code = session.cdl_read(ARAM, 0x0200, 2).unwrap();
    assert_eq!(
        aram_code[0],
        CdlFlags::CODE | CdlFlags::DATA_WRITE | CdlFlags::MODIFIED_CODE
    );
    assert_eq!(aram_code[1], CdlFlags::OPERAND);
    assert_eq!(
        session.cdl_read(ARAM, 0x0050, 1).unwrap(),
        [CdlFlags::DATA_READ]
    );
    assert!(session.cdl_summary().unwrap().ram_code_writes >= 1);
}

#[test]
fn mutation_contract_memory_edits_refusals_and_undo_redo() {
    let mut session = boot_rom(lorom_with_program(&[0xad, 0x10, 0x00, 0xdb]), 0x2000);
    assert_eq!(
        session.editable_spaces(),
        [WRAM, SRAM, ARAM, VRAM, CGRAM, OAM]
    );

    let _ = session
        .step(StepUnit::RunTo {
            master: CPU,
            pc: 0x00_8000,
        })
        .unwrap();
    let _ = expect_stop(&mut session, Time::snes_master(2000));

    let mut peeks = [0u8; 2];
    session.peek(LOGICAL, 0x00_2180, &mut peeks[..1]).unwrap();
    session.peek(LOGICAL, 0x00_2180, &mut peeks[1..]).unwrap();
    assert_eq!(peeks[0], peeks[1]);

    for (space, addr) in [
        (ROM, 0),
        (DSP, 0),
        (LOGICAL, 0x00_2180),
        (LOGICAL, 0x00_8000),
        (SMP_LOGICAL, 0x00f1),
        (SMP_LOGICAL, 0xffc0),
    ] {
        assert_eq!(
            session.edit_memory(space, addr, &[1]),
            Err(DebugError::Refused)
        );
    }
    assert_eq!(session.outside_writes(), 0);

    session.edit_memory(WRAM, 0x10, &[0xab, 0xcd]).unwrap();
    assert_eq!(session.outside_writes(), 1);
    session.edit_memory(WRAM, 0x10, &[0xab, 0xcd]).unwrap();
    assert_eq!(session.outside_writes(), 1);
    let view = session.mutation_transcript().unwrap();
    assert_eq!(view.entries.len(), 1);
    assert!(view.can_undo && !view.can_redo);

    session.undo_mutation().unwrap();
    assert_eq!(
        &session.system().snes_memory(Memory::Wram)[0x10..0x12],
        &[0, 0]
    );
    session.redo_mutation().unwrap();
    assert_eq!(
        &session.system().snes_memory(Memory::Wram)[0x10..0x12],
        &[0xab, 0xcd]
    );

    session
        .edit_memory(LOGICAL, 0x7e_0020, &[0x12, 0x34])
        .unwrap();
    assert_eq!(session.system().snes_peek(0x7e_0020), Some(0x12));
    let cut = session.system().cut();
    assert_eq!(
        session.write(
            WRAM,
            0x30,
            1,
            0x55,
            Time {
                domain: cut.domain,
                edge: cut.edge + 1,
            },
        ),
        Err(DebugError::InvalidTarget)
    );
    assert_eq!(
        session.write(
            WRAM,
            0x30,
            1,
            0x55,
            Time {
                domain: cut.domain,
                edge: cut.edge - 1,
            },
        ),
        Err(DebugError::Refused)
    );
    session.write(WRAM, 0x30, 1, 0x55, cut).unwrap();
    let last = session
        .mutation_transcript()
        .unwrap()
        .entries
        .pop()
        .unwrap();
    assert_eq!(last.origin, MutationOrigin::GdbWrite);
}

#[test]
fn mutation_contract_register_pokes() {
    let mut session = boot_rom(lorom_with_program(&[0xad, 0x10, 0x00, 0xdb]), 0x2000);
    let _ = session
        .step(StepUnit::RunTo {
            master: CPU,
            pc: 0x00_8000,
        })
        .unwrap();
    let _ = expect_stop(&mut session, Time::snes_master(2000));

    assert_eq!(
        session.poke_register(RegisterPoke {
            master: CPU,
            name: "V",
            value: 1,
        }),
        Err(DebugError::Refused)
    );
    session
        .poke_registers(&[
            RegisterPoke {
                master: CPU,
                name: "E",
                value: 0,
            },
            RegisterPoke {
                master: CPU,
                name: "M",
                value: 0,
            },
            RegisterPoke {
                master: CPU,
                name: "A",
                value: 0x1234,
            },
        ])
        .unwrap();
    assert!(!session.system().snes_registers().e);
    assert_eq!(session.system().snes_registers().a, 0x1234);
    session.undo_mutation().unwrap();
    assert!(session.system().snes_registers().e);
    assert_eq!(session.system().snes_registers().a, 0);

    // Mid-instruction register poke is refused (stop on LDA $0010 read strobe).
    let rd = session
        .set_rule(watch_rule(
            CPU,
            0x00_0010,
            0x00_0010,
            AccessKind::Read,
            None,
        ))
        .unwrap();
    let hit = expect_stop(&mut session, Time::snes_master(20_000));
    assert!(hit.stops.iter().any(|s| s.rule_id == rd));
    assert_eq!(
        session.poke_register(RegisterPoke {
            master: CPU,
            name: "A",
            value: 0x99,
        }),
        Err(DebugError::Unavailable)
    );
}

#[test]
fn zero_overhead_disabled_observer_equivalence() {
    // Tools OFF vs ON produce bit-identical machine state.
    let mut rom = lorom_with_program(&[
        0x18, 0xfb, 0xa9, 0x12, 0x8d, 0x00, 0x01, 0x20, 0x20, 0x80, 0xdb,
    ]);
    rom[0x20..0x25].copy_from_slice(&[0xe8, 0x8e, 0x01, 0x01, 0x60]);
    let mut plain = boot_rom(rom.clone(), 0x2000);
    let mut observed = boot_rom(rom, 0x2000);
    assert!(!plain.is_observing());
    observed.set_call_stack_tracking(true);
    observed
        .set_cdl_logging(Some(CdlConfig {
            cpus: CPU_MASK.union(SMP_MASK),
        }))
        .unwrap();
    let _ = observed
        .set_rule(watch_rule(
            CPU,
            0x00_00ff,
            0x00_00ff,
            AccessKind::Write,
            Some(0xff),
        ))
        .unwrap();
    let _ = observed
        .set_rule(watch_rule(
            SMP,
            0x00ff,
            0x00ff,
            AccessKind::Write,
            Some(0xff),
        ))
        .unwrap();

    let horizon = Time::snes_master(5_000);
    assert_eq!(plain.run_until(horizon).unwrap(), None);
    assert_eq!(observed.run_until(horizon).unwrap(), None);
    let snapshot = |s: &SnesDebugSession| {
        let mut buf = vec![0u8; s.system().snes_positional_len()];
        let mut scratch = s.system().state_scratch();
        s.system()
            .save_snes_positional(&mut buf, &mut scratch)
            .unwrap();
        buf
    };
    assert_eq!(snapshot(&plain), snapshot(&observed));
}

#[test]
fn super_fx_context_and_breakpoint_through_the_session() {
    let mut program = Vec::new();
    for (register, value) in [
        (0x3100_u16, 0xd0),
        (0x3101, 0),
        (0x3102, 1),
        (0x310f, 1),
        (0x301e, 0),
        (0x301f, 0),
    ] {
        let [lo, hi] = register.to_le_bytes();
        program.extend([0xa9, value, 0x8d, lo, hi]);
    }
    program.push(0xdb);
    let system = System::<Snes>::snes_boot(
        Board::default(),
        Mapper::SuperFx {
            revision: GsuRevision::Gsu2,
            battery: false,
        },
        lorom_with_program(&program).into_boxed_slice(),
        0x8000,
        PowerOnPolicy::Zeroed,
        INSTANCE,
    )
    .unwrap();
    let mut session = SnesDebugSession::new(system);
    assert!(
        session
            .cpus()
            .iter()
            .any(|cpu| cpu.source == GSU && cpu.space == GSU_LOGICAL)
    );
    assert_eq!(session.memory_len(GSU_CACHE), Some(512));
    assert_eq!(session.memory_len(GSU_RAM), Some(0x8000));
    let id = session.set_rule(pc_rule(GSU, 0)).unwrap();
    let end = Time::snes_master(2000);
    let hit = expect_stop(&mut session, end);
    assert!(
        hit.stops
            .iter()
            .any(|s| s.rule_id == id && s.detail == StopDetail::Instruction { pc: 0 })
    );
    let location = session.location(GSU).unwrap();
    assert_eq!(location.bytes, [0xd0]);
    assert_eq!(session.listing(GSU, 0, 1).unwrap()[0].text, "INC R0");
    assert_eq!(session.registers(GSU).unwrap()[0].value, 0);
    let mut peek = [0; 1];
    for space in [GSU_CACHE, GSU_LOGICAL] {
        session.peek(space, 0, &mut peek).unwrap();
        assert_eq!(peek, [0xd0]);
    }
    assert!(session.run_until(end).unwrap().is_none());
    assert_eq!(session.registers(GSU).unwrap()[0].value, 1);
}
