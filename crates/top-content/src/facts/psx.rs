// SPDX-License-Identifier: MPL-2.0
//! Requirements of a single `PlayStation` pressing. These describe what to
//! look for. The disc importer supplies actual subchannel data and the host
//! constructs the ordered disc set and connects controllers.

use serde::Deserialize;

use super::{Catalogue, Fact, Rows};
use crate::{ContentId, MediumScheme};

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
#[derive(Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DiscMembership {
    pub id: String,
    pub number: u8,
    pub count: u8,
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
        if let Some(set) = &self.disc_set
            && (set.id.trim().is_empty() || set.number == 0 || set.number > set.count)
        {
            return Err("invalid disc set membership");
        }
        Ok(())
    }
}

/// Requirements never manufacture a sidecar, reorder discs or attach a pad.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct PsxFacts<'a> {
    pub subchannel: Option<Fact<'a, bool>>,
    pub disc_set: Option<Fact<'a, &'a DiscMembership>>,
    pub pad: Option<Fact<'a, Pad>>,
}

impl Catalogue {
    /// Resolve the disc at an ADR-0066 `DiscIndex`. Only discs count.
    /// A different system, absent disc or wrong digest scheme has no match.
    #[must_use]
    pub fn psx(&self, content: &ContentId, index: usize) -> PsxFacts<'_> {
        if content.profile.key() == "sony.psx"
            && let Some(disc) = content.media.iter().filter(|m| m.role == "disc").nth(index)
            && disc.scheme == MediumScheme::Fingerprint
        {
            return self.psx_by_fingerprint(&disc.digest);
        }
        PsxFacts::default()
    }

    /// Look up the canonical fingerprint of one imported disc, including
    /// applied overlays. The playlist and firmware are never part of the key.
    #[must_use]
    pub fn psx_by_fingerprint(&self, fingerprint: &[u8; 32]) -> PsxFacts<'_> {
        let rows = Rows {
            user: self.user.psx.get(fingerprint),
            reviewed: self.reviewed.psx.get(fingerprint),
        };
        PsxFacts {
            subchannel: rows.field(|f| f.subchannel, None),
            disc_set: rows.field(|f| f.disc_set.as_ref(), None),
            pad: rows.field(|f| f.pad, None),
        }
    }
}
