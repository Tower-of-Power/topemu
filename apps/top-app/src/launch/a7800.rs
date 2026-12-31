// SPDX-License-Identifier: MPL-2.0
//! Starting an Atari 7800 cartridge (ADR-0038).
//!
//! The header, the catalogue and the player's stored choices resolve to one
//! board. An image that nothing identifies, or whose header and catalogue
//! disagree, stops before anything starts and asks the player to pick. Every
//! start needs the region's console BIOS, and powers on once before it
//! replaces a running game, so that a refusal keeps that game.

use std::{io, path::Path, sync::Arc};

use top_content::{Source, firmware::Slot};
use top_runtime::{
    Clock, FrameReceiver, Runtime, RuntimeOptions,
    config::Config,
    launch::a7800::{
        self as rt, A7800_BOARDS, A7800_FROM_CATALOGUE, A7800_FROM_HEADER, BoardChoice,
        BoardConfig, Expansion, Image, LaunchError, Mapper, Pokey, PowerOnError, PreflightError,
        Region, Resolution, ResolveError, Window,
    },
    movie::BenchMovie,
};
use top_session::{AUTO_BOARD, a7800::debug::symbols::A7800Symbols};
use top_ui::settings::{CartridgePage, DataFolder};

use super::{
    BoardSource, BoardStatus, Launch, Refusal, Staged, pbc_option, replay::Replays, system_status,
};
use crate::{
    folders::{Folders, GameFiles},
    load_error::{A7800Problem, Problem, ProblemKind},
};

/// A cartridge layout the player has to pick before the game can start.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BoardPrompt {
    pub key: String,
    pub file_len: usize,
    /// The header and the catalogue disagree, rather than nothing knowing.
    pub conflict: bool,
    /// Stored board ids, in the order the dialog lists them.
    pub choices: Vec<&'static str>,
}

/// Resolved Atari 7800 launch bundle ready to spawn on the runtime thread.
#[derive(Clone)]
pub(crate) struct A7800Start {
    prepared: rt::Prepared,
    region: Region,
    symbols: A7800Symbols,
    pub(super) symbol_diagnostics: Vec<String>,
}

impl A7800Start {
    /// The stores the running console locks: the cartridge battery, and the
    /// High Score Cartridge's scores and the `SaveKey` or `AtariVox` memory,
    /// which every game shares.
    pub(super) fn stores(&self) -> impl Iterator<Item = &Path> {
        [
            self.prepared.save_path(),
            self.prepared.hsc_path(),
            self.prepared.eeprom_path(),
        ]
        .into_iter()
        .flatten()
    }

    pub(super) fn has_symbols(&self) -> bool {
        !self.symbols.is_empty()
    }

    pub(super) const fn region_label(&self) -> &'static str {
        region_label(self.region)
    }

    pub(super) fn diagnostic_firmware(&self) -> crate::diagnostic_log::Firmware {
        crate::diagnostic_log::Firmware::Known(
            format!("Atari 7800 {} BIOS", region_label(self.region)),
            "Verified by SHA-1".into(),
        )
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        for parent in self.stores().filter_map(Path::parent) {
            std::fs::create_dir_all(parent)?;
        }
        self.prepared
            .clone()
            .spawn_with_symbols(clock, options, self.symbols.clone())
    }
}

impl<C: Clock + Send + 'static> Replays<C> for A7800Start {
    fn replay(
        &self,
        movie: Arc<BenchMovie>,
        clock: C,
        options: RuntimeOptions,
        _: Vec<u8>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        self.prepared
            .clone()
            .replay(movie, clock, options, self.symbols.clone())
    }
}

const fn region_label(region: Region) -> &'static str {
    match region {
        Region::Ntsc => "NTSC",
        Region::Pal => "PAL",
    }
}

/// The name of a stored board id, as the dialog and the Cartridge page say it.
pub(crate) fn choice_label(id: &str) -> String {
    let english = match id {
        A7800_FROM_HEADER => "Follow the file's header",
        A7800_FROM_CATALOGUE => "Follow the cartridge database",
        "linear" => "Flat ROM",
        "linear-ram16" => "Flat ROM with 16 KiB RAM",
        "supergame" => "SuperGame banks",
        "supergame-ram16" => "SuperGame with 16 KiB RAM",
        "supergame-ram32" => "SuperGame with 32 KiB RAM",
        "supergame-exrom" => "SuperGame with an extra ROM bank",
        "linear-bankset" => "Bankset flat ROM",
        "supergame-bankset" => "Bankset SuperGame",
        "activision" => "Activision banks",
        "absolute" => "Absolute banks",
        other => other,
    };
    top_ui::settings::option_text::keyed("a7800-board", id, english)
}

