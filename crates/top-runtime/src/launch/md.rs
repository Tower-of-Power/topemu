// SPDX-License-Identifier: MPL-2.0
//! A Mega Drive built from the manifest of a movie (ADR-0042 §2.4, "The
//! manifest is also the recipe").
//!
//! The session keeps its save memory to itself: start its runtime without a
//! save path, and nothing is written to the user's files.
use std::{fmt, num::NonZeroU64};

use sha2::{Digest as _, Sha256};
use top_core::cartridge::Format;
use top_host_api::entry_binds;
use top_session::{DebugSession, MdLoadError, MdSettings};
use top_workbench::{BenchMovie, Console, Manifest, SeatManifest};

use crate::movie::{self, BadManifest, Mismatch};

/// Names in the manifest of a Mega Drive. They are part of the movie format.
pub const CARTRIDGE: &str = "cartridge";
pub const TMSS: &str = "tmss";
pub const SVP: &str = "svp";
pub const SAVE: &str = "save";
/// The boot value that holds the key of the chosen cartridge board.
pub const BOARD: &str = "cartridge_board";

/// The files the host found for a movie. An image that the movie does not
/// name is not used.
#[derive(Clone, Copy, Default)]
pub struct MdMedia<'a> {
    /// The cartridge file, in any format the loader reads.
    pub cartridge: &'a [u8],
    /// The user's TMSS firmware. Without it, or with one that is not the
    /// movie's, the built-in open firmware is tried.
    pub tmss: &'a [u8],
    pub svp: &'a [u8],
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe one Mega Drive with one cartridge.
    Unsupported,
    Load(MdLoadError),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The machine was built and is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie is not of a single Mega Drive cartridge"),
            Self::Load(error) => write!(f, "the movie's cartridge does not start: {error:?}"),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

/// Power on the machine that `movie` was made on, once its manifest agrees
/// with itself. See [`from_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_manifest`] refuses.
pub fn from_movie(
    movie: &BenchMovie,
    media: MdMedia<'_>,
    user: &MdSettings,
) -> Result<DebugSession, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    from_manifest(row, media, user)
}

/// Power on the machine that `row` describes. Everything that binds comes from
/// the movie; `user` gives the presentation and is not changed.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, content that the loader refuses, and a
/// machine that is not the movie's in the end, naming the first difference.
pub fn from_manifest(
    row: &SeatManifest,
    media: MdMedia<'_>,
    user: &MdSettings,
) -> Result<DebugSession, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let save = match &console.durable[..] {
        [] => None,
        [image] if image.role == SAVE => Some(image.bytes.as_slice()),
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let mut settings = user.clone();
    let region = top_content::cartridge_region(media.cartridge, media.cartridge.len() as u64);
    settings.detect_region(region);
    // What this build does not know is found by the comparison below, which
    // names it.
    for entry in row.entries.iter().filter(|entry| entry_binds(entry)) {
        let _ = settings.select(&entry.id, &entry.value);
    }
    let board = console.boot.iter().find(|(key, _)| key == BOARD);
    if let Some(key) = board.and_then(|(_, key)| std::str::from_utf8(key).ok()) {
        settings.set_cartridge_board(key);
    }
    let mut session = settings
        .load_with_save(
            media.cartridge,
            Format::Auto,
            named(console, TMSS, media.tmss).into(),
            named(console, SVP, media.svp),
            NonZeroU64::MIN,
            save,
        )
        .map_err(ReplayLaunchError::Load)?;
    let live = movie::seat_manifest(&mut session, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)?;
    Ok(session)
}

/// `image` if it is the firmware that the console names under `role`.
fn named<'a>(console: &Console, role: &str, image: &'a [u8]) -> &'a [u8] {
    let digest: [u8; 32] = Sha256::digest(image).into();
    let wanted = console
        .firmware
        .iter()
        .any(|medium| medium.role == role && medium.digest == digest);
    if wanted { image } else { &[] }
}

#[cfg(test)]
mod tests {
    use top_core::{Board, MdOptions};
    use top_host_api::OptionSet;
    use top_session::{MD_REGION_KEY, TMSS_KEY};

    use super::*;

    fn settings(options: &[(&str, &str)]) -> MdSettings {
        let mut settings = MdSettings::new(Board::EARLY_NTSC, MdOptions::default());
        for (key, value) in options {
            settings.select(key, value).unwrap();
        }
        settings
    }

    /// A cartridge with a battery that allows every region.
    fn cartridge() -> Vec<u8> {
        let mut rom = vec![0; 0x800];
        rom[..8].copy_from_slice(&[0x00, 0xff, 0x10, 0x00, 0, 0, 2, 0]);
        rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        rom[0x1b0..0x1bc].copy_from_slice(b"RA\xe0\x20\x00\x20\x00\x00\x00\x20\x2f\xff");
        rom[0x1f0..0x1f3].copy_from_slice(b"JUE");
        // bra.s *
        rom[0x200..0x202].copy_from_slice(&[0x60, 0xfe]);
        rom
    }

    fn record(options: &[(&str, &str)], save: Option<&[u8]>) -> SeatManifest {
        let mut session = settings(options)
            .load_with_save(
                &cartridge(),
                Format::Auto,
                Box::new([]),
                &[],
                NonZeroU64::MIN,
                save,
            )
            .unwrap();
        movie::seat_manifest(&mut session, "md", &[]).unwrap()
    }

    #[test]
    fn the_movie_overrides_the_options_and_the_save_of_the_user() {
        let mut save = record(&[], None).consoles[0].durable[0].bytes.clone();
        save[0] ^= 0xff;
        let row = record(&[(MD_REGION_KEY, "europe"), (TMSS_KEY, "on")], Some(&save));
        assert_eq!(row.consoles[0].firmware[0].role, TMSS);

        let user = settings(&[(MD_REGION_KEY, "japan")]);
        let rom = cartridge();
        let media = MdMedia {
            cartridge: &rom,
            // Not the movie's, which ran the open firmware.
            tmss: &[1; 4],
            svp: &[],
        };
        let session = from_manifest(&row, media, &user).unwrap();
        assert!(session.is_pal());
        assert_eq!(session.persisted_save(), save);
        assert_eq!(user.value(MD_REGION_KEY), Some("japan"));
    }

    #[test]
    fn another_cartridge_or_an_unknown_setting_is_named() {
        let mut row = record(&[], None);
        let refused = |row: &SeatManifest, rom: &[u8]| {
            let media = MdMedia {
                cartridge: rom,
                ..MdMedia::default()
            };
            match from_manifest(row, media, &settings(&[])) {
                Err(ReplayLaunchError::Mismatch(mismatch)) => mismatch,
                Err(other) => panic!("{other}"),
                Ok(_) => panic!("another machine was accepted"),
            }
        };
        let mut other = cartridge();
        other[0x300] = 1;
        assert_eq!(refused(&row, &other), Mismatch::Medium(CARTRIDGE.into()));

        let entry = row
            .entries
            .iter_mut()
            .find(|entry| entry_binds(entry))
            .unwrap();
        entry.id = "of_another_build".into();
        assert_eq!(
            refused(&row, &cartridge()),
            Mismatch::Entry("of_another_build".into())
        );
    }
}
