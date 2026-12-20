// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx session debugger adapter (`LynxSharedObserver`) and `Probe`
//! implementation (`#414`, ADR-0013, ADR-0027 §§11.3, 12.2).

use alloc::{collections::VecDeque, string::String, vec, vec::Vec};
use top_core::{
    Inspect, System, TableKind,
    av::FieldWriter,
    lynx::{
        AudioDebugView, Lynx, LynxCartDebugView, LynxCpuDebugView, LynxMapDebugView,
        LynxMixerDebugView, LynxModel, MikeyDebugView, SuzyDebugView, UartDebugView,
    },
};
use top_host_api::{
    AccessKind, AccessSpace, AddressSpace, BeamPosition, DebugCpu, DebugError, DebugStop,
    LastWriter, ListingLine, Location, LynxBufferFlipLog, LynxBufferFollowMode, LynxBufferView,
    Probe, Register, Rule, RuleId, RuleSelector, RuleTrigger, SourceId, StepUnit, StopDetail,
    StopReason, Time, TraceConfig, TraceCpuMask, TraceLogView, lynx as api,
};

use super::{LynxSession, Pcm, state::States};
use crate::{
    PauseHandle,
    debug::lynx::{
        self as lynx_dbg, ArmedStep, LynxCollectorFlags, LynxObservedEvent, StepGoal,
        disassemble_65sc02, instruction_len_65sc02,
    },
    system::stopped,
};

// Single non-generic observer type behind `Inspect<Mux>` (ADR-0004 §8, ADR-0027 §12.2).
pub(super) use crate::debug::lynx::LynxSharedObserver as Mux;

const MAX_EDIT_BYTES: usize = 65_536;

impl LynxSession {
    fn lynx_ii(&self) -> bool {
        self.system.lynx_config().model == LynxModel::LynxII
    }

    fn allocate_rule_id(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_rule_id;
        self.next_rule_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }

    fn ensure_debugger(&mut self) -> Result<&mut Inspect<Mux>, DebugError> {
        self.allow_mutation()?;
        if self.movie.is_some() || self.speculative {
            return Err(DebugError::Refused);
        }
        let lynx_ii = self.lynx_ii();
        if self.debugger.is_none() {
            let mut inspect = Inspect::trace(Mux::new(lynx_ii), TableKind::Exact);
            inspect.stopping = true;
            self.debugger = Some(inspect);
        }
        if self.states.endpoint.is_none() {
            self.states.endpoint = Some(self.system.slot());
        }
        self.prediction = None;
        self.gate.invalidate_cold_boot();
        Ok(self.debugger.as_mut().expect("debugger initialized"))
    }

    /// Attach the native bus access watcher. The stop is exclusive of the
    /// matched bus operation.
    ///
    /// # Errors
    /// Refuses claims and an active recording or speculative lane.
    pub fn attach_debugger(&mut self, address: u16) -> Result<(), DebugError> {
        let debugger = self.ensure_debugger()?;
        debugger.obs.after = 0;
        debugger.obs.set_watch_before(Some(u32::from(address)));
        Ok(())
    }

    /// Open the Lynx debugger, leaving any active integrity claim (`Hardcore`,
    /// `Ranked`, `Verify`) cleanly as required by ADR-0027 §11.3.
    ///
    /// # Errors
    /// Refuses an active movie recording or speculative lane.
    pub fn open_debugger_leaving_claim(&mut self) -> Result<(), DebugError> {
        if self.movie.is_some() || self.speculative {
            return Err(DebugError::Refused);
        }
        self.leave_integrity_claim();
        let _ = self.ensure_debugger()?;
        Ok(())
    }

    /// Detach while retaining any incomplete frame's cut and prefix.
    pub fn detach_debugger(&mut self) {
        self.debugger = None;
        self.states.endpoint = None;
        let _ = self.pause.take_debug_pause();
        let _ = self.pause.take_field_pause();
    }

    /// True when the debugger adapter has been attached to this session.
    #[must_use]
    pub const fn debugger_attached(&self) -> bool {
        self.debugger.is_some()
    }

    /// True when any breakpoint, watchpoint, step, trace, or opt-in collector is active.
    /// When false, `run_frame` takes the unmodified `Play` fast path.
    #[must_use]
    pub fn debugger_armed(&self) -> bool {
        self.debugger
            .as_ref()
            .is_some_and(|debugger| debugger.obs.is_active())
    }

