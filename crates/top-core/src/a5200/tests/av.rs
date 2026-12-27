// SPDX-License-Identifier: MPL-2.0

use super::*;
use top_bus::av::{
    AudioSink, AvSink, Field, FieldWriter, PcmBatch, PixelCode, SourceLine, SourceSpan,
};

#[derive(Default, Debug, PartialEq, Eq)]
struct Pcm(Vec<(u64, [i16; 2])>);

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        for (index, frame) in (batch.first..).zip(batch.frames.iter().copied()) {
            assert_eq!(frame[0], frame[1]);
            assert!(self.0.last().is_none_or(|(last, _)| index == last + 1));
            self.0.push((index, frame));
        }
    }
}

fn capture<X: crate::Exec>(
    system: &mut System<A5200>,
    exec: &mut X,
    edge: u64,
    writer: &mut impl top_bus::av::FrameSink,
) where
    X::Obs: Rewind,
{
    let mut recovery = system.slot();
    assert!(matches!(
        system.run_a5200_with_output(exec, Time::md(edge), &mut recovery, writer),
        RunOutcome::Reached(cut) if cut.edge == edge
    ));
}

struct Raster {
    lines: Vec<SourceLine>,
    spans: Vec<SourceSpan>,
    codes: Vec<PixelCode>,
}

impl Raster {
    fn new() -> Self {
        Self {
            lines: vec![SourceLine::default(); 262],
            spans: vec![SourceSpan::default(); 262],
            codes: vec![PixelCode(0); 262 * 228],
        }
    }

    fn writer(&mut self) -> FieldWriter<'_> {
        FieldWriter::new(&mut self.lines, &mut self.spans, &mut self.codes)
    }
}

fn word(field: &Field<'_>, raster: u16, clock: usize) -> PixelCode {
    let line = field
        .lines
        .iter()
        .find(|line| line.raster == raster)
        .unwrap();
    let span = field.spans[line.first_span as usize];
    field.codes[span.first as usize + clock]
}

#[test]
fn a5200_native_field_keeps_odd_scroll_hires_and_mode9_context_across_cuts() {
    let exercise = |split: bool, restore: bool| {
        let mut sys = boot(Config::default());
        let mut raster = Raster::new();
        let mut writer = raster.writer();
        let field = sys.a5200_predict_field().unwrap();
        mode_e(&mut sys, 0x22);
        tamper(&mut sys, |machine| {
            assert!(machine.dram.set(0x1100, 0x5f)); // Mode F LMS with HSCROL
            assert!(machine.dram.fill(0x1000, 48, 0x55));
            machine.bus_write(0xd404, 1);
            machine.bus_write(0xc017, 0x0c);
            machine.bus_write(0xc018, 0x42);
            machine.bus_write(0xc01a, 0x24);
            machine.bus_write(0xc000, 60);
            machine.bus_write(0xc00d, 0x80);
            machine.bus_write(0xc01d, 2);
        });
        // The PRIOR write uses the free slot between two mode F bitmap reads.
        // At x203 and x204 the shifted 0x55 pattern yields AN data 1 and 1.
        let slot = g(8, 101);
        let x = 203;
        let odd = slot + COLOUR_TICKS;
        capture(&mut sys, &mut Play, slot, &mut writer);
        arm_store(&mut sys, 0xc01b, 0x40);
        assert!(tamper(&mut sys, |m| m
            .dram
            .write(usize::from(RAM_CODE + 3), &[0xad, 0x04, 0xc0])));
        if split {
            for edge in [
                odd - 23,
                odd - 22,
                odd,
                odd + 1,
                odd + 22,
                odd + 23,
                odd + 45,
                odd + 46,
            ] {
                capture(&mut sys, &mut Play, edge, &mut writer);
                if (odd..=odd + COLOUR_TICKS).contains(&edge) {
                    assert!(writer.prefix().codes() <= 8 * 228 + x);
                }
                if edge == odd + 23 {
                    assert_eq!(
                        sys.machine().gtia.held_clock(),
                        Some(u8::try_from(x).unwrap())
                    );
                    assert_eq!(writer.prefix().codes(), 8 * 228 + x);
                    if restore {
                        let prefix = writer.prefix();
                        let mut saved = vec![0; sys.a5200_positional_len()];
                        let mut scratch = sys.state_scratch();
                        sys.a5200_encode(&mut saved, &mut scratch).unwrap();
                        let mut resumed = boot(Config::default());
                        resumed.a5200_decode(&saved, &mut scratch).unwrap();
                        sys = resumed;
                        writer = raster.writer();
                        writer.resume(prefix);
                    }
                }
            }
        }
        let mut trace = Inspect::trace(BusTrace::default(), TableKind::Exact);
        capture(&mut sys, &mut trace, field.target.edge, &mut writer);
        let picture = sys.a5200_finish_field(field, writer).unwrap();
        assert_eq!(picture.codes.len(), 248 * 228);
        assert_eq!(picture.lines[8].origin, g(8, 0));
        assert_eq!(picture.spans[8].period, COLOUR_TICKS);
        assert_eq!(word(&picture, 8, 0).0, 0x1404_0000);
        // W = 4*1 + 1. Its bit 2 selects COLPF1 for the right half.
        assert_eq!(word(&picture, 8, x).0, 0x1400_02d5);
        assert!(
            picture.codes[8 * 228 + 55..8 * 228 + 120]
                .iter()
                .any(|code| { code.0 & 0x0fff == 0x04c2 || code.0 & 0x0fff == 0x042c })
        );
        let collision = trace.obs.events.iter().find_map(|event| match event {
            ProbeEvent::After {
                addr: 0xc004,
                data,
                kind: CycleKind::Read,
                ..
            } => Some(*data),
            _ => None,
        });
        assert_eq!(collision.map(|value| value & 4), Some(4));
        (
            picture.digest().unwrap(),
            picture.codes.to_vec(),
            hash(&mut sys),
        )
    };
    let whole = exercise(false, false);
    assert_eq!(exercise(true, false), whole);
    assert_eq!(exercise(true, true), whole);
}

