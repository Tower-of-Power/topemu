// SPDX-License-Identifier: MPL-2.0
//! Shared NES / Famicom / Dendy OAM and DMC DMA arbiter with deterministic
//! scripted DMC requester (`S-NES-SYS` §§2–6, `S-NES-APU` §4 items 4/6, ADR-0029 §4).
//!
//! # Arbitration and timing contract
//!
//! - **Read-only halt cycles:** Both DMA units stall the CPU strictly on
//!   eligible read cycles (`Proposal::would_read_now()`). CPU write cycles
//!   (including RMW dummy+final writes and interrupt stack pushes) always
//!   proceed without calling `Cpu::hold()`.
//! - **GET / PUT alignment:** CPU cycles alternate GET (`is_put == false`) and
//!   PUT (`is_put == true`). OAM DMA (`$4014` write) halts on the first
//!   eligible read, inserts a PUT alignment idle only when the halt occupied a
//!   GET (`513` cycles on PUT halt, `514` cycles on GET halt), and then runs
//!   256 `(GET read $XX00..$XXFF, PUT write $2004)` pairs.
//! - **DMC Load, Reload, and Disable/Abort:**
//!   - `DmcRequestKind::Load` (`$4015.4 = 1`) counts down `4` CPU cycles from a
//!     GET write or `3` CPU cycles from a PUT write so the first halt attempt
//!     lands on a GET cycle (`G/P/G`, `3` cycles when unblocked).
//!   - `DmcRequestKind::Reload` (playback buffer emptied on GET handoff)
//!     attempts halt immediately on the following cycle (normally PUT,
//!     `P/G/P/G`, `4` cycles when unblocked; `G/P/G`, `3` cycles if delayed by
//!     one write cycle).
//!   - Disable (`$4015.4 = 0`) counts down `2` CPU cycles from a GET write or
//!     `3` CPU cycles from a PUT write, then aborts any DMC request that has
//!     not yet passed its halt cycle (`0` stolen cycles before halt, `1` stolen
//!     cycle immediately after halt).
//! - **Priority (`DMC > OAM > CPU`):** DMC setup (halt/dummy/align) overlaps
//!   active OAM DMA cycles. When both engines request a GET cycle, DMC takes
//!   it; OAM retains its source index and skips the paired PUT (`+2` cycles
//!   normally, `+1` on penultimate OAM PUT, `+3` on final OAM PUT).
//! - **Repeated-read I/O strobes & `$4000–$401F` split-register decode:**
//!   Halt, dummy, and alignment cycles repeat the held CPU read at
//!   `held_addr`, triggering real side effects on `$2002`, `$2007`, `$4015`
//!   (internal-only; does not update external `open_bus`), `$4016`, and
//!   `$4017`. On a DMA GET (OAM Read or DMC Read) while `held_addr` lies in
//!   `$4000–$401F`, internal address `0x4000 | (dma_addr & 0x001F)` is decoded
//!   simultaneously: `$4015` returns internal APU status and acknowledges Frame
//!   IRQ; `$4016`/`$4017` (on non-PAL profiles) activates controller `/OE` and
//!   bitwise-ANDs driven controller bits with the external DMA byte.
//! - **PAL `RP2A07` gating:** Initial halt requires `Proposal::logical_sync`
//!   (opcode fetch, including discarded interrupt/reset opcode fetch). Once
//!   held, the opcode fetch stays qualified across overlapping OAM/DMC DMA.
//!   PAL DMA-get controller clocks are suppressed during split decode while
//!   retaining the halt read (`S-NES-SYS` §5, `U-1101`).

use alloc::{boxed::Box, vec::Vec};

use top_6502::Proposal;
use top_state::{MemBlock, Pod, StateError};

use super::{
    AudioStrobe, CpuBusOp, NesBoard, NesBoardTrait, apu_stub::ApuFrameState, joy::JoyPortsState,
    ppu_regs::PpuRegs, profile::NesConsoleProfile,
};

/// Observation master ID for the Ricoh 6502 CPU.
pub const NES_MASTER_CPU: u8 = 0;
/// Observation master ID for the `$4014` OAM DMA engine.
pub const NES_MASTER_OAM_DMA: u8 = 1;
/// Observation master ID for the APU DMC DMA engine.
pub const NES_MASTER_DMC_DMA: u8 = 2;

/// OAM DMA phase: idle.
pub const OAM_IDLE: u8 = 0;
/// OAM DMA phase: armed by `$4014` write, waiting for halt cycle.
pub const OAM_PENDING: u8 = 1;
/// OAM DMA phase: halted, waiting for GET cycle to read `$XX00 + oam_index`.
pub const OAM_NEED_READ: u8 = 2;
/// OAM DMA phase: byte latched, waiting for PUT cycle to write `$2004`.
pub const OAM_NEED_WRITE: u8 = 3;

