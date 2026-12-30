// SPDX-License-Identifier: MPL-2.0
//! Debugger `Probe` and [`NeoBoard`] integration for Neo Geo AES/MVS
//! cartridges (`System<NeoGeo>`).
//!
//! Wires every merged Neo Geo debugger panel through the single session gate
//! (plan D10, ADR-0005):
//!
//! - **DBG3 (#1193, LSPC/graphics panel):** `lspc_supported`, `lspc`,
//!   `lspc_sprite_tile`, `lspc_fix_tile` via [`crate::cartridge_lspc_view`].
//! - **DBG5 (#1203, YM2610 panel & sound-command player):** `ym2610_ext`,
//!   `ym2610_view`, `set_ym2610_mix`, `ym2610_send_sound_command`,
//!   `ym2610_set_hold_68000`, `ym2610_reset_sound`, `set_ym2610_vgm_capture`,
//!   `clear_ym2610_vgm_capture`, `ym2610_vgm_page`, `ym2610_vgm_capture_take`.
//! - **DBG6 (#1217, system panel):** `neogeo_system_supported`,
//!   `NeoGeoProbeExt::neogeo_system_view`, `neogeo_set_live_dips`, `neogeo_write_debug_dips`.

use alloc::{boxed::Box, string::String, sync::Arc, vec::Vec};
use top_core::neogeo::prelude::*;
use top_core::{
    DebugRegisterId, DebugRegisterPoke, DebugRegisterPokeError, DebugWriteMemoryError,
    M68kRegisters, System, Z80Registers,
    neogeo::{
        Board, Input, NeoGeo, NeoGeoCpu, NeoGeoDebugMemory, NeoGeoMemoryWrite, NeoGeoWriteSpace,
        mvs::DIP_LIVE_MASK,
    },
};
use top_host_api::{
    AddressSpace, CallHistory, CdlConfig, CdlFlags, CdlSummary, DebugCpu, DebugError, FreezeEntry,
    LastWriter, ListingLine, Location, LspcHitTest, LspcProbeExt, LspcView, MdProfilerView,
    MemorySearchPage, MemorySearchRefinement, MemorySearchRequest, MemorySearchRevision,
    MemorySearchSummary, MutationChange, MutationOrigin, NeoBeamGrid, NeoBusProfile, NeoBusView,
    NeoEventsProfile, NeoEventsView, NeoFaultsView, NeoGeoLspcCounters, NeoGeoProbeExt,
    NeoSystemDebug, Probe, Register, RegisterPoke, Rule, RuleId, SourceId, SourceView, StepUnit,
    Time, TraceConfig, TraceCpuMask, TraceLogView, TranscriptView, Ym2610AdpcmRow, Ym2610Debug,
    Ym2610MixControl, Ym2610ProbeExt, Ym2610ProvenancePage, Ym2610ProvenanceQuery,
    Ym2610VgmCapture, Ym2610VgmPage,
};

use super::NeoGeoSession;
use crate::debug::{
    neo::{
        self, NEO_M68K, NEO_M68K_SPACE, NEO_Z80, NEO_Z80_SPACE, NeoBoard, NeoCpu, NeoMapAccess,
        NeoMapRegion,
    },
    neo_analysis::NeoFaultProfile,
    neo_system::{cartridge_system_view, debug_dips_write_error},
    ym2610::{
        BoardMeta, cartridge_ym2610_vgm_capture_from_log, cartridge_ym2610_view_with_vgm,
        mix_to_stem_mask,
    },
};

pub(super) const STORAGE: [(AddressSpace, &str, NeoGeoDebugMemory); 17] = [
    (AddressSpace(2), "Work RAM", NeoGeoDebugMemory::Work),
    (AddressSpace(3), "Z80 RAM", NeoGeoDebugMemory::SoundRam),
    (
        neo::video::PALETTE,
        "Palette RAM",
        NeoGeoDebugMemory::Palette,
    ),
    (AddressSpace(5), "Program ROM", NeoGeoDebugMemory::Program),
    (AddressSpace(6), "BIOS ROM", NeoGeoDebugMemory::Bios),
    (AddressSpace(7), "Backup RAM", NeoGeoDebugMemory::Backup),
    (AddressSpace(8), "Memory card", NeoGeoDebugMemory::Card),
    (AddressSpace(9), "LSPC VRAM", NeoGeoDebugMemory::Vram),
    (
        AddressSpace(10),
        "Sprite ROM (C)",
        NeoGeoDebugMemory::Sprites,
    ),
    (
        AddressSpace(11),
        "Cartridge fix (S)",
        NeoGeoDebugMemory::CartridgeFix,
    ),
    (
        AddressSpace(12),
        "Board fix (SFIX)",
        NeoGeoDebugMemory::BoardFix,
    ),
    (AddressSpace(13), "M1 ROM", NeoGeoDebugMemory::M1),
    (
        AddressSpace(14),
        "Board SM1 ROM",
        NeoGeoDebugMemory::BoardSm1,
    ),
    (
        AddressSpace(15),
        "ADPCM-A ROM (V_A)",
        NeoGeoDebugMemory::AdpcmA,
    ),
    (
        AddressSpace(16),
        "ADPCM-B ROM (V_B)",
        NeoGeoDebugMemory::AdpcmB,
    ),
    (AddressSpace(17), "Cart RAM", NeoGeoDebugMemory::CartRam),
    (AddressSpace(18), "PVC RAM", NeoGeoDebugMemory::PvcRam),
];

