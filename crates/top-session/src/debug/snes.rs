// SPDX-License-Identifier: MPL-2.0
//! Native SNES bring-up debugger. The full audiovisual session is a later cut.

use alloc::{
    collections::BTreeMap,
    string::{String, ToString},
    vec::Vec,
};
use top_core::{
    Flow, Observer, ProbeEvent, Rewind, System, Time,
    snes::{
        BusBeat, DebugRequest, DebugStop as CoreStop, DmaChannel, Memory, Resume, Snes,
        StopOutcome, logical_access,
    },
};
use top_host_api::{
    AccessKind, AccessPhase, AccessSpace, AddressSpace, BeamPosition, DebugCpu, DebugError,
    DebugStop, LastWriter, ListingLine, Location, Probe, Register, Rule, RuleAction, RuleId,
    RuleSelector, SourceId, StepUnit, StopDetail, StopReason,
    snes::{CPU, LOGICAL, ROM, SRAM, WRAM},
};
use top_probe::snes::{BusObserver, decode, matches_access};

use super::access_observer::SharedObserver;

#[derive(Clone, Copy)]
enum Step {
    Instruction,
    At(u32),
}

pub struct SnesDebugSession {
    system: System<Snes>,
    rules: BTreeMap<RuleId, Rule>,
    step: Option<(RuleId, Step)>,
    resume: Option<Resume>,
    next_id: RuleId,
}

impl SnesDebugSession {
    #[must_use]
    pub fn new(system: System<Snes>) -> Self {
        Self {
            system,
            rules: BTreeMap::new(),
            step: None,
            resume: None,
            next_id: 1,
        }
    }

    #[must_use]
    pub fn system(&self) -> &System<Snes> {
        &self.system
    }

    #[must_use]
    pub fn into_system(self) -> System<Snes> {
        self.system
    }

    /// Run the native probe to an exact master or resonator cut. A stop
    /// uses the shared host debugger wire types.
    ///
    /// # Errors
    /// Refuses a foreign or backward target or an unavailable continuation.
    pub fn run_until(&mut self, target: Time) -> Result<Option<StopReason>, DebugError> {
        self.run(target, None)
    }

    /// Run with a physical bus tap carrying PPU writes and DMA channel state.
    ///
    /// # Errors
    /// Refuses a foreign or backward target or an unavailable continuation.
    pub fn run_until_observed(
        &mut self,
        target: Time,
        strobe: &mut dyn FnMut(BusBeat),
    ) -> Result<Option<StopReason>, DebugError> {
        self.run(target, Some(strobe))
    }

    #[must_use]
    pub fn dma_channel(&self, channel: usize) -> Option<DmaChannel> {
        self.system.snes_dma_channel(channel)
    }

    fn run(
        &mut self,
        target: Time,
        strobe: Option<&mut dyn FnMut(BusBeat)>,
    ) -> Result<Option<StopReason>, DebugError> {
        let mut pcs: Vec<_> = self
            .rules
            .values()
            .filter_map(|rule| match &rule.selector {
                RuleSelector::Instruction { pc } => Some(*pc),
                _ => None,
            })
            .collect();
        if let Some((_, Step::At(pc))) = self.step {
            pcs.push(pc);
        }
        let mut watches = Watches(&self.rules);
        let mut debugger = SharedObserver::new(&mut watches);
        let request = DebugRequest {
            pcs: &pcs,
            step: self
                .step
                .is_some_and(|(_, step)| matches!(step, Step::Instruction)),
            resume: self.resume,
            ..DebugRequest::default()
        };
        let outcome = if let Some(strobe) = strobe {
            self.system.run_snes(
                target,
                request,
                &mut BusObserver {
                    debugger: &mut debugger,
                    strobe,
                },
            )
        } else {
            self.system.run_snes(target, request, &mut debugger)
        };
        match outcome {
            StopOutcome::Stopped(stop) => {
                self.resume = stop.resume;
                let report = self.stop_report(target, stop);
                if self.step.is_some_and(|(_, step)| match step {
                    Step::Instruction => stop.reasons.instruction_retired.is_some(),
                    Step::At(pc) => stop.reasons.pc == Some(pc),
                }) {
                    self.step = None;
                }
                Ok(Some(report))
            }
            StopOutcome::Reached(_) => {
                self.resume = None;
                Ok(None)
            }
            StopOutcome::InvalidTarget => Err(DebugError::InvalidTarget),
            StopOutcome::InvalidResume | StopOutcome::StateError(_) => Err(DebugError::Unavailable),
        }
    }

