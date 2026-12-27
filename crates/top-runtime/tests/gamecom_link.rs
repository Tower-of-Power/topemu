// SPDX-License-Identifier: MPL-2.0
//! Two synthetic SM85 programs, real boards and the ADR-0040 scheduler.

use std::num::NonZeroU64;

use top_core::gamecom::{Gamecom, GamecomTimebase, Inputs, Key, Media, Model, NOMINAL_FIELD_TICKS};
use top_host_api::{
    DeviceInput, DevicePath, EventError, GunInput, HostEvent, HostEventKind, ResetKind, StateError,
    Time, VideoOut,
};
use top_runtime::bench::{GAMECOM_UART, GamecomLinkSeat, gamecom_link_cable};
use top_workbench::{
    Bench, BenchEvent, BenchFile, BenchHost, HostSample, InputRouter, Instant, Schedule, Seat,
    SeatClock, SeatFault, SeatIndex, SeatOutputs, SeatSink, TurnBound, TurnEnd, TurnOutcome,
};

const LEFT: SeatIndex = SeatIndex(0);
const RIGHT: SeatIndex = SeatIndex(1);
const WARM: u64 = 524_288;
const MOV: u64 = 6 * 64;
const START: u64 = WARM + 3 * MOV;
const BIT: u64 = 32 * 2 * 2; // TM0C = 80h, TM0D = 1.
const WAIT: [u8; 3] = [0xf1, 0xd8, 0xfd]; // HALT loop.

const fn set(file: u8, value: u8) -> [u8; 3] {
    [0x58, value, file] // MOV file, #value
}

fn setup(control: u8, limit: u8) -> Vec<u8> {
    [set(0x2e, control), set(0x51, limit), set(0x50, 0x80)].concat()
}

fn send(control: u8, limit: u8, byte: u8) -> Vec<u8> {
    let mut code = setup(control, limit);
    code.extend(set(0x2b, byte));
    code
}

fn seat(model: Model, code: &[u8]) -> GamecomLinkSeat {
    let mut internal = vec![0xff; 0x1000];
    internal[0x20..][..code.len()].copy_from_slice(code);
    internal[0x20 + code.len()..][..3].copy_from_slice(&WAIT);
    // UART vector. Count the interrupt, read URTR into RAM and return.
    internal[8..10].copy_from_slice(&[0x13, 0]);
    internal[0x300..0x306].copy_from_slice(&[0x08, 0x96, 0x48, 0x2c, 0x97, 0xf9]);
    let media = Media {
        internal_rom: internal.into(),
        system_rom: vec![0; 0x4_0000].into(),
        cartridges: [None, None],
    };
    GamecomLinkSeat::new(Gamecom::power_on(model, media, NonZeroU64::MIN).unwrap()).unwrap()
}

fn pair(left: &[u8], right: &[u8], schedule: Schedule) -> Bench<GamecomLinkSeat> {
    let mut bench = Bench::power_on_with(
        vec![
            (seat(Model::Original, left), 0),
            (seat(Model::PocketPro, right), 0),
        ],
        vec![gamecom_link_cable([LEFT, RIGHT])],
        InputRouter::default(),
    )
    .unwrap();
    bench.set_schedule(schedule);
    bench
}

#[derive(Default)]
struct Host {
    rollbacks: usize,
}

impl SeatSink for Host {
    fn outputs(&mut self) -> SeatOutputs<'_> {
        panic!("no host output on the serial bench")
    }

    fn video(&mut self, _: VideoOut<'_>) {
        panic!("no display on the serial bench")
    }

    fn mark(&mut self) {}

    fn take_back(&mut self) {
        self.rollbacks += 1;
    }
}

impl BenchHost for Host {
    fn sample(&mut self, _: Instant, _: &[SeatIndex]) -> HostSample {
        HostSample {
            pads: Vec::new(),
            direct: Vec::new(),
        }
    }

    fn sink(&mut self, _: SeatIndex) -> &mut dyn SeatSink {
        self
    }
}

fn turn(bench: &mut Bench<GamecomLinkSeat>, host: &mut Host) {
    assert_eq!(bench.step(host).unwrap().end, TurnEnd::Complete);
}

