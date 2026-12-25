// SPDX-License-Identifier: MPL-2.0
//! Retained CPU issue, strobe, input pin sample, hold and DLI evidence.

use top_core::a7800::BoardEvent;
use top_host_api::{A7800Page, A7800Probe};

use super::collect::{Capture, Collect, page_capture};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Event(pub BoardEvent);

pub(super) type Collector = Capture<Event>;

/// The capture registered to this workspace page, when subscribed.
#[must_use]
pub fn capture(probe: &dyn A7800Probe) -> Option<&Capture<Event>> {
    page_capture(probe, A7800Page::CpuBus)
}

impl Collect for Event {
    const LIMIT: usize = 128 * 1024;

    fn capture(event: BoardEvent) -> Option<Self> {
        match event {
            BoardEvent::CpuIssue { .. }
            | BoardEvent::CpuStrobe { .. }
            | BoardEvent::CpuHold { .. }
            | BoardEvent::CpuSample { .. }
            | BoardEvent::Dli { .. }
            | BoardEvent::DmaRead { .. }
            | BoardEvent::DmaRelease { .. }
            | BoardEvent::CpuInterrupt { .. }
            | BoardEvent::Guest {
                event: top_core::a7800::GuestBoardEvent::Dli { .. },
                ..
            } => Some(Self(event)),
            _ => None,
        }
    }
}

use top_host_api::{
    A7800CpuBusEvent as BusEvent, A7800CpuBusRow, A7800CpuBusView, A7800CpuWait, A7800FetchedByte,
    A7800FetchedInstruction,
};
use top_probe::mos6502;

#[derive(Clone, Copy)]
struct Grant {
    proposal: top_core::a7800::SallyProposal,
    bank: Option<u8>,
    payload_offset: Option<usize>,
}

fn record_fetch(
    instructions: &mut Vec<A7800FetchedInstruction>,
    at: u64,
    proposal: top_core::a7800::SallyProposal,
    data: u8,
    memory: Option<top_core::a7800::MemoryLocation>,
    grant: Option<Grant>,
) {
    let bank = grant.and_then(|grant| grant.bank);
    let payload_offset = memory
        .filter(|location| location.region == top_host_api::A7800MemoryRegion::CartridgeRom)
        .map(|location| location.offset)
        .or_else(|| grant.and_then(|grant| grant.payload_offset));
    let byte = A7800FetchedByte {
        value: data,
        bank,
        payload_offset,
    };
    if proposal.kind == SallyAccessKind::Opcode {
        instructions.push(A7800FetchedInstruction {
            at,
            pc: proposal.logical_address,
            bytes: [Some(byte), None, None],
            disassembly: None,
        });
    } else if let Some(instruction) = instructions.last_mut()
        && let Some(opcode) = instruction.bytes[0]
        && (proposal.kind == SallyAccessKind::Operand
            || (opcode.value == 0 && proposal.kind == SallyAccessKind::DummyRead))
    {
        let index = usize::from(proposal.logical_address.wrapping_sub(instruction.pc));
        if (1..mos6502::instruction_len(opcode.value)).contains(&index) {
            instruction.bytes[index] = Some(byte);
        }
    }
}

