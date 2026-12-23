// SPDX-License-Identifier: MPL-2.0
//! Resolution of original payload bytes before any cartridge wiring transform.

use alloc::vec::Vec;
use core::fmt;
use sha1::{Digest, Sha1};
use sha2::Sha256;

use super::{Geometry, Scheme};
use crate::{a5200, cart_envelope, identify::Family};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Provenance {
    Override,
    Hash,
    Header,
    Heuristic,
}

/// An exact catalogue fact supplied by the content layer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fact {
    pub sha1: [u8; 20],
    pub payload_len: usize,
    pub type_id: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeaderRejection {
    ReservedNotZero,
    Length,
    Checksum,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeaderEvidence {
    Absent,
    Valid {
        type_id: u32,
    },
    Rejected {
        type_id: u32,
        reason: HeaderRejection,
    },
}

impl HeaderEvidence {
    fn valid_type(self) -> Option<u32> {
        match self {
            Self::Valid { type_id } => Some(type_id),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Resolution<'a> {
    pub scheme: Scheme,
    pub geometry: Geometry,
    pub provenance: Provenance,
    pub payload: &'a [u8],
    pub sha1: [u8; 20],
    pub sha256: [u8; 32],
    pub header: HeaderEvidence,
    pub conflicting_hints: bool,
}

/// The family candidates when raw bytes have no definitive family evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CandidateFamily {
    Atari8Bit,
    Other(Family),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResolveError {
    TruncatedHeader,
    UnsupportedScheme {
        type_id: u32,
        header: HeaderEvidence,
    },
    InvalidOverride {
        type_id: u32,
        payload_len: usize,
        header: HeaderEvidence,
    },
    InvalidPayloadSize {
        payload_len: usize,
        header: HeaderEvidence,
    },
    AmbiguousScheme {
        candidates: Vec<u32>,
        payload_len: usize,
        header: HeaderEvidence,
    },
    AmbiguousFamily {
        candidates: Vec<CandidateFamily>,
        header: HeaderEvidence,
    },
}

impl fmt::Display for ResolveError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TruncatedHeader => out.write_str("truncated CART header"),
            Self::UnsupportedScheme { type_id, .. } => {
                write!(out, "unsupported Atari XEGS cartridge type {type_id}")
            }
            Self::InvalidOverride {
                type_id,
                payload_len,
                ..
            } => {
                write!(
                    out,
                    "cartridge type {type_id} cannot hold {payload_len} bytes"
                )
            }
            Self::InvalidPayloadSize { payload_len, .. } => {
                write!(
                    out,
                    "no Atari XEGS cartridge type holds {payload_len} bytes"
                )
            }
            Self::AmbiguousScheme {
                candidates,
                payload_len,
                ..
            } => {
                write!(
                    out,
                    "ambiguous {payload_len}-byte cartridge, choose a type from {candidates:?}"
                )
            }
            Self::AmbiguousFamily { candidates, .. } => {
                out.write_str("choose the cartridge system from ")?;
                for (i, candidate) in candidates.iter().enumerate() {
                    if i != 0 {
                        out.write_str(", ")?;
                    }
                    out.write_str(match candidate {
                        CandidateFamily::Atari8Bit => "Atari XEGS",
                        CandidateFamily::Other(family) => family.label(),
                    })?;
                }
                Ok(())
            }
        }
    }
}

impl core::error::Error for ResolveError {}

fn candidates(payload_len: usize) -> Vec<u32> {
    let mut ids: Vec<_> = Scheme::ALL
        .iter()
        .filter(|scheme| scheme.geometry().bytes == payload_len)
        .map(|&scheme| scheme.cart_type())
        .collect();
    ids.sort_unstable();
    ids
}

fn expected_len(type_id: u32) -> Option<usize> {
    Scheme::from_cart_type(type_id).map(|scheme| scheme.geometry().bytes)
}

