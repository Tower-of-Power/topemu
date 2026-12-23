// SPDX-License-Identifier: MPL-2.0
//! Session, telephone, internet commands and the configuration memory.
//!
//! The numbered notes in the crate header specify them.

use alloc::boxed::Box;

use top_state::Pod;

use crate::{Adapter, Packets, TICKS_PER_SECOND};

/// Time from the start byte to the reply of a command that the adapter
/// answers by itself, about 1 ms. No measurement exists (U-3782).
pub const LOCAL_REPLY_TICKS: u64 = 16_384;
/// Longest wait of an empty TCP transfer (note 15).
pub const EMPTY_TRANSFER_TICKS: u64 = TICKS_PER_SECOND;
pub const MEMORY_BYTES: usize = 256;

const BEGIN_TEXT: &[u8] = b"NINTENDO";
const MEMORY_ACCESS: usize = 128;
const ACCOUNT_BYTES: usize = 32;
/// The command of a failure reply, before bit 7 is set.
const FAILURE: u8 = 0x6e;
/// The command of the reply that reports a closed TCP connection.
const REMOTE_CLOSED: u8 = 0x1f;

/// What the phone connector holds.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Phone {
    /// No phone is connected to the adapter.
    #[default]
    None = 0,
    /// A phone without service: every dial fails.
    NoService = 1,
    /// A phone whose network is an outside service. The adapter shows its
    /// requests in [`MobileAdapter::service_request`] and takes the answers
    /// in [`MobileAdapter::deliver`].
    Service = 2,
}

/// The parts that do not change while the machine runs.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Fitting {
    pub adapter: Adapter,
    pub phone: Phone,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
enum Session {
    Closed = 0,
    Open = 1,
    /// After the firmware version command (note 17).
    Test = 2,
}

/// The telephone line of the adapter.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Line {
    Idle = 0,
    /// A call comes in and nobody has answered it.
    Ringing = 1,
    /// A call that this side dialled.
    Dialled = 2,
    /// A call that this side answered.
    Answered = 3,
}

impl Line {
    const fn in_call(self) -> bool {
        matches!(self, Self::Dialled | Self::Answered)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
#[repr(u8)]
pub enum Connection {
    Free = 0,
    Tcp = 1,
    Udp = 2,
}

/// A command that waits for the outside service.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServiceRequest<'a> {
    /// Names this request. The answer carries it back.
    pub ticket: u32,
    pub command: u8,
    pub data: &'a [u8],
}

/// Something the adapter did that its phone must know.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Signal<'a> {
    /// A command now waits for the service.
    Request(ServiceRequest<'a>),
    /// The adapter closed the line or gave up a request.
    HungUp,
}

/// What [`MobileAdapter::signal`] compares with.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mark {
    ticket: u32,
    busy: bool,
}

/// What the outside service tells the adapter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ServiceEvent {
    /// Another phone calls this one.
    Ringing,
    /// The line dropped, with everything on it.
    LineLost,
    Answer {
        ticket: u32,
        answer: ServiceAnswer,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ServiceAnswer {
    /// The call or connection is open.
    Connected,
    /// The number called is busy.
    Busy,
    Failed,
    LoggedIn {
        address: [u8; 4],
        dns: [[u8; 4]; 2],
    },
    /// The address of a host name.
    Address([u8; 4]),
    /// Data that arrived, at most 254 bytes.
    Data(Box<[u8]>),
    /// The server closed the TCP connection and all its data was read.
    Closed,
}

/// The adapter does not wait for this event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Refused;

enum Outcome {
    Reply(u8),
    Fail(u8),
    /// The data to send back is already in `out`.
    Data(usize),
    Service,
    Silent,
}

/// State of one adapter. The memory survives without power.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct MobileAdapter {
    #[id(1)]
    packets: Packets,
    #[id(2)]
    session: Session,
    #[id(3)]
    line: Line,
    #[id(4)]
    logged_in: bool,
    #[id(5)]
    connections: [Connection; 2],
    #[id(6)]
    ticket: u32,
    /// End of the wait of an empty TCP transfer.
    #[id(7)]
    wait_until: Option<u64>,
    #[id(8)]
    memory: [u8; MEMORY_BYTES],
}

impl MobileAdapter {
    /// Asleep, with an empty memory (U-3787).
    pub const COLD: Self = Self::with_memory([0; MEMORY_BYTES]);

    #[must_use]
    pub const fn with_memory(memory: [u8; MEMORY_BYTES]) -> Self {
        Self {
            packets: Packets::COLD,
            session: Session::Closed,
            line: Line::Idle,
            logged_in: false,
            connections: [Connection::Free; 2],
            ticket: 0,
            wait_until: None,
            memory,
        }
    }

    #[must_use]
    pub const fn memory(&self) -> &[u8; MEMORY_BYTES] {
        &self.memory
    }

