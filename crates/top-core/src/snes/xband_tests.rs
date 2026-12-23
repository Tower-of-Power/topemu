// SPDX-License-Identifier: MPL-2.0
//! Synthetic integration fixtures for `crates/top-core/src/snes/xband.rs`
//! §Fixtures for implementation (#947): pass-through and direct-window
//! exchange (USA 1 MiB + Japan 2 MiB), patch comparator & SNES exception
//! vector interception + transition restore, DSP-1 Super Mario Kart-style
//! coprocessor pass-through parity & missing-firmware refusal, offline modem
//! HACK-0022 residue/neighbor/isolation checks, Port 2 serial keyboard
//! ID-only/empty/multi-byte/Port-1/mid-packet-savestate round-trip, and
//! independent XBAND/game SRAM persistence + dual-cart File savestate
//! identity rejection. Zero retail ROM or firmware bytes.

use crate::snes::WithMachine;
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;
use sha2::{Digest, Sha256};
use top_cart::{
    snes::{
        Mapper, NecBoardSpec, NecBusMap, NecChip, NecDataEncoding, NecFirmwareInput,
        NecFirmwarePair, NecProgramEncoding, XBAND_JP_ROLE_ID, XBAND_SRAM_BYTES,
        XBAND_US_V101_ROLE_ID, XbandFirmwareError, XbandFirmwareInput, XbandFirmwareProfile,
        snes_xband_header_fingerprint,
    },
    xband_asic::{MAP_HIGH_ROM, SlotSelect},
};
use top_state::file::Directory;
use top_time::Time;
use top_upd77c25::{SR_RQM, pack_program_word};

use crate::{
    System,
    snes::{
        Board, BootError, BootMode, DebugRequest, IplRequest, Memory, Snes, SnesDebugExt, SnesExt,
        SnesInputExt, SnesRunExt, SnesStateExt, StopOutcome, XBAND_KEYBOARD_ID,
        XBAND_MAP_FIXED_INTERNAL, XBAND_MAP_INTERNAL_REGS, XBAND_MAP_SNES_EXCEPTIONS,
        XBAND_PATCH_ENABLE_TRANSITION, XBAND_TRANSITION_FORCE, XBAND_TRANSITION_HIDE_GAME,
        board::PowerOnPolicy, chips::nec_dsp, snes_xband_admit_stock_firmware,
        snes_xband_digest_firmware, snes_xband_synthetic_rom,
    },
};

const INSTANCE: NonZeroU64 = NonZeroU64::new(0x9470_0001).unwrap();
const SYNTH_US_ROLE: &str = "snes-xband-synth-us";
const SYNTH_JP_ROLE: &str = "snes-xband-synth-jp";
const LOROM: Mapper = Mapper::LoRom {
    lower_rom: false,
    full_sram: false,
};

fn synthetic_lorom_game(reset_vec: u16, seed: u8, sram_len: usize) -> (Box<[u8]>, usize) {
    let mut rom = vec![seed; 0x8000];
    // Reset code at $00:8000: SEI; STP
    rom[0] = 0x78;
    rom[1] = 0xdb;
    rom[0x0010] = seed.wrapping_add(1);
    rom[0x7fc0..0x7fd5].copy_from_slice(b"SYNTH XBAND LOROM    ");
    rom[0x7fd5] = 0x20;
    rom[0x7fd6] = if sram_len != 0 { 0x02 } else { 0x00 };
    rom[0x7fd7] = 0x05;
    rom[0x7fd8] = if sram_len == 0x2000 { 0x03 } else { 0x00 };
    rom[0x7fdc..0x7fde].copy_from_slice(&0xaa55u16.to_le_bytes());
    rom[0x7fde..0x7fe0].copy_from_slice(&0x55aau16.to_le_bytes());
    rom[0x7ffc..0x7ffe].copy_from_slice(&reset_vec.to_le_bytes());
    (rom.into_boxed_slice(), sram_len)
}

fn synthetic_hirom_game(reset_vec: u16, seed: u8, sram_len: usize) -> (Box<[u8]>, usize) {
    let mut rom = vec![seed; 0x1_0000];
    rom[0x1234] = seed.wrapping_add(0x11);
    rom[0x1235] = seed.wrapping_add(0x22);
    rom[0x8000] = 0x78;
    rom[0x8001] = 0xdb;
    rom[0xffc0..0xffd5].copy_from_slice(b"SYNTH XBAND HIROM    ");
    rom[0xffd5] = 0x21;
    rom[0xffd6] = if sram_len != 0 { 0x02 } else { 0x00 };
    rom[0xffd7] = 0x06;
    rom[0xffd8] = if sram_len == 0x8000 { 0x05 } else { 0x01 };
    rom[0xffdc..0xffde].copy_from_slice(&0x1234u16.to_le_bytes());
    rom[0xffde..0xffe0].copy_from_slice(&0xedccu16.to_le_bytes());
    rom[0xffee..0xfff0].copy_from_slice(&0x9123u16.to_le_bytes());
    rom[0xfffc..0xfffe].copy_from_slice(&reset_vec.to_le_bytes());
    (rom.into_boxed_slice(), sram_len)
}

const fn enc_ld(imm: u16, dst: u8) -> u32 {
    let [lo, hi] = imm.to_le_bytes();
    let w = u32::from_le_bytes([lo, hi, 0, 0]);
    let d = u32::from_le_bytes([dst & 0xf, 0, 0, 0]);
    (3u32 << 22) | (w << 6) | d
}

const fn enc_jp(brch: u16, page: u8, na: u16) -> u32 {
    let [blo, bhi] = (brch & 0x1ff).to_le_bytes();
    let b = u32::from_le_bytes([blo, bhi, 0, 0]);
    let [nlo, nhi] = (na & 0x7ff).to_le_bytes();
    let n = u32::from_le_bytes([nlo, nhi, 0, 0]);
    let p = u32::from_le_bytes([page & 3, 0, 0, 0]);
    (2u32 << 22) | (b << 13) | (n << 2) | p
}

