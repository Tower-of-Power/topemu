// SPDX-License-Identifier: MPL-2.0
use std::num::NonZeroU64;

use sha2::{Digest, Sha256};

use top_core::{
    Play, RunOutcome as CoreOutcome, System, av,
    gb::{
        Gb, GbConfig, GbExt, GbPairExt,
        pair::{
            CartIr, GbPair, GbPairOptions, GbPairOutput, GbSeat, IrRoute, LcdState,
            PAIR_DELIVERY_TICKS, SerialTopology,
        },
    },
};
use top_host_api::{
    AudioSink, CoreSession, DevicePath, Effect, EffectKind, EffectSink, EventError, ExecutionPhase,
    FrameOutputs, HostEvent, HostEventKind, PcmBatch, RunControl, RunOutcome, StateContext,
    StateError, Time, VideoOut,
    clock::{CivilTime, ClockAct, ClockValue},
};
use top_session::{
    WriteAck,
    gb_pair::{GB_AUDIO_FOCUS_KEY, GbPairSession, printed_page_png, printer_paper},
};

fn seat(code: &[u8], cgb: bool, mapper: u8, ram: u8) -> System<Gb> {
    let mut rom = vec![0; 0x8000];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    // Send A in SB, wait until the internal transfer finishes, then return.
    rom[0x103..0x110].copy_from_slice(&[
        0xe0, 1, 0x3e, 0x81, 0xe0, 2, 0xf0, 2, 0xcb, 0x7f, 0x20, 0xfa, 0xc9,
    ]);
    if cgb {
        rom[0x143] = 0x80;
    }
    rom[0x147] = mapper;
    rom[0x149] = ram;
    rom[0x150..0x150 + code.len()].copy_from_slice(code);
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    let config = if cgb {
        GbConfig::cgb_handover()
    } else {
        GbConfig::dmg_handover()
    };
    System::gb_power_on(config, rom.into_boxed_slice(), None, NonZeroU64::MIN).unwrap()
}

fn paired(seats: [System<Gb>; 2], options: GbPairOptions) -> System<GbPair> {
    System::gb_pair_from_seats(seats, options, NonZeroU64::MIN).unwrap()
}

fn link(cgb: bool, sc_a: u8, sc_b: u8) -> System<GbPair> {
    let code = |data, sc| [0x3e, data, 0xe0, 1, 0x3e, sc, 0xe0, 2, 0x18, 0xfe];
    paired(
        [
            seat(&code(0xa6, sc_a), cgb, 0, 0),
            seat(&code(0x59, sc_b), false, 0, 0),
        ],
        GbPairOptions::default(),
    )
}

#[test]
fn audio_focus_option_reports_the_selected_seat() {
    let mut session = GbPairSession::from_gb_pair_system(link(false, 0x81, 0x80));
    let options = session.options();
    assert_eq!(options.schema()[0].key, GB_AUDIO_FOCUS_KEY);
    assert_eq!(options.value(GB_AUDIO_FOCUS_KEY), Some("a"));

    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Option {
                key: GB_AUDIO_FOCUS_KEY.into(),
                value: "b".into(),
            },
        })
        .unwrap();
    assert_eq!(session.options().value(GB_AUDIO_FOCUS_KEY), Some("b"));
}

fn advance(pair: &mut System<GbPair>, to: u64, output: &mut impl GbPairOutput) {
    assert!(matches!(
        pair.gb_pair_run(&mut Play, Time::gb(to), output),
        CoreOutcome::Reached(cut) if cut == Time::gb(to)
    ));
}

#[derive(Default, Debug, Eq, PartialEq)]
struct Output {
    audio: [Vec<[i16; 2]>; 2],
    pictures: [Vec<(u64, u64)>; 2],
}

impl GbPairOutput for Output {
    fn pcm(&mut self, seat: GbSeat, batch: av::PcmBatch<'_>) {
        let frames = &mut self.audio[seat as usize];
        assert_eq!(batch.first, frames.len() as u64);
        frames.extend_from_slice(batch.frames);
    }

    fn picture(&mut self, seat: GbSeat, boundary: top_core::gb::GbFrameBoundary, pixels: &[u8]) {
        self.pictures[seat as usize].push((boundary.at, top_state::xxh64(0, pixels)));
    }
}

fn state(pair: &System<GbPair>) -> Vec<u8> {
    let mut bytes = vec![0; pair.gb_pair_state_len()];
    pair.gb_pair_encode(&mut bytes, &mut pair.state_scratch())
        .unwrap();
    bytes
}

