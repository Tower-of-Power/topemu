// SPDX-License-Identifier: MPL-2.0
//! The movie container (ADR-0042 §2.3 to §2.9 and §2.15, ADR-0040 §2.10, I5).
//!
//! A movie is a manifest, a start and the log from there. It plays on machines
//! that match the manifest and reproduces every seat's state.
//!
//! ## Version 2
//!
//! ```text
//! movie   := "TOPM" version:u16 section* checksum:u64
//! section := tag:4 body:bytes
//!
//! MNFT    := manifest
//! STRT    := 0 router
//!          | 1 file:bytes
//!          | 2 sha256:32 turns:u64
//! ILOG    := end:u64 list(record)
//! anch    := anchors
//! keyf    := keyframes
//! stat    := counters
//! meta    := list(key:text value:text)
//!
//! record  := 1 turn:u64 seat:u8 event
//!          | 2 turn:u64 player:u8 route
//!          | 3 turn:u64 seat:u8 (1 | 2)
//!          | 4 turn:u64 seat:u8
//!          | 5 turn:u64 list(seat:u8)
//!          | 6 turn:u64 list(seat:u8)
//!          | 7 turn:u64 seat:u8 image:bytes
//!          | 8 turn:u64 cable:u8 end:u8 value:u64
//!          | 9 turn:u64 seat:u8 reason:u8
//! ```
//!
//! `router` and `route` are those of the bench file, `file` is a complete
//! one, and `event` is that of [`top_host_api::wire`]. The manifest is in
//! `manifest.rs`; anchors, keyframes and counters are in `evidence.rs`. The
//! records are an input, a change of route, a reset (soft or power-on), a
//! removal, a hold, a release, an import, a value from outside the bench and
//! a taint. `end` is the number of completed turns when the recording stopped.
//!
//! The sections run until exactly 8 bytes, the checksum, remain. The first
//! three come first, in this order. They are *binding*: they decide what the
//! movie is, and their tags begin with an upper-case letter. The others are
//! *informative*, begin with a lower-case letter, and come at most once each in
//! any order. An unknown binding section is refused. An unknown informative
//! one is kept as it is. A section that this build knows is refused if its
//! body is wrong, whatever its kind.
//!
//! What identifies a movie is the file up to the end of `ILOG`, so an
//! informative section comes and goes without a change to it
//! ([`BenchMovie::binding_range`]).
//!
//! ## Version 1
//!
//! ```text
//! movie  := "TOPM" version:u16 start end:u64 list(record) checksum:u64
//! start  := 0 identity router
//!         | 1 identity state
//! ```
//!
//! with records 1 to 8, and `identity` and `state` of the bench file. It is
//! read and never written. What its seats held is unknown
//! ([`Manifest::Unknown`]), so nothing can check such a movie.
//!
//! The layouts are append-only and pinned like the bench file's. A section
//! whose layout must change gets a new tag, and no tag is used again. A new
//! event tag changes no layout: an older build refuses that event by its tag.

use alloc::{collections::BTreeSet, string::String, vec::Vec};
use core::ops::Range;

use top_host_api::{
    ResetKind,
    wire::{WireError, decode_event, encode_event},
};

use crate::{
    Anchor, Bench, BenchEvent, BenchFile, BenchIdentity, BenchLog, Counters, InputRouter, Keyframe,
    LoadError, Manifest, Position, Record, Replay, Seat, SeatImage, TaintReason,
    evidence::{
        put_anchors, put_counters, put_keyframes, read_anchors, read_counters, read_keyframes,
    },
    identity::{put_router, read_router},
    wire::{
        FileError, Reader, open_one_of, put_bytes, put_len, put_route, put_text, read_route, seal,
    },
};

pub const BENCH_MOVIE_MAGIC: [u8; 4] = *b"TOPM";
/// The first version, which this build only reads.
pub const BENCH_MOVIE_VERSION: u16 = 1;
/// The version this build writes.
pub const BENCH_MOVIE_V2: u16 = 2;

