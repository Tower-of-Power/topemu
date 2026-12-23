// SPDX-License-Identifier: MPL-2.0
//! A telephone call between two adapters, with no service in between.
//!
//! A [`Handset`] is the phone on one adapter. An [`Exchange`] joins two of
//! them. They talk in 64-bit words, at most one per tick and direction, and a
//! word that is sent at tick `t` arrives at `t + LINE_LATENCY_TICKS`. Both are
//! plain state: whoever owns the machines carries the words and keeps the
//! clock, which is the clock of the adapters.
//!
//! ## Messages
//!
//! ```text
//! Byte   Content
//! 0      Kind
//! 1      Low byte of the ticket of the request, 0 for a message without one
//! 2      Number of data bytes
//! 3...   Data, then zeros up to a multiple of 8. Big-endian words
//!
//! Handset to exchange            Exchange to handset
//! $12, $14, $15 and others:      $01 rings       $04 busy
//!      a command, with its data  $02 line lost   $05 failed
//! $FE  the adapter hung up       $03 connected   $06 data, up to 254 bytes
//! $FF  it cannot ring now
//! ```
//!
//! ## Rules
//!
//! 1. Any number reaches the other phone (U-3870). It is busy if it rings,
//!    dials or is in a call.
//! 2. If the adapter cannot ring yet, because no session is open or a command
//!    is in progress, the exchange rings again after 1 s. After 60 s without
//!    an answer the dial fails.
//! 3. In a call each `$15` hands over its data and takes what has arrived. It
//!    never waits (header note 15).
//! 4. When one side hangs up, sleeps or ends its session, the other loses the
//!    line.
//! 5. There is no internet service on this line. Every other command fails.

use alloc::{collections::VecDeque, vec::Vec};

use crate::{
    MAX_DATA, MobileAdapter, ServiceAnswer, ServiceEvent, ServiceRequest, Signal, TICKS_PER_SECOND,
};

/// Time of a word on the line, about 16 ms. No measurement exists (U-3870).
pub const LINE_LATENCY_TICKS: u64 = 1 << 18;
/// Time between two attempts to ring (rule 2).
pub const RING_TICKS: u64 = TICKS_PER_SECOND;
const RINGS: u8 = 60;
/// Most data that waits for one side. What comes after it is lost.
const BACKLOG: usize = 4096;
const HEAD: usize = 3;

const DIAL: u8 = 0x12;
const PICK_UP: u8 = 0x14;
const TRANSFER: u8 = 0x15;
const HUNG_UP: u8 = 0xfe;
const CANNOT_RING: u8 = 0xff;

const RING: u8 = 1;
const LOST: u8 = 2;
const CONNECTED: u8 = 3;
const BUSY: u8 = 4;
const FAILED: u8 = 5;
const DATA: u8 = 6;

fn words(kind: u8, tag: u8, data: &[u8]) -> impl Iterator<Item = u64> {
    let length = u8::try_from(data.len()).unwrap_or(u8::MAX);
    let mut bytes = Vec::from([kind, tag, length]);
    bytes.extend_from_slice(&data[..usize::from(length)]);
    let count = bytes.len().div_ceil(8);
    bytes.resize(count * 8, 0);
    (0..count).map(move |i| {
        let mut word = [0; 8];
        word.copy_from_slice(&bytes[i * 8..i * 8 + 8]);
        u64::from_be_bytes(word)
    })
}

struct Message {
    kind: u8,
    tag: u8,
    data: Vec<u8>,
}

/// The words of a message that is not complete yet.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Inbox(Vec<u8>);

impl Inbox {
    fn push(&mut self, word: u64) -> Option<Message> {
        self.0.extend_from_slice(&word.to_be_bytes());
        let end = HEAD + usize::from(self.0[2]);
        if self.0.len() < end {
            return None;
        }
        let bytes = core::mem::take(&mut self.0);
        Some(Message {
            kind: bytes[0],
            tag: bytes[1],
            data: bytes[HEAD..end].to_vec(),
        })
    }

