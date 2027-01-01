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
        let at = start - 15 * COLOUR_TICKS
            + u64::from(raster) * LINE_TICKS
            + (first as u64) * COLOUR_TICKS;
        writer.span(
            Span {
                raster,
                start: at,
                period: u64::from(top_tia::PERIOD),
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
            .finish_source(field, SourceId::Tia, field.start - 15 * COLOUR_TICKS)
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
        assert_eq!(actual_field.spans[0].start, 15 * u64::from(top_tia::PERIOD));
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
            m.a2600_submit_input(
                m.cut(),
                Input::Joypad {
                    port: 0,
                    directions: 8,
                    fire: false,
                    extra: [false; 2],
                },
            )
            .unwrap();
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

fn compare_chunks(rom: &[u8], cuts: &[u64], expected: Option<(u64, FieldEnd)>) {
    compare_inputs(Config::default(), &[], rom, cuts, expected);
}

/// Run the catch-up and the one-clock reference side by side through `inputs`.
fn compare_inputs(
    config: Config,
    inputs: &[(u64, io::Input)],
    rom: &[u8],
    cuts: &[u64],
    expected: Option<(u64, FieldEnd)>,
) {
    let mut machines = [boot(config, rom), boot(config, rom)];
    let mut traces =
        core::array::from_fn::<_, 2, _>(|_| Inspect::trace(Trace::default(), TableKind::Exact));
    let mut arenas = [Arenas::new(), Arenas::new()];
    for m in &mut machines {
        m.a2600_submit_switch(Time::md(7042), ConsoleSwitch::Select, true)
            .unwrap();
        for &(at, input) in inputs {
            m.a2600_submit_input(Time::md(at), input).unwrap();
        }
    }
    let mut from = 0;
    for &to in cuts {
        // Only the catch-up side crosses a positional save/restore at every cut.
        let mut restored = boot(config, rom);
        restored
            .a2600_decode(&positional(&machines[0]), &mut restored.state_scratch())
            .unwrap();
        machines[0] = restored;
        let mut digests = [0; 2];
        let end = expected.map_or(to, |(limit, _)| limit.min(to));
        for i in 0..2 {
            let mut writer = arenas[i].writer();
            let mut exec = Execution::new_reference(&mut traces[i], Time::md(to), &TABLE);
            let mut access = machines[i].access(&owner::KEY);
            let mut pass = access.begin_pass();
            let m = pass.machine_mut();
            if i == 0 {
                m.render(&mut exec, from, expected.is_some(), &mut writer);
            } else {
                m.reference(&mut exec, from, expected.is_some(), &mut writer);
            }
            assert_eq!(exec.stop_at(), end);
            pass.commit(Time::md(end));
            digests[i] = digest(writer, info(from, end, false));
        }
        assert_eq!(traces[0].obs, traces[1].obs, "trace at {end}");
        assert_eq!(digests[0], digests[1], "VID2 at {end}");
        assert_eq!(
            positional(&machines[0]),
            positional(&machines[1]),
            "state at {end}"
        );
        from = end;
    }
    if let Some((at, reason)) = expected {
        let boundary = machines[0].a2600_timing().boundary().unwrap();
        assert_eq!((boundary.at, boundary.reason), (at, reason));
    }
}

#[test]
fn a2600_video_catch_up_matches_reference() {
    let code = [
        0xa9, 0xff, 0x85, 0x1b, 0x85, 0x0d, 0x85, 6, 0x85, 0x10, 0x85, 2, 0x85, 0x2a, 0x85, 0x20,
        0x85, 1, 0x85, 0x2c, // HMOVE, HMP0, VBLANK, CXCLR
        0x85, 0x25, 0x85, 0x27, 0x85, 0x1d, 0x85, 0x1e, 0x85, 0x1f, // VDEL, ENA
        0x85, 4, 0x85, 0x0b, 0x85, 0x2b, 0x85, 0x28, // NUSIZ, REFP, HMCLR, RESMP
        0xa9, 0, 0x85, 0x28, 0x85, 1, 0xa5, 2, 0x85, 3, 0x4c, 0, 0xf0,
    ];
    // At t the strobe is pending on the board, at t+1 the TIA owns its delay.
    let pf = 15 * CPU_TICKS;
    let motion = LINE_TICKS + 3 * CPU_TICKS;
    let blank = LINE_TICKS + 9 * CPU_TICKS;
    let cuts = [
        1,
        COLOUR_TICKS - 1,
        COLOUR_TICKS,
        COLOUR_TICKS + 1,
        CPU_TICKS - 1,
        CPU_TICKS,
        CPU_TICKS + 1,
        pf,
        pf + 1,
        7043,
        LINE_TICKS - 1,
        LINE_TICKS,
        motion,
        motion + 1,
        blank,
        blank + 1,
        FALL - 1,
        FALL,
        FALL + 1,
        RSYNC + 1,
        RSYNC + CPU_TICKS,
        20 * LINE_TICKS,
    ];
    let rom = program(&code);
    let mut pending = boot(Config::default(), &rom);
    for (t, register) in [(pf, 0x0d), (motion, 0x2a), (blank, 1)] {
        play(&mut pending, t);
        assert_eq!(pending.machine().board.tia_write, Some([register, 0xff]));
    }
    compare_chunks(&rom, &cuts, None);
    compare_chunks(&program(SYNC_CODE), &cuts, None);
    compare_chunks(
        &program(SYNC_CODE),
        &[1, FALL - 1, FALL + CPU_TICKS],
        Some((FALL, FieldEnd::QualifiedFall)),
    );
    // Hold VSYNC high and loop on WSYNC through the forced cut.
    let held = program(&[0xa9, 2, 0x85, 0, 0x85, 2, 0x4c, 4, 0xf0]);
    compare_chunks(
        &held,
        &[LINE_TICKS, MAX_FIELD_TICKS - 1, MAX_FIELD_TICKS + CPU_TICKS],
        Some((MAX_FIELD_TICKS, FieldEnd::Forced675)),
    );
}

#[test]
fn a2600_light_guns_see_the_same_beam_as_the_reference() {
    // COLUBK $2E, then the input latches on and off around the reads of both
    // trigger pins, so a pulse can begin and end anywhere in a run.
    let rom = program(&[
        0xa9, 0, 0x85, 1, 0xa9, 0x2e, 0x85, 9, 0xa5, 12, 0x85, 0x80, 0xa9, 0x40, 0x85, 1, 0xa5, 12,
        0xa5, 13, 0x85, 0x81, 0xa9, 0, 0x85, 1, 0x4c, 8, 0xf0,
    ]);
    let config = Config {
        controllers: [Controller::LightGun; 2],
        ..Config::default()
    };
    let aim = |port, x, y, offscreen, trigger| io::Input::Gun {
        port,
        x,
        y,
        offscreen,
        trigger,
    };
    let inputs = [
        (0, aim(0, 80, 6, false, false)),
        (0, aim(1, 0, 3, false, true)),
        (5 * LINE_TICKS + 777, aim(0, 100, 6, false, true)),
        (9 * LINE_TICKS + 5, aim(1, 0, 0, true, false)),
    ];
    let mut cuts = Vec::from([1]);
    cuts.extend((1..14 * 5).map(|n| n * LINE_TICKS / 5 + n % COLOUR_TICKS));
    compare_inputs(config, &inputs, &rom, &cuts, None);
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

fn overlap_program(later: bool) -> Vec<u8> {
    // Stretch both players, reset in blank, then move them left three clocks.
    // The next line's first overlap is exactly at the h=69 CPU boundary.
    let mut code = vec![
        0xa9, 255, 0x85, 0x1b, 0x85, 0x1c, 0x85, 6, 0xa9, 5, 0x85, 4, 0x85, 5, 0xa9, 0x32, 0x85,
        0x20, 0x85, 0x21, 0x85, 2, 0x85, 16, 0x85, 17, 0x85, 2, 0x85, 0x2a, 0x85, 2, 0x85,
        0x2c, // discard all hits from the setup lines
    ];
    if later {
        code.extend([0xea; 9]);
    } else {
        code.extend([0xea; 7]);
        code.extend([0x24, 0x80]);
    }
    code
}

const HIT: u64 = 3 * LINE_TICKS + 69 * COLOUR_TICKS;

#[test]
fn a2600_video_delayed_collision_inhibit() {
    // A=$32. With one strobe per cycle, set VBLANK on the first hit,
    // then clear the sticky bit while the 16-clock overlap continues.
    let mut code = overlap_program(false);
    code.extend([0x85, 1, 0x85, 0x2c, 0x02]);
    let rom = program(&code);
    let clear = HIT + 9 * COLOUR_TICKS;
    let until = HIT + 16 * COLOUR_TICKS;
    check_splits(
        Config::default(),
        &rom,
        &[HIT, HIT + COLOUR_TICKS, clear],
        until,
    );
    let mut m = boot(Config::default(), &rom);
    for cc in 0..16 {
        play(&mut m, HIT + cc * COLOUR_TICKS);
        if cc == 0 {
            assert_eq!(m.a2600_peek(7) & 128, 0);
        }
        play(&mut m, HIT + cc * COLOUR_TICKS + 1);
        assert_eq!(m.a2600_timing().vblank(), cc >= 1);
        assert_eq!(m.a2600_peek(7) & 128 != 0, cc < 9);
    }
}

fn tie_program(later: bool) -> Vec<u8> {
    let mut code = overlap_program(later);
    code.extend([
        0xa5, 7, 0x85, 0x2c, 0x85, 9, 0x85, 2, 0xa9, 0x90, 0x85, 0x20, 0xea, 0xea, 0xea, 0x85,
        0x2a, 0x85, 2,
    ]);
    // Strobe RESP0 during the active copy at h=81 or h=84.
    if later {
        code.extend([0xea; 11]);
        code.extend([0x24, 0x80]);
    } else {
        code.extend([0xea; 12]);
    }
    code.extend([0x85, 0x10, 0x85, 2, 0x02]);
    program(&code)
}

fn assert_tie_pixels(arena: &Arenas, colour: u64, resp: u64, later: bool) {
    let pixel = |at: u64| arena.codes[(at / COLOUR_TICKS) as usize].0 & 0x00ff_ffff;
    assert_eq!(pixel(colour - COLOUR_TICKS), 0);
    assert_eq!(pixel(colour), if later { 67 } else { 3 });
    assert_eq!(pixel(HIT - COLOUR_TICKS), 0);
    assert_eq!(pixel(HIT), 127);
    // $90 at h=42 delivers one extra advance, moving x=1 to x=8.
    let x = |n: u64| pixel(4 * LINE_TICKS + (68 + n) * COLOUR_TICKS);
    for n in 0..8 {
        assert_eq!(x(n), PixelCode::SOURCE_BLANK | HBLANK);
    }
    for n in 8..24 {
        assert_eq!(x(n), 127);
    }
    assert_ne!(x(24), 127);
    // An active copy survives RESP0. The next stretched copy starts
    // six clocks after the reset phase on the following line.
    assert_eq!(pixel(resp - COLOUR_TICKS), 127);
    assert_eq!(pixel(resp), 127);
    let next = resp + LINE_TICKS + 6 * COLOUR_TICKS;
    assert_ne!(pixel(next - COLOUR_TICKS), 127);
    assert_eq!(pixel(next), 127);
}

#[test]
fn a2600_video_ties_and_retained_pixels() {
    for later in [false, true] {
        let rom = tie_program(later);
        let reset = LINE_TICKS + 9 * COLOUR_TICKS;
        let shift = if later { CPU_TICKS } else { 0 };
        let read = HIT + shift;
        let clear = read + 9 * COLOUR_TICKS;
        let colour = clear + 9 * COLOUR_TICKS;
        let motion = 4 * LINE_TICKS + 42 * COLOUR_TICKS;
        let resp = 5 * LINE_TICKS + 81 * COLOUR_TICKS + shift;
        let until = 7 * LINE_TICKS;
        let mut edges = vec![HIT, motion + 6 * COLOUR_TICKS, motion + 10 * COLOUR_TICKS];
        for t in [
            reset,
            reset + 9 * COLOUR_TICKS,
            read,
            clear,
            colour,
            motion - 27 * COLOUR_TICKS,
            motion,
            resp,
        ] {
            edges.extend([t - CPU_TICKS, t - 1, t]);
        }
        check_splits(Config::default(), &rom, &edges, until);
        let mut straight = boot(Config::default(), &rom);
        let mut arena = Arenas::new();
        let mut writer = arena.writer();
        render_to(&mut straight, until, &mut writer);
        let full = digest(writer, info(0, until, false));
        assert_tie_pixels(&arena, colour, resp, later);
        let mut split = Arenas::new();
        for edge in edges.into_iter().flat_map(|t| [t - 1, t, t + 1]) {
            let mut m = boot(Config::default(), &rom);
            let mut output = split.writer();
            render_to(&mut m, edge, &mut output);
            if edge == read {
                assert_eq!(m.machine().board.residue, if later { 0x87 } else { 7 });
            }
            if edge == clear + 1 {
                assert_eq!(m.a2600_peek(7) & 0x80, 128);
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
            resp - 1,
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
