// SPDX-License-Identifier: MPL-2.0
//! Media identification: override, payload SHA-1, CART header, heuristic,
//! then typed ambiguity (module header quirks 4–6).

use alloc::{format, string::String};
use sha1::{Digest, Sha1};

use super::{Fact, Scheme, lookup_sha1};

const HEADER_LEN: usize = 16;
const TRAILER_LEN: usize = 24;
const SIXTEEN: [Scheme; 2] = [Scheme::Linear16TwoChip, Scheme::Linear16OneChip];
const FORTY: [Scheme; 2] = [Scheme::BountyBob, Scheme::BountyBobFixedFirst];

/// Which rung of the precedence chose the scheme.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Provenance {
    Override,
    Hash,
    Header,
    Heuristic,
}

/// Why a recognized CART header contributes no mapper evidence.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeaderRejection {
    ReservedNotZero,
    UnsupportedType(u32),
    Length,
    Checksum,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeaderEvidence {
    Absent,
    Valid(Scheme),
    Rejected(HeaderRejection),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Resolution<'a> {
    pub scheme: Scheme,
    pub provenance: Provenance,
    /// The input without its CART envelope.
    pub payload: &'a [u8],
    /// Lowercase hex SHA-1 of `payload`.
    pub sha1: String,
    pub fact: Option<Fact>,
    pub header: HeaderEvidence,
    /// The catalogue or a valid header names another scheme.
    pub conflicting_hints: bool,
}

impl Resolution<'_> {
    /// Check the hash claim against the actual normalized bytes and concrete
    /// catalogue scheme. Resolution fields are also used as host metadata.
    #[must_use]
    pub fn has_catalogued_scheme(&self) -> bool {
        self.provenance == Provenance::Hash
            && catalogue_fact(self.payload, &format!("{:x}", Sha1::digest(self.payload)))
                .and_then(|fact| fact.scheme)
                == Some(self.scheme)
    }
}

fn catalogue_fact(payload: &[u8], sha1: &str) -> Option<Fact> {
    lookup_sha1(sha1).filter(|fact| fact.payload_bytes == payload.len())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResolveError {
    TruncatedHeader,
    InvalidOverride {
        scheme: Scheme,
        payload_len: usize,
    },
    UnsupportedSize {
        payload_len: usize,
    },
    Ambiguous {
        candidates: &'static [Scheme],
        payload_len: usize,
    },
}

impl core::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TruncatedHeader => f.write_str("truncated CART header"),
            Self::InvalidOverride {
                scheme,
                payload_len,
            } => write!(
                f,
                "cartridge type {} cannot hold {payload_len} bytes",
                scheme.cart_type()
            ),
            Self::UnsupportedSize { payload_len } => {
                write!(f, "no Atari 5200 cartridge type holds {payload_len} bytes")
            }
            Self::Ambiguous {
                candidates,
                payload_len,
            } => {
                write!(f, "ambiguous {payload_len}-byte cartridge, choose type")?;
                for (i, scheme) in candidates.iter().enumerate() {
                    let joiner = if i == 0 { " " } else { " or " };
                    write!(f, "{joiner}{}", scheme.cart_type())?;
                }
                Ok(())
            }
        }
    }
}

impl core::error::Error for ResolveError {}

const fn shape_len(len: u64) -> bool {
    matches!(
        len,
        0x1000 | 0x2000 | 0x4000 | 0x8000 | 0xa000 | 0x1_0000 | 0x2_0000 | 0x4_0000 | 0x8_0000
    )
}

/// Whether an archive scan must read past the ordinary prefix to hash a
/// possible 5200 image, raw or behind a CART header.
#[must_use]
pub const fn needs_full_digest(len: u64) -> bool {
    len > crate::identify::HEAD as u64
        && (shape_len(len) || shape_len(len.saturating_sub(HEADER_LEN as u64)))
}

