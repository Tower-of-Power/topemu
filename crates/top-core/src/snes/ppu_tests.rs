// SPDX-License-Identifier: MPL-2.0
//! ADR-0028 acceptance gates, `Play == Exact`, HDMA witness, and viewer tests for `top-sppu`.

use crate::snes::WithMachine;
use alloc::{vec, vec::Vec};
use top_bus::av::{
    Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, PixelCode, SourceId, SourceLine,
    SourceSpan, Span,
};
use top_sppu::{
    LayerMask, PixelAspectRatio, SNES_HIRES_PIXEL_ASPECT_RATIO, SNES_PIXEL_ASPECT_RATIO,
    pixel_bgr555, pixel_brightness, pixel_to_rgb8, scale_bgr555,
};
use top_state::file::Directory;
use top_time::Time;

use super::{
    Board, DebugRequest, Memory, SNES_VIDEO_SOURCE, Snes, SnesAvStage, SnesDebugExt, SnesExt,
    SnesPresentBuffer, SnesRunExt, SnesStateExt, StopOutcome,
    board::PowerOnPolicy,
    machine::Machine,
    tests::{INSTANCE, LOROM},
    witness::BusSource,
};
use crate::{Inspect, Play, RunOutcome, Silent, System, TableKind};

#[test]
fn snes_pixel_layout_matches_bus() {
    assert_eq!(top_sppu::SNES_PPU_SOURCE_ID, SourceId::SnesPpu as u32);
    assert_eq!(top_sppu::SOURCE_BLANK_BIT, PixelCode::SOURCE_BLANK);
}

#[derive(Default, Debug, Eq, PartialEq)]
struct VideoCapture {
    lines: Vec<(u16, Vec<PixelCode>)>,
}

impl FrameSink for VideoCapture {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        assert!(codes.iter().all(|code| code.0 & 0xf000_0000 == 0));
        if let Some((_, buf)) = self
            .lines
            .last_mut()
            .filter(|(last_raster, _)| *last_raster == span.raster)
        {
            buf.extend_from_slice(codes);
            return;
        }
        self.lines.push((span.raster, codes.to_vec()));
    }
}

impl VideoCapture {
    fn line(&self, v: u16) -> Vec<u32> {
        self.lines
            .iter()
            .filter(|(raster, _)| *raster == v)
            .flat_map(|(_, codes)| codes.iter().map(|c| c.0))
            .collect()
    }
}

fn ppu_fixture(code: &[u8]) -> System<Snes> {
    let mut rom = vec![0; 0x8000];
    rom[..code.len()].copy_from_slice(code);
    rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
    let mut sys = System::snes_boot(
        Board::default(),
        LOROM,
        rom.into_boxed_slice(),
        0,
        PowerOnPolicy::Zeroed,
        INSTANCE,
    )
    .unwrap();
    if code.is_empty() {
        sys.with_machine(|m| m.state.startup = u64::MAX);
    }
    sys
}

fn positional_bytes(sys: &System<Snes>) -> Vec<u8> {
    let mut scratch = sys.state_scratch();
    let mut buf = vec![0; sys.snes_positional_len()];
    sys.save_snes_positional(&mut buf, &mut scratch).unwrap();
    buf
}

fn run_video_to(sys: &mut System<Snes>, edge: u64, sink: &mut dyn FrameSink) {
    let target = Time::snes_master(edge);
    assert_eq!(
        sys.run_snes_video(target, DebugRequest::default(), &mut (), sink),
        StopOutcome::Reached(target)
    );
}

fn write_vram_word(m: &mut Machine, word_addr: u16, word: u16) {
    let [lo, hi] = word.to_le_bytes();
    m.ppu_ram.write_vram_low(word_addr, lo);
    m.ppu_ram.write_vram_high(word_addr, hi);
}

fn fill_solid_2bpp_tile(m: &mut Machine, char_base: u16, tile: u16, color: u8) {
    let p0 = if color & 1 != 0 { 0xff } else { 0x00 };
    let p1 = if color & 2 != 0 { 0xff } else { 0x00 };
    let word = u16::from_le_bytes([p0, p1]);
    let base = char_base + tile * 8;
    for row in 0..8_u16 {
        write_vram_word(m, base + row, word);
    }
}

fn fill_solid_4bpp_tile(m: &mut Machine, char_base: u16, tile: u16, color: u8) {
    let p0 = if color & 1 != 0 { 0xff } else { 0x00 };
    let p1 = if color & 2 != 0 { 0xff } else { 0x00 };
    let p2 = if color & 4 != 0 { 0xff } else { 0x00 };
    let p3 = if color & 8 != 0 { 0xff } else { 0x00 };
    let w01 = u16::from_le_bytes([p0, p1]);
    let w23 = u16::from_le_bytes([p2, p3]);
    let base = char_base + tile * 16;
    for row in 0..8_u16 {
        write_vram_word(m, base + row, w01);
        write_vram_word(m, base + 8 + row, w23);
    }
}

fn set_oam_sprite(m: &mut Machine, entry: u8, x: i16, y: u8, tile: u8, attr: u8, large: bool) {
    let low = usize::from(entry) * 4;
    let x_lo = x.to_le_bytes()[0];
    let x_hi = u8::from(x < 0);
    m.ppu_ram.write_oam_byte(low, x_lo);
    m.ppu_ram.write_oam_byte(low + 1, y);
    m.ppu_ram.write_oam_byte(low + 2, tile);
    m.ppu_ram.write_oam_byte(low + 3, attr);

    let hi_addr = 0x200 + usize::from(entry >> 2);
    let shift = (entry & 3) * 2;
    let mask = !(0x03u8 << shift);
    let bits = (x_hi | (u8::from(large) << 1)) << shift;
    let old = m.ppu_ram.read_oam_byte(hi_addr);
    m.ppu_ram.write_oam_byte(hi_addr, (old & mask) | bits);
}

fn vid2_digest(
    sys: &System<Snes>,
    origin: u64,
    start: u64,
    end: u64,
    writer: FieldWriter<'_>,
) -> u64 {
    let info = sys.snes_field_info(start, end, true, true);
    let field = writer.finish_source(info, SNES_VIDEO_SOURCE, origin);
    assert_eq!(field.source, SourceId::SnesPpu);
    field.digest().expect("complete VID2 field digest")
}

