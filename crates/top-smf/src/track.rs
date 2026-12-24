// SPDX-License-Identifier: MPL-2.0
//! The events of one track.

use crate::{Error, take, take_byte};

/// Meta-event type of the end of a track.
const END_OF_TRACK: u8 = 0x2F;
/// Meta-event type of a tempo change.
const TEMPO: u8 = 0x51;

/// What an event holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Message<'a> {
    /// A channel message with its status byte (`0x80` to `0xEF`). The second data byte is 0
    /// for program change and channel pressure, which have only one.
    Channel { status: u8, data: [u8; 2] },
    /// A system exclusive message, without the `F0` that starts it.
    Exclusive(&'a [u8]),
    /// Bytes to send as they are.
    Escape(&'a [u8]),
    /// A tempo change, in microseconds per quarter note.
    Tempo(u32),
    /// Any other meta-event.
    Meta { kind: u8, data: &'a [u8] },
}

/// One event of a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event<'a> {
    /// Ticks after the event before it.
    pub delay: u32,
    pub message: Message<'a>,
}

/// Iterator over the events of one track. It ends at the end-of-track event, which it does
/// not return, and after the first error.
#[derive(Clone, Debug)]
pub struct Track<'a> {
    rest: &'a [u8],
    /// Status of the event before, when that was a channel message.
    running: Option<u8>,
}

/// Split a variable-length quantity off `bytes`.
fn quantity(bytes: &mut &[u8]) -> Result<u32, Error> {
    let mut value = 0;
    for _ in 0..4 {
        let byte = take_byte(bytes)?;
        value = value << 7 | u32::from(byte & 0x7F);
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(Error::Quantity)
}

/// Split a length and that many bytes off `bytes`.
fn counted<'a>(bytes: &mut &'a [u8]) -> Result<&'a [u8], Error> {
    let length = usize::try_from(quantity(bytes)?).map_err(|_| Error::Truncated)?;
    take(bytes, length)
}

impl<'a> Track<'a> {
    pub(crate) const fn new(content: &'a [u8]) -> Self {
        Self {
            rest: content,
            running: None,
        }
    }

    /// The next event, or `None` for the end-of-track event.
    fn read(&mut self) -> Result<Option<Event<'a>>, Error> {
        let delay = quantity(&mut self.rest)?;
        let first = take_byte(&mut self.rest)?;
        let running = self.running.take();
        let message = match first {
            0x00..=0x7F => self.channel(running.ok_or(Error::MissingStatus)?, first)?,
            0x80..=0xEF => {
                let data = take_byte(&mut self.rest)?;
                self.channel(first, data)?
            }
            0xF0 => Message::Exclusive(counted(&mut self.rest)?),
            0xF7 => Message::Escape(counted(&mut self.rest)?),
            0xFF => {
                let kind = take_byte(&mut self.rest)?;
                let data = counted(&mut self.rest)?;
                match (kind, data) {
                    (0x80.., _) => return Err(Error::Meta),
                    (END_OF_TRACK, _) => return Ok(None),
                    (TEMPO, [a, b, c, ..]) => Message::Tempo(u32::from_be_bytes([0, *a, *b, *c])),
                    (TEMPO, _) => return Err(Error::Meta),
                    _ => Message::Meta { kind, data },
                }
            }
            _ => return Err(Error::Status),
        };
        Ok(Some(Event { delay, message }))
    }

    /// The rest of a channel message whose first data byte is `first`.
    fn channel(&mut self, status: u8, first: u8) -> Result<Message<'a>, Error> {
        // Program change and channel pressure have one data byte.
        let second = if matches!(status >> 4, 0xC | 0xD) {
            0
        } else {
            take_byte(&mut self.rest)?
        };
        if (first | second) & 0x80 != 0 {
            return Err(Error::Status);
        }
        self.running = Some(status);
        Ok(Message::Channel {
            status,
            data: [first, second],
        })
    }
}

impl<'a> Iterator for Track<'a> {
    type Item = Result<Event<'a>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        let event = self.read().transpose();
        if !matches!(event, Some(Ok(_))) {
            self.rest = &[];
        }
        event
    }
}
