// SPDX-License-Identifier: MPL-2.0
//! Native Neo Geo CD composition (ADR-0016).
//!
//! ## Physical units and connectors
//!
//! | Unit or connector | Implementation | Kernel needed |
//! |---|---|---|
//! | Front, early top, late top and CDZ main boards (68000, Z80, RAM, input and upload decode, watchdog and sound mailbox) | `mod.rs`, `board`, `bus`, `firmware`; `top_ngcd::{irq, profile}` | Assembly, decode and bus wiring |
//! | Video and sound chips | `top_lspc`, `top_opnb`; `board`, `audio` | Board adapters and scheduling |
//! | Controller ports | `board` (input register decode), `mod.rs` (host inputs) | Yes |
//! | Built-in memory card and board interface | `board`, `mod.rs` | Yes |
//! | CD transport, lid, disc and ten-nibble command/response link | `drive`, `options` | Drive orchestration and shared disc support |
//! | LC89515/LC89513 sector decoder | `decoder` | Shared disc support |
//! | Program DMA and upload aperture | `dma`, `board` | Board controls, memory and decoder transfer |

mod audio;
mod board;
mod bus;
mod debugger;
mod decoder;
mod dma;
mod drive;
mod ext;
mod firmware;
mod options;
mod protection_catalogue;
mod state;
mod telemetry;
pub(crate) use telemetry::{NeoBusObserve, PcmTap};

#[cfg(test)]
mod tests;

use crate::{
    Composition, Exec, Execution, Frame, MachineOwner, MediaFault, Resource, ResourceTable, Rewind,
    RunFault, RunOutcome, Scratch, SubmitError, System, TableKind,
    profile::{Hooks, Stage},
};
use alloc::boxed::Box;
use audio::Audio;
use board::{CARD, Controls, Memory, PCM};
use core::num::NonZeroU64;
use sha2::{Digest, Sha256};
use state::{FileConfig, validate_cut};
use top_bus::{
    CycleReq, EdgeRule, Event, Filter, InputKind, Limit, Master, ProbeEvent, Received, Receiver,
    RecordPhase, Size, Stop, Transaction,
};
use top_m68000::{Config, Inputs, M68000};
use top_state::{
    Form, MachineIdentity, Slot, StateError, Stateful, Synced,
    file::{self, Directory, Error, LoadReport, MediaPolicy},
    pod_enum, pod_struct,
};
use top_time::{ClockDef, DomainId, Ratio, Time, Timebase};
use top_z80::{Silicon, Z80, Z80Config, Z80Inputs};

use NgcdTimebase as Grid;
pub use debugger::{
    NgcdController, NgcdCpu, NgcdDebugMemory, NgcdDecoder, NgcdMemoryChange, NgcdMemoryWrite,
    NgcdWriteSpace,
};
pub use drive::{Disc, DiscAdmissionError};
pub use ext::{NgcdDebugExt, NgcdExt, NgcdStateExt};
pub use firmware::{Firmware, FirmwareIdentity, FirmwareSize};
pub use options::{
    BootRecordOverlayRule, CdSpeed, DECODER_TIMING_REVISION, HARDCORE_PROTECTION_NOTICE,
    NgcdBootError, NgcdFirmwareClass, NgcdOptions, PROTECTION_HACK, PROTECTION_RULES_VERSION,
    PositionIndexRule, ProtectionEvidenceUnavailable, ProtectionMode, ProtectionRuleKey,
    ProtectionRules, ProtectionStatus, ProtectionSubstitution, RecognitionRule, SPEED_ALLOWLIST,
    SPEED_QUALIFICATION_LABEL, SpeedAllowlistRow, SpeedBudget, classify_firmware,
    is_speed_available, is_speed_qualified, native_only_reason, qualified_speeds,
    speed_allowlist_row,
};
pub use state::NgcdScalars;
pub use top_lspc::{
    Beam, Controls as LspcControls, HEIGHT as VIDEO_HEIGHT, HitTest as LspcHitTest, Pixel, Signal,
    Surface, WIDTH as VIDEO_WIDTH,
};
pub use top_ngcd::irq;
pub use top_ngcd::profile::{Board, CARD_LEN, Profile, Region, SYSTEM_ROM_LEN, ZOOM_ROM_LEN};
pub use top_opnb::{OpnbSnapshot, StemMask};

pub use top_time::NgcdTimebase;

/// The extension traits, for callers that use the console's methods.
pub mod prelude {
    pub use super::{NgcdDebugExt, NgcdExt, NgcdStateExt};
}

/// Player-menu input schedule `(field, duration, pad, start_select)` that
/// selects `SYSTEM = CDZ` and saves it from a blank card under Universe BIOS
/// CD 3.2 and 3.3 (see `board.rs` §6.2, reference 747).
pub const UNIVERSE_CDZ_CARD_PREP_INPUTS: [(u64, u64, u8, u8); 5] = [
    (180, 10, 0x10, 1), // Skip the intro with A + Start.
    (400, 20, 0, 2),    // Select opens Universe settings.
    (500, 4, 0x02, 0),  // Down to SYSTEM.
    (550, 4, 0x08, 0),  // Right to CDZ.
    (600, 4, 0x40, 0),  // C saves and restarts the player.
];

/// Field count to run the empty CDZ player when preparing a blank card for
/// Universe BIOS ([`UNIVERSE_CDZ_CARD_PREP_INPUTS`]).
pub const UNIVERSE_CDZ_CARD_PREP_FIELDS: u64 = 650;

/// Failure preparing a blank CDZ memory card through the Universe BIOS player.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UniverseCardPrepError {
    NotCdzBoard,
    Boot(StateError),
    Input,
    StoppedEarly,
    DidNotSaveCdz,
}

impl core::fmt::Display for UniverseCardPrepError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::NotCdzBoard => f.write_str("Universe BIOS card preparation requires a CDZ board"),
            Self::Boot(error) => write!(f, "CDZ player boot failed: {error:?}"),
            Self::Input => f.write_str("failed to queue CDZ player setup input"),
            Self::StoppedEarly => f.write_str("CDZ player setup stopped before completion"),
            Self::DidNotSaveCdz => f.write_str("Universe player did not save SYSTEM = CDZ"),
        }
    }
}

impl core::error::Error for UniverseCardPrepError {}