/// Largest movie file a reader will load into memory (2 GiB).
///
/// The densest recording on `main` today is Mega Drive with two multitaps
/// (`MD_TEAM_PLAYER` or `MD_EA_TAP`, `crates/top-runtime/src/input.rs`): two
/// `Pad` records (19 bytes each: 10-byte record header, 1-byte absent time,
/// 2-byte tag, 4-byte port, 2-byte buttons) plus eight `TapPad` records (21
/// bytes each: adds 1-byte `ea` and 1-byte `socket`) total 206 bytes per turn.
/// PC Engine `TurboTap` + Mouse is 129 bytes per turn (one `Pad`, four `TapPad`,
/// one 26-byte `Mouse`); Atari Lynx is 19 bytes per turn.
///
/// - 24 hours at 60 fields/s (`5_184_000` turns): ~1,018 MiB for Mega Drive
///   double multitap (~188 MiB for two plain pads, ~638 MiB for PC Engine
///   `TurboTap` + Mouse).
/// - Full [`MAX_MOVIE_TURNS`] (`6_480_000` turns): ~1,273 MiB for Mega Drive
///   double multitap (~117 MiB for Lynx at 75 Hz).
/// - Periodic anchors every 600 turns (43 bytes each for one seat): under
///   0.5 MiB.
/// - Largest embedded start state: Neo Geo CD is 7.25 MiB on `main`, and
///   ADR-0071 §8 Z7 caps a compressed savestate slot at 256 MiB.
///
/// Worst-case total is ~1,530 MiB (~1.49 GiB); 2 GiB leaves comfortable margin
/// while refusing multi-GiB crafted files before reading them into memory.
pub const MAX_MOVIE_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Largest number of turns headless playback will run for a movie (6,480,000).
///
/// Chosen as 24 hours at 75 fields/s — the highest standard field rate among
/// families that record today (Atari Lynx at `PBKUP = 126`, `213_360` ticks at
/// 16 MHz; `crates/top-core/src/lynx/tests.rs`). One constant covers every
/// recording family: lower-rate systems simply get more wall-clock time (30
/// hours at 60 Hz NTSC, 36 hours at 50 Hz PAL), while crafted `end` values are
/// refused before starting a machine.
pub const MAX_MOVIE_TURNS: u64 = 24 * 60 * 60 * 75;

/// The version 1 grammar of the module header on one line. Its XXH64 is a
/// digest in `schemas/bench.lock`.
pub const BENCH_MOVIE_LAYOUT: &str = "start:0 identity router|1 file:1 end:u64 \
records:[1 turn:u64 seat:u8 event|2 turn:u64 player:u8 route|3 turn:u64 seat:u8 kind:1|2|4 turn:u64 seat:u8|5 turn:u64 [seat:u8]|6 turn:u64 [seat:u8]|7 turn:u64 seat:u8 image:bytes|8 turn:u64 cable:u8 end:u8 value:u64]";

/// The version 2 grammar on one line, with the manifest and the evidence. Its
/// XXH64 is a digest in `schemas/bench.lock`.
pub const BENCH_MOVIE_V2_LAYOUT: &str = "sections:{tag:4 body:bytes}* \
MNFT:0|1 identity seats:[system:text \
law:{core:text profile:text epoch:u32 schema:u64 field_cut:u8} \
entries:[id:text kind:u8 class:u8 value:text default:u8 digests:[32]] \
consoles:[name:text media:[role:text scheme:u8 digest:32 size:u64] \
firmware:[role:text scheme:u8 digest:32 size:u64] durable:[role:text sha256:32 bytes] \
boot:[key:text value:bytes] ports:[u32]]] \
STRT:0 router|1 file:bytes|2 sha256:32 turns:u64 \
ILOG:end:u64 records:[1 turn:u64 seat:u8 event|2 turn:u64 player:u8 route|\
3 turn:u64 seat:u8 kind:1|2|4 turn:u64 seat:u8|5 turn:u64 [seat:u8]|6 turn:u64 [seat:u8]|\
7 turn:u64 seat:u8 image:bytes|8 turn:u64 cable:u8 end:u8 value:u64|\
9 turn:u64 seat:u8 reason:u8] \
anch:[turns:u64 records:u64 saved:[0|1 file:u64] \
seats:[0|1 edge:u64 state:u64 output:[0|1 video:u64 audio:u64]]] \
keyf:[turns:u64 records:u64 file:bytes] \
stat:rerecords:u64 lag:[0|1 count:u64] \
meta:[key:text value:text]";

