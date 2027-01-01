// SPDX-License-Identifier: MPL-2.0
//! Starting a Neo Geo Pocket or Pocket Color cartridge (ADR-0019, "Content,
//! model and firmware resolution").
//!
//! The family resolver has already chosen the library row from the header's
//! mode byte. This module checks the cartridge, picks the console (Auto runs
//! everything on the Pocket Color), finds the BIOS by its SHA-1 and explains
//! what is missing before the running game is touched. The console profile and
//! the cartridge's flash save live in one store folder shared by every game;
//! the session opens it on the core thread.
//!
//! The settings follow the live-first rule: the console model and the clock
//! policy apply at the next boot because a boot reads them, everything else
//! (run-ahead, LCD ghosting, the LCD grid, the shader) applies at once.
//! "Restore factory profile" is a
//! one-shot choice that the next boot consumes.
use std::{
    fmt::Write as _,
    io,
    num::NonZeroU8,
    path::{Path, PathBuf},
    sync::Arc,
};

use sha2::{Digest as _, Sha256};
use top_content::{
    Source,
    firmware::{
        identity::local_first,
        images,
        ngp::{self as firmware, Role},
    },
};
use top_host_api::clock::ClockChoice;
use top_runtime::{
    Clock, NgpCartridgeProblem, NgpDesktop, Runtime, RuntimeOptions,
    config::Config,
    launch::ngp::{NgpMedia, from_movie, movie_bios},
    movie::BenchMovie,
    ngp_desktop::{CartridgeFacts, FIXED_CLOCK},
    ngp_store::ngp_store_dir,
};
use top_session::{
    NGP_HLE_BIOS_KEY, NGP_LCD_GHOSTING_KEY, NGP_LCD_GRID_KEY, NGP_MODEL_KEY, NGP_RTC_KEY,
    NGP_RUN_AHEAD_KEY,
};
use top_ui::settings::{BiosRow, DataFolder};

use super::{
    BoardStatus, Launch, Refusal, Staged,
    replay::{Replays, refused},
    system_status,
};
use crate::{
    folders::Folders,
    load_error::{self, Problem},
};

/// The monochrome console's BIOS row in Settings → BIOS.
pub(crate) const BIOS_KEY_MONO: &str = "ngp_bios";
/// The colour console's BIOS row in Settings → BIOS.
pub(crate) const BIOS_KEY_COLOR: &str = "ngpc_bios";
/// A one-shot choice, stored beside the console settings: the next boot starts
/// with a virgin console profile and keeps the cartridge's save.
pub(crate) const FACTORY_KEY: &str = "ngp.factory";
/// The value of [`FACTORY_KEY`] that asks for the virgin profile.
pub(crate) const FACTORY_RESTORE: &str = "restore";

const MONO_FILES: &str =
    "The 64 KiB Neo Geo Pocket BIOS. TopEmu identifies it by its SHA-1, not by its name.";
const COLOR_FILES: &str =
    "The 64 KiB Neo Geo Pocket Color BIOS. TopEmu identifies it by its SHA-1, not by its name.";

pub(crate) const fn bios_key(role: Role) -> &'static str {
    match role {
        Role::Ngp => BIOS_KEY_MONO,
        Role::Ngpc => BIOS_KEY_COLOR,
    }
}

/// The console as the menus name it.
const fn console(role: Role) -> &'static str {
    match role {
        Role::Ngp => "Neo Geo Pocket",
        Role::Ngpc => "Neo Geo Pocket Color",
    }
}

const fn bios_files(role: Role) -> &'static str {
    match role {
        Role::Ngp => MONO_FILES,
        Role::Ngpc => COLOR_FILES,
    }
}

