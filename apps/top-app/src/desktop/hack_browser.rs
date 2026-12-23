// SPDX-License-Identifier: MPL-2.0
use super::Desktop;
use crate::{
    games_index::{self, Cache, Hack},
    launch,
};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
};
use top_content::{Source, pce::Options as PceCard};
use top_runtime::{config::Config, content::family_key, input::InputProvider};
use top_ui::{
    Ui,
    game_list::GameId,
    hacks::{self, Action, Picture},
    settings::DataFolder,
};

/// The image choices and library system of a PC Engine card being patched.
type PceKeep = (PceCard, top_content::Family);

enum Job {
    Pictures(usize, u64),
    Play(usize),
}
enum Update {
    List(String, Vec<Hack>),
    Picture(u64, Picture),
    Progress(&'static str),
    /// A patched image, with what a PC Engine card keeps.
    Launch(String, Vec<u8>, Option<PceKeep>),
    Failed(String),
}

pub(super) struct Browser {
    title: String,
    source: Source,
    sha1: String,
    entries: Vec<Hack>,
    requested_hack: Option<String>,
    pub(super) view: hacks::Browser,
    status: String,
    busy: bool,
    revision: Arc<AtomicU64>,
    jobs: mpsc::Sender<Job>,
    results: mpsc::Receiver<Update>,
}

impl Drop for Browser {
    fn drop(&mut self) {
        self.revision.fetch_add(1, Ordering::Relaxed);
    }
}

impl Browser {
    pub fn show(&mut self, ui: &Ui) -> bool {
        let entries = self
            .entries
            .iter()
            .map(|h| hacks::Entry {
                name: &h.name,
                author: &h.author,
                version: &h.version,
                description: &h.description,
                compatible: h.base.sha1 == self.sha1,
                base_title: h.base_title.as_deref().unwrap_or("the original ROM"),
                screenshot_count: h.screenshots.len(),
                crc32: &h.base.crc32,
                sha1: &h.base.sha1,
                size: h.base.size_bytes.get(),
            })
            .collect::<Vec<_>>();
        let job = match self
            .view
            .show(ui, &self.title, &entries, &self.status, self.busy)
        {
            Some(Action::Close) => return true,
            Some(Action::Select(i)) => {
                self.status.clear();
                Job::Pictures(i, self.revision.fetch_add(1, Ordering::Relaxed) + 1)
            }
            Some(Action::Play(i)) => {
                self.status = "Loading patch…".into();
                self.busy = true;
                self.revision.fetch_add(1, Ordering::Relaxed);
                Job::Play(i)
            }
            None => return false,
        };
        if self.jobs.send(job).is_err() {
            self.busy = false;
            self.status = "The database worker stopped. Reopen this window to try again.".into();
        }
        false
    }

