// SPDX-License-Identifier: MPL-2.0
//! Preflight for paired 32X cartridges and EDCD launchers.
use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use top_content::{ErrorKind, Family, ImportOptions, PairedDisc, ResidentDisc, Source};
use top_host_api::OptionSet;
use top_runtime::config::Config;
use top_session::{MdSettings, ProFpgaModel, S32xCdProfile};
use top_ui::shell::BoardSource;

use super::{
    Launch, Mode1Boot, Refusal, Staged, md_board_status, ngcd, read, read_save, resolve,
    stage_x32cd,
};
use crate::{
    folders::Folders,
    game_key,
    load_error::{self, PairingProblem, Problem, ProblemKind},
    pairing::Mode1,
};

pub(crate) mod moved;
#[cfg(test)]
mod tests;

pub(crate) struct Edit {
    pub source: Source,
    pub key: String,
    pub pair: Option<Mode1>,
}

pub(super) fn saved_at_source(config: &Config, source: &Source) -> Option<String> {
    Mode1::entries(config)
        .find(|(_, pair)| pair.matches(source))
        .map(|(key, _)| key.to_owned())
}

pub(super) fn cartridge_read_problem(paired: bool, error: &io::Error) -> Problem {
    if paired && error.kind() == io::ErrorKind::NotFound {
        return Problem::pairing(
            PairingProblem::CartridgeMissing,
            "The cartridge in this Mega CD pairing could not be found.",
            error.to_string(),
        );
    }
    load_error::unreadable(error)
}

pub(super) fn saved(config: &Config, source: &Source, key: &str) -> Result<Option<Mode1>, Refusal> {
    let pair = Mode1::saved(config, key).map_err(|error| invalid_pair(source, error))?;
    if pair.is_none()
        && let Some(expected) = saved_at_source(config, source)
    {
        return Err(Refusal::new(
            source,
            Some(expected),
            Problem::pairing(
                PairingProblem::CartridgeMismatch,
                format!(
                    "The cartridge at this path has changed. Choose “{}” from its library menu to start it on its own.",
                    top_ui::game_list::REMOVE_MEGA_CD_PAIRING
                ),
                "Cartridge fingerprint differs from the saved Mega CD pairing.",
            ),
        ));
    }
    Ok(pair)
}

pub(super) enum Tray {
    Saved(Mode1),
    Edcd(PathBuf, ProFpgaModel),
}

// CD32X EDCD boot modules (docs/specs/m92-live.md, EDCD discovery).
// An FPGA kit may use the same stub with MD+ audio instead of a CD drive.
// Leave those kits to the board selector and never guess from a loose CUE.
// An explicit `ssf` declaration names the board a launcher without an RBF
// already assumes, so both pair with a disc.
fn edcd(
    config: &Config,
    source: &Source,
    key: &str,
    bytes: &[u8],
) -> io::Result<Option<ProFpgaModel>> {
    if source.member.is_some()
        || bytes.get(0x100..0x108) != Some(b"SEGA SSF")
        || bytes.get(0x3c0..0x3d0) != Some(b"CD32X EDCD LOAD ")
    {
        return Ok(None);
    }
    let standard = super::pro_selected(config, key);
    match top_runtime::pro::cartridge_model(&source.path, bytes, standard)? {
        Some(ProFpgaModel::CartFxHur) => Ok(Some(ProFpgaModel::CartFxHur)),
        Some(ProFpgaModel::Ssf) | None => Ok(Some(ProFpgaModel::Ssf)),
        _ => Ok(None),
    }
}

/// The PRO board of a cartridge that starts with a disc. A saved pairing also
/// honours the model the cartridge declares for itself, as a start without the
/// disc does. A board that Mode 1 does not support is refused at power-on.
fn board_model(
    config: &Config,
    source: &Source,
    key: &str,
    bytes: &[u8],
    tray: &Tray,
) -> io::Result<Option<ProFpgaModel>> {
    if let Tray::Edcd(_, model) = tray {
        return Ok(Some(*model));
    }
    cartridge_model(config, source, key, bytes)
}

pub(crate) fn cartridge_model(
    config: &Config,
    source: &Source,
    key: &str,
    bytes: &[u8],
) -> io::Result<Option<ProFpgaModel>> {
    if let Some(model) = edcd(config, source, key, bytes)? {
        return Ok(Some(model));
    }
    let standard = super::pro_selected(config, key);
    top_runtime::pro::cartridge_model(&source.path, bytes, standard)
}