    /// Whether the bytes can be the start of a message.
    fn valid(&self) -> bool {
        self.0.len().is_multiple_of(8)
            && self
                .0
                .get(2)
                .is_none_or(|&length| self.0.len() < HEAD + usize::from(length))
    }
}

const fn tag(ticket: u32) -> u8 {
    ticket.to_be_bytes()[3]
}

/// The phone on one adapter.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Handset {
    inbox: Inbox,
    /// Words with the tick at which they leave, in order.
    outbox: VecDeque<(u64, u64)>,
}

impl Handset {
    /// Pass on what the adapter did at `at`.
    pub fn signal(&mut self, signal: Signal<'_>, at: u64) {
        match signal {
            Signal::Request(ServiceRequest {
                ticket,
                command,
                data,
            }) => self.send(command, tag(ticket), data, at),
            Signal::HungUp => self.send(HUNG_UP, 0, &[], at),
        }
    }

    /// Take a word from the line. Returns the event that the adapter must get
    /// at the same tick. Call [`Self::refused`] if it does not take it.
    pub fn receive(&mut self, adapter: &MobileAdapter, word: u64) -> Option<ServiceEvent> {
        let message = self.inbox.push(word)?;
        let answer = match message.kind {
            RING => return Some(ServiceEvent::Ringing),
            LOST => return Some(ServiceEvent::LineLost),
            CONNECTED => ServiceAnswer::Connected,
            BUSY => ServiceAnswer::Busy,
            DATA => ServiceAnswer::Data(message.data.into()),
            _ => ServiceAnswer::Failed,
        };
        // The adapter may have given up the request in the meantime.
        let ticket = adapter.service_request()?.ticket;
        (tag(ticket) == message.tag).then_some(ServiceEvent::Answer { ticket, answer })
    }

    /// The adapter refused `event` at `at`.
    pub fn refused(&mut self, event: &ServiceEvent, at: u64) {
        if *event == ServiceEvent::Ringing {
            self.send(CANNOT_RING, 0, &[], at);
        }
    }

    /// Append the words that leave before `end`, with their ticks.
    pub fn take(&mut self, end: u64, out: &mut Vec<(u64, u64)>) {
        while let Some(&word) = self.outbox.front()
            && word.0 < end
        {
            out.push(word);
            self.outbox.pop_front();
        }
    }

    fn send(&mut self, kind: u8, tag: u8, data: &[u8], at: u64) {
        let free = self.outbox.back().map_or(0, |last| last.0 + 1);
        self.outbox
            .extend((at.max(free)..).zip(words(kind, tag, data)));
    }