#[allow(clippy::too_many_lines)] // One arm per board event.
fn bus_view(probe: &dyn A7800Probe) -> Option<A7800CpuBusView> {
    use top_core::a7800::{CpuWait, GuestBoardEvent};

    let capture = capture(probe)?;
    let mut view = A7800CpuBusView {
        since: capture.since()?.edge,
        dropped: capture.dropped(),
        bus: Vec::new(),
        instructions: Vec::new(),
    };
    let mut grant: Option<Grant> = None;
    let mut irq = None;
    let mut irq_was_low = None;
    let mut dli = None;
    for &Event(event) in capture.events() {
        let row = match event {
            BoardEvent::CpuIssue {
                proposal,
                selected_bank,
                cart_rom,
                ..
            } => {
                let bank = selected_bank.filter(|_| cart_rom.is_some());
                grant = Some(Grant {
                    proposal,
                    bank,
                    payload_offset: cart_rom,
                });
                BusEvent::Grant {
                    address: proposal.logical_address,
                    write: matches!(proposal.direction, SallyDirection::Write(_)),
                    bank,
                }
            }
            BoardEvent::CpuStrobe {
                at,
                proposal,
                data,
                memory,
                ..
            } => {
                let qualified = grant.take().filter(|issued| issued.proposal == proposal);
                record_fetch(
                    &mut view.instructions,
                    at,
                    proposal,
                    data,
                    memory,
                    qualified,
                );
                BusEvent::Strobe {
                    address: proposal.logical_address,
                    value: data,
                    write: matches!(proposal.direction, SallyDirection::Write(_)),
                }
            }
            BoardEvent::CpuHold {
                proposal,
                end,
                wait,
                ..
            } => BusEvent::Hold {
                address: proposal.logical_address,
                until: end,
                reason: match wait {
                    CpuWait::Halt => A7800CpuWait::Halt,
                    CpuWait::Rdy => A7800CpuWait::Wsync,
                },
            },
            BoardEvent::CpuSample { at, lines } => {
                if irq_was_low == Some(false) && lines.irq_low {
                    irq = Some(at);
                } else if !lines.irq_low {
                    irq = None;
                }
                irq_was_low = Some(lines.irq_low);
                BusEvent::Pins {
                    irq: lines.irq_low,
                    nmi: lines.nmi_low,
                    so: lines.so_low,
                }
            }
            BoardEvent::DmaRead {
                access,
                data,
                target: Some(_),
                ..
            } => BusEvent::MariaRead {
                address: access.address,
                ordinal: access.ordinal,
                value: data,
            },
            BoardEvent::DmaRelease { .. } => BusEvent::MariaRelease,
            BoardEvent::Dli { .. } => BusEvent::Dli,
            BoardEvent::Guest {
                at,
                event:
                    GuestBoardEvent::Dli {
                        prior_pending: false,
                    },
            } => {
                dli = Some(at);
                continue;
            }
            BoardEvent::CpuInterrupt { at, nmi } => {
                let start = if nmi { dli.take() } else { irq.take() };
                BusEvent::InterruptEntry {
                    nmi,
                    latency: start.map(|start| at - start),
                }
            }
            _ => continue,
        };
        view.bus.push(A7800CpuBusRow {
            at: event.edge(),
            event: row,
        });
    }
    for instruction in &mut view.instructions {
        let len = mos6502::instruction_len(instruction.bytes[0]?.value);
        let mut bytes = [0; 3];
        if instruction.bytes[..len].iter().all(Option::is_some) {
            for (dst, src) in bytes.iter_mut().zip(instruction.bytes.iter().flatten()) {
                *dst = src.value;
            }
            instruction.disassembly =
                mos6502::decode(instruction.pc, &bytes[..len]).map(|decoded| decoded.marked_text());
        }
    }
    Some(view)
}

use alloc::{boxed::Box, string::String, vec::Vec};
use top_core::{
    CycleKind, CycleStatus, Time,
    a7800::{A7800DebugExt, A7800Ext, BusMaster, DebugPhase, SallyAccessKind, SallyDirection},
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, CpuAccess, CpuActivity, DebugCpu,
    DebugError, FreezeEntry, LastWriter, ListingLine, Location, MemorySearchPage,
    MemorySearchRefinement, MemorySearchRequest, MemorySearchSummary, MutationOrigin, Probe,
    Register, RegisterPoke, Rule, RuleAction, RuleHit, RuleId, RuleSelector, RuleStatus, SourceId,
    SourceView, StepUnit, StopDetail, TranscriptView,
};

use super::{A7800Session, RuleCapture, Step, mutation, symbols};
use crate::debug::memory_search::Search;

