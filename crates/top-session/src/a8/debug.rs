// SPDX-License-Identifier: MPL-2.0
//! Atari XEGS CPU workspace: SALLY's registers, disassembly, steps and
//! breakpoints whose addresses name the storage they mean.
//!
//! # Qualified addresses
//!
//! PORTB and the cartridge put different code at one address. The workspace
//! shows what is mapped, and [`Probe::break_at_label`] takes the address with
//! the storage in front:
//!
//! | Spelling | Stops at the address while it maps |
//! | --- | --- |
//! | `03:A000` | Cartridge bank `$03` |
//! | `CART:A000` | Any cartridge bank |
//! | `OS:C000`, `OS:5000` | The OS ROM, self-test window included |
//! | `BASIC:A000`, `GAME:A000` | That internal ROM |
//! | `RAM:A000` | DRAM |
//! | `A000` | Anything |
//!
//! Each is an ordinary conditional rule. `03:A000` is the PC `$A000` with the
//! condition `bank == 3`, so a rule list shows it and an edit can extend it.
//! A cartridge bank counts in the bank size of its scheme (`top_cart::a8`).
//!
//! # Steps
//!
//! Instruction, over, out, run-to and WSYNC steps match SALLY probes. Line,
//! field and beam steps end at a tick computed from the beam when the step is
//! armed, because ANTIC's raster runs freely. A System Reset during such a step
//! restarts the raster, and the step still ends at its tick.
//!
//! The ANTIC, GTIA and POKEY inspectors are in the `chips` module. The memory views and the PIA are in the `memory` module, and edits in
//! `mutation`.
//!
//! Interrupt selectors are not offered: the board reports an NMI and an `/IRQ`
//! but not their sources.

use alloc::{borrow::ToOwned, boxed::Box, format, string::String, vec::Vec};
use top_core::{
    CycleBacking, Inspect, TableKind, Time,
    a8::{
        Machine,
        debug::{BASIC, CARTRIDGE, GAME, OS},
    },
    a5200::debug_bus::Position,
};
use top_host_api::{
    A8ProbeExt, A5200DisplayListView, A5200DmaView, AddressSpace, BeamPosition, BeamTarget,
    DebugCpu, DebugError, FreezeEntry, GtiaRenderFrame, GtiaRenderOptions, GtiaView, LastWriter,
    ListingLine, Location, MemorySearchPage, MemorySearchRefinement, MemorySearchRequest,
    MemorySearchRevision, MemorySearchSummary, MutationOrigin, PokeyMix, PokeyView, Probe,
    Register, RegisterPoke, Rule, RuleHit, RuleId, RuleOptions, RuleSelector, RuleStatus,
    RuleTrigger, SourceId, StepUnit, TranscriptView,
};
use top_probe::{
    expression::{
        a8::{A8Expression, A8ExpressionContext},
        a5200::ExpressionContext,
    },
    mos6502,
};

use super::{
    A8Operation, A8Session, VideoStandard, memory,
    memory::Writers,
    observe::{A8Observer, RULE},
};
use crate::{
    a5200::rules::{ArmedRule, Goal, PendingStep},
    debug::{
        memory_search::Search,
        mutation::{EntryKind, mos_register},
    },
};

pub(super) const SALLY: SourceId = SourceId(0);
pub(super) const BUS: AddressSpace = AddressSpace(0);
const COLOUR_TICKS: u64 = 45;
const LINE_CLOCKS: u16 = 228;
const LINE_TICKS: u64 = LINE_CLOCKS as u64 * COLOUR_TICKS;
const CPUS: &[DebugCpu] = &[DebugCpu {
    source: SALLY,
    name: "SALLY",
    address_digits: 4,
    space: BUS,
    ram_start: 0,
}];

fn storage_label(backing: CycleBacking) -> Option<(String, u32)> {
    let name = match backing.space {
        CARTRIDGE => {
            return Some((
                format!("Bank {:02X} · ROM ${:05X}", backing.bank, backing.offset),
                0,
            ));
        }
        OS => "OS",
        BASIC => "BASIC",
        GAME => "Game",
        _ => return None,
    };
    Some((format!("{name} · ROM ${:04X}", backing.offset), 0))
}

