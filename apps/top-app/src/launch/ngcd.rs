// SPDX-License-Identifier: MPL-2.0
//! Neo Geo CD desktop profile and disc preflight.
use std::{
    io,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use top_content::{
    DiscEvidence, DiscFamily, DiscIdentification, ImportOptions, IsoDiagnostic, OperaDiagnostic,
    ResidentDisc, Source, StreamOptions,
    firmware::{
        identity::local_first,
        images,
        ngcd::{
            self, Board, Cause, Diagnostic, Entry, Region, Request, Resolved, Revision, Role,
            Selection, Strap,
        },
    },
};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionValue};
use top_runtime::{Clock, Runtime, RuntimeOptions, config::Config, content_key};
use top_session::{
    CdSpeed, HARDCORE_PROTECTION_NOTICE, NGCD_PROTECTION_OPTION_KEY, NGCD_RUN_AHEAD_KEY,
    NGCD_SPEED_OPTION_KEY, NgcdOptions, NgcdSession, ProtectionMode, SPEED_QUALIFICATION_LABEL,
    is_speed_available, native_only_reason, ngcd_protection_option, ngcd_speed_option,
    qualified_speeds,
};
use top_ui::{
    settings::{BiosRow, DataFolder},
    shell::BoardSource,
};

use super::{BoardStatus, Launch, Refusal, Staged, neo_symbols::NeoSidecars};
use crate::{
    GameRuntime,
    folders::{Folders, GameFiles},
    load_error::Problem,
};

pub(crate) const NAME: &str = "Neo Geo CD";
pub(crate) const PLAYER: &str = "Neo Geo CD (no disc)";
const PAGE: &str = "general";
const MODEL: &str = "ngcd_model";
const BIOS: &str = "ngcd_bios";
const REGION: &str = "ngcd_region";

pub(crate) fn game_key(key: &str) -> bool {
    content_key::is_ngcd(key)
}

pub(crate) fn category() -> OptionCategory {
    OptionCategory {
        key: PAGE.into(),
        label: "General".into(),
        description: "Choose the console profile. Add firmware files in the BIOS section above."
            .into(),
    }
}

pub(crate) fn options() -> [OptionDef; 6] {
    let row = |key: &str,
               label: &str,
               description: &str,
               values: &[(&str, &str)],
               default: &str,
               cold: bool| OptionDef {
        key: key.into(),
        label: label.into(),
        description: description.into(),
        category: Some(PAGE.into()),
        values: values
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: default.into(),
        takes_effect_on_load: cold,
        enhancement: Some(if cold {
            EnhancementClass::Configuration
        } else {
            // Run-ahead, the only live row, shows a future picture.
            EnhancementClass::InformedPresentation
        }),
    };
    let mut protection = ngcd_protection_option();
    protection.category = Some(PAGE.into());
    [
        row(
            MODEL,
            "Console model",
            "Top loader uses the early CDM3 board.",
            &[
                ("front", "Front loader"),
                ("top", "Top loader"),
                ("cdz", "CDZ"),
            ],
            "top",
            true,
        ),
        row(
            BIOS,
            "BIOS",
            "Universe BIOS 3.3 supports all models. Version 3.2 requires CDZ.",
            &[
                ("stock", "Original for the model"),
                ("universe", "Universe BIOS"),
            ],
            "stock",
            true,
        ),
        row(
            REGION,
            "Region",
            "Sets the console’s region. On Front loader and CDZ, choosing USA or Europe uses a region override. Asia uses the Europe setting.",
            &[
                ("japan", "Japan"),
                ("usa", "USA"),
                ("europe", "Europe"),
                ("asia", "Asia (Europe setting)"),
            ],
            "japan",
            true,
        ),
        speed_option(None),
        protection,
        row(
            NGCD_RUN_AHEAD_KEY,
            "Run-ahead",
            "Predicts video ahead of audio.",
            &[("0", "Off"), ("1", "1 frame"), ("2", "2 frames")],
            "0",
            false,
        ),
    ]
}

pub(crate) fn option<'a>(config: &'a Config, game: &str, key: &str) -> Option<&'a str> {
    config
        .game_options
        .get(game)
        .and_then(|options| options.get(key))
        .or_else(|| config.options.get(key))
        .map(String::as_str)
}

#[derive(Clone, Copy)]
pub(crate) enum Slot {
    Front,
    Top,
    Cdz,
    Universe,
    Zoom,
}