const SPACES: [(AddressSpace, &str); 19] = [
    (NEO_M68K_SPACE, "68000 memory"),
    (NEO_Z80_SPACE, "Z80 memory"),
    (STORAGE[0].0, STORAGE[0].1),
    (STORAGE[1].0, STORAGE[1].1),
    (STORAGE[2].0, STORAGE[2].1),
    (STORAGE[3].0, STORAGE[3].1),
    (STORAGE[4].0, STORAGE[4].1),
    (STORAGE[5].0, STORAGE[5].1),
    (STORAGE[6].0, STORAGE[6].1),
    (STORAGE[7].0, STORAGE[7].1),
    (STORAGE[8].0, STORAGE[8].1),
    (STORAGE[9].0, STORAGE[9].1),
    (STORAGE[10].0, STORAGE[10].1),
    (STORAGE[11].0, STORAGE[11].1),
    (STORAGE[12].0, STORAGE[12].1),
    (STORAGE[13].0, STORAGE[13].1),
    (STORAGE[14].0, STORAGE[14].1),
    (STORAGE[15].0, STORAGE[15].1),
    (STORAGE[16].0, STORAGE[16].1),
];

const CPUS: [DebugCpu; 2] = neo::cpus::<System<NeoGeo>>();

fn neogeo_beam_grid(system: &System<NeoGeo>) -> NeoBeamGrid {
    let (dot_ticks, dots, lines, cut_line) =
        NeoGeo::beam_grid_for(system.neogeo_board(), system.neogeo_tv_standard());
    NeoBeamGrid::new(dot_ticks, dots, lines, cut_line)
}

const MAIN_MAP: [NeoMapRegion; 8] = [
    NeoMapRegion {
        start: 0x00_0000,
        len: 0x00_0080,
        access: NeoMapAccess::ReadOnly,
        banked: true,
        name: "Vectors",
    },
    NeoMapRegion {
        start: 0x00_0080,
        len: 0x0f_ff80,
        access: NeoMapAccess::ReadOnly,
        banked: false,
        name: "Program ROM (fixed)",
    },
    NeoMapRegion {
        start: 0x10_0000,
        len: 0x10_0000,
        access: NeoMapAccess::ReadWrite,
        banked: true,
        name: "Work RAM",
    },
    NeoMapRegion {
        start: 0x20_0000,
        len: 0x10_0000,
        access: NeoMapAccess::ReadOnly,
        banked: true,
        name: "Program ROM (banked)",
    },
    NeoMapRegion {
        start: 0x40_0000,
        len: 0x40_0000,
        access: NeoMapAccess::ReadOnly,
        banked: true,
        name: "Palette RAM",
    },
    NeoMapRegion {
        start: 0x80_0000,
        len: 0x40_0000,
        access: NeoMapAccess::ReadOnly,
        banked: true,
        name: "Memory card",
    },
    NeoMapRegion {
        start: 0xc0_0000,
        len: 0x10_0000,
        access: NeoMapAccess::ReadOnly,
        banked: true,
        name: "BIOS ROM",
    },
    NeoMapRegion {
        start: 0xd0_0000,
        len: 0x10_0000,
        access: NeoMapAccess::ReadOnly,
        banked: true,
        name: "Backup RAM",
    },
];

impl NeoGeoSession {
    /// The 68000 windows the debugger reaches, for the GDB stub memory map.
    #[must_use]
    pub fn neo_main_map(&self) -> &'static [NeoMapRegion] {
        <System<NeoGeo> as NeoBoard>::MAIN_MAP
    }
}

fn write_space(space: AddressSpace) -> Option<NeoGeoWriteSpace> {
    match space {
        NEO_M68K_SPACE => Some(NeoGeoWriteSpace::Main),
        NEO_Z80_SPACE => Some(NeoGeoWriteSpace::Sound),
        _ => STORAGE
            .iter()
            .find(|&&(id, ..)| id == space)
            .map(|&(.., memory)| NeoGeoWriteSpace::Storage(memory)),
    }
}

fn host_space(space: NeoGeoWriteSpace) -> AddressSpace {
    match space {
        NeoGeoWriteSpace::Main => NEO_M68K_SPACE,
        NeoGeoWriteSpace::Sound => NEO_Z80_SPACE,
        NeoGeoWriteSpace::Storage(memory) => STORAGE
            .iter()
            .find(|&&(.., block)| block == memory)
            .map_or(NEO_M68K_SPACE, |&(id, ..)| id),
    }
}

const fn write_error(error: DebugWriteMemoryError) -> DebugError {
    match error {
        DebugWriteMemoryError::Provisional | DebugWriteMemoryError::Unavailable => {
            DebugError::Unavailable
        }
        DebugWriteMemoryError::Refused => DebugError::Refused,
        DebugWriteMemoryError::InvalidTarget => DebugError::InvalidTarget,
    }
}

