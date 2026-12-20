// SPDX-License-Identifier: MPL-2.0
//! CLIO palette banks and RGB555 bypass expansion. See
//! `crates/top-madam/src/lib.rs:566` for the official pipeline.

use top_state::Pod;

pub(crate) type Rgb = [u8; 3];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct Clut {
    #[id(1)]
    red: [u8; 32],
    #[id(2)]
    green: [u8; 32],
    #[id(3)]
    blue: [u8; 32],
    #[id(4)]
    pub(crate) background: Rgb,
}

impl Clut {
    pub(crate) const fn power_on() -> Self {
        Self {
            red: [0; 32],
            green: [0; 32],
            blue: [0; 32],
            background: [0; 3],
        }
    }

    pub(crate) fn load(&mut self, index: u8, mask: u8, [r, g, b]: Rgb) {
        let i = usize::from(index & 31);
        if mask & 1 != 0 {
            self.red[i] = r;
        }
        if mask & 2 != 0 {
            self.green[i] = g;
        }
        if mask & 4 != 0 {
            self.blue[i] = b;
        }
    }

    pub(crate) fn lookup(&self, [r, g, b]: Rgb) -> Rgb {
        [
            self.red[usize::from(r & 31)],
            self.green[usize::from(g & 31)],
            self.blue[usize::from(b & 31)],
        ]
    }
}

#[allow(clippy::cast_lossless, reason = "const fn integer widening")]
const fn bypass_table() -> [u8; 32] {
    let mut table = [0; 32];
    let mut pen = 0u8;
    while pen < 32 {
        table[pen as usize] = pen << 3;
        pen += 1;
    }
    table
}

const BYPASS: [u8; 32] = bypass_table();

pub(crate) fn bypass(pens: Rgb, replicate: bool, noise: Option<Rgb>) -> Rgb {
    let high = pens.map(|pen| BYPASS[usize::from(pen & 31)]);
    let low = noise.unwrap_or_else(|| {
        if replicate {
            high.map(|v| v >> 5)
        } else {
            [0; 3]
        }
    });
    core::array::from_fn(|i| high[i] | low[i])
}
