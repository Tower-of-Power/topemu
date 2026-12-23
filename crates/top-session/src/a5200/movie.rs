// SPDX-License-Identifier: MPL-2.0
//! Cold-start Atari 5200 movies and peer identity (ADR-0036 §§6–8).
//!
//! V2 preserves the V1 header through the end tick, then adds a BIOS role
//! byte, its 32-byte SHA-256, and the 15-byte jack profile record before the
//! original event stream. V1 still pins both through its machine fingerprint.

use alloc::vec::Vec;
use top_core::{
    a5200::{A5200Field, Controller, Device, FirmwareRole, Input, SLOT_TICKS, prelude::*},
    cartridge::a5200::Provenance,
};
use top_host_api::{
    StateError, StopReason, Time,
    a5200::{ControllerInput, MovieInput, MovieProfiles, MovieTrackball, Profile},
};

use top_state::{Put, Xxh64, file::DEFAULT_SEED};

use super::A5200Session;
use crate::{IntegrityClaim, state::positional_error, system::stopped};

pub const A5200_FRAME_CUT: u8 = 1;
const INPUT_FORMAT: u8 = 1; // Tags are append-only under this record width.
const MAGIC_V1: &[u8] = b"TOPA52MV\x01";
const MAGIC_V2: &[u8] = b"TOPA52MV\x02";
const ENTRY_LEN: usize = 23;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum A5200Seed {
    #[default]
    Default,
    Host(u64),
    User(u64),
}

impl A5200Seed {
    #[must_use]
    pub const fn value(self) -> u64 {
        match self {
            Self::Default => DEFAULT_SEED,
            Self::Host(seed) | Self::User(seed) => seed,
        }
    }

    pub(super) const fn is_user(self) -> bool {
        matches!(self, Self::User(_))
    }

    const fn tag(self) -> u8 {
        match self {
            Self::Default => 0,
            Self::Host(_) => 1,
            Self::User(_) => 2,
        }
    }
}

/// Machine fingerprint, initial state and protocol conventions for movies and peers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct A5200Identity {
    pub fingerprint: [u8; 16],
    pub initial_digest: u64,
    /// Absent in v1 movies, whose fingerprint still pins role and BIOS bytes.
    pub firmware: Option<(FirmwareRole, [u8; 32])>,
    pub provenance: Provenance,
    pub seed: A5200Seed,
    pub frame_cut: u8,
    pub input_format: u8,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    admission: Time,
    at: Time,
    input: Input,
}

#[derive(Clone, Debug)]
pub struct A5200Movie {
    identity: A5200Identity,
    profiles: Option<MovieProfiles>,
    end: u64,
    entries: Vec<Entry>,
}

pub(super) struct Playback {
    movie: A5200Movie,
    cursor: usize,
}

impl A5200Movie {
    #[must_use]
    pub const fn identity(&self) -> A5200Identity {
        self.identity
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let id = self.identity;
        let extensions = id.firmware.zip(self.profiles);
        let mut bytes = if extensions.is_some() {
            MAGIC_V2
        } else {
            MAGIC_V1
        }
        .to_vec();
        bytes.extend_from_slice(&id.fingerprint);
        bytes.extend_from_slice(&id.initial_digest.to_le_bytes());
        bytes.extend_from_slice(&[
            id.frame_cut,
            id.input_format,
            provenance_tag(id.provenance),
            id.seed.tag(),
        ]);
        bytes.extend_from_slice(&id.seed.value().to_le_bytes());
        bytes.extend_from_slice(&self.end.to_le_bytes());
        if let Some(((role, hash), profiles)) = extensions {
            bytes.push(role as u8);
            bytes.extend_from_slice(&hash);
            bytes.extend_from_slice(&profiles.encode());
        }
        for entry in &self.entries {
            bytes.extend_from_slice(&entry.admission.edge.to_le_bytes());
            let tick = entry.at.edge;
            let record = match entry.input {
                Input::Controller(pad) => MovieInput {
                    tick,
                    input: ControllerInput {
                        port: pad.port,
                        axes: pad.axes,
                        keys: pad.keys,
                        lower_fire: pad.lower_fire,
                        upper_fire: pad.upper_fire,
                    },
                }
                .encode(),
                Input::Trackball { port, delta } => MovieTrackball { tick, port, delta }.encode(),
                Input::WarmReset => {
                    let mut record = [0; 15];
                    record[..8].copy_from_slice(&tick.to_le_bytes());
                    record[8] = 3;
                    record
                }
            };
            bytes.extend_from_slice(&record);
        }
        bytes.extend_from_slice(&checksum(&bytes).to_le_bytes());
        bytes
    }