fn until(console: &mut GamecomLinkSeat, tick: u64) -> Vec<(Time, u64)> {
    let target = Time::gamecom(tick);
    assert_eq!(
        console.turn(TurnBound::Until(target), &mut Host::default()),
        TurnOutcome::Reached
    );
    assert_eq!(console.cut(), target);
    let mut changes = Vec::new();
    console
        .link_end(GAMECOM_UART)
        .unwrap()
        .take_drives(&mut changes);
    changes
}

fn deliver(console: &mut GamecomLinkSeat, tick: u64, value: u64) {
    console
        .link_end(GAMECOM_UART)
        .unwrap()
        .deliver(Time::gamecom(tick), value);
}

// Data, status and IF0's UART bit, without acknowledging anything.
fn uart(console: &GamecomLinkSeat) -> [u8; 3] {
    let file = &console.machine().board().memory.registers;
    [file.peek(0x2c), file.peek(0x2d), file.peek(0x12) & 8]
}

#[track_caller]
fn same(a: &[u8], b: &[u8]) {
    assert_eq!(a.len(), b.len());
    assert_eq!(a.iter().zip(b).position(|(a, b)| a != b), None);
}

/// At this rate three bits fit inside the MOV that starts sending.
/// A run with a single RX level per instruction cannot recover the bytes.
#[test]
fn gamecom_link_duplex_matches_lockstep_after_speculative_rollback() {
    let [reference, replay] = [Schedule::Lockstep, Schedule::Speculative].map(|schedule| {
        let mut bench = pair(&send(0x1c, 1, 0x55), &send(0x1c, 1, 0xaa), schedule);
        let mut host = Host::default();
        turn(&mut bench, &mut host);
        turn(&mut bench, &mut host);
        for (index, peer) in [(LEFT, 0xaa), (RIGHT, 0x55)] {
            let console = bench.seat(index).unwrap();
            assert_eq!(console.cut(), Time::gamecom(2 * NOMINAL_FIELD_TICKS));
            assert_eq!(uart(console), [peer, 3, 8]);
        }
        assert_eq!(host.rollbacks > 0, schedule == Schedule::Speculative);
        bench.save().unwrap().encode()
    });
    same(&reference, &replay);
}

/// 14,400 baud, two stops and even parity. The second field ends during
/// data bit 1. Restart from its file and check the receiver's interrupt
/// handler actually ran and acknowledged the request.
#[test]
fn gamecom_link_bench_file_restores_both_shifters_and_wakes_halt() {
    let tx = send(0x11, 12, 0x53);
    let mut rx = setup(0x09, 12);
    rx.extend([set(0x1d, 0xf0), set(0x10, 8), set(0x1f, 1)].concat());
    let mut bench = pair(&tx, &rx, Schedule::Speculative);
    let mut host = Host::default();
    turn(&mut bench, &mut host);
    turn(&mut bench, &mut host);
    assert_eq!(uart(bench.seat(LEFT).unwrap()), [0, 0, 0]);
    assert_eq!(uart(bench.seat(RIGHT).unwrap()), [0, 0x22, 0]);
    let saved = BenchFile::decode(&bench.save().unwrap().encode()).unwrap();
    let mut resumed = pair(&tx, &rx, Schedule::Speculative);
    resumed.load(&saved).unwrap();
    for consoles in [&mut bench, &mut resumed] {
        turn(consoles, &mut host);
        assert_eq!(uart(consoles.seat(LEFT).unwrap()), [0, 2, 8]);
        let receiver = consoles.seat(RIGHT).unwrap();
        assert_eq!(uart(receiver), [0x53, 2, 0]);
        assert_eq!(
            &receiver.machine().board().memory.ram.bytes()[0x96..=0x97],
            &[1, 0x53]
        );
    }
    same(
        &bench.save().unwrap().encode(),
        &resumed.save().unwrap().encode(),
    );
}

