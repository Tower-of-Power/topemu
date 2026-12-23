// SPDX-License-Identifier: MPL-2.0
//! Native 3DO runtime and the per-profile 32 KiB `LinkedMem` writer.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use top_core::tdo::NVRAM_LEN;
pub use top_core::tdo::{TdoClockMultiplier, TdoConfig, TdoDisc, TdoFirmware, TdoProfile};
use top_host_api::{
    CoreSession, DebugError, Effect, EffectKind, FrameRef, Message, MessageLevel, MessageTarget,
    MessageType, SourceId, Time,
};
use top_session::{FrameDigests, IntegrityClaim, TdoSession, WriteAck, tdo_nvram_filename};

use crate::{
    AudioFamily, CdTrayStatus, Clock, FieldCadence, FixedVsyncField, FrameReceiver, Runtime,
    RuntimeOptions, RuntimeSession,
    io_worker::atomic_replace,
    performance::{Callbacks, Stage},
    session::RuntimeRewind,
};

/// Resolved 3DO launch parameters. The disc backing is optional and immutable.
#[derive(Clone)]
pub struct TdoLaunch {
    pub config: TdoConfig,
    pub firmware: TdoFirmware,
    pub disc: Option<TdoDisc>,
    pub instance: NonZeroU64,
}

impl Runtime {
    /// Start a paused 3DO runtime. Supplying a save directory opens the
    /// resolved console profile's shared `LinkedMem` disk.
    ///
    /// # Errors
    /// Returns profile save, audio, thread-start or machine boot errors.
    pub fn spawn_tdo(
        clock: impl Clock + Send + 'static,
        save_directory: Option<PathBuf>,
        options: RuntimeOptions,
        launch: TdoLaunch,
    ) -> io::Result<(Self, FrameReceiver)> {
        Self::spawn_with(clock, None, options, move |_| {
            TdoRuntimeSession::open(launch, save_directory.as_deref())
        })
    }
}

/// A 3DO session with an optional runtime-owned durable writer.
pub struct TdoRuntimeSession {
    session: TdoSession,
    writer: Option<Writer>,
    notice: Option<Effect>,
}

impl From<TdoSession> for TdoRuntimeSession {
    fn from(session: TdoSession) -> Self {
        Self {
            session,
            writer: None,
            notice: None,
        }
    }
}

impl TdoRuntimeSession {
    /// Boot with the selected 3DO profile, optionally backed by a durable save.
    ///
    /// # Errors
    /// Refuses unreadable or wrong-sized saves, invalid boot data or worker errors.
    pub fn open(launch: TdoLaunch, directory: Option<&Path>) -> io::Result<Self> {
        let store = directory
            .map(|directory| {
                ProfileDisk::open(directory.join(tdo_nvram_filename(launch.config.profile)))
            })
            .transpose()?;
        let initial = store.as_ref().and_then(|store| store.image.as_deref());
        let session = TdoSession::boot(
            launch.config,
            launch.firmware,
            launch.disc,
            launch.instance,
            initial,
        )
        .map_err(io::Error::other)?;
        let writer = store.map(Writer::start).transpose()?;
        Ok(Self {
            session,
            writer,
            notice: None,
        })
    }

    /// Access native input submission, movie playback, and checkpoint controls.
    pub fn session(&mut self) -> &mut TdoSession {
        &mut self.session
    }

    fn offer(&mut self) -> io::Result<bool> {
        let Some(writer) = &mut self.writer else {
            return Ok(false);
        };
        if writer.pending {
            return Ok(true);
        }
        let Some(write) = self.session.nvram_write().cloned() else {
            return Ok(false);
        };
        let image = crate::session::save_image(&write, self.session.persisted_nvram());
        writer.send(image)?;
        Ok(true)
    }

    fn settle(&mut self, (id, result): Reply) -> io::Result<()> {
        let ack = if result.is_ok() {
            WriteAck::Complete
        } else {
            WriteAck::Incomplete
        };
        self.session.acknowledge_nvram(id, ack);
        if result.as_ref().is_err_and(is_conflict) {
            self.session.nvram_conflict();
        }
        result
    }

