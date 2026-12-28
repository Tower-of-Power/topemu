// SPDX-License-Identifier: MPL-2.0
//! Debugger extension of the LSPC (shared chip: Neo Geo and Neo Geo CD).

use alloc::vec::Vec;

use crate::{DebugError, LspcFixBanking, LspcFixSource, Probe};

/// The within-bank colour index (including the pen) and raw palette word.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LspcColor {
    pub index: u16,
    pub word: u16,
}

impl LspcColor {
    /// The four-bit pen within the palette. Pen zero is transparent on sprites and FIX.
    #[must_use]
    pub const fn pen(self) -> u16 {
        self.index & 15
    }
}

/// A sprite fetch after strip selection. Addresses are byte offsets in
/// normalized C data or CD sprite RAM. A hole has no physical address.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LspcSpriteHit {
    pub index: usize,
    pub scb1: [u16; 2],
    /// Local SCB2–4 and, for sticky strips, the head and its SCB2–4.
    pub controls: [u16; 3],
    pub chain: Option<(usize, [u16; 3])>,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub zoom: usize,
    pub lookup: usize,
    pub value: u8,
    pub mirrored: bool,
    pub slot: usize,
    pub programmed: u32,
    pub fetched: u32,
    pub row: usize,
    pub column: usize,
    /// Tile base, four plane offsets in pen bit order and bit within each byte.
    pub physical: Option<(usize, [usize; 4], usize)>,
    pub color: LspcColor,
}

/// A FIX fetch, with VRAM word addresses for bank markers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LspcFixHit {
    pub cell: u16,
    pub bank: u8,
    pub markers: Vec<(usize, u16)>,
    /// Tile base, byte offset and nibble (0 low, 1 high).
    pub physical: Option<(usize, usize, usize)>,
    pub color: LspcColor,
}

/// Reconstructed at a single cut. The active palette bank and shadow apply
/// to every candidate. Output enable gates publication of the composition.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LspcHitTest {
    pub logical_y: usize,
    pub video_enabled: bool,
    pub sprites_disabled: bool,
    pub palette_bank: u8,
    pub shadow: bool,
    pub counters: crate::NeoGeoLspcCounters,
    pub fix_source: LspcFixSource,
    pub fix_banking: LspcFixBanking,
    pub backdrop: LspcColor,
    pub sprites: Vec<LspcSpriteHit>,
    pub fix: Option<LspcFixHit>,
    /// Zero-based index in backdrop, ascending sprite candidates, FIX order.
    pub winner: usize,
}

/// Debugger methods of the LSPC (shared chip: Neo Geo and Neo Geo CD).
pub trait LspcProbeExt: Probe {
    /// Passive reconstruction at native output coordinates. Outside the
    /// active aperture or when debugger admission fails, returns `None`.
    fn lspc_hit_test(&self, x: usize, y: usize) -> Option<LspcHitTest>;
}

/// Debugger commands of the LSPC (shared chip: Neo Geo and Neo Geo CD).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LspcCommand {}

impl LspcCommand {
    /// Whether the command is admitted only at a stable pause.
    #[must_use]
    pub const fn requires_pause(&self) -> bool {
        match *self {}
    }

    /// Apply the command to a session that implements the extension.
    ///
    /// # Errors
    /// Forwards the session's debugger admission errors.
    pub fn apply(self, _probe: &mut dyn LspcProbeExt) -> Result<(), DebugError> {
        match self {}
    }
}
