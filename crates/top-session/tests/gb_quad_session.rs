// SPDX-License-Identifier: MPL-2.0
use std::num::NonZeroU64;

use top_core::{
    Play, RunOutcome as CoreOutcome, System,
    gb::{
        Gb, GbConfig, GbExt, GbQuadExt,
        dmg07::{Dmg07Options, GbQuad, GbQuadOutput, GbQuadSeat, QUAD_DELIVERY_TICKS},
    },
};
use top_host_api::{
    AudioSink, CoreSession, DevicePath, Effect, EffectSink, EventError, ExecutionPhase,
    FrameOutputs, HostEvent, HostEventKind, PcmBatch, RunControl, RunOutcome, StateContext,
    StateError, Time, VideoOut,
    clock::{CivilTime, ClockAct, ClockValue},
};
use top_session::{
    WriteAck,
    gb_quad::{GB_AUDIO_FOCUS_KEY, GB_QUAD_CABLE_KEYS, GbQuadSession, gb_quad_save_filename},
};

fn seat(code: &[u8], battery: bool) -> System<Gb> {
    mapped(code, if battery { 0x03 } else { 0 }) // MBC1 + RAM + battery.
}

/// An MBC3 cartridge with a clock that does nothing.
fn clock_seat() -> System<Gb> {
    mapped(&[0x18, 0xfe], 0x10)
}

fn mapped(code: &[u8], mapper: u8) -> System<Gb> {
    let mut rom = vec![0; 0x8000];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]);
    if mapper != 0 {
        rom[0x147] = mapper;
        rom[0x149] = 0x02; // 8 KiB.
    }
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &b| sum.wrapping_sub(b).wrapping_sub(1));
    rom[0x150..0x150 + code.len()].copy_from_slice(code);
    System::gb_power_on(
        GbConfig::dmg_handover(),
        rom.into_boxed_slice(),
        None,
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn session(seats: [Option<System<Gb>>; 4]) -> GbQuadSession {
    let system =
        System::<GbQuad>::gb_quad_from_seats(seats, Dmg07Options::default(), NonZeroU64::MIN)
            .unwrap();
    GbQuadSession::from_gb_quad_system(system)
}

fn battery_seats() -> [Option<System<Gb>>; 4] {
    let code = [
        0x3e, 0x0a, 0xea, 0, 0, // Enable external RAM.
        0x3e, 0x10, 0xe0, 0, // Select buttons in JOYP.
        0xf0, 0, 0xe6, 1, 0x20, 0xfa, // Wait for A.
        0x3e, 0x42, 0xea, 0, 0xa0, 0x18, 0xfe, // One mutation, then idle.
    ];
    GbQuadSeat::ALL.map(|_| Some(seat(&code, true)))
}

fn pad(session: &mut GbQuadSession, seat: GbQuadSeat) {
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: u32::from(seat as u8),
                buttons: 1 << 8,
            },
        })
        .unwrap();
}

fn option(session: &mut GbQuadSession, key: &str, value: &str) {
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: key.into(),
                value: value.into(),
            },
        })
        .unwrap();
}

fn slice(session: &mut GbQuadSession, phase: ExecutionPhase) {
    let target = session.system().gb_quad_next_cut();
    assert_eq!(session.advance_to(target, phase), Ok(true));
}

