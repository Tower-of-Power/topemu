// SPDX-License-Identifier: MPL-2.0
//! Fields as a session captures them.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;

use top_bus::av::{PixelCode, SourceLine, SourceSpan, Span};
use top_core::{Play, RunOutcome};
use top_disc::DiscSet;
use top_psx::{Board, ConsoleProfile, ConsoleRegion};

use super::*;
use crate::{PsxExt, tests::Program};

#[path = "raster_tests.rs"]
mod raster;

/// The code of the border.
const BLANK: PixelCode = PixelCode::rgb888(SOURCE, None);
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

fn interlaced_program(board: Board, start: u32, vertical: u32, mode: u32) -> System<Psx> {
    let mut code = Program::start();
    code.store(GP1, 0x0500_0000 | start);
    code.store(GP1, 0x06c6_0260);
    code.store(GP1, 0x0700_0000 | vertical);
    code.store(GP1, 0x0800_0000 | mode);
    code.store(GP1, 0x0300_0000);
    let profile = ConsoleProfile::new(board, ConsoleRegion::NorthAmerica);
    Psx::power_on(profile, code.image(), DiscSet::default(), NonZeroU64::MIN).unwrap()
}

/// Verifies PSX-SPX hardware-measured `GPUSTAT.13` and `GPUSTAT.31` timelines
/// across long (263-line) and short (262-line) NTSC 480i frames:
/// - On GPU-2, bit 13 is 1 on the long frame and 0 on the short frame,
///   changing on the last scanline before scanline 0 (lines 262 and 261)
///   regardless of where `Y2` sits. On GPU-0, bit 13 is always 0.
/// - Bit 31 reads `Y & 1` outside the display range (`0..Y1` and `Y2..end`),
///   `Y & 1` during active lines of the long frame, and `!(Y & 1)` during
///   active lines of the short frame.
#[test]
fn interlaced_status_bits_13_and_31_follow_psx_spx_timings() {
    for (board, has_bit13, y_start, y2) in [
        (Board::Pu18, true, 0u32, 256u16),
        (Board::Pu7, false, 0u32, 256u16),
        (Board::Pu18, true, 1u32, 256u16),
        (Board::Pu18, true, 0u32, 240u16),
    ] {
        let vertical = pack_corner(16, u32::from(y2));
        let mut system = interlaced_program(board, y_start << 10, vertical, 0x27);
        next_field(&mut system, |_| {});
        next_field(&mut system, |_| {});

        let time = system.machine().board.timebase();
        let line_ticks = standard_line(time, Standard::Ntsc);
        let mut recovery = system.slot();
        let origin = system.machine().board.edge();
        let y_odd = y_start & 1 != 0;
        let mut saw_long_last = false;
        let mut saw_short_last = false;
        let mut saw_short_active = false;
        let mut saw_vblank = false;

        for step in 1..=540 {
            let target = Time::psx(origin + step * line_ticks);
            assert_eq!(
                system.run_until(&mut Play, target, &mut recovery),
                RunOutcome::Reached(target)
            );
            let board_ref = &system.machine().board;
            let beam = board_ref.beam();
            let status = board_ref.gpu().read_status();
            let bit13 = (status >> 13) & 1 != 0;
            let bit31 = (status >> 31) & 1 != 0;
            let line = beam.line();
            let short_frame = beam.odd_field();
            let last_line = if short_frame { 261 } else { 262 };

            let expected_bit13 = has_bit13
                && (if line == last_line {
                    short_frame
                } else {
                    !short_frame
                });
            assert_eq!(
                bit13, expected_bit13,
                "{board:?} Y={y_start} Y2={y2} short={short_frame} line={line} bit13"
            );

            let active = line >= 16 && line < y2;
            let expected_bit31 = if active && short_frame { !y_odd } else { y_odd };
            assert_eq!(
                bit31, expected_bit31,
                "{board:?} Y={y_start} Y2={y2} short={short_frame} line={line} bit31"
            );

            saw_long_last |= !short_frame && line == 262;
            saw_short_last |= short_frame && line == 261;
            saw_short_active |= active && short_frame;
            saw_vblank |= !active;
        }
        assert!(saw_long_last && saw_short_last && saw_short_active && saw_vblank);
    }
}