    #[must_use]
    pub fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put_bytes(&mut out, &self.inbox.0);
        put_length(&mut out, self.outbox.len());
        for (at, word) in &self.outbox {
            out.extend(at.to_be_bytes());
            out.extend(word.to_be_bytes());
        }
        out
    }

    /// `None` for bytes that [`Self::save`] did not write.
    #[must_use]
    pub fn load(bytes: &[u8]) -> Option<Self> {
        let mut from = Reader(bytes);
        let inbox = Inbox(from.bytes()?);
        let outbox = (0..from.length()?)
            .map(|_| Some((from.word()?, from.word()?)))
            .collect::<Option<VecDeque<_>>>()?;
        let ordered = outbox
            .iter()
            .zip(outbox.iter().skip(1))
            .all(|(first, second)| first.0 < second.0);
        (from.0.is_empty() && inbox.valid() && ordered).then_some(Self { inbox, outbox })
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Call {
    #[default]
    Idle = 0,
    /// It dials and waits for the other side.
    Dialling = 1,
    Ringing = 2,
    Talking = 3,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Side {
    call: Call,
    /// The tag of its dial command, for the answer.
    dial: u8,
    inbox: Inbox,
    /// Words that leave one per tick.
    outbox: VecDeque<u64>,
    /// Data from the other side.
    data: Vec<u8>,
}

impl Side {
    fn send(&mut self, kind: u8, tag: u8, data: &[u8]) {
        self.outbox.extend(words(kind, tag, data));
    }

    fn end_call(&mut self) {
        self.call = Call::Idle;
        self.data.clear();
    }

    /// End the call from the other side.
    fn lose_line(&mut self) {
        if matches!(self.call, Call::Ringing | Call::Talking) {
            self.send(LOST, 0, &[]);
            self.end_call();
        }
    }
}

/// The line between two handsets, which have the numbers 0 and 1.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Exchange {
    sides: [Side; 2],
    /// The last tick given to [`Self::settle`].
    settled: u64,
    /// The next attempt to ring, and how many are left.
    ring: Option<(u64, u8)>,
}

impl Exchange {
    /// The next tick at which the exchange acts by itself, after the last one
    /// it was settled at.
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        let sends = self.sides.iter().any(|side| !side.outbox.is_empty());
        let word = sends.then_some(self.settled + 1);
        let ring = self.ring.map(|(at, _)| at);
        word.into_iter().chain(ring).min()
    }

    /// Everything that happens at `at`: `driven` holds the words that the
    /// handsets sent, by their number. Append the words for them to `out`.
    pub fn settle(&mut self, at: u64, driven: &[(u8, u64)], out: &mut Vec<(u8, u64)>) {
        self.settled = at;
        if let Some((due, left)) = self.ring
            && due <= at
        {
            self.ring_again(at, left);
        }
        for &(end, word) in driven {
            let end = usize::from(end);
            if let Some(side) = self.sides.get_mut(end)
                && let Some(message) = side.inbox.push(word)
            {
                self.take(end, &message, at);
            }
        }
        for (end, side) in (0..).zip(&mut self.sides) {
            out.extend(side.outbox.pop_front().map(|word| (end, word)));
        }
    }

    fn pair(&mut self, end: usize) -> (&mut Side, &mut Side) {
        let [first, second] = &mut self.sides;
        if end == 0 {
            (first, second)
        } else {
            (second, first)
        }
    }

    fn ring_again(&mut self, at: u64, left: u8) {
        let end = usize::from(self.sides[1].call == Call::Dialling);
        let (caller, other) = self.pair(end);
        if left == 0 {
            caller.send(FAILED, caller.dial, &[]);
            caller.end_call();
            other.lose_line();
            self.ring = None;
            return;
        }
        if other.call == Call::Idle {
            other.call = Call::Ringing;
            other.send(RING, 0, &[]);
        }
        self.ring = Some((at + RING_TICKS, left - 1));
    }

    fn take(&mut self, end: usize, message: &Message, at: u64) {
        let &Message { kind, tag, .. } = message;
        let (side, other) = self.pair(end);
        match (kind, side.call) {
            (DIAL, Call::Idle) if other.call == Call::Idle => {
                side.call = Call::Dialling;
                side.dial = tag;
                self.ring_again(at, RINGS);
            }
            (DIAL, _) => side.send(BUSY, tag, &[]),
            (PICK_UP, Call::Ringing) => {
                side.call = Call::Talking;
                side.send(CONNECTED, tag, &[]);
                other.call = Call::Talking;
                other.send(CONNECTED, other.dial, &[]);
                self.ring = None;
            }
            (TRANSFER, Call::Talking) => {
                let sent = message.data.get(1..).unwrap_or_default();
                let room = BACKLOG - other.data.len();
                other.data.extend(sent.iter().take(room));
                let count = side.data.len().min(MAX_DATA - 1);
                let data: Vec<_> = side.data.drain(..count).collect();
                side.send(DATA, tag, &data);
            }
            // The exchange rings again later (rule 2).
            (CANNOT_RING, Call::Ringing) => side.call = Call::Idle,
            (CANNOT_RING, _) | (HUNG_UP, Call::Idle) => {}
            (HUNG_UP, call) => {
                side.end_call();
                // The caller of a phone that rings does not hear that.
                if call != Call::Ringing {
                    other.lose_line();
                    self.ring = None;
                }
            }
            _ => side.send(FAILED, tag, &[]),
        }
    }

    #[must_use]
    pub fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for side in &self.sides {
            out.extend([side.call as u8, side.dial]);
            put_bytes(&mut out, &side.inbox.0);
            put_bytes(&mut out, &side.data);
            put_length(&mut out, side.outbox.len());
            out.extend(side.outbox.iter().flat_map(|word| word.to_be_bytes()));
        }
        out.extend(self.settled.to_be_bytes());
        if let Some((at, left)) = self.ring {
            out.push(left);
            out.extend(at.to_be_bytes());
        }
        out
    }

    /// `None` for bytes that [`Self::save`] did not write.
    #[must_use]
    pub fn load(bytes: &[u8]) -> Option<Self> {
        let mut from = Reader(bytes);
        let mut sides = <[Side; 2]>::default();
        for side in &mut sides {
            side.call = match from.byte()? {
                0 => Call::Idle,
                1 => Call::Dialling,
                2 => Call::Ringing,
                3 => Call::Talking,
                _ => return None,
            };
            side.dial = from.byte()?;
            side.inbox = Inbox(from.bytes()?);
            side.data = from.bytes()?;
            side.outbox = (0..from.length()?)
                .map(|_| from.word())
                .collect::<Option<_>>()?;
        }
        let settled = from.word()?;
        let ring = if from.0.is_empty() {
            None
        } else {
            let left = from.byte()?;
            Some((from.word()?, left))
        };
        let [first, second] = &sides;
        let calls = match (first.call, second.call) {
            (Call::Idle, Call::Idle) | (Call::Talking, Call::Talking) => ring.is_none(),
            (Call::Dialling, Call::Idle | Call::Ringing)
            | (Call::Idle | Call::Ringing, Call::Dialling) => {
                ring.is_some_and(|(at, left)| at > settled && left < RINGS)
            }
            _ => false,
        };
        let whole = sides.iter().all(|side| {
            side.inbox.valid()
                && side.data.len() <= BACKLOG
                && (side.call == Call::Talking || side.data.is_empty())
        });
        (from.0.is_empty() && settled < u64::MAX && calls && whole).then_some(Self {
            sides,
            settled,
            ring,
        })
    }
}