#[test]
#[allow(clippy::similar_names)]
fn adr0028_gate1_fetch_boundary_cut_and_restore() {
    let make = || {
        let mut sys = ppu_fixture(&[]);
        sys.with_machine(|m| {
            fill_solid_2bpp_tile(m, 0x2000, 1, 1);
            fill_solid_2bpp_tile(m, 0x2000, 2, 2);
            for col in 0..32_u16 {
                write_vram_word(m, col, 1);
                write_vram_word(m, 0x0400 + col, 2);
            }
            m.ppu_ram.write_cgram_word(1, 0x001f); // Red
            m.ppu_ram.write_cgram_word(2, 0x03e0); // Green
            for (reg, val) in [
                (0x2105_u16, 0x00),
                (0x2107, 0x00),
                (0x210b, 0x02),
                (0x210e, 0xff),
                (0x210e, 0x03),
                (0x212c, 0x01),
                (0x2100, 0x0f),
            ] {
                m.write(u32::from(reg), val, 0, false);
            }
        });
        sys
    };

    // Test both sides of the H=11 (t=44 on line 1) BG1SC fetch boundary.
    for (write_at, expect_group1_bgr) in [(1364 + 43, 0x03e0_u16), (1364 + 44, 0x001f_u16)] {
        let end = 1364 * 2;
        let cut = write_at + 1;

        // 1. Uninterrupted reference run.
        let mut ref_sys = make();
        let mut ref_lines = [SourceLine::default(); 4];
        let mut ref_spans = [SourceSpan::default(); 64];
        let mut ref_codes = vec![PixelCode(0); 512];
        let mut ref_writer = FieldWriter::new(&mut ref_lines, &mut ref_spans, &mut ref_codes);
        run_video_to(&mut ref_sys, write_at + 1, &mut ref_writer);
        ref_sys.with_machine(|m| m.write(0x2107, 0x04, write_at, false));
        run_video_to(&mut ref_sys, end, &mut ref_writer);
        let ref_state = positional_bytes(&ref_sys);
        let ref_digest = vid2_digest(&ref_sys, 1364, 0, end, ref_writer);

        // Also verify pixel values directly.
        let mut cap = VideoCapture::default();
        let mut check_sys = make();
        run_video_to(&mut check_sys, write_at + 1, &mut cap);
        check_sys.with_machine(|m| m.write(0x2107, 0x04, write_at, false));
        run_video_to(&mut check_sys, end, &mut cap);
        let line1 = cap.line(1);
        assert_eq!(line1.len(), 256);
        assert!(line1[0..8].iter().all(|&c| pixel_bgr555(c) == 0x001f));
        assert!(
            line1[8..16]
                .iter()
                .all(|&c| pixel_bgr555(c) == expect_group1_bgr)
        );
        assert!(line1[16..24].iter().all(|&c| pixel_bgr555(c) == 0x03e0));

        // 2. Cut at exact fetch boundary, save Slot + Positional + File, restore each.
        let mut split = make();
        let mut lines = [SourceLine::default(); 4];
        let mut spans = [SourceSpan::default(); 64];
        let mut codes = vec![PixelCode(0); 512];
        let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
        run_video_to(&mut split, cut, &mut writer);
        split.with_machine(|m| m.write(0x2107, 0x04, write_at, false));
        let prefix = writer.prefix();

        let mut slot = split.slot();
        split.save(&mut slot).unwrap();
        let mut scratch = split.state_scratch();
        let pos = positional_bytes(&split);
        let (size, entries) = split.snes_file_requirements(&mut scratch).unwrap();
        let mut file = vec![0; size];
        let len = split.save_snes_file(&mut file, &mut scratch).unwrap();

        for mode in 0..3 {
            match mode {
                0 => split.load(&mut slot).unwrap(),
                1 => split.load_snes_positional(&pos, &mut scratch).unwrap(),
                _ => {
                    let _ = split
                        .load_snes_file(&file[..len], &mut scratch, &mut Directory::new(entries))
                        .unwrap();
                }
            }
            assert_eq!(split.cut(), Time::snes_master(cut));
            let mut r_lines = lines;
            let mut r_spans = spans;
            let mut r_codes = codes.clone();
            let mut r_writer = FieldWriter::new(&mut r_lines, &mut r_spans, &mut r_codes);
            r_writer.resume(prefix);
            run_video_to(&mut split, end, &mut r_writer);
            assert_eq!(positional_bytes(&split), ref_state);
            assert_eq!(vid2_digest(&split, 1364, 0, end, r_writer), ref_digest);
        }
    }
}

