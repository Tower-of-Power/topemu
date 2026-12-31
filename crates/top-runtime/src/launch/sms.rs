// SPDX-License-Identifier: MPL-2.0
//! Starting a Master System or a Game Gear from the manifest of a movie
//! (ADR-0042 §2.4, "The manifest is also the recipe").
//!
//! | Part | Content |
//! | --- | --- |
//! | `name` | `sms` or `gg` |
//! | `media` `cartridge` | the payload as loaded (SHA-256) |
//! | `firmware` `bios` | the boot ROM (SHA-256), when the console runs one |
//! | `durable` `save` | the battery RAM at the start, when the cartridge has one |
//! | `boot` `board` | the key of the console board ([`SmsBoard::key`]), which is its model and region |
//! | `boot` `cartridge_board` | the two bytes of the cartridge wiring ([`Board::identity_bytes`]), also when it was inferred |
//! | `entries` | the controller of each port, the boot path, and Enhanced PSG, which are options |
//!
//! The 3-D glasses only change the picture, so they do not bind.
//!
//! The SG-1000 and the SC-3000 share the session type. They have no row and
//! cannot record.
use std::{fmt, num::NonZeroU64};

use sha2::{Digest as _, Sha256};
use top_core::{StateError, cartridge::sms::Board};
use top_host_api::{ENHANCED_PSG_KEY, OptionSet as _, entry_binds};
use top_session::{
    MediumIdentity, SMS_3D_KEY, SMS_ANAGLYPH_COLOUR_KEY, SMS_APERTURE_KEY, SMS_GLASSES_KEY,
    SMS_PORT_KEYS, SMS_SWAP_EYES_KEY, SmsBatterySave, SmsBios, SmsBoard, SmsSaveKey, SmsSession,
    SmsSettings,
};
use top_workbench::{
    BenchMovie, Console as Row, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw,
    SeatManifest,
};

use crate::movie::{self, BadManifest, Mismatch};

/// Names in the manifest. They are part of the movie format.
pub const CARTRIDGE: &str = "cartridge";
pub const BIOS: &str = "bios";
pub const SAVE: &str = "save";
pub const BOARD: &str = "board";
pub const CARTRIDGE_BOARD: &str = "cartridge_board";

/// The files the host found for a movie.
#[derive(Clone, Copy, Default)]
pub struct SmsMedia<'a> {
    pub cartridge: &'a [u8],
    /// The boot ROM that [`movie_bios`] names. Another one is left aside.
    pub bios: Option<&'a SmsBios>,
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe one Master System or Game Gear.
    Unsupported,
    /// The host has no file for this role.
    MissingMedia(&'static str),
    Load(StateError),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The console was built and is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => {
                f.write_str("the movie is not of a single Master System or Game Gear")
            }
            Self::MissingMedia(role) => write!(f, "the movie needs a file: {role}"),
            Self::Load(error) => write!(f, "the movie's console does not start: {error:?}"),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

pub(crate) fn replay_law(session: &SmsSession) -> ReplayLaw {
    ReplayLaw {
        core: "sms".into(),
        profile: "exact".into(),
        epoch: session.behaviour_epoch(),
        schema: session.schema_digest(),
        field_cut: 0,
    }
}

/// `None` for a board without a row.
pub(crate) fn console(session: &SmsSession) -> Option<Row> {
    let board = session.board();
    if board.is_discrete_ti() {
        return None;
    }
    let medium = |role: &str, identity: MediumIdentity| Medium {
        role: role.into(),
        scheme: DigestScheme::Sha256,
        digest: identity.sha256,
        size: identity.bytes,
    };
    let save = session.battery_ram().map(|save| DurableImage {
        role: SAVE.into(),
        sha256: Sha256::digest(save.bytes).into(),
        bytes: save.bytes.to_vec(),
    });
    let bios = session.bios_identity();
    Some(Row {
        name: if board.is_gg() { "gg" } else { "sms" }.into(),
        media: vec![medium(CARTRIDGE, session.cartridge_identity())],
        firmware: bios.map(|bios| medium(BIOS, bios)).into_iter().collect(),
        durable: save.into_iter().collect(),
        boot: vec![
            (BOARD.into(), board.key().into()),
            (
                CARTRIDGE_BOARD.into(),
                session.cartridge_wiring().identity_bytes().into(),
            ),
        ],
        ports: Vec::new(),
    })
}

fn single(movie: &BenchMovie) -> Option<&SeatManifest> {
    match &movie.manifest {
        Manifest::Bound { seats, .. } => match &seats[..] {
            [row] => Some(row),
            _ => None,
        },
        _ => None,
    }
}

fn boot<'a>(console: &'a Row, key: &str) -> Option<&'a [u8]> {
    let pair = console.boot.iter().find(|(name, _)| name == key);
    pair.map(|(_, value)| value.as_slice())
}

