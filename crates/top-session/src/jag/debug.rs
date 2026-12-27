// SPDX-License-Identifier: MPL-2.0
use alloc::{
    boxed::Box,
    string::{String, ToString},
    vec::Vec,
};

use top_core::jag::debug::{Disassembly, RiscCpu, Variant, decode, disassemble};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, ConsoleView, DebugCpu, DebugError,
    JagAudioView, JagBusView, JagCdBiosView, JagCdView, JagDeviceCapture, JagHostView, JagLoadView,
    JagPortsView, JagProbeExt, JagSaveDevice, JagSaveView, JagVideoRequest, JagVideoView,
    LastWriter, ListingLine, Location, MemorySearchPage, MemorySearchRefinement,
    MemorySearchRequest, MemorySearchSummary, Probe, ProfilerView, Register, Rule, RuleAction,
    RuleId, RuleSelector, RuleTrigger, SourceId, StepUnit, Time,
};
use top_probe::listing;

use super::{
    INPUT_LIMIT, Input, JagSession,
    metrics::{Load, Profile},
    stops::{Step, covers},
    video_debug::Recorder,
};
use crate::{
    M68K, M68K_SPACE,
    debug::{byte_console::ByteConsole, m68k_registers, memory_search::Search},
};

/// Debugger access requires relaunching the Jaguar in Exact.
pub const TIMING_DEBUGGER_REQUIRES_EXACT: &str =
    "The Jaguar debugger requires Accurate. Choose Accurate and reopen the game.";

pub(super) const DRAM: AddressSpace = AddressSpace(u32::from_be_bytes(*b"DRAM"));
pub const GPU: SourceId = SourceId(u32::from_be_bytes(*b"JGPU"));
pub const DSP: SourceId = SourceId(top_core::jag::debug::DSP as u32 + 32);
pub const DSP_SPACE: AddressSpace = AddressSpace(u32::from_be_bytes(*b"JDSP"));
pub const GPU_SPACE: AddressSpace = AddressSpace(u32::from_be_bytes(*b"JGPU"));
pub(super) const MAX_ADDRESS: u32 = 0xff_ffff;
const ADDRESS_LEN: u64 = 0x100_0000;

const CPUS: [DebugCpu; 3] = [
    DebugCpu {
        source: M68K,
        name: "68000",
        address_digits: 6,
        space: M68K_SPACE,
        ram_start: 0,
    },
    DebugCpu {
        source: GPU,
        name: "GPU",
        address_digits: 6,
        space: GPU_SPACE,
        ram_start: 0xf0_3000,
    },
    DebugCpu {
        source: DSP,
        name: "DSP",
        address_digits: 6,
        space: DSP_SPACE,
        ram_start: Variant::Dsp.sram_base(),
    },
];

pub(super) fn source_space(master: SourceId) -> Result<AddressSpace, DebugError> {
    CPUS.iter()
        .find(|cpu| cpu.source == master)
        .map(|cpu| cpu.space)
        .ok_or(DebugError::InvalidTarget)
}

fn space_variant(space: AddressSpace) -> Option<Variant> {
    match space {
        GPU_SPACE => Some(Variant::Gpu),
        DSP_SPACE => Some(Variant::Dsp),
        _ => None,
    }
}

impl JagSession {
    fn risc(&self, source: SourceId) -> Option<&RiscCpu> {
        match source {
            GPU => Some(self.system.jag_debug_gpu()),
            DSP => Some(self.system.jag_debug_dsp()),
            _ => None,
        }
    }

    pub(super) fn instruction(
        &self,
        master: SourceId,
        pc: u32,
    ) -> Result<(Location, Option<String>), DebugError> {
        let space = source_space(master)?;
        if pc > MAX_ADDRESS || pc & 1 != 0 {
            return Err(DebugError::InvalidTarget);
        }
        let risc = self.risc(master);
        let mut words = [0; 5];
        let mut bytes = Vec::new();
        let mut len = 2;
        for (index, word) in words.iter_mut().enumerate() {
            if bytes.len() == len {
                break;
            }
            let address = (pc + 2 * u32::try_from(index).unwrap_or_default()) & MAX_ADDRESS;
            let mut pair = [0; 2];
            if let Some(banked) = risc.and_then(|cpu| cpu.debug_prefetch_word(address)) {
                pair = banked.to_be_bytes();
            } else {
                let address = risc.map_or(address, |cpu| cpu.debug_fetch_address(address));
                if self.peek(space, u64::from(address), &mut pair).is_err() {
                    break;
                }
            }
            bytes.extend_from_slice(&pair);
            *word = u16::from_be_bytes(pair);
            if index == 0 {
                len = if let Some(cpu) = risc {
                    2 * decode(cpu.variant(), *word).words
                } else {
                    listing::m68k_bytes(*word)
                }
                .into();
            }
        }
        let complete = bytes.len() == len;
        let text = if !complete {
            None
        } else if let Some(cpu) = risc {
            decode_risc(cpu, pc, &words[..len / 2]).map(|line| line.to_string())
        } else {
            listing::decode(listing::Cpu::M68k, pc, &bytes).map(|row| row.instruction)
        };
        Ok((
            Location {
                pc,
                bytes,
                complete,
                label: None,
            },
            text,
        ))
    }
}