/// The one-shot "restore factory profile" row of the Pocket's settings.
pub(crate) fn factory_option() -> top_host_api::OptionDef {
    use top_host_api::{EnhancementClass, OptionDef, OptionValue};
    let value = |key: &str, label: &str| OptionValue {
        key: key.into(),
        label: label.into(),
    };
    OptionDef {
        key: FACTORY_KEY.into(),
        label: "Console profile".into(),
        description: "The console keeps its own clock and setup between games, apart from each cartridge's save. Restore factory profile starts the next boot from a virgin console and keeps every cartridge's save. The choice is used once.".into(),
        category: Some("general".into()),
        values: vec![
            value("keep", "Keep the saved profile"),
            value(FACTORY_RESTORE, "Restore factory profile"),
        ],
        default: "keep".into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

/// The two BIOS rows of Settings → BIOS, colour first because Auto uses it.
pub(crate) fn bios_rows(config: &Config, folder: &Path) -> [BiosRow; 2] {
    [Role::Ngpc, Role::Ngp].map(|role| bios_row(config, folder, role))
}

/// Whether a Settings → BIOS key belongs to the Pocket, and for which console.
pub(crate) fn bios_role(key: &str) -> Option<Role> {
    match key {
        BIOS_KEY_MONO => Some(Role::Ngp),
        BIOS_KEY_COLOR => Some(Role::Ngpc),
        _ => None,
    }
}

/// A game's value of one console setting: the game's own, else the global one.
fn option<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|options| options.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

/// The console a game starts on. Auto is the Pocket Color for every cartridge.
pub(crate) fn model(config: &Config, key: &str) -> Role {
    match option(config, key, NGP_MODEL_KEY) {
        Some("ngp") => Role::Ngp,
        _ => Role::Ngpc,
    }
}

/// The BIOS file the player chose, else the first image in the BIOS folder
/// that the firmware catalogue verifies for `role`, the preferred revision
/// first.
pub(crate) fn find_bios(config: &Config, folder: &Path, role: Role) -> Option<PathBuf> {
    if let Some(chosen) = crate::bios::path(config, bios_key(role)) {
        return Some(chosen.to_owned());
    }
    let find = || {
        let found = firmware::scan(folder);
        let inventory: Vec<_> = found.iter().map(|(entry, _)| *entry).collect();
        let chosen = firmware::select(role, None, &inventory).ok()?;
        found
            .into_iter()
            .find(|(entry, _)| *entry == chosen)
            .map(|(_, path)| path)
    };
    local_first(find, Option::is_some)
}

/// The BIOS with this digest: the file the player chose, else one of the BIOS
/// folder. The monochrome console has two production revisions, and a movie
/// needs its own.
fn recorded_bios(
    config: &Config,
    folder: &Path,
    role: Role,
    sha256: [u8; 32],
) -> Option<Box<[u8]>> {
    let chosen = crate::bios::path(config, bios_key(role));
    let find = || {
        let found = firmware::scan(folder).into_iter().map(|(_, path)| path);
        let images = chosen.map(Path::to_owned).into_iter().chain(found);
        images
            .filter_map(|path| read_bios(&path).ok())
            .find(|bytes| Sha256::digest(bytes)[..] == sha256)
            .map(Vec::into_boxed_slice)
    };
    local_first(find, Option::is_some)
}

fn read_bios(path: &Path) -> io::Result<Vec<u8>> {
    // A longer file is read whole enough to report its real size.
    images::read(path, firmware::BIOS_LEN as u64 * 8).map(|(bytes, _)| bytes)
}

fn revision(revision: firmware::Revision) -> &'static str {
    match revision {
        firmware::Revision::MonoWorld | firmware::Revision::ColorWorld => "World revision",
        firmware::Revision::MonoEnglish => "Japan and Europe English revision",
        firmware::Revision::MonoBeta => "Japanese English beta (diagnostic)",
    }
}

/// Check a file chosen in Settings → BIOS before it is stored.
///
/// # Errors
/// Says why the file is not a BIOS for `role`.
pub(crate) fn inspect_bios(role: Role, path: &Path) -> io::Result<()> {
    match firmware::inspect(path)? {
        Some(entry) if entry.revision == firmware::Revision::MonoBeta => Err(io::Error::other(
            "This is a diagnostic revision of the Neo Geo Pocket BIOS. TopEmu runs only the production revisions.",
        )),
        Some(entry) if entry.role == role => Ok(()),
        Some(entry) => Err(io::Error::other(format!(
            "This is the {} BIOS, not the {} BIOS.",
            console(entry.role),
            console(role)
        ))),
        None => Err(io::Error::other(
            "The file is not a 64 KiB Neo Geo Pocket BIOS that TopEmu knows.",
        )),
    }
}

fn bios_row(config: &Config, folder: &Path, role: Role) -> BiosRow {
    let key = bios_key(role);
    let explicit = crate::bios::path(config, key);
    let found = find_bios(config, folder, role);
    let name = images::label;
    let (status, warning) = match found.as_deref().map(|path| (path, firmware::inspect(path))) {
        Some((path, Ok(Some(entry)))) if entry.role == role => (
            format!("{} · Verified: {}", name(path), revision(entry.revision)),
            false,
        ),
        Some((path, Ok(Some(entry)))) => (
            format!(
                "{} is the {} BIOS. Choose the {} one here.",
                name(path),
                console(entry.role),
                console(role)
            ),
            true,
        ),
        Some((path, Ok(None))) => (
            format!("{} · Not a known {} BIOS", name(path), console(role)),
            true,
        ),
        Some((path, Err(error))) => (format!("{} · {error}", path.display()), true),
        None => (format!("Missing · {}", bios_files(role)), true),
    };
    BiosRow {
        key,
        label: match role {
            Role::Ngp => "Neo Geo Pocket BIOS",
            Role::Ngpc => "Neo Geo Pocket Color BIOS",
        },
        status,
        detail: bios_files(role).into(),
        overridden: explicit.is_some(),
        warning,
        alternative_boot: None,
        candidates: Vec::new(),
    }
}

/// Why the BIOS cannot be used, in words for the player.
fn bios_problem(diagnostic: &firmware::Diagnostic) -> Problem {
    use firmware::Cause;
    let role = console(diagnostic.role);
    let summary = match &diagnostic.cause {
        Cause::Missing => {
            let tail = if diagnostic.role == Role::Ngpc {
                ", or, if you only have the monochrome BIOS, set this game's console to Neo Geo Pocket in its settings. You can also turn on the optional HLE BIOS in the game's settings to boot without a dump (no setup screens, limited shutdown/resume, refused under Hardcore/Ranked/Verify)."
            } else {
                ", or turn on the optional HLE BIOS in this game's settings to boot without a dump (no setup screens, limited shutdown/resume, refused under Hardcore/Ranked/Verify)."
            };
            format!(
                "This game needs the {role} BIOS, which was not found. Add it in Settings → BIOS{tail}"
            )
        }
        Cause::WrongLength(len) => format!(
            "The file chosen as the {role} BIOS is {len} bytes, but the BIOS is {} bytes. Choose another file in Settings → BIOS.",
            firmware::BIOS_LEN
        ),
        Cause::Unknown(_) => format!(
            "The file chosen as the {role} BIOS is not a known dump. Choose another file in Settings → BIOS."
        ),
        Cause::WrongRole(entry) => format!(
            "This is the {} BIOS, but this game starts on the {role}. Choose the matching BIOS in Settings → BIOS, or change the console in this game's settings.",
            console(entry.role)
        ),
        Cause::WrongRevision(_) | Cause::DiagnosticOnly => {
            "This is a diagnostic revision of the BIOS. Choose a production BIOS in Settings → BIOS.".to_owned()
        }
    };
    let detail = format!(
        "{role} BIOS {:?}; expected {}",
        diagnostic.cause,
        diagnostic.expected().join(", ")
    );
    let mut problem = Problem::new(summary, detail);
    problem.firmware = true;
    problem.firmware_system = Some(match diagnostic.role {
        Role::Ngp => top_ui::game_list::System::NeoGeoPocket,
        Role::Ngpc => top_ui::game_list::System::NeoGeoPocketColor,
    });
    problem
}

/// Find, read and verify the BIOS of `role`.
#[allow(clippy::result_large_err)] // Cold launch-error path.
fn load_bios(config: &Config, folders: &Folders, role: Role) -> Result<Box<[u8]>, Problem> {
    load_bios_from(config, &folders.path(DataFolder::Bios, config), role)
}

/// As [`load_bios`], searching `folder` when the player chose no file.
#[allow(clippy::result_large_err)] // Cold launch-error path.
fn load_bios_from(config: &Config, folder: &Path, role: Role) -> Result<Box<[u8]>, Problem> {
    let read = find_bios(config, folder, role)
        .map(|path| read_bios(&path).map_err(|error| (path, error)))
        .transpose()
        .map_err(|(path, error)| {
            let mut problem = Problem::new(
                format!(
                    "TopEmu could not read the {} BIOS. Check the file in Settings → BIOS. {error}",
                    console(role)
                ),
                format!("{}: {error}", path.display()),
            );
            problem.firmware = true;
            problem.firmware_system = Some(match role {
                Role::Ngp => top_ui::game_list::System::NeoGeoPocket,
                Role::Ngpc => top_ui::game_list::System::NeoGeoPocketColor,
            });
            problem
        })?;
    match firmware::resolve(role, None, read.as_deref()) {
        Ok(_) => Ok(read.unwrap_or_default().into_boxed_slice()),
        Err(diagnostic) => Err(bios_problem(&diagnostic)),
    }
}

/// Why a cartridge image cannot start, in words for the player.
fn cartridge_problem(problem: NgpCartridgeProblem) -> Problem {
    use top_runtime::ngp_desktop::{GeometryError, HeaderError};
    let (summary, detail) = match problem {
        NgpCartridgeProblem::Header(HeaderError::Length) => (
            "This file is too short or too long to be a Neo Geo Pocket cartridge.",
            "header length",
        ),
        NgpCartridgeProblem::Header(HeaderError::Recognition) => (
            "This file has no Neo Geo Pocket cartridge header. If it is a homebrew game, choose Neo Geo Pocket or Neo Geo Pocket Color in this game's settings, then open it again.",
            "header recognition code",
        ),
        NgpCartridgeProblem::Header(HeaderError::Mode) => (
            "This Neo Geo Pocket header names a colour mode TopEmu does not know.",
            "header mode byte",
        ),
        NgpCartridgeProblem::Header(HeaderError::Entry) => (
            "This cartridge's start address is outside its image, so there is nothing to run.",
            "header entry point",
        ),
        NgpCartridgeProblem::Geometry(GeometryError::Length) => (
            "This cartridge image is empty or larger than the 4 MiB a Neo Geo Pocket can hold.",
            "flash length",
        ),
        NgpCartridgeProblem::Geometry(GeometryError::Inconsistent) => (
            "This cartridge image does not fit the flash chips it describes.",
            "flash geometry",
        ),
    };
    Problem::new(summary, detail)
}

/// What a staged Pocket start needs besides the cartridge bytes.
#[derive(Clone)]
#[allow(clippy::struct_excessive_bools)] // Independent boot and presentation switches.
pub(super) struct NgpStart {
    role: Role,
    /// Verified stock BIOS bytes, or `None` when the optional HLE BIOS is on.
    bios: Option<Box<[u8]>>,
    store: PathBuf,
    /// A virgin console profile at this boot, asked for in the settings.
    factory: bool,
    fixed_clock: bool,
    /// Fields of run-ahead the player stored. It is a live option, so it is
    /// applied after power-on rather than carried in the machine's identity.
    run_ahead: Option<NonZeroU8>,
    symbols: top_session::ngp_symbols::NgpSymbols,
    symbol_diagnostics: Vec<String>,
    /// LCD grid and ghosting, applied after power-on. Off shows the raw panel.
    lcd_grid: bool,
    lcd_ghosting: bool,
    /// The stock BIOS of the movie that this start plays.
    movie_bios: Option<Box<[u8]>>,
}

/// The run-ahead the player stored for this game, else for every game.
fn stored_run_ahead(config: &Config, key: &str) -> Option<NonZeroU8> {
    option(config, key, NGP_RUN_AHEAD_KEY)
        .and_then(|value| value.parse().ok())
        .and_then(NonZeroU8::new)
        .filter(|depth| depth.get() <= 2)
}

impl NgpStart {
    pub(super) fn symbols(&self) -> &top_session::ngp_symbols::NgpSymbols {
        &self.symbols
    }

    pub(super) fn symbol_diagnostics(&self) -> &[String] {
        &self.symbol_diagnostics
    }

    /// Where the clock starts. The host is read only if the setting asks for it.
    fn clock(&self) -> io::Result<ClockChoice> {
        if self.fixed_clock {
            Ok(FIXED_CLOCK)
        } else {
            super::clock::host_now().map(ClockChoice::Host)
        }
    }

    pub(super) const fn factory(&self) -> bool {
        self.factory
    }

    /// Take the stock BIOS that `movie` ran, whatever the settings say.
    ///
    /// # Errors
    /// The host has no usable BIOS for the console of the movie. The launch
    /// refuses one of another revision.
    pub(super) fn fit_movie(
        &mut self,
        movie: &BenchMovie,
        config: &Config,
        folders: &Folders,
    ) -> io::Result<()> {
        self.movie_bios = None;
        if let Some((role, sha256)) = movie_bios(movie) {
            let folder = folders.path(DataFolder::Bios, config);
            let bios = match recorded_bios(config, &folder, role, sha256) {
                Some(bios) => bios,
                None => load_bios_from(config, &folder, role)
                    .map_err(|problem| io::Error::other(problem.summary))?,
            };
            self.movie_bios = Some(bios);
        }
        Ok(())
    }

    /// The console the game starts on, as the menus name it.
    pub(super) const fn console(&self) -> &'static str {
        console(self.role)
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, None, options, move |_| {
            let launch = top_runtime::NgpLaunch {
                model: start.role,
                bios: start.bios.clone(),
                cartridge: Some(top_runtime::ngp_cartridge(bytes)),
                clock: start.clock()?,
                factory: start.factory,
            };
            let mut desktop = NgpDesktop::open(&start.store, launch)?;
            desktop.set_run_ahead(start.run_ahead);
            desktop.set_symbols(start.symbols);
            desktop.set_lcd(start.lcd_grid, start.lcd_ghosting);
            Ok(desktop)
        })
    }
}

