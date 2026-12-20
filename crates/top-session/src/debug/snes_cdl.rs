// SPDX-License-Identifier: MPL-2.0
//! Opt-in Code/Data Logger (CDL) and S-CPU `E`/`M`/`X` width hints for SNES.
//!
//! Host-only session metadata, never serialized into a savestate and costing
//! nothing when disabled. Tracks physical `WRAM`, `SRAM`, `ROM` (S-CPU) and
//! `ARAM` (SPC700). Logical S-CPU accesses are resolved side-effect-free; DMA
//! and HDMA beats are never recorded as CPU code or data.

use alloc::{vec, vec::Vec};
use top_core::snes::{CpuWidthFlags, Memory, SpcCycle, SpcCycleRole};
use top_host_api::{
    AddressSpace, CdlConfig, CdlFlags, CdlSpaceSummary, CdlSummary, DebugError, MAX_CDL_ROM_BYTES,
    MAX_CDL_SRAM_BYTES,
    snes::{ARAM, CPU_MASK, ROM, SMP_MASK, SRAM, WRAM},
};

const WRAM_LEN: usize = 0x2_0000;
const ARAM_LEN: usize = 0x1_0000;

const SPACES: [AddressSpace; 4] = [WRAM, SRAM, ROM, ARAM];
const WRAM_IDX: usize = 0;
const SRAM_IDX: usize = 1;
const ROM_IDX: usize = 2;
const ARAM_IDX: usize = 3;

/// Observed 65C816 `(E, M, X)` width states recorded by the CDL for a byte.
///
/// Each bit corresponds to one of the five reachable `(E, M, X)` combinations.
/// When a byte has been executed under a single width combination, listings at
/// off-PC addresses can disambiguate immediate operand lengths without relying
/// on the live CPU's current flags. When executed under multiple combinations,
/// [`Self::is_ambiguous`] reports the ambiguity while [`Self::m_flag`] and
/// [`Self::x_flag`] still resolve whichever width remained invariant.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct SnesWidthHint(u8);

impl SnesWidthHint {
    pub const NONE: Self = Self(0);
    /// Emulation mode (`E = 1`, `M = 1`, `X = 1`).
    pub const EMULATION: Self = Self(1 << 0);
    /// Native mode with 8-bit `A` and 8-bit `X`/`Y` (`E = 0`, `M = 1`, `X = 1`).
    pub const NATIVE_M8_X8: Self = Self(1 << 1);
    /// Native mode with 8-bit `A` and 16-bit `X`/`Y` (`E = 0`, `M = 1`, `X = 0`).
    pub const NATIVE_M8_X16: Self = Self(1 << 2);
    /// Native mode with 16-bit `A` and 8-bit `X`/`Y` (`E = 0`, `M = 0`, `X = 1`).
    pub const NATIVE_M16_X8: Self = Self(1 << 3);
    /// Native mode with 16-bit `A` and 16-bit `X`/`Y` (`E = 0`, `M = 0`, `X = 0`).
    pub const NATIVE_M16_X16: Self = Self(1 << 4);

    const M8_BITS: u8 = Self::EMULATION.0 | Self::NATIVE_M8_X8.0 | Self::NATIVE_M8_X16.0;
    const M16_BITS: u8 = Self::NATIVE_M16_X8.0 | Self::NATIVE_M16_X16.0;
    const X8_BITS: u8 = Self::EMULATION.0 | Self::NATIVE_M8_X8.0 | Self::NATIVE_M16_X8.0;
    const X16_BITS: u8 = Self::NATIVE_M8_X16.0 | Self::NATIVE_M16_X16.0;

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Encode one observed `(E, M, X)` state into its single hint bit.
    #[must_use]
    pub const fn from_flags(flags: CpuWidthFlags) -> Self {
        let flags = flags.normalized();
        if flags.e {
            Self::EMULATION
        } else {
            match (flags.m, flags.x) {
                (true, true) => Self::NATIVE_M8_X8,
                (true, false) => Self::NATIVE_M8_X16,
                (false, true) => Self::NATIVE_M16_X8,
                (false, false) => Self::NATIVE_M16_X16,
            }
        }
    }