const fn poke_error(error: DebugRegisterPokeError) -> DebugError {
    match error {
        DebugRegisterPokeError::Provisional | DebugRegisterPokeError::Unavailable => {
            DebugError::Unavailable
        }
        DebugRegisterPokeError::Refused => DebugError::Refused,
        DebugRegisterPokeError::InvalidTarget => DebugError::InvalidTarget,
    }
}

impl NeoBoard for System<NeoGeo> {
    const SPACES: &'static [(AddressSpace, &'static str)] = &SPACES;
    /// Work RAM starts at `$100000` on 68000 and `$F800` on Z80.
    const RAM_START: [u32; 2] = [0x10_0000, 0xf800];
    /// Work RAM and Z80 RAM.
    const FREEZABLE: &'static [AddressSpace] = &[STORAGE[0].0, STORAGE[1].0];
    const MAIN_MAP: &'static [NeoMapRegion] = &MAIN_MAP;
    /// Program ROM, BIOS ROM and Z80 RAM.
    const CDL_SPACES: &'static [AddressSpace] = &[STORAGE[3].0, STORAGE[4].0, STORAGE[1].0];
    const BANKED: bool = true;
    const VRAM: AddressSpace = STORAGE[7].0;

    fn bus_profile(&self) -> NeoBusProfile {
        NeoBusProfile {
            board: "Neo Geo",
            watchdog_period_ticks: self.neogeo_grid().watchdog(),
            dma_hold: false,
            sound_bus_request: false,
        }
    }

    fn events_profile(&self) -> Option<NeoEventsProfile> {
        Some(NeoEventsProfile {
            board: "Neo Geo",
            grid: neogeo_beam_grid(self),
            cd: false,
        })
    }

    fn fault_profile(&self) -> NeoFaultProfile {
        let grid = self.neogeo_board().lspc_grid_for(self.neogeo_tv_standard());
        let first = u32::try_from(grid.first_visible_line()).unwrap_or_default();
        let height = u32::try_from(grid.active_height()).unwrap_or_default();
        NeoFaultProfile {
            cpu_cycle_ticks: u64::from(self.neogeo_grid().m68000().get()),
            lspc_ports: Some(0x3c_0000),
            picture: Some((neogeo_beam_grid(self), first..first + height)),
        }
    }

    fn bus_time(&self) -> fn(u64) -> Time {
        match self.neogeo_board() {
            Board::Aes => Time::ng_aes,
            Board::Mvs => Time::ng_mvs,
        }
    }

    fn cdl_target(&self, cpu: NeoCpu, address: u32) -> Option<(AddressSpace, u64)> {
        match cpu {
            NeoCpu::M68k => {
                let address = address & 0xff_ffff;
                if (0x00_0080..=0x0f_ffff).contains(&address) {
                    Some((STORAGE[3].0, u64::from(address)))
                } else if (0x20_0000..=0x2f_ffff).contains(&address) {
                    let bp = self.neogeo_debug_banks_protection();
                    let offset = bp.p_bank_base + (address as usize & 0x0f_ffff);
                    Some((STORAGE[3].0, offset as u64))
                } else if (0xc0_0000..=0xcf_ffff).contains(&address) {
                    let bios = self.neogeo_debug_memory(NeoGeoDebugMemory::Bios);
                    if bios.is_empty() {
                        None
                    } else {
                        Some((STORAGE[4].0, (address as usize & (bios.len() - 1)) as u64))
                    }
                } else {
                    None
                }
            }
            NeoCpu::Z80 => {
                let address = address & 0xffff;
                if address >= 0xf800 {
                    Some((STORAGE[1].0, u64::from(address - 0xf800)))
                } else {
                    None
                }
            }
        }
    }

    fn sprite_lines(&self) -> Option<Vec<u16>> {
        Some(self.neogeo_debug_sprite_lines())
    }

    fn storage(&self, space: AddressSpace) -> Option<&[u8]> {
        let &(.., memory) = STORAGE.iter().find(|&&(id, ..)| id == space)?;
        Some(self.neogeo_debug_memory(memory))
    }

    fn main_byte(&self, address: u32) -> Option<u8> {
        self.neogeo_debug_main_byte(address)
    }

    fn sound_byte(&self, address: u16) -> Option<u8> {
        Some(self.neogeo_debug_sound_byte(address))
    }

    fn main_registers(&self) -> M68kRegisters {
        self.neogeo_main_registers()
    }

    fn main_pc(&self) -> u32 {
        self.neogeo_main_debug_pc()
    }

    fn sound_registers(&self) -> Z80Registers {
        self.neogeo_sound_registers()
    }

    fn location_pc(&self, cpu: NeoCpu) -> Option<u32> {
        self.neogeo_debug_location(match cpu {
            NeoCpu::M68k => NeoGeoCpu::Main,
            NeoCpu::Z80 => NeoGeoCpu::Sound,
        })
    }

    fn writer_target(&self, cpu: NeoCpu, address: u32) -> Option<(AddressSpace, u64)> {
        match cpu {
            NeoCpu::M68k => self
                .neogeo_debug_work_offset(address)
                .map(|offset| (STORAGE[0].0, offset as u64)),
            NeoCpu::Z80 => {
                let address = address & 0xffff;
                (address >= 0xf800).then_some((STORAGE[1].0, u64::from(address - 0xf800)))
            }
        }
    }

    fn debug_epoch(&self) -> u64 {
        self.neogeo_debug_epoch()
    }

    fn storage_base(space: AddressSpace) -> Option<(NeoCpu, u32)> {
        match space {
            id if id == STORAGE[0].0 => Some((NeoCpu::M68k, 0x10_0000)),
            id if id == STORAGE[1].0 => Some((NeoCpu::Z80, 0xf800)),
            id if id == STORAGE[3].0 => Some((NeoCpu::M68k, 0)),
            id if id == STORAGE[4].0 => Some((NeoCpu::M68k, 0xc0_0000)),
            _ => None,
        }
    }

    fn write_memory(
        &mut self,
        writes: &[(AddressSpace, u64, Vec<u8>)],
    ) -> Result<Vec<MutationChange>, DebugError> {
        let writes = writes
            .iter()
            .map(|(space, address, bytes)| {
                Ok(NeoGeoMemoryWrite {
                    space: write_space(*space).ok_or(DebugError::Unsupported)?,
                    address: *address,
                    bytes: bytes.clone(),
                })
            })
            .collect::<Result<Vec<_>, DebugError>>()?;
        Ok(self
            .neogeo_debug_write_memory(&writes)
            .map_err(write_error)?
            .into_iter()
            .map(|change| MutationChange::Memory {
                space: host_space(change.space),
                address: change.address,
                before: change.before,
                after: change.after,
            })
            .collect())
    }

    fn poke_registers(
        &mut self,
        pokes: &[(DebugRegisterId, u64)],
    ) -> Result<Vec<MutationChange>, DebugError> {
        let pokes: Vec<_> = pokes
            .iter()
            .map(|&(id, value)| DebugRegisterPoke { id, value })
            .collect();
        Ok(self
            .neogeo_debug_poke_registers(&pokes)
            .map_err(poke_error)?
            .into_iter()
            .map(|change| {
                let (master, name) = neo::change_register(change.id);
                MutationChange::Register {
                    master,
                    name,
                    before: change.before,
                    after: change.after,
                }
            })
            .collect())
    }
}

