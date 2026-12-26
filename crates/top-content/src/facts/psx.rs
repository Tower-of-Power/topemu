// SPDX-License-Identifier: MPL-2.0
//! Requirements of a `PlayStation` data track. The importer hashes the raw
//! program sectors of track 1 independently of subcode. The same row can
//! therefore report missing subchannel data and still name the set and pad
//! when a sidecar or the CHD supplies it. The full fingerprint continues to
//! identify the mounted medium (ADR-0066).

use serde::Deserialize;

use super::{Catalogue, Fact, Rows};
use crate::{ContentId, MediumScheme, ResidentDisc};

/// Controller required by this release.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Pad {
    Digital,
    Analog,
    DualShock,
}

/// Catalogue membership, independent of the order the user mounts discs.
/// The library number is one-based. A movie's `DiscIndex` is zero-based.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub enum DiscMembership {
    /// Explicitly clear any inherited membership.
    #[serde(rename = "none")]
    Standalone,
    #[serde(untagged)]
    Set { id: String, number: u8, count: u8 },
}

#[derive(Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Fields {
    subchannel: Option<bool>,
    disc_set: Option<DiscMembership>,
    pad: Option<Pad>,
}

impl Fields {
    pub(super) fn validate(&self) -> Result<(), &'static str> {
        if self == &Self::default() {
            return Err("no disc facts");
        }
        if let Some(DiscMembership::Set { id, number, count }) = &self.disc_set
            && (id.trim().is_empty() || *number == 0 || number > count)
        {
            return Err("invalid disc set membership");
        }
        Ok(())
    }
}

/// Requirements never manufacture a sidecar, reorder discs or attach a pad.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PsxFacts<'a> {
    pub subchannel: Option<Fact<'a, bool>>,
    pub disc_set: Option<Fact<'a, &'a DiscMembership>>,
    pub pad: Option<Fact<'a, Pad>>,
}

impl Catalogue {
    /// Resolve the imported disc at an ADR-0066 `DiscIndex`. Only discs
    /// count. The full fingerprint checks the selected medium. A missing
    /// raw track hash or a mismatch leaves all facts unknown.
    #[must_use]
    pub fn psx(&self, content: &ContentId, index: usize, disc: &ResidentDisc) -> PsxFacts<'_> {
        if content.profile.key() == "sony.psx"
            && let Some(medium) = content.media.iter().filter(|m| m.role == "disc").nth(index)
            && medium.scheme == MediumScheme::Fingerprint
            && medium.digest == disc.fingerprint()
            && let Some(hash) = disc.data_track_raw_sha1()
        {
            return self.psx_by_sha1(&hash);
        }
        PsxFacts::default()
    }

    /// Look up [`ResidentDisc::data_track_raw_sha1`]. The 2,352 bytes per
    /// sector include the entire Mode 2 payload and exclude the subchannel.
    #[must_use]
    pub fn psx_by_sha1(&self, hash: &[u8; 20]) -> PsxFacts<'_> {
        let rows = Rows {
            user: self.user.psx.get(hash),
            reviewed: self.reviewed.psx.get(hash),
        };
        PsxFacts {
            subchannel: rows.field(|f| f.subchannel, None),
            disc_set: rows.field(|f| f.disc_set.as_ref(), None),
            pad: rows.field(|f| f.pad, None),
        }
    }
}