    /// Asynchronous pause handle shared with `top-runtime`.
    #[must_use]
    pub fn pause_handle(&self) -> PauseHandle {
        self.pause.clone()
    }

    /// True when the session stands at a complete field boundary suitable for user saves.
    #[must_use]
    pub const fn slot_ready(&self) -> bool {
        self.capture.is_none()
    }

    /// Enable or disable opt-in telemetry collectors on [`crate::LynxSharedObserver`].
    ///
    /// # Errors
    /// Refuses enabling collectors under any integrity claim, active movie, or speculative lane.
    pub fn set_lynx_collectors(&mut self, flags: LynxCollectorFlags) -> Result<(), DebugError> {
        if flags.is_empty() {
            if let Some(debugger) = &mut self.debugger {
                debugger.obs.set_collectors(LynxCollectorFlags::NONE);
            }
            return Ok(());
        }
        let debugger = self.ensure_debugger()?;
        debugger.obs.set_collectors(flags);
        Ok(())
    }

    /// Active opt-in telemetry collector flags.
    #[must_use]
    pub fn lynx_collectors(&self) -> LynxCollectorFlags {
        self.debugger
            .as_ref()
            .map_or(LynxCollectorFlags::NONE, |debugger| {
                debugger.obs.collectors()
            })
    }

    /// Bounded log of passive events captured by opt-in collectors.
    #[must_use]
    pub fn lynx_observed_events(&self) -> Option<&VecDeque<LynxObservedEvent>> {
        self.debugger
            .as_ref()
            .map(|debugger| debugger.obs.observed_events())
    }

    /// Clear retained passive telemetry events without detaching or changing collectors.
    pub fn clear_lynx_observed_events(&mut self) {
        if let Some(debugger) = &mut self.debugger {
            debugger.obs.clear_observed_events();
        }
    }

    /// Side-effect-free 65SC02 CPU debug snapshot.
    #[must_use]
    pub fn lynx_cpu_debug(&self) -> LynxCpuDebugView {
        self.system.lynx_cpu_debug()
    }

    /// Side-effect-free `MAPCTL` and bus-arbitration snapshot.
    #[must_use]
    pub const fn lynx_map_debug(&self) -> LynxMapDebugView {
        self.system.lynx_map_debug()
    }

    /// Side-effect-free Mikey timers, prescaler, IRQs, GPIO, LCD, and UART snapshot.
    #[must_use]
    pub fn lynx_mikey_debug(&self) -> MikeyDebugView {
        self.system.lynx_mikey_debug()
    }

    /// Side-effect-free Mikey audio channel and stereo mixer snapshot.
    #[must_use]
    pub fn lynx_audio_debug(&self) -> AudioDebugView {
        self.system.lynx_audio_debug()
    }

    /// Side-effect-free ComLynx UART snapshot (never pops `SERDAT`).
    #[must_use]
    pub fn lynx_uart_debug(&self) -> UartDebugView {
        self.system.lynx_uart_debug()
    }

    /// Side-effect-free exact rational 48 kHz mixer snapshot.
    #[must_use]
    pub const fn lynx_mixer_debug(&self) -> LynxMixerDebugView {
        self.system.lynx_mixer_debug()
    }

    /// Side-effect-free Suzy registers, math unit, sprite engine, and pen table snapshot.
    #[must_use]
    pub fn lynx_suzy_debug(&self) -> SuzyDebugView {
        self.system.lynx_suzy_debug()
    }

    /// Side-effect-free cartridge bus (`74HC164`/`74HC4040`) and EEPROM snapshot.
    #[must_use]
    pub fn lynx_cart_debug(&self) -> LynxCartDebugView {
        self.system.lynx_cart_debug()
    }