/// The board the player picked, or a header or catalogue authority.
fn saved_board<'a>(config: &'a Config, key: &str) -> Option<&'a str> {
    config.game_boards.get(key).map(String::as_str)
}

fn chosen(config: &Config, key: &str, bytes: &[u8]) -> BoardChoice {
    rt::board_choice(bytes, saved_board(config, key), |name| {
        pbc_option(config, key, name)
    })
}

/// The High Score Cartridge choice of a game: its own, else the global one.
fn hsc_choice(config: &Config, key: &str) -> rt::HscChoice {
    pbc_option(config, key, rt::A7800_HSC_KEY)
        .and_then(rt::HscChoice::from_key)
        .unwrap_or(config.a7800_hsc)
}

/// The game's board as the header, the catalogue and the player's choices
/// describe it. A start also needs the music data of a catalogued `BupChip`
/// cartridge, which [`stage`] looks for.
fn resolve<'a>(
    config: &Config,
    key: &str,
    bytes: &'a [u8],
) -> Result<Resolution<'a>, ResolveError> {
    rt::resolve_with_music(
        bytes,
        chosen(config, key, bytes),
        hsc_choice(config, key).expansion(),
        true,
    )
}

/// The payload length without the A78 envelope.
fn payload_len(bytes: &[u8]) -> usize {
    Image::parse(bytes).map_or(bytes.len(), |image| image.payload.len())
}

/// The prompt a refused resolution asks, when picking a board can answer it.
fn prompt(key: &str, bytes: &[u8], error: ResolveError) -> Option<BoardPrompt> {
    let conflict = matches!(error, ResolveError::Conflict(_));
    let choices = match error {
        ResolveError::Conflict(_) => vec![A7800_FROM_HEADER, A7800_FROM_CATALOGUE],
        ResolveError::Ambiguous { .. } | ResolveError::MissingEvidence => {
            rt::boards_for(payload_len(bytes))
        }
        _ => return None,
    };
    (!choices.is_empty()).then(|| BoardPrompt {
        key: key.to_owned(),
        file_len: payload_len(bytes),
        conflict,
        choices,
    })
}

fn resolve_problem(error: ResolveError) -> Problem {
    let problem = match error {
        ResolveError::Header(_) => A7800Problem::Header,
        ResolveError::Firmware(_) => A7800Problem::FirmwareImage,
        ResolveError::Ambiguous { .. } | ResolveError::MissingEvidence => A7800Problem::NoLayout,
        ResolveError::Conflict(_) => A7800Problem::Conflict,
        ResolveError::UnsupportedMedia { .. } => A7800Problem::Unsupported,
    };
    Problem::a7800(problem, format!("Atari 7800: {error:?}"))
}

/// Turn a preparation error into the player's words. The BIOS refusals are
/// typed inside the I/O error.
fn prepare_problem(error: &io::Error, region: Region, path: &Path) -> Problem {
    let slot = rt::firmware_slot(region);
    let problem = error
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<PowerOnError>())
        .and_then(|error| match error {
            PowerOnError::BiosMissing(_) => Some(A7800Problem::BiosMissing(slot)),
            PowerOnError::BiosWrong(_) => Some(A7800Problem::BiosWrong(slot)),
            PowerOnError::BiosAmbiguous(_) => Some(A7800Problem::BiosAmbiguous(slot)),
            PowerOnError::HscRomMissing => Some(A7800Problem::BiosMissing(Slot::A7800HscRom)),
            PowerOnError::HscRomWrong => Some(A7800Problem::BiosWrong(Slot::A7800HscRom)),
            PowerOnError::HscRomAmbiguous => Some(A7800Problem::BiosAmbiguous(Slot::A7800HscRom)),
            _ => None,
        });
    match problem {
        Some(problem) => Problem::a7800(problem, error.to_string()),
        None => crate::load_error::from_start(error, path),
    }
}

