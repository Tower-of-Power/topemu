// SPDX-License-Identifier: MPL-2.0
//! What the desktop reads once its window shows something.
//!
//! The window opens before any file of the player is read, apart from the
//! settings. Those files can be on a slow disk, or only in a cloud folder,
//! where reading one means to download it first. So the first frame shows an
//! empty library that says it is being read, and the rest arrives from
//! worker threads: the BIOS page, the saved library with its favourites and
//! dates, the list of diagnostic logs, the libretro cores and the font pack.
//!
//! [`Desktop::in_background`] does the work of one such read. A newer request
//! with the same name makes the answer of an older one unwanted. Every read
//! answers, also one whose thread panics or does not start, so that nothing
//! waits for it in vain.
use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
};

use top_activity::step;
use top_ui::settings::DataFolder;

use super::{
    Desktop, fonts,
    library_meta::{self, LibraryMeta},
};
use crate::launch::libretro as launch_libretro;

/// The names of the reads, as the console shows them.
const LIBRARY: &str = "Read the saved library";
const FAVOURITES: &str = "Read the favourites and dates";
pub(super) const LIBRETRO: &str = "Look for libretro cores";
pub(super) const LOGS: &str = "List the diagnostic logs";
const FONT_PACK: &str = "Read the font pack";
const OLD_CACHE: &str = "Move the cache out of the data folder";

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Puts the result of a read in the desktop.
type Apply<I> = Box<dyn FnOnce(&mut Desktop<I>) + Send>;

struct Answer<I> {
    name: &'static str,
    number: u64,
    apply: Apply<I>,
}

/// A read whose answer is sent when this is dropped: without a result if the
/// thread panicked or did not start.
struct Pending<I, T, A>
where
    I: 'static,
    T: Send + 'static,
    A: FnOnce(&mut Desktop<I>, Option<T>) + Send + 'static,
{
    name: &'static str,
    number: u64,
    result: Option<T>,
    apply: Option<A>,
    send: mpsc::Sender<Answer<I>>,
    wake: Wake,
}

impl<I, T, A> Pending<I, T, A>
where
    I: 'static,
    T: Send + 'static,
    A: FnOnce(&mut Desktop<I>, Option<T>) + Send + 'static,
{
    fn run(mut self, work: impl FnOnce() -> T) {
        self.result = Some(work());
    }
}

impl<I, T, A> Drop for Pending<I, T, A>
where
    I: 'static,
    T: Send + 'static,
    A: FnOnce(&mut Desktop<I>, Option<T>) + Send + 'static,
{
    fn drop(&mut self) {
        let (result, Some(apply)) = (self.result.take(), self.apply.take()) else {
            return;
        };
        let answer = Answer {
            name: self.name,
            number: self.number,
            apply: Box::new(move |desktop: &mut Desktop<I>| apply(desktop, result)),
        };
        if self.send.send(answer).is_ok() {
            (self.wake)();
        }
    }
}

type Work = Box<dyn FnOnce() + Send>;

fn spawn(name: &'static str, work: Work) -> io::Result<()> {
    thread::Builder::new()
        .name(name.into())
        .spawn(work)
        .map(drop)
}

pub(super) struct Reads<I> {
    started: bool,
    /// Starts a thread. It drops the work if it cannot.
    spawn: fn(&'static str, Work) -> io::Result<()>,
    /// Wakes the event loop for an answer. Without one, as in most tests,
    /// the work is done in place.
    wake: Option<Wake>,
    /// Where the identities of the firmware files stay between two starts.
    pub identities: Option<PathBuf>,
    /// The system has no face for the script of the interface.
    pub wants_font_pack: bool,
    newest: HashMap<&'static str, u64>,
    send: mpsc::Sender<Answer<I>>,
    receive: mpsc::Receiver<Answer<I>>,
}

impl<I> Default for Reads<I> {
    fn default() -> Self {
        let (send, receive) = mpsc::channel();
        Self {
            started: false,
            spawn,
            wake: None,
            identities: None,
            wants_font_pack: false,
            newest: HashMap::new(),
            send,
            receive,
        }
    }
}

impl<I> Reads<I> {
    /// An answer that is still to come under this name is not wanted.
    pub fn supersede(&mut self, name: &'static str) -> u64 {
        let number = self.newest.entry(name).or_default();
        *number += 1;
        *number
    }

