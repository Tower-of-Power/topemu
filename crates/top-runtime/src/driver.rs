// SPDX-License-Identifier: MPL-2.0
use crate::video::Picture;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};
use top_core::pcfx::PcfxSaveStore;
use top_gfx::FramePacket;
use top_host_api::{
    ControlError, DebugError, Effect, EffectSink, EventError, ExecutionPhase, FrameOutputs,
    HostEvent, HostEventKind, Level, Probe, RunControl, RunOutcome, StateError, VideoOut,
};
use top_session::{EffectJournal, GgSeat, GuardError, PauseHandle, WriteAck, save_set::SaveKey};

use crate::{
    AudioConfig, AudioDevice, Clock, Command, CommandError, Discontinuity, Event, FastForwardSpeed,
    Message, PacingMode, PlaybackConfig, Reply, RuntimeSession, Status,
    audio::{Audio, PcmQueue},
    diagnostics::{Axes, Buttons, Capture, Entry, FieldAccount, FieldParts},
    input::declared_devices,
    io_worker::{self, SaveWorker},
    movie::{Cheats, MovieRefusal, SEAT},
    neogeo_desktop::CabinetStep,
    pacing::{CadenceWindow, Pacer, SpeedMeter, VSYNC_SPEED_LIMIT, VsyncPacer, cadence_locks},
    performance::latency::{FieldInput, InputTrace},
    performance::recording::{Field as FieldRow, Row},
    rewind_guard::{CaptureGuard, RewindState, Verdict},
    rewind_worker::RewindWorker,
    save_media::{self, Attached, SaveMedia},
    save_units::Unit,
    video::FrameSender,
};

mod movie;
pub(crate) mod slowdown;
use self::movie::Source;

const RETRY_DELAY: Duration = Duration::from_secs(1);
const PCB_AUTOSAVE_INTERVAL: Duration = Duration::from_secs(3);
const GDB_POLL_INTERVAL: Duration = Duration::from_millis(5);
const ACHIEVEMENT_IDLE_INTERVAL: Duration = Duration::from_millis(250);

pub(crate) struct Endpoints {
    pub(crate) input: Option<crate::input::Input>,
    pub(crate) inbox: mpsc::Receiver<Message>,
    pub(crate) outbox: crate::events::EventSender,
    pub(crate) video: FrameSender,
    pub(crate) status: Arc<Mutex<Status>>,
    pub(crate) playback: PlaybackConfig,
    /// Configured Mega Net server; see [`crate::meganet::server_address`].
    pub(crate) meganet_server: Option<String>,
    pub(crate) achievement_hook: Option<Box<dyn crate::AchievementHook>>,
    pub(crate) content: Vec<top_host_api::wire::Entry>,
}

#[derive(Clone, Copy)]
pub(crate) enum AuxiliarySave {
    A7800Eeprom,
    A7800Hsc,
    CdBram,
    XbandGame,
    LynxNvram,
    LynxLink(top_session::LynxSeat, top_session::LynxSaveStore),
    SnesRtc,
    GbaRtc,
    PcfxBackup(PcfxSaveStore),
    Pce(top_session::pce::PceSaveStore),
}

pub(crate) enum SavePath {
    Regular(PathBuf),
    A7800Battery(PathBuf),
    Pcb(PathBuf, usize),
    NgcdCard(PathBuf),
    PcfxInternal(PathBuf),
    PceDirectory(PathBuf),
}

pub(crate) type AuxiliaryPaths = [Option<(PathBuf, AuxiliarySave)>; 2];

pub(crate) fn start<S: RuntimeSession + 'static>(
    clock: &dyn Clock,
    (path, auxiliary): (Option<SavePath>, AuxiliaryPaths),
    create: impl FnOnce(Option<&[u8]>, [Option<&[u8]>; 2]) -> io::Result<S>,
    endpoints: Endpoints,
    (device, audio_config, pcm_tap): (Box<dyn AudioDevice>, AudioConfig, Option<crate::PcmTap>),
    ready: &mpsc::SyncSender<io::Result<(Option<PauseHandle>, crate::audio::AudioMonitor)>>,
) -> io::Result<()> {
    let mut pcfx_open_errors = Vec::new();
    let mut workers = Vec::new();
    let mut initial = [None, None];
    for (index, (path, store)) in auxiliary
        .into_iter()
        .enumerate()
        .filter_map(|(i, path)| path.map(|path| (i, path)))
    {
        match open_auxiliary(&path, store, &mut pcfx_open_errors) {
            Ok(Some((worker, bytes))) => {
                workers.push((worker, store));
                initial[index] = bytes;
            }
            Ok(None) => {}
            Err(error) => {
                for (worker, _) in workers {
                    let _ = worker.close();
                }
                let _ = ready.send(Err(error));
                return Ok(());
            }
        }
    }
    let (path, pce_directory) = match path {
        Some(SavePath::PceDirectory(dir)) => (None, Some(dir)),
        path => (path, None),
    };
    let pcfx_internal = matches!(&path, Some(SavePath::PcfxInternal(_)));
    let save = path
        .map(|path| open_save(path, &mut pcfx_open_errors))
        .transpose()
        .map(Option::flatten);
    let (mut driver, pause) = match setup(
        clock,
        save,
        |save| create(save, initial.each_ref().map(Option::as_deref)),
        endpoints,
        device,
        audio_config,
    ) {
        Ok(started) => started,
        Err(error) => {
            for (worker, _) in workers {
                let _ = worker.close();
            }
            let _ = ready.send(Err(error));
            return Ok(());
        }
    };
    driver.pcm_tap = pcm_tap;
    if pcfx_internal && let Some(save) = driver.saves.first_mut() {
        save.auxiliary = Some(AuxiliarySave::PcfxBackup(PcfxSaveStore::Internal));
    }
    for (store, error) in pcfx_open_errors {
        driver.session.detach_pcfx_backup(store);
        driver.emit(Event::SaveFailed(error));
    }
    driver.publish_save_notice();
    for (worker, store) in workers {
        let mut save = SaveRam::new(GgSeat::A, worker);
        save.auxiliary = Some(store);
        driver.saves.push(save);
    }
    if let Some(dir) = pce_directory
        && let Err(error) = driver.open_pce_saves(&dir)
    {
        let _ = driver.close_saves(false);
        let _ = ready.send(Err(error));
        return Ok(());
    }
    let run = if ready.send(Ok((pause, driver.audio.monitor()))).is_ok() {
        driver.drive()
    } else {
        Ok(())
    };
    run.and(driver.close_saves(false))
}

type OpenedSave = (SaveWorker, Option<Vec<u8>>);

/// Open a save file other than a PC Engine directory, whose files depend on
/// the session.
fn open_save(
    path: SavePath,
    pcfx_open_errors: &mut Vec<(PcfxSaveStore, io::Error)>,
) -> io::Result<Option<OpenedSave>> {
    match path {
        SavePath::Regular(path) => SaveWorker::start(path).map(Some),
        SavePath::A7800Battery(path) => SaveWorker::start_a7800_battery(path).map(Some),
        SavePath::Pcb(path, capacity) => SaveWorker::start_pcb(path, capacity).map(Some),
        SavePath::NgcdCard(path) => SaveWorker::start_profile_card(path).map(Some),
        SavePath::PcfxInternal(path) => Ok(open_pcfx_backup(
            path,
            PcfxSaveStore::Internal,
            pcfx_open_errors,
        )),
        SavePath::PceDirectory(_) => {
            unreachable!("PC Engine save directory handled separately")
        }
    }
}

/// The save files a linked composition names itself.
fn open_linked_saves(session: &dyn RuntimeSession) -> io::Result<Vec<SaveRam>> {
    let mut wanted = Vec::new();
    for seat in GgSeat::ALL {
        if let Some(path) = session.linked_save_path(seat) {
            wanted.push((seat, None, path.to_owned()));
        }
    }
    for (seat, store, path) in session.lynx_link_save_paths() {
        wanted.push((GgSeat::A, Some(AuxiliarySave::LynxLink(seat, store)), path));
    }
    let mut saves = Vec::with_capacity(wanted.len());
    for (seat, auxiliary, path) in wanted {
        match SaveWorker::start_writing(path) {
            Ok(worker) => {
                let mut save = SaveRam::new(seat, worker);
                save.auxiliary = auxiliary;
                saves.push(save);
            }
            Err(error) => {
                abandon(saves);
                return Err(error);
            }
        }
    }
    Ok(saves)
}

/// Close workers that were never offered an image.
fn abandon(saves: Vec<SaveRam>) {
    for save in saves {
        let _ = save.worker.close();
    }
}

/// A session with its save files, before anything ran.
pub(crate) struct Opened {
    pub(crate) session: Box<dyn RuntimeSession>,
    pub(crate) saves: Vec<SaveRam>,
    pub(crate) pce_save_dir: Option<PathBuf>,
    /// Backup files the game runs without.
    pub(crate) refused: Vec<io::Error>,
    /// The host's rows of the active-entry list.
    pub(crate) content: Vec<top_host_api::wire::Entry>,
}

/// Open the files, build the session on this thread and pair the two.
pub(crate) fn open_session<S: RuntimeSession + 'static>(
    (path, auxiliary): (Option<SavePath>, AuxiliaryPaths),
    create: impl FnOnce(Option<&[u8]>, [Option<&[u8]>; 2]) -> io::Result<S>,
) -> io::Result<Opened> {
    let mut saves = Vec::new();
    let result = open_session_with(path, auxiliary, create, &mut saves);
    result
        .map(|(session, pce_save_dir, refused)| Opened {
            session,
            saves: std::mem::take(&mut saves),
            pce_save_dir,
            refused,
            content: Vec::new(),
        })
        .inspect_err(|_| abandon(std::mem::take(&mut saves)))
}

type Built = (Box<dyn RuntimeSession>, Option<PathBuf>, Vec<io::Error>);

fn open_session_with<S: RuntimeSession + 'static>(
    path: Option<SavePath>,
    auxiliary: AuxiliaryPaths,
    create: impl FnOnce(Option<&[u8]>, [Option<&[u8]>; 2]) -> io::Result<S>,
    saves: &mut Vec<SaveRam>,
) -> io::Result<Built> {
    let mut errors = Vec::new();
    let mut initial = [None, None];
    for (slot, wanted) in initial.iter_mut().zip(auxiliary) {
        if let Some((path, store)) = wanted
            && let Some((worker, bytes)) = open_auxiliary(&path, store, &mut errors)?
        {
            let mut save = SaveRam::new(GgSeat::A, worker);
            save.auxiliary = Some(store);
            saves.push(save);
            *slot = bytes;
        }
    }
    let (path, pce_save_dir) = match path {
        Some(SavePath::PceDirectory(dir)) => (None, Some(dir)),
        path => (path, None),
    };
    let internal = matches!(&path, Some(SavePath::PcfxInternal(_)));
    let mut main = None;
    if let Some(path) = path
        && let Some((worker, bytes)) = open_save(path, &mut errors)?
    {
        let mut save = SaveRam::new(GgSeat::A, worker);
        save.auxiliary = internal.then_some(AuxiliarySave::PcfxBackup(PcfxSaveStore::Internal));
        saves.push(save);
        main = bytes;
    }
    let mut session: Box<dyn RuntimeSession> = Box::new(create(
        main.as_deref(),
        initial.each_ref().map(Option::as_deref),
    )?);
    saves.extend(open_linked_saves(&*session)?);
    let mut refused = Vec::new();
    for (store, error) in errors {
        session.detach_pcfx_backup(store);
        refused.push(error);
    }
    if let Some(dir) = &pce_save_dir {
        open_pce_saves(&mut *session, saves, dir)?;
    }
    Ok((session, pce_save_dir, refused))
}

fn open_pce_saves(
    session: &mut dyn RuntimeSession,
    saves: &mut Vec<SaveRam>,
    dir: &Path,
) -> io::Result<()> {
    use top_session::pce::PceSaveStore;

    let session = session.pce_session().ok_or(io::ErrorKind::InvalidInput)?;
    for store in PceSaveStore::ALL {
        let Some(name) = session.save_filename(store) else {
            continue;
        };
        let (worker, initial) = SaveWorker::start_pce(dir.join(name), store.byte_len())?;
        if let Some(bytes) = initial
            && let Err(error) = session.load_initial_save(store, &bytes)
        {
            let _ = worker.close();
            return Err(io::Error::other(format!("PC Engine save load: {error:?}")));
        }
        let mut save = SaveRam::new(GgSeat::A, worker);
        save.auxiliary = Some(AuxiliarySave::Pce(store));
        saves.push(save);
    }
    Ok(())
}

/// Load a PC Engine state, whose save memories belong to the files in `dir`.
pub(crate) fn load_pce_file(
    session: &mut dyn RuntimeSession,
    dir: &Path,
    bytes: &[u8],
) -> Result<(), CommandError> {
    use top_session::pce::PceSaveStore;

    let pce = session
        .pce_session()
        .ok_or(StateError::Invalid)
        .map_err(CommandError::State)?;
    let mut primary = [None, None, None];
    for store in PceSaveStore::ALL {
        if pce.save_detach(store).is_none()
            && let Some(name) = pce.save_filename(store)
        {
            primary[store as usize] =
                io_worker::read_pce_primary(&dir.join(name), store.byte_len())
                    .map_err(CommandError::Io)?;
        }
    }
    pce.load_file_with_primary(bytes, primary.each_ref().map(Option::as_deref))
        .map_err(GuardError::Load)
        .map_err(CommandError::Load)
}

/// Write what is dirty now and wait for it.
pub(crate) fn commit_saves(
    session: &mut dyn RuntimeSession,
    saves: &mut [SaveRam],
    media: Option<&mut SaveMedia>,
    now: Duration,
) -> io::Result<()> {
    let mut result = session.commit_durable();
    for save in saves {
        result = result.and(save.commit(session));
    }
    if let Some(media) = media {
        result = result.and(media.commit(now, session));
    }
    result
}

/// Stop the save workers. With `commit`, write what is dirty first.
pub(crate) fn close_saves(
    session: &mut dyn RuntimeSession,
    saves: &mut Vec<SaveRam>,
    media: Option<SaveMedia>,
    commit: bool,
) -> io::Result<()> {
    // A console with its own profile is brought down first, so its last
    // confirmed images are what the files keep.
    let mut result = if commit {
        session.finish_console()
    } else {
        Ok(())
    };
    for mut save in saves.drain(..) {
        let closed = if commit {
            save.finish(session)
        } else {
            let pending = save.wait_pending(session);
            pending.and(save.worker.close())
        };
        result = result.and(closed);
    }
    if let Some(mut media) = media {
        if commit {
            result = result.and(media.commit(Duration::ZERO, session));
        }
        result = result.and(media.close(session));
    }
    result
}

fn open_auxiliary(
    path: &Path,
    store: AuxiliarySave,
    pcfx_open_errors: &mut Vec<(PcfxSaveStore, io::Error)>,
) -> io::Result<Option<(SaveWorker, Option<Vec<u8>>)>> {
    let (worker, bytes) = if let AuxiliarySave::PcfxBackup(store) = store {
        let Some(opened) = open_pcfx_backup(path.to_owned(), store, pcfx_open_errors) else {
            return Ok(None);
        };
        opened
    } else if matches!(store, AuxiliarySave::A7800Eeprom | AuxiliarySave::A7800Hsc) {
        SaveWorker::start_a7800_battery(path.to_owned())?
    } else {
        SaveWorker::start(path.to_owned())?
    };
    if matches!(store, AuxiliarySave::CdBram)
        && let Some(bytes) = &bytes
        && bytes.len() != top_core::CD_BRAM_LEN
    {
        let _ = worker.close();
        return Err(io::Error::other(format!(
            "{} is {} bytes; Mega CD backup RAM must be 8,192 bytes.",
            path.display(),
            bytes.len()
        )));
    }
    Ok(Some((worker, bytes)))
}

fn open_pcfx_backup(
    path: PathBuf,
    store: PcfxSaveStore,
    errors: &mut Vec<(PcfxSaveStore, io::Error)>,
) -> Option<(SaveWorker, Option<Vec<u8>>)> {
    match SaveWorker::start_pcfx_backup(path, store) {
        Ok(opened) => Some(opened),
        Err(error) => {
            errors.push((store, error));
            None
        }
    }
}

fn setup_meganet(
    session: &mut dyn RuntimeSession,
    server: Option<&str>,
) -> Option<crate::meganet::Modem> {
    session
        .presenter_session()
        .is_some_and(|native| native.has_meganet())
        .then(|| {
            let server = crate::meganet::server_address(server);
            eprintln!("topemu: meganet: modem attached, dialling goes to {server}");
            crate::diagnostic_log("Mega Net: modem attached");
            crate::meganet::Modem::new(server)
        })
}

fn admit_hardcore(
    session: &mut dyn RuntimeSession,
    content: &[top_host_api::wire::Entry],
) -> Result<(), DebugError> {
    let live = crate::Inspected::of(session, content);
    top_session::execution::admit_claim(
        live.execution.as_ref(),
        top_host_api::IntegrityClaim::Hardcore,
        &live.entries,
    )
    .map_err(DebugError::from)
}

#[allow(clippy::too_many_lines)] // Session/save/audio/hook initialization sequence.
fn setup<S: RuntimeSession + 'static>(
    clock: &dyn Clock,
    save: io::Result<Option<(SaveWorker, Option<Vec<u8>>)>>,
    create: impl FnOnce(Option<&[u8]>) -> io::Result<S>,
    endpoints: Endpoints,
    device: Box<dyn AudioDevice>,
    audio_config: AudioConfig,
) -> io::Result<(Driver<'_>, Option<PauseHandle>)> {
    let (worker, initial) = save?.map_or((None, None), |(worker, bytes)| (Some(worker), bytes));
    let mut session = match create(initial.as_deref()).and_then(|mut session| {
        if endpoints
            .achievement_hook
            .as_ref()
            .is_some_and(|hook| hook.is_hardcore())
        {
            admit_hardcore(&mut session, &endpoints.content)
                .map_err(|error| io::Error::other(format!("Hardcore refused: {error:?}")))?;
        }
        Ok(session)
    }) {
        Ok(session) => session,
        Err(error) => {
            if let Some(worker) = worker {
                let _ = worker.close();
            }
            return Err(error);
        }
    };
    let mut saves: Vec<_> = worker
        .into_iter()
        .map(|worker| SaveRam::new(GgSeat::A, worker))
        .collect();
    match open_linked_saves(&session) {
        Ok(linked) => saves.extend(linked),
        Err(error) => {
            abandon(saves);
            return Err(error);
        }
    }
    let media = match SaveMedia::take(&mut session) {
        Ok(media) => media,
        Err(error) => {
            abandon(saves);
            return Err(error);
        }
    };
    let pause = session.pause_handle();
    let cut = session.cut();
    let av_info = session.core().av_info();
    let content_rate = av_info.fps;
    let field_period = field_period(content_rate);
    let pacer = Pacer::new(clock.now(), cut.edge, session.ticks_per_second_ratio());
    let mut audio = Audio::new(device, audio_config, session.audio_family());
    audio.discontinuity(true);
    let rewind = if session.rewind_session().is_some() {
        match RewindWorker::start() {
            Ok(rewind) => Some(rewind),
            Err(error) => {
                for save in saves {
                    let _ = save.worker.close();
                }
                return Err(error);
            }
        }
    } else {
        None
    };
    let behaviour_epoch = session.diagnostic_epoch();
    let video_accuracy_label = session.video_accuracy_label();
    let meganet = setup_meganet(&mut session, endpoints.meganet_server.as_deref());
    let mut driver = Driver {
        slowdown: slowdown::Observer::default(),
        clock,
        performance: None,
        sample_guard: crate::performance::SampleGuard::default(),
        diagnostics: None,
        account: FieldAccount::default(),
        counted: crate::RewindActivity::default(),
        recording: None,
        io: endpoints,
        fixed: session.fixed_vsync_field(),
        session: Box::new(session),
        saves,
        media,
        pce_save_dir: None,
        loaded_thumb: None,
        cheats: None,
        rewind,
        rewind_guard: CaptureGuard::default(),
        status: Status {
            video_accuracy_label,
            behaviour_epoch,
            cut,
            paused: true,
            content_rate: Some(content_rate),
            av_info: Some(av_info),
            audio: audio.status(),
            ..Status::default()
        },
        pacer,
        vsync: VsyncPacer::default(),
        cadence: CadenceWindow::default(),
        cadence_locked: false,
        refresh: None,
        ticket: 0,
        field_period,
        field_start: (Duration::ZERO, cut.edge),
        input_trace: InputTrace::default(),
        anchored: Duration::ZERO,
        speed: SpeedMeter::default(),
        audio,
        pcm: PcmQueue::default(),
        pcm_tap: None,
        stepping: None,
        effects: EffectJournal::default(),
        field: 0,
        levels: Vec::new(),
        meganet,
        live_gdb: None,
        gdb_paused: false,
        shutdown_reported: false,
        achievement_idle_due: None,
        movie: crate::movie::MovieState::new(cut),
        #[cfg(test)]
        spoiled_run: None,
    };
    if let Some(input) = &driver.io.input {
        input.set_suspended(true);
    }
    driver.configure_rewind();
    driver.debug_status();
    driver.movie.recordable =
        crate::movie::seat_manifest(&mut *driver.session, "", &driver.io.content).is_some();
    driver.publish_status();
    Ok((driver, pause))
}

