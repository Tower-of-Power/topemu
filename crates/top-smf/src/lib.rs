// SPDX-License-Identifier: MPL-2.0
//! # Standard MIDI Files, formats 0 and 1
//!
//! ## Used in
//!
//! No machine yet. The first user planned is the Zeebo, whose system software plays these
//! files as music. The crate has no knowledge of any machine and makes no sound: it says
//! which event is due and when.
//!
//! ## Overview
//!
//! A file is a header chunk and one track chunk per track. A track is a list of events, each
//! after a delay in ticks. [`File::parse`] checks the chunks, [`File::track`] walks one
//! track, and [`File::sequence`] merges all tracks into playing order and turns ticks into
//! microseconds through the tempo events. Official \[1].
//!
//! Input is untrusted: every error in it is an [`Error`], never a panic. All arithmetic is
//! on integers and nothing is rounded twice, so every host gets the same times.
//!
//! ## Format map
//!
//! Numbers are big-endian. A variable-length quantity has 7 bits per byte, highest first,
//! with bit 7 set in all bytes but the last, and at most 4 bytes.
//!
//! ```text
//! MThd  u32 length (6)  u16 format  u16 tracks  u16 division
//! MTrk  u32 length      { quantity delay, event } ...
//!
//! event   80..EF  channel message; the status byte can be left out (rule 3)
//!         F0      quantity length, bytes    system exclusive, F0 not in the bytes
//!         F7      quantity length, bytes    bytes to send as they are
//!         FF      type, quantity length, bytes    meta-event
//! meta    2F      end of track
//!         51      tempo, 3 bytes, microseconds per quarter note
//! ```
//!
//! ## Behaviour and rules
//!
//! 1. **Chunks.** Chunks of another type are passed over, and a header longer than 6 bytes is
//!    accepted. Official \[1] "Chunks", "Formats 0, 1, and 2".
//! 2. **Division.** With bit 15 clear, ticks per quarter note. With bit 15 set, the high byte
//!    is minus the frame rate (24, 25, 29 or 30) and the low byte is ticks per frame.
//!    Official \[1] "Header Chunks". The value 29 names 30 drop frame, whose rate is
//!    30000/1001 frames per second.
//! 3. **Running status.** A channel message can leave out its status byte when the event
//!    before it in the track is a channel message; it then has the same status. Official
//!    \[1] "Track Chunks".
//! 4. **Tempo.** 500 000 microseconds per quarter note until the first tempo event, which is
//!    120 beats per minute. A tempo event acts on all tracks of a format 1 file. With a
//!    frame-based division it is ignored, because ticks are then fractions of a second.
//!    Official \[1] for the first two; the last is inferred.
//! 5. **Meta-events** of unknown types are returned to the caller, and a longer tempo event
//!    than expected is read by its first 3 bytes. Official \[1] "Meta-Events".
//! 6. **Events of different tracks at the same tick** come in track order (project
//!    contract). \[1] does not give an order.
//! 7. **End of track.** Bytes after the end-of-track event are ignored. A track whose chunk
//!    ends without the event ends there (project contract; \[1] requires the event).
//! 8. **Refused** (project contract): format 2, whose tracks are separate songs, and any
//!    other format; a division of 0; fewer tracks than the header says; a format 0 file
//!    that does not declare one track. Tracks after the declared number are ignored.
//!
//! ## Known unknowns
//!
//! - Which of these choices the players of real machines share is not known.
//! - A sequence in progress cannot be saved yet; the machine that plays one adds that.
//!
//! ## References
//!
//! - \[1] MIDI Manufacturers Association, *Standard MIDI Files 1.0*, in *The Complete MIDI
//!   1.0 Detailed Specification*, document version 96.1, third edition.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod sequence;
mod track;

pub use sequence::{Sequence, Timed};
pub use track::{Event, Message, Track};

/// Why a file was refused, or why a track stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The file does not start with a header chunk of at least 6 bytes.
    Header,
    /// A format other than 0 and 1, or a format 0 file that does not declare one track.
    Format,
    /// A division of 0, or a frame rate the specification does not list.
    Division,
    /// A chunk, a quantity or an event continues past the end of what holds it.
    Truncated,
    /// Fewer track chunks than the header declares.
    MissingTrack,
    /// A variable-length quantity of more than 4 bytes.
    Quantity,
    /// A data byte where no running status applies.
    MissingStatus,
    /// A status byte that a file cannot hold, or one inside a channel message.
    Status,
    /// A meta-event type above 127, or a tempo event of less than 3 bytes.
    Meta,
}