pub(super) const SALLY: SourceId = SourceId(0);
pub(super) const BUS: AddressSpace = AddressSpace(0);
const CPUS: &[DebugCpu] = &[DebugCpu {
    source: SALLY,
    name: "SALLY",
    address_digits: 4,
    space: BUS,
    ram_start: 0x1800,
}];

pub(super) fn activity(event: BoardEvent, pending: bool) -> Option<CpuActivity> {
    let BoardEvent::CpuIssue { proposal, .. } = event else {
        return None;
    };
    (!pending).then_some(CpuActivity {
        access: Some(CpuAccess {
            address: u32::from(proposal.logical_address),
            kind: match proposal.direction {
                SallyDirection::Read if proposal.logical_sync => CycleKind::Fetch,
                SallyDirection::Read => CycleKind::Read,
                SallyDirection::Write(_) => CycleKind::Write,
            },
            pending: true,
        }),
        address_registers: Vec::new(),
        exception_vector: None,
        interrupt_accepted: false,
    })
}

fn opcode_break(pc: u32, image: Option<u32>) -> Result<Box<super::Predicate>, DebugError> {
    let pc = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
    Ok(Box::new(move |event| {
        let (address, mapped) = symbols::opcode(event)?;
        (address == pc && image.is_none_or(|offset| mapped == Some(offset))).then_some((
            DebugPhase::Before,
            StopDetail::Instruction { pc: pc.into() },
        ))
    }))
}

fn access_break(filter: top_host_api::AccessFilter) -> Result<Box<super::Predicate>, DebugError> {
    if filter.space != AccessSpace::Architectural(BUS) || filter.lanes > 1 {
        return Err(DebugError::Unsupported);
    }
    if filter.addresses.is_empty() || *filter.addresses.end() > u64::from(u16::MAX) {
        return Err(DebugError::InvalidTarget);
    }
    if filter.phase == AccessPhase::Pre && (filter.value.is_some() || filter.status.is_some()) {
        return Err(DebugError::Unsupported);
    }
    Ok(Box::new(move |event| {
        let (proposal, sampled) = match (event, filter.phase) {
            (BoardEvent::CpuIssue { proposal, .. }, AccessPhase::Pre) => (proposal, None),
            (BoardEvent::CpuStrobe { proposal, data, .. }, AccessPhase::Post) => {
                (proposal, Some(u64::from(data)))
            }
            _ => return None,
        };
        let direction_matches = match filter.kind {
            AccessKind::Execute => proposal.kind == SallyAccessKind::Opcode,
            AccessKind::Read => proposal.direction == SallyDirection::Read,
            AccessKind::Write => matches!(proposal.direction, SallyDirection::Write(_)),
        };
        let address = u64::from(proposal.logical_address);
        let status = sampled.map(|_| CycleStatus::Ok as u32);
        if !direction_matches
            || !filter.addresses.contains(&address)
            || filter.value.is_some_and(|want| sampled != Some(want))
            || filter.status.is_some_and(|want| status != Some(want))
        {
            return None;
        }
        let cut = match filter.phase {
            AccessPhase::Pre => DebugPhase::Before,
            AccessPhase::Post => DebugPhase::After,
        };
        Some((
            cut,
            StopDetail::Access {
                space: filter.space,
                address,
                kind: filter.kind,
                lanes: 1,
                phase: filter.phase,
                value: sampled,
                status,
            },
        ))
    }))
}

fn source_break(
    session: &A7800Session,
    file: &mut alloc::string::String,
    line: u32,
    bound: &mut Option<u32>,
) -> Result<Box<super::Predicate>, DebugError> {
    let source = session
        .debug_symbols()
        .ok_or(DebugError::InvalidTarget)?
        .source();
    let path = source.resolve_file(file).ok_or(DebugError::InvalidTarget)?;
    let (actual, places) = source
        .code_at_or_after(path, line)
        .ok_or(DebugError::InvalidTarget)?;
    let places = places.to_vec();
    *file = path.into();
    *bound = Some(actual);
    Ok(Box::new(move |event| {
        let (pc, image) = symbols::opcode(event)?;
        places
            .iter()
            .any(|place| {
                place.address == pc && place.image.is_none_or(|offset| image == Some(offset))
            })
            .then_some((
                DebugPhase::Before,
                StopDetail::Instruction { pc: pc.into() },
            ))
    }))
}