impl Slot {
    const ALL: [Self; 5] = [
        Self::Front,
        Self::Top,
        Self::Cdz,
        Self::Universe,
        Self::Zoom,
    ];

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|slot| slot.key() == key)
    }

    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Front => "ngcd-front",
            Self::Top => "ngcd-top",
            Self::Cdz => "ngcd-cdz",
            Self::Universe => "ngcd-universe",
            Self::Zoom => "ngcd-zoom",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Front => "Neo Geo CD · Front loader BIOS",
            Self::Top => "Neo Geo CD · Top loader BIOS",
            Self::Cdz => "Neo Geo CD · CDZ BIOS",
            Self::Universe => "Neo Geo CD · Universe BIOS",
            Self::Zoom => "Neo Geo CD · Zoom ROM",
        }
    }

    const fn files(self) -> &'static str {
        match self {
            Self::Front => "FRONT-SP1 (front-sp1.bin or neocd_f.rom)",
            Self::Top => "TOP-SP1 (top-sp1.bin or neocd_t.rom)",
            Self::Cdz => "TOP-SPD (top-spd.bin or neocd_z.rom)",
            Self::Universe => "uni-bioscd33.rom (or uni-bioscd32.rom on CDZ)",
            Self::Zoom => "000-lo.lo",
        }
    }

    fn accepts(self, entry: Entry) -> bool {
        match self {
            Self::Front => entry.revision == Some(Revision::FrontStock),
            Self::Top => entry.revision == Some(Revision::EarlyTopStock),
            Self::Cdz => entry.revision == Some(Revision::CdzStock),
            Self::Universe => matches!(
                entry.revision,
                Some(Revision::Universe32 | Revision::Universe33)
            ),
            Self::Zoom => entry.role() == Role::Zoom,
        }
    }

    pub(crate) fn inspect(self, path: &Path) -> io::Result<Entry> {
        ngcd::inspect(path)?
            .filter(|entry| self.accepts(*entry))
            .ok_or_else(|| {
                io::Error::other(format!(
                    "The file does not match the firmware catalogue for {}. Choose {}.",
                    self.label(),
                    self.files()
                ))
            })
    }
}

#[derive(Default)]
pub(crate) struct Inventory(Vec<(Entry, PathBuf)>);

impl Inventory {
    pub(crate) fn scan(folder: &Path) -> Self {
        let mut files = ngcd::scan(folder);
        // A stable sort keeps loose files before archive members.
        files.sort_by_key(|(entry, _)| entry.revision == Some(Revision::Universe32));
        Self(files)
    }

    fn find(&self, slot: Slot, board: Board) -> Option<&Path> {
        self.0
            .iter()
            .find(|(entry, _)| {
                slot.accepts(*entry)
                    && (entry.revision != Some(Revision::Universe32) || board == Board::Cdz)
            })
            .map(|(_, path)| path.as_path())
    }

    pub(crate) fn rows(&self, config: &Config) -> Vec<BiosRow> {
        Slot::ALL
            .into_iter()
            .map(|slot| {
                let explicit = crate::bios::path(config, slot.key());
                let path = explicit.or_else(|| self.find(slot, Board::Cdz));
                let (status, warning) = match path.map(|path| (path, slot.inspect(path))) {
                    Some((path, Ok(entry))) => (
                        format!(
                            "{} · {}",
                            images::label(path),
                            entry.revision.map_or("Verified zoom ROM", revision_name)
                        ),
                        false,
                    ),
                    Some((path, Err(error))) => (format!("{} · {error}", path.display()), true),
                    None => (format!("Missing · {}", slot.files()), true),
                };
                BiosRow {
                    key: slot.key(),
                    label: slot.label(),
                    status,
                    detail: slot.files().into(),
                    overridden: explicit.is_some(),
                    warning,
                    alternative_boot: None,
                    candidates: Vec::new(),
                }
            })
            .collect()
    }
}

fn filename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn revision_name(revision: Revision) -> &'static str {
    match revision {
        Revision::FrontStock => "FRONT-SP1",
        Revision::EarlyTopStock => "TOP-SP1",
        Revision::CdzStock => "TOP-SPD",
        Revision::Universe32 => "Universe BIOS CD 3.2",
        Revision::Universe33 => "Universe BIOS CD 3.3",
        _ => "Diagnostic BIOS",
    }
}

const fn model_name(board: Board) -> &'static str {
    match board {
        Board::Front => "Front loader",
        Board::EarlyTop => "Top loader",
        Board::LateTop => "Late top loader",
        Board::Cdz => "CDZ",
    }
}

const fn region_name(region: Region) -> &'static str {
    match region {
        Region::Japan => "Japan",
        Region::Usa => "USA",
        Region::Europe => "Europe",
    }
}

pub(crate) fn profile_options(config: &Config, key: &str) -> [Option<String>; 3] {
    [MODEL, BIOS, REGION].map(|name| option(config, key, name).map(str::to_owned))
}

fn is_universe_cdz(resolved: &Resolved) -> bool {
    resolved.profile.board == Board::Cdz
        && matches!(
            resolved.system.revision,
            Some(Revision::Universe32 | Revision::Universe33)
        )
}

pub(crate) struct ProfileStatus {
    pub text: String,
    pub speed: OptionDef,
    pub universe_cdz_blank_card: bool,
}

impl ProfileStatus {
    /// Why it is not known what a game starts with.
    pub(crate) fn unknown(text: String) -> Self {
        Self {
            text,
            speed: speed_option(None),
            universe_cdz_blank_card: false,
        }
    }
}

