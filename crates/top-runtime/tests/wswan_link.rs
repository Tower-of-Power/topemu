// SPDX-License-Identifier: MPL-2.0
//! Synthetic V30MZ programs on the two ends of a `WonderSwan` link cable.

use std::num::NonZeroU64;

use top_core::wswan::FIELD_TICKS;
use top_host_api::{
    AudioSink, DeviceInput, DevicePath, Effect, EffectSink, HostEvent, HostEventKind, PcmBatch,
    Probe, ResetKind, StateError, Time, VideoOut, WSWAN_RAM, WswanProbeExt,
    clock::{CivilTime, ClockChoice},
    wswan::Orientation,
};
use top_runtime::bench::{WSWAN_UART, WswanLinkSeat, wswan_link_cable};
use top_session::{
    WswanSession,
    wswan::{Cartridge, Images, Model, OUTPUT_KEY},
};
use top_workbench::{
    Bench, BenchFile, BenchHost, HostSample, InputRouter, Instant, Schedule, Seat, SeatClock,
    SeatFault, SeatIndex, SeatOutputs, SeatSink, TurnBound, TurnEnd, TurnOutcome,
};

const LEFT: SeatIndex = SeatIndex(0);
const RIGHT: SeatIndex = SeatIndex(1);

fn seat(model: Model, code: &[u8]) -> WswanLinkSeat {
    let mut image = vec![0; 0x1_0000];
    image[..code.len()].copy_from_slice(code);
    image[code.len()] = 0xf4; // HLT
    image[0xfff0..0xfff5].copy_from_slice(&[0xea, 0, 0, 0, 0xf0]); // JMP F000:0000
    image[0xfffc] = 4;
    let session = WswanSession::boot(
        model,
        Cartridge::from_rom(image.into()).unwrap(),
        None,
        Images::default(),
        ClockChoice::Fixed(CivilTime::Y2000),
        NonZeroU64::MIN,
    )
    .unwrap();
    WswanLinkSeat::new(session).unwrap()
}

fn bench(left: &[u8], right: &[u8], schedule: Schedule) -> Bench<WswanLinkSeat> {
    let mut pair = Bench::power_on_with(
        vec![
            (seat(Model::Aswan, left), 0),
            (seat(Model::Sphinx2, right), 0),
        ],
        vec![wswan_link_cable([LEFT, RIGHT])],
        InputRouter::default(),
    )
    .unwrap();
    pair.set_schedule(schedule);
    pair
}

#[derive(Default)]
struct Audio(Vec<[i16; 2]>);

impl AudioSink for Audio {
    fn push(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.first, self.0.len() as u64);
        self.0.extend_from_slice(batch.frames);
    }
}

#[derive(Default)]
struct Effects;

impl EffectSink for Effects {
    fn stage(&mut self, _: Effect) {}
}

#[derive(Default)]
struct Sink {
    audio: Audio,
    effects: Effects,
    pictures: Vec<Vec<u8>>,
    mark: (usize, usize),
    rollbacks: usize,
}

impl SeatSink for Sink {
    fn outputs(&mut self) -> SeatOutputs<'_> {
        SeatOutputs {
            audio: &mut self.audio,
            effects: &mut self.effects,
        }
    }

    fn video(&mut self, picture: VideoOut<'_>) {
        let VideoOut::Software(frame) = picture else {
            panic!("expected a completed LCD scan");
        };
        self.pictures.push(frame.pixels.to_vec());
    }

    fn mark(&mut self) {
        self.mark = (self.audio.0.len(), self.pictures.len());
    }

    fn take_back(&mut self) {
        self.audio.0.truncate(self.mark.0);
        self.pictures.truncate(self.mark.1);
        self.rollbacks += 1;
    }
}

#[derive(Default)]
struct Host([Sink; 2]);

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

fn turn(pair: &mut Bench<WswanLinkSeat>, host: &mut Host) {
    assert_eq!(pair.step(host).unwrap().end, TurnEnd::Complete);
}

