// SPDX-License-Identifier: MPL-2.0
//! "Search for it": find the moved Mega CD disc of a paired cartridge in the
//! library, save where it is now, and start the cartridge.
use std::{
    panic::{self, AssertUnwindSafe},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

use top_content::Source;
use top_runtime::{config::Config, input::InputProvider};

use super::{CancelOnDrop, Desktop};
use crate::{
    launch::{
        Refusal,
        mode1::{Edit, moved},
    },
    load_error::{Problem, SetupStep, panic_message},
    pairing::Mode1,
};

/// A running search. Dropping it cancels the worker and discards its answer.
pub(in crate::desktop) struct Search {
    source: Source,
    /// The settings the search read the pairing from.
    settings: Arc<Config>,
    progress: Arc<moved::Progress>,
    _cancel: CancelOnDrop,
    result: mpsc::Receiver<Result<Edit, Problem>>,
}

impl Search {
    pub(in crate::desktop) fn label(&self) -> String {
        let title = self.source.title();
        let (image, images, percent) = self.progress.read();
        if images == 0 {
            return title;
        }
        top_i18n::t!(
            "md-find-disc-progress",
            title = title,
            image = image.to_string(),
            images = images.to_string(),
            percent = percent.to_string()
        )
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(in crate::desktop) fn find_moved_disc(&mut self, source: Source) {
        self.begin_launch();
        self.log_launch(format_args!(
            "Disc search requested: {}",
            source.path.display()
        ));
        let images = self.library.mega_cd_images();
        let settings = Arc::new(self.config.settings.clone());
        let folders = self.folders.clone();
        let progress = Arc::new(moved::Progress::default());
        let cancelled = Arc::new(AtomicBool::new(false));
        let (send, result) = mpsc::channel();
        let worker = {
            let (source, settings) = (source.clone(), settings.clone());
            let (progress, stop) = (progress.clone(), cancelled.clone());
            thread::Builder::new()
                .name("moved disc search".into())
                .spawn(move || {
                    let cancelled = || stop.load(Ordering::Relaxed);
                    let found = panic::catch_unwind(AssertUnwindSafe(|| {
                        moved::find(&settings, &folders, &source, &images, &cancelled, &progress)
                    }));
                    let _ = send.send(match found {
                        Ok(found) => found.map_err(|refusal: Refusal| *refusal.problem),
                        Err(payload) => {
                            Err(Problem::worker_stopped(panic_message(payload.as_ref())))
                        }
                    });
                })
        };
        if let Err(error) = worker {
            self.refuse(&source, None, Problem::queue_failed(&error));
            return;
        }
        self.disc_search = Some(Search {
            source,
            settings,
            progress,
            _cancel: CancelOnDrop(cancelled),
            result,
        });
    }

    #[allow(clippy::result_large_err)] // Cold launch-error path.
    pub(in crate::desktop) fn poll_disc_search(&mut self) -> bool {
        let Some(search) = &self.disc_search else {
            return false;
        };
        let result = match search.result.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err(Problem::worker_stopped(None)),
        };
        let Some(search) = self.disc_search.take() else {
            return false;
        };
        let edit = match result {
            // The pairing may have changed with them.
            Ok(_) if search.settings.game_options != self.config.settings.game_options => {
                Err(Problem::settings_changed())
            }
            result => result,
        };
        match edit.and_then(|edit| self.save_moved_disc(&edit)) {
            Ok(()) => self.request_open_source(&search.source),
            Err(problem) => self.refuse(&search.source, None, problem),
        }
        true
    }

    /// Save the new paths, and name the files the pairing now uses.
    #[allow(clippy::result_large_err)] // Cold launch-error path.
    fn save_moved_disc(&mut self, edit: &Edit) -> Result<(), Problem> {
        let failed =
            |error: std::io::Error| Problem::launch_setup(SetupStep::MegaCdPairing, &error);
        let before =
            Mode1::saved(&self.config.settings, &edit.key).map_err(|error| failed(error.into()))?;
        let files = edit
            .pair
            .iter()
            .flat_map(Mode1::members)
            .filter(|disc| {
                before
                    .as_ref()
                    .is_none_or(|pair| !pair.members().contains(disc))
            })
            .map(|disc| disc.path.display().to_string())
            .collect::<Vec<_>>();
        self.save_mode1_pair(&edit.source, &edit.key, edit.pair.as_ref())
            .map_err(failed)?;
        self.disc_reports.remove(&edit.source);
        self.publish_library();
        if !files.is_empty() {
            self.notify(
                top_i18n::t!("md-find-disc-found", files = files.join(", ")),
                8.,
            );
        }
        Ok(())
    }
}
