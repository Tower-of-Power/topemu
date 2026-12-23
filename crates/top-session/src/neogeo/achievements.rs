// SPDX-License-Identifier: MPL-2.0
//! The `RetroAchievements` memory map of the Neo Geo AES and MVS cartridge
//! family (issue #960, ADR-0021 "Integrity and claims", ADR-0022 §4).
//!
//! # Overview
//!
//! An achievement set addresses a console by a flat byte offset. For Neo Geo
//! AES/MVS cartridges, `rcheevos` `v12.5.0` routes both arcade archives and
//! `.neo` containers under `RC_CONSOLE_ARCADE` (`27`) and publishes no
//! built-in memory-region table for console `27` (`consoleinfo.c`). On the
//! hardware, the 68000 work RAM is a single contiguous 64 KiB block starting
//! at `$100000` and mirrored every 64 KiB through `$1FFFFF` (S-NG-SYS). This
//! module exposes that 64 KiB work RAM as offsets `$0000..=$FFFF`. \[1]\[2]\[3]
//!
//! # Map
//!
//! ```text
//! Achievement offset   Guest address   Backing store
//! 0000–FFFF            100000–10FFFF   68000 work RAM, 64 KiB (mirrored at 110000–1FFFFF)
//! ```
//!
//! # Behaviour and quirks
//!
//! 1. **One linear offset.** The offset is the guest address minus `$100000`
//!    over the canonical window `$100000..=$10FFFF`. The bus mirrors at
//!    `$110000..=$1FFFFF` are not separate offsets and are rejected by
//!    [`neogeo_achievement_offset`] so the conversion pair is bijective over
//!    `$0000..=$FFFF` and `$100000..=$10FFFF`. \[2]\[3]
//! 2. **Byte order.** Bytes are returned in raw ascending guest address order
//!    (big-endian 68000 order), matching [`NeoGeoDebugMemory::Work`] and the
//!    Neo Geo Pocket map (`crates/top-session/src/ngp/achievements.rs`). This
//!    module never swaps bytes. Note that `rcheevos` `v12.5.0` defines no
//!    region table for `RC_CONSOLE_ARCADE`, and whether published arcade Neo
//!    Geo sets expect linear bytes or 16-bit word-swapped (`offset ^ 1`) bytes
//!    is not settled here (see Known unknowns). \[1]\[4]
//! 3. **Outside the map.** Offsets `$10000` and above read nothing. Program
//!    ROM, BIOS, backup RAM (`$D00000`), memory card (`$800000`), palette RAM,
//!    LSPC VRAM, Z80 RAM, and cartridge RAM/I/O are never exposed, and a read
//!    that would end past `$FFFF` is refused whole with `out` untouched. \[3]
//! 4. **Authority.** The read is side-effect free and needs no debugger
//!    authority (ADR-0005 §9, "Achievements"). It borrows
//!    [`NeoGeoDebugMemory::Work`] at the session's current cut, with no bus
//!    cycle cost and no mutation of CPU, watchdog, latch, or device state.
//! 5. **Hardcore.** Clean stock cold boots on both AES and MVS (with default
//!    RTC seed origin) are admitted by
//!    [`NeoGeoSession::enter_integrity_claim`], and the map stays readable
//!    under [`IntegrityClaim::Hardcore`](crate::IntegrityClaim::Hardcore).
//!    Universe BIOS, diagnostic firmware, unqualified rows, enhanced options,
//!    cheats, and (for Hardcore/Ranked) user-entered RTC seeds stay refused.
//!    `rcheevos`'s own `rc_libretro` denylist also disallows Universe BIOS for
//!    Neo Geo (`rc_libretro.c:76-77`). \[5]
//! 6. **Identity separation.** This map exposes runtime guest memory only.
//!    Achievement content identification (arcade archive stem vs `.neo`
//!    payload hash) is kept strictly separate in `top-content::neogeo` and
//!    never enters `TopEmu`'s verified set identity, savestate identity, or
//!    replay identity.
//!
//! # Known unknowns
//!
//! - Byte order inside 16-bit and 32-bit reads expected by published
//!   `RetroAchievements` arcade Neo Geo sets (`offset ^ 1` word-swapped vs
//!   raw big-endian guest order). `rcheevos` `v12.5.0` defines no memory
//!   region table for `RC_CONSOLE_ARCADE = 27`, so unlike Mega Drive / Sega
//!   CD / 32X (`U-0082`), the byte order for Neo Geo cartridge sets is
//!   unconfirmed here; confirm against published sets before enabling
//!   submission. Background: `docs/unknowns/U-0082-ra-md-achievement-byte-order.md`.
//!
//! # References
//!
//! 1. `RetroAchievements/rcheevos` `v12.5.0`
//!    (`1433173220a7eaede6a9ed7a18e94117be1821e0`),
//!    `crates/top-rcheevos/vendor/rcheevos/include/rc_consoles.h:42`
//!    (`RC_CONSOLE_ARCADE = 27`) and
//!    `crates/top-rcheevos/vendor/rcheevos/src/rcheevos/consoleinfo.c:1046-1246`
//!    (no region table for `RC_CONSOLE_ARCADE`; returns `rc_memory_regions_none`).
//! 2. Issue #960 (`F-NG-RA`), 64 KiB work RAM achievements memory map;
//!    precedent: `crates/top-session/src/ngp/achievements.rs:1-139` (PR #1154).
//! 3. `top-neogeo` board constants and 68000 map:
//!    `crates/top-neogeo/src/board.rs:667-668` (`WORK_RAM_BYTES = 0x1_0000`),
//!    `crates/top-neogeo/src/map.rs:17-18,53` (`Region::WorkRam`), and
//!    `crates/top-core/src/neogeo/debugger.rs:653-656` (`NeoGeoDebugMemory::Work`).
//! 4. `docs/unknowns/U-0082-ra-md-achievement-byte-order.md:1-62` (background on
//!    `rcheevos` `memref.c` raw byte reads and `rc_libretro.c` ignoring
//!    `RETRO_MEMDESC_BIGENDIAN`).
//! 5. `crates/top-rcheevos/vendor/rcheevos/src/rc_libretro.c:72-79`
//!    (`_rc_disallowed_fbneo_settings`, disallowing `Universe BIOS*` / `UNIBIOS`).

