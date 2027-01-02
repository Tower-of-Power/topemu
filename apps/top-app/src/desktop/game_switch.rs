// SPDX-License-Identifier: MPL-2.0
use std::{
    collections::HashMap,
    io::{self, Write as _},
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};
use top_activity::{Area, Level};
use top_content::{Locator, MemberId, Source};
use top_host_api::saves::SaveOwner;
use top_platform_sdl::SdlAudio;
use top_runtime::{
    Command, RuntimeOptions,
    input::{self, Declares, Input},
};
use top_ui::{
    debugger::{Debugger, View},
    game_list::GameId,
    shell::SlotNumber,
};

#[cfg(not(test))]
use super::leaving::PATIENCE;
use super::{
    CartridgeChoice, Desktop, Dialog, Running, performance, playback, slots,
    starting::{After, Order, Queued, Setup, Start, Starting},
};
use crate::{
    launch,
    load_error::{self, Problem},
};

/// What a test runs between a switch's hold and its answer.
#[cfg(test)]
pub(super) type AfterHoldSent = Box<dyn FnOnce(&top_runtime::Runtime)>;

fn shares_saves(
    runtime: &dyn top_runtime::family::FamilyRuntime,
    config: &top_runtime::config::Config,
    running: &str,
    next: &str,
) -> bool {
    runtime.saves().iter().any(|decl| match decl.owner {
        SaveOwner::Content { .. } => false,
        SaveOwner::Unit => true,
        // A family can include boards with no console memory. Retain the
        // existing lock precaution if both starts can own console files.
        SaveOwner::Console => {
            runtime.has_console_memory(config, running) && runtime.has_console_memory(config, next)
        }
    })
}

#[test]
fn cps3_cabinet_memory_is_not_shared_with_other_arcade_boards() {
    use top_content::arcade::{CPS3_MARKER, MARKER};
    use top_runtime::{config::Config, content_key::image, family::runtime};
    let arcade = runtime(top_content::Family::Arcade).unwrap();
    let config = Config::default();
    let test = image(MARKER);
    let cps3 = image(CPS3_MARKER);
    assert!(shares_saves(arcade, &config, &cps3, &cps3));
    assert!(!shares_saves(arcade, &config, &test, &cps3));
    assert!(!shares_saves(arcade, &config, &cps3, &test));
    assert!(!shares_saves(arcade, &config, &test, &test));
}

