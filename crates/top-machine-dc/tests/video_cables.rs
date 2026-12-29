// SPDX-License-Identifier: MPL-2.0
//! Dreamcast video test-program checks per cable type and broadcast standard
//! (`TST-02`, `docs/research/dc/test-programs.md` R-08 `[P]`, `BRD-08`).
//!
//! Runs project-authored synthetic video programs across all three Dreamcast
//! cable types (**Composite**, **RGB**, **VGA**) and **50 Hz / 60 Hz**
//! broadcast configurations to verify:
//! 1. Cable sense and broadcast-standard pin readback on `SH-4` `PDTRA`
//!    (`BRD-08`).
//! 2. Offered and selected `SPG` video modes per cable (non-interlaced 31 kHz
//!    `VGA` 640×480, interlaced and progressive 15 kHz `NTSC` 60 Hz / `PAL`
//!    50 Hz over `Composite` and `RGB`).
//! 3. Field cadence, interlace parity alternation, and visible raster /
//!    overscan geometry on emitted `FrameSink` fields.
//! 4. Synchronized audio-cue-to-visible-frame alignment (clean-room synthetic
//!    check inspired by 240p Test Suite Audio Sync in R-08).
mod common;

use core::num::NonZeroU64;

use common::{CORE, CORE_REGS, MASK_6, NOP, NORMAL, Program, RAM, run, word};
use top_bus::av::{
    Field, FieldWriter, FrameSink, Parity, PcmBatch, PixelCode, SourceId, SourceLine, SourceSpan,
    Span, VideoStandard,
};
use top_core::{Play, RunOutcome, System};
use top_dc::{Broadcast, Cable, ConsoleProfile, ConsoleRegion};
use top_holly::sb::normal;
use top_machine_dc::{Dc, DcExt, Machine};
use top_state::Slot;
use top_time::{DcTimebase, Time};

/// Ticks of one 27 MHz video clock (`14_896` ticks on `DcTimebase`).
const PIXEL: u64 = DcTimebase::VIDEO_CLOCK;
const HOST_SAMPLE: u64 = DcTimebase::HOST_SAMPLE;
const FB_R_CTRL: u32 = CORE_REGS + 0x044;
const PDTRA: u32 = 0xFF80_0030;
const CABLE_AND_STANDARD_MASK: u32 = 0x031C;

const BLANK: PixelCode = PixelCode::rgb888(SourceId::DcHolly, None);
const BORDER_RGB: [u8; 3] = [0x12, 0x34, 0x56];
const BORDER_REG: u32 = 0x0012_3456;
const WHITE_565: PixelCode = PixelCode::rgb888(SourceId::DcHolly, Some([0xF8, 0xFC, 0xF8]));

const fn pair(high: u32, low: u32) -> u32 {
    (high << 16) | low
}

const fn fb_size(modulus: u32, lines_minus_one: u32, words_minus_one: u32) -> u32 {
    (modulus << 20) | (lines_minus_one << 10) | words_minus_one
}

const fn colour(red: u8, green: u8, blue: u8) -> PixelCode {
    PixelCode::rgb888(SourceId::DcHolly, Some([red, green, blue]))
}

const VGA_480P_REGS: [(u32, u32); 12] = [
    (CORE_REGS + 0x0D8, pair(524, 857)), // SPG_LOAD: 525 lines, 858 clocks
    (CORE_REGS + 0x0D0, 0x100),          // SPG_CONTROL: progressive sync out
    (CORE_REGS + 0x0D4, pair(126, 837)), // SPG_HBLANK: visible 126..837
    (CORE_REGS + 0x0DC, pair(36, 516)),  // SPG_VBLANK: visible 36..516
    (CORE_REGS + 0x0CC, pair(10, 520)),  // SPG_VBLANK_INT
    (CORE_REGS + 0x0EC, 172),            // VO_STARTX
    (CORE_REGS + 0x0F0, pair(40, 40)),   // VO_STARTY
    (CORE_REGS + 0x0E8, 0x0016_0000),    // VO_CONTROL: single pixel
    (CORE_REGS + 0x05C, fb_size(1, 479, 319)),
    (CORE_REGS + 0x050, 0),
    (CORE_REGS + 0x040, BORDER_REG),
    (FB_R_CTRL, 0x0080_0005), // 27 MHz undivided clock, RGB565, enable
];

