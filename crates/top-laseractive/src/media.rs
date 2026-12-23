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