pub(crate) fn profile_status(
    config: &Config,
    key: &str,
    directory: &Path,
    save_dir: &Path,
) -> ProfileStatus {
    let resolved = resolve_from(config, key, directory);
    let universe_cdz_blank_card = resolved.as_ref().is_ok_and(|resolved| {
        is_universe_cdz(resolved)
            && top_runtime::ngcd_card_is_blank(save_dir, resolved.profile).unwrap_or(false)
    });
    let text = match &resolved {
        Ok(resolved) => {
            let bios = resolved.system.revision.map_or("System ROM", revision_name);
            let model = model_name(resolved.profile.board);
            let region = region_name(resolved.profile.region);
            let setup = if universe_cdz_blank_card {
                " Once per card, in the CD player press Select, set SYSTEM to CDZ and press C to save."
            } else {
                ""
            };
            format!("Ready to start with {model}, {region}, and {bios}.{setup}")
        }
        Err(problem) => problem.summary.clone(),
    };
    ProfileStatus {
        text,
        speed: speed_option(resolved.as_ref().ok()),
        universe_cdz_blank_card,
    }
}

pub(crate) struct PreparedUniverseCardJob {
    resolved: Resolved,
    save_dir: PathBuf,
}

#[expect(clippy::result_large_err, reason = "Cold launch-error path.")]
pub(crate) fn stage_universe_card_prep(
    config: &Config,
    key: &str,
    bios_dir: &Path,
    save_dir: PathBuf,
) -> Result<PreparedUniverseCardJob, Problem> {
    let resolved = resolve_from(config, key, bios_dir)?;
    if !is_universe_cdz(&resolved) {
        return Err(Problem::new(
            "Select CDZ and Universe BIOS in Neo Geo CD settings before preparing a card.",
            format!(
                "Current profile: {} · {}.",
                model_name(resolved.profile.board),
                resolved.system.revision.map_or("System ROM", revision_name),
            ),
        ));
    }
    let card_path = save_dir.join(top_session::ngcd_card_filename(resolved.profile));
    match top_runtime::ngcd_card_is_blank(&save_dir, resolved.profile) {
        Ok(true) => Ok(PreparedUniverseCardJob { resolved, save_dir }),
        Ok(false) => Err(Problem::new(
            "The Neo Geo CD memory card for this profile is not blank, so it was left untouched.",
            card_path.display().to_string(),
        )),
        Err(error) => Err(Problem::new(
            format!("Could not inspect the Neo Geo CD memory card: {error}"),
            card_path.display().to_string(),
        )),
    }
}

pub(crate) fn run_universe_card_prep(job: PreparedUniverseCardJob) -> Result<PathBuf, String> {
    let profile = job.resolved.profile;
    match top_runtime::ngcd_card_is_blank(&job.save_dir, profile) {
        Ok(true) => {}
        Ok(false) => {
            return Err(
                "The Neo Geo CD memory card for this profile is no longer blank, so it was left untouched."
                    .into(),
            );
        }
        Err(error) => {
            return Err(format!(
                "Could not inspect the Neo Geo CD memory card: {error}"
            ));
        }
    }
    let card = top_session::prepare_universe_cdz_card(profile, job.resolved.firmware)
        .map_err(|error| format!("Could not prepare the Neo Geo CD memory card: {error}."))?;
    top_runtime::save_prepared_ngcd_card_if_blank(&job.save_dir, profile, &card).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            "The Neo Geo CD memory card for this profile is no longer blank, so it was left untouched."
                .into()
        } else {
            format!("Could not save the prepared Neo Geo CD memory card: {error}")
        }
    })
}

fn speed_option(resolved: Option<&Resolved>) -> OptionDef {
    let (board, speeds, reason) = if let Some(resolved) = resolved {
        let board = resolved.profile.board;
        let hash = resolved.firmware.identity().system_sha256;
        (
            Some(board),
            qualified_speeds(board, hash),
            native_only_reason(board, hash),
        )
    } else {
        (
            None,
            vec![CdSpeed::Native],
            Some("Set up the BIOS to see qualified speeds."),
        )
    };
    let mut speed = ngcd_speed_option(board, speeds, reason);
    speed.category = Some(PAGE.into());
    speed
}

fn drive_options(config: &Config, key: &str, board: Board, hash: [u8; 32]) -> NgcdOptions {
    let choices = |name| {
        config
            .game_options
            .get(key)
            .and_then(|options| options.get(name))
            .into_iter()
            .chain(config.options.get(name))
    };
    NgcdOptions {
        speed: choices(NGCD_SPEED_OPTION_KEY)
            .filter_map(|value| CdSpeed::from_key(value))
            .find(|&speed| is_speed_available(board, hash, speed))
            .unwrap_or_default(),
        protection: choices(NGCD_PROTECTION_OPTION_KEY)
            .find_map(|value| ProtectionMode::from_key(value))
            .unwrap_or_default(),
        ..NgcdOptions::default()
    }
}

/// [`resolve`] with the BIOS folder `directory`. Cloud-only files are read only
/// when the others are not enough.
#[expect(clippy::result_large_err, reason = "Cold launch-error path.")]
fn resolve_from(config: &Config, key: &str, directory: &Path) -> Result<Resolved, Problem> {
    local_first(
        || resolve(config, key, &Inventory::scan(directory)),
        Result::is_ok,
    )
}

