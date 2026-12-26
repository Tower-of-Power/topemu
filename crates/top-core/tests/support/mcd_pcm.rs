// SPDX-License-Identifier: MPL-2.0
//! M1c integration gates, `crates/top-core/src/mcd/pcm.rs` C9. All wave/program bytes are synthetic.
extern crate std;
use super::*;
use crate::{Inspect, Play, RunOutcome, Silent};
use alloc::vec::Vec;
use top_bus::{CycleKind, SampleAt, Size};

fn power(pal: bool, id: u64) -> System<MdCd> {
    power_phase(pal, 0, id)
}
fn power_phase(pal: bool, phase: u64, id: u64) -> System<MdCd> {
    let mut system = System::power_on_cd(
        Board {
            pal,
            ..Board::EARLY_NTSC
        },
        tests::loop_rom().into_boxed_slice(),
        phase,
        false,
        NonZeroU64::new(id).unwrap(),
    )
    .unwrap();
    system.machine.sys.md.set_audio_mix(top_audio::MdAudioMix {
        fm_percent: 0,
        psg_percent: 0,
        ..top_audio::MdAudioMix::VA3
    });
    system
}
fn request(a: u32, data: u8, write: bool) -> CycleReq {
    CycleReq {
        master: sub::SUB,
        addr: 0xff_0001 + 2 * a,
        data: u32::from(data),
        size: Size::Byte,
        kind: if write {
            CycleKind::Write
        } else {
            CycleKind::Read
        },
        ..CycleReq::default()
    }
}
fn write(s: &mut System<MdCd>, a: u32, b: u8, edge: u64) {
    let c = &mut s.machine.sys.expansion.island.c;
    c.pcm
        .access(&request(a, b, true), edge, false, 0, &mut c.wave)
        .unwrap();
}
fn voice(s: &mut System<MdCd>, n: u8, b: u8, env: u8, pan: u8, fd: u16, edge: u64) {
    assert!(
        s.machine
            .sys
            .expansion
            .island
            .c
            .wave
            .set(usize::from(n) * 256, b)
    );
    write(s, 7, 0xc0 | n, edge);
    write(s, 0, env, edge);
    write(s, 1, pan, edge);
    write(s, 2, fd.to_le_bytes()[0], edge);
    write(s, 3, fd.to_le_bytes()[1], edge);
    write(s, 6, n, edge);
}
fn run(s: &mut System<MdCd>, edge: u64) {
    assert_eq!(
        s.run_until(&mut Play, cd(edge), &mut s.slot()),
        RunOutcome::Reached(cd(edge))
    );
}
fn pair(a: &mut System<MdCd>, b: &mut System<MdCd>, exact: &mut Inspect<Silent>, edge: u64) {
    run(a, edge);
    assert_eq!(
        b.run_until(exact, cd(edge), &mut b.slot()),
        RunOutcome::Reached(cd(edge))
    );
    assert_eq!(tests::digest(a), tests::digest(b));
}
fn inject(s: &mut System<MdCd>, req: CycleReq, edge: u64) {
    let req = CycleReq {
        request: cd(edge.saturating_sub(16)),
        ..req
    };
    s.machine.sys.expansion.island.c.cycle = Transaction::posted(req);
    assert!(s.machine.sys.expansion.island.c.cycle.grant(
        0,
        Timing {
            grant: edge.saturating_sub(16),
            sample: SampleAt::None,
            effect: Some(edge),
            end: Some(edge)
        },
        4
    ));
}
#[derive(Default, Debug, PartialEq, Eq)]
struct Audio(Vec<(u64, [i16; 2])>);
impl crate::av::AudioSink for Audio {
    fn push(&mut self, b: crate::av::PcmBatch<'_>) {
        self.0.extend(
            b.frames
                .iter()
                .enumerate()
                .map(|(i, f)| (b.first + u64::try_from(i).unwrap(), *f)),
        );
    }
}

