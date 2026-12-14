// SPDX-License-Identifier: MPL-2.0
//! Mega Net link framing: stop-and-wait frames between the cartridge and
//! the HTTPS gateway (`gateway.rs` in the parent module).
//!
//! Frames carry at most 127 payload bytes. The checksum is the 16-bit sum
//! of length, sequence and all payload bytes; the cartridge sends it low
//! byte first and the gateway sends it high byte first. Valid frames and
//! duplicates are `ACKed` and delivered only once; valid empty cartridge
//! frames are `ACKed` and dropped without starting an exchange. Bad frames
//! are `NAKed` and ten bad frames end the call without accepting a new one.
//! Server frames are nonempty, stop-and-wait, with ten attempts and ten
//! seconds per ACK. One reader recognizes ACK and NAK bytes outside frames
//! and can ACK incoming frames while an HTTP request is pending
//! (single-source \[1] §4 and the reference bridge, see `gateway.rs` \[3]).
use std::{io, sync::mpsc, thread, time::Duration};

use super::{Output, send};

const STX: u8 = 0x02;
const ETX: u8 = 0x03;
pub(super) const ACK: u8 = 0x06;
const NAK: u8 = 0x15;
const MAX_PAYLOAD: usize = 127;
const MAX_TRIES: usize = 10;
const IDLE_TIMEOUT: Duration = Duration::from_secs(120);
const FRAME_BYTE_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) struct Input {
    batches: mpsc::Receiver<Vec<u8>>,
    bytes: std::vec::IntoIter<u8>,
}

impl Input {
    pub(super) fn new(batches: mpsc::Receiver<Vec<u8>>) -> Self {
        Self {
            batches,
            bytes: Vec::new().into_iter(),
        }
    }

    pub(super) fn byte(&mut self, timeout: Duration) -> io::Result<u8> {
        loop {
            if let Some(byte) = self.bytes.next() {
                return Ok(byte);
            }
            self.bytes = self
                .batches
                .recv_timeout(timeout)
                .map_err(wire_error)?
                .into_iter();
        }
    }

    pub(super) fn line(&mut self, timeout: Duration) -> io::Result<Vec<u8>> {
        let mut line = Vec::new();
        loop {
            match self.byte(timeout)? {
                b'\r' => return Ok(line),
                b'\n' => {}
                byte => line.push(byte),
            }
        }
    }
}

fn wire_error(error: mpsc::RecvTimeoutError) -> io::Error {
    let kind = match error {
        mpsc::RecvTimeoutError::Disconnected => io::ErrorKind::BrokenPipe,
        mpsc::RecvTimeoutError::Timeout => io::ErrorKind::TimedOut,
    };
    io::Error::new(kind, error)
}

/// 16-bit sum of length, sequence and payload bytes. The cartridge sends
/// it low byte first; gateway frames carry it high byte first.
fn checksum(seq: u8, data: &[u8]) -> u16 {
    data.iter().fold(
        u16::from(seq) + u16::try_from(data.len()).expect("frame length fits in u16"),
        |sum, &byte| sum.wrapping_add(u16::from(byte)),
    )
}

fn server_frame(seq: u8, data: &[u8]) -> Vec<u8> {
    let len = u8::try_from(data.len()).expect("frame length fits in u8");
    let mut frame = vec![STX, len, seq];
    frame.extend_from_slice(data);
    frame.extend(checksum(seq, data).to_be_bytes());
    frame.push(ETX);
    frame
}