type Tag = [u8; 4];

const MANIFEST: Tag = *b"MNFT";
const START: Tag = *b"STRT";
const LOG: Tag = *b"ILOG";
/// Always the first sections, in this order.
const BINDING: [Tag; 3] = [MANIFEST, START, LOG];

const ANCHORS: Tag = *b"anch";
const KEYFRAMES: Tag = *b"keyf";
const COUNTERS: Tag = *b"stat";
const METADATA: Tag = *b"meta";
const INFORMATIVE: [Tag; 4] = [ANCHORS, KEYFRAMES, COUNTERS, METADATA];

/// Where a movie begins.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MovieStart {
    /// Before the first turn. The machines are built from the manifest. A
    /// seat need not be able to encode there.
    PowerOn { router: InputRouter },
    /// A bench file of the manifest's bench.
    Cut(BenchFile),
    /// The same, kept outside the movie.
    Reference {
        /// Of the encoded bench file.
        sha256: [u8; 32],
        /// The turn counter in it.
        turns: u64,
    },
}

impl MovieStart {
    #[must_use]
    pub const fn turns(&self) -> u64 {
        match self {
            Self::PowerOn { .. } => 0,
            Self::Cut(file) => file.turns,
            Self::Reference { turns, .. } => *turns,
        }
    }

    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Self::PowerOn { router } => {
                out.push(0);
                put_router(out, router);
            }
            Self::Cut(file) => {
                out.push(1);
                put_bytes(out, &file.encode());
            }
            Self::Reference { sha256, turns } => {
                out.push(2);
                out.extend(sha256);
                out.extend(turns.to_be_bytes());
            }
        }
    }

    fn read(from: &mut Reader<'_>) -> Result<Self, FileError> {
        Ok(match from.u8()? {
            0 => Self::PowerOn {
                router: read_router(from)?,
            },
            1 => Self::Cut(BenchFile::decode(from.bytes()?)?),
            2 => Self::Reference {
                sha256: from.array()?,
                turns: from.u64()?,
            },
            _ => return Err(FileError::Malformed),
        })
    }
}

/// A recording. Manifest, start, end and log are what it is. The rest can be
/// dropped without changing it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BenchMovie {
    pub manifest: Manifest,
    pub start: MovieStart,
    /// Completed turns when the recording stopped.
    pub end: u64,
    /// Every record from `start` to `end`.
    pub log: BenchLog,
    /// In order of their positions.
    pub anchors: Vec<Anchor>,
    /// In order of their positions.
    pub keyframes: Vec<Keyframe>,
    pub counters: Option<Counters>,
    /// About the movie, for people. Keys and values.
    pub metadata: Vec<(String, String)>,
    /// Informative sections that this build does not know.
    pub others: Vec<([u8; 4], Vec<u8>)>,
}

/// Why a movie cannot be written or played: its parts do not fit together.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MovieDefect {
    /// What the seats held is unknown, as in every version 1 movie.
    NoManifest,
    /// The movie is not bound to machines. It then begins at power-on and has
    /// no anchors and no keyframes.
    Unbound,
    /// Not one manifest row for each seat of the bench, or no seat at all.
    SeatRows,
    /// The bench file of the start is another bench's.
    Start,
    /// Records out of order, before the start or after the end.
    Records,
    /// A position that the log does not have, or positions out of order.
    Position,
    /// A list with one item per seat has another length.
    PerSeat,
    /// A section kept for later builds has a tag it cannot have.
    Section([u8; 4]),
}

