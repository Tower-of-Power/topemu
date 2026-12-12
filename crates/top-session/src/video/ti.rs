// SPDX-License-Identifier: MPL-2.0
//! Version 1 nominal discrete TI colour tables, for software presentation.

use super::{DacProfile, DacTable};
use top_host_api::SourceId;

const SOURCE: SourceId = SourceId(top_core::av::SourceId::DiscreteTiVdp as u32);

pub const TI_COMPOSITE: DacProfile = DacProfile {
    id: "ti-9918a-nominal/1",
    tables: &[DacTable {
        source: SOURCE,
        colour_bits: 4,
        rgb: &COMPOSITE_RGB,
    }],
};

pub const TI_COMPONENT: DacProfile = DacProfile {
    id: "ti-9928a-9929a-nominal/1",
    tables: &[DacTable {
        source: SOURCE,
        colour_bits: 4,
        rgb: &COMPONENT_RGB,
    }],
};

// S-SG-VDP, Palette and signal levels (TI table 2-3). Unit: percentage
// of the black-to-white swing. Index 0 is already composed by the device.
const COMPONENT_LEVELS: [[i32; 3]; 16] = [
    [0, 47, 47],
    [0, 47, 47],
    [53, 7, 20],
    [67, 17, 27],
    [40, 40, 100],
    [53, 43, 93],
    [47, 83, 30],
    [73, 0, 70],
    [53, 93, 27],
    [67, 93, 27],
    [73, 57, 7],
    [80, 57, 17],
    [47, 13, 23],
    [53, 73, 67],
    [80, 47, 47],
    [100, 47, 47],
];

const COMPOSITE_LUMA: [i32; 16] = [
    0, 0, 53, 67, 40, 53, 47, 67, 53, 67, 73, 80, 46, 53, 80, 100,
];

const fn channel(level: i32) -> u8 {
    if level <= 0 {
        0
    } else if level >= 100_000 {
        255
    } else {
        ((level * 255 + 50_000) / 100_000).to_le_bytes()[0]
    }
}

const fn nominal_rgb(composite: bool) -> [u32; 16] {
    let mut table = [0; 16];
    let mut index = 0;
    while index < table.len() {
        let [y, red_difference, blue_difference] = COMPONENT_LEVELS[index];
        // Nominal presentation assumes the same decoded colour differences
        // for the two output parts. Composite uses the 9918A luma. Neither
        // table describes a measured SG/SC encoder or capture chain.
        let y = if composite { COMPOSITE_LUMA[index] } else { y };
        let r = y + red_difference - 47;
        let b = y + blue_difference - 47;
        let g = ((1000 * y - 299 * r - 114 * b) * 1000) / 587;
        table[index] = u32::from_be_bytes([0, channel(r * 1000), channel(g), channel(b * 1000)]);
        index += 1;
    }
    table
}

const COMPOSITE_RGB: [u32; 16] = nominal_rgb(true);
const COMPONENT_RGB: [u32; 16] = nominal_rgb(false);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nominal_rgb_v1_all_indices() {
        assert_eq!(
            COMPOSITE_RGB,
            [
                0x0000_0000,
                0x0000_0000,
                0x0021_c842,
                0x005e_dc78,
                0x0054_55ed,
                0x007d_76fc,
                0x00d4_524d,
                0x0033_dde6,
                0x00fc_5554,
                0x00ff_7978,
                0x00d4_c154,
                0x00e6_ce80,
                0x001f_ad38,
                0x00c9_5bba,
                0x00cc_cccc,
                0x00ff_ffff,
            ]
        );
        assert_eq!(
            COMPONENT_RGB,
            [
                0x0000_0000,
                0x0000_0000,
                0x0021_c842,
                0x005e_dc78,
                0x0054_55ed,
                0x007d_76fc,
                0x00d4_524d,
                0x0042_ecf5,
                0x00fc_5554,
                0x00ff_7978,
                0x00d4_c154,
                0x00e6_ce80,
                0x0021_b03b,
                0x00c9_5bba,
                0x00cc_cccc,
                0x00ff_ffff,
            ]
        );
    }
}