/// Turning interlace off on GPU-2 keeps the field flag of the frame in
/// progress in `GPUSTAT.13` across progressive frames until `GP1(00h)` resets
/// it to the long frame (`1`).
#[test]
fn turning_interlace_off_holds_field_flag_until_gp1_reset() {
    use top_r3000::{Bus as _, Width};
    let mut code = Program::start();
    code.store(GP1, 0x06c6_0260);
    code.store(GP1, 0x0704_0010);
    code.store(GP1, 0x0800_0027);
    let profile = ConsoleProfile::new(Board::Pu18, ConsoleRegion::NorthAmerica);
    let mut machine = Machine::new(profile, code.image(), DiscSet::default()).unwrap();

    // Advance into active lines of the first short interlaced frame (`odd = true`).
    while !(machine.board().beam().fields() >= 1
        && machine.board().beam().odd_field()
        && machine.board().beam().line() == 50)
    {
        machine.step().unwrap();
    }
    assert_eq!(machine.board().gpu().read_status() & 0x2000, 0);

    // Disable interlace via GP1(08h) = 0 and advance two progressive frames.
    machine
        .board_mut()
        .store(GP1, Width::Word, 0x0800_0000)
        .unwrap();
    let start_fields = machine.board().beam().fields();
    while machine.board().beam().fields() < start_fields + 2 {
        machine.step().unwrap();
    }
    assert_eq!(
        machine.board().gpu().read_status() & 0x2000,
        0,
        "GPUSTAT.13 must stay held at 0 (short) across 240p frames"
    );

    // GP1(00h) resets the held field flag back to long (1).
    machine
        .board_mut()
        .store(GP1, Width::Word, 0x0000_0000)
        .unwrap();
    assert_eq!(machine.board().gpu().read_status() & 0x2000, 0x2000);
}

/// Cold-boot 640 x 480 interlaced (`dfe = 0`) verification:
/// - Draws issued during VBlank (`Y2..Y1`) skip the same `Y & 1` parity in
///   both fields (PSX-SPX `gpu/misc/`).
/// - Active-period `GP0(02h)` FillRect + `GP0(62h)` semi-transparent fade +
///   foreground primitives draw into the non-displayed field parity so both
///   the long (even) and short (odd) fields scan out intact with matching
///   `Picture::read` parity and zero missing scanlines.
#[test]
fn interlaced_dfe0_vblank_and_active_fill_fade_match_scanout() {
    let mut code = Program::start();
    // Configure 640 x 480 interlaced, dfe = 0, drawing area (0,0)..(639,479).
    code.store(GP0, 0xe100_0000);
    code.store(GP0, 0xe300_0000);
    code.store(GP0, 0xe400_0000 | pack_corner(639, 479));
    code.store(GP0, 0xe500_0000);
    code.store(GP1, 0x06c6_0260);
    code.store(GP1, 0x0704_0010);
    code.store(GP1, 0x0800_0027);
    code.store(GP1, 0x0300_0000);

    // Wait for active display (`GPUSTAT.31 == 1`, short frame active -> skips
    // odd rows, writes even rows), draw white GP0(02h) fill + ABR=2 fade to
    // light gray + orange diamond + blue text bar onto even rows.
    code.0.push(0x3c08_1f80); // lui t0, 0x1f80
    let wait_bit31_one = code.0.len();
    code.0.extend([
        0x8d09_1814, // lw t1, 0x1814(t0)
        0x0000_0000, // nop
        0x0520_0002, // bltz t1, +2 (bit 31 set -> break)
        0x0000_0000, // nop
        0x1000_fffb, // beq zero, zero, wait_bit31_one
        0x0000_0000, // nop
    ]);
    assert_eq!(code.0.len() - wait_bit31_one, 6);

    let emit_scene = |code: &mut Program| {
        // GP0(02h) white fill 640 x 480.
        code.store(GP0, 0x02f8_f8f8);
        code.store(GP0, pack_xy(0, 0));
        code.store(GP0, pack_xy(640, 480));
        // GP0(E1h) ABR=2 subtractive, dfe=0; GP0(62h) semi-transparent fade (-0x18).
        code.store(GP0, 0xe100_0040);
        code.store(GP0, 0x6218_1818);
        code.store(GP0, pack_xy(0, 0));
        code.store(GP0, pack_xy(640, 480));
        // Orange quad (240..400, 120..360) and blue rectangle (160..480, 400..440).
        code.store(GP0, 0x2800_80f8);
        code.store(GP0, pack_xy(240, 120));
        code.store(GP0, pack_xy(400, 120));
        code.store(GP0, pack_xy(240, 360));
        code.store(GP0, pack_xy(400, 360));
        code.store(GP0, 0x60f8_4000);
        code.store(GP0, pack_xy(160, 400));
        code.store(GP0, pack_xy(320, 40));
    };
    emit_scene(&mut code);

    // Wait for bit 31 to drop to 0 (VBlank / long frame -> skips even rows,
    // writes odd rows), then draw the same scene onto odd rows.
    code.0.push(0x3c08_1f80); // lui t0, 0x1f80
    let wait_bit31_zero = code.0.len();
    code.0.extend([
        0x8d09_1814, // lw t1, 0x1814(t0)
        0x0000_0000, // nop
        0x0521_0002, // bgez t1, +2 (bit 31 clear -> break)
        0x0000_0000, // nop
        0x1000_fffb, // beq zero, zero, wait_bit31_zero
        0x0000_0000, // nop
    ]);
    assert_eq!(code.0.len() - wait_bit31_zero, 6);
    emit_scene(&mut code);

    let profile = ConsoleProfile::new(Board::Pu18, ConsoleRegion::NorthAmerica);
    let mut system =
        Psx::power_on(profile, code.image(), DiscSet::default(), NonZeroU64::MIN).unwrap();

    // Field 0: progressive setup. Field 1: short frame (even rows written while
    // bit31=1, odd rows written at VBlank when bit31=0). Field 2 (Even) and
    // Field 3 (Odd) must both scan out the full light-gray background, orange
    // diamond, and blue text bar with no black rows.
    next_field(&mut system, |_| {});
    next_field(&mut system, |_| {});

    let bg = rgb(224, 224, 224); // 0xf8 - 0x18 = 0xe0 = 224
    let orange = rgb(248, 128, 0);
    let blue = rgb(0, 64, 248);
    let mut parities = Vec::new();
    for _ in 0..2 {
        next_field(&mut system, |field| {
            assert!(field.info.complete);
            parities.push(field.info.parity);
            for row in [0u16, 10, 50, 239] {
                let dots = spans(field, TOP + row)[1].2;
                assert_eq!(dots.len(), 640);
                assert_eq!(dots[10], bg, "{:?} row {row} bg", field.info.parity);
            }
            for row in [60u16, 100, 140, 179] {
                let dots = spans(field, TOP + row)[1].2;
                assert_eq!(dots[100], bg, "{:?} row {row} left bg", field.info.parity);
                assert_eq!(
                    dots[320], orange,
                    "{:?} row {row} diamond",
                    field.info.parity
                );
            }
            for row in [200u16, 205, 210, 219] {
                let dots = spans(field, TOP + row)[1].2;
                assert_eq!(dots[80], bg, "{:?} row {row} text bg", field.info.parity);
                assert_eq!(dots[320], blue, "{:?} row {row} text", field.info.parity);
            }
        });
    }
    assert_eq!(parities, [Parity::Even, Parity::Odd]);
}