    fn next(&self) -> Option<Answer<I>> {
        self.receive
            .try_iter()
            .find(|answer| self.is_wanted(answer))
    }

    /// The answer under this name, if it is there. Those of the other reads
    /// are lost: this is for the end of the program.
    fn last(&self, name: &str) -> Option<Answer<I>> {
        self.receive
            .try_iter()
            .find(|answer| answer.name == name && self.is_wanted(answer))
    }

    fn is_wanted(&self, answer: &Answer<I>) -> bool {
        self.newest.get(answer.name) == Some(&answer.number)
    }
}

impl<I: super::input::InputProvider + Clone + 'static> Desktop<I> {
    /// Start every read that the first frame did not wait for. Only the first
    /// call does something.
    pub(super) fn read_after_first_frame(&mut self) {
        if std::mem::replace(&mut self.reads.started, true) {
            return;
        }
        self.reads.wake.clone_from(&self.frame_wake);
        // First, so a dialog about the library is the one that stays.
        self.read_favourites();
        self.read_library();
        self.read_bios_folder();
        self.read_libretro_cores();
        self.load_report_logs();
        self.read_font_pack();
    }

    /// Do `work` on a worker thread, then `apply` its result on this one.
    /// There is none if the work failed, which is reported already.
    pub(super) fn in_background<T: Send + 'static>(
        &mut self,
        name: &'static str,
        work: impl FnOnce() -> T + Send + 'static,
        apply: impl FnOnce(&mut Self, Option<T>) + Send + 'static,
    ) {
        let number = self.reads.supersede(name);
        let work = move || {
            let _step = step!(Files, "{name}");
            work()
        };
        let Some(wake) = self.reads.wake.clone() else {
            let result = work();
            apply(self, Some(result));
            return;
        };
        let pending = Pending {
            name,
            number,
            result: None,
            apply: Some(move |desktop: &mut Self, result: Option<T>| {
                if result.is_none() {
                    desktop.report(format_args!("This step did not finish: {name}."));
                }
                apply(desktop, result);
            }),
            send: self.reads.send.clone(),
            wake,
        };
        let started = (self.reads.spawn)(name, Box::new(move || pending.run(work)));
        if let Err(error) = started {
            // The dropped work has answered.
            self.diagnostic(format_args!("{name}: {error}"));
        }
    }

    /// Take what the workers read. Returns whether anything changed.
    pub(super) fn poll_reads(&mut self) -> bool {
        let mut changed = false;
        while let Some(answer) = self.reads.next() {
            (answer.apply)(self);
            changed = true;
        }
        changed
    }

    fn read_bios_folder(&mut self) {
        let wake = self.reads.wake.clone();
        let identities = self.reads.identities.clone();
        let () = top_i18n::with_locale(self.bridge.locale(), || match wake {
            Some(wake) => self.bios.start(&self.config.settings, wake, identities),
            None => self
                .bios
                .refresh(&self.config.settings, self.folders.default_bios()),
        });
    }

    fn read_libretro_cores(&mut self) {
        let (folders, config) = (self.folders.clone(), self.config.settings.clone());
        self.in_background(
            LIBRETRO,
            move || launch_libretro::scan_catalog(&folders, &config),
            |app, catalog| {
                if let Some(catalog) = catalog {
                    app.libretro.catalog = catalog;
                }
            },
        );
    }

    fn read_font_pack(&mut self) {
        if !self.reads.wants_font_pack {
            return;
        }
        let tag = self.bridge.locale().locale().tag();
        let packs = self.font_packs();
        self.in_background(
            FONT_PACK,
            move || {
                let packs = fonts::PackCache::new(packs, &fonts::Offline);
                let (faces, problem) = fonts::cjk_fallbacks(tag, &packs);
                (tag, faces, problem.map(|problem| problem.to_string()))
            },
            |app, pack| {
                let Some((tag, faces, problem)) = pack else {
                    return;
                };
                // The language may have changed since.
                if app.bridge.locale().locale().tag() == tag {
                    app.bridge.set_font_fallbacks(faces);
                }
                if let Some(problem) = problem {
                    app.diagnostic(format_args!("CJK font pack: {problem}"));
                }
            },
        );
    }

    /// Read the saved library. If that fails, its folders are scanned. The
    /// cache of an earlier version is moved on the way, first the part that
    /// has the library.
    pub(super) fn read_library(&mut self) {
        self.library_waits.get_or_insert_default();
        let cache = self.library_cache_path();
        let roots = self.config.settings.content_paths.clone();
        let folders = self.folders.clone();
        self.in_background(
            LIBRARY,
            move || {
                let moved = folders.old_cache().map_or(Ok(()), |old| old.move_library());
                let saved = crate::library::Saved::read(folders.where_cached(&cache), &roots);
                (saved.saved_at(cache), moved)
            },
            |app, read| {
                let (saved, moved) = read.unwrap_or_else(|| {
                    let nothing = crate::library::Saved::nothing(app.library_cache_path());
                    (nothing, Ok(()))
                });
                app.old_cache_moved(moved);
                app.restore_library(saved);
                app.move_old_cache();
            },
        );
    }

    fn move_old_cache(&mut self) {
        if let Some(old) = self.folders.old_cache() {
            self.in_background(
                OLD_CACHE,
                move || old.move_all(),
                |app, moved| app.old_cache_moved(moved.unwrap_or(Ok(()))),
            );
        }
    }

    /// The library is read from its old place then, and the rest is made
    /// again. The next start tries once more.
    fn old_cache_moved(&self, moved: io::Result<()>) {
        if let Err(error) = moved {
            self.diagnostic(format_args!("{OLD_CACHE}: {error}"));
        }
    }

    fn favourites_path(&self) -> PathBuf {
        self.folders
            .path(DataFolder::Root, &self.config.settings)
            .join(library_meta::FILE)
    }

    /// Read the favourites and dates of the games. It is a small file, so it
    /// does not wait for the saved library.
    pub(super) fn read_favourites(&mut self) {
        let path = self.favourites_path();
        self.in_background(
            FAVOURITES,
            move || LibraryMeta::load(path),
            |app, loaded| {
                let Some((meta, problem)) = loaded else {
                    app.library_meta.give_up();
                    return;
                };
                app.library_meta.adopt(meta);
                if let Some(error) = problem {
                    let message =
                        format!("Could not read the library's favourites and dates. {error}");
                    app.diagnostic(format_args!("{message}"));
                    app.report(message);
                }
                app.publish_library();
            },
        );
    }

    /// The program ends. Add what the player did before the favourites and
    /// dates were read to their file, if that needs no download and the file
    /// can be read.
    pub(super) fn keep_early_records(&mut self) {
        if !self.library_meta.has_early_records() {
            return;
        }
        if let Some(answer) = self.reads.last(FAVOURITES) {
            (answer.apply)(self);
            return;
        }
        match LibraryMeta::load_here(self.favourites_path()) {
            Ok(loaded) => self.library_meta.adopt(loaded),
            Err(error) => self.diagnostic(format_args!(
                "The favourites and dates of this session are not saved. {error}"
            )),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{
        fs,
        path::Path,
        sync::mpsc,
        time::{Duration, UNIX_EPOCH},
    };

    use top_content::{Locator, Source};
    use top_gfx_sdl::SdlBackend;
    use top_platform_sdl::SdlInput;
    use top_runtime::{
        config::ConfigFile,
        firmware::identity::{Watch, replace_cloud_test},
    };

    use super::*;
    use crate::{folders::Folders, library::tests::mixed_library};

    const CLOUD_FILE: &str = "only in the cloud.bin";
    pub(crate) const CLOUD_FOLDER: &str = "only in the cloud";

    /// The tests of this process share one answer.
    pub(crate) fn use_test_cloud() {
        replace_cloud_test(|path, _| {
            path.ends_with(CLOUD_FILE)
                || path
                    .parent()
                    .is_some_and(|folder| folder.ends_with(CLOUD_FOLDER))
        });
    }

    /// A desktop as the program has it before its first frame.
    fn assembled(root: &Path) -> Desktop {
        let mut config = ConfigFile::open(root.join("config.toml")).unwrap();
        config
            .settings
            .library_view
            .entry("online_database")
            .or_insert(false.into());
        Desktop::assemble(
            config,
            Folders::legacy(root.to_owned()),
            SdlBackend::default(),
            Err("no audio in tests".into()),
            SdlInput::default(),
        )
    }

    fn draw(app: &mut Desktop) {
        let input = top_ui::UiInput {
            time: 0.,
            size: [1152, 720],
            scale: 1.,
            focused: true,
        };
        let (mut frame, _, _) = app.layout(input, false, Vec::new());
        frame.textures.clear();
    }

    #[test]
    fn the_first_frame_opens_no_firmware_file() {
        use_test_cloud();
        let root = tempfile::tempdir().unwrap();
        let mut app = assembled(root.path());
        let folder = app.folders.default_bios();
        fs::create_dir_all(&folder).unwrap();
        // The size of a Mega CD BIOS, so that only its digest can tell.
        let here = folder.join("here.bin");
        let cloud = folder.join(CLOUD_FILE);
        for (file, fill) in [(&here, 1), (&cloud, 2)] {
            fs::write(file, vec![fill; 0x2_0000]).unwrap();
            // What is known of a file this new is not saved.
            fs::File::options()
                .write(true)
                .open(file)
                .unwrap()
                .set_modified(UNIX_EPOCH + Duration::from_secs(1_000_000_000))
                .unwrap();
        }
        let watch = Watch::new(&folder);

        draw(&mut app);
        assert!(watch.take().is_empty());
        assert!(app.bios.page.scan.is_some(), "the page says it is checking");
        assert!(app.library_waits.is_some(), "the saved library is not read");

        // A worker waits until its wake is taken, so that no page of the scan
        // is replaced by the last one before this thread sees it.
        let (woken, wakes) = mpsc::sync_channel(0);
        app.frame_wake = Some(Arc::new(move || {
            let _ = woken.send(());
        }));
        app.reads.identities = Some(root.path().join("machine/firmware.json"));
        app.read_after_first_frame();
        let mut named_the_cloud_file = false;
        while app.bios.page.scan.is_some() || app.library_waits.is_some() {
            wakes
                .recv_timeout(Duration::from_mins(1))
                .expect("a worker stopped before its answer");
            app.poll_choices();
            named_the_cloud_file |= app
                .bios
                .page
                .scan
                .as_ref()
                .is_some_and(|scan| scan.cloud.iter().any(|name| name.ends_with(CLOUD_FILE)));
            draw(&mut app);
        }
        assert_eq!(watch.take(), [here, cloud], "the cloud is read last");
        assert!(named_the_cloud_file);
        assert!(root.path().join("machine/firmware.json").is_file());
    }

    #[test]
    fn a_scan_asked_for_before_the_saved_library_is_read_waits_for_it() {
        let root = tempfile::tempdir().unwrap();
        let mut app = assembled(root.path());
        let roms = root.path().join("roms");
        let games = mixed_library(&roms);
        app.add_folders(vec![roms.clone()]);
        assert!(!app.library.scanning());
        assert!(app.library_waits.is_some());
        draw(&mut app);

        app.read_after_first_frame();
        assert!(app.library.scanning());
        while app.library.scanning() {
            app.poll_choices();
            thread::yield_now();
        }
        assert!(app.library.covered(&roms));
        let listed = app.library.listed();
        assert!(
            games
                .iter()
                .all(|path| listed.iter().any(|(_, game)| game.source.path == *path))
        );
    }

    #[test]
    fn a_library_saved_in_the_data_folder_is_listed_from_the_machine_folder() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("data");
        let machine = scratch.path().join("machine");
        let roms = scratch.path().join("roms");
        let games = mixed_library(&roms);
        let mut app = assembled(&root);
        app.add_folders(vec![roms.clone()]);
        app.read_after_first_frame();
        while app.library.scanning() {
            app.poll_choices();
            thread::yield_now();
        }
        drop(app);
        let old = root.join("Cache");
        assert!(old.join("library.json").is_file());

        let start = || {
            let mut app = assembled(&root);
            app.folders = app.folders.clone().with_cache(Some(machine.clone()));
            app.config.settings.add_content_path(roms.clone());
            app.read_after_first_frame();
            // Listed as it was saved, with no scan.
            assert!(app.library.covered(&roms) && !app.library.scanning());
            let listed = app.library.listed();
            assert!(
                games
                    .iter()
                    .all(|path| listed.iter().any(|(_, game)| game.source.path == *path))
            );
        };
        // Nothing can be moved into a file.
        fs::write(&machine, "in the way").unwrap();
        start();
        assert!(old.join("library.json").is_file());
        fs::remove_file(&machine).unwrap();
        start();
        assert!(machine.join("library.json").is_file());
        assert!(!old.exists());
    }

    #[test]
    fn a_saved_library_without_dates_dates_its_games_by_their_files() {
        let root = tempfile::tempdir().unwrap();
        let roms = root.path().join("roms");
        let games = mixed_library(&roms);
        let written = Duration::from_secs(1_000_000_000);
        for game in &games {
            let file = fs::File::options().write(true).open(game).unwrap();
            file.set_modified(UNIX_EPOCH + written).unwrap();
        }
        let mut app = assembled(root.path());
        app.add_folders(vec![roms.clone()]);
        app.read_after_first_frame();
        while app.library.scanning() {
            app.poll_choices();
            thread::yield_now();
        }
        drop(app);
        let dates = root.path().join(library_meta::FILE);
        if dates.exists() {
            fs::remove_file(&dates).unwrap();
        }

        let mut app = assembled(root.path());
        app.config.settings.add_content_path(roms.clone());
        app.read_after_first_frame();
        assert!(app.library.covered(&roms) && !app.library.scanning());
        for game in games {
            let locator = Locator::from(Source::file(game));
            let record = app.library_meta.observe(&locator, library_meta::now());
            assert_eq!(record.added, Some(1_000_000_000));
        }
    }

    #[test]
    fn a_newer_read_makes_the_older_answer_unwanted() {
        let root = tempfile::tempdir().unwrap();
        let mut app = assembled(root.path());
        app.reads.wake = Some(Arc::new(|| {}));
        let (release, held) = mpsc::channel::<()>();
        app.in_background(
            LIBRETRO,
            move || held.recv_timeout(Duration::from_mins(1)).is_ok(),
            |app, _| app.libretro.last_error = Some("the older answer".into()),
        );
        app.reads.supersede(LIBRETRO);
        release.send(()).unwrap();
        let answer = app
            .reads
            .receive
            .recv_timeout(Duration::from_mins(1))
            .unwrap();
        app.reads.send.send(answer).ok().unwrap();
        assert!(!app.poll_reads());
        assert!(app.libretro.last_error.is_none());
    }

    #[test]
    fn a_read_that_panics_answers_that_it_failed() {
        let root = tempfile::tempdir().unwrap();
        let mut app = assembled(root.path());
        let (woken, wakes) = mpsc::channel();
        let woken = std::sync::Mutex::new(woken);
        app.reads.wake = Some(Arc::new(move || {
            let _ = woken.lock().unwrap().send(());
        }));
        let missing = root.path().join("missing");
        app.in_background(
            LIBRETRO,
            move || assert!(missing.exists(), "this test wants a panic"),
            |app, result: Option<()>| app.libretro.last_error = Some(format!("{result:?}")),
        );
        wakes.recv_timeout(Duration::from_mins(1)).unwrap();
        assert!(app.poll_reads());
        assert_eq!(app.libretro.last_error.as_deref(), Some("None"));
    }

    #[test]
    fn a_library_that_cannot_be_read_is_scanned_and_its_favourites_stay() {
        let root = tempfile::tempdir().unwrap();
        let mut app = assembled(root.path());
        let roms = root.path().join("roms");
        let games = mixed_library(&roms);
        app.add_folders(vec![roms.clone()]);
        let file = app.favourites_path();
        let before = favourites(&file, "an older one.md");

        app.frame_wake = Some(Arc::new(|| {}));
        app.reads.spawn = |_, _| Err(io::Error::other("this test starts no thread"));
        app.read_after_first_frame();
        app.poll_choices();
        assert!(app.library_waits.is_none() && !app.library_meta.is_waiting());
        assert!(app.library.scanning(), "the folder that waited");
        while app.library.scanning() {
            app.poll_choices();
            thread::yield_now();
        }
        assert!(app.library.covered(&roms));
        assert!(!app.library.listed().is_empty());

        app.library_meta
            .toggle_favourite(&Source::file(&games[0]).into());
        app.keep_early_records();
        app.library_meta.flush().unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), before);
    }

    /// Write a file with this favourite. Returns its text.
    fn favourites(file: &Path, name: &str) -> String {
        let (mut meta, problem) = LibraryMeta::load(file.to_owned());
        assert!(problem.is_none());
        meta.toggle_favourite(&Source::file(name).into());
        meta.flush().unwrap();
        fs::read_to_string(file).unwrap()
    }

    fn is_favourite(file: &Path, name: &str) -> bool {
        let (mut meta, problem) = LibraryMeta::load(file.to_owned());
        assert!(problem.is_none());
        meta.observe(&Source::file(name).into(), 1).favourite
    }

    #[test]
    fn a_favourite_from_before_the_file_is_read_survives_a_quick_close() {
        let early = Locator::from(Source::file("early.md"));
        for answered in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let mut app = assembled(root.path());
            let file = app.favourites_path();
            favourites(&file, "an older one.md");
            app.library_meta.toggle_favourite(&early);
            app.library_meta.flush().unwrap();
            assert!(!is_favourite(&file, "early.md"));
            if answered {
                let (woken, wakes) = mpsc::channel();
                let woken = std::sync::Mutex::new(woken);
                app.reads.wake = Some(Arc::new(move || {
                    let _ = woken.lock().unwrap().send(());
                }));
                app.read_favourites();
                wakes.recv_timeout(Duration::from_mins(1)).unwrap();
            }

            app.keep_early_records();
            app.library_meta.flush().unwrap();
            assert!(is_favourite(&file, "early.md"));
            assert!(is_favourite(&file, "an older one.md"));
        }
    }

    #[test]
    fn a_quick_close_leaves_a_damaged_or_cloud_only_file_alone() {
        use_test_cloud();
        let scratch = tempfile::tempdir().unwrap();
        for folder in ["here", CLOUD_FOLDER] {
            let root = scratch.path().join(folder);
            fs::create_dir(&root).unwrap();
            let mut app = assembled(&root);
            let file = app.favourites_path();
            let before = if folder == CLOUD_FOLDER {
                favourites(&file, "an older one.md")
            } else {
                fs::write(&file, "[games").unwrap();
                "[games".to_owned()
            };
            app.library_meta
                .toggle_favourite(&Source::file("early.md").into());
            app.keep_early_records();
            app.library_meta.flush().unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), before);
        }
    }
}