#[test]
fn a5200_native_field_rejects_short_arenas_and_missing_prefix() {
    let mut sys = boot(Config::default());
    let field = sys.a5200_predict_field().unwrap();
    let mut lines = [SourceLine::default(); 1];
    let mut spans = [SourceSpan::default(); 1];
    let mut codes = [PixelCode(0); 1];
    let mut short = FieldWriter::new(&mut lines, &mut spans, &mut codes);
    capture(&mut sys, &mut Play, field.target.edge, &mut short);
    assert!(
        sys.a5200_finish_field(field, short)
            .unwrap()
            .digest()
            .is_none()
    );

    let field = sys.a5200_predict_field().unwrap();
    run(&mut sys, field.start.edge + 6 * COLOUR_TICKS);
    let mut raster = Raster::new();
    let mut suffix = raster.writer();
    capture(&mut sys, &mut Play, field.target.edge, &mut suffix);
    let picture = sys.a5200_finish_field(field, suffix).unwrap();
    assert_eq!(picture.lines[0].origin, field.start.edge);
    assert_eq!(picture.spans[0].start, 6 * COLOUR_TICKS);
    assert!(!picture.info.complete);
    assert_eq!(picture.digest(), None);
}

#[test]
fn a5200_pcm_and_random_match_with_trace_split_and_restore() {
    let execute = |split: bool, restore: bool, trace_on: bool, pixels: bool| {
        let mut sys = boot(Config::default());
        // Read RANDOM both canonically and via bus inspection. Flip CONSOL
        // while the volume and timer are live, and run a continuous tone.
        program_at(
            &mut sys,
            &[
                0xa9, 0x03, 0x8d, 0x0f, 0xe8, // Enable POKEY clocks
                0xa9, 0x02, 0x8d, 0x00, 0xe8, // AUDF1
                0xa9, 0xaf, 0x8d, 0x01, 0xe8, // AUDC1
                0xad, 0x0a, 0xe8, 0x85, 0x81, // LDA RANDOM / STA $81
                0xa9, 0x08, 0x8d, 0x1f, 0xc0, 0xad, 0x0a, 0xe8, 0x85, 0x82, 0xa9, 0x00, 0x8d, 0x1f,
                0xc0, 0x4c, 0x0f, 0x06,
            ],
        );
        let mut pcm = Pcm::default();
        let mut raster = Raster::new();
        let mut writer = raster.writer();
        let mut trace = Inspect::trace(BusTrace::default(), TableKind::Exact);
        let mut sink = ();
        let field = sys.a5200_predict_field().unwrap();
        let edges = if split {
            &[
                1,
                45,
                46,
                1_845,
                1_846,
                3_355,
                3_356,
                3_357,
                field.target.edge,
            ][..]
        } else {
            &[field.target.edge][..]
        };
        for &edge in edges {
            let video: &mut dyn top_bus::av::FrameSink =
                if pixels { &mut writer } else { &mut sink };
            let mut output = AvSink {
                video,
                audio: &mut pcm,
            };
            if trace_on {
                capture(&mut sys, &mut trace, edge, &mut output);
            } else {
                capture(&mut sys, &mut Play, edge, &mut output);
            }
            if restore && edge == 1_846 {
                let mut saved = vec![0; sys.a5200_positional_len()];
                let mut scratch = sys.state_scratch();
                sys.a5200_encode(&mut saved, &mut scratch).unwrap();
                sys = boot(Config::default());
                sys.a5200_decode(&saved, &mut scratch).unwrap();
            }
        }
        let random = [
            sys.a5200_peek(0x81),
            sys.a5200_peek(0x82),
            sys.a5200_peek(0xe80a),
        ];
        assert_eq!(pcm.0.first(), Some(&(0, [0; 2])));
        assert!(pcm.0.iter().any(|(_, frame)| frame[0] != 0));
        assert_eq!(
            pcm.0.len() as u128,
            (u128::from(field.target.edge) * 48_000).div_ceil(u128::from(TICKS_PER_SECOND))
        );
        (pcm, random, hash(&mut sys))
    };
    let whole = execute(false, false, false, true);
    assert_eq!(execute(true, false, true, false), whole);
    assert_eq!(execute(true, true, true, true), whole);
    assert_eq!(execute(true, true, false, false), whole);
}

#[test]
fn a5200_consol_bit3_stays_out_of_pokey() {
    for tone in [false, true] {
        let setup = || {
            let mut sys = boot(Config::default());
            tamper(&mut sys, |m| {
                m.bus_write(0xe80f, 3);
                if tone {
                    m.bus_write(0xe808, 0x40); // Clock channel 1 at the fast rate.
                    m.bus_write(0xe800, 2);
                    m.bus_write(0xe801, 0xaf);
                }
            });
            sys
        };
        // Choose a real POKEY output edge to coincide with the CONSOL write.
        let first = if tone {
            let mut witness = setup();
            (10..128)
                .map(|cycle| cycle * SLOT_TICKS)
                .find(|&slot| {
                    let edge = slot + COLOUR_TICKS;
                    run(&mut witness, edge);
                    let before = witness.machine().pokey.audio().mixed;
                    run(&mut witness, edge + 1);
                    witness.machine().pokey.audio().mixed != before
                })
                .expect("fast tone must change at phi2")
        } else {
            10 * SLOT_TICKS
        };
        let exercise = |speaker: bool, split: bool| {
            let mut sys = setup();
            let mut pcm = Pcm::default();
            let mut output = AvSink {
                video: &mut (),
                audio: &mut pcm,
            };
            let mut pins = Vec::new();
            for (slot, enabled) in [(first, true), (first + 160 * SLOT_TICKS, false)] {
                capture(&mut sys, &mut Play, slot, &mut output);
                // Isolated audio also exercises the first write of the
                // chip's unchanged power-on latch value.
                let on = if tone { 8 } else { 15 };
                arm_store(&mut sys, 0xc01f, if speaker && enabled { on } else { 0 });
                let edge = slot + COLOUR_TICKS;
                if split {
                    capture(&mut sys, &mut Play, edge, &mut output);
                }
                capture(&mut sys, &mut Play, edge + 1, &mut output);
                pins.push(sys.machine().pokey.audio());
                capture(&mut sys, &mut Play, edge + 7_000, &mut output);
            }
            (pcm, pins, sys.a5200_peek(0xe80a))
        };
        let enabled = exercise(true, false);
        assert_eq!(exercise(true, true), enabled);
        let disabled = exercise(false, false);
        assert_eq!(enabled.1, disabled.1);
        assert_eq!(enabled.2, disabled.2);
        assert_ne!(enabled.0, disabled.0);
        if !tone {
            assert!(disabled.0.0.iter().all(|(_, frame)| *frame == [0; 2]));
        }
    }
}

