// SPDX-License-Identifier: MPL-2.0
//! `crates/top-content/src/disc/stream.rs` S7–S9. All program and media bytes are generated here.
extern crate std;
use super::super::{Boot, MdCd, Mode1Config, WordRamProfile};
use super::*;
use crate::{Inspect, Play, RunOutcome, Silent, TableKind, Time};
use alloc::{boxed::Box, vec::Vec};
use core::num::{NonZeroU32, NonZeroU64};
use top_bus::{CycleKind, Size};
use top_disc::CdSector;
use top_mcd::cdd::msf;
use top_time::DriveClock;

fn write(data: u16) -> CycleReq {
    CycleReq {
        kind: CycleKind::Write,
        size: Size::Word,
        data: u32::from(data),
        ..CycleReq::default()
    }
}
fn packet(op: u8, pos: u32) -> [u8; 10] {
    let mut tx = [0; 10];
    tx[0] = op;
    msf(&mut tx[2..8], pos);
    tx[9] = checksum(&tx);
    tx
}
fn media(sectors: u32, mut sample: impl FnMut(u32) -> [i16; 2]) -> CdMedia {
    let data = (0..150 + sectors)
        .map(|frame| {
            if frame < 150 {
                return CdSector {
                    raw: [0; 2352],
                    subcode: [0; 96],
                };
            }
            let sector = frame - 150;
            let mut raw = [0; 2352];
            for (i, pair) in raw.chunks_exact_mut(4).enumerate() {
                let [left, right] = sample(sector * 588 + u32::try_from(i).unwrap());
                pair[..2].copy_from_slice(&left.to_le_bytes());
                pair[2..].copy_from_slice(&right.to_le_bytes());
            }
            CdSector {
                raw,
                subcode: [0; 96],
            }
        })
        .collect::<Vec<_>>();
    CdMedia::new(
        alloc::vec![CdTrack {
            start: 0,
            index_one: 150,
            data: false
        }]
        .into_boxed_slice(),
        150 + sectors,
    )
    .unwrap()
    .with_sectors(data.into_boxed_slice())
    .unwrap()
}
fn power(toc: &CdMedia, pal: bool, phase: u64, boot: Boot, id: u64) -> crate::System<MdCd> {
    let board = crate::Board {
        pal,
        ..crate::Board::EARLY_NTSC
    };
    let rom = super::super::tests::loop_rom();
    let mut bios = super::super::bios::test_bios(board).bytes().to_vec();
    bios[..4].copy_from_slice(&0xff_0000u32.to_be_bytes());
    bios[4..8].copy_from_slice(&0x200u32.to_be_bytes());
    bios[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
    let bios = super::super::CdBios::new(
        bios.into_boxed_slice(),
        super::super::cd_region_from_board(board).unwrap(),
        super::super::CdModel::Model1,
        super::super::CdBiosStatus::Candidate,
    )
    .unwrap();
    let mut s = crate::System::power_on_attachment(
        Mode1Config {
            board,
            options: crate::MdOptions::default(),
            bios,
            toc: toc.clone(),
            phase: 0,
            drive_phase: phase,
            strict: false,
            word: WordRamProfile::default(),
        },
        crate::cartridge::Image::from_raw(if boot == Boot::Cartridge {
            rom.into_boxed_slice()
        } else {
            Box::default()
        }),
        Box::default(),
        &[],
        None,
        NonZeroU64::new(id).unwrap(),
        (
            boot,
            super::super::DiscSet::Cd(alloc::vec::Vec::new()),
            None,
        ),
    )
    .unwrap();
    s.machine.sys.md.set_audio_mix(top_audio::MdAudioMix {
        fm_percent: 0,
        psg_percent: 0,
        ..top_audio::MdAudioMix::VA3
    });
    s
}
/// Feed the PCM mixer tests through the same drive and fader as playback.
pub(in crate::mcd) fn constant_cdda(level: i16, id: u64) -> crate::System<MdCd> {
    let toc = media(2, |_| [level; 2]);
    let mut system = power(&toc, false, 0, Boot::Cartridge, id);
    system.machine.sys.expansion.island.c.cdd.acquiring(150, 80);
    system
}

#[derive(Default, Debug, Eq, PartialEq)]
struct Audio(Vec<(u64, [i16; 2])>);
impl crate::av::AudioSink for Audio {
    fn push(&mut self, b: crate::av::PcmBatch<'_>) {
        self.0.extend(
            b.frames
                .iter()
                .enumerate()
                .map(|(i, v)| (b.first + i as u64, *v)),
        );
    }
}
fn run<X: crate::Exec<Obs = Silent>>(
    s: &mut crate::System<MdCd>,
    exec: &mut X,
    edge: u64,
    audio: &mut Audio,
) {
    let cut = Time::drive(edge);
    assert_eq!(
        s.run_cd_with_sinks(exec, cut, &mut s.slot(), &mut (), audio),
        RunOutcome::Reached(cut)
    );
}
fn reload(s: &mut crate::System<MdCd>, fresh: crate::System<MdCd>) {
    let mut tools = s.cd_file_tools().unwrap();
    let mut bytes = alloc::vec![0; tools.size_bound()];
    let n = s.save_cd_file(&mut bytes, &mut tools).unwrap();
    *s = fresh;
    s.load_cd_file(&bytes[..n], &mut tools).unwrap();
}

/// An MD/drive coincidence may leave the MD cursor one tick past the change.
#[test]
fn cdda_publication_after_a_coincident_md_tick_keeps_exact_time() {
    let toc = media(2, |_| [0; 2]);
    for pal in [false, true] {
        let mut early = power(&toc, pal, 0, Boot::Cartridge, 1);
        let mut late = power(&toc, pal, 0, Boot::Cartridge, 2);
        let level = [12000, -23000];
        let drive = early.machine.sys.config.drive;
        let edge = drive.0.ratio().1;
        let at = drive.md_ceiling(edge);
        let (mut a, mut b) = (Audio::default(), Audio::default());
        // Settle power-on reset before injecting the level change.
        run(&mut early, &mut Play, edge, &mut a);
        run(&mut late, &mut Play, edge, &mut b);
        early.machine.sys.expansion.island.c.stream.held = level;
        early.machine.sys.md.change_cdda(edge, drive.0, level);
        // The second publishes the coincident drive change after the MD
        // cursor crosses it, as the exclusive composition resolver does.
        for (machine, audio) in [(&mut early, &mut a), (&mut late, &mut b)] {
            assert_eq!(
                machine.run_cd_with_sinks(
                    &mut Play,
                    Time::md(at + 1),
                    &mut machine.slot(),
                    &mut (),
                    audio
                ),
                RunOutcome::Reached(Time::md(at + 1))
            );
        }
        late.machine.sys.expansion.island.c.stream.held = level;
        late.machine.sys.md.change_cdda(edge, drive.0, level);
        // The FIR needs two publications, even if they have the same value.
        let second = edge + DriveClock::SAMPLE_EDGES;
        for (machine, audio) in [(&mut early, &mut a), (&mut late, &mut b)] {
            run(machine, &mut Play, second, audio);
            machine.machine.sys.md.change_cdda(second, drive.0, level);
        }
        let end = edge + DriveClock::SAMPLE_EDGES * 64;
        run(&mut early, &mut Play, end, &mut a);
        run(&mut late, &mut Play, end, &mut b);
        assert_eq!(a, b);
        assert!(a.0.iter().any(|(_, pair)| pair[0] > 0 && pair[1] < 0));
    }
}

/// No-move is consensus G/A; paused/mute follows G (`crates/top-mcd/src/cdd.rs` §6).
#[test]
fn track_jump_during_play_matches_exact_and_mutes() {
    let toc = media(3, |_| [12345, -23456]);
    let mut a = power(&toc, false, 0, Boot::Cartridge, 1);
    let mut b = power(&toc, false, 0, Boot::Cartridge, 2);
    let mut exact = Inspect::trace(Silent, TableKind::Exact);
    exact.steps = NonZeroU32::MIN;
    for s in [&mut a, &mut b] {
        s.machine.sys.expansion.island.c.cdd.acquiring(150, 80);
    }
    let mut aa = Audio::default();
    let mut bb = Audio::default();
    run(&mut a, &mut Play, 1000, &mut aa);
    run(&mut b, &mut exact, 1000, &mut bb);
    for s in [&mut a, &mut b] {
        let d = &mut s.machine.sys.expansion.island.c.cdd;
        d.seed_exchange(1100, Some(packet(10, 0)));
    }
    for edge in [1099, 1100, 1101, 2000] {
        run(&mut a, &mut Play, edge, &mut aa);
        run(&mut b, &mut exact, edge, &mut bb);
        assert_eq!(
            super::super::tests::digest(&mut a),
            super::super::tests::digest(&mut b)
        );
    }
    assert_eq!(aa, bb);
    assert_eq!(a.machine.sys.expansion.island.c.stream.held, [0; 2]);
    assert!(!a.machine.sys.expansion.island.c.cdd.audio);
}

#[test]
fn msu_md_seek_timing_and_mid_seek_file_match_exact() {
    let toc = media(3, |_| [1000; 2]);
    for boot in [Boot::Cartridge, Boot::Disc] {
        let build = |id| {
            let mut s = power(&toc, false, 0, boot, id);
            let d = &mut s.machine.sys.expansion.island.c.cdd;
            // First sector edge at 80, then the independent 75 Hz cadence.
            d.seed_command(&toc, packet(4, 151), Some(80)).unwrap();
            s
        };
        let mut a = build(1);
        let mut b = build(2);
        let mut exact = Inspect::trace(Silent, TableKind::Exact);
        exact.steps = NonZeroU32::MIN;
        let mut aa = Audio::default();
        let mut bb = Audio::default();
        // The former 11-sector profile would already be paused at the penultimate cut.
        for edge in [
            79,
            80,
            81,
            80 + 10 * PERIOD + 1,
            80 + 11 * PERIOD,
            80 + 11 * PERIOD + 1,
        ] {
            run(&mut a, &mut Play, edge, &mut aa);
            run(&mut b, &mut exact, edge, &mut bb);
            if boot == Boot::Cartridge {
                assert_eq!(
                    super::super::tests::digest(&mut a),
                    super::super::tests::digest(&mut b)
                );
            }
            let d = &a.machine.sys.expansion.island.c.cdd;
            assert_eq!(
                (d.state, d.pos),
                if edge > 80 + 11 * PERIOD {
                    (4, 151)
                } else {
                    (2, 150)
                }
            );
            if edge == 81 {
                assert_eq!(d.seek_left(), 11);
                reload(&mut a, build(3));
                assert_eq!(a.machine.sys.expansion.island.c.cdd.seek_left(), 11);
            }
        }
        assert_eq!(aa, bb);
    }
}

#[test]
fn def_is_stored_across_byte_lanes_without_changing_gain_or_audio() {
    let toc = media(2, |_| [12345, -23456]);
    let mut baseline = None;
    for def in 0..4 {
        let mut s = power(&toc, false, 0, Boot::Cartridge, 1);
        let d = &mut s.machine.sys.expansion.island.c.cdd;
        d.register(0x34, &write(0x4000 | def << 2 | 2), 0, false)
            .unwrap();
        assert_eq!(
            (d.deemphasis, d.gain_target, d.ssf),
            (u8::try_from(def).unwrap(), 1024, true)
        );
        let upper = CycleReq {
            size: Size::Byte,
            addr: 0xff_8034,
            data: 0x20,
            ..write(0)
        };
        d.register(0x34, &upper, 0, false).unwrap();
        assert_eq!(
            (d.deemphasis, d.gain_target),
            (u8::try_from(def).unwrap(), 512)
        );
        let lower = CycleReq {
            addr: 0xff_8035,
            data: u32::from(def << 2 | 2),
            ..upper
        };
        d.register(0x34, &lower, 0, false).unwrap();
        assert_eq!(
            (d.deemphasis, d.gain_target),
            (u8::try_from(def).unwrap(), 512)
        );
        d.register(0x34, &write(0x4000 | def << 2), 0, false)
            .unwrap();
        assert_eq!(
            d.register(0x34, &write(0x4010), 0, false),
            Err(Unknown::Fader)
        );
        assert_eq!(
            d.register(0x34, &write(0x4000), 0, true),
            Err(Unknown::Fader)
        );
        d.acquiring(150, 80);
        let mut out = Audio::default();
        run(&mut s, &mut Play, 10_000, &mut out);
        if let Some(ref expected) = baseline {
            assert_eq!(&out, expected);
        } else {
            baseline = Some(out);
        }
    }
}

#[test]
fn cdda_sector_pulse_fir_and_mid_interval_restore() {
    for (pal, phase) in [(false, 0), (true, 0), (false, 30_000)] {
        let toc = media(3, |i| if i < 588 { [12345, -23456] } else { [0; 2] });
        let build = |id| {
            let mut s = power(&toc, pal, phase, Boot::Cartridge, id);
            s.machine.sys.expansion.island.c.cdd.acquiring(150, 80);
            s
        };
        let mut a = build(1);
        let mut b = build(2);
        let mut exact = Inspect::trace(Silent, TableKind::Exact);
        exact.steps = NonZeroU32::MIN;
        let mut aa = Audio::default();
        let mut bb = Audio::default();
        for edge in [
            79,
            80,
            81,
            463,
            464,
            465,
            80 + PERIOD - 1,
            80 + PERIOD,
            80 + PERIOD + 1,
            80 + PERIOD + 900,
            80 + PERIOD + 64 * DriveClock::SAMPLE_EDGES,
        ] {
            run(&mut a, &mut Play, edge, &mut aa);
            run(&mut b, &mut exact, edge, &mut bb);
            assert_eq!(
                super::super::tests::digest(&mut a),
                super::super::tests::digest(&mut b)
            );
            if edge == 81 || edge == 465 || edge == 80 + PERIOD + 900 {
                reload(&mut a, build(3));
            }
        }
        assert_eq!(aa, bb);
        // A 588-pair pulse spans exactly 640 grid ticks. Q14 step
        // responses at either edge are complementary after the FIR delay.
        for (i, expected) in [
            (0, [0; 2]),
            (27, [-1257, 2388]),
            (28, [9316, -17701]),
            (60, [12345, -23456]),
            (640, [12345, -23456]),
            (667, [13602, -25844]),
            (668, [3029, -5755]),
            (700, [0; 2]),
        ] {
            assert_eq!(
                aa.0.iter().find(|(n, _)| *n == i).unwrap().1,
                expected,
                "pal={pal},phase={phase},sample={i}"
            );
        }
    }
}

#[test]
fn cdda_mid_fade_file_and_def_continue_like_exact() {
    let toc = media(3, |_| [30000, -30000]);
    let build = |id| {
        let mut s = power(&toc, false, 17, Boot::Cartridge, id);
        let c = &mut s.machine.sys.expansion.island.c;
        c.cdd.acquiring(150, 80);
        c.cdd.register(0x34, &write(0x3e0c), 0, false).unwrap();
        c.stream.fade = Some(384);
        s
    };
    let mut a = build(1);
    let mut b = build(2);
    let mut exact = Inspect::trace(Silent, TableKind::Exact);
    exact.steps = NonZeroU32::MIN;
    let mut aa = Audio::default();
    let mut bb = Audio::default();
    for edge in [81, 384, 385, 384 * 17 + 1, 384 * 32, 384 * 32 + 1, 384 * 34] {
        run(&mut a, &mut Play, edge, &mut aa);
        run(&mut b, &mut exact, edge, &mut bb);
        assert_eq!(
            super::super::tests::digest(&mut a),
            super::super::tests::digest(&mut b)
        );
        if edge == 384 * 17 + 1 {
            assert_eq!(a.machine.sys.expansion.island.c.stream.gain, 1007);
            reload(&mut a, build(3));
            assert_eq!(a.machine.sys.expansion.island.c.cdd.deemphasis, 3);
        }
    }
    assert_eq!(aa, bb);
    assert_eq!(a.machine.sys.expansion.island.c.stream.gain, 992);
    assert_eq!(a.machine.sys.expansion.island.c.stream.fade, None);
}

#[test]
fn cdda_high_tone_rejects_the_hold_image_in_the_audio_band() {
    use std::f64::consts::TAU;
    let tone = 16_000.0;
    #[allow(clippy::cast_possible_truncation)] // Generated signed PCM sine.
    let toc = media(7, |i| {
        let v = (20000.0 * (TAU * tone * f64::from(i) / 44100.0).sin()).round() as i16;
        [v, -v]
    });
    let mut s = power(&toc, false, 0, Boot::Cartridge, 1);
    s.machine.sys.expansion.island.c.cdd.acquiring(150, 80);
    let mut out = Audio::default();
    run(&mut s, &mut Play, 80 + 6 * PERIOD, &mut out);
    let amplitude = |frequency: f64| {
        let (mut re, mut im) = (0.0, 0.0);
        // Skip startup and integrate an integer number of both periods.
        for &(i, [v, _]) in &out.0[480..3840] {
            let angle = TAU * frequency * f64::from(u32::try_from(i).unwrap()) / 48000.0;
            re += f64::from(v) * angle.cos();
            im += f64::from(v) * angle.sin();
        }
        re.hypot(im)
    };
    let fundamental = amplitude(tone);
    // Native hold image 44.1k−16k=28.1k folds to 19.9k on the output grid.
    // The FIR must put the folded image at least 70 dB below the tone.
    let image = amplitude(19_900.0);
    assert!(fundamental > 1_000_000.0);
    assert!(
        image < fundamental * 0.000_316,
        "image={image},fundamental={fundamental}"
    );
}

#[test]
fn cdda_state_validation_rejects_mismatched_hold_and_cursor() {
    use top_state::Stateful;
    let toc = media(2, |_| [1000; 2]);
    let mut s = power(&toc, false, 0, Boot::Cartridge, 1);
    s.machine.sys.expansion.island.c.cdd.acquiring(150, 80);
    run(&mut s, &mut Play, 1000, &mut Audio::default());
    let image = <MdCd as crate::Composition>::scalar_seed(&s.machine.sys);
    let config = &s.machine.sys.config;
    assert!(super::super::CdMachine::validate(&image, config).is_ok());
    let mut bad = image;
    bad.board.cdda_input = top_audio::PcmInput::SILENT;
    assert!(super::super::CdMachine::validate(&bad, config).is_err());
    let mut bad = image;
    let _ = bad.board.cdda_input.sample(10_000, config.drive.0);
    assert!(super::super::CdMachine::validate(&bad, config).is_err());
}

fn res0_machine(toc: &CdMedia, pal: bool, nops: usize, id: u64) -> crate::System<MdCd> {
    use super::super::mode1_tests::move_b_imm;
    let mut s = power(toc, pal, 0, Boot::Cartridge, id);
    s.machine.sys.expansion.island.c.cdd.acquiring(150, 80);
    let mut program = [0x4e, 0x71].repeat(nops);
    move_b_imm(&mut program, 0, 0xff_8001);
    program.extend_from_slice(&[0x60, 0xfe]);
    let c = &mut s.machine.sys.expansion.island.c;
    assert!(c.ram.write(0, &[0, 7, 0xff, 0xf0, 0, 0, 0, 0x80]));
    assert!(c.ram.write(0x80, &program));
    c.gate.released = true;
    c.gate.requested = false;
    s
}

#[test]
fn asynchronous_res0_mute_before_a_grid_tick_preserves_the_cut_and_file() {
    use super::super::{cd, mode1_tests::Trace};
    use top_time::{DomainTimebase, Timebase};
    for (pal, hz) in [(false, 161_079_525), (true, 159_610_272)] {
        let toc = media(6, |_| [12345, -23456]);
        let mut baseline = res0_machine(&toc, pal, 0, 1);
        let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
        assert_eq!(
            baseline.run_until(&mut trace, cd(2000), &mut baseline.slot()),
            RunOutcome::Reached(cd(2000))
        );
        let base = trace
            .obs
            .1
            .iter()
            .find_map(|e| match e {
                top_bus::Event::Cycle {
                    addr: 0xff_8001,
                    kind: CycleKind::Write,
                    effect,
                    ..
                } => Some(*effect),
                _ => None,
            })
            .unwrap();
        let config = &baseline.machine.sys.config;
        let clocks = DomainTimebase::with_drive(config.epoch, config.drive);
        // Insert real 4-clock NOPs to put a RES0 between a grid tick and
        // the preceding drive edge. A forged bus cycle cannot be File-validated.
        let (nops, effect, index, tick) = (0..1000)
            .find_map(|n| {
                let edge = base + 16 * n;
                if edge < 1000 {
                    return None;
                }
                let ceiling = config.epoch.md_ceiling(edge);
                let index = (ceiling * 48000).div_ceil(hz);
                let tick = top_audio::grid_tick(index, hz);
                let drive = config.drive.align_up(clocks, cd(edge));
                (ceiling < tick && config.drive.md_ceiling(drive) > tick).then_some((
                    usize::try_from(n).unwrap(),
                    edge,
                    index,
                    tick,
                ))
            })
            .unwrap();
        // Reconstruct from the actual source edges through the mute,
        // independently of the scheduler's subdivisions.
        let mut filter = top_audio::CdResampler::SILENT;
        let mut source = 80;
        let mut expected = Vec::new();
        for n in 0..=index + 64 {
            let at = Time::md(top_audio::grid_tick(n, hz));
            if n == index {
                filter.push([0; 2]);
            } else if n < index && clocks.cmp(Time::drive(source), at).is_lt() {
                filter.push([12345, -23456]);
                source += DriveClock::SAMPLE_EDGES;
            }
            expected.push(filter.pull().map(|v| i16::try_from(v).unwrap()));
        }
        let build = |id| res0_machine(&toc, pal, nops, id);
        let mut a = build(2);
        let mut b = build(3);
        let mut exact = Inspect::trace(Silent, TableKind::Exact);
        exact.steps = NonZeroU32::MIN;
        let mut aa = Audio::default();
        let mut bb = Audio::default();
        let mut cuts = alloc::vec![
            cd(effect - 1),
            cd(effect),
            cd(effect + 1),
            Time::md(tick),
            Time::md(tick + 1),
            cd(effect + 500),
            Time::md(top_audio::grid_tick(index + 65, hz))
        ];
        cuts.sort_by(|a, b| clocks.cmp(*a, *b));
        cuts.dedup_by(|a, b| clocks.cmp(*a, *b).is_eq());
        for cut in cuts {
            assert_eq!(
                a.run_cd_with_sinks(&mut Play, cut, &mut a.slot(), &mut (), &mut aa),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                b.run_cd_with_sinks(&mut exact, cut, &mut b.slot(), &mut (), &mut bb),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                super::super::tests::digest(&mut a),
                super::super::tests::digest(&mut b)
            );
            reload(&mut a, build(4));
        }
        assert_eq!(aa, bb);
        assert_eq!(a.machine.sys.expansion.island.c.stream.held, [0; 2]);
        assert_eq!(
            aa.0.iter().map(|(_, pair)| *pair).collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn host_open_mutes_at_an_md_cut_without_advancing_to_the_next_drive_edge() {
    let toc = media(2, |_| [12345, -23456]);
    let build = |id| {
        let mut s = power(&toc, false, 0, Boot::Disc, id);
        s.machine.sys.expansion.island.c.cdd.acquiring(150, 80);
        s
    };
    let mut play = build(1);
    let mut exact = build(2);
    let mut inspect = Inspect::trace(Silent, TableKind::Exact);
    inspect.steps = NonZeroU32::MIN;
    let (mut aa, mut bb) = (Audio::default(), Audio::default());
    run(&mut play, &mut Play, 81, &mut aa);
    run(&mut exact, &mut inspect, 81, &mut bb);
    assert_ne!(play.machine.sys.expansion.island.c.stream.held, [0; 2]);
    let at = Time::md(play.machine.sys.config.drive.md_ceiling(81) + 1);
    assert_eq!(
        play.run_until(&mut Play, at, &mut play.slot()),
        RunOutcome::Reached(at)
    );
    assert_eq!(
        exact.run_until(&mut inspect, at, &mut exact.slot()),
        RunOutcome::Reached(at)
    );
    play.set_cd_tray(at, true).unwrap();
    exact.set_cd_tray(at, true).unwrap();
    assert_eq!(play.machine.sys.expansion.island.c.stream.held, [0; 2]);
    let saved = super::super::tests::digest(&mut play);
    reload(&mut play, build(3));
    assert_eq!(super::super::tests::digest(&mut play), saved);
    run(&mut play, &mut Play, 2000, &mut aa);
    run(&mut exact, &mut inspect, 2000, &mut bb);
    assert_eq!(
        play.machine.sys.expansion.island.c.stream.held,
        exact.machine.sys.expansion.island.c.stream.held
    );
    assert_eq!(
        play.machine.sys.expansion.island.c.cdd.state,
        exact.machine.sys.expansion.island.c.cdd.state
    );
    assert_eq!(aa, bb);
}
