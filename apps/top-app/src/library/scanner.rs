// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use top_activity::{activity, step};
use top_content::{Locator, Source};
use top_ui::game_list::{GameId, System};

use super::{
    FileEntry, FolderScan, Listed, Overrides, ScanOptions, Stamp, Walk, built_in, cache, inspect,
    open, walk,
};
use crate::launch::report::file_name;

type Wake = Arc<dyn Fn() + Send + Sync>;

enum Event {
    Started(PathBuf),
    Progress(Progress),
    File(PathBuf, FileEntry),
    Finished(FolderScan),
    Done,
}

#[derive(Default)]
pub(crate) struct ScanUpdate {
    pub changed: bool,
    pub rows: bool,
    pub finished: bool,
    pub error: Option<io::Error>,
}

struct Progress {
    path: PathBuf,
    number: usize,
    total: usize,
}

struct Job {
    root: PathBuf,
    options: Arc<ScanOptions>,
}

struct Worker {
    roots: HashMap<PathBuf, Arc<AtomicBool>>,
    current: Option<PathBuf>,
    results: Receiver<Event>,
    stop: Arc<AtomicBool>,
    seen: HashSet<PathBuf>,
}

impl Worker {
    fn accepts_current(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|root| self.roots.contains_key(root))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for removed in self.roots.values() {
            removed.store(true, Ordering::Relaxed);
        }
    }
}

type Snapshot = (PathBuf, Arc<cache::Files>, Vec<PathBuf>);

struct Writer {
    send: Option<mpsc::Sender<Snapshot>>,
    join: Option<JoinHandle<()>>,
}