    fn report_error(&mut self, error: &io::Error) {
        self.notice = Some(Effect {
            time: self.session.cut(),
            source: SourceId::MEDIA,
            ordinal: 0,
            kind: EffectKind::Message(Message {
                text: format!("3DO NVRAM: {error}"),
                duration_ms: 5_000,
                priority: 1,
                level: MessageLevel::Error,
                target: MessageTarget::All,
                kind: MessageType::Notification,
                progress: -1,
            }),
        });
        if let Some(writer) = &mut self.writer {
            writer.retry_after = Some(Instant::now() + Duration::from_secs(1));
        }
    }

    fn poll_writer(&mut self) -> io::Result<()> {
        let Some(writer) = &mut self.writer else {
            return Ok(());
        };
        if let Some(reply) = writer.poll()? {
            self.settle(reply)?;
        }
        if self.writer.as_ref().is_some_and(|writer| {
            writer
                .retry_after
                .is_none_or(|retry| Instant::now() >= retry)
        }) {
            self.offer()?;
        }
        Ok(())
    }

    fn wait_write(&mut self) -> io::Result<()> {
        let reply = self
            .writer
            .as_mut()
            .map(Writer::wait)
            .transpose()?
            .flatten();
        reply.map_or(Ok(()), |reply| self.settle(reply))
    }

    fn flush_writer(&mut self) -> io::Result<()> {
        self.wait_write().or_else(|error| {
            if is_conflict(&error) {
                Err(error)
            } else {
                Ok(())
            }
        })?;
        if self.offer()? {
            self.wait_write()?;
        }
        Ok(())
    }
}

impl RuntimeSession for TdoRuntimeSession {
    fn core(&mut self) -> &mut dyn CoreSession {
        &mut self.session
    }

    fn cut(&self) -> Time {
        self.session.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.session.ticks_per_second()
    }

    fn audio_family(&self) -> AudioFamily {
        AudioFamily::TDO
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.session.machine_identity().1)
    }

    fn cd_tray(&mut self) -> Option<CdTrayStatus> {
        let (open, present) = self.session.tray();
        let count = u32::from(self.session.has_disc());
        CdTrayStatus::new(open, count, if present || open { 0 } else { count })
    }

    fn slot_ready(&self) -> bool {
        self.session.slot_ready()
    }

    fn fixed_vsync_field(&self) -> Option<FixedVsyncField> {
        Some(FixedVsyncField {
            ticks: self.session.fixed_field_ticks(),
            tolerance: self.session.cadence_tolerance(),
        })
    }

    fn take_field_cadence(&mut self) -> Option<FieldCadence> {
        let (ticks, aligned) = self.session.take_field_cadence()?;
        Some(FieldCadence { ticks, aligned })
    }

    fn restored_picture(&self) -> Option<FrameRef<'_>> {
        self.session.retained_picture()
    }

    fn software_gun_geometry(&self) -> Option<top_host_api::GunGeometry> {
        self.session.gun_geometry()
    }

    fn export_cd_bram(&self) -> Option<&[u8]> {
        Some(self.session.export_nvram())
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(&mut self.session)
    }

    fn port_one_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.session, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        top_host_api::PortSet::device(&self.session, 1)
    }

    fn frame_digests(&mut self) -> Option<FrameDigests> {
        self.session.digests()
    }

    fn performance_root(&self) -> Stage {
        Stage::Scheduler
    }

    fn set_profiling(&mut self, hooks: Option<Callbacks>) {
        self.session.set_profiling(hooks);
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), DebugError> {
        if enabled {
            self.session.enter_integrity_claim(IntegrityClaim::Hardcore)
        } else {
            self.session.leave_integrity_claim();
            Ok(())
        }
    }

    fn enabled_cheats(&self) -> Option<&top_cheats::Patches> {
        Some(self.session.cheats())
    }

    fn set_cheats(&mut self, patches: top_cheats::Patches) -> top_cheats::Support {
        self.session.set_cheats(patches)
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (
            self.session.integrity_mode(),
            self.session.outside_writes() != 0,
        )
    }

    fn poll_durable(&mut self) {
        if let Err(error) = self.poll_writer() {
            self.report_error(&error);
        }
    }

    fn take_save_notice(&mut self) -> Option<Effect> {
        self.notice.take()
    }

    fn commit_durable(&mut self) -> io::Result<()> {
        let result = self.flush_writer();
        if let Err(error) = &result {
            self.report_error(error);
        }
        result
    }

    fn finish_console(&mut self) -> io::Result<()> {
        let result = self.commit_durable();
        self.writer = None;
        result
    }
}

