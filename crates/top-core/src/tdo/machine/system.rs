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
    Composition, Exec, Execution, Inspect, MachineOwner, Play, Rewind, RunOutcome, System,
    tdo::{
        TdoAudioState, TdoBootError, TdoConfig, TdoController, TdoDebugExt, TdoDisc, TdoExt,
        TdoFaultProbe, TdoFileTools, TdoFirmware, TdoParameters, TdoPbusState, TdoStateExt,
        bus::TdoBus,
        debug::{
            ArmMemory, Debugger, Error as DebugError, SwiResolver, SwiTrace, Tap,
            swi::{Capture, FaultsAndSwi},
        },
        video::{SinkOut, TdoField},
        xbus::{MeiDrive, TRAY_OP_CLOSE, TRAY_OP_CLOSE_EMPTY, TRAY_OP_OPEN, XbusFabric},
    },
};

mod owner {
    /// Capability for running and editing the 3DO machine.
    pub struct Key(());
    pub(in crate::tdo) const KEY: Key = Key(());
}

pub(in crate::tdo) use owner::KEY;

impl MachineOwner for Tdo {
    type Key = owner::Key;
}

impl Tdo {
    /// Powers on a console with validated `firmware` and `config`, and with
    /// `disc` loaded in the closed MEI drive tray if one is given.
    ///
    /// # Errors
    /// Refuses a configuration that does not match the firmware, or returns
    /// [`TdoBootError::State`] if the state container rejects the layout.
    pub fn power_on(
        config: TdoConfig,
        firmware: TdoFirmware,
        disc: Option<TdoDisc>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, TdoBootError> {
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
        Ok(System::from_synced(synced))
    }
}

/// Applies a host or debugger edit at the current cut.
// KERNEL-GAP: a canonical edit recorded by neither the debug epoch nor the
// admission count. The tray, controller, host RAM, NVRAM boot and `Debugger`
// edits call this. It must keep both counters and the inspection history, as
// the 3DO has always done. `edit` and `admit` change what a stopping
// `Inspect` resumes, so this borrows the auxiliary access.
pub(in crate::tdo) fn host_edit<T>(
    system: &mut System<Tdo>,
    op: impl FnOnce(&mut TdoMachine) -> T,
) -> T {
    system.access(&KEY).with_auxiliary(op)
}

/// Applies an immediate tray operation and its effects on the XBUS lines.
fn move_tray(system: &mut System<Tdo>, op: impl FnOnce(&mut MeiDrive)) {
    host_edit(system, |machine| {
        let bus = &mut machine.bus;
        op(&mut bus.drive);
        bus.fence_xbus_dma();
        let exint = bus.xbus.exint_asserted(&bus.drive);
        bus.clio.set_exint(exint);
    });
}

fn schedule_tray(system: &mut System<Tdo>, op: u8, at: u64) {
    host_edit(system, |machine| machine.bus.drive.schedule_tray_op(op, at));
}

fn partial_field(machine: &TdoMachine, start: Time, standard: VideoStandard) -> TdoField {
    let bus = &machine.bus;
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

/// Outcome of an interval that needs no pass: a state refusal or an empty interval.
fn settled<R>(
    system: &System<Tdo>,
    target: Time,
    recovery: &Slot<TdoMachine>,
) -> Option<RunOutcome<R>> {
    let from = system.cut();
    if let Err(error) = system
        .state()
        .canonical()
        .and_then(|()| recovery.check(system.state()))
    {
        return Some(RunOutcome::StateError(error));
    }
    (target == from).then_some(RunOutcome::Reached(from))
}

fn run_video_with_tap(
    system: &mut System<Tdo>,
    target: Time,
    recovery: &Slot<TdoMachine>,
    video: &mut impl FrameSink,
    tap: &mut impl Tap,
) -> RunOutcome<Infallible> {
    let from = system.cut();
    if Tdo::reference_bounds(system.machine(), from, target).is_none() {
        return RunOutcome::InvalidTarget;
    }
    if let Some(outcome) = settled(system, target, recovery) {
        return outcome;
    }
    drive(system, from, target, &mut SinkOut(video), false, tap);
    RunOutcome::Reached(target)
}

fn run_av_with_tap(
    system: &mut System<Tdo>,
    target: Time,
    recovery: &Slot<TdoMachine>,
    video: &mut impl FrameSink,
    audio: &mut impl AudioSink,
    tap: &mut impl Tap,
) -> RunOutcome<Infallible> {
    arm_pcm(system);
    let outcome = run_video_with_tap(system, target, recovery, video, tap);
    finish_pcm(system, matches!(outcome, RunOutcome::Reached(_)), audio);
    outcome
}

/// Starts host PCM capture at the next output pair.
fn arm_pcm(system: &mut System<Tdo>) {
    system.access(&KEY).with_auxiliary(|machine| {
        let bus = &mut machine.bus;
        bus.pcm.arm(bus.audio.output_index);
    });
}

/// Publishes or discards the captured host PCM.
pub(in crate::tdo) fn finish_pcm(system: &mut System<Tdo>, keep: bool, audio: &mut impl AudioSink) {
    system
        .access(&KEY)
        .with_auxiliary(|machine| machine.bus.pcm.finish(keep, audio));
}

impl TdoExt for System<Tdo> {
    fn tdo_power_on(
        config: TdoConfig,
        firmware: TdoFirmware,
        instance: NonZeroU64,
    ) -> Result<Self, TdoBootError> {
        Tdo::power_on(config, firmware, None, instance)
    }

    fn tdo_power_on_with_disc(
        config: TdoConfig,
        firmware: TdoFirmware,
        disc: TdoDisc,
        instance: NonZeroU64,
    ) -> Result<Self, TdoBootError> {
        Tdo::power_on(config, firmware, Some(disc), instance)
    }

    fn tdo_open_tray(&mut self) {
        move_tray(self, MeiDrive::open_tray_now);
    }

    fn tdo_close_tray(&mut self) {
        move_tray(self, |drive| drive.close_tray_now(false));
    }

    fn tdo_close_tray_empty(&mut self) {
        move_tray(self, |drive| drive.close_tray_now(true));
    }

    fn tdo_schedule_tray_open(&mut self, at: u64) {
        schedule_tray(self, TRAY_OP_OPEN, at);
    }

    fn tdo_schedule_tray_close(&mut self, at: u64) {
        schedule_tray(self, TRAY_OP_CLOSE, at);
    }

    fn tdo_schedule_tray_close_empty(&mut self, at: u64) {
        schedule_tray(self, TRAY_OP_CLOSE_EMPTY, at);
    }

    fn tdo_config(&self) -> TdoConfig {
        self.machine().bus.config
    }

    fn tdo_timebase(&self) -> TdoTimebase {
        self.machine().bus.timebase
    }

    fn tdo_madam(&self) -> &Madam {
        &self.machine().bus.madam
    }

    fn tdo_set_pad(&mut self, slot: u8, host: Option<u16>) -> bool {
        self.tdo_set_controller(slot, host.map(|buttons| TdoController::Pad { buttons }))
    }

    fn tdo_set_controller(&mut self, slot: u8, host: Option<TdoController>) -> bool {
        host_edit(self, |machine| {
            let bus = &mut machine.bus;
            bus.pbus.set_controller(slot, host, bus.timebase)
        })
    }

    fn tdo_pbus(&self) -> &TdoPbusState {
        &self.machine().bus.pbus
    }

    fn tdo_clio(&self) -> &Clio {
        &self.machine().bus.clio
    }

    fn tdo_dspp(&self) -> &Dspp {
        &self.machine().bus.dspp
    }

    fn tdo_audio(&self) -> &TdoAudioState {
        &self.machine().bus.audio
    }

    fn tdo_run_until_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        sink: &mut impl AudioSink,
    ) -> RunOutcome<<X::Obs as Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        arm_pcm(self);
        let outcome = self.run_until(exec, target, recovery);
        finish_pcm(self, matches!(outcome, RunOutcome::Reached(_)), sink);
        outcome
    }