/// Why a movie cannot play on this bench.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlayError {
    /// The movie begins at power-on and the bench has already run or taken
    /// an event.
    NotAtPowerOn,
    /// The bench has an end outside whose arrivals are not recorded.
    NotReplayable,
    /// The movie is not bound to machines.
    Unbound,
    /// The movie names its start and does not hold it. See
    /// [`BenchMovie::play_from`].
    StartElsewhere,
    Load(LoadError),
}

impl BenchMovie {
    /// A movie that ends where it starts.
    #[must_use]
    pub fn new(manifest: Manifest, start: MovieStart) -> Self {
        Self {
            manifest,
            end: start.turns(),
            start,
            log: BenchLog::default(),
            anchors: Vec::new(),
            keyframes: Vec::new(),
            counters: None,
            metadata: Vec::new(),
            others: Vec::new(),
        }
    }

    /// Put the bench at the movie's start and return the log to feed it.
    ///
    /// This compares the bench identity only. Whether the seats are those of
    /// the manifest is for the host to check before.
    ///
    /// # Errors
    /// Refuses a bench with another identity or in the wrong place.
    pub fn play<S: Seat>(&self, bench: &mut Bench<S>) -> Result<Replay<'_>, PlayError> {
        match &self.start {
            MovieStart::PowerOn { router } => {
                let identity = self.playable(bench)?;
                bench.power_on_as(identity, router)?;
                Ok(Replay::new(&self.log))
            }
            MovieStart::Cut(file) => self.play_from(file, bench),
            MovieStart::Reference { .. } => Err(PlayError::StartElsewhere),
        }
    }

    /// The same for a movie whose start is a bench file kept elsewhere. The
    /// caller has checked the SHA-256 of that file.
    ///
    /// # Errors
    /// Also refuses a file of another turn or another bench than the movie's.
    pub fn play_from<S: Seat>(
        &self,
        file: &BenchFile,
        bench: &mut Bench<S>,
    ) -> Result<Replay<'_>, PlayError> {
        let identity = self.playable(bench)?;
        if matches!(self.start, MovieStart::PowerOn { .. })
            || file.turns != self.start.turns()
            || file.identity != *identity
        {
            return Err(PlayError::Load(LoadError::Inconsistent));
        }
        bench.load(file).map_err(PlayError::Load)?;
        Ok(Replay::new(&self.log))
    }

    fn playable<S: Seat>(&self, bench: &Bench<S>) -> Result<&BenchIdentity, PlayError> {
        if !bench.identity().replayable() {
            return Err(PlayError::NotReplayable);
        }
        self.manifest.identity().ok_or(PlayError::Unbound)
    }

    /// Where the recording stopped.
    #[must_use]
    pub fn end_position(&self) -> Position {
        Position {
            turns: self.end,
            records: self.log.records().len() as u64,
        }
    }

    /// Whether `at` is a position of this movie.
    #[must_use]
    pub fn holds(&self, at: Position) -> bool {
        (self.start.turns()..=self.end).contains(&at.turns) && self.log.holds(at)
    }

    /// Whether the movie can be written. A movie that was read from version 2
    /// passes.
    ///
    /// # Errors
    /// Names the first defect.
    pub fn check(&self) -> Result<(), MovieDefect> {
        if matches!(self.manifest, Manifest::Unknown(_)) {
            return Err(MovieDefect::NoManifest);
        }
        self.consistent()
    }

    /// Everything but the presence of a manifest.
    pub(crate) fn consistent(&self) -> Result<(), MovieDefect> {
        self.check_records()?;
        let mut tags = BTreeSet::from(INFORMATIVE);
        for (tag, _) in &self.others {
            if !tag[0].is_ascii_lowercase() || !tags.insert(*tag) {
                return Err(MovieDefect::Section(*tag));
            }
        }
        if let Manifest::Bound { identity, seats } = &self.manifest {
            if seats.is_empty() || seats.len() != identity.seats.len() {
                return Err(MovieDefect::SeatRows);
            }
        }
        let Some(identity) = self.manifest.identity() else {
            let bare = matches!(self.start, MovieStart::PowerOn { .. })
                && self.anchors.is_empty()
                && self.keyframes.is_empty();
            return if bare {
                Ok(())
            } else {
                Err(MovieDefect::Unbound)
            };
        };
        if matches!(&self.start, MovieStart::Cut(file) if file.identity != *identity) {
            return Err(MovieDefect::Start);
        }
        if !self.in_order(self.anchors.iter().map(|anchor| anchor.at))
            || !self.in_order(self.keyframes.iter().map(|keyframe| keyframe.at))
        {
            return Err(MovieDefect::Position);
        }
        let seats = identity.seats.len();
        if self
            .anchors
            .iter()
            .map(|anchor| anchor.seats.len())
            .chain(self.counters.iter().map(|counters| counters.lag.len()))
            .any(|len| len != seats)
        {
            return Err(MovieDefect::PerSeat);
        }
        Ok(())
    }

    fn check_records(&self) -> Result<(), MovieDefect> {
        let mut turn = self.start.turns();
        for record in self.log.records() {
            if record.turn() < turn {
                return Err(MovieDefect::Records);
            }
            turn = record.turn();
        }
        if turn > self.end {
            return Err(MovieDefect::Records);
        }
        Ok(())
    }

    fn in_order(&self, positions: impl Iterator<Item = Position>) -> bool {
        let mut last = None;
        for at in positions {
            if !self.holds(at) || last.is_some_and(|last| at < last) {
                return false;
            }
            last = Some(at);
        }
        true
    }

    /// The bytes of the movie, always in version 2.
    ///
    /// # Errors
    /// Refuses a movie that [`Self::check`] refuses.
    pub fn encode(&self) -> Result<Vec<u8>, MovieDefect> {
        self.check()?;
        let mut out = Vec::new();
        put_section(&mut out, MANIFEST, |out| self.manifest.put(out));
        put_section(&mut out, START, |out| self.start.put(out));
        put_section(&mut out, LOG, |out| {
            out.extend(self.end.to_be_bytes());
            put_len(out, self.log.records().len());
            for record in self.log.records() {
                put_record(out, record);
            }
        });
        if !self.anchors.is_empty() {
            put_section(&mut out, ANCHORS, |out| put_anchors(out, &self.anchors));
        }
        if !self.keyframes.is_empty() {
            put_section(&mut out, KEYFRAMES, |out| {
                put_keyframes(out, &self.keyframes);
            });
        }
        if let Some(counters) = &self.counters {
            put_section(&mut out, COUNTERS, |out| put_counters(out, counters));
        }
        if !self.metadata.is_empty() {
            put_section(&mut out, METADATA, |out| {
                put_len(out, self.metadata.len());
                for (key, value) in &self.metadata {
                    put_text(out, key);
                    put_text(out, value);
                }
            });
        }
        for (tag, body) in &self.others {
            put_section(&mut out, *tag, |out| out.extend(body));
        }
        Ok(seal(BENCH_MOVIE_MAGIC, BENCH_MOVIE_V2, &out))
    }

    /// Read version 1 or version 2.
    ///
    /// # Errors
    /// Refuses another kind of file, another version, damaged bytes, a binding
    /// section, an entry or an event this build does not know, and parts that
    /// do not fit together.
    pub fn decode(bytes: &[u8]) -> Result<Self, FileError> {
        let versions = [BENCH_MOVIE_VERSION, BENCH_MOVIE_V2];
        let (version, mut from) = open_one_of(BENCH_MOVIE_MAGIC, &versions, bytes)?;
        let movie = if version == BENCH_MOVIE_VERSION {
            read_version_1(&mut from)?
        } else {
            read_version_2(&mut from)?
        };
        from.finish()?;
        movie.consistent().map_err(|_| FileError::Malformed)?;
        Ok(movie)
    }

    /// The part of an encoded version 2 movie that identifies it: from the
    /// magic to the end of the log. The movie digest is its SHA-256, which
    /// this crate does not have.
    ///
    /// # Errors
    /// Refuses a damaged file and one without the binding sections in their
    /// places. Version 1 has no movie digest. The bodies are not read.
    pub fn binding_range(bytes: &[u8]) -> Result<Range<usize>, FileError> {
        let (_, mut from) = open_one_of(BENCH_MOVIE_MAGIC, &[BENCH_MOVIE_V2], bytes)?;
        for tag in BINDING {
            if from.array()? != tag {
                return Err(FileError::Malformed);
            }
            from.bytes()?;
        }
        Ok(0..bytes.len() - size_of::<u64>() - from.0.len())
    }
}

