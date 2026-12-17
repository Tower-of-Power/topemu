// SPDX-License-Identifier: MPL-2.0
//! Host debugger facet for the Neo Geo family.
//!
//! The family shares one 68000 main CPU and one Z80 sound CPU, so the facet is
//! written once and each board plugs in through [`NeoBoard`]. The Neo Geo CD
//! (`System<Ngcd>`) is the first board. The cartridge board (`System<NeoGeo>`)
//! implements the same trait when it exists, and inherits the rules, steps,
//! read views and gate below without a second copy.
//!
//! # Catalog
//!
//! - **Sources.** [`NEO_M68K`] and [`NEO_Z80`] reuse the Mega Drive numbers, so
//!   the desktop's per-CPU views (listing, trace, CDL tags) read them as the
//!   same CPU families. Bus master 0 is the 68000 and master 1 the Z80 on every
//!   board of the family.
//! - **CPU maps.** [`NEO_M68K_SPACE`] is the 24-bit 68000 map and
//!   [`NEO_Z80_SPACE`] the 16-bit Z80 map. A peek decodes storage only. Device
//!   ports answer [`DebugError::Unavailable`] instead of a value, so a peek
//!   never strobes a latch that a bus read would.
//! - **Storage.** Each board lists its physical blocks after the two maps
//!   ([`NeoBoard::STORAGE`]): the per-board memory spaces of plan T-NEO-DBG0.
//!
//! # Rules and steps (T-NEO-DBG0)
//!
//! - An instruction rule names a source and a PC. The 68000 PC is compared
//!   in 24 bits and the Z80 PC in 16 bits. A rule stops at the instruction's
//!   decode, before it executes.
//! - `StepUnit::Instruction` runs one instruction of the named CPU, or stops at
//!   a handler entry that comes first. The other CPU keeps running in
//!   lockstep.
//! - `StepUnit::Field` runs to the end of the current field and reports
//!   `FieldEnd` from [`NEO_VIDEO`]. It needs no stoppable run: the session
//!   already stops at every field end.
//! - A stop on a field's last edge still finishes that field (picture, PCM,
//!   card confirmation) and is reported with `field_finalized`.
//! - Access rules, step over/out, run-to and call history are T-NEO-DBG1. They
//!   answer [`DebugError::Unsupported`] here, never a partial behaviour.
//!
//! # Session gate (plan D10, ADR-0005)
//!
//! An active integrity claim closes the gate: the probe is withheld from the
//! host, every operation answers [`DebugError::Refused`], and entering a claim
//! drops every rule and step. Probes, GDB, mutation, cheats and sound-command
//! injection of later cuts go through [`NeoDebugger::admit`] as well.
//!
//! # Determinism
//!
//! While nothing is armed, the session runs the ordinary play path, so the
//! baselines and the identity witness see no debugger. An armed run uses the
//! core's stoppable run (ADR-0013 §§2–3), which retains only the prefix up to
//! the stop. Its PCM is published once, for that prefix.

use alloc::{collections::BTreeMap, vec::Vec};
use top_core::{
    Flow, Inspect, M68kRegisters, Observer, ProbeEvent, Rewind, RuleMatch, StopRequest, StopSite,
    TableKind, Z80Registers,
};
use top_host_api::{
    AddressSpace, DebugCpu, DebugError, DebugStop, ListingLine, Location, Register, Rule, RuleId,
    RuleSelector, SourceId, StepUnit, StopDetail, StopReason,
};
use top_probe::listing::{self, Cpu};

use super::{decode_location, m68k_registers, z80_registers};

/// The 68000 main CPU. Same number as on the Mega Drive.
pub const NEO_M68K: SourceId = super::M68K;
/// The Z80 sound CPU. Same number as on the Mega Drive.
pub const NEO_Z80: SourceId = super::Z80;
/// The 68000's 24-bit logical map.
pub const NEO_M68K_SPACE: AddressSpace = super::M68K_SPACE;
/// The Z80's 16-bit logical map.
pub const NEO_Z80_SPACE: AddressSpace = super::Z80_SPACE;

const M68K_MASK: u32 = 0xff_ffff;
const Z80_MASK: u32 = 0xffff;
/// The video timing source that reports field ends (the LSPC).
pub const NEO_VIDEO: SourceId = super::VDP;
const SOURCES: [(SourceId, &str); 3] = [(NEO_VIDEO, "LSPC"), (NEO_M68K, "68000"), (NEO_Z80, "Z80")];

/// A CPU of the family.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NeoCpu {
    M68k,
    Z80,
}

impl NeoCpu {
    const fn source(self) -> SourceId {
        match self {
            Self::M68k => NEO_M68K,
            Self::Z80 => NEO_Z80,
        }
    }

