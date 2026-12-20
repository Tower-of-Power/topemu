// SPDX-License-Identifier: MPL-2.0
//! Library playback is independent of the emulated drive and editor transport.
//! Only the worker touches disc files. A new play or seek drops the old
//! receiver and SDL queue together, so stale samples cannot enter a new track.
use super::{Desktop, audio::DesktopAudio, mdplus};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};
use top_content::{CddaReader, Family, ImportOptions, StreamOptions};
use top_platform_sdl::{CddaStream, SdlEditorAudio};
use top_runtime::{
    MasterVolume, NeoGeoBoard,
    input::InputProvider,
    neogeo_soundtrack::{self, CaptureConfig, CapturedTrack, ProbeCache, ProbeConfig, ProbedTrack},
};
use top_ui::{
    game_list::{AudioTrack, GameId, GameTrack, Soundtrack, Transport},
    settings::DataFolder,
};

const SAMPLES_PER_SECOND: u64 = 48_000;
const SECTORS_PER_SECOND: u64 = 75;
const DEFAULT_PREVIEW_SECS: u32 = 60;
const MAX_TRACK_SECS: u32 = 600;

fn samples_to_sectors(samples: u64) -> u32 {
    let sectors =
        u128::from(samples) * u128::from(SECTORS_PER_SECOND) / u128::from(SAMPLES_PER_SECOND);
    u32::try_from(sectors).unwrap_or(u32::MAX)
}

const fn sectors_to_samples(sectors: u32) -> u64 {
    sectors as u64 * SAMPLES_PER_SECOND / SECTORS_PER_SECOND
}

fn effective_volume(master: MasterVolume, level: u8) -> MasterVolume {
    let percent = u32::from(master.percent()) * u32::from(level.min(100)) / 100;
    MasterVolume::new(u16::try_from(percent).unwrap_or(200), master.muted)
}

type NeoGeoTrackLists = (Arc<[AudioTrack]>, Arc<[Option<String>]>, Arc<[Option<u8>]>);

fn build_neogeo_track_lists(probed: &[ProbedTrack], names: &[GameTrack]) -> NeoGeoTrackLists {
    let mut tracks = Vec::with_capacity(probed.len());
    let mut track_names = Vec::with_capacity(probed.len());
    let mut track_codes = Vec::with_capacity(probed.len());
    for (idx, item) in probed.iter().enumerate() {
        let meta = names.iter().find(|entry| entry.command == item.code);
        let secs = meta
            .and_then(|entry| entry.duration_secs)
            .unwrap_or(DEFAULT_PREVIEW_SECS)
            .clamp(1, MAX_TRACK_SECS);
        tracks.push(AudioTrack {
            number: u8::try_from(idx + 1).unwrap_or(u8::MAX),
            sectors: secs.saturating_mul(u32::try_from(SECTORS_PER_SECOND).unwrap_or(75)),
        });
        track_names.push(meta.map(|entry| entry.name.clone()));
        track_codes.push(Some(item.code));
    }
    (tracks.into(), track_names.into(), track_codes.into())
}

struct DiscAlbum {
    toc: Arc<CddaReader>,
    starts: Vec<u32>,
    tracks: Arc<[AudioTrack]>,
}

struct NeoGeoAlbum {
    board: NeoGeoBoard,
    m1: Arc<[u8]>,
    va: Arc<[u8]>,
    vb: Option<Arc<[u8]>>,
    probed: Vec<ProbedTrack>,
    names: Vec<GameTrack>,
    tracks: Arc<[AudioTrack]>,
    track_names: Arc<[Option<String>]>,
    track_codes: Arc<[Option<u8>]>,
}

enum Album {
    Disc(DiscAlbum),
    NeoGeo(NeoGeoAlbum),
}

#[derive(Debug, PartialEq, Eq)]
enum Media {
    Disc(PathBuf),
    MdPlus(PathBuf),
}

