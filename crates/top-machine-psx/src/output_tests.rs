// SPDX-License-Identifier: MPL-2.0
//! Fields as a session captures them.

use alloc::vec;
use core::num::NonZeroU64;

use top_bus::av::{SourceLine, SourceSpan};
use top_core::{Play, RunOutcome};
use top_disc::DiscSet;
use top_psx::{Board, ConsoleProfile, ConsoleRegion};

use super::*;
use crate::{PsxExt, tests::Program};

#[path = "raster_tests.rs"]
mod raster;

const GP0: u32 = 0x1f80_1810;
const GP1: u32 = 0x1f80_1814;
/// First line of the display range.
const TOP: u16 = 16;
/// First clock of the display range.
const LEFT: u64 = 0x260;

/// Memory line 0 red and line 1 green, shown 320 dots wide from line 16 to
/// 255 in the given display mode.
fn program(mode: u32) -> System<Psx> {
    let mut program = Program::start();
    program.store(GP0, 0x0200_00f8);
    program.store(GP0, 0x0000_0000);
    program.store(GP0, 0x0001_0140);
    program.store(GP0, 0x0200_f800);
    program.store(GP0, 0x0001_0000);
    program.store(GP0, 0x0001_0140);
    program.store(GP1, 0x06c6_0260);
    program.store(GP1, 0x0704_0010);
    program.store(GP1, 0x0800_0000 | mode);
    program.store(GP1, 0x0300_0000);
    let profile = ConsoleProfile::new(Board::Pu18, ConsoleRegion::NorthAmerica);
    Psx::power_on(
        profile,
        program.image(),
        DiscSet::default(),
        NonZeroU64::MIN,
    )
    .unwrap()
}

/// Runs to the next end of a field and shows the field to `check`.
fn next_field(system: &mut System<Psx>, check: impl FnOnce(&Field<'_>)) {
    let line = SourceLine {
        raster: 0,
        origin: 0,
        first_span: 0,
        span_count: 0,
    };
    let span = SourceSpan {
        start: 0,
        period: 0,
        count: 0,
        first: 0,
    };
    let (mut lines, mut spans) = (vec![line; 320], vec![span; 1_000]);
    let mut codes = vec![PixelCode(0); 300_000];
    let mut writer = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    let mut recovery = system.slot();
    let before = system.psx_fields_completed();
    while system.psx_fields_completed() == before {
        let target = system.psx_field_candidate().unwrap();
        assert_eq!(
            system.run_psx_with_output(&mut Play, target, &mut recovery, &mut writer),
            RunOutcome::Reached(target)
        );
    }
    assert_eq!(system.psx_fields_completed(), before + 1);
    check(&system.psx_finish_field(writer).unwrap());
}

/// The spans of a line: start, period and codes.
fn spans<'a>(field: &'a Field<'_>, line: u16) -> Vec<(u64, u64, &'a [PixelCode])> {
    let line = &field.lines[usize::from(line)];
    let first = line.first_span as usize;
    field.spans[first..first + line.span_count as usize]
        .iter()
        .map(|span| {
            let from = span.first as usize;
            let codes = &field.codes[from..from + usize::from(span.count)];
            (span.start, span.period, codes)
        })
        .collect()
}

fn colour(red: u8, green: u8) -> PixelCode {
    PixelCode::rgb888(SOURCE, Some([red, green, 0]))
}

fn rgb(red: u8, green: u8, blue: u8) -> PixelCode {
    PixelCode::rgb888(SOURCE, Some([red, green, blue]))
}

