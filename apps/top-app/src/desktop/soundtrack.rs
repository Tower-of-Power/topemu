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
use top_content::{CddaReader, ImportOptions, StreamOptions};
use top_platform_sdl::CddaStream;
use top_runtime::{MasterVolume, input::InputProvider};
use top_ui::game_list::{AudioTrack, GameId, Soundtrack, Transport};

struct Album {
    toc: Arc<CddaReader>,
    starts: Vec<u32>,
    tracks: Arc<[AudioTrack]>,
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
            return Ok(Album {
                toc: Arc::new(CddaReader::new(toc)),
                starts: tracks.iter().map(|t| t.start_sector).collect(),
                tracks: tracks
                    .iter()
                    .map(|t| AudioTrack {
                        number: t.number,
                        sectors: t.length_sectors,
                    })
                    .collect(),
            });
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
    Ok(Album {
        toc: Arc::new(CddaReader::new(toc)),
        starts,
        tracks: tracks.into(),
    })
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

type Sector = Box<[u8; 2352]>;

struct Playing {
    stream: CddaStream,
    data: Receiver<Result<Sector, String>>,
    submitted: u32,
    volume: (MasterVolume, u8),
}

#[derive(Default)]
pub(super) struct Player {
    id: Option<GameId>,
    loading: Option<Loading>,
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

    fn start(&mut self, audio: &mut DesktopAudio, master: MasterVolume) -> io::Result<()> {
        self.stop();
        let Some(album) = &self.album else {
            return Ok(());
        };
        let index = self.view.selected;
        let begin = album.starts[index];
        let end = begin + album.tracks[index].sectors;
        let position = self.view.position;
        let toc = Arc::clone(&album.toc);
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
        self.view.message = None;
        self.playback = Some(Playing {
            stream,
            data,
            submitted: position,
            volume: (master, self.view.volume),
        });
        Ok(())
    }

    fn stop(&mut self) {
        self.playback = None;
        self.view.playing = false;
    }

    fn act(
        &mut self,
        action: Transport,
        audio: &mut DesktopAudio,
        master: MasterVolume,
    ) -> io::Result<()> {
        if self.view.tracks.is_empty() {
            return Ok(());
        }
        match action {
            Transport::Play(index) if index < self.view.tracks.len() => {
                self.view.selected = index;
                self.view.position = 0;
                self.start(audio, master)?;
            }
            Transport::Play(_) => (),
            Transport::Toggle if self.view.playing => self.stop(),
            Transport::Toggle => self.start(audio, master)?,
            Transport::Stop => {
                self.stop();
                self.view.position = 0;
            }
            Transport::Seek(pos) => {
                self.view.position = pos.min(
                    self.view.tracks[self.view.selected]
                        .sectors
                        .saturating_sub(1),
                );
                if self.view.playing {
                    self.start(audio, master)?;
                }
            }
            Transport::Repeat => self.view.repeat = !self.view.repeat,
            Transport::Volume(value) => self.view.volume = value,
        }
        Ok(())
    }

    fn pump(&mut self, audio: &mut DesktopAudio, master: MasterVolume) -> io::Result<()> {
        let Some(play) = &mut self.playback else {
            return Ok(());
        };
        if play.volume != (master, self.view.volume) {
            play.stream.set_volume(master, self.view.volume)?;
            play.volume = (master, self.view.volume);
        }
        let queued = play.stream.queued_sectors()?;
        let length = self.view.tracks[self.view.selected].sectors;
        self.view.position = play.submitted.saturating_sub(queued);
        if self.view.position == length {
            self.stop();
            self.view.position = 0;
            if !self.view.repeat {
                if self.view.selected + 1 == self.view.tracks.len() {
                    return Ok(());
                }
                self.view.selected += 1;
            }
            return self.start(audio, master);
        }
        for _ in queued..15 {
            if play.submitted == length {
                break;
            }
            match play.data.try_recv() {
                Ok(data) => {
                    let bytes = data.map_err(io::Error::other)?;
                    play.stream.put(&bytes, play.submitted + 1 == length)?;
                    play.submitted += 1;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    return Err(io::Error::other("Audio reader stopped."));
                }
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
                let _ = send.send(album);
            })?;
        Ok(Loading { cancel, result })
    }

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
                        self.soundtrack.loading = Some(worker);
                        self.soundtrack.view.message = Some("Reading audio tracks…".into());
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
        let player = &mut self.soundtrack;
        if let Some(worker) = &player.loading {
            match worker.result.try_recv() {
                Ok(Ok(album)) => {
                    player.view.tracks = album.tracks.clone();
                    player.view.message = None;
                    player.album = Some(album);
                }
                Ok(Err(message)) => player.view.message = Some(message),
                Err(TryRecvError::Disconnected) => {
                    player.view.message = Some("Could not read the track list.".into());
                }
                Err(TryRecvError::Empty) => return false,
            }
            player.loading = None;
        }
        let master = self.config.settings.master_volume;
        let action = command.map_or(Ok(()), |cmd| player.act(cmd, &mut self.audio, master));
        if let Err(error) = action.and_then(|()| player.pump(&mut self.audio, master)) {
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

    fn disc() -> (tempfile::TempDir, Album) {
        let dir = tempfile::tempdir().unwrap();
        let cue = dir.path().join("concert.cue");
        fs::write(&cue, "FILE \"disc.bin\" BINARY\n TRACK 01 MODE1/2352\n INDEX 01 00:00:00\n TRACK 02 AUDIO\n INDEX 00 00:00:10\n INDEX 01 00:00:12\n TRACK 03 AUDIO\n INDEX 01 00:01:12\n").unwrap();
        let mut bytes = vec![0; 2352 * 162];
        bytes[2352 * 12..2352 * 87].fill(42);
        bytes[2352 * 87..].fill(7);
        fs::write(dir.path().join("disc.bin"), bytes).unwrap();
        let album = load(
            &Media::Disc(cue),
            &ImportOptions::new(),
            &StreamOptions::default(),
        )
        .unwrap();
        (dir, album)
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
        let album = load(&media, &ImportOptions::new(), &StreamOptions::default()).unwrap();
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
        let album = load(&cue, &ImportOptions::new(), &StreamOptions::default()).unwrap();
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
            album: Some(album),
            ..Player::default()
        };
        let master = MasterVolume::default();
        for cmd in [Transport::Play(0), Transport::Seek(73), Transport::Toggle] {
            player.act(cmd, &mut audio, master).unwrap();
        }
        assert!(!player.view.playing);
        assert_eq!(player.view.position, 73);
        player.act(Transport::Toggle, &mut audio, master).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while player.view.selected == 0 {
            player.pump(&mut audio, master).unwrap();
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(4));
        }
        assert!(player.view.playing);
        player.act(Transport::Repeat, &mut audio, master).unwrap();
        player.act(Transport::Seek(74), &mut audio, master).unwrap();
        while player.view.position >= 74 {
            player.pump(&mut audio, master).unwrap();
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(4));
        }
        assert_eq!(player.view.selected, 1);
        assert!(player.view.playing);
        player.act(Transport::Stop, &mut audio, master).unwrap();
        assert!(player.playback.is_none());
        assert_eq!(player.view.position, 0);
    }
}
