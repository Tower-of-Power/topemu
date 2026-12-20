// SPDX-License-Identifier: MPL-2.0
//! Host-owned visual preferences shared by the library and the living room
//! (UX-C0 #1044): motion, interface scale, safe area and each game's
//! chosen backdrop. They live in the `[library_view]` table, which keeps
//! values unknown to this shell, so an existing config without these keys
//! reads as the defaults and is not rewritten until the player changes one.
//!
//! Keys:
//!
//! - `motion`: `"os"` (default), `"full"` or `"reduced"`.
//! - `ui_scale`: the 10-foot interface scale, `0.75..=2.0` (default 1).
//! - `safe_area`: the overscan margin fraction, `0..=0.1` (default 0).
//! - `[library_view.backdrops]`: `"<system>/<sha1>" = "<slot>"`, where the
//!   slot is a `MediaSlot` file stem (`front`, `back`, `title`, `shot-N`).
//!   A game on the default backdrop has no entry.
//!
//! OS reduced motion is read without `unsafe` and without new crates: the
//! `TOP_REDUCED_MOTION` environment variable first (`1`/`0`), then
//! `gsettings` on Linux (GNOME's `enable-animations`) or `defaults` on
//! macOS (`com.apple.universalaccess reduceMotion`). Windows and anything
//! unavailable read as unknown, which resolves to full motion.
#![cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "UX-C1, UX-C2, UX-C3 and UX-D2 consume these host helpers"
    )
)]
use std::fmt::Write as _;

use toml::Value;
use top_runtime::config::Config;
use top_ui::{
    game_list::{BackdropChoice, MediaGame},
    layout_scale::{SafeArea, UiScale},
    motion::{Motion, MotionPreference},
};

const MOTION: &str = "motion";
const UI_SCALE: &str = "ui_scale";
const SAFE_AREA: &str = "safe_area";
const BACKDROPS: &str = "backdrops";
/// Overrides the OS reading, for tests and for desktops this shell cannot query.
const MOTION_ENV: &str = "TOP_REDUCED_MOTION";

pub(super) fn motion_preference(config: &Config) -> MotionPreference {
    config
        .library_view
        .get(MOTION)
        .and_then(Value::as_str)
        .and_then(MotionPreference::from_key)
        .unwrap_or_default()
}

pub(super) fn store_motion_preference(config: &mut Config, preference: MotionPreference) {
    config
        .library_view
        .insert(MOTION.into(), preference.key().into());
}

/// The preference resolved against the OS. Queries the OS, which may start
/// a short-lived process: call it when the preference changes or the
/// window gains focus, not every frame.
pub(super) fn resolve_motion(config: &Config) -> Motion {
    let preference = motion_preference(config);
    let os = (preference == MotionPreference::FollowOs)
        .then(os_reduced_motion)
        .flatten();
    preference.resolve(os)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn number(config: &Config, key: &str) -> Option<f32> {
    let value = config.library_view.get(key)?;
    value
        .as_float()
        .or_else(|| value.as_integer().map(|integer| integer as f64))
        .map(|number| number as f32)
}

fn store_number(config: &mut Config, key: &str, value: f32) {
    // Two decimals, so 0.05 is written as 0.05 and not as its f32 expansion.
    let rounded = (f64::from(value) * 100.).round() / 100.;
    config.library_view.insert(key.into(), rounded.into());
}

pub(super) fn ui_scale(config: &Config) -> UiScale {
    number(config, UI_SCALE).map_or_else(UiScale::default, UiScale::new)
}

pub(super) fn store_ui_scale(config: &mut Config, scale: UiScale) {
    store_number(config, UI_SCALE, scale.get());
}

pub(super) fn safe_area(config: &Config) -> SafeArea {
    number(config, SAFE_AREA).map_or_else(SafeArea::default, SafeArea::new)
}

pub(super) fn store_safe_area(config: &mut Config, safe: SafeArea) {
    store_number(config, SAFE_AREA, safe.fraction());
}

fn game_key(game: MediaGame) -> String {
    let mut key = format!("{}/", game.system);
    for byte in game.sha1 {
        let _ = write!(key, "{byte:02x}");
    }
    key
}

/// The inverse of [`game_key`]: `None` for a system the media index does
/// not cover or a malformed hash.
fn parse_game_key(key: &str) -> Option<MediaGame> {
    let (system, hex) = key.split_once('/')?;
    let system = MediaGame::SYSTEMS
        .into_iter()
        .find(|known| *known == system)?;
    if hex.len() != 40 || !hex.is_ascii() {
        return None;
    }
    let mut sha1 = [0; 20];
    for (byte, pair) in sha1.iter_mut().zip(hex.as_bytes().as_chunks::<2>().0) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(MediaGame { system, sha1 })
}

/// Every stored backdrop, for the library at start-up. Entries this shell
/// cannot read are skipped and kept in the file.
pub(super) fn backdrops(config: &Config) -> Vec<(MediaGame, BackdropChoice)> {
    config
        .library_view
        .get(BACKDROPS)
        .and_then(Value::as_table)
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| {
            let choice = value.as_str().and_then(BackdropChoice::from_key)?;
            Some((parse_game_key(key)?, choice))
        })
        .collect()
}

