// SPDX-License-Identifier: MPL-2.0
//! Host-owned library enrichment. Layout reports visible IDs, and the desktop
//! event pump applies worker results even while the user is idle.
mod hashes;

use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant},
};

use top_content::Family;
use top_runtime::{attachment::Attachment, config::Config, input::InputProvider};
use top_ui::game_list::{CartridgeHashes, DatabaseGame, GameId};

use super::Desktop;
use crate::{
    folders::{Folders, cache},
    games_index,
};

type Records = HashMap<[u8; 20], DatabaseGame>;
const INDEX_TTL: Duration = Duration::from_secs(3600);

#[derive(Default)]
pub(super) struct LibraryData {
    pub(super) media: super::library_media::Media,
    pub(super) details: super::library_details::Details,
    local: HashMap<GameId, LocalGame>,
    hashes: Option<HashWorker>,
    hash_cache: Arc<Mutex<()>>,
    pub(super) repaint: Option<Arc<dyn Fn() + Send + Sync>>,
    pending: bool,
    indexes: Option<IndexWorker>,
    cache: Option<games_index::Cache>,
    request: Option<IndexRequest>,
    systems: BTreeSet<&'static str>,
}

#[derive(Clone)]
pub(super) struct LocalGame {
    pub hashes: CartridgeHashes,
    pub has_saves: bool,
    pub save_key: Arc<str>,
}

struct IndexRequest {
    dir: PathBuf,
    online: bool,
    systems: BTreeSet<&'static str>,
    until: Instant,
}

struct HashWorker {
    results: Receiver<(GameId, LocalGame)>,
    visible: Arc<Mutex<Vec<GameId>>>,
    stop: Arc<AtomicBool>,
}

struct IndexWorker {
    results: Receiver<(&'static str, Records)>,
    stop: Arc<AtomicBool>,
}

impl Drop for IndexWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl Drop for HashWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl LibraryData {
    pub(super) fn finish_hashes(&mut self) {
        self.hashes = None;
        // Wait for the worker owning the cache to publish its partial index.
        drop(self.hash_cache.lock());
    }

    pub(super) fn check_saves(&mut self) {
        self.pending |= !self.local.is_empty();
    }

    pub(super) fn local(&self, id: GameId) -> Option<LocalGame> {
        self.local.get(&id).cloned()
    }

    fn start_hashes(
        &mut self,
        jobs: Vec<hashes::Job>,
        visible: &[GameId],
        folders: Folders,
        config: Config,
    ) {
        if jobs.is_empty() {
            return;
        }
        let dir = folders.cache(cache::HASHES);
        let (send, results) = mpsc::channel();
        let visible = Arc::new(Mutex::new(visible.to_vec()));
        let priority = visible.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let cancelled = stop.clone();
        let cache = self.hash_cache.clone();
        let repaint = self.repaint.clone();
        if thread::Builder::new()
            .name("library hashes".into())
            .spawn(move || {
                // A new run reads the index after its predecessor has
                // merged its completed work, even if the UI replaced it.
                let Ok(_cache_guard) = cache.lock() else {
                    return;
                };
                hashes::run(
                    jobs,
                    &priority,
                    &cancelled,
                    &dir,
                    &folders,
                    &config,
                    |id, local| {
                        if send.send((id, local)).is_err() {
                            return false;
                        }
                        if let Some(repaint) = &repaint {
                            repaint();
                        }
                        true
                    },
                );
            })
            .is_ok()
        {
            self.hashes = Some(HashWorker {
                results,
                visible,
                stop,
            });
        }
    }

    fn drain_hashes(
        &mut self,
        visible: &[GameId],
        mut apply: impl FnMut(GameId, LocalGame),
    ) -> bool {
        let Some(worker) = &self.hashes else {
            return false;
        };
        if let Ok(mut priority) = worker.visible.try_lock()
            && priority.as_slice() != visible
        {
            priority.clear();
            priority.extend_from_slice(visible);
        }
        let mut changed = false;
        // Bound the publication work per pass. The event pump polls even
        // without input, so it will come back for the remainder.
        for _ in 0..64 {
            match worker.results.try_recv() {
                Ok((id, local)) => {
                    self.local.insert(id, local.clone());
                    apply(id, local);
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.hashes = None;
                    break;
                }
            }
        }
        changed
    }