/// The results of the run are not to be used (ADR-0068 section 2.3).
pub(crate) fn wrong_float_mode(outcome: &RunOutcome) -> bool {
    matches!(outcome, RunOutcome::Stopped(stop) if stop.wrong_float_mode())
}

/// The stop of a run under a wrong floating-point mode. A refusal gives no
/// finished field. The driver must not depend on it.
#[cfg(test)]
pub(crate) fn wrong_float_mode_stop(field_finalized: bool) -> top_host_api::StopReason {
    let cut = top_host_api::Time::md(0);
    top_host_api::StopReason {
        cut,
        stops: Vec::new(),
        device_errors: vec![top_host_api::DeviceFault {
            source: top_host_api::SourceId(0),
            code: 0,
            diagnostics: vec![top_host_api::Diagnostic::FloatMode],
        }],
        step_pending: false,
        field_target: cut,
        field_finalized,
    }
}

/// The machine stands at the end of a field, with results that hold.
pub(crate) fn field_finished(outcome: &RunOutcome) -> bool {
    match outcome {
        RunOutcome::FrameDone => true,
        RunOutcome::Stopped(stop) => stop.field_finalized && !stop.wrong_float_mode(),
    }
}

pub(crate) fn field_period(rate: top_host_api::Ratio) -> Duration {
    Duration::from_nanos(
        (u128::from(rate.denominator.get()) * 1_000_000_000)
            .checked_div(u128::from(rate.numerator))
            .and_then(|ns| u64::try_from(ns).ok())
            .unwrap_or(u64::MAX),
    )
}

struct Driver<'a> {
    slowdown: slowdown::Observer,
    recording: Option<crate::performance::recording::Sink>,
    performance: Option<crate::performance::Live>,
    /// Outlives the panel, so that opening it again does not slow the game again.
    sample_guard: crate::performance::SampleGuard,
    diagnostics: Option<Box<Capture>>,
    account: FieldAccount,
    /// The rewind counts when the present field started.
    counted: crate::RewindActivity,
    clock: &'a dyn Clock,
    io: Endpoints,
    session: Box<dyn RuntimeSession>,
    saves: Vec<SaveRam>,
    /// The declared save media. A family has these or `saves`.
    media: Option<SaveMedia>,
    pce_save_dir: Option<PathBuf>,
    /// Thumbnail of the last loaded slot, kept as a `wrap_slot` fallback until
    /// a field runs, the timeline rewinds or resets, or another state loads.
    loaded_thumb: Option<Vec<u8>>,
    /// The cheats the host last switched on, kept to send again after a load.
    cheats: Option<Cheats>,
    rewind: Option<RewindWorker>,
    rewind_guard: CaptureGuard,
    status: Status,
    pacer: Pacer,
    vsync: VsyncPacer,
    /// Set for a session whose field length varies. Its fixed-refresh lock
    /// waits for `cadence` to fill with qualified fields (ADR-0020).
    fixed: Option<crate::FixedVsyncField>,
    cadence: CadenceWindow,
    cadence_locked: bool,
    refresh: Option<top_host_api::Ratio>,
    ticket: u64,
    field_period: Duration,
    /// Host time and emulated edge at which the latest field started.
    field_start: (Duration, u64),
    /// Host-only: which field latched the newest control change first.
    input_trace: InputTrace,
    anchored: Duration,
    speed: SpeedMeter,
    audio: Audio,
    pcm: PcmQueue,
    pcm_tap: Option<crate::PcmTap>,
    stepping: Option<(top_host_api::RuleId, top_host_api::StepUnit)>,
    effects: EffectJournal,
    field: u64,
    levels: Vec<Level>,
    /// Host modem behind a Mega Net cartridge's UART.
    meganet: Option<crate::meganet::Modem>,
    /// Optional non-blocking loopback GDB stub attached to this Mega Drive session.
    live_gdb: Option<crate::gdb::LiveGdb>,
    /// True when the current pause was initiated by `live_gdb` (attach, break, Ctrl-C).
    gdb_paused: bool,
    shutdown_reported: bool,
    /// Next virtual-clock deadline to call `AchievementHook::on_idle` while paused.
    achievement_idle_due: Option<Duration>,
    movie: crate::movie::MovieState,
    /// What the next run reports in place of its own outcome.
    #[cfg(test)]
    spoiled_run: Option<top_host_api::StopReason>,
}

impl Drop for Driver<'_> {
    fn drop(&mut self) {
        self.stop_gdb(false);
    }
}