fn split(input: &[u8]) -> Result<(&[u8], HeaderEvidence), ResolveError> {
    if !input.starts_with(b"CART") {
        return Ok((input, HeaderEvidence::Absent));
    }
    let (header, payload) = input
        .split_at_checked(HEADER_LEN)
        .ok_or(ResolveError::TruncatedHeader)?;
    let word = |at: usize| {
        u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    let checksum = payload
        .iter()
        .fold(0u32, |sum, &byte| sum.wrapping_add(u32::from(byte)));
    let evidence = match Scheme::from_cart_type(word(4)) {
        _ if word(12) != 0 => HeaderEvidence::Rejected(HeaderRejection::ReservedNotZero),
        None => HeaderEvidence::Rejected(HeaderRejection::UnsupportedType(word(4))),
        Some(scheme) if scheme.payload_len() != payload.len() => {
            HeaderEvidence::Rejected(HeaderRejection::Length)
        }
        Some(_) if word(8) != checksum => HeaderEvidence::Rejected(HeaderRejection::Checksum),
        Some(scheme) => HeaderEvidence::Valid(scheme),
    };
    Ok((payload, evidence))
}

/// Identify one selected, uncompressed member of the 5200 family. Every host
/// entry point calls this and none reinterprets an accepted payload.
///
/// # Errors
/// Returns a typed error for a truncated envelope, an override or length no
/// scheme can hold, or evidence that leaves two candidates.
pub fn resolve(input: &[u8], explicit: Option<Scheme>) -> Result<Resolution<'_>, ResolveError> {
    let (payload, header) = split(input)?;
    let sha1 = format!("{:x}", Sha1::digest(payload));
    let fact = catalogue_fact(payload, &sha1);
    let by_hash = fact.and_then(|fact| fact.scheme);
    let by_header = match header {
        HeaderEvidence::Valid(scheme) => Some(scheme),
        _ => None,
    };
    let (scheme, provenance) = choose(explicit, by_hash, by_header, payload)?;
    let conflicting_hints = [by_hash, by_header]
        .into_iter()
        .flatten()
        .any(|hint| hint != scheme);
    Ok(Resolution {
        scheme,
        provenance,
        payload,
        sha1,
        fact,
        header,
        conflicting_hints,
    })
}

fn choose(
    explicit: Option<Scheme>,
    by_hash: Option<Scheme>,
    by_header: Option<Scheme>,
    payload: &[u8],
) -> Result<(Scheme, Provenance), ResolveError> {
    let payload_len = payload.len();
    if let Some(scheme) = explicit {
        return if scheme.payload_len() == payload_len {
            Ok((scheme, Provenance::Override))
        } else {
            Err(ResolveError::InvalidOverride {
                scheme,
                payload_len,
            })
        };
    }
    if let Some(scheme) = by_hash {
        return Ok((scheme, Provenance::Hash));
    }
    if let Some(scheme) = by_header {
        return Ok((scheme, Provenance::Header));
    }
    let ambiguous = |candidates| ResolveError::Ambiguous {
        candidates,
        payload_len,
    };
    let scheme = match payload_len {
        0x1000 => Scheme::Linear4,
        0x2000 => Scheme::Linear8,
        0x4000 => sixteen(payload).ok_or_else(|| ambiguous(&SIXTEEN))?,
        0x8000 => Scheme::Linear32,
        0xa000 => forty(payload).ok_or_else(|| ambiguous(&FORTY))?,
        0x1_0000 => Scheme::SuperCart64,
        0x2_0000 => Scheme::SuperCart128,
        0x4_0000 => Scheme::SuperCart256,
        0x8_0000 => Scheme::SuperCart512,
        _ => return Err(ResolveError::UnsupportedSize { payload_len }),
    };
    Ok((scheme, Provenance::Heuristic))
}

