// SPDX-License-Identifier: MPL-2.0
//! The debugger of a PC Engine `HuCard` session: execution breakpoints, instruction
//! steps and the CPU view (ADR-0020, ADR-0013). Full parity is #589.
//!
//! # What it offers
//!
//! - **Execute breakpoints** on a logical PC, as an `Instruction` rule or an
//!   `Access` rule of kind `Execute` on the CPU logical space. A rule names the
//!   logical address only, so it fires in whichever bank is mapped there.
//! - **Steps**: instruction, over (a `JSR` or `BSR` runs to its return address
//!   with the stack no deeper than it was) and run to an address.
//! - **Views**: registers with the eight MPRs, the listing around the PC, and the
//!   CPU logical, CPU physical and work RAM spaces.
//!
//! Writes, watchpoints, traces and the video views are not offered (#589).
//!
//! # Where a stop cuts
//!
//! The core runs through `System<Pce>::run_pce_field_stoppable`, which ends at
//! the VCE's actual field rollover and keeps the exclusive-cut rule of
//! ADR-0013: the stop shows the instruction about to run. The retained prefix of
//! the field (picture and sound) stays in the session, so the continuation
//! completes the same field a run without stops would have produced. A stop that
//! lands on the rollover itself is reported after that field is delivered. With
//! nothing armed the session runs `Play`, as before.
//!
//! # Unknowns
//!
//! The debugger relies on the core's behaviour and adds none.

use alloc::{boxed::Box, collections::BTreeMap, vec, vec::Vec};
use top_core::{
    Apply, Event, Flow, Inspect, Observer, ProbeEvent, Rewind, RuleMatch, RunOutcome as Core,
    StopRequest, System, TableKind,
    pce::{Pce, PceRead},
};
use top_host_api::{
    AccessKind, AccessSpace, AddressSpace, DebugCpu, DebugError, DebugStop, LastWriter,
    ListingLine, Location, Probe, Register, Rule, RuleId, RuleSelector, SourceId, StepUnit,
    StopDetail, StopReason, Time,
};
use top_probe::huc6280;

use super::PceSession;
use crate::system::stopped;

/// The `HuC6280`.
pub const PCE_CPU_SOURCE: SourceId = SourceId(0);
/// The CPU's 16-bit logical space, through the current MPRs.
pub const PCE_LOGICAL_SPACE: AddressSpace = AddressSpace(0);
/// The 21-bit physical space.
pub const PCE_PHYSICAL_SPACE: AddressSpace = AddressSpace(1);
/// The 8 KiB of work RAM.
pub const PCE_WRAM_SPACE: AddressSpace = AddressSpace(2);

/// Physical base of work RAM, bank `$F8`.
const WRAM_BASE: u32 = 0xf8 * 0x2000;
const WRAM_LEN: u64 = 0x2000;
const CPUS: [DebugCpu; 1] = [DebugCpu {
    source: PCE_CPU_SOURCE,
    name: "HuC6280",
    address_digits: 4,
    space: PCE_LOGICAL_SPACE,
    ram_start: 0x2000,
}];
const SOURCES: [(SourceId, &str); 1] = [(PCE_CPU_SOURCE, "HuC6280")];
const ARCADE_RAM: AddressSpace = AddressSpace(18);
const ARCADE_PORTS: AddressSpace = AddressSpace(19);
const BASE_SPACES: usize = 3;
const SPACES: [(AddressSpace, &str); 5] = [
    (PCE_LOGICAL_SPACE, "CPU logical"),
    (PCE_PHYSICAL_SPACE, "CPU physical"),
    (PCE_WRAM_SPACE, "Work RAM"),
    (ARCADE_RAM, top_probe::symbols::pce::ARCADE_RAM),
    (ARCADE_PORTS, top_probe::symbols::pce::ARCADE_PORTS),
];
/// The longest `HuC6280` instruction, a block transfer.
const LONGEST: usize = 7;

#[derive(Clone, Copy)]
struct Step {
    id: RuleId,
    unit: StepUnit,
    /// `None` steps one instruction. `Some` runs to a PC, with the stack at
    /// least as high as `S` when the step is over a call.
    target: Option<(u16, Option<u8>)>,
    /// The edge the step began at; the instruction due there does not end it.
    start: u64,
}

#[derive(Default)]
struct Watch {
    rules: BTreeMap<RuleId, (u16, Rule)>,
    step: Option<Step>,
    /// The instruction the last stop reported. Continuing must not report it
    /// again, even when the core dropped its resume keys.
    reported: Option<u64>,
}

impl Observer for Watch {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;
    const BUS_STREAMS: bool = false;

    fn event(&mut self, _: u8, _: &Event) {}