fn stock_logo(bios: &[u8], cart: &[u8]) -> System<A5200> {
    System::a5200_power_on(
        Config::default(),
        Scheme::Linear4,
        cart,
        FirmwareRole::Stock,
        Some(bios),
        INSTANCE,
    )
    .unwrap()
}

#[test]
fn a5200_stock_bios_captures_the_cartridge_title() {
    let Some(bios) = stock_bios() else {
        return;
    };
    let cart = hello();
    let mut blank = cart;
    blank[0xfe8..0xffc].fill(0);
    let mut logo = stock_logo(&bios, &cart);
    let mut blank_logo = stock_logo(&bios, &blank);
    let mut logo_raster = Raster::new();
    let mut blank_raster = Raster::new();
    let acquire = |sys: &mut System<A5200>, raster: &mut Raster| {
        run(sys, FIRST_FIELD_CUT + 10 * FIELD_TICKS);
        let field = sys.a5200_predict_field().unwrap();
        let mut writer = raster.writer();
        capture(sys, &mut Play, field.target.edge, &mut writer);
        sys.a5200_finish_field(field, writer)
            .unwrap()
            .digest()
            .unwrap()
    };
    assert_ne!(
        acquire(&mut logo, &mut logo_raster),
        acquire(&mut blank_logo, &mut blank_raster)
    );
    let ram: Vec<_> = (0..0x4000)
        .map(|address| logo.a5200_peek(address))
        .collect();
    assert!(ram.windows(20).any(|bytes| bytes == &cart[0xfe8..0xffc]));
    let different_rows = logo_raster
        .codes
        .chunks_exact(228)
        .zip(blank_raster.codes.chunks_exact(228))
        .filter(|(visible, blank)| visible != blank)
        .count();
    // An ANTIC mode 7 title occupies one 16-scanline row.
    assert!((1..=16).contains(&different_rows));
}

fn oracle_probe(bios: &[u8]) -> (PathBuf, System<A5200>) {
    let directory = PathBuf::from(
        env::var_os("TOPEMU_A5200_ORACLE_DIR").expect("directory with verified ORACLE0 evidence"),
    );
    let cart = fs::read(directory.join("probe.a52")).unwrap();
    assert_eq!(
        format!("{:x}", Sha1::digest(&cart)),
        "fc1f729143c98c6236b2d87be9f4e6fceffe1bf5"
    );
    let sys = System::a5200_power_on(
        Config::default(),
        Scheme::Linear16OneChip,
        &cart,
        FirmwareRole::Stock,
        Some(bios),
        INSTANCE,
    )
    .unwrap();
    (directory, sys)
}