/// Returns `true` when `bytes` is a full 8 KiB Neo Geo CD memory card with
/// every byte zeroed.
#[must_use]
pub fn is_blank_card(bytes: &[u8]) -> bool {
    bytes.len() == CARD_LEN && bytes.iter().all(|&b| b == 0)
}

/// Boot an empty CDZ player on a blank card and replay
/// [`UNIVERSE_CDZ_CARD_PREP_INPUTS`] so Universe BIOS CD writes `SYSTEM = CDZ`
/// itself. Never patches card bytes directly.
///
/// The caller is responsible for verifying that `firmware` is Universe BIOS CD
/// 3.2 or 3.3 before calling this helper.
///
/// # Errors
/// Reports a non-CDZ profile, boot or input failure, an early run stop, or a
/// player run whose resulting card does not have the CDZ bit saved.
pub fn prepare_universe_cdz_card(
    profile: Profile,
    firmware: Firmware,
) -> Result<[u8; CARD_LEN], UniverseCardPrepError> {
    if profile.board != Board::Cdz {
        return Err(UniverseCardPrepError::NotCdzBoard);
    }
    let mut player = Ngcd::boot(profile, firmware, None, NonZeroU64::MIN)
        .map_err(UniverseCardPrepError::Boot)?;
    for (field, duration, pad, start_select) in UNIVERSE_CDZ_CARD_PREP_INPUTS {
        for (at, buttons, switches) in [(field, pad, start_select), (field + duration, 0, 0)] {
            player
                .submit_ngcd_pad(Time::ngcd(at * Grid::FIELD), 0, buttons, switches)
                .map_err(|_| UniverseCardPrepError::Input)?;
        }
    }
    let mut slot = player.slot();
    let target = Time::ngcd(UNIVERSE_CDZ_CARD_PREP_FIELDS * Grid::FIELD);
    let outcome = player.run_until(&mut crate::Play, target, &mut slot);
    if !matches!(outcome, RunOutcome::Reached(cut) if cut == target) {
        return Err(UniverseCardPrepError::StoppedEarly);
    }
    let card: [u8; CARD_LEN] = player
        .ngcd_card()
        .try_into()
        .map_err(|_| UniverseCardPrepError::DidNotSaveCdz)?;
    // System §6.2, reference 747. Never patch a card if the menu sequence failed.
    if card[2] & 2 == 0 {
        return Err(UniverseCardPrepError::DidNotSaveCdz);
    }
    Ok(card)
}

const MAIN: u8 = 0;
const SOUND: u8 = 1;
const MAIN_CLOCK: ClockDef = ClockDef {
    domain: DomainId::Ngcd,
    period: core::num::NonZeroU64::new(Grid::M68000.get() as u64).unwrap(),
    phase: 0,
    cost: Ratio::IDENTITY,
};
const SOUND_CLOCK: ClockDef = ClockDef {
    period: core::num::NonZeroU64::new(Grid::Z80.get() as u64).unwrap(),
    ..MAIN_CLOCK
};
const MAIN_CPU: Config = Config {
    master: MAIN,
    clock: MAIN_CLOCK,
};
const SOUND_CPU: Z80Config = Z80Config {
    master: SOUND,
    domain: DomainId::Ngcd,
    period: Grid::Z80,
    silicon: Silicon::Nmos,
    private_ram_halt: false,
};
const IPL: Receiver = Receiver {
    clock: MAIN_CLOCK,
    filter: Filter::Direct,
    edge_rule: EdgeRule::Into(7),
};
const HOST_CAPACITY: usize = 32;
// The CDZ is one ahead: its data Resume stopped replaying paused sectors first.
// The last epoch of both: no data stream starts with slots from before its command.
const BEHAVIOUR_EPOCH: u32 = 14;
const CDZ_BEHAVIOUR_EPOCH: u32 = 15;
const VRAM_HYPOTHESIS: top_bus::HackId = top_bus::HackId::NgcdImmediateVram;
pub const DEFAULT_HYPOTHESES: crate::VideoHacks = crate::VideoHacks::STRICT
    .with(VRAM_HYPOTHESIS, true)
    .with(dma::HYPOTHESIS, true);
const HYPOTHESIS_SOURCE: top_bus::SourceId = top_bus::SourceId::Master(MAIN);

const fn behaviour_epoch(board: Board) -> u32 {
    match board {
        Board::Cdz => CDZ_BEHAVIOUR_EPOCH,
        Board::Front | Board::EarlyTop | Board::LateTop => BEHAVIOUR_EPOCH,
    }
}

static TABLE: ResourceTable =
    ResourceTable::exact::<2, { Resource::Global as usize + 1 }>(|seed| {
        top_state::xxh64(seed, b"NGCD board, 68000 then Z80, LSPC1, OPNB1 and CD1")
    });

/// The static native Neo Geo CD composition.
pub struct Ngcd;

pub struct NgcdConfig {
    profile: Profile,
    discs: Box<[Disc]>,
    cdz_boot_records: Box<[Option<options::CdzBootRecord>]>,
    options: NgcdOptions,
    rules_digest: [u8; 32],
}

