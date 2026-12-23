// SPDX-License-Identifier: MPL-2.0
//! Integration tests for the SNES PPU viewers (`#959`):
//! - tilemap layouts (Modes 0–7), 2/4/8bpp and Mode 7 decoding;
//! - OAM 128-sprite view and scanline evaluation (`range_over` / `time_over`);
//! - CGRAM admitted edits through `docs/debug-mutation.md` (undo/redo, epoch, claim marker);
//! - Mode 7 matrix and Window / Color Math views;
//! - presentation-only layer toggles with strict `VID2` digest invariance;
//! - RGBA and PNG image export headers and bounds.

use core::num::{NonZeroU8, NonZeroU64};
use top_core::{
    System, Time,
    snes::{
        Board, BootMode, DebugRequest, IplRequest, Snes, SnesAvStage, SnesDebugExt, SnesExt,
        SnesPeripheral, SnesPresentBuffer, board::PowerOnPolicy, cart::Mapper,
    },
};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, MutationOrigin,
    PcmBatch, Probe, RunControl, RunOutcome, SnesPpuBgFormat, SnesPpuLayerMask, SnesPpuRgbaImage,
    SnesPpuTileFormat, SnesPpuWindowLogic, VideoOut, WorkspaceCommand,
};
use top_session::{
    SnesBoot, SnesDebugSession, SnesSession, snes_ppu_encode_png, snes_ppu_export_oam_sheet_png,
    snes_ppu_export_palette_png, snes_ppu_export_tilemap_png, snes_ppu_export_tiles_png,
    snes_ppu_oam_sheet_rgba, snes_ppu_palette_rgba, snes_ppu_sprite_rgba, snes_ppu_tilemap_rgba,
    snes_ppu_tiles_rgba,
};

const MAPPER: Mapper = Mapper::LoRom {
    lower_rom: false,
    full_sram: false,
};