impl Driver<'_> {
    fn drive(&mut self) -> io::Result<()> {
        #[cfg(target_os = "macos")]
        let mut activity = None;
        loop {
            if self.admit_commands() {
                #[cfg(target_os = "macos")]
                drop(activity.take());
                self.stop_gdb(false);
                self.audio.discontinuity(true);
                // Quitting selects the current cut, even during a rewind hold.
                return self.close_saves(true);
            }
            self.poll_gdb();
            let now = self.clock.now();
            self.audio.poll(now);
            if let Some(capture) = &mut self.diagnostics {
                let speed = if self.status.paused || self.status.rewinding {
                    0.0
                } else {
                    self.status.speed
                };
                capture.health(
                    &mut *self.session,
                    self.field,
                    now,
                    speed,
                    self.audio.status(),
                    (self.status.rewind_activity, self.io.video.activity()),
                );
            }
            let retry = self.poll_save(now)?;
            let wait = self
                .status
                .deadline
                .or(self.vsync.ready_at)
                .filter(|due| *due > now);
            let waiting = self
                .performance
                .as_ref()
                .filter(|_| !self.status.paused)
                .map(|_| std::time::Instant::now());
            let parked = if self.status.rewinding {
                self.status.rewind_fields == 0
            } else {
                self.status.paused || self.vsync.awaiting_present()
            };
            #[cfg(target_os = "macos")]
            if (!self.status.paused && !self.status.rewinding) || (self.status.rewinding && !parked)
            {
                activity.get_or_insert_with(crate::macos_activity::GameActivity::begin);
            } else {
                activity = None;
            }
            let due = wait.or(retry.filter(|_| parked));
            let diagnostic_due = self.diagnostics.as_ref().map(|capture| capture.deadline());
            let achievement_due = self.poll_achievements_idle(now);
            let due = if parked || due.is_some() {
                due.into_iter()
                    .chain(diagnostic_due)
                    .chain(achievement_due)
                    .min()
            } else {
                None
            };
            if self.live_gdb.is_some() && parked {
                if let Some(due) = due {
                    let target = retry.map_or(due, |retry| due.min(retry));
                    if target.saturating_sub(now) > GDB_POLL_INTERVAL {
                        thread::park_timeout(GDB_POLL_INTERVAL);
                    } else {
                        self.clock.wait_until(target);
                    }
                } else {
                    thread::park_timeout(GDB_POLL_INTERVAL);
                }
            } else if let Some(due) = due {
                self.clock
                    .wait_until(retry.map_or(due, |retry| due.min(retry)));
            } else if parked {
                thread::park();
            } else if self.status.rewinding {
                self.rewind_tick(now);
                if let Some(capture) = &mut self.diagnostics {
                    capture.drain(&mut *self.session, self.field, None);
                }
                continue;
            } else {
                if self.make_up_field(now) {
                    self.run(false);
                }
                continue;
            }
            if let (Some(start), Some(live)) = (waiting, &mut self.performance) {
                live.idle += start.elapsed();
            }
            if let Some(parts) = self.account.part() {
                parts.wait += self.clock.now().saturating_sub(now);
            }
        }
    }

    fn poll_save(&mut self, now: Duration) -> io::Result<Option<Duration>> {
        if matches!(self.movie.deck, crate::movie::Deck::Editing(_)) {
            return Ok(None);
        }
        self.session.poll_durable();
        // A movie goes on to its last field, also with the console off.
        if !self.movie.playing()
            && let Some(off) = self.session.console_off()
        {
            self.emit(Event::ConsoleOff(off));
        }
        if self.status.rewinding {
            return Ok(None);
        }
        for save in &mut self.saves {
            save.poll(now, &mut *self.session, &self.io.outbox)?;
        }
        if let Some(media) = &mut self.media {
            media.poll(now, &mut *self.session, &self.io.outbox)?;
        }
        self.publish_save_notice();
        self.publish_save_failures();
        let media = self.media.as_ref().and_then(SaveMedia::deadline);
        let saves = self.saves.iter().filter_map(SaveRam::deadline);
        Ok(saves.chain(media).min())
    }

    fn open_pce_saves(&mut self, dir: &Path) -> io::Result<()> {
        open_pce_saves(&mut *self.session, &mut self.saves, dir)?;
        self.pce_save_dir = Some(dir.to_owned());
        Ok(())
    }

    fn load_pce_file(&mut self, bytes: &[u8]) -> Result<(), CommandError> {
        self.settle_save();
        let dir = self
            .pce_save_dir
            .as_ref()
            .ok_or(StateError::Invalid)
            .map_err(CommandError::State)?;
        load_pce_file(&mut *self.session, dir, bytes)
    }

    fn publish_save_failures(&mut self) {
        let failures = self
            .saves
            .iter()
            .map(|save| save.failures)
            .chain(self.media.as_ref().map(SaveMedia::failures))
            .max()
            .unwrap_or_default();
        if self.status.save_failures != failures {
            self.status.save_failures = failures;
            self.publish_status();
        }
    }

    fn publish_save_notice(&mut self) {
        while let Some(effect) = self.session.take_save_notice() {
            self.io.outbox.send(Event::Effect(effect));
        }
        save_media::publish_notices(&mut *self.session, &self.io.outbox);
    }

    fn settle_save(&mut self) {
        for save in self.saves.iter_mut().filter(|save| save.pending) {
            let result = save.wait_pending(&mut *self.session);
            save.report(result, self.clock.now(), &self.io.outbox);
        }
        if let Some(media) = &mut self.media {
            media.settle(self.clock.now(), &mut *self.session, &self.io.outbox);
        }
        self.publish_save_notice();
        self.publish_save_failures();
    }

    fn commit_saves(&mut self) -> io::Result<()> {
        if matches!(self.movie.deck, crate::movie::Deck::Editing(_)) {
            return Ok(());
        }
        let result = commit_saves(
            &mut *self.session,
            &mut self.saves,
            self.media.as_mut(),
            self.clock.now(),
        );
        self.publish_save_notice();
        result
    }

    fn report_core_shutdown(&mut self) -> bool {
        if self.shutdown_reported || !self.session.core_shutdown_requested() {
            return false;
        }
        self.shutdown_reported = true;
        self.pause();
        if let Err(error) = self.commit_saves() {
            self.emit(Event::SaveFailed(error));
        }
        self.publish_status();
        self.emit(Event::ConsoleOff(crate::ConsoleOff::PoweredOff));
        true
    }

    fn close_saves(&mut self, commit: bool) -> io::Result<()> {
        let commit = commit && !matches!(self.movie.deck, crate::movie::Deck::Editing(_));
        let result = close_saves(
            &mut *self.session,
            &mut self.saves,
            self.media.take(),
            commit,
        );
        self.publish_save_notice();
        result
    }

    #[allow(clippy::too_many_lines)] // Command dispatch and pause/diagnostic publication.
    fn admit_commands(&mut self) -> bool {
        loop {
            match self.io.inbox.try_recv() {
                Ok(Message::Command(tag, command)) => {
                    let result = self.command(command);
                    if let Some(capture) = &mut self.diagnostics {
                        capture.drain(&mut *self.session, self.field, None);
                    }
                    self.debug_status();
                    self.publish_status();
                    let damaged =
                        matches!(result, Err(CommandError::Load(GuardError::Restore { .. })));
                    self.emit(Event::Command { tag, result });
                    if damaged {
                        // Only an already offered write can be acknowledged on a damaged session.
                        let _ = self.close_saves(false);
                        return true;
                    }
                }
                Ok(Message::WatchProfile(watch)) => {
                    self.slowdown.watch(watch);
                    self.publish_status();
                }
                Ok(Message::AnswerProfile(offer, live, reply)) => {
                    let result = self.answer_profile(offer, live);
                    self.publish_status();
                    let _ = reply.send(result);
                }
                Ok(Message::Diagnostics(sink)) => {
                    if let Some(machine) = self.session.diagnostic_machine() {
                        machine.set_diagnostics(sink.is_some());
                    }
                    self.diagnostics = sink
                        .map(|sink| Box::new(Capture::new(sink, self.clock.now(), &*self.session)));
                    if let Some(capture) = &mut self.diagnostics {
                        capture.drain(&mut *self.session, self.field, None);
                        capture.audio_band(&*self.session, self.field, self.status.audio.band);
                    }
                }
                Ok(Message::SetVsync(refresh)) => {
                    if self.refresh != refresh {
                        self.refresh = refresh;
                        self.cadence.clear();
                        self.cadence_locked = false;
                        self.anchor(Discontinuity::PacingChanged);
                        self.publish_status();
                    }
                }
                Ok(Message::Presented(ticket, feedback)) => {
                    if self.vsync.presented(ticket, feedback, self.field_period)
                        && let Some((refresh, content)) = self.refresh.zip(self.status.content_rate)
                    {
                        self.vsync.refreshed(
                            self.clock.now(),
                            refresh,
                            content,
                            &mut self.io.video.refresh,
                        );
                    }
                }
                Ok(Message::ReadEvents(reply)) => {
                    let packet = self
                        .session
                        .presenter_session()
                        .and_then(top_session::DebugSession::read_observation);
                    let _ = reply.send(packet);
                }
                Ok(Message::Device(path, reply)) => {
                    let _ = reply.send(crate::read_device(self.session.core().ports(), path));
                }
                Ok(Message::HostedSnapshot(reply)) => {
                    let _ = reply.send(self.session.hosted_snapshot());
                }
                Ok(Message::HostedMemory(read)) => {
                    read(self.session.hosted_achievement_memory());
                }
                Ok(Message::Inspect(read)) => {
                    let inspected = crate::Inspected::of(&mut *self.session, &self.io.content);
                    let probe = crate::session::debug_probe(self.session.core()).ok();
                    read(probe.map(|probe| &*probe), inspected);
                }
                Ok(Message::Mld(operation)) => {
                    let idle = self.movie.idle();
                    operation(self.session.mld().filter(|_| idle));
                    self.debug_status();
                    self.publish_status();
                }
                Ok(Message::Debug(operation)) => {
                    let before = self.compared_machine();
                    let modified = self.status.debug_modified;
                    let probe = if self.movie.editing() {
                        Err(MovieRefusal::Active.into())
                    } else if self.status.paused && !self.status.rewinding {
                        self.probe()
                    } else {
                        Err(CommandError::MustBePaused)
                    };
                    operation(probe);
                    self.debug_status();
                    let after = self.compared_machine();
                    // Inside a field a machine can be without a hash.
                    let hashed = matches!(after, Some((Some(_), _)));
                    let marked = self.status.debug_modified && !modified;
                    if after != before || (marked && !hashed) {
                        self.movie.written();
                    }
                    self.publish_status();
                }
                Ok(Message::CommitSave(reply)) => {
                    let result = if self.status.rewinding
                        && (!self.saves.is_empty() || self.media.is_some())
                    {
                        Err(io::Error::new(
                            io::ErrorKind::WouldBlock,
                            "rewind is active",
                        ))
                    } else {
                        self.commit_saves()
                    };
                    let _ = reply.send(result);
                }
                Ok(Message::Hold(reply)) => {
                    // Read in command order: what the commands before the
                    // hold left, not what the host last saw in the status.
                    let running = !self.status.paused;
                    if running || self.status.rewinding {
                        self.pause();
                        self.publish_status();
                    }
                    let result = self.commit_saves();
                    if result.is_err() && running {
                        self.resume();
                        self.publish_status();
                    }
                    let _ = reply.send(result.map(|()| running));
                }
                Ok(Message::StartGdb {
                    addr,
                    config,
                    reply,
                }) => {
                    let result = if self.movie.playing() {
                        Err(MovieRefusal::Active.into())
                    } else {
                        self.start_gdb(addr, config)
                    };
                    self.debug_status();
                    self.publish_status();
                    let _ = reply.send(result);
                }
                Ok(Message::StopGdb(reply)) => {
                    self.stop_gdb(true);
                    self.debug_status();
                    self.publish_status();
                    let _ = reply.send(Ok(()));
                }
                Ok(Message::SerializeAchievementProgress(reply)) => {
                    let _ = reply.send(self.serialize_achievement_progress());
                }
                Ok(Message::DeserializeAchievementProgress(bytes)) => {
                    self.deserialize_achievement_progress(&bytes);
                }
                Ok(Message::Shutdown(_)) | Err(mpsc::TryRecvError::Disconnected) => return true,
                Err(mpsc::TryRecvError::Empty) => return false,
            }
        }
    }

    fn record_performance(&mut self, sink: Option<crate::performance::recording::Sink>) {
        self.recording = sink;
        if self.recording.is_some() && self.performance.is_none() {
            self.performance = Some(crate::performance::Live::default());
        }
    }

    fn palette(&mut self, edit: top_session::PaletteEdit) -> Result<(), CommandError> {
        self.set_rewinding(false);
        self.session.edit_palette(edit).map_err(CommandError::Debug)
    }

    fn cheats_command(&mut self, patches: top_cheats::Patches) -> Reply {
        // A Hardcore hook can hold the gate even on a session without a
        // native claim. Refuse before changing rewind or recording an event.
        if self.integrity_active() {
            return Reply::Cheats(top_cheats::Support::NONE);
        }
        let cut = self.session.cut();
        let event = self.movie.recorder().map(|_| HostEvent {
            at: None,
            kind: HostEventKind::Cheats {
                codes: patches.patches().map(|patch| patch.to_string()).collect(),
            },
        });
        let support = self.set_cheats(patches);
        self.reopen_rewind();
        if support != top_cheats::Support::NONE
            && let (Some(recorder), Some(event)) = (self.movie.recorder(), event)
        {
            recorder.input(SEAT, cut, event);
        }
        Reply::Cheats(support)
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        self.set_rewinding(false);
        let support = self.session.set_cheats(patches.clone());
        if support != top_cheats::Support::NONE {
            self.cheats = Some(Cheats::Patches(patches));
        }
        support
    }

    fn set_gba_cheats(
        &mut self,
        program: Box<top_cheats::gba::Program>,
    ) -> Result<(), CommandError> {
        self.set_rewinding(false);
        self.session
            .set_gba_cheats(&program)
            .map_err(CommandError::Debug)?;
        self.cheats = Some(Cheats::Gba(program));
        Ok(())
    }

    /// The machine keeps this list in its state, so a rewind history that goes
    /// back over the change stays good.
    fn gba_cheats_command(
        &mut self,
        program: Box<top_cheats::gba::Program>,
    ) -> Result<(), CommandError> {
        let cheats = Cheats::Gba(program.clone());
        if self.integrity_active() {
            let nothing = cheats.is_empty() && self.cheats.as_ref().is_none_or(Cheats::is_empty);
            return if nothing {
                Ok(())
            } else {
                Err(CommandError::Debug(DebugError::Refused))
            };
        }
        let cut = self.session.cut();
        self.set_gba_cheats(program)?;
        if let Some(recorder) = self.movie.recorder() {
            let codes = cheats.codes();
            let kind = HostEventKind::Cheats { codes };
            recorder.input(SEAT, cut, HostEvent { at: None, kind });
        }
        Ok(())
    }

    /// Carry out the list of an event. An empty one does not say its kind.
    fn admit_cheats(&mut self, cheats: Cheats) -> Result<(), EventError> {
        let none = cheats.is_empty();
        let patches = match cheats {
            Cheats::Gba(program) => {
                return self
                    .set_gba_cheats(program)
                    .map_err(|_| EventError::Unsupported);
            }
            Cheats::Patches(patches) => patches,
        };
        if none {
            match self.set_gba_cheats(Box::default()) {
                Err(CommandError::Debug(DebugError::Unsupported)) => {}
                other => return other.map_err(|_| EventError::Unsupported),
            }
        }
        let support = self.set_cheats(patches);
        self.reopen_rewind();
        if support == top_cheats::Support::NONE {
            Err(EventError::Unsupported)
        } else {
            Ok(())
        }
    }

    /// Put the host's cheats back over a restored state. They are session
    /// input: the state does not choose them, even where its bytes carry a
    /// set, as on the GBA.
    ///
    /// Every other session holds its patches outside the state, so a rewind
    /// step cannot change them. Those are not sent again on one: installing a
    /// set clears the rewind history of the XEGS and the Game Boy.
    ///
    /// While a movie is active, the GBA state is one of its timeline and holds
    /// the list of that place in the log. To queue it again would change the
    /// machine. The same goes for the state a movie starts from (`play`).
    fn resend_cheats(&mut self, reason: Discontinuity) {
        match &self.cheats {
            Some(Cheats::Gba(_)) if !self.movie.idle() => {}
            Some(Cheats::Gba(program)) => {
                // The same cartridge took this list before.
                if let Err(error) = self.session.set_gba_cheats(program) {
                    crate::diagnostic_log(&format!("cheats after a load: {error:?}"));
                }
            }
            Some(Cheats::Patches(patches)) if reason != Discontinuity::Rewind => {
                self.session.set_cheats(patches.clone());
            }
            // On a rewind step: the set did not change, and sending it again
            // would end the rewind it is part of on the sessions named above.
            Some(Cheats::Patches(_)) | None => {}
        }
    }

    /// Each strip is an event of its own, so a movie holds the ones that the
    /// machine took and no other.
    fn swipe_gba_cards(
        &mut self,
        cards: &[top_session::gba::cards::Swipe],
    ) -> Result<(), CommandError> {
        if self.integrity_active() {
            return Err(CommandError::Debug(DebugError::Refused));
        }
        self.set_rewinding(false);
        for card in cards {
            self.session
                .attach_gba_card(card)
                .map_err(CommandError::Debug)?;
            let top_core::gba::CardId { len, sha256 } = card.id();
            let kind = HostEventKind::GbaCardSwipe {
                seat: 0,
                len,
                sha256,
            };
            self.input(HostEvent { at: None, kind })?;
        }
        Ok(())
    }

    /// Carries out a command for the cabinet or for the card slot of a Neo Geo.
    fn neogeo_cabinet(
        &mut self,
        action: crate::NeoGeoCabinetAction,
    ) -> Result<Reply, CommandError> {
        let (kind, card) = match self.session.neogeo_cabinet(action)? {
            CabinetStep::Done(reply) => return Ok(reply),
            CabinetStep::Event(kind) => (kind, None),
            CabinetStep::Card(kind, card) => (kind, Some(card)),
        };
        self.input(HostEvent { at: None, kind })?;
        if let Some(card) = card {
            self.session.neogeo_track_card(*card);
        }
        Ok(Reply::Done)
    }

    /// Puts a unit in with the bytes of its file, or those that this session
    /// still has of it (ADR-0070 U8 and U10).
    fn insert_unit(&mut self, unit: &Unit) -> Result<(), CommandError> {
        let unsupported = || CommandError::Input(EventError::Unsupported);
        self.set_rewinding(false);
        let now = self.clock.now();
        let found = match &mut self.media {
            Some(media) => media
                .open_unit(unit, now, &mut *self.session, &self.io.outbox)
                .map_err(CommandError::Io)?,
            // A session without files keeps what left it on the shelf only.
            None => Attached::default(),
        };
        let key = SaveKey::Unit(unit.tag);
        let prepared = match self.session.prepare_unit(unit, &found, save_media::utc()) {
            Ok(prepared) => prepared,
            Err(error) => {
                if let Some(media) = &mut self.media {
                    let _ = media.refused(unit.tag, &mut *self.session);
                }
                return Err(CommandError::Io(error));
            }
        };
        let image = {
            let Some(set) = self.session.saves() else {
                if let Some(media) = &mut self.media {
                    let _ = media.refused(unit.tag, &mut *self.session);
                }
                return Err(unsupported());
            };
            set.shelve(prepared.image.into())
        };
        let result = self.input(HostEvent {
            at: None,
            kind: HostEventKind::Insert {
                path: unit.at.at,
                device: unit.device,
                medium: unit.tag,
                image,
                protected: unit.protected,
                away: prepared.away,
            },
        });
        if result.is_ok() {
            if let (Some(why), Some(set)) = (found.detached, self.session.saves()) {
                set.detach(key, why);
            }
        } else if let Some(media) = &mut self.media {
            // Only a save thread that is gone fails here, and the next poll says so.
            let _ = media.refused(unit.tag, &mut *self.session);
        }
        result
    }

    /// Gives a detached medium its file again. The next poll writes it, and a
    /// file that another session still has detaches it once more.
    fn keep_save(&mut self, id: top_host_api::SaveId) -> Result<(), CommandError> {
        let unsupported = || CommandError::State(StateError::Unsupported);
        let has_media = self.media.is_some();
        let revision = {
            let set = self.session.saves().ok_or_else(unsupported)?;
            let image = set.image(id).ok_or_else(unsupported)?.to_vec();
            if set.detached(id).is_none() {
                return Ok(());
            }
            if !(has_media && set.keep(id, &image)) {
                return Err(unsupported());
            }
            set.revision(id)
        };
        if let Some(revision) = revision {
            self.session.save_kept(id, revision);
        }
        Ok(())
    }

    fn capture_palette_pixels(&mut self, enable: bool) -> Result<(), CommandError> {
        self.session
            .presenter_session()
            .ok_or(CommandError::Debug(DebugError::Unsupported))?
            .capture_palette_pixels(enable)
            .map_err(CommandError::Debug)
    }

    fn hook_hardcore(&self) -> bool {
        self.io
            .achievement_hook
            .as_ref()
            .is_some_and(|hook| hook.is_hardcore())
    }

    fn integrity_active(&mut self) -> bool {
        self.session.debugger_status().0 || self.hook_hardcore()
    }

    fn poll_achievements_idle(&mut self, now: Duration) -> Option<Duration> {
        let hook = self.io.achievement_hook.as_mut()?;
        if !self.status.paused {
            self.achievement_idle_due = None;
            return None;
        }
        let due = self
            .achievement_idle_due
            .get_or_insert_with(|| now.saturating_add(ACHIEVEMENT_IDLE_INTERVAL));
        if now >= *due {
            hook.on_idle();
            *due = now.saturating_add(ACHIEVEMENT_IDLE_INTERVAL);
        }
        Some(*due)
    }

    /// Captures Softcore achievement progress as opaque sidecar bytes without
    /// altering core savestate bytes. Returns `None` while integrity/Hardcore
    /// mode is active or no hook is attached.
    pub(crate) fn serialize_achievement_progress(&mut self) -> Option<Vec<u8>> {
        if self.integrity_active() {
            return None;
        }
        self.io
            .achievement_hook
            .as_mut()
            .and_then(|hook| hook.serialize_progress())
    }

    /// Restores Softcore achievement progress from opaque sidecar bytes.
    /// Ignored while integrity/Hardcore mode is active or no hook is attached.
    pub(crate) fn deserialize_achievement_progress(&mut self, bytes: &[u8]) {
        if self.integrity_active() {
            return;
        }
        if let Some(hook) = self.io.achievement_hook.as_mut() {
            hook.deserialize_progress(bytes);
        }
    }

    fn set_integrity(&mut self, enabled: bool) -> Result<(), CommandError> {
        self.session
            .set_integrity_mode(enabled)
            .map_err(CommandError::Debug)?;
        self.set_rewinding(false);
        if enabled {
            self.stepping = None;
            if self.session.pce_session().is_some() {
                self.stop_gdb(true);
            } else if let Some(gdb) = &mut self.live_gdb {
                gdb.on_rules_detached();
            }
        }
        self.configure_rewind();
        Ok(())
    }

    fn capture_events(&mut self, id: Option<u64>) -> Result<Reply, CommandError> {
        use top_host_api::observe::{CapturePlan, CategoryMask, JOURNAL_BYTES};
        let native = self
            .session
            .presenter_session()
            .ok_or(CommandError::Debug(DebugError::Unsupported))?;
        if let Some(id) = id {
            if native.integrity_mode() {
                return Err(CommandError::Debug(DebugError::Refused));
            }
            native
                .attach_observation_with(
                    id,
                    CapturePlan {
                        categories: CategoryMask::ALL,
                        ..CapturePlan::DEFAULT
                    },
                    JOURNAL_BYTES,
                )
                .map_err(|_| CommandError::Debug(DebugError::Unavailable))?;
            self.status.event_version = Some((0, 0, 0));
            return Ok(Reply::EventSymbols(Arc::new(native.symbols().clone())));
        }
        native.detach_observation();
        self.status.event_version = None;
        Ok(Reply::Done)
    }

    fn pce_save(
        &mut self,
        store: top_session::pce::PceSaveStore,
        image: Option<&[u8]>,
    ) -> Result<Reply, CommandError> {
        let unsupported = || CommandError::State(StateError::Unsupported);
        if image.is_some() && self.integrity_active() {
            return Err(CommandError::State(StateError::Refused));
        }
        let pce = self.session.pce_session().ok_or_else(unsupported)?;
        if let Some(bytes) = image {
            pce.replace_save(store, bytes).map_err(|_| unsupported())?;
            Ok(Reply::Done)
        } else {
            pce.export_save(store)
                .map(|bytes| Reply::State(bytes.to_vec()))
                .ok_or_else(unsupported)
        }
    }

    fn cd_bram(&mut self, image: Option<&[u8]>) -> Result<Reply, CommandError> {
        if let Some(bytes) = image {
            self.session
                .import_cd_bram(bytes)
                .map_err(CommandError::Debug)?;
            Ok(Reply::Done)
        } else {
            self.session
                .export_cd_bram()
                .map(|bytes| Reply::State(bytes.to_vec()))
                .ok_or(CommandError::State(StateError::Unsupported))
        }
    }

    /// The machine stands where a state file put it.
    fn after_load(&mut self) {
        self.settle_save();
        self.status.rewinding = false;
        self.loaded(Discontinuity::Load);
        self.capture_rewind();
        self.reopen_rewind();
    }

    fn update_input(&mut self, update: impl FnOnce(&mut crate::input::Input)) {
        if let Some(input) = &mut self.io.input {
            update(input);
        }
    }

    #[allow(clippy::too_many_lines)] // Dispatch commands at the runtime's admission boundary.
    fn command(&mut self, command: Command) -> Result<Reply, CommandError> {
        if matches!(command, Command::SetIntegrityMode(true)) {
            admit_hardcore(&mut *self.session, &self.io.content).map_err(CommandError::Debug)?;
        }
        self.enter(&command)?;
        match command {
            Command::Movie(command) => return self.movie_command(command),
            Command::CaptureEvents(id) => return self.capture_events(id),
            Command::NativeCapture => {
                return Ok(Reply::NativeCapture(
                    self.session.native_capture().map(|f| Box::new(f.into())),
                ));
            }
            Command::SetCheats(patches) => {
                return Ok(self.cheats_command(patches));
            }
            Command::SetGbaCheats(program) => self.gba_cheats_command(program)?,
            Command::SwipeGbaCards(cards) => self.swipe_gba_cards(&cards)?,
            Command::InsertUnit(unit) => self.insert_unit(&unit)?,
            Command::ExportSave(id) => {
                return self
                    .session
                    .saves()
                    .and_then(|set| set.image(id))
                    .map(|image| Reply::State(image.to_vec()))
                    .ok_or(CommandError::State(StateError::Unsupported));
            }
            Command::ReadClocks => return Ok(Reply::Clocks(self.session.clock_readings())),
            Command::KeepSave(id) => self.keep_save(id)?,
            Command::Palette(edit) => self.palette(edit)?,
            Command::CapturePalettePixels(enable) => self.capture_palette_pixels(enable)?,
            Command::CapturePcfxAudioCd(enable) => self
                .probe()?
                .set_pcfx_audio_cd_tracking(enable)
                .map_err(CommandError::Debug)?,
            Command::Performance(open) => {
                self.performance = (open || self.recording.is_some()).then(Default::default);
                self.session.capture_jag_load(open);
            }
            Command::RecordPerformance(sink) => self.record_performance(sink),
            Command::Pause => return self.pause_command(false),
            Command::UserPause => return self.pause_command(true),
            Command::NoticePause => return self.notice_pause(),
            Command::Resume if self.shutdown_reported => {
                return Err(CommandError::Input(EventError::Refused));
            }
            Command::Resume => self.resume(),
            Command::SetBindings(bindings) => {
                self.update_input(|input| input.set_bindings(bindings));
            }
            Command::SetSeatBindings { seats, bindings } => {
                self.update_input(|input| input.set_seat_bindings(seats, bindings));
            }
            Command::ConfigureInput(bindings, profiles) => {
                self.update_input(|input| input.configure(bindings, profiles));
            }
            Command::FastForward(enabled) => {
                self.set_fast_forward(enabled.then_some(self.io.playback.fast_forward_speed));
            }
            Command::SetMasterVolume(volume) => self.audio.set_volume(volume),
            Command::SetAudioBufferTarget(target) => {
                self.audio.set_buffer_target(target);
                self.report_audio();
            }
            Command::SetPlayback(playback) => self.set_playback(playback),
            Command::RewindHold(enabled) => self.rewind_hold(enabled)?,
            Command::Input(event) => self.input(event)?,
            Command::SetPortDevice { port, device } => self.input(HostEvent {
                at: None,
                kind: HostEventKind::PortDevice { port, device },
            })?,
            Command::Console(action) => self.update_input(|input| input.console_action(action)),
            Command::PanelKeys { path, down } => {
                self.update_input(|input| input.set_panel_keys(path, down));
            }
            Command::SetControl {
                path,
                control,
                value,
            } => {
                self.update_input(|input| input.set_control(path, control, value));
            }
            Command::NeoGeoCabinet(action) => return self.neogeo_cabinet(action),
            Command::ExportCdBram => return self.cd_bram(None),
            Command::ImportCdBram(bytes) => return self.cd_bram(Some(&bytes)),
            Command::ExportPceSave(store) => return self.pce_save(store, None),
            Command::ImportPceSave(store, bytes) => return self.pce_save(store, Some(&bytes)),
            Command::ExportPcfxCard => {
                return self
                    .session
                    .export_pcfx_card()
                    .map(|bytes| Reply::State(bytes.to_vec()))
                    .ok_or(CommandError::State(StateError::Unsupported));
            }
            Command::Save { label } => {
                return self.save_state(&label);
            }
            Command::Load(bytes) => {
                if self.integrity_active() {
                    return Err(CommandError::Load(GuardError::Load(StateError::Refused)));
                }
                self.load_state(&bytes)?;
            }
            Command::UndoLoad => {
                if self.integrity_active() {
                    return Err(CommandError::State(StateError::Refused));
                }
                self.session.undo_user_load().map_err(CommandError::State)?;
                self.loaded_thumb = None;
                self.after_load();
            }
            Command::Rewind { fields } => {
                if self.integrity_active() {
                    return Err(CommandError::State(StateError::Refused));
                }
                self.restore_rewind(fields).map_err(CommandError::State)?;
                self.settle_save();
                self.anchor(Discontinuity::Rewind);
            }
            Command::RunField => {
                if self.shutdown_reported {
                    return Err(CommandError::State(StateError::Refused));
                }
                // A verification may be stepped by whole fields. They are the
                // same ones that it runs by itself.
                if self.integrity_active() && self.movie.hold().is_none() {
                    return Err(CommandError::Debug(DebugError::Refused));
                }
                if !self.status.paused || self.status.rewinding {
                    return Err(CommandError::MustBePaused);
                }
                self.run(true);
            }
            Command::SetIntegrityMode(enabled) => self.set_integrity(enabled)?,
            Command::Workspace(action) => {
                if self.status.rewinding || (action.requires_pause() && !self.status.paused) {
                    return Err(CommandError::MustBePaused);
                }
                let applied = action.apply(self.probe()?);
                // Also after an error: part of the edit may have been made.
                self.reopen_rewind();
                applied.map_err(CommandError::Debug)?;
            }
            Command::TrackLastWriter(enabled) => self
                .probe()?
                .set_last_writer_tracking(enabled)
                .map_err(CommandError::Debug)?,
            Command::SetKDebugConsole(enabled) => self
                .probe()?
                .set_kdebug_console(enabled)
                .map_err(CommandError::Debug)?,
            Command::ClearKDebugConsole => self
                .probe()?
                .clear_kdebug_console()
                .map_err(CommandError::Debug)?,
            Command::BreakAtLabel(label) => {
                return self
                    .probe()?
                    .break_at_label(&label)
                    .map(Reply::Rule)
                    .map_err(CommandError::Debug);
            }
            Command::SetRule(rule) => {
                return self
                    .probe()?
                    .set_rule(rule)
                    .map(Reply::Rule)
                    .map_err(CommandError::Debug);
            }
            Command::ReplaceRule(id, rule) => {
                return self
                    .probe()?
                    .replace_rule(id, rule)
                    .map(Reply::Rule)
                    .map_err(CommandError::Debug);
            }
            Command::ClearRule(id) => {
                self.probe()?.clear_rule(id).map_err(CommandError::Debug)?;
                if self.stepping.is_some_and(|(step, _)| step == id) {
                    self.stepping = None;
                }
            }
            Command::Step(unit) => {
                if self.integrity_active() {
                    return Err(CommandError::Debug(DebugError::Refused));
                }
                let id = self.probe()?.step(unit).map_err(CommandError::Debug)?;
                self.stepping = Some((id, unit));
                self.resume();
                return Ok(Reply::Rule(id));
            }
            Command::StartGdb { addr, config } => {
                return self.start_gdb(addr, config).map(Reply::Gdb);
            }
            Command::StopGdb => self.stop_gdb(true),
        }
        Ok(Reply::Done)
    }

    fn start_gdb(
        &mut self,
        addr: std::net::SocketAddr,
        config: crate::gdb::GdbConfig,
    ) -> Result<std::net::SocketAddr, CommandError> {
        if self.hook_hardcore() || self.session.core().local_play_only() {
            return Err(CommandError::Debug(DebugError::Refused));
        }
        let target = self
            .session
            .gdb_target()
            .ok_or(CommandError::Debug(DebugError::Unsupported))?;
        if !target.permits_gdb() {
            return Err(CommandError::Debug(DebugError::Refused));
        }
        let gdb = crate::gdb::LiveGdb::bind(addr, config).map_err(CommandError::Io)?;
        let bound = gdb.local_addr().map_err(CommandError::Io)?;
        if let Some(mut previous) = self.live_gdb.replace(gdb)
            && let Some(session) = self.session.gdb_target()
        {
            previous.shutdown(session);
        }
        self.status.gdb_addr = Some(bound);
        if std::mem::take(&mut self.gdb_paused) && self.status.paused {
            self.resume();
        }
        Ok(bound)
    }

    fn stop_gdb(&mut self, resume_if_paused: bool) {
        if let Some(mut gdb) = self.live_gdb.take() {
            if let Some(session) = self.session.gdb_target() {
                gdb.shutdown(session);
            }
            self.status.gdb_addr = None;
            let was_gdb_paused = std::mem::take(&mut self.gdb_paused);
            if resume_if_paused && was_gdb_paused && self.status.paused {
                self.resume();
            }
        }
    }

    fn gdb_stepping(&self) -> bool {
        self.live_gdb
            .as_ref()
            .is_some_and(crate::gdb::LiveGdb::is_stepping)
    }

    fn poll_gdb(&mut self) {
        let Some(mut gdb) = self.live_gdb.take() else {
            return;
        };
        let running = !self.status.paused;
        let poll = self
            .session
            .gdb_target()
            .map(|session| gdb.poll(session, running));
        self.live_gdb = Some(gdb);
        let Some(poll) = poll else {
            return;
        };
        if poll.dirty {
            self.reopen_rewind();
        }
        let mut changed = poll.dirty;
        match poll.event {
            crate::gdb::live::LiveEvent::None => {}
            crate::gdb::live::LiveEvent::Pause => {
                if self.status.rewinding {
                    self.set_rewinding(false);
                }
                if !self.status.paused {
                    if let Some(probe) = self.session.core().probe() {
                        let _ = probe.pause();
                    }
                    self.pause();
                    self.gdb_paused = true;
                }
                changed = true;
            }
            crate::gdb::live::LiveEvent::Resume { .. } => {
                self.gdb_paused = false;
                self.resume();
                changed = true;
            }
            crate::gdb::live::LiveEvent::Detached => {
                if std::mem::take(&mut self.gdb_paused) && self.status.paused {
                    self.resume();
                }
                changed = true;
            }
            crate::gdb::live::LiveEvent::Killed => {
                // Transfer pause ownership to the user without quitting or crashing.
                if self.status.rewinding {
                    self.set_rewinding(false);
                }
                if !self.status.paused {
                    if let Some(probe) = self.session.core().probe() {
                        let _ = probe.pause();
                    }
                    self.pause();
                }
                self.gdb_paused = false;
                changed = true;
            }
        }
        if changed {
            self.debug_status();
            self.publish_status();
        }
    }

    fn on_gdb_stop(&mut self, reason: &top_host_api::StopReason) {
        let Some(mut gdb) = self.live_gdb.take() else {
            return;
        };
        let outcome = self
            .session
            .gdb_target()
            .map(|session| gdb.on_stop(session, reason));
        self.live_gdb = Some(gdb);
        match outcome {
            Some(crate::gdb::live::StopOutcome::Delivered) => {
                self.gdb_paused = true;
            }
            Some(crate::gdb::live::StopOutcome::Disconnected) => {
                self.gdb_paused = false;
            }
            Some(crate::gdb::live::StopOutcome::Ignored) | None => {}
        }
    }

    fn set_port_device(&mut self, port: u32, device: u32) -> Result<(), EventError> {
        self.session
            .set_port_device(port, device)
            .map_err(|error| match error {
                ControlError::Invalid | ControlError::Unsupported => EventError::Unsupported,
                ControlError::Refused => EventError::Refused,
            })
    }

    fn observe_devices(&mut self) {
        if let Some(input) = &mut self.io.input {
            let ports = self.session.core().ports();
            input.observe_devices([ports.device(0), ports.device(1)]);
        }
    }

    fn input(&mut self, event: HostEvent) -> Result<(), CommandError> {
        let recording = self.movie.recorder().is_some();
        if recording && self.session.starts_again(&event.kind) {
            return Err(MovieRefusal::Restart.into());
        }
        let copy = recording.then(|| event.clone());
        let cut = self.session.cut();
        self.admit(event, Source::Live)
            .map_err(CommandError::Input)?;
        if let (Some(recorder), Some(event)) = (self.movie.recorder(), copy) {
            recorder.input(SEAT, cut, event);
        }
        Ok(())
    }

    /// Carry out an event that changes at the boundary where the session stands
    /// and is not for its queue. `None` for any other event.
    fn admit_here(&mut self, event: &HostEvent, source: Source) -> Option<Result<(), EventError>> {
        let under_claim = source == Source::Log && self.movie.hold().is_some();
        let here = event.at.is_none_or(|at| at == self.session.cut());
        match &event.kind {
            HostEventKind::PortDevice { .. } | HostEventKind::Cheats { .. } if !here => {
                Some(Err(EventError::Unsupported))
            }
            HostEventKind::PortDevice { port, device } => {
                let plugged = if under_claim {
                    self.feed(event.clone(), source)
                } else {
                    self.set_port_device(*port, *device)
                };
                if plugged.is_ok() {
                    self.observe_devices();
                    self.reopen_rewind();
                }
                Some(plugged)
            }
            // None were on at the start, and the movie turns none on.
            HostEventKind::Cheats { codes } if under_claim => Some(if codes.is_empty() {
                Ok(())
            } else {
                Err(EventError::Refused)
            }),
            HostEventKind::Cheats { .. } if self.integrity_active() => {
                Some(Err(EventError::Refused))
            }
            HostEventKind::Cheats { codes } => Some(match Cheats::parse(codes) {
                Some(cheats) => self.admit_cheats(cheats),
                None => Err(EventError::Unsupported),
            }),
            _ => None,
        }
    }

    /// Give an event to the session: a record of a movie under the claim with
    /// the hold of the claim, and everything else as live input.
    fn feed(&mut self, event: HostEvent, source: Source) -> Result<(), EventError> {
        let hold = match source {
            Source::Live => None,
            Source::Log => self.movie.hold(),
        };
        let Some(hold) = hold else {
            return self.session.core().push_event(event);
        };
        let gate = self.session.verify_gate().ok_or(EventError::Refused)?;
        gate.feed_verified(hold, event)
    }

    /// Hand an event to the machine and update what follows it.
    fn admit(&mut self, event: HostEvent, source: Source) -> Result<(), EventError> {
        if let Some(result) = self.admit_here(&event, source) {
            return result;
        }
        let redraw = matches!(&event.kind, HostEventKind::Option { key, .. }
            if self.session.core().options().redraws_held_picture(key));
        let port_change = matches!(&event.kind, HostEventKind::Option { key,.. }
            if top_session::PAD_KEYS.contains(&key.as_str())
                || top_session::SMS_PORT_KEYS.contains(&key.as_str())
                || top_session::A2600_PORT_KEYS.contains(&key.as_str())
                || top_session::a7800::A7800_PORT_KEYS.contains(&key.as_str())
                || top_session::SNES_PORT_KEYS.contains(&key.as_str())
                || top_session::NES_PORT_KEYS.contains(&key.as_str()));
        let reset = matches!(event.kind, HostEventKind::Reset(_))
            && event.at.is_none_or(|at| at == self.session.cut());
        let disc_index = match event.kind {
            HostEventKind::DiscIndex(index) => Some(index),
            _ => None,
        };
        let buttons = self
            .diagnostics
            .as_ref()
            .and_then(|_| Buttons::from_event(&event.kind));
        let axes = self
            .diagnostics
            .as_ref()
            .and_then(|_| Axes::from_event(self.session.core().ports(), &event.kind));
        let device_change = matches!(
            event.kind,
            HostEventKind::Option { .. } | HostEventKind::Attach { .. }
        );
        let unit_change = match event.kind {
            HostEventKind::Insert { .. } => true,
            HostEventKind::Attach { path, .. } => {
                self.session.saves().is_some_and(|set| set.has_unit(path))
            }
            _ => false,
        };
        let before = self.session.cut();
        self.feed(event, source)?;
        if unit_change {
            self.end_rewind_history();
        } else if device_change {
            // A session can also drop its cuts when an option or a parent
            // port changes a save unit in a socket (ADR-0070 U13).
            self.reopen_rewind();
        }
        if self.session.cut().edge < before.edge {
            // A power switch that starts the time again. The cuts of the
            // movie before it would be taken for those after it.
            self.movie.forget();
        }
        if redraw && let Some(frame) = self.session.video_view_picture() {
            let frame = self.io.video.copy(frame);
            // A reprojected picture can replace a pending paced field. Its
            // acknowledgement still releases the same field's pacing wait.
            let ticket = self.vsync.awaiting_present().then_some(self.ticket);
            self.io.video.post(
                Picture::Frame(FramePacket::Software(frame)),
                self.session.active_lines(),
                ticket,
            );
            self.status.pictures = self.io.video.activity();
        }
        if let Some(capture) = &mut self.diagnostics {
            if reset || port_change {
                capture.clear_input();
            }
            if let Some(buttons) = buttons {
                capture.buttons(buttons);
            }
            if let Some(axes) = axes {
                capture.axes(&axes);
            }
        }
        if port_change {
            self.observe_devices();
        }
        if reset {
            self.loaded_thumb = None;
            if let Some(input) = &self.io.input {
                input.clear_gun_pulses();
            }
            self.set_rewinding(false);
            self.rewind_status();
            if let Some(hook) = self.io.achievement_hook.as_mut() {
                hook.on_reset();
            }
        }
        if let Some(index) = disc_index
            && let Some(hook) = self.io.achievement_hook.as_mut()
        {
            hook.on_media_changed(index);
        }
        Ok(())
    }

    fn set_playback(&mut self, playback: PlaybackConfig) {
        let old = std::mem::replace(&mut self.io.playback, playback);
        if playback.rewind_enabled != old.rewind_enabled
            || playback.rewind_seconds != old.rewind_seconds
            || playback.rewind_bytes != old.rewind_bytes
        {
            self.rewind_guard = CaptureGuard::default();
            self.status.rewind_state = RewindState::Off;
            self.configure_rewind();
        }
        self.set_fast_forward(
            self.status
                .fast_forward
                .map(|_| playback.fast_forward_speed),
        );
    }

    fn set_fast_forward(&mut self, speed: Option<FastForwardSpeed>) {
        if self.status.fast_forward != speed {
            self.status.fast_forward = speed;
            self.anchor(Discontinuity::PacingChanged);
        }
    }

    /// While a playback is compared, all that a probe can change of it: the
    /// machine, and the freezes that write to it in later fields. The cheats of
    /// the movie also mark the session as modified, so that mark says less.
    fn compared_machine(&mut self) -> Option<(Option<u64>, Vec<top_host_api::FreezeEntry>)> {
        self.movie.compares().then(|| {
            let state = self.session.state_hash().ok();
            let probe = self.session.core().probe();
            (state, probe.map_or_else(Vec::new, |probe| probe.freezes()))
        })
    }

    fn probe(&mut self) -> Result<&mut dyn Probe, CommandError> {
        if self.integrity_active() {
            return Err(CommandError::Debug(DebugError::Refused));
        }
        crate::session::debug_probe(self.session.core()).map_err(CommandError::Debug)
    }

    fn pause_command(&mut self, user: bool) -> Result<Reply, CommandError> {
        if user
            && self.integrity_active()
            && let Some(hook) = self.io.achievement_hook.as_mut()
            && let Err(frames_remaining) = hook.can_pause()
        {
            return Err(CommandError::PauseRateLimited { frames_remaining });
        }
        // A boundary without a picture (load/undo) must not advance.
        // A resumed partial debugger field still needs to finish for UserPause.
        if user
            && !self.status.paused
            && !self.status.rewinding
            && self
                .session
                .presenter_session()
                .is_some_and(|s| !s.at_field_boundary())
        {
            self.run(true);
        }
        let cut = match self.session.core().probe() {
            Some(probe) => probe.pause().map_err(CommandError::Debug)?,
            None => self.session.cut(),
        };
        if self
            .stepping
            .is_some_and(|(_, unit)| unit.navigation_cpu().is_some())
        {
            self.stepping = None;
        }
        self.gdb_paused = false;
        if let Some(mut gdb) = self.live_gdb.take() {
            if let Some(session) = self.session.gdb_target() {
                gdb.on_external_pause(session);
            }
            self.live_gdb = Some(gdb);
        }
        self.pause_playback(user && !self.status.rewinding);
        Ok(Reply::Paused(cut))
    }

    /// Commands run in order, so this reads the state the player's earlier
    /// pause or resume left, and says whether this command made the pause.
    fn notice_pause(&mut self) -> Result<Reply, CommandError> {
        let running = !self.status.paused;
        self.pause_command(true)?;
        Ok(Reply::NoticePaused(running))
    }

    fn pause(&mut self) {
        self.pause_playback(false);
    }

    fn pause_playback(&mut self, drain: bool) {
        self.status.rewinding = false;
        self.status.paused = true;
        if let Some(input) = &self.io.input {
            input.set_suspended(true);
        }
        self.vsync = VsyncPacer::default();
        if drain {
            self.audio.pause_after_pending();
        } else {
            self.audio.discontinuity(true);
        }
        self.report_audio();
        self.status.deadline = None;
        self.status.speed = 0.0;
    }

    fn resume(&mut self) {
        self.gdb_paused = false;
        self.status.rewinding = false;
        self.status.paused = false;
        if let Some(input) = &self.io.input {
            input.set_suspended(false);
        }
        self.anchor(Discontinuity::Resume);
    }

    fn loaded(&mut self, reason: Discontinuity) {
        if self.session.mld_status().is_some() {
            self.io.video.discard_pending();
            self.io
                .video
                .post(Picture::Frame(FramePacket::Blank), None, None);
        }
        self.timeline_changed(reason);
        self.anchor(reason);
    }

    fn timeline_changed(&mut self, reason: Discontinuity) {
        self.movie.turn = crate::movie::Turn::Complete;
        self.resend_cheats(reason);
        self.stepping = None;
        if let Some(gdb) = &mut self.live_gdb {
            gdb.on_step_cancelled();
        }
        self.status.digests = None;
        if let Some(input) = &mut self.io.input {
            input.loaded();
        }
        self.effects.discard();
        let Some(levels) = self.session.core().levels().map(<[_]>::to_vec) else {
            return;
        };
        self.emit(Event::Levels(levels.clone()));
        self.levels = levels;
    }

    /// Update the host only from the public session contract.
    fn update_av_config(&mut self) -> bool {
        let av = self.session.core().av_info();
        let fixed = self.session.fixed_vsync_field();
        if self.status.av_info == Some(av) && self.fixed == fixed {
            return false;
        }
        self.status.av_info = Some(av);
        if self.status.content_rate != Some(av.fps) {
            self.status.content_rate = Some(av.fps);
            self.field_period = field_period(av.fps);
        }
        self.fixed = fixed;
        true
    }

    fn refresh_av(&mut self) -> bool {
        let old_rate = self.status.content_rate;
        let old_fixed = self.fixed;
        if !self.update_av_config() {
            return false;
        }
        if old_rate != self.status.content_rate {
            self.cadence.clear();
            self.cadence_locked = false;
            self.anchor(Discontinuity::PacingChanged);
            self.configure_rewind();
        } else if old_fixed != self.fixed {
            self.slowdown.interrupt();
            self.cadence.clear();
            self.cadence_locked = false;
            self.update_cadence_pacing(self.clock.now());
        }
        true
    }

    /// Change what the next field waits for on a continuous emulation
    /// timeline. The queued PCM stays valid, so the next field must also start
    /// one period after this one: starting it early would pile up audio.
    fn update_cadence_pacing(&mut self, now: Duration) {
        let desired = if self.refresh.is_some()
            && (self.fixed.is_none() || self.cadence_locked)
            && !self.status.rewinding
            && self.status.fast_forward.is_none()
        {
            PacingMode::Vsync
        } else if self.status.pacing == PacingMode::Unpaced {
            PacingMode::Unpaced
        } else {
            PacingMode::Timer
        };
        if self.status.pacing != desired {
            self.slowdown.interrupt();
            // The field that locks has no present to wait for. The timer still
            // paces the next one, which is the first to be presented in sync.
            self.status.deadline =
                (desired == PacingMode::Vsync).then(|| self.pacer.due(self.session.cut().edge));
            self.status.pacing = desired;
            self.vsync = VsyncPacer::default();
            let (host, edge) = self.field_start;
            self.pacer = Pacer::new(host, edge, self.session.ticks_per_second_ratio());
            self.anchored = now;
        }
        self.emit(Event::Discontinuity(Discontinuity::PacingChanged));
    }

    fn anchor(&mut self, reason: Discontinuity) {
        self.slowdown.interrupt();
        let now = self.clock.now();
        let cut = self.session.cut();
        let fast_forward = self.status.fast_forward;
        let multiplier = fast_forward.and_then(FastForwardSpeed::multiplier);
        self.pacer = Pacer::new(now, cut.edge, self.session.ticks_per_second_ratio())
            .with_multiplier(multiplier.unwrap_or(1));
        self.vsync = VsyncPacer::default();
        self.anchored = now;
        self.input_trace.reset(now);
        self.account.reset();
        let old_rate = self.status.content_rate;
        if self.update_av_config() || reason != Discontinuity::PacingChanged {
            // A new timeline starts on the timer until the window refills.
            self.cadence.clear();
            self.cadence_locked = false;
        }
        let synchronized = self.refresh.is_some() && (self.fixed.is_none() || self.cadence_locked);
        self.status.pacing = match (
            self.status.rewinding,
            fast_forward,
            multiplier,
            synchronized,
        ) {
            (false, Some(_), None, _) => PacingMode::Unpaced,
            (false, None, _, true) => PacingMode::Vsync,
            _ => PacingMode::Timer,
        };
        if let Some(live) = &mut self.performance {
            *live = crate::performance::Live::default();
        }
        self.sample_guard.interrupt();
        self.speed.reset(now, cut.edge);
        self.status.cut = cut;
        self.status.deadline = None;
        self.status.speed = 0.0;
        let suspended = self.status.paused
            || self.stepping.is_some()
            || self.gdb_stepping()
            || self.status.rewinding;
        if !matches!(reason, Discontinuity::Resume | Discontinuity::PacingChanged)
            || !self.audio.resume_after_user_pause(suspended)
        {
            self.audio.discontinuity(suspended);
        }
        self.report_audio();
        self.emit(Event::Discontinuity(reason));
        if old_rate != self.status.content_rate {
            self.configure_rewind();
        }
    }

    fn latch_input(&mut self) -> Option<crate::input::InputStamp> {
        // The log feeds the machine.
        if self.movie.playing()
            || self
                .session
                .mld()
                .is_some_and(|session| session.active_integrity_claim().is_some())
        {
            if let Some(input) = &mut self.io.input {
                input.skipped();
            }
            return None;
        }
        if let Some(input) = &mut self.io.input {
            let cut = self.session.cut();
            let devices = [
                self.session.port_one_device(),
                self.session.port_two_device(),
            ];
            input.set_keyboard_capacity(keyboard_capacity(&mut *self.session, devices));
            input.observe_console(self.session.console_switches());
            input.observe_a2600_gun(self.session.a2600_gun_window());
            input.observe_a7800(self.session.a7800_observed());
            input.observe_a8(self.session.a8_observed());
            input.observe_declared(&declared_devices(self.session.core().ports()));
            input.observe_light(|| self.session.restored_picture());
            let mut recorder = self.movie.recorder();
            if let Err(error) = input.latch(self.field, cut, devices, |event| {
                if let Some(recorder) = &mut recorder {
                    let buttons = Buttons::from_event(&event.kind);
                    let axes = Axes::from_event(self.session.core().ports(), &event.kind);
                    self.session.core().push_event(event.clone())?;
                    if let (Some(capture), Some(buttons)) = (&mut self.diagnostics, buttons) {
                        capture.buttons(buttons);
                    }
                    if let (Some(capture), Some(axes)) = (&mut self.diagnostics, axes) {
                        capture.axes(&axes);
                    }
                    recorder.input(SEAT, cut, event);
                    Ok(())
                } else if let Some(capture) = &mut self.diagnostics {
                    let buttons = Buttons::from_event(&event.kind);
                    let axes = Axes::from_event(self.session.core().ports(), &event.kind);
                    self.session.core().push_event(event)?;
                    if let Some(buttons) = buttons {
                        capture.buttons(buttons);
                    }
                    if let Some(axes) = axes {
                        capture.axes(&axes);
                    }
                    Ok(())
                } else {
                    self.session.core().push_event(event)
                }
            }) {
                self.emit(Event::InputFailed(error));
                return None;
            }
            return input.stamp();
        }
        None
    }

    fn post_time(&self) -> Option<Duration> {
        (self.recording.is_some() || self.diagnostics.is_some()).then(|| self.clock.now())
    }

    /// Run the field that a missed refresh owes, if any, just before the next
    /// one. Commands wait until both are done, so nothing sees a machine whose
    /// picture was held back. Returns whether the next field runs at once:
    /// the made-up one can stop the machine or end synchronized pacing.
    fn make_up_field(&mut self, now: Duration) -> bool {
        if self.status.pacing != PacingMode::Vsync
            || self.stepping.is_some()
            || self.gdb_stepping()
            || !self.vsync.owes_field(now)
        {
            return true;
        }
        let field = self.field;
        self.run_turn(false, true);
        // The end of a movie, for one, takes the turn without a field.
        if self.field != field {
            self.vsync.made_up();
            self.io.video.refresh.made_up += 1;
        }
        let next = !self.status.paused && self.status.pacing == PacingMode::Vsync;
        if !next {
            self.io.video.show_held(self.post_time());
        }
        next
    }

    fn run(&mut self, single: bool) {
        self.run_turn(single, false);
    }

    #[allow(clippy::too_many_lines)]
    fn run_turn(&mut self, single: bool, made_up: bool) {
        if !self.begin_turn() {
            return;
        }
        self.loaded_thumb = None;
        self.io.video.timing = None;
        let started =
            (!single && self.status.pacing == PacingMode::Vsync).then(|| self.clock.now());
        self.account_field(single);
        let measuring = self.diagnostics.as_ref().map(|_| self.clock.now());
        let disc = top_content::disc_read_time();
        self.field_start = (self.clock.now(), self.session.cut().edge);
        let input = self
            .latch_input()
            .filter(|_| !single)
            .map(|stamp| self.input_trace.latch(self.field_start.0, stamp));
        let (outcome, packet) = if self.performance.is_some() {
            self.measured_frame()
        } else {
            self.run_frame()
        };
        if let Some(parts) = self.account.part() {
            let elapsed = self.clock.now().saturating_sub(self.field_start.0);
            parts.disc = top_content::disc_read_time().saturating_sub(disc);
            parts.machine = elapsed.saturating_sub(parts.disc);
        }
        if let (Some(capture), Some(start)) = (&mut self.diagnostics, measuring) {
            capture.drain(
                &mut *self.session,
                self.field,
                Some(self.clock.now().saturating_sub(start)),
            );
        }
        self.status.digests = if wrong_float_mode(&outcome) {
            None
        } else {
            self.session.frame_digests()
        };
        let cadence = self.session.take_field_cadence();
        let av_changed = field_finished(&outcome) && self.refresh_av();
        self.debug_status();
        let rotation = self.session.video_rotation();
        if av_changed || self.status.video_rotation != rotation {
            self.status.cut = self.session.cut();
            self.publish_status();
        }
        let ticket = started
            .filter(|_| !made_up && !av_changed && matches!(outcome, RunOutcome::FrameDone))
            .map(|start| {
                self.ticket = self.ticket.wrapping_add(1);
                self.vsync.posted(self.ticket, start);
                self.ticket
            });
        let posted_input = || {
            input.map(|input| FieldInput {
                posted: self.post_time(),
                ..input
            })
        };
        match packet {
            Delivery::Packet(packet) if made_up && matches!(outcome, RunOutcome::FrameDone) => {
                self.io
                    .video
                    .hold(packet, self.session.active_lines(), input);
            }
            Delivery::Packet(packet) => {
                self.io.video.input = posted_input();
                self.io
                    .video
                    .post(packet, self.session.active_lines(), ticket);
            }
            Delivery::Unsupported => {
                self.status.cut = self.session.cut();
                self.pause();
                self.publish_status();
                self.emit(Event::HardwareFrameUnsupported);
                return;
            }
            Delivery::None => {
                if ticket.is_some() {
                    self.io.video.input = posted_input();
                    self.io
                        .video
                        .post(Picture::Frame(FramePacket::Duplicate), None, ticket);
                }
            }
        }
        // The newest capture stays the way back to right results.
        if !wrong_float_mode(&outcome) {
            self.account_part(|parts| &mut parts.rewind, Self::keep_field);
        }
        self.report_levels();
        for diagnostic in self.session.core().take_guest_diagnostics() {
            self.emit(Event::GuestDiagnostic(diagnostic));
        }
        if let Some(drawn_by) = self.session.take_renderer_news() {
            self.emit(Event::Renderer(drawn_by));
        }
        self.status.cut = self.session.cut();
        self.status.dropped_frames = self.io.video.dropped();
        self.status.duplicated_frames = self.io.video.duplicated;
        self.status.pictures = self.io.video.activity();
        if self.report_core_shutdown() {
            return;
        }
        // A debugger stop can retain a partial field's PCM. Publish it once
        // before playback policy mutes the stop and the next run clears it.
        self.emit_pcm_tap();
        if let RunOutcome::Stopped(reason) = outcome {
            if !reason.step_pending {
                self.stepping = None;
            }
            let user_pause = reason.field_finalized
                && reason.stops.is_empty()
                && reason.device_errors.is_empty()
                && !reason.step_pending;
            if user_pause {
                let speed = self.audio_speed();
                self.audio.submit(speed, &self.pcm);
            }
            self.pause_playback(user_pause);
            if self.live_gdb.is_some() {
                self.on_gdb_stop(&reason);
                self.debug_status();
            }
            self.publish_status();
            self.emit(Event::Stopped(reason));
        } else if single {
            if self.status.audio.band == crate::AudioBand::Muted {
                self.audio.discontinuity(false);
            }
            self.audio.poll(self.clock.now());
            self.audio.submit(None, &self.pcm);
            self.report_audio();
        } else {
            let now = self.clock.now();
            let pacing_changed = self.pace(now, cadence);
            self.audio.poll(now);
            if self.stepping.is_none() && !self.gdb_stepping() {
                let speed = self.audio_speed();
                self.audio
                    .observe_speed(now, speed, self.status.fast_forward.is_some(), &self.pcm);
                if !pacing_changed {
                    self.account_part(
                        |parts| &mut parts.audio,
                        |driver| driver.audio.submit(speed, &driver.pcm),
                    );
                }
            }
            self.report_audio();
            if !av_changed && !pacing_changed {
                self.observe_field();
            }
            self.publish_status();
            let cost = self.clock.now().saturating_sub(self.field_start.0);
            self.vsync.ran(cost);
        }
    }

    fn emit_pcm_tap(&self) {
        let Some(tap) = &self.pcm_tap else {
            return;
        };
        for (rate, frames) in self.pcm.batches() {
            if !frames.is_empty() {
                tap(rate, frames);
            }
        }
    }

    /// Close the account of the previous field and open this one's. Plain
    /// Play, with neither a log nor the performance panel, keeps none.
    fn account_field(&mut self, single: bool) {
        let rewind = self.status.rewind_activity;
        let captured = rewind.captured_since(&self.counted);
        self.counted = rewind;
        if single || (self.diagnostics.is_none() && self.performance.is_none()) {
            self.account.reset();
            return;
        }
        let closed = self.account.open(self.clock.now());
        if let (Some(capture), Some(parts)) = (&self.diagnostics, closed) {
            capture.note(&*self.session, self.field, Entry::Field(parts));
        }
        if let (Some(sink), Some(parts)) = (&self.recording, closed) {
            sink.push(Row::Field(FieldRow::new(
                self.clock.now(),
                self.field,
                &parts,
                captured,
                &self.status,
            )));
        }
        if let Some(live) = &mut self.performance {
            live.closed = closed;
        }
    }

    /// Run `work` and add its time to one part of the open account.
    fn account_part(
        &mut self,
        part: impl FnOnce(&mut FieldParts) -> &mut Duration,
        work: impl FnOnce(&mut Self),
    ) {
        let start = self.account.part().is_some().then(|| self.clock.now());
        work(self);
        if let (Some(start), Some(parts)) = (start, self.account.part()) {
            *part(parts) += self.clock.now().saturating_sub(start);
        }
    }

    fn audio_speed(&self) -> Option<f64> {
        let max = self
            .status
            .fast_forward
            .and_then(FastForwardSpeed::multiplier)
            .map_or(f64::INFINITY, f64::from);
        (self.status.speed > 0.0).then_some(self.status.speed.min(max))
    }

    fn measured_frame(&mut self) -> (RunOutcome, Delivery) {
        use crate::performance::{LiveFrame, SAMPLE_PERIOD, measure, measure_sampled};
        let now = std::time::Instant::now();
        let live = self.performance.as_mut().unwrap();
        let interval = live
            .previous
            .replace(now)
            .map(|prev| now.duration_since(prev));
        let idle = std::mem::take(&mut live.idle);
        let sample = live.index % SAMPLE_PERIOD == 0 && self.sample_guard.allows();
        live.index = live.index.wrapping_add(1);
        let previous = live.closed.take();
        let instructions = self.recording.is_none();
        let root = self.session.performance_root();
        let run = |hooks| {
            if sample {
                self.session.set_profiling(Some(hooks));
            }
            let result = self.run_frame();
            if sample {
                self.session.set_profiling(None);
            }
            result
        };
        let (result, meter) = if sample {
            measure_sampled(root, run)
        } else {
            measure(instructions, root, run)
        };
        let plain_instructions = meter.instructions.map(|n| n[root as usize]);
        let emulation = now.elapsed();
        self.sample_guard.note(sample, emulation, self.field_period);
        self.io.video.timing = Some(crate::performance::FieldTiming { emulation, idle });
        if sample && let Some(sink) = &self.recording {
            sink.push(crate::performance::recording::Row::Sample(
                crate::performance::recording::Sample {
                    host_ns: u64::try_from(self.clock.now().as_nanos()).unwrap_or(u64::MAX),
                    field: self.field,
                    wall_ms: meter.wall.iter().map(|t| t.as_secs_f64() * 1000.).collect(),
                    work: meter.work.to_vec(),
                    clock_read_ns: u64::try_from(meter.clock_read.as_nanos()).unwrap_or(u64::MAX),
                    unattributed_ms: meter.unattributed.as_secs_f64() * 1000.,
                },
            ));
        }
        let mld = self
            .session
            .mld_status()
            .map(|mld| crate::performance::MldField {
                compositor: mld.decode.compositor,
                core: emulation.saturating_sub(mld.decode.wait),
            });
        self.emit(Event::Performance(Box::new(LiveFrame {
            interval,
            mld,
            idle,
            emulation,
            stages: sample.then_some(meter),
            plain_instructions,
            previous,
        })));
        result
    }

    fn run_frame(&mut self) -> (RunOutcome, Delivery) {
        self.pcm.clear();
        if let Some(native) = self.session.presenter_session() {
            native.defer_video(self.io.video.spare_codes());
        }
        let mut output = FrameOutputs {
            video: VideoOut::None,
            audio: &mut self.pcm,
            effects: &mut Effects(&self.io.outbox),
        };
        let outcome = self
            .session
            .run_field(&mut self.effects, self.field, RETAIN, &mut output);
        #[cfg(test)]
        let outcome = if let Some(stop) = self.spoiled_run.take() {
            RunOutcome::Stopped(stop)
        } else {
            outcome
        };
        let damaged = wrong_float_mode(&outcome);
        let finished = field_finished(&outcome);
        if finished {
            self.field = self.field.wrapping_add(1);
        }
        let mut packet = match output.video {
            _ if damaged => Delivery::None,
            VideoOut::Software(frame) => Delivery::Packet(Picture::Frame(FramePacket::Software(
                self.io.video.copy(frame),
            ))),
            VideoOut::Duplicate => Delivery::Packet(Picture::Frame(FramePacket::Duplicate)),
            VideoOut::None => {
                own_picture(&mut *self.session).map_or(Delivery::None, Delivery::Packet)
            }
            VideoOut::Hardware(_) => Delivery::Unsupported,
        };
        if let Delivery::Packet(Picture::Frame(FramePacket::Software(frame))) = &mut packet {
            frame.gun_geometry = self.session.software_gun_geometry();
        }
        // The picture above is the last use of the session borrow of this run.
        self.end_turn(finished);
        if damaged {
            self.pcm.clear();
            self.movie.drop_turn();
        }
        if finished {
            self.session.finish_field();
            if !self.movie.idle() {
                self.capture_greenzone();
            }
        }
        // The modem exchanges with the guest's UART at the field boundary.
        if finished
            && let (Some(modem), Some(native)) =
                (&mut self.meganet, self.session.presenter_session())
        {
            modem.pump(|rx, carrier, tx| native.meganet_exchange(rx, carrier, tx));
            if let Some(reason) = modem.take_dial_failure() {
                self.emit(Event::MegaNetDialFailed(reason));
            }
        }
        if finished
            && let Some(hook) = self.io.achievement_hook.as_mut()
            && (!hook.is_hardcore()
                || self.session.core().execution() == Some(top_host_api::ExecutionReport::EXACT))
        {
            if let Some(memory) = self.session.achievement_memory() {
                hook.on_confirmed_frame(memory);
            } else if let Some(hosted) = self.session.hosted_achievement_memory() {
                hook.on_hosted_confirmed_frame(&hosted);
            }
        }
        (outcome, packet)
    }

    fn capture_rewind(&mut self) {
        let Some(worker) = &mut self.rewind else {
            return;
        };
        let Some(native) = self.session.rewind_session() else {
            return;
        };
        worker.store(native);
        let capture = native.capture_rewind();
        self.movie.note_cut(self.session.cut().edge);
        match capture {
            Ok(Some(capture)) if self.movie.idle() => worker.offer(capture),
            // A movie counts its cuts.
            Ok(Some(capture)) => worker.offer(capture.keep_every_cut()),
            Ok(None) => {}
            Err(error) => self.emit(Event::RewindCaptureFailed(error)),
        }
        self.rewind_status();
    }

    /// A field has ended: keep its cut, and see what the history costs.
    fn keep_field(&mut self) {
        if !self.rewind_guard.field() {
            return;
        }
        let (before, _) = self.status.rewind_storage;
        let activity = self.status.rewind_activity;
        let start = self.clock.now();
        self.capture_rewind();
        let spent = self.clock.now().saturating_sub(start);
        if self.status.rewind_state != RewindState::On {
            return;
        }
        // A new cut that adds none has pushed out others: the history is full.
        // Fewer cuts after a rewind say nothing about the memory.
        let (cuts, _) = self.status.rewind_storage;
        let new = self
            .status
            .rewind_activity
            .captured_since(&activity)
            .is_some();
        let full = cuts == 0 || new && cuts <= before;
        if self.status.rewind_memory_limited && full && cuts < self.rewind_cuts(1) {
            return self.stop_rewind(RewindState::StoppedForMemory);
        }
        match self.rewind_guard.captured(spent, self.field_period) {
            Verdict::Keep => {}
            Verdict::Space => {
                let cuts = self.rewind_cuts(self.rewind_seconds());
                if let Some(native) = self.session.rewind_session() {
                    native.configure_rewind(self.io.playback.rewind_bytes, cuts);
                }
                self.rewind_status();
            }
            Verdict::Stop => self.stop_rewind(RewindState::StoppedForTime),
        }
    }

    fn rewind_seconds(&self) -> u32 {
        let seconds = self.io.playback.rewind_seconds;
        seconds.clamp(1, PlaybackConfig::MAX_REWIND_SECONDS)
    }

    /// The cuts of so many seconds at the present spacing.
    fn rewind_cuts(&self, seconds: u32) -> usize {
        let rate = self
            .status
            .content_rate
            .expect("initialized content cadence");
        let fields =
            u128::from(seconds) * u128::from(rate.numerator) / u128::from(rate.denominator.get());
        let cuts = fields / u128::from(self.rewind_guard.every());
        usize::try_from(cuts).unwrap_or(usize::MAX).max(1)
    }

    /// Free the history, and keep none until the player changes a setting.
    fn stop_rewind(&mut self, state: RewindState) {
        if let Some(native) = self.session.rewind_session() {
            native.disable_rewind();
        }
        if let Some(worker) = &mut self.rewind {
            worker.reset_activity();
        }
        self.status.rewind_state = state;
        self.set_rewinding(false);
        self.rewind_status();
    }

    fn configure_rewind(&mut self) {
        if self.status.rewind_state.stopped() {
            return self.stop_rewind(self.status.rewind_state);
        }
        if self.session.rewind_session().is_none() {
            self.status.rewind_state = RewindState::Unavailable;
            return;
        }
        let cuts = self.rewind_cuts(self.rewind_seconds());
        let bytes = self.io.playback.rewind_bytes;
        let chosen = self.io.playback.rewind_enabled;
        let Some(native) = self.session.rewind_session() else {
            return;
        };
        if native.integrity_mode() || chosen == Some(false) {
            return self.stop_rewind(RewindState::Off);
        }
        if chosen.is_none() && !native.rewind_by_default() {
            return self.stop_rewind(RewindState::OffByDefault);
        }
        if !self.movie.idle() {
            // Some sessions keep the old fields, and the movie would no
            // longer know where they stand.
            native.disable_rewind();
            self.movie.forget();
        }
        if !native.configure_rewind(bytes, cuts) {
            // More memory helps only a session that can rewind at all.
            let small = native.configure_rewind(usize::MAX, cuts);
            let state = if small {
                RewindState::StoppedForMemory
            } else {
                RewindState::Unavailable
            };
            return self.stop_rewind(state);
        }
        self.status.rewind_state = RewindState::On;
        self.capture_rewind();
    }

    /// A unit that left can be in another machine a moment later, so no rewind
    /// goes back over the change (ADR-0070 U13).
    fn end_rewind_history(&mut self) {
        self.set_rewinding(false);
        if let Some(native) = self.session.rewind_session() {
            native.disable_rewind();
            self.configure_rewind();
        }
    }

    /// Configure rewind again after a call that may have cleared it. Some
    /// sessions drop the whole history there, not only its fields, and then
    /// capture nothing until they are configured again.
    ///
    /// A history that still holds a field is left alone, because
    /// configuring replaces it on some sessions.
    fn reopen_rewind(&mut self) {
        if self.status.rewind_state == RewindState::On
            && self
                .session
                .rewind_session()
                .is_some_and(|native| native.rewind_storage().0 == 0)
        {
            self.set_rewinding(false);
            self.configure_rewind();
        }
    }

    fn rewind_status(&mut self) {
        if let Some(native) = self.session.rewind_session() {
            self.status.rewind_fields = native.rewind_available();
            let (cuts, bytes, limited) = native.rewind_storage();
            self.status.rewind_storage = (cuts, bytes);
            self.status.rewind_memory_limited = limited;
            self.status.rewind_spacing = match self.status.rewind_state {
                RewindState::On => self.rewind_guard.every(),
                _ => 0,
            };
            self.status.rewind_activity = crate::RewindActivity {
                cuts,
                bytes,
                ..self
                    .rewind
                    .as_ref()
                    .map(RewindWorker::activity)
                    .unwrap_or_default()
            };
        }
    }

    fn rewind_hold(&mut self, enabled: bool) -> Result<(), CommandError> {
        if enabled {
            let native_integrity = self
                .session
                .rewind_session()
                .ok_or(CommandError::State(StateError::Unsupported))?
                .integrity_mode();
            if native_integrity || self.integrity_active() {
                return Err(CommandError::State(StateError::Refused));
            }
            if self.status.rewind_state != RewindState::On {
                return Ok(());
            }
            // An offered write owns its full image. Finish it before the
            // first restore so the worker stays idle throughout the hold.
            self.settle_save();
        }
        self.set_rewinding(enabled);
        Ok(())
    }

    fn set_rewinding(&mut self, enabled: bool) {
        if self.status.rewinding != enabled {
            self.status.rewinding = enabled;
            if let Some(input) = &self.io.input {
                input.set_suspended(enabled || self.status.paused);
            }
            self.anchor(Discontinuity::Rewind);
        }
    }

    fn restore_rewind(&mut self, fields: usize) -> Result<(), StateError> {
        if !self.movie.reaches(self.session.cut().edge, fields) {
            return Err(StateError::Refused);
        }
        let native = self
            .session
            .rewind_session()
            .ok_or(StateError::Unsupported)?;
        native.rewind(fields)?;
        self.loaded_thumb = None;
        self.movie.rewound(self.session.cut().edge);
        self.follow_movie_cheats();
        let packet = restored_picture(&mut *self.session, &mut self.io.video);
        if let Some(packet) = packet {
            self.io.video.timing = None;
            self.io
                .video
                .post(packet, self.session.active_lines(), None);
        } else {
            self.io.video.discard_pending();
        }
        self.timeline_changed(Discontinuity::Rewind);
        self.status.cut = self.session.cut();
        self.refresh_av();
        self.status.dropped_frames = self.io.video.dropped();
        self.status.duplicated_frames = self.io.video.duplicated;
        self.status.pictures = self.io.video.activity();
        self.rewind_status();
        Ok(())
    }

    fn rewind_tick(&mut self, now: Duration) {
        if self.status.rewind_fields == 0 {
            return;
        }
        let before = self.status.rewind_fields;
        if let Err(error) = self.restore_rewind(1) {
            self.set_rewinding(false);
            self.emit(Event::RewindCaptureFailed(error));
        } else {
            // An old cut can be several fields before the next one.
            let cuts = before.saturating_sub(self.status.rewind_fields).max(1);
            let cuts = u32::try_from(cuts).unwrap_or(u32::MAX);
            let period = self.field_period * self.rewind_guard.every() * cuts;
            let due = self.status.deadline.unwrap_or(now).saturating_add(period);
            self.status.deadline = Some(if due > now {
                due
            } else {
                now.saturating_add(period)
            });
        }
        self.debug_status();
        self.publish_status();
    }

    fn report_levels(&mut self) {
        let Some(levels) = self.session.core().levels() else {
            return;
        };
        if self.levels != levels {
            self.levels.clear();
            self.levels.extend_from_slice(levels);
            self.emit(Event::Levels(self.levels.clone()));
        }
    }

    /// Returns whether the pacing mode changed and invalidated queued audio.
    fn pace(&mut self, now: Duration, cadence: Option<crate::FieldCadence>) -> bool {
        let edge = self.status.cut.edge;
        self.status.speed = self
            .speed
            .sample(now, edge, self.session.ticks_per_second_ratio());
        self.status.deadline = None;
        self.io.video.refresh.pacing = self.status.pacing;
        self.io.video.refresh.display_mhz = self
            .refresh
            .map(|rate| rate.numerator.saturating_mul(1000) / rate.denominator.get());
        if self.status.pacing == PacingMode::Vsync
            && now.saturating_sub(self.anchored) >= Duration::from_secs(1)
            && self.status.speed > VSYNC_SPEED_LIMIT
            && !self.vsync.made_up_lately(now)
        {
            // The swap is not blocking (vsync forced off by the driver, or a
            // compositor that never throttles). The shell follows
            // `status.pacing` and presents unsynchronized from now on.
            self.refresh = None;
            self.anchor(Discontinuity::PacingChanged);
            return true;
        }
        self.track_cadence(cadence, now);
        if self.status.pacing == PacingMode::Timer {
            let (due, slip) = self.pacer.after_run(now, edge);
            self.status.deadline = Some(due);
            self.status.missed_deadlines += u64::from(now > due || slip.is_some());
            if let Some(late) = slip {
                self.status.slips += 1;
                if let Some(capture) = &self.diagnostics {
                    capture.note(&*self.session, self.field, Entry::Slip(late));
                }
                // The deadline anchor moved, but the PCM is still contiguous.
                self.emit(Event::Discontinuity(Discontinuity::Slip { late }));
            }
        }
        false
    }

    /// Feed one completed field to the cadence window of a session with
    /// variable field length. The lock needs a full window of qualified
    /// fields whose measured rate and the declared rate fit the same
    /// multiple of the display refresh. A miss in length or alignment, or
    /// a field without a header, returns to the timer.
    fn track_cadence(&mut self, field: Option<crate::FieldCadence>, now: Duration) {
        let Some(fixed) = self.fixed else {
            return;
        };
        let Some((refresh, declared)) = self
            .refresh
            .zip(self.status.content_rate)
            .filter(|_| self.status.fast_forward.is_none())
        else {
            // Nothing to lock to: no display refresh, or fast-forward.
            self.cadence.clear();
            self.cadence_locked = false;
            return;
        };
        let sum = field.and_then(|field| self.cadence.observe(fixed, field));
        let locked = sum.is_some_and(|sum| {
            cadence_locks(
                refresh,
                declared,
                self.session.ticks_per_second_ratio(),
                sum,
            )
        });
        if field.is_none() || (sum.is_some() && !locked) {
            // A header-less field or a failed rate check restarts the window.
            self.cadence.clear();
        }
        if locked == self.cadence_locked {
            return;
        }
        self.cadence_locked = locked;
        self.update_cadence_pacing(now);
    }

    fn report_audio(&mut self) {
        let previous = self.status.audio;
        let audio = self.audio.status();
        self.status.audio = audio;
        if previous.band != audio.band
            && let Some(capture) = &self.diagnostics
        {
            capture.audio_band(&*self.session, self.field, audio.band);
        }
        if previous.band != audio.band
            || previous.primed != audio.primed
            || previous.underruns != audio.underruns
            || previous.requested_target_ms != audio.requested_target_ms
            || previous.effective_target_ms != audio.effective_target_ms
            || previous.fallback != audio.fallback
        {
            self.emit(Event::Audio(audio));
        }
    }

    fn debug_status(&mut self) {
        let modified = self.status.debug_modified;
        observe_session(&mut *self.session, &mut self.status);
        if self.status.debug_modified && !modified {
            self.movie.taint();
        }
        let hook_hardcore = self
            .io
            .achievement_hook
            .as_ref()
            .is_some_and(|hook| hook.is_hardcore());
        self.status.integrity |= hook_hardcore;
    }

    fn publish_status(&mut self) {
        self.status.movie = self.movie.status();
        self.status.record_offer = self.record_offer();
        self.refresh_offer();
        self.status.video_rotation = self.session.video_rotation();
        if self.status.event_version.is_some() {
            self.status.event_version = self
                .session
                .presenter_session()
                .and_then(|s| s.observation())
                .filter(|v| v.active)
                .map(|v| (v.epoch, v.generation, v.revision));
        }
        self.status.rumble = self
            .session
            .core()
            .levels()
            .zip(self.io.input.as_ref())
            .map(|(levels, input)| input.rumble(levels))
            .unwrap_or_default();
        self.status.key_pickers = self
            .io
            .input
            .as_ref()
            .map(crate::input::Input::key_pickers)
            .unwrap_or_default();
        self.status.played_after_start_key = self
            .io
            .input
            .as_ref()
            .is_some_and(crate::input::Input::played_after_start_key);
        let status = live_status(&mut *self.session, &self.status);
        *self
            .io
            .status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = status;
    }

    fn emit(&self, event: Event) {
        self.io.outbox.send(event);
    }
}

