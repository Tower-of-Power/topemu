// SPDX-License-Identifier: MPL-2.0
//! The execution profile that a launch asks for by name (ADR-0076).
//!
//! A settings file may hold a value that this machine does not offer, and the
//! game then opens in Accurate. A tool call has a caller who reads the reply,
//! so the same value is refused here.

use std::collections::BTreeMap;

use top_host_api::ExecutionProfile;
use top_mcp::{Machine, Result, ToolError};
use top_runtime::{
    config::Config,
    execution::{game_limit, profile_key, profiles, requested},
};
use top_ui::game_list::System;

/// Whether the call asks for a profile, also when it does so in a wrong way.
pub(super) fn named(options: &BTreeMap<String, String>) -> bool {
    options.keys().any(|key| Config::is_profile_key(key))
}

/// The profile in `options`, when the machine that opens offers it. `game` is
/// its settings key, as boards of one system can have fewer profiles.
pub(super) fn asked(
    options: &BTreeMap<String, String>,
    system: System,
    game: Option<&str>,
) -> Result<Option<ExecutionProfile>> {
    let own = profile_key(system);
    let limit = game_limit(system, game);
    let mut found = None;
    for (key, value) in options
        .iter()
        .filter(|(key, _)| Config::is_profile_key(key))
    {
        let problem = if *key != own {
            format!("`{key}` does not choose the profile of this game.")
        } else if let Some(profile) = requested(system, limit, value) {
            found = Some(profile);
            continue;
        } else {
            format!("`{value}` is not a profile of this game.")
        };
        let offered: Vec<_> = profiles(system, limit)
            .into_iter()
            .map(|profile| format!("{} ({})", profile.key(), name(profile)))
            .collect();
        return Err(ToolError(format!(
            "{problem} It opens as {}, where `{own}` takes {}.",
            system.info().label,
            offered.join(" or ")
        )));
    }
    Ok(found)
}

/// A hosted core has its own options and none of our profiles.
pub(super) fn refuse_hosted(options: &BTreeMap<String, String>) -> Result<()> {
    if named(options) {
        return Err(ToolError::new(
            "A hosted core has no execution profile. Remove the `execution_profile` option.",
        ));
    }
    Ok(())
}

/// The game must run in the profile that the call asked for.
pub(super) fn confirm(asked: Option<ExecutionProfile>, machine: &dyn Machine) -> Result<()> {
    let Some(asked) = asked else {
        return Ok(());
    };
    match machine.execution_profile() {
        Some(running) if running == asked => Ok(()),
        running => Err(ToolError(format!(
            "The game did not open in the profile `{}`. It opened in {}.",
            asked.key(),
            running.map_or("an unknown one", ExecutionProfile::key)
        ))),
    }
}

