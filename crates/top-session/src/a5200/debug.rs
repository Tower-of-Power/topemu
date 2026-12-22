// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 CPU workspace and the shared host debugger commands.

use alloc::{boxed::Box, format, string::String, vec::Vec};
use top_core::{
    Inspect, TableKind, Time,
    a5200::{COLOUR_TICKS, SLOT_TICKS, debug_bus::Event},
};
use top_host_api::{
    A5200_INTERRUPTS, AddressSpace, BeamPosition, BeamTarget, DebugCpu, DebugError, ListingLine,
    Location, Probe, Register, Rule, RuleHit, RuleId, RuleStatus, RuleTrigger, SourceId, StepUnit,
};
use top_probe::{
    expression::a5200::{A5200Expression, ExpressionContext},
    mos6502,
};

use super::{
    A5200Inspect, A5200Session, A5200SharedObserver,
    rules::{ArmedRule, Goal, PendingStep},
};

pub(super) const BUS: AddressSpace = AddressSpace(0);
pub(super) const SALLY: SourceId = SourceId(0);
const CPUS: &[DebugCpu] = &[DebugCpu {
    source: SALLY,
    name: "SALLY",
    address_digits: 4,
    space: BUS,
    ram_start: 0,
}];

impl A5200Session {
    /// Explicit debugger entry, ending any active claim. Read-only access
    /// through `CoreSession::probe` never ends a claim implicitly.
    ///
    /// # Errors
    /// Refuses while run-ahead or an ordinary movie playback is active.
    pub fn open_debugger(&mut self) -> Result<&mut dyn Probe, DebugError> {
        if self.staging.ahead.is_some()
            || self.staging.playback.is_some()
                && self.active_integrity_claim() != Some(crate::IntegrityClaim::Verify)
        {
            return Err(DebugError::Refused);
        }
        if self.active_integrity_claim().is_some() {
            self.leave_integrity_claim();
        }
        Ok(self)
    }

    /// Retained physical events in the current field, if collecting with `inspect`.
    #[must_use]
    pub fn a5200_events(&self) -> &[Event] {
        self.staging
            .inspect
            .as_ref()
            .map_or(&[], |inspect| &inspect.obs.events)
    }

