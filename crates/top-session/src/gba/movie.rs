// SPDX-License-Identifier: MPL-2.0
//! Versioned standalone GBA cold movies and timestamped session mutations.

use alloc::{boxed::Box, vec::Vec};

use top_cheats::gba::{Operation, Program};
use top_core::gba::{
    GBA_MAX_CHEATS, GbaCheatExt, GbaCut, GbaExt, GbaInput, GbaInputEvent, InputError, SeatId,
    cart::RtcSeed,
};
use top_host_api::clock::{CivilTime, ClockAct};

use super::{
    GbaCartInputs, GbaCheatError, GbaCheatTarget, GbaCheatWidth, GbaRawPatch, GbaRunError,
    GbaSession,
};

const MAGIC: &[u8; 8] = b"GBAMOV\x01\0";
pub const GBA_MOVIE_VERSION: u8 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaMovieManifest {
    pub version: u8,
    /// Fingerprint of the effective media, BIOS, resolved wiring and schema.
    pub machine: [u8; 16],
    pub cold: GbaCartInputs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GbaMutation {
    Input(GbaInputEvent),
    Cheats(Box<[GbaRawPatch]>),
    CheatProgram(Box<[Operation]>),
    /// The player changed the clock (ADR-0069 A5).
    Clock(ClockAct),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaMovieEvent {
    /// The cut at which the event joined the queue. An input may target an
    /// edge after the movie ends. Replay retains it pending in the end state.
    pub admitted_at: GbaCut,
    pub mutation: GbaMutation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GbaMovie {
    pub manifest: GbaMovieManifest,
    pub end: GbaCut,
    pub events: Vec<GbaMovieEvent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GbaMovieError {
    Invalid,
    Incompatible,
    Busy,
    Input(InputError),
    Cheats(GbaCheatError),
    Run(GbaRunError),
}

pub(super) struct Playback {
    movie: GbaMovie,
    next: usize,
}

impl GbaMovie {
    /// # Errors
    /// Refuses unrepresentable or malformed manifests and event streams.
    pub fn encode(&self) -> Result<Vec<u8>, GbaMovieError> {
        self.validate()?;
        let mut bytes = MAGIC.to_vec();
        bytes.extend(self.manifest.machine);
        put_cold(&mut bytes, &self.manifest.cold)?;
        bytes.extend(self.end.edge().to_le_bytes());
        for entry in &self.events {
            bytes.extend(entry.admitted_at.edge().to_le_bytes());
            match &entry.mutation {
                GbaMutation::Input(input) => {
                    bytes.push(0);
                    bytes.extend(input.at.edge().to_le_bytes());
                    bytes.push(input.seat.0);
                    bytes.extend(input.seq.to_le_bytes());
                    bytes.extend(input.input.to_record());
                }
                GbaMutation::Cheats(patches) => {
                    bytes.push(1);
                    bytes.push(u8::try_from(patches.len()).map_err(|_| GbaMovieError::Invalid)?);
                    for patch in patches {
                        bytes.push(u8::from(patch.kind == GbaCheatTarget::Rom));
                        bytes.push(patch.width as u8);
                        bytes.extend(patch.address.to_le_bytes());
                        bytes.extend(patch.value.to_le_bytes());
                    }
                }
                GbaMutation::CheatProgram(operations) => {
                    bytes.push(2);
                    bytes.push(u8::try_from(operations.len()).map_err(|_| GbaMovieError::Invalid)?);
                    for op in operations {
                        let record = op.to_record();
                        for word in &record[..Operation::record_len(record[0])] {
                            bytes.extend(word.to_le_bytes());
                        }
                    }
                }
                GbaMutation::Clock(act) => {
                    bytes.push(3);
                    put_clock(&mut bytes, *act);
                }
            }
        }
        Ok(bytes)
    }

    /// # Errors
    /// Refuses truncated records, unknown tags and invalid field ranges.
    pub fn decode(bytes: &[u8]) -> Result<Self, GbaMovieError> {
        let mut reader = Reader(
            bytes
                .strip_prefix(MAGIC)
                .ok_or(GbaMovieError::Incompatible)?,
        );
        let machine = reader.take()?;
        let cold = reader.cold()?;
        let end = GbaCut::new(reader.u64()?);
        let mut events = Vec::new();
        while !reader.0.is_empty() {
            let admitted_at = GbaCut::new(reader.u64()?);
            let mutation = match reader.byte()? {
                0 => GbaMutation::Input(GbaInputEvent {
                    at: GbaCut::new(reader.u64()?),
                    seat: SeatId(reader.byte()?),
                    seq: reader.u64()?,
                    input: GbaInput::from_record(reader.take()?).ok_or(GbaMovieError::Invalid)?,
                }),
                1 => {
                    let count = usize::from(reader.byte()?);
                    if count > GBA_MAX_CHEATS {
                        return Err(GbaMovieError::Invalid);
                    }
                    let mut patches = Vec::with_capacity(count);
                    for _ in 0..count {
                        patches.push(reader.patch()?);
                    }
                    GbaMutation::Cheats(patches.into_boxed_slice())
                }
                2 => {
                    let count = usize::from(reader.byte()?);
                    if count > GBA_MAX_CHEATS {
                        return Err(GbaMovieError::Invalid);
                    }
                    let mut operations = Vec::with_capacity(count);
                    for _ in 0..count {
                        let mut record = [reader.u64()?, 0, 0];
                        let len = Operation::record_len(record[0]);
                        for word in &mut record[1..len] {
                            *word = reader.u64()?;
                        }
                        operations
                            .push(Operation::from_record(record).ok_or(GbaMovieError::Invalid)?);
                    }
                    GbaMutation::CheatProgram(operations.into_boxed_slice())
                }
                3 => GbaMutation::Clock(reader.clock()?),
                _ => return Err(GbaMovieError::Invalid),
            };
            events.push(GbaMovieEvent {
                admitted_at,
                mutation,
            });
        }
        let movie = Self {
            manifest: GbaMovieManifest {
                version: GBA_MOVIE_VERSION,
                machine,
                cold,
            },
            end,
            events,
        };
        movie.validate()?;
        Ok(movie)
    }

    fn validate(&self) -> Result<(), GbaMovieError> {
        if self.manifest.version != GBA_MOVIE_VERSION
            || !valid_cold(&self.manifest.cold)
            || self.end.edge() == u64::MAX
        {
            return Err(GbaMovieError::Invalid);
        }
        let mut admission = GbaCut::new(0);
        let mut last_input = None;
        let mut last_cheat = None;
        for entry in &self.events {
            if entry.admitted_at < admission || entry.admitted_at > self.end {
                return Err(GbaMovieError::Invalid);
            }
            admission = entry.admitted_at;
            match &entry.mutation {
                GbaMutation::Input(input) => {
                    if input.seat != SeatId(0)
                        || input.at < admission
                        || input.at.edge() == u64::MAX
                        || last_input.is_some_and(|(at, seq)| (input.at, input.seq) <= (at, seq))
                    {
                        return Err(GbaMovieError::Invalid);
                    }
                    last_input = Some((input.at, input.seq));
                }
                GbaMutation::Cheats(patches) => {
                    if last_cheat == Some(admission)
                        || patches.len() > GBA_MAX_CHEATS
                        || patches.iter().any(|patch| patch.validate().is_err())
                    {
                        return Err(GbaMovieError::Invalid);
                    }
                    last_cheat = Some(admission);
                }
                GbaMutation::CheatProgram(operations) => {
                    let records = operations
                        .iter()
                        .map(|op| match op {
                            Operation::RomHalf { .. } => 1,
                            _ => Operation::record_len(op.to_record()[0]),
                        })
                        .sum::<usize>();
                    if last_cheat == Some(admission) || records > GBA_MAX_CHEATS {
                        return Err(GbaMovieError::Invalid);
                    }
                    Program::from_operations(operations.iter().copied())
                        .map_err(|_| GbaMovieError::Invalid)?;
                    last_cheat = Some(admission);
                }
                GbaMutation::Clock(_) => {}
            }
        }
        Ok(())
    }
}

pub(super) fn put_clock(bytes: &mut Vec<u8>, act: ClockAct) {
    let (tag, seconds) = match act {
        ClockAct::Set(date) => (1, date.seconds()),
        ClockAct::Advance(seconds) => (2, seconds),
    };
    bytes.push(tag);
    bytes.extend(seconds.to_le_bytes());
}

pub(super) fn put_cold(bytes: &mut Vec<u8>, cold: &GbaCartInputs) -> Result<(), GbaMovieError> {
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
            .map_err(|_| GbaMovieError::Invalid)?
            .to_le_bytes(),
    );
    bytes.extend(save);
    Ok(())
}

pub(super) fn valid_cold(cold: &GbaCartInputs) -> bool {
    cold.rtc.is_valid()
        && cold
            .save
            .as_ref()
            .is_none_or(|save| valid_save_len(save.len()))
}

const fn valid_save_len(len: usize) -> bool {
    matches!(len, 512 | 8_192 | 32_768 | 65_536 | 131_072)
}

pub(super) struct Reader<'a>(pub(super) &'a [u8]);

impl Reader<'_> {
    pub(super) fn take<const N: usize>(&mut self) -> Result<[u8; N], GbaMovieError> {
        let (head, rest) = self.0.split_first_chunk().ok_or(GbaMovieError::Invalid)?;
        self.0 = rest;
        Ok(*head)
    }

    pub(super) fn byte(&mut self) -> Result<u8, GbaMovieError> {
        Ok(self.take::<1>()?[0])
    }

    pub(super) fn u64(&mut self) -> Result<u64, GbaMovieError> {
        Ok(u64::from_le_bytes(self.take()?))
    }

    pub(super) fn clock(&mut self) -> Result<ClockAct, GbaMovieError> {
        let (tag, seconds) = (self.byte()?, self.u64()?);
        match tag {
            1 => CivilTime::new(seconds).map(ClockAct::Set),
            2 => Some(ClockAct::Advance(seconds)),
            _ => None,
        }
        .ok_or(GbaMovieError::Invalid)
    }

    pub(super) fn cold(&mut self) -> Result<GbaCartInputs, GbaMovieError> {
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
            return Err(GbaMovieError::Invalid);
        }
        let (save, rest) = self.0.split_at_checked(len).ok_or(GbaMovieError::Invalid)?;
        self.0 = rest;
        Ok(GbaCartInputs {
            rtc,
            save: (!save.is_empty()).then(|| save.into()),
        })
    }

    fn patch(&mut self) -> Result<GbaRawPatch, GbaMovieError> {
        let kind = match self.byte()? {
            0 => GbaCheatTarget::Ram,
            1 => GbaCheatTarget::Rom,
            _ => return Err(GbaMovieError::Invalid),
        };
        let width = match self.byte()? {
            1 => GbaCheatWidth::Byte,
            2 => GbaCheatWidth::Half,
            4 => GbaCheatWidth::Word,
            _ => return Err(GbaMovieError::Invalid),
        };
        Ok(GbaRawPatch {
            kind,
            width,
            address: u32::from_le_bytes(self.take()?),
            value: u32::from_le_bytes(self.take()?),
        })
    }
}

