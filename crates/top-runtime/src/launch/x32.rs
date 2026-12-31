// SPDX-License-Identifier: MPL-2.0
//! Starting a 32X cartridge from the manifest of a movie (ADR-0042 §2.4, "The
//! manifest is also the recipe").
//!
//! | Part | Content |
//! | --- | --- |
//! | `law` `profile` | `exact`, the serial board that keeps the peer contract |
//! | `name` | `32x` |
//! | `media` `cartridge` | the image (SHA-256) |
//! | `firmware` `tmss` | the boot ROM of the console, when it runs one |
//! | `firmware` `32x_vectors`, `32x_master`, `32x_slave` | the three boot ROMs of the adapter, always |
//! | `durable` `save` | the cartridge save at the start, when there is one |
//! | `boot` `cartridge_board` | the key of the chosen cartridge board |
//! | `boot` `straps` | the console board, region included, as a plain Mega Drive writes it |
//! | `entries` | the controllers and the options |
//!
//! Fast cartridge ROM access exists on the Fast board only. The Exact board
//! leaves it out, so a row always gives it as off, whatever the user chose.
//!
//! The Fast profile (`32x-play`) is for local play only (ADR-0076 §4). It has
//! no row, so it neither records nor plays a movie, and a row that names it is
//! refused. The serial board without the peer contract has no row either: it
//! has another behaviour epoch, and nothing here could build it again.
//!
//! A cartridge that a plain Mega Drive cannot record, and a Mega `EverDrive`
//! PRO, cannot record here.
use std::{fmt, num::NonZeroU64};

use sha2::{Digest as _, Sha256};
use top_core::{MdMediumRole, S32xFirmware, S32xProfile, cartridge::Format};
use top_host_api::entry_binds;
use top_session::{MdLoadError, MdSettings, NativeSession};
use top_workbench::{
    BenchMovie, Console, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw, SeatManifest,
};

use super::md::{boot_value, named, straps};
use crate::movie::{self, BadManifest, Mismatch};

/// Names in the manifest. They are part of the movie format.
pub use super::md::{BOARD, CARTRIDGE, SAVE, STRAPS, TMSS};
pub const VECTORS: &str = "32x_vectors";
pub const MASTER: &str = "32x_master";
pub const SLAVE: &str = "32x_slave";

/// A 32X cartridge console, with the peer contract or without it.
pub type X32Session<const PEER: bool = true> = NativeSession<S32xProfile<false, true, PEER>>;

/// The files the host found for a movie.
#[derive(Clone, Copy)]
pub struct X32Media<'a> {
    pub cartridge: &'a [u8],
    /// The user's TMSS firmware. Without it, or with one that is not the
    /// movie's, the built-in open firmware is tried.
    pub tmss: &'a [u8],
    /// The boot ROMs of the adapter, which does not start without them.
    pub firmware: &'a S32xFirmware,
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe one 32X with a cartridge.
    Unsupported,
    /// The host has no file for this role.
    MissingMedia(&'static str),
    Load(MdLoadError),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The console was built and is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie is not of a single 32X with a cartridge"),
            Self::MissingMedia(role) => write!(f, "the movie needs a file: {role}"),
            Self::Load(error) => write!(f, "the movie's cartridge does not start: {error:?}"),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

/// `None` without the peer contract, which [`from_manifest`] always asks for.
pub(crate) fn replay_law<const PEER: bool>(session: &X32Session<PEER>) -> Option<ReplayLaw> {
    PEER.then(|| ReplayLaw {
        core: "32x".into(),
        profile: "exact".into(),
        epoch: session.behaviour_epoch(),
        schema: session.schema_digest(),
        field_cut: 0,
    })
}

/// `None` for a cartridge that a cold start cannot build again.
pub(crate) fn console<const PEER: bool>(session: &X32Session<PEER>) -> Option<Console> {
    let mounted = session.movie_media()?;
    let medium = |role: &str, digest, size| Medium {
        role: role.into(),
        scheme: DigestScheme::Sha256,
        digest,
        size,
    };
    let mut media = Vec::new();
    let mut firmware = Vec::new();
    for entry in mounted.console {
        match entry.role {
            MdMediumRole::Cartridge => media.push(medium(CARTRIDGE, entry.sha256, entry.len)),
            MdMediumRole::Tmss => firmware.push(medium(TMSS, entry.sha256, entry.len)),
            _ => return None,
        }
    }
    let adapter = [(VECTORS, 256), (MASTER, 2048), (SLAVE, 1024)];
    for ((role, size), digest) in adapter.into_iter().zip(mounted.adapter) {
        firmware.push(medium(role, digest, size));
    }
    let save = session.persisted_save();
    let durable = (!save.is_empty()).then(|| DurableImage {
        role: SAVE.into(),
        sha256: Sha256::digest(save).into(),
        bytes: save.to_vec(),
    });
    Some(Console {
        name: "32x".into(),
        media,
        firmware,
        durable: durable.into_iter().collect(),
        boot: vec![
            (
                BOARD.into(),
                session.settings().cartridge_board().key.into(),
            ),
            (STRAPS.into(), straps(session.board_straps())),
        ],
        ports: Vec::new(),
    })
}

/// Power on the console that `movie` was made on, once its manifest agrees
/// with itself. See [`from_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_manifest`] refuses.
pub fn from_movie(
    movie: &BenchMovie,
    media: X32Media<'_>,
    user: &MdSettings,
) -> Result<X32Session, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    from_manifest(row, media, user)
}

