// SPDX-License-Identifier: MPL-2.0
use super::{LISTING_ROWS, memory, memory_bounds, parse_address};
use std::collections::HashMap;
use top_host_api::{
    AddressSpace, DebugCpu, DebugError, FieldInfo, GuestFaultsView, LastWriter, ListingLine,
    Location, MdProbeExt, NgpBiosLogView, NgpHardwareView, NgpProbeExt, NgpProfilerView,
    OdysseyProbeExt, OdysseySignalView, Probe, Register, RegisterFlag, Rule, RuleId, RuleSelector,
    SourceId, SourceView, StepUnit, Time, TraceCpuMask, WriterOrigin,
};

/// Only an explicit export needs a copy of the cartridge's virtual files.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum ConsoleRequest {
    Off,
    Text,
    TextAndJagFiles,
}

/// An owned request for the debugger's visible data. Capture it on the core
/// thread, then paint from the resulting view on the UI thread.
#[derive(Clone, Eq, PartialEq)]
pub struct ViewRequest {
    pub(super) tools: Option<super::tools::Request>,
    pub(super) memory: Vec<String>,
    pub(super) cpus: bool,
    pub(super) listing_at: Option<(SourceId, u32)>,
    pub(super) storage: Option<AddressSpace>,
    pub(super) interleaved_source: bool,
    pub(super) vdp: Option<crate::vdp::Capture>,
    pub(super) windows: Vec<Option<memory::Request>>,
    pub(super) console: ConsoleRequest,
    /// The storage, address and length of each RAM watch, while the list is
    /// on screen.
    pub(super) watches: Option<Vec<(AddressSpace, u64, usize)>>,
}

impl ViewRequest {
    /// Whether the Atari 7800 DMA budget and event page is visible.
    #[must_use]
    pub fn a7800_dma_budget(&self) -> bool {
        self.tools
            .as_ref()
            .is_some_and(super::tools::Request::a7800_dma_budget)
    }

    /// Whether the Atari 7800 guest tool needs retained diagnostic evidence.
    #[must_use]
    pub fn a7800_guest(&self) -> bool {
        self.tools
            .as_ref()
            .is_some_and(super::tools::Request::a7800_guest)
    }

    /// Whether the Atari 7800 audio inspector is visible.
    #[must_use]
    pub fn a7800_audio(&self) -> bool {
        self.tools
            .as_ref()
            .is_some_and(super::tools::Request::a7800_audio)
    }

    /// Whether the Guest faults page is visible.
    #[must_use]
    pub fn guest_faults(&self) -> bool {
        self.tools
            .as_ref()
            .is_some_and(super::tools::Request::guest_faults)
    }

    /// Whether the Jaguar arbitration timeline is visible.
    #[must_use]
    pub fn jag_bus_timeline(&self) -> bool {
        self.tools
            .as_ref()
            .is_some_and(super::tools::Request::jag_bus_timeline)
    }

    /// Whether the Atari 5200 video pages need the field observer.
    #[must_use]
    pub fn a5200_video(&self) -> bool {
        self.tools
            .as_ref()
            .is_some_and(super::tools::Request::a5200_video)
    }

    /// Whether the Atari 7800 CPU and bus page needs retained evidence.
    #[must_use]
    pub fn a7800_cpu_bus(&self) -> bool {
        self.tools
            .as_ref()
            .is_some_and(super::tools::Request::a7800_cpu_bus)
    }

    /// Whether the MARIA display list browser needs its observer.
    #[must_use]
    pub fn a7800_display_list(&self) -> bool {
        self.tools
            .as_ref()
            .is_some_and(super::tools::Request::a7800_display_list)
    }

    /// Whether the SALLY symbols and source page is requesting fetch history.
    #[must_use]
    pub fn a7800_symbols(&self) -> bool {
        self.tools
            .as_ref()
            .is_some_and(super::tools::Request::a7800_symbols)
    }

    /// Whether the Atari 7800 memory page needs capture.
    #[must_use]
    pub fn a7800_memory(&self) -> bool {
        self.tools
            .as_ref()
            .is_some_and(super::tools::Request::a7800_memory)
    }

    /// The open Jaguar page that requires retained device events.
    #[must_use]
    pub fn jag_device_capture(&self) -> Option<top_host_api::JagDeviceCapture> {
        self.tools
            .as_ref()
            .and_then(super::tools::Request::jag_device_capture)
    }

