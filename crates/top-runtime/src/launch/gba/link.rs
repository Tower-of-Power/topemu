// SPDX-License-Identifier: MPL-2.0
//! The local Game Boy Advance link (ADR-0034 D14): two to four consoles on one
//! cable, composed into one picture, with one audio focus and a battery and a
//! cartridge clock file for each seat.
//!
//! The cable is the Game Boy Advance link cable, which chains SO to the next SI
//! (`top_core::gba::sio`). Multiplayer mode, which games use, does not depend
//! on that choice.
//!
//! Seat 1 uses the standalone game's files. A later seat has files of its own
//! and, while it has none, starts from a read-only copy of the standalone ones.
//! A seat without a cartridge boots through the BIOS and waits for a
//! Single-Pak download.
//!
//! Limits of this composition: the picture has no screen model or frame
//! blending, and there are no rewind, cheats, achievements or e-Reader card
//! swipes. A movie holds every console ([`super::replay::link`]).

use std::{
    fs, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
};

use top_core::gba::{
    GBA_BEHAVIOR_EPOCH, GbaConsole, GbaCut, GbaTimebase, InputError, SeatId, link::GbaLinkTopology,
};
use top_host_api::{
    AvInfo, ControlError, CoreInfo, CoreSession, DevicePath, EventError, FrameOutputs, FrameRef,
    HostEvent, HostEventKind, IntegrityReport, LayerTap, Level, MediaControl, MemoryDescriptor,
    MemoryMap, OptionCategory, OptionDef, OptionSet, PixelFormat, PortDevice, PortSet, Probe,
    Ratio, ResetKind, RunControl, RunOutcome, SessionCaps, StateContext, StateError, StateSink,
    StateSource, StateToken, StopReason, Time, VideoOut,
    clock::{ClockOrigin, ClockReading, ClockStart},
    controls::admit_path,
};
use top_session::{
    WriteAck,
    gba::{
        GbaFirmware,
        link::{GbaLinkSeatBoot, GbaLinkSeatOutput, GbaLinkSession},
        saves::{GbaSaveKey, GbaSaves},
    },
};

use top_workbench::{Console, ReplayLaw};

use super::{
    CLOCK_ROLE, ClockRecord, FIELD_EDGES, GbaLaunchParams, is_clock_set, replay::link as replay,
    resolve_pak, seed_clock,
};
use crate::{
    Clock, FrameReceiver, Runtime, RuntimeOptions,
    io_worker::{SaveWorker, atomic_replace},
    session::{FieldCadence, FixedVsyncField, RuntimeSession, save_image},
};

/// Consoles one cable joins.
pub const GBA_LINK_SEATS: std::ops::RangeInclusive<usize> = 2..=4;
/// Session option naming the seat whose sound plays: `0` to `3`.
pub const GBA_LINK_AUDIO_FOCUS_KEY: &str = "gba.link.audio_focus";

const SEAT_WIDTH: u32 = 240;
const SEAT_HEIGHT: u32 = 160;
const COLUMNS: u32 = 2;
const BYTES_PER_PIXEL: usize = 2;
const JOYPAD: u32 = 1;
const SAMPLE_RATE: u64 = 48_000;

/// Size of the composed picture: two consoles to a row.
#[must_use]
pub const fn gba_link_picture_size(seats: usize) -> [u32; 2] {
    let rows = if seats > 2 { 2 } else { 1 };
    [SEAT_WIDTH * COLUMNS, SEAT_HEIGHT * rows]
}

/// `[x, y, width, height]` of one seat inside the composed picture.
#[must_use]
pub const fn gba_link_seat_rect(seat: usize) -> [u32; 4] {
    let column = if seat % 2 == 0 { 0 } else { 1 };
    let row = if seat < 2 { 0 } else { 1 };
    [
        column * SEAT_WIDTH,
        row * SEAT_HEIGHT,
        SEAT_WIDTH,
        SEAT_HEIGHT,
    ]
}

