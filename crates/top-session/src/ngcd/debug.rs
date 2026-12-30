// SPDX-License-Identifier: MPL-2.0
//! The Neo Geo CD as the first board of the family debugger
//! (`crates/top-session/src/debug/neo.rs`).
//!
//! Address spaces, after the two CPU maps:
//!
//! ```text
//! Space  Name          Size     68000 decode
//! 2      Program RAM   2 MiB    0x000000-0x1fffff (vectors overlay 0x00-0x7f)
//! 3      System ROM    512 KiB  0xc00000-0xcfffff
//! 4      Palette RAM   2 banks  0x400000-0x7fffff, selected bank
//! 5      Sprite RAM    4 MiB    upload window 0xe00000, sprite bank
//! 6      PCM RAM       1 MiB    upload window, odd bytes
//! 7      Fix RAM       128 KiB  upload window, odd bytes
//! 8      Z80 RAM       64 KiB   upload window, odd bytes; the whole Z80 map
//! 9      Memory card   card     0x800000-0xbfffff, odd bytes
//! 10     Backup RAM    64 KiB   0xd00000-0xdfffff
//! 12     LSPC VRAM     68 KiB   indirect data port (11 is CD decoder RAM)
//! ```
//!
//! The decode column restates the board module
//! (`crates/top-core/src/ngcd/board.rs`, §1). The storage views are the
//! physical blocks, independent of the current window or bank.
//!
//! # Qualified addresses (T-NEO-DBG1)
//!
//! A 68000 or Z80 address is logical. The physical qualification is the pair
//! (space, offset) of the block it lands in: a 68000 write to `0x100200`
//! lands in space 2 at offset `0x100200`, a Z80 write to `0x8000` in space 8
//! at offset `0x8000`. `Probe::last_writer_storage` performs that resolution,
//! and the transcript and the freeze table store the physical pair. Slot,
//! cartridge-bank and NEO-ZMC window qualification belong to the cartridge
//! board, which implements the same trait when it exists.
//!
//! Editable blocks are program RAM, sprite RAM, PCM RAM, fix RAM and Z80 RAM.
//! System ROM is never a byte poke. Palette RAM is a video device view, and
//! the memory card and backup RAM belong to the save path: all four answer
//! `Refused`. A 68000-map byte outside program RAM (a port, the vector overlay,
//! an upload window) answers `Refused` as well.

use alloc::{string::String, vec::Vec};
use top_core::ngcd::prelude::*;
use top_core::{
    DebugRegisterId, DebugRegisterPoke, DebugRegisterPokeError, DebugWriteMemoryError,
    DiagnosticMachine as _, M68kRegisters, System, Z80Registers,
    ngcd::{Ngcd, NgcdCpu, NgcdDebugMemory, NgcdMemoryWrite, NgcdWriteSpace},
};
use top_host_api::{
    AddressSpace, CallHistory, CdlConfig, CdlFlags, CdlSummary, DebugCpu, DebugError, FreezeEntry,
    LastWriter, ListingLine, Location, LspcHitTest, LspcProbeExt, LspcView, MdProfilerView,
    MemorySearchPage, MemorySearchRefinement, MemorySearchRequest, MemorySearchRevision,
    MemorySearchSummary, MutationChange, MutationOrigin, NeoBeamGrid, NeoBusProfile, NeoBusView,
    NeoEventsProfile, NeoEventsView, NeoFaultsView, Probe, Register, RegisterPoke, Rule, RuleId,
    SourceId, SourceView, StepUnit, Time, TraceConfig, TraceCpuMask, TraceLogView, TranscriptView,
    Ym2610AdpcmRow, Ym2610Debug, Ym2610MixControl, Ym2610ProbeExt, Ym2610ProvenancePage,
    Ym2610ProvenanceQuery, Ym2610VgmCapture, Ym2610VgmPage,
};
use top_host_api::{
    NgcdDecoderView, NgcdOverlays, NgcdProbeExt, NgcdState,
    evidence::{EvidenceCut, EvidenceView, PhysicalEvidence},
};