    #[must_use]
    pub const fn line(&self) -> Line {
        self.line
    }

    #[must_use]
    pub const fn connections(&self) -> [Connection; 2] {
        self.connections
    }

    /// The next tick at which [`Self::advance`] has work.
    #[must_use]
    pub fn deadline(&self) -> u64 {
        self.packets
            .deadline()
            .min(self.wait_until.unwrap_or(u64::MAX))
    }

    pub fn advance(&mut self, at: u64) {
        if self.packets.advance(at) {
            self.end_session();
        } else if self.wait_until.is_some_and(|limit| limit <= at) {
            self.reply_with_data(&[], at);
        }
    }

    /// Level that the console samples at its next clock edge.
    #[must_use]
    pub fn reply(&self, fitting: Fitting) -> bool {
        self.packets.reply(fitting.adapter)
    }

    /// Take one clock edge with the console's `bit`.
    pub fn shift(&mut self, fitting: Fitting, bit: bool, at: u64) {
        self.advance(at);
        let session = self.session;
        let complete = self
            .packets
            .shift(fitting.adapter, bit, at, |command| match session {
                Session::Closed => command == 0x10,
                Session::Open => true,
                Session::Test => {
                    command == 0x16 || (command == 0x11 && fitting.adapter == Adapter::Blue)
                }
            });
        if complete {
            self.run(fitting, at);
        }
    }

    fn run(&mut self, fitting: Fitting, at: u64) {
        let Some((command, request)) = self.packets.request() else {
            return;
        };
        let mut data = [0; crate::MAX_DATA];
        let length = request.len();
        data[..length].copy_from_slice(request);
        let mut out = [0; crate::MAX_DATA];
        let ready = at.saturating_add(LOCAL_REPLY_TICKS);
        match self.execute(fitting, command, &data[..length], &mut out) {
            Outcome::Reply(command) => self.packets.answer(command, &[], ready),
            Outcome::Data(length) => self.packets.answer(command, &out[..length], ready),
            Outcome::Fail(error) => self.packets.answer(FAILURE, &[command, error], ready),
            Outcome::Silent => self.packets.dismiss(),
            Outcome::Service => {
                self.ticket = self.ticket.wrapping_add(1);
                let empty_tcp = command == 0x15
                    && length == 1
                    && self.connection(data[0]) == Some(Connection::Tcp);
                self.wait_until = empty_tcp.then(|| at.saturating_add(EMPTY_TRANSFER_TICKS));
            }
        }
    }

    fn execute(
        &mut self,
        fitting: Fitting,
        command: u8,
        data: &[u8],
        out: &mut [u8; crate::MAX_DATA],
    ) -> Outcome {
        match command {
            0x10 => self.begin(fitting.adapter, data, out),
            0x11 => {
                self.end_session();
                Outcome::Reply(command)
            }
            0x12 => self.dial(fitting, data),
            0x13 | 0x15 if !self.line.in_call() => Outcome::Fail(1),
            0x13 => {
                self.hang_up();
                Outcome::Reply(command)
            }
            0x14 => match self.line {
                Line::Idle => Outcome::Fail(0),
                Line::Ringing => Outcome::Service,
                Line::Dialled | Line::Answered => Outcome::Fail(1),
            },
            0x15 => match data.first() {
                None => Outcome::Fail(0),
                Some(&number) if self.logged_in && self.connection(number).is_none() => {
                    Outcome::Fail(0)
                }
                Some(_) => Outcome::Service,
            },
            0x16 => {
                self.end_session();
                self.session = Session::Open;
                Outcome::Reply(command)
            }
            0x17 => {
                out[..3].copy_from_slice(&self.status(fitting));
                Outcome::Data(3)
            }
            // The mode itself needs a console with 32-bit transfers (note 18).
            0x18 if matches!(data, [0 | 1, ..]) => Outcome::Reply(command),
            0x18 => Outcome::Fail(2),
            0x19 => self.read_memory(data, out),
            0x1a => self.write_memory(data, out),
            0x3f if self.line != Line::Idle => Outcome::Fail(1),
            0x3f => {
                self.session = Session::Test;
                Outcome::Silent
            }
            _ => self.internet(command, data, out),
        }
    }

    fn begin(&mut self, adapter: Adapter, data: &[u8], out: &mut [u8]) -> Outcome {
        if self.session != Session::Closed {
            return Outcome::Fail(1);
        }
        let accepted =
            data == BEGIN_TEXT || (adapter == Adapter::Red && data.starts_with(BEGIN_TEXT));
        if !accepted {
            return Outcome::Fail(2);
        }
        self.session = Session::Open;
        out[..BEGIN_TEXT.len()].copy_from_slice(BEGIN_TEXT);
        Outcome::Data(BEGIN_TEXT.len())
    }