/// What one console starts from.
#[derive(Clone)]
pub struct GbaLinkSeatLaunch {
    /// A seat without a cartridge needs a BIOS that runs its intro.
    pub params: GbaLaunchParams,
    /// The effective image. `None` leaves the slot empty.
    pub rom: Option<Vec<u8>>,
}

struct Battery {
    saves: GbaSaves,
    worker: SaveWorker,
    pending: Option<u64>,
    reported_failure: bool,
}

impl Battery {
    /// Take the confirmed chip image and offer what the file is missing.
    fn offer(&mut self, confirmed: Option<&[u8]>) -> io::Result<()> {
        if let Some(bytes) = confirmed {
            // The chip geometry is fixed at launch, so the size always fits.
            let _ = self.saves.confirm(bytes);
        }
        if self.pending.is_some() {
            return Ok(());
        }
        let Some((write, base)) = self.saves.offer_with_base() else {
            return Ok(());
        };
        let image = save_image(write, base);
        let id = image.0;
        if let Err(error) = self.worker.write(image) {
            self.saves.acknowledge(id, WriteAck::Incomplete);
            return Err(error);
        }
        self.pending = Some(id);
        Ok(())
    }

    fn receive(&mut self, wait: bool) -> io::Result<()> {
        let Some(expected) = self.pending else {
            return Ok(());
        };
        let reply = if wait {
            self.worker
                .replies
                .recv()
                .map_err(|_| TryRecvError::Disconnected)
        } else {
            self.worker.replies.try_recv()
        };
        let result = match reply {
            Ok((id, result)) if id == expected => result,
            Ok(_) => Err(io::Error::other("Unexpected battery write acknowledgment")),
            Err(TryRecvError::Empty) => return Ok(()),
            Err(TryRecvError::Disconnected) => Err(io::Error::other("Battery writer stopped")),
        };
        self.pending = None;
        self.saves.acknowledge(
            expected,
            if result.is_ok() {
                WriteAck::Complete
            } else {
                WriteAck::Incomplete
            },
        );
        result
    }

    fn flush(&mut self, confirmed: Option<&[u8]>) -> io::Result<()> {
        // A failed write is offered again by `receive`: try the newest
        // confirmed image once more for this explicit flush.
        let _ = self.receive(true);
        self.offer(confirmed)?;
        self.receive(true)
    }
}

#[derive(Default)]
struct SeatFiles {
    battery: Option<Battery>,
    /// Where the clock record goes; `None` when nothing is stored.
    clock: Option<(PathBuf, ClockRecord)>,
    clock_origin: Option<ClockOrigin>,
    /// How the clock started, for the manifest of a movie.
    clock_start: Option<ClockStart>,
}

/// The runtime session of a linked desk.
pub struct GbaLinkDesktop {
    /// On the heap for the same reason as the single console's session.
    session: Box<GbaLinkSession>,
    files: Vec<SeatFiles>,
    focus: usize,
    picture: Vec<u8>,
    size: [u32; 2],
    info: CoreInfo,
    caps: SessionCaps,
    pad: [PortDevice; 1],
    failures: Sender<io::Error>,
    field_start: Option<GbaCut>,
}

/// The stored file of a seat, or the standalone game's while it has none.
fn read_seat_file(folder: &Path, own: &str, standalone: &str) -> io::Result<Option<Vec<u8>>> {
    for name in [own, standalone] {
        let path = folder.join(name);
        match fs::read(&path) {
            Ok(bytes) => return Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(io::Error::other(format!(
                    "Could not read {}. {error}",
                    path.display()
                )));
            }
        }
    }
    Ok(None)
}