#[test]
fn identical_roms_have_independent_save_slots_and_confirmed_writes() {
    let seats = battery_seats();
    let standalone = gb_quad_save_filename(seats[0].as_ref().unwrap(), GbQuadSeat::A).unwrap();
    let stem = standalone.strip_suffix(".sav").unwrap();
    let mut linked = session(seats);
    assert_eq!(
        linked.battery_save_filename(GbQuadSeat::A),
        Some(standalone.clone())
    );
    for seat in [GbQuadSeat::B, GbQuadSeat::C, GbQuadSeat::D] {
        assert_eq!(
            linked.battery_save_filename(seat),
            Some(format!("{stem}-link-{}.sav", seat.key()))
        );
    }
    assert_eq!(linked.ports().device(3), Some(1));
    assert_eq!(linked.ports().device(4), None);

    let cold = linked.save_bytes().unwrap();
    pad(&mut linked, GbQuadSeat::B);
    slice(&mut linked, ExecutionPhase::Speculative);
    assert_eq!(
        linked.system().gb_quad_peek(GbQuadSeat::B, 0xa000),
        Some(0x42)
    );
    assert!(
        GbQuadSeat::ALL
            .into_iter()
            .all(|seat| linked.take_save_write(seat).is_none())
    );
    slice(&mut linked, ExecutionPhase::Retained);
    assert!(linked.take_save_write(GbQuadSeat::B).is_none());

    linked
        .load_bytes(StateContext::SameInstance, &cold)
        .unwrap();
    pad(&mut linked, GbQuadSeat::B);
    slice(&mut linked, ExecutionPhase::Retained);
    let b = linked.take_save_write(GbQuadSeat::B).unwrap();
    assert_eq!(b.bytes[0], 0x42);
    assert!(linked.take_save_write(GbQuadSeat::B).is_none());
    linked.acknowledge_save(GbQuadSeat::B, b.id, WriteAck::Incomplete);
    assert_eq!(
        linked.take_save_write(GbQuadSeat::B).unwrap().bytes,
        b.bytes
    );
    linked.acknowledge_save(GbQuadSeat::B, b.id, WriteAck::Complete);
    for seat in [GbQuadSeat::A, GbQuadSeat::C, GbQuadSeat::D] {
        assert_ne!(linked.system().gb_quad_peek(seat, 0xa000), Some(0x42));
        assert!(linked.take_save_write(seat).is_none());
    }

    pad(&mut linked, GbQuadSeat::D);
    slice(&mut linked, ExecutionPhase::Retained);
    assert_eq!(
        linked.take_save_write(GbQuadSeat::D).unwrap().bytes[0],
        0x42
    );

    linked.load_bytes(StateContext::File, &cold).unwrap();
    pad(&mut linked, GbQuadSeat::C);
    slice(&mut linked, ExecutionPhase::Retained);
    assert_eq!(
        linked.system().gb_quad_peek(GbQuadSeat::C, 0xa000),
        Some(0x42)
    );
    assert!(linked.take_save_write(GbQuadSeat::C).is_none());
}

#[derive(Default)]
struct Audio {
    first: u64,
    frames: Vec<[i16; 2]>,
}

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        self.first = batch.first;
        self.frames.extend_from_slice(batch.frames);
    }
}

struct Discard;
impl EffectSink for Discard {
    fn stage(&mut self, _: Effect) {}
}

fn render(session: &mut GbQuadSession) -> Audio {
    let mut audio = Audio::default();
    let mut outputs = FrameOutputs {
        video: VideoOut::None,
        audio: &mut audio,
        effects: &mut Discard,
    };
    assert_eq!(
        session.run_frame(
            RunControl {
                video: true,
                audio: true,
                audio_never_needed: false,
                phase: ExecutionPhase::Retained
            },
            &mut outputs,
        ),
        RunOutcome::FrameDone
    );
    match outputs.video {
        VideoOut::Software(frame) => assert_eq!((frame.width, frame.height), (328, 296)),
        _ => panic!("missing quad picture"),
    }
    audio
}

#[test]
fn focus_switches_on_one_sample_grid_and_empty_focus_is_silent() {
    let mut linked = session(
        GbQuadSeat::ALL.map(|id| (id == GbQuadSeat::A).then(|| seat(&[0x18, 0xfe], false))),
    );
    let mut next = 0;
    for focus in GbQuadSeat::ALL {
        option(&mut linked, GB_AUDIO_FOCUS_KEY, focus.key());
        assert_eq!(
            linked.options().value(GB_AUDIO_FOCUS_KEY),
            Some(focus.key())
        );
        let audio = render(&mut linked);
        assert_eq!(audio.first, next);
        assert!((803..=804).contains(&audio.frames.len()));
        if focus != GbQuadSeat::A {
            assert!(audio.frames.iter().all(|&sample| sample == [0; 2]));
        }
        next += audio.frames.len() as u64;
        assert_eq!(linked.system().gb_quad_pcm_positions()[0], Some(next));
    }
}