fn oracle_coordinates<const N: usize>(directory: &std::path::Path, name: &str) -> [usize; N] {
    let coordinates = fs::read_to_string(directory.join(name)).unwrap();
    coordinates
        .split_ascii_whitespace()
        .map(|value| value.parse::<usize>().unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}

// Single-source (MAME). The ORACLE0 capture supplies two palette indices.
// A research-side mapping must identify its crop in the native half grid.
#[test]
#[ignore = "M-A52 general check: fill golden"]
fn a5200_oracle0_gtia_crop_digest() {
    let Some(bios) = stock_bios() else {
        return;
    };
    let (directory, mut sys) = oracle_probe(&bios);
    let oracle = fs::read(directory.join("gtia-codes.u8")).unwrap();
    let expected_hash = "7779143abe1f8c1d14b296f59812a49789434e58b74073b4dcb2d2606af9620f";
    assert_eq!(format!("{:x}", Sha256::digest(&oracle)), expected_hash);
    assert_eq!(oracle.len(), 335 * 232);
    let [field_index, first_line, first_half_clock] =
        oracle_coordinates(&directory, "gtia-origin.txt");
    assert!(field_index >= 1);
    assert!(first_line <= 262 - 232 && first_half_clock <= 2 * 228 - 335);
    run(
        &mut sys,
        FIRST_FIELD_CUT + (field_index as u64 - 1) * FIELD_TICKS,
    );
    let field = sys.a5200_predict_field().unwrap();
    let mut raster = Raster::new();
    let mut writer = raster.writer();
    capture(&mut sys, &mut Play, field.target.edge, &mut writer);
    let picture = sys.a5200_finish_field(field, writer).unwrap();
    assert!(picture.digest().is_some());
    let mut codes = Vec::with_capacity(335 * 232);
    for line in first_line..first_line + 232 {
        for half in first_half_clock..first_half_clock + 335 {
            let code = word(&picture, u16::try_from(line).unwrap(), half / 2);
            assert!(!code.is_blank(picture.source));
            let [lumas, hue, _, _] = code.0.to_le_bytes();
            let luma = (lumas >> (4 * (half % 2))) & 0x0f;
            codes.push(hue << 4 | luma);
        }
    }
    assert_eq!(format!("{:x}", Sha256::digest(&codes)), expected_hash);
}

// Single-source (MAME board mix). ORACLE0 does not specify a signed
// PCM tolerance or where its recorder starts on the native sample grid.
#[test]
#[ignore = "M-A52 general check: fill golden"]
fn a5200_oracle0_board_pcm() {
    let Some(bios) = stock_bios() else {
        return;
    };
    let (directory, mut sys) = oracle_probe(&bios);
    let oracle = fs::read(directory.join("pokey.s16le")).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(&oracle)),
        "46238529dadba91a87948540ed90c5bdcf9e1dd1f2c517b3768c77c130680f8c"
    );
    assert_eq!(oracle.len(), 9_601 * 2);
    let [first_core, first_oracle, count, tolerance] =
        oracle_coordinates(&directory, "pokey-fit.txt");
    assert!(count >= 800 && tolerance < 32768);
    let end = (u64::try_from(first_core + count - 1).unwrap() * TICKS_PER_SECOND / 48_000) + 1;
    let mut pcm = Pcm::default();
    capture(
        &mut sys,
        &mut Play,
        end,
        &mut AvSink {
            video: &mut (),
            audio: &mut pcm,
        },
    );
    let expected = oracle[2 * first_oracle..2 * (first_oracle + count)].chunks_exact(2);
    for ((index, [actual, _]), expected) in
        pcm.0[first_core..first_core + count].iter().zip(expected)
    {
        let expected = i16::from_le_bytes(expected.try_into().unwrap());
        assert!(
            usize::from(actual.abs_diff(expected)) <= tolerance,
            "PCM sample {index}: {actual}, oracle {expected}"
        );
    }
}

#[test]
fn a5200_debug_replay_commits_one_av_prefix() {
    let run_field = |stop| {
        let mut sys = boot(Config::default());
        let field = sys.a5200_predict_field().unwrap();
        let mut pcm = Pcm::default();
        let mut raster = Raster::new();
        let mut writer = raster.writer();
        let mut output = AvSink {
            video: &mut writer,
            audio: &mut pcm,
        };
        let mut recovery = sys.slot();
        let mut endpoint = sys.slot();
        if stop {
            let mut inspect = Inspect::trace(
                BusTrace {
                    stop: Some((0x80, CycleKind::Write)),
                    ..BusTrace::default()
                },
                TableKind::Exact,
            );
            inspect.stopping = true;
            let RunOutcome::Stopped { cut, .. } = sys.run_a5200_stoppable_with_output(
                &mut inspect,
                field.target,
                &mut recovery,
                &mut endpoint,
                &mut output,
            ) else {
                panic!("expected mailbox stop");
            };
            assert!(cut.edge < field.target.edge);
            inspect.obs.stop = None;
            assert!(matches!(
                sys.run_a5200_stoppable_with_output(
                    &mut inspect,
                    field.target,
                    &mut recovery,
                    &mut endpoint,
                    &mut output,
                ),
                RunOutcome::Reached(reached) if reached == field.target
            ));
        } else {
            capture(&mut sys, &mut Play, field.target.edge, &mut output);
        }
        let picture = sys.a5200_finish_field(field, writer).unwrap();
        (picture.digest().unwrap(), pcm, hash(&mut sys))
    };
    assert_eq!(run_field(true), run_field(false));
}

#[test]
fn a5200_batched_video_matches_inspect_and_odd_run_lengths() {
    let exercise = |split: bool, observed: bool| {
        let mut sys = boot(Config::default());
        mode_e(&mut sys, 0x3e); // Display list and single-line player/missile DMA
        tamper(&mut sys, |machine| {
            machine.bus_write(0xd407, 0x20);
            machine.bus_write(0xc000, 55);
            machine.bus_write(0xc004, 59);
            machine.bus_write(0xc012, 0x9a);
            machine.bus_write(0xc01d, 3);
            assert!(machine.dram.fill(0x2300, 0x500, 0xff));
        });
        program_at(
            &mut sys,
            &[
                0xa9, 0x03, 0x8d, 0x0f, 0xe8, // Enable POKEY clocks
                0xa9, 0x02, 0x8d, 0x00, 0xe8, // AUDF1
                0xa9, 0xaf, 0x8d, 0x01, 0xe8, // AUDC1
                0xa2, 0x00, // LDX #0
                0x8a, 0x8d, 0x1b, 0xcf, // TXA / STA PRIOR mirror
                0x8d, 0x1a, 0xc0, // STA COLBK
                0xad, 0x04, 0xcf, 0x85, 0x80, // Read collision mirror / store result
                0x8d, 0x1e, 0xc0, // Clear collision latches
                0x8a, 0x18, 0x69, 0x40, 0xaa, // Advance PRIOR through all modes
                0x4c, 0x11, 0x06, // JMP loop
            ],
        );
        let mut output = AvCapture::default();
        let mut trace = Inspect::trace(BusTrace::default(), TableKind::Exact);
        let target = g(88, 54) + 7;
        if split {
            for edge in (1031..target).step_by(1031) {
                capture(&mut sys, &mut Play, edge, &mut output);
            }
        }
        if observed {
            capture(&mut sys, &mut trace, target, &mut output);
            assert!(trace.obs.events.iter().any(|event| matches!(
                event,
                ProbeEvent::After {
                    addr: 0xcf04,
                    kind: CycleKind::Read,
                    ..
                }
            )));
        } else {
            capture(&mut sys, &mut Play, target, &mut output);
        }
        let mut saved = vec![0; sys.a5200_positional_len()];
        sys.a5200_encode(&mut saved, &mut sys.state_scratch())
            .unwrap();
        (saved, output)
    };

    let (state, whole) = exercise(false, false);
    let (observed_state, observed) = exercise(false, true);
    assert_eq!(observed.calls, whole.calls);
    assert!(whole.pcm.0.iter().any(|(_, frame)| frame[0] != 0));
    let (split_state, split) = exercise(true, false);
    assert_eq!(observed_state, state);
    assert_eq!(split_state, state);
    assert_eq!(observed.pixels, whole.pixels);
    assert_eq!(split.pixels, whole.pixels);
    assert_eq!(observed.pcm, whole.pcm);
    assert_eq!(split.pcm, whole.pcm);
}