/// DMC DMA phase: idle.
pub const DMC_IDLE: u8 = 0;
/// DMC DMA phase: `$4015.4 = 1` load countdown running before halt request.
pub const DMC_LOAD_DELAY: u8 = 1;
/// DMC DMA phase: requesting halt cycle.
pub const DMC_PENDING: u8 = 2;
/// DMC DMA phase: halt cycle completed; dummy cycle next (abort yields 1 stolen cycle).
pub const DMC_DUMMY: u8 = 3;
/// DMC DMA phase: dummy cycle completed; waiting for GET cycle to read sample byte.
pub const DMC_READY: u8 = 4;

/// Kind of DMC DMA fetch submitted to [`DmaArbiter`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum DmcRequestKind {
    /// `$4015.4 = 1` load DMA (`+4` CPU cycles from GET write, `+3` from PUT write).
    Load = 0,
    /// Playback buffer-empty reload DMA (attempts halt on the next cycle, normally PUT).
    Reload = 1,
}

/// Completed DMC DMA fetch delivered back to the APU or test harness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmcTransfer {
    /// Physical 16-bit address driven on the DMC GET cycle (`$8000–$FFFF`).
    pub address: u16,
    /// Sample byte observed on the data bus after any `$4000–$401F` split decode.
    pub byte: u8,
    /// CPU `M2` cycle index on which the DMC GET read executed.
    pub m2_cycle: u64,
}

/// Classification of one CPU bus cycle arbitrated by [`DmaArbiter`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmaStepOutcome {
    /// No DMA claimed this cycle; the CPU proceeds normally.
    CpuGranted,
    /// DMA held the CPU and strobed `held_addr` (halt, dummy, or PUT align idle).
    RepeatedRead {
        /// Held CPU `pin_address` strobed on the bus.
        held_addr: u16,
        /// Whether the OAM DMA engine was active on this cycle.
        oam_active: bool,
        /// Whether the DMC DMA engine was active on this cycle.
        dmc_active: bool,
    },
    /// OAM DMA performed a GET read from `src_addr`.
    OamRead {
        /// Source address `$XX00..=$XXFF`.
        src_addr: u16,
        /// Resulting byte latched for the paired `$2004` write.
        byte: u8,
    },
    /// OAM DMA performed a PUT write to `$2004`.
    OamWrite {
        /// Byte written to `$2004`.
        byte: u8,
        /// OAM index (`0..=255`) transferred in this pair.
        index: u8,
    },
    /// DMC DMA performed its GET sample fetch (preempting OAM if both wanted GET).
    DmcRead(DmcTransfer),
}

impl DmaStepOutcome {
    /// CPU address on the external bus, if DMA owned the cycle.
    pub(super) const fn bus_address(self) -> Option<u16> {
        match self {
            Self::CpuGranted => None,
            Self::RepeatedRead { held_addr, .. } => Some(held_addr),
            Self::OamRead { src_addr, .. } => Some(src_addr),
            Self::OamWrite { .. } => Some(0x2004),
            Self::DmcRead(transfer) => Some(transfer.address),
        }
    }
}

/// Action fired by a [`ScriptedDmcEvent`] at its scheduled `M2` cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptedDmcAction {
    /// Submit a [`DmcRequestKind::Load`] request (applies GET `+4` / PUT `+3` delay).
    Load { address: u16 },
    /// Submit a [`DmcRequestKind::Reload`] request (first halt attempt on `m2_cycle`).
    Reload { address: u16 },
    /// Schedule a DMC disable countdown (applies GET `+2` / PUT `+3` delay, then aborts).
    Disable,
    /// Immediately deliver a DMC abort signal at the start of `m2_cycle`.
    Abort,
}

/// One deterministic event in a [`ScriptedDmcRequester`] timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptedDmcEvent {
    /// CPU `M2` cycle index on which this action fires.
    pub m2_cycle: u64,
    /// DMC arbiter action to submit.
    pub action: ScriptedDmcAction,
}

impl ScriptedDmcEvent {
    /// Schedule a DMC Load request (`+4` GET / `+3` PUT) at `m2_cycle`.
    #[must_use]
    pub const fn load(m2_cycle: u64, address: u16) -> Self {
        Self {
            m2_cycle,
            action: ScriptedDmcAction::Load { address },
        }
    }

    /// Schedule a DMC Reload request whose first halt attempt lands on `m2_cycle`.
    #[must_use]
    pub const fn reload(m2_cycle: u64, address: u16) -> Self {
        Self {
            m2_cycle,
            action: ScriptedDmcAction::Reload { address },
        }
    }