const NTSC_480I_REGS: [(u32, u32); 13] = [
    (CORE_REGS + 0x0D8, pair(524, 857)), // SPG_LOAD: 525 frame lines, 858 clocks
    (CORE_REGS + 0x0D0, 0x150),          // SPG_CONTROL: NTSC + interlace
    (CORE_REGS + 0x0D4, pair(126, 837)),
    (CORE_REGS + 0x0DC, pair(36, 516)),
    (CORE_REGS + 0x0CC, pair(10, 260)),
    (CORE_REGS + 0x0EC, 164),
    (CORE_REGS + 0x0F0, pair(18, 18)),
    (CORE_REGS + 0x0E8, 0x0016_0100), // pixel double (320 px -> 640 clocks)
    (CORE_REGS + 0x05C, fb_size(161, 239, 159)),
    (CORE_REGS + 0x050, 0),
    (CORE_REGS + 0x054, 640),
    (CORE_REGS + 0x040, BORDER_REG),
    (FB_R_CTRL, 0x0000_0005), // 13.5 MHz divided clock, RGB565, enable
];

const NTSC_240P_REGS: [(u32, u32); 12] = [
    (CORE_REGS + 0x0D8, pair(262, 857)), // SPG_LOAD: 263 progressive lines
    (CORE_REGS + 0x0D0, 0x140),          // SPG_CONTROL: NTSC, non-interlaced
    (CORE_REGS + 0x0D4, pair(126, 837)),
    (CORE_REGS + 0x0DC, pair(16, 258)), // lines 16..18 top overscan border
    (CORE_REGS + 0x0CC, pair(10, 258)),
    (CORE_REGS + 0x0EC, 164),
    (CORE_REGS + 0x0F0, pair(18, 18)),
    (CORE_REGS + 0x0E8, 0x0016_0100),
    (CORE_REGS + 0x05C, fb_size(1, 239, 159)),
    (CORE_REGS + 0x050, 0),
    (CORE_REGS + 0x040, BORDER_REG),
    (FB_R_CTRL, 0x0000_0005),
];

const PAL_576I_REGS: [(u32, u32); 13] = [
    (CORE_REGS + 0x0D8, pair(624, 863)), // SPG_LOAD: 625 frame lines, 864 clocks
    (CORE_REGS + 0x0D0, 0x190),          // SPG_CONTROL: PAL + interlace
    (CORE_REGS + 0x0D4, pair(126, 843)),
    (CORE_REGS + 0x0DC, pair(40, 616)), // frame lines 40..616 -> field 20..308
    (CORE_REGS + 0x0CC, pair(10, 308)),
    (CORE_REGS + 0x0EC, 164),
    (CORE_REGS + 0x0F0, pair(44, 44)), // 240 active lines centered in 288
    (CORE_REGS + 0x0E8, 0x0016_0100),
    (CORE_REGS + 0x05C, fb_size(161, 239, 159)),
    (CORE_REGS + 0x050, 0),
    (CORE_REGS + 0x054, 640),
    (CORE_REGS + 0x040, BORDER_REG),
    (FB_R_CTRL, 0x0000_0005),
];

const PAL_288P_REGS: [(u32, u32); 12] = [
    (CORE_REGS + 0x0D8, pair(312, 863)), // SPG_LOAD: 313 progressive lines
    (CORE_REGS + 0x0D0, 0x180),          // SPG_CONTROL: PAL, non-interlaced
    (CORE_REGS + 0x0D4, pair(126, 843)),
    (CORE_REGS + 0x0DC, pair(20, 308)), // visible lines 20..308 (288 lines)
    (CORE_REGS + 0x0CC, pair(10, 308)),
    (CORE_REGS + 0x0EC, 164),
    (CORE_REGS + 0x0F0, pair(44, 44)), // 240 active lines (44..284), 24-line borders
    (CORE_REGS + 0x0E8, 0x0016_0100),
    (CORE_REGS + 0x05C, fb_size(1, 239, 159)),
    (CORE_REGS + 0x050, 0),
    (CORE_REGS + 0x040, BORDER_REG),
    (FB_R_CTRL, 0x0000_0005),
];

