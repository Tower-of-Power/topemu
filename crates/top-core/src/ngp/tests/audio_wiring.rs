// SPDX-License-Identifier: MPL-2.0
//! SND2. The T6W28 and the board mixer behind `$A0..$A3`, `$B8` and Z80 `$4000/$4001`.
//!
//! Expected pairs come from a model written here, independent of `NgpMixer`.
//! It reads the bus writes and their effect ticks from the observer trace and
//! applies them to a bare `T6w28`. The chip itself is covered by its own tests.
use super::super::audio::Capture;
use super::*;
use top_audio::ngp::{PAIR_TICKS, VISIT_TICKS, dac_q24};
use top_bus::av::{AudioSink, PcmBatch};
use top_bus::{Class, SourceId};
use top_psg::t6w28::{Port, T6w28};

#[derive(Default)]
pub(super) struct Pairs {
    batches: Vec<(u64, Vec<[i16; 2]>)>,
}

impl AudioSink for Pairs {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.batches.push((batch.first, batch.frames.to_vec()));
    }
}

impl Pairs {
    /// Index of the first pair and every pair, asserting the batches are contiguous.
    pub(super) fn frames(&self) -> (u64, Vec<[i16; 2]>) {
        let first = self.batches.first().map_or(0, |b| b.0);
        let mut next = first;
        let mut all = Vec::new();
        for (index, frames) in &self.batches {
            assert_eq!(*index, next, "indexed pairs stay contiguous");
            next += frames.len() as u64;
            all.extend_from_slice(frames);
        }
        (first, all)
    }
}

fn run_audio(s: &mut System<Ngp>, exec: &mut Inspect<Trace>, end: u64, sink: &mut Pairs) {
    let target = Time::ngp(end);
    assert_eq!(
        s.run_ngp_with_audio(exec, target, &mut s.slot(), sink),
        RunOutcome::Reached(target)
    );
}

fn run_play(s: &mut System<Ngp>, end: u64, sink: &mut Pairs) {
    let target = Time::ngp(end);
    assert_eq!(
        s.run_ngp_with_audio(&mut Play, target, &mut s.slot(), sink),
        RunOutcome::Reached(target)
    );
}

/// `LD (#16 address), #imm8` for each write, then `JR T,$`.
fn stores(writes: &[(u8, u8)]) -> Vec<u8> {
    let mut code = Vec::new();
    for &(address, value) in writes {
        code.extend([0xf1, address, 0, 0, value]);
    }
    code.extend([0x68, 0xfe]);
    code
}

/// Three tones and the noise voice with distinct periods and attenuations.
const VOICES: [(u8, u8); 21] = [
    (0xb8, 0x55),
    // Tone 0..2 periods on the left port, each followed by its high bits.
    (0xa1, 0x83),
    (0xa1, 0x00),
    (0xa1, 0xa7),
    (0xa1, 0x00),
    (0xa1, 0xcb),
    (0xa1, 0x00),
    // Noise: white, rate 0, from the right port.
    (0xa0, 0xe4),
    // Left attenuations 2, 5, 8 and 10 for tones 0..2 and noise.
    (0xa1, 0x92),
    (0xa1, 0xb5),
    (0xa1, 0xd8),
    (0xa1, 0xfa),
    // Right attenuations 4, 7, 1 and 12.
    (0xa0, 0x94),
    (0xa0, 0xb7),
    (0xa0, 0xd1),
    (0xa0, 0xfc),
    // A later retune and a lower tone 0 on the left.
    (0xa1, 0x82),
    (0xa1, 0x01),
    (0xa1, 0x91),
    (0xa0, 0xb3),
    (0xa1, 0xf6),
];

