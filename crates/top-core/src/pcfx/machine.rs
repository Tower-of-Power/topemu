// SPDX-License-Identifier: MPL-2.0
//! PC-FX board composition and exclusive-edge scheduler (ADR-0037 §§3–5).

use alloc::boxed::Box;
use core::num::NonZeroU64;

use sha1::{Digest, Sha1};
use sha2::Sha256;
use top_bus::{
    Observer,
    av::{FrameSink, PcmBatch},
    pcfx_events::{PcfxBeam, PcfxEventKind, PcfxSector},
};
use top_huc6272::{SCSI_PUMP_CLOCKS, SoundChannel};
use top_scsi_cdrom::SectorRead;
use top_state::{MemBlock, MemClass, MemId, Pod, StateError, Synced};
use top_time::{DomainId, PcfxTimebase, Time};
use top_v810::{Beat, Bus, BusResult, Cpu, Event, ExceptionKind, Lock, Width, WordBus};

use super::{
    Q, RUN_HORIZON,
    backup::{Backup, PcfxSaveStore},
    board::{PCFX_BIOS_SHA1, PCFX_BIOS_SIZE, PCFX_FXGA_BIOS_SHA1, PCFX_RAM_SIZE},
    bus::{BoardBus, Gates, Private, Receipt},
    cd::{Drive, DriveOutput},
    debug, events,
    fxga::Fxga,
    host::{self, HOST_SLOTS},
    huc6261::{Huc6261, LineEvent},
    huexe::HuExeProgram,
    input::KPort,
    interrupt::Interrupt,
    king::King,
    rainbow::Rainbow,
    soundbox::{self, AdpcmGrant, AudioMix, SoundBox, mixer::Mixer},
    state::{Parameters, PcfxScalars, RAM_PATH},
    vdc,
    video::VideoClock,
};
use crate::{
    CdMedia, Composition, Exec, Execution, Resource, ResourceTable, RunFault, System, TableKind,
    exec::register_masters,
    profile::{Hooks, Stage},
};

/// Grid ticks per PSG tick (master/3).
const PSG_TICK: u64 = soundbox::PSG_CLOCK_DIVIDER * Q;

register_masters!(PcfxMaster { Cpu, Video, King });
pub(super) const CPU: u8 = PcfxMaster::Cpu as u8;
pub(super) const KING: u8 = PcfxMaster::King as u8;
const VIDEO: u8 = PcfxMaster::Video as u8;

pub(super) const POLICY: &[u8] = b"pcfx/king-cd-video-psg/epoch-6/tie-3/video-3/mixer-1";
pub(super) static TABLE: ResourceTable = ResourceTable::exact::<
    { PcfxMaster::COUNT },
    { Resource::Global as usize + 1 },
>(|seed| top_state::xxh64(seed, POLICY));

static AUDIT: ResourceTable = ResourceTable {
    audit: true,
    ..TABLE
};

pub enum Pcfx {}

/// Board selected for a PC-FX launch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum PcfxBoard {
    Console,
    Fxga,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum PcfxBiosRevision {
    Synthetic,
    V100,
    V101,
    Fxga,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxBiosError {
    Missing,
    Size(usize),
    Unknown,
    FxgaBoard,
    Unqualified(PcfxBiosRevision),
    ProfileMismatch,
    DiscSet,
    ProgramRequiresFxga,
    State(StateError),
}

impl core::fmt::Display for PcfxBiosError {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Missing => out.write_str("PC-FX BIOS is required"),
            Self::Size(size) => write!(out, "expected a 1 MiB PC-FX BIOS, received {size} bytes"),
            Self::Unknown => out.write_str("unrecognized PC-FX BIOS SHA-1"),
            Self::FxgaBoard => out.write_str("the PC-FXGA BIOS requires the card profile"),
            Self::Unqualified(revision) => {
                write!(out, "PC-FX BIOS {revision:?} is pending boot qualification")
            }
            Self::ProfileMismatch => {
                out.write_str("PC-FX BIOS does not match the selected board profile")
            }
            Self::ProgramRequiresFxga => out.write_str("HuEXE programs require PC-FXGA"),
            Self::DiscSet => out.write_str("invalid PC-FX disc set"),
            Self::State(error) => write!(out, "PC-FX state initialization failed ({error:?})"),
        }
    }
}

/// Retail firmware admission status, independent of integrity claim eligibility.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PcfxBiosQualification {
    Admitted,
    Pending,
}

impl PcfxBiosRevision {
    /// Synthetic firmware has no retail qualification row.
    #[must_use]
    pub const fn qualification(self) -> Option<PcfxBiosQualification> {
        match self {
            Self::Synthetic => None,
            Self::V100 | Self::Fxga => Some(PcfxBiosQualification::Admitted),
            Self::V101 => Some(PcfxBiosQualification::Pending),
        }
    }
}

pub struct PcfxBios {
    bytes: Box<[u8]>,
    digest: [u8; 20],
    revision: PcfxBiosRevision,
}

impl PcfxBios {
    /// Resolve a retail console BIOS from the pinned SHA-1 table.
    ///
    /// # Errors
    /// Refuses absent, wrong-sized, unrecognized, unqualified or PC-FXGA firmware.
    pub fn resolve(bytes: Option<Box<[u8]>>) -> Result<Self, PcfxBiosError> {
        let bytes = bytes.ok_or(PcfxBiosError::Missing)?;
        let hash = Self::digest(&bytes)?;
        let revision = Self::resolve_digest(&alloc::format!("{hash:x}"))?;
        Ok(Self {
            bytes,
            digest: hash.into(),
            revision,
        })
    }

