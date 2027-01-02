// SPDX-License-Identifier: MPL-2.0
//! Resolve a preference without rewriting unsupported or legacy values (ADR-0076 §6).

use super::{BTreeMap, Config, ConfigWarning};
use crate::execution::{profile_key, profiles, requested};
use top_families::System;
use top_host_api::{ExecutionProfile, JAG_EXECUTION_PROFILE_KEY};
use top_session::{TDO_EXECUTION_KEY, X32CD_PROFILE_KEY};

fn legacy_key(system: System) -> Option<&'static str> {
    match system {
        System::Jaguar | System::JaguarCd => Some(JAG_EXECUTION_PROFILE_KEY),
        System::Tdo => Some(TDO_EXECUTION_KEY),
        System::X32Cd => Some(X32CD_PROFILE_KEY),
        _ => None,
    }
}

// None of the previous Play schedules has qualified. A later *different*
// Play implementation must not give an old preference a new meaning.
fn stored<'a>(layer: &'a BTreeMap<String, String>, system: System, key: &str) -> Option<&'a str> {
    if let Some(value) = layer.get(key) {
        return Some(value);
    }
    layer.get(legacy_key(system)?).map(|_| "exact")
}

impl Config {
    /// Whether an option chooses an execution profile, for any system and also
    /// with a key of an older version.
    #[must_use]
    pub fn is_profile_key(key: &str) -> bool {
        key.strip_prefix("execution_profile")
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            || [
                JAG_EXECUTION_PROFILE_KEY,
                TDO_EXECUTION_KEY,
                X32CD_PROFILE_KEY,
            ]
            .contains(&key)
    }

    /// Drop the choices stored for single games, so that the system's choice
    /// decides. For a launch that names its profile, on its own copy.
    pub fn forget_game_profiles(&mut self) {
        for layer in self.game_options.values_mut() {
            layer.retain(|key, _| !Self::is_profile_key(key));
        }
    }

    /// Choices that Settings and the desktop banner may offer on this hardware.
    #[must_use]
    pub fn profile_ceiling(&self, system: System, game: Option<&str>) -> ExecutionProfile {
        let strict = game
            .and_then(|key| self.game_options.get(key))
            .and_then(|layer| layer.get("md_strict_video"))
            .or_else(|| self.options.get("md_strict_video"));
        if matches!(system, System::S32x | System::X32Cd) && strict.is_some_and(|s| s == "on") {
            ExecutionProfile::Exact
        } else {
            crate::execution::game_limit(system, game)
        }
    }

    /// Resolve the requested constructor before hardware preflight. In
    /// particular a conflict with strict video must reach the 32X launcher
    /// so it can refuse the combination instead of silently changing boards.
    #[must_use]
    pub fn launch_profile(&self, system: System, game: &str) -> ExecutionProfile {
        self.execution_profile(
            system,
            Some(game),
            crate::execution::game_limit(system, Some(game)),
        )
    }

    /// Resolve the game before the system. An unsupported winner means
    /// Exact even when a lower layer has a usable lighter choice.
    #[must_use]
    pub fn execution_profile(
        &self,
        system: System,
        game: Option<&str>,
        ceiling: ExecutionProfile,
    ) -> ExecutionProfile {
        self.resolve_profile(system, game, &profiles(system, ceiling))
    }

    fn resolve_profile(
        &self,
        system: System,
        game: Option<&str>,
        available: &[ExecutionProfile],
    ) -> ExecutionProfile {
        let key = profile_key(system);
        let preference = game
            .and_then(|game| self.game_options.get(game))
            .and_then(|layer| stored(layer, system, &key))
            .or_else(|| stored(&self.options, system, &key));
        available
            .iter()
            .copied()
            .find(|profile| Some(profile.key()) == preference)
            .unwrap_or_default()
    }

    /// Includes a legacy override so Settings can return it to inheritance.
    #[must_use]
    pub fn has_game_profile(&self, system: System, game: &str) -> bool {
        self.game_options
            .get(game)
            .is_some_and(|layer| stored(layer, system, &profile_key(system)).is_some())
    }