    fn apply(&mut self, _: u16, _: &Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        let ProbeEvent::Insn { pc, at, .. } = *event else {
            return Flow::Continue;
        };
        if self.reported == Some(at) {
            return Flow::Continue;
        }
        let mut matches: Vec<_> = self
            .rules
            .iter()
            .filter(|(_, (wanted, _))| u32::from(*wanted) == pc)
            .map(|(&rule_id, _)| RuleMatch {
                rule_id,
                reason: StopDetail::Instruction { pc },
            })
            .collect();
        if let Some(step) = self.step
            && at != step.start
            && step
                .target
                .is_none_or(|(wanted, _)| u32::from(wanted) == pc)
        {
            matches.push(RuleMatch {
                rule_id: step.id,
                reason: StopDetail::Step(step.unit),
            });
        }
        if matches.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(matches)
        }
    }
}

/// The observer keeps no history of its own, so a withdrawn pass restores nothing.
impl Rewind for Watch {
    type Mark = ();

    fn mark(&mut self) {}

    fn rewind(&mut self, (): &()) {}
}

pub(super) struct Debugger {
    exec: Inspect<Watch>,
    next_id: RuleId,
}

impl Debugger {
    pub(super) fn new() -> Box<Self> {
        Box::new(Self {
            exec: Inspect::trace(Watch::default(), TableKind::Fast),
            next_id: 1,
        })
    }

    pub(super) fn armed(&self) -> bool {
        !self.exec.obs.rules.is_empty() || self.exec.obs.step.is_some()
    }

    /// The timeline changed under the debugger: a load or a rewind. Rules stay.
    pub(super) fn timeline_changed(&mut self) {
        self.exec.obs.step = None;
        self.exec.obs.reported = None;
    }

    fn allocate(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::Refused)?;
        Ok(id)
    }

    /// The reportable stops of a run. A step over a call that reached its
    /// return address deeper in the stack resumes.
    fn project(
        &mut self,
        system: &System<Pce>,
        hits: Vec<StopRequest<StopDetail>>,
    ) -> Vec<DebugStop> {
        // Every hit is waived on resume, reported or not.
        self.exec.resume.replace(&hits);
        let mut stops = Vec::new();
        for hit in hits {
            self.exec.obs.reported = Some(hit.at.edge);
            if let Some(step) = self.exec.obs.step.filter(|step| step.id == hit.rule_id) {
                if let Some((_, Some(s))) = step.target
                    && system.pce_cpu().registers.s < s
                {
                    continue;
                }
                self.exec.obs.step = None;
            }
            let pc = system.pce_cpu().registers.pc;
            stops.push(DebugStop {
                source: PCE_CPU_SOURCE,
                at: hit.at,
                occurrence: hit.occurrence,
                rule_id: hit.rule_id,
                pending: hit.pending,
                detail: hit.reason,
                location: Some(location(system, pc)),
                activity: None,
            });
        }
        stops
    }
}

const fn read(value: PceRead) -> u8 {
    match value {
        PceRead::Driven(value) | PceRead::OpenBus(value) => value,
    }
}

fn byte(system: &System<Pce>, address: u16) -> u8 {
    read(system.pce_peek_logical(address).value)
}

fn window(system: &System<Pce>, pc: u16) -> [u8; LONGEST] {
    let mut out = [0; LONGEST];
    for (offset, slot) in (0u16..).zip(&mut out) {
        *slot = byte(system, pc.wrapping_add(offset));
    }
    out
}

/// One listing row at `pc`, and its length in bytes.
fn row(system: &System<Pce>, pc: u16) -> (ListingLine, u16) {
    let bytes = window(system, pc);
    let mpr = system.pce_cpu().registers.mpr;
    let (length, text) = huc6280::decode(pc, &bytes, &mpr).map_or_else(
        || (1, alloc::format!(".db ${:02X}", bytes[0])),
        |row| (row.bytes.len(), row.text),
    );
    (
        ListingLine {
            pc: u32::from(pc),
            bytes: bytes[..length].to_vec(),
            label: None,
            text,
            target: None,
        },
        u16::try_from(length).expect("at most seven bytes"),
    )
}

fn location(system: &System<Pce>, pc: u16) -> Location {
    let (line, _) = row(system, pc);
    Location {
        pc: line.pc,
        bytes: line.bytes,
        complete: true,
        label: None,
    }
}

/// The logical PC an execution rule stops at.
fn rule_pc(rule: &Rule) -> Result<u16, DebugError> {
    if rule.source != PCE_CPU_SOURCE {
        return Err(DebugError::InvalidTarget);
    }
    let pc = match &rule.selector {
        RuleSelector::Instruction { pc } => u64::from(*pc),
        RuleSelector::Access {
            space: AccessSpace::Architectural(space),
            addresses,
            kind: AccessKind::Execute,
            value: None,
            ..
        } if *space == PCE_LOGICAL_SPACE && addresses.start() == addresses.end() => {
            *addresses.start()
        }
        _ => return Err(DebugError::Unsupported),
    };
    u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)
}