    /// Schedule a DMC disable countdown (`+2` GET / `+3` PUT) starting on `m2_cycle`.
    #[must_use]
    pub const fn disable(m2_cycle: u64) -> Self {
        Self {
            m2_cycle,
            action: ScriptedDmcAction::Disable,
        }
    }

    /// Schedule an immediate DMC abort at the start of `m2_cycle`.
    #[must_use]
    pub const fn abort(m2_cycle: u64) -> Self {
        Self {
            m2_cycle,
            action: ScriptedDmcAction::Abort,
        }
    }
}

/// Deterministic, zero-allocation-in-hot-step scripted DMC DMA requester
/// for `#591` arbitration tests and fixtures prior to full APU wiring (`#610`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptedDmcRequester {
    events: Box<[ScriptedDmcEvent]>,
}

impl ScriptedDmcRequester {
    /// Construct a requester from a vector of events, stably sorted by `m2_cycle`.
    #[must_use]
    pub fn new(mut events: Vec<ScriptedDmcEvent>) -> Self {
        events.sort_by_key(|ev| ev.m2_cycle);
        Self {
            events: events.into_boxed_slice(),
        }
    }

    /// Construct a requester from a slice of events, stably sorted by `m2_cycle`.
    #[must_use]
    pub fn from_slice(events: &[ScriptedDmcEvent]) -> Self {
        Self::new(Vec::from(events))
    }

    /// Ordered scripted events owned by this requester.
    #[must_use]
    pub fn events(&self) -> &[ScriptedDmcEvent] {
        &self.events
    }
}

/// Serializable scalar state of the shared NES OAM / DMC DMA arbiter.
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct DmaState {
    #[id(1)]
    pub oam_phase: u8,
    #[id(2)]
    pub oam_page: u8,
    #[id(3)]
    pub oam_index: u8,
    #[id(4)]
    pub oam_latch: u8,
    #[id(5)]
    pub dmc_phase: u8,
    #[id(6)]
    pub dmc_load_delay: u8,
    #[id(7)]
    pub dmc_disable_delay: u8,
    #[id(8)]
    pub dmc_addr: u16,
    #[id(9)]
    pub held_addr: u16,
    #[id(10)]
    pub dmc_sample_ready: bool,
    #[id(11)]
    pub dmc_last_byte: u8,
    #[id(12)]
    pub dmc_last_addr: u16,
    #[id(13)]
    pub dmc_last_m2_cycle: u64,
    /// Bit 0 = `/OE1` (`$4016`) held low on previous bus cycle;
    /// bit 1 = `/OE2` (`$4017`) held low on previous bus cycle.
    #[id(14)]
    pub oe_active: u8,
    /// Index of the next unconsumed event in an attached [`ScriptedDmcRequester`].
    #[id(15)]
    pub script_cursor: u32,
}

impl DmaState {
    /// Deterministic cold power-on DMA arbiter state.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            oam_phase: OAM_IDLE,
            oam_page: 0,
            oam_index: 0,
            oam_latch: 0,
            dmc_phase: DMC_IDLE,
            dmc_load_delay: 0,
            dmc_disable_delay: 0,
            dmc_addr: 0xc000,
            held_addr: 0,
            dmc_sample_ready: false,
            dmc_last_byte: 0,
            dmc_last_addr: 0,
            dmc_last_m2_cycle: 0,
            oe_active: 0,
            script_cursor: 0,
        }
    }

    /// Clear active DMA transfers, pending countdowns, and `/OE` latches on warm reset
    /// (`S-NES-SYS` §6).
    pub fn reset_warm(&mut self) {
        self.oam_phase = OAM_IDLE;
        self.oam_index = 0;
        self.oam_latch = 0;
        self.dmc_phase = DMC_IDLE;
        self.dmc_load_delay = 0;
        self.dmc_disable_delay = 0;
        self.held_addr = 0;
        self.dmc_sample_ready = false;
        self.oe_active = 0;
    }

    /// Validate DMA scalar invariants before committing a restored snapshot.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if phase tags, delays, or `/OE` bits are invalid.
    pub fn validate(&self) -> Result<(), StateError> {
        let load_consistent = (self.dmc_phase == DMC_LOAD_DELAY) == (self.dmc_load_delay > 0);
        if self.oam_phase > OAM_NEED_WRITE
            || self.dmc_phase > DMC_READY
            || self.dmc_load_delay > 4
            || self.dmc_disable_delay > 3
            || (self.oe_active & !0x03) != 0
            || !load_consistent
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Whether OAM DMA is armed or actively transferring.
    #[must_use]
    pub const fn oam_active(&self) -> bool {
        self.oam_phase != OAM_IDLE
    }

    /// Whether DMC DMA is requesting halt or actively transferring (excludes load countdown).
    #[must_use]
    pub const fn dmc_active(&self) -> bool {
        self.dmc_phase >= DMC_PENDING
    }

    /// Whether DMC DMA is either counting down a load delay or actively requesting/running.
    #[must_use]
    pub const fn dmc_busy(&self) -> bool {
        self.dmc_phase != DMC_IDLE
    }

    /// Whether either DMA engine has already halted the CPU on an eligible read cycle.
    #[must_use]
    pub const fn is_halted(&self) -> bool {
        matches!(self.oam_phase, OAM_NEED_READ | OAM_NEED_WRITE)
            || matches!(self.dmc_phase, DMC_DUMMY | DMC_READY)
    }

    /// Whether at least one DMA engine currently wants the bus on this cycle.
    #[must_use]
    pub const fn wants_bus(&self) -> bool {
        self.oam_phase != OAM_IDLE || self.dmc_phase >= DMC_PENDING
    }

    /// Side-effect-free peek of the most recently completed DMC sample transfer, if unconsumed.
    #[must_use]
    pub const fn last_dmc_sample(&self) -> Option<DmcTransfer> {
        if self.dmc_sample_ready {
            Some(DmcTransfer {
                address: self.dmc_last_addr,
                byte: self.dmc_last_byte,
                m2_cycle: self.dmc_last_m2_cycle,
            })
        } else {
            None
        }
    }
}

