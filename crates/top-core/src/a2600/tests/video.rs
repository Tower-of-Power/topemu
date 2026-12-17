// SPDX-License-Identifier: MPL-2.0
use super::*;
use std::{env, fs, path::PathBuf};
use top_bus::av::{
    Aperture, FieldInfo, FieldWriter, Parity, PixelCode, SourceId, SourceLine, SourceSpan, Span,
};

struct Arenas {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl Arenas {
    fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); 676],
            spans: vec![SourceSpan::default(); 676],
            codes: vec![PixelCode(0); 675 * 228],
        }
    }

    fn writer(&mut self) -> FieldWriter<'_> {
        FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes)
    }
}

fn info(start: u64, end: u64, aligned: bool) -> FieldInfo {
    FieldInfo {
        index: 1,
        complete: true,
        aperture: Aperture::FullRaster,
        standard: VideoStandard::Ntsc,
        start,
        end,
        parity: Parity::Progressive,
        aligned,
        start_cut: None,
    }
}

fn digest(writer: FieldWriter<'_>, info: FieldInfo) -> u64 {
    let mut field = writer.finish(info);
    field.source = SourceId::Tia;
    field.digest().unwrap()
}

fn capture(m: &mut System<A2600>, writer: &mut impl FrameSink) -> FieldInfo {
    let start = m.cut().edge;
    let mut workspace = FrameWorkspace {
        recovery: &mut m.slot(),
        equality: &mut m.slot(),
    };
    let result = m.run_frame_video(
        &mut Play,
        Time::md(start + MAX_FIELD_TICKS),
        &mut workspace,
        writer,
    );
    assert_eq!(result.end, Some(FieldEnd::QualifiedFall));
    info(
        start,
        m.cut().edge,
        m.a2600_timing().boundary().unwrap().aligned,
    )
}

fn fixture(name: &str) -> Vec<u8> {
    let root = PathBuf::from(env::var_os("TOP_A2600_TESTROMS").unwrap());
    fs::read(root.join(name)).unwrap()
}

// Build a second field from the specification alone. Both kernels cut
// at h=15, with 256 active rows between the partial and padding lines.
fn expected(writer: &mut FieldWriter<'_>, start: u64, late: bool) {
    for raster in 0..=262 {
        let first = if raster == 0 { 15 } else { 0 };
        let end = if raster == 262 { 15 } else { 228 };
        let mut row = [PixelCode(0); 228];
        for (h, pixel) in row.iter_mut().enumerate() {
            let code = if h < 68 {
                PixelCode::SOURCE_BLANK | HBLANK
            } else {
                let x = h - 68;
                let lit = if late {
                    x == if raster % 2 == 1 { 2 } else { 154 }
                } else {
                    x % 80 >= 48
                };
                if (1..=256).contains(&raster) && lit {
                    0x27
                } else {
                    0
                }
            };
            *pixel = PixelCode((6 << 24) | code);
        }
        let at = start - 15 * 45 + u64::from(raster) * LINE_TICKS + (first as u64) * 45;
        writer.span(
            Span {
                raster,
                start: at,
                period: 45,
            },
            &row[first..end],
        );
    }
}

#[test]
#[ignore = "assemble testroms/a2600 and set TOP_A2600_TESTROMS"]
fn a2600_ca65_video() {
    for (name, late) in [("cells.a26", false), ("late.a26", true)] {
        let mut m = boot(Config::default(), &fixture(name));
        capture(&mut m, &mut ());
        let mut actual = Arenas::new();
        let mut golden = Arenas::new();
        let mut writer = actual.writer();
        let opening = m.a2600_video_start();
        let field = capture(&mut m, &mut writer);
        assert!(field.aligned);
        assert_eq!(field.end - field.start, 262 * LINE_TICKS);
        let mut oracle = golden.writer();
        expected(&mut oracle, field.start, late);
        let want = oracle
            .finish_source(field, SourceId::Tia, field.start - 675)
            .digest()
            .unwrap();
        assert_eq!(
            want,
            if late {
                0xc882_4052_ec59_44a3
            } else {
                0xcfa0_1ce9_48e7_674c
            }
        );
        std::println!("{name} expected VID2 {want:016x}");
        let actual_field = opening.finish(&m, writer);
        assert_eq!(actual_field.spans[0].start, 675);
        let got = actual_field.digest().unwrap();
        for (i, (a, b)) in actual.codes.iter().zip(&golden.codes).enumerate() {
            assert_eq!(
                a,
                b,
                "{name} raster {} h {}",
                (i + 15) / 228,
                (i + 15) % 228
            );
        }
        assert_eq!(got, want);
    }
}