/// Power on the console that `row` describes, always on the Exact board.
/// Everything that binds comes from the row; `user` gives the presentation
/// and is not changed.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, a missing cartridge, content that the
/// loader refuses, and a console that is not the movie's in the end, naming
/// the first difference.
pub fn from_manifest(
    row: &SeatManifest,
    media: X32Media<'_>,
    user: &MdSettings,
) -> Result<X32Session, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    if !matches!(&console.media[..], [medium] if medium.role == CARTRIDGE) {
        return Err(ReplayLaunchError::Unsupported);
    }
    if media.cartridge.is_empty() {
        return Err(ReplayLaunchError::MissingMedia(CARTRIDGE));
    }
    let save = match &console.durable[..] {
        [] => None,
        [image] if image.role == SAVE => Some(image.bytes.as_slice()),
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let mut settings = user.clone();
    // The adapter's options exist only once they are added.
    settings.add_s32x_hacks();
    let region = top_content::cartridge_region(media.cartridge, media.cartridge.len() as u64);
    settings.detect_region(region);
    // What this build does not know is found by the comparison below, which
    // names it.
    for entry in row.entries.iter().filter(|entry| entry_binds(entry)) {
        let _ = settings.select(&entry.id, &entry.value);
    }
    if let Some(key) =
        boot_value(&console.boot, BOARD).and_then(|key| std::str::from_utf8(key).ok())
    {
        settings.set_cartridge_board(key);
    }
    let mut session = settings
        .load_s32x_profile::<true>(
            media.cartridge,
            Format::Auto,
            named(console, TMSS, media.tmss).into(),
            media.firmware.clone(),
            NonZeroU64::MIN,
            save,
        )
        .map_err(ReplayLaunchError::Load)?;
    let live = movie::seat_manifest(&mut session, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)?;
    Ok(session)
}

#[cfg(test)]
mod tests {
    use top_host_api::OptionSet as _;
    use top_session::{MD_REGION_KEY, TMSS_KEY, X32_FAST_CARTRIDGE_ROM_KEY};

    use super::*;
    use crate::tests::mars;

    /// VDP debug forcing: on by default, and part of the machine on this board.
    const FORCING: &str = "HACK-0009";

    fn settings(options: &[(&str, &str)]) -> MdSettings {
        let mut settings = MdSettings::default();
        settings.add_s32x_hacks();
        for (key, value) in options {
            settings.select(key, value).unwrap();
        }
        settings
    }

    fn load<const PEER: bool>(options: &[(&str, &str)], save: Option<&[u8]>) -> X32Session<PEER> {
        settings(options)
            .load_s32x_profile::<PEER>(
                &mars::cartridge(),
                Format::Auto,
                Box::default(),
                mars::firmware(),
                NonZeroU64::MIN,
                save,
            )
            .unwrap()
    }

    fn record(options: &[(&str, &str)], save: Option<&[u8]>) -> SeatManifest {
        movie::seat_manifest(&mut load::<true>(options, save), "32x", &[]).unwrap()
    }

    fn start(
        row: &SeatManifest,
        cartridge: &[u8],
        firmware: &S32xFirmware,
        user: &MdSettings,
    ) -> Result<X32Session, ReplayLaunchError> {
        let media = X32Media {
            cartridge,
            // Not the movie's, which ran the open firmware or none.
            tmss: &[1; 4],
            firmware,
        };
        from_manifest(row, media, user)
    }

    fn refused(row: &SeatManifest, cartridge: &[u8], firmware: &S32xFirmware) -> Mismatch {
        match start(row, cartridge, firmware, &settings(&[])) {
            Err(ReplayLaunchError::Mismatch(mismatch)) => mismatch,
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("another console was accepted"),
        }
    }

