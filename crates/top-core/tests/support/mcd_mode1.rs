// SPDX-License-Identifier: MPL-2.0
extern crate std;

use super::*;
use crate::{Inspect, Play, RunOutcome, Silent, cartridge};
use alloc::{vec, vec::Vec};

static SECTORS_8M: [cartridge::SectorRegion; 1] = [cartridge::SectorRegion {
    count: 128,
    bytes_per_sector: 0x1_0000,
}];

fn authored_bios(region: CdRegion, model: CdModel, status: CdBiosStatus) -> CdBios {
    let mut bytes = vec![0u8; CD_BIOS_LEN];
    // Unique non-FFFF vector high word for U-0222 verification.
    bytes[0x70..0x72].copy_from_slice(&0x1234u16.to_be_bytes());
    // Documented Mode 1 presence signature at $400100.
    bytes[0x100..0x104].copy_from_slice(b"SEGA");
    // Recognizable words immediately after the signature for VDP DMA checks.
    bytes[0x104..0x108].copy_from_slice(&[0xCA, 0xFE, 0xBA, 0xBE]);
    // Authored 68000 subroutine at $400200: MOVE.W #$5A3C,D7; RTS
    bytes[0x200..0x206].copy_from_slice(&[0x3E, 0x3C, 0x5A, 0x3C, 0x4E, 0x75]);
    // Tail word at $41FFFE to verify full 128 KiB reach and masking.
    bytes[0x1_fffe..0x2_0000].copy_from_slice(&[0xDE, 0xAD]);
    CdBios::new(bytes.into_boxed_slice(), region, model, status).unwrap()
}

pub(super) fn rom_with_code(code: &[u8]) -> Vec<u8> {
    let mut rom = vec![0u8; (0x200 + code.len()).max(0x400)];
    // Ordinary cartridge reset vectors at $000000 (SSP = $FFFFF0, PC = $000200).
    rom[..8].copy_from_slice(&[0x00, 0xFF, 0xFF, 0xF0, 0x00, 0x00, 0x02, 0x00]);
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    rom[0x200..0x200 + code.len()].copy_from_slice(code);
    rom
}

pub(super) fn move_b(out: &mut Vec<u8>, src: u32, dst: u32) {
    out.extend_from_slice(&[0x13, 0xF9]);
    out.extend_from_slice(&src.to_be_bytes());
    out.extend_from_slice(&dst.to_be_bytes());
}

pub(super) fn move_w(out: &mut Vec<u8>, src: u32, dst: u32) {
    out.extend_from_slice(&[0x33, 0xF9]);
    out.extend_from_slice(&src.to_be_bytes());
    out.extend_from_slice(&dst.to_be_bytes());
}

pub(super) fn move_l(out: &mut Vec<u8>, src: u32, dst: u32) {
    out.extend_from_slice(&[0x23, 0xF9]);
    out.extend_from_slice(&src.to_be_bytes());
    out.extend_from_slice(&dst.to_be_bytes());
}

pub(super) fn move_b_imm(out: &mut Vec<u8>, val: u8, dst: u32) {
    out.extend_from_slice(&[0x13, 0xFC, 0x00, val]);
    out.extend_from_slice(&dst.to_be_bytes());
}

pub(super) fn move_w_imm(out: &mut Vec<u8>, val: u16, dst: u32) {
    out.extend_from_slice(&[0x33, 0xFC]);
    out.extend_from_slice(&val.to_be_bytes());
    out.extend_from_slice(&dst.to_be_bytes());
}

pub(super) fn move_l_imm(out: &mut Vec<u8>, val: u32, dst: u32) {
    out.extend_from_slice(&[0x23, 0xFC]);
    out.extend_from_slice(&val.to_be_bytes());
    out.extend_from_slice(&dst.to_be_bytes());
}

pub(super) fn mode1_config(board: Board, bios: CdBios, phase: u64, strict: bool) -> Mode1Config {
    Mode1Config {
        board,
        options: MdOptions::default(),
        bios,
        toc: CdToc::default(),
        phase,
        drive_phase: 0,
        strict,
        word: WordRamProfile::default(),
    }
}

pub(super) fn wram_u16(s: &System<MdCd>, offset: usize) -> u16 {
    let ram = s.work_ram();
    u16::from_be_bytes([ram[offset], ram[offset + 1]])
}

