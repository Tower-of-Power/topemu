// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance family (M-GBA, epic #458).
//!
//! The unit headers are the hardware specification. The board owns bus
//! arbitration, the reference grid and the attachment points in `devices`.
//!
//! ## Physical units
//!
//! Console units are in `top-gba` and Game Pak units in `top_cart::gba`; both
//! keep their paths here by re-export. "Kernel" says whether a unit needs
//! `crate::exec`.
//!
//! | Unit | Where | Connector | Kernel |
//! |------|-------|-----------|--------|
//! | Console board: CPU sequencing, RAM, bus arbitration | `board`, `board::{quiet, guest}`; `top_arm::gba` | owns the slots in `devices` | master list only |
//! | Address decode and byte lanes | `top_gba::bus` | board bus | no |
//! | DMA controller | `top_gba::dma` | `ports::DmaRequest`, board bus | no |
//! | Timers | `top_gba::timers` | overflows by `ports::TimerId` | no |
//! | Interrupt controller and keypad | `top_gba::irq` | request lines, CPU IRQ pin | no |
//! | Halt, STOP and clock resume | `top_gba::power` | wake lines | no |
//! | Game Pak prefetch buffer | `top_gba::prefetch` | Game Pak bus | no |
//! | Picture chip and LCD timing | `top-agb-ppu` | video port and DMA requests | no |
//! | Sound: PSG, FIFOs, PWM | `top_gba::sound`; `top-gb-apu` | timer overflows, `ports::FifoRequests` | no |
//! | BIOS mask ROM, with the embedded open image | `top_gba::firmware` | board bus | no |
//! | Serial port | `top_gba::sio` | `ports::{SioPins, SioDrive}` | no |
//! | Link cable | `top_gba::link_cable` | one `SioPins` end per console | no |
//! | Game Pak with its mapper and backup chip | `top_cart::gba::cart`, `cart::{backup, flash, eeprom}` | `ports::{RomOp, ByteOp, PakBeat, CartSignals}` | no |
//! | Game Pak GPIO devices: clock, sensors, rumble | `cart::{gpio, rtc, sensors}` | the pak's GPIO pins | no |
//! | GBA Video pak | `cart::video_pak` | Game Pak slot | no |
//! | e-Reader and its cards | `cart::ereader` | Game Pak slot, card input | no |
//! | Emulator debug-log ports (not hardware) | `top_gba::log_ports` | undecoded I/O | no |
//! | One console, and two to four on a cable | this file, `link` | `Composition` | yes |
//! | Launch, state, picture, debugger and cheats of those machines | `multiboot`, `state`, `link::state`, `frame`, `debug`, `cheats` | `System` | yes, except `multiboot` |
//!
//! Kernel contact is in this file, `link` (the two compositions), `board` (the
//! master list) and the `impl System` blocks of `frame`, `state`,
//! `link::state`, `debug` and `cheats`.

pub mod board;
mod cheats;
pub mod debug;
mod devices;
mod frame;
pub mod link;
pub mod multiboot;
pub mod state;

pub use top_cart::gba::{cart, ports::InputError};
use top_gba::{bus, log_ports, power, prefetch};
pub use top_gba::{dma, firmware, identity, irq, ports, sio, sound, timers};

pub use firmware::{
    BIOS_LEN, DIRECT_PRESET_REV, GbaEntry, GbaFirmwareError, GbaFirmwareSource, OPEN_BIOS_SHA256,
    STOCK_BIOS_SHA256, open_gba_bios, resolve_gba_firmware,
};
pub use frame::{GBA_LCD_HEIGHT, GBA_LCD_WIDTH, GbaField, GbaVideoArena};
pub use identity::{
    BiosImage, CardId, CartInput, FlashId, GbaBoot, GbaConsole, GbaContent, GbaIdentity, GbaInput,
    GbaInputEvent, KeyMask, MediaId, SaveHardware, SeatId, SensorSample, Sha256, U12,
};
pub use log_ports::gba_log_ports_extensions;
pub use multiboot::{
    GBA_MULTIBOOT_ENTRY, GBA_MULTIBOOT_HEADER_LEN, GBA_MULTIBOOT_IMAGE_MAX,
    GBA_MULTIBOOT_IMAGE_MIN, GBA_MULTIBOOT_STATUS, GbaMultibootError, GbaMultibootImage,
    GbaMultibootState, GbaMultibootStatus, GbaMultibootTransfer,
};
pub use ports::{
    ByteOp, CartAccess, CartSignals, DmaChannel, DmaFraming, DmaRequest, FifoRequests, PakBeat,
    PakInitiator, PakSequence, PakWindow, RomOp, RumbleTransition, SioDrive, SioPins, SioSignals,
    TimerId,
};
pub use sound::{DirectFifo, PcmSample, Sound, SoundState, SoundStems};
pub use top_arm::disasm::{Arm7Instruction, Thumb};
pub use top_arm::gba::GbaSnapshot;
pub use top_bus::Size;
pub use top_bus::arm::{ArmDebugContext, ArmDebugEvent};
pub use top_time::gba::{CutError, GbaCut, GbaTimebase, MasterCycle};