fn put_section(out: &mut Vec<u8>, tag: Tag, put: impl FnOnce(&mut Vec<u8>)) {
    let mut body = Vec::new();
    put(&mut body);
    out.extend(tag);
    put_bytes(out, &body);
}

/// Read a body to its end.
fn whole<'a, T>(
    body: &'a [u8],
    read: impl FnOnce(&mut Reader<'a>) -> Result<T, FileError>,
) -> Result<T, FileError> {
    let mut from = Reader(body);
    let value = read(&mut from)?;
    from.finish()?;
    Ok(value)
}

fn read_version_1(from: &mut Reader<'_>) -> Result<BenchMovie, FileError> {
    let (identity, start) = if from.flag()? {
        let file = BenchFile::read(from)?;
        (file.identity.clone(), MovieStart::Cut(file))
    } else {
        (
            BenchIdentity::read(from)?,
            MovieStart::PowerOn {
                router: read_router(from)?,
            },
        )
    };
    let mut movie = BenchMovie::new(Manifest::Unknown(identity), start);
    (movie.end, movie.log) = read_log(from, BENCH_MOVIE_VERSION)?;
    Ok(movie)
}

fn read_version_2(from: &mut Reader<'_>) -> Result<BenchMovie, FileError> {
    let mut sections = Vec::new();
    let mut tags = BTreeSet::new();
    while !from.0.is_empty() {
        let tag: Tag = from.array()?;
        let body = from.bytes()?;
        if tag[0].is_ascii_uppercase() && !BINDING.contains(&tag) {
            return Err(FileError::UnknownSection(tag));
        }
        if !tag[0].is_ascii_alphabetic() || !tags.insert(tag) {
            return Err(FileError::Malformed);
        }
        sections.push((tag, body));
    }
    let [
        (MANIFEST, manifest),
        (START, start),
        (LOG, log),
        informative @ ..,
    ] = &sections[..]
    else {
        return Err(FileError::Malformed);
    };
    let mut movie = BenchMovie::new(
        whole(manifest, Manifest::read)?,
        whole(start, MovieStart::read)?,
    );
    (movie.end, movie.log) = whole(log, |from| read_log(from, BENCH_MOVIE_V2))?;
    for &(tag, body) in informative {
        match tag {
            ANCHORS => movie.anchors = whole(body, read_anchors)?,
            KEYFRAMES => movie.keyframes = whole(body, read_keyframes)?,
            COUNTERS => movie.counters = Some(whole(body, read_counters)?),
            METADATA => {
                movie.metadata = whole(body, |from| {
                    from.list(|from| Ok((from.text()?, from.text()?)))
                })?;
            }
            // A binding section cannot be here: its tag would be a second one.
            _ => movie.others.push((tag, body.to_vec())),
        }
    }
    Ok(movie)
}