/// The picture of a session that left none in its frame outputs.
pub(crate) fn own_picture(session: &mut dyn RuntimeSession) -> Option<Picture> {
    session
        .presenter_session()
        .and_then(|native| {
            native
                .predicted_video()
                .or_else(|| {
                    native
                        .sealed_video()
                        .map(|field| (field, native.active_video_lines()))
                })
                .map(|(field, lines)| Picture::Native(field, u32::from(lines)))
        })
        .or_else(|| {
            session
                .mld_status()
                .is_some_and(|mld| mld.fault.is_some())
                .then_some(Picture::Frame(FramePacket::Blank))
        })
}

/// The picture of the field that a rewind went back to.
pub(crate) fn restored_picture(
    session: &mut dyn RuntimeSession,
    video: &mut FrameSender,
) -> Option<Picture> {
    let sealed = session.presenter_session().and_then(|native| {
        native
            .sealed_video()
            .map(|field| Picture::Native(field, u32::from(native.active_video_lines())))
    });
    sealed
        .or_else(|| {
            session
                .restored_picture()
                .map(|frame| Picture::Frame(FramePacket::Software(video.copy(frame))))
        })
        .or_else(|| {
            session
                .mld_status()
                .map(|_| Picture::Frame(FramePacket::Blank))
        })
}

