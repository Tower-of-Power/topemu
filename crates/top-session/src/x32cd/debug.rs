// SPDX-License-Identifier: MPL-2.0
use alloc::{string::String, sync::Arc, vec::Vec};
use top_core::{S32xCd, System, Time};
use top_host_api::{
    AddressSpace, DebugCpu, DebugError, LastWriter, ListingLine, Location, MdProbeExt,
    MemorySearchPage, MemorySearchRefinement, MemorySearchRequest, MemorySearchRevision,
    MemorySearchSummary, MutationOrigin, Probe, Register, Rule, RuleId, SourceId, StepUnit,
    TraceConfig, TraceCpuMask, TraceLogView, TranscriptView,
};
use top_probe::listing::{self, Cpu};

use crate::{
    NativeSession, SH_MASTER, SH_SLAVE, SUB_68K, WORD_RAM_SPACE,
    debug::{M68K, Z80, decode_location, m68k_registers, memory_search::Search, z80_registers},
    mars_debug::{self, MarsDebugger, sh_listing, sh_registers},
    mdcd::debug as cd,
};

pub(super) const WORK_RAM_SPACE: AddressSpace = AddressSpace(7);
pub(super) const Z80_RAM_SPACE: AddressSpace = AddressSpace(8);
pub(super) const SDRAM_SPACE: AddressSpace = AddressSpace(9);
pub(super) const PRG_RAM_SPACE: AddressSpace = cd::PRG_RAM_SPACE;
pub(super) const CD_BRAM_SPACE: AddressSpace = AddressSpace(11);
pub(super) const SRAM_SPACE: AddressSpace = AddressSpace(12);

pub(super) const FRAMEBUFFER_0: AddressSpace = AddressSpace(13);
pub(super) const FRAMEBUFFER_1: AddressSpace = AddressSpace(14);
pub(super) const PALETTE_SPACE: AddressSpace = AddressSpace(15);
pub(super) const ROM_SPACE: AddressSpace = AddressSpace(16);

const SPACES: [(AddressSpace, &str); 11] = [
    (WORD_RAM_SPACE, "Word RAM (physical)"),
    (WORK_RAM_SPACE, "68000 work RAM"),
    (Z80_RAM_SPACE, "Z80 RAM"),
    (SDRAM_SPACE, "SH-2 SDRAM"),
    (PRG_RAM_SPACE, "Sub 68000 PRG RAM"),
    (CD_BRAM_SPACE, "Backup RAM"),
    (SRAM_SPACE, "SRAM"),
    (FRAMEBUFFER_0, "32X framebuffer 0"),
    (FRAMEBUFFER_1, "32X framebuffer 1"),
    (PALETTE_SPACE, "32X palette"),
    (ROM_SPACE, "Cartridge ROM"),
];

const CPUS: [DebugCpu; 5] = [
    cd::CPUS[0],
    cd::CPUS[1],
    mars_debug::CPUS[0],
    mars_debug::CPUS[1],
    cd::CPUS[2],
];

fn master(source: SourceId) -> Result<u8, DebugError> {
    match source {
        M68K => Ok(0),
        Z80 => Ok(1),
        SH_MASTER | SH_SLAVE => mars_debug::chip(source),
        SUB_68K => Ok(7),
        _ => Err(DebugError::Unsupported),
    }
}

fn storage(system: &System<S32xCd>, space: AddressSpace) -> Result<&[u8], DebugError> {
    let bytes = match space {
        WORD_RAM_SPACE => system.debug_word_ram(),
        WORK_RAM_SPACE => system.work_ram(),
        Z80_RAM_SPACE => system.sound_ram(),
        SDRAM_SPACE => system.sdram(),
        PRG_RAM_SPACE => system.cd_prg_ram(),
        CD_BRAM_SPACE => system.export_cd_bram(),
        SRAM_SPACE => system.export_save(),
        FRAMEBUFFER_0 | FRAMEBUFFER_1 => system
            .debug_framebuffer(usize::from(space == FRAMEBUFFER_1))
            .ok_or(DebugError::Unavailable)?,
        PALETTE_SPACE => system.debug_palette(),
        ROM_SPACE => system.debug_cart_rom().ok_or(DebugError::Unavailable)?,
        _ => return Err(DebugError::InvalidTarget),
    };
    if bytes.is_empty() {
        return Err(DebugError::Unavailable);
    }
    Ok(bytes)
}

