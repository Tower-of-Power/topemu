// SPDX-License-Identifier: MPL-2.0
//! Starting a declared family (ADR-0064 §2.5). The family's own
//! part is in `top_runtime::family`, and its words are in `crate::family`.

use std::{io, path::Path};

use top_activity::{small_step, step};
use top_content::{Family, FamilyResolution, MediumId, Profile, Source};
use top_runtime::{
    attachment::{Change, Placed, image_medium, read_image, slot_stem},
    config::Config,
    family::FamilyRuntime,
    start::{Content, FamilyStart, Medium, StartError, StartRequest},
};
use top_ui::settings::DataFolder;

use super::{
    BoardStatus, FamilyLaunch, Launch, Refusal, Staged, own_save_files, state_files,
    unfit_save::UnfitSave,
};
use crate::{
    attached,
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

/// The role of the game's own cartridge.
const FIRST: &str = "cartridge";

/// The cartridge and what the player attached to it, read and checked.
#[allow(clippy::result_large_err)] // Cold launch-error path.
fn content(
    config: &Config,
    key: &str,
    family: Family,
    runtime: &dyn FamilyRuntime,
    bytes: &[u8],
) -> Result<Content, Problem> {
    let first = Medium::Bytes(bytes.into());
    // Before a second medium is looked for: without the first there is no game.
    runtime
        .check_medium(FIRST, &first)
        .map_err(|error| Problem::family(family, error))?;
    let attached = attached::read(config, key, family)?
        .into_iter()
        .map(|found| (found.medium, Medium::Bytes(found.payload.into())));
    let media = [(image_medium(FIRST, bytes), first)];
    Ok(Content::new(
        profile(family),
        media.into_iter().chain(attached),
    ))
}

fn profile(family: Family) -> Profile {
    Profile::from_key(family.system().info().key).expect("a system of the library")
}

/// The line about a game's own cartridge, and whether it states a problem.
pub(crate) fn medium_line(
    config: &Config,
    key: &str,
    family: Family,
    bytes: &[u8],
) -> Option<(String, bool)> {
    top_runtime::family::starting(family)?;
    let content = top_runtime::tool::cartridge(family, bytes);
    crate::family::of(family).medium_line(config, key, &content)
}

/// A menu start has a settings key but no file and no library row (ADR-0066 B8).
pub(crate) fn stage_empty(
    config: &Config,
    folders: &Folders,
    source: &Source,
    family: Family,
) -> Result<Staged, Refusal> {
    let resolution = FamilyResolution {
        family,
        conflicting_hints: false,
        provenance: top_content::FamilyProvenance::Declaration,
    };
    stage_content(
        config,
        folders,
        source.clone(),
        top_runtime::content_key::empty_console(family),
        Vec::new(),
        resolution,
        top_runtime::tool::empty_console(family),
    )
}

impl Staged {
    pub(crate) fn empty_console(&self) -> bool {
        matches!(&self.launch, Launch::Family(start) if start.content_id.media.is_empty()
            && self.key == top_runtime::content_key::empty_console(self.family))
    }
}

/// Stage a cartridge before touching any running game.
pub(super) fn stage(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: FamilyResolution,
    runtime: &dyn FamilyRuntime,
) -> Result<Staged, Refusal> {
    let family = resolution.family;
    let refuse = |problem| Refusal::new(&source, Some(key.clone()), problem);
    let content = content(config, &key, family, runtime, &bytes).map_err(&refuse)?;
    stage_content(config, folders, source, key, bytes, resolution, content)
}

/// Try an intact archive or folder before selecting an individual member.
/// A forced system may delegate to a board ordinarily opened by another entry.
pub(crate) fn stage_set(
    config: &Config,
    folders: &Folders,
    source: &Source,
    forced: Option<Family>,
    saved_key: Option<&str>,
) -> Option<Result<Staged, Refusal>> {
    let firmware = folders.path(DataFolder::Bios, config);
    let cache = super::ngcd::stream_options(folders, config).cache_dir;
    let cache = cache.as_deref();
    let (family, result) = if source.merged_set_name().is_some() {
        if forced.is_some_and(|family| family != Family::Arcade) {
            return None;
        }
        (
            Family::Arcade,
            top_runtime::family::arcade::merged_content(source, &firmware, cache),
        )
    } else {
        if source.member.is_some() {
            return None;
        }
        top_runtime::family::FAMILIES
            .iter()
            .find_map(|&(family, runtime)| {
                if forced.is_some_and(|choice| choice != family) {
                    return None;
                }
                runtime
                    .whole_set(&source.path, &firmware, config, forced.is_some(), cache)
                    .map(|r| (family, r))
            })?
    };
    Some((|| {
        let content = result.map_err(|error| {
            Refusal::new(
                source,
                saved_key.map(str::to_owned),
                Problem::family(family, error),
            )
        })?;
        let bytes = match content.medium(FIRST).and_then(Medium::bytes) {
            Some(image) => image.to_vec(),
            None => Vec::new(),
        };
        let key = saved_key.map_or_else(|| primary_key(&content), str::to_owned);
        let resolution = FamilyResolution {
            family,
            conflicting_hints: false,
            provenance: top_content::FamilyProvenance::Declaration,
        };
        stage_content(
            config,
            folders,
            source.clone(),
            key,
            bytes,
            resolution,
            content,
        )
    })())
}

/// A disc keeps its normalized provider instead of becoming a cartridge byte array.
pub(super) fn stage_saturn_disc(
    config: &Config,
    folders: &Folders,
    source: &Source,
    imported: Option<super::ngcd::Choice>,
    streaming: &top_content::StreamOptions,
) -> Result<Staged, Refusal> {
    let family = Family::Saturn;
    let probe = if let Some(choice) = imported {
        choice.probe
    } else {
        super::ngcd::probe(&source.path, &top_content::ImportOptions::new(), streaming).map_err(
            |error| Refusal::new(source, None, Problem::new(error.to_string(), "Disc import")),
        )?
    };
    let key = top_runtime::content_key::saturn_disc(probe.disc.fingerprint());
    let firmware = step!(Firmware, "Find and read the {} firmware", family.label());
    let disc = top_runtime::family::starting(family)
        .expect("a declared start")
        .prepare_disc(config, &folders.path(DataFolder::Bios, config), &probe.disc)
        .map_err(|error| Refusal::new(source, Some(key.clone()), Problem::family(family, error)))?;
    drop(firmware);
    let automatic = probe.evidence.identification
        == top_content::DiscIdentification::Identified(top_content::DiscFamily::Saturn);
    stage_prepared(
        config,
        folders,
        source.clone(),
        key,
        Vec::new(),
        FamilyResolution {
            family,
            conflicting_hints: false,
            provenance: if automatic {
                top_content::FamilyProvenance::Header
            } else {
                top_content::FamilyProvenance::Explicit
            },
        },
        Ready {
            id: disc.id,
            line: None,
            disc: Some(probe.disc.toc().clone()),
            start: disc.start,
        },
    )
}

struct Ready {
    id: top_content::ContentId,
    line: Option<String>,
    disc: Option<top_runtime::mdcd::CdToc>,
    start: Box<dyn FamilyStart>,
}

fn stage_content(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: FamilyResolution,
    content: Content,
) -> Result<Staged, Refusal> {
    let family = resolution.family;
    let runtime = top_runtime::family::starting(family).expect("a declared start");
    let refuse = |problem| Refusal::new(&source, Some(key.clone()), problem);
    let failed = |error: io::Error| refuse(load_error::from_start(&error, &source.path));
    let firmware = small_step!(Firmware, "Find and read the {} firmware", family.label());
    let start = runtime
        .prepare(&StartRequest {
            config,
            key: &key,
            content: &content,
            firmware: &folders.path(DataFolder::Bios, config),
        })
        .map_err(|error| match error {
            StartError::Start(error) => failed(error),
            error => refuse(Problem::family(family, error)),
        })?;
    drop(firmware);
    let line = crate::family::of(family)
        .medium_line(config, &key, &content)
        .map(|(line, _)| line);
    stage_prepared(
        config,
        folders,
        source,
        key,
        bytes,
        resolution,
        Ready {
            id: content.id,
            line,
            disc: None,
            start,
        },
    )
}

fn stage_prepared(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: FamilyResolution,
    Ready {
        id: content_id,
        line,
        disc,
        mut start,
    }: Ready,
) -> Result<Staged, Refusal> {
    let family = resolution.family;
    let runtime = top_runtime::family::starting(family).expect("a declared start");
    let failed = |error: io::Error| {
        Refusal::new(
            &source,
            Some(key.clone()),
            load_error::from_start(&error, &source.path),
        )
    };
    if !runtime.clocks().is_empty() {
        let name = format!("{}.rtc", family.key());
        let fixed = super::clock::fixed(config, &key, &name, family);
        start.set_clock(super::clock::start(fixed).map_err(&failed)?);
    }
    // A trial start, so that a refusal leaves the running game alone.
    let trial = step!(Game, "Try to build the {}", family.label());
    start.session().map_err(&failed)?;
    drop(trial);
    // MVS shares the Neo Geo settings namespace. Only the legacy folder
    // journal needs a plain digest. Cabinet/card data stays in the MVS store.
    let folder_key = if family == Family::Arcade && content_id.media.iter().any(|m| m.role == "mvs")
    {
        crate::game_key(key.as_bytes())
    } else {
        key.clone()
    };
    // Empty consoles and Saturn discs have no legacy cartridge folder.
    let empty =
        content_id.media.is_empty() && key == top_runtime::content_key::empty_console(family);
    let saturn_disc = family == Family::Saturn && content_id.disc(0).is_some();
    if !empty && !saturn_disc {
        folders
            .game(config, &folder_key, Some(&source.title()))
            .map_err(&failed)?;
    }

    let saves = small_step!(States, "Check the saves of the game");
    let mut unfit = None;
    for (name, expected) in start.expected_saves().map_err(&failed)? {
        let dir = folders.path(DataFolder::Saves, config);
        unfit = UnfitSave::find(&dir.join(name), expected).map_err(&failed)?;
        if unfit.is_some() {
            break;
        }
    }
    drop(saves);

    let mut board = super::system_status(resolution);
    let facts = start.facts();
    let full: Vec<_> = facts
        .model
        .into_iter()
        .chain(facts.modules)
        .chain(line.as_deref())
        .collect();
    if let Some(&console) = full.first() {
        board = BoardStatus {
            short: line.as_deref().unwrap_or(console).into(),
            full: full.join(" · "),
            ..board
        };
    }
    let state_key = if empty || saturn_disc {
        key.clone()
    } else {
        stem(family, &key, content_id.media.clone())
    };
    let files = state_files(folders, config, &state_key);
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
        family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Family(Box::new(FamilyLaunch {
            start,
            disc,
            content_id,
            unfit,
        })),
        save_enabled: !runtime.saves().is_empty(),
        bytes,
    })
}