    fn tdo_overlay_active(&self) -> bool {
        self.machine().bus.board.overlay_active
    }

    fn tdo_dram(&self) -> &[u8] {
        self.machine().bus.dram.bytes()
    }

    fn tdo_vram(&self) -> &[u8] {
        self.machine().bus.vram.bytes()
    }

    fn tdo_write_host_ram(&mut self, address: u32, bytes: &[u8]) -> bool {
        host_edit(self, |machine| {
            let bus = &mut machine.bus;
            match address {
                0..=0x001F_FFFF => bus.dram.write(address as usize, bytes),
                0x0020_0000..=0x002F_FFFF => {
                    bus.vram.write((address - 0x0020_0000) as usize, bytes)
                }
                _ => false,
            }
        })
    }

    fn tdo_nvram(&self) -> &[u8] {
        self.machine().bus.nvram.bytes()
    }

    fn tdo_xbus(&self) -> &XbusFabric {
        &self.machine().bus.xbus
    }

    fn tdo_drive(&self) -> &MeiDrive {
        &self.machine().bus.drive
    }

    fn tdo_drive_buffer(&self) -> &[u8] {
        self.machine().bus.drive_buf.bytes()
    }

    fn tdo_sam(&self) -> &[u8] {
        self.machine().bus.sam.bytes()
    }

