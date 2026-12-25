// SPDX-License-Identifier: MPL-2.0
//! The Mobile Adapter GB on one seat of a Game Boy pair, driven by a program
//! that runs on the console. All data is synthetic.
use std::num::NonZeroU64;

use top_core::{
    Play, RunOutcome as CoreOutcome, System,
    gb::{
        Gb, GbConfig, GbExt, GbPairExt,
        pair::{Adapter, Fitting, GbPair, GbPairOptions, GbSeat, Phone, SerialTopology},
    },
};
use top_host_api::{
    AudioSink, CoreSession, Effect, EffectSink, ExecutionPhase, FrameOutputs, HostEvent,
    HostEventKind, PcmBatch, RunControl, RunOutcome, StateContext, Time, VideoOut,
};
use top_session::WriteAck;
use top_session::gb_pair::{GbPairSession, ServiceAnswer, ServiceEvent, mobile_save_filename};

const BLUE: Fitting = Fitting {
    adapter: Adapter::Blue,
    phone: Phone::NoService,
};
const BEGIN_REPLY: &[u8] = b"\x99\x66\x90\x00\x00\x08NINTENDO\x02\xf7";
/// Where the program stores the byte that each transfer returned.
const RECEIVED: u16 = 0xc000;
/// Long enough for every script here.
const END: u64 = 280_000;

/// A Game Boy Color that runs `code` with `script` at `$0200`.
fn boot(code: &[u8], script: &[u8]) -> System<Gb> {
    let mut rom = vec![0; 0x8000];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    rom[0x143] = 0x80;
    rom[0x150..0x150 + code.len()].copy_from_slice(code);
    rom[0x200..0x200 + script.len()].copy_from_slice(script);
    rom[0x14d] = rom[0x134..0x14d]
        .iter()
        .fold(0u8, |sum, &byte| sum.wrapping_sub(byte).wrapping_sub(1));
    System::gb_power_on(
        GbConfig::cgb_handover(),
        rom.into_boxed_slice(),
        None,
        NonZeroU64::MIN,
    )
    .unwrap()
}

/// Sends `script` at the fast rate, stores every byte that returns, and stops.
fn console(script: &[u8]) -> System<Gb> {
    let code = [
        0x21,
        0x00,
        0xc0, // LD HL,$C000
        0x11,
        0x00,
        0x02, // LD DE,$0200
        0x06,
        u8::try_from(script.len()).unwrap(), // LD B,length
        0x1a,
        0x13, // LD A,(DE) / INC DE
        0xe0,
        0x01,
        0x3e,
        0x83,
        0xe0,
        0x02, // send A with SC = $83
        0xf0,
        0x02,
        0xcb,
        0x7f,
        0x20,
        0xfa, // wait for the end
        0xf0,
        0x01,
        0x22, // LDH A,(SB) / LD (HL+),A
        0x05,
        0x20,
        0xec, // DEC B / JR NZ to LD A,(DE)
        0x18,
        0xfe,
    ];
    boot(&code, script)
}

/// Like [`console`], for a long script. It stores no idle byte (`$D2`) while
/// it sends, and one at the end.
fn long_console(script: &[u8]) -> System<Gb> {
    let [low, high] = u16::try_from(script.len()).unwrap().to_le_bytes();
    let code = [
        0x21, 0x00, 0xc0, // LD HL,$C000
        0x11, 0x00, 0x02, // LD DE,$0200
        0x01, low, high, // LD BC,length
        0x1a, 0x13, // LD A,(DE) / INC DE
        0xe0, 0x01, 0x3e, 0x83, 0xe0, 0x02, // send A with SC = $83
        0xf0, 0x02, 0xcb, 0x7f, 0x20, 0xfa, // wait for the end
        0xf0, 0x01, 0xfe, 0xd2, // LDH A,(SB) / CP $D2
        0x28, 0x01, 0x22, // JR Z past LD (HL+),A
        0x0b, 0x78, 0xb1, // DEC BC / LD A,B / OR C
        0x20, 0xe6, // JR NZ to LD A,(DE)
        0x36, 0xd2, // LD (HL),$D2
        0x18, 0xfe,
    ];
    boot(&code, script)
}

