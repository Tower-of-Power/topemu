// SPDX-License-Identifier: MPL-2.0
//! Specialist ports for the cabinet fixtures. See the parent module for
//! wiring, evidence and confidence. Callers advance each device explicitly.

use super::CabinetError;

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct Touch {
    pub x: u16,
    pub y: u16,
    pub down: bool,
    pub charge: bool,
}

#[derive(Clone, Default)]
pub struct TouchPort {
    previous: [bool; 2],
    pending: [u8; 9],
    cursor: usize,
    end: usize,
}

impl TouchPort {
    pub(super) fn valid(&self) -> bool {
        if self.cursor > self.end {
            return false;
        }
        let Some(packet) = self.pending.get(..self.end) else {
            return false;
        };
        let shape = match packet {
            [] | [0xaa, 0x39, 0, _] => true,
            [0xaa, 0x10, ..] => self.end == 9,
            _ => false,
        };
        shape && packet.iter().copied().fold(0u8, u8::wrapping_add) == 0
    }

    #[cfg(test)]
    pub(super) fn invalidate(&mut self) {
        self.end = self.pending.len() + 1;
    }

    /// # Errors
    /// Only SCIF status poll 39 is supported. Preserve an unread packet.
    pub fn write(&mut self, command: u8) -> Result<(), CabinetError> {
        if command != 0x39 {
            return Err(CabinetError::InvalidInput);
        }
        self.queue(&[0xaa, 0x39, 0])
    }

    /// # Errors
    /// Rejects axes outside 10 bits and backpressure without losing an edge.
    pub fn sample(&mut self, points: [Touch; 2]) -> Result<(), CabinetError> {
        let mut frame = [0; 8];
        frame[..2].copy_from_slice(&[0xaa, 0x10]);
        for (index, point) in points.iter().enumerate() {
            if point.x > 1023 || point.y > 1023 {
                return Err(CabinetError::InvalidInput);
            }
            let contact = match (self.previous[index], point.down) {
                (_, false) => 0,
                (false, true) => 0x70,
                (true, true) => 0x30,
            };
            let axes = (u32::from(point.y) << 10) | u32::from(point.x);
            let [_, high, middle, low] = axes.to_be_bytes();
            let start = 2 + 3 * index;
            frame[start..start + 3].copy_from_slice(&[
                high | contact | (u8::from(point.charge) << 7),
                middle,
                low,
            ]);
        }
        self.queue(&frame)?;
        self.previous = points.map(|p| p.down);
        Ok(())
    }

    fn queue(&mut self, bytes: &[u8]) -> Result<(), CabinetError> {
        if self.cursor != self.end {
            return Err(CabinetError::Busy);
        }
        self.pending[..bytes.len()].copy_from_slice(bytes);
        self.pending[bytes.len()] = bytes.iter().copied().fold(0u8, u8::wrapping_sub);
        self.cursor = 0;
        self.end = bytes.len() + 1;
        Ok(())
    }

    pub fn read(&mut self) -> Option<u8> {
        if self.cursor == self.end {
            return None;
        }
        self.cursor += 1;
        Some(self.pending[self.cursor - 1])
    }
}