    fn next_tdo_field_cut(&self) -> Time {
        self.tdo_field().target
    }

    fn tdo_field(&self) -> TdoField {
        let start = self.cut();
        let bus = &self.machine().bus;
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

        partial_field(self.machine(), start, standard)
    }

    fn tdo_field_info(&self, field: TdoField) -> Option<FieldInfo> {
        if self.cut() != field.target {
            return None;
        }
        let bus = &self.machine().bus;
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

    fn finish_tdo_field<'a>(&self, field: TdoField, writer: FieldWriter<'a>) -> Option<Field<'a>> {
        let info = self.tdo_field_info(field)?;
        Some(writer.finish_source(info, SourceId::TdoClio, field.video_origin))
    }

    fn run_tdo_until_video(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
    ) -> RunOutcome<Infallible> {
        run_video_with_tap(self, target, recovery, video, &mut ())
    }

    fn run_tdo_until_av(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
    ) -> RunOutcome<Infallible> {
        run_av_with_tap(self, target, recovery, video, audio, &mut ())
    }

    fn run_tdo_field(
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
}

impl TdoStateExt for System<Tdo> {
    fn tdo_state_identity(&self) -> ([u8; 16], u32, u64) {
        let state = self.state();
        (
            state.configuration_fingerprint(),
            state.behaviour_epoch(),
            state.schema_digest(),
        )
    }

    fn tdo_positional_len(&self) -> usize {
        top_state::size_bound(self.state())
    }

    fn tdo_save_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<TdoMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(self.state(), Form::Positional, out, scratch)
    }

    fn tdo_load_positional(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<TdoMachine>,
    ) -> Result<(), StateError> {
        self.access(&KEY)
            .replace_state(|machine| top_state::decode(machine, Form::Positional, input, scratch))
    }

    fn tdo_file_tools(&self) -> Result<TdoFileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) = self
            .machine()
            .parameters
            .with_identity(|id| file::buffer_requirements(self.state(), id, &mut scratch))?;
        Ok(TdoFileTools {
            scratch,
            directory: Directory::try_new(chunks)?,
            bound,
        })
    }

    fn tdo_save_file(&self, out: &mut [u8], tools: &mut TdoFileTools) -> Result<usize, Error> {
        self.machine()
            .parameters
            .with_identity(|id| file::encode(self.state(), id, out, &mut tools.scratch))
    }

    fn tdo_load_file(
        &mut self,
        input: &[u8],
        tools: &mut TdoFileTools,
    ) -> Result<LoadReport, Error> {
        let params = &self.machine().parameters;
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
        self.access(&KEY).replace_state(|machine| {
            identity_copy.with_identity(|id| {
                file::decode(
                    machine,
                    id,
                    input,
                    &mut tools.scratch,
                    &mut tools.directory,
                    MediaPolicy::Require,
                )
            })
        })
    }
}

impl TdoDebugExt for System<Tdo> {
    fn tdo_registers(&self) -> &Arm60State {
        self.machine().arm.state()
    }

    fn tdo_peek_word(&self, addr: u32) -> u32 {
        self.machine().bus.peek_word(addr)
    }

    fn tdo_peek_byte(&self, addr: u32) -> u8 {
        self.machine().bus.peek_byte(addr)
    }

    fn tdo_video_setup_reached(&self) -> bool {
        self.machine().bus.board.video_setup_reached
    }

