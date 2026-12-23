// SPDX-License-Identifier: MPL-2.0
//! Synthetic clean-room integration fixtures 1–7 for Super Game Boy / Super Game
//! Boy 2 (`crates/top-core/src/snes/chips/sgb.rs` `## Fixture list`).
//!
//! Zero retail ROM, BIOS, IPL, or firmware bytes are embedded anywhere in this
//! module: all SNES BIOSes, GB boot stubs, GB cartridges, and SPC700 payloads
//! are project-authored synthetic test programs.

use crate::snes::WithMachine;
use alloc::{boxed::Box, vec, vec::Vec};
use core::num::NonZeroU64;

use top_cart::snes::{
    Mapper, SGB1_BIOS_BYTES, SGB1_BIOS_V10, SGB1_BIOS_V11, SGB1_BIOS_V12, SGB1_V10_ROLE_ID,
    SGB1_V11_ROLE_ID, SGB1_V12_ROLE_ID, SGB2_BIOS_BYTES, SGB2_BIOS_V10, SGB2_V10_ROLE_ID,
    STOCK_SGB_BIOSES, SgbBiosError, SgbBiosInput, SgbModel, stock_sgb_bios_spec,
};
use top_gb_apu::PsgStems;
use top_state::{Scratch, StateError, file::Directory};
use top_time::Time;

use crate::{
    Play, RunOutcome, System,
    gb::{BootSource, sgb::SgbClock},
    snes::{
        Board, BootError, BootMode, DebugObserver, DebugRequest, IplRequest, Memory, SgbAudioMixer,
        SgbBootError, SgbComposition, Snes, SnesDebugExt, SnesExt, SnesLogicalTarget, SnesRunExt,
        SnesSample, SnesStateExt, StopOutcome, audio::AudioClock, board::PowerOnPolicy,
        snes_sgb_audio_level, snes_sgb_digest_bios, snes_sgb_synthetic_bios,
    },
};

const INSTANCE: NonZeroU64 = NonZeroU64::new(0x9530_0001).unwrap();
const SYNTH_SGB1_ROLE: &str = "snes-sgb1-synth-test";
const SYNTH_SGB2_ROLE: &str = "snes-sgb2-synth-test";

const EMPTY_REQ: DebugRequest<'static> = DebugRequest {
    edges: &[],
    pcs: &[],
    step: false,
    apu_pcs: &[],
    apu_step: false,
    nec_pcs: &[],
    nec_step: false,
    cx4_pcs: &[],
    cx4_step: false,
    st018_pcs: &[],
    st018_step: false,
    resume: None,
};

/// Minimal 256-byte synthetic SM83 boot stub: initializes SP to `$FFFE`, jumps
/// to `$00FC`, writes `1` to `$FF50` (unmapping the boot overlay), and falls
/// through directly to `$0100`.
fn gb_boot_stub() -> Box<[u8]> {
    let mut bytes = vec![0u8; 0x100];
    bytes[..6].copy_from_slice(&[0x31, 0xfe, 0xff, 0xc3, 0xfc, 0x00]); // LD SP,$FFFE; JP $00FC
    bytes[0xfc..].copy_from_slice(&[0x3e, 0x01, 0xe0, 0x50]); // LD A,$01; LDH ($50),A
    bytes.into_boxed_slice()
}

/// Minimal synthetic 32 KiB Game Boy ROM entering `program` at `$0150`.
fn gb_cart(program: &[u8], battery_ram: bool) -> Box<[u8]> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    rom[0x146] = 0x03; // SGB flag
    rom[0x14b] = 0x33; // New licensee code
    if battery_ram {
        rom[0x147] = 0x09; // ROM + RAM + BATTERY
        rom[0x149] = 0x02; // 8 KiB RAM
    }
    rom[0x150..0x150 + program.len()].copy_from_slice(program);
    rom.into_boxed_slice()
}

fn gb_ldh(prog: &mut Vec<u8>, port: u8, val: u8) {
    prog.extend([0x3e, val, 0xe0, port]); // LD A,val; LDH (port),A
}

/// Emit one 16-byte SGB JOYP packet with `>= 5` M-cycle pulses and `>= 15` M-cycle idle spaces.
fn gb_emit_packet(prog: &mut Vec<u8>, bytes: &[u8; 16], stop_pulse: u8) {
    gb_ldh(prog, 0x00, 0x00); // reset pulse
    prog.extend([0x00; 5]);
    for &byte in bytes {
        for bit in 0..8 {
            gb_ldh(prog, 0x00, 0x30); // idle separator
            prog.extend([0x00; 15]);
            let pulse = if byte & (1 << bit) == 0 { 0x20 } else { 0x10 };
            gb_ldh(prog, 0x00, pulse);
            prog.extend([0x00; 5]);
        }
    }
    gb_ldh(prog, 0x00, 0x30);
    prog.extend([0x00; 15]);
    gb_ldh(prog, 0x00, stop_pulse);
    prog.extend([0x00; 5]);
    gb_ldh(prog, 0x00, 0x30);
}

/// Minimal 65C816 assembler targeting bank `$00` origin `$8000` (emulation mode, 8-bit A/X/Y).
struct Asm65816 {
    code: Vec<u8>,
}

impl Asm65816 {
    fn new() -> Self {
        Self { code: Vec::new() }
    }

    fn pc(&self) -> u16 {
        0x8000u16.wrapping_add(u16::try_from(self.code.len()).unwrap())
    }

    fn lda_imm(&mut self, v: u8) {
        self.code.extend([0xa9, v]);
    }
    fn ldx_imm(&mut self, v: u8) {
        self.code.extend([0xa2, v]);
    }
    fn ldy_imm(&mut self, v: u8) {
        self.code.extend([0xa0, v]);
    }
    fn lda_abs(&mut self, addr: u16) {
        let [lo, hi] = addr.to_le_bytes();
        self.code.extend([0xad, lo, hi]);
    }
    fn lda_abs_x(&mut self, addr: u16) {
        let [lo, hi] = addr.to_le_bytes();
        self.code.extend([0xbd, lo, hi]);
    }
    fn lda_long(&mut self, addr: u32) {
        let [lo, hi, bank, _] = addr.to_le_bytes();
        self.code.extend([0xaf, lo, hi, bank]);
    }
    fn sta_abs(&mut self, addr: u16) {
        let [lo, hi] = addr.to_le_bytes();
        self.code.extend([0x8d, lo, hi]);
    }
    fn sta_abs_x(&mut self, addr: u16) {
        let [lo, hi] = addr.to_le_bytes();
        self.code.extend([0x9d, lo, hi]);
    }
    fn sta_long(&mut self, addr: u32) {
        let [lo, hi, bank, _] = addr.to_le_bytes();
        self.code.extend([0x8f, lo, hi, bank]);
    }
    fn sta_long_x(&mut self, addr: u32) {
        let [lo, hi, bank, _] = addr.to_le_bytes();
        self.code.extend([0x9f, lo, hi, bank]);
    }
    fn stz_abs(&mut self, addr: u16) {
        let [lo, hi] = addr.to_le_bytes();
        self.code.extend([0x9c, lo, hi]);
    }
    fn cmp_imm(&mut self, v: u8) {
        self.code.extend([0xc9, v]);
    }
    fn cmp_abs(&mut self, addr: u16) {
        let [lo, hi] = addr.to_le_bytes();
        self.code.extend([0xcd, lo, hi]);
    }
    fn cpx_imm(&mut self, v: u8) {
        self.code.extend([0xe0, v]);
    }
    fn and_imm(&mut self, v: u8) {
        self.code.extend([0x29, v]);
    }
    fn inx(&mut self) {
        self.code.push(0xe8);
    }
    fn dey(&mut self) {
        self.code.push(0x88);
    }
    fn inc_abs(&mut self, addr: u16) {
        let [lo, hi] = addr.to_le_bytes();
        self.code.extend([0xee, lo, hi]);
    }
    fn beq_back(&mut self, target_pc: u16) {
        let next = self.pc().wrapping_add(2);
        let rel = i8::try_from(i32::from(target_pc) - i32::from(next)).unwrap();
        self.code.extend([0xf0, rel.to_le_bytes()[0]]);
    }
    fn bne_back(&mut self, target_pc: u16) {
        let next = self.pc().wrapping_add(2);
        let rel = i8::try_from(i32::from(target_pc) - i32::from(next)).unwrap();
        self.code.extend([0xd0, rel.to_le_bytes()[0]]);
    }
    fn stp(&mut self) {
        self.code.push(0xdb);
    }

    /// Emit `LDA #v; STA addr`.
    fn store8(&mut self, addr: u16, v: u8) {
        self.lda_imm(v);
        self.sta_abs(addr);
    }

    /// Poll `$6002` until bit 0 is 1.
    fn wait_packet_ready(&mut self) {
        let loop_pc = self.pc();
        self.lda_abs(0x6002);
        self.and_imm(0x01);
        self.beq_back(loop_pc);
    }

    /// Read a 16-byte packet from `$7000..$700F` into WRAM `dst` (reading byte 0 last to ack).
    fn read_packet_to(&mut self, dst: u16) {
        self.ldx_imm(1);
        let loop_pc = self.pc();
        self.lda_abs_x(0x7000);
        self.sta_abs_x(dst);
        self.inx();
        self.cpx_imm(16);
        self.bne_back(loop_pc);
        self.lda_abs(0x7000);
        self.sta_abs(dst);
    }