fn preflight_problem(
    error: PreflightError,
    save: &Path,
    scores: &Path,
    eeprom: &Path,
    rom: &Path,
) -> Problem {
    match error {
        PreflightError::Save { path, error } => crate::load_error::from_start(&error, &path),
        PreflightError::Launch(LaunchError::Board(PowerOnError::HscSramSize(actual))) => {
            crate::load_error::battery_size(scores, actual, 2048)
        }
        PreflightError::Launch(LaunchError::Board(PowerOnError::BatterySize {
            expected,
            actual,
        })) => size_problem(save, actual, expected),
        PreflightError::Launch(LaunchError::Board(PowerOnError::EepromSize {
            expected,
            actual,
        })) => size_problem(eeprom, actual, expected),
        PreflightError::Launch(error) => {
            Problem::a7800(A7800Problem::Unsupported, error_text(&error))
        }
        PreflightError::Content(text) => {
            Problem::a7800(A7800Problem::Header, format!("{text} ({})", rom.display()))
        }
    }
}

/// A save file of the wrong size. `expected` is `None` when the board has
/// nothing to hold it.
fn size_problem(path: &Path, actual: usize, expected: Option<usize>) -> Problem {
    match expected {
        Some(expected) => crate::load_error::battery_size(path, actual, expected),
        None => Problem::typed(
            ProblemKind::BatterySize {
                save: path.to_owned(),
            },
            "",
            format!("This cartridge has no save memory, but the file holds {actual} bytes."),
        ),
    }
}

fn error_text(error: &LaunchError) -> String {
    format!("Atari 7800: {error}")
}

/// What is plugged into each jack, for the board status.
fn describe(board: &BoardConfig) -> String {
    let mapper = match board.mapper {
        Mapper::Linear => "Flat ROM",
        Mapper::SuperGame => "SuperGame",
        Mapper::Absolute => "Absolute",
        Mapper::Activision => "Activision",
        Mapper::Souper => "Souper",
    };
    let mut parts = vec![if board.bankset {
        format!("Bankset {mapper}")
    } else {
        mapper.to_owned()
    }];
    match board.window {
        Window::Unclaimed | Window::ExFix => {}
        Window::ExRom => parts.push("extra ROM bank".into()),
        Window::Ram(ram) => parts.push(format!("{} KiB RAM", ram.capacity / 1024)),
    }
    match board.pokey {
        Pokey::None => {}
        Pokey::At0440 => parts.push("POKEY at $0440".into()),
        Pokey::At0450 => parts.push("POKEY at $0450".into()),
        Pokey::Dual0440And0450 => parts.push("two POKEYs".into()),
        Pokey::At0800 => parts.push("POKEY at $0800".into()),
        Pokey::At4000 => parts.push("POKEY at $4000".into()),
    }
    if board.ym2151 {
        parts.push("YM2151".into());
    }
    match board.expansion {
        Expansion::None => {}
        Expansion::HighScore => parts.push("High Score Cartridge".into()),
        Expansion::Xm => parts.push("XM".into()),
    }
    parts.push(region_label(board.region).into());
    parts.join(" · ")
}

fn build_board_status(
    resolution: top_content::FamilyResolution,
    resolved: &Resolution<'_>,
    picked: bool,
) -> BoardStatus {
    let mut status = system_status(resolution);
    let board = describe(resolved.board());
    let (source, evidence) = if picked {
        (BoardSource::Explicit, "You chose this cartridge layout.")
    } else if resolved.image.header.is_some() {
        (BoardSource::Header, "Identified by the cartridge header.")
    } else {
        (
            BoardSource::Catalogue,
            "Identified by the cartridge catalogue.",
        )
    };
    status.short = format!("7800 · {}", region_label(resolved.board().region));
    status.full = format!("{board}. {evidence}");
    status.source = source;
    status
}

/// The console's battery file and save-state slots.
fn files(folders: &Folders, config: &Config, key: &str, battery: Option<&Path>) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: battery.map_or_else(|| saves.join(format!("a7800-{key}.sav")), Path::to_path_buf),
        slots: std::array::from_fn(|i| states.join(format!("a7800-{key}.slot{}.state", i + 1))),
        notice: None,
    }
}