    fn resolve_digest(hex: &str) -> Result<PcfxBiosRevision, PcfxBiosError> {
        let revision = match hex {
            hash if hash == PCFX_BIOS_SHA1[0] => PcfxBiosRevision::V100,
            hash if hash == PCFX_BIOS_SHA1[1] => PcfxBiosRevision::V101,
            PCFX_FXGA_BIOS_SHA1 => return Err(PcfxBiosError::FxgaBoard),
            _ => return Err(PcfxBiosError::Unknown),
        };
        if revision.qualification() == Some(PcfxBiosQualification::Pending) {
            return Err(PcfxBiosError::Unqualified(revision));
        }
        Ok(revision)
    }

    /// Resolve the retail PC-FXGA BIOS by exact size and SHA-1.
    ///
    /// # Errors
    /// Refuses a missing or wrong-sized image, or a digest other than the card ROM.
    pub fn resolve_fxga(bytes: Option<Box<[u8]>>) -> Result<Self, PcfxBiosError> {
        let bytes = bytes.ok_or(PcfxBiosError::Missing)?;
        let hash = Self::digest(&bytes)?;
        let text = alloc::format!("{hash:x}");
        if PCFX_BIOS_SHA1.contains(&text.as_str()) {
            return Err(PcfxBiosError::ProfileMismatch);
        }
        if text != PCFX_FXGA_BIOS_SHA1 {
            return Err(PcfxBiosError::Unknown);
        }
        Ok(Self {
            bytes,
            digest: hash.into(),
            revision: PcfxBiosRevision::Fxga,
        })
    }

    /// Board for which this boot firmware was resolved.
    #[must_use]
    pub const fn board(&self) -> PcfxBoard {
        match self.revision {
            PcfxBiosRevision::Fxga => PcfxBoard::Fxga,
            _ => PcfxBoard::Console,
        }
    }

    #[must_use]
    pub const fn revision(&self) -> PcfxBiosRevision {
        self.revision
    }

    /// SHA-256 and length of the image.
    #[must_use]
    pub fn identity(&self) -> ([u8; 32], u64) {
        (Sha256::digest(&self.bytes).into(), self.bytes.len() as u64)
    }

    /// Use a project-authored fixture as boot firmware.
    ///
    /// # Errors
    /// Requires exactly 1 MiB.
    pub fn synthetic(bytes: Box<[u8]>) -> Result<Self, PcfxBiosError> {
        let digest = Self::digest(&bytes)?.into();
        Ok(Self {
            bytes,
            digest,
            revision: PcfxBiosRevision::Synthetic,
        })
    }

    fn digest(bytes: &[u8]) -> Result<sha1::digest::Output<Sha1>, PcfxBiosError> {
        if bytes.len() == PCFX_BIOS_SIZE {
            Ok(Sha1::digest(bytes))
        } else {
            Err(PcfxBiosError::Size(bytes.len()))
        }
    }
}

/// Resolved board geometry. A fitted card always has the stock capacity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PcfxProfile {
    board: PcfxBoard,
    bios: PcfxBiosRevision,
    fxbmp: bool,
}

impl PcfxProfile {
    #[must_use]
    pub const fn console(bios: &PcfxBios, fxbmp: bool) -> Self {
        Self {
            board: PcfxBoard::Console,
            bios: bios.revision,
            fxbmp,
        }
    }

    #[must_use]
    pub const fn fxga(bios: &PcfxBios, fxbmp: bool) -> Self {
        Self {
            board: PcfxBoard::Fxga,
            bios: bios.revision,
            fxbmp,
        }
    }

    #[must_use]
    pub const fn board(self) -> PcfxBoard {
        self.board
    }

    #[must_use]
    pub const fn bios(self) -> PcfxBiosRevision {
        self.bios
    }

    #[must_use]
    pub const fn fxbmp(self) -> bool {
        self.fxbmp
    }
}

#[derive(Clone, Copy, Pod)]
pub(super) struct ClockState {
    #[id(1)]
    pub cpu_at: u64,
    #[id(2)]
    pub receipt: Option<Receipt>,
    #[id(3)]
    pub ordinal: u64,
    #[id(4)]
    pub locked: bool,
    #[id(5)]
    pub reset: bool,
    #[id(6)]
    pub handler: Option<u32>,
    #[id(7)]
    pub host_ordinal: u64,
    #[id(8)]
    pub host: [Option<host::Event>; HOST_SLOTS],
    #[id(9)]
    pub king_at: u64,
}

impl ClockState {
    const POWER_ON: Self = Self {
        // Emulated time starts at tick 0, where the CPU and KING both have
        // their first clock due.
        cpu_at: 0,
        king_at: 0,
        // The CPU has issued no beat: nothing is granted, numbered or locked.
        receipt: None,
        ordinal: 0,
        locked: false,
        // The CPU is built in its reset state, so no reset is pending and no
        // exception handler has been entered.
        reset: false,
        handler: None,
        // The host has queued nothing.
        host_ordinal: 0,
        host: [None; HOST_SLOTS],
    };
}