/// Increment a 16-bit DMC memory-reader address with hardware `$FFFF -> $8000` wrap
/// (`S-NES-SYS` §3, `S-NES-APU` §4.4).
#[must_use]
pub const fn next_dmc_addr(addr: u16) -> u16 {
    if addr == 0xffff {
        0x8000
    } else {
        addr.wrapping_add(1)
    }
}

/// Whether `profile` merges contiguous same-port `/OE` selections into one shift pulse
/// (`S-NES-SYS` §§2, 4; ADR-0029 §1.2).
///
/// `Nes001`, `Nes101`, `AvFamicom`, and timing-only `Dendy` hold `/OE` low across
/// consecutive same-port reads; `FamicomRf` (M2-gated) and `PalNes` (φ2-gated) clock
/// every individual cycle.
#[must_use]
pub const fn contiguous_controller_oe(profile: NesConsoleProfile) -> bool {
    matches!(
        profile,
        NesConsoleProfile::Nes001
            | NesConsoleProfile::Nes101
            | NesConsoleProfile::AvFamicom
            | NesConsoleProfile::Dendy
    )
}

/// Read controller port `port` (`0` = `$4016`, `1` = `$4017`) without shifting yet
/// at tick `0`, frame `0`.
#[cfg(test)]
pub(crate) fn sample_joy_port_no_shift(
    joy: &mut JoyPortsState,
    port: usize,
    profile: NesConsoleProfile,
    open_bus: u8,
) -> u8 {
    sample_joy_port_no_shift_at(joy, port, profile, open_bus, 0, 0)
}

/// Read controller port `port` (`0` = `$4016`, `1` = `$4017`) without shifting yet,
/// for boards with contiguous `/OE` pulses that shift on the rising edge of `/OE`.
pub(crate) fn sample_joy_port_no_shift_at(
    joy: &mut JoyPortsState,
    port: usize,
    profile: NesConsoleProfile,
    open_bus: u8,
    at: u64,
    frame_ordinal: u64,
) -> u8 {
    if (joy.out_latched & 0x01) != 0 {
        joy.reload_shifts(profile);
    }
    joy.peek_port_at(port, profile, open_bus, at, frame_ordinal)
}

/// Advance all serial peripherals clocked by `/OE` release on `port`.
pub(crate) fn shift_joy_port(joy: &mut JoyPortsState, port: usize) {
    joy.clock_port(port);
}

/// Shared OAM + DMC DMA arbiter owned by [`super::NesMachine`].
pub struct DmaArbiter {
    pub state: DmaState,
    scripted_dmc: Option<ScriptedDmcRequester>,
}

/// Disjoint board references passed into [`DmaArbiter::step_effect`].
pub(crate) struct DmaBusContext<'a> {
    pub expansion: [u8; 2],
    pub profile: NesConsoleProfile,
    pub is_put: bool,
    pub at: u64,
    pub m2_cycle: u64,
    pub wram: &'a MemBlock,
    pub ppu: &'a mut PpuRegs,
    pub apu: &'a mut ApuFrameState,
    pub joy: &'a mut JoyPortsState,
    pub cart: &'a mut NesBoard,
    pub open_bus: &'a mut u8,
    pub last_audio_strobe: Option<AudioStrobe>,
}

