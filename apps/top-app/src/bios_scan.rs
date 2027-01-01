// SPDX-License-Identifier: MPL-2.0
//! The BIOS page, built away from the window.
//!
//! A BIOS folder can be slow, or be in a cloud folder whose files are not on
//! this disk. A worker therefore reads it in short rounds and sends the page
//! after each one: first what earlier starts remembered, then the files of
//! this disk, and last the files that are only in the cloud. A newer request
//! ends the work of an older one at its next round. A worker that panics or
//! does not start answers too, so that the page never waits for it in vain.
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use top_activity::{Area, Level, step};
use top_i18n::{LocaleSnapshot, t};
use top_runtime::{
    config::Config,
    firmware::{
        identity::{self, Gradual, Limit},
        images,
    },
};
use top_ui::settings::{BiosPage, BiosRow, BiosScan};

use super::{FOLDER, path, set_path, snapshot};
use crate::launch::ngcd;

/// How long one round reads before the page shows what it found.
const ROUND: Duration = Duration::from_millis(250);
/// How often a long scan saves what it read.
const SAVE_INTERVAL: Duration = Duration::from_secs(5);

pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

/// The rows that wait for a file, by key, with the status that says so.
pub(super) type Waiting = Vec<(&'static str, String)>;

/// An answer, by the number of its request. `None`: the work failed.
pub(super) enum Update {
    Page(u64, Option<(BiosPage, Waiting)>),
    Ngcd(u64, Option<ngcd::ProfileStatus>),
}

/// Sends its answer when it is dropped, however the work ends.
pub(super) struct Anyway {
    answer: Option<Update>,
    send: Sender<Update>,
    wake: Wake,
}

impl Drop for Anyway {
    fn drop(&mut self) {
        if let Some(answer) = self.answer.take()
            && self.send.send(answer).is_ok()
        {
            (self.wake)();
        }
    }
}

/// Start a worker. If that fails, the dropped work gives its answer.
fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(error) = thread::Builder::new().name(name.into()).spawn(work) {
        top_activity::report(
            Level::Error,
            Area::Firmware,
            format_args!("{name}: {error}"),
        );
    }
}

pub(super) struct Background {
    wake: Wake,
    /// Where the identities of the files stay between two starts.
    cache: Option<PathBuf>,
    /// The last page asked for. An older one is not wanted any more.
    newest: Arc<AtomicU64>,
    send: Sender<Update>,
    receive: Receiver<Update>,
}

pub(super) struct Job {
    number: u64,
    /// Says that the work failed, until it ends.
    failure: Anyway,
    newest: Arc<AtomicU64>,
    config: Config,
    default_folder: PathBuf,
    locale: LocaleSnapshot,
    cache: Option<PathBuf>,
    send: Sender<Update>,
    wake: Wake,
}

impl Background {
    pub fn new(wake: Wake, cache: Option<PathBuf>) -> Self {
        if let Some(file) = &cache {
            identity::restore_from(file.clone());
        }
        let (send, receive) = mpsc::channel();
        Self {
            wake,
            cache,
            newest: Arc::default(),
            send,
            receive,
        }
    }

    /// Ask for the page, in the language of this thread.
    pub fn scan(&self, config: &Config, default_folder: &Path) {
        let job = self.job(config, default_folder);
        spawn("BIOS scan", move || job.run());
    }

    pub fn answer_anyway(&self, answer: Update) -> Anyway {
        Anyway {
            answer: Some(answer),
            send: self.send.clone(),
            wake: Arc::clone(&self.wake),
        }
    }

    pub fn job(&self, config: &Config, default_folder: &Path) -> Job {
        let number = self.newest.fetch_add(1, Ordering::Relaxed) + 1;
        Job {
            number,
            failure: self.answer_anyway(Update::Page(number, None)),
            newest: Arc::clone(&self.newest),
            config: config.clone(),
            default_folder: default_folder.to_owned(),
            locale: top_i18n::active(),
            cache: self.cache.clone(),
            send: self.send.clone(),
            wake: Arc::clone(&self.wake),
        }
    }

    /// Keep what is known of the files for the next start.
    pub fn save(&self) {
        save(self.cache.as_deref());
    }

    /// Ask what a Neo Geo CD game starts with.
    pub fn ngcd_status(
        &self,
        number: u64,
        config: &Config,
        game: &str,
        directory: &Path,
        save_dir: &Path,
    ) {
        let (config, game) = (config.clone(), game.to_owned());
        let (directory, save_dir) = (directory.to_owned(), save_dir.to_owned());
        let anyway = self.answer_anyway(Update::Ngcd(number, None));
        spawn("Neo Geo CD profile", move || {
            let mut anyway = anyway;
            let status = ngcd::profile_status(&config, &game, &directory, &save_dir);
            anyway.answer = Some(Update::Ngcd(number, Some(status)));
        });
    }