    fn stop_report(&self, field_target: Time, stop: CoreStop) -> StopReason {
        let mut stops = Vec::new();
        let location = self.location(CPU).ok();
        let mut add = |rule_id, at, pending, detail| {
            stops.push(DebugStop {
                source: CPU,
                at,
                occurrence: 0,
                rule_id,
                pending,
                detail,
                location: location.clone(),
                activity: None,
            });
        };
        if let Some(beat) = stop.reasons.access
            && let Some(event) = logical_access(beat)
        {
            for (&id, rule) in &self.rules {
                if watch_matches(rule, &event) {
                    let kind = if beat.write {
                        AccessKind::Write
                    } else {
                        AccessKind::Read
                    };
                    add(
                        id,
                        beat.at,
                        false,
                        StopDetail::Access {
                            space: AccessSpace::Architectural(LOGICAL),
                            address: u64::from(beat.address),
                            kind,
                            lanes: 1,
                            phase: AccessPhase::Post,
                            value: Some(u64::from(beat.data)),
                            status: None,
                        },
                    );
                }
            }
        }
        if let Some(pc) = stop.reasons.pc {
            for (&id, rule) in &self.rules {
                if matches!(rule.selector, RuleSelector::Instruction { pc: address } if address == pc)
                {
                    add(id, stop.cut, true, StopDetail::Instruction { pc });
                }
            }
            if let Some((id, Step::At(target))) = self.step
                && pc == target
            {
                add(
                    id,
                    stop.cut,
                    true,
                    StopDetail::Step(StepUnit::RunTo { master: CPU, pc }),
                );
            }
        }
        if let Some(at) = stop.reasons.instruction_retired
            && let Some((id, Step::Instruction)) = self.step
        {
            add(
                id,
                at,
                false,
                StopDetail::Step(StepUnit::Instruction { master: CPU }),
            );
        }
        let step_pending = self
            .step
            .is_some_and(|(id, _)| stops.iter().all(|hit| hit.rule_id != id));
        StopReason {
            cut: stop.cut,
            stops,
            device_errors: Vec::new(),
            step_pending,
            field_target,
            field_finalized: false,
        }
    }

    fn allocate(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }
}

struct Watches<'a>(&'a BTreeMap<RuleId, Rule>);

impl Rewind for Watches<'_> {
    type Mark = ();
    fn mark(&mut self) {}
    fn rewind(&mut self, (): &()) {}
}

impl Observer for Watches<'_> {
    type Reason = Vec<top_core::RuleMatch<top_probe::MdDebugReason>>;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &top_core::Event) {}
    fn apply(&mut self, _: u16, _: &top_core::Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        let matches: Vec<_> = self
            .0
            .iter()
            .filter(|(_, rule)| watch_matches(rule, event))
            .map(|(&rule_id, _)| top_core::RuleMatch {
                rule_id,
                reason: top_probe::MdDebugReason::Access { lanes: 1 },
            })
            .collect();
        if matches.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(matches)
        }
    }
}

fn watch_matches(rule: &Rule, event: &ProbeEvent) -> bool {
    if let RuleSelector::Access {
        addresses,
        kind,
        value,
        ..
    } = &rule.selector
    {
        matches_access(event, addresses, *kind == AccessKind::Write, *value)
    } else {
        false
    }
}

fn memory(space: AddressSpace) -> Option<Memory> {
    match space {
        WRAM => Some(Memory::Wram),
        SRAM => Some(Memory::Sram),
        ROM => Some(Memory::Rom),
        _ => None,
    }
}

