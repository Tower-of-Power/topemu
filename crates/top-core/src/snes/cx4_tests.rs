// SPDX-License-Identifier: MPL-2.0
//! Clean-room Stage 2 integration fixtures for the Capcom Cx4 (`HG51B169`),
//! covering every synthetic fixture listed in `crates/top-snes/src/chips/cx4.rs`.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_state::file::Directory;
use top_time::Time;

use super::{
    Board, BootError, BootMode, CX4_DATA_ROM_BYTES, CX4_DUAL_ROM_BYTES, CX4_SINGLE_ROM_MAX_BYTES,
    Cx4BoardSpec, Cx4FirmwareError, Cx4FirmwareInput, DebugRequest, IplRequest, Snes, SnesDebugExt,
    SnesExt, SnesRunExt, SnesStateExt, StopOutcome, board::PowerOnPolicy, cart::Mapper,
    cx4_pack_data_rom_word, cx4_unpack_data_rom_word, snes_cx4_cycle_budget,
    snes_cx4_synthetic_data_rom,
};
use crate::{System, snes::assert_play_matches_reference};

const INSTANCE: NonZeroU64 = NonZeroU64::new(0x0928_C401).unwrap();

fn put_cx4_words(rom: &mut [u8], byte_offset: usize, words: &[u16]) {
    for (i, &w) in words.iter().enumerate() {
        let off = byte_offset + i * 2;
        rom[off..off + 2].copy_from_slice(&w.to_le_bytes());
    }
}

/// Emit 65C816 code: `LDA #val; STA abs` (8-bit emulation mode).
fn emit_sta(code: &mut Vec<u8>, addr: u16, val: u8) {
    let [lo, hi] = addr.to_le_bytes();
    code.extend_from_slice(&[0xA9, val, 0x8D, lo, hi]);
}

/// Emit 65C816 code to start the Cx4 at `base` (24-bit), `page` (15-bit), `pc` (8-bit).
fn emit_cx4_start(code: &mut Vec<u8>, base: u32, page: u16, pc: u8) {
    let [b0, b1, b2, _] = base.to_le_bytes();
    let [p0, p1] = page.to_le_bytes();
    emit_sta(code, 0x7F49, b0);
    emit_sta(code, 0x7F4A, b1);
    emit_sta(code, 0x7F4B, b2);
    emit_sta(code, 0x7F4D, p0);
    emit_sta(code, 0x7F4E, p1 & 0x7F);
    emit_sta(code, 0x7F4F, pc);
}

/// Emit 65C816 code to poll `$7F53` bit 6 (`running`) until clear.
fn emit_cx4_wait_halt(code: &mut Vec<u8>) {
    // loop: LDA $7F53; AND #$40; BNE loop (-7)
    code.extend_from_slice(&[0xAD, 0x53, 0x7F, 0x29, 0x40, 0xD0, 0xF9]);
}

