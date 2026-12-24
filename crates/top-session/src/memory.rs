// SPDX-License-Identifier: MPL-2.0
//! The named memory views of F2 and their imports, for a host that keeps
//! mirrors of them (frontend plan 3.1.2, ADR-0003 §2.5).
use top_core::{
    EditError, Md, MdMemoryRegion, RamImport, RamImportError, cartridge::CartError, sms::SmsExt,
};
use top_host_api::{MemoryDescriptor, MemoryMap};

use crate::NativeSession;

impl NativeSession<Md> {
    /// Lend a named region at the current cut, as [`top_core::System::memory`]
    /// does: read-only bytes in guest order. `None` when the machine has no
    /// such memory.
    #[must_use]
    pub fn memory_region(&self, region: MdMemoryRegion) -> Option<&[u8]> {
        self.system.memory(region)
    }

    /// The live SRAM and shared SMS key for a battery-backed PBC cartridge.
    #[must_use]
    pub fn battery_ram(&self) -> Option<crate::SmsBatterySave<'_>> {
        self.system.pbc_battery_save()
    }

    /// Import one page of a host mirror at the current cut. A page that
    /// differs from the machine's is counted as an outside write: the
    /// machine's state then came from outside (ADR-0006 §1.6).
    ///
    /// # Errors
    /// As [`top_core::System::import_ram`]. A refusal changes nothing.
    pub fn import_ram(
        &mut self,
        region: MdMemoryRegion,
        page: usize,
        bytes: &[u8],
    ) -> Result<Option<RamImport>, RamImportError> {
        if self.integrity_gate.check().is_err() {
            return Err(RamImportError::UnexposedRegion);
        }
        let import = self.system.import_ram(region, page, bytes)?;
        if import.is_some() {
            self.integrity_gate.record_outside_write();
        }
        Ok(import)
    }

    /// Replace the cartridge's persistent image, whole. A host's first
    /// import, before the first run, is the save-file load; a later one is
    /// an outside write and is counted as one.
    ///
    /// # Errors
    /// Refuses integrity mode after the initial load, or an image whose
    /// length is not the save device's. A machine inside an
    /// unfinished run answers `EditError::State`; import again after the run.
    pub fn import_save(&mut self, bytes: &[u8]) -> Result<(), EditError<CartError>> {
        if self.integrity_gate.forced
            && (self.next_index != 0 || (self.system.is_pbc() && self.cut().edge != 0))
        {
            return Err(EditError::Rejected(CartError::NoNativeInterface));
        }
        self.system.import_save(bytes)?;
        if self.system.is_pbc() && self.staging.partial.is_some() {
            self.staging.pbc_save_start.clear();
            self.staging.pbc_save_start.extend_from_slice(bytes);
        }
        if self.system.is_pbc() && self.cut().edge == 0 {
            self.staging.saves = crate::persistence::SaveRam::new(bytes);
        } else if self.next_index != 0 || self.system.is_pbc() {
            self.integrity_gate.record_outside_write();
        }
        Ok(())
    }

    /// Whether the host has closed the integrity gate.
    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.integrity_gate.forced
    }

    /// External writes admitted since power-on, including palette debug edits,
    /// other than the initial save-file load. The marker survives state loads
    /// and rewind; replay tooling must treat a nonzero value as debug-modified.
    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.integrity_gate.outside_writes
    }
}

pub(crate) const PBC_WRAM: [MemoryDescriptor; 1] = [MemoryDescriptor {
    space: crate::Z80_SPACE,
    start: 0xc000,
    len: 0x2000,
    read_only: true,
    big_endian: false,
}];

impl MemoryMap for NativeSession<Md> {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        if self.system.is_pbc() { &PBC_WRAM } else { &[] }
    }

    fn view(&self, region: usize) -> Option<&[u8]> {
        (self.system.is_pbc() && region == 0).then(|| self.system.sound_ram())
    }
}

pub(crate) struct SmsMemory([top_host_api::MemoryDescriptor; 1]);

