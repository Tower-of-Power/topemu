// SPDX-License-Identifier: MPL-2.0
//! Debugger integration tests for Capcom Cx4 (`HG51B169`) in `SnesDebugSession`:
//! CPU context, disassembly, registers, memory peeks, PC breakpoints, and single-stepping.

use core::num::NonZeroU64;
use top_core::{
    System, Time,
    snes::{
        Board, BootMode, Cx4BoardSpec, Cx4FirmwareInput, IplRequest, Snes, SnesExt,
        board::PowerOnPolicy, snes_cx4_synthetic_data_rom,
    },
};
use top_host_api::{
    Probe, Rule, RuleSelector, StepUnit, StopDetail,
    snes::{CX4, CX4_DATA_ROM, CX4_PRAM, CX4_RAM},
};
use top_session::SnesDebugSession;

const INSTANCE: NonZeroU64 = NonZeroU64::new(0x9280_DB01).unwrap();

fn emit_sta(code: &mut Vec<u8>, addr: u16, val: u8) {
    let [lo, hi] = addr.to_le_bytes();
    code.extend_from_slice(&[0xA9, val, 0x8D, lo, hi]);
}

fn boot_cx4_debug() -> SnesDebugSession {
    let mut cpu = Vec::new();
    // Configure Cx4 base = $01:8000, start page = 0, start PC = 0, then spin.
    emit_sta(&mut cpu, 0x7F49, 0x00);
    emit_sta(&mut cpu, 0x7F4A, 0x80);
    emit_sta(&mut cpu, 0x7F4B, 0x01);
    emit_sta(&mut cpu, 0x7F4D, 0x00);
    emit_sta(&mut cpu, 0x7F4E, 0x00);
    emit_sta(&mut cpu, 0x7F4F, 0x00);
    // Infinite JMP $801E loop on S-CPU.
    let loop_pc = 0x8000u16 + u16::try_from(cpu.len()).unwrap();
    let [lo, hi] = loop_pc.to_le_bytes();
    cpu.extend_from_slice(&[0x4C, lo, hi]);

    let dsp: &[u16] = &[
        0x6411, // 0: LD A, #$11
        0xE060, // 1: ST R0, A
        0x6422, // 2: LD A, #$22
        0xE061, // 3: ST R1, A
        0xFC00, // 4: HALT
    ];

    let mut rom = vec![0u8; 0x1_0000];
    rom[..cpu.len()].copy_from_slice(&cpu);
    rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
    for (i, &w) in dsp.iter().enumerate() {
        let off = 0x8000 + i * 2;
        rom[off..off + 2].copy_from_slice(&w.to_le_bytes());
    }

    let (data_bytes, fw_spec) = snes_cx4_synthetic_data_rom(&[0x12_3456, 0xAB_CDEF]);

    let sys = System::<Snes>::snes_boot_with_cx4_spec(
        Board::default(),
        Cx4BoardSpec::SINGLE_ROM,
        rom.into_boxed_slice(),
        &fw_spec,
        Cx4FirmwareInput::Single(&data_bytes),
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
    .expect("Cx4 debug fixture boot");

    SnesDebugSession::new(sys)
}

#[test]
fn cx4_debugger_context_disassembly_memory_and_breakpoints() {
    let mut session = boot_cx4_debug();

    // CPU context, source, and memory spaces exposed.
    assert!(session.cpus().iter().any(|cpu| cpu.source == CX4));
    assert!(session.sources().iter().any(|&(src, _)| src == CX4));
    assert!(
        session
            .address_spaces()
            .iter()
            .any(|&(space, _)| space == CX4_PRAM)
    );
    assert!(
        session
            .address_spaces()
            .iter()
            .any(|&(space, _)| space == CX4_RAM)
    );
    assert!(
        session
            .address_spaces()
            .iter()
            .any(|&(space, _)| space == CX4_DATA_ROM)
    );

    // Peek verified data ROM word 0 ($123456 -> [0x56, 0x34, 0x12]).
    let mut rom_word = [0u8; 3];
    session.peek(CX4_DATA_ROM, 0, &mut rom_word).unwrap();
    assert_eq!(rom_word, [0x56, 0x34, 0x12]);

    // Set PC breakpoint at logical word PC $000002 (before `LD A, #$22`).
    let bp = session
        .set_rule(Rule {
            source: CX4,
            selector: RuleSelector::Instruction { pc: 2 },
        })
        .expect("set Cx4 PC breakpoint");

    let stop = session
        .run_until(Time::snes_master(20_000))
        .expect("run to breakpoint")
        .expect("breakpoint must stop");
    assert!(stop.stops.iter().any(|hit| {
        hit.source == CX4 && hit.rule_id == bp && hit.detail == StopDetail::Instruction { pc: 2 }
    }));

    // At PC=2: A=$11, R0=$11, R1=0; listing decodes cached instructions cleanly.
    let loc = session.location(CX4).expect("Cx4 location");
    assert_eq!(loc.pc, 2);
    assert_eq!(loc.bytes, 0x6422u16.to_le_bytes());

    let rows = session.listing(CX4, 0, 5).expect("Cx4 listing");
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0].text, "LD A, #$11");
    assert_eq!(rows[1].text, "ST R0, A");
    assert_eq!(rows[2].text, "LD A, #$22");
    assert_eq!(rows[3].text, "ST R1, A");
    assert_eq!(rows[4].text, "HALT");

    let regs = session.registers(CX4).expect("Cx4 registers");
    let reg_val = |name: &str| regs.iter().find(|r| r.name == name).map(|r| r.value);
    assert_eq!(reg_val("PC"), Some(2));
    assert_eq!(reg_val("A"), Some(0x11));
    assert_eq!(reg_val("R0"), Some(0x11));
    assert_eq!(reg_val("R1"), Some(0x00));

    // Program cache RAM holds the fetched words. The first miss fills the page
    // that is not selected, so they are in the second 512-byte page.
    let mut pram_word = [0u8; 2];
    session.peek(CX4_PRAM, 512, &mut pram_word).unwrap();
    assert_eq!(u16::from_le_bytes(pram_word), 0x6411);

    // Single-step past PC=2 (`LD A, #$22`) -> A=$22, PC=3.
    let step_id = session
        .step(StepUnit::Instruction { master: CX4 })
        .expect("step Cx4 instruction");
    let step_stop = session
        .run_until(Time::snes_master(20_000))
        .expect("run Cx4 step")
        .expect("step must stop");
    assert!(
        step_stop
            .stops
            .iter()
            .any(|hit| hit.source == CX4 && hit.rule_id == step_id)
    );
    let regs_after = session.registers(CX4).expect("Cx4 registers after step");
    assert_eq!(
        regs_after.iter().find(|r| r.name == "A").map(|r| r.value),
        Some(0x22)
    );
    assert_eq!(session.location(CX4).unwrap().pc, 3);
}
