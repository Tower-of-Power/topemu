// SPDX-License-Identifier: MPL-2.0
//! Colours of the Intellivision video chip, for software presentation. The
//! values and what is known about them are in `top_stic::palette` (U-4313).

use super::{DacProfile, DacTable};
use top_host_api::SourceId;

pub(crate) const STIC_NTSC: DacProfile = DacProfile {
    id: "stic-ntsc-community/1",
    tables: &[DacTable {
        source: SourceId(top_core::av::SourceId::Stic as u32),
        colour_bits: 4,
        rgb: &RGB,
    }],
};

const RGB: [u32; 16] = {
    let mut table = [0; 16];
    let mut index = 0;
    while index < table.len() {
        let [red, green, blue] = top_core::intv::stic::palette::NTSC[index];
        table[index] = u32::from_be_bytes([0, red, green, blue]);
        index += 1;
    }
    table
};
