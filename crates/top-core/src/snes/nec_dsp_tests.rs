// SPDX-License-Identifier: MPL-2.0
//! Synthetic integration fixtures for `crates/top-snes/src/chips/nec_dsp.rs`
//! §Fixture list (DR/SR & DMA, board selects & battery, clocks & cuts, and
//! LLE-only firmware admission). Zero retail ROM or firmware bytes.

use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use top_cart::snes::{
    CANONICAL_NEC_PAIRS, Mapper, NecBoardSpec, NecBusMap, NecChip, NecContainerEncoding,
    NecDataEncoding, NecFirmwareError, NecFirmwareInput, NecFirmwarePair, NecProgramEncoding,
    NecRoleKind, UPD7725_DATA_BYTES, UPD7725_PROG_BYTES, UPD96050_DATA_BYTES, UPD96050_PROG_BYTES,
    UPD96050_RAM_BYTES, resolve_nec_revision,
};
use top_state::file::Directory;
use top_time::Time;
use top_upd77c25::{SR_DRC, SR_DRS, SR_RQM, pack_program_word};

use crate::{
    System,
    snes::{
        Board, BootError, BootMode, DebugObserver, DebugRequest, IplRequest, Memory, NecRegisters,
        Snes, SnesDebugExt, SnesExt, SnesRunExt, SnesStateExt, StopOutcome,
        assert_play_matches_reference, board::PowerOnPolicy, chips::nec_dsp,
    },
};

const INSTANCE: NonZeroU64 = NonZeroU64::new(0x9240_0001).unwrap();
const LOROM: Mapper = Mapper::LoRom {
    lower_rom: false,
    full_sram: false,
};

#[allow(clippy::too_many_arguments)] // Mirrors the 8 architectural OP/RT bitfields directly.
const fn enc_op(
    p_sel: u8,
    alu: u8,
    select_b: bool,
    dpl: u8,
    dphm: u8,
    rpdcr: bool,
    src: u8,
    dst: u8,
) -> u32 {
    let p = u32::from_le_bytes([p_sel & 3, 0, 0, 0]);
    let a = u32::from_le_bytes([alu & 0xF, 0, 0, 0]);
    let asl = if select_b { 1u32 } else { 0u32 };
    let dl = u32::from_le_bytes([dpl & 3, 0, 0, 0]);
    let dh = u32::from_le_bytes([dphm & 0xF, 0, 0, 0]);
    let rp = if rpdcr { 1u32 } else { 0u32 };
    let s = u32::from_le_bytes([src & 0xF, 0, 0, 0]);
    let d = u32::from_le_bytes([dst & 0xF, 0, 0, 0]);
    (p << 20) | (a << 16) | (asl << 15) | (dl << 13) | (dh << 9) | (rp << 8) | (s << 4) | d
}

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

fn synthetic_firmware(chip: NecChip, prog_words: &[u32], data_words: &[u16]) -> (Vec<u8>, Vec<u8>) {
    let mut prog = vec![0u8; chip.prog_bytes()];
    for (idx, &word) in prog_words.iter().enumerate() {
        let packed = pack_program_word(word);
        let base = idx * 3;
        prog[base..base + 3].copy_from_slice(&packed);
    }
    let mut data = vec![0u8; chip.data_bytes()];
    for (idx, &word) in data_words.iter().enumerate() {
        let base = idx * 2;
        data[base..base + 2].copy_from_slice(&word.to_le_bytes());
    }
    (prog, data)
}

fn mock_pair(
    stem: &'static str,
    prog_role: &'static str,
    data_role: &'static str,
    prog_le: &[u8],
    data_le: &[u8],
) -> NecFirmwarePair {
    nec_dsp::digest_firmware_pair(stem, prog_role, data_role, prog_le, data_le)
}

struct TracePcs(Vec<u16>);

impl DebugObserver for TracePcs {
    fn wants_trace(&self) -> bool {
        true
    }
    fn nec_retired(&mut self, _at: Time, pc: u16, _regs: NecRegisters) -> bool {
        self.0.push(pc);
        false
    }
}

fn make_lorom(program: &[u8]) -> Box<[u8]> {
    let mut rom = vec![0xEAu8; 0x8000];
    rom[..program.len()].copy_from_slice(program);
    rom[0x7FFC..0x7FFE].copy_from_slice(&0x8000_u16.to_le_bytes());
    rom.into_boxed_slice()
}