#[test]
fn a_field_has_every_line_with_its_borders() {
    let mut system = program(1);
    let time = system.machine().board.timebase();
    let clock = time.video_clock();
    let mut end = 0;
    // The first field starts at power on, before the mode is set.
    next_field(&mut system, |field| {
        assert!(field.info.complete);
        assert_eq!((field.info.index, field.info.start), (0, 0));
        end = field.info.end;
    });
    next_field(&mut system, |field| {
        let info = field.info;
        assert!(info.complete && info.aligned && info.start_cut.is_none());
        assert_eq!(field.source, SOURCE);
        assert_eq!((info.index, info.start), (1, end));
        assert_eq!(info.standard, VideoStandard::Ntsc);
        assert_eq!(info.parity, Parity::Progressive);
        assert_eq!(field.lines.len(), 263);
        let line = standard_line(time, Standard::Ntsc);
        assert_eq!(info.end - info.start, 263 * line);
        assert!(
            field
                .lines
                .iter()
                .zip(0..)
                .all(|(entry, n)| entry.origin == info.start + n * line)
        );
        assert!(field.digest().is_some());

        assert_eq!(spans(field, 0), [(0, line, &[BLANK][..])]);
        let left = LEFT * clock;
        let right = left + 320 * 8 * clock;
        for (row, shown) in [(0, colour(248, 0)), (1, colour(0, 248)), (2, colour(0, 0))] {
            assert_eq!(
                spans(field, TOP + row),
                [
                    (0, left, &[BLANK][..]),
                    (left, 8 * clock, &[shown; 320][..]),
                    (right, line - right, &[BLANK][..]),
                ]
            );
        }
        assert_eq!(spans(field, 255).len(), 3);
        assert_eq!(spans(field, 256).len(), 1);
    });
}

/// 480 lines: each field shows every second line of video memory.
#[test]
fn interlaced_fields_share_the_picture() {
    let mut system = program(0x25);
    next_field(&mut system, |_| {});
    let mut seen = Vec::new();
    for _ in 0..4 {
        next_field(&mut system, |field| {
            assert!(field.info.complete);
            let shown = spans(field, TOP)[1].2[0];
            seen.push((field.info.parity, field.lines.len(), shown));
        });
    }
    let upper = (Parity::Even, 263, colour(248, 0));
    let lower = (Parity::Odd, 262, colour(0, 248));
    assert_eq!(seen, [lower, upper, lower, upper]);
}

/// A capture that begins inside a field says so.
#[test]
fn a_late_capture_is_not_complete() {
    let mut system = program(1);
    let target = Time::psx(50 * standard_line(system.machine().board.timebase(), Standard::Ntsc));
    let mut recovery = system.slot();
    assert_eq!(
        system.run_until(&mut Play, target, &mut recovery),
        RunOutcome::Reached(target)
    );
    next_field(&mut system, |field| {
        assert!(!field.info.complete && !field.info.aligned);
        let cut = field.info.start_cut.unwrap();
        assert_eq!(cut.raster, field.lines[0].raster);
        assert!(cut.raster >= 49);
        assert_eq!(field.digest(), None);
    });
    next_field(&mut system, |field| assert!(field.info.complete));
}

/// Records where the picture starts again.
struct Restart(Option<u64>);

impl FrameSink for Restart {
    fn span(&mut self, _: Span, _: &[PixelCode]) {}

    fn field_restart(&mut self, origin: u64) {
        self.0 = Some(origin);
    }
}

#[test]
fn a_reset_starts_a_new_field() {
    let mut system = program(1);
    next_field(&mut system, |_| {});
    let line = standard_line(system.machine().board.timebase(), Standard::Ntsc);
    let target = Time::psx(300 * line);
    let mut recovery = system.slot();
    assert_eq!(
        system.run_until(&mut Play, target, &mut recovery),
        RunOutcome::Reached(target)
    );
    let mut restart = Restart(None);
    system.psx_reset(&mut restart).unwrap();
    let origin = restart.0.unwrap();
    assert!(origin >= target.edge);
    assert_eq!(system.psx_fields_completed(), 1);
    let writer = FieldWriter::new(&mut [], &mut [], &mut []);
    assert!(system.psx_finish_field(writer).is_none());
    next_field(&mut system, |field| {
        assert!(field.info.complete && field.info.aligned);
        assert_eq!((field.info.index, field.info.start), (1, origin));
    });
}

const fn pack_xy(x: u32, y: u32) -> u32 {
    x | y << 16
}

const fn pack_corner(x: u32, y: u32) -> u32 {
    x | y << 10
}