#[test]
#[ignore = "time the optimized test executable externally under nice"]
fn a2600_video_throughput() {
    let mut m = boot(Config::default(), &fixture("cells.a26"));
    capture(&mut m, &mut ());
    let mut arenas = Arenas::new();
    let mut workspace = FrameWorkspace {
        recovery: &mut m.slot(),
        equality: &mut m.slot(),
    };
    for _ in 0..1000 {
        let start = m.cut().edge;
        let result = m.run_frame_video(
            &mut Play,
            Time::md(start + MAX_FIELD_TICKS),
            &mut workspace,
            &mut arenas.writer(),
        );
        assert_eq!(result.end, Some(FieldEnd::QualifiedFall));
        assert_eq!(m.cut().edge - start, 262 * LINE_TICKS);
        core::hint::black_box(&arenas.codes);
    }
}

#[test]
#[ignore = "set TOP_A2600_RETAIL to the uncompressed R-CART image"]
fn a2600_retail_reset() {
    let rom = fs::read(env::var_os("TOP_A2600_RETAIL").unwrap()).unwrap();
    assert_eq!(
        std::format!("{:x}", sha1::Sha1::digest(&rom)),
        "e07e48d463d30321239a8acc00c490f27f1f7422"
    );
    let mut m = boot(Config::default(), &rom);
    let mut arenas = Arenas::new();
    // Power-on initialization can exceed the forced-field ceiling.
    // Wait for the game selection screen, then hold Game Reset.
    let mut stationary = Vec::new();

    for n in 0..160 {
        if n == 145 {
            // Hold right on the left joystick via the test-only RIOT pin fixture.
            m.machine.sys.controller_pins = 0x7f;
        }
        if n == 100 || n == 120 {
            m.a2600_submit_switch(m.cut(), ConsoleSwitch::Reset, n == 100)
                .unwrap();
        }
        let mut writer = arenas.writer();
        let start = m.a2600_video_start();
        let result = m.run_frame_video(
            &mut Play,
            Time::md(start.at + MAX_FIELD_TICKS),
            &mut FrameWorkspace {
                recovery: &mut m.slot(),
                equality: &mut m.slot(),
            },
            &mut writer,
        );
        let field = start.finish(&m, writer);
        if n < 2 {
            continue;
        }
        assert_eq!(result.end, Some(FieldEnd::QualifiedFall));
        assert!(field.info.aligned && field.info.complete);
        assert_eq!(field.info.end - field.info.start, 262 * LINE_TICKS);
        let count = |code| {
            field
                .codes
                .iter()
                .filter(|p| p.0 & (PixelCode::SOURCE_BLANK | 127) == code)
                .count()
        };
        if n == 99 {
            assert_eq!(count(100), 20);
        }
        if n == 144 {
            // New playfield with a gate and a movable square.
            assert_eq!(count(100), 0);
            assert!(count(13) > 14000 && count(0) > 100);
            stationary.extend_from_slice(field.codes);
        }
        // A 4 by 8 square advances three pixels every three frames.
        // Compare corresponding rows to exclude animation elsewhere.
        if matches!(n, 150 | 153 | 156 | 159) {
            let dx = n - 144;
            for y in 0..8 {
                let left = 41_861 + 228 * y;
                let right = left + dx;
                assert_ne!(stationary[left], field.codes[left]);
                assert_eq!(&stationary[left..left + 4], &field.codes[right..right + 4]);
                assert_ne!(field.codes[right + 3], field.codes[right + 4]);
            }
        }
    }
}

#[test]
fn a2600_video_catch_up_matches_reference() {
    let code = [
        0xa9, 0xff, 0x85, 0x1b, 0x85, 0x0d, 0x85, 6, 0x85, 0x10, 0x85, 2, 0x85, 0x2a, 0x85, 0x20,
        0xa5, 2, 0x85, 3, 0x4c, 0, 0xf0,
    ];
    for rom in [program(&code), program(SYNC_CODE)] {
        let mut machines = [boot(Config::default(), &rom), boot(Config::default(), &rom)];
        let mut traces =
            core::array::from_fn::<_, 2, _>(|_| Inspect::trace(Trace::default(), TableKind::Exact));
        let mut arenas = [Arenas::new(), Arenas::new()];
        for m in &mut machines {
            m.a2600_submit_switch(Time::md(7042), ConsoleSwitch::Select, true)
                .unwrap();
        }
        let mut from = 0;
        for to in [
            1,
            44,
            45,
            46,
            134,
            135,
            136,
            7043,
            LINE_TICKS - 1,
            LINE_TICKS,
            FALL - 1,
            FALL,
            FALL + 1,
            RSYNC + 1,
            RSYNC + CPU_TICKS,
            20 * LINE_TICKS,
        ] {
            let mut digests = [0; 2];
            for i in 0..2 {
                let mut writer = arenas[i].writer();
                let mut exec = Execution::new(&mut traces[i], to, &TABLE);
                let m = &mut machines[i].machine;
                m.begin_provisional();
                if i == 0 {
                    m.sys.render(&mut exec, from, false, &mut writer);
                } else {
                    m.sys.reference(&mut exec, from, false, &mut writer);
                }
                m.set_cut(Time::md(to));
                digests[i] = digest(writer, info(from, to, false));
            }
            assert_eq!(traces[0].obs, traces[1].obs, "trace at {to}");
            assert_eq!(digests[0], digests[1], "VID2 at {to}");
            assert_eq!(
                positional(&machines[0]),
                positional(&machines[1]),
                "state at {to}"
            );
            from = to;
        }
    }
}