impl DmaArbiter {
    /// Construct a cold-powered arbiter with no scripted requester attached.
    #[must_use]
    pub const fn cold() -> Self {
        Self {
            state: DmaState::cold(),
            scripted_dmc: None,
        }
    }

    /// Clear active DMA state on warm reset.
    pub fn reset_warm(&mut self) {
        self.state.reset_warm();
    }

    /// Attach a deterministic scripted DMC requester and reset its cursor to 0.
    pub fn attach_scripted_dmc(&mut self, requester: ScriptedDmcRequester) {
        self.scripted_dmc = Some(requester);
        self.state.script_cursor = 0;
    }

    /// Replace or detach the scripted DMC requester (resetting the cursor to 0).
    pub fn set_scripted_dmc(&mut self, requester: Option<ScriptedDmcRequester>) {
        self.scripted_dmc = requester;
        self.state.script_cursor = 0;
    }

    /// Detach any scripted DMC requester.
    pub fn clear_scripted_dmc(&mut self) {
        self.scripted_dmc = None;
        self.state.script_cursor = 0;
    }

    /// Arm an OAM DMA transfer from `page` (`$4014` write).
    ///
    /// If another `$4014` write precedes a successful halt, the latest page wins
    /// (`S-NES-SYS` §3).
    pub fn arm_oam(&mut self, page: u8) {
        self.state.oam_page = page;
        if self.state.oam_phase == OAM_IDLE {
            self.state.oam_phase = OAM_PENDING;
            self.state.oam_index = 0;
        }
    }

    /// Submit a DMC DMA request (`Load` or `Reload`) from the APU or scripted requester.
    pub fn request_dmc(&mut self, kind: DmcRequestKind, address: u16, is_put: bool) {
        match kind {
            DmcRequestKind::Load => {
                self.state.dmc_disable_delay = 0;
                if self.state.dmc_phase == DMC_IDLE {
                    self.state.dmc_addr = address;
                    self.state.dmc_phase = DMC_LOAD_DELAY;
                    // +4 CPU cycles from GET write, +3 from PUT write -> lands on GET.
                    self.state.dmc_load_delay = if is_put { 3 } else { 4 };
                }
            }
            DmcRequestKind::Reload => {
                // Per S-NES-APU §4.6, do not issue an early reload while a load delay is active.
                if self.state.dmc_phase == DMC_IDLE {
                    self.state.dmc_addr = address;
                    self.state.dmc_phase = DMC_PENDING;
                }
            }
        }
    }

    /// Arm the `$4015.4 = 0` DMC disable countdown (`+2` on GET, `+3` on PUT) if not
    /// already running (`S-NES-APU` §4.6).
    pub fn schedule_dmc_disable(&mut self, is_put: bool) {
        if self.state.dmc_disable_delay == 0 {
            self.state.dmc_disable_delay = if is_put { 3 } else { 2 };
        }
    }

    /// Cancel any pending `$4015.4 = 0` DMC disable countdown (e.g., `$4015.4 = 1`).
    pub fn cancel_dmc_disable(&mut self) {
        self.state.dmc_disable_delay = 0;
    }

    /// Apply a DMC abort signal (`S-NES-SYS` §3, `S-NES-APU` §4.6).
    ///
    /// - Before halt (`DMC_LOAD_DELAY` / `DMC_PENDING`): cancels with `0` stolen cycles.
    /// - Immediately after halt (`DMC_DUMMY`): cancels with `1` stolen cycle.
    /// - Past dummy (`DMC_READY`): transfer is already committed to complete its GET read.
    pub fn abort_dmc(&mut self) {
        match self.state.dmc_phase {
            DMC_LOAD_DELAY | DMC_PENDING | DMC_DUMMY => {
                self.state.dmc_phase = DMC_IDLE;
                self.state.dmc_load_delay = 0;
            }
            _ => {}
        }
    }