#[test]
fn adr0028_gate2_sprite_eval_cut_and_34_sliver_overflow() {
    let make = || {
        let mut sys = ppu_fixture(&[]);
        sys.with_machine(|m| {
            fill_solid_4bpp_tile(m, 0x0000, 0, 0);
            fill_solid_4bpp_tile(m, 0x0000, 1, 1);
            fill_solid_4bpp_tile(m, 0x0000, 2, 2);
            m.ppu_ram.write_cgram_word(129, 0x001f); // Red
            m.ppu_ram.write_cgram_word(130, 0x03e0); // Green
            for i in 0..128_u8 {
                set_oam_sprite(m, i, 0, 240, 0, 0, false);
            }
            set_oam_sprite(m, 0, 10, 0, 0, 0x30, false);
            set_oam_sprite(m, 1, 10, 0, 1, 0x30, false);
            for i in 2..33_u8 {
                set_oam_sprite(m, i, 10, 0, 2, 0x30, false);
            }
            m.write(0x2101, 0x00, 0, false);
            m.write(0x212c, 0x10, 0, false);
            m.write(0x2100, 0x0f, 0, false);
        });
        sys
    };

    let end = 1364 * 2;
    let cut = 257; // After H=64 (candidate 33 sampled), before H=65 (range overflow)

    // Uninterrupted run.
    let mut ref_sys = make();
    let mut ref_cap = VideoCapture::default();
    run_video_to(&mut ref_sys, end, &mut ref_cap);
    let ref_state = positional_bytes(&ref_sys);
    assert_ne!(ref_sys.snes_peek(0x213e).unwrap() & 0x40, 0);

    // Stop during sprite evaluation at master 257, save & restore via Slot/Positional/File.
    let mut split = make();
    let mut prefix_cap = VideoCapture::default();
    run_video_to(&mut split, cut, &mut prefix_cap);
    assert_eq!(split.snes_peek(0x213e).unwrap() & 0x40, 0);
    assert_eq!(split.snes_evaluated_sprites().count, 32);

    let mut slot = split.slot();
    split.save(&mut slot).unwrap();
    let mut scratch = split.state_scratch();
    let pos = positional_bytes(&split);
    let (size, entries) = split.snes_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = split.save_snes_file(&mut file, &mut scratch).unwrap();

    for mode in 0..3 {
        match mode {
            0 => split.load(&mut slot).unwrap(),
            1 => split.load_snes_positional(&pos, &mut scratch).unwrap(),
            _ => {
                let _ = split
                    .load_snes_file(&file[..len], &mut scratch, &mut Directory::new(entries))
                    .unwrap();
            }
        }
        let mut cap = VideoCapture::default();
        run_video_to(&mut split, 261, &mut cap);
        assert_ne!(split.snes_peek(0x213e).unwrap() & 0x40, 0);
        run_video_to(&mut split, end, &mut cap);
        assert_eq!(positional_bytes(&split), ref_state);
        assert_eq!(cap, ref_cap);
        let line1 = cap.line(1);
        assert!(line1[10..18].iter().all(|&c| pixel_bgr555(c) == 0x001f));
    }

    // Autonomous 34-sliver time overflow with five 64-wide sprites (40 tiles).
    let mut sys40 = ppu_fixture(&[]);
    sys40.with_machine(|m| {
        fill_solid_4bpp_tile(m, 0x0000, 0, 1);
        for i in 0..128_u8 {
            set_oam_sprite(m, i, 0, 240, 0, 0, false);
        }
        for i in 0..5_u8 {
            set_oam_sprite(m, i, i16::from(i) * 32, 0, 0, 0x30, true);
        }
        m.write(0x2101, 0x40, 0, false); // 8x8 / 64x64
        m.write(0x212c, 0x10, 0, false);
        m.write(0x2100, 0x0f, 0, false);
    });
    run_video_to(&mut sys40, 1364, &mut ());
    let eval = sys40.snes_evaluated_sprites();
    assert!(!eval.range_overflow);
    assert!(eval.time_overflow);
    assert_eq!(eval.fetched_tiles, 34);
    assert_ne!(sys40.snes_peek(0x213e).unwrap() & 0x80, 0);
}

#[test]
#[allow(clippy::similar_names)]
fn adr0028_gate3_midline_cgram_restore() {
    let make = || {
        let mut sys = ppu_fixture(&[]);
        sys.with_machine(|m| {
            m.ppu_ram.write_cgram_word(0, 0x001f); // Initial red backdrop
            m.ppu_ram.write_cgram_word(0x37, 0x1234); // Sentinel
            m.write(0x212c, 0x00, 0, false);
            m.write(0x2100, 0x0f, 0, false);
        });
        sys
    };

    let t_cgadd = 1364 + 98 * 4;
    let t_low = 1364 + 99 * 4;
    let t_high = 1364 + 100 * 4;
    let end = 1364 * 2;

    // Continuous run.
    let mut ref_sys = make();
    let mut ref_lines = [SourceLine::default(); 4];
    let mut ref_spans = [SourceSpan::default(); 64];
    let mut ref_codes = vec![PixelCode(0); 512];
    let mut ref_writer = FieldWriter::new(&mut ref_lines, &mut ref_spans, &mut ref_codes);
    run_video_to(&mut ref_sys, t_cgadd + 1, &mut ref_writer);
    ref_sys.with_machine(|m| m.write(0x2121, 0x37, t_cgadd, false));
    run_video_to(&mut ref_sys, t_low + 1, &mut ref_writer);
    ref_sys.with_machine(|m| m.write(0x2122, 0x00, t_low, false));
    run_video_to(&mut ref_sys, t_high + 1, &mut ref_writer);
    ref_sys.with_machine(|m| m.write(0x2122, 0x7c, t_high, false));
    run_video_to(&mut ref_sys, end, &mut ref_writer);
    let ref_state = positional_bytes(&ref_sys);
    let ref_digest = vid2_digest(&ref_sys, 1364, 0, end, ref_writer);

    // Cut right after staging low byte at H=99, before high byte at H=100.
    let mut split = make();
    let mut lines = [SourceLine::default(); 4];
    let mut spans = [SourceSpan::default(); 64];
    let mut codes = vec![PixelCode(0); 512];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    run_video_to(&mut split, t_cgadd + 1, &mut writer);
    split.with_machine(|m| m.write(0x2121, 0x37, t_cgadd, false));
    run_video_to(&mut split, t_low + 1, &mut writer);
    split.with_machine(|m| m.write(0x2122, 0x00, t_low, false));
    let prefix = writer.prefix();

    let mut slot = split.slot();
    split.save(&mut slot).unwrap();
    let mut scratch = split.state_scratch();
    let pos = positional_bytes(&split);
    let (size, entries) = split.snes_file_requirements(&mut scratch).unwrap();
    let mut file = vec![0; size];
    let len = split.save_snes_file(&mut file, &mut scratch).unwrap();

    for mode in 0..3 {
        match mode {
            0 => split.load(&mut slot).unwrap(),
            1 => split.load_snes_positional(&pos, &mut scratch).unwrap(),
            _ => {
                let _ = split
                    .load_snes_file(&file[..len], &mut scratch, &mut Directory::new(entries))
                    .unwrap();
            }
        }
        let mut r_lines = lines;
        let mut r_spans = spans;
        let mut r_codes = codes.clone();
        let mut r_writer = FieldWriter::new(&mut r_lines, &mut r_spans, &mut r_codes);
        r_writer.resume(prefix);
        run_video_to(&mut split, t_high + 1, &mut r_writer);
        split.with_machine(|m| m.write(0x2122, 0x7c, t_high, false));
        run_video_to(&mut split, end, &mut r_writer);
        assert_eq!(positional_bytes(&split), ref_state);
        assert_eq!(vid2_digest(&split, 1364, 0, end, r_writer), ref_digest);
        let pal = split.snes_palette_bgr555();
        assert_eq!(pal[0], 0x7c00);
        assert_eq!(pal[0x37], 0x1234);
    }

    // Verify exact x<=78 vs x>=79 transition.
    let mut cap = VideoCapture::default();
    let mut sys = make();
    run_video_to(&mut sys, t_cgadd + 1, &mut cap);
    sys.with_machine(|m| m.write(0x2121, 0x37, t_cgadd, false));
    run_video_to(&mut sys, t_low + 1, &mut cap);
    sys.with_machine(|m| m.write(0x2122, 0x00, t_low, false));
    run_video_to(&mut sys, t_high + 1, &mut cap);
    sys.with_machine(|m| m.write(0x2122, 0x7c, t_high, false));
    run_video_to(&mut sys, end, &mut cap);
    let line1 = cap.line(1);
    assert!(line1[..=78].iter().all(|&c| pixel_bgr555(c) == 0x001f));
    assert!(line1[79..].iter().all(|&c| pixel_bgr555(c) == 0x7c00));
}