use super::NgcdSession;
use crate::debug::{
    neo::{
        self, NEO_M68K, NEO_M68K_SPACE, NEO_Z80, NEO_Z80_SPACE, NeoBoard, NeoCpu, NeoDebugger,
        NeoMapAccess, NeoMapRegion,
    },
    neo_analysis::NeoFaultProfile,
};

/// The LSPC's raster grid, from the chip's own constants.
const fn ngcd_beam_grid() -> NeoBeamGrid {
    let (dot_ticks, dots, lines, cut_line) = Ngcd::beam_grid();
    NeoBeamGrid::new(dot_ticks, dots, lines, cut_line)
}

pub(super) const STORAGE: [(AddressSpace, &str, NgcdDebugMemory); 9] = [
    (AddressSpace(2), "Program RAM", NgcdDebugMemory::Program),
    (AddressSpace(3), "System ROM", NgcdDebugMemory::SystemRom),
    (neo::video::PALETTE, "Palette RAM", NgcdDebugMemory::Palette),
    (AddressSpace(5), "Sprite RAM", NgcdDebugMemory::Sprite),
    (AddressSpace(6), "PCM RAM", NgcdDebugMemory::Pcm),
    (AddressSpace(7), "Fix RAM", NgcdDebugMemory::Fix),
    (AddressSpace(8), "Z80 RAM", NgcdDebugMemory::SoundRam),
    (AddressSpace(9), "Memory card", NgcdDebugMemory::Card),
    (AddressSpace(10), "Backup RAM", NgcdDebugMemory::Backup),
];

const VRAM: AddressSpace = AddressSpace(12);
const SPACES: [(AddressSpace, &str); 12] = [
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
    (VRAM, "LSPC VRAM"),
];

const CPUS: [DebugCpu; 2] = neo::cpus::<System<Ngcd>>();

/// The 68000 windows a peek answers storage for. The vector overlay makes
/// program RAM's first 128 bytes read system ROM or RAM, the palette window is
/// the selected 8 KiB bank mirrored, the card window shows the card's odd
/// bytes, system ROM mirrors 512 KiB, backup RAM mirrors 64 KiB, and the upload
/// window decodes only while a target is selected.
const MAIN_MAP: [NeoMapRegion; 6] = [
    NeoMapRegion {
        start: 0x00_0000,
        len: 0x20_0000,
        access: NeoMapAccess::ReadWrite,
        banked: true,
        name: "Program RAM",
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
        name: "System ROM",
    },
    NeoMapRegion {
        start: 0xd0_0000,
        len: 0x10_0000,
        access: NeoMapAccess::ReadOnly,
        banked: true,
        name: "Backup RAM",
    },
    NeoMapRegion {
        start: 0xe0_0000,
        len: 0x10_0000,
        access: NeoMapAccess::ReadOnly,
        banked: true,
        name: "Upload window",
    },
];

impl NgcdSession {
    /// The 68000 windows the debugger reaches, for hosts that describe the map.
    #[must_use]
    pub fn neo_main_map(&self) -> &'static [NeoMapRegion] {
        <System<Ngcd> as NeoBoard>::MAIN_MAP
    }
}

fn write_space(space: AddressSpace) -> Option<NgcdWriteSpace> {
    match space {
        NEO_M68K_SPACE => Some(NgcdWriteSpace::Main),
        NEO_Z80_SPACE => Some(NgcdWriteSpace::Sound),
        _ => STORAGE
            .iter()
            .find(|&&(id, ..)| id == space)
            .map(|&(.., memory)| NgcdWriteSpace::Storage(memory)),
    }
}

