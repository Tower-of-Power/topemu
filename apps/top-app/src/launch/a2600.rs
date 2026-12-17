// SPDX-License-Identifier: MPL-2.0
//! Starting an Atari 2600 cartridge (ADR-0020, "Resolution and firmware").
//!
//! The scheme comes from the player's choice for this game, then the
//! catalogue, the file name and the image itself, in that order. A choice that
//! does not fit the image is refused here, before the running game is touched.
//! The `SaveKey` and `AtariVox` image is one file for the whole profile.
use std::{
    io,
    num::{NonZeroU8, NonZeroU64},
    path::PathBuf,
};

use top_content::{
    Family,
    a2600::{self, MapperSource, ResolveError, Scheme},
};
use top_runtime::{Clock, Runtime, RuntimeOptions, config::Config};
use top_session::{A2600Facts, A2600Session, A2600Settings};
use top_ui::shell::BoardSource;

use super::{BoardStatus, Launch, Refusal, Staged, system_status};
use crate::load_error::{self, Problem};

/// The profile's `SaveKey` and `AtariVox` image, shared by every game.
pub(crate) const EEPROM_FILE: &str = "atari-2600-savekey.eeprom";

/// What a staged Atari 2600 start needs besides the cartridge bytes.
#[derive(Clone)]
pub(super) struct A2600Launch {
    settings: A2600Settings,
    /// Fields of run-ahead the player stored. It is a live option, so it is
    /// applied to the session after power-on rather than carried in its identity.
    run_ahead: Option<NonZeroU8>,
}

/// The scheme the player chose for a game, if it names one.
pub(crate) fn chosen_scheme(config: &Config, key: &str) -> Option<Scheme> {
    config
        .game_boards
        .get(key)
        .and_then(|id| Scheme::from_id(id))
}

/// Every scheme the player can choose, in the order the menu lists them.
pub(crate) fn scheme_choices() -> Vec<(String, String)> {
    Scheme::ALL
        .iter()
        .copied()
        .filter(|scheme| scheme.implemented())
        .map(|scheme| (scheme.id().to_owned(), scheme_label(scheme)))
        .collect()
}

/// A scheme as the menus name it.
pub(crate) fn scheme_label(scheme: Scheme) -> String {
    let words = match scheme {
        Scheme::Rom2K => "2 KiB, no banking",
        Scheme::Rom4K => "4 KiB, no banking",
        Scheme::Rom4KSc => "4 KiB with extra RAM",
        Scheme::F8 => "8 KiB, two banks",
        Scheme::F8Sc => "8 KiB, two banks, extra RAM",
        Scheme::F6 => "16 KiB, four banks",
        Scheme::F6Sc => "16 KiB, four banks, extra RAM",
        Scheme::F4 => "32 KiB, eight banks",
        Scheme::F4Sc => "32 KiB, eight banks, extra RAM",
        Scheme::Fe => "8 KiB, banked by the stack",
        Scheme::E0 => "8 KiB, four 1 KiB segments",
        Scheme::E7 => "16 KiB with 2 KiB RAM",
        Scheme::ThreeF => "Tigervision, banked by writes",
        Scheme::Fa => "12 KiB with RAM",
        Scheme::Ua | Scheme::UaSw => "UA Limited",
        Scheme::Cv => "Commavid with RAM",
        Scheme::Dpc => "Pitfall II chip",
        Scheme::Ar => "Supercharger",
        _ => "",
    };
    if words.is_empty() {
        scheme.id().to_owned()
    } else {
        format!("{} — {words}", scheme.id())
    }
}

/// Why an image cannot start, in words for the player.
pub(crate) fn resolve_problem(error: ResolveError) -> Problem {
    match error {
        ResolveError::NotCartridge => Problem::new(
            "This is not an Atari 2600 cartridge image. Tape audio and empty files cannot start here.",
            error.to_string(),
        ),
        ResolveError::UnresolvedScheme => Problem::new(
            "TopEmu cannot tell which cartridge scheme this Atari 2600 image uses. Choose one in this game's Cartridge settings, then open it again.",
            error.to_string(),
        ),
        ResolveError::Mapper(error) => mapper_problem(&error),
    }
}