    /// Edit only an available preference. A game can also return to the
    /// system setting, explicitly retiring its legacy override.
    pub fn set_launch_profile(
        &mut self,
        system: System,
        game: Option<&str>,
        ceiling: ExecutionProfile,
        choice: Option<ExecutionProfile>,
    ) -> bool {
        if choice.is_some_and(|choice| !profiles(system, ceiling).contains(&choice)) {
            return false;
        }
        let key = profile_key(system);
        if let Some(choice) = choice {
            let layer = match game {
                Some(game) => self.game_options.entry(game.into()).or_default(),
                None => &mut self.options,
            };
            layer.insert(key, choice.key().into());
        } else if let Some(game) = game {
            if let Some(layer) = self.game_options.get_mut(game) {
                layer.remove(&key);
                if let Some(legacy) = legacy_key(system) {
                    layer.remove(legacy);
                }
                if layer.is_empty() {
                    self.game_options.remove(game);
                }
            }
        } else {
            return false;
        }
        true
    }

    #[must_use]
    pub fn profile_muted(&self, system: System) -> bool {
        self.do_not_ask_profile_downgrade.get(system.info().key) == Some(&true)
    }

    pub fn set_profile_muted(&mut self, system: System, muted: bool) {
        let key = system.info().key;
        if muted {
            self.do_not_ask_profile_downgrade.insert(key.into(), true);
        } else {
            self.do_not_ask_profile_downgrade.remove(key);
        }
    }
}

