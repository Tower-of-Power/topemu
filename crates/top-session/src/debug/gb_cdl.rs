// SPDX-License-Identifier: MPL-2.0
//! Bank-aware Code/Data Logger (CDL) for Game Boy and Game Boy Color (`#832`).
//!
//! Host-only session metadata backed by [`PhysicalCdl`]. Never serialized into
//! savestates and costs nothing on `Play` when disabled. Tracks `ROM`, `WRAM`,
//! `VRAM`, `OAM`, `HRAM`, and flat cartridge `SRAM` at exact physical offsets
//! resolved from each observed [`GbBankedAddress`].

use alloc::{vec, vec::Vec};
use top_core::{
    System,
    gb::{
        Gb, GbBankedAddress, GbDebugExt, GbExt, GbMemoryRegion, GbObservedEvent, MapperKind,
        Sm83CycleKind, Sm83CycleRole,
    },
};
use top_host_api::{
    AddressSpace, CdlConfig, CdlFlags, CdlSpaceSummary, CdlSummary, DebugError, GB_SM83_MASK,
    MAX_CDL_ROM_BYTES, MAX_CDL_SRAM_BYTES,
};

use super::{
    cdl::{PhysicalCdl, PhysicalCdlSpace},
    gb::{HRAM, OAM, ROM, SRAM, VRAM, WRAM},
};

const OAM_LEN: usize = 160;
const HRAM_LEN: usize = 127;

/// Whether the mounted Game Boy cartridge exposes directly addressable flat SRAM.
#[must_use]
pub(crate) fn has_flat_sram(system: &System<Gb>) -> bool {
    let config = system.gb_cart().config();
    config.ram_bytes != 0 && config.mapper != MapperKind::Tama5 && config.mapper.eeprom_bytes() == 0
}

/// Bank byte width for banked Game Boy physical address spaces.
#[must_use]
pub(crate) const fn bank_byte_len(space: AddressSpace) -> Option<usize> {
    match space {
        ROM => Some(0x4000),
        VRAM | SRAM => Some(0x2000),
        WRAM => Some(0x1000),
        _ => None,
    }
}

/// Resolve a [`GbBankedAddress`] into its physical `(AddressSpace, offset)` for
/// CDL tracking (`ROM`, `WRAM`, `VRAM`, `SRAM`, `OAM`, `HRAM`).
#[must_use]
pub(crate) fn resolve_cdl_offset(
    banked: GbBankedAddress,
    rom_len: usize,
    vram_len: usize,
    sram_len: usize,
    wram_len: usize,
) -> Option<(AddressSpace, u64)> {
    match banked.region {
        GbMemoryRegion::Rom0 | GbMemoryRegion::RomX => {
            let offset = usize::from(banked.bank) * 0x4000 + usize::from(banked.addr & 0x3fff);
            (offset < rom_len).then_some((ROM, u64::try_from(offset).ok()?))
        }
        GbMemoryRegion::Vram => {
            let offset = usize::from(banked.bank) * 0x2000 + usize::from(banked.addr & 0x1fff);
            (offset < vram_len).then_some((VRAM, u64::try_from(offset).ok()?))
        }
        GbMemoryRegion::Sram => {
            if sram_len == 0 {
                return None;
            }
            let offset =
                (usize::from(banked.bank) * 0x2000 + usize::from(banked.addr & 0x1fff)) % sram_len;
            Some((SRAM, u64::try_from(offset).ok()?))
        }
        GbMemoryRegion::Wram0 => {
            let offset = usize::from(banked.addr & 0x0fff);
            (offset < wram_len).then_some((WRAM, u64::try_from(offset).ok()?))
        }
        GbMemoryRegion::WramX => {
            let offset = usize::from(banked.bank) * 0x1000 + usize::from(banked.addr & 0x0fff);
            (offset < wram_len).then_some((WRAM, u64::try_from(offset).ok()?))
        }
        GbMemoryRegion::Oam => {
            let offset = usize::from(banked.addr.checked_sub(0xfe00)?);
            (offset < OAM_LEN).then_some((OAM, u64::try_from(offset).ok()?))
        }
        GbMemoryRegion::Hram => {
            let offset = usize::from(banked.addr.checked_sub(0xff80)?);
            (offset < HRAM_LEN).then_some((HRAM, u64::try_from(offset).ok()?))
        }
        GbMemoryRegion::Boot | GbMemoryRegion::Unused | GbMemoryRegion::Io | GbMemoryRegion::Ie => {
            None
        }
    }
}