#[allow(clippy::result_large_err)] // Cold launch-error path.
fn resolve(config: &Config, key: &str, inventory: &Inventory) -> Result<Resolved, Problem> {
    let invalid = |field, value| {
        Problem::new(
            format!("Choose a supported {field} in Neo Geo CD settings."),
            format!("Unrecognized saved {field} {value:?}."),
        )
    };
    let (board, stock_slot) = match option(config, key, MODEL).unwrap_or("top") {
        "front" => (Board::Front, Slot::Front),
        "top" => (Board::EarlyTop, Slot::Top),
        "cdz" => (Board::Cdz, Slot::Cdz),
        value => return Err(invalid("console model", value)),
    };
    let strap = match option(config, key, REGION).unwrap_or("japan") {
        "japan" => Strap::Japan,
        "usa" => Strap::Usa,
        "europe" => Strap::Europe,
        "asia" => Strap::AsiaAlias,
        value => return Err(invalid("region", value)),
    };
    let bios = match option(config, key, BIOS).unwrap_or("stock") {
        "stock" => stock_slot,
        "universe" => Slot::Universe,
        value => return Err(invalid("BIOS", value)),
    };
    let path =
        |slot: Slot| crate::bios::path(config, slot.key()).or_else(|| inventory.find(slot, board));
    let selection = if matches!(bios, Slot::Universe) {
        let version = path(bios)
            .and_then(|path| bios.inspect(path).ok())
            .and_then(|entry| entry.revision)
            .unwrap_or(Revision::Universe33);
        Selection::Revision(version)
    } else {
        Selection::Stock
    };
    ngcd::load(
        Request {
            board: Some(board),
            strap,
            selection,
        },
        path(bios),
        path(Slot::Zoom),
    )
    .map_err(|error| {
        firmware_problem(
            &error,
            bios,
            path(if error.role == Role::Zoom {
                Slot::Zoom
            } else {
                bios
            }),
        )
    })
}

fn firmware_problem(error: &Diagnostic, bios: Slot, path: Option<&Path>) -> Problem {
    let slot = if error.role == Role::Zoom {
        Slot::Zoom
    } else {
        bios
    };
    let cause = match &error.cause {
        Cause::Missing => "Missing firmware".into(),
        Cause::IncompatibleSelection => {
            "This BIOS version does not support the selected model".into()
        }
        Cause::WrongLength { observed_len } => format!("The file is {observed_len} bytes"),
        Cause::IncompatibleImage { observed_sha1, .. } => {
            format!("Unaccepted SHA-1 {observed_sha1}")
        }
        Cause::Io(error) => error.to_string(),
        _ => "Unavailable firmware for this profile".into(),
    };
    let needed = if matches!(slot, Slot::Universe) && error.profile.board != Board::Cdz {
        "uni-bioscd33.rom (Universe BIOS CD 3.3)"
    } else {
        slot.files()
    };
    let hashes = error
        .accepted
        .iter()
        .map(|entry| entry.sha1)
        .collect::<Vec<_>>()
        .join(", ");
    let path = path.map_or_else(String::new, |path| format!("\nFile {}", path.display()));
    let mut problem = Problem::new(
        format!("Choose {needed} in Settings → BIOS."),
        format!(
            "{} · {}\n{cause}. Expected {} bytes.{path}\nAccepted SHA-1: {hashes}",
            model_name(error.profile.board),
            region_name(error.profile.region),
            error.required_len
        ),
    );
    problem.firmware = true;
    problem.firmware_system = Some(top_ui::game_list::System::NeoGeoCd);
    problem
}

pub(super) fn disc_details(evidence: &DiscEvidence) -> String {
    let mut lines: Vec<String> = evidence
        .diagnostics
        .iter()
        .map(|diagnostic| match diagnostic {
            IsoDiagnostic::InvalidVolume => "The disc filesystem could not be read.".into(),
            IsoDiagnostic::MissingIpl => {
                "The disc is missing its Neo Geo CD boot file (IPL.TXT).".into()
            }
            IsoDiagnostic::InvalidIpl => "The Neo Geo CD boot file (IPL.TXT) is invalid.".into(),
            IsoDiagnostic::MissingRootFile(name) => format!("The disc is missing {name}."),
            IsoDiagnostic::MissingVolumeReference(name) => {
                format!("The disc filesystem has no reference to {name}.")
            }
        })
        .collect();
    // Every label and root copy is checked, so one fault is reported many times.
    let mut faults: Vec<(String, Vec<String>)> = Vec::new();
    for diagnostic in evidence.opera.diagnostics.iter().copied() {
        let reason = opera_reason(diagnostic);
        let line = opera_diagnostic_line(diagnostic);
        match faults.iter_mut().find(|(known, _)| *known == reason) {
            Some((_, technical)) if technical.contains(&line) => {}
            Some((_, technical)) => technical.push(line),
            None => faults.push((reason, vec![line])),
        }
    }
    for (reason, technical) in faults {
        lines.push(reason);
        lines.extend(technical);
    }
    lines.join("\n")
}