/// Stage an Atari 7800 cartridge before touching any running game.
#[allow(clippy::too_many_lines)] // Keep resolution, firmware and save preflight transactional.
pub(super) fn stage(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: top_content::FamilyResolution,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal::new(&source, Some(key.clone()), problem);
    let mut choice = chosen(config, &key, &bytes);
    let picked = saved_board(config, &key).is_some_and(|board| A7800_BOARDS.contains(&board));
    let expansion = hsc_choice(config, &key).expansion();
    let loose = source.member.is_none().then_some(source.path.as_path());
    // The player's own choice comes before a CDF.
    let listed = loose
        .filter(|_| choice == BoardChoice::Auto)
        .and_then(|rom| rt::cdf_board(&bytes, rom));
    if let Some(board) = listed {
        choice = BoardChoice::Explicit(board);
    }
    let (music, music_error) = match rt::cartridge_music(&bytes, choice, expansion, loose) {
        Ok(music) => (music, None),
        Err(error) => (None, Some(error)),
    };
    let (region, board) = match rt::resolve_with_music(&bytes, choice, expansion, music.is_some()) {
        Ok(resolved) => {
            let mut status = build_board_status(resolution, &resolved, picked || listed.is_some());
            if listed.is_some() {
                status.full = format!(
                    "{}. Identified by the CDF file next to the game.",
                    describe(resolved.board())
                );
            }
            if music.is_some() {
                status.full.push_str(" BupChip music loaded.");
            } else if let Some(error) = &music_error {
                status.full.push_str(" No BupChip music: ");
                status.full.push_str(error);
                status.full.push('.');
            }
            (resolved.board().region, status)
        }
        Err(error) if rt::needs_music(error) => {
            return Err(refuse(match music_error {
                Some(detail) => Problem::a7800(A7800Problem::MusicDamaged, detail),
                None => {
                    Problem::a7800(A7800Problem::MusicMissing, format!("Atari 7800: {error:?}"))
                }
            }));
        }
        Err(error) => {
            let Some(prompt) = prompt(&key, &bytes, error) else {
                return Err(refuse(resolve_problem(error)));
            };
            let problem = Problem::a7800(
                if prompt.conflict {
                    A7800Problem::Conflict
                } else {
                    A7800Problem::BoardNeeded
                },
                format!("Atari 7800: {error:?} ({} bytes)", prompt.file_len),
            );
            let mut refusal = refuse(problem);
            refusal.a7800_board = Some(Box::new(prompt));
            return Err(refusal);
        }
    };

    let bios_dir = folders.path(DataFolder::Bios, config);
    let saves_dir = folders.path(DataFolder::Saves, config);
    let prepared = rt::Prepared::new_with_hsc(
        bytes.clone(),
        choice,
        hsc_choice(config, &key),
        |slot| crate::bios::path(config, slot.key()).map(Path::to_path_buf),
        Some(&bios_dir),
        Some(&saves_dir),
        music,
    )
    .map_err(|error| refuse(prepare_problem(&error, region, &source.path)))?
    .with_settings(rt::Settings::read(|name| pbc_option(config, &key, name)));
    let save = prepared.save_path().map(Path::to_path_buf);
    let scores = prepared.hsc_path().map(Path::to_path_buf);
    let eeprom = prepared.eeprom_path().map(Path::to_path_buf);
    prepared.preflight().map_err(|error| {
        refuse(preflight_problem(
            error,
            save.as_deref().unwrap_or(&source.path),
            scores.as_deref().unwrap_or(&source.path),
            eeprom.as_deref().unwrap_or(&source.path),
            &source.path,
        ))
    })?;

    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(crate::load_error::from_start(&error, &source.path)))?;

    let files = files(folders, config, &key, save.as_deref());
    let (symbols, symbol_diagnostics) = if source.member.is_none() {
        super::a7800_symbols::discover(&source.path)
    } else {
        Default::default()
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
        svp_cartridge_boot: false,
        movie: None,
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::A7800(Box::new(A7800Start {
            prepared,
            region,
            symbols,
            symbol_diagnostics,
        })),
        save_enabled: save.is_some(),
        bytes,
    })
}