/// How many typed keys the attached keyboards take in one field.
pub(crate) fn keyboard_capacity(
    session: &mut dyn RuntimeSession,
    devices: [Option<u32>; 2],
) -> usize {
    [0, 1]
        .into_iter()
        .zip(devices)
        .filter(|(_, device)| {
            device.is_some_and(|d| {
                top_session::md_keyboard_device(d) || d == top_session::SNES_XBAND_KEYBOARD
            })
        })
        .map(|(port, _)| session.core().ports().keyboard_capacity(port))
        .min()
        .unwrap_or(0)
        .min(1)
}

/// The part of the status that a debugger or an enhancement changes.
pub(crate) fn observe_session(session: &mut dyn RuntimeSession, status: &mut Status) {
    (status.integrity, status.debug_modified) = session.debugger_status();
    status.fired_video_hacks = session.fired_hypotheses();
    status.audio_enhanced = session
        .presenter_session()
        .is_some_and(|session| session.audio_enhanced());
    status.debugger_armed = session.core().probe().is_some_and(|probe| probe.armed());
}

/// `status` with what the session shows at its present cut.
pub(crate) fn live_status(session: &mut dyn RuntimeSession, status: &Status) -> Status {
    Status {
        cd_tray: session.cd_tray(),
        mld: session.mld_status(),
        jag_load: session.jag_load(),
        port_one_device: session.port_one_device(),
        port_two_device: session.port_two_device(),
        ports: crate::PortStatus::read(session.core().ports()),
        console: session.console_switches(),
        a2600_gun: session.a2600_gun_window(),
        a7800_console: session.a7800_observed().map(|seen| seen.console),
        a8_keyboard: session.a8_observed().map(|seen| seen.keyboard),
        tape: session.tape(),
        slot_ready: session.slot_ready(),
        gg_audio_focus: session.gg_audio_focus(),
        lynx_audio_focus: session.lynx_audio_focus(),
        neogeo: session.neogeo_status(),
        wswan_panel: session.core().wswan_panel(),
        ..*status
    }
}