    /// # Errors
    /// Refuses a foreign convention or a malformed or damaged recording.
    pub fn decode(bytes: &[u8]) -> Result<Self, StateError> {
        let (body, stored) = bytes.split_last_chunk::<8>().ok_or(StateError::Invalid)?;
        let (header, extended) = if let Some(header) = body.strip_prefix(MAGIC_V2) {
            (header, true)
        } else {
            (
                body.strip_prefix(MAGIC_V1)
                    .ok_or(StateError::Incompatible)?,
                false,
            )
        };
        if checksum(body) != u64::from_le_bytes(*stored) {
            return Err(StateError::Invalid);
        }
        let (fingerprint, state) = header.split_first_chunk().ok_or(StateError::Invalid)?;
        let (initial, state) = state.split_first_chunk().ok_or(StateError::Invalid)?;
        let (&[frame_cut, input_format, provenance, seed_kind], state) =
            state.split_first_chunk().ok_or(StateError::Invalid)?;
        if frame_cut != A5200_FRAME_CUT || input_format != INPUT_FORMAT {
            return Err(StateError::Incompatible);
        }
        let (seed, state) = state.split_first_chunk().ok_or(StateError::Invalid)?;
        let seed = match (seed_kind, u64::from_le_bytes(*seed)) {
            (0, DEFAULT_SEED) => A5200Seed::Default,
            (1, seed) => A5200Seed::Host(seed),
            (2, seed) => A5200Seed::User(seed),
            _ => return Err(StateError::Invalid),
        };
        let (end, records) = state.split_first_chunk().ok_or(StateError::Invalid)?;
        let end = u64::from_le_bytes(*end);
        if end > u64::MAX - SLOT_TICKS {
            return Err(StateError::Invalid);
        }
        let (firmware, profiles, records) = if extended {
            let (&role, records) = records.split_first().ok_or(StateError::Invalid)?;
            let role = match role {
                0 => FirmwareRole::Stock,
                1 => FirmwareRole::Testboot,
                2 => FirmwareRole::Open,
                _ => return Err(StateError::Invalid),
            };
            let (hash, records) = records.split_first_chunk().ok_or(StateError::Invalid)?;
            let (profiles, records) = records.split_first_chunk().ok_or(StateError::Invalid)?;
            let profiles = MovieProfiles::decode(*profiles).ok_or(StateError::Invalid)?;
            (Some((role, *hash)), Some(profiles), records)
        } else {
            (None, None, records)
        };
        let chunks = records.chunks_exact(ENTRY_LEN);
        if !chunks.remainder().is_empty() {
            return Err(StateError::Invalid);
        }
        let entries = chunks
            .map(|chunk| decode_entry(chunk, end))
            .collect::<Result<Vec<_>, _>>()?;
        if entries
            .windows(2)
            .any(|p| p[0].admission.edge > p[1].admission.edge)
        {
            return Err(StateError::Invalid);
        }
        Ok(Self {
            identity: A5200Identity {
                fingerprint: *fingerprint,
                initial_digest: u64::from_le_bytes(*initial),
                firmware,
                provenance: match provenance {
                    0 => Provenance::Override,
                    1 => Provenance::Hash,
                    2 => Provenance::Header,
                    3 => Provenance::Heuristic,
                    _ => return Err(StateError::Invalid),
                },
                seed,
                frame_cut,
                input_format,
            },
            profiles,
            end,
            entries,
        })
    }

    pub(super) fn record(&mut self, admission: Time, at: Time, input: Input) {
        self.entries.push(Entry {
            admission,
            at,
            input,
        });
    }
}