impl NeoGeoSession {
    fn start_cdl(&mut self, config: Option<CdlConfig>, edges: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        let physical = config
            .map(|c| super::cdl::Log::new(&self.system, c, edges).map(Box::new))
            .transpose()?;
        self.debug.analysis.set_cdl(&self.system, config)?;
        if physical.is_some() {
            self.debug.cart_access = Some(Arc::new(()));
        }
        self.debug.exec.obs.cart_cdl = physical;
        if let Some(cycles) = &mut self.debug.exec.obs.cycles {
            cycles.share_budget(config.is_some());
        }
        self.debug.analysis_changed(&self.system);
        Ok(())
    }

    fn neogeo_windows(
        &self,
        symbols: bool,
    ) -> Result<Vec<top_host_api::evidence::InstructionMapping>, DebugError> {
        self.admit_debug()?;
        let initial;
        let capture = if let Some(capture) = self.debug.exec.obs.cart.as_deref() {
            capture
        } else {
            initial = super::mapping::Capture::new(&self.system);
            &initial
        };
        Ok(capture.windows(&self.system, symbols))
    }
}

impl NeoGeoProbeExt for NeoGeoSession {
    fn neogeo_start_edges(&mut self, config: CdlConfig) -> Result<(), DebugError> {
        self.start_cdl(Some(config), true)
    }

    fn neogeo_edges(&self) -> Result<Option<top_host_api::NeoGeoEdges>, DebugError> {
        self.admit_debug()?;
        Ok(self
            .debug
            .exec
            .obs
            .cart_cdl
            .as_ref()
            .and_then(|log| log.edges.as_ref())
            .map(crate::debug::neo_edges::Log::snapshot))
    }

    fn neogeo_rom_windows(
        &self,
    ) -> Result<Vec<top_host_api::evidence::InstructionMapping>, DebugError> {
        self.neogeo_windows(false)
    }

    fn neogeo_symbol_windows(
        &self,
    ) -> Result<Vec<top_host_api::evidence::InstructionMapping>, DebugError> {
        self.neogeo_windows(true)
    }

    fn lspc_writes(
        &self,
        query: &top_host_api::NeoGeoVideoQuery,
    ) -> Result<top_host_api::NeoGeoVideoPage, DebugError> {
        self.admit_debug()?;
        self.debug.lspc_writes(query, self.cut())
    }

    fn neogeo_transfer(
        &self,
        source: top_host_api::SourceId,
        edge: u64,
    ) -> Result<Option<top_host_api::NeoGeoTransfer>, DebugError> {
        self.admit_debug()?;
        self.debug.transfer(source, edge, self.cut())
    }