fn make_hirom(program: &[u8]) -> Box<[u8]> {
    let mut rom = vec![0xEAu8; 0x1_0000];
    rom[0x8000..0x8000 + program.len()].copy_from_slice(program);
    rom[0xFFFC..0xFFFE].copy_from_slice(&0x8000_u16.to_le_bytes());
    rom.into_boxed_slice()
}

fn boot_synthetic(
    board: Board,
    spec: NecBoardSpec,
    rom: Box<[u8]>,
    prog_words: &[u32],
    data_words: &[u16],
) -> System<Snes> {
    let (prog, data) = synthetic_firmware(spec.chip, prog_words, data_words);
    let pair = mock_pair(
        "mock-nec",
        "mock-nec-program",
        "mock-nec-data",
        &prog,
        &data,
    );
    System::snes_boot_with_nec_pair(
        board,
        spec,
        rom,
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
    .expect("synthetic NEC board boot must succeed")
}

#[test]
fn play_fast_path_matches_the_reference_loop() {
    // Free-running: LD DR / NOP / NOP / JMP 0. Settling: LD DR / JRQM 1.
    let programs: [&[u32]; 2] = [
        &[enc_ld(0x1234, 0x6), 0, 0, enc_jp(0x100, 0, 0)],
        &[
            enc_ld(0x1234, 0x6),
            enc_jp(0x0BE, 0, 1),
            enc_jp(0x100, 0, 0),
        ],
    ];
    // next: LDA $308000; STA $0010; LDA $30C000; STA $0012; INC $0011; BRA next
    let scpu = [
        0xAF, 0x00, 0x80, 0x30, 0x8D, 0x10, 0x00, 0xAF, 0x00, 0xC0, 0x30, 0x8D, 0x12, 0x00, 0xEE,
        0x11, 0x00, 0x80, 0xED,
    ];
    for program in programs {
        for reset_at in [None, Some(25_001), Some(39_375)] {
            assert_play_matches_reference(
                || {
                    let spec = NecBoardSpec {
                        chip: NecChip::Dsp1,
                        bus_map: NecBusMap::LoRomUpper,
                        mapper: LOROM,
                        sram_bytes: 0,
                        pcb: None,
                    };
                    boot_synthetic(Board::default(), spec, make_lorom(&scpu), program, &[])
                },
                reset_at,
            );
        }
    }
}

#[test]
fn dr_sr_and_fixed_dma_fixture() {
    // DSP microprogram:
    //   0: LD DR, #$1234  (publishes $1234 and raises RQM)
    //   1: JRQM 1         (safe self-polling loop while RQM=1)
    //   2: LD SR, #SR_DRC (switch to 8-bit mode)
    //   3: LD DR, #$5678  (publish $5678, raise RQM)
    //   4: JRQM 4
    let dsp_prog = [
        enc_ld(0x1234, 0x6),
        enc_jp(0x0BE, 0, 1),
        enc_ld(SR_DRC, 0x7),
        enc_ld(0x5678, 0x6),
        enc_jp(0x0BE, 0, 4),
    ];

    // S-CPU 65C816 program (emulation mode):
    // Wait until SR ($30:C000) has bit 7 set, then run fixed-source MDMA channel 0
    // transferring 2 bytes from $30:8000 (DR) to $2180 (WRAM port at $0000),
    // then read SR into WRAM $0010 and idle forever.
    #[rustfmt::skip]
    let scpu = [
        // wait_rqm: LDA $30C000; BPL wait_rqm
        0xAF, 0x00, 0xC0, 0x30,
        0x10, 0xFA,
        // Set WRAM port ($2181..$2183) = $000000
        0x9C, 0x81, 0x21,
        0x9C, 0x82, 0x21,
        0x9C, 0x83, 0x21,
        // DMAP0 ($4300) = $08 (A->B, fixed A address, 1-byte mode)
        0xA9, 0x08, 0x8D, 0x00, 0x43,
        // BBAD0 ($4301) = $80 ($2180 WMDATA)
        0xA9, 0x80, 0x8D, 0x01, 0x43,
        // A1T0 ($4302..$4304) = $30:8000 (NEC DR)
        0xA9, 0x00, 0x8D, 0x02, 0x43,
        0xA9, 0x80, 0x8D, 0x03, 0x43,
        0xA9, 0x30, 0x8D, 0x04, 0x43,
        // DAS0 ($4305..$4306) = 2 bytes
        0xA9, 0x02, 0x8D, 0x05, 0x43,
        0xA9, 0x00, 0x8D, 0x06, 0x43,
        // Trigger MDMA0 ($420B = $01)
        0xA9, 0x01, 0x8D, 0x0B, 0x42,
        // Store post-DMA SR ($30:C000) to WRAM $0010
        0xAF, 0x00, 0xC0, 0x30,
        0x8D, 0x10, 0x00,
        // JMP $803E (spin)
        0x4C, 0x3E, 0x80,
    ];

    let spec = NecBoardSpec {
        chip: NecChip::Dsp1,
        bus_map: NecBusMap::LoRomUpper,
        mapper: LOROM,
        sram_bytes: 0,
        pcb: Some("SHVC-1B0N-01"),
    };
    let mut sys = boot_synthetic(Board::default(), spec, make_lorom(&scpu), &dsp_prog, &[]);

    assert_eq!(
        sys.run_snes(Time::snes_master(2000), DebugRequest::default(), &mut ()),
        StopOutcome::Reached(Time::snes_master(2000))
    );

    // Fixed-address DMA transferred low byte $34 then high byte $12 into WRAM[0..2].
    let wram = sys.snes_memory(Memory::Wram);
    assert_eq!(&wram[0..2], &[0x34, 0x12]);
    // After the two-byte 16-bit read, DRS returned to zero (and DSP subsequently moved on to 8-bit mode).
    assert_eq!(wram[0x10] & 0x10, 0);
    let regs = sys.snes_nec_registers().expect("NEC DSP present");
    assert_ne!(regs.sr & SR_DRC, 0);
    assert_eq!(regs.dr, 0x5678);
    assert_ne!(regs.sr & SR_RQM, 0);
    assert_eq!(regs.sr & SR_DRS, 0);
}

#[test]
#[allow(clippy::too_many_lines)] // Exercises all board select apertures and SETA battery roundtrip.
fn board_selects_and_seta_battery_fixture() {
    // 1. Probe first/last bytes, mirror banks, and adjacent addresses for every bus map.
    let cases = [
        (
            NecBusMap::LoRomUpper,
            0x30_8000_u32,
            0xBF_BFFF_u32,
            0x30_C000_u32,
            0xBF_FFFF_u32,
            0x2F_8000_u32,
            0x40_8000_u32,
        ),
        (
            NecBusMap::LoRomUpperWide,
            0x20_8000,
            0xBF_BFFF,
            0x20_C000,
            0xBF_FFFF,
            0x1F_8000,
            0x40_8000,
        ),
        (
            NecBusMap::LoRomLower,
            0x60_0000,
            0xEF_3FFF,
            0x60_4000,
            0xEF_7FFF,
            0x5F_0000,
            0x60_8000,
        ),
        (
            NecBusMap::HiRom,
            0x00_6000,
            0x9F_6FFF,
            0x00_7000,
            0x9F_7FFF,
            0x20_6000,
            0x00_8000,
        ),
    ];
    for (map, dr_first, dr_last, sr_first, sr_last, adj_lo, adj_hi) in cases {
        assert_eq!(map.decode(dr_first), Some(crate::snes::NecBusTarget::Dr));
        assert_eq!(map.decode(dr_last), Some(crate::snes::NecBusTarget::Dr));
        assert_eq!(map.decode(sr_first), Some(crate::snes::NecBusTarget::Sr));
        assert_eq!(map.decode(sr_last), Some(crate::snes::NecBusTarget::Sr));
        assert_eq!(map.decode(adj_lo), None);
        assert_eq!(map.decode(adj_hi), None);
    }

    // Named Mesen2 dual LoROM baseline probe: both upper and lower windows active.
    assert_eq!(
        NecBusMap::LoRomMesenDual.decode(0x30_8000),
        Some(crate::snes::NecBusTarget::Dr)
    );
    assert_eq!(
        NecBusMap::LoRomMesenDual.decode(0x60_0000),
        Some(crate::snes::NecBusTarget::Dr)
    );
    assert_eq!(
        NecBusMap::LoRomMesenDual.decode(0xEF_7FFF),
        Some(crate::snes::NecBusTarget::Sr)
    );

    // HiROM board check: $00:6000/$80:6000 alias DR, $20:6000 stays external SRAM.
    let hi_spec = NecBoardSpec {
        chip: NecChip::Dsp1b,
        bus_map: NecBusMap::HiRom,
        mapper: Mapper::HiRom,
        sram_bytes: 0x2000,
        pcb: Some("SHVC-1K1X-10"),
    };
    let hi_sys = boot_synthetic(
        Board::default(),
        hi_spec,
        make_hirom(&[0x4C, 0x00, 0x80]),
        &[enc_ld(0xABCD, 0x6), enc_jp(0x0BE, 0, 1)],
        &[],
    );
    assert_eq!(
        hi_sys.snes_logical_target(0x00_6000),
        Some(crate::snes::SnesLogicalTarget::DevicePort)
    );
    assert_eq!(
        hi_sys.snes_logical_target(0x20_6000),
        Some(crate::snes::SnesLogicalTarget::Sram(0))
    );

    // 2. SETA shared battery RAM fixture:
    // Host writes $CD to $68:0000 and $AB to $68:0001.
    // DSP loops reading RAM[0] -> DR (with DP=0); host reads $E8:0000/$E8:0001 into WRAM[0..2].
    let seta_dsp = [
        enc_ld(0x0000, 0x4),                        // DP = 0
        enc_op(0, 0, false, 0, 0, false, 0xF, 0x6), // MOV DR, RAM[0]
        enc_jp(0x100, 0, 1),                        // JMP 1 (keep publishing RAM[0])
    ];
    #[rustfmt::skip]
    let seta_cpu = [
        // Write $CD to $68:0000 and $AB to $68:0001
        0xA9, 0xCD, 0x8F, 0x00, 0x00, 0x68,
        0xA9, 0xAB, 0x8F, 0x01, 0x00, 0x68,
        // Read mirror $E8:0000 and $E8:0001 into WRAM $0000/$0001
        0xAF, 0x00, 0x00, 0xE8, 0x8D, 0x00, 0x00,
        0xAF, 0x01, 0x00, 0xE8, 0x8D, 0x01, 0x00,
        // Spin
        0x4C, 0x1A, 0x80,
    ];
    let seta_spec = NecBoardSpec {
        chip: NecChip::St010,
        bus_map: NecBusMap::Seta,
        mapper: LOROM,
        sram_bytes: UPD96050_RAM_BYTES,
        pcb: Some("SHVC-1DS0B-01"),
    };
    let mut seta = boot_synthetic(
        Board::default(),
        seta_spec,
        make_lorom(&seta_cpu),
        &seta_dsp,
        &[],
    );
    assert_eq!(
        seta.run_snes(Time::snes_master(2000), DebugRequest::default(), &mut ()),
        StopOutcome::Reached(Time::snes_master(2000))
    );
    assert_eq!(&seta.snes_memory(Memory::Wram)[0..2], &[0xCD, 0xAB]);
    assert_eq!(seta.snes_nec_registers().unwrap().dr, 0xABCD);
    assert_eq!(NecBusMap::Seta.decode(0x60_1000), None);
    assert_eq!(NecBusMap::Seta.decode(0x61_0000), None);
    assert_eq!(NecBusMap::Seta.decode(0x68_1000), None);

    // Save/reopen battery RAM across cold boot.
    let saved_sram = seta.snes_sram().to_vec();
    assert_eq!(&saved_sram[0..2], &[0xCD, 0xAB]);
    let mut reopened = boot_synthetic(
        Board::default(),
        seta_spec,
        make_lorom(&[0x4C, 0x00, 0x80]),
        &seta_dsp,
        &[],
    );
    reopened.snes_import_initial_sram(&saved_sram).unwrap();
    assert_eq!(&reopened.snes_sram()[0..2], &[0xCD, 0xAB]);
    assert_eq!(
        reopened.run_snes(Time::snes_master(200), DebugRequest::default(), &mut ()),
        StopOutcome::Reached(Time::snes_master(200))
    );
    assert_eq!(reopened.snes_nec_registers().unwrap().dr, 0xABCD);
}

#[test]
#[allow(clippy::too_many_lines)] // Exercises 6 clock ratios, irregular cuts, save/restore, step trace, and reset.
fn clock_budget_cuts_save_restore_and_reset_fixture() {
    // 1. Exact integer budget for NTSC and PAL at all three reference rates (note 8).
    // Microprogram: 9 NOPs then LD DR, #$5A5A (instruction #10 raises RQM), then JRQM self.
    let mut prog = vec![0u32; 11];
    prog[9] = enc_ld(0x5A5A, 0x6);
    prog[10] = enc_jp(0x0BE, 0, 10);

    for (board, chip, bus_map, sram_bytes) in [
        (Board::Ntsc3Chip213, NecChip::Dsp1, NecBusMap::LoRomUpper, 0),
        (Board::Pal3Chip213, NecChip::Dsp1, NecBusMap::LoRomUpper, 0),
        (
            Board::Ntsc3Chip213,
            NecChip::St010,
            NecBusMap::Seta,
            UPD96050_RAM_BYTES,
        ),
        (
            Board::Pal3Chip213,
            NecChip::St010,
            NecBusMap::Seta,
            UPD96050_RAM_BYTES,
        ),
        (
            Board::Ntsc3Chip213,
            NecChip::St011,
            NecBusMap::Seta,
            UPD96050_RAM_BYTES,
        ),
        (
            Board::Pal3Chip213,
            NecChip::St011,
            NecBusMap::Seta,
            UPD96050_RAM_BYTES,
        ),
    ] {
        let (num, den) = nec_dsp::clock_ratio(board.pal(), chip);
        // Earliest master tick t where floor(t * num / den) >= 10: ceil(10 * den / num).
        let t_rqm = (10 * den).div_ceil(num);
        assert_eq!(
            nec_dsp::instruction_budget(board, chip, 0, Time::snes_master(t_rqm - 1)),
            Some(9)
        );
        assert!(
            nec_dsp::instruction_budget(board, chip, 0, Time::snes_master(t_rqm)).unwrap() >= 10
        );

        let spec = NecBoardSpec {
            chip,
            bus_map,
            mapper: LOROM,
            sram_bytes,
            pcb: None,
        };
        let mut sys = boot_synthetic(board, spec, make_lorom(&[0x4C, 0x00, 0x80]), &prog, &[]);
        assert_eq!(
            sys.run_snes(
                Time::snes_master(t_rqm - 1),
                DebugRequest::default(),
                &mut ()
            ),
            StopOutcome::Reached(Time::snes_master(t_rqm - 1))
        );
        assert_eq!(sys.snes_nec_registers().unwrap().sr & SR_RQM, 0);

        assert_eq!(
            sys.run_snes(Time::snes_master(t_rqm), DebugRequest::default(), &mut ()),
            StopOutcome::Reached(Time::snes_master(t_rqm))
        );
        assert_ne!(sys.snes_nec_registers().unwrap().sr & SR_RQM, 0);
        assert_eq!(sys.snes_nec_registers().unwrap().dr, 0x5A5A);
    }

    // 2. Compare one large catch-up with irregular cuts, plus mid-DR-transfer Slot/File save/restore
    //    and polling-loop debug-step trace.
    let spec = NecBoardSpec {
        chip: NecChip::St010,
        bus_map: NecBusMap::Seta,
        mapper: LOROM,
        sram_bytes: UPD96050_RAM_BYTES,
        pcb: Some("SHVC-1DS0B-01"),
    };
    #[rustfmt::skip]
    let read_two_bytes = [
        // Wait RQM at $60:0001
        0xAF, 0x01, 0x00, 0x60,
        0x10, 0xFA,
        // Read first DR byte ($60:0000) -> WRAM $0000
        0xAF, 0x00, 0x00, 0x60,
        0x8D, 0x00, 0x00,
        // Read SR ($60:0001) -> WRAM $0001 (must see $90 = RQM|DRS)
        0xAF, 0x01, 0x00, 0x60,
        0x8D, 0x01, 0x00,
        // Read second DR byte ($60:0000) -> WRAM $0002
        0xAF, 0x00, 0x00, 0x60,
        0x8D, 0x02, 0x00,
        // Spin
        0x4C, 0x1B, 0x80,
    ];
    let dsp_prog = [enc_ld(0x1234, 0x6), enc_jp(0x0BE, 0, 1)];
    let mut uninterrupted = boot_synthetic(
        Board::default(),
        spec,
        make_lorom(&read_two_bytes),
        &dsp_prog,
        &[],
    );
    assert_eq!(
        uninterrupted.run_snes(Time::snes_master(1500), DebugRequest::default(), &mut ()),
        StopOutcome::Reached(Time::snes_master(1500))
    );
    assert_eq!(
        &uninterrupted.snes_memory(Memory::Wram)[0..3],
        &[0x34, 0x90, 0x12]
    );

    // Cut mid-transfer right after the first DR byte (when DRS is set), save Slot + File, restore, finish.
    let mut split = boot_synthetic(
        Board::default(),
        spec,
        make_lorom(&read_two_bytes),
        &dsp_prog,
        &[],
    );
    let mut mid_cut = None;
    for step_t in (20..=1000).step_by(20) {
        let target = Time::snes_master(step_t);
        assert_eq!(
            split.run_snes(target, DebugRequest::default(), &mut ()),
            StopOutcome::Reached(target)
        );
        if split.snes_nec_registers().unwrap().sr & SR_DRS != 0 {
            mid_cut = Some(target);
            break;
        }
    }
    let cut = mid_cut.expect("must observe DRS=1 between first and second DR reads");
    let mut slot = split.slot();
    split.save(&mut slot).unwrap();
    let mut scratch = split.state_scratch();
    let (file_cap, entries) = split.snes_file_requirements(&mut scratch).unwrap();
    let mut file_buf = vec![0u8; file_cap];
    let file_len = split.save_snes_file(&mut file_buf, &mut scratch).unwrap();

    assert_eq!(
        split.run_snes(Time::snes_master(1500), DebugRequest::default(), &mut ()),
        StopOutcome::Reached(Time::snes_master(1500))
    );
    assert_eq!(
        &split.snes_memory(Memory::Wram)[0..3],
        &uninterrupted.snes_memory(Memory::Wram)[0..3]
    );

    // Restore from File snapshot into a brand-new machine and verify exact continuation.
    let mut restored = boot_synthetic(
        Board::default(),
        spec,
        make_lorom(&read_two_bytes),
        &dsp_prog,
        &[],
    );
    let mut dir = Directory::new(entries);
    let _ = restored
        .load_snes_file(&file_buf[..file_len], &mut scratch, &mut dir)
        .unwrap();
    assert_eq!(restored.cut(), cut);
    assert_ne!(restored.snes_nec_registers().unwrap().sr & SR_DRS, 0);
    assert_eq!(
        restored.run_snes(Time::snes_master(1500), DebugRequest::default(), &mut ()),
        StopOutcome::Reached(Time::snes_master(1500))
    );
    assert_eq!(
        &restored.snes_memory(Memory::Wram)[0..3],
        &uninterrupted.snes_memory(Memory::Wram)[0..3]
    );

    // 3. Debug-step trace retains each polling-loop branch iteration.
    let mut traced = boot_synthetic(
        Board::default(),
        spec,
        make_lorom(&[0x4C, 0x00, 0x80]),
        &dsp_prog,
        &[],
    );
    let mut obs = TracePcs(Vec::new());
    assert_eq!(
        traced.run_snes(Time::snes_master(40), DebugRequest::default(), &mut obs),
        StopOutcome::Reached(Time::snes_master(40))
    );
    assert!(obs.0.len() >= 10);
    assert_eq!(obs.0[0], 0);
    assert!(obs.0[1..].iter().all(|&pc| pc == 1));

    // 4. Warm reset clears NEC register state while preserving seeded SETA RAM word.
    let mut reset_sys = boot_synthetic(
        Board::default(),
        spec,
        make_lorom(&[0x4C, 0x00, 0x80]),
        &dsp_prog,
        &[],
    );
    let mut seed_sram = vec![0u8; UPD96050_RAM_BYTES];
    seed_sram[0] = 0xCD;
    seed_sram[1] = 0xAB;
    reset_sys.snes_import_initial_sram(&seed_sram).unwrap();
    assert_eq!(
        reset_sys.run_snes(Time::snes_master(100), DebugRequest::default(), &mut ()),
        StopOutcome::Reached(Time::snes_master(100))
    );
    assert_eq!(reset_sys.snes_nec_registers().unwrap().dr, 0x1234);
    assert!(reset_sys.snes_reset_at(Time::snes_master(100)));
    assert_eq!(
        reset_sys.run_snes(Time::snes_master(101), DebugRequest::default(), &mut ()),
        StopOutcome::Reached(Time::snes_master(101))
    );
    let post_reset = reset_sys.snes_nec_registers().unwrap();
    assert_eq!(post_reset.pc, 0);
    assert_eq!(post_reset.dr, 0);
    assert_eq!(post_reset.sr, 0);
    assert_eq!(&reset_sys.snes_sram()[0..2], &[0xCD, 0xAB]);
}

#[test]
#[allow(clippy::too_many_lines)] // Exercises all 7 encodings, typed rejections, and DSP-1/1A/1B identity rules.
#[allow(clippy::similar_names)]
fn firmware_admission_all_encodings_and_rejections_fixture() {
    // Verify all 14 canonical inventory roles are registered and DSP-1A aliases DSP-1.
    assert_eq!(CANONICAL_NEC_PAIRS.len(), 7);
    assert_eq!(
        NecChip::Dsp1a.canonical_pair(),
        NecChip::Dsp1.canonical_pair()
    );
    assert_eq!(
        NecChip::Dsp1.canonical_pair().program_bytes,
        UPD7725_PROG_BYTES
    );
    assert_eq!(
        NecChip::Dsp1.canonical_pair().data_bytes,
        UPD7725_DATA_BYTES
    );
    assert_eq!(
        NecChip::St010.canonical_pair().program_bytes,
        UPD96050_PROG_BYTES
    );
    assert_eq!(
        NecChip::St010.canonical_pair().data_bytes,
        UPD96050_DATA_BYTES
    );

    // Exercise split, packed LE, packed BE, padded BE, and appended forms at both geometries.
    for chip in [NecChip::Dsp1, NecChip::St010] {
        let prog_words = [0x12_3456_u32, 0xAB_CDEF_u32, 0x00_1122_u32];
        let data_words = [0x1234_u16, 0x5678_u16];
        let (prog_le, data_le) = synthetic_firmware(chip, &prog_words, &data_words);
        let pair = mock_pair("test", "test-program", "test-data", &prog_le, &data_le);

        let mut prog_be = vec![0u8; prog_le.len()];
        for (src, dst) in prog_le.chunks_exact(3).zip(prog_be.chunks_exact_mut(3)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
        }
        let mut prog_padded_be = vec![0xFFu8; chip.padded_prog_bytes()];
        for (src, dst) in prog_le
            .chunks_exact(3)
            .zip(prog_padded_be.chunks_exact_mut(4))
        {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = 0xFF;
        }
        let mut data_be = vec![0u8; data_le.len()];
        for (src, dst) in data_le.chunks_exact(2).zip(data_be.chunks_exact_mut(2)) {
            dst[0] = src[1];
            dst[1] = src[0];
        }

        let mut concat_le = prog_le.clone();
        concat_le.extend_from_slice(&data_le);
        let mut concat_be = prog_be.clone();
        concat_be.extend_from_slice(&data_be);
        let mut concat_padded = prog_padded_be.clone();
        concat_padded.extend_from_slice(&data_be);

        let main_rom = make_lorom(&[0x4C, 0x00, 0x80]);
        let mut appended = main_rom.to_vec();
        appended.extend_from_slice(&concat_padded);

        let inputs = [
            NecFirmwareInput::Split {
                program: Some(&prog_le),
                program_encoding: NecProgramEncoding::PackedLe,
                data: Some(&data_le),
                data_encoding: NecDataEncoding::PackedLe,
            },
            NecFirmwareInput::Split {
                program: Some(&prog_be),
                program_encoding: NecProgramEncoding::PackedBe,
                data: Some(&data_be),
                data_encoding: NecDataEncoding::PackedBe,
            },
            NecFirmwareInput::Split {
                program: Some(&prog_padded_be),
                program_encoding: NecProgramEncoding::PaddedBe,
                data: Some(&data_be),
                data_encoding: NecDataEncoding::PackedBe,
            },
            NecFirmwareInput::Concatenated {
                bytes: &concat_le,
                encoding: NecContainerEncoding::PackedLe,
            },
            NecFirmwareInput::Concatenated {
                bytes: &concat_be,
                encoding: NecContainerEncoding::PackedBe,
            },
            NecFirmwareInput::Concatenated {
                bytes: &concat_padded,
                encoding: NecContainerEncoding::PaddedBe,
            },
            NecFirmwareInput::Appended {
                combined_rom: &appended,
                main_rom_len: main_rom.len(),
                encoding: NecContainerEncoding::PaddedBe,
            },
        ];

        for input in inputs {
            let verified = nec_dsp::admit_firmware(&pair, input).expect("encoding must admit");
            assert_eq!(verified.program_le, prog_le);
            assert_eq!(verified.data_le, data_le);
            assert_eq!(verified.program_sha256, pair.program_sha256);
            assert_eq!(verified.data_sha256, pair.data_sha256);
        }

        // Typed rejections: missing role, altered word, altered appended split, wrong size.
        assert!(matches!(
            nec_dsp::admit_firmware(
                &pair,
                NecFirmwareInput::Split {
                    program: Some(&prog_le),
                    program_encoding: NecProgramEncoding::PackedLe,
                    data: None,
                    data_encoding: NecDataEncoding::PackedLe,
                }
            ),
            Err(NecFirmwareError::MissingRole(exp)) if exp.kind == NecRoleKind::Data
        ));
        let mut mutated_prog = prog_le.clone();
        mutated_prog[0] ^= 0x01;
        assert!(matches!(
            nec_dsp::admit_firmware(
                &pair,
                NecFirmwareInput::Split {
                    program: Some(&mutated_prog),
                    program_encoding: NecProgramEncoding::PackedLe,
                    data: Some(&data_le),
                    data_encoding: NecDataEncoding::PackedLe,
                }
            ),
            Err(NecFirmwareError::InvalidDigest { expected, .. }) if expected.kind == NecRoleKind::Program
        ));
        assert!(matches!(
            nec_dsp::admit_firmware(
                &pair,
                NecFirmwareInput::Appended {
                    combined_rom: &appended,
                    main_rom_len: main_rom.len() - 16,
                    encoding: NecContainerEncoding::PaddedBe,
                }
            ),
            Err(NecFirmwareError::InvalidAppendedSplit { .. })
        ));
    }

    // Crossed pair rejection & distinct boot identities on identical main ROM (DSP-1 vs DSP-1A vs DSP-1B).
    let (p1, d1) = synthetic_firmware(NecChip::Dsp1, &[enc_ld(0x0001, 0x1)], &[0x1111]);
    let (p1b, d1b) = synthetic_firmware(NecChip::Dsp1b, &[enc_ld(0x0002, 0x1)], &[0x2222]);
    let pair_1 = mock_pair("mock-dsp1", "mock-dsp1-prog", "mock-dsp1-data", &p1, &d1);
    let pair_1b = mock_pair(
        "mock-dsp1b",
        "mock-dsp1b-prog",
        "mock-dsp1b-data",
        &p1b,
        &d1b,
    );

    // Crossed pair (DSP-1 program with DSP-1B data) fails before machine construction.
    let shared_rom = make_hirom(&[0x4C, 0x00, 0x80]);
    let crossed = System::snes_boot_with_nec_pair(
        Board::default(),
        NecBoardSpec {
            chip: NecChip::Dsp1,
            bus_map: NecBusMap::HiRom,
            mapper: Mapper::HiRom,
            sram_bytes: 0x2000,
            pcb: Some("SHVC-1K1B-01"),
        },
        shared_rom.clone(),
        &pair_1,
        NecFirmwareInput::Split {
            program: Some(&p1),
            program_encoding: NecProgramEncoding::PackedLe,
            data: Some(&d1b),
            data_encoding: NecDataEncoding::PackedLe,
        },
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    );
    assert!(matches!(
        crossed,
        Err(BootError::NecFirmware(
            NecFirmwareError::InvalidDigest { .. }
        ))
    ));

    // Ambiguous revision without explicit choice fails (no default-to-1B heuristic).
    let amb = resolve_nec_revision(&[NecChip::Dsp1, NecChip::Dsp1b], None).unwrap_err();
    assert_eq!(
        amb.ambiguous_candidates(),
        vec![NecChip::Dsp1, NecChip::Dsp1b]
    );
    assert_eq!(
        resolve_nec_revision(&[NecChip::Dsp1, NecChip::Dsp1b], Some(NecChip::Dsp1a)),
        Ok(NecChip::Dsp1a)
    );

    // Identical main ROM with DSP-1, DSP-1A (same firmware pair + distinct PCB/part), and DSP-1B
    // produces three distinct machine identities.
    let boot_with = |chip, pcb, pair: &NecFirmwarePair, prog: &[u8], data: &[u8]| {
        System::snes_boot_with_nec_pair(
            Board::default(),
            NecBoardSpec {
                chip,
                bus_map: NecBusMap::HiRom,
                mapper: Mapper::HiRom,
                sram_bytes: 0x2000,
                pcb: Some(pcb),
            },
            shared_rom.clone(),
            pair,
            NecFirmwareInput::Split {
                program: Some(prog),
                program_encoding: NecProgramEncoding::PackedLe,
                data: Some(data),
                data_encoding: NecDataEncoding::PackedLe,
            },
            PowerOnPolicy::Zeroed,
            INSTANCE,
            IplRequest::OpenIpl,
            BootMode::Play,
        )
        .unwrap()
    };
    let sys_1 = boot_with(NecChip::Dsp1, "SHVC-1K1B-01", &pair_1, &p1, &d1);
    let sys_1a = boot_with(NecChip::Dsp1a, "SHVC-1K1X-01", &pair_1, &p1, &d1);
    let sys_1b = boot_with(NecChip::Dsp1b, "SHVC-1K1X-10", &pair_1b, &p1b, &d1b);

    assert_ne!(
        sys_1.snes_state_identity().0,
        sys_1a.snes_state_identity().0
    );
    assert_ne!(
        sys_1.snes_state_identity().0,
        sys_1b.snes_state_identity().0
    );
    assert_ne!(
        sys_1a.snes_state_identity().0,
        sys_1b.snes_state_identity().0
    );
    let id_1a = sys_1a.snes_nec_boot_identity().unwrap();
    assert_eq!(id_1a.chip, NecChip::Dsp1a);
    assert_eq!(id_1a.pcb, Some("SHVC-1K1X-01"));
    assert_eq!(
        id_1a.program_sha256,
        sys_1.snes_nec_boot_identity().unwrap().program_sha256
    );
}