#[test]
fn r1_r11_real_frames_and_exclusive_cut_gate() {
    for pal in [false, true] {
        for (byte, env, pan, expected) in [
            (0x81, 31, 1, [0, 0]),
            (1, 31, 1, [-1, 0]),
            (0xfe, 255, 0xf0, [0, 15060]),
            (0x7e, 255, 15, [-15061, 0]),
            (0, 255, 255, [0, 0]),
            (0x80, 255, 255, [0, 0]),
        ] {
            for n in [0, 7] {
                let mut a = power(pal, 1);
                let mut b = power(pal, 2);
                for s in [&mut a, &mut b] {
                    run(s, 1);
                    voice(s, n, byte, env, pan, 0x800, 4);
                    write(s, 8, 255 ^ (1 << n), 4);
                }
                let mut exact = Inspect::trace(Silent, TableKind::Exact);
                exact.steps = NonZeroU32::MIN;
                for cut in [4, 1535, 1536, 1537, 3072, 3073] {
                    run(&mut a, cut);
                    assert_eq!(
                        b.run_until(&mut exact, cd(cut), &mut b.slot()),
                        RunOutcome::Reached(cd(cut))
                    );
                    assert_eq!(tests::digest(&mut a), tests::digest(&mut b));
                    if (1537..=3072).contains(&cut) {
                        assert_eq!(a.machine.sys.expansion.island.c.pcm.held, expected);
                    }
                }
            }
        }
        let mut s = power(pal, 3);
        run(&mut s, 1);
        for n in 0..8 {
            voice(&mut s, n, 0xfe, 255, 255, 0, 4);
        }
        write(&mut s, 8, 0, 4);
        run(&mut s, 1537);
        assert_eq!(s.machine.sys.expansion.island.c.pcm.held, [32767; 2]);
    }
}

#[test]
fn r5_same_edge_parameter_write_is_after_frame_sample() {
    for edge in [1532, 1535, 1536] {
        let mut a = power(false, 1);
        let mut b = power(false, 2);
        for s in [&mut a, &mut b] {
            run(s, 1);
            voice(s, 0, 0xfe, 0, 255, 0, 0);
            write(s, 8, 254, 0);
            if edge != 1535 {
                inject(s, request(0, 255, true), edge);
            }
        }
        let mut exact = Inspect::trace(Silent, TableKind::Exact);
        exact.steps = NonZeroU32::MIN;
        pair(&mut a, &mut b, &mut exact, 1536);
        if edge == 1535 {
            for s in [&mut a, &mut b] {
                write(s, 0, 255, 1535);
            }
        }
        pair(&mut a, &mut b, &mut exact, 1537);
        assert_eq!(
            a.machine.sys.expansion.island.c.pcm.held,
            if edge == 1536 { [0; 2] } else { [15060; 2] }
        );
        pair(&mut a, &mut b, &mut exact, 3073);
        assert_eq!(a.machine.sys.expansion.island.c.pcm.held, [15060; 2]);
    }
}

/// Reset scope and PAN use the single-source (G) profile, `crates/top-core/src/mcd/pcm.rs` C4/U-0220.
#[test]
fn r6_res0_clears_live_pcm_sres_and_front_reset_retain_it() {
    let mut a = power(false, 1);
    let mut b = power(false, 2);
    for s in [&mut a, &mut b] {
        run(s, 1);
        voice(s, 0, 0xfe, 255, 255, 0, 0);
        write(s, 8, 254, 0);
    }
    let mut exact = Inspect::trace(Silent, TableKind::Exact);
    exact.steps = NonZeroU32::MIN;
    pair(&mut a, &mut b, &mut exact, 1537);
    let wave_before = a.machine.sys.expansion.island.c.wave.bytes().to_vec();
    let before = top_state::scalar_hash(*b"test", *b"PCM ", &a.machine.sys.expansion.island.c.pcm);
    for s in [&mut a, &mut b] {
        s.machine
            .sys
            .expansion
            .island
            .c
            .gate
            .register(
                Port::Main,
                0,
                &CycleReq {
                    size: Size::Word,
                    kind: CycleKind::Write,
                    data: 0,
                    ..CycleReq::default()
                },
                1540,
            )
            .unwrap();
        s.submit_reset(Time::md(6000), true).unwrap();
    }
    pair(&mut a, &mut b, &mut exact, 2000);
    assert_eq!(
        before,
        top_state::scalar_hash(*b"test", *b"PCM ", &a.machine.sys.expansion.island.c.pcm)
    );
    for s in [&mut a, &mut b] {
        assert_eq!(s.machine.sys.expansion.island.c.wave.bytes(), wave_before);
        inject(
            s,
            CycleReq {
                addr: 0xff_8001,
                ..request(0, 0, true)
            },
            2000,
        );
    }
    pair(&mut a, &mut b, &mut exact, 2001);
    assert_eq!(a.machine.sys.expansion.island.c.pcm.held, [0; 2]);
    assert_eq!(a.machine.sys.expansion.island.c.pcm.bank, 0);
    assert!(
        a.machine
            .sys
            .expansion
            .island
            .c
            .wave
            .bytes()
            .iter()
            .all(|v| *v == 0)
    );
    pair(&mut a, &mut b, &mut exact, 3073);
    assert_eq!(a.machine.sys.expansion.island.c.pcm.held, [0; 2]);
}

