// SPDX-License-Identifier: MPL-2.0
//! Launch preferences belong to the host. A cold start uses the ordinary
//! hold, durable flush and install sequence, with no checkpoint handoff.
use std::io;

use top_host_api::ExecutionProfile;
use top_i18n::t;
use top_runtime::{
    config::{Config, ConfigFile, ConfigWarning},
    execution::profiles,
    input::InputProvider,
};
use top_ui::{
    game_list::System,
    settings::{ExecutionEdit, ExecutionPage, profile_key_label, profile_label},
};

use super::{
    Desktop, Pending, recent_saves::ContinuePlaying, settings_ui::running_system, starting::After,
};

pub(super) fn warnings(file: &ConfigFile) -> Vec<String> {
    let locale = super::settings_ui::interface_locale(&file.settings.language);
    top_i18n::with_locale(&locale, || {
        file.warnings()
            .iter()
            .map(|warning| match warning {
                ConfigWarning::UnsupportedProfile { key, value } => {
                    t!(
                        "execution-fallback",
                        key = key.clone(),
                        profile = profile_key_label(value)
                    )
                }
                _ => warning.to_string(),
            })
            .collect()
    })
}

pub(super) struct Selection {
    system: System,
    game: String,
    pub(super) choice: ExecutionProfile,
    pub(super) expected: Option<top_host_api::ExecutionReport>,
}