/// Load one seat's files and build what the cable session mounts.
fn boot_seat(
    seat: SeatId,
    launch: GbaLinkSeatLaunch,
    folder: &Path,
) -> io::Result<(GbaLinkSeatBoot, SeatFiles)> {
    let invalid = |message: String| io::Error::new(io::ErrorKind::InvalidData, message);
    let GbaLinkSeatLaunch { params, rom } = launch;
    let mut files = SeatFiles::default();
    let mut cold = top_session::gba::GbaCartInputs {
        save: None,
        rtc: top_core::gba::cart::RtcSeed::default(),
    };
    let pak = rom
        .map(|rom| resolve_pak(rom.into_boxed_slice(), params.overrides))
        .transpose()?;
    if let Some(pak) = &pak {
        let standalone = pak.save_key();
        let key = GbaSaveKey { seat, ..standalone };
        if let (Some(own), Some(shared)) = (key.filename(), standalone.filename()) {
            let stored = read_seat_file(folder, &own, &shared)?;
            let saves = GbaSaves::open(key, stored.as_deref())
                .map_err(|error| invalid(format!("Cannot use the save file {own}: {error:?}")))?;
            cold.save = Some(saves.image().into());
            files.battery = Some(Battery {
                saves,
                worker: SaveWorker::start_writing(folder.join(own))?,
                pending: None,
                reported_failure: false,
            });
        }
        if pak.profile().rtc {
            let record = read_seat_file(folder, &key.rtc_filename(), &standalone.rtc_filename())?;
            let clock = seed_clock(params.clock, true, &key, record.as_deref())?;
            cold.rtc = clock.cold;
            files.clock_origin = clock.origin;
            files.clock_start = clock.start;
            files.clock = clock.keep.map(|utc| {
                let path = folder.join(key.rtc_filename());
                (path, ClockRecord::new(utc, GbaCut::default()))
            });
        }
    }
    Ok((
        GbaLinkSeatBoot {
            console: GbaConsole::Agb001,
            firmware: GbaFirmware {
                boot: params.bios.boot,
                bytes: params.bios.bytes,
            },
            pak,
            cold,
        },
        files,
    ))
}

/// Power on the linked consoles.
pub(super) fn power_on(
    topology: GbaLinkTopology,
    seats: Vec<GbaLinkSeatBoot>,
) -> io::Result<Box<GbaLinkSession>> {
    GbaLinkSession::launch(NonZeroU64::MIN, topology, seats)
        .map(Box::new)
        .map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Game Boy Advance link failed: {error:?}"),
            )
        })
}