fn vblank_dma_480i_program() -> System<Psx> {
    let mut code = Program::start();
    // Node 1 (0x2000): 640 x 480 light-gray background quad (GP0(28h)).
    let bg_words: [u32; 6] = [
        0x0500_2100,
        0x28e0_e0e0,
        pack_xy(0, 0),
        pack_xy(640, 0),
        pack_xy(0, 480),
        pack_xy(640, 480),
    ];
    for (i, &word) in bg_words.iter().enumerate() {
        code.store(0x8000_2000 + (i as u32) * 4, word);
    }
    // Node 2 (0x2100): orange diamond-region quad (240..400, 120..360).
    let fg1_words: [u32; 6] = [
        0x0500_2200,
        0x2800_80f8,
        pack_xy(240, 120),
        pack_xy(400, 120),
        pack_xy(240, 360),
        pack_xy(400, 360),
    ];
    for (i, &word) in fg1_words.iter().enumerate() {
        code.store(0x8000_2100 + (i as u32) * 4, word);
    }
    // Node 3 (0x2200): blue text-region rectangle (160..480, 400..440).
    let fg2_words: [u32; 4] = [
        0x03ff_ffff,
        0x60f8_4000,
        pack_xy(160, 400),
        pack_xy(320, 40),
    ];
    for (i, &word) in fg2_words.iter().enumerate() {
        code.store(0x8000_2200 + (i as u32) * 4, word);
    }

    // 640 x 480 interlaced, draw-to-display prohibited (dfe = 0), DMA2 ready.
    code.store(GP0, 0xe100_0000);
    code.store(GP0, 0xe300_0000);
    code.store(GP0, 0xe400_0000 | pack_corner(639, 479));
    code.store(GP0, 0xe500_0000);
    code.store(GP1, 0x06c6_0260);
    code.store(GP1, 0x0704_0010);
    code.store(GP1, 0x0800_0027);
    code.store(GP1, 0x0400_0002);
    code.store(GP1, 0x0300_0000);
    code.store(0x1f80_10f0, 0x0000_0800); // Enable DMA2.

    // Loop: wait for VBlank in I_STAT, acknowledge it, submit DMA2 list, wait
    // for DMA2 completion, repeat.
    code.0.push(0x3c08_1f80); // lui t0, 0x1f80
    let wait_vblank = code.0.len();
    code.0.extend([
        0x8d09_1070, // lw t1, 0x1070(t0)
        0x0000_0000, // nop
        0x3129_0001, // andi t1, t1, 1
        0x1120_fffc, // beq t1, zero, wait_vblank
        0x0000_0000, // nop
        0x3409_fffe, // ori t1, zero, 0xfffe
        0xad09_1070, // sw t1, 0x1070(t0)
        0x3409_2000, // ori t1, zero, 0x2000
        0xad09_10a0, // sw t1, 0x10a0(t0)
        0x3c09_0100, // lui t1, 0x0100
        0x3529_0401, // ori t1, t1, 0x0401
        0xad09_10a8, // sw t1, 0x10a8(t0)
    ]);
    let wait_dma = code.0.len();
    code.0.extend([
        0x8d09_10a8, // lw t1, 0x10a8(t0)
        0x0000_0000, // nop
        0x3c0a_0100, // lui t2, 0x0100
        0x012a_4824, // and t1, t1, t2
        0x1520_fffb, // bne t1, zero, wait_dma
        0x0000_0000, // nop
    ]);
    let distance = u16::try_from(code.0.len() + 1 - wait_vblank).unwrap();
    let back_to_wait = 0u16.wrapping_sub(distance);
    assert_eq!(wait_dma - wait_vblank, 12);
    code.0.extend([0x1000_0000 | u32::from(back_to_wait), 0]);

    let profile = ConsoleProfile::new(Board::Pu18, ConsoleRegion::NorthAmerica);
    Psx::power_on(profile, code.image(), DiscSet::default(), NonZeroU64::MIN).unwrap()
}

