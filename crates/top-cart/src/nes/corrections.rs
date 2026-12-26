// SPDX-License-Identifier: MPL-2.0
//! Full-payload NES metadata corrections under ADR-0015 A-SG and ADR-0029 §6.2.
//!
//! The raw-only [HEADERLESS] table pairs SHA-256 of PRG followed by CHR
//! with measured chip lengths and the board fields from the project's
//! matching NES 2.0 envelopes. See `corrections/headerless.rs` for the measurements.
//! Only [TABLE] can correct an image that already has an envelope.

#![deny(clippy::float_arithmetic)]

mod headerless;
pub use headerless::HEADERLESS;

use sha2::{Digest, Sha256};

use super::container::{HardwareFields, RomChips};

/// The evidence tier and its review record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Evidence {
    /// A physical board record or equivalent evidence confirms the wiring.
    BoardEvidence,
    /// Provisional, repeatable failure and recovery under the same inputs.
    /// Promote on PCB confirmation, replace when a structural rule covers the
    /// case, or remove when the comparison stops reproducing.
    Compatibility {
        build: &'static str,
        failure: &'static str,
        recovery: &'static str,
        unknown: &'static str,
    },
}

/// Verified split of a headerless image into consecutive PRG and CHR ROM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HeaderlessLayout {
    pub prg_bytes: usize,
    pub chr_bytes: usize,
}

/// A correction owns only the hardware fields it lists.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Correction {
    /// Full canonical SHA-256, PRG followed by CHR, with no envelope bytes.
    pub payload_sha256: [u8; 32],
    pub evidence: Evidence,
    pub tracking_issue: u32,
    pub source: &'static str,
    pub reason: &'static str,
    pub fields: HardwareFields,
    /// A verified raw-dump layout can identify a headerless cartridge.
    pub headerless: Option<HeaderlessLayout>,
}

/// Corrections to images that already carry a header.
pub static TABLE: &[Correction] = &[];

/// Size can request a complete read. Only a full digest can select a board.
#[must_use]
pub fn needs_headerless_digest(len: u64) -> bool {
    HEADERLESS.iter().any(|row| {
        row.headerless
            .is_some_and(|layout| (layout.prg_bytes + layout.chr_bytes) as u64 == len)
    })
}

#[cfg(feature = "identify")]
pub(crate) fn known_headerless(bytes: &[u8], len: u64) -> bool {
    bytes.len() as u64 == len
        && needs_headerless_digest(len)
        && lookup(HEADERLESS, Sha256::digest(bytes).into()).is_ok_and(|rows| {
            rows.board
                .and_then(|row| row.headerless)
                .is_some_and(|layout| layout.prg_bytes + layout.chr_bytes == bytes.len())
        })
}

/// Required UI/log label for provisional choices.
pub const COMPATIBILITY_LABEL: &str = "chosen by compatibility exception";

/// A table authoring error for a matching payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TableError {
    MissingProvenance,
    EmptyCorrection,
    InvalidField,
    InvalidHeaderlessLayout,
    DuplicateTier,
}

/// Matching entries ordered by evidence strength. Both may supply distinct fields.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Matches<'a> {
    pub board: Option<&'a Correction>,
    pub compatibility: Option<&'a Correction>,
}

/// Find and validate the matching rows for a canonical payload.
///
/// # Errors
/// Returns a bad evidence record, invalid field/layout, or duplicate tier.
pub fn lookup(table: &[Correction], digest: [u8; 32]) -> Result<Matches<'_>, TableError> {
    let mut matches = Matches::default();
    for row in table.iter().filter(|row| row.payload_sha256 == digest) {
        validate(row)?;
        let slot = match row.evidence {
            Evidence::BoardEvidence => &mut matches.board,
            Evidence::Compatibility { .. } => &mut matches.compatibility,
        };
        if slot.replace(row).is_some() {
            return Err(TableError::DuplicateTier);
        }
    }
    Ok(matches)
}

fn validate(row: &Correction) -> Result<(), TableError> {
    if row.tracking_issue == 0 || row.source.trim().is_empty() || row.reason.trim().is_empty() {
        return Err(TableError::MissingProvenance);
    }
    if let Evidence::Compatibility {
        build,
        failure,
        recovery,
        unknown,
    } = row.evidence
        && [build, failure, recovery, unknown]
            .iter()
            .any(|field| field.trim().is_empty())
    {
        return Err(TableError::MissingProvenance);
    }
    let fields = &row.fields;
    if *fields == HardwareFields::default() {
        return Err(TableError::EmptyCorrection);
    }
    if fields.mapper.is_some_and(|value| value > 4095)
        || fields.submapper.is_some_and(|value| value > 15)
        || fields
            .default_expansion_device
            .is_some_and(|value| value > 127)
    {
        return Err(TableError::InvalidField);
    }
    if let Some(layout) = row.headerless
        && (row.evidence != Evidence::BoardEvidence
            || fields.mapper.is_none()
            || layout.prg_bytes == 0
            || layout.prg_bytes.checked_add(layout.chr_bytes).is_none())
    {
        return Err(TableError::InvalidHeaderlessLayout);
    }
    Ok(())
}

pub(super) fn payload_sha256(chips: &RomChips<'_>) -> [u8; 32] {
    let mut hash = Sha256::new();
    for chip in chips.prg.iter().chain(&chips.chr) {
        hash.update(chip);
    }
    hash.finalize().into()
}
