// SPDX-License-Identifier: MPL-2.0
//! The key a launch reads a file's own settings under, for a file that is
//! not running. Everything that edits a game's settings from outside the game
//! asks here, so an edit always reaches the next launch.

use std::{io, path::Path};

use top_content::{ImportOptions, Source};
use top_runtime::config::Config;

use super::{
    GameConsole, dc, disc_launch_path, jag, mld, neogeo, ngcd, pcecd, pceld, pcfx, psx, read, tdo,
};
use crate::{folders::Folders, library::ListedDisc};

/// Where a library row's settings are, and the file it names: an archive's row
/// resolves to the member that holds the game. `disc` is the system the
/// library lists a disc under.
///
/// # Errors
/// Reports a file that cannot be read.
pub(crate) fn settings_key(
    config: &Config,
    folders: &Folders,
    source: Source,
    disc: Option<ListedDisc>,
) -> io::Result<(GameConsole, Source)> {
    let streaming = || ngcd::stream_options(folders, config);
    let probe = |path: &Path| {
        ngcd::probe(path, &ImportOptions::new(), &streaming()).map_err(io::Error::other)
    };
    // Older families key a playlist by the disc it boots.
    let first = || {
        if !crate::disc_target::is_playlist(&source.path) {
            return Ok(source.path.clone());
        }
        let members = top_content::read_disc_playlist(&source.path)?;
        members
            .into_iter()
            .next()
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    };
    let key = match disc {
        Some(ListedDisc::MegaCd | ListedDisc::X32Cd) => {
            return super::sega_disc_console(config, folders, &source)
                .map(|console| (console, source));
        }
        Some(ListedDisc::NeoGeoCd) => probe(&source.path)?.key(),
        Some(ListedDisc::Tdo) => tdo::disc_key(&probe(&source.path)?.disc),
        Some(ListedDisc::JaguarCd) => jag::disc_key(&probe(&source.path)?.disc),
        // Settings open without the System Card the start needs.
        Some(ListedDisc::PceCd) => {
            pcecd::disc_key(&probe(&source.path)?.disc, streaming().cache_dir.as_deref())
                .map_err(io::Error::other)?
        }
        Some(ListedDisc::PcFx) if pcfx::is_huexe(&source.path) => pcfx::huexe_key(&source.path)?,
        Some(ListedDisc::PcFx) => pcfx::disc_key(&probe(&first()?)?.disc),
        Some(ListedDisc::Psx) => psx::disc_key(&probe(&first()?)?.disc),
        Some(ListedDisc::Dc) => dc::disc_key(&probe(&first()?)?.disc),
        Some(ListedDisc::Marty) => {
            let paths = if crate::disc_target::is_playlist(&source.path) {
                top_runtime::mdcd::disc_set_paths(&source.path)?
            } else {
                vec![source.path.clone()]
            };
            top_content::marty::Title::discs(&paths, &ImportOptions::new(), &streaming())
                .map_err(io::Error::other)?
                .key()
        }
        Some(ListedDisc::MartyFloppy) => top_content::marty::floppy_title(&source.path)?
            .ok_or(io::ErrorKind::InvalidData)?
            .key(),
        Some(ListedDisc::Saturn) => {
            top_runtime::content_key::saturn_disc(probe(&source.path)?.disc.fingerprint())
        }
        Some(ListedDisc::Pippin) => {
            top_runtime::content_key::pippin_disc(probe(&first()?)?.disc.fingerprint())
        }
        Some(ListedDisc::PceLd) => pceld::key_at(&source.path)?,
        Some(ListedDisc::MegaLd) => mld::game_key(&source.path)?,
        Some(ListedDisc::Ambiguous) => return Err(io::ErrorKind::InvalidInput.into()),
        None => return cartridge(source),
    };
    let console = GameConsole {
        key,
        machine_key: None,
        region: None,
        cd: false,
    };
    Ok((console, source))
}

/// The settings key of a cartridge file, or `None` for a disc image.
pub(crate) fn cartridge_key(source: &Source) -> io::Result<Option<String>> {
    if source.member.is_none()
        && (mld::is_mmi(&source.path)
            || pcfx::is_huexe(&source.path)
            || disc_launch_path(source.game_path()))
    {
        return Ok(None);
    }
    cartridge(source.clone()).map(|(console, _)| Some(console.key))
}

fn cartridge(source: Source) -> io::Result<(GameConsole, Source)> {
    let set = top_runtime::family::source_set(&source);
    if let Some(key) = set
        .map(|(_, info)| crate::game_key(info.descriptor))
        .or_else(|| neogeo_key(&source))
    {
        let console = GameConsole {
            key,
            machine_key: None,
            region: None,
            cd: false,
        };
        return Ok((console, source));
    }
    let (bytes, source) = read(&source)?;
    let region = top_content::cartridge_region(&bytes, bytes.len() as u64)
        .unwrap_or(top_session::CdRegion::Usa);
    let console = GameConsole {
        key: crate::game_key(&bytes),
        machine_key: None,
        region: Some(region),
        cd: false,
    };
    Ok((console, source))
}

/// The key of a loose Neo Geo set. Its saves and settings follow the set's
/// name, not its bytes.
pub(crate) fn neogeo_key(source: &Source) -> Option<String> {
    source
        .member
        .is_none()
        .then(|| neogeo::scan_file(&source.path))
        .flatten()
        .map(|scan| neogeo::settings_key(&scan))
}