    fn dial(&self, fitting: Fitting, data: &[u8]) -> Outcome {
        let accepted = match (fitting.adapter, data.first()) {
            (_, None) => false,
            (Adapter::Blue, Some(kind)) => matches!(kind, 0 | 16),
            (Adapter::Yellow, Some(_)) => true,
            (Adapter::Green, Some(kind)) => *kind == 1,
            (Adapter::Red, Some(kind)) => matches!(kind, 1 | 9),
        };
        if self.line != Line::Idle {
            Outcome::Fail(1)
        } else if !accepted {
            Outcome::Fail(2)
        } else if fitting.phone == Phone::Service {
            Outcome::Service
        } else {
            Outcome::Fail(3)
        }
    }

    const fn status(&self, fitting: Fitting) -> [u8; 3] {
        let state = match (fitting.phone, self.line) {
            (Phone::None, _) => 0xff,
            (_, Line::Idle) => 0,
            (_, Line::Ringing) => 1,
            (_, Line::Dialled) => 4,
            (_, Line::Answered) => 5,
        };
        let kind = match fitting.adapter {
            Adapter::Blue => 0x4d,
            _ => 0x48,
        };
        [state, kind, 0]
    }

    fn read_memory(&self, data: &[u8], out: &mut [u8]) -> Outcome {
        let &[offset, length, ..] = data else {
            return Outcome::Fail(2);
        };
        let (start, length) = (usize::from(offset), usize::from(length));
        match self.memory.as_slice().get(start..start + length) {
            Some(bytes) if length <= MEMORY_ACCESS => {
                out[0] = offset;
                out[1..=length].copy_from_slice(bytes);
                Outcome::Data(length + 1)
            }
            _ => Outcome::Fail(2),
        }
    }

    fn write_memory(&mut self, data: &[u8], out: &mut [u8]) -> Outcome {
        let Some((&offset, bytes)) = data.split_first() else {
            return Outcome::Fail(2);
        };
        let start = usize::from(offset);
        match self.memory.get_mut(start..start + bytes.len()) {
            Some(target) if bytes.len() <= MEMORY_ACCESS => {
                target.copy_from_slice(bytes);
                out[0] = offset;
                Outcome::Data(1)
            }
            _ => Outcome::Fail(2),
        }
    }

    fn internet(&mut self, command: u8, data: &[u8], out: &mut [u8]) -> Outcome {
        match command {
            0x21 | 0x22 if !self.line.in_call() => return Outcome::Fail(1),
            0x21 if login_dns(data).is_none() => return Outcome::Fail(2),
            0x21 => return Outcome::Service,
            0x22 if !self.logged_in => return Outcome::Fail(0),
            _ if !self.logged_in => return Outcome::Fail(1),
            _ => {}
        }
        match command {
            0x22 => {
                self.log_out();
                Outcome::Reply(command)
            }
            0x23 | 0x25 if !self.connections.contains(&Connection::Free) => Outcome::Fail(0),
            0x23 | 0x25 if data.len() != 6 => Outcome::Fail(3),
            0x23 | 0x25 => Outcome::Service,
            0x24 | 0x26 => {
                let kind = if command == 0x24 {
                    Connection::Tcp
                } else {
                    Connection::Udp
                };
                match data.first() {
                    Some(&number) if self.connection(number) == Some(kind) => {
                        self.connections[usize::from(number)] = Connection::Free;
                        out[0] = number;
                        Outcome::Data(1)
                    }
                    _ => Outcome::Fail(0),
                }
            }
            _ => {
                let name = data.split(|&byte| byte == 0).next().unwrap_or_default();
                if name.is_empty() {
                    Outcome::Fail(2)
                } else if let Some(address) = dotted_address(name) {
                    out[..4].copy_from_slice(&address);
                    Outcome::Data(4)
                } else {
                    Outcome::Service
                }
            }
        }
    }

    /// The open connection with this number.
    fn connection(&self, number: u8) -> Option<Connection> {
        self.connections
            .as_slice()
            .get(usize::from(number))
            .copied()
            .filter(|&kind| self.logged_in && kind != Connection::Free)
    }

    fn log_out(&mut self) {
        self.logged_in = false;
        self.connections = [Connection::Free; 2];
    }

    fn hang_up(&mut self) {
        self.log_out();
        self.line = Line::Idle;
        self.wait_until = None;
    }

    fn end_session(&mut self) {
        self.hang_up();
        self.session = Session::Closed;
    }