    /// Wait until `$6000` equals `expected`.
    fn wait_lcd_status(&mut self, expected: u8) {
        let loop_pc = self.pc();
        self.lda_abs(0x6000);
        self.cmp_imm(expected);
        self.bne_back(loop_pc);
    }

    /// Poll S-APU port `0x2100 | port` until it equals `value`.
    fn wait_apu_port(&mut self, port: u8, value: u8) {
        self.lda_imm(value);
        let cmp_pc = self.pc();
        self.cmp_abs(0x2100 | u16::from(port));
        self.bne_back(cmp_pc);
    }

    /// Open-IPL / Sony IPL block header transfer.
    fn apu_header(&mut self, dest: u16, mode: u8, cmd: u8) {
        let [lo, hi] = dest.to_le_bytes();
        self.store8(0x2142, lo);
        self.store8(0x2143, hi);
        self.store8(0x2141, mode);
        self.store8(0x2140, cmd);
        self.wait_apu_port(0x40, cmd);
    }

    /// Open-IPL / Sony IPL block payload upload.
    fn apu_upload(&mut self, bytes: &[u8]) -> u8 {
        for (i, &b) in (0u8..=255).cycle().zip(bytes) {
            self.store8(0x2141, b);
            self.store8(0x2140, i);
            self.wait_apu_port(0x40, i);
        }
        u8::try_from(bytes.len() % 256)
            .unwrap()
            .wrapping_add(1)
            .max(1)
    }

    fn finish(self) -> Vec<u8> {
        self.code
    }
}

fn boot_synth(
    board: Board,
    model: SgbModel,
    snes_program: &[u8],
    gb_program: &[u8],
    battery_ram: bool,
    gb_save_ram: Option<&[u8]>,
) -> System<Snes> {
    let bios = snes_sgb_synthetic_bios(model, snes_program, 0x8000);
    let role_id = if model.is_sgb2() {
        SYNTH_SGB2_ROLE
    } else {
        SYNTH_SGB1_ROLE
    };
    let spec = snes_sgb_digest_bios(role_id, model, &bios);
    System::snes_boot_with_sgb_spec(
        board,
        &spec,
        false,
        SgbComposition {
            bios: SgbBiosInput::Image {
                role_id,
                bytes: &bios,
            },
            gb_boot: BootSource::TestStub(gb_boot_stub()),
            gb_rom: gb_cart(gb_program, battery_ram),
            gb_save_ram,
        },
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
    .unwrap()
}

fn run_to(sys: &mut System<Snes>, target: Time) {
    assert_eq!(
        sys.run_snes(target, EMPTY_REQ, &mut ()),
        StopOutcome::Reached(target)
    );
}

#[derive(Default)]
struct PcmCollector(Vec<SnesSample>);

impl DebugObserver for PcmCollector {
    fn pcm(&mut self, sample: SnesSample) {
        self.0.push(sample);
    }
}

fn save_positional(sys: &System<Snes>) -> Vec<u8> {
    let mut buf = vec![0u8; sys.snes_positional_len()];
    let mut scratch = Scratch::new(super::Scalars::default());
    sys.save_snes_positional(&mut buf, &mut scratch).unwrap();
    buf
}

fn load_positional(sys: &mut System<Snes>, bytes: &[u8]) -> Result<(), StateError> {
    let mut scratch = Scratch::new(super::Scalars::default());
    sys.load_snes_positional(bytes, &mut scratch)
}

fn save_file(sys: &System<Snes>) -> Vec<u8> {
    let mut scratch = Scratch::new(super::Scalars::default());
    let (size, _) = sys.snes_file_requirements(&mut scratch).unwrap();
    let mut buf = vec![0u8; size];
    let written = sys.save_snes_file(&mut buf, &mut scratch).unwrap();
    buf.truncate(written);
    buf
}

// ============================================================================
// Fixture 1: ROM mirrors, ICD2 open-bus hole, mirrored control write, admission
// ============================================================================

#[test]
#[allow(clippy::too_many_lines)]
fn fixture1_rom_mirrors_icd2_open_bus_and_admission() {
    // 1a. Mapper identity & decode contract (0x80 SGB1, 0x81 SGB2).
    assert_eq!(Mapper::Sgb { sgb2: false }.identity(), 0x80);
    assert_eq!(Mapper::Sgb { sgb2: true }.identity(), 0x81);
    assert_eq!(
        Mapper::from_sgb_identity(0x80),
        Some(Mapper::Sgb { sgb2: false })
    );
    assert_eq!(
        Mapper::from_sgb_identity(0x81),
        Some(Mapper::Sgb { sgb2: true })
    );
    assert_eq!(Mapper::from_sgb_identity(0x7f), None);
    assert_eq!(Mapper::from_sgb_identity(0x82), None);

    // 1b. SGB1 (256 KiB) mirror probe + WRAM + $BF:67F3 control mirror + $00:6800 open bus.
    let mut snes1 = Asm65816::new();
    snes1.lda_long(0x07_8000);
    snes1.sta_abs(0x0100); // expect 7
    snes1.lda_long(0x08_8000);
    snes1.sta_abs(0x0101); // expect 0xAF (wraps at 256 KiB to bank 0 offset 0: LDA long)
    snes1.lda_long(0xff_0000);
    snes1.sta_abs(0x0102); // expect 7 (lower mirror of bank 7)
    snes1.lda_long(0x80_fffc);
    snes1.sta_abs(0x0103); // vector lo = 0x00
    snes1.lda_long(0x80_fffd);
    snes1.sta_abs(0x0104); // vector hi = 0x80
    snes1.lda_imm(0x5a);
    snes1.sta_long(0x7e_6000); // console WRAM at $7E:6000
    snes1.lda_long(0x7e_6000);
    snes1.sta_abs(0x0105); // expect 0x5A
    snes1.lda_abs(0x600f);
    snes1.sta_abs(0x0106); // ICD2 revision = 0x21
    snes1.lda_abs(0x6008);
    snes1.sta_abs(0x0107); // unassigned ICD2 read = 0x00 (not MDR 0x60)
    snes1.lda_abs(0x6800);
    snes1.sta_abs(0x0108); // $00:6800 open bus hole preserves primed MDR 0x68
    snes1.lda_imm(0x81);
    snes1.sta_long(0xbf_67f3); // mirrored $6003 write releases GB!
    snes1.stp();

    let mut sys1 = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &snes1.finish(),
        &[0x3e, 0x77, 0xea, 0x00, 0xc0, 0x76], // LD A,$77; LD ($C000),A; HALT
        false,
        None,
    );
    run_to(&mut sys1, Time::snes_master(50_000));
    let wram1 = sys1.snes_memory(Memory::Wram);
    assert_eq!(wram1[0x0100], 7);
    assert_eq!(wram1[0x0101], 0xaf);
    assert_eq!(wram1[0x0102], 7);
    assert_eq!(wram1[0x0103], 0x00);
    assert_eq!(wram1[0x0104], 0x80);
    assert_eq!(wram1[0x0105], 0x5a);
    assert_eq!(wram1[0x6000], 0x5a);
    assert_eq!(wram1[0x0106], 0x21);
    assert_eq!(wram1[0x0107], 0x00);
    assert_eq!(wram1[0x0108], 0x68);
    assert_eq!(sys1.snes_sgb_wram().unwrap()[0], 0x77);
    assert_eq!(sys1.snes_sgb_peek_bus(0xc000), Some(0x77));
    assert_eq!(
        sys1.snes_logical_target(0x00_6000),
        Some(SnesLogicalTarget::DevicePort)
    );
    assert_eq!(
        sys1.snes_logical_target(0x00_6800),
        Some(SnesLogicalTarget::Unmapped)
    );
    assert_eq!(
        sys1.snes_logical_target(0xbf_67f3),
        Some(SnesLogicalTarget::DevicePort)
    );

    // 1c. SGB2 (512 KiB) mirrors: $0F:8000 -> 15, $10:8000 -> 0xAF (wraps to bank 0 offset 0: LDA long), $FF:0000 -> 15.
    let mut snes2 = Asm65816::new();
    snes2.lda_long(0x0f_8000);
    snes2.sta_abs(0x0100);
    snes2.lda_long(0x10_8000);
    snes2.sta_abs(0x0101);
    snes2.lda_long(0xff_0000);
    snes2.sta_abs(0x0102);
    snes2.stp();
    let mut sys2 = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb2,
        &snes2.finish(),
        &[0x76],
        false,
        None,
    );
    run_to(&mut sys2, Time::snes_master(5_000));
    let wram2 = sys2.snes_memory(Memory::Wram);
    assert_eq!(wram2[0x0100], 15);
    assert_eq!(wram2[0x0101], 0xaf);
    assert_eq!(wram2[0x0102], 15);

    // 1d. Admission rejections: missing, wrong role, wrong digest with valid size, bare mapper, test stub on stock.
    let bare_rom = vec![0u8; SGB1_BIOS_BYTES].into_boxed_slice();
    assert_eq!(
        System::snes_boot(
            Board::Ntsc3Chip213,
            Mapper::Sgb { sgb2: false },
            bare_rom,
            0,
            PowerOnPolicy::Zeroed,
            INSTANCE,
        )
        .err(),
        Some(BootError::Sgb(SgbBootError::CompositionRequired))
    );
    assert!(matches!(
        System::snes_boot_with_sgb(
            Board::Ntsc3Chip213,
            SgbComposition {
                bios: SgbBiosInput::Missing,
                gb_boot: BootSource::TestStub(gb_boot_stub()),
                gb_rom: gb_cart(&[0x76], false),
                gb_save_ram: None,
            },
            PowerOnPolicy::Zeroed,
            INSTANCE,
            IplRequest::OpenIpl,
            BootMode::Play,
        ),
        Err(BootError::Sgb(SgbBootError::Bios(
            SgbBiosError::MissingFirmware { .. }
        )))
    ));
    let dummy_bios = snes_sgb_synthetic_bios(SgbModel::Sgb1, &[0xdb], 0x8000);
    let spec = snes_sgb_digest_bios(SYNTH_SGB1_ROLE, SgbModel::Sgb1, &dummy_bios);
    assert!(matches!(
        System::snes_boot_with_sgb_spec(
            Board::Ntsc3Chip213,
            &spec,
            false,
            SgbComposition {
                bios: SgbBiosInput::Image {
                    role_id: SYNTH_SGB2_ROLE,
                    bytes: &dummy_bios,
                },
                gb_boot: BootSource::TestStub(gb_boot_stub()),
                gb_rom: gb_cart(&[0x76], false),
                gb_save_ram: None,
            },
            PowerOnPolicy::Zeroed,
            INSTANCE,
            IplRequest::OpenIpl,
            BootMode::Play,
        ),
        Err(BootError::Sgb(SgbBootError::Bios(
            SgbBiosError::WrongRole { .. }
        )))
    ));
    let mut bad_digest_bios = dummy_bios.to_vec();
    bad_digest_bios[0x100] ^= 0xff;
    assert!(matches!(
        System::snes_boot_with_sgb_spec(
            Board::Ntsc3Chip213,
            &spec,
            false,
            SgbComposition {
                bios: SgbBiosInput::Image {
                    role_id: SYNTH_SGB1_ROLE,
                    bytes: &bad_digest_bios,
                },
                gb_boot: BootSource::TestStub(gb_boot_stub()),
                gb_rom: gb_cart(&[0x76], false),
                gb_save_ram: None,
            },
            PowerOnPolicy::Zeroed,
            INSTANCE,
            IplRequest::OpenIpl,
            BootMode::Play,
        ),
        Err(BootError::Sgb(SgbBootError::Bios(
            SgbBiosError::DigestMismatch { .. }
        )))
    ));

    // 1e. Changing GB boot stub, GB game, SNES BIOS, or SNES board changes identity.
    let base_id = sys1.snes_state_identity();
    let alt_board = boot_synth(
        Board::Pal3Chip213,
        SgbModel::Sgb1,
        &[0xdb],
        &[0x76],
        false,
        None,
    );
    let alt_game = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &[0xdb],
        &[0x00, 0x76],
        false,
        None,
    );
    let mut alt_stub = gb_boot_stub();
    alt_stub[0x80] = 0x42;
    let alt_boot = System::snes_boot_with_sgb_spec(
        Board::Ntsc3Chip213,
        &spec,
        false,
        SgbComposition {
            bios: SgbBiosInput::Image {
                role_id: SYNTH_SGB1_ROLE,
                bytes: &dummy_bios,
            },
            gb_boot: BootSource::TestStub(alt_stub),
            gb_rom: gb_cart(&[0x76], false),
            gb_save_ram: None,
        },
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
    .unwrap();
    let base_zero = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &[0xdb],
        &[0x76],
        false,
        None,
    );
    assert_ne!(base_id.0, base_zero.snes_state_identity().0);
    assert_ne!(
        base_zero.snes_state_identity().0,
        alt_board.snes_state_identity().0
    );
    assert_ne!(
        base_zero.snes_state_identity().0,
        alt_game.snes_state_identity().0
    );
    assert_ne!(
        base_zero.snes_state_identity().0,
        alt_boot.snes_state_identity().0
    );
}