impl AudioFamily {
    /// CLIO's canonical PCM uses the reference unity-gain runtime path.
    pub const TDO: Self = Self::MegaDrive;
}

struct ProfileDisk {
    path: PathBuf,
    lock: File,
    generation_path: PathBuf,
    generation: u64,
    image: Option<Vec<u8>>,
}

impl ProfileDisk {
    fn open(path: PathBuf) -> io::Result<Self> {
        let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(parent)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.with_extension("nvram.lock"))?;
        let generation_path = path.with_extension("nvram.generation");
        lock_exclusive(&lock)?;
        let generation = read_generation(&generation_path)?;
        let image = read_image(&path)?;
        unlock(&lock)?;
        Ok(Self {
            path,
            lock,
            generation_path,
            generation,
            image,
        })
    }

    fn write(&mut self, image: Vec<u8>) -> io::Result<()> {
        lock_exclusive(&self.lock)?;
        let result = self.write_locked(image);
        let unlock = unlock(&self.lock);
        result.and(unlock)
    }

    fn write_locked(&mut self, image: Vec<u8>) -> io::Result<()> {
        if read_generation(&self.generation_path)? != self.generation
            || read_image(&self.path)? != self.image
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                ProfileConflict,
            ));
        }
        let next = self
            .generation
            .checked_add(1)
            .ok_or_else(|| io::Error::other("profile generation exhausted"))?;
        let reservation = atomic_replace(&self.generation_path, &next.to_le_bytes());
        // A final directory sync may fail after either rename succeeds.
        if reservation.is_ok()
            || read_generation(&self.generation_path).is_ok_and(|found| found == next)
        {
            self.generation = next;
        }
        reservation?;
        let written = atomic_replace(&self.path, &image);
        if written.is_ok()
            || read_image(&self.path).is_ok_and(|found| found.as_ref() == Some(&image))
        {
            self.image = Some(image);
        }
        written
    }
}

#[cfg(any(unix, windows))]
fn lock_exclusive(file: &File) -> io::Result<()> {
    fs2::FileExt::lock_exclusive(file)
}

#[cfg(any(unix, windows))]
fn unlock(file: &File) -> io::Result<()> {
    fs2::FileExt::unlock(file)
}

#[cfg(not(any(unix, windows)))]
fn lock_exclusive(_: &File) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[cfg(not(any(unix, windows)))]
fn unlock(_: &File) -> io::Result<()> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

#[derive(Debug)]
struct ProfileConflict;

impl std::fmt::Display for ProfileConflict {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("the console profile save changed since this session opened it")
    }
}

impl std::error::Error for ProfileConflict {}

fn is_conflict(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(<dyn std::error::Error + Send + Sync>::is::<ProfileConflict>)
}

fn read_optional(path: &Path, size: usize) -> io::Result<Option<Vec<u8>>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut image = Vec::with_capacity(size);
    file.take(size as u64 + 1).read_to_end(&mut image)?;
    if image.len() != size {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{}: expected {size} bytes for the 3DO profile",
                path.display()
            ),
        ));
    }
    Ok(Some(image))
}

fn read_image(path: &Path) -> io::Result<Option<Vec<u8>>> {
    read_optional(path, NVRAM_LEN)
}