impl GbaLinkDesktop {
    /// Power on every console on one cable. Save failures arrive on the
    /// returned channel.
    ///
    /// # Errors
    /// Refuses a seat count outside [`GBA_LINK_SEATS`], an unusable image,
    /// save or clock file, and a machine the core cannot construct.
    pub fn open(
        seats: Vec<GbaLinkSeatLaunch>,
        folder: &Path,
    ) -> io::Result<(Self, Receiver<io::Error>)> {
        if !GBA_LINK_SEATS.contains(&seats.len()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "A link joins two to four consoles.",
            ));
        }
        let mut boots = Vec::with_capacity(seats.len());
        let mut files = Vec::with_capacity(seats.len());
        for (index, launch) in (0u8..).zip(seats) {
            let (boot, seat_files) = boot_seat(SeatId(index), launch, folder).map_err(|error| {
                io::Error::new(error.kind(), format!("Console {}: {error}", index + 1))
            })?;
            boots.push(boot);
            files.push(seat_files);
        }
        let session = power_on(GbaLinkTopology::Chain, boots)?;
        let (failures, notices) = mpsc::channel();
        Ok((Self::assemble(session, files, failures), notices))
    }

    /// The consoles of a machine that keeps its saves and clocks to itself.
    /// `starts` has the clock start of each one.
    pub(crate) fn without_store(
        session: Box<GbaLinkSession>,
        starts: Vec<Option<ClockStart>>,
    ) -> Self {
        let files = starts
            .into_iter()
            .map(|clock_start| SeatFiles {
                clock_origin: clock_start
                    .as_ref()
                    .map(|start| ClockOrigin::of(start, &[], CLOCK_ROLE)),
                clock_start,
                ..SeatFiles::default()
            })
            .collect();
        // Without a file, no save can fail.
        Self::assemble(session, files, mpsc::channel().0)
    }

    fn assemble(
        session: Box<GbaLinkSession>,
        files: Vec<SeatFiles>,
        failures: Sender<io::Error>,
    ) -> Self {
        let size = gba_link_picture_size(files.len());
        let bytes = size[0] as usize * size[1] as usize * BYTES_PER_PIXEL;
        Self {
            session,
            files,
            focus: 0,
            picture: vec![0; bytes],
            size,
            info: CoreInfo {
                name: "TopEmu Game Boy Advance".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                build_id: env!("CARGO_PKG_VERSION").into(),
                systems: vec!["Game Boy Advance".into()],
                content_types: vec!["gba".into(), "agb".into()],
            },
            caps: SessionCaps {
                timestamped_input: true,
                determinism_claim: true,
                preserves_state_on_load_failure: true,
                ..Default::default()
            },
            pad: [PortDevice {
                id: JOYPAD,
                label: "Game Boy Advance controls".into(),
            }],
            failures,
            field_start: None,
        }
    }

    #[must_use]
    pub const fn session(&self) -> &GbaLinkSession {
        &self.session
    }

    /// The seat whose sound plays.
    #[must_use]
    pub const fn audio_focus(&self) -> usize {
        self.focus
    }

    fn seats(&self) -> usize {
        self.files.len()
    }

    fn compose(&mut self) {
        let pitch = self.size[0] as usize * BYTES_PER_PIXEL;
        for (index, seat) in (0u8..).zip(0..self.files.len()) {
            let Some(frame) = self.session.video(SeatId(index)) else {
                continue;
            };
            let [x, y, width, height] = gba_link_seat_rect(seat).map(|value| value as usize);
            let row = width * BYTES_PER_PIXEL;
            let source = frame.pitch as usize;
            for line in 0..height.min(frame.height as usize) {
                let from = line * source;
                let to = (y + line) * pitch + x * BYTES_PER_PIXEL;
                if let Some(pixels) = frame.pixels.get(from..from + row) {
                    self.picture[to..to + row].copy_from_slice(pixels);
                }
            }
        }
    }

    fn composed(&self) -> FrameRef<'_> {
        let [width, height] = self.size;
        FrameRef {
            pixels: &self.picture,
            width,
            height,
            pitch: width * 2,
            format: PixelFormat::Rgb1555,
            aspect: Ratio {
                numerator: u64::from(width),
                denominator: NonZeroU64::new(u64::from(height)).unwrap_or(NonZeroU64::MIN),
            },
            field: None,
        }
    }

    /// Persist what each seat confirmed since the last field, without waiting.
    fn poll_saves(&mut self) {
        for (index, files) in (0u8..).zip(&mut self.files) {
            let Some(battery) = &mut files.battery else {
                continue;
            };
            let confirmed = self.session.confirmed_save(SeatId(index));
            let result = battery
                .receive(false)
                .and_then(|()| battery.offer(confirmed.map(|save| save.bytes)));
            match result {
                Ok(()) if battery.pending.is_none() => battery.reported_failure = false,
                Err(error) if !battery.reported_failure => {
                    battery.reported_failure = true;
                    let _ = self.failures.send(io::Error::other(format!(
                        "Console {} battery save failed. {error}",
                        index + 1
                    )));
                }
                _ => {}
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut result = Ok(());
        for (index, files) in (0u8..).zip(&mut self.files) {
            let confirmed = self.session.confirmed_save(SeatId(index));
            if let Some(battery) = &mut files.battery {
                result = result.and(battery.flush(confirmed.map(|save| save.bytes)));
            }
            if let Some((path, record)) = &files.clock
                && let Some(clock) = confirmed.and_then(|save| save.rtc)
                && let Some(bytes) = record.encode(clock, self.session.cut())
            {
                result = result.and(atomic_replace(path, &bytes));
            }
        }
        result
    }
}

impl CoreSession for GbaLinkDesktop {
    fn execution(&self) -> Option<top_host_api::ExecutionReport> {
        Some(top_host_api::ExecutionReport::EXACT)
    }

    fn info(&self) -> &CoreInfo {
        &self.info
    }

    fn caps(&self) -> &SessionCaps {
        &self.caps
    }

    fn av_info(&self) -> AvInfo {
        let [width, height] = self.size;
        AvInfo {
            width,
            height,
            max_width: width,
            max_height: height,
            aspect: self.composed().aspect,
            fps: Ratio {
                numerator: GbaTimebase::TICKS_PER_SECOND,
                denominator: NonZeroU64::new(FIELD_EDGES).unwrap_or(NonZeroU64::MIN),
            },
            sample_rate: Ratio {
                numerator: SAMPLE_RATE,
                denominator: NonZeroU64::MIN,
            },
        }
    }

    fn options(&mut self) -> &mut dyn OptionSet {
        self
    }

    fn ports(&mut self) -> &mut dyn PortSet {
        self
    }

    fn media(&mut self) -> Option<&mut dyn MediaControl> {
        None
    }

    fn memory(&self) -> &dyn MemoryMap {
        self
    }

    fn levels(&self) -> Option<&[Level]> {
        None
    }

    fn push_event(&mut self, ev: HostEvent) -> Result<(), EventError> {
        let now = self.session.cut();
        let at = ev
            .at
            .map_or(Ok(now), GbaCut::try_from)
            .map_err(|_| EventError::Unsupported)?;
        match ev.kind {
            HostEventKind::Pad { port, buttons } => {
                let seat = u8::try_from(port)
                    .ok()
                    .filter(|&seat| usize::from(seat) < self.seats())
                    .ok_or(EventError::Unsupported)?;
                self.session
                    .push_buttons(SeatId(seat), at, buttons)
                    .map_err(|error| match error {
                        InputError::OutsideTimeline | InputError::OutOfOrder => EventError::Past,
                        InputError::QueueFull => EventError::Full,
                        InputError::WrongSeat | InputError::UnsupportedInput => {
                            EventError::Unsupported
                        }
                    })
            }
            HostEventKind::Clock { path, act } => {
                admit_path(now.into(), ev.at, path)?;
                let seat = u8::try_from(path.port)
                    .ok()
                    .filter(|&seat| path == DevicePath::port(seat.into()))
                    .ok_or(EventError::Unsupported)?;
                self.session.change_clock(SeatId(seat), act)?;
                let files = self.files.get_mut(usize::from(seat));
                if is_clock_set(&ev.kind)
                    && let Some((_, record)) = files.and_then(|files| files.clock.as_mut())
                {
                    record.set(now);
                }
                Ok(())
            }
            HostEventKind::Option { key, value } if key == GBA_LINK_AUDIO_FOCUS_KEY => {
                self.focus = value
                    .parse()
                    .ok()
                    .filter(|&seat| seat < self.seats())
                    .ok_or(EventError::Unsupported)?;
                Ok(())
            }
            _ => Err(EventError::Unsupported),
        }
    }

    fn run_frame<'frame>(
        &'frame mut self,
        ctl: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        out.video = VideoOut::None;
        let failed = match self.session.run_slice() {
            Ok(Some(output)) => {
                if ctl.audio
                    && let Some(batch) = output
                        .seats
                        .get(self.focus)
                        .and_then(GbaLinkSeatOutput::audio)
                {
                    out.audio.push(batch);
                }
                false
            }
            Ok(None) => false,
            Err(_) => true,
        };
        if failed {
            let cut = self.session.cut().into();
            return RunOutcome::Stopped(StopReason {
                cut,
                stops: Vec::new(),
                device_errors: Vec::new(),
                step_pending: false,
                field_target: cut,
                field_finalized: false,
            });
        }
        if ctl.video {
            self.compose();
            out.video = VideoOut::Software(self.composed());
        }
        RunOutcome::FrameDone
    }

    fn save_state(
        &mut self,
        ctx: StateContext,
        sink: &mut dyn StateSink,
    ) -> Result<StateToken, StateError> {
        sink.write(&self.session.save_bytes(ctx)?)?;
        Ok(StateToken::Unmanaged)
    }

    fn load_state(&mut self, ctx: StateContext, src: StateSource<'_>) -> Result<(), StateError> {
        let StateSource::Bytes(bytes) = src else {
            return Err(StateError::Unsupported);
        };
        self.session.load_bytes(ctx, bytes)
    }

    fn release_state(&mut self, _: StateToken) {}

    fn reset(&mut self, _: ResetKind) -> Result<(), EventError> {
        Err(EventError::Unsupported)
    }

    fn integrity(&self) -> IntegrityReport {
        IntegrityReport::default()
    }

    fn probe(&mut self) -> Option<&mut dyn Probe> {
        None
    }

    fn layers(&mut self) -> Option<&mut dyn LayerTap> {
        None
    }
}

