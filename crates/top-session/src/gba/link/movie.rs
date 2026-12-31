// SPDX-License-Identifier: MPL-2.0
//! Linked cold movies with one admission timeline and ordered seat evidence.

use alloc::vec::Vec;
use top_core::gba::{
    GbaCut, GbaInput, GbaInputEvent, GbaLinkExt, GbaLinkStateExt, SeatId, cart::RtcSeed,
};
use top_host_api::clock::{CivilTime, ClockAct};

use super::{
    super::GbaCartInputs, GbaLinkSession, GbaLinkSessionError as Error, GbaLinkTopology, MAX_SEATS,
};
use crate::state::positional_error;

const MAGIC: &[u8; 8] = b"GBLKMOV\x02";
/// Its events are inputs only and have no tag.
const MAGIC_V1: &[u8; 8] = b"GBLKMOV\x01";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaLinkMovieManifest {
    pub topology: GbaLinkTopology,
    /// Fingerprint of ordered seat firmware, content, wiring and cable schema.
    pub machine: [u8; 16],
    pub cold: Vec<GbaCartInputs>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaLinkMutation {
    Input(GbaInputEvent),
    /// The player changed the clock of one console's Game Pak (ADR-0069 A5).
    Clock(SeatId, ClockAct),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GbaLinkMovieEvent {
    pub admitted_at: GbaCut,
    pub mutation: GbaLinkMutation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaLinkMovie {
    pub manifest: GbaLinkMovieManifest,
    /// Exclusive final cut. Admissions at this cut remain queued in the
    /// resulting machine; their effects fall outside the movie.
    pub end: GbaCut,
    pub events: Vec<GbaLinkMovieEvent>,
}

pub(super) struct Playback {
    movie: GbaLinkMovie,
    next: usize,
}

impl GbaLinkMovie {
    /// # Errors
    /// Refuses invalid manifests and unordered event streams.
    pub fn encode(&self) -> Result<Vec<u8>, Error> {
        self.validate()?;
        let mut bytes = MAGIC.to_vec();
        bytes.extend(self.manifest.machine);
        bytes.push(self.manifest.topology as u8);
        bytes.push(self.manifest.cold.len().to_le_bytes()[0]);
        for cold in &self.manifest.cold {
            put_cold(&mut bytes, cold)?;
        }
        bytes.extend(self.end.edge().to_le_bytes());
        for entry in &self.events {
            bytes.extend(entry.admitted_at.edge().to_le_bytes());
            match entry.mutation {
                GbaLinkMutation::Input(input) => {
                    bytes.push(0);
                    bytes.extend(input.at.edge().to_le_bytes());
                    bytes.push(input.seat.0);
                    bytes.extend(input.seq.to_le_bytes());
                    bytes.extend(input.input.to_record());
                }
                GbaLinkMutation::Clock(seat, act) => {
                    bytes.extend([1, seat.0]);
                    put_clock(&mut bytes, act);
                }
            }
        }
        Ok(bytes)
    }

    /// # Errors
    /// Refuses unknown versions, malformed evidence and invalid records.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let tagged = bytes.starts_with(MAGIC);
        let magic = if tagged { MAGIC } else { MAGIC_V1 };
        let mut reader = Reader(bytes.strip_prefix(magic).ok_or(Error::IncompatibleMovie)?);
        let machine = reader.take()?;
        let topology = match reader.byte()? {
            0 => GbaLinkTopology::Crossed,
            1 => GbaLinkTopology::Chain,
            2 if tagged => GbaLinkTopology::Wireless,
            _ => return Err(Error::InvalidMovie),
        };
        let count = usize::from(reader.byte()?);
        if !(2..=MAX_SEATS).contains(&count) {
            return Err(Error::InvalidMovie);
        }
        let cold = (0..count)
            .map(|_| reader.cold())
            .collect::<Result<_, _>>()?;
        let end = GbaCut::new(reader.u64()?);
        let mut events = Vec::new();
        while !reader.0.is_empty() {
            let admitted_at = GbaCut::new(reader.u64()?);
            let tag = if tagged { reader.byte()? } else { 0 };
            events.push(GbaLinkMovieEvent {
                admitted_at,
                mutation: match tag {
                    0 => GbaLinkMutation::Input(GbaInputEvent {
                        at: GbaCut::new(reader.u64()?),
                        seat: SeatId(reader.byte()?),
                        seq: reader.u64()?,
                        input: GbaInput::from_record(reader.take()?).ok_or(Error::InvalidMovie)?,
                    }),
                    1 => GbaLinkMutation::Clock(SeatId(reader.byte()?), reader.clock()?),
                    _ => return Err(Error::InvalidMovie),
                },
            });
        }
        let movie = Self {
            manifest: GbaLinkMovieManifest {
                topology,
                machine,
                cold,
            },
            end,
            events,
        };
        movie.validate()?;
        Ok(movie)
    }

    fn validate(&self) -> Result<(), Error> {
        let count = self.manifest.cold.len();
        if !self.manifest.topology.accepts(count)
            || !self.manifest.cold.iter().all(valid_cold)
            || self.end.edge() == u64::MAX
        {
            return Err(Error::InvalidMovie);
        }
        let mut admission = GbaCut::new(0);
        let mut last_input = [None; MAX_SEATS];
        for entry in &self.events {
            if entry.admitted_at < admission || entry.admitted_at > self.end {
                return Err(Error::InvalidMovie);
            }
            admission = entry.admitted_at;
            let GbaInputEvent { at, seat, seq, .. } = match entry.mutation {
                GbaLinkMutation::Input(input) => input,
                GbaLinkMutation::Clock(seat, _) if usize::from(seat.0) < count => continue,
                GbaLinkMutation::Clock(..) => return Err(Error::InvalidMovie),
            };
            let order = (at, seq);
            let last = last_input[..count]
                .get_mut(usize::from(seat.0))
                .ok_or(Error::InvalidMovie)?;
            if at < admission || at.edge() == u64::MAX || last.is_some_and(|last| order <= last) {
                return Err(Error::InvalidMovie);
            }
            *last = Some(order);
        }
        Ok(())
    }
}

fn put_clock(bytes: &mut Vec<u8>, act: ClockAct) {
    let (tag, seconds) = match act {
        ClockAct::Set(date) => (1, date.seconds()),
        ClockAct::Advance(seconds) => (2, seconds),
    };
    bytes.push(tag);
    bytes.extend(seconds.to_le_bytes());
}

fn put_cold(bytes: &mut Vec<u8>, cold: &GbaCartInputs) -> Result<(), Error> {
    let rtc = cold.rtc;
    bytes.extend([
        rtc.year,
        rtc.month,
        rtc.day,
        rtc.weekday,
        rtc.hour,
        rtc.minute,
        rtc.second,
        rtc.control,
    ]);
    bytes.extend(rtc.subsecond.to_le_bytes());
    let save = cold.save.as_deref().unwrap_or(&[]);
    bytes.extend(
        u32::try_from(save.len())
            .map_err(|_| Error::InvalidMovie)?
            .to_le_bytes(),
    );
    bytes.extend(save);
    Ok(())
}

fn valid_cold(cold: &GbaCartInputs) -> bool {
    cold.rtc.is_valid()
        && cold
            .save
            .as_ref()
            .is_none_or(|save| valid_save_len(save.len()))
}

const fn valid_save_len(len: usize) -> bool {
    matches!(len, 512 | 8_192 | 32_768 | 65_536 | 131_072)
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let (head, rest) = self.0.split_first_chunk().ok_or(Error::InvalidMovie)?;
        self.0 = rest;
        Ok(*head)
    }

    fn byte(&mut self) -> Result<u8, Error> {
        Ok(self.take::<1>()?[0])
    }

    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(self.take()?))
    }

    fn clock(&mut self) -> Result<ClockAct, Error> {
        let (tag, seconds) = (self.byte()?, self.u64()?);
        match tag {
            1 => CivilTime::new(seconds).map(ClockAct::Set),
            2 => Some(ClockAct::Advance(seconds)),
            _ => None,
        }
        .ok_or(Error::InvalidMovie)
    }

    fn cold(&mut self) -> Result<GbaCartInputs, Error> {
        let [year, month, day, weekday, hour, minute, second, control] = self.take()?;
        let rtc = RtcSeed {
            year,
            month,
            day,
            weekday,
            hour,
            minute,
            second,
            control,
            subsecond: u32::from_le_bytes(self.take()?),
        };
        let len = u32::from_le_bytes(self.take()?) as usize;
        if len != 0 && !valid_save_len(len) {
            return Err(Error::InvalidMovie);
        }
        let (save, rest) = self.0.split_at_checked(len).ok_or(Error::InvalidMovie)?;
        self.0 = rest;
        Ok(GbaCartInputs {
            rtc,
            save: (!save.is_empty()).then(|| save.into()),
        })
    }
}