fn opera_reason(diagnostic: OperaDiagnostic) -> String {
    match diagnostic {
        OperaDiagnostic::InvalidRecordType { .. }
        | OperaDiagnostic::InvalidSync { .. }
        | OperaDiagnostic::UnsupportedVersion { .. }
        | OperaDiagnostic::InvalidVolumeBlockSize { .. }
        | OperaDiagnostic::VolumeOutOfBounds { .. }
        | OperaDiagnostic::InvalidRootGeometry { .. }
        | OperaDiagnostic::InvalidRootAvatarCount { .. }
        | OperaDiagnostic::RootAvatarOutOfBounds { .. } => top_i18n::t!("tdo-disc-label-unread"),
        OperaDiagnostic::MalformedDirectoryBlock { .. }
        | OperaDiagnostic::InvalidDirectoryLink { .. }
        | OperaDiagnostic::DirectoryCycle { .. }
        | OperaDiagnostic::UnterminatedDirectoryBlock { .. }
        | OperaDiagnostic::EntryOutOfBounds { .. }
        | OperaDiagnostic::EmptyEntryName { .. }
        | OperaDiagnostic::InvalidEntryAvatarCount { .. }
        | OperaDiagnostic::InvalidEntryGeometry { .. }
        | OperaDiagnostic::EntryAvatarOutOfBounds { .. } => {
            top_i18n::t!("tdo-disc-directory-unread")
        }
        OperaDiagnostic::ConflictingLabels { .. } => top_i18n::t!("tdo-disc-labels-disagree"),
    }
}

fn opera_diagnostic_line(diagnostic: OperaDiagnostic) -> String {
    match diagnostic {
        OperaDiagnostic::InvalidRecordType { lba, found } => {
            format!("3DO Opera label at LBA {lba} has unsupported record type 0x{found:02x}.")
        }
        OperaDiagnostic::InvalidSync { lba } => {
            format!("3DO Opera label at LBA {lba} has an invalid sync sequence.")
        }
        OperaDiagnostic::UnsupportedVersion { lba, found } => {
            format!("3DO Opera label at LBA {lba} uses unsupported version {found}.")
        }
        OperaDiagnostic::InvalidVolumeBlockSize { lba, block_size } => {
            format!("3DO Opera label at LBA {lba} declares unsupported block size {block_size}.")
        }
        OperaDiagnostic::VolumeOutOfBounds {
            lba,
            volume_blocks,
            track_blocks,
        } => format!(
            "3DO Opera label at LBA {lba} declares {volume_blocks} blocks for a {track_blocks}-block track."
        ),
        OperaDiagnostic::InvalidRootGeometry { lba, .. } => {
            format!("3DO Opera label at LBA {lba} has invalid root directory geometry.")
        }
        OperaDiagnostic::InvalidRootAvatarCount { lba, last_index } => format!(
            "3DO Opera label at LBA {lba} declares out-of-range root avatar index {last_index}."
        ),
        OperaDiagnostic::RootAvatarOutOfBounds {
            lba,
            avatar_index,
            block,
        } => format!(
            "3DO Opera label at LBA {lba} has out-of-bounds root avatar {avatar_index} at block {block}."
        ),
        OperaDiagnostic::MalformedDirectoryBlock { block } => {
            format!("3DO Opera directory block {block} has a malformed header.")
        }
        OperaDiagnostic::InvalidDirectoryLink { block, target } => {
            format!("3DO Opera directory block {block} has an invalid link ({target}).")
        }
        OperaDiagnostic::DirectoryCycle { block } => {
            format!("3DO Opera directory chain loops at block {block}.")
        }
        OperaDiagnostic::UnterminatedDirectoryBlock { block } => {
            format!("3DO Opera directory block {block} is missing its end marker.")
        }
        OperaDiagnostic::EntryOutOfBounds { block, offset } => format!(
            "3DO Opera directory entry at block {block} offset 0x{offset:x} exceeds block bounds."
        ),
        OperaDiagnostic::EmptyEntryName { block, offset } => format!(
            "3DO Opera directory entry at block {block} offset 0x{offset:x} has an empty name."
        ),
        OperaDiagnostic::InvalidEntryAvatarCount {
            block,
            offset,
            last_index,
        } => format!(
            "3DO Opera directory entry at block {block} offset 0x{offset:x} has invalid avatar index {last_index}."
        ),
        OperaDiagnostic::InvalidEntryGeometry { block, offset } => format!(
            "3DO Opera directory entry at block {block} offset 0x{offset:x} has invalid block or byte geometry."
        ),
        OperaDiagnostic::EntryAvatarOutOfBounds {
            block,
            offset,
            avatar_block,
            ..
        } => format!(
            "3DO Opera directory entry at block {block} offset 0x{offset:x} references out-of-bounds block {avatar_block}."
        ),
        OperaDiagnostic::ConflictingLabels {
            primary_lba,
            backup_lba,
        } => format!(
            "3DO Opera labels at LBA {primary_lba} and LBA {backup_lba} disagree on volume geometry."
        ),
    }
}

pub(crate) fn disc_extension(path: &Path) -> bool {
    path.extension().is_some_and(|ext| {
        ["cue", "iso", "chd"]
            .iter()
            .any(|e| ext.eq_ignore_ascii_case(e))
    })
}

pub(crate) fn stream_options(folders: &Folders) -> StreamOptions {
    StreamOptions {
        cache_dir: Some(folders.cache(crate::folders::cache::DISC_IDENTITIES)),
        ..StreamOptions::default()
    }
}

