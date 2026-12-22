// SPDX-License-Identifier: MPL-2.0
//! A7800 movie event codec v1 (ADR-0038). Acceptance cuts preserve queued
//! input in checkpoints and submission order independently of effect edges.

use alloc::vec::Vec;
use top_core::{SubmitError, Time};
use top_host_api::{GunInput, HostEventKind, StateContext, StateError, TrackballInput};
use top_time::A7800Timebase;

use super::{A7800Session, FRAME_CUT};

const MAGIC: [u8; 8] = [b'A', b'7', b'8', b'0', b'M', 1, FRAME_CUT, 0];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MovieEvent {
    pub accepted_at: Time,
    pub at: Time,
    pub ordinal: u64,
    pub event: HostEventKind,
}

#[derive(Clone, Debug)]
pub struct A7800Movie {
    pub(super) identity: [u8; 32],
    pub(super) start: Vec<u8>,
    pub(super) start_cut: Time,
    events: Vec<MovieEvent>,
}

impl A7800Movie {
    #[must_use]
    pub fn entries(&self) -> &[MovieEvent] {
        &self.events
    }

    #[must_use]
    pub const fn frame_cut(&self) -> u8 {
        FRAME_CUT
    }

    pub(super) fn record(&mut self, accepted_at: Time, at: Time, event: HostEventKind) {
        self.events.push(MovieEvent {
            accepted_at,
            at,
            ordinal: self.events.len() as u64,
            event,
        });
    }

    /// # Errors
    /// Refuses a mismatched start identity or unsupported input.
    pub fn restore_start(&self, session: &mut A7800Session) -> Result<(), StateError> {
        if self.identity != session.replay_identity() {
            return Err(StateError::Incompatible);
        }
        // The start state may hold other controllers than this session does,
        // so the board checks each sample against its jacks as it replays.
        for entry in &self.events {
            super::input::board_input(&entry.event).map_err(|_| StateError::Unsupported)?;
            if self.start_cut.edge > entry.accepted_at.edge {
                return Err(StateError::Invalid);
            }
        }
        session.load_bytes_at(StateContext::File, &self.start, Some(self.start_cut))
    }

    /// Submit the recorded input accepted at the current cut. Callers must
    /// visit every acceptance cut, in order.
    ///
    /// # Errors
    /// Refuses a foreign session, skipped acceptance cut or invalid input.
    pub fn replay_due(
        &self,
        session: &mut A7800Session,
        cursor: &mut usize,
    ) -> Result<(), SubmitError> {
        if self.identity != session.replay_identity()
            || *cursor > self.events.len()
            || session.movie.is_some()
        {
            return Err(SubmitError::Invalid);
        }
        while let Some(entry) = self.events.get(*cursor) {
            let now = session.cut().edge;
            if entry.accepted_at.edge > now {
                break;
            }
            if entry.accepted_at.edge < now {
                return Err(SubmitError::Past);
            }
            session.submit_input(entry.at, entry.event.clone())?;
            *cursor += 1;
        }
        Ok(())
    }

    /// # Errors
    /// Refuses a movie whose File checkpoint exceeds the wire size.
    pub fn encode(&self) -> Result<Vec<u8>, StateError> {
        let mut bytes = MAGIC.to_vec();
        bytes.extend(self.identity);
        bytes.extend(self.start_cut.edge.to_le_bytes());
        bytes.extend(
            u32::try_from(self.start.len())
                .map_err(|_| StateError::Invalid)?
                .to_le_bytes(),
        );
        bytes.extend(&self.start);
        for entry in &self.events {
            bytes.extend(entry.accepted_at.edge.to_le_bytes());
            bytes.extend(entry.at.edge.to_le_bytes());
            bytes.extend(entry.ordinal.to_le_bytes());
            encode_event(&mut bytes, &entry.event)?;
        }
        bytes.extend(top_state::xxh64(0, &bytes).to_le_bytes());
        Ok(bytes)
    }

