// SPDX-License-Identifier: MPL-2.0
//! Firmware rows of the `LaserActive` NEC PAC and the console each one selects.
//!
//! The register bank, the player and the specification are in `top_pce::ld`.
//! The rows stay here because they name `CdRegion`, which belongs to the Mega
//! CD crate, and a PC Engine crate must not depend on that family.

use sha2::{Digest, Sha256};

use super::{PceBase, PceMapper, PceProfile, PceRegion, PceRevision};
use crate::CdRegion;

pub(super) use top_pce::ld::Pac;
pub use top_pce::ld::{
    COMPOSITE_LINE_OFFSET, COMPOSITE_LINES, COMPOSITE_VCE_SAMPLE, COMPOSITE_WIDTH, LD_INPUT_OFFSET,
    LD_OUTPUT_OFFSET, LD_REGISTER_COUNT, LdBoot, LdBootMedia, NEC_PAC_BIOS_LEN,
};

/// One boot ROM row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NecPac {
    pub name: &'static str,
    pub region: CdRegion,
    pub crc32: u32,
    pub sha256: [u8; 32],
}

/// Known NEC PAC boot ROMs, in the preference order of quirk 25.
pub const NEC_PACS: [NecPac; 3] = [
    NecPac {
        name: "PAC-N10",
        region: CdRegion::Usa,
        crc32: 0x0122_3dd5,
        sha256: [
            0x0e, 0x87, 0xa3, 0x38, 0x5a, 0x27, 0xb3, 0xa4, 0xca, 0xc5, 0x19, 0x34, 0x81, 0x9b,
            0x7e, 0xef, 0xa5, 0xb3, 0xd6, 0x90, 0x76, 0x8d, 0x24, 0x95, 0x63, 0x38, 0x38, 0x48,
            0x8c, 0xd0, 0xe2, 0xe4,
        ],
    },
    NecPac {
        name: "PAC-N1",
        region: CdRegion::Japan,
        crc32: 0xa8cb_694c,
        sha256: [
            0x45, 0x93, 0x25, 0x69, 0x0a, 0x45, 0x8b, 0xae, 0xbd, 0x77, 0x49, 0x5c, 0x91, 0xe3,
            0x7c, 0x4d, 0xdd, 0xfd, 0xd5, 0x42, 0xba, 0x13, 0xa8, 0x21, 0xce, 0x95, 0x4e, 0x5b,
            0xb2, 0x45, 0x62, 0x7f,
        ],
    },
    NecPac {
        name: "PCE-LP1",
        region: CdRegion::Japan,
        crc32: 0x7611_6a02,
        sha256: [
            0x3f, 0x43, 0xb3, 0xb5, 0x77, 0x11, 0x7d, 0x84, 0x00, 0x2e, 0x99, 0xcb, 0x0b, 0xae,
            0xb9, 0x7b, 0x0d, 0x65, 0xb1, 0xd7, 0x0b, 0x4a, 0xda, 0xdc, 0x68, 0x81, 0x71, 0x85,
            0xc6, 0xa6, 0x87, 0xf0,
        ],
    },
];

/// Identify a headerless NEC PAC boot image by content.
#[must_use]
pub fn identify_nec_pac(rom: &[u8]) -> Option<NecPac> {
    if rom.len() != NEC_PAC_BIOS_LEN {
        return None;
    }
    let sha: [u8; 32] = Sha256::digest(rom).into();
    NEC_PACS.into_iter().find(|row| row.sha256 == sha)
}

/// Console wiring selected by the fitted NEC PAC.
#[must_use]
pub fn nec_pac_profile(region: CdRegion) -> PceProfile {
    let (base, region, revision) = if region == CdRegion::Usa {
        (
            PceBase::TurboGrafx16,
            PceRegion::UnitedStates,
            PceRevision::Huc6280A,
        )
    } else {
        (PceBase::PcEngine, PceRegion::Japan, PceRevision::Huc6280)
    };
    PceProfile {
        base,
        region,
        revision,
        mapper: PceMapper::LinearFlat512,
        ..PceProfile::default()
    }
}

#[cfg(test)]
mod tests;