/// Bus writes that reach the audio devices, as `(tick, address, byte)`.
fn audio_writes(trace: &Trace) -> Vec<(u64, u32, u8)> {
    trace
        .0
        .iter()
        .filter(|e| e.class == Class::Change)
        .filter_map(|e| {
            let byte = e.written.to_le_bytes()[0];
            match e.source {
                SourceId::Master(0) if matches!(e.addr, 0xa0..=0xa3 | 0xb8) => {
                    Some((e.at.edge, e.addr, byte))
                }
                SourceId::Master(1) if matches!(e.addr, 0x4000 | 0x4001) => {
                    Some((e.at.edge, e.addr, byte))
                }
                _ => None,
            }
        })
        .collect()
}

fn round_even(n: u64, d: u64) -> u64 {
    let (q, r) = (n / d, n % d);
    if 2 * r > d || (2 * r == d && q % 2 == 1) {
        q + 1
    } else {
        q
    }
}

/// Pairs `0..` for `[0, end)` from a tick-by-tick walk of the effect list.
///
/// Within one tick a visit comes first, then the pair deadline, then the
/// writes of that tick in bus order.
fn expected(writes: &[(u64, u32, u8)], end: u64) -> Vec<[i16; 2]> {
    let mut psg = T6w28::power_on();
    let (mut selected, mut dac, mut partial) = (false, [0u8; 2], [0u64; 2]);
    let (mut out, mut pending) = (Vec::new(), writes.iter().peekable());
    for tick in 0..end {
        if tick > 0 && tick % VISIT_TICKS == 0 {
            if selected {
                psg.visit();
            }
            for (side, port) in [Port::Left, Port::Right].into_iter().enumerate() {
                partial[side] += if selected {
                    u64::from(psg.sum_q24(port))
                } else {
                    u64::from(dac_q24(dac[side])) * 4
                };
            }
        }
        if tick % PAIR_TICKS == 0 {
            out.push(if tick == 0 {
                [0, 0]
            } else {
                partial.map(|sum| {
                    i16::try_from(round_even(sum * 32_767, 1 << 28).min(32_767)).unwrap()
                })
            });
            partial = [0; 2];
        }
        while let Some(&&(at, address, byte)) = pending.peek().filter(|w| w.0 == tick) {
            let _ = at;
            pending.next();
            match address {
                0xa0 | 0x4000 => psg.write(Port::Right, byte),
                0xa1 | 0x4001 => psg.write(Port::Left, byte),
                0xa2 => dac[1] = byte,
                0xa3 => dac[0] = byte,
                0xb8 if byte == 0x55 => selected = true,
                0xb8 if byte == 0xaa => selected = false,
                _ => {}
            }
        }
    }
    out
}

fn straight(program: &[u8], end: u64) -> (System<Ngp>, Trace, Pairs) {
    let mut s = guest(Model::Ngpc, program);
    let mut exec = Inspect::trace(Trace::default(), TableKind::Exact);
    let mut sink = Pairs::default();
    run_audio(&mut s, &mut exec, end, &mut sink);
    (s, exec.obs, sink)
}

fn restore_guest(s: &System<Ngp>, program: &[u8]) -> System<Ngp> {
    let mut fresh = guest(Model::Ngpc, program);
    fresh
        .load_ngp_positional(&snapshot(s), &mut fresh.state_scratch())
        .unwrap();
    fresh
}

#[test]
fn every_voice_with_intermediate_attenuations_matches_the_independent_model() {
    let program = stores(&VOICES);
    let end = 32_768;
    let (s, trace, sink) = straight(&program, end);
    let writes = audio_writes(&trace);
    assert_eq!(writes.len(), VOICES.len(), "every store reached the board");
    assert!(writes.windows(2).all(|w| w[0].0 < w[1].0));
    assert!(
        writes.last().unwrap().0 + 1024 < end,
        "the program ends well before the cut"
    );

    let (first, frames) = sink.frames();
    assert_eq!(first, 0);
    assert_eq!(frames.len() as u64, end.div_ceil(PAIR_TICKS));
    assert_eq!(frames, expected(&writes, end));

    // Routing: ports, selections and gains landed where the program put them.
    let psg = &s.machine().audio.psg;
    assert!(s.machine().audio.mixer.psg_selected());
    assert_eq!(psg.tone_periods(), [0x002 | 0x10, 0x007, 0x00b]);
    assert_eq!(psg.noise_control(), 4);
    assert_eq!(psg.attenuation(Port::Left), [1, 5, 8, 6]);
    assert_eq!(psg.attenuation(Port::Right), [4, 3, 1, 12]);

    // The sum is neither silent nor a square wave of one voice.
    let mut levels: Vec<_> = frames.iter().map(|f| f[0]).collect();
    levels.sort_unstable();
    levels.dedup();
    assert!(levels.len() >= 6, "{levels:?}");
    assert!(frames.iter().any(|f| f[0] != f[1]));
    assert!(frames.iter().all(|f| f[0] >= 0 && f[1] >= 0));
}

