// SPDX-License-Identifier: MPL-2.0
//! Borrow only the live parts of the CD buffers. The controller stores one
//! sector and models the other slots by their pickup times (quirks 40–42).

use super::{Cd, Event, Transfer};

/// Sector awaiting transfer or being drained, from the next unread byte.
pub struct SectorPeek<'a> {
    /// Byte offset from the sector header, after the sync field.
    pub offset: u16,
    pub bytes: &'a [u8],
}

/// Playback position, also during the initial seek and a pause.
pub struct AudioPeek {
    pub first: u32,
    pub end: u32,
    pub frame: u32,
    pub loaded: bool,
    pub paused: bool,
    pub repeat: bool,
}

/// Command latches, transfer cursors and drive position. Frames are absolute.
pub struct CdPeek<'a> {
    pub enables: u8,
    pub pending_command: Option<u8>,
    pub parameters: &'a [u8],
    pub active_command: u8,
    pub active_parameters: [u8; 8],
    pub answer_at: Option<u64>,
    /// Unread bytes in order, split at the wrap of the packet ring.
    pub answers: [&'a [u8]; 2],
    pub drive_command: u8,
    pub frame: u32,
    pub last_frame: u32,
    pub sector: Option<SectorPeek<'a>>,
    pub pickup: u32,
    pub pickup_at: u64,
    pub place: u32,
    pub seek_arrival: Option<u64>,
    pub audio: Option<AudioPeek>,
}

impl Cd {
    /// No command, media read, packet acknowledgement or transfer is issued.
    #[must_use]
    pub fn inspect(&self) -> CdPeek<'_> {
        let tail = &self.queue[usize::from(self.head)..];
        let waiting = usize::from(self.waiting);
        let first = waiting.min(tail.len());
        let play = &self.play;
        CdPeek {
            enables: self.enables,
            pending_command: self.pending.then_some(self.command),
            parameters: &self.parameters[..usize::from(self.parameter_count)],
            active_command: self.active,
            active_parameters: self.active_parameters,
            answer_at: self.answer_at,
            answers: [&tail[..first], &self.queue[..waiting - first]],
            drive_command: self.drive_command,
            frame: self.frame,
            last_frame: self.last_frame,
            sector: (self.transfer != Transfer::None).then(|| SectorPeek {
                offset: self.offset,
                bytes: &self.sector[usize::from(self.offset)..usize::from(self.end)],
            }),
            pickup: self.pickup,
            pickup_at: self.pickup_at,
            place: self.place,
            seek_arrival: self.event_at.filter(|_| self.event == Event::Arrive),
            audio: (play.plays() || play.paused()).then(|| AudioPeek {
                first: play.first,
                end: play.end,
                frame: play.frame,
                loaded: play.loaded,
                paused: play.paused(),
                repeat: play.repeat,
            }),
        }
    }
}