// ============================================================================
// Fixture 2: Packets, mirrored ack, pads/MLT_REQ cycling, straddling ATTR_BLK
// ============================================================================

#[test]
#[allow(clippy::too_many_lines)]
fn fixture2_packets_pads_and_multipacket_witness() {
    let mlt_packet: [u8; 16] = [
        0x89, 0x01, 0xa5, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00,
    ];
    // Two-packet ATTR_BLK ($22 = (4 << 3) | 2), 3 records (1 + 18 = 19 bytes; record 3 straddles).
    let attr_p1: [u8; 16] = [
        0x22, 0x03, // header + 3 datasets
        0x07, 0x1b, 0x01, 0x01, 0x05, 0x05, // record 1
        0x03, 0x24, 0x06, 0x02, 0x0a, 0x08, // record 2
        0x05, 0x39, // record 3 bytes 0..2 (straddles into packet 2!)
    ];
    let attr_p2: [u8; 16] = [
        0x02, 0x0a, 0x0c, 0x0f, // record 3 bytes 2..6
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];

    // GB program:
    // 1. Bad stop pulse ($10) -> ready must remain low.
    // 2. Valid MLT_REQ packet with $A5 marker -> SNES acks via $80:77F0 and switches to 2P.
    // 3. Poll pads & IDs after SNES sets $6003=$91, $6004=$FE, $6005=$DF; log into GB WRAM $C000+.
    // 4. Emit two-packet ATTR_BLK.
    let mut gb = Vec::new();
    gb_emit_packet(&mut gb, &mlt_packet, 0x10); // bad stop
    gb_emit_packet(&mut gb, &mlt_packet, 0x20); // valid stop
    // Busy-wait briefly (~100 M-cycles) so SNES switches to 2P and sets pads $FE/$DF.
    gb.extend([0x06, 0x40, 0x05, 0x20, 0xfd]); // LD B,$40; DEC B; JR NZ,-3
    // Sample JOYP sequence: $30 (ID 0 -> $F), $20 (pad 1 dir -> $E), $10 (pad 1 btns, drop P15),
    // $30 (rise P15 -> ID 1 -> $E), $10 (pad 2 action -> $D, drop P15), $30 (rise P15 -> wrap ID 0 -> $F).
    for (i, sel) in [0x30u8, 0x20, 0x10, 0x30, 0x10, 0x30]
        .into_iter()
        .enumerate()
    {
        gb_ldh(&mut gb, 0x00, sel);
        gb.extend([0xf0, 0x00, 0xea, u8::try_from(i).unwrap(), 0xc0]); // LDH A,($00); LD ($C000+i),A
    }
    gb_emit_packet(&mut gb, &attr_p1, 0x20);
    // Small gap so SNES witness observes packet 1 before packet 2 arrives.
    gb.extend([0x06, 0x30, 0x05, 0x20, 0xfd]);
    gb_emit_packet(&mut gb, &attr_p2, 0x20);
    gb.push(0x76); // HALT

    // SNES witness program:
    let mut snes = Asm65816::new();
    snes.store8(0x6003, 0x81); // release GB at ÷5
    // Wait for valid MLT_REQ packet.
    snes.wait_packet_ready();
    // Two $6002 reads must both return 1.
    snes.lda_abs(0x6002);
    snes.sta_abs(0x0100);
    snes.lda_abs(0x6002);
    snes.sta_abs(0x0101);
    // Read byte 1 ($7001): ready must stay 1.
    snes.lda_abs(0x7001);
    snes.sta_abs(0x0102);
    snes.lda_abs(0x6002);
    snes.sta_abs(0x0103);
    // Read byte 2 ($7002 = $A5 marker).
    snes.lda_abs(0x7002);
    snes.sta_abs(0x0104);
    // Real read of $80:77F0 (mirror of $7000) returns $89 and clears ready.
    snes.lda_long(0x80_77f0);
    snes.sta_abs(0x0105);
    snes.lda_abs(0x6002);
    snes.sta_abs(0x0106);
    // Apply 2-player mode ($91) and pad latches $FE / $DF.
    snes.store8(0x6004, 0xfe);
    snes.store8(0x6005, 0xdf);
    snes.store8(0x6003, 0x91);

    // Wait for ATTR_BLK packet 1 -> stage bytes 1..16 at WRAM $0200..$020E, do NOT mark complete.
    snes.stz_abs(0x0107); // premature-exec sentinel (0 until packet 2)
    snes.wait_packet_ready();
    snes.read_packet_to(0x01f0);
    snes.ldx_imm(0);
    let copy1 = snes.pc();
    snes.lda_abs_x(0x01f1);
    snes.sta_abs_x(0x0200);
    snes.inx();
    snes.cpx_imm(15);
    snes.bne_back(copy1);

    // Wait for ATTR_BLK packet 2 -> append 16 bytes at WRAM $020F..$021E, then mark complete.
    snes.wait_packet_ready();
    snes.read_packet_to(0x020f);
    snes.inc_abs(0x0107);
    snes.stp();

    // Deterministically verify side-effect-free peek($00:7000) retains $6002 == 1.
    let mut snes_peek_only = Asm65816::new();
    snes_peek_only.store8(0x6003, 0x81);
    snes_peek_only.stp();
    let mut gb_one_pkt = Vec::new();
    gb_emit_packet(&mut gb_one_pkt, &mlt_packet, 0x10); // bad stop -> ready stays 0
    gb_emit_packet(&mut gb_one_pkt, &mlt_packet, 0x20); // valid stop -> ready becomes 1
    gb_one_pkt.push(0x76);
    let mut sys_peek = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &snes_peek_only.finish(),
        &gb_one_pkt,
        false,
        None,
    );
    // After bad stop (~75k master cycles) ready is still 0.
    run_to(&mut sys_peek, Time::snes_master(85_000));
    assert_eq!(sys_peek.snes_peek(0x00_6002), Some(0));
    // After valid retry ready becomes 1; peeking byte 0 returns $89 without clearing ready.
    run_to(&mut sys_peek, Time::snes_master(220_000));
    assert_eq!(sys_peek.snes_peek(0x00_6002), Some(1));
    assert_eq!(sys_peek.snes_peek(0x00_7000), Some(0x89));
    assert_eq!(sys_peek.snes_peek(0x00_7002), Some(0xa5));
    assert_eq!(sys_peek.snes_peek(0x00_6002), Some(1));

    let mut sys = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &snes.finish(),
        &gb,
        false,
        None,
    );
    run_to(&mut sys, Time::snes_master(500_000));

    let wram = sys.snes_memory(Memory::Wram);
    assert_eq!(wram[0x0100], 1);
    assert_eq!(wram[0x0101], 1);
    assert_eq!(wram[0x0102], 0x01);
    assert_eq!(wram[0x0103], 1);
    assert_eq!(wram[0x0104], 0xa5);
    assert_eq!(wram[0x0105], 0x89);
    assert_eq!(wram[0x0106], 0);
    assert_eq!(wram[0x0107], 1);

    // Verify 2P JOYP sense and ID order ($F, $E, $F) recorded by SM83.
    let gb_wram = sys.snes_sgb_wram().unwrap();
    assert_eq!(gb_wram[0] & 0x0f, 0x0f); // ID 0
    assert_eq!(gb_wram[1] & 0x0f, 0x0e); // pad 1 Right pressed ($FE)
    assert_eq!(gb_wram[2] & 0x0f, 0x0f); // pad 1 buttons (drops P15)
    assert_eq!(gb_wram[3] & 0x0f, 0x0e); // ID 1 (after P15 rising edge)
    assert_eq!(gb_wram[4] & 0x0f, 0x0d); // pad 2 B pressed ($DF -> high nibble $D)
    assert_eq!(gb_wram[5] & 0x0f, 0x0f); // wrapped back to ID 0

    // Verify assembled 15 + 16 = 31 ATTR_BLK bytes including straddling record 3.
    assert_eq!(&wram[0x0200..0x020f], &attr_p1[1..16]);
    assert_eq!(&wram[0x020f..0x021f], &attr_p2[0..16]);

    // 2b. Verify 4-pad cycling to $C and 1-pad clamp.
    let mut gb_mlt = Vec::new();
    gb_ldh(&mut gb_mlt, 0x00, 0x30);
    // Wait (~2,560 master cycles) for SNES to set 4P mode ($B1).
    gb_mlt.extend([0x06, 0x20, 0x05, 0x20, 0xfd]);
    for i in 0u8..5 {
        gb_ldh(&mut gb_mlt, 0x00, 0x30);
        gb_mlt.extend([0xf0, 0x00, 0xea, i, 0xc0]);
        gb_ldh(&mut gb_mlt, 0x00, 0x10); // drop P15 so next $30 rises P15
    }
    // Wait (~245,760 master cycles) so SNES finishes its ~33k delay and clamps to 1P ($81).
    gb_mlt.extend([0x01, 0x00, 0x08, 0x0b, 0x78, 0xb1, 0x20, 0xfb]); // LD BC,$0800; loop: DEC BC; LD A,B; OR C; JR NZ,-5
    for i in 5u8..7 {
        gb_ldh(&mut gb_mlt, 0x00, 0x30);
        gb_mlt.extend([0xf0, 0x00, 0xea, i, 0xc0]);
        gb_ldh(&mut gb_mlt, 0x00, 0x10);
    }
    gb_mlt.push(0x76);

    let mut snes_mlt = Asm65816::new();
    snes_mlt.store8(0x6003, 0x81); // 1P mode + run so GB sets JOYP=$30 before 4P
    snes_mlt.ldx_imm(0xe0);
    let d0 = snes_mlt.pc();
    snes_mlt.inx();
    snes_mlt.bne_back(d0);
    snes_mlt.store8(0x6003, 0xb1); // 4P mode + run
    // Delay (~33k master cycles) before switching to 1P mode.
    snes_mlt.ldy_imm(0x04);
    let d1 = snes_mlt.pc();
    snes_mlt.ldx_imm(0x00);
    let d2 = snes_mlt.pc();
    snes_mlt.inx();
    snes_mlt.bne_back(d2);
    snes_mlt.dey();
    snes_mlt.bne_back(d1);
    snes_mlt.store8(0x6003, 0x81); // 1P clamp
    snes_mlt.stp();

    let mut sys_mlt = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &snes_mlt.finish(),
        &gb_mlt,
        false,
        None,
    );
    run_to(&mut sys_mlt, Time::snes_master(500_000));
    let ids: Vec<u8> = sys_mlt.snes_sgb_wram().unwrap()[0..7]
        .iter()
        .map(|b| b & 0x0f)
        .collect();
    assert_eq!(ids, [0x0f, 0x0e, 0x0d, 0x0c, 0x0f, 0x0f, 0x0f]);
}