/// The address and condition of a qualified spelling.
fn qualified(text: &str) -> Option<(u16, Option<String>)> {
    let (storage, address) = match text.trim().split_once(':') {
        Some((storage, address)) => (Some(storage), address),
        None => (None, text.trim()),
    };
    let hex = |text: &str| {
        let text = text.strip_prefix('$').unwrap_or(text);
        // `from_str_radix` would take a sign.
        text.bytes()
            .all(|byte| byte.is_ascii_hexdigit())
            .then(|| u16::from_str_radix(text, 16).ok())
            .flatten()
    };
    let condition = match storage.map(str::to_ascii_uppercase).as_deref() {
        None => None,
        Some("CART") => Some("in_cart".to_owned()),
        Some("OS") => Some("in_os".to_owned()),
        Some("BASIC") => Some("in_basic".to_owned()),
        Some("GAME") => Some("in_game".to_owned()),
        Some("RAM") => Some("in_ram".to_owned()),
        Some(bank) => Some(format!(
            "bank == {}",
            hex(bank).filter(|&bank| bank < 0x100)?
        )),
    };
    Some((hex(address)?, condition))
}

impl A8Session {
    pub(super) fn admit_debug(&self) -> Result<(), DebugError> {
        if self.integrity_gate.forced
            || self.staging.ahead.is_some()
            || self.check_operation(A8Operation::DebugAttach).is_err()
        {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    pub(super) fn debugger(&mut self) -> &mut Inspect<A8Observer> {
        self.staging
            .inspect
            .get_or_insert_with(|| Inspect::trace(A8Observer::default(), TableKind::Exact))
    }

    pub(super) fn detach_idle_observer(&mut self) {
        if self
            .staging
            .inspect
            .as_ref()
            .is_some_and(|inspect| inspect.obs.idle())
        {
            self.staging.inspect = None;
        }
    }

    fn new_debug_id(&mut self) -> RuleId {
        self.staging.debug_serial += 1;
        RULE + self.staging.debug_serial
    }

    fn install_rule(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        if matches!(
            rule.selector,
            RuleSelector::Conditional {
                trigger: RuleTrigger::Event { .. },
                ..
            }
        ) {
            return Err(DebugError::Unsupported);
        }
        let rule = ArmedRule::new(rule)?;
        if let Some(old) = old {
            self.remove_rule(old)?;
        }
        let id = self.new_debug_id();
        self.debugger().obs.rules.insert(id, rule);
        Ok(id)
    }

    fn remove_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        let inspect = self
            .staging
            .inspect
            .as_mut()
            .ok_or(DebugError::UnknownRule)?;
        inspect
            .obs
            .rules
            .remove(&id)
            .ok_or(DebugError::UnknownRule)?;
        inspect.obs.statuses.remove(&id);
        inspect.invalidate_rule(id);
        Ok(())
    }

    pub(super) fn peek_cpu(&self, address: u16) -> u8 {
        self.system.machine().peek(self.cut().edge, address).value
    }

    fn instruction_bytes(&self, pc: u16) -> [u8; 3] {
        [pc, pc.wrapping_add(1), pc.wrapping_add(2)].map(|at| self.peek_cpu(at))
    }

    pub(super) fn debug_location(&self, pc: u16) -> Location {
        let bytes = self.instruction_bytes(pc);
        let len = mos6502::instruction_len(bytes[0]);
        Location {
            pc: u32::from(pc),
            bytes: bytes[..len].to_vec(),
            complete: true,
            label: self
                .debugger_name(pc, None)
                .or_else(|| self.system.machine().backing(pc).and_then(storage_label)),
        }
    }

    pub(super) fn current_location(&self) -> Location {
        self.debug_location(self.system.machine().cpu_registers().pc)
    }

    fn position(&self) -> Position {
        self.system.machine().position_at(self.cut().edge)
    }

    /// The first tick after the cut at which the beam is `ticks` into a line,
    /// counting lines from the current one.
    fn beam_step(&self, unit: StepUnit) -> Result<Goal, DebugError> {
        let cut = self.cut().edge;
        let into_line =
            u64::from(self.position().cycle) * 2 * COLOUR_TICKS + cut % (2 * COLOUR_TICKS);
        let ahead = match unit {
            StepUnit::Beam(BeamTarget::Position { line, clock }) => {
                let video = self.staging.identity.video;
                if u64::from(line) * LINE_TICKS >= video.field_ticks() || clock >= LINE_CLOCKS {
                    return Err(DebugError::InvalidTarget);
                }
                let now = u64::from(self.position().scanline) * LINE_TICKS + into_line;
                let want = u64::from(line) * LINE_TICKS + u64::from(clock) * COLOUR_TICKS;
                if want > now {
                    want - now
                } else {
                    want + video.field_ticks() - now
                }
            }
            _ => LINE_TICKS - into_line,
        };
        Ok(Goal::Timing(Time::md(
            cut.checked_add(ahead).ok_or(DebugError::Unavailable)?,
        )))
    }

    fn step_goal(&self, unit: StepUnit) -> Result<Goal, DebugError> {
        let machine: &Machine = self.system.machine();
        let registers = machine.cpu_registers();
        match unit {
            StepUnit::Instruction { master: SALLY } => Ok(Goal::Instruction),
            StepUnit::Over { master: SALLY } => {
                let call = machine.between_instructions()
                    && mos6502::flow(self.peek_cpu(registers.pc)) == mos6502::Flow::Call;
                Ok(if call {
                    Goal::AtPc {
                        pc: registers.pc.wrapping_add(3),
                        stack: Some(registers.s.into()),
                    }
                } else {
                    Goal::Instruction
                })
            }
            StepUnit::Out { master: SALLY } => Ok(Goal::Out { stack: registers.s }),
            StepUnit::RunTo { master: SALLY, pc } => Ok(Goal::AtPc {
                pc: u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?,
                stack: None,
            }),
            StepUnit::Beam(BeamTarget::Wsync) => Ok(Goal::Wsync),
            StepUnit::Line | StepUnit::Beam(BeamTarget::Position { .. }) => self.beam_step(unit),
            StepUnit::Field => self
                .field_target()
                .map(|field| Goal::Timing(field.target))
                .ok_or(DebugError::Unavailable),
            _ => Err(DebugError::Unsupported),
        }
    }
}

impl Probe for A8Session {
    fn cpus(&self) -> &[DebugCpu] {
        CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(SALLY, "SALLY")]
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &self.staging.spaces
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        self.space_len(space)
    }