#[test]
fn cable_exchange_is_split_invariant_and_loads_a_mid_byte_cut() {
    let mut full = link(false, 0x81, 0x80);
    let mut split = link(false, 0x81, 0x80);
    let mut full_output = Output::default();
    let mut split_output = Output::default();
    advance(&mut full, PAIR_DELIVERY_TICKS, &mut full_output);
    advance(&mut split, 6001, &mut split_output);
    assert_ne!(split.gb_pair_peek(GbSeat::A, 0xff01), 0x59);
    let prefix = state(&split);
    let mut restored = link(false, 0x81, 0x80);
    let mut scratch = restored.state_scratch();
    restored.gb_pair_decode(&prefix, &mut scratch).unwrap();
    advance(&mut split, PAIR_DELIVERY_TICKS, &mut split_output);
    advance(&mut restored, PAIR_DELIVERY_TICKS, &mut ());
    assert_eq!(full_output, split_output);
    assert_eq!(full_output.audio[0].len(), 803);
    assert_eq!(state(&full), state(&split));
    assert_eq!(state(&full), state(&restored));
    assert_eq!(full.gb_pair_peek(GbSeat::A, 0xff01), 0x59);
    assert_eq!(full.gb_pair_peek(GbSeat::B, 0xff01), 0xa6);
    assert_eq!(full.gb_pair_peek(GbSeat::A, 0xff0f) & 8, 8);
    assert_eq!(full.gb_pair_peek(GbSeat::B, 0xff0f) & 8, 8);
}

#[test]
fn dual_master_fast_external_and_unplug_are_distinct() {
    let mut dual = link(false, 0x81, 0x81);
    advance(&mut dual, 30_000, &mut ());
    assert_eq!(
        GbSeat::ALL.map(|seat| dual.gb_pair_peek(seat, 0xff01)),
        [0xff; 2]
    );

    let mut fast = link(true, 0x83, 0x80);
    advance(&mut fast, 2000, &mut ());
    assert_eq!(fast.gb_pair_peek(GbSeat::A, 0xff01), 0x59);
    assert_eq!(fast.gb_pair_peek(GbSeat::B, 0xff01), 0xa6);

    let mut disconnected = link(false, 0x81, 0x80);
    advance(&mut disconnected, 6001, &mut ());
    disconnected.gb_pair_set_cable(false).unwrap();
    let partial = disconnected.gb_pair_peek(GbSeat::B, 0xff01);
    advance(&mut disconnected, 30_000, &mut ());
    assert_eq!(disconnected.gb_pair_peek(GbSeat::B, 0xff01), partial);
    assert_eq!(disconnected.gb_pair_peek(GbSeat::B, 0xff02) & 0x80, 0x80);
    assert_eq!(disconnected.gb_pair_peek(GbSeat::A, 0xff01) & 0x0f, 0x0f);
}

#[test]
fn double_speed_fast_master_clocks_a_dmg_slave_after_stop() {
    // Arm KEY1, perform STOP, and send $a6 on the fast CGB divider tap.
    let master = [
        0x3e, 1, 0xe0, 0x4d, 0x10, 0, 0x3e, 0xa6, 0xe0, 1, 0x3e, 0x83, 0xe0, 2, 0x18, 0xfe,
    ];
    let slave = [0x3e, 0x59, 0xe0, 1, 0x3e, 0x80, 0xe0, 2, 0x18, 0xfe];
    let mut system = paired(
        [seat(&master, true, 0, 0), seat(&slave, false, 0, 0)],
        GbPairOptions::default(),
    );
    advance(&mut system, 100_000, &mut ());
    assert_eq!(system.gb_pair_peek(GbSeat::B, 0xff02) & 0x80, 0x80);
    advance(&mut system, PAIR_DELIVERY_TICKS, &mut ());
    assert_eq!(system.gb_pair_peek(GbSeat::A, 0xff4d) & 0x80, 0x80);
    assert_eq!(system.gb_pair_peek(GbSeat::A, 0xff01), 0x59);
    assert_eq!(system.gb_pair_peek(GbSeat::B, 0xff01), 0xa6);
}

