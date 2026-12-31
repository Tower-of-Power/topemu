// SPDX-License-Identifier: MPL-2.0
//! Immutable MMI binding and exact Mega LD presentation worker.
use crate::{
    RuntimeSession,
    launch::mcd::{self, MldMedia, ReplayLaunchError},
    movie::BenchMovie,
    session::RuntimeRewind,
};
use std::{
    collections::VecDeque,
    io,
    num::NonZeroU64,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};
use top_content::mmi::{self, MmiSet, RgbPicture};
use top_host_api::{CoreSession, MediaControl, PortSet, StateError};
use top_session::{
    MdSettings, WriteAck,
    mld::{
        Completion, DecodeStats, Decoder, Evidence, Fault, LdRegion, MldSession, PictureKey,
        Request, Worker,
    },
};

/// A failure to bind the admitted set or start its presentation worker.
#[derive(Debug)]
pub enum SessionError {
    Machine(top_core::CdLoadError),
    Worker(io::Error),
}

/// Build a PAC session whose guest media and presentation worker share the
/// same admitted MMI set.
///
/// # Errors
/// Returns a PAC configuration or host thread creation error.
pub fn session(
    config: top_core::Mode2Config,
    tmss_rom: Box<[u8]>,
    instance: NonZeroU64,
    media: Arc<MmiSet>,
    inserted: Option<u32>,
) -> Result<top_session::mld::MldSession, SessionError> {
    let sides = media.sides().iter().map(top_core::LdSide::from).collect();
    let worker = DecodeWorker::new(media).map_err(SessionError::Worker)?;
    top_session::mld::MldSession::new(
        config,
        tmss_rom,
        instance,
        sides,
        inserted,
        Some(Box::new(worker)),
    )
    .map_err(SessionError::Machine)
}

/// A core-thread reply. Ordinary platforms return no Mega LD session.
pub type Reply<T> = mpsc::Receiver<Option<T>>;

/// Latest retained evidence and presentation readings for the desktop.
#[derive(Clone, Copy, Debug, Default)]
pub struct Status {
    pub evidence: Option<Evidence>,
    pub decode: DecodeStats,
    pub fault: Option<Fault>,
}

/// Prepare the host worker and boot configuration using a verified PAC BIOS.
#[derive(Clone)]
pub struct Prepared {
    settings: MdSettings,
    bios: top_core::CdBios,
    media: Option<Arc<MmiSet>>,
}

impl Prepared {
    #[must_use]
    pub fn new(settings: MdSettings, bios: top_core::CdBios, media: Option<Arc<MmiSet>>) -> Self {
        Self {
            settings,
            bios,
            media,
        }
    }

    /// # Errors
    /// Reports power-on, worker creation and backup RAM errors.
    pub fn session(self, instance: NonZeroU64, bram: Option<&[u8]>) -> io::Result<MldSession> {
        let (sides, worker, inserted) = if let Some(media) = self.media {
            let sides = media.sides().iter().map(top_core::LdSide::from).collect();
            let worker = Box::new(DecodeWorker::new(media)?) as Box<dyn Worker>;
            (sides, Some(worker), Some(0))
        } else {
            // The empty-tray compositor still projects the PAC's VDP picture.
            (
                Vec::new(),
                Some(Box::new(DecodeWorker::empty()?) as Box<dyn Worker>),
                None,
            )
        };
        let mut session =
            MldSession::configured(self.settings, self.bios, instance, sides, inserted, worker)
                .map_err(pac_start_error)?;
        if let Some(bram) = bram {
            session.load_initial_cd_bram(bram).map_err(|error| {
                io::Error::other(match error {
                    StateError::Invalid => "The Sega PAC backup RAM file must be 8,192 bytes.",
                    _ => "The Sega PAC backup RAM file could not be loaded before startup.",
                })
            })?;
        }
        Ok(session)
    }