fn compile_condition(
    options: &top_host_api::RuleOptions,
) -> Result<Option<top_probe::expression::Expression>, DebugError> {
    use top_probe::expression::{Expression, Selector};
    if options.action != RuleAction::Stop
        || options.once
        || options.every.is_some_and(|n| n.get() > 1)
    {
        return Err(DebugError::Unsupported);
    }
    options
        .condition
        .as_deref()
        .map(|text| {
            Expression::compile_for(text, Selector::A7800, None).map_err(|error| {
                DebugError::InvalidCondition {
                    offset: error.offset,
                }
            })
        })
        .transpose()
}

fn rule_capture(session: &A7800Session, mut rule: Rule) -> Result<RuleCapture, DebugError> {
    use top_host_api::{AccessFilter, RuleTrigger};
    if rule.source != SALLY {
        return Err(DebugError::InvalidTarget);
    }
    let mut condition = None;
    let matches = match &mut rule.selector {
        RuleSelector::Instruction { pc } => opcode_break(*pc, None)?,
        RuleSelector::SourceLine {
            file,
            line,
            bound_line,
        } => source_break(session, file, *line, bound_line)?,
        RuleSelector::Conditional {
            trigger: RuleTrigger::Pc(pc),
            options,
        } => {
            condition = compile_condition(options)?;
            opcode_break(*pc, None)?
        }
        RuleSelector::ConditionalAccess { access, options } => {
            condition = compile_condition(options)?;
            access_break(access.clone())?
        }
        RuleSelector::Access {
            space,
            addresses,
            kind,
            lanes,
            phase,
            value,
            status,
            action: RuleAction::Stop,
        } => access_break(AccessFilter {
            space: *space,
            addresses: addresses.clone(),
            kind: *kind,
            lanes: *lanes,
            phase: *phase,
            value: *value,
            status: *status,
        })?,
        _ => return Err(DebugError::Unsupported),
    };
    Ok(RuleCapture {
        original: rule,
        matches,
        condition,
        status: RuleStatus::default(),
    })
}

impl A7800Session {
    fn install_rule(&mut self, capture: RuleCapture) -> Result<RuleId, DebugError> {
        let debugger = self.debugger();
        let id = debugger.new_id()?;
        debugger.observer.rules.insert(id, capture);
        Ok(id)
    }
}

impl Probe for A7800Session {
    fn a7800_guest_faults(&self) -> Result<top_host_api::GuestFaultsView, DebugError> {
        A7800Session::a7800_guest_faults(self)
    }

    fn clear_a7800_guest_faults(&mut self) -> Result<(), DebugError> {
        A7800Session::clear_a7800_guest_faults(self)
    }

    fn a7800_audio(&self) -> Result<top_host_api::A7800AudioView, DebugError> {
        self.audio_view()
    }

    fn set_a7800_audio_panel(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.set_audio_panel(enabled)
    }

    fn set_a7800_audio_mix(&mut self, mix: top_host_api::A7800AudioMix) -> Result<(), DebugError> {
        self.set_audio_mix(mix)
    }

    fn a7800(&self) -> Option<&dyn A7800Probe> {
        self.admit_debug().ok()?;
        Some(self)
    }

    fn a7800_graphics(
        &self,
        request: &top_host_api::A7800GraphicsRequest,
    ) -> Result<top_host_api::A7800GraphicsView, DebugError> {
        self.a7800_graphics_view(request)
    }

    fn open_a7800_debugger(&mut self) -> Result<(), DebugError> {
        self.open_debugger().map(|_| ())
    }

    fn set_a7800_capture(&mut self, page: A7800Page, enabled: bool) -> Result<(), DebugError> {
        self.set_page_capture(page, enabled)
    }

