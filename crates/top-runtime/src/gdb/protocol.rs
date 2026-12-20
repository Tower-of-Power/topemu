// SPDX-License-Identifier: MPL-2.0
//! GDB Remote Serial Protocol framing, implemented from the public GNU
//! GDB Remote Serial Protocol specification.
//!
//! A packet on the wire is `$` payload `#` two hex checksum digits. The
//! checksum is the sum, modulo 256, of the payload bytes as transmitted
//! (after escaping). Byte `}`, `$`, `#` and `*` in the payload are escaped
//! as `}` followed by the byte XOR `0x20`. A raw `0x03` outside a packet is
//! the interrupt (Ctrl-C) request.

use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    net::TcpStream,
};

/// Maximum framed payload accepted by this stub. Larger packets are
/// refused with an error instead of being buffered without bound.
pub const MAX_PACKET_SIZE: usize = 16 * 1024;

const ESCAPE: u8 = 0x7d;
const INTERRUPT: u8 = 0x03;

/// The RSP checksum: the wrapping sum of `bytes`.
#[must_use]
pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte))
}

fn needs_escape(byte: u8) -> bool {
    matches!(byte, b'$' | b'#' | ESCAPE | b'*')
}

/// Escape a payload for transmission.
#[must_use]
pub fn escape_payload(payload: &[u8]) -> Vec<u8> {
    let mut escaped = Vec::with_capacity(payload.len());
    for &byte in payload {
        if needs_escape(byte) {
            escaped.push(ESCAPE);
            escaped.push(byte ^ 0x20);
        } else {
            escaped.push(byte);
        }
    }
    escaped
}

/// Undo [`escape_payload`]. Returns `None` on a dangling escape.
#[must_use]
pub fn unescape_payload(payload: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(payload.len());
    let mut iter = payload.iter();
    while let Some(&byte) = iter.next() {
        if byte == ESCAPE {
            out.push(iter.next()? ^ 0x20);
        } else {
            out.push(byte);
        }
    }
    Some(out)
}

/// Frame a payload as `$payload#cc`, escaping and checksumming it.
#[must_use]
pub fn frame_packet(payload: &[u8]) -> Vec<u8> {
    let escaped = escape_payload(payload);
    let sum = checksum(&escaped);
    let mut framed = Vec::with_capacity(escaped.len() + 4);
    framed.push(b'$');
    framed.extend_from_slice(&escaped);
    framed.push(b'#');
    framed.extend_from_slice(format!("{sum:02x}").as_bytes());
    framed
}

/// One inbound event from a client.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PacketEvent {
    /// A complete, checksum-valid, unescaped payload.
    Packet(Vec<u8>),
    /// A raw Ctrl-C byte arrived outside a packet.
    Interrupt,
}

/// Outcome of polling a TCP stream while the target runs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PollInterrupt {
    /// Nothing arrived.
    None,
    /// The client sent Ctrl-C.
    Interrupt,
    /// The client closed the connection.
    Eof,
}

/// Outcome of polling a non-blocking TCP stream at the GDB prompt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PollPacket {
    /// No complete packet or interrupt is available yet.
    None,
    /// A complete packet or raw Ctrl-C interrupt arrived.
    Event(PacketEvent),
    /// The client closed the connection cleanly.
    Eof,
}

/// A buffered RSP connection over any byte stream.
///
/// While acknowledgements are enabled (the initial mode) a valid received
/// packet is answered with `+`, a corrupt one with `-`, and a sent packet
/// waits for `+` (resending on `-`). [`Connection::set_ack_mode`] switches
/// that off, as after `QStartNoAckMode`.
pub struct Connection<S> {
    stream: S,
    ack_mode: bool,
    pending: VecDeque<u8>,
}

impl<S> Connection<S> {
    #[must_use]
    pub fn new(stream: S) -> Self {
        Self {
            stream,
            ack_mode: true,
            pending: VecDeque::new(),
        }
    }