impl GbaSession {
    #[must_use]
    pub fn movie_manifest(&self) -> GbaMovieManifest {
        GbaMovieManifest {
            version: GBA_MOVIE_VERSION,
            machine: self.system.gba_fingerprint(),
            cold: self.cold.clone(),
        }
    }

    pub(super) fn movie_available(&self) -> bool {
        !self.gate.is_tainted(self.cut().edge())
            && self.system.gba_last_input_seq().is_none()
            && !self.live_cheats()
            && self.recording.is_none()
            && self.replay.is_none()
            && self.debugger.is_none()
            && !self.saves_detached
    }

    /// # Errors
    /// Recording requires the original cold cut before the first admission.
    pub fn start_recording(&mut self) -> Result<(), GbaMovieError> {
        if !self.movie_available() {
            return Err(GbaMovieError::Busy);
        }
        self.recording = Some(GbaMovie {
            manifest: self.movie_manifest(),
            end: self.cut(),
            events: Vec::new(),
        });
        Ok(())
    }

    pub fn finish_recording(&mut self) -> Option<GbaMovie> {
        let mut movie = self.recording.take()?;
        movie.end = self.cut();
        Some(movie)
    }

    /// # Errors
    /// Playback requires matching cold evidence and a structurally valid stream.
    /// An active claim refuses it: a movie may carry cheats and device input.
    pub fn start_playback(&mut self, movie: GbaMovie) -> Result<(), GbaMovieError> {
        if self.gate.forced || !self.movie_available() {
            return Err(GbaMovieError::Busy);
        }
        movie.validate()?;
        if movie.manifest != self.movie_manifest() {
            return Err(GbaMovieError::Incompatible);
        }
        if movie.events.iter().any(|entry| {
            matches!(
                &entry.mutation,
                GbaMutation::Input(input)
                    if matches!(input.input, top_core::gba::GbaInput::Cartridge(
                        top_core::gba::CartInput::CardScan(card)
                    ) if !self.system.gba_has_card(card))
            )
        }) {
            return Err(GbaMovieError::Incompatible);
        }
        self.replay = Some(Playback { movie, next: 0 });
        Ok(())
    }

