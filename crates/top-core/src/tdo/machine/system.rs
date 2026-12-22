// SPDX-License-Identifier: MPL-2.0
//! Public 3DO system operations and debugger execution at scheduler cuts.

use core::{convert::Infallible, num::NonZeroU64};

use top_arm::armv3::{Arm60, Arm60State};
use top_bus::{
    Observer,
    av::{
        Aperture, AudioSink, Field, FieldCut, FieldInfo, FieldWriter, FrameSink, Parity, SourceId,
        VideoStandard,
    },
};
use top_clio::Clio;
use top_dspp::Dspp;
use top_madam::{
    CelSnapshot, Madam, MatrixSnapshot, SAM_LINE_BYTES, SAM_PAGE_BYTES, SAM_SPORT_OFFSET,
    SAM_VDL_CURR_OFFSET, SAM_VDL_PREV_OFFSET, VdlDmaSnapshot,
};
use top_state::{
    Form, MachineIdentity, Scratch, Slot, StateError, Synced,
    file::{self, Directory, Error, LoadReport, MediaPolicy, Medium},
};
use top_time::{TdoStandard, TdoTimebase, Time};

use super::{BEHAVIOUR_EPOCH, TABLE, Tdo, TdoMachine, VideoOut};
use crate::{
    Inspect, Play, Rewind, RunOutcome, System,
    exec::{Composition, Exec, Execution},
    tdo::{
        TdoAudioState, TdoBootError, TdoConfig, TdoController, TdoDisc, TdoFaultProbe,
        TdoFileTools, TdoFirmware, TdoParameters, TdoPbusState,
        bus::TdoBus,
        debug::{
            ArmMemory, Debugger, Error as DebugError, SwiResolver, SwiTrace, Tap,
            swi::{Capture, FaultsAndSwi},
        },
        video::{SinkOut, TdoField},
        xbus::{MeiDrive, TRAY_OP_CLOSE, TRAY_OP_CLOSE_EMPTY, TRAY_OP_OPEN, XbusFabric},
    },
};

impl System<Tdo> {
    /// Powers on a 3DO system with validated `firmware`, `config`, and an empty
    /// closed drive tray.
    ///
    /// # Errors
    /// Returns [`TdoBootError::State`] if the state container rejects the layout.
    pub fn tdo_power_on(
        config: TdoConfig,
        firmware: TdoFirmware,
        instance: NonZeroU64,
    ) -> Result<Self, TdoBootError> {
        Self::tdo_power_on_inner(config, firmware, None, instance)
    }

    /// Powers on a 3DO system with validated `firmware`, `config`, and a loaded
    /// optical disc in the closed MEI drive tray.
    ///
    /// # Errors
    /// Returns [`TdoBootError::State`] if the state container rejects the layout.
    pub fn tdo_power_on_with_disc(
        config: TdoConfig,
        firmware: TdoFirmware,
        disc: TdoDisc,
        instance: NonZeroU64,
    ) -> Result<Self, TdoBootError> {
        Self::tdo_power_on_inner(config, firmware, Some(disc), instance)
    }

    fn tdo_power_on_inner(
        config: TdoConfig,
        firmware: TdoFirmware,
        disc: Option<TdoDisc>,
        instance: NonZeroU64,
    ) -> Result<Self, TdoBootError> {
        config.validate(firmware.class())?;
        let parameters = TdoParameters::new(config, &firmware, disc.as_ref());
        let identity = MachineIdentity {
            fingerprint: parameters.fingerprint(),
            behaviour_epoch: BEHAVIOUR_EPOCH,
            tables: TABLE.fingerprint(),
            continuations: &[],
            host_event_capacity: 0,
        };
        let machine = TdoMachine {
            arm: Arm60::new(TdoMachine::arm_config()),
            bus: TdoBus::power_on(config, firmware, disc),
            parameters,
        };
        let mut synced = Synced::new(machine, instance, &identity).map_err(TdoBootError::State)?;
        synced.set_cut(Time::tdo(0));
        Ok(Self::new(synced))
    }

    /// Opens the MEI CD drive tray immediately, incrementing `media_generation`
    /// and fencing any in-flight XBUS DMA.
    pub fn tdo_open_tray(&mut self) {
        self.machine.sys.bus.drive.open_tray_now();
        self.machine.sys.bus.fence_xbus_dma();
        let exint = self
            .machine
            .sys
            .bus
            .xbus
            .exint_asserted(&self.machine.sys.bus.drive);
        self.machine.sys.bus.clio.set_exint(exint);
    }