#[test]
fn r8_strict_accesses_replay_before_effect() {
    for case in 0..7 {
        let setup = |strict| {
            let mut s = power(false, 1);
            run(&mut s, 1);
            if case == 2 || case == 3 {
                write(&mut s, 7, 128, 0);
            }
            let program: &[u8] = match case {
                0 => &[0x10, 0x39, 0, 0xff, 0x20, 1],
                1 => &[0x13, 0xfc, 0, 0x44, 0, 0xff, 0x20, 1],
                2 => &[0x23, 0xfc, 0, 0x33, 0, 0x44, 0, 0xff, 0x20, 0],
                3 | 6 => &[
                    0x13, 0xfc, 0, 0x33, 0, 0xff, 0, 1, 0x13, 0xfc, 0, 0x44, 0, 0xff, 0, 1,
                ],
                4 => &[0x10, 0x39, 0, 0xff, 0, 0],
                _ => &[0x30, 0x39, 0, 0xff, 0, 0],
            };
            let c = &mut s.machine.sys.expansion.island.c;
            assert!(c.ram.write(0, &[0, 7, 0xff, 0xf0, 0, 0, 0, 0x80]));
            assert!(c.ram.write(0x80, program));
            assert!(c.ram.write(0x80 + program.len(), &[0x60, 0xfe]));
            c.gate.released = true;
            c.gate.requested = false;
            s.machine.sys.config.strict = strict;
            s
        };
        let mut s = setup(true);
        let original = tests::digest(&mut s);
        let mut slot = s.slot();
        s.save(&mut slot).unwrap();
        let mut exact = Inspect::trace(Silent, TableKind::Exact);
        let outcome = s.run_until(&mut exact, cd(5000), &mut s.slot());
        let RunOutcome::UnknownHardware { cut, evidence } = outcome else {
            panic!("case {case}: {outcome:?}")
        };
        assert_eq!(evidence, Unknown::PcmWave.evidence());
        assert_eq!(s.cut(), cut);
        assert_eq!(
            s.machine.sys.expansion.island.c.wave.bytes()[0],
            if case == 2 { 0x33 } else { 0 }
        );
        let stopped = tests::digest(&mut s);
        s.load(&mut slot).unwrap();
        assert_eq!(tests::digest(&mut s), original);
        assert!(
            matches!(s.run_until(&mut Play,cd(5000),&mut s.slot()),RunOutcome::UnknownHardware{cut:again,..} if again == cut)
        );
        assert_eq!(tests::digest(&mut s), stopped);
        let mut playable = setup(false);
        run(&mut playable, 5000);
        if case == 2 {
            assert_eq!(
                &playable.machine.sys.expansion.island.c.wave.bytes()[..2],
                &[0x33, 0x44]
            );
        }
    }
}

/// Bank capture at each beat is single-source (G), `crates/top-core/src/mcd/pcm.rs` C5.
#[test]
fn r9_dma_captures_bank_at_each_effect_while_other_bank_plays() {
    let mut a = power(false, 1);
    let mut b = power(false, 2);
    for s in [&mut a, &mut b] {
        run(s, 1);
        voice(s, 0, 0xfe, 255, 255, 0, 4);
        write(s, 8, 254, 4);
        write(s, 7, 0x83, 4);
        let c = &mut s.machine.sys.expansion.island.c;
        assert!(c.buffer.write(0, &[0x11, 0x22, 0x33]));
        for (offset, data) in [
            (4, 0x401),
            (10, 0),
            (6, 0x42),
            (6, 2),
            (6, 0),
            (6, 0),
            (6, 0),
            (6, 1),
        ] {
            c.cdc
                .register(
                    Port::Sub,
                    offset,
                    &CycleReq {
                        size: Size::Word,
                        kind: CycleKind::Write,
                        data,
                        ..CycleReq::default()
                    },
                    4,
                    false,
                )
                .unwrap();
        }
    }
    let mut exact = Inspect::trace(Silent, TableKind::Exact);
    exact.steps = NonZeroU32::MIN;
    for edge in [
        5, 87, 88, 89, 92, 93, 100, 101, 167, 168, 169, 172, 173, 252, 253, 1536, 1537,
    ] {
        run(&mut a, edge);
        assert_eq!(
            b.run_until(&mut exact, cd(edge), &mut b.slot()),
            RunOutcome::Reached(cd(edge))
        );
        assert_eq!(tests::digest(&mut a), tests::digest(&mut b));
        if edge == 93 {
            for s in [&mut a, &mut b] {
                // First effect = 88; destination-4 beats are 80 edges apart.
                inject(s, request(7, 0x84, true), 168);
            }
        }
    }
    assert_eq!(a.machine.sys.expansion.island.c.wave.bytes()[0x3000], 0x11);
    assert_eq!(
        &a.machine.sys.expansion.island.c.wave.bytes()[0x4001..0x4003],
        &[0x22, 0x33]
    );
    assert_eq!(a.machine.sys.expansion.island.c.pcm.held, [15060; 2]);
}