fn board(row: &SeatManifest) -> Option<SmsBoard> {
    let [console] = &row.consoles[..] else {
        return None;
    };
    let key = boot(console, BOARD)?;
    SmsBoard::SMS_PROFILES
        .into_iter()
        .chain([SmsBoard::GameGear3155378Ntsc])
        .find(|board| board.key().as_bytes() == key)
}

/// The boot ROM that `movie` runs, by its SHA-256, and the console board it is
/// for, so that the host can look for it. `None` when the movie runs none.
#[must_use]
pub fn movie_bios(movie: &BenchMovie) -> Option<(SmsBoard, [u8; 32])> {
    let row = single(movie)?;
    let board = board(row)?;
    let mut images = row.consoles.iter().flat_map(|console| &console.firmware);
    let bios = images.find(|image| image.role == BIOS)?;
    Some((board, bios.digest))
}

/// Power on the console that `movie` was made on, once its manifest agrees
/// with itself. See [`from_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_manifest`] refuses.
pub fn from_movie(
    movie: &BenchMovie,
    media: SmsMedia<'_>,
    user: &SmsSettings,
) -> Result<SmsSession, ReplayLaunchError> {
    let row = single(movie).ok_or(ReplayLaunchError::Unsupported)?;
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    from_manifest(row, media, user)
}