    /// True when the byte was executed under more than one `(E, M, X)` state.
    #[must_use]
    pub const fn is_ambiguous(self) -> bool {
        self.0.count_ones() > 1
    }

    /// Unambiguous observed `M` flag (`true` = 8-bit, `false` = 16-bit), or
    /// `None` if unexecuted or observed with both widths.
    #[must_use]
    pub const fn m_flag(self) -> Option<bool> {
        match (self.0 & Self::M8_BITS != 0, self.0 & Self::M16_BITS != 0) {
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        }
    }

    /// Unambiguous observed `X` flag (`true` = 8-bit, `false` = 16-bit), or
    /// `None` if unexecuted or observed with both widths.
    #[must_use]
    pub const fn x_flag(self) -> Option<bool> {
        match (self.0 & Self::X8_BITS != 0, self.0 & Self::X16_BITS != 0) {
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        }
    }

    /// Unambiguous observed `E` flag, or `None` if unexecuted or observed in
    /// both emulation and native modes.
    #[must_use]
    pub const fn emulation(self) -> Option<bool> {
        match (
            self.0 & Self::EMULATION.0 != 0,
            self.0 & !Self::EMULATION.0 != 0,
        ) {
            (true, false) => Some(true),
            (false, true) => Some(false),
            _ => None,
        }
    }

    /// Resolve width flags for disassembly, preferring any unambiguous recorded
    /// CDL width over `fallback` (typically the live CPU flags).
    #[must_use]
    pub fn resolve(self, fallback: CpuWidthFlags) -> CpuWidthFlags {
        if self.is_empty() {
            return fallback.normalized();
        }
        let m = self.m_flag().unwrap_or(fallback.m);
        let x = self.x_flag().unwrap_or(fallback.x);
        let e = if !m || !x {
            false
        } else {
            self.emulation().unwrap_or(fallback.e)
        };
        CpuWidthFlags { e, m, x }.normalized()
    }
}

pub(crate) struct SnesCdl {
    config: CdlConfig,
    epoch: u64,
    tables: [Vec<CdlFlags>; 4],
    /// Per-byte S-CPU `(E, M, X)` width hints for `[WRAM, SRAM, ROM]`.
    width_hints: [Vec<SnesWidthHint>; 3],
    access_widths: [Vec<SnesWidthHint>; 3],
    ram_code_writes: u64,
}

impl SnesCdl {
    #[must_use]
    pub(crate) fn new(config: CdlConfig, rom_len: usize, sram_len: usize, epoch: u64) -> Self {
        let rom_cap = rom_len.min(MAX_CDL_ROM_BYTES);
        let sram_cap = sram_len.min(MAX_CDL_SRAM_BYTES);
        let track_cpu = config.cpus.contains(CPU_MASK);
        let width_hints = if track_cpu {
            [
                vec![SnesWidthHint::NONE; WRAM_LEN],
                vec![SnesWidthHint::NONE; sram_cap],
                vec![SnesWidthHint::NONE; rom_cap],
            ]
        } else {
            [Vec::new(), Vec::new(), Vec::new()]
        };
        Self {
            config,
            epoch,
            tables: [
                vec![CdlFlags::NONE; WRAM_LEN],
                vec![CdlFlags::NONE; sram_cap],
                vec![CdlFlags::NONE; rom_cap],
                vec![CdlFlags::NONE; ARAM_LEN],
            ],
            access_widths: width_hints.clone(),
            width_hints,
            ram_code_writes: 0,
        }
    }

    #[must_use]
    pub(crate) const fn config(&self) -> CdlConfig {
        self.config
    }

    #[must_use]
    pub(crate) const fn epoch(&self) -> u64 {
        self.epoch
    }

    #[must_use]
    pub(crate) const fn valid(config: CdlConfig) -> bool {
        config.cpus.is_valid_for(CPU_MASK.union(SMP_MASK))
    }

