// SPDX-License-Identifier: MPL-2.0
//! The informative parts of a movie: anchors, keyframes and counters
//! (ADR-0042 §2.7, §2.8).
//!
//! ```text
//! anchors   := list(anchor)
//! anchor    := turns:u64 records:u64 (0 | 1 saved:u64) seats:list(mark)
//! mark      := 0 | 1 edge:u64 state:u64 (0 | 1 video:u64 audio:u64)
//! keyframes := list(turns:u64 records:u64 file:bytes)
//! counters  := rerecords:u64 lag:list(0 | 1 count:u64)
//! ```

use alloc::vec::Vec;

use crate::{
    Position,
    wire::{FileError, Reader, put_bytes, put_len, put_option},
};

/// The state hashes of every seat at one position.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Anchor {
    pub at: Position,
    /// XXH64 of the bytes of a state file saved here. It ties that file to
    /// this timeline.
    pub saved: Option<u64>,
    /// One entry per seat of the bench, `None` for a removed one.
    pub seats: Vec<Option<Mark>>,
}

/// One seat at an anchor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mark {
    /// The seat's cut on its own grid.
    pub edge: u64,
    /// The state hash (ADR-0003 §7).
    pub state: u64,
    /// What the seat's last complete field gave.
    pub output: Option<OutputDigests>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OutputDigests {
    pub video: u64,
    pub audio: u64,
}

impl Mark {
    /// Equal cut and state, and equal outputs when both sides have them.
    pub(crate) fn matches(&self, other: &Self) -> bool {
        let outputs = match (self.output, other.output) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        };
        (self.edge, self.state) == (other.edge, other.state) && outputs
    }
}

/// A cache for seeking. After loading one, the state hashes must equal the
/// anchor of the same position, or the player discards it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Keyframe {
    pub at: Position,
    /// A complete bench file. It stays encoded: one that this build cannot
    /// read makes a seek slower and nothing else.
    pub file: Vec<u8>,
}

/// How the movie was made. None of it is evidence.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Counters {
    /// How often recording went on from an earlier position.
    pub rerecords: u64,
    /// Per seat, the turns in which the guest did not read its controllers.
    /// `None` for a seat that cannot tell.
    pub lag: Vec<Option<u64>>,
}

pub(crate) fn put_anchors(out: &mut Vec<u8>, anchors: &[Anchor]) {
    put_len(out, anchors.len());
    for anchor in anchors {
        put_position(out, anchor.at);
        put_option(out, anchor.saved);
        put_len(out, anchor.seats.len());
        for mark in &anchor.seats {
            out.push(u8::from(mark.is_some()));
            if let Some(mark) = mark {
                out.extend(mark.edge.to_be_bytes());
                out.extend(mark.state.to_be_bytes());
                out.push(u8::from(mark.output.is_some()));
                if let Some(output) = mark.output {
                    out.extend(output.video.to_be_bytes());
                    out.extend(output.audio.to_be_bytes());
                }
            }
        }
    }
}

pub(crate) fn read_anchors(from: &mut Reader<'_>) -> Result<Vec<Anchor>, FileError> {
    from.list(|from| {
        Ok(Anchor {
            at: read_position(from)?,
            saved: from.option(Reader::u64)?,
            seats: from.list(|from| from.option(read_mark))?,
        })
    })
}

fn read_mark(from: &mut Reader<'_>) -> Result<Mark, FileError> {
    Ok(Mark {
        edge: from.u64()?,
        state: from.u64()?,
        output: from.option(|from| {
            Ok(OutputDigests {
                video: from.u64()?,
                audio: from.u64()?,
            })
        })?,
    })
}

pub(crate) fn put_keyframes(out: &mut Vec<u8>, keyframes: &[Keyframe]) {
    put_len(out, keyframes.len());
    for keyframe in keyframes {
        put_position(out, keyframe.at);
        put_bytes(out, &keyframe.file);
    }
}

pub(crate) fn read_keyframes(from: &mut Reader<'_>) -> Result<Vec<Keyframe>, FileError> {
    from.list(|from| {
        Ok(Keyframe {
            at: read_position(from)?,
            file: from.bytes()?.to_vec(),
        })
    })
}

pub(crate) fn put_counters(out: &mut Vec<u8>, counters: &Counters) {
    out.extend(counters.rerecords.to_be_bytes());
    put_len(out, counters.lag.len());
    for &count in &counters.lag {
        put_option(out, count);
    }
}

pub(crate) fn read_counters(from: &mut Reader<'_>) -> Result<Counters, FileError> {
    Ok(Counters {
        rerecords: from.u64()?,
        lag: from.list(|from| from.option(Reader::u64))?,
    })
}

fn put_position(out: &mut Vec<u8>, at: Position) {
    out.extend(at.turns.to_be_bytes());
    out.extend(at.records.to_be_bytes());
}

fn read_position(from: &mut Reader<'_>) -> Result<Position, FileError> {
    Ok(Position {
        turns: from.u64()?,
        records: from.u64()?,
    })
}
