// SPDX-License-Identifier: MPL-2.0
//! The frame the main processor writes into PIF RAM (quirks 3 and 4 of the
//! crate header).

use top_state::pod_struct;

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

/// Value of [`Frame::starts`] for a channel without a transfer.
pub const NO_TRANSFER: u8 = 0xff;

/// What the PIF keeps of a frame that it parsed: the positions only. It reads
/// the lengths and their flags again each time the frame runs
/// (`doc-verified` \[4], `joybusTransferChannel`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Frame {
    /// Offset of the transmit-length byte of each channel's transfer, or
    /// [`NO_TRANSFER`].
    pub starts: [u8; CHANNELS],
    /// Bit `n` is set when channel `n` was given the reset marker.
    pub resets: u8,
}

impl Default for Frame {
    fn default() -> Self {
        Self {
            starts: [NO_TRANSFER; CHANNELS],
            resets: 0,
        }
    }
}

impl Frame {
    /// Microseconds that the frame takes, if every device answers with all
    /// the bytes that are asked for (quirk 7 of the crate header; a reset
    /// signal lasts a millisecond, `doc-verified` \[1]). The time of a device
    /// that does not answer, and the gaps between channels, are part of
    /// U-5166.
    #[must_use]
    pub fn microseconds(&self, ram: &[u8; PIF_RAM_BYTES]) -> u32 {
        const BYTE: u32 = 8 * 4;
        const STOPS_AND_WAIT: u32 = 3 + 7 + 4;
        const RESET: u32 = 1000;
        let mut time = 0;
        for (channel, start) in self.starts.into_iter().enumerate() {
            let start = usize::from(start);
            if self.resets & 1 << channel != 0 {
                time += RESET;
            } else if start < PIF_RAM_BYTES && ram[start] & marker::SKIP_FLAG == 0 {
                let length = |at: usize| u32::from(ram[at % PIF_RAM_BYTES] & marker::LENGTH);
                time += if ram[start] & marker::RESET_FLAG != 0 {
                    RESET
                } else {
                    BYTE * (length(start) + length(start + 1)) + STOPS_AND_WAIT
                };
            }
        }
        time
    }
}

pod_struct!(Frame { 1 => starts: [u8; CHANNELS], 2 => resets: u8 });

/// Parses the frame in PIF RAM. Parsing stops at the end marker, after the
/// last channel, or at the first transfer that does not fit (quirk 4).
#[must_use]
pub fn parse(ram: &[u8; PIF_RAM_BYTES]) -> Frame {
    let mut frame = Frame::default();
    let mut offset = 0;
    let mut channel = 0;
    while offset < FRAME_BYTES && channel < CHANNELS {
        match ram[offset] {
            marker::END => break,
            marker::PAD => {
                offset += 1;
                continue;
            }
            marker::SKIP => offset += 1,
            marker::RESET => {
                frame.resets |= 1 << channel;
                offset += 1;
            }
            send => {
                let length = |byte: u8| usize::from(byte & marker::LENGTH);
                let end = offset + 2 + length(send) + length(ram[offset + 1]);
                if end > FRAME_BYTES {
                    break;
                }
                frame.starts[channel] = offset as u8;
                offset = end;
            }
        }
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
/// A set reset flag resets the device, sends no command and leaves the
/// receive length alone. A transfer that became longer since the RAM was
/// parsed goes on at the start of the RAM (`doc-verified` \[4]).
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
        let start = usize::from(frame.starts[channel]);
        if start >= PIF_RAM_BYTES {
            continue;
        }
        let flags = ram[start];
        if flags & marker::SKIP_FLAG != 0 {
            continue;
        }
        if flags & marker::RESET_FLAG != 0 {
            device(channel, Request::Reset, &mut reply);
            continue;
        }
        let status = (start + 1) % PIF_RAM_BYTES;
        ram[status] &= marker::LENGTH;
        let length = usize::from(flags & marker::LENGTH);
        let wanted = usize::from(ram[status]);
        let mut sent = [0; marker::LENGTH as usize];
        for (offset, byte) in sent[..length].iter_mut().enumerate() {
            *byte = ram[(start + 2 + offset) % PIF_RAM_BYTES];
        }
        let came = match device(channel, Request::Command(&sent[..length]), &mut reply) {
            Answer::NoDevice => {
                ram[status] |= marker::NO_DEVICE;
                continue;
            }
            Answer::Silent => 0,
            Answer::Bytes(bytes) => bytes.min(wanted),
        };
        for (offset, byte) in reply[..came].iter().enumerate() {
            ram[(start + 2 + length + offset) % PIF_RAM_BYTES] = *byte;
        }
        if came < wanted {
            ram[status] |= marker::TIMEOUT;
        }
    }
}
