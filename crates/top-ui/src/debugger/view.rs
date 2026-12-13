// SPDX-License-Identifier: MPL-2.0
use super::{LISTING_ROWS, MEMORY_ROWS, last_address, parse_address};
use std::collections::HashMap;
use top_host_api::{
    AddressSpace, DebugCpu, DebugError, FieldInfo, LastWriter, ListingLine, Location, Probe,
    Register, Rule, RuleId, RuleSelector, SourceId, StepUnit, Time,
};

/// An owned request for the debugger's visible data. Capture it on the core
/// thread, then paint from the resulting view on the UI thread.
#[derive(Clone, Eq, PartialEq)]
pub struct ViewRequest {
    pub(super) memory: Vec<String>,
    pub(super) cpus: bool,
    pub(super) storage: Option<AddressSpace>,
    pub(super) vdp: Option<crate::vdp::Capture>,
}

impl ViewRequest {
    #[must_use]
    pub fn vdp_only(capture: crate::vdp::Capture) -> Self {
        Self {
            memory: Vec::new(),
            cpus: false,
            storage: None,
            vdp: Some(capture),
        }
    }
    #[must_use]
    pub fn with_vdp(mut self, capture: crate::vdp::Capture) -> Self {
        self.vdp = Some(capture);
        self
    }

    #[must_use]
    pub fn capture(self, probe: &dyn Probe) -> View {
        if let Some(capture) = self.vdp {
            capture.sample(probe);
        }
        if !self.cpus {
            return View::default();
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
        let data = cpus
            .iter()
            .enumerate()
            .map(|(index, cpu)| {
                let location = probe.location(cpu.source);
                let listing = location
                    .as_ref()
                    .map_err(|error| *error)
                    .and_then(|location| probe.listing(cpu.source, location.pc, LISTING_ROWS));
                let registers = probe.registers(cpu.source);
                let start = self
                    .memory
                    .get(index)
                    .map_or(Some(u64::from(cpu.ram_start)), |text| parse_address(text));
                let space = self
                    .storage
                    .filter(|space| lengths.contains_key(space))
                    .unwrap_or(cpu.space);
                let length = lengths
                    .get(&space)
                    .copied()
                    .unwrap_or_else(|| last_address(cpu) + 1);
                let memory = start
                    .into_iter()
                    .flat_map(|start| {
                        (0..MEMORY_ROWS * 16).filter_map(move |offset| {
                            let address = start
                                .checked_add(offset)
                                .filter(|&address| address < length)?;
                            let mut byte = [0];
                            probe.peek(space, address, &mut byte).ok()?;
                            Some((address, byte[0]))
                        })
                    })
                    .collect();
                CpuView {
                    ram_watch: probe.ram_write_watch(cpu.source),
                    location,
                    listing,
                    registers,
                    memory,
                    space,
                }
            })
            .collect();
        let rules = probe.rules();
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
            data,
            lengths,
            ports,
            cpus,
            sources: probe.sources().to_vec(),
            spaces: probe.address_spaces().to_vec(),
            rule_status: rules
                .iter()
                .filter_map(|(id, _)| Some((*id, probe.rule_status(*id)?)))
                .collect(),
            rule_hits: probe.rule_hits(),
            listing_rows,
            rules,
            armed: probe.armed(),
            field: probe
                .field()
                .map(|field| field.info)
                .or_else(|| probe.field_info()),
        }
    }
}

struct CpuView {
    ram_watch: Option<(std::ops::RangeInclusive<u64>, u8)>,
    location: Result<Location, DebugError>,
    listing: Result<Vec<ListingLine>, DebugError>,
    registers: Result<Vec<Register>, DebugError>,
    memory: HashMap<u64, u8>,
    space: AddressSpace,
}

/// Side-effect-free answers captured together at one runtime command boundary.
#[derive(Default)]
pub struct View {
    cpus: Vec<DebugCpu>,
    /// The session's names for its sources and spaces. Without them a
    /// breakpoint row named its CPU "Unknown source" (reference 334).
    sources: Vec<(SourceId, &'static str)>,
    spaces: Vec<(AddressSpace, &'static str)>,
    /// Immutable rows for instruction breakpoints or a captured event.
    listing_rows: HashMap<(SourceId, u32), ListingLine>,
    data: Vec<CpuView>,
    lengths: HashMap<AddressSpace, u64>,
    ports: HashMap<SourceId, AddressSpace>,
    rules: Vec<(RuleId, Rule)>,
    rule_status: HashMap<RuleId, top_host_api::RuleStatus>,
    rule_hits: Vec<top_host_api::RuleHit>,
    armed: bool,
    field: Option<FieldInfo>,
}

impl View {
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
        self.cpus
            .iter()
            .position(|cpu| cpu.source == source)
            .map(|index| &self.data[index])
            .ok_or(DebugError::InvalidTarget)
    }
}

impl Probe for View {
    fn cpus(&self) -> &[DebugCpu] {
        &self.cpus
    }
    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        self.lengths.get(&space).copied()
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
            && view
                .location
                .as_ref()
                .is_ok_and(|location| location.pc == pc)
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
    fn registers(&self, source: SourceId) -> Result<Vec<Register>, DebugError> {
        self.cpu(source)?.registers.clone()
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
        let data = self
            .data
            .iter()
            .find(|cpu| cpu.space == space)
            .ok_or(DebugError::InvalidTarget)?;
        let bytes: Vec<_> = (0..out.len())
            .map(|offset| {
                let address = address
                    .checked_add(offset as u64)
                    .ok_or(DebugError::InvalidTarget)?;
                data.memory
                    .get(&address)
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
    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}