// Only the wording depends on the system here. The runtime supplies the
// choices, including hardware restrictions and per-game limits.
fn fast_note(system: System) -> Option<&'static str> {
    match system {
        System::S32x => Some("execution-fast-note-s32x"),
        System::X32Cd => Some("execution-fast-note-x32cd"),
        System::Tdo => Some("execution-fast-note-tdo"),
        System::Jaguar | System::JaguarCd => Some("execution-fast-note-jag"),
        _ => None,
    }
}

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    pub(super) fn profile_locked(&self) -> bool {
        self.achievements.is_hardcore_active()
            || self.compare.is_some()
            || self.movie_file.is_some()
            || self.game.as_ref().is_some_and(|game| {
                let status = game.core.runtime.status();
                status.integrity
                    || status.movie.is_some()
                    || game.linked
                    || game.xband.is_some()
                    || game.pending.values().any(|p| {
                        matches!(
                            p,
                            Pending::Movie | Pending::MovieAtClose | Pending::EnableIntegrity
                        )
                    })
            })
    }

    pub(super) fn profile_page(&self, page: System, game: Option<&str>) -> Option<ExecutionPage> {
        let config = &self.config.settings;
        let running = self.game.as_ref().filter(|g| game == Some(g.key.as_str()));
        if running.is_some_and(|g| g.hosted.is_some()) {
            return None;
        }
        let system = if page == System::S32x
            && game.is_some_and(|key| crate::pairing::Mode1::exists(config, key))
        {
            System::X32Cd
        } else {
            page
        };
        let limit = config.profile_ceiling(system, game);
        let choices = profiles(system, limit);
        let muted = config.profile_muted(system);
        if choices.len() < 2 && !muted {
            return None;
        }
        Some(ExecutionPage {
            page,
            system,
            game: game.map(str::to_owned),
            choices,
            selected: config.execution_profile(system, game, limit),
            fast_note: fast_note(system).map(|id| self.bridge.locale().t(id)),
            inherited: game.is_some_and(|key| !config.has_game_profile(system, key)),
            locked: self.profile_locked(),
            running: running.is_some_and(|g| running_system(g) == system),
            muted,
        })
    }

    pub(super) fn edit_profile(&mut self, edit: ExecutionEdit) -> io::Result<()> {
        self.apply_profile(edit, None)
    }

    pub(super) fn apply_profile(
        &mut self,
        edit: ExecutionEdit,
        expected: Option<top_host_api::ExecutionReport>,
    ) -> io::Result<()> {
        match edit {
            ExecutionEdit::Mute(system, muted) => {
                let mut config = self.config.settings.clone();
                config.set_profile_muted(system, muted);
                self.save_profile(config)
            }
            ExecutionEdit::Choose {
                system,
                game,
                choice,
                restart,
            } => {
                if self.profile_locked() || self.starting.is_some() || self.loading.is_some() {
                    return Err(self.profile_locked_error());
                }
                let mut proposed = self.config.settings.clone();
                let limit = proposed.profile_ceiling(system, game.as_deref());
                if !proposed.set_launch_profile(system, game.as_deref(), limit, choice) {
                    let message = top_i18n::with_locale(self.bridge.locale(), || {
                        t!(
                            "execution-unavailable",
                            profile = profile_label(choice.unwrap_or_default())
                        )
                    });
                    return Err(io::Error::other(message));
                }
                if !restart {
                    return self.save_profile(proposed);
                }
                let (Some(game), Some(choice)) = (game, choice) else {
                    return Err(self.profile_locked_error());
                };
                self.restart_profile(
                    Selection {
                        system,
                        game,
                        choice,
                        expected,
                    },
                    &proposed,
                )
            }
        }
    }

    fn profile_locked_error(&self) -> io::Error {
        io::Error::other(self.bridge.locale().t("execution-locked"))
    }

    fn restart_profile(&mut self, selection: Selection, proposed: &Config) -> io::Result<()> {
        let Some(running) = self.game.as_ref().filter(|g| {
            g.key == selection.game
                && running_system(g) == selection.system
                && g.patched.is_none()
                && g.hosted.is_none()
        }) else {
            return Err(self.profile_locked_error());
        };
        let staged = self
            .stage_with_config(&running.locator, proposed)
            .map_err(|refusal| {
                io::Error::other(refusal.problem.message_in(self.bridge.locale()))
            })?;
        if staged.key != running.key
            || staged.is_libretro()
            || super::game_switch::staged_disc(&staged).is_some() != running.cd.is_some()
            || super::game_switch::staged_mdplus(&staged).is_some() != running.mdplus.is_some()
            || self.profile_locked()
        {
            return Err(self.profile_locked_error());
        }
        self.begin_launch();
        let launch = self.launch_id;
        self.switch(staged, None, None)?;
        let then = After::Profile(selection);
        if let Some(starting) = &mut self.starting {
            starting.then = then;
        } else {
            self.after_start(then, self.launch_id != launch);
        }
        Ok(())
    }

    pub(super) fn remember_profile(&mut self, selection: &Selection) {
        let mut config = self.config.settings.clone();
        let limit = config.profile_ceiling(selection.system, Some(&selection.game));
        if config.set_launch_profile(
            selection.system,
            Some(&selection.game),
            limit,
            Some(selection.choice),
        ) && let Err(error) = self.save_profile(config)
        {
            self.report(error);
        }
    }

    fn save_profile(&mut self, config: Config) -> io::Result<()> {
        let old = std::mem::replace(&mut self.config.settings, config);
        if let Err(error) = self.config.save() {
            self.config.settings = old;
            return Err(error);
        }
        self.invalidate_library_details();
        self.continue_playing = ContinuePlaying::default();
        self.shell.library.set_recent_saves([]);
        self.library_data.check_saves();
        Ok(())
    }
}

#[test]
fn fast_disclosures_name_the_effective_board_in_each_language() {
    assert_eq!(fast_note(System::MegaDrive), None);
    for tag in ["en-US", "de", "es", "ja", "pt-BR"] {
        let locale = top_i18n::LocaleSnapshot::for_tag(tag);
        for (system, board, detail) in [
            (System::S32x, "32X", "TAS/FRC"),
            (System::X32Cd, "32X CD", "TAS/FRC"),
            (System::Tdo, "3DO", "CEL"),
            (System::Jaguar, "Jaguar", "64"),
            (System::JaguarCd, "Jaguar CD", "64"),
        ] {
            let note = locale.t(fast_note(system).unwrap());
            assert!(
                note.contains(board) && note.contains(detail),
                "{tag}: {note}"
            );
            assert!(note.contains(&locale.t("execution-fast")), "{tag}: {note}");
        }
        assert!(locale.t("execution-fast-saving").contains("CPU"));
        assert!(
            locale
                .t("execution-debugger-requires-exact")
                .contains(&locale.t("execution-exact"))
        );
        assert!(
            locale
                .t("jaguar-launch-usage")
                .contains("[--execution-profile exact|fast]")
        );
    }
}
