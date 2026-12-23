// SPDX-License-Identifier: MPL-2.0
extern crate std;

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::av::{
    Aperture, FieldInfo, FieldWriter, Parity, PixelCode, SourceId, SourceLine, SourceSpan,
};
use top_cart::nes::board::ciram_index;
use top_ppu::{
    DotClass, NesVideoEvidence, PpuRevision, carrier_phase_at_dot, encode_pixel_code, nesv_digest,
};
use top_time::{NesTimebase, NesTimingProfile, Time};

use super::{
    Core1Snapshot, Mirroring, Nes, NesBoardTrait, NesConfig, NesConsoleProfile, NesFrameWorkspace,
    ppu_regs::PpuRegs,
};
use super::{prelude::*, tests::tamper};
use crate::{Play, RunOutcome, System};

const INSTANCE: NonZeroU64 = NonZeroU64::MIN;

/// Build a synthetic 16 KiB NROM-128 iNES 1.0 image with 8 KiB CHR-ROM.
/// Zero copyrighted bytes.
fn make_ppu_rom(code_at_c000: &[u8], chr_init: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let mut prg = vec![0xea_u8; 16_384];
    prg[..code_at_c000.len()].copy_from_slice(code_at_c000);
    let write_vec = |buf: &mut [u8], addr: u16, target: u16| {
        let off = usize::from(addr - 0xc000);
        let [lo, hi] = target.to_le_bytes();
        buf[off] = lo;
        buf[off + 1] = hi;
    };
    write_vec(&mut prg, 0xfffa, 0xc000);
    write_vec(&mut prg, 0xfffc, 0xc000);
    write_vec(&mut prg, 0xfffe, 0xc000);

    let mut chr = vec![0u8; 8_192];
    chr_init(&mut chr);

    let mut header = [0u8; 16];
    header[..4].copy_from_slice(b"NES\x1a");
    header[4] = 1; // 16 KiB PRG-ROM
    header[5] = 1; // 8 KiB CHR-ROM
    header[6] = 1; // Vertical mirroring

    let mut image = Vec::with_capacity(16 + prg.len() + chr.len());
    image.extend_from_slice(&header);
    image.extend_from_slice(&prg);
    image.extend_from_slice(&chr);
    image
}

fn capture_one_frame(
    sys: &mut System<Nes>,
    frame_index: u64,
) -> (NesVideoEvidence, Vec<PixelCode>, Time) {
    let start = sys.cut();
    let horizon = Time::nes(start.edge + NesTimebase::PAL_FRAME_TICKS + 1_000);
    let mut lines = vec![SourceLine::default(); 320];
    let mut spans = vec![SourceSpan::default(); 640];
    let mut codes = vec![PixelCode(0); 341 * 320];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);

    let mut rec = sys.slot();
    let mut eq = sys.slot();
    let mut ws = NesFrameWorkspace {
        recovery: &mut rec,
        equality: &mut eq,
    };
    let run = sys.nes_run_frame_video(&mut Play, horizon, &mut ws, &mut writer);
    assert!(run.frame_cut, "expected VBlank frame cut");
    let end = match run.outcome {
        RunOutcome::Reached(cut) => cut,
        other => panic!("unexpected frame run outcome: {other:?}"),
    };

    let meta = sys.nes_video_metadata();
    let rev = PpuRevision::from_timing(meta.timing);
    let parity = if (sys.raster_position().frame & 1) == 0 {
        Parity::Even
    } else {
        Parity::Odd
    };
    let info = FieldInfo {
        index: frame_index,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: rev.video_standard(),
        start: start.edge,
        end: end.edge,
        parity,
        aligned: true,
        start_cut: None,
    };
    let field = writer.finish_source(info, SourceId::NesPpu, start.edge);
    let evidence = NesVideoEvidence::from_field(&field, meta).expect("valid NESV v1 evidence");
    let captured_codes = field.codes.to_vec();
    (evidence, captured_codes, end)
}