impl Writer {
    fn start() -> io::Result<Self> {
        let (send, receive) = mpsc::channel::<Snapshot>();
        let join = thread::Builder::new()
            .name("library cache".into())
            .spawn(move || {
                for (path, files, folders) in receive {
                    if let Err(error) = cache::write(&path, &files, &folders) {
                        crate::diagnostic_log::stderr!("Library cache {}: {error}", path.display());
                    }
                }
            })?;
        Ok(Self {
            send: Some(send),
            join: Some(join),
        })
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.send.take();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

#[derive(Default)]
pub(crate) struct Scanner {
    running: Option<Worker>,
    queued: Vec<Job>,
    covered: HashSet<PathBuf>,
    checked: HashSet<PathBuf>,
    dirty: bool,
    checkpoint_at: Option<Instant>,
    progress: Option<Progress>,
    files: Arc<cache::Files>,
    cache_path: Option<PathBuf>,
    writer: Option<Writer>,
    wake: Arc<OnceLock<Wake>>,
    #[cfg(test)]
    pause_before: Option<(PathBuf, Receiver<()>)>,
    pub folders: Vec<FolderScan>,
    // Live preferences edited after a worker took its settings snapshot, or
    // before the saved library was adopted.
    edits: HashMap<Source, (Option<Stamp>, Listed, bool)>,
    // IDs survive refreshes and keep Enter attached to the focused game.
    ids: HashMap<Source, GameId>,
    // A cabinet launch of the same ZIP is a second target.
    mvs_ids: HashMap<Source, GameId>,
    // The titles of the build. No scan changes them and no cache holds them.
    built_in: Vec<(GameId, built_in::Entry)>,
}

/// The library as an earlier start saved it.
pub(crate) struct Saved {
    path: PathBuf,
    files: cache::Files,
    completed: Vec<PathBuf>,
}

impl Saved {
    /// A file that is missing or damaged gives an empty library.
    pub(crate) fn read(path: PathBuf, roots: &[PathBuf]) -> Self {
        let (files, completed) = cache::read(&path, roots).unwrap_or_default();
        Self {
            path,
            files,
            completed,
        }
    }

    /// The same library, saved at `path` from now on.
    pub(crate) fn saved_at(self, path: PathBuf) -> Self {
        Self { path, ..self }
    }

    /// An empty library that is saved at `path` from now on.
    pub(crate) fn nothing(path: PathBuf) -> Self {
        Self {
            path,
            files: cache::Files::default(),
            completed: Vec::new(),
        }
    }
}

impl Scanner {
    #[cfg(test)]
    pub(crate) fn load(path: PathBuf, roots: &[PathBuf]) -> Self {
        let mut scanner = Self::default();
        scanner.adopt(Saved::read(path, roots), roots);
        scanner
    }

    /// List what `saved` has under `roots`, which may have changed since it
    /// was read. No scan may have run before. The ids given out stay.
    pub(crate) fn adopt(&mut self, saved: Saved, roots: &[PathBuf]) {
        let Saved {
            path,
            mut files,
            mut completed,
        } = saved;
        completed.retain(|root| roots.contains(root));
        files.retain(|path, _| roots.iter().any(|root| path.starts_with(root)));
        let mut edited = false;
        for (source, (stamp, game, automatic)) in std::mem::take(&mut self.edits) {
            if stamp.is_some()
                && files
                    .get(&source.path)
                    .is_some_and(|file| file.stamp == stamp)
            {
                edited |= put_game(&mut files, &source, game, automatic);
            }
        }
        self.folders = completed
            .iter()
            .cloned()
            .map(|root| FolderScan {
                games: listed_under(&files, &root),
                path: root,
                error: None,
            })
            .collect();
        self.covered = completed.into_iter().collect();
        self.files = Arc::new(files);
        self.cache_path = Some(path);
        if edited {
            self.persist();
        }
    }

    pub(crate) fn relocate(&mut self, path: PathBuf) {
        self.cache_path = Some(path);
        self.persist();
    }

    pub(crate) fn set_wake(&mut self, wake: Wake) {
        let _ = self.wake.set(wake);
    }

    pub(crate) fn covered(&self, root: &Path) -> bool {
        self.covered.contains(root)
    }

    pub(crate) fn saved_path_exists(&self, path: &Path) -> Option<bool> {
        path.ancestors()
            .any(|root| self.covered(root))
            .then(|| self.files.contains_key(path))
    }

    pub(crate) fn uses_saved_row(&self, path: &Path) -> bool {
        !self.checked.contains(path)
    }

    pub(crate) fn cached_stamp(&self, path: &Path) -> Option<Stamp> {
        self.files.get(path)?.stamp
    }

    #[cfg(test)]
    pub(crate) fn pause_before(&mut self, path: PathBuf) -> mpsc::Sender<()> {
        let (resume, wait) = mpsc::channel();
        self.pause_before = Some((path, wait));
        resume
    }

    #[cfg(test)]
    pub(super) fn cached_file(&self, path: &Path) -> Option<Arc<FileEntry>> {
        self.files.get(path).cloned()
    }

    /// List a row no file backs.
    #[cfg(test)]
    pub(crate) fn insert(&mut self, game: Listed) -> GameId {
        let id = self.id_for(&game.source);
        let entry = FileEntry {
            games: vec![game.clone()],
            ..FileEntry::default()
        };
        Arc::make_mut(&mut self.files).insert(game.source.path, Arc::new(entry));
        id
    }

    /// An id that no file and no title of the build has.
    fn next_id(&self) -> GameId {
        GameId((self.ids.len() + self.mvs_ids.len() + self.built_in.len()) as u64 + 1)
    }

    /// List the titles of the build. One that is listed already stays.
    pub(crate) fn add_built_in(&mut self, entries: Vec<built_in::Entry>) {
        for entry in entries {
            if self
                .built_in
                .iter()
                .all(|(_, listed)| listed.id != entry.id)
            {
                self.built_in.push((self.next_id(), entry));
            }
        }
    }

    pub(crate) fn built_in(&self) -> &[(GameId, built_in::Entry)] {
        &self.built_in
    }

    /// A library with files only, for tests that are about files.
    #[cfg(test)]
    pub(crate) fn forget_built_in(&mut self) {
        self.built_in.clear();
    }

    /// The declaration behind a locator of a title of the build.
    pub(crate) fn declared(&self, locator: &Locator) -> Option<&built_in::Entry> {
        let Locator::BuiltIn(id) = locator else {
            return None;
        };
        self.built_in
            .iter()
            .map(|(_, entry)| entry)
            .find(|entry| entry.id == *id)
    }

    pub(crate) fn id_for(&mut self, source: &Source) -> GameId {
        let id = self.next_id();
        *self.ids.entry(source.clone()).or_insert(id)
    }

    #[cfg(test)]
    pub(crate) fn start(&mut self, folders: Vec<PathBuf>) -> io::Result<()> {
        self.start_paired(folders, Overrides::default(), Overrides::default())
    }

    #[cfg(test)]
    pub(crate) fn start_paired(
        &mut self,
        folders: Vec<PathBuf>,
        choices: Overrides,
        systems: Overrides,
    ) -> io::Result<()> {
        self.running = None;
        self.queued.clear();
        self.progress = None;
        self.enqueue(folders, choices, systems)
    }

    pub(crate) fn enqueue(
        &mut self,
        folders: Vec<PathBuf>,
        choices: Overrides,
        systems: Overrides,
    ) -> io::Result<()> {
        if !self.scanning() {
            self.edits.clear();
            self.progress = None;
        }
        let revision = choices.revision(&systems);
        let options = Arc::new(ScanOptions {
            choices,
            systems,
            revision,
        });
        for root in folders {
            if self
                .running
                .as_ref()
                .is_some_and(|worker| worker.roots.contains_key(&root))
                || self.queued.iter().any(|job| job.root == root)
            {
                continue;
            }
            self.queued.push(Job {
                root,
                options: options.clone(),
            });
        }
        self.start_next()
    }

    fn start_next(&mut self) -> io::Result<()> {
        if self.running.is_some() || self.queued.is_empty() {
            return Ok(());
        }
        let (send, results) = mpsc::sync_channel(64);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let wake = self.wake.clone();
        let previous = self.files.clone();
        let offset = self.progress.as_ref().map_or(0, |progress| progress.number);
        let mut roots = HashMap::new();
        let jobs = std::mem::take(&mut self.queued)
            .into_iter()
            .map(|job| {
                let removed = Arc::new(AtomicBool::new(false));
                roots.insert(job.root.clone(), removed.clone());
                (job, removed)
            })
            .collect();

        #[cfg(test)]
        let pause_before = self.pause_before.take();
        thread::Builder::new()
            .name("library scan".into())
            .spawn(move || {
                let publish = |event| {
                    if send.send(event).is_err() {
                        return false;
                    }
                    if let Some(wake) = wake.get() {
                        wake();
                    }
                    true
                };
                scan_batch(jobs, &stopped, offset, publish, |path, removed, options| {
                    #[cfg(test)]
                    if let Some((gate, release)) = &pause_before
                        && path == gate
                    {
                        let _ = release.recv();
                    }
                    let cached = previous.get(path).map(Arc::as_ref);
                    inspect(path, removed, &open, options, cached)
                });
            })?;
        self.running = Some(Worker {
            roots,
            current: None,
            results,
            stop,
            seen: HashSet::new(),
        });
        Ok(())
    }

    pub(crate) fn scanning(&self) -> bool {
        self.running.is_some()
    }

    pub(crate) fn status(&self) -> Option<String> {
        self.running.as_ref()?;
        let Some(progress) = &self.progress else {
            return Some("Scanning folders…".into());
        };
        let name = progress
            .path
            .file_name()
            .unwrap_or(progress.path.as_os_str())
            .to_string_lossy();
        let display = middle_ellipsis(&name);
        Some(format!(
            "Scanning {display} · {} of {}",
            progress.number, progress.total
        ))
    }

    pub(crate) fn poll_updates(&mut self) -> ScanUpdate {
        let mut update = ScanUpdate::default();
        for _ in 0..128 {
            let Some(worker) = &mut self.running else {
                break;
            };
            match worker.results.try_recv() {
                Ok(Event::Started(root)) => {
                    worker.current = Some(root);
                    worker.seen.clear();
                }
                Ok(Event::Progress(progress)) if worker.accepts_current() => {
                    self.progress = Some(progress);
                    update.changed = true;
                }
                Ok(Event::File(path, mut entry)) if worker.accepts_current() => {
                    worker.seen.insert(path.clone());
                    self.checked.insert(path.clone());
                    for game in &mut entry.games {
                        if let Some((stamp, latest, automatic)) = self.edits.get(&game.source)
                            && stamp.is_some()
                            && *stamp == entry.stamp
                        {
                            game.clone_from(latest);
                            entry.automatic_companion = *automatic;
                        }
                    }
                    let previous = self.files.get(&path);
                    if previous.is_none_or(|file| file.as_ref() != &entry) {
                        update.rows |=
                            previous.map_or(&[][..], |file| file.games.as_slice()) != entry.games;
                        Arc::make_mut(&mut self.files).insert(path, Arc::new(entry));
                        self.dirty = true;
                    }
                }
                Ok(Event::Finished(mut summary))
                    if worker.roots.remove(&summary.path).is_some() =>
                {
                    if summary.error.is_none() {
                        let root = &summary.path;
                        let seen = &worker.seen;
                        Arc::make_mut(&mut self.files).retain(|path, entry| {
                            let keep = !path.starts_with(root) || seen.contains(path);
                            update.rows |= !keep && !entry.games.is_empty();
                            keep
                        });
                        self.covered.insert(root.clone());
                    }
                    summary.games = listed_under(&self.files, &summary.path);
                    let folder = file_name(&summary.path);
                    if let Some(error) = &summary.error {
                        activity!(Warn, Library, "{folder}: {error}");
                    }
                    activity!(Info, Library, "{folder}: {} games", summary.games);
                    self.folders.retain(|folder| folder.path != summary.path);
                    self.folders.push(summary);
                    self.dirty = true;
                    update.changed = true;
                }
                Ok(Event::File(..) | Event::Progress(_) | Event::Finished(_)) => {}
                Ok(Event::Done) => self.finish_worker(&mut update),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    update.error = Some(io::Error::other("Library scan stopped unexpectedly."));
                    self.finish_worker(&mut update);
                }
            }
        }
        if self.dirty && self.checkpoint_at.is_none_or(|time| Instant::now() >= time) {
            self.persist();
        }
        update.changed |= update.rows;
        update
    }

    fn finish_worker(&mut self, update: &mut ScanUpdate) {
        self.running = None;
        self.persist();
        if let Err(error) = self.start_next() {
            update.error = Some(error);
        }
        update.changed = true;
        update.finished = !self.scanning();
    }

    #[cfg(test)]
    pub(crate) fn poll(&mut self) -> bool {
        self.poll_updates().finished
    }

    /// The files the library shows, without the titles of
    /// [`Self::built_in`]. A remembered file with no system to be
    /// listed under is not among them.
    pub(crate) fn listed(&mut self) -> Vec<(GameId, &Listed)> {
        let mut next = self.next_id();
        self.files
            .values()
            .flat_map(|file| &file.games)
            .filter(|game| game.is_listed())
            .map(|game| {
                let ids = if game.is_mvs_row() {
                    &mut self.mvs_ids
                } else {
                    &mut self.ids
                };
                let id = ids.get(&game.source).copied().unwrap_or_else(|| {
                    let id = next;
                    next.0 += 1;
                    ids.insert(game.source.clone(), id);
                    id
                });
                (id, game)
            })
            .collect()
    }

    /// Where to get the game of a listed row.
    pub(crate) fn locator_of(&self, id: GameId) -> Option<Locator> {
        self.built_in
            .iter()
            .find(|(listed, _)| *listed == id)
            .map(|(_, entry)| Locator::BuiltIn(entry.id))
            .or_else(|| self.source_of(id).cloned().map(Locator::File))
    }

    /// The file of a listed row, for a command that needs one.
    pub(crate) fn source_of(&self, id: GameId) -> Option<&Source> {
        self.game_of(id).map(|game| &game.source)
    }

    /// Whether the scan settled on one system for this file.
    pub(crate) fn settled(&self, source: &Source) -> bool {
        self.files.get(&source.path).is_some_and(|file| {
            file.games
                .iter()
                .any(|game| game.source == *source && game.settled())
        })
    }

    /// List the files the scan could not settle under the system each last
    /// ran as. A scanned file that had no row gets one.
    pub(crate) fn place(&mut self, ran_as: impl Fn(&Source) -> Option<System>) {
        let mut placed = Vec::new();
        for (path, file) in self.files.iter() {
            if file.games.is_empty() {
                let source = Source::file(path);
                if let Some(system) = ran_as(&source) {
                    placed.push((source, system));
                }
            }
            for game in file.games.iter().filter(|game| !game.settled()) {
                if let Some(system) = ran_as(&game.source)
                    && game.candidate != Some(system)
                {
                    placed.push((game.source.clone(), system));
                }
            }
        }
        if placed.is_empty() {
            return;
        }
        let files = Arc::make_mut(&mut self.files);
        for (source, system) in placed {
            let Some(file) = files.get_mut(&source.path).map(Arc::make_mut) else {
                continue;
            };
            if let Some(row) = file.games.iter_mut().find(|row| row.source == source) {
                row.candidate = Some(system);
            } else {
                let size = file.stamp.map_or(0, |stamp| stamp.size);
                let disc = super::disc_scan_path(&source.path);
                let mut row = super::listed(source, size, None, None);
                row.disc = disc.then_some(super::ListedDisc::Ambiguous);
                row.candidate = Some(system);
                file.games.push(row);
            }
        }
        self.recount();
        self.dirty = true;
    }

    fn recount(&mut self) {
        for folder in &mut self.folders {
            folder.games = listed_under(&self.files, &folder.path);
        }
    }

    /// Neo Geo cartridge games currently in the library, sorted by display title.
    pub(crate) fn neogeo_sources(&self) -> Vec<(String, PathBuf)> {
        let mut items: Vec<(String, PathBuf)> = self
            .files
            .values()
            .flat_map(|file| &file.games)
            .filter(|game| game.family == Some(top_content::Family::NeoGeo))
            .map(|game| (game.title(), game.source.path.clone()))
            .collect();
        items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        items
    }

    /// Disc images that can hold a Mega CD disc: those the scan identified as
    /// one, and those it could not identify. A paired disc needs no console
    /// boot sector, so an unidentified image can be it.
    pub(crate) fn mega_cd_images(&self) -> Vec<PathBuf> {
        use super::ListedDisc;
        self.files
            .iter()
            .filter(|(path, file)| {
                crate::launch::ngcd::disc_extension(path)
                    && file.games.iter().all(|game| {
                        matches!(
                            game.disc,
                            None | Some(
                                ListedDisc::MegaCd | ListedDisc::X32Cd | ListedDisc::Ambiguous
                            )
                        )
                    })
            })
            .map(|(path, _)| path.clone())
            .collect()
    }

    pub(crate) fn game_of(&self, id: GameId) -> Option<&Listed> {
        self.files
            .values()
            .flat_map(|file| &file.games)
            .find(|game| {
                let ids = if game.is_mvs_row() {
                    &self.mvs_ids
                } else {
                    &self.ids
                };
                ids.get(&game.source) == Some(&id)
            })
    }

    /// Remove one file's rows now, as a rescan would once it finds the file
    /// gone (UX-A5: Remove from library). Returns whether it was listed.
    pub(crate) fn forget_file(&mut self, path: &Path) -> bool {
        let removed = Arc::make_mut(&mut self.files).remove(path).is_some();
        if removed {
            self.persist();
        }
        removed
    }

    /// Remove rows immediately. An overlapping folder still owns its rows.
    pub(crate) fn forget(&mut self, folder: &Path, remaining: &[PathBuf]) {
        self.queued.retain(|job| job.root != folder);
        if let Some(worker) = &mut self.running {
            if let Some(removed) = worker.roots.remove(folder) {
                removed.store(true, Ordering::Relaxed);
            }
            if worker.roots.is_empty() {
                self.running = None;
                if let Err(error) = self.start_next() {
                    crate::diagnostic_log::stderr!("Library scan: {error}");
                }
            }
        }
        self.covered.remove(folder);
        Arc::make_mut(&mut self.files).retain(|path, _| {
            !path.starts_with(folder) || remaining.iter().any(|root| path.starts_with(root))
        });
        self.folders.retain(|scanned| scanned.path != folder);
        self.persist();
    }

    pub(crate) fn update_cartridge(
        &mut self,
        source: &Source,
        bytes: &[u8],
        config: &top_runtime::config::Config,
    ) {
        let system = top_runtime::content::CARTRIDGE_SYSTEM;
        let key = crate::game_key(bytes);
        let options = config.game_options.get(&key);
        let choice = options
            .and_then(|options| options.get(system))
            .map(String::as_str);
        let head = &bytes[..bytes.len().min(super::HEAD)];
        let Some(mut game) = super::cartridge(source.clone(), head, bytes.len() as u64, choice)
        else {
            return;
        };
        let automatic = if game.family == Some(top_content::Family::MegaDrive)
            && source.member.is_none()
            && !game.details.xband
        {
            let choice = crate::pairing::saved(config, &key);
            game.details.disc = super::companion_badge(&source.path, choice);
            choice.is_none()
        } else {
            false
        };
        let stamp = Stamp::read(&source.path);
        if self.scanning() || self.cache_path.is_none() {
            self.edits
                .insert(source.clone(), (stamp, game.clone(), automatic));
        }
        if put_game(Arc::make_mut(&mut self.files), source, game, automatic) {
            self.recount();
            self.persist();
        }
    }

    fn persist(&mut self) {
        let Some(path) = self.cache_path.clone() else {
            return;
        };
        if self.writer.is_none() {
            match Writer::start() {
                Ok(writer) => self.writer = Some(writer),
                Err(error) => {
                    crate::diagnostic_log::stderr!("Library cache {}: {error}", path.display());
                    return;
                }
            }
        }
        let mut folders: Vec<_> = self.covered.iter().cloned().collect();
        folders.sort_unstable();
        if let Some(send) = self.writer.as_ref().and_then(|writer| writer.send.as_ref())
            && send.send((path, self.files.clone(), folders)).is_ok()
        {
            self.dirty = false;
            self.checkpoint_at = Some(Instant::now() + Duration::from_secs(2));
        }
    }
}

/// Replace the row of one game. `false` if its file is not listed.
fn put_game(files: &mut cache::Files, source: &Source, game: Listed, automatic: bool) -> bool {
    let Some(file) = files.get_mut(&source.path) else {
        return false;
    };
    let file = Arc::make_mut(file);
    if let Some(row) = file.games.iter_mut().find(|row| row.source == *source) {
        *row = game;
    } else {
        file.games.push(game);
    }
    file.automatic_companion = automatic;
    true
}

impl Drop for Scanner {
    fn drop(&mut self) {
        self.running = None;
        if self.dirty {
            self.persist();
        }
    }
}

/// How many games the library lists from `root`.
fn listed_under(files: &cache::Files, root: &Path) -> usize {
    files
        .iter()
        .filter(|(path, _)| path.starts_with(root))
        .map(|(_, file)| file.listed())
        .sum()
}

struct Planned {
    job: Job,
    removed: Arc<AtomicBool>,
    walk: Walk,
}

fn plan(jobs: Vec<(Job, Arc<AtomicBool>)>, stop: &AtomicBool) -> Option<Vec<Planned>> {
    let mut plans = Vec::new();
    let mut cue_members = HashSet::new();
    for (job, removed) in jobs {
        if removed.load(Ordering::Relaxed) {
            continue;
        }
        let folder = file_name(&job.root);
        let listing = step!(Library, "List the files of the game folder {folder}");
        let mut walk = walk(&job.root, stop)?;
        drop(listing);
        walk.paths.retain(|path| is_candidate(path));
        activity!(
            Info,
            Library,
            "{folder}: {} files may be games",
            walk.paths.len()
        );
        for cue in walk.paths.iter().filter(|path| extension(path, "cue")) {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            // The disc probe follows a linked sheet to the tracks beside the
            // real one.
            let real = linked_target(cue);
            if let Ok(members) = top_content::cue_bin_members(real.as_deref().unwrap_or(cue)) {
                cue_members.extend(members);
            }
        }
        plans.push(Planned { job, removed, walk });
    }
    if !cue_members.is_empty() {
        for plan in &mut plans {
            if let Ok(canonical) = plan.job.root.canonicalize() {
                plan.walk.paths.retain(|path| {
                    !extension(path, "bin")
                        || !path
                            .strip_prefix(&plan.job.root)
                            .is_ok_and(|relative| cue_members.contains(&canonical.join(relative)))
                            && !linked_target(path)
                                .is_some_and(|target| cue_members.contains(&target))
                });
            }
        }
    }
    Some(plans)
}

/// The file a symbolic link leads to; nothing for any other path.
fn linked_target(path: &Path) -> Option<PathBuf> {
    path.is_symlink()
        .then(|| path.canonicalize().ok())
        .flatten()
}

// An unrecognized extension can still hold a cartridge or archive. Skip the
// usual artwork, documentation, patches and separate audio files up front.
fn is_candidate(path: &Path) -> bool {
    ![
        "png", "jpg", "jpeg", "webp", "gif", "bmp", "svg", "avif", "tif", "tiff", "ico", "ppm",
        "jfif", "heic", "txt", "md5", "sha1", "pdf", "nfo", "html", "flac", "wav", "mp3", "ogg",
        "m4a", "aac", "ips", "bps", "ups", "xdelta", "xdelta3", "vcdiff",
    ]
    .iter()
    .any(|ext| extension(path, ext))
}

fn extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
}

