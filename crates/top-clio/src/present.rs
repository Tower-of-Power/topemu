// SPDX-License-Identifier: MPL-2.0
//! Host presentation profile for the native CLIO RGB888 tap (ADR-0005 §3.2,
//! ADR-0026). The three components use the same versioned identity table.

use top_bus::av::{PixelCode, SourceId};

/// Stable host profile name.
pub const PRESENTATION_PROFILE: &str = "tdo-clio-rgb888";
/// Revision of the host profile.
pub const PRESENTATION_LUT_VERSION: u16 = 1;

#[allow(clippy::cast_lossless, reason = "const fn integer widening")]
const fn identity() -> [u8; 256] {
    let mut table = [0; 256];
    let mut component = 0u8;
    loop {
        table[component as usize] = component;
        if component == u8::MAX {
            return table;
        }
        component += 1;
    }
}

/// Version 1 component mapping from encoder-input code to host RGB8.
pub const PRESENTATION_RGB8_LUT_V1: [u8; 256] = identity();

/// Projects a native CLIO code through the version 1 profile. Validate both
/// the field identity and the pixel tag (ADR-0030).
#[must_use]
pub fn pixel_to_rgb8(source: SourceId, code: PixelCode) -> Option<[u8; 3]> {
    if source != SourceId::TdoClio {
        return None;
    }
    Some(
        code.rgb_components(source)?
            .map(|v| PRESENTATION_RGB8_LUT_V1[usize::from(v)]),
    )
}