#[test]
fn system_nes_renders_bg_sprite0_hit_and_emits_canonical_nesv_v1() {
    // Simple spin ROM; we initialize PPU RAM/registers after warm-up via CPU writes
    // or direct setup to verify end-to-end System<Nes> + top-ppu scanout.
    let rom = make_ppu_rom(&[0x4c, 0x00, 0xc0], |chr| {
        // Tile 1 in BG bank ($0000): solid colour 1 (plane 0 = $FF, plane 1 = $00).
        for row in 0..8usize {
            chr[16 + row] = 0xff;
        }
        // Tile 2 in Sprite bank ($1000): solid colour 3 (plane 0 = $FF, plane 1 = $FF).
        for row in 0..8usize {
            chr[0x1000 + 32 + row] = 0xff;
            chr[0x1000 + 40 + row] = 0xff;
        }
    });

    let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
    // Advance through initial warm-up frame to first VBlank cut (241, 1).
    let (ev0, _, _) = capture_one_frame(&mut sys, 0);
    assert_eq!(ev0.lines, 242); // Lines 0..=241 up to dot 1

    // Run one more frame to clear warm-up at (261, 0) and reach the next VBlank cut.
    // Entering ev2, frame_count is now 1 (odd).
    let (_, _, cut1) = capture_one_frame(&mut sys, 1);
    assert!(!sys.machine().ppu.state.in_warm_up());

    // Populate nametable 0 with tile 1, palette entries, and sprite 0 at (x=16, y=10).
    let fill_nt = [1u8; 960];
    assert!(tamper(&mut sys, |m| m.ppu.ciram.write(0, &fill_nt)));
    assert!(tamper(&mut sys, |m| m.ppu.palette.set(0, 0x0f))); // Backdrop
    assert!(tamper(&mut sys, |m| m.ppu.palette.set(1, 0x16))); // BG color 1
    assert!(tamper(&mut sys, |m| m.ppu.palette.set(0x13, 0x30))); // Sprite palette 0 color 3
    // Sprite 0 at Y=10 (appears on lines 11..=18), tile 2, attr 0, X=16.
    assert!(tamper(&mut sys, |m| m.ppu.oam.write(0, &[10, 2, 0x00, 16])));
    for s in 1..64usize {
        assert!(tamper(&mut sys, |m| m.ppu.oam.set(s * 4, 0xff)));
    }

    // Enable sprites at $1000 (PPUCTRL = $08) and full rendering (PPUMASK = $1E).
    tamper(&mut sys, |m| m.ppu.state.ctrl = 0x08);
    tamper(&mut sys, |m| m.ppu.state.mask = 0x1e);

    // Frame 2 (odd rendering frame): NTSC skips pre-render dot (261, 340) -> 89,341 dots!
    let (ev2, codes2, cut2) = capture_one_frame(&mut sys, 2);
    assert_eq!(ev2.dots, 89_341);
    assert!(ev2.metadata.short_frame);
    assert_eq!(cut2.edge - cut1.edge, NesTimebase::NTSC_SHORT_FRAME_TICKS);
    assert!(
        sys.machine().ppu.state.sprite0_hit(),
        "rendering frame must latch sprite-0 hit where sprite 0 overlaps BG tile 1"
    );
    // Verify active picture contains both BG color 0x16 and sprite 0 color 0x30,
    // and NTSC borders include BackdropDriven, Blanking, and GrayscaleBorderPulse.
    assert!(
        codes2
            .iter()
            .any(|&c| c == encode_pixel_code(0x16, 0, DotClass::ActiveDriven))
    );
    assert!(
        codes2
            .iter()
            .any(|&c| c == encode_pixel_code(0x30, 0, DotClass::ActiveDriven))
    );
    assert!(
        codes2
            .iter()
            .any(|&c| (c.0 & PixelCode::NES_BORDER_GRAY) != 0)
    );
    assert!(codes2.iter().any(|&c| (c.0 & PixelCode::SOURCE_BLANK) != 0));

    // Frame 3 (even rendering frame): full 89,342-dot frame from (241, 1) to next (241, 1).
    let (ev3, _, cut3) = capture_one_frame(&mut sys, 3);
    assert_eq!(ev3.dots, 89_342);
    assert!(!ev3.metadata.short_frame);
    assert_eq!(cut3.edge - cut2.edge, NesTimebase::NTSC_FULL_FRAME_TICKS);
    // Verify carrier phase origin advanced by +8 across the short frame (89,341 * 8 ≡ 8 mod 12).
    assert_eq!(
        (ev2.metadata.phase_origin_mod12 + 8) % 12,
        ev3.metadata.phase_origin_mod12
    );
    let (phase_reconstructed, _) = carrier_phase_at_dot(ev3.metadata, 1, 0, 0);
    assert_eq!(
        phase_reconstructed,
        (ev3.metadata.phase_origin_mod12 + 4) % 12
    );
}