fn until(seat: &mut WswanLinkSeat, edge: u64, out: &mut Sink) -> Vec<(Time, u64)> {
    assert_eq!(
        seat.turn(TurnBound::Until(Time::ngp(edge)), out),
        TurnOutcome::Reached
    );
    let mut drives = Vec::new();
    seat.link_end(WSWAN_UART).unwrap().take_drives(&mut drives);
    drives
}

fn exchange(rate: u8, byte: u8) -> Vec<u8> {
    vec![
        0xfa, 0x31, 0xc0, 0x8e, 0xd8, // CLI, DS = 0
        0xb0, 8, 0xe6, 0xb2, // enable RX interrupt
        0xb0, rate, 0xe6, 0xb3, // enable UART
        0xb0, byte, 0xe6, 0xb1, // transmit
        0xe4, 0xb3, 0xa8, 1, 0x74, 0xfa, // poll RX ready
        0xb0, 8, 0xe6, 0xb6, // acknowledge before reading
        0xe4, 0xb4, 0xa2, 0, 2, // keep pending IRQ
        0xe4, 0xb1, 0xa2, 1, 2, // read peer byte
        0xb0, 8, 0xe6, 0xb6, // acknowledge after reading
        0xe4, 0xb4, 0xa2, 2, 2, // keep cleared IRQ
        0xe4, 0xb3, 0xa2, 3, 2, // final status
    ]
}

// Report the first difference without printing a whole save or LCD scan.
#[track_caller]
fn same_bytes(left: &[u8], right: &[u8]) {
    assert_eq!(left.len(), right.len());
    let mismatch = left.iter().zip(right).position(|(a, b)| a != b);
    assert_eq!(mismatch, None, "first differing byte");
}

/// An ASWAN sends a direction icon to a `SwanCrystal`. The receiver changes
/// shade on arrival so a rotation of the scan would move a visible edge.
#[test]
fn wswan_link_turns_only_the_receiving_panel() {
    let rx = [
        0xb0, 0x80, 0xe6, 0xb3, // enable UART
        0xe4, 0xb3, 0xa8, 1, 0x74, 0xfa, // wait for the byte
        0xe4, 0xb1, 0xe6, 0x15, // forward it to the icon register
        0xb0, 0x0f, 0xe6, 0x1c, // turn the backdrop black
    ];
    let directions = [(2, Orientation::Vertical), (4, Orientation::Horizontal)];
    let scans = directions.map(|(icon, turn_to)| {
        let tx = [0xb0, 0x80, 0xe6, 0xb3, 0xb0, icon, 0xe6, 0xb1];
        let mut pair = bench(&tx, &rx, Schedule::Lockstep);
        let mut host = Host::default();
        turn(&mut pair, &mut host);
        let panel = |seat| pair.seat(seat).unwrap().session().panel();
        assert_eq!(panel(LEFT).orientation, Orientation::Horizontal);
        assert_eq!(panel(RIGHT).orientation, turn_to);
        assert_eq!(panel(RIGHT).vertical, icon == 2);
        assert_eq!(panel(RIGHT).horizontal, icon == 4);
        let scan = host.0[1].pictures.pop().unwrap();
        assert_eq!(scan.len(), 224 * 144 * 4);
        assert_ne!(scan[..4], scan[scan.len() - 4..]);
        scan
    });
    same_bytes(&scans[0], &scans[1]);
}