fn packet(command: u8, data: &[u8]) -> Vec<u8> {
    let mut bytes = vec![command, 0, 0, u8::try_from(data.len()).unwrap()];
    bytes.extend_from_slice(data);
    let sum = bytes.iter().map(|&b| u16::from(b)).sum::<u16>();
    [
        &[0x99, 0x66][..],
        &bytes[..],
        &sum.to_be_bytes()[..],
        &[0x80, 0][..],
    ]
    .concat()
}

fn begin_script() -> Vec<u8> {
    let mut script = packet(0x10, b"NINTENDO");
    script.extend_from_slice(&[0x4b; 80]);
    script
}

fn pair(script: &[u8], serial: SerialTopology, mobile: Fitting) -> System<GbPair> {
    System::gb_pair_from_seats(
        [console(script), console(script)],
        GbPairOptions {
            serial,
            mobile,
            ..GbPairOptions::default()
        },
        NonZeroU64::MIN,
    )
    .unwrap()
}

fn advance(pair: &mut System<GbPair>, to: u64) {
    assert!(matches!(
        pair.gb_pair_run(&mut Play, Time::gb(to), &mut ()),
        CoreOutcome::Reached(cut) if cut == Time::gb(to)
    ));
}

fn state(pair: &System<GbPair>) -> Vec<u8> {
    let mut bytes = vec![0; pair.gb_pair_state_len()];
    pair.gb_pair_encode(&mut bytes, &mut pair.state_scratch())
        .unwrap();
    bytes
}

fn received(pair: &System<GbPair>, seat: GbSeat, count: usize) -> Vec<u8> {
    (RECEIVED..)
        .take(count)
        .map(|addr| pair.gb_pair_peek(seat, addr))
        .collect()
}

#[test]
fn a_console_opens_a_session_and_its_peer_has_no_adapter() {
    let script = begin_script();
    for seat in GbSeat::ALL {
        let mut pair = pair(&script, SerialTopology::MobileAdapter(seat), BLUE);
        advance(&mut pair, END);
        let bytes = received(&pair, seat, script.len());
        assert_eq!(bytes[..16], [0xd2; 16]);
        assert_eq!(bytes[16..18], [0x88, 0x90]);
        let start = bytes.iter().position(|&byte| byte == 0x99).unwrap();
        assert!(bytes[18..start].iter().all(|&byte| byte == 0xd2));
        assert!(start > 19);
        assert_eq!(&bytes[start..start + 16], BEGIN_REPLY);
        assert_eq!(bytes[start + 16..start + 19], [0x88, 0, 0xd2]);
        assert_eq!(received(&pair, seat.peer(), 18), [0xff; 18]);
    }
}

#[test]
fn cuts_and_reloads_in_the_middle_of_a_byte_change_nothing() {
    let script = begin_script();
    let topology = SerialTopology::MobileAdapter(GbSeat::A);
    let mut whole = pair(&script, topology, BLUE);
    advance(&mut whole, END);
    let mut split = pair(&script, topology, BLUE);
    let mut scratch = split.state_scratch();
    for cut in (0..END).step_by(1_237).skip(1) {
        advance(&mut split, cut);
        let saved = state(&split);
        let mut loaded = pair(&script, topology, BLUE);
        loaded.gb_pair_decode(&saved, &mut scratch).unwrap();
        assert_eq!(state(&loaded), saved);
        split = loaded;
    }
    advance(&mut split, END);
    assert_eq!(state(&split), state(&whole));
}

#[test]
fn a_console_reset_keeps_the_session_of_the_adapter() {
    let script = begin_script();
    let mut pair = pair(&script, SerialTopology::MobileAdapter(GbSeat::A), BLUE);
    advance(&mut pair, END);
    pair.gb_pair_reset(Time::gb(END)).unwrap();
    // The run stops at each delivery cut.
    for _ in 0..2 {
        let cut = pair.gb_pair_next_cut().edge;
        advance(&mut pair, cut);
    }
    let bytes = received(&pair, GbSeat::A, script.len());
    // The session is still open, so the second $10 fails with error 1.
    let failure = b"\x99\x66\xee\x00\x00\x02\x10\x01\x01\x01";
    assert!(bytes.windows(failure.len()).any(|bytes| bytes == failure));
}

