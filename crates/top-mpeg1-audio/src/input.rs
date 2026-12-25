// SPDX-License-Identifier: MPL-2.0
//! The coded bytes that wait for a decoder, and the search for frames in them (crate header,
//! quirk 6).

use crate::Step;
use crate::header::HEADER_BYTES;
use top_state::pod_struct;

/// Bytes a decoder can hold.
pub const CODED_BYTES: usize = 4096;

/// What the search needs to know about a frame header.
pub(crate) trait FrameHeader: Copy {
    fn from_word(word: u32) -> Option<Self>;
    /// Bytes of the whole frame, header included.
    fn length(self) -> usize;
    /// The bits that stay the same in all frames of a stream. Never zero.
    fn key(self) -> u32;
}

#[derive(Clone, Copy)]
pub(crate) struct Input {
    pub(crate) coded: [u8; CODED_BYTES],
    pub(crate) fill: u32,
    /// Offset of the first buffered byte from the start of the stream.
    pub(crate) offset: u64,
    /// [`FrameHeader::key`] of the stream being followed, or 0 while searching.
    pub(crate) key: u32,
}

pod_struct!(Input {
    1 => coded: [u8; CODED_BYTES],
    2 => fill: u32,
    3 => offset: u64,
    4 => key: u32,
});

impl Input {
    pub(crate) const EMPTY: Self = Self {
        coded: [0; CODED_BYTES],
        fill: 0,
        offset: 0,
        key: 0,
    };

    /// Buffers as much of `data` as fits and returns that length.
    pub(crate) fn push(&mut self, data: &[u8]) -> usize {
        let fill = self.buffered();
        let count = data.len().min(CODED_BYTES - fill);
        self.coded[fill..fill + count].copy_from_slice(&data[..count]);
        self.set_fill(fill + count);
        count
    }

    pub(crate) fn buffered(&self) -> usize {
        (self.fill as usize).min(CODED_BYTES)
    }

    fn set_fill(&mut self, fill: usize) {
        self.fill = u32::try_from(fill).unwrap_or(0);
    }

    pub(crate) fn consume(&mut self, count: usize) {
        let fill = self.buffered();
        self.coded.copy_within(count..fill, 0);
        self.set_fill(fill - count);
        self.offset += count as u64;
    }

    /// The header at a buffered position, if the bytes there are one.
    fn header_at<H: FrameHeader>(&self, at: usize) -> Option<H> {
        let bytes = self.coded[at..self.buffered()].first_chunk()?;
        H::from_word(u32::from_be_bytes(*bytes))
    }

    /// The header of the complete frame that stands first in the buffer, or what the decoder
    /// has to report when there is none.
    pub(crate) fn frame<H: FrameHeader, Info>(&mut self) -> Result<H, Step<Info>> {
        let fill = self.buffered();
        if fill < HEADER_BYTES {
            return Err(Step::NeedInput);
        }
        let Some(header) = self.header_at::<H>(0) else {
            return Err(self.search());
        };
        let length = header.length();
        if self.key != header.key() {
            self.key = 0;
            if fill < length + HEADER_BYTES {
                return Err(Step::NeedInput);
            }
            if self.header_at(length).map(H::key) != Some(header.key()) {
                return Err(self.search());
            }
            self.key = header.key();
        }
        if fill < length {
            return Err(Step::NeedInput);
        }
        Ok(header)
    }

    /// The bytes of a frame that [`Self::frame`] found, without its header.
    pub(crate) fn body(&self, length: usize) -> &[u8] {
        &self.coded[HEADER_BYTES..length]
    }

    /// Drops the first byte and all after it that cannot start a header.
    fn search<Info>(&mut self) -> Step<Info> {
        self.key = 0;
        let coded = &self.coded[..self.buffered()];
        let may_start = |at: usize| {
            coded[at] == 0xff && coded.get(at + 1).is_none_or(|next| next & 0xf0 == 0xf0)
        };
        let bytes = (1..coded.len())
            .find(|&at| may_start(at))
            .unwrap_or(coded.len());
        let stream_offset = self.offset;
        self.consume(bytes);
        Step::Skipped {
            stream_offset,
            bytes,
        }
    }
}