pub struct NgcdMachine {
    /// Drive log that this board and `drive.rs` write for `DiagnosticMachine`.
    diagnostics: top_bus::telemetry::Ring,
    config: NgcdConfig,
    main: M68000,
    sound: Z80,
    memory: Memory,
    controls: Controls,
    audio: Audio,
    audio_sector: Option<(u8, u32, Frame)>,
    hypotheses: crate::VideoHacks,
    host: [Option<HostChange>; HOST_CAPACITY],
    /// Debugger sound-test hold: parks the 68000 so Z80 sound commands run alone.
    /// Non-serialized; cleared on external savestate load or integrity claims.
    hold_68000: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Input {
    Reset,
    TrayOpen(bool),
    Eject,
    Insert(u8),
    /// Bits 0–7 are Up, Down, Left, Right, A, B, C, D (one means pressed).
    Pad {
        port: u8,
        pressed: u8,
    },
    /// Bits 0–3 are P1 Start, P1 Select, P2 Start, P2 Select.
    StartSelect(u8),
}

#[derive(Clone, Copy, Default)]
#[repr(u8)]
enum InputSource {
    #[default]
    Reset,
    Tray,
    Pad1,
    Pad2,
    StartSelect,
    Eject,
    Insert,
}

pod_enum!(InputSource: u8 { Reset = 0, Tray = 1, Pad1 = 2, Pad2 = 3, StartSelect = 4, Eject = 5, Insert = 6 });

#[derive(Clone, Copy, Default)]
struct HostChange {
    at: u64,
    source: InputSource,
    data: u8,
}

pod_struct!(HostChange { 1 => at: u64, 2 => source: InputSource, 3 => data: u8 });

impl HostChange {
    const fn valid(self) -> bool {
        self.at != u64::MAX
            && match self.source {
                InputSource::Reset | InputSource::Eject => self.data == 0,
                InputSource::Tray => self.data <= 1,
                InputSource::Pad1 | InputSource::Pad2 | InputSource::Insert => true,
                InputSource::StartSelect => matches!(self.data, 0..=19 | 32..=35),
            }
    }
}

fn valid_media_queue(
    mut open: bool,
    count: usize,
    events: impl Iterator<Item = HostChange>,
) -> bool {
    for event in events {
        match event.source {
            InputSource::Tray => open = event.data != 0,
            InputSource::Eject if !open => return false,
            InputSource::Insert if !open || usize::from(event.data) >= count => return false,
            _ => {}
        }
    }
    true
}

// Interval-local only. A restore, replay or new input submission always
// starts with the deadlines derived from the retained machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Deadlines {
    board: u64,
    video: u64,
    audio: u64,
}

impl Deadlines {
    fn next(self) -> u64 {
        self.board.min(self.video).min(self.audio)
    }
}

const fn batched<X: Exec>() -> bool {
    !X::OBSERVED && !X::COUNTED && !X::STEPPED
}

/// Restricts machine edits to this family.
mod owner {
    pub struct Key(());
    pub(super) const KEY: Key = Key(());
}

impl MachineOwner for Ngcd {
    type Key = owner::Key;
}

impl Composition for Ngcd {
    type Machine = NgcdMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Ngcd;
    const PROFILE_RECOVERY: bool = true;

    fn table(_kind: TableKind) -> &'static ResourceTable {
        &TABLE
    }

    fn scalar_seed(m: &NgcdMachine) -> NgcdScalars {
        m.scalars()
    }

    fn device_can_stop(m: &NgcdMachine) -> bool {
        !m.hypotheses.used(dma::HYPOTHESIS)
            || !m.hypotheses.used(VRAM_HYPOTHESIS)
            || !m.config.discs.is_empty()
    }

    fn run<X: Exec>(m: &mut NgcdMachine, exec: &mut Execution<'_, X>, from: u64) {
        Self::run_interval(m, exec, from, Time::ngcd(exec.target()))
            .expect("fallible NGCD runs use the interval entry point");
    }

    fn run_interval<X: Exec>(
        m: &mut NgcdMachine,
        exec: &mut Execution<'_, X>,
        mut from: u64,
        _target: Time,
    ) -> Result<(), (Time, RunFault)> {
        let mut deadlines = m.deadlines(from);
        while from < exec.target() {
            debug_assert_eq!(deadlines, m.deadlines(from));
            let at = m.next_with(deadlines);
            exec.check_frontier(at);
            if at >= exec.target() {
                break;
            }
            exec.verify_cut(at);
            m.step_devices(exec, at, &mut deadlines, |_, _| {})
                .map_err(|fault| (Time::ngcd(at), RunFault::Media(fault)))?;
            if exec.device_stop().is_some() {
                break;
            }
            from = at + 1;
        }
        // A provisional debugger pass may have executed the stop tick;
        // its replay will integrate only to the retained exclusive cut.
        let cut = exec.stop_at().min(exec.target());
        if exec.device_stop().is_none() && m.audio.mixer.at() <= cut {
            let _scope = exec.policy().hooks().scope(Stage::NgcdMix);
            m.audio.advance_to(cut);
        }
        Ok(())
    }
}

impl NgcdMachine {
    fn next(&self, from: u64) -> u64 {
        self.next_with(self.deadlines(from))
    }

    fn next_with(&self, deadlines: Deadlines) -> u64 {
        self.next_main()
            .min(self.next_sound())
            .min(self.next_event(deadlines))
    }

    fn next_event(&self, deadlines: Deadlines) -> u64 {
        // Grants can change on either CPU entry. Always read them live.
        let [main, sound] = &self.controls.records;
        deadlines
            .next()
            .min(main.pending_effect().unwrap_or(u64::MAX))
            .min(sound.pending_effect().unwrap_or(u64::MAX))
    }

    fn deadlines(&self, from: u64) -> Deadlines {
        let c = &self.controls;
        let board = c
            .dma
            .release
            .unwrap_or(u64::MAX)
            .min(self.next_audio_pair(from))
            .min(c.next_comm)
            .min(c.next_data)
            .min(c.watchdog.unwrap_or(u64::MAX))
            .min(self.host[0].map_or(u64::MAX, |event| event.at));
        Deadlines {
            board,
            video: self.memory.video.next(from),
            audio: self.audio.next(),
        }
    }

    fn next_main(&self) -> u64 {
        let c = &self.controls;
        if c.records[0].phase() == RecordPhase::Posted {
            c.dma.release.expect("parked 68000 has a DMA hold")
        } else {
            next_cpu(self.main.now(), &c.records[0])
        }
    }

    fn next_sound(&self) -> u64 {
        if !self.controls.sound.released
            || self.controls.sound_requested() && self.sound.can_suspend_execution()
        {
            u64::MAX
        } else {
            next_cpu(self.sound.now(), &self.controls.records[1])
        }
    }