#[derive(Debug, PartialEq, Eq)]
enum Callback {
    Raster(u64, u16, u64, u64, usize),
    Pcm(u64, usize),
}

#[derive(Debug, Default, PartialEq, Eq)]
struct AvCapture {
    calls: Vec<Callback>,
    pcm: Pcm,
    pixels: Vec<(u16, u64, u64, PixelCode)>,
}

impl top_bus::av::FrameSink for AvCapture {
    fn span(&mut self, span: top_bus::av::Span, codes: &[PixelCode]) {
        self.raster_span(span.start, span, codes);
    }

    fn raster_span(&mut self, origin: u64, span: top_bus::av::Span, codes: &[PixelCode]) {
        self.calls.push(Callback::Raster(
            origin,
            span.raster,
            span.start,
            span.period,
            codes.len(),
        ));
        let ticks = (span.start..).step_by(usize::try_from(span.period).unwrap());
        self.pixels.extend(
            ticks
                .zip(codes.iter().copied())
                .map(|(at, code)| (span.raster, origin, at, code)),
        );
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        self.calls
            .push(Callback::Pcm(batch.first, batch.frames.len()));
        self.pcm.push(batch);
    }
}

#[test]
fn a5200_dma_slots_match_inspect_across_halt_and_input_edges() {
    let setup = || {
        let mut sys = boot(Config::default());
        wide_scroll(&mut sys);
        tamper(&mut sys, |m| {
            m.bus_write(0xd400, 0x3f); // Also fetch missiles and players.
            m.bus_write(0xc01d, 3);
            m.bus_write(0xe80f, 3);
            m.bus_write(0xe808, 0x68); // Fast 1 and a muted linked 3+4.
            m.bus_write(0xe800, 127);
            m.bus_write(0xe801, 0xaf);
            m.bus_write(0xe809, 0);
        });
        program_at(&mut sys, &[0x8d, 0x0a, 0xd4, 0x4c, 0, 6]); // WSYNC loop
        for (tick, lower_fire) in [(g(8, 15) + 1, true), (e(8, 17), false)] {
            sys.a5200_input(
                Some(Time::md(tick)),
                Input::Controller(Controller {
                    port: 0,
                    axes: [128; 2],
                    keys: 0,
                    lower_fire,
                    upper_fire: false,
                }),
            )
            .unwrap();
        }
        sys
    };
    let (mut play, mut model) = (setup(), setup());
    let mut trace = Inspect::trace(BusTrace::default(), TableKind::Exact);
    let (mut actual, mut expected) = (AvCapture::default(), AvCapture::default());
    // Include a refresh, a special opening, consecutive full slots, and
    // cuts immediately before and after the last real playfield read.
    for edge in [
        g(0, 26),
        g(8, 1),
        g(8, 8),
        g(8, 18),
        g(8, 103),
        e(8, 103) + 1,
        g(8, 105) + 1,
        e(8, 105),
        e(8, 105) + 1,
        g(9, 0),
        g(32, 0),
    ] {
        capture(&mut play, &mut Play, edge, &mut actual);
        capture(&mut model, &mut trace, edge, &mut expected);
        assert_eq!(hash(&mut play), hash(&mut model), "edge {edge}");
        assert_eq!(actual, expected, "edge {edge}");
    }
    assert!(actual.pcm.0.iter().any(|(_, frame)| frame[0] != 0));
}

fn dma_program(instruction: u8, screen: u16) -> System<A5200> {
    let mut sys = boot(Config::default());
    tamper(&mut sys, |m| {
        let [lo, hi] = screen.to_le_bytes();
        for row in 0..32 {
            assert!(m.dram.write(0x0200 + 3 * row, &[instruction, lo, hi]));
        }
        assert!(m.dram.fill(0x2000, 0x800, 0x81));
        assert!(m.dram.fill(0x3000, 0x400, 0x5a));
        m.bus_write(0xd402, 0);
        m.bus_write(0xd403, 2);
        m.bus_write(0xd409, 0x30);
        m.bus_write(0xd407, 0x20);
        m.bus_write(0xd400, 0x3f);
        m.bus_write(0xc01d, 3);
        m.bus_write(0xc016, 0xca);
        m.bus_write(0xc017, 0x0e);
        m.bus_write(0xe80f, 3);
        m.bus_write(0xe808, 0x68); // Fast timer 1, muted linked timers 3+4
        m.bus_write(0xe800, 37);
        m.bus_write(0xe801, 0xaf);
        m.bus_write(0xe80e, 1);
        m.bus_write(0xe809, 0);
    });
    program_at(
        &mut sys,
        &[
            0x78, 0x8d, 0x0a, 0xd4, // SEI / WSYNC
            0xa2, 5, 0xca, 0xd0, 0xfd, // delay into the next line
            0xa9, 5, 0x8d, 4, 0xd4, // HSCROL
            0xa9, 0x3e, 0x8d, 0, 0xd4, // normal width
            0xad, 0x0a, 0xe8, 0x85, 0x80, // RANDOM to RAM
            0xa9, 0x3f, 0x8d, 0, 0xd4, // wide
            0xa9, 1, 0x8d, 4, 0xd4, // HSCROL
            0x4c, 1, 6,
        ],
    );
    sys
}