fn scan_batch(
    jobs: Vec<(Job, Arc<AtomicBool>)>,
    stop: &AtomicBool,
    offset: usize,
    publish: impl Fn(Event) -> bool,
    mut inspect_file: impl FnMut(&Path, &AtomicBool, &ScanOptions) -> FileEntry,
) {
    let Some(plans) = plan(jobs, stop) else {
        return;
    };
    let mut pending = HashMap::new();
    for path in plans.iter().flat_map(|plan| &plan.walk.paths) {
        *pending.entry(path.clone()).or_insert(0_usize) += 1;
    }
    let mut scanned = HashMap::<PathBuf, FileEntry>::new();
    let mut number = offset;
    for plan in plans {
        let Planned { job, removed, walk } = plan;
        if !publish(Event::Started(job.root.clone())) {
            return;
        }
        let _step = step!(
            Library,
            "Look for games in the folder {}",
            file_name(&job.root)
        );
        for path in walk.paths {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            if removed.load(Ordering::Relaxed) {
                omit(&mut pending, &path);
                continue;
            }
            let entry = if let Some(entry) = scanned.get(&path) {
                entry.clone()
            } else {
                if !publish(Event::Progress(Progress {
                    path: path.clone(),
                    number: number + 1,
                    total: number + pending.len(),
                })) {
                    return;
                }
                let entry = inspect_file(&path, &removed, &job.options);
                if removed.load(Ordering::Relaxed) {
                    omit(&mut pending, &path);
                    continue;
                }
                if pending.remove(&path).is_some_and(|roots| roots > 1) {
                    scanned.insert(path.clone(), entry.clone());
                }
                number += 1;
                top_activity::progress(number as u64, (number + pending.len()) as u64);
                entry
            };
            if !publish(Event::File(path, entry)) {
                return;
            }
        }
        if !publish(Event::Finished(FolderScan {
            path: job.root,
            // Counted when the results are merged.
            games: 0,
            error: walk.error,
        })) {
            return;
        }
    }
    publish(Event::Done);
}