pub(super) fn warn(config: &Config, warnings: &mut Vec<ConfigWarning>) {
    let mut seen = std::collections::BTreeSet::new();
    for (key, value) in config
        .options
        .iter()
        .chain(config.game_options.values().flatten())
    {
        if value == "exact" {
            continue;
        }
        let unsupported = match key.as_str() {
            JAG_EXECUTION_PROFILE_KEY | TDO_EXECUTION_KEY | X32CD_PROFILE_KEY => true,
            _ => key
                .strip_prefix("execution_profile.")
                .and_then(System::from_key)
                .is_some_and(|system| requested(system, ExecutionProfile::Fast, value).is_none()),
        };
        if unsupported && seen.insert((key, value)) {
            warnings.push(ConfigWarning::UnsupportedProfile {
                key: key.clone(),
                value: value.clone(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigFile;
    use ExecutionProfile::{Exact, Fast, Play};
    use System::{Jaguar, JaguarCd, S32x, Tdo, X32Cd};

    #[test]
    fn launch_settings_and_suggestions_share_constructor_and_strict_hardware_limits() {
        let mut config = Config::default();
        for system in [Jaguar, JaguarCd, Tdo, S32x, X32Cd] {
            assert_eq!(config.profile_ceiling(system, None), Fast);
            assert_eq!(profiles(system, Fast), [Exact, Fast]);
            assert_eq!(profiles(system, Play), [Exact]);
            assert_eq!(profiles(system, Exact), [Exact]);
            assert_eq!(requested(system, Fast, "play"), None);
            assert_eq!(requested(system, Fast, "fast"), Some(Fast));
            assert_eq!(config.launch_profile(system, "g"), Exact);
            assert!(config.set_launch_profile(system, None, Fast, Some(Fast)));
        }
        config.options.insert("md_strict_video".into(), "on".into());
        config
            .game_options
            .entry("g".into())
            .or_default()
            .insert("md_strict_video".into(), "off".into());
        for system in [S32x, X32Cd] {
            assert_eq!(config.profile_ceiling(system, None), Exact);
            assert_eq!(config.profile_ceiling(system, Some("g")), Fast);
            assert_eq!(
                requested(system, config.profile_ceiling(system, None), "fast"),
                None
            );
            // Keep the conflict for preflight to refuse.
            assert_eq!(config.launch_profile(system, "strict"), Fast);
        }
        for system in [Tdo, Jaguar, JaguarCd] {
            assert_eq!(config.profile_ceiling(system, None), Fast);
        }
    }

    #[test]
    fn fresh_files_default_to_exact_and_reject_unavailable_explicit_requests() {
        let dir = tempfile::tempdir().unwrap();
        let file = ConfigFile::open_desktop(dir.path().join("config.toml")).unwrap();
        assert!(file.warnings().is_empty());
        for &system in System::CATALOG {
            assert_eq!(
                file.settings.execution_profile(system, Some("g"), Fast),
                Exact
            );
            assert_eq!(requested(system, Fast, "exact"), Some(Exact));
            assert_eq!(requested(system, Exact, "play"), None);
            assert_eq!(requested(system, Fast, "unknown"), None);
            assert!(!file.settings.profile_muted(system));
        }
    }

    #[test]
    fn unsupported_legacy_and_new_choices_survive_a_desktop_save_with_warnings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(
            &path,
            r#"
[options]
jag_execution_profile = "play"
tdo_execution = "play"
32xcd_profile = "play"
"execution_profile.sega.32x" = "future"
[game_options.sample]
tdo_execution = "play"
"#,
        )
        .unwrap();
        let mut file = ConfigFile::open_desktop(path.clone()).unwrap();
        assert_eq!(file.warnings().len(), 4);
        for system in [Jaguar, JaguarCd, Tdo, S32x, X32Cd] {
            assert_eq!(
                file.settings
                    .execution_profile(system, Some("sample"), Fast),
                Exact
            );
        }
        file.settings.set_profile_muted(S32x, true);
        file.save().unwrap();
        let mut reopened = ConfigFile::open_desktop(path.clone()).unwrap();
        assert_eq!(reopened.settings.options, file.settings.options);
        assert_eq!(
            reopened.settings.game_options["sample"][TDO_EXECUTION_KEY],
            "play"
        );
        assert!(reopened.settings.profile_muted(S32x));
        assert!(!reopened.settings.profile_muted(X32Cd));
        reopened.settings.set_profile_muted(X32Cd, true);
        reopened.settings.set_profile_muted(S32x, false);
        reopened.save().unwrap();
        let last = ConfigFile::open_desktop(path).unwrap();
        assert!(!last.settings.profile_muted(S32x));
        assert!(last.settings.profile_muted(X32Cd));
        assert_eq!(last.settings.options, file.settings.options);
    }

    #[test]
    fn game_and_system_preferences_are_independent_across_heavy_boards() {
        let systems = [S32x, X32Cd, Tdo, Jaguar, JaguarCd];
        for system in systems {
            let mut config = Config::default();
            assert!(config.set_launch_profile(system, None, Fast, Some(Fast)));
            for other in systems {
                let expected = if other == system { Fast } else { Exact };
                assert_eq!(config.launch_profile(other, "g"), expected);
            }
            assert!(config.set_launch_profile(system, Some("g"), Fast, Some(Exact)));
            assert_eq!(config.launch_profile(system, "g"), Exact);
            assert_eq!(config.launch_profile(system, "other"), Fast);
            assert!(!config.set_launch_profile(system, Some("g"), Fast, Some(Play)));
            assert_eq!(config.launch_profile(system, "g"), Exact);
            assert!(config.set_launch_profile(system, Some("g"), Fast, None));
            assert!(!config.has_game_profile(system, "g"));
            assert_eq!(config.launch_profile(system, "g"), Fast);
            if let Some(legacy) = legacy_key(system) {
                config
                    .game_options
                    .entry("g".into())
                    .or_default()
                    .insert(legacy.into(), "play".into());
                assert_eq!(config.launch_profile(system, "g"), Exact);
                assert!(config.set_launch_profile(system, Some("g"), Fast, Some(Fast)));
                assert_eq!(config.launch_profile(system, "g"), Fast);
                assert_eq!(config.game_options["g"][legacy], "play");
            }
        }
    }

    #[test]
    fn a_game_wins_before_validation_and_legacy_play_never_selects_a_new_schedule() {
        let mut config = Config::default();
        let available = [Exact, Play, Fast];
        let key = profile_key(Jaguar);
        config.options.insert(key.clone(), "play".into());
        let chosen = |config: &Config| config.resolve_profile(Jaguar, Some("g"), &available);
        assert_eq!(chosen(&config), Play);
        assert_eq!(
            config.resolve_profile(JaguarCd, Some("g"), &available),
            Exact
        );
        config
            .game_options
            .entry("g".into())
            .or_default()
            .insert(JAG_EXECUTION_PROFILE_KEY.into(), "play".into());
        assert_eq!(chosen(&config), Exact);
        for (value, expected) in [("fast", Fast), ("future", Exact), ("exact", Exact)] {
            config
                .game_options
                .get_mut("g")
                .unwrap()
                .insert(key.clone(), value.into());
            assert_eq!(chosen(&config), expected);
            assert_eq!(config.resolve_profile(Jaguar, None, &available), Play);
            assert_eq!(
                config.resolve_profile(Jaguar, Some("g"), &[Exact, Play]),
                Exact
            );
        }
    }
}