/// U-4378, U-4385. Both ends send on the same tick. The two schedules
/// must agree on every byte of both files and on all retained output.
#[test]
fn wswan_duplex_at_both_rates_matches_lockstep_after_rollback() {
    for rate in [0x80, 0xc0] {
        let results = [Schedule::Lockstep, Schedule::Speculative].map(|schedule| {
            let mut pair = bench(&exchange(rate, 0x5a), &exchange(rate, 0xa5), schedule);
            let mut host = Host::default();
            turn(&mut pair, &mut host);
            for (index, peer) in [(LEFT, 0xa5), (RIGHT, 0x5a)] {
                let console = pair.seat(index).unwrap();
                assert_eq!(console.cut(), Time::ngp(FIELD_TICKS));
                let mut seen = [0; 4];
                console.session().peek(WSWAN_RAM, 0x200, &mut seen).unwrap();
                assert_eq!(seen, [8, peer, 0, rate | 4]);
            }
            if schedule == Schedule::Speculative {
                assert!(host.0.iter().any(|sink| sink.rollbacks > 0));
            }
            let output = host.0.map(|sink| {
                assert!(!sink.audio.0.is_empty());
                assert_eq!(sink.pictures.len(), 1);
                (sink.audio.0, sink.pictures)
            });
            (pair.save().unwrap().encode(), output)
        });
        let [(reference, kept), (speculative, replayed)] = results;
        same_bytes(&reference, &speculative);
        for ((audio, pictures), (other_audio, other_pictures)) in kept.into_iter().zip(replayed) {
            assert_eq!(audio, other_audio);
            same_bytes(&pictures[0], &other_pictures[0]);
        }
    }
}

/// Single-source `Mesen2` for replacement and duration. One-tick runs put
/// the cut inside the instruction that writes B1 and inside the stop bit.
#[test]
fn wswan_last_tick_and_replacement_survive_a_subclock_restore() {
    for (rate, ticks, frame) in [(0x80, 12_800, 0x42), (0xc0, 3_200, 0x142)] {
        let code = [
            0xb0, rate, 0xe6, 0xb3, 0xb0, 0x11, 0xe6, 0xb1, 0xb0, 0x42, 0xe6, 0xb1,
        ];
        let mut tx = seat(Model::Sphinx, &code);
        let mut out = Sink::default();
        let start = (0..512)
            .find(|&edge| {
                assert!(until(&mut tx, edge + 1, &mut out).is_empty());
                tx.session().wswan_system().unwrap().serial.send_buffer == 0x42
            })
            .unwrap();
        let end = start + ticks;
        assert!(until(&mut tx, end - 1, &mut out).is_empty());
        assert_eq!(tx.session().wswan_system().unwrap().serial.send_clocks, 1);
        let image = tx.checkpoint().unwrap();
        out.mark();
        let expected = [(Time::ngp(end - 1), frame)];
        assert_eq!(until(&mut tx, end, &mut out), expected);
        assert!(tx.session().wswan_system().unwrap().serial.send_irq);
        tx.restore(&image).unwrap();
        out.take_back();
        assert_eq!(until(&mut tx, end + 100, &mut out), expected);
    }
}

/// One send straddles the slice, with a second one following it. The
/// receiver never drains the first byte (inferred overrun, U-4378).
#[test]
fn wswan_bench_file_restores_a_busy_uart_and_keeps_the_first_byte() {
    let tx = [
        0xb0, 0x80, 0xe6, 0xb3, // 9600 baud
        0xe4, 2, 0x3c, 158, 0x75, 0xfa, // wait for the last line
        0xb0, 0x35, 0xe6, 0xb1, // first byte
        0xe4, 0xb3, 0xa8, 4, 0x74, 0xfa, // wait until TX empty
        0xb0, 0x53, 0xe6, 0xb1,
    ];
    let rx = [0xfa, 0xb0, 8, 0xe6, 0xb2, 0xb0, 0x80, 0xe6, 0xb3];
    let mut pair = bench(&tx, &rx, Schedule::Lockstep);
    let mut host = Host::default();
    turn(&mut pair, &mut host);
    let view = |pair: &Bench<WswanLinkSeat>, index| {
        pair.seat(index).unwrap().session().wswan_system().unwrap()
    };
    assert!(view(&pair, LEFT).serial.send_clocks > 0);
    assert!(!view(&pair, RIGHT).serial.receive_irq);
    let file = BenchFile::decode(&pair.save().unwrap().encode()).unwrap();
    let mut resumed = bench(&tx, &rx, Schedule::Speculative);
    resumed.load(&file).unwrap();
    let mut replay = Host::default();
    for (sink, old) in replay.0.iter_mut().zip(&host.0) {
        sink.audio.0.clone_from(&old.audio.0);
    }
    turn(&mut pair, &mut host);
    turn(&mut resumed, &mut replay);
    let received = view(&resumed, RIGHT);
    assert_eq!(received.serial.status, 0x87);
    assert_eq!(received.serial.receive_buffer, 0x35);
    assert_eq!(received.irq.pending, 8);
    let expected = pair.save().unwrap().encode();
    same_bytes(&expected, &resumed.save().unwrap().encode());
    for (kept, loaded) in host.0.iter().zip(&replay.0) {
        assert_eq!(kept.audio.0, loaded.audio.0);
    }
}