#[test]
fn occupied_audio_focus_matches_each_seats_canonical_pcm() {
    #[derive(Default)]
    struct AudioBySeat([Audio; 4]);
    impl GbQuadOutput for AudioBySeat {
        fn pcm(&mut self, seat: GbQuadSeat, batch: top_core::av::PcmBatch<'_>) {
            let buffer = &mut self.0[seat as usize];
            if buffer.frames.is_empty() {
                buffer.first = batch.first;
            }
            buffer.frames.extend_from_slice(batch.frames);
        }
    }

    let seats = || {
        GbQuadSeat::ALL.map(|seat_id| {
            Some(seat(
                &[
                    0x3e,
                    0,
                    0xe0,
                    0x26,
                    0x3e,
                    0x80,
                    0xe0,
                    0x26, // Reset and power on the APU.
                    0x3e,
                    0x11 * seat_id as u8,
                    0xe0,
                    0x24, // Distinct output gain per seat.
                    0x3e,
                    0x11,
                    0xe0,
                    0x25, // Route pulse 1 to both sides.
                    0x3e,
                    0x80,
                    0xe0,
                    0x11,
                    0x3e,
                    0xf0,
                    0xe0,
                    0x12, // Duty and envelope.
                    0x3e,
                    0,
                    0xe0,
                    0x13,
                    0x3e,
                    0x87,
                    0xe0,
                    0x14, // Trigger pulse 1.
                    0x18,
                    0xfe,
                ],
                false,
            ))
        })
    };
    let mut linked = session(seats());
    let mut reference =
        System::<GbQuad>::gb_quad_from_seats(seats(), Dmg07Options::default(), NonZeroU64::MIN)
            .unwrap();

    for focus in GbQuadSeat::ALL {
        let mut expected = AudioBySeat::default();
        let target = reference.gb_quad_next_cut();
        assert!(
            matches!(reference.gb_quad_run(&mut Play, target, &mut expected), CoreOutcome::Reached(cut) if cut == target)
        );
        let i = focus as usize;
        let from_prior = if focus == GbQuadSeat::C {
            let switch = Time::gb(linked.cut().edge + 100_001);
            assert_eq!(
                linked.advance_to(switch, ExecutionPhase::Retained),
                Ok(false)
            );
            let position = linked.system().gb_quad_pcm_positions()[i].unwrap();
            usize::try_from(position - expected.0[i].first).unwrap()
        } else {
            0
        };
        linked.set_audio_focus(focus);
        let audio = render(&mut linked);
        assert_eq!(audio.first, expected.0[i].first);
        if from_prior != 0 {
            assert_eq!(
                audio.frames[..from_prior],
                expected.0[i - 1].frames[..from_prior]
            );
        }
        assert_eq!(
            audio.frames[from_prior..],
            expected.0[i].frames[from_prior..]
        );
        assert_ne!(audio.frames, expected.0[(i + 1) % 4].frames);
    }
}

#[test]
fn movie_replays_cable_changes_and_controller_admissions_and_load_is_atomic() {
    let mut linked = session(battery_seats());
    linked.begin_movie().unwrap();
    option(&mut linked, GB_QUAD_CABLE_KEYS[0], "disconnected");
    pad(&mut linked, GbQuadSeat::C);
    slice(&mut linked, ExecutionPhase::Retained);
    option(&mut linked, GB_QUAD_CABLE_KEYS[0], "connected");
    slice(&mut linked, ExecutionPhase::Retained);
    let movie = linked.finish_movie().unwrap();
    assert_eq!(movie.entries().len(), 3);
    let expected = linked.save_bytes().unwrap();
    let mut replay = session(battery_seats());
    movie.restore_start(&mut replay).unwrap();
    let mut cursor = 0;
    movie
        .replay_to(&mut replay, &mut cursor, Time::gb(2 * QUAD_DELIVERY_TICKS))
        .unwrap();
    assert_eq!(cursor, movie.entries().len());
    assert_eq!(replay.save_bytes().unwrap(), expected);
    assert!(replay.take_save_write(GbQuadSeat::C).is_none());

    let mut corrupt = expected.clone();
    corrupt[0] ^= 8;
    assert!(replay.load_bytes(StateContext::File, &corrupt).is_err());
    assert_eq!(replay.save_bytes().unwrap(), expected);
}