#[test]
fn optical_routing_works_without_a_cable() {
    // Seat A waits for the CGB receiver to warm, then drives its HuC1 LED.
    let mut emitter = vec![0x01, 0x40, 0x08, 0x0b, 0x78, 0xb1, 0x20, 0xfb];
    emitter.extend_from_slice(&[
        0x3e, 0x0e, 0xea, 0x00, 0x00, 0x3e, 1, 0xea, 0x00, 0xa0, 0x18, 0xfe,
    ]);
    let receiver = [0x3e, 0xc0, 0xe0, 0x56, 0x18, 0xfe];
    let boot = |route| {
        paired(
            [seat(&emitter, false, 0xff, 2), seat(&receiver, true, 0, 0)],
            GbPairOptions {
                serial: SerialTopology::Disconnected,
                infrared: route,
                ..GbPairOptions::default()
            },
        )
    };
    let mut dark = boot(IrRoute::Disconnected);
    let mut lit = boot(IrRoute::PairFacing);
    assert_eq!(lit.gb_pair_ir(GbSeat::A).cartridge, CartIr::HuC1);
    assert!(!lit.gb_pair_ir(GbSeat::A).cgb_rp);
    assert!(lit.gb_pair_ir(GbSeat::B).cgb_rp);
    for pair in [&mut dark, &mut lit] {
        advance(pair, PAIR_DELIVERY_TICKS, &mut ());
    }
    assert_eq!(dark.gb_pair_peek(GbSeat::B, 0xff56) & 2, 2);
    assert_eq!(lit.gb_pair_peek(GbSeat::B, 0xff56) & 2, 0);
    advance(&mut lit, PAIR_DELIVERY_TICKS + 50_100, &mut ());
    assert_eq!(lit.gb_pair_peek(GbSeat::B, 0xff56) & 2, 2);
}

#[derive(Default)]
struct Effects(Vec<Effect>);
impl EffectSink for Effects {
    fn stage(&mut self, effect: Effect) {
        self.0.push(effect);
    }
}

fn print_rom() -> Vec<u8> {
    let mut code = vec![0xaf, 0xe0, 0x40]; // LCD off while sending packets.
    for packet in [
        &[1, 0, 0, 0][..],
        &[4, 1, 6, 0, 0xff, 0xff, 0xff, 0xff, 0xbc, 0xff],
        &[2, 0, 4, 0, 1, 0x11, 0xe4, 0x40],
    ] {
        let sum = packet.iter().map(|&b| u16::from(b)).sum::<u16>();
        for byte in [0x88, 0x33]
            .into_iter()
            .chain(packet.iter().copied())
            .chain(sum.to_le_bytes())
            .chain([0, 0])
        {
            code.extend_from_slice(&[0x3e, byte, 0xcd, 0x03, 0x01]);
        }
    }
    code.extend_from_slice(&[0x18, 0xfe]);
    code
}

fn next(session: &mut GbPairSession, phase: ExecutionPhase, effects: &mut Effects) {
    let cut = session.system().gb_pair_next_cut();
    assert!(session.advance_to(cut, phase, effects).unwrap());
}

fn run_retained(session: &mut GbPairSession, effects: &mut Effects) {
    struct Silent;
    impl AudioSink for Silent {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }
    let mut out = FrameOutputs {
        audio: &mut Silent,
        video: VideoOut::None,
        effects,
    };
    let result = session.run_frame(
        RunControl {
            video: true,
            audio: true,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        },
        &mut out,
    );
    assert_eq!(result, RunOutcome::FrameDone);
    assert!(matches!(out.video, VideoOut::Software(_)));
}

#[test]
fn confirmed_printer_output_survives_reload_without_reprinting() {
    let mut session = GbPairSession::from_gb_pair_system(paired(
        [
            seat(&print_rom(), false, 0, 0),
            seat(&[0x18, 0xfe], false, 0, 0),
        ],
        GbPairOptions {
            serial: SerialTopology::Printer(GbSeat::A),
            ..GbPairOptions::default()
        },
    ));
    let mut effects = Effects::default();
    let start = session.save_bytes().unwrap();
    for _ in 0..3 {
        next(&mut session, ExecutionPhase::Speculative, &mut effects);
    }
    assert!(effects.0.is_empty());
    session
        .load_bytes(StateContext::SameInstance, &start)
        .unwrap();
    session.begin_movie().unwrap();
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: 1,
                buttons: 0x100,
            },
        })
        .unwrap();
    session.set_run_ahead(true);
    for _ in 0..2 {
        run_retained(&mut session, &mut effects);
        assert!(effects.0.is_empty());
    }
    run_retained(&mut session, &mut effects);
    assert_eq!(
        session.system().gb_pair_lcd(GbSeat::A).state,
        LcdState::Blanked
    );
    let [effect] = effects.0.as_slice() else {
        panic!("expected exactly one print")
    };
    let EffectKind::GbPrintedPage(page) = &effect.kind else {
        panic!("expected a printer page")
    };
    assert_eq!(page.pixels, vec![3; 160 * 8]);
    let digest = Sha256::digest(&page.pixels);
    assert_eq!(
        format!("{digest:x}"),
        "aaaae069fa6bc024657fb2f25822c9942094ad8f479abf6884ae09fab79e3686"
    );
    let paper = printer_paper(page).unwrap();
    assert_eq!(paper.height, 24);
    assert_eq!(&paper.pixels[..160], &[255; 160]);
    assert_eq!(&paper.pixels[160 * 8..160 * 9], &[0; 160]);
    let png = printed_page_png(page).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&png[16..24], &[0, 0, 0, 160, 0, 0, 0, 24]);
    let end = session.cut();
    let expected = session.save_bytes().unwrap();
    let movie = session.finish_movie().unwrap();
    movie.restore_start(&mut session).unwrap();
    movie.replay_to(&mut session, &mut 0, end).unwrap();
    assert_eq!(session.save_bytes().unwrap(), expected);
    session.load_bytes(StateContext::File, &start).unwrap();
    for _ in 0..3 {
        next(&mut session, ExecutionPhase::Retained, &mut effects);
    }
    assert_eq!(effects.0.len(), 1);
}

