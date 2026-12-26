// SPDX-License-Identifier: MPL-2.0
//! Library playback (UX-C4, #1048): the host's active album and the
//! selected game's track list, independent of the emulated drive and of
//! the music editor's transport.
//!
//! # Overview
//!
//! [`Player`] owns the *active album*: the game whose track plays, is
//! paused, or played last, with its transport (Play, Pause, Next,
//! Previous, Seek, Shuffle, Repeat, Stop). Browsing to another game or
//! system keeps it playing, and the library's mini bar shows it. The
//! selected game's Soundtrack tab reads that game's track list into a
//! separate *browse* slot, so it can be inspected without touching what
//! plays; starting one of its tracks makes it the active album. The state
//! and the commands do not depend on how they are drawn, so the living
//! room (UX-D2/D3) can drive the same player.
//!
//! Only the worker touches disc files. A new play or seek drops the old
//! receiver and SDL queue together, so stale samples cannot enter a new track.
//!
//! # Audio arbitration
//!
//! 1. A game in front of the library, or one resumed from the library's
//!    Game menu, owns the audio ([`Gate::Game`]): the soundtrack pauses
//!    ([`Player::yield_audio`]) and refuses to start. Starting a game
//!    yields it at once (`start_game_audio`).
//! 2. A game sent "Back to library" and paused there (UX-A4) leaves the
//!    audio free: the soundtrack may play. Resuming the game yields it.
//! 3. The music editor owns the audio while open ([`Gate::MusicEditor`]):
//!    opening it yields the soundtrack, which refuses to start and says
//!    why in its tab.
//! 4. Reopening the output (UX-A9) or losing its device pauses playback
//!    with the album and position kept; Play resumes on the new output.
//!
//! # Quirks
//!
//! 1. Pause stops the stream and keeps the position; Play starts a new
//!    stream there. Stop goes back to the start of the track.
//! 2. Next and Previous on a paused or stopped album only select the other
//!    track. Previous restarts a track played for more than 3 s.
//! 3. Shuffle keeps one random order of the album, the current track
//!    first; the clock seeds it (this is host code, not the core).
//! 4. Track names come from the games repository by `(disc identity,
//!    track number)` ([`names`]).
//!
//! # References
//!
//! * Issue #1048; plan r3 §5.3 and §7 Track C.
//! * `crates/top-ui/src/game_list/soundtrack.rs`: the views and commands.
//! * `apps/top-app/src/desktop/session_flow.rs`: "Back to library".
mod names;

use super::{Desktop, audio::DesktopAudio, mdplus};
use names::{DiscIdentity, TrackKey, TrackNames};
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
use top_i18n::t;
use top_platform_sdl::{CddaStream, SdlAudio, SdlEditorAudio};
use top_runtime::{
    MasterVolume, NeoGeoBoard,
    gba_gsf::{GsfAudio, GsfFile, GsfPlayer, GsfTrackMetadata},
    input::InputProvider,
    neogeo_soundtrack::{self, CaptureConfig, CapturedTrack, ProbeCache, ProbeConfig, ProbedTrack},
    nes_nsf::{NsfAudio, NsfFile, NsfPlayer},
    snes_spc::{SpcAudio, SpcFile, SpcPlayer},
};
use top_ui::{
    MediaKey, UiEvent,
    game_list::{
        AudioTrack, GameId, GameList, GameTrack, Soundtrack, SoundtrackCommand, Transport,
    },
    settings::DataFolder,
};

const SAMPLES_PER_SECOND: u64 = 48_000;
const SECTORS_PER_SECOND: u64 = 75;
const DEFAULT_PREVIEW_SECS: u32 = 60;
const MAX_TRACK_SECS: u32 = 600;
const MAX_SPC_ALBUM_TRACKS: usize = 256;
const MAX_GSF_ALBUM_TRACKS: usize = 256;

fn ms_to_sectors(ms: u32) -> u32 {
    let sectors = u64::from(ms) * SECTORS_PER_SECOND / 1_000;
    u32::try_from(sectors).unwrap_or(u32::MAX).max(1)
}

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

/// The track list of a probed cartridge, named by `(disc, sound command)`.
fn build_neogeo_track_lists(
    disc: DiscIdentity,
    probed: &[ProbedTrack],
    names: &[GameTrack],
) -> NeoGeoTrackLists {
    let names = TrackNames::new(disc, names);
    let mut tracks = Vec::with_capacity(probed.len());
    let mut track_names = Vec::with_capacity(probed.len());
    let mut track_codes = Vec::with_capacity(probed.len());
    for (idx, item) in probed.iter().enumerate() {
        let meta = names.get(TrackKey {
            disc,
            number: item.code,
        });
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
    raw_identity: Option<DiscIdentity>,
    /// The repository's names last put on the tracks, and the disc they
    /// were filed under.
    names: Option<(DiscIdentity, Vec<GameTrack>)>,
}

struct NeoGeoAlbum {
    /// What the cartridge's track names are filed under: its `M1` SHA-1.
    disc: DiscIdentity,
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

struct SpcTrackEntry {
    path: PathBuf,
}

/// The `.gsf` and `.minigsf` files of one folder, one track each.
struct GsfAlbum {
    paths: Vec<PathBuf>,
    initial_selected: usize,
    tracks: Arc<[AudioTrack]>,
    track_names: Arc<[Option<String>]>,
    track_subtitles: Arc<[Option<String>]>,
}

struct SpcAlbum {
    entries: Vec<SpcTrackEntry>,
    initial_selected: usize,
    tracks: Arc<[AudioTrack]>,
    track_names: Arc<[Option<String>]>,
    track_subtitles: Arc<[Option<String>]>,
}

struct NsfAlbum {
    path: PathBuf,
    source_label: String,
    initial_selected: usize,
    tracks: Arc<[AudioTrack]>,
    track_names: Arc<[Option<String>]>,
    track_subtitles: Arc<[Option<String>]>,
}

enum Album {
    Disc(DiscAlbum),
    NeoGeo(NeoGeoAlbum),
    Spc(SpcAlbum),
    Nsf(NsfAlbum),
    Gsf(GsfAlbum),
}

fn collect_spc_in_dir(dir: &Path) -> Vec<PathBuf> {
    let Ok(listing) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = listing
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| crate::library::is_spc_path(path))
        .collect();
    paths.sort_unstable();
    paths.truncate(MAX_SPC_ALBUM_TRACKS);
    paths
}

fn discover_spc_paths(source_path: &Path) -> Vec<PathBuf> {
    if crate::library::is_spc_path(source_path) {
        let mut paths = source_path
            .parent()
            .map_or_else(Vec::new, collect_spc_in_dir);
        if !paths.iter().any(|path| path == source_path) {
            paths.push(source_path.to_path_buf());
            paths.sort_unstable();
        }
        return paths;
    }
    let Some(parent) = source_path.parent() else {
        return Vec::new();
    };
    if let Some(stem) = source_path.file_stem() {
        let companion = parent.join(format!("{}.spc", stem.to_string_lossy()));
        if companion.is_file() {
            return vec![companion];
        }
        let subfolder = parent.join(stem);
        if subfolder.is_dir() {
            let sub_paths = collect_spc_in_dir(&subfolder);
            if !sub_paths.is_empty() {
                return sub_paths;
            }
        }
    }
    collect_spc_in_dir(parent)
}

fn build_spc_album(paths: Vec<PathBuf>, selected_path: Option<&Path>) -> Result<SpcAlbum, String> {
    let mut entries = Vec::new();
    let mut tracks = Vec::new();
    let mut track_names = Vec::new();
    let mut track_subtitles = Vec::new();
    let mut initial_selected = 0_usize;
    for path in paths {
        let Ok(meta) = SpcFile::metadata_from_file(&path) else {
            continue;
        };
        let index = entries.len();
        if selected_path.is_some_and(|target| target == path.as_path()) {
            initial_selected = index;
        }
        let fallback = path
            .file_stem()
            .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
        tracks.push(AudioTrack {
            number: u8::try_from(index + 1).unwrap_or(u8::MAX),
            sectors: ms_to_sectors(meta.total_duration_ms()),
        });
        track_names.push(Some(meta.display_title(&fallback)));
        track_subtitles.push(meta.subtitle());
        entries.push(SpcTrackEntry { path });
    }
    if entries.is_empty() {
        return Err("No valid SPC700 audio files found.".into());
    }
    Ok(SpcAlbum {
        entries,
        initial_selected,
        tracks: tracks.into(),
        track_names: track_names.into(),
        track_subtitles: track_subtitles.into(),
    })
}

fn discover_nsf_path(source_path: &Path) -> Option<PathBuf> {
    if crate::library::is_nsf_path(source_path) {
        return Some(source_path.to_path_buf());
    }
    let parent = source_path.parent()?;
    let stem = source_path.file_stem()?.to_string_lossy();
    for ext in ["nsfe", "nsf2", "nsf"] {
        let companion = parent.join(format!("{stem}.{ext}"));
        if companion.is_file() {
            return Some(companion);
        }
    }
    None
}

fn build_nsf_album(path: PathBuf) -> Result<NsfAlbum, String> {
    let meta = NsfFile::metadata_from_file(&path).map_err(|err| err.to_string())?;
    if meta.tracks.is_empty() {
        return Err("NSF file contains no playable tracks.".into());
    }
    let mut tracks = Vec::with_capacity(meta.tracks.len());
    let mut track_names = Vec::with_capacity(meta.tracks.len());
    let mut track_subtitles = Vec::with_capacity(meta.tracks.len());
    for track in &meta.tracks {
        tracks.push(AudioTrack {
            number: track.display_number,
            sectors: ms_to_sectors(track.total_duration_ms()),
        });
        track_names.push(track.title.clone());
        track_subtitles.push(track.subtitle(meta.title.as_deref(), meta.artist.as_deref()));
    }
    Ok(NsfAlbum {
        path,
        source_label: meta.source_label,
        initial_selected: meta.initial_track,
        tracks: tracks.into(),
        track_names: track_names.into(),
        track_subtitles: track_subtitles.into(),
    })
}

fn collect_gsf_in_dir(dir: &Path) -> Vec<PathBuf> {
    let Ok(listing) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = listing
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| crate::library::is_gsf_path(path))
        .collect();
    paths.sort_unstable();
    paths.truncate(MAX_GSF_ALBUM_TRACKS);
    paths
}

