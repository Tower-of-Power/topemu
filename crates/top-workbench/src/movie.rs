// SPDX-License-Identifier: MPL-2.0
//! The bench movie (ADR-0040 §2.10, I5).
//!
//! A movie is a starting cut and the log from there. It plays on a bench of
//! the same identity and reproduces every seat's state.
//!
//! ```text
//! movie  := "TOPM" version:u16 start end:u64 list(record) checksum:u64
//! start  := 0 identity router
//!         | 1 identity state
//! record := 1 turn:u64 seat:u8 event
//!         | 2 turn:u64 player:u8 route
//!         | 3 turn:u64 seat:u8 (1 | 2)
//!         | 4 turn:u64 seat:u8
//!         | 5 turn:u64 list(seat:u8)
//!         | 6 turn:u64 list(seat:u8)
//!         | 7 turn:u64 seat:u8 image:bytes
//!         | 8 turn:u64 cable:u8 end:u8 value:u64
//! ```
//!
//! `identity`, `router`, `route` and `state` are those of the bench file, and
//! `event` is that of [`top_host_api::wire`]. The records are an input, a
//! change of route, a reset (soft or power-on), a removal, a hold, a release,
//! an import and a value from outside the bench. `end` is the number of completed turns when the recording
//! stopped.
//!
//! The layout is append-only and pinned like the bench file's. A new event
//! tag does not change it: an older build refuses that event by its tag.

use alloc::vec::Vec;

use top_host_api::{
    ResetKind,
    wire::{WireError, decode_event, encode_event},
};

use crate::{
    Bench, BenchEvent, BenchFile, BenchIdentity, BenchLog, InputRouter, LoadError, Record, Replay,
    Seat, SeatImage,
    identity::{put_router, read_router},
    wire::{FileError, Reader, open, put_bytes, put_len, put_route, read_route, seal},
};

pub const BENCH_MOVIE_MAGIC: [u8; 4] = *b"TOPM";
pub const BENCH_MOVIE_VERSION: u16 = 1;

/// The grammar of the module header on one line. Its XXH64 is the digest in
/// `schemas/bench.lock`.
pub const BENCH_MOVIE_LAYOUT: &str = "start:0 identity router|1 file:1 end:u64 \
records:[1 turn:u64 seat:u8 event|2 turn:u64 player:u8 route|3 turn:u64 seat:u8 kind:1|2|4 turn:u64 seat:u8|5 turn:u64 [seat:u8]|6 turn:u64 [seat:u8]|7 turn:u64 seat:u8 image:bytes|8 turn:u64 cable:u8 end:u8 value:u64]";

/// Where a movie begins.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MovieStart {
    /// Before the first turn. A seat need not be able to encode there.
    PowerOn {
        identity: BenchIdentity,
        router: InputRouter,
    },
    Cut(BenchFile),
}

impl MovieStart {
    #[must_use]
    pub const fn turns(&self) -> u64 {
        match self {
            Self::PowerOn { .. } => 0,
            Self::Cut(file) => file.turns,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BenchMovie {
    pub start: MovieStart,
    /// Completed turns when the recording stopped.
    pub end: u64,
    /// Every record from `start` to `end`.
    pub log: BenchLog,
}

/// Why a movie cannot play on this bench.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlayError {
    /// The movie begins at power-on and the bench has already run or taken
    /// an event.
    NotAtPowerOn,
    /// The bench has an end outside whose arrivals are not recorded.
    NotReplayable,
    Load(LoadError),
}

impl BenchMovie {
    /// Put the bench at the movie's start and return the log to feed it.
    ///
    /// # Errors
    /// Refuses a bench with another identity or in the wrong place.
    pub fn play<S: Seat>(&self, bench: &mut Bench<S>) -> Result<Replay<'_>, PlayError> {
        if !bench.identity().replayable() {
            return Err(PlayError::NotReplayable);
        }
        match &self.start {
            MovieStart::Cut(file) => {
                bench.load(file).map_err(PlayError::Load)?;
            }
            MovieStart::PowerOn { identity, router } => bench.power_on_as(identity, router)?,
        }
        Ok(Replay::new(&self.log))
    }

    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match &self.start {
            MovieStart::PowerOn { identity, router } => {
                out.push(0);
                identity.put(&mut out);
                put_router(&mut out, router);
            }
            MovieStart::Cut(file) => {
                out.push(1);
                file.put(&mut out);
            }
        }
        out.extend(self.end.to_be_bytes());
        put_len(&mut out, self.log.records().len());
        for record in self.log.records() {
            put_record(&mut out, record);
        }
        seal(BENCH_MOVIE_MAGIC, BENCH_MOVIE_VERSION, &out)
    }

    /// # Errors
    /// Refuses another kind of file, another version, damaged bytes, an event
    /// this build does not know and records out of order.
    pub fn decode(bytes: &[u8]) -> Result<Self, FileError> {
        let mut from = open(BENCH_MOVIE_MAGIC, BENCH_MOVIE_VERSION, bytes)?;
        let start = if from.flag()? {
            MovieStart::Cut(BenchFile::read(&mut from)?)
        } else {
            MovieStart::PowerOn {
                identity: BenchIdentity::read(&mut from)?,
                router: read_router(&mut from)?,
            }
        };
        let end = from.u64()?;
        let records = from.list(read_record)?;
        from.finish()?;
        let mut turn = start.turns();
        for record in &records {
            if record.turn() < turn {
                return Err(FileError::Malformed);
            }
            turn = record.turn();
        }
        if turn > end {
            return Err(FileError::Malformed);
        }
        Ok(Self {
            start,
            end,
            log: BenchLog::from_ordered(records),
        })
    }
}

fn put_record(out: &mut Vec<u8>, record: &Record) {
    let (tag, subject) = match record {
        Record::Input { seat, .. } => (1, Some(seat.0)),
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

fn read_record(from: &mut Reader<'_>) -> Result<Record, FileError> {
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
        _ => return Err(FileError::Malformed),
    };
    Ok(Record::Bench { turn, event })
}
