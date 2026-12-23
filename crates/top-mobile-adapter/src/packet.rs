// SPDX-License-Identifier: MPL-2.0
//! Packet engine: search, checksum, acknowledges, resend and the sleep timer.
//!
//! The numbered notes in the crate header specify it. The owner calls
//! [`Packets::advance`] at each deadline, samples [`Packets::reply`] for the
//! next bit of the console, and gives every clock edge to [`Packets::shift`].

use top_state::Pod;

use crate::{Adapter, TICKS_PER_SECOND};

/// Silence that sends the adapter to sleep (note 2).
pub const SLEEP_TICKS: u64 = 3 * TICKS_PER_SECOND;
/// Largest data field of a packet.
pub const MAX_DATA: usize = 255;

const MAGIC: [u8; 2] = [0x99, 0x66];
const ADAPTER_IDLE: u8 = 0xd2;
const CONSOLE_IDLE: u8 = 0x4b;
const UNKNOWN_COMMAND: u8 = 0xf0;
const WRONG_CHECKSUM: u8 = 0xf1;
const INTERNAL_ERROR: u8 = 0xf2;
const EMPTY: u8 = 0x0f;
const REPLY: u8 = 0x80;
/// Magic, four header bytes and two checksum bytes.
const FRAMING: u16 = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
enum Step {
    Search = 0,
    Header = 1,
    Data = 2,
    Checksum = 3,
    RequestDevice = 4,
    RequestCommand = 5,
    Start = 6,
    Wait = 7,
    Reply = 8,
    ReplyDevice = 9,
    ReplyCommand = 10,
}

/// State of the serial side of one adapter.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Packets {
    #[id(1)]
    step: Step,
    /// Bytes already seen in this step.
    #[id(2)]
    position: u16,
    #[id(3)]
    command: u8,
    #[id(4)]
    length: u16,
    #[id(5)]
    sum: u16,
    #[id(6)]
    received_sum: u16,
    /// The packet in progress: the request, and later its reply.
    #[id(7)]
    data: [u8; MAX_DATA],
    #[id(8)]
    reply_at: Option<u64>,
    #[id(9)]
    rx: u8,
    #[id(10)]
    bits: u8,
    /// `None` while the adapter sleeps.
    #[id(11)]
    sleep_at: Option<u64>,
}

const fn known(command: u8) -> bool {
    matches!(command, 0x0f..=0x1a | 0x21..=0x26 | 0x28 | 0x3f)
}

impl Packets {
    /// Asleep, as after power-on.
    pub const COLD: Self = Self {
        step: Step::Search,
        position: 0,
        command: 0,
        length: 0,
        sum: 0,
        received_sum: 0,
        data: [0; MAX_DATA],
        reply_at: None,
        rx: 0,
        bits: 0,
        sleep_at: None,
    };

    #[must_use]
    pub fn deadline(&self) -> u64 {
        self.sleep_at.unwrap_or(u64::MAX)
    }

    #[must_use]
    pub const fn asleep(&self) -> bool {
        self.sleep_at.is_none()
    }

    /// Run the sleep timer up to `at`. Returns true when the adapter falls
    /// asleep, which also ends its session.
    #[must_use]
    pub fn advance(&mut self, at: u64) -> bool {
        let slept = self.sleep_at.is_some_and(|limit| limit <= at);
        if slept {
            *self = Self::COLD;
        }
        slept
    }

    /// Level that the console samples at its next clock edge.
    #[must_use]
    pub fn reply(&self, adapter: Adapter) -> bool {
        self.outgoing(adapter) & (0x80 >> self.bits) != 0
    }

    fn outgoing(&self, adapter: Adapter) -> u8 {
        match self.step {
            Step::RequestDevice | Step::ReplyDevice => adapter.wire_byte(),
            Step::RequestCommand => self.transport_error().unwrap_or(self.command ^ REPLY),
            Step::Reply => self.reply_byte(),
            Step::ReplyCommand => 0,
            _ => ADAPTER_IDLE,
        }
    }

    const fn transport_error(&self) -> Option<u8> {
        if self.sum != self.received_sum {
            Some(WRONG_CHECKSUM)
        } else if !known(self.command) {
            Some(UNKNOWN_COMMAND)
        } else {
            None
        }
    }