#[test]
fn wswan_disabled_and_mismatched_receivers_ignore_frames() {
    let tx = [0xb0, 0xc0, 0xe6, 0xb3, 0xb0, 0xab, 0xe6, 0xb1];
    for control in [0, 0x80] {
        let rx = [0xb0, control, 0xe6, 0xb3];
        let mut pair = bench(&tx, &rx, Schedule::Speculative);
        turn(&mut pair, &mut Host::default());
        let receiver = pair.seat(RIGHT).unwrap().session().wswan_system().unwrap();
        assert_eq!(receiver.port(0xb3) & 3, 0);
        assert_eq!(receiver.port(0xb1), 0);
    }
}

/// At 160 lines the nominal bench cut is one line before the LCD wraps.
/// A sound register write offsets catch-up from the 128-clock mix grid.
/// Changing the jack at the cut must leave no sample outside the checkpoint.
#[test]
fn wswan_link_audio_is_contiguous_across_jack_change_load_and_rollback() {
    let left = [
        0xb0, 159, 0xe6, 0x16, // 160 lines
        0xb0, 0xc0, 0xe6, 0xb3, // fast UART
        0xb0, 0x40, 0xe6, 0x89, // voice sample
        0xb0, 4, 0xe6, 0x94, // left only
        0xb0, 0x22, 0xe6, 0x90, // enable voice on channel 2
        0xb0, 9, 0xe6, 0x91, // headphones and speaker
    ];
    let right = [
        0xb0, 159, 0xe6, 0x16, // 160 lines
        0xb0, 0xc0, 0xe6, 0xb3, // fast UART
        0xe4, 2, 0x3c, 159, 0x75, 0xfa, // wait for the second bench turn
        0xb0, 0x73, 0xe6, 0xb1, // force the first seat to roll back
    ];
    let mut pair = bench(&left, &right, Schedule::Lockstep);
    let mut host = Host::default();
    turn(&mut pair, &mut host);
    assert_eq!(host.0[0].audio.0.len(), 636);
    assert_eq!(host.0[0].audio.0.last(), Some(&[2048, 0]));
    let change = HostEvent {
        at: None,
        kind: HostEventKind::Option {
            key: OUTPUT_KEY.into(),
            value: "speaker".into(),
        },
    };
    pair.admit(LEFT, change).unwrap().unwrap();
    let mut restored = bench(&left, &right, Schedule::Speculative);
    restored.load(&pair.save().unwrap()).unwrap();
    let mut replay = Host::default();
    for (sink, old) in replay.0.iter_mut().zip(&host.0) {
        sink.audio.0.clone_from(&old.audio.0);
    }
    turn(&mut pair, &mut host);
    turn(&mut restored, &mut replay);
    assert!(replay.0[0].rollbacks > 0);
    assert_eq!(replay.0[0].audio.0.len(), 1272);
    assert_eq!(replay.0[0].audio.0[636], [8192, 8192]);
    assert_eq!(host.0[0].audio.0, replay.0[0].audio.0);
    let expected = pair.save().unwrap().encode();
    same_bytes(&expected, &restored.save().unwrap().encode());
}