pub(super) fn tray(
    config: &Config,
    source: &Source,
    key: &str,
    bytes: &[u8],
) -> Result<Option<Tray>, Refusal> {
    if let Some(pair) = saved(config, source, key)? {
        return Ok(Some(Tray::Saved(pair)));
    }
    if !resolve(source, bytes, config, key)
        .is_ok_and(|launch| launch.payload.family == Family::S32x)
    {
        return Ok(None);
    }
    let fail = |error| {
        Refusal::new(
            source,
            Some(key.to_owned()),
            load_error::from_start(&error, &source.path),
        )
    };
    let Some(model) = edcd(config, source, key, bytes).map_err(fail)? else {
        return Ok(None);
    };
    let mut cue = top_runtime::companion_cue(&source.path).map_err(fail)?;
    if model == ProFpgaModel::CartFxHur && cue.is_none() {
        let nested = source
            .path
            .with_file_name("CD")
            .join(source.path.file_name().unwrap());
        cue = top_runtime::companion_cue(&nested).map_err(fail)?;
    }
    if let Some(base) = source
        .path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .and_then(|stem| stem.strip_suffix("_EDCD"))
        .filter(|_| cue.is_none())
    {
        let alternate = source
            .path
            .with_file_name(format!("{base}_MegaEverDrivePro.32x"));
        cue = top_runtime::companion_cue(&alternate).map_err(fail)?;
    }
    let path = cue.ok_or_else(|| {
        Refusal::new(
            source,
            Some(key.to_owned()),
            Problem::new(
                "This EDCD launcher needs a Mega CD disc.",
                "Place a matching CUE beside the cartridge or pair the disc in the library.",
            ),
        )
    })?;
    Ok(Some(Tray::Edcd(path, model)))
}

fn invalid_pair(source: &Source, error: impl std::fmt::Display) -> Refusal {
    Refusal::new(
        source,
        None,
        Problem::pairing(
            PairingProblem::Manifest,
            "The Mega CD pairing could not be read. Choose a disc or playlist to pair it again.",
            error.to_string(),
        ),
    )
}

fn require_cartridge(
    config: &Config,
    source: &Source,
    key: &str,
    bytes: &[u8],
) -> Result<(), Refusal> {
    if resolve(source, bytes, config, key).is_ok_and(|launch| launch.payload.family == Family::S32x)
    {
        return Ok(());
    }
    Err(Refusal::new(
        source,
        Some(key.to_owned()),
        Problem::pairing(
            PairingProblem::CartridgeMismatch,
            "Choose a 32X cartridge to pair with a Mega CD disc.",
            "The selected cartridge does not resolve to 32X.",
        ),
    ))
}

pub(crate) fn prepare_edit(
    config: &Config,
    folders: &Folders,
    source: &Source,
    selection: Option<&Path>,
) -> Result<Edit, Refusal> {
    let (bytes, source) = match read(source) {
        Ok(cartridge) => cartridge,
        Err(error) => {
            if selection.is_none()
                && let Some(key) = saved_at_source(config, source)
            {
                return Ok(Edit {
                    source: source.clone(),
                    key,
                    pair: None,
                });
            }
            return Err(Refusal::new(source, None, load_error::unreadable(&error)));
        }
    };
    let key = game_key(&bytes);
    let Some(selection) = selection else {
        let key = if Mode1::exists(config, &key) {
            key
        } else {
            saved_at_source(config, &source).unwrap_or(key)
        };
        return Ok(Edit {
            source,
            key,
            pair: None,
        });
    };
    require_cartridge(config, &source, &key, &bytes)?;
    let paths = if crate::disc_target::is_playlist(selection) {
        top_content::read_disc_playlist(selection)
            .map_err(|error| disc_failure(&source, 1, selection, io_kind(&error), &error))?
    } else {
        vec![selection.to_owned()]
    };
    let mut seen = HashSet::new();
    let mut members = Vec::with_capacity(paths.len());
    let streaming = ngcd::stream_options(folders, config);
    for (index, path) in paths.iter().enumerate() {
        let refuse = |error| disc_failure(&source, index + 1, path, io_kind(&error), &error);
        let selected = top_runtime::mdcd::disc_image_source(path).map_err(refuse)?;
        let canonical = std::fs::canonicalize(&selected).map_err(refuse)?;
        if !seen.insert(canonical.clone()) {
            return Err(invalid_pair(&source, "The playlist repeats a disc."));
        }
        let disc = open_member(&source, index + 1, &canonical, None, &streaming)?;
        let path = crate::pairing::portable_cue(&source.path, &selected)
            .map_err(|error| invalid_pair(&source, error))?;
        members.push(PairedDisc {
            path,
            fingerprint: disc.fingerprint(),
        });
    }
    let pair = Mode1::new(&source, members).map_err(|error| invalid_pair(&source, error))?;
    Ok(Edit {
        source,
        key,
        pair: Some(pair),
    })
}