fn mapper_problem(error: &a2600::MapperError) -> Problem {
    use a2600::MapperError as Error;
    let summary = match error {
        Error::UnsupportedScheme(scheme) => format!(
            "The {scheme} cartridge scheme is recognised, but this version cannot run it yet. Choose another scheme in this game's Cartridge settings if you think it is wrong."
        ),
        Error::InvalidImage { scheme, len } => format!(
            "A {len}-byte image does not fit the {scheme} cartridge scheme. Choose another scheme in this game's Cartridge settings, or let TopEmu pick one."
        ),
        Error::MissingFirmware(scheme) => format!(
            "The {scheme} cartridge needs its BIOS, which was not found. Add the Starpath Supercharger BIOS in Settings → BIOS."
        ),
    };
    Problem::new(summary, error.to_string())
}

/// The scheme a game would start with, and how it was found.
pub(crate) struct Resolved {
    pub scheme: Scheme,
    pub source: MapperSource,
    pub conflicting_hints: bool,
    pub catalogue: Option<a2600::CatalogueEntry>,
}

/// Resolve the scheme of a complete image and check it fits.
///
/// # Errors
/// A typed reason the image cannot start.
pub(crate) fn resolve(
    config: &Config,
    key: &str,
    image: &[u8],
    extension: Option<&str>,
) -> Result<Resolved, ResolveError> {
    let found = a2600::classify(image, extension, chosen_scheme(config, key))?;
    found.scheme.validate(image).map_err(ResolveError::Mapper)?;
    Ok(Resolved {
        scheme: found.scheme,
        source: found.source,
        conflicting_hints: found.conflicting_hints,
        catalogue: found.catalogue,
    })
}

/// The power-on settings for a resolved image.
pub(crate) fn settings(config: &Config, key: &str, resolved: &Resolved) -> A2600Settings {
    let option = |name: &str| {
        config
            .game_options
            .get(key)
            .and_then(|options| options.get(name))
            .or_else(|| config.options.get(name))
            .map(String::as_str)
    };
    let facts = resolved.catalogue.map(|row| A2600Facts {
        console: row.console,
        display: row.display,
        window: row.visible_window,
        ports: row.ports,
    });
    top_session::a2600_settings(resolved.scheme, facts, &option)
}

/// How the board chip describes the scheme and where it came from.
pub(crate) fn board_status(resolved: &Resolved, explicit: bool) -> BoardStatus {
    let (source, evidence) = if explicit {
        (BoardSource::Explicit, "You chose this scheme.")
    } else {
        match resolved.source {
            MapperSource::Explicit => (BoardSource::Explicit, "You chose this scheme."),
            MapperSource::Catalogue => (
                BoardSource::Catalogue,
                "Identified by the cartridge catalogue.",
            ),
            MapperSource::Extension => (
                BoardSource::FileName,
                "Identified by the scheme suffix in the file name.",
            ),
            MapperSource::Signature => (
                BoardSource::Detected,
                "Detected from the program's bank-switching accesses.",
            ),
            MapperSource::Size => (BoardSource::Detected, "Detected from the image size."),
        }
    };
    let mut full = format!("{}. {evidence}", scheme_label(resolved.scheme));
    if resolved.conflicting_hints {
        full.push_str(" Other evidence disagrees. Choose a scheme in Cartridge settings if the game does not start.");
    }
    BoardStatus {
        short: resolved.scheme.id().to_owned(),
        full,
        source,
        sms_profile: None,
    }
}

/// The run-ahead the player stored for this game, else for every game.
fn stored_run_ahead(config: &Config, key: &str) -> Option<NonZeroU8> {
    config
        .game_options
        .get(key)
        .and_then(|options| options.get(top_session::A2600_RUN_AHEAD_KEY))
        .or_else(|| config.options.get(top_session::A2600_RUN_AHEAD_KEY))
        .and_then(|value| value.parse().ok())
        .and_then(NonZeroU8::new)
        .filter(|depth| depth.get() <= 2)
}

/// The final extension of the file or archive member, lower case.
fn extension(source: &top_content::Source) -> Option<String> {
    source
        .game_path()
        .extension()
        .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
}