    /// # Errors
    /// Refuses an incompatible codec or malformed event stream.
    pub fn decode(bytes: &[u8]) -> Result<Self, StateError> {
        let (body, checksum) = bytes.split_last_chunk::<8>().ok_or(StateError::Invalid)?;
        if top_state::xxh64(0, body) != u64::from_le_bytes(*checksum) {
            return Err(StateError::Invalid);
        }
        let mut bytes = body.strip_prefix(&MAGIC).ok_or(StateError::Incompatible)?;
        let identity = take(&mut bytes)?;
        let start_cut = edge(&mut bytes)?;
        let len = u32::from_le_bytes(take(&mut bytes)?) as usize;
        let (start, mut bytes) = bytes.split_at_checked(len).ok_or(StateError::Invalid)?;
        let mut movie = Self {
            identity,
            start: start.to_vec(),
            start_cut,
            events: Vec::new(),
        };
        let mut previous = start_cut.edge;
        while !bytes.is_empty() {
            let accepted_at = edge(&mut bytes)?;
            let at = edge(&mut bytes)?;
            let ordinal = u64::from_le_bytes(take(&mut bytes)?);
            if accepted_at.edge < previous
                || at.edge < accepted_at.edge
                || ordinal != movie.events.len() as u64
            {
                return Err(StateError::Invalid);
            }
            previous = accepted_at.edge;
            let event = decode_event(&mut bytes)?;
            movie.events.push(MovieEvent {
                accepted_at,
                at,
                ordinal,
                event,
            });
        }
        Ok(movie)
    }
}

impl A7800Session {
    /// # Errors
    /// Refuses speculative state, duplicate recording or an invalid start cut.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        if self.speculative
            || self.movie.is_some()
            || self.active_integrity_claim() == Some(crate::IntegrityClaim::Verify)
            || self.debug_active()
        {
            return Err(StateError::Refused);
        }
        self.movie = Some(A7800Movie {
            identity: self.replay_identity(),
            start: self.save_bytes(StateContext::File)?,
            start_cut: self.cut(),
            events: Vec::new(),
        });
        Ok(())
    }

    pub const fn finish_movie(&mut self) -> Option<A7800Movie> {
        self.movie.take()
    }
}

fn encode_event(out: &mut Vec<u8>, event: &HostEventKind) -> Result<(), StateError> {
    let port_event = |out: &mut Vec<u8>, opcode, port: u32| {
        out.push(opcode);
        out.extend(port.to_le_bytes());
    };
    match *event {
        HostEventKind::Pad { port, buttons } => {
            port_event(out, 1, port);
            out.extend(buttons.to_le_bytes());
        }
        HostEventKind::Gun {
            port,
            secondary,
            input,
        } => {
            port_event(out, 2, port);
            out.push(u8::from(secondary));
            out.extend(input.x.to_le_bytes());
            out.extend(input.y.to_le_bytes());
            out.extend([u8::from(input.offscreen), input.buttons]);
        }
        HostEventKind::Trackball { port, input } => {
            port_event(out, 3, port);
            for axis in input.delta {
                out.extend(axis.to_le_bytes());
            }
            out.push(input.buttons);
        }
        HostEventKind::AtariSwitches {
            reset,
            select,
            difficulty_a,
            ..
        } => {
            out.extend([
                4,
                u8::from(reset),
                u8::from(select),
                u8::from(difficulty_a[0]),
                u8::from(difficulty_a[1]),
            ]);
        }
        HostEventKind::AtariPaddles {
            port,
            resistance,
            fire,
        } => {
            port_event(out, 5, port);
            for paddle in resistance {
                out.extend(paddle.to_le_bytes());
            }
            out.extend(fire.map(u8::from));
        }
        HostEventKind::AtariDriving { port, steps, fire } => {
            port_event(out, 6, port);
            out.extend(steps.to_le_bytes());
            out.push(u8::from(fire));
        }
        HostEventKind::AtariKeypad { port, rows } => {
            port_event(out, 7, port);
            out.extend(rows);
        }
        HostEventKind::Mouse {
            port,
            dx,
            dy,
            buttons,
        } => {
            port_event(out, 8, port);
            out.extend(dx.to_le_bytes());
            out.extend(dy.to_le_bytes());
            out.push(buttons);
        }
        HostEventKind::AtariPause { pressed } => out.extend([9, u8::from(pressed)]),
        HostEventKind::AtariAttach { port, device } => {
            port_event(out, 10, port);
            out.push(device);
        }
        _ => return Err(StateError::Unsupported),
    }
    Ok(())
}