#[test]
fn showing_extra_sprites_changes_the_picture_and_nothing_else() {
    let rom = make_ppu_rom(&[0x4c, 0x00, 0xc0], |chr| chr[16..24].fill(0xff));
    let run = |show: bool| {
        let mut sys = System::<Nes>::nes_power_on(NesConfig::ntsc(), &rom, INSTANCE).unwrap();
        sys.nes_show_extra_sprites(show);
        assert_eq!(sys.nes_shows_extra_sprites(), show);
        for frame in 0..2 {
            let _ = capture_one_frame(&mut sys, frame);
        }
        let mut oam = [0xff_u8; 256];
        for (x, sprite) in (0..10u8).zip(oam.chunks_exact_mut(4)) {
            sprite.copy_from_slice(&[10, 1, 0, 16 + x * 8]);
        }
        assert!(tamper(&mut sys, |m| m.ppu.oam.write(0, &oam)));
        assert!(tamper(&mut sys, |m| m.ppu.palette.set(0, 0x0f)));
        assert!(tamper(&mut sys, |m| m.ppu.palette.set(0x11, 0x30)));
        tamper(&mut sys, |m| m.ppu.state.mask = 0x1e);
        let (_, codes, cut) = capture_one_frame(&mut sys, 2);
        assert!(sys.machine().ppu.state.sprite_overflow());
        let mut tools = sys.nes_file_tools().unwrap();
        let mut file = vec![0_u8; tools.size_bound()];
        let len = sys.nes_save_file(&mut file, &mut tools).unwrap();
        file.truncate(len);
        (codes, cut, file)
    };
    let (stock, stock_cut, stock_file) = run(false);
    let (shown, shown_cut, shown_file) = run(true);
    assert_eq!(stock_cut, shown_cut);
    assert_eq!(stock_file, shown_file);
    let changed: Vec<PixelCode> = stock
        .iter()
        .zip(&shown)
        .filter(|(stock, shown)| stock != shown)
        .map(|(_, &shown)| shown)
        .collect();
    // Sprites 8 and 9, 8x8 pixels each.
    assert_eq!(
        changed,
        vec![encode_pixel_code(0x30, 0, DotClass::ActiveDriven); 128]
    );
}

struct RecordingBoard {
    observed_addrs: Vec<(u16, u64)>,
    ppu_reads: Vec<u16>,
}

impl NesBoardTrait for RecordingBoard {
    fn observe_ppu_addr(&mut self, addr14: u16, m2_cycle: u64) {
        self.observed_addrs.push((addr14, m2_cycle));
    }

    fn read_ppu(&mut self, addr14: u16, ciram: &[u8; 2048], _m2_cycle: u64) -> u8 {
        self.ppu_reads.push(addr14);
        self.peek_ppu(addr14, ciram)
    }

    fn write_ppu(&mut self, addr14: u16, value: u8, ciram: &mut [u8; 2048], _m2_cycle: u64) {
        ciram[ciram_index(addr14, self.mirroring()) & 0x07ff] = value;
    }

    fn peek_ppu(&self, addr14: u16, ciram: &[u8; 2048]) -> u8 {
        if addr14 < 0x2000 {
            0xaa
        } else {
            ciram[ciram_index(addr14, self.mirroring()) & 0x07ff]
        }
    }

    fn mirroring(&self) -> Mirroring {
        Mirroring::Vertical
    }
}

#[test]
fn board_visible_rendering_fetch_stream_reaches_nes_board_seam() {
    let mut ppu = PpuRegs::cold(Mirroring::Vertical);
    for s in 0..64usize {
        assert!(ppu.oam.set(s * 4, 0xff));
    }
    ppu.state.flags = 0;
    ppu.state.ctrl = 0x08; // BG $0000, Sprites $1000
    ppu.state.mask = 0x1e; // Rendering enabled

    let mut board = RecordingBoard {
        observed_addrs: Vec::new(),
        ppu_reads: Vec::new(),
    };
    for dot in 0..341u64 {
        let _ = ppu.tick_dot_on_bus(NesTimingProfile::Ntsc, &mut board, dot / 3);
    }

    // One active visible scanline executes 32 BG tiles * 4 reads + 8 sprite slots * 4 reads
    // + 2 next-line BG prefetch tiles * 4 reads + 2 dummy NT reads = 170 PPU /RD strobes.
    assert_eq!(board.ppu_reads.len(), 170);
    // Must publish matching address transitions including A12 rising edges for sprites ($1FF0).
    assert_eq!(board.observed_addrs.len(), 170);
    assert!(board.ppu_reads.contains(&0x2000));
    assert!(board.ppu_reads.contains(&0x1ff0));
    assert!(
        board
            .observed_addrs
            .iter()
            .any(|&(addr, _)| (addr & 0x1000) != 0)
    );
}