/// Offered `SPG` video modes for the synthetic cable test program.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum VideoMode {
    /// 31 kHz non-interlaced `VGA` 640×480 @ 59.94 Hz (27 MHz pixel clock).
    Vga480p60,
    /// 15 kHz interlaced `NTSC` 480i @ 59.94 Hz (13.5 MHz pixel clock).
    Ntsc480i60,
    /// 15 kHz progressive `NTSC` 240p @ 59.82 Hz (13.5 MHz pixel clock).
    Ntsc240p60,
    /// 15 kHz interlaced `PAL` 576i @ 50.00 Hz (13.5 MHz pixel clock).
    Pal576i50,
    /// 15 kHz progressive `PAL` 288p @ 49.92 Hz (13.5 MHz pixel clock).
    Pal288p50,
}

impl VideoMode {
    /// Modes a Dreamcast video test program offers for a given `(cable, broadcast)`.
    const fn offered(cable: Cable, broadcast: Broadcast) -> &'static [Self] {
        match (cable, broadcast) {
            (Cable::Vga, _) => &[Self::Vga480p60],
            (Cable::Rgb | Cable::Composite, Broadcast::Pal) => &[Self::Pal576i50, Self::Pal288p50],
            (Cable::Rgb | Cable::Composite, _) => &[Self::Ntsc480i60, Self::Ntsc240p60],
        }
    }

    const fn registers(self) -> &'static [(u32, u32)] {
        match self {
            Self::Vga480p60 => &VGA_480P_REGS,
            Self::Ntsc480i60 => &NTSC_480I_REGS,
            Self::Ntsc240p60 => &NTSC_240P_REGS,
            Self::Pal576i50 => &PAL_576I_REGS,
            Self::Pal288p50 => &PAL_288P_REGS,
        }
    }

    const fn expected_standard(self) -> VideoStandard {
        match self {
            Self::Vga480p60 | Self::Ntsc480i60 | Self::Ntsc240p60 => VideoStandard::Ntsc,
            Self::Pal576i50 | Self::Pal288p50 => VideoStandard::Pal,
        }
    }

    const fn clocks_per_line(self) -> u64 {
        match self {
            Self::Vga480p60 | Self::Ntsc480i60 | Self::Ntsc240p60 => 858,
            Self::Pal576i50 | Self::Pal288p50 => 864,
        }
    }

    const fn clock_divider(self) -> u64 {
        match self {
            Self::Vga480p60 => 1,
            Self::Ntsc480i60 | Self::Ntsc240p60 | Self::Pal576i50 | Self::Pal288p50 => 2,
        }
    }

    const fn active_start_line(self) -> usize {
        match self {
            Self::Vga480p60 => 40,
            Self::Ntsc480i60 | Self::Ntsc240p60 => 18,
            Self::Pal576i50 | Self::Pal288p50 => 44,
        }
    }

    const fn top_border_line(self) -> usize {
        match self {
            Self::Vga480p60 => 38,
            Self::Ntsc480i60 => 19, // checked via horizontal overscan on active line
            Self::Ntsc240p60 => 16,
            Self::Pal576i50 | Self::Pal288p50 => 24,
        }
    }

    const fn hblank_visible_clocks(self) -> (u64, u64) {
        match self {
            Self::Vga480p60 | Self::Ntsc480i60 | Self::Ntsc240p60 => (126, 837),
            Self::Pal576i50 | Self::Pal288p50 => (126, 843),
        }
    }

    const fn field_ticks_nominal(self) -> u64 {
        let lines = match self {
            Self::Vga480p60 => 525,
            Self::Ntsc480i60 | Self::Ntsc240p60 => 263,
            Self::Pal576i50 | Self::Pal288p50 => 313,
        };
        lines * self.clocks_per_line() * self.clock_divider() * PIXEL
    }
}

/// Emits a 5-instruction `SH-4` loop writing `(addr, val)` longword pairs from ROM.
fn write_pairs(program: &mut Program, rom_offset: usize, pairs: &[(u32, u32)]) {
    let mut words = Vec::with_capacity(pairs.len() * 2);
    for &(addr, val) in pairs {
        words.push(addr);
        words.push(val);
    }
    program.data(rom_offset, &words);
    program
        .set(1, 0xA000_0000 + u32::try_from(rom_offset).unwrap())
        .set(2, u32::try_from(pairs.len()).unwrap())
        .code(&[0x6316, 0x6016, 0x2302, 0x4210, 0x8BFA]);
}

