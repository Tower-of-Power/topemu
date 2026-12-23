// SPDX-License-Identifier: MPL-2.0
//! `LaserActive` NEC PAC, under the names the assembly uses.
//!
//! The register bank, the player, the firmware rows and the specification are
//! in `top_pce::ld`. The test here is the one that needs a whole console.

pub(super) use top_pce::ld::Pac;
pub use top_pce::ld::{
    COMPOSITE_LINE_OFFSET, COMPOSITE_LINES, COMPOSITE_VCE_SAMPLE, COMPOSITE_WIDTH, LD_INPUT_OFFSET,
    LD_OUTPUT_OFFSET, LD_REGISTER_COUNT, LdBoot, LdBootMedia, NEC_PAC_BIOS_LEN, NEC_PACS, NecPac,
    NecPacRegion, identify_nec_pac, nec_pac_profile,
};

#[cfg(test)]
mod tests;
