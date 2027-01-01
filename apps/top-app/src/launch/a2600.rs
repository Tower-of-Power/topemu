// SPDX-License-Identifier: MPL-2.0
//! Starting an Atari 2600 cartridge (ADR-0020, "Resolution and firmware").
//!
//! The scheme comes from the player's choice for this game, then the
//! catalogue, the file name and the image itself, in that order. A choice that
//! does not fit the image is refused here, before the running game is touched.
//! The `SaveKey` and `AtariVox` image is one file for the whole profile.
//!
//! A Supercharger cassette starts the same way from a multi-load `.a26` image
//! in the library and from a `.wav` recording chosen with Game → Open tape.
//! Both need the BIOS, which is looked up by its SHA-1 in Settings → BIOS.
use std::{
    fs,
    io::{self, Read},
    num::{NonZeroU8, NonZeroU64},
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::{
    Family, Source,
    a2600::{self, MapperSource, ResolveError, Scheme},
    firmware::{a2600 as firmware, identity::local_first, images},
};
use top_runtime::{
    Clock, FrameReceiver, Runtime, RuntimeOptions,
    config::Config,
    launch::a2600::{self as rt, A2600Media},
    movie::BenchMovie,
};
use top_session::{
    A2600Facts, A2600PowerOnError as PowerOnError, A2600Session, A2600Settings,
    A2600TapeMedia as TapeMedia,
};
use top_ui::{
    settings::{BiosRow, DataFolder},
    shell::BoardSource,
};

use super::{
    BoardStatus, Launch, Refusal, Staged,
    replay::{self, Replays},
    system_status,
};

mod symbols;
use crate::{
    folders::Folders,
    load_error::{self, Problem},
};
pub(crate) use symbols::Sidecars;

/// The Supercharger BIOS row in Settings → BIOS.
pub(crate) const BIOS_KEY: &str = "a2600_supercharger_bios";
const BIOS_LABEL: &str = "Supercharger BIOS";
const BIOS_FILES: &str = "The 2 KiB Starpath Supercharger BIOS (NTSC). TopEmu identifies it by its SHA-1, not by its name.";
/// What a recording is told when it is opened as a game.
pub(crate) const TAPE_ELSEWHERE: &str = "This is a tape recording, not a cartridge. To play a Supercharger tape, choose Game → Open tape.";

/// A RIFF/WAVE file, or a `.wav` name: a recording, never a cartridge.
pub(crate) fn looks_like_tape(source: &Source, bytes: &[u8]) -> bool {
    (bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE")
        || extension(source).as_deref() == Some("wav")
}

/// The longest tape recording read: the core admits 2^25 samples of 16 bits.
const MAX_TAPE_BYTES: u64 = 65 << 20;

/// The profile's `SaveKey` and `AtariVox` image, shared by every game.
pub(crate) const EEPROM_FILE: &str = "atari-2600-savekey.eeprom";

/// A Supercharger's BIOS, and which form its staged bytes are in.
#[derive(Clone)]
struct Cassette {
    /// The staged bytes are a recording, not a multi-load image.
    wav: bool,
    bios: Box<[u8]>,
}

impl Cassette {
    /// Find the BIOS the console's region needs.
    #[allow(clippy::result_large_err)] // Cold launch-error path.
    fn load(
        config: &Config,
        folders: &Folders,
        settings: &A2600Settings,
        wav: bool,
    ) -> Result<Self, Problem> {
        let region = firmware::Region::of(settings.config.standard);
        let folder = folders.path(DataFolder::Bios, config);
        let read = find_bios(config, &folder)
            .map(|path| read_bios(&path).map_err(|error| (path, error)))
            .transpose()
            .map_err(|(path, error)| {
                let mut problem = Problem::new(
                    format!(
                        "TopEmu could not read the Supercharger BIOS. Check the file in Settings → BIOS. {error}"
                    ),
                    format!("{}: {error}", path.display()),
                );
                problem.firmware = true;
                problem.firmware_system = Some(top_ui::game_list::System::Atari2600);
                problem
            })?;
        match firmware::resolve(region, read.as_deref()) {
            Ok(_) => Ok(Self {
                wav,
                bios: read.unwrap_or_default().into_boxed_slice(),
            }),
            Err(diagnostic) => Err(bios_problem(&diagnostic)),
        }
    }

    fn media(&self, bytes: &[u8]) -> TapeMedia {
        if self.wav {
            TapeMedia::Wav(bytes.into())
        } else {
            TapeMedia::A26(bytes.into())
        }
    }
}

/// The BIOS file the player chose, else the first image in the BIOS folder
/// that the firmware catalogue verifies.
pub(crate) fn find_bios(config: &Config, folder: &Path) -> Option<PathBuf> {
    if let Some(chosen) = crate::bios::path(config, BIOS_KEY) {
        return Some(chosen.to_owned());
    }
    local_first(|| firmware::scan(folder), |found| !found.is_empty())
        .into_iter()
        .next()
        .map(|(_, path)| path)
}

fn read_bios(path: &Path) -> io::Result<Vec<u8>> {
    // A longer file is read whole enough to report its real size.
    images::read(path, firmware::BIOS_LEN as u64 * 64).map(|(bytes, _)| bytes)
}

/// Check a file chosen in Settings → BIOS before it is stored.
///
/// # Errors
/// Says why the file is not the verified Supercharger BIOS.
pub(crate) fn inspect_bios(path: &Path) -> io::Result<()> {
    match firmware::inspect(path)? {
        Some(_) => Ok(()),
        None => Err(io::Error::other(
            "The file does not match the Supercharger BIOS in the firmware catalogue.",
        )),
    }
}

/// The Supercharger BIOS row of Settings → BIOS.
pub(crate) fn bios_row(config: &Config, folder: &Path) -> BiosRow {
    let explicit = crate::bios::path(config, BIOS_KEY);
    let found = find_bios(config, folder);
    let name = images::label;
    let (status, warning) = match found.as_deref().map(|path| (path, firmware::inspect(path))) {
        Some((path, Ok(Some(_)))) => (format!("{} · Verified NTSC", name(path)), false),
        Some((path, Ok(None))) => (format!("{} · Not the Supercharger BIOS", name(path)), true),
        Some((path, Err(error))) => (format!("{} · {error}", path.display()), true),
        None => (format!("Missing · {BIOS_FILES}"), true),
    };
    BiosRow {
        key: BIOS_KEY,
        label: BIOS_LABEL,
        status,
        detail: BIOS_FILES.into(),
        overridden: explicit.is_some(),
        warning,
        alternative_boot: None,
        candidates: Vec::new(),
    }
}

/// Why the BIOS cannot be used, in words for the player.
fn bios_problem(diagnostic: &firmware::Diagnostic) -> Problem {
    use firmware::{Cause, Region};
    let region = |region| match region {
        Region::Ntsc => "NTSC",
        Region::Pal => "PAL",
    };
    let summary = match &diagnostic.cause {
        Cause::Missing => "The Supercharger cartridge needs its BIOS, which was not found. Add the Starpath Supercharger BIOS in Settings → BIOS.".to_owned(),
        Cause::WrongLength(len) => format!(
            "The Supercharger BIOS file is {len} bytes, but the BIOS is {} bytes. Choose another file in Settings → BIOS.",
            firmware::BIOS_LEN
        ),
        Cause::Unknown(_) => "The file chosen as the Supercharger BIOS is not a known dump. Choose another file in Settings → BIOS.".to_owned(),
        Cause::WrongRegion(entry) => format!(
            "This is the {} Supercharger BIOS, but this game runs as {}. Choose the matching BIOS in Settings → BIOS.",
            region(entry.region),
            region(diagnostic.region)
        ),
        Cause::Unqualified => format!(
            "TopEmu has no verified Supercharger BIOS for a {} console yet. Set this game's TV standard to NTSC in its game settings.",
            region(diagnostic.region)
        ),
    };
    let detail = format!(
        "Supercharger BIOS {:?}; expected {}",
        diagnostic.cause,
        diagnostic.expected().join(", ")
    );
    let mut problem = Problem::new(summary, detail);
    problem.firmware = true;
    problem.firmware_system = Some(top_ui::game_list::System::Atari2600);
    problem
}

/// Power a console on: a Supercharger from its cassette and BIOS, any other
/// cartridge from its image.
fn power_on(
    settings: A2600Settings,
    bytes: &[u8],
    cassette: Option<&Cassette>,
    eeprom: Option<Box<[u8]>>,
) -> Result<A2600Session, PowerOnError> {
    match cassette {
        Some(cassette) => A2600Session::new_supercharger(
            settings,
            &cassette.media(bytes),
            cassette.bios.clone(),
            NonZeroU64::MIN,
        ),
        None => A2600Session::new(settings, bytes.into(), eeprom, NonZeroU64::MIN),
    }
}

/// Why a console would not power on, in words for the player.
fn power_on_problem(error: &PowerOnError) -> Problem {
    let summary = if matches!(error, PowerOnError::Tape(_)) {
        "TopEmu cannot use this Supercharger tape. A cartridge image holds whole 8,448-byte loads, and a recording is a one-channel 8 or 16-bit PCM WAV file between 8 and 192 kHz."
    } else {
        "Could not power on this Atari 2600 cartridge."
    };
    Problem::new(summary, error.to_string())
}

/// What a staged Atari 2600 start needs besides the cartridge bytes.
#[derive(Clone)]
pub(super) struct A2600Launch {
    settings: A2600Settings,
    /// Present for a Supercharger: its BIOS and the form of the staged bytes.
    cassette: Option<Cassette>,
    /// Fields of run-ahead the player stored. It is a live option, so it is
    /// applied to the session after power-on rather than carried in its identity.
    run_ahead: Option<NonZeroU8>,
    /// The names and source lines beside the image, for the debugger.
    pub(super) symbols: Sidecars,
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
            "This is not an Atari 2600 cartridge image. Tape audio and empty files cannot start here. To play a Supercharger tape, choose Game → Open tape.",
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
        player_one_second: row.player_one_second,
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
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: top_content::FamilyResolution,
) -> Result<Staged, Refusal> {
    let refuse = |choose_system, problem| Refusal {
        locator: Box::new(source.clone().into()),
        key: Some(key.clone()),
        choose_system,
        disc_choice: None,
        lynx_geometry: None,
        libretro_choice: None,
        a5200_scheme: None,
        a8_type: None,
        nes_board: None,
        pce_order: None,
        a7800_board: None,
        problem: Box::new(problem),
    };
    let resolved =
        resolve(config, &key, &bytes, extension(&source).as_deref()).map_err(|error| {
            refuse(
                !matches!(error, ResolveError::NotCartridge),
                resolve_problem(error),
            )
        })?;
    let settings = settings(config, &key, &resolved);
    let mut board = system_status(resolution);
    let scheme = board_status(&resolved, config.game_boards.contains_key(&key));
    board.short = scheme.short;
    board.full = if resolution.provenance == top_content::FamilyProvenance::Explicit {
        format!("{} {}", scheme.full, board.full)
    } else {
        scheme.full
    };
    board.source = scheme.source;
    if super::pbc_option(config, &key, top_session::a7800::HARDWARE_KEY) == Some("7800") {
        return super::a7800::stage_2600_cart(
            config,
            folders,
            source,
            key,
            bytes,
            settings,
            resolved.catalogue.is_some(),
            board,
        );
    }
    #[allow(clippy::result_large_err)] // Cold launch-error path.
    let cassette = (resolved.scheme == Scheme::Ar)
        .then(|| Cassette::load(config, folders, &settings, false))
        .transpose()
        .map_err(|problem| refuse(false, problem))?;
    finish(
        config, folders, source, key, bytes, settings, cassette, board,
    )
}

/// Start a Supercharger from a tape recording the player chose with
/// Game → Open tape. This is the only path that reads a `.wav` as a game.
pub(crate) fn stage_tape(
    config: &Config,
    folders: &Folders,
    source: &Source,
) -> Result<Staged, Refusal> {
    let refuse = |key: Option<String>, problem| Refusal {
        locator: Box::new(source.clone().into()),
        key,
        choose_system: false,
        disc_choice: None,
        lynx_geometry: None,
        libretro_choice: None,
        a5200_scheme: None,
        a8_type: None,
        nes_board: None,
        pce_order: None,
        a7800_board: None,
        problem: Box::new(problem),
    };
    let bytes = read_tape(&source.path).map_err(|error| {
        refuse(
            None,
            Problem::new(
                format!("TopEmu could not read this tape recording. {error}"),
                error.to_string(),
            ),
        )
    })?;
    let key = crate::game_key(&bytes);
    let resolved = Resolved {
        scheme: Scheme::Ar,
        source: MapperSource::Explicit,
        conflicting_hints: false,
        catalogue: None,
    };
    let settings = settings(config, &key, &resolved);
    let cassette = Cassette::load(config, folders, &settings, true)
        .map_err(|problem| refuse(Some(key.clone()), problem))?;
    let board = BoardStatus {
        short: Scheme::Ar.id().to_owned(),
        full: format!(
            "{}. Played from a tape recording you opened.",
            scheme_label(Scheme::Ar)
        ),
        source: BoardSource::Explicit,
        sms_profile: None,
    };
    finish(
        config,
        folders,
        source.clone(),
        key,
        bytes,
        settings,
        Some(cassette),
        board,
    )
}

/// Read a recording, refusing one longer than the core admits.
fn read_tape(path: &Path) -> io::Result<Vec<u8>> {
    let file = fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("Choose a regular file."));
    }
    let mut bytes = Vec::new();
    file.take(MAX_TAPE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_TAPE_BYTES {
        return Err(io::Error::other(
            "The recording is longer than a Supercharger tape can be.",
        ));
    }
    Ok(bytes)
}

#[allow(clippy::too_many_arguments)] // One staged start, whichever way it was found.
fn finish(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    settings: A2600Settings,
    cassette: Option<Cassette>,
    board: BoardStatus,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal {
        locator: Box::new(source.clone().into()),
        key: Some(key.clone()),
        choose_system: false,
        disc_choice: None,
        lynx_geometry: None,
        libretro_choice: None,
        a5200_scheme: None,
        a8_type: None,
        nes_board: None,
        pce_order: None,
        a7800_board: None,
        problem: Box::new(problem),
    };
    // Power on once now, so that a configuration the machine refuses is
    // reported before the running game is touched.
    let layout = power_on(settings, &bytes, cassette.as_ref(), None)
        .map_err(|error| refuse(power_on_problem(&error)))?
        .image_layout();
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
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;
    let run_ahead = stored_run_ahead(config, &key);
    // A cassette has no SaveKey: the profile's EEPROM file is not its to touch.
    let save_enabled = cassette.is_none();
    // Names and source lines come from files beside a cartridge image, not a tape.
    let symbols = if cassette.is_none() {
        Sidecars::discover(&source.path, layout)
    } else {
        Sidecars::default()
    };
    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.into(),
        key,
        files,
        board,
        family: Family::Atari2600,
        svp_cartridge_boot: false,
        movie: None,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::A2600(Box::new(A2600Launch {
            settings,
            cassette,
            run_ahead,
            symbols,
        })),
        save_enabled,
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
        let cassette = self.cassette.clone();
        let symbols = self.symbols.clone();
        Runtime::spawn_with(clock, save, options, move |eeprom| {
            // An empty file is a blank SaveKey, as a missing one is. A cassette
            // has no SaveKey, so a profile file of the wrong size is no concern.
            let eeprom = eeprom
                .filter(|image| !image.is_empty())
                .filter(|_| cassette.is_none());
            if eeprom.is_some_and(|image| image.len() != top_session::A2600_EEPROM_LEN) {
                return Err(io::Error::other(
                    "The SaveKey file is not a 32 KiB image. Move it aside to start with a blank one.",
                ));
            }
            let mut session = power_on(
                settings,
                &bytes,
                cassette.as_ref(),
                eeprom.map(Box::<[u8]>::from),
            )
            .map_err(|error| io::Error::other(error.to_string()))?;
            session.set_run_ahead(run_ahead);
            symbols.install(&mut session);
            Ok(session)
        })
    }
}

impl<C: Clock + Send + 'static> Replays<C> for A2600Launch {
    fn replay(
        &self,
        movie: Arc<BenchMovie>,
        clock: C,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let (settings, run_ahead) = (self.settings, self.run_ahead);
        let cassette = self.cassette.clone();
        let symbols = self.symbols.clone();
        Runtime::spawn_with(clock, None, options, move |_| {
            let tape = cassette.as_ref().map(|cassette| cassette.media(&bytes));
            let media = match (&cassette, &tape) {
                (Some(cassette), Some(tape)) => A2600Media::Supercharger {
                    tape,
                    bios: &cassette.bios,
                },
                _ => A2600Media::Cartridge(&bytes),
            };
            let mut session = rt::from_movie(&movie, media, &settings).map_err(replay::refused)?;
            session.set_run_ahead(run_ahead);
            symbols.install(&mut session);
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