fn decode_risc(cpu: &RiscCpu, pc: u32, words: &[u16]) -> Option<Disassembly> {
    // Other listing rows can show operand roles but have no live stalls.
    let scoreboard = if pc == cpu.pc() {
        cpu.debug_scoreboard()
    } else {
        [0; 2]
    };
    disassemble(cpu.variant(), pc, words, cpu.active_bank(), scoreboard)
}

impl JagSession {
    fn admit_debugger(&self) -> Result<(), DebugError> {
        if !self.system.jag_timing_debugger_supported() {
            return Err(DebugError::RefusedBecause(TIMING_DEBUGGER_REQUIRES_EXACT));
        }
        Ok(())
    }
}

impl JagSession {
    fn skunkboard_input_space(&self) -> Option<usize> {
        let free = self.system.jag_skunkboard_input_space()?;
        let queued = self
            .events
            .iter()
            .filter(|(_, event)| matches!(event, Input::SkunkboardLine(_)))
            .count();
        Some(
            free.saturating_sub(queued)
                .min(INPUT_LIMIT - self.events.len()),
        )
    }
}

impl JagProbeExt for JagSession {
    fn jag_cd_bios_view(&self) -> Option<JagCdBiosView> {
        self.admit_debugger().ok()?;
        self.cd_bios_view()
    }

    fn jag_host_view(&self, export: bool) -> Option<JagHostView> {
        self.admit_debugger().ok()?;
        self.system.jag_host_files_generation()?;
        Some(JagHostView {
            input_space: if self.playback.is_none() {
                self.skunkboard_input_space()
            } else {
                None
            },
            files: if export {
                self.system.jag_host_files()
            } else {
                None
            },
        })
    }

    fn jag_skunkboard_line(&mut self, line: &str) -> Result<(), DebugError> {
        self.admit_debugger()?;
        if self.playback.is_some() {
            return Err(DebugError::Refused);
        }
        if self
            .skunkboard_input_space()
            .ok_or(DebugError::Unavailable)?
            == 0
        {
            return Err(DebugError::QueueFull);
        }
        let input = Input::skunkboard_line(line.as_bytes()).ok_or(DebugError::InvalidTarget)?;
        let at = self.event_cut(None).map_err(|_| DebugError::Refused)?;
        self.enqueue_input(at, input)
            .map_err(|_| DebugError::QueueFull)
    }
}

impl Probe for JagSession {
    fn cpus(&self) -> &[DebugCpu] {
        if self.admit_debugger().is_err() {
            return &[];
        }
        &CPUS
    }

    fn armed(&self) -> bool {
        self.debug.active()
    }

    fn kdebug_console(&self) -> Option<ConsoleView> {
        self.admit_debugger().ok()?;
        self.system.jag_sends_text().then(|| {
            self.console
                .as_ref()
                .map_or_else(ConsoleView::default, ByteConsole::view)
        })
    }

    fn set_kdebug_console(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debugger()?;
        if !self.system.jag_sends_text() {
            return Err(DebugError::Unavailable);
        }
        if self.console.is_some() != enabled {
            self.console = enabled.then(ByteConsole::default);
        }
        Ok(())
    }

    fn clear_kdebug_console(&mut self) -> Result<(), DebugError> {
        self.admit_debugger()?;
        *self.console.as_mut().ok_or(DebugError::Unavailable)? = ByteConsole::default();
        Ok(())
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debug.rules.clone()
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        if self.admit_debugger().is_err() {
            return &[];
        }
        &[
            (M68K, "68000"),
            (GPU, "GPU"),
            (DSP, "DSP"),
            (super::stops::OP, "OP"),
            (super::stops::BLITTER, "BLIT"),
        ]
    }