    /// Power on the machine of `movie` with this firmware and disc set. The
    /// side in the player and the backup RAM come from the movie.
    ///
    /// # Errors
    /// Refuses what [`mcd::from_ld_movie`] refuses.
    pub fn replay(self, movie: &BenchMovie) -> Result<MldSession, ReplayLaunchError> {
        let media = MldMedia {
            bios: self.bios.bytes(),
            mmi: self.media,
        };
        mcd::from_ld_movie(movie, media, &self.settings)
    }
}

fn pac_start_error(error: top_core::CdLoadError) -> io::Error {
    use top_core::CdLoadError;
    io::Error::other(match error {
        CdLoadError::Bios(_) | CdLoadError::IncompatibleBiosBoard => {
            "This firmware cannot start the Sega PAC. Choose a verified Sega PAC BIOS in Settings."
        }
        CdLoadError::BiosRegionMismatch { .. } => {
            "The Sega PAC BIOS and the selected machine region must match."
        }
        CdLoadError::InvalidProfile => {
            "The selected machine settings or disc set cannot run on Mega LD."
        }
        CdLoadError::MissingDiscFingerprint => {
            "The LaserDisc set is missing its verified media identity."
        }
        CdLoadError::Md(_) | CdLoadError::CartridgeConflict(_) => {
            "Could not initialize the Mega Drive hardware for the Sega PAC."
        }
    })
}

const CACHE_PICTURES: usize = 4;

struct Ready {
    key: PictureKey,
    picture: RgbPicture,
    prefetched_at: Option<Instant>,
}

struct Pictures {
    media: Option<Arc<MmiSet>>,
    ready: Vec<Ready>,
    seen: Vec<PictureKey>,
    requested_at: Instant,
    decode_time: Duration,
    stats: DecodeStats,
    #[cfg(test)]
    decodes: Arc<std::sync::atomic::AtomicUsize>,
}

impl Pictures {
    fn decode(&self, key: PictureKey) -> Option<RgbPicture> {
        let side = self
            .media
            .as_ref()?
            .sides()
            .iter()
            .find(|s| s.identity() == key.side)?;
        let r = side.video.regions();
        let (offset, count) = match key.region {
            LdRegion::LeadIn => (0, r.lead_in),
            LdRegion::Active => (r.lead_in, r.active),
            LdRegion::LeadOut => (r.lead_in.checked_add(r.active)?, r.lead_out),
        };
        if key.index >= count || side.video.dimensions() != (910, 525) {
            return None;
        }
        mmi::decode(side, offset.checked_add(key.index)?).ok()
    }
}

impl Pictures {
    fn lookup(&mut self, key: PictureKey, prefetch: bool) -> Option<&[u8]> {
        // Count only the first lookup of each key by the selected projection.
        let first = !prefetch && !self.seen.contains(&key);
        if first {
            self.seen.push(key);
            self.stats.requests += 1;
        }
        if let Some(index) = self.ready.iter().position(|ready| ready.key == key) {
            let mut ready = self.ready.remove(index);
            if first && let Some(decoded_at) = ready.prefetched_at.take() {
                if decoded_at <= self.requested_at {
                    self.stats.prefetch_hits += 1;
                } else {
                    // This pass still had to wait for the requested decode.
                    self.stats.misses += 1;
                }
            }
            self.ready.push(ready);
        } else {
            self.stats.misses += u64::from(first);
            let start = Instant::now();
            let picture = self.decode(key);
            if !prefetch {
                self.decode_time += start.elapsed();
            }
            let picture = picture?;
            #[cfg(test)]
            self.decodes
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if self.ready.len() == CACHE_PICTURES {
                self.ready.remove(0);
            }
            self.ready.push(Ready {
                key,
                picture,
                prefetched_at: prefetch.then(Instant::now),
            });
        }
        Some(&self.ready.last()?.picture.pixels)
    }
}

impl Decoder for Pictures {
    fn picture(&mut self, key: PictureKey) -> Option<&[u8]> {
        self.lookup(key, false)
    }
}

enum Job {
    Prefetch([Option<PictureKey>; 3]),
    Present(Request, Instant, mpsc::Sender<(Completion, DecodeStats)>),
}