    fn neogeo_writer_pc(
        &self,
        write: top_host_api::AppliedWrite,
    ) -> Result<Option<top_host_api::NeoGeoProducerPc>, DebugError> {
        self.admit_debug()?;
        Ok(self.debug.writer_pc(write))
    }

    fn neogeo_evidence_pc(
        &self,
        event: top_host_api::evidence::EvidenceKey,
    ) -> Result<Option<top_host_api::NeoGeoProducerPc>, DebugError> {
        self.admit_debug()?;
        let obs = &self.debug.exec.obs;
        let origins = if let Some(cycles) = &obs.cycles {
            &cycles.origins
        } else {
            &obs.cart_cdl
                .as_ref()
                .ok_or(DebugError::Unavailable)?
                .origins
        };
        let view = top_host_api::evidence::PhysicalEvidence::read(self)?;
        Ok(view
            .records()
            .iter()
            .position(|row| row.part.event == event)
            .and_then(|i| origins.get(i)))
    }

    fn set_neogeo_cycle_capture(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.exec.obs.cycles = if enabled {
            let mut cycles = super::cycles::Cycles::new(&self.system)?;
            cycles.share_budget(self.debug.exec.obs.cart_cdl.is_some());
            Some(Box::new(cycles))
        } else {
            None
        };
        Ok(())
    }

    fn neogeo_cdl_pc(
        &self,
        index: usize,
    ) -> Result<Option<top_host_api::NeoGeoProducerPc>, DebugError> {
        self.admit_debug()?;
        let log = self
            .debug
            .exec
            .obs
            .cart_cdl
            .as_ref()
            .ok_or(DebugError::Unavailable)?;
        Ok(log.origins.get(index))
    }

    fn neogeo_cdl_read(
        &self,
        store: top_host_api::evidence::StoreId,
        producer: Option<top_host_api::evidence::ProducerId>,
        offset: u64,
        out: &mut [CdlFlags],
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug
            .exec
            .obs
            .cart_cdl
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .read(store, producer, offset, out)
    }

    fn neogeo_cycle_seed(&self) -> Result<top_host_api::NeoGeoCycleSeed, DebugError> {
        self.admit_debug()?;
        let cycles = self
            .debug
            .exec
            .obs
            .cycles
            .as_ref()
            .ok_or(DebugError::Unavailable)?;
        Ok(cycles.seed(&self.system))
    }

    fn call_history_anchored(&self) -> Result<bool, DebugError> {
        self.admit_debug()?;
        Ok(self.debug.history_anchored(self.cut()))
    }

    fn neogeo_system_view(&self) -> Result<NeoSystemDebug, DebugError> {
        self.admit_debug()?;
        Ok(cartridge_system_view(&self.system))
    }

    fn neogeo_lspc_counters(&self) -> Option<NeoGeoLspcCounters> {
        self.admit_debug().ok()?;
        Some(crate::debug::lspc::cartridge_lspc_counters(&self.system))
    }
}

impl LspcProbeExt for NeoGeoSession {
    fn lspc_hit_test(&self, x: usize, y: usize) -> Option<LspcHitTest> {
        self.admit_debug().ok()?;
        crate::debug::lspc::cartridge_hit(&self.system, x, y)
    }

    fn lspc_history(&self, x: usize, y: usize) -> Option<top_host_api::LspcHistory> {
        self.admit_debug().ok()?;
        let surface = self.system.neogeo_video();
        if x >= top_core::neogeo::VIDEO_WIDTH || y >= surface.height() {
            return None;
        }
        Some(self.debug.lspc_history(x, y, self.cut()))
    }
}

impl Ym2610ProbeExt for NeoGeoSession {
    fn ym2610_view(&self) -> Result<Ym2610Debug, DebugError> {
        self.admit_debug()?;
        Ok(cartridge_ym2610_view_with_vgm(
            &self.system,
            self.debug.ym2610_mix,
            self.debug.sound_commands.iter().copied().collect(),
            self.debug.vgm.as_ref(),
        ))
    }