    pub(super) fn admit_debug(&self) -> Result<(), DebugError> {
        if self.integrity_gate.forced
            || self.staging.ahead.is_some()
            || self.staging.playback.is_some()
        {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    pub(super) fn debugger(&mut self) -> &mut A5200Inspect {
        self.staging
            .inspect
            .get_or_insert_with(|| Inspect::trace(A5200SharedObserver::default(), TableKind::Exact))
    }

    fn install_rule(&mut self, rule: Rule, old: Option<RuleId>) -> Result<RuleId, DebugError> {
        self.admit_debug()?;
        let rule = ArmedRule::new(rule)?;
        if let Some(old) = old {
            let inspect = self.debugger();
            if inspect.obs.rules.remove(&old).is_none() {
                return Err(DebugError::UnknownRule);
            }
            inspect.obs.statuses.remove(&old);
        }
        let id = self.new_debug_id();
        self.debugger().obs.rules.insert(id, rule);
        Ok(id)
    }

    pub(super) fn debug_location(&self, pc: u16) -> Location {
        let bytes = self.instruction_bytes(pc);
        let len = mos6502::instruction_len(bytes[0]);
        Location {
            pc: u32::from(pc),
            bytes: bytes[..len].to_vec(),
            complete: true,
            label: self.bank_label(pc),
        }
    }

    fn bank_label(&self, pc: u16) -> Option<(String, u32)> {
        let window = self.system.a5200_window(pc)?;
        Some((
            format!("Bank {} · ROM ${:05X}", window.bank, window.offset),
            0,
        ))
    }

    fn instruction_bytes(&self, pc: u16) -> [u8; 3] {
        [pc, pc.wrapping_add(1), pc.wrapping_add(2)].map(|at| self.system.a5200_peek(at))
    }

    fn step_goal(&self, unit: StepUnit) -> Result<Goal, DebugError> {
        let registers = self.system.a5200_registers();
        match unit {
            StepUnit::Instruction { master: SALLY } => Ok(Goal::Instruction),
            StepUnit::Over { master: SALLY } => {
                let opcode = self.system.a5200_peek(registers.pc);
                if self.system.a5200_between_instructions()
                    && mos6502::flow(opcode) == mos6502::Flow::Call
                {
                    Ok(Goal::AtPc {
                        pc: registers.pc.wrapping_add(3),
                        stack: Some(registers.s.into()),
                    })
                } else {
                    Ok(Goal::Instruction)
                }
            }
            StepUnit::Out { master: SALLY } => Ok(Goal::Out { stack: registers.s }),
            StepUnit::RunTo { master: SALLY, pc } => {
                let pc = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
                Ok(Goal::AtPc { pc, stack: None })
            }
            StepUnit::Line => Ok(Goal::Line),
            StepUnit::Field => {
                let edge = self
                    .staging
                    .partial
                    .map(|(field, _)| field)
                    .or_else(|| self.system.a5200_predict_field())
                    .ok_or(DebugError::Unavailable)?
                    .target
                    .edge;
                Ok(Goal::Timing(Time::md(edge)))
            }
            StepUnit::Beam(BeamTarget::Wsync) => Ok(Goal::Wsync),
            StepUnit::Beam(BeamTarget::Position { line, clock }) if line < 262 && clock < 228 => {
                Ok(Goal::Beam { line, clock })
            }
            _ => Err(DebugError::Unsupported),
        }
    }
}

impl Probe for A5200Session {
    fn a5200_faults_tracking(&self) -> Option<bool> {
        Some(
            self.staging
                .inspect
                .as_ref()
                .is_some_and(|inspect| inspect.obs.faults.is_some()),
        )
    }

    fn set_a5200_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.admit_debug()?;
        if enabled && self.a5200_faults_tracking() == Some(false) {
            let cold = !self.integrity_gate.is_tainted(self.system.cut().edge);
            let ranges = self.system.a5200_bank_write_ranges().collect();
            let single_line = self.system.a5200_antic_memory_layout().single_line;
            self.debugger().obs.faults = Some(Box::new(super::faults::Capture::new(
                cold,
                ranges,
                single_line,
            )));
        } else if !enabled && let Some(inspect) = &mut self.staging.inspect {
            inspect.obs.faults = None;
            self.detach_idle_observer();
        }
        Ok(())
    }

    fn a5200_faults_view(&self) -> Result<top_host_api::GuestFaultsView, DebugError> {
        self.admit_debug()?;
        self.staging
            .inspect
            .as_ref()
            .and_then(|inspect| inspect.obs.faults.as_deref())
            .map(super::faults::Capture::view)
            .ok_or(DebugError::Unavailable)
    }

    fn clear_a5200_faults(&mut self) -> Result<(), DebugError> {
        self.admit_debug()?;
        let faults = self
            .staging
            .inspect
            .as_mut()
            .and_then(|inspect| inspect.obs.faults.as_deref_mut())
            .ok_or(DebugError::Unavailable)?;
        faults.clear();
        Ok(())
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
        self.admit_debug()?;
        if enabled {
            self.debugger()
                .obs
                .video
                .get_or_insert_with(Default::default);
        } else if let Some(inspect) = &mut self.staging.inspect {
            inspect.obs.video = None;
            self.detach_idle_observer();
        }
        Ok(())
    }

    fn a5200_display_list(&self) -> Result<top_host_api::A5200DisplayListView, DebugError> {
        self.admit_debug()?;
        Ok(self.display_list_view())
    }

    fn a5200_dma(&self) -> Result<top_host_api::A5200DmaView, DebugError> {
        self.admit_debug()?;
        Ok(self.dma_view())
    }

    fn cpus(&self) -> &[DebugCpu] {
        CPUS
    }
    fn sources(&self) -> &[(SourceId, &'static str)] {
        &[(SALLY, "SALLY")]
    }
    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[(BUS, "CPU bus")]
    }
    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        (space == BUS).then_some(0x10000)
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

    fn interrupt_breaks(&self, master: SourceId) -> &'static [(&'static str, RuleTrigger)] {
        if master == SALLY {
            A5200_INTERRUPTS
        } else {
            &[]
        }
    }

    fn beam(&self) -> Option<BeamPosition> {
        let position = self.system.a5200_position();
        Some(BeamPosition {
            frame: position.frame,
            line: position.scanline,
            clock: u16::from(position.cycle) * 2
                + u16::from(self.cut().edge % SLOT_TICKS >= COLOUR_TICKS),
            held: self.system.a5200_wsync(),
        })
    }

    fn evaluate_expression(&self, master: SourceId, text: &str) -> Result<i64, DebugError> {
        self.admit_debug()?;
        if master != SALLY {
            return Err(DebugError::InvalidTarget);
        }
        let expression =
            A5200Expression::compile(text).map_err(|error| DebugError::InvalidCondition {
                offset: error.offset,
            })?;
        let r = self.system.a5200_registers();
        expression
            .evaluate(ExpressionContext {
                registers: [
                    r.pc,
                    r.a.into(),
                    r.x.into(),
                    r.y.into(),
                    r.s.into(),
                    r.p.into(),
                ],
                position: self.system.a5200_position(),
                peek: &|address| self.system.a5200_peek(address),
                tick: self.cut().edge,
                address: None,
                value: None,
            })
            .map_err(|_| DebugError::Unavailable)
    }

    fn evaluate_address(&self, space: AddressSpace, text: &str) -> Result<u64, DebugError> {
        if space != BUS {
            return Err(DebugError::InvalidTarget);
        }
        let value = self.evaluate_expression(SALLY, text)?;
        u16::try_from(value)
            .map(u64::from)
            .map_err(|_| DebugError::InvalidTarget)
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.install_rule(rule, None)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.install_rule(rule, Some(id))
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.admit_debug()?;
        let Some(inspect) = &mut self.staging.inspect else {
            return Err(DebugError::UnknownRule);
        };
        if inspect.obs.step.is_some_and(|step| step.id == id) {
            inspect.obs.step = None;
        } else if inspect.obs.rules.remove(&id).is_some() {
            inspect.obs.statuses.remove(&id);
        } else {
            return Err(DebugError::UnknownRule);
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
        let observer = &self.staging.inspect.as_ref()?.obs;
        observer
            .rules
            .contains_key(&id)
            .then(|| observer.statuses.get(&id).copied().unwrap_or_default())
    }

    fn rule_hits(&self) -> Vec<RuleHit> {
        self.staging
            .inspect
            .as_ref()
            .map_or_else(Vec::new, |inspect| {
                inspect.obs.hits.iter().copied().collect()
            })
    }

    fn armed(&self) -> bool {
        self.staging
            .inspect
            .as_ref()
            .is_some_and(|inspect| inspect.obs.stopping())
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
        let len = u64::try_from(out.len()).map_err(|_| DebugError::InvalidTarget)?;
        if space != BUS || address.checked_add(len).is_none_or(|end| end > 0x10000) {
            return Err(DebugError::InvalidTarget);
        }
        for (byte, at) in out.iter_mut().zip(address..address + len) {
            *byte = self
                .system
                .a5200_peek(u16::try_from(at).map_err(|_| DebugError::InvalidTarget)?);
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        self.admit_debug()?;
        if master != SALLY {
            return Err(DebugError::InvalidTarget);
        }
        let r = self.system.a5200_registers();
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
        Ok(self.debug_location(self.system.a5200_registers().pc))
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
                    label: self.bank_label(pc),
                    text: row.marked_text(),
                    target: None,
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

    fn field(&self) -> Option<top_host_api::Field<'_>> {
        self.native_field()
    }

    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }

    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<top_host_api::LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }
}