    /// Whether `+`/`-` acknowledgements are currently exchanged.
    #[must_use]
    pub const fn ack_mode(&self) -> bool {
        self.ack_mode
    }

    pub fn set_ack_mode(&mut self, enabled: bool) {
        self.ack_mode = enabled;
    }

    fn unread(&mut self, byte: u8) {
        self.pending.push_front(byte);
    }
}

impl<S: Read + Write> Connection<S> {
    fn read_byte(&mut self) -> io::Result<Option<u8>> {
        if let Some(byte) = self.pending.pop_front() {
            return Ok(Some(byte));
        }
        let mut buf = [0u8; 1];
        match self.stream.read(&mut buf) {
            Ok(0) => Ok(None),
            Ok(_) => Ok(Some(buf[0])),
            Err(error) => Err(error),
        }
    }

    /// Read the next packet, acknowledgement byte or interrupt. Returns
    /// `None` at end of stream. Stray acknowledgement bytes and bytes
    /// outside a packet are skipped.
    ///
    /// # Errors
    /// Propagates stream errors and refuses a packet larger than
    /// [`MAX_PACKET_SIZE`] with [`io::ErrorKind::InvalidData`].
    pub fn read_packet(&mut self) -> io::Result<Option<PacketEvent>> {
        'outer: loop {
            let Some(byte) = self.read_byte()? else {
                return Ok(None);
            };
            match byte {
                b'+' | b'-' => continue,
                INTERRUPT => return Ok(Some(PacketEvent::Interrupt)),
                b'$' => {}
                _ => continue,
            }
            let mut raw = Vec::new();
            loop {
                let Some(byte) = self.read_byte()? else {
                    return Ok(None);
                };
                if byte == b'#' {
                    break;
                }
                raw.push(byte);
                if raw.len() > MAX_PACKET_SIZE {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "gdb: packet exceeds the maximum packet size",
                    ));
                }
            }
            let Some(hi) = self.read_byte()? else {
                return Ok(None);
            };
            let Some(lo) = self.read_byte()? else {
                return Ok(None);
            };
            let Some(expected) = parse_hex_pair(hi, lo) else {
                if self.ack_mode {
                    self.stream.write_all(b"-")?;
                    self.stream.flush()?;
                }
                continue 'outer;
            };
            if checksum(&raw) != expected {
                if self.ack_mode {
                    self.stream.write_all(b"-")?;
                    self.stream.flush()?;
                }
                continue 'outer;
            }
            if self.ack_mode {
                self.stream.write_all(b"+")?;
                self.stream.flush()?;
            }
            let Some(payload) = unescape_payload(&raw) else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "gdb: dangling escape in packet",
                ));
            };
            if payload.len() > MAX_PACKET_SIZE {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "gdb: packet exceeds the maximum packet size",
                ));
            }
            return Ok(Some(PacketEvent::Packet(payload)));
        }
    }

    /// Send one framed packet. In acknowledgement mode this waits for the
    /// client's `+` and resends the packet on `-`; bytes that are not an
    /// acknowledgement are kept for [`Connection::read_packet`].
    ///
    /// # Errors
    /// Propagates stream errors, reports an unexpected end of stream while
    /// waiting for an acknowledgement, and refuses an oversized payload.
    pub fn send_packet(&mut self, payload: &[u8]) -> io::Result<()> {
        let framed = frame_packet(payload);
        if framed.len() > MAX_PACKET_SIZE + 4 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "gdb: packet exceeds the maximum packet size",
            ));
        }
        loop {
            self.stream.write_all(&framed)?;
            self.stream.flush()?;
            if !self.ack_mode {
                return Ok(());
            }
            let Some(byte) = self.read_byte()? else {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "gdb: client closed the connection",
                ));
            };
            match byte {
                b'+' => return Ok(()),
                b'-' => {}
                other => {
                    self.unread(other);
                    return Ok(());
                }
            }
        }
    }
}