    /// Closes the MEI CD drive tray immediately, mounting any staged disc or
    /// remaining empty if none is staged.
    pub fn tdo_close_tray(&mut self) {
        self.machine.sys.bus.drive.close_tray_now(false);
        self.machine.sys.bus.fence_xbus_dma();
        let exint = self
            .machine
            .sys
            .bus
            .xbus
            .exint_asserted(&self.machine.sys.bus.drive);
        self.machine.sys.bus.clio.set_exint(exint);
    }

    /// Closes the MEI CD drive tray empty, keeping disc presence and spindle clear.
    pub fn tdo_close_tray_empty(&mut self) {
        self.machine.sys.bus.drive.close_tray_now(true);
        self.machine.sys.bus.fence_xbus_dma();
        let exint = self
            .machine
            .sys
            .bus
            .xbus
            .exint_asserted(&self.machine.sys.bus.drive);
        self.machine.sys.bus.clio.set_exint(exint);
    }

    /// Schedules a host tray-open event to apply in ADR-0026 Step 1 at tick `at`.
    pub fn tdo_schedule_tray_open(&mut self, at: u64) {
        self.machine
            .sys
            .bus
            .drive
            .schedule_tray_op(TRAY_OP_OPEN, at);
    }

    /// Schedules a host tray-close event to apply in ADR-0026 Step 1 at tick `at`.
    pub fn tdo_schedule_tray_close(&mut self, at: u64) {
        self.machine
            .sys
            .bus
            .drive
            .schedule_tray_op(TRAY_OP_CLOSE, at);
    }

    /// Schedules a host empty tray-close event to apply in ADR-0026 Step 1 at tick `at`.
    pub fn tdo_schedule_tray_close_empty(&mut self, at: u64) {
        self.machine
            .sys
            .bus
            .drive
            .schedule_tray_op(TRAY_OP_CLOSE_EMPTY, at);
    }

    /// Returns the live ARM60 scalar state (registers, CPSR, SPSRs, pipeline).
    #[must_use]
    pub const fn tdo_registers(&self) -> &Arm60State {
        self.machine.sys.arm.state()
    }

    /// Side-effect-free big-endian aligned word peek across the 3DO address map.
    #[must_use]
    pub fn tdo_peek_word(&self, addr: u32) -> u32 {
        self.machine.sys.bus.peek_word(addr)
    }

    /// Side-effect-free byte peek across the 3DO address map.
    #[must_use]
    pub fn tdo_peek_byte(&self, addr: u32) -> u8 {
        self.machine.sys.bus.peek_byte(addr)
    }

    /// Returns whether the guest has reached first video setup (non-zero VDL
    /// head pointer at `MADAM 0x0580`, `MCTL` video DMA enabled, or non-zero
    /// `VINT0`/`VINT1` with video/CLUT DMA enabled).
    #[must_use]
    pub const fn tdo_video_setup_reached(&self) -> bool {
        self.machine.sys.bus.board.video_setup_reached
    }

    /// Returns `(configuration_fingerprint, behaviour_epoch, schema_digest)`.
    #[must_use]
    pub const fn tdo_state_identity(&self) -> ([u8; 16], u32, u64) {
        (
            self.machine.configuration_fingerprint(),
            self.machine.behaviour_epoch(),
            self.machine.schema_digest(),
        )
    }

    /// Returns the construction-bound 3DO configuration.
    #[must_use]
    pub const fn tdo_config(&self) -> TdoConfig {
        self.machine.sys.bus.config
    }

    /// Returns the resolved integer timebase grid.
    #[must_use]
    pub const fn tdo_timebase(&self) -> TdoTimebase {
        self.machine.sys.bus.timebase
    }

    /// Passive read-only view of MADAM.
    #[must_use]
    pub const fn tdo_madam(&self) -> &Madam {
        &self.machine.sys.bus.madam
    }