impl<I: input::InputProvider + Clone + 'static> Desktop<I> {
    /// Say why a file did not start, in a dialog that waits for the player.
    /// Every launch failure ends here or in `refused`: the dialog, and the
    /// launch log with the file and the failure kind.
    pub(super) fn refuse(
        &mut self,
        game: impl Into<Locator>,
        key: Option<String>,
        problem: Problem,
    ) {
        self.load_trace.finish("refused");
        let locator = game.into();
        let name = self.title_of(&locator);
        self.log_launch(format_args!(
            "Launch failed: {locator} kind={}: {} ({})",
            problem.log_kind(),
            problem.summary,
            problem.detail
        ));
        let slots = problem.attached_slots();
        let attached =
            key.clone()
                .filter(|_| !slots.is_empty())
                .map(|key| super::attached::Action {
                    key,
                    slots,
                    locator: locator.clone(),
                    choose: problem.attached_file_helps(),
                });
        let action = if problem.choose_board {
            key.map(|key| (key, name.clone(), CartridgeChoice::Board))
        } else {
            None
        };
        // What follows acts on a file. A title of the build has none.
        let file = locator.file();
        let mega_cd_retry = file.filter(|_| problem.mega_cd_retry).cloned();
        let find_disc = file.filter(|_| problem.find_disc).cloned();
        let missing_file = file
            .filter(|_| !problem.missing_file_actions().is_empty())
            .map(|source| super::MissingFile {
                source: source.clone(),
                in_library: self.lists_source(source),
            });
        let mega_cd_note = mega_cd_retry.is_some();
        // The dialog words the typed problem on every pass (UX-B3).
        self.dialog = Some(Dialog {
            cartridge_action: action,
            mega_cd_retry,
            find_disc,
            missing_file,
            attached,
            ..Dialog::launch_failure(super::LaunchFailure {
                game: Some(name),
                problem,
                mega_cd_note,
            })
        });
    }

    /// The name of a title: its file's, or the one its family declares.
    pub(super) fn title_of(&self, locator: &Locator) -> String {
        match locator {
            Locator::File(source) => source.title(),
            Locator::BuiltIn(id) => self.library.declared(locator).map_or_else(
                || id.as_str().into(),
                |entry| self.bridge.locale().t(entry.name),
            ),
        }
    }

    pub(super) fn stage(
        &self,
        game: impl Into<Locator>,
    ) -> Result<launch::Staged, launch::Refusal> {
        self.stage_with_config(&game.into(), &self.config.settings)
    }

    pub(super) fn stage_with_config(
        &self,
        locator: &Locator,
        config: &top_runtime::config::Config,
    ) -> Result<launch::Staged, launch::Refusal> {
        let fallback = self
            .game
            .as_ref()
            .filter(|game| game.files.notice.is_some())
            .map(|game| (game.key.as_str(), &game.files));
        launch::stage_located(
            config,
            &self.folders,
            locator,
            self.library.declared(locator),
            fallback,
            &self.load_trace,
        )
    }

    /// Start a file. A file this build does not run, a cartridge the
    /// loader refuses, or a running game whose save cannot be written
    /// leaves the running game running and untouched, and explains itself
    /// in a dialog (Q93). Everything that can refuse the file is checked
    /// first. The running game then pauses and writes its save, so a
    /// failed write keeps it. It stops only once its replacement has
    /// started.
    #[cfg(test)]
    pub(super) fn open(&mut self, rom: &Path) -> io::Result<()> {
        self.open_source(Source::file(rom))
    }

    pub(super) fn open_source(&mut self, game: impl Into<Locator>) -> io::Result<()> {
        let locator = game.into();
        self.begin_launch();
        self.opened_whole = whole_file(&locator);
        self.load_trace = crate::load_trace::Trace::start();
        let staged = self.stage(&locator);
        self.finish_open(staged)
    }

    pub(super) fn finish_open(
        &mut self,
        staged: Result<launch::Staged, launch::Refusal>,
    ) -> io::Result<()> {
        let naming = self.load_trace.step("preference_naming");
        if let Err(error) = self.folders.name_preferences(&mut self.config) {
            self.report(error);
        }
        drop(naming);
        let staged = match staged {
            Ok(staged) => staged,
            Err(refusal) => {
                self.refused(refusal);
                return Ok(());
            }
        };
        self.cartridge_page = None;
        if !staged.empty_console() {
            self.know(&staged.key, &staged.locator);
        }
        if staged.is_libretro() || staged.xband().is_some() {
            return self.switch(staged, None, None);
        }
        if staged.is_xband()
            && let Some(modem) = staged.locator.file().cloned()
        {
            let snes_fingerprints = staged.snes_xband_fingerprints();
            self.open_xband_picker(staged.family, modem, &staged.key, snes_fingerprints, None);
            return Ok(());
        }
        self.start_mdplus_pairing(staged)
    }

    /// Remember the file of a game key, for the settings pages that read it.
    fn know(&mut self, key: &str, locator: &Locator) {
        if let Some(source) = locator.file() {
            self.known.insert(key.to_owned(), source.clone());
        }
    }

    pub(super) fn open_neogeo_cabinet(
        &mut self,
        cabinet: &launch::neogeo::SavedCabinet,
    ) -> io::Result<()> {
        self.begin_launch();
        self.load_trace = crate::load_trace::Trace::start();
        let staged = launch::neogeo::stage_cabinet(&self.config.settings, &self.folders, cabinet);
        self.finish_open(staged)
    }

    pub(super) fn link_cartridges(
        &mut self,
        a: &launch::GgInsert,
        b: Option<&Source>,
    ) -> io::Result<()> {
        self.begin_launch();
        self.load_trace = crate::load_trace::Trace::start();
        match launch::stage_gg_pair(&self.config.settings, &self.folders, a, b) {
            Ok(mut staged) => {
                staged.trace = self.load_trace.clone();
                if let Err(error) = self.folders.name_preferences(&mut self.config) {
                    self.report(error);
                }
                self.know(&staged.key, &staged.locator);
                self.switch(staged, None, None)
            }
            Err(refusal) => {
                self.refused(refusal);
                Ok(())
            }
        }
    }

    /// "Start without it": the save file that does not fit stays as it is.
    pub(super) fn start_without_save(&mut self, start: super::WithoutSave) {
        let mut staged = *start.staged;
        self.begin_launch();
        self.opened_whole = start.opened_whole;
        self.load_trace = crate::load_trace::Trace::start();
        staged.trace = self.load_trace.clone();
        staged.leave_unfit_save();
        if let Err(error) = self.switch(staged, None, None) {
            self.report(error);
        }
    }

    /// Hold the running game and start building `staged` in its place. The
    /// launch is pending on return: `poll_start` finishes it.
    #[allow(clippy::too_many_lines)] // Keep the hold and the runtime startup transactional.
    pub(super) fn switch(
        &mut self,
        mut staged: launch::Staged,
        attachment: Option<super::disc::Attachment>,
        notice: Option<String>,
    ) -> io::Result<()> {
        self.loading = None;
        self.discard_start("superseded");
        self.discard_screen_two();
        let opened_whole = self.opened_whole.take();
        if let Some(refusal) = self.profile_conflict(&staged) {
            self.refused(refusal);
            return Ok(());
        }
        if let Err(error) = self.save_is_free(&staged.files.save) {
            self.refused(staged.refusal(&error));
            return Ok(());
        }
        if let Some(problem) = staged.unfit_save() {
            let key = Some(staged.key.clone());
            self.refused(launch::Refusal::of(staged.locator.clone(), key, problem));
            if let Some(dialog) = &mut self.dialog {
                dialog.without_save = Some(super::WithoutSave {
                    staged: Box::new(staged),
                    opened_whole,
                });
            }
            return Ok(());
        }
        if self.bench().is_some() {
            // Nobody joins a running bench, and screen 2 is to play on.
            self.regroup(false, super::locked::Second::Keep, false);
            if self.starting.is_some() || self.starting_two.is_some() {
                self.queued = Some(Queued {
                    pending: self.pending(&staged.locator),
                    staged,
                    attachment,
                    notice,
                    opened_whole,
                });
                return Ok(());
            }
        }
        let resume = match self.hold() {
            Ok(resume) => resume,
            Err(error) => {
                let save = self.game.as_ref().map(|game| game.files.save.clone());
                self.refuse(
                    &staged.locator,
                    None,
                    load_error::save_kept(&error, save.as_deref().unwrap_or(Path::new(""))),
                );
                return Ok(());
            }
        };
        let pcb_path = staged.pcb_path().map(Path::to_owned);
        if pcb_path.is_some()
            && self
                .game
                .as_ref()
                .is_some_and(|game| game.pcb_path == pcb_path)
        {
            // Release the physical slot before the next game takes ownership.
            self.close()?;
        }
        if self.game.as_ref().is_some_and(|game| {
            staged
                .a7800_stores()
                .iter()
                .any(|store| game.a7800_stores.contains(store))
        }) {
            // The High Score Cartridge's scores are one locked file for every
            // game, so the running console lets go of it first.
            self.close()?;
        }
        let locks_saves = self
            .families
            .iter()
            .any(|(family, runtime)| *family == staged.family && !runtime.saves().is_empty());
        if locks_saves
            && self
                .game
                .as_ref()
                .is_some_and(|game| game.files.save == staged.files.save)
        {
            // The same save again: a declared one belongs to one console at a
            // time (ADR-0070 O4).
            self.close()?;
        }
        if let Some(game) = &self.game
            && game.family == staged.family
            && self.families.iter().any(|(family, runtime)| {
                *family == staged.family
                    && shares_saves(*runtime, &self.config.settings, &game.key, &staged.key)
            })
        {
            // Console memory and cards each have one owner at a time (ADR-0070 O4).
            self.close()?;
        }
        let n64 = top_content::Family::N64;
        if staged.family == n64 && self.game.as_ref().is_some_and(|game| game.family == n64) {
            // The same holds for the Controller Paks of every Nintendo 64 game.
            self.close()?;
        }
        // spawn reads the flushed save, even on a same-cartridge restart.
        let diagnostic_run = crate::diagnostic_log::Run::new();
        let compare_span = staged.trace.step("compare_conflict");
        if let Some(reason) = self.compare_conflict(&staged) {
            // Screen 2 would share a save file or a device with the new game.
            if let Err(error) = self.leave_compare() {
                self.report(error);
            }
            self.notify(format!("Compare closed. {reason}"), 6.);
        }
        drop(compare_span);
        let focus = self.compare_focus(top_ui::shell::Screen::One);
        // A game on a bench runs when the bench does.
        let on_bench = self.forming.is_some();
        let (mut options, audio, gate) = self.start_options(&staged, focus);
        let cheats_span = staged.trace.step("cheat_lookup");
        let cheats_enabled = super::cheats::has_enabled_user_cheats(
            &self
                .folders
                .path(top_ui::settings::DataFolder::Config, &self.config.settings),
            staged.rom_sha1().as_deref().unwrap_or_default(),
        );
        drop(cheats_span);
        let achievements_span = staged.trace.step("achievements_prepare");
        let rewind_enabled = playback::config(&self.config.settings).may_rewind();
        // A game on a bench earns no achievements (ADR-0040 §2.9).
        // Neither does a movie.
        if on_bench || staged.movie().is_some() {
            self.achievements.unload_game();
        } else {
            options.achievement_hook = self
                .achievements
                .launch_hook(&self.config.settings, staged.achievement_media().as_ref());
        }
        drop(achievements_span);
        let order = Order {
            clock: self.clock.clone(),
            options,
            media: attachment.as_ref().map(|cd| cd.media.clone()),
            performance: self.shell.library.view.performance,
            on_bench,
        };
        // Keep the previous session held until the replacement accepts
        // commands. Resume waits until the game is installed, so the question
        // `build` asks stands in for it.
        self.starting = Some(Starting {
            locator: staged.locator.clone(),
            setup: Setup {
                audio,
                gate,
                attachment,
                notice,
                opened_whole,
                diagnostic_run,
                on_bench,
            },
            before: self.before_start(),
            config: self.config.settings.clone(),
            resume,
            cheats_enabled,
            rewind_enabled,
            pending: self.pending(&staged.locator),
            then: After::Nothing,
            built: self.build(staged, order),
        });
        #[cfg(test)]
        if self.start_in_place {
            self.wait_for_start();
        }
        Ok(())
    }

    /// Judge Hardcore for a session that has started and tell it the result.
    pub(super) fn judge(
        &mut self,
        staged: &launch::Staged,
        core: &mut crate::GameRuntime,
        cheats_enabled: bool,
        rewind_enabled: bool,
        entries: Vec<top_host_api::wire::Entry>,
    ) -> Result<(), launch::Refusal> {
        if let Some(refusal) = self.profile_conflict(staged) {
            return Err(refusal);
        }
        self.achievements.block_hardcore(staged.hardcore_blocker());
        let enter_integrity = self.achievements.prepare_launch(
            &self.config.settings,
            &staged.key,
            cheats_enabled,
            rewind_enabled,
            self.show_debugger,
            staged.achievement_media(),
            entries,
        );
        if enter_integrity {
            core.send(Command::SetIntegrityMode(true))
                .map_err(|e| staged.refusal(&e))?;
        }
        Ok(())
    }

    /// Explain a start that failed and let the held game go on. A message
    /// means that the game is to start once more without its companion CD;
    /// the previous game then stays held.
    pub(super) fn start_failed(
        &mut self,
        staged: &launch::Staged,
        attachment: Option<super::disc::Attachment>,
        refusal: launch::Refusal,
        resume: bool,
    ) -> Option<String> {
        // A movie that is refused says nothing about the disc.
        if let Some(cd) = attachment.filter(|_| staged.movie().is_none()) {
            let message = format!("{}: {}", cd.cue.display(), refusal.problem.detail);
            self.disc_error(staged, &message);
            if !cd.explicit {
                return Some(message);
            }
            self.release(resume);
            self.disc_refusal(staged, message);
        } else {
            self.release(resume);
            self.refused(refusal);
        }
        if self.game.is_none() {
            self.achievements.unload_game();
        }
        None
    }

    /// Install a session that has started in place of the held game.
    pub(super) fn finish_switch(&mut self, start: Start) -> io::Result<()> {
        let Start {
            mut staged,
            core,
            setup,
        } = start;
        let Setup {
            audio,
            gate,
            attachment,
            notice,
            opened_whole,
            diagnostic_run,
            on_bench,
        } = setup;
        let core = core.into_inner();
        self.input.set_gun(None);
        if staged.pocket_factory()
            && launch::ngp::consume_factory(&mut self.config.settings, &staged.key)
            && let Err(error) = self.config.save()
        {
            self.report(error);
        }
        // The held game has nothing left to write, so this cannot lose
        // progress; an error here is its thread failing, and the new game
        // starts regardless.
        let close_span = staged.trace.step("close_previous_runtime_and_stream");
        let closed = self.close();
        drop(close_span);
        let messages = staged.files.take_launch_notices();
        if !messages.is_empty() {
            self.dialog = Some(Dialog::plain("Game data", messages));
        }
        let media_span = staged.trace.step("media_identity");
        let diagnostic_media =
            staged.diagnostic_media(attachment.as_ref().map(|cd| cd.media.as_ref()));
        let rom_sha1 = (!diagnostic_media.is_disc_boot)
            .then(|| staged.rom_sha1())
            .flatten();
        let svp_cartridge_boot = staged.svp_cartridge_boot;
        // Kept in case the log is turned on later, which then reads nothing.
        let diagnostic_sha1 = rom_sha1.clone();
        drop(media_span);
        let mode1_span = staged.trace.step("remember_mode1_source");
        if let Err(error) = self.remember_mode1_source(&staged) {
            self.report(error);
        }
        drop(mode1_span);
        let companion = attachment.clone();
        let mounted_span = staged.trace.step("mounted_media");
        let media = self.mounted_media(attachment, core.media, &staged);
        drop(mounted_span);
        let firmware_notice = staged.firmware_notice();
        let records = staged.records();
        let assemble_span = staged.trace.step("assemble_running");
        let mut running = self.assemble_running(
            staged,
            (core, audio, gate),
            media,
            (diagnostic_run, diagnostic_media, diagnostic_sha1, rom_sha1),
        );
        drop(assemble_span);
        running.companion = companion.filter(|_| running.cd.is_some());
        // Before anything that would take the machine from its power-on.
        if records && let Err(error) = super::movies::record_power_on(&mut running) {
            self.report(error);
        }
        let started = running.locator.to_string();
        let archive_game = running
            .locator
            .file()
            .filter(|file| {
                opened_whole.is_some_and(|path| path == file.path)
                    && file
                        .member
                        .as_ref()
                        .is_some_and(MemberId::shows_member_name)
            })
            .map(Source::title);
        // Ending a bench above gives `self.load_trace` to other launches.
        let trace = running.load_trace.clone();
        self.install_game(running, svp_cartridge_boot);
        if !on_bench && !self.start_installed() {
            return closed;
        }
        self.log_launch_started(&trace, &started);
        if let Some(title) = archive_game {
            // Nothing else says that the archive holds other games. It takes
            // the place of the firmware notice, so it repeats that one.
            let archive = top_i18n::t!("shell-notice-archive-first", title = title);
            match firmware_notice {
                Some(firmware) => self.notify(format!("{archive}\n{firmware}"), 12.),
                None => self.notify(archive, 8.),
            }
        }
        if let Some(reason) = notice {
            self.notify(format!("CD not attached. {reason}"), 9.);
        }
        closed
    }

    /// Let the installed game run. It stayed paused until here, so a slow
    /// application thread cannot make it play unseen. A core that has gone
    /// is a failed launch; the game before it has already been closed.
    pub(super) fn start_installed(&mut self) -> bool {
        let Some(game) = &mut self.game else {
            return false;
        };
        let Err(error) = game.send_pause(Command::Resume, false) else {
            return true;
        };
        let locator = game.locator.clone();
        let key = game.key.clone();
        let problem = load_error::from_start(&error, &game.files.save);
        if let Err(error) = self.close() {
            self.report(error);
        }
        self.achievements.unload_game();
        self.publish_library();
        self.refuse(&locator, Some(key), problem);
        false
    }

    /// The desktop's record of a session that has just started: screen 1's
    /// game, or the compare view's screen 2.
    #[allow(clippy::too_many_lines)]
    pub(super) fn assemble_running(
        &mut self,
        mut staged: launch::Staged,
        (mut core, audio, input_gate): (crate::GameRuntime, Option<SdlAudio>, super::compare::Gate),
        (mut cd, mdplus, xband): (
            Option<super::disc::Mounted>,
            Option<super::mdplus::Mounted>,
            Option<launch::xband::Mounted>,
        ),
        (diagnostic_run, diagnostic_media, diagnostic_sha1, rom_sha1): (
            crate::diagnostic_log::Run,
            crate::diagnostic_log::Media,
            Option<String>,
            Option<String>,
        ),
    ) -> Running {
        self.launch_id += 1;
        let replays = staged.can_replay();
        let movie_profile = (staged.movie())
            .and_then(top_runtime::movie::recorded_profile)
            .map(str::to_owned);
        let live_m92 = staged.live_m92();
        let pcb_path = staged.pcb_path().map(Path::to_owned);
        let a7800_stores = staged.a7800_stores();
        let hosted = staged
            .libretro()
            .zip(core.hosted_snapshot.take())
            .map(|(lr, snapshot)| {
                super::libretro::HostedCoreState::new(
                    lr.core_id.clone(),
                    lr.core_path.clone(),
                    lr.system_name.clone(),
                    lr.rom_path.is_none(),
                    snapshot,
                )
            });
        if cd.is_none()
            && let Some(hosted_state) = &hosted
            && hosted_state.snapshot.has_disk_control
        {
            cd = Some(super::disc::Mounted {
                reading: top_ui::shell::DiscReading {
                    kind: top_ui::shell::DiscKind::NeoGeoCd,
                    video_fault: false,
                    tray: None,
                    titles: hosted_state.disc_titles(),
                    short: hosted_state.snapshot.info.name.clone(),
                    detail: hosted_state.snapshot.info.name.clone(),
                },
                slot_dir: String::new(),
                warnings: false,
                targets: Vec::new(),
                x32cd: false,
            });
        }
        let title = staged
            .tdo_titles()
            .or_else(|| staged.pcfx().map(|(titles, _)| titles))
            .or_else(|| staged.psx_titles())
            .and_then(|titles| titles.first())
            .cloned()
            .unwrap_or_else(|| {
                staged.mld().map_or_else(
                    || {
                        staged.patch_title.clone().unwrap_or_else(|| {
                            if let Some(lr) = staged.libretro()
                                && lr.rom_path.is_none()
                            {
                                lr.core_name.clone()
                            } else {
                                self.title_of(&staged.locator)
                            }
                        })
                    },
                    |media| media.title.clone(),
                )
            });
        let cheat_sha1 = if staged.tdo_titles().is_some()
            || staged.pcfx().is_some()
            || staged.psx_titles().is_some()
        {
            diagnostic_media.content_sha1()
        } else if !staged.names_one_game() {
            None
        } else {
            staged.pce_disc_sha1().map(String::from).or(rom_sha1)
        };
        if let Some(notice) = staged.firmware_notice() {
            self.notify(notice, 7.);
        }
        let pce_saves = staged.pce_saves();
        let ereader = staged.gba_ereader();
        let gba_game_id = staged.gba_game_id();
        if let Some(disc) = &staged.machine_key {
            super::settings_ui::adopt_disc_options(
                &mut self.config.settings.game_options,
                disc,
                &staged.key,
            );
        }
        self.consoles.insert(
            staged.key.clone(),
            launch::GameConsole {
                key: staged.key.clone(),
                machine_key: staged.machine_key.clone(),
                region: staged.automatic_region(),
                cd: staged.automatic_region().is_some()
                    && (cd.is_some() || staged.sega_cd().is_some()),
            },
        );
        Running {
            slowdown: super::slowdown::Suggestions::default(),
            speed_line: super::speed_line::SpeedLine::default(),
            gba_sensors: staged.gba_sensors(),
            live_m92,
            diagnostic_run,
            diagnostic_media,
            diagnostic_sha1,
            cheat_sha1,
            channelf_ram: staged.channelf_ram(),
            no_disc: staged.no_disc().is_some()
                || staged.empty_console()
                || staged.ngcd_titles().is_some_and(<[String]>::is_empty)
                || staged.tdo_titles().is_some_and(<[String]>::is_empty)
                || staged.pcfx().is_some_and(|(titles, _)| titles.is_empty())
                || staged.mld().is_some_and(|media| media.titles.is_empty()),
            replays,
            movie_profile,
            ngcd: staged.ngcd_titles().is_some(),
            guest_rom: super::guest::rom(&staged),
            guest_image: super::guest::GuestImage::of(&staged),
            hosted,
            mdplus,
            xband,
            linked: staged.is_linked(),
            enhanced_psg: staged.enhanced_psg(),
            family: staged.family,
            hardware_family: staged.hardware_family(),
            gb_on_gba: staged.gb_on_gba(),
            a5200: staged
                .a5200_jacks()
                .map(|profiles| super::a5200::A5200Running {
                    profiles,
                    labels: staged.a5200_labels(),
                }),
            key_names: core
                .runtime
                .content_id()
                .cloned()
                .or_else(|| staged.content_id(self.library.declared(&staged.locator)))
                .and_then(|content_id| {
                    let family = staged.hardware_family();
                    self.families
                        .iter()
                        .find(|(listed, _)| *listed == family)
                        .map(|(_, runtime)| runtime.key_names(&content_id))
                })
                .unwrap_or_default(),
            typing: None,
            cd,
            companion: None,
            palette_notice_seen: false,
            last_port_two_device: None,
            id: GameId(self.launch_id),
            patched: staged.take_patch_bytes(),
            title,
            locator: staged.locator,
            key: staged.key,
            files: staged.files,
            pcb_path,
            a7800_stores,
            core,
            audio_owner: audio,
            input_gate,
            load_trace: staged.trace.clone(),
            load_wait: staged.trace.step("first_frame_wait"),
            slots: std::array::from_fn(|_| None),
            pending_ra_save: HashMap::new(),
            pending: HashMap::new(),
            pce_saves,
            ereader,
            gba_game_id,
            pause_intent: None,
            stop: None,
            queued_save: None,
            debug_stop: false,
            view: View::default(),
            fired_hacks: 0,
            reader: None,
            request: None,
            palette_capture: false,
            a5200_video_capture: false,
            a7800_display_list_capture: false,
            a7800_cpu_bus_capture: false,
            a7800_memory_capture: false,
            a7800_dma_budget_capture: false,
            a7800_guest_capture: false,
            a7800_symbols_capture: false,
            a7800_audio_panel: false,
            jag_device_capture: None,
            jag_bus_timeline_capture: false,
            guest_faults_capture: None,
            event_feed: None,
            refresh: true,
            display_rate: None,
            input_latency: super::input_latency::Window::default(),
            board: staged.board,
            playback: playback::Buttons::default(),
        }
    }

    fn mounted_media(
        &mut self,
        attachment: Option<super::disc::Attachment>,
        identity: Option<top_session::MountedMedia>,
        staged: &launch::Staged,
    ) -> (
        Option<super::disc::Mounted>,
        Option<super::mdplus::Mounted>,
        Option<launch::xband::Mounted>,
    ) {
        let xband = staged.xband().cloned();
        let file = staged.locator.file();
        if let Some((pair, modem)) = xband.as_ref().zip(file) {
            self.remember_xband(&staged.key, staged.family, modem, &pair.game);
        }
        let cd = attachment.zip(identity).map(|(cd, identity)| {
            let mounted = super::disc::Mounted::new(&cd, identity, &staged.key);
            if let Some(source) = file {
                self.disc_reports.insert(source.clone(), mounted.badge());
            }
            mounted
        });
        let cd = cd.or_else(|| staged_disc(staged));
        self.publish_launch(staged, cd.is_some());
        (cd, staged_mdplus(staged), xband)
    }

    fn publish_launch(&mut self, staged: &launch::Staged, has_disc: bool) {
        if let Some(neo) = staged.neo_symbols() {
            self.debugger.set_symbols(neo.symbols());
            self.debugger
                .symbol_diagnostics
                .clone_from(&neo.diagnostics);
        } else if let Some((symbols, diagnostics)) = staged.pce_symbols() {
            self.debugger.set_pce_symbols(symbols);
            self.debugger.symbol_diagnostics = diagnostics.to_vec();
        } else if let Some((symbols, diagnostics)) = staged.gba_symbols() {
            self.debugger.set_gba_symbols(symbols);
            self.debugger.symbol_diagnostics = diagnostics.to_vec();
        } else if let Some((symbols, diagnostics)) = staged.ngp_symbols() {
            self.debugger.set_ngp_symbols(symbols);
            self.debugger.symbol_diagnostics = diagnostics.to_vec();
        } else if let Some(symbols) = staged.a5200_symbols() {
            self.debugger.clear_symbols();
            self.debugger.set_a5200_symbols(symbols);
            if let Some(messages) = staged.a5200_symbol_diagnostics() {
                self.debugger.symbol_diagnostics = messages.to_vec();
            }
        } else if let Some(sidecars) = staged.pcfx_symbols() {
            self.debugger
                .set_v810_symbols(top_session::PCFX_V810, &sidecars.symbols);
            self.debugger
                .symbol_diagnostics
                .clone_from(&sidecars.diagnostics);
        } else if !has_disc && let Some(md) = staged.md() {
            self.debugger.set_symbols(md.symbols.symbols());
            self.debugger
                .symbol_diagnostics
                .clone_from(&md.symbols.diagnostics);
        } else {
            self.debugger.clear_symbols();
            if let Some(messages) = staged.atari_symbol_diagnostics() {
                self.debugger.symbol_diagnostics = messages.to_vec();
            }
        }
        if let Some(message) = staged.vb_pack_notice() {
            self.notify(message, 9.);
        }
        let _publish = staged.trace.step("publish_library");
        self.publish_library();
    }

    /// Runtime options for a new session. `(takes_controllers, audible)` is
    /// its focus from the start, so a compare screen that is not active
    /// never reads the controllers or plays a sample.
    pub(super) fn start_options(
        &mut self,
        staged: &launch::Staged,
        (takes_controllers, audible): (bool, bool),
    ) -> (RuntimeOptions, Option<SdlAudio>, super::compare::Gate) {
        let _options = staged.trace.step("input_and_runtime_options");
        let mut audio_config = self.audio_config;
        audio_config.output = self.config.settings.master_volume;
        audio_config.output.muted |= !audible;
        let layout = if staged.is_libretro() {
            input::Layout::Libretro
        } else {
            super::controls::input_layout_or_default(Some(staged.hardware_family()))
        };
        let gate = super::compare::open_gate();
        gate.set_open(takes_controllers);
        let bindings = crate::library::launch_bindings(
            self.binding_layer(layout, Some(&staged.key)),
            staged.is_linked(),
        );
        let mut input = if self.forming.is_some() {
            // The bench reads the controllers for its seats.
            Input::for_layout(self.input.clone(), bindings, layout)
        } else {
            let gated =
                super::compare::Gated::new(self.input.clone(), gate.clone(), self.gates.clone());
            Input::for_layout(gated, bindings, layout)
        };
        input.set_profiles(super::input_profiles::bindings(
            &self.config.settings,
            &staged.key,
        ));
        if !staged.is_libretro() {
            let family = staged.hardware_family();
            let runtime = self.families.iter().find(|(listed, _)| *listed == family);
            input = input.declares(runtime.map_or_else(Declares::default, |(_, of)| of.declares()));
            input.set_discrete_board(matches!(
                staged.family,
                top_content::Family::Sc3000 | top_content::Family::Sg1000
            ));
            if staged.is_linked() {
                input = input.with_linked_game_gears();
            }
            if staged.is_pbc() {
                input = input.with_power_base_converter();
            }
        }
        let mut options = RuntimeOptions {
            input: Some(input),
            audio: audio_config,
            playback: playback::config(&self.config.settings),
            meganet_server: self
                .config
                .settings
                .options
                .get(top_runtime::meganet::SERVER_OPTION)
                .cloned(),
            frame_wake: self.frame_wake.clone(),
            ..RuntimeOptions::default()
        };
        let audio = if let Some(forming) = &mut self.forming {
            options.bench = forming.place(&self.config.settings, staged);
            forming.take_audio()
        } else {
            self.start_game_audio(staged, &mut options)
        };
        (options, audio, gate)
    }

    fn install_game(&mut self, mut running: Running, svp_cartridge_boot: bool) {
        let trace = running.load_trace.clone();
        self.presenter.load_trace = trace.clone();
        let slots_span = trace.step("savestate_slots");
        for number in 1..=10 {
            let slot = SlotNumber::new(number).expect("ten slots");
            match slots::Slot::read(&running.slot_path(slot)) {
                Ok(image) => running.slots[slot.index()] = image,
                Err(error) => self.report(error),
            }
        }
        drop(slots_span);
        if self.shell.library.view.performance {
            self.performance = Some(performance::History::default());
        }
        // An empty console has no library entry. Its translated menu label
        // must never become the path of a recently played game (ADR-0066 B8).
        let menu_start = running.no_disc && top_runtime::family::starting(running.family).is_some();
        let played =
            (!menu_start && !launch::jag::game_key(&running.key)).then(|| running.locator.clone());
        let tdo = running.is_tdo();
        if running.family == top_content::Family::Jaguar {
            self.invalidate_library_details();
        }
        if let Some(source) = running.locator.file()
            // A dual-listed ZIP has one play timestamp. Remember which
            // launch target owns it for Recently played and Continue.
            && (!self.library.settled(source) || top_runtime::content_key::is_neogeo_set(&running.key))
            && let Some(system) = super::settings_ui::listed_system(&running)
        {
            self.library_meta.ran_as(source, system);
        }
        self.game = Some(running);
        // ADR-0067 §4.2 H11: start in typing mode when opted in for a device.
        if let Some(entry) = self.typing_devices().into_iter().find(|entry| entry.start) {
            self.set_typing(Some(entry.device.path));
        }
        self.read_watch_list();
        if tdo {
            self.refresh_tdo_title();
            let _systems = trace.step("update_library_systems");
            self.update_library_systems();
        }
        // The library's Continue playing and the living room order by the
        // last start (UX-D2).
        if let Some(played) = played {
            let _played = trace.step("library_meta_played");
            self.library_meta
                .played(&played, super::library_meta::now());
        }
        if self.compare.is_some() {
            let _focus = trace.step("compare_focus");
            self.apply_compare_focus();
        }
        if self.config.settings.save_diagnostic_logs {
            let log_span = trace.step("enable_diagnostic_log");
            self.enable_diagnostic_log();
            drop(log_span);
            let _reports = trace.step("load_report_logs");
            self.load_report_logs();
        }
        let publish_span = trace.step("publish_library");
        self.publish_library();
        drop(publish_span);
        if let Some(gdb) = self.gdb
            && let Some(game) = &self.game
        {
            let _gdb = trace.step("gdb_start");
            let mut config = gdb.config;
            if game.input_layout() == top_runtime::input::Layout::PcEngine
                || game.family == top_content::Family::Atari7800
            {
                config.allow_writes = gdb.pce_writes;
            }
            match game.core.runtime.start_gdb(gdb.addr, config) {
                Ok(bound) => {
                    let _ = writeln!(io::stdout().lock(), "gdb: listening on {bound}");
                    self.diagnostic_as(
                        Level::Info,
                        Area::Network,
                        format_args!("gdb: listening on {bound}"),
                    );
                }
                Err(top_runtime::CommandError::Debug(top_host_api::DebugError::Unsupported)) => {
                    self.report("This session does not expose a GDB target.");
                }
                Err(top_runtime::CommandError::Io(error)) => {
                    self.report(format!("GDB stub failed on {}: {error}", gdb.addr));
                }
                Err(error) => {
                    self.report(format!("GDB stub failed on {}: {error:?}", gdb.addr));
                }
            }
        }
        if svp_cartridge_boot {
            self.notify(
                "SVP internal ROM missing. Running without it. Choose the ROM in Settings → BIOS to use it at the next start.".into(),
                6.,
            );
        }
        let _shader = trace.step("refresh_shader");
        self.refresh_shader();
    }

    /// Pause the running game and write its save, so stopping it later
    /// loses nothing. Returns whether to resume it if the new file does
    /// not start: whether it was running once the commands already sent
    /// to it, such as the player's Pause, Resume or frame step, took
    /// effect. A failed write leaves it as it was.
    fn hold(&mut self) -> io::Result<bool> {
        let _hold = self.load_trace.step("hold_and_flush_previous");
        let Some(game) = &mut self.game else {
            return Ok(false);
        };
        let reply = game.core.runtime.hold()?;
        #[cfg(test)]
        if let Some(then) = self.after_hold_sent.take() {
            then(&game.core.runtime);
        }
        // The core may wait for room in the event queue before it reaches
        // the hold, so keep draining while waiting.
        let mut events = Vec::new();
        #[cfg(test)]
        let limit = self.patience;
        #[cfg(not(test))]
        let limit = Some(PATIENCE);
        let asked = Instant::now();
        let result = loop {
            match reply.recv_timeout(Duration::from_millis(2)) {
                Ok(result) => break result,
                Err(mpsc::RecvTimeoutError::Timeout)
                    if limit.is_some_and(|patience| asked.elapsed() > patience) =>
                {
                    // If the core goes on after all, it takes the hold first.
                    if !game.paused() {
                        let _ = game.send_pause(Command::Resume, false);
                    }
                    break Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "The running game did not respond.",
                    ));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => game.core.drain(&mut events),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    break Err(io::Error::new(
                        io::ErrorKind::BrokenPipe,
                        "core thread disconnected",
                    ));
                }
            }
        };
        // Replies to what the player asked before the hold, such as a slot
        // save, belong to this game: take them while it still runs here.
        game.core.drain(&mut events);
        for event in events {
            self.event(event);
        }
        result
    }

    /// Let a held game run again when it was running before.
    pub(super) fn release(&mut self, resume: bool) {
        if resume
            && let Some(game) = &mut self.game
            && let Err(error) = game.send_pause(Command::Resume, false)
        {
            self.report(error);
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "Route each kind of refusal to its page."
    )]
    pub(super) fn refused(&mut self, mut refusal: launch::Refusal) {
        self.load_trace.finish("refused");
        // Every choice below is about a file.
        let file = refusal.locator.file().cloned();
        if let Some((choice, source)) = refusal.disc_choice.take().zip(file.clone()) {
            self.log_launch(format_args!(
                "Launch waiting for a disc choice: {} kind={}: {}",
                refusal.locator,
                refusal.problem.log_kind(),
                refusal.problem.summary
            ));
            self.disc_prompt = Some((source, *choice, *refusal.problem));
            return;
        }
        if let Some((choice, source)) = refusal.lynx_geometry.take().zip(file.clone()) {
            self.log_launch(format_args!(
                "Launch waiting for a Lynx geometry choice: {} kind={}: {}",
                refusal.locator,
                refusal.problem.log_kind(),
                refusal.problem.summary
            ));
            self.lynx_geometry_prompt = Some((source, *choice, *refusal.problem));
            return;
        }
        if let Some((choice, source)) = refusal.a5200_scheme.take().zip(file.clone()) {
            self.log_launch(format_args!(
                "Launch waiting for an Atari 5200 cartridge type: {} kind={}: {}",
                refusal.locator,
                refusal.problem.log_kind(),
                refusal.problem.summary
            ));
            self.a5200_scheme_prompt = Some((source, *choice, *refusal.problem));
            return;
        }
        if let Some((choice, source)) = refusal.a8_type.take().zip(file.clone()) {
            self.log_launch(format_args!(
                "Launch waiting for an Atari XEGS cartridge type: {} kind={}: {}",
                refusal.locator,
                refusal.problem.log_kind(),
                refusal.problem.summary
            ));
            self.a8_type_prompt = Some((source, *choice, *refusal.problem));
            return;
        }
        if let Some((choice, source)) = refusal.libretro_choice.take().zip(file.clone()) {
            self.log_launch(format_args!(
                "Launch waiting for a libretro core choice: {} (.{}, {} cores)",
                refusal.locator,
                choice.extension,
                choice.candidates.len()
            ));
            self.open_libretro_picker(
                source,
                choice.extension,
                &choice.candidates,
                choice.preloaded,
            );
            return;
        }
        if let Some((choice, source)) = refusal.nes_board.take().zip(file.clone()) {
            self.log_launch(format_args!(
                "Launch waiting for a NES board choice: {} kind={}: {}",
                refusal.locator,
                refusal.problem.log_kind(),
                refusal.problem.summary
            ));
            self.nes_board_prompt = Some((source, *choice, *refusal.problem));
            return;
        }
        if let Some((prompt, source)) = refusal.a7800_board.take().zip(file.clone()) {
            self.log_launch(format_args!(
                "Launch waiting for an Atari 7800 layout choice: {} kind={}: {}",
                refusal.locator,
                refusal.problem.log_kind(),
                refusal.problem.summary
            ));
            self.a7800_board_prompt = Some((source, *prompt, *refusal.problem));
            return;
        }
        if let Some((key, source)) = refusal.pce_order.take().zip(file.clone()) {
            self.log_launch(format_args!(
                "Launch waiting for a HuCard bit order: {}",
                refusal.locator
            ));
            self.pce_order_prompt = Some((source, key.into()));
            return;
        }
        let bios = refusal.problem.firmware;
        let bios_system = refusal
            .problem
            .firmware_system
            .unwrap_or(top_ui::game_list::System::MegaDrive);
        if let Some(key) = &refusal.key {
            self.know(key, &refusal.locator);
        }
        self.cartridge_page = None;
        let action = refusal
            .key
            .as_ref()
            .filter(|_| refusal.choose_system)
            .map(|key| {
                (
                    key.clone(),
                    self.title_of(&refusal.locator),
                    CartridgeChoice::System,
                )
            });
        self.refuse(*refusal.locator, refusal.key, *refusal.problem);
        if bios && let Some(dialog) = &mut self.dialog {
            dialog.cartridge_action = Some((
                String::new(),
                String::new(),
                CartridgeChoice::Bios(bios_system),
            ));
        }
        if let Some(action) = action
            && let Some(dialog) = &mut self.dialog
        {
            dialog.cartridge_action = Some(action);
        }
    }
    pub(super) fn close(&mut self) -> io::Result<()> {
        self.finish_movie();
        self.input.release_typing();
        let two = self.starting_two.take();
        if two.is_some() {
            self.queued = None;
            self.abandon_bench();
        }
        // Dropped on return, after the game below.
        let abandoned = self.take_start("closed");
        if abandoned.is_some() {
            self.abandon_bench();
            self.achievements.unload_game();
        }
        if self.loading.is_some()
            || self.import.is_some()
            || self.mdplus_import.is_some()
            || self.mdplus_prompt.is_some()
        {
            self.load_trace.finish("closed");
        }
        if let Some(load) = &self.loading {
            self.log_launch(format_args!(
                "Launch abandoned (closed): {}",
                load.locator()
            ));
        }
        if let Some(game) = &mut self.game {
            game.load_trace.finish("closed");
        }
        self.loading = None;
        // The quick menu, the background session and the pause they hold
        // end with the game (UX-A4).
        self.session.reset();
        self.disc_prompt = None;
        self.lynx_geometry_prompt = None;
        self.a5200_scheme_prompt = None;
        self.a5200 = super::a5200::A5200Desk::default();
        self.screen_overlay = super::screen_overlay::ScreenOverlayDesk::default();
        self.a8_type_prompt = None;
        self.console_panel.close();
        self.start_hint = super::declared_controls::StartHint::default();
        self.drop_card_rows();
        self.clocks = super::game_clock::Clocks::default();
        self.nes_board_prompt = None;
        self.pce_order_prompt = None;
        self.a7800_board_prompt = None;
        self.import = None;
        self.mdplus_failure = None;
        self.mdplus_prompt = None;
        self.mdplus_import = None;
        self.hack_browser = None;
        self.stop_recording();
        self.performance = None;
        self.show_debugger = false;
        self.keep_watch_list();
        self.vdp_viewers.close_all();
        self.events = top_ui::events::Viewer::default();
        self.debugger = Debugger::default();
        self.presenter.picture.set(None);
        self.presenter.video_rotation = top_gfx::Rotation::R0;
        self.presenter.mars_view = top_host_api::S32xView::default();
        self.presenter.gg_view = top_ui::shell::GgView::SideBySide;
        self.presenter.neogeo_crop_304 = false;
        self.libretro.close_picker();
        self.link_prompt = None;
        self.link_picker = None;
        self.xband_prompt = None;
        self.xband_file_picker = None;
        self.tape_picker = None;
        self.patch_file = None;
        self.reset_movie_ui();
        self.game.take().map_or(Ok(()), |mut game| {
            // A game-only preset must release the window for library HDR.
            self.refresh_shader();
            let was_ngcd = game.ngcd;
            if game.is_tdo() {
                self.update_library_systems();
            }
            let closed = if let Some(log) = game.core.diagnostic_log.take() {
                if let Some(line) = game.input_latency.finish() {
                    log.detail(format_args!("{line}"));
                }
                let (mut status, closed) = self.stop_game(game.core.runtime, &game.files.save);
                status.dropped_frames = game.core.frames.dropped();
                let outcome = if let Err(error) = &closed {
                    log.detail(format_args!("Runtime shutdown failed: {error}"));
                    "runtime stopped with an error"
                } else {
                    "closed"
                };
                if let Err(error) = game.diagnostic_run.finish(&status, outcome) {
                    self.report(format!("Could not finish the diagnostic log: {error}"));
                }
                closed
            } else {
                self.stop_game(game.core.runtime, &game.files.save).1
            };
            if was_ngcd {
                self.bios.invalidate_ngcd_status();
            }
            self.library_data.check_saves();
            self.invalidate_library_details();
            closed
        })
    }
}