    #[test]
    fn the_row_overrides_the_options_and_the_save_of_the_user() {
        let mut save = record(&[], None).consoles[0].durable[0].bytes.clone();
        save[0] ^= 0xff;
        let options = [
            (MD_REGION_KEY, "europe"),
            (TMSS_KEY, "on"),
            (FORCING, "off"),
        ];
        let row = record(&options, Some(&save));
        let console = &row.consoles[0];
        let roles: Vec<_> = console.firmware.iter().map(|m| m.role.as_str()).collect();
        assert_eq!(roles, [TMSS, VECTORS, MASTER, SLAVE]);
        let bios = mars::firmware();
        let images = [&bios.overlay[..], &bios.master[..], &bios.slave[..]];
        for (medium, image) in console.firmware[1..].iter().zip(images) {
            assert_eq!(medium.digest, <[u8; 32]>::from(Sha256::digest(image)));
            assert_eq!(medium.size, image.len() as u64);
        }

        let user = settings(&[(MD_REGION_KEY, "japan")]);
        let session = start(&row, &mars::cartridge(), &bios, &user).unwrap();
        assert!(session.is_pal());
        assert_eq!(session.persisted_save(), save);
        assert_eq!(session.settings().value(FORCING), Some("off"));
        assert_eq!(user.value(MD_REGION_KEY), Some("japan"));
    }

    #[test]
    fn fast_cartridge_rom_does_not_reach_the_row_of_the_exact_board() {
        let asked = record(&[(X32_FAST_CARTRIDGE_ROM_KEY, "on")], None);
        assert_eq!(asked, record(&[], None));
        let user = settings(&[(X32_FAST_CARTRIDGE_ROM_KEY, "on")]);
        start(&asked, &mars::cartridge(), &mars::firmware(), &user).unwrap();
    }

    #[test]
    fn another_boot_rom_of_the_adapter_or_another_cartridge_is_named() {
        type Change = fn(&mut S32xFirmware);

        let row = record(&[], None);
        let cartridge = mars::cartridge();
        // The last bytes are not executed.
        let changes: [(&str, Change); 3] = [
            (VECTORS, |bios| bios.overlay[0xff] ^= 1),
            (MASTER, |bios| bios.master[2047] ^= 1),
            (SLAVE, |bios| bios.slave[1023] ^= 1),
        ];
        for (role, change) in changes {
            let mut other = mars::firmware();
            change(&mut other);
            let mismatch = refused(&row, &cartridge, &other);
            assert_eq!(mismatch, Mismatch::Firmware(role.into()));
        }

        let mut other = cartridge;
        other.extend([0; 2]);
        let mismatch = refused(&row, &other, &mars::firmware());
        assert_eq!(mismatch, Mismatch::Medium(CARTRIDGE.into()));
    }

    #[test]
    fn another_profile_epoch_or_setting_is_named() {
        let refused = |row: &SeatManifest| refused(row, &mars::cartridge(), &mars::firmware());

        let mut row = record(&[], None);
        row.law.profile = "32x-play".into();
        assert_eq!(refused(&row), Mismatch::Profile("32x-play".into()));

        let mut row = record(&[], None);
        row.law.epoch += 1;
        assert_eq!(refused(&row), Mismatch::Epoch(row.law.epoch));

        let mut row = record(&[], None);
        let entry = row.entries.iter_mut().find(|entry| entry_binds(entry));
        entry.unwrap().id = "of_another_build".into();
        assert_eq!(refused(&row), Mismatch::Entry("of_another_build".into()));
    }

    #[test]
    fn a_row_of_another_shape_is_refused() {
        let damages: [fn(&mut SeatManifest); 4] = [
            |row| row.consoles.clear(),
            |row| row.consoles[0].media.clear(),
            |row| row.consoles[0].media[0].role = "disc".into(),
            |row| row.consoles[0].durable[0].role = "other".into(),
        ];
        let bios = mars::firmware();
        for damage in damages {
            let mut row = record(&[], None);
            damage(&mut row);
            assert!(matches!(
                start(&row, &mars::cartridge(), &bios, &settings(&[])),
                Err(ReplayLaunchError::Unsupported)
            ));
        }
        assert!(matches!(
            start(&record(&[], None), &[], &bios, &settings(&[])),
            Err(ReplayLaunchError::MissingMedia(CARTRIDGE))
        ));
    }

    /// The Fast board, and the serial board that this module cannot build.
    #[test]
    fn a_console_without_the_peer_contract_has_no_row() {
        let mut fast = load::<false>(&[], None);
        assert!(movie::seat_manifest(&mut fast, "32x", &[]).is_none());

        let mut strict = settings(&[("md_strict_video", "on")])
            .load_s32x(
                &mars::cartridge(),
                Format::Auto,
                Box::default(),
                mars::firmware(),
                NonZeroU64::MIN,
                None,
            )
            .unwrap();
        assert!(movie::seat_manifest(&mut strict, "32x", &[]).is_none());
    }
}