    fn ensure_indexes(&mut self, dir: PathBuf, online: Arc<AtomicBool>) -> bool {
        if self.systems.is_empty() && self.request.is_none() {
            return false;
        }
        let enabled = online.load(Ordering::Acquire);
        let now = Instant::now();
        if self.request.as_ref().is_some_and(|request| {
            request.dir == dir
                && request.online == enabled
                && request.systems == self.systems
                && now < request.until
        }) {
            return false;
        }

        let root_changed = self
            .request
            .as_ref()
            .is_some_and(|request| request.dir != dir);
        if root_changed {
            self.cache = None;
        }
        self.request = Some(IndexRequest {
            dir: dir.clone(),
            online: enabled,
            systems: self.systems.clone(),
            until: now + INDEX_TTL,
        });
        self.indexes = None;
        if self.systems.is_empty() {
            return root_changed;
        }
        let (send, results) = mpsc::channel();
        let systems = self.systems.clone();
        let repaint = self.repaint.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let cache = self
            .cache
            .get_or_insert_with(|| games_index::Cache::new(dir, online).for_library())
            .clone()
            .cancellable(stop.clone());
        if thread::Builder::new()
            .name("library indexes".into())
            .spawn(move || {
                // Publish stale cached data first so a slow request can't hold it up.
                let cached = cache.clone().offline();
                for client in std::iter::once(&cached).chain(enabled.then_some(&cache)) {
                    for &system in &systems {
                        if send
                            .send((system, games_index::library_records(client, system)))
                            .is_err()
                        {
                            return;
                        }
                        if let Some(repaint) = &repaint {
                            repaint();
                        }
                    }
                }
            })
            .is_ok()
        {
            self.indexes = Some(IndexWorker { results, stop });
        }
        root_changed
    }

