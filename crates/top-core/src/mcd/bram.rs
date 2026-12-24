// SPDX-License-Identifier: MPL-2.0
//! Assembly side of the internal backup RAM: host export and import, and
//! the cheat patch entry points. The store and its hardware spec are in
//! `crates/top-mcd/src/bram.rs`.
use super::{CdIsland, Island, MdCd, System};
use top_mcd::bram::import;
pub use top_mcd::bram::{CD_BRAM_LEN, CdBramError};
pub(super) use top_mcd::bram::{access, power};

impl System<MdCd> {
    #[must_use]
    pub fn export_cd_bram(&self) -> &[u8] {
        self.machine().expansion.island.c.export_bram()
    }

    /// Changed-write journal position, restored with the C island at every cut.
    #[must_use]
    pub const fn cd_bram_generation(&self) -> u64 {
        self.machine().expansion.island.c.bram_generation
    }

    /// Replace the raw store at the current cut, without changing its identity.
    /// # Errors
    /// Refuses any length other than 8,192 before changing a byte.
    /// # Panics
    /// If the internal store violates its fixed 8 KiB geometry.
    pub fn import_cd_bram(&mut self, bytes: &[u8]) -> Result<(), crate::EditError<CdBramError>> {
        self.access(&crate::md::OWNER_KEY).edit(|m| {
            m.expansion
                .island
                .c
                .import_bram(bytes)
                .map_err(crate::EditError::Rejected)?;
            Ok(((), true))
        })
    }

    /// Install the session's enabled cheat patches on the MD
    /// cartridge ROM read path. Session state only.
    pub fn set_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        top_cheats::Support {
            rom: self
                .access(&crate::md::OWNER_KEY)
                .with_auxiliary(|m| m.md.set_cheats(patches)),
            ram: true,
        }
    }

    /// Apply one field of cheat RAM writes to MD-side RAM at the
    /// current cut. Returns true when a page changed.
    pub fn apply_cheat_ram(&mut self, patches: &top_cheats::Patches) -> bool {
        let pages = self.machine().md.cheat_ram_pages(patches);
        let mut changed = false;
        for (id, page, bytes) in pages {
            changed |= self
                .access(&crate::md::OWNER_KEY)
                .patch_page(id, page, &bytes)
                .unwrap_or(false);
        }
        changed
    }
}

impl CdIsland {
    pub(crate) fn export_bram(&self) -> &[u8] {
        self.c.export_bram()
    }

    pub(crate) const fn bram_generation(&self) -> u64 {
        self.c.bram_generation
    }

    pub(crate) fn import_bram(&mut self, bytes: &[u8]) -> Result<(), CdBramError> {
        self.c.import_bram(bytes)
    }
}

impl Island {
    fn export_bram(&self) -> &[u8] {
        self.bram.bytes()
    }

    fn import_bram(&mut self, bytes: &[u8]) -> Result<(), CdBramError> {
        import(&mut self.bram, &mut self.bram_generation, bytes)
    }
}
