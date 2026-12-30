// SPDX-License-Identifier: MPL-2.0
use std::{num::NonZeroU64, path::PathBuf};

use top_core::av::{AudioSink, FrameSink, PcmBatch, PixelCode, Span};
use top_core::{
    Board, Event, Flow, Inspect, MdOptions, Observer, Play, ProbeEvent, RunOutcome, Silent, System,
    TableKind, Time,
};

#[allow(dead_code)]
mod support;
use support::{emit, header, machine, sound_boot, write};

#[path = "support/m68k_clock.rs"]
mod m68k_clock;
#[path = "support/svp.rs"]
mod svp;

#[derive(Default, Debug, PartialEq, Eq)]
struct Video(Vec<(u16, u64, u64, u32)>);

impl FrameSink for Video {
    fn span(&mut self, span: Span, codes: &[PixelCode]) {
        self.0.extend(codes.iter().enumerate().map(|(i, code)| {
            (
                span.raster,
                span.start + i as u64 * span.period,
                span.period,
                code.0,
            )
        }));
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Pcm(Vec<(u64, [i16; 2])>);

impl AudioSink for Pcm {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.0.extend(
            batch
                .frames
                .iter()
                .enumerate()
                .map(|(i, &frame)| (batch.first + i as u64, frame)),
        );
    }
}

#[derive(Default, Clone)]
struct SourceReads {
    beats: Vec<(u64, u64, u32, u32)>,
    cuts: Vec<u64>,
    flags: Vec<(u64, bool, bool)>,
}

impl top_core::Rewind for SourceReads {
    type Mark = Self;

    fn mark(&mut self) -> Self {
        self.clone()
    }
    fn rewind(&mut self, to: &Self) {
        self.clone_from(to);
    }
}

impl Observer for SourceReads {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        if master == 2
            && let Event::Cycle {
                request,
                grant,
                effect,
                end,
                addr,
                data,
                ..
            } = *event
        {
            self.beats.push((grant, effect, addr, data));
            for edge in [request, grant, effect, end] {
                self.cuts.extend([edge, edge + 1]);
            }
        }
        if let Event::VideoObservation {
            at,
            dma_source_hazard,
            copy_cd4_clear,
            ..
        } = *event
            && (dma_source_hazard || copy_cd4_clear)
        {
            self.flags.push((at, dma_source_hazard, copy_cd4_clear));
        }
    }

    fn apply(&mut self, _: u16, _: &top_core::Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

#[cfg(feature = "opn2-coverage")]
fn check_opn2_paths(md: &System<top_core::Md>, name: &str) {
    let hits = md.opn2_path_counts();
    assert!(hits.iter().all(|&count| count > 0), "{name}: {hits:?}");
}

fn machine_hash(md: &mut System<top_core::Md>) -> u64 {
    let (mut scratch, mut cache) = md.hash_tools();
    md.state_hash(&mut scratch, &mut cache).unwrap()
}

/// reference 174 O11. Until the first command or data-port access the VDP holds a
/// read code with no word buffered and no fetch armed, so Play may defer
/// its dots. A 68000 read of the data port then waits open from its grant,
/// and Play can reach that grant ahead of the deferred dots. Those dots
/// armed the fetch and readied the wait before the grant, which Exact
/// never does, and the two modes ended in different states.
#[test]
fn a_data_port_read_of_a_quiet_vdp_waits_from_its_grant() {
    let mut rom = header();
    // MOVE.W #$200,D1 / DBRA D1,* / MOVE.W $C00000,D0 / ADDQ.W #1,$FF0000 / BRA
    emit(
        &mut rom,
        &[
            0x323c, 0x0200, 0x51c9, 0xfffe, 0x3039, 0x00c0, 0x0000, 0x5279, 0x00ff, 0x0000, 0x60f2,
        ],
    );
    for tick in (60_000..140_000).step_by(6_661) {
        let cut = Time::md(tick);
        let mut play = machine(Board::EARLY_NTSC, &rom, 1);
        let mut exact = machine(Board::EARLY_NTSC, &rom, 2);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(
                &mut Inspect::trace(Silent, TableKind::Exact),
                cut,
                &mut exact.slot()
            ),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            machine_hash(&mut play),
            machine_hash(&mut exact),
            "cut {tick}"
        );
    }
}

#[test]
fn justifier_latches_target_dot_in_unobserved_play_and_exact() {
    use top_io::{Accessory, Attachment, Event as Input, GunInput, PortId};
    let mut rom = header();
    write(&mut rom, 0xc0_0004, 0x8144, true); // Display on, mode 5
    write(&mut rom, 0xc0_0004, 0x8002, true); // Latch HV on /HL
    write(&mut rom, 0xa1_000b, 0xb0, false);
    write(&mut rom, 0xa1_0005, 0x10, false);
    write(&mut rom, 0xa1_0005, 0, false); // Arm the primary gun
    // Repeatedly copy the HV latch to work RAM.
    emit(&mut rom, &[0x33f9, 0x00c0, 0x0008, 0x00ff, 0, 0x60f4]);
    let mut exact = machine(Board::EARLY_NTSC, &rom, 1);
    let mut play = machine(Board::EARLY_NTSC, &rom, 2);
    for md in [&mut exact, &mut play] {
        md.submit_input(
            Time::md(1),
            PortId::Two,
            Input::Attach(Attachment::single(Accessory::Justifier, 0)),
        )
        .unwrap();
        md.submit_input(
            Time::md(2),
            PortId::Two,
            Input::Gun {
                secondary: false,
                input: GunInput {
                    x: 126,
                    y: 10,
                    offscreen: false,
                    buttons: 0,
                },
            },
        )
        .unwrap();
    }
    for tick in [10_000, 104_000, 107_000, 110_000, 120_000] {
        let cut = Time::md(tick);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(
                &mut Inspect::trace(Silent, TableKind::Exact),
                cut,
                &mut exact.slot()
            ),
            RunOutcome::Reached(cut)
        );
        assert_eq!(machine_hash(&mut play), machine_hash(&mut exact));
    }
    // H32 picture begins at H=$1A; the latched H byte is the half-dot count.
    assert_eq!(&play.work_ram()[..2], &[10, 0x4c]);
}

/// `crates/top-io/src/lib.rs` "Light guns" and crates/top-vdp/src/lib.rs "HV counter latch": blue selection,
/// acquisition and /HL must reach the ordinary VDP IRQ and HV paths. The
/// optical instant remains the configurable single-source U-0014 model.
#[test]
fn justifier_irq_reads_aim_with_latch_enabled_and_live_hv_without_it() {
    use top_core::{Accessory, Attachment, GunInput, InputEvent, PortId};
    for latch in [false, true] {
        let mut rom = header();
        rom[26 * 4..27 * 4].copy_from_slice(&0x200_u32.to_be_bytes());
        write(&mut rom, 0xc0_0004, 0x8144, true);
        write(&mut rom, 0xc0_0004, 0x8c81, true); // H40
        write(
            &mut rom,
            0xc0_0004,
            if latch { 0x8006 } else { 0x8004 },
            true,
        );
        write(&mut rom, 0xc0_0004, 0x8b08, true); // External IRQ
        write(&mut rom, 0xa1_000b, 0xb0, false); // TH input, /HL enabled
        write(&mut rom, 0xa1_0005, 0x10, false);
        write(&mut rom, 0xa1_0005, 0x00, false); // Blue, acquisition armed
        emit(&mut rom, &[0x4e72, 0x2000, 0x60fa]); // STOP, then wait again
        rom.resize(0x200, 0);
        emit(
            &mut rom,
            &[
                0x33f9, 0x00c0, 0x0008, 0x00ff, 0, // HV twice
                0x33f9, 0x00c0, 0x0008, 0x00ff, 2, 0x13f9, 0x00a1, 0x0005, 0x00ff,
                4, // Button pins
                0x4e73,
            ],
        );
        let mut md = machine(Board::EARLY_NTSC, &rom, 1);
        md.submit_input(
            Time::md(1),
            PortId::Two,
            InputEvent::Attach(Attachment::single(Accessory::Justifier, 0)),
        )
        .unwrap();
        md.submit_input(
            Time::md(2),
            PortId::Two,
            InputEvent::Gun {
                secondary: false,
                input: GunInput {
                    x: 128,
                    y: 112,
                    offscreen: false,
                    buttons: 1,
                },
            },
        )
        .unwrap();
        let cut = Time::md(1_200_000);
        assert_eq!(
            md.run_until(&mut Play, cut, &mut md.slot()),
            RunOutcome::Reached(cut)
        );
        let ram = md.work_ram();
        let first = u16::from_be_bytes([ram[0], ram[1]]);
        let second = u16::from_be_bytes([ram[2], ram[3]]);
        if latch {
            assert_eq!(first, 0x704d); // V=112, H=(128+$1A)/2
            assert_eq!(second, first);
        } else {
            assert_eq!(first >> 8, 112);
            assert!(first & 0xff > 0x4d, "live HV {first:04x}");
            assert_ne!(second, first);
        }
        assert_eq!(ram[4] & 3, 2); // Trigger low, Start high
    }
}

/// `crates/top-io/src/lib.rs` "Pointer and beam contract" with two receptive guns on one H40
/// line. crates/top-vdp/src/lib.rs "Pixel coordinates": display X = internal H - $01A in H40
/// as in H32, and the external H byte is internal H >> 1. An odd and an
/// even X expose a hit one dot late or early.
#[test]
fn two_guns_on_one_h40_line_latch_in_raster_order() {
    use top_io::{Accessory, Attachment, Event as Input, GunInput, PortId};
    let mut rom = header();
    write(&mut rom, 0xc0_0004, 0x8144, true); // Display on, mode 5
    write(&mut rom, 0xc0_0004, 0x8c81, true); // H40
    write(&mut rom, 0xc0_0004, 0x8002, true); // Latch HV on /HL
    for (control, data) in [(0xa1_0009, 0xa1_0003), (0xa1_000b, 0xa1_0005)] {
        write(&mut rom, control, 0xb0, false);
        write(&mut rom, data, 0x10, false);
        write(&mut rom, data, 0, false); // Arm the primary gun
    }
    // Repeatedly copy the HV latch to work RAM.
    emit(&mut rom, &[0x33f9, 0x00c0, 0x0008, 0x00ff, 0, 0x60f4]);
    let mut exact = machine(Board::EARLY_NTSC, &rom, 1);
    let mut play = machine(Board::EARLY_NTSC, &rom, 2);
    for md in [&mut exact, &mut play] {
        for (port, x) in [(PortId::One, 101), (PortId::Two, 300)] {
            md.submit_input(
                Time::md(1),
                port,
                Input::Attach(Attachment::single(Accessory::Justifier, 0)),
            )
            .unwrap();
            let input = GunInput {
                x,
                y: 20,
                offscreen: false,
                buttons: 0,
            };
            md.submit_input(
                Time::md(2),
                port,
                Input::Gun {
                    secondary: false,
                    input,
                },
            )
            .unwrap();
        }
    }
    let mut seen = Vec::new();
    for tick in (4_000..=260_000).step_by(4_000) {
        let cut = Time::md(tick);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(
                &mut Inspect::trace(Silent, TableKind::Exact),
                cut,
                &mut exact.slot()
            ),
            RunOutcome::Reached(cut)
        );
        assert_eq!(machine_hash(&mut play), machine_hash(&mut exact), "{tick}");
        let hv = [play.work_ram()[0], play.work_ram()[1]];
        if seen.last() != Some(&hv) {
            seen.push(hv);
        }
    }
    // (X + $1A) >> 1, the external H byte.
    let latch = |x: u16| [20, u8::try_from(u16::midpoint(x, 0x1a)).unwrap()];
    assert!(seen.ends_with(&[latch(101), latch(300)]), "{seen:x?}");
}

