// SPDX-License-Identifier: MPL-2.0
//! The bench file (ADR-0040 §2.10, I1 to I3).
//!
//! One file holds the whole bench at one bench cut. Each seat's image is that
//! seat's ordinary user state, unmodified.
//!
//! ```text
//! file      := "TOPB" version:u16 identity state checksum:u64
//! identity  := law:u16 seats:list(seat) cables:list(cable)
//! seat      := system:bytes media:32 options:32 law:16 numerator:u64
//!              denominator:u64 domain:u8 phase:u64
//! cable     := kind:8 revision:u32 latency:u64 ends:list(seat:u8 connector:8)
//! router    := list(route)
//! route     := 1 seat:u8 port:u8
//!            | 2 list(seat:u8 port:u8)
//!            | 3 seat:u8 port:u8 map:16*u16
//! state     := turns:u64 router list(place) records:list(bytes)
//! place     := 0 | 1 edge:u64 ticks:u64 (0 | 1 held:u64) image:bytes
//! list(x)   := count:u64 x*
//! bytes     := length:u64 byte*
//! ```
//!
//! Integers are big-endian. The state holds one entry per seat of the
//! identity, `0` for a removed one, and one record per cable. The checksum is
//! XXH64 with seed 0 over everything before it.
//!
//! The layout is append-only. `schemas/bench.lock` pins the digest of
//! [`BENCH_FILE_LAYOUT`] and a golden test pins the bytes. A change of layout
//! takes a new version and a new row.

use alloc::vec::Vec;

use crate::{
    BenchIdentity, InputRouter, SeatImage,
    identity::{put_router, read_router},
    wire::{FileError, Reader, open, put_bytes, put_len, seal},
};

pub const BENCH_FILE_MAGIC: [u8; 4] = *b"TOPB";
pub const BENCH_FILE_VERSION: u16 = 1;

/// The grammar of the module header on one line. Its XXH64 is the digest in
/// `schemas/bench.lock`.
pub const BENCH_FILE_LAYOUT: &str = "law:u16 \
seats:[system:bytes media:32 options:32 law:16 numerator:u64 denominator:u64 domain:u8 phase:u64] \
cables:[kind:8 revision:u32 latency:u64 ends:[seat:u8 connector:8]] \
turns:u64 router:[1 seat:u8 port:u8|2 [seat:u8 port:u8]|3 seat:u8 port:u8 map:16*u16] \
seats:[0|1 edge:u64 ticks:u64 held:[0|1 turn:u64] image:bytes] records:[bytes]";

/// One seat at a bench cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SeatState {
    /// The seat's cut on its own grid.
    pub edge: u64,
    /// Where that cut stands: own ticks since bench power-on.
    pub ticks: u64,
    /// The turn counter when the seat was held, `None` if it runs.
    pub held: Option<u64>,
    pub image: SeatImage,
}

/// A bench at one bench cut.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BenchFile {
    pub identity: BenchIdentity,
    pub turns: u64,
    /// The routes at this cut.
    pub router: InputRouter,
    /// One entry per seat of the identity, `None` for a removed seat.
    pub seats: Vec<Option<SeatState>>,
    /// One record per cable of the identity.
    pub cables: Vec<Vec<u8>>,
}

impl BenchFile {
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut body = Vec::new();
        self.put(&mut body);
        seal(BENCH_FILE_MAGIC, BENCH_FILE_VERSION, &body)
    }

    /// # Errors
    /// Refuses another kind of file, another version, damaged bytes and a
    /// state that does not have one entry per seat and per cable.
    pub fn decode(bytes: &[u8]) -> Result<Self, FileError> {
        let mut from = open(BENCH_FILE_MAGIC, BENCH_FILE_VERSION, bytes)?;
        let file = Self::read(&mut from)?;
        from.finish()?;
        Ok(file)
    }

    pub(crate) fn read(from: &mut Reader<'_>) -> Result<Self, FileError> {
        let file = Self {
            identity: BenchIdentity::read(from)?,
            turns: from.u64()?,
            router: read_router(from)?,
            seats: from.list(|from| {
                Ok(if from.flag()? {
                    Some(SeatState {
                        edge: from.u64()?,
                        ticks: from.u64()?,
                        held: if from.flag()? {
                            Some(from.u64()?)
                        } else {
                            None
                        },
                        image: SeatImage(from.bytes()?.to_vec()),
                    })
                } else {
                    None
                })
            })?,
            cables: from.list(|from| Ok(from.bytes()?.to_vec()))?,
        };
        if file.seats.len() != file.identity.seats.len()
            || file.cables.len() != file.identity.cables.len()
        {
            return Err(FileError::Malformed);
        }
        Ok(file)
    }

    pub(crate) fn put(&self, out: &mut Vec<u8>) {
        self.identity.put(out);
        out.extend(self.turns.to_be_bytes());
        put_router(out, &self.router);
        put_len(out, self.seats.len());
        for seat in &self.seats {
            match seat {
                None => out.push(0),
                Some(state) => {
                    out.push(1);
                    out.extend(state.edge.to_be_bytes());
                    out.extend(state.ticks.to_be_bytes());
                    out.push(u8::from(state.held.is_some()));
                    out.extend(state.held.iter().flat_map(|turn| turn.to_be_bytes()));
                    put_bytes(out, &state.image.0);
                }
            }
        }
        put_len(out, self.cables.len());
        for record in &self.cables {
            put_bytes(out, record);
        }
    }
}
