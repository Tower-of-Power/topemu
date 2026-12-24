// SPDX-License-Identifier: MPL-2.0
//! Atari Lynx session debugger adapter (`LynxSharedObserver`) and `Probe`
//! implementation (`#414`, ADR-0013, ADR-0027 §§11.3, 12.2).

use alloc::{collections::VecDeque, string::String, vec, vec::Vec};
use top_core::{
    Inspect, System, TableKind,
    av::FieldWriter,
    lynx::{
        AudioDebugView, Lynx, LynxCartDebugView, LynxCpuDebugView, LynxDebugExt, LynxExt,
        LynxMapDebugView, LynxMappedTarget, LynxMixerDebugView, LynxModel, LynxRunExt,
        MikeyDebugView, SuzyDebugView, UartDebugView,
    },
};
use top_host_api::{
    AddressSpace, BeamPosition, CdlConfig, CdlFlags, CdlSummary, DebugCpu, DebugError, DebugStop,
    FreezeEntry, LastWriter, ListingLine, Location, LynxAudioMix, LynxAudioView, LynxBufferFlipLog,
    LynxBufferFollowMode, LynxBufferView, LynxEventsView, LynxMikeyView, LynxScbLaunch,
    MemorySearchPage, MemorySearchRefinement, MemorySearchRequest, MemorySearchRevision,
    MemorySearchSummary, MutationOrigin, Probe, ProfilerView, Register, RegisterPoke, Rule,
    RuleHit, RuleId, RuleSelector, RuleStatus, SourceId, SourceView, StepUnit, StopDetail,
    StopReason, Time, TraceConfig, TraceCpuMask, TraceLogView, TranscriptView, lynx as api,
};
use top_probe::{listing::Cpu, m65sc02, symbols::Symbols};

use super::{LynxSession, Pcm, state::States};
use crate::debug::lynx_audio;
use crate::{
    PauseHandle,
    debug::{
        STEP_FIELDS,
        cdl::PhysicalCdlSpace,
        lynx::{
            self as lynx_dbg, ArmedStep, LynxCollectorFlags, LynxObservedEvent, StepGoal,
            disassemble_65sc02,
        },
        lynx_cpu::{self, INTERNAL_TIMER0_RETIME_ID, LynxCpuDebugger, LynxCpuRule},
        lynx_events::LynxTailState,
        lynx_memory::AppliedPhysicalWrites,
        lynx_mikey,
    },
    system::stopped,
};

// Single non-generic observer type behind `Inspect<Mux>` (ADR-0004 §8, ADR-0027 §12.2).
pub(super) use crate::debug::lynx::LynxSharedObserver as Mux;

impl LynxSession {
    fn lynx_ii(&self) -> bool {
        self.system.lynx_config().model == LynxModel::LynxII
    }

    /// Export the mounted Lynx media as ca65 source using retained CDL coverage.
    ///
    /// # Errors
    /// Returns `Refused` during an integrity claim, `Unavailable` without CDL,
    /// or `InvalidTarget` if the media or coverage cannot be exported.
    pub fn cdl_export_source(&self) -> Result<String, DebugError> {
        self.allow_mutation()?;
        let debugger = self.debugger.as_ref().ok_or(DebugError::Unavailable)?;
        self.export_container.export_source(
            &self.system,
            &debugger.obs,
            m65sc02::Profile::from_lynx_ii(self.lynx_ii()),
            &self.symbols,
        )
    }