fn omit(pending: &mut HashMap<PathBuf, usize>, path: &Path) {
    if let std::collections::hash_map::Entry::Occupied(mut count) = pending.entry(path.to_owned()) {
        *count.get_mut() -= 1;
        if *count.get() == 0 {
            count.remove();
        }
    }
}

fn middle_ellipsis(name: &str) -> std::borrow::Cow<'_, str> {
    const LIMIT: usize = 40;
    let length = name.chars().count();
    if length <= LIMIT {
        return name.into();
    }
    let head = name.char_indices().nth(24).unwrap().0;
    let tail = name.char_indices().nth(length - (LIMIT - 25)).unwrap().0;
    format!("{}…{}", &name[..head], &name[tail..]).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    pub(super) fn drain(scanner: &mut Scanner) {
        while scanner.scanning() {
            scanner.poll_updates();
            thread::yield_now();
        }
    }

    #[test]
    fn removing_an_active_folder_discards_its_late_results_and_keeps_shared_rows() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path();
        let child = parent.join("child");
        fs::create_dir(&child).unwrap();
        let shared = child.join("First.md");
        let cart = crate::load_error::tests::synthetic_cartridge();
        fs::write(&shared, &cart).unwrap();
        let mut scanner = Scanner::default();
        scanner.start(vec![parent.to_owned()]).unwrap();
        drain(&mut scanner);

        let late = child.join("Late.md");
        fs::write(&late, cart).unwrap();
        let resume = scanner.pause_before(late);
        scanner
            .enqueue(
                vec![child.clone()],
                Overrides::default(),
                Overrides::default(),
            )
            .unwrap();
        while !scanner.status().unwrap().contains("2 of 2") {
            scanner.poll_updates();
            thread::yield_now();
        }

        scanner.forget(&child, &[parent.to_owned()]);
        resume.send(()).unwrap();
        assert!(!scanner.scanning());
        assert_eq!(scanner.listed()[0].1.source.path, shared);
        assert_eq!(scanner.listed().len(), 1);
        scanner.forget(parent, &[]);
        assert!(scanner.listed().is_empty());
    }
}