    fn reply_byte(&self) -> u8 {
        let [length_high, length_low] = self.length.to_be_bytes();
        let head = [MAGIC[0], MAGIC[1], self.command, 0, length_high, length_low];
        let at = usize::from(self.position);
        let length = usize::from(self.length);
        if let Some(&byte) = head.as_slice().get(at) {
            byte
        } else if at < head.len() + length {
            self.data[at - head.len()]
        } else {
            self.sum.to_be_bytes()[(at - head.len() - length) & 1]
        }
    }

    /// Take one clock edge with the console's `bit`, after `advance(at)`.
    ///
    /// `listens` tells whether the current state of the adapter answers a
    /// command at all (note 6). Returns true when a request is complete. The
    /// owner then reads [`Self::request`] and calls [`Self::answer`], now or
    /// later, or [`Self::dismiss`].
    #[must_use]
    pub fn shift(
        &mut self,
        adapter: Adapter,
        bit: bool,
        at: u64,
        listens: impl FnOnce(u8) -> bool,
    ) -> bool {
        self.sleep_at = Some(at.saturating_add(SLEEP_TICKS));
        self.rx = (self.rx << 1) | u8::from(bit);
        self.bits += 1;
        if self.bits < 8 {
            return false;
        }
        self.bits = 0;
        let byte = core::mem::take(&mut self.rx);
        self.take_byte(adapter, byte, at, listens)
    }

    fn take_byte(
        &mut self,
        adapter: Adapter,
        byte: u8,
        at: u64,
        listens: impl FnOnce(u8) -> bool,
    ) -> bool {
        match self.step {
            Step::Search => self.search(byte),
            Step::Header => {
                self.sum = self.sum.wrapping_add(u16::from(byte));
                self.position += 1;
                match self.position {
                    1 => self.command = byte,
                    3 => self.length = u16::from(byte) << 8,
                    4 => {
                        self.length |= u16::from(byte);
                        let heard = usize::from(self.length) <= MAX_DATA && listens(self.command);
                        if !heard {
                            self.length = 0;
                            self.enter(Step::Search);
                        } else if self.length == 0 {
                            self.enter(Step::Checksum);
                        } else {
                            self.enter(Step::Data);
                        }
                    }
                    _ => {}
                }
            }
            Step::Data => {
                self.sum = self.sum.wrapping_add(u16::from(byte));
                self.data[usize::from(self.position)] = byte;
                self.position += 1;
                if self.position == self.length {
                    self.enter(Step::Checksum);
                }
            }
            Step::Checksum => {
                self.received_sum = (self.received_sum << 8) | u16::from(byte);
                self.position += 1;
                if self.position == 2 {
                    self.enter(Step::RequestDevice);
                }
            }
            Step::RequestDevice => {
                let accepted = adapter == Adapter::Blue || matches!(byte, 0x80 | 0x81);
                self.enter(if accepted {
                    Step::RequestCommand
                } else {
                    Step::Search
                });
            }
            Step::RequestCommand => {
                let runs = self.transport_error().is_none() && self.command != EMPTY;
                self.enter(if runs { Step::Start } else { Step::Search });
            }
            Step::Start if byte == CONSOLE_IDLE => {
                self.enter(Step::Wait);
                return true;
            }
            Step::Start => {
                self.enter(Step::Search);
                self.search(byte);
            }
            Step::Wait => {
                if self.reply_at.is_some_and(|ready| ready <= at) {
                    self.enter(Step::Reply);
                }
            }
            Step::Reply => {
                self.position += 1;
                if self.position == self.length + FRAMING {
                    self.enter(Step::ReplyDevice);
                }
            }
            Step::ReplyDevice => self.enter(Step::ReplyCommand),
            Step::ReplyCommand => {
                if matches!(byte, UNKNOWN_COMMAND | WRONG_CHECKSUM | INTERNAL_ERROR) {
                    // One idle byte, then the same reply from its magic.
                    self.enter(Step::Wait);
                    self.reply_at = Some(at);
                } else {
                    self.enter(Step::Search);
                }
            }
        }
        false
    }