/// Stage an Atari 2600 cartridge whose player selected the Atari 7800 board.
#[allow(clippy::too_many_arguments)] // The resolved cartridge and its library entry travel together.
pub(super) fn stage_2600_cart(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    settings: top_session::A2600Settings,
    catalogued: bool,
    mut board: BoardStatus,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal::new(&source, Some(key.clone()), problem);
    let region = top_session::A7800Session::compatibility_region(settings.config.standard)
        .map_err(|error| refuse(Problem::new(error.to_string(), error.to_string())))?;
    let bios_dir = folders.path(DataFolder::Bios, config);
    let saves_dir = folders.path(DataFolder::Saves, config);
    let prepared = rt::Prepared::new_2600_cart(
        bytes.clone(),
        settings,
        catalogued,
        |slot| crate::bios::path(config, slot.key()).map(Path::to_path_buf),
        Some(&bios_dir),
        Some(&saves_dir),
    )
    .map_err(|error| refuse(prepare_problem(&error, region, &source.path)))?
    .with_settings(rt::Settings::read(|name| pbc_option(config, &key, name)));
    prepared.preflight().map_err(|error| {
        refuse(preflight_problem(
            error,
            &source.path,
            &source.path,
            prepared.eeprom_path().unwrap_or(&source.path),
            &source.path,
        ))
    })?;
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(crate::load_error::from_start(&error, &source.path)))?;

    let files = files(folders, config, &key, None);
    board.short = format!("{} · 7800", board.short);
    board.full.push_str(" Hardware: Atari 7800.");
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
        family: top_content::Family::Atari2600,
        svp_cartridge_boot: false,
        movie: None,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::A7800(Box::new(A7800Start {
            prepared,
            region,
            // 7800 sidecars describe the 7800 cartridge map, not a 2600 cart.
            symbols: A7800Symbols::default(),
            symbol_diagnostics: Vec::new(),
        })),
        save_enabled: false,
        bytes,
    })
}

/// The board in words, for the library's details; `None` when the image does
/// not resolve.
pub(crate) fn describe_board_short(config: &Config, key: &str, bytes: &[u8]) -> Option<String> {
    let resolved = resolve(config, key, bytes).ok()?;
    Some(describe(resolved.board()))
}

/// Save-state paths for a library entry. A cartridge battery, which only a
/// running board names, is not listed here.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    files(folders, config, key, None)
}

/// The Cartridge page: the board in use, the layouts that fit and the sound
/// chip.
pub(crate) fn cartridge_page(page: &mut CartridgePage, config: &Config, key: &str, bytes: &[u8]) {
    let saved = saved_board(config, key);
    let mut choices = vec![AUTO_BOARD];
    let header = Image::parse(bytes).is_ok_and(|image| image.header.is_some());
    if header {
        choices.push(A7800_FROM_HEADER);
    }
    choices.extend(rt::boards_for(payload_len(bytes)));
    if saved == Some(A7800_FROM_CATALOGUE) {
        choices.push(A7800_FROM_CATALOGUE);
    }
    page.choices = choices
        .into_iter()
        .map(|id| {
            let label = if id == AUTO_BOARD {
                top_i18n::t!("settings-cartridge-auto")
            } else {
                choice_label(id)
            };
            (id.to_owned(), label)
        })
        .collect();
    saved.unwrap_or(AUTO_BOARD).clone_into(&mut page.selected);
    page.a7800 = true;
    page.launch_options.push((
        rt::sound_option(),
        pbc_option(config, key, rt::A7800_SOUND_KEY).map(str::to_owned),
    ));
    match resolve(config, key, bytes) {
        Ok(resolved) => {
            page.in_use = describe(resolved.board());
            page.problem = false;
        }
        Err(error) => {
            page.in_use = resolve_problem(error).summary;
            page.problem = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stored_board_has_a_name() {
        for id in A7800_BOARDS
            .into_iter()
            .chain([A7800_FROM_HEADER, A7800_FROM_CATALOGUE])
        {
            assert_ne!(choice_label(id), id, "{id} has no label");
        }
    }

    #[test]
    fn a_file_that_names_no_board_asks_which_it_uses() {
        let bytes = vec![0_u8; 32 * 1024];
        let asked = prompt("game", &bytes, ResolveError::MissingEvidence).expect("a prompt");
        assert!(!asked.conflict);
        assert_eq!(asked.file_len, bytes.len());
        assert_eq!(asked.choices, rt::boards_for(bytes.len()));
    }
}
