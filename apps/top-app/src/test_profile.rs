// SPDX-License-Identifier: MPL-2.0
use top_session::{DacProfile, DacTable};

// Deliberately artificial colours exercise all packed codes, including the
// intensity bits. This profile is available only by explicit script request.
#[allow(clippy::large_stack_arrays)]
const fn palette() -> [u32; 16384] {
    let mut rgb = [0; 16384];
    let mut code = 0;
    while code < 16384u32 {
        rgb[code as usize] = (((code * 37) & 255) << 16)
            | (((code * 19 + 79) & 255) << 8)
            | ((code * 11 + 43) & 255);
        code += 1;
    }
    rgb
}

pub const SYNTHETIC: DacProfile = DacProfile {
    id: "app-test/1",
    tables: &[DacTable {
        source: top_host_api::SourceId(0),
        colour_bits: 12,
        rgb: &palette(),
    }],
};
