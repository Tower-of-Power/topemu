// SPDX-License-Identifier: MPL-2.0
use alloc::vec::Vec;
use core::num::{NonZeroU8, NonZeroU32, NonZeroU64, NonZeroUsize};

use super::*;

#[derive(Default)]
struct Port {
    tx: Option<Tx>,
    received: Vec<(u64, Rx)>,
}

impl Endpoint<Uart> for Port {
    fn drive(&mut self, _: u64) -> Option<Tx> {
        self.tx.take()
    }

    fn receive(&mut self, at: u64, input: Rx) {
        self.received.push((at, input));
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

fn frame(byte: u8) -> Tx {
    Tx {
        byte: Some(byte),
        rts: true,
        dtr: false,
    }
}

fn cable(wire: Wiring, latency: u64) -> Harness<Uart, Wiring> {
    Harness::new(Uart, wire, NonZeroU64::new(latency).unwrap())
}

#[test]
fn duplex_frames_and_control_changes_cross_at_distinct_cuts() {
    type Trace = Vec<(u64, Rx)>;

    fn run(split: bool) -> (Trace, Trace) {
        let mut link = cable(Wiring::NullModem, 5);
        let (mut a, mut b) = (Port::default(), Port::default());
        a.tx = Some(frame(0));
        b.tx = Some(Tx {
            byte: Some(0xff),
            rts: false,
            dtr: true,
        });
        link.drive(&mut a, &mut b).unwrap();
        link.advance_to(2, &mut a, &mut b).unwrap();
        b.tx = Some(Tx::default());
        link.drive(&mut a, &mut b).unwrap();
        assert_eq!(link.next_arrival(), Some(5));
        if split {
            link.advance_to(4, &mut a, &mut b).unwrap();
            assert!(a.received.is_empty() && b.received.is_empty());
        }
        link.advance_to(5, &mut a, &mut b).unwrap();
        assert_eq!(link.next_arrival(), Some(7));
        link.advance_to(7, &mut a, &mut b).unwrap();
        assert_eq!(link.next_arrival(), None);
        (a.received, b.received)
    }

    let (a, b) = run(false);
    assert_eq!(run(true), (a.clone(), b.clone()));
    let from_b = Rx {
        byte: Some(0xff),
        cts: false,
        dsr: true,
    };
    let from_a = Rx {
        byte: Some(0),
        cts: true,
        dsr: false,
    };
    assert_eq!(a, [(5, from_b), (7, Rx::default())]);
    assert_eq!(b, [(5, from_a)]);
}

#[test]
fn open_uart_is_silent_and_loopback_is_local_and_delayed() {
    for wire in [Wiring::Open, Wiring::Loopback] {
        let mut link = cable(wire, 3);
        let (mut a, mut b) = (Port::default(), Port::default());
        a.tx = Some(frame(0x55));
        link.drive(&mut a, &mut b).unwrap();
        assert!(a.received.is_empty());
        link.advance_to(3, &mut a, &mut b).unwrap();
        assert!(b.received.is_empty());
        if wire == Wiring::Open {
            assert!(a.received.is_empty());
        } else {
            let looped = Rx {
                byte: Some(0x55),
                cts: true,
                dsr: false,
            };
            assert_eq!(a.received, [(3, looped)]);
        }
    }
}

#[derive(Default)]
struct Shifter {
    data: u8,
    pulse: bool,
    samples: Vec<u64>,
}

impl Endpoint<Clocked> for Shifter {
    fn drive(&mut self, _: u64) -> Shift {
        Shift {
            bit: self.data & 0x80 != 0,
            strobe: core::mem::take(&mut self.pulse),
        }
    }

    fn receive(&mut self, at: u64, bit: bool) {
        self.data = (self.data << 1) | u8::from(bit);
        self.samples.push(at);
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

#[test]
fn only_master_strobes_exchange_pre_shift_bits_in_both_directions() {
    for master in [End::A, End::B] {
        let mode = Clocked { master, idle: true };
        let mut link = Harness::new(mode, Wiring::NullModem, NonZeroU64::MIN);
        let (mut a, mut b) = (Shifter::default(), Shifter::default());
        a.data = 0xa2;
        b.data = 0x37;
        a.pulse = master == End::B;
        b.pulse = master == End::A;
        link.drive(&mut a, &mut b).unwrap();
        assert_eq!(link.next_arrival(), None);
        for tick in 1..=8 {
            link.advance_to(tick, &mut a, &mut b).unwrap();
            a.pulse = master == End::A;
            b.pulse = master == End::B;
            link.drive(&mut a, &mut b).unwrap();
        }
        link.advance_to(9, &mut a, &mut b).unwrap();
        assert_eq!((a.data, b.data), (0x37, 0xa2));
        assert_eq!(a.samples, [2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(a.samples, b.samples);
    }
}

#[test]
fn isolated_master_samples_idle_or_its_own_looped_bit() {
    for idle in [false, true] {
        let mode = Clocked {
            master: End::B,
            idle,
        };
        let bits = [Shift {
            bit: !idle,
            strobe: true,
        }; 2];
        assert_eq!(mode.settle(&Wiring::Open, bits), [None, Some(idle)]);
        assert_eq!(mode.settle(&Wiring::Loopback, bits), [None, Some(!idle)]);
    }
}

fn clock(hz: u64, baud: u32) -> FrameClock {
    FrameClock::new(
        NonZeroU64::new(hz).unwrap(),
        NonZeroU32::new(baud).unwrap(),
        NonZeroU8::new(10).unwrap(),
    )
    .unwrap()
}

#[test]
fn baud_countdown_and_cable_latency_are_each_charged_once() {
    for (baud, ticks) in [(9_600, 3200), (38_400, 800)] {
        let mut tx = clock(3_072_000, baud);
        let mut link = cable(Wiring::NullModem, 4);
        let (mut a, mut b) = (Port::default(), Port::default());
        let done = tx.launch(11).unwrap();
        assert_eq!(done, 11 + ticks);
        assert_eq!(tx.launch(done - 1), Err(TimingError::Busy));
        link.advance_to(done, &mut a, &mut b).unwrap();
        a.tx = Some(frame(9));
        link.drive(&mut a, &mut b).unwrap();
        assert_eq!(link.next_arrival(), Some(11 + ticks + 4));
        link.advance_to(done + 4, &mut a, &mut b).unwrap();
        assert_eq!(b.received[0].1.byte, Some(9));
    }
}

#[test]
fn fractional_baud_carries_phase_until_idle_or_reset() {
    let mut tx = clock(1_000_000, 38_400);
    let mut at = 0;
    for n in 1..=96_u64 {
        at = tx.launch(at).unwrap();
        assert_eq!(at, (n * 10_000_000).div_ceil(38_400));
    }
    assert_eq!(at, 25_000);
    assert_eq!(tx.launch(at).unwrap(), 25_261);
    assert_eq!(tx.launch(26_000).unwrap(), 26_261);
    tx.reset();
    assert_eq!(tx.launch(0).unwrap(), 261);
    assert_eq!(tx.launch(u64::MAX), Err(TimingError::Horizon));
    assert_eq!(tx.launch(261).unwrap(), 521);
    assert!(FrameClock::new(NonZeroU64::MIN, NonZeroU32::MAX, NonZeroU8::MIN).is_none());
}

#[test]
fn invalid_cuts_do_not_consume_drives_or_pending_arrivals() {
    let mut link = cable(Wiring::NullModem, 2);
    let (mut a, mut b) = (Port::default(), Port::default());
    a.tx = Some(frame(1));
    link.drive(&mut a, &mut b).unwrap();
    a.tx = Some(frame(2));
    link.advance_to(0, &mut a, &mut b).unwrap();
    assert_eq!(link.drive(&mut a, &mut b), Err(TimingError::Duplicate));
    assert_eq!(
        link.advance_to(3, &mut a, &mut b),
        Err(TimingError::SkippedArrival)
    );
    link.advance_to(2, &mut a, &mut b).unwrap();
    assert_eq!(b.received[0].1.byte, Some(1));
    assert_eq!(
        link.advance_to(1, &mut a, &mut b),
        Err(TimingError::Backward)
    );
    link.advance_to(u64::MAX, &mut a, &mut b).unwrap();
    assert_eq!(link.drive(&mut a, &mut b), Err(TimingError::Horizon));
    assert_eq!(a.tx, Some(frame(2)));
}

#[test]
fn cold_reset_clears_endpoints_and_in_flight_batches() {
    let mut link = cable(Wiring::NullModem, 3);
    let (mut a, mut b) = (Port::default(), Port::default());
    link.advance_to(5, &mut a, &mut b).unwrap();
    a.tx = Some(frame(1));
    link.drive(&mut a, &mut b).unwrap();
    b.tx = Some(frame(2));
    link.reset(&mut a, &mut b);
    assert_eq!(link.next_arrival(), None);
    assert_eq!(b.tx, None);
    b.tx = Some(frame(3));
    link.drive(&mut a, &mut b).unwrap();
    link.advance_to(3, &mut a, &mut b).unwrap();
    link.advance_to(8, &mut a, &mut b).unwrap();
    assert!(b.received.is_empty());
    assert_eq!(a.received[0].1.byte, Some(3));
}

#[test]
fn reliable_stream_retries_without_loss_and_drains_before_eof() {
    let mut stream = ByteStream::new(NonZeroUsize::new(2).unwrap());
    assert_eq!(stream.read(), Read::Pending);
    stream.write(7).unwrap();
    stream.write(7).unwrap();
    assert_eq!(stream.write(0), Err(WriteError::Full));
    assert_eq!(stream.read(), Read::Byte(7));
    stream.write(0).unwrap();
    stream.close();
    assert_eq!(stream.write(8), Err(WriteError::Closed));
    assert_eq!(stream.peek(), Read::Byte(7));
    assert_eq!(stream.read(), Read::Byte(7));
    assert_eq!(stream.read(), Read::Byte(0));
    assert_eq!(stream.read(), Read::Eof);
    assert_eq!(stream.read(), Read::Eof);
    stream.reset();
    stream.write(9).unwrap();
    stream.reset();
    assert_eq!(stream.peek(), Read::Pending);
}

#[test]
fn recorded_peer_replays_control_and_payload_without_a_live_service() {
    let events = [(0, Tx::default()), (6, frame(42)), (11, Tx::default())];
    let mut peer = Replay::new(&events).unwrap();
    let mut link = cable(Wiring::NullModem, 2);
    let (mut modem, mut guest) = (Port::default(), Port::default());
    for _ in 0..2 {
        while let Some(at) = peer.deadline() {
            link.advance_to(at, &mut modem, &mut guest).unwrap();
            modem.tx = peer.take_at(at).unwrap().copied();
            assert_eq!(peer.take_at(at), Ok(None));
            link.drive(&mut modem, &mut guest).unwrap();
            link.advance_to(at + 2, &mut modem, &mut guest).unwrap();
        }
        assert_eq!(guest.received.len(), 3);
        assert_eq!(guest.received[0], (2, Rx::default()));
        assert_eq!(guest.received[1].0, 8);
        assert_eq!(guest.received[1].1.byte, Some(42));
        assert_eq!(guest.received[2], (13, Rx::default()));
        peer.reset();
        link.reset(&mut modem, &mut guest);
    }
}

#[test]
fn replay_rejects_ambiguous_or_missed_batches() {
    assert_eq!(
        Replay::new(&[(1, ()), (1, ())]).unwrap_err(),
        TimingError::Duplicate
    );
    assert_eq!(
        Replay::new(&[(2, ()), (1, ())]).unwrap_err(),
        TimingError::Backward
    );
    let mut peer = Replay::new(&[(3, 7)]).unwrap();
    assert_eq!(peer.take_at(2), Ok(None));
    assert_eq!(peer.take_at(1), Err(TimingError::Backward));
    assert_eq!(peer.take_at(4), Err(TimingError::SkippedArrival));
    assert_eq!(peer.take_at(3), Ok(Some(&7)));
}