#[test]
fn audit_runs_through_an_acknowledged_vdp_interrupt() {
    let mut rom = header();
    rom[0x78..0x7c].copy_from_slice(&0x0000_010e_u32.to_be_bytes()); // Level 6 autovector.
    write(&mut rom, 0x00c0_0004, 0x8164, true); // VDP register 1: display, VINT enable, mode 5.
    emit(&mut rom, &[0x46fc, 0x2000, 0x60fe, 0x4e73]); // MOVE #$2000,SR / BRA.S * / RTE
    let frame = Time::md(3 * 3420 * 262);
    for table in [TableKind::Fast, TableKind::Exact, TableKind::Audit] {
        let mut md = machine(Board::EARLY_NTSC, &rom, 1);
        assert_eq!(
            md.run_until(&mut Inspect::trace(Silent, table), frame, &mut md.slot()),
            RunOutcome::Reached(frame),
            "{table:?}"
        );
    }
}

#[test]
fn dma_hazard_and_cd4_observations_match_at_the_control_effect() {
    let mut rom = header();
    for word in [
        0x8114, 0x9700, 0x4000, 0, // VRAM command after source-high write
        0x9304, 0x9400, 0x9500, 0x9600, 0x4000, 0x0080, // four bus words
        0x97c0, 0x4000, 0x0080, // copy with CD4 clear
    ] {
        write(&mut rom, 0xc0_0004, word, true);
    }
    emit(&mut rom, &[0x60fe]);
    let end = Time::md(100_000);
    let mut traced = machine(Board::EARLY_NTSC, &rom, 1);
    let mut trace = Inspect::trace(SourceReads::default(), TableKind::Exact);
    assert_eq!(
        traced.run_until(&mut trace, end, &mut traced.slot()),
        RunOutcome::Reached(end)
    );
    assert_eq!(trace.obs.beats.len(), 4);
    let flags = trace.obs.flags;
    assert_eq!(
        flags
            .iter()
            .map(|&(_, hazard, cd4)| (hazard, cd4))
            .collect::<Vec<_>>(),
        [(true, false), (false, true)]
    );
    // Strict hardware lint must also reach the following DMA. Cut before the
    // separate CD4-clear command, which has its own strict-mode policy.
    let mut strict = System::load_image(
        Board::EARLY_NTSC,
        &rom,
        top_core::cartridge::Format::Raw,
        Box::new([]),
        &[],
        MdOptions {
            strict_video: true,
            ..MdOptions::default()
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    let mut lint = Inspect::trace(SourceReads::default(), TableKind::Exact);
    let cut = Time::md(flags[1].0);
    assert_eq!(
        strict.run_until(&mut lint, cut, &mut strict.slot()),
        RunOutcome::Reached(cut)
    );
    assert_eq!(lint.obs.flags, flags[..1]);
    assert_eq!(lint.obs.beats, trace.obs.beats);
    assert_eq!(
        strict.video_observations().dma_source_hazard,
        Some(flags[0].0)
    );

    let mut cuts = trace.obs.cuts;
    for (at, _, _) in flags {
        cuts.extend([at, at + 1]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut exact = machine(Board::EARLY_NTSC, &rom, 2);
    let mut play = machine(Board::EARLY_NTSC, &rom, 3);
    for edge in cuts {
        let cut = Time::md(edge);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play.slot()),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(
                &mut Inspect::trace(Silent, TableKind::Exact),
                cut,
                &mut exact.slot()
            ),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            machine_hash(&mut play),
            machine_hash(&mut exact),
            "effect at {cut:?}"
        );
    }
}

#[test]
#[ignore = "assemble the hand-written cartridge from testroms/full-machine.s"]
#[allow(clippy::too_many_lines)] // One trace supplies the DMA cuts and the AV reference.
fn assembled_machine_av_dma_and_cuts() {
    let path =
        PathBuf::from(std::env::var_os("TOP_MD_TESTROM_DIR").expect("set TOP_MD_TESTROM_DIR"));
    let rom = std::fs::read(path.join("full-machine.bin")).unwrap();
    let end = Time::md(8_100_000);
    let mut reference = machine(Board::EARLY_NTSC, &rom, 1);
    let mut trace = Inspect::trace(SourceReads::default(), TableKind::Fast);
    let (mut video, mut audio) = (Video::default(), Pcm::default());
    assert_eq!(
        reference.run_with_sinks(
            &mut trace,
            end,
            &mut reference.slot(),
            &mut video,
            &mut audio
        ),
        RunOutcome::Reached(end)
    );
    assert_eq!(
        &reference.work_ram()[..6],
        &[0x11, 0, 0x12, 0x34, 0x56, 0x78]
    );
    assert_eq!(
        reference.sound_ram()[0x1000],
        0xa5,
        "VDP VINT woke the Z80 interrupt path"
    );
    assert_eq!(trace.obs.beats.len(), 32);
    for (i, &(grant, effect, addr, data)) in trace.obs.beats.iter().enumerate() {
        assert!(grant < effect);
        assert_eq!(addr, 0x800 + u32::try_from(i).unwrap() * 2);
        assert_eq!(
            data,
            if i >= 16 {
                0x3333
            } else if i % 2 == 0 {
                0x1100
            } else {
                0x2210
            }
        );
    }
    for code in [0x000e, 0x00e0, 0x0e00] {
        assert!(
            video.0.iter().any(|dot| dot.3 == code),
            "missing DAC color {code:#x}"
        );
    }
    let played = &audio.0[400..];
    assert!(
        played.iter().any(|(_, [l, r])| l != r),
        "FM is panned to one side"
    );
    assert!(
        played.iter().any(|(_, [_, r])| *r != played[0].1[1]),
        "PSG changes the other channel"
    );

    let mut exact = machine(Board::EARLY_NTSC, &rom, 2);
    let (mut exact_video, mut exact_audio) = (Video::default(), Pcm::default());
    assert_eq!(
        exact.run_with_sinks(
            &mut Inspect::trace(Silent, TableKind::Exact),
            end,
            &mut exact.slot(),
            &mut exact_video,
            &mut exact_audio
        ),
        RunOutcome::Reached(end),
    );
    assert!(
        video == exact_video && audio == exact_audio,
        "exact and fast AV differ"
    );

    let mut split = machine(Board::EARLY_NTSC, &rom, 3);
    let (mut split_video, mut split_audio) = (Video::default(), Pcm::default());
    let mut cuts = trace.obs.cuts;
    let mut rng = 0x32c5_a549_u32;
    for _ in 0..24 {
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        cuts.push(u64::from(rng) % end.edge);
    }
    cuts.sort_unstable();
    cuts.dedup();

    let mut cut_reference = machine(Board::EARLY_NTSC, &rom, 4);
    #[cfg(feature = "span-coverage")]
    let _ = top_vdp::span_coverage::take();
    let mut slot = split.slot();
    for cut in cuts.iter().copied().map(Time::md) {
        assert_eq!(
            split.run_with_sinks(
                &mut Play,
                cut,
                &mut split.slot(),
                &mut split_video,
                &mut split_audio
            ),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            cut_reference.run_until(
                &mut Inspect::trace(Silent, TableKind::Exact),
                cut,
                &mut cut_reference.slot()
            ),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            machine_hash(&mut split),
            machine_hash(&mut cut_reference),
            "DMA cut {cut:?}"
        );
        split.save(&mut slot).unwrap();
        split.run_until(&mut Play, Time::md(cut.edge + 512), &mut split.slot());
        split.load(&mut slot).unwrap();
    }
    assert_eq!(
        split.run_with_sinks(
            &mut Play,
            end,
            &mut split.slot(),
            &mut split_video,
            &mut split_audio
        ),
        RunOutcome::Reached(end)
    );
    assert!(
        video == split_video && audio == split_audio,
        "restore or split changed AV"
    );
    #[cfg(feature = "span-coverage")]
    {
        let hits = top_vdp::span_coverage::take();
        assert!(
            hits.with_output > 0 && hits.without_output > 0 && hits.queued > 0,
            "split Play: {hits:?}"
        );
    }
    let (mut scratch, mut cache) = split.hash_tools();
    let split_hash = split.state_hash(&mut scratch, &mut cache).unwrap();
    let (mut scratch, mut cache) = reference.hash_tools();
    let reference_hash = reference.state_hash(&mut scratch, &mut cache).unwrap();
    assert_eq!(split_hash, reference_hash);
}

#[derive(Default, Clone)]
struct Hypotheses(Vec<(u64, u16)>);

impl top_core::Rewind for Hypotheses {
    type Mark = Self;

    fn mark(&mut self) -> Self {
        self.clone()
    }
    fn rewind(&mut self, to: &Self) {
        self.clone_from(to);
    }
}

impl Observer for Hypotheses {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, event: &Event) {
        if let Event::VideoObservation { at, hacks, .. } = *event
            && hacks != 0
        {
            self.0.push((at, hacks));
        }
    }

    fn apply(&mut self, _: u16, _: &top_core::Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

/// HACKS.md rule 2: the default machine reports the first firing of each
/// registered hypothesis to the observer, once, and retains it at cuts.
#[test]
fn default_video_reports_each_hypothesis_once() {
    let mut rom = header();
    for word in [0x8144, 0x4001, 0x0000] {
        write(&mut rom, 0xc0_0004, word, true); // VRAM write to the odd SAT byte: reports nothing
    }
    write(&mut rom, 0xc0_0000, 0xface, true);
    write(&mut rom, 0xc0_001c, 0x0040, true); // debug layer forcing
    emit(&mut rom, &[0x60fe]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let mut seen = Inspect::trace(Hypotheses::default(), TableKind::Exact);
    let end = Time::md(3 * 3420 * 262);
    assert_eq!(
        md.run_until(&mut seen, end, &mut md.slot()),
        RunOutcome::Reached(end)
    );
    let bits = |ids: &[top_vdp::HackId]| {
        ids.iter()
            .fold(top_vdp::VideoHacks::STRICT, |h, &id| h.with(id, true))
            .legacy_bits()
    };
    let all = bits(&[
        top_vdp::HackId::DebugForcing,
        top_vdp::HackId::DisplayTransition,
    ]);
    let reports = &seen.obs.0;
    assert_eq!(
        reports.iter().fold(0, |acc, r| acc | r.1),
        all,
        "{reports:x?}"
    );
    assert_eq!(reports.iter().map(|r| r.1.count_ones()).sum::<u32>(), 2);
    assert!(reports.windows(2).all(|w| w[0].0 < w[1].0));
    assert_eq!(md.video_observations().hacks, all);
}

#[test]
fn strict_video_stops_before_the_disabled_hypothesis() {
    let mut rom = header();
    write(&mut rom, 0xc0_0004, 0x8104, true);
    write(&mut rom, 0xc0_001c, 0x01c0, true); // Registered debug forcing hypothesis.
    emit(&mut rom, &[0x60fe]);
    let mut md = System::load_image(
        Board::EARLY_NTSC,
        &rom,
        top_core::cartridge::Format::Raw,
        Box::new([]),
        &[],
        MdOptions {
            strict_video: true,
            ..MdOptions::default()
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    let end = Time::md(10_000);
    let mut video = Video::default();
    let RunOutcome::DeviceStopped {
        cut, ref errors, ..
    } = md.run_with_sinks(&mut Play, end, &mut md.slot(), &mut video, &mut ())
    else {
        panic!("strict mode did not stop on debug forcing");
    };
    assert!(
        matches!(errors[0].1, top_vdp::RenderError::DisabledHacks(hacks)
        if hacks.used(top_vdp::HackId::DebugForcing))
    );
    assert!(cut.edge > 0 && cut.edge < end.edge);
    assert!(video.0.iter().all(|dot| dot.1 < cut.edge));
    let (mut scratch, mut cache) = md.hash_tools();
    let hash = md.state_hash(&mut scratch, &mut cache).unwrap();
    for _ in 0..2 {
        let (mut video, mut audio) = (Video::default(), Pcm::default());
        assert_eq!(
            md.run_with_sinks(&mut Play, end, &mut md.slot(), &mut video, &mut audio),
            RunOutcome::DeviceStopped {
                cut,
                errors: errors.clone(),
                stops: vec![]
            }
        );
        assert!(video.0.is_empty() && audio.0.is_empty());
        assert_eq!(md.state_hash(&mut scratch, &mut cache).unwrap(), hash);
    }
}

#[test]
fn ea_and_disk_events_are_recorded_in_queue_order_after_restore() {
    use top_io::{Event as Input, InputRecord, PortId, Socket};

    #[derive(Default, Clone)]
    struct Inputs(Vec<Event>);
    impl top_core::Rewind for Inputs {
        type Mark = Self;

        fn mark(&mut self) -> Self {
            self.clone()
        }
        fn rewind(&mut self, to: &Self) {
            self.clone_from(to);
        }
    }

    impl Observer for Inputs {
        type Reason = ();
        const ENABLED: bool = true;
        fn event(&mut self, _: u8, event: &Event) {
            if matches!(event, Event::HostInput { .. }) {
                self.0.push(*event);
            }
        }
        fn apply(&mut self, _: u16, _: &top_core::Apply) {}
        fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
            Flow::Continue
        }
    }

    let mut rom = header();
    emit(&mut rom, &[0x60fe]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let at = Time::md(100);
    let pad = Input::EaPad {
        socket: 0,
        pressed: top_io::buttons::A,
    };
    let events = [
        pad, // Refused while disconnected.
        Input::EaAttach {
            sockets: Some([Socket::Pad3; 4]),
            held: [0; 4],
        },
        pad,
        Input::DiskDetect(true),
        Input::EaAttach {
            sockets: None,
            held: [0; 4],
        },
    ];
    for event in events {
        md.submit_input(at, PortId::One, event).unwrap();
    }
    let mut slot = md.slot();
    md.save(&mut slot).unwrap();
    let expected: Vec<_> = (1_u8..)
        .zip(&events[1..])
        .map(|(order, &event)| Event::HostInput {
            at: at.edge,
            port: PortId::One as u8,
            order,
            payload: InputRecord::new(event).bytes(),
        })
        .collect();
    for _ in 0..2 {
        let mut trace = Inspect::trace(Inputs::default(), TableKind::Exact);
        let end = Time::md(101);
        assert_eq!(
            md.run_until(&mut trace, end, &mut md.slot()),
            RunOutcome::Reached(end)
        );
        assert_eq!(trace.obs.0, expected);
        md.load(&mut slot).unwrap();
    }
}

#[test]
fn io_pad_event_is_sampled_and_replayed_from_the_queue() {
    let mut rom = header();
    // Configure TH as an output low, then read the A and Start button pair.
    write(&mut rom, 0xa1_0009, 0x40, false);
    write(&mut rom, 0xa1_0003, 0, false);
    emit(&mut rom, &[0x4e71; 8]);
    // MOVE.B $A10003,$FF0000 then STOP.
    emit(&mut rom, &[0x13f9, 0x00a1, 3, 0x00ff, 0, 0x4e72, 0x2700]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    md.submit_input(
        Time::md(100),
        top_core::PortId::One,
        top_core::InputEvent::Pad(top_core::buttons::A),
    )
    .unwrap();
    let mut slot = md.slot();
    md.save(&mut slot).unwrap();
    assert_eq!(
        md.run_until(&mut Play, Time::md(10_000), &mut md.slot()),
        RunOutcome::Reached(Time::md(10_000))
    );
    let port = md.work_ram()[0];
    assert_eq!(port & 0x30, 0x20);
    md.load(&mut slot).unwrap();
    md.run_until(&mut Play, Time::md(10_000), &mut md.slot());
    assert_eq!(md.work_ram()[0], port);
}

#[test]
fn flatmap64_boot_reads_upper_rom_and_keeps_selection_out_of_savestates() {
    use top_core::cartridge::{Board as CartBoard, Format, HeaderRule, Mapper, Provenance};

    let mut rom = header();
    rom[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
    rom.resize(0x200, 0);
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    rom[0x1a4..0x1a8].copy_from_slice(&0x7f_ffff_u32.to_be_bytes());
    emit(&mut rom, &[0x33f9, 0x0040, 0, 0x00ff, 0, 0x4e72, 0x2700]);
    rom.resize(0x40_0000, 0);
    emit(&mut rom, &[0xbeef]);
    let open = |cartridge_board| {
        System::load_image(
            Board::EARLY_NTSC,
            &rom,
            Format::Raw,
            Box::new([]),
            &[],
            MdOptions {
                cartridge_board,
                ..MdOptions::default()
            },
            NonZeroU64::MIN,
        )
    };
    let mut inferred = open(None).unwrap();
    let chosen = inferred.cartridge_board().unwrap();
    assert_eq!(chosen.mapper, Mapper::Flatmap64);
    assert_eq!(
        chosen.provenance,
        Provenance::HeaderDefault(HeaderRule::Flatmap64)
    );
    let mut explicit = open(Some(chosen)).unwrap();
    assert_eq!(
        explicit.cartridge_board().unwrap().provenance,
        Provenance::Explicit
    );
    inferred.run_until(&mut Play, Time::md(10_000), &mut inferred.slot());
    assert_eq!(&inferred.work_ram()[..2], &[0xbe, 0xef]);
    let mut slot = inferred.slot();
    inferred.save(&mut slot).unwrap();
    inferred.load(&mut slot).unwrap();
    let mut tools = inferred.file_tools(0).unwrap();
    let mut bytes = vec![0; tools.size_bound()];
    let used = inferred.save_file(&mut bytes, &mut tools).unwrap();
    let report = explicit.load_file(&bytes[..used], &mut tools).unwrap();
    assert_eq!(report.compatibility, top_core::Compatibility::Exact);
    assert_eq!(machine_hash(&mut inferred), machine_hash(&mut explicit));
    assert!(matches!(
        open(Some(CartBoard::linear(chosen.ticks_per_ms))),
        Err(top_core::MdLoadError::Cartridge(
            top_core::cartridge::CartError::ImageTooLarge { .. }
        ))
    ));
}

#[test]
fn svp_media_routes_host_dram_and_is_part_of_snapshot_identity() {
    use top_core::cartridge::{Board as CartBoard, Format, Mapper};

    let mut rom = header();
    write(&mut rom, 0x30_0000, 0xbeef, true);
    emit(&mut rom, &[0x33f9, 0x0030, 0, 0x00ff, 0, 0x4e72, 0x2700]);
    let board = CartBoard {
        mapper: Mapper::Svp,
        ..CartBoard::linear(161_079)
    };
    let options = MdOptions {
        cartridge_board: Some(board),
        ..MdOptions::default()
    };
    let open = |irom: &[u8], instance| {
        System::load_image(
            Board::EARLY_NTSC,
            &rom,
            Format::Raw,
            Box::new([]),
            irom,
            options,
            instance,
        )
    };
    assert!(
        open(&[], NonZeroU64::MIN)
            .unwrap()
            .using_svp_cartridge_boot()
    );
    assert!(matches!(
        open(&[0], NonZeroU64::MIN),
        Err(top_core::MdLoadError::SvpIrom)
    ));
    // Synthetic IROM with a zero entry vector. No system firmware is embedded.
    let mut irom = [0; 2048];
    let mut md = open(&irom, NonZeroU64::MIN).unwrap();
    md.run_until(&mut Play, Time::md(10_000), &mut md.slot());
    assert_eq!(&md.work_ram()[..2], &[0xbe, 0xef]);
    let mut slot = md.slot();
    md.save(&mut slot).unwrap();
    md.load(&mut slot).unwrap();
    let mut tools = md.file_tools(0).unwrap();
    let mut bytes = vec![0; tools.size_bound()];
    let used = md.save_file(&mut bytes, &mut tools).unwrap();
    bytes.truncate(used);
    let mut fresh = open(&irom, NonZeroU64::new(3).unwrap()).unwrap();
    let report = fresh.load_file(&bytes, &mut tools).unwrap();
    assert_eq!(report.compatibility, top_core::Compatibility::Exact);
    assert_eq!(machine_hash(&mut md), machine_hash(&mut fresh));
    for system in [&mut fresh, &mut md] {
        assert_eq!(
            system.run_until(&mut Play, Time::md(12_000), &mut system.slot()),
            RunOutcome::Reached(Time::md(12_000))
        );
    }
    assert_eq!(machine_hash(&mut md), machine_hash(&mut fresh));
    irom[0] = 1;
    let mut different = open(&irom, NonZeroU64::new(2).unwrap()).unwrap();
    assert_eq!(
        different.load_file(&bytes, &mut tools),
        Err(top_core::FileError::Manifest(1))
    );
    assert_eq!(
        different.load(&mut slot),
        Err(top_core::StateError::Identity)
    );
}

/// A state records which program started the SSP1601: the internal ROM or the
/// cartridge boot used in its absence. Neither machine takes the other's.
#[test]
fn svp_states_do_not_cross_between_internal_rom_and_cartridge_boot() {
    use top_core::cartridge::{Board as CartBoard, Format, Mapper};

    let mut rom = header();
    emit(&mut rom, &[0x4e72, 0x2700]);
    // The cartridge boot enters at word $0400, a branch to itself.
    rom.resize(0x1000, 0);
    rom[0x1c8..0x1d0].copy_from_slice(&[b'S', b'V', 0, 1, 0, 0, 0x04, 0]);
    rom[0x800..0x804].copy_from_slice(&[0x4c, 0, 0x04, 0]);
    let open = |irom: &[u8], instance| {
        System::load_image(
            Board::EARLY_NTSC,
            &rom,
            Format::Raw,
            Box::new([]),
            irom,
            MdOptions {
                cartridge_board: Some(CartBoard {
                    mapper: Mapper::Svp,
                    ..CartBoard::linear(161_079)
                }),
                ..MdOptions::default()
            },
            NonZeroU64::new(instance).unwrap(),
        )
        .unwrap()
    };
    // Synthetic internal ROM: only the reset vector, to the same loop.
    let mut irom = [0; 2048];
    irom[0x7f8..0x7fa].copy_from_slice(&[0x04, 0]);
    let irom = &irom[..];
    for (with, without) in [(irom, &[][..]), (&[][..], irom)] {
        let mut writer = open(with, 1);
        let mut reader = open(without, 2);
        assert_ne!(
            writer.using_svp_cartridge_boot(),
            reader.using_svp_cartridge_boot()
        );
        assert_eq!(
            writer.run_until(&mut Play, Time::md(10_000), &mut writer.slot()),
            RunOutcome::Reached(Time::md(10_000))
        );
        let before = machine_hash(&mut reader);

        let mut tools = writer.file_tools(0).unwrap();
        let mut file = vec![0; tools.size_bound()];
        let used = writer.save_file(&mut file, &mut tools).unwrap();
        let mut tools = reader.file_tools(0).unwrap();
        assert_eq!(
            reader.load_file(&file[..used], &mut tools),
            Err(top_core::FileError::Identity("manifest length"))
        );
        assert_eq!(machine_hash(&mut reader), before);

        let mut scratch = writer.state_scratch();
        let mut positional = vec![0; writer.positional_len()];
        writer.encode(&mut positional, &mut scratch).unwrap();
        assert_eq!(
            reader.decode(&positional, &mut scratch),
            Err(top_core::StateError::Identity)
        );
        assert_eq!(machine_hash(&mut reader), before);

        let mut slot = writer.slot();
        writer.save(&mut slot).unwrap();
        assert_eq!(reader.load(&mut slot), Err(top_core::StateError::Identity));
        assert_eq!(machine_hash(&mut reader), before);
        assert_eq!(reader.cut(), Time::md(0));
    }
}

#[test]
fn svp_benchmarks_match_exact_at_scheduler_cuts() {
    for name in [
        "svp-halt", "svp-rom", "svp-mac", "svp-load", "svp-pm", "svp-dram",
    ] {
        compare_svp_machines(
            name,
            |id| svp::machine(name, id),
            &[
                7, 8, 84, 85, 1_679, 1_680, 1_681, 9_799, 9_800, 9_801, 100_003,
            ],
        );
    }
}

#[test]
fn svp_rom_contention_and_exclusive_cuts_match_single_edges() {
    let mut rom = header();
    // The host fetches from the same ROM while copying XST into work RAM.
    emit(&mut rom, &[0x33f9, 0x00a1, 0x5000, 0x00ff, 0, 0x60f4]);
    rom.resize(0x800, 0);
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    // DSP boot vector points at external program word $0400. Publish the
    // mailbox value and branch back, retrying any contended ROM reads.
    emit(&mut rom, &[0x08b0, 0xbeef, 0x4c00, 0x0400]);
    let play = compare_svp_cuts(
        &rom,
        &[6, 7, 8, 20, 21, 22, 83, 84, 85, 421, 997, 4000, 16001],
    );
    assert_eq!(&play.work_ram()[..2], &[0xbe, 0xef]);
}

#[test]
fn svp_rom_lookahead_matches_interrupt_cuts_and_restore() {
    let mut rom = header();
    rom[26 * 4..27 * 4].copy_from_slice(&0x1a0_u32.to_be_bytes());
    // Keep a second CPU active while the 68000 polls the DSP mailbox.
    sound_boot(&mut rom, &[0x18, 0xfe]);
    write(&mut rom, 0xc0_0004, 0x8144, true); // Mode 5, display on
    write(&mut rom, 0xc0_0004, 0x8002, true); // Latch HV on /HL
    write(&mut rom, 0xc0_0004, 0x8b08, true); // External interrupt
    write(&mut rom, 0xa1_0009, 0x80, false); // /HL enabled, TH input
    emit(
        &mut rom,
        &[0x46fc, 0x2000, 0x33f9, 0x00a1, 0x5000, 0x00ff, 0, 0x60f4],
    );
    rom.resize(0x1a0, 0);
    // Level 2 reads the last word of the SVP ROM window into work RAM.
    emit(&mut rom, &[0x33f9, 0x001f, 0xfffe, 0x00ff, 2, 0x4e73]);
    rom.resize(0x800, 0);
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    emit(&mut rom, &[0x08b0, 0xbeef, 0x4c00, 0x0400]);
    rom.resize(0x1f_fffe, 0);
    emit(&mut rom, &[0x1234]);
    let mut irom = [0; 2048];
    irom[0x7f8..0x7fa].copy_from_slice(&0x0400_u16.to_be_bytes());
    let irq = 30_000;
    let make = |id| {
        let mut md = System::load_image(
            Board::EARLY_NTSC,
            &rom,
            top_core::cartridge::Format::Raw,
            Box::new([]),
            &irom,
            MdOptions::default(),
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap();
        md.submit_input(
            Time::md(irq),
            top_core::PortId::One,
            top_core::InputEvent::ExternalLines {
                mask: 0x40,
                high: 0,
            },
        )
        .unwrap();
        md
    };
    let end = Time::md(100_000);
    let trace = |id, table| {
        let mut md = make(id);
        let mut inspect = Inspect::trace(SaveWindowTrace::default(), table);
        assert_eq!(
            md.run_until(&mut inspect, end, &mut md.slot()),
            RunOutcome::Reached(end)
        );
        (inspect.obs.0, machine_hash(&mut md))
    };
    let (beats, hash) = trace(1, TableKind::Exact);
    let (observed, observed_hash) = trace(2, TableKind::Fast);
    assert_eq!(observed, beats);
    assert_eq!(observed_hash, hash);
    let &[(grant, effect, 0x1f_fffe, false, 0x1234)] = beats.as_slice() else {
        panic!("unexpected interrupt handler reads: {beats:?}");
    };
    assert!(irq < grant && grant < effect);
    let cuts = [irq - 1, irq, irq + 1, grant, grant + 1, effect, effect + 1];
    let mut play = make(3);
    compare_rom_cuts(&mut play, make(4), cuts, end);
    assert_eq!(&play.work_ram()[..4], &[0xbe, 0xef, 0x12, 0x34]);
    assert_eq!(machine_hash(&mut play), hash);
}

#[test]
fn svp_play_hands_shared_rom_back_to_dma_and_dsp_at_exact_cuts() {
    let mut rom = header();
    rom[6..8].copy_from_slice(&0x0200_u16.to_be_bytes());
    rom.resize(0x200, 0);
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    // Banked Z80 reads compete for the same ROM as the 68000 and DSP.
    sound_boot(&mut rom, &[0x3a, 0, 0x81, 0x18, 0xfb]);
    write(&mut rom, 0xa1_5006, 10, true); // Halt the DSP across host writes.
    write(&mut rom, 0x30_0000, 0x1234, true);
    write(&mut rom, 0xa1_5006, 0, true);
    for control in [
        0x8114, 0x8f02, 0x9304, 0x9400, 0x9500, 0x9604, 0x9700, // Four words from $800
        0x4000, 0x0080, 0x8144, // Start DMA, then enable display
    ] {
        write(&mut rom, 0xc0_0004, control, true);
    }
    emit(
        &mut rom,
        &[
            0x13f9, 0, 0x0800, 0x00ff, 0, // High ROM lane
            0x13f9, 0, 0x0801, 0x00ff, 1, // Low ROM lane
            0x33f9, 0x0030, 0, 0x00ff, 2, // DSP's PM4 write
            0x33f9, 0x00a1, 0x5000, 0x00ff, 4, // Mailbox
            0x3039, 0x00a1, 0x5004, // Read and clear status
            0x60d0, // Repeat the five reads
        ],
    );
    rom.resize(0x800, 0);
    emit(
        &mut rom,
        &[
            0x08e0, 0, 0x08e0, 0x0018, 0x00c0, // PM4 writes to DRAM word 0
            0x08c0, 0xface, 0x08b0, 0xcafe, 0x4c00, 0x0405,
        ],
    );
    let mut irom = [0; 2048];
    irom[0x7f8..0x7fa].copy_from_slice(&0x0400_u16.to_be_bytes());
    let make = |id| {
        System::load_image(
            Board::EARLY_NTSC,
            &rom,
            top_core::cartridge::Format::Raw,
            Box::new([]),
            &irom,
            MdOptions::default(),
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap()
    };
    let end = Time::md(100_000);
    let mut reference = make(1);
    let mut trace = Inspect::trace(SourceReads::default(), TableKind::Exact);
    assert_eq!(
        reference.run_until(&mut trace, end, &mut reference.slot()),
        RunOutcome::Reached(end)
    );
    let words: Vec<_> = trace.obs.beats.iter().map(|beat| beat.3).collect();
    assert_eq!(words, [0, 0x08e0, 0, 0x08e0], "one-word DMA latch");
    let mut cuts = trace.obs.cuts;
    for edge in [2688, 5376, 26_880, 53_760] {
        cuts.extend([edge - 1, edge, edge + 1]);
    }
    let mut play = make(2);
    compare_rom_cuts(&mut play, make(3), cuts, end);
    assert_eq!(machine_hash(&mut play), machine_hash(&mut reference));
    assert_eq!(&play.work_ram()[..6], &[8, 0xe0, 0xfa, 0xce, 0xca, 0xfe]);
}

#[test]
fn svp_shared_rom_grants_after_internal_cpu_work_match_exact() {
    // MULU consumes internal clocks between ROM fetches. The DSP keeps
    // reading the same ROM while the host writes and reads back DRAM.
    let mut rom = header();
    emit(
        &mut rom,
        &[0x7003, 0xc0c0, 0x33c0, 0x0030, 0, 0x3239, 0x0030, 0, 0x60ee],
    );
    rom.resize(0x800, 0);
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    emit(&mut rom, &[0x08b0, 0x1234, 0x4c00, 0x0400]);
    compare_svp_cuts(&rom, &[1_679, 1_680, 1_681, 9_799, 9_800, 9_801, 100_003]);
}

fn compare_svp_cuts(rom: &[u8], cuts: &[u64]) -> System<top_core::Md> {
    compare_svp_machines("shared ROM", |id| svp::open(rom, id), cuts)
}

fn compare_svp_machines(
    name: &str,
    open: impl Fn(u64) -> System<top_core::Md>,
    cuts: &[u64],
) -> System<top_core::Md> {
    fn image(md: &System<top_core::Md>) -> Vec<u8> {
        let mut bytes = vec![0; md.positional_len()];
        md.encode(&mut bytes, &mut md.state_scratch()).unwrap();
        bytes
    }

    let mut play = open(1);
    let mut exact = open(2);
    let mut reference = Inspect::trace(Silent, TableKind::Exact);
    let mut play_slot = play.slot();
    let mut exact_slot = exact.slot();
    for &at in cuts {
        let cut = Time::md(at);
        assert_eq!(
            play.run_until(&mut Play, cut, &mut play_slot),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_until(&mut reference, cut, &mut exact_slot),
            RunOutcome::Reached(cut)
        );
        assert!(image(&play) == image(&exact), "{name} at {at}");
    }
    play
}

#[test]
fn svp_without_irom_checks_program_access_in_play_and_exact() {
    use top_core::{HackId, RenderError, VideoHackDefaults, VideoHacks, cartridge::Format};
    let hack = VideoHacks::STRICT.with(HackId::SvpCartridgeBoot, true);
    for (program, mailbox) in [
        (&[0x4c00u16, 0x0400][..], 0),              // BRA $0400
        (&[0x4c00u16, 0xfc10][..], 0xbeef),         // Fetch
        (&[0x0830u16, 0xfc10, 0x4ab0][..], 0x08b0), // Program-data read
    ] {
        let mut rom = header();
        // Continuously copy XST to work RAM so both DSP paths expose their result.
        emit(&mut rom, &[0x33f9, 0x00a1, 0x5000, 0x00ff, 0, 0x60f4]);
        rom.resize(0x20000, 0);
        rom[0x1c8..0x1ca].copy_from_slice(b"SV");
        rom[0x1ca..0x1cc].copy_from_slice(&1u16.to_be_bytes());
        rom[0x1ce..0x1d0].copy_from_slice(&0x0400u16.to_be_bytes());
        for (pair, word) in rom[0x800..].chunks_exact_mut(2).zip(program) {
            pair.copy_from_slice(&word.to_be_bytes());
        }
        // The Play overlay reads cartridge program words from $FC10, which
        // the documented bootstrap does not cover.
        rom[0x1f820..0x1f828].copy_from_slice(&[0x08, 0xb0, 0xbe, 0xef, 0x4c, 0, 0x04, 0]);
        let build = |options, instance| {
            System::load_image(
                Board::EARLY_NTSC,
                &rom,
                Format::Raw,
                Box::new([]),
                &[],
                options,
                NonZeroU64::new(instance).unwrap(),
            )
        };
        let mut play = build(MdOptions::default(), 1).unwrap();
        assert_eq!(play.video_hacks(), VideoHacks::DEFAULT);
        let mut exact = build(MdOptions::default(), 2).unwrap();
        let stop = Time::md(10_000);
        assert!(matches!(
            play.run_until(&mut Play, stop, &mut play.slot()),
            RunOutcome::Reached(cut) if cut == stop
        ));
        assert_eq!(play.video_observations().hacks, hack.legacy_bits());
        assert_eq!(
            u16::from_be_bytes(play.work_ram()[..2].try_into().unwrap()),
            mailbox
        );

        let mut trace = Inspect::trace(Silent, TableKind::Exact);
        let mut slot = exact.slot();
        let first = exact.run_until(&mut trace, stop, &mut slot);
        if mailbox != 0 {
            let RunOutcome::DeviceStopped { cut, errors, .. } = first else {
                panic!("expected an SVP IROM stop, got {first:?}");
            };
            assert!(cut.edge < stop.edge);
            assert!(
                matches!(errors.as_slice(), [(_, RenderError::DisabledHacks(missing))] if *missing == hack)
            );
            assert_eq!(exact.cut(), cut);
            assert!(matches!(
                exact.run_until(&mut trace, stop, &mut slot),
                RunOutcome::DeviceStopped { cut: again, .. } if again == cut
            ));
        } else {
            assert!(matches!(first, RunOutcome::Reached(cut) if cut == stop));
            assert_eq!(machine_hash(&mut exact), machine_hash(&mut play));
        }

        assert!(matches!(
            build(
                MdOptions {
                    video_hacks: Some(VideoHacks::DEFAULT),
                    ..MdOptions::default()
                },
                3
            ),
            Err(top_core::MdLoadError::SvpIromMissing)
        ));
    }
}

#[test]
fn eeprom_import_export_and_board_identity() {
    use top_core::cartridge::{Board as CartBoard, Eeprom, Format, Part, Save, Wiring};

    let rom = header();
    let serial = |straps| CartBoard {
        save: Save::Eeprom(Eeprom::new(Part::At24c02, Wiring::Sega, straps, 161_079)),
        ..CartBoard::linear(161_079)
    };
    let open = |straps, instance| {
        System::load_image(
            Board::EARLY_NTSC,
            &rom,
            Format::Raw,
            Box::new([]),
            &[],
            MdOptions {
                cartridge_board: Some(serial(straps)),
                ..MdOptions::default()
            },
            instance,
        )
        .unwrap()
    };
    let mut md = open(0, NonZeroU64::MIN);
    assert_eq!(md.export_save().unwrap(), &[0xff; 256]);
    md.import_save(&[0x5a; 256]).unwrap();
    assert_eq!(md.export_save().unwrap(), &[0x5a; 256]);
    assert!(md.import_save(&[0xaa; 255]).is_err());
    assert_eq!(md.export_save().unwrap(), &[0x5a; 256]);
    let mut slot = md.slot();
    md.save(&mut slot).unwrap();
    let mut different = open(1, NonZeroU64::new(2).unwrap());
    assert_eq!(
        different.load(&mut slot),
        Err(top_core::StateError::Identity)
    );
}

#[test]
fn io_hl_latches_hv_and_interrupts_the_68000() {
    let mut rom = header();
    rom[26 * 4..27 * 4].copy_from_slice(&0x180_u32.to_be_bytes());
    write(&mut rom, 0xc0_0004, 0x8104, true); // Mode 5
    write(&mut rom, 0xc0_0004, 0x8002, true); // M3 latches HV
    write(&mut rom, 0xc0_0004, 0x8b08, true); // IE2
    write(&mut rom, 0xa1_0009, 0x80, false); // /HL enabled, TH input
    emit(&mut rom, &[0x4e72, 0x2000, 0x60fe]); // STOP then park
    rom.resize(0x180, 0);
    emit(&mut rom, &[0x33f9, 0x00c0, 0x0008, 0x00ff, 0x0020, 0x4e73]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    md.submit_input(
        Time::md(5_000),
        top_core::PortId::One,
        top_core::InputEvent::ExternalLines {
            mask: 0x40,
            high: 0,
        },
    )
    .unwrap();
    let end = Time::md(20_000);
    assert_eq!(
        md.run_until(&mut Play, end, &mut md.slot()),
        RunOutcome::Reached(end)
    );
    // At 5,000 ticks the preceding H32 dot is H=166, HV reports H/2.
    assert_eq!(&md.work_ram()[0x20..0x22], &[0, 83]);
}

#[test]
fn unsupported_video_preserves_the_exclusive_cut() {
    let mut rom = header();
    write(&mut rom, 0xc0_0004, 0x8104, true);
    write(&mut rom, 0xc0_0004, 0x8c80, true); // Fast H32 clock is unresolved.
    emit(&mut rom, &[0x60fe]);
    let mut md = machine(Board::EARLY_NTSC, &rom, 1);
    let RunOutcome::DeviceStopped { cut, .. } =
        md.run_until(&mut Play, Time::md(10_000), &mut md.slot())
    else {
        panic!("unsupported video clock did not stop");
    };
    assert!(cut.edge > 0 && cut.edge < 10_000);
    let mut reference = machine(Board::EARLY_NTSC, &rom, 2);
    assert_eq!(
        reference.run_until(&mut Play, cut, &mut reference.slot()),
        RunOutcome::Reached(cut)
    );
    let (mut scratch, mut cache) = md.hash_tools();
    let after_stop = md.state_hash(&mut scratch, &mut cache).unwrap();
    let (mut scratch, mut cache) = reference.hash_tools();
    assert_eq!(
        reference.state_hash(&mut scratch, &mut cache).unwrap(),
        after_stop
    );
}

/// Display, HINT and VINT on, a FIFO that fills, a read-ahead inside the
/// HINT handler, and a Z80 handler shorter than its interrupt pulse.
fn interrupt_and_fifo_rom() -> Vec<u8> {
    const HINT: usize = 28 * 4;
    const VINT: usize = 30 * 4;
    let mut rom = header();
    let control = |rom: &mut Vec<u8>, word| write(rom, 0xc0_0004, word, true);
    control(&mut rom, 0x8104); // Mode 5 first: registers above 10 need it.
    control(&mut rom, 0x8c81); // H40 with EDCLK: dots of 8, 9 and 10 clocks.
    control(&mut rom, 0x8f02);
    control(&mut rom, 0x8a07); // HINT every eighth line.
    // DI / LD SP,$1FF0 / IM 1 / EI / JR $, and at $38 a handler shorter
    // than the pulse: LD HL,$1000 / INC (HL) / EI / RETI.
    let mut z80 = vec![0xf3, 0x31, 0xf0, 0x1f, 0xed, 0x56, 0xfb, 0x18, 0xfe];
    z80.resize(0x38, 0);
    z80.extend([0x21, 0x00, 0x10, 0x34, 0xfb, 0xed, 0x4d]);
    sound_boot(&mut rom, &z80);
    control(&mut rom, 0x4000); // VRAM write at 0, which every table uses.
    control(&mut rom, 0x0000);
    control(&mut rom, 0x8014); // HINT enabled.
    control(&mut rom, 0x8164); // Display and VINT enabled.
    emit(&mut rom, &[0x46fc, 0x2000]); // MOVE #$2000,SR
    // LEA $C00000,A0, then loop: four MOVE.W D0,(A0) / ADDQ.W #1,$FF0000 /
    // BRA.S loop. Four words in 32 clocks fill the FIFO, and the 68000
    // waits on it for most of the active picture.
    emit(&mut rom, &[0x41f9, 0x00c0, 0x0000]);
    emit(&mut rom, &[0x3080, 0x3080, 0x3080, 0x3080]);
    emit(&mut rom, &[0x5279, 0x00ff, 0x0000, 0x60f0]);
    let vint = u32::try_from(rom.len()).unwrap();
    emit(&mut rom, &[0x5279, 0x00ff, 0x0002, 0x4e73]);
    let hint = u32::try_from(rom.len()).unwrap();
    control(&mut rom, 0x8c89); // Enable shadow/highlight during the visible field.
    // ADDQ.W #1,$FF0004 / MOVE.W $C00008,$FF0006
    emit(&mut rom, &[0x5279, 0x00ff, 0x0004]);
    emit(&mut rom, &[0x33f9, 0x00c0, 0x0008, 0x00ff, 0x0006]);
    // A VRAM read command, time for the read-ahead to find a slot behind
    // the queued words, the data-port read, and the write command again.
    control(&mut rom, 0x0000);
    control(&mut rom, 0x0000);
    emit(&mut rom, &[0x5279, 0x00ff, 0x000a, 0x5279, 0x00ff, 0x000a]);
    emit(&mut rom, &[0x33f9, 0x00c0, 0x0000, 0x00ff, 0x0008]);
    control(&mut rom, 0x4000);
    control(&mut rom, 0x0000);
    emit(&mut rom, &[0x4e73]); // RTE
    rom[HINT..HINT + 4].copy_from_slice(&hint.to_be_bytes());
    rom[VINT..VINT + 4].copy_from_slice(&vint.to_be_bytes());
    rom
}

#[cfg(feature = "m68000-fold-coverage")]
fn check_main_completion_coverage(play: &System<top_core::Md>) {
    assert!(play.main_folded_starts() > 0, "Play must fold 68000 starts");
    let coverage = play.main_completion_coverage();
    eprintln!(
        "68000 Play hits: requests={} plain_done={} first_edges={}",
        coverage.requests, coverage.plain_done, coverage.first_edges
    );
    assert!(
        coverage.requests > 0,
        "Play must build requests from templates"
    );
    assert!(
        coverage.plain_done > 0,
        "Play must commit plain Done receipts"
    );
    assert!(coverage.first_edges > 0, "Play must select first edges");
}

/// `Play` asks the VDP for its next observable edge and renders the dots
/// before it late. An observer and exact mode keep one scheduler edge per
/// dot. Both interrupt lines, the HV counter, FIFO waits and the Z80's
/// re-entry inside the INT pulse depend on which dot did what, so equal
/// pictures, sound, memory and state under all three say the late dots
/// were not observable.
#[test]
#[allow(clippy::too_many_lines)] // Keep the cartridge setup next to the differential.
fn deferred_dots_match_one_edge_per_dot() {
    let rom = interrupt_and_fifo_rom();

    // Two NTSC fields and a part of the third.
    let end = Time::md(5_600_000);
    let mut play = machine(Board::EARLY_NTSC, &rom, 1);
    let (mut video, mut audio) = (Video::default(), Pcm::default());
    assert_eq!(
        play.run_with_sinks(&mut Play, end, &mut play.slot(), &mut video, &mut audio),
        RunOutcome::Reached(end)
    );
    #[cfg(feature = "m68000-fold-coverage")]
    check_main_completion_coverage(&play);
    let word = |ram: &[u8], at: usize| u16::from_be_bytes([ram[at], ram[at + 1]]);
    let ram = play.work_ram();
    assert!(word(ram, 0) > 500, "the main loop ran");
    assert_eq!(word(ram, 2), 2, "one VINT per field");
    assert!(word(ram, 4) >= 56, "HINT on every eighth active line");
    assert!(
        play.sound_ram()[0x1000] > 2,
        "the Z80 re-entered its handler inside the pulse"
    );
    #[cfg(feature = "span-coverage")]
    check_render_coverage();
    let reference = machine_hash(&mut play);

    let mut exact = machine(Board::EARLY_NTSC, &rom, 2);
    let mut observed = machine(Board::EARLY_NTSC, &rom, 3);
    let (mut exact_video, mut exact_audio) = (Video::default(), Pcm::default());
    let (mut observed_video, mut observed_audio) = (Video::default(), Pcm::default());
    assert_eq!(
        exact.run_with_sinks(
            &mut Inspect::trace(Silent, TableKind::Exact),
            end,
            &mut exact.slot(),
            &mut exact_video,
            &mut exact_audio
        ),
        RunOutcome::Reached(end)
    );
    assert_eq!(
        observed.run_with_sinks(
            &mut Inspect::trace(SourceReads::default(), TableKind::Fast),
            end,
            &mut observed.slot(),
            &mut observed_video,
            &mut observed_audio
        ),
        RunOutcome::Reached(end)
    );
    assert!(
        video == exact_video && audio == exact_audio,
        "deferred and exact AV differ"
    );
    assert!(
        video == observed_video && audio == observed_audio,
        "deferred and observed AV differ"
    );
    assert_eq!(machine_hash(&mut exact), reference);
    assert_eq!(machine_hash(&mut observed), reference);

    // Cuts fall between a deferred dot and the edge that would render it.
    let mut split = machine(Board::EARLY_NTSC, &rom, 4);
    let (mut split_video, mut split_audio) = (Video::default(), Pcm::default());
    let mut slot = split.slot();
    let mut rng = 0x9e37_79b9_u32;
    let mut cuts: Vec<u64> = (0..48)
        .map(|_| {
            rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            u64::from(rng) % end.edge
        })
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut exact_cuts = machine(Board::EARLY_NTSC, &rom, 5);
    for cut in cuts.into_iter().map(Time::md) {
        assert_eq!(
            split.run_with_sinks(
                &mut Play,
                cut,
                &mut split.slot(),
                &mut split_video,
                &mut split_audio
            ),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact_cuts.run_until(
                &mut Inspect::trace(Silent, TableKind::Exact),
                cut,
                &mut exact_cuts.slot()
            ),
            RunOutcome::Reached(cut)
        );
        split.save(&mut slot).unwrap();
        split.run_until(&mut Play, Time::md(cut.edge + 4_096), &mut split.slot());
        split.load(&mut slot).unwrap();
        assert_eq!(
            machine_hash(&mut split),
            machine_hash(&mut exact_cuts),
            "cut {cut:?} after a restore"
        );
    }
    assert_eq!(
        split.run_with_sinks(
            &mut Play,
            end,
            &mut split.slot(),
            &mut split_video,
            &mut split_audio
        ),
        RunOutcome::Reached(end)
    );
    assert!(
        video == split_video && audio == split_audio,
        "a cut or a restore changed AV"
    );
    assert_eq!(machine_hash(&mut split), reference);
}

#[test]
fn an_open_vdp_read_pulls_in_the_cached_device_deadline() {
    let mut rom = header();
    emit(
        &mut rom,
        &[
            0x3039, 0x00c0, 0x0000, // MOVE.W ($C00000).L,D0 without a buffered word
            0x13fc, 0x0039, 0x00ff, 0x0000, // MOVE.B #$39,($FF0000).L
            0x4e72, 0x2700, // STOP
        ],
    );
    let cut = Time::md(2_000);
    let mut exact = machine(Board::EARLY_NTSC, &rom, 1);
    let mut fast = machine(Board::EARLY_NTSC, &rom, 2);
    assert_eq!(
        exact.run_until(
            &mut Inspect::trace(Silent, TableKind::Exact),
            cut,
            &mut exact.slot()
        ),
        RunOutcome::Reached(cut)
    );
    assert_eq!(
        fast.run_until(&mut Play, cut, &mut fast.slot()),
        RunOutcome::Reached(cut)
    );
    assert_eq!(exact.work_ram()[0], 0x39);
    assert_eq!(fast.work_ram(), exact.work_ram());
}

/// Count steady-state traffic after the ROM has published its one-time record.
#[derive(Default, Clone)]
struct GameTraffic {
    bank_reads: usize,
    ym_register: u8,
    fm_writes: usize,
    dac_samples: usize,
    psg_writes: usize,
    sprite_words: usize,
    burst_words: usize,
    port_writes: Vec<u64>,
    window: Option<u64>,
}

impl top_core::Rewind for GameTraffic {
    type Mark = Self;

    fn mark(&mut self) -> Self {
        self.clone()
    }
    fn rewind(&mut self, to: &Self) {
        self.clone_from(to);
    }
}

impl Observer for GameTraffic {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        let Event::Cycle {
            addr,
            data,
            kind,
            effect,
            ..
        } = *event
        else {
            return;
        };
        if master == 0 && kind.is_write() && (0xc0_0000..=0xc0_0007).contains(&addr) {
            self.port_writes.push(effect);
            if addr == 0xc0_0004 && data & 0xff00 == 0x9100 {
                self.window.get_or_insert(effect);
            }
        }
        match (master, addr, kind.is_write()) {
            (1, 0xb000..=0xb0ff, false) => self.bank_reads += 1,
            (1, 0x4000, true) => self.ym_register = data.to_le_bytes()[0],
            (1, 0x4001, true) if self.ym_register == 0x2a => self.dac_samples += 1,
            (1, 0x4001, true) if self.ym_register == 0xa0 => self.fm_writes += 1,
            (1, 0x7f11, true) => self.psg_writes += 1,
            (2, 0x2000..=0x27ff, false) => self.sprite_words += 1,
            (2, 0x1000..=0x10ff, false) => self.burst_words += 1,
            _ => {}
        }
    }

    fn apply(&mut self, _: u16, _: &top_core::Apply) {}
    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

fn game_raster_cuts(raster: &Video, traffic: &GameTraffic) -> Vec<u64> {
    // The picture line changes at slot zero. Every other dot from there
    // is a memory slot in either width, including across the H jump.
    let mut line_start = 0;
    let mut last_line = raster.0[0].0;
    let mut coincidence = None;
    let mut sprite_line = None;
    for (i, &(line, at, _, _)) in raster.0.iter().enumerate() {
        if line != last_line {
            line_start = i;
            last_line = line;
            if line == 26 {
                sprite_line.get_or_insert(at); // within both SAT phases' first full group
            }
        }
        if line_start != 0
            && (i - line_start) % 2 == 0
            && traffic.port_writes.binary_search(&at).is_ok()
        {
            coincidence.get_or_insert(at);
        }
    }
    let mut cuts = Vec::new();
    for at in [
        traffic.window.expect("H-INT window write"),
        sprite_line.expect("sprite-limit line"),
        coincidence.expect("port effect at a memory slot"),
    ] {
        cuts.extend([at, at + 1]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    cuts
}

#[test]
#[ignore = "assemble testroms/game-like.s with make game-workloads"]
fn game_workloads_publish_passing_sram_record_and_keep_running() {
    let dir =
        PathBuf::from(std::env::var_os("TOP_MD_TESTROM_DIR").expect("set TOP_MD_TESTROM_DIR"));
    for variant in ["game", "dma", "game-h32", "game-pal"] {
        let board = Board {
            pal: variant == "game-pal",
            ..Board::EARLY_NTSC
        };
        let rom = std::fs::read(dir.join(format!("{variant}.bin"))).unwrap();
        let mut md = machine(board, &rom, 1);
        let cut = Time::md(50_000_000);

        assert_eq!(
            md.run_until(&mut Play, cut, &mut md.slot()),
            RunOutcome::Reached(cut)
        );
        let save = md.export_save().unwrap();
        let record = &save[1..33];
        assert_eq!(&record[..4], b"TOPR", "{variant}: no completed check");
        assert_eq!(
            &record[6..14],
            &[0, 4, 0, 1, 0, 32, 0, 1],
            "{variant}: record dimensions"
        );
        let sum: u16 = record[..14]
            .iter()
            .chain(&record[16..])
            .map(|b| u16::from(*b))
            .sum();
        assert_eq!(sum, u16::from_be_bytes([record[14], record[15]]));
        assert_eq!(
            &record[16..],
            &[0; 16],
            "{variant}: first failing check is the row ID"
        );
        let frames = md.work_ram()[0x41];
        let mut checkpoint = md.slot();
        md.save(&mut checkpoint).unwrap();
        let mut raster = Video::default();
        let mut inspect = Inspect::trace(GameTraffic::default(), TableKind::Fast);
        let end = Time::md(cut.edge + 6_500_000);
        assert_eq!(
            md.run_with_sinks(&mut inspect, end, &mut md.slot(), &mut raster, &mut ()),
            RunOutcome::Reached(end)
        );
        let traffic = inspect.obs;
        assert!(
            traffic.bank_reads > 32 && traffic.dac_samples > 32,
            "{variant}: PCM stream"
        );
        assert!(
            traffic.fm_writes > 0 && traffic.psg_writes > 0,
            "{variant}: pitch updates"
        );
        assert!(traffic.sprite_words >= 256, "{variant}: sprite DMA");
        assert_eq!(
            traffic.burst_words >= 128,
            variant == "dma",
            "{variant}: extra DMA"
        );
        assert!(md.work_ram()[0x41] > frames, "{variant}: VINT stopped");
        let cuts = game_raster_cuts(&raster, &traffic);
        md.load(&mut checkpoint).unwrap();
        let mut exact = machine(board, &rom, 2);
        exact.load(&mut checkpoint).unwrap();
        for edge in cuts {
            let at = Time::md(edge);
            let (mut video, mut audio) = (Video::default(), Pcm::default());
            let (mut want_v, mut want_a) = (Video::default(), Pcm::default());
            assert_eq!(
                md.run_with_sinks(&mut Play, at, &mut md.slot(), &mut video, &mut audio),
                RunOutcome::Reached(at)
            );
            assert_eq!(
                exact.run_with_sinks(
                    &mut Inspect::trace(Silent, TableKind::Exact),
                    at,
                    &mut exact.slot(),
                    &mut want_v,
                    &mut want_a
                ),
                RunOutcome::Reached(at)
            );
            assert!(
                video == want_v && audio == want_a,
                "{variant} at directed cut {edge}"
            );
            assert_eq!(
                machine_hash(&mut md),
                machine_hash(&mut exact),
                "{variant} at directed cut {edge}"
            );
        }
    }
}

#[cfg(feature = "opn2-coverage")]
#[test]
fn opn2_paths_match_exact_with_sinks() {
    let mut rom = header();
    let mut z80 = vec![0xf3]; // DI
    for (register, value) in [
        (0x30, 0x01),
        (0x40, 0x08),
        (0x50, 0x1f),
        (0x80, 0x0f),
        (0xb0, 0x07),
        (0xb4, 0xc0),
        (0xa4, 0x22),
        (0xa0, 0x90),
        (0x28, 0x10),
        (0x24, 0xff),
        (0x25, 0x03),
        (0x27, 0x05),
    ] {
        // LD A,imm / LD ($4000),A / LD A,imm / LD ($4001),A.
        // Leave the address strobe low before data and let busy end between writes.
        z80.extend([
            0x3e, register, 0x32, 0x00, 0x40, 0x3e, value, 0x32, 0x01, 0x40,
        ]);
        z80.extend([0; 24]);
    }
    z80.extend([0x18, 0xfe]); // JR $
    sound_boot(&mut rom, &z80);
    emit(&mut rom, &[0x60fe]); // BRA.S $

    let mut exact = machine(Board::EARLY_NTSC, &rom, 1);
    let mut play = machine(Board::EARLY_NTSC, &rom, 2);
    let mut seed = 0xc07d_07a5_u32;
    for i in 0..16 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let cut = Time::md(i * 48_000 + u64::from(seed % 48_000));
        let (mut va, mut vb) = (Video::default(), Video::default());
        let (mut pa, mut pb) = (Pcm::default(), Pcm::default());
        assert_eq!(
            exact.run_with_sinks(
                &mut Inspect::trace(Silent, TableKind::Exact),
                cut,
                &mut exact.slot(),
                &mut va,
                &mut pa
            ),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            play.run_with_sinks(&mut Play, cut, &mut play.slot(), &mut vb, &mut pb),
            RunOutcome::Reached(cut)
        );
        assert_eq!(pa, pb);
        assert_eq!(va, vb);
        assert_eq!(machine_hash(&mut exact), machine_hash(&mut play));
    }
    check_opn2_paths(&play, "synthetic FM patch");
}

/// Keep the exact dot scheduler as the reference at seeded exclusive cuts.
/// Compare both shipping sink configurations and resume after restoring a
/// cut taken in the middle of the scheduler's deferred interval.
#[test]
#[ignore = "assemble testroms/game-like.s with make game-workloads"]
#[allow(clippy::too_many_lines)] // The fixture compares state, pixels and PCM across the same cuts.
fn game_spans_match_exact_at_seeded_cuts() {
    let dir = PathBuf::from(std::env::var_os("TOP_MD_TESTROM_DIR").unwrap());
    for name in ["game", "dma", "game-h32", "game-pal"] {
        let board = Board {
            pal: name == "game-pal",
            ..Board::EARLY_NTSC
        };
        let rom = std::fs::read(dir.join(format!("{name}.bin"))).unwrap();
        let mut exact = machine(board, &rom, 1);
        let mut play = machine(board, &rom, 2);
        let mut discard = machine(board, &rom, 3);
        let mut snapshot = play.slot();
        let mut end = Time::md(0);
        let (mut split_video, mut split_audio) = (Video::default(), Pcm::default());
        let mut seed = 0xc07d_07a5_u32;
        for i in 0..24 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let cut = Time::md(i * 500_000 + u64::from(seed % 500_000));
            let (mut want_v, mut want_a) = (Video::default(), Pcm::default());
            let (mut got_v, mut got_a) = (Video::default(), Pcm::default());
            assert_eq!(
                exact.run_with_sinks(
                    &mut Inspect::trace(Silent, TableKind::Exact),
                    cut,
                    &mut exact.slot(),
                    &mut want_v,
                    &mut want_a
                ),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                play.run_with_sinks(&mut Play, cut, &mut play.slot(), &mut got_v, &mut got_a),
                RunOutcome::Reached(cut)
            );
            assert!(
                want_v == got_v && want_a == got_a,
                "{name} stream at {cut:?}"
            );
            assert_eq!(
                discard.run_until(&mut Play, cut, &mut discard.slot()),
                RunOutcome::Reached(cut)
            );
            let expected = machine_hash(&mut exact);
            assert_eq!(
                machine_hash(&mut play),
                expected,
                "{name} output at {cut:?}"
            );
            assert_eq!(
                machine_hash(&mut discard),
                expected,
                "{name} discard at {cut:?}"
            );
            end = cut;
            split_video.0.extend(got_v.0);
            split_audio.0.extend(got_a.0);
            play.save(&mut snapshot).unwrap();
            play.run_until(&mut Play, Time::md(cut.edge + 4096), &mut play.slot());
            play.load(&mut snapshot).unwrap();
        }
        // Isolate positive coverage from exact reference queries.
        #[cfg(feature = "span-coverage")]
        let _ = top_vdp::span_coverage::take();
        let mut continuous = machine(board, &rom, 4);
        let mut quiet = machine(board, &rom, 5);
        let (mut video, mut audio) = (Video::default(), Pcm::default());
        assert_eq!(
            continuous.run_with_sinks(
                &mut Play,
                end,
                &mut continuous.slot(),
                &mut video,
                &mut audio
            ),
            RunOutcome::Reached(end)
        );
        #[cfg(feature = "opn2-coverage")]
        check_opn2_paths(&continuous, name);
        assert_eq!(
            quiet.run_until(&mut Play, end, &mut quiet.slot()),
            RunOutcome::Reached(end)
        );
        let expected = machine_hash(&mut exact);
        assert!(
            video == split_video && audio == split_audio,
            "{name} uninterrupted stream"
        );
        assert_eq!(machine_hash(&mut continuous), expected);
        assert_eq!(machine_hash(&mut quiet), expected);
        #[cfg(feature = "span-coverage")]
        {
            let hits = top_vdp::span_coverage::take();
            assert!(
                hits.without_output > 0
                    && hits.with_output > 0
                    && hits.direct_groups > 0
                    && hits.multi_group > 0
                    && hits.group > 0
                    && hits.tail_latch > 0
                    && hits.tail_scan > 0
                    && hits.tail > 0
                    && hits.program > 0
                    && hits.short > 0
                    && hits.blank > 0
                    && hits.border > 0
                    && hits.queued > 0
                    && hits.quiet_slots > 0
                    && (name != "dma" || hits.dma_full > 0)
                    && hits.dma_space > 0,
                "{name}: {hits:?}"
            );
        }
    }
}

#[cfg(feature = "span-coverage")]
fn check_render_coverage() {
    let hits = top_vdp::span_coverage::take();
    assert!(
        hits.with_output > 0
            && hits.queued > 0
            && hits.short > 0
            && hits.scalar > 0
            && hits.direct_groups > 0
            && hits.multi_group > 0
            && hits.group > 0
            && hits.group_bus > 0
            && hits.packed > 0
            && hits.gain_or_blank > 0
            && hits.tail_latch > 0
            && hits.tail_scan > 0
            && hits.tail > 0
            && hits.program > 0,
        "shipping Play render branches: {hits:?}"
    );
}

#[derive(Default, Clone)]
struct SaveWindowTrace(Vec<(u64, u64, u32, bool, u32)>);

impl top_core::Rewind for SaveWindowTrace {
    type Mark = Self;

    fn mark(&mut self) -> Self {
        self.clone()
    }
    fn rewind(&mut self, to: &Self) {
        self.clone_from(to);
    }
}

impl Observer for SaveWindowTrace {
    type Reason = ();
    const ENABLED: bool = true;

    fn event(&mut self, master: u8, event: &Event) {
        if master == 0
            && let Event::Cycle {
                grant,
                effect,
                addr,
                kind,
                data,
                ..
            } = *event
            && matches!(addr, 0x1f_fffe..=0x20_0005 | 0xa1_30f0..=0xa1_30f1)
        {
            self.0.push((grant, effect, addr, kind.is_write(), data));
        }
    }

    fn apply(&mut self, _: u16, _: &top_core::Apply) {}

    fn probe(&mut self, _: &ProbeEvent, _: bool) -> Flow<()> {
        Flow::Continue
    }
}

#[test]
fn linear_rom_reads_surround_a_live_save_overlay() {
    let mut rom = header();
    rom.resize(0x200, 0);
    rom[6..8].copy_from_slice(&0x0200_u16.to_be_bytes());
    // Both-lane SRAM overlays populated ROM for two words.
    rom[0x1b0..0x1bc].copy_from_slice(b"RA\xe0\x20\x00\x20\x00\x00\x00\x20\x00\x03");
    let read = |rom: &mut Vec<u8>, low, dest| {
        emit(rom, &[0x33f9, 0x0020, low, 0x00ff, dest]);
    };
    emit(&mut rom, &[0x33f9, 0x001f, 0xfffe, 0x00ff, 0]);
    read(&mut rom, 0, 2);
    write(&mut rom, 0xa1_30f1, 1, false);
    write(&mut rom, 0x20_0000, 0x5aa5, true);
    read(&mut rom, 0, 4);
    write(&mut rom, 0xa1_30f0, 3, true);
    write(&mut rom, 0x20_0000, 0xdead, true);
    read(&mut rom, 0, 6);
    write(&mut rom, 0xa1_30f0, 0, false); // Even-byte write does not reach D0.
    read(&mut rom, 0, 8);
    write(&mut rom, 0xa1_30f1, 0, false);
    read(&mut rom, 0, 10);
    read(&mut rom, 4, 12);
    emit(&mut rom, &[0x4e72, 0x2700]); // STOP.
    rom.resize(0x20_0006, 0);
    rom[0x1f_fffe..0x20_0006].copy_from_slice(&[0x12, 0x34, 0xbe, 0xef, 0, 0, 0x56, 0x78]);

    let make = |id| machine(Board::EARLY_NTSC, &rom, id);
    let end = Time::md(20_000);
    let mut exact_trace = Inspect::trace(SaveWindowTrace::default(), TableKind::Exact);
    let mut fast_trace = Inspect::trace(SaveWindowTrace::default(), TableKind::Fast);
    let mut exact = make(1);
    assert_eq!(
        exact.run_until(&mut exact_trace, end, &mut exact.slot()),
        RunOutcome::Reached(end)
    );
    let mut fast = make(2);
    assert_eq!(
        fast.run_until(&mut fast_trace, end, &mut fast.slot()),
        RunOutcome::Reached(end)
    );
    let trace = exact_trace.obs.0;
    assert_eq!(fast_trace.obs.0, trace);
    let reads: Vec<_> = trace
        .iter()
        .filter(|event| !event.3)
        .map(|event| event.4)
        .collect();
    let expected_reads = [0x1234, 0xbeef, 0x5aa5, 0x5aa5, 0x5aa5, 0xbeef, 0x5678];
    assert_eq!(reads.len(), expected_reads.len());
    for (index, (read, expected)) in reads.into_iter().zip(expected_reads).enumerate() {
        assert_eq!(read, expected, "save overlay read {}", index + 1);
    }

    let cuts = trace
        .iter()
        .flat_map(|&(grant, effect, ..)| [grant, grant + 1, effect, effect + 1]);
    let mut play = make(3);
    compare_rom_cuts(&mut play, make(4), cuts, end);
    assert_eq!(
        &play.work_ram()[..14],
        &[
            0x12, 0x34, 0xbe, 0xef, 0x5a, 0xa5, 0x5a, 0xa5, 0x5a, 0xa5, 0xbe, 0xef, 0x56, 0x78
        ]
    );
    assert_eq!(play.export_save().unwrap(), [0x5a, 0xa5, 0, 0]);
    let mut uninterrupted = make(5);
    uninterrupted.run_until(&mut Play, end, &mut uninterrupted.slot());
    let (mut scratch, mut cache) = play.hash_tools();
    assert_eq!(
        play.state_hash(&mut scratch, &mut cache).unwrap(),
        uninterrupted.state_hash(&mut scratch, &mut cache).unwrap()
    );
}

fn compare_rom_cuts(
    play: &mut System<top_core::Md>,
    mut exact: System<top_core::Md>,
    cuts: impl IntoIterator<Item = u64>,
    end: Time,
) {
    let mut cuts: Vec<_> = cuts.into_iter().collect();
    cuts.push(end.edge);
    cuts.sort_unstable();
    cuts.dedup();
    let mut inspect = Inspect::trace(Silent, TableKind::Exact);
    let (mut scratch, mut cache) = play.hash_tools();
    let mut slot = play.slot();
    let (mut play_video, mut play_audio) = (Video::default(), Pcm::default());
    let (mut exact_video, mut exact_audio) = (Video::default(), Pcm::default());
    for cut in cuts.into_iter().map(Time::md) {
        assert_eq!(
            play.run_with_sinks(
                &mut Play,
                cut,
                &mut play.slot(),
                &mut play_video,
                &mut play_audio
            ),
            RunOutcome::Reached(cut)
        );
        assert_eq!(
            exact.run_with_sinks(
                &mut inspect,
                cut,
                &mut exact.slot(),
                &mut exact_video,
                &mut exact_audio
            ),
            RunOutcome::Reached(cut)
        );
        let expected = exact.state_hash(&mut scratch, &mut cache).unwrap();
        assert_eq!(
            play.state_hash(&mut scratch, &mut cache).unwrap(),
            expected,
            "cut {cut:?}"
        );
        play.save(&mut slot).unwrap();
        play.run_until(&mut Play, Time::md(cut.edge + 127), &mut play.slot());
        play.load(&mut slot).unwrap();
        assert_eq!(
            play.state_hash(&mut scratch, &mut cache).unwrap(),
            expected,
            "restored at {cut:?}"
        );
    }
    assert!(play_video == exact_video && play_audio == exact_audio);
}

#[test]
#[ignore = "assemble testroms/game-like.s with make game-workloads"]
fn game_linear_rom_matches_exact_at_seeded_cuts() {
    let dir =
        PathBuf::from(std::env::var_os("TOP_MD_TESTROM_DIR").expect("set TOP_MD_TESTROM_DIR"));
    let rom = std::fs::read(dir.join("game.bin")).unwrap();
    let make = |id| machine(Board::EARLY_NTSC, &rom, id);
    let end = Time::md(25_000_000);
    let mut seed = 0x9e37_79b9_u32;
    let cuts = (0..48).map(|_| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        u64::from(seed) % end.edge
    });
    let mut play = make(1);
    compare_rom_cuts(&mut play, make(2), cuts, end);
    let mut uninterrupted = make(3);
    uninterrupted.run_until(&mut Play, end, &mut uninterrupted.slot());
    let (mut scratch, mut cache) = play.hash_tools();
    assert_eq!(
        play.state_hash(&mut scratch, &mut cache).unwrap(),
        uninterrupted.state_hash(&mut scratch, &mut cache).unwrap()
    );
}

/// Each board below decodes a device or a bank over populated ROM bytes, so
/// a read that wrongly took the linear ROM sampler would return the ROM word.
#[test]
fn linear_rom_stays_off_device_and_banked_decodes() {
    use top_core::cartridge::{Board as CartBoard, Eeprom, Format, Mapper, Part, Save, Wiring};

    let open = |rom: &[u8], board: Option<CartBoard>| {
        System::load_image(
            Board::EARLY_NTSC,
            rom,
            Format::Raw,
            Box::new([]),
            &[],
            MdOptions {
                cartridge_board: board,
                ..MdOptions::default()
            },
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let program = |size: usize, body: &dyn Fn(&mut Vec<u8>), fill: &[(usize, [u8; 2])]| {
        let mut rom = header();
        rom.resize(0x200, 0);
        rom[6..8].copy_from_slice(&0x0200_u16.to_be_bytes());
        body(&mut rom);
        emit(&mut rom, &[0x4e72, 0x2700]); // STOP.
        rom.resize(size, 0);
        for &(at, word) in fill {
            rom[at..at + 2].copy_from_slice(&word);
        }
        rom
    };
    let load = |rom: &mut Vec<u8>, addr: u32, dest: u16| {
        let [a, b, c, d] = addr.to_be_bytes();
        emit(
            rom,
            &[
                0x33f9,
                u16::from_be_bytes([a, b]),
                u16::from_be_bytes([c, d]),
                0x00ff,
                dest,
            ],
        );
    };
    let end = Time::md(40_000);
    let run = |mut md: System<top_core::Md>| {
        assert_eq!(
            md.run_until(&mut Play, end, &mut md.slot()),
            RunOutcome::Reached(end)
        );
        md.work_ram()[..6].to_vec()
    };

    // Odd-lane SRAM at $200001-$200003: each word in the window takes its
    // high byte from ROM and its low byte from SRAM while D0 is set.
    let mut rom = program(
        0x20_0004,
        &|rom| {
            load(rom, 0x20_0000, 0);
            write(rom, 0xa1_30f1, 1, false);
            write(rom, 0x20_0001, 0x5a, false);
            write(rom, 0x20_0003, 0xa5, false);
            load(rom, 0x20_0000, 2);
            load(rom, 0x20_0002, 4);
        },
        &[(0x20_0000, [0xc3, 0x99]), (0x20_0002, [0x3c, 0x66])],
    );
    rom[0x1b0..0x1bc].copy_from_slice(b"RA\xf8\x20\x00\x20\x00\x01\x00\x20\x00\x03");
    assert_eq!(run(open(&rom, None)), [0xc3, 0x99, 0xc3, 0x5a, 0x3c, 0xa5]);

    // Sega-wired EEPROM: the released SDA line drives D0 at $200000.
    let rom = program(
        0x20_0002,
        &|rom| load(rom, 0x20_0000, 0),
        &[(0x20_0000, [0, 0])],
    );
    let eeprom = CartBoard {
        save: Save::Eeprom(Eeprom::new(Part::At24c02, Wiring::Sega, 0, 161_079)),
        ..CartBoard::linear(161_079)
    };
    assert_eq!(run(open(&rom, Some(eeprom)))[1] & 1, 1);

    // Standard SSF: bank 5 replaces the second CPU window.
    let rom = program(
        0x30_0000,
        &|rom| {
            load(rom, 0x08_0000, 0);
            write(rom, 0xa1_30f3, 5, false);
            load(rom, 0x08_0000, 2);
        },
        &[(0x08_0000, [0x11, 0x11]), (0x28_0000, [0x22, 0x22])],
    );
    let ssf = CartBoard {
        mapper: Mapper::Ssf,
        ..CartBoard::linear(161_079)
    };
    assert_eq!(run(open(&rom, Some(ssf)))[..4], [0x11, 0x11, 0x22, 0x22]);

    // J-Cart: released pads with TH high drive D0-D6 and D8-D13.
    let rom = program(
        0x39_0000,
        &|rom| load(rom, 0x38_fffe, 0),
        &[(0x38_fffe, [0, 0])],
    );
    let jcart = CartBoard {
        jcart: true,
        ..CartBoard::linear(161_079)
    };
    let pads = run(open(&rom, Some(jcart)));
    assert_eq!(u16::from_be_bytes([pads[0], pads[1]]) & 0x7f7f, 0x3f7f);
}

#[test]
fn cartridge_partial_drive_preserves_md_bus_residue() {
    use top_core::cartridge::{Board as CartBoard, Eeprom, Format, Part, Save, Wiring};

    let mut rom = header();
    // MOVE.W $200000,$FF0000. Only the instruction stream contributes
    // residue, so changing the cartridge driver leaves its input identical.
    emit(
        &mut rom,
        &[0x33f9, 0x0020, 0x0000, 0x00ff, 0x0000, 0x4e72, 0x2700],
    );
    let make = |save| {
        System::load_image(
            Board::EARLY_NTSC,
            &rom,
            Format::Raw,
            Box::new([]),
            &[],
            MdOptions {
                cartridge_board: Some(CartBoard {
                    save,
                    ..CartBoard::linear(161_079)
                }),
                ..MdOptions::default()
            },
            NonZeroU64::MIN,
        )
        .unwrap()
    };
    let end = Time::md(20_000);
    let mut open = make(Save::None);
    assert_eq!(
        open.run_until(&mut Play, end, &mut open.slot()),
        RunOutcome::Reached(end)
    );
    let residue = u16::from_be_bytes(open.work_ram()[..2].try_into().unwrap());
    assert_ne!(residue & !1, 0);

    let save = Save::Eeprom(Eeprom::new(Part::At24c02, Wiring::Sega, 0, 161_079));
    let mut play = make(save);
    let mut exact = make(save);
    let (mut scratch, mut cache) = play.hash_tools();
    assert_eq!(
        play.run_until(&mut Play, end, &mut play.slot()),
        RunOutcome::Reached(end)
    );
    assert_eq!(
        exact.run_until(
            &mut Inspect::trace(Silent, TableKind::Exact),
            end,
            &mut exact.slot()
        ),
        RunOutcome::Reached(end)
    );
    assert_eq!(&play.work_ram()[..2], &(residue | 1).to_be_bytes());
    assert_eq!(
        play.state_hash(&mut scratch, &mut cache).unwrap(),
        exact.state_hash(&mut scratch, &mut cache).unwrap()
    );
}

#[test]
fn psg_noise_sources_match_exact_with_sinks() {
    #[cfg(feature = "psg-coverage")]
    let mut total = [0; 7];
    for offset in 0..32 {
        let control = if offset % 2 == 0 { 0xe0 } else { 0xe7 };
        let mut rom = header();
        for _ in 0..offset {
            emit(&mut rom, &[0x4e71]);
        }
        for byte in [0xc1, 0x00, control, 0xf0] {
            write(&mut rom, 0xc0_0011, byte, false);
        }
        emit(&mut rom, &[0x60fe]);
        let mut exact = machine(Board::EARLY_NTSC, &rom, 1);
        let mut play = machine(Board::EARLY_NTSC, &rom, 2);
        let end = Time::md(220_001);
        let (mut va, mut vb) = (Video::default(), Video::default());
        let (mut pa, mut pb) = (Pcm::default(), Pcm::default());
        assert_eq!(
            exact.run_with_sinks(
                &mut Inspect::trace(Silent, TableKind::Exact),
                end,
                &mut exact.slot(),
                &mut va,
                &mut pa
            ),
            RunOutcome::Reached(end)
        );
        assert_eq!(
            play.run_with_sinks(&mut Play, end, &mut play.slot(), &mut vb, &mut pb),
            RunOutcome::Reached(end)
        );
        assert_eq!(pa, pb);
        assert_eq!(va, vb);
        assert_eq!(machine_hash(&mut exact), machine_hash(&mut play));
        #[cfg(feature = "psg-coverage")]
        {
            let hits = play.psg_path_counts();
            for (sum, n) in total.iter_mut().zip(hits) {
                *sum += n;
            }
        }
    }
    #[cfg(feature = "psg-coverage")]
    assert!(total.iter().all(|&count| count > 0), "{total:?}");
}

#[test]
fn psg_projection_rejects_ultrasonic_carriers_and_preserves_audible_tones() {
    // Use the canonical MD output level from md/audio-mix-profiles.md.
    // Subtract the idle YM2612 pedestal (top-opn2 header note 7; top-audio canonical level).
    // Express the PSG tolerances in filtered milli-levels before conversion.
    const IDLE_FM_PCM: i64 = 505;
    let psg_pcm = |milli_level: i64| milli_level * 2_588_593 / 720_000;
    let midpoint = psg_pcm(500);
    let low_plateau = psg_pcm(-3)..=psg_pcm(3);
    let high_plateau = psg_pcm(997)..=psg_pcm(1003);
    let ultrasonic_mean = psg_pcm(499)..=psg_pcm(501);
    for pal in [false, true] {
        for period in [0_u16, 1, 3, 254] {
            let mut rom = header();
            for byte in [0x80 | (period & 15), period >> 4, 0x90] {
                write(&mut rom, 0xc0_0011, byte, false);
            }
            emit(&mut rom, &[0x60fe]);
            let mut md = machine(
                Board {
                    pal,
                    ..Board::EARLY_NTSC
                },
                &rom,
                1,
            );
            let mut pcm = Pcm::default();
            let cut = Time::md(2_000_000);
            assert_eq!(
                md.run_with_sinks(
                    &mut Play,
                    cut,
                    &mut md.slot(),
                    &mut Video::default(),
                    &mut pcm
                ),
                RunOutcome::Reached(cut)
            );
            let samples: Vec<_> = pcm
                .0
                .iter()
                .skip(80)
                .map(|(_, [l, r])| {
                    assert_eq!(l, r);
                    i64::from(*l) - IDLE_FM_PCM
                })
                .collect();
            assert!(!samples.is_empty());
            if period == 254 {
                // A ~440 Hz tone retains both plateaus and crosses its
                // midpoint twice per cycle in the remaining ~10.7 ms.
                let crossings = samples
                    .windows(2)
                    .filter(|s| (s[0] > midpoint) != (s[1] > midpoint))
                    .count();
                assert!((8..=11).contains(&crossings), "{crossings}");
                assert!(
                    samples.iter().filter(|s| high_plateau.contains(s)).count() > samples.len() / 3
                );
                assert!(
                    samples.iter().filter(|s| low_plateau.contains(s)).count() > samples.len() / 3
                );
            } else {
                // crates/top-psg/src/lib.rs, tone period: the filtered carrier leaves
                // half the selected amplitude. Allow one milli-level of error.
                for sample in samples {
                    assert!(
                        ultrasonic_mean.contains(&sample),
                        "period {period}, PAL {pal}: PSG sample {sample}, expected {ultrasonic_mean:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn svp_clock_identity_restore_exact_and_strict() {
    use top_core::{SvpClockMultiplier as Clock, cartridge::Format};
    let mut rom = header();
    emit(&mut rom, &[0x60fe]);
    rom.resize(0x800, 0);
    rom[0x1c8..0x1ca].copy_from_slice(b"SV");
    let mut irom = [0; 2048];
    irom[0x7f8..0x7fa].copy_from_slice(&0xfc00_u16.to_be_bytes());
    // Synthetic NOP/branch loop entirely in IROM, with an idle 68000.
    irom[2..6].copy_from_slice(&[0x4c, 0, 0xfc, 0]);
    let open = |clock, strict, id| {
        System::load_image(
            Board::EARLY_NTSC,
            &rom,
            Format::Raw,
            Box::new([]),
            &irom,
            MdOptions {
                svp_clock_multiplier: clock,
                strict_video: strict,
                ..MdOptions::default()
            },
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap()
    };
    for clock in [
        Clock::Hardware,
        Clock::OneAndHalf,
        Clock::Double,
        Clock::Triple,
        Clock::Quadruple,
    ] {
        let mut md = open(clock, false, 1);
        let target = Time::md(10_001);
        assert_eq!(
            md.run_until(&mut Play, target, &mut md.slot()),
            RunOutcome::Reached(target)
        );
        let mut snapshot = md.slot();
        md.save(&mut snapshot).unwrap();
        let mut tools = md.file_tools(0).unwrap();
        let mut bytes = vec![0; tools.size_bound()];
        let used = md.save_file(&mut bytes, &mut tools).unwrap();
        bytes.truncate(used);
        let mut restored = open(clock, false, 2);
        restored.load_file(&bytes, &mut tools).unwrap();
        assert_eq!(machine_hash(&mut md), machine_hash(&mut restored));
        // Irregular cuts exercise every fractional phase, including rewind
        // to an in-process snapshot after speculative execution.
        let end = Time::md(12_347);
        md.run_until(&mut Play, end, &mut md.slot());
        let expected = machine_hash(&mut md);
        md.load(&mut snapshot).unwrap();
        for at in [10_002, 10_003, 10_007, 10_031, 11_001, end.edge] {
            restored.run_until(&mut Play, Time::md(at), &mut restored.slot());
        }
        md.run_until(&mut Play, end, &mut md.slot());
        assert_eq!(machine_hash(&mut md), expected);
        assert_eq!(machine_hash(&mut restored), expected);
        for other in [
            Clock::Hardware,
            Clock::OneAndHalf,
            Clock::Double,
            Clock::Triple,
            Clock::Quadruple,
        ] {
            if clock == other {
                continue;
            }
            let mut different = open(other, false, 3);
            assert_eq!(
                different.load(&mut snapshot),
                Err(top_core::StateError::Identity)
            );
            assert!(matches!(
                different.load_file(&bytes, &mut tools),
                Err(top_core::FileError::Identity(_))
            ));
            assert_eq!(different.cut(), Time::md(0));
        }
        if clock != Clock::Hardware {
            let mut exact = open(clock, false, 4);
            let mut reference = Inspect::trace(Silent, TableKind::Exact);
            assert!(
                matches!(exact.run_until(&mut reference, target, &mut exact.slot()),
                RunOutcome::DeviceStopped { cut, errors, .. } if cut == Time::md(0) && errors.iter().any(|(_, error)|
                    matches!(error, top_core::RenderError::DisabledHacks(bits) if bits.used(top_core::HackId::SvpClockMultiplier))))
            );
            assert_eq!(exact.cut(), Time::md(0));
        }
        let mut strict = open(clock, true, 5);
        let mut hardware = open(Clock::Hardware, true, 6);
        for system in [&mut strict, &mut hardware] {
            system.run_until(&mut Play, target, &mut system.slot());
        }
        assert_eq!(machine_hash(&mut strict), machine_hash(&mut hardware));
    }
}