impl<C: Clock + Send + 'static> Replays<C> for NgpStart {
    fn replay(
        &self,
        movie: Arc<BenchMovie>,
        clock: C,
        options: RuntimeOptions,
        image: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, None, options, move |_| {
            let media = NgpMedia {
                image,
                bios: start.movie_bios,
            };
            let mut desktop = from_movie(&movie, media).map_err(refused)?;
            desktop.set_run_ahead(start.run_ahead);
            desktop.set_symbols(start.symbols);
            desktop.set_lcd(start.lcd_grid, start.lcd_ghosting);
            Ok(desktop)
        })
    }
}

/// What the game's page says about its console and its save.
fn board_status(
    resolution: top_content::FamilyResolution,
    role: Role,
    hle: bool,
    facts: &CartridgeFacts,
) -> BoardStatus {
    let mut board = system_status(resolution);
    board.short = match role {
        Role::Ngp => "NGP",
        Role::Ngpc => "NGPC",
    }
    .into();
    board.full = format!("Runs on the {}. {}", console(role), board.full);
    if hle {
        board.full.push_str(
            " Using the optional HLE BIOS (no setup screens, limited shutdown and resume, BIOS-dependent titles may differ; refused under Hardcore, Ranked and Verify).",
        );
    }
    if let Some(reason) = facts.read_only {
        let _ = write!(board.full, " Saving is off. {reason}");
    }
    if !facts.color && role == Role::Ngpc {
        board
            .full
            .push_str(" A monochrome game: the console's BIOS chooses its palette.");
    }
    board
}