#[test]
fn identical_carts_own_independent_battery_slots() {
    // Select P1 directions, store their distinct readback into battery RAM.
    let code = [
        0x3e, 0x0a, 0xea, 0, 0, 0x3e, 0x20, 0xe0, 0, 0, 0, 0xf0, 0, 0xea, 0, 0xa0, 0x18, 0xfe,
    ];
    let mut session = GbPairSession::from_gb_pair_system(paired(
        [seat(&code, false, 3, 2), seat(&code, false, 3, 2)],
        GbPairOptions::default(),
    ));
    let a = session.battery_save_filename(GbSeat::A).unwrap();
    let b = session.battery_save_filename(GbSeat::B).unwrap();
    assert_eq!(b, format!("{}-link-b.sav", a.strip_suffix(".sav").unwrap()));
    session
        .push_event(HostEvent {
            at: None,
            kind: HostEventKind::Pad {
                port: 1,
                buttons: 1 << 7,
            },
        })
        .unwrap();
    let initial = session.save_bytes().unwrap();
    next(
        &mut session,
        ExecutionPhase::Speculative,
        &mut Effects::default(),
    );
    assert!(session.take_save_write(GbSeat::A).is_none());
    session
        .load_bytes(StateContext::SameInstance, &initial)
        .unwrap();
    next(
        &mut session,
        ExecutionPhase::Retained,
        &mut Effects::default(),
    );
    let a = session.take_save_write(GbSeat::A).unwrap();
    let b = session.take_save_write(GbSeat::B).unwrap();
    assert_eq!(a.id, b.id);
    assert_ne!(a.bytes[0], b.bytes[0]);
    session.acknowledge_save(GbSeat::B, b.id, WriteAck::Incomplete);
    assert_eq!(session.take_save_write(GbSeat::B).unwrap().bytes, b.bytes);
    assert!(session.take_save_write(GbSeat::A).is_none());

    let mut invalid = session.save_bytes().unwrap();
    let retained = invalid.clone();
    invalid[24] ^= 0x80;
    assert!(session.load_bytes(StateContext::File, &invalid).is_err());
    assert_eq!(session.save_bytes().unwrap(), retained);
}