/// Canonical native LCD and PCM source tags.
pub const GBA_VIDEO_SOURCE: top_bus::av::SourceId = top_bus::av::SourceId::GbaLcd;
pub const GBA_AUDIO_SOURCE: top_bus::av::SourceId = top_bus::av::SourceId::GbaSound;

use alloc::vec::Vec;
use top_bus::ProbeEvent;
use top_bus::av::FrameSink;
use top_state::{MachineIdentity, StateError, Synced};
use top_time::{DomainId, Time};

use crate::{
    System,
    exec::{Composition, Exec, Execution, ResourceTable, TableKind, static_table},
};

pub use board::{GbaCartConfig, GbaConfig, GbaConfigError};
pub use cheats::{GBA_MAX_CHEATS, GbaCheatError};
pub use debug::{
    GbaBeat, GbaDebugView, GbaDebugWrite, GbaEvent, GbaGrant, GbaIoView, GbaProbeSink,
    GbaRamFreeze, GbaRegion, GbaStop, GbaWait, GbaWriter, MutationError, PeekError,
};
pub use state::{
    GBA_BEHAVIOR_EPOCH, GBA_MACHINE_TAG, GbaSlot, GbaStateScratch, gba_ereader_layout,
    gba_file_layouts, gba_log_ports_layout, gba_multiboot_layout, gba_sensor_layout,
    gba_video_pak_layout, layout_identity,
};

static TABLE: &ResourceTable = static_table!(ResourceTable::exact::<
    { board::MASTER_COUNT },
    { crate::exec::Resource::Global as usize + 1 },
>(|seed| seed ^ 0x4742_4131_0002_0001));

/// One standalone AGB system.
pub struct Gba;

impl Composition for Gba {
    type Machine = board::Machine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Gba;

