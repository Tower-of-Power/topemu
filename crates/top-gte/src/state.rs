// SPDX-License-Identifier: MPL-2.0
//! Canonical register state.

use crate::BEHAVIOUR_REV;
use top_state::pod_struct;

/// Every stored register. The read-only and derived registers (SXYP, IRGB,
/// ORGB, LZCR and FLAG bit 31) are computed from these on access. Matrices
/// are row-major: `rt[row][column]`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Snapshot {
    pub(crate) revision: u16,
    /// V0, V1, V2 as `[x, y, z]`.
    pub(crate) v: [[i16; 3]; 3],
    /// Red, green, blue and the code byte, red in bits 7..0.
    pub(crate) rgbc: u32,
    pub(crate) otz: u16,
    /// IR0 to IR3.
    pub(crate) ir: [i16; 4],
    /// SXY0, SXY1, SXY2 as `[x, y]`.
    pub(crate) sxy: [[i16; 2]; 3],
    /// SZ0 to SZ3.
    pub(crate) sz: [u16; 4],
    /// RGB0, RGB1, RGB2.
    pub(crate) rgb: [u32; 3],
    pub(crate) res1: u32,
    /// MAC0 to MAC3.
    pub(crate) mac: [i32; 4],
    pub(crate) lzcs: i32,
    pub(crate) rt: [[i16; 3]; 3],
    pub(crate) tr: [i32; 3],
    pub(crate) ll: [[i16; 3]; 3],
    pub(crate) bk: [i32; 3],
    pub(crate) lc: [[i16; 3]; 3],
    pub(crate) fc: [i32; 3],
    pub(crate) ofx: i32,
    pub(crate) ofy: i32,
    pub(crate) h: u16,
    pub(crate) dqa: i16,
    pub(crate) dqb: i32,
    pub(crate) zsf3: i16,
    pub(crate) zsf4: i16,
    pub(crate) flag: u32,
}

impl Snapshot {
    /// All registers zero. The power-on contents are not documented; the
    /// firmware writes the registers it uses (spec, known unknowns).
    pub(crate) const RESET: Self = Self {
        revision: BEHAVIOUR_REV,
        v: [[0; 3]; 3],
        rgbc: 0,
        otz: 0,
        ir: [0; 4],
        sxy: [[0; 2]; 3],
        sz: [0; 4],
        rgb: [0; 3],
        res1: 0,
        mac: [0; 4],
        lzcs: 0,
        rt: [[0; 3]; 3],
        tr: [0; 3],
        ll: [[0; 3]; 3],
        bk: [0; 3],
        lc: [[0; 3]; 3],
        fc: [0; 3],
        ofx: 0,
        ofy: 0,
        h: 0,
        dqa: 0,
        dqb: 0,
        zsf3: 0,
        zsf4: 0,
        flag: 0,
    };

    /// The behaviour revision this snapshot was taken with.
    #[must_use]
    pub const fn revision(&self) -> u16 {
        self.revision
    }
}

impl Default for Snapshot {
    fn default() -> Self {
        Self::RESET
    }
}

pod_struct!(Snapshot {
    1 => revision: u16, 2 => v: [[i16; 3]; 3], 3 => rgbc: u32, 4 => otz: u16,
    5 => ir: [i16; 4], 6 => sxy: [[i16; 2]; 3], 7 => sz: [u16; 4], 8 => rgb: [u32; 3],
    9 => res1: u32, 10 => mac: [i32; 4], 11 => lzcs: i32, 12 => rt: [[i16; 3]; 3],
    13 => tr: [i32; 3], 14 => ll: [[i16; 3]; 3], 15 => bk: [i32; 3],
    16 => lc: [[i16; 3]; 3], 17 => fc: [i32; 3], 18 => ofx: i32, 19 => ofy: i32,
    20 => h: u16, 21 => dqa: i16, 22 => dqb: i32, 23 => zsf3: i16, 24 => zsf4: i16,
    25 => flag: u32,
});
