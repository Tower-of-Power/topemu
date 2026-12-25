// SPDX-License-Identifier: MPL-2.0
//! Version 1 of the colours of the Odyssey² family, for software
//! presentation (U-4185).
//!
//! The index is what the video chip puts on its colour lines: b0 red, b1
//! green, b2 blue, b3 bright. No data sheet, service manual or measurement of
//! our own gives the RGB values, so the whole table is provisional.
//!
//! The values are the "RF" table of the reference emulator's driver
//! (reference 1), its default for every model of the family with an 8244 or
//! an 8245. That driver marks thirteen of them as calibrated against a real
//! Videopac and gives neither the console, the set nor the method:
//! confidence `single-source`. The other three carry no mark there:
//! confidence `assumed`.
//!
//! The same project has a second reading, the "RGB" table of the chip's
//! digital outputs before any encoder (reference 2). It has two levels per
//! output, `$B6` with `$00` for the dim colours and `$FF` with `$49` for the
//! bright ones. It fits a console with an RGB socket and is recorded here
//! only.
//!
//! | Index | Colour | Version 1 | Confidence | Other reading |
//! | --- | --- | --- | --- | --- |
//! | 0 | black | `000000` | assumed | `000000` |
//! | 1 | red | `790000` | single-source | `B60000` |
//! | 2 | green | `006D07` | single-source | `00B600` |
//! | 3 | khaki | `77670B` | single-source | `B6B600` |
//! | 4 | blue | `1A37BE` | single-source | `0000B6` |
//! | 5 | violet | `94309F` | single-source | `B600B6` |
//! | 6 | blue-green | `2AAABE` | single-source | `00B6B6` |
//! | 7 | light grey | `CECECE` | assumed | `B6B6B6` |
//! | 8 | grey | `676767` | single-source | `494949` |
//! | 9 | light red | `C75151` | single-source | `FF4949` |
//! | 10 | light green | `56C469` | single-source | `49FF49` |
//! | 11 | light yellow | `C6B86A` | single-source | `FFFF49` |
//! | 12 | light blue | `5C80F6` | single-source | `4949FF` |
//! | 13 | light violet | `DC84E8` | single-source | `FF49FF` |
//! | 14 | light blue-green | `77E6EB` | single-source | `49FFFF` |
//! | 15 | white | `FFFFFF` | assumed | `FFFFFF` |
//!
//! ## References
//!
//! 1. MAME `43299ee947b34307404b8c726a19cefd1357d1ad`,
//!    `src/mame/philips/odyssey2.cpp:269-291`.
//! 2. MAME, same commit, `src/devices/video/i8244.cpp:118-141`.

use super::{DacProfile, DacTable};
use top_host_api::SourceId;

pub const ODYSSEY2_RGBI: DacProfile = DacProfile {
    id: "odyssey2-rgbi-v1",
    tables: &[DacTable {
        source: SourceId(top_core::av::SourceId::I8244 as u32),
        colour_bits: 4,
        rgb: &[
            0x0000_0000,
            0x0079_0000,
            0x0000_6d07,
            0x0077_670b,
            0x001a_37be,
            0x0094_309f,
            0x002a_aabe,
            0x00ce_cece,
            0x0067_6767,
            0x00c7_5151,
            0x0056_c469,
            0x00c6_b86a,
            0x005c_80f6,
            0x00dc_84e8,
            0x0077_e6eb,
            0x00ff_ffff,
        ],
    }],
};