/// Power on the console that `row` describes. Everything that binds comes from
/// the row; `user` only gives the picture settings.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, a missing cartridge or boot ROM, a save that
/// does not fit, and a console that is not the movie's in the end, naming the
/// first difference.
pub fn from_manifest(
    row: &SeatManifest,
    media: SmsMedia<'_>,
    user: &SmsSettings,
) -> Result<SmsSession, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let (board, wiring) = board(row)
        .zip(
            boot(console, CARTRIDGE_BOARD)
                .and_then(|bytes| bytes.try_into().ok())
                .and_then(Board::from_identity_bytes),
        )
        .ok_or(ReplayLaunchError::Unsupported)?;
    if media.cartridge.is_empty() {
        return Err(ReplayLaunchError::MissingMedia(CARTRIDGE));
    }
    // A save belongs to the bytes it was made with. Another cartridge is named
    // by the comparison below.
    let save = match &console.durable[..] {
        [] => None,
        [image] if image.role == SAVE => Some(SmsBatterySave {
            key: SmsSaveKey {
                system: board.cartridge_system(),
                sha256: Sha256::digest(media.cartridge).into(),
                geometry: wiring.geometry().ok_or(ReplayLaunchError::Unsupported)?,
            },
            bytes: &image.bytes,
        }),
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let bios = media.bios.filter(|bios| {
        let named = console.firmware.iter().find(|image| image.role == BIOS);
        bios.board() == board && named.is_some_and(|image| image.digest == bios.sha256())
    });
    let mut session = settings(row, board, user)
        .load_with_firmware(
            media.cartridge.into(),
            Some(wiring),
            save,
            bios.cloned(),
            NonZeroU64::MIN,
        )
        .map_err(ReplayLaunchError::Load)?;
    let live = movie::seat_manifest(&mut session, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(|mismatch| match mismatch {
        // The host has no image, so none of them is the wrong one.
        Mismatch::Firmware(role) if role == BIOS && media.bios.is_none() => {
            ReplayLaunchError::MissingMedia(BIOS)
        }
        other => ReplayLaunchError::Mismatch(other),
    })?;
    Ok(session)
}

/// The user's picture on the movie's console. What this build does not know is
/// found by the comparison, which names it.
fn settings(row: &SeatManifest, board: SmsBoard, user: &SmsSettings) -> SmsSettings {
    let own = |key| user.value(key).unwrap_or_default();
    let mut settings = SmsSettings::new(board)
        .with_overscan(own(SMS_APERTURE_KEY) == "overscan")
        .with_glasses(own(SMS_GLASSES_KEY) == "on")
        .with_3d(own(SMS_3D_KEY))
        .with_anaglyph_colour(own(SMS_ANAGLYPH_COLOUR_KEY))
        .with_swap_eyes(own(SMS_SWAP_EYES_KEY) == "on");
    for entry in row.entries.iter().filter(|entry| entry_binds(entry)) {
        if entry.id == ENHANCED_PSG_KEY {
            settings = settings.with_enhanced_psg(entry.value == "on");
        }
        for (port, key) in (0..).zip(SMS_PORT_KEYS) {
            if entry.id == key {
                settings = settings.with_device(port, &entry.value);
            }
        }
    }
    settings
}

#[cfg(test)]
mod tests {
    use top_core::cartridge::sms::{SegaWiring, SramSize};

    use super::*;

    const ROM: [u8; 0x400] = [0; 0x400];

    fn sram() -> Board {
        Board::sega(SegaWiring::Pages3, Some(SramSize::KiB8))
    }

    fn save_key(board: SmsBoard) -> SmsSaveKey {
        SmsSaveKey {
            system: board.cartridge_system(),
            sha256: Sha256::digest(ROM).into(),
            geometry: sram().geometry().unwrap(),
        }
    }

    fn bios(board: SmsBoard, fill: u8) -> SmsBios {
        SmsBios::new(board, vec![fill; 0x400].into()).unwrap()
    }

    fn row(settings: SmsSettings, save: Option<&[u8]>, bios: Option<SmsBios>) -> SeatManifest {
        let key = save_key(settings.board());
        let mut session = settings
            .load_with_firmware(
                ROM.into(),
                Some(sram()),
                save.map(|bytes| SmsBatterySave { key, bytes }),
                bios,
                NonZeroU64::MIN,
            )
            .unwrap();
        movie::seat_manifest(&mut session, "test", &[]).unwrap()
    }

    fn media(bios: Option<&SmsBios>) -> SmsMedia<'_> {
        SmsMedia {
            cartridge: &ROM,
            bios,
        }
    }

    fn user() -> SmsSettings {
        SmsSettings::new(SmsBoard::Sms2ExportNtsc)
    }

    fn refused(row: &SeatManifest, media: SmsMedia<'_>) -> Mismatch {
        match from_manifest(row, media, &user()) {
            Err(ReplayLaunchError::Mismatch(mismatch)) => mismatch,
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("another console was accepted"),
        }
    }

    #[test]
    fn the_row_overrides_the_settings_and_the_files_of_the_user() {
        let save = vec![0x3c; SramSize::KiB8.bytes()];
        let pal = SmsBoard::Sms1ExportPal;
        let own = bios(pal, 0);
        let made = SmsSettings::new(pal)
            .with_enhanced_psg(true)
            .with_device(0, "phaser")
            .with_device(1, "paddle");
        let row = row(made.clone(), Some(&save), Some(own.clone()));
        let console = &row.consoles[0];
        assert_eq!(console.name, "sms");
        assert_eq!(console.firmware[0].digest, own.sha256());
        assert_eq!(console.firmware[0].size, 0x400);
        assert_eq!(console.durable[0].bytes, save);
        assert_eq!(boot(console, BOARD), Some(&b"sms1-export-pal"[..]));

        // The picture is the user's; the rest is the movie's.
        let user = user().with_overscan(true).with_device(0, "sports-pad");
        let session = from_manifest(&row, media(Some(&own)), &user).unwrap();
        assert_eq!(session.board(), pal);
        assert_eq!(session.persisted_save(), save);
        assert_eq!(session.cartridge_wiring(), sram());
        assert_eq!(session.bios_identity().unwrap().sha256, own.sha256());
        for (port, key) in (0..).zip(SMS_PORT_KEYS) {
            let device = top_host_api::PortSet::device(&made, port);
            assert_eq!(session.port_device(port), device, "{key}");
        }
        assert!(session.session_identity().enhanced_psg.is_some());
    }

    #[test]
    fn a_game_gear_row_builds_a_game_gear() {
        let row = row(SmsSettings::new(SmsBoard::GameGear3155378Ntsc), None, None);
        assert_eq!(row.consoles[0].name, "gg");
        assert!(row.consoles[0].firmware.is_empty());
        let session = from_manifest(&row, media(None), &user()).unwrap();
        assert!(session.board().is_gg());
    }

    #[test]
    fn a_boot_rom_that_is_not_the_movies_is_left_aside_or_named() {
        let board = SmsBoard::Sms2ExportNtsc;
        let (own, other) = (bios(board, 0), bios(board, 1));
        let direct = row(SmsSettings::new(board), None, None);
        let session = from_manifest(&direct, media(Some(&own)), &user()).unwrap();
        assert_eq!(session.bios_identity(), None);

        let booted = row(SmsSettings::new(board), None, Some(own));
        let mismatch = refused(&booted, media(Some(&other)));
        assert_eq!(mismatch, Mismatch::Firmware(BIOS.into()));
        assert!(matches!(
            from_manifest(&booted, media(None), &user()),
            Err(ReplayLaunchError::MissingMedia(BIOS))
        ));
    }

    #[test]
    fn a_row_that_is_not_this_console_is_named() {
        let stock = || row(SmsSettings::new(SmsBoard::Sms2ExportNtsc), None, None);

        let mut other = stock();
        other.consoles[0].media[0].digest[0] ^= 1;
        let mismatch = refused(&other, media(None));
        assert_eq!(mismatch, Mismatch::Medium(CARTRIDGE.into()));

        let mut other = stock();
        other.law.profile = "play".into();
        let mismatch = refused(&other, media(None));
        assert_eq!(mismatch, Mismatch::Profile("play".into()));

        let mut other = stock();
        other.law.epoch += 1;
        let mismatch = refused(&other, media(None));
        assert_eq!(mismatch, Mismatch::Epoch(other.law.epoch));

        let mut other = stock();
        let port = other.entries.iter_mut().find(|e| e.id == SMS_PORT_KEYS[0]);
        port.unwrap().value = "of_another_build".into();
        let mismatch = refused(&other, media(None));
        assert_eq!(mismatch, Mismatch::Entry(SMS_PORT_KEYS[0].into()));

        let damages: [fn(&mut Row); 5] = [
            |console| console.boot.clear(),
            |console| console.boot[0].1 = b"sg-1000-ntsc".to_vec(),
            |console| console.boot[1].1 = vec![0xff, 0xff],
            |console| {
                console.boot[1].1 = Board::sega(SegaWiring::Pages3, None)
                    .identity_bytes()
                    .into();
            },
            |console| console.durable[0].role = "other".into(),
        ];
        for damage in damages {
            let mut other = stock();
            damage(&mut other.consoles[0]);
            assert!(matches!(
                from_manifest(&other, media(None), &user()),
                Err(ReplayLaunchError::Unsupported)
            ));
        }
        assert!(matches!(
            from_manifest(&stock(), SmsMedia::default(), &user()),
            Err(ReplayLaunchError::MissingMedia(CARTRIDGE))
        ));
    }

    /// They share the session type.
    #[test]
    fn a_discrete_board_has_no_row() {
        let mut session = SmsSettings::new(SmsBoard::Sg1000Ntsc)
            .load(ROM.into(), None, None, NonZeroU64::MIN)
            .unwrap();
        assert!(movie::seat_manifest(&mut session, "test", &[]).is_none());
    }
}