#[test]
fn hdma_brightness_witness_fixture5() {
    let mut sys = ppu_fixture(&[]);
    sys.with_machine(|m| {
        // White backdrop ($7FFF), initial brightness 15.
        m.ppu_ram.write_cgram_word(0, 0x7fff);
        m.write(0x212c, 0x00, 0, false);
        m.write(0x2100, 0x0f, 0, false);

        // HDMA channel 0 -> $2100 (INIDISP):
        // Line 0 (V=0, H~282): write 0x0F (keeps brightness 15 for V=1).
        // Line 1 (V=1, H~282): write 0x05 (sets brightness 5 for V=2).
        m.write(0x7e_1000, 0x82, 0, false); // Repeat mode, 2 lines
        m.write(0x7e_1001, 0x0f, 0, false);
        m.write(0x7e_1002, 0x05, 0, false);
        m.write(0x7e_1003, 0x00, 0, false); // Terminator
        for (reg, val) in [
            (0x4300, 0x00), // Direct, 1 byte
            (0x4301, 0x00), // B-bus $2100 (INIDISP)
            (0x4302, 0x00),
            (0x4303, 0x10),
            (0x4304, 0x7e),
            (0x420c, 0x01), // Enable HDMA ch0
        ] {
            m.write(reg, val, 0, false);
        }
    });

    let mut cap = VideoCapture::default();
    run_video_to(&mut sys, 1364 * 3, &mut cap);

    let last_inidisp = sys.snes_last_ppu_write(0x2100).unwrap();
    assert_eq!(last_inidisp.source(), BusSource::Hdma(0));
    assert_eq!(last_inidisp.value, 0x05);
    assert_eq!(last_inidisp.v, 1);

    let line1 = cap.line(1);
    let line2 = cap.line(2);
    assert_eq!(line1.len(), 256);
    assert_eq!(line2.len(), 256);
    // Line 1 prefix and suffix stay full white (brightness 15 -> 31,31,31 / 255,255,255).
    assert!(line1.iter().all(|&c| {
        pixel_bgr555(c) == 0x7fff
            && pixel_brightness(c) == 15
            && scale_bgr555(pixel_bgr555(c), pixel_brightness(c)) == (31, 31, 31)
            && pixel_to_rgb8(c) == [255, 255, 255]
    }));
    // Line 2 has brightness 5 -> channel value 10 on all three channels, RGB8 [82, 82, 82].
    assert!(line2.iter().all(|&c| {
        pixel_bgr555(c) == 0x7fff
            && pixel_brightness(c) == 5
            && scale_bgr555(pixel_bgr555(c), pixel_brightness(c)) == (10, 10, 10)
            && pixel_to_rgb8(c) == [82, 82, 82]
    }));
}

#[test]
fn play_and_exact_produce_bit_identical_state_and_video_digest() {
    // 65C816 program: set CGRAM[0] = $03E0 (green), enable display at brightness 15, then STP.
    let program: &[u8] = &[
        0xa9, 0x00, 0x8d, 0x21, 0x21, // LDA #$00; STA $2121 (CGADD=0)
        0xa9, 0xe0, 0x8d, 0x22, 0x21, // LDA #$E0; STA $2122 (CGRAM lo)
        0xa9, 0x03, 0x8d, 0x22, 0x21, // LDA #$03; STA $2122 (CGRAM hi)
        0xa9, 0x00, 0x8d, 0x2c, 0x21, // LDA #$00; STA $212C (TM=0)
        0xa9, 0x0f, 0x8d, 0x00, 0x21, // LDA #$0F; STA $2100 (INIDISP=$0F)
        0xdb, // STP
    ];

    let target = Time::snes_master(1364 * 3);

    // 1. Play execution via System::run_until.
    let mut play_sys = ppu_fixture(program);
    let mut play_slot = play_sys.slot();
    assert_eq!(
        play_sys.run_until(&mut Play, target, &mut play_slot),
        RunOutcome::Reached(target)
    );
    let play_state = positional_bytes(&play_sys);

    // 2. Exact execution via System::run_until(Inspect::trace(..., Exact)).
    let mut exact_sys = ppu_fixture(program);
    let mut exact_slot = exact_sys.slot();
    let mut exact_exec = Inspect::trace(Silent, TableKind::Exact);
    assert_eq!(
        exact_sys.run_until(&mut exact_exec, target, &mut exact_slot),
        RunOutcome::Reached(target)
    );
    let exact_state = positional_bytes(&exact_sys);
    assert_eq!(play_state, exact_state);

    // 3. Direct video capture (uninterrupted vs split across irregular cuts).
    let mut full_sys = ppu_fixture(program);
    let mut f_lines = [SourceLine::default(); 8];
    let mut f_spans = [SourceSpan::default(); 64];
    let mut f_codes = vec![PixelCode(0); 1024];
    let mut f_writer = FieldWriter::new(&mut f_lines, &mut f_spans, &mut f_codes);
    run_video_to(&mut full_sys, target.edge, &mut f_writer);
    assert_eq!(positional_bytes(&full_sys), play_state);
    let full_digest = vid2_digest(&full_sys, 1364, 0, target.edge, f_writer);

    let mut split_sys = ppu_fixture(program);
    let mut s_lines = [SourceLine::default(); 8];
    let mut s_spans = [SourceSpan::default(); 64];
    let mut s_codes = vec![PixelCode(0); 1024];
    let mut s_writer = FieldWriter::new(&mut s_lines, &mut s_spans, &mut s_codes);
    for cut in [300, 1364 + 92, 1364 + 501, 1364 * 2 + 123, target.edge] {
        run_video_to(&mut split_sys, cut, &mut s_writer);
    }
    assert_eq!(positional_bytes(&split_sys), play_state);
    let split_digest = vid2_digest(&split_sys, 1364, 0, target.edge, s_writer);
    assert_eq!(full_digest, split_digest);
}