    /// Capture a side-effect-free `160 × 102` 4-bpp buffer snapshot (`#419`).
    ///
    /// Strictly `&self` and gated on `IntegrityGate` (refused under any
    /// integrity claim, ADR-0027 §11.3).
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] while an integrity claim is active.
    pub fn lynx_buffer_view(
        &self,
        mode: LynxBufferFollowMode,
    ) -> Result<LynxBufferView, DebugError> {
        self.allow_mutation()?;
        let tracker = self
            .debugger
            .as_ref()
            .and_then(|debugger| debugger.obs.buffer_tracker());
        Ok(crate::debug::lynx_buffers::snapshot(
            &self.system,
            mode,
            tracker,
        ))
    }

    /// True when opt-in frame-by-frame double-buffer flip tracking is active.
    #[must_use]
    pub fn lynx_buffer_flip_tracking(&self) -> bool {
        self.debugger
            .as_ref()
            .is_some_and(|debugger| debugger.obs.buffer_tracking_enabled())
    }

    /// Enable or disable opt-in frame-by-frame double-buffer flip tracking
    /// (`DISPADR`, `VIDBAS`, `COLLBAS`) inside [`crate::LynxSharedObserver`].
    ///
    /// # Errors
    /// Refuses enabling tracking under any integrity claim, active movie, or speculative lane.
    pub fn set_lynx_buffer_flip_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.allow_mutation()?;
        if !enabled {
            if let Some(debugger) = &mut self.debugger {
                debugger.obs.set_buffer_tracking(false, None);
            }
            return Ok(());
        }
        if self.movie.is_some() || self.speculative {
            return Err(DebugError::Refused);
        }
        let initial = crate::debug::lynx_buffers::read_addresses(&self.system);
        self.set_informed_overlays(true)?;
        let debugger = self.ensure_debugger()?;
        debugger.obs.set_buffer_tracking(true, Some(initial));
        Ok(())
    }

    /// Open the Atari Lynx buffer viewer, leaving any active integrity claim
    /// (`Hardcore`, `Ranked`, `Verify`) cleanly and recording informed
    /// presentation (ADR-0027 §11.3).
    ///
    /// # Errors
    /// Refuses an active movie recording or speculative lane.
    pub fn open_lynx_buffer_viewer_leaving_claim(
        &mut self,
        enable_flip_tracking: bool,
    ) -> Result<(), DebugError> {
        if self.movie.is_some() || self.speculative {
            return Err(DebugError::Refused);
        }
        self.leave_integrity_claim();
        self.set_informed_overlays(true)?;
        let initial =
            enable_flip_tracking.then(|| crate::debug::lynx_buffers::read_addresses(&self.system));
        let debugger = self.ensure_debugger()?;
        if let Some(initial) = initial {
            debugger.obs.set_buffer_tracking(true, Some(initial));
        }
        Ok(())
    }

    /// Owned snapshot of the bounded frame-by-frame buffer flip history.
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] under an integrity claim or
    /// [`DebugError::Unavailable`] when flip tracking is disabled.
    pub fn lynx_buffer_flips(&self) -> Result<LynxBufferFlipLog, DebugError> {
        self.allow_mutation()?;
        self.debugger
            .as_ref()
            .and_then(|debugger| debugger.obs.buffer_flip_log())
            .ok_or(DebugError::Unavailable)
    }

    /// Clear retained buffer-flip events and bump the discontinuity epoch
    /// without disabling tracking.
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] under an integrity claim or
    /// [`DebugError::Unavailable`] when flip tracking is disabled.
    pub fn clear_lynx_buffer_flips(&mut self) -> Result<(), DebugError> {
        self.allow_mutation()?;
        let Some(debugger) = &mut self.debugger else {
            return Err(DebugError::Unavailable);
        };
        if !debugger.obs.clear_buffer_flips() {
            return Err(DebugError::Unavailable);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn enter_claim_for_test(&mut self, claim: crate::IntegrityClaim) {
        self.gate.enter(claim);
    }

    fn cpu_registers(&self) -> Vec<Register> {
        let regs = self.system.lynx_registers();
        let map = self.system.lynx_map_debug();
        vec![
            Register {
                name: "PC",
                value: u64::from(regs.pc),
                bits: 16,
            },
            Register {
                name: "A",
                value: u64::from(regs.a),
                bits: 8,
            },
            Register {
                name: "X",
                value: u64::from(regs.x),
                bits: 8,
            },
            Register {
                name: "Y",
                value: u64::from(regs.y),
                bits: 8,
            },
            Register {
                name: "S",
                value: u64::from(regs.s),
                bits: 8,
            },
            Register {
                name: "P",
                value: u64::from(regs.p),
                bits: 8,
            },
            Register {
                name: "MAPCTL",
                value: u64::from(map.mapctl_readback),
                bits: 8,
            },
        ]
    }

    fn suzy_registers(&self) -> Vec<Register> {
        let suzy = self.system.lynx_suzy_debug();
        let vidbas = u16::from_le_bytes([suzy.words[8], suzy.words[9]]);
        let collbas = u16::from_le_bytes([suzy.words[10], suzy.words[11]]);
        vec![
            Register {
                name: "SPRSYS",
                value: u64::from(suzy.sprsys),
                bits: 8,
            },
            Register {
                name: "SCBNEXT",
                value: u64::from(suzy.scb),
                bits: 16,
            },
            Register {
                name: "VIDBAS",
                value: u64::from(vidbas),
                bits: 16,
            },
            Register {
                name: "COLLBAS",
                value: u64::from(collbas),
                bits: 16,
            },
            Register {
                name: "SPRGO",
                value: u64::from(suzy.sprgo),
                bits: 8,
            },
            Register {
                name: "SUZYBUSEN",
                value: u64::from(suzy.bus_enabled),
                bits: 8,
            },
            Register {
                name: "JOYSTICK",
                value: u64::from(suzy.joystick),
                bits: 8,
            },
        ]
    }

    fn mikey_registers(&self) -> Vec<Register> {
        let mikey = self.system.lynx_mikey_debug();
        vec![
            Register {
                name: "INTSET",
                value: u64::from(mikey.irq_pending),
                bits: 8,
            },
            Register {
                name: "IRQMASK",
                value: u64::from(mikey.irq_mask),
                bits: 8,
            },
            Register {
                name: "DISPCTL",
                value: u64::from(mikey.lcd.control()),
                bits: 8,
            },
            Register {
                name: "DISPADR",
                value: u64::from(mikey.lcd.dispadr()),
                bits: 16,
            },
            Register {
                name: "SERCTL",
                value: u64::from(mikey.uart.status),
                bits: 8,
            },
            Register {
                name: "SERDAT",
                value: u64::from(mikey.uart.rx_head_data),
                bits: 8,
            },
            Register {
                name: "IODIR",
                value: u64::from(mikey.iodir),
                bits: 8,
            },
            Register {
                name: "IODAT",
                value: u64::from(self.system.lynx_peek_mikey(0x8b)),
                bits: 8,
            },
            Register {
                name: "SYSCTL1",
                value: u64::from(mikey.sysctl),
                bits: 8,
            },
            Register {
                name: "PHASE",
                value: u64::from(mikey.prescaler_phase),
                bits: 16,
            },
        ]
    }

    /// # Errors
    /// Refuses claims and writes while a movie is recording.
    pub fn debug_write_dram(&mut self, address: u16, value: u8) -> Result<(), DebugError> {
        self.allow_mutation()?;
        if self.movie.is_some() {
            return Err(DebugError::Refused);
        }
        self.system.lynx_write_dram(address, value);
        if let Some(debugger) = &mut self.debugger {
            debugger.invalidate_history();
        }
        self.gate.record_outside_write();
        Ok(())
    }

    pub(super) fn finish_field_stops(&mut self, index: u64, cut: Time) -> Option<StopReason> {
        let field_pause = self.pause.take_field_pause();
        let mut stops = Vec::new();
        let buffer_addresses = self
            .debugger
            .as_ref()
            .is_some_and(|debugger| debugger.obs.buffer_tracking_enabled())
            .then(|| crate::debug::lynx_buffers::read_addresses(&self.system));
        if let Some(debugger) = &mut self.debugger {
            if let Some(addresses) = buffer_addresses {
                debugger.obs.record_buffer_frame(cut, addresses);
            }
            for (&id, rule) in debugger.obs.rules() {
                if rule.selector == (RuleSelector::Field { index }) {
                    stops.push(field_stop(id, cut));
                }
            }
            if let Some(step) = debugger.obs.step()
                && step.goal == StepGoal::Field
            {
                stops.push(DebugStop {
                    source: api::MIKEY,
                    at: cut,
                    occurrence: 0,
                    rule_id: step.id,
                    pending: false,
                    detail: StopDetail::Step(StepUnit::Field),
                    location: None,
                    activity: None,
                });
                debugger.obs.clear_step();
            }
            if !stops.is_empty() || field_pause {
                stops.sort_unstable_by_key(|stop| stop.rule_id);
                let mut reason = stopped(cut, cut);
                reason.stops = stops;
                reason.step_pending = debugger.obs.step().is_some();
                reason.field_finalized = true;
                return Some(reason);
            }
        } else if field_pause {
            let mut reason = stopped(cut, cut);
            reason.field_finalized = true;
            return Some(reason);
        }
        None
    }
}

fn field_stop(rule_id: RuleId, cut: Time) -> DebugStop {
    DebugStop {
        source: api::MIKEY,
        at: cut,
        occurrence: 0,
        rule_id,
        pending: false,
        detail: StopDetail::FieldEnd,
        location: None,
        activity: None,
    }
}

fn validate_rule(rule: &Rule) -> Result<(), DebugError> {
    if !matches!(rule.source, api::CPU | api::SUZY | api::MIKEY) {
        return Err(DebugError::InvalidTarget);
    }
    match &rule.selector {
        RuleSelector::Instruction { pc } => {
            if rule.source != api::CPU || *pc > 0xffff {
                return Err(DebugError::InvalidTarget);
            }
        }
        RuleSelector::Conditional { trigger, options } => {
            if rule.source != api::CPU || options.condition.is_some() {
                return Err(DebugError::Unsupported);
            }
            match trigger {
                RuleTrigger::Pc(pc) if *pc <= 0xffff => {}
                _ => return Err(DebugError::InvalidTarget),
            }
        }
        RuleSelector::Access {
            space,
            addresses,
            kind,
            lanes,
            value,
            status,
            ..
        } => {
            if addresses.is_empty()
                || *addresses.end() > 0xffff
                || status.is_some()
                || value.is_some_and(|v| v > 0xff)
            {
                return Err(DebugError::InvalidTarget);
            }
            match space {
                AccessSpace::Architectural(
                    api::BUS | api::DRAM | api::MIKEY_REGS | api::SUZY_REGS,
                ) => {}
                _ => return Err(DebugError::Unsupported),
            }
            if *kind == AccessKind::Execute {
                if rule.source != api::CPU || *lanes != 0 || value.is_some() {
                    return Err(DebugError::InvalidTarget);
                }
            } else if *lanes > 1 {
                return Err(DebugError::InvalidTarget);
            }
        }
        RuleSelector::Field { .. } => {
            if rule.source != api::MIKEY {
                return Err(DebugError::InvalidTarget);
            }
        }
        RuleSelector::SourceLine { .. } => return Err(DebugError::Unsupported),
    }
    Ok(())
}

impl Probe for LynxSession {
    fn beam(&self) -> Option<BeamPosition> {
        let lcd = self.system.lynx_lcd();
        let map = self.system.lynx_map_debug();
        let cpu = self.system.lynx_cpu_debug();
        Some(BeamPosition {
            frame: map.fields,
            line: u16::from(lcd.raster()),
            clock: u16::try_from(lcd.elapsed().min(u32::from(u16::MAX))).unwrap_or(u16::MAX),
            held: cpu.held || cpu.sleeping,
        })
    }

    fn cpus(&self) -> &[DebugCpu] {
        &lynx_dbg::CPUS
    }

    fn sources(&self) -> &[(SourceId, &'static str)] {
        &lynx_dbg::SOURCES
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &lynx_dbg::SPACES
    }

    fn memory_len(&self, space: AddressSpace) -> Option<u64> {
        match space {
            api::BUS | api::DRAM => Some(65_536),
            api::MIKEY_REGS | api::SUZY_REGS => Some(256),
            api::BOOT_ROM => self.system.lynx_peek_boot_rom().map(|_| 512),
            api::CART_ROM => Some(self.system.lynx_cart_rom_bytes().len() as u64),
            api::CART_NVRAM => Some(self.system.lynx_cart_debug().nvram_len as u64),
            api::EEPROM => Some(self.system.lynx_cart_debug().eeprom_len as u64),
            _ => None,
        }
    }

    fn editable_spaces(&self) -> Vec<AddressSpace> {
        vec![api::DRAM]
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        if master != api::CPU {
            return Err(DebugError::InvalidTarget);
        }
        let pc = self.system.lynx_registers().pc;
        let opcode = self.system.lynx_peek(pc);
        let len = usize::from(instruction_len_65sc02(opcode, self.lynx_ii()));
        let mut bytes = Vec::with_capacity(len);
        let mut addr = pc;
        for _ in 0..len {
            bytes.push(self.system.lynx_peek(addr));
            addr = addr.wrapping_add(1);
        }
        Ok(Location {
            pc: u32::from(pc),
            bytes,
            complete: true,
            label: None,
        })
    }

    fn listing(
        &self,
        master: SourceId,
        pc: u32,
        rows: usize,
    ) -> Result<Vec<ListingLine>, DebugError> {
        if master != api::CPU {
            return Err(DebugError::InvalidTarget);
        }
        let lynx_ii = self.lynx_ii();
        let mut cursor = u16::try_from(pc & 0xffff).unwrap_or(0);
        let mut out = Vec::with_capacity(rows);
        for _ in 0..rows {
            let raw = [
                self.system.lynx_peek(cursor),
                self.system.lynx_peek(cursor.wrapping_add(1)),
                self.system.lynx_peek(cursor.wrapping_add(2)),
            ];
            let (len, text) = disassemble_65sc02(cursor, &raw, lynx_ii)
                .unwrap_or_else(|| (1, alloc::format!(".BYTE ${:02X}", raw[0])));
            out.push(ListingLine {
                pc: u32::from(cursor),
                bytes: raw[..len].to_vec(),
                label: None,
                text,
                target: None,
            });
            cursor = cursor.wrapping_add(u16::try_from(len).unwrap_or(1));
        }
        Ok(out)
    }

    fn disassemble(&self, master: SourceId, pc: u32, bytes: &[u8]) -> Option<String> {
        if master != api::CPU {
            return None;
        }
        let pc16 = u16::try_from(pc & 0xffff).ok()?;
        disassemble_65sc02(pc16, bytes, self.lynx_ii()).map(|(_, text)| text)
    }

    fn armed(&self) -> bool {
        self.debugger_armed()
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debugger.as_ref().map_or_else(Vec::new, |debugger| {
            debugger
                .obs
                .rules()
                .iter()
                .map(|(&id, rule)| (id, rule.clone()))
                .collect()
        })
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.allow_mutation()?;
        validate_rule(&rule)?;
        let id = self.allocate_rule_id()?;
        let debugger = self.ensure_debugger()?;
        debugger.obs.insert_rule(id, rule);
        Ok(id)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.allow_mutation()?;
        if !self
            .debugger
            .as_ref()
            .is_some_and(|debugger| debugger.obs.rules().contains_key(&id))
        {
            return Err(DebugError::UnknownRule);
        }
        validate_rule(&rule)?;
        let next_id = self.allocate_rule_id()?;
        let debugger = self.ensure_debugger()?;
        let _ = debugger.obs.remove_rule(id);
        debugger.invalidate_rule(id);
        debugger.obs.insert_rule(next_id, rule);
        Ok(next_id)
    }

    fn clear_rule(&mut self, id: RuleId) -> Result<(), DebugError> {
        self.allow_mutation()?;
        let Some(debugger) = &mut self.debugger else {
            return Err(DebugError::UnknownRule);
        };
        if !debugger.obs.remove_rule(id) {
            return Err(DebugError::UnknownRule);
        }
        debugger.invalidate_rule(id);
        Ok(())
    }

    fn step(&mut self, unit: StepUnit) -> Result<RuleId, DebugError> {
        self.allow_mutation()?;
        let regs = self.system.lynx_registers();
        let goal = match unit {
            StepUnit::Instruction { master } => {
                if master != api::CPU {
                    return Err(DebugError::InvalidTarget);
                }
                StepGoal::Instruction
            }
            StepUnit::Over { master } => {
                if master != api::CPU {
                    return Err(DebugError::InvalidTarget);
                }
                if self.system.lynx_peek(regs.pc) == 0x20 {
                    StepGoal::Over {
                        return_pc: regs.pc.wrapping_add(3),
                        caller_sp: regs.s,
                    }
                } else {
                    StepGoal::Instruction
                }
            }
            StepUnit::Out { master } => {
                if master != api::CPU {
                    return Err(DebugError::InvalidTarget);
                }
                StepGoal::Out { caller_sp: regs.s }
            }
            StepUnit::RunTo { master, pc } => {
                if master != api::CPU {
                    return Err(DebugError::InvalidTarget);
                }
                let target = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
                StepGoal::RunTo { pc: target }
            }
            StepUnit::Line => StepGoal::Line,
            StepUnit::Field => StepGoal::Field,
            StepUnit::Beam(_) | StepUnit::Source { .. } => return Err(DebugError::Unsupported),
        };
        let id = self.allocate_rule_id()?;
        let start_edge = self.cut().edge;
        let debugger = self.ensure_debugger()?;
        debugger.obs.set_step(Some(ArmedStep {
            id,
            unit,
            goal,
            start_edge,
        }));
        Ok(id)
    }

    fn pause(&mut self) -> Result<Time, DebugError> {
        self.allow_mutation()?;
        if let Some(debugger) = &mut self.debugger {
            debugger.obs.clear_step();
        }
        let _ = self.pause.take_debug_pause();
        let _ = self.pause.take_field_pause();
        Ok(self.cut())
    }

    fn peek(&self, space: AddressSpace, address: u64, out: &mut [u8]) -> Result<(), DebugError> {
        let len = self.memory_len(space).ok_or(DebugError::InvalidTarget)?;
        let end = address
            .checked_add(out.len() as u64)
            .ok_or(DebugError::InvalidTarget)?;
        if end > len {
            return Err(DebugError::InvalidTarget);
        }
        if out.is_empty() {
            return Ok(());
        }
        match space {
            api::BUS => {
                let mut addr = u16::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                for slot in out {
                    *slot = self.system.lynx_peek(addr);
                    addr = addr.wrapping_add(1);
                }
            }
            api::DRAM => {
                let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                out.copy_from_slice(&self.system.lynx_dram()[start..start + out.len()]);
            }
            api::MIKEY_REGS => {
                let mut reg = u8::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                for slot in out {
                    *slot = self.system.lynx_peek_mikey(reg);
                    reg = reg.wrapping_add(1);
                }
            }
            api::SUZY_REGS => {
                let mut reg = u8::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                for slot in out {
                    *slot = self.system.lynx_peek_suzy(reg);
                    reg = reg.wrapping_add(1);
                }
            }
            api::BOOT_ROM => {
                let rom = self
                    .system
                    .lynx_peek_boot_rom()
                    .ok_or(DebugError::Unavailable)?;
                let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                out.copy_from_slice(&rom[start..start + out.len()]);
            }
            api::CART_ROM => {
                let rom = self.system.lynx_cart_rom_bytes();
                let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                out.copy_from_slice(&rom[start..start + out.len()]);
            }
            api::CART_NVRAM => {
                let nvram = self.system.lynx_nvram_bytes();
                let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                out.copy_from_slice(&nvram[start..start + out.len()]);
            }
            api::EEPROM => {
                let eeprom = self
                    .system
                    .lynx_eeprom_bytes()
                    .ok_or(DebugError::Unavailable)?;
                let start = usize::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
                out.copy_from_slice(&eeprom[start..start + out.len()]);
            }
            _ => return Err(DebugError::InvalidTarget),
        }
        Ok(())
    }

    fn registers(&self, master: SourceId) -> Result<Vec<Register>, DebugError> {
        match master {
            api::CPU => Ok(self.cpu_registers()),
            api::SUZY => Ok(self.suzy_registers()),
            api::MIKEY => Ok(self.mikey_registers()),
            _ => Err(DebugError::InvalidTarget),
        }
    }

    fn last_writer(&self, _storage: AddressSpace, _offset: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }

    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        self.allow_mutation()?;
        if self.movie.is_some() {
            return Err(DebugError::Refused);
        }
        if at != self.cut() {
            return Err(
                if at.domain != self.cut().domain || at.edge > self.cut().edge {
                    DebugError::InvalidTarget
                } else {
                    DebugError::Refused
                },
            );
        }
        if space != api::DRAM {
            return Err(DebugError::Refused);
        }
        if lanes != 1 || value > 0xff {
            return Err(DebugError::InvalidTarget);
        }
        let addr = u16::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let byte = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)?;
        self.debug_write_dram(addr, byte)
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.allow_mutation()?;
        if self.movie.is_some() {
            return Err(DebugError::Refused);
        }
        if space != api::DRAM {
            return Err(DebugError::Refused);
        }
        if bytes.len() > MAX_EDIT_BYTES {
            return Err(DebugError::InvalidTarget);
        }
        let end = address
            .checked_add(bytes.len() as u64)
            .ok_or(DebugError::InvalidTarget)?;
        if end > 65_536 {
            return Err(DebugError::InvalidTarget);
        }
        let mut addr = u16::try_from(address).map_err(|_| DebugError::InvalidTarget)?;
        let mut changed = false;
        for &byte in bytes {
            if self.system.lynx_peek_dram(addr) != byte {
                self.system.lynx_write_dram(addr, byte);
                changed = true;
            }
            addr = addr.wrapping_add(1);
        }
        if changed {
            if let Some(debugger) = &mut self.debugger {
                debugger.invalidate_history();
            }
            self.gate.record_outside_write();
        }
        Ok(())
    }

    fn trace_cpus(&self) -> TraceCpuMask {
        api::CPU_MASK
    }

    fn trace_config(&self) -> Option<TraceConfig> {
        self.debugger
            .as_ref()
            .and_then(|debugger| debugger.obs.trace_config())
    }

    fn set_trace_logging(&mut self, config: Option<TraceConfig>) -> Result<(), DebugError> {
        self.allow_mutation()?;
        if let Some(cfg) = config {
            if !cfg.is_valid_for(api::CPU_MASK) {
                return Err(DebugError::InvalidTarget);
            }
            let debugger = self.ensure_debugger()?;
            debugger.obs.set_trace_config(Some(cfg));
        } else if let Some(debugger) = &mut self.debugger {
            debugger.obs.set_trace_config(None);
        }
        Ok(())
    }

    fn trace_log(&self) -> Result<TraceLogView, DebugError> {
        self.allow_mutation()?;
        Ok(self
            .debugger
            .as_ref()
            .map_or_else(TraceLogView::default, |debugger| debugger.obs.trace_view()))
    }

    fn clear_trace_log(&mut self) -> Result<(), DebugError> {
        self.allow_mutation()?;
        let Some(debugger) = &mut self.debugger else {
            return Err(DebugError::Unavailable);
        };
        if debugger.obs.trace_config().is_none() {
            return Err(DebugError::Unavailable);
        }
        debugger.obs.clear_trace_log();
        Ok(())
    }

    fn lynx_buffers_supported(&self) -> bool {
        true
    }

    fn lynx_buffer_view(&self, mode: LynxBufferFollowMode) -> Result<LynxBufferView, DebugError> {
        Self::lynx_buffer_view(self, mode)
    }

    fn lynx_buffer_flip_tracking(&self) -> Option<bool> {
        Some(Self::lynx_buffer_flip_tracking(self))
    }

    fn set_lynx_buffer_flip_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        Self::set_lynx_buffer_flip_tracking(self, enabled)
    }

    fn lynx_buffer_flips(&self) -> Result<LynxBufferFlipLog, DebugError> {
        Self::lynx_buffer_flips(self)
    }

    fn clear_lynx_buffer_flips(&mut self) -> Result<(), DebugError> {
        Self::clear_lynx_buffer_flips(self)
    }
}