impl PceSession {
    /// Run the current field to its rollover with the debugger armed.
    /// `predicted` is the rollover expected at the start, for a stop reason.
    /// `Ok` holds the stop that lands on the rollover, if one does.
    ///
    /// # Errors
    /// The stop, when a rule or a step ends the run before the field does.
    // The same boxed pair of slots as `inspect_to`.
    #[allow(clippy::large_stack_arrays)]
    pub(super) fn run_armed(&mut self, predicted: Time) -> Result<Option<StopReason>, StopReason> {
        loop {
            let from = self.cut();
            let Some(mut capture) = self.take_capture() else {
                return Err(stopped(from, predicted));
            };
            let [recovery, endpoint] = self
                .inspection_slots
                .get_or_insert_with(|| Box::new([self.system.slot(), self.system.slot()]))
                .as_mut();
            self.debugger.exec.stopping = true;
            let outcome = self.system.run_pce_field_stoppable(
                &mut self.debugger.exec,
                recovery,
                endpoint,
                &mut capture,
            );
            self.capture = Some(capture);
            let hits = match outcome {
                Core::Reached(_) => return Ok(None),
                Core::Stopped { stops, .. } => stops,
                _ => return Err(stopped(self.cut(), predicted)),
            };
            let cut = self.cut();
            let rolled = cut != from
                && self
                    .system
                    .pce_field_info(cut)
                    .is_some_and(|info| info.start == cut.edge);
            let stops = self.debugger.project(&self.system, hits);
            if !stops.is_empty() {
                let reason = StopReason {
                    stops,
                    step_pending: self.debugger.exec.obs.step.is_some(),
                    ..stopped(cut, predicted)
                };
                return if rolled {
                    Ok(Some(reason))
                } else {
                    Err(reason)
                };
            }
            if rolled {
                return Ok(None);
            }
            if self.pause.take_debug_pause() {
                return Err(stopped(cut, predicted));
            }
        }
    }
}

impl Probe for PceSession {
    fn pce_audio_supported(&self) -> bool {
        true
    }

    fn pce_cd_supported(&self) -> bool {
        self.system.pce_cd_board().is_some()
    }

    fn pce_audio_view(&self) -> Result<top_host_api::PceAudioView, DebugError> {
        Ok(crate::debug::pce_audio_cd::audio(
            &self.system,
            self.psg_muted,
        ))
    }

    fn pce_cd_debug(&self) -> Result<top_host_api::PceCdView, DebugError> {
        crate::debug::pce_audio_cd::cd(&self.system).ok_or(DebugError::Unsupported)
    }

    fn set_pce_psg_mute(&mut self, muted: [bool; 6]) -> Result<(), DebugError> {
        self.psg_muted = muted;
        Ok(())
    }

    fn set_pce_cd_trace(&mut self, enabled: bool) -> Result<(), DebugError> {
        if self.system.pce_trace_cd(enabled) {
            Ok(())
        } else {
            Err(DebugError::Unsupported)
        }
    }

    fn cpus(&self) -> &[DebugCpu] {
        &CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &SOURCES
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        if self.system.pce_arcade().is_some() {
            &SPACES
        } else {
            &SPACES[..BASE_SPACES]
        }
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        match space {
            PCE_LOGICAL_SPACE => Some(0x1_0000),
            PCE_PHYSICAL_SPACE => Some(0x20_0000),
            PCE_WRAM_SPACE => Some(WRAM_LEN),
            ARCADE_RAM => Some(self.system.pce_arcade_ram()?.len() as u64),
            ARCADE_PORTS => self.system.pce_arcade().map(|_| 0x100),
            _ => None,
        }
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        if master != PCE_CPU_SOURCE {
            return Err(DebugError::InvalidTarget);
        }
        Ok(location(&self.system, self.system.pce_cpu().registers.pc))
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        if master != PCE_CPU_SOURCE {
            return Err(DebugError::InvalidTarget);
        }
        let mut pc = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
        let mut out = Vec::with_capacity(rows);
        for _ in 0..rows {
            let (line, length) = row(&self.system, pc);
            out.push(line);
            let Some(next) = pc.checked_add(length) else {
                break;
            };
            pc = next;
        }
        Ok(out)
    }