impl Probe for SnesDebugSession {
    fn cpus(&self) -> &[DebugCpu] {
        const CPUS: [DebugCpu; 1] = [DebugCpu {
            source: CPU,
            name: "S-CPU",
            address_digits: 6,
            space: LOGICAL,
            ram_start: 0x7e_0000,
        }];
        &CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(CPU, "S-CPU")]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[
            (LOGICAL, "S-CPU"),
            (WRAM, "WRAM"),
            (SRAM, "SRAM"),
            (ROM, "ROM"),
        ]
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        Vec::new()
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        u64::try_from(self.system.snes_memory(memory(space)?).len()).ok()
    }

    fn beam(&self) -> Option<BeamPosition> {
        let beam = self.system.snes_beam();
        Some(BeamPosition {
            frame: beam.frame,
            line: beam.v,
            clock: beam.master_clock,
            held: false,
        })
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        if master != CPU {
            return Err(DebugError::InvalidTarget);
        }
        let pc = self.system.snes_pc();
        let row = decode(&self.system, pc).ok_or(DebugError::Unavailable)?;
        Ok(Location {
            pc,
            bytes: row.bytes,
            complete: true,
            label: None,
        })
    }

    fn listing(
        &self,
        master: SourceId,
        mut pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        if master != CPU || rows > 4096 {
            return Err(DebugError::InvalidTarget);
        }
        (0..rows)
            .map(|_| {
                let row = decode(&self.system, pc).ok_or(DebugError::InvalidTarget)?;
                pc = row.next;
                Ok(ListingLine {
                    pc: row.pc,
                    bytes: row.bytes,
                    label: None,
                    text: row.text,
                    target: None,
                })
            })
            .collect()
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        (master == CPU).then_some(())?;
        self.system
            .snes_disassemble_bytes(pc, bytes)
            .map(|op| op.to_string())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        if master != CPU {
            return Err(DebugError::InvalidTarget);
        }
        let reg = self.system.snes_registers();
        let beam = self.system.snes_beam();
        Ok([
            ("PC", u64::from(reg.k) << 16 | u64::from(reg.pc), 24),
            ("A", reg.a.into(), 16),
            ("X", reg.x.into(), 16),
            ("Y", reg.y.into(), 16),
            ("S", reg.s.into(), 16),
            ("D", reg.d.into(), 16),
            ("DBR", reg.dbr.into(), 8),
            ("P", reg.p.into(), 8),
            ("E", reg.e.into(), 1),
            ("M", u64::from(reg.p & 0x20 != 0), 1),
            ("XF", u64::from(reg.p & 0x10 != 0), 1),
            ("V", beam.v.into(), 9),
            ("H", beam.h.into(), 9),
        ]
        .into_iter()
        .map(|(name, value, bits)| Register { name, value, bits })
        .collect())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let address = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let end = address
            .checked_add(out.len())
            .ok_or(DebugError::InvalidTarget)?;
        if let Some(region) = memory(space) {
            let bytes = self
                .system
                .snes_memory(region)
                .get(address..end)
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(bytes);
        } else if space == LOGICAL && end <= 0x100_0000 {
            let start = u32::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            for (addr, byte) in (start..).zip(out) {
                *byte = self
                    .system
                    .snes_peek(addr)
                    .ok_or(DebugError::InvalidTarget)?;
            }
        } else {
            return Err(DebugError::InvalidTarget);
        }
        Ok(())
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        if rule.source != CPU {
            return Err(DebugError::InvalidTarget);
        }
        match &rule.selector {
            RuleSelector::Instruction { pc } if *pc <= 0xff_ffff => {}
            RuleSelector::Access {
                space: AccessSpace::Architectural(LOGICAL),
                addresses,
                kind,
                lanes: 1,
                phase: AccessPhase::Post,
                value,
                status: None,
                action: RuleAction::Stop,
            } if !addresses.is_empty()
                && *addresses.end() <= 0xff_ffff
                && matches!(kind, AccessKind::Read | AccessKind::Write)
                && value.is_none_or(|value| value <= 0xff) => {}
            _ => return Err(DebugError::Unsupported),
        }
        let id = self.allocate()?;
        self.rules.insert(id, rule);
        Ok(id)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.step.is_some_and(|(step_id, _)| id == step_id) {
            self.step = None;
            self.resume = None;
        } else if self.rules.remove(&id).is_none() {
            return Err(DebugError::UnknownRule);
        }
        Ok(())
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.rules
            .iter()
            .map(|(id, rule)| (*id, rule.clone()))
            .collect()
    }

    fn armed(&self) -> bool {
        self.step.is_some() || !self.rules.is_empty()
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        let step = match unit {
            StepUnit::Instruction { master: CPU } => Step::Instruction,
            StepUnit::RunTo { master: CPU, pc } if pc <= 0xff_ffff => Step::At(pc),
            _ => return Err(DebugError::Unsupported),
        };
        let id = self.allocate()?;
        self.step = Some((id, step));
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        Ok(self.system.cut())
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }
}