/// The 16 KiB wiring: hardware stores at the entry point, then the spread of
/// absolute jump targets.
fn sixteen(payload: &[u8]) -> Option<Scheme> {
    let entry = u16::from_le_bytes([payload[0x3ffe], payload[0x3fff]]);
    let [two, one] = SIXTEEN.map(|scheme| hardware_stores(payload, scheme, entry));
    let favoured = |count: usize, other: usize| count > 4 && count > 2 * other;
    if favoured(one, two) {
        return Some(Scheme::Linear16OneChip);
    }
    if favoured(two, one) {
        return Some(Scheme::Linear16TwoChip);
    }
    let mut windows = [0usize; 4];
    for code in payload[..payload.len() - TRAILER_LEN].windows(3) {
        let target = u16::from_le_bytes([code[1], code[2]]);
        if matches!(code[0], 0x20 | 0x4c) && (0x4000..0xc000).contains(&target) {
            windows[usize::from((target - 0x4000) >> 13)] += 1;
        }
    }
    let lopsided = |a: usize, b: usize| a.max(b) > 0 && a.max(b) >= 2 * a.min(b);
    let [w0, w1, w2, w3] = windows;
    let one = lopsided(w0, w2) && lopsided(w1, w3);
    let two = lopsided(w0, w1) && lopsided(w2, w3);
    match (one, two) {
        (true, false) => Some(Scheme::Linear16OneChip),
        (false, true) => Some(Scheme::Linear16TwoChip),
        _ => None,
    }
}

/// Count stores to chip registers and OS vectors in the 256 bytes at `entry`.
fn hardware_stores(payload: &[u8], scheme: Scheme, entry: u16) -> usize {
    let byte = |at: u32| {
        u16::try_from(at)
            .ok()
            .and_then(|address| scheme.linear_offset(address))
            .map(|offset| payload[offset])
    };
    let end = u32::from(entry) + 256;
    let (mut pc, mut stores) = (u32::from(entry), 0);
    while let Some(opcode) = byte(pc) {
        let next = pc + instruction_len(opcode);
        if next > end {
            break;
        }
        if matches!(opcode, 0x8c | 0x8d | 0x8e | 0x99 | 0x9d)
            && let (Some(low), Some(high)) = (byte(pc + 1), byte(pc + 2))
            && matches!(
                u16::from_le_bytes([low, high]),
                0xc000..=0xc01f | 0xe800..=0xe80f | 0xd400..=0xd40f | 0x0200..=0x020d
            )
        {
            stores += 1;
        }
        pc = next;
    }
    stores
}

/// NMOS 6502 instruction length, undocumented opcodes included.
const fn instruction_len(opcode: u8) -> u32 {
    match opcode {
        0x20 => 3,
        0x00 | 0x40 | 0x60 | 0x02 | 0x22 | 0x42 | 0x62 => 1,
        _ => match opcode & 0x1f {
            0x08 | 0x0a | 0x12 | 0x18 | 0x1a => 1,
            0x0c..=0x0f | 0x19 | 0x1b..=0x1f => 3,
            _ => 2,
        },
    }
}

/// The 40 KiB order: the only layout with a believable boot trailer.
fn forty(payload: &[u8]) -> Option<Scheme> {
    let boots = |end: usize| {
        let trailer = &payload[end - TRAILER_LEN..end];
        let glyph = |byte: &u8| byte & 0x3f;
        let digit = |g: u8| (0x10..=0x19).contains(&g);
        let title = &trailer[..20];
        let named = title.iter().all(|b| glyph(b) <= 0x3a)
            && title
                .iter()
                .filter(|&b| digit(glyph(b)) || glyph(b) >= 0x21)
                .count()
                >= 4
            && trailer[20..22].iter().all(|b| digit(glyph(b)));
        let diagnostic = trailer[21] == 0xff;
        let entry = u16::from_le_bytes([trailer[22], trailer[23]]);
        (named || diagnostic) && matches!(entry, 0x4000..=0x5fff | 0x8000..=0xbfff)
    };
    match (boots(0xa000), boots(0x2000)) {
        (true, false) => Some(Scheme::BountyBob),
        (false, true) => Some(Scheme::BountyBobFixedFirst),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