// ============================================================================
// Fixture 3: LCD row planar encoding, 513-byte wrap, fixed-source DMA, 4 KiB bulk
// ============================================================================

#[test]
#[allow(clippy::too_many_lines)]
fn fixture3_lcd_row_buffer_dma_and_bulk_transfer() {
    // 3a. Shades 0,1,2,3,0,1,2,3 in first 8 pixels of line 0 -> $55, $33; 513-byte read + DMA.
    let mut gb = Vec::new();
    // Write tile 0 row 0 = $55, $33; clear rest of tile 0 and tilemap to 0.
    gb.extend([0x21, 0x00, 0x80]); // LD HL,$8000
    gb.extend([0x3e, 0x55, 0x22, 0x3e, 0x33, 0x22]); // LD A,$55; LD (HL+),A; LD A,$33; LD (HL+),A
    gb_ldh(&mut gb, 0x47, 0xe4); // BGP = identity
    gb_ldh(&mut gb, 0x42, 0x00); // SCY = 0
    gb_ldh(&mut gb, 0x43, 0x00); // SCX = 0
    gb_ldh(&mut gb, 0x40, 0x91); // LCDC on, BG tile data $8000, map $9800
    gb.push(0x76);

    let mut snes = Asm65816::new();
    snes.store8(0x6003, 0x81);
    // Skip suppressed startup frame 1 (ends at $6000 == $92) and frame 2 (ends at $6000 == $90)
    // so frame 3 begins at VSync with write_bank == 0 and real non-blanked pixels in bank 0.
    snes.wait_lcd_status(0x92);
    snes.wait_lcd_status(0x90);
    snes.wait_lcd_status(0x00);
    // Wait until frame 3 HSync for line 8: $6000 == $09 (row 8, write bank 1).
    snes.wait_lcd_status(0x09);
    snes.lda_abs(0x6000);
    snes.sta_abs(0x0100); // expect $09
    // Reselect bank 0 and use fixed-source DMA from $00:7800 to WRAM $01000 (320 bytes).
    snes.store8(0x6001, 0x00);
    snes.store8(0x2181, 0x00);
    snes.store8(0x2182, 0x10);
    snes.store8(0x2183, 0x00);
    snes.store8(0x4300, 0x08); // A->B fixed-source 1-byte
    snes.store8(0x4301, 0x80); // $2180 WMDATA
    snes.store8(0x4302, 0x00);
    snes.store8(0x4303, 0x78); // $7800
    snes.store8(0x4304, 0x00);
    snes.store8(0x4305, 0x40); // 320 lo
    snes.store8(0x4306, 0x01); // 320 hi
    snes.store8(0x420b, 0x01); // trigger DMA0

    // Now reselect bank 0 and read 513 bytes via $7800 and aliases into WRAM $02000..$02201.
    snes.store8(0x6001, 0x00);
    snes.store8(0x2181, 0x00);
    snes.store8(0x2182, 0x20);
    snes.store8(0x2183, 0x00);
    // Read 256 bytes via $7800 and $80:7805 alternating, then 256 via $00:7FF0, then 1 via $780F.
    snes.ldx_imm(0);
    let r1 = snes.pc();
    snes.lda_abs(0x7800);
    snes.sta_abs(0x2180);
    snes.lda_long(0x80_7805);
    snes.sta_abs(0x2180);
    snes.inx();
    snes.cpx_imm(128);
    snes.bne_back(r1);
    snes.ldx_imm(0);
    let r2 = snes.pc();
    snes.lda_abs(0x7ff0);
    snes.sta_abs(0x2180);
    snes.inx();
    snes.bne_back(r2);
    // Byte 512 (wraps modulo 512 back to offset 0 -> $55!).
    snes.lda_abs(0x780f);
    snes.sta_abs(0x2180);
    // Also wait for line 16 boundary ($6000 == $12).
    snes.wait_lcd_status(0x12);
    snes.lda_abs(0x6000);
    snes.sta_abs(0x0101);
    snes.stp();

    let snes_code = snes.finish();
    let mut sys = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &snes_code,
        &gb,
        false,
        None,
    );
    // Step to completion.
    run_to(&mut sys, Time::snes_master(2_500_000));
    let wram = sys.snes_memory(Memory::Wram);
    assert_eq!(wram[0x0100], 0x09);
    assert_eq!(wram[0x0101], 0x12);
    // DMA strip at WRAM $1000..$1140.
    assert_eq!(wram[0x1000], 0x55);
    assert_eq!(wram[0x1001], 0x33);
    // 513-byte read at WRAM $2000..$2201.
    assert_eq!(&wram[0x2000..0x2140], &wram[0x1000..0x1140]);
    assert!(wram[0x2140..0x2200].iter().all(|&b| b == 0xff));
    assert_eq!(wram[0x2200], 0x55);
    // Verify peek on $7800 does not advance cursor.
    let before_cursor = sys.snes_sgb_scalars().unwrap().read_cursor;
    let _ = sys.snes_peek(0x00_7800);
    assert_eq!(sys.snes_sgb_scalars().unwrap().read_cursor, before_cursor);

    // 3b. 4 KiB bulk transfer of tiles 0..255 with payload (i ^ (i >> 8)) & 0xFF.
    let expected_bulk: Vec<u8> = (0usize..4096)
        .map(|i| u8::try_from((i ^ (i >> 8)) & 0xff).unwrap())
        .collect();
    // Embed the 4 KiB payload in GB ROM at $1000..$2000 and copy it to VRAM $8000..$8FFF.
    let mut gb_bulk = Vec::new();
    // Copy $1000..$2000 -> $8000..$9000 (BC = $1000).
    gb_bulk.extend([0x21, 0x00, 0x10, 0x11, 0x00, 0x80, 0x01, 0x00, 0x10]); // LD HL,$1000; LD DE,$8000; LD BC,$1000
    gb_bulk.extend([0x2a, 0x12, 0x13, 0x0b, 0x78, 0xb1, 0x20, 0xf8]); // loop: LD A,(HL+); LD (DE),A; INC DE; DEC BC; LD A,B; OR C; JR NZ,-8
    // Populate BG tilemap $9800: 13 rows × 20 tiles (tiles 0..255 for first 256 tiles).
    gb_bulk.extend([0x21, 0x00, 0x98, 0x16, 0x00]); // LD HL,$9800; LD D,0 (tile index)
    gb_bulk.extend([0x06, 0x0d]); // LD B,13 (rows)
    // row_loop (13 bytes): LD C,20; tile_loop: LD (HL+),D (via A); INC D; DEC C; JR NZ,-5; LD DE_skip=12 -> ADD HL,12; DEC B; JR NZ
    gb_bulk.extend([
        0x0e, 0x14, // LD C,20
        0x7a, 0x22, 0x14, 0x0d, 0x20, 0xfa, // LD A,D; LD (HL+),A; INC D; DEC C; JR NZ,-6
        0xc5, 0x01, 0x0c, 0x00, 0x09, 0xc1, // PUSH BC; LD BC,12; ADD HL,BC; POP BC
        0x05, 0x20, 0xef, // DEC B; JR NZ,-17
    ]);
    gb_ldh(&mut gb_bulk, 0x47, 0xe4);
    gb_ldh(&mut gb_bulk, 0x42, 0x00);
    gb_ldh(&mut gb_bulk, 0x43, 0x00);
    gb_ldh(&mut gb_bulk, 0x40, 0x91);
    gb_bulk.push(0x76);

    let mut gb_bulk_rom = gb_cart(&gb_bulk, false);
    gb_bulk_rom[0x1000..0x2000].copy_from_slice(&expected_bulk);

    // SNES witness: write a sentinel into S-PPU VRAM (held display), then capture 13 strips
    // (13 × 320 = 4,160 bytes, first 4,096 = bulk payload) into WRAM $03000..$04040.
    let mut snes_bulk = Asm65816::new();
    snes_bulk.store8(0x2100, 0x80); // force blank for VRAM write
    snes_bulk.store8(0x2115, 0x80);
    snes_bulk.store8(0x2116, 0x00);
    snes_bulk.store8(0x2117, 0x00);
    snes_bulk.store8(0x2118, 0xaa);
    snes_bulk.store8(0x2119, 0x55);
    snes_bulk.store8(0x2181, 0x00);
    snes_bulk.store8(0x2182, 0x30);
    snes_bulk.store8(0x2183, 0x00);
    snes_bulk.store8(0x6003, 0x81);
    // Advance past suppressed startup frame 1 ($92) and frame 2 ($90) so frame 3 starts on bank 0.
    snes_bulk.wait_lcd_status(0x92);
    snes_bulk.wait_lcd_status(0x90);
    snes_bulk.wait_lcd_status(0x00);
    for strip in 0u8..13 {
        let next_row = (strip + 1) * 8;
        let next_bank = (strip + 1) & 3;
        snes_bulk.wait_lcd_status(next_row | next_bank);
        snes_bulk.store8(0x6001, strip & 3);
        snes_bulk.store8(0x4300, 0x08);
        snes_bulk.store8(0x4301, 0x80);
        snes_bulk.store8(0x4302, 0x00);
        snes_bulk.store8(0x4303, 0x78);
        snes_bulk.store8(0x4304, 0x00);
        snes_bulk.store8(0x4305, 0x40);
        snes_bulk.store8(0x4306, 0x01);
        snes_bulk.store8(0x420b, 0x01);
    }
    snes_bulk.stp();

    let bios = snes_sgb_synthetic_bios(SgbModel::Sgb1, &snes_bulk.finish(), 0x8000);
    let spec = snes_sgb_digest_bios(SYNTH_SGB1_ROLE, SgbModel::Sgb1, &bios);
    let mut sys_bulk = System::snes_boot_with_sgb_spec(
        Board::Ntsc3Chip213,
        &spec,
        false,
        SgbComposition {
            bios: SgbBiosInput::Image {
                role_id: SYNTH_SGB1_ROLE,
                bytes: &bios,
            },
            gb_boot: BootSource::TestStub(gb_boot_stub()),
            gb_rom: gb_bulk_rom,
            gb_save_ram: None,
        },
        PowerOnPolicy::Zeroed,
        INSTANCE,
        IplRequest::OpenIpl,
        BootMode::Play,
    )
    .unwrap();
    run_to(&mut sys_bulk, Time::snes_master(3_000_000));
    assert_eq!(
        &sys_bulk.snes_memory(Memory::Wram)[0x3000..0x4000],
        expected_bulk.as_slice()
    );
    // Previously drawn S-PPU VRAM remained held throughout the capture.
    assert_eq!(&sys_bulk.snes_memory(Memory::Vram)[0..2], &[0xaa, 0x55]);

    // 3c. Flipping a single pixel shade in tile 0 reflects in the exact two plane bits.
    let mut gb_flip = gb.clone();
    gb_flip[4] = 0x55 ^ 0x80; // flip plane 0 of pixel (0,0): shade 0 -> shade 1
    gb_flip[7] = 0x33 ^ 0x80; // flip plane 1 of pixel (0,0): shade 1 -> shade 3
    let mut sys_flip = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &snes_code,
        &gb_flip,
        false,
        None,
    );
    run_to(&mut sys_flip, Time::snes_master(2_500_000));
    let wram_flip = sys_flip.snes_memory(Memory::Wram);
    assert_eq!(wram_flip[0x1000], 0xd5);
    assert_eq!(wram_flip[0x1001], 0xb3);
}