    #[cfg(test)]
    fn step_with<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        devices: impl FnOnce(&mut Controls, &Memory),
    ) {
        self.step_devices(exec, at, &mut self.deadlines(at), devices)
            .unwrap();
    }

    fn sound_inputs(&self, at: u64) -> Z80Inputs {
        Z80Inputs {
            busreq: Received {
                level: u8::from(self.controls.sound_requested()),
                ..Received::default()
            },
            nmi: self.controls.sound.nmi(at),
            int: Received {
                level: u8::from(self.audio.chip.irq()),
                ..Received::default()
            },
            ..Z80Inputs::default()
        }
    }

    fn audio_service<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64, hooks: impl Hooks) {
        let pcm = self.memory.ram[PCM].bytes();
        if exec.wants_neo_pcm() && at == self.audio.chip.next() {
            let mut tap = PcmTap::new(pcm);
            self.audio.service(at, &mut tap, hooks);
            tap.report(exec, at, |_, address| {
                ((address as usize) < pcm.len()).then_some(NgcdDebugMemory::Pcm.cycle_store())
            });
        } else {
            self.audio.service(at, pcm, hooks);
        }
    }

    fn step_devices<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        deadlines: &mut Deadlines,
        devices: impl FnOnce(&mut Controls, &Memory),
    ) -> Result<(), MediaFault> {
        let main_inputs = Inputs {
            ipl: self.controls.ipl.sample(&Grid, &IPL, at),
            ..Inputs::default()
        };
        let sound_inputs = self.sound_inputs(at);
        let was_held = sound_inputs.busreq.level != 0;

        let board_due = !batched::<X>() || at == deadlines.board;
        if board_due {
            self.apply_host(exec, at);
            if self.controls.watchdog == Some(at) {
                if self.hold_68000 {
                    self.controls.kick(at);
                } else {
                    Self::telemetry_reset(exec, top_bus::NeoResetCause::Watchdog, at);
                    self.reset(exec, at);
                }
            }
        }
        let c = &mut self.controls;
        let hooks = exec.policy().hooks();
        if !batched::<X>() || at == deadlines.video {
            self.memory.video_events(exec, at, &mut c.irq, hooks);
        }
        devices(c, &self.memory);
        if board_due {
            self.service_drive(exec, at)?;
            self.service_cdda(exec, at)?;
        }
        if board_due || at == deadlines.audio {
            self.audio_service(exec, at, hooks);
        }
        if board_due {
            let parked = self.telemetry_parked(exec, at);
            self.release_dma_bus(at);
            Self::telemetry_released(exec, parked, at);
        }
        let data_before_strobe = self.controls.next_data;
        let main = self.effect(exec, MAIN, at);
        if exec.device_stop().is_some() {
            return Ok(());
        }
        if let Some(req) = main
            && let Some(packet) = self.drive_strobe(exec, req, at)?
        {
            if X::OBSERVED {
                exec.event(MAIN, &Event::NgcdResponse { at, packet });
            }
            // A shorter period can already be due when the command commits.
            self.service_drive(exec, at)?;
        }
        let sound_reset = main.is_some_and(sound_reset_strobe);
        let mut sound_write = false;
        if sound_reset {
            self.reset_sound(exec, at);
            exec.sound_reset(at, self.controls.sound.nmi_enabled());
        } else {
            sound_write = self
                .effect(exec, SOUND, at)
                .is_some_and(|req| req.kind.is_write());
            if was_held && !self.controls.sound_requested() && self.sound.can_suspend_execution() {
                self.sound
                    .resume_suspended(Grid.align_up(&SOUND_CLOCK, Time::ngcd(at)));
            }
        }

        let c = &mut self.controls;
        let level = c.irq.level();
        if level != c.ipl.level {
            c.ipl.drive(&Grid, &IPL, level, Time::ngcd(at));
            Self::telemetry_ipl(exec, level, c.irq.pending(), at);
        }
        Self::telemetry_sound_bus(exec, was_held, c.sound_requested(), at);
        // Host/reset, drive and DMA events, board writes and a polling
        // STAT3 read can change deadlines. Otherwise only refresh the device that
        // ran. Z80 port writes can move the sound chip deadline. Writes
        // to the mailbox and NMI-enable latch leave all deadlines intact.
        if board_due
            || main.is_some_and(|req| req.kind.is_write() || c.next_data != data_before_strobe)
        {
            *deadlines = self.deadlines(at + 1);
        } else {
            if at == deadlines.video {
                deadlines.video = self.memory.video.next(at + 1);
            }
            if at == deadlines.audio || sound_write {
                deadlines.audio = self.audio.next();
            }
        }
        self.run_cpus(exec, at, *deadlines, main_inputs, sound_inputs, sound_reset);
        Ok(())
    }

    fn run_cpus<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        deadlines: Deadlines,
        main_inputs: Inputs,
        sound_inputs: Z80Inputs,
        sound_reset: bool,
    ) {
        // Preserve the single-edge schedule for observation and replay. In
        // Play the CPUs have independent buses. Neither can affect the other
        // until a strobe, and only the 68000 can reset or hold its peer.
        // On a line transition only this tick sees the old input image.
        let until = if batched::<X>() {
            // A Z80 strobe cannot change the 68000's pins or private RAM.
            // The main port yields before any shared access takes effect.
            // Thus its next phase then bounds all Z80 work, including
            // pending RAM cycles carried over from a previous interval.
            deadlines.next().min(exec.target())
        } else {
            at + 1
        };
        let main_until = if main_inputs.ipl.level == self.controls.ipl.level {
            until
        } else {
            at + 1
        };
        self.run_main(exec, at, main_inputs, main_until);
        if !sound_reset {
            let sound_until = if sound_inputs.busreq.level != 0
                || self.controls.sound_requested()
                || sound_inputs.nmi != self.controls.sound.nmi(at + 1)
                || sound_inputs.int.level != u8::from(self.audio.chip.irq())
            {
                at + 1
            } else {
                // A fresh grant, or an earlier return by the main CPU,
                // may have shortened the interval.
                until.min(self.next_main())
            };
            self.run_sound(exec, at, sound_inputs, sound_until);
        }
    }

    fn release_dma_bus(&mut self, at: u64) {
        let dma = &mut self.controls.dma;
        if dma.release == Some(at) {
            dma.release = None;
            let record = &mut self.controls.records[0];
            if record.phase() == RecordPhase::Posted {
                // The blocked request has spent no bus time. Reissue it
                // at the release edge, without replaying the CPU's setup.
                *record = Transaction::default();
                let mut clocks = (at - self.main.now()) / u64::from(Grid::M68000.get());
                while clocks != 0 {
                    let chunk = u32::try_from(clocks).unwrap_or(u32::MAX);
                    self.main.delay_execution(chunk);
                    clocks -= u64::from(chunk);
                }
            }
        }
    }

    fn apply_host<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64) {
        let count = self
            .host
            .iter()
            .take_while(|entry| entry.is_some_and(|event| event.at == at))
            .count();
        for index in 0..count {
            let event = self.host[index].take().expect("due host event");
            match event.source {
                InputSource::Reset => {
                    Self::telemetry_reset(exec, top_bus::NeoResetCause::Host, at);
                    self.reset(exec, at);
                }
                InputSource::Tray => {
                    let open = event.data != 0;
                    if self.controls.open != open {
                        self.change_lid(open, at);
                    }
                }
                InputSource::Eject => {
                    self.controls.drive.inserted = None;
                    self.controls.drive.recognition_probed = false;
                }
                InputSource::Insert => {
                    self.controls.drive.inserted = Some(event.data);
                    self.controls.drive.recognition_probed = false;
                }
                InputSource::Pad1 => self.controls.pads[0] = event.data,
                InputSource::Pad2 => self.controls.pads[1] = event.data,
                InputSource::StartSelect => {
                    let (mask, bits) = match event.data {
                        16..=19 => (3, event.data & 3),
                        32..=35 => (12, (event.data & 3) << 2),
                        bits => (15, bits),
                    };
                    self.controls.start_select = (self.controls.start_select & !mask) | bits;
                }
            }
            let mut payload = [0; 16];
            payload[0] = event.data;
            exec.event(
                MAIN,
                &Event::HostInput {
                    at,
                    port: event.source as u8,
                    payload,
                    order: u8::try_from(index).unwrap(),
                },
            );
        }
        self.host.rotate_left(count);
    }

    fn reset<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64) {
        self.hold_68000 = false;
        self.audio.silence_chip(at);
        self.audio.set_cdda(at, [0; 2]);
        self.audio.muted_read = false;
        let ym_origin = at.div_ceil(Grid::YM).saturating_mul(Grid::YM);
        self.audio.chip = top_opnb::Opnb::power_on(ym_origin);
        self.controls.reset(at, self.config.profile.board);
        self.controls
            .decoder
            .reset(&mut self.memory.ram[board::DECODER_RAM]);
        if bus::capturing(exec) {
            let time = exec.time(at);
            exec.observe(|obs| top_bus::Observer::ngcd_buffer(obs, time, None));
        }
        self.audio_sector = None;
        self.memory.video.reset(at);
        self.main = M68000::power_on(
            MAIN_CPU,
            crate::cpu_identity::initial_main(),
            Grid.align_up(&MAIN_CLOCK, Time::ngcd(at)),
        );
        self.sound = Z80::new(
            SOUND_CPU,
            top_z80::Registers::power_on(),
            Grid.align_up(&SOUND_CLOCK, Time::ngcd(at)),
        );
        exec.forget_announcements(MAIN);
        exec.forget_announcements(SOUND);
        if X::OBSERVED {
            exec.probe(&ProbeEvent::Accept {
                master: MAIN,
                kind: InputKind::Reset,
                at,
            });
        }
    }

    fn reset_sound<X: Exec>(&mut self, exec: &mut Execution<'_, X>, at: u64) {
        self.audio.silence_chip(at);
        self.audio.chip.reset_sound();
        self.controls.records[1] = top_bus::Transaction::default();
        self.sound = Z80::new(
            SOUND_CPU,
            top_z80::Registers::power_on(),
            Grid.align_after(&SOUND_CLOCK, Time::ngcd(at)),
        );
        exec.forget_announcements(SOUND);
        if X::OBSERVED {
            exec.probe(&ProbeEvent::Accept {
                master: SOUND,
                kind: InputKind::Reset,
                at,
            });
        }
    }

    fn run_main<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        inputs: Inputs,
        until: u64,
    ) {
        if self.hold_68000 {
            if self.controls.records[0].phase() == RecordPhase::Posted {
                return;
            }
            if self.controls.records[0].phase() == RecordPhase::Idle
                && self.main.now() == self.main.skipped_now(self.main.now())
            {
                let target = until.min(exec.target());
                let period = u64::from(Grid::M68000.get());
                if self.main.now() < target {
                    let mut clocks = (target - self.main.now()).div_ceil(period);
                    while clocks != 0 {
                        let chunk = u32::try_from(clocks).unwrap_or(u32::MAX);
                        self.main.delay_execution(chunk);
                        clocks -= u64::from(chunk);
                    }
                }
                return;
            }
        }
        let steps = if until == at + 1 || self.hold_68000 {
            1
        } else {
            exec.steps()
        };
        while at < exec.target() && (at..until).contains(&self.next_main()) {
            // A later first phase may reuse the input image only while it is stable.
            debug_assert!(
                self.main.now() == at
                    || inputs.ipl == self.controls.ipl.sample(&Grid, &IPL, self.main.now())
            );
            let _scope = exec.policy().hooks().scope(Stage::M68000);
            let mut bus = bus::Port::new(
                exec,
                until,
                crate::neogeo::condition::Peer::Sound(&self.sound, &self.audio.chip),
                &mut self.controls,
                &mut self.memory,
            );
            let stop = self.main.run(&mut bus, &inputs, Limit { until, steps });
            if stop == Stop::Dormant {
                self.main
                    .skip_to(later(self.main.now(), u64::from(Grid::M68000.get())));
            }
            if stop != Stop::Bound || steps != 1 {
                break;
            }
        }
    }

    fn run_sound<X: Exec>(
        &mut self,
        exec: &mut Execution<'_, X>,
        at: u64,
        inputs: Z80Inputs,
        until: u64,
    ) {
        let steps = if until == at + 1 { 1 } else { exec.steps() };
        while at < exec.target() && (at..until).contains(&self.next_sound()) {
            debug_assert!(self.sound.now() == at || inputs == self.sound_inputs(self.sound.now()));
            let _scope = exec.policy().hooks().scope(Stage::Z80);
            let mut bus = bus::Port::new(
                exec,
                until,
                crate::neogeo::condition::Peer::Main(&self.main, &self.audio.chip),
                &mut self.controls,
                &mut self.memory,
            );
            let stop = self.sound.run(&mut bus, &inputs, Limit { until, steps });
            if stop == Stop::Dormant && self.sound.now() == at {
                let t_states = if self.sound.busack() { 1 } else { 4 };
                self.sound
                    .skip_to(later(at, t_states * u64::from(Grid::Z80.get())));
            }
            if stop != Stop::Bound || steps != 1 {
                break;
            }
        }
    }
}