#[test]
fn a_pair_rewind_goes_back_on_both_seats_and_repeats_the_same_play() {
    // Store the readback of the P1 directions in battery RAM, in a loop.
    let code = [
        0x3e, 0x0a, 0xea, 0, 0, 0x3e, 0x20, 0xe0, 0, 0xf0, 0, 0xea, 0, 0xa0, 0x18, 0xf9,
    ];
    let mut session = GbPairSession::from_gb_pair_system(paired(
        [seat(&code, false, 3, 2), seat(&code, true, 3, 2)],
        GbPairOptions::default(),
    ));
    let play = |session: &mut GbPairSession, field: usize| {
        // Up, down, left and right. The seats never hold the same one.
        for (port, turn) in [(0, field), (1, field + 1)] {
            let kind = HostEventKind::Pad {
                port,
                buttons: 1 << (4 + turn % 4),
            };
            session.push_event(HostEvent { at: None, kind }).unwrap();
        }
        run_retained(session, &mut Effects::default());
    };
    let saves = |session: &mut GbPairSession| {
        GbSeat::ALL.map(|seat| {
            let write = session.take_save_write(seat).unwrap();
            session.acknowledge_save(seat, write.id, WriteAck::Complete);
            write.bytes
        })
    };

    assert_eq!(session.rewind(1), Err(StateError::Unsupported));
    assert!(!session.configure_rewind(64, 8));
    assert!(!session.configure_rewind(16 << 20, 0));
    assert!(session.configure_rewind(16 << 20, 8));
    let mut cuts = vec![(session.cut(), session.save_bytes().unwrap(), None)];
    session.capture_rewind().unwrap().unwrap();
    for field in 0..5 {
        play(&mut session, field);
        let job = session.capture_rewind().unwrap().unwrap();
        // Half of the history stays raw, as with a busy worker.
        if field % 2 == 0
            && let Some(packed) = job.compress()
        {
            assert!(session.accept_rewind(packed));
        }
        let images = saves(&mut session);
        assert_ne!(images[0], images[1]);
        let shown = (session.digests().unwrap(), images);
        cuts.push((session.cut(), session.save_bytes().unwrap(), Some(shown)));
    }
    assert!(session.capture_rewind().unwrap().is_none());
    assert_eq!(session.rewind_storage().0, 6);
    assert_eq!(session.rewind_available(), 5);
    assert_eq!(session.rewind(6), Err(StateError::Invalid));

    // One cut back, then two more.
    for (fields, index) in [(1, 4), (2, 2)] {
        session.begin_movie().unwrap();
        session.rewind(fields).unwrap();
        assert!(session.finish_movie().is_none());
        let (cut, state, shown) = &cuts[index];
        assert_eq!(session.cut(), *cut);
        assert_eq!(session.save_bytes().unwrap(), *state);
        assert_eq!(session.rewind_available(), index);
        // The files on disk hold a newer cut, so both seats save again.
        assert_eq!(saves(&mut session), shown.as_ref().unwrap().1);
    }
    for (field, (cut, state, shown)) in (2..).zip(&cuts[3..]) {
        play(&mut session, field);
        let (digests, images) = shown.as_ref().unwrap();
        assert_eq!(session.cut(), *cut);
        assert_eq!(session.save_bytes().unwrap(), *state);
        assert_eq!(session.digests().unwrap(), *digests);
        assert_eq!(saves(&mut session), *images);
    }

    // A loaded state starts a new history.
    session
        .load_bytes(StateContext::SameInstance, &cuts[1].1)
        .unwrap();
    assert_eq!(session.rewind_available(), 0);
    session.disable_rewind();
    assert!(session.capture_rewind().unwrap().is_none());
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
    let code = [0x18, 0xfe];
    let open = || {
        GbPairSession::from_gb_pair_system(paired(
            [seat(&code, false, 0x10, 2), seat(&code, false, 0xfd, 0)],
            GbPairOptions::default(),
        ))
    };
    let mut session = open();
    session.begin_movie().unwrap();
    run_retained(&mut session, &mut Effects::default());
    let date = ClockAct::Set(CivilTime::Y2000);
    session.push_event(clock(0, ClockAct::Advance(60))).unwrap();
    session.push_event(clock(1, date)).unwrap();
    let minutes = |seat| {
        let cart = session.system().gb_pair_cart(seat);
        cart.rtc_snapshot().map(|rtc| rtc.live[1])
    };
    assert_eq!(minutes(GbSeat::A), Some(1));
    let readings = session.clock_readings();
    let shown: Vec<_> = readings
        .iter()
        .map(|clock| (clock.path, clock.value))
        .collect();
    assert_eq!(
        shown,
        [
            (DevicePath::port(0), ClockValue::Counter(60)),
            (
                DevicePath::port(1),
                ClockValue::Date(Some(CivilTime::Y2000))
            ),
        ]
    );
    for event in [
        clock(0, date),
        clock(2, date),
        HostEvent {
            at: None,
            kind: HostEventKind::Clock {
                path: DevicePath::CONSOLE,
                act: date,
            },
        },
    ] {
        assert_eq!(session.push_event(event), Err(EventError::Unsupported));
    }
    run_retained(&mut session, &mut Effects::default());
    let movie = session.finish_movie().unwrap();
    assert_eq!(movie.entries().len(), 2);
    let mut replay = open();
    movie.restore_start(&mut replay).unwrap();
    let mut cursor = 0;
    movie
        .replay_to(&mut replay, &mut cursor, session.cut())
        .unwrap();
    assert_eq!(replay.save_bytes().unwrap(), session.save_bytes().unwrap());
}