fn io_kind(error: &io::Error) -> ErrorKind {
    if error.kind() == io::ErrorKind::NotFound {
        ErrorKind::MissingMember
    } else {
        ErrorKind::Io
    }
}

fn disc_failure(
    source: &Source,
    number: usize,
    path: &Path,
    kind: ErrorKind,
    error: &dyn std::fmt::Display,
) -> Refusal {
    let reason = match kind {
        ErrorKind::MissingMember => "could not be found",
        ErrorKind::IdentityMismatch => "does not match the saved pairing or is incompatible",
        _ => "could not be opened",
    };
    Refusal::new(
        source,
        None,
        Problem::pairing(
            PairingProblem::Disc { number, kind },
            format!(
                "Disc {number} in this Mega CD pairing {reason}. Check its files or choose a disc again."
            ),
            format!("{} · {kind}: {error}", path.display()),
        ),
    )
}

fn open_member(
    source: &Source,
    number: usize,
    path: &Path,
    expected: Option<&[u8; 32]>,
    streaming: &top_content::StreamOptions,
) -> Result<ResidentDisc, Refusal> {
    top_content::open_paired_disc(path, expected, &ImportOptions::new(), streaming)
        .map_err(|error| disc_failure(source, number, path, error.kind(), &error))
}

fn load_discs(
    source: &Source,
    tray: Tray,
    streaming: &top_content::StreamOptions,
) -> Result<Vec<(PathBuf, ResidentDisc)>, Refusal> {
    let pair = match tray {
        Tray::Saved(pair) => pair,
        Tray::Edcd(path, _) => {
            let disc = open_member(source, 1, &path, None, streaming)?;
            return Ok(vec![(path, disc)]);
        }
    };
    if !(1..=99).contains(&pair.members().len()) {
        return Err(invalid_pair(source, "A disc set needs 1–99 members."));
    }
    let directory = source.path.parent().unwrap_or(Path::new("."));
    pair.members()
        .iter()
        .enumerate()
        .map(|(index, member)| {
            let path = directory.join(&member.path);
            let path = std::fs::canonicalize(&path)
                .map_err(|error| disc_failure(source, index + 1, &path, io_kind(&error), &error))?;
            let disc = open_member(
                source,
                index + 1,
                &path,
                Some(&member.fingerprint),
                streaming,
            )?;
            Ok((path, disc))
        })
        .collect::<Result<_, Refusal>>()
        .map_err(|mut refusal| {
            // Only a disc that is gone. One with other content may have been
            // replaced on purpose, so that stays the player's choice.
            refusal.problem.find_disc = matches!(
                refusal.problem.kind,
                ProblemKind::X32CdPairing(PairingProblem::Disc {
                    kind: ErrorKind::MissingMember,
                    ..
                })
            );
            refusal
        })
}

fn mode1_label(pro: bool, model: Option<ProFpgaModel>) -> &'static str {
    if model == Some(ProFpgaModel::CartFxHur) {
        "32X CD Mode 1 · CartFX-HUR"
    } else if pro {
        "32X CD Mode 1 · Mega EverDrive PRO"
    } else {
        "32X CD Mode 1"
    }
}