fn read_log(from: &mut Reader<'_>, version: u16) -> Result<(u64, BenchLog), FileError> {
    let end = from.u64()?;
    let records = from.list(|from| read_record(from, version))?;
    // The caller checks the order with the rest of the movie.
    Ok((end, BenchLog::from_ordered(records)))
}

fn put_record(out: &mut Vec<u8>, record: &Record) {
    let (tag, subject) = match record {
        Record::Input { seat, .. } => (1, Some(seat.0)),
        Record::Taint { seat, .. } => (9, Some(seat.0)),
        Record::Bench { event, .. } => match event {
            BenchEvent::Route { player, .. } => (2, Some(*player)),
            BenchEvent::Reset { seat, .. } => (3, Some(seat.0)),
            BenchEvent::Remove { seat } => (4, Some(seat.0)),
            BenchEvent::Hold { .. } => (5, None),
            BenchEvent::Release { .. } => (6, None),
            BenchEvent::Import { seat, .. } => (7, Some(seat.0)),
            BenchEvent::Outside { cable, .. } => (8, Some(*cable)),
        },
    };
    out.push(tag);
    out.extend(record.turn().to_be_bytes());
    out.extend(subject);
    match record {
        Record::Input { event, .. } => encode_event(event, out),
        Record::Taint { reason, .. } => out.push(reason.0),
        Record::Bench { event, .. } => match event {
            BenchEvent::Route { route, .. } => put_route(out, route),
            BenchEvent::Reset { kind, .. } => out.push(match kind {
                ResetKind::Soft => 1,
                ResetKind::PowerOn => 2,
            }),
            BenchEvent::Remove { .. } => {}
            BenchEvent::Hold { seats } | BenchEvent::Release { seats } => {
                put_len(out, seats.len());
                out.extend(seats.iter().map(|seat| seat.0));
            }
            BenchEvent::Import { image, .. } => put_bytes(out, &image.0),
            BenchEvent::Outside { end, value, .. } => {
                out.push(*end);
                out.extend(value.to_be_bytes());
            }
        },
    }
}