    fn set_ym2610_mix(&mut self, mix: Ym2610MixControl) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.ym2610_mix = mix;
        let (mask, _solo_active) = mix_to_stem_mask(mix);
        self.system.neogeo_set_ym2610_preview_mix(mask);
        Ok(())
    }

    fn ym2610_send_sound_command(&mut self, command: u8) -> Result<(), DebugError> {
        self.admit_debug()?;
        let reply_before = self.system.neogeo_sound_mailbox().1;
        self.system
            .neogeo_debug_send_sound_command(command)
            .map_err(write_error)?;
        self.debug.reset_cycles();
        self.cold_boot_invalidated = true;
        self.debug
            .record_sound_command(self.cut(), command, reply_before);
        Ok(())
    }

    fn ym2610_set_hold_68000(&mut self, held: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.system
            .neogeo_debug_set_hold_68000(held)
            .map_err(write_error)?;
        if held {
            self.cold_boot_invalidated = true;
        }
        Ok(())
    }

    fn ym2610_reset_sound(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.system
            .neogeo_debug_reset_sound()
            .map_err(write_error)?;
        self.debug.reset_cycles();
        let tick = self.cut().edge;
        if let Some(log) = &mut self.debug.exec.obs.sound {
            log.host(tick, None);
        }
        self.cold_boot_invalidated = true;
        Ok(())
    }

    fn set_ym2610_provenance(&mut self, recording: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        if recording {
            let snap = self.system.neogeo_ym2610_snapshot();
            let gate = self.system.neogeo_sound_mailbox().2;
            self.debug
                .start_sound_log(cut, gate, BoardMeta::cartridge(&self.system), &snap)?;
        } else {
            self.debug.stop_sound_log(cut);
        }
        Ok(())
    }

    fn clear_ym2610_provenance(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.clear_sound_log();
        Ok(())
    }

    fn ym2610_provenance(
        &self,
        query: &Ym2610ProvenanceQuery,
    ) -> Result<Ym2610ProvenancePage, DebugError> {
        self.admit_debug()?;
        Ok(BoardMeta::cartridge(&self.system).provenance(
            self.debug.exec.obs.sound.as_deref(),
            self.cut(),
            query,
        ))
    }

    fn ym2610_adpcm(
        &self,
        query: &Ym2610ProvenanceQuery,
    ) -> Result<Ym2610ProvenancePage<Ym2610AdpcmRow>, DebugError> {
        self.admit_debug()?;
        Ok(BoardMeta::cartridge(&self.system).adpcm(
            self.debug.exec.obs.sound.as_deref(),
            self.cut(),
            query,
        ))
    }

    fn ym2610_read_coverage(&self) -> Result<top_host_api::Ym2610ReadCoverage, DebugError> {
        self.admit_debug()?;
        let log = self.debug.exec.obs.cart_cdl.as_ref();
        Ok(log.ok_or(DebugError::Unavailable)?.coverage())
    }

    fn set_ym2610_vgm_capture(&mut self, recording: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        let snap = self.system.neogeo_ym2610_snapshot();
        self.debug.set_vgm_capture(
            recording,
            BoardMeta::cartridge(&self.system),
            self.cut().edge,
            (snap.selected_bank, snap.selected_reg),
        );
        Ok(())
    }

    fn clear_ym2610_vgm_capture(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.clear_vgm_capture();
        Ok(())
    }

    fn ym2610_vgm_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<Ym2610VgmPage<'_>, DebugError> {
        self.admit_debug()?;
        Ok(BoardMeta::cartridge(&self.system).vgm_page(
            self.debug.vgm.as_ref(),
            self.cut(),
            offset,
            limit,
        ))
    }

    fn ym2610_vgm_capture_take(&self) -> Result<Ym2610VgmCapture, DebugError> {
        self.admit_debug()?;
        let log = self.debug.vgm.as_ref().ok_or(DebugError::Unavailable)?;
        Ok(cartridge_ym2610_vgm_capture_from_log(&self.system, log))
    }
}

impl Probe for NeoGeoSession {
    fn physical_evidence(&self) -> Option<&dyn top_host_api::evidence::PhysicalEvidence> {
        Some(self)
    }

    fn lspc_ext(&self) -> Option<&dyn LspcProbeExt> {
        self.admit_debug().ok()?;
        Some(self)
    }

    fn lspc_ext_mut(&mut self) -> Option<&mut dyn LspcProbeExt> {
        self.admit_debug().ok()?;
        Some(self)
    }

    fn ym2610_ext(&self) -> Option<&dyn Ym2610ProbeExt> {
        self.admit_debug().ok()?;
        Some(self)
    }
    fn ym2610_ext_mut(&mut self) -> Option<&mut dyn Ym2610ProbeExt> {
        self.admit_debug().ok()?;
        Some(self)
    }