pub struct PcfxMachine {
    pub(super) params: Parameters,
    pub(super) clock: ClockState,
    pub(super) cpu: Cpu,
    pub(super) bus: BoardBus,
    pub(super) mixer: Mixer,
    /// Mute or solo presentation: the mix and its own integrator, which feeds
    /// the sink instead of `mixer`. Never saved.
    pub(super) monitor: Option<(AudioMix, Mixer)>,
    /// No coasting before this edge: an access may still be settling on the
    /// SCSI bus. Never saved, so a restored machine starts on the exact path.
    pub(super) settle_until: u64,
}

impl System<Pcfx> {
    /// Boot the resolved board with firmware and an empty tray.
    ///
    /// # Errors
    /// Refuses a profile mismatch or a state initialization failure.
    pub fn pcfx_power_on(
        profile: PcfxProfile,
        bios: PcfxBios,
        instance: NonZeroU64,
    ) -> Result<Self, PcfxBiosError> {
        Self::pcfx_power_on_with_discs(profile, bios, instance, Box::default())
    }

    /// Boot the resolved board with an ordered set of normalized discs.
    /// The first disc starts mounted. Later swaps use a timed host event.
    ///
    /// # Errors
    /// Refuses a profile mismatch, malformed disc geometry or state initialization failure.
    pub fn pcfx_power_on_with_discs(
        profile: PcfxProfile,
        bios: PcfxBios,
        instance: NonZeroU64,
        discs: Box<[CdMedia]>,
    ) -> Result<Self, PcfxBiosError> {
        Self::pcfx_boot(profile, bios, instance, discs, None)
    }

    /// Cold start an ordered `HuEXE` program on the card, with an empty tray.
    ///
    /// # Errors
    /// Refuses a non-card profile, wrong firmware or state initialization failure.
    pub fn pcfx_power_on_with_program(
        profile: PcfxProfile,
        bios: PcfxBios,
        instance: NonZeroU64,
        program: &HuExeProgram,
    ) -> Result<Self, PcfxBiosError> {
        if profile.board != PcfxBoard::Fxga {
            return Err(PcfxBiosError::ProgramRequiresFxga);
        }
        Self::pcfx_boot(profile, bios, instance, Box::default(), Some(program))
    }

    fn pcfx_boot(
        profile: PcfxProfile,
        bios: PcfxBios,
        instance: NonZeroU64,
        discs: Box<[CdMedia]>,
        program: Option<&HuExeProgram>,
    ) -> Result<Self, PcfxBiosError> {
        if profile.bios != bios.revision
            || (bios.revision != PcfxBiosRevision::Synthetic && profile.board != bios.board())
        {
            return Err(PcfxBiosError::ProfileMismatch);
        }
        if discs.len() > 256
            || discs.iter().any(|disc| {
                disc.tracks().is_empty()
                    || disc.tracks().len() > 99
                    || disc.tracks().iter().any(|track| track.index_one < 150)
            })
        {
            return Err(PcfxBiosError::DiscSet);
        }
        let fxga = profile.board == PcfxBoard::Fxga;
        let params = Parameters::new(profile, bios.digest, &bios.bytes, &discs, program);
        let id = params.fingerprint();
        let mut machine = PcfxMachine {
            params,
            clock: ClockState::POWER_ON,
            cpu: Cpu::new(),
            bus: BoardBus {
                gates: Gates::RESET,
                bios: bios.bytes,
                dram: MemBlock::new(
                    MemId {
                        path: RAM_PATH,
                        key: 1,
                    },
                    MemClass::Volatile,
                    PCFX_RAM_SIZE,
                ),
                internal: Backup::new(PcfxSaveStore::Internal),
                card: profile.fxbmp.then(|| Backup::new(PcfxSaveStore::FxBmp)),
                kport: KPort::POWER_ON,
                encoder: Huc6261::new(),
                video: VideoClock::new(0, 0),
                vdc: core::array::from_fn(vdc::new),
                king: King::power_on(),
                rainbow: Rainbow::default(),
                sound: SoundBox::new(),
                psg: soundbox::psg(),
                drive: Drive::new(discs),
                fxga: fxga.then(|| Box::new(Fxga::new())),
            },
            mixer: Mixer::default(),
            monitor: None,
            settle_until: 0,
        };
        if fxga {
            machine.bus.gates.irq = Interrupt::fxga();
            Fxga::king_mode(&mut machine.bus.king);
        }
        if let Some(program) = program {
            program.load(&mut machine.bus.dram, &mut machine.cpu);
        }
        let cpu_layout = top_state::file::layout::<top_v810::Snapshot>();
        let continuations = [
            cpu_layout,
            top_state::file::layout::<top_huc6273::AuroraState>(),
        ];
        let mut synced = Synced::new(
            machine,
            instance,
            &top_state::MachineIdentity {
                fingerprint: id,
                behaviour_epoch: if fxga { 2 } else { 6 },
                tables: TABLE.fingerprint(),
                continuations: &continuations[..if fxga { 2 } else { 1 }],
                host_event_capacity: 32,
            },
        )
        .map_err(PcfxBiosError::State)?;
        synced.set_cut(Time::pcfx(0));
        Ok(Self::new(synced))
    }

    /// The immutable direct-boot program, if configured.
    #[must_use]
    pub fn pcfx_program(&self) -> Option<&HuExeProgram> {
        self.machine.sys.params.program.as_ref()
    }

    /// The media available to the board in disc-set order.
    #[must_use]
    pub fn pcfx_disc_set(&self) -> &[crate::CdMedia] {
        &self.machine.sys.bus.drive.discs
    }