#[test]
fn a_rewind_goes_back_on_every_seat_and_repeats_the_same_play() {
    let mut linked = session(battery_seats());
    assert_eq!(linked.rewind(1), Err(StateError::Unsupported));
    assert!(!linked.configure_rewind(64, 8));
    assert!(linked.configure_rewind(32 << 20, 8));
    linked.capture_rewind().unwrap().unwrap();
    let mut cuts = vec![(linked.cut(), linked.save_bytes().unwrap())];
    // Each field, another seat makes its one change to battery RAM.
    for seat in GbQuadSeat::ALL {
        pad(&mut linked, seat);
        slice(&mut linked, ExecutionPhase::Retained);
        let job = linked.capture_rewind().unwrap().unwrap();
        if seat != GbQuadSeat::C
            && let Some(packed) = job.compress()
        {
            assert!(linked.accept_rewind(packed));
        }
        let write = linked.take_save_write(seat).unwrap();
        assert_eq!(write.bytes[0], 0x42);
        linked.acknowledge_save(seat, write.id, WriteAck::Complete);
        cuts.push((linked.cut(), linked.save_bytes().unwrap()));
    }
    assert!(linked.capture_rewind().unwrap().is_none());
    assert_eq!(linked.rewind_available(), 4);
    assert_eq!(linked.rewind(5), Err(StateError::Invalid));

    // Before the changes of seats C and D.
    linked.rewind(2).unwrap();
    assert_eq!(linked.cut(), cuts[2].0);
    assert_eq!(linked.save_bytes().unwrap(), cuts[2].1);
    assert_eq!(linked.rewind_available(), 2);
    for seat in [GbQuadSeat::A, GbQuadSeat::B] {
        assert!(linked.take_save_write(seat).is_none());
    }
    // Their files hold the change, so the older image is saved again.
    for seat in [GbQuadSeat::C, GbQuadSeat::D] {
        let write = linked.take_save_write(seat).unwrap();
        assert_ne!(write.bytes[0], 0x42);
        linked.acknowledge_save(seat, write.id, WriteAck::Complete);
    }
    for (seat, (cut, state)) in [GbQuadSeat::C, GbQuadSeat::D].into_iter().zip(&cuts[3..]) {
        pad(&mut linked, seat);
        slice(&mut linked, ExecutionPhase::Retained);
        assert_eq!(linked.cut(), *cut);
        assert_eq!(linked.save_bytes().unwrap(), *state);
    }

    // Speculative play leaves no cut, and a loaded state starts again.
    slice(&mut linked, ExecutionPhase::Speculative);
    assert!(linked.capture_rewind().unwrap().is_none());
    linked
        .load_bytes(StateContext::SameInstance, &cuts[1].1)
        .unwrap();
    assert_eq!(linked.rewind_available(), 0);
}

#[test]
fn a_clock_change_belongs_to_one_console_and_replays() {
    use top_core::gb::CartInspect as _;

    let clock = |port, act| HostEvent {
        at: None,
        kind: HostEventKind::Clock {
            path: DevicePath::port(port),
            act,
        },
    };
    let open = || session(std::array::from_fn(|port| (port % 2 == 0).then(clock_seat)));
    let mut linked = open();
    linked.begin_movie().unwrap();
    slice(&mut linked, ExecutionPhase::Retained);
    linked.push_event(clock(2, ClockAct::Advance(60))).unwrap();
    for (port, act) in [
        (0, ClockAct::Set(CivilTime::Y2000)),
        (1, ClockAct::Advance(60)),
        (4, ClockAct::Advance(60)),
        (u32::MAX, ClockAct::Advance(60)),
    ] {
        assert_eq!(
            linked.push_event(clock(port, act)),
            Err(EventError::Unsupported)
        );
    }
    let minutes = |seat| {
        let cart = linked.system().gb_quad_cart(seat).unwrap();
        cart.rtc_snapshot().unwrap().live[1]
    };
    assert_eq!((minutes(GbQuadSeat::A), minutes(GbQuadSeat::C)), (0, 1));
    let readings = linked.clock_readings();
    let shown: Vec<_> = readings
        .iter()
        .map(|clock| (clock.path, clock.value))
        .collect();
    assert_eq!(
        shown,
        [
            (DevicePath::port(0), ClockValue::Counter(0)),
            (DevicePath::port(2), ClockValue::Counter(60)),
        ]
    );
    slice(&mut linked, ExecutionPhase::Retained);
    let movie = linked.finish_movie().unwrap();
    assert_eq!(movie.entries().len(), 1);
    let mut replay = open();
    movie.restore_start(&mut replay).unwrap();
    movie
        .replay_to(&mut replay, &mut 0, Time::gb(2 * QUAD_DELIVERY_TICKS))
        .unwrap();
    assert_eq!(replay.save_bytes().unwrap(), linked.save_bytes().unwrap());
}