pub struct DecodeWorker {
    send: mpsc::SyncSender<Job>,
    stats: DecodeStats,
    #[cfg(test)]
    decodes: Arc<std::sync::atomic::AtomicUsize>,
}

impl DecodeWorker {
    /// # Errors
    /// Returns the host thread creation error.
    pub fn new(media: Arc<MmiSet>) -> io::Result<Self> {
        Self::start(Some(media))
    }

    /// Start a worker that can project the empty-tray PAC player.
    ///
    /// # Errors
    /// Returns the host thread creation error.
    pub fn empty() -> io::Result<Self> {
        Self::start(None)
    }

    fn start(media: Option<Arc<MmiSet>>) -> io::Result<Self> {
        let (send, recv) = mpsc::sync_channel(1);
        #[cfg(test)]
        let decodes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut pictures = Pictures {
            media,
            ready: Vec::with_capacity(CACHE_PICTURES),
            seen: Vec::with_capacity(CACHE_PICTURES),
            requested_at: Instant::now(),
            decode_time: Duration::ZERO,
            stats: DecodeStats::default(),
            #[cfg(test)]
            decodes: Arc::clone(&decodes),
        };
        thread::Builder::new()
            .name("mld-video".into())
            .spawn(move || {
                let mut hints = VecDeque::with_capacity(CACHE_PICTURES);
                loop {
                    let job = if hints.is_empty() {
                        let Ok(job) = recv.recv() else { break };
                        job
                    } else {
                        match recv.try_recv() {
                            Ok(job) => job,
                            Err(mpsc::TryRecvError::Disconnected) => break,
                            Err(mpsc::TryRecvError::Empty) => {
                                let key = hints.pop_front().expect("pending hint");
                                let _ = pictures.lookup(key, true);
                                continue;
                            }
                        }
                    };
                    match job {
                        Job::Prefetch(keys) => {
                            hints.clear();
                            hints.extend(keys.into_iter().flatten());
                        }
                        Job::Present(request, requested_at, reply) => {
                            // A foreground request takes priority between decodes.
                            hints.clear();
                            pictures.requested_at = requested_at;
                            pictures.seen.clear();
                            pictures.decode_time = Duration::ZERO;
                            let start = Instant::now();
                            let completion = request.project(&mut pictures);
                            pictures.stats.compositor =
                                start.elapsed().saturating_sub(pictures.decode_time);
                            let _ = reply.send((completion, pictures.stats));
                        }
                    }
                }
            })?;
        Ok(Self {
            send,
            stats: DecodeStats::default(),
            #[cfg(test)]
            decodes,
        })
    }
}

impl Worker for DecodeWorker {
    fn prefetch(&mut self, keys: [Option<PictureKey>; 3]) {
        let _ = self.send.try_send(Job::Prefetch(keys));
    }

    fn stats(&self) -> DecodeStats {
        self.stats
    }

    fn present(&mut self, request: Request) -> Completion {
        let start = Instant::now();
        let fault = request.failed();
        let (reply, recv) = mpsc::channel();
        if self.send.send(Job::Present(request, start, reply)).is_err() {
            return fault;
        }
        match recv.recv() {
            Ok((completion, stats)) => {
                self.stats = stats;
                self.stats.wait = start.elapsed();
                completion
            }
            Err(_) => fault,
        }
    }
}

impl RuntimeSession for MldSession {
    fn state_hash(&mut self) -> Result<u64, StateError> {
        MldSession::state_hash(self)
    }

    fn replay_law(&mut self) -> Option<top_workbench::ReplayLaw> {
        Some(crate::launch::mcd::ld_replay_law(self))
    }

    fn manifest_consoles(&mut self) -> Option<Vec<top_workbench::Console>> {
        crate::launch::mcd::ld_console(self).map(|console| vec![console])
    }

    fn core(&mut self) -> &mut dyn CoreSession {
        self
    }

    fn achievement_memory(&self) -> Option<&dyn top_host_api::AchievementMemory> {
        None
    }

    fn mld(&mut self) -> Option<&mut MldSession> {
        Some(self)
    }