    /// Identity of the running console for same-instance snapshots.
    #[must_use]
    pub const fn pcfx_instance(&self) -> u64 {
        self.machine.instance()
    }

    #[must_use]
    pub const fn pcfx_profile(&self) -> PcfxProfile {
        self.machine.sys.params.profile
    }
}

impl Composition for Pcfx {
    type Machine = PcfxMachine;
    const REFERENCE_DOMAIN: DomainId = DomainId::Pcfx;

    fn table(kind: TableKind) -> &'static ResourceTable {
        match kind {
            TableKind::Fast | TableKind::Exact => &TABLE,
            TableKind::Audit => &AUDIT,
        }
    }

    fn reference_bounds(_: &PcfxMachine, from: Time, to: Time) -> Option<(u64, u64)> {
        PcfxTimebase
            .reference_bounds(from, to)
            .filter(|&(_, end)| end <= RUN_HORIZON)
    }

    fn scalar_seed(machine: &PcfxMachine) -> PcfxScalars {
        machine.scalars()
    }

    fn run<X: Exec>(machine: &mut PcfxMachine, run: &mut Execution<'_, X>, _: u64) {
        machine
            .run_av(run, &mut (), false)
            .expect("fallible PC-FX runs use run_interval");
    }

    fn device_can_stop(machine: &PcfxMachine) -> bool {
        !machine.bus.drive.discs.is_empty()
    }

    fn run_interval<X: Exec>(
        machine: &mut PcfxMachine,
        run: &mut Execution<'_, X>,
        _: u64,
        _: Time,
    ) -> Result<(), (Time, RunFault)> {
        machine.run_av(run, &mut (), false)
    }
}

impl PcfxMachine {
    fn deadline(&self) -> u64 {
        let bus = &self.bus;
        [
            self.clock.cpu_at,
            self.clock.host[0].map_or(u64::MAX, |event| event.at),
            self.mixer.next_due(),
            self.psg_edge(),
            bus.video.next_encoder(&bus.encoder),
            bus.video.dot[0],
            bus.video.dot[1],
            bus.sound.next_edge(),
            self.clock.king_at,
            bus.gates.timer.next_edge(),
            bus.kport.next_edge(),
        ]
        .into_iter()
        .min()
        .unwrap_or(u64::MAX)
    }

    /// PSG ticks run so far. Every processed edge brings the PSG and the
    /// mixer to the same time, one tick per three clocks from power-on.
    fn psg_ticks(&self) -> u64 {
        self.mixer.at() / PSG_TICK
    }

    /// The next edge at which the PSG level can change.
    fn psg_edge(&self) -> u64 {
        (self.psg_ticks() + u64::from(self.bus.psg.ticks_to_event())) * PSG_TICK
    }

    fn set_levels(&mut self) {
        let level = soundbox::psg_level(&self.bus.psg, AudioMix::ALL.psg);
        self.mixer.set_level(self.bus.sound.levels(level));
        if let Some((mix, monitor)) = &mut self.monitor {
            let level = soundbox::psg_level(&self.bus.psg, mix.psg);
            monitor.set_level(self.bus.sound.levels_masked(level, *mix));
        }
    }

    /// Select the presented sources from the current cut on.
    pub(super) fn set_audio_mix(&mut self, mix: AudioMix) {
        if mix == AudioMix::ALL {
            self.monitor = None;
            return;
        }
        let mixer = self.monitor.map_or(self.mixer, |(_, monitor)| monitor);
        self.monitor = Some((mix, mixer));
        self.set_levels();
    }