fn header_evidence(header: Option<cart_envelope::Header>, payload: &[u8]) -> HeaderEvidence {
    let Some(header) = header else {
        return HeaderEvidence::Absent;
    };
    let type_id = header.type_id;
    let expected = expected_len(type_id)
        .or_else(|| a5200::Scheme::from_cart_type(type_id).map(a5200::Scheme::payload_len));
    let reason = if header.reserved != 0 {
        HeaderRejection::ReservedNotZero
    } else if expected.is_some_and(|expected| expected != payload.len()) {
        HeaderRejection::Length
    } else if !header.checksum_matches(payload) {
        HeaderRejection::Checksum
    } else {
        return HeaderEvidence::Valid { type_id };
    };
    HeaderEvidence::Rejected { type_id, reason }
}

/// Resolve a member whose family has already been selected as Atari XEGS.
/// Supply catalogue facts with a unique scheme per payload digest and size.
///
/// # Errors
/// Returns the typed reason when the evidence cannot select a supported scheme.
pub fn resolve<'a>(
    input: &'a [u8],
    explicit: Option<u32>,
    facts: &[Fact],
) -> Result<Resolution<'a>, ResolveError> {
    resolve_with_family_candidates(input, explicit, facts, &[])
}

/// Also carry competing family candidates from the content scanner. This
/// only affects the heuristic, after a manual choice, exact catalogue match
/// and valid CART evidence have had a chance to resolve the payload.
///
/// # Errors
/// In addition to scheme errors, reports competing family candidates for a
/// possible A8 payload without stronger evidence.
pub fn resolve_with_family_candidates<'a>(
    input: &'a [u8],
    explicit: Option<u32>,
    facts: &[Fact],
    other_families: &[Family],
) -> Result<Resolution<'a>, ResolveError> {
    Evidence::read(input, facts)?.choose(explicit, other_families)
}

/// Family and optional board choice for Atari CART envelopes or raw payloads.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AtariChoice {
    #[default]
    Auto,
    Xegs(Option<u32>),
    Atari5200(Option<a5200::Scheme>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AtariResolution<'a> {
    Xegs(Resolution<'a>),
    Atari5200(a5200::Resolution<'a>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AtariResolveError {
    Xegs(ResolveError),
    Atari5200(a5200::ResolveError),
}

impl fmt::Display for AtariResolveError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Xegs(error) => fmt::Display::fmt(error, out),
            Self::Atari5200(error) => fmt::Display::fmt(error, out),
        }
    }
}

impl core::error::Error for AtariResolveError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        Some(match self {
            Self::Xegs(error) => error,
            Self::Atari5200(error) => error,
        })
    }
}

/// Identify a complete Atari cartridge member in the XEGS / 5200 namespace.
/// This entry point is independent of which systems the application exposes.
///
/// # Errors
/// Returns the owning resolver's typed error, including family ambiguity when
/// both systems accept the payload geometry without a hash or header match.
pub fn resolve_atari_cartridge<'a>(
    input: &'a [u8],
    choice: AtariChoice,
    xegs_facts: &[Fact],
) -> Result<AtariResolution<'a>, AtariResolveError> {
    match choice {
        AtariChoice::Atari5200(scheme) => {
            return a5200::resolve(input, scheme)
                .map(AtariResolution::Atari5200)
                .map_err(AtariResolveError::Atari5200);
        }
        AtariChoice::Xegs(scheme) => {
            return resolve(input, scheme, xegs_facts)
                .map(AtariResolution::Xegs)
                .map_err(AtariResolveError::Xegs);
        }
        AtariChoice::Auto => {}
    }
    let xegs = Evidence::read(input, xegs_facts).map_err(AtariResolveError::Xegs)?;
    let choose_xegs = |families: &[Family]| {
        xegs.choose(None, families)
            .map(AtariResolution::Xegs)
            .map_err(AtariResolveError::Xegs)
    };
    if xegs.by_hash.is_some() {
        return choose_xegs(&[]);
    }
    let atari5200 = a5200::resolve(input, None);
    let resolve_5200 = |result: Result<_, _>| {
        result
            .map(AtariResolution::Atari5200)
            .map_err(AtariResolveError::Atari5200)
    };
    if atari5200.as_ref().is_ok_and(|resolution| {
        matches!(
            resolution.provenance,
            a5200::Provenance::Hash | a5200::Provenance::Header
        )
    }) {
        return resolve_5200(atari5200);
    }
    match atari5200 {
        Ok(_) | Err(a5200::ResolveError::Ambiguous { .. }) => {
            match choose_xegs(&[Family::Atari5200]) {
                Err(AtariResolveError::Xegs(ResolveError::InvalidPayloadSize { .. })) => {
                    resolve_5200(atari5200)
                }
                result => result,
            }
        }
        Err(_) => choose_xegs(&[]),
    }
}