    /// The PIA shadow is a record of guest writes.
    fn editable_spaces(&self) -> Vec<AddressSpace> {
        Vec::from([memory::DRAM])
    }

    fn a8_ext(&self) -> Option<&dyn A8ProbeExt> {
        Some(self)
    }

    fn a8_ext_mut(&mut self) -> Option<&mut dyn A8ProbeExt> {
        Some(self)
    }

    fn io_space(&self, master: SourceId) -> Option<AddressSpace> {
        (master == SALLY).then_some(BUS)
    }

    fn io_address_mask(&self, _: SourceId) -> u64 {
        0xffff
    }

    fn supports_navigation(&self, master: SourceId) -> bool {
        master == SALLY
    }

    fn supports_conditional_access(&self, master: SourceId) -> bool {
        master == SALLY
    }

    fn steps_fields(&self) -> bool {
        true
    }

    fn beam(&self) -> Option<BeamPosition> {
        let position = self.position();
        Some(BeamPosition {
            frame: position.frame,
            line: position.scanline,
            clock: u16::from(position.cycle) * 2
                + u16::from(self.cut().edge % (2 * COLOUR_TICKS) >= COLOUR_TICKS),
            held: self.system.machine().waits_for_wsync(),
        })
    }

    fn evaluate_expression(&self, master: SourceId, text: &str) -> Result<i64, DebugError> {
        self.admit_debug()?;
        if master != SALLY {
            return Err(DebugError::InvalidTarget);
        }
        let expression =
            A8Expression::compile(text).map_err(|error| DebugError::InvalidCondition {
                offset: error.offset,
            })?;
        let machine = self.system.machine();
        let r = machine.cpu_registers();
        expression
            .evaluate(A8ExpressionContext {
                sally: ExpressionContext {
                    registers: [
                        r.pc,
                        r.a.into(),
                        r.x.into(),
                        r.y.into(),
                        r.s.into(),
                        r.p.into(),
                    ],
                    position: self.position(),
                    peek: &|address| self.peek_cpu(address),
                    tick: self.cut().edge,
                    address: None,
                    value: None,
                },
                backing: machine.backing(r.pc),
            })
            .map_err(|_| DebugError::Unavailable)
    }