fn profile_for(cable: Cable, broadcast: Broadcast) -> ConsoleProfile {
    let region = match broadcast {
        Broadcast::Pal => ConsoleRegion::Europe,
        Broadcast::Ntsc | Broadcast::PalM | Broadcast::PalN => ConsoleRegion::NorthAmerica,
    };
    ConsoleProfile {
        region,
        broadcast,
        cable,
        ..ConsoleProfile::retail(region)
    }
}

/// Advances past one field without decoding pixels (fast setup-field skip).
fn skip_field(system: &mut System<Dc>, recovery: &mut Slot<Machine>) -> u64 {
    let before = system.dc_fields_completed();
    while system.dc_fields_completed() == before {
        let target = system.dc_field_candidate().unwrap();
        let outcome = system.run_dc_with_output(&mut Play, target, recovery, &mut ());
        assert_eq!(outcome, RunOutcome::Reached(target));
    }
    assert_eq!(system.dc_fields_completed(), before + 1);
    let mut lines = [SourceLine::default(); 1];
    let mut spans = [SourceSpan::default(); 1];
    let mut codes = [PixelCode(0); 1];
    let writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    system.dc_finish_field(writer).unwrap().info.end
}

struct FieldBuffers {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl FieldBuffers {
    fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); 1_100],
            spans: vec![SourceSpan::default(); 10_000],
            codes: vec![PixelCode(0); 900_000],
        }
    }
}

fn next_field(
    system: &mut System<Dc>,
    recovery: &mut Slot<Machine>,
    buffers: &mut FieldBuffers,
    check: impl FnOnce(&Field<'_>),
) {
    let mut writer = FieldWriter::new(&mut buffers.lines, &mut buffers.spans, &mut buffers.codes);
    let before = system.dc_fields_completed();
    while system.dc_fields_completed() == before {
        let target = system.dc_field_candidate().unwrap();
        let outcome = system.run_dc_with_output(&mut Play, target, recovery, &mut writer);
        assert_eq!(outcome, RunOutcome::Reached(target));
    }
    assert_eq!(system.dc_fields_completed(), before + 1);
    check(&system.dc_finish_field(writer).unwrap());
}

fn line_spans<'a>(field: &'a Field<'_>, line: usize) -> Vec<(u64, u64, &'a [PixelCode])> {
    let line_ref = &field.lines[line];
    let first = usize::try_from(line_ref.first_span).expect("first_span fits usize");
    let count = usize::try_from(line_ref.span_count).expect("span_count fits usize");
    field.spans[first..first + count]
        .iter()
        .map(|span| {
            let from = usize::try_from(span.first).expect("span.first fits usize");
            let codes = &field.codes[from..from + usize::from(span.count)];
            (span.start, span.period, codes)
        })
        .collect()
}

fn build_mode_test_program(mode: VideoMode) -> Program {
    let mut program = Program::new();
    // Sample PDTRA (cable sense + broadcast standard) into RAM+0x00.
    program
        .set(1, PDTRA)
        .code(&[0x6212])
        .set(1, RAM)
        .code(&[0x2122]);
    // Write SPG/VO/FB registers plus red (field 1) and green (field 2) marker pixels.
    let mut pairs = mode.registers().to_vec();
    pairs.push((0xA500_0000, 0x07E0_F800)); // Field 1: red, green
    pairs.push((0xA500_0280, 0x001F_07E0)); // Field 2 (320px/line): green, blue
    write_pairs(&mut program, 0x1000, &pairs);
    program.halt();
    program
}

// ---------------------------------------------------------------------------
// Test 1: Cable sense & broadcast standard readback on SH-4 PDTRA (BRD-08)
// ---------------------------------------------------------------------------