    fn table(_: TableKind) -> &'static ResourceTable {
        TABLE
    }

    fn scalar_seed(m: &Self::Machine) -> state::Scalars {
        m.scalars()
    }

    fn run<X: Exec>(m: &mut Self::Machine, exec: &mut Execution<'_, X>, _: u64) {
        loop {
            if !X::OBSERVED {
                m.run_quiet(exec.target, &mut ());
            }
            let at = m.next();
            exec.check_frontier(at.min(exec.target));
            if at >= exec.target {
                break;
            }
            exec.verify_cut(at);
            if X::OBSERVED {
                let mut trace = |event| match event {
                    GbaEvent::Arm {
                        event,
                        committed: false,
                        ..
                    } => exec.probe(&event),
                    GbaEvent::Arm {
                        event,
                        at,
                        committed: true,
                    } => exec.probe_committed(&event, Some(at.edge())),
                    GbaEvent::Retired { at, .. } => exec.probe_committed(
                        &ProbeEvent::InsnEnd {
                            master: 0,
                            at: at.edge(),
                        },
                        Some(at.edge()),
                    ),
                    _ => {}
                };
                m.step(at, &mut (), Some(&mut trace));
            } else {
                m.step(at, &mut (), None);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunError {
    ForeignTime(CutError),
    PastCut,
    State(StateError),
}

/// Reusable private recovery image and the sink receiving the accepted prefix.
pub struct GbaRunWorkspace<'a> {
    state: GbaRunState,
    output: &'a mut dyn FrameSink,
}

/// Recovery and one-use stop context, independent of the output borrow.
pub struct GbaRunState {
    recovery: GbaSlot,
    reasons: Vec<GbaEvent>,
    resume: Option<Resume>,
}

struct Resume {
    instance: u64,
    cut: GbaCut,
    history: u64,
    inputs: u64,
    revision: u64,
    events: Vec<GbaEvent>,
}

/// # Errors
/// Rejects invalid media, identities and unsupported attachments.
pub fn new_gba(config: GbaConfig) -> Result<System<Gba>, GbaConfigError> {
    let fingerprint = config.validate()?;
    let instance = config.instance;
    let machine = board::Machine::mount(config, fingerprint)?;
    let mut synced = Synced::new(
        machine,
        instance,
        &MachineIdentity {
            fingerprint,
            behaviour_epoch: GBA_BEHAVIOR_EPOCH,
            tables: TABLE.fingerprint(),
            continuations: &[gba_file_layouts()[0].2],
            host_event_capacity: board::INPUT_CAPACITY,
        },
    )
    .map_err(GbaConfigError::State)?;
    synced.set_cut(Time::gba(0));
    Ok(System::new(synced))
}

fn queue_seat_input(
    board: &mut board::Machine,
    cut: GbaCut,
    input: GbaInputEvent,
) -> Result<(), InputError> {
    let edge = input.at.edge();
    if input.at < cut || edge == u64::MAX {
        return Err(InputError::OutsideTimeline);
    }
    let b = &mut board.board;
    if b.last_input
        .is_some_and(|last| (edge, input.seq) <= (last.edge, last.seq))
    {
        return Err(InputError::OutOfOrder);
    }
    if matches!(input.input, GbaInput::Cartridge(_)) && board.devices.cart.0.is_none() {
        return Err(InputError::UnsupportedInput);
    }
    if let GbaInput::Cartridge(CartInput::CardScan(card)) = input.input {
        let cart = board
            .devices
            .cart
            .0
            .as_ref()
            .ok_or(InputError::UnsupportedInput)?;
        let reader = cart.reader.as_ref().ok_or(InputError::UnsupportedInput)?;
        if cart.card(card).is_none() {
            return Err(InputError::UnsupportedInput);
        }
        let scheduled = b
            .inputs
            .iter()
            .flatten()
            .filter(|input| input.record[0] == 3)
            .count();
        if scheduled + reader.queued() >= cart::ereader::QUEUE {
            return Err(InputError::QueueFull);
        }
    }
    let event = board::Input {
        edge,
        seq: input.seq,
        record: input.input.to_record(),
    };
    let next = b
        .inputs
        .iter_mut()
        .find(|entry| entry.is_none())
        .ok_or(InputError::QueueFull)?;
    *next = Some(event);
    b.last_input = Some(event);
    Ok(())
}

impl System<Gba> {
    /// # Errors
    /// The firmware and media must match the configured standalone identity.
    pub fn new_gba(config: GbaConfig) -> Result<Self, GbaConfigError> {
        new_gba(config)
    }

    #[must_use]
    pub const fn gba_cut(&self) -> GbaCut {
        GbaCut::new(self.cut().edge)
    }

    #[must_use]
    pub const fn gba_identity(&self) -> GbaIdentity {
        self.machine.sys.identity
    }

    #[must_use]
    pub const fn gba_last_input_seq(&self) -> Option<u64> {
        match self.machine.sys.board.last_input {
            Some(input) => Some(input.seq),
            None => None,
        }
    }

    #[must_use]
    pub const fn gba_fingerprint(&self) -> [u8; 16] {
        self.machine.identity_fingerprint()
    }

    /// Edges the cartridge motor has run since power-on, `None` on boards
    /// without one. Hosts derive the duty of a confirmed field from it.
    #[must_use]
    pub fn gba_motor_on_edges(&self) -> Option<u64> {
        let pak = self.machine.sys.devices.cart.0.as_ref()?;
        if !pak.wiring().gpio.is_some_and(|gpio| gpio.rumble) {
            return None;
        }
        Some(pak.sensor_state()?.motor_on_edges(self.gba_cut()))
    }

    /// Canonical backup payload of the Game Pak, for persistence. Empty
    /// without writable backing.
    #[must_use]
    pub fn gba_backup_bytes(&self) -> &[u8] {
        self.machine
            .sys
            .devices
            .cart
            .0
            .as_ref()
            .map_or(&[], cart::Cartridge::backup_bytes)
    }

    /// The running calendar, on boards with an RTC.
    #[must_use]
    pub fn gba_rtc(&self) -> Option<cart::RtcSeed> {
        let pak = self.machine.sys.devices.cart.0.as_ref()?;
        pak.rtc_at(self.gba_cut())
    }

    #[must_use]
    pub fn next_frame_cut(&self) -> Time {
        let target = self.machine.sys.next_frame();
        if target <= self.gba_cut().edge() {
            self.gba_field_target(self.gba_field()).into()
        } else {
            Time::gba(target)
        }
    }

    #[must_use]
    pub fn gba_workspace<'a>(&self, output: &'a mut dyn FrameSink) -> GbaRunWorkspace<'a> {
        GbaRunWorkspace {
            state: self.gba_run_state(),
            output,
        }
    }

    #[must_use]
    pub fn gba_run_state(&self) -> GbaRunState {
        GbaRunState {
            recovery: self.gba_slot(),
            reasons: Vec::new(),
            resume: None,
        }
    }

    #[must_use]
    pub fn gba_has_ereader(&self) -> bool {
        self.machine
            .sys
            .devices
            .cart
            .0
            .as_ref()
            .is_some_and(|cart| cart.reader.is_some())
    }

    #[must_use]
    pub fn gba_has_card(&self, id: CardId) -> bool {
        self.machine
            .sys
            .devices
            .cart
            .0
            .as_ref()
            .is_some_and(|cart| cart.card(id).is_some())
    }

    /// Install verified immutable optical data for future input or restore.
    ///
    /// # Errors
    /// Requires a mounted e-Reader.
    pub fn attach_gba_card(&mut self, swipe: cart::ereader::Swipe) -> Result<(), InputError> {
        let cart = self
            .machine
            .sys
            .devices
            .cart
            .0
            .as_mut()
            .filter(|cart| cart.reader.is_some())
            .ok_or(InputError::UnsupportedInput)?;
        cart.attach_card(swipe);
        Ok(())
    }

    /// # Errors
    /// Rejects past, unordered, unsupported and non-standalone input before
    /// changing the bounded queue.
    pub fn queue_input(&mut self, input: GbaInputEvent) -> Result<(), InputError> {
        if input.seat != SeatId(0) {
            return Err(InputError::WrongSeat);
        }
        let cut = self.gba_cut();
        queue_seat_input(&mut self.machine.sys, cut, input)?;
        self.debug_admissions = self.debug_admissions.wrapping_add(1);
        Ok(())
    }

    /// # Errors
    /// A target must be on the GBA grid and at or after the current cut.
    pub fn run_to_time(
        &mut self,
        target: Time,
        out: &mut dyn FrameSink,
    ) -> Result<GbaCut, RunError> {
        self.run_to(
            GbaCut::try_from(target).map_err(RunError::ForeignTime)?,
            out,
        )
    }

    /// Advance the common scheduler and publish the half-open output prefix.
    ///
    /// # Errors
    /// A target preceding the current cut is rejected without side effects.
    pub fn run_to(&mut self, target: GbaCut, out: &mut dyn FrameSink) -> Result<GbaCut, RunError> {
        self.check_target(target)?;
        if target != self.gba_cut() {
            self.machine.sys.mutation_admitted = false;
            self.replay_prefix(target, out, None, &[]);
        }
        Ok(target)
    }

    /// Discover a stop using silent outputs, restore the entry slot, and
    /// publish the accepted prefix on one replay through the same scheduler.
    ///
    /// # Errors
    /// Invalid cuts and incompatible recovery slots leave the machine intact.
    pub fn run_stoppable(
        &mut self,
        target: GbaCut,
        workspace: &mut GbaRunWorkspace<'_>,
        probes: &mut dyn GbaProbeSink,
    ) -> Result<GbaStop, RunError> {
        self.run_gba_observed(
            target,
            None,
            &mut workspace.state,
            workspace.output,
            probes,
            &[],
        )
    }

    /// Run to the retained field boundary, a caller limit, or an observed stop.
    ///
    /// # Errors
    /// Invalid cuts and incompatible recovery slots leave the machine intact.
    pub fn run_gba_field_stoppable(
        &mut self,
        field: GbaField,
        limit: GbaCut,
        state: &mut GbaRunState,
        output: &mut dyn FrameSink,
        probes: &mut dyn GbaProbeSink,
    ) -> Result<GbaStop, RunError> {
        self.run_gba_observed(limit, Some(field), state, output, probes, &[])
    }

    /// Run an Exact field with host-only WRAM freezes applied at field edges.
    ///
    /// # Errors
    /// Invalid cuts and incompatible recovery slots leave the machine intact.
    pub fn run_gba_field_with_freezes(
        &mut self,
        field: GbaField,
        limit: GbaCut,
        state: &mut GbaRunState,
        output: &mut dyn FrameSink,
        probes: &mut dyn GbaProbeSink,
        freezes: &[GbaRamFreeze<'_>],
    ) -> Result<GbaStop, RunError> {
        self.run_gba_observed(limit, Some(field), state, output, probes, freezes)
    }

    fn run_gba_observed(
        &mut self,
        target: GbaCut,
        field: Option<GbaField>,
        state: &mut GbaRunState,
        output: &mut dyn FrameSink,
        probes: &mut dyn GbaProbeSink,
        freezes: &[GbaRamFreeze<'_>],
    ) -> Result<GbaStop, RunError> {
        self.check_target(target)?;
        if target == self.gba_cut() {
            return Ok(GbaStop {
                cut: target,
                reasons: Vec::new(),
                access: self.gba_pending_grant(),
            });
        }
        top_state::save(&mut self.machine, &mut state.recovery)?;
        state.reasons.clear();
        let revision = probes.rules_revision();
        let mut pending = state
            .resume
            .take()
            .filter(|resume| {
                resume.instance == self.machine.instance()
                    && resume.cut == self.gba_cut()
                    && resume.history == self.debug_epoch
                    && resume.inputs == self.debug_admissions
                    && resume.revision == revision
            })
            .map_or_else(Vec::new, |resume| resume.events);
        let mut resumed = Vec::new();
        let mut accepted = target;
        loop {
            let edge = self.machine.sys.next();
            let mut field_boundary = false;
            if let Some(field) = field {
                let bound = self.gba_field_target(field);
                if edge >= bound.edge() {
                    accepted = accepted.min(bound);
                    if edge > accepted.edge() {
                        break;
                    }
                    // Inspect the boundary once, without following the next interval.
                    field_boundary = true;
                }
            }
            // Probe the accepted edge on disposable state for equal-cut
            // pre-phase reasons. Replay still excludes that entire edge.
            if edge == u64::MAX || edge > accepted.edge() {
                break;
            }
            let mut discover = |event: GbaEvent| {
                let cut = GbaCut::new(event.at().edge() + u64::from(event.committed()));
                if cut > accepted {
                    return;
                }
                if let Some(index) = pending.iter().position(|key| *key == event) {
                    resumed.push(pending.remove(index));
                    return;
                }
                if !probes.should_stop(event) {
                    return;
                }
                if cut < accepted {
                    accepted = cut;
                    state.reasons.clear();
                }
                state.reasons.push(event);
            };
            self.machine
                .sys
                .step_with_freezes(edge, &mut (), Some(&mut discover), freezes, None);
            if field_boundary {
                break;
            }
        }
        top_state::load(&mut self.machine, &mut state.recovery)?;
        self.replay_prefix(accepted, output, Some((probes, &mut resumed)), freezes);
        self.machine.sys.mutation_admitted = !state.reasons.is_empty();
        state.reasons.sort_by_key(|event| event.rank());
        resumed.retain(|event| event.at() == accepted);
        resumed.extend(
            state
                .reasons
                .iter()
                .copied()
                .filter(|event| !event.committed()),
        );
        if !resumed.is_empty() {
            state.resume = Some(Resume {
                instance: self.machine.instance(),
                cut: accepted,
                history: self.debug_epoch,
                inputs: self.debug_admissions,
                revision,
                events: resumed,
            });
        }
        Ok(GbaStop {
            cut: accepted,
            reasons: core::mem::take(&mut state.reasons),
            access: self.gba_pending_grant(),
        })
    }

    fn check_target(&self, target: GbaCut) -> Result<(), RunError> {
        self.machine.canonical()?;
        if target < self.gba_cut() {
            Err(RunError::PastCut)
        } else {
            Ok(())
        }
    }

    fn replay_prefix(
        &mut self,
        target: GbaCut,
        out: &mut dyn FrameSink,
        mut observation: Option<(&mut dyn GbaProbeSink, &mut Vec<GbaEvent>)>,
        freezes: &[GbaRamFreeze<'_>],
    ) {
        let mut events = Vec::new();
        let capture = observation
            .as_ref()
            .is_some_and(|(probe, _)| probe.raster_capture());
        let audio = observation
            .as_ref()
            .is_some_and(|(probe, _)| probe.audio_monitor());
        loop {
            let at = self.machine.sys.next();
            if at >= target.edge() {
                break;
            }
            if let Some((probe, resumed)) = &mut observation {
                let mut pwm = None;
                self.machine.sys.step_with_freezes(
                    at,
                    out,
                    Some(&mut |event| {
                        if let Some(index) = resumed.iter().position(|key| *key == event) {
                            resumed.remove(index);
                            probe.resumed(event);
                        } else {
                            probe.committed(event);
                        }
                        if capture {
                            events.push(event);
                        }
                    }),
                    freezes,
                    if audio { Some(&mut pwm) } else { None },
                );
                if audio {
                    probe.monitor_audio_edge(GbaCut::new(at), self.gba_sound(), pwm);
                }
                if !events.is_empty() {
                    let (line, cycle) = self.gba_ppu().raster();
                    probe.raster_events(self.machine.sys.board.fields, line, cycle, &events);
                    events.clear();
                }
            } else {
                self.machine
                    .sys
                    .step_with_freezes(at, out, None, freezes, None);
            }
        }
        self.machine.set_cut(target.into());
    }
}

#[cfg(test)]
mod tests;