    fn evaluate_address(&self, space: AddressSpace, text: &str) -> Result<u64, DebugError> {
        let limit = self.memory_len(space).ok_or(DebugError::InvalidTarget)?;
        u64::try_from(self.evaluate_expression(SALLY, text)?)
            .ok()
            .filter(|value| *value < limit)
            .ok_or(DebugError::InvalidTarget)
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.install_rule(rule, None)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.install_rule(rule, Some(id))
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit_debug()?;
        if let Some(inspect) = &mut self.staging.inspect
            && inspect.obs.step.is_some_and(|step| step.id == id)
        {
            inspect.obs.step = None;
        } else {
            self.remove_rule(id)?;
        }
        self.detach_idle_observer();
        Ok(())
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.staging
            .inspect
            .as_ref()
            .map_or_else(Vec::new, |inspect| {
                inspect
                    .obs
                    .rules
                    .iter()
                    .map(|(&id, rule)| (id, rule.original.clone()))
                    .collect()
            })
    }

    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        let obs = &self.staging.inspect.as_ref()?.obs;
        obs.rules
            .contains_key(&id)
            .then(|| obs.statuses.get(&id).copied().unwrap_or_default())
    }

    fn rule_hits(&self) -> Vec<RuleHit> {
        self.staging
            .inspect
            .as_ref()
            .map_or_else(Vec::new, |inspect| {
                inspect.obs.hits.iter().copied().collect()
            })
    }

    /// A held freeze counts because it changes the machine. A memory search does
    /// not, because it only reads.
    fn armed(&self) -> bool {
        self.staging
            .inspect
            .as_ref()
            .is_some_and(|inspect| inspect.obs.stopping())
            || !self.staging.memory.freezes.is_empty()
    }

    /// The breakpoint field takes imported names and qualified addresses.
    fn supports_labels(&self, master: SourceId) -> bool {
        master == SALLY
    }

    fn break_at_label(&mut self, name: &str) -> Result<RuleId, DebugError> {
        let (address, condition) = qualified(name)
            .or_else(|| self.symbol_breakpoint(name))
            .ok_or(DebugError::InvalidTarget)?;
        self.install_rule(
            Rule {
                source: SALLY,
                selector: RuleSelector::Conditional {
                    trigger: RuleTrigger::Pc(address.into()),
                    options: RuleOptions {
                        condition,
                        ..RuleOptions::default()
                    },
                },
            },
            None,
        )
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        let goal = self.step_goal(unit)?;
        let start = self.cut();
        let id = self.new_debug_id();
        self.debugger().obs.step = Some(PendingStep {
            id,
            unit,
            goal,
            start,
            fields: 0,
        });
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.admit_debug()?;
        if let Some(inspect) = &mut self.staging.inspect {
            inspect.obs.step = None;
        }
        self.detach_idle_observer();
        Ok(self.cut())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        self.admit_debug()?;
        let len = self.memory_len(space).ok_or(DebugError::InvalidTarget)?;
        let end = u64::try_from(out.len())
            .ok()
            .and_then(|count| address.checked_add(count));
        if end.is_none_or(|end| end > len) {
            return Err(DebugError::InvalidTarget);
        }
        for (address, byte) in (address..).zip(out) {
            *byte = if space == BUS {
                self.peek_cpu(u16::try_from(address).map_err(|_| DebugError::InvalidTarget)?)
            } else {
                self.peek_physical(space, address)?
            };
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit_debug()?;
        if master != SALLY {
            return Err(DebugError::InvalidTarget);
        }
        let r = self.system.machine().cpu_registers();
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

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        self.admit_debug()?;
        if master != SALLY {
            return Err(DebugError::InvalidTarget);
        }
        Ok(self.current_location())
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
        let mut pc = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
        (0..rows)
            .map(|_| {
                let bytes = self.instruction_bytes(pc);
                let row = mos6502::decode(pc, &bytes).ok_or(DebugError::Unavailable)?;
                let line = ListingLine {
                    pc: u32::from(pc),
                    bytes: row.bytes.to_vec(),
                    label: self
                        .debugger_name(pc, None)
                        .or_else(|| self.system.machine().backing(pc).and_then(storage_label)),
                    text: self.listing_text(&row),
                    target: row
                        .target
                        .and_then(|target| self.debugger_name(target, None)),
                };
                pc = pc.wrapping_add(u16::try_from(row.bytes.len()).unwrap_or_default());
                Ok(line)
            })
            .collect()
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        self.admit_debug().ok()?;
        if master != SALLY {
            return None;
        }
        mos6502::decode(u16::try_from(pc).ok()?, bytes).map(|row| row.marked_text())
    }

    fn symbol_at(&self, master: SourceId, pc: u32, bank: Option<u16>) -> Option<(String, u32)> {
        (master == SALLY).then_some(())?;
        self.debugger_name(u16::try_from(pc).ok()?, bank)
    }

    fn a5200_video_tracking(&self) -> Option<bool> {
        Some(
            self.staging
                .inspect
                .as_ref()
                .is_some_and(|inspect| inspect.obs.video.is_some()),
        )
    }

    fn set_a5200_video_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.set_video_tracking(enabled)
    }

    fn a5200_display_list(&self) -> Result<A5200DisplayListView, DebugError> {
        self.display_list_view()
    }

    fn a5200_dma(&self) -> Result<A5200DmaView, DebugError> {
        self.dma_view()
    }

    fn gtia_supported(&self) -> bool {
        true
    }

    fn gtia_view(&self) -> Result<GtiaView, DebugError> {
        self.gtia_snapshot()
    }

    fn gtia_render(&self) -> Option<GtiaRenderOptions> {
        Some(self.render_options())
    }

    fn set_gtia_render(&mut self, options: GtiaRenderOptions) -> Result<(), DebugError> {
        self.set_render_options(options)
    }

    fn gtia_render_frame(&self) -> Result<GtiaRenderFrame, DebugError> {
        self.render_frame()
    }

    fn pokey_supported(&self) -> bool {
        true
    }

    fn pokey_view(&self) -> Result<PokeyView, DebugError> {
        self.pokey_snapshot()
    }

    fn set_pokey_mix(&mut self, mix: PokeyMix) -> Result<(), DebugError> {
        self.set_pokey_presentation(mix)
    }

    fn trace_cpus(&self) -> top_host_api::TraceCpuMask {
        super::collect::SALLY_MASK
    }

    fn trace_config(&self) -> Option<top_host_api::TraceConfig> {
        self.staging.collected.trace_config()
    }

    fn set_trace_logging(
        &mut self,
        config: Option<top_host_api::TraceConfig>,
    ) -> Result<(), DebugError> {
        self.configure_trace(config)
    }

    fn trace_log(&self) -> Result<top_host_api::TraceLogView, DebugError> {
        self.admit_debug()?;
        Ok(self.staging.collected.trace_view())
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.staging.collected.clear_trace()
    }

    fn cdl_config(&self) -> Option<top_host_api::CdlConfig> {
        self.coverage().map(crate::debug::a2600_cdl::Cdl::config)
    }

    fn set_cdl_logging(
        &mut self,
        config: Option<top_host_api::CdlConfig>,
    ) -> Result<(), DebugError> {
        self.configure_coverage(config)
    }

    fn cdl_read(
        &self,
        space: AddressSpace,
        address: u64,
        len: usize,
    ) -> Result<Vec<top_host_api::CdlFlags>, DebugError> {
        self.admit_debug()?;
        self.coverage()
            .ok_or(DebugError::Unavailable)?
            .read(space, address, len)
    }

    fn cdl_summary(&self) -> Result<top_host_api::CdlSummary, DebugError> {
        self.admit_debug()?;
        Ok(self.coverage().map_or_else(
            top_host_api::CdlSummary::default,
            crate::debug::a2600_cdl::Cdl::summary,
        ))
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.clear_coverage()
    }

    fn cdl_export_source(&self) -> Result<String, DebugError> {
        self.export_cart_source(top_probe::a5200::export::Dialect::Ca65)
    }

    fn a5200_cdl_export_mads(&self) -> Result<String, DebugError> {
        self.export_cart_source(top_probe::a5200::export::Dialect::Mads)
    }

    fn field(&self) -> Option<top_host_api::Field<'_>> {
        self.native_field()
    }

    fn last_writer_tracking(&self) -> Option<bool> {
        Some(self.tracks_writers())
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        if enabled != self.tracks_writers() {
            self.debugger().obs.writers = enabled.then(|| Writers::new(cut));
        }
        self.detach_idle_observer();
        Ok(())
    }

    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        self.writer_storage(space, address)
    }

    fn last_writer(&self, space: AddressSpace, offset: u64) -> Result<LastWriter, DebugError> {
        self.admit_debug()?;
        self.writer(space, offset)
    }

    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        let [high, low] = u16::try_from(value)
            .map_err(|_| DebugError::InvalidTarget)?
            .to_be_bytes();
        let bytes: &[u8] = match lanes {
            1 => &[low],
            2 => &[high],
            3 => &[high, low],
            _ => return Err(DebugError::InvalidTarget),
        };
        self.write_bytes(space, address, bytes, at)
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.admit_mutation()?;
        let cut = self.cut();
        if at.domain != cut.domain || at.edge > cut.edge {
            return Err(DebugError::InvalidTarget);
        }
        if at.edge < cut.edge {
            return Err(DebugError::Refused);
        }
        self.mutate_ram(space, address, bytes, MutationOrigin::GdbWrite)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.mutate_ram(space, address, bytes, MutationOrigin::UserEdit)
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        self.admit_mutation()?;
        let plan = pokes
            .iter()
            .map(|poke| {
                if poke.master != SALLY {
                    return Err(DebugError::InvalidTarget);
                }
                Ok((
                    mos_register(poke.name)?,
                    u32::try_from(poke.value).map_err(|_| DebugError::InvalidTarget)?,
                ))
            })
            .collect::<Result<Vec<_>, DebugError>>()?;
        self.mutate_registers(&plan, EntryKind::Normal)
    }

    fn mutation_transcript(&self) -> Option<TranscriptView> {
        self.admit_debug().ok().map(|()| self.edit_history())
    }

    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        self.reverse_edit(true)
    }

    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        self.reverse_edit(false)
    }

    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.freeze_dram(space, address, len)
    }

    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        self.unfreeze_dram(id)
    }

    fn freezes(&self) -> Vec<FreezeEntry> {
        self.staging.memory.freezes.clone()
    }

    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.admit_mutation()?;
        self.staging.memory.freezes.clear();
        Ok(())
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debug()?;
        if request.space != memory::DRAM {
            return Err(DebugError::InvalidTarget);
        }
        let search = Search::start(request, self.cut(), self.dram())?;
        let summary = search.summary();
        self.staging.memory.search = Some(Box::new(search));
        Ok(summary)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.admit_debug()?;
        let cut = self.cut();
        self.staging
            .memory
            .search
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .refine(refinement, cut, self.system.machine().ram())
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.admit_debug()?;
        self.staging
            .memory
            .search
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .page(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        self.staging.memory.search = None;
        Ok(())
    }

    fn freeze_memory_search_result(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        self.admit_mutation()?;
        let search = self
            .staging
            .memory
            .search
            .as_ref()
            .ok_or(DebugError::Unavailable)?;
        let len = search.verify_freeze(revision, self.cut(), address, self.dram())?;
        self.freeze_dram(memory::DRAM, address, len)
    }
}