/// Only this reader consumes cartridge bytes. Control bytes inside a frame
/// are data. The reader can acknowledge an inbound frame during an HTTP
/// request or while the sender waits for an ACK.
fn read_link(
    mut input: Input,
    wire: &mpsc::Sender<Output>,
    acks: &mpsc::Sender<u8>,
    payloads: &mpsc::Sender<Vec<u8>>,
) -> io::Result<()> {
    let (mut expected, mut bad) = (0_u8, 0);
    loop {
        match input.byte(IDLE_TIMEOUT)? {
            ack @ (ACK | NAK) => {
                acks.send(ack).map_err(|_| io::ErrorKind::BrokenPipe)?;
            }
            STX => {
                let len = input.byte(FRAME_BYTE_TIMEOUT)?;
                let seq = input.byte(FRAME_BYTE_TIMEOUT)?;
                let data = (0..(len & 0x7f))
                    .map(|_| input.byte(FRAME_BYTE_TIMEOUT))
                    .collect::<io::Result<Vec<_>>>()?;
                let lo = input.byte(FRAME_BYTE_TIMEOUT)?;
                let hi = input.byte(FRAME_BYTE_TIMEOUT)?;
                // Like the reference bridge, consume the trailer without
                // making ETX validation part of acceptance.
                let _trailer = input.byte(FRAME_BYTE_TIMEOUT)?;
                let valid = usize::from(len) <= MAX_PAYLOAD
                    && checksum(seq, &data) == u16::from_le_bytes([lo, hi]);
                if valid && seq == expected.wrapping_sub(1) {
                    send(wire, &[ACK])?;
                } else if valid && seq == expected {
                    send(wire, &[ACK])?;
                    expected = expected.wrapping_add(1);
                    bad = 0;
                    if !data.is_empty() {
                        payloads.send(data).map_err(|_| io::ErrorKind::BrokenPipe)?;
                    }
                } else {
                    send(wire, &[NAK])?;
                    bad += 1;
                    if bad == MAX_TRIES {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "too many bad frames",
                        ));
                    }
                }
            }
            _ => {}
        }
    }
}

pub(super) struct Link {
    wire: mpsc::Sender<Output>,
    acks: mpsc::Receiver<u8>,
    payloads: mpsc::Receiver<Vec<u8>>,
    seq: u8,
    ack_timeout: Duration,
}

impl Link {
    pub(super) fn start(input: Input, wire: mpsc::Sender<Output>) -> io::Result<Self> {
        Self::with_ack_timeout(input, wire, Duration::from_secs(10))
    }

    fn with_ack_timeout(
        input: Input,
        wire: mpsc::Sender<Output>,
        ack_timeout: Duration,
    ) -> io::Result<Self> {
        let (ack_tx, acks) = mpsc::channel();
        let (payload_tx, payloads) = mpsc::channel();
        let reader_wire = wire.clone();
        thread::Builder::new()
            .name("meganet-link-reader".into())
            .spawn(move || {
                if let Err(error) = read_link(input, &reader_wire, &ack_tx, &payload_tx) {
                    let _ = reader_wire.send(Output::Ended(error.to_string()));
                }
            })?;
        Ok(Self {
            wire,
            acks,
            payloads,
            seq: 0,
            ack_timeout,
        })
    }

    /// Nonempty server frames, stop-and-wait: ten attempts, ten seconds
    /// per ACK. Duplicate or late ACKs are consumed by the reader thread.
    pub(super) fn transmit(&mut self, data: &[u8]) -> io::Result<()> {
        for chunk in data.chunks(MAX_PAYLOAD) {
            let frame = server_frame(self.seq, chunk);
            let mut acknowledged = false;
            for _ in 0..MAX_TRIES {
                send(&self.wire, &frame)?;
                match self.acks.recv_timeout(self.ack_timeout) {
                    Ok(ACK) => {
                        self.seq = self.seq.wrapping_add(1);
                        acknowledged = true;
                        break;
                    }
                    Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(error) => return Err(wire_error(error)),
                }
            }
            if !acknowledged {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "frame not acknowledged",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn receive(&self) -> io::Result<Vec<u8>> {
        let mut data = self
            .payloads
            .recv_timeout(IDLE_TIMEOUT)
            .map_err(wire_error)?;
        for payload in self.payloads.try_iter() {
            data.extend(payload);
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests;