use top_core::neogeo::prelude::*;
use top_core::neogeo::{NeoGeoDebugMemory, board::WORK_RAM_BYTES};

use super::NeoGeoSession;

/// The `RetroAchievements` console ID for Neo Geo AES/MVS (`RC_CONSOLE_ARCADE`).
///
/// Mirrors `top_rcheevos::console::ids::ARCADE` without pulling
/// `top-rcheevos` into `top-session` (ADR-0022 §2).
pub const NEOGEO_ACHIEVEMENT_CONSOLE_ID: u32 = 27;

/// The first guest 68000 address of the map (canonical work RAM base).
pub const NEOGEO_ACHIEVEMENT_GUEST_BASE: u32 = 0x0010_0000;

/// The size of the map, in bytes: the 64 KiB 68000 work RAM.
pub const NEOGEO_ACHIEVEMENT_LEN: u32 = 0x1_0000;

// Pin the map length to the board's own work RAM size constant.
const _: () = {
    assert!(NEOGEO_ACHIEVEMENT_GUEST_BASE == 0x0010_0000);
    assert!(WORK_RAM_BYTES == 0x1_0000);
    assert!(NEOGEO_ACHIEVEMENT_LEN as usize == WORK_RAM_BYTES);
};

/// The guest 68000 address of an achievement offset, or `None` past the map.
#[must_use]
pub const fn neogeo_achievement_guest(offset: u32) -> Option<u32> {
    if offset < NEOGEO_ACHIEVEMENT_LEN {
        Some(NEOGEO_ACHIEVEMENT_GUEST_BASE + offset)
    } else {
        None
    }
}

/// The achievement offset of a canonical guest 68000 work RAM address, or
/// `None` outside `$100000..=$10FFFF` (including bus mirrors `$110000..=$1FFFFF`).
#[must_use]
pub const fn neogeo_achievement_offset(guest: u32) -> Option<u32> {
    if guest >= NEOGEO_ACHIEVEMENT_GUEST_BASE
        && guest - NEOGEO_ACHIEVEMENT_GUEST_BASE < NEOGEO_ACHIEVEMENT_LEN
    {
        Some(guest - NEOGEO_ACHIEVEMENT_GUEST_BASE)
    } else {
        None
    }
}

impl NeoGeoSession {
    /// Copy `out.len()` bytes of the 64 KiB achievement map starting at `offset`.
    ///
    /// Returns `None`, with `out` untouched, when the range does not lie
    /// wholly inside `$0000..=$FFFF`. This read is side-effect free and needs
    /// no debugger authority.
    #[must_use]
    pub fn read_achievement_memory(&self, offset: u32, out: &mut [u8]) -> Option<()> {
        let len = u32::try_from(out.len()).ok()?;
        if offset.checked_add(len)? > NEOGEO_ACHIEVEMENT_LEN {
            return None;
        }
        let work = self.system.neogeo_debug_memory(NeoGeoDebugMemory::Work);
        let start = usize::try_from(offset).ok()?;
        let end = start.checked_add(out.len())?;
        let slice = work.get(start..end)?;
        out.copy_from_slice(slice);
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