pub const TRACK_BYTES: usize = 69;
type Track = [u8; TRACK_BYTES];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CardPosition {
    Empty,
    Shutter,
    Captured,
    Ejected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CardCommand {
    Capture,
    Read(usize),
    Write(usize, Track),
    Eject,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CardReply {
    Position(CardPosition),
    Track(Track),
}

#[derive(Clone)]
pub struct CardReader {
    position: CardPosition,
    media: [Track; 3],
    pending: Option<CardCommand>,
    reply: Option<CardReply>,
}

impl Default for CardReader {
    fn default() -> Self {
        Self {
            position: CardPosition::Empty,
            media: [[0; TRACK_BYTES]; 3],
            pending: None,
            reply: None,
        }
    }
}

impl CardReader {
    fn accepts(&self, command: CardCommand) -> bool {
        match command {
            CardCommand::Capture => self.position == CardPosition::Shutter,
            CardCommand::Eject => self.position == CardPosition::Captured,
            CardCommand::Read(index) | CardCommand::Write(index, _) => {
                self.position == CardPosition::Captured && index < self.media.len()
            }
        }
    }

    pub(super) fn valid(&self) -> bool {
        match (self.pending, self.reply) {
            (Some(command), None) => self.accepts(command),
            (None, Some(CardReply::Position(position))) => self.position == position,
            (None, Some(CardReply::Track(_))) => self.position == CardPosition::Captured,
            (None, None) => true,
            (Some(_), Some(_)) => false,
        }
    }

    #[must_use]
    pub const fn position(&self) -> CardPosition {
        self.position
    }

    /// # Errors
    /// A card at the shutter or inside the reader blocks insertion.
    pub fn insert(&mut self, tracks: [Track; 3]) -> Result<(), CabinetError> {
        if self.position != CardPosition::Empty {
            return Err(CabinetError::Busy);
        }
        self.media = tracks;
        self.position = CardPosition::Shutter;
        Ok(())
    }

    /// # Errors
    /// Only exposed media with no outstanding operation may be removed.
    pub fn remove(&mut self) -> Result<[Track; 3], CabinetError> {
        if self.pending.is_some()
            || self.reply.is_some()
            || !matches!(self.position, CardPosition::Shutter | CardPosition::Ejected)
        {
            return Err(CabinetError::Busy);
        }
        self.position = CardPosition::Empty;
        Ok(core::mem::replace(&mut self.media, [[0; TRACK_BYTES]; 3]))
    }

    /// Acknowledge now. The mechanical cut commits a write later.
    ///
    /// # Errors
    /// Rejects busy transport, invalid track indices or impossible motion.
    pub fn command(&mut self, command: CardCommand) -> Result<u8, CabinetError> {
        if self.pending.is_some() || self.reply.is_some() {
            return Err(CabinetError::Busy);
        }
        if !self.accepts(command) {
            return Err(CabinetError::InvalidInput);
        }
        self.pending = Some(command);
        Ok(0x06)
    }

    /// # Errors
    /// No mechanical operation is outstanding.
    pub fn complete(&mut self) -> Result<(), CabinetError> {
        match self.pending.take().ok_or(CabinetError::Idle)? {
            CardCommand::Capture => self.position = CardPosition::Captured,
            CardCommand::Eject => self.position = CardPosition::Ejected,
            CardCommand::Write(index, track) => self.media[index] = track,
            CardCommand::Read(index) => {
                self.reply = Some(CardReply::Track(self.media[index]));
                return Ok(());
            }
        }
        self.reply = Some(CardReply::Position(self.position));
        Ok(())
    }

    /// # Errors
    /// Reports busy until completion and idle after the response is consumed.
    pub fn enquire(&mut self) -> Result<CardReply, CabinetError> {
        if self.pending.is_some() {
            return Err(CabinetError::Busy);
        }
        self.reply.take().ok_or(CabinetError::Idle)
    }

    pub(super) fn reset(&mut self) {
        self.pending = None;
        self.reply = None;
    }
}

#[derive(Clone, Default)]
pub struct DriveBoard {
    command: Option<i16>,
    encoder: u16,
}

impl DriveBoard {
    /// # Errors
    /// A previous motor command awaits an encoder sample.
    pub fn send(&mut self, force: i16) -> Result<(), CabinetError> {
        if self.command.is_some() {
            return Err(CabinetError::Busy);
        }
        self.command = Some(force);
        Ok(())
    }

    /// Apply a fixture load and return the commanded force and encoder position.
    ///
    /// # Errors
    /// Requires an outstanding command on the separate drive path.
    pub fn sample(&mut self, delta: i16) -> Result<(i16, u16), CabinetError> {
        let force = self.command.take().ok_or(CabinetError::Idle)?;
        self.encoder = self.encoder.wrapping_add_signed(delta);
        Ok((force, self.encoder))
    }
}

/// A latched Maple keyboard report, independent of the JVS matrix.
#[derive(Clone, Default)]
pub struct Keyboard {
    report: Option<[u8; 8]>,
}

impl Keyboard {
    /// # Errors
    /// Rejects overwriting a report still in flight.
    pub fn latch(&mut self, modifiers: u8, leds: u8, keys: [u8; 6]) -> Result<(), CabinetError> {
        if self.report.is_some() {
            return Err(CabinetError::Busy);
        }
        let mut bytes = [0; 8];
        bytes[..2].copy_from_slice(&[modifiers, leds]);
        bytes[2..].copy_from_slice(&keys);
        self.report = Some(bytes);
        Ok(())
    }

    pub fn read(&mut self) -> Option<[u8; 8]> {
        self.report.take()
    }
}

#[derive(Clone)]
pub struct Hopper {
    dual: bool,
    stock: [u16; 2],
    pulse: [bool; 2],
}

impl Hopper {
    pub(super) fn valid(&self, dual: bool) -> bool {
        self.dual == dual && (dual || (self.stock[1] == 0 && !self.pulse[1]))
    }

    pub(super) const fn new(dual: bool) -> Self {
        Self {
            dual,
            stock: [0; 2],
            pulse: [false; 2],
        }
    }

    /// # Errors
    /// Rejects stock for a missing second hopper.
    pub fn load(&mut self, stock: [u16; 2]) -> Result<(), CabinetError> {
        if !self.dual && stock[1] != 0 {
            return Err(CabinetError::InvalidInput);
        }
        self.stock = stock;
        Ok(())
    }

    #[must_use]
    pub const fn stock(&self) -> [u16; 2] {
        self.stock
    }

    pub(super) fn step(&mut self, signals: u8) -> [bool; 2] {
        for (index, level) in self.pulse.iter_mut().enumerate() {
            *level = !*level && self.stock[index] != 0 && signals & (0x80 >> index) != 0;
            if *level {
                self.stock[index] -= 1;
            }
        }
        self.pulse
    }

    pub(super) fn reset(&mut self) {
        self.pulse = [false; 2];
    }
}
