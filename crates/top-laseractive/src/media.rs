// SPDX-License-Identifier: MPL-2.0
//! Immutable inputs for one side of an admitted Mega LD set.

use alloc::sync::Arc;
use sha2::{Digest, Sha256};

use crate::VbiTable;
use top_disc::{CdMedia, FrameSource};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LdFormat {
    Cav,
    Clv,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LdRegions {
    pub lead_in: u32,
    pub active: u32,
    pub lead_out: u32,
}

impl LdRegions {
    #[must_use]
    pub fn total(self) -> Option<u32> {
        self.lead_in
            .checked_add(self.active)?
            .checked_add(self.lead_out)
    }
}

/// A side's digital and analog channels, resident field codes and QON identity.
/// The host retains the indexed picture source and supplies its admitted side digest.
#[derive(Clone)]
pub struct LdSide {
    pub sequence: u32,
    pub side: u32,
    pub format: LdFormat,
    pub regions: LdRegions,
    pub digital: Arc<CdMedia>,
    pub analog: Arc<dyn FrameSource>,
    pub vbi: VbiTable,
    pub video_identity: [u8; 32],
    pub identity: [u8; 32],
}

impl LdSide {
    pub fn valid(&self) -> bool {
        self.digital.fingerprint().is_some()
            && !self.digital.tracks().is_empty()
            && self.regions.active != 0
            && self
                .regions
                .total()
                .is_some_and(|count| count as usize == self.vbi.pictures().len())
    }
}

pub fn manifest_digest(sides: &[LdSide]) -> [u8; 32] {
    let mut hash = Sha256::new();
    let mut field = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    field(b"mld-manifest-v1");
    field(&(sides.len() as u64).to_le_bytes());
    for side in sides {
        field(&side.sequence.to_le_bytes());
        field(&side.side.to_le_bytes());
        field(&[u8::from(side.format == LdFormat::Clv)]);
        field(&side.regions.lead_in.to_le_bytes());
        field(&side.regions.active.to_le_bytes());
        field(&side.regions.lead_out.to_le_bytes());
        field(&side.identity);
        field(&side.digital.identity());
        field(&side.digital.media_digest());
        field(&side.analog.identity());
        field(&side.analog.media_digest());
        field(&side.video_identity);
        field(&side.vbi.digest());
    }
    hash.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_media::{digital, side, sides, vbi};

    #[test]
    fn side_admission_rejects_incomplete_media() {
        assert!(side(LdFormat::Cav).valid());
        assert!(side(LdFormat::Clv).valid());
        let rejected = |change: fn(&mut LdSide)| {
            let mut side = side(LdFormat::Cav);
            change(&mut side);
            !side.valid()
        };
        // No importer fingerprint, no tracks, no active picture.
        assert!(rejected(|s| s.digital = Arc::new(digital())));
        assert!(rejected(|s| {
            s.digital = Arc::new(CdMedia::default().with_fingerprint([1; 32]));
        }));
        assert!(rejected(|s| {
            s.regions.lead_in += s.regions.active;
            s.regions.active = 0;
        }));
        // The field codes must cover the three regions exactly.
        let count = side(LdFormat::Cav).regions.total().unwrap();
        for wrong in [count - 1, count + 1] {
            let mut side = side(LdFormat::Cav);
            side.vbi = vbi(wrong);
            assert!(!side.valid());
        }
        assert!(rejected(|s| s.regions.lead_out = u32::MAX));
    }

    #[test]
    fn manifest_digest_binds_format_order_and_field_codes() {
        let digest = |change: fn(&mut LdSide)| {
            let mut sides = sides();
            change(&mut sides[0]);
            manifest_digest(&sides)
        };
        let base = manifest_digest(&sides());
        assert_eq!(digest(|_| {}), base);
        assert_ne!(digest(|s| s.format = LdFormat::Clv), base);
        assert_ne!(digest(|s| s.sequence = 1), base);
        assert_ne!(digest(|s| s.vbi = vbi(1)), base);
        assert_ne!(manifest_digest(&[]), base);

        let first = side(LdFormat::Cav);
        let second = side(LdFormat::Clv);
        assert_ne!(
            manifest_digest(&[first.clone(), second.clone()]),
            manifest_digest(&[second, first])
        );
    }
}