    pub(crate) fn reconfigure(
        &mut self,
        config: CdlConfig,
        rom_len: usize,
        sram_len: usize,
        epoch: u64,
    ) -> bool {
        if self.config == config {
            return false;
        }
        *self = Self::new(config, rom_len, sram_len, epoch);
        true
    }

    pub(crate) fn clear(&mut self, epoch: u64) {
        for table in &mut self.tables {
            table.fill(CdlFlags::NONE);
        }
        for hints in &mut self.width_hints {
            hints.fill(SnesWidthHint::NONE);
        }
        for hints in &mut self.access_widths {
            hints.fill(SnesWidthHint::NONE);
        }
        self.ram_code_writes = 0;
        self.epoch = epoch;
    }

    pub(crate) fn record_cpu_fetch(
        &mut self,
        backing: Option<(Memory, usize)>,
        flags: CpuWidthFlags,
    ) {
        if !self.config.cpus.contains(CPU_MASK) {
            return;
        }
        let Some((table, offset)) = backing.and_then(cpu_table_index) else {
            return;
        };
        if let Some(slot) = self.tables[table].get_mut(offset) {
            *slot |= CdlFlags::CODE;
        }
        if let Some(hint) = self.width_hints[table].get_mut(offset) {
            hint.0 |= SnesWidthHint::from_flags(flags).0;
        }
        self.record_width(table, offset, Some(flags));
    }

    pub(crate) fn record_cpu_operand(
        &mut self,
        backing: Option<(Memory, usize)>,
        flags: Option<CpuWidthFlags>,
    ) {
        if !self.config.cpus.contains(CPU_MASK) {
            return;
        }
        let Some((table, offset)) = backing.and_then(cpu_table_index) else {
            return;
        };
        if let Some(slot) = self.tables[table].get_mut(offset) {
            *slot |= CdlFlags::OPERAND;
        }
        self.record_width(table, offset, flags);
    }

    pub(crate) fn record_cpu_data(
        &mut self,
        backing: Option<(Memory, usize)>,
        write: bool,
        flags: Option<CpuWidthFlags>,
    ) {
        if !self.config.cpus.contains(CPU_MASK) {
            return;
        }
        let Some((table, offset)) = backing.and_then(cpu_table_index) else {
            return;
        };
        let Some(slot) = self.tables[table].get_mut(offset) else {
            return;
        };
        if write {
            if table == ROM_IDX {
                return;
            }
            if slot.intersects(CdlFlags::CODE | CdlFlags::OPERAND) {
                *slot |= CdlFlags::MODIFIED_CODE;
                self.ram_code_writes = self.ram_code_writes.saturating_add(1);
            }
            *slot |= CdlFlags::DATA_WRITE;
        } else {
            *slot |= CdlFlags::DATA_READ;
        }
        self.record_width(table, offset, flags);
    }

    fn record_width(&mut self, table: usize, offset: usize, flags: Option<CpuWidthFlags>) {
        if let Some(flags) = flags
            && let Some(hint) = self.access_widths[table].get_mut(offset)
        {
            hint.0 |= SnesWidthHint::from_flags(flags).0;
        }
    }