fn host_space(space: NgcdWriteSpace) -> AddressSpace {
    match space {
        NgcdWriteSpace::Main => NEO_M68K_SPACE,
        NgcdWriteSpace::Sound => NEO_Z80_SPACE,
        NgcdWriteSpace::Storage(memory) => STORAGE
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

impl NeoBoard for System<Ngcd> {
    const VRAM: AddressSpace = VRAM;
    const SPACES: &'static [(AddressSpace, &'static str)] = &SPACES;
    /// Program RAM and Z80 RAM both start at address zero.
    const RAM_START: [u32; 2] = [0, 0];
    /// Program, sprite, PCM, fix and Z80 RAM.
    const FREEZABLE: &'static [AddressSpace] = &[
        STORAGE[0].0,
        STORAGE[3].0,
        STORAGE[4].0,
        STORAGE[5].0,
        STORAGE[6].0,
    ];
    /// A DMA that parks the 68000 and a sound-bus request that holds the Z80.
    fn bus_profile(&self) -> NeoBusProfile {
        NeoBusProfile {
            board: "Neo Geo CD",
            watchdog_period_ticks: Ngcd::watchdog_ticks(),
            dma_hold: true,
            sound_bus_request: true,
        }
    }

    /// Program RAM, system ROM and Z80 RAM: the NGCD has no cartridge ROM, and its
    /// program and sound code live in the first and the last.
    const CDL_SPACES: &'static [AddressSpace] = &[STORAGE[0].0, STORAGE[1].0, STORAGE[6].0];
    /// The LSPC's word ports at `$3C0000`, and the 68000's clock on the NGCD grid.
    fn fault_profile(&self) -> NeoFaultProfile {
        NeoFaultProfile {
            cpu_cycle_ticks: Ngcd::main_cycle_ticks(),
            lspc_ports: Some(0x3c_0000),
            picture: Some((ngcd_beam_grid(), 24..248)),
        }
    }

    /// The LSPC's own raster grid, and the CD's sectors and DMA.
    fn events_profile(&self) -> Option<NeoEventsProfile> {
        Some(NeoEventsProfile {
            board: "Neo Geo CD",
            grid: ngcd_beam_grid(),
            cd: true,
        })
    }

    /// The windows that decode storage (`board.rs` §1). Ports, the unused
    /// `$200000` window and the register slots at `$F00000` stay out.
    const MAIN_MAP: &'static [NeoMapRegion] = &MAIN_MAP;

    fn bus_time(&self) -> fn(u64) -> Time {
        Time::ngcd
    }

    fn cdl_target(&self, cpu: NeoCpu, address: u32) -> Option<(AddressSpace, u64)> {
        match cpu {
            NeoCpu::M68k => {
                let address = address & 0xff_ffff;
                if let Some(offset) = self.ngcd_debug_program_offset(address) {
                    Some((STORAGE[0].0, offset as u64))
                } else if (0xc0_0000..=0xcf_ffff).contains(&address) {
                    Some((STORAGE[1].0, u64::from(address & 0x7_ffff)))
                } else if address <= 0x7f {
                    // Program RAM did not answer, so the vector overlay reads the ROM.
                    Some((STORAGE[1].0, u64::from(address)))
                } else {
                    None
                }
            }
            NeoCpu::Z80 => Some((STORAGE[6].0, u64::from(address & 0xffff))),
        }
    }

    fn sprite_lines(&self) -> Option<Vec<u16>> {
        Some(self.ngcd_debug_sprite_lines().to_vec())
    }

    fn storage(&self, space: AddressSpace) -> Option<&[u8]> {
        if space == VRAM {
            return Some(self.ngcd_debug_vram());
        }
        let &(.., memory) = STORAGE.iter().find(|&&(id, ..)| id == space)?;
        Some(self.ngcd_debug_memory(memory))
    }

    fn main_byte(&self, address: u32) -> Option<u8> {
        self.ngcd_debug_main_byte(address)
    }

    fn sound_byte(&self, address: u16) -> Option<u8> {
        Some(self.ngcd_debug_sound_byte(address))
    }

    fn main_registers(&self) -> M68kRegisters {
        self.ngcd_main_registers()
    }

    fn main_pc(&self) -> u32 {
        self.ngcd_main_debug_pc()
    }

    fn sound_registers(&self) -> Z80Registers {
        self.ngcd_sound_registers()
    }

    fn location_pc(&self, cpu: NeoCpu) -> Option<u32> {
        self.ngcd_debug_location(match cpu {
            NeoCpu::M68k => NgcdCpu::Main,
            NeoCpu::Z80 => NgcdCpu::Sound,
        })
    }

    fn writer_target(&self, cpu: NeoCpu, address: u32) -> Option<(AddressSpace, u64)> {
        match cpu {
            NeoCpu::M68k => self
                .ngcd_debug_program_offset(address)
                .map(|offset| (STORAGE[0].0, offset as u64)),
            NeoCpu::Z80 => Some((STORAGE[6].0, u64::from(address & 0xffff))),
        }
    }

    fn debug_epoch(&self) -> u64 {
        self.ngcd_debug_epoch()
    }

    /// Program RAM is the 68000's `$000000` window, and the Z80 RAM block is its
    /// whole map. System ROM is the 68000's `$C00000` window.
    fn storage_base(space: AddressSpace) -> Option<(NeoCpu, u32)> {
        match space {
            id if id == STORAGE[0].0 => Some((NeoCpu::M68k, 0)),
            id if id == STORAGE[1].0 => Some((NeoCpu::M68k, 0xc0_0000)),
            id if id == STORAGE[6].0 => Some((NeoCpu::Z80, 0)),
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
                Ok(NgcdMemoryWrite {
                    space: write_space(*space).ok_or(DebugError::Unsupported)?,
                    address: *address,
                    bytes: bytes.clone(),
                })
            })
            .collect::<Result<Vec<_>, DebugError>>()?;
        Ok(self
            .ngcd_debug_write_memory(&writes)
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
            .ngcd_debug_poke_registers(&pokes)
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

impl NgcdSession {
    fn admit_debug(&self) -> Result<(), DebugError> {
        NeoDebugger::admit(self.integrity_claim.is_some())
    }
}

impl NgcdSession {
    fn start_cdl(&mut self, config: Option<CdlConfig>, edges: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.analysis.set_cdl(&self.system, config)?;
        self.debug
            .exec
            .obs
            .ngcd
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .configure_edges(config.filter(|_| edges));
        self.update_capture(config.is_some())?;
        self.debug.analysis_changed(&self.system);
        Ok(())
    }
}

impl top_host_api::NeoGeoProbeExt for NgcdSession {
    fn neogeo_start_edges(&mut self, config: CdlConfig) -> Result<(), DebugError> {
        self.start_cdl(Some(config), true)
    }

    fn neogeo_edges(&self) -> Result<Option<top_host_api::NeoGeoEdges>, DebugError> {
        self.admit_debug()?;
        Ok(self
            .debug
            .exec
            .obs
            .ngcd
            .as_ref()
            .and_then(super::capture::Capture::edges))
    }

    fn lspc_writes(
        &self,
        query: &top_host_api::NeoGeoVideoQuery,
    ) -> Result<top_host_api::NeoGeoVideoPage, DebugError> {
        self.admit_debug()?;
        self.debug.lspc_writes(query, self.cut())
    }

    fn neogeo_cdl_pc(
        &self,
        index: usize,
    ) -> Result<Option<top_host_api::NeoGeoProducerPc>, DebugError> {
        self.admit_debug()?;
        Ok(self
            .debug
            .exec
            .obs
            .ngcd
            .as_ref()
            .and_then(|capture| capture.cdl_pc(index)))
    }

    fn neogeo_writer_pc(
        &self,
        write: top_host_api::AppliedWrite,
    ) -> Result<Option<top_host_api::NeoGeoProducerPc>, DebugError> {
        self.admit_debug()?;
        Ok(self.debug.writer_pc(write))
    }

    fn call_history_anchored(&self) -> Result<bool, DebugError> {
        NgcdProbeExt::call_history_anchored(self)
    }

    fn neogeo_lspc_counters(&self) -> Option<top_host_api::NeoGeoLspcCounters> {
        self.admit_debug().ok()?;
        Some(crate::debug::lspc::counters(
            self.system.ngcd_lspc_controls(),
        ))
    }
}

impl NgcdProbeExt for NgcdSession {
    fn ngcd_overlays(&self) -> Result<NgcdOverlays, DebugError> {
        self.admit_debug()?;
        self.debug
            .exec
            .obs
            .ngcd
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .overlays()
    }

    fn call_history_anchored(&self) -> Result<bool, DebugError> {
        self.admit_debug()?;
        Ok(self.debug.history_anchored(self.cut()))
    }

    fn ngcd_state(&self) -> Result<NgcdState, DebugError> {
        self.admit_debug()?;
        let board = self.system.ngcd_debug_controller();
        let decoder = board.decoder;
        Ok(NgcdState {
            cut: self.cut(),
            upload_area: board.upload_area,
            sprite_bank: board.sprite_bank,
            pcm_bank: board.pcm_bank,
            requests: board.requests,
            rom_vectors: board.rom_vectors,
            cd_mask: board.cd_mask,
            irq_status: board.irq_status,
            irq_pending: board.irq_pending,
            drive: self.diagnostic_drive().ok_or(DebugError::Unavailable)?,
            inserted: self.system.ngcd_tray().1,
            decoder: NgcdDecoderView {
                ar: decoder.ar,
                ifctrl: decoder.ifctrl,
                ifstat: decoder.ifstat,
                ctrl0: decoder.ctrl0,
                ctrl1: decoder.ctrl1,
                head: decoder.head,
                pt: decoder.pt,
                wa: decoder.wa,
                deci: decoder.deci,
                dac: decoder.dac,
                dbc: decoder.dbc,
                armed: decoder.armed,
                end: decoder.end,
            },
            dma_status: board.dma_status,
            release_edge: board.release_edge,
        })
    }
}

impl LspcProbeExt for NgcdSession {
    fn lspc_hit_test(&self, x: usize, y: usize) -> Option<LspcHitTest> {
        self.admit_debug().ok()?;
        crate::debug::lspc::ngcd_hit(&self.system, x, y)
    }

    fn lspc_history(&self, x: usize, y: usize) -> Option<top_host_api::LspcHistory> {
        self.admit_debug().ok()?;
        let surface = self.system.ngcd_video();
        if x >= top_core::ngcd::VIDEO_WIDTH || y >= surface.height() {
            return None;
        }
        Some(self.debug.lspc_history(x, y, self.cut()))
    }
}

impl Ym2610ProbeExt for NgcdSession {
    fn ym2610_view(&self) -> Result<Ym2610Debug, DebugError> {
        self.admit_debug()?;
        Ok(crate::debug::ym2610::ngcd_ym2610_view(
            &self.system,
            self.debug.ym2610_mix,
            self.debug.sound_commands.iter().copied().collect(),
            self.debug.vgm.as_ref(),
        ))
    }

    fn set_ym2610_mix(&mut self, mix: Ym2610MixControl) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.ym2610_mix = mix;
        let (mask, solo_active) = crate::debug::ym2610::mix_to_stem_mask(mix);
        self.system.ngcd_set_ym2610_preview_mix(mask, solo_active);
        Ok(())
    }

    fn ym2610_send_sound_command(&mut self, command: u8) -> Result<(), DebugError> {
        self.admit_debug()?;
        let reply_before = self.system.ngcd_sound_mailbox().1;
        self.system
            .ngcd_debug_send_sound_command(command)
            .map_err(write_error)?;
        self.cold_boot_invalidated = true;
        self.debug
            .record_sound_command(self.cut(), command, reply_before);
        Ok(())
    }

    fn ym2610_set_hold_68000(&mut self, held: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.system
            .ngcd_debug_set_hold_68000(held)
            .map_err(write_error)?;
        if held {
            self.cold_boot_invalidated = true;
        }
        Ok(())
    }

    fn ym2610_reset_sound(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.system.ngcd_debug_reset_sound().map_err(write_error)?;
        self.debug.reset_ngcd_capture(self.cut());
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
            let snap = self.system.ngcd_ym2610_snapshot();
            let gate = self.system.ngcd_sound_mailbox().2;
            self.debug
                .start_sound_log(cut, gate, crate::debug::ym2610::BoardMeta::NGCD, &snap)?;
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
        Ok(crate::debug::ym2610::BoardMeta::NGCD.provenance(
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
        Ok(crate::debug::ym2610::BoardMeta::NGCD.adpcm(
            self.debug.exec.obs.sound.as_deref(),
            self.cut(),
            query,
        ))
    }

    fn ym2610_read_coverage(&self) -> Result<top_host_api::Ym2610ReadCoverage, DebugError> {
        self.admit_debug()?;
        let capture = self.debug.exec.obs.ngcd.as_ref();
        capture
            .and_then(super::capture::Capture::read_coverage)
            .ok_or(DebugError::Unavailable)
    }

    fn set_ym2610_vgm_capture(&mut self, recording: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        let snap = self.system.ngcd_ym2610_snapshot();
        self.debug.set_vgm_capture(
            recording,
            crate::debug::ym2610::BoardMeta::NGCD,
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
        Ok(crate::debug::ym2610::BoardMeta::NGCD.vgm_page(
            self.debug.vgm.as_ref(),
            self.cut(),
            offset,
            limit,
        ))
    }

    fn ym2610_vgm_capture_take(&self) -> Result<Ym2610VgmCapture, DebugError> {
        self.admit_debug()?;
        let log = self.debug.vgm.as_ref().ok_or(DebugError::Unavailable)?;
        Ok(crate::debug::ym2610::ngcd_ym2610_vgm_capture(
            &self.system,
            log,
        ))
    }
}

impl NgcdSession {
    fn update_capture(&mut self, restart_cdl: bool) -> Result<(), DebugError> {
        let cut = self.cut();
        let tools = &self.debug.analysis;
        let enabled = tools.cdl_config().is_some()
            || tools.trace_config().is_some()
            || tools.profiler_enabled();
        self.debug
            .exec
            .obs
            .ngcd
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .analysis(cut, enabled, restart_cdl)
    }
}

impl PhysicalEvidence for NgcdSession {
    fn read(&self) -> Result<EvidenceView<'_>, DebugError> {
        self.admit_debug()?;
        self.debug
            .exec
            .obs
            .ngcd
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .read()
    }

    fn freeze(&self) -> Result<EvidenceCut<'_>, DebugError> {
        self.admit_debug()?;
        let config = self
            .debug
            .analysis
            .cdl_config()
            .ok_or(DebugError::Unsupported)?;
        self.debug
            .exec
            .obs
            .ngcd
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .freeze(
                config,
                self.system.ngcd_debug_memory(NgcdDebugMemory::SystemRom),
                self.debug.symbol_revision,
            )
    }
}

impl Probe for NgcdSession {
    fn physical_evidence(&self) -> Option<&dyn PhysicalEvidence> {
        self.admit_debug().ok()?;
        Some(self)
    }

    fn transfer_provenance(&self) -> Option<&dyn top_host_api::provenance::TransferProvenance> {
        self.admit_debug().ok()?;
        self.debug
            .exec
            .obs
            .ngcd
            .as_ref()
            .map(|capture| capture as _)
    }

    fn transfer_provenance_mut(
        &mut self,
    ) -> Option<&mut dyn top_host_api::provenance::TransferProvenance> {
        self.admit_debug().ok()?;
        let cut = self.cut();
        let capture = self.debug.exec.obs.ngcd.as_mut()?;
        capture.sync(cut);
        Some(capture)
    }

    fn neogeo_ext(&self) -> Option<&dyn top_host_api::NeoGeoProbeExt> {
        self.admit_debug().ok()?;
        Some(self)
    }

    fn neogeo_ext_mut(&mut self) -> Option<&mut dyn top_host_api::NeoGeoProbeExt> {
        self.admit_debug().ok()?;
        Some(self)
    }

    fn ngcd_ext(&self) -> Option<&dyn NgcdProbeExt> {
        self.admit_debug().ok()?;
        Some(self)
    }

    fn ngcd_ext_mut(&mut self) -> Option<&mut dyn NgcdProbeExt> {
        self.admit_debug().ok()?;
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

    fn cpus(&self) -> &[DebugCpu] {
        &CPUS
    }
    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[
            (neo::NEO_VIDEO, "LSPC"),
            (NEO_M68K, "68000"),
            (NEO_Z80, "Z80"),
            (neo::video::CD_DMA, "CD DMA"),
        ]
    }
    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        <System<Ngcd> as NeoBoard>::SPACES
    }
    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        self.admit_debug().ok()?;
        neo::memory_len(&self.system, space)
    }
    fn editable_spaces(&self) -> Vec<AddressSpace> {
        <System<Ngcd> as NeoBoard>::FREEZABLE
            .iter()
            .copied()
            .filter(|&space| self.memory_len(space).is_some())
            .collect()
    }
    /// A held freeze counts because it changes the machine. A memory search does
    /// not, because it only reads.
    fn armed(&self) -> bool {
        self.debug.armed() || self.debug.has_freezes() || self.system.ngcd_debug_hold_68000()
    }
    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debug.rules()
    }
    fn supports_conditional_access(&self, master: SourceId) -> bool {
        matches!(master, NEO_M68K | NEO_Z80)
    }
    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        self.debug.install(rule, None, true)
    }
    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        self.debug.install(rule, Some(id), true)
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
        neo::space_symbol::<System<Ngcd>>(&self.debug.symbols, space, offset)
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
            NEO_M68K => Some((0..=0x1f_ffff, 3)),
            NEO_Z80 => Some((0..=0xffff, 1)),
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
        self.update_capture(false)?;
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
        self.update_capture(true)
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
        self.debug.analysis.set_profiler::<System<Ngcd>>(enabled);
        self.update_capture(false)?;
        self.debug.analysis_changed(&self.system);
        Ok(())
    }
    fn md_profiler_view(&self) -> Result<MdProfilerView, DebugError> {
        self.admit_debug()?;
        self.debug.analysis.profiler_view()
    }
    fn clear_md_profiler(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.debug.analysis.clear_profiler::<System<Ngcd>>()?;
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

    fn lspc_supported(&self) -> bool {
        self.admit_debug().is_ok()
    }

    fn lspc(&self) -> Option<LspcView> {
        self.admit_debug().ok()?;
        Some(crate::debug::lspc::ngcd_lspc_view(&self.system))
    }

    fn lspc_sprite_tile(&self, tile: u32) -> Option<[[u8; 16]; 16]> {
        self.admit_debug().ok()?;
        self.system.ngcd_debug_sprite_tile(tile)
    }

    fn lspc_fix_tile(&self, tile: u16, bank: u8) -> Option<[[u8; 8]; 8]> {
        self.admit_debug().ok()?;
        self.system.ngcd_debug_fix_tile(tile, bank)
    }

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
            .lane_write(&mut self.system, cut, space, address, lanes, value, at)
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
            .bytes_write(&mut self.system, cut, space, address, bytes, at)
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
        )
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
        self.debug.poke(&mut self.system, cut, pokes)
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