#[test]
fn identity_names_the_seat_and_the_fitting_only_while_attached() {
    let script = [0];
    let fingerprint = |serial, mobile| pair(&script, serial, mobile).gb_pair_identity().fingerprint;
    let a = SerialTopology::MobileAdapter(GbSeat::A);
    let b = SerialTopology::MobileAdapter(GbSeat::B);
    let red = Fitting {
        adapter: Adapter::Red,
        ..BLUE
    };
    let bare = Fitting {
        phone: Phone::None,
        ..BLUE
    };
    let all = [(a, BLUE), (b, BLUE), (a, red), (a, bare)].map(|(s, m)| fingerprint(s, m));
    for (i, first) in all.iter().enumerate() {
        assert!(all[i + 1..].iter().all(|second| first != second));
    }
    for serial in [
        SerialTopology::Disconnected,
        SerialTopology::PeerConsole,
        SerialTopology::Printer(GbSeat::A),
    ] {
        assert_eq!(fingerprint(serial, BLUE), fingerprint(serial, red));
    }
}

struct Discard;
impl EffectSink for Discard {
    fn stage(&mut self, _: Effect) {}
}
impl AudioSink for Discard {
    fn push(&mut self, _: PcmBatch<'_>) {}
}

fn run_retained(session: &mut GbPairSession) {
    let mut out = FrameOutputs {
        audio: &mut Discard,
        video: VideoOut::None,
        effects: &mut Discard,
    };
    let control = RunControl {
        video: true,
        audio: true,
        audio_never_needed: false,
        phase: ExecutionPhase::Retained,
    };
    assert_eq!(session.run_frame(control, &mut out), RunOutcome::FrameDone);
}

#[test]
fn only_confirmed_frames_write_the_configuration_memory() {
    let mut script = begin_script();
    script.extend_from_slice(&packet(0x1a, &[0x10, 1, 2, 3]));
    script.push(0x4b); // The adapter runs a command on the idle byte after it.
    let mut kept = [0; 256];
    kept[0xff] = 0xa5;
    let mut expected = kept;
    expected[0x10..0x13].copy_from_slice(&[1, 2, 3]);

    let mut system = pair(&script, SerialTopology::MobileAdapter(GbSeat::A), BLUE);
    system.gb_pair_load_mobile_memory(kept).unwrap();
    let mut session = GbPairSession::from_gb_pair_system(system);
    assert_eq!(
        session.mobile_save_filename(),
        Some(mobile_save_filename(Adapter::Blue))
    );
    let start = session.save_bytes().unwrap();
    let memory = |session: &GbPairSession| *session.system().gb_pair_mobile().unwrap().memory();

    for _ in 0..3 {
        let cut = session.system().gb_pair_next_cut();
        assert!(
            session
                .advance_to(cut, ExecutionPhase::Speculative, &mut Discard)
                .unwrap()
        );
    }
    assert_eq!(memory(&session), expected);
    assert!(session.take_mobile_write().is_none());

    session
        .load_bytes(StateContext::SameInstance, &start)
        .unwrap();
    assert_eq!(memory(&session), kept);
    session.set_run_ahead(true);
    for _ in 0..3 {
        run_retained(&mut session);
    }
    let write = session.take_mobile_write().unwrap();
    assert_eq!(write.bytes, expected);
    assert!(session.take_mobile_write().is_none());
    session.acknowledge_mobile_write(write.id, WriteAck::Incomplete);
    let again = session.take_mobile_write().unwrap();
    assert_eq!(again.bytes, expected);
    session.acknowledge_mobile_write(again.id, WriteAck::Complete);
    run_retained(&mut session);
    assert!(session.take_mobile_write().is_none());

    // A state file from another time must not replace the kept memory.
    session.load_bytes(StateContext::File, &start).unwrap();
    for _ in 0..3 {
        run_retained(&mut session);
    }
    assert_eq!(memory(&session), expected);
    assert!(session.take_mobile_write().is_none());
}

#[test]
fn memory_loads_only_into_an_attached_adapter_before_the_first_run() {
    let mut bare = pair(&[0], SerialTopology::PeerConsole, BLUE);
    assert!(bare.gb_pair_mobile().is_none());
    assert!(bare.gb_pair_load_mobile_memory([0; 256]).is_err());
    let session = GbPairSession::from_gb_pair_system(bare);
    assert_eq!(session.mobile_save_filename(), None);

    let mut attached = pair(&[0], SerialTopology::MobileAdapter(GbSeat::B), BLUE);
    attached.gb_pair_load_mobile_memory([7; 256]).unwrap();
    let cut = attached.gb_pair_next_cut().edge;
    advance(&mut attached, cut);
    assert!(attached.gb_pair_load_mobile_memory([0; 256]).is_err());
    assert_eq!(attached.gb_pair_mobile().unwrap().memory(), &[7; 256]);
}

const ONLINE: Fitting = Fitting {
    adapter: Adapter::Blue,
    phone: Phone::Service,
};
const SERVER: [u8; 6] = [192, 0, 2, 6, 0, 80];
/// Idle bytes after each request, enough for a service that takes two cuts.
const PATIENCE: usize = 700;

/// A command that the service answers after `delay` more cuts.
struct Served {
    command: u8,
    data: &'static [u8],
    delay: u32,
    answer: ServiceAnswer,
}

/// The outside service, with a fixed table instead of a network.
struct Service {
    table: std::vec::IntoIter<Served>,
    pending: Option<(u32, Served)>,
    last: u32,
    /// Each answer, with the cut that took it.
    given: Vec<(Time, ServiceEvent)>,
}

impl Service {
    fn new() -> Self {
        let served = |command, data, delay, answer| Served {
            command,
            data,
            delay,
            answer,
        };
        let data = |bytes: &[u8]| ServiceAnswer::Data(bytes.into());
        let login = ServiceAnswer::LoggedIn {
            address: [10, 0, 0, 7],
            dns: [[10, 0, 0, 1], [10, 0, 0, 2]],
        };
        let table = vec![
            served(0x12, b"\0#9677", 1, ServiceAnswer::Connected),
            served(0x21, LOGIN, 0, login),
            served(0x28, b"a.test", 1, ServiceAnswer::Address([192, 0, 2, 6])),
            served(0x23, &SERVER, 0, ServiceAnswer::Connected),
            served(0x15, b"\0hi", 1, data(b"ok")),
            served(0x25, &SERVER, 0, ServiceAnswer::Connected),
            served(0x15, &[1, 7], 0, data(&[8])),
            served(0x15, &[0], 1, ServiceAnswer::Closed),
        ];
        Self {
            table: table.into_iter(),
            pending: None,
            last: 0,
            given: Vec::new(),
        }
    }