    /// Consume and return the most recently completed DMC sample fetch, if any.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn take_dmc_sample(&mut self) -> Option<DmcTransfer> {
        let sample = self.state.last_dmc_sample()?;
        self.state.dmc_sample_ready = false;
        Some(sample)
    }

    /// Record the held CPU `pin_address` captured before calling `Cpu::hold()`.
    ///
    /// Required so the first hold cycle of `SHX`/`SHY`/`SHA`/`TAS` drives the
    /// initial dummy address while subsequent holds drive the refreshed store
    /// destination (`S-NES-SYS` §6).
    pub fn capture_held_addr(&mut self, pin_address: u16) {
        self.state.held_addr = pin_address;
    }

    /// Advance Phase-3 DMC load and disable countdowns by one CPU cycle.
    pub fn tick_phase3(&mut self) {
        if self.state.dmc_load_delay > 0 {
            self.state.dmc_load_delay -= 1;
            if self.state.dmc_load_delay == 0 && self.state.dmc_phase == DMC_LOAD_DELAY {
                self.state.dmc_phase = DMC_PENDING;
            }
        }
        if self.state.dmc_disable_delay > 0 {
            self.state.dmc_disable_delay -= 1;
            if self.state.dmc_disable_delay == 0 {
                self.abort_dmc();
            }
        }
    }

    /// Dispatch any scripted DMC events due at `m2_cycle`.
    ///
    /// Uses a forward-only `script_cursor`; any past-due events (`event.m2_cycle <= m2_cycle`)
    /// fire immediately in sorted order. Zero allocations; skips immediately in one branch
    /// when no requester is attached.
    pub fn dispatch_scripted_events(&mut self, m2_cycle: u64, is_put: bool) {
        if self.scripted_dmc.is_none() {
            return;
        }
        let mut cursor = usize::try_from(self.state.script_cursor).unwrap_or(usize::MAX);
        while let Some(event) = self
            .scripted_dmc
            .as_ref()
            .and_then(|requester| requester.events.get(cursor).copied())
        {
            if event.m2_cycle > m2_cycle {
                break;
            }
            cursor += 1;
            self.state.script_cursor = u32::try_from(cursor).unwrap_or(u32::MAX);
            match event.action {
                ScriptedDmcAction::Load { address } => {
                    self.request_dmc(DmcRequestKind::Load, address, is_put);
                }
                ScriptedDmcAction::Reload { address } => {
                    self.request_dmc(DmcRequestKind::Reload, address, is_put);
                }
                ScriptedDmcAction::Disable => {
                    self.schedule_dmc_disable(is_put);
                }
                ScriptedDmcAction::Abort => {
                    self.abort_dmc();
                }
            }
        }
    }

    /// Decide whether DMA claims the upcoming CPU cycle for `proposal`.
    ///
    /// Always verifies `proposal.would_read_now()` so CPU write cycles are never
    /// halted (`BusError::IneligibleHold`). On PAL `RP2A07`, initial halt also
    /// requires `proposal.logical_sync` (`S-NES-SYS` §5).
    #[must_use]
    pub const fn will_claim_cycle(&self, proposal: Proposal, is_pal: bool) -> bool {
        if !self.state.wants_bus() {
            return false;
        }
        if !proposal.would_read_now() {
            return false;
        }
        if self.state.is_halted() {
            return true;
        }
        !is_pal || proposal.logical_sync
    }

    /// Predict the observation master ID (`NES_MASTER_DMC_DMA` or `NES_MASTER_OAM_DMA`)
    /// that will own a claimed DMA cycle for `Reservation` (`BusGrant`) reporting.
    #[must_use]
    pub const fn preview_bus_master(&self, is_put: bool) -> u8 {
        if self.state.dmc_phase == DMC_READY && !is_put {
            return NES_MASTER_DMC_DMA;
        }
        if (self.state.oam_phase == OAM_NEED_READ && !is_put)
            || (self.state.oam_phase == OAM_NEED_WRITE && is_put)
        {
            return NES_MASTER_OAM_DMA;
        }
        if self.state.dmc_phase >= DMC_PENDING {
            NES_MASTER_DMC_DMA
        } else {
            NES_MASTER_OAM_DMA
        }
    }

    /// Execute the active DMA bus transfer or repeated read at the cycle's M2 effect edge.
    ///
    /// Returns `(outcome, bus_byte, cycle_oe_mask)`. Callers must follow every bus cycle
    /// with [`Self::finish_cycle_oe`].
    pub(crate) fn step_effect(&mut self, ctx: &mut DmaBusContext<'_>) -> (DmaStepOutcome, u8, u8) {
        let is_put = ctx.is_put;
        let held_addr = self.state.held_addr;

        // Priority 1: DMC GET read (preempts OAM GET if both want GET).
        if self.state.dmc_phase == DMC_READY && !is_put {
            let addr = self.state.dmc_addr;
            let (byte, cycle_oe) = dma_get_with_split_decode(addr, held_addr, ctx);
            let transfer = DmcTransfer {
                address: addr,
                byte,
                m2_cycle: ctx.m2_cycle,
            };
            self.state.dmc_last_addr = addr;
            self.state.dmc_last_byte = byte;
            self.state.dmc_last_m2_cycle = ctx.m2_cycle;
            self.state.dmc_sample_ready = true;
            self.state.dmc_addr = next_dmc_addr(addr);
            self.state.dmc_phase = DMC_IDLE;

            // If OAM was pending on this same cycle, this cycle satisfies its halt.
            // If OAM was OAM_NEED_READ, retain oam_index so OAM realigns on the next PUT.
            if self.state.oam_phase == OAM_PENDING {
                self.state.oam_phase = OAM_NEED_READ;
                self.state.oam_index = 0;
            }
            return (DmaStepOutcome::DmcRead(transfer), byte, cycle_oe);
        }

        // Priority 2: OAM GET read ($XX00..$XXFF).
        if self.state.oam_phase == OAM_NEED_READ && !is_put {
            let src_addr = (u16::from(self.state.oam_page) << 8) | u16::from(self.state.oam_index);
            let (byte, cycle_oe) = dma_get_with_split_decode(src_addr, held_addr, ctx);
            self.state.oam_latch = byte;
            self.state.oam_phase = OAM_NEED_WRITE;
            self.advance_dmc_overlap();
            return (DmaStepOutcome::OamRead { src_addr, byte }, byte, cycle_oe);
        }

        // Priority 3: OAM PUT write ($2004 OAMDATA).
        if self.state.oam_phase == OAM_NEED_WRITE && is_put {
            let byte = self.state.oam_latch;
            let index = self.state.oam_index;
            ctx.cart
                .observe_cpu(0x2004, CpuBusOp::Write, byte, ctx.m2_cycle);
            *ctx.open_bus = byte;
            ctx.ppu
                .write_reg_on_bus(0x2004, byte, ctx.profile.timing(), ctx.cart, ctx.m2_cycle);
            if index == u8::MAX {
                self.state.oam_phase = OAM_IDLE;
            } else {
                self.state.oam_index = index.wrapping_add(1);
                self.state.oam_phase = OAM_NEED_READ;
            }
            self.advance_dmc_overlap();
            return (DmaStepOutcome::OamWrite { byte, index }, byte, 0);
        }

        // Priority 4: Halt, dummy, or PUT alignment idle -> repeated held CPU read.
        let oam_active = self.state.oam_phase != OAM_IDLE;
        let dmc_active = self.state.dmc_phase >= DMC_PENDING;
        let (byte, cycle_oe) = execute_repeated_read(held_addr, ctx);

        if self.state.oam_phase == OAM_PENDING {
            self.state.oam_phase = OAM_NEED_READ;
            self.state.oam_index = 0;
        }
        self.advance_dmc_overlap();
        (
            DmaStepOutcome::RepeatedRead {
                held_addr,
                oam_active,
                dmc_active,
            },
            byte,
            cycle_oe,
        )
    }

    /// Commit `/OE1`/`/OE2` edge transitions at the end of any CPU or DMA bus cycle.
    ///
    /// On contiguous-`/OE` boards, a port shifts when `/OE` rises (`prev == 1 && next == 0`).
    /// On per-cycle boards (`FamicomRf`, `PalNes`), shifts already occurred during the read.
    pub(crate) fn finish_cycle_oe(
        &mut self,
        joy: &mut JoyPortsState,
        profile: NesConsoleProfile,
        cycle_oe_mask: u8,
    ) {
        if !contiguous_controller_oe(profile) {
            self.state.oe_active = 0;
            return;
        }
        let prev = self.state.oe_active;
        let released = prev & !cycle_oe_mask;
        if (released & 0x01) != 0 {
            shift_joy_port(joy, 0);
        }
        if (released & 0x02) != 0 {
            shift_joy_port(joy, 1);
        }
        self.state.oe_active = cycle_oe_mask & 0x03;
    }

    fn advance_dmc_overlap(&mut self) {
        match self.state.dmc_phase {
            DMC_PENDING => self.state.dmc_phase = DMC_DUMMY,
            DMC_DUMMY => self.state.dmc_phase = DMC_READY,
            _ => {}
        }
    }
}

