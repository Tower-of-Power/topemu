// SPDX-License-Identifier: MPL-2.0
//! The session surface the GDB stub drives.
//!
//! The stub speaks to a machine only through the probe contract, so the one
//! packet handler serves every board whose session implements [`GdbTarget`]:
//! the Mega Drive ([`top_session::DebugSession`]) and the Neo Geo family
//! ([`top_session::NgcdSession`] today). Reads are side-effect-free peeks.
//! Writes, register pokes, rules and steps go through the same session gate
//! as the desktop debugger (an active integrity claim answers `Refused`).
//!
//! # Neo Geo family
//!
//! The family shares one 68000 with a 24-bit map, so the register set, the
//! breakpoint address range and the watchpoint spaces are the Mega Drive's.
//! What differs is the map: the stub advertises it through
//! `qXfer:memory-map:read`, built from [`GdbTarget::memory_map`]. The Neo
//! Geo CD answers with its program RAM, palette, card, system ROM, backup RAM
//! and upload windows. Every address outside those windows is a device port or
//! open bus and answers `E14` to `m`, so a client never strobes a latch by
//! reading.
//!
//! **Cartridge extension point.** The cartridge board (`System<NeoGeo>`)
//! plugs in by filling `NeoBoard::MAIN_MAP` in `top-session` and by
//! implementing [`GdbTarget`] for its session with the same one-line delegation
//! the Neo Geo CD uses. No code here names a cartridge type.
//!
//! # Known unknowns
//!
//! The Z80 sound CPU is not exposed: the stub serves the 68000 only, as a
//! single thread. A second thread or a second inferior for the Z80 is future
//! work.

use top_host_api::{Probe, Time};
use top_session::{DebugSession, NeoGeoSession, NeoMapAccess, NgcdSession};

/// One window of the 68000 map for a GDB client's memory map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryRegion {
    /// First address of the window.
    pub start: u64,
    /// Window length in bytes.
    pub len: u64,
    /// Whether the session admits a write there (`ram`), or refuses every
    /// write (`rom`).
    pub writable: bool,
}

/// A session the GDB stub can serve.
pub trait GdbTarget: Probe {
    /// The current cut: the time a GDB write must name to be admitted.
    fn cut(&self) -> Time;

    /// The windows of the 68000 map where a read answers storage, in
    /// ascending order. Empty when the target does not describe its map, in
    /// which case the stub does not offer `qXfer:memory-map:read`.
    fn memory_map(&self) -> Vec<MemoryRegion> {
        Vec::new()
    }
}

impl GdbTarget for DebugSession {
    fn cut(&self) -> Time {
        Self::cut(self)
    }
}

impl GdbTarget for NgcdSession {
    fn cut(&self) -> Time {
        Self::cut(self)
    }

    fn memory_map(&self) -> Vec<MemoryRegion> {
        self.neo_main_map()
            .iter()
            .map(|region| MemoryRegion {
                start: u64::from(region.start),
                len: u64::from(region.len),
                writable: region.access == NeoMapAccess::ReadWrite,
            })
            .collect()
    }
}

impl GdbTarget for NeoGeoSession {
    fn cut(&self) -> Time {
        Self::cut(self)
    }

    fn memory_map(&self) -> Vec<MemoryRegion> {
        self.neo_main_map()
            .iter()
            .map(|region| MemoryRegion {
                start: u64::from(region.start),
                len: u64::from(region.len),
                writable: region.access == NeoMapAccess::ReadWrite,
            })
            .collect()
    }
}