impl OptionSet for GbaLinkDesktop {
    fn categories(&self) -> &[OptionCategory] {
        &[]
    }

    fn schema(&self) -> &[OptionDef] {
        &[]
    }

    fn value(&self, _: &str) -> Option<&str> {
        None
    }
}

impl PortSet for GbaLinkDesktop {
    fn devices(&self, port: u32) -> &[PortDevice] {
        if self.device(port).is_some() {
            &self.pad
        } else {
            &[]
        }
    }

    fn device(&self, port: u32) -> Option<u32> {
        usize::try_from(port)
            .is_ok_and(|seat| seat < self.seats())
            .then_some(JOYPAD)
    }

    fn set_device(&mut self, port: u32, device: u32) -> Result<(), ControlError> {
        if self.device(port) == Some(device) {
            Ok(())
        } else {
            Err(ControlError::Unsupported)
        }
    }
}

impl MemoryMap for GbaLinkDesktop {
    fn descriptors(&self) -> &[MemoryDescriptor] {
        &[]
    }

    fn view(&self, _: usize) -> Option<&[u8]> {
        None
    }
}

impl RuntimeSession for GbaLinkDesktop {
    fn state_hash(&mut self) -> Result<u64, StateError> {
        self.session.state_hash()
    }

    fn replay_law(&mut self) -> Option<ReplayLaw> {
        replay::replay_law(&self.session)
    }