    /// The command that waits for the outside service. It is a function of
    /// the state, so an owner reads it at confirmed cuts only.
    #[must_use]
    pub fn service_request(&self) -> Option<ServiceRequest<'_>> {
        let (command, data) = self.packets.request()?;
        Some(ServiceRequest {
            ticket: self.ticket,
            command,
            data,
        })
    }

    #[must_use]
    pub fn mark(&self) -> Mark {
        Mark {
            ticket: self.ticket,
            busy: self.line != Line::Idle || self.service_request().is_some(),
        }
    }

    /// What one call of [`Self::advance`] or [`Self::shift`] did, from the
    /// mark taken before it.
    #[must_use]
    pub fn signal(&self, before: Mark) -> Option<Signal<'_>> {
        if before.ticket != self.ticket {
            return self.service_request().map(Signal::Request);
        }
        (before.busy && !self.mark().busy).then_some(Signal::HungUp)
    }

    /// Take an event of the outside service at `at`.
    ///
    /// # Errors
    /// Refuses an event that does not fit the state, and changes nothing.
    pub fn deliver(
        &mut self,
        fitting: Fitting,
        event: &ServiceEvent,
        at: u64,
    ) -> Result<(), Refused> {
        if fitting.phone != Phone::Service {
            return Err(Refused);
        }
        match event {
            ServiceEvent::Ringing
                if self.session == Session::Open
                    && self.line == Line::Idle
                    && self.service_request().is_none() =>
            {
                self.line = Line::Ringing;
                Ok(())
            }
            ServiceEvent::LineLost if self.line != Line::Idle => {
                self.hang_up();
                if self.service_request().is_some() {
                    self.fail_request(at);
                }
                Ok(())
            }
            ServiceEvent::Answer { ticket, answer } if *ticket == self.ticket => {
                self.take_answer(answer, at)
            }
            _ => Err(Refused),
        }
    }

    fn take_answer(&mut self, answer: &ServiceAnswer, at: u64) -> Result<(), Refused> {
        let Some((command, data)) = self.packets.request() else {
            return Err(Refused);
        };
        let number = data.first().copied().unwrap_or_default();
        let asked = login_dns(data);
        let ready = at.saturating_add(LOCAL_REPLY_TICKS);
        match (command, answer) {
            (0x12, ServiceAnswer::Busy) => self.packets.answer(FAILURE, &[command, 0], ready),
            (_, ServiceAnswer::Failed) => self.fail_request(at),
            (0x12, ServiceAnswer::Connected) => {
                self.line = Line::Dialled;
                self.packets.answer(command, &[], ready);
            }
            (0x14, ServiceAnswer::Connected) => {
                self.line = Line::Answered;
                self.packets.answer(command, &[], ready);
            }
            (0x15, ServiceAnswer::Data(bytes)) if bytes.len() < crate::MAX_DATA => {
                self.reply_with_data(bytes, at);
            }
            (0x15, ServiceAnswer::Closed) if self.connection(number) == Some(Connection::Tcp) => {
                self.connections[usize::from(number)] = Connection::Free;
                self.packets.answer(REMOTE_CLOSED, &[], ready);
            }
            (0x21, ServiceAnswer::LoggedIn { address, dns }) => {
                let asked = asked.ok_or(Refused)?;
                let mut reply = [0; 12];
                reply[..4].copy_from_slice(address);
                for (i, (asked, chosen)) in asked.into_iter().zip(*dns).enumerate() {
                    if asked == [0; 4] {
                        reply[4 + i * 4..8 + i * 4].copy_from_slice(&chosen);
                    }
                }
                self.logged_in = true;
                self.packets.answer(command, &reply, ready);
            }
            (0x23 | 0x25, ServiceAnswer::Connected) => {
                let number = usize::from(self.connections[0] != Connection::Free);
                self.connections[number] = if command == 0x23 {
                    Connection::Tcp
                } else {
                    Connection::Udp
                };
                let number = u8::try_from(number).unwrap_or_default();
                self.packets.answer(command, &[number], ready);
            }
            (0x28, ServiceAnswer::Address(address)) => {
                self.packets.answer(command, address, ready);
            }
            _ => return Err(Refused),
        }
        self.wait_until = None;
        Ok(())
    }

    fn fail_request(&mut self, at: u64) {
        let Some((command, _)) = self.packets.request() else {
            return;
        };
        let error = match command {
            0x15 => 0,
            0x21 | 0x28 => 2,
            _ => 3,
        };
        let ready = at.saturating_add(LOCAL_REPLY_TICKS);
        self.packets.answer(FAILURE, &[command, error], ready);
        self.wait_until = None;
    }

    /// Answer the pending transfer with its connection number and `bytes`.
    fn reply_with_data(&mut self, bytes: &[u8], at: u64) {
        let Some((command, &[number, ..])) = self.packets.request() else {
            return;
        };
        let mut reply = [0; crate::MAX_DATA];
        reply[0] = number;
        reply[1..=bytes.len()].copy_from_slice(bytes);
        self.packets.answer(
            command,
            &reply[..=bytes.len()],
            at.saturating_add(LOCAL_REPLY_TICKS),
        );
        self.wait_until = None;
    }

    /// Whether a loaded state can occur at `at` with this fitting.
    #[must_use]
    pub fn valid(&self, fitting: Fitting, at: u64) -> bool {
        let pending = self.packets.request().map(|(command, _)| command);
        let online = fitting.phone == Phone::Service;
        self.packets.valid(at)
            && (!self.packets.asleep() || self.session == Session::Closed)
            && (self.session == Session::Open || self.line == Line::Idle)
            && (online || (self.line == Line::Idle && pending.is_none() && self.ticket == 0))
            && (!self.logged_in || self.line.in_call())
            && (self.logged_in || self.connections == [Connection::Free; 2])
            && self.pending_is_valid(pending)
            && self.wait_until.is_none_or(|limit| {
                pending == Some(0x15) && limit >= at && limit - at <= EMPTY_TRANSFER_TICKS
            })
    }

    fn pending_is_valid(&self, pending: Option<u8>) -> bool {
        let Some(command) = pending else { return true };
        self.session == Session::Open
            && match command {
                0x12 => self.line == Line::Idle,
                0x14 => self.line == Line::Ringing,
                0x15 | 0x21 => self.line.in_call(),
                0x23 | 0x25 => self.logged_in && self.connections.contains(&Connection::Free),
                0x28 => self.logged_in,
                _ => false,
            }
    }
}