#[test]
fn r10_r11_pulse_box_weights_and_mid_interval_file_reload() {
    // These are C7's integer-duration boxes, computed by hand from frame
    // edges 1536/3072 and floor(n*MD_Hz/48000), not point samples.
    for (pal, phase, table) in [
        (false, 0, [0, 7909, 14295, 0]),
        (true, 0, [0, 7911, 14296, 0]),
        (false, 551, [0, 7895, 14309, 0]),
        (true, 1_000_000, [0, 7908, 14299, 0]),
    ] {
        let setup = |id| {
            let mut s = power_phase(pal, phase, id);
            run(&mut s, 1);
            voice(&mut s, 0, 0xfe, 255, 255, 0x800, 4);
            write(&mut s, 8, 254, 4);
            s
        };
        let mut a = setup(1);
        let mut b = setup(2);
        let mut aa = Audio::default();
        let mut bb = Audio::default();
        let mut exact = Inspect::trace(Silent, TableKind::Exact);
        exact.steps = NonZeroU32::MIN;
        let mut cuts: Vec<u64> = (2..3400).step_by(73).collect();
        cuts.extend([1535, 1536, 1537, 1700, 3071, 3072, 3073, 3090, 5000]);
        cuts.sort_unstable();
        cuts.dedup();
        for edge in cuts {
            let cut = cd(edge);
            assert_eq!(
                a.run_cd_with_sinks(&mut Play, cut, &mut a.slot(), &mut (), &mut aa),
                RunOutcome::Reached(cut)
            );
            assert_eq!(
                b.run_cd_with_sinks(&mut exact, cut, &mut b.slot(), &mut (), &mut bb),
                RunOutcome::Reached(cut)
            );
            assert_eq!(tests::digest(&mut a), tests::digest(&mut b));
            if edge == 1700 || edge == 3090 {
                let mut tools = a.cd_file_tools().unwrap();
                let mut bytes = alloc::vec![0;tools.size_bound()];
                let n = a.save_cd_file(&mut bytes, &mut tools).unwrap();
                a = power_phase(pal, phase, 3);
                a.load_cd_file(&bytes[..n], &mut tools).unwrap();
                assert_eq!(tests::digest(&mut a), tests::digest(&mut b));
            }
        }
        assert_eq!(aa, bb);
        for (index, expected) in (1u64..).zip(table) {
            assert_eq!(
                aa.0.iter().find(|(i, _)| *i == index).unwrap().1,
                [expected; 2],
                "pal={pal},index={index}"
            );
        }
    }
}

#[test]
fn state_validation_rejects_bad_pcm_continuations() {
    let mut s = power(false, 1);
    run(&mut s, 1700);
    let config = s.machine.sys.config.clone();
    let image = MdCd::scalar_seed(&s.machine.sys);
    for mutate in [0, 1] {
        let mut bad = image;
        if mutate == 0 {
            bad.board.pcm.bank = 16;
        } else {
            bad.board.pcm.next = 1536;
        }
        assert!(CdMachine::validate(&bad, &config).is_err());
    }
    top_state::file::assert_locked_layout(
        *b"MCD ",
        CdMachine::VERSION,
        top_state::file::layout::<BoardScalars>(),
    );
}

/// The zero-extended word read is single-source (G), `crates/top-core/src/mcd/pcm.rs` C5/U-0230.
#[test]
fn r7_sub_bus_effects_select_the_low_lane_once() {
    let mut a = power(false, 1);
    let mut b = power(false, 2);
    run(&mut a, 1);
    run(&mut b, 1);
    let mut exact = Inspect::trace(Silent, TableKind::Exact);
    exact.steps = NonZeroU32::MIN;
    for (edge, req, expected) in [
        (
            20,
            CycleReq {
                size: Size::Word,
                addr: 0xff_2000,
                data: 0xab34,
                kind: CycleKind::Write,
                ..request(0, 0, true)
            },
            0,
        ),
        (
            40,
            CycleReq {
                size: Size::Word,
                addr: 0xff_6000,
                kind: CycleKind::Read,
                ..request(0, 0, false)
            },
            0x34,
        ),
        (
            60,
            CycleReq {
                addr: 0xff_2000,
                data: 0x55,
                kind: CycleKind::Write,
                ..request(0, 0, true)
            },
            0,
        ),
        (
            80,
            CycleReq {
                addr: 0xff_6001,
                kind: CycleKind::Read,
                ..request(0, 0, false)
            },
            0x34,
        ),
        (100, request(0, 0, false), 0xff),
    ] {
        for s in [&mut a, &mut b] {
            inject(s, req, edge);
        }
        pair(&mut a, &mut b, &mut exact, edge + 1);
        for s in [&mut a, &mut b] {
            assert_eq!(
                s.machine
                    .sys
                    .expansion
                    .island
                    .c
                    .cycle
                    .retire()
                    .unwrap()
                    .data,
                expected
            );
        }
    }
    assert_eq!(a.machine.sys.expansion.island.c.wave.bytes()[0], 0x34);
}