// ============================================================================
// Fixture 4: Command witnesses (PAL*, ATTR*, CHR_TRN, PCT_TRN, MASK_EN, DATA*, SOUND/SOU_TRN)
// ============================================================================

#[test]
#[allow(clippy::too_many_lines)]
fn fixture4_palettes_attributes_border_and_mask_witnesses() {
    // Emit representative command packets across PAL01/23/03/12, PAL_SET, ATTR_BLK/LIN/DIV/CHR,
    // ATTR_SET, CHR_TRN (D0=0/1), PCT_TRN, and MASK_EN (0/1/2/3).
    let packets: [[u8; 16]; 12] = [
        // 0: PAL01 ($01): shared color 0 = $001F, pal0 c1..3 = $0111,$0222,$0333, pal1 c1..3 = $1111,$1222,$1333
        [
            0x01, 0x1f, 0x00, 0x11, 0x01, 0x22, 0x02, 0x33, 0x03, 0x11, 0x11, 0x22, 0x12, 0x33,
            0x13, 0x00,
        ],
        // 1: PAL23 ($09): shared color 0 = $001F, pal2/pal3 distinct entries
        [
            0x09, 0x1f, 0x00, 0x11, 0x21, 0x22, 0x22, 0x33, 0x23, 0x11, 0x31, 0x22, 0x32, 0x33,
            0x33, 0x00,
        ],
        // 2: PAL03 ($11) & PAL12 ($19) witness
        [
            0x11, 0x1f, 0x00, 0x01, 0x04, 0x02, 0x04, 0x03, 0x04, 0x01, 0x07, 0x02, 0x07, 0x03,
            0x07, 0x00,
        ],
        [
            0x19, 0x1f, 0x00, 0x01, 0x05, 0x02, 0x05, 0x03, 0x05, 0x01, 0x06, 0x02, 0x06, 0x03,
            0x06, 0x00,
        ],
        // 4: PAL_SET ($51): palette IDs 0, 1, 255, 511 + ATF 44 + cancel mask ($C0 | 44 = $EC)
        [
            0x51, 0x00, 0x00, 0x01, 0x00, 0xff, 0x00, 0xff, 0x01, 0xec, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ],
        // 5: ATTR_LIN ($29): 1 horizontal line at row 2 with palette 2
        [
            0x29, 0x01, 0xa2, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ],
        // 6: ATTR_DIV ($31): vertical split at col 10 (low=1, line=2, high=3)
        [
            0x31, 0x1b, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ],
        // 7: ATTR_CHR ($39): write 0,1,2,3 across a row boundary (x=18, y=0, count=4, packed 0b00_01_10_11 = 0x1B)
        [
            0x39, 0x12, 0x00, 0x04, 0x00, 0x00, 0x1b, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ],
        // 8: ATTR_SET ($B1): select ATF 0 + cancel mask ($40)
        [
            0xb1, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ],
        // 9: CHR_TRN ($99) half 0, and 10: CHR_TRN half 1
        [
            0x99, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ],
        [
            0x99, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ],
        // 11: PCT_TRN ($A1)
        [
            0xa1, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ],
    ];
    let masks: [[u8; 16]; 4] = [
        [0xb9, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], // freeze
        [0xb9, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], // black
        [0xb9, 0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], // backdrop color 0
        [0xb9, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], // cancel mask
    ];

    // Compact SM83 loop emitting all 16 packets stored at ROM $0200..$0300.
    let mut gb = Vec::with_capacity(0x01b0);
    gb.extend([0x21, 0x00, 0x02]); // LD HL,$0200
    gb.extend([0x16, 0x10]); // LD D,$10 (16 packets)
    let pkt_loop = gb.len();
    gb.push(0xaf); // XOR A ($00 reset pulse)
    gb.extend([0xe0, 0x00]); // LDH ($00),A
    gb.extend([0x00; 5]);
    gb.extend([0x1e, 0x10]); // LD E,$10 (16 bytes/packet)
    let byte_loop = gb.len();
    gb.extend([0x4e, 0x23]); // LD C,(HL); INC HL
    gb.extend([0x06, 0x08]); // LD B,$08 (8 bits/byte)
    let bit_loop = gb.len();
    gb.extend([0x3e, 0x30, 0xe0, 0x00]); // idle separator
    gb.extend([0x00; 15]);
    gb.extend([0xcb, 0x09]); // RRC C (LSB -> carry)
    gb.extend([0x38, 0x04]); // JR C,+4 -> LD A,$10
    gb.extend([0x3e, 0x20, 0x18, 0x02]); // bit 0: LD A,$20; JR +2
    gb.extend([0x3e, 0x10]); // bit 1: LD A,$10
    gb.extend([0xe0, 0x00]); // LDH ($00),A
    gb.extend([0x00; 5]);
    gb.push(0x05); // DEC B
    let bit_rel =
        i8::try_from(isize::try_from(bit_loop).unwrap() - isize::try_from(gb.len() + 2).unwrap())
            .unwrap();
    gb.extend([0x20, bit_rel.to_le_bytes()[0]]); // JR NZ,bit_loop
    gb.push(0x1d); // DEC E
    let byte_rel =
        i8::try_from(isize::try_from(byte_loop).unwrap() - isize::try_from(gb.len() + 2).unwrap())
            .unwrap();
    gb.extend([0x20, byte_rel.to_le_bytes()[0]]); // JR NZ,byte_loop
    gb.extend([0x3e, 0x30, 0xe0, 0x00]); // stop idle
    gb.extend([0x00; 15]);
    gb.extend([0x3e, 0x20, 0xe0, 0x00]); // stop pulse ($20)
    gb.extend([0x00; 5]);
    gb.extend([0x3e, 0x30, 0xe0, 0x00]); // final idle
    gb.extend([0x06, 0x20, 0x05, 0x20, 0xfd]); // inter-packet wait
    gb.push(0x15); // DEC D
    let pkt_rel =
        i8::try_from(isize::try_from(pkt_loop).unwrap() - isize::try_from(gb.len() + 2).unwrap())
            .unwrap();
    gb.extend([0x20, pkt_rel.to_le_bytes()[0]]); // JR NZ,pkt_loop
    gb.push(0x76); // HALT
    assert!(gb.len() <= 0x0200 - 0x0150);
    gb.resize(0x0200 - 0x0150, 0);
    for pkt in packets.iter().chain(masks.iter()) {
        gb.extend_from_slice(pkt);
    }

    // SNES witness receives all 16 packets sequentially into WRAM $0400..$0500, applies
    // PAL01 CGRAM entries (color 0 = $001F, colors 1..3 = $0111/$0222/$0333),
    // writes distinct CHR_TRN half markers to VRAM $0000 and $2000, border palette 4
    // entry to CGRAM index 64, and records MASK_EN modes into WRAM $0300..$0304.
    let mut snes = Asm65816::new();
    snes.store8(0x2100, 0x80);
    snes.store8(0x6003, 0x81);
    for i in 0u16..16 {
        snes.wait_packet_ready();
        snes.read_packet_to(0x0400 + i * 16);
    }
    // Apply PAL01 from packet 0 ($0401..$0408) to CGRAM 0..4.
    snes.store8(0x2121, 0x00);
    for off in 0u16..8 {
        snes.lda_abs(0x0401 + off);
        snes.sta_abs(0x2122);
    }
    // Border palette 4 color 1 (CGRAM index 65 = 0x41) = $7C1F.
    snes.store8(0x2121, 0x41);
    snes.store8(0x2122, 0x1f);
    snes.store8(0x2122, 0x7c);
    // Write distinct CHR_TRN half 0 ($0000) and half 1 ($1000 words = $2000 bytes) markers.
    snes.store8(0x2115, 0x80);
    snes.store8(0x2116, 0x00);
    snes.store8(0x2117, 0x00);
    snes.store8(0x2118, 0xc0);
    snes.store8(0x2119, 0x00);
    snes.store8(0x2116, 0x00);
    snes.store8(0x2117, 0x10);
    snes.store8(0x2118, 0xc1);
    snes.store8(0x2119, 0x01);
    // Record MASK_EN sequence (packets 12..16 byte 1) at WRAM $0300..$0304.
    for m in 0u16..4 {
        snes.lda_abs(0x0400 + (12 + m) * 16 + 1);
        snes.sta_abs(0x0300 + m);
    }
    snes.stp();

    let mut sys = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &snes.finish(),
        &gb,
        false,
        None,
    );
    run_to(&mut sys, Time::snes_master(4_500_000));

    let wram = sys.snes_memory(Memory::Wram);
    for (i, expected) in packets.iter().chain(masks.iter()).enumerate() {
        let base = 0x0400 + i * 16;
        assert_eq!(&wram[base..base + 16], expected.as_slice());
    }
    let cgram = sys.snes_palette_bgr555();
    assert_eq!(cgram[0], 0x001f);
    assert_eq!(cgram[1], 0x0111);
    assert_eq!(cgram[2], 0x0222);
    assert_eq!(cgram[3], 0x0333);
    assert_eq!(cgram[65], 0x7c1f);
    let vram = sys.snes_memory(Memory::Vram);
    assert_eq!(&vram[0x0000..0x0002], &[0xc0, 0x00]);
    assert_eq!(&vram[0x2000..0x2002], &[0xc1, 0x01]);
    assert_eq!(&wram[0x0300..0x0304], &[1, 2, 3, 0]);
}