#[test]
fn snes_debug_viewers_and_memory_spaces_are_read_only() {
    let mut sys = ppu_fixture(&[]);
    sys.with_machine(|m| {
        fill_solid_2bpp_tile(m, 0x1000, 2, 3);
        fill_solid_4bpp_tile(m, 0x2000, 4, 9);
        write_vram_word(m, 0x0800 + 3, 0x6c04); // tile 4, pal 3, prio, hflip
        m.ppu_ram.write_cgram_word(12, 0x03ff);
        set_oam_sprite(m, 5, 40, 12, 7, 0x26, true);
        m.write(0x2101, 0x20, 0, false); // 8x8 / 32x32
        m.write(0x2107, 0x08, 0, false); // BG1 map 0x0800
        m.write(0x210b, 0x02, 0, false); // BG1 char 0x2000
        m.write(0x212c, 0x11, 0, false);
    });
    run_video_to(&mut sys, 1, &mut ());

    let before = positional_bytes(&sys);

    assert_eq!(sys.snes_memory(Memory::Vram).len(), 0x1_0000);
    assert_eq!(sys.snes_memory(Memory::Cgram).len(), 512);
    assert_eq!(sys.snes_memory(Memory::Oam).len(), 544);
    assert_eq!(sys.snes_tile_2bpp(0x1000, 2), [[3; 8]; 8]);
    assert_eq!(sys.snes_tile_4bpp(0x2000, 4), [[9; 8]; 8]);
    assert_eq!(sys.snes_palette_bgr555()[12], 0x03ff);
    assert_eq!(sys.snes_palette_rgb8(15)[12], [255, 255, 0]);
    let layer = sys.snes_bg_layer(0).unwrap();
    assert_eq!(layer.map_base_word, 0x0800);
    assert_eq!(layer.char_base_word, 0x2000);
    assert!(layer.main_enabled);
    let tm = sys.snes_tilemap_entry(0, 3, 0).unwrap();
    assert_eq!(tm.tile, 4);
    assert_eq!(tm.palette, 3);
    assert!(tm.priority && tm.hflip && !tm.vflip);
    let sp = sys.snes_sprite_entry(5).unwrap();
    assert_eq!(
        (sp.x, sp.y, sp.tile, sp.width, sp.height),
        (40, 12, 7, 32, 32)
    );
    assert_eq!(sys.snes_evaluated_sprites().count, 0);

    // Inspection must never mutate machine state.
    assert_eq!(positional_bytes(&sys), before);
}

#[test]
fn play_equals_exact_modes_2_to_7_windows_math_hires_and_interlace() {
    // 65C816 program exercising Mode 5 hires, windows, color math, Mode 7 EXTBG,
    // mosaic, and interlace, then halting with STP.
    let program: &[u8] = &[
        0xa9, 0x00, 0x8d, 0x21, 0x21, // CGADD = 0
        0xa9, 0x1f, 0x8d, 0x22, 0x21, // CGRAM[0] lo = 0x1F (Red)
        0xa9, 0x00, 0x8d, 0x22, 0x21, // CGRAM[0] hi = 0x00
        0xa9, 0xe0, 0x8d, 0x22, 0x21, // CGRAM[1] lo = 0xE0 (Green)
        0xa9, 0x03, 0x8d, 0x22, 0x21, // CGRAM[1] hi = 0x03
        0xa9, 0x00, 0x8d, 0x22, 0x21, // CGRAM[2] lo = 0x00 (Blue)
        0xa9, 0x7c, 0x8d, 0x22, 0x21, // CGRAM[2] hi = 0x7C
        0xa9, 0x05, 0x8d, 0x05, 0x21, // BGMODE = Mode 5 (hires)
        0xa9, 0x11, 0x8d, 0x06, 0x21, // MOSAIC = size 2, BG1
        0xa9, 0x22, 0x8d, 0x23, 0x21, // W12SEL: W1 enable BG1/BG2
        0xa9, 0x20, 0x8d, 0x25, 0x21, // WOBJSEL: W1 enable color window
        0xa9, 0x10, 0x8d, 0x26, 0x21, // WH0 = 16
        0xa9, 0x80, 0x8d, 0x27, 0x21, // WH1 = 128
        0xa9, 0x03, 0x8d, 0x2c, 0x21, // TM = BG1 + BG2
        0xa9, 0x03, 0x8d, 0x2d, 0x21, // TS = BG1 + BG2
        0xa9, 0x01, 0x8d, 0x2e, 0x21, // TMW = BG1
        0xa9, 0x82, 0x8d, 0x30, 0x21, // CGWSEL: clip inside + sub screen math
        0xa9, 0x63, 0x8d, 0x31, 0x21, // CGADSUB: half add + backdrop + BG1 + BG2
        0xa9, 0xe8, 0x8d, 0x32, 0x21, // COLDATA = (8, 8, 8)
        0xa9, 0x09, 0x8d, 0x33, 0x21, // SETINI: interlace + pseudo-hires
        0xa9, 0x0f, 0x8d, 0x00, 0x21, // INIDISP = brightness 15, display ON
        0xdb, // STP
    ];

    let seed_vram = |sys: &mut System<Snes>| {
        sys.with_machine(|m| {
            for row in 0..8_u16 {
                write_vram_word(m, row, 0x55aa);
                write_vram_word(m, 0x0008 + row, 0x33cc);
            }
            // Also seed Mode 7 map/tile bytes in VRAM for subsequent Mode 7 check.
            for i in 0..64_u16 {
                m.ppu_ram.write_vram_high(64 + i, 0x81);
            }
            m.ppu_ram.write_vram_low(0, 1);
        });
    };

    let target = Time::snes_master(1364 * 4);

    // 1. Play execution via System::run_until.
    let mut play_sys = ppu_fixture(program);
    seed_vram(&mut play_sys);
    let mut play_slot = play_sys.slot();
    assert_eq!(
        play_sys.run_until(&mut Play, target, &mut play_slot),
        RunOutcome::Reached(target)
    );
    let play_state = positional_bytes(&play_sys);

    // 2. Exact execution via System::run_until(Inspect::trace(..., Exact)).
    let mut exact_sys = ppu_fixture(program);
    seed_vram(&mut exact_sys);
    let mut exact_slot = exact_sys.slot();
    let mut exact_exec = Inspect::trace(Silent, TableKind::Exact);
    assert_eq!(
        exact_sys.run_until(&mut exact_exec, target, &mut exact_slot),
        RunOutcome::Reached(target)
    );
    assert_eq!(play_state, positional_bytes(&exact_sys));

    // 3. Uninterrupted vs irregular mid-dot split SnesAvStage run -> identical VID2 & AUD1 digests.
    let mut full_sys = ppu_fixture(program);
    seed_vram(&mut full_sys);
    let mut full_stage = SnesAvStage::new();
    let _ = full_stage.begin_field(&full_sys);
    assert_eq!(
        full_stage.run_to(&mut full_sys, target, DebugRequest::default(), &mut ()),
        StopOutcome::Reached(target)
    );
    assert_eq!(positional_bytes(&full_sys), play_state);
    let full_pub = full_stage.finish(&full_sys).unwrap();
    let full_vid = full_pub.video_digest.expect("complete VID2 digest");
    let full_aud = full_pub.audio_digest.expect("complete AUD1 digest");
    assert_eq!(full_pub.video.source, SourceId::SnesPpu);
    assert_eq!(full_pub.pixel_aspect, SNES_PIXEL_ASPECT_RATIO);
    assert_eq!(full_pub.buffer_pixel_aspect, SNES_HIRES_PIXEL_ASPECT_RATIO);

    let mut split_sys = ppu_fixture(program);
    seed_vram(&mut split_sys);
    let mut split_stage = SnesAvStage::new();
    let _ = split_stage.begin_field(&split_sys);
    for edge in [
        1364 + 93,
        1364 + 95,
        1364 + 409,
        1364 * 2 + 123,
        1364 * 3 + 777,
        target.edge,
    ] {
        let cut = Time::snes_master(edge);
        assert_eq!(
            split_stage.run_to(&mut split_sys, cut, DebugRequest::default(), &mut ()),
            StopOutcome::Reached(cut)
        );
    }
    assert_eq!(positional_bytes(&split_sys), play_state);
    let split_pub = split_stage.finish(&split_sys).unwrap();
    assert_eq!(split_pub.video_digest, Some(full_vid));
    assert_eq!(split_pub.audio_digest, Some(full_aud));
}