#[test]
fn cuts_around_visits_and_deadlines_restore_to_the_same_pairs() {
    let program = stores(&VOICES);
    let end = 12_000;
    let (whole, _, whole_pairs) = straight(&program, end);
    let (first, reference) = whole_pairs.frames();
    assert_eq!(first, 0);

    let mut split = guest(Model::Ngpc, &program);
    let mut sink = Pairs::default();
    let mut cuts = Vec::new();
    for around in [1u64, 64, 256, 1024, 4096, 5120, 7424, 8192, 9728] {
        cuts.extend([around - 1, around, around + 1]);
    }
    cuts.push(end);
    for cut in cuts {
        run_play(&mut split, cut, &mut sink);
        let (_, so_far) = sink.frames();
        // `[0, T)` holds exactly `ceil(T / 256)` pairs, a deadline at `T` stays pending.
        assert_eq!(so_far.len() as u64, cut.div_ceil(PAIR_TICKS), "cut {cut}");
        assert_eq!(split.machine().audio.mixer.frontier(), cut);
        split = restore_guest(&split, &program);
    }
    assert_eq!(sink.frames().1, reference);
    assert_eq!(hash(&mut split), hash(&mut { whole }));
}

#[test]
fn a_file_cut_inside_an_interval_continues_identically() {
    let program = stores(&VOICES);
    let mut a = guest(Model::Ngpc, &program);
    let mut a_pairs = Pairs::default();
    run_play(&mut a, 16_000 + 77, &mut a_pairs);
    assert!(a.machine().audio.mixer.psg_selected());
    assert_ne!(a.machine().audio.mixer.frontier() % PAIR_TICKS, 0);

    let mut scratch = a.state_scratch();
    let (len, chunks) = a.ngp_file_requirements(&mut scratch).unwrap();
    let mut bytes = vec![0; len];
    let actual = a.save_ngp_file(&mut bytes, &mut scratch).unwrap();
    let mut b = guest(Model::Ngpc, &program);
    b.load_ngp_file(&bytes[..actual], &mut scratch, &mut Directory::new(chunks))
        .unwrap();
    assert_eq!(b.machine().audio.mixer, a.machine().audio.mixer);
    assert_eq!(b.machine().audio.psg, a.machine().audio.psg);

    let mut b_pairs = Pairs::default();
    run_play(&mut a, 20_000, &mut a_pairs);
    run_play(&mut b, 20_000, &mut b_pairs);
    let tail = a_pairs.batches.last().unwrap();
    assert_eq!(tail, b_pairs.batches.last().unwrap());
    assert_eq!(hash(&mut a), hash(&mut b));
}