#[allow(clippy::large_enum_variant)] // Built once per frame and moved straight out.
enum Delivery {
    None,
    Packet(Picture),
    Unsupported,
}

pub(crate) const RETAIN: RunControl = RunControl {
    video: true,
    audio: true,
    audio_never_needed: false,
    phase: ExecutionPhase::Retained,
};

struct Effects<'a>(&'a crate::events::EventSender);

impl EffectSink for Effects<'_> {
    fn stage(&mut self, effect: Effect) {
        self.0.send(Event::Effect(effect));
    }
}

pub(crate) struct SaveRam {
    auxiliary: Option<AuxiliarySave>,
    seat: GgSeat,
    worker: SaveWorker,
    pub(crate) pending: bool,
    retry_at: Option<Duration>,
    pcb_due: Option<Duration>,
    pub(crate) failures: u64,
}

impl SaveRam {
    fn new(seat: GgSeat, worker: SaveWorker) -> Self {
        Self {
            auxiliary: None,
            seat,
            worker,
            pending: false,
            retry_at: None,
            pcb_due: None,
            failures: 0,
        }
    }

    pub(crate) fn poll(
        &mut self,
        now: Duration,
        session: &mut dyn RuntimeSession,
        events: &crate::events::EventSender,
    ) -> io::Result<()> {
        if self.pending {
            match self.worker.replies.try_recv() {
                Ok(reply) => {
                    self.pending = false;
                    self.report(self.acknowledge(session, reply), now, events);
                }
                Err(mpsc::TryRecvError::Empty) => return Ok(()),
                Err(error) => return Err(io_worker::worker_gone(error)),
            }
        }
        if self.worker.pcb && self.pcb_due.is_none() && session.pcb_battery_pending() {
            self.pcb_due = Some(now.saturating_add(PCB_AUTOSAVE_INTERVAL));
        }
        if self.deadline().is_none_or(|due| now >= due) {
            self.retry_at = None;
            self.pcb_due = None;
            self.offer(session, false)?;
        }
        Ok(())
    }

    pub(crate) fn deadline(&self) -> Option<Duration> {
        self.retry_at.max(self.pcb_due)
    }

    pub(crate) fn report(
        &mut self,
        result: io::Result<()>,
        now: Duration,
        events: &crate::events::EventSender,
    ) {
        if let Err(error) = result {
            events.send(Event::SaveFailed(error));
            self.retry_at =
                Some(now.saturating_add(RETRY_DELAY * (1_u32 << self.failures.min(6)).min(60_u32)));
            self.failures = self.failures.saturating_add(1);
        } else {
            self.failures = 0;
        }
    }

    fn offer(&mut self, session: &mut dyn RuntimeSession, force: bool) -> io::Result<()> {
        if self.worker.pcb {
            if let Some(write) = session.pcb_battery_write() {
                self.worker.write_pcb(write)?;
                self.pending = true;
            }
            return Ok(());
        }
        let image = match self.auxiliary {
            Some(AuxiliarySave::A7800Eeprom) => session
                .a7800_eeprom_write()
                .map(|(id, bytes)| (id, bytes, false)),
            Some(AuxiliarySave::A7800Hsc) => session
                .a7800_hsc_write()
                .map(|(id, bytes)| (id, bytes, false)),
            Some(AuxiliarySave::CdBram) => session.cd_bram_write(),
            Some(AuxiliarySave::Pce(store)) => session
                .pce_session()
                .and_then(|pce| pce.save_write(store))
                .map(|(write, base)| {
                    let (id, bytes) = crate::session::save_image(write, base);
                    (id, bytes, false)
                }),
            Some(AuxiliarySave::XbandGame) => session
                .xband_game_write()
                .map(|(id, bytes)| (id, bytes, false)),
            Some(AuxiliarySave::PcfxBackup(store)) => session
                .pcfx_backup_write(store)
                .map(|(id, bytes)| (id, bytes, false)),
            Some(AuxiliarySave::SnesRtc) => session
                .snes_rtc_write(force)
                .map(|(id, bytes)| (id, bytes, false)),
            Some(AuxiliarySave::GbaRtc) => session
                .gba_rtc_write(force)
                .map(|(id, bytes)| (id, bytes, false)),
            Some(AuxiliarySave::LynxNvram) => session
                .lynx_nvram_write()
                .map(|(id, bytes)| (id, bytes, false)),
            Some(AuxiliarySave::LynxLink(seat, store)) => session
                .lynx_link_save_write(seat, store)
                .map(|(id, bytes)| (id, bytes, false)),
            None => {
                if force {
                    session.save_clock_at(self.seat);
                }
                session
                    .save_ram_write_at(self.seat)
                    .map(|(id, bytes)| (id, bytes, false))
            }
        };
        if let Some((id, bytes, backup)) = image {
            if backup {
                self.worker.write_bram((id, bytes), true)?;
            } else {
                self.worker.write((id, bytes))?;
            }
            self.pending = true;
        }
        Ok(())
    }

    fn acknowledge(
        &self,
        session: &mut dyn RuntimeSession,
        (id, result): io_worker::Reply,
    ) -> io::Result<()> {
        let ack = if result.is_ok() {
            WriteAck::Complete
        } else {
            WriteAck::Incomplete
        };
        if self.worker.pcb {
            session.acknowledge_pcb_battery(id, ack);
        } else {
            match self.auxiliary {
                Some(AuxiliarySave::A7800Eeprom) => session.acknowledge_a7800_eeprom(id, ack),
                Some(AuxiliarySave::A7800Hsc) => session.acknowledge_a7800_hsc(id, ack),
                Some(AuxiliarySave::CdBram) => session.acknowledge_cd_bram(id, ack),
                Some(AuxiliarySave::Pce(store)) => {
                    if let Some(pce) = session.pce_session() {
                        pce.acknowledge_save(store, id, ack);
                    }
                }

                Some(AuxiliarySave::XbandGame) => session.acknowledge_xband_game(id, ack),
                Some(AuxiliarySave::LynxNvram) => session.acknowledge_lynx_nvram(id, ack),
                Some(AuxiliarySave::LynxLink(seat, store)) => {
                    session.acknowledge_lynx_link_save(seat, store, id, ack);
                }
                Some(AuxiliarySave::PcfxBackup(store)) => {
                    session.acknowledge_pcfx_backup(store, id, ack);
                }
                Some(AuxiliarySave::SnesRtc) => session.acknowledge_snes_rtc(id, ack),
                Some(AuxiliarySave::GbaRtc) => session.acknowledge_gba_rtc(id, ack),
                None => session.acknowledge_save_ram_at(self.seat, id, ack),
            }
        }
        if let Some(conflict) = result.as_ref().err().and_then(io_worker::card_conflict) {
            if let Some(AuxiliarySave::Pce(store)) = self.auxiliary
                && let Some(pce) = session.pce_session()
            {
                pce.detach_save_conflict(store, conflict.primary());
            } else if let Some(AuxiliarySave::PcfxBackup(store)) = self.auxiliary {
                session.detach_pcfx_backup(store);
            } else {
                session.detach_save_card();
            }
            return Ok(());
        }
        result
    }

