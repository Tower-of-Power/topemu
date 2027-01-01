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
//! with the same name makes the answer of an older one unwanted.
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
};

use top_activity::step;
use top_ui::settings::DataFolder;

use super::{Desktop, diagnostics, fonts, library_meta};
use crate::launch::libretro as launch_libretro;

/// The names of the reads, as the console shows them.
const LIBRARY: &str = "Read the saved library";
pub(super) const LIBRETRO: &str = "Look for libretro cores";
pub(super) const LOGS: &str = "List the diagnostic logs";
const FONT_PACK: &str = "Read the font pack";

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Puts the result of a read in the desktop.
type Apply<I> = Box<dyn FnOnce(&mut Desktop<I>) + Send>;

struct Answer<I> {
    name: &'static str,
    number: u64,
    apply: Apply<I>,
}

pub(super) struct Reads<I> {
    started: bool,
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
            .find(|answer| self.newest.get(answer.name) == Some(&answer.number))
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
        self.read_library();
        self.read_bios_folder();
        self.read_libretro_cores();
        self.read_report_logs();
        self.read_font_pack();
    }

    /// Do `work` on a worker thread, then `apply` its result on this one.
    pub(super) fn in_background<T: Send + 'static>(
        &mut self,
        name: &'static str,
        work: impl FnOnce() -> T + Send + 'static,
        apply: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        let number = self.reads.supersede(name);
        let work = move || {
            let _step = step!(Files, "{name}");
            work()
        };
        let Some(wake) = self.reads.wake.clone() else {
            let result = work();
            apply(self, result);
            return;
        };
        let send = self.reads.send.clone();
        let spawned = thread::Builder::new().name(name.into()).spawn(move || {
            let result = work();
            let answer = Answer {
                name,
                number,
                apply: Box::new(move |desktop: &mut Self| apply(desktop, result)),
            };
            if send.send(answer).is_ok() {
                wake();
            }
        });
        if let Err(error) = spawned {
            self.report(format!("Could not start a background read: {error}"));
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
            |app, catalog| app.libretro.catalog = catalog,
        );
    }

    fn read_report_logs(&mut self) {
        if !self.config.settings.save_diagnostic_logs {
            return;
        }
        let (folders, directory) = (self.folders.clone(), self.diagnostic_directory());
        self.in_background(
            LOGS,
            move || diagnostics::SavedLogs::read(&folders, &directory),
            |app, logs| {
                app.take_report_logs(logs);
                app.publish_library();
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
            |app, (tag, faces, problem)| {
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

    /// Read the saved library, with the favourites and dates of its games.
    pub(super) fn read_library(&mut self) {
        self.library_waits.get_or_insert_default();
        let cache = self.library_cache_path();
        let roots = self.config.settings.content_paths.clone();
        let meta = self
            .folders
            .path(DataFolder::Root, &self.config.settings)
            .join(library_meta::FILE);
        self.in_background(
            LIBRARY,
            move || {
                (
                    crate::library::Saved::read(cache, &roots),
                    library_meta::LibraryMeta::load(meta),
                )
            },
            |app, (saved, (meta, problem))| {
                app.library_meta.adopt(meta);
                app.restore_library(saved);
                if let Some(error) = problem {
                    app.report(format_args!(
                        "Could not read the library's favourites and dates. {error}"
                    ));
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::Path, sync::mpsc, time::Duration};

    use top_gfx_sdl::SdlBackend;
    use top_platform_sdl::SdlInput;
    use top_runtime::{
        config::ConfigFile,
        firmware::identity::{Watch, replace_cloud_test},
    };

    use super::*;
    use crate::{folders::Folders, library::tests::mixed_library};

    const CLOUD_FILE: &str = "only in the cloud.bin";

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
        let _ = app.layout(input, false, Vec::new());
    }

    #[test]
    fn the_first_frame_opens_no_firmware_file() {
        replace_cloud_test(|path, _| path.ends_with(CLOUD_FILE));
        let root = tempfile::tempdir().unwrap();
        let mut app = assembled(root.path());
        let folder = app.folders.default_bios();
        fs::create_dir_all(&folder).unwrap();
        // The size of a Mega CD BIOS, so that only its digest can tell.
        let here = folder.join("here.bin");
        let cloud = folder.join(CLOUD_FILE);
        fs::write(&here, vec![1; 0x2_0000]).unwrap();
        fs::write(&cloud, vec![2; 0x2_0000]).unwrap();
        let watch = Watch::new(&folder);

        draw(&mut app);
        assert!(watch.take().is_empty());
        assert!(app.bios.page.scan.is_some(), "the page says it is checking");
        assert!(app.library_waits.is_some(), "the saved library is not read");

        let (woken, wakes) = mpsc::channel();
        let woken = std::sync::Mutex::new(woken);
        app.frame_wake = Some(Arc::new(move || {
            let _ = woken.lock().unwrap().send(());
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
}