    pub(crate) fn record_spc_cycle(
        &mut self,
        cycle: SpcCycle,
        role: SpcCycleRole,
        ipl_enabled: bool,
        aram_writable: bool,
    ) {
        if !self.config.cpus.contains(SMP_MASK) {
            return;
        }
        match (role, cycle) {
            (SpcCycleRole::OpcodeFetch, SpcCycle::Read(addr, _))
                if !(ipl_enabled && addr >= 0xffc0) =>
            {
                if let Some(slot) = self.tables[ARAM_IDX].get_mut(usize::from(addr)) {
                    *slot |= CdlFlags::CODE;
                }
            }
            (SpcCycleRole::OperandFetch, SpcCycle::Read(addr, _))
                if !(ipl_enabled && addr >= 0xffc0) =>
            {
                if let Some(slot) = self.tables[ARAM_IDX].get_mut(usize::from(addr)) {
                    *slot |= CdlFlags::OPERAND;
                }
            }
            (SpcCycleRole::DataRead, SpcCycle::Read(addr, _))
                if !(0x00f0..=0x00ff).contains(&addr) && !(ipl_enabled && addr >= 0xffc0) =>
            {
                if let Some(slot) = self.tables[ARAM_IDX].get_mut(usize::from(addr)) {
                    *slot |= CdlFlags::DATA_READ;
                }
            }
            (SpcCycleRole::DataWrite, SpcCycle::Write(addr, _)) if aram_writable => {
                if let Some(slot) = self.tables[ARAM_IDX].get_mut(usize::from(addr)) {
                    if slot.intersects(CdlFlags::CODE | CdlFlags::OPERAND) {
                        *slot |= CdlFlags::MODIFIED_CODE;
                        self.ram_code_writes = self.ram_code_writes.saturating_add(1);
                    }
                    *slot |= CdlFlags::DATA_WRITE;
                }
            }
            _ => {}
        }
    }

    #[must_use]
    pub(crate) fn width_hint(&self, backing: (Memory, usize)) -> Option<SnesWidthHint> {
        let (table, offset) = cpu_table_index(backing)?;
        let hint = *self.width_hints[table].get(offset)?;
        (!hint.is_empty()).then_some(hint)
    }

    #[must_use]
    pub(crate) fn access_width_hint(&self, backing: (Memory, usize)) -> Option<SnesWidthHint> {
        let (table, offset) = cpu_table_index(backing)?;
        let hint = *self.access_widths[table].get(offset)?;
        (!hint.is_empty()).then_some(hint)
    }

    pub(crate) fn read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        let index = SPACES
            .iter()
            .position(|&candidate| candidate == space)
            .ok_or(DebugError::InvalidTarget)?;
        let start = usize::try_from(offset).map_err(|_| DebugError::InvalidTarget)?;
        let end = start.checked_add(len).ok_or(DebugError::InvalidTarget)?;
        self.tables[index]
            .get(start..end)
            .map(<[CdlFlags]>::to_vec)
            .ok_or(DebugError::InvalidTarget)
    }

    #[must_use]
    pub(crate) fn summary(&self) -> CdlSummary {
        CdlSummary {
            config: Some(self.config),
            epoch: self.epoch,
            ram_code_writes: self.ram_code_writes,
            spaces: SPACES
                .iter()
                .zip(&self.tables)
                .filter(|(_, table)| !table.is_empty())
                .map(|(&space, table)| summarize(space, table))
                .collect(),
        }
    }
}

const fn cpu_table_index(backing: (Memory, usize)) -> Option<(usize, usize)> {
    match backing.0 {
        Memory::Wram => Some((WRAM_IDX, backing.1)),
        Memory::Sram => Some((SRAM_IDX, backing.1)),
        Memory::Rom => Some((ROM_IDX, backing.1)),
        Memory::Aram | Memory::Vram | Memory::Cgram | Memory::Oam => None,
    }
}

fn summarize(space: AddressSpace, table: &[CdlFlags]) -> CdlSpaceSummary {
    let count = |flag: CdlFlags| {
        u64::try_from(table.iter().filter(|entry| entry.contains(flag)).count()).unwrap_or(u64::MAX)
    };
    let unclassified =
        u64::try_from(table.iter().filter(|entry| entry.is_empty()).count()).unwrap_or(u64::MAX);
    CdlSpaceSummary {
        space,
        total_bytes: u64::try_from(table.len()).unwrap_or(u64::MAX),
        code_bytes: count(CdlFlags::CODE),
        operand_bytes: count(CdlFlags::OPERAND),
        data_read_bytes: count(CdlFlags::DATA_READ),
        data_write_bytes: count(CdlFlags::DATA_WRITE),
        modified_code_bytes: count(CdlFlags::MODIFIED_CODE),
        unclassified_bytes: unclassified,
    }
}