    fn from_source(source: SourceId) -> Result<Self, DebugError> {
        match source {
            NEO_M68K => Ok(Self::M68k),
            NEO_Z80 => Ok(Self::Z80),
            _ => Err(DebugError::InvalidTarget),
        }
    }

    /// Bus master 0 is the 68000 and master 1 the Z80 on every family board.
    const fn from_master(master: u8) -> Option<Self> {
        match master {
            0 => Some(Self::M68k),
            1 => Some(Self::Z80),
            _ => None,
        }
    }

    const fn mask(self) -> u32 {
        match self {
            Self::M68k => M68K_MASK,
            Self::Z80 => Z80_MASK,
        }
    }

    const fn listing(self) -> Cpu {
        match self {
            Self::M68k => Cpu::M68k,
            Self::Z80 => Cpu::Z80,
        }
    }
}

/// The board side of the family debugger: read views at an exclusive cut.
///
/// Running stays with the session, which owns the recovery slots and the
/// output path. A board provides storage and the two CPUs' architectural state.
pub trait NeoBoard {
    /// Every address space of this board: the two CPU maps first, then its
    /// physical storage blocks.
    const SPACES: &'static [(AddressSpace, &'static str)];
    /// Lowest address of each CPU's work RAM, for the memory view's first page.
    const RAM_START: [u32; 2];

    /// One physical storage block, or `None` for a space that is not storage.
    fn storage(&self, space: AddressSpace) -> Option<&[u8]>;
    /// One 68000 byte without side effects, or `None` for a device port.
    fn main_byte(&self, address: u32) -> Option<u8>;
    /// One Z80 memory byte without side effects, or `None` for a device port.
    fn sound_byte(&self, address: u16) -> Option<u8>;
    fn main_registers(&self) -> M68kRegisters;
    /// The current or pending 68000 instruction at a debugger cut.
    fn main_pc(&self) -> u32;
    fn sound_registers(&self) -> Z80Registers;
    /// The instruction at the cut, or `None` while the CPU is between
    /// instructions with nothing owed.
    fn location_pc(&self, cpu: NeoCpu) -> Option<u32>;
}

/// The board-independent DBG0 rule set: instruction rules and one step.
#[derive(Default)]
pub(crate) struct NeoObserver {
    rules: BTreeMap<RuleId, Rule>,
    step: Option<(RuleId, StepUnit)>,
}

impl Observer for NeoObserver {
    type Reason = Vec<RuleMatch<StopDetail>>;
    const ENABLED: bool = true;

    fn event(&mut self, _: u8, _: &top_core::Event) {}
    fn apply(&mut self, _: u16, _: &top_core::Apply) {}

    fn probe(&mut self, event: &ProbeEvent, _: bool) -> Flow<Self::Reason> {
        let mut matches = Vec::new();
        match *event {
            ProbeEvent::Insn { master, pc, .. } => {
                let Some(cpu) = NeoCpu::from_master(master) else {
                    return Flow::Continue;
                };
                let pc = pc & cpu.mask();
                for (&rule_id, rule) in &self.rules {
                    if rule.source == cpu.source()
                        && rule.selector == (RuleSelector::Instruction { pc })
                    {
                        matches.push(RuleMatch {
                            rule_id,
                            reason: StopDetail::Instruction { pc },
                        });
                    }
                }
            }
            ProbeEvent::InsnEnd { master, .. } | ProbeEvent::HandlerEntry { master, .. } => {
                if let Some((rule_id, unit @ StepUnit::Instruction { master: source })) = self.step
                    && NeoCpu::from_master(master).is_some_and(|cpu| cpu.source() == source)
                {
                    let reason = match *event {
                        // The core adds the accepted edge when projecting the handler receipt.
                        ProbeEvent::HandlerEntry { pc, .. } => StopDetail::HandlerEntry {
                            pc,
                            accepted_at: None,
                        },
                        _ => StopDetail::Step(unit),
                    };
                    matches.push(RuleMatch { rule_id, reason });
                }
            }
            _ => {}
        }
        if matches.is_empty() {
            Flow::Continue
        } else {
            Flow::Stop(matches)
        }
    }
}

impl Rewind for NeoObserver {
    type Mark = ();
    fn mark(&mut self) {}
    fn rewind(&mut self, (): &()) {}
}

/// Rules, step and admission shared by every family board.
pub(crate) struct NeoDebugger {
    pub(crate) exec: Inspect<NeoObserver>,
    next_id: RuleId,
}

impl Default for NeoDebugger {
    fn default() -> Self {
        Self {
            exec: Inspect::trace(NeoObserver::default(), TableKind::Fast),
            next_id: 1,
        }
    }
}

impl NeoDebugger {
    /// The D10 session gate: an active integrity claim refuses the debugger.
    pub(crate) const fn admit(claimed: bool) -> Result<(), DebugError> {
        if claimed {
            Err(DebugError::Refused)
        } else {
            Ok(())
        }
    }