#[cfg(test)]
mod revision_tests {
    use super::*;
    use std::{collections::BTreeMap, fs};

    #[test]
    fn refresh_reclassifies_unchanged_positive_and_negative_entries_once() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("games");
        fs::create_dir(&root).unwrap();
        let cart = root.join("Previously unknown.md");
        let disc = root.join("Previously misclassified.iso");
        fs::write(&cart, crate::load_error::tests::synthetic_cartridge()).unwrap();
        let mut data = [0; 2048];
        data[..14].copy_from_slice(b"SEGADISCSYSTEM");
        fs::write(&disc, data).unwrap();
        let options = ScanOptions::default();
        let stop = AtomicBool::new(false);
        let mut cartridge = inspect(&cart, &stop, &open, &options, None);
        let mut disc_entry = inspect(&disc, &stop, &open, &options, None);
        cartridge.games.clear();
        disc_entry.games[0].disc = Some(super::super::ListedDisc::Ambiguous);
        disc_entry.games[0].candidate = Some(System::MegaCd);
        for entry in [&mut cartridge, &mut disc_entry] {
            entry.build = "previous-build".into();
        }
        let cache_path = temp.path().join("library.json");
        cache::write(
            &cache_path,
            &BTreeMap::from([
                (cart.clone(), Arc::new(cartridge)),
                (disc.clone(), Arc::new(disc_entry)),
            ]),
            std::slice::from_ref(&root),
        )
        .unwrap();