#[allow(clippy::too_many_lines)] // One preflight from the settings to the staged tower.
pub(super) fn stage(
    config: &Config,
    folders: &Folders,
    source: &Source,
    (bytes, cart_key): (Vec<u8>, String),
    tray: Tray,
    fallback: Option<(&str, &crate::folders::GameFiles)>,
    trace: &crate::load_trace::Trace,
) -> Result<Staged, Refusal> {
    require_cartridge(config, source, &cart_key, &bytes)?;
    let refuse = |problem| Refusal::new(source, Some(cart_key.clone()), problem);
    let mut settings = MdSettings::default();
    settings.add_s32x_hacks();
    settings.add_x32cd_options();
    let mut settings = crate::configure_settings(settings, config, &cart_key);
    settings.detect_region(top_content::cartridge_region(&bytes, bytes.len() as u64));
    if settings.value("md_strict_video") == Some("on")
        && settings.x32cd_profile() == S32xCdProfile::Play
    {
        return Err(refuse(Problem::new(
            top_i18n::t!("md-32xcd-strict-conflict"),
            top_i18n::t!("md-32xcd-strict-profile"),
        )));
    }
    if settings.value(top_session::X32_FAST_CARTRIDGE_ROM_KEY) == Some("on") {
        return Err(refuse(Problem::new(
            "Turn off Fast cartridge ROM in the cartridge's settings to start 32X CD Mode 1.",
            "32X CD Mode 1 requires standard cartridge ROM timing.",
        )));
    }
    let streaming = ngcd::launch_options(folders, config);
    let model = board_model(config, source, &cart_key, &bytes, &tray)
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;
    let discs = load_discs(source, tray, &streaming)?;
    if model == Some(ProFpgaModel::CartFxHur) {
        return Err(refuse(Problem::new(
            top_i18n::t!(
                "execution-unavailable",
                profile = top_i18n::t!("execution-play")
            ),
            top_i18n::t!("md-cartfx-requires-play"),
        )));
    }
    let (firmware, dump) = crate::bios::attached_x32cd_firmware(
        config,
        &cart_key,
        &folders.default_bios(),
        &mut settings,
    )
    .map_err(|error| refuse(Problem::x32cd_firmware(error)))?;
    let tmss = crate::bios::MdFirmware::resolve(
        Some(config),
        &cart_key,
        &source.path,
        Some(&folders.default_bios()),
    )
    .tmss(&settings)
    .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;
    let mut files = match fallback {
        Some((running, files)) if running == cart_key => files.clone(),
        _ => folders
            .game(config, &cart_key, Some(&source.title()))
            .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?,
    };
    let pro = super::pro_selected(config, &cart_key) || model.is_some();
    if pro {
        let saves = folders.path(top_ui::settings::DataFolder::Saves, config);
        files.save = saves.join(format!("{cart_key}.pro.ram"));
        files.notice = None;
    }
    let save_enabled = if pro {
        true
    } else {
        md_board_status(&settings, &bytes, &files.save)
            .map_err(refuse)?
            .source
            != BoardSource::SaveDisabled
    };
    let cart_save = save_enabled
        .then(|| read_save(&files.save))
        .transpose()
        .map_err(|error| refuse(load_error::from_start(&error, &files.save)))?
        .flatten();
    let mut media = top_runtime::x32cd::X32CdMedia::new(&settings, firmware, &dump);
    media.cd = media.cd.with_imported_discs(discs, 0);
    if pro {
        let mut mount = super::prepare_pro(config, &cart_key, &source.path)
            .map_err(|error| refuse(super::pro::media_problem(&error, &source.path)))?;
        mount.fpga = model.unwrap_or_default();
        media = media.with_pro(mount, files.save.clone());
    }
    let session = media
        .mode1_session(&bytes, tmss.clone(), cart_save.as_deref(), None)
        .map_err(|error| refuse(Problem::x32cd_boot(&error)))?;
    let (machine, tray) = session.x32cd_identity();
    let mut digest = Sha256::new();
    digest.update(machine);
    digest.update(tray);
    let slot_dir = format!("32x-cd-mode1-{:x}", digest.finalize());
    let mut staged = stage_x32cd(config, folders, source, cart_key.clone(), media, trace)
        .map_err(|error| refuse(Problem::x32cd_boot(&error)))?;
    let Launch::X32Cd(launch) = &mut staged.launch else {
        unreachable!()
    };
    launch.mode1 = Some(Mode1Boot { tmss, slot_dir });
    staged.board.short = mode1_label(pro, model).into();
    staged.board.full = format!(
        "{} · {}\n{}",
        staged.board.short,
        source.title(),
        staged.board.full
    );
    if pro && !super::pro_selected(config, &cart_key) {
        staged.board.source = BoardSource::CartridgeFiles;
    }
    staged.family = Family::S32x;
    super::preload_notice(&mut files, streaming.preload.as_ref());
    staged.files = files;
    staged.save_enabled = save_enabled;
    staged.bytes = bytes;
    Ok(staged)
}