fn load(
    media: &Media,
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> Result<Album, String> {
    let (toc, manifest) = match media {
        Media::MdPlus(path) => {
            let pack = top_content::import_mdplus_cue(path, options).map_err(|e| e.to_string())?;
            let (toc, tracks, _) = pack.into_parts();
            return Ok(Album::Disc(DiscAlbum {
                toc: Arc::new(CddaReader::new(toc)),
                starts: tracks.iter().map(|t| t.start_sector).collect(),
                tracks: tracks
                    .iter()
                    .map(|t| AudioTrack {
                        number: t.number,
                        sectors: t.length_sectors,
                    })
                    .collect(),
            }));
        }
        Media::Disc(path) => top_content::stream_disc(path, options, streaming)
            .map_err(|e| e.to_string())?
            .into_parts(),
    };
    let (starts, tracks): (Vec<_>, Vec<_>) = manifest
        .tracks
        .iter()
        .filter(|t| !t.data && t.program > 0)
        .map(|t| {
            (
                t.index_one,
                AudioTrack {
                    number: t.number,
                    sectors: t.program,
                },
            )
        })
        .unzip();
    if tracks.is_empty() {
        return Err("This disc has no CD audio tracks.".into());
    }
    Ok(Album::Disc(DiscAlbum {
        toc: Arc::new(CddaReader::new(toc)),
        starts,
        tracks: tracks.into(),
    }))
}

fn resolve(
    path: PathBuf,
    pack: Option<&str>,
    disc: Option<&str>,
    archived: bool,
) -> Result<Media, String> {
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    match ext.as_str() {
        "cue" | "chd" => return Ok(Media::Disc(path)),
        "iso" => return Err("ISO images contain no CD audio tracks.".into()),
        "m3u" => return Err("Select an individual disc to play its audio tracks.".into()),
        _ => {}
    }
    let parent = path.parent().unwrap_or(Path::new("."));
    if let Some(cue) = pack.filter(|s| *s != "off") {
        return Ok(Media::MdPlus(parent.join(cue)));
    }
    if let Some(cue) = disc.filter(|s| *s != "off") {
        return Ok(Media::Disc(parent.join(cue)));
    }
    // Only an unclassified cartridge companion needs a CUE content probe.
    // Standalone audio discs can have multiple BINs and stored pregaps.
    if !archived
        && (pack.is_none() || disc.is_none())
        && let Some(cue) = top_runtime::megasd::companion_cue(&path).map_err(|e| e.to_string())?
    {
        if top_runtime::megasd::audio_only_candidate(&cue) {
            if pack.is_none() {
                return Ok(Media::MdPlus(cue));
            }
        } else if disc.is_none() {
            return Ok(Media::Disc(cue));
        }
    }
    Err("No companion audio found. Music stored inside ROMs is not supported yet.".into())
}

struct Loading {
    cancel: Arc<AtomicBool>,
    result: Receiver<Result<Album, String>>,
}

impl Drop for Loading {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

struct Preparing {
    index: usize,
    offset_samples: u64,
    cancel: Arc<AtomicBool>,
    result: Receiver<Result<CapturedTrack, String>>,
}

impl Drop for Preparing {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

type Sector = Box<[u8; 2352]>;

enum Playing {
    Disc {
        stream: CddaStream,
        data: Receiver<Result<Sector, String>>,
        submitted: u32,
        volume: (MasterVolume, u8),
    },
    NeoGeo {
        stream: SdlEditorAudio,
        start_sample: u64,
        playable_samples: u64,
        cursor_base: u64,
        repeat: bool,
        volume: (MasterVolume, u8),
    },
}

#[derive(Default)]
pub(super) struct Player {
    id: Option<GameId>,
    loading: Option<Loading>,
    preparing: Option<Preparing>,
    cached_capture: Option<(usize, CapturedTrack)>,
    album: Option<Album>,
    playback: Option<Playing>,
    view: Soundtrack,
}

impl Player {
    #[cfg(test)]
    pub(super) fn playing(&self) -> bool {
        self.playback.is_some()
    }

    pub(super) fn reset(&mut self) {
        let volume = self.view.volume;
        *self = Self::default();
        self.view.volume = volume;
    }

    #[allow(clippy::too_many_lines)] // Keep audio setup and startup for each soundtrack backend together.
    fn start(
        &mut self,
        audio: &mut DesktopAudio,
        master: MasterVolume,
        wake: Option<&Arc<dyn Fn() + Send + Sync>>,
    ) -> io::Result<()> {
        self.stop();
        let Some(album) = &self.album else {
            return Ok(());
        };
        let index = self.view.selected;
        match album {
            Album::Disc(disc) => {
                let begin = disc.starts[index];
                let end = begin + disc.tracks[index].sectors;
                let position = self.view.position;
                let toc = Arc::clone(&disc.toc);
                let stream = audio.ensure_output()?.cdda_stream()?;
                stream.set_volume(master, self.view.volume)?;
                let (tx, data) = mpsc::sync_channel(24);
                thread::Builder::new()
                    .name("library CD audio".into())
                    .spawn(move || {
                        for at in begin + position..end {
                            let item = toc.sector(at);
                            let failed = item.is_err();
                            if tx.send(item).is_err() || failed {
                                break;
                            }
                        }
                    })?;
                self.view.playing = true;
                self.view.loading = false;
                self.view.seekable = true;
                self.view.message = None;
                self.playback = Some(Playing::Disc {
                    stream,
                    data,
                    submitted: position,
                    volume: (master, self.view.volume),
                });
                Ok(())
            }
            Album::NeoGeo(ng) => {
                let board = ng.board;
                let m1 = Arc::clone(&ng.m1);
                let va = Arc::clone(&ng.va);
                let vb = ng.vb.clone();
                let probed = ng.probed.get(index).copied();
                let max_secs = probed
                    .and_then(|item| {
                        ng.names
                            .iter()
                            .find(|entry| entry.command == item.code)
                            .and_then(|entry| entry.duration_secs)
                    })
                    .unwrap_or(DEFAULT_PREVIEW_SECS)
                    .clamp(1, MAX_TRACK_SECS);
                let offset_samples = sectors_to_samples(self.view.position);
                if let Some((cached_idx, captured)) = self.cached_capture.take()
                    && cached_idx == index
                {
                    let result = self.launch_neogeo_stream(
                        index,
                        &captured,
                        offset_samples,
                        va,
                        vb,
                        audio,
                        master,
                    );
                    self.cached_capture = Some((cached_idx, captured));
                    return result;
                }
                let Some(probed) = probed else {
                    return Ok(());
                };
                let config = CaptureConfig {
                    max_samples: usize::try_from(u64::from(max_secs) * SAMPLES_PER_SECOND)
                        .unwrap_or(CaptureConfig::default().max_samples),
                    ..CaptureConfig::default()
                };
                let cancel = Arc::new(AtomicBool::new(false));
                let flag = cancel.clone();
                let wake = wake.cloned();
                let (send, result) = mpsc::channel();
                thread::Builder::new()
                    .name("neogeo track capture".into())
                    .spawn(move || {
                        let cancelled = || flag.load(Ordering::Relaxed);
                        let captured = neogeo_soundtrack::capture_track(
                            board,
                            &m1,
                            &va,
                            vb.as_deref(),
                            probed.code,
                            &config,
                            &cancelled,
                        )
                        .map_err(|error| error.to_string());
                        if send.send(captured).is_ok()
                            && let Some(wake) = wake
                        {
                            wake();
                        }
                    })?;
                self.preparing = Some(Preparing {
                    index,
                    offset_samples,
                    cancel,
                    result,
                });
                self.view.loading = true;
                self.view.seekable = false;
                self.view.playing = false;
                self.view.message = Some("Preparing track…".into());
                Ok(())
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn launch_neogeo_stream(
        &mut self,
        index: usize,
        captured: &CapturedTrack,
        offset_samples: u64,
        va: Arc<[u8]>,
        vb: Option<Arc<[u8]>>,
        audio: &mut DesktopAudio,
        master: MasterVolume,
    ) -> io::Result<()> {
        let mut stream = audio
            .ensure_output()?
            .editor_stream(effective_volume(master, self.view.volume))?;
        stream.set_loop(self.view.repeat)?;
        let generation = captured.to_generation(va, vb)?;
        let playable_samples = captured.playable_samples();
        let clamped_offset = offset_samples.min(playable_samples.saturating_sub(1));
        stream.play(generation, captured.play_cursor(clamped_offset))?;
        let actual_sectors = samples_to_sectors(playable_samples);
        if let Some(current) = self.view.tracks.get(index)
            && current.sectors != actual_sectors
        {
            let mut updated: Vec<AudioTrack> = self.view.tracks.iter().copied().collect();
            updated[index].sectors = actual_sectors;
            self.view.tracks = updated.into();
        }
        self.view.playing = true;
        self.view.loading = false;
        self.view.seekable = playable_samples > 0;
        self.view.position = samples_to_sectors(clamped_offset);
        self.view.message = None;
        self.playback = Some(Playing::NeoGeo {
            stream,
            start_sample: captured.command_sample,
            playable_samples,
            cursor_base: clamped_offset,
            repeat: self.view.repeat,
            volume: (master, self.view.volume),
        });
        Ok(())
    }

    /// Stop library playback, keeping the album, before the output it
    /// plays on is reopened (UX-A9).
    pub(super) fn stop_playback(&mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        self.preparing = None;
        self.playback = None;
        self.view.playing = false;
        self.view.loading = false;
    }

    fn act(
        &mut self,
        action: Transport,
        audio: &mut DesktopAudio,
        master: MasterVolume,
        wake: Option<&Arc<dyn Fn() + Send + Sync>>,
    ) -> io::Result<()> {
        if self.view.tracks.is_empty() {
            return Ok(());
        }
        match action {
            Transport::Play(index) if index < self.view.tracks.len() => {
                self.view.selected = index;
                self.view.position = 0;
                self.start(audio, master, wake)?;
            }
            Transport::Play(_) => (),
            Transport::Toggle if self.view.playing || self.preparing.is_some() => {
                self.stop();
                self.view.message = None;
            }
            Transport::Toggle => self.start(audio, master, wake)?,
            Transport::Stop => {
                self.stop();
                self.view.position = 0;
                self.view.message = None;
            }
            Transport::Seek(pos) => {
                let clamped = pos.min(
                    self.view.tracks[self.view.selected]
                        .sectors
                        .saturating_sub(1),
                );
                self.view.position = clamped;
                let mut restart_disc = false;
                match &mut self.playback {
                    Some(Playing::Disc { .. }) => {
                        restart_disc = true;
                    }
                    Some(Playing::NeoGeo {
                        stream,
                        start_sample,
                        playable_samples,
                        cursor_base,
                        ..
                    }) => {
                        let offset = sectors_to_samples(clamped).min(*playable_samples);
                        stream.seek(start_sample.saturating_add(offset))?;
                        *cursor_base = offset;
                    }
                    None => (),
                }
                if restart_disc {
                    self.start(audio, master, wake)?;
                }
            }
            Transport::Repeat => {
                self.view.repeat = !self.view.repeat;
                if let Some(Playing::NeoGeo { stream, repeat, .. }) = &mut self.playback {
                    stream.set_loop(self.view.repeat)?;
                    *repeat = self.view.repeat;
                }
            }
            Transport::Volume(value) => self.view.volume = value,
        }
        Ok(())
    }

    #[allow(clippy::too_many_lines)] // Keep audio delivery and end-of-track handling together.
    fn pump(
        &mut self,
        audio: &mut DesktopAudio,
        master: MasterVolume,
        wake: Option<&Arc<dyn Fn() + Send + Sync>>,
    ) -> io::Result<()> {
        if let Some(worker) = &self.preparing {
            match worker.result.try_recv() {
                Ok(Ok(captured)) => {
                    let index = worker.index;
                    let offset = worker.offset_samples;
                    self.preparing = None;
                    let roms = match &self.album {
                        Some(Album::NeoGeo(ng)) => Some((Arc::clone(&ng.va), ng.vb.clone())),
                        _ => None,
                    };
                    if let Some((va, vb)) = roms {
                        let result = self
                            .launch_neogeo_stream(index, &captured, offset, va, vb, audio, master);
                        self.cached_capture = Some((index, captured));
                        result?;
                    }
                }
                Ok(Err(message)) => {
                    self.preparing = None;
                    self.view.loading = false;
                    self.view.message = Some(message);
                }
                Err(TryRecvError::Disconnected) => {
                    self.preparing = None;
                    self.view.loading = false;
                    self.view.message = Some("Could not prepare this track.".into());
                }
                Err(TryRecvError::Empty) => return Ok(()),
            }
        }
        let Some(play) = &mut self.playback else {
            return Ok(());
        };
        let mut ended = false;
        match play {
            Playing::Disc {
                stream,
                data,
                submitted,
                volume,
            } => {
                if *volume != (master, self.view.volume) {
                    stream.set_volume(master, self.view.volume)?;
                    *volume = (master, self.view.volume);
                }
                let queued = stream.queued_sectors()?;
                let length = self.view.tracks[self.view.selected].sectors;
                self.view.position = submitted.saturating_sub(queued);
                if self.view.position == length {
                    ended = true;
                } else {
                    for _ in queued..15 {
                        if *submitted == length {
                            break;
                        }
                        match data.try_recv() {
                            Ok(chunk) => {
                                let bytes = chunk.map_err(io::Error::other)?;
                                stream.put(&bytes, *submitted + 1 == length)?;
                                *submitted += 1;
                            }
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => {
                                return Err(io::Error::other("Audio reader stopped."));
                            }
                        }
                    }
                }
            }
            Playing::NeoGeo {
                stream,
                playable_samples,
                cursor_base,
                repeat,
                volume,
                ..
            } => {
                if *volume != (master, self.view.volume) {
                    stream.set_master_volume(effective_volume(master, self.view.volume));
                    *volume = (master, self.view.volume);
                }
                if *repeat != self.view.repeat {
                    stream.set_loop(self.view.repeat)?;
                    *repeat = self.view.repeat;
                }
                if let Some(error) = stream.take_error() {
                    return Err(error);
                }
                let delivered = cursor_base.saturating_add(stream.frames_delivered());
                let pos_samples = if self.view.repeat && *playable_samples > 0 {
                    delivered % *playable_samples
                } else {
                    delivered.min(*playable_samples)
                };
                self.view.position = samples_to_sectors(pos_samples);
                if !self.view.repeat && stream.drained() {
                    ended = true;
                }
            }
        }
        if ended {
            self.stop();
            self.view.position = 0;
            if self.view.repeat {
                return self.start(audio, master, wake);
            }
            if self.view.selected + 1 < self.view.tracks.len() {
                self.view.selected += 1;
                return self.start(audio, master, wake);
            }
        }
        Ok(())
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    fn soundtrack_load(&self, id: GameId) -> io::Result<Loading> {
        let source = self
            .library
            .source_of(id)
            .ok_or_else(|| io::Error::other("Game unavailable."))?
            .clone();
        let family = self.library.game_of(id).and_then(|game| game.family);
        if family == Some(Family::NeoGeo) {
            return self.neogeo_soundtrack_load(id, source);
        }
        let config = &self.config.settings;
        let local = self.library_data.local(id);
        let pack = local
            .as_ref()
            .and_then(|local| mdplus::option(config, &local.save_key, mdplus::OPTION))
            .map(str::to_owned);
        let disc = local
            .as_ref()
            .and_then(|local| crate::pairing::saved(config, &local.save_key))
            .map(str::to_owned);
        let streaming = crate::launch::ngcd::stream_options(&self.folders, config);
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let wake = self.library_data.repaint.clone();
        let (send, result) = mpsc::channel();
        thread::Builder::new()
            .name("library audio tracks".into())
            .spawn(move || {
                let cancelled = || flag.load(Ordering::Relaxed);
                let options = ImportOptions::cancelling(&cancelled);
                let album = resolve(
                    source.path,
                    pack.as_deref(),
                    disc.as_deref(),
                    source.member.is_some(),
                )
                .and_then(|media| load(&media, &options, &streaming));
                if send.send(album).is_ok()
                    && let Some(wake) = wake
                {
                    wake();
                }
            })?;
        Ok(Loading { cancel, result })
    }

    fn neogeo_soundtrack_load(
        &self,
        id: GameId,
        source: top_content::Source,
    ) -> io::Result<Loading> {
        let config = &self.config.settings;
        let bios_dir = self.folders.path(DataFolder::Bios, config);
        let root_dir = self.folders.path(DataFolder::Root, config);
        let cache_dir = root_dir.join("Cache/neogeo-music");
        let games_dir = root_dir.join("Cache/games");
        let db_tracks = self
            .shell
            .library
            .database_game(id)
            .map(|game| game.tracks.clone())
            .unwrap_or_default();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let wake = self.library_data.repaint.clone();
        let (send, result) = mpsc::channel();
        thread::Builder::new()
            .name("neogeo soundtrack probe".into())
            .spawn(move || {
                let cancelled = || flag.load(Ordering::Relaxed);
                let loaded = (|| {
                    let audio = crate::launch::neogeo::load_cartridge_audio(&source, &bios_dir)
                        .map_err(|problem| problem.summary)?;
                    if cancelled() {
                        return Err("Soundtrack probe was cancelled.".into());
                    }
                    let board = if audio.aes_only {
                        NeoGeoBoard::Aes
                    } else {
                        NeoGeoBoard::Mvs
                    };
                    let digest = neogeo_soundtrack::audio_sha1(
                        board,
                        &audio.m1,
                        &audio.va,
                        audio.vb.as_deref(),
                    );
                    let path = neogeo_soundtrack::cache_path(&cache_dir, &audio.set, &digest);
                    let probed = if let Some(cached) =
                        neogeo_soundtrack::load_cache(&path, &audio.set, &digest, board)
                    {
                        cached.tracks
                    } else {
                        let found = neogeo_soundtrack::probe_tracks(
                            board,
                            &audio.m1,
                            &audio.va,
                            audio.vb.as_deref(),
                            &ProbeConfig::default(),
                            &cancelled,
                        )
                        .map_err(|error| error.to_string())?;
                        let cache = ProbeCache {
                            version: neogeo_soundtrack::CACHE_VERSION,
                            set: audio.set,
                            audio_sha1: digest,
                            board: neogeo_soundtrack::board_key(board).into(),
                            tracks: found.clone(),
                        };
                        let _ = neogeo_soundtrack::save_cache(&path, &cache);
                        found
                    };
                    if probed.is_empty() {
                        return Err(
                            "No playable sound commands were found in this cartridge.".into()
                        );
                    }
                    let names = if db_tracks.is_empty() {
                        let games_cache = crate::games_index::Cache::new(
                            games_dir,
                            Arc::new(AtomicBool::new(false)),
                        );
                        let m1_hash = neogeo_soundtrack::m1_sha1(&audio.m1);
                        crate::games_index::cached_music_tracks(&games_cache, "neogeo", &m1_hash)
                    } else {
                        db_tracks
                    };
                    let (tracks, track_names, track_codes) =
                        build_neogeo_track_lists(&probed, &names);
                    Ok(Album::NeoGeo(NeoGeoAlbum {
                        board,
                        m1: audio.m1,
                        va: audio.va,
                        vb: audio.vb,
                        probed,
                        names,
                        tracks,
                        track_names,
                        track_codes,
                    }))
                })();
                if send.send(loaded).is_ok()
                    && let Some(wake) = wake
                {
                    wake();
                }
            })?;
        Ok(Loading { cancel, result })
    }

    #[allow(clippy::too_many_lines)] // Keep soundtrack polling and its UI transitions together.
    pub(super) fn poll_soundtrack(&mut self) -> bool {
        let (id, command) = self.shell.library.soundtrack_request();
        let blocked = self.game.is_some() || self.music.active;
        let target = id.filter(|_| !blocked);
        if id.is_none() && self.soundtrack.id.is_none() {
            return self.shell.library.set_soundtrack(None);
        }
        if self.soundtrack.id != target {
            self.soundtrack.reset();
            self.soundtrack.id = target;
            if let Some(game) = target {
                match self.soundtrack_load(game) {
                    Ok(worker) => {
                        let is_neogeo = self.library.game_of(game).and_then(|g| g.family)
                            == Some(Family::NeoGeo);
                        self.soundtrack.loading = Some(worker);
                        self.soundtrack.view.loading = true;
                        self.soundtrack.view.message = Some(
                            if is_neogeo {
                                "Probing sound commands…"
                            } else {
                                "Reading audio tracks…"
                            }
                            .into(),
                        );
                    }
                    Err(error) => self.soundtrack.view.message = Some(error.to_string()),
                }
            }
            self.shell
                .library
                .set_soundtrack(target.map(|game| (game, self.soundtrack.view.clone())));
            return true;
        }
        let Some(game) = id else { return false };
        if blocked {
            return self.shell.library.set_soundtrack(Some((
                game,
                Soundtrack {
                    message: Some(
                        "Stop the game and close the music editor to listen here.".into(),
                    ),
                    ..Soundtrack::default()
                },
            )));
        }
        let wake = self.library_data.repaint.clone();
        let player = &mut self.soundtrack;
        if let Some(worker) = &player.loading {
            match worker.result.try_recv() {
                Ok(Ok(album)) => {
                    match &album {
                        Album::Disc(disc) => {
                            player.view.tracks = disc.tracks.clone();
                            player.view.track_names = Arc::default();
                            player.view.track_codes = Arc::default();
                            player.view.source_label = None;
                            player.view.seekable = true;
                        }
                        Album::NeoGeo(ng) => {
                            player.view.tracks = ng.tracks.clone();
                            player.view.track_names = ng.track_names.clone();
                            player.view.track_codes = ng.track_codes.clone();
                            player.view.source_label = Some("YM2610".into());
                            player.view.seekable = false;
                        }
                    }
                    player.view.loading = false;
                    player.view.message = None;
                    player.album = Some(album);
                }
                Ok(Err(message)) => {
                    player.view.loading = false;
                    player.view.message = Some(message);
                }
                Err(TryRecvError::Disconnected) => {
                    player.view.loading = false;
                    player.view.message = Some("Could not read the track list.".into());
                }
                Err(TryRecvError::Empty) => return false,
            }
            player.loading = None;
        }
        if let Some(Album::NeoGeo(ng)) = &mut player.album
            && let Some(db_tracks) = self
                .shell
                .library
                .database_game(game)
                .map(|entry| entry.tracks.as_slice())
            && !db_tracks.is_empty()
            && ng.names.as_slice() != db_tracks
        {
            ng.names = db_tracks.to_vec();
            let (tracks, track_names, track_codes) =
                build_neogeo_track_lists(&ng.probed, &ng.names);
            ng.tracks = tracks.clone();
            ng.track_names = track_names.clone();
            ng.track_codes = track_codes.clone();
            player.view.track_names = track_names;
            player.view.track_codes = track_codes;
            if player.playback.is_none() {
                player.view.tracks = tracks;
            }
        }
        let master = self.config.settings.master_volume;
        let action = command.map_or(Ok(()), |cmd| {
            player.act(cmd, &mut self.audio, master, wake.as_ref())
        });
        if let Err(error) =
            action.and_then(|()| player.pump(&mut self.audio, master, wake.as_ref()))
        {
            player.stop();
            player.view.message = Some(format!("Playback failed. {error}"));
        }
        self.shell
            .library
            .set_soundtrack(Some((game, player.view.clone())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{Duration, Instant},
    };

    fn disc() -> (tempfile::TempDir, DiscAlbum) {
        let dir = tempfile::tempdir().unwrap();
        let cue = dir.path().join("concert.cue");
        fs::write(&cue, "FILE \"disc.bin\" BINARY\n TRACK 01 MODE1/2352\n INDEX 01 00:00:00\n TRACK 02 AUDIO\n INDEX 00 00:00:10\n INDEX 01 00:00:12\n TRACK 03 AUDIO\n INDEX 01 00:01:12\n").unwrap();
        let mut bytes = vec![0; 2352 * 162];
        bytes[2352 * 12..2352 * 87].fill(42);
        bytes[2352 * 87..].fill(7);
        fs::write(dir.path().join("disc.bin"), bytes).unwrap();
        let Album::Disc(album) = load(
            &Media::Disc(cue),
            &ImportOptions::new(),
            &StreamOptions::default(),
        )
        .unwrap() else {
            panic!("expected disc album");
        };
        (dir, album)
    }

    #[test]
    fn neogeo_track_lists_merge_games_repo_names_and_durations() {
        let probed = [
            ProbedTrack {
                code: 0x02,
                ym_writes: 6,
                peak: 4000,
                audible_frames: 64,
                replied: true,
            },
            ProbedTrack {
                code: 0x05,
                ym_writes: 6,
                peak: 3000,
                audible_frames: 48,
                replied: true,
            },
        ];
        let names = [GameTrack {
            command: 0x02,
            name: "Title Theme".into(),
            duration_secs: Some(90),
        }];
        let (tracks, track_names, track_codes) = build_neogeo_track_lists(&probed, &names);
        assert_eq!(tracks[0].number, 1);
        assert_eq!(tracks[0].sectors, 90 * 75);
        assert_eq!(tracks[1].number, 2);
        assert_eq!(tracks[1].sectors, DEFAULT_PREVIEW_SECS * 75);
        assert_eq!(track_names[0].as_deref(), Some("Title Theme"));
        assert_eq!(track_names[1], None);
        assert_eq!(&*track_codes, &[Some(0x02), Some(0x05)]);
    }

    #[test]
    fn soundtrack_skips_data_and_index_zero() {
        let (_dir, album) = disc();
        assert_eq!(
            &*album.tracks,
            &[
                AudioTrack {
                    number: 2,
                    sectors: 75
                },
                AudioTrack {
                    number: 3,
                    sectors: 75
                }
            ]
        );
        assert!(album.toc.sector(album.starts[0] - 3).is_err());
        assert_eq!(album.toc.sector(album.starts[0]).unwrap()[0], 42);
        assert_eq!(album.toc.sector(album.starts[1]).unwrap()[0], 7);
    }

    #[test]
    fn soundtrack_audio_cd_with_separate_bins_skips_stored_pregap() {
        let dir = tempfile::tempdir().unwrap();
        let cue = dir.path().join("concert.cue");
        fs::write(
            &cue,
            r#"FILE "a.bin" BINARY
 TRACK 01 AUDIO
 INDEX 01 00:00:00
FILE "b.bin" BINARY
 TRACK 02 AUDIO
 INDEX 00 00:00:00
 INDEX 01 00:00:02
"#,
        )
        .unwrap();
        fs::write(dir.path().join("a.bin"), vec![11; 2352 * 75]).unwrap();
        let mut second = vec![22; 2352 * 77];
        second[..2352 * 2].fill(99);
        fs::write(dir.path().join("b.bin"), second).unwrap();

        let media = resolve(cue.clone(), None, None, false).unwrap();
        assert_eq!(media, Media::Disc(cue.clone()));
        assert_eq!(
            resolve(
                cue.with_extension("md"),
                Some("off"),
                Some("concert.cue"),
                false
            )
            .unwrap(),
            media
        );
        let Album::Disc(album) =
            load(&media, &ImportOptions::new(), &StreamOptions::default()).unwrap()
        else {
            panic!("expected disc album");
        };
        assert_eq!(album.tracks.len(), 2);
        assert_eq!(album.tracks[0].sectors, 75);
        assert_eq!(album.tracks[1].sectors, 75);
        assert_eq!(album.toc.sector(album.starts[0] + 74).unwrap()[0], 11);
        assert_eq!(album.toc.sector(album.starts[1] - 1).unwrap()[0], 99);
        assert_eq!(album.toc.sector(album.starts[1]).unwrap()[0], 22);
    }

    #[test]
    fn soundtrack_recognizes_companion_audio_without_booting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("concert.md");
        assert!(resolve(path.clone(), None, None, false).is_err());
        fs::write(
            path.with_extension("cue"),
            "FILE \"track.bin\" BINARY\n TRACK 01 AUDIO\n INDEX 01 00:00:00\n",
        )
        .unwrap();
        fs::write(dir.path().join("track.bin"), [7; 2352]).unwrap();
        let cue = resolve(path.clone(), None, None, false).unwrap();
        assert!(matches!(cue, Media::MdPlus(_)));
        let Album::Disc(album) =
            load(&cue, &ImportOptions::new(), &StreamOptions::default()).unwrap()
        else {
            panic!("expected disc album");
        };
        assert_eq!(
            album.tracks[0],
            AudioTrack {
                number: 1,
                sectors: 1
            }
        );
        assert_eq!(album.toc.sector(album.starts[0]).unwrap()[0], 7);
        assert!(resolve(path, Some("off"), None, false).is_err());
    }

    #[test]
    fn soundtrack_transport_and_auto_advance_on_dummy_device() {
        let _lock = crate::SDL_TEST_LOCK.lock().unwrap();
        let _dummy = top_platform_sdl::init_headless().unwrap();
        let sdl = top_platform_sdl::init().unwrap();
        let mut audio = DesktopAudio::new(Ok(sdl.audio().unwrap()));
        let (_dir, album) = disc();
        let mut player = Player {
            view: Soundtrack {
                tracks: album.tracks.clone(),
                ..Soundtrack::default()
            },
            album: Some(Album::Disc(album)),
            ..Player::default()
        };
        let master = MasterVolume::default();
        for cmd in [Transport::Play(0), Transport::Seek(73), Transport::Toggle] {
            player.act(cmd, &mut audio, master, None).unwrap();
        }
        assert!(!player.view.playing);
        assert_eq!(player.view.position, 73);
        player
            .act(Transport::Toggle, &mut audio, master, None)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while player.view.selected == 0 {
            player.pump(&mut audio, master, None).unwrap();
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(4));
        }
        assert!(player.view.playing);
        player
            .act(Transport::Repeat, &mut audio, master, None)
            .unwrap();
        player
            .act(Transport::Seek(74), &mut audio, master, None)
            .unwrap();
        while player.view.position >= 74 {
            player.pump(&mut audio, master, None).unwrap();
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(4));
        }
        assert_eq!(player.view.selected, 1);
        assert!(player.view.playing);
        player
            .act(Transport::Stop, &mut audio, master, None)
            .unwrap();
        assert!(player.playback.is_none());
        assert_eq!(player.view.position, 0);
    }
}
