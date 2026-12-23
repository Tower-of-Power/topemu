// SPDX-License-Identifier: MPL-2.0
//! Bench identity (ADR-0040 §2.10, I4).

use alloc::vec::Vec;
use core::num::NonZeroU64;

use top_host_api::Ratio;

use crate::{
    InputRouter, SeatClock, SeatIdentity, SeatIndex,
    wire::{FileError, Reader, put_bytes, put_len, put_route, read_route, xxh64},
};

/// Revision of the turn rule, the time law and the replay order. A change
/// that gives another timeline for the same log raises it.
pub const LAW_REVISION: u16 = 1;

/// A connector as the family names it. The bench compares it and stores it.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ConnectorName(pub [u8; 8]);

/// One seat and its place on the bench.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlacedSeat {
    pub seat: SeatIdentity,
    /// Ticks per second in lowest terms.
    pub rate: Ratio,
    /// Wire tag of the seat's clock domain.
    pub domain: u8,
    pub phase: u64,
}

impl PlacedSeat {
    pub(crate) const fn new(seat: SeatIdentity, clock: &SeatClock) -> Self {
        Self {
            seat,
            rate: clock.rate(),
            domain: clock.domain() as u8,
            phase: clock.phase(),
        }
    }
}

/// Where one end of a cable is plugged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CableEnd {
    Seat {
        seat: SeatIndex,
        connector: ConnectorName,
    },
    /// Something that is not a seat: a modem line or a host device (§2.7,
    /// C9). What arrives there is a bench event.
    Outside {
        name: ConnectorName,
        /// Whether the log records what arrives. A bench with an end that is
        /// not recorded cannot be replayed.
        recorded: bool,
    },
}

/// One fitted cable.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CableIdentity {
    pub kind: [u8; 8],
    /// Revision of the cable's own law.
    pub revision: u32,
    /// Delay in receiver ticks (§2.7, C4).
    pub latency: u64,
    pub ends: Vec<CableEnd>,
}

/// Everything two benches must share before one may load the other's file:
/// what a file cannot restore. The routes and the anchors are state, so they
/// are not here.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BenchIdentity {
    pub law: u16,
    pub seats: Vec<PlacedSeat>,
    pub cables: Vec<CableIdentity>,
}

/// The first part of an identity that differs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdentityMismatch {
    LawRevision,
    SeatCount,
    System(SeatIndex),
    Media(SeatIndex),
    Options(SeatIndex),
    /// The seat's emulation law: behaviour epoch or state schema.
    SeatLaw(SeatIndex),
    /// Rate, clock domain or phase.
    Clock(SeatIndex),
    Cables,
}

impl BenchIdentity {
    /// XXH64 of the canonical bytes, for a handshake or a file name.
    #[must_use]
    pub fn digest(&self) -> u64 {
        let mut bytes = Vec::new();
        self.put(&mut bytes);
        xxh64(&bytes)
    }

    /// Whether a log of this bench holds everything that reaches it.
    #[must_use]
    pub fn replayable(&self) -> bool {
        !self.cables.iter().flat_map(|cable| &cable.ends).any(|end| {
            matches!(
                end,
                CableEnd::Outside {
                    recorded: false,
                    ..
                }
            )
        })
    }

    /// Compare field by field. A match does not rest on the digest.
    ///
    /// # Errors
    /// Names the first difference.
    pub fn check(&self, other: &Self) -> Result<(), IdentityMismatch> {
        use IdentityMismatch as M;
        let same = |equal, mismatch| if equal { Ok(()) } else { Err(mismatch) };
        same(self.law == other.law, M::LawRevision)?;
        same(self.seats.len() == other.seats.len(), M::SeatCount)?;
        for (index, (a, b)) in (0..=u8::MAX)
            .map(SeatIndex)
            .zip(self.seats.iter().zip(&other.seats))
        {
            same(a.seat.system == b.seat.system, M::System(index))?;
            same(a.seat.media == b.seat.media, M::Media(index))?;
            same(a.seat.options == b.seat.options, M::Options(index))?;
            same(a.seat.law == b.seat.law, M::SeatLaw(index))?;
            let clock = |seat: &PlacedSeat| (seat.rate, seat.domain, seat.phase);
            same(clock(a) == clock(b), M::Clock(index))?;
        }
        same(self.cables == other.cables, M::Cables)
    }

    pub(crate) fn put(&self, out: &mut Vec<u8>) {
        out.extend(self.law.to_be_bytes());
        put_len(out, self.seats.len());
        for place in &self.seats {
            put_bytes(out, place.seat.system.as_bytes());
            out.extend(place.seat.media);
            out.extend(place.seat.options);
            out.extend(place.seat.law);
            out.extend(place.rate.numerator.to_be_bytes());
            out.extend(place.rate.denominator.get().to_be_bytes());
            out.push(place.domain);
            out.extend(place.phase.to_be_bytes());
        }
        put_len(out, self.cables.len());
        for cable in &self.cables {
            out.extend(cable.kind);
            out.extend(cable.revision.to_be_bytes());
            out.extend(cable.latency.to_be_bytes());
            put_len(out, cable.ends.len());
            for end in &cable.ends {
                match end {
                    CableEnd::Seat { seat, connector } => {
                        out.extend([0, seat.0]);
                        out.extend(connector.0);
                    }
                    CableEnd::Outside { name, recorded } => {
                        out.push(1);
                        out.extend(name.0);
                        out.push(u8::from(*recorded));
                    }
                }
            }
        }
    }

    pub(crate) fn read(from: &mut Reader<'_>) -> Result<Self, FileError> {
        Ok(Self {
            law: from.u16()?,
            seats: from.list(read_seat)?,
            cables: from.list(|from| {
                Ok(CableIdentity {
                    kind: from.array()?,
                    revision: from.u32()?,
                    latency: from.u64()?,
                    ends: from.list(read_end)?,
                })
            })?,
        })
    }
}

fn read_end(from: &mut Reader<'_>) -> Result<CableEnd, FileError> {
    Ok(if from.flag()? {
        CableEnd::Outside {
            name: ConnectorName(from.array()?),
            recorded: from.flag()?,
        }
    } else {
        CableEnd::Seat {
            seat: from.seat()?,
            connector: ConnectorName(from.array()?),
        }
    })
}

fn read_seat(from: &mut Reader<'_>) -> Result<PlacedSeat, FileError> {
    Ok(PlacedSeat {
        seat: SeatIdentity {
            system: from.text()?,
            media: from.array()?,
            options: from.array()?,
            law: from.array()?,
        },
        rate: Ratio {
            numerator: from.u64()?,
            denominator: NonZeroU64::new(from.u64()?).ok_or(FileError::Malformed)?,
        },
        domain: from.u8()?,
        phase: from.u64()?,
    })
}

pub(crate) fn put_router(out: &mut Vec<u8>, router: &InputRouter) {
    put_len(out, router.routes().len());
    for route in router.routes() {
        put_route(out, route);
    }
}

pub(crate) fn read_router(from: &mut Reader<'_>) -> Result<InputRouter, FileError> {
    from.list(read_route).map(InputRouter::new)
}