impl SmsMemory {
    pub(crate) fn new(system: &top_core::System<crate::Sms>) -> Self {
        let wram = top_host_api::MemoryDescriptor {
            space: crate::Z80_SPACE,
            start: 0xc000,
            len: system.sms_wram().len() as u64,
            read_only: true,
            big_endian: false,
        };
        Self([wram])
    }
}

impl top_host_api::MemoryMap for crate::SmsSession {
    fn descriptors(&self) -> &[top_host_api::MemoryDescriptor] {
        &self.staging.memory.0
    }

    fn view(&self, region: usize) -> Option<&[u8]> {
        (region == 0).then(|| self.system.sms_wram())
    }
}

impl crate::SmsSession {
    /// Physical (unmapped) work RAM for the portable host RAM mirror.
    #[must_use]
    pub fn work_ram(&self) -> &[u8] {
        self.system.sms_wram()
    }

    /// Volatile cartridge RAM, its first CPU address and its decoded aperture.
    #[must_use]
    pub fn volatile_cart_ram(&self) -> Option<(u16, usize, &[u8])> {
        use top_core::cartridge::sms::Mapper;

        let wiring = self.session_identity().discrete?.wiring;
        let Mapper::Sg(wiring, false) = wiring.mapper() else {
            return None;
        };
        let (start, size, aperture) = wiring.ram();
        (size != 0).then(|| (start, aperture, self.system.sms_cart_ram()))
    }

    /// Import one volatile cartridge RAM page from a host mirror.
    ///
    /// # Errors
    /// Refuses a provisional cut, missing RAM, or an invalid page or page length.
    pub fn import_cart_page(
        &mut self,
        page: usize,
        bytes: &[u8],
    ) -> Result<(), top_state::PageImportError> {
        if self.integrity_gate.check().is_err() {
            return Err(top_state::PageImportError::MissingBlock);
        }
        if self.volatile_cart_ram().is_none() {
            return Err(top_state::PageImportError::MissingBlock);
        }
        if self.system.sms_import_cart_ram(page, bytes)? {
            self.integrity_gate.record_outside_write();
        }
        Ok(())
    }

    /// Live physical battery RAM for the portable host save mirror.
    #[must_use]
    pub fn battery_ram(&self) -> Option<crate::SmsBatterySave<'_>> {
        self.system.sms_battery_save()
    }

    /// Import one work RAM page from a host mirror.
    ///
    /// # Errors
    /// Refuses integrity mode, a provisional cut, or an invalid page or page length.
    pub fn import_work_page(
        &mut self,
        page: usize,
        bytes: &[u8],
    ) -> Result<(), top_state::PageImportError> {
        if self.integrity_gate.check().is_err() {
            return Err(top_state::PageImportError::MissingBlock);
        }
        if self.system.sms_import_wram(page, bytes)? {
            self.integrity_gate.record_outside_write();
        }
        Ok(())
    }

    /// Import one battery RAM page from a host mirror. Initial save-file
    /// imports at power-on do not count as outside writes.
    ///
    /// # Errors
    /// Refuses integrity mode after power-on, a provisional cut, missing SRAM,
    /// or an invalid page or page length.
    pub fn import_save_page(
        &mut self,
        page: usize,
        bytes: &[u8],
    ) -> Result<(), top_state::PageImportError> {
        if self.integrity_gate.forced && self.cut().edge != 0 {
            return Err(top_state::PageImportError::MissingBlock);
        }
        if self.system.sms_import_sram(page, bytes)? && self.cut().edge != 0 {
            self.integrity_gate.record_outside_write();
        }
        Ok(())
    }

    /// Whether the host has closed the integrity gate.
    #[must_use]
    pub const fn integrity_mode(&self) -> bool {
        self.integrity_gate.forced
    }

    /// Host RAM edits since power-on, excluding initial battery save imports.
    #[must_use]
    pub const fn outside_writes(&self) -> u64 {
        self.integrity_gate.outside_writes
    }
}
