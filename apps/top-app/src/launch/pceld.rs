// SPDX-License-Identifier: MPL-2.0
//! `LaserActive` NEC PAC firmware admission and LD-ROM² launch.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use sha1::{Digest, Sha1};
use top_content::{
    Family, Source,
    firmware::{
        identity::{Identity, local_first},
        images,
    },
    mmi::{MediaInfo, MmiSet},
};
use top_i18n::t;
use top_runtime::{
    NEC_PAC_BIOS_LEN, NEC_PACS, NecPac, NecPacRegion, PreparedPceCd, config::Config, content_key,
    identify_nec_pac,
};
use top_ui::{
    game_list::System,
    settings::{BiosRow, DataFolder},
};

use super::{BoardSource, BoardStatus, Launch, Refusal, Staged, pce};
use crate::{folders::Folders, load_error::Problem};

pub(crate) const NAME: &str = "LD-ROM²";
pub(crate) const BIOS: &str = "pce-nec-pac";

pub(crate) fn game_key(key: &str) -> bool {
    content_key::is_pceld(key)
}

fn key(info: &MediaInfo) -> String {
    content_key::pceld(info.manifest_sha256)
}

pub(crate) fn key_at(path: &Path) -> io::Result<String> {
    MediaInfo::probe(path)
        .map(|info| key(&info))
        .map_err(io::Error::other)
}

fn read_firmware(path: &Path) -> io::Result<(NecPac, Vec<u8>)> {
    let (bytes, size) = images::read(path, NEC_PAC_BIOS_LEN as u64)?;
    if size != NEC_PAC_BIOS_LEN as u64 {
        return Err(io::Error::other(t!("pce-ld-bios-invalid")));
    }
    let row =
        identify_nec_pac(&bytes).ok_or_else(|| io::Error::other(t!("pce-ld-bios-invalid")))?;
    Ok((row, bytes))
}

/// The PAC whose ROM an image is, without reading an image that is known.
fn recognize(identity: &Identity) -> Option<NecPac> {
    NEC_PACS
        .into_iter()
        .find(|row| row.sha256 == identity.sha256)
}

fn identify(path: &Path) -> io::Result<NecPac> {
    let invalid = || io::Error::other(t!("pce-ld-bios-invalid"));
    if images::size(path)? != NEC_PAC_BIOS_LEN as u64 {
        return Err(invalid());
    }
    recognize(&images::identify(path)?).ok_or_else(invalid)
}

pub(crate) fn inspect_bios(path: &Path) -> io::Result<()> {
    identify(path).map(drop)
}

/// `row`, if a launch in `region` can use it.
fn of_region(row: NecPac, region: Option<NecPacRegion>) -> io::Result<NecPac> {
    if region.is_some_and(|region| row.region != region) {
        return Err(io::Error::other(t!("pce-ld-bios-region", found = row.name)));
    }
    Ok(row)
}

/// The PAC that a launch in `region` uses, and where its image is.
fn resolve_firmware(
    config: &Config,
    folder: &Path,
    region: Option<NecPacRegion>,
) -> io::Result<(NecPac, PathBuf)> {
    if let Some(path) = crate::bios::path(config, BIOS) {
        return Ok((of_region(identify(path)?, region)?, path.to_owned()));
    }
    let found = images::scan(
        folder,
        |len| len == NEC_PAC_BIOS_LEN as u64,
        |image| recognize(&image.identity),
    );
    NEC_PACS
        .iter()
        .filter(|row| region.is_none_or(|want| row.region == want))
        .find_map(|row| found.iter().find(|(found, _)| found == row))
        .cloned()
        .ok_or_else(|| io::Error::other(t!("pce-ld-bios-missing")))
}

pub(crate) fn bios_row(config: &Config, folder: &Path) -> BiosRow {
    let (status, warning) = match resolve_firmware(config, folder, None) {
        Ok((row, path)) => (format!("{} · {}", images::label(&path), row.name), false),
        Err(error) => (error.to_string(), true),
    };
    BiosRow {
        key: BIOS,
        label: "LaserActive NEC PAC",
        status,
        detail: "PAC-N10, PAC-N1, PCE-LP1".into(),
        overridden: crate::bios::path(config, BIOS).is_some(),
        warning,
        alternative_boot: None,
        candidates: Vec::new(),
    }
}