#[test]
fn split_restore_mid_scanline_produces_identical_nesv_v1_digest_and_state_hash() {
    let rom = make_ppu_rom(&[0x4c, 0x00, 0xc0], |chr| {
        for (i, byte) in chr.iter_mut().enumerate() {
            *byte = u8::try_from((i * 7 + 3) & 0xff).unwrap_or(0);
        }
    });

    let setup = |sys: &mut System<Nes>| {
        tamper(sys, |m| m.ppu.state.flags = 0);
        tamper(sys, |m| m.ppu.state.ctrl = 0x08);
        tamper(sys, |m| m.ppu.state.mask = 0x1e);
        let nt: Vec<u8> = (0..960u16)
            .map(|i| u8::try_from((i * 3 + 1) & 0x3f).unwrap_or(0))
            .collect();
        assert!(tamper(sys, |m| m.ppu.ciram.write(0, &nt)));
        assert!(tamper(sys, |m| m
            .ppu
            .palette
            .write(0, &[0x0f, 0x11, 0x22, 0x33])));
        assert!(tamper(sys, |m| m.ppu.oam.write(0, &[20, 5, 0x01, 40])));
    };

    // Uninterrupted run over 10 visible scanlines (mid-frame).
    let target = Time::nes((10 * 341 + 123) * NesTimebase::NTSC_PPU_DOT_TICKS);
    let split = Time::nes((4 * 341 + 177) * NesTimebase::NTSC_PPU_DOT_TICKS + 5);

    let mut uninterrupted =
        System::<Nes>::nes_power_on(NesConfig::new(NesConsoleProfile::Nes001), &rom, INSTANCE)
            .unwrap();
    setup(&mut uninterrupted);
    let mut lines_u = vec![SourceLine::default(); 32];
    let mut spans_u = vec![SourceSpan::default(); 64];
    let mut codes_u = vec![PixelCode(0); 341 * 16];
    let mut writer_u = FieldWriter::new(&mut lines_u, &mut spans_u, &mut codes_u);
    assert_eq!(
        uninterrupted.nes_run_until_video(&mut Play, target, &mut writer_u),
        RunOutcome::Reached(target)
    );
    let meta_u = uninterrupted.nes_video_metadata();
    let info = FieldInfo {
        index: 0,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: PpuRevision::Rp2c02g.video_standard(),
        start: 0,
        end: target.edge,
        parity: Parity::Even,
        aligned: true,
        start_cut: None,
    };
    let field_u = writer_u.finish_source(info, SourceId::NesPpu, 0);
    let digest_u = nesv_digest(&field_u, meta_u).expect("uninterrupted NESV digest");
    let (mut su, mut cu) = uninterrupted.hash_tools();
    let state_u = uninterrupted.state_hash(&mut su, &mut cu).unwrap();

    // Split run: run to mid-scanline sub-dot cut `split`, snapshot via Core1Snapshot,
    // restore into a fresh System<Nes>, and resume into the same FieldWriter!
    let mut first =
        System::<Nes>::nes_power_on(NesConfig::new(NesConsoleProfile::Nes001), &rom, INSTANCE)
            .unwrap();
    setup(&mut first);
    let mut lines_s = vec![SourceLine::default(); 32];
    let mut spans_s = vec![SourceSpan::default(); 64];
    let mut codes_s = vec![PixelCode(0); 341 * 16];
    let mut writer_s = FieldWriter::new(&mut lines_s, &mut spans_s, &mut codes_s);
    assert_eq!(
        first.nes_run_until_video(&mut Play, split, &mut writer_s),
        RunOutcome::Reached(split)
    );
    let encoded = first.nes_capture_core1_snapshot().unwrap().encode();
    let decoded = Core1Snapshot::decode(&encoded).unwrap();

    let mut resumed =
        System::<Nes>::nes_power_on(NesConfig::new(NesConsoleProfile::Nes001), &rom, INSTANCE)
            .unwrap();
    resumed.nes_restore_core1_snapshot(&decoded).unwrap();
    assert_eq!(
        resumed.nes_run_until_video(&mut Play, target, &mut writer_s),
        RunOutcome::Reached(target)
    );
    let meta_s = resumed.nes_video_metadata();
    let field_s = writer_s.finish_source(info, SourceId::NesPpu, 0);
    let digest_s = nesv_digest(&field_s, meta_s).expect("resumed NESV digest");
    let (mut ss, mut cs) = resumed.hash_tools();
    let state_s = resumed.state_hash(&mut ss, &mut cs).unwrap();

    assert_eq!(
        digest_s, digest_u,
        "NESV v1 digest must be split/restore invariant"
    );
    assert_eq!(
        state_s, state_u,
        "state_hash must be split/restore invariant"
    );
    // Existing VID2 field digest remains functional and identical as well.
    assert_eq!(field_s.digest(), field_u.digest());
}