    /// Sets a controller slot's held `RetroPad` bits at the current cut.
    ///
    /// Slots are zero-indexed; slot zero starts with a neutral standard pad.
    /// Pass `None` to disconnect a pad. The new state is visible at the next
    /// PBUS `Load` edge. Returns false if the slot index is out of range.
    /// Host bits are B, Y, Select, Start, Up, Down, Left, Right, A, X, L, R
    /// from bit zero up. Y/B/A map to 3DO A/B/C, Select to Stop and Start
    /// to Play/Pause. Host X is unused.
    pub fn tdo_set_pad(&mut self, slot: u8, host: Option<u16>) -> bool {
        self.tdo_set_controller(slot, host.map(|buttons| TdoController::Pad { buttons }))
    }

    /// Submits held controls or swaps the device in a zero-indexed PBUS slot.
    ///
    /// The next `Load` applies the latest device type, buttons and absolute
    /// axes. Mouse deltas accumulate between `Load` edges. A gun's aim is armed
    /// at `Load` and the next capture is reported on the following `Load`.
    /// Pass `None` to disconnect the device. Returns false for an invalid
    /// slot. A swap leaves the current serial packet intact.
    pub fn tdo_set_controller(&mut self, slot: u8, host: Option<TdoController>) -> bool {
        let bus = &mut self.machine.sys.bus;
        bus.pbus.set_controller(slot, host, bus.timebase)
    }

    /// Passive read-only view of the PBUS wire.
    #[must_use]
    pub const fn tdo_pbus(&self) -> &TdoPbusState {
        &self.machine.sys.bus.pbus
    }

    /// Passive read-only view of CLIO.
    #[must_use]
    pub const fn tdo_clio(&self) -> &Clio {
        &self.machine.sys.bus.clio
    }

    /// Passive read-only view of the embedded DSPP core.
    #[must_use]
    pub const fn tdo_dspp(&self) -> &Dspp {
        &self.machine.sys.bus.dspp
    }

    /// Passive read-only view of the canonical 48 kHz audio resampler (`TAUD`).
    #[must_use]
    pub const fn tdo_audio(&self) -> &TdoAudioState {
        &self.machine.sys.bus.audio
    }