/// Stage a Pocket cartridge: check it, pick the console and the BIOS.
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
    let explicit = matches!(
        resolution.provenance,
        top_content::FamilyProvenance::Explicit | top_content::FamilyProvenance::Declaration
    );
    let facts = top_runtime::ngp_inspect_cartridge(&bytes, explicit).map_err(|problem| {
        refuse(
            matches!(
                problem,
                NgpCartridgeProblem::Header(top_runtime::ngp_desktop::HeaderError::Recognition)
            ),
            cartridge_problem(problem),
        )
    })?;
    let role = model(config, &key);
    let hle = stored_on(config, &key, NGP_HLE_BIOS_KEY);
    let bios = if hle {
        None
    } else {
        Some(load_bios(config, folders, role).map_err(|problem| refuse(false, problem))?)
    };
    let board = board_status(resolution, role, hle, &facts);
    let saves = folders.path(DataFolder::Saves, config);
    let files = crate::folders::GameFiles {
        save: ngp_store_dir(&saves),
        slots: std::array::from_fn(|i| {
            folders
                .path(DataFolder::States, config)
                .join(format!("ngp-{key}.slot{}.state", i + 1))
        }),
        notice: None,
    };
    // Reserve the shared preferences name after the cartridge checks.
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(false, load_error::from_start(&error, &source.path)))?;
    let (symbols, symbol_diagnostics) = symbol_sidecars(&source.path);
    let start = NgpStart {
        role,
        bios,
        store: ngp_store_dir(&saves),
        factory: option(config, &key, FACTORY_KEY) == Some(FACTORY_RESTORE),
        fixed_clock: option(config, &key, NGP_RTC_KEY) == Some("fixed"),
        run_ahead: stored_run_ahead(config, &key),
        symbols,
        symbol_diagnostics,
        lcd_grid: stored_on(config, &key, NGP_LCD_GRID_KEY),
        lcd_ghosting: stored_on(config, &key, NGP_LCD_GHOSTING_KEY),
        movie_bios: None,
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
        family: resolution.family,
        svp_cartridge_boot: false,
        movie: None,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Ngp(Box::new(start)),
        // The store folder holds the saves, not a per-game file.
        save_enabled: false,
        bytes,
    })
}