    pub(crate) fn wait_pending(&mut self, session: &mut dyn RuntimeSession) -> io::Result<()> {
        if self.pending {
            self.pending = false;
            self.acknowledge(
                session,
                self.worker.replies.recv().map_err(io_worker::worker_gone)?,
            )
        } else {
            Ok(())
        }
    }

    /// Write what is dirty now and wait for it.
    fn commit(&mut self, session: &mut dyn RuntimeSession) -> io::Result<()> {
        // A failed outstanding write leaves the dirty pages eligible for
        // this attempt. Wait for it before forming the image.
        let _ = self.wait_pending(session);
        let result = self
            .offer(session, true)
            .and_then(|()| self.wait_pending(session));
        if result.is_ok() {
            self.failures = 0;
            self.retry_at = None;
            self.pcb_due = None;
        }
        result
    }

    fn finish(mut self, session: &mut dyn RuntimeSession) -> io::Result<()> {
        let result = self.commit(session);
        result.and(self.worker.close())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        io_worker::replace_with,
        tests::{Scratch, VirtualClock},
    };
    use std::{fs, io::Write};
    use top_host_api::{CoreSession, Time};

    struct SaveFixture {
        core: top_test_pattern::TestPatternSession,
        pending: bool,
        id: u64,
        acknowledgements: Vec<WriteAck>,
    }

    impl RuntimeSession for SaveFixture {
        fn core(&mut self) -> &mut dyn CoreSession {
            &mut self.core
        }
        fn cut(&self) -> Time {
            Time::md(0)
        }
        fn ticks_per_second(&self) -> std::num::NonZeroU64 {
            std::num::NonZeroU64::MIN
        }
        fn save_ram_write(&mut self) -> Option<io_worker::Image> {
            self.pending.then_some((self.id, b"new image".to_vec()))
        }
        fn acknowledge_save_ram(&mut self, id: u64, ack: WriteAck) {
            assert_eq!(id, self.id);
            self.acknowledgements.push(ack);
            self.pending = ack == WriteAck::Incomplete;
            self.id += 1;
        }
    }

    #[test]
    fn pcb_worker_retries_the_failed_image_with_new_pages() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use top_session::{PcbBatteryWrite, SavePage};