impl GbaLinkSession {
    #[must_use]
    pub fn movie_manifest(&self) -> GbaLinkMovieManifest {
        GbaLinkMovieManifest {
            topology: self.topology,
            machine: self.system.gba_link_fingerprint(),
            cold: self.seats.iter().map(|seat| seat.cold.clone()).collect(),
        }
    }

    pub(super) fn check_movie_start(&self) -> Result<(), Error> {
        if self.recording.is_some() || self.replay.is_some() {
            return Err(Error::Busy);
        }
        let admitted = (0u8..)
            .zip(&self.seats)
            .any(|(seat, _)| self.system.gba_link_last_input_seq(SeatId(seat)).is_some());
        if self.cut().edge() != 0 || self.saves_detached || admitted {
            return Err(Error::MovieRequiresColdCut);
        }
        Ok(())
    }

    /// # Errors
    /// Requires the original cold cut before the first admission.
    pub fn start_recording(&mut self) -> Result<(), Error> {
        self.check_movie_start()?;
        self.clear_rewind();
        self.recording = Some(GbaLinkMovie {
            manifest: self.movie_manifest(),
            end: self.cut(),
            events: Vec::new(),
        });
        Ok(())
    }

    pub fn finish_recording(&mut self) -> Option<GbaLinkMovie> {
        let mut movie = self.recording.take()?;
        movie.end = self.cut();
        Some(movie)
    }