/// The two DNS addresses of a login request, if the request is well formed.
fn login_dns(data: &[u8]) -> Option<[[u8; 4]; 2]> {
    let mut rest = data;
    for _ in 0..2 {
        let (&length, tail) = rest.split_first()?;
        let length = usize::from(length);
        if length > ACCOUNT_BYTES {
            return None;
        }
        rest = tail.get(length..)?;
    }
    let (&first, rest) = rest.split_first_chunk()?;
    let &second = rest.first_chunk()?;
    Some([first, second])
}

/// The bytes of a dotted IPv4 address in ASCII.
fn dotted_address(name: &[u8]) -> Option<[u8; 4]> {
    let mut parts = name.split(|&byte| byte == b'.');
    let mut address = [0; 4];
    for octet in &mut address {
        let part = parts.next()?;
        if part.is_empty() || part.len() > 3 {
            return None;
        }
        let value = part.iter().try_fold(0u16, |value, &digit| {
            digit
                .is_ascii_digit()
                .then(|| value * 10 + u16::from(digit - b'0'))
        })?;
        *octet = u8::try_from(value).ok()?;
    }
    parts.next().is_none().then_some(address)
}

#[cfg(test)]
pub(crate) mod tests {
    extern crate std;

    use std::{vec, vec::Vec};

    use super::*;

    const BLUE: Fitting = Fitting {
        adapter: Adapter::Blue,
        phone: Phone::NoService,
    };
    const ONLINE: Fitting = Fitting {
        adapter: Adapter::Blue,
        phone: Phone::Service,
    };
    const LOGIN: &[u8] = &[2, b'm', b'e', 3, b'k', b'e', b'y', 0, 0, 0, 0, 192, 0, 2, 9];

    pub(crate) struct Console {
        pub(crate) device: MobileAdapter,
        fitting: Fitting,
        pub(crate) at: u64,
    }

    impl Console {
        pub(crate) fn new(fitting: Fitting) -> Self {
            Self {
                device: MobileAdapter::COLD,
                fitting,
                at: 0,
            }
        }

        pub(crate) fn open(fitting: Fitting) -> Self {
            let mut console = Self::new(fitting);
            assert_eq!(console.call(0x10, BEGIN_TEXT), (0x90, BEGIN_TEXT.to_vec()));
            console
        }

        fn byte(&mut self, byte: u8) -> u8 {
            (0..8).rev().fold(0, |reply, i| {
                let bit = self.device.reply(self.fitting);
                self.at += 64;
                self.device.shift(self.fitting, byte >> i & 1 != 0, self.at);
                assert!(self.device.valid(self.fitting, self.at));
                (reply << 1) | u8::from(bit)
            })
        }

        /// Send a command up to its start byte.
        pub(crate) fn send(&mut self, command: u8, data: &[u8]) -> u8 {
            let length = u8::try_from(data.len()).unwrap();
            let mut bytes = vec![command, 0, 0, length];
            bytes.extend_from_slice(data);
            let sum = bytes.iter().map(|&b| u16::from(b)).sum::<u16>();
            for byte in [0x99, 0x66]
                .into_iter()
                .chain(bytes)
                .chain(sum.to_be_bytes())
            {
                assert_eq!(self.byte(byte), 0xd2);
            }
            self.byte(0x80);
            let acknowledge = self.byte(0);
            self.byte(0x4b);
            acknowledge
        }