/// Execute a repeated held-CPU read during a DMA halt, dummy, or alignment cycle.
///
/// Fires real I/O read side effects (`$2002`, `$2007`, `$4015`, `$4016`, `$4017`)
/// and updates `open_bus` except on internal-only `$4015` reads (`S-NES-SYS` §§1, 4).
fn execute_repeated_read(held_addr: u16, ctx: &mut DmaBusContext<'_>) -> (u8, u8) {
    if held_addr == 0x4015 {
        let status = ctx.apu.read_status(*ctx.open_bus, ctx.is_put);
        return (status, 0);
    }
    if held_addr == 0x4016 || held_addr == 0x4017 {
        ctx.cart
            .observe_cpu(held_addr, CpuBusOp::Read, *ctx.open_bus, ctx.m2_cycle);
        let port = usize::from(held_addr == 0x4017);
        let (byte, oe_mask) = read_joy_for_cycle(
            port,
            ctx.profile,
            *ctx.open_bus,
            ctx.joy,
            ctx.at,
            ctx.ppu.state.frame_count,
        );
        let byte = byte | ctx.expansion[port];
        *ctx.open_bus = byte;
        return (byte, oe_mask);
    }
    let byte = read_external_bus(held_addr, ctx);
    *ctx.open_bus = byte;
    (byte, 0)
}