/// Opt-in bank-aware Game Boy Code/Data Logger.
pub(crate) struct GbCdl {
    inner: PhysicalCdl,
    rom_len: usize,
    vram_len: usize,
    sram_len: usize,
    wram_len: usize,
    pending_insn: Option<GbBankedAddress>,
    expect_cb_subop: bool,
}

impl GbCdl {
    #[must_use]
    pub(crate) fn new(system: &System<Gb>, config: CdlConfig, epoch: u64) -> Self {
        let rom_len = system.gb_cart().rom().len().min(MAX_CDL_ROM_BYTES);
        let vram_len = system.gb_vram_len();
        let wram_len = system.gb_wram_len();
        let sram_len = if has_flat_sram(system) {
            system.gb_cart().ram_bytes().len().min(MAX_CDL_SRAM_BYTES)
        } else {
            0
        };
        let mut spaces = vec![
            PhysicalCdlSpace {
                space: ROM,
                len: rom_len,
                writable: false,
            },
            PhysicalCdlSpace {
                space: WRAM,
                len: wram_len,
                writable: true,
            },
            PhysicalCdlSpace {
                space: VRAM,
                len: vram_len,
                writable: true,
            },
            PhysicalCdlSpace {
                space: OAM,
                len: OAM_LEN,
                writable: true,
            },
            PhysicalCdlSpace {
                space: HRAM,
                len: HRAM_LEN,
                writable: true,
            },
        ];
        if sram_len != 0 {
            spaces.push(PhysicalCdlSpace {
                space: SRAM,
                len: sram_len,
                writable: true,
            });
        }
        Self {
            inner: PhysicalCdl::new(config, &spaces, epoch),
            rom_len,
            vram_len,
            sram_len,
            wram_len,
            pending_insn: None,
            expect_cb_subop: false,
        }
    }

    #[must_use]
    pub(crate) const fn valid(config: CdlConfig) -> bool {
        config.cpus.is_valid_for(GB_SM83_MASK)
    }

    #[must_use]
    pub(crate) const fn config(&self) -> CdlConfig {
        self.inner.config()
    }

    #[must_use]
    pub(crate) const fn epoch(&self) -> u64 {
        self.inner.epoch()
    }

    pub(crate) fn reconfigure(&mut self, config: CdlConfig, new_epoch: u64) -> bool {
        let changed = self.inner.reconfigure(config, new_epoch);
        if changed {
            self.pending_insn = None;
            self.expect_cb_subop = false;
        }
        changed
    }

    pub(crate) fn clear(&mut self, new_epoch: u64) {
        self.inner.clear(new_epoch);
        self.pending_insn = None;
        self.expect_cb_subop = false;
    }

    fn resolve(&self, banked: GbBankedAddress) -> Option<(AddressSpace, u64)> {
        resolve_cdl_offset(
            banked,
            self.rom_len,
            self.vram_len,
            self.sram_len,
            self.wram_len,
        )
    }

    /// Fold retained observer events into per-bank physical CDL flags.
    pub(crate) fn record_events(&mut self, events: &[GbObservedEvent]) {
        for &event in events {
            match event {
                GbObservedEvent::Insn { banked, .. } => {
                    if let Some((space, offset)) = self.resolve(banked) {
                        self.inner.mark(space, offset, CdlFlags::CODE, false);
                    }
                    self.pending_insn = Some(banked);
                    self.expect_cb_subop = false;
                }
                GbObservedEvent::BusAccess {
                    banked,
                    kind,
                    role,
                    data,
                    ..
                } => self.record_bus_access(banked, kind, role, data),
                GbObservedEvent::Interrupt { .. } | GbObservedEvent::PpuLine { .. } => {}
            }
        }
    }