fn synthetic_dsp1_firmware(word: u16) -> (Vec<u8>, Vec<u8>, NecFirmwarePair) {
    // PC 0: LD DR, #word (publishes `word` and raises RQM)
    // PC 1: JRQM 1       (self-polling loop while RQM=1)
    let prog_words = [enc_ld(word, 0x6), enc_jp(0x0be, 0, 1)];
    let mut prog = vec![0u8; NecChip::Dsp1.prog_bytes()];
    for (idx, &insn) in prog_words.iter().enumerate() {
        let packed = pack_program_word(insn);
        let base = idx * 3;
        prog[base..base + 3].copy_from_slice(&packed);
    }
    let data = vec![0x55u8; NecChip::Dsp1.data_bytes()];
    let pair = nec_dsp::digest_firmware_pair(
        "synth-dsp1",
        "synth-dsp1-prog",
        "synth-dsp1-data",
        &prog,
        &data,
    );
    (prog, data, pair)
}

#[allow(clippy::result_large_err)]
fn boot_synth_xband(
    profile: XbandFirmwareProfile,
    xband_rom: &[u8],
    offline_modem: bool,
    game_mapper: Mapper,
    game_rom: Box<[u8]>,
    game_sram_len: usize,
) -> Result<System<Snes>, BootError> {
    let role = match profile {
        XbandFirmwareProfile::UsaV101 => SYNTH_US_ROLE,
        XbandFirmwareProfile::Japan => SYNTH_JP_ROLE,
    };
    let spec = snes_xband_digest_firmware(role, profile, xband_rom);
    System::snes_boot_with_xband_spec(
        Board::Ntsc3Chip213,
        &spec,
        false,
        XbandFirmwareInput::Image {
            role_id: role,
            bytes: xband_rom,
        },
        offline_modem,
        game_mapper,
        game_rom,
        game_sram_len,
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
}

fn run_to(sys: &mut System<Snes>, master: u64) {
    let end = Time::snes_master(master);
    assert_eq!(
        sys.run_snes(end, DebugRequest::default(), &mut ()),
        StopOutcome::Reached(end)
    );
}

fn kb_read_pair(sys: &mut System<Snes>) -> u8 {
    let raw = sys.with_machine(|m| m.read(0x00_4017));
    assert_eq!(raw & 0x1c, 0x1c, "$4017 bits 4:2 must remain high");
    (!raw) & 0x03
}

fn kb_read_byte(sys: &mut System<Snes>) -> u8 {
    let p0 = kb_read_pair(sys);
    let p1 = kb_read_pair(sys);
    let p2 = kb_read_pair(sys);
    let p3 = kb_read_pair(sys);
    p0 | (p1 << 2) | (p2 << 4) | (p3 << 6)
}

fn kb_read_nibble(sys: &mut System<Snes>) -> u8 {
    let p0 = kb_read_pair(sys);
    let p1 = kb_read_pair(sys);
    p0 | (p1 << 2)
}

#[test]
fn xband_passthrough_switch_direct_exchange_and_japan_2mib_aperture() {
    let xband_us =
        snes_xband_synthetic_rom(XbandFirmwareProfile::UsaV101, &[0x78, 0xdb], 0x8000, 0x10);
    let (game_rom, game_sram_len) = synthetic_lorom_game(0x9000, 0x62, 0x2000);
    let game_digest_before: [u8; 32] = Sha256::digest(&game_rom).into();

    let mut sys = boot_synth_xband(
        XbandFirmwareProfile::UsaV101,
        &xband_us,
        true,
        LOROM,
        game_rom,
        game_sram_len,
    )
    .expect("boot synthetic USA XBAND + LoROM");

    assert!(sys.snes_has_xband());
    assert_eq!(
        sys.snes_xband_scalars().unwrap().asic.slot(),
        SlotSelect::Initial
    );

    // At reset, XBAND owns the bus: $00:FFFC..$00:FFFD is XBAND's reset vector ($8000),
    // $D0..$DF reads 1 MiB XBAND ROM, and $E0 reads/writes 64 KiB XBAND SRAM.
    let reset_lo = sys.with_machine(|m| m.read(0x00_fffc));
    let reset_hi = sys.with_machine(|m| m.read(0x00_fffd));
    assert_eq!(u16::from_le_bytes([reset_lo, reset_hi]), 0x8000);
    assert_eq!(sys.with_machine(|m| m.read(0xd0_0000)), 0x10);
    assert_eq!(sys.with_machine(|m| m.read(0xdf_0000)), 0x1f);

    sys.with_machine(|m| m.write(0xe0_0042, 0x9b, 0, false));
    assert_eq!(sys.with_machine(|m| m.read(0xe0_0042)), 0x9b);

    // Toggle D2 (MAP_HIGH_ROM) via $FB:FE02: exchanges $D0..$DF (now SRAM) and $E0 (now ROM).
    let ctrl_high = XBAND_MAP_FIXED_INTERNAL | XBAND_MAP_INTERNAL_REGS | MAP_HIGH_ROM;
    sys.with_machine(|m| m.write(0xfb_fe02, ctrl_high, 0, false));
    assert!(sys.snes_xband_scalars().unwrap().asic.high_rom());
    assert_eq!(sys.with_machine(|m| m.read(0xd0_0042)), 0x9b);
    assert_eq!(sys.with_machine(|m| m.read(0xe0_0000)), 0x10);
    sys.with_machine(|m| m.write(0xd0_0042, 0xc3, 0, false));

    // Clear D2 back to normal direct map and verify write persisted in XBAND SRAM.
    let ctrl_low = XBAND_MAP_FIXED_INTERNAL | XBAND_MAP_INTERNAL_REGS;
    sys.with_machine(|m| m.write(0xfb_fe02, ctrl_low, 0, false));
    assert_eq!(sys.with_machine(|m| m.read(0xe0_0042)), 0xc3);

    // Force transition to Game slot ($FB:FE00 = D3 force, D0=0).
    sys.with_machine(|m| m.write(0xfb_fe00, XBAND_TRANSITION_FORCE, 0, false));
    assert_eq!(
        sys.snes_xband_scalars().unwrap().asic.slot(),
        SlotSelect::Game
    );
    let game_lo = sys.with_machine(|m| m.read(0x00_fffc));
    let game_hi = sys.with_machine(|m| m.read(0x00_fffd));
    assert_eq!(u16::from_le_bytes([game_lo, game_hi]), 0x9000);
    assert_eq!(sys.with_machine(|m| m.read(0x00_8010)), 0x63);

    // Force transition back to XBAND slot ($FB:FE00 = D3 force | D0 hide game).
    sys.with_machine(|m| {
        m.write(
            0xfb_fe00,
            XBAND_TRANSITION_FORCE | XBAND_TRANSITION_HIDE_GAME,
            0,
            false,
        );
    });
    assert_eq!(
        sys.snes_xband_scalars().unwrap().asic.slot(),
        SlotSelect::Xband
    );
    assert_eq!(sys.with_machine(|m| m.read(0xd0_0000)), 0x10);
    assert_eq!(sys.snes_media_digest(), game_digest_before);

    // Verify Japan 2 MiB XBAND profile exposes the full $C0..=$DF 2 MiB aperture without truncation.
    let xband_jp =
        snes_xband_synthetic_rom(XbandFirmwareProfile::Japan, &[0x78, 0xdb], 0x8000, 0x40);
    let (game_rom2, game_sram2) = synthetic_lorom_game(0x9000, 0x33, 0);
    let mut jp_sys = boot_synth_xband(
        XbandFirmwareProfile::Japan,
        &xband_jp,
        true,
        LOROM,
        game_rom2,
        game_sram2,
    )
    .expect("boot synthetic Japan 2 MiB XBAND");
    assert_eq!(jp_sys.snes_xband_rom().unwrap().len(), 0x20_0000);
    assert_eq!(jp_sys.with_machine(|m| m.read(0xc0_0000)), 0x40);
    assert_eq!(jp_sys.with_machine(|m| m.read(0xcf_0000)), 0x4f);
    assert_eq!(jp_sys.with_machine(|m| m.read(0xd0_0000)), 0x50);
    assert_eq!(jp_sys.with_machine(|m| m.read(0xdf_0000)), 0x5f);
}

#[test]
fn xband_patch_comparator_exception_vector_and_transition_restore() {
    let xband_us =
        snes_xband_synthetic_rom(XbandFirmwareProfile::UsaV101, &[0x78, 0xdb], 0x8000, 0x20);
    let (game_rom, game_sram_len) = synthetic_hirom_game(0x8000, 0x40, 0x2000);
    let game_digest_before: [u8; 32] = Sha256::digest(&game_rom).into();

    let mut sys = boot_synth_xband(
        XbandFirmwareProfile::UsaV101,
        &xband_us,
        true,
        Mapper::HiRom,
        game_rom,
        game_sram_len,
    )
    .expect("boot synthetic XBAND + HiROM");

    // Populate XBAND SRAM replacement table (base 0x0010 -> offset 0x0200, slot 0 = 0xA7).
    sys.with_machine(|m| m.write(0xe0_0200, 0xa7, 0, false));
    // Populate bounded SRAM handler at $8000 (opcode 0x40 RTI) and exception vector $FFEE..$FFEF -> $8000.
    sys.with_machine(|m| m.write(0xe0_8000, 0x40, 0, false));
    sys.with_machine(|m| m.write(0xe0_ffee, 0x00, 0, false));
    sys.with_machine(|m| m.write(0xe0_ffef, 0x80, 0, false));

    // Program slot 0 comparator for game read $C0:1234.
    sys.with_machine(|m| m.write(0xfb_c000, 0x34, 0, false));
    sys.with_machine(|m| m.write(0xfb_c002, 0x12, 0, false));
    sys.with_machine(|m| m.write(0xfb_c004, 0xc0, 0, false));
    // Program transition comparator for $00:8000 (inside bounded SRAM handler).
    sys.with_machine(|m| m.write(0xfb_c070, 0x00, 0, false));
    sys.with_machine(|m| m.write(0xfb_c072, 0x80, 0, false));
    sys.with_machine(|m| m.write(0xfb_c074, 0x00, 0, false));
    // Bounded SRAM window: base = 0x0200 ($8000), limit = 0x0204 ($8100).
    sys.with_machine(|m| m.write(0xfb_c0c0, 0x00, 0, false));
    sys.with_machine(|m| m.write(0xfb_c0c2, 0x02, 0, false));
    sys.with_machine(|m| m.write(0xfb_c0c8, 0x04, 0, false));
    sys.with_machine(|m| m.write(0xfb_c0ca, 0x02, 0, false));
    // Replacement base = 0x0010 (byte offset 0x0200).
    sys.with_machine(|m| m.write(0xfb_c0d0, 0x10, 0, false));
    sys.with_machine(|m| m.write(0xfb_c0d2, 0x00, 0, false));
    // Enable patch slot 0 (bit 0) and transition comparator (high byte D6 = 0x40).
    sys.with_machine(|m| m.write(0xfb_c0d8, 0x01, 0, false));
    sys.with_machine(|m| {
        m.write(
            0xfb_c0da,
            XBAND_PATCH_ENABLE_TRANSITION.to_le_bytes()[1],
            0,
            false,
        );
    });

    // Enable SNES exception decode (D5) alongside fixed + internal registers, then switch to Game.
    let map_ctrl = XBAND_MAP_SNES_EXCEPTIONS | XBAND_MAP_FIXED_INTERNAL | XBAND_MAP_INTERNAL_REGS;
    sys.with_machine(|m| m.write(0xfb_fe02, map_ctrl, 0, false));
    sys.with_machine(|m| m.write(0xfb_fe00, XBAND_TRANSITION_FORCE, 0, false));

    // Unmatched game read ($C0:1235) reaches the game ROM; matching read ($C0:1234) returns XBAND SRAM.
    assert_eq!(sys.with_machine(|m| m.read(0xc0_1235)), 0x62);
    assert_eq!(sys.with_machine(|m| m.read(0xc0_1234)), 0xa7);
    assert!(!sys.snes_xband_scalars().unwrap().in_exception);

    // Side-effect-free peek of $00:FFEE sees XBAND vector without entering exception mode.
    assert_eq!(sys.snes_peek(0x00_ffee), Some(0x00));
    assert!(!sys.snes_xband_scalars().unwrap().in_exception);

    // Real S-CPU vector fetch at $00:FFEE..$00:FFEF enters exception mode and returns XBAND vector $8000.
    let vec_lo = sys.with_machine(|m| m.read(0x00_ffee));
    let vec_hi = sys.with_machine(|m| m.read(0x00_ffef));
    assert_eq!(u16::from_le_bytes([vec_lo, vec_hi]), 0x8000);
    assert!(sys.snes_xband_scalars().unwrap().in_exception);

    // Handler fetch at transition address $00:8000 returns XBAND SRAM handler byte (0x40)
    // and exits exception mode so the following read returns the underlying game byte (0x78).
    assert_eq!(sys.with_machine(|m| m.read(0x00_8000)), 0x40);
    assert!(!sys.snes_xband_scalars().unwrap().in_exception);
    assert_eq!(sys.with_machine(|m| m.read(0x00_8000)), 0x78);

    // Immutable game media digest is untouched.
    assert_eq!(sys.snes_media_digest(), game_digest_before);
}

#[test]
#[allow(clippy::too_many_lines)] // End-to-end DSP-1 pass-through parity and missing-firmware fixture.
fn xband_dsp1_passthrough_matches_direct_board_and_refuses_missing_firmware() {
    let xband_us =
        snes_xband_synthetic_rom(XbandFirmwareProfile::UsaV101, &[0x78, 0xdb], 0x8000, 0x10);
    let (game_rom, _) = synthetic_hirom_game(0x8000, 0x30, 0x0800);
    let (dsp_prog, dsp_data, dsp_pair) = synthetic_dsp1_firmware(0x5a3c);
    let dsp_spec = NecBoardSpec {
        chip: NecChip::Dsp1,
        bus_map: NecBusMap::HiRom,
        mapper: Mapper::HiRom,
        sram_bytes: 0x0800,
        pcb: Some("SHVC-1K1B-01"),
    };
    let xband_spec =
        snes_xband_digest_firmware(SYNTH_US_ROLE, XbandFirmwareProfile::UsaV101, &xband_us);

    // Missing DSP firmware must fail during resolution before constructing the machine.
    let missing = System::snes_boot_with_xband_spec_and_nec_pair(
        Board::Ntsc3Chip213,
        &xband_spec,
        false,
        XbandFirmwareInput::Image {
            role_id: SYNTH_US_ROLE,
            bytes: &xband_us,
        },
        true,
        dsp_spec,
        game_rom.clone(),
        &dsp_pair,
        NecFirmwareInput::Split {
            program: None,
            program_encoding: NecProgramEncoding::PackedLe,
            data: None,
            data_encoding: NecDataEncoding::PackedLe,
        },
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    );
    assert!(matches!(missing, Err(BootError::NecFirmware(_))));

    let nec_input = NecFirmwareInput::Split {
        program: Some(&dsp_prog),
        program_encoding: NecProgramEncoding::PackedLe,
        data: Some(&dsp_data),
        data_encoding: NecDataEncoding::PackedLe,
    };

    // Boot both direct DSP-1 HiROM board and XBAND + DSP-1 pass-through composition.
    let mut direct = System::snes_boot_with_nec_pair(
        Board::Ntsc3Chip213,
        dsp_spec,
        game_rom.clone(),
        &dsp_pair,
        nec_input,
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
    .expect("boot direct DSP-1 board");

    let mut composed = System::snes_boot_with_xband_spec_and_nec_pair(
        Board::Ntsc3Chip213,
        &xband_spec,
        false,
        XbandFirmwareInput::Image {
            role_id: SYNTH_US_ROLE,
            bytes: &xband_us,
        },
        true,
        dsp_spec,
        game_rom,
        &dsp_pair,
        nec_input,
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
    .expect("boot XBAND + DSP-1 board");

    // Advance enough master clocks for the NEC DSP to execute LD DR = 0x5A3C and set RQM.
    run_to(&mut direct, 200);
    run_to(&mut composed, 200);

    // While XBAND owns the bus, hidden DSP-1 ports ($00:6000/$7000) and game SRAM ($20:6000)
    // must NOT be reached.
    composed.with_machine(|m| m.state.mdr = 0x44);
    assert_eq!(composed.with_machine(|m| m.read(0x00_7000)), 0x44);
    composed.with_machine(|m| m.write(0x20_6005, 0xee, 0, false));
    assert_eq!(composed.snes_sram()[5], 0x00);

    // Switch XBAND to Game slot and compare DSP-1 SR/DR + bank mirrors + child SRAM
    // directly against the standalone board.
    composed.with_machine(|m| m.write(0xfb_fe00, XBAND_TRANSITION_FORCE, 0, false));

    let direct_sr = direct.with_machine(|m| m.read(0x00_7000));
    let comp_sr = composed.with_machine(|m| m.read(0x00_7000));
    assert_eq!(comp_sr, direct_sr);
    assert_ne!(comp_sr & SR_RQM.to_le_bytes()[1], 0);

    // Bank $80 mirror reaches the exact same DSP-1 SR/DR.
    assert_eq!(
        composed.with_machine(|m| m.read(0x80_7000)),
        direct.with_machine(|m| m.read(0x80_7000))
    );
    let direct_dr_lo = direct.with_machine(|m| m.read(0x00_6000));
    let direct_dr_hi = direct.with_machine(|m| m.read(0x80_6000));
    let comp_dr_lo = composed.with_machine(|m| m.read(0x00_6000));
    let comp_dr_hi = composed.with_machine(|m| m.read(0x80_6000));
    assert_eq!([comp_dr_lo, comp_dr_hi], [direct_dr_lo, direct_dr_hi]);
    assert_eq!(u16::from_le_bytes([comp_dr_lo, comp_dr_hi]), 0x5a3c);

    // Child 2 KiB battery SRAM responds normally via $20:6005 / $A0:6005 mirror.
    direct.with_machine(|m| m.write(0x20_6005, 0x7d, 0, false));
    composed.with_machine(|m| m.write(0x20_6005, 0x7d, 0, false));
    assert_eq!(
        composed.with_machine(|m| m.read(0xa0_6005)),
        direct.with_machine(|m| m.read(0xa0_6005))
    );
    assert_eq!(composed.snes_sram()[5], 0x7d);
    assert_eq!(composed.snes_xband_sram().unwrap()[5], 0x00);
}

#[test]
fn xband_offline_modem_status_preserves_bus_residue_neighbors_and_game_isolation() {
    let xband_us =
        snes_xband_synthetic_rom(XbandFirmwareProfile::UsaV101, &[0x78, 0xdb], 0x8000, 0x10);
    let (game_rom, _) = synthetic_hirom_game(0x8000, 0x51, 0);

    let mut sys = boot_synth_xband(
        XbandFirmwareProfile::UsaV101,
        &xband_us,
        true,
        Mapper::HiRom,
        game_rom.clone(),
        0,
    )
    .expect("boot XBAND with offline modem enabled");

    // Peek does not mark the hack as fired.
    sys.with_machine(|m| m.state.mdr = 0x00);
    assert_eq!(sys.snes_peek(0xfb_c1bc), Some(0x08));
    assert!(!sys.snes_xband_offline_modem_fired());

    // Exercise opposite bus residues on both Rockwell status ports.
    for (mdr, expected_tx, expected_cp) in [
        (0x00u8, 0x08u8, 0x00u8),
        (0xffu8, 0xffu8, 0x7fu8),
        (0x55u8, 0x5du8, 0x55u8),
        (0xaau8, 0xaau8, 0x2au8),
    ] {
        sys.with_machine(|m| m.state.mdr = mdr);
        assert_eq!(sys.with_machine(|m| m.read(0xfb_c1bc)), expected_tx);
        sys.with_machine(|m| m.state.mdr = mdr);
        assert_eq!(sys.with_machine(|m| m.read(0xfb_c196)), expected_cp);
    }
    assert!(sys.snes_xband_offline_modem_fired());

    // Software reset write ($FB:C188 D6) and writes to status/neighbor ports do not alter settled bits.
    sys.with_machine(|m| m.write(0xfb_c188, 0x40, 0, false));
    assert!(sys.snes_xband_scalars().unwrap().pump_soft_reset);
    sys.with_machine(|m| m.write(0xfb_c1bc, 0x00, 0, false));
    sys.with_machine(|m| m.write(0xfb_c196, 0xff, 0, false));

    // Odd addresses and neighboring even addresses remain undriven (return MDR residue).
    for neighbor in [
        0xfb_c194u32,
        0xfb_c197,
        0xfb_c198,
        0xfb_c1ba,
        0xfb_c1bd,
        0xfb_c1be,
    ] {
        sys.with_machine(|m| m.state.mdr = 0xa5);
        assert_eq!(sys.with_machine(|m| m.read(neighbor)), 0xa5);
    }
    sys.with_machine(|m| m.state.mdr = 0x00);
    assert_eq!(sys.with_machine(|m| m.read(0xfb_c1bc)), 0x08);
    sys.with_machine(|m| m.state.mdr = 0xff);
    assert_eq!(sys.with_machine(|m| m.read(0xfb_c196)), 0x7f);

    // When the game owns the bus, $FB:C1BC and $FB:C196 pass through to game ROM (0x51).
    sys.with_machine(|m| m.write(0xfb_fe00, XBAND_TRANSITION_FORCE, 0, false));
    assert_eq!(sys.with_machine(|m| m.read(0xfb_c1bc)), 0x51);
    assert_eq!(sys.with_machine(|m| m.read(0xfb_c196)), 0x51);

    // With offline modem disabled, both status ports stay undriven and hack flag remains false.
    let mut off = boot_synth_xband(
        XbandFirmwareProfile::UsaV101,
        &xband_us,
        false,
        Mapper::HiRom,
        game_rom,
        0,
    )
    .expect("boot XBAND with offline modem disabled");
    off.with_machine(|m| m.state.mdr = 0x00);
    assert_eq!(off.with_machine(|m| m.read(0xfb_c1bc)), 0x00);
    off.with_machine(|m| m.state.mdr = 0xff);
    assert_eq!(off.with_machine(|m| m.read(0xfb_c196)), 0xff);
    assert!(!off.snes_xband_offline_modem_fired());
}

#[test]
#[allow(clippy::too_many_lines)] // Exercises ID-only, Port 1 pad, multi-byte, empty, and mid-packet restores together.
fn xband_port2_keyboard_id_only_multibyte_port1_and_mid_packet_restore() {
    let xband_us =
        snes_xband_synthetic_rom(XbandFirmwareProfile::UsaV101, &[0x78, 0xdb], 0x8000, 0x10);
    let (game_rom, _) = synthetic_lorom_game(0x8000, 0x11, 0);
    let mut sys = boot_synth_xband(
        XbandFirmwareProfile::UsaV101,
        &xband_us,
        true,
        LOROM,
        game_rom,
        0,
    )
    .expect("boot XBAND for keyboard test");

    assert!(sys.snes_set_xband_keyboard(true));
    assert!(sys.snes_xband_keyboard_attached());
    assert!(sys.snes_pad(0, Some(0xa550)));

    // Queue A make ($1C), A break ($F0, $1C), Up make ($E0, $75) = 5 bytes.
    assert!(sys.snes_xband_keyboard_push_make(0x1c, false));
    assert!(sys.snes_xband_keyboard_push_break(0x1c, false));
    assert!(sys.snes_xband_keyboard_push_make(0x75, true));
    assert_eq!(sys.snes_xband_keyboard_queued(), 5);

    // ID-only probe: lower $4201.7, read pair 0, raise $4201.7, read pairs 1..3.
    sys.with_machine(|m| m.write(0x00_4201, 0x7f, 0, false));
    let p0 = kb_read_pair(&mut sys);
    sys.with_machine(|m| m.write(0x00_4201, 0xff, 0, false));
    let p1 = kb_read_pair(&mut sys);
    let p2 = kb_read_pair(&mut sys);
    let p3 = kb_read_pair(&mut sys);
    assert_eq!(p0 | (p1 << 2) | (p2 << 4) | (p3 << 6), XBAND_KEYBOARD_ID);
    assert_eq!(
        sys.snes_xband_keyboard_queued(),
        5,
        "ID-only probe must retain queued scancodes"
    );

    // Port 1 standard pad still works normally while Port 2 holds the XBAND keyboard.
    sys.with_machine(|m| m.write(0x00_4016, 0x01, 0, false));
    sys.with_machine(|m| m.write(0x00_4016, 0x00, 0, false));
    let mut pad1 = 0u16;
    for _ in 0..16 {
        pad1 = (pad1 << 1) | u16::from(sys.with_machine(|m| m.read(0x00_4016)) & 1);
    }
    assert_eq!(pad1, 0xa550);

    // Full scan: lower $4201.7, read ID ($78), count (5), and first two bytes ($1C, $F0).
    sys.with_machine(|m| m.write(0x00_4201, 0x7f, 0, false));
    assert_eq!(kb_read_byte(&mut sys), XBAND_KEYBOARD_ID);
    assert_eq!(kb_read_nibble(&mut sys), 5);
    assert_eq!(kb_read_byte(&mut sys), 0x1c);
    assert_eq!(kb_read_byte(&mut sys), 0xf0);

    // Save BOTH Positional and File savestates in the middle of the 5-byte packet!
    let mut scratch = sys.state_scratch();
    let mut pos_buf = vec![0u8; sys.snes_positional_len()];
    sys.save_snes_positional(&mut pos_buf, &mut scratch)
        .expect("save mid-packet positional state");
    let (file_cap, file_entries) = sys
        .snes_file_requirements(&mut scratch)
        .expect("file requirements");
    let mut file_buf = vec![0u8; file_cap];
    let file_len = sys
        .save_snes_file(&mut file_buf, &mut scratch)
        .expect("save mid-packet file state");

    // Finish draining remaining 3 bytes on live machine ($1C, $E0, $75), then raise IOBIT.
    let live_tail = [
        kb_read_byte(&mut sys),
        kb_read_byte(&mut sys),
        kb_read_byte(&mut sys),
    ];
    assert_eq!(live_tail, [0x1c, 0xe0, 0x75]);
    sys.with_machine(|m| m.write(0x00_4201, 0xff, 0, false));

    // Empty scan after drain returns ID $78 and count 0.
    sys.with_machine(|m| m.write(0x00_4201, 0x7f, 0, false));
    assert_eq!(kb_read_byte(&mut sys), XBAND_KEYBOARD_ID);
    assert_eq!(kb_read_nibble(&mut sys), 0);
    sys.with_machine(|m| m.write(0x00_4201, 0xff, 0, false));

    // Restore mid-packet Positional state and confirm identical remaining bytes.
    sys.load_snes_positional(&pos_buf, &mut scratch)
        .expect("restore mid-packet positional state");
    assert_eq!(
        [
            kb_read_byte(&mut sys),
            kb_read_byte(&mut sys),
            kb_read_byte(&mut sys)
        ],
        live_tail
    );

    // Restore mid-packet File state and confirm identical remaining bytes.
    let mut dir = Directory::new(file_entries);
    sys.load_snes_file(&file_buf[..file_len], &mut scratch, &mut dir)
        .expect("restore mid-packet file state");
    assert_eq!(
        [
            kb_read_byte(&mut sys),
            kb_read_byte(&mut sys),
            kb_read_byte(&mut sys)
        ],
        live_tail
    );
}

#[test]
#[allow(clippy::too_many_lines)] // Exercises dual-cart SRAM separation and all four File identity rejection vectors.
#[allow(clippy::similar_names)]
fn xband_independent_sram_and_dual_cart_file_identity_rejection() {
    let xband_a =
        snes_xband_synthetic_rom(XbandFirmwareProfile::UsaV101, &[0x78, 0xdb], 0x8000, 0x10);
    let xband_b =
        snes_xband_synthetic_rom(XbandFirmwareProfile::UsaV101, &[0x78, 0xdb], 0x8000, 0x90);
    let (game_a_rom, game_a_sram_len) = synthetic_lorom_game(0x9000, 0x21, 0x2000);
    let (game_b_rom, game_b_sram_len) = synthetic_hirom_game(0x8000, 0x77, 0x8000);

    // Boot XBAND + Game A with distinct initial battery signatures.
    let mut sys_a = boot_synth_xband(
        XbandFirmwareProfile::UsaV101,
        &xband_a,
        true,
        LOROM,
        game_a_rom.clone(),
        game_a_sram_len,
    )
    .expect("boot XBAND + Game A");

    let mut xband_save = vec![0u8; XBAND_SRAM_BYTES];
    xband_save[0x0010] = 0xab;
    let mut game_a_save = vec![0u8; game_a_sram_len];
    game_a_save[0x0008] = 0xcd;
    sys_a.snes_xband_import_sram(&xband_save).unwrap();
    sys_a.snes_import_initial_sram(&game_a_save).unwrap();

    // Mutate XBAND SRAM while XBAND owns the bus; Game A SRAM stays untouched.
    sys_a.with_machine(|m| m.write(0xe0_0011, 0xef, 0, false));
    assert_eq!(sys_a.snes_xband_sram().unwrap()[0x0010], 0xab);
    assert_eq!(sys_a.snes_xband_sram().unwrap()[0x0011], 0xef);
    assert_eq!(sys_a.snes_sram()[0x0008], 0xcd);

    // Switch to Game A and mutate Game A SRAM; XBAND SRAM stays untouched.
    sys_a.with_machine(|m| m.write(0xfb_fe00, XBAND_TRANSITION_FORCE, 0, false));
    sys_a.with_machine(|m| m.write(0x70_0009, 0x55, 0, false));
    assert_eq!(sys_a.snes_sram()[0x0009], 0x55);
    assert_eq!(sys_a.snes_xband_sram().unwrap()[0x0011], 0xef);

    let exported_xband_sram = sys_a.snes_xband_sram().unwrap().to_vec();
    let exported_game_a_sram = sys_a.snes_sram().to_vec();

    // Swap child board to Game B while keeping the same XBAND SRAM store.
    let mut sys_b = boot_synth_xband(
        XbandFirmwareProfile::UsaV101,
        &xband_a,
        true,
        Mapper::HiRom,
        game_b_rom.clone(),
        game_b_sram_len,
    )
    .expect("boot XBAND + Game B");
    sys_b.snes_xband_import_sram(&exported_xband_sram).unwrap();
    assert_eq!(sys_b.snes_xband_sram().unwrap()[0x0011], 0xef);
    assert_eq!(sys_b.snes_sram()[0x0008], 0x00);

    // Reopen Game A directly without XBAND and verify its standalone SRAM works.
    let mut direct_a = System::snes_boot(
        Board::Ntsc3Chip213,
        LOROM,
        game_a_rom.clone(),
        game_a_sram_len,
        PowerOnPolicy::Zeroed,
        INSTANCE,
    )
    .expect("boot Game A directly");
    direct_a
        .snes_import_initial_sram(&exported_game_a_sram)
        .unwrap();
    assert_eq!(direct_a.snes_sram()[0x0008], 0xcd);
    assert_eq!(direct_a.snes_sram()[0x0009], 0x55);

    // Save a File savestate of XBAND A + Game A (offline_modem = true).
    let mut scratch = sys_a.state_scratch();
    let (cap, entries) = sys_a.snes_file_requirements(&mut scratch).unwrap();
    let mut file_bytes = vec![0u8; cap];
    let len = sys_a.save_snes_file(&mut file_bytes, &mut scratch).unwrap();
    let saved = &file_bytes[..len];

    // Helper verifying that loading `saved` into `target` fails WITHOUT mutating `target`.
    let assert_rejected = |target: &mut System<Snes>, label: &str| {
        target.with_machine(|m| m.write(0xe0_0000, 0x99, 0, false));
        let before_xband = target.snes_xband_sram().unwrap()[0];
        let mut target_scratch = target.state_scratch();
        let mut dir = Directory::new(entries);
        assert!(
            target
                .load_snes_file(saved, &mut target_scratch, &mut dir)
                .is_err(),
            "File restore must reject mismatch: {label}"
        );
        assert_eq!(
            target.snes_xband_sram().unwrap()[0],
            before_xband,
            "Rejected File restore must not mutate state: {label}"
        );
    };

    // 1. Wrong XBAND firmware
    let mut wrong_fw = boot_synth_xband(
        XbandFirmwareProfile::UsaV101,
        &xband_b,
        true,
        LOROM,
        game_a_rom.clone(),
        game_a_sram_len,
    )
    .unwrap();
    assert_rejected(&mut wrong_fw, "wrong XBAND firmware");

    // 2. Wrong game ROM
    let (other_game, _) = synthetic_lorom_game(0x9000, 0x88, game_a_sram_len);
    let mut wrong_game = boot_synth_xband(
        XbandFirmwareProfile::UsaV101,
        &xband_a,
        true,
        LOROM,
        other_game,
        game_a_sram_len,
    )
    .unwrap();
    assert_rejected(&mut wrong_game, "wrong game ROM");

    // 3. Wrong game board/mapper
    assert_rejected(&mut sys_b, "wrong game board");

    // 4. Wrong offline modem policy
    let mut wrong_offline = boot_synth_xband(
        XbandFirmwareProfile::UsaV101,
        &xband_a,
        false,
        LOROM,
        game_a_rom.clone(),
        game_a_sram_len,
    )
    .unwrap();
    assert_rejected(&mut wrong_offline, "wrong offline modem policy");

    // Matching machine restores File savestate cleanly with exact dual-cart SRAM & slot state.
    let mut fresh_a = boot_synth_xband(
        XbandFirmwareProfile::UsaV101,
        &xband_a,
        true,
        LOROM,
        game_a_rom,
        game_a_sram_len,
    )
    .unwrap();
    let mut dir = Directory::new(entries);
    fresh_a
        .load_snes_file(saved, &mut scratch, &mut dir)
        .expect("matching dual-cart File restore succeeds");
    assert_eq!(
        fresh_a.snes_xband_scalars().unwrap().asic.slot(),
        SlotSelect::Game
    );
    assert_eq!(fresh_a.snes_xband_sram().unwrap()[0x0010], 0xab);
    assert_eq!(fresh_a.snes_xband_sram().unwrap()[0x0011], 0xef);
    assert_eq!(fresh_a.snes_sram()[0x0008], 0xcd);
    assert_eq!(fresh_a.snes_sram()[0x0009], 0x55);
}

#[test]
fn xband_dsp1_file_state_rejects_wrong_dsp_firmware_before_mutating() {
    let xband_a =
        snes_xband_synthetic_rom(XbandFirmwareProfile::UsaV101, &[0x78, 0xdb], 0x8000, 0x10);
    let (dsp_prog_1, dsp_data_1, dsp_pair_1) = synthetic_dsp1_firmware(0x1111);
    let (dsp_prog_2, dsp_data_2, dsp_pair_2) = synthetic_dsp1_firmware(0x2222);
    let dsp_spec = NecBoardSpec {
        chip: NecChip::Dsp1,
        bus_map: NecBusMap::HiRom,
        mapper: Mapper::HiRom,
        sram_bytes: 0x0800,
        pcb: Some("SHVC-1K1B-01"),
    };
    let xband_a_spec =
        snes_xband_digest_firmware(SYNTH_US_ROLE, XbandFirmwareProfile::UsaV101, &xband_a);
    let (dsp_game_rom, _) = synthetic_hirom_game(0x8000, 0x44, 0x0800);
    let dsp_sys_1 = System::snes_boot_with_xband_spec_and_nec_pair(
        Board::Ntsc3Chip213,
        &xband_a_spec,
        false,
        XbandFirmwareInput::Image {
            role_id: SYNTH_US_ROLE,
            bytes: &xband_a,
        },
        true,
        dsp_spec,
        dsp_game_rom.clone(),
        &dsp_pair_1,
        NecFirmwareInput::Split {
            program: Some(&dsp_prog_1),
            program_encoding: NecProgramEncoding::PackedLe,
            data: Some(&dsp_data_1),
            data_encoding: NecDataEncoding::PackedLe,
        },
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
    .unwrap();
    let mut dsp_scratch = dsp_sys_1.state_scratch();
    let (dsp_cap, dsp_entries) = dsp_sys_1.snes_file_requirements(&mut dsp_scratch).unwrap();
    let mut dsp_saved = vec![0u8; dsp_cap];
    let dsp_len = dsp_sys_1
        .save_snes_file(&mut dsp_saved, &mut dsp_scratch)
        .unwrap();

    let mut dsp_sys_2 = System::snes_boot_with_xband_spec_and_nec_pair(
        Board::Ntsc3Chip213,
        &xband_a_spec,
        false,
        XbandFirmwareInput::Image {
            role_id: SYNTH_US_ROLE,
            bytes: &xband_a,
        },
        true,
        dsp_spec,
        dsp_game_rom,
        &dsp_pair_2,
        NecFirmwareInput::Split {
            program: Some(&dsp_prog_2),
            program_encoding: NecProgramEncoding::PackedLe,
            data: Some(&dsp_data_2),
            data_encoding: NecDataEncoding::PackedLe,
        },
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
    .unwrap();
    dsp_sys_2.with_machine(|m| m.write(0xe0_0000, 0x77, 0, false));
    let mut dsp_dir = Directory::new(dsp_entries);
    assert!(
        dsp_sys_2
            .load_snes_file(&dsp_saved[..dsp_len], &mut dsp_scratch, &mut dsp_dir)
            .is_err()
    );
    assert_eq!(dsp_sys_2.snes_xband_sram().unwrap()[0], 0x77);
}

#[test]
fn xband_header_fingerprint_and_stock_firmware_admission_diagnostics() {
    let (lorom, _) = synthetic_lorom_game(0x8000, 0x00, 0);
    let (hirom, _) = synthetic_hirom_game(0x8000, 0x00, 0);
    let (lo_sum, lo_crc) = snes_xband_header_fingerprint(&lorom, false).unwrap();
    let (hi_sum, hi_crc) = snes_xband_header_fingerprint(&hirom, true).unwrap();
    assert_eq!(lo_sum, 0x55aa);
    assert_eq!(hi_sum, 0xedcc);
    assert_ne!(lo_crc, hi_crc);

    assert!(matches!(
        snes_xband_admit_stock_firmware(XbandFirmwareInput::Missing),
        Err(XbandFirmwareError::MissingFirmware {
            role_id: XBAND_US_V101_ROLE_ID,
            ..
        })
    ));
    assert!(matches!(
        snes_xband_admit_stock_firmware(XbandFirmwareInput::Image {
            role_id: "unknown-role",
            bytes: &[0; 16],
        }),
        Err(XbandFirmwareError::WrongRole { .. })
    ));
    assert!(matches!(
        snes_xband_admit_stock_firmware(XbandFirmwareInput::Image {
            role_id: XBAND_JP_ROLE_ID,
            bytes: &[0; 16],
        }),
        Err(XbandFirmwareError::LengthMismatch { .. })
    ));
    assert!(matches!(
        snes_xband_admit_stock_firmware(XbandFirmwareInput::StockBytes(&[0; 32])),
        Err(XbandFirmwareError::UnrecognizedStockFirmware { .. })
    ));
}

/// The XBAND program uses its SRAM, the ports and the expansion bit, then hands
/// the bus to the game, which goes on at the next address.
#[test]
fn play_fast_matches_the_reference_across_the_slot_transition() {
    let xband_code = [
        0x78,
        0xd8, // SEI / CLD
        0xa9,
        0x9b,
        0x8f,
        0x42,
        0x00,
        0xe0, // LDA #$9b / STA $e00042
        0xaf,
        0x42,
        0x00,
        0xe0,
        0x85,
        0x10, // LDA $e00042 / STA $10
        0xa9,
        0x01,
        0x8d,
        0x16,
        0x40, // LDA #1 / STA $4016
        0x9c,
        0x16,
        0x40, // STZ $4016
        0x9c,
        0x01,
        0x42, // STZ $4201
        0xad,
        0x17,
        0x40,
        0x85,
        0x11, // LDA $4017 / STA $11
        0xad,
        0x17,
        0x40,
        0x85,
        0x12, // LDA $4017 / STA $12
        0xa9,
        0xff,
        0x8d,
        0x01,
        0x42, // LDA #$ff / STA $4201
        0xa9,
        XBAND_TRANSITION_FORCE,
        0x8f,
        0x00,
        0xfe,
        0xfb, // STA $fbfe00
    ];
    let game_code = [
        0xad, 0x10, 0x90, 0x85, 0x13, // LDA $9010 / STA $13
        0xe6, 0x14, // INC $14
        0x80, 0xf7, // BRA -9
    ];
    let xband = snes_xband_synthetic_rom(XbandFirmwareProfile::UsaV101, &xband_code, 0x8000, 0x10);
    let (mut game, sram_len) = synthetic_lorom_game(0x9000, 0x62, 0x2000);
    game[xband_code.len()..][..game_code.len()].copy_from_slice(&game_code);
    let boot = || {
        boot_synth_xband(
            XbandFirmwareProfile::UsaV101,
            &xband,
            true,
            LOROM,
            game.clone(),
            sram_len,
        )
        .unwrap()
    };
    let mut sys = boot();
    run_to(&mut sys, 160_000);
    let wram = sys.snes_memory(Memory::Wram);
    assert_eq!((wram[0x10], wram[0x13]), (0x9b, 0x62));
    assert_ne!(wram[0x14], 0);

    for reset_at in [None, Some(25_001), Some(39_375)] {
        super::assert_play_matches_reference(boot, reset_at);
    }
}