pub(super) fn run(
    system: &mut System<Lynx>,
    inspect: &mut Inspect<Mux>,
    target: Time,
    states: &mut States,
    writer: &mut FieldWriter<'_>,
    pcm: &mut Pcm,
) -> Option<StopReason> {
    let endpoint = states
        .endpoint
        .as_mut()
        .expect("attached Lynx debugger has an endpoint slot");
    match system.run_lynx_stoppable_with_av(
        inspect,
        target,
        &mut states.recovery,
        endpoint,
        writer,
        pcm,
    ) {
        top_core::RunOutcome::Reached(cut) if cut == target => {
            inspect.obs.commit_pending();
            None
        }
        top_core::RunOutcome::Stopped { cut, stops } => {
            inspect.obs.commit_pending();
            if stops
                .iter()
                .any(|stop| matches!(stop.reason, StopDetail::Step(_)))
            {
                inspect.obs.clear_step();
            }
            inspect.resume.replace(&stops);
            let mut reason = stopped(cut, target);
            reason.step_pending = inspect.obs.step().is_some();
            reason.stops = stops
                .into_iter()
                .map(|request| DebugStop {
                    source: match request.source {
                        top_core::SourceId::Master(id) => SourceId(u32::from(id)),
                        _ => api::MIKEY,
                    },
                    at: request.at,
                    occurrence: request.occurrence,
                    rule_id: request.rule_id,
                    pending: request.pending,
                    detail: request.reason,
                    location: None,
                    activity: None,
                })
                .collect();
            Some(reason)
        }
        _ => {
            inspect.obs.discard_pending();
            Some(stopped(system.cut(), target))
        }
    }
}
