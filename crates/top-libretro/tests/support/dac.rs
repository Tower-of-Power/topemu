// SPDX-License-Identifier: MPL-2.0
//! Artificial colours to make coordinate and packing errors visible in L1.

use top_host_api::SourceId;
use top_session::{DacProfile, DacTable};

#[allow(clippy::large_stack_arrays)] // Evaluated at compile time only.
const fn palette() -> [u32; 4 * 4096] {
    let mut table = [0; 4 * 4096];
    let mut code = 0u32;
    while code < 16384 {
        // Keep low bits set so the two packed formats exercise truncation.
        table[code as usize] = ((code.wrapping_mul(47) & 255) << 16)
            | ((code.wrapping_mul(23).wrapping_add(127) & 255) << 8)
            | (code.wrapping_mul(13).wrapping_add(241) & 255);
        code += 1;
    }
    table
}

pub const SYNTHETIC: DacProfile = DacProfile {
    id: "loopback/1",
    tables: &[DacTable {
        source: SourceId(0),
        colour_bits: 12,
        rgb: &palette(),
    }],
};