    fn disassemble(
        &self,
        master: SourceId,
        pc: u32,
        bytes: &[u8],
    ) -> Option<alloc::string::String> {
        if master != PCE_CPU_SOURCE {
            return None;
        }
        let mpr = self.system.pce_cpu().registers.mpr;
        huc6280::decode(u16::try_from(pc).ok()?, bytes, &mpr).map(|row| row.text)
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        if master != PCE_CPU_SOURCE {
            return Err(DebugError::InvalidTarget);
        }
        let registers = self.system.pce_cpu().registers;
        let register = |name, value: u64, bits| Register { name, value, bits };
        let mut out = vec![
            register("A", u64::from(registers.a), 8),
            register("X", u64::from(registers.x), 8),
            register("Y", u64::from(registers.y), 8),
            register("S", u64::from(registers.s), 8),
            register("P", u64::from(registers.p), 8),
            register("PC", u64::from(registers.pc), 16),
        ];
        out.extend(
            [
                "MPR0", "MPR1", "MPR2", "MPR3", "MPR4", "MPR5", "MPR6", "MPR7",
            ]
            .into_iter()
            .zip(registers.mpr)
            .map(|(name, bank)| register(name, u64::from(bank), 8)),
        );
        Ok(out)
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let len = self.memory_len(space).ok_or(DebugError::Unsupported)?;
        let end = address
            .checked_add(out.len() as u64)
            .ok_or(DebugError::InvalidTarget)?;
        if end > len {
            return Err(DebugError::InvalidTarget);
        }
        if space == ARCADE_RAM {
            let ram = self
                .system
                .pce_arcade_ram()
                .ok_or(DebugError::Unsupported)?;
            let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            let end = usize::try_from(end).map_err(|_| DebugError::InvalidTarget)?;
            out.copy_from_slice(&ram[start..end]);
            return Ok(());
        }
        for (offset, slot) in (0u64..).zip(out) {
            let at = u32::try_from(address + offset).map_err(|_| DebugError::InvalidTarget)?;
            if space == ARCADE_PORTS {
                *slot = read(
                    self.system
                        .pce_arcade_port(at)
                        .ok_or(DebugError::InvalidTarget)?,
                );
                continue;
            }
            let peek = match space {
                PCE_LOGICAL_SPACE => self
                    .system
                    .pce_peek_logical(u16::try_from(at).map_err(|_| DebugError::InvalidTarget)?),
                PCE_PHYSICAL_SPACE => self.system.pce_peek_physical(at),
                _ => self.system.pce_peek_physical(WRAM_BASE + at),
            };
            *slot = read(peek.value);
        }
        Ok(())
    }

    fn armed(&self) -> bool {
        self.debugger.armed()
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debugger
            .exec
            .obs
            .rules
            .iter()
            .map(|(&id, (_, rule))| (id, rule.clone()))
            .collect()
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        let pc = rule_pc(&rule)?;
        // The same breakpoint twice is one breakpoint.
        if let Some((&id, _)) = self
            .debugger
            .exec
            .obs
            .rules
            .iter()
            .find(|(_, (_, old))| *old == rule)
        {
            return Ok(id);
        }
        let id = self.debugger.allocate()?;
        self.debugger.exec.obs.rules.insert(id, (pc, rule));
        Ok(id)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        let pc = rule_pc(&rule)?;
        if !self.debugger.exec.obs.rules.contains_key(&id) {
            return Err(DebugError::InvalidTarget);
        }
        let new = self.debugger.allocate()?;
        self.debugger.exec.obs.rules.remove(&id);
        self.debugger.exec.obs.rules.insert(new, (pc, rule));
        Ok(new)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self
            .debugger
            .exec
            .obs
            .step
            .is_some_and(|step| step.id == id)
        {
            self.debugger.exec.obs.step = None;
            return Ok(());
        }
        self.debugger
            .exec
            .obs
            .rules
            .remove(&id)
            .map(|_| ())
            .ok_or(DebugError::InvalidTarget)
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        let registers = self.system.pce_cpu().registers;
        let (master, target) = match unit {
            StepUnit::Instruction { master } => (master, None),
            StepUnit::Over { master } => {
                // Only a call about to run goes to its return. Anywhere else
                // the step is one instruction.
                let call = match byte(&self.system, registers.pc) {
                    0x20 => Some(3),
                    0x44 => Some(2),
                    _ => None,
                };
                (
                    master,
                    call.map(|length| (registers.pc.wrapping_add(length), Some(registers.s))),
                )
            }
            StepUnit::RunTo { master, pc } => {
                let pc = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
                (master, Some((pc, None)))
            }
            _ => return Err(DebugError::Unsupported),
        };
        if master != PCE_CPU_SOURCE {
            return Err(DebugError::InvalidTarget);
        }
        let id = self.debugger.allocate()?;
        let start = self.cut().edge;
        self.debugger.exec.obs.step = Some(Step {
            id,
            unit,
            target,
            start,
        });
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.pause.take_debug_pause();
        self.pause.take_field_pause();
        self.debugger.exec.obs.step = None;
        Ok(self.cut())
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}