        let roots = vec![root];
        let mut scan = Scanner::load(cache_path, &roots);
        assert!(scan.covered(&roots[0]));
        assert_eq!(scan.listed().len(), 1);
        assert!(!scan.scanning());
        scan.start(roots.clone()).unwrap();
        super::tests::drain(&mut scan);
        assert_eq!(scan.listed().len(), 2);
        let cart_entry = scan.cached_file(&cart).unwrap();
        let disc_entry = scan.cached_file(&disc).unwrap();
        assert_eq!(cart_entry.build, cache::CLASSIFIER);
        assert_eq!(
            disc_entry.games[0].disc,
            Some(super::super::ListedDisc::MegaCd)
        );

        scan.start(roots).unwrap();
        super::tests::drain(&mut scan);
        assert!(Arc::ptr_eq(&cart_entry, &scan.cached_file(&cart).unwrap()));
        assert!(Arc::ptr_eq(&disc_entry, &scan.cached_file(&disc).unwrap()));
    }

    #[test]
    fn a_system_chosen_before_the_saved_library_is_read_stays() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("games");
        fs::create_dir(&root).unwrap();
        let bytes = crate::load_error::tests::synthetic_cartridge();
        let (kept, changed) = (root.join("kept.md"), root.join("changed.md"));
        let options = ScanOptions::default();
        let stop = AtomicBool::new(false);
        let mut files = BTreeMap::new();
        for path in [&kept, &changed] {
            fs::write(path, &bytes).unwrap();
            let entry = inspect(path, &stop, &open, &options, None);
            assert_eq!(entry.games[0].family, Some(top_content::Family::MegaDrive));
            files.insert(path.clone(), Arc::new(entry));
        }
        let cache_path = temp.path().join("library.json");
        let roots = vec![root];
        cache::write(&cache_path, &files, &roots).unwrap();
        let mut config = top_runtime::config::Config::default();
        config
            .game_options
            .entry(crate::game_key(&bytes))
            .or_default()
            .insert(top_runtime::content::CARTRIDGE_SYSTEM.into(), "sms".into());

        // The saved row of a file that is another one now is for a scan.
        fs::write(&changed, bytes.repeat(2)).unwrap();
        let mut scan = Scanner::default();
        for path in [&kept, &changed] {
            scan.update_cartridge(&Source::file(path), &bytes, &config);
        }
        assert!(scan.listed().is_empty());
        scan.adopt(Saved::read(cache_path.clone(), &roots), &roots);
        let family = |scan: &Scanner, path: &Path| scan.cached_file(path).unwrap().games[0].family;
        for _ in 0..2 {
            assert_eq!(
                family(&scan, &kept),
                Some(top_content::Family::MasterSystem)
            );
            assert_eq!(
                family(&scan, &changed),
                Some(top_content::Family::MegaDrive)
            );
            // And the next start has it too.
            drop(scan);
            scan = Scanner::load(cache_path.clone(), &roots);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_cue_hides_its_linked_tracks() {
        use std::os::unix::fs::symlink;
        let outside = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            outside.path().join("game.cue"),
            "FILE \"track.bin\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
        )
        .unwrap();
        for name in ["track.bin", "other.bin"] {
            fs::write(outside.path().join(name), []).unwrap();
        }
        for name in ["game.cue", "track.bin", "other.bin"] {
            symlink(outside.path().join(name), dir.path().join(name)).unwrap();
        }
        let job = Job {
            root: dir.path().to_owned(),
            options: Arc::new(ScanOptions::default()),
        };
        let jobs = vec![(job, Arc::new(AtomicBool::new(false)))];
        let plans = plan(jobs, &AtomicBool::new(false)).unwrap();
        assert_eq!(
            plans[0].walk.paths,
            [dir.path().join("game.cue"), dir.path().join("other.bin")]
        );
    }

    #[test]
    fn progress_counts_candidates_across_roots_and_skips_cue_bins_and_artwork() {
        use std::{cell::RefCell, ffi::OsStr};
        let temp = tempfile::tempdir().unwrap();
        let a = temp.path().join("a");
        let b = temp.path().join("b");
        fs::create_dir(&a).unwrap();
        fs::create_dir(&b).unwrap();
        for path in [
            a.join("Cover.PNG"),
            a.join("Alpha.md"),
            b.join("track.BIN"),
            b.join("Beta.md"),
            b.join("notes.txt"),
        ] {
            fs::write(path, []).unwrap();
        }
        fs::write(
            b.join("Game.cue"),
            "FILE \"TRACK.BIN\" BINARY\nTRACK 01 MODE1/2352\nINDEX 01 00:00:00\n",
        )
        .unwrap();
        let options = Arc::new(ScanOptions::default());
        let jobs = [a, b]
            .into_iter()
            .map(|root| {
                (
                    Job {
                        root,
                        options: options.clone(),
                    },
                    Arc::new(AtomicBool::new(false)),
                )
            })
            .collect();
        let progress = RefCell::new(Vec::new());
        scan_batch(
            jobs,
            &AtomicBool::new(false),
            0,
            |event| {
                if let Event::Progress(update) = event {
                    progress.borrow_mut().push((
                        update.path.file_name().unwrap().to_owned(),
                        update.number,
                        update.total,
                    ));
                }
                true
            },
            |_, _, _| FileEntry::default(),
        );
        let observed = progress.into_inner();
        assert_eq!(
            observed
                .iter()
                .map(|(name, number, total)| (name.as_os_str(), *number, *total))
                .collect::<Vec<_>>(),
            [
                (OsStr::new("Alpha.md"), 1, 3),
                (OsStr::new("Beta.md"), 2, 3),
                (OsStr::new("Game.cue"), 3, 3),
            ]
        );
    }
}