#[test]
fn gamecom_link_overrun_keeps_first_byte_until_guest_reads_data() {
    let mut tx = send(0x14, 12, 0x46);
    // Exactly 40 MOVs per frame. The next write shares the completion tick.
    tx.extend([set(0x90, 0); 39].concat());
    tx.extend(set(0x2b, 0x97));
    let mut rx = setup(0x0c, 12);
    rx.extend([set(0x90, 0); 80].concat());
    for (from, to) in [(0x2d, 0x91), (0x2d, 0x92), (0x2c, 0x93), (0x2d, 0x94)] {
        rx.extend([0x48, from, to]);
    }
    let mut bench = pair(&tx, &rx, Schedule::Speculative);
    for _ in 0..3 {
        turn(&mut bench, &mut Host::default());
    }
    let receiver = bench.seat(RIGHT).unwrap();
    let ram = receiver.machine().board().memory.ram.bytes();
    assert_eq!(&ram[0x91..=0x94], &[0x13, 3, 0x46, 2]);
    assert_eq!(uart(receiver), [0x46, 2, 8]);
}

/// Each port samples independently. At double the sender's rate the
/// receiver sees a low data bit at its first stop sample.
#[test]
fn gamecom_link_parity_framing_and_disabled_receive_follow_local_clock() {
    for (control, limit, expected) in [
        (0x0a, 2, [0, 0x07, 8]), // even sent, odd expected
        (0x0c, 1, [0, 0x1b, 8]), // two bad frames with no intervening read
        (0, 2, [0, 2, 0]),
    ] {
        let mut bench = pair(
            &send(0x10, 2, 0),
            &setup(control, limit),
            Schedule::Speculative,
        );
        for _ in 0..2 {
            turn(&mut bench, &mut Host::default());
        }
        assert_eq!(uart(bench.seat(RIGHT).unwrap()), expected);
    }
}

/// The CPU selects sub/2 with the main oscillator running. A single MOV
/// spans a whole frame. Save between half-periods, then right on a shift.
#[test]
fn gamecom_link_subclock_cuts_never_publish_future_edges() {
    let mut code = setup(0x14, 1);
    code.extend(set(0x1a, 0xb8));
    code.push(0xf0);
    code.extend(set(0x2b, 0x55));
    let mut tx = seat(Model::Original, &code);
    let start = WARM + 4 * MOV + 2 * 64;
    assert!(until(&mut tx, start).is_empty());
    assert_eq!(until(&mut tx, start + 1), [(Time::gamecom(start), 0)]);
    assert_eq!(tx.machine().now().edge, start + 6 * 1_350);
    let odd = tx.checkpoint().unwrap();
    let before = tx.digest().unwrap();
    let end = start + 10 * BIT;
    let expected: Vec<_> = (1..10)
        .map(|i| (Time::gamecom(start + i * BIT), i % 2))
        .collect();
    assert_eq!(until(&mut tx, end), expected);
    assert_eq!(uart(&tx), [0, 0, 0]);
    assert!(until(&mut tx, end + 1).is_empty());
    assert_eq!(uart(&tx), [0, 2, 8]);
    let after = tx.checkpoint().unwrap();
    tx.restore(&odd).unwrap();
    assert_eq!(tx.digest().unwrap(), before);
    let mut split = Vec::new();
    for tick in start + 2..=end + 1 {
        split.extend(until(&mut tx, tick));
        if tick == start + BIT {
            assert!(split.is_empty());
            let edge = tx.checkpoint().unwrap();
            tx.restore(&edge).unwrap();
        }
    }
    assert_eq!(split, expected);
    same(&tx.checkpoint().unwrap().0, &after.0);
}

/// Low at the first match, high exactly at the start-bit sample.
/// The rise cancels the false start even though both are in one step.
#[test]
fn gamecom_link_arrival_precedes_coincident_sample_and_waits_at_bound() {
    let mut rx = seat(Model::PocketPro, &setup(0x0c, 1));
    let sample = START + BIT / 2;
    deliver(&mut rx, START + 1, 0);
    deliver(&mut rx, sample, 1);
    assert!(until(&mut rx, sample).is_empty());
    assert_eq!(uart(&rx), [0, 0x22, 0]);
    assert!(!rx.machine().serial_pins().rx);
    let at_sample = rx.checkpoint().unwrap();
    until(&mut rx, sample + 1);
    assert!(rx.machine().serial_pins().rx);
    assert_eq!(uart(&rx), [0, 2, 0]);

    // Restoring discards the queued rise. The saved low is sampled again.
    deliver(&mut rx, sample + 5, 1);
    rx.restore(&at_sample).unwrap();
    until(&mut rx, sample + 6);
    assert_eq!(uart(&rx), [0, 0x22, 0]);
    assert!(!rx.machine().serial_pins().rx);
}