pub(super) fn backdrop(config: &Config, game: MediaGame) -> BackdropChoice {
    config
        .library_view
        .get(BACKDROPS)
        .and_then(Value::as_table)
        .and_then(|table| table.get(&game_key(game)))
        .and_then(Value::as_str)
        .and_then(BackdropChoice::from_key)
        .unwrap_or_default()
}

/// Saves the backdrop the player chose for a game. The default removes the
/// entry, and the table goes once it is empty.
pub(super) fn store_backdrop(config: &mut Config, game: MediaGame, choice: BackdropChoice) {
    let key = game_key(game);
    let table = &mut config.library_view;
    if choice == BackdropChoice::Default {
        let empty = match table.get_mut(BACKDROPS) {
            Some(Value::Table(backdrops)) => {
                backdrops.remove(&key);
                backdrops.is_empty()
            }
            _ => false,
        };
        if empty {
            table.remove(BACKDROPS);
        }
        return;
    }
    let entry = table
        .entry(BACKDROPS)
        .or_insert_with(|| Value::Table(toml::Table::new()));
    if !entry.is_table() {
        *entry = Value::Table(toml::Table::new());
    }
    if let Value::Table(backdrops) = entry {
        backdrops.insert(key, choice.key().into());
    }
}

/// Whether the OS asks for reduced motion; `None` when unknown.
pub(super) fn os_reduced_motion() -> Option<bool> {
    if let Some(value) = std::env::var_os(MOTION_ENV) {
        return parse_flag(value.to_str()?);
    }
    platform_reduced_motion()
}