    fn record_bus_access(
        &mut self,
        banked: GbBankedAddress,
        kind: Sm83CycleKind,
        role: Sm83CycleRole,
        data: u8,
    ) {
        match (kind, role) {
            (Sm83CycleKind::Fetch, Sm83CycleRole::Opcode) => {
                if self.pending_insn == Some(banked) {
                    self.pending_insn = None;
                    self.expect_cb_subop = data == 0xcb;
                } else if self.expect_cb_subop {
                    self.expect_cb_subop = false;
                    if let Some((space, offset)) = self.resolve(banked) {
                        self.inner.mark(space, offset, CdlFlags::OPERAND, false);
                    }
                } else {
                    self.expect_cb_subop = data == 0xcb;
                    if let Some((space, offset)) = self.resolve(banked) {
                        self.inner.mark(space, offset, CdlFlags::CODE, false);
                    }
                }
            }
            (Sm83CycleKind::Fetch | Sm83CycleKind::Read, Sm83CycleRole::Operand) => {
                self.expect_cb_subop = false;
                if let Some((space, offset)) = self.resolve(banked) {
                    self.inner.mark(space, offset, CdlFlags::OPERAND, false);
                }
            }
            (Sm83CycleKind::Read, Sm83CycleRole::Data | Sm83CycleRole::Stack) => {
                if let Some((space, offset)) = self.resolve(banked) {
                    self.inner.mark(space, offset, CdlFlags::DATA_READ, false);
                }
            }
            (
                Sm83CycleKind::Write,
                Sm83CycleRole::Data | Sm83CycleRole::Stack | Sm83CycleRole::Dispatch,
            ) => {
                if let Some((space, offset)) = self.resolve(banked)
                    && space != ROM
                {
                    self.inner.mark(space, offset, CdlFlags::DATA_WRITE, true);
                }
            }
            _ => {}
        }
    }

    /// Read recorded CDL flags from a physical Game Boy address space.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] when `space` or range is out of bounds.
    pub(crate) fn read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.inner.read(space, offset, len)
    }

    /// Read recorded CDL flags from a specific bank of `ROM`, `VRAM`, `SRAM`, or `WRAM`.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] when `space` is unbanked or the bank/range is out of bounds.
    pub(crate) fn read_bank(
        &self,
        space: AddressSpace,
        bank: u16,
        offset_in_bank: usize,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        let width = bank_byte_len(space).ok_or(DebugError::InvalidTarget)?;
        if offset_in_bank
            .checked_add(len)
            .is_none_or(|end| end > width)
        {
            return Err(DebugError::InvalidTarget);
        }
        let base = u64::from(bank)
            .checked_mul(u64::try_from(width).map_err(|_| DebugError::InvalidTarget)?)
            .and_then(|start| start.checked_add(u64::try_from(offset_in_bank).ok()?))
            .ok_or(DebugError::InvalidTarget)?;
        self.inner.read(space, base, len)
    }

    /// Summarize CDL coverage for one bank of `ROM`, `VRAM`, `SRAM`, or `WRAM`.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] when `space` is unbanked or `bank` is out of range.
    pub(crate) fn bank_summary(
        &self,
        space: AddressSpace,
        bank: u16,
    ) -> Result<CdlSpaceSummary, DebugError> {
        let width = bank_byte_len(space).ok_or(DebugError::InvalidTarget)?;
        let flags = self.read_bank(space, bank, 0, width)?;
        let mut code_bytes = 0u64;
        let mut operand_bytes = 0u64;
        let mut data_read_bytes = 0u64;
        let mut data_write_bytes = 0u64;
        let mut modified_code_bytes = 0u64;
        let mut unclassified_bytes = 0u64;
        for &entry in &flags {
            if entry.is_empty() {
                unclassified_bytes += 1;
                continue;
            }
            if entry.contains(CdlFlags::CODE) {
                code_bytes += 1;
            }
            if entry.contains(CdlFlags::OPERAND) {
                operand_bytes += 1;
            }
            if entry.contains(CdlFlags::DATA_READ) {
                data_read_bytes += 1;
            }
            if entry.contains(CdlFlags::DATA_WRITE) {
                data_write_bytes += 1;
            }
            if entry.contains(CdlFlags::MODIFIED_CODE) {
                modified_code_bytes += 1;
            }
        }
        Ok(CdlSpaceSummary {
            space,
            total_bytes: u64::try_from(flags.len()).unwrap_or(u64::MAX),
            code_bytes,
            operand_bytes,
            data_read_bytes,
            data_write_bytes,
            modified_code_bytes,
            unclassified_bytes,
        })
    }

    #[must_use]
    pub(crate) fn summary(&self) -> CdlSummary {
        self.inner.summary()
    }
}