// Cartridge and save storage are optional and independent on a PRO board.
pub(super) fn spaces(system: &System<S32xCd>) -> Vec<(AddressSpace, &'static str)> {
    SPACES
        .into_iter()
        .filter(|&(space, _)| storage(system, space).is_ok())
        .collect()
}

impl NativeSession<S32xCd> {
    /// Attach only to an Exact machine. Attachment has no effect on a live cut.
    ///
    /// # Errors
    /// Refuses Play and integrity mode.
    pub fn attach_x32cd_debugger(&mut self) -> Result<&mut dyn Probe, DebugError> {
        self.admit_x32cd_debugger()?;
        Ok(self)
    }

    // Legacy Play can inspect a live cut, but cannot run an observed interval.
    pub(super) fn admit_x32cd_inspection(&self) -> Result<(), DebugError> {
        if !self.caps.probe || self.integrity_mode() {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    pub(crate) fn admit_x32cd_debugger(&self) -> Result<(), DebugError> {
        self.admit_x32cd_inspection()?;
        if self.staging.debugger.is_none() {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    fn store(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        origin: MutationOrigin,
    ) -> Result<(), DebugError> {
        self.admit_x32cd_debugger()?;
        if space != PRG_RAM_SPACE {
            return Err(DebugError::Unsupported);
        }
        let (start, change) = cd::prg_edit(self.system.cd_prg_ram(), address, bytes)?;
        if self
            .system
            .debug_write_prg_ram(start, bytes)
            .map_err(cd::write_error)?
        {
            let cut = self.cut();
            let debug = self.staging.debugger.as_mut().unwrap();
            debug.reset_timeline();
            debug.chains.disturbed();
            cd::record_prg(
                &mut self.staging.mutations,
                cut,
                self.system.debug_epoch(),
                origin,
                change,
            );
            self.integrity_gate.record_outside_write();
            self.port_movie = None;
            self.clear_rewind();
        }
        Ok(())
    }

    fn check_write_time(&self, at: Time) -> Result<(), DebugError> {
        match self.system.compare_cd_cuts(at, self.cut()) {
            Some(core::cmp::Ordering::Equal) => Ok(()),
            Some(core::cmp::Ordering::Less) => Err(DebugError::Refused),
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn location_at(&self, source: SourceId, pc: u32) -> Result<Location, DebugError> {
        let master = master(source)?;
        let peek = |address| self.system.debug_cpu_byte(master, address);
        if matches!(source, SH_MASTER | SH_SLAVE) {
            let bytes = (0..2)
                .map_while(|i| peek(pc.checked_add(i)?))
                .collect::<Vec<_>>();
            return Ok(Location {
                pc,
                complete: bytes.len() == 2,
                bytes,
                label: None,
            });
        }
        let cpu = if source == Z80 { Cpu::Z80 } else { Cpu::M68k };
        Ok(decode_location(cpu, pc, peek))
    }

    pub(super) fn fill_stop_locations(&self, reason: &mut top_host_api::StopReason) {
        use top_host_api::StopDetail;
        for stop in &mut reason.stops {
            stop.location = match stop.detail {
                StopDetail::Instruction { pc } | StopDetail::HandlerEntry { pc, .. } => {
                    self.location_at(stop.source, pc).ok()
                }
                StopDetail::Step(StepUnit::Instruction { master }) => self.location(master).ok(),
                _ => None,
            };
        }
    }
}

impl MdProbeExt for NativeSession<S32xCd> {
    fn md_set_transfer_chains(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_x32cd_debugger()?;
        let cut = self.cut();
        let chains = &mut self.staging.debugger.as_mut().unwrap().chains;
        if enabled {
            chains.start(cut, true);
        } else {
            chains.stop();
        }
        Ok(())
    }

    fn md_transfer_chains(
        &self,
        query: &top_host_api::MdChainQuery,
    ) -> Result<top_host_api::MdTransferChains, DebugError> {
        self.admit_x32cd_debugger()?;
        let debug = self.staging.debugger.as_ref().unwrap();
        debug.chains.view(self.cut(), query)
    }

    fn md_set_cdc_provenance(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_x32cd_debugger()?;
        if enabled {
            let cut = self.cut();
            self.staging.debugger.as_mut().unwrap().cdc.start(cut);
            return Ok(());
        }
        let overlays = self.joint_pins().ok().map(|pins| &pins.overlays);
        let joins = self.staging.debugger.as_ref().unwrap().cdc.joins(overlays);
        self.staging.debugger.as_mut().unwrap().cdc.stop(joins);
        Ok(())
    }

    fn md_cdc_provenance(&self) -> Result<top_host_api::MdCdcProvenance, DebugError> {
        self.admit_x32cd_debugger()?;
        let debug = self.staging.debugger.as_ref().unwrap();
        let overlays = self.joint_pins().ok().map(|pins| &pins.overlays);
        debug.cdc.view(self.cut(), overlays)
    }

    fn md_disc_files(&self, disc: u32) -> Result<Arc<top_host_api::MdDiscFiles>, DebugError> {
        self.admit_x32cd_debugger()?;
        let discs = || self.system.cd_mounts().discs;
        self.staging.disc_files.of(disc, discs)
    }

    fn md_label_key(
        &self,
        id: top_host_api::evidence::StoreId,
    ) -> Option<top_host_api::evidence::StoreId> {
        top_probe::mlb::md::x32cd_key(id)
    }

    fn md_store_len(&self, id: top_host_api::evidence::StoreId) -> Option<u64> {
        self.admit_x32cd_inspection().ok()?;
        let key = self.md_label_key(id)?;
        mars_debug::adapter_port_len(key)
            .or_else(|| crate::debug::vdp_store_len(id))
            .or_else(|| {
                self.system
                    .debug_x32cd_store(id)
                    .map(|bytes| bytes.len() as u64)
            })
    }

    fn md_save_window(&self) -> Option<top_host_api::MdSaveWindow> {
        self.admit_x32cd_inspection().ok()?;
        self.system
            .debug_parallel_save()
            .map(crate::debug::save_window)
    }

    fn md_overlays(&self) -> Result<top_host_api::MdOverlays, DebugError> {
        Ok(self.joint_pins()?.overlays.clone())
    }

    fn md_start_edges(&mut self, config: top_host_api::CdlConfig) -> Result<(), DebugError> {
        self.configure_joint_cdl(Some(config), true)
    }

    fn md_edge_cut(&self) -> Result<top_host_api::MdEdgeCut<'_>, DebugError> {
        self.joint_edge_cut()
    }

    fn md_symbol_scope(
        &self,
        source: SourceId,
        pc: u32,
    ) -> Result<top_host_api::evidence::LocationScope, DebugError> {
        self.admit_x32cd_inspection()?;
        crate::debug::md_symbols::scope(
            self,
            top_probe::md::Board {
                cd: true,
                mars: true,
            },
            source,
            pc,
            |master, at| self.system.debug_symbol_byte(master, at),
        )
    }

    fn md_segments(&self, source: SourceId) -> Result<top_host_api::MdSegments, DebugError> {
        self.admit_x32cd_inspection()?;
        crate::debug::md_segments::map(
            self,
            top_probe::md::Board {
                cd: true,
                mars: true,
            },
            source,
            self.system.debug_mars_mapper(),
            |master, at| self.system.debug_symbol_byte(master, at),
        )
    }

    fn md_sh2_maps(&self) -> Result<[top_host_api::MdSh2Map; 2], DebugError> {
        self.admit_x32cd_inspection()?;
        Ok(crate::debug::md_symbols::sh2_maps(
            true,
            self.system.debug_sh_registers().map(|chip| chip.regs.vbr),
            |store| self.system.debug_x32cd_store(store).map_or(0, <[u8]>::len),
            |address| self.system.debug_sh_cart(address),
        ))
    }

    fn md_trace_byte(&self, seq: u64) -> Option<top_host_api::MdTraceByte> {
        self.admit_x32cd_inspection().ok()?;
        self.staging.debugger.as_ref()?.trace.as_ref()?.md_byte(
            seq,
            top_probe::md::Board {
                cd: true,
                mars: true,
            },
        )
    }

    fn md_word_writers(
        &self,
        space: AddressSpace,
        offset: u64,
    ) -> Result<[Option<top_host_api::MdWordWriter>; 2], DebugError> {
        self.admit_x32cd_debugger()?;
        let offset = cd::writers::offset(space, offset)?;
        Ok(self
            .staging
            .debugger
            .as_ref()
            .unwrap()
            .exec
            .obs
            .writers
            .as_ref()
            .map_or([None; 2], |writers| writers.pixels(offset)))
    }

    fn md_cartridge_cdl(
        &self,
        store: top_host_api::evidence::StoreId,
        producer: Option<top_host_api::evidence::ProducerId>,
        offset: u64,
        out: &mut [top_host_api::CdlFlags],
    ) -> Result<(), DebugError> {
        self.joint_flags(store, producer, offset, out)
    }

    fn md_sh2_trace(&self) -> Result<top_host_api::MdSh2Trace<'_>, DebugError> {
        self.admit_x32cd_debugger()?;
        self.staging.debugger.as_ref().unwrap().sh2_trace()
    }

    fn md_sound_ram(&self) -> Result<(Time, &[u8]), DebugError> {
        self.admit_x32cd_inspection()?;
        Ok((self.cut(), self.system.sound_ram()))
    }

    fn md_raster_line(&self) -> Option<u16> {
        None
    }

    fn md_read_watch_note(&self, source: SourceId) -> Option<&'static str> {
        mars_debug::read_watch_note(source)
    }
}

impl Probe for NativeSession<S32xCd> {
    fn md_ext(&self) -> Option<&dyn MdProbeExt> {
        self.admit_x32cd_inspection().ok()?;
        Some(self)
    }

    fn md_ext_mut(&mut self) -> Option<&mut dyn MdProbeExt> {
        self.admit_x32cd_inspection().ok()?;
        Some(self)
    }

    fn physical_evidence(&self) -> Option<&dyn top_host_api::evidence::PhysicalEvidence> {
        self.admit_x32cd_debugger().ok()?;
        Some(self)
    }

    fn cdl_config(&self) -> Option<top_host_api::CdlConfig> {
        self.joint_config()
    }

    fn set_cdl_logging(
        &mut self,
        config: Option<top_host_api::CdlConfig>,
    ) -> Result<(), DebugError> {
        self.configure_joint_cdl(config, false)
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.admit_x32cd_debugger()?;
        self.joint_config().ok_or(DebugError::Unavailable)?;
        self.staging.debugger.as_mut().unwrap().clear_joint_cdl();
        Ok(())
    }

    fn steps_fields(&self) -> bool {
        self.admit_x32cd_debugger().is_ok()
    }

    fn ram_write_watch(&self, source: SourceId) -> Option<(core::ops::RangeInclusive<u64>, u8)> {
        self.admit_x32cd_debugger().ok()?;
        mars_debug::watch_range(source).or_else(|| cd::watch_range(source))
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        if self.admit_x32cd_debugger().is_ok() {
            mars_debug::trace_cpus(&CPUS)
        } else {
            TraceCpuMask::NONE
        }
    }

    fn trace_cpu_choices(&self) -> Vec<(TraceCpuMask, &'static str)> {
        if self.trace_cpus().is_empty() {
            Vec::new()
        } else {
            mars_debug::trace_cpu_choices(&CPUS)
        }
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        self.staging.debugger.as_ref()?.trace_config()
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        self.admit_x32cd_debugger()?;
        self.staging
            .debugger
            .as_mut()
            .unwrap()
            .set_trace_logging(config, mars_debug::trace_cpus(&CPUS))
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        self.admit_x32cd_debugger()?;
        let debug = self
            .staging
            .debugger
            .as_ref()
            .ok_or(DebugError::Unavailable)?;
        if let Some(ring) = debug.trace.as_ref().filter(|ring| !ring.entries.is_empty()) {
            if let Ok(pins) = self.joint_pins() {
                let view = top_host_api::evidence::PhysicalEvidence::read(self)?;
                ring.bind_md(pins, view, |t| self.system.debug_md_time(t));
            }
        }
        Ok(debug.trace_log())
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        self.admit_x32cd_debugger()?;
        self.staging.debugger.as_mut().unwrap().clear_trace()
    }

    fn disassemble(&self, source: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        mars_debug::disassemble(source, pc, bytes).or_else(|| cd::disassemble(source, pc, bytes))
    }

    fn register_flags(
        &self,
        master: SourceId,
        register: &str,
    ) -> &'static [top_host_api::RegisterFlag] {
        crate::debug::register_flags(master, register)
    }

    fn cpus(&self) -> &[DebugCpu] {
        &CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[
            (M68K, "Main 68000"),
            (Z80, "Z80"),
            (SH_MASTER, "SH-2 master"),
            (SH_SLAVE, "SH-2 slave"),
            (SUB_68K, "Sub 68000"),
            (SourceId(9), "CDC DMA"),
            (SourceId(10), "Stamp ASIC"),
        ]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &self.staging.spaces
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        Some(storage(&self.system, space).ok()?.len() as u64)
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        if self.admit_x32cd_debugger().is_err() {
            return Vec::new();
        }
        alloc::vec![PRG_RAM_SPACE]
    }

    fn searchable_spaces(&self) -> Vec<AddressSpace> {
        if self.admit_x32cd_debugger().is_err() {
            return Vec::new();
        }
        self.address_spaces().iter().map(|&(id, _)| id).collect()
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_x32cd_debugger()?;
        let bytes = storage(&self.system, request.space)?;
        let search = Search::start(request, self.cut(), bytes)?;
        let summary = search.summary();
        self.staging.debugger.as_mut().unwrap().search = Some(search);
        Ok(summary)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_x32cd_debugger()?;
        let cut = self.cut();
        let search = self
            .staging
            .debugger
            .as_mut()
            .unwrap()
            .search
            .as_mut()
            .ok_or(DebugError::Unavailable)?;
        let bytes = storage(&self.system, search.space())?;
        search.refine(refinement, cut, bytes)
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.admit_x32cd_debugger()?;
        self.staging
            .debugger
            .as_ref()
            .unwrap()
            .search
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .page(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.admit_x32cd_debugger()?;
        self.staging.debugger.as_mut().unwrap().clear_search();
        Ok(())
    }

    fn freeze_memory_search_result(
        &mut self,
        _: &MemorySearchRevision,
        _: u64,
    ) -> Result<u64, DebugError> {
        self.admit_x32cd_debugger()?;
        Err(DebugError::Unsupported)
    }

    fn armed(&self) -> bool {
        self.staging
            .debugger
            .as_ref()
            .is_some_and(MarsDebugger::armed)
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.staging
            .debugger
            .as_ref()
            .map_or_else(Vec::new, MarsDebugger::rules)
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_x32cd_debugger()?;
        master(rule.source)?;
        self.staging.debugger.as_mut().unwrap().set_rule(rule)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_x32cd_debugger()?;
        master(rule.source)?;
        self.staging
            .debugger
            .as_mut()
            .unwrap()
            .replace_rule(id, rule)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit_x32cd_debugger()?;
        self.staging.debugger.as_mut().unwrap().clear_rule(id)
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.admit_x32cd_debugger()?;
        match unit {
            StepUnit::Instruction { master: source } => {
                master(source)?;
            }
            StepUnit::Field => (),
            _ => return Err(DebugError::Unsupported),
        }
        Ok(self.staging.debugger.as_mut().unwrap().step(unit))
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.admit_x32cd_inspection()?;
        Ok(self.cut())
    }

    fn registers(&self, source: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit_x32cd_inspection()?;
        match source {
            M68K | SUB_68K => {
                let (regs, location, pc) = self.system.debug_68k(source == SUB_68K);
                Ok(m68k_registers(regs, location.map(|_| pc)))
            }
            Z80 => Ok(z80_registers(self.system.debug_z80().0)),
            SH_MASTER | SH_SLAVE => {
                let chip = usize::from(source == SH_SLAVE);
                Ok(sh_registers(
                    self.system.debug_sh_registers()[chip].regs,
                    None,
                ))
            }
            _ => Err(DebugError::Unsupported),
        }
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.admit_x32cd_inspection()?;
        if let Some(cpu) = CPUS.iter().find(|cpu| cpu.space == space) {
            let master = master(cpu.source)?;
            let address = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            // An unmapped byte must leave the entire caller buffer untouched.
            let bytes = (0..out.len())
                .map(|i| {
                    let addr = address.checked_add(u32::try_from(i).ok()?)?;
                    self.system.debug_cpu_byte(master, addr)
                })
                .collect::<Option<Vec<_>>>()
                .ok_or(DebugError::Unavailable)?;
            out.copy_from_slice(&bytes);
        } else {
            let bytes = storage(&self.system, space)?;
            let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            let end = start
                .checked_add(out.len())
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(bytes.get(start..end).ok_or(DebugError::InvalidTarget)?);
        }
        Ok(())
    }

    fn location(&self, source: SourceId) -> Result<Location, DebugError> {
        self.admit_x32cd_inspection()?;
        let pc = match source {
            M68K | SUB_68K => self.system.debug_68k(source == SUB_68K).1,
            Z80 => self.system.debug_z80().1,
            SH_MASTER | SH_SLAVE => Some(
                self.system.debug_sh_registers()[usize::from(source == SH_SLAVE)]
                    .regs
                    .pc,
            ),
            _ => return Err(DebugError::Unsupported),
        };
        self.location_at(source, pc.ok_or(DebugError::Unavailable)?)
    }

    fn listing(
        &self,
        source: SourceId,
        mut pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.admit_x32cd_inspection()?;
        let master = master(source)?;
        if matches!(source, SH_MASTER | SH_SLAVE) {
            return Ok(sh_listing(pc, rows, |at| {
                self.system.debug_cpu_byte(master, at)
            }));
        }
        let (cpu, mask) = if source == Z80 {
            (Cpu::Z80, 0xffff)
        } else {
            (Cpu::M68k, 0xff_ffff)
        };
        let mut lines = Vec::new();
        for _ in 0..rows {
            let location = self.location_at(source, pc)?;
            let Some(row) = listing::decode(cpu, location.pc, &location.bytes) else {
                break;
            };
            pc = (location.pc + u32::try_from(row.bytes.len()).unwrap()) & mask;
            let text = row.instruction;
            lines.push(ListingLine {
                pc: location.pc,
                bytes: location.bytes,
                text,
                label: None,
                target: None,
            });
        }
        Ok(lines)
    }

    fn last_writer(&self, space: AddressSpace, offset: u64) -> Result<LastWriter, DebugError> {
        self.admit_x32cd_debugger()?;
        let offset = cd::writers::offset(space, offset)?;
        let cut = self.cut();
        Ok(self
            .staging
            .debugger
            .as_ref()
            .unwrap()
            .exec
            .obs
            .writers
            .as_ref()
            .map_or(
                LastWriter::UnknownBeforeCoverage {
                    from: cut,
                    through: cut,
                },
                |writers| writers.latest(offset, cut, &self.system),
            ))
    }

    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        self.check_write_time(at)?;
        let bytes = cd::write_lanes(lanes, value)?;
        self.store(space, address, &bytes, MutationOrigin::GdbWrite)
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.check_write_time(at)?;
        self.store(space, address, bytes, MutationOrigin::GdbWrite)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.store(space, address, bytes, MutationOrigin::UserEdit)
    }

    fn mutation_transcript(&self) -> Option<TranscriptView> {
        self.admit_x32cd_debugger().ok()?;
        Some(
            self.staging
                .mutations
                .view(self.cut(), self.system.debug_epoch()),
        )
    }

    fn field(&self) -> Option<top_host_api::Field<'_>> {
        self.capture.field()
    }
}