/// Only game launches get a budget. Library scans and settings lookups
/// share the identity cache but never preload an image.
pub(crate) fn launch_options(folders: &Folders, config: &Config) -> StreamOptions {
    StreamOptions {
        preload: config.game_preload(),
        ..stream_options(folders)
    }
}

pub(crate) fn probe(
    path: &Path,
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> Result<Probed, top_content::DiscError> {
    let disc = top_content::stream_disc(path, options, streaming)?;
    let evidence = top_content::identify_disc(Some(&disc))?;
    Ok(Probed { disc, evidence })
}

pub(crate) struct Probed {
    pub disc: ResidentDisc,
    pub evidence: DiscEvidence,
}

impl Probed {
    pub(crate) fn key(&self) -> String {
        content_key::ngcd_disc(self.disc.fingerprint())
    }
}

pub(crate) struct Choice {
    pub streaming: StreamOptions,
    pub path: PathBuf,
    pub probe: Probed,
}

/// Family evidence from bounded reads. A large image is hashed for its
/// identity only when it is opened, after its system is known.
pub(crate) struct Inspected {
    pub preload: Option<top_content::GamePreload>,
    image: PathBuf,
    pub evidence: DiscEvidence,
    disc: Option<ResidentDisc>,
}

impl Inspected {
    /// A disc that is open already and need not match the file at `image`.
    pub(crate) fn opened(
        image: &Path,
        disc: ResidentDisc,
        preload: Option<top_content::GamePreload>,
    ) -> Result<Self, top_content::DiscError> {
        Ok(Self {
            preload,
            image: image.to_owned(),
            evidence: top_content::identify_disc(Some(&disc))?,
            disc: Some(disc),
        })
    }
}

pub(crate) fn inspect(
    path: &Path,
    options: &ImportOptions<'_>,
    streaming: &StreamOptions,
) -> Result<Inspected, top_content::DiscError> {
    let probe = top_content::probe_disc(path, options, streaming)?;
    Ok(Inspected {
        preload: streaming.preload.clone(),
        image: path.to_owned(),
        evidence: probe.evidence,
        disc: probe.disc,
    })
}

/// A disc whose system is being settled.
pub(crate) struct Candidate {
    pub path: PathBuf,
    pub probe: Inspected,
}

impl Candidate {
    /// Look at a disc again, for a launch that used the first look.
    ///
    /// # Errors
    /// Says why the disc cannot be opened now.
    pub(crate) fn inspect(
        path: &Path,
        folders: &Folders,
        config: &Config,
    ) -> Result<Self, top_content::DiscError> {
        let probe = inspect(
            path,
            &ImportOptions::new(),
            &launch_options(folders, config),
        )?;
        Ok(Self {
            path: path.to_owned(),
            probe,
        })
    }

    pub(crate) fn open(self, streaming: &StreamOptions) -> Result<Choice, top_content::DiscError> {
        let Inspected {
            preload: _,
            image,
            evidence,
            disc,
        } = self.probe;
        let probe = match disc {
            Some(disc) => Probed { disc, evidence },
            None => probe(&image, &ImportOptions::new(), streaming)?,
        };
        Ok(Choice {
            streaming: streaming.clone(),
            path: self.path,
            probe,
        })
    }
}

impl std::fmt::Debug for Candidate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiscCandidate")
            .field("path", &self.path)
            .field("evidence", &self.probe.evidence)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct DiscSet {
    discs: Vec<ResidentDisc>,
    titles: Vec<String>,
    selected: Option<u8>,
    notes: Vec<String>,
}

impl DiscSet {
    #[allow(clippy::result_large_err)] // Cold launch-error path.
    fn prepare(choice: Choice) -> Result<Self, Problem> {
        let problem = |summary| Problem::new(summary, "Neo Geo CD disc set");
        let paths = top_runtime::mdcd::disc_set_paths(&choice.path)
            .map_err(|error| problem(error.to_string()))?;
        let mut set = Self::default();
        let mut primary = Some(choice.probe);
        for (index, path) in paths.into_iter().enumerate() {
            let probe = if path == choice.path {
                set.selected = u8::try_from(index).ok();
                primary.take().expect("unique disc path")
            } else {
                let sibling = probe(&path, &ImportOptions::new(), &choice.streaming)
                    .map_err(|error| problem(format!("{}: {error}", path.display())))?;
                if sibling.evidence.identification
                    != DiscIdentification::Identified(DiscFamily::NeoGeoCd)
                {
                    return Err(problem(format!(
                        "{} has no unambiguous Neo Geo CD boot signature. Open it separately or move it out of the numbered disc set.",
                        filename(&path),
                    )));
                }
                sibling
            };
            let title = Source::file(path).title();
            let detail = disc_details(&probe.evidence);
            if !detail.is_empty() {
                set.notes.push(format!("{title} — {detail}"));
            }
            set.titles.push(title);
            set.discs.push(probe.disc);
        }
        if set.selected.is_none() {
            return Err(problem(
                "The selected disc is no longer in the set. Reopen it to try again.".into(),
            ));
        }
        Ok(set)
    }
}

pub(super) struct Media {
    resolved: Resolved,
    drive: NgcdOptions,
    discs: Vec<ResidentDisc>,
    selected: Option<u8>,
    run_ahead: Option<std::num::NonZeroU8>,
    pub titles: Vec<String>,
    /// Names and source lines beside the selected disc image (T-NEO-DBG8).
    pub symbols: NeoSidecars,
}

impl Media {
    pub(super) fn diagnostic_media(&self) -> crate::diagnostic_log::Media {
        use crate::diagnostic_log::{Disc, Firmware, Media};

        Media {
            system: NAME,
            region: Some(format!("{:?}", self.resolved.requested_strap)),
            firmware: vec![
                Firmware::Known(
                    format!("Neo Geo CD BIOS ({:?})", self.resolved.system.revision),
                    format!("SHA-1 {}", self.resolved.system.sha1),
                ),
                Firmware::Known(
                    "Neo Geo CD Zoom ROM".into(),
                    format!("SHA-1 {}", self.resolved.zoom.sha1),
                ),
            ],
            discs: self
                .discs
                .iter()
                .map(|disc| Disc::from_toc(disc.toc()))
                .collect(),
            is_disc_boot: true,
            ..Media::default()
        }
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        save_dir: &Path,
        options: RuntimeOptions,
    ) -> io::Result<GameRuntime> {
        let discs = self
            .discs
            .iter()
            .map(ResidentDisc::ngcd_media)
            .collect::<Result<_, _>>()
            .map_err(io::Error::other)?;
        let profile = self.resolved.profile;
        let firmware = self.resolved.firmware.clone();
        let selected = self.selected;
        let depth = self.run_ahead;
        let drive = self.drive.clone();
        let strap_override = self.resolved.strap_override;
        let symbols = self.symbols.clone_symbols();
        Runtime::spawn_ngcd(clock, save_dir, profile, options, move |card| {
            let mut session = NgcdSession::boot_with_options(
                profile,
                firmware,
                card,
                discs,
                selected,
                drive,
                strap_override,
            )
            .map_err(|error| io::Error::other(error.to_string()))?;
            session.set_run_ahead(depth);
            *session.symbols() = symbols;
            Ok(session)
        })
        .map(GameRuntime::new)
    }
}

pub(crate) fn stage(
    config: &Config,
    folders: &Folders,
    source: &Source,
    mounted: Option<Choice>,
    trace: &crate::load_trace::Trace,
) -> Result<Staged, Refusal> {
    let key = mounted.as_ref().map_or_else(
        || content_key::NGCD_EMPTY.into(),
        |choice| choice.probe.key(),
    );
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
    let folder = folders.default_bios();
    let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(&folder);
    let resolved = resolve_from(config, &key, bios_dir).map_err(refuse)?;
    let symbols = mounted
        .as_ref()
        .map_or_else(NeoSidecars::default, |choice| {
            NeoSidecars::discover(&choice.path)
        });
    #[allow(clippy::result_large_err)] // Cold launch-error path.
    let prepared = mounted
        .map(DiscSet::prepare)
        .transpose()
        .map_err(refuse)?
        .unwrap_or_default();
    let DiscSet {
        discs,
        titles,
        selected,
        notes,
    } = prepared;
    let card = top_session::ngcd_card_filename(resolved.profile);
    let drive = drive_options(
        config,
        &key,
        resolved.profile.board,
        resolved.firmware.identity().system_sha256,
    );
    let state_key = state_key(&resolved, &drive, &discs);
    let files = GameFiles {
        save: folders.path(DataFolder::Saves, config).join(card),
        slots: std::array::from_fn(|i| {
            folders
                .path(DataFolder::States, config)
                .join(format!("{state_key}.slot{}.state", i + 1))
        }),
        notice: None,
    };
    let run_ahead = option(config, &key, NGCD_RUN_AHEAD_KEY).and_then(|value| match value {
        "1" => std::num::NonZeroU8::new(1),
        "2" => std::num::NonZeroU8::new(2),
        _ => None,
    });
    let board = board_status(&resolved, &drive, notes, board_source(config, &key));
    Ok(Staged {
        trace: trace.clone(),
        discovery: None,
        mdplus_off: None,
        mdplus: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.clone().into(),
        key,
        files,
        board,
        svp_cartridge_boot: false,
        movie: None,
        family: top_content::Family::NeoGeoCd,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Ngcd(Box::new(Media {
            resolved,
            drive,
            discs,
            selected,
            run_ahead,
            titles,
            symbols,
        })),
        save_enabled: false,
        bytes: Vec::new(),
    })
}

fn state_key(resolved: &Resolved, drive: &NgcdOptions, discs: &[ResidentDisc]) -> String {
    let firmware = resolved.firmware.identity();
    state_key_of(
        [resolved.profile.board as u8, resolved.profile.region as u8],
        [firmware.system_sha256, firmware.zoom_sha256],
        drive,
        discs.iter().map(ResidentDisc::fingerprint),
    )
}

fn state_key_of(
    machine: [u8; 2],
    firmware: [[u8; 32]; 2],
    drive: &NgcdOptions,
    discs: impl IntoIterator<Item = [u8; 32]>,
) -> String {
    let mut digest = Sha256::new();
    digest.update(machine);
    digest.update(firmware.as_flattened());
    for fingerprint in discs {
        digest.update(fingerprint);
    }
    // Keep the existing slots for the Native + Protection On profile.
    if drive.speed.is_enhanced() || drive.protection.bypass_enabled() {
        digest.update([drive.speed as u8, drive.protection as u8]);
    }
    format!("ngcd-{:x}", digest.finalize())
}

fn board_source(config: &Config, key: &str) -> BoardSource {
    if option(config, key, MODEL).is_some()
        || option(config, key, REGION).is_some()
        || option(config, key, BIOS).is_some()
    {
        BoardSource::Explicit
    } else {
        BoardSource::Detected
    }
}

fn board_status(
    resolved: &Resolved,
    drive: &NgcdOptions,
    mut notes: Vec<String>,
    source: BoardSource,
) -> BoardStatus {
    let title = model_name(resolved.profile.board);
    let region = region_name(resolved.profile.region);
    let strap_override = if resolved.strap_override {
        " (explicit strap override)"
    } else {
        ""
    };
    let speed = drive.speed.label(resolved.profile.board);
    let protection = if drive.protection.bypass_enabled() {
        "Off"
    } else {
        "On"
    };
    let bios = resolved.system.revision.map_or("System ROM", revision_name);
    let configured = top_session::ngcd_default_hypotheses()
        .collect::<Vec<_>>()
        .join(", ");
    let status = format!(
        "{NAME} · {title} · {region}{strap_override}\n{bios} · SHA-1 {}\nZoom ROM · SHA-1 {}\n{speed} · provisional board timing\nCopy protection {protection}\nConfigured hypotheses: {configured}",
        resolved.system.sha1, resolved.zoom.sha1
    );
    if drive.speed.flow_controlled() {
        notes.push(format!(
            "{} Hardcore, Ranked and Verify require Native.",
            top_session::NGCD_FAST_CD_WARNING
        ));
    } else if drive.speed.is_enhanced() {
        notes.push(format!(
            "This CD speed is {SPEED_QUALIFICATION_LABEL}. Hardcore, Ranked and Verify require Native."
        ));
    }
    if drive.protection.bypass_enabled() {
        notes.push(HARDCORE_PROTECTION_NOTICE.into());
    }
    if resolved.strap_override {
        notes
            .push("The region override makes this profile ineligible for integrity claims.".into());
    }
    if matches!(
        resolved.system.revision,
        Some(Revision::Universe32 | Revision::Universe33)
    ) {
        notes.push("Universe BIOS makes this profile ineligible for integrity claims.".into());
    }
    let full = std::iter::once(status)
        .chain(notes)
        .collect::<Vec<_>>()
        .join("\n");
    BoardStatus {
        short: format!("{NAME} · {title} · {region}"),
        full,
        source,
        sms_profile: None,
    }
}

#[test]
fn fast_cd_speed_inherits_the_global_choice_and_accepts_a_game_override() {
    let mut config = Config::default();
    let setting = NGCD_SPEED_OPTION_KEY;
    let selected = |config: &Config, key| drive_options(config, key, Board::Front, [0; 32]).speed;
    config.options.insert(setting.into(), "max".into());
    assert_eq!(selected(&config, "game"), CdSpeed::Max);
    for speed in CdSpeed::FLOW_CONTROLLED {
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(setting.into(), speed.key().into());
        assert_eq!(selected(&config, "game"), speed);
        assert_eq!(selected(&config, "other"), CdSpeed::Max);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hex is SHA-256 of the listed parts, from a separate program.
    #[test]
    fn state_files_keep_their_names() {
        let key = |speed, protection| {
            let drive = NgcdOptions {
                speed,
                protection,
                ..NgcdOptions::default()
            };
            let firmware = [[0x11; 32], [0x22; 32]];
            state_key_of([0, 1], firmware, &drive, [[0x33; 32], [0x44; 32]])
        };
        assert_eq!(
            key(CdSpeed::Native, ProtectionMode::On),
            "ngcd-ad5c1ce200c510f1d92f9558618b2a9f4e7d4e6d2735369a91397bb8fdb55f98"
        );
        assert_eq!(
            key(CdSpeed::X1_25, ProtectionMode::On),
            "ngcd-b92106e17e4feeb29407648df5df62deee1fe96ade204dc51faf79fb285d46fa"
        );
    }

    #[test]
    fn board_source_follows_explicit_machine_settings() {
        let mut config = Config::default();
        assert_eq!(board_source(&config, "game"), BoardSource::Detected);
        config
            .options
            .insert(NGCD_SPEED_OPTION_KEY.into(), "max".into());
        assert_eq!(board_source(&config, "game"), BoardSource::Detected);
        for key in [MODEL, REGION, BIOS] {
            let mut config = Config::default();
            config.options.insert(key.into(), "value".into());
            assert_eq!(board_source(&config, "game"), BoardSource::Explicit);
            let mut per_game = Config::default();
            per_game
                .game_options
                .entry("game".into())
                .or_default()
                .insert(key.into(), "value".into());
            assert_eq!(board_source(&per_game, "game"), BoardSource::Explicit);
            assert_eq!(board_source(&per_game, "other"), BoardSource::Detected);
        }
    }
}
