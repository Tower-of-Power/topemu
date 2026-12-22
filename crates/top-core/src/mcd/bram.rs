// SPDX-License-Identifier: MPL-2.0
//! Assembly side of the internal backup RAM: host export and import, the
//! regional file name and the cheat patch entry points. The store and its
//! hardware spec are in `crates/top-mcd/src/bram.rs`.
use super::{CdIsland, CdRegion, Island, MdCd, System};
use top_mcd::bram::import;
pub use top_mcd::bram::{CD_BRAM_LEN, CdBramError};
pub(super) use top_mcd::bram::{access, power};

impl CdRegion {
    /// Regional persistence key; shared by every boot mode and content image.
    #[must_use]
    pub const fn bram_filename(self) -> &'static str {
        match self {
            Self::Japan => "mega-cd-japan.brm",
            Self::Usa => "mega-cd-usa.brm",
            Self::Europe => "mega-cd-europe.brm",
        }
    }
}

impl System<MdCd> {
    #[must_use]
    pub fn export_cd_bram(&self) -> &[u8] {
        self.machine.sys.c.export_bram()
    }

    /// Changed-write journal position, restored with the C island at every cut.
    #[must_use]
    pub const fn cd_bram_generation(&self) -> u64 {
        self.machine.sys.c.bram_generation
    }

    /// Replace the raw store at the current cut, without changing its identity.
    /// # Errors
    /// Refuses any length other than 8,192 before changing a byte.
    /// # Panics
    /// If the internal store violates its fixed 8 KiB geometry.
    pub fn import_cd_bram(&mut self, bytes: &[u8]) -> Result<(), CdBramError> {
        self.machine.sys.c.import_bram(bytes)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// Install the session's enabled cheat patches on the MD
    /// cartridge ROM read path. Session state only.
    pub fn set_cheats(&mut self, patches: &top_cheats::Patches) -> top_cheats::Support {
        top_cheats::Support {
            rom: self.machine.sys.md.set_cheats(patches),
            ram: true,
        }
    }

    /// Apply one field of cheat RAM writes to MD-side RAM at the
    /// current cut. Returns true when a page changed.
    pub fn apply_cheat_ram(&mut self, patches: &top_cheats::Patches) -> bool {
        let pages = self.machine.sys.md.cheat_ram_pages(patches);
        let mut changed = false;
        for (id, page, bytes) in pages {
            changed |= self.machine.import_page(id, page, &bytes).unwrap_or(false);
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