#[test]
fn fixture4_data_and_sound_witnesses() {
    // DATA_SND ($79): 11 bytes $80..=$8A -> $7F:0100; SOUND ($41): effect IDs; SOU_TRN ($49):
    // record (len=3, dest=$2B00, payload=$11,$22,$33) + terminator (len=0, entry=$0400).
    let data_snd: [u8; 16] = [
        0x79, 0x00, 0x01, 0x7f, 0x0b, 0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
        0x8a,
    ];
    let sound_pkt: [u8; 16] = [
        0x41, 0x05, 0x02, 0x10, 0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    let sou_trn_pkt: [u8; 16] = [0x49, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    let mut gb = Vec::new();
    gb_emit_packet(&mut gb, &data_snd, 0x20);
    gb.extend([0x06, 0x20, 0x05, 0x20, 0xfd]);
    gb_emit_packet(&mut gb, &sound_pkt, 0x20);
    gb.extend([0x06, 0x20, 0x05, 0x20, 0xfd]);
    gb_emit_packet(&mut gb, &sou_trn_pkt, 0x20);
    gb.push(0x76);

    let mut snes = Asm65816::new();
    // Place sentinels around $7F:0100 and $7F:2000.
    snes.lda_imm(0xee);
    snes.sta_long(0x7f_00ff);
    snes.sta_long(0x7f_010b);
    snes.sta_long(0x7f_1fff);
    snes.sta_long(0x7f_3000);
    snes.store8(0x6003, 0x81);

    // 1. Receive DATA_SND -> write 11 inline bytes to $7F:0100..$7F:010A.
    snes.wait_packet_ready();
    snes.read_packet_to(0x0500);
    snes.ldx_imm(0);
    let copy_snd = snes.pc();
    snes.lda_abs_x(0x0505);
    snes.sta_long_x(0x7f_0100);
    snes.inx();
    snes.cpx_imm(11);
    snes.bne_back(copy_snd);

    // 2. Receive SOUND packet -> record effect IDs in WRAM $0520..$0524.
    snes.wait_packet_ready();
    snes.read_packet_to(0x0520);

    // 3. Receive SOU_TRN packet -> upload record (len=3, dest=$2B00, payload=$11,$22,$33)
    //    and terminator (len=0, entry=$0400) via the S-APU ports ($2140..$2143) into ARAM.
    snes.wait_packet_ready();
    snes.read_packet_to(0x0530);
    snes.wait_apu_port(0x40, 0xaa);
    snes.wait_apu_port(0x41, 0xbb);
    // Stage a harmless STOP ($FF) at $0400 so jumping to entry $0400 halts cleanly.
    snes.apu_header(0x0400, 1, 0xcc);
    let next = snes.apu_upload(&[0xff]);
    // Upload SOU_TRN payload [$11, $22, $33] to ARAM $2B00.
    snes.apu_header(0x2b00, 1, next);
    let next = snes.apu_upload(&[0x11, 0x22, 0x33]);
    // Terminator: len=0, entry=$0400.
    snes.apu_header(0x0400, 0, next);
    snes.stp();

    let mut sys = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &snes.finish(),
        &gb,
        false,
        None,
    );
    run_to(&mut sys, Time::snes_master(3_000_000));

    let wram = sys.snes_memory(Memory::Wram);
    // $7F bank starts at WRAM offset 0x1_0000.
    assert_eq!(wram[0x1_00ff], 0xee);
    assert_eq!(
        &wram[0x1_0100..0x1_010b],
        &[
            0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a
        ]
    );
    assert_eq!(wram[0x1_010b], 0xee);
    assert_eq!(wram[0x1_1fff], 0xee);
    assert_eq!(wram[0x1_3000], 0xee);
    assert_eq!(&wram[0x0520..0x0525], &sound_pkt[0..5]);
    assert_eq!(wram[0x0530], 0x49);

    let aram = sys.snes_memory(Memory::Aram);
    assert_eq!(&aram[0x2b00..0x2b03], &[0x11, 0x22, 0x33]);
}

// ============================================================================
// Fixture 5: Timing dividers, APU-domain fractional cut, reset & restoration
// ============================================================================

#[test]
#[allow(clippy::too_many_lines)]
fn fixture5_timing_dividers_apu_cut_reset_and_restoration() {
    // 5a. SGB1 release at master 100 with $81, advance to 105: 4 edges (100, 101.25, 102.5, 103.75),
    //     edge at 105 pending; $83 at 105 preserves edge at 105, next is 107.25.
    let mut sys = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &[0xdb],
        &[0x76],
        false,
        None,
    );
    let scale = u128::from(SgbClock::Sgb1.subticks_per_master()); // 5040
    run_to(&mut sys, Time::snes_master(100));
    assert_eq!(sys.snes_sgb_gb_cut(), Some(Time::gb(0)));
    // Write $81 to $6003 directly at cut 100 via internal machine write helper.
    sys.with_machine(|m| m.write(0x00_6003, 0x81, 100, false));
    assert_eq!(sys.snes_sgb_next_edge().unwrap().subticks, 100 * scale);
    run_to(&mut sys, Time::snes_master(105));
    assert_eq!(sys.snes_sgb_gb_cut(), Some(Time::gb(4)));
    assert_eq!(sys.snes_sgb_next_edge().unwrap().subticks, 105 * scale);
    sys.with_machine(|m| m.write(0x00_6003, 0x83, 105, false)); // ÷9 preserves tied edge at 105
    assert_eq!(sys.snes_sgb_next_edge().unwrap().subticks, 105 * scale);
    run_to(&mut sys, Time::snes_master(106));
    assert_eq!(sys.snes_sgb_gb_cut(), Some(Time::gb(5)));
    // Next edge is 105 + 9/4 = 107.25.
    assert_eq!(
        sys.snes_sgb_next_edge().unwrap().subticks,
        107 * scale + scale / 4
    );

    // 5b. Live divider switch ÷5 -> ÷9 at master 101 -> next edge at 101 + 9/20.
    let mut sys_sw = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &[0xdb],
        &[0x76],
        false,
        None,
    );
    run_to(&mut sys_sw, Time::snes_master(100));
    sys_sw.with_machine(|m| m.write(0x00_6003, 0x81, 100, false));
    run_to(&mut sys_sw, Time::snes_master(101));
    assert_eq!(sys_sw.snes_sgb_gb_cut(), Some(Time::gb(1)));
    sys_sw.with_machine(|m| m.write(0x00_6003, 0x83, 101, false));
    assert_eq!(
        sys_sw.snes_sgb_next_edge().unwrap().subticks,
        101 * scale + 9 * scale / 20
    );

    // 5c. Independent rational oracle across all 4 dividers, both regions, SGB1 and SGB2.
    for (board, model, l_num, s_den) in [
        (Board::Ntsc3Chip213, SgbModel::Sgb1, 1260u128, 5040u128),
        (Board::Pal3Chip213, SgbModel::Sgb1, 1260u128, 5040u128),
        (
            Board::Ntsc3Chip213,
            SgbModel::Sgb2,
            236_250_000u128 * 1260,
            4 * 1260 * 20_971_520 * 11,
        ),
        (
            Board::Pal3Chip213,
            SgbModel::Sgb2,
            21_281_370u128 * 1260,
            4 * 1260 * 20_971_520,
        ),
    ] {
        for (code, div) in [(0u8, 4u128), (1, 5), (2, 7), (3, 9)] {
            let mut s = boot_synth(board, model, &[0xdb], &[0x76], false, None);
            run_to(&mut s, Time::snes_master(100));
            s.with_machine(|m| m.write(0x00_6003, 0x80 | code, 100, false));
            run_to(&mut s, Time::snes_master(50_100));
            let expected_edges = (50_000u128 * s_den).div_ceil(l_num * div);
            assert_eq!(
                s.snes_sgb_gb_cut(),
                Some(Time::gb(u64::try_from(expected_edges).unwrap()))
            );
        }
    }

    // 5d. APU-domain fractional cut between a fractional GB edge and the next master edge,
    //     plus Positional + File save/restore and Play vs Exact parity!
    let mut gb_prog = Vec::new();
    let pkt: [u8; 16] = [
        0x89, 0x01, 0xa5, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
    ];
    gb_emit_packet(&mut gb_prog, &pkt, 0x20);
    // Write durable GB cart RAM ($A000 = $5C) and WRAM ($C000 = $A5).
    gb_prog.extend([0x3e, 0x5c, 0xea, 0x00, 0xa0, 0x3e, 0xa5, 0xea, 0x00, 0xc0]);
    gb_prog.push(0x76);

    let mut snes_run = Asm65816::new();
    snes_run.store8(0x6003, 0x81);
    snes_run.stp();

    let snes_prog = snes_run.finish();
    let mut straight = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb2,
        &snes_prog,
        &gb_prog,
        true,
        None,
    );
    let mut split = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb2,
        &snes_prog,
        &gb_prog,
        true,
        None,
    );
    let end = Time::snes_master(400_000);
    run_to(&mut straight, end);

    // Choose an APU-domain cut that does not align with any whole SNES master tick.
    let apu_mid = Time::snes_apu(25_001);
    run_to(&mut split, apu_mid);
    let mid_scalars = split.snes_sgb_scalars().unwrap();
    assert_ne!(mid_scalars.cut_rem, 0);
    let mid_gb_cut = split.snes_sgb_gb_cut().unwrap();
    let mid_next_edge = split.snes_sgb_next_edge().unwrap();

    // Save both Positional and File snapshots at the fractional APU-domain cut.
    let pos_snap = save_positional(&split);
    let file_snap = save_file(&split);

    // Advance split to end, then restore from Positional and re-advance via Play (`run_until`).
    run_to(&mut split, end);
    assert_eq!(split.snes_sgb_gb_cut(), straight.snes_sgb_gb_cut());
    assert_eq!(
        split.snes_sgb_cart_ram().unwrap()[0],
        straight.snes_sgb_cart_ram().unwrap()[0]
    );
    assert_eq!(split.snes_sgb_cart_ram().unwrap()[0], 0x5c);

    load_positional(&mut split, &pos_snap).unwrap();
    assert_eq!(split.cut(), apu_mid);
    assert_eq!(split.snes_sgb_gb_cut(), Some(mid_gb_cut));
    assert_eq!(split.snes_sgb_next_edge(), Some(mid_next_edge));
    assert_eq!(
        split.snes_sgb_scalars().unwrap().cut_rem,
        mid_scalars.cut_rem
    );
    assert_eq!(
        split.snes_sgb_scalars().unwrap().phase_rem,
        mid_scalars.phase_rem
    );

    // Run from restored fractional cut to `end` in Play mode and compare with Exact!
    let mut slot = split.slot();
    assert_eq!(
        split.run_until(&mut Play, end, &mut slot),
        RunOutcome::Reached(end)
    );
    assert_eq!(split.snes_sgb_gb_cut(), straight.snes_sgb_gb_cut());
    assert_eq!(split.snes_sgb_wram(), straight.snes_sgb_wram());
    assert_eq!(split.snes_sgb_cart_ram(), straight.snes_sgb_cart_ram());

    // Restore from File snapshot too.
    let mut scratch = Scratch::new(super::Scalars::default());
    let mut dir = Directory::new(16);
    split
        .load_snes_file(&file_snap, &mut scratch, &mut dir)
        .unwrap();
    assert_eq!(split.cut(), apu_mid);
    assert_eq!(split.snes_sgb_gb_cut(), Some(mid_gb_cut));

    // Mismatched identity/config restore fails cleanly and leaves live state intact.
    let mut other_board = boot_synth(
        Board::Pal3Chip213,
        SgbModel::Sgb2,
        &[0xdb],
        &gb_prog,
        true,
        None,
    );
    run_to(&mut other_board, Time::snes_master(200));
    let before_other = save_positional(&other_board);
    assert!(load_positional(&mut other_board, &pos_snap).is_err());
    assert_eq!(save_positional(&other_board), before_other);

    // 5e. $6003.7 clear -> silence & stationary GB time; release -> reboot preserving battery RAM
    //     and clearing packet receiver. Repeat with console hardware reset.
    run_to(&mut split, end);
    assert_eq!(split.snes_sgb_cart_ram().unwrap()[0], 0x5c);
    assert_eq!(split.snes_peek(0x00_6002), Some(1));
    let held_cut = split.snes_sgb_gb_cut().unwrap();
    split.with_machine(|m| m.write(0x00_6003, 0x01, end.edge, false));
    assert_eq!(split.snes_sgb_scalars().unwrap().audio.gb_held, [0, 0]);
    run_to(&mut split, Time::snes_master(end.edge + 10_000));
    assert_eq!(split.snes_sgb_gb_cut(), Some(held_cut));
    // Re-release GB: packet receiver clears, GB re-enters boot stub, battery RAM survives.
    split.with_machine(|m| m.write(0x00_6003, 0x81, end.edge + 10_000, false));
    assert_eq!(split.snes_peek(0x00_6002), Some(0));
    assert_eq!(split.snes_sgb_cart_ram().unwrap()[0], 0x5c);

    // Console hardware reset at a future master edge.
    let reset_at = Time::snes_master(end.edge + 20_000);
    assert!(split.snes_reset_at(reset_at));
    run_to(&mut split, Time::snes_master(end.edge + 20_500));
    let after_reset = split.snes_sgb_scalars().unwrap();
    assert_eq!(after_reset.reported_row, 0);
    assert_eq!(after_reset.write_bank, 0);
    assert_eq!(after_reset.read_bank, 0);
    assert_eq!(after_reset.read_cursor, 0);
    assert_eq!(after_reset.audio.gb_held, [0, 0]);
    assert_eq!(split.snes_sgb_cart_ram().unwrap()[0], 0x5c);
}