#[test]
fn a_word_store_is_two_ordered_dac_beats_and_the_holds_survive_psg_mode() {
    // LD (#16 $A2), #imm16 puts the low byte on $A2 and the high byte on $A3.
    let program = [
        0xf1, 0xa2, 0, 0x02, 0x40, 0xc0, // right $40, left $c0
        0xf1, 0xa2, 0, 0x02, 0xff, 0x01, // right $ff, left $01
        0xf1, 0xb8, 0, 0x00, 0x55, // PSG selected, all attenuations still 15
        0xf1, 0xa3, 0, 0x00, 0x80, // a hold written while PSG sounds
        0xf1, 0xb8, 0, 0x00, 0xaa, // back to the holds, nothing rewritten
        0xf1, 0xb8, 0, 0x00, 0x12, // other values change nothing
        0x68, 0xfe,
    ];
    let end = 24_576;
    let (s, trace, sink) = straight(&program, end);
    let writes = audio_writes(&trace);
    let order: Vec<_> = writes.iter().map(|w| (w.1, w.2)).collect();
    assert_eq!(
        order,
        [
            (0xa2, 0x40),
            (0xa3, 0xc0),
            (0xa2, 0xff),
            (0xa3, 0x01),
            (0xb8, 0x55),
            (0xa3, 0x80),
            (0xb8, 0xaa),
            (0xb8, 0x12),
        ]
    );
    assert!(
        writes[0].0 < writes[1].0,
        "the byte beats are separate ticks"
    );
    assert!(writes[2].0 < writes[3].0);

    let frames = sink.frames().1;
    assert_eq!(frames, expected(&writes, end));
    let mixer = &s.machine().audio.mixer;
    assert!(!mixer.psg_selected());
    assert_eq!(
        (mixer.dac(Port::Right), mixer.dac(Port::Left)),
        (0xff, 0x80)
    );
    // The final holds sound again after the PSG interlude.
    assert_eq!(*frames.last().unwrap(), [16_448, 32_767]);
    // While the PSG was selected and silent, both sides read zero.
    let silent = frames.iter().filter(|f| **f == [0, 0]).count();
    assert!(silent >= 2, "{silent}");
}

/// A poke between two runs still delivers the pairs its tick completes.
fn poke_pairs(s: &mut System<Ngp>, address: u32, value: u8, sink: &mut Pairs) {
    let first = s.machine().audio.mixer.index();
    s.access(&KEY).with_auxiliary(|m| {
        m.audio.output = Some(Capture {
            first,
            frames: Vec::new(),
        });
    });
    poke(s, address, value);
    let capture = s
        .access(&KEY)
        .with_auxiliary(|m| m.audio.output.take().unwrap());
    if !capture.frames.is_empty() {
        sink.push(PcmBatch {
            first: capture.first,
            rate: 48_000,
            frames: &capture.frames,
        });
    }
}

#[test]
fn dac_write_against_a_visit_and_the_pair_deadline_at_tick_1024() {
    // Right DAC at full scale is a quarter of full scale per visit it covers.
    for (edge, four, five) in [
        // Visit 1024 already sees the new hold: one quarter of a pair.
        (1_023, 8_192, 32_767),
        // The write is stamped on the visit and the deadline. Both stay old.
        (1_024, 0, 32_767),
        (1_025, 0, 32_767),
    ] {
        let mut s = fixture(Model::Ngpc);
        let mut sink = Pairs::default();
        run_play(&mut s, edge, &mut sink);
        poke_pairs(&mut s, 0xa2, 0xff, &mut sink);
        run_play(&mut s, 1_300, &mut sink);
        let (first, frames) = sink.frames();
        assert_eq!(first, 0);
        assert_eq!(s.machine().audio.mixer.dac(Port::Right), 0xff);
        assert_eq!(
            (frames[4][1], frames[5][1]),
            (four, five),
            "write at {edge}"
        );
        assert_eq!(frames.len(), 6);
    }
}

#[test]
fn b9_never_touches_the_sound_devices() {
    let program = stores(&VOICES);
    let mut s = guest(Model::Ngpc, &program);
    let mut sink = Pairs::default();
    run_play(&mut s, 9_001, &mut sink);
    let (psg, mixer) = (s.machine().audio.psg, s.machine().audio.mixer);
    assert!(mixer.psg_selected());
    poke(&mut s, 0xb9, 0x55);
    poke(&mut s, 0xb9, 0xaa);
    poke(&mut s, 0xb9, 0x12);
    assert_eq!(s.machine().audio.psg, psg);
    assert_eq!(s.machine().audio.mixer, mixer);
    // A reset of the sound CPU through the gate leaves the chip running on.
    run_play(&mut s, 9_500, &mut sink);
    assert_ne!(s.machine().audio.psg, psg);
}