/// The C7 unity-gain profile is single-source (G); calibration is U-0232.
#[test]
fn r10_pcm_and_cdda_use_unity_gain_before_the_final_clip() {
    for (cdda, expected) in [(30000, i16::MAX), (-15060, 0), (-30000, -14940)] {
        let mut a = cdd_tests::constant_cdda(cdda, 1);
        let mut b = cdd_tests::constant_cdda(cdda, 2);
        for s in [&mut a, &mut b] {
            run(s, 1);
            voice(s, 0, 0xfe, 255, 255, 0, 0);
            write(s, 8, 254, 0);
        }
        let mut aa = Audio::default();
        let mut bb = Audio::default();
        let end = cd(65_000);
        let mut exact = Inspect::trace(Silent, TableKind::Exact);
        exact.steps = NonZeroU32::MIN;
        assert_eq!(
            a.run_cd_with_sinks(&mut Play, end, &mut a.slot(), &mut (), &mut aa),
            RunOutcome::Reached(end)
        );
        assert_eq!(
            b.run_cd_with_sinks(&mut exact, end, &mut b.slot(), &mut (), &mut bb),
            RunOutcome::Reached(end)
        );
        assert_eq!(aa, bb);
        assert_eq!(tests::digest(&mut a), tests::digest(&mut b));
        // PCM arrives first. Test clipping and cancellation only once
        // the FIR window is full of the constant CD-DA level.
        assert_eq!(aa.0.iter().find(|(i, _)| *i == 3).unwrap().1, [15060; 2]);
        assert_eq!(
            aa.0.iter().find(|(i, _)| *i == 60).unwrap().1,
            [expected; 2]
        );
    }
}

#[test]
fn r2_r3_r4_r11_loop_resume_and_retrigger_on_exact_cuts() {
    let mut a = power(false, 1);
    let mut b = power(false, 2);
    for s in [&mut a, &mut b] {
        run(s, 1);
        voice(s, 0, 0x81, 255, 255, 0x1000, 0);
        write(s, 4, 4, 0);
        write(s, 8, 254, 0);
        assert!(
            s.machine
                .sys
                .expansion
                .island
                .c
                .wave
                .write(0, &[0x81, 255, 0x82, 255, 0x83, 0x84, 255, 255])
        );
    }
    let mut exact = Inspect::trace(Silent, TableKind::Exact);
    exact.steps = NonZeroU32::MIN;
    for (frame, address, held) in [
        (1, 2, 119),
        (2, 4, 239),
        (3, 4, 0),
        (4, 6, 358),
        (5, 4, 358),
        (6, 0, 0),
        (7, 4, 358),
        (8, 6, 0),
    ] {
        let edge = frame * 1536;
        for cut in [edge - 1, edge, edge + 1] {
            run(&mut a, cut);
            assert_eq!(
                b.run_until(&mut exact, cd(cut), &mut b.slot()),
                RunOutcome::Reached(cd(cut))
            );
            assert_eq!(tests::digest(&mut a), tests::digest(&mut b));
        }
        for s in [&mut a, &mut b] {
            let c = &mut s.machine.sys.expansion.island.c;
            assert_eq!(c.pcm.held, [held; 2]);
            let read = |a| request(a, 0, false);
            let lo = c
                .pcm
                .access(&read(0x10), edge, false, 0, &mut c.wave)
                .unwrap();
            let hi = c
                .pcm
                .access(&read(0x11), edge, false, 0, &mut c.wave)
                .unwrap();
            assert_eq!(lo | (hi << 8), address);
            match frame {
                1 => write(s, 6, 2, edge), // Playing ST does not seek.
                2 => write(s, 7, 0x40, edge),
                3 => write(s, 7, 0xc0, edge),
                5 => {
                    write(s, 8, 255, edge);
                    write(s, 6, 0, edge);
                    write(s, 8, 255, edge);
                }
                6 => {
                    assert!(s.machine.sys.expansion.island.c.wave.set(0, 255));
                    write(s, 8, 254, edge);
                }
                7 => {
                    write(s, 4, 6, edge);
                    write(s, 8, 255, edge);
                    write(s, 8, 254, edge);
                }
                _ => {}
            }
        }
    }
}