    fn mld_status(&self) -> Option<Status> {
        Some(Status {
            evidence: self.evidence(),
            decode: self.decode_stats(),
            fault: self.resolved_video().and_then(Result::err).copied(),
        })
    }

    fn cut(&self) -> top_host_api::Time {
        self.cut()
    }

    fn ticks_per_second(&self) -> NonZeroU64 {
        self.ticks_per_second()
    }

    fn slot_ready(&self) -> bool {
        self.slot_ready()
    }

    fn cd_tray(&mut self) -> Option<crate::CdTrayStatus> {
        crate::CdTrayStatus::new(self.ejected(), self.image_count(), self.image_index())
    }

    fn port_one_device(&self) -> Option<u32> {
        PortSet::device(self, 0)
    }

    fn port_two_device(&self) -> Option<u32> {
        PortSet::device(self, 1)
    }

    fn restored_picture(&self) -> Option<top_host_api::FrameRef<'_>> {
        self.picture()
    }

    fn rewind_session(&mut self) -> Option<&mut dyn RuntimeRewind> {
        Some(self)
    }

    fn save_user(&mut self, label: &str) -> Result<Vec<u8>, StateError> {
        self.save_user(label)
    }

    fn load_user(&mut self, bytes: &[u8]) -> Result<(), top_session::GuardError> {
        self.load_user(bytes).map_err(top_session::GuardError::Load)
    }

    fn undo_user_load(&mut self) -> Result<(), StateError> {
        self.undo_user_load()
    }

    fn set_integrity_mode(&mut self, enabled: bool) -> Result<(), top_host_api::DebugError> {
        top_session::mld::MldSession::set_integrity_mode(self, enabled)
    }

    fn debugger_status(&mut self) -> (bool, bool) {
        (self.active_integrity_claim().is_some(), false)
    }

    fn diagnostic_epoch(&self) -> Option<u32> {
        Some(self.replay_identity().behaviour_epoch)
    }

    fn export_cd_bram(&self) -> Option<&[u8]> {
        Some(self.export_cd_bram())
    }

    fn import_cd_bram(&mut self, bytes: &[u8]) -> Result<(), top_host_api::DebugError> {
        self.import_cd_bram(bytes)
    }

    fn cd_bram_write(&mut self) -> Option<(u64, Vec<u8>, bool)> {
        let write = self.save_store_write()?.clone();
        let mut image = self.persisted_cd_bram().to_vec();
        for page in write.pages() {
            image[page.offset..page.offset + page.bytes.len()].copy_from_slice(&page.bytes);
        }
        Some((write.id(), image, write.backup_before_write()))
    }

    fn acknowledge_cd_bram(&mut self, id: u64, ack: WriteAck) {
        self.acknowledge_save_store(id, ack);
    }
}

#[cfg(test)]
#[test]
fn cold_miss_resolves_region_and_side_or_fails_without_substitution() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.mmi");
    top_mmi_synth::write_mmi_to_path(&path, &top_mmi_synth::MmiSpec::ntsc_full_cav()).unwrap();
    let media = Arc::new(MmiSet::open(&path, dir.path()).unwrap());
    let key = PictureKey {
        side: media.sides()[0].identity(),
        region: LdRegion::Active,
        index: 0,
    };
    let mut pictures = Pictures {
        media: Some(media),
        ready: Vec::new(),
        seen: Vec::new(),
        requested_at: Instant::now(),
        decode_time: Duration::ZERO,
        stats: DecodeStats::default(),
        decodes: Arc::default(),
    };
    let raw = pictures.picture(key).unwrap();
    assert_eq!(raw[3 * (30 * 910 + 122)], 0xa5);
    assert_eq!(raw[3 * (293 * 910 + 122)], 0x5a);
    assert!(
        pictures
            .picture(PictureKey {
                side: [0; 32],
                ..key
            })
            .is_none()
    );
    assert!(pictures.picture(PictureKey { index: 6, ..key }).is_none());
    assert_eq!(pictures.ready.len(), 1);
    assert!(pictures.picture(key).is_some());
}

#[cfg(test)]
pub(crate) mod tests;