fn assert_same_cut(play: &mut System<A5200>, model: &mut System<A5200>, edge: u64) {
    let saved = |sys: &System<A5200>| {
        let mut bytes = vec![0; sys.a5200_positional_len()];
        sys.a5200_encode(&mut bytes, &mut sys.state_scratch())
            .unwrap();
        bytes
    };
    assert_eq!(play.cut(), Time::md(edge));
    assert_eq!(model.cut(), play.cut());
    assert_eq!(
        play.machine().pokey.half_clock(),
        edge.div_ceil(COLOUR_TICKS)
    );
    assert_eq!(hash(play), hash(model), "edge {edge}");
    assert_eq!(saved(play), saved(model), "edge {edge}");
}

fn text_raster(instruction: u8, midline: bool) -> System<A5200> {
    let mut sys = dma_program(instruction, 0x2000);
    if !midline {
        program_at(&mut sys, &[0x78, 0x4c, 1, 6]); // SEI / JMP
    }
    tamper(&mut sys, |m| {
        if instruction == 0 {
            m.bus_write(0xd400, 0);
        }
        m.bus_write(0xd404, 1);
        m.bus_write(0xd40e, 0x80);
        // M0PL powers on with all four bits set. Clear it before the first
        // visible line so only collisions from this fixture count.
        m.bus_write(0xc01e, 0); // HITCLR
        // Overlap P0 and M0 after the first odd line supplies their images.
        m.bus_write(0xc000, 88);
        m.bus_write(0xc004, 88);
        m.bus_write(0xc01c, 0x11);
        assert!(m.dram.fill(0x2300, 0x500, 0xff));
    });
    sys
}

#[test]
fn a5200_antic_runs_match_exact_on_blank_wide_and_midline_rasters() {
    for (instruction, midline) in [(0, false), (0x42, false), (0x52, true)] {
        let setup = || text_raster(instruction, midline);
        let (mut play, mut model) = (setup(), setup());
        let mut trace = Inspect::trace(BusTrace::default(), TableKind::Exact);
        let (mut actual, mut expected) = (AvCapture::default(), AvCapture::default());
        // Straddle the last eligible completion and let subsequent rasters
        // share a pass so repeated width and scroll changes can reuse slots.
        for edge in [
            g(8, 10),
            g(9, 44) - 1,
            g(9, 44),
            g(9, 44) + 1,
            e(10, 104),
            g(11, 105),
            g(12, 105) + 1,
            g(13, 106) + 1,
            e(14, 107),
            g(15, 109) + 1,
            g(16, 113) - 1,
            g(17, 113),
            g(18, 113) + 1,
            g(19, 0),
            g(56, 0),
        ] {
            capture(&mut play, &mut Play, edge, &mut actual);
            capture(&mut model, &mut trace, edge, &mut expected);
            assert_same_cut(&mut play, &mut model, edge);
            assert_eq!(
                actual, expected,
                "instruction {instruction:02x}, edge {edge}"
            );
        }
        assert_eq!(model.machine().probe.memory_dma, 0);
        assert_eq!(play.machine().probe.memory_dma != 0, instruction != 0);
        assert_eq!(play.a5200_peek(0xc008) & 1 != 0, instruction != 0);
        assert!(actual.pcm.0.iter().any(|(_, frame)| frame[0] != 0));
        if midline {
            for address in [0xd400, 0xd404] {
                assert!(trace.obs.events.iter().any(|event| matches!(
                    event,
                    ProbeEvent::After { addr, kind: CycleKind::Write, at, .. }
                        if *addr == address && *at >= g(9, 10)
                )));
            }
        }
    }
}

#[test]
fn a5200_scrolled_text_and_muted_timers_match_exact_through_raster_writes() {
    let setup = || {
        let mut sys = text_raster(0x72, true); // LMS with both scroll bits
        tamper(&mut sys, |m| {
            m.bus_write(0xd405, 3);
            m.bus_write(0xc018, 0x46);
            m.bus_write(0xe808, 0x40); // Fast audible 1, three silent slow timers
            m.bus_write(0xe800, 127);
            m.bus_write(0xe80e, 0);
            m.bus_write(0xe809, 0);
        });
        program_at(
            &mut sys,
            &[
                0x78, 0x8d, 0x0a, 0xd4, // SEI / WSYNC
                0xa2, 5, 0xca, 0xd0, 0xfd, // delay into the next line
                0xa9, 5, 0x8d, 4, 0xd4, // HSCROL
                0xa9, 0x31, 0x8d, 0x1b, 0xc0, // fifth player and priority
                0xad, 8, 0xc0, 0x85, 0x81, // read M0PL through the odd clock
                0xa9, 0x40, 0x8d, 0x1b, 0xc0, // enter mode 9
                0xad, 0x0a, 0xe8, 0x85, 0x82, // sample RANDOM
                0xa9, 0, 0x8d, 0x1b, 0xc0, // leave mode 9
                0xa9, 2, 0x8d, 4, 0xd4, // even scroll
                0x4c, 1, 6,
            ],
        );
        sys
    };
    let (mut play, mut model) = (setup(), setup());
    let mut trace = Inspect::trace(BusTrace::default(), TableKind::Exact);
    let (mut actual, mut expected) = (AvCapture::default(), AvCapture::default());
    for edge in [
        g(8, 17) + 1,
        g(9, 44),
        g(9, 44) + 1,
        e(9, 44) + 1,
        g(12, 96) - 1,
        g(13, 0),
        g(48, 0),
    ] {
        capture(&mut play, &mut Play, edge, &mut actual);
        capture(&mut model, &mut trace, edge, &mut expected);
        assert_same_cut(&mut play, &mut model, edge);
        assert_eq!(actual, expected, "edge {edge}");
    }
    assert!(play.machine().probe.memory_dma > 0);
    assert_ne!(play.a5200_peek(0xc008) & 1, 0);
    assert!(actual.pcm.0.iter().any(|(_, frame)| frame[0] != 0));
    for address in [0xc01b, 0xd404] {
        assert!(trace.obs.events.iter().any(|event| matches!(
            event,
            ProbeEvent::After { addr, kind: CycleKind::Write, at, .. }
                if *addr == address && *at >= g(9, 0)
                    && (17 * SLOT_TICKS..105 * SLOT_TICKS).contains(&(*at % LINE_TICKS))
        )));
    }
}