fn decode_entry(bytes: &[u8], end: u64) -> Result<Entry, StateError> {
    let (admission, rest) = bytes.split_first_chunk().ok_or(StateError::Invalid)?;
    let record: [u8; 15] = rest.try_into().map_err(|_| StateError::Invalid)?;
    let admission = u64::from_le_bytes(*admission);
    let at = u64::from_le_bytes(record[..8].try_into().map_err(|_| StateError::Invalid)?);
    if admission >= end || admission > at || at > u64::MAX - SLOT_TICKS {
        return Err(StateError::Invalid);
    }
    let input = match record[8] {
        1 => {
            let pad = MovieInput::decode(record).ok_or(StateError::Invalid)?.input;
            Input::Controller(Controller {
                port: pad.port,
                axes: pad.axes,
                keys: pad.keys,
                lower_fire: pad.lower_fire,
                upper_fire: pad.upper_fire,
            })
        }
        2 => {
            let motion = MovieTrackball::decode(record).ok_or(StateError::Invalid)?;
            Input::Trackball {
                port: motion.port,
                delta: motion.delta,
            }
        }
        3 if record[9..] == [0; 6] => Input::WarmReset,
        _ => return Err(StateError::Invalid),
    };
    Ok(Entry {
        admission: Time::md(admission),
        at: Time::md(at),
        input,
    })
}

fn checksum(bytes: &[u8]) -> u64 {
    let mut hash = Xxh64::new(0);
    hash.put(bytes);
    hash.finish()
}

const fn provenance_tag(provenance: Provenance) -> u8 {
    match provenance {
        Provenance::Override => 0,
        Provenance::Hash => 1,
        Provenance::Header => 2,
        Provenance::Heuristic => 3,
    }
}

impl A5200Session {
    fn movie_profiles(&self) -> MovieProfiles {
        MovieProfiles(
            [0, 1, 2, 3].map(|port| match self.system.a5200_device(port) {
                Device::Disconnected => Profile::Disconnected,
                Device::Cx52 => Profile::Cx52,
                Device::Trackball => Profile::Trackball,
                Device::Wico => Profile::Wico,
                Device::Masterplay => Profile::Masterplay,
            }),
        )
    }

    /// # Errors
    /// Refuses a non-cold or already modified state.
    pub fn boot_identity(&mut self) -> Result<A5200Identity, StateError> {
        self.integrity_gate
            .check_entry(self.cut().edge)
            .map_err(|_| StateError::Refused)?;
        let initial_digest = self
            .system
            .state_hash(&mut self.staging.hash_scratch, &mut self.staging.hash_cache)
            .map_err(positional_error)?;
        Ok(A5200Identity {
            fingerprint: self.system.a5200_fingerprint(),
            initial_digest,
            firmware: Some((self.staging.firmware, self.system.a5200_bios_sha256())),
            provenance: self.staging.provenance,
            seed: self.staging.seed,
            frame_cut: A5200_FRAME_CUT,
            input_format: INPUT_FORMAT,
        })
    }

    /// # Errors
    /// Refuses recording outside a clean cold entry.
    pub fn begin_movie(&mut self) -> Result<(), StateError> {
        self.check_external_load()?;
        let identity = self.boot_identity()?;
        self.staging.recording = Some(A5200Movie {
            identity,
            profiles: Some(self.movie_profiles()),
            end: 0,
            entries: Vec::new(),
        });
        Ok(())
    }

    /// # Errors
    /// Refuses to seal a movie during a field or at a cut with new admissions.
    pub fn finish_movie(&mut self) -> Result<Option<A5200Movie>, StateError> {
        let end = self.cut().edge;
        if self.staging.partial.is_some()
            || self
                .staging
                .recording
                .as_ref()
                .and_then(|movie| movie.entries.last())
                .is_some_and(|entry| entry.admission.edge == end)
        {
            return Err(StateError::Invalid);
        }
        Ok(self.staging.recording.take().map(|mut movie| {
            movie.end = end;
            movie
        }))
    }