impl Connection<TcpStream> {
    /// Poll, without blocking, for a raw Ctrl-C (or end of stream), leaving
    /// any other byte queued for [`Connection::read_packet`].
    ///
    /// # Errors
    /// Propagates errors from toggling the stream's blocking mode.
    pub fn poll_interrupt(&mut self) -> io::Result<PollInterrupt> {
        loop {
            match self.pending.front() {
                Some(&INTERRUPT) => {
                    self.pending.pop_front();
                    return Ok(PollInterrupt::Interrupt);
                }
                Some(b'+' | b'-') => {
                    self.pending.pop_front();
                }
                Some(_) => return Ok(PollInterrupt::None),
                None => break,
            }
        }
        self.stream.set_nonblocking(true)?;
        let mut buf = [0u8; 1];
        let peeked = self.stream.peek(&mut buf);
        if matches!(peeked, Ok(1) if buf[0] == INTERRUPT) {
            let mut consumed = [0u8; 1];
            let read = self.stream.read(&mut consumed);
            self.stream.set_nonblocking(false)?;
            return match read {
                Ok(1) => Ok(PollInterrupt::Interrupt),
                Ok(_) => {
                    self.unread(consumed[0]);
                    Ok(PollInterrupt::None)
                }
                Err(error) => Err(error),
            };
        }
        self.stream.set_nonblocking(false)?;
        match peeked {
            Ok(0) => Ok(PollInterrupt::Eof),
            Ok(_) => Ok(PollInterrupt::None),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(PollInterrupt::None),
            Err(error) => Err(error),
        }
    }
}

fn parse_hex_pair(hi: u8, lo: u8) -> Option<u8> {
    let value = |byte: u8| -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    };
    Some((value(hi)? << 4) | value(lo)?)
}

pub(super) fn hex_decode_exact(hex: &str, expected_bytes: usize) -> Option<Vec<u8>> {
    if hex.len() != expected_bytes.checked_mul(2)? {
        return None;
    }
    hex.as_bytes()
        .chunks_exact(2)
        .map(|pair| parse_hex_pair(pair[0], pair[1]))
        .collect()
}