pub(super) fn wram_u32(s: &System<MdCd>, offset: usize) -> u32 {
    let ram = s.work_ram();
    u32::from_be_bytes([
        ram[offset],
        ram[offset + 1],
        ram[offset + 2],
        ram[offset + 3],
    ])
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Picture(Vec<(u16, u64, u32)>);
impl crate::av::FrameSink for Picture {
    fn span(&mut self, span: crate::av::Span, codes: &[crate::av::PixelCode]) {
        self.0.extend(codes.iter().enumerate().map(|(i, c)| {
            (
                span.raster,
                span.start + i as u64 * u64::from(span.period),
                c.0,
            )
        }));
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(super) struct Audio(Vec<(u64, [i16; 2])>);
impl crate::av::AudioSink for Audio {
    fn push(&mut self, batch: crate::av::PcmBatch<'_>) {
        self.0.extend(
            batch
                .frames
                .iter()
                .enumerate()
                .map(|(i, &s)| (batch.first + i as u64, s)),
        );
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub(super) struct Trace(
    pub(super) Vec<(u16, top_bus::Apply)>,
    pub(super) Vec<top_bus::Event>,
);
impl crate::Rewind for Trace {
    type Mark = (usize, usize);
    fn mark(&mut self) -> Self::Mark {
        (self.0.len(), self.1.len())
    }
    fn rewind(&mut self, to: &Self::Mark) {
        self.0.truncate(to.0);
        self.1.truncate(to.1);
    }
}
impl crate::Observer for Trace {
    const ENABLED: bool = true;
    type Reason = core::convert::Infallible;
    fn event(&mut self, master: u8, event: &top_bus::Event) {
        if master == sub::SUB {
            self.1.push(*event);
        }
    }
    fn apply(&mut self, resource: u16, event: &top_bus::Apply) {
        self.0.push((resource, *event));
    }
    fn probe(&mut self, _: &top_bus::ProbeEvent, _: bool) -> top_bus::Flow<Self::Reason> {
        top_bus::Flow::Continue
    }
}

fn bios_probe_rom() -> Vec<u8> {
    let mut code = Vec::new();
    // Attempt writes to read-only BIOS aperture ($400100, $400070); must be ignored.
    move_w_imm(&mut code, 0xDEAD, 0x40_0100);
    move_w_imm(&mut code, 0xBEEF, 0x40_0070);
    // Signature longword and $40000 mirrors + end-of-128KiB word.
    move_l(&mut code, 0x40_0100, 0xFF_0000);
    move_l(&mut code, 0x44_0100, 0xFF_0004);
    move_l(&mut code, 0x5C_0100, 0xFF_0008);
    move_w(&mut code, 0x41_FFFE, 0xFF_000C);
    for i in 0..4u32 {
        move_b(&mut code, 0x40_0100 + i, 0xFF_000E + i);
    }
    // Cold vector read: $400070 -> $1234FFFF.
    move_l(&mut code, 0x40_0070, 0xFF_0014);
    // Program low latch: $A12006 = $ABCD.
    move_w_imm(&mut code, 0xABCD, 0xA1_2006);
    move_l(&mut code, 0x40_0070, 0xFF_0018);
    move_l(&mut code, 0x44_0070, 0xFF_001C);
    for i in 0..4u32 {
        move_b(&mut code, 0x40_0070 + i, 0xFF_0020 + i);
    }
    // Forced gate-array reset sequence (gate-array §3): vector retention is single-source (U-0222).
    move_w_imm(&mut code, 0xFF00, 0xA1_2002);
    for v in [3u8, 2, 0] {
        move_b_imm(&mut code, v, 0xA1_2001);
    }
    move_l(&mut code, 0x40_0070, 0xFF_0024);
    // Execute authored subroutine from BIOS aperture: JSR $400200.L; MOVE.W D7,$FF0028.L
    code.extend_from_slice(&[0x4E, 0xB9, 0x00, 0x40, 0x02, 0x00]);
    code.extend_from_slice(&[0x33, 0xC7, 0x00, 0xFF, 0x00, 0x28]);
    move_w_imm(&mut code, 0x7777, 0xFF_002A);
    code.extend_from_slice(&[0x60, 0xFE]);
    rom_with_code(&code)
}

#[test]
fn authored_bios_signature_mirrors_vector_and_read_only_aperture() {
    let rom = bios_probe_rom();
    let bios = authored_bios(CdRegion::Usa, CdModel::Model1, CdBiosStatus::Candidate);
    let build = |id| {
        System::<MdCd>::power_on_mode1(
            mode1_config(Board::EARLY_NTSC, bios.clone(), 0, false),
            cartridge::Image::from_raw(rom.clone().into_boxed_slice()),
            Box::default(),
            &[],
            None,
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap()
    };

    let mut play = build(1);
    let mut exact = build(2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    reference.steps = NonZeroU32::MIN;

    for (idx, cut) in [
        Time::md(630),
        cd(451),
        Time::md(2_520),
        Time::md(5_040),
        Time::md(30_000),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut reference, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            tests::digest(&mut play),
            tests::digest(&mut exact),
            "{cut:?}"
        );

        let mut restored = build(10 + idx as u64);
        let mut tools = restored.cd_file_tools().unwrap();
        let mut buf = vec![0; tools.size_bound()];
        let used = play.save_cd_file(&mut buf, &mut tools).unwrap();
        restored.load_cd_file(&buf[..used], &mut tools).unwrap();
        assert_eq!(tests::digest(&mut play), tests::digest(&mut restored));
        play = restored;
    }

    assert_eq!(wram_u16(&play, 0x2A), 0x7777);
    assert_eq!(wram_u32(&play, 0x00), u32::from_be_bytes(*b"SEGA"));
    assert_eq!(wram_u32(&play, 0x04), u32::from_be_bytes(*b"SEGA"));
    assert_eq!(wram_u32(&play, 0x08), u32::from_be_bytes(*b"SEGA"));
    assert_eq!(wram_u16(&play, 0x0C), 0xDEAD);
    assert_eq!(&play.work_ram()[0x0E..0x12], b"SEGA");
    assert_eq!(wram_u32(&play, 0x14), 0x1234_FFFF);
    assert_eq!(wram_u32(&play, 0x18), 0x1234_ABCD);
    assert_eq!(wram_u32(&play, 0x1C), 0x1234_ABCD);
    assert_eq!(&play.work_ram()[0x20..0x24], &[0x12, 0x34, 0xAB, 0xCD]);
    assert_eq!(wram_u32(&play, 0x24), 0x1234_ABCD);
    assert_eq!(wram_u16(&play, 0x28), 0x5A3C);

    // Non-"SEGA" authored BIOS proves bytes are never injected or patched.
    let mut alt_bytes = vec![0u8; CD_BIOS_LEN];
    alt_bytes[0x70..0x72].copy_from_slice(&0x5678u16.to_be_bytes());
    alt_bytes[0x100..0x104].copy_from_slice(b"TEST");
    alt_bytes[0x200..0x202].copy_from_slice(&[0x4E, 0x75]); // RTS
    let alt_bios = CdBios::new(
        alt_bytes.into_boxed_slice(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Candidate,
    )
    .unwrap();
    let mut alt = System::<MdCd>::power_on_mode1(
        mode1_config(Board::EARLY_NTSC, alt_bios, 0, false),
        cartridge::Image::from_raw(rom.into_boxed_slice()),
        Box::default(),
        &[],
        None,
        NonZeroU64::new(99).unwrap(),
    )
    .unwrap();
    assert_eq!(
        alt.run_until(&mut Play, Time::md(30_000), &mut alt.slot()),
        RunOutcome::Reached(Time::md(30_000))
    );
    assert_eq!(wram_u16(&alt, 0x2A), 0x7777);
    assert_eq!(wram_u32(&alt, 0x00), u32::from_be_bytes(*b"TEST"));
    assert_eq!(wram_u32(&alt, 0x14), 0x5678_FFFF);
    assert_eq!(wram_u32(&alt, 0x18), 0x5678_ABCD);
}

#[test]
fn strict_vector_high_word_and_byte_writes_stop_with_u0222() {
    let bios = authored_bios(CdRegion::Usa, CdModel::Model1, CdBiosStatus::Candidate);
    let mut dma_strict = Vec::new();
    for word in [
        0x8114u16, 0x8F02, 0x9302, 0x9400, 0x9538, 0x9600, 0x9720, 0x4000, 0x0080,
    ] {
        move_w_imm(&mut dma_strict, word, 0xC0_0004);
    }
    dma_strict.extend_from_slice(&[0x60, 0xFE]);

    let strict_reads: [&[u8]; 3] = [
        &[0x30, 0x39, 0x00, 0x40, 0x00, 0x70, 0x60, 0xFE],
        &[0x10, 0x39, 0x00, 0x40, 0x00, 0x71, 0x60, 0xFE],
        &dma_strict,
    ];
    for program in strict_reads {
        let rom = rom_with_code(program);
        let build = |id| {
            System::<MdCd>::power_on_mode1(
                mode1_config(Board::EARLY_NTSC, bios.clone(), 0, true),
                cartridge::Image::from_raw(rom.clone().into_boxed_slice()),
                Box::default(),
                &[],
                None,
                NonZeroU64::new(id).unwrap(),
            )
            .unwrap()
        };
        let mut play = build(1);
        let mut exact = build(2);
        let mut reference = Inspect::trace(Silent, TableKind::Exact);
        reference.steps = NonZeroU32::MIN;
        let out = play.run_until(&mut Play, Time::md(15_000), &mut play.slot());
        assert!(
            matches!(
                out,
                RunOutcome::UnknownHardware { evidence, .. } if evidence == Unknown::VectorLane.evidence()
            ),
            "{out:?}"
        );
        assert_eq!(
            exact.run_until(&mut reference, Time::md(15_000), &mut exact.slot()),
            out
        );
        assert_eq!(tests::digest(&mut play), tests::digest(&mut exact));
    }

    for strict in [false, true] {
        for addr_lo in [6u8, 7] {
            let rom = rom_with_code(&[
                0x13, 0xFC, 0x00, 0x56, 0x00, 0xA1, 0x20, addr_lo, 0x60, 0xFE,
            ]);
            let mut s = System::<MdCd>::power_on_mode1(
                mode1_config(Board::EARLY_NTSC, bios.clone(), 0, strict),
                cartridge::Image::from_raw(rom.into_boxed_slice()),
                Box::default(),
                &[],
                None,
                NonZeroU64::new(3).unwrap(),
            )
            .unwrap();
            let out = s.run_until(&mut Play, Time::md(5_000), &mut s.slot());
            assert!(
                matches!(
                    out,
                    RunOutcome::UnknownHardware { evidence, .. } if evidence == Unknown::VectorLane.evidence()
                ),
                "strict={strict} addr_lo={addr_lo}: {out:?}"
            );
        }
    }
}

#[test]
fn both_detection_paths_across_regions_and_plain_md_comparison() {
    let mut code = Vec::new();
    move_b(&mut code, 0xA1_0001, 0xFF_0000);
    move_w(&mut code, 0xA1_0000, 0xFF_0002);
    move_l(&mut code, 0x40_0100, 0xFF_0004);
    code.extend_from_slice(&[0x60, 0xFE]);
    let rom = rom_with_code(&code);

    for (overseas, pal, version, region, cd_ver, md_ver) in [
        (true, false, 1u8, CdRegion::Usa, 0x81u8, 0xA1u8),
        (true, true, 2u8, CdRegion::Europe, 0xC2u8, 0xE2u8),
        (false, false, 0u8, CdRegion::Japan, 0x00u8, 0x20u8),
    ] {
        let board = Board {
            overseas,
            pal,
            version,
            ..Board::EARLY_NTSC
        };
        let bios = authored_bios(region, CdModel::Model1, CdBiosStatus::Verified);
        let mut cd_sys = System::<MdCd>::power_on_mode1(
            mode1_config(board, bios, 0, false),
            cartridge::Image::from_raw(rom.clone().into_boxed_slice()),
            Box::default(),
            &[],
            None,
            NonZeroU64::new(1).unwrap(),
        )
        .unwrap();
        assert_eq!(cd_sys.cd_profile(), Some(MSU_MD_NONSTRICT_PROFILE));
        assert_eq!(
            cd_sys.run_until(&mut Play, Time::md(5_000), &mut cd_sys.slot()),
            RunOutcome::Reached(Time::md(5_000))
        );
        assert_eq!(cd_sys.work_ram()[0], cd_ver);
        assert_eq!(wram_u16(&cd_sys, 2), u16::from_be_bytes([cd_ver, cd_ver]));
        assert_eq!(wram_u32(&cd_sys, 4), u32::from_be_bytes(*b"SEGA"));

        let mut md_sys = System::<crate::Md>::power_on(
            board,
            rom.clone().into_boxed_slice(),
            Box::default(),
            NonZeroU64::new(2).unwrap(),
        )
        .unwrap();
        assert_eq!(
            md_sys.run_until(&mut Play, Time::md(5_000), &mut md_sys.slot()),
            RunOutcome::Reached(Time::md(5_000))
        );
        assert_eq!(md_sys.work_ram()[0], md_ver);
        assert_eq!(
            u16::from_be_bytes([md_sys.work_ram()[2], md_sys.work_ram()[3]]),
            u16::from_be_bytes([md_ver, md_ver])
        );
        assert_ne!(
            &md_sys.work_ram()[4..8],
            b"SEGA",
            "plain MD must not expose CD BIOS at $400100"
        );
    }
}

fn z80_and_vdp_dma_rom() -> Vec<u8> {
    let mut z80 = Vec::new();
    let emit_bank = |out: &mut Vec<u8>, bank: u16| {
        out.extend_from_slice(&[0x21, 0x00, 0x60]);
        for bit in 0..9 {
            out.extend_from_slice(&[0x36, u8::from((bank >> bit) & 1 != 0)]);
        }
    };
    emit_bank(&mut z80, 0x080); // $400000
    // Attempt banked write to $8100 (read-only BIOS): LD A,$FF; LD ($8100),A
    z80.extend_from_slice(&[0x3E, 0xFF, 0x32, 0x00, 0x81]);
    for i in 0..4u8 {
        z80.extend_from_slice(&[0x3A, i, 0x81, 0x32, i, 0x01]);
    }
    for i in 0..4u8 {
        z80.extend_from_slice(&[0x3A, 0x70 + i, 0x80, 0x32, 4 + i, 0x01]);
    }
    emit_bank(&mut z80, 0x142); // $A10000
    z80.extend_from_slice(&[0x3A, 0x01, 0x80, 0x32, 0x08, 0x01]);
    z80.extend_from_slice(&[0x3E, 0x5A, 0x32, 0x09, 0x01, 0x76]);

    let mut main = Vec::new();
    move_w_imm(&mut main, 0xABCD, 0xA1_2006);
    move_w_imm(&mut main, 0x0100, 0xA1_1100);
    move_w_imm(&mut main, 0x0100, 0xA1_1200);
    main.extend_from_slice(&[0x08, 0x39, 0x00, 0x00, 0x00, 0xA1, 0x11, 0x00, 0x66, 0xF6]);
    let z80_len_m1 = u16::try_from(z80.len() - 1).unwrap();
    main.extend_from_slice(&[0x41, 0xF9, 0x00, 0x00, 0x04, 0x00]);
    main.extend_from_slice(&[0x43, 0xF9, 0x00, 0xA0, 0x00, 0x00]);
    main.extend_from_slice(&[0x30, 0x3C]);
    main.extend_from_slice(&z80_len_m1.to_be_bytes());
    main.extend_from_slice(&[0x12, 0xD8, 0x51, 0xC8, 0xFF, 0xFC]);
    move_w_imm(&mut main, 0x0000, 0xA1_1200);
    move_w_imm(&mut main, 0x0000, 0xA1_1100);
    move_w_imm(&mut main, 0x0100, 0xA1_1200);

    for word in [
        0x8114u16, 0x8F02, 0x9304, 0x9400, 0x9580, 0x9600, 0x9720, 0x4000, 0x0080, 0x9302, 0x9400,
        0x9538, 0x9600, 0x9720, 0x4010, 0x0080, 0x0000, 0x0000,
    ] {
        move_w_imm(&mut main, word, 0xC0_0004);
    }
    for i in 0..4u32 {
        move_w(&mut main, 0xC0_0000, 0xFF_0000 + i * 2);
    }
    move_w_imm(&mut main, 0x0010, 0xC0_0004);
    move_w_imm(&mut main, 0x0000, 0xC0_0004);
    for i in 0..2u32 {
        move_w(&mut main, 0xC0_0000, 0xFF_0008 + i * 2);
    }
    move_w_imm(&mut main, 0x4242, 0xFF_000C);
    main.extend_from_slice(&[0x60, 0xFE]);

    assert!(0x200 + main.len() <= 0x400);
    let mut rom = rom_with_code(&main);
    rom.resize(0x400 + z80.len(), 0);
    rom[0x400..0x400 + z80.len()].copy_from_slice(&z80);
    rom
}

#[test]
fn z80_banked_and_vdp_dma_reads_of_bios_vector_and_version() {
    let rom = z80_and_vdp_dma_rom();
    let bios = authored_bios(CdRegion::Usa, CdModel::Model1, CdBiosStatus::Candidate);
    let build = |id| {
        System::<MdCd>::power_on_mode1(
            mode1_config(Board::EARLY_NTSC, bios.clone(), 0, false),
            cartridge::Image::from_raw(rom.clone().into_boxed_slice()),
            Box::default(),
            &[],
            None,
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap()
    };

    let mut play = build(1);
    let mut exact = build(2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    reference.steps = NonZeroU32::MIN;

    for (idx, cut) in [Time::md(5_000), Time::md(18_000), Time::md(100_000)]
        .into_iter()
        .enumerate()
    {
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut reference, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            tests::digest(&mut play),
            tests::digest(&mut exact),
            "{cut:?}"
        );

        let mut restored = build(10 + idx as u64);
        let mut slot = play.slot();
        play.save(&mut slot).unwrap();
        restored.load(&mut slot).unwrap();
        assert_eq!(tests::digest(&mut play), tests::digest(&mut restored));
        play = restored;
    }

    assert_eq!(wram_u16(&play, 0x0C), 0x4242);
    assert_eq!(&play.work_ram()[0x00..0x04], b"SEGA");
    assert_eq!(&play.work_ram()[0x04..0x08], &[0xCA, 0xFE, 0xBA, 0xBE]);
    assert_eq!(wram_u16(&play, 0x08), 0x1234);
    assert_eq!(wram_u16(&play, 0x0A), 0xABCD);

    assert_eq!(play.sound_ram()[0x0109], 0x5A, "Z80 program completed");
    assert_eq!(&play.sound_ram()[0x0100..0x0104], b"SEGA");
    assert_eq!(&play.sound_ram()[0x0104..0x0108], &[0x12, 0x34, 0xAB, 0xCD]);
    assert_eq!(play.sound_ram()[0x0108], 0x80, "$A10001 bit 5 == 0 via Z80");
}

fn handshake_rom() -> Vec<u8> {
    // Sub 68000 program uploaded at PRG-RAM $000080:
    //   CLR.B $FF800F.L; wait CFM==$A5; status0 = cmd0 + $0111; CFS=$5A; BRA.S *
    let sub_prog: &[u8] = &[
        0x42, 0x39, 0x00, 0xFF, 0x80, 0x0F, 0x0C, 0x39, 0x00, 0xA5, 0x00, 0xFF, 0x80, 0x0E, 0x66,
        0xF6, 0x30, 0x39, 0x00, 0xFF, 0x80, 0x10, 0x06, 0x40, 0x01, 0x11, 0x33, 0xC0, 0x00, 0xFF,
        0x80, 0x20, 0x13, 0xFC, 0x00, 0x5A, 0x00, 0xFF, 0x80, 0x0F, 0x60, 0xFE,
    ];
    let mut main = Vec::new();
    main.extend_from_slice(&[0x08, 0x39, 0x00, 0x05, 0x00, 0xA1, 0x00, 0x01, 0x66, 0xFE]);
    main.extend_from_slice(&[
        0x0C, 0xB9, 0x53, 0x45, 0x47, 0x41, 0x00, 0x40, 0x01, 0x00, 0x66, 0xFE,
    ]);
    move_b_imm(&mut main, 0x02, 0xA1_2001);
    main.extend_from_slice(&[0x08, 0x39, 0x00, 0x01, 0x00, 0xA1, 0x20, 0x01, 0x67, 0xF6]);
    move_w_imm(&mut main, 0x0000, 0xA1_2002);
    move_l_imm(&mut main, 0x0007_FFF0, 0x42_0000);
    move_l_imm(&mut main, 0x0000_0080, 0x42_0004);
    let words_m1 = u16::try_from(sub_prog.len() / 2 - 1).unwrap();
    main.extend_from_slice(&[0x41, 0xF9, 0x00, 0x00, 0x04, 0x00]);
    main.extend_from_slice(&[0x43, 0xF9, 0x00, 0x42, 0x00, 0x80]);
    main.extend_from_slice(&[0x30, 0x3C]);
    main.extend_from_slice(&words_m1.to_be_bytes());
    main.extend_from_slice(&[0x32, 0xD8, 0x51, 0xC8, 0xFF, 0xFC]);
    // Release + second-reset Mode 1 handshake.
    move_b_imm(&mut main, 0x01, 0xA1_2001);
    main.extend_from_slice(&[0x08, 0x39, 0x00, 0x01, 0x00, 0xA1, 0x20, 0x01, 0x66, 0xF6]);
    move_b_imm(&mut main, 0x00, 0xA1_2001);
    main.extend_from_slice(&[0x08, 0x39, 0x00, 0x01, 0x00, 0xA1, 0x20, 0x01, 0x67, 0xF6]);
    move_b_imm(&mut main, 0x01, 0xA1_2001);
    main.extend_from_slice(&[0x08, 0x39, 0x00, 0x01, 0x00, 0xA1, 0x20, 0x01, 0x66, 0xF6]);
    // Mailbox exchange: cmd0=$1234, CFM=$A5 -> wait CFS==$5A -> status0==$1345.
    move_w_imm(&mut main, 0x1234, 0xA1_2010);
    move_b_imm(&mut main, 0xA5, 0xA1_200E);
    main.extend_from_slice(&[0x0C, 0x39, 0x00, 0x5A, 0x00, 0xA1, 0x20, 0x0F, 0x66, 0xF6]);
    move_w(&mut main, 0xA1_2020, 0xFF_0000);
    move_w_imm(&mut main, 0xCAFE, 0xFF_0002);
    main.extend_from_slice(&[0x60, 0xFE]);

    assert!(0x200 + main.len() <= 0x400);
    let mut rom = rom_with_code(&main);
    rom.resize(0x400 + sub_prog.len(), 0);
    rom[0x400..0x400 + sub_prog.len()].copy_from_slice(sub_prog);
    rom
}

fn assert_mailbox_trace(trace: &Trace) {
    // A word drives both lanes. CFM uses the upper byte on Main and
    // CFS the lower on Sub. A Sub byte read returns the selected lane.
    use top_bus::{Class, CycleKind, CycleStatus, Event, SourceId};
    for (master, address, written) in [
        (0, 0xa1_2010, 0x1234),
        (0, 0xa1_200e, 0xa5),
        (sub::SUB, 0xff_8020, 0x1345),
        (sub::SUB, 0xff_800f, 0x5a),
    ] {
        assert!(
            trace.0.iter().any(
                |(resource, event)| *resource == crate::Storage::CdRegisters as u16
                    && event.source == SourceId::Master(master)
                    && event.class == Class::Change
                    && event.addr == address
                    && event.written == written
                    && event.status == CycleStatus::Ok
            ),
            "missing mailbox write from {master} at {address:x}"
        );
    }
    for (addr, data) in [(0xff_800e, 0xa5), (0xff_8010, 0x1234)] {
        assert!(trace.1.iter().any(|event| matches!(event,
        Event::Cycle { addr: a, kind: CycleKind::Read, data: d, status: CycleStatus::Ok, .. } if (*a, *d) == (addr, data)
    )), "missing Sub mailbox read at {addr:x}");
    }
}

#[test]
fn authored_upload_release_second_reset_handshake_ntsc_and_pal() {
    let rom = handshake_rom();
    for (pal, region, phase) in [
        (false, CdRegion::Usa, 0u64),
        (false, CdRegion::Usa, 113u64),
        (true, CdRegion::Europe, 0u64),
        (true, CdRegion::Europe, 777_777u64),
    ] {
        let board = Board {
            pal,
            ..Board::EARLY_NTSC
        };
        let bios = authored_bios(region, CdModel::Model1, CdBiosStatus::Candidate);
        let build = |id| {
            System::<MdCd>::power_on_mode1(
                mode1_config(board, bios.clone(), phase, false),
                cartridge::Image::from_raw(rom.clone().into_boxed_slice()),
                Box::default(),
                &[],
                None,
                NonZeroU64::new(id).unwrap(),
            )
            .unwrap()
        };

        let mut play = build(1);
        let mut exact = build(2);
        let mut whole = build(3);
        let mut reference = Inspect::trace(Trace::default(), TableKind::Exact);
        reference.steps = NonZeroU32::MIN;
        let (mut video, mut audio) = (Picture::default(), Audio::default());
        let (mut exp_video, mut exp_audio) = (Picture::default(), Audio::default());

        for (i, cut) in [
            Time::md(500),
            cd(901),
            Time::md(7_000),
            cd(4_501),
            Time::md(55_000),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                play.run_cd_with_sinks(&mut Play, cut, &mut play.slot(), &mut video, &mut audio),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                exact.run_cd_with_sinks(
                    &mut reference,
                    cut,
                    &mut exact.slot(),
                    &mut exp_video,
                    &mut exp_audio,
                ),
                RunOutcome::Reached(cut)
            );
            assert_eq!(video, exp_video, "pal={pal} phase={phase} cut={cut:?}");
            assert_eq!(audio, exp_audio, "pal={pal} phase={phase} cut={cut:?}");

            let mut fresh = build(10 + i as u64);
            let mut scratch = fresh.state_scratch();
            let mut pos = vec![0; fresh.cd_positional_len()];
            play.encode_cd(&mut pos, &mut scratch).unwrap();
            fresh.decode_cd(&pos, &mut scratch).unwrap();
            assert_eq!(tests::digest(&mut play), tests::digest(&mut fresh));
            play = fresh;
        }

        assert_mailbox_trace(&reference.obs);

        let end = play.cut();
        let (mut v, mut a) = (Picture::default(), Audio::default());
        assert_eq!(
            whole.run_cd_with_sinks(&mut Play, end, &mut whole.slot(), &mut v, &mut a),
            RunOutcome::Reached(end)
        );
        assert_eq!(v, video, "pal={pal} phase={phase}");
        assert_eq!(a, audio, "pal={pal} phase={phase}");
        assert_eq!(wram_u16(&play, 0x02), 0xCAFE, "pal={pal} phase={phase}");
        assert_eq!(wram_u16(&play, 0x00), 0x1345, "pal={pal} phase={phase}");
        assert_eq!(wram_u16(&whole, 0x02), 0xCAFE, "pal={pal} phase={phase}");
        assert_eq!(wram_u16(&whole, 0x00), 0x1345, "pal={pal} phase={phase}");
        assert_eq!(wram_u16(&exact, 0x02), 0xCAFE, "pal={pal} phase={phase}");
        assert_eq!(wram_u16(&exact, 0x00), 0x1345, "pal={pal} phase={phase}");
        assert!(!v.0.is_empty() && !a.0.is_empty());
    }
}

fn sram_cart_rom() -> Vec<u8> {
    let mut code = Vec::new();
    move_b_imm(&mut code, 0x01, 0xA1_30F1);
    code.extend_from_slice(&[0x10, 0x39, 0x00, 0x20, 0x00, 0x01]);
    code.extend_from_slice(&[0x52, 0x00]);
    code.extend_from_slice(&[0x13, 0xC0, 0x00, 0x20, 0x00, 0x01]);
    code.extend_from_slice(&[0x13, 0xC0, 0x00, 0xFF, 0x00, 0x00]);
    move_b(&mut code, 0xA1_0001, 0xFF_0001);
    move_l(&mut code, 0x40_0100, 0xFF_0004);
    code.extend_from_slice(&[0x60, 0xFE]);

    let mut rom = rom_with_code(&code);
    rom[0x1B0..0x1BC].copy_from_slice(&[
        b'R', b'A', 0xF8, 0x20, 0x00, 0x20, 0x00, 0x01, 0x00, 0x20, 0x3F, 0xFF,
    ]);
    rom
}

#[test]
fn sram_wrong_length_rejected_with_cd() {
    let sram_rom = sram_cart_rom();
    let bios = authored_bios(CdRegion::Usa, CdModel::Model1, CdBiosStatus::Candidate);
    assert_eq!(
        System::<MdCd>::load_mode1(
            mode1_config(Board::EARLY_NTSC, bios, 0, false),
            &sram_rom,
            cartridge::Format::Raw,
            Box::default(),
            &[],
            Some(&[1, 2, 3]),
            NonZeroU64::new(1).unwrap(),
        )
        .err(),
        Some(CdLoadError::Md(MdLoadError::Cartridge(
            cartridge::CartError::SaveLength
        )))
    );
}

#[test]
fn sram_roundtrip_and_repeated_warm_reset_with_cd() {
    let sram_rom = sram_cart_rom();
    let bios = authored_bios(CdRegion::Usa, CdModel::Model1, CdBiosStatus::Candidate);
    let mut initial_save = vec![0u8; 0x2000];
    initial_save[0] = 0x41;
    let build_sram = |id, save: &[u8]| {
        System::<MdCd>::load_mode1(
            mode1_config(Board::EARLY_NTSC, bios.clone(), 0, false),
            &sram_rom,
            cartridge::Format::Raw,
            Box::default(),
            &[],
            Some(save),
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap()
    };

    let mut play = build_sram(1, &initial_save);
    let mut exact = build_sram(2, &initial_save);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    reference.steps = NonZeroU32::MIN;

    let plain_md = System::<crate::Md>::load_image(
        Board::EARLY_NTSC,
        &sram_rom,
        cartridge::Format::Raw,
        Box::default(),
        &[],
        MdOptions::default(),
        NonZeroU64::new(99).unwrap(),
    )
    .unwrap();
    assert_eq!(play.content_hash(), plain_md.content_hash());
    assert_eq!(play.cartridge_board(), plain_md.cartridge_board().unwrap());

    assert_eq!(
        play.run_until(&mut Play, Time::md(5_000), &mut play.slot()),
        RunOutcome::Reached(Time::md(5_000))
    );
    assert_eq!(
        exact.run_until(&mut reference, Time::md(5_000), &mut exact.slot()),
        RunOutcome::Reached(Time::md(5_000))
    );
    assert_eq!(tests::digest(&mut play), tests::digest(&mut exact));
    assert_eq!(play.export_save()[0], 0x42);

    play.submit_soft_reset(Time::md(6_000)).unwrap();
    exact.submit_soft_reset(Time::md(6_000)).unwrap();
    play.submit_soft_reset(Time::md(16_000)).unwrap();
    exact.submit_soft_reset(Time::md(16_000)).unwrap();
    for (i, cut) in [
        Time::md(6_500),
        Time::md(12_000),
        Time::md(17_000),
        Time::md(26_000),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut reference, cut, &mut exact.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(play.export_save()[0], exact.export_save()[0], "{cut:?}");

        let mut restored = build_sram(20 + i as u64, &initial_save);
        let mut tools = restored.cd_file_tools().unwrap();
        let mut buf = vec![0; tools.size_bound()];
        let used = play.save_cd_file(&mut buf, &mut tools).unwrap();
        restored.load_cd_file(&buf[..used], &mut tools).unwrap();
        assert_eq!(tests::digest(&mut play), tests::digest(&mut restored));
        play = restored;
    }
    assert_eq!(play.export_save()[0], 0x44);
    assert_eq!(
        play.work_ram()[1],
        0x80,
        "$A10001 bit 5 stays 0 after warm resets"
    );
    assert_eq!(wram_u32(&play, 4), u32::from_be_bytes(*b"SEGA"));

    let saved = play.export_save().to_vec();
    let mut cold = build_sram(30, &saved);
    assert_eq!(
        cold.run_until(&mut Play, Time::md(5_000), &mut cold.slot()),
        RunOutcome::Reached(Time::md(5_000))
    );
    assert_eq!(cold.export_save()[0], 0x45);
}

#[test]
fn large_ssf_mapper_and_independent_tmss_work_with_cd() {
    let bios = authored_bios(CdRegion::Usa, CdModel::Model1, CdBiosStatus::Candidate);

    // 1. Large (>4 MiB) SSF cartridge works with Mode 1 CD attached (no 4 MiB cap).
    let mut ssf_code = Vec::new();
    move_b_imm(&mut ssf_code, 10, 0xA1_30F3); // bank 1 ($080000) -> page 10 ($500000)
    move_w(&mut ssf_code, 0x08_0000, 0xFF_0000);
    move_l(&mut ssf_code, 0x40_0100, 0xFF_0004);
    move_b(&mut ssf_code, 0xA1_0001, 0xFF_0008);
    ssf_code.extend_from_slice(&[0x60, 0xFE]);

    let mut ssf_rom = vec![0u8; 6 * 1024 * 1024];
    ssf_rom[..8].copy_from_slice(&[0x00, 0xFF, 0xFF, 0xF0, 0x00, 0x00, 0x02, 0x00]);
    ssf_rom[0x100..0x110].copy_from_slice(b"SEGA SSF        ");
    ssf_rom[0x200..0x200 + ssf_code.len()].copy_from_slice(&ssf_code);
    ssf_rom[0x50_0000..0x50_0002].copy_from_slice(&0x9A8Bu16.to_be_bytes());
    let mut ssf_sys = System::<MdCd>::load_mode1(
        mode1_config(Board::EARLY_NTSC, bios.clone(), 0, false),
        &ssf_rom,
        cartridge::Format::Raw,
        Box::default(),
        &[],
        None,
        NonZeroU64::new(40).unwrap(),
    )
    .unwrap();
    assert_eq!(ssf_sys.cartridge_board().mapper, cartridge::Mapper::Ssf);
    assert_eq!(
        ssf_sys.run_until(&mut Play, Time::md(5_000), &mut ssf_sys.slot()),
        RunOutcome::Reached(Time::md(5_000))
    );
    assert_eq!(wram_u16(&ssf_sys, 0x00), 0x9A8B);
    assert_eq!(wram_u32(&ssf_sys, 0x04), u32::from_be_bytes(*b"SEGA"));
    assert_eq!(ssf_sys.work_ram()[0x08], 0x80);

    // 2. Independent TMSS selection with Mode 1 CD attached.
    let mut tmss_rom = vec![0u8; 2048];
    tmss_rom[..8].copy_from_slice(&[0x00, 0xFF, 0xFF, 0xF0, 0x00, 0x00, 0x00, 0x20]);
    let mut tmss_prog = Vec::new();
    move_l_imm(&mut tmss_prog, u32::from_be_bytes(*b"SEGA"), 0xA1_4000);
    move_w_imm(&mut tmss_prog, 0x1122, 0xFF_000A);
    move_l_imm(&mut tmss_prog, 0x13FC_0001, 0xFF_1000);
    move_l_imm(&mut tmss_prog, 0x00A1_4101, 0xFF_1004);
    move_l_imm(&mut tmss_prog, 0x4EF9_0000, 0xFF_1008);
    move_w_imm(&mut tmss_prog, 0x0200, 0xFF_100C);
    tmss_prog.extend_from_slice(&[0x4E, 0xF9, 0x00, 0xFF, 0x10, 0x00]);
    tmss_rom[0x20..0x20 + tmss_prog.len()].copy_from_slice(&tmss_prog);

    let mut tmss_board = Board::EARLY_NTSC;
    let tmss_rom = tmss_board.select_tmss(true, tmss_rom.into_boxed_slice());
    let mut tmss_code = Vec::new();
    move_b(&mut tmss_code, 0xA1_0001, 0xFF_0000);
    move_l(&mut tmss_code, 0x40_0100, 0xFF_0004);
    move_w_imm(&mut tmss_code, 0x55AA, 0xFF_0008);
    tmss_code.extend_from_slice(&[0x60, 0xFE]);

    let tmss_cart = rom_with_code(&tmss_code);
    let mut tmss_sys = System::<MdCd>::load_mode1(
        mode1_config(tmss_board, bios, 0, false),
        &tmss_cart,
        cartridge::Format::Raw,
        tmss_rom,
        &[],
        None,
        NonZeroU64::new(50).unwrap(),
    )
    .unwrap();
    assert_eq!(
        tmss_sys.run_until(&mut Play, Time::md(10_000), &mut tmss_sys.slot()),
        RunOutcome::Reached(Time::md(10_000))
    );
    assert_eq!(wram_u16(&tmss_sys, 0x0A), 0x1122, "TMSS ROM ran first");
    assert_eq!(
        wram_u16(&tmss_sys, 0x08),
        0x55AA,
        "cartridge ran after handoff"
    );
    assert_eq!(
        tmss_sys.work_ram()[0],
        0x81,
        "TMSS version=1 + CD bit 5 == 0"
    );
    assert_eq!(wram_u32(&tmss_sys, 4), u32::from_be_bytes(*b"SEGA"));
}

#[test]
fn oversized_linear_and_flatmap_conflicts_rejected_explicitly() {
    let bios = authored_bios(CdRegion::Usa, CdModel::Model1, CdBiosStatus::Candidate);
    let ms = crate::cartridge_ticks_per_ms(false);

    // Auto-selected Flatmap64 (6 MiB ROM with rom_end == $7FFFFF, no RA) must fail explicitly.
    let mut flatmap_rom = vec![0u8; 6 * 1024 * 1024];
    flatmap_rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    flatmap_rom[0x1A0..0x1A8].copy_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x7F, 0xFF, 0xFF]);
    assert_eq!(
        System::<MdCd>::power_on_mode1(
            mode1_config(Board::EARLY_NTSC, bios.clone(), 0, false),
            cartridge::Image::from_raw(flatmap_rom.into_boxed_slice()),
            Box::default(),
            &[],
            None,
            NonZeroU64::new(1).unwrap(),
        )
        .err(),
        Some(CdLoadError::CartridgeConflict(
            CdCartridgeConflict::Flatmap64
        ))
    );

    // Oversized explicit linear ROM (>4 MiB) is rejected rather than truncated/shadowing CD.
    let oversized_linear = vec![0u8; 5 * 1024 * 1024];
    assert_eq!(
        System::<MdCd>::power_on_mode1(
            Mode1Config {
                options: MdOptions {
                    cartridge_board: Some(cartridge::Board::linear(ms)),
                    ..MdOptions::default()
                },
                ..mode1_config(Board::EARLY_NTSC, bios, 0, false)
            },
            cartridge::Image::from_raw(oversized_linear.into_boxed_slice()),
            Box::default(),
            &[],
            None,
            NonZeroU64::new(2).unwrap(),
        )
        .err(),
        Some(CdLoadError::Md(MdLoadError::Cartridge(
            cartridge::CartError::ImageTooLarge {
                bytes: 5 * 1024 * 1024,
                capacity: 0x40_0000,
            }
        )))
    );
}

fn assert_cartridge_conflict(board_cfg: cartridge::Board, expected: CdCartridgeConflict) {
    let bios = authored_bios(CdRegion::Usa, CdModel::Model1, CdBiosStatus::Candidate);
    let small_rom = vec![0u8; 0x400];
    assert_eq!(check_cartridge_conflict(board_cfg), Err(expected));
    assert_eq!(
        System::<MdCd>::power_on_mode1(
            Mode1Config {
                options: MdOptions {
                    cartridge_board: Some(board_cfg),
                    ..MdOptions::default()
                },
                ..mode1_config(Board::EARLY_NTSC, bios, 0, false)
            },
            cartridge::Image::from_raw(small_rom.into_boxed_slice()),
            Box::default(),
            &[],
            None,
            NonZeroU64::new(3).unwrap(),
        )
        .err(),
        Some(CdLoadError::CartridgeConflict(expected))
    );
}

#[test]
fn explicit_mapper_expansion_overlaps_rejected() {
    let ms = crate::cartridge_ticks_per_ms(false);
    let mapper_cases = [
        (cartridge::Mapper::Flatmap64, CdCartridgeConflict::Flatmap64),
        (
            cartridge::Mapper::EverDriveCdRam128,
            CdCartridgeConflict::CdBackupCart,
        ),
        (
            cartridge::Mapper::EverDriveCdRam256,
            CdCartridgeConflict::CdBackupCart,
        ),
        (
            cartridge::Mapper::RealtecPins,
            CdCartridgeConflict::RealtecExpansionRegisters,
        ),
        (
            cartridge::Mapper::RealtecSpan,
            CdCartridgeConflict::RealtecExpansionRegisters,
        ),
        (
            cartridge::Mapper::EverDrivePro,
            CdCartridgeConflict::ApertureSwapMapper,
        ),
    ];
    for (mapper, expected) in mapper_cases {
        assert_cartridge_conflict(
            cartridge::Board {
                mapper,
                ..cartridge::Board::linear(ms)
            },
            expected,
        );
    }
}

#[test]
fn explicit_save_and_flash_expansion_overlaps_rejected() {
    let ms = crate::cartridge_ticks_per_ms(false);
    let flash_cfg = |aperture, upper_rom| cartridge::Board {
        save: cartridge::Save::Flash(cartridge::Flash {
            bytes: 0x80_0000,
            aperture,
            upper_rom,
            unlock: [0x555, 0x2AA],
            query_address: 0x55,
            autoselect: &[],
            query: &[],
            sectors: &SECTORS_8M,
            save_start: 0x3F_0000,
            save_end: 0x3F_FFFF,
            bank: None,
        }),
        ..cartridge::Board::linear(ms)
    };
    assert_cartridge_conflict(
        cartridge::Board {
            save: cartridge::Save::Parallel(cartridge::ParallelSave {
                start: 0x40_0001,
                end: 0x40_3FFF,
                lane: cartridge::Lane::Odd,
                bytes: 0x2000,
                gate: cartridge::SaveGate::Always,
                kind: cartridge::ParallelKind::Sram,
                retained: true,
                other_lane_rom: false,
            }),
            ..cartridge::Board::linear(ms)
        },
        CdCartridgeConflict::SaveInExpansionWindow {
            start: 0x40_0001,
            end: 0x40_3FFF,
        },
    );
    assert_cartridge_conflict(
        flash_cfg(0x40_0000, true),
        CdCartridgeConflict::FlashInExpansionWindow {
            aperture: 0x40_0000,
            upper_rom: true,
        },
    );
    assert_cartridge_conflict(
        flash_cfg(0x60_0000, false),
        CdCartridgeConflict::FlashInExpansionWindow {
            aperture: 0x60_0000,
            upper_rom: false,
        },
    );
}

#[test]
fn wrong_bios_construction_rejected() {
    for bad_len in [0usize, 65_536, CD_BIOS_LEN - 1, CD_BIOS_LEN + 1] {
        assert_eq!(
            CdBios::new(
                vec![0u8; bad_len].into_boxed_slice(),
                CdRegion::Usa,
                CdModel::Model1,
                CdBiosStatus::Candidate,
            ),
            Err(CdBiosError::InvalidLength {
                actual: bad_len,
                expected: CD_BIOS_LEN,
            })
        );
    }
    let good = authored_bios(CdRegion::Usa, CdModel::Model1, CdBiosStatus::Verified);
    let mut bad_id = good.identity();
    bad_id.sha256[0] ^= 1;
    assert!(matches!(
        CdBios::with_identity(good.bytes().to_vec().into_boxed_slice(), bad_id),
        Err(CdBiosError::HashMismatch { .. })
    ));

    let rom = rom_with_code(&[0x60, 0xFE]);
    let eu_bios = authored_bios(CdRegion::Europe, CdModel::Model1, CdBiosStatus::Verified);
    assert_eq!(
        System::<MdCd>::power_on_mode1(
            mode1_config(Board::EARLY_NTSC, eu_bios.clone(), 0, false),
            cartridge::Image::from_raw(rom.clone().into_boxed_slice()),
            Box::default(),
            &[],
            None,
            NonZeroU64::new(1).unwrap(),
        )
        .err(),
        Some(CdLoadError::BiosRegionMismatch {
            board: Some(CdRegion::Usa),
            bios: CdRegion::Europe,
        })
    );
    let dom_pal = Board {
        overseas: false,
        pal: true,
        ..Board::EARLY_NTSC
    };
    assert_eq!(
        System::<MdCd>::power_on_mode1(
            mode1_config(dom_pal, eu_bios, 0, false),
            cartridge::Image::from_raw(rom.into_boxed_slice()),
            Box::default(),
            &[],
            None,
            NonZeroU64::new(2).unwrap(),
        )
        .err(),
        Some(CdLoadError::BiosRegionMismatch {
            board: None,
            bios: CdRegion::Europe,
        })
    );
}

#[test]
fn wrong_bios_savestate_identity_rejected_without_mutation() {
    let rom = rom_with_code(&[0x60, 0xFE]);
    let good = authored_bios(CdRegion::Usa, CdModel::Model1, CdBiosStatus::Verified);
    let make = |bios: CdBios, options: MdOptions, strict: bool, id: u64| {
        System::<MdCd>::power_on_mode1(
            Mode1Config {
                options,
                ..mode1_config(Board::EARLY_NTSC, bios, 0, strict)
            },
            cartridge::Image::from_raw(rom.clone().into_boxed_slice()),
            Box::default(),
            &[],
            None,
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap()
    };

    let mut source = make(good.clone(), MdOptions::default(), false, 10);
    assert_eq!(
        source.run_until(&mut Play, Time::md(2_100), &mut source.slot()),
        RunOutcome::Reached(Time::md(2_100))
    );
    let mut slot = source.slot();
    source.save(&mut slot).unwrap();
    let mut scratch = source.state_scratch();
    let mut pos = vec![0; source.cd_positional_len()];
    source.encode_cd(&mut pos, &mut scratch).unwrap();
    let mut src_tools = source.cd_file_tools().unwrap();
    let mut file_buf = vec![0; src_tools.size_bound()];
    let file_len = source.save_cd_file(&mut file_buf, &mut src_tools).unwrap();

    let mut flipped_bytes = good.bytes().to_vec();
    flipped_bytes[0x1234] ^= 0x01;
    let flipped_bios = CdBios::new(
        flipped_bytes.into_boxed_slice(),
        CdRegion::Usa,
        CdModel::Model1,
        CdBiosStatus::Verified,
    )
    .unwrap();
    let model2_bios = authored_bios(CdRegion::Usa, CdModel::Model2, CdBiosStatus::Verified);
    let candidate_bios = authored_bios(CdRegion::Usa, CdModel::Model1, CdBiosStatus::Candidate);

    // L6: catalog metadata cannot invalidate a machine using identical bytes.
    for bios in [model2_bios, candidate_bios] {
        let mut target = make(bios, MdOptions::default(), false, 12);
        assert_eq!(
            target.configuration_fingerprint(),
            source.configuration_fingerprint()
        );
        let mut tools = target.cd_file_tools().unwrap();
        target
            .load_cd_file(&file_buf[..file_len], &mut tools)
            .unwrap();
        assert_eq!(target.cut(), source.cut());
    }

    let wrong_targets = vec![
        make(flipped_bios, MdOptions::default(), false, 11),
        make(good.clone(), MdOptions::default(), true, 14),
        make(
            good,
            MdOptions {
                strict_video: true,
                ..MdOptions::default()
            },
            false,
            15,
        ),
    ];

    for mut target in wrong_targets {
        assert_eq!(
            target.run_until(&mut Play, Time::md(420), &mut target.slot()),
            RunOutcome::Reached(Time::md(420))
        );
        let before_cut = target.cut();
        let before_hash = tests::digest(&mut target);

        assert!(target.load(&mut slot).is_err());
        assert_eq!(target.cut(), before_cut);
        assert_eq!(tests::digest(&mut target), before_hash);

        let mut target_scratch = target.state_scratch();
        assert!(target.decode_cd(&pos, &mut target_scratch).is_err());
        assert_eq!(target.cut(), before_cut);
        assert_eq!(tests::digest(&mut target), before_hash);

        let mut target_tools = target.cd_file_tools().unwrap();
        assert!(
            target
                .load_cd_file(&file_buf[..file_len], &mut target_tools)
                .is_err()
        );
        assert_eq!(target.cut(), before_cut);
        assert_eq!(tests::digest(&mut target), before_hash);
    }
}

#[test]
fn topsound_mode1_cartridge_matches_pcm_writes_and_audio() {
    use top_music::{Expansion, compiler, rom};
    use top_sound_rig::{MdWrite, expansion::PcmWrite};

    let song = crate::topsound_expansion::music(Expansion::MegaCd);
    let compiled = compiler::compile(&song, 0, compiler::Options::default()).unwrap();
    let rom = rom::export(&song, 0, None).unwrap();

    let mut core = System::<MdCd>::power_on_mode1(
        mode1_config(
            Board::EARLY_NTSC,
            authored_bios(CdRegion::Usa, CdModel::Model1, CdBiosStatus::Candidate),
            0,
            false,
        ),
        cartridge::Image::from_raw(rom.into_boxed_slice()),
        Box::default(),
        &[],
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    core.machine.sys.md.set_audio_mix(top_audio::MdAudioMix {
        fm_percent: 0,
        psg_percent: 0,
        ..top_audio::MdAudioMix::VA3
    });
    let end = Time::md(14_000_000);
    let mut trace = Inspect::trace(MusicTrace::default(), TableKind::Exact);
    let mut audio = Audio::default();
    assert_eq!(
        core.run_cd_with_sinks(&mut trace, end, &mut core.slot(), &mut (), &mut audio),
        RunOutcome::Reached(end)
    );
    let (marker, writes) = topsound_pcm_trace(&trace.obs.0);
    let epoch = top_time::Epoch::NTSC_CD;
    let expected: Vec<_> = compiled
        .events
        .as_slice()
        .iter()
        .filter_map(|event| {
            if let MdWrite::Pcm(write) = event.write {
                Some((event.tick, write))
            } else {
                None
            }
        })
        .collect();
    // Discard the Sub program's initial enable and mute. Compare sample and
    // register writes with the compiled stream, with a separate startup epoch.
    let actual: Vec<_> = writes
        .iter()
        .copied()
        .filter(|(at, write)| {
            matches!(write, PcmWrite::Wave { .. })
                || *at >= marker
                    && epoch.md_ceiling(*at) < epoch.md_ceiling(marker) + compiled.driver.end_time()
        })
        .collect();
    assert_eq!(actual.len(), expected.len());
    for ((edge, actual), (tick, expected)) in actual.into_iter().zip(expected) {
        assert_eq!(actual, expected);
        if matches!(actual, PcmWrite::Register { .. }) {
            let at = epoch.md_ceiling(edge) - epoch.md_ceiling(marker);
            assert!(at.abs_diff(tick) <= 2048, "tick {tick}, observed {at}");
        }
    }

    let mut feed = top_sound_rig::expansion::PcmFeed::new(false, 0);
    let mut writes = writes.into_iter().peekable();
    assert!(audio.0.iter().any(|&(_, frame)| frame != [0; 2]));
    for (index, frame) in audio.0 {
        let grid = top_sound_rig::sample_tick(index, false);
        while writes
            .peek()
            .is_some_and(|&(edge, _)| epoch.md_ceiling(edge) <= grid)
        {
            let (edge, write) = writes.next().unwrap();
            feed.write(edge, write);
        }
        assert_eq!(
            top_audio::MdMixer::mix_expansion([0; 2], feed.sample(grid)),
            frame,
            "frame {index}"
        );
    }
}

#[test]
#[allow(clippy::too_many_lines)] // One staged cartridge capture and replay comparison.
fn topsound_mode1_looping_cartridge_replays_loop_field() {
    use top_music::{Expansion, compiler, rom};
    use top_sound_rig::{MdWrite, expansion::PcmWrite};

    let song = crate::topsound_expansion::music_looping(Expansion::MegaCd);
    let compiled = compiler::compile(&song, 0, compiler::Options::default()).unwrap();
    let field_ticks = song.render_profile.field_ticks();
    let loop_field = compiled.driver.loop_tick().expect("looping fixture");
    assert!(loop_field > 0, "loop starts after the intro pass");
    let loop_start = loop_field as u64 * field_ticks;
    let end_time = compiled.driver.end_time();
    let loop_duration = end_time - loop_start;
    assert!(loop_duration > 0);
    let rom_image = rom::export(&song, 0, None).unwrap();

    let mut core = System::<MdCd>::power_on_mode1(
        mode1_config(
            Board::EARLY_NTSC,
            authored_bios(CdRegion::Usa, CdModel::Model1, CdBiosStatus::Candidate),
            0,
            false,
        ),
        cartridge::Image::from_raw(rom_image.into_boxed_slice()),
        Box::default(),
        &[],
        None,
        NonZeroU64::MIN,
    )
    .unwrap();
    core.machine.sys.md.set_audio_mix(top_audio::MdAudioMix {
        fm_percent: 0,
        psg_percent: 0,
        ..top_audio::MdAudioMix::VA3
    });
    // Past the first pass plus one full replay of the loop segment.
    let end = Time::md(14_000_000 + end_time + loop_duration);
    let mut trace = Inspect::trace(MusicTrace::default(), TableKind::Exact);
    let mut audio = Audio::default();
    assert_eq!(
        core.run_cd_with_sinks(&mut trace, end, &mut core.slot(), &mut (), &mut audio),
        RunOutcome::Reached(end)
    );
    let (marker, writes) = topsound_pcm_trace(&trace.obs.0);
    let epoch = top_time::Epoch::NTSC_CD;
    let compiled_pcm: Vec<_> = compiled
        .events
        .as_slice()
        .iter()
        .filter_map(|event| {
            if let MdWrite::Pcm(write) = event.write {
                Some((event.tick, write))
            } else {
                None
            }
        })
        .collect();
    let compiled_registers: Vec<_> = compiled_pcm
        .iter()
        .filter(|(_, write)| matches!(write, PcmWrite::Register { .. }))
        .copied()
        .collect();
    let loop_registers: Vec<_> = compiled_registers
        .iter()
        .filter(|(tick, _)| *tick >= loop_start)
        .map(|&(_, write)| write)
        .collect();
    let intro_prefix: Vec<_> = compiled_registers
        .iter()
        .take(loop_registers.len())
        .map(|&(_, write)| write)
        .collect();
    assert!(
        !loop_registers.is_empty(),
        "loop segment must emit registers"
    );
    assert_ne!(
        intro_prefix, loop_registers,
        "loop segment must differ from intro so jumping to field 0 cannot pass"
    );
    // The Sub player must replay the loop segment's register writes after
    // the last field's `next` pointer jumps back to the loop field.
    let mut expected_registers = compiled_registers.clone();
    expected_registers.extend(
        compiled_registers
            .iter()
            .filter(|(tick, _)| *tick >= loop_start)
            .map(|&(tick, write)| (tick + loop_duration, write)),
    );

    let actual_waves: Vec<_> = writes
        .iter()
        .copied()
        .filter(|(_, write)| matches!(write, PcmWrite::Wave { .. }))
        .collect();
    let expected_waves: Vec<_> = compiled_pcm
        .iter()
        .filter(|(_, write)| matches!(write, PcmWrite::Wave { .. }))
        .copied()
        .collect();
    assert_eq!(
        actual_waves.len(),
        expected_waves.len(),
        "wave loads run once"
    );
    for ((_, actual), (_, expected)) in actual_waves.into_iter().zip(expected_waves) {
        assert_eq!(actual, expected);
    }

    let actual_registers: Vec<_> = writes
        .iter()
        .copied()
        .filter(|(at, write)| {
            matches!(write, PcmWrite::Register { .. })
                && *at >= marker
                && epoch.md_ceiling(*at)
                    < epoch.md_ceiling(marker) + end_time + loop_duration + field_ticks
        })
        .collect();
    assert!(
        actual_registers.len() > compiled_registers.len(),
        "player stopped after one pass: {} register writes",
        actual_registers.len()
    );
    assert!(
        actual_registers.len() >= expected_registers.len(),
        "loop segment replayed {} of {} writes",
        actual_registers.len(),
        expected_registers.len()
    );
    for (index, ((edge, actual), (tick, expected))) in
        actual_registers.iter().zip(&expected_registers).enumerate()
    {
        assert_eq!(actual, expected, "register write {index}");
        let at = epoch.md_ceiling(*edge) - epoch.md_ceiling(marker);
        assert!(
            at.abs_diff(*tick) <= 2048,
            "write {index}: tick {tick}, observed {at}"
        );
    }

    let mut feed = top_sound_rig::expansion::PcmFeed::new(false, 0);
    let mut writes = writes.into_iter().peekable();
    assert!(audio.0.iter().any(|&(_, frame)| frame != [0; 2]));
    for (index, frame) in audio.0 {
        let grid = top_sound_rig::sample_tick(index, false);
        while writes
            .peek()
            .is_some_and(|&(edge, _)| epoch.md_ceiling(edge) <= grid)
        {
            let (edge, write) = writes.next().unwrap();
            feed.write(edge, write);
        }
        assert_eq!(
            top_audio::MdMixer::mix_expansion([0; 2], feed.sample(grid)),
            frame,
            "frame {index}"
        );
    }
}

#[derive(Default)]
struct MusicTrace(Vec<top_bus::Apply>);

impl crate::Rewind for MusicTrace {
    type Mark = usize;

    fn mark(&mut self) -> usize {
        self.0.len()
    }

    fn rewind(&mut self, mark: &usize) {
        self.0.truncate(*mark);
    }
}

impl crate::Observer for MusicTrace {
    const ENABLED: bool = true;
    type Reason = core::convert::Infallible;

    fn event(&mut self, _: u8, _: &top_bus::Event) {}

    fn apply(&mut self, _: u16, event: &top_bus::Apply) {
        if event.source == top_bus::SourceId::Master(sub::SUB)
            && event.class == top_bus::Class::Change
            && matches!(event.addr, 0x7_fff0 | 0xff_0001..=0xff_3fff)
        {
            self.0.push(*event);
        }
    }

    fn probe(&mut self, _: &top_bus::ProbeEvent, _: bool) -> top_bus::Flow<Self::Reason> {
        top_bus::Flow::Continue
    }
}

fn topsound_pcm_trace(
    events: &[top_bus::Apply],
) -> (u64, Vec<(u64, top_sound_rig::expansion::PcmWrite)>) {
    use top_sound_rig::expansion::PcmWrite;
    let mut marker = None;
    let mut bank = 0;
    let mut writes = Vec::new();
    for &top_bus::Apply {
        addr, at, written, ..
    } in events
    {
        let effect = at.edge;
        let value = written.to_le_bytes()[0];
        let write = match addr {
            0x7_fff0 => {
                marker.get_or_insert(effect);
                continue;
            }
            0xff_0001..=0xff_0011 if addr & 1 != 0 => {
                let reg = u8::try_from((addr - 0xff_0001) / 2).unwrap();
                if reg == 7 && value & 0x40 == 0 {
                    bank = u16::from(value & 15);
                }
                PcmWrite::Register { reg, value }
            }
            0xff_2001..=0xff_3fff if addr & 1 != 0 => {
                let address = (bank << 12) | u16::try_from((addr - 0xff_2001) / 2).unwrap();
                PcmWrite::Wave { address, value }
            }
            _ => continue,
        };
        writes.push((effect, write));
    }
    (marker.expect("Sub CPU reached its field marker"), writes)
}