/// PSX-SPX `gpu/misc/` ("Draw to display enable"): rectangles drawn inside
/// VBlank (between `Y2` and `Y1`, on either side of line 0, before either
/// field) skip the same `Y & 1` parity in both fields on v0 and v2 GPUs.
#[test]
fn vblank_draws_skip_fixed_y_parity_in_both_fields_on_v0_and_v2() {
    use top_r3000::{Bus as _, Width};
    for (board, y_start) in [(Board::Pu7, 0u32), (Board::Pu18, 0u32), (Board::Pu18, 1u32)] {
        let mut code = Program::start();
        code.store(GP1, 0x0500_0000 | (y_start << 10));
        code.store(GP1, 0x06c6_0260);
        code.store(GP1, 0x0700_0000 | pack_corner(16, 240));
        code.store(GP1, 0x0800_0027);
        let profile = ConsoleProfile::new(board, ConsoleRegion::NorthAmerica);
        let mut machine = Machine::new(profile, code.image(), DiscSet::default()).unwrap();

        while machine.board().beam().fields() < 1 {
            machine.step().unwrap();
        }
        let mut tested = 0;
        let mut last_line = u16::MAX;
        while machine.board().beam().fields() < 3 {
            machine.step().unwrap();
            let line = machine.board().beam().line();
            if line == last_line || !matches!(line, 4 | 245 | 260) {
                continue;
            }
            last_line = line;
            let b = machine.board_mut();
            // Clear rows 0..4 with dfe=1, then draw red with dfe=0.
            for word in [
                0xe100_0400,
                0x0200_0000,
                0,
                pack_xy(16, 4),
                0xe100_0000,
                0xe300_0000,
                0xe400_0000 | pack_corner(15, 3),
                0xe500_0000,
                0x6000_00f8,
                0,
                pack_xy(4, 4),
            ] {
                b.store(GP0, Width::Word, word).unwrap();
            }
            b.run(400);
            let rows: [u16; 4] = core::array::from_fn(|y| b.video_memory().get(y * 1024));
            let expected = if y_start & 1 == 0 {
                [0, 31, 0, 31]
            } else {
                [31, 0, 31, 0]
            };
            assert_eq!(rows, expected, "{board:?} Y={y_start} line={line}");
            tested += 1;
        }
        assert!(tested >= 6);
    }
}
