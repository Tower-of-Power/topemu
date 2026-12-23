// SPDX-License-Identifier: MPL-2.0
//! Debugger integration tests for NEC DSP (`uPD7725` / `uPD96050`) in
//! `SnesDebugSession`: CPU context, disassembly, registers, memory peeks,
//! PC breakpoints, and single-stepping.

use core::num::NonZeroU64;
use top_core::{
    System, Time,
    snes::{
        Board, BootMode, IplRequest, NecBoardSpec, NecBusMap, NecChip, NecDataEncoding,
        NecFirmwareInput, NecProgramEncoding, Snes, SnesExt, board::PowerOnPolicy, cart::Mapper,
        nec_pack_program_word, snes_nec_digest_firmware_pair,
    },
};
use top_host_api::{
    Probe, Rule, RuleSelector, StepUnit, StopDetail,
    snes::{NEC_DATA_ROM, NEC_DRAM, NEC_DSP, NEC_PRAM},
};
use top_session::SnesDebugSession;

const INSTANCE: NonZeroU64 = NonZeroU64::new(0x9240_DB01).unwrap();
const LOROM: Mapper = Mapper::LoRom {
    lower_rom: false,
    full_sram: false,
};

const fn enc_ld(imm: u16, dst: u8) -> u32 {
    let [lo, hi] = imm.to_le_bytes();
    let w = u32::from_le_bytes([lo, hi, 0, 0]);
    let d = u32::from_le_bytes([dst & 0xF, 0, 0, 0]);
    (3u32 << 22) | (w << 6) | d
}

const fn enc_jp(brch: u16, page: u8, na: u16) -> u32 {
    let [blo, bhi] = (brch & 0x1FF).to_le_bytes();
    let b = u32::from_le_bytes([blo, bhi, 0, 0]);
    let [nlo, nhi] = (na & 0x7FF).to_le_bytes();
    let n = u32::from_le_bytes([nlo, nhi, 0, 0]);
    let p = u32::from_le_bytes([page & 3, 0, 0, 0]);
    (2u32 << 22) | (b << 13) | (n << 2) | p
}

fn boot_nec_debug() -> SnesDebugSession {
    let chip = NecChip::Dsp1;
    let mut prog = vec![0u8; chip.prog_bytes()];
    let words = [
        enc_ld(0x1111, 0x1), // 0: LD A, #$1111
        enc_ld(0x2222, 0x2), // 1: LD B, #$2222
        enc_ld(0x3333, 0xF), // 2: LD RAM, #$3333
        enc_jp(0x100, 0, 3), // 3: JMP $0003
    ];
    for (idx, &word) in words.iter().enumerate() {
        let base = idx * 3;
        prog[base..base + 3].copy_from_slice(&nec_pack_program_word(word));
    }
    let mut data = vec![0u8; chip.data_bytes()];
    data[0..2].copy_from_slice(&0xBEEF_u16.to_le_bytes());

    let pair = snes_nec_digest_firmware_pair(
        "dbg-dsp1",
        "dbg-dsp1-program",
        "dbg-dsp1-data",
        &prog,
        &data,
    );

    let mut rom = vec![0xEAu8; 0x8000];
    rom[0..3].copy_from_slice(&[0x4C, 0x00, 0x80]);
    rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000_u16.to_le_bytes());

    let sys = System::<Snes>::snes_boot_with_nec_pair(
        Board::default(),
        NecBoardSpec {
            chip,
            bus_map: NecBusMap::LoRomUpper,
            mapper: LOROM,
            sram_bytes: 0,
            pcb: Some("SHVC-1B0N-01"),
        },
        rom.into_boxed_slice(),
        &pair,
        NecFirmwareInput::Split {
            program: Some(&prog),
            program_encoding: NecProgramEncoding::PackedLe,
            data: Some(&data),
            data_encoding: NecDataEncoding::PackedLe,
        },
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
    .expect("NEC debug fixture boot");

    SnesDebugSession::new(sys)
}

#[test]
fn nec_dsp_debugger_context_disassembly_memory_and_breakpoints() {
    let mut session = boot_nec_debug();

    // CPU context and address spaces exposed.
    assert!(session.cpus().iter().any(|cpu| cpu.source == NEC_DSP));
    assert!(session.sources().iter().any(|&(src, _)| src == NEC_DSP));
    assert!(
        session
            .address_spaces()
            .iter()
            .any(|&(space, _)| space == NEC_PRAM)
    );
    assert!(
        session
            .address_spaces()
            .iter()
            .any(|&(space, _)| space == NEC_DRAM)
    );
    assert!(
        session
            .address_spaces()
            .iter()
            .any(|&(space, _)| space == NEC_DATA_ROM)
    );

    // Listing, location, and memory peeks.
    let loc = session.location(NEC_DSP).expect("NEC DSP location");
    assert_eq!(loc.pc, 0);
    assert_eq!(loc.bytes.len(), 3);

    let rows = session.listing(NEC_DSP, 0, 4).expect("NEC DSP listing");
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].text, "LD A, #$1111");
    assert_eq!(rows[1].text, "LD B, #$2222");
    assert_eq!(rows[2].text, "LD RAM, #$3333");
    assert_eq!(rows[3].text, "JMP $0003");

    let mut data_word = [0u8; 2];
    session.peek(NEC_DATA_ROM, 0, &mut data_word).unwrap();
    assert_eq!(u16::from_le_bytes(data_word), 0xBEEF);

    // Set PC breakpoint at word $0002 (before LD RAM, #$3333).
    let bp = session
        .set_rule(Rule {
            source: NEC_DSP,
            selector: RuleSelector::Instruction { pc: 2 },
        })
        .expect("set NEC PC breakpoint");

    let stop = session
        .run_until(Time::snes_master(500))
        .expect("run to breakpoint")
        .expect("breakpoint must stop");
    assert!(stop.stops.iter().any(|hit| {
        hit.source == NEC_DSP
            && hit.rule_id == bp
            && hit.detail == StopDetail::Instruction { pc: 2 }
    }));

    // Inspect registers at breakpoint: A=$1111, B=$2222, PC=2, RAM[0] still 0.
    let regs = session.registers(NEC_DSP).expect("NEC registers");
    let reg_val = |name: &str| regs.iter().find(|r| r.name == name).map(|r| r.value);
    assert_eq!(reg_val("PC"), Some(2));
    assert_eq!(reg_val("A"), Some(0x1111));
    assert_eq!(reg_val("B"), Some(0x2222));

    let mut dram_word = [0u8; 2];
    session.peek(NEC_DRAM, 0, &mut dram_word).unwrap();
    assert_eq!(u16::from_le_bytes(dram_word), 0x0000);

    // Single-step past word $0002 -> RAM[0] becomes $3333 and PC becomes $0003.
    let step_id = session
        .step(StepUnit::Instruction { master: NEC_DSP })
        .expect("step NEC instruction");
    let step_stop = session
        .run_until(Time::snes_master(500))
        .expect("run NEC step")
        .expect("step must stop");
    assert!(
        step_stop
            .stops
            .iter()
            .any(|hit| hit.source == NEC_DSP && hit.rule_id == step_id)
    );
    session.peek(NEC_DRAM, 0, &mut dram_word).unwrap();
    assert_eq!(u16::from_le_bytes(dram_word), 0x3333);
    assert_eq!(session.location(NEC_DSP).unwrap().pc, 3);
}