#[test]
fn cable_sense_and_broadcast_standard_read_back_on_pdtra() {
    let cases = [
        (Cable::Vga, Broadcast::Ntsc, 0x0000_u32),
        (Cable::Vga, Broadcast::Pal, 0x0004_u32),
        (Cable::Rgb, Broadcast::Ntsc, 0x0200_u32),
        (Cable::Rgb, Broadcast::Pal, 0x0204_u32),
        (Cable::Composite, Broadcast::Ntsc, 0x0300_u32),
        (Cable::Composite, Broadcast::Pal, 0x0304_u32),
    ];

    for (cable, broadcast, expected_bits) in cases {
        let mut program = Program::new();
        program
            .set(1, PDTRA)
            .code(&[0x6212])
            .set(1, RAM)
            .code(&[0x2122])
            .halt();

        let profile = profile_for(cable, broadcast);
        let mut machine = program.with(profile);
        run(&mut machine, 100 * CORE);

        let observed = word(&machine, 0) & CABLE_AND_STANDARD_MASK;
        assert_eq!(
            observed, expected_bits,
            "PDTRA mismatch for cable={cable:?} broadcast={broadcast:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Test 2: Offered & selected SPG modes, field cadence, parity, overscan bounds
// ---------------------------------------------------------------------------

fn verify_progressive_mode(cable: Cable, broadcast: Broadcast, mode: VideoMode) {
    let profile = profile_for(cable, broadcast);
    let program = build_mode_test_program(mode);
    let mut system = Dc::power_on(program.setup(profile), NonZeroU64::MIN).unwrap();
    let mut recovery = system.slot();
    let mut buffers = FieldBuffers::new();

    // Skip setup field 0 without pixel decoding.
    let prev_end = skip_field(&mut system, &mut recovery);

    let expected_pdtra = u32::from(cable.port_bits() | broadcast.port_bits());
    assert_eq!(
        word(system.machine(), 0) & CABLE_AND_STANDARD_MASK,
        expected_pdtra
    );

    let expected_lines: usize = match mode {
        VideoMode::Vga480p60 => 525,
        VideoMode::Ntsc240p60 => 263,
        VideoMode::Pal288p50 => 313,
        VideoMode::Ntsc480i60 | VideoMode::Pal576i50 => unreachable!(),
    };
    let line_ticks = mode.clocks_per_line() * mode.clock_divider() * PIXEL;
    let (h_vis_start, h_vis_end) = mode.hblank_visible_clocks();
    let border = colour(BORDER_RGB[0], BORDER_RGB[1], BORDER_RGB[2]);
    let dot_ticks = mode.clock_divider() * PIXEL;
    let pixel_period = if mode == VideoMode::Vga480p60 {
        dot_ticks
    } else {
        2 * dot_ticks
    };

    next_field(&mut system, &mut recovery, &mut buffers, |field| {
        let info = field.info;
        assert!(info.complete && info.aligned && info.start_cut.is_none());
        assert_eq!(info.index, 1);
        assert_eq!(info.start, prev_end);
        assert_eq!(info.standard, mode.expected_standard());
        assert_eq!(info.parity, Parity::Progressive);
        assert_eq!(field.lines.len(), expected_lines);
        assert_eq!(
            info.end - info.start,
            u64::try_from(expected_lines).unwrap() * line_ticks
        );

        // Vertical blanking at line 0.
        assert_eq!(line_spans(field, 0), [(0, line_ticks, &[BLANK][..])]);

        // Top overscan border line: left blank -> border span(s) -> right blank.
        // Pixel-doubled modes with an odd visible width emit a 1-clock tail border span.
        let border_spans = line_spans(field, mode.top_border_line());
        assert!(border_spans.len() >= 3);
        assert_eq!(border_spans[0], (0, h_vis_start * dot_ticks, &[BLANK][..]));
        let middle = &border_spans[1..border_spans.len() - 1];
        assert_eq!(middle[0].0, h_vis_start * dot_ticks);
        for span in middle {
            assert!(span.2.iter().all(|&px| px == border));
        }
        let right_blank = border_spans.last().unwrap();
        assert_eq!(
            (right_blank.0, right_blank.2),
            (h_vis_end * dot_ticks, &[BLANK][..]),
            "right blanking start for {mode:?}"
        );

        // First active picture line shows overscan border + red/green markers.
        let active_spans = line_spans(field, mode.active_start_line());
        let visible = active_spans[1];
        assert_eq!(visible.0, h_vis_start * dot_ticks);
        assert_eq!(visible.1, pixel_period);
        let left_border_px = if mode == VideoMode::Vga480p60 {
            usize::try_from(172 - h_vis_start).unwrap()
        } else {
            usize::try_from((164 - h_vis_start) / 2).unwrap()
        };
        assert_eq!(visible.2[0], border);
        assert_eq!(visible.2[left_border_px], colour(0xF8, 0, 0));
        assert_eq!(visible.2[left_border_px + 1], colour(0, 0xFC, 0));
    });
}

fn verify_interlaced_mode(cable: Cable, broadcast: Broadcast, mode: VideoMode) {
    let profile = profile_for(cable, broadcast);
    let program = build_mode_test_program(mode);
    let mut system = Dc::power_on(program.setup(profile), NonZeroU64::MIN).unwrap();
    let mut recovery = system.slot();
    let mut buffers = FieldBuffers::new();

    // Skip setup field 0 without pixel decoding.
    let mut prev_end = skip_field(&mut system, &mut recovery);

    let (even_lines, odd_lines) = match mode {
        VideoMode::Ntsc480i60 => (263_u64, 262_u64),
        VideoMode::Pal576i50 => (313_u64, 312_u64),
        _ => unreachable!(),
    };
    let line_ticks = mode.clocks_per_line() * mode.clock_divider() * PIXEL;
    let dot_ticks = mode.clock_divider() * PIXEL;
    let (h_vis_start, h_vis_end) = mode.hblank_visible_clocks();
    let border = colour(BORDER_RGB[0], BORDER_RGB[1], BORDER_RGB[2]);
    let left_border_px = usize::try_from((164 - h_vis_start) / 2).unwrap();

    // Capture two consecutive fields (one full interlaced frame: Even + Odd).
    let mut observed = Vec::with_capacity(2);
    for _ in 0..2 {
        next_field(&mut system, &mut recovery, &mut buffers, |field| {
            let info = field.info;
            assert!(info.complete && info.aligned && info.start_cut.is_none());
            assert_eq!(info.start, prev_end);
            prev_end = info.end;
            assert_eq!(info.standard, mode.expected_standard());
            let lines = u64::try_from(field.lines.len()).unwrap();
            assert_eq!(info.end - info.start, lines * line_ticks);

            // Vertical blanking at line 0.
            assert_eq!(line_spans(field, 0), [(0, line_ticks, &[BLANK][..])]);
            // PAL 576i also exposes a dedicated top overscan border region before line 44.
            if mode == VideoMode::Pal576i50 {
                let border_spans = line_spans(field, mode.top_border_line());
                assert!(border_spans.len() >= 3);
                assert_eq!(border_spans[0], (0, h_vis_start * dot_ticks, &[BLANK][..]));
                for span in &border_spans[1..border_spans.len() - 1] {
                    assert!(span.2.iter().all(|&px| px == border));
                }
                let right_blank = border_spans.last().unwrap();
                assert_eq!(
                    (right_blank.0, right_blank.2),
                    (h_vis_end * dot_ticks, &[BLANK][..])
                );
            }
            // Active line displays left overscan border then field-specific marker pixel.
            let active = line_spans(field, mode.active_start_line())[1];
            assert_eq!(
                (active.0, active.1),
                (h_vis_start * dot_ticks, 2 * dot_ticks)
            );
            assert_eq!(active.2[0], border);
            observed.push((info.parity, lines, active.2[left_border_px]));
        });
    }

    let even_marker = (Parity::Even, even_lines, colour(0xF8, 0, 0));
    let odd_marker = (Parity::Odd, odd_lines, colour(0, 0xFC, 0));
    let expected_pair = if observed[0] == even_marker {
        [even_marker, odd_marker]
    } else {
        [odd_marker, even_marker]
    };
    assert_eq!(
        observed, expected_pair,
        "interlace cadence mismatch for {cable:?} {broadcast:?} {mode:?}"
    );
}

#[test]
fn offered_mode_table_matches_every_cable_and_broadcast() {
    assert_eq!(
        VideoMode::offered(Cable::Vga, Broadcast::Ntsc),
        &[VideoMode::Vga480p60]
    );
    assert_eq!(
        VideoMode::offered(Cable::Vga, Broadcast::Pal),
        &[VideoMode::Vga480p60]
    );
    assert_eq!(
        VideoMode::offered(Cable::Rgb, Broadcast::Ntsc),
        &[VideoMode::Ntsc480i60, VideoMode::Ntsc240p60]
    );
    assert_eq!(
        VideoMode::offered(Cable::Rgb, Broadcast::Pal),
        &[VideoMode::Pal576i50, VideoMode::Pal288p50]
    );
    assert_eq!(
        VideoMode::offered(Cable::Composite, Broadcast::Ntsc),
        &[VideoMode::Ntsc480i60, VideoMode::Ntsc240p60]
    );
    assert_eq!(
        VideoMode::offered(Cable::Composite, Broadcast::Pal),
        &[VideoMode::Pal576i50, VideoMode::Pal288p50]
    );
}

#[test]
fn vga_cable_480p_cadence_and_overscan() {
    verify_progressive_mode(Cable::Vga, Broadcast::Ntsc, VideoMode::Vga480p60);
}

#[test]
fn rgb_cable_ntsc_480i_and_pal_288p_cadence_and_overscan() {
    verify_interlaced_mode(Cable::Rgb, Broadcast::Ntsc, VideoMode::Ntsc480i60);
    verify_progressive_mode(Cable::Rgb, Broadcast::Pal, VideoMode::Pal288p50);
}

#[test]
fn composite_cable_pal_576i_and_ntsc_240p_cadence_and_overscan() {
    verify_interlaced_mode(Cable::Composite, Broadcast::Pal, VideoMode::Pal576i50);
    verify_progressive_mode(Cable::Composite, Broadcast::Ntsc, VideoMode::Ntsc240p60);
}

// ---------------------------------------------------------------------------
// Test 3: Synchronized audio-cue-to-visible-frame alignment (R-08 [P])
// ---------------------------------------------------------------------------

#[derive(Default)]
struct AudioVideoSyncSink {
    flash_cue_tick: Option<u64>,
    sound_cue_tick: Option<u64>,
    pcm_frames_seen: u64,
}

impl FrameSink for AudioVideoSyncSink {
    fn span(&mut self, _: Span, _: &[PixelCode]) {
        panic!("expected raster_span with line origin");
    }

    fn raster_span(&mut self, _origin: u64, span: Span, codes: &[PixelCode]) {
        if self.flash_cue_tick.is_some() {
            return;
        }
        if let Some(index) = codes.iter().position(|&code| code == WHITE_565) {
            let offset = u64::try_from(index).expect("pixel index fits u64");
            self.flash_cue_tick = Some(span.start + offset * span.period);
        }
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        assert_eq!(batch.first, self.pcm_frames_seen);
        if self.sound_cue_tick.is_none() {
            for (offset, &[left, right]) in batch.frames.iter().enumerate() {
                if left.saturating_abs() > 0x0800 || right.saturating_abs() > 0x0800 {
                    let frame_index = batch.first + u64::try_from(offset).unwrap();
                    self.sound_cue_tick = Some(frame_index * HOST_SAMPLE);
                    break;
                }
            }
        }
        self.pcm_frames_seen += u64::try_from(batch.frames.len()).unwrap();
    }
}

/// Builds a synthetic Audio Sync test program that keeps both picture and audio
/// silent until `VBlank` #1 (end of field 0), then simultaneously flashes bright
/// white pixels in the framebuffer and keys on an AICA square-wave cue.
fn build_audio_sync_program(mode: VideoMode) -> Program {
    let mut program = Program::new();
    let mut pairs = mode.registers().to_vec();
    // Prepare AICA square wave in sound RAM and configure slot 0 without key-on.
    pairs.extend_from_slice(&[
        (0xA080_0000, 0x4000_4000),
        (0xA080_0004, 0xC000_C000),
        (0xA070_2800, 0x000F),
        (0xA070_0008, 0),
        (0xA070_000C, 4),
        (0xA070_0010, 0x1F),
        (0xA070_0014, (0x0F << 10) | (0x1F << 5) | 0x1F),
        (0xA070_0018, 0x0E << 11),
        (0xA070_0024, 0x0F00),
        (0xA070_0028, 0x0020), // filter bypass
        (NORMAL, 1 << normal::VBLANK_IN),
        (MASK_6, 1 << normal::VBLANK_IN),
    ]);
    write_pairs(&mut program, 0x1000, &pairs);

    // Unbanked registers r8..r14 persist across SR.RB bank switch into the ISR.
    program
        .set(8, 0) // VBlank counter
        .set(9, 0xFFFF_FFFF) // two RGB565 white pixels
        .set(10, 0xA500_0000) // FB_R_SOF1
        .set(11, 0xA500_0280) // FB_R_SOF2
        .set(12, 0xA070_0000) // AICA slot 0 key-on register
        .set(13, (1 << 15) | (1 << 14) | (1 << 9)) // key-on execute + key-on + loop
        .set(14, RAM + 0x1000) // VBlank count record in main RAM
        .listen(0xA000_0000 - 0x600 + 0x200)
        .halt();

    // VBlank-in ISR at VBR + 0x600 = 0xA000_0200.
    assert!(program.at < 0x200);
    program.at = 0x200;
    program
        .code(&[
            0x7801, // add #1, r8
            0x2E82, // mov.l r8, @r14
            0x6083, // mov r8, r0
            0x8801, // cmp/eq #1, r0
            0x8B02, // bf +2 (skip next 3 instructions)
            0x2A92, //   mov.l r9, @r10  (flash FB_R_SOF1 white)
            0x2B92, //   mov.l r9, @r11  (flash FB_R_SOF2 white)
            0x2CD2, //   mov.l r13, @r12 (key-on AICA slot 0)
        ])
        .set(0, 1 << normal::VBLANK_IN)
        .set(1, NORMAL)
        .code(&[0x2102, 0x6212, 0x002B, NOP]); // clear IRQ, read back, rte, nop
    program
}

fn verify_audio_video_sync(cable: Cable, broadcast: Broadcast, mode: VideoMode) {
    let profile = profile_for(cable, broadcast);
    let program = build_audio_sync_program(mode);
    let mut system = Dc::power_on(program.setup(profile), NonZeroU64::MIN).unwrap();
    let field_ticks = mode.field_ticks_nominal();
    let target = Time::dc(field_ticks + field_ticks / 4);

    let mut sink = AudioVideoSyncSink::default();
    let mut recovery = system.slot();
    let outcome = system.run_dc_with_output(&mut Play, target, &mut recovery, &mut sink);
    assert!(matches!(outcome, RunOutcome::Reached(_)));

    let vblanks = word(system.machine(), 0x1000);
    assert_eq!(
        vblanks, 1,
        "expected exactly 1 VBlank for {cable:?} {mode:?}, got {vblanks}"
    );

    let flash_tick = sink
        .flash_cue_tick
        .expect("visible white flash cue must appear");
    let sound_tick = sink
        .sound_cue_tick
        .expect("audible AICA sync cue must appear");

    // Neither cue may fire during the active pre-cue portion of field 0.
    assert!(
        flash_tick > field_ticks && sound_tick > field_ticks * 9 / 10,
        "cue fired too early for {cable:?} {mode:?}: flash={flash_tick} sound={sound_tick}"
    );
    // Audio and visible cue onsets must align within half a field period.
    let skew_ticks = flash_tick.abs_diff(sound_tick);
    assert!(
        skew_ticks < field_ticks / 2,
        "A/V sync skew exceeded half a field for {cable:?} {mode:?}: \
         flash={flash_tick} sound={sound_tick} skew={skew_ticks} field={field_ticks}"
    );
}

#[test]
fn audio_cue_aligns_with_visible_frame_vga_60hz() {
    verify_audio_video_sync(Cable::Vga, Broadcast::Ntsc, VideoMode::Vga480p60);
}

#[test]
fn audio_cue_aligns_with_visible_frame_rgb_60hz() {
    verify_audio_video_sync(Cable::Rgb, Broadcast::Ntsc, VideoMode::Ntsc480i60);
}

#[test]
fn audio_cue_aligns_with_visible_frame_composite_50hz() {
    verify_audio_video_sync(Cable::Composite, Broadcast::Pal, VideoMode::Pal576i50);
}