const _: () = assert!(
    VideoStandard::Ntsc.field_ticks() % LINE_TICKS == 0
        && VideoStandard::Pal.field_ticks() % LINE_TICKS == 0
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spelling_names_an_address_and_the_storage_it_means() {
        let condition = |text: &str| Some(String::from(text));
        for (text, expected) in [
            ("a000", Some((0xa000, None))),
            ("03:$A000", Some((0xa000, condition("bank == 3")))),
            ("7f:8000", Some((0x8000, condition("bank == 127")))),
            ("os:5000", Some((0x5000, condition("in_os")))),
            ("RAM:C000", Some((0xc000, condition("in_ram")))),
            ("Basic:A000", Some((0xa000, condition("in_basic")))),
            ("CART:8000", Some((0x8000, condition("in_cart")))),
            ("GAME:A000", Some((0xa000, condition("in_game")))),
            ("100:A000", None),
            ("+3:A000", None),
            ("03:", None),
            ("1A000", None),
            ("PIA:D300", None),
        ] {
            assert_eq!(qualified(text), expected, "{text}");
            if let Some((_, Some(condition))) = expected {
                A8Expression::compile(&condition).unwrap();
            }
        }
        // The empty bank before the colon is no bank.
        assert_eq!(qualified(":A000"), None);
    }
}