    fn receive(&mut self, update: Update) -> Option<(String, Vec<u8>, Option<PceKeep>)> {
        match update {
            Update::List(hash, entries) => {
                self.sha1 = hash;
                self.entries = entries;
                self.busy = false;
                self.status.clear();
                if self.entries.is_empty() {
                    self.status = "No ROM hacks found for this game.".into();
                } else {
                    self.view.selected = self
                        .requested_hack
                        .take()
                        .and_then(|id| self.entries.iter().position(|hack| hack.id == id))
                        .unwrap_or(0);
                    let _ = self.jobs.send(Job::Pictures(self.view.selected, 0));
                }
            }
            Update::Picture(rev, picture) if rev == self.revision.load(Ordering::Relaxed) => {
                self.view.pictures.push(picture);
            }
            Update::Picture(..) => (),
            Update::Progress(message) => self.status = message.into(),
            Update::Failed(e) => {
                self.busy = false;
                self.status = e;
            }
            Update::Launch(title, bytes, card) => return Some((title, bytes, card)),
        }
        None
    }
}

struct Target {
    source: Source,
    memory: Option<Arc<Vec<u8>>>,
    running: Option<(String, top_content::Family)>,
}

fn worker(
    target: &Target,
    config: &Config,
    cache: &Cache,
    jobs: &mpsc::Receiver<Job>,
    results: &mpsc::Sender<Update>,
    revision: &AtomicU64,
) -> io::Result<()> {
    let bytes = match &target.memory {
        Some(bytes) => Arc::clone(bytes),
        None => Arc::new(launch::read(&target.source)?.0),
    };
    let key = crate::game_key(&bytes);
    let family = match &target.running {
        Some((running_key, family)) if running_key == &key => *family,
        Some(_) => {
            return Err(io::Error::other(
                "The ROM file has changed since this game started.",
            ));
        }
        None => {
            launch::resolve(&target.source, &bytes, config, &key)
                .map_err(io::Error::other)?
                .payload
                .family
        }
    };
    // PC Engine patches and hashes use the headerless CPU-order image. The
    // mapper is read from the unpatched card, so a patched copy keeps it.
    let (bytes, card) = if family.is_pc_engine() {
        let prepared =
            top_content::pce::prepare_hucard(&bytes, launch::pce::card_options(config, &key), &[])
                .map_err(io::Error::other)?;
        let card = PceCard {
            encoding: Some(top_content::pce::Encoding::CpuOrder),
            mapper: prepared.mapper().into(),
        };
        (Arc::new(prepared.rom), Some((card, family)))
    } else {
        (bytes, None)
    };
    let hash = games_index::rom_sha1(&bytes);
    let entries = games_index::lookup(cache, family_key(family), &hash)?;
    if results
        .send(Update::List(hash.clone(), entries.clone()))
        .is_err()
    {
        return Ok(());
    }
    for job in jobs {
        match job {
            Job::Pictures(i, rev) => {
                for url in &entries[i].screenshots {
                    if revision.load(Ordering::Relaxed) != rev {
                        break;
                    }
                    let picture = cache
                        .get(url, games_index::IMAGE_LIMIT, Picture::decode)
                        .unwrap_or_else(|e| Picture::Error(format!("Screenshot unavailable. {e}")));
                    if results.send(Update::Picture(rev, picture)).is_err() {
                        return Ok(());
                    }
                }
            }
            Job::Play(i) => {
                let hack = &entries[i];
                if hack.base.sha1 != hash {
                    return Err(io::Error::other("This patch requires a different ROM."));
                }
                let patched = cache.get(&hack.patch.file, 64 << 20, |patch| {
                    let _ = results.send(Update::Progress("Verifying and applying patch…"));
                    hack.apply(&bytes, patch).map_err(io::Error::other)
                });
                let update = match patched {
                    Ok(bytes) => Update::Launch(hack.name.clone(), bytes, card),
                    Err(e) => Update::Failed(e.to_string()),
                };
                if results.send(update).is_err() {
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn find_hacks(&mut self, id: Option<GameId>) -> io::Result<()> {
        self.find_hack_at(id, None)
    }

    pub(super) fn find_library_hack(&mut self, id: GameId, index: usize) -> io::Result<()> {
        if let Some(hack) = self
            .shell
            .library
            .database_game(id)
            .and_then(|game| game.hacks.get(index))
        {
            self.find_hack_at(Some(id), Some(hack.id.clone()))?;
        }
        Ok(())
    }

    fn find_hack_at(
        &mut self,
        id: Option<GameId>,
        requested_hack: Option<String>,
    ) -> io::Result<()> {
        let tdo = id.map_or_else(
            || self.game.as_ref().is_some_and(super::Running::is_tdo),
            |id| {
                self.library
                    .game_of(id)
                    .is_some_and(|game| game.disc == Some(crate::library::ListedDisc::Tdo))
            },
        );
        // Single-file ROM patches (IPS/BPS/UPS) do not apply to 3DO discs while no disc patch format exists in the games schema.
        if tdo {
            return Ok(());
        }
        let (target, title) = if let Some(id) = id {
            let Some(source) = self.library.source_of(id).cloned() else {
                return Ok(());
            };
            let title = source.title();
            (
                Target {
                    source,
                    memory: None,
                    running: None,
                },
                title,
            )
        } else if let Some(game) = self.game.as_ref().filter(|game| !game.no_disc) {
            (
                Target {
                    source: game.source.clone(),
                    memory: game.patched.clone(),
                    running: Some((game.key.clone(), game.family)),
                },
                game.title.clone(),
            )
        } else {
            return Ok(());
        };
        let source = target.source.clone();
        let cache_dir = self
            .folders
            .path(DataFolder::Root, &self.config.settings)
            .join("Cache/games");
        let online = self.database_online.clone();
        let config = self.config.settings.clone();
        let (send_jobs, jobs) = mpsc::channel();
        let (send, results) = mpsc::channel();
        let revision = Arc::new(AtomicU64::new(0));
        let current = Arc::clone(&revision);
        thread::Builder::new()
            .name("game database".into())
            .spawn(move || {
                if let Err(e) = worker(
                    &target,
                    &config,
                    &Cache::new(cache_dir, online),
                    &jobs,
                    &send,
                    &current,
                ) {
                    let _ = send.send(Update::Failed(e.to_string()));
                }
            })?;
        self.hack_browser = Some(Browser {
            source,
            title,
            sha1: String::new(),
            entries: Vec::new(),
            requested_hack,
            view: hacks::Browser::default(),
            status: "Finding ROM hacks…".into(),
            busy: true,
            revision,
            jobs: send_jobs,
            results,
        });
        Ok(())
    }

    pub(super) fn poll_hacks(&mut self) -> bool {
        let Some(browser) = &mut self.hack_browser else {
            return false;
        };
        let mut changed = false;
        while let Ok(update) = browser.results.try_recv() {
            changed = true;
            if let Some((title, bytes, card)) = browser.receive(update) {
                let source = browser.source.clone();
                self.hack_browser = None;
                if let Err(e) = self.play_hack(source, title, bytes, card) {
                    self.report(e);
                }
                break;
            }
        }
        changed
    }

    fn play_hack(
        &mut self,
        source: Source,
        title: String,
        bytes: Vec<u8>,
        card: Option<PceKeep>,
    ) -> io::Result<()> {
        self.begin_launch();
        self.load_trace = crate::load_trace::Trace::start();
        let fallback = self
            .game
            .as_ref()
            .filter(|g| g.files.notice.is_some())
            .map(|g| (g.key.as_str(), &g.files));
        let image = bytes.clone();
        let staged = match card {
            Some((card, family)) => launch::stage_pce_patched(
                &self.config.settings,
                &self.folders,
                source,
                bytes,
                card,
                family,
            ),
            None => launch::stage_bytes_traced(
                &self.config.settings,
                &self.folders,
                source,
                bytes,
                fallback,
                &self.load_trace,
            ),
        };
        let mut staged = match staged {
            Ok(staged) => staged,
            Err(refusal) => {
                self.refused(refusal);
                return Ok(());
            }
        };
        staged.trace = self.load_trace.clone();
        staged.set_patch(title, image);
        self.import = None;
        self.opened_whole = None;
        self.switch(staged, None, None)
    }
}

#[cfg(test)]
impl Browser {
    pub(super) fn ready(&self) -> bool {
        !self.busy
    }
    pub(super) fn request_play(&self) {
        assert!(!self.entries.is_empty(), "{}", self.status);
        self.jobs.send(Job::Play(0)).unwrap();
    }
    pub(super) fn select_incompatible(&mut self) {
        self.view.selected = 1;
        self.view.pictures.clear();
    }
}
