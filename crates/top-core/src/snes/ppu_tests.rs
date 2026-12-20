// SPDX-License-Identifier: MPL-2.0
//! ADR-0028 acceptance gates, `Play == Exact`, HDMA witness, and viewer tests for `top-sppu`.

use alloc::{vec, vec::Vec};
use top_bus::av::{FieldWriter, FrameSink, PixelCode, SourceId, SourceLine, SourceSpan, Span};
use top_sppu::{pixel_bgr555, pixel_brightness, pixel_to_rgb8, scale_bgr555};
use top_state::file::Directory;
use top_time::Time;

use super::{
    Board, DebugRequest, Memory, SNES_VIDEO_SOURCE, Snes, StopOutcome,
    board::PowerOnPolicy,
    machine::Machine,
    tests::{INSTANCE, LOROM},
    witness::BusSource,
};
use crate::{Inspect, Play, RunOutcome, Silent, System, TableKind};

#[derive(Default, Debug, Eq, PartialEq)]
struct VideoCapture {
    lines: Vec<(u16, Vec<PixelCode>)>,
}

impl FrameSink for VideoCapture {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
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
        sys.machine.sys.state.startup = u64::MAX;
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
fn adr0028_gate1_fetch_boundary_cut_and_restore() {
    let make = || {
        let mut sys = ppu_fixture(&[]);
        let m = &mut sys.machine.sys;
        fill_solid_2bpp_tile(m, 0x2000, 1, 1);
        fill_solid_2bpp_tile(m, 0x2000, 2, 2);
        for col in 0..32_u16 {
            write_vram_word(m, col, 1);
            write_vram_word(m, 0x0400 + col, 2);
        }
        m.ppu_ram.write_cgram_word(1, 0x001f); // Red
        m.ppu_ram.write_cgram_word(2, 0x03e0); // Green
        for (reg, val) in [
            (0x2105, 0x00),
            (0x2107, 0x00),
            (0x210b, 0x02),
            (0x210e, 0xff),
            (0x210e, 0x03),
            (0x212c, 0x01),
            (0x2100, 0x0f),
        ] {
            m.write(u32::from(reg), val, 0, false);
        }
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
        ref_sys.machine.sys.write(0x2107, 0x04, write_at, false);
        run_video_to(&mut ref_sys, end, &mut ref_writer);
        let ref_state = positional_bytes(&ref_sys);
        let ref_digest = vid2_digest(&ref_sys, 1364, 0, end, ref_writer);

        // Also verify pixel values directly.
        let mut cap = VideoCapture::default();
        let mut check_sys = make();
        run_video_to(&mut check_sys, write_at + 1, &mut cap);
        check_sys.machine.sys.write(0x2107, 0x04, write_at, false);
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
        split.machine.sys.write(0x2107, 0x04, write_at, false);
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
        let m = &mut sys.machine.sys;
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
    let m = &mut sys40.machine.sys;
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
    run_video_to(&mut sys40, 1364, &mut ());
    let eval = sys40.snes_evaluated_sprites();
    assert!(!eval.range_overflow);
    assert!(eval.time_overflow);
    assert_eq!(eval.fetched_tiles, 34);
    assert_ne!(sys40.snes_peek(0x213e).unwrap() & 0x80, 0);
}

#[test]
fn adr0028_gate3_midline_cgram_restore() {
    let make = || {
        let mut sys = ppu_fixture(&[]);
        let m = &mut sys.machine.sys;
        m.ppu_ram.write_cgram_word(0, 0x001f); // Initial red backdrop
        m.ppu_ram.write_cgram_word(0x37, 0x1234); // Sentinel
        m.write(0x212c, 0x00, 0, false);
        m.write(0x2100, 0x0f, 0, false);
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
    ref_sys.machine.sys.write(0x2121, 0x37, t_cgadd, false);
    run_video_to(&mut ref_sys, t_low + 1, &mut ref_writer);
    ref_sys.machine.sys.write(0x2122, 0x00, t_low, false);
    run_video_to(&mut ref_sys, t_high + 1, &mut ref_writer);
    ref_sys.machine.sys.write(0x2122, 0x7c, t_high, false);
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
    split.machine.sys.write(0x2121, 0x37, t_cgadd, false);
    run_video_to(&mut split, t_low + 1, &mut writer);
    split.machine.sys.write(0x2122, 0x00, t_low, false);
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
        split.machine.sys.write(0x2122, 0x7c, t_high, false);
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
    sys.machine.sys.write(0x2121, 0x37, t_cgadd, false);
    run_video_to(&mut sys, t_low + 1, &mut cap);
    sys.machine.sys.write(0x2122, 0x00, t_low, false);
    run_video_to(&mut sys, t_high + 1, &mut cap);
    sys.machine.sys.write(0x2122, 0x7c, t_high, false);
    run_video_to(&mut sys, end, &mut cap);
    let line1 = cap.line(1);
    assert!(line1[..=78].iter().all(|&c| pixel_bgr555(c) == 0x001f));
    assert!(line1[79..].iter().all(|&c| pixel_bgr555(c) == 0x7c00));
}

#[test]
fn hdma_brightness_witness_fixture5() {
    let mut sys = ppu_fixture(&[]);
    let m = &mut sys.machine.sys;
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
    let m = &mut sys.machine.sys;
    fill_solid_2bpp_tile(m, 0x1000, 2, 3);
    fill_solid_4bpp_tile(m, 0x2000, 4, 9);
    write_vram_word(m, 0x0800 + 3, 0x6c04); // tile 4, pal 3, prio, hflip
    m.ppu_ram.write_cgram_word(12, 0x03ff);
    set_oam_sprite(m, 5, 40, 12, 7, 0x26, true);
    m.write(0x2101, 0x20, 0, false); // 8x8 / 32x32
    m.write(0x2107, 0x08, 0, false); // BG1 map 0x0800
    m.write(0x210b, 0x02, 0, false); // BG1 char 0x2000
    m.write(0x212c, 0x11, 0, false);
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