fn read_generation(path: &Path) -> io::Result<u64> {
    let Some(bytes) = read_optional(path, size_of::<u64>())? else {
        return Ok(0);
    };
    Ok(u64::from_le_bytes(
        bytes.try_into().map_err(|_| io::ErrorKind::InvalidData)?,
    ))
}

type Offer = (u64, Vec<u8>);
type Reply = (u64, io::Result<()>);

struct Writer {
    send: Option<Sender<Offer>>,
    replies: Receiver<Reply>,
    join: Option<JoinHandle<()>>,
    pending: bool,
    retry_after: Option<Instant>,
}

impl Writer {
    fn start(mut disk: ProfileDisk) -> io::Result<Self> {
        let (send, offers) = mpsc::channel::<Offer>();
        let (answers, replies) = mpsc::channel();
        let core = thread::current();
        let join = thread::Builder::new()
            .name("top-tdo-nvram".into())
            .spawn(move || {
                for (id, image) in offers {
                    if answers.send((id, disk.write(image))).is_err() {
                        break;
                    }
                    core.unpark();
                }
            })?;
        Ok(Self {
            send: Some(send),
            replies,
            join: Some(join),
            pending: false,
            retry_after: None,
        })
    }

    fn send(&mut self, image: Offer) -> io::Result<()> {
        self.send
            .as_ref()
            .ok_or_else(disconnected)?
            .send(image)
            .map_err(|_| disconnected())?;
        self.pending = true;
        Ok(())
    }

    fn poll(&mut self) -> io::Result<Option<Reply>> {
        if !self.pending {
            return Ok(None);
        }
        match self.replies.try_recv() {
            Ok(reply) => {
                self.pending = false;
                Ok(Some(reply))
            }
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => {
                self.pending = false;
                Err(disconnected())
            }
        }
    }

    fn wait(&mut self) -> io::Result<Option<Reply>> {
        if !self.pending {
            return Ok(None);
        }
        self.pending = false;
        self.replies.recv().map(Some).map_err(|_| disconnected())
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        drop(self.send.take());
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn disconnected() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "3DO NVRAM worker disconnected")
}

/// Snapshot of a durable 3DO profile, with the generation used to reject stale edits.
pub struct ProfileNvram(ProfileDisk);

impl ProfileNvram {
    /// Open the saved profile disk without involving a running emulation timeline.
    ///
    /// # Errors
    /// Returns an error if the profile lock or saved data cannot be read.
    pub fn open(path: PathBuf) -> io::Result<Self> {
        ProfileDisk::open(path).map(Self)
    }

    /// The saved bytes, if the console has written the profile.
    #[must_use]
    pub fn image(&self) -> Option<&[u8]> {
        self.0.image.as_deref()
    }