fn next_cpu(now: u64, record: &top_bus::Transaction) -> u64 {
    if record.phase() == top_bus::RecordPhase::Granted && record.timing().end.is_none() {
        u64::MAX
    } else {
        now
    }
}

fn sound_reset_strobe(req: CycleReq) -> bool {
    req.kind.is_write()
        && req.addr & 0xf0_0000 == 0xf0_0000
        && (req.size == Size::Byte && req.addr & 0x1ff == 0x183
            || req.size == Size::Word && req.addr & 0x1ff == 0x182)
}

fn later(at: u64, ticks: u64) -> u64 {
    // MAX is an exclusive terminal bound. An unrepresentable event is never due.
    at.saturating_add(ticks)
}

impl Ngcd {
    /// Construct a board with a closed, empty drive and CPU reset vectors pending.
    ///
    /// # Errors
    /// Reports an invalid internal memory layout.
    pub fn boot(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        Self::boot_with_hypotheses(profile, firmware, card, instance, DEFAULT_HYPOTHESES)
    }

    /// Boot with both provisional NGCD hypotheses (atomic DMA and immediate VRAM
    /// access) disabled.
    ///
    /// # Errors
    /// Reports an invalid internal memory layout.
    pub fn boot_strict(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
    ) -> Result<System<Self>, StateError> {
        Self::boot_with_hypotheses(profile, firmware, card, instance, crate::VideoHacks::STRICT)
    }