const fn board_source(region: Option<NecPacRegion>) -> BoardSource {
    if region.is_some() {
        BoardSource::Header
    } else {
        BoardSource::Detected
    }
}

pub(super) fn stage(
    config: &Config,
    folders: &Folders,
    source: &Source,
    trace: &crate::load_trace::Trace,
    info: &MediaInfo,
) -> Result<Staged, Refusal> {
    let key = key(info);
    let refuse = |problem| Refusal::new(source, Some(key.clone()), problem);
    let media_error = |detail: String| refuse(Problem::new(t!("pce-ld-media-invalid"), detail));
    let region = match info.region_code.as_deref() {
        Some("U") => Some(NecPacRegion::Usa),
        Some("J") => Some(NecPacRegion::Japan),
        _ => None,
    };
    let bios = folders.path(DataFolder::Bios, config);
    let found = local_first(|| resolve_firmware(config, &bios, region), Result::is_ok)
        .and_then(|(_, path)| read_firmware(&path))
        // The file can hold another PAC than the one it was known for.
        .and_then(|(pac, firmware)| Ok((of_region(pac, region)?, firmware)));
    let (pac, firmware) = found.map_err(|error| {
        let mut problem = Problem::new(t!("pce-ld-bios-required"), error.to_string());
        problem.firmware = true;
        problem.firmware_system = Some(System::PcEngineLd);
        refuse(problem)
    })?;
    let staging = folders.cache(crate::folders::cache::LD_ROM2);
    fs::create_dir_all(&staging).map_err(|error| media_error(error.to_string()))?;
    let preload = config.game_preload();
    let media = MmiSet::open_with_preload(&source.path, &staging, preload.as_ref())
        .map_err(|error| media_error(error.to_string()))?;
    if media.manifest.sha256 != info.manifest_sha256 {
        return Err(media_error(
            "The MMI manifest changed during launch.".into(),
        ));
    }
    let firmware_hash = Sha1::digest(&firmware).into();
    let prepared =
        PreparedPceCd::new_ld(firmware, Arc::new(media), pce::live_options(config, &key))
            .map_err(|error| media_error(format!("{error:?}")))?;
    let mut accessories = pce::accessories(config, &key);
    accessories.tennokoe2 = false;
    prepared
        .boot_with_accessories(accessories, std::num::NonZeroU64::MIN)
        .map_err(|error| media_error(format!("{error:?}")))?;
    let mut files = pce::save_files(folders, config, &key);
    super::preload_notice(&mut files, preload.as_ref());
    Ok(Staged {
        trace: trace.clone(),
        discovery: None,
        mdplus_off: None,
        mdplus: None,
        patch_title: Some(info.name.clone()),
        content: Vec::new(),
        locator: source.clone().into(),
        key,
        files,
        board: BoardStatus {
            short: NAME.into(),
            full: format!("LaserActive · {}", pac.name),
            source: board_source(region),
            sms_profile: None,
        },
        svp_cartridge_boot: false,
        movie: None,
        family: Family::PcEngine,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Pce(Box::new(pce::PceStart::disc(
            prepared,
            accessories,
            folders.path(DataFolder::Saves, config),
            String::new(),
            (pac.name, firmware_hash),
        ))),
        save_enabled: false,
        bytes: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pac_fits_its_own_region_and_a_disc_without_one() {
        for row in NEC_PACS {
            for region in [NecPacRegion::Usa, NecPacRegion::Japan] {
                assert_eq!(
                    of_region(row, Some(region)).is_ok(),
                    row.region == region,
                    "{}",
                    row.name
                );
            }
            assert_eq!(of_region(row, None).unwrap(), row);
        }
    }

    #[test]
    fn board_source_follows_manifest_region() {
        assert_eq!(board_source(Some(NecPacRegion::Usa)), BoardSource::Header);
        assert_eq!(board_source(Some(NecPacRegion::Japan)), BoardSource::Header);
        assert_eq!(board_source(None), BoardSource::Detected);
    }
}