    /// Advances to `target` under `exec` and emits canonical 48 kHz stereo PCM
    /// (`SourceId::TdoClio`) into `sink` upon reaching `target`.
    pub fn tdo_run_until_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let first = self.machine.sys.bus.audio.output_index;
        self.machine.sys.bus.pcm.arm(first);
        let outcome = self.run_until(exec, target, recovery);
        let keep = matches!(outcome, RunOutcome::Reached(_));
        self.machine.sys.bus.pcm.finish(keep, sink);
        outcome
    }

    /// Returns whether the reset ROM overlay is currently active.
    #[must_use]
    pub const fn tdo_overlay_active(&self) -> bool {
        self.machine.sys.bus.board.overlay_active
    }

    /// Passive read-only view of 2 MiB DRAM.
    #[must_use]
    pub fn tdo_dram(&self) -> &[u8] {
        self.machine.sys.bus.dram.bytes()
    }

    /// Passive read-only view of 1 MiB VRAM.
    #[must_use]
    pub fn tdo_vram(&self) -> &[u8] {
        self.machine.sys.bus.vram.bytes()
    }

    /// Write to canonical physical DRAM or VRAM at the current cut.
    ///
    /// Returns false if the write does not fit in one RAM window. This uses
    /// the memory write barrier and leaves guest bus state and the ROM overlay alone.
    #[must_use]
    pub fn tdo_write_host_ram(&mut self, address: u32, bytes: &[u8]) -> bool {
        let bus = &mut self.machine.sys.bus;
        match address {
            0..=0x001F_FFFF => bus.dram.write(address as usize, bytes),
            0x0020_0000..=0x002F_FFFF => bus.vram.write((address - 0x0020_0000) as usize, bytes),
            _ => false,
        }
    }

    /// Passive read-only view of 32 KiB NVRAM.
    #[must_use]
    pub fn tdo_nvram(&self) -> &[u8] {
        self.machine.sys.bus.nvram.bytes()
    }

    /// Passive read-only view of the XBUS expansion fabric.
    #[must_use]
    pub const fn tdo_xbus(&self) -> &XbusFabric {
        &self.machine.sys.bus.xbus
    }

    /// Passive read-only view of the MEI CD-ROM drive (status/data FIFO lengths,
    /// generation, motion state, and poll flags without side effects).
    #[must_use]
    pub const fn tdo_drive(&self) -> &MeiDrive {
        &self.machine.sys.bus.drive
    }

    /// Passive read-only view of the MEI drive's 32 KiB staged sector buffer.
    #[must_use]
    pub fn tdo_drive_buffer(&self) -> &[u8] {
        self.machine.sys.bus.drive_buf.bytes()
    }

    /// Passive read-only view of MADAM's separately stored SAM block (`MADA` key 1).
    #[must_use]
    pub fn tdo_sam(&self) -> &[u8] {
        self.machine.sys.bus.sam.bytes()
    }

    /// Passive read-only view of the 2 KiB SPORT VRAM serial register.
    #[must_use]
    pub fn tdo_peek_sport_sam(&self) -> &[u8] {
        &self.machine.sys.bus.sam.bytes()[SAM_SPORT_OFFSET..SAM_SPORT_OFFSET + SAM_PAGE_BYTES]
    }

    /// Passive read-only view of the latched current VDL scanline SAM row.
    #[must_use]
    pub fn tdo_peek_vdl_current_row(&self) -> &[u8] {
        &self.machine.sys.bus.sam.bytes()[SAM_VDL_CURR_OFFSET..SAM_VDL_CURR_OFFSET + SAM_LINE_BYTES]
    }

    /// Passive read-only view of the latched previous VDL scanline SAM row.
    #[must_use]
    pub fn tdo_peek_vdl_previous_row(&self) -> &[u8] {
        &self.machine.sys.bus.sam.bytes()[SAM_VDL_PREV_OFFSET..SAM_VDL_PREV_OFFSET + SAM_LINE_BYTES]
    }

    /// Passive read-only view of MADAM's live VDL DMA sequencer state.
    #[must_use]
    pub const fn tdo_peek_vdl_state(&self) -> VdlDmaSnapshot {
        self.machine.sys.bus.madam.peek_vdl_state()
    }

    /// Passive read-only view of MADAM's latched 32-bit SPORT flash-fill color.
    #[must_use]
    pub const fn tdo_peek_sport_flash_color(&self) -> u32 {
        self.machine.sys.bus.madam.peek_sport_flash_color()
    }

    /// Passive read-only view of MADAM's live CEL engine state.
    #[must_use]
    pub const fn tdo_peek_cel_state(&self) -> CelSnapshot {
        self.machine.sys.bus.madam.peek_cel_state()
    }

    /// Reports whether MADAM's CEL engine is currently running (`Status.SPRON`).
    #[must_use]
    pub const fn tdo_cel_busy(&self) -> bool {
        self.machine.sys.bus.madam.cel_busy()
    }

    /// Reports whether MADAM's CEL engine is paused at a CCB boundary (`Status.SPRPAU`).
    #[must_use]
    pub const fn tdo_cel_paused(&self) -> bool {
        self.machine.sys.bus.madam.cel_paused()
    }

    /// Passive read-only view of MADAM's 32-entry 16-bit PLUT / PIP palette.
    #[must_use]
    pub const fn tdo_peek_plut(&self) -> &[u16; 32] {
        self.machine.sys.bus.madam.plut()
    }

    /// Passive read-only view of MADAM's matrix engine state.
    #[must_use]
    pub const fn tdo_peek_matrix_state(&self) -> MatrixSnapshot {
        self.machine.sys.bus.madam.peek_matrix_state()
    }

    /// Reports whether MADAM's matrix engine currently has an operation in flight.
    #[must_use]
    pub const fn tdo_matrix_busy(&self) -> bool {
        self.machine.sys.bus.madam.matrix_busy()
    }

    /// Pure query returning the exclusive tick of the next modeled CLIO field-start cut.
    #[must_use]
    pub fn next_tdo_field_cut(&self) -> Time {
        self.tdo_field().target
    }

    /// Describes the current (complete or partial-line) field up to the next
    /// modeled CLIO field-start cut without mutating machine state.
    #[must_use]
    pub fn tdo_field(&self) -> TdoField {
        let start = self.cut();
        let bus = &self.machine.sys.bus;
        let clio = &bus.clio;
        let tb = bus.timebase;
        let dot_period = bus.dot_period;
        let line_ticks = u64::from(tb.line());
        let dot_epoch = bus.board.dot_epoch;
        let standard = match tb.standard() {
            TdoStandard::Ntsc => VideoStandard::Ntsc,
            TdoStandard::Pal => VideoStandard::Pal,
        };

        let at_cold_origin =
            !clio.dot_emitted() && clio.vcnt() == 0 && clio.hcnt() == 0 && start.edge == dot_epoch;
        let at_field_wrap = clio.dot_emitted()
            && clio.vcnt() + 1 == clio.field_lines()
            && clio.hcnt() + 1 == clio.line_dots()
            && dot_epoch.saturating_add(dot_period) == start.edge;

        if at_cold_origin || at_field_wrap {
            let odd = if at_field_wrap {
                !clio.f0_odd()
            } else {
                clio.f0_odd()
            };
            let lines = u64::from(clio.standard().field_lines(odd));
            let index = if at_field_wrap {
                clio.field_index().saturating_add(1)
            } else {
                clio.field_index()
            };
            return TdoField {
                start,
                target: Time::tdo(start.edge.saturating_add(lines.saturating_mul(line_ticks))),
                opened_on_edge: true,
                parity: parity_from_odd(odd),
                standard,
                retime: clio.raster_retime(),
                index,
                video_origin: start.edge,
                start_cut: None,
            };
        }

        self.partial_tdo_field(start, standard)
    }

    fn partial_tdo_field(&self, start: Time, standard: VideoStandard) -> TdoField {
        let bus = &self.machine.sys.bus;
        let clio = &bus.clio;
        let tb = bus.timebase;
        let dot_period = bus.dot_period;
        let line_ticks = u64::from(tb.line());
        let dot_epoch = bus.board.dot_epoch;
        let at_line_wrap = clio.dot_emitted()
            && clio.hcnt() + 1 == clio.line_dots()
            && dot_epoch.saturating_add(dot_period) == start.edge;
        let (target, video_origin, cut) = if at_line_wrap {
            let next_raster = clio.vcnt() + 1;
            let remaining = u64::from(clio.field_lines().saturating_sub(next_raster));
            (
                Time::tdo(
                    start
                        .edge
                        .saturating_add(remaining.saturating_mul(line_ticks)),
                ),
                start.edge,
                FieldCut {
                    raster: next_raster,
                    offset: 0,
                    line_ticks,
                },
            )
        } else {
            let line_origin = dot_epoch.saturating_sub(u64::from(clio.hcnt()) * dot_period);
            let offset_u64 = start.edge.saturating_sub(line_origin).min(line_ticks);
            let remaining = u64::from(clio.field_lines().saturating_sub(clio.vcnt()));
            let origin = if clio.dot_emitted() && clio.hcnt() + 1 == clio.line_dots() {
                dot_epoch.saturating_add(dot_period)
            } else {
                line_origin
            };
            (
                Time::tdo(line_origin.saturating_add(remaining.saturating_mul(line_ticks))),
                origin,
                FieldCut {
                    raster: clio.vcnt(),
                    offset: offset_u64,
                    line_ticks,
                },
            )
        };
        TdoField {
            start,
            target,
            opened_on_edge: false,
            parity: parity_from_odd(clio.f0_odd()),
            standard,
            retime: clio.raster_retime(),
            index: clio.field_index(),
            video_origin,
            start_cut: Some(cut),
        }
    }

    /// Produces canonical [`FieldInfo`] once the machine has reached `field.target`.
    #[must_use]
    pub fn tdo_field_info(&self, field: TdoField) -> Option<FieldInfo> {
        if self.cut() != field.target {
            return None;
        }
        let bus = &self.machine.sys.bus;
        let clio = &bus.clio;
        let ended_on_edge = clio.dot_emitted()
            && clio.vcnt() + 1 == clio.field_lines()
            && clio.hcnt() + 1 == clio.line_dots()
            && bus.board.dot_epoch.saturating_add(bus.dot_period) == field.target.edge;
        Some(FieldInfo {
            index: field.index,
            complete: true,
            aperture: Aperture::FullRaster,
            standard: field.standard,
            start: field.start.edge,
            end: field.target.edge,
            parity: field.parity,
            aligned: field.opened_on_edge && ended_on_edge && clio.raster_retime() == field.retime,
            start_cut: field.start_cut,
        })
    }

    /// Finalizes a captured [`FieldWriter`] at `field.target` into a canonical
    /// `SourceId::TdoClio` [`Field`] suitable for `VID2` hashing and host presentation.
    #[must_use]
    pub fn finish_tdo_field<'a>(
        &self,
        field: TdoField,
        writer: FieldWriter<'a>,
    ) -> Option<Field<'a>> {
        let info = self.tdo_field_info(field)?;
        Some(writer.finish_source(info, SourceId::TdoClio, field.video_origin))
    }

    /// Advances in `Play` mode to `target`, emitting canonical tagged
    /// `SourceId::TdoClio` RGB888 spans (ADR-0030) into `video`.
    pub fn run_tdo_until_video(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
    ) -> RunOutcome<Infallible> {
        self.run_tdo_video_with_tap(target, recovery, video, &mut ())
    }

    fn run_tdo_video_with_tap(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        tap: &mut impl Tap,
    ) -> RunOutcome<Infallible> {
        let from = self.cut();
        if Tdo::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| recovery.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        self.machine.begin_provisional();
        let mut exec = Play;
        let mut run = Execution::new_reference(&mut exec, target, &TABLE);
        let reached = self
            .machine
            .sys
            .run_loop(&mut run, from.edge, &mut SinkOut(video), tap);
        self.machine.set_cut(Time::tdo(reached));
        RunOutcome::Reached(target)
    }

    /// Advances one Play interval and captures video and indexed PCM from the
    /// same execution. The exclusive target applies to both streams.
    pub fn run_tdo_until_av(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<Infallible> {
        self.run_tdo_av_with_tap(target, recovery, video, audio, &mut ())
    }

    /// Advances one interval and captures A/V and passive guest diagnostics
    /// from the same execution. The probe never stops the scheduler.
    pub fn run_tdo_until_av_with_faults(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        faults: &mut TdoFaultProbe,
    ) -> RunOutcome<Infallible> {
        self.run_tdo_av_with_tap(target, recovery, video, audio, faults)
    }

    fn run_tdo_av_with_tap(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        tap: &mut impl Tap,
    ) -> RunOutcome<Infallible> {
        let bus = &mut self.machine.sys.bus;
        bus.pcm.arm(bus.audio.output_index);
        let outcome = self.run_tdo_video_with_tap(target, recovery, video, tap);
        self.machine
            .sys
            .bus
            .pcm
            .finish(matches!(outcome, RunOutcome::Reached(_)), audio);
        outcome
    }

    /// Advances the remaining interval of `field` in `Play` mode, emitting
    /// canonical `SourceId::TdoClio` spans into `video`.
    pub fn run_tdo_field(
        &mut self,
        field: TdoField,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
    ) -> RunOutcome<Infallible> {
        if self.cut().edge < field.start.edge {
            return RunOutcome::InvalidTarget;
        }
        self.run_tdo_until_video(field.target, recovery, video)
    }

    /// Advances under a non-stopping [`Inspect`] observer to `target` while
    /// emitting canonical `SourceId::TdoClio` spans into `video`.
    pub fn run_tdo_observed_with_video<O: Observer>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
    ) -> RunOutcome<O::Reason> {
        let from = self.cut();
        if Tdo::reference_bounds(&self.machine.sys, from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if inspect.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Err(error) = self
            .machine
            .canonical()
            .and_then(|()| recovery.check(&self.machine))
        {
            return RunOutcome::StateError(error);
        }
        if target == from {
            return RunOutcome::Reached(from);
        }
        self.machine.begin_provisional();
        let table = Tdo::table(inspect.table);
        let mut run = Execution::new_reference(inspect, target, table);
        self.machine.sys.run_with_video(&mut run, from.edge, video);
        self.machine.set_cut(target);
        RunOutcome::Reached(target)
    }

    #[must_use]
    pub fn tdo_arm_memory(&self) -> ArmMemory<'_> {
        ArmMemory::new(&self.machine.sys.bus)
    }

    /// Advance a retained interval and publish its video, indexed audio and
    /// SWI entries. Call the ordinary Play entry point for speculative runs.
    pub fn run_tdo_until_av_with_swi(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        trace: &mut SwiTrace,
        resolve: SwiResolver,
    ) -> RunOutcome<Infallible> {
        self.run_tdo_av_with_tap(
            target,
            recovery,
            video,
            audio,
            &mut Capture { trace, resolve },
        )
    }

    /// Advance one retained interval with both passive captures enabled.
    pub fn run_tdo_until_av_with_faults_and_swi(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        faults: &mut TdoFaultProbe,
        (trace, resolve): (&mut SwiTrace, SwiResolver),
    ) -> RunOutcome<Infallible> {
        let mut tap = FaultsAndSwi {
            faults,
            capture: Capture { trace, resolve },
        };
        self.run_tdo_av_with_tap(target, recovery, video, audio, &mut tap)
    }

    /// Upper bound in bytes required for `tdo_save_positional`.
    #[must_use]
    pub const fn tdo_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// Encodes a bounded `Positional` snapshot of the current cut into `out`.
    ///
    /// # Errors
    /// Refuses a provisional cut or short output buffer.
    pub fn tdo_save_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<TdoMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// Decodes and validates a `Positional` snapshot before committing live state.
    ///
    /// # Errors
    /// Refuses incompatible identity or invalid input without mutating live state.
    pub fn tdo_load_positional(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<TdoMachine>,
    ) -> Result<(), StateError> {
        top_state::decode(&mut self.machine, Form::Positional, input, scratch)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// Allocates reusable scratch and chunk-directory buffers for File save/load.
    ///
    /// # Errors
    /// Refuses unrepresentable state buffer sizes.
    pub fn tdo_file_tools(&self) -> Result<TdoFileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) = self
            .machine
            .sys
            .parameters
            .with_identity(|id| file::buffer_requirements(&self.machine, id, &mut scratch))?;
        Ok(TdoFileTools {
            scratch,
            directory: Directory::try_new(chunks)?,
            bound,
        })
    }

    /// Encodes a versioned `File` savestate into `out` and returns bytes written.
    ///
    /// # Errors
    /// Refuses a provisional cut, unregistered schema, or short buffer.
    pub fn tdo_save_file(&self, out: &mut [u8], tools: &mut TdoFileTools) -> Result<usize, Error> {
        self.machine
            .sys
            .parameters
            .with_identity(|id| file::encode(&self.machine, id, out, &mut tools.scratch))
    }

    /// Validates and restores a versioned `File` savestate atomically.
    ///
    /// # Errors
    /// Refuses mismatched identity, unknown schema, or invalid state without
    /// mutating live state.
    pub fn tdo_load_file(
        &mut self,
        input: &[u8],
        tools: &mut TdoFileTools,
    ) -> Result<LoadReport, Error> {
        let params = &self.machine.sys.parameters;
        let identity_copy = TdoParameters {
            config: params.config,
            has_disc: params.has_disc,
            disc_lead_out: params.disc_lead_out,
            media: params.media.each_ref().map(|medium| Medium {
                hash: medium.hash,
                len: medium.len,
            }),
            media_len: params.media_len,
            identity_bytes: params.identity_bytes,
        };
        let report = identity_copy.with_identity(|id| {
            file::decode(
                &mut self.machine,
                id,
                input,
                &mut tools.scratch,
                &mut tools.directory,
                MediaPolicy::Require,
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }
}

impl Debugger {
    pub(in crate::tdo) fn validate_target(&self, target: Time) -> Result<Time, DebugError> {
        let from = self.cut();
        if Tdo::reference_bounds(&self.system.machine.sys, from, target).is_none() {
            return Err(DebugError::InvalidTarget);
        }
        self.system.machine.canonical()?;
        Ok(from)
    }
}

const fn parity_from_odd(odd: bool) -> Parity {
    if odd { Parity::Odd } else { Parity::Even }
}

pub(in crate::tdo) fn drive(
    system: &mut System<Tdo>,
    from: Time,
    target: Time,
    video: &mut impl VideoOut,
    pcm: bool,
    tap: &mut impl Tap,
) {
    if pcm {
        let bus = &mut system.machine.sys.bus;
        bus.pcm.arm(bus.audio.output_index);
    }
    system.machine.begin_provisional();
    let mut play = Play;
    let mut run = Execution::new_reference(&mut play, target, &TABLE);
    let reached = system.machine.sys.run_loop(&mut run, from.edge, video, tap);
    system.machine.set_cut(Time::tdo(reached));
}