    fn a7800_cpu_bus(&self) -> Option<A7800CpuBusView> {
        bus_view(self.a7800()?)
    }

    fn a7800_display_list(&self) -> Option<top_host_api::A7800DisplayListView> {
        super::display_list::view(self)
    }

    fn cpus(&self) -> &[DebugCpu] {
        CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(SALLY, "SALLY"), (SourceId(1), "MARIA")]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        const SPACES: &[(AddressSpace, &str)] = &[
            (BUS, "CPU bus"),
            mutation::SPACES[0],
            mutation::SPACES[1],
            mutation::SPACES[2],
            mutation::SPACES[3],
        ];
        SPACES
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        if space == BUS {
            Some(0x10000)
        } else {
            self.system
                .a7800_memory(mutation::physical(space).ok()?)
                .map(|bytes| bytes.len() as u64)
        }
    }

    fn field(&self) -> Option<top_host_api::Field<'_>> {
        self.capture.host_field()
    }

    fn supports_conditional_access(&self, master: SourceId) -> bool {
        master == SALLY
    }

    fn supports_navigation(&self, master: SourceId) -> bool {
        master == SALLY
    }

    fn beam(&self) -> Option<top_host_api::BeamPosition> {
        self.admit_debug().ok()?;
        let (clock, line) = A7800Probe::beam(self)?;
        Some(top_host_api::BeamPosition {
            frame: self.cut().edge / self.system.a7800_timebase().maria_field(),
            line,
            clock,
            held: self
                .system
                .a7800_cpu_wait()
                .is_some_and(|(wait, _)| wait == top_core::a7800::CpuWait::Rdy),
        })
    }

    fn steps_fields(&self) -> bool {
        true
    }

    /// A held freeze counts because it changes the machine. A memory search does
    /// not, because it only reads.
    fn armed(&self) -> bool {
        self.has_debug_freezes()
            || self.debugger.as_ref().is_some_and(|debugger| {
                debugger.observer.rule_enabled() || debugger.observer.step.is_some()
            })
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        let capture = rule_capture(self, rule)?;
        self.install_rule(capture)
    }

    fn replace_rule(&mut self, old: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        let capture = rule_capture(self, rule)?;
        let debugger = self.debugger.as_mut().ok_or(DebugError::UnknownRule)?;
        if !debugger.observer.rules.contains_key(&old) {
            return Err(DebugError::UnknownRule);
        }
        let id = debugger.new_id()?;
        debugger.observer.rules.remove(&old);
        debugger.forget_rule(old);
        debugger.observer.rules.insert(id, capture);
        Ok(id)
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debugger.as_ref().map_or_else(Vec::new, |debugger| {
            debugger
                .observer
                .rules
                .iter()
                .map(|(&id, rule)| (id, rule.original.clone()))
                .collect()
        })
    }

    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        let rule = self.debugger.as_ref()?.observer.rules.get(&id)?;
        Some(rule.status)
    }

    fn rule_hits(&self) -> Vec<RuleHit> {
        self.debugger.as_ref().map_or_else(Vec::new, |debugger| {
            debugger.observer.hits.iter().copied().collect()
        })
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit_debug()?;
        let debugger = self.debugger.as_mut().ok_or(DebugError::UnknownRule)?;
        if debugger.observer.step.is_some_and(|step| step.id() == id) {
            debugger.observer.step = None;
        } else if debugger.observer.rules.remove(&id).is_none() {
            return Err(DebugError::UnknownRule);
        }
        debugger.forget_rule(id);
        Ok(())
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        let start = self.cut();
        let step = match unit {
            StepUnit::Field => {
                let target = self
                    .system
                    .a7800_next_frame_cut()
                    .ok_or(DebugError::Unavailable)?;
                Step::Field {
                    id: self.debugger().new_id()?,
                    target,
                }
            }
            StepUnit::Source { master }
            | StepUnit::Instruction { master }
            | StepUnit::Over { master }
            | StepUnit::Out { master }
            | StepUnit::RunTo { master, .. }
                if master == SALLY =>
            {
                let boundary = self.system.a7800_opcode_boundary();
                let registers = self.system.a7800_registers();
                let peek = |pc| self.system.a7800_peek(BusMaster::Sally, pc);
                let destination = match unit {
                    StepUnit::RunTo { pc, .. } => Some((
                        u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?,
                        None,
                    )),
                    StepUnit::Over { .. } => boundary.and_then(|(pc, _)| {
                        (peek(pc) == 0x20).then_some((pc.wrapping_add(3), Some(registers.s)))
                    }),
                    _ => None,
                };
                let line = match unit {
                    StepUnit::Source { .. } => boundary.and_then(|(pc, _)| {
                        symbols::line_key(
                            self.debug_symbols()?,
                            pc,
                            symbols::image_at(&self.system, pc),
                        )
                    }),
                    _ => None,
                };
                Step::Opcode {
                    id: self.debugger().new_id()?,
                    unit,
                    skip: boundary.and_then(|(pc, ungranted)| ungranted.then_some(pc)),
                    line,
                    destination,
                    return_progress: matches!(unit, StepUnit::Out { .. })
                        .then(super::ReturnProgress::default),
                }
            }
            StepUnit::Beam(top_host_api::BeamTarget::Position { line, clock }) => {
                let timing = self.system.a7800_timebase();
                if u64::from(clock)
                    >= top_time::A7800Timebase::MARIA_LINE / top_time::A7800Timebase::MARIA_DOT
                    || u64::from(line) >= timing.maria_field() / top_time::A7800Timebase::MARIA_LINE
                {
                    return Err(DebugError::InvalidTarget);
                }
                Step::Event {
                    id: self.debugger().new_id()?,
                    unit,
                    start,
                }
            }
            StepUnit::Line
            | StepUnit::MariaZone
            | StepUnit::MariaDli
            | StepUnit::Beam(top_host_api::BeamTarget::Wsync) => Step::Event {
                id: self.debugger().new_id()?,
                unit,
                start,
            },
            _ => return Err(DebugError::Unsupported),
        };
        self.debugger().observer.step = Some(step);
        Ok(step.id())
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.admit_debug()?;
        if let Some(debugger) = &mut self.debugger {
            debugger.observer.step = None;
        }
        Ok(self.cut())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.admit_debug()?;
        if space != BUS {
            out.copy_from_slice(self.debug_ram(space, address, out.len())?);
            return Ok(());
        }
        let len = out.len() as u64;
        if address.checked_add(len).is_none_or(|end| end > 0x10000) {
            return Err(DebugError::InvalidTarget);
        }
        for (byte, at) in out.iter_mut().zip(address..address + len) {
            *byte = self.system.a7800_peek(
                BusMaster::Sally,
                u16::try_from(at).map_err(|_| DebugError::InvalidTarget)?,
            );
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit_debug()?;
        if master != SALLY {
            return Err(DebugError::InvalidTarget);
        }
        let r = self.system.a7800_registers();
        Ok([
            ("PC", 16, r.pc.into()),
            ("A", 8, r.a.into()),
            ("X", 8, r.x.into()),
            ("Y", 8, r.y.into()),
            ("S", 8, r.s.into()),
            ("P", 8, r.p.into()),
        ]
        .into_iter()
        .map(|(name, bits, value)| Register { name, bits, value })
        .collect())
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        mutation::SPACES
            .iter()
            .filter_map(|&(space, _)| self.memory_len(space).map(|_| space))
            .collect()
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debug()?;
        let storage = mutation::peek_storage(&self.system, request.space)?;
        let search = Search::start(request, self.cut(), storage)?;
        let summary = search.summary();
        self.debugger().mutation.search = Some(search);
        Ok(summary)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        let search = self
            .debugger
            .as_mut()
            .and_then(|debugger| debugger.mutation.search.as_mut())
            .ok_or(DebugError::Unavailable)?;
        let storage = mutation::peek_storage(&self.system, search.space())?;
        search.refine(refinement, cut, storage)
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.admit_debug()?;
        self.debugger
            .as_ref()
            .and_then(|debugger| debugger.mutation.search.as_ref())
            .ok_or(DebugError::Unavailable)?
            .page(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if let Some(debugger) = &mut self.debugger {
            debugger.mutation.search = None;
        }
        Ok(())
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.edit_debug_ram(space, address, bytes, MutationOrigin::UserEdit)
    }

    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        if lanes != 1 {
            return Err(DebugError::InvalidTarget);
        }
        let byte = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)?;
        self.write_bytes(space, address, &[byte], at)
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        let cut = self.cut();
        if at.domain != cut.domain || at.edge > cut.edge {
            return Err(DebugError::InvalidTarget);
        }
        if at.edge < cut.edge {
            return Err(DebugError::Refused);
        }
        if space != BUS {
            return self.edit_debug_ram(space, address, bytes, MutationOrigin::GdbWrite);
        }
        let start = u16::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        if bytes.len() > crate::debug::mutation::MAX_SINGLE_TXN_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        if bytes.is_empty() {
            return Ok(());
        }
        let location = self
            .system
            .a7800_debug_write_location(start)
            .ok_or(DebugError::Refused)?;
        for index in 1..bytes.len() {
            let at = address
                .checked_add(index as u64)
                .and_then(|at| u16::try_from(at).ok())
                .ok_or(DebugError::InvalidTarget)?;
            let next = self
                .system
                .a7800_debug_write_location(at)
                .ok_or(DebugError::Refused)?;
            if next.region != location.region || next.offset != location.offset + index {
                return Err(DebugError::Refused);
            }
        }
        let space = match location.region {
            top_host_api::A7800MemoryRegion::ConsoleRam => mutation::BASE_RAM,
            top_host_api::A7800MemoryRegion::RiotRam => mutation::RIOT_RAM,
            top_host_api::A7800MemoryRegion::CartridgeRam => mutation::CART_RAM,
            top_host_api::A7800MemoryRegion::HscSram => mutation::HSC_SRAM,
            _ => return Err(DebugError::Refused),
        };
        self.edit_debug_ram(
            space,
            location.offset as u64,
            bytes,
            MutationOrigin::GdbWrite,
        )
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        self.poke_debug_registers(pokes)
    }

    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        self.undo_redo_debug(true)
    }

    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        self.undo_redo_debug(false)
    }

    fn mutation_transcript(&self) -> Option<TranscriptView> {
        self.debug_transcript()
    }

    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.freeze_debug_ram(space, address, len)
    }

    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        self.unfreeze_debug_ram(id)
    }

    fn freezes(&self) -> Vec<FreezeEntry> {
        self.debugger
            .as_ref()
            .map_or_else(Vec::new, |debugger| debugger.mutation.freezes.clone())
    }

    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        if let Some(debugger) = &mut self.debugger {
            debugger.clear_freezes();
        }
        Ok(())
    }

    fn disassemble(
        &self,
        master: SourceId,
        pc: u32,
        bytes: &[u8],
    ) -> Option<alloc::string::String> {
        (master == SALLY).then_some(())?;
        mos6502::decode(u16::try_from(pc).ok()?, bytes).map(|row| row.marked_text())
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        self.admit_debug()?;
        if master != SALLY {
            return Err(DebugError::InvalidTarget);
        }
        self.opcode_location()
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        self.admit_debug()?;
        if master != SALLY {
            return Err(DebugError::InvalidTarget);
        }
        let pc = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
        Ok(self.opcode_listing(pc, rows))
    }

    fn symbol_at(&self, master: SourceId, pc: u32, bank: Option<u16>) -> Option<(String, u32)> {
        self.admit_debug().ok()?;
        if master != SALLY {
            return None;
        }
        let pc = u16::try_from(pc).ok()?;
        let image = match bank {
            None => symbols::image_at(&self.system, pc),
            Some(bank) => {
                let event = symbols::capture(self)?
                    .events()
                    .iter()
                    .rev()
                    .find(|event| {
                        matches!(
                            event.0,
                            BoardEvent::CpuIssue { proposal, selected_bank: Some(selected), .. }
                                if proposal.logical_address == pc && u16::from(selected) == bank
                        )
                    })?;
                symbols::opcode(event.0)?.1
            }
        };
        self.name_at(pc, image)
    }

    fn source_view(
        &self,
        master: SourceId,
        pc: Option<u32>,
        interleaved: bool,
    ) -> Option<SourceView> {
        self.admit_debug().ok()?;
        (master == SALLY).then_some(())?;
        self.source_excerpt(pc, interleaved)
    }

    fn supports_labels(&self, master: SourceId) -> bool {
        master == SALLY
            && self
                .debug_symbols()
                .is_some_and(|symbols| !symbols.is_empty())
    }

    fn break_at_label(&mut self, name: &str) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        let place = self
            .debug_symbols()
            .and_then(|symbols| symbols.lookup(name))
            .ok_or(DebugError::InvalidTarget)?;
        let pc = u32::from(place.address);
        self.install_rule(RuleCapture {
            original: Rule {
                source: SALLY,
                selector: RuleSelector::Instruction { pc },
            },
            matches: opcode_break(pc, place.image)?,
            condition: None,
            status: RuleStatus::default(),
        })
    }

    fn a7800_memory_edit_space(
        &self,
        region: top_host_api::A7800MemoryRegion,
    ) -> Option<AddressSpace> {
        self.admit_debug().ok()?;
        let space = mutation::region_space(region)?;
        self.memory_len(space)?;
        Some(space)
    }

    fn a7800_physical_writer(
        &self,
        address: top_host_api::A7800MemoryAddress,
    ) -> Option<LastWriter> {
        let trace = super::memory::capture(self.a7800()?)?;
        super::memory::physical_writer(
            trace,
            self.cut(),
            top_core::a7800::MemoryLocation {
                region: address.region,
                offset: address.offset,
            },
        )
    }

    fn a7800_memory_trace(
        &self,
    ) -> Option<top_host_api::A7800MemoryEvidence<top_host_api::A7800MemoryTransfer>> {
        super::memory::trace(self.a7800()?)
    }

    fn a7800_memory_cdl(&self) -> Option<(top_host_api::A7800Cdl, usize)> {
        super::memory::cdl(self.a7800()?)
    }

    fn a7800_disassembly_export(&self) -> Result<top_host_api::A7800DisassemblyExport, DebugError> {
        super::disassembly::export(self)
    }

    fn a7800_memory_profile(
        &self,
    ) -> Option<
        top_host_api::A7800MemoryEvidence<(
            top_host_api::A7800ProfilePc,
            top_host_api::A7800ProfileRow,
        )>,
    > {
        let trace = super::memory::capture(self.a7800()?)?;
        let mut rows: Vec<_> = super::memory::profile(trace).into_iter().collect();
        rows.sort_by_key(|(pc, row)| (core::cmp::Reverse(row.ticks), *pc));
        Some(top_host_api::A7800MemoryEvidence {
            rows,
            dropped: trace.dropped(),
        })
    }

    fn a7800_opcode_fetches(&self) -> Vec<(u16, Option<usize>)> {
        self.a7800()
            .and_then(symbols::capture)
            .map_or_else(Vec::new, |capture| {
                capture
                    .events()
                    .iter()
                    .rev()
                    .take(32)
                    .filter_map(|event| event.place())
                    .collect()
            })
    }

    fn last_writer(&self, space: AddressSpace, address: u64) -> Result<LastWriter, DebugError> {
        self.admit_debug()?;
        if space != BUS {
            return Err(DebugError::InvalidTarget);
        }
        let address = u16::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let trace = super::memory::capture(self).ok_or(DebugError::Unavailable)?;
        super::memory::last_writer(
            trace,
            self.cut(),
            self.system.a7800_debug_write_location(address),
            address,
        )
    }
}