    fn steps_fields(&self) -> bool {
        false
    }

    fn steps_branch_delay_slot(&self, master: SourceId) -> bool {
        self.admit_debugger().is_ok() && self.risc(master).is_some()
    }

    fn ram_write_watch(&self, master: SourceId) -> Option<(core::ops::RangeInclusive<u64>, u8)> {
        self.admit_debugger().ok()?;
        CPUS.iter()
            .any(|cpu| cpu.source == master)
            .then_some((0..=u64::from(MAX_ADDRESS), 0))
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        if self.admit_debugger().is_err() {
            return &[];
        }
        &[
            (M68K_SPACE, "68000"),
            (GPU_SPACE, "GPU"),
            (DSP_SPACE, "DSP"),
            (DRAM, "DRAM"),
        ]
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        self.admit_debugger().ok()?;
        match space {
            DRAM => Some(self.system.jag_dram().len() as u64),
            M68K_SPACE | GPU_SPACE | DSP_SPACE => Some(ADDRESS_LEN),
            _ => None,
        }
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        Vec::new()
    }

    fn searchable_spaces(&self) -> Vec<AddressSpace> {
        if self.admit_debugger().is_err() {
            return Vec::new();
        }
        alloc::vec![DRAM]
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debugger()?;
        if request.space != DRAM {
            return Err(DebugError::InvalidTarget);
        }
        let search = Search::start(request, self.cut(), self.system.jag_dram())?;
        let summary = search.summary();
        self.debug.search = Some(search);
        Ok(summary)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debugger()?;
        let cut = self.cut();
        let search = self.debug.search.as_mut().ok_or(DebugError::Unavailable)?;
        search.refine(refinement, cut, self.system.jag_dram())
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.admit_debugger()?;
        let search = self.debug.search.as_ref();
        search.ok_or(DebugError::Unavailable)?.page(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.admit_debugger()?;
        self.debug.search = None;
        Ok(())
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        let _ = self.pause.take_debug_pause();
        let _ = self.pause.take_field_pause();
        Ok(self.cut())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.admit_debugger()?;
        if space == DRAM {
            let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            let bytes = self
                .system
                .jag_dram()
                .get(start..)
                .and_then(|bytes| bytes.get(..out.len()))
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(bytes);
            return Ok(());
        }
        if !matches!(space, M68K_SPACE | GPU_SPACE | DSP_SPACE) {
            return Err(DebugError::Unsupported);
        }
        let end = address
            .checked_add(out.len() as u64)
            .filter(|end| *end <= ADDRESS_LEN)
            .ok_or(DebugError::InvalidTarget)?;
        let bytes = (address..end)
            .map(|address| {
                let address = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                self.system
                    .jag_debug_space_byte(space_variant(space), address)
                    .ok_or(DebugError::Unavailable)
            })
            .collect::<Result<Vec<_>, _>>()?;
        out.copy_from_slice(&bytes);
        Ok(())
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_debugger()?;
        let space = source_space(rule.source)?;
        match &rule.selector {
            RuleSelector::Instruction { pc } => validate_pc(*pc)?,
            RuleSelector::Conditional {
                trigger: RuleTrigger::Pc(pc),
                options,
            } if *options == top_host_api::RuleOptions::default() => validate_pc(*pc)?,
            RuleSelector::Access {
                space: wanted,
                addresses,
                kind,
                lanes,
                phase,
                value,
                status,
                action,
            } if *wanted == AccessSpace::Architectural(space) && *action == RuleAction::Stop => {
                if addresses.is_empty() || *addresses.end() > u64::from(MAX_ADDRESS) {
                    return Err(DebugError::InvalidTarget);
                }
                if (*kind == AccessKind::Execute
                    && (*lanes != 0 || value.is_some() || status.is_some()))
                    || (*phase == AccessPhase::Pre && (value.is_some() || status.is_some()))
                {
                    return Err(DebugError::Unsupported);
                }
            }
            _ => return Err(DebugError::Unsupported),
        }
        let id = self.debug.id();
        self.debug.rules.push((id, rule));
        Ok(id)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit_debugger()?;
        if self.debug.remove(id) {
            Ok(())
        } else {
            Err(DebugError::UnknownRule)
        }
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.admit_debugger()?;
        let in_irq = match unit {
            StepUnit::Instruction { master: M68K } => self.system.jag_debug_m68k_in_irq(),
            StepUnit::Instruction { master } | StepUnit::BranchAndDelaySlot { master } => self
                .risc(master)
                .ok_or(DebugError::Unsupported)?
                .debug_irq_pending(),
            _ => return Err(DebugError::Unsupported),
        };
        let id = self.debug.id();
        self.debug.set_step(Step::new(id, unit, in_irq));
        Ok(id)
    }

    fn registers(&self, source: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit_debugger()?;
        match source {
            M68K => {
                let (registers, pc) = self.system.jag_debug_m68k();
                Ok(m68k_registers(registers, pc))
            }
            _ => self
                .risc(source)
                .map(risc_registers)
                .ok_or(DebugError::InvalidTarget),
        }
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        self.admit_debugger()?;
        let pc = match master {
            M68K => self
                .system
                .jag_debug_m68k()
                .1
                .ok_or(DebugError::Unavailable)?,
            _ => self.risc(master).ok_or(DebugError::InvalidTarget)?.pc(),
        };
        self.instruction(master, pc).map(|(location, _)| location)
    }

    fn listing(
        &self,
        master: SourceId,
        mut pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.admit_debugger()?;
        let mut lines = Vec::new();
        for _ in 0..rows {
            let (location, text) = self.instruction(master, pc)?;
            let Some(text) = text else {
                break;
            };
            lines.push(ListingLine {
                pc,
                bytes: location.bytes,
                label: None,
                text,
                target: None,
            });
            let len = lines.last().map_or(0, |row| row.bytes.len());
            pc = (pc + u32::try_from(len).unwrap_or_default()) & MAX_ADDRESS;
        }
        Ok(lines)
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        self.admit_debugger().ok()?;
        let cpu = self.risc(master)?;
        let mut words = [0; 3];
        let mut len = 0;
        for (word, pair) in words.iter_mut().zip(bytes.chunks_exact(2)) {
            *word = u16::from_be_bytes([pair[0], pair[1]]);
            len += 1;
        }
        decode_risc(cpu, pc, &words[..len]).map(|line| line.to_string())
    }

    fn profiler_enabled(&self) -> Option<bool> {
        self.system
            .jag_timing_debugger_supported()
            .then_some(self.debug.profile.is_some())
    }

    fn set_profiler(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debugger()?;
        if enabled != self.debug.profile.is_some() {
            self.debug.profile_epoch = self.debug.profile_epoch.wrapping_add(1);
            self.debug.profile = enabled.then(|| {
                Box::new(Profile::new(
                    self.debug.profile_epoch,
                    self.cut(),
                    self.system.jag_timebase().system_period().get(),
                ))
            });
        }
        Ok(())
    }

    fn profiler_view(&self) -> Result<ProfilerView, DebugError> {
        self.admit_debugger()?;
        Ok(self
            .debug
            .profile
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .view())
    }

    fn clear_profiler(&mut self) -> Result<(), DebugError> {
        self.admit_debugger()?;
        let cut = self.cut();
        let profile = self.debug.profile.as_mut().ok_or(DebugError::Unavailable)?;
        self.debug.profile_epoch = self.debug.profile_epoch.wrapping_add(1);
        profile.restart(self.debug.profile_epoch, cut);
        Ok(())
    }

    fn jag_load_enabled(&self) -> Option<bool> {
        self.system
            .jag_timing_debugger_supported()
            .then_some(self.debug.load.is_some())
    }

    fn set_jag_load(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debugger()?;
        if enabled != self.debug.load.is_some() {
            self.debug.load =
                enabled.then(|| Box::new(Load::new(self.cut(), self.system.jag_debug_bus_hold())));
        }
        Ok(())
    }

    fn jag_load_view(&self) -> Result<JagLoadView, DebugError> {
        self.admit_debugger()?;
        self.debug
            .load
            .as_ref()
            .and_then(|load| load.last)
            .ok_or(DebugError::Unavailable)
    }

    fn jag_devices(&self) -> Option<bool> {
        self.admit_debugger().ok()?;
        Some(self.system.jag_profile().board == top_core::jag::Board::Cd)
    }

    fn set_jag_device_capture(&mut self, page: Option<JagDeviceCapture>) -> Result<(), DebugError> {
        self.admit_debugger()?;
        if matches!(page, Some(JagDeviceCapture::Cd | JagDeviceCapture::CdBios))
            && self.jag_devices() != Some(true)
        {
            return Err(DebugError::Unsupported);
        }
        self.set_device_capture(page);
        Ok(())
    }

    fn jag_ext(&self) -> Option<&dyn JagProbeExt> {
        self.admit_debugger().ok()?;
        Some(self)
    }

    fn jag_ext_mut(&mut self) -> Option<&mut dyn JagProbeExt> {
        self.admit_debugger().ok()?;
        Some(self)
    }

    fn jag_audio_view(&self) -> Option<JagAudioView> {
        self.admit_debugger().ok()?;
        Some(self.audio_view())
    }

    fn jag_cd_view(&self) -> Option<JagCdView> {
        self.admit_debugger().ok()?;
        self.cd_view()
    }

    fn jag_save_view(&self, device: JagSaveDevice) -> Option<JagSaveView> {
        self.admit_debugger().ok()?;
        self.save_view(device)
    }

    fn jag_ports_view(&self) -> Option<JagPortsView> {
        self.admit_debugger().ok()?;
        Some(self.ports_view())
    }

    fn jag_bus_timeline_supported(&self) -> bool {
        self.system.jag_timing_debugger_supported()
    }

    fn set_jag_bus_timeline(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debugger()?;
        if enabled != self.debug.bus_timeline.is_some() {
            let cut = self.cut();
            self.debug.bus_timeline = enabled.then(|| {
                Box::new(Load::new(cut, self.system.jag_debug_bus_hold()).with_timeline())
            });
            self.debug.sync_writes(cut);
        }
        Ok(())
    }

    fn jag_bus_timeline(&self, address: Option<u32>) -> Result<JagBusView, DebugError> {
        self.admit_debugger()?;
        Ok(JagBusView {
            field: self
                .debug
                .bus_timeline
                .as_ref()
                .and_then(|load| load.timeline.as_ref())
                .and_then(|timeline| timeline.last.clone()),
            writer: address.and_then(|address| {
                self.last_writer(DRAM, u64::from(address))
                    .ok()
                    .map(|writer| (address, writer))
            }),
        })
    }

    fn jag_faults_tracking(&self) -> Option<bool> {
        self.system
            .jag_timing_debugger_supported()
            .then_some(self.debug.faults.is_some())
    }

    fn set_jag_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debugger()?;
        if enabled {
            if self.integrity_mode() {
                return Err(DebugError::Refused);
            }
            self.debug.faults.get_or_insert_with(Box::default);
        } else {
            self.debug.faults = None;
        }
        Ok(())
    }