/// Z80 program: latch and data bytes to `$4001` (left) and `$4000` (right).
fn z80_psg(pad: usize, latch: u8) -> Vec<u8> {
    let mut code = vec![0x00; pad];
    for (port, byte) in [
        (0x4001u16, latch),
        (0x4001, 0x00),
        (0x4000, 0xf3),
        (0x4001, 0x91),
        (0x4000, 0x93),
    ] {
        code.extend([
            0x3e,
            byte,
            0x32,
            port.to_le_bytes()[0],
            port.to_le_bytes()[1],
        ]);
    }
    code.push(0x76);
    code
}

fn with_z80(code: &[u8]) -> System<Ngp> {
    let mut s = fixture(Model::Ngpc);
    s.access(&KEY)
        .with_auxiliary(|m| assert!(m.memory.shared.write(0, code)));
    s
}

#[test]
fn the_sound_cpu_writes_the_same_ports_at_its_own_effect_ticks() {
    let code = z80_psg(0, 0x85);
    let mut s = with_z80(&code);
    let mut sink = Pairs::default();
    poke_pairs(&mut s, 0xb8, 0x55, &mut sink);
    poke(&mut s, 0xb9, 0x55);
    let mut exec = Inspect::trace(Trace::default(), TableKind::Exact);
    run_audio(&mut s, &mut exec, 4_096, &mut sink);
    let writes = audio_writes(&exec.obs);
    assert_eq!(
        writes.iter().map(|w| (w.1, w.2)).collect::<Vec<_>>(),
        [
            (0x4001, 0x85),
            (0x4001, 0x00),
            (0x4000, 0xf3),
            (0x4001, 0x91),
            (0x4000, 0x93)
        ]
    );
    assert!(writes.windows(2).all(|w| w[0].0 < w[1].0));
    let psg = &s.machine().audio.psg;
    assert_eq!(psg.tone_periods()[0], 5);
    assert_eq!(psg.attenuation(Port::Left)[0], 1);
    assert_eq!(psg.attenuation(Port::Right)[0], 3);
    let (first, frames) = sink.frames();
    assert_eq!(first, 0);
    // The poke at tick 0 is a main write too. Selecting the PSG is part of the model.
    let mut all = vec![(0, 0xb8, 0x55)];
    all.extend(writes);
    assert_eq!(frames, expected(&all, 4_096));
    assert!(frames.iter().any(|f| *f != [0, 0]));
}

#[test]
fn a_simultaneous_sound_cpu_write_wins_the_common_selector() {
    // Main stores B9, a few NOPs, then a latch for selection 1. The Z80 writes
    // a latch for selection 5. Sweep both paddings until the effects coincide.
    let mut hits = 0;
    for main_pad in 0..4 {
        for z80_pad in 0..48 {
            let mut main = vec![0xf1, 0xb9, 0, 0, 0x55];
            main.extend(vec![0x00; main_pad]);
            main.extend([0xf1, 0xa1, 0, 0, 0x93, 0x68, 0xfe]);
            let mut code = vec![0x00; z80_pad];
            code.extend([0x3e, 0xd3, 0x32, 0x01, 0x40, 0x76]);
            let mut s = guest(Model::Ngpc, &main);
            s.access(&KEY)
                .with_auxiliary(|m| assert!(m.memory.shared.write(0, &code)));
            let mut exec = Inspect::trace(Trace::default(), TableKind::Exact);
            let mut sink = Pairs::default();
            run_audio(&mut s, &mut exec, 12_000, &mut sink);
            let writes = audio_writes(&exec.obs);
            let main_write = writes.iter().find(|w| w.1 == 0xa1);
            let z80_write = writes.iter().find(|w| w.1 == 0x4001 && w.2 == 0xd3);
            let (Some(m), Some(z)) = (main_write, z80_write) else {
                continue;
            };
            if m.0 != z.0 {
                continue;
            }
            hits += 1;
            // The Z80 latch lands last, so selection 5 stays and the same
            // tick never reorders the pair of writes.
            assert_eq!(s.machine().audio.psg.selection(), 5, "{main_pad}/{z80_pad}");
            assert_eq!(
                s.machine().audio.psg.attenuation(Port::Left),
                [3, 15, 3, 15]
            );
            assert_eq!(sink.frames().1, expected(&writes, 12_000));
        }
    }
    assert!(hits > 0, "no padding made the two effects coincide");
}