#[test]
fn a5200_scrolled_text_matches_exact_across_delayed_pm_dma_and_dli() {
    let setup = || text_raster(0xd2, true);
    let (mut play, mut model) = (setup(), setup());
    let mut trace = Inspect::trace(BusTrace::default(), TableKind::Exact);
    let (mut actual, mut expected) = (AvCapture::default(), AvCapture::default());
    for edge in [
        g(9, 0),
        g(9, 2) + 1,
        g(9, 44),
        g(9, 45),
        g(15, 7),
        e(15, 8),
        g(15, 10),
        e(15, 24) + 1,
        g(17, 0),
    ] {
        capture(&mut play, &mut Play, edge, &mut actual);
        capture(&mut model, &mut trace, edge, &mut expected);
        assert_same_cut(&mut play, &mut model, edge);
        assert_eq!(actual, expected, "edge {edge}");
        if edge == g(9, 44) {
            assert_eq!(play.a5200_peek(0xc008) & 1, 0);
        } else if edge == g(9, 45) {
            assert_ne!(play.a5200_peek(0xc008) & 1, 0);
        } else if edge == e(15, 8) {
            assert!(play.machine().antic.nmi());
        }
    }
    assert!(play.machine().probe.memory_dma > 0, "scrolled text");
    assert_eq!(model.machine().probe.memory_dma, 0);
    assert!(trace.obs.events.iter().any(|event| matches!(
        event,
        ProbeEvent::After { addr: 0xfffa, at, .. } if *at >= g(15, 8)
    )));
}

#[test]
fn a5200_memory_runs_match_inspect_across_modes_and_midline_writes() {
    for (mode, screen) in (2..=15).map(|mode| (mode, 0x2000)).chain([
        (14, 0xc000),
        (14, 0xd400),
        (14, 0xe800),
        (14, 0xb000),
    ]) {
        let setup = || dma_program(0x50 | mode, screen);
        let (mut play, mut model) = (setup(), setup());
        let mut trace = Inspect::trace(BusTrace::default(), TableKind::Exact);
        let (mut actual, mut expected) = (AvCapture::default(), AvCapture::default());
        for edge in [
            g(8, 10),
            e(8, 25),
            e(8, 25) + 1,
            g(8, 43),
            g(8, 73) + 7,
            g(9, 105),
            e(10, 104) + 1,
            g(26, 0),
        ] {
            capture(&mut play, &mut Play, edge, &mut actual);
            capture(&mut model, &mut trace, edge, &mut expected);
            assert_same_cut(&mut play, &mut model, edge);
            assert_eq!(
                actual, expected,
                "mode {mode}, screen {screen:04x}, edge {edge}"
            );
        }
        assert_eq!(model.machine().probe.memory_dma, 0);
        if screen < 0xc000 {
            assert!(play.machine().probe.memory_dma > 0, "mode {mode}");
        } else {
            assert_eq!(play.machine().probe.memory_dma, 0);
        }
        assert!(play.machine().pokey.irq_asserted());
        assert!(actual.pcm.0.iter().any(|(_, frame)| frame[0] != 0));
    }
}

#[test]
fn a5200_memory_runs_match_timer_irq_dli_and_vbi_entry() {
    let setup = || {
        let mut sys = dma_program(0xce, 0x2000);
        tamper(&mut sys, |m| m.bus_write(0xd40e, 0xc0));
        program_at(&mut sys, &[0x58, 0x4c, 1, 6]); // CLI / JMP
        sys
    };
    let (mut play, mut model) = (setup(), setup());
    let mut trace = Inspect::trace(BusTrace::default(), TableKind::Exact);
    let (mut actual, mut expected) = (AvCapture::default(), AvCapture::default());
    for edge in [
        g(1, 0),
        g(8, 8),
        e(8, 8),
        g(8, 10) + 1,
        g(9, 0),
        g(248, 7),
        e(248, 8),
        g(248, 10),
        g(249, 0),
    ] {
        capture(&mut play, &mut Play, edge, &mut actual);
        capture(&mut model, &mut trace, edge, &mut expected);
        assert_same_cut(&mut play, &mut model, edge);
        assert_eq!(actual, expected, "edge {edge}");
        if edge == e(8, 8) || edge == e(248, 8) {
            assert!(play.machine().antic.nmi());
        }
    }
    for (address, start, end) in [
        (0xfffe, 0, g(8, 0)),
        (0xfffa, g(8, 8), g(10, 0)),
        (0xfffa, g(248, 8), g(249, 0)),
    ] {
        assert!(trace.obs.events.iter().any(|event| matches!(
            event,
            ProbeEvent::After { addr, at, .. } if *addr == address && (start..end).contains(at)
        )));
    }
}