/// The English name in the interface.
const fn name(profile: ExecutionProfile) -> &'static str {
    match profile {
        ExecutionProfile::Exact => "Accurate",
        ExecutionProfile::Play => "Balanced",
        ExecutionProfile::Fast => "Fastest",
    }
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsString, fs, path::PathBuf};

    use serde_json::{Value, json};
    use tempfile::TempDir;
    use top_content::arcade::{CPS3_MARKER, MARKER};
    use top_mcp::Server;

    use super::super::movie::tests::call;
    use crate::launch::mars_fixture;

    const MARS: &str = "execution_profile.sega.32x";
    const ARCADE: &str = "execution_profile.arcade";

    /// A game next to the firmware and the settings of its server.
    struct Bench {
        folder: TempDir,
        game: PathBuf,
        settings: Option<PathBuf>,
    }

    impl Bench {
        fn mars() -> Self {
            let folder = tempfile::tempdir().unwrap();
            mars_fixture::install(folder.path());
            let game = folder.path().join("fixture.32x");
            fs::rename(folder.path().join("fixture.md"), &game).unwrap();
            Self {
                folder,
                game,
                settings: None,
            }
        }

        fn arcade(set: &str, marker: &[u8]) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let game = folder.path().join(set);
            fs::create_dir(&game).unwrap();
            fs::write(game.join("board.arc"), marker).unwrap();
            Self {
                folder,
                game,
                settings: None,
            }
        }

        fn with_settings(mut self, text: &str) -> Self {
            let path = self.folder.path().join("settings.toml");
            fs::write(&path, text).unwrap();
            self.settings = Some(path);
            self
        }

        fn server(&self) -> Server {
            let mut args: Vec<OsString> = vec!["--bios-dir".into(), self.folder.path().into()];
            if let Some(path) = &self.settings {
                args.extend(["--config".into(), path.into()]);
            }
            super::super::server(&args).unwrap()
        }

        /// The refusal, which must also leave no game open.
        fn refused(&self, key: &str, value: &str) -> String {
            let mut server = self.server();
            let error = call(
                &mut server,
                "session.load_rom",
                &json!({"path": self.game, "options": {key: value}}),
            )
            .unwrap_err();
            let open = call(&mut server, "session.list", &json!({})).unwrap();
            assert_eq!(open["count"], 0);
            error
        }

        /// The profile that both replies name.
        fn opened(&self, options: &Value) -> Value {
            let mut server = self.server();
            let loaded = call(
                &mut server,
                "session.load_rom",
                &json!({"path": self.game, "options": options}),
            )
            .unwrap();
            let info = call(&mut server, "session.info", &json!({})).unwrap();
            assert_eq!(loaded["execution_profile"], info["execution_profile"]);
            info["execution_profile"].clone()
        }
    }

    #[test]
    fn a_value_that_the_system_does_not_offer_is_refused_with_the_list() {
        let bench = Bench::mars();
        // `balanced` is no value at all. `play` is one of other systems.
        for value in ["balanced", "play"] {
            let error = bench.refused(MARS, value);
            assert!(error.contains(&format!("`{value}`")), "{error}");
            assert!(
                error.contains(&format!(
                    "`{MARS}` takes exact (Accurate) or fast (Fastest)."
                )),
                "{error}"
            );
        }
    }

    #[test]
    fn a_value_that_only_another_board_offers_is_refused() {
        let error = Bench::arcade("test_board", MARKER).refused(ARCADE, "play");
        assert!(
            error.contains(&format!("`{ARCADE}` takes exact (Accurate).")),
            "{error}"
        );
    }

    #[test]
    fn another_systems_key_and_the_old_keys_are_refused() {
        let bench = Bench::mars();
        for key in [
            "execution_profile.sega.32xcd",
            "execution_profile.toaster",
            "execution_profile",
            top_host_api::JAG_EXECUTION_PROFILE_KEY,
            top_session::TDO_EXECUTION_KEY,
            top_session::X32CD_PROFILE_KEY,
        ] {
            let error = bench.refused(key, "fast");
            assert!(error.contains(&format!("`{key}`")), "{error}");
            assert!(error.contains(&format!("`{MARS}` takes")), "{error}");
        }
    }

    #[test]
    fn the_xegs_and_a_hosted_core_refuse_a_profile_before_they_start() {
        let mut server = super::super::server(&[]).unwrap();
        let error = call(
            &mut server,
            "session.load_rom",
            &json!({"path": "-", "system": "a8", "options": {"execution_profile.atari.a8": "fast"}}),
        )
        .unwrap_err();
        assert!(
            error.contains("`execution_profile.atari.a8` takes exact (Accurate)."),
            "{error}"
        );
        let error = call(
            &mut server,
            "session.open",
            &json!({"path": "game.md", "system": "libretro", "core": "none", "options": {MARS: "fast"}}),
        )
        .unwrap_err();
        assert!(error.contains("hosted core"), "{error}");
    }

    #[test]
    fn the_replies_name_the_profile_that_runs() {
        let mars = Bench::mars();
        assert_eq!(mars.opened(&json!({})), "exact");
        assert_eq!(mars.opened(&json!({MARS: "exact"})), "exact");
        assert_eq!(mars.opened(&json!({MARS: "fast"})), "fast");
        let cabinet = Bench::arcade("cps3_test", CPS3_MARKER);
        assert_eq!(cabinet.opened(&json!({})), "exact");
        assert_eq!(cabinet.opened(&json!({ARCADE: "play"})), "play");
    }

    #[test]
    fn an_unusable_value_in_a_settings_file_still_opens_in_accurate() {
        for value in ["balanced", "play"] {
            let bench =
                Bench::mars().with_settings(&format!("[options]\n\"{MARS}\" = \"{value}\"\n"));
            assert_eq!(bench.opened(&json!({})), "exact");
            assert_eq!(bench.opened(&json!({MARS: "fast"})), "fast");
        }
    }

    #[test]
    fn the_call_wins_over_the_stored_choice_of_the_game() {
        let key = top_runtime::content_key::image(CPS3_MARKER);
        let bench = Bench::arcade("cps3_test", CPS3_MARKER).with_settings(&format!(
            "[options]\n\"{ARCADE}\" = \"play\"\n[game_options.\"{key}\"]\n\"{ARCADE}\" = \"exact\"\n"
        ));
        assert_eq!(bench.opened(&json!({})), "exact");
        assert_eq!(bench.opened(&json!({ARCADE: "play"})), "play");
    }
}