// ============================================================================
// Fixture 6: Integer GB audio projection, 48 kHz mix, truncation, mute, saturation
// ============================================================================

#[test]
#[allow(clippy::too_many_lines)]
fn fixture6_audio_projection_mixing_mute_and_saturation() {
    // 6a. Synthetic PsgStems projection:
    //     Hold 1: ch0 left = +3, vol L = 2 -> [+384, 0]
    //     Hold 2: ch0 right = -2, vol R = 1 -> [0, -128]
    let hold1_stems = PsgStems {
        digital: [0; 4],
        dac_enabled: 1,
        active: 1,
        routing: 0x10,
        volumes: [2, 1],
        channels: [[3, 0], [0, 0], [0, 0], [0, 0]],
        vin: [0, 0],
    };
    let hold2_stems = PsgStems {
        digital: [0; 4],
        dac_enabled: 1,
        active: 1,
        routing: 0x01,
        volumes: [2, 1],
        channels: [[0, -2], [0, 0], [0, 0], [0, 0]],
        vin: [0, 0],
    };
    let hold1 = snes_sgb_audio_level(Some(hold1_stems));
    let hold2 = snes_sgb_audio_level(Some(hold2_stems));
    assert_eq!(hold1, [384, 0]);
    assert_eq!(hold2, [0, -128]);
    assert_eq!(snes_sgb_audio_level(None), [0, 0]);

    // 6b. Equal halves of one 48 kHz interval with S-DSP held at [+100, -100] -> [+292, -164].
    let audio_clock = AudioClock::new(Board::Ntsc3Chip213);
    let width_total =
        u128::from(audio_clock.width()) * u128::from(SgbClock::Sgb1.subticks_per_master());
    let mut mixer = SgbAudioMixer::cold();
    mixer.set_muted_at_offset(0, false);
    mixer.set_dsp_at_offset(0, [100, -100]);
    mixer.set_gb_at_offset(0, hold1);
    mixer.set_gb_at_offset(width_total / 2, hold2);
    let sample = mixer.close_interval(width_total);
    assert_eq!(sample.stereo, [292, -164]);

    // 6c. Signed division toward zero (negative and positive non-integer averages).
    let mut trunc_mixer = SgbAudioMixer::cold();
    trunc_mixer.set_muted_at_offset(0, false);
    trunc_mixer.set_dsp_at_offset(0, [1, -1]);
    trunc_mixer.set_gb_at_offset(0, [2, -2]);
    // Area L = 3 * 1 + 0 * 1 = +3 over width 2 -> +1; Area R = -3 over width 2 -> -1.
    trunc_mixer.set_dsp_at_offset(1, [0, 0]);
    trunc_mixer.set_gb_at_offset(1, [0, 0]);
    let s_trunc = trunc_mixer.close_interval(2);
    assert_eq!(s_trunc.stereo, [1, -1]);

    // 6d. Output mute silences GB while preserving S-DSP, and final saturation clamps to i16.
    let mut mute_mixer = SgbAudioMixer::cold();
    mute_mixer.set_muted_at_offset(0, true);
    mute_mixer.set_dsp_at_offset(0, [0, 0]);
    mute_mixer.set_gb_at_offset(0, [384, -128]);
    assert_eq!(mute_mixer.close_interval(100).stereo, [0, 0]);

    let mut sat_mixer = SgbAudioMixer::cold();
    sat_mixer.set_muted_at_offset(0, false);
    sat_mixer.set_dsp_at_offset(0, [30_000, -30_000]);
    sat_mixer.set_gb_at_offset(0, [30_720, -30_720]);
    assert_eq!(sat_mixer.close_interval(100).stereo, [i16::MAX, i16::MIN]);

    // 6e. Live System<Snes> with unmuted S-DSP + active GB pulse channel:
    //     verify non-zero mixed samples, $6003 reset-to-silence, and save/restore continuity.
    let mut gb_snd = Vec::new();
    for (port, val) in [
        (0x26, 0x80), // APU power
        (0x24, 0x77), // master volume max
        (0x25, 0x11), // CH1 -> L+R
        (0x11, 0x80),
        (0x12, 0xf0), // vol 15, constant
        (0x13, 0x00),
        (0x14, 0x80), // trigger CH1
    ] {
        gb_ldh(&mut gb_snd, port, val);
    }
    gb_snd.push(0x76);

    // SNES program uploads a 7-byte SPC700 routine clearing FLG.6/FLG.7 (unmuting the board mixer),
    // then releases GB via $6003 = $81.
    let mut snes = Asm65816::new();
    snes.wait_apu_port(0x40, 0xaa);
    snes.wait_apu_port(0x41, 0xbb);
    // SPC700: MOV $F2,#$6C; MOV $F3,#$20 (FLG = $20: unmute, echo off); STOP ($FF)
    let driver = [0x8f, 0x6c, 0xf2, 0x8f, 0x20, 0xf3, 0xff];
    snes.apu_header(0x0200, 1, 0xcc);
    let next = snes.apu_upload(&driver);
    snes.apu_header(0x0200, 0, next);
    snes.store8(0x6003, 0x81);
    snes.stp();

    let snes_prog = snes.finish();
    let mut full = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &snes_prog,
        &gb_snd,
        false,
        None,
    );
    let mut resumed = boot_synth(
        Board::Ntsc3Chip213,
        SgbModel::Sgb1,
        &snes_prog,
        &gb_snd,
        false,
        None,
    );
    let mid = Time::snes_apu(350_001);
    let end = Time::snes_master(500_000);

    let mut full_pcm = PcmCollector::default();
    assert_eq!(
        full.run_snes(end, EMPTY_REQ, &mut full_pcm),
        StopOutcome::Reached(end)
    );
    assert!(
        full_pcm
            .0
            .iter()
            .any(|s| s.stereo[0] != 0 || s.stereo[1] != 0)
    );

    let mut split_pcm = PcmCollector::default();
    assert_eq!(
        resumed.run_snes(mid, EMPTY_REQ, &mut split_pcm),
        StopOutcome::Reached(mid)
    );
    let snap = save_positional(&resumed);
    load_positional(&mut resumed, &snap).unwrap();
    assert_eq!(
        resumed.run_snes(end, EMPTY_REQ, &mut split_pcm),
        StopOutcome::Reached(end)
    );
    assert_eq!(split_pcm.0, full_pcm.0);
}