    fn manifest_consoles(&mut self) -> Option<Vec<Console>> {
        let starts = self.files.iter().map(|files| files.clock_start.as_ref());
        replay::consoles(&self.session, starts)
    }

    fn holds_store(&self) -> bool {
        self.files
            .iter()
            .any(|files| files.battery.is_some() || files.clock.is_some())
    }

    fn clock_readings(&self) -> Vec<ClockReading> {
        (0u8..)
            .zip(&self.files)
            .filter_map(|(seat, files)| {
                Some(ClockReading {
                    path: DevicePath::port(seat.into()),
                    origin: files.clock_origin,
                    value: self.session.clock_value(SeatId(seat))?,
                })
            })
            .collect()
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn cut(&self) -> Time {
        self.session.cut().into()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        NonZeroU64::new(GbaTimebase::TICKS_PER_SECOND).unwrap_or(NonZeroU64::MIN)
    }

    fn port_one_device(&self) -> Option<u32> {
        Some(JOYPAD)
    }

    fn port_two_device(&self) -> Option<u32> {
        Some(JOYPAD)
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(GBA_BEHAVIOR_EPOCH)
    }

    fn fixed_vsync_field(&self) -> Option<FixedVsyncField> {
        Some(FixedVsyncField {
            ticks: FIELD_EDGES,
            tolerance: 0,
        })
    }

    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        Some(self.composed())
    }