    /// Commit an updated image under the same lock as the runtime writer.
    ///
    /// # Errors
    /// Refuses a stale generation, an absent disk, an invalid image length or
    /// a failed atomic write.
    pub fn replace(&mut self, image: Vec<u8>) -> io::Result<()> {
        if self.0.image.is_none() || image.len() != NVRAM_LEN {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.0.write(image)
    }
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;
    use top_core::tdo::{ROM_LEN, TdoProfile};
    use top_host_api::{
        AudioSink, EffectSink, ExecutionPhase, FrameOutputs, PcmBatch, RunControl, RunOutcome,
        StateContext, VideoOut,
    };
    use top_session::TdoNvramStatus;

    const MARKER: usize = 0x100;

    fn launch(byte: u8) -> TdoLaunch {
        let words = [
            0xe59f_1008_u32,               // ldr r1, [pc, #8]
            0xe3a0_0000 | u32::from(byte), // mov r0, #byte
            0xe581_0000,                   // str r0, [r1]
            0xeaff_fffe,                   // b .
            0x0314_0400,
        ];
        let mut rom = vec![0; ROM_LEN].into_boxed_slice();
        for (page, word) in rom.chunks_exact_mut(4).zip(words) {
            page.copy_from_slice(&word.to_be_bytes());
        }
        TdoLaunch {
            config: TdoConfig::default(),
            firmware: TdoFirmware::synthetic(rom, None).unwrap(),
            disc: None,
            instance: NonZeroU64::MIN,
        }
    }

    struct Ignore;

    impl AudioSink for Ignore {
        fn push(&mut self, _: PcmBatch<'_>) {}
    }

    impl EffectSink for Ignore {
        fn stage(&mut self, _: Effect) {}
    }

    fn frame(runtime: &mut TdoRuntimeSession) {
        let mut output = FrameOutputs {
            video: VideoOut::None,
            audio: &mut Ignore,
            effects: &mut Ignore,
        };
        let control = RunControl {
            video: false,
            audio: false,
            audio_never_needed: false,
            phase: ExecutionPhase::Retained,
        };
        assert_eq!(
            runtime.core().run_frame(control, &mut output),
            RunOutcome::FrameDone
        );
    }

    #[test]
    fn conflicting_profile_writer_and_detached_unload_preserve_the_newer_disk() {
        let scratch = crate::tests::Scratch::new();
        let directory = Some(scratch.0.as_path());
        let mut first = TdoRuntimeSession::open(launch(0x5a), directory).unwrap();
        let mut competing = TdoRuntimeSession::open(launch(0xa5), directory).unwrap();
        let old = first.session().save_bytes(StateContext::File).unwrap();

        frame(&mut first);
        first.commit_durable().unwrap();
        frame(&mut competing);
        let conflict = competing.commit_durable().unwrap_err();
        assert!(is_conflict(&conflict));
        assert_eq!(competing.session().nvram_status(), TdoNvramStatus::Conflict);
        competing.finish_console().unwrap();

        first
            .session()
            .load_bytes(StateContext::File, &old)
            .unwrap();
        assert_eq!(first.session().nvram_status(), TdoNvramStatus::Detached);
        assert_eq!(first.session().export_nvram()[MARKER], 0);
        frame(&mut first);
        first.finish_console().unwrap();

        let path = scratch.0.join(tdo_nvram_filename(TdoProfile::Fz1Usa));
        let saved = fs::read(&path).unwrap();
        assert_eq!(saved.len(), NVRAM_LEN);
        assert_eq!(saved[MARKER], 0x5a);
        assert_eq!(
            read_generation(&path.with_extension("nvram.generation")).unwrap(),
            1
        );
        let mut reopened = TdoRuntimeSession::open(launch(0x77), directory).unwrap();
        assert_eq!(reopened.session().export_nvram(), saved);
        reopened.finish_console().unwrap();
    }

    #[test]
    fn runtime_profiler_and_field_cadence_use_the_3do_scheduler_grid() {
        let mut runtime = TdoRuntimeSession::open(launch(0x55), None).unwrap();
        let root = runtime.performance_root();
        assert_eq!(root, Stage::Scheduler);
        assert_eq!(runtime.audio_family(), AudioFamily::TDO);
        assert_eq!(runtime.ticks_per_second().get(), 264_600_000_000);
        let ((), measured) = crate::performance::measure(false, root, |hooks| {
            runtime.set_profiling(Some(hooks));
            frame(&mut runtime);
            runtime.set_profiling(None);
        });
        let cadence = runtime.take_field_cadence().unwrap();
        assert!(cadence.aligned);
        assert_eq!(cadence.ticks, runtime.cut().edge);
        assert_eq!(measured.work[Stage::Scheduler as usize], cadence.ticks);
        let fixed = runtime.fixed_vsync_field().unwrap();
        assert!(cadence.ticks.abs_diff(fixed.ticks) <= fixed.tolerance);
        // The next field has the other length and also stays in the window.
        frame(&mut runtime);
        let second = runtime.take_field_cadence().unwrap();
        assert_ne!(second.ticks, cadence.ticks);
        assert_eq!(cadence.ticks + second.ticks, 2 * fixed.ticks);
        assert!(second.ticks.abs_diff(fixed.ticks) <= fixed.tolerance);
    }
}