pub(super) fn stage(
    config: &Config,
    folders: &crate::folders::Folders,
    source: top_content::Source,
    key: String,
    bytes: Vec<u8>,
    resolution: top_content::FamilyResolution,
) -> Result<Staged, Refusal> {
    let refuse = |choose_system, problem| Refusal {
        source: Box::new(source.clone()),
        key: Some(key.clone()),
        choose_system,
        disc_choice: None,
        problem,
    };
    let resolved =
        resolve(config, &key, &bytes, extension(&source).as_deref()).map_err(|error| {
            refuse(
                !matches!(error, ResolveError::NotCartridge),
                resolve_problem(error),
            )
        })?;
    let settings = settings(config, &key, &resolved);
    // Power on once now, so that a configuration the machine refuses is
    // reported before the running game is touched.
    A2600Session::new(
        settings,
        bytes.clone().into_boxed_slice(),
        None,
        NonZeroU64::MIN,
    )
    .map_err(|error| {
        refuse(
            false,
            Problem::new(
                "Could not power on this Atari 2600 cartridge.",
                error.to_string(),
            ),
        )
    })?;
    let stem = format!("a26-{key}");
    let files = crate::folders::GameFiles {
        save: folders
            .path(top_ui::settings::DataFolder::Saves, config)
            .join(EEPROM_FILE),
        slots: std::array::from_fn(|i| {
            folders
                .path(top_ui::settings::DataFolder::States, config)
                .join(format!("{stem}.slot{}.state", i + 1))
        }),
        notice: None,
    };
    // Reserve the shared preferences name after the cartridge checks.
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(false, load_error::from_start(&error, &source.path)))?;
    let mut board = system_status(resolution);
    let scheme = board_status(&resolved, config.game_boards.contains_key(&key));
    board.short = scheme.short;
    board.full = if resolution.provenance == top_content::FamilyProvenance::Explicit {
        format!("{} {}", scheme.full, board.full)
    } else {
        scheme.full
    };
    board.source = scheme.source;
    let run_ahead = stored_run_ahead(config, &key);
    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        source,
        key,
        files,
        board,
        family: Family::Atari2600,
        svp_cartridge_boot: false,
        disc_targets: Vec::new(),
        launch: Launch::A2600(Box::new(A2600Launch {
            settings,
            run_ahead,
        })),
        save_enabled: true,
        bytes,
    })
}

impl A2600Launch {
    pub(super) fn region(&self) -> String {
        format!("{:?}", self.settings.config.standard)
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        save: Option<PathBuf>,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let (settings, run_ahead) = (self.settings, self.run_ahead);
        Runtime::spawn_with(clock, save, options, move |eeprom| {
            // An empty file is a blank SaveKey, as a missing one is.
            let eeprom = eeprom.filter(|image| !image.is_empty());
            if eeprom.is_some_and(|image| image.len() != top_session::A2600_EEPROM_LEN) {
                return Err(io::Error::other(
                    "The SaveKey file is not a 32 KiB image. Move it aside to start with a blank one.",
                ));
            }
            let mut session = A2600Session::new(
                settings,
                bytes.into_boxed_slice(),
                eeprom.map(Box::<[u8]>::from),
                NonZeroU64::MIN,
            )
            .map_err(|error| io::Error::other(error.to_string()))?;
            session.set_run_ahead(run_ahead);
            Ok(session)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scheme_menu_lists_only_schemes_the_core_can_run() {
        let choices = scheme_choices();
        assert!(choices.iter().any(|(id, _)| id == "F8"));
        assert!(
            choices
                .iter()
                .all(|(id, _)| Scheme::from_id(id).is_some_and(Scheme::implemented))
        );
    }

    #[test]
    fn a_label_names_the_scheme_first() {
        assert_eq!(scheme_label(Scheme::F8), "F8 — 8 KiB, two banks");
        for (id, label) in scheme_choices() {
            assert!(label.starts_with(&id), "{label}");
        }
    }

    #[test]
    fn run_ahead_outside_the_menu_is_ignored() {
        let mut config = Config::default();
        assert_eq!(stored_run_ahead(&config, "game"), None);
        config
            .options
            .insert(top_session::A2600_RUN_AHEAD_KEY.into(), "1".into());
        assert_eq!(stored_run_ahead(&config, "game"), NonZeroU8::new(1));
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(top_session::A2600_RUN_AHEAD_KEY.into(), "2".into());
        assert_eq!(stored_run_ahead(&config, "game"), NonZeroU8::new(2));
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(top_session::A2600_RUN_AHEAD_KEY.into(), "9".into());
        assert_eq!(stored_run_ahead(&config, "game"), None);
    }
}
