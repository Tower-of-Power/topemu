// SPDX-License-Identifier: MPL-2.0
//! Internal backup RAM: backup-ram.md §§1–3. No host formatting.
use super::{CdIsland, CdRegion, Island, MdCd, System, gate::Unknown};
use top_bus::CycleReq;
use top_state::{MemBlock, MemClass, MemId};

pub const CD_BRAM_LEN: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CdBramError {
    pub actual: usize,
}

pub(super) fn power() -> MemBlock {
    MemBlock::new(
        MemId {
            path: *b"scd ",
            key: 5,
        },
        MemClass::Durable,
        CD_BRAM_LEN,
    )
}

pub(super) fn access(
    ram: &mut MemBlock,
    generation: &mut u64,
    req: &CycleReq,
    strict: bool,
) -> Result<u16, Unknown> {
    let (high, low) = req.strobes();
    if strict && high && !req.kind.is_write() {
        return Err(Unknown::BackupRam);
    }
    let index = (req.addr as usize & 0x3fff) / 2;
    let old = ram.bytes()[index];
    if req.kind.is_write() && low && old != req.data.to_le_bytes()[0] {
        assert!(ram.set(index, req.data.to_le_bytes()[0]));
        *generation = generation.wrapping_add(1);
    }
    Ok(0xff00 | u16::from(old))
}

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
        if bytes.len() != CD_BRAM_LEN {
            return Err(CdBramError {
                actual: bytes.len(),
            });
        }
        if self.export_bram() != bytes {
            self.bram_generation = self.bram_generation.wrapping_add(1);
        }
        assert!(self.bram.write(0, bytes));
        Ok(())
    }
}