// ============================================================================
// Fixture 7: Stock inventory contract & synthetic acceptance smoke
// ============================================================================

#[test]
fn fixture7_stock_inventory_and_acceptance_smoke() {
    assert_eq!(STOCK_SGB_BIOSES.len(), 4);
    assert_eq!(stock_sgb_bios_spec(SGB1_V10_ROLE_ID), Some(&SGB1_BIOS_V10));
    assert_eq!(stock_sgb_bios_spec(SGB1_V11_ROLE_ID), Some(&SGB1_BIOS_V11));
    assert_eq!(stock_sgb_bios_spec(SGB1_V12_ROLE_ID), Some(&SGB1_BIOS_V12));
    assert_eq!(stock_sgb_bios_spec(SGB2_V10_ROLE_ID), Some(&SGB2_BIOS_V10));
    assert_eq!(stock_sgb_bios_spec("snes-sgb-unknown"), None);
    for spec in &STOCK_SGB_BIOSES {
        let expected_len = if spec.model.is_sgb2() {
            SGB2_BIOS_BYTES
        } else {
            SGB1_BIOS_BYTES
        };
        assert_eq!(spec.bytes, expected_len);
    }
    // Verify distinct digests across all four stock BIOS revisions.
    for (i, left) in STOCK_SGB_BIOSES.iter().enumerate() {
        for right in &STOCK_SGB_BIOSES[(i + 1)..] {
            assert_ne!(left.sha1, right.sha1);
            assert_ne!(left.sha256, right.sha256);
        }
    }
}