    /// Look at the adapter at a confirmed cut and answer what is due.
    fn poll(&mut self, session: &mut GbPairSession) {
        if self.pending.is_none() {
            let adapter = session.system().gb_pair_mobile().unwrap();
            let Some(request) = adapter.service_request() else {
                return;
            };
            assert_ne!(request.ticket, self.last);
            self.last = request.ticket;
            let next = self.table.next().unwrap();
            assert_eq!((request.command, request.data), (next.command, next.data));
            self.pending = Some((request.ticket, next));
        }
        if let Some((_, served)) = &mut self.pending
            && served.delay > 0
        {
            served.delay -= 1;
            return;
        }
        if let Some((ticket, Served { answer, .. })) = self.pending.take() {
            let event = ServiceEvent::Answer { ticket, answer };
            session.push_service_event(&event).unwrap();
            self.given.push((session.cut(), event));
        }
    }
}

const LOGIN: &[u8] = &[2, b'm', b'e', 3, b'k', b'e', b'y', 0, 0, 0, 0, 0, 0, 0, 0];

/// Each request of the script, with the command and data of its reply.
fn exchange() -> Vec<(u8, &'static [u8], u8, &'static [u8])> {
    vec![
        (0x10, b"NINTENDO", 0x90, b"NINTENDO"),
        (0x12, b"\0#9677", 0x92, &[]),
        (0x21, LOGIN, 0xa1, &[10, 0, 0, 7, 10, 0, 0, 1, 10, 0, 0, 2]),
        (0x28, b"a.test", 0xa8, &[192, 0, 2, 6]),
        (0x23, &SERVER, 0xa3, &[0]),
        (0x15, b"\0hi", 0x95, b"\0ok"),
        (0x25, &SERVER, 0xa5, &[1]),
        (0x15, &[1, 7], 0x95, &[1, 8]),
        // Both connections are in use.
        (0x23, &SERVER, 0xee, &[0x23, 0]),
        (0x15, &[0], 0x9f, &[]),
        (0x26, &[1], 0xa6, &[1]),
        (0x13, &[], 0x93, &[]),
        (0x11, &[], 0x91, &[]),
    ]
}

fn online_session() -> GbPairSession {
    let mut script = Vec::new();
    for (command, data, ..) in exchange() {
        script.extend(packet(command, data));
        script.extend([0x4b; PATIENCE]);
    }
    let system = System::gb_pair_from_seats(
        [long_console(&script), console(&[0])],
        GbPairOptions {
            serial: SerialTopology::MobileAdapter(GbSeat::A),
            mobile: ONLINE,
            ..GbPairOptions::default()
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    GbPairSession::from_gb_pair_system(system)
}

/// Every byte that is not idle, as the console must see it.
fn transcript() -> Vec<u8> {
    let mut bytes = Vec::new();
    for (request, _, command, data) in exchange() {
        bytes.extend([0x88, request ^ 0x80]);
        let mut reply = packet(command, data);
        let tail = reply.len() - 2;
        reply[tail..].copy_from_slice(&[0x88, 0]);
        bytes.extend(reply);
    }
    bytes.retain(|&byte| byte != 0xd2);
    bytes
}

/// Cuts that the whole exchange needs, with a margin.
const CUTS: usize = 60;

#[test]
fn a_console_uses_the_internet_through_a_scripted_service() {
    let mut session = online_session();
    let start = session.save_bytes().unwrap();
    let mut service = Service::new();
    let press = |session: &mut GbPairSession, buttons: usize| {
        let kind = HostEventKind::Pad {
            port: 0,
            buttons: u16::try_from(buttons).unwrap(),
        };
        session.push_event(HostEvent { at: None, kind }).unwrap();
    };
    for buttons in 0..CUTS {
        run_retained(&mut session);
        service.poll(&mut session);
        press(&mut session, buttons);
    }
    assert!(service.table.next().is_none());
    let expected = transcript();
    let seen = received(session.system(), GbSeat::A, expected.len() + 1);
    assert_eq!(seen[..expected.len()], expected);
    assert_eq!(seen[expected.len()], 0xd2);

    // The same answers at the same cuts repeat the play without the service.
    let state = session.save_bytes().unwrap();
    assert_eq!(service.given.len(), 8);
    session.load_bytes(StateContext::File, &start).unwrap();
    let mut answers = service.given.iter().peekable();
    for buttons in 0..CUTS {
        run_retained(&mut session);
        while let Some((_, event)) = answers.next_if(|(cut, _)| *cut == session.cut()) {
            session.push_service_event(event).unwrap();
        }
        press(&mut session, buttons);
    }
    assert!(answers.next().is_none());
    assert_eq!(session.save_bytes().unwrap(), state);
}

#[test]
fn rollback_and_run_ahead_do_not_change_an_online_session() {
    let finish = |predict: bool| {
        let mut session = online_session();
        let mut service = Service::new();
        session.set_run_ahead(predict);
        for _ in 0..CUTS {
            if predict {
                let saved = session.save_bytes().unwrap();
                for _ in 0..2 {
                    let cut = session.system().gb_pair_next_cut();
                    session
                        .advance_to(cut, ExecutionPhase::Speculative, &mut Discard)
                        .unwrap();
                }
                session
                    .load_bytes(StateContext::SameInstance, &saved)
                    .unwrap();
            }
            run_retained(&mut session);
            service.poll(&mut session);
        }
        session.save_bytes().unwrap()
    };
    assert_eq!(finish(true), finish(false));
}

#[test]
fn a_pair_refuses_service_events_that_it_does_not_wait_for() {
    let answer = |ticket| ServiceEvent::Answer {
        ticket,
        answer: ServiceAnswer::Connected,
    };
    let mut session = online_session();
    let before = session.save_bytes().unwrap();
    for event in [answer(0), answer(1), ServiceEvent::LineLost] {
        assert!(session.push_service_event(&event).is_err());
    }
    // The console has not opened a session, so no call can ring.
    assert!(session.push_service_event(&ServiceEvent::Ringing).is_err());
    assert_eq!(session.save_bytes().unwrap(), before);
    let bare = pair(&[0], SerialTopology::PeerConsole, ONLINE);
    let mut bare = GbPairSession::from_gb_pair_system(bare);
    assert!(bare.push_service_event(&answer(0)).is_err());
}

#[test]
fn a_telephone_line_ends_the_rewind_history() {
    let mut session = online_session();
    assert!(session.configure_rewind(16 << 20, 8));
    session.capture_rewind().unwrap().unwrap();
    run_retained(&mut session);
    assert_eq!(session.rewind_available(), 1);
    session.connect_line().unwrap();
    assert_eq!(session.rewind_available(), 0);
    assert!(!session.configure_rewind(16 << 20, 8));
}