    /// Whether a `SoundBox` or KING CD panel is selected in this request.
    #[must_use]
    pub fn pcfx_audio_cd_open(&self) -> bool {
        self.tools
            .as_ref()
            .is_some_and(super::tools::Request::pcfx_audio_cd_open)
    }

    #[must_use]
    pub fn vdp_only(capture: crate::vdp::Capture) -> Self {
        Self {
            tools: None,
            memory: Vec::new(),
            cpus: false,
            listing_at: None,
            storage: None,
            interleaved_source: false,
            vdp: Some(capture),
            windows: Vec::new(),
            console: ConsoleRequest::Off,
            watches: None,
        }
    }
    #[must_use]
    pub fn with_vdp(mut self, capture: crate::vdp::Capture) -> Self {
        self.vdp = Some(capture);
        self
    }

    #[must_use]
    #[allow(clippy::too_many_lines)] // Capture the complete view at one command boundary.
    pub fn capture(self, probe: &dyn Probe) -> View {
        if let Some(capture) = self.vdp {
            capture.sample(probe);
        }
        let console = match self.console {
            ConsoleRequest::Off => None,
            ConsoleRequest::Text | ConsoleRequest::TextAndJagFiles => probe.kdebug_console(),
        };
        let export = self.console == ConsoleRequest::TextAndJagFiles;
        let jag_host = console
            .as_ref()
            .and_then(|_| probe.jag_ext()?.jag_host_view(export));
        let pce_print_address = probe.pce_print_address();
        if !self.cpus && self.windows.is_empty() && self.watches.is_none() {
            return View {
                console,
                jag_host,
                pce_print_address,
                ..View::default()
            };
        }
        let cpus = probe.cpus().to_vec();
        let lengths: HashMap<_, _> = probe
            .address_spaces()
            .iter()
            .filter_map(|&(id, _)| Some((id, probe.memory_len(id)?)))
            .collect();
        let ports = cpus
            .iter()
            .filter_map(|cpu| Some((cpu.source, probe.io_space(cpu.source)?)))
            .collect();
        let mut memory = memory::Bytes::new();
        for (space, start, len) in self.watches.into_iter().flatten() {
            let mut bytes = vec![0; len];
            if probe.peek(space, start, &mut bytes).is_ok() {
                memory.extend((start..).zip(bytes).map(|(at, byte)| ((space, at), byte)));
            }
        }
        let mut addresses = HashMap::new();
        let writer_tracking = probe.last_writer_tracking();
        let mut writers = HashMap::new();
        for request in self.windows.into_iter().flatten() {
            let space = request.space;
            if writer_tracking == Some(true)
                && let Some(address) = request.selected
            {
                writers.insert((space, address), WriterView::capture(probe, space, address));
            }
            if let Some((text, result)) = request.capture(probe, &mut memory) {
                addresses
                    .entry(space)
                    .or_insert_with(HashMap::new)
                    .insert(text, result);
            }
        }
        let data = cpus
            .iter()
            .filter(|_| self.cpus)
            .enumerate()
            .map(|(index, cpu)| {
                let start = self
                    .memory
                    .get(index)
                    .map_or(Some(u64::from(cpu.ram_start)), |text| parse_address(text));
                if let Some(start) = start {
                    memory_bounds(probe, cpu, self.storage).sample(
                        probe,
                        start,
                        memory::MAX_PAGE_BYTES,
                        &mut memory,
                    );
                }
                CpuView::capture(probe, cpu.source, self.listing_at, self.interleaved_source)
            })
            .collect();
        let rules = if self.cpus { probe.rules() } else { Vec::new() };
        // A breakpoint row names the label at its address, which is rarely
        // where the CPU stands.
        let listing_rows = rules
            .iter()
            .filter_map(|(_, rule)| match rule.selector {
                RuleSelector::Instruction { pc } => {
                    let row = probe.listing(rule.source, pc, 1).ok()?.into_iter().next()?;
                    (row.pc == pc).then_some(((rule.source, pc), row))
                }
                _ => None,
            })
            .collect();
        View {
            tool_panels: super::tools::panels(probe),
            a5200_video_tracking: probe.a5200_video_tracking(),
            fault_switch: super::tools::fault_switch(probe),
            editable: probe.editable_spaces(),
            searchable: probe.searchable_spaces(),
            tools: self.tools.and_then(|request| request.capture(probe)),
            console,
            jag_host,
            pce_print_address,
            data,
            memory,
            addresses,
            writer_tracking,
            writers,
            lengths,
            ports,
            cpus,
            sources: probe.sources().to_vec(),
            spaces: probe.address_spaces().to_vec(),
            rule_status: rules
                .iter()
                .filter_map(|(id, _)| Some((*id, probe.rule_status(*id)?)))
                .collect(),
            rule_hits: if self.cpus {
                probe.rule_hits()
            } else {
                Vec::new()
            },
            listing_rows,
            rules,
            armed: probe.armed(),
            field: probe
                .field()
                .map(|field| field.info)
                .or_else(|| probe.field_info()),
            md_raster_line: probe.md_ext().and_then(MdProbeExt::md_raster_line),
            iterations: probe.ngp_ext().and_then(NgpProbeExt::ngp_iterations),
            odyssey: self
                .cpus
                .then(|| probe.odyssey_ext()?.odyssey_signals().ok())
                .flatten(),
            captured: true,
            steps_fields: probe.steps_fields(),
            trace_cpus: probe.trace_cpus(),
            trace_cpu_choices: probe.trace_cpu_choices(),
        }
    }
}

