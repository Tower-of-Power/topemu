// SPDX-License-Identifier: MPL-2.0
//! Offline peers and reliable streams above the connector (ADR-0093 §§5–6).
use alloc::collections::VecDeque;
use core::num::NonZeroUsize;

use super::TimingError;

/// One reliable stream direction. A socket has one of these per direction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ByteStream {
    capacity: NonZeroUsize,
    bytes: VecDeque<u8>,
    closed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Read {
    Byte(u8),
    Pending,
    Eof,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WriteError {
    Full,
    Closed,
}

impl ByteStream {
    #[must_use]
    pub fn new(capacity: NonZeroUsize) -> Self {
        Self {
            capacity,
            bytes: VecDeque::new(),
            closed: false,
        }
    }

    /// # Errors
    /// A full or closed stream does not consume the byte.
    pub fn write(&mut self, byte: u8) -> Result<(), WriteError> {
        if self.closed {
            return Err(WriteError::Closed);
        }
        if self.bytes.len() == self.capacity.get() {
            return Err(WriteError::Full);
        }
        self.bytes.push_back(byte);
        Ok(())
    }

    pub fn read(&mut self) -> Read {
        let byte = self.bytes.pop_front();
        self.read_result(byte)
    }

    /// Poll the next read result without consuming data.
    #[must_use]
    pub fn peek(&self) -> Read {
        self.read_result(self.bytes.front().copied())
    }

    fn read_result(&self, byte: Option<u8>) -> Read {
        match byte {
            Some(byte) => Read::Byte(byte),
            None if self.closed => Read::Eof,
            None => Read::Pending,
        }
    }

    /// Signal EOF after the last accepted byte.
    pub fn close(&mut self) {
        self.closed = true;
    }

    /// Cold power-on preserves capacity and starts a fresh stream.
    pub fn reset(&mut self) {
        self.bytes.clear();
        self.closed = false;
    }
}

/// A script or recorded input for one outside end on the component grid.
/// Each value is one complete batch, including any status changes. The
/// caller owns the immutable transcript and its identity.
#[derive(Clone, Debug)]
pub struct Replay<'a, T> {
    events: &'a [(u64, T)],
    cursor: usize,
    cut: u64,
}

impl<'a, T> Replay<'a, T> {
    /// # Errors
    /// Rejects unordered or duplicate ticks before any input is exposed.
    pub fn new(events: &'a [(u64, T)]) -> Result<Self, TimingError> {
        for pair in events.windows(2) {
            match pair[0].0.cmp(&pair[1].0) {
                core::cmp::Ordering::Less => {}
                core::cmp::Ordering::Equal => return Err(TimingError::Duplicate),
                core::cmp::Ordering::Greater => return Err(TimingError::Backward),
            }
        }
        Ok(Self {
            events,
            cursor: 0,
            cut: 0,
        })
    }

    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        self.events.get(self.cursor).map(|event| event.0)
    }

    /// Return the batch at this cut at most once.
    ///
    /// # Errors
    /// Refuses to run backward or silently deliver a skipped event late.
    pub fn take_at(&mut self, at: u64) -> Result<Option<&'a T>, TimingError> {
        if at < self.cut {
            return Err(TimingError::Backward);
        }
        let event = match self.events.get(self.cursor) {
            Some((due, _)) if *due < at => return Err(TimingError::SkippedArrival),
            Some((due, batch)) if *due == at => {
                self.cursor += 1;
                Some(batch)
            }
            _ => None,
        };
        self.cut = at;
        Ok(event)
    }

    pub fn reset(&mut self) {
        self.cursor = 0;
        self.cut = 0;
    }
}