        let scratch = Scratch::new();
        let path = scratch.0.join("battery.ram");
        fs::write(&path, [0x12]).unwrap();
        let attempts = Arc::new(AtomicUsize::new(0));
        let meter = Arc::clone(&attempts);
        let (worker, _) = SaveWorker::start_pcb_with(path.clone(), 8192, move |path, data| {
            if meter.fetch_add(1, Ordering::Relaxed) == 0 {
                return Err(io::Error::other("injected write failure"));
            }
            io_worker::atomic_replace(path, data)
        })
        .unwrap();
        let write = |id, offset, byte| PcbBatteryWrite {
            id,
            pages: vec![SavePage {
                offset,
                bytes: vec![byte; 4096],
            }],
        };
        worker.write_pcb(write(0, 0, 0x34)).unwrap();
        assert!(worker.replies.recv().unwrap().1.is_err());
        assert_eq!(fs::read(&path).unwrap(), [0x12]);
        worker.write_pcb(write(1, 4096, 0x56)).unwrap();
        worker.replies.recv().unwrap().1.unwrap();
        worker.close().unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[..4096], &[0x34; 4096]);
        assert_eq!(&bytes[4096..], &[0x56; 4096]);
    }

    struct KeepFixture {
        core: top_test_pattern::TestPatternSession,
        set: top_session::save_set::SaveSet,
        store: Option<crate::save_media::SaveStore>,
        kept: Arc<Mutex<Vec<(top_host_api::SaveId, u64)>>>,
    }

    impl RuntimeSession for KeepFixture {
        fn core(&mut self) -> &mut dyn CoreSession {
            &mut self.core
        }
        fn cut(&self) -> Time {
            Time::md(0)
        }
        fn ticks_per_second(&self) -> std::num::NonZeroU64 {
            std::num::NonZeroU64::MIN
        }
        fn saves(&mut self) -> Option<&mut top_session::save_set::SaveSet> {
            Some(&mut self.set)
        }
        fn take_save_store(&mut self) -> Option<crate::save_media::SaveStore> {
            self.store.take()
        }
        fn save_kept(&mut self, id: top_host_api::SaveId, revision: u64) {
            self.kept.lock().unwrap().push((id, revision));
        }
    }

    struct KeepRig<'a> {
        driver: Driver<'a>,
        kept: Arc<Mutex<Vec<(top_host_api::SaveId, u64)>>>,
        _events: crate::EventReceiver,
        _commands: mpsc::Sender<Message>,
        _frames: crate::FrameReceiver,
    }

    fn make_keep_rig<'a>(
        clock: &'a VirtualClock,
        id: top_host_api::SaveId,
        set: top_session::save_set::SaveSet,
        dir: Option<&Path>,
    ) -> KeepRig<'a> {
        use crate::{
            save_media::{FileSize, SaveStore},
            save_names::SaveFiles,
        };

        let kept = Arc::new(Mutex::new(Vec::new()));
        let store = dir.map(|dir| {
            let mut store = SaveStore::open(dir.to_owned()).unwrap();
            let files = SaveFiles {
                memory: Some("b.sav".into()),
                clock: Some("b.rtc".into()),
            };
            store.attach(id, &files, FileSize::Exactly(4)).unwrap();
            store
        });
        let kept_hook = Arc::clone(&kept);
        let (commands, inbox) = mpsc::channel();
        let (outbox, events) = crate::events::channel();
        let (video, frames) = crate::video::frames();
        let (driver, _) = setup(
            clock,
            Ok(None),
            move |_| {
                Ok(KeepFixture {
                    core: top_test_pattern::TestPatternSession::new(),
                    set,
                    store,
                    kept: kept_hook,
                })
            },
            Endpoints {
                input: None,
                inbox,
                outbox,
                video,
                status: Arc::default(),
                playback: PlaybackConfig::default(),
                meganet_server: None,
                content: Vec::new(),
                achievement_hook: None,
            },
            Box::<crate::NullAudioDevice>::default(),
            AudioConfig::default(),
        )
        .unwrap();
        KeepRig {
            driver,
            kept,
            _events: events,
            _commands: commands,
            _frames: frames,
        }
    }

    #[test]
    fn keep_save_notifies_save_kept_only_when_reattaching_a_detached_medium() {
        use top_host_api::{DevicePath, SaveId};
        use top_session::save_set::{DetachReason, Lineage, SaveSet};

        const BACKUP: SaveId = SaveId {
            console: 0,
            decl: 0,
            at: DevicePath::CONSOLE,
        };

        // 1. Attached medium: Ok(()), save_kept is not called.
        let dir = Scratch::new();
        let clock = VirtualClock::default();
        let mut set = SaveSet::new();
        set.add_with_sidecar(BACKUP, &[1; 4], &[0xAA]);
        let mut rig = make_keep_rig(&clock, BACKUP, set, Some(&dir.0));
        rig.driver.keep_save(BACKUP).unwrap();
        assert!(rig.kept.lock().unwrap().is_empty());

        // 2. Detached medium with media store: save_kept fires once with post-keep revision.
        rig.driver.session.saves().unwrap().restored_with_sidecar(
            BACKUP,
            &[1; 4],
            &[0xBB],
            Lineage::Foreign,
        );
        rig.driver.keep_save(BACKUP).unwrap();
        assert_eq!(*rig.kept.lock().unwrap(), [(BACKUP, 1)]);
        rig.driver.close_saves(true).unwrap();

        // 3. Detached medium without a SaveStore (has_media == false): Err, save_kept not called.
        let mut set = SaveSet::new();
        set.add_with_sidecar(BACKUP, &[1; 4], &[0xAA]);
        set.restored_with_sidecar(BACKUP, &[1; 4], &[0xBB], Lineage::Foreign);
        let mut rig = make_keep_rig(&clock, BACKUP, set, None);
        assert!(rig.driver.keep_save(BACKUP).is_err());
        assert!(rig.kept.lock().unwrap().is_empty());

        // 4. Sealed SaveSet: Err, save_kept not called.
        let mut sealed = SaveSet::sealed();
        sealed.add_with_sidecar(BACKUP, &[1; 4], &[0xAA]);
        sealed.detach(BACKUP, DetachReason::Loaded);
        let dir_sealed = Scratch::new();
        let mut rig = make_keep_rig(&clock, BACKUP, sealed, Some(&dir_sealed.0));
        assert!(rig.driver.keep_save(BACKUP).is_err());
        assert!(rig.kept.lock().unwrap().is_empty());
        rig.driver.close_saves(true).unwrap();
    }

    #[cfg(target_os = "linux")]
    fn pcb_fixture() -> (top_core::S32xCdFirmware, top_core::CdToc) {
        use top_content::{ImportOptions, import_cue};
        use top_core::{CdBios, CdBiosStatus, CdModel, CdRegion, S32xCdFirmware, S32xFirmware};

        let dir = PathBuf::from(
            std::env::var_os("TOP_32XCD_FIXTURE_DIR").expect("build testroms/32xcd first"),
        );
        let image = |name| {
            fs::read(dir.join("doubles").join(name))
                .unwrap()
                .into_boxed_slice()
        };
        let firmware = S32xCdFirmware {
            cd: CdBios::new(
                image("cd-bios.bin"),
                CdRegion::Usa,
                CdModel::Model1,
                CdBiosStatus::Candidate,
            )
            .unwrap(),
            adapter: S32xFirmware {
                overlay: image("x32-vectors.bin").try_into().unwrap(),
                master: image("pcb-master.bin").try_into().unwrap(),
                slave: image("pcb-slave.bin").try_into().unwrap(),
            },
        };
        let disc = import_cue(&dir.join("pcb-boot-stack.cue"), &ImportOptions::new()).unwrap();
        (firmware, disc.toc().clone())
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "build testroms/32xcd and set TOP_32XCD_FIXTURE_DIR"]
    fn pcb_battery_write_each_field() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use top_core::{Board, MdOptions, PcbCapacity, PcbConfig, PcbSlot};
        use top_session::{MdSettings, NativeSession};

        const FIELDS: u16 = 400;
        const COUNTER: usize = 0xe0_0080; // Physical page 7, offset $80.
        let (firmware, toc) = pcb_fixture();
        let scratch = Scratch::new();
        let path = scratch.0.join("battery.ram");
        let writes = Arc::new(AtomicUsize::new(0));
        let meter = Arc::clone(&writes);
        let capacity = PcbCapacity::Mib16;
        let (worker, initial) =
            SaveWorker::start_pcb_with(path.clone(), capacity.len_bytes(), move |path, image| {
                io_worker::atomic_replace(path, image)?;
                meter.fetch_add(1, Ordering::Relaxed);
                Ok(())
            })
            .unwrap();
        let mut save = SaveRam::new(GgSeat::A, worker);
        let mut session = MdSettings::new(Board::EARLY_NTSC, MdOptions::default())
            .load_x32cd_disc_with_pcb(
                firmware,
                vec![toc],
                Some(0),
                std::num::NonZeroU64::MIN,
                Some((
                    PcbConfig {
                        capacity,
                        slot: PcbSlot::FIRST,
                        write_protected: false,
                    },
                    initial.as_deref().unwrap_or_default(),
                )),
            )
            .unwrap();
        let (events, _receive) = crate::events::channel();
        let mut pcm = PcmQueue::default();
        let mut run_field = |session: &mut NativeSession<top_core::S32xCd>| {
            pcm.clear();
            let video = false;
            let mut out = FrameOutputs {
                video: VideoOut::None,
                audio: &mut pcm,
                effects: &mut Effects(&events),
            };
            assert_eq!(
                session.run_frame(RunControl { video, ..RETAIN }, &mut out),
                RunOutcome::FrameDone
            );
        };
        let read_counter = || {
            let bytes = fs::read(&path).unwrap();
            u16::from_be_bytes(bytes[COUNTER..COUNTER + 2].try_into().unwrap())
        };
        for _ in 0..22 {
            run_field(&mut session);
        }
        save.commit(&mut session).unwrap();
        let start = read_counter();
        assert!(
            (1..=22).contains(&start),
            "guest must reach the VBlank loop"
        );
        assert_eq!(writes.swap(0, Ordering::Relaxed), 1);

        let mut builder = perf_event::Builder::new().observe_self();
        builder.pinned(true);
        let mut counter = builder.build().unwrap();
        for field in 0..FIELDS {
            counter.enable().unwrap();
            run_field(&mut session);
            save.poll(
                Duration::from_millis(u64::from(field) * 17),
                &mut session,
                &events,
            )
            .unwrap();
            counter.disable().unwrap();
            // The real worker performs the atomic replacement on its own
            // thread. Retire each due write before advancing the test clock.
            save.wait_pending(&mut session).unwrap();
        }
        let count = counter.read_count_and_time().unwrap();
        assert_eq!(count.time_enabled, count.time_running);
        let periodic = writes.load(Ordering::Relaxed);
        assert_eq!(periodic, 2);
        save.finish(&mut session).unwrap();
        let total = writes.load(Ordering::Relaxed);
        assert_eq!(total, 3);
        assert_eq!(read_counter().wrapping_sub(start), FIELDS);
        eprintln!(
            "PCB Play: {} host instructions/field over {FIELDS} fields, {periodic} periodic file writes, {} with close",
            count.count / u64::from(FIELDS),
            total
        );
    }

    pub(super) fn positional_bytes(core: &mut dyn CoreSession) -> Vec<u8> {
        use top_host_api::{StateContext, StateError, StateSink};

        #[derive(Default)]
        struct Bytes(Vec<u8>);
        impl StateSink for Bytes {
            fn write(&mut self, data: &[u8]) -> Result<(), StateError> {
                self.0.extend_from_slice(data);
                Ok(())
            }
        }

        let mut bytes = Bytes::default();
        core.save_state(StateContext::SameInstance, &mut bytes)
            .unwrap();
        bytes.0
    }

    fn lynx_driver<'a>(
        clock: &'a VirtualClock,
        program: &[u8],
    ) -> (
        Driver<'a>,
        crate::FrameReceiver,
        crate::events::EventReceiver,
    ) {
        use std::num::NonZeroU64;
        use top_core::{
            cartridge::lynx::{ResolveOptions, resolve},
            lynx::LynxConfig,
        };
        use top_session::{LynxInitialSaves, LynxSession};

        let mut bytes = vec![0x80, 8, 2, 0];
        bytes.extend_from_slice(&u16::try_from(program.len() + 10).unwrap().to_be_bytes());
        bytes.extend_from_slice(b"BS93");
        bytes.extend_from_slice(program);
        let (_commands, inbox) = mpsc::channel();
        let (outbox, events) = crate::events::channel();
        let (video, frames) = crate::video::frames();
        let (mut driver, _) = setup(
            clock,
            Ok(None),
            |_| {
                let cart = resolve(&bytes, ResolveOptions::default()).unwrap();
                Ok(LynxSession::boot(
                    &cart,
                    LynxConfig::default(),
                    None,
                    LynxInitialSaves::default(),
                    None,
                    NonZeroU64::MIN,
                )
                .unwrap())
            },
            Endpoints {
                input: None,
                inbox,
                outbox,
                video,
                status: Arc::default(),
                playback: PlaybackConfig::default(),
                meganet_server: None,
                achievement_hook: None,
                content: Vec::new(),
            },
            Box::<crate::NullAudioDevice>::default(),
            AudioConfig::default(),
        )
        .unwrap();
        driver.command(Command::Resume).unwrap();
        (driver, frames, events)
    }

    fn rate(hz: u64, denominator: u64) -> top_host_api::Ratio {
        top_host_api::Ratio {
            numerator: hz,
            denominator: denominator.try_into().unwrap(),
        }
    }

    #[test]
    fn lynx_av_info_fps_notification_no_core_poll() {
        let clock = VirtualClock::default();
        // Wait for A, select the 213,360-tick period, then idle.
        let program = [
            0xad, 0xb0, 0xfc, 0x29, 1, 0xf0, 0xf9, 0xa9, 126, 0x8d, 0, 0xfd, 0x80, 0xfe,
        ];
        let (mut driver, mut frames, events) = lynx_driver(&clock, &program);
        driver.refresh = Some(rate(60, 1));
        for _ in 0..20 {
            clock.wait_until(driver.status.deadline.unwrap_or_else(|| clock.now()));
            driver.run(false);
            let _ = frames.take();
            if driver.cadence_locked {
                break;
            }
        }
        assert!(driver.cadence_locked);
        assert_eq!(driver.status.content_rate, Some(rate(200_000, 3339)));
        driver
            .session
            .core()
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Option {
                    key: "lynx.rotation".into(),
                    value: "cw90".into(),
                },
            })
            .unwrap();
        driver
            .session
            .core()
            .push_event(HostEvent {
                at: None,
                kind: HostEventKind::Pad {
                    port: 0,
                    buttons: 1 << 8,
                },
            })
            .unwrap();
        for _ in 0..6 {
            clock.wait_until(driver.status.deadline.unwrap_or_else(|| clock.now()));
            driver.run(false);
            let _ = frames.take();
        }
        let av = driver.status.av_info.unwrap();
        assert_eq!((av.width, av.height, av.aspect), (102, 160, rate(51, 80)));
        assert_eq!(driver.status.content_rate, Some(rate(200_000, 2667)));
        assert_eq!(driver.field_period, Duration::from_micros(13_335));
        assert_eq!(driver.status.pacing, PacingMode::Timer);
        assert!(!driver.cadence_locked);
        assert!(
            events
                .try_iter()
                .any(|event| matches!(event, Event::Discontinuity(Discontinuity::PacingChanged)))
        );
    }

    #[test]
    fn lynx_pacing_75hz_on_60hz_drop_repeat_and_vrr() {
        for (backup, period, native_rate, vrr) in [
            (126, 213_360, rate(200_000, 2667), false),
            (189, 319_200, rate(20_000, 399), false),
            (126, 213_360, rate(200_000, 2667), true),
        ] {
            let clock = VirtualClock::default();
            let (mut driver, mut frames, _) =
                lynx_driver(&clock, &[0xa9, backup, 0x8d, 0, 0xfd, 0x80, 0xfe]);
            driver.refresh = (!vrr).then_some(rate(60, 1));
            // Warm up rate hysteresis, then use an independent host refresh.
            for _ in 0..6 {
                clock.wait_until(driver.status.deadline.unwrap_or_else(|| clock.now()));
                driver.run(false);
                let _ = frames.take();
            }
            assert_eq!(driver.status.content_rate, Some(native_rate));
            let (mut presented, mut repeated, mut completed) = (0, 0, 0);
            let start = clock.now();
            let start_edge = driver.status.cut.edge;
            let dropped_before = frames.dropped();
            for host in 1..=24 {
                let host_edge = start + Duration::from_nanos(host * 1_000_000_000 / 60);
                while let Some(due) = driver.status.deadline.filter(|due| *due <= host_edge) {
                    clock.wait_until(due);
                    driver.run(false);
                    completed += 1;
                    assert_eq!(driver.status.pacing, PacingMode::Timer);
                    let status = driver.audio.status();
                    assert!(status.fill <= status.capacity);
                    assert_eq!(status.underruns, 0);
                    if vrr {
                        assert!(frames.take().is_some());
                        presented += 1;
                    }
                }
                clock.wait_until(host_edge);
                if !vrr {
                    if frames.take().is_some() {
                        presented += 1;
                    } else {
                        repeated += 1;
                    }
                }
            }
            assert_eq!(driver.status.cut.edge - start_edge, completed * period);
            assert!((driver.status.cut.edge - start_edge).abs_diff(6_400_000) <= period);
            if vrr {
                assert_eq!(presented, completed);
                assert_eq!(frames.dropped(), dropped_before);
            } else if backup == 126 {
                assert!(frames.dropped() > dropped_before);
                assert!(presented < completed);
            } else {
                assert!(repeated > 0);
                assert_eq!(presented, completed);
                assert_eq!(frames.dropped(), dropped_before);
            }
        }
    }

    #[test]
    fn lynx_runtime_debug_commands_and_probe_entry() {
        use top_host_api::{Rule, RuleSelector, StepUnit, TraceConfig, WorkspaceCommand, lynx};

        let clock = VirtualClock::default();
        // Loop at $0200: LDA #$42; STA $0080; BRA $0200
        let program = [0xa9, 0x42, 0x85, 0x80, 0x80, 0xfa];
        let (mut driver, mut frames, _events) = lynx_driver(&clock, &program);
        driver.command(Command::Pause).unwrap();
        assert!(driver.status.paused);

        // Verify Probe entry hook exposes the 65SC02 CPU and side-effect-free spaces.
        {
            let probe = driver
                .session
                .core()
                .probe()
                .expect("Lynx session exposes Probe when not in integrity claim");
            assert_eq!(probe.cpus().len(), 1);
            assert_eq!(probe.cpus()[0].name, "65SC02");
            assert_eq!(probe.trace_cpus(), lynx::CPU_MASK);
            let mut byte = [0u8; 1];
            probe.peek(lynx::BUS, 0x0200, &mut byte).unwrap();
            assert_eq!(byte[0], 0xa9);
        }

        // Arm instruction trace and a PC breakpoint through top-runtime Command dispatch.
        driver
            .command(Command::Workspace(WorkspaceCommand::Trace(Some(
                TraceConfig::for_cpus(lynx::CPU_MASK),
            ))))
            .unwrap();
        let Reply::Rule(rule_id) = driver
            .command(Command::SetRule(Rule {
                source: lynx::CPU,
                selector: RuleSelector::Instruction { pc: 0x0202 },
            }))
            .unwrap()
        else {
            panic!("expected Reply::Rule");
        };
        driver.debug_status();
        assert!(driver.status.debugger_armed);

        // Step one instruction via runtime Command::Step.
        let Reply::Rule(step_id) = driver
            .command(Command::Step(StepUnit::Instruction { master: lynx::CPU }))
            .unwrap()
        else {
            panic!("expected Reply::Rule for step");
        };
        assert_ne!(step_id, rule_id);
        driver.run(true);
        let _ = frames.take();
        assert!(driver.status.paused);

        // Clean up rule and trace so Play zero-cost mode is restored.
        driver.command(Command::ClearRule(rule_id)).unwrap();
        driver
            .command(Command::Workspace(WorkspaceCommand::Trace(None)))
            .unwrap();
        driver.debug_status();
        assert!(!driver.status.debugger_armed);
    }

    #[test]
    fn session_digests_are_independent_of_vsync_feedback() {
        let run = |sync: bool| {
            let clock = VirtualClock::default();
            let (commands, inbox) = mpsc::channel();
            let (outbox, _events) = crate::events::channel();
            let (video, mut frames) = crate::video::frames();
            let (mut driver, _) = setup(
                &clock,
                Ok(None),
                |initial| Ok(crate::tests::native(initial)),
                Endpoints {
                    input: None,
                    inbox,
                    outbox,
                    video,
                    status: Arc::default(),
                    playback: PlaybackConfig::default(),
                    meganet_server: None,
                    achievement_hook: None,
                    content: Vec::new(),
                },
                Box::<crate::NullAudioDevice>::default(),
                AudioConfig::default(),
            )
            .unwrap();
            let refresh = top_host_api::Ratio {
                numerator: 60_000,
                denominator: std::num::NonZeroU64::new(1_001).unwrap(),
            };
            commands
                .send(Message::SetVsync(sync.then_some(refresh)))
                .unwrap();
            assert!(!driver.admit_commands());
            driver.command(Command::Resume).unwrap();
            (1..=12)
                .map(|field| {
                    driver.run(false);
                    let (_, ticket) = frames.take_for_present().unwrap();
                    if let Some(ticket) = ticket {
                        clock.wait_until(Duration::from_nanos(field * 1_001_000_000_000 / 60_000));
                        commands
                            .send(Message::Presented(
                                ticket,
                                top_gfx::PresentFeedback::default(),
                            ))
                            .unwrap();
                        assert!(!driver.admit_commands());
                    } else {
                        clock.wait_until(driver.status.deadline.unwrap());
                    }
                    (driver.status.cut, driver.status.digests.unwrap())
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(run(false), run(true));
    }

    #[test]
    #[allow(clippy::too_many_lines)] // One playback trace covers both sides of the rewind.
    fn rewind_reanchors_and_replaces_the_audio_epoch() {
        use sha1::{Digest, Sha1};

        // Hold one pad button across the rewind. Re-latching it must be
        // byte-neutral when the restored machine already has the same value.
        let mut input = crate::input::ScriptedInput::default();
        input.push(
            0,
            crate::input::ControlChange {
                control: crate::input::Control::Key(0x04),
                pressed: true,
            },
        );

        let clock = VirtualClock::default();
        let (_commands, inbox) = mpsc::channel();
        let (outbox, events) = crate::events::channel();
        let (video, mut frames) = crate::video::frames();
        let (mut driver, _pause) = setup(
            &clock,
            Ok(None),
            |initial| Ok(crate::tests::native(initial)),
            Endpoints {
                input: Some(crate::input::Input::new(
                    input,
                    crate::input::default_bindings(),
                )),
                inbox,
                outbox,
                video,
                status: Arc::default(),
                playback: PlaybackConfig::default(),
                meganet_server: None,
                achievement_hook: None,
                content: Vec::new(),
            },
            Box::<crate::NullAudioDevice>::default(),
            AudioConfig::default(),
        )
        .unwrap();

        driver.command(Command::Resume).unwrap();
        let run = |driver: &mut Driver<'_>| {
            if let Some(due) = driver.status.deadline {
                clock.wait_until(due);
            }
            driver.run(false);
            driver
                .session
                .presenter_session()
                .unwrap()
                .digests()
                .unwrap()
        };
        let expected: Vec<_> = (0..8)
            .map(|_| {
                let digest = run(&mut driver);
                (digest, positional_bytes(driver.session.core()))
            })
            .collect();
        assert_eq!(driver.status.rewind_fields, 8);
        assert!(driver.status.audio.primed);
        assert!(driver.status.audio.fill > 0);

        clock.advance(Duration::from_secs(3));
        driver.command(Command::RewindHold(true)).unwrap();
        assert!(driver.status.rewinding);
        assert_eq!(driver.status.audio.band, crate::AudioBand::Muted);
        for field in (1..=6).rev() {
            let now = clock.now();
            driver.rewind_tick(now);
            let due = driver.status.deadline.unwrap();
            assert_eq!(due.checked_sub(now), Some(driver.field_period));
            assert_eq!(driver.status.audio.fill, 0);
            let Some(FramePacket::Software(frame)) = frames.take() else {
                panic!("rewind picture was not published");
            };
            assert_eq!(frame.as_frame().field.unwrap().index, field);
            clock.wait_until(due);
        }
        driver.command(Command::RewindHold(false)).unwrap();
        assert!(!driver.status.rewinding);
        assert!(!driver.status.paused);
        // Compare the entire machine encoding at the cut, then its A/V
        // digests as the original input is replayed.
        assert_eq!(
            Sha1::digest(positional_bytes(driver.session.core())),
            Sha1::digest(&expected[1].1),
        );
        let anchor = clock.now();
        assert_eq!(driver.status.rewind_fields, 2);
        assert_eq!(driver.status.deadline, None);
        assert_eq!(driver.status.audio.fill, 0);
        assert!(!driver.status.audio.primed);
        assert!(
            events
                .try_iter()
                .any(|e| matches!(e, Event::Discontinuity(Discontinuity::Rewind)))
        );

        for (index, (digest, bytes)) in expected[2..].iter().enumerate() {
            assert_eq!(run(&mut driver), *digest);
            assert_eq!(positional_bytes(driver.session.core()), *bytes);
            if index == 0 {
                let due = driver.status.deadline.unwrap();
                assert!(
                    due > anchor && due.checked_sub(anchor).unwrap() < Duration::from_millis(17)
                );
                assert!(!driver.status.audio.primed);
            }
        }
        assert!(driver.status.audio.primed);
    }

    #[test]
    fn load_rewind_reset_pause_and_resume_clear_provider_gun_pulses() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Pulses(Arc<AtomicUsize>);
        impl crate::input::InputProvider for Pulses {
            fn poll(&mut self, _: u64, _: &mut dyn FnMut(crate::input::ControlChange)) {}
            fn clear_gun_pulses(&self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let clock = VirtualClock::default();
        let (_commands, inbox) = mpsc::channel();
        let (outbox, _events) = crate::events::channel();
        let (video, _frames) = crate::video::frames();
        let (mut driver, _) = setup(
            &clock,
            Ok(None),
            |initial| Ok(crate::tests::native(initial)),
            Endpoints {
                input: None,
                inbox,
                outbox,
                video,
                status: Arc::default(),
                playback: PlaybackConfig::default(),
                meganet_server: None,
                achievement_hook: None,
                content: Vec::new(),
            },
            Box::<crate::NullAudioDevice>::default(),
            AudioConfig::default(),
        )
        .unwrap();
        let clears = Arc::new(AtomicUsize::new(0));
        driver.io.input = Some(crate::input::Input::new(Pulses(clears.clone()), vec![]));
        driver.command(Command::RunField).unwrap();
        let Reply::State(slot) = driver
            .command(Command::Save {
                label: "gun".into(),
            })
            .unwrap()
        else {
            panic!("missing slot");
        };
        driver.command(Command::RunField).unwrap();
        driver.command(Command::Load(slot)).unwrap();
        assert_eq!(clears.load(Ordering::SeqCst), 1);
        driver.command(Command::RunField).unwrap();
        driver.command(Command::RunField).unwrap();
        driver.command(Command::Rewind { fields: 1 }).unwrap();
        assert_eq!(clears.load(Ordering::SeqCst), 2);
        driver
            .command(Command::Input(HostEvent {
                at: None,
                kind: HostEventKind::Reset(top_host_api::ResetKind::Soft),
            }))
            .unwrap();
        assert_eq!(clears.load(Ordering::SeqCst), 3);
        driver.command(Command::Resume).unwrap();
        assert_eq!(clears.load(Ordering::SeqCst), 4);
        driver.command(Command::Pause).unwrap();
        assert_eq!(clears.load(Ordering::SeqCst), 5);
        driver.command(Command::Resume).unwrap();
        assert_eq!(clears.load(Ordering::SeqCst), 6);
    }

    #[test]
    fn rewind_history_clears_on_load_reset_and_integrity_changes() {
        let clock = VirtualClock::default();
        let (_commands, inbox) = mpsc::channel();
        let (outbox, _events) = crate::events::channel();
        let (video, _frames) = crate::video::frames();
        let (mut driver, _) = setup(
            &clock,
            Ok(None),
            |initial| Ok(crate::tests::native(initial)),
            Endpoints {
                input: None,
                inbox,
                outbox,
                video,
                status: Arc::default(),
                playback: PlaybackConfig::default(),
                meganet_server: None,
                achievement_hook: None,
                content: Vec::new(),
            },
            Box::<crate::NullAudioDevice>::default(),
            AudioConfig::default(),
        )
        .unwrap();
        driver.command(Command::RunField).unwrap();
        let Reply::State(slot) = driver
            .command(Command::Save {
                label: "first".into(),
            })
            .unwrap()
        else {
            panic!("slot save did not return bytes")
        };
        driver.command(Command::RunField).unwrap();
        assert_eq!(driver.status.rewind_fields, 2);
        driver.command(Command::Load(slot)).unwrap();
        assert_eq!(driver.status.rewind_fields, 0);

        driver.command(Command::RunField).unwrap();
        assert_eq!(driver.status.rewind_fields, 1);
        driver
            .command(Command::Input(top_host_api::HostEvent {
                at: None,
                kind: top_host_api::HostEventKind::Reset(top_host_api::ResetKind::Soft),
            }))
            .unwrap();
        assert_eq!(driver.status.rewind_fields, 0);
        driver.command(Command::RunField).unwrap();
        assert_eq!(driver.status.rewind_fields, 0);
        driver.command(Command::RunField).unwrap();
        assert_eq!(driver.status.rewind_fields, 1);

        driver.command(Command::SetIntegrityMode(true)).unwrap();
        assert_eq!(driver.status.rewind_fields, 0);
        for request in [Command::RewindHold(true), Command::Rewind { fields: 1 }] {
            assert!(matches!(
                driver.command(request),
                Err(CommandError::State(StateError::Refused))
            ));
        }
        driver.command(Command::FastForward(true)).unwrap();
        assert_eq!(
            driver.status.fast_forward,
            Some(crate::FastForwardSpeed::Unlimited)
        );
        driver.command(Command::SetIntegrityMode(false)).unwrap();
        assert_eq!(driver.status.rewind_fields, 0);
        driver.command(Command::RunField).unwrap();
        assert_eq!(driver.status.rewind_fields, 1);
    }

    #[test]
    fn entering_rewind_immediately_publishes_a_pending_save_failure() {
        let scratch = Scratch::new();
        let save = SaveWorker::start_with(scratch.0.join("save.srm"), |_, _| {
            Err(io::Error::other("injected write failure"))
        })
        .unwrap();
        let clock = VirtualClock::default();
        let (commands, inbox) = mpsc::channel();
        let (outbox, events) = crate::events::channel();
        let (video, _frames) = crate::video::frames();
        let status = Arc::default();
        let (mut driver, _pause) = setup(
            &clock,
            Ok(Some(save)),
            |initial| Ok(crate::tests::native(initial)),
            Endpoints {
                input: None,
                inbox,
                outbox,
                video,
                status: Arc::clone(&status),
                playback: PlaybackConfig::default(),
                meganet_server: None,
                achievement_hook: None,
                content: Vec::new(),
            },
            Box::<crate::NullAudioDevice>::default(),
            AudioConfig::default(),
        )
        .unwrap();

        driver.command(Command::RunField).unwrap();
        driver.poll_save(clock.now()).unwrap();
        assert!(driver.saves[0].pending);
        assert_eq!(status.lock().unwrap().save_failures, 0);

        commands
            .send(Message::Command(0, Command::RewindHold(true)))
            .unwrap();
        assert!(!driver.admit_commands());
        let snapshot = *status.lock().unwrap();
        assert!(snapshot.rewinding);
        assert_eq!(snapshot.save_failures, 1);
        assert!(
            std::iter::from_fn(|| events.try_recv().ok())
                .any(|event| matches!(event, Event::SaveFailed(_)))
        );
        driver.close_saves(false).unwrap();
    }

    #[test]
    fn consecutive_failures_back_off_to_one_minute_then_success_resets_the_delay() {
        let scratch = Scratch::new();
        let mut attempt = 0;
        let (worker, _) = SaveWorker::start_with(scratch.0.join("save.srm"), move |_, _| {
            attempt += 1;
            if attempt == 9 {
                Ok(())
            } else {
                Err(io::Error::other("injected"))
            }
        })
        .unwrap();
        let clock = VirtualClock::default();
        let mut session = SaveFixture {
            core: top_test_pattern::TestPatternSession::new(),
            pending: true,
            id: 0,
            acknowledgements: Vec::new(),
        };
        let (events, _inbox) = crate::events::channel();
        let mut save = SaveRam::new(GgSeat::A, worker);
        for delay in [1, 2, 4, 8, 16, 32, 60, 60, 0, 1] {
            save.poll(clock.now(), &mut session, &events).unwrap();
            assert!(save.pending);
            while save.pending {
                thread::park();
                save.poll(clock.now(), &mut session, &events).unwrap();
            }
            if delay == 0 {
                assert_eq!(save.failures, 0);
                assert_eq!(save.retry_at, None);
                session.pending = true;
            } else {
                let delay = Duration::from_secs(delay);
                assert_eq!(save.retry_at, Some(clock.now() + delay));
                clock.advance(delay);
            }
        }
        save.worker.close().unwrap();
    }

    #[test]
    fn failed_partial_file_write_preserves_old_file_and_retries_on_virtual_deadline() {
        let scratch = Scratch::new();
        let path = scratch.0.join("save.srm");
        fs::write(&path, b"old image").unwrap();
        let mut first = true;
        let (worker, initial) = SaveWorker::start_with(path.clone(), move |path, data| {
            replace_with(path, |file| {
                if std::mem::take(&mut first) {
                    file.write_all(&data[..3])?;
                    return Err(io::Error::other("injected partial write"));
                }
                file.write_all(data)
            })
        })
        .unwrap();
        assert_eq!(initial.as_deref(), Some(b"old image".as_slice()));

        let clock = VirtualClock::default();
        let mut session = SaveFixture {
            core: top_test_pattern::TestPatternSession::new(),
            pending: true,
            id: 0,
            acknowledgements: Vec::new(),
        };
        let (events, inbox) = crate::events::channel();
        let mut save = SaveRam::new(GgSeat::A, worker);
        save.poll(clock.now(), &mut session, &events).unwrap();
        while save.pending {
            thread::park();
            save.poll(clock.now(), &mut session, &events).unwrap();
        }
        assert!(matches!(inbox.try_recv(), Ok(Event::SaveFailed(_))));
        assert_eq!(fs::read(&path).unwrap(), b"old image");
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
        assert_eq!(session.acknowledgements, [WriteAck::Incomplete]);
        assert_eq!(save.failures, 1);

        clock.advance(RETRY_DELAY.saturating_sub(Duration::from_nanos(1)));
        save.poll(clock.now(), &mut session, &events).unwrap();
        assert!(!save.pending);
        clock.advance(Duration::from_nanos(1));
        save.poll(clock.now(), &mut session, &events).unwrap();
        assert!(save.pending);
        while save.pending {
            thread::park();
            save.poll(clock.now(), &mut session, &events).unwrap();
        }
        assert_eq!(save.failures, 0);
        save.worker.close().unwrap();
        assert_eq!(fs::read(path).unwrap(), b"new image");
        assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 1);
        assert_eq!(
            session.acknowledgements,
            [WriteAck::Incomplete, WriteAck::Complete]
        );
    }
}

#[cfg(test)]
mod achievement_tests;
#[cfg(test)]
mod cheat_tests;
#[cfg(test)]
mod clock_tests;
#[cfg(test)]
mod history_bench;
#[cfg(test)]
pub(crate) mod movie_tests;
#[cfg(test)]
mod pacing_tests;
#[cfg(test)]
mod pause_tests;
#[cfg(test)]
mod repeat_tests;
#[cfg(test)]
mod rewind_tests;
#[cfg(test)]
mod slot_tests;
#[cfg(test)]
mod unit_tests;