/// A GSF file's own folder, or a game's companion tracks: `<stem>.minigsf`
/// or `<stem>.gsf`, then the `<stem>/` folder, then the game's folder.
fn discover_gsf_paths(source_path: &Path) -> Vec<PathBuf> {
    let Some(parent) = source_path.parent() else {
        return Vec::new();
    };
    if crate::library::is_gsf_path(source_path) {
        let mut paths = collect_gsf_in_dir(parent);
        if !paths.iter().any(|path| path == source_path) {
            paths.push(source_path.to_path_buf());
            paths.sort_unstable();
        }
        return paths;
    }
    if let Some(stem) = source_path.file_stem() {
        for ext in ["minigsf", "gsf"] {
            let companion = parent.join(format!("{}.{ext}", stem.to_string_lossy()));
            if companion.is_file() {
                return vec![companion];
            }
        }
        let paths = collect_gsf_in_dir(&parent.join(stem));
        if !paths.is_empty() {
            return paths;
        }
    }
    collect_gsf_in_dir(parent)
}

fn build_gsf_album(paths: Vec<PathBuf>, selected_path: Option<&Path>) -> Result<GsfAlbum, String> {
    let mut admitted = Vec::new();
    let mut tracks = Vec::new();
    let mut track_names = Vec::new();
    let mut track_subtitles = Vec::new();
    let mut initial_selected = 0_usize;
    for path in paths {
        let Ok(meta) = GsfTrackMetadata::from_file(&path) else {
            continue;
        };
        let index = admitted.len();
        if selected_path.is_some_and(|target| target == path.as_path()) {
            initial_selected = index;
        }
        tracks.push(AudioTrack {
            number: u8::try_from(index + 1).unwrap_or(u8::MAX),
            sectors: ms_to_sectors(meta.total_duration_ms()),
        });
        track_subtitles.push(meta.subtitle());
        track_names.push(meta.title.or_else(|| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
        }));
        admitted.push(path);
    }
    if admitted.is_empty() {
        return Err(t!("library-soundtrack-gsf-unreadable"));
    }
    Ok(GsfAlbum {
        paths: admitted,
        initial_selected,
        tracks: tracks.into(),
        track_names: track_names.into(),
        track_subtitles: track_subtitles.into(),
    })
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
    let disc = match media {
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
                raw_identity: None,
                names: None,
            }));
        }
        Media::Disc(path) => {
            top_content::stream_disc(path, options, streaming).map_err(|e| e.to_string())?
        }
    };
    let raw_identity = disc.data_track_raw_sha1().map(DiscIdentity);
    let (toc, manifest) = disc.into_parts();
    // Atari's Jaguar CD-ROM developer manual, Disc & Data Format, reserves
    // the first session for Red Book audio. Later sessions carry boot and
    // game data in audio-formatted sectors and may also carry game audio.
    // https://asterick.github.io/jag-docs/cdrom/data-format.html#session-layout
    let last_audio = manifest
        .jaguar_cd_sha1
        .and_then(|_| manifest.layout.session(1).map(|session| session.last_track));
    let (starts, tracks): (Vec<_>, Vec<_>) = manifest
        .tracks
        .iter()
        .filter(|t| !t.data && t.program > 0 && last_audio.is_none_or(|last| t.number <= last))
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
        return Err(t!("library-soundtrack-no-cd-audio"));
    }
    Ok(Album::Disc(DiscAlbum {
        toc: Arc::new(CddaReader::new(toc)),
        starts,
        tracks: tracks.into(),
        raw_identity,
        names: None,
    }))
}

/// A PC-FX playlist uses its boot disc, like the game's settings. An
/// individual member still opens its own tracks. Never probe for a Mega Drive
/// companion beside a PC-FXGA program.
fn pcfx_album(
    path: &Path,
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> Result<Album, String> {
    if crate::launch::pcfx::is_huexe(path) {
        return Err(t!("pcfx-program-no-disc"));
    }
    let path = if crate::disc_target::is_playlist(path) {
        let paths = top_content::read_disc_playlist(path).map_err(|error| error.to_string())?;
        top_runtime::mdcd::disc_image_path(&paths[0]).map_err(|error| error.to_string())?
    } else {
        path.to_owned()
    };
    load(&Media::Disc(path), options, streaming)
}

fn track_metadata<'a>(
    library: &'a GameList,
    id: GameId,
    library_identity: Option<DiscIdentity>,
    album: &Album,
    tdo: bool,
) -> (Option<DiscIdentity>, &'a [GameTrack]) {
    if tdo && let Album::Disc(album) = album {
        let tracks = album
            .raw_identity
            .and_then(|disc| library.database_by_system_sha1(crate::games_index::TDO, disc.0))
            .map_or(&[][..], |game| game.tracks.as_slice());
        return (album.raw_identity, tracks);
    }
    let tracks = library
        .database_game(id)
        .map_or(&[][..], |game| game.tracks.as_slice());
    (library_identity, tracks)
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
    Spc {
        // Drop order: detach the SDL callback stream before joining the SPC worker.
        stream: SdlAudio,
        audio: SpcAudio,
        track_index: usize,
        base_frames: u64,
        total_frames: u64,
        repeat: bool,
        volume: (MasterVolume, u8),
    },
    Nsf {
        // Drop order: detach the SDL callback stream before joining the NSF worker.
        stream: SdlAudio,
        audio: NsfAudio,
        track_index: usize,
        base_frames: u64,
        total_frames: u64,
        repeat: bool,
        volume: (MasterVolume, u8),
    },
    Gsf {
        // Drop order: detach the SDL callback stream before joining the GSF worker.
        stream: SdlAudio,
        audio: GsfAudio,
        track_index: usize,
        base_frames: u64,
        total_frames: u64,
        repeat: bool,
        volume: (MasterVolume, u8),
    },
}

/// Who may use the audio output now: the arbitration rules in the module
/// header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gate {
    /// The library is in front and nothing else plays: the soundtrack may.
    Open,
    /// A game is in front, or was resumed behind the library.
    Game,
    /// The music editor is open.
    MusicEditor,
}

impl Gate {
    pub(super) const fn of(game_owns_audio: bool, music_editor: bool) -> Self {
        if music_editor {
            Self::MusicEditor
        } else if game_owns_audio {
            Self::Game
        } else {
            Self::Open
        }
    }

    /// Why the soundtrack cannot start now, when it cannot.
    fn message(self) -> Option<String> {
        match self {
            Self::Open => None,
            Self::Game => Some(t!("library-soundtrack-blocked-game")),
            Self::MusicEditor => Some(t!("library-soundtrack-blocked-music")),
        }
    }
}

/// Previous goes back to the start of a track played longer than this
/// (3 s), and to the previous track otherwise.
const RESTART_SECTORS: u32 = 3 * 75;

/// The selected game's album while it is not the active one: its track
/// list can be read and inspected without touching what plays.
struct Browse {
    id: GameId,
    loading: Option<Loading>,
    album: Option<Album>,
    view: Soundtrack,
}

/// What the selected game asks of the player this pass.
#[derive(Debug, PartialEq, Eq)]
enum Select {
    Keep,
    Load(GameId),
}

/// The library's player (UX-C4): the active album, with its transport and
/// its audio, and the selected game's album when that is another game.
#[derive(Default)]
pub(super) struct Player {
    /// The active album's game.
    id: Option<GameId>,
    loading: Option<Loading>,
    preparing: Option<Preparing>,
    cached_capture: Option<(usize, CapturedTrack)>,
    paused_spc: Option<(usize, Box<SpcPlayer>)>,
    paused_nsf: Option<(usize, Box<NsfPlayer>)>,
    paused_gsf: Option<(usize, Box<GsfPlayer>)>,
    album: Option<Album>,
    playback: Option<Playing>,
    view: Soundtrack,
    /// The selected game's album, when it is not the active one.
    browse: Option<Browse>,
    /// The active album's shuffled order, the track it started from first.
    order: Vec<usize>,
    /// The shuffle generator's state, seeded on first use.
    seed: u64,
    /// A media key's command, run at the next poll.
    pending: Option<Transport>,
}

impl Player {
    #[cfg(test)]
    pub(super) fn playing(&self) -> bool {
        self.playback.is_some()
    }

    /// Drop the selected game's album; the library's data changed. The
    /// active album keeps playing.
    pub(super) fn forget_browse(&mut self) {
        self.browse = None;
    }

    /// Pause library playback, keeping the album and the position, because
    /// something else takes the audio: a game, the music editor, or the
    /// output being reopened (UX-A9). Returns whether it was playing.
    pub(super) fn yield_audio(&mut self) -> bool {
        if self.playback.is_none() && self.preparing.is_none() {
            return false;
        }
        self.pause_playback();
        self.view.paused = true;
        true
    }

    /// Stop standalone `.spc` / `.nsf` / `.gsf` playback when the player leaves the
    /// Music / Soundtrack tab (#969, #860).
    fn stop_spc_on_leave(&mut self, selected: Option<GameId>) -> bool {
        if !matches!(
            self.album,
            Some(Album::Spc(_) | Album::Nsf(_) | Album::Gsf(_))
        ) || self.id == selected
        {
            return false;
        }
        if self.playback.is_none() && !self.view.paused {
            return false;
        }
        self.stop();
        self.view.position = 0;
        self.view.paused = false;
        self.view.message = None;
        true
    }