fn render_to(m: &mut System<A2600>, to: u64, output: &mut FieldWriter<'_>) {
    let result = m.run_frame_video(
        &mut Play,
        Time::md(to),
        &mut FrameWorkspace {
            recovery: &mut m.slot(),
            equality: &mut m.slot(),
        },
        output,
    );
    assert_eq!(result.outcome, RunOutcome::Reached(Time::md(to)));
}

fn tie_program(later: bool) -> Vec<u8> {
    let mut code = vec![
        0xa9, 255, 0x85, 0x1b, 0x85, 0x1c, 0x85, 6, 0x85, 2, 0x85, 16, 0x85, 17, 0x85, 2,
    ];
    // The power-on decode can overlap on line 1. Clear the sticky
    // result before testing the first new hit on line 2.
    code.extend([0x85, 0x2c]);
    if later {
        code.extend([0xea; 9]);
    } else {
        code.extend([0xea; 7]);
        code.extend([0x24, 0x80]);
    }
    code.extend([
        0xa5, 7, 0x85, 0x2c, 0x85, 9, 0x85, 2, 0xa9, 0x90, 0x85, 0x20, 0xea, 0xea, 0xea, 0x85,
        0x2a, 0x85, 2, 0x02,
    ]);
    program(&code)
}

#[test]
fn a2600_video_ties_and_retained_pixels() {
    // Change the final padding instruction by one CPU cycle. The CXPPMM
    // sample then brackets the first P0/P1 overlap on line 2 at h=71.
    for later in [false, true] {
        let rom = tie_program(later);
        let reset = LINE_TICKS + 9 * 45;
        let hit = 2 * LINE_TICKS + 71 * 45;
        let read = 2 * LINE_TICKS + if later { 72 * 45 } else { 69 * 45 };
        let clear = read + 9 * 45;
        let colour = clear + 9 * 45;
        let motion = 3 * LINE_TICKS + 42 * 45;
        let until = 5 * LINE_TICKS;
        let mut edges = vec![hit, motion + 6 * 45, motion + 10 * 45];
        for t in [
            reset,
            reset + 9 * 45,
            read,
            clear,
            colour,
            motion - 27 * 45,
            motion,
        ] {
            edges.extend([t - CPU_TICKS, t - 1, t]);
        }
        check_splits(Config::default(), &rom, &edges, until);
        let mut straight = boot(Config::default(), &rom);
        let mut arena = Arenas::new();
        let mut writer = arena.writer();
        render_to(&mut straight, until, &mut writer);
        let full = digest(writer, info(0, until, false));
        let index = (colour / 45) as usize;
        assert_eq!(arena.codes[index - 1].0 & 127, 0);
        assert_eq!(arena.codes[index].0 & 127, if later { 67 } else { 3 });
        assert_eq!(arena.codes[2 * 228 + 70].0 & 127, 0);
        assert_eq!(arena.codes[2 * 228 + 71].0 & 127, 127);
        let mut split = Arenas::new();
        for edge in edges.into_iter().flat_map(|t| [t - 1, t, t + 1]) {
            let mut m = boot(Config::default(), &rom);
            let mut output = split.writer();
            render_to(&mut m, edge, &mut output);
            if edge == read {
                assert_eq!(m.machine.sys.board.residue, if later { 0x87 } else { 7 });
            }
            if edge == clear + 1 {
                assert_eq!(m.a2600_peek(7) & 0x80, if later { 0 } else { 128 });
            }
            let mut restored = boot(Config::default(), &rom);
            restored
                .a2600_decode(&positional(&m), &mut restored.state_scratch())
                .unwrap();
            render_to(&mut restored, until, &mut output);
            assert_eq!(
                digest(output, info(0, until, false)),
                full,
                "split at {edge}"
            );
        }

        for at in [
            reset - CPU_TICKS,
            read - 1,
            clear - 1,
            colour - 1,
            motion - 1,
        ] {
            let mut m = boot(Config::default(), &rom);
            let mut output = split.writer();
            let mut inspect = Inspect::trace(
                Trace {
                    watch: Some(at),
                    ..Trace::default()
                },
                TableKind::Exact,
            );
            inspect.stopping = true;
            let result = m.run_frame_stoppable_video(
                &mut inspect,
                Time::md(until),
                &mut FrameWorkspace {
                    recovery: &mut m.slot(),
                    equality: &mut m.slot(),
                },
                None,
                Some(&mut output),
            );
            assert!(matches!(result.outcome, RunOutcome::Stopped { .. }));
            assert_eq!(m.cut().edge, if at % CPU_TICKS == 0 { at } else { at + 1 });
            render_to(&mut m, until, &mut output);
            assert_eq!(digest(output, info(0, until, false)), full, "watch at {at}");
            assert_eq!(positional(&m), positional(&straight));
        }
    }
}
