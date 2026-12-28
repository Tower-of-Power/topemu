// SPDX-License-Identifier: MPL-2.0
//! Compare caller-selected ranges of normalized Neo Geo M1 storage.
//! Absolute offsets have no part in the digest. Sliding by one byte keeps
//! relocated code comparable. Only the whole-range hash includes all padding.
//! These are local research hints with no effect on machine behaviour.

use alloc::vec::Vec;
use sha2::{Digest, Sha256};

/// Covers window selection, digest format, scoring and classification.
pub const ALGORITHM_REVISION: u32 = 1;
pub const WINDOW_BYTES: usize = 16;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fingerprint {
    pub length: usize,
    pub sha256: [u8; 32],
    // Sorted, distinct digests. A manifest never needs the underlying M1 bytes.
    windows: Vec<[u8; 32]>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Classification {
    ExactMatch,
    Similar,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Comparison {
    pub classification: Classification,
    pub shared_windows: usize,
    /// Intersection divided by the smaller set size, rounded down.
    /// Empty sets have no overlap evidence and score zero.
    pub overlap_basis_points: u16,
}

impl Fingerprint {
    #[must_use]
    pub fn new(bytes: &[u8]) -> Self {
        let mut windows: Vec<[u8; 32]> = bytes
            .windows(WINDOW_BYTES)
            .filter(|w| *w != [0; WINDOW_BYTES] && *w != [0xff; WINDOW_BYTES])
            .map(|w| Sha256::digest(w).into())
            .collect();
        windows.sort_unstable();
        windows.dedup();
        Self {
            length: bytes.len(),
            sha256: Sha256::digest(bytes).into(),
            windows,
        }
    }

    /// Accept only a canonical set with a possible count for this range.
    /// The caller checks the revision. Digests are claims by the manifest owner.
    #[must_use]
    pub fn from_manifest(length: usize, sha256: [u8; 32], windows: Vec<[u8; 32]>) -> Option<Self> {
        (length > 0
            && windows.len() <= length.saturating_sub(WINDOW_BYTES - 1)
            && windows.is_sorted_by(|a, b| a < b))
        .then_some(Self {
            length,
            sha256,
            windows,
        })
    }

    #[must_use]
    pub fn windows(&self) -> &[[u8; 32]] {
        &self.windows
    }

    /// Containment lets a truncated reference score highly. Require enough
    /// distinct evidence to avoid calling one common instruction tail similar.
    #[must_use]
    pub fn compare(&self, other: &Self) -> Comparison {
        let (small, large) = if self.windows.len() <= other.windows.len() {
            (&self.windows, &other.windows)
        } else {
            (&other.windows, &self.windows)
        };
        let shared_windows = small
            .iter()
            .filter(|w| large.binary_search(w).is_ok())
            .count();
        let score = (shared_windows as u128 * 10_000)
            .checked_div(small.len() as u128)
            .unwrap_or(0);
        let classification = if !small.is_empty() && self == other {
            Classification::ExactMatch
        } else if shared_windows >= 16 && score >= 5000 {
            Classification::Similar
        } else {
            Classification::Unknown
        };
        Comparison {
            classification,
            shared_windows,
            overlap_basis_points: u16::try_from(score).unwrap_or(0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Classification::{ExactMatch, Similar, Unknown};

    #[test]
    fn driver_exact_hash_and_distinct_sliding_windows() {
        let driver: Vec<_> = (1..=96).collect();
        let original = Fingerprint::new(&driver);
        assert_eq!(original.windows().len(), 81);
        assert_eq!(
            original.compare(&Fingerprint::new(&driver)).classification,
            ExactMatch
        );
        assert_eq!(Fingerprint::new(&[1; 64]).windows().len(), 1);
        assert_eq!(original.compare(&original).overlap_basis_points, 10_000);
    }

    #[test]
    fn driver_relocation_padding_and_truncation_are_only_similar() {
        let driver: Vec<_> = (1..=96).collect();
        let original = Fingerprint::new(&driver);
        let mut rotated = driver.clone();
        rotated.rotate_left(35);
        let moved = original.compare(&Fingerprint::new(&rotated));
        assert_eq!(moved.classification, Similar);
        assert_eq!(moved.shared_windows, 66);
        assert_eq!(moved.overlap_basis_points, 8148);
        let padded = [&[0; 31][..], &driver, &[0xff; 64]].concat();
        for other in [Fingerprint::new(&padded), Fingerprint::new(&driver[..48])] {
            let comparison = original.compare(&other);
            assert_eq!(comparison, other.compare(&original));
            assert_eq!(comparison.classification, Similar);
            assert_eq!(comparison.overlap_basis_points, 10_000);
            assert_ne!(original.sha256, other.sha256);
        }
    }

    #[test]
    fn driver_similarity_needs_half_the_smaller_set() {
        let bytes: Vec<u8> = (1..=48).collect();
        let original = Fingerprint::new(&bytes);
        let mut changed = bytes.clone();
        changed[31..].reverse();
        let below = original.compare(&Fingerprint::new(&changed));
        assert_eq!(below.shared_windows, 16);
        assert_eq!(below.classification, Unknown);
        let half = original.compare(&Fingerprint::new(&changed[..47]));
        assert_eq!(half.overlap_basis_points, 5000);
        assert_eq!(half.classification, Similar);
    }

    #[test]
    fn driver_padding_short_or_unrelated_evidence_stays_unknown() {
        let driver: Vec<_> = (1..=96).collect();
        let original = Fingerprint::new(&driver);
        let unrelated: Vec<_> = (101..=196).collect();
        let different = original.compare(&Fingerprint::new(&unrelated));
        assert_eq!(different.classification, Unknown);
        assert_eq!(different.shared_windows, 0);
        for bytes in [&[0; 80][..], &[0xff; 80], &driver[..15], &[]] {
            let empty = Fingerprint::new(bytes);
            assert!(empty.windows().is_empty());
            assert_eq!(empty.compare(&empty).classification, Unknown);
            assert_eq!(empty.compare(&original).overlap_basis_points, 0);
        }
        assert_eq!(
            original
                .compare(&Fingerprint::new(&driver[..30]))
                .classification,
            Unknown
        );
        assert_eq!(
            original
                .compare(&Fingerprint::new(&driver[..31]))
                .classification,
            Similar
        );
    }
}
