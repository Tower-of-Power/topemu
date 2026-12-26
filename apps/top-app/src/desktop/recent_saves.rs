// SPDX-License-Identifier: MPL-2.0
//! Bounded multi-game save-thumbnail query (UX-C0 #1044). The Continue
//! Playing shelf (UX-C2) and the living-room home shelf (UX-D2) ask for the
//! latest save state of several games at once; this answers on a worker
//! thread with `top_ui::save_thumbnails` view models.
//!
//! I/O stays bounded: at most `MAX_RECENT_SAVES` games, at most
//! `SLOT_COUNT` slot files each, every file checked against
//! [`MAX_STATE_BYTES`] before it is read, and per game only the slots from
//! the newest down to the first that decodes.
//!
//! The library's Continue playing shelf asks again whenever its games or
//! their play times change ([`Desktop::poll_continue_playing`]).
use std::{
    fs, io,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

use top_content::{Family, Source};
use top_runtime::input::InputProvider;
use top_ui::{
    game_list::GameId,
    save_thumbnails::{RecentSave, bounded_request},
    shell::{SLOT_COUNT, SlotNumber},
};

use super::{Desktop, library_details::save_files, slots::Slot};

/// A slot file larger than this is not read and counts as unreadable.
pub(super) const MAX_STATE_BYTES: u64 = 64 << 20;

/// The Continue playing shelf's query (UX-C2): the games last asked
/// about, with when each was played, and the answer on its way.
#[derive(Default)]
pub(super) struct ContinuePlaying {
    asked: Vec<(GameId, i64)>,
    answer: Option<Receiver<Vec<RecentSave>>>,
}

/// What the worker needs to find one game's slot files.
struct Owner {
    game: GameId,
    /// `None` when the library has not identified the game yet.
    key: Option<Arc<str>>,
    family: Option<Family>,
    pbc: bool,
    source: Option<Source>,
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    /// Keeps the Continue playing shelf's thumbnails current: asks for the
    /// latest saves again when the shelf's games or their play times
    /// change (a game just played moves to the front), and hands the
    /// answer to the library. Nothing is asked while a game runs; the
    /// shelf is not drawn then, and the first pass after it asks.
    pub(super) fn poll_continue_playing(&mut self) -> bool {
        let wanted = self.shell.library.continue_playing();
        if self.game.is_none() && wanted != self.continue_playing.asked.as_slice() {
            let games: Vec<GameId> = wanted.iter().map(|(game, _)| *game).collect();
            self.continue_playing.asked = wanted.to_vec();
            if games.is_empty() {
                self.continue_playing.answer = None;
                return self.shell.library.set_recent_saves([]);
            }
            self.continue_playing.answer = self.request_recent_saves(&games, games.len()).ok();
        }
        let Some(answer) = &self.continue_playing.answer else {
            return false;
        };
        match answer.try_recv() {
            Ok(saves) => {
                self.continue_playing.answer = None;
                self.shell.library.set_recent_saves(saves)
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.continue_playing.answer = None;
                false
            }
        }
    }

    /// Starts a query for the latest save of up to `limit` games (never more
    /// than `MAX_RECENT_SAVES`), answered in the order given on the
    /// returned channel. Only in-memory lookups run on the calling thread.
    pub(super) fn request_recent_saves(
        &self,
        games: &[GameId],
        limit: usize,
    ) -> io::Result<Receiver<Vec<RecentSave>>> {
        let owners: Vec<_> = bounded_request(games, limit)
            .into_iter()
            .map(|game| {
                let listed = self.library.game_of(game);
                Owner {
                    game,
                    key: self.library_data.local(game).map(|local| local.save_key),
                    family: listed.and_then(|listed| listed.family),
                    pbc: listed.is_some_and(|listed| listed.pbc),
                    source: listed.map(|listed| listed.source.clone()),
                }
            })
            .collect();
        let folders = self.folders.clone();
        let config = self.config.settings.clone();
        let wake = self.library_data.repaint.clone();
        let (send, results) = mpsc::channel();
        thread::Builder::new()
            .name("recent save thumbnails".into())
            .spawn(move || {
                let mut tdo = crate::launch::tdo::SlotLookup::new(&config, &folders);
                let games: Vec<_> = owners
                    .into_iter()
                    .map(|owner| {
                        let slots = owner
                            .key
                            .and_then(|key| {
                                if crate::launch::tdo::game_key(&key) {
                                    tdo.save_files(&folders, &config, &key)
                                } else {
                                    save_files(
                                        &folders,
                                        &config,
                                        &key,
                                        owner.family,
                                        owner.pbc,
                                        owner.source.as_ref(),
                                    )
                                }
                            })
                            .map(|files| files.slots.to_vec())
                            .unwrap_or_default();
                        (owner.game, slots)
                    })
                    .collect();
                if send.send(latest_save_thumbnails(&games, limit)).is_ok()
                    && let Some(wake) = wake
                {
                    wake();
                }
            })?;
        Ok(results)
    }
}

/// The latest readable save of each game, in the order given, cut to
/// `limit` (and `MAX_RECENT_SAVES`) distinct games. Each entry lists the
/// game's slot files, slot 1 first; a missing file is not an error.
pub(super) fn latest_save_thumbnails(
    games: &[(GameId, Vec<PathBuf>)],
    limit: usize,
) -> Vec<RecentSave> {
    let order: Vec<_> = games.iter().map(|(game, _)| *game).collect();
    bounded_request(&order, limit)
        .into_iter()
        .map(|game| {
            let slots = games
                .iter()
                .find(|(id, _)| *id == game)
                .map_or(&[][..], |(_, slots)| slots.as_slice());
            latest(game, slots)
        })
        .collect()
}

fn latest(game: GameId, slots: &[PathBuf]) -> RecentSave {
    let mut candidates: Vec<_> = slots
        .iter()
        .take(SLOT_COUNT)
        .zip(1_u8..)
        .filter_map(|(path, number)| {
            let metadata = fs::metadata(path).ok().filter(fs::Metadata::is_file)?;
            Some((number, path, metadata.len(), metadata.modified().ok()))
        })
        .collect();
    // Newest first; files without a time last; then by slot number.
    candidates.sort_by(|a, b| b.3.cmp(&a.3).then(a.0.cmp(&b.0)));
    let mut unreadable = 0_u8;
    for (number, path, length, modified) in candidates {
        let decoded = (length <= MAX_STATE_BYTES)
            .then(|| Slot::read(path).ok().flatten())
            .flatten()
            .zip(SlotNumber::new(number))
            .and_then(|(slot, number)| slot.latest(number, modified.and_then(unix_seconds)));
        if let Some(save) = decoded {
            return RecentSave {
                game,
                latest: Some(save),
                unreadable,
            };
        }
        unreadable = unreadable.saturating_add(1);
    }
    RecentSave {
        game,
        latest: None,
        unreadable,
    }
}

fn unix_seconds(time: SystemTime) -> Option<i64> {
    let seconds = time.duration_since(UNIX_EPOCH).ok()?.as_secs();
    i64::try_from(seconds).ok()
}