    const fn enter(&mut self, step: Step) {
        self.step = step;
        self.position = 0;
        self.reply_at = None;
    }

    fn search(&mut self, byte: u8) {
        if self.position == 1 && byte == MAGIC[1] {
            self.enter(Step::Header);
            self.sum = 0;
            self.received_sum = 0;
        } else {
            self.position = u16::from(byte == MAGIC[0]);
        }
    }

    /// The command and data of the request that waits for an answer.
    #[must_use]
    pub fn request(&self) -> Option<(u8, &[u8])> {
        (self.step == Step::Wait && self.reply_at.is_none())
            .then(|| (self.command, &self.data[..usize::from(self.length)]))
    }

    /// Answer the pending request. The reply starts with the first byte after
    /// `ready_at`, and never before the console has read one more `$D2`.
    /// Bit 7 of `command` is set here. `data` past [`MAX_DATA`] is not sent.
    pub fn answer(&mut self, command: u8, data: &[u8], ready_at: u64) {
        if self.request().is_none() {
            return;
        }
        let data = &data[..data.len().min(MAX_DATA)];
        self.command = command | REPLY;
        self.length = u16::try_from(data.len()).unwrap_or_default();
        self.data[..data.len()].copy_from_slice(data);
        self.sum = data
            .iter()
            .fold(u16::from(self.command) + self.length, |sum, &byte| {
                sum.wrapping_add(u16::from(byte))
            });
        self.reply_at = Some(ready_at);
    }

    /// Drop the pending request without a reply.
    pub fn dismiss(&mut self) {
        if self.request().is_some() {
            self.enter(Step::Search);
        }
    }

    /// Whether a loaded state can occur at `at`.
    #[must_use]
    pub fn valid(&self, at: u64) -> bool {
        let positions = match self.step {
            Step::Search | Step::Checksum => 2,
            Step::Header => 4,
            Step::Data => self.length,
            Step::Reply => self.length.saturating_add(FRAMING),
            _ => 1,
        };
        self.bits < 8
            && u16::from(self.rx) < 1 << self.bits
            && self.position < positions
            && (self.step == Step::Header || usize::from(self.length) <= MAX_DATA)
            && (self.step == Step::Wait || self.reply_at.is_none())
            && match self.sleep_at {
                Some(limit) => limit >= at && limit - at <= SLEEP_TICKS,
                None => self.step == Step::Search && self.position == 0 && self.bits == 0,
            }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use top_state::Put;

    use super::*;

    const BIT: u64 = 64;

    /// A console with an adapter that answers `$10` with its data and every
    /// other command with nothing.
    #[derive(Clone)]
    struct Bench {
        packets: Packets,
        adapter: Adapter,
        at: u64,
        latency: u64,
        requests: usize,
        /// Reload the state after every bit.
        reload: bool,
    }

    struct Bytes(Vec<u8>);

    impl Put for Bytes {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }

    fn reloaded(packets: &Packets) -> Packets {
        let mut bytes = Bytes(Vec::new());
        packets.put(&mut bytes);
        let mut copy = Packets::COLD;
        copy.get(&mut bytes.0.as_slice()).unwrap();
        copy
    }

    impl Bench {
        fn new(adapter: Adapter) -> Self {
            Self {
                packets: Packets::COLD,
                adapter,
                at: 0,
                latency: 0,
                requests: 0,
                reload: false,
            }
        }

        fn bit(&mut self, bit: bool) -> bool {
            let out = self.packets.reply(self.adapter);
            self.at += BIT;
            let _ = self.packets.advance(self.at);
            if self
                .packets
                .shift(self.adapter, bit, self.at, |command| command != 0x17)
            {
                self.requests += 1;
                let (command, data) = self.packets.request().unwrap();
                let data = if command == 0x10 {
                    data.to_vec()
                } else {
                    vec![]
                };
                self.packets.answer(command, &data, self.at + self.latency);
            }
            assert!(self.packets.valid(self.at));
            if self.reload {
                self.packets = reloaded(&self.packets);
            }
            out
        }

        fn byte(&mut self, byte: u8) -> u8 {
            (0..8).rev().fold(0, |reply, i| {
                (reply << 1) | u8::from(self.bit(byte >> i & 1 != 0))
            })
        }

        fn send(&mut self, bytes: &[u8]) -> Vec<u8> {
            bytes.iter().map(|&byte| self.byte(byte)).collect()
        }

        fn idle(&mut self, count: usize) -> Vec<u8> {
            self.send(&vec![0x4b; count])
        }

        /// Send a packet up to its checksum, then both acknowledges.
        fn request(&mut self, command: u8, data: &[u8]) -> [u8; 2] {
            let packet = packet(command, data);
            assert_eq!(self.send(&packet), vec![0xd2; packet.len()]);
            [self.byte(0x80), self.byte(0)]
        }
    }

    fn packet(command: u8, data: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0x99, 0x66, command, 0, 0, u8::try_from(data.len()).unwrap()];
        bytes.extend_from_slice(data);
        let sum = bytes[2..].iter().map(|&b| u16::from(b)).sum::<u16>();
        bytes.extend_from_slice(&sum.to_be_bytes());
        bytes
    }