fn take<const N: usize>(input: &mut &[u8]) -> Result<[u8; N], StateError> {
    let (value, rest) = input.split_first_chunk().ok_or(StateError::Invalid)?;
    *input = rest;
    Ok(*value)
}

fn flag(input: &mut &[u8]) -> Result<bool, StateError> {
    match take(input)? {
        [0] => Ok(false),
        [1] => Ok(true),
        _ => Err(StateError::Invalid),
    }
}

fn edge(input: &mut &[u8]) -> Result<Time, StateError> {
    let at = Time::a7800(u64::from_le_bytes(take(input)?));
    A7800Timebase::is_live(at)
        .then_some(at)
        .ok_or(StateError::Invalid)
}

fn port(input: &mut &[u8]) -> Result<u32, StateError> {
    let port = u32::from_le_bytes(take(input)?);
    (port < 2).then_some(port).ok_or(StateError::Invalid)
}

fn decode_event(input: &mut &[u8]) -> Result<HostEventKind, StateError> {
    Ok(match take(input)? {
        [1] => HostEventKind::Pad {
            port: port(input)?,
            buttons: u16::from_le_bytes(take(input)?),
        },
        [2] => {
            let port = port(input)?;
            let secondary = flag(input)?;
            let x = u16::from_le_bytes(take(input)?);
            let y = u16::from_le_bytes(take(input)?);
            let offscreen = flag(input)?;
            let [buttons] = take(input)?;
            if secondary || buttons > 1 {
                return Err(StateError::Invalid);
            }
            HostEventKind::Gun {
                port,
                secondary,
                input: GunInput {
                    x,
                    y,
                    offscreen,
                    buttons,
                },
            }
        }
        [3] => HostEventKind::Trackball {
            port: port(input)?,
            input: TrackballInput {
                delta: [
                    i16::from_le_bytes(take(input)?),
                    i16::from_le_bytes(take(input)?),
                ],
                buttons: take::<1>(input)?[0],
            },
        },
        [4] => HostEventKind::AtariSwitches {
            reset: flag(input)?,
            select: flag(input)?,
            color: false,
            difficulty_a: [flag(input)?, flag(input)?],
        },
        [5] => HostEventKind::AtariPaddles {
            port: port(input)?,
            resistance: [
                u16::from_le_bytes(take(input)?),
                u16::from_le_bytes(take(input)?),
            ],
            fire: [flag(input)?, flag(input)?],
        },
        [6] => HostEventKind::AtariDriving {
            port: port(input)?,
            steps: i16::from_le_bytes(take(input)?),
            fire: flag(input)?,
        },
        [7] => {
            let port = port(input)?;
            let rows: [u8; 4] = take(input)?;
            if rows.iter().any(|row| row & !7 != 0) {
                return Err(StateError::Invalid);
            }
            HostEventKind::AtariKeypad { port, rows }
        }
        [8] => HostEventKind::Mouse {
            port: port(input)?,
            dx: i32::from_le_bytes(take(input)?),
            dy: i32::from_le_bytes(take(input)?),
            buttons: take::<1>(input)?[0],
        },
        [9] => HostEventKind::AtariPause {
            pressed: flag(input)?,
        },
        [10] => {
            let port = port(input)?;
            let [device] = take(input)?;
            if super::input::attached(device).is_none() {
                return Err(StateError::Invalid);
            }
            HostEventKind::AtariAttach { port, device }
        }
        _ => return Err(StateError::Unsupported),
    })
}