pub(super) fn hex_encode(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Serve `offset,length` out of `document` as an `m` or `l` chunk.
pub(super) fn read_chunk(range: &str, document: &str) -> String {
    let Some((offset, length)) = range.split_once(',') else {
        return "E22".to_owned();
    };
    let (Ok(offset), Ok(length)) = (
        u64::from_str_radix(offset.trim(), 16),
        u64::from_str_radix(length.trim(), 16),
    ) else {
        return "E22".to_owned();
    };
    let xml = document.as_bytes();
    let total = u64::try_from(xml.len()).unwrap_or(u64::MAX);
    if offset >= total || length == 0 {
        return "l".to_owned();
    }
    let start = usize::try_from(offset).unwrap_or(xml.len());
    let remaining = u64::try_from(xml.len() - start).unwrap_or(u64::MAX);
    let take = usize::try_from(length.min(remaining)).unwrap_or(xml.len() - start);
    let end = start + take;
    let prefix = if u64::try_from(end).is_ok_and(|end| end < total) {
        "m"
    } else {
        "l"
    };
    format!("{prefix}{}", String::from_utf8_lossy(&xml[start..end]))
}

enum RxState {
    Idle,
    Body(Vec<u8>),
    ChecksumHi(Vec<u8>),
    ChecksumLo(Vec<u8>, u8),
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum AckMode {
    Enabled,
    DisablingAfterAck,
    Disabled,
}

/// A non-blocking RSP connection over a [`TcpStream`].
///
/// Partial reads, fragmented `$payload#cc` frames, `+`/`-` acknowledgements
/// and resends, `QStartNoAckMode` transitions, and outbound writes are all
/// buffered across polls so the caller never blocks.
pub struct NonBlockingConnection {
    stream: TcpStream,
    ack: AckMode,
    rx: VecDeque<u8>,
    rx_eof: bool,
    tx: VecDeque<u8>,
    awaiting_ack: Option<Vec<u8>>,
    rx_state: RxState,
    closing: bool,
}

impl NonBlockingConnection {
    /// Wrap `stream`, putting it into non-blocking mode with `TCP_NODELAY`.
    ///
    /// # Errors
    /// Propagates errors from [`TcpStream::set_nonblocking`].
    pub fn new(stream: TcpStream) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        let _ = stream.set_nodelay(true);
        Ok(Self {
            stream,
            ack: AckMode::Enabled,
            rx: VecDeque::new(),
            rx_eof: false,
            tx: VecDeque::new(),
            awaiting_ack: None,
            rx_state: RxState::Idle,
            closing: false,
        })
    }

    /// Whether `+`/`-` acknowledgements are currently exchanged.
    #[must_use]
    pub fn ack_mode(&self) -> bool {
        self.ack != AckMode::Disabled
    }

    #[cfg(test)]
    pub(crate) fn is_awaiting_ack(&self) -> bool {
        self.awaiting_ack.is_some()
    }

    fn flush_tx(&mut self) -> io::Result<()> {
        while !self.tx.is_empty() {
            let chunk = self.tx.as_slices().0;
            match self.stream.write(chunk) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "gdb: failed to write to client stream",
                    ));
                }
                Ok(written) => {
                    self.tx.drain(..written);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn drain_rx(&mut self) -> io::Result<()> {
        if self.rx_eof {
            return Ok(());
        }
        let mut buf = [0u8; 4096];
        while self.rx.len() < MAX_PACKET_SIZE + 64 {
            match self.stream.read(&mut buf) {
                Ok(0) => {
                    self.rx_eof = true;
                    break;
                }
                Ok(read) => self.rx.extend(&buf[..read]),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Flush outbound bytes and advance any pending `+`/`-` acknowledgement.
    /// Returns `true` if a prior outbound packet is still unacknowledged or
    /// still has bytes queued for transmission.
    fn poll_ack(&mut self) -> io::Result<bool> {
        self.flush_tx()?;
        if !self.tx.is_empty() {
            return Ok(true);
        }
        if self.awaiting_ack.is_none() {
            return Ok(false);
        }
        self.drain_rx()?;
        match self.rx.front().copied() {
            Some(b'+') => {
                self.rx.pop_front();
                self.awaiting_ack = None;
                if self.ack == AckMode::DisablingAfterAck {
                    self.ack = AckMode::Disabled;
                }
                Ok(false)
            }
            Some(b'-') => {
                self.rx.pop_front();
                if let Some(framed) = &self.awaiting_ack {
                    self.tx.extend(framed);
                }
                self.flush_tx()?;
                Ok(true)
            }
            Some(_) => {
                self.awaiting_ack = None;
                if self.ack == AckMode::DisablingAfterAck {
                    self.ack = AckMode::Disabled;
                }
                Ok(false)
            }
            None if self.rx_eof => {
                if self.closing {
                    self.awaiting_ack = None;
                    Ok(false)
                } else {
                    Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "gdb: client closed the connection",
                    ))
                }
            }
            None => Ok(true),
        }
    }

    /// Frame and queue one outbound packet, flushing immediately without
    /// blocking. When `disable_ack_after` is `true` (after `QStartNoAckMode`),
    /// acknowledgements are disabled once this packet is acknowledged.
    ///
    /// # Errors
    /// Refuses an oversized payload and propagates non-`WouldBlock` stream
    /// write errors.
    pub fn queue_packet(&mut self, payload: &[u8], disable_ack_after: bool) -> io::Result<()> {
        let framed = frame_packet(payload);
        if framed.len() > MAX_PACKET_SIZE + 4 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "gdb: packet exceeds the maximum packet size",
            ));
        }
        self.tx.extend(&framed);
        if self.ack_mode() {
            self.awaiting_ack = Some(framed);
            if disable_ack_after {
                self.ack = AckMode::DisablingAfterAck;
            }
        } else if disable_ack_after {
            self.ack = AckMode::Disabled;
        }
        self.flush_tx()
    }

    /// Drive a closing connection until its final reply is flushed and
    /// acknowledged (or the peer closes). Returns `true` when it can be
    /// dropped.
    ///
    /// # Errors
    /// Propagates non-`WouldBlock` stream errors.
    pub fn poll_close(&mut self) -> io::Result<bool> {
        self.closing = true;
        Ok(!self.poll_ack()?)
    }

    /// Poll, without blocking, for the next complete packet, raw Ctrl-C
    /// interrupt, or EOF.
    ///
    /// # Errors
    /// Propagates non-`WouldBlock` stream errors and rejects oversized
    /// packets or dangling escapes with [`io::ErrorKind::InvalidData`].
    pub fn poll_packet(&mut self) -> io::Result<PollPacket> {
        if self.poll_ack()? {
            return Ok(PollPacket::None);
        }
        self.drain_rx()?;
        while let Some(byte) = self.rx.pop_front() {
            match std::mem::replace(&mut self.rx_state, RxState::Idle) {
                RxState::Idle => match byte {
                    INTERRUPT => return Ok(PollPacket::Event(PacketEvent::Interrupt)),
                    b'$' => self.rx_state = RxState::Body(Vec::new()),
                    _ => {}
                },
                RxState::Body(mut raw) => {
                    if byte == b'#' {
                        self.rx_state = RxState::ChecksumHi(raw);
                    } else {
                        raw.push(byte);
                        if raw.len() > MAX_PACKET_SIZE {
                            return Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "gdb: packet exceeds the maximum packet size",
                            ));
                        }
                        self.rx_state = RxState::Body(raw);
                    }
                }
                RxState::ChecksumHi(raw) => {
                    self.rx_state = RxState::ChecksumLo(raw, byte);
                }
                RxState::ChecksumLo(raw, hi) => {
                    let valid =
                        parse_hex_pair(hi, byte).is_some_and(|expected| checksum(&raw) == expected);
                    if !valid {
                        if self.ack_mode() {
                            self.tx.push_back(b'-');
                            self.flush_tx()?;
                        }
                        continue;
                    }
                    if self.ack_mode() {
                        self.tx.push_back(b'+');
                        self.flush_tx()?;
                    }
                    let Some(payload) = unescape_payload(&raw) else {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "gdb: dangling escape in packet",
                        ));
                    };
                    if payload.len() > MAX_PACKET_SIZE {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "gdb: packet exceeds the maximum packet size",
                        ));
                    }
                    return Ok(PollPacket::Event(PacketEvent::Packet(payload)));
                }
            }
        }
        if self.rx_eof {
            Ok(PollPacket::Eof)
        } else {
            Ok(PollPacket::None)
        }
    }

    /// Poll, without blocking, for a raw Ctrl-C interrupt (or EOF) while the
    /// target is running, leaving any non-interrupt byte queued for
    /// [`Self::poll_packet`].
    ///
    /// # Errors
    /// Propagates non-`WouldBlock` stream errors.
    pub fn poll_interrupt(&mut self) -> io::Result<PollInterrupt> {
        self.flush_tx()?;
        self.drain_rx()?;
        loop {
            match self.rx.front() {
                Some(&INTERRUPT) => {
                    self.rx.pop_front();
                    return Ok(PollInterrupt::Interrupt);
                }
                Some(b'+' | b'-') => {
                    self.rx.pop_front();
                }
                Some(_) => return Ok(PollInterrupt::None),
                None => break,
            }
        }
        if self.rx_eof {
            Ok(PollInterrupt::Eof)
        } else {
            Ok(PollInterrupt::None)
        }
    }
}