    /// Seal the input source to a movie. Verify additionally requires verified stock firmware.
    ///
    /// # Errors
    /// Refuses a mismatched cold identity, incompatible input or ineligible claim.
    pub fn start_movie(&mut self, movie: A5200Movie, verify: bool) -> Result<(), StateError> {
        self.check_external_load()?;
        if self.staging.ahead.is_some()
            || self.staging.inspect.is_some()
            || verify
                && (self.staging.firmware != FirmwareRole::Stock
                    || self.staging.provenance == Provenance::Hash && !self.staging.catalogued)
        {
            return Err(StateError::Refused);
        }
        let mut identity = self.boot_identity()?;
        if movie.identity.firmware.is_none() {
            identity.firmware = None;
        }
        if identity != movie.identity
            || movie
                .profiles
                .is_some_and(|profiles| profiles != self.movie_profiles())
        {
            return Err(StateError::Incompatible);
        }
        if movie.entries.iter().any(|entry| match entry.input {
            Input::Controller(pad) => self.system.a5200_device(pad.port) == Device::Disconnected,
            Input::Trackball { port, .. } => self.system.a5200_device(port) != Device::Trackball,
            Input::WarmReset => false,
        }) {
            return Err(StateError::Invalid);
        }
        self.staging.rewind.clear();
        self.staging.rewind_capacity = 0;
        self.staging.playback = Some(Playback { movie, cursor: 0 });
        if verify {
            self.staging.memory.clear_freezes();
            self.integrity_gate.enter(IntegrityClaim::Verify);
        }
        Ok(())
    }

    pub(super) fn replay_interval(
        &mut self,
        field: A5200Field,
        retain: bool,
    ) -> Result<(), StopReason> {
        loop {
            let Some(playback) = &self.staging.playback else {
                return Ok(());
            };
            let cut = self.cut();
            if field.target.edge > playback.movie.end {
                return Err(stopped(cut, field.target));
            }
            let Some(entry) = playback
                .movie
                .entries
                .get(playback.cursor)
                .copied()
                .filter(|entry| entry.admission.edge < field.target.edge)
            else {
                return Ok(());
            };
            if entry.admission.edge < cut.edge {
                return Err(stopped(cut, field.target));
            }
            if entry.admission != cut {
                self.play_interval(field, entry.admission, retain)?;
            }
            self.submit(entry.at, entry.input)
                .map_err(|_| stopped(self.cut(), field.target))?;
            if let Some(playback) = &mut self.staging.playback {
                playback.cursor += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use core::num::NonZeroU64;
    use top_core::{a5200::Config, cartridge::a5200::resolve};

    #[test]
    fn profile_record_precedes_events_and_mismatch_refuses_replay() {
        let image = [0; 4096];
        let resolved = resolve(&image, None).unwrap();
        let config = Config {
            jacks: [
                Device::Masterplay,
                Device::Wico,
                Device::Trackball,
                Device::Disconnected,
            ],
            ..Config::default()
        };
        let mut session = A5200Session::boot(
            &resolved,
            config,
            FirmwareRole::Open,
            None,
            A5200Seed::Default,
            NonZeroU64::MIN,
        )
        .unwrap();
        let identity = session.boot_identity().unwrap();
        let profiles = MovieProfiles([
            Profile::Masterplay,
            Profile::Wico,
            Profile::Trackball,
            Profile::Disconnected,
        ]);
        let mut movie = A5200Movie {
            identity,
            profiles: Some(profiles),
            end: SLOT_TICKS,
            entries: vec![Entry {
                admission: Time::md(0),
                at: Time::md(0),
                input: Input::WarmReset,
            }],
        };
        let wire = movie.encode();
        let profiles_end = wire.len() - ENTRY_LEN - 8;
        assert_eq!(&wire[profiles_end - 15..profiles_end], &profiles.encode());
        assert_eq!(A5200Movie::decode(&wire).unwrap().profiles, Some(profiles));
        movie.profiles = Some(MovieProfiles::default());
        let mismatched = A5200Movie::decode(&movie.encode()).unwrap();
        assert_eq!(
            session.start_movie(mismatched, false),
            Err(StateError::Incompatible)
        );
        assert_eq!(session.boot_identity().unwrap(), identity);

        movie.profiles = None;
        movie.identity.firmware = None;
        let wire = movie.encode();
        assert!(wire.starts_with(MAGIC_V1));
        let legacy = A5200Movie::decode(&wire).unwrap();
        assert_eq!(legacy.encode(), wire);
        session.start_movie(legacy, false).unwrap();
    }
}