fn boot_cx4(board: Board, spec: Cx4BoardSpec, rom: Vec<u8>, data_words: &[u32]) -> System<Snes> {
    let (data_bytes, fw_spec) = snes_cx4_synthetic_data_rom(data_words);
    System::<Snes>::snes_boot_with_cx4_spec(
        board,
        spec,
        rom.into_boxed_slice(),
        &fw_spec,
        Cx4FirmwareInput::Single(&data_bytes),
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
    .expect("synthetic Cx4 boot")
}

fn make_rom_with_cpu_and_cx4(cpu_code: &[u8], cx4_pages: &[(usize, &[u16])]) -> Vec<u8> {
    let mut rom = vec![0u8; 0x1_0000];
    rom[..cpu_code.len()].copy_from_slice(cpu_code);
    rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
    for &(byte_off, words) in cx4_pages {
        put_cx4_words(&mut rom, byte_off, words);
    }
    rom
}

#[test]
fn shared_ram_mirrors_register_lanes_and_internal_fold() {
    // S-CPU writes distinct signatures to $6000/$7000 mirrors, GPR windows, and starts Cx4.
    let mut cpu = Vec::new();
    emit_sta(&mut cpu, 0x6000, 0x11);
    emit_sta(&mut cpu, 0x7001, 0x22);
    emit_sta(&mut cpu, 0x6BFF, 0x33);
    // Write R0 = $654321 via $7F80..$7F82 and R15 = $FEDCBA via mirror $7FED..$7FEF.
    emit_sta(&mut cpu, 0x7F80, 0x21);
    emit_sta(&mut cpu, 0x7F81, 0x43);
    emit_sta(&mut cpu, 0x7F82, 0x65);
    emit_sta(&mut cpu, 0x7FED, 0xBA);
    emit_sta(&mut cpu, 0x7FEE, 0xDC);
    emit_sta(&mut cpu, 0x7FEF, 0xFE);
    // Write to host holes (ignored).
    emit_sta(&mut cpu, 0x7C00, 0xAA);
    emit_sta(&mut cpu, 0x7FB0, 0xBB);
    emit_sta(&mut cpu, 0x7FF0, 0xCC);
    // Start Cx4 at $01:8000 (ROM offset 0x8000), page 0, pc 0.
    emit_cx4_start(&mut cpu, 0x01_8000, 0, 0);
    emit_cx4_wait_halt(&mut cpu);
    cpu.push(0xDB); // STP

    // Cx4 program:
    // Read bytes at $000, $001, $FFF (folds to $BFF!) into RAM latch lanes L/M/H,
    // store RAM latch to R1, and write its 3 lanes to $C02/$C03/$C04 (fold to $802/$803/$804).
    let dsp: &[u16] = &[
        0x6400, // LD A, #$00
        0x6800, // RDRAM L, (A)     -> $11
        0x6401, // LD A, #$01
        0x6900, // RDRAM M, (A)     -> $22
        0x640F, // LD A, #$0F
        0xDC08, // SHL A, #$08      -> A = $000F00
        0xBCFF, // OR A, #$FF       -> A = $000FFF
        0x6A00, // RDRAM H, (A)     -> ($FFF -> $BFF) = $33
        0x600C, // LD A, RAM        -> A = $332211
        0xE061, // ST R1, A
        // Set DPR = $000C00 (via A=$0C << 8 -> ST DPR, A)
        0x640C, // LD A, #$0C
        0xDC08, // SHL A, #$08      -> A = $000C00
        0xE01C, // ST DPR, A
        0xEC02, // WRRAM (DPR+#$02), L -> $C02 -> $802 = $11
        0xED03, // WRRAM (DPR+#$03), M -> $C03 -> $803 = $22
        0xEE04, // WRRAM (DPR+#$04), H -> $C04 -> $804 = $33
        0xFC00, // HALT
    ];
    let rom = make_rom_with_cpu_and_cx4(&cpu, &[(0x8000, dsp)]);
    let mut sys = boot_cx4(Board::default(), Cx4BoardSpec::SINGLE_ROM, rom, &[]);
    let _ = sys.run_snes(Time::snes_master(40_000), DebugRequest::default(), &mut ());

    // Verify host mirrors and holes.
    assert_eq!(sys.snes_peek(0x00_7000), Some(0x11));
    assert_eq!(sys.snes_peek(0x80_6000), Some(0x11));
    assert_eq!(sys.snes_peek(0x00_6001), Some(0x22));
    assert_eq!(sys.snes_peek(0x00_7BFF), Some(0x33));
    assert_eq!(sys.snes_peek(0x00_7C00), Some(0x00));
    assert_eq!(sys.snes_peek(0x00_7FB0), Some(0x00));
    assert_eq!(sys.snes_peek(0x00_7FF0), Some(0x00));

    // Verify GPR mirrors and DSP fold writes ($C02..$C04 -> $802..$804).
    assert_eq!(sys.snes_peek(0x00_7FC0), Some(0x21));
    assert_eq!(sys.snes_peek(0x00_7FC1), Some(0x43));
    assert_eq!(sys.snes_peek(0x00_7FC2), Some(0x65));
    assert_eq!(sys.snes_peek(0x00_7FAD), Some(0xBA));
    assert_eq!(sys.snes_peek(0x00_7FAE), Some(0xDC));
    assert_eq!(sys.snes_peek(0x00_7FAF), Some(0xFE));

    let regs = sys.snes_cx4_registers().expect("Cx4 registers");
    assert_eq!(regs.r[0], 0x65_4321);
    assert_eq!(regs.r[1], 0x33_2211);
    assert_eq!(regs.r[15], 0xFE_DCBA);
    assert_eq!(sys.snes_peek(0x00_7802), Some(0x11));
    assert_eq!(sys.snes_peek(0x00_7803), Some(0x22));
    assert_eq!(sys.snes_peek(0x00_7804), Some(0x33));
}

const ARITH_DSP: &[u16] = &[
    // Case 1: $FFFFFF + 1 -> A=0, C=1, Z=1; verify via SKIP C=0 / Z=0 into R1=$11.
    0x6051, 0x8401, 0xE060, 0x2500, 0x6401, 0x2600, 0x8410, 0xE061,
    // Case 2: $7FFFFF + 1 -> A=$800000, N=1, V=1; verify via SKIP N=0 / V=0 into R3=$22.
    0x6057, 0x8401, 0xE062, 0x2700, 0x6402, 0x2400, 0x8420, 0xE063,
    // Case 3: $000000 - 1 -> A=$FFFFFF, C=0, N=1; verify via SKIP C=1 / N=0 into R5=$44.
    0x6400, 0x9401, 0xE064, 0x2501, 0x6404, 0x2700, 0x8440, 0xE065,
    // Case 4: signed -2 * 3 -> MULH=$FFFFFF, MULL=$FFFFFA, preserving Z=1 into R15=$77.
    0x6051, 0x9401, 0xE066, 0x6405, 0x5405, 0x6066, 0x9C03, 0x2600, 0x6477, 0xE06F, 0x6001, 0xE066,
    0x6002, 0xE067, // Case 5: SHR $800001 by 0, 1, 23, 24, 25, 32 -> R8..R13.
    0x6056, 0xBC01, 0xE06E, 0xC400, 0xE068, 0x606E, 0xC401, 0xE069, 0x606E, 0xC417, 0xE06A, 0x606E,
    0xC418, 0xE06B, 0x606E, 0xC419, 0xE06C, 0x606E, 0xC420, 0xE06D, 0xFC00,
];

#[test]
fn arithmetic_branch_flags_multiply_and_shifts() {
    let mut cpu = Vec::new();
    emit_cx4_start(&mut cpu, 0x01_8000, 0, 0);
    emit_cx4_wait_halt(&mut cpu);
    cpu.push(0xDB);

    let rom = make_rom_with_cpu_and_cx4(&cpu, &[(0x8000, ARITH_DSP)]);
    let mut sys = boot_cx4(Board::default(), Cx4BoardSpec::SINGLE_ROM, rom, &[]);
    let _ = sys.run_snes(Time::snes_master(40_000), DebugRequest::default(), &mut ());

    let regs = sys.snes_cx4_registers().expect("Cx4 registers");
    assert_eq!(regs.r[0], 0x00_0000);
    assert_eq!(regs.r[1], 0x11);
    assert_eq!(regs.r[2], 0x80_0000);
    assert_eq!(regs.r[3], 0x22);
    assert_eq!(regs.r[4], 0xFF_FFFF);
    assert_eq!(regs.r[5], 0x44);
    assert_eq!(regs.r[6], 0xFF_FFFF);
    assert_eq!(regs.r[7], 0xFF_FFFA);
    assert_eq!(regs.r[8], 0x80_0001);
    assert_eq!(regs.r[9], 0x40_0000);
    assert_eq!(regs.r[10], 0x00_0001);
    assert_eq!(regs.r[11], 0x80_0001);
    assert_eq!(regs.r[12], 0x80_0001);
    assert_eq!(regs.r[13], 0x80_0001);
    assert_eq!(regs.r[15], 0x77, "MUL must preserve Z flag");
}

#[test]
fn control_flow_loop_calls_page_wrap_stack_wrap_and_reserved_f800() {
    let mut cpu = Vec::new();
    // Preload logical page 0 into physical cache page 0 so wrapping at $FF enters page 1.
    emit_sta(&mut cpu, 0x7F49, 0x00);
    emit_sta(&mut cpu, 0x7F4A, 0x80);
    emit_sta(&mut cpu, 0x7F4B, 0x01);
    emit_sta(&mut cpu, 0x7F4D, 0x00);
    emit_sta(&mut cpu, 0x7F4E, 0x00);
    emit_sta(&mut cpu, 0x7F48, 0x00);
    emit_cx4_wait_halt(&mut cpu);
    emit_sta(&mut cpu, 0x7F4F, 0x00);
    emit_cx4_wait_halt(&mut cpu);
    cpu.push(0xDB);

    // Page 0:
    // - Counted loop (3 iterations): R0 counts iterations (should be 3), skipped write to R1 never runs.
    // - Near call -> sub at index $20, which does far call -> page 1 index $10, returns back.
    // - Reserved $F800 leaves A unchanged (Mesen2 inert $F800; DPR/RAM latch/P tested in top-hg51b).
    // - Jump to $FE, execute NOP/word at $FE, and wrap at $FF into page 1 index $00!
    let mut page0 = vec![0u16; 256];
    // Loop: R0 = 0, R2 = 3; loop: R0 += 1, R2 -= 1, SKIP Z=1, JMP loop
    page0[0] = 0x6400; // LD A, #$00
    page0[1] = 0xE060; // ST R0, A (count = 0)
    page0[2] = 0x6403; // LD A, #$03
    page0[3] = 0xE062; // ST R2, A (remaining = 3)
    // Index 4 (loop):
    page0[4] = 0x6060; // LD A, R0
    page0[5] = 0x8401; // ADD A, #$01
    page0[6] = 0xE060; // ST R0, A
    page0[7] = 0x6062; // LD A, R2
    page0[8] = 0x9401; // SUB A, #$01
    page0[9] = 0xE062; // ST R2, A
    page0[10] = 0x2601; // SKIP Z=1
    page0[11] = 0x0804; // JMP $04
    // Skipped write test: Z is 1 here -> SKIP Z=1 skips ST R1, A!
    page0[12] = 0x6477; // LD A, #$77
    page0[13] = 0x2601; // SKIP Z=1 (taken!)
    page0[14] = 0xE061; // ST R1, A (MUST BE SKIPPED -> R1 stays 0)
    // Near call to $20 (which does far call to page 1:$10)
    page0[15] = 0x2820; // CALL $20
    // Test reserved $F800 inertness: set A=$5A, P=$0001, DPR=$12, execute $F800, save A to R4.
    page0[16] = 0x6412; // LD A, #$12
    page0[17] = 0xE01C; // ST DPR, A
    page0[18] = 0x7C01; // LDPL #$01 (P = 1)
    page0[19] = 0x645A; // LD A, #$5A
    page0[20] = 0xF800; // Reserved $F800 (inert in Mesen2)
    page0[21] = 0xE064; // ST R4, A (must still be $5A)
    // Jump to $FE to test index $FF wrap from page 0 -> page 1 (P = 1).
    page0[22] = 0x08FE; // JMP $FE

    // Near subroutine at $20: far call to page 1:$10, then record R5=$99 and RET.
    page0[0x20] = 0x7C01; // LDPL #$01 (P = 1)
    page0[0x21] = 0x2910; // CALL P:$10 (far call to page 1:$10)
    page0[0x22] = 0x6499; // LD A, #$99
    page0[0x23] = 0xE065; // ST R5, A
    page0[0x24] = 0x3C00; // RET

    // Index $FE..$FF: wrap on $FF sets PB = P (= 1) and enters page 1:$00!
    page0[0xFE] = 0x64AA; // LD A, #$AA
    page0[0xFF] = 0xE066; // ST R6, A (executed as final fetched word before page 1:$00)

    let mut page1 = vec![0u16; 256];
    // Page 1:$00 (entered via wrap from page 0:$FF): record R7=$BB, then jump to $FF to test page-1 wrap halt!
    page1[0x00] = 0x64BB; // LD A, #$BB
    page1[0x01] = 0xE067; // ST R7, A
    page1[0x02] = 0x08FF; // JMP $FF (direct jump, not a wrap)
    // Page 1:$10 (far call target): record R3=$42 and RET to page 0:$22.
    page1[0x10] = 0x6442; // LD A, #$42
    page1[0x11] = 0xE063; // ST R3, A
    page1[0x12] = 0x3C00; // RET
    // Page 1:$FF: wrapping on physical page 1 halts after executing this word!
    page1[0xFF] = 0x64CC; // LD A, #$CC (sets A=$CC, then core is halted by page-1 wrap)

    let rom = make_rom_with_cpu_and_cx4(&cpu, &[(0x8000, &page0), (0x8200, &page1)]);
    let mut sys = boot_cx4(Board::default(), Cx4BoardSpec::SINGLE_ROM, rom, &[]);
    let _ = sys.run_snes(Time::snes_master(80_000), DebugRequest::default(), &mut ());

    let regs = sys.snes_cx4_registers().expect("Cx4 registers");
    assert_eq!(regs.r[0], 3, "loop runs exactly 3 iterations");
    assert_eq!(regs.r[1], 0, "skipped write must not execute");
    assert_eq!(regs.r[3], 0x42, "far call target ran");
    assert_eq!(regs.r[4], 0x5A, "$F800 must be inert");
    assert_eq!(regs.r[5], 0x99, "near call returned after far return");
    assert_eq!(regs.r[6], 0xAA, "final word at page 0:$FF ran");
    assert_eq!(regs.r[7], 0xBB, "page 0:$FF wrapped into page 1:$00");
    assert_eq!(regs.a, 0xCC, "final word at page 1:$FF ran before halt");
    assert_eq!(regs.status & 0x40, 0, "page 1:$FF wrap halts the core");
}

#[test]
#[allow(clippy::result_large_err)]
fn data_rom_admission_rejects_missing_wrong_size_flipped_and_ambiguous() {
    assert_eq!(cx4_pack_data_rom_word(0x0012_3456), [0x56, 0x34, 0x12]);
    assert_eq!(cx4_unpack_data_rom_word([0x56, 0x34, 0x12]), 0x0012_3456);

    let rom = vec![0u8; 0x8000];
    let (good_data, spec) = snes_cx4_synthetic_data_rom(&[0x11_2233, 0x44_5566]);

    // Plain snes_boot with Mapper::Cx4 refuses (no built-in table / zero fill).
    let plain_err = System::<Snes>::snes_boot(
        Board::default(),
        Mapper::Cx4 { two_rom: false },
        rom.clone().into_boxed_slice(),
        0,
        PowerOnPolicy::Zeroed,
        INSTANCE,
    );
    assert!(matches!(
        plain_err,
        Err(BootError::Cx4Firmware(Cx4FirmwareError::MissingRole { .. }))
    ));

    let try_boot = |input| {
        System::<Snes>::snes_boot_with_cx4_spec(
            Board::default(),
            Cx4BoardSpec::SINGLE_ROM,
            rom.clone().into_boxed_slice(),
            &spec,
            input,
            PowerOnPolicy::Zeroed,
            INSTANCE,
            IplRequest::OpenIpl,
            BootMode::Play,
        )
    };

    assert!(matches!(
        try_boot(Cx4FirmwareInput::Missing),
        Err(BootError::Cx4Firmware(Cx4FirmwareError::MissingRole { .. }))
    ));
    assert!(matches!(
        try_boot(Cx4FirmwareInput::Single(
            &good_data[..CX4_DATA_ROM_BYTES - 1]
        )),
        Err(BootError::Cx4Firmware(Cx4FirmwareError::InvalidSize { .. }))
    ));

    let mut flipped = good_data.clone();
    flipped[512] ^= 0x01;
    assert!(matches!(
        try_boot(Cx4FirmwareInput::Single(&flipped)),
        Err(BootError::Cx4Firmware(
            Cx4FirmwareError::InvalidDigest { .. }
        ))
    ));

    let candidates = [good_data.as_slice(), good_data.as_slice()];
    assert!(matches!(
        try_boot(Cx4FirmwareInput::Candidates(&candidates)),
        Err(BootError::Cx4Firmware(Cx4FirmwareError::AmbiguousRole {
            candidate_count: 2,
            ..
        }))
    ));
}

#[test]
fn data_rom_lookup_immediate_and_masked_accumulator() {
    let mut data_words = vec![0u32; 1024];
    data_words[0x005] = 0xAA_BBCC;
    data_words[0x321] = 0x12_3456;

    let mut cpu = Vec::new();
    emit_cx4_start(&mut cpu, 0x01_8000, 0, 0);
    emit_cx4_wait_halt(&mut cpu);
    cpu.push(0xDB);

    let dsp: &[u16] = &[
        0x7721, // RDROM #$321
        0x6008, // LD A, ROM
        0xE060, // ST R0, A -> $123456
        0x6455, // LD A, #$55
        0xDC0C, // SHL A, #12 -> $055000 (nonzero bits above bit 9)
        0xBC05, // OR A, #$05 -> $055005 (low 10 bits = $005)
        0x7000, // RDROM (A)
        0x6008, // LD A, ROM
        0xE061, // ST R1, A -> $AABBCC
        0xFC00, // HALT
    ];

    let rom = make_rom_with_cpu_and_cx4(&cpu, &[(0x8000, dsp)]);
    let mut sys = boot_cx4(Board::default(), Cx4BoardSpec::SINGLE_ROM, rom, &data_words);
    let _ = sys.run_snes(Time::snes_master(40_000), DebugRequest::default(), &mut ());

    let regs = sys.snes_cx4_registers().expect("Cx4 registers");
    assert_eq!(regs.r[0], 0x12_3456);
    assert_eq!(regs.r[1], 0xAA_BBCC);
}

/// DMA, suspend, a program that ends in an IRQ, and a handler entered twice.
fn boot_dma_and_irq() -> System<Snes> {
    // Prepare PRG with known vector byte at $00:FFEA and external ROM bytes at $01:8400..$8404.
    let mut cpu = Vec::new();
    // 1. Write distinct shadow vector at $7F6A (mirrors $FFEA in ares, NOT in Mesen2 contract).
    emit_sta(&mut cpu, 0x7F6A, 0x99);
    // 2. Start 4-byte DMA from $01:8400 to internal RAM $00:7040.
    emit_sta(&mut cpu, 0x7F40, 0x00);
    emit_sta(&mut cpu, 0x7F41, 0x84);
    emit_sta(&mut cpu, 0x7F42, 0x01);
    emit_sta(&mut cpu, 0x7F43, 0x04);
    emit_sta(&mut cpu, 0x7F44, 0x00);
    emit_sta(&mut cpu, 0x7F45, 0x40);
    emit_sta(&mut cpu, 0x7F46, 0x70);
    emit_sta(&mut cpu, 0x7F47, 0x00);
    // Pause Cx4 for 32 cycles via $7F56, then wait for DMA completion.
    emit_sta(&mut cpu, 0x7F56, 0x00);
    emit_cx4_wait_halt(&mut cpu);
    // Sample $00:FFEA while idle -> store at WRAM $0001.
    cpu.extend_from_slice(&[0xAD, 0xEA, 0xFF, 0x8D, 0x01, 0x00]);
    // 3. Start Cx4 program (triggers 2048-cycle cold cache fill): immediately sample
    //    $7F53 status (into $0004) and $00:FFEA (into $0000) while busy!
    cpu.push(0x58); // CLI
    emit_cx4_start(&mut cpu, 0x01_8000, 0, 0);
    cpu.extend_from_slice(&[0xAD, 0x53, 0x7F, 0x8D, 0x04, 0x00]);
    cpu.extend_from_slice(&[0xAD, 0xEA, 0xFF, 0x8D, 0x00, 0x00]);
    emit_cx4_wait_halt(&mut cpu);
    cpu.push(0xDB); // STP

    let dsp: &[u16] = &[
        // Set MAR = $018400: A = $01 << 16 | ($84 << 8)
        0x6401, // LD A, #$01
        0xDC10, // SHL A, #16 -> $010000
        0xE060, // ST R0, A
        0x6484, // LD A, #$84
        0xDC08, // SHL A, #8 -> $008400
        0xB860, // OR A, R0 -> $018400
        0xE013, // ST MAR, A
        0x602E, // LD A, $2E (latches $018400, returns 0 immediately)
        0x4000, // INC MAR ($018401) BEFORE WAIT!
        0x1C00, // WAIT (must deliver byte from latched $018400 = $CA, not $018401 = $FE!)
        0x6003, // LD A, MDR
        0xE061, // ST R1, A
        0xFC00, // HALT (raises IRQ latch + S-CPU IRQ line)
    ];

    let mut rom = make_rom_with_cpu_and_cx4(&cpu, &[(0x8000, dsp)]);
    // PRG bytes at $01:8400 (ROM offset 0x8400):
    rom[0x8400..0x8404].copy_from_slice(&[0xCA, 0xFE, 0xBA, 0xBE]);
    // Distinct PRG byte at $00:FFEA (ROM offset 0x7FEA):
    rom[0x7FEA] = 0x55;
    // Emulation-mode IRQ handler at $00:9000 (ROM offset 0x1000):
    // First clear device latch via $7F5E (check status bit 1 clears while IRQ line remains asserted),
    // record counter in WRAM $0002, then on 2nd entry disable/ack IRQ via $7F51 = 1 and RTI.
    rom[0x7FFE..0x8000].copy_from_slice(&0x9000u16.to_le_bytes());
    let mut irq_handler = Vec::new();
    // INC $0002; LDA $0002; CMP #$02; BEQ ack_line
    irq_handler.extend_from_slice(&[
        0xEE, 0x02, 0x00, // INC $0002
        0xAD, 0x02, 0x00, // LDA $0002
        0xC9, 0x02, // CMP #$02
        0xF0, 0x09, // BEQ +9 (to ack_line)
        0xA9, 0x00, 0x8D, 0x5E,
        0x7F, // LDA #$00; STA $7F5E (clear latch only; line stays asserted!)
        0xAD, 0x53, 0x7F, 0x8D, 0x03, 0x00, // LDA $7F53; STA $0003 (must have bit 1 = 0!)
        0x40, // RTI (re-enters IRQ immediately because line stayed asserted!)
    ]);
    // Fix BEQ offset: bytes between BEQ end and ack_line = 5 + 6 + 1 = 12 (0x0C).
    irq_handler[9] = 0x0C;
    // ack_line: LDA #$01; STA $7F51; RTI
    irq_handler.extend_from_slice(&[0xA9, 0x01, 0x8D, 0x51, 0x7F, 0x40]);
    rom[0x1000..0x1000 + irq_handler.len()].copy_from_slice(&irq_handler);

    boot_cx4(Board::default(), Cx4BoardSpec::SINGLE_ROM, rom, &[])
}

#[test]
fn play_fast_path_matches_the_reference_loop() {
    for reset_at in [None, Some(25_001), Some(39_375)] {
        assert_play_matches_reference(boot_dma_and_irq, reset_at);
    }
}

#[test]
fn play_fast_path_wakes_the_cpu_on_the_chip_irq() {
    let boot = || {
        let mut cpu = vec![0x58]; // CLI
        let again = cpu.len();
        emit_cx4_start(&mut cpu, 0x01_8000, 0, 0);
        // WAI; INC $0001; JMP again
        cpu.extend_from_slice(&[0xCB, 0xEE, 0x01, 0x00, 0x4C]);
        let target = 0x8000 + u16::try_from(again).unwrap();
        cpu.extend_from_slice(&target.to_le_bytes());
        let mut rom = make_rom_with_cpu_and_cx4(&cpu, &[(0x8000, &[0xFC00])]); // HALT
        rom[0x7FFE..0x8000].copy_from_slice(&0x9000u16.to_le_bytes());
        // INC $0002; LDA #1; STA $7F51 (drop the line); LDA #0; STA $7F51; RTI
        rom[0x1000..0x100E].copy_from_slice(&[
            0xEE, 0x02, 0x00, 0xA9, 0x01, 0x8D, 0x51, 0x7F, 0xA9, 0x00, 0x8D, 0x51, 0x7F, 0x40,
        ]);
        boot_cx4(Board::default(), Cx4BoardSpec::SINGLE_ROM, rom, &[])
    };
    assert_play_matches_reference(boot, None);
    let mut sys = boot();
    let _ = sys.run_snes(Time::snes_master(80_000), DebugRequest::default(), &mut ());
    assert_ne!(sys.snes_peek(0x00_0002), Some(0), "the chip raises its IRQ");
    assert_ne!(sys.snes_peek(0x00_0001), Some(0), "the CPU leaves WAI");
}

#[test]
fn dma_external_bus_latched_address_suspend_irq_and_arbitration() {
    let mut sys = boot_dma_and_irq();
    let _ = sys.run_snes(Time::snes_master(80_000), DebugRequest::default(), &mut ());

    // DMA copied all 4 bytes to $7040..$7043.
    assert_eq!(sys.snes_peek(0x00_7040), Some(0xCA));
    assert_eq!(sys.snes_peek(0x00_7041), Some(0xFE));
    assert_eq!(sys.snes_peek(0x00_7042), Some(0xBA));
    assert_eq!(sys.snes_peek(0x00_7043), Some(0xBE));

    // Host arbitration: both busy (bit 7 = 1 verified in $0004) and idle reads of $00:FFEA
    // returned PRG ($55), not the shadow vector ($99).
    assert_eq!(sys.snes_peek(0x00_0004).unwrap() & 0xC0, 0xC0);
    assert_eq!(sys.snes_peek(0x00_0000), Some(0x55));
    assert_eq!(sys.snes_peek(0x00_0001), Some(0x55));

    // External byte transfer latched pre-INC address ($01:8400 -> $CA).
    let regs = sys.snes_cx4_registers().expect("Cx4 registers");
    assert_eq!(regs.r[1], 0xCA);

    // IRQ fired once, $7F5E cleared status latch bit 1 while leaving S-CPU line asserted,
    // causing a 2nd IRQ entry which wrote 1 to $7F51 to deassert the host line!
    assert_eq!(sys.snes_peek(0x00_0002), Some(2));
    assert_eq!(sys.snes_peek(0x00_0003).unwrap() & 0x02, 0);
}

#[test]
fn retail_board_decode_x2_vs_x3_and_7f52_latch() {
    // Address-labelled synthetic PRG at both retail sizes: 1.5 MiB (X2) and 2 MiB (X3).
    let make_labelled = |len: usize| {
        let mut rom = vec![0u8; len];
        // Distinct marker bytes at $20:8000 (0x10_0000), $2F:FFFF (0x17_FFFF),
        // $30:8000 (0x18_0000 if present), $30:9000 (0x18_1000 if present).
        rom[0x10_0000] = 0x2A;
        rom[0x17_FFFF] = 0x2F;
        if len > 0x18_1000 {
            rom[0x18_0000] = 0x30;
            rom[0x18_1000] = 0x39;
        }
        // S-CPU toggles $7F52 to 0 then halts.
        let mut cpu = Vec::new();
        emit_sta(&mut cpu, 0x7F52, 0x00);
        cpu.push(0xDB);
        rom[..cpu.len()].copy_from_slice(&cpu);
        rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000u16.to_le_bytes());
        rom
    };

    // X2 (SHVC-2DC0N-01, two-ROM 1.5 MiB): $30:8000 and $30:9000 repeat $20:8000 (4 KiB repeat).
    let mut x2 = boot_cx4(
        Board::default(),
        Cx4BoardSpec::DUAL_ROM,
        make_labelled(CX4_DUAL_ROM_BYTES),
        &[],
    );
    assert_eq!(x2.snes_peek(0x20_8000), Some(0x2A));
    assert_eq!(x2.snes_peek(0xA0_8000), Some(0x2A));
    assert_eq!(x2.snes_peek(0x2F_FFFF), Some(0x2F));
    assert_eq!(x2.snes_peek(0xAF_FFFF), Some(0x2F));
    assert_eq!(x2.snes_peek(0x30_8000), Some(0x2A));
    assert_eq!(x2.snes_peek(0xB0_8000), Some(0x2A));
    assert_eq!(x2.snes_peek(0x30_9000), Some(0x2A));
    assert_eq!(x2.snes_peek(0xB0_9000), Some(0x2A));
    let _ = x2.run_snes(Time::snes_master(5_000), DebugRequest::default(), &mut ());
    assert_eq!(x2.snes_peek(0x00_7F52), Some(0x00));
    // $7F52 latch has no remapping side effect in Mesen2 contract (U-3034).
    assert_eq!(x2.snes_peek(0x30_9000), Some(0x2A));

    // X3 (SHVC-1DC0N-01, single-ROM 2 MiB): $20:8000, $30:8000, $30:9000 are all distinct.
    let mut x3 = boot_cx4(
        Board::default(),
        Cx4BoardSpec::SINGLE_ROM,
        make_labelled(CX4_SINGLE_ROM_MAX_BYTES),
        &[],
    );
    assert_eq!(x3.snes_peek(0x20_8000), Some(0x2A));
    assert_eq!(x3.snes_peek(0x2F_FFFF), Some(0x2F));
    assert_eq!(x3.snes_peek(0x30_8000), Some(0x30));
    assert_eq!(x3.snes_peek(0xB0_8000), Some(0x30));
    assert_eq!(x3.snes_peek(0x30_9000), Some(0x39));
    assert_eq!(x3.snes_peek(0xB0_9000), Some(0x39));
    let _ = x3.run_snes(Time::snes_master(5_000), DebugRequest::default(), &mut ());
    assert_eq!(x3.snes_peek(0x00_7F52), Some(0x00));
    assert_eq!(x3.snes_peek(0x30_9000), Some(0x39));
}