pub(super) struct WriterView {
    pub result: Result<LastWriter, DebugError>,
    pub label: Option<(String, u32)>,
}

impl WriterView {
    fn capture(probe: &dyn Probe, space: AddressSpace, address: u64) -> Self {
        let result = probe
            .last_writer_storage(space, address)
            .ok_or(DebugError::Unsupported)
            .and_then(|(storage, offset)| probe.last_writer(storage, offset));
        let label = match result {
            Ok(LastWriter::Covered { write, .. }) => match write.origin {
                WriterOrigin::Instruction { pc } => probe
                    .listing(write.source, pc, 1)
                    .ok()
                    .and_then(|rows| rows.into_iter().next())
                    .and_then(|row| row.label),
                _ => None,
            },
            _ => None,
        };
        Self { result, label }
    }
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per probe capability"
)]
struct CpuView {
    history: Option<top_host_api::CallHistory>,
    navigation: bool,
    conditional_access: bool,
    labels: bool,
    interrupt_breaks: &'static [(&'static str, top_host_api::RuleTrigger)],
    io_mask: u64,
    listing_pc: Option<u32>,
    source: Option<SourceView>,
    branch_step: bool,
    ram_watch: Option<(std::ops::RangeInclusive<u64>, u8)>,
    read_watch_note: Option<&'static str>,
    location: Result<Location, DebugError>,
    listing: Result<Vec<ListingLine>, DebugError>,
    registers: Result<Vec<Register>, DebugError>,
    /// The registers that have named bits.
    flags: HashMap<&'static str, &'static [RegisterFlag]>,
}

impl CpuView {
    fn capture(
        probe: &dyn Probe,
        master: SourceId,
        listing_at: Option<(SourceId, u32)>,
        interleaved: bool,
    ) -> Self {
        let location = probe.location(master);
        let current_pc = location.as_ref().ok().map(|location| location.pc);
        let listing_pc = match listing_at {
            Some((source, pc)) if source == master => Some(pc),
            _ => current_pc,
        };
        let listing = listing_pc
            .ok_or(DebugError::Unavailable)
            .and_then(|pc| probe.listing(master, pc, LISTING_ROWS));
        let history = probe.call_history(master);
        let navigation = history.is_some() || probe.supports_navigation(master);
        let registers = probe.registers(master);
        let flags = registers
            .iter()
            .flatten()
            .map(|register| (register.name, probe.register_flags(master, register.name)))
            .filter(|(_, flags)| !flags.is_empty())
            .collect();
        Self {
            history,
            navigation,
            conditional_access: probe.supports_conditional_access(master),
            labels: probe.supports_labels(master),
            interrupt_breaks: probe.interrupt_breaks(master),
            io_mask: probe.io_address_mask(master),
            listing_pc,
            source: probe.source_view(master, current_pc, interleaved),
            branch_step: probe.steps_branch_delay_slot(master),
            ram_watch: probe.ram_write_watch(master),
            read_watch_note: probe.md_ext().and_then(|md| md.md_read_watch_note(master)),
            location,
            listing,
            registers,
            flags,
        }
    }
}