        /// Read the reply packet and acknowledge it.
        pub(crate) fn receive(&mut self) -> (u8, Vec<u8>) {
            let limit = self.at + 2 * EMPTY_TRANSFER_TICKS;
            while self.byte(0x4b) != 0x99 {
                assert!(self.at < limit, "no reply");
            }
            let head: Vec<_> = (0..5).map(|_| self.byte(0x4b)).collect();
            assert_eq!([head[0], head[2], head[3]], [0x66, 0, 0]);
            let data: Vec<_> = (0..head[4]).map(|_| self.byte(0x4b)).collect();
            let sum = u16::from_be_bytes([self.byte(0x4b), self.byte(0x4b)]);
            let expected = head[1..].iter().chain(&data).map(|&b| u16::from(b)).sum();
            assert_eq!(sum, expected);
            assert_eq!(self.byte(0x80), self.fitting.adapter.wire_byte());
            assert_eq!(self.byte(head[1] ^ 0x80), 0);
            (head[1], data)
        }

        fn call(&mut self, command: u8, data: &[u8]) -> (u8, Vec<u8>) {
            assert_eq!(self.send(command, data), command ^ 0x80);
            self.receive()
        }

        fn fails(&mut self, command: u8, data: &[u8], error: u8) {
            assert_eq!(self.call(command, data), (0xee, vec![command, error]));
        }

        fn answer(&mut self, answer: ServiceAnswer) {
            let ticket = self.device.service_request().unwrap().ticket;
            let event = ServiceEvent::Answer { ticket, answer };
            self.device.deliver(self.fitting, &event, self.at).unwrap();
            assert!(self.device.valid(self.fitting, self.at));
        }

        fn served(&mut self, command: u8, data: &[u8], answer: ServiceAnswer) -> (u8, Vec<u8>) {
            self.send(command, data);
            let request = self.device.service_request().unwrap();
            assert_eq!((request.command, request.data), (command, data));
            self.answer(answer);
            self.receive()
        }

        fn logged_in() -> Self {
            let mut console = Self::open(ONLINE);
            let connected = ServiceAnswer::Connected;
            assert_eq!(console.served(0x12, b"\0#9677", connected), (0x92, vec![]));
            let answer = ServiceAnswer::LoggedIn {
                address: [10, 0, 0, 7],
                dns: [[10, 0, 0, 1], [10, 0, 0, 2]],
            };
            // The console chose the second DNS address itself.
            assert_eq!(
                console.served(0x21, LOGIN, answer),
                (0xa1, vec![10, 0, 0, 7, 10, 0, 0, 1, 0, 0, 0, 0])
            );
            console
        }
    }

    #[test]
    fn the_session_must_open_first_and_only_once() {
        let mut console = Console::new(BLUE);
        console.send(0x17, &[]);
        assert_eq!(console.byte(0x4b), 0xd2);
        console.fails(0x10, b"nintendo", 2);
        console.fails(0x10, b"NINTENDO!", 2);
        console.call(0x10, BEGIN_TEXT);
        console.fails(0x10, BEGIN_TEXT, 1);
        assert_eq!(console.call(0x16, &[]), (0x96, vec![]));
        console.fails(0x10, BEGIN_TEXT, 1);
        assert_eq!(console.call(0x11, &[]), (0x91, vec![]));
        console.call(0x10, BEGIN_TEXT);

        let mut red = Console::new(Fitting {
            adapter: Adapter::Red,
            ..BLUE
        });
        assert_eq!(red.call(0x10, b"NINTENDO!"), (0x90, BEGIN_TEXT.to_vec()));
    }

    #[test]
    fn sleep_ends_the_session_at_its_exact_tick() {
        for (early, code) in [(1, 0xee), (0, 0x90)] {
            let mut console = Console::open(BLUE);
            console.at += crate::SLEEP_TICKS - 64 - early;
            assert_eq!(console.call(0x10, BEGIN_TEXT).0, code);
        }
    }

    #[test]
    fn status_names_the_phone_and_the_adapter() {
        for adapter in Adapter::ALL {
            let kind = if adapter == Adapter::Blue { 0x4d } else { 0x48 };
            for (phone, state) in [(Phone::None, 0xff), (Phone::NoService, 0)] {
                let mut console = Console::open(Fitting { adapter, phone });
                assert_eq!(console.call(0x17, &[]), (0x97, vec![state, kind, 0]));
            }
        }
    }