/// A headless Pocket: no store, so no durable profile and no host files
/// beyond the cartridge and the BIOS the configuration names. The clock is
/// the BIOS's fixed calendar unless the configuration asks for host time, so a
/// scripted run repeats.
///
/// # Errors
/// Says why the cartridge, the BIOS or the machine refused the start.
pub(crate) fn headless(
    config: &Config,
    key: &str,
    image: Vec<u8>,
    explicit: bool,
) -> io::Result<NgpDesktop> {
    top_runtime::ngp_inspect_cartridge(&image, explicit)
        .map_err(|problem| io::Error::other(cartridge_problem(problem).summary))?;
    let role = model(config, key);
    let bios = if stored_on(config, key, NGP_HLE_BIOS_KEY) {
        None
    } else {
        let folder = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
        Some(
            load_bios_from(config, folder, role)
                .map_err(|problem| io::Error::other(problem.summary))?,
        )
    };
    let clock = if option(config, key, NGP_RTC_KEY) == Some("host") {
        ClockChoice::Host(super::clock::host_now()?)
    } else {
        FIXED_CLOCK
    };
    let session = top_session::NgpSession::boot(top_session::NgpBoot {
        model: role,
        bios,
        cartridge: Some(top_runtime::ngp_cartridge(image)),
        clock,
        loaded: None,
        factory: false,
        instance: std::num::NonZeroU64::MIN,
    })
    .map_err(|error| {
        io::Error::other(format!("The Neo Geo Pocket refused this start: {error:?}"))
    })?;
    let mut desktop = NgpDesktop::new(session, None);
    desktop.set_run_ahead(stored_run_ahead(config, key));
    desktop.set_lcd(
        stored_on(config, key, NGP_LCD_GRID_KEY),
        stored_on(config, key, NGP_LCD_GHOSTING_KEY),
    );
    Ok(desktop)
}