    /// Whether the next run must take the stoppable path. A field step does
    /// not: the session stops at the field end it runs to anyway.
    pub(crate) fn armed(&self) -> bool {
        matches!(self.exec.obs.step, Some((_, StepUnit::Instruction { .. })))
            || !self.exec.obs.rules.is_empty()
    }

    /// Whether a step is still armed after a stop.
    pub(crate) const fn step_pending(&self) -> bool {
        self.exec.obs.step.is_some()
    }

    /// Complete an armed field step at the field end the session reached.
    pub(crate) fn take_field_step(&mut self) -> Option<RuleId> {
        let (id, StepUnit::Field) = self.exec.obs.step? else {
            return None;
        };
        self.cancel_step();
        Some(id)
    }

    /// A load or rewind replaced the timeline: forget history and the step.
    pub(crate) fn loaded(&mut self) {
        self.exec.invalidate_history();
        self.cancel_step();
    }

    /// Drop every rule and step, for an integrity claim.
    pub(crate) fn reset(&mut self) {
        self.loaded();
        let ids: Vec<_> = self.exec.obs.rules.keys().copied().collect();
        for id in ids {
            self.exec.obs.rules.remove(&id);
            self.exec.invalidate_rule(id);
        }
    }

    fn allocate(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }

    fn cancel_step(&mut self) {
        if let Some((id, _)) = self.exec.obs.step.take() {
            self.exec.invalidate_rule(id);
        }
    }

    pub(crate) fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.exec
            .obs
            .rules
            .iter()
            .map(|(&id, rule)| (id, rule.clone()))
            .collect()
    }

    pub(crate) fn install(
        &mut self,
        rule: Rule,
        old: Option<RuleId>,
    ) -> Result<RuleId, DebugError> {
        let RuleSelector::Instruction { pc } = rule.selector else {
            return Err(DebugError::Unsupported);
        };
        if pc > NeoCpu::from_source(rule.source)?.mask() {
            return Err(DebugError::InvalidTarget);
        }
        if old.is_some_and(|id| !self.exec.obs.rules.contains_key(&id)) {
            return Err(DebugError::UnknownRule);
        }
        let id = self.allocate()?;
        if let Some(old) = old {
            self.exec.obs.rules.remove(&old);
            self.exec.invalidate_rule(old);
        }
        self.exec.obs.rules.insert(id, rule);
        Ok(id)
    }

    pub(crate) fn clear(&mut self, id: RuleId) -> Result<(), DebugError> {
        if self.exec.obs.step.is_some_and(|(step, _)| step == id) {
            self.cancel_step();
        } else {
            self.exec
                .obs
                .rules
                .remove(&id)
                .ok_or(DebugError::UnknownRule)?;
            self.exec.invalidate_rule(id);
        }
        Ok(())
    }

    pub(crate) fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        match unit {
            StepUnit::Instruction { master } => {
                NeoCpu::from_source(master)?;
            }
            StepUnit::Field => {}
            _ => return Err(DebugError::Unsupported),
        }
        let id = self.allocate()?;
        self.cancel_step();
        self.exec.obs.step = Some((id, unit));
        Ok(id)
    }

    /// Turn the core's retained stops into host stops at `reason.cut`.
    pub(crate) fn project<B: NeoBoard>(
        &mut self,
        board: &B,
        hits: Vec<StopRequest<StopDetail>>,
        reason: &mut StopReason,
    ) {
        self.exec.resume.replace(&hits);
        for hit in hits {
            if self.exec.obs.step.is_some_and(|(id, _)| id == hit.rule_id) {
                self.cancel_step();
            }
            let cpu = match hit.source {
                top_core::SourceId::Master(master) => NeoCpu::from_master(master),
                _ => None,
            };
            let detail = match hit.site {
                StopSite::HandlerEntry {
                    pc, accepted_at, ..
                } => StopDetail::HandlerEntry { pc, accepted_at },
                _ => hit.reason,
            };
            let pc = match detail {
                StopDetail::Instruction { pc } | StopDetail::HandlerEntry { pc, .. } => Some(pc),
                _ => cpu.and_then(|cpu| board.location_pc(cpu)),
            };
            reason.stops.push(DebugStop {
                source: cpu.map_or(SourceId(u32::MAX), NeoCpu::source),
                at: hit.at,
                occurrence: hit.occurrence,
                rule_id: hit.rule_id,
                pending: hit.pending,
                detail,
                location: cpu.zip(pc).map(|(cpu, pc)| location(board, cpu, pc)),
                activity: None,
            });
        }
        reason.step_pending = self.exec.obs.step.is_some();
    }
}