    /// Boot with independently selected NGCD hypotheses. Other families' flags
    /// are ignored.
    ///
    /// # Errors
    /// Reports an invalid internal memory layout.
    pub fn boot_with_hypotheses(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
        hypotheses: crate::VideoHacks,
    ) -> Result<System<Self>, StateError> {
        Self::assemble(
            profile,
            firmware,
            card,
            instance,
            hypotheses,
            Box::default(),
            None,
            NgcdOptions {
                protection: if hypotheses.used(PROTECTION_HACK) {
                    ProtectionMode::Off
                } else {
                    ProtectionMode::On
                },
                ..NgcdOptions::integrity_default()
            },
        )
    }

    /// Boot with an ordered immutable disc manifest and an optional inserted disc
    /// using registry-default hypotheses (Native speed, Protection On).
    ///
    /// # Errors
    /// Rejects a manifest of more than 256 discs or an invalid starting index.
    pub fn boot_with_media(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
        discs: Box<[Disc]>,
        inserted: Option<u8>,
    ) -> Result<System<Self>, StateError> {
        Self::assemble(
            profile,
            firmware,
            card,
            instance,
            DEFAULT_HYPOTHESES,
            discs,
            inserted,
            NgcdOptions::integrity_default(),
        )
    }

    /// Boot with resolved CD speed and copy-protection options (ADR-0016).
    /// Rejects any unpaced above-native CD speed not qualified in `SPEED_ALLOWLIST` for
    /// `(profile.board, firmware.identity().system_sha256)`.
    ///
    /// # Errors
    /// Reports an unqualified speed or an invalid media manifest/layout.
    pub fn boot_with_options(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
        discs: Box<[Disc]>,
        inserted: Option<u8>,
        options: NgcdOptions,
    ) -> Result<System<Self>, NgcdBootError> {
        if !is_speed_available(
            profile.board,
            firmware.identity().system_sha256,
            options.speed,
        ) {
            return Err(NgcdBootError::UnqualifiedSpeed {
                board: profile.board,
                speed: options.speed,
                reason: native_only_reason(profile.board, firmware.identity().system_sha256)
                    .unwrap_or("requested multiplier is not in the board/BIOS allowlist"),
            });
        }
        let hypotheses =
            DEFAULT_HYPOTHESES.with(PROTECTION_HACK, options.protection.bypass_enabled());
        Self::assemble(
            profile, firmware, card, instance, hypotheses, discs, inserted, options,
        )
        .map_err(NgcdBootError::State)
    }

    /// Boot an unqualified candidate speed strictly for U-0725 qualification harnesses.
    ///
    /// # Errors
    /// Rejects an invalid media manifest or layout.
    pub fn boot_unqualified_speed_probe(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
        discs: Box<[Disc]>,
        inserted: Option<u8>,
        options: NgcdOptions,
    ) -> Result<System<Self>, StateError> {
        let hypotheses =
            DEFAULT_HYPOTHESES.with(PROTECTION_HACK, options.protection.bypass_enabled());
        Self::assemble(
            profile, firmware, card, instance, hypotheses, discs, inserted, options,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
        hypotheses: crate::VideoHacks,
        discs: Box<[Disc]>,
        inserted: Option<u8>,
        options: NgcdOptions,
    ) -> Result<System<Self>, StateError> {
        if discs.len() > 256 || inserted.is_some_and(|id| usize::from(id) >= discs.len()) {
            return Err(StateError::Layout);
        }
        let mut controls = Controls::new(0, profile.board);
        controls.drive.inserted = inserted;
        let rules_digest = options.rules.digest();
        let mut digest = Sha256::new();
        let enabled = [
            hypotheses.used(dma::HYPOTHESIS),
            hypotheses.used(VRAM_HYPOTHESIS),
            // The retired HACK-0025 slot, at its former default so that the
            // fingerprint of a default boot does not move.
            true,
            options.protection.bypass_enabled(),
        ];
        let hypotheses = crate::VideoHacks::STRICT
            .with(dma::HYPOTHESIS, enabled[0])
            .with(VRAM_HYPOTHESIS, enabled[1])
            .with(PROTECTION_HACK, enabled[3]);
        digest.update(b"NGCD LSPC1 board, raster and tie policy v2");
        digest.update([dma::COST_REVISION, DECODER_TIMING_REVISION]);
        digest.update([options.speed as u8, options.protection as u8]);
        digest.update(rules_digest);
        digest.update(top_opnb::Opnb::VERSION.to_le_bytes());
        digest.update(top_audio::NgcdMixer::VERSION.to_le_bytes());
        digest.update(enabled.map(u8::from));
        digest.update([profile.board as u8, profile.region as u8]);
        digest.update(firmware.identity.system_sha256);
        digest.update(firmware.identity.zoom_sha256);
        let cdz_boot_records = discs
            .iter()
            .map(|disc| {
                digest.update(disc.identity());
                let record = if options.protection.bypass_enabled() {
                    options.rules.derive_cdz_boot_record(
                        disc,
                        profile.board,
                        firmware.identity.system_sha256,
                    )
                } else {
                    None
                };
                digest.update([u8::from(record.is_some())]);
                if let Some(record) = record {
                    digest.update(record.lba.to_le_bytes());
                    digest.update(record.sha256);
                }
                record
            })
            .collect();
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);
        let mut machine = Synced::new(
            NgcdMachine {
                diagnostics: top_bus::telemetry::Ring::default(),
                config: NgcdConfig {
                    profile,
                    discs,
                    cdz_boot_records,
                    options,
                    rules_digest,
                },
                main: M68000::power_on(MAIN_CPU, crate::cpu_identity::initial_main(), 0),
                sound: Z80::new(SOUND_CPU, top_z80::Registers::power_on(), 0),
                memory: Memory::new(firmware, card),
                controls,
                audio: Audio::new(),
                audio_sector: None,
                hypotheses,
                host: [None; HOST_CAPACITY],
                hold_68000: false,
            },
            instance,
            &MachineIdentity {
                fingerprint,
                behaviour_epoch: behaviour_epoch(profile.board),
                tables: TABLE.fingerprint(),
                continuations: &crate::cpu_identity::continuation_identity(),
                host_event_capacity: u16::try_from(HOST_CAPACITY)
                    .map_err(|_| StateError::Layout)?,
            },
        )?;
        machine.set_cut(Time::ngcd(0));
        Ok(System::from_synced(machine))
    }
}

