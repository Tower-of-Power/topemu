// SPDX-License-Identifier: MPL-2.0
//! `crates/top-content/src/disc/stream.rs` S7–S9. All program and media bytes are generated here.
extern crate std;
use super::super::{Boot, MdCd, Mode1Config, WordRamProfile};
use super::*;
use crate::{Inspect, Play, RunOutcome, Silent, TableKind, Time};
use alloc::{boxed::Box, vec::Vec};
use core::num::{NonZeroU32, NonZeroU64};
use top_bus::{CycleKind, Size};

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
        early.machine.sys.c.stream.held = level;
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
        late.machine.sys.c.stream.held = level;
        late.machine.sys.md.change_cdda(edge, drive.0, level);
        let end = edge + DriveClock::SAMPLE_EDGES * 3;
        run(&mut early, &mut Play, end, &mut a);
        run(&mut late, &mut Play, end, &mut b);
        assert_eq!(a, b);
        assert!(a.0.iter().any(|(_, pair)| pair[0] > 0 && pair[1] < 0));
    }
}

/// No-move is consensus G/A; paused/mute follows G (`crates/top-core/src/mcd/cdd.rs` §6).
#[test]
fn track_jump_pauses_without_moving_and_strict_keeps_its_stop() {
    let toc = media(3, |_| [12345, -23456]);
    for state in [0, 1, 2, 3, 4] {
        let mut d = Cdd::power(&toc);
        (d.state, d.pos, d.audio, d.seek_left) = (state, 151, true, 7);
        d.tx = packet(10, 0);
        d.register(0x4a, &write(u16::from(d.tx[9])), 0, false)
            .unwrap();
        (d.hock, d.next) = (true, Some(80));
        d.sector = None;
        d.tick(&toc).unwrap();
        assert_eq!((d.state, d.pos, d.audio, d.seek_left), (4, 151, false, 0));
        assert_eq!((d.packet[0], d.packet[9]), (4, checksum(&d.packet)));
        let mut strict = Cdd::power(&toc);
        strict.tx = packet(10, 0);
        assert_eq!(strict.register(0x4a, &write(0), 0, true), Err(Unknown::Cdd));
    }
    let mut a = power(&toc, false, 0, Boot::Cartridge, 1);
    let mut b = power(&toc, false, 0, Boot::Cartridge, 2);
    let mut exact = Inspect::trace(Silent, TableKind::Exact);
    exact.steps = NonZeroU32::MIN;
    for s in [&mut a, &mut b] {
        s.machine.sys.c.cdd.acquiring(150, 80);
    }
    let mut aa = Audio::default();
    let mut bb = Audio::default();
    run(&mut a, &mut Play, 1000, &mut aa);
    run(&mut b, &mut exact, 1000, &mut bb);
    for s in [&mut a, &mut b] {
        let d = &mut s.machine.sys.c.cdd;
        d.tx = packet(10, 0);
        (d.hock, d.next, d.sending) = (true, Some(1100), true);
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
    assert_eq!(a.machine.sys.c.stream.held, [0; 2]);
    assert!(!a.machine.sys.c.cdd.audio);
}

/// prior discussion: adopted admission policy, not a measured mechanism boundary.
#[test]
fn track_jump_keeps_an_open_tray_and_preserves_no_disc_reply_payload() {
    let disc = media(3, |_| [1000; 2]);
    let empty = CdMedia::default();
    for (toc, state, expected) in [
        (&disc, 5, 5),
        (&empty, 5, 5),
        (&empty, 11, 11),
        (&empty, 0, 11),
    ] {
        let mut d = Cdd::power(toc);
        (d.state, d.pos, d.seek_left) = (state, 151, 0);
        d.packet = [11, 3, 1, 2, 3, 4, 5, 6, 7, 0];
        let payload = d.packet[1..9].to_vec();
        d.tx = packet(0xa, 0);
        d.register(0x4a, &write(u16::from(d.tx[9])), 0, false)
            .unwrap();
        (d.hock, d.next, d.sector) = (true, Some(80), None);
        d.tick(toc).unwrap();
        assert_eq!(
            (d.state, d.pos, d.packet[0], d.audio),
            (expected, 151, expected, false)
        );
        assert_eq!(d.packet[9], checksum(&d.packet));
        if expected == 11 {
            assert_eq!(d.packet[1..9], payload);
        }
        let read = CycleReq::default();
        assert_ne!(d.register(0x36, &read, 0, false).unwrap() & 0x100, 0);
    }
}

/// The latency curve is single-source G (`crates/top-core/src/mcd/cdd.rs` §4.1), shared by MSU-MD.
#[test]
fn seek_latency_vectors_count_report_periods_in_both_directions() {
    let toc = CdMedia::new(
        alloc::vec![CdTrack {
            start: 0,
            index_one: 150,
            data: true
        }]
        .into_boxed_slice(),
        449_999,
    )
    .unwrap();
    for (from, to, reports) in [
        (150, 150, 12),
        (150, 151, 12),
        (150, 2400, 13),
        (150, 270_150, 132),
        (270_150, 150, 132),
        (150, 449_998, 211),
    ] {
        for (op, after) in [(3, 1), (4, 4)] {
            let mut d = Cdd::power(&toc);
            d.pos = from;
            d.tx = packet(op, to);
            d.command(&toc).unwrap();
            assert_eq!(d.seek_left, reports);
            for i in 1..=reports {
                d.sector = Some(u64::from(i) * PERIOD);
                d.tick(&toc).unwrap();
                assert_eq!(d.state, if i == reports { after } else { 2 });
                assert_eq!(d.pos, if i == reports { to } else { from });
            }
        }
    }
}

#[test]
fn msu_md_seek_timing_and_mid_seek_file_match_exact() {
    let toc = media(3, |_| [1000; 2]);
    for boot in [Boot::Cartridge, Boot::Disc] {
        let build = |id| {
            let mut s = power(&toc, false, 0, boot, id);
            let d = &mut s.machine.sys.c.cdd;
            d.tx = packet(4, 151);
            d.command(&toc).unwrap();
            // First sector edge at 80, then the independent 75 Hz cadence.
            d.sector = Some(80);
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
            let d = &a.machine.sys.c.cdd;
            assert_eq!(
                (d.state, d.pos),
                if edge > 80 + 11 * PERIOD {
                    (4, 151)
                } else {
                    (2, 150)
                }
            );
            if edge == 81 {
                assert_eq!(d.seek_left, 11);
                reload(&mut a, build(3));
                assert_eq!(a.machine.sys.c.cdd.seek_left, 11);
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
        let d = &mut s.machine.sys.c.cdd;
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
fn cdda_sector_pulse_box_weights_and_mid_interval_restore() {
    for (pal, phase, first, last) in [
        (false, 0, [9544, -18136], [2801, -5323]),
        (true, 0, [9545, -18137], [2802, -5325]),
        (false, 30_000, [9522, -18094], [2823, -5365]),
    ] {
        let toc = media(3, |i| if i < 588 { [12345, -23456] } else { [0; 2] });
        let build = |id| {
            let mut s = power(&toc, pal, phase, Boot::Cartridge, id);
            s.machine.sys.c.cdd.acquiring(150, 80);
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
        ] {
            run(&mut a, &mut Play, edge, &mut aa);
            run(&mut b, &mut exact, edge, &mut bb);
            assert_eq!(
                super::super::tests::digest(&mut a),
                super::super::tests::digest(&mut b)
            );
            if edge == 81 || edge == 465 {
                reload(&mut a, build(3));
            }
        }
        assert_eq!(aa, bb);
        // Hand-computed overlap of [80,80+225792) drive edges with the
        // 48 kHz boxes floor(n*MD_Hz/48000); negative division rounds down.
        for (i, expected) in [
            (0, [0; 2]),
            (1, first),
            (2, [12345, -23456]),
            (640, [12345, -23456]),
            (641, last),
            (642, [0; 2]),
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
        let c = &mut s.machine.sys.c;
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
            assert_eq!(a.machine.sys.c.stream.gain, 1007);
            reload(&mut a, build(3));
            assert_eq!(a.machine.sys.c.cdd.deemphasis, 3);
        }
    }
    assert_eq!(aa, bb);
    assert_eq!(a.machine.sys.c.stream.gain, 992);
    assert_eq!(a.machine.sys.c.stream.fade, None);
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
    s.machine.sys.c.cdd.acquiring(150, 80);
    let mut out = Audio::default();
    run(&mut s, &mut Play, 80 + 6 * PERIOD, &mut out);
    let amplitude = |frequency: f64| {
        let (mut re, mut im) = (0.0, 0.0);
        for &(i, [v, _]) in &out.0[20..] {
            let angle = TAU * frequency * f64::from(u32::try_from(i).unwrap()) / 48000.0;
            re += f64::from(v) * angle.cos();
            im += f64::from(v) * angle.sin();
        }
        re.hypot(im)
    };
    let fundamental = amplitude(tone);
    // Native hold image 44.1k−16k=28.1k folds to 19.9k on the output grid.
    // Box integration leaves <40% of the fundamental; point sampling is ~57%.
    let image = amplitude(19_900.0);
    assert!(fundamental > 1_000_000.0);
    assert!(
        image < fundamental * 0.4,
        "image={image},fundamental={fundamental}"
    );
}

#[test]
fn pregap_relative_countdown_uses_timeline_for_stored_and_virtual_gaps() {
    // Storage provenance is irrelevant to the normalized timeline: two
    // INDEX 00 intervals, one per storage case from `crates/top-content/src/disc/stream.rs` S7.
    let toc = CdMedia::new(
        alloc::vec![
            CdTrack {
                start: 0,
                index_one: 150,
                data: true
            },
            CdTrack {
                start: 200,
                index_one: 350,
                data: false
            },
            CdTrack {
                start: 400,
                index_one: 550,
                data: false
            },
        ]
        .into_boxed_slice(),
        600,
    )
    .unwrap();
    for start in [200, 400] {
        let mut d = Cdd::power(&toc);
        (d.state, d.format) = (4, 1);
        for (position, expected) in [
            (start, [0, 0, 0, 2, 0, 0]),
            (start + 149, [0, 0, 0, 0, 0, 1]),
            (start + 150, [0; 6]),
            (start + 151, [0, 0, 0, 0, 0, 1]),
        ] {
            d.pos = position;
            d.report(&toc).unwrap();
            assert_eq!(d.packet[2..8], expected);
        }
    }
}

#[test]
fn cdda_state_validation_rejects_mismatched_hold_and_cursor() {
    use top_state::Stateful;
    let toc = media(2, |_| [1000; 2]);
    let mut s = power(&toc, false, 0, Boot::Cartridge, 1);
    s.machine.sys.c.cdd.acquiring(150, 80);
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
    s.machine.sys.c.cdd.acquiring(150, 80);
    let mut program = [0x4e, 0x71].repeat(nops);
    move_b_imm(&mut program, 0, 0xff_8001);
    program.extend_from_slice(&[0x60, 0xfe]);
    let c = &mut s.machine.sys.c;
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
    for (pal, hz, common) in [
        (false, 161_079_525, 4928u64),
        (true, 159_610_272, 2_756_250_000),
    ] {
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
        let (cn, cdn) = config.epoch.ratio();
        let (dn, dd) = config.drive.0.ratio();
        let previous = top_audio::grid_tick(index - 1, hz);
        let start = (u128::from(previous) * u128::from(common))
            .max(80 * u128::from(dn) * u128::from(common / dd));
        let active = u128::from(effect) * u128::from(cn) * u128::from(common / cdn) - start;
        let duration = u128::from(tick - previous) * u128::from(common);
        let expected = [12345i128, -23456].map(|v| {
            i16::try_from(
                (v * i128::try_from(active).unwrap()).div_euclid(i128::try_from(duration).unwrap()),
            )
            .unwrap()
        });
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
            cd(effect + 500)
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
        assert_eq!(a.machine.sys.c.stream.held, [0; 2]);
        assert_eq!(aa.0.iter().find(|(i, _)| *i == index).unwrap().1, expected);
    }
}

#[test]
fn host_open_mutes_at_an_md_cut_without_advancing_to_the_next_drive_edge() {
    let toc = media(2, |_| [12345, -23456]);
    let build = |id| {
        let mut s = power(&toc, false, 0, Boot::Disc, id);
        s.machine.sys.c.cdd.acquiring(150, 80);
        s
    };
    let mut play = build(1);
    let mut exact = build(2);
    let mut inspect = Inspect::trace(Silent, TableKind::Exact);
    inspect.steps = NonZeroU32::MIN;
    let (mut aa, mut bb) = (Audio::default(), Audio::default());
    run(&mut play, &mut Play, 81, &mut aa);
    run(&mut exact, &mut inspect, 81, &mut bb);
    assert_ne!(play.machine.sys.c.stream.held, [0; 2]);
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
    assert_eq!(play.machine.sys.c.stream.held, [0; 2]);
    let saved = super::super::tests::digest(&mut play);
    reload(&mut play, build(3));
    assert_eq!(super::super::tests::digest(&mut play), saved);
    run(&mut play, &mut Play, 2000, &mut aa);
    run(&mut exact, &mut inspect, 2000, &mut bb);
    assert_eq!(
        play.machine.sys.c.stream.held,
        exact.machine.sys.c.stream.held
    );
    assert_eq!(play.machine.sys.c.cdd.state, exact.machine.sys.c.cdd.state);
    assert_eq!(aa, bb);
}