/// The stem of a game's states (ADR-0066 §3.3). `media` is the game's own
/// cartridge, then what is attached to it.
fn stem(family: Family, key: &str, media: Vec<MediumId>) -> String {
    let media: Vec<_> = media
        .into_iter()
        .enumerate()
        .map(|(place, medium)| Placed {
            medium,
            attached: (place > 0).then_some(Change::PowerOn),
        })
        .collect();
    let slug = family.key();
    slot_stem(format!("{slug}-{key}"), slug, profile(family), &media)
}

/// The files of a game in the library. With a medium attached the name of its
/// states also needs the size of the first, so this may read the file.
pub(crate) fn library_files(
    folders: &Folders,
    config: &Config,
    family: Family,
    key: &str,
    source: Option<&Source>,
) -> GameFiles {
    if family == Family::Saturn && top_runtime::content_key::is_saturn_disc(key) {
        return state_files(folders, config, key);
    }
    // A start refuses a value that is not readable.
    let attached = attached::stored(config, key, family).unwrap_or_default();
    let first = source
        .filter(|_| !attached.is_empty())
        .and_then(|source| read_image(FIRST, source).ok());
    let Some(first) = first else {
        return own_save_files(folders, config, family, key);
    };
    let mut media = vec![first.medium];
    media.extend(attached.into_iter().map(|attachment| attachment.medium));
    state_files(folders, config, &stem(family, key, media))
}