impl NgcdExt for System<Ngcd> {
    fn ngcd_boot(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Ngcd::boot(profile, firmware, card, instance)
    }

    fn ngcd_boot_strict(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
    ) -> Result<Self, StateError> {
        Ngcd::boot_strict(profile, firmware, card, instance)
    }

    fn ngcd_boot_with_hypotheses(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
        hypotheses: crate::VideoHacks,
    ) -> Result<Self, StateError> {
        Ngcd::boot_with_hypotheses(profile, firmware, card, instance, hypotheses)
    }

    fn ngcd_boot_with_media(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
        discs: Box<[Disc]>,
        inserted: Option<u8>,
    ) -> Result<Self, StateError> {
        Ngcd::boot_with_media(profile, firmware, card, instance, discs, inserted)
    }

    fn ngcd_boot_with_options(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
        discs: Box<[Disc]>,
        inserted: Option<u8>,
        options: NgcdOptions,
    ) -> Result<Self, NgcdBootError> {
        Ngcd::boot_with_options(profile, firmware, card, instance, discs, inserted, options)
    }

    fn ngcd_boot_unqualified_speed_probe(
        profile: Profile,
        firmware: Firmware,
        card: Option<&[u8; CARD_LEN]>,
        instance: NonZeroU64,
        discs: Box<[Disc]>,
        inserted: Option<u8>,
        options: NgcdOptions,
    ) -> Result<Self, StateError> {
        Ngcd::boot_unqualified_speed_probe(
            profile, firmware, card, instance, discs, inserted, options,
        )
    }

    fn ngcd_configured_hacks(&self) -> crate::VideoHacks {
        self.machine().hypotheses
    }

    fn ngcd_fired_hacks(&self) -> crate::VideoHacks {
        crate::VideoHacks::STRICT
            .with(
                VRAM_HYPOTHESIS,
                self.machine().controls.video_hacks_fired & 1 != 0,
            )
            .with(dma::HYPOTHESIS, self.machine().controls.dma.fired)
            .with(
                PROTECTION_HACK,
                self.machine().controls.protection.any_substitution_fired(),
            )
    }

    fn ngcd_speed(&self) -> CdSpeed {
        self.machine().config.options.speed
    }

    fn ngcd_protection_mode(&self) -> ProtectionMode {
        self.machine().config.options.protection
    }

    fn ngcd_protection_rules_digest(&self) -> [u8; 32] {
        self.machine().config.rules_digest
    }

    fn ngcd_protection_status(&self) -> ProtectionStatus {
        self.machine().controls.protection
    }

    fn ngcd_firmware_identity(&self) -> FirmwareIdentity {
        self.machine().memory.firmware.identity
    }

    fn ngcd_dma_cost_revision(&self) -> u8 {
        dma::COST_REVISION
    }

    fn ngcd_ram_digests(&self) -> [[u8; 32]; 5] {
        [
            board::PROGRAM,
            board::SPRITE,
            board::PCM,
            board::FIX,
            board::SOUND_RAM,
        ]
        .map(|idx| Sha256::digest(self.machine().memory.ram[idx].bytes()).into())
    }

    fn ngcd_ram_slice(&self, bank: usize) -> Option<&[u8]> {
        let idx = match bank {
            0 => board::PROGRAM,
            1 => board::SPRITE,
            2 => board::PCM,
            3 => board::FIX,
            4 => board::SOUND_RAM,
            _ => return None,
        };
        Some(self.machine().memory.ram[idx].bytes())
    }

    fn ngcd_profile(&self) -> Profile {
        self.machine().config.profile
    }

    fn ngcd_card(&self) -> &[u8] {
        self.machine().memory.ram[CARD].bytes()
    }

    fn import_ngcd_card(&mut self, bytes: &[u8; CARD_LEN]) {
        // The host may swap the card in any state, so debugger history is kept.
        let written = self
            .access(&owner::KEY)
            .drive(|machine| machine.memory.ram[CARD].write(0, bytes));
        assert!(written);
    }