/// Side-effect-free answers captured together at one runtime command boundary.
#[derive(Default)]
pub struct View {
    pub(super) tools: Option<super::tools::Data>,
    /// The tool panels the session supports.
    pub(super) tool_panels: Vec<super::tools::Panel>,
    a5200_video_tracking: Option<bool>,
    /// See [`Self::fault_switch`].
    fault_switch: Option<fn(bool) -> top_host_api::WorkspaceCommand>,
    /// The physical views that accept edits and freezes.
    editable: Vec<AddressSpace>,
    /// The physical views that the memory search and the watch list read.
    searchable: Vec<AddressSpace>,
    pub(super) console: Option<top_host_api::ConsoleView>,
    pub(super) jag_host: Option<top_host_api::JagHostView>,
    pub(super) pce_print_address: Option<top_host_api::PceCodeAddress>,
    cpus: Vec<DebugCpu>,
    /// The session's names for its sources and spaces. Without them a
    /// breakpoint row named its CPU "Unknown source" (reference 334).
    sources: Vec<(SourceId, &'static str)>,
    spaces: Vec<(AddressSpace, &'static str)>,
    /// Immutable rows for instruction breakpoints or a captured event.
    listing_rows: HashMap<(SourceId, u32), ListingLine>,
    data: Vec<CpuView>,
    memory: memory::Bytes,
    addresses: HashMap<AddressSpace, HashMap<String, Result<u64, DebugError>>>,
    writer_tracking: Option<bool>,
    writers: HashMap<(AddressSpace, u64), WriterView>,
    lengths: HashMap<AddressSpace, u64>,
    ports: HashMap<SourceId, AddressSpace>,
    rules: Vec<(RuleId, Rule)>,
    rule_status: HashMap<RuleId, top_host_api::RuleStatus>,
    rule_hits: Vec<top_host_api::RuleHit>,
    armed: bool,
    field: Option<FieldInfo>,
    /// The Mega Drive raster line at the captured cut.
    md_raster_line: Option<u16>,
    /// `Some` when the session can report each element of a block repeat, and whether that is on.
    iterations: Option<bool>,
    odyssey: Option<OdysseySignalView>,
    /// The session answered. A default view stands for one that has not.
    pub(super) captured: bool,
    /// Whether Step field is a real command. Captured with the view the desktop paints.
    steps_fields: bool,
    /// CPUs the trace and coverage panels may record. The desktop paints this snapshot.
    trace_cpus: TraceCpuMask,
    /// Named single-CPU choices for the trace and coverage panels.
    trace_cpu_choices: Vec<(TraceCpuMask, &'static str)>,
}

impl View {
    /// The command that starts or stops the guest-fault detectors, for a session that
    /// runs them only while the Guest faults page is open.
    #[must_use]
    pub const fn fault_switch(&self) -> Option<fn(bool) -> top_host_api::WorkspaceCommand> {
        self.fault_switch
    }

    /// Whether this workspace offers Jaguar capture tools.
    #[must_use]
    pub fn jag_capture_supported(&self) -> bool {
        self.tool_panels.contains(&super::tools::Panel::JagLoad)
    }

    /// One immutable listing location built solely from the issuing CPU's captured bytes.
    #[must_use]
    pub fn from_event(event: &top_host_api::observe::ObservationRecord) -> Self {
        use top_host_api::observe::{ByteTag, SOURCE_M68000, SOURCE_Z80};
        use top_probe::listing::{self, Cpu};
        let mut view = Self::default();
        let cpu = match event.source {
            SOURCE_M68000 => Cpu::M68k,
            SOURCE_Z80 => Cpu::Z80,
            _ => return view,
        };
        if let Some(start) = event.context.start
            && event.instruction.tag != ByteTag::Unavailable
            && let Some(row) = listing::decode(cpu, start.pc, event.instruction.view())
        {
            view.listing_rows.insert(
                (SourceId(u32::from(event.source)), start.pc),
                ListingLine {
                    pc: start.pc,
                    bytes: row.bytes.to_vec(),
                    text: row.instruction,
                    label: None,
                    target: None,
                },
            );
        }
        view
    }

    fn cpu(&self, source: SourceId) -> Result<&CpuView, DebugError> {
        let index = self
            .cpus
            .iter()
            .position(|cpu| cpu.source == source)
            .ok_or(DebugError::InvalidTarget)?;
        self.data.get(index).ok_or(DebugError::Unavailable)
    }

    pub(super) fn writer(&self, space: AddressSpace, address: u64) -> Option<&WriterView> {
        self.writers.get(&(space, address))
    }

    pub(super) fn address_result(
        &self,
        space: AddressSpace,
        text: &str,
    ) -> Option<Result<u64, DebugError>> {
        self.addresses.get(&space)?.get(text).copied()
    }
}

impl Probe for View {
    fn md_ext(&self) -> Option<&dyn MdProbeExt> {
        let answers = self.md_raster_line.is_some()
            || self
                .cpus()
                .iter()
                .any(|cpu| self.md_read_watch_note(cpu.source).is_some());
        answers.then_some(self as &dyn MdProbeExt)
    }

    fn ngp_ext(&self) -> Option<&dyn NgpProbeExt> {
        self.iterations.map(|_| self as &dyn NgpProbeExt)
    }

    fn odyssey_ext(&self) -> Option<&dyn OdysseyProbeExt> {
        self.odyssey.as_ref().map(|_| self as &dyn OdysseyProbeExt)
    }

    fn a5200_video_tracking(&self) -> Option<bool> {
        self.a5200_video_tracking
    }

    fn call_history(&self, source: SourceId) -> Option<top_host_api::CallHistory> {
        self.cpu(source).ok()?.history.clone()
    }
    fn supports_navigation(&self, source: SourceId) -> bool {
        self.cpu(source).is_ok_and(|view| view.navigation)
    }
    fn interrupt_breaks(
        &self,
        source: SourceId,
    ) -> &'static [(&'static str, top_host_api::RuleTrigger)] {
        self.cpu(source).map_or(&[], |view| view.interrupt_breaks)
    }
    fn supports_labels(&self, source: SourceId) -> bool {
        self.cpu(source).is_ok_and(|view| view.labels)
    }
    fn supports_conditional_access(&self, source: SourceId) -> bool {
        self.cpu(source).is_ok_and(|view| view.conditional_access)
    }
    fn io_address_mask(&self, source: SourceId) -> u64 {
        self.cpu(source).map_or(0xff, |view| view.io_mask)
    }
    fn cpus(&self) -> &[DebugCpu] {
        &self.cpus
    }
    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        self.lengths.get(&space).copied()
    }
    fn editable_spaces(&self) -> Vec<AddressSpace> {
        self.editable.clone()
    }
    fn searchable_spaces(&self) -> Vec<AddressSpace> {
        self.searchable.clone()
    }
    fn ram_write_watch(&self, source: SourceId) -> Option<(std::ops::RangeInclusive<u64>, u8)> {
        self.cpu(source).ok()?.ram_watch.clone()
    }
    fn io_space(&self, source: SourceId) -> Option<AddressSpace> {
        self.ports.get(&source).copied()
    }
    fn sources(&self) -> &[(SourceId, &'static str)] {
        &self.sources
    }
    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &self.spaces
    }
    fn location(&self, source: SourceId) -> Result<Location, DebugError> {
        self.cpu(source)?.location.clone()
    }
    fn listing(
        &self,
        source: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        if let Ok(view) = self.cpu(source)
            && view.listing_pc == Some(pc)
        {
            view.listing
                .as_ref()
                .map(|listing| listing.iter().take(rows).cloned().collect())
                .map_err(|error| *error)
        } else if let Some(row) = self.listing_rows.get(&(source, pc)).filter(|_| rows == 1) {
            Ok(vec![row.clone()])
        } else {
            self.cpu(source)?;
            Err(DebugError::Unavailable)
        }
    }
    fn source_view(
        &self,
        master: SourceId,
        pc: Option<u32>,
        _interleaved: bool,
    ) -> Option<SourceView> {
        let cpu = self.cpu(master).ok()?;
        if cpu.location.as_ref().ok().map(|location| location.pc) != pc {
            return None;
        }
        cpu.source.clone()
    }
    fn registers(&self, source: SourceId) -> Result<Vec<Register>, DebugError> {
        self.cpu(source)?.registers.clone()
    }
    fn register_flags(&self, source: SourceId, register: &str) -> &'static [RegisterFlag] {
        self.cpu(source)
            .ok()
            .and_then(|view| view.flags.get(register).copied())
            .unwrap_or_default()
    }
    fn rule_status(&self, id: RuleId) -> Option<top_host_api::RuleStatus> {
        self.rule_status.get(&id).copied()
    }
    fn rule_hits(&self) -> Vec<top_host_api::RuleHit> {
        self.rule_hits.clone()
    }
    fn armed(&self) -> bool {
        self.armed
    }
    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.rules.clone()
    }
    fn field_info(&self) -> Option<FieldInfo> {
        self.field
    }
    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if !self.lengths.contains_key(&space) && !self.cpus.iter().any(|cpu| cpu.space == space) {
            return Err(DebugError::InvalidTarget);
        }
        if let [byte] = out {
            *byte = *self
                .memory
                .get(&(space, address))
                .ok_or(DebugError::Unavailable)?;
            return Ok(());
        }
        let bytes: Vec<_> = (0..out.len())
            .map(|offset| {
                let address = address
                    .checked_add(offset as u64)
                    .ok_or(DebugError::InvalidTarget)?;
                self.memory
                    .get(&(space, address))
                    .copied()
                    .ok_or(DebugError::Unavailable)
            })
            .collect::<Result<_, _>>()?;
        out.copy_from_slice(&bytes);
        Ok(())
    }

    fn set_rule(&mut self, _: Rule) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn clear_rule(&mut self, _: RuleId) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    fn step(&mut self, _: StepUnit) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn pause(&mut self) -> Result<Time, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn last_writer_tracking(&self) -> Option<bool> {
        self.writer_tracking
    }
    fn steps_branch_delay_slot(&self, master: SourceId) -> bool {
        self.cpu(master).is_ok_and(|cpu| cpu.branch_step)
    }

    fn steps_fields(&self) -> bool {
        self.steps_fields
    }
    fn trace_cpus(&self) -> TraceCpuMask {
        self.trace_cpus
    }
    fn trace_cpu_choices(&self) -> Vec<(TraceCpuMask, &'static str)> {
        self.trace_cpu_choices.clone()
    }

    fn kdebug_console(&self) -> Option<top_host_api::ConsoleView> {
        self.console.clone()
    }
    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}

