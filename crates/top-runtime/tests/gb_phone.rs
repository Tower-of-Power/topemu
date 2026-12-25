// SPDX-License-Identifier: MPL-2.0
//! Two consoles, each with a Mobile Adapter GB, on one bench. One calls the
//! other. All data is synthetic.
use std::num::NonZeroU64;

use top_core::{
    System,
    gb::{Gb, GbConfig, GbExt, GbPairExt},
};
use top_host_api::{AudioSink, Effect, EffectSink, PcmBatch, StateError, VideoOut};
use top_runtime::bench::{GbPhoneSeat, InputRouter, SeatIndex, gb_phone_line};
use top_session::gb_pair::{
    Adapter, Fitting, GbPairOptions, GbPairSession, GbSeat, Phone, SerialTopology,
};
use top_workbench::{
    Bench, BenchHost, HostSample, Instant, Schedule, Seat, SeatImage, SeatOutputs, SeatSink,
    TurnEnd,
};

const CALLER: SeatIndex = SeatIndex(0);
const OTHER: SeatIndex = SeatIndex(1);

/// A Game Boy Color that sends `script` at the fast rate. It stores each byte
/// that returns from `$C000` on, without idle bytes (`$D2`), and one idle byte
/// at the end.
fn console(script: &[u8]) -> System<Gb> {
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
    let mut rom = vec![0; 0x8000];
    rom[0x100..0x103].copy_from_slice(&[0xc3, 0x50, 0x01]); // JP $0150
    rom[0x143] = 0x80;
    rom[0x150..0x150 + code.len()].copy_from_slice(&code);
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

fn packet(command: u8, data: &[u8]) -> Vec<u8> {
    let mut bytes = vec![command, 0, 0, u8::try_from(data.len()).unwrap()];
    bytes.extend_from_slice(data);
    let sum = bytes.iter().map(|&b| u16::from(b)).sum::<u16>();
    let mut packet = vec![0x99, 0x66];
    packet.extend(bytes);
    packet.extend(sum.to_be_bytes());
    packet.extend([0x80, 0]);
    packet
}

/// A request, the idle bytes after it, and its reply. An idle byte takes
/// about 50 us, and a word 16 ms on the line.
struct Step(u8, &'static [u8], usize, u8, &'static [u8]);

const CALLING: &[Step] = &[
    Step(0x10, b"NINTENDO", 100, 0x90, b"NINTENDO"),
    // The other side picks up after about 100 ms.
    Step(0x12, b"\x00123", 4_000, 0x92, &[]),
    Step(0x15, b"\xffhi", 3_000, 0x95, &[0xff]),
    Step(0x15, b"\xff", 1_000, 0x95, b"\xffyo"),
    Step(0x13, &[], 200, 0x93, &[]),
];
const CALLED: &[Step] = &[
    Step(0x10, b"NINTENDO", 2_000, 0x90, b"NINTENDO"),
    Step(0x14, &[], 3_000, 0x94, &[]),
    Step(0x15, b"\xffyo", 6_000, 0x95, b"\xffhi"),
    // The caller has hung up.
    Step(0x15, b"\xff", 200, 0xee, &[0x15, 1]),
];

fn session(steps: &[Step], phone: Phone) -> GbPairSession {
    let mut script = Vec::new();
    for Step(command, data, patience, ..) in steps {
        script.extend(packet(*command, data));
        script.resize(script.len() + patience, 0x4b);
    }
    let system = System::gb_pair_from_seats(
        [console(&script), console(&[0])],
        GbPairOptions {
            serial: SerialTopology::MobileAdapter(GbSeat::A),
            mobile: Fitting {
                adapter: Adapter::Blue,
                phone,
            },
            ..GbPairOptions::default()
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    GbPairSession::from_gb_pair_system(system)
}

/// Every byte that is not idle, as the console must see it.
fn transcript(steps: &[Step]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for Step(request, _, _, command, data) in steps {
        bytes.extend([0x88, request ^ 0x80]);
        let mut reply = packet(*command, data);
        let tail = reply.len() - 2;
        reply[tail..].copy_from_slice(&[0x88, 0]);
        bytes.extend(reply);
    }
    bytes.retain(|&byte| byte != 0xd2);
    bytes.push(0xd2);
    bytes
}

/// The sound of one seat, with what may still be taken back.
#[derive(Default)]
struct Sound {
    /// The index of the first frame. A loaded machine does not start at 0.
    start: u64,
    frames: Vec<[i16; 2]>,
    mark: usize,
}

struct NoEffects;

impl EffectSink for NoEffects {
    fn stage(&mut self, _: Effect) {}
}

impl AudioSink for Sound {
    fn push(&mut self, batch: PcmBatch<'_>) {
        // No piece may be missing or come twice.
        if self.frames.is_empty() {
            self.start = batch.first;
        }
        assert_eq!(batch.first, self.start + self.frames.len() as u64);
        self.frames.extend_from_slice(batch.frames);
    }
}

struct Sink(Sound, NoEffects);

impl SeatSink for Sink {
    fn outputs(&mut self) -> SeatOutputs<'_> {
        SeatOutputs {
            audio: &mut self.0,
            effects: &mut self.1,
        }
    }
    fn video(&mut self, _: VideoOut<'_>) {}
    fn mark(&mut self) {
        self.0.mark = self.0.frames.len();
    }
    fn take_back(&mut self) {
        self.0.frames.truncate(self.0.mark);
    }
}

struct Host([Sink; 2]);

impl Host {
    fn new() -> Self {
        Self([(); 2].map(|()| Sink(Sound::default(), NoEffects)))
    }
}

impl BenchHost for Host {
    fn sample(&mut self, _: Instant, _: &[SeatIndex]) -> HostSample {
        HostSample {
            pads: Vec::new(),
            direct: Vec::new(),
        }
    }
    fn sink(&mut self, seat: SeatIndex) -> &mut dyn SeatSink {
        &mut self.0[usize::from(seat.0)]
    }
}

fn bench(schedule: Schedule) -> Bench<GbPhoneSeat> {
    let seat = |steps| GbPhoneSeat::new(session(steps, Phone::Service)).unwrap();
    let mut bench = Bench::power_on_with(
        vec![(seat(CALLING), 0), (seat(CALLED), 0)],
        vec![gb_phone_line([CALLER, OTHER])],
        InputRouter::new(Vec::new()),
    )
    .unwrap();
    bench.set_schedule(schedule);
    bench
}

fn run(bench: &mut Bench<GbPhoneSeat>, host: &mut Host, turns: usize) {
    for _ in 0..turns {
        assert_eq!(bench.step(host).unwrap().end, TurnEnd::Complete);
    }
}

fn images(bench: &mut Bench<GbPhoneSeat>) -> [SeatImage; 2] {
    [CALLER, OTHER].map(|seat| bench.seat_mut(seat).unwrap().checkpoint().unwrap())
}

/// Turns that both scripts need, with a margin.
const TURNS: usize = 60;

#[test]
fn two_consoles_talk_over_the_telephone_in_both_schedules() {
    let results = [Schedule::Lockstep, Schedule::Speculative].map(|schedule| {
        let mut bench = bench(schedule);
        let mut host = Host::new();
        run(&mut bench, &mut host, TURNS);
        for (seat, steps) in [(CALLER, CALLING), (OTHER, CALLED)] {
            let expected = transcript(steps);
            let system = bench.seat_mut(seat).unwrap().session().system();
            let seen: Vec<_> = (0xc000..)
                .take(expected.len())
                .map(|address| system.gb_pair_peek(GbSeat::A, address))
                .collect();
            assert_eq!(seen, expected);
        }
        (images(&mut bench), host.0.map(|sink| sink.0.frames))
    });
    assert_eq!(results[0], results[1]);
    assert!(results[0].1.iter().all(|frames| !frames.is_empty()));
}

#[test]
fn a_file_of_the_whole_bench_keeps_a_call_in_progress() {
    // All four cuts lie within the first 15 turns; running three turns past
    // the last cut keeps more than one turn of margin after the 15.6 ms line
    // latency without re-running the idle tail of TURNS.
    const CUTS: [usize; 4] = [2, 7, 11, 15];
    const END: usize = 18;
    let mut whole = bench(Schedule::Lockstep);
    let mut host = Host::new();
    let mut files = Vec::with_capacity(CUTS.len());
    let mut at = 0;
    for turns in CUTS {
        run(&mut whole, &mut host, turns - at);
        at = turns;
        files.push((turns, whole.save().unwrap()));
    }
    run(&mut whole, &mut host, END - at);
    let expected = images(&mut whole);
    for (turns, file) in files {
        let mut second = bench(Schedule::Speculative);
        second.load(&file).unwrap();
        run(&mut second, &mut Host::new(), END - turns);
        assert_eq!(images(&mut second), expected);
    }
}

#[test]
fn a_seat_needs_a_phone_with_service_and_a_whole_image() {
    assert!(GbPhoneSeat::new(session(CALLING, Phone::NoService)).is_err());
    let mut seat = GbPhoneSeat::new(session(CALLING, Phone::Service)).unwrap();
    let image = seat.checkpoint().unwrap();
    for end in [0, 3, 4, image.0.len() - 1] {
        let part = SeatImage(image.0[..end].to_vec());
        assert_eq!(seat.restore(&part), Err(StateError::Invalid));
    }
    assert_eq!(seat.checkpoint().unwrap(), image);
}