/// Every queue here is far shorter than 65,536 entries.
fn put_length(out: &mut Vec<u8>, length: usize) {
    let length = u16::try_from(length).unwrap_or(u16::MAX);
    out.extend(length.to_be_bytes());
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put_length(out, bytes.len());
    out.extend_from_slice(bytes);
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk()?;
        self.0 = rest;
        Some(*head)
    }

    fn byte(&mut self) -> Option<u8> {
        self.array().map(|[byte]| byte)
    }

    fn length(&mut self) -> Option<u16> {
        self.array().map(u16::from_be_bytes)
    }

    fn word(&mut self) -> Option<u64> {
        self.array().map(u64::from_be_bytes)
    }

    fn bytes(&mut self) -> Option<Vec<u8>> {
        let length = usize::from(self.length()?);
        let (head, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(head.to_vec())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{collections::BTreeMap, vec};

    use super::*;
    use crate::{Adapter, Fitting, Line, Phone, session::tests::Console};

    const ONLINE: Fitting = Fitting {
        adapter: Adapter::Blue,
        phone: Phone::Service,
    };
    const NUMBER: &[u8] = b"\x00123";

    /// Two consoles with the line between them. One console acts at a time,
    /// and the other one's clock catches up before its next act.
    struct Rig {
        consoles: [Console; 2],
        handsets: [Handset; 2],
        exchange: Exchange,
        wire: BTreeMap<u64, Vec<(u8, u64)>>,
        now: u64,
    }

    impl Rig {
        fn new() -> Self {
            Self {
                consoles: [Console::open(ONLINE), Console::open(ONLINE)],
                handsets: <[Handset; 2]>::default(),
                exchange: Exchange::default(),
                wire: BTreeMap::new(),
                now: 0,
            }
        }

        /// Send a command, and carry words until the line is quiet.
        fn send(&mut self, end: usize, command: u8, data: &[u8]) {
            let console = &mut self.consoles[end];
            console.at = console.at.max(self.now);
            let before = console.device.mark();
            assert_eq!(console.send(command, data), command ^ 0x80);
            self.now = console.at;
            if let Some(signal) = console.device.signal(before) {
                self.handsets[end].signal(signal, self.now);
            }
            self.settle(self.now + 4 * LINE_LATENCY_TICKS);
        }

        fn receive(&mut self, end: usize) -> (u8, Vec<u8>) {
            let console = &mut self.consoles[end];
            console.at = console.at.max(self.now);
            let reply = console.receive();
            self.now = console.at;
            reply
        }

        fn call(&mut self, end: usize, command: u8, data: &[u8]) -> (u8, Vec<u8>) {
            self.send(end, command, data);
            self.receive(end)
        }

        fn status(&mut self, end: usize) -> u8 {
            self.call(end, 0x17, &[]).1[0]
        }

        fn settle(&mut self, until: u64) {
            loop {
                self.reload();
                let sends = self.handsets.iter().filter_map(|h| h.outbox.front());
                let next = sends
                    .map(|&(at, _)| at)
                    .chain(self.wire.keys().next().copied())
                    .chain(self.exchange.deadline())
                    .min()
                    .filter(|&next| next <= until);
                let Some(next) = next else { break };
                for (end, word) in self.wire.remove(&next).unwrap_or_default() {
                    let end = usize::from(end);
                    let device = &mut self.consoles[end].device;
                    let handset = &mut self.handsets[end];
                    if let Some(event) = handset.receive(device, word)
                        && device.deliver(ONLINE, &event, next).is_err()
                    {
                        handset.refused(&event, next);
                    }
                    assert!(device.valid(ONLINE, next));
                }
                let mut driven = Vec::new();
                for (end, handset) in (0..).zip(&mut self.handsets) {
                    let mut words = Vec::new();
                    handset.take(next + 1, &mut words);
                    driven.extend(words.into_iter().map(|(at, word)| {
                        assert_eq!(at, next);
                        (end, word)
                    }));
                }
                if !driven.is_empty() || self.exchange.deadline() == Some(next) {
                    let mut out = Vec::new();
                    self.exchange.settle(next, &driven, &mut out);
                    if !out.is_empty() {
                        self.wire.insert(next + LINE_LATENCY_TICKS, out);
                    }
                }
                self.now = self.now.max(next);
            }
        }

        /// Saving and loading at any moment must change nothing.
        fn reload(&mut self) {
            for handset in &mut self.handsets {
                let loaded = Handset::load(&handset.save()).unwrap();
                assert_eq!(loaded, *handset);
                *handset = loaded;
            }
            let loaded = Exchange::load(&self.exchange.save()).unwrap();
            assert_eq!(loaded, self.exchange);
            self.exchange = loaded;
        }

        /// A call from `end`, answered by the other side.
        fn connected(end: usize) -> Self {
            let mut rig = Self::new();
            rig.send(end, DIAL, NUMBER);
            assert_eq!(rig.status(1 - end), 1);
            assert_eq!(rig.call(1 - end, PICK_UP, &[]), (0x94, vec![]));
            assert_eq!(rig.receive(end), (0x92, vec![]));
            rig
        }
    }

    #[test]
    fn a_call_carries_data_both_ways_until_one_side_hangs_up() {
        for end in [0, 1] {
            let other = 1 - end;
            let mut rig = Rig::connected(end);
            assert_eq!([rig.status(end), rig.status(other)], [4, 5]);
            // The first transfer finds nothing. Its data waits for the other.
            assert_eq!(rig.call(end, TRANSFER, b"\xffhello"), (0x95, vec![0xff]));
            assert_eq!(
                rig.call(other, TRANSFER, b"\xffyes"),
                (0x95, b"\xffhello".to_vec())
            );
            assert_eq!(
                rig.call(end, TRANSFER, b"\xff"),
                (0x95, b"\xffyes".to_vec())
            );
            assert_eq!(rig.call(other, 0x13, &[]), (0x93, vec![]));
            assert_eq!([rig.status(end), rig.status(other)], [0, 0]);
            assert_eq!(rig.call(end, TRANSFER, b"\xff"), (0xee, vec![TRANSFER, 1]));
            // The line is free again, in the other direction.
            rig.send(other, DIAL, NUMBER);
            assert_eq!(rig.status(end), 1);
        }
    }

    #[test]
    fn full_packets_arrive_whole_and_in_order() {
        let mut rig = Rig::connected(0);
        let mut packet = vec![0xff];
        packet.extend(0..=253);
        for _ in 0..2 {
            assert_eq!(rig.call(0, TRANSFER, &packet), (0x95, vec![0xff]));
        }
        assert_eq!(rig.call(0, TRANSFER, b"\xffend"), (0x95, vec![0xff]));
        for expected in [&packet[..], &packet, b"\xffend", b"\xff"] {
            assert_eq!(rig.call(1, TRANSFER, b"\xff"), (0x95, expected.to_vec()));
        }
    }

    #[test]
    fn a_phone_that_cannot_ring_yet_rings_later() {
        let mut rig = Rig::new();
        rig.consoles[1] = Console::new(ONLINE);
        rig.send(0, DIAL, NUMBER);
        assert_eq!(rig.consoles[1].device.line(), Line::Idle);
        assert_eq!(rig.exchange.sides[1].call, Call::Idle);
        rig.call(1, 0x10, b"NINTENDO");
        rig.settle(rig.now + 2 * RING_TICKS);
        assert_eq!(rig.status(1), 1);
        // The caller gives up, and the ringing stops.
        rig.handsets[0].signal(Signal::HungUp, rig.now);
        rig.settle(rig.now + 4 * LINE_LATENCY_TICKS);
        assert_eq!(rig.status(1), 0);
        assert_eq!(rig.exchange.ring, None);
    }

    #[test]
    fn two_phones_that_dial_each_other_do_not_meet() {
        let mut rig = Rig::new();
        rig.consoles[1] = Console::new(ONLINE);
        rig.send(0, DIAL, NUMBER);
        rig.call(1, 0x10, b"NINTENDO");
        assert_eq!(rig.call(1, DIAL, NUMBER), (0xee, vec![DIAL, 0]));
        // There is no internet on this line, and none before a call.
        assert_eq!(rig.call(1, 0x21, &[0; 10]), (0xee, vec![0x21, 1]));
    }

    #[test]
    fn a_login_in_a_call_fails() {
        let mut rig = Rig::connected(0);
        assert_eq!(rig.call(0, 0x21, &[0; 10]), (0xee, vec![0x21, 2]));
        assert_eq!(rig.status(0), 4);
    }

    #[test]
    fn an_unanswered_dial_fails_after_a_minute() {
        let mut exchange = Exchange::default();
        let dial: Vec<_> = words(DIAL, 7, &[]).map(|word| (0, word)).collect();
        let mut out = Vec::new();
        exchange.settle(5, &dial, &mut out);
        let ring = words(RING, 0, &[]).next().unwrap();
        assert_eq!(out, [(1, ring)]);
        out.clear();
        while let Some(at) = exchange.deadline() {
            exchange.settle(at, &[], &mut out);
        }
        assert_eq!(exchange.settled, 5 + 60 * RING_TICKS);
        let failed = words(FAILED, 7, &[]).next().unwrap();
        let lost = words(LOST, 0, &[]).next().unwrap();
        assert_eq!(out, [(0, failed), (1, lost)]);
        let sides = exchange.sides.each_ref().map(|side| side.call);
        assert_eq!(sides, [Call::Idle; 2]);
    }

    #[test]
    fn damaged_records_are_refused() {
        let mut exchange = Exchange::default();
        let dial = words(DIAL, 1, &[]).next().unwrap();
        exchange.settle(9, &[(1, dial)], &mut Vec::new());
        let whole = exchange.save();
        assert_eq!(Exchange::load(&whole), Some(exchange));
        for end in 0..whole.len() {
            assert_eq!(Exchange::load(&whole[..end]), None);
        }
        assert_eq!(Exchange::load(&[&whole[..], &[0]].concat()), None);
        assert_eq!(Handset::load(&[0, 0]), None);
        assert_eq!(Handset::load(&[0, 0, 0, 0]), Some(Handset::default()));
    }
}
