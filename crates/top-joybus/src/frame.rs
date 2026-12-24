// SPDX-License-Identifier: MPL-2.0
//! The frame the main processor writes into PIF RAM (quirks 3 and 4 of the
//! crate header).

/// Bytes of PIF RAM.
pub const PIF_RAM_BYTES: usize = 64;

/// Bytes of PIF RAM that hold the frame; the last byte is the PIF command.
pub const FRAME_BYTES: usize = 63;

/// Channels: four controller ports and the cartridge.
pub const CHANNELS: usize = 5;

/// Special transmit-length bytes and receive-length flags.
pub mod marker {
    /// Skip this channel.
    pub const SKIP: u8 = 0x00;
    /// Reset this channel.
    pub const RESET: u8 = 0xfd;
    /// End of the frame.
    pub const END: u8 = 0xfe;
    /// Padding; no channel is consumed.
    pub const PAD: u8 = 0xff;
    /// Mask of the length in a transmit or receive length byte.
    pub const LENGTH: u8 = 0x3f;
    /// Receive-length flag written by the PIF: no device answered.
    pub const NO_DEVICE: u8 = 0x80;
    /// Receive-length flag written by the PIF: the device did not send the
    /// number of bytes asked for in time. Devices also stay silent on
    /// commands they do not know.
    pub const TIMEOUT: u8 = 0x40;
    /// Transmit-length flag, read when the frame runs: do not run this
    /// transfer.
    pub const SKIP_FLAG: u8 = 0x80;
    /// Transmit-length flag, read when the frame runs: reset the device.
    pub const RESET_FLAG: u8 = 0x40;
}

/// Where one channel's transfer sits in PIF RAM.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Transfer {
    /// Offset of the transmit-length byte, whose two flags are read each
    /// time the frame runs.
    pub send_length_at: u8,
    /// Offset of the receive-length byte, where the PIF writes error flags.
    pub receive_length_at: u8,
    /// Offset of the first byte to send (the command).
    pub send_at: u8,
    pub send_bytes: u8,
    /// Offset of the first byte of the answer.
    pub receive_at: u8,
    pub receive_bytes: u8,
}

/// The transfers of one frame, by channel. `resets` has bit `n` set when
/// channel `n` was given the reset marker.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Frame {
    pub transfers: [Option<Transfer>; CHANNELS],
    pub resets: u8,
}

/// Parses the frame in PIF RAM. Parsing stops at the end marker, after the
/// last channel, or at the first transfer that does not fit (quirk 4).
#[must_use]
pub fn parse(ram: &[u8; PIF_RAM_BYTES]) -> Frame {
    let mut frame = Frame::default();
    let mut offset = 0;
    let mut channel = 0;
    while offset < FRAME_BYTES && channel < CHANNELS {
        let send = ram[offset];
        if send == marker::END {
            break;
        }
        if send == marker::PAD {
            offset += 1;
            continue;
        }
        if send == marker::SKIP || send == marker::RESET {
            if send == marker::RESET {
                frame.resets |= 1 << channel;
            }
            offset += 1;
            channel += 1;
            continue;
        }
        let send_bytes = usize::from(send & marker::LENGTH);
        let receive_length_at = offset + 1;
        if receive_length_at >= FRAME_BYTES {
            break;
        }
        let receive_bytes = usize::from(ram[receive_length_at] & marker::LENGTH);
        let send_at = offset + 2;
        let receive_at = send_at + send_bytes;
        let end = receive_at + receive_bytes;
        if end > FRAME_BYTES {
            break;
        }
        frame.transfers[channel] = Some(Transfer {
            send_length_at: offset as u8,
            receive_length_at: receive_length_at as u8,
            send_at: send_at as u8,
            send_bytes: send_bytes as u8,
            receive_at: receive_at as u8,
            receive_bytes: receive_bytes as u8,
        });
        offset = end;
        channel += 1;
    }
    frame
}

/// Room for the longest answer that a receive length can ask for.
pub type Reply = [u8; marker::LENGTH as usize];

/// What the PIF asks of the device on a channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Request<'a> {
    /// The reset signal: the line is held low for a millisecond.
    Reset,
    /// The bytes sent, the command first.
    Command(&'a [u8]),
}

/// How a device answers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Answer {
    /// Nothing is connected to the channel.
    NoDevice,
    /// The device is there and stays silent, as it does on a command that
    /// it does not know.
    Silent,
    /// The device sent this many bytes.
    Bytes(usize),
}

impl From<Option<usize>> for Answer {
    /// The answer of a connected device.
    fn from(length: Option<usize>) -> Self {
        length.map_or(Self::Silent, Self::Bytes)
    }
}

/// Runs a parsed frame: asks `device` for each channel from 4 down to 0
/// (quirk 6) and writes the answers and error flags into the RAM.
///
/// A device that sends fewer bytes than the frame asks for leaves the bytes
/// that came and the timeout flag. Further bytes than asked for are not
/// taken. Both flags are cleared before a transfer runs (`doc-verified`
/// \[2], "RX byte: special flags").
///
/// A set reset flag resets the device and sends no command; the page does
/// not say whether the command follows (U-5168).
pub fn run(
    frame: &Frame,
    ram: &mut [u8; PIF_RAM_BYTES],
    mut device: impl FnMut(usize, Request<'_>, &mut Reply) -> Answer,
) {
    let mut reply = [0; marker::LENGTH as usize];
    for channel in (0..CHANNELS).rev() {
        if frame.resets & 1 << channel != 0 {
            device(channel, Request::Reset, &mut reply);
            continue;
        }
        let Some(transfer) = frame.transfers[channel] else {
            continue;
        };
        let flags = ram[usize::from(transfer.send_length_at)];
        if flags & marker::SKIP_FLAG != 0 {
            continue;
        }
        let status = usize::from(transfer.receive_length_at);
        ram[status] &= marker::LENGTH;
        if flags & marker::RESET_FLAG != 0 {
            device(channel, Request::Reset, &mut reply);
            continue;
        }
        let send_at = usize::from(transfer.send_at);
        let sent = &ram[send_at..send_at + usize::from(transfer.send_bytes)];
        let wanted = usize::from(transfer.receive_bytes);
        let came = match device(channel, Request::Command(sent), &mut reply) {
            Answer::NoDevice => {
                ram[status] |= marker::NO_DEVICE;
                continue;
            }
            Answer::Silent => 0,
            Answer::Bytes(length) => length.min(wanted),
        };
        let receive_at = usize::from(transfer.receive_at);
        ram[receive_at..receive_at + came].copy_from_slice(&reply[..came]);
        if came < wanted {
            ram[status] |= marker::TIMEOUT;
        }
    }
}