    fn jag_faults_view(&self) -> Result<top_host_api::GuestFaultsView, DebugError> {
        self.admit_debugger()?;
        let faults = self.debug.faults.as_ref().ok_or(DebugError::Unavailable)?;
        Ok(top_host_api::GuestFaultsView {
            found: faults.found.clone(),
            ram_armed: false,
        })
    }

    fn clear_jag_faults(&mut self) -> Result<(), DebugError> {
        self.admit_debugger()?;
        let faults = self.debug.faults.as_mut().ok_or(DebugError::Unavailable)?;
        faults.clear();
        Ok(())
    }

    fn jag_video_tracking(&self) -> Option<bool> {
        self.system
            .jag_timing_debugger_supported()
            .then_some(self.debug.video.is_some())
    }

    fn set_jag_video(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debugger()?;
        if enabled != self.debug.video.is_some() {
            self.debug.video = enabled.then(Recorder::default);
        }
        Ok(())
    }

    fn clear_jag_video(&mut self) -> Result<(), DebugError> {
        self.admit_debugger()?;
        let video = self.debug.video.as_mut().ok_or(DebugError::Unavailable)?;
        *video = Recorder::default();
        Ok(())
    }

    fn jag_video_view(&self, request: JagVideoRequest) -> Result<JagVideoView, DebugError> {
        self.admit_debugger()?;
        Ok(self.video_view(request))
    }