/// What a tick is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Division {
    /// Ticks per quarter note, 1 to 32767.
    QuarterNote(u16),
    /// Frame-based time.
    Frames {
        /// 24, 25, 29 (30 drop frame) or 30.
        rate: u8,
        /// Ticks per frame, 1 to 255.
        ticks: u8,
    },
}

impl Division {
    const fn from_word(word: u16) -> Result<Self, Error> {
        let [high, low] = word.to_be_bytes();
        if high & 0x80 == 0 {
            return if word == 0 {
                Err(Error::Division)
            } else {
                Ok(Self::QuarterNote(word))
            };
        }
        let rate = high.wrapping_neg();
        if low == 0 || !matches!(rate, 24 | 25 | 29 | 30) {
            return Err(Error::Division);
        }
        Ok(Self::Frames { rate, ticks: low })
    }
}

/// A checked file. It borrows the bytes.
#[derive(Clone, Copy, Debug)]
pub struct File<'a> {
    division: Division,
    tracks: u16,
    /// Everything after the header chunk.
    chunks: &'a [u8],
}

/// Split the first `count` bytes off `bytes`.
fn take<'a>(bytes: &mut &'a [u8], count: usize) -> Result<&'a [u8], Error> {
    let (head, tail) = bytes.split_at_checked(count).ok_or(Error::Truncated)?;
    *bytes = tail;
    Ok(head)
}

/// Split one byte off `bytes`.
fn take_byte(bytes: &mut &[u8]) -> Result<u8, Error> {
    Ok(take(bytes, 1)?[0])
}

/// Split one chunk off `bytes`: its type and its content.
fn take_chunk<'a>(bytes: &mut &'a [u8]) -> Result<(&'a [u8], &'a [u8]), Error> {
    let kind = take(bytes, 4)?;
    let length = take(bytes, 4)?;
    let length = u32::from_be_bytes([length[0], length[1], length[2], length[3]]);
    let length = usize::try_from(length).map_err(|_| Error::Truncated)?;
    Ok((kind, take(bytes, length)?))
}

/// The contents of the track chunks in `bytes`, up to the first chunk that is cut off.
fn track_chunks(mut bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    core::iter::from_fn(move || take_chunk(&mut bytes).ok())
        .filter(|(kind, _)| *kind == b"MTrk")
        .map(|(_, content)| content)
}

impl<'a> File<'a> {
    /// Check the header and that every declared track is there. The events are checked when
    /// they are read.
    ///
    /// # Errors
    ///
    /// See [`Error`].
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        let mut chunks = bytes;
        let (kind, header) = take_chunk(&mut chunks).map_err(|_| Error::Header)?;
        if kind != b"MThd" || header.len() < 6 {
            return Err(Error::Header);
        }
        let word = |at: usize| u16::from_be_bytes([header[at], header[at + 1]]);
        let (format, tracks) = (word(0), word(2));
        if format > 1 || (format == 0 && tracks != 1) {
            return Err(Error::Format);
        }
        let division = Division::from_word(word(4))?;
        let mut rest = chunks;
        let mut found = 0;
        while found < tracks {
            if rest.is_empty() {
                return Err(Error::MissingTrack);
            }
            if take_chunk(&mut rest)?.0 == b"MTrk" {
                found += 1;
            }
        }
        Ok(Self {
            division,
            tracks,
            chunks,
        })
    }

    /// What a tick is.
    #[must_use]
    pub const fn division(&self) -> Division {
        self.division
    }

    /// The number of tracks. Format 1 files can declare none.
    #[must_use]
    pub const fn tracks(&self) -> u16 {
        self.tracks
    }

    /// The events of track `index`, from 0.
    #[must_use]
    pub fn track(&self, index: u16) -> Option<Track<'a>> {
        self.all_tracks().nth(usize::from(index))
    }

    /// The events of all tracks in playing order, from the start.
    #[must_use]
    pub fn sequence(&self) -> Sequence<'a> {
        Sequence::new(self.division, self.all_tracks())
    }

    fn all_tracks(&self) -> impl Iterator<Item = Track<'a>> + use<'a> {
        track_chunks(self.chunks)
            .take(usize::from(self.tracks))
            .map(Track::new)
    }
}

#[cfg(test)]
mod tests;