#[test]
fn silent_windows_preserve_exact_cursors_across_cuts_and_restart() {
    for (pal, phase) in [(false, 0), (false, 551), (true, 1_000_000)] {
        let mut a = power_phase(pal, phase, 1);
        let mut b = power_phase(pal, phase, 2);
        let mut exact = Inspect::trace(Silent, TableKind::Exact);
        exact.steps = NonZeroU32::MIN;
        let mut cuts: Vec<u64> = (1..20000).step_by(127).collect();
        cuts.extend([1536, 1537, 19999, 20000]);
        cuts.sort_unstable();
        for cut in cuts {
            pair(&mut a, &mut b, &mut exact, cut);
        }
        // Turning sound back on must keep the original frame phase.
        for s in [&mut a, &mut b] {
            voice(s, 0, 0xfe, 255, 255, 0, 20000);
            write(s, 8, 254, 20000);
        }
        pair(&mut a, &mut b, &mut exact, 21505);
        assert_eq!(a.machine.sys.expansion.island.c.pcm.held, [15060; 2]);
        for s in [&mut a, &mut b] {
            write(s, 7, 0x40, 21505);
        }
        // Do not skip the frame that silences the DAC or its partial mix box.
        for cut in [23040, 23041, 23100, 26000, 40000] {
            pair(&mut a, &mut b, &mut exact, cut);
        }
        assert_eq!(a.machine.sys.expansion.island.c.pcm.held, [0; 2]);
    }
}

#[test]
fn pcm_publication_catches_up_the_md_sound_grid() {
    let mut s = power(false, 1);
    let epoch = s.machine.sys.config.epoch;
    s.machine.sys.md.change_pcm(1536, epoch, [15060; 2]);
    assert_eq!(s.machine.sys.md.audio_position(), 2);
    let mut input = s.machine.sys.md.pcm_input();
    assert_eq!(
        input.sample(top_audio::grid_tick(2, 161_079_525), epoch),
        [7909; 2]
    );
}

#[test]
fn res0_wave_clear_publishes_all_physical_writes() {
    for table in [TableKind::Fast, TableKind::Exact] {
        let mut s = power(false, 1);
        run(&mut s, 1);
        assert!(s.machine.sys.expansion.island.c.wave.fill(0, 65536, 0x5a));
        inject(
            &mut s,
            CycleReq {
                addr: 0xff_8001,
                ..request(0, 0, true)
            },
            4,
        );
        let mut inspect = Inspect::trace(super::mode1_tests::Trace::default(), table);
        assert_eq!(
            s.run_until(&mut inspect, cd(5), &mut s.slot()),
            RunOutcome::Reached(cd(5))
        );
        let trace = inspect.obs;
        let writes: Vec<_> = trace
            .0
            .iter()
            .filter(|(resource, _)| *resource == crate::Storage::CdWaveRam as u16)
            .collect();
        assert_eq!(writes.len(), 65536);
        for (addr, (_, event)) in writes.iter().enumerate() {
            assert_eq!(event.addr as usize, addr);
            assert_eq!(event.written, 0);
            assert_eq!(event.at, cd(4));
            assert_eq!(event.class, top_bus::Class::Change);
            assert_eq!(event.source, top_bus::SourceId::Master(sub::SUB));
        }
        assert!(
            s.machine
                .sys
                .expansion
                .island
                .c
                .wave
                .bytes()
                .iter()
                .all(|v| *v == 0)
        );
    }
}

#[test]
fn r7_even_byte_open_bus_and_ignored_write_through_the_sub_cpu() {
    for table in [TableKind::Fast, TableKind::Exact] {
        let mut s = power(false, 1);
        let c = &mut s.machine.sys.expansion.island.c;
        assert!(c.ram.write(0, &[0, 7, 0xff, 0xf0, 0, 0, 0, 0x80]));
        // MOVE.B #$55,$FF2000 (ignored); MOVE.B $FF2000,D0.
        // The last prefetch at the read is the $60FE loop: high byte $60.
        let program = [
            0x13, 0xfc, 0, 0x55, 0, 0xff, 0x20, 0, 0x10, 0x39, 0, 0xff, 0x20, 0, 0x60, 0xfe,
        ];
        assert!(c.ram.write(0x80, &program));
        assert!(c.wave.set(0, 0x34));
        c.gate.released = true;
        c.gate.requested = false;
        let mut inspect = Inspect::trace(super::mode1_tests::Trace::default(), table);
        assert_eq!(
            s.run_until(&mut inspect, cd(5000), &mut s.slot()),
            RunOutcome::Reached(cd(5000))
        );
        assert_eq!(s.machine.sys.expansion.island.c.wave.bytes()[0], 0x34);
        let trace = inspect.obs;
        let reads: Vec<_> = trace
            .1
            .iter()
            .filter_map(|event| match event {
                top_bus::Event::Cycle {
                    addr: 0xff_2000,
                    kind: CycleKind::Read,
                    data,
                    ..
                } => Some(*data),
                _ => None,
            })
            .collect();
        assert_eq!(reads, [0x60]);
        assert!(trace.1.iter().any(|event| matches!(
            event,
            top_bus::Event::Cycle {
                addr: 0xff_2000,
                kind: CycleKind::Write,
                ..
            }
        )));
    }
}