/// The path of a file opened as a whole, not as one member of an archive.
pub(super) fn whole_file(locator: &Locator) -> Option<std::path::PathBuf> {
    locator
        .file()
        .filter(|file| file.member.is_none())
        .map(|file| file.path.clone())
}

/// The disc a staged launch mounts by itself, with no attached companion
/// disc: a Mega CD, 32X CD, Neo Geo CD or Mega LD boot.
#[allow(clippy::too_many_lines)] // One reading per disc system.
pub(super) fn staged_disc(staged: &launch::Staged) -> Option<super::disc::Mounted> {
    let sega_cd = || {
        staged.sega_cd().map(|media| super::disc::Mounted {
            reading: top_ui::shell::DiscReading {
                kind: if staged.is_x32cd() {
                    top_ui::shell::DiscKind::X32Cd {
                        exact: !staged.x32cd_play(),
                    }
                } else {
                    top_ui::shell::DiscKind::MegaCd
                },
                video_fault: false,
                tray: None,
                titles: media.disc_titles().to_vec(),
                short: media.short_status(),
                detail: staged.board.full.clone(),
            },
            slot_dir: staged.mode1_slot_dir().unwrap_or_default().into(),
            warnings: false,
            targets: staged.disc_targets.clone(),
            x32cd: staged.is_x32cd(),
        })
    };
    let ngcd = || {
        staged.ngcd_titles().map(|titles| super::disc::Mounted {
            reading: top_ui::shell::DiscReading {
                kind: top_ui::shell::DiscKind::NeoGeoCd,
                video_fault: false,
                tray: None,
                titles: titles.to_vec(),
                short: staged.board.short.clone(),
                detail: staged.board.full.clone(),
            },
            slot_dir: String::new(),
            warnings: false,
            targets: Vec::new(),
            x32cd: false,
        })
    };
    let mld = || {
        staged.mld().map(|media| super::disc::Mounted {
            reading: top_ui::shell::DiscReading {
                kind: top_ui::shell::DiscKind::MegaLd,
                video_fault: false,
                tray: None,
                titles: media.titles.clone(),
                short: staged.board.short.clone(),
                detail: staged.board.full.clone(),
            },
            slot_dir: String::new(),
            warnings: false,
            targets: Vec::new(),
            x32cd: false,
        })
    };
    let tdo = || {
        staged.tdo_titles().map(|titles| super::disc::Mounted {
            reading: top_ui::shell::DiscReading {
                kind: top_ui::shell::DiscKind::Tdo,
                video_fault: false,
                tray: None,
                titles: titles.to_vec(),
                short: staged.board.short.clone(),
                detail: staged.board.full.clone(),
            },
            slot_dir: String::new(),
            warnings: false,
            targets: Vec::new(),
            x32cd: false,
        })
    };
    // Mounted even without a disc: the menus and the debugger read the
    // machine from the disc kind.
    let pcfx = || {
        staged.pcfx().map(|(titles, fxbmp)| super::disc::Mounted {
            reading: top_ui::shell::DiscReading {
                kind: top_ui::shell::DiscKind::PcFx { fxbmp },
                video_fault: false,
                tray: None,
                titles: titles.to_vec(),
                short: staged.board.short.clone(),
                detail: staged.board.full.clone(),
            },
            slot_dir: String::new(),
            warnings: false,
            targets: Vec::new(),
            x32cd: false,
        })
    };
    let psx = || {
        staged.psx_titles().map(|titles| super::disc::Mounted {
            reading: top_ui::shell::DiscReading {
                kind: top_ui::shell::DiscKind::Psx,
                video_fault: false,
                tray: None,
                titles: titles.to_vec(),
                short: staged.board.short.clone(),
                detail: staged.board.full.clone(),
            },
            slot_dir: String::new(),
            warnings: false,
            targets: Vec::new(),
            x32cd: false,
        })
    };
    let dc = || {
        staged.dc_titles().map(|titles| super::disc::Mounted {
            reading: top_ui::shell::DiscReading {
                kind: top_ui::shell::DiscKind::Dc,
                video_fault: false,
                tray: None,
                titles: titles.to_vec(),
                short: staged.board.short.clone(),
                detail: staged.board.full.clone(),
            },
            slot_dir: String::new(),
            warnings: false,
            targets: Vec::new(),
            x32cd: false,
        })
    };
    let fds = || {
        staged.fds_titles().map(|titles| super::disc::Mounted {
            reading: top_ui::shell::DiscReading {
                kind: top_ui::shell::DiscKind::Fds,
                video_fault: false,
                tray: None,
                titles: titles.to_vec(),
                short: titles
                    .first()
                    .cloned()
                    .unwrap_or_else(|| staged.board.short.clone()),
                detail: staged.board.full.clone(),
            },
            slot_dir: String::new(),
            warnings: false,
            targets: Vec::new(),
            x32cd: false,
        })
    };
    sega_cd()
        .or_else(ngcd)
        .or_else(mld)
        .or_else(tdo)
        .or_else(pcfx)
        .or_else(psx)
        .or_else(dc)
        .or_else(fds)
}

/// The MD+ cartridge state a staged launch mounts.
pub(super) fn staged_mdplus(staged: &launch::Staged) -> Option<super::mdplus::Mounted> {
    staged
        .mdplus
        .as_ref()
        .map(|(media, firmware)| super::mdplus::Mounted::new(media, *firmware))
        .or_else(|| {
            staged
                .mdplus_off
                .as_deref()
                .map(super::mdplus::Mounted::off)
        })
}