impl A5200Session {
    fn new_debug_id(&mut self) -> RuleId {
        self.staging.debug_serial += 1;
        self.staging.debug_serial
    }

    pub(super) fn detach_idle_observer(&mut self) {
        if let Some(inspect) = &mut self.staging.inspect
            && !inspect.obs.collect
            && inspect.obs.video.is_none()
            && inspect.obs.faults.is_none()
            && inspect.obs.stop_address.is_none()
            && inspect.obs.rules.is_empty()
            && inspect.obs.step.is_none()
        {
            self.staging.inspect = None;
        }
    }
}

pub(super) fn project_stop(
    system: &top_core::System<top_core::a5200::A5200>,
    cut: Time,
    stop: &top_core::StopRequest<top_host_api::StopDetail>,
) -> top_host_api::DebugStop {
    use top_host_api::{CpuAccess, CpuActivity};
    let interrupt_accepted = matches!(stop.site, top_core::StopSite::HandlerEntry { .. });
    let activity = if !stop.pending && stop.at.edge + 1 == cut.edge {
        system.a5200_cpu_access().map(|(address, kind)| CpuAccess {
            address: u32::from(address),
            kind,
            pending: true,
        })
    } else {
        None
    };
    top_host_api::DebugStop {
        source: SALLY,
        at: stop.at,
        occurrence: stop.occurrence,
        rule_id: stop.rule_id,
        pending: stop.pending,
        detail: stop.reason,
        location: None,
        activity: (activity.is_some() || interrupt_accepted).then_some(CpuActivity {
            access: activity,
            address_registers: Vec::new(),
            exception_vector: None,
            interrupt_accepted,
        }),
    }
}
