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
    AddressSpace, BeamPosition, DebugCpu, DebugError, DebugStop, LastWriter, ListingLine, Location,
    Probe, Register, Rule, RuleHit, RuleId, RuleSelector, RuleStatus, SourceId, StepUnit,
    StopDetail, StopReason, Time, TraceConfig, TraceCpuMask, TraceLogView, lynx as api,
};

use super::{LynxSession, Pcm, state::States};
use crate::{
    PauseHandle,
    debug::{
        STEP_FIELDS,
        lynx::{
            self as lynx_dbg, ArmedStep, LynxCollectorFlags, LynxObservedEvent, StepGoal,
            disassemble_65sc02,
        },
        lynx_cpu::{self, INTERNAL_TIMER0_RETIME_ID, LynxCpuDebugger, LynxCpuRule},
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
        if id >= INTERNAL_TIMER0_RETIME_ID {
            return Err(DebugError::QueueFull);
        }
        self.next_rule_id = id.checked_add(1).ok_or(DebugError::QueueFull)?;
        Ok(id)
    }

    #[cfg(test)]
    pub(crate) const fn enter_test_claim(&mut self, claim: crate::IntegrityClaim) {
        self.gate.enter(claim);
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

    /// Install a Lynx 65SC02/bus breakpoint or watchpoint with optional
    /// `top-probe` conditional expression, `every`, `once`, or `Mark` action.
    ///
    /// # Errors
    /// Refuses active integrity claims, movie recording, speculative lanes,
    /// invalid address/space targets, or malformed condition syntax.
    pub fn set_lynx_cpu_rule(&mut self, rule: LynxCpuRule) -> Result<RuleId, DebugError> {
        self.allow_mutation()?;
        let (host_rule, entry) = LynxCpuDebugger::compile_cpu_rule(rule)?;
        let id = self.allocate_rule_id()?;
        let debugger = self.ensure_debugger()?;
        debugger.obs.insert_rule(id, host_rule);
        debugger.obs.cpu.insert_rule(id, entry);
        Ok(id)
    }

    /// Arm a step that runs until Suzy completes its active sprite list and
    /// returns bus control to the 65SC02 (exact first post-Suzy instruction).
    ///
    /// # Errors
    /// Refuses active integrity claims, movie recording, speculative lanes, or
    /// exhausted rule IDs.
    pub fn step_until_suzy_done(&mut self) -> Result<RuleId, DebugError> {
        self.allow_mutation()?;
        let id = self.allocate_rule_id()?;
        let start_edge = self.cut().edge;
        let debugger = self.ensure_debugger()?;
        debugger.obs.set_step(Some(ArmedStep {
            id,
            unit: StepUnit::Instruction { master: api::CPU },
            goal: StepGoal::SuzyDone,
            start_edge,
        }));
        debugger.obs.cpu.arm_step_limit(true);
        Ok(id)
    }

    /// Arm a step that runs until Mikey Timer `timer` (`0..=7`) triggers an IRQ
    /// and the 65SC02 enters the IRQ handler at `*($FFFE..=$FFFF)`.
    ///
    /// # Errors
    /// Refuses active integrity claims, movie recording, speculative lanes,
    /// `timer > 7`, or exhausted rule IDs.
    pub fn step_until_timer_irq(&mut self, timer: u8) -> Result<RuleId, DebugError> {
        self.allow_mutation()?;
        if timer > 7 {
            return Err(DebugError::InvalidTarget);
        }
        let id = self.allocate_rule_id()?;
        let start_edge = self.cut().edge;
        let debugger = self.ensure_debugger()?;
        debugger.obs.set_step(Some(ArmedStep {
            id,
            unit: StepUnit::Instruction { master: api::CPU },
            goal: StepGoal::TimerIrq { timer },
            start_edge,
        }));
        debugger.obs.cpu.arm_step_limit(true);
        Ok(id)
    }

    /// Evaluate a side-effect-free `top-probe` expression against live 65SC02,
    /// Mikey, Suzy, and frame variables.
    ///
    /// # Errors
    /// Refuses active integrity claims and propagates syntax or evaluation errors.
    pub fn evaluate_lynx_expression(&self, text: &str) -> Result<i64, DebugError> {
        self.allow_mutation()?;
        lynx_cpu::evaluate_expression(&self.system, text)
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
        if let Some(debugger) = &mut self.debugger {
            for (&id, rule) in debugger.obs.rules() {
                if rule.selector == (RuleSelector::Field { index }) {
                    stops.push(field_stop(id, cut));
                }
            }
            if let Some(step) = debugger.obs.step() {
                if step.goal == StepGoal::Field {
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
                } else if debugger.obs.cpu.tick_step_limit() {
                    stops.push(DebugStop {
                        source: api::CPU,
                        at: cut,
                        occurrence: 0,
                        rule_id: step.id,
                        pending: false,
                        detail: StopDetail::StepLimit {
                            unit: step.unit,
                            fields: STEP_FIELDS,
                        },
                        location: Some(lynx_cpu::cpu_location(&self.system)),
                        activity: None,
                    });
                    debugger.obs.clear_step();
                }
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

impl Probe for LynxSession {
    fn evaluate_address(&self, space: AddressSpace, text: &str) -> Result<u64, DebugError> {
        self.allow_mutation()?;
        lynx_cpu::evaluate_address(&self.system, space, text)
    }

    fn evaluate_expression(&self, master: SourceId, text: &str) -> Result<i64, DebugError> {
        self.allow_mutation()?;
        if !matches!(master, api::CPU | api::SUZY | api::MIKEY) {
            return Err(DebugError::InvalidTarget);
        }
        lynx_cpu::evaluate_expression(&self.system, text)
    }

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
        Ok(lynx_cpu::cpu_location(&self.system))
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

    fn rule_status(&self, id: RuleId) -> Option<RuleStatus> {
        self.debugger
            .as_ref()
            .and_then(|debugger| debugger.obs.cpu.rule_status(id))
    }

    fn rule_hits(&self) -> Vec<RuleHit> {
        self.debugger
            .as_ref()
            .map_or_else(Vec::new, |debugger| debugger.obs.cpu.rule_hits())
    }

    fn rules(&self) -> Vec<(RuleId, Rule)> {
        self.debugger
            .as_ref()
            .map_or_else(Vec::new, |debugger| debugger.obs.cpu.rules())
    }

    fn set_rule(&mut self, rule: Rule) -> Result<RuleId, DebugError> {
        self.allow_mutation()?;
        let entry = LynxCpuDebugger::compile_host_rule(&rule)?;
        let id = self.allocate_rule_id()?;
        let debugger = self.ensure_debugger()?;
        debugger.obs.insert_rule(id, rule);
        debugger.obs.cpu.insert_rule(id, entry);
        Ok(id)
    }

    fn replace_rule(&mut self, id: RuleId, rule: Rule) -> Result<RuleId, DebugError> {
        self.allow_mutation()?;
        if !self
            .debugger
            .as_ref()
            .is_some_and(|debugger| debugger.obs.cpu.contains_rule(id))
        {
            return Err(DebugError::UnknownRule);
        }
        let entry = LynxCpuDebugger::compile_host_rule(&rule)?;
        let next_id = self.allocate_rule_id()?;
        let debugger = self.ensure_debugger()?;
        let _ = debugger.obs.remove_rule(id);
        debugger.invalidate_rule(id);
        debugger.obs.insert_rule(next_id, rule);
        debugger.obs.cpu.insert_rule(next_id, entry);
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
        let (goal, bounded) = match unit {
            StepUnit::Instruction { master } => {
                if master != api::CPU {
                    return Err(DebugError::InvalidTarget);
                }
                (StepGoal::Instruction, false)
            }
            StepUnit::Over { master } => {
                if master != api::CPU {
                    return Err(DebugError::InvalidTarget);
                }
                if self.system.lynx_peek(regs.pc) == 0x20 {
                    (
                        StepGoal::Over {
                            return_pc: regs.pc.wrapping_add(3),
                            caller_sp: regs.s,
                        },
                        true,
                    )
                } else {
                    (StepGoal::Instruction, false)
                }
            }
            StepUnit::Out { master } => {
                if master != api::CPU {
                    return Err(DebugError::InvalidTarget);
                }
                (StepGoal::Out { caller_sp: regs.s }, true)
            }
            StepUnit::RunTo { master, pc } => {
                if master != api::CPU {
                    return Err(DebugError::InvalidTarget);
                }
                let target = u16::try_from(pc).map_err(|_| DebugError::InvalidTarget)?;
                (StepGoal::RunTo { pc: target }, true)
            }
            StepUnit::Line => (StepGoal::Line, true),
            StepUnit::Field => (StepGoal::Field, false),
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
        debugger.obs.cpu.arm_step_limit(bounded);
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
    loop {
        let line_goal = inspect.obs.step().and_then(|step| {
            (step.goal == StepGoal::Line)
                .then(|| lynx_cpu::predict_next_line_edge(system).map(|edge| (step, edge)))
                .flatten()
        });
        let run_target = match line_goal {
            Some((_, line_cut)) if line_cut.edge <= target.edge => line_cut,
            _ => target,
        };
        match system.run_lynx_stoppable_with_av(
            inspect,
            run_target,
            &mut states.recovery,
            endpoint,
            writer,
            pcm,
        ) {
            top_core::RunOutcome::Reached(cut) => {
                inspect.obs.commit_pending();
                if let Some((step, line_cut)) = line_goal
                    && cut == line_cut
                    && cut.edge > step.start_edge
                {
                    inspect.obs.clear_step();
                    let mut reason = stopped(cut, target);
                    reason.step_pending = false;
                    reason.stops.push(lynx_cpu::line_stop(step.id, cut, system));
                    return Some(reason);
                }
                if cut == target {
                    return None;
                }
            }
            top_core::RunOutcome::Stopped { cut, stops } => {
                inspect.obs.commit_pending();
                inspect.resume.replace(&stops);
                let mut outcome = lynx_cpu::project_stops(system, &mut inspect.obs, stops, cut);
                for disabled_id in outcome.disable_rules {
                    inspect.invalidate_rule(disabled_id);
                }
                if let Some((step, line_cut)) = line_goal
                    && cut == line_cut
                    && cut.edge > step.start_edge
                    && inspect.obs.step().is_some_and(|s| s.id == step.id)
                {
                    inspect.obs.clear_step();
                    outcome
                        .stops
                        .push(lynx_cpu::line_stop(step.id, cut, system));
                }
                if !outcome.stops.is_empty() {
                    outcome.stops.sort_unstable_by_key(|stop| stop.rule_id);
                    let mut reason = stopped(cut, target);
                    reason.step_pending = inspect.obs.step().is_some();
                    reason.stops = outcome.stops;
                    return Some(reason);
                }
                if cut == target {
                    return None;
                }
            }
            _ => {
                inspect.obs.discard_pending();
                return Some(stopped(system.cut(), target));
            }
        }
    }
}
