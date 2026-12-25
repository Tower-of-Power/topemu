// SPDX-License-Identifier: MPL-2.0
//! Shared `LaserDisc` side manifest rows for movie recording and replay
//! (ADR-0042 §2.4).
//!
//! Both `LaserActive` PAC families — the NEC PAC (`launch::pce`) and the Sega
//! Mega LD (`mld`) — call this module so they emit identical `"ld_side"` rows:
//!
//! | Part | Content |
//! | --- | --- |
//! | `media` `ld_side` | ordered `LaserDisc` sides, `DigestScheme::Fingerprint` = `top_laseractive::manifest_digest(&[side])`, size = `lead_out * (2352 + 96)` |
//!
//! `top-laseractive` is a chip crate and cannot depend on `top-workbench`, so
//! this helper lives under `top-runtime::launch`.

use sha2::{Digest as _, Sha256};
use top_content::mmi::MmiSet;
use top_core::{FrameSource as _, LdFormat, LdSide};
use top_workbench::{DigestScheme, Medium};

/// Role name of a `LaserDisc` side in a movie manifest.
pub const LD_SIDE: &str = "ld_side";

/// Single-side manifest digest matching `top_laseractive::manifest_digest(&[side])`.
///
/// The digest covers sequence, side number, CAV/CLV format, region counts, side
/// identity, digital and analog identities/digests, video identity, and VBI
/// table digest, so no separate `"mmi"` row is needed.
#[must_use]
pub fn side_digest(side: &LdSide) -> [u8; 32] {
    let mut hash = Sha256::new();
    let mut field = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    field(b"mld-manifest-v1");
    field(&1u64.to_le_bytes());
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
    hash.finalize().into()
}

/// Normalized digital-stream byte length matching `top_pce::cd::medium` and
/// `Parameters::install_ld`.
#[must_use]
pub fn side_size(side: &LdSide) -> u64 {
    u64::from(side.digital.lead_out()) * (2352 + 96)
}

/// `(digest, size)` pair for one `LaserDisc` side.
#[must_use]
pub fn side_identity(side: &LdSide) -> ([u8; 32], u64) {
    (side_digest(side), side_size(side))
}

/// Build ordered `"ld_side"` manifest rows from precomputed `(digest, size)`
/// pairs.
#[must_use]
pub fn side_media(sides: &[([u8; 32], u64)]) -> Vec<Medium> {
    sides
        .iter()
        .copied()
        .map(|(digest, size)| Medium {
            role: LD_SIDE.into(),
            scheme: DigestScheme::Fingerprint,
            digest,
            size,
        })
        .collect()
}

/// Convert admitted sides from an [`MmiSet`] in boot order.
#[must_use]
pub fn sides_from_mmi(media: &MmiSet) -> Vec<LdSide> {
    media.sides().iter().map(LdSide::from).collect()
}

/// Build ordered `"ld_side"` manifest rows directly from an [`MmiSet`].
#[must_use]
pub fn side_media_from_mmi(media: &MmiSet) -> Vec<Medium> {
    let ids: Vec<_> = sides_from_mmi(media).iter().map(side_identity).collect();
    side_media(&ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_mmi() -> (tempfile::TempDir, MmiSet) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ld-manifest.mmi");
        let spec = top_mmi_synth::MmiSpec::two_side_reversed_cav_clv();
        top_mmi_synth::write_mmi_to_path(&path, &spec).unwrap();
        let set = MmiSet::open(&path, dir.path()).unwrap();
        (dir, set)
    }

    #[test]
    fn side_media_emits_ordered_ld_side_fingerprints() {
        let (_dir, set) = synth_mmi();
        let sides = sides_from_mmi(&set);
        let rows = side_media_from_mmi(&set);
        assert_eq!(rows.len(), sides.len());
        assert_eq!(rows.len(), 2);
        for (row, side) in rows.iter().zip(&sides) {
            assert_eq!(row.role, LD_SIDE);
            assert_eq!(row.scheme, DigestScheme::Fingerprint);
            assert_eq!(row.digest, side_digest(side));
            assert_eq!(row.size, u64::from(side.digital.lead_out()) * (2352 + 96));
        }
        assert_ne!(rows[0].digest, rows[1].digest);
    }

    #[test]
    fn side_digest_matches_mld_manifest_v1_and_tracks_video_identity() {
        let (_dir, set) = synth_mmi();
        let side = sides_from_mmi(&set).into_iter().next().unwrap();
        let original = side_digest(&side);

        let mut h = Sha256::new();
        let mut field = |bytes: &[u8]| {
            h.update((bytes.len() as u64).to_le_bytes());
            h.update(bytes);
        };
        field(b"mld-manifest-v1");
        field(&1u64.to_le_bytes());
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
        let expected: [u8; 32] = h.finalize().into();
        assert_eq!(original, expected);

        let mut altered = side;
        altered.video_identity[0] ^= 1;
        assert_ne!(side_digest(&altered), original);
    }
}