    /// Queue an OS media key's command for the next poll.
    pub(super) fn media_key(&mut self, key: MediaKey) {
        let playing = self.view.playing || self.preparing.is_some();
        let transport = match key {
            MediaKey::Play if playing => None,
            MediaKey::Pause if !playing => None,
            MediaKey::Play | MediaKey::Pause | MediaKey::PlayPause => Some(Transport::Toggle),
            MediaKey::Stop => Some(Transport::Stop),
            MediaKey::Next => Some(Transport::Next),
            MediaKey::Previous => Some(Transport::Previous),
        };
        self.pending = transport.or(self.pending);
    }

    /// Keep or drop the browsed album for the game the library selects.
    /// The active album is never touched.
    fn select(&mut self, selected: Option<GameId>) -> Select {
        match selected {
            Some(game) if self.id != Some(game) => {
                if self.browse.as_ref().is_some_and(|browse| browse.id == game) {
                    Select::Keep
                } else {
                    self.browse = None;
                    Select::Load(game)
                }
            }
            _ => {
                self.browse = None;
                Select::Keep
            }
        }
    }

    /// Make the browsed album the active one, stopping the old one. The
    /// volume is the player's, not the album's.
    fn adopt(&mut self) {
        let Some(browse) = self.browse.take() else {
            return;
        };
        self.stop();
        let volume = self.view.volume;
        self.id = Some(browse.id);
        self.loading = browse.loading;
        self.album = browse.album;
        self.cached_capture = None;
        self.paused_spc = None;
        self.paused_nsf = None;
        self.paused_gsf = None;
        self.view = browse.view;
        self.view.volume = volume;
        self.view.paused = false;
        self.order.clear();
        if self.view.shuffle {
            self.shuffle_order();
        }
    }

    /// The view the selected game's Soundtrack tab shows.
    fn selected_view(&self, game: GameId) -> Option<&Soundtrack> {
        if self.id == Some(game) {
            Some(&self.view)
        } else {
            self.browse
                .as_ref()
                .filter(|browse| browse.id == game)
                .map(|browse| &browse.view)
        }
    }

    /// The active album, for the mini bar, while a track is under way.
    fn now_playing(&self) -> Option<(GameId, Soundtrack)> {
        let id = self.id?;
        self.view.started().then(|| (id, self.view.clone()))
    }

    /// Runs a command for `command.game`'s album. Starting a track of the
    /// browsed album makes it the active album; a closed gate refuses to
    /// start one and says why.
    fn command(
        &mut self,
        command: SoundtrackCommand,
        gate: Gate,
        audio: &mut DesktopAudio,
        master: MasterVolume,
        wake: Option<&Arc<dyn Fn() + Send + Sync>>,
    ) -> io::Result<()> {
        let transport = command.transport;
        let active = self.id == Some(command.game);
        if !active {
            let Some(browse) = self
                .browse
                .as_mut()
                .filter(|browse| browse.id == command.game)
            else {
                return Ok(());
            };
            if !matches!(transport, Transport::Play(_) | Transport::Toggle) {
                if let Transport::Volume(volume) = transport {
                    self.view.volume = volume;
                }
                browse_act(&mut browse.view, transport);
                return Ok(());
            }
            if let Some(message) = gate.message() {
                browse.view.message = Some(message);
                return Ok(());
            }
            self.adopt();
        }
        let starts = match transport {
            Transport::Play(_) => true,
            Transport::Toggle => !self.view.playing && self.preparing.is_none(),
            _ => false,
        };
        if starts && let Some(message) = gate.message() {
            self.view.message = Some(message);
            return Ok(());
        }
        self.act(transport, audio, master, wake)
    }

    fn random(&mut self) -> u64 {
        if self.seed == 0 {
            self.seed = clock_seed();
        }
        // xorshift64*: the order only has to look random to a listener.
        let mut state = self.seed;
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        self.seed = state;
        state.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Shuffle the active album, the selected track first.
    fn shuffle_order(&mut self) {
        let count = self.view.tracks.len();
        if count == 0 {
            self.order.clear();
            return;
        }
        let current = self.view.selected.min(count - 1);
        let mut rest: Vec<usize> = (0..count).filter(|&index| index != current).collect();
        for high in (1..rest.len()).rev() {
            let span = u64::try_from(high + 1).unwrap_or(u64::MAX);
            let pick = usize::try_from(self.random() % span).unwrap_or(0);
            rest.swap(high, pick);
        }
        self.order = std::iter::once(current).chain(rest).collect();
    }

    /// The track after (or before) the selected one, in album order or in
    /// the shuffled order. `wrap` goes round at the ends.
    fn step(&mut self, forward: bool, wrap: bool) -> Option<usize> {
        let count = self.view.tracks.len();
        if count == 0 {
            return None;
        }
        let current = self.view.selected.min(count - 1);
        if !self.view.shuffle {
            return step_index(current, count, forward, wrap);
        }
        if self.order.len() != count {
            self.shuffle_order();
        }
        let at = self
            .order
            .iter()
            .position(|&index| index == current)
            .unwrap_or(0);
        step_index(at, count, forward, wrap).and_then(|to| self.order.get(to).copied())
    }

    #[allow(clippy::too_many_lines)] // Keep audio setup and startup for each soundtrack backend together.
    fn start(
        &mut self,
        audio: &mut DesktopAudio,
        master: MasterVolume,
        wake: Option<&Arc<dyn Fn() + Send + Sync>>,
    ) -> io::Result<()> {
        let resume_spc = self.paused_spc.take();
        let resume_nsf = self.paused_nsf.take();
        let held_gba_player = self.paused_gsf.take();
        self.stop();
        self.view.paused = false;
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
            Album::Spc(spc_album) => {
                let Some(entry) = spc_album.entries.get(index) else {
                    return Ok(());
                };
                let volume = effective_volume(master, self.view.volume);
                let (spc_audio, output, base_frames, total_frames) =
                    if let Some((paused_idx, player)) = resume_spc
                        && paused_idx == index
                    {
                        let base = player.position_frames();
                        let total = player.total_frames();
                        let (spc_audio, output) =
                            SpcAudio::spawn_player(player, self.view.repeat, volume)?;
                        (spc_audio, output, base, total)
                    } else {
                        let spc = SpcFile::from_file(&entry.path).map_err(io::Error::other)?;
                        let player = Box::new(SpcPlayer::new(spc));
                        let total = player.total_frames();
                        let (spc_audio, output) =
                            SpcAudio::spawn_player(player, self.view.repeat, volume)?;
                        (spc_audio, output, 0, total)
                    };
                let stream = audio.ensure_output()?.attach_48khz(output)?;
                self.view.playing = true;
                self.view.loading = false;
                self.view.seekable = false;
                self.view.position = samples_to_sectors(base_frames);
                self.view.message = None;
                self.playback = Some(Playing::Spc {
                    stream,
                    audio: spc_audio,
                    track_index: index,
                    base_frames,
                    total_frames,
                    repeat: self.view.repeat,
                    volume: (master, self.view.volume),
                });
                Ok(())
            }
            Album::Nsf(nsf_album) => {
                let volume = effective_volume(master, self.view.volume);
                let (nsf_audio, output, base_frames, total_frames) =
                    if let Some((paused_idx, player)) = resume_nsf
                        && paused_idx == index
                    {
                        let base = player.position_frames();
                        let total = player.total_frames();
                        let (nsf_audio, output) =
                            NsfAudio::spawn_player(player, self.view.repeat, volume)?;
                        (nsf_audio, output, base, total)
                    } else {
                        let nsf = NsfFile::from_file(&nsf_album.path).map_err(io::Error::other)?;
                        let player =
                            Box::new(NsfPlayer::new(nsf, index).map_err(io::Error::other)?);
                        let total = player.total_frames();
                        let (nsf_audio, output) =
                            NsfAudio::spawn_player(player, self.view.repeat, volume)?;
                        (nsf_audio, output, 0, total)
                    };
                let stream = audio.ensure_output()?.attach_48khz(output)?;
                self.view.playing = true;
                self.view.loading = false;
                self.view.seekable = false;
                self.view.position = samples_to_sectors(base_frames);
                self.view.message = None;
                self.playback = Some(Playing::Nsf {
                    stream,
                    audio: nsf_audio,
                    track_index: index,
                    base_frames,
                    total_frames,
                    repeat: self.view.repeat,
                    volume: (master, self.view.volume),
                });
                Ok(())
            }
            Album::Gsf(gsf_album) => {
                let Some(path) = gsf_album.paths.get(index) else {
                    return Ok(());
                };
                let volume = effective_volume(master, self.view.volume);
                let player = if let Some((paused_idx, player)) = held_gba_player
                    && paused_idx == index
                {
                    player
                } else {
                    let load_error = |error: top_runtime::gba_gsf::GsfFileError| {
                        io::Error::other(t!(
                            "library-soundtrack-gsf-failed",
                            detail = error.to_string()
                        ))
                    };
                    let file = GsfFile::from_file(path).map_err(load_error)?;
                    Box::new(GsfPlayer::new(file).map_err(load_error)?)
                };
                let base_frames = player.position_frames();
                let total_frames = player.total_frames();
                let (gsf_audio, output) = GsfAudio::spawn_player(player, self.view.repeat, volume)?;
                let stream = audio.ensure_output()?.attach_48khz(output)?;
                self.view.playing = true;
                self.view.loading = false;
                self.view.seekable = false;
                self.view.position = samples_to_sectors(base_frames);
                self.view.message = None;
                self.playback = Some(Playing::Gsf {
                    stream,
                    audio: gsf_audio,
                    track_index: index,
                    base_frames,
                    total_frames,
                    repeat: self.view.repeat,
                    volume: (master, self.view.volume),
                });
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

    fn pause_playback(&mut self) {
        self.preparing = None;
        match self.playback.take() {
            Some(Playing::Spc {
                stream,
                audio,
                track_index,
                ..
            }) => {
                drop(stream);
                self.paused_spc = audio.pause_and_take().map(|player| (track_index, player));
            }
            Some(Playing::Nsf {
                stream,
                audio,
                track_index,
                ..
            }) => {
                drop(stream);
                self.paused_nsf = audio.pause_and_take().map(|player| (track_index, player));
            }
            Some(Playing::Gsf {
                stream,
                audio,
                track_index,
                ..
            }) => {
                drop(stream);
                self.paused_gsf = audio.pause_and_take().map(|player| (track_index, player));
            }
            Some(Playing::Disc { .. } | Playing::NeoGeo { .. }) | None => {}
        }
        self.view.playing = false;
        self.view.loading = false;
    }

    fn stop(&mut self) {
        self.preparing = None;
        self.playback = None;
        self.paused_spc = None;
        self.paused_nsf = None;
        self.paused_gsf = None;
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
                self.paused_spc = None;
                self.paused_nsf = None;
                self.paused_gsf = None;
                self.view.selected = index;
                self.view.position = 0;
                self.start(audio, master, wake)?;
            }
            Transport::Play(_) => (),
            Transport::Toggle if self.view.playing || self.preparing.is_some() => {
                self.pause_playback();
                self.view.paused = true;
                self.view.message = None;
            }
            Transport::Toggle => self.start(audio, master, wake)?,
            Transport::Stop | Transport::Close => {
                self.stop();
                self.view.position = 0;
                self.view.paused = false;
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
                    Some(Playing::Spc { .. } | Playing::Nsf { .. } | Playing::Gsf { .. })
                    | None => (),
                }
                if restart_disc {
                    self.start(audio, master, wake)?;
                }
            }
            Transport::Repeat => {
                self.view.repeat = !self.view.repeat;
                match &mut self.playback {
                    Some(Playing::NeoGeo { stream, repeat, .. }) => {
                        stream.set_loop(self.view.repeat)?;
                        *repeat = self.view.repeat;
                    }
                    Some(Playing::Spc { audio, repeat, .. }) => {
                        audio.set_repeat(self.view.repeat)?;
                        *repeat = self.view.repeat;
                    }
                    Some(Playing::Nsf { audio, repeat, .. }) => {
                        audio.set_repeat(self.view.repeat)?;
                        *repeat = self.view.repeat;
                    }
                    Some(Playing::Gsf { audio, repeat, .. }) => {
                        audio.set_repeat(self.view.repeat)?;
                        *repeat = self.view.repeat;
                    }
                    Some(Playing::Disc { .. }) | None => (),
                }
            }
            Transport::Shuffle => {
                self.view.shuffle = !self.view.shuffle;
                if self.view.shuffle {
                    self.shuffle_order();
                } else {
                    self.order.clear();
                }
            }
            Transport::Volume(value) => self.view.volume = value,
            Transport::Next => self.skip(true, audio, master, wake)?,
            Transport::Previous => self.skip(false, audio, master, wake)?,
        }
        Ok(())
    }