/// STOP changes to the sub oscillator and stops the main clock. The
/// instruction itself still contributes its final 128 ticks to timer 0.
#[test]
fn gamecom_link_stopped_main_clock_preserves_the_last_shift() {
    let mut code = send(0x14, 1, 0x55);
    code.extend(set(0x1a, 0xf8));
    code.push(0xf0);
    let mut tx = seat(Model::Original, &code);
    let switch = START + 2 * MOV;
    let end = switch + 2 * 64;
    let changes = until(&mut tx, switch + 1);
    assert_eq!(changes.len(), 7);
    let saved = tx.checkpoint().unwrap();
    for _ in 0..2 {
        tx.restore(&saved).unwrap();
        assert_eq!(until(&mut tx, end + 50_000), [(Time::gamecom(end), 1)]);
        assert_eq!(uart(&tx), [0, 0, 0]);
        assert!(!tx.machine().board().memory.registers.clock.main_runs());
        assert_eq!(
            u64::from(tx.machine().board().memory.registers.sub_phase),
            tx.machine().now().edge % 675
        );
    }
}

#[test]
fn gamecom_link_reset_releases_low_tx_once_and_leaves_rx_driven() {
    let mut tx = seat(Model::Original, &send(0x1c, 1, 0x55));
    let cut = START + 5;
    deliver(&mut tx, START, 0);
    let run = TurnBound::Until(Time::gamecom(cut));
    assert_eq!(tx.turn(run, &mut Host::default()), TurnOutcome::Reached);
    deliver(&mut tx, cut + 10, 1);
    let reset = HostEvent {
        at: None,
        kind: HostEventKind::Reset(ResetKind::Soft),
    };
    tx.admit(&[reset]).unwrap();
    let reset_cut = tx.checkpoint().unwrap();
    assert!(until(&mut tx, cut).is_empty());
    let release = [(Time::gamecom(cut), 1)];
    assert_eq!(until(&mut tx, cut + 1), release);
    assert!(until(&mut tx, cut + 2_000).is_empty());
    assert!(!tx.machine().serial_pins().rx);
    tx.restore(&reset_cut).unwrap();
    assert_eq!(until(&mut tx, cut + 2_000), release);
    assert_eq!(uart(&tx), [0, 2, 0]);
}

/// The unsupported instruction begins exactly at the third shift.
/// The bench owns only drives strictly before the retained fault cut.
#[test]
fn gamecom_link_fault_replays_only_the_exclusive_prefix() {
    let mut code = send(0x14, 1, 0x55);
    code.push(0x2d); // U-4422
    let mut tx = seat(Model::Original, &code);
    let bound = TurnBound::Until(Time::gamecom(START + 15 * BIT));
    let mut changes = Vec::new();
    for _ in 0..2 {
        assert!(matches!(
            tx.turn(bound, &mut Host::default()),
            TurnOutcome::Failed(SeatFault::Reported(_))
        ));
        assert_eq!(tx.cut(), Time::gamecom(START + MOV));
        tx.link_end(GAMECOM_UART).unwrap().take_drives(&mut changes);
        assert_eq!(
            changes,
            [
                (Time::gamecom(START), 0),
                (Time::gamecom(START + BIT), 1),
                (Time::gamecom(START + 2 * BIT), 0),
            ]
        );
        assert!(!tx.machine().serial_pins().tx);
    }
}