/// `crates/top-mcd/src/gate.rs` §4.1 (single-source G): a real Sub RES0 cycle survives exclusive cuts.
#[test]
fn authored_res0_grant_effect_file_restore_matches_exact() {
    use super::mode1_tests::{Trace, move_b, move_b_imm, move_w_imm};
    let build = |id| {
        let mut s = power(false, id);
        let mut program = Vec::new();
        move_w_imm(&mut program, 0x14, 0xff_8032);
        move_w_imm(&mut program, 2, 0xff_8030);
        move_b_imm(&mut program, 0x5a, 0xff_800f);
        move_b_imm(&mut program, 0, 0xff_8001);
        move_b(&mut program, 0xff_8001, 0x400);
        move_b(&mut program, 0xff_800f, 0x401);
        program.extend_from_slice(&[0x60, 0xfe]);
        let c = &mut s.machine.sys.expansion.island.c;
        assert!(c.ram.write(0, &[0, 7, 0xff, 0xf0, 0, 0, 0, 0x80]));
        assert!(c.ram.write(0x80, &program));
        assert!(c.wave.fill(0, 65536, 0x5a));
        c.gate.released = true;
        c.gate.requested = false;
        s
    };
    let mut baseline = build(1);
    let mut trace = Inspect::trace(Trace::default(), TableKind::Fast);
    let end = cd(5000);
    assert_eq!(
        baseline.run_until(&mut trace, end, &mut baseline.slot()),
        RunOutcome::Reached(end)
    );
    let (grant, effect) = trace
        .obs
        .1
        .iter()
        .find_map(|e| match e {
            top_bus::Event::Cycle {
                kind: CycleKind::Write,
                addr: 0xff_8001,
                grant,
                effect,
                ..
            } => Some((*grant, *effect)),
            _ => None,
        })
        .unwrap();
    assert!(grant < effect);
    assert_eq!(
        &baseline.machine.sys.expansion.island.c.ram.bytes()[0x400..0x402],
        &[1, 0x5a]
    );
    let expected = tests::digest(&mut baseline);
    let mut cuts = alloc::vec![grant - 1, grant, grant + 1, effect - 1, effect, effect + 1];
    cuts.sort_unstable();
    cuts.dedup();
    let mut play = build(2);
    let mut exact = build(3);
    let mut inspect = Inspect::trace(Silent, TableKind::Exact);
    inspect.steps = NonZeroU32::MIN;
    for cut in cuts {
        pair(&mut play, &mut exact, &mut inspect, cut);
        assert_eq!(
            play.machine.sys.expansion.island.c.wave.bytes()[0],
            if cut <= effect { 0x5a } else { 0 }
        );
        let mut tools = play.cd_file_tools().unwrap();
        let mut bytes = alloc::vec![0; tools.size_bound()];
        let used = play.save_cd_file(&mut bytes, &mut tools).unwrap();
        let mut restored = build(4 + cut);
        restored.load_cd_file(&bytes[..used], &mut tools).unwrap();
        assert_eq!(tests::digest(&mut play), tests::digest(&mut restored));
        run(&mut restored, 5000);
        assert_eq!(expected, tests::digest(&mut restored));
    }
}