    /// Next or Previous. A playing track moves on and plays; a paused or
    /// stopped one only selects the other track. Previous restarts a track
    /// played for more than 3 s.
    fn skip(
        &mut self,
        forward: bool,
        audio: &mut DesktopAudio,
        master: MasterVolume,
        wake: Option<&Arc<dyn Fn() + Send + Sync>>,
    ) -> io::Result<()> {
        let resume = self.view.playing || self.preparing.is_some();
        let index = if !forward && self.view.position > RESTART_SECTORS {
            Some(self.view.selected)
        } else {
            self.step(forward, true)
        };
        let Some(index) = index else {
            return Ok(());
        };
        self.stop();
        self.view.selected = index;
        self.view.position = 0;
        if resume {
            self.start(audio, master, wake)
        } else {
            Ok(())
        }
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
            Playing::Spc {
                audio,
                base_frames,
                total_frames,
                repeat,
                volume,
                ..
            } => {
                if *volume != (master, self.view.volume) {
                    audio.set_master_volume(effective_volume(master, self.view.volume));
                    *volume = (master, self.view.volume);
                }
                if *repeat != self.view.repeat {
                    audio.set_repeat(self.view.repeat)?;
                    *repeat = self.view.repeat;
                }
                let delivered = base_frames.saturating_add(audio.frames_delivered());
                let pos_frames = if self.view.repeat && *total_frames > 0 {
                    delivered % *total_frames
                } else {
                    delivered.min(*total_frames)
                };
                self.view.position = samples_to_sectors(pos_frames);
                if !self.view.repeat && audio.drained() {
                    ended = true;
                }
            }
            Playing::Nsf {
                audio,
                base_frames,
                total_frames,
                repeat,
                volume,
                ..
            } => {
                if *volume != (master, self.view.volume) {
                    audio.set_master_volume(effective_volume(master, self.view.volume));
                    *volume = (master, self.view.volume);
                }
                if *repeat != self.view.repeat {
                    audio.set_repeat(self.view.repeat)?;
                    *repeat = self.view.repeat;
                }
                let delivered = base_frames.saturating_add(audio.frames_delivered());
                let pos_frames = if self.view.repeat && *total_frames > 0 {
                    delivered % *total_frames
                } else {
                    delivered.min(*total_frames)
                };
                self.view.position = samples_to_sectors(pos_frames);
                if !self.view.repeat && audio.drained() {
                    ended = true;
                }
            }
            Playing::Gsf {
                audio,
                base_frames,
                total_frames,
                repeat,
                volume,
                ..
            } => {
                if *volume != (master, self.view.volume) {
                    audio.set_master_volume(effective_volume(master, self.view.volume));
                    *volume = (master, self.view.volume);
                }
                if *repeat != self.view.repeat {
                    audio.set_repeat(self.view.repeat)?;
                    *repeat = self.view.repeat;
                }
                let delivered = base_frames.saturating_add(audio.frames_delivered());
                let pos_frames = if self.view.repeat && *total_frames > 0 {
                    delivered % *total_frames
                } else {
                    delivered.min(*total_frames)
                };
                self.view.position = samples_to_sectors(pos_frames);
                if !self.view.repeat && audio.drained() {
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
            if let Some(next) = self.step(true, false) {
                self.view.selected = next;
                return self.start(audio, master, wake);
            }
            self.view.paused = false;
        }
        Ok(())
    }
}

/// Whether a running game owns the audio: unless it waits paused behind
/// the library ("Back to library", UX-A4).
const fn game_owns_audio(in_library: bool, paused: bool) -> bool {
    !(in_library && paused)
}

const fn step_index(at: usize, count: usize, forward: bool, wrap: bool) -> Option<usize> {
    if forward {
        if at + 1 < count {
            Some(at + 1)
        } else if wrap {
            Some(0)
        } else {
            None
        }
    } else if at > 0 {
        Some(at - 1)
    } else if wrap {
        Some(count - 1)
    } else {
        None
    }
}

/// A seed for the shuffle generator. Library playback is host-side, so
/// the clock may pick it.
fn clock_seed() -> u64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    (now.as_secs().wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ u64::from(now.subsec_nanos())) | 1
}

/// A command for the browsed album that does not start it: it changes
/// only what the tab shows until a track plays.
fn browse_act(view: &mut Soundtrack, transport: Transport) {
    let count = view.tracks.len();
    match transport {
        Transport::Next | Transport::Previous if count > 0 => {
            let forward = transport == Transport::Next;
            if let Some(index) = step_index(view.selected.min(count - 1), count, forward, true) {
                view.selected = index;
                view.position = 0;
            }
        }
        Transport::Seek(position) => {
            if let Some(track) = view.tracks.get(view.selected) {
                view.position = position.min(track.sectors.saturating_sub(1));
            }
        }
        Transport::Repeat => view.repeat = !view.repeat,
        Transport::Shuffle => view.shuffle = !view.shuffle,
        Transport::Volume(volume) => view.volume = volume,
        Transport::Next
        | Transport::Previous
        | Transport::Play(_)
        | Transport::Toggle
        | Transport::Stop
        | Transport::Close => (),
    }
}

/// Takes a finished track list into `album` and its view. Returns whether
/// anything changed.
fn receive(
    loading: &mut Option<Loading>,
    album: &mut Option<Album>,
    view: &mut Soundtrack,
) -> bool {
    let Some(worker) = loading else {
        return false;
    };
    match worker.result.try_recv() {
        Ok(Ok(new)) => {
            match &new {
                Album::Disc(disc) => {
                    view.tracks = disc.tracks.clone();
                    view.track_names = Arc::default();
                    view.track_subtitles = Arc::default();
                    view.track_codes = Arc::default();
                    view.source_label = None;
                    view.seekable = true;
                }
                Album::NeoGeo(ng) => {
                    view.tracks = ng.tracks.clone();
                    view.track_names = ng.track_names.clone();
                    view.track_subtitles = Arc::default();
                    view.track_codes = ng.track_codes.clone();
                    view.source_label = Some("YM2610".into());
                    view.seekable = false;
                }
                Album::Spc(spc) => {
                    view.tracks = spc.tracks.clone();
                    view.track_names = spc.track_names.clone();
                    view.track_subtitles = spc.track_subtitles.clone();
                    view.track_codes = Arc::default();
                    view.source_label = Some("SPC700".into());
                    view.selected = spc.initial_selected;
                    view.position = 0;
                    view.seekable = false;
                }
                Album::Nsf(nsf) => {
                    view.tracks = nsf.tracks.clone();
                    view.track_names = nsf.track_names.clone();
                    view.track_subtitles = nsf.track_subtitles.clone();
                    view.track_codes = Arc::default();
                    view.source_label = Some(nsf.source_label.clone());
                    view.selected = nsf.initial_selected;
                    view.position = 0;
                    view.seekable = false;
                }
                Album::Gsf(gsf) => {
                    view.tracks = gsf.tracks.clone();
                    view.track_names = gsf.track_names.clone();
                    view.track_subtitles = gsf.track_subtitles.clone();
                    view.track_codes = Arc::default();
                    view.source_label = Some("GSF".into());
                    view.selected = gsf.initial_selected;
                    view.position = 0;
                    view.seekable = false;
                }
            }
            view.loading = false;
            view.message = None;
            *album = Some(new);
        }
        Ok(Err(message)) => {
            view.loading = false;
            view.message = Some(message);
        }
        Err(TryRecvError::Disconnected) => {
            view.loading = false;
            view.message = Some("Could not read the track list.".into());
        }
        Err(TryRecvError::Empty) => return false,
    }
    *loading = None;
    true
}