#[test]
fn wswan_disabled_and_diagnostic_transmitters_do_not_drive_the_cable() {
    for (control, diagnostic) in [(0, 0), (0xc0, 8)] {
        let code = [
            0xb0, control, 0xe6, 0xb3, // control
            0xb0, diagnostic, 0xe6, 0xa3, // diagnostic speed
            0xb0, 0x88, 0xe6, 0xb1, // data
        ];
        let mut console = seat(Model::Sphinx, &code);
        console
            .link_end(WSWAN_UART)
            .unwrap()
            .deliver(Time::ngp(1000), 0x166);
        assert!(until(&mut console, 16_000, &mut Sink::default()).is_empty());
        let view = console.session().wswan_system().unwrap();
        assert_eq!(view.serial.send_clocks, 0);
        assert_eq!(view.serial.status & 3, 0);
    }
}

#[test]
fn wswan_arrival_at_bound_waits_and_restore_and_reset_drop_run_queues() {
    let mut rx = seat(Model::Sphinx, &[0xb0, 0xc0, 0xe6, 0xb3]);
    let mut out = Sink::default();
    let at = Time::ngp(1000);
    rx.link_end(WSWAN_UART).unwrap().deliver(at, 0x1ff);
    until(&mut rx, at.edge, &mut out);
    assert!(!rx.session().wswan_system().unwrap().serial.receive_irq);
    let before = rx.checkpoint().unwrap();
    until(&mut rx, at.edge + 1, &mut out);
    assert_eq!(rx.session().wswan_system().unwrap().port(0xb1), 0xff);
    rx.link_end(WSWAN_UART)
        .unwrap()
        .deliver(Time::ngp(1010), 0x144);
    rx.restore(&before).unwrap();
    until(&mut rx, 1020, &mut out);
    assert!(!rx.session().wswan_system().unwrap().serial.receive_irq);
    rx.link_end(WSWAN_UART)
        .unwrap()
        .deliver(Time::ngp(1400), 0x155);
    rx.admit(&[HostEvent {
        at: None,
        kind: HostEventKind::Reset(ResetKind::PowerOn),
    }])
    .unwrap();
    until(&mut rx, 1450, &mut out);
    assert!(!rx.session().wswan_system().unwrap().serial.receive_irq);
}

#[test]
fn wswan_fitting_checks_clocks_and_seat_refuses_bad_frames() {
    let mut fitting = wswan_link_cable([LEFT, RIGHT]);
    let mut console = seat(Model::Sphinx, &[]);
    let clock = SeatClock::new(console.rate(), console.cut(), 0).unwrap();
    assert!(fitting.cable.accepts(&[clock, clock]));
    assert!(!fitting.cable.accepts(&[clock]));
    let mut slow = console.rate();
    slow.numerator /= 2;
    let wrong = SeatClock::new(slow, console.cut(), 0).unwrap();
    assert!(!fitting.cable.accepts(&[wrong, wrong]));
    assert_eq!(fitting.cable.restore(&[1]), Err(StateError::Invalid));
    console
        .link_end(WSWAN_UART)
        .unwrap()
        .deliver(Time::ngp(0), 512);
    assert_eq!(
        console.turn(TurnBound::Until(Time::ngp(1)), &mut Sink::default()),
        TurnOutcome::Failed(SeatFault::Contract)
    );
}

#[test]
fn wswan_link_seat_releases_the_declared_keys() {
    let mut console = seat(Model::Aswan, &[]);
    console
        .admit(&[HostEvent {
            at: None,
            kind: HostEventKind::Device {
                path: DevicePath::port(0),
                input: DeviceInput {
                    actions: 1,
                    ..DeviceInput::default()
                },
            },
        }])
        .unwrap();
    assert_ne!(console.session().wswan_system().unwrap().held_keys, 0);
    console.release_port(0).unwrap();
    assert_eq!(console.session().wswan_system().unwrap().held_keys, 0);
}
