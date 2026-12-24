// SPDX-License-Identifier: MPL-2.0
//! Colours of the Channel F, for software presentation. The values and what is
//! known about them are in `top_channelf::video` (U-4081).

use super::{DacProfile, DacTable};
use top_core::channelf::Colour;
use top_host_api::SourceId;

pub(crate) const CHANNELF_COLOURS: DacProfile = DacProfile {
    id: "channelf-community/1",
    tables: &[DacTable {
        source: SourceId(top_core::av::SourceId::ChannelfCells as u32),
        colour_bits: 3,
        rgb: &RGB,
    }],
};

const RGB: [u32; 8] = {
    let mut table = [0; 8];
    let mut index = 0;
    while index < table.len() {
        let [red, green, blue] = Colour::ALL[index].rgb();
        table[index] = u32::from_be_bytes([0, red, green, blue]);
        index += 1;
    }
    table
};
