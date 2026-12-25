// SPDX-License-Identifier: MPL-2.0
//! A game for screen 2 whose session is being built, polled on each frame
//! like the launch of screen 1 (see [`starting`](super::starting)).
use std::sync::mpsc;

use top_content::Locator;
use top_platform_sdl::SdlAudio;
use top_runtime::{Command, config::Config, input};
use top_ui::shell::SlotNumber;

use super::{
    Desktop, Running,
    compare::Gate,
    loading::Pending,
    locked::Rejoin,
    slots,
    starting::{Built, Order},
};
use crate::{launch, load_error::Problem};

/// Who asked for the game, and what follows it.
pub(super) enum Asked {
    /// The player chose a game for screen 2.
    Open(super::compare::Sides),
    /// Both games move between locked and unlocked time.
    Rejoin(Box<Rejoin>),
}

pub(super) struct StartingTwo {
    locator: Locator,
    audio: Option<SdlAudio>,
    gate: Gate,
    config: Config,
    pub(super) built: mpsc::Receiver<Built>,
    pub(super) pending: Pending,
    asked: Asked,
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    /// Start building a staged game for screen 2.
    pub(super) fn start_screen_two(
        &mut self,
        mut staged: launch::Staged,
        focus: (bool, bool),
        asked: Asked,
    ) {
        if let Err(error) = self.save_is_free(&staged.files.save) {
            let refusal = staged.refusal(&error);
            self.screen_two_started(&staged.locator, asked, Err(*refusal.problem));
            return;
        }
        if let Some(problem) = staged.unfit_save() {
            self.screen_two_started(&staged.locator, asked, Err(problem));
            return;
        }
        let (options, audio, gate) = self.start_options(&staged, focus);
        let order = Order {
            clock: self.clock.clone(),
            options,
            media: None,
            performance: false,
            on_bench: self.forming.is_some(),
        };
        self.starting_two = Some(StartingTwo {
            locator: staged.locator.clone(),
            audio,
            gate,
            config: self.config.settings.clone(),
            pending: self.pending(&staged.locator),
            asked,
            built: self.build(staged, order),
        });
        #[cfg(test)]
        if self.start_in_place {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
            while self.starting_two.is_some() {
                assert!(std::time::Instant::now() < deadline, "no session");
                if !self.poll_screen_two() {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
        }
    }

    /// Show the game on screen 2 once its session is built. Returns whether
    /// anything changed.
    pub(super) fn poll_screen_two(&mut self) -> bool {
        let Some(starting) = &self.starting_two else {
            return false;
        };
        let built = match starting.built.try_recv() {
            Ok(built) => Some(built),
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => None,
        };
        let Some(StartingTwo {
            locator,
            audio,
            gate,
            config,
            asked,
            ..
        }) = self.starting_two.take()
        else {
            return false;
        };
        let restage = super::loading::staging_changed(&config, &self.config.settings);
        let result = match built {
            None => Err(Problem::worker_stopped(None)),
            Some(_) if restage => Err(Problem::settings_changed()),
            Some(built) => self.assemble_screen_two(built, audio, gate),
        };
        self.screen_two_started(&locator, asked, result);
        true
    }

    /// The record of a game for screen 2: running, or waiting for its bench to
    /// be powered on while one forms. Resume goes last, so a slow slot read
    /// cannot make the game play unseen. No game is held for this one, so a
    /// core that has gone by then is simply refused.
    #[allow(clippy::result_large_err)] // Cold launch-error path.
    fn assemble_screen_two(
        &mut self,
        built: Built,
        audio: Option<SdlAudio>,
        gate: Gate,
    ) -> Result<Running, Problem> {
        let (staged, session) = built.into_parts();
        let (core, _) = session.map_err(|refusal| *refusal.problem)?;
        // Resume can still fail once `staged` has become the running game.
        let gone = staged.refusal(&std::io::ErrorKind::BrokenPipe.into());
        let trace = staged.trace.clone();
        let assemble_span = trace.step("assemble_running");
        let media = (
            super::game_switch::staged_disc(&staged),
            super::game_switch::staged_mdplus(&staged),
            None,
        );
        let diagnostic_media = staged.diagnostic_media(None);
        let mut running = self.assemble_running(
            staged,
            (core.into_inner(), audio, gate),
            media,
            (
                crate::diagnostic_log::Run::new(),
                diagnostic_media,
                None,
                None,
            ),
        );
        drop(assemble_span);
        drop(running.load_wait.take());
        let slots_span = trace.step("savestate_slots");
        for number in 1..=10 {
            let slot = SlotNumber::new(number).expect("ten slots");
            match slots::Slot::read(&running.slot_path(slot)) {
                Ok(image) => running.slots[slot.index()] = image,
                Err(error) => self.report(error),
            }
        }
        drop(slots_span);
        if self.forming.is_none() && running.send_pause(Command::Resume, false).is_err() {
            return Err(*gone.problem);
        }
        self.log_slow_launch(&trace, &running.locator.to_string());
        running.load_trace.finish("compare");
        Ok(running)
    }

    fn screen_two_started(
        &mut self,
        locator: &Locator,
        asked: Asked,
        result: Result<Running, Problem>,
    ) {
        match asked {
            Asked::Open(sides) => self.show_compare(locator, sides, result),
            Asked::Rejoin(rejoin) => {
                let title = self.title_of(locator);
                self.rejoined(*rejoin, &title, result);
            }
        }
    }

    /// Give up the game for screen 2 because screen 1's game ends.
    pub(super) fn discard_screen_two(&mut self) {
        let Some(starting) = self.starting_two.take() else {
            return;
        };
        self.queued = None;
        self.log_launch(format_args!(
            "Launch abandoned (screen 2): {}",
            starting.locator
        ));
        if self.forming.is_some() {
            // Screen 1's game waits on a bench that will not be powered on.
            // Its save is on disk.
            if let Err(error) = self.close() {
                self.report(error);
            }
            self.abandon_bench();
        }
    }
}