    pub fn stop_playback(&mut self) {
        if self.replay.take().is_some() {
            self.saves_detached = true;
            if self.verification.is_some() {
                self.leave_integrity_claim();
            }
        }
    }

    #[must_use]
    pub fn playback_finished(&self) -> bool {
        self.replay.as_ref().is_some_and(|replay| {
            self.cut() == replay.movie.end && replay.next == replay.movie.events.len()
        })
    }

    pub(super) fn record(&mut self, mutation: GbaMutation) {
        let at = self.cut();
        if let Some(recording) = &mut self.recording {
            recording.events.push(GbaMovieEvent {
                admitted_at: at,
                mutation,
            });
        }
    }

    pub(super) fn run_movie_interval(&mut self) -> Result<bool, GbaMovieError> {
        loop {
            let replay = self.replay.as_ref().ok_or(GbaMovieError::Busy)?;
            let cut = self.cut();
            let entry = replay.movie.events.get(replay.next);
            if let Some(entry) = entry.filter(|entry| entry.admitted_at == cut) {
                match &entry.mutation {
                    GbaMutation::Input(input) => self
                        .system
                        .queue_input(*input)
                        .map_err(GbaMovieError::Input)?,
                    GbaMutation::Cheats(patches) => self
                        .system
                        .queue_gba_cheats(cut, patches)
                        .map_err(GbaMovieError::Cheats)?,
                    GbaMutation::CheatProgram(operations) => {
                        let program = Program::from_operations(operations.iter().copied())
                            .map_err(|_| GbaMovieError::Invalid)?;
                        self.system
                            .queue_gba_cheat_program(cut, &program)
                            .map_err(GbaMovieError::Cheats)?;
                    }
                    GbaMutation::Clock(act) => self
                        .system
                        .gba_change_clock(*act)
                        .map_err(GbaMovieError::Input)?,
                }
                if let Some(replay) = &mut self.replay {
                    replay.next += 1;
                }
                continue;
            }
            if cut == replay.movie.end {
                return Ok(false);
            }
            let limit = entry.map_or(replay.movie.end, |entry| entry.admitted_at);
            self.run_unobserved(Some(limit))
                .map_err(GbaMovieError::Run)?;
            if self.adopt_field().is_some() {
                return Ok(true);
            }
        }
    }
}