    fn drain_indexes(&mut self, mut apply: impl FnMut(&'static str, Records)) -> bool {
        let Some(receiver) = &self.indexes else {
            return false;
        };
        let mut changed = false;
        loop {
            match receiver.results.try_recv() {
                Ok((system, records)) => {
                    apply(system, records);
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.indexes = None;
                    if let Some(request) = &mut self.request {
                        request.until = Instant::now() + INDEX_TTL;
                    }
                    break;
                }
            }
        }
        changed
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn library_scan_finished(&mut self) {
        self.library_data.hashes = None;
        self.library_data.local.clear();
        self.library_data.pending = true;
        self.update_library_systems();
    }

    pub(super) fn update_library_systems(&mut self) {
        self.library_data.systems = self
            .library
            .listed()
            .into_iter()
            .filter_map(
                |(_, game)| match game.resolved_disc(&self.config.settings) {
                    Some(crate::library::ListedDisc::Tdo) => Some(games_index::TDO),
                    Some(crate::library::ListedDisc::PceCd) => Some(games_index::PCE_CD),
                    Some(crate::library::ListedDisc::JaguarCd) => Some(games_index::JAGUAR_CD),
                    _ => game.family.map(Family::database),
                },
            )
            .collect();
        if self.game.as_ref().is_some_and(super::Running::is_tdo) {
            self.library_data.systems.insert(games_index::TDO);
        }
        if self
            .game
            .as_ref()
            .is_some_and(|game| crate::launch::pcecd::game_key(&game.key))
        {
            self.library_data.systems.insert(games_index::PCE_CD);
        }
    }

    pub(super) fn refresh_tdo_title(&mut self) {
        let Some(game) = self
            .game
            .as_mut()
            .filter(|game| game.is_tdo() && !game.no_disc)
        else {
            return;
        };
        let Some(source) = game.locator.file() else {
            return;
        };
        let title = game
            .diagnostic_media
            .content_sha1_bytes()
            .and_then(|sha1| {
                self.shell
                    .library
                    .database_by_system_sha1(games_index::TDO, sha1)
            })
            .and_then(|record| record.title.clone())
            .unwrap_or_else(|| source.title());
        if let Some(disc) = &mut game.cd
            && let Some(label) = disc.reading.titles.first_mut()
        {
            label.clone_from(&title);
        }
        game.title = title;
    }

    pub(super) fn poll_library_data(&mut self) -> bool {
        if std::mem::take(&mut self.library_data.pending) {
            self.library_data.hashes = None;
            let mut jobs: Vec<_> = self
                .library
                .listed()
                .into_iter()
                .filter_map(|(id, game)| {
                    use crate::library::ListedDisc;
                    let disc = match game.resolved_disc(&self.config.settings) {
                        None => None,
                        Some(ListedDisc::Tdo) => Some(hashes::DiscKind::Tdo),
                        Some(ListedDisc::PceCd) => Some(hashes::DiscKind::PceCd),
                        Some(ListedDisc::JaguarCd) => Some(hashes::DiscKind::JaguarCd),
                        Some(_) => return None,
                    };
                    Some(hashes::Job {
                        id,
                        source: game.source.clone(),
                        family: game.family,
                        neogeo_key: game
                            .details
                            .neogeo
                            .as_ref()
                            .map(|set| top_runtime::content_key::neogeo_set(&set.set)),
                        disc,
                        media: hashes::Media::Read,
                    })
                })
                .collect();
            for job in &mut jobs {
                if self.library.uses_saved_row(&job.source.path) {
                    job.media = hashes::Media::Saved(self.library.cached_stamp(&job.source.path));
                }
            }
            self.library_data.start_hashes(
                jobs,
                self.shell.library.visible_games(),
                self.folders.clone(),
                self.config.settings.clone(),
            );
        }
        let cache_dir = self.folders.cache(cache::GAMES);
        let root_changed = self
            .library_data
            .ensure_indexes(cache_dir, self.database_online.clone());
        let library = &mut self.shell.library;
        if root_changed {
            library.set_database(HashMap::new());
        }
        let indexes_changed = self.library_data.drain_indexes(|system, records| {
            library.set_database_system(system, records);
        });
        let visible = if self.library_data.hashes.is_some() {
            library.visible_games().to_vec()
        } else {
            Vec::new()
        };
        let mut paired_hash = false;
        // The rows that show a name from a hash: the game with something
        // attached, and the file that is attached.
        let attached = Attachment::keys(&self.config.settings);
        let hashes_changed = self.library_data.drain_hashes(&visible, |id, local| {
            let settings = &self.config.settings;
            super::names::set_local(library, settings, id, &local);
            paired_hash |= crate::pairing::Mode1::exists(settings, &local.save_key)
                || attached.contains(&*local.save_key);
        });
        if paired_hash {
            self.publish_library();
        }
        if root_changed || indexes_changed {
            self.refresh_tdo_title();
            self.refresh_tdo_index_cheats();
        }
        root_changed || indexes_changed || hashes_changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha1::Digest as _;
    use std::{fs, sync::atomic::AtomicUsize, time::Duration};
    use top_gfx_sdl::SdlBackend;
    use top_platform_sdl::SdlInput;
    use top_runtime::config::ConfigFile;

    fn library_fixture(count: usize) -> (tempfile::TempDir, Desktop, Vec<u8>) {
        let temp = tempfile::tempdir().unwrap();
        let roms = temp.path().join("roms");
        fs::create_dir(&roms).unwrap();
        let rom = crate::load_error::tests::synthetic_cartridge();
        for i in 0..count {
            fs::write(roms.join(format!("Fixture {i:03}.md")), &rom).unwrap();
        }
        let folders = Folders::legacy(temp.path().into());
        let mut config = ConfigFile::open(temp.path().join("config.toml")).unwrap();
        config.settings.add_content_path(roms);
        config
            .settings
            .library_view
            .insert("online_database".into(), false.into());
        let app = Desktop::new(
            config,
            folders,
            SdlBackend::default(),
            Err("no audio in tests".into()),
            SdlInput::default(),
        );
        (temp, app, rom)
    }

    #[test]
    fn library_ui_pass_never_reads_cartridge_payloads() {
        let (_temp, mut app, _) = library_fixture(1);
        app.scan();
        while app.library.scanning() {
            app.poll_choices();
            thread::yield_now();
        }
        let id = app.library.listed()[0].0;
        // The row is ready to paint, but the next event-pump poll has not
        // started the hash worker. Repeated layouts leave it pending.
        let reads = hashes::PAYLOAD_READS.get();
        for time in [0., 1.] {
            let (mut frame, _, _) = app.layout(
                top_ui::UiInput {
                    size: [800, 600],
                    scale: 1.,
                    time,
                    focused: true,
                },
                false,
                Vec::new(),
            );
            frame.textures.clear();
            assert!(app.library_data.pending);
            assert!(app.shell.library.cartridge_hashes(id).is_none());
            assert_eq!(hashes::PAYLOAD_READS.get(), reads);
        }
    }

    /// The records are keyed by the SHA-1 of the stored bytes, whatever the
    /// size: 8,448 is a tape load and 10,495 a cartridge with a tail.
    #[test]
    fn atari_2600_games_get_their_record_title_and_play_picture() {
        let (temp, mut app, _) = library_fixture(0);
        // A scan asked for while the folder is being scanned is dropped, and
        // the one of the start may have passed before the files are there.
        while app.library.scanning() {
            app.poll_choices();
            thread::yield_now();
        }
        let offline = temp.path().join("Cache/games");
        let roms = [4096, 8448, 10_495].map(|size| vec![0xea_u8; size]);
        let keys = roms.each_ref().map(|rom| games_index::rom_sha1(rom));
        games_index::tests::records(&offline, "a2600", &keys);
        for rom in &roms {
            let path = temp.path().join(format!("roms/Fixture {}.a26", rom.len()));
            fs::write(path, rom).unwrap();
        }
        app.scan();
        while app.library.scanning()
            || app.library_data.pending
            || app.library_data.hashes.is_some()
            || app.library_data.indexes.is_some()
        {
            app.poll_choices();
            thread::sleep(Duration::from_millis(1));
        }
        let library = &app.shell.library;
        let listed = app.library.listed();
        assert_eq!(listed.len(), roms.len());
        for (id, _) in listed {
            let record = library.database_game(id).expect("a published record");
            let picture = library.media_game(id).expect("a game with pictures");
            assert_eq!(picture.system, "a2600");
            let sha1 = crate::diagnostic_log::hex(&picture.sha1);
            assert!(keys.contains(&sha1));
            assert_eq!(record.title, Some(format!("Record {sha1}")));
            assert!(record.compatibility.is_some());
            assert!(
                record.media[0].screenshots[0]
                    .url
                    .ends_with(&format!("media/a2600/{sha1}/play.png"))
            );
        }
    }

    #[test]
    fn library_worker_publishes_all_hashes_in_idle_passes() {
        let (temp, mut app, rom) = library_fixture(140);
        let offline = temp.path().join("Cache/games");
        crate::games_index::tests::fixture(&offline, &rom);
        let wakes = Arc::new(AtomicUsize::new(0));
        let signals = wakes.clone();
        app.library_data.repaint = Some(Arc::new(move || {
            signals.fetch_add(1, Ordering::Relaxed);
        }));
        app.scan();
        while app.library.scanning()
            || app.library_data.pending
            || app.library_data.hashes.is_some()
            || app.library_data.indexes.is_some()
        {
            app.poll_choices();
            thread::sleep(Duration::from_millis(1));
        }
        let expected: [u8; 20] = sha1::Sha1::digest(&rom).into();
        assert!(
            wakes.load(Ordering::Relaxed) > 140,
            "hashes and the index wake the shell"
        );
        let listed = app.library.listed();
        assert_eq!(listed.len(), 140);
        for (id, _) in listed {
            let hash = app
                .shell
                .library
                .cartridge_hashes(id)
                .expect("applied in an idle pass");
            assert_eq!(hash.sha1, expected);
            assert!(
                app.shell
                    .library
                    .database_game(id)
                    .is_some_and(|game| !game.hacks.is_empty())
            );
        }
        assert!(
            temp.path()
                .join("Cache/library-hashes/index-v1.json")
                .is_file()
        );
    }
}