#[test]
fn a5200_memory_runs_preserve_debugger_stop_and_resume() {
    let (mut play, mut model) = (dma_program(0x52, 0x2000), dma_program(0x52, 0x2000));
    let mut inspect = Inspect::trace(BusTrace::default(), TableKind::Exact);
    let (mut actual, mut expected) = (AvCapture::default(), AvCapture::default());
    let start = g(9, 12);
    capture(&mut play, &mut Play, start, &mut actual);
    capture(&mut model, &mut inspect, start, &mut expected);
    inspect.obs.stop = Some((0x80, CycleKind::Write));
    inspect.stopping = true;
    let (mut recovery, mut endpoint) = (model.slot(), model.slot());
    let target = Time::md(g(28, 0));
    let RunOutcome::Stopped { cut, .. } = model.run_a5200_stoppable_with_output(
        &mut inspect,
        target,
        &mut recovery,
        &mut endpoint,
        &mut expected,
    ) else {
        panic!("expected the midline store to stop before phi2");
    };
    capture(&mut play, &mut Play, cut.edge, &mut actual);
    assert_eq!(play.a5200_cpu_access(), Some((0x80, CycleKind::Write)));
    assert_same_cut(&mut play, &mut model, cut.edge);
    assert_eq!(actual, expected);
    inspect.obs.stop = None;
    assert!(matches!(
        model.run_a5200_stoppable_with_output(
            &mut inspect, target, &mut recovery, &mut endpoint, &mut expected,
        ),
        RunOutcome::Reached(reached) if reached == target
    ));
    capture(&mut play, &mut Play, target.edge, &mut actual);
    assert_same_cut(&mut play, &mut model, target.edge);
    assert_eq!(actual, expected);
}

#[test]
fn a5200_granted_slots_and_deferred_audio_match_inspection_at_odd_cuts() {
    let setup = || {
        let mut sys = boot(Config::default());
        wide_scroll(&mut sys);
        let mut code = vec![
            0x78, // SEI
            0xa9, 0x40, 0x8d, 0x08, 0xe8, // Fast timer 1 with muted timers 2–4
            0xa9, 0x7f, 0x8d, 0x00, 0xe8, // AUDF1
            0xa9, 0xaf, 0x8d, 0x01, 0xe8, // AUDC1
            0xa9, 0x03, 0x8d, 0x0f, 0xe8, // SKCTL
            0xa9, 0x01, 0x8d, 0x0e, 0xe8, // IRQEN
            0x8d, 0x09, 0xe8, // STIMER
        ];
        let [lo, hi] = (RAM_CODE + u16::try_from(code.len()).unwrap()).to_le_bytes();
        code.extend_from_slice(&[
            0xa9, 0x0c, 0x8d, 0x1f, 0xc0, // CONSOL with speaker and pots on
            0x8d, 0x0b, 0xe8, // POTGO
            0xa2, 0x00, // LDX #0
            0xad, 0x0a, 0xe8, 0x4d, 0x00, 0xe8, 0x85, 0x80, // RANDOM xor POT0
            0xca, 0xd0, 0xf5, // DEX / BNE back to RANDOM
            0xa9, 0x04, 0x8d, 0x1f, 0xc0, // CONSOL with speaker off
            0x4c, lo, hi,
        ]);
        program_at(&mut sys, &code);
        for (tick, axes, upper_fire) in [
            (g(9, 12) + 13, [32, 224], true),
            (e(18, 19), [200, 64], false),
        ] {
            sys.a5200_input(
                Some(Time::md(tick)),
                Input::Controller(Controller {
                    port: 0,
                    axes,
                    keys: 1 << 13,
                    lower_fire: false,
                    upper_fire,
                }),
            )
            .unwrap();
        }
        sys.a5200_input(Some(Time::md(g(61, 3) + 5)), Input::WarmReset)
            .unwrap();
        sys
    };
    let saved = |sys: &System<A5200>| {
        let mut state = vec![0; sys.a5200_positional_len()];
        sys.a5200_encode(&mut state, &mut sys.state_scratch())
            .unwrap();
        state
    };

    let end = g(64, 19) + 13;
    let (mut long, mut split, mut observed, mut observed_split) =
        (setup(), setup(), setup(), setup());
    let (mut expected, mut short_output, mut observed_output) = (
        AvCapture::default(),
        AvCapture::default(),
        AvCapture::default(),
    );
    capture(&mut long, &mut Play, end, &mut expected);
    let mut trace = Inspect::trace(BusTrace::default(), TableKind::Exact);
    capture(&mut observed, &mut trace, end, &mut observed_output);
    let mut inspected_prefix = AvCapture::default();
    let opening = g(1, 10);
    for edge in [
        opening + 1,
        opening + COLOUR_TICKS,
        opening + COLOUR_TICKS + 1,
    ] {
        capture(&mut split, &mut Play, edge, &mut short_output);
        capture(&mut observed_split, &mut trace, edge, &mut inspected_prefix);
        assert_eq!(saved(&split), saved(&observed_split), "edge {edge}");
    }
    let mut cut = opening + COLOUR_TICKS + 1;
    for step in [831, 1021, 1973].into_iter().cycle() {
        cut = (cut + step).min(end);
        capture(&mut split, &mut Play, cut, &mut short_output);
        capture(&mut observed_split, &mut trace, cut, &mut inspected_prefix);
        assert_eq!(saved(&split), saved(&observed_split), "edge {cut}");
        if cut == end {
            break;
        }
    }

    assert!(expected.pcm.0.iter().any(|(_, frame)| frame[0] != 0));
    assert!(!expected.pixels.is_empty());
    // Each cut flushes the sink. Compare all samples and pixels across
    // different cuts, and the exact callback sequence for matching cuts.
    for split_output in [&short_output, &inspected_prefix] {
        assert_eq!(split_output.pcm, expected.pcm);
        assert_eq!(split_output.pixels, expected.pixels);
    }
    assert_eq!(observed_output, expected);
    assert_eq!(inspected_prefix.calls, short_output.calls);
    let expected_state = saved(&long);
    assert_eq!(saved(&split), expected_state);
    assert_eq!(saved(&observed), expected_state);
}