#[test]
#[allow(clippy::too_many_lines)]
fn mixed_256_512_vid2_presentation_8_7_par() {
    // 1. Mixed 256/512 field with mid-line pseudo-hires switch at H=100 (Fixture 7).
    let mut sys = ppu_fixture(&[]);
    {
        sys.with_machine(|m| {
            fill_solid_2bpp_tile(m, 0x2000, 1, 1);
            for t in 2..=3_u16 {
                for row in 0..8_u16 {
                    write_vram_word(m, 0x3000 + t * 16 + row, 0x55aa);
                    write_vram_word(m, 0x3000 + t * 16 + 8 + row, 0x0000);
                }
            }
            for col in 0..32_u16 {
                write_vram_word(m, col, 1);
                write_vram_word(m, 0x0400 + col, 2);
                write_vram_word(m, 0x0800 + col, (1 << 10) | 1);
                write_vram_word(m, 0x0c00 + col, (2 << 10) | 1);
            }
            m.ppu_ram.write_cgram_word(1, 0x001f); // Red
            m.ppu_ram.write_cgram_word(2, 0x7c00); // Blue
            m.ppu_ram.write_cgram_word(5, 0x03e0); // Green (BG1 pal 1)
            m.ppu_ram.write_cgram_word(9, 0x7c00); // Blue (BG1 pal 2)
            m.ppu_ram.write_cgram_word(33, 0x001f); // Red (Mode 0 BG2)

            for (reg, val) in [
                (0x2105_u16, 0x00),
                (0x2107, 0x08),
                (0x2108, 0x00),
                (0x210b, 0x22),
                (0x210e, 0xff),
                (0x210e, 0x03),
                (0x2110, 0xff),
                (0x2110, 0x03),
                (0x212c, 0x01),
                (0x212d, 0x00),
                (0x2100, 0x0f),
            ] {
                m.write(u32::from(reg), val, 0, false);
            }
        });
    }

    let mut stage = SnesAvStage::new();
    let _ = stage.begin_field(&sys);
    // Line 1: Mode 0 low-res Green.
    let _ = stage.run_to(
        &mut sys,
        Time::snes_master(1364 * 2),
        DebugRequest::default(),
        &mut (),
    );
    // Line 2: Mode 5 hires Red/Blue.
    sys.with_machine(|m| m.write(0x2105, 0x05, 1364 * 2, false));
    sys.with_machine(|m| m.write(0x2107, 0x04, 1364 * 2, false));
    sys.with_machine(|m| m.write(0x210b, 0x03, 1364 * 2, false));
    sys.with_machine(|m| m.write(0x212d, 0x01, 1364 * 2, false));
    let _ = stage.run_to(
        &mut sys,
        Time::snes_master(1364 * 3),
        DebugRequest::default(),
        &mut (),
    );
    // Line 3: Pseudo-hires Red sub / Blue main.
    sys.with_machine(|m| m.write(0x2105, 0x00, 1364 * 3, false));
    sys.with_machine(|m| m.write(0x2107, 0x0c, 1364 * 3, false));
    sys.with_machine(|m| m.write(0x210b, 0x22, 1364 * 3, false));
    sys.with_machine(|m| m.write(0x212d, 0x02, 1364 * 3, false));
    sys.with_machine(|m| m.write(0x2133, 0x08, 1364 * 3, false));
    let _ = stage.run_to(
        &mut sys,
        Time::snes_master(1364 * 4),
        DebugRequest::default(),
        &mut (),
    );
    // Line 4: Start low-res, switch pseudo-hires ON after H=100 (t=1364*4 + 400).
    sys.with_machine(|m| m.write(0x2133, 0x00, 1364 * 4, false));
    let _ = stage.run_to(
        &mut sys,
        Time::snes_master(1364 * 4 + 401),
        DebugRequest::default(),
        &mut (),
    );
    sys.with_machine(|m| m.write(0x2133, 0x08, 1364 * 4 + 400, false));
    let _ = stage.run_to(
        &mut sys,
        Time::snes_master(1364 * 5),
        DebugRequest::default(),
        &mut (),
    );

    let published = stage.finish(&sys).unwrap();
    assert_eq!(published.video.source, SourceId::SnesPpu);
    assert_eq!(published.video.lines.len(), 4);
    // Line 1: 1 span (period 4, count 256); Line 2 & 3: 1 span (period 2, count 512);
    // Line 4: 2 spans (period 4 count 79 + period 2 count 354).
    assert_eq!(published.video.lines[0].span_count, 1);
    assert_eq!(published.video.spans[0].period, 4);
    assert_eq!(published.video.spans[0].count, 256);
    assert_eq!(published.video.lines[1].span_count, 1);
    assert_eq!(published.video.spans[1].period, 2);
    assert_eq!(published.video.spans[1].count, 512);
    assert_eq!(published.video.lines[3].span_count, 2);
    let l4_first = usize::try_from(published.video.lines[3].first_span).unwrap();
    assert_eq!(published.video.spans[l4_first].period, 4);
    assert_eq!(published.video.spans[l4_first].count, 79);
    assert_eq!(published.video.spans[l4_first + 1].period, 2);
    assert_eq!(published.video.spans[l4_first + 1].count, 354);

    // Present into 512-wide integer RGB8 buffer and verify 8:7 PAR metadata.
    let mut present = SnesPresentBuffer::new();
    let info = present.present_field(&published.video, published.overscan);
    assert_eq!(info.width, 512);
    assert_eq!(info.height, 448);
    assert_eq!(info.pixel_aspect, PixelAspectRatio { num: 8, den: 7 });
    assert_eq!(
        info.buffer_pixel_aspect,
        PixelAspectRatio { num: 4, den: 7 }
    );
    // Line 1 (progressive -> doubled into rows 0 and 1): solid Green.
    assert!(present.row(0).unwrap().iter().all(|&p| p == [0, 255, 0]));
    assert!(present.row(1).unwrap().iter().all(|&p| p == [0, 255, 0]));
    // Line 2 (row 2): Mode 5 alternating Red/Blue.
    assert_eq!(present.row(2).unwrap()[0], [255, 0, 0]);
    assert_eq!(present.row(2).unwrap()[1], [0, 0, 255]);
    // Line 4 (row 6): 158 Blue (79 duplicated) + 354 alternating Red/Blue!
    let row6 = present.row(6).unwrap();
    assert!(row6[..158].iter().all(|&p| p == [0, 0, 255]));
    assert_eq!(row6[158], [255, 0, 0]);
    assert_eq!(row6[159], [0, 0, 255]);
}