    /// # Errors
    /// Requires a cold matching composition and a valid admission stream.
    pub fn start_playback(&mut self, movie: GbaLinkMovie) -> Result<(), Error> {
        self.check_movie_start()?;
        movie.validate()?;
        if movie.manifest != self.movie_manifest() {
            return Err(Error::IncompatibleMovie);
        }
        self.clear_rewind();
        self.replay = Some(Playback { movie, next: 0 });
        Ok(())
    }

    pub fn stop_playback(&mut self) {
        if self.replay.take().is_some() {
            self.saves_detached = true;
        }
    }

    #[must_use]
    pub fn playback_finished(&self) -> bool {
        self.replay.as_ref().is_some_and(|replay| {
            self.cut() == replay.movie.end && replay.next == replay.movie.events.len()
        })
    }

    pub(super) fn run_playback_slice(&mut self) -> Result<(), Error> {
        self.system
            .save_gba_link_slot(&mut self.recovery)
            .map_err(positional_error)
            .map_err(Error::State)?;
        let mut replay = self.replay.take().ok_or(Error::Busy)?;
        let start = replay.next;
        let retained = self.capture.clone();
        let result = replay.advance(self);
        if result.is_err() {
            self.capture = retained;
            replay.next = start;
            self.replay = Some(replay);
            self.system
                .load_gba_link_slot(&mut self.recovery)
                .map_err(positional_error)
                .map_err(Error::State)?;
            return result;
        }
        self.replay = Some(replay);
        result
    }
}

impl Playback {
    fn advance(&mut self, session: &mut GbaLinkSession) -> Result<(), Error> {
        let slice = session.system.gba_link_slice();
        loop {
            let cut = session.cut();
            let entry = self.movie.events.get(self.next);
            if let Some(entry) = entry.filter(|entry| entry.admitted_at == cut) {
                match entry.mutation {
                    GbaLinkMutation::Input(input) => session.system.queue_gba_link_input(input),
                    GbaLinkMutation::Clock(seat, act) => {
                        session.system.gba_link_change_clock(seat, act)
                    }
                }
                .map_err(Error::Input)?;
                self.next += 1;
                continue;
            }
            if cut == self.movie.end {
                return Ok(());
            }
            let limit = entry.map_or(self.movie.end, |entry| entry.admitted_at);
            let (_, complete) = session
                .system
                .run_gba_link_slice_prefix(slice, limit, &mut session.capture)
                .map_err(Error::Run)?;
            if complete {
                return Ok(());
            }
        }
    }
}