fn read_record(from: &mut Reader<'_>, version: u16) -> Result<Record, FileError> {
    let tag = from.u8()?;
    let turn = from.u64()?;
    let event = match tag {
        1 => {
            return Ok(Record::Input {
                turn,
                seat: from.seat()?,
                event: decode_event(&mut from.0).map_err(|error| match error {
                    WireError::Truncated => FileError::Truncated,
                    WireError::UnknownTag(tag) => FileError::UnknownEvent(tag),
                    WireError::Malformed => FileError::Malformed,
                })?,
            });
        }
        2 => BenchEvent::Route {
            player: from.u8()?,
            route: read_route(from)?,
        },
        3 => BenchEvent::Reset {
            seat: from.seat()?,
            kind: match from.u8()? {
                1 => ResetKind::Soft,
                2 => ResetKind::PowerOn,
                _ => return Err(FileError::Malformed),
            },
        },
        4 => BenchEvent::Remove { seat: from.seat()? },
        5 => BenchEvent::Hold {
            seats: from.list(Reader::seat)?,
        },
        6 => BenchEvent::Release {
            seats: from.list(Reader::seat)?,
        },
        7 => BenchEvent::Import {
            seat: from.seat()?,
            image: SeatImage(from.bytes()?.to_vec()),
        },
        8 => BenchEvent::Outside {
            cable: from.u8()?,
            end: from.u8()?,
            value: from.u64()?,
        },
        9 if version >= BENCH_MOVIE_V2 => {
            return Ok(Record::Taint {
                turn,
                seat: from.seat()?,
                reason: TaintReason(from.u8()?),
            });
        }
        _ => return Err(FileError::Malformed),
    };
    Ok(Record::Bench { turn, event })
}
