// SPDX-License-Identifier: MPL-2.0
//! The `RetroAchievements` memory map of the Neo Geo Pocket and Pocket Color
//! (issue #342, ADR-0019 "Options and integrity").
//!
//! # Overview
//!
//! An achievement set addresses a console by a flat byte offset. For this
//! family the protocol's console table defines one region: 16 KiB of system
//! RAM starting at offset `$0000`. It is a fact about the achievement
//! protocol, not about the machine. The machine's own addresses stay the
//! TLCS-900/H logical ones of the `System<Ngp>` header. \[1]\[2]
//!
//! # Map
//!
//! ```text
//! Achievement offset   Guest address   Backing store
//! 0000–2FFF            4000–6FFF       Work RAM, 12 KiB (user area, then BIOS work area)
//! 3000–3FFF            7000–7FFF       RAM shared with the sound Z80, 4 KiB
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **One linear offset.** The offset is the guest address minus `$4000`
//!    over `$4000..=$7FFF`. Work RAM ends at `$6FFF` and shared RAM starts at
//!    `$7000`, so the two stores are adjacent and the map has no hole: offset
//!    `$2FFF` is the last work byte and `$3000` the first shared byte. A read
//!    may start in one store and end in the other. \[1]\[2]\[3]
//! 2. **Byte order.** Bytes are the stored bytes in ascending guest order.
//!    The TLCS-900/H is little endian, so a 16-bit value has its low byte at
//!    the lower offset. The map never swaps bytes; an evaluator that reads
//!    words composes them from this order. \[2]
//! 3. **Outside the map.** Offsets `$4000` and above read nothing. Low I/O,
//!    video RAM, cartridge flash and system ROM are never exposed, and a read
//!    that would end past `$3FFF` is refused whole. Guest addresses outside
//!    `$4000..=$7FFF` have no offset. \[3]
//! 4. **Authority.** The read is side-effect free and needs no debugger
//!    authority (ADR-0005 §9, "Achievements"). It lends the stored bytes at
//!    the session's current cut, as [`MemoryMap`](top_host_api::MemoryMap)
//!    does. A host evaluates at a confirmed cut. The Z80 is not stopped and
//!    no arbitration cost is charged; this is a host read, not a bus cycle.
//!    Shared RAM bus contention is U-1327 and does not apply.
//! 5. **Hardcore.** The mapping is the last prerequisite ADR-0019 names for
//!    the Hardcore claim. [`NgpSession::enter_integrity_claim`] admits it on
//!    a clean stock cold boot, and the map stays readable under it.
//!
//! # Known unknowns
//!
//! None of its own. The two stores are contiguous on the board and the map
//! exposes bytes unswapped. Shared RAM contention between the CPUs is U-1327
//! and does not apply to a host read.
//!
//! # References
//!
//! 1. Issue #342, the pinned mapping `$0000–$3FFF` = guest `$4000–$7FFF`
//!    (confidence: consensus; it is the protocol's console table, not a
//!    hardware measurement).
//! 2. The `RetroAchievements` console memory-map table (`rc_consoleinfo.c`,
//!    public protocol reference), Neo Geo Pocket entry: one 16 KiB system RAM
//!    region at offset zero. A table of facts; no emulator code was read.
//! 3. `System<Ngp>` header, "Register / port map" (work `$4000..=$6FFF`,
//!    shared `$7000..=$7FFF`): `crates/top-core/src/ngp/mod.rs:28-52`, and the
//!    view bases and sizes in `crates/top-core/src/ngp/mutation.rs:35-80`.

use top_core::ngp::{NgpEditExt, NgpMemory};

use super::NgpSession;

/// The first guest address of the map.
pub const NGP_ACHIEVEMENT_GUEST_BASE: u32 = NgpMemory::Work.base();

/// The size of the map, in bytes: work RAM and shared RAM back to back.
pub const NGP_ACHIEVEMENT_LEN: u32 = 0x4000;

// The map is the two RAM stores laid end to end, with no hole between them.
const _: () = {
    assert!(NgpMemory::Work.base() == 0x4000);
    assert!(
        NgpMemory::Work.base() as usize + NgpMemory::Work.len()
            == NgpMemory::Shared.base() as usize
    );
    assert!(NgpMemory::Work.len() + NgpMemory::Shared.len() == NGP_ACHIEVEMENT_LEN as usize);
};

/// The guest address of an achievement offset, or `None` past the map.
#[must_use]
pub const fn ngp_achievement_guest(offset: u32) -> Option<u32> {
    if offset < NGP_ACHIEVEMENT_LEN {
        Some(NGP_ACHIEVEMENT_GUEST_BASE + offset)
    } else {
        None
    }
}

/// The achievement offset of a guest address, or `None` outside
/// `$4000..=$7FFF`.
#[must_use]
pub const fn ngp_achievement_offset(guest: u32) -> Option<u32> {
    if guest >= NGP_ACHIEVEMENT_GUEST_BASE
        && guest - NGP_ACHIEVEMENT_GUEST_BASE < NGP_ACHIEVEMENT_LEN
    {
        Some(guest - NGP_ACHIEVEMENT_GUEST_BASE)
    } else {
        None
    }
}

impl NgpSession {
    /// Copy `out.len()` bytes of the achievement map starting at `offset`.
    ///
    /// Returns `None`, with `out` untouched, when the range does not lie
    /// wholly inside the 16 KiB map. A range may cross from work RAM into
    /// shared RAM.
    #[must_use]
    pub fn read_achievement_memory(&self, offset: u32, out: &mut [u8]) -> Option<()> {
        let len = u32::try_from(out.len()).ok()?;
        if offset.checked_add(len)? > NGP_ACHIEVEMENT_LEN {
            return None;
        }
        let work = self.system.ngp_memory(NgpMemory::Work);
        let shared = self.system.ngp_memory(NgpMemory::Shared);
        let start = usize::try_from(offset).ok()?;
        for (index, slot) in out.iter_mut().enumerate() {
            let at = start + index;
            *slot = match work.get(at) {
                Some(&byte) => byte,
                None => *shared.get(at - work.len())?,
            };
        }
        Some(())
    }

    /// One byte of the achievement map, or `None` past it.
    #[must_use]
    pub fn read_achievement_byte(&self, offset: u32) -> Option<u8> {
        let mut byte = [0];
        self.read_achievement_memory(offset, &mut byte)?;
        Some(byte[0])
    }
}