    fn run_field<'frame>(
        &'frame mut self,
        journal: &mut top_session::EffectJournal,
        index: u64,
        control: RunControl,
        out: &mut FrameOutputs<'_, 'frame>,
    ) -> RunOutcome {
        self.field_start = Some(self.session.cut());
        journal.run_frame(index, self, control, out)
    }

    fn take_field_cadence(&mut self) -> Option<FieldCadence> {
        let start = self.field_start.take()?;
        self.poll_saves();
        let ticks = self.session.cut().edge() - start.edge();
        (ticks != 0).then_some(FieldCadence {
            ticks,
            aligned: ticks == FIELD_EDGES,
        })
    }

    fn take_save_notice(&mut self) -> Option<top_host_api::Effect> {
        self.session.take_save_notice()
    }

    fn commit_durable(&mut self) -> io::Result<()> {
        self.flush()
    }

    fn finish_console(&mut self) -> io::Result<()> {
        let mut result = self.flush();
        for files in &mut self.files {
            if let Some(battery) = files.battery.take() {
                result = result.and(battery.worker.close());
            }
        }
        result
    }
}

impl Runtime {
    /// Start a paused link of two to four consoles, with one pad port and one
    /// set of files per seat.
    ///
    /// # Errors
    /// Returns the refusal of [`GbaLinkDesktop::open`] and runtime startup
    /// errors.
    pub fn spawn_gba_link(
        clock: impl Clock + Send + 'static,
        seats: Vec<GbaLinkSeatLaunch>,
        folder: &Path,
        options: RuntimeOptions,
    ) -> io::Result<(Self, FrameReceiver, Receiver<io::Error>)> {
        let folder = folder.to_path_buf();
        let (send, receive) = mpsc::sync_channel(1);
        let (runtime, frames) = Self::spawn_with(clock, None, options, move |_| {
            let (desktop, notices) = GbaLinkDesktop::open(seats, &folder)?;
            let _ = send.send(notices);
            Ok(desktop)
        })?;
        let notices = receive
            .recv()
            .map_err(|_| io::Error::other("The link session did not start."))?;
        Ok((runtime, frames, notices))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            GBA_FIXED_CLOCK, GbaEntry, GbaFirmwareSource, GbaPresentation, Overrides,
            resolve_firmware,
        },
        *,
    };
    use top_host_api::clock::{CivilTime, ClockSource, ClockValue};

    /// An SRAM cartridge image with no real code.
    fn image() -> Vec<u8> {
        let mut rom = vec![0; 0x400];
        rom[0x200..0x20b].copy_from_slice(b"SRAM_V113\0\0");
        rom
    }

    fn launch(rom: Option<Vec<u8>>) -> GbaLinkSeatLaunch {
        let entry = if rom.is_some() {
            GbaEntry::DirectCart
        } else {
            GbaEntry::Intro
        };
        GbaLinkSeatLaunch {
            params: GbaLaunchParams {
                bios: resolve_firmware(
                    GbaFirmwareSource::Open,
                    entry,
                    None,
                    Path::new("/nonexistent"),
                )
                .unwrap(),
                overrides: Overrides::default(),
                clock: GBA_FIXED_CLOCK,
                presentation: GbaPresentation::default(),
                log_ports: false,
            },
            rom,
        }
    }

    /// A link launch copies every seat through unoptimized frames that a test
    /// thread's 2 MiB cannot hold. The runtime's core thread has this stack.
    fn on_large_stack(test: fn()) {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(test)
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn seats_tile_two_to_a_row() {
        assert_eq!(gba_link_picture_size(2), [480, 160]);
        assert_eq!(gba_link_picture_size(3), [480, 320]);
        assert_eq!(gba_link_picture_size(4), [480, 320]);
        assert_eq!(gba_link_seat_rect(0), [0, 0, 240, 160]);
        assert_eq!(gba_link_seat_rect(1), [240, 0, 240, 160]);
        assert_eq!(gba_link_seat_rect(2), [0, 160, 240, 160]);
        assert_eq!(gba_link_seat_rect(3), [240, 160, 240, 160]);
    }

    #[test]
    fn a_link_needs_two_to_four_seats() {
        on_large_stack(|| {
            let dir = tempfile::tempdir().unwrap();
            for count in [1, 5] {
                let seats = (0..count).map(|_| launch(Some(image()))).collect();
                let error = GbaLinkDesktop::open(seats, dir.path()).err().unwrap();
                assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            }
        });
    }

    #[test]
    fn each_cartridge_with_a_clock_has_a_reading_at_its_port() {
        on_large_stack(|| {
            let dir = tempfile::tempdir().unwrap();
            let mut seats = vec![launch(Some(image())); 2];
            seats[1].params.overrides.rtc = Some(true);
            let (desktop, _) = GbaLinkDesktop::open(seats, dir.path()).unwrap();
            let [reading] = desktop.clock_readings()[..] else {
                panic!("one cartridge has a clock")
            };
            assert_eq!(reading.path, DevicePath::port(1));
            assert_eq!(reading.value, ClockValue::Date(Some(CivilTime::Y2000)));
            assert_eq!(reading.origin.unwrap().source, ClockSource::Fixed);
        });
    }

    #[test]
    fn a_later_seat_starts_from_the_standalone_save_without_writing_it() {
        on_large_stack(|| {
            let dir = tempfile::tempdir().unwrap();
            let standalone = resolve_pak(image().into_boxed_slice(), Overrides::default())
                .unwrap()
                .save_key();
            let shared = dir.path().join(standalone.filename().unwrap());
            fs::write(&shared, vec![0x5a; 0x8000]).unwrap();
            let (mut desktop, _) = GbaLinkDesktop::open(
                vec![launch(Some(image())), launch(Some(image()))],
                dir.path(),
            )
            .unwrap();
            for seat in &desktop.files {
                assert_eq!(
                    seat.battery.as_ref().unwrap().saves.image(),
                    vec![0x5a; 0x8000]
                );
            }
            desktop.finish_console().unwrap();
            let second = GbaSaveKey {
                seat: SeatId(1),
                ..standalone
            };
            assert!(!dir.path().join(second.filename().unwrap()).exists());
            assert_eq!(fs::read(shared).unwrap(), vec![0x5a; 0x8000]);
        });
    }

    #[test]
    fn a_wrong_size_save_names_the_console() {
        on_large_stack(|| {
            let dir = tempfile::tempdir().unwrap();
            let key = resolve_pak(image().into_boxed_slice(), Overrides::default())
                .unwrap()
                .save_key();
            fs::write(dir.path().join(key.filename().unwrap()), [0; 4]).unwrap();
            let seats = vec![launch(Some(image())), launch(None)];
            let error = GbaLinkDesktop::open(seats, dir.path()).err().unwrap();
            assert!(error.to_string().starts_with("Console 1:"));
        });
    }

    #[test]
    fn pads_and_audio_focus_reach_only_mounted_seats() {
        on_large_stack(|| {
            let dir = tempfile::tempdir().unwrap();
            let (mut desktop, _) =
                GbaLinkDesktop::open(vec![launch(Some(image())), launch(None)], dir.path())
                    .unwrap();
            let pad = |port| HostEvent {
                at: None,
                kind: HostEventKind::Pad { port, buttons: 0 },
            };
            let focus = |seat: &str| HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: GBA_LINK_AUDIO_FOCUS_KEY.into(),
                    value: seat.into(),
                },
            };
            assert_eq!(desktop.push_event(pad(1)), Ok(()));
            assert_eq!(desktop.push_event(pad(2)), Err(EventError::Unsupported));
            assert_eq!(desktop.push_event(focus("1")), Ok(()));
            assert_eq!(desktop.push_event(focus("2")), Err(EventError::Unsupported));
            assert_eq!(desktop.audio_focus(), 1);
        });
    }
}
