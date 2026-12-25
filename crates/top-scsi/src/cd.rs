// SPDX-License-Identifier: MPL-2.0
//! Replies of a CD drive.

use alloc::vec::Vec;

use crate::position::field;

/// Track number that stands for the lead-out.
pub const LEAD_OUT: u8 = 0xAA;

/// One track's INDEX 01 and TOC flags, as a block address.
#[derive(Clone, Copy, Debug)]
pub struct Track {
    pub lba: u32,
    pub adr: u8,
    pub control: u8,
}

impl Track {
    /// Whether the track holds data.
    #[must_use]
    pub const fn data(self) -> bool {
        self.control & 4 != 0
    }

    /// ADR in the high and CONTROL in the low four bits.
    #[must_use]
    pub const fn adr_control(self) -> u8 {
        (self.adr << 4) | self.control
    }
}

/// Writes the 16-bit length field at `offset`, which counts the reply without
/// its first `excluded` bytes.
///
/// # Panics
/// Panics if the reply does not contain the field and the excluded bytes.
pub fn set_length(reply: &mut [u8], offset: usize, excluded: usize) {
    let length = u16::try_from(reply.len() - excluded).unwrap_or_default();
    reply[offset..offset + 2].copy_from_slice(&length.to_be_bytes());
}

/// READ TOC from track `start` to the lead-out. `None` when the start is
/// behind the last track or a track is missing. The drive checks the command
/// block and cuts the reply to the allocation length.
#[must_use]
pub fn toc(
    start: u8,
    last: u8,
    track: impl Fn(u8) -> Option<Track>,
    lead_out: u32,
    as_msf: bool,
) -> Option<Vec<u8>> {
    let start = start.max(1);
    if start > last && start != LEAD_OUT {
        return None;
    }
    let mut bytes = Vec::from([0, 0, 1, last]);
    for number in start..=last {
        let track = track(number)?;
        bytes.extend_from_slice(&[0, track.adr_control(), number, 0]);
        bytes.extend_from_slice(&field(track.lba, as_msf));
    }
    let flags = track(last).map_or(0x10, Track::adr_control);
    bytes.extend_from_slice(&[0, flags, LEAD_OUT, 0]);
    bytes.extend_from_slice(&field(lead_out, as_msf));
    set_length(&mut bytes, 0, 2);
    Some(bytes)
}

/// READ SUBCHANNEL: the header with the audio status, and `data`.
#[must_use]
pub fn subchannel(audio_status: u8, data: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::from([0, audio_status, 0, 0]);
    bytes.extend_from_slice(data);
    set_length(&mut bytes, 2, 4);
    bytes
}

/// Subchannel data for the current position, format 1. Format 0 has the same
/// layout with 32 bytes of identification fields behind it. `adr_control` has
/// ADR in the high four bits; a raw Q channel has them the other way round.
#[must_use]
pub fn current_position(
    format: u8,
    [adr_control, track, index]: [u8; 3],
    absolute: [u8; 4],
    relative: [u8; 4],
) -> [u8; 12] {
    let mut bytes = [0; 12];
    bytes[..4].copy_from_slice(&[format, adr_control, track, index]);
    bytes[4..8].copy_from_slice(&absolute);
    bytes[8..].copy_from_slice(&relative);
    bytes
}

/// READ HEADER: the mode of a data block and its position field.
#[must_use]
pub fn header(mode: u8, position: [u8; 4]) -> [u8; 8] {
    let mut bytes = [0; 8];
    bytes[0] = mode;
    bytes[4..].copy_from_slice(&position);
    bytes
}

/// READ CAPACITY: the address of the last block, which is one less than the
/// number of blocks, and the block length.
#[must_use]
pub fn capacity(last: u32, block_length: u32) -> [u8; 8] {
    let mut bytes = [0; 8];
    bytes[..4].copy_from_slice(&last.to_be_bytes());
    bytes[4..].copy_from_slice(&block_length.to_be_bytes());
    bytes
}