/// FM reconstruction and the CD PCM box share the final wide sum. Neither
/// the held frame nor its extra delay may shift the expansion's time base.
#[test]
fn reconstructed_fm_and_pcm_mix_with_exact_replay() {
    let mut rom = tests::loop_rom();
    rom.resize(4096, 0);
    let mut words: Vec<u16> = alloc::vec![
        0x33fc, 0x0100, 0x00a1, 0x1100, 0x33fc, 0x0100, 0x00a1, 0x1200, 0x0839, 0, 0x00a1, 0x1100,
        0x66f6
    ];
    for (port, reg, data) in [(2, 0xb6, 0xc0), (0, 0x2a, 0xff), (0, 0x2b, 0x80)] {
        words.extend([0x13fc, reg, 0x00a0, 0x4000 + port]);
        words.extend([0x4e71; 40]);
        words.extend([0x13fc, data, 0x00a0, 0x4001 + port]);
        words.extend([0x4e71; 140]);
    }
    words.push(0x60fe);
    for (chunk, word) in rom[0x100..].chunks_exact_mut(2).zip(words) {
        chunk.copy_from_slice(&word.to_be_bytes());
    }
    let setup = |id| {
        let mut s = System::power_on_cd(
            Board::EARLY_NTSC,
            rom.clone().into_boxed_slice(),
            0,
            false,
            NonZeroU64::new(id).unwrap(),
        )
        .unwrap();
        s.machine.sys.md.set_audio_mix(top_audio::MdAudioMix {
            fm_percent: 100,
            psg_percent: 0,
            ..top_audio::MdAudioMix::VA3
        });
        run(&mut s, 100_000);
        voice(&mut s, 0, 0xfe, 255, 255, 0, 100_000);
        write(&mut s, 8, 254, 100_000);
        run(&mut s, 105_001);
        s
    };
    let mut a = setup(1);
    let mut b = setup(2);
    let mut tools = a.cd_file_tools().unwrap();
    let mut bytes = alloc::vec![0; tools.size_bound()];
    let n = a.save_cd_file(&mut bytes, &mut tools).unwrap();
    b.load_cd_file(&bytes[..n], &mut tools).unwrap();
    let mut aa = Audio::default();
    let mut bb = Audio::default();
    let end = cd(110_003);
    assert_eq!(
        a.run_cd_with_sinks(&mut Play, end, &mut a.slot(), &mut (), &mut aa),
        RunOutcome::Reached(end)
    );
    assert_eq!(
        b.run_cd_with_sinks(
            &mut Inspect::trace(Silent, TableKind::Exact),
            end,
            &mut b.slot(),
            &mut (),
            &mut bb
        ),
        RunOutcome::Reached(end)
    );
    assert_eq!(aa, bb);
    assert!(!aa.0.is_empty());
    assert!(
        aa.0.iter().all(|(_, frame)| *frame == [20916; 2]),
        "{:?}",
        aa.0
    );
    assert_eq!(tests::digest(&mut a), tests::digest(&mut b));
}

#[test]
fn sound_rig_pcm_matches_core_wave_and_register_strobes() {
    use top_sound_rig::expansion::{PcmFeed, PcmWrite};

    for (pal, phase) in [(false, 0), (false, 551), (true, 1_000_000)] {
        let mut core = power_phase(pal, phase, 1);
        let epoch = core.machine.sys.config.epoch;
        let mut audio = Audio::default();
        let mut exec = Inspect::trace(Silent, TableKind::Exact);
        let hz = top_audio::md::ticks_per_second(pal);
        let mut feed = PcmFeed::new(pal, phase);
        let mut expected = Vec::new();
        let mut index = 0;
        let mut grid = |before, feed: &mut PcmFeed| {
            while top_audio::grid_tick(index, hz) < before {
                let frame = feed.sample(top_audio::grid_tick(index, hz));
                expected.push((index, top_audio::MdMixer::mix_expansion([0; 2], frame)));
                index += 1;
            }
        };
        // Banked wave loads, loop-marker reload, stereo panning and a write on
        // the frame edge. The core receives actual Sub bus strobes. Bank 2 is
        // used deliberately: the aperture offset 0x1000 then differs from the
        // absolute wave address 0x2000, so a rig write that forgot the bank
        // translation cannot pass by coincidence (bank 1 would coincide).
        let writes = [
            (16, 7, 0x82),
            (32, 0x1000, 0xfe),
            (48, 0x1001, 0x30),
            (64, 0x1002, 0xff),
            (80, 7, 0xc0),
            (96, 0, 200),
            (112, 1, 0x6f),
            (128, 3, 8),
            (144, 5, 0x20),
            (160, 6, 0x20),
            (176, 8, 0xfe),
            (3072, 1, 0xf6),
            (9216, 7, 0x40),
            (12288, 7, 0xc0),
        ];
        let mut bank: u16 = 0;
        for (edge, reg, value) in writes {
            let time = cd(edge);
            assert_eq!(
                core.run_cd_with_sinks(&mut exec, time, &mut core.slot(), &mut (), &mut audio),
                RunOutcome::Reached(time)
            );
            inject(&mut core, request(reg, value, true), edge);
            grid(epoch.md_ceiling(edge), &mut feed);
            let write = if reg >= 0x1000 {
                // `PcmWrite::Wave` takes the absolute wave-RAM address; the
                // Sub aperture offset must be translated by the selected bank.
                PcmWrite::Wave {
                    address: (bank << 12) | (u16::try_from(reg).unwrap() & 4095),
                    value,
                }
            } else {
                if reg == 7 && value & 0x40 == 0 {
                    bank = u16::from(value & 15);
                }
                PcmWrite::Register {
                    reg: u8::try_from(reg).unwrap(),
                    value,
                }
            };
            feed.write(edge, write);
        }
        let end = cd(20_001);
        assert_eq!(
            core.run_cd_with_sinks(&mut exec, end, &mut core.slot(), &mut (), &mut audio),
            RunOutcome::Reached(end)
        );
        grid(epoch.md_ceiling(20_001), &mut feed);
        assert!(audio.0.iter().any(|&(_, [l, r])| l != r));
        assert_eq!(audio.0, expected, "pal={pal}, phase={phase}");
    }
}