    #[test]
    fn offline_commands_fail_with_the_code_of_their_state() {
        for phone in [Phone::None, Phone::NoService] {
            let mut console = Console::open(Fitting { phone, ..BLUE });
            console.fails(0x12, b"\x00123", 3);
            console.fails(0x12, b"\x10123", 3);
            console.fails(0x12, b"\x01123", 2);
            console.fails(0x13, &[], 1);
            console.fails(0x14, &[], 0);
            console.fails(0x15, &[0xff], 1);
            console.fails(0x18, &[2], 2);
            assert_eq!(console.call(0x18, &[1]), (0x98, vec![]));
            for command in [0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x28] {
                console.fails(command, &[], 1);
            }
            assert!(console.device.service_request().is_none());
        }
        for (adapter, accepted) in [
            (Adapter::Yellow, &[0, 1, 2, 77][..]),
            (Adapter::Green, &[1]),
            (Adapter::Red, &[1, 9]),
        ] {
            for kind in [0, 1, 2, 9, 77] {
                let mut console = Console::open(Fitting { adapter, ..BLUE });
                let any = adapter == Adapter::Yellow || accepted.contains(&kind);
                console.fails(0x12, &[kind, b'1'], if any { 3 } else { 2 });
            }
        }
    }

    #[test]
    fn memory_accesses_stay_inside_and_have_no_partial_effect() {
        let mut console = Console::open(BLUE);
        assert_eq!(console.call(0x1a, &[0x10, 7, 8, 9]), (0x9a, vec![0x10]));
        assert_eq!(
            console.call(0x19, &[0x0f, 5]),
            (0x99, vec![0x0f, 0, 7, 8, 9, 0])
        );
        let before = *console.device.memory();
        console.fails(0x19, &[0xff, 2], 2);
        console.fails(0x19, &[0, 129], 2);
        console.fails(0x19, &[0], 2);
        console.fails(0x1a, &[0xff, 1, 2], 2);
        console.fails(0x1a, &[0; 130], 2);
        console.fails(0x1a, &[], 2);
        assert_eq!(console.device.memory(), &before);
        assert_eq!(console.call(0x1a, &[0x80]), (0x9a, vec![0x80]));
        assert_eq!(console.call(0x19, &[0x80, 0]), (0x99, vec![0x80]));
        assert_eq!(console.call(0x1a, &[1; 129]), (0x9a, vec![1]));
        assert_eq!(console.call(0x19, &[0x80, 128]).1.len(), 129);
        // Sleep loses the session, not the memory.
        let kept = *console.device.memory();
        console.device.advance(console.at + crate::SLEEP_TICKS);
        assert_eq!(console.device.memory(), &kept);
    }

    #[test]
    fn the_test_state_hears_only_its_way_out() {
        for adapter in [Adapter::Blue, Adapter::Red] {
            let mut console = Console::open(Fitting { adapter, ..BLUE });
            assert_eq!(console.send(0x3f, &[]), 0xbf);
            for command in [0x17, 0x10, 0x11] {
                if command != 0x11 || adapter != Adapter::Blue {
                    console.send(command, &[]);
                    assert_eq!(console.byte(0x4b), 0xd2);
                }
            }
            if adapter == Adapter::Blue {
                assert_eq!(console.call(0x11, &[]), (0x91, vec![]));
                console.call(0x10, BEGIN_TEXT);
            } else {
                assert_eq!(console.call(0x16, &[]), (0x96, vec![]));
            }
            assert_eq!(console.call(0x17, &[]).0, 0x97);
        }
    }

    #[test]
    fn a_dialled_call_carries_data_until_the_line_drops() {
        let mut console = Console::open(ONLINE);
        console.send(0x12, b"\x00123");
        console.answer(ServiceAnswer::Busy);
        assert_eq!(console.receive(), (0xee, vec![0x12, 0]));
        console.served(0x12, b"\x00123", ServiceAnswer::Connected);
        assert_eq!(console.call(0x17, &[]).1[0], 4);
        console.fails(0x12, b"\x00123", 1);
        console.fails(0x14, &[], 1);
        console.fails(0x3f, &[], 1);
        console.fails(0x22, &[], 0);
        console.fails(0x23, &[0; 6], 1);
        let data = console.served(0x15, &[0xff, 1, 2], ServiceAnswer::Data(Box::new([3])));
        assert_eq!(data, (0x95, vec![0xff, 3]));
        console
            .device
            .deliver(ONLINE, &ServiceEvent::LineLost, console.at)
            .unwrap();
        assert_eq!(console.call(0x17, &[]).1[0], 0);
        console.fails(0x15, &[0xff], 1);
    }

    #[test]
    fn a_ringing_call_is_answered() {
        let mut console = Console::open(ONLINE);
        console.fails(0x14, &[], 0);
        let ring = ServiceEvent::Ringing;
        console.device.deliver(ONLINE, &ring, console.at).unwrap();
        assert_eq!(
            console.device.deliver(ONLINE, &ring, console.at),
            Err(Refused)
        );
        assert_eq!(console.call(0x17, &[]).1[0], 1);
        console.fails(0x15, &[0xff], 1);
        console.fails(0x3f, &[], 1);
        console.served(0x14, &[], ServiceAnswer::Connected);
        assert_eq!(console.call(0x17, &[]).1[0], 5);
        let login = ServiceAnswer::LoggedIn {
            address: [10, 0, 0, 7],
            dns: [[10, 0, 0, 1]; 2],
        };
        assert_eq!(console.served(0x21, LOGIN, login).0, 0xa1);
        assert_eq!(console.call(0x13, &[]), (0x93, vec![]));
        assert_eq!(console.device.line(), Line::Idle);
    }