/// The stop of a field step, reported by the board's video source.
pub(crate) fn field_end(rule_id: RuleId, at: top_host_api::Time) -> DebugStop {
    // `NEO_VIDEO` is the Mega Drive's video source number, as `field_stop` reports.
    super::field_stop(rule_id, at)
}

/// The DBG0 CPU catalog of a family board.
pub(crate) const fn cpus<B: NeoBoard>() -> [DebugCpu; 2] {
    [
        DebugCpu {
            source: NEO_M68K,
            name: "68000",
            address_digits: 6,
            space: NEO_M68K_SPACE,
            ram_start: B::RAM_START[0],
        },
        DebugCpu {
            source: NEO_Z80,
            name: "Z80",
            address_digits: 4,
            space: NEO_Z80_SPACE,
            ram_start: B::RAM_START[1],
        },
    ]
}

pub(crate) const fn sources() -> &'static [(SourceId, &'static str)] {
    &SOURCES
}

fn byte<B: NeoBoard>(board: &B, cpu: NeoCpu, address: u32) -> Option<u8> {
    match cpu {
        NeoCpu::M68k => board.main_byte(address & M68K_MASK),
        NeoCpu::Z80 => board.sound_byte(u16::try_from(address & Z80_MASK).ok()?),
    }
}

fn location<B: NeoBoard>(board: &B, cpu: NeoCpu, pc: u32) -> Location {
    decode_location(cpu.listing(), pc, |address| byte(board, cpu, address))
}

pub(crate) fn memory_len<B: NeoBoard>(board: &B, space: AddressSpace) -> Option<u64> {
    match space {
        NEO_M68K_SPACE => Some(u64::from(M68K_MASK) + 1),
        NEO_Z80_SPACE => Some(u64::from(Z80_MASK) + 1),
        _ => Some(board.storage(space)?.len() as u64),
    }
}

pub(crate) fn peek<B: NeoBoard>(
    board: &B,
    space: AddressSpace,
    address: u64,
    out: &mut [u8],
) -> Result<(), DebugError> {
    let cpu = match space {
        NEO_M68K_SPACE => NeoCpu::M68k,
        NEO_Z80_SPACE => NeoCpu::Z80,
        _ => {
            let bytes = board.storage(space).ok_or(DebugError::Unsupported)?;
            let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
            let end = start
                .checked_add(out.len())
                .ok_or(DebugError::InvalidTarget)?;
            out.copy_from_slice(bytes.get(start..end).ok_or(DebugError::Unavailable)?);
            return Ok(());
        }
    };
    let end = address
        .checked_add(out.len() as u64)
        .ok_or(DebugError::InvalidTarget)?;
    if end > u64::from(cpu.mask()) + 1 {
        return Err(DebugError::InvalidTarget);
    }
    for (dst, address) in out.iter_mut().zip(address..end) {
        *dst = byte(board, cpu, u32::try_from(address).unwrap()).ok_or(DebugError::Unavailable)?;
    }
    Ok(())
}

pub(crate) fn registers<B: NeoBoard>(
    board: &B,
    master: SourceId,
) -> Result<Vec<Register>, DebugError> {
    Ok(match NeoCpu::from_source(master)? {
        NeoCpu::M68k => m68k_registers(
            board.main_registers(),
            board.location_pc(NeoCpu::M68k).map(|_| board.main_pc()),
        ),
        NeoCpu::Z80 => z80_registers(board.sound_registers()),
    })
}

pub(crate) fn current_location<B: NeoBoard>(
    board: &B,
    master: SourceId,
) -> Result<Location, DebugError> {
    let cpu = NeoCpu::from_source(master)?;
    let pc = board.location_pc(cpu).ok_or(DebugError::Unavailable)?;
    Ok(location(board, cpu, pc))
}

pub(crate) fn listing_rows<B: NeoBoard>(
    board: &B,
    master: SourceId,
    mut pc: u32,
    rows: usize,
) -> Result<Vec<ListingLine>, DebugError> {
    let cpu = NeoCpu::from_source(master)?;
    if pc > cpu.mask() {
        return Err(DebugError::InvalidTarget);
    }
    let mut lines = Vec::new();
    for _ in 0..rows {
        let location = location(board, cpu, pc);
        // Every 68000 word and every Z80 opcode decodes. A failure means a
        // port ends the storage, or a Z80 prefix train never reaches an opcode.
        let Some(row) = listing::decode(cpu.listing(), pc, &location.bytes) else {
            break;
        };
        let text = row.instruction;
        let next = location
            .pc
            .wrapping_add(u32::try_from(location.bytes.len()).unwrap())
            & cpu.mask();
        lines.push(ListingLine {
            pc: location.pc,
            bytes: location.bytes,
            label: None,
            text,
            target: None,
        });
        pc = next;
    }
    Ok(lines)
}