/// A 640 x 480 interlaced (`dfe = 0`) program that wakes on VBlank (line 256)
/// and submits a DMA2 linked list whose full-screen background quad spans past
/// line 0 before foreground shapes are issued (matching the retail 480i boot
/// screen pattern). Both even and odd fields must scan out the full background
/// and foreground without losing the background or alternating scanlines.
#[test]
fn interlaced_vblank_dma_list_keeps_background_and_foreground_on_both_fields() {
    let mut system = vblank_dma_480i_program();

    // Let the initial progressive field and the first two interlaced fields
    // populate both parities.
    for _ in 0..3 {
        next_field(&mut system, |_| {});
    }

    let bg = rgb(224, 224, 224);
    let orange = rgb(248, 128, 0);
    let blue = rgb(0, 64, 248);
    let mut parities = Vec::new();
    for _ in 0..4 {
        next_field(&mut system, |field| {
            assert!(field.info.complete);
            parities.push(field.info.parity);
            // Top border area: pure light-gray background on every row.
            for row in [0u16, 10, 50, 239] {
                let dots = spans(field, TOP + row)[1].2;
                assert_eq!(dots.len(), 640);
                assert_eq!(dots[10], bg, "{:?} row {row} bg", field.info.parity);
                assert_eq!(dots[630], bg, "{:?} row {row} bg right", field.info.parity);
            }
            // Middle diamond area (VRAM y = 120..360 => field rows 60..180).
            for row in [60u16, 100, 140, 179] {
                let dots = spans(field, TOP + row)[1].2;
                assert_eq!(dots[100], bg, "{:?} row {row} left bg", field.info.parity);
                assert_eq!(
                    dots[320], orange,
                    "{:?} row {row} diamond",
                    field.info.parity
                );
                assert_eq!(dots[540], bg, "{:?} row {row} right bg", field.info.parity);
            }
            // Lower text area (VRAM y = 400..440 => field rows 200..220).
            for row in [200u16, 205, 210, 219] {
                let dots = spans(field, TOP + row)[1].2;
                assert_eq!(
                    dots[80], bg,
                    "{:?} row {row} text left bg",
                    field.info.parity
                );
                assert_eq!(dots[320], blue, "{:?} row {row} text", field.info.parity);
                assert_eq!(
                    dots[560], bg,
                    "{:?} row {row} text right bg",
                    field.info.parity
                );
            }
        });
    }
    assert_eq!(
        parities,
        [Parity::Odd, Parity::Even, Parity::Odd, Parity::Even]
    );
}

/// GPUSTAT bit 13 reports 1 on even/top fields and 0 on odd/bottom fields,
/// switching at VBlank entry (line 256) and staying steady across line 0.
#[test]
fn interlaced_status_bit_13_and_readout_switch_at_vblank_entry() {
    let mut system = program(0x27);
    // Run past the initial progressive field and first interlaced field.
    next_field(&mut system, |_| {});
    next_field(&mut system, |_| {});

    let mut checked_even_pre = false;
    let mut checked_even_active = false;
    let mut checked_even_post = false;
    let mut checked_odd_pre = false;
    let mut checked_odd_active = false;
    let mut checked_odd_post = false;

    let time = system.machine().board.timebase();
    let line_ticks = standard_line(time, Standard::Ntsc);
    let mut recovery = system.slot();
    let start = system.machine().board.edge();
    for step in 1..=600 {
        let target = Time::psx(start + step * line_ticks);
        assert_eq!(
            system.run_until(&mut Play, target, &mut recovery),
            RunOutcome::Reached(target)
        );
        let board = &system.machine().board;
        let beam = board.beam();
        let status = board.gpu().read_status();
        let bit13 = (status >> 13) & 1 != 0;
        let bit31 = (status >> 31) & 1 != 0;
        let line = beam.line();
        if !beam.odd_field() {
            if line < 16 {
                assert!(bit13 && !bit31, "even pre line {line}");
                checked_even_pre = true;
            } else if line < 256 {
                assert!(bit13 && !bit31, "even active line {line}");
                checked_even_active = true;
            } else {
                assert!(!bit13 && !bit31, "even post-vblank line {line}");
                checked_even_post = true;
            }
        } else if line < 16 {
            assert!(!bit13 && !bit31, "odd pre line {line}");
            checked_odd_pre = true;
        } else if line < 256 {
            assert!(!bit13 && bit31, "odd active line {line}");
            checked_odd_active = true;
        } else {
            assert!(bit13 && !bit31, "odd post-vblank line {line}");
            checked_odd_post = true;
        }
    }
    assert!(
        checked_even_pre
            && checked_even_active
            && checked_even_post
            && checked_odd_pre
            && checked_odd_active
            && checked_odd_post
    );
}