    const NAME: &[u8] = b"NINTENDO";
    /// The reply to `$10` of the specification, written out.
    const BEGIN_REPLY: [u8; 16] = [
        0x99, 0x66, 0x90, 0, 0, 8, b'N', b'I', b'N', b'T', b'E', b'N', b'D', b'O', 0x02, 0xf7,
    ];

    fn begin(bench: &mut Bench) {
        assert_eq!(bench.request(0x10, NAME), [0x88, 0x90]);
        assert_eq!(bench.idle(2), [0xd2, 0xd2]);
        assert_eq!(bench.idle(16), BEGIN_REPLY);
        assert_eq!([bench.byte(0x80), bench.byte(0x10)], [0x88, 0]);
        assert_eq!(bench.byte(0x4b), 0xd2);
    }

    #[test]
    fn a_whole_exchange_matches_the_vector_and_reloads_at_every_bit() {
        assert_eq!(packet(0x10, NAME)[14..], [0x02, 0x77]);
        let mut whole = Bench::new(Adapter::Blue);
        begin(&mut whole);
        let mut split = Bench::new(Adapter::Blue);
        split.reload = true;
        begin(&mut split);
        assert_eq!(whole.requests, 1);
    }

    #[test]
    fn a_reply_waits_for_its_time() {
        let mut bench = Bench::new(Adapter::Blue);
        bench.latency = 3 * 8 * BIT;
        bench.request(0x10, NAME);
        assert_eq!(bench.idle(5), [0xd2, 0xd2, 0xd2, 0xd2, 0x99]);
    }

    #[test]
    fn transport_errors_have_no_reply() {
        let mut bench = Bench::new(Adapter::Blue);
        let mut wrong = packet(0x30, &[]);
        wrong[7] += 1;
        bench.send(&wrong);
        assert_eq!([bench.byte(0x80), bench.byte(0)], [0x88, 0xf1]);
        assert_eq!(bench.idle(20), [0xd2; 20]);
        assert_eq!(bench.request(0x30, &[]), [0x88, 0xf0]);
        assert_eq!(bench.idle(20), [0xd2; 20]);
        assert_eq!(bench.request(0x0f, &[]), [0x88, 0x8f]);
        assert_eq!(bench.idle(20), [0xd2; 20]);
        assert_eq!(bench.requests, 0);
        begin(&mut bench);
    }

    #[test]
    fn a_byte_other_than_idle_after_the_acknowledge_drops_the_command() {
        let mut bench = Bench::new(Adapter::Blue);
        bench.request(0x10, NAME);
        // The first byte of the next packet takes the place of the start byte.
        begin(&mut bench);
        assert_eq!(bench.requests, 1);
        bench.request(0x10, NAME);
        bench.byte(0);
        assert_eq!(bench.idle(20), [0xd2; 20]);
        assert_eq!(bench.requests, 1);
    }

