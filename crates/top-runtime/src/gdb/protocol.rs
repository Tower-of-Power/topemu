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