    fn ngcd_media_manifest(&self) -> impl ExactSizeIterator<Item = [u8; 32]> + '_ {
        self.machine().config.discs.iter().map(Disc::identity)
    }

    fn ngcd_tray(&self) -> (bool, Option<u8>) {
        let controls = &self.machine().controls;
        (controls.open, controls.drive.inserted)
    }

    fn ngcd_requested_tray(&self) -> (bool, Option<u8>) {
        let (mut open, mut inserted) = self.ngcd_tray();
        for event in self
            .machine()
            .host
            .iter()
            .flatten()
            .take_while(|event| event.at == self.cut().edge)
        {
            match event.source {
                InputSource::Tray => open = event.data != 0,
                InputSource::Eject => inserted = None,
                InputSource::Insert => inserted = Some(event.data),
                _ => {}
            }
        }
        (open, inserted)
    }

    fn submit_ngcd_pad(
        &mut self,
        at: Time,
        port: u8,
        pressed: u8,
        start_select: u8,
    ) -> Result<(), SubmitError> {
        if port > 1 || start_select > 3 || !Grid.is_live(at) || at.edge == u64::MAX {
            return Err(SubmitError::Invalid);
        }
        if at.edge < self.cut().edge {
            return Err(SubmitError::Past);
        }
        if self.machine().host[HOST_CAPACITY - 2].is_some() {
            return Err(SubmitError::Full);
        }
        self.submit_ngcd(at, Input::Pad { port, pressed })?;
        // A per-port Start/Select update cannot change media-queue validity.
        queue_ngcd(
            self,
            at,
            InputSource::StartSelect,
            (16 << port) | start_select,
        )
    }

    fn ngcd_video(&self) -> Surface<'_> {
        self.machine().memory.video.surface()
    }

    fn ngcd_video_signal(&self) -> (Beam, Signal) {
        self.machine().memory.video.signal(self.cut().edge)
    }

    fn submit_ngcd(&mut self, at: Time, input: Input) -> Result<(), SubmitError> {
        let (source, data) = match input {
            Input::Reset => (InputSource::Reset, 0),
            Input::TrayOpen(open) => (InputSource::Tray, u8::from(open)),
            Input::Eject => (InputSource::Eject, 0),
            Input::Insert(index) => (InputSource::Insert, index),
            Input::Pad { port: 0, pressed } => (InputSource::Pad1, pressed),
            Input::Pad { port: 1, pressed } => (InputSource::Pad2, pressed),
            Input::StartSelect(pressed) if pressed < 16 => (InputSource::StartSelect, pressed),
            Input::Pad { .. } | Input::StartSelect(_) => return Err(SubmitError::Invalid),
        };
        queue_ngcd(self, at, source, data)
    }

    fn run_ngcd_with_audio<X: Exec>(
        &mut self,
        exec: &mut X,
        target: Time,
        recovery: &mut Slot<NgcdMachine>,
        audio: &mut impl top_bus::av::AudioSink,
    ) -> RunOutcome<<X::Obs as top_bus::Observer>::Reason>
    where
        X::Obs: Rewind,
    {
        let first = self.machine().audio.mixer.index();
        self.access(&owner::KEY)
            .with_auxiliary(|machine| machine.audio.begin_capture(first));
        let outcome = self.run_until(exec, target, recovery);
        let retained = self.machine().audio.mixer.index().saturating_sub(first);
        if let Some(capture) = self
            .access(&owner::KEY)
            .with_auxiliary(|machine| machine.audio.finish_capture(retained))
            && matches!(
                outcome,
                RunOutcome::Reached(_)
                    | RunOutcome::DeviceStopped { .. }
                    | RunOutcome::MediaFault { .. }
            )
            && !capture.frames.is_empty()
        {
            audio.push(top_bus::av::PcmBatch {
                first,
                rate: top_audio::RATE,
                frames: &capture.frames,
            });
        }
        outcome
    }
}

fn queue_ngcd(
    system: &mut System<Ngcd>,
    at: Time,
    source: InputSource,
    data: u8,
) -> Result<(), SubmitError> {
    let event = HostChange {
        at: at.edge,
        source,
        data,
    };
    if !Grid.is_live(at) || !event.valid() {
        return Err(SubmitError::Invalid);
    }
    if at.edge < system.cut().edge {
        return Err(SubmitError::Past);
    }
    system.access(&owner::KEY).admit_with(
        |_| SubmitError::Invalid,
        |m| {
            let host = &mut m.host;
            if host[HOST_CAPACITY - 1].is_some() {
                return Err(SubmitError::Full);
            }
            let index =
                host.partition_point(|entry| entry.is_some_and(|prior| prior.at <= at.edge));
            let proposed = host[..index]
                .iter()
                .flatten()
                .copied()
                .chain(core::iter::once(event))
                .chain(host[index..].iter().flatten().copied());
            if !valid_media_queue(m.controls.open, m.config.discs.len(), proposed) {
                return Err(SubmitError::Invalid);
            }
            host[index..].rotate_right(1);
            host[index] = Some(event);
            Ok(())
        },
    )
}

impl NgcdStateExt for System<Ngcd> {
    fn ngcd_state_identity(&self) -> ([u8; 16], u32, u64) {
        (
            self.state().configuration_fingerprint(),
            self.state().behaviour_epoch(),
            self.state().schema_digest(),
        )
    }

    fn ngcd_file_requirements(
        &self,
        scratch: &mut Scratch<NgcdMachine>,
    ) -> Result<(usize, usize), Error> {
        let config = FileConfig::new(self.machine());
        config.with_identity(|identity| file::buffer_requirements(self.state(), identity, scratch))
    }

    fn ngcd_positional_size(&self) -> usize {
        top_state::size_bound(self.state())
    }

    fn save_ngcd_positional(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NgcdMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(self.state(), Form::Positional, out, scratch)
    }

    fn load_ngcd_positional(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<NgcdMachine>,
    ) -> Result<(), StateError> {
        self.access(&owner::KEY).replace_state(|machine| {
            top_state::decode_checked(
                machine,
                Form::Positional,
                bytes,
                scratch,
                |scalars, config, cut| {
                    NgcdMachine::validate(scalars, config)?;
                    validate_cut(scalars, cut)
                },
            )
        })
    }

    fn save_ngcd_file(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NgcdMachine>,
    ) -> Result<usize, Error> {
        let config = FileConfig::new(self.machine());
        config.with_identity(|identity| file::encode(self.state(), identity, out, scratch))
    }

    fn save_ngcd_file_with_session(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<NgcdMachine>,
        chunks: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error> {
        let config = FileConfig::new(self.machine());
        config.with_identity(|identity| {
            file::encode_with_session(self.state(), identity, out, scratch, chunks)
        })
    }

    fn load_ngcd_file(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<NgcdMachine>,
        directory: &mut Directory,
    ) -> Result<LoadReport, Error> {
        let config = FileConfig::new(self.machine());
        self.access(&owner::KEY).replace_state(|machine| {
            config.with_identity(|identity| {
                file::decode(
                    machine,
                    identity,
                    input,
                    scratch,
                    directory,
                    MediaPolicy::Require,
                )
            })
        })
    }
}