/// Execute a DMA GET read (`OAM Read` or `DMC Read`) with `$4000–$401F` split-register
/// decode (`S-NES-SYS` §§4, 5).
fn dma_get_with_split_decode(
    dma_addr: u16,
    held_addr: u16,
    ctx: &mut DmaBusContext<'_>,
) -> (u8, u8) {
    if (held_addr & 0xffe0) != 0x4000 {
        // Held CPU address is outside $4000-$401F: internal SoC registers are never
        // selected, even for an OAM DMA reading $4000-$401F (returns open bus).
        let ext = read_external_bus(dma_addr, ctx);
        *ctx.open_bus = ext;
        return (ext, 0);
    }

    let internal_addr = 0x4000 | (dma_addr & 0x001f);
    match internal_addr {
        0x4015 => {
            if dma_addr != 0x4015 {
                let ext = read_external_bus(dma_addr, ctx);
                *ctx.open_bus = ext;
            }
            let status = ctx.apu.read_status(*ctx.open_bus, ctx.is_put);
            (status, 0)
        }
        0x4016 | 0x4017 => {
            // PAL RP2A07 suppresses DMA-get controller clocks during split decode
            // while retaining the halt read (S-NES-SYS §5).
            if ctx.profile.is_pal_cpu() {
                let ext = read_external_bus(dma_addr, ctx);
                *ctx.open_bus = ext;
                return (ext, 0);
            }
            let port = usize::from(internal_addr == 0x4017);
            if dma_addr == internal_addr {
                // Same physical and internal address: perform one externally visible access.
                ctx.cart
                    .observe_cpu(dma_addr, CpuBusOp::Read, *ctx.open_bus, ctx.m2_cycle);
                let (port_byte, oe_mask) = read_joy_for_cycle(
                    port,
                    ctx.profile,
                    *ctx.open_bus,
                    ctx.joy,
                    ctx.at,
                    ctx.ppu.state.frame_count,
                );
                let port_byte = port_byte | ctx.expansion[port];
                *ctx.open_bus = port_byte;
                return (port_byte, oe_mask);
            }
            // Distinct physical address (e.g., DMC GET $C016 while CPU holds $4016):
            // both the external DMA source and the controller input buffer drive the bus;
            // driven controller bits bitwise-AND with the external byte while undriven
            // controller bits retain the external byte (S-NES-SYS §4).
            let ext = read_external_bus(dma_addr, ctx);
            let (port_byte, oe_mask) = read_joy_for_cycle(
                port,
                ctx.profile,
                ext,
                ctx.joy,
                ctx.at,
                ctx.ppu.state.frame_count,
            );
            let merged = (port_byte | ctx.expansion[port]) & ext;
            *ctx.open_bus = merged;
            (merged, oe_mask)
        }
        _ => {
            let ext = read_external_bus(dma_addr, ctx);
            *ctx.open_bus = ext;
            (ext, 0)
        }
    }
}

fn read_external_bus(addr: u16, ctx: &mut DmaBusContext<'_>) -> u8 {
    ctx.cart
        .observe_cpu(addr, CpuBusOp::Read, *ctx.open_bus, ctx.m2_cycle);
    match addr {
        0x0000..=0x1fff => ctx.wram.get(usize::from(addr & 0x07ff)).unwrap_or(0),
        0x2000..=0x3fff => {
            ctx.ppu
                .read_reg_on_bus(addr, ctx.profile.timing(), ctx.cart, ctx.m2_cycle)
        }
        0x4000..=0x401f => *ctx.open_bus,
        0x4020..=0xffff => {
            let read = ctx.cart.read_cpu(addr, *ctx.open_bus, ctx.m2_cycle);
            if let Some(strobe) = ctx.cart.audio_strobe() {
                ctx.last_audio_strobe = Some(strobe);
            }
            read.resolve(*ctx.open_bus)
        }
    }
}

fn read_joy_for_cycle(
    port: usize,
    profile: NesConsoleProfile,
    open_bus: u8,
    joy: &mut JoyPortsState,
    at: u64,
    frame_ordinal: u64,
) -> (u8, u8) {
    if contiguous_controller_oe(profile) {
        let byte = sample_joy_port_no_shift_at(joy, port, profile, open_bus, at, frame_ordinal);
        (byte, 1u8 << port)
    } else {
        let byte = joy.read_port_at(port, profile, open_bus, at, frame_ordinal);
        (byte, 0)
    }
}