    fn last_writer_tracking(&self) -> Option<bool> {
        self.system
            .jag_timing_debugger_supported()
            .then_some(self.debug.track_writes)
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debugger()?;
        let cut = self.cut();
        self.debug.track_writes = enabled;
        self.debug.sync_writes(cut);
        Ok(())
    }

    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        self.admit_debugger().ok()?;
        let address = u32::try_from(address)
            .ok()
            .filter(|address| *address <= MAX_ADDRESS)?;
        let offset = match space {
            DRAM if u64::from(address) < self.memory_len(DRAM)? => address,
            M68K_SPACE | GPU_SPACE | DSP_SPACE => self
                .system
                .jag_debug_space_dram_offset(space_variant(space), address)?,
            _ => return None,
        };
        Some((DRAM, u64::from(offset)))
    }

    fn last_writer(&self, space: AddressSpace, address: u64) -> Result<LastWriter, DebugError> {
        self.admit_debugger()?;
        let (_, offset) = self
            .last_writer_storage(space, address)
            .ok_or(DebugError::InvalidTarget)?;
        let writes = self.debug.writes.as_ref().ok_or(DebugError::Unavailable)?;
        let through = self.cut();
        let from = writes.from;
        Ok(writes
            .entries
            .iter()
            .rev()
            .find(|(access, _)| covers(*access, offset))
            .map_or(
                LastWriter::UnknownBeforeCoverage { from, through },
                |(_, write)| LastWriter::Covered {
                    from,
                    through,
                    write: *write,
                },
            ))
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}