/// Keep whole sets intact on the script host too.
pub(crate) fn headless_set(
    config: &Config,
    path: &Path,
) -> Option<io::Result<Box<dyn FamilyStart>>> {
    let firmware = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    top_runtime::family::FAMILIES
        .iter()
        .find_map(|&(_, runtime)| {
            let loaded = runtime.whole_set(path, firmware, config, false, None)?;
            Some(
                loaded
                    .and_then(|content| {
                        let key = primary_key(&content);
                        runtime.prepare(&StartRequest {
                            config,
                            key: &key,
                            content: &content,
                            firmware,
                        })
                    })
                    .map_err(io::Error::other),
            )
        })
}

fn primary_key(content: &Content) -> String {
    match content.medium(FIRST).and_then(Medium::bytes) {
        Some(image) => crate::game_key(image),
        None => content.id.set_key(content.id.profile.key()),
    }
}

/// A headless start with the same settings and firmware choice.
///
/// # Errors
/// Returns content, firmware or boot errors.
pub(crate) fn headless(
    config: &Config,
    key: &str,
    family: Family,
    runtime: &dyn FamilyRuntime,
    rom: &[u8],
) -> io::Result<Box<dyn FamilyStart>> {
    let refused = |problem: Problem| io::Error::other(problem.summary);
    let content = content(config, key, family, runtime, rom).map_err(refused)?;
    let firmware = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    runtime
        .prepare(&StartRequest {
            config,
            key,
            content: &content,
            firmware,
        })
        .map_err(|error| match error {
            StartError::Start(error) => error,
            error => refused(Problem::family(family, error)),
        })
}

#[cfg(test)]
#[path = "family_tests.rs"]
mod tests;