    fn tdo_peek_sport_sam(&self) -> &[u8] {
        &self.machine().bus.sam.bytes()[SAM_SPORT_OFFSET..SAM_SPORT_OFFSET + SAM_PAGE_BYTES]
    }

    fn tdo_peek_vdl_current_row(&self) -> &[u8] {
        &self.machine().bus.sam.bytes()[SAM_VDL_CURR_OFFSET..SAM_VDL_CURR_OFFSET + SAM_LINE_BYTES]
    }

    fn tdo_peek_vdl_previous_row(&self) -> &[u8] {
        &self.machine().bus.sam.bytes()[SAM_VDL_PREV_OFFSET..SAM_VDL_PREV_OFFSET + SAM_LINE_BYTES]
    }

    fn tdo_peek_vdl_state(&self) -> VdlDmaSnapshot {
        self.machine().bus.madam.peek_vdl_state()
    }

    fn tdo_peek_sport_flash_color(&self) -> u32 {
        self.machine().bus.madam.peek_sport_flash_color()
    }

    fn tdo_peek_cel_state(&self) -> CelSnapshot {
        self.machine().bus.madam.peek_cel_state()
    }

    fn tdo_cel_busy(&self) -> bool {
        self.machine().bus.madam.cel_busy()
    }

    fn tdo_cel_paused(&self) -> bool {
        self.machine().bus.madam.cel_paused()
    }

    fn tdo_peek_plut(&self) -> &[u16; 32] {
        self.machine().bus.madam.plut()
    }

    fn tdo_peek_matrix_state(&self) -> MatrixSnapshot {
        self.machine().bus.madam.peek_matrix_state()
    }

    fn tdo_matrix_busy(&self) -> bool {
        self.machine().bus.madam.matrix_busy()
    }

    fn run_tdo_until_av_with_faults(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        faults: &mut TdoFaultProbe,
    ) -> RunOutcome<Infallible> {
        run_av_with_tap(self, target, recovery, video, audio, faults)
    }

    fn run_tdo_observed_with_video<O: Observer>(
        &mut self,
        inspect: &mut Inspect<O>,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
    ) -> RunOutcome<O::Reason> {
        let from = self.cut();
        if Tdo::reference_bounds(self.machine(), from, target).is_none() {
            return RunOutcome::InvalidTarget;
        }
        if inspect.stopping {
            return RunOutcome::InvalidPolicy;
        }
        if let Some(outcome) = settled(self, target, recovery) {
            return outcome;
        }
        let table = Tdo::table(inspect.table);
        let mut run = Execution::new_reference(inspect, target, table);
        let mut access = self.access(&KEY);
        let mut pass = access.begin_pass();
        pass.machine_mut()
            .run_with_video(&mut run, from.edge, video);
        pass.commit(target);
        RunOutcome::Reached(target)
    }

    fn tdo_arm_memory(&self) -> ArmMemory<'_> {
        ArmMemory::new(&self.machine().bus)
    }

    fn run_tdo_until_av_with_swi(
        &mut self,
        target: Time,
        recovery: &mut Slot<TdoMachine>,
        video: &mut impl FrameSink,
        audio: &mut impl AudioSink,
        trace: &mut SwiTrace,
        resolve: SwiResolver,
    ) -> RunOutcome<Infallible> {
        run_av_with_tap(
            self,
            target,
            recovery,
            video,
            audio,
            &mut Capture { trace, resolve },
        )
    }

    fn run_tdo_until_av_with_faults_and_swi(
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
        run_av_with_tap(self, target, recovery, video, audio, &mut tap)
    }
}

impl Debugger {
    pub(in crate::tdo) fn validate_target(&self, target: Time) -> Result<Time, DebugError> {
        let from = self.cut();
        if Tdo::reference_bounds(self.system.machine(), from, target).is_none() {
            return Err(DebugError::InvalidTarget);
        }
        self.system.state().canonical()?;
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
        arm_pcm(system);
    }
    let mut access = system.access(&KEY);
    let mut pass = access.begin_pass();
    let mut play = Play;
    let mut run = Execution::new_reference(&mut play, target, &TABLE);
    let reached = pass.machine_mut().run_loop(&mut run, from.edge, video, tap);
    pass.commit(Time::tdo(reached));
}