    pub(super) fn run_av<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        sink: &mut impl FrameSink,
        field: bool,
    ) -> Result<(), (Time, RunFault)> {
        loop {
            let wrap = self.bus.video.wrap;
            if field && wrap > run.from {
                run.stop_at = run.stop_at.min(wrap);
            }
            let at = {
                let _scope = run.exec.hooks().scope(Stage::Scheduler);
                self.deadline()
            };
            if at >= run.stop_at {
                return Ok(());
            }
            // A tray change cancels pending target work at admission, even
            // when the previous attempt at this edge reported a media fault.
            let tray_change = self
                .clock
                .host
                .iter()
                .map_while(|event| *event)
                .take_while(|event| event.at == at)
                .any(|event| {
                    matches!(event.decode(), super::PcfxHostEvent::Disc(disc)
                    if self.bus.drive.selection_changes(disc))
                });
            if tray_change {
                self.admit(at);
            }
            // Read media before publishing this edge. Bus and PCM effects
            // are visible only when the drive stage runs.
            let drive = self.clock_drive(run, at)?;
            if !tray_change {
                self.admit(at);
            }
            self.devices(run, at, drive, sink);
            self.interrupts(run, at, 7);
            if self.clock.host[0].is_some_and(|event| event.at == at) {
                self.host_effects(run, at);
                self.settle_until = at + 2 * Q;
                self.interrupts(run, at, 8);
            }
            if self.clock.cpu_at == at {
                self.cpu_edge(run, at, at);
            }
            self.set_levels();
            run.through = Some(at);
            if !X::OBSERVED {
                self.coast(run, at, sink);
            }
        }
    }

    /// Let the CPU run alone until a chip can act on its own or the CPU
    /// reaches one, then bring the chips up to that edge. The state equals
    /// that of [`PcfxMachine::run_av`] visiting each clock.
    fn coast<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64, sink: &mut impl FrameSink) {
        let start = self.clock.king_at;
        if self.clock.reset || self.bus.fxga.is_some() || at < self.settle_until {
            return;
        }
        let until = [
            run.stop_at,
            self.clock.host[0].map_or(u64::MAX, |event| event.at),
            self.bus.sound.next_edge(),
            self.bus.gates.timer.next_edge(),
            self.bus.kport.next_edge(),
            self.bus.video_quiet_until(),
        ]
        .into_iter()
        .fold(u64::MAX, u64::min);
        if until <= start {
            return;
        }
        let quiet = self.bus.king_quiet_clocks(start);
        if quiet == 0 {
            return;
        }
        let until = self.coast_cpu(run, until.min(start + u64::from(quiet) * Q));
        self.coast_audio(run, until, sink);
        let clocks = until.saturating_sub(start).div_ceil(Q);
        // Line events bound a run to fewer clocks than a line.
        let Ok(span @ 1..) = u16::try_from(clocks) else {
            return;
        };
        let hooks = run.exec.hooks();
        {
            let _scope = hooks.scope(Stage::PcfxVideo);
            self.bus.video_span(start, span);
            hooks.work(Stage::PcfxVideo, clocks);
        }
        let last = start + (clocks - 1) * Q;
        self.bus.king.board_coast(self.bus.video.position(last));
        self.bus.drive.coast(u32::from(span));
        hooks.work(Stage::PcfxKing, clocks);
        self.clock.king_at = last + Q;
        run.through = Some(last);
    }

    /// Run the CPU up to `until` or its first access to a chip. Returns the
    /// edge it stopped at. The interrupt lines hold still meanwhile.
    fn coast_cpu<X: Exec>(&mut self, run: &mut Execution<'_, X>, until: u64) -> u64 {
        loop {
            let at = self.clock.cpu_at;
            if at >= until {
                return until;
            }
            if self.clock.receipt.is_some_and(|receipt| {
                receipt.result.is_none()
                    && receipt.effect == at
                    && !self.bus.private(receipt.grant().beat)
            }) {
                return at;
            }
            self.cpu_edge(run, at, until);
        }
    }

    /// Bring the PSG and the mixers to the last edge before `until`.
    fn coast_audio<X: Exec>(
        &mut self,
        run: &Execution<'_, X>,
        until: u64,
        sink: &mut impl FrameSink,
    ) {
        let hooks = run.exec.hooks();
        let _scope = hooks.scope(Stage::PcfxAudio);
        let last = until.saturating_sub(1) / Q * Q;
        loop {
            let edge = self.psg_edge().min(self.mixer.next_due());
            if edge >= until {
                break;
            }
            self.audio_edge(&hooks, edge, sink);
            self.set_levels();
        }
        if last > self.mixer.at() {
            self.audio_edge(&hooks, last, sink);
        }
    }

    /// Integrate the held level up to `at` and advance the PSG to it.
    fn audio_edge(&mut self, hooks: &impl Hooks, at: u64, sink: &mut impl FrameSink) {
        // Read before the mixer moves: it is the PSG's cursor too.
        let psg_ticks = at / PSG_TICK - self.psg_ticks();
        let monitored = self.monitor.is_some();
        let mut emit = |first, pair| {
            sink.pcm(PcmBatch {
                first,
                rate: 48_000,
                frames: &[pair],
            });
            hooks.work(Stage::PcfxAudio, 1);
        };
        self.mixer.advance(at, |first, pair| {
            if !monitored {
                emit(first, pair);
            }
        });
        if let Some((_, monitor)) = &mut self.monitor {
            monitor.advance(at, emit);
        }
        if psg_ticks != 0 {
            self.bus.psg.advance(psg_ticks, |_, _| {});
        }
    }

    fn clock_drive<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
    ) -> Result<Option<DriveOutput>, (Time, RunFault)> {
        if at != self.clock.king_at {
            return Ok(None);
        }
        let fault = |fault| (Time::pcfx(at), RunFault::Media(fault));
        if X::OBSERVED
            && let Some(obs) = run.exec.observer().filter(|obs| obs.wants_pcfx_events())
        {
            // At most a command sector and an audio sector in one drive clock.
            let mut reads = [None; 2];
            let mut next = reads.iter_mut();
            let output = self
                .bus
                .drive
                .clock(Some(&mut |read| {
                    if let Some(slot) = next.next() {
                        *slot = Some(read);
                    }
                }))
                .map_err(fault)?;
            for read in reads.into_iter().flatten() {
                let (kind, lba) = match read {
                    SectorRead::Data(lba) => (PcfxSector::Data, lba),
                    SectorRead::Header(lba) => (PcfxSector::Header, lba),
                    SectorRead::Audio(lba) => (PcfxSector::Audio, lba),
                };
                events::emit(
                    obs,
                    at,
                    self.bus.event_beam_before_video(at),
                    PcfxEventKind::Sector { kind, lba },
                );
            }
            Ok(Some(output))
        } else {
            self.bus
                .drive
                .clock(None::<&mut fn(SectorRead)>)
                .map(Some)
                .map_err(fault)
        }
    }

    fn devices<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        drive: Option<DriveOutput>,
        sink: &mut impl FrameSink,
    ) {
        let hooks = run.exec.hooks();
        {
            let _scope = hooks.scope(Stage::PcfxAudio);
            self.audio_edge(&hooks, at, sink);
        }
        if at == self.clock.king_at {
            self.clock_aurora(run, at);
        }
        if at % Q == 0 {
            let _scope = hooks.scope(Stage::PcfxVideo);
            let line = if X::OBSERVED
                && let Some(obs) = run.exec.observer().filter(|obs| obs.wants_pcfx_events())
            {
                self.bus.video_edge(
                    at,
                    sink,
                    Some(&mut |beam, kind| {
                        events::emit(obs, at, beam, kind);
                    }),
                )
            } else {
                self.bus
                    .video_edge(at, sink, None::<&mut fn(PcfxBeam, PcfxEventKind)>)
            };
            hooks.work(Stage::PcfxVideo, 1);
            if X::OBSERVED
                && let Some(line) = line
            {
                let resource = if line == LineEvent::Raster(0) {
                    debug::FIELD_WRAP
                } else {
                    debug::VIDEO_TIMING
                };
                debug::signal(
                    run,
                    at,
                    VIDEO,
                    resource,
                    3,
                    u32::from(self.bus.encoder.raster()),
                );
            }
        }
        if self.bus.sound.next_edge() == at {
            let _scope = hooks.scope(Stage::PcfxAudio);
            let king = &mut self.bus.king;
            let r50 = king.register_latch(0x50).to_le_bytes()[0];
            let mut words = 0;
            self.bus.sound.tick(r50, |channel| {
                let channel = [SoundChannel::Zero, SoundChannel::One][channel];
                let (word, flags) = king.board_sound_word(channel)?;
                if X::OBSERVED {
                    words += 1;
                }
                Some(AdpcmGrant {
                    word,
                    end: flags & 1 != 0,
                    intermediate: flags & 2 != 0,
                })
            });
            if X::OBSERVED && words != 0 {
                debug::signal(run, at, KING, debug::ADPCM_WORDS, 4, words);
            }
        }
        if let Some(output) = drive {
            let _scope = hooks.scope(Stage::PcfxKing);
            self.king_clock(run, at, output);
            hooks.work(Stage::PcfxKing, 1);
        }
        self.bus.gates.timer.service(at);
        self.bus.kport.service(at);
    }

    /// Advance Aurora on KING's master-clock deadline, before same-edge video pins.
    fn clock_aurora<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64) {
        if self.bus.fxga.is_none() {
            return;
        }
        let observe = if X::OBSERVED {
            run.exec.observer().filter(|obs| obs.wants_pcfx_events())
        } else {
            None
        };
        let beam = observe
            .as_ref()
            .map(|_| self.bus.event_beam_before_video(at));
        if let Some(fxga) = self.bus.fxga.as_deref_mut() {
            if let (Some(obs), Some(beam)) = (observe, beam) {
                fxga.aurora.advance_observed(1, |command| {
                    events::emit(
                        obs,
                        at,
                        beam,
                        PcfxEventKind::AuroraCommand {
                            opcode: command.opcode,
                            option: command.option,
                            words: command.words,
                            prefix: command.prefix,
                        },
                    );
                });
            } else {
                fxga.aurora.advance(1);
            }
        }
    }

    fn king_clock<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64, output: DriveOutput) {
        self.clock.king_at += Q;
        let beam = (X::OBSERVED
            && run
                .exec
                .observer()
                .is_some_and(|obs| obs.wants_pcfx_events()))
        .then(|| self.bus.event_beam(at));
        let bus = &mut self.bus;
        bus.settle_scsi();
        if let Some(pair) = output.pcm {
            bus.sound.set_line(pair);
            if X::OBSERVED {
                debug::signal(
                    run,
                    at,
                    KING,
                    debug::CDDA_PAIR,
                    5,
                    u32::from(pair != [0; 2]),
                );
            }
        }
        if let Some(symbol) = output.subcode {
            bus.king.capture_subcode(symbol);
        }
        let clocks = (at - bus.video.reset) / Q;
        if clocks % u64::from(SCSI_PUMP_CLOCKS) == 0 {
            let was_active = bus.drive.audio_active();
            let was_sector = bus.drive.audio_sector();
            bus.king.pump_scsi_pseudo_dma(bus.drive.bus());
            bus.drive.settle_command(was_active, was_sector);
            bus.king.settle_scsi(bus.drive.bus());
        }
        bus.king.board_clock(bus.video.position(at), &mut |event| {
            if X::OBSERVED {
                events::dma(run, at, beam, event);
            }
        });
        if let Some(event) = bus.king.service_scsi_dma(bus.drive.bus())
            && X::OBSERVED
        {
            events::dma(run, at, beam, event);
        }
    }

    fn interrupts<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64, order: u8) {
        let lines = self.bus.lines();
        let pins = self.bus.gates.irq.pins(lines);
        let before = self.cpu.interrupts();
        self.cpu.set_interrupts(pins);
        if X::OBSERVED
            && let Some(obs) = run.exec.observer().filter(|obs| obs.wants_pcfx_events())
        {
            let beam = self.bus.event_beam(at);
            events::emit(
                obs,
                at,
                beam,
                PcfxEventKind::Irq {
                    lines,
                    level: pins.irq,
                },
            );
            if let Some(fxga) = self.bus.fxga.as_deref() {
                let (front, causes) = fxga.aurora.debug_outputs();
                events::emit(obs, at, beam, PcfxEventKind::AuroraState { front, causes });
            }
        }
        if before != pins {
            if X::OBSERVED {
                debug::irq_lines(run, at, order, lines, pins.irq);
            }
            if self.clock.cpu_at == u64::MAX && pins.irq.is_some() {
                // A device can assert a line between CPU clocks.
                self.clock.cpu_at = at + (Q - at % Q) % Q;
            }
        }
    }

    fn admit(&mut self, at: u64) {
        let mut index = 0;
        while let Some(event) = self
            .clock
            .host
            .as_slice()
            .get(index)
            .copied()
            .flatten()
            .filter(|e| e.at == at)
        {
            let event = event.decode();
            if matches!(event, super::PcfxHostEvent::Write { .. }) {
                index += 1;
                continue;
            }
            self.remove_host(index);
            match event {
                super::PcfxHostEvent::Reset => {
                    self.clock.reset = true;
                    self.cpu.request_reset();
                    if self.clock.receipt.is_none() {
                        self.clock.cpu_at = at;
                    }
                }
                super::PcfxHostEvent::Device { port, device } => {
                    self.bus.kport.ports[usize::from(port)].set_device(device);
                }
                super::PcfxHostEvent::Pad { port, buttons } => {
                    let port = &mut self.bus.kport.ports[usize::from(port)];
                    if port.device == super::PcfxPortDevice::Pad {
                        port.buttons = buttons;
                    }
                }
                super::PcfxHostEvent::Mouse {
                    port,
                    buttons,
                    dx,
                    dy,
                } => {
                    self.bus.kport.ports[usize::from(port)].mouse(u16::from(buttons), dx, dy);
                }
                super::PcfxHostEvent::Disc(disc) => {
                    if self.bus.drive.select(disc) {
                        self.bus.sound.set_line([0; 2]);
                    }
                }
                super::PcfxHostEvent::Write { .. } => unreachable!(),
            }
        }
    }

    fn remove_host(&mut self, index: usize) {
        self.clock.host[index..].rotate_left(1);
        self.clock.host[HOST_SLOTS - 1] = None;
    }

    fn host_effects<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64) {
        use super::PcfxHostEvent;
        while let Some(mut event) = self.clock.host[0].filter(|event| event.at == at) {
            match event.decode() {
                PcfxHostEvent::Write {
                    space,
                    address,
                    width,
                    data,
                } => {
                    let mut beat = Beat {
                        space,
                        address,
                        width,
                        logical_address: address,
                        logical_width: width,
                        write: Some(data),
                        ..Beat::default()
                    };
                    let split = width == Width::Word
                        && (self.bus.word_bus(space, address, true) == WordBus::Split16
                            || (space == top_v810::Space::Memory && address >> 28 == 0xb));
                    if split {
                        beat.width = Width::Half;
                        beat.write = Some(data & 0xffff);
                        let Some((_, open)) = self.bus.access(beat, at) else {
                            self.defer_host_effects(at);
                            return;
                        };
                        if X::OBSERVED {
                            if !open {
                                events::write(run, &self.bus, beat, None, at);
                            }
                            debug::storage_write(run, self, beat, None, at);
                        }
                        event.high_half(space);
                        self.clock.host[0] = Some(event);
                        beat.address = address.wrapping_add(2);
                        beat.write = Some(data >> 16);
                    }
                    let Some((_, open)) = self.bus.access(beat, at) else {
                        self.defer_host_effects(at);
                        return;
                    };
                    if X::OBSERVED {
                        if !open {
                            events::write(run, &self.bus, beat, None, at);
                        }
                        debug::storage_write(run, self, beat, None, at);
                    }
                }
                _ => unreachable!(),
            }
            self.remove_host(0);
        }
    }

    fn defer_host_effects(&mut self, at: u64) {
        for event in self
            .clock
            .host
            .iter_mut()
            .flatten()
            .take_while(|event| event.at == at)
        {
            event.at += Q;
        }
        self.clock
            .host
            .sort_unstable_by_key(|event| event.map_or((u64::MAX, 0), |e| (e.at, e.ordinal)));
    }

    fn complete_due<X: Exec>(&mut self, run: &mut Execution<'_, X>, at: u64) -> bool {
        if let Some(mut receipt) = self
            .clock
            .receipt
            .filter(|receipt| receipt.result.is_none() && receipt.effect == at)
        {
            let grant = receipt.grant();
            let result = {
                let _scope = run.exec.hooks().scope(Stage::BusDecode);
                self.bus.apply(&mut receipt, at, |bus, beat| {
                    if X::OBSERVED {
                        events::write(run, bus, beat, Some(beat.instruction_pc), at);
                    }
                })
            };
            let Some((result, open)) = result else {
                receipt.effect = at + Q;
                self.clock.cpu_at = receipt.effect;
                self.clock.receipt = Some(receipt);
                return false;
            };
            let sampled = match result {
                BusResult::Read(data) => data,
                BusResult::Written => 0,
            };
            assert!(self.cpu.complete_bus(grant, result).is_ok());
            receipt.result = Some(sampled);
            self.clock.receipt = Some(receipt);
            if grant.beat.lock == Lock::Release {
                self.clock.locked = false;
            }
            if X::OBSERVED {
                debug::applied(run, self, receipt, open);
            }
            if X::OBSERVED || !self.bus.private(grant.beat) {
                // Give a write's work one ordinary clock. A read leaves the
                // chips in a state the quiet predicates describe in full.
                if grant.beat.write.is_some() {
                    self.settle_until = at + Q;
                }
                self.interrupts(run, at, 8);
            }
        }
        true
    }

    /// Take the CPU phases due at `at`. Whole instructions may run ahead, to
    /// an edge before `until`.
    fn cpu_edge<X: Exec>(&mut self, run: &mut Execution<'_, X>, mut at: u64, until: u64) {
        loop {
            if at < until {
                at = self.cpu_leap(run, at, until);
            }
            if !self.complete_due(run, at) {
                return;
            }
            if X::OBSERVED {
                debug::cache_eviction(run, &self.cpu);
            }
            let event = {
                let _scope = run.exec.hooks().scope(Stage::PcfxCpu);
                self.cpu.advance(&self.bus)
            };
            if self
                .clock
                .receipt
                .is_some_and(|receipt| receipt.result.is_some())
                && self
                    .cpu
                    .bus_state()
                    .is_none_or(|state| !matches!(state, top_v810::BusState::Applied(..)))
            {
                self.clock.receipt = None;
            }
            match event {
                Event::Clock => {
                    self.clock.cpu_at = at + Q;
                    return;
                }
                Event::Waiting(grant) => {
                    let receipt = self
                        .clock
                        .receipt
                        .expect("waiting V810 has a board receipt");
                    debug_assert_eq!(grant, receipt.grant());
                    self.clock.cpu_at = receipt.effect;
                    return;
                }
                Event::Halted(_) => {
                    self.clock.cpu_at = u64::MAX;
                    return;
                }
                Event::Request(beat) => {
                    if X::OBSERVED {
                        debug::issue(run, self, beat, at);
                    }
                    let receipt = {
                        let hooks = run.exec.hooks();
                        let _scope = hooks.scope(Stage::BusDecode);
                        self.bus.grant(beat, self.clock.ordinal, at)
                    };
                    self.clock.ordinal += 1;
                    self.clock.locked |= beat.lock == Lock::Held;
                    assert!(self.cpu.grant(receipt.grant()).is_ok());
                    if X::OBSERVED {
                        debug::granted(run, receipt);
                    }
                    self.clock.receipt = Some(receipt);
                }
                Event::Instruction(pc) => {
                    if X::OBSERVED {
                        debug::instruction(run, self, pc, at, self.clock.handler);
                    }
                    self.clock.handler = None;
                }
                Event::Retired(retirement) => {
                    run.exec.hooks().work(Stage::PcfxCpu, 1);
                    if X::OBSERVED {
                        debug::retired(run, retirement, self, at);
                    }
                }
                Event::Exception(exception) => self.cpu_exception(run, at, exception),
                Event::StringProgress => {
                    if X::OBSERVED {
                        debug::progress(run, at);
                    }
                }
            }
        }
    }

    /// Run the CPU through instructions that need no other part of the board.
    fn cpu_leap<X: Exec>(&mut self, run: &Execution<'_, X>, at: u64, until: u64) -> u64 {
        let hooks = run.exec.hooks();
        let _scope = hooks.scope(Stage::PcfxCpu);
        // A run of clocks is shorter than a field.
        let limit = u32::try_from((until - at) / Q).unwrap_or(0);
        let mut bus = Private {
            bus: &mut self.bus,
            ordinal: &mut self.clock.ordinal,
        };
        let leap = self.cpu.leap(&mut bus, limit);
        if leap.issued {
            self.clock.handler = None;
        }
        if leap.retired != 0 {
            hooks.work(Stage::PcfxCpu, u64::from(leap.retired));
        }
        at + u64::from(leap.clocks) * Q
    }

    fn cpu_exception<X: Exec>(
        &mut self,
        run: &mut Execution<'_, X>,
        at: u64,
        exception: top_v810::Exception,
    ) {
        if exception.kind == ExceptionKind::Reset {
            self.clock.reset = false;
            self.clock.receipt = None;
            self.clock.locked = false;
            self.bus.reset(at);
            if X::OBSERVED
                && let Some(obs) = run.exec.observer().filter(|obs| obs.wants_pcfx_events())
            {
                events::emit(obs, at, self.bus.event_beam(at), PcfxEventKind::Reset);
            }
            self.interrupts(run, at, 8);
        }
        self.clock.handler = exception.handler;
        if X::OBSERVED {
            debug::exception(run, exception, at);
            if matches!(
                exception.kind,
                ExceptionKind::Interrupt | ExceptionKind::Nmi
            ) && let Some(obs) = run.exec.observer().filter(|obs| obs.wants_pcfx_events())
            {
                events::emit(
                    obs,
                    at,
                    self.bus.event_beam(at),
                    PcfxEventKind::IrqAccepted {
                        code: exception.code,
                        pc: exception.return_pc,
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retail_bios_rows_are_qualified_independently() {
        assert_eq!(
            PcfxBios::resolve_digest(PCFX_BIOS_SHA1[0]),
            Ok(PcfxBiosRevision::V100)
        );
        assert_eq!(
            PcfxBios::resolve_digest(PCFX_BIOS_SHA1[1]),
            Err(PcfxBiosError::Unqualified(PcfxBiosRevision::V101))
        );
        assert!(matches!(
            PcfxBios::resolve(None),
            Err(PcfxBiosError::Missing)
        ));
        assert!(matches!(
            PcfxBios::resolve(Some(Box::default())),
            Err(PcfxBiosError::Size(0))
        ));
        assert!(matches!(
            PcfxBios::resolve(Some(alloc::vec![0; PCFX_BIOS_SIZE].into_boxed_slice())),
            Err(PcfxBiosError::Unknown)
        ));
    }
}