fn validate_pc(pc: u32) -> Result<(), DebugError> {
    if pc <= MAX_ADDRESS && pc & 1 == 0 {
        Ok(())
    } else {
        Err(DebugError::InvalidTarget)
    }
}

fn risc_registers(cpu: &RiscCpu) -> Vec<Register> {
    const BANKS: [[&str; 32]; 2] = [
        [
            "B0:R0", "B0:R1", "B0:R2", "B0:R3", "B0:R4", "B0:R5", "B0:R6", "B0:R7", "B0:R8",
            "B0:R9", "B0:R10", "B0:R11", "B0:R12", "B0:R13", "B0:R14", "B0:R15", "B0:R16",
            "B0:R17", "B0:R18", "B0:R19", "B0:R20", "B0:R21", "B0:R22", "B0:R23", "B0:R24",
            "B0:R25", "B0:R26", "B0:R27", "B0:R28", "B0:R29", "B0:R30", "B0:R31",
        ],
        [
            "B1:R0", "B1:R1", "B1:R2", "B1:R3", "B1:R4", "B1:R5", "B1:R6", "B1:R7", "B1:R8",
            "B1:R9", "B1:R10", "B1:R11", "B1:R12", "B1:R13", "B1:R14", "B1:R15", "B1:R16",
            "B1:R17", "B1:R18", "B1:R19", "B1:R20", "B1:R21", "B1:R22", "B1:R23", "B1:R24",
            "B1:R25", "B1:R26", "B1:R27", "B1:R28", "B1:R29", "B1:R30", "B1:R31",
        ],
    ];
    let [bank0, bank1] = cpu.debug_scoreboard();
    let acc_bits = if cpu.variant() == Variant::Gpu {
        32
    } else {
        40
    };
    let mut regs = alloc::vec![
        Register {
            name: "PC",
            value: u64::from(cpu.pc()),
            bits: 24
        },
        Register {
            name: "FLAGS",
            value: u64::from(cpu.flags()),
            bits: 32
        },
        Register {
            name: "BANK",
            value: u64::from(cpu.active_bank()),
            bits: 1
        },
        Register {
            name: "ACC",
            value: u64::from_ne_bytes(cpu.accumulator().to_ne_bytes()) & ((1 << acc_bits) - 1),
            bits: acc_bits
        },
        Register {
            name: "REMAIN",
            value: u64::from(cpu.remainder()),
            bits: 32
        },
        Register {
            name: "B0:RAW",
            value: u64::from(bank0),
            bits: 32
        },
        Register {
            name: "B1:RAW",
            value: u64::from(bank1),
            bits: 32
        },
    ];
    if cpu.variant() == Variant::Dsp {
        regs.push(Register {
            name: "DIVCTRL",
            value: u64::from(cpu.debug_divide_fixed()),
            bits: 1,
        });
    }
    if let Some(remaining) = cpu.debug_divide_remaining() {
        regs.push(Register {
            name: "DIV",
            value: u64::from(remaining),
            bits: 6,
        });
    }
    for (bank, names) in [0, 1].into_iter().zip(BANKS) {
        regs.extend(
            names
                .into_iter()
                .zip(cpu.registers(bank))
                .map(|(name, &value)| Register {
                    name,
                    value: u64::from(value),
                    bits: 32,
                }),
        );
    }
    regs
}