    fn neogeo_ext(&self) -> Option<&dyn NeoGeoProbeExt> {
        self.admit_debug().ok()?;
        Some(self)
    }
    fn neogeo_ext_mut(&mut self) -> Option<&mut dyn NeoGeoProbeExt> {
        self.admit_debug().ok()?;
        Some(self)
    }
    fn cpus(&self) -> &[DebugCpu] {
        &CPUS
    }
    fn sources(&self) -> &[(SourceId, &'static str)] {
        neo::sources()
    }
    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        <System<NeoGeo> as NeoBoard>::SPACES
    }
    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        self.admit_debug().ok()?;
        neo::memory_len(&self.system, space)
    }
    fn editable_spaces(&self) -> Vec<AddressSpace> {
        <System<NeoGeo> as NeoBoard>::FREEZABLE
            .iter()
            .copied()
            .filter(|&space| self.memory_len(space).is_some())
            .collect()
    }
    /// A held freeze counts because it changes the machine. A memory search does
    /// not, because it only reads.
    fn armed(&self) -> bool {
        self.debug.armed() || self.debug.has_freezes() || self.system.neogeo_debug_hold_68000()
    }
    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debug.rules()
    }
    fn supports_conditional_access(&self, master: SourceId) -> bool {
        matches!(master, NEO_M68K | NEO_Z80)
    }
    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        self.debug.install(rule, None, false)
    }
    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        self.debug.install(rule, Some(id), false)
    }
    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.clear(id)
    }
    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        self.debug.step(&self.system, cut, unit)
    }
    fn pause(&mut self) -> Result<Time, DebugError> {
        self.admit_debug()?;
        Ok(self.cut())
    }
    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.admit_debug()?;
        neo::peek(&self.system, space, address, out)
    }
    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit_debug()?;
        neo::registers(&self.system, master)
    }
    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        self.admit_debug()?;
        neo::current_location(&self.system, &self.debug.symbols, master)
    }
    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.admit_debug()?;
        neo::listing_rows(&self.system, &self.debug.symbols, master, pc, rows)
    }
    fn symbol_at(&self, master: SourceId, pc: u32, _bank: Option<u16>) -> Option<(String, u32)> {
        self.admit_debug().ok()?;
        neo::symbol_at(&self.debug.symbols, master, pc)
    }
    fn space_symbol(&self, space: AddressSpace, offset: u64) -> Option<(String, u32)> {
        self.admit_debug().ok()?;
        neo::space_symbol::<System<NeoGeo>>(&self.debug.symbols, space, offset)
    }
    fn source_view(
        &self,
        master: SourceId,
        pc: Option<u32>,
        interleaved: bool,
    ) -> Option<SourceView> {
        self.admit_debug().ok()?;
        neo::source_view(&self.system, &self.debug.symbols, master, pc, interleaved)
    }
    fn break_at_label(&mut self, name: &str) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        self.debug.break_at_label(name)
    }
    fn call_history(&self, master: SourceId) -> Option<CallHistory> {
        self.admit_debug().ok()?;
        self.debug.call_history(master, self.cut())
    }
    fn ram_write_watch(&self, master: SourceId) -> Option<(core::ops::RangeInclusive<u64>, u8)> {
        match master {
            NEO_M68K => Some((0x10_0000..=0x1f_ffff, 3)),
            NEO_Z80 => Some((0xf800..=0xffff, 1)),
            _ => None,
        }
    }

    fn neo_bus_tracking(&self) -> Option<bool> {
        self.admit_debug().ok()?;
        Some(self.debug.bus_tracking())
    }
    fn set_neo_bus(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        self.debug.set_bus_tracking(&self.system, enabled, cut);
        Ok(())
    }
    fn neo_bus_view(&self) -> Result<NeoBusView, DebugError> {
        self.admit_debug()?;
        self.debug.bus_view(self.cut())
    }
    fn clear_neo_bus(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.clear_bus()
    }

    fn neo_faults_tracking(&self) -> Option<bool> {
        self.admit_debug().ok()?;
        Some(self.debug.analysis.faults_enabled())
    }
    fn set_neo_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.analysis.set_faults(&self.system, enabled);
        self.debug.analysis_changed(&self.system);
        Ok(())
    }
    fn neo_faults_view(&self) -> Result<NeoFaultsView, DebugError> {
        self.admit_debug()?;
        self.debug.analysis.faults_view()
    }
    fn clear_neo_faults(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.analysis.clear_faults()
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        TraceCpuMask::BOTH
    }
    fn trace_config(&self) -> Option<TraceConfig> {
        self.admit_debug().ok()?;
        self.debug.analysis.trace_config()
    }
    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.analysis.set_trace(config)?;
        self.debug.analysis_changed(&self.system);
        Ok(())
    }
    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        self.admit_debug()?;
        Ok(self.debug.analysis.trace_view())
    }
    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.analysis.clear_trace()
    }

    fn cdl_config(&self) -> Option<CdlConfig> {
        self.admit_debug().ok()?;
        self.debug.analysis.cdl_config()
    }
    fn set_cdl_logging(&mut self, config: Option<CdlConfig>) -> Result<(), DebugError> {
        self.start_cdl(config, false)
    }
    fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.admit_debug()?;
        self.debug.analysis.cdl()?.read(space, offset, len)
    }
    fn cdl_summary(&self) -> Result<CdlSummary, DebugError> {
        self.admit_debug()?;
        Ok(self.debug.analysis.cdl_summary())
    }
    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.analysis.clear_cdl()?;
        if let Some(log) = &mut self.debug.exec.obs.cart_cdl {
            log.clear();
            self.debug.cart_access = Some(Arc::new(()));
        }
        Ok(())
    }
    fn cdl_export_source(&self) -> Result<String, DebugError> {
        self.admit_debug()?;
        Ok(self.debug.analysis.cdl()?.export(&self.system))
    }

    fn md_profiler_enabled(&self) -> Option<bool> {
        self.admit_debug().ok()?;
        Some(self.debug.analysis.profiler_enabled())
    }
    fn set_md_profiler(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.analysis.set_profiler::<System<NeoGeo>>(enabled);
        self.debug.analysis_changed(&self.system);
        Ok(())
    }
    fn md_profiler_view(&self) -> Result<MdProfilerView, DebugError> {
        self.admit_debug()?;
        self.debug.analysis.profiler_view()
    }
    fn clear_md_profiler(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.analysis.clear_profiler::<System<NeoGeo>>()?;
        self.debug.analysis_changed(&self.system);
        Ok(())
    }

    fn neo_events_tracking(&self) -> Option<bool> {
        self.admit_debug().ok()?;
        self.system.events_profile()?;
        Some(self.debug.events_tracking())
    }
    fn set_neo_events(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        self.debug.set_events_tracking(&self.system, enabled, cut)
    }
    fn neo_events_view(&self) -> Result<NeoEventsView, DebugError> {
        self.admit_debug()?;
        self.debug.events_view()
    }
    fn clear_neo_events(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.clear_events()
    }

    // ---- DBG3 (#1193, LSPC viewer) ----

    fn lspc_supported(&self) -> bool {
        self.admit_debug().is_ok()
    }

    fn lspc(&self) -> Option<LspcView> {
        self.admit_debug().ok()?;
        Some(crate::debug::lspc::cartridge_lspc_view(&self.system))
    }

    fn lspc_sprite_tile(&self, tile: u32) -> Option<[[u8; 16]; 16]> {
        self.admit_debug().ok()?;
        let len = self
            .system
            .neogeo_debug_memory(NeoGeoDebugMemory::Sprites)
            .len();
        if usize::try_from(tile).ok()? >= len / 128 {
            return None;
        }
        Some(self.system.neogeo_debug_sprite_tile(tile))
    }

    fn lspc_fix_tile(&self, tile: u16, bank: u8) -> Option<[[u8; 8]; 8]> {
        self.admit_debug().ok()?;
        Some(self.system.neogeo_debug_fix_tile(tile, bank))
    }

    // ---- DBG6 (#1217, Neo Geo cartridge system panel) ----

    fn neogeo_system_supported(&self) -> bool {
        self.admit_debug().is_ok()
    }

    fn neogeo_set_live_dips(&mut self, dips: u8) -> Result<(), DebugError> {
        self.admit_debug()?;
        if self.board() != Board::Mvs {
            return Err(DebugError::Unsupported);
        }
        let boot_dips = self.system.neogeo_debug_system().boot_dips;
        if (dips ^ boot_dips) & !DIP_LIVE_MASK != 0 {
            return Err(DebugError::InvalidTarget);
        }
        self.submit_input(self.cut(), Input::Dips(dips))
            .map_err(|_| DebugError::Unavailable)
    }

    fn neogeo_write_debug_dips(&mut self, values: [u8; 2]) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.system
            .neogeo_debug_write_debug_dips(values)
            .map_err(debug_dips_write_error)?;
        self.debug.reset_cycles();
        self.cold_boot_invalidated = true;
        Ok(())
    }

    // ---- Last writer, mutations, freezes, memory search ----

    fn last_writer_tracking(&self) -> Option<bool> {
        self.admit_debug().ok()?;
        Some(self.debug.writer_tracking())
    }
    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.set_writer_tracking(enabled);
        Ok(())
    }
    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        self.admit_debug().ok()?;
        self.debug.last_writer_storage(&self.system, space, address)
    }
    fn last_writer(&self, storage: AddressSpace, offset: u64) -> Result<LastWriter, DebugError> {
        self.admit_debug()?;
        self.debug
            .last_writer(&self.system, storage, offset, self.cut())
    }

    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        self.debug
            .lane_write(&mut self.system, cut, space, address, lanes, value, at)?;
        self.cold_boot_invalidated = true;
        Ok(())
    }
    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        self.debug
            .bytes_write(&mut self.system, cut, space, address, bytes, at)?;
        self.cold_boot_invalidated = true;
        Ok(())
    }
    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        self.debug.edit_memory(
            &mut self.system,
            cut,
            space,
            address,
            bytes,
            MutationOrigin::UserEdit,
        )?;
        self.cold_boot_invalidated = true;
        Ok(())
    }
    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        self.debug.undo_redo(&mut self.system, cut, true)
    }
    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        self.debug.undo_redo(&mut self.system, cut, false)
    }
    fn mutation_transcript(&self) -> Option<TranscriptView> {
        self.admit_debug().ok()?;
        Some(self.debug.transcript(&self.system, self.cut()))
    }
    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        self.debug.poke(&mut self.system, cut, pokes)?;
        self.cold_boot_invalidated = true;
        Ok(())
    }

    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.admit_debug()?;
        self.debug.add_freeze(&self.system, space, address, len)
    }
    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.remove_freeze(id)
    }
    fn freezes(&self) -> Vec<FreezeEntry> {
        self.debug.freezes()
    }
    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.clear_freezes();
        Ok(())
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        self.debug.search_start(&self.system, cut, request)
    }
    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        self.debug.search_refine(&self.system, cut, refinement)
    }
    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.admit_debug()?;
        self.debug.search_page(offset, limit)
    }
    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.search_clear();
        Ok(())
    }
    fn freeze_memory_search_result(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        self.debug
            .search_freeze(&self.system, cut, revision, address)
    }
}