    /// The next answer that is still wanted.
    pub fn poll(&self) -> Option<Update> {
        self.receive.try_iter().find(|update| match update {
            Update::Page(number, _) => *number == self.newest.load(Ordering::Relaxed),
            Update::Ngcd(..) => true,
        })
    }
}

impl Drop for Background {
    fn drop(&mut self) {
        self.newest.fetch_add(1, Ordering::Relaxed);
    }
}

impl Job {
    fn is_wanted(&self) -> bool {
        self.newest.load(Ordering::Relaxed) == self.number
    }

    fn run(mut self) {
        self.check();
        self.failure.answer = None;
    }

    fn check(&self) {
        let _step = step!(Firmware, "Check the BIOS folder");
        let blank = top_i18n::with_locale(&self.locale, || self.blank_rows());
        let mut gradual = Gradual::default();
        let mut limit = Limit::Known;
        let mut saved = Instant::now();
        while self.is_wanted() {
            let page = top_i18n::with_locale(&self.locale, || {
                let mut page =
                    gradual.round(limit, || snapshot(&self.config, &self.default_folder));
                let waiting = if gradual.is_complete() {
                    Waiting::new()
                } else {
                    mark_unread(&mut page, &self.config, &gradual, &blank)
                };
                (page, waiting)
            });
            let complete = gradual.is_complete();
            if complete {
                let folder = path(&self.config, FOLDER).unwrap_or(&self.default_folder);
                // A folder that is away, such as one on a removable disk,
                // keeps what is known of it.
                if self.is_wanted() && fs::read_dir(folder).is_ok() {
                    identity::forget_unused(folder);
                }
            }
            if complete || saved.elapsed() >= SAVE_INTERVAL {
                save(self.cache.as_deref());
                saved = Instant::now();
            }
            let page = Update::Page(self.number, Some(page));
            if self.send.send(page).is_err() {
                return;
            }
            (self.wake)();
            if complete {
                return;
            }
            limit = if gradual.unread().any(|(_, cloud)| !cloud) {
                Limit::Local(ROUND)
            } else {
                Limit::All(ROUND)
            };
        }
    }

    /// The page of a BIOS folder without files. A row that says the same may
    /// only be waiting for a file.
    fn blank_rows(&self) -> Vec<BiosRow> {
        let mut config = self.config.clone();
        let nowhere = self.default_folder.join("no such folder");
        set_path(&mut config, FOLDER, Some(&nowhere.to_string_lossy()));
        Gradual::default()
            .round(Limit::Known, || snapshot(&config, &nowhere))
            .rows
    }
}

/// The next start reads every file again if this fails, and no more.
fn save(cache: Option<&Path>) {
    if let Some(file) = cache
        && let Some(bytes) = identity::export()
        && file
            .parent()
            .is_none_or(|folder| fs::create_dir_all(folder).is_ok())
    {
        let _ = top_runtime::atomic_replace(file, &bytes);
    }
}

/// Say which rows wait for a file that was not read yet.
fn mark_unread(
    page: &mut BiosPage,
    config: &Config,
    gradual: &Gradual,
    blank: &[BiosRow],
) -> Waiting {
    let mut waiting = Waiting::new();
    for row in &mut page.rows {
        let chosen = path(config, row.key);
        let waits = gradual
            .unread()
            .find(|(file, _)| chosen.is_some_and(|chosen| chosen.starts_with(file)));
        let found_nothing = || {
            row.warning
                || blank
                    .iter()
                    .any(|blank| blank.key == row.key && blank.status == row.status)
        };
        row.status = match waits {
            Some((file, true)) => {
                t!("settings-bios-row-cloud", file = images::label(file))
            }
            Some((_, false)) => t!("settings-bios-row-checking"),
            None if !row.overridden && found_nothing() => t!("settings-bios-row-checking"),
            None => continue,
        };
        row.warning = false;
        waiting.push((row.key, row.status.clone()));
    }
    page.scan = Some(BiosScan {
        read: gradual.files_read(),
        left: gradual.unread().count(),
        cloud: gradual
            .unread()
            .filter(|(_, cloud)| *cloud)
            .map(|(file, _)| images::label(file))
            .collect(),
    });
    waiting
}