#[test]
fn identity_rows_and_the_epoch_4_file() {
    use top_state::Stateful;
    assert_eq!(
        (T6w28::PATH, T6w28::CHUNK, T6w28::VERSION),
        (*b"NPSG", *b"T6W8", 1)
    );
    assert_eq!(
        (
            top_audio::ngp::NgpMixer::PATH,
            top_audio::ngp::NgpMixer::CHUNK,
            top_audio::ngp::NgpMixer::VERSION
        ),
        (*b"NPMX", *b"NPAM", 1)
    );
    assert_eq!((Machine::CHUNK, Machine::VERSION, EPOCH), (*b"NGP ", 5, 11));

    // Older files keep their bytes but have no reader. Each is refused whole.
    let olds: [(u32, &[u8]); 5] = [
        (
            4,
            include_bytes!("../../../tests/fixtures/ngp-hello-epoch-4.topstate"),
        ),
        (
            5,
            include_bytes!("../../../tests/fixtures/ngp-hello-epoch-5.topstate"),
        ),
        (
            6,
            include_bytes!("../../../tests/fixtures/ngp-hello-epoch-6.topstate"),
        ),
        (
            7,
            include_bytes!("../../../tests/fixtures/ngp-hello-epoch-7.topstate"),
        ),
        (
            8,
            include_bytes!("../../../tests/fixtures/ngp-hello-epoch-8.topstate"),
        ),
    ];
    for (epoch, old) in olds {
        assert_eq!(top_state::file::image_epoch(old), Ok(epoch));
        let mut s = hello(Model::Ngpc);
        let before = hash(&mut s);
        let mut scratch = s.state_scratch();
        let (_, chunks) = s.ngp_file_requirements(&mut scratch).unwrap();
        assert_eq!(
            s.load_ngp_file(old, &mut scratch, &mut Directory::new(chunks)),
            Err(top_state::file::Error::Identity(
                "configuration field count"
            )),
            "epoch {epoch}"
        );
        assert_eq!(s.cut(), Time::ngp(0));
        assert_eq!(hash(&mut s), before);
    }
}

#[test]
fn host_reset_leaves_the_sound_devices_alone() {
    let mut s = hello(Model::Ngpc);
    let mut sink = Pairs::default();
    for (address, byte) in [
        (0xb8, 0x55),
        (0xa1, 0x83),
        (0xa1, 0x00),
        (0xa0, 0x94),
        (0xa3, 0x40),
    ] {
        poke_pairs(&mut s, address, byte, &mut sink);
    }
    let (psg, mixer) = (s.machine().audio.psg, s.machine().audio.mixer);
    assert_eq!(psg.tone_periods()[0], 3);
    s.submit_ngp(Time::ngp(200), Input::Reset).unwrap();
    run_play(&mut s, 199, &mut sink);
    let before = s.machine().audio.psg;
    run_play(&mut s, 4_000, &mut sink);
    let after = &s.machine().audio;
    // The visits keep running. Everything a reset could have touched is intact.
    assert!(after.mixer.psg_selected());
    assert_eq!(after.mixer.dac(Port::Left), mixer.dac(Port::Left));
    assert_eq!(after.psg.tone_periods(), psg.tone_periods());
    assert_eq!(
        after.psg.attenuation(Port::Right),
        psg.attenuation(Port::Right)
    );
    assert_eq!(before.tone_periods(), psg.tone_periods());
    assert_eq!(sink.frames().1.len() as u64, 4_000u64.div_ceil(PAIR_TICKS));
}