    #[test]
    fn each_transport_error_of_the_console_repeats_the_reply() {
        let mut bench = Bench::new(Adapter::Blue);
        bench.request(0x10, NAME);
        bench.idle(18);
        for error in [0xf0, 0xf1, 0xf2] {
            assert_eq!([bench.byte(0x80), bench.byte(error)], [0x88, 0]);
            assert_eq!(bench.byte(0x4b), 0xd2);
            assert_eq!(bench.idle(16), BEGIN_REPLY);
        }
        // The vendor library sets bit 7 in this acknowledge.
        assert_eq!([bench.byte(0x80), bench.byte(0x90)], [0x88, 0]);
        assert_eq!(bench.idle(20), [0xd2; 20]);
        assert_eq!(bench.requests, 1);
    }

    #[test]
    fn dropped_headers_return_to_the_search() {
        let mut bench = Bench::new(Adapter::Blue);
        // Length 256, and a command that the owner does not listen to.
        for header in [[0x99, 0x66, 0x10, 0, 1, 0], [0x99, 0x66, 0x17, 0, 0, 0]] {
            assert_eq!(bench.send(&header), [0xd2; 6]);
            begin(&mut bench);
        }
        // A repeated first magic byte still starts a packet.
        bench.byte(0x99);
        begin(&mut bench);
    }

    #[test]
    fn a_packet_carries_up_to_255_bytes_each_way() {
        let mut bench = Bench::new(Adapter::Blue);
        let data = [0xff; MAX_DATA];
        assert_eq!(bench.request(0x10, &data), [0x88, 0x90]);
        bench.idle(2);
        assert_eq!(bench.idle(263), packet(0x90, &data));
        assert_eq!(bench.byte(0x80), 0x88);
    }

    #[test]
    fn only_the_blue_adapter_accepts_any_device_byte() {
        for adapter in Adapter::ALL {
            let mut bench = Bench::new(adapter);
            bench.send(&packet(0x10, NAME));
            assert_eq!(bench.byte(0x42), adapter.wire_byte());
            let blue = adapter == Adapter::Blue;
            assert_eq!(bench.byte(0), if blue { 0x90 } else { 0xd2 });
            for device in [0x80, 0x81] {
                let mut bench = Bench::new(adapter);
                bench.send(&packet(0x10, NAME));
                assert_eq!(bench.byte(device), adapter.wire_byte());
                assert_eq!(bench.byte(0), 0x90);
            }
        }
    }

    #[test]
    fn silence_for_three_seconds_cancels_a_packet() {
        let mut bench = Bench::new(Adapter::Blue);
        bench.send(&packet(0x10, NAME)[..9]);
        bench.bit(true);
        let last = bench.at;
        assert_eq!(bench.packets.deadline(), last + SLEEP_TICKS);
        assert!(!bench.packets.advance(last + SLEEP_TICKS - 1));
        assert!(bench.packets.valid(last + SLEEP_TICKS - 1));
        assert!(bench.packets.advance(last + SLEEP_TICKS));
        assert!(bench.packets.asleep());
        assert_eq!(bench.packets.deadline(), u64::MAX);
        bench.at = last + SLEEP_TICKS;
        // The partial byte is gone, so the next one is aligned.
        begin(&mut bench);
    }

    #[test]
    fn a_dismissed_request_is_not_answered() {
        let mut bench = Bench::new(Adapter::Blue);
        bench.request(0x10, NAME);
        for i in (0..8).rev() {
            bench.at += BIT;
            let complete = bench
                .packets
                .shift(Adapter::Blue, 0x4b >> i & 1 != 0, bench.at, |_| true);
            assert_eq!(complete, i == 0);
        }
        bench.packets.dismiss();
        assert!(bench.packets.request().is_none());
        assert_eq!(bench.idle(20), [0xd2; 20]);
    }

    #[test]
    fn impossible_states_are_refused() {
        let mut bench = Bench::new(Adapter::Blue);
        bench.send(&[0x99, 0x66]);
        let good = bench.packets;
        assert!(good.valid(bench.at));
        for bad in [
            Packets { bits: 8, ..good },
            Packets {
                position: 4,
                ..good
            },
            Packets {
                sleep_at: None,
                ..good
            },
            Packets {
                step: Step::Data,
                length: 256,
                ..good
            },
            Packets {
                reply_at: Some(0),
                ..good
            },
        ] {
            assert!(!bad.valid(bench.at));
        }
        assert!(!good.valid(bench.at + SLEEP_TICKS + 1));
    }
}