#[test]
fn snes_interlaced_field_presents_one_row_per_line() {
    let all = LayerMask::ALL;
    let hidden = LayerMask { main: 0, sub: 0 };
    for (setini, lines) in [(0x01, 224u16), (0x05, 239)] {
        let mut sys = ppu_fixture(&[]);
        sys.with_machine(|m| m.write(0x2133, setini, 0, false));
        sys.with_machine(|m| m.write(0x2100, 0x0f, 0, false));
        let mut stage = SnesAvStage::new();
        let mut present = SnesPresentBuffer::new();
        let mut doubled = SnesPresentBuffer::new();
        let mut start = 0;
        for parity in [Parity::Even, Parity::Odd, Parity::Even] {
            let field = stage.begin_field(&sys);
            let rasters = if parity == Parity::Even { 263 } else { 262 };
            assert_eq!(field.target, Time::snes_master(start + 1364 * rasters));
            // The backdrop changes along the field, so no two halves are equal.
            let step = (field.target.edge - start) / 8;
            for part in 0..8u16 {
                sys.with_machine(|m| m.ppu_ram.write_cgram_word(0, 0x0421 * (part + 1)));
                let _ = stage.run_to(
                    &mut sys,
                    Time::snes_master(start + step * u64::from(part + 1)),
                    DebugRequest::default(),
                    &mut (),
                );
            }
            assert_eq!(
                stage.run_field(&mut sys, DebugRequest::default(), &mut ()),
                StopOutcome::Reached(field.target)
            );
            start = field.target.edge;
            let published = stage.finish(&sys).unwrap();
            assert_eq!(published.video.info.parity, parity);
            assert!(published.video.info.complete && published.video.info.aligned);
            // The same lines as a progressive picture are the witness.
            let progressive = Field {
                info: FieldInfo {
                    parity: Parity::Progressive,
                    ..published.video.info
                },
                ..published.video
            };
            for mask in [hidden, all] {
                let native = present.present_field_with_layer_mask(
                    &published.video,
                    published.overscan,
                    mask,
                    &sys,
                );
                let whole = doubled.present_field_with_layer_mask(
                    &progressive,
                    published.overscan,
                    mask,
                    &sys,
                );
                assert_eq!((native.height, native.visible_lines), (lines, lines));
                assert_eq!((whole.height, whole.visible_lines), (2 * lines, lines));
                for line in 0..usize::from(lines) {
                    assert_eq!(present.row(line), doubled.row(2 * line), "line {line}");
                    assert_eq!(present.row(line), doubled.row(2 * line + 1), "line {line}");
                }
            }
            assert_ne!(present.row(0), present.row(usize::from(lines) - 1));
        }

        // A field without its last lines shows black there, not older rows.
        let _ = stage.begin_field(&sys);
        let _ = stage.run_field(&mut sys, DebugRequest::default(), &mut ());
        let mut cut = stage.finish(&sys).unwrap().video;
        cut.lines = &cut.lines[..100];
        let _ = present.present_field(&cut, lines == 239);
        assert_ne!(present.row(50).unwrap()[0], [0; 3]);
        assert_eq!(present.row(200).unwrap()[0], [0; 3]);
    }
}