#[test]
fn gamecom_link_failed_transmitter_releases_the_peer_on_resume() {
    let mut tx = send(0x14, 1, 0x55);
    tx.push(0x2d); // Fault after the start bit and two data bits.
    let mut bench = pair(&tx, &setup(0x0c, 1), Schedule::Speculative);
    let mut host = Host::default();
    turn(&mut bench, &mut host);
    let report = bench.step(&mut host).unwrap();
    assert!(matches!(
        report.end,
        TurnEnd::Failed(SeatFault::Reported(_))
    ));
    assert_eq!(report.seat, LEFT);
    assert!(host.rollbacks > 0);
    let receiver = bench.seat(RIGHT).unwrap();
    assert_eq!(receiver.cut(), Time::gamecom(START + MOV + 1));
    assert!(!receiver.machine().serial_pins().rx);
    bench
        .apply(BenchEvent::Reset {
            seat: LEFT,
            kind: ResetKind::Soft,
        })
        .unwrap();
    turn(&mut bench, &mut host);
    let receiver = bench.seat(RIGHT).unwrap();
    assert!(receiver.machine().serial_pins().rx);
    // The two retained bits are 1, 0. The released line supplies six ones.
    assert_eq!(uart(receiver), [0xfd, 3, 8]);
    assert_eq!(receiver.cut(), Time::gamecom(2 * NOMINAL_FIELD_TICKS));
}

#[test]
fn gamecom_link_refuses_wrong_clocks_levels_bounds_and_checkpoints() {
    let mut cable = gamecom_link_cable([LEFT, RIGHT]).cable;
    let mut rx = seat(Model::Original, &[]);
    let clock = SeatClock::new(rx.rate(), rx.cut(), 0).unwrap();
    let other = SeatClock::new(rx.rate(), Time::ngp(0), 0).unwrap();
    assert!(cable.accepts(&[clock, clock]));
    assert!(!cable.accepts(&[clock]));
    assert!(!cable.accepts(&[clock, other]));
    let mut slow = rx.rate();
    slow.numerator /= 2;
    let wrong = SeatClock::new(slow, rx.cut(), 0).unwrap();
    assert!(!cable.accepts(&[wrong, wrong]));
    assert_eq!(cable.restore(&[1]), Err(StateError::Invalid));
    until(&mut rx, 675);
    let saved = rx.checkpoint().unwrap();
    let mut broken = saved.clone();
    broken.0[8] ^= 1;
    assert_eq!(rx.restore(&broken), Err(StateError::Invalid));
    let foreign = seat(Model::PocketPro, &[]).checkpoint().unwrap();
    assert_eq!(rx.restore(&foreign), Err(StateError::Incompatible));
    for at in [
        Time::gamecom(674),
        Time::ngp(675),
        Time::gamecom(GamecomTimebase::HORIZON),
    ] {
        assert_eq!(
            rx.turn(TurnBound::Until(at), &mut Host::default()),
            TurnOutcome::Failed(SeatFault::BadCut)
        );
    }
    deliver(&mut rx, 675, 2);
    assert_eq!(
        rx.turn(TurnBound::Until(Time::gamecom(676)), &mut Host::default()),
        TurnOutcome::Failed(SeatFault::Contract)
    );
    same(&saved.0, &rx.checkpoint().unwrap().0);
}

#[test]
fn gamecom_link_releases_both_keys_and_stylus_when_rerouted() {
    let mut console = seat(Model::Original, &[]);
    let keys = HostEvent {
        at: None,
        kind: HostEventKind::Device {
            path: DevicePath::port(0),
            input: DeviceInput {
                actions: 1 << 8,
                ..DeviceInput::default()
            },
        },
    };
    let stylus = HostEvent {
        at: None,
        kind: HostEventKind::Gun {
            port: 0,
            secondary: false,
            input: GunInput {
                x: 199,
                y: 159,
                offscreen: false,
                buttons: 1,
            },
        },
    };
    assert_eq!(
        console.admit(&[keys.clone(), stylus.clone()]),
        Err(EventError::Unsupported)
    );
    let gap = HostEvent {
        at: None,
        kind: HostEventKind::Device {
            path: DevicePath {
                sockets: [0, 1, 0],
                ..DevicePath::port(0)
            },
            input: DeviceInput::default(),
        },
    };
    assert_eq!(console.admit(&[gap]), Err(EventError::Refused));
    assert_eq!(console.machine().board().memory.inputs, Inputs::NONE);
    console.admit(&[keys]).unwrap();
    console.admit(&[stylus]).unwrap();
    let held = console.machine().board().memory.inputs;
    assert!(held.held(Key::A));
    assert_eq!(held.pointer.buttons, 1);
    console.release_port(0).unwrap();
    assert_eq!(console.machine().board().memory.inputs, Inputs::NONE);
}