const SUM_DSP: &[u16] = &[
    0x6400, 0xE060, 0x640F, 0xE061, 0x6401, 0xDC08, 0xE01C,
    // loop at index 7: read RAM[DPR + R1], accumulate into R0, decrement R1 while >= 0
    0x6061, 0x801C, 0x6800, 0x600C, 0xB4FF, 0x8060, 0xE060, 0x6061, 0x9401, 0xE061, 0x1007, 0xFC00,
];

#[test]
fn irregular_cuts_and_mid_transfer_savestate_round_trip() {
    let mut cpu = Vec::new();
    emit_sta(&mut cpu, 0x7F40, 0x00);
    emit_sta(&mut cpu, 0x7F41, 0x84);
    emit_sta(&mut cpu, 0x7F42, 0x01);
    emit_sta(&mut cpu, 0x7F43, 0x10);
    emit_sta(&mut cpu, 0x7F44, 0x00);
    emit_sta(&mut cpu, 0x7F45, 0x00);
    emit_sta(&mut cpu, 0x7F46, 0x71);
    emit_sta(&mut cpu, 0x7F47, 0x00);
    emit_cx4_wait_halt(&mut cpu);
    emit_cx4_start(&mut cpu, 0x01_8000, 0, 0);
    emit_cx4_wait_halt(&mut cpu);
    cpu.push(0xDB);

    let mut rom = make_rom_with_cpu_and_cx4(&cpu, &[(0x8000, SUM_DSP)]);
    for i in 0u8..16 {
        rom[0x8400 + usize::from(i)] = i + 1;
    }

    let end = Time::snes_master(45_000);
    let mut straight = boot_cx4(Board::default(), Cx4BoardSpec::SINGLE_ROM, rom.clone(), &[]);
    assert_eq!(
        straight.run_snes(end, DebugRequest::default(), &mut ()),
        StopOutcome::Reached(end)
    );
    let want_regs = straight.snes_cx4_registers().expect("baseline regs");
    assert_eq!(want_regs.r[0], 136);

    let mut stepped = boot_cx4(Board::default(), Cx4BoardSpec::SINGLE_ROM, rom.clone(), &[]);
    let cuts = [
        Time::snes_master(450),
        Time::snes_apu(700),
        Time::snes_master(1_500),
        Time::snes_master(3_100),
        Time::snes_apu(12_000),
        end,
    ];
    let mut scratch = stepped.state_scratch();
    let mut pos_buf = vec![0u8; stepped.snes_positional_len()];
    let mut file_saved = Vec::new();

    for (idx, &cut) in cuts.iter().enumerate() {
        assert_eq!(
            stepped.run_snes(cut, DebugRequest::default(), &mut ()),
            StopOutcome::Reached(cut)
        );
        if idx == 1 {
            stepped
                .save_snes_positional(&mut pos_buf, &mut scratch)
                .expect("save positional");
            stepped
                .load_snes_positional(&pos_buf, &mut scratch)
                .expect("load positional");
        }
        if idx == 3 {
            let (file_len, entries) = stepped
                .snes_file_requirements(&mut scratch)
                .expect("file requirements");
            file_saved.resize(file_len, 0);
            let written = stepped
                .save_snes_file(&mut file_saved, &mut scratch)
                .expect("save file");
            file_saved.truncate(written);
            let mut restored =
                boot_cx4(Board::default(), Cx4BoardSpec::SINGLE_ROM, rom.clone(), &[]);
            let _ = restored
                .load_snes_file(&file_saved, &mut scratch, &mut Directory::new(entries))
                .expect("load file");
            stepped = restored;
        }
    }

    assert_eq!(stepped.snes_cx4_registers(), Some(want_regs));
    assert_eq!(stepped.snes_cx4_ram(), straight.snes_cx4_ram());
    assert_eq!(stepped.snes_cx4_pram(), straight.snes_cx4_pram());
    assert_eq!(stepped.snes_cx4_cycles(), straight.snes_cx4_cycles());
    assert_eq!(
        snes_cx4_cycle_budget(Board::Ntsc3Chip213, 0, Time::snes_master(189)),
        Some(176)
    );
    assert_eq!(
        snes_cx4_cycle_budget(Board::Pal3Chip213, 0, Time::snes_master(2_128_137)),
        Some(2_000_000)
    );
}