#[test]
#[allow(clippy::too_many_lines)]
#[allow(clippy::similar_names)]
fn av_prefix_staging_internal_stop_replay_vs_incomplete_external_file_restore() {
    let make = || {
        let mut sys = ppu_fixture(&[]);
        sys.with_machine(|m| {
            m.ppu_ram.write_cgram_word(0, 0x03e0); // Green backdrop
            m.write(0x212c, 0x00, 0, false);
            m.write(0x2100, 0x0f, 0, false);
        });
        sys
    };

    // 1. Uninterrupted reference Field 0 (357,368 master clocks).
    let mut ref_sys = make();
    assert!(ref_sys.snes_at_field_boundary());
    let mut ref_stage = SnesAvStage::new();
    let ref_field = ref_stage.begin_field(&ref_sys);
    assert!(ref_field.opened_on_edge && ref_field.complete);
    assert_eq!(ref_field.target, Time::snes_master(357_368));
    assert_eq!(
        ref_stage.run_field(&mut ref_sys, DebugRequest::default(), &mut ()),
        StopOutcome::Reached(ref_field.target)
    );
    let ref_state = positional_bytes(&ref_sys);
    let ref_pub = ref_stage.finish(&ref_sys).unwrap();
    assert!(ref_pub.video.info.complete);
    assert!(ref_pub.video.info.aligned);
    assert!(ref_pub.audio_complete);
    let ref_vid_digest = ref_pub
        .video_digest
        .expect("complete reference VID2 digest");
    let ref_aud_digest = ref_pub
        .audio_digest
        .expect("complete reference AUD1 digest");

    // 2. Internal stop/replay with staged A/V prefix at mid-field cut (V=10, H=100).
    let mid_cut = Time::snes_master(1364 * 10 + 400);
    let mut live = make();
    let mut live_stage = SnesAvStage::new();
    let _ = live_stage.begin_field(&live);
    let stop_req = DebugRequest {
        edges: &[mid_cut],
        ..DebugRequest::default()
    };
    let stop = match live_stage.run_field(&mut live, stop_req, &mut ()) {
        StopOutcome::Stopped(stop) => stop,
        other => panic!("expected synthetic edge stop, got {other:?}"),
    };
    assert_eq!(stop.cut, mid_cut);
    assert!(!live.snes_at_field_boundary());

    // Capture internal A/V prefix + Slot + external File image at the mid-field cut.
    let prefix = live_stage.snapshot_prefix().unwrap();
    let mut slot = live.slot();
    live.save(&mut slot).unwrap();

    let mut scratch = live.state_scratch();
    let (size, entries) = live.snes_file_requirements(&mut scratch).unwrap();
    let mut file_buf = vec![0; size];
    let file_len = live.save_snes_file(&mut file_buf, &mut scratch).unwrap();

    // Advance past the cut to dirty both machine and staged arenas, then rewind and replay!
    let _ = live_stage.run_to(
        &mut live,
        Time::snes_master(1364 * 12),
        DebugRequest {
            resume: stop.resume,
            ..DebugRequest::default()
        },
        &mut (),
    );
    live.load(&mut slot).unwrap();
    live_stage.restore_prefix(prefix);
    assert_eq!(
        live_stage.run_field(&mut live, DebugRequest::default(), &mut ()),
        StopOutcome::Reached(ref_field.target)
    );
    let replay_pub = live_stage.finish(&live).unwrap();
    assert!(replay_pub.video.info.complete);
    assert!(replay_pub.video.info.aligned);
    assert!(replay_pub.audio_complete);
    assert_eq!(replay_pub.video_digest, Some(ref_vid_digest));
    assert_eq!(replay_pub.audio_digest, Some(ref_aud_digest));
    assert_eq!(positional_bytes(&live), ref_state);

    // 3. External mid-field File restore WITHOUT its staged A/V prefix MUST report incomplete!
    let mut external = make();
    let _ = external
        .load_snes_file(
            &file_buf[..file_len],
            &mut scratch,
            &mut Directory::new(entries),
        )
        .unwrap();
    assert_eq!(external.cut(), mid_cut);
    assert!(!external.snes_at_field_boundary());

    let mut ext_stage = SnesAvStage::new();
    let ext_field = ext_stage.on_external_file_restore(&external);
    assert!(!ext_field.opened_on_edge);
    assert!(!ext_field.complete);
    assert_eq!(
        ext_field.start_cut,
        Some(FieldCut {
            raster: 10,
            offset: 400,
            line_ticks: 1364,
        })
    );
    assert_eq!(ext_field.target, ref_field.target);
    assert_eq!(
        ext_stage.run_field(&mut external, DebugRequest::default(), &mut ()),
        StopOutcome::Reached(ref_field.target)
    );
    let ext_pub = ext_stage.finish(&external).unwrap();
    assert!(
        !ext_pub.video.info.complete,
        "external mid-field File restore without prefix must be marked incomplete"
    );
    assert!(!ext_pub.audio_complete);
    assert_eq!(ext_pub.video_digest, None);
    assert_eq!(ext_pub.video.digest(), None);
    assert_eq!(ext_pub.audio_digest, None);
    assert_eq!(ext_pub.video.info.start_cut, ext_field.start_cut);
    // Missing prefix offset preserved on the first emitted scanline; old pixels never redrawn.
    assert_eq!(ext_pub.video.lines[0].raster, 10);
    assert_eq!(ext_pub.video.spans[0].start, 400);
    // Machine continuation still reaches the exact same canonical end-of-field state.
    assert_eq!(positional_bytes(&external), ref_state);

    // The following field (Field 1) starts on the natural wrap boundary and IS complete!
    assert!(external.snes_at_field_boundary());
    let f1 = ext_stage.begin_field(&external);
    assert!(f1.opened_on_edge && f1.complete);
    assert_eq!(f1.target, Time::snes_master(357_368 + 357_364));
    assert_eq!(
        ext_stage.run_field(&mut external, DebugRequest::default(), &mut ()),
        StopOutcome::Reached(f1.target)
    );
    let f1_pub = ext_stage.finish(&external).unwrap();
    assert!(f1_pub.video.info.complete && f1_pub.video.info.aligned);
    assert!(f1_pub.audio_complete);
    assert!(f1_pub.video_digest.is_some());
    assert!(f1_pub.audio_digest.is_some());
}

#[test]
fn raster_capture_preserves_field_digests_and_observes_an_external_latch() {
    use crate::snes::{DebugObserver, LatchSource, RasterEvent, RasterEventKind};

    #[derive(Default)]
    struct Capture(Vec<RasterEvent>);

    impl DebugObserver for Capture {
        fn wants_raster_events(&self) -> bool {
            true
        }

        fn raster_event(&mut self, event: RasterEvent) {
            self.0.push(event);
        }
    }

    let run = |observer: &mut dyn DebugObserver| {
        let mut system = ppu_fixture(&[0xdb]);
        assert!(system.snes_schedule_external_latch(2, 400));
        let mut stage = SnesAvStage::new();
        assert!(matches!(
            stage.run_field(&mut system, DebugRequest::default(), observer),
            StopOutcome::Reached(_)
        ));
        let field = stage.finish(&system).unwrap();
        (
            field.video_digest.unwrap(),
            field.audio_digest.unwrap(),
            positional_bytes(&system),
        )
    };
    let mut capture = Capture::default();
    assert_eq!(run(&mut ()), run(&mut capture));
    assert!(capture.0.iter().any(|event| {
        event.kind
            == RasterEventKind::Latch {
                source: LatchSource::External,
                access: None,
            }
            && (event.beam.line, event.beam.dot) == (2, 100)
    }));
}
