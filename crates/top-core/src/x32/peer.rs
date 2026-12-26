// SPDX-License-Identifier: MPL-2.0
//! Canonical state of the cooperative SH pair. All times are MD reference ticks.
use top_state::{Get, Pod, Put, StateError, pod_struct};

use super::S32xScalars;

pub(super) const TICK: u64 = top_time::SH2_TICKS as u64;
pub(super) const PERIOD: u8 = 10;
pub(super) const FILL_CLOCKS: u64 = 12;
pub(super) const IDENTITY: &[u8] = b"SH-peer/1;clock=7;check=10;direct=0;fill=12;first=master;tas=locked;host-lines=B/3;cut=natural";

#[derive(Clone, Copy, Default)]
pub(super) struct Fill {
    pub base: u32,
    pub data: [u32; 4],
    pub ready: u64,
}
pod_struct!(Fill {1 => base: u32, 2 => data: [u32; 4], 3 => ready: u64});

#[derive(Clone, Copy)]
pub(super) struct Turns {
    /// Exclusive position through which this SH's private phases were serviced.
    pub clocks: [u64; 2],
    pub remaining: [u8; 2],
    pub active: u8,
    /// Local time of the suspended runner. Equality returns control to it.
    pub catch_up: Option<u64>,
    pub fills: [Option<Fill>; 2],
    /// U-0599: keep the SDRAM TAS lock across its two core phases.
    pub tas_owner: Option<u8>,
    /// Front-panel VRES waiting for its SH receiver edge.
    pub vres_due: Option<u64>,
}
pod_struct!(Turns {
    1 => clocks: [u64; 2], 2 => remaining: [u8; 2], 3 => active: u8 => 0..2,
    4 => catch_up: Option<u64>, 5 => fills: [Option<Fill>; 2], 6 => tas_owner: Option<u8>, 7 => vres_due: Option<u64>,
});

impl Default for Turns {
    fn default() -> Self {
        Self::POWER_ON
    }
}

impl Turns {
    // Both SHs start at tick zero, master first, with no suspended work.
    const POWER_ON: Self = Self {
        clocks: [0; 2],
        remaining: [0; 2],
        active: 0,
        catch_up: None,
        fills: [None; 2],
        tas_owner: None,
        vres_due: None,
    };

    pub fn valid(&self, cut: u64) -> bool {
        let grid = cut
            .div_ceil(super::input::QUANTUM)
            .saturating_mul(super::input::QUANTUM);
        let last = grid.min(cut.saturating_add(u64::from(PERIOD) * TICK));
        self.active < 2
            && self.clocks.iter().all(|at| (cut..=last).contains(at))
            && self.catch_up.is_none_or(|target| {
                target == self.clocks[usize::from(self.active ^ 1)]
                    && self.clocks[usize::from(self.active)] <= target
            })
            && self
                .vres_due
                .is_none_or(|due| due >= cut && due % super::input::QUANTUM == 0)
            && self.remaining.iter().all(|&count| count <= PERIOD)
            && self.tas_owner.is_none_or(|owner| owner < 2)
            && self
                .fills
                .iter()
                .flatten()
                .all(|fill| fill.base % 16 == 0 && fill.base < 0x4_0000 && fill.ready != u64::MAX)
    }
}

/// Preserve the established positional wire image on both older profiles.
#[derive(Clone, Copy)]
pub struct ProfileScalars<const PEER: bool> {
    pub(super) board: S32xScalars,
    pub(super) turns: Turns,
    pub(super) pro: Option<super::pro::State>,
    pub(super) cart_read: Option<super::CartRead>,
}
impl<const PEER: bool> core::ops::Deref for ProfileScalars<PEER> {
    type Target = S32xScalars;
    fn deref(&self) -> &Self::Target {
        &self.board
    }
}
impl<const PEER: bool> core::ops::DerefMut for ProfileScalars<PEER> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.board
    }
}
impl<const PEER: bool> Pod for ProfileScalars<PEER> {
    const WIRE_LEN: usize = S32xScalars::WIRE_LEN + if PEER { Turns::WIRE_LEN } else { 0 };
    fn put<W: Put>(&self, w: &mut W) {
        self.board.put(w);
        if PEER {
            self.turns.put(w);
        }
    }
    fn get<R: Get>(&mut self, r: &mut R) -> Result<(), StateError> {
        self.board.get(r)?;
        if PEER {
            self.turns.get(r)?;
        }
        Ok(())
    }
    fn describe<W: Put>(w: &mut W) {
        S32xScalars::describe(w);
        if PEER {
            Turns::describe(w);
        }
    }
}