    #[test]
    fn connections_are_two_and_close_from_both_sides() {
        let mut console = Console::logged_in();
        let target = [192, 0, 2, 1, 0, 80];
        let open = ServiceAnswer::Connected;
        assert_eq!(console.served(0x23, &target, open.clone()), (0xa3, vec![0]));
        assert_eq!(console.served(0x25, &target, open), (0xa5, vec![1]));
        console.fails(0x23, &target, 0);
        console.fails(0x26, &[0], 0);
        console.fails(0x15, &[2, 1], 0);
        let closed = console.served(0x15, &[0], ServiceAnswer::Closed);
        assert_eq!(closed, (0x9f, vec![]));
        console.fails(0x15, &[0], 0);
        assert_eq!(console.call(0x26, &[1]), (0xa6, vec![1]));
        assert_eq!(console.device.connections(), [Connection::Free; 2]);
        assert_eq!(
            console.call(0x28, b"192.0.2.5\0x"),
            (0xa8, vec![192, 0, 2, 5])
        );
        console.fails(0x28, &[0], 2);
        let found = ServiceAnswer::Address([192, 0, 2, 6]);
        assert_eq!(
            console.served(0x28, b"a.test", found),
            (0xa8, vec![192, 0, 2, 6])
        );
        assert_eq!(console.call(0x22, &[]), (0xa2, vec![]));
        assert_eq!(console.call(0x17, &[]).1[0], 4);
    }

    #[test]
    fn an_empty_tcp_transfer_waits_one_second_and_refuses_a_late_answer() {
        let mut console = Console::logged_in();
        console.served(0x23, &[192, 0, 2, 1, 0, 80], ServiceAnswer::Connected);
        console.send(0x15, &[0]);
        let start = console.at;
        let ticket = console.device.service_request().unwrap().ticket;
        assert_eq!(console.device.deadline(), start + EMPTY_TRANSFER_TICKS);
        assert_eq!(console.receive(), (0x95, vec![0]));
        assert!(console.at > start + EMPTY_TRANSFER_TICKS);
        let late = ServiceEvent::Answer {
            ticket,
            answer: ServiceAnswer::Data(Box::new([1])),
        };
        assert_eq!(
            console.device.deliver(ONLINE, &late, console.at),
            Err(Refused)
        );
        // A transfer with data does not start the limit.
        console.send(0x15, &[0, 1]);
        assert!(console.device.wait_until.is_none());
        assert_eq!(
            console.device.deliver(ONLINE, &late, console.at),
            Err(Refused)
        );
        console.answer(ServiceAnswer::Data(Box::new([])));
        assert_eq!(console.receive(), (0x95, vec![0]));
    }

    #[test]
    fn events_that_do_not_fit_are_refused() {
        let mut console = Console::open(BLUE);
        let ring = ServiceEvent::Ringing;
        assert_eq!(
            console.device.deliver(BLUE, &ring, console.at),
            Err(Refused)
        );
        let mut console = Console::open(ONLINE);
        console.send(0x12, b"\x00123");
        let request = console.device.service_request().unwrap();
        for (ticket, answer) in [
            (request.ticket + 1, ServiceAnswer::Connected),
            (request.ticket, ServiceAnswer::Closed),
        ] {
            let event = ServiceEvent::Answer { ticket, answer };
            let before = console.device;
            assert_eq!(
                console.device.deliver(ONLINE, &event, console.at),
                Err(Refused)
            );
            assert_eq!(console.device, before);
        }
        assert!(!console.device.valid(BLUE, console.at));
        console.answer(ServiceAnswer::Failed);
        assert_eq!(console.receive(), (0xee, vec![0x12, 3]));
    }

    #[test]
    fn only_whole_dotted_addresses_are_converted() {
        assert_eq!(dotted_address(b"1.20.255.0"), Some([1, 20, 255, 0]));
        for name in [
            &b"1.2.3"[..],
            b"1.2.3.4.5",
            b"1.2.3.256",
            b"1..2.3",
            b"a.b.c.d",
        ] {
            assert_eq!(dotted_address(name), None);
        }
        assert_eq!(login_dns(LOGIN), Some([[0; 4], [192, 0, 2, 9]]));
        assert_eq!(login_dns(&LOGIN[..14]), None);
        assert_eq!(login_dns(&[33; 60]), None);
    }
}