fn parse_flag(text: &str) -> Option<bool> {
    match text.trim().trim_matches('\'').to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn platform_reduced_motion() -> Option<bool> {
    // GNOME, and GTK desktops that follow it: animations off means reduced.
    let enabled = query(&[
        "gsettings",
        "get",
        "org.gnome.desktop.interface",
        "enable-animations",
    ])?;
    parse_flag(&enabled).map(|enabled| !enabled)
}

#[cfg(target_os = "macos")]
fn platform_reduced_motion() -> Option<bool> {
    // Accessibility > Display > Reduce motion. The key is absent until set.
    parse_flag(&query(&[
        "defaults",
        "read",
        "com.apple.universalaccess",
        "reduceMotion",
    ])?)
}

/// Windows exposes the setting only through `SystemParametersInfo`, which
/// needs `unsafe` FFI here, so it reads as unknown (full motion unless the
/// player chooses otherwise or sets `TOP_REDUCED_MOTION`).
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn platform_reduced_motion() -> Option<bool> {
    None
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn query(command: &[&str]) -> Option<String> {
    use std::process::{Command, Stdio};
    let (program, arguments) = command.split_first()?;
    let output = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME: MediaGame = MediaGame {
        system: "md",
        sha1: [0xab; 20],
    };

    /// Writes the table as the config file would and reads it back.
    fn reopen(config: &Config) -> Config {
        let text = toml::to_string(&config.library_view).unwrap();
        Config {
            library_view: toml::from_str(&text).unwrap(),
            ..Config::default()
        }
    }

    #[test]
    fn a_config_without_the_keys_reads_as_the_defaults() {
        let config = Config::default();
        assert_eq!(motion_preference(&config), MotionPreference::FollowOs);
        assert_eq!(ui_scale(&config), UiScale::DEFAULT);
        assert_eq!(safe_area(&config), SafeArea::DESKTOP);
        assert_eq!(backdrop(&config, GAME), BackdropChoice::Default);
        assert!(config.library_view.is_empty());
    }

    #[test]
    fn motion_scale_and_safe_area_round_trip_through_the_config_text() {
        let mut config = Config::default();
        store_motion_preference(&mut config, MotionPreference::Reduced);
        store_ui_scale(&mut config, UiScale::new(1.25));
        store_safe_area(&mut config, SafeArea::TELEVISION);
        let text = toml::to_string(&config.library_view).unwrap();
        assert!(text.contains("safe_area = 0.05"), "{text}");
        let reopened = reopen(&config);
        assert_eq!(motion_preference(&reopened), MotionPreference::Reduced);
        assert_eq!(ui_scale(&reopened), UiScale::new(1.25));
        assert_eq!(safe_area(&reopened), SafeArea::TELEVISION);
        // An explicit preference ignores the OS.
        assert_eq!(resolve_motion(&reopened), Motion::REDUCED);
        // Out-of-range and foreign values are clamped or ignored.
        let mut odd = Config::default();
        odd.library_view.insert(UI_SCALE.into(), 7.into());
        odd.library_view.insert(SAFE_AREA.into(), "wide".into());
        odd.library_view.insert(MOTION.into(), "sideways".into());
        assert_eq!(ui_scale(&odd), UiScale::new(UiScale::MAX));
        assert_eq!(safe_area(&odd), SafeArea::DESKTOP);
        assert_eq!(motion_preference(&odd), MotionPreference::FollowOs);
    }

    #[test]
    fn chosen_backdrops_persist_per_game_and_the_default_removes_them() {
        let other = MediaGame {
            system: "sms",
            sha1: [1; 20],
        };
        let mut config = Config::default();
        let shot = BackdropChoice::Slot(top_ui::game_list::MediaSlot::Screenshot(2));
        store_backdrop(&mut config, GAME, shot);
        store_backdrop(
            &mut config,
            other,
            BackdropChoice::Slot(top_ui::game_list::MediaSlot::BoxBack),
        );
        let reopened = reopen(&config);
        assert_eq!(backdrop(&reopened, GAME), shot);
        assert_eq!(
            backdrop(&reopened, other),
            BackdropChoice::Slot(top_ui::game_list::MediaSlot::BoxBack)
        );
        let key = format!("md/{}", "ab".repeat(20));
        assert_eq!(
            reopened.library_view[BACKDROPS].as_table().unwrap()[&key].as_str(),
            Some("shot-2")
        );
        let mut config = reopened;
        store_backdrop(&mut config, GAME, BackdropChoice::Default);
        assert_eq!(backdrop(&config, GAME), BackdropChoice::Default);
        store_backdrop(&mut config, other, BackdropChoice::Default);
        assert!(!config.library_view.contains_key(BACKDROPS));
    }

    #[test]
    fn stored_backdrops_read_back_for_the_library() {
        let mut config = Config::default();
        assert!(backdrops(&config).is_empty());
        let shot = BackdropChoice::Slot(top_ui::game_list::MediaSlot::Screenshot(2));
        let pocket = MediaGame {
            system: "sg1000",
            sha1: [0x0f; 20],
        };
        store_backdrop(&mut config, GAME, shot);
        store_backdrop(
            &mut config,
            pocket,
            BackdropChoice::Slot(top_ui::game_list::MediaSlot::Title),
        );
        // Entries from a newer shell or a hand edit are skipped, not lost.
        if let Some(Value::Table(table)) = config.library_view.get_mut(BACKDROPS) {
            table.insert("nes/00".into(), "title".into());
            table.insert(format!("md/{}", "zz".repeat(20)), "title".into());
            table.insert(format!("gg/{}", "01".repeat(20)), "poster".into());
        }
        let mut read = backdrops(&reopen(&config));
        read.sort_by_key(|(game, _)| game.system);
        assert_eq!(
            read,
            [
                (GAME, shot),
                (
                    pocket,
                    BackdropChoice::Slot(top_ui::game_list::MediaSlot::Title)
                ),
            ]
        );
        assert_eq!(parse_game_key(&game_key(GAME)), Some(GAME));
        assert_eq!(parse_game_key(&game_key(pocket)), Some(pocket));
        assert_eq!(parse_game_key("md"), None);
        assert_eq!(parse_game_key(&format!("md/{}", "ab".repeat(19))), None);
        let table = &reopen(&config).library_view[BACKDROPS];
        assert_eq!(table.as_table().unwrap().len(), 5);
    }

    #[test]
    fn os_flags_parse_the_platform_outputs() {
        assert_eq!(parse_flag("true\n"), Some(true));
        assert_eq!(parse_flag("false\n"), Some(false));
        assert_eq!(parse_flag("1\n"), Some(true));
        assert_eq!(parse_flag("0"), Some(false));
        assert_eq!(parse_flag("'on'"), Some(true));
        assert_eq!(parse_flag(""), None);
        assert_eq!(parse_flag("maybe"), None);
    }
}