impl MdProbeExt for View {
    fn md_sound_ram(&self) -> Result<(Time, &[u8]), DebugError> {
        Err(DebugError::Unsupported)
    }

    fn md_raster_line(&self) -> Option<u16> {
        self.md_raster_line
    }

    fn md_read_watch_note(&self, source: SourceId) -> Option<&'static str> {
        self.cpu(source).ok()?.read_watch_note
    }
}

impl OdysseyProbeExt for View {
    fn odyssey_signals(&self) -> Result<OdysseySignalView, DebugError> {
        self.odyssey.clone().ok_or(DebugError::Unavailable)
    }
}

/// The controls read the block-repeat switch from a view. The tool panels carry the rest in
/// [`super::tools::Data`].
impl NgpProbeExt for View {
    fn ngp_iterations(&self) -> Option<bool> {
        self.iterations
    }
    fn set_ngp_iterations(&mut self, _: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    fn ngp_profiler_enabled(&self) -> Option<bool> {
        None
    }
    fn set_ngp_profiler(&mut self, _: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    fn ngp_profiler_view(&self) -> Result<NgpProfilerView, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn clear_ngp_profiler(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    fn ngp_hardware(&self) -> bool {
        false
    }
    fn ngp_view(&self) -> Result<NgpHardwareView, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn ngp_bios_log_tracking(&self) -> Option<bool> {
        None
    }
    fn set_ngp_bios_log(&mut self, _: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    fn ngp_bios_log_view(&self) -> Result<NgpBiosLogView, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn clear_ngp_bios_log(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    fn ngp_faults_tracking(&self) -> Option<bool> {
        None
    }
    fn set_ngp_faults(&mut self, _: bool) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    fn ngp_faults_view(&self) -> Result<GuestFaultsView, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn clear_ngp_faults(&mut self) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}