/// A stored on/off LCD option. Anything other than `on` stays off.
fn stored_on(config: &Config, key: &str, name: &str) -> bool {
    option(config, key, name) == Some("on")
}

/// Take the one-shot "restore factory profile" choice out of the settings,
/// after a boot that used it. Returns whether anything changed.
pub(crate) fn consume_factory(config: &mut Config, key: &str) -> bool {
    let mut changed = false;
    for options in config
        .game_options
        .get_mut(key)
        .into_iter()
        .chain(std::iter::once(&mut config.options))
    {
        if options
            .get(FACTORY_KEY)
            .is_some_and(|value| value == FACTORY_RESTORE)
        {
            options.remove(FACTORY_KEY);
            changed = true;
        }
    }
    changed
}

/// `game.map` and `game.sym` beside the image. A missing file is nothing. A file
/// that is not a `TopEmu` text map is one message and does not stop the other.
fn symbol_sidecars(image: &Path) -> (top_session::ngp_symbols::NgpSymbols, Vec<String>) {
    use top_session::ngp_symbols::{MAX_BYTES, NgpSymbols};
    let mut texts = Vec::new();
    let mut diagnostics = Vec::new();
    for extension in ["map", "sym"] {
        let path = image.with_extension(extension);
        if !path.is_file() {
            continue;
        }
        let name = path.file_name().map_or_else(
            || extension.to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        match super::read_sidecar(&path, MAX_BYTES) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => texts.push((name, text)),
                Err(_) => diagnostics.push(format!("symbols not loaded: {name}: invalid UTF-8")),
            },
            Err(error) => diagnostics.push(format!("symbols not loaded: {name}: {error}")),
        }
    }
    let mut symbols = NgpSymbols::default();
    diagnostics.extend(
        symbols.import(
            texts
                .iter()
                .map(|(name, text)| (name.as_str(), text.as_str())),
        ),
    );
    (symbols, diagnostics)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_is_the_colour_console_and_a_choice_picks_the_mono_one() {
        let mut config = Config::default();
        assert_eq!(model(&config, "game"), Role::Ngpc);
        config.options.insert(NGP_MODEL_KEY.into(), "ngp".into());
        assert_eq!(model(&config, "game"), Role::Ngp);
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(NGP_MODEL_KEY.into(), "auto".into());
        assert_eq!(model(&config, "game"), Role::Ngpc);
        assert_eq!(model(&config, "other"), Role::Ngp);
    }

    #[test]
    fn run_ahead_outside_the_menu_is_ignored() {
        let mut config = Config::default();
        assert_eq!(stored_run_ahead(&config, "game"), None);
        config.options.insert(NGP_RUN_AHEAD_KEY.into(), "1".into());
        assert_eq!(stored_run_ahead(&config, "game"), NonZeroU8::new(1));
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(NGP_RUN_AHEAD_KEY.into(), "9".into());
        assert_eq!(stored_run_ahead(&config, "game"), None);
    }

    #[test]
    fn lcd_options_are_on_only_when_stored_as_on() {
        let mut config = Config::default();
        assert!(!stored_on(&config, "game", NGP_LCD_GRID_KEY));
        config
            .options
            .insert(NGP_LCD_GHOSTING_KEY.into(), "on".into());
        assert!(stored_on(&config, "game", NGP_LCD_GHOSTING_KEY));
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(NGP_LCD_GHOSTING_KEY.into(), "off".into());
        assert!(
            !stored_on(&config, "game", NGP_LCD_GHOSTING_KEY),
            "the game's own value wins"
        );
        config
            .options
            .insert(NGP_LCD_GRID_KEY.into(), "mesh".into());
        assert!(!stored_on(&config, "game", NGP_LCD_GRID_KEY));
    }

    #[test]
    fn the_factory_choice_is_taken_once_from_either_scope() {
        let mut config = Config::default();
        config
            .options
            .insert(FACTORY_KEY.into(), FACTORY_RESTORE.into());
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(FACTORY_KEY.into(), FACTORY_RESTORE.into());
        assert!(consume_factory(&mut config, "game"));
        assert!(!config.options.contains_key(FACTORY_KEY));
        assert!(!config.game_options["game"].contains_key(FACTORY_KEY));
        assert!(!consume_factory(&mut config, "game"));
    }

    #[test]
    fn a_missing_bios_is_explained_with_the_other_console_as_a_way_out() {
        let diagnostic = firmware::resolve(Role::Ngpc, None, None).unwrap_err();
        let problem = bios_problem(&diagnostic);
        assert!(problem.firmware);
        assert!(problem.summary.contains("Settings → BIOS"));
        assert!(problem.summary.contains("Neo Geo Pocket in its settings"));
        assert!(problem.summary.contains("HLE BIOS"));
        let diagnostic = firmware::resolve(Role::Ngp, None, Some(&[1, 2, 3])).unwrap_err();
        let problem = bios_problem(&diagnostic);
        assert!(problem.summary.contains("3 bytes"));
        assert!(problem.summary.contains("65536"));
    }

    #[test]
    fn hle_bios_boots_headless_without_a_firmware_file() {
        let mut config = Config::default();
        config.options.insert(NGP_HLE_BIOS_KEY.into(), "on".into());
        let mut image = vec![0xff; 0x8_0000];
        image[..64].fill(0);
        image[..28].copy_from_slice(b" LICENSED BY SNK CORPORATION");
        image[28..32].copy_from_slice(&0x20_0040u32.to_le_bytes());
        image[35] = 0x10;
        image[36..48].copy_from_slice(b"HLE HEADLESS");
        image[64..71].copy_from_slice(&[0xf1, 0, 0x40, 0, 0xa5, 0x68, 0xfe]);
        let desktop = headless(&config, "game", image, false).expect("HLE headless boots");
        assert_eq!(
            desktop.session().replay_identity().firmware,
            top_session::NgpFirmwareClass::Hle
        );
    }

    #[test]
    fn the_bios_rows_say_what_is_missing() {
        let folder = tempfile::tempdir().unwrap();
        let rows = bios_rows(&Config::default(), folder.path());
        assert_eq!(rows[0].key, BIOS_KEY_COLOR);
        assert_eq!(rows[1].key, BIOS_KEY_MONO);
        for row in &rows {
            assert!(row.warning);
            assert!(row.status.starts_with("Missing · "), "{}", row.status);
            assert!(row.status.contains("SHA-1"));
            assert!(!row.overridden);
        }
    }

    #[test]
    fn map_and_sym_sidecars_are_imported_beside_the_image() {
        use top_session::ngp_symbols::Cpu;
        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("game.ngp");
        std::fs::write(&image, []).unwrap();
        std::fs::write(dir.path().join("game.map"), "tlcs900 002000 Reset\n").unwrap();
        std::fs::write(dir.path().join("game.sym"), "name: EQU 0x0010\n").unwrap();
        let (symbols, diagnostics) = symbol_sidecars(&image);
        assert_eq!(
            symbols.lookup(Cpu::Tlcs900, "Reset"),
            Some(0x2000),
            "{diagnostics:?}"
        );
        assert!(
            diagnostics
                .iter()
                .any(|message| message.contains("game.sym")),
            "{diagnostics:?}"
        );
    }
}