/// Puts the games repository's names on an album's tracks, keyed by
/// `(disc identity, track number)`, when they changed. Returns whether the
/// view changed.
fn name_tracks(
    album: &mut Album,
    view: &mut Soundtrack,
    tracks: &[GameTrack],
    disc: Option<DiscIdentity>,
    playing: bool,
) -> bool {
    match album {
        Album::Disc(album) => {
            let Some(disc) = disc else {
                return false;
            };
            if album
                .names
                .as_ref()
                .is_some_and(|(filed, names)| *filed == disc && names.as_slice() == tracks)
            {
                return false;
            }
            album.names = Some((disc, tracks.to_vec()));
            view.track_names = TrackNames::new(disc, tracks)
                .aligned(disc, album.tracks.iter().map(|track| track.number));
            true
        }
        Album::NeoGeo(ng) => {
            if tracks.is_empty() || ng.names.as_slice() == tracks {
                return false;
            }
            ng.names = tracks.to_vec();
            let (list, track_names, track_codes) =
                build_neogeo_track_lists(ng.disc, &ng.probed, &ng.names);
            ng.tracks = list.clone();
            ng.track_names = track_names.clone();
            ng.track_codes = track_codes.clone();
            view.track_names = track_names;
            view.track_codes = track_codes;
            if !playing {
                view.tracks = list;
            }
            true
        }
        Album::Spc(_) | Album::Nsf(_) | Album::Gsf(_) => false,
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    fn soundtrack_load(&self, id: GameId) -> io::Result<Loading> {
        let source = self
            .library
            .source_of(id)
            .ok_or_else(|| io::Error::other("Game unavailable."))?
            .clone();
        let row = self.library.game_of(id);
        let family = row.and_then(|game| game.family);
        let pcfx = row.is_some_and(|game| game.disc == Some(crate::library::ListedDisc::PcFx));
        let locale = self.bridge.locale().clone();
        if family == Some(Family::NeoGeo) {
            return self.neogeo_soundtrack_load(id, source);
        }
        let is_spc = crate::library::is_spc_path(&source.path);
        let is_snes = family == Some(Family::Snes) && source.member.is_none();
        let is_nsf = crate::library::is_nsf_path(&source.path);
        let is_nes_family =
            matches!(family, Some(Family::Nes | Family::Fds)) && source.member.is_none();
        let gsf_source = crate::library::is_gsf_path(&source.path);
        let is_gba = family == Some(Family::GameBoyAdvance) && source.member.is_none();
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
                let nsf_path = if is_nsf || is_nes_family {
                    discover_nsf_path(&source.path)
                } else {
                    None
                };
                let spc_paths = if nsf_path.is_none() && (is_spc || is_snes) {
                    discover_spc_paths(&source.path)
                } else {
                    Vec::new()
                };
                let gsf_paths = if gsf_source || is_gba {
                    discover_gsf_paths(&source.path)
                } else {
                    Vec::new()
                };
                let album = if pcfx {
                    top_i18n::with_locale(&locale, || {
                        pcfx_album(
                            &source.path,
                            &ImportOptions::cancelling(&cancelled),
                            &streaming,
                        )
                    })
                } else if !gsf_paths.is_empty() {
                    build_gsf_album(gsf_paths, gsf_source.then_some(source.path.as_path()))
                        .map(Album::Gsf)
                } else if gsf_source {
                    Err(t!("library-soundtrack-gsf-unreadable"))
                } else if let Some(path) = nsf_path {
                    build_nsf_album(path).map(Album::Nsf)
                } else if is_nsf {
                    Err("Could not read NSF audio file.".into())
                } else if !spc_paths.is_empty() {
                    build_spc_album(spc_paths, is_spc.then_some(source.path.as_path()))
                        .map(Album::Spc)
                } else if is_spc {
                    Err("Could not read SPC700 audio file.".into())
                } else {
                    let options = ImportOptions::cancelling(&cancelled);
                    resolve(
                        source.path,
                        pack.as_deref(),
                        disc.as_deref(),
                        source.member.is_some(),
                    )
                    .and_then(|media| load(&media, &options, &streaming))
                };
                if send.send(album).is_ok()
                    && let Some(wake) = wake
                {
                    wake();
                }
            })?;
        Ok(Loading { cancel, result })
    }

    #[allow(clippy::too_many_lines)] // Probe, name and stream setup stay in one worker.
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
                    // The music index files names under the M1 program's
                    // SHA-1; the game's own record names this cartridge.
                    let m1_hash = neogeo_soundtrack::m1_sha1(&audio.m1);
                    let disc = DiscIdentity::from_hex(&m1_hash).unwrap_or(DiscIdentity([0; 20]));
                    let names = if db_tracks.is_empty() {
                        let games_cache = crate::games_index::Cache::new(
                            games_dir,
                            Arc::new(AtomicBool::new(false)),
                        );
                        crate::games_index::cached_music_tracks(&games_cache, "neogeo", &m1_hash)
                    } else {
                        db_tracks
                    };
                    let (tracks, track_names, track_codes) =
                        build_neogeo_track_lists(disc, &probed, &names);
                    Ok(Album::NeoGeo(NeoGeoAlbum {
                        disc,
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

    /// Who may use the audio output now (UX-C4 arbitration): a game in
    /// front, or one resumed behind the library, owns it; a game paused
    /// "Back to library" (UX-A4) leaves it free; the music editor owns it
    /// while open.
    fn soundtrack_gate(&self) -> Gate {
        let in_library = self.session.in_library();
        let game_owns_audio = self
            .game
            .as_ref()
            .is_some_and(|game| game_owns_audio(in_library, game.paused()));
        Gate::of(game_owns_audio, self.music.active)
    }

    /// Route this pump's OS media keys to the library's player while the
    /// library owns the audio; a game in front or the music editor keeps
    /// them. Returns whether any came.
    pub(super) fn soundtrack_media_keys(&mut self, events: &[UiEvent]) -> bool {
        let open = self.soundtrack_gate() == Gate::Open;
        let mut any = false;
        for event in events {
            if let UiEvent::MediaKey(key) = event {
                any = true;
                if open {
                    self.soundtrack.media_key(*key);
                }
            }
        }
        any
    }

    /// The selected game's album, read in the background while another
    /// album stays active.
    fn soundtrack_browse(&self, game: GameId) -> Browse {
        let mut view = Soundtrack {
            volume: self.soundtrack.view.volume,
            ..Soundtrack::default()
        };
        let loading = match self.soundtrack_load(game) {
            Ok(worker) => {
                let is_neogeo =
                    self.library.game_of(game).and_then(|g| g.family) == Some(Family::NeoGeo);
                view.loading = true;
                view.message = Some(if is_neogeo {
                    "Probing sound commands…".into()
                } else {
                    t!(self.bridge.locale() => "library-soundtrack-looking")
                });
                Some(worker)
            }
            Err(error) => {
                view.message = Some(error.to_string());
                None
            }
        };
        Browse {
            id: game,
            loading,
            album: None,
            view,
        }
    }

    /// Take finished track lists and name their tracks from the games
    /// repository. Returns whether a view changed.
    fn soundtrack_receive(&mut self) -> bool {
        let lookup = |id, album: &Album| {
            let identity = self
                .library_data
                .local(id)
                .map(|local| DiscIdentity::of(&local.hashes));
            let tdo = self
                .library
                .game_of(id)
                .is_some_and(|game| game.disc == Some(crate::library::ListedDisc::Tdo));
            track_metadata(&self.shell.library, id, identity, album, tdo)
        };
        let player = &mut self.soundtrack;
        let mut changed = receive(&mut player.loading, &mut player.album, &mut player.view);
        if let Some(browse) = &mut player.browse {
            changed |= receive(&mut browse.loading, &mut browse.album, &mut browse.view);
        }
        if let (Some(id), Some(album)) = (player.id, player.album.as_mut()) {
            let (disc, tracks) = lookup(id, album);
            changed |= name_tracks(
                album,
                &mut player.view,
                tracks,
                disc,
                player.playback.is_some(),
            );
        }
        if let Some(browse) = &mut player.browse
            && let Some(album) = browse.album.as_mut()
        {
            let (disc, tracks) = lookup(browse.id, album);
            changed |= name_tracks(album, &mut browse.view, tracks, disc, false);
        }
        changed
    }

    /// One pass of the library's player (UX-C4): arbitration, the selected
    /// game's album, this pass's commands, audio delivery, and the views
    /// for the Soundtrack tab and the mini bar. Returns whether anything
    /// the library shows changed.
    pub(super) fn poll_soundtrack(&mut self) -> bool {
        let (selected, command) = self.shell.library.soundtrack_request();
        let gate = self.soundtrack_gate();
        let mut changed = false;
        if gate != Gate::Open {
            changed |= self.soundtrack.yield_audio();
        }
        changed |= self.soundtrack.stop_spc_on_leave(selected);
        if let Select::Load(game) = self.soundtrack.select(selected) {
            let browse = self.soundtrack_browse(game);
            self.soundtrack.browse = Some(browse);
            changed = true;
        }
        changed |= self.soundtrack_receive();
        let pending = self.soundtrack.pending.take().and_then(|transport| {
            let target = self
                .soundtrack
                .id
                .or_else(|| self.soundtrack.browse.as_ref().map(|browse| browse.id))?;
            Some(SoundtrackCommand {
                game: target,
                transport,
            })
        });
        let master = self.config.settings.master_volume;
        let wake = self.library_data.repaint.clone();
        for command in command.into_iter().chain(pending) {
            changed = true;
            let player = &mut self.soundtrack;
            if let Err(error) =
                player.command(command, gate, &mut self.audio, master, wake.as_ref())
            {
                player.stop();
                player.view.message = Some(format!("Playback failed. {error}"));
            }
        }
        let player = &mut self.soundtrack;
        if let Err(error) = player.pump(&mut self.audio, master, wake.as_ref()) {
            player.stop();
            player.view.message = Some(format!("Playback failed. {error}"));
            changed = true;
        }
        let view = selected.and_then(|game| {
            let mut view = self.soundtrack.selected_view(game)?.clone();
            if view.message.is_none() && !view.playing {
                view.message = gate.message();
            }
            Some((game, view))
        });
        changed |= self.shell.library.set_soundtrack(view);
        changed |= self
            .shell
            .library
            .set_now_playing(self.soundtrack.now_playing());
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::Duration};

    #[test]
    fn pcfx_music_streams_only_audio_from_discs_and_the_first_playlist_member() {
        use crate::desktop::tests::{desktop, write_disc_formats};

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut blocks = [[0; 2048]; 4];
        let marker = b"PC-FX:Hu_CD-ROM";
        blocks[0][..marker.len()].copy_from_slice(marker);
        let [cue, chd] = write_disc_formats(root, "Mixed", &[None, Some(&blocks), None]);
        let [data, _] = write_disc_formats(root, "Data", &[Some(&blocks)]);
        let playlist = root.join("Set.m3u");
        fs::write(&playlist, "Mixed.cue\nData.cue\n").unwrap();
        let program = root.join("Mixed.ex");
        fs::write(&program, b"HuEXE001").unwrap();
        let scan = crate::library::scan(&[root.to_owned()], &AtomicBool::new(false)).unwrap();
        let mut app = desktop(&root.join("config"));
        let mut album = |path: &Path| {
            let row = scan
                .games
                .iter()
                .find(|row| row.source.path == path)
                .unwrap();
            let id = app.library.insert(row.clone());
            let loading = app.soundtrack_load(id).unwrap();
            loading
                .result
                .recv_timeout(Duration::from_secs(30))
                .unwrap()
        };
        for path in [cue, chd, playlist] {
            let Album::Disc(disc) = album(&path).unwrap() else {
                panic!("expected a PC-FX disc album");
            };
            assert_eq!(
                &*disc.tracks,
                &[
                    AudioTrack {
                        number: 1,
                        sectors: 4
                    },
                    AudioTrack {
                        number: 3,
                        sectors: 4
                    }
                ]
            );
            assert_eq!(disc.toc.sector(disc.starts[1]).unwrap()[0], 0);
        }
        let no_audio = album(&data).err().unwrap();
        let no_disc = album(&program).err().unwrap();
        assert_eq!(
            no_audio,
            app.bridge.locale().t("library-soundtrack-no-cd-audio")
        );
        assert_eq!(no_disc, app.bridge.locale().t("pcfx-program-no-disc"));
    }

    fn tdo_cue(dir: &Path, with_audio: bool) -> (PathBuf, DiscIdentity) {
        use top_content::operafs::{
            LABEL_RECORD_TYPE, LABEL_SYNC, LABEL_VERSION, VOLUME_BLOCK_BYTES,
        };

        let mut blocks = vec![0; 40 * 2048];
        blocks[0] = LABEL_RECORD_TYPE;
        blocks[1..6].copy_from_slice(&LABEL_SYNC);
        blocks[6] = LABEL_VERSION;
        blocks[0x28..0x2d].copy_from_slice(b"Music");
        for (offset, value) in [
            (0x48, 0x003D_0002),
            (0x4c, VOLUME_BLOCK_BYTES),
            (0x50, 40),
            (0x54, 1),
            (0x58, 1),
            (0x5c, VOLUME_BLOCK_BYTES),
            (0x64, 1),
            (2048, u32::MAX),
            (2052, u32::MAX),
            (2060, 0x14),
            (2064, 0x14),
        ] {
            blocks[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
        }
        let cooked = top_content::import_cooked_iso(&blocks).unwrap();
        let toc = cooked.toc();
        let index_one = usize::try_from(toc.tracks()[0].index_one).unwrap();
        let raw: Vec<u8> = toc.sectors()[index_one..]
            .iter()
            .flat_map(|sector| sector.raw.iter().copied())
            .collect();
        fs::write(dir.join("data.bin"), &raw).unwrap();
        let mut sheet =
            String::from("FILE \"data.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n");
        if with_audio {
            fs::write(dir.join("audio.bin"), vec![42; 2352 * 75]).unwrap();
            sheet.push_str("FILE \"audio.bin\" BINARY\nTRACK 02 AUDIO\nINDEX 01 00:00:00\n");
        }
        let cue = dir.join("music.cue");
        fs::write(&cue, sheet).unwrap();
        let evidence = top_content::probe_disc_file(&cue, &ImportOptions::new()).unwrap();
        assert_eq!(
            evidence.evidence.identification,
            top_content::DiscIdentification::Identified(top_content::DiscFamily::Tdo),
        );
        let identity = DiscIdentity::from_hex(&crate::games_index::rom_sha1(&raw)).unwrap();
        (cue, identity)
    }

    #[test]
    fn tdo_music_uses_disc_track_numbers_and_the_streamed_redump_identity() {
        let dir = tempfile::tempdir().unwrap();
        let (cue, expected) = tdo_cue(dir.path(), true);
        let media = resolve(cue, None, None, false).unwrap();
        let mut album = load(&media, &ImportOptions::new(), &StreamOptions::default()).unwrap();
        let Album::Disc(disc) = &album else {
            panic!("expected disc album");
        };
        assert_eq!(
            &*disc.tracks,
            &[AudioTrack {
                number: 2,
                sectors: 75
            }]
        );
        assert_eq!(disc.toc.sector(disc.starts[0]).unwrap()[0], 42);
        let mut library = GameList::default();
        let catalogued = top_ui::game_list::DatabaseGame {
            tracks: vec![GameTrack {
                command: 2,
                name: "Fixture Theme".into(),
                duration_secs: None,
            }],
            ..Default::default()
        };
        library.set_database_system(crate::games_index::TDO, [(expected.0, catalogued)].into());
        let (identity, tracks) = track_metadata(
            &library,
            GameId(1),
            Some(DiscIdentity([0xff; 20])),
            &album,
            true,
        );
        assert_eq!(identity, Some(expected));
        let mut view = Soundtrack::default();
        assert!(name_tracks(&mut album, &mut view, tracks, identity, false));
        assert_eq!(view.track_names[0].as_deref(), Some("Fixture Theme"));
    }

    #[test]
    fn tdo_data_only_cue_has_no_music_tracks() {
        let dir = tempfile::tempdir().unwrap();
        let (cue, _) = tdo_cue(dir.path(), false);
        let media = resolve(cue, None, None, false).unwrap();
        assert_eq!(
            load(&media, &ImportOptions::new(), &StreamOptions::default())
                .err()
                .as_deref(),
            Some("This disc has no CD audio tracks."),
        );
    }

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

    fn tracks(count: u8) -> Soundtrack {
        Soundtrack {
            tracks: (1..=count)
                .map(|number| AudioTrack {
                    number,
                    sectors: 75 * 60,
                })
                .collect(),
            ..Soundtrack::default()
        }
    }

    fn silent() -> DesktopAudio {
        DesktopAudio::new(Err("no audio in this test".into()))
    }

    fn command(game: u64, transport: Transport) -> SoundtrackCommand {
        SoundtrackCommand {
            game: GameId(game),
            transport,
        }
    }

    #[test]
    fn arbitration_frees_the_audio_only_for_a_paused_background_game() {
        // Playing in front, the quick menu over it, resumed from the
        // library's Game menu: the game owns the audio.
        assert!(game_owns_audio(false, false));
        assert!(game_owns_audio(false, true));
        assert!(game_owns_audio(true, false));
        // "Back to library", paused (UX-A4): the soundtrack may play.
        assert!(!game_owns_audio(true, true));
        assert_eq!(Gate::of(false, false), Gate::Open);
        assert_eq!(Gate::of(true, false), Gate::Game);
        assert_eq!(Gate::of(false, true), Gate::MusicEditor);
        assert_eq!(Gate::of(true, true), Gate::MusicEditor);
        assert!(Gate::Open.message().is_none());
        assert!(Gate::Game.message().is_some());
        assert!(Gate::MusicEditor.message().is_some());
    }

    #[test]
    fn a_closed_gate_refuses_to_start_and_says_why() {
        let mut audio = silent();
        let master = MasterVolume::default();
        let mut player = Player {
            id: Some(GameId(1)),
            view: tracks(3),
            browse: Some(Browse {
                id: GameId(2),
                loading: None,
                album: None,
                view: tracks(2),
            }),
            ..Player::default()
        };
        for gate in [Gate::Game, Gate::MusicEditor] {
            player.view.message = None;
            player
                .command(
                    command(1, Transport::Play(1)),
                    gate,
                    &mut audio,
                    master,
                    None,
                )
                .unwrap();
            assert_eq!(player.view.message, gate.message());
            assert_eq!(player.view.selected, 0, "{gate:?}");
            player
                .command(
                    command(1, Transport::Toggle),
                    gate,
                    &mut audio,
                    master,
                    None,
                )
                .unwrap();
            assert!(!player.view.playing);
            // A browsed album is not made active either.
            player
                .command(
                    command(2, Transport::Play(0)),
                    gate,
                    &mut audio,
                    master,
                    None,
                )
                .unwrap();
            assert_eq!(player.id, Some(GameId(1)));
            assert_eq!(player.browse.as_ref().unwrap().view.message, gate.message());
        }
        // Settings that start nothing still apply.
        player
            .command(
                command(1, Transport::Repeat),
                Gate::Game,
                &mut audio,
                master,
                None,
            )
            .unwrap();
        assert!(player.view.repeat);
        // Nothing plays, so there is nothing to yield.
        assert!(!player.yield_audio());
    }

    #[test]
    fn yielding_pauses_and_stop_or_close_ends_the_album() {
        crate::sdl_tests::on_sdl_thread(|| {
            let _dummy = top_platform_sdl::init_headless().unwrap();
            let sdl = top_platform_sdl::init().unwrap();
            let mut audio = DesktopAudio::new(Ok(sdl.audio().unwrap()));
            let master = MasterVolume::default();
            let (_dir, album) = disc();
            let mut player = Player {
                id: Some(GameId(1)),
                view: Soundtrack {
                    tracks: album.tracks.clone(),
                    ..Soundtrack::default()
                },
                album: Some(Album::Disc(album)),
                ..Player::default()
            };
            let open = Gate::Open;
            player
                .command(
                    command(1, Transport::Play(0)),
                    open,
                    &mut audio,
                    master,
                    None,
                )
                .unwrap();
            player
                .command(
                    command(1, Transport::Seek(40)),
                    open,
                    &mut audio,
                    master,
                    None,
                )
                .unwrap();
            assert!(player.playing());
            // A game starts, or the music editor opens: the album pauses where
            // it was and stays in the mini bar.
            assert!(player.yield_audio());
            assert!(!player.playing());
            assert!(player.view.paused);
            assert_eq!(player.view.position, 40);
            assert_eq!(player.now_playing().map(|(game, _)| game), Some(GameId(1)));
            // Play resumes there once the gate opens.
            player
                .command(
                    command(1, Transport::Toggle),
                    open,
                    &mut audio,
                    master,
                    None,
                )
                .unwrap();
            assert!(player.playing());
            assert!(!player.view.paused);
            player
                .command(command(1, Transport::Stop), open, &mut audio, master, None)
                .unwrap();
            assert!(!player.playing());
            assert_eq!(player.view.position, 0);
            assert!(player.now_playing().is_none());
            player
                .command(
                    command(1, Transport::Play(1)),
                    open,
                    &mut audio,
                    master,
                    None,
                )
                .unwrap();
            player
                .command(command(1, Transport::Close), open, &mut audio, master, None)
                .unwrap();
            assert!(!player.playing());
            assert!(player.now_playing().is_none());
        });
    }

    #[test]
    fn the_active_album_survives_browsing_and_a_new_play_switches_it() {
        crate::sdl_tests::on_sdl_thread(|| {
            let _dummy = top_platform_sdl::init_headless().unwrap();
            let sdl = top_platform_sdl::init().unwrap();
            let mut audio = DesktopAudio::new(Ok(sdl.audio().unwrap()));
            let master = MasterVolume::default();
            let (_first_dir, first) = disc();
            let (_second_dir, second) = disc();
            let mut player = Player {
                id: Some(GameId(1)),
                view: Soundtrack {
                    tracks: first.tracks.clone(),
                    ..Soundtrack::default()
                },
                album: Some(Album::Disc(first)),
                ..Player::default()
            };
            let open = Gate::Open;
            player
                .command(
                    command(1, Transport::Play(0)),
                    open,
                    &mut audio,
                    master,
                    None,
                )
                .unwrap();
            assert!(player.playing());
            // Selecting another game, or another system with nothing selected,
            // leaves the active album playing.
            assert_eq!(player.select(Some(GameId(2))), Select::Load(GameId(2)));
            player.browse = Some(Browse {
                id: GameId(2),
                loading: None,
                view: Soundtrack {
                    tracks: second.tracks.clone(),
                    ..Soundtrack::default()
                },
                album: Some(Album::Disc(second)),
            });
            assert_eq!(player.select(Some(GameId(2))), Select::Keep);
            assert!(player.playing());
            assert_eq!(player.now_playing().map(|(game, _)| game), Some(GameId(1)));
            // The browsed list is inspected on its own.
            let browsed = player.selected_view(GameId(2)).unwrap();
            assert!(!browsed.playing);
            assert_eq!(browsed.tracks.len(), 2);
            assert!(player.selected_view(GameId(1)).unwrap().playing);
            // Browse commands that start nothing stay with the browsed album.
            player
                .command(command(2, Transport::Next), open, &mut audio, master, None)
                .unwrap();
            assert_eq!(player.selected_view(GameId(2)).unwrap().selected, 1);
            assert_eq!(player.id, Some(GameId(1)));
            assert!(player.playing());
            assert_eq!(player.select(None), Select::Keep);
            assert!(player.browse.is_none());
            assert!(player.playing());
            // Playing a track of another game makes it the active album.
            assert_eq!(player.select(Some(GameId(2))), Select::Load(GameId(2)));
            let (_third_dir, third) = disc();
            player.browse = Some(Browse {
                id: GameId(2),
                loading: None,
                view: Soundtrack {
                    tracks: third.tracks.clone(),
                    ..Soundtrack::default()
                },
                album: Some(Album::Disc(third)),
            });
            player
                .command(
                    command(2, Transport::Play(1)),
                    open,
                    &mut audio,
                    master,
                    None,
                )
                .unwrap();
            assert_eq!(player.id, Some(GameId(2)));
            assert!(player.browse.is_none());
            assert!(player.playing());
            assert_eq!(player.view.selected, 1);
            assert_eq!(player.select(Some(GameId(2))), Select::Keep);
            assert_eq!(player.now_playing().map(|(game, _)| game), Some(GameId(2)));
        });
    }

    #[test]
    fn shuffle_repeat_seek_and_skip_transitions() {
        let mut audio = silent();
        let master = MasterVolume::default();
        let mut player = Player {
            id: Some(GameId(1)),
            view: tracks(5),
            seed: 0x1234_5678,
            ..Player::default()
        };
        let act = |player: &mut Player, transport, audio: &mut DesktopAudio| {
            player
                .command(command(1, transport), Gate::Open, audio, master, None)
                .unwrap();
        };
        // Album order: Next and Previous wrap; the end of the album does not.
        act(&mut player, Transport::Next, &mut audio);
        assert_eq!(player.view.selected, 1);
        act(&mut player, Transport::Previous, &mut audio);
        act(&mut player, Transport::Previous, &mut audio);
        assert_eq!(player.view.selected, 4);
        assert_eq!(player.step(true, false), None);
        // Previous restarts a track past 3 s.
        act(&mut player, Transport::Seek(10 * 75), &mut audio);
        assert_eq!(player.view.position, 10 * 75);
        act(&mut player, Transport::Previous, &mut audio);
        assert_eq!((player.view.selected, player.view.position), (4, 0));
        // Seek is clamped to the track.
        act(&mut player, Transport::Seek(u32::MAX), &mut audio);
        assert_eq!(player.view.position, 75 * 60 - 1);
        // Shuffle: one order of every track, the current one first.
        act(&mut player, Transport::Shuffle, &mut audio);
        assert!(player.view.shuffle);
        assert_eq!(player.order.len(), 5);
        assert_eq!(player.order[0], 4);
        let mut sorted = player.order.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, [0, 1, 2, 3, 4]);
        let order = player.order.clone();
        for expected in &order[1..] {
            act(&mut player, Transport::Next, &mut audio);
            assert_eq!(player.view.selected, *expected);
        }
        assert_eq!(player.step(true, false), None);
        act(&mut player, Transport::Next, &mut audio);
        assert_eq!(player.view.selected, order[0]);
        act(&mut player, Transport::Shuffle, &mut audio);
        assert!(!player.view.shuffle);
        assert!(player.order.is_empty());
        // Repeat toggles.
        act(&mut player, Transport::Repeat, &mut audio);
        assert!(player.view.repeat);
        act(&mut player, Transport::Repeat, &mut audio);
        assert!(!player.view.repeat);
        // Nothing played, so skipping never started a track.
        assert!(!player.view.playing && !player.view.paused);
    }

    #[test]
    fn media_keys_map_to_the_transport() {
        let mut player = Player::default();
        player.media_key(MediaKey::Pause);
        assert_eq!(player.pending, None);
        player.media_key(MediaKey::Play);
        assert_eq!(player.pending.take(), Some(Transport::Toggle));
        player.view.playing = true;
        player.media_key(MediaKey::Play);
        assert_eq!(player.pending, None);
        for (key, transport) in [
            (MediaKey::Pause, Transport::Toggle),
            (MediaKey::PlayPause, Transport::Toggle),
            (MediaKey::Stop, Transport::Stop),
            (MediaKey::Next, Transport::Next),
            (MediaKey::Previous, Transport::Previous),
        ] {
            player.media_key(key);
            assert_eq!(player.pending.take(), Some(transport), "{key:?}");
        }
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
        let (tracks, track_names, track_codes) =
            build_neogeo_track_lists(DiscIdentity([1; 20]), &probed, &names);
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
        crate::sdl_tests::on_sdl_thread(|| {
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
            while player.view.selected == 0 {
                player.pump(&mut audio, master, None).unwrap();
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
                thread::sleep(Duration::from_millis(4));
            }
            assert_eq!(player.view.selected, 1);
            assert!(player.view.playing);
            player
                .act(Transport::Stop, &mut audio, master, None)
                .unwrap();
            assert!(player.playback.is_none());
            assert_eq!(player.view.position, 0);
        });
    }

    fn synthetic_spc_file(title: &str, game: &str, artist: &str, play_secs: u32) -> Vec<u8> {
        let mut raw = vec![0_u8; top_runtime::snes_spc::SPC_MIN_LEN];
        raw[..top_runtime::snes_spc::SPC_MAGIC.len()]
            .copy_from_slice(top_runtime::snes_spc::SPC_MAGIC);
        raw[0x21] = 0x1a;
        raw[0x22] = 0x1a;
        raw[0x23] = 0x1a;
        raw[0x24] = 30;
        raw[0x25..0x27].copy_from_slice(&0x0200_u16.to_le_bytes());
        raw[0x2b] = 0xef;
        let copy = |dst: &mut [u8], text: &str| {
            let bytes = text.as_bytes();
            let n = dst.len().min(bytes.len());
            dst[..n].copy_from_slice(&bytes[..n]);
        };
        copy(&mut raw[0x2e..0x4e], title);
        copy(&mut raw[0x4e..0x6e], game);
        copy(&mut raw[0x9e..0xa9], "12/21/2026");
        copy(&mut raw[0xa9..0xac], &play_secs.to_string());
        copy(&mut raw[0xac..0xb1], "1000");
        copy(&mut raw[0xb1..0xd1], artist);
        raw[0xd2] = b'1';
        // Hand-assembled SPC700 driver at $0200 + looping BRR tone at $0400.
        raw[0x0300..0x0308].copy_from_slice(&[0x8f, 0x4c, 0xf2, 0x8f, 0x01, 0xf3, 0x2f, 0xfe]);
        raw[0x0400..0x0404].copy_from_slice(&[0x00, 0x04, 0x00, 0x04]);
        raw[0x0500..0x0509]
            .copy_from_slice(&[0xb3, 0x77, 0x77, 0x77, 0x77, 0x99, 0x99, 0x99, 0x99]);
        raw[0x10100] = 0x7f; // V0VOLL
        raw[0x10101] = 0x7f; // V0VOLR
        raw[0x10103] = 0x10; // V0PITCHH
        raw[0x10107] = 0x7f; // V0GAIN
        raw[0x1010c] = 0x7f; // MVOLL
        raw[0x1011c] = 0x7f; // MVOLR
        raw[0x1015d] = 0x03; // DIR = $0300
        raw[0x1016c] = 0x20; // FLG = unmuted, echo writes disabled
        raw
    }

    #[test]
    fn spc_album_discovery_and_playback_stop_on_leaving_music_tab() {
        crate::sdl_tests::on_sdl_thread(|| {
            let dir = tempfile::tempdir().unwrap();
            let first = dir.path().join("01_title.spc");
            let second = dir.path().join("02_stage.spc");
            fs::write(
                &first,
                synthetic_spc_file("Title Theme", "Star Quest", "Composer A", 45),
            )
            .unwrap();
            fs::write(
                &second,
                synthetic_spc_file("Stage 1", "Star Quest", "Composer B", 90),
            )
            .unwrap();

            let paths = discover_spc_paths(&second);
            assert_eq!(paths, vec![first, second.clone()]);
            let album = build_spc_album(paths, Some(&second)).unwrap();
            assert_eq!(album.initial_selected, 1);
            assert_eq!(album.tracks.len(), 2);
            assert_eq!(album.track_names[0].as_deref(), Some("Title Theme"));
            assert_eq!(album.track_names[1].as_deref(), Some("Stage 1"));
            assert_eq!(
                album.track_subtitles[0].as_deref(),
                Some("Star Quest · Composer A")
            );
            assert_eq!(album.tracks[0].sectors, (45 + 1) * 75);

            let _dummy = top_platform_sdl::init_headless().unwrap();
            let sdl = top_platform_sdl::init().unwrap();
            let mut audio = DesktopAudio::new(Ok(sdl.audio().unwrap()));
            let master = MasterVolume::default();
            let mut player = Player {
                id: Some(GameId(7)),
                view: Soundtrack {
                    tracks: album.tracks.clone(),
                    track_names: album.track_names.clone(),
                    track_subtitles: album.track_subtitles.clone(),
                    source_label: Some("SPC700".into()),
                    selected: album.initial_selected,
                    seekable: false,
                    ..Soundtrack::default()
                },
                album: Some(Album::Spc(album)),
                ..Player::default()
            };

            player
                .command(
                    command(7, Transport::Play(0)),
                    Gate::Open,
                    &mut audio,
                    master,
                    None,
                )
                .unwrap();
            assert!(player.playing());
            // Toggle pauses while retaining the SPC player state for resume.
            player
                .command(
                    command(7, Transport::Toggle),
                    Gate::Open,
                    &mut audio,
                    master,
                    None,
                )
                .unwrap();
            assert!(!player.playing());
            assert!(player.view.paused);
            assert!(player.paused_spc.is_some());
            // Toggle resumes and Repeat toggles live on the SPC stream.
            player
                .command(
                    command(7, Transport::Toggle),
                    Gate::Open,
                    &mut audio,
                    master,
                    None,
                )
                .unwrap();
            assert!(player.playing());
            player
                .command(
                    command(7, Transport::Repeat),
                    Gate::Open,
                    &mut audio,
                    master,
                    None,
                )
                .unwrap();
            assert!(player.view.repeat);
            // Staying on the same album's Music tab keeps playing; leaving stops cleanly.
            assert!(!player.stop_spc_on_leave(Some(GameId(7))));
            assert!(player.playing());
            assert!(player.stop_spc_on_leave(None));
            assert!(!player.playing());
            assert!(!player.view.paused);
            assert!(player.paused_spc.is_none());
        });
    }

    fn synthetic_nsfe_file() -> Vec<u8> {
        let mut raw = b"NSFE".to_vec();
        let push = |dst: &mut Vec<u8>, id: &[u8; 4], payload: &[u8]| {
            dst.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
            dst.extend_from_slice(id);
            dst.extend_from_slice(payload);
        };
        let mut info = Vec::new();
        info.extend_from_slice(&0x8000u16.to_le_bytes());
        info.extend_from_slice(&0x8000u16.to_le_bytes());
        info.extend_from_slice(&0x8020u16.to_le_bytes());
        info.push(0x00); // NTSC
        info.push(0x01); // VRC6
        info.push(2); // 2 physical songs
        info.push(0);
        push(&mut raw, b"INFO", &info);
        let mut prg = vec![0xea; 0x30];
        let init = [
            0xa9, 0x8f, 0x8d, 0x00, 0x90, 0xa9, 0x78, 0x8d, 0x01, 0x90, 0xa9, 0x80, 0x8d, 0x02,
            0x90, 0x60,
        ];
        prg[..init.len()].copy_from_slice(&init);
        prg[0x20] = 0x60;
        push(&mut raw, b"DATA", &prg);
        push(&mut raw, b"plst", &[1, 0]);
        push(&mut raw, b"tlbl", b"Title\0Castle\0");
        push(&mut raw, b"taut", b"Composer 1\0Composer 2\0");
        push(&mut raw, b"auth", b"Dracula Suite\0Konami\x001989\0Test\0");
        let mut times = Vec::new();
        times.extend_from_slice(&60_000i32.to_le_bytes());
        times.extend_from_slice(&90_000i32.to_le_bytes());
        push(&mut raw, b"time", &times);
        let mut fades = Vec::new();
        fades.extend_from_slice(&2_000i32.to_le_bytes());
        fades.extend_from_slice(&5_000i32.to_le_bytes());
        push(&mut raw, b"fade", &fades);
        push(&mut raw, b"NEND", &[]);
        raw
    }

    #[test]
    fn nsfe_album_discovery_populates_track_names_durations_and_subtitles() {
        let dir = tempfile::tempdir().unwrap();
        let nsfe_path = dir.path().join("dracula.nsfe");
        let rom_path = dir.path().join("dracula.nes");
        fs::write(&nsfe_path, synthetic_nsfe_file()).unwrap();
        fs::write(&rom_path, b"dummy").unwrap();

        assert_eq!(discover_nsf_path(&nsfe_path), Some(nsfe_path.clone()));
        assert_eq!(discover_nsf_path(&rom_path), Some(nsfe_path.clone()));

        let album = build_nsf_album(nsfe_path).unwrap();
        assert_eq!(album.source_label, "NSFe · RP2A03 + VRC6");
        assert_eq!(album.initial_selected, 0);
        assert_eq!(album.tracks.len(), 2);
        // Playlist order is [1, 0]: Castle (90s+5s) first, Title (60s+2s) second.
        assert_eq!(album.track_names[0].as_deref(), Some("Castle"));
        assert_eq!(album.track_names[1].as_deref(), Some("Title"));
        assert_eq!(
            album.track_subtitles[0].as_deref(),
            Some("Dracula Suite · Composer 2")
        );
        assert_eq!(album.tracks[0].sectors, (90 + 5) * 75);
        assert_eq!(album.tracks[1].sectors, (60 + 2) * 75);
    }

    #[test]
    fn nsfe_playback_transport_and_stop_on_leaving_music_tab() {
        crate::sdl_tests::on_sdl_thread(|| {
            let dir = tempfile::tempdir().unwrap();
            let nsfe_path = dir.path().join("dracula.nsfe");
            fs::write(&nsfe_path, synthetic_nsfe_file()).unwrap();
            let album = build_nsf_album(nsfe_path).unwrap();

            let _dummy = top_platform_sdl::init_headless().unwrap();
            let sdl = top_platform_sdl::init().unwrap();
            let mut audio = DesktopAudio::new(Ok(sdl.audio().unwrap()));
            let master = MasterVolume::default();
            let mut player = Player {
                id: Some(GameId(11)),
                view: Soundtrack {
                    tracks: album.tracks.clone(),
                    track_names: album.track_names.clone(),
                    track_subtitles: album.track_subtitles.clone(),
                    source_label: Some(album.source_label.clone()),
                    selected: album.initial_selected,
                    seekable: false,
                    ..Soundtrack::default()
                },
                album: Some(Album::Nsf(album)),
                ..Player::default()
            };

            for transport in [Transport::Play(0), Transport::Toggle] {
                player
                    .command(command(11, transport), Gate::Open, &mut audio, master, None)
                    .unwrap();
            }
            assert!(!player.playing());
            assert!(player.view.paused);
            assert!(player.paused_nsf.is_some());

            for transport in [Transport::Toggle, Transport::Repeat, Transport::Next] {
                player
                    .command(command(11, transport), Gate::Open, &mut audio, master, None)
                    .unwrap();
            }
            assert!(player.view.repeat);
            assert_eq!(player.view.selected, 1);
            assert!(player.playing());
            assert!(!player.stop_spc_on_leave(Some(GameId(11))));
            assert!(player.stop_spc_on_leave(None));
            assert!(!player.playing());
            assert!(player.paused_nsf.is_none());
        });
    }
}