fn build_rom(program: &[u8]) -> Box<[u8]> {
    let mut image = vec![0; 0x8000];
    image[..program.len()].copy_from_slice(program);
    image[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    image.into_boxed_slice()
}

fn boot_system(program: &[u8]) -> System<Snes> {
    System::<Snes>::snes_boot(
        Board::default(),
        MAPPER,
        build_rom(program),
        0x2000,
        PowerOnPolicy::Zeroed,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn push_write(code: &mut Vec<u8>, reg: u16, val: u8) {
    let [lo, hi] = reg.to_le_bytes();
    code.extend_from_slice(&[0xa9, val, 0x8d, lo, hi]); // LDA #val; STA reg
}

/// Build a synthetic ROM that writes PPU registers, stops with `STP` (`$DB`),
/// or spins in a tight loop (`BRA -2`).
fn make_ppu_program(writes: &[(u16, u8)], loop_forever: bool) -> Vec<u8> {
    let mut code = vec![0x78]; // SEI
    for &(reg, val) in writes {
        push_write(&mut code, reg, val);
    }
    if loop_forever {
        code.extend_from_slice(&[0x80, 0xfe]); // BRA -2
    } else {
        code.push(0xdb); // STP
    }
    code
}

fn assert_valid_png(bytes: &[u8], expected_w: u32, expected_h: u32) {
    assert!(bytes.len() >= 8 + 25 + 12 + 12);
    assert_eq!(&bytes[0..8], b"\x89PNG\r\n\x1a\n");
    // IHDR length = 13, type = "IHDR".
    assert_eq!(u32::from_be_bytes(bytes[8..12].try_into().unwrap()), 13);
    assert_eq!(&bytes[12..16], b"IHDR");
    assert_eq!(
        u32::from_be_bytes(bytes[16..20].try_into().unwrap()),
        expected_w
    );
    assert_eq!(
        u32::from_be_bytes(bytes[20..24].try_into().unwrap()),
        expected_h
    );
    assert_eq!(bytes[24], 8); // 8-bit depth
    assert_eq!(bytes[25], 6); // RGBA color type
    assert_eq!(bytes[26], 0); // DEFLATE
    assert_eq!(bytes[27], 0); // adaptive filter
    assert_eq!(bytes[28], 0); // non-interlaced
    // IEND trailer at end of stream with fixed CRC 0xAE426082.
    let tail = &bytes[bytes.len() - 12..];
    assert_eq!(
        tail,
        &[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82]
    );
}

#[test]
fn snes_ppu_view_snapshots_mode7_windows_and_oam_eval_without_side_effects() {
    // Configure Mode 7 + EXTBG + windows + color math + 33 overlapping 64x64 sprites on line 0
    // so both `range_over` (>32 sprites) and `time_over` (>34 tiles) trip on V=0.
    let mut writes = vec![
        (0x2100, 0x80), // Force blank for register/OAM setup
        (0x2101, 0x40), // OBSEL: 8x8 small / 64x64 large, base $0000
        (0x2102, 0x00),
        (0x2103, 0x00),
    ];
    for idx in 0..33_u8 {
        writes.push((0x2104, idx.wrapping_mul(4))); // X low
        writes.push((0x2104, 0x00)); // Y = 0 (visible on V=1)
        writes.push((0x2104, idx)); // tile
        writes.push((0x2104, 0x30)); // priority 3
    }
    // Set large bit for sprites 0..33 in OAM high table ($200..).
    writes.push((0x2102, 0x00));
    writes.push((0x2103, 0x01)); // High table word $100 -> byte $200
    for _ in 0..9 {
        writes.push((0x2104, 0xaa)); // Every sprite large (bit 1,3,5,7)
    }
    writes.extend_from_slice(&[
        (0x2105, 0x07), // Mode 7
        (0x211a, 0xc1), // Tile 0 fill + H flip
        (0x211b, 0x00),
        (0x211b, 0x02), // M7A = +512
        (0x211c, 0x00),
        (0x211c, 0xfe), // M7B = -512 (high byte -2)
        (0x211d, 0x00),
        (0x211d, 0x01), // M7C = +256
        (0x211e, 0x00),
        (0x211e, 0x01), // M7D = +256
        (0x211f, 0x40),
        (0x211f, 0x00), // M7X = 64
        (0x2120, 0x20),
        (0x2120, 0x00), // M7Y = 32
        (0x2126, 16),   // WH0 = 16
        (0x2127, 80),   // WH1 = 80
        (0x2128, 48),   // WH2 = 48
        (0x2129, 120),  // WH3 = 120
        (0x2123, 0xaa), // BG1/BG2 W1+W2 enable
        (0x212a, 0x04), // BG1=OR, BG2=AND
        (0x212e, 0x11), // TMW: BG1 + OBJ
        (0x2130, 0x42), // Clip=outside, add subscreen
        (0x2131, 0xc1), // Subtract + half + BG1
        (0x2132, 0x20 | 15),
        (0x2133, 0x40), // EXTBG
        (0x212c, 0x13), // Main: BG1, BG2, OBJ
        (0x2100, 0x0f), // Display ON, brightness 15
    ]);

    let mut session = SnesDebugSession::new(boot_system(&make_ppu_program(&writes, true)));
    assert!(session.snes_ppu_supported());
    assert_eq!(session.snes_ppu_layer_mask(), Some(SnesPpuLayerMask::ALL));

    // Advance past V=0 OBJ evaluation & fetch into V=1 (one full scanline = 1364 master clocks,
    // plus startup/setup margin: run 2 full lines after setup completes on a full frame wrap).
    let _ = session.run_until(Time::snes_master(400_000)).unwrap();

    let cut = session.system().cut();
    let epoch = session.system().snes_debug_epoch();
    let outside = session.outside_writes();
    let view = session.snes_ppu_view().unwrap();
    assert_eq!(session.snes_ppu_view().unwrap(), view);
    assert_eq!(session.system().cut(), cut);
    assert_eq!(session.system().snes_debug_epoch(), epoch);
    assert_eq!(session.outside_writes(), outside);

    // Mode 7 geometry and matrix.
    assert_eq!(view.registers.mode, 7);
    assert_eq!(view.bg[0].format, SnesPpuBgFormat::Mode7);
    assert_eq!(view.bg[1].format, SnesPpuBgFormat::Mode7ExtBg);
    assert_eq!((view.bg[0].tiles_x, view.bg[0].tiles_y), (128, 128));
    assert_eq!(
        (
            view.mode7.m7a,
            view.mode7.m7b,
            view.mode7.m7c,
            view.mode7.m7d
        ),
        (512, -512, 256, 256)
    );
    assert_eq!((view.mode7.m7x, view.mode7.m7y), (64, 32));
    assert_eq!(view.mode7.product, 512 * -2);
    assert!(view.mode7.hflip && !view.mode7.vflip && view.mode7.screen_over == 3);
    assert!(view.mode7.extbg);

    // Windows & color math.
    assert_eq!(
        (
            view.windows.wh0,
            view.windows.wh1,
            view.windows.wh2,
            view.windows.wh3
        ),
        (16, 80, 48, 120)
    );
    assert_eq!(view.windows.bg[0].logic, SnesPpuWindowLogic::Or);
    assert_eq!(view.windows.bg[1].logic, SnesPpuWindowLogic::And);
    assert!(view.windows.eval_target(0, 20));
    assert!(!view.windows.eval_target(1, 20));
    assert!(view.windows.eval_target(1, 60));
    assert_eq!(view.windows.fixed_color_r, 15);
    assert!(view.windows.subtract && view.windows.half_color);

    // OAM line evaluation flags (`range_over` + `time_over`).
    assert!(view.oam_eval.range_over);
    assert!(view.oam_eval.time_over);
    assert_eq!(view.sprites[0].width, 64);
    assert_eq!(view.sprites[0].height, 64);
    assert_eq!(view.vram.len(), 0x1_0000);
    assert_eq!(view.cgram.len(), 512);
    assert_eq!(view.oam.len(), 544);
}

#[test]
fn snes_ppu_cgram_admitted_edit_undo_epoch_and_claim_invalidation() {
    let mut session = SnesDebugSession::new(boot_system(&make_ppu_program(&[], false)));
    assert_eq!(session.outside_writes(), 0);
    let epoch0 = session.system().snes_debug_epoch();

    // WorkspaceCommand pause gating: CGRAM edits require pause; layer toggles do not.
    assert!(
        WorkspaceCommand::SnesPpuEditCgram {
            index: 3,
            bgr555: 0x001f,
        }
        .requires_pause()
    );
    assert!(!WorkspaceCommand::SnesPpuLayerMask(SnesPpuLayerMask::NONE).requires_pause());

    // Apply admitted CGRAM edit with bit 15 set -> masked to 15-bit BGR555.
    WorkspaceCommand::SnesPpuEditCgram {
        index: 5,
        bgr555: 0xffff,
    }
    .apply(&mut session)
    .unwrap();

    assert_eq!(session.snes_ppu_view().unwrap().cgram_bgr555(5), 0x7fff);
    assert_eq!(session.system().snes_debug_epoch(), epoch0 + 1);
    assert_eq!(session.outside_writes(), 1);
    let transcript = session.mutation_transcript().unwrap();
    assert_eq!(transcript.entries.len(), 1);
    assert_eq!(transcript.entries[0].origin, MutationOrigin::PaletteEdit);
    assert!(transcript.can_undo && !transcript.can_redo);

    // Re-applying the same masked color is a strict no-op (A0-mut §2 step 4).
    session.snes_ppu_edit_cgram(5, 0x7fff).unwrap();
    assert_eq!(session.system().snes_debug_epoch(), epoch0 + 1);
    assert_eq!(session.outside_writes(), 1);
    assert_eq!(session.mutation_transcript().unwrap().entries.len(), 1);

    // Undo restores prior color and bumps epoch; redo reapplies it.
    session.undo_mutation().unwrap();
    assert_eq!(session.snes_ppu_view().unwrap().cgram_bgr555(5), 0x0000);
    assert_eq!(session.system().snes_debug_epoch(), epoch0 + 2);
    assert!(session.mutation_transcript().unwrap().can_redo);

    session.redo_mutation().unwrap();
    assert_eq!(session.snes_ppu_view().unwrap().cgram_bgr555(5), 0x7fff);
    assert_eq!(session.system().snes_debug_epoch(), epoch0 + 3);
}

#[test]
fn snes_ppu_layer_toggle_is_presentation_only_and_preserves_vid2_digest() {
    // Program draws solid BG1 tile (red) over backdrop (blue).
    let writes = [
        (0x2100, 0x80), // Force blank
        (0x2115, 0x80), // VMAIN inc on high write
        // Tile 1 at $1008..$100F: plane 0 = $FF, plane 1 = $00 -> color 1
        (0x2116, 0x08),
        (0x2117, 0x10),
        (0x2118, 0xff),
        (0x2119, 0x00),
        (0x2118, 0xff),
        (0x2119, 0x00),
        (0x2118, 0xff),
        (0x2119, 0x00),
        (0x2118, 0xff),
        (0x2119, 0x00),
        (0x2118, 0xff),
        (0x2119, 0x00),
        (0x2118, 0xff),
        (0x2119, 0x00),
        (0x2118, 0xff),
        (0x2119, 0x00),
        (0x2118, 0xff),
        (0x2119, 0x00),
        // Map entry (0, 0) at $0000 = tile 1
        (0x2116, 0x00),
        (0x2117, 0x00),
        (0x2118, 0x01),
        (0x2119, 0x00),
        // CGRAM[0] = blue ($7C00), CGRAM[1] = red ($001F)
        (0x2121, 0x00),
        (0x2122, 0x00),
        (0x2122, 0x7c),
        (0x2122, 0x1f),
        (0x2122, 0x00),
        // Mode 0, BG1 map $0000, char $1000, TM = BG1, display ON brightness 15.
        (0x2105, 0x00),
        (0x2107, 0x00),
        (0x210b, 0x01),
        (0x212c, 0x01),
        (0x2100, 0x0f),
    ];
    let rom_program = make_ppu_program(&writes, true);

    let sess_a = SnesDebugSession::new(boot_system(&rom_program));
    let mut sess_b = SnesDebugSession::new(boot_system(&rom_program));

    let hide_bg1 = SnesPpuLayerMask::ALL.with_layer(SnesPpuLayerMask::BG1, false, false);
    WorkspaceCommand::SnesPpuLayerMask(hide_bg1)
        .apply(&mut sess_b)
        .unwrap();

    // Toggling presentation layers costs zero observer overhead and never taints epoch/claims.
    assert!(!sess_b.is_observing());
    assert_eq!(sess_b.outside_writes(), 0);
    assert_eq!(sess_b.system().snes_debug_epoch(), 0);
    assert_eq!(sess_b.snes_ppu_layer_mask(), Some(hide_bg1));

    // Advance both sessions past setup into Field 1 boundary, then capture complete Field 1 VID2.
    let mut sys_a = sess_a.into_system();
    let mut sys_b = sess_b.into_system();
    let mut stage_a = SnesAvStage::new();
    let mut stage_b = SnesAvStage::new();

    // Field 0 runs setup; Field 1 is a clean active-display field.
    let _ = stage_a.run_field(&mut sys_a, DebugRequest::default(), &mut ());
    let _ = stage_a.finish(&sys_a);
    let _ = stage_b.run_field(&mut sys_b, DebugRequest::default(), &mut ());
    let _ = stage_b.finish(&sys_b);

    let _ = stage_a.run_field(&mut sys_a, DebugRequest::default(), &mut ());
    let _ = stage_b.run_field(&mut sys_b, DebugRequest::default(), &mut ());
    let pub_a = stage_a.finish(&sys_a).unwrap();
    let pub_b = stage_b.finish(&sys_b).unwrap();

    // Canonical VID2 digests are identical!
    assert!(pub_a.video_digest.is_some());
    assert_eq!(pub_a.video_digest, pub_b.video_digest);
    assert_eq!(pub_a.audio_digest, pub_b.audio_digest);

    // Re-wrap and present: ALL shows BG1 red; hidden BG1 shows backdrop blue.
    let sess_a = SnesDebugSession::new(sys_a);
    let mut sess_b = SnesDebugSession::new(sys_b);
    sess_b.set_snes_ppu_layer_mask(hide_bg1).unwrap();

    let mut present_a = SnesPresentBuffer::new();
    let mut present_b = SnesPresentBuffer::new();
    let _ = sess_a.present_with_layer_mask(&mut present_a, &pub_a.video, pub_a.overscan);
    let _ = sess_b.present_with_layer_mask(&mut present_b, &pub_b.video, pub_b.overscan);

    assert_eq!(present_a.row(0).unwrap()[0], [255, 0, 0]);
    assert_eq!(present_b.row(0).unwrap()[0], [0, 0, 255]);

    // Restoring ALL takes the unmodified fast path and matches session A.
    sess_b
        .set_snes_ppu_layer_mask(SnesPpuLayerMask::ALL)
        .unwrap();
    let _ = sess_b.present_with_layer_mask(&mut present_b, &pub_b.video, pub_b.overscan);
    assert_eq!(present_b.row(0).unwrap()[0], [255, 0, 0]);
}

#[test]
fn snes_ppu_image_export_bounds_and_png_headers() {
    // Mode 1: BG1=4bpp (64x32), BG2=4bpp (32x32), BG3=2bpp (32x32), BG4=Unused.
    let writes = [
        (0x2100, 0x80),
        (0x2105, 0x01), // Mode 1
        (0x2107, 0x01), // BG1 64x32 at $0000
        (0x2108, 0x08), // BG2 32x32 at $0800
        (0x2109, 0x0c), // BG3 32x32 at $0C00
        (0x210b, 0x11), // BG1/BG2 char $1000
        (0x210c, 0x02), // BG3 char $2000
        (0x2101, 0x00), // OBJ 8x8/16x16
    ];
    let mut session = SnesDebugSession::new(boot_system(&make_ppu_program(&writes, false)));
    let _ = session.run_until(Time::snes_master(5_000)).unwrap();

    // Seed CGRAM[1]=red, CGRAM[0x81]=green, VRAM tile 0 pixel(0,0)=1, OAM[0]=tile 0.
    session.snes_ppu_edit_cgram(1, 0x001f).unwrap();
    session.snes_ppu_edit_cgram(0x81, 0x03e0).unwrap();
    session
        .edit_memory(top_host_api::snes::VRAM, 0x2000, &[0x80, 0x00])
        .unwrap();
    session
        .edit_memory(top_host_api::snes::VRAM, 0x0000, &[0x00, 0x00])
        .unwrap();
    session
        .edit_memory(top_host_api::snes::VRAM, 0x0002, &[0x80, 0x00])
        .unwrap();

    let view = session.snes_ppu_view().unwrap();

    // Tilemap RGBA & PNG export: BG1 is 512x256, BG4 is unused (None).
    let bg1_rgba = snes_ppu_tilemap_rgba(&view, 0).unwrap();
    assert_eq!((bg1_rgba.width, bg1_rgba.height), (512, 256));
    assert_eq!(bg1_rgba.pixel(0, 0), Some([255, 0, 0, 255]));
    assert_eq!(bg1_rgba.pixel(1, 0), Some([0, 0, 0, 0])); // Color 0 transparent
    assert_eq!(bg1_rgba.pixel(512, 0), None);
    assert!(snes_ppu_tilemap_rgba(&view, 3).is_none());
    assert!(snes_ppu_export_tilemap_png(&view, 3).is_none());
    let bg1_png = snes_ppu_export_tilemap_png(&view, 0).unwrap();
    assert_valid_png(&bg1_png, 512, 256);

    // Tiles RGBA & PNG export across 2bpp, 4bpp, 8bpp, and Mode 7.
    for fmt in [
        SnesPpuTileFormat::Bpp2,
        SnesPpuTileFormat::Bpp4,
        SnesPpuTileFormat::Bpp8,
        SnesPpuTileFormat::Mode7,
    ] {
        let tiles = snes_ppu_tiles_rgba(&view, fmt, 0x1000, 0, 4, 2);
        assert_eq!((tiles.width, tiles.height), (32, 16));
        let png = snes_ppu_export_tiles_png(&view, fmt, 0x1000, 0, 4, 2).unwrap();
        assert_valid_png(&png, 32, 16);
    }

    // OAM single sprite and 16x8 OAM sheet export.
    let spr0 = snes_ppu_sprite_rgba(&view, 0).unwrap();
    assert_eq!((spr0.width, spr0.height), (8, 8));
    assert!(snes_ppu_sprite_rgba(&view, 128).is_none());
    let oam_sheet = snes_ppu_oam_sheet_rgba(&view);
    assert_eq!((oam_sheet.width, oam_sheet.height), (128, 64));
    let oam_png = snes_ppu_export_oam_sheet_png(&view).unwrap();
    assert_valid_png(&oam_png, 128, 64);

    // Palette 16x16 swatch grid export.
    let pal = snes_ppu_palette_rgba(&view, 4);
    assert_eq!((pal.width, pal.height), (64, 64));
    assert_eq!(pal.pixel(4, 0), Some([255, 0, 0, 255])); // Index 1 red
    let pal_png = snes_ppu_export_palette_png(&view, 4).unwrap();
    assert_valid_png(&pal_png, 64, 64);

    // Encoder rejects invalid dimensions and mismatched buffer lengths.
    assert!(
        snes_ppu_encode_png(&SnesPpuRgbaImage {
            width: 0,
            height: 8,
            rgba: Vec::new(),
        })
        .is_none()
    );
    assert!(
        snes_ppu_encode_png(&SnesPpuRgbaImage {
            width: 8,
            height: 0,
            rgba: Vec::new(),
        })
        .is_none()
    );
    assert!(
        snes_ppu_encode_png(&SnesPpuRgbaImage {
            width: 8,
            height: 8,
            rgba: vec![0; 12],
        })
        .is_none()
    );
}

#[derive(Default)]
struct NullAudio;

impl AudioSink for NullAudio {
    fn push(&mut self, _batch: PcmBatch<'_>) {}
}

#[derive(Default)]
struct NullEffects;

impl EffectSink for NullEffects {
    fn stage(&mut self, _effect: Effect) {}
}

fn boot_session(program: &[u8]) -> SnesSession {
    SnesSession::boot(SnesBoot {
        board: Board::default(),
        mapper: MAPPER,
        rom: build_rom(program),
        sram_len: 0x2000,
        battery_backed: false,
        initial_sram: None,
        power: PowerOnPolicy::Zeroed,
        instance: NonZeroU64::MIN,
        ipl: IplRequest::OpenIpl,
        mode: BootMode::Play,
        peripherals: [SnesPeripheral::Pad; 2],
        machine_altering_options: Vec::new(),
    })
    .unwrap()
}

fn run_session_pixel(session: &mut SnesSession, x: usize, y: usize) -> u32 {
    let mut audio = NullAudio;
    let mut effects = NullEffects;
    let mut out = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut effects,
    };
    let ctl = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    assert_eq!(session.run_frame(ctl, &mut out), RunOutcome::FrameDone);
    let VideoOut::Software(frame) = out.video else {
        panic!("expected software frame output");
    };
    let start = y * usize::try_from(frame.pitch).unwrap() + x * 4;
    u32::from_ne_bytes(frame.pixels[start..start + 4].try_into().unwrap())
}

#[test]
fn snes_session_live_ppu_layer_mask_and_run_ahead() {
    // Solid BG1 tile (red) over backdrop (blue).
    let writes = [
        (0x2100, 0x80),
        (0x2115, 0x80),
        (0x2116, 0x08),
        (0x2117, 0x10),
        (0x2118, 0xff),
        (0x2119, 0x00),
        (0x2118, 0xff),
        (0x2119, 0x00),
        (0x2118, 0xff),
        (0x2119, 0x00),
        (0x2118, 0xff),
        (0x2119, 0x00),
        (0x2118, 0xff),
        (0x2119, 0x00),
        (0x2118, 0xff),
        (0x2119, 0x00),
        (0x2118, 0xff),
        (0x2119, 0x00),
        (0x2118, 0xff),
        (0x2119, 0x00),
        (0x2116, 0x00),
        (0x2117, 0x00),
        (0x2118, 0x01),
        (0x2119, 0x00),
        (0x2121, 0x00),
        (0x2122, 0x00),
        (0x2122, 0x7c),
        (0x2122, 0x1f),
        (0x2122, 0x00),
        (0x2105, 0x00),
        (0x2107, 0x00),
        (0x210b, 0x01),
        (0x212c, 0x01),
        (0x2100, 0x0f),
    ];
    let rom_program = make_ppu_program(&writes, true);
    let mut sess_a = boot_session(&rom_program);
    let mut sess_b = boot_session(&rom_program);

    assert!(sess_a.probe().unwrap().snes_ppu_supported());
    assert_eq!(
        sess_a.probe().unwrap().snes_ppu_layer_mask(),
        Some(SnesPpuLayerMask::ALL)
    );
    assert!(sess_a.probe().unwrap().snes_ppu_view().is_ok());

    let hide_bg1 = SnesPpuLayerMask::ALL.with_layer(SnesPpuLayerMask::BG1, false, false);
    WorkspaceCommand::SnesPpuLayerMask(hide_bg1)
        .apply(sess_b.probe().unwrap())
        .unwrap();
    assert_eq!(
        sess_b.probe().unwrap().snes_ppu_layer_mask(),
        Some(hide_bg1)
    );

    // Field 0 executes setup; field 1 is active display.
    let _ = run_session_pixel(&mut sess_a, 0, 0);
    let _ = run_session_pixel(&mut sess_b, 0, 0);
    let px_a = run_session_pixel(&mut sess_a, 0, 0);
    let px_b = run_session_pixel(&mut sess_b, 0, 0);
    assert!(sess_a.digests().is_some());
    assert_eq!(sess_a.digests(), sess_b.digests());

    let view_a = sess_a.probe().unwrap().snes_ppu_view().unwrap();
    let view_b = sess_b.probe().unwrap().snes_ppu_view().unwrap();
    assert_eq!(view_a.registers, view_b.registers);
    assert_eq!(view_a.cgram, view_b.cgram);
    assert_eq!(view_a.vram, view_b.vram);
    assert_eq!(view_b.layer_mask, hide_bg1);
    assert_eq!(px_a, 0x00ff_0000); // Red (BG1 visible)
    assert_eq!(px_b, 0x0000_00ff); // Blue (backdrop revealed)

    // Run-ahead prediction applies the active layer mask without altering canonical digests.
    sess_b.set_run_ahead(Some(NonZeroU8::MIN));
    let visible_ra = run_session_pixel(&mut sess_a, 0, 0);
    let masked_ra = run_session_pixel(&mut sess_b, 0, 0);
    assert_eq!(sess_a.digests(), sess_b.digests());
    assert_eq!(visible_ra, 0x00ff_0000);
    assert_eq!(masked_ra, 0x0000_00ff);

    // Restoring ALL returns to the unmodified red fast path.
    sess_b.set_run_ahead(None);
    sess_b
        .probe()
        .unwrap()
        .set_snes_ppu_layer_mask(SnesPpuLayerMask::ALL)
        .unwrap();
    let visible_restored = run_session_pixel(&mut sess_a, 0, 0);
    let masked_restored = run_session_pixel(&mut sess_b, 0, 0);
    assert_eq!(sess_a.digests(), sess_b.digests());
    assert_eq!(visible_restored, 0x00ff_0000);
    assert_eq!(masked_restored, 0x00ff_0000);
}