    fn allocate_rule_id(&mut self) -> Result<RuleId, DebugError> {
        let id = self.next_rule_id;
        if id == INTERNAL_TIMER0_RETIME_ID {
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
        self.memory_tools.search_clear();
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
        let cut = self.cut();
        let arm_ram = self.guest_ram_origin == Some(cut)
            && flags.contains(LynxCollectorFlags::GUEST_DIAGNOSTICS)
            && !self
                .lynx_collectors()
                .contains(LynxCollectorFlags::GUEST_DIAGNOSTICS);
        let loaded = arm_ram.then(|| self.system.lynx_bll_dram_range());
        let tail = LynxTailState::sample(&self.system);
        let debugger = self.ensure_debugger()?;
        debugger.obs.set_collectors(flags);
        if let Some(loaded) = loaded {
            debugger.obs.guest_power_on(loaded);
        }
        debugger.obs.prepare_scb(cut);
        debugger.obs.prepare_events(cut, tail);
        Ok(())
    }

    /// Open the guest detectors, leaving any active integrity claim.
    ///
    /// # Errors
    /// Refuses an active movie recording or speculative lane.
    pub fn open_lynx_guest_diagnostics(&mut self) -> Result<(), DebugError> {
        self.open_debugger_leaving_claim()?;
        self.set_lynx_collectors(
            self.lynx_collectors()
                .union(LynxCollectorFlags::GUEST_DIAGNOSTICS),
        )
    }

    /// Open SCB inspection, leaving any active integrity claim.
    ///
    /// # Errors
    /// Refuses an active movie recording or speculative lane.
    pub fn open_lynx_scb_inspector(&mut self) -> Result<(), DebugError> {
        self.open_debugger_leaving_claim()?;
        self.set_lynx_collectors(
            self.lynx_collectors()
                .union(LynxCollectorFlags::SCB_INSPECTOR),
        )
    }

    /// Retained SPRGO launches in execution order, up to 16 launches and 64
    /// SCBs per launch. An active SCB's preview is published at completion.
    #[must_use]
    pub fn lynx_scb_launches(&self) -> Option<&VecDeque<LynxScbLaunch>> {
        self.debugger.as_ref()?.obs.scb_launches()
    }

    /// Stop at the first master-edge cut retaining an SCB completion. The
    /// next prefix byte may share that tick with the link.
    ///
    /// # Errors
    /// Refuses an active movie recording or speculative lane, or exhausted rule IDs.
    pub fn step_lynx_scb(&mut self) -> Result<RuleId, DebugError> {
        self.open_lynx_scb_inspector()?;
        let id = self.allocate_rule_id()?;
        self.ensure_debugger()?.obs.set_scb_step(id);
        Ok(id)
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

    /// Open the Mikey panels, leave any active integrity claim, and opt into
    /// timer and palette history on the shared Lynx observer.
    ///
    /// # Errors
    /// Refuses an active movie recording or speculative lane.
    pub fn open_lynx_mikey_panels(&mut self) -> Result<(), DebugError> {
        self.open_debugger_leaving_claim()?;
        self.set_lynx_collectors(
            self.lynx_collectors()
                .union(LynxCollectorFlags::MIKEY_PANELS),
        )
    }

    /// Start audio capture and leave any active integrity claim.
    ///
    /// # Errors
    /// Refuses recording or a speculative lane.
    pub fn open_lynx_audio_panel(&mut self) -> Result<(), DebugError> {
        self.open_debugger_leaving_claim()?;
        self.set_lynx_collectors(
            self.lynx_collectors()
                .union(LynxCollectorFlags::AUDIO_PANEL),
        )
    }

    /// Read the audio monitor and channel registers at the current cut.
    ///
    /// # Errors
    /// Refuses an active integrity claim.
    pub fn lynx_audio_panel(&self) -> Result<LynxAudioView, DebugError> {
        self.gate.check().map_err(|_| DebugError::Refused)?;
        let monitor = self
            .debugger
            .as_ref()
            .and_then(|debugger| debugger.obs.audio.as_deref());
        Ok(lynx_audio::snapshot(&self.system, monitor))
    }

    /// Read all Mikey panel values and retained history at the current cut.
    ///
    /// # Errors
    /// Requires an attached debugger outside integrity claims.
    pub fn lynx_mikey_panels(&self) -> Result<LynxMikeyView, DebugError> {
        self.allow_mutation()?;
        let debugger = self.debugger.as_ref().ok_or(DebugError::Refused)?;
        let history = debugger
            .obs
            .collectors()
            .contains(LynxCollectorFlags::MIKEY_PANELS)
            .then(|| debugger.obs.mikey.history());
        Ok(lynx_mikey::snapshot(&self.system, history))
    }

    /// Side-effect-free 65SC02 CPU debug snapshot.
    #[must_use]
    pub fn lynx_cpu_debug(&self) -> LynxCpuDebugView {
        self.system.lynx_cpu_debug()
    }

    /// Side-effect-free `MAPCTL` and bus-arbitration snapshot.
    #[must_use]
    pub fn lynx_map_debug(&self) -> LynxMapDebugView {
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

    /// Side-effect-free `ComLynx` UART snapshot (never pops `SERDAT`).
    #[must_use]
    pub fn lynx_uart_debug(&self) -> UartDebugView {
        self.system.lynx_uart_debug()
    }

    /// Side-effect-free exact rational 48 kHz mixer snapshot.
    #[must_use]
    pub fn lynx_mixer_debug(&self) -> LynxMixerDebugView {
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

    /// True when the opt-in Atari Lynx event viewer and frame-budget collector (`#424`)
    /// is currently enabled.
    #[must_use]
    pub fn lynx_events_tracking(&self) -> bool {
        self.debugger
            .as_ref()
            .is_some_and(|debugger| debugger.obs.event_viewer_enabled())
    }

    /// Open the Atari Lynx event viewer and frame budget, leaving any active
    /// integrity claim cleanly (`#424`, ADR-0027 §11.3).
    ///
    /// # Errors
    /// Refuses an active movie recording or speculative lane.
    pub fn open_lynx_event_viewer(&mut self) -> Result<(), DebugError> {
        self.open_debugger_leaving_claim()?;
        self.set_lynx_events(true)
    }

    /// Enable or disable opt-in Atari Lynx event viewer and frame-budget capture
    /// inside [`crate::LynxSharedObserver`]. Disabling releases history and
    /// restores the zero-cost `Play` path when no other debug features are armed.
    ///
    /// # Errors
    /// Refuses enabling capture under any integrity claim, active movie, or speculative lane.
    pub fn set_lynx_events(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.allow_mutation()?;
        if !enabled {
            if let Some(debugger) = &mut self.debugger {
                let mut flags = debugger.obs.collectors();
                flags.remove(LynxCollectorFlags::EVENT_VIEWER);
                debugger.obs.set_collectors(flags);
            }
            return Ok(());
        }
        if self.movie.is_some() || self.speculative {
            return Err(DebugError::Refused);
        }
        let cut = self.cut();
        let tail = LynxTailState::sample(&self.system);
        let flags = self
            .lynx_collectors()
            .union(LynxCollectorFlags::EVENT_VIEWER);
        let debugger = self.ensure_debugger()?;
        debugger.obs.set_collectors(flags);
        debugger.obs.prepare_events(cut, tail);
        Ok(())
    }

    /// Owned snapshot of the retained Atari Lynx event frames, bus-ownership timelines,
    /// and 16 MHz frame budget (`#424`).
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] under an integrity claim or
    /// [`DebugError::Unavailable`] when capture is disabled.
    pub fn lynx_events_view(&self) -> Result<LynxEventsView, DebugError> {
        self.allow_mutation()?;
        self.debugger
            .as_ref()
            .and_then(|debugger| debugger.obs.event_viewer_snapshot(self.cut()))
            .ok_or(DebugError::Unavailable)
    }

    /// Clear retained Atari Lynx event frames and bump the capture epoch
    /// without disabling capture.
    ///
    /// # Errors
    /// Returns [`DebugError::Refused`] under an integrity claim or
    /// [`DebugError::Unavailable`] when capture is disabled.
    pub fn clear_lynx_events(&mut self) -> Result<(), DebugError> {
        self.allow_mutation()?;
        let cut = self.cut();
        let tail = LynxTailState::sample(&self.system);
        let Some(debugger) = &mut self.debugger else {
            return Err(DebugError::Unavailable);
        };
        if !debugger.obs.clear_event_viewer(cut, tail) {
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

    /// Read-only view of the session's Atari Lynx symbol and source-line tables.
    ///
    /// Symbols are host-only metadata that never arm the debugger observer or
    /// alter `Play` execution.
    #[must_use]
    pub const fn symbols(&self) -> &Symbols {
        &self.symbols
    }

    /// Mutable access to the session's Atari Lynx symbol and source-line tables.
    pub fn symbols_mut(&mut self) -> &mut Symbols {
        &mut self.symbols
    }

    /// Replace the session's Atari Lynx symbol and source-line tables, dropping
    /// any previously bound `SourceLine` rules.
    pub fn set_symbols(&mut self, symbols: Symbols) {
        if let Some(debugger) = &mut self.debugger {
            for id in debugger.obs.drop_source_rules() {
                debugger.invalidate_rule(id);
            }
        }
        self.symbols = symbols;
    }

    /// Import `cc65`/`ca65` `ld65 --dbgfile` symbols and C/assembly source lines.
    ///
    /// # Errors
    /// Unsupported versions, malformed records, or debugger size limits.
    pub fn add_cc65_dbg(&mut self, file: &str, text: &str) -> Result<Vec<String>, String> {
        self.symbols.add_cc65_dbg(file, text)
    }

    /// Import `lyxass`/BLL symbol and equate entries.
    ///
    /// # Errors
    /// Malformed records or debugger size limits.
    pub fn add_lyxass_symbols(&mut self, file: &str, text: &str) -> Result<Vec<String>, String> {
        self.symbols.add_lyxass_symbols(file, text)
    }

    /// Import `newcc65` (`link65`) or `ld65 -m` linker `.map` symbols.
    ///
    /// # Errors
    /// Unrecognized formats, malformed records, or debugger size limits.
    pub fn add_newcc65_map(&mut self, file: &str, text: &str) -> Result<Vec<String>, String> {
        self.symbols.add_newcc65_map(file, text)
    }

    /// Cache referenced source text via `read` for source views and interleaved listings.
    pub fn load_symbol_sources(
        &mut self,
        read: impl FnMut(&str, Option<&str>, usize) -> Result<String, String>,
    ) {
        self.symbols.load_sources(read);
    }

    /// Install a Lynx 65SC02/bus breakpoint or watchpoint with optional
    /// `top-probe` conditional expression, `every`, `once`, or `Mark` action.
    ///
    /// # Errors
    /// Refuses active integrity claims, movie recording, speculative lanes,
    /// invalid address/space targets, or malformed condition syntax.
    pub fn set_lynx_cpu_rule(&mut self, rule: LynxCpuRule) -> Result<RuleId, DebugError> {
        self.allow_mutation()?;
        let (host_rule, entry) = LynxCpuDebugger::compile_cpu_rule(rule, &self.symbols)?;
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
    /// Mikey, Suzy, frame variables, and loaded 65SC02 symbols.
    ///
    /// # Errors
    /// Refuses active integrity claims and propagates syntax or evaluation errors.
    pub fn evaluate_lynx_expression(&self, text: &str) -> Result<i64, DebugError> {
        self.allow_mutation()?;
        lynx_cpu::evaluate_expression(&self.system, &self.symbols, text)
    }

    /// Side-effect-free peek of cartridge ROM or bank RAM by bank (`0..4`),
    /// page (`0..bank.blocks`), and byte offset within that page (`#429`).
    ///
    /// Never advances the `74HC4040` ripple counter or clocks EEPROM pins.
    ///
    /// # Errors
    /// Returns [`DebugError::InvalidTarget`] when `bank` is unused or coordinates
    /// are out of range.
    pub fn lynx_peek_cart_page(
        &self,
        bank: u8,
        page: u16,
        offset: u16,
        out: &mut [u8],
    ) -> Result<usize, DebugError> {
        self.system
            .lynx_peek_cart_page(bank, page, offset, out)
            .ok_or(DebugError::InvalidTarget)
    }

    fn admit_edit(&self) -> Result<(), DebugError> {
        self.allow_mutation()?;
        if self.movie.is_some() || self.speculative {
            return Err(DebugError::Refused);
        }
        Ok(())
    }

    fn finish_memory_mutation(&mut self, applied: AppliedPhysicalWrites, cancel_step: bool) {
        if applied.is_empty() {
            return;
        }
        if applied.iter().any(|(space, _, _)| *space == api::DRAM) {
            self.guest_ram_origin = None;
        }
        let cut = self.cut();
        self.gate.record_outside_write();
        self.prediction = None;
        if let Some(debugger) = &mut self.debugger {
            debugger.invalidate_history();
            if cancel_step {
                debugger.obs.clear_step();
            }
            for (space, address, bytes) in applied {
                debugger
                    .obs
                    .record_external_write(space, address, &bytes, cut);
            }
        }
    }

    fn finish_register_mutation(&mut self, changed: bool) {
        if !changed {
            return;
        }
        self.gate.record_outside_write();
        self.prediction = None;
        if let Some(debugger) = &mut self.debugger {
            debugger.invalidate_history();
            debugger.obs.clear_step();
        }
    }

    pub(super) fn reassert_freezes(&mut self) {
        if !self.memory_tools.has_freezes() {
            return;
        }
        let applied = self.memory_tools.reassert_freezes(&mut self.system);
        self.finish_memory_mutation(applied, false);
    }

    fn cdl_spaces(&self) -> Vec<PhysicalCdlSpace> {
        let mut spaces = vec![PhysicalCdlSpace {
            space: api::DRAM,
            len: 65_536,
            writable: true,
        }];
        if self.system.lynx_peek_boot_rom().is_some() {
            spaces.push(PhysicalCdlSpace {
                space: api::BOOT_ROM,
                len: 512,
                writable: false,
            });
        }
        let rom_len = self.system.lynx_cart_rom_bytes().len();
        if rom_len > 0 {
            spaces.push(PhysicalCdlSpace {
                space: api::CART_ROM,
                len: rom_len,
                writable: false,
            });
        }
        let cart = self.system.lynx_cart_debug();
        if cart.nvram_len > 0 {
            spaces.push(PhysicalCdlSpace {
                space: api::CART_NVRAM,
                len: cart.nvram_len,
                writable: true,
            });
        }
        if cart.eeprom_len > 0 {
            spaces.push(PhysicalCdlSpace {
                space: api::EEPROM,
                len: cart.eeprom_len,
                writable: true,
            });
        }
        spaces
    }

    fn writer_spaces(&self) -> Vec<(AddressSpace, usize)> {
        let mut spaces = vec![(api::DRAM, 65_536)];
        let cart = self.system.lynx_cart_debug();
        if cart.nvram_len > 0 {
            spaces.push((api::CART_NVRAM, cart.nvram_len));
        }
        if cart.eeprom_len > 0 {
            spaces.push((api::EEPROM, cart.eeprom_len));
        }
        spaces
    }

    /// Write one byte to physical DRAM through the workspace mutation contract.
    ///
    /// # Errors
    /// Refuses claims and writes while a movie is recording or speculative.
    pub fn debug_write_dram(&mut self, address: u16, value: u8) -> Result<(), DebugError> {
        self.admit_edit()?;
        let applied = self.memory_tools.edit_memory(
            &mut self.system,
            api::DRAM,
            u64::from(address),
            &[value],
            MutationOrigin::UserEdit,
        )?;
        self.finish_memory_mutation(applied, true);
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
                        location: Some(lynx_cpu::cpu_location(&self.system, &self.symbols)),
                        activity: None,
                    });
                    debugger.obs.clear_step();
                }
            }
            if !stops.is_empty() || field_pause {
                stops.sort_unstable_by_key(|stop| stop.rule_id);
                let mut reason = stopped(cut, cut);
                reason.stops = stops;
                reason.step_pending = debugger.obs.step_pending();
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

impl top_host_api::LynxProbeExt for LynxSession {
    fn lynx_mikey_view(&self) -> Result<LynxMikeyView, DebugError> {
        self.lynx_mikey_panels()
    }

    fn set_lynx_mikey_history(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            return self.open_lynx_mikey_panels();
        }
        let mut flags = self.lynx_collectors();
        flags.remove(LynxCollectorFlags::MIKEY_PANELS);
        self.set_lynx_collectors(flags)
    }

    fn lynx_scb_inspection(&self) -> bool {
        self.lynx_collectors()
            .contains(LynxCollectorFlags::SCB_INSPECTOR)
    }

    fn set_lynx_scb_inspection(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            return self.open_lynx_scb_inspector();
        }
        let mut flags = self.lynx_collectors();
        flags.remove(LynxCollectorFlags::SCB_INSPECTOR);
        self.set_lynx_collectors(flags)
    }

    fn lynx_scb_view(&self) -> Result<Vec<LynxScbLaunch>, DebugError> {
        if !self.lynx_scb_inspection() {
            return Err(DebugError::Unavailable);
        }
        Ok(self
            .lynx_scb_launches()
            .map(|launches| launches.iter().cloned().collect())
            .unwrap_or_default())
    }
}

impl Probe for LynxSession {
    fn lynx_ext(&self) -> Option<&dyn top_host_api::LynxProbeExt> {
        Some(self)
    }

    fn lynx_ext_mut(&mut self) -> Option<&mut dyn top_host_api::LynxProbeExt> {
        Some(self)
    }

    fn evaluate_address(&self, space: AddressSpace, text: &str) -> Result<u64, DebugError> {
        self.allow_mutation()?;
        lynx_cpu::evaluate_address(&self.system, &self.symbols, space, text)
    }

    fn evaluate_expression(&self, master: SourceId, text: &str) -> Result<i64, DebugError> {
        self.allow_mutation()?;
        if !matches!(master, api::CPU | api::SUZY | api::MIKEY) {
            return Err(DebugError::InvalidTarget);
        }
        lynx_cpu::evaluate_expression(&self.system, &self.symbols, text)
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
        let mut spaces = vec![api::DRAM];
        let cart = self.system.lynx_cart_debug();
        if cart.nvram_len > 0 {
            spaces.push(api::CART_NVRAM);
        }
        if cart.eeprom_len > 0 {
            spaces.push(api::EEPROM);
        }
        spaces
    }

    fn memory_search_start(
        &mut self,
        request: MemorySearchRequest,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.allow_mutation()?;
        self.memory_tools.search_start(&self.system, request)
    }

    fn memory_search_refine(
        &mut self,
        refinement: MemorySearchRefinement,
    ) -> Result<MemorySearchSummary, DebugError> {
        self.allow_mutation()?;
        self.memory_tools.search_refine(&self.system, refinement)
    }

    fn memory_search_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<MemorySearchPage, DebugError> {
        self.allow_mutation()?;
        self.memory_tools.search_page(offset, limit)
    }

    fn memory_search_clear(&mut self) -> Result<(), DebugError> {
        self.allow_mutation()?;
        self.memory_tools.search_clear();
        Ok(())
    }

    fn freeze_memory_search_result(
        &mut self,
        revision: &MemorySearchRevision,
        address: u64,
    ) -> Result<u64, DebugError> {
        self.admit_edit()?;
        self.memory_tools
            .freeze_search_result(&self.system, revision, address)
    }

    fn location(&self, master: SourceId) -> Result<Location, DebugError> {
        if master != api::CPU {
            return Err(DebugError::InvalidTarget);
        }
        Ok(lynx_cpu::cpu_location(&self.system, &self.symbols))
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
        let profile = m65sc02::Profile::from_lynx_ii(self.lynx_ii());
        let mut cursor = u16::try_from(pc & 0xffff).unwrap_or(0);
        let mut out = Vec::with_capacity(rows);
        for _ in 0..rows {
            let raw = [
                self.system.lynx_peek(cursor),
                self.system.lynx_peek(cursor.wrapping_add(1)),
                self.system.lynx_peek(cursor.wrapping_add(2)),
            ];
            let (len, text, target) = match m65sc02::decode(cursor, &raw, profile) {
                Some(row) => (
                    row.bytes.len(),
                    row.text,
                    row.target
                        .and_then(|addr| lynx_cpu::resolve_symbol(&self.symbols, u32::from(addr))),
                ),
                None => (1, alloc::format!(".BYTE ${:02X}", raw[0]), None),
            };
            out.push(ListingLine {
                pc: u32::from(cursor),
                bytes: raw[..len].to_vec(),
                label: lynx_cpu::resolve_symbol(&self.symbols, u32::from(cursor)),
                text,
                target,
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

    fn symbol_at(&self, master: SourceId, pc: u32, _bank: Option<u16>) -> Option<(String, u32)> {
        if master != api::CPU {
            return None;
        }
        lynx_cpu::resolve_symbol(&self.symbols, pc)
    }

    fn space_symbol(&self, space: AddressSpace, offset: u64) -> Option<(String, u32)> {
        match space {
            api::BUS | api::DRAM => {
                let pc = u32::try_from(offset).ok().filter(|&addr| addr <= 0xffff)?;
                lynx_cpu::resolve_symbol(&self.symbols, pc)
            }
            api::MIKEY_REGS => {
                let reg = u32::try_from(offset).ok().filter(|&r| r <= 0xff)?;
                lynx_cpu::resolve_symbol(&self.symbols, 0xfd00 | reg)
            }
            api::SUZY_REGS => {
                let reg = u32::try_from(offset).ok().filter(|&r| r <= 0xff)?;
                lynx_cpu::resolve_symbol(&self.symbols, 0xfc00 | reg)
            }
            _ => None,
        }
    }

    fn source_view(
        &self,
        master: SourceId,
        pc: Option<u32>,
        interleaved: bool,
    ) -> Option<SourceView> {
        self.allow_mutation().ok()?;
        if master != api::CPU {
            return None;
        }
        let target_pc = pc.or_else(|| Some(u32::from(self.system.lynx_registers().pc)));
        crate::debug::source::excerpt(
            self.symbols.source_lines_for(Cpu::M65sc02),
            target_pc,
            interleaved,
            |start, rows| self.listing(api::CPU, start, rows),
        )
    }

    /// A held freeze counts because it changes the machine. A memory search does
    /// not, because it only reads.
    fn armed(&self) -> bool {
        self.debugger_armed() || self.memory_tools.has_freezes()
    }

    fn break_at_label(&mut self, name: &str) -> Result<RuleId, DebugError> {
        self.allow_mutation()?;
        let pc = lynx_cpu::lookup_symbol(&self.symbols, name).ok_or(DebugError::InvalidTarget)?;
        self.set_rule(Rule {
            source: api::CPU,
            selector: RuleSelector::Instruction { pc },
        })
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
        let (entry, source_pcs) = LynxCpuDebugger::compile_host_rule(&rule, &self.symbols)?;
        let id = self.allocate_rule_id()?;
        let debugger = self.ensure_debugger()?;
        debugger.obs.insert_rule(id, entry.host_rule.clone());
        if let Some(pcs) = source_pcs {
            debugger.obs.insert_source_pcs(id, pcs);
        }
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
        let (entry, source_pcs) = LynxCpuDebugger::compile_host_rule(&rule, &self.symbols)?;
        let next_id = self.allocate_rule_id()?;
        let debugger = self.ensure_debugger()?;
        let _ = debugger.obs.remove_rule(id);
        debugger.invalidate_rule(id);
        debugger.obs.insert_rule(next_id, entry.host_rule.clone());
        if let Some(pcs) = source_pcs {
            debugger.obs.insert_source_pcs(next_id, pcs);
        }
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
        let mut source_ranges = Vec::new();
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
            StepUnit::Source { master } => {
                if master != api::CPU {
                    return Err(DebugError::InvalidTarget);
                }
                let table = self.symbols.source_lines_for(Cpu::M65sc02);
                if let Some((file, line)) = table.line_for(u32::from(regs.pc)) {
                    if let Some((actual, ranges)) = table.code_at_or_after(file, line)
                        && actual == line
                    {
                        source_ranges.extend(ranges.iter().map(|range| (range.start, range.end)));
                    }
                    (StepGoal::Source { origin_pc: regs.pc }, true)
                } else {
                    (StepGoal::Instruction, false)
                }
            }
            StepUnit::Line => (StepGoal::Line, true),
            StepUnit::Field => (StepGoal::Field, false),
            StepUnit::Beam(_)
            | StepUnit::MariaZone
            | StepUnit::MariaDli
            | StepUnit::BranchAndDelaySlot { .. } => {
                return Err(DebugError::Unsupported);
            }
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
        if !source_ranges.is_empty() {
            debugger.obs.set_source_step_ranges(source_ranges);
        }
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

    fn last_writer_tracking(&self) -> Option<bool> {
        Some(
            self.debugger
                .as_ref()
                .is_some_and(|debugger| debugger.obs.last_writer_tracking()),
        )
    }

    fn set_last_writer_tracking(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.allow_mutation()?;
        if enabled {
            let cut = self.cut();
            let spaces = self.writer_spaces();
            let debugger = self.ensure_debugger()?;
            debugger.obs.set_last_writer_tracking(true, cut, &spaces);
        } else if let Some(debugger) = &mut self.debugger {
            debugger
                .obs
                .set_last_writer_tracking(false, self.system.cut(), &[]);
        }
        Ok(())
    }

    fn last_writer_storage(
        &self,
        space: AddressSpace,
        address: u64,
    ) -> Option<(AddressSpace, u64)> {
        match space {
            api::DRAM => (address < 65_536).then_some((api::DRAM, address)),
            api::BUS => {
                let addr16 = u16::try_from(address).ok()?;
                (self.system.lynx_decode_address(addr16) == LynxMappedTarget::Dram)
                    .then_some((api::DRAM, address))
            }
            api::CART_NVRAM => {
                let len = u64::try_from(self.system.lynx_cart_debug().nvram_len).ok()?;
                (address < len).then_some((api::CART_NVRAM, address))
            }
            api::EEPROM => {
                let len = u64::try_from(self.system.lynx_cart_debug().eeprom_len).ok()?;
                (address < len).then_some((api::EEPROM, address))
            }
            _ => None,
        }
    }

    fn last_writer(&self, storage: AddressSpace, offset: u64) -> Result<LastWriter, DebugError> {
        self.allow_mutation()?;
        if !matches!(storage, api::DRAM | api::CART_NVRAM | api::EEPROM) {
            return Err(DebugError::Unsupported);
        }
        if let Some(debugger) = &self.debugger {
            if debugger.obs.last_writer_tracking() {
                return debugger.obs.tracked_last_writer(storage, offset);
            }
            if storage == api::DRAM
                && let Ok(address) = u16::try_from(offset)
                && let Some(writer) = debugger.obs.scb_last_writer(address)
            {
                return Ok(writer);
            }
        }
        Err(DebugError::Unavailable)
    }

    fn profiler_enabled(&self) -> Option<bool> {
        Some(
            self.debugger
                .as_ref()
                .is_some_and(|debugger| debugger.obs.profiler_enabled()),
        )
    }

    fn set_profiler(&mut self, enabled: bool) -> Result<(), DebugError> {
        self.allow_mutation()?;
        if enabled {
            let debugger = self.ensure_debugger()?;
            debugger.obs.set_profiler_enabled(true);
        } else if let Some(debugger) = &mut self.debugger {
            debugger.obs.set_profiler_enabled(false);
        }
        Ok(())
    }

    fn profiler_view(&self) -> Result<ProfilerView, DebugError> {
        self.allow_mutation()?;
        self.debugger
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .obs
            .profiler_view()
    }

    fn clear_profiler(&mut self) -> Result<(), DebugError> {
        self.allow_mutation()?;
        self.debugger
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .obs
            .clear_profiler()
    }

    fn write(
        &mut self,
        space: AddressSpace,
        address: u64,
        lanes: u8,
        value: u64,
        at: Time,
    ) -> Result<(), DebugError> {
        self.admit_edit()?;
        let cut = self.cut();
        if at.domain != cut.domain || at.edge > cut.edge {
            return Err(DebugError::InvalidTarget);
        }
        if at.edge < cut.edge {
            return Err(DebugError::Refused);
        }
        if lanes != 1 || value > 0xff {
            return Err(DebugError::InvalidTarget);
        }
        let byte = u8::try_from(value).map_err(|_| DebugError::InvalidTarget)?;
        let applied = self.memory_tools.edit_memory(
            &mut self.system,
            space,
            address,
            &[byte],
            MutationOrigin::GdbWrite,
        )?;
        self.finish_memory_mutation(applied, true);
        Ok(())
    }

    fn write_bytes(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
        at: Time,
    ) -> Result<(), DebugError> {
        self.admit_edit()?;
        let cut = self.cut();
        if at.domain != cut.domain || at.edge > cut.edge {
            return Err(DebugError::InvalidTarget);
        }
        if at.edge < cut.edge {
            return Err(DebugError::Refused);
        }
        let applied = self.memory_tools.edit_memory(
            &mut self.system,
            space,
            address,
            bytes,
            MutationOrigin::GdbWrite,
        )?;
        self.finish_memory_mutation(applied, true);
        Ok(())
    }

    fn edit_memory(
        &mut self,
        space: AddressSpace,
        address: u64,
        bytes: &[u8],
    ) -> Result<(), DebugError> {
        self.admit_edit()?;
        let applied = self.memory_tools.edit_memory(
            &mut self.system,
            space,
            address,
            bytes,
            MutationOrigin::UserEdit,
        )?;
        self.finish_memory_mutation(applied, true);
        Ok(())
    }

    fn undo_mutation(&mut self) -> Result<(), DebugError> {
        self.admit_edit()?;
        let applied = self.memory_tools.undo_redo(&mut self.system, true)?;
        if applied.is_empty() {
            self.finish_register_mutation(true);
        } else {
            self.finish_memory_mutation(applied, true);
        }
        Ok(())
    }

    fn redo_mutation(&mut self) -> Result<(), DebugError> {
        self.admit_edit()?;
        let applied = self.memory_tools.undo_redo(&mut self.system, false)?;
        if applied.is_empty() {
            self.finish_register_mutation(true);
        } else {
            self.finish_memory_mutation(applied, true);
        }
        Ok(())
    }

    fn mutation_transcript(&self) -> Option<TranscriptView> {
        self.allow_mutation().ok()?;
        Some(self.memory_tools.transcript(&self.system))
    }

    fn poke_registers(&mut self, pokes: &[RegisterPoke]) -> Result<(), DebugError> {
        self.admit_edit()?;
        let changed = self.memory_tools.poke_registers(&mut self.system, pokes)?;
        self.finish_register_mutation(changed);
        Ok(())
    }

    fn add_freeze(
        &mut self,
        space: AddressSpace,
        address: u64,
        len: u64,
    ) -> Result<u64, DebugError> {
        self.admit_edit()?;
        self.memory_tools
            .add_freeze(&self.system, space, address, len)
    }

    fn remove_freeze(&mut self, id: u64) -> Result<(), DebugError> {
        self.allow_mutation()?;
        self.memory_tools.remove_freeze(id)
    }

    fn freezes(&self) -> Vec<FreezeEntry> {
        self.memory_tools.freezes()
    }

    fn clear_freezes(&mut self) -> Result<(), DebugError> {
        self.allow_mutation()?;
        self.memory_tools.clear_freezes();
        Ok(())
    }

    fn cdl_config(&self) -> Option<CdlConfig> {
        self.debugger
            .as_ref()
            .and_then(|debugger| debugger.obs.cdl_config())
    }

    fn set_cdl_logging(&mut self, config: Option<CdlConfig>) -> Result<(), DebugError> {
        self.allow_mutation()?;
        if let Some(cfg) = config {
            if !cfg.cpus.is_valid_for(api::CPU_MASK) {
                return Err(DebugError::InvalidTarget);
            }
            let spaces = self.cdl_spaces();
            let debugger = self.ensure_debugger()?;
            debugger.obs.set_cdl_config(Some(cfg), &spaces);
        } else if let Some(debugger) = &mut self.debugger {
            debugger.obs.set_cdl_config(None, &[]);
        }
        Ok(())
    }

    fn cdl_read(
        &self,
        space: AddressSpace,
        offset: u64,
        len: usize,
    ) -> Result<Vec<CdlFlags>, DebugError> {
        self.allow_mutation()?;
        self.debugger
            .as_ref()
            .ok_or(DebugError::Unavailable)?
            .obs
            .cdl_read(space, offset, len)
    }

    fn cdl_summary(&self) -> Result<CdlSummary, DebugError> {
        self.allow_mutation()?;
        Ok(self
            .debugger
            .as_ref()
            .map_or_else(CdlSummary::default, |debugger| debugger.obs.cdl_summary()))
    }

    fn clear_cdl(&mut self) -> Result<(), DebugError> {
        self.allow_mutation()?;
        self.debugger
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .obs
            .clear_cdl()
    }

    fn cdl_export_source(&self) -> Result<String, DebugError> {
        LynxSession::cdl_export_source(self)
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

    fn lynx_faults_tracking(&self) -> Option<bool> {
        Some(
            self.lynx_collectors()
                .contains(LynxCollectorFlags::GUEST_DIAGNOSTICS),
        )
    }

    fn set_lynx_faults(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            self.open_lynx_guest_diagnostics()
        } else {
            let mut flags = self.lynx_collectors();
            flags.remove(LynxCollectorFlags::GUEST_DIAGNOSTICS);
            self.set_lynx_collectors(flags)
        }
    }

    fn lynx_faults_view(&self) -> Result<top_host_api::GuestFaultsView, DebugError> {
        self.allow_mutation()?;
        self.debugger
            .as_ref()
            .and_then(|debugger| debugger.obs.guest_view())
            .ok_or(DebugError::Unavailable)
    }

    fn clear_lynx_faults(&mut self) -> Result<(), DebugError> {
        self.allow_mutation()?;
        self.debugger
            .as_mut()
            .ok_or(DebugError::Unavailable)?
            .obs
            .clear_guest()
    }

    fn lynx_audio_supported(&self) -> bool {
        true
    }

    fn lynx_audio_view(&self) -> Result<LynxAudioView, DebugError> {
        self.lynx_audio_panel()
    }

    fn set_lynx_audio_panel(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            return self.open_lynx_audio_panel();
        }
        let mut flags = self.lynx_collectors();
        flags.remove(LynxCollectorFlags::AUDIO_PANEL);
        self.set_lynx_collectors(flags)
    }

    fn set_lynx_audio_mix(&mut self, mix: LynxAudioMix) -> Result<(), DebugError> {
        self.gate.check().map_err(|_| DebugError::Refused)?;
        let monitor = self
            .debugger
            .as_mut()
            .and_then(|debugger| debugger.obs.audio.as_mut())
            .ok_or(DebugError::Refused)?;
        monitor.mix = mix;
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

    fn lynx_events_tracking(&self) -> Option<bool> {
        Some(Self::lynx_events_tracking(self))
    }

    fn set_lynx_events(&mut self, enabled: bool) -> Result<(), DebugError> {
        Self::set_lynx_events(self, enabled)
    }

    fn lynx_events_view(&self) -> Result<LynxEventsView, DebugError> {
        Self::lynx_events_view(self)
    }

    fn clear_lynx_events(&mut self) -> Result<(), DebugError> {
        Self::clear_lynx_events(self)
    }
}

pub(super) fn run(
    system: &mut System<Lynx>,
    inspect: &mut Inspect<Mux>,
    symbols: &Symbols,
    target: Time,
    states: &mut States,
    writer: &mut FieldWriter<'_>,
    pcm: &mut Pcm,
) -> Option<StopReason> {
    inspect.obs.prepare_scb(system.cut());
    if let Some(audio) = &mut inspect.obs.audio {
        audio.prepare(system.cut().edge, system.lynx_pcm_index());
    }
    let observe_events = inspect
        .obs
        .collectors()
        .contains(LynxCollectorFlags::EVENT_VIEWER);
    if observe_events {
        inspect
            .obs
            .prepare_events(system.cut(), LynxTailState::sample(system));
    }
    let endpoint = states
        .endpoint
        .as_mut()
        .expect("attached Lynx debugger has an endpoint slot");
    let observe_mikey = inspect
        .obs
        .collectors()
        .contains(LynxCollectorFlags::MIKEY_PANELS);
    loop {
        let from = system.cut();
        let line_goal = inspect.obs.step().and_then(|step| {
            (step.goal == StepGoal::Line)
                .then(|| lynx_cpu::predict_next_line_edge(system).map(|edge| (step, edge)))
                .flatten()
        });
        let run_target = match line_goal {
            Some((_, line_cut)) if line_cut.edge <= target.edge => line_cut,
            _ => target,
        };
        match system.run_lynx_stoppable_observed(
            inspect,
            run_target,
            &mut states.recovery,
            endpoint,
            writer,
            pcm,
            observe_mikey,
            observe_events,
        ) {
            top_core::RunOutcome::Reached(cut) => {
                inspect
                    .obs
                    .commit_pending(from, cut, LynxTailState::sample(system));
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
                inspect
                    .obs
                    .commit_pending(from, cut, LynxTailState::sample(system));
                inspect.resume.replace(&stops);
                let mut outcome =
                    lynx_cpu::project_stops(system, &mut inspect.obs, symbols, stops, cut);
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
                    reason.step_pending = inspect.obs.step_pending();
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

#[cfg(test)]
mod mikey_tests {
    use core::num::NonZeroU64;

    use top_core::{
        cartridge::lynx::{ResolveOptions, resolve},
        lynx::LynxConfig,
    };
    use top_host_api::{LynxPaletteChange, StateContext};
    use top_state::Get;

    use super::*;
    use crate::{IntegrityClaim, lynx::LynxInitialSaves};

    const PALETTE: u16 = 0xfda3;
    const MARKER: u16 = 0x0081;
    // Five seven-byte field headers, four bytes, and one u32 per timer.
    const TIMER_LEN: usize = 5 * 7 + 4 + 4;

    fn fixture() -> LynxSession {
        let code = [
            0x78, // Keep the CPU on the fixture while Mikey asserts UART IRQ.
            0xa9, 0x10, 0x8d, 0x9c, 0xfd, // Turbo UART.
            0xa9, 0xc4, 0x8d, 0x8c, 0xfd, // RX and TX IRQ enables, TXOPEN.
            0xa9, 0xa5, 0x8d, 0x8d, 0xfd, // Queue a byte via local loopback.
            0xa9, 0x0a, 0x8d, 0x8a, 0xfd, // CAD and REST outputs.
            0x8d, 0x8b, 0xfd, // Both output latches high.
            0xad, 0x0a, 0xfd, 0xc9, 0x50, 0xd0, 0xf9, // Wait for a visible line.
            0xad, 0x02, 0xfd, 0xc9, 0x31, 0xb0, 0xf9, // Wait until mid-line.
            0xa9, 0x5a, 0x8d, 0x8d, 0xfd, // Start a second TX byte.
            0xea, 0xea, 0xea, // Allow the shifters to start before the palette write.
            0xa9, 0xc7, 0x8d, 0xa3, 0xfd, // Green nibble changes from 0 to 7.
            0xa9, 0xd7, 0x8d, 0xa3, 0xfd, // Same effective color.
            0xa9, 0x02, 0x8d, 0x1a, 0xfd, // TIM6CNT = 2.
            0x8d, 0x1b, 0xfd, // Clock Timer 6 once through CTLB.
            0x85, 0x81, // Stop before this marker to inspect the retained writes.
            0x80, 0xfe,
        ];
        let len = u16::try_from(10 + code.len()).unwrap().to_be_bytes();
        let mut bll = vec![0x80, 8, 2, 0, len[0], len[1], b'B', b'S', b'9', b'3'];
        bll.extend_from_slice(&code);
        let cart = resolve(&bll, ResolveOptions::default()).unwrap();
        LynxSession::boot(
            &cart,
            LynxConfig::default(),
            None,
            LynxInitialSaves::default(),
            None,
            NonZeroU64::MIN,
        )
        .unwrap()
    }

    fn chunk(file: &[u8], tag: [u8; 4]) -> &[u8] {
        // Skip the 9-byte session prefix and the 22-byte TOPS envelope.
        let mut rest = &file[31..];
        loop {
            let frame = Get::get::<23>(&mut rest).unwrap();
            let version = u16::from_be_bytes(frame[9..11].try_into().unwrap());
            let len = u32::from_be_bytes(frame[19..23].try_into().unwrap()) as usize;
            if frame[..4] == tag {
                assert_eq!(version, 1);
                return &rest[..len];
            }
            rest = &rest[len + 8..];
        }
    }

    fn scalar(fields: &[u8], id: u16) -> &[u8] {
        let mut rest = fields;
        loop {
            let header = Get::get::<7>(&mut rest).unwrap();
            let len = u32::from_be_bytes(header[3..7].try_into().unwrap()) as usize;
            if u16::from_be_bytes([header[0], header[1]]) == id {
                return &rest[..len];
            }
            rest = &rest[len..];
        }
    }

    #[allow(clippy::too_many_lines)] // Compare each exposed raw field against its persisted bytes.
    fn assert_chunks(file: &[u8], panel: &LynxMikeyView) {
        let miky = chunk(file, *b"MIKY");
        let timers = scalar(miky, 1);
        assert_eq!(timers.len(), panel.timers.len() * TIMER_LEN);
        for (row, fields) in panel.timers.iter().zip(timers.chunks_exact(TIMER_LEN)) {
            assert_eq!(scalar(fields, 1), [row.bkup]);
            assert_eq!(scalar(fields, 2), [row.ctla]);
            assert_eq!(scalar(fields, 3), [row.cnt]);
            assert_eq!(scalar(fields, 4), [row.ctlb]);
            assert_eq!(scalar(fields, 5), row.queued_links.to_be_bytes());
        }
        assert_eq!(scalar(miky, 2), panel.prescaler_phase.to_be_bytes());
        assert_eq!(scalar(miky, 3), [panel.interrupts.intrst]);
        assert_eq!(scalar(miky, 3), [panel.interrupts.intset]);
        assert_eq!(scalar(miky, 4), [panel.interrupts.timer_mask]);
        assert_eq!(scalar(miky, 5), [panel.gpio.iodir]);
        assert_eq!(scalar(miky, 6), [panel.gpio.iodat]);

        let lxlc = chunk(file, *b"LXLC");
        let lcd = panel.lcd;
        for (id, value) in [
            (1, lcd.dispctl),
            (2, lcd.pbkup),
            (12, u8::from(lcd.visible)),
            (13, lcd.line),
            (14, lcd.visible_lines),
            (16, lcd.burst_group),
            (17, lcd.pixel),
            (18, u8::from(lcd.rest)),
            (20, u8::from(lcd.blanked)),
        ] {
            assert_eq!(scalar(lxlc, id), [value]);
        }
        for (id, value) in [
            (3, lcd.dispadr),
            (4, lcd.latched_dispadr),
            (5, lcd.dma_address),
        ] {
            assert_eq!(scalar(lxlc, id), value.to_be_bytes());
        }
        assert_eq!(scalar(lxlc, 11), lcd.line_ticks_elapsed.to_be_bytes());
        for (i, color) in panel.palette.iter().enumerate() {
            assert_eq!(
                color.gbr,
                u16::from_be_bytes([scalar(lxlc, 6)[i], scalar(lxlc, 7)[i]])
            );
        }

        let lxua = chunk(file, *b"LXUA");
        let uart = panel.uart;
        for (id, value) in [
            (1, uart.control),
            (2, u8::from(uart.turbo)),
            (3, uart.divider),
            (6, uart.tx_ready_delay),
            (8, u8::from(uart.staged_tx_high)),
            (9, uart.rx_next),
            (12, uart.rx_len),
            (15, u8::from(uart.overrun)),
        ] {
            assert_eq!(scalar(lxua, id), [value]);
        }
        assert_eq!(scalar(lxua, 4)[0], u8::from(uart.tx_busy));
        assert_eq!(
            scalar(lxua, 5),
            [u8::from(uart.tx_hold.is_some()), uart.tx_hold.unwrap_or(0)]
        );
        let head = scalar(lxua, 13);
        assert_eq!(scalar(head, 1), [uart.serdat]);
        assert_eq!(scalar(head, 2), [uart.rx_head_flags]);
        assert_eq!(scalar(head, 3), uart.rx_head_echo_hold.to_be_bytes());
        let hold = scalar(lxua, 14);
        assert_eq!(scalar(hold, 1), [uart.rx_hold_data]);
        assert_eq!(scalar(hold, 2), [uart.rx_hold_flags]);
    }

    #[test]
    fn lynx_mikey_panels_match_chunks_and_observe_palette_without_mutation() {
        let mut plain = fixture();
        let mut observed = fixture();
        observed.open_lynx_mikey_panels().unwrap();
        observed.attach_debugger(PALETTE).unwrap();

        // Advance the reference through the same complete fields before the stop.
        let stop = (0..3)
            .find_map(|_| match observed.run_interval() {
                Ok(_) => {
                    plain.run_interval().unwrap();
                    None
                }
                Err(stop) => Some(stop),
            })
            .expect("fixture reached its timed palette write");
        assert!(!stop.stops.is_empty());

        let before_state = observed.save_bytes(StateContext::File).unwrap();
        let before_hash = observed.state_hash().unwrap();
        let before = observed.lynx_mikey_panels().unwrap();
        assert_chunks(&before_state, &before);
        assert!(before.lcd.visible && before.lcd.line > 0);
        assert!((1..160).contains(&before.lcd.pixel));
        assert!(before.uart.tx_busy && before.uart.rx_next > 0);
        assert_eq!(before.uart.serdat, 0xa5);
        assert_eq!(before.uart.rx_len, 1);
        assert!(before.history.as_ref().unwrap().palette_changes.is_empty());
        assert_eq!(observed.lynx_mikey_panels().unwrap(), before);
        assert_eq!(observed.state_hash().unwrap(), before_hash);
        assert_eq!(
            observed.save_bytes(StateContext::File).unwrap(),
            before_state
        );

        // Default BLL timing is 159 * 16 ticks per line. Phase 2 executes
        // before this Phase 7 palette write, including a same-tick pixel.
        let next_pixel_due = (159 * 16 - 1920) + u32::from(before.lcd.pixel) * 12;
        let expected = LynxPaletteChange {
            tick: before.cut.edge,
            line: before.lcd.line,
            pixel: before.lcd.pixel + u8::from(before.lcd.line_ticks_elapsed >= next_pixel_due),
            index: 3,
            old_gbr: 0,
            new_gbr: 0x700,
        };
        let mut checkpoint = observed.checkpoint().unwrap();
        observed.attach_debugger(MARKER).unwrap();
        let stop = observed.run_interval().unwrap_err();
        assert!(stop.cut.edge > expected.tick);
        let after = observed.lynx_mikey_panels().unwrap();
        assert_chunks(&observed.save_bytes(StateContext::File).unwrap(), &after);
        let history = after.history.unwrap();
        assert_eq!(history.palette_changes, [expected]);
        assert_eq!(after.palette[3].rgb888, [0, 119, 0]);
        assert!(!history.timer_ticks.is_empty());
        assert!(
            history
                .timer_ticks
                .iter()
                .all(|sample| sample.tick < after.cut.edge)
        );
        assert!(
            history
                .timer_ticks
                .iter()
                .any(|sample| sample.borrowed & 1 != 0)
        );

        assert_eq!(after.timers[6].cnt, 1);
        assert!(
            history.timer_ticks.iter().any(|sample| {
                sample.software && sample.clocked == 1 << 6 && sample.borrowed == 0
            })
        );

        observed.restore_checkpoint(&mut checkpoint).unwrap();
        assert!(
            observed
                .lynx_mikey_panels()
                .unwrap()
                .history
                .unwrap()
                .palette_changes
                .is_empty()
        );
        observed.attach_debugger(MARKER).unwrap();
        let _ = observed.run_interval().unwrap_err();
        assert_eq!(
            observed
                .lynx_mikey_panels()
                .unwrap()
                .history
                .unwrap()
                .palette_changes,
            [expected]
        );

        observed.detach_debugger();
        observed.open_lynx_mikey_panels().unwrap();
        plain.run_interval().unwrap();
        observed.run_interval().unwrap();
        assert_eq!(observed.cut(), plain.cut());
        assert!(observed.digests().is_some());
        assert_eq!(observed.digests(), plain.digests());
        assert_eq!(observed.state_hash().unwrap(), plain.state_hash().unwrap());
    }

    #[test]
    fn lynx_open_mikey_panels_leaves_claim_and_preserves_other_collectors() {
        let mut session = fixture();
        session.gate.enter(IntegrityClaim::Hardcore);
        assert_eq!(session.lynx_mikey_panels(), Err(DebugError::Refused));
        assert_eq!(
            session.set_lynx_collectors(LynxCollectorFlags::MIKEY_PANELS),
            Err(DebugError::Refused)
        );
        session.open_lynx_mikey_panels().unwrap();
        assert!(session.allow_mutation().is_ok());
        session
            .set_lynx_collectors(LynxCollectorFlags::BUS_TRACE)
            .unwrap();
        assert!(session.lynx_mikey_panels().unwrap().history.is_none());
        session.open_lynx_mikey_panels().unwrap();
        assert!(
            session
                .lynx_collectors()
                .contains(LynxCollectorFlags::BUS_TRACE)
        );
        assert!(session.lynx_mikey_panels().unwrap().history.is_some());
    }

    #[test]
    fn lynx_cdl_export_refuses_an_active_integrity_claim() {
        let mut session = fixture();
        session
            .set_cdl_logging(Some(CdlConfig {
                cpus: api::CPU_MASK,
            }))
            .unwrap();
        assert!(session.cdl_export_source().is_ok());
        for claim in [
            IntegrityClaim::Hardcore,
            IntegrityClaim::Ranked,
            IntegrityClaim::Verify,
        ] {
            session.enter_test_claim(claim);
            assert_eq!(Probe::cdl_export_source(&session), Err(DebugError::Refused));
            session.leave_integrity_claim();
        }
    }
}