struct Evidence<'a> {
    payload: &'a [u8],
    header: HeaderEvidence,
    sha1: [u8; 20],
    by_hash: Option<u32>,
}

impl<'a> Evidence<'a> {
    fn read(input: &'a [u8], facts: &[Fact]) -> Result<Self, ResolveError> {
        let (payload, envelope) =
            cart_envelope::split(input).map_err(|_| ResolveError::TruncatedHeader)?;
        let payload_len = payload.len();
        let header = header_evidence(envelope, payload);
        let sha1 = Sha1::digest(payload).into();
        let by_hash = facts
            .iter()
            .find(|fact| {
                fact.sha1 == sha1
                    && fact.payload_len == payload_len
                    && expected_len(fact.type_id).is_none_or(|expected| expected == payload_len)
            })
            .map(|fact| fact.type_id);
        Ok(Self {
            payload,
            header,
            sha1,
            by_hash,
        })
    }

    fn choose(
        &self,
        explicit: Option<u32>,
        other_families: &[Family],
    ) -> Result<Resolution<'a>, ResolveError> {
        let Self {
            payload,
            header,
            sha1,
            by_hash,
        } = *self;
        let payload_len = payload.len();
        let by_header = header.valid_type();
        let (type_id, provenance) = if let Some(type_id) = explicit {
            if expected_len(type_id).is_some_and(|expected| expected != payload_len) {
                return Err(ResolveError::InvalidOverride {
                    type_id,
                    payload_len,
                    header,
                });
            }
            (type_id, Provenance::Override)
        } else if let Some(type_id) = by_hash {
            (type_id, Provenance::Hash)
        } else if let Some(type_id) = by_header {
            (type_id, Provenance::Header)
        } else {
            (
                heuristic(payload_len, header, other_families)?,
                Provenance::Heuristic,
            )
        };
        let scheme = Scheme::from_cart_type(type_id)
            .ok_or(ResolveError::UnsupportedScheme { type_id, header })?;
        Ok(Resolution {
            scheme,
            geometry: scheme.geometry(),
            provenance,
            payload,
            sha1,
            sha256: Sha256::digest(payload).into(),
            header,
            conflicting_hints: [by_hash, by_header]
                .into_iter()
                .flatten()
                .any(|hint| hint != type_id),
        })
    }
}

fn heuristic(
    payload_len: usize,
    header: HeaderEvidence,
    other_families: &[Family],
) -> Result<u32, ResolveError> {
    let candidates = candidates(payload_len);
    if !candidates.is_empty() && !other_families.is_empty() {
        let mut candidates = alloc::vec![CandidateFamily::Atari8Bit];
        for &family in other_families {
            let other = CandidateFamily::Other(family);
            if !candidates.contains(&other) {
                candidates.push(other);
            }
        }
        return Err(ResolveError::AmbiguousFamily { candidates, header });
    }
    match candidates.as_slice() {
        [] => Err(ResolveError::InvalidPayloadSize {
            payload_len,
            header,
        }),
        [id] => Ok(*id),
        _ => Err(ResolveError::AmbiguousScheme {
            candidates,
            payload_len,
            header,
        }),
    }
}
