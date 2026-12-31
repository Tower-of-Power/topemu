// SPDX-License-Identifier: MPL-2.0
//! A Mega Drive built from the manifest of a movie (ADR-0042 §2.4, "The
//! manifest is also the recipe").
//!
//! The session keeps its save memory to itself: start its runtime without a
//! save path, and nothing is written to the user's files.
use std::{fmt, num::NonZeroU64};

use sha2::{Digest as _, Sha256};
use top_core::{
    Board, CdRegion, MdMediumRole, PbcHost, PbcLoadError, PbcMedia,
    cartridge::{Format, Image, LockOnMedia, sms},
};
use top_host_api::{EnhancementClass, OptionSet, entry_binds};
use top_session::{
    DebugSession, MdComposition, MdLoadError, MdSettings, PbcLaunch, XbandSaveImages,
};
use top_workbench::{
    BenchMovie, Console, DigestScheme, DurableImage, Manifest, Medium, SeatManifest,
};

use crate::movie::{self, BadManifest, Mismatch};

/// Names in the manifest of a Mega Drive. They are part of the movie format.
pub const CARTRIDGE: &str = "cartridge";
pub const FITTED_CARTRIDGE: &str = "fitted_cartridge";
pub const CARD: &str = "card";
pub const TMSS: &str = "tmss";
pub const SVP: &str = "svp";
pub const SAVE: &str = "save";
pub const FITTED_SAVE: &str = "fitted_save";
/// The boot value that holds the key of the chosen cartridge board.
pub const BOARD: &str = "cartridge_board";
/// The boot value that names a non-single composition (`pbc`, `xband`, `lock_on`).
pub const COMPOSITION: &str = "composition";
/// The boot value that holds the two-byte SMS cartridge board identity on PBC.
pub const PBC_BOARD: &str = "pbc_board";
/// The boot value that holds the console board straps.
pub const STRAPS: &str = "straps";

pub const COMPOSITION_PBC: &[u8] = b"pbc";
pub const COMPOSITION_XBAND: &[u8] = b"xband";
pub const COMPOSITION_LOCK_ON: &[u8] = b"lock_on";

/// The files the host found for a movie. An image that the movie does not
/// name is not used.
#[derive(Clone, Copy, Default)]
pub struct MdMedia<'a> {
    /// The console-slot cartridge file (single MD cartridge, XBAND modem,
    /// lock-on unit, or Power Base Converter SMS cartridge).
    pub cartridge: &'a [u8],
    /// The cartridge fitted to the pass-through edge (XBAND game or lock-on
    /// top cartridge).
    pub fitted_cartridge: &'a [u8],
    /// The Sega Card image for the Power Base Converter card slot.
    pub card: &'a [u8],
    /// The user's TMSS firmware. Without it, or with one that is not the
    /// movie's, the built-in open firmware is tried.
    pub tmss: &'a [u8],
    pub svp: &'a [u8],
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe one supported Mega Drive console.
    Unsupported,
    /// A medium role required by the manifest was not supplied.
    MissingMedia(&'static str),
    Load(MdLoadError),
    Pbc(PbcLoadError),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The machine was built and is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie is not of a supported Mega Drive console"),
            Self::MissingMedia(role) => write!(f, "the movie requires a {role} image"),
            Self::Load(error) => write!(f, "the movie's cartridge does not start: {error:?}"),
            Self::Pbc(error) => write!(f, "the movie's converter does not start: {error}"),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

/// The boot value `straps` of a Mega Drive, which the options leave open when
/// the region is automatic. The board version, then one byte per flag in
/// the order written here. A refresh is 0, or 1 and its period and phase
/// (big-endian) and its wait.
pub(crate) fn straps(board: Board) -> Vec<u8> {
    let Board {
        overseas,
        pal,
        version,
        tmss,
        boot_tmss,
        tas_work_ram_write,
        external_refresh,
        work_refresh,
        reverse_priority,
    } = board;
    let mut out = vec![version];
    out.extend(
        [
            overseas,
            pal,
            tmss,
            boot_tmss,
            tas_work_ram_write,
            reverse_priority,
        ]
        .map(u8::from),
    );
    for refresh in [external_refresh, work_refresh] {
        out.push(u8::from(refresh.is_some()));
        if let Some(refresh) = refresh {
            out.extend(refresh.period.to_be_bytes());
            out.extend(refresh.phase.to_be_bytes());
            out.push(refresh.wait);
        }
    }
    out
}

/// Emit the manifest console row for a Mega Drive session, or `None` when this
/// session cannot record a movie that [`from_manifest`] can replay.
pub(crate) fn console(session: &DebugSession) -> Option<Console> {
    let (composition, mounted) = session.movie_media()?;
    let mut media = Vec::new();
    let mut firmware = Vec::new();
    for entry in mounted {
        let row = |role: &str| Medium {
            role: role.into(),
            scheme: DigestScheme::Sha256,
            digest: entry.sha256,
            size: entry.len,
        };
        match entry.role {
            MdMediumRole::Cartridge => media.push(row(CARTRIDGE)),
            MdMediumRole::FittedCartridge => media.push(row(FITTED_CARTRIDGE)),
            MdMediumRole::Card => media.push(row(CARD)),
            MdMediumRole::Tmss => firmware.push(row(TMSS)),
            MdMediumRole::Svp => firmware.push(row(SVP)),
        }
    }
    let mut durable = Vec::new();
    let save = session.persisted_save();
    if !save.is_empty() {
        durable.push(DurableImage {
            role: SAVE.into(),
            sha256: Sha256::digest(save).into(),
            bytes: save.to_vec(),
        });
    }
    if let Some(fitted_save) = session
        .persisted_xband_game_save()
        .filter(|bytes| !bytes.is_empty())
    {
        durable.push(DurableImage {
            role: FITTED_SAVE.into(),
            sha256: Sha256::digest(fitted_save).into(),
            bytes: fitted_save.to_vec(),
        });
    }
    let mut boot = match composition {
        MdComposition::Cartridge => vec![(
            BOARD.into(),
            session.settings().cartridge_board().key.into(),
        )],
        MdComposition::Xband => vec![(COMPOSITION.into(), COMPOSITION_XBAND.to_vec())],
        MdComposition::LockOn => vec![(COMPOSITION.into(), COMPOSITION_LOCK_ON.to_vec())],
        MdComposition::Pbc(board) => vec![
            (COMPOSITION.into(), COMPOSITION_PBC.to_vec()),
            (PBC_BOARD.into(), board.identity_bytes().to_vec()),
        ],
    };
    boot.push((STRAPS.into(), straps(session.board_straps())));
    Some(Console {
        name: "md".into(),
        media,
        firmware,
        durable,
        boot,
        ports: Vec::new(),
    })
}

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
/// Refuses a row of another shape, a missing media role, content that the
/// loader refuses, and a machine that is not the movie's in the end, naming
/// the first difference.
pub fn from_manifest(
    row: &SeatManifest,
    media: MdMedia<'_>,
    user: &MdSettings,
) -> Result<DebugSession, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let mut session = match boot_value(&console.boot, COMPOSITION) {
        None => launch_single(row, console, media, user)?,
        Some(COMPOSITION_XBAND) => {
            launch_pass_through(row, console, media, user, MdComposition::Xband)?
        }
        Some(COMPOSITION_LOCK_ON) => {
            launch_pass_through(row, console, media, user, MdComposition::LockOn)?
        }
        Some(COMPOSITION_PBC) => launch_pbc(row, console, media, user)?,
        Some(_) => return Err(ReplayLaunchError::Unsupported),
    };
    let live = movie::seat_manifest(&mut session, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)?;
    Ok(session)
}

fn launch_single(
    row: &SeatManifest,
    console: &Console,
    media: MdMedia<'_>,
    user: &MdSettings,
) -> Result<DebugSession, ReplayLaunchError> {
    match &console.media[..] {
        [medium] if medium.role == CARTRIDGE => {}
        [] => return Err(ReplayLaunchError::MissingMedia(CARTRIDGE)),
        _ => return Err(ReplayLaunchError::Unsupported),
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
    settings
        .load_with_save(
            media.cartridge,
            Format::Auto,
            named(console, TMSS, media.tmss).into(),
            named(console, SVP, media.svp),
            NonZeroU64::MIN,
            save,
        )
        .map_err(ReplayLaunchError::Load)
}

fn launch_pass_through(
    row: &SeatManifest,
    console: &Console,
    media: MdMedia<'_>,
    user: &MdSettings,
    composition: MdComposition,
) -> Result<DebugSession, ReplayLaunchError> {
    let image = |role, bytes: &[u8]| {
        if bytes.is_empty() {
            return Err(ReplayLaunchError::MissingMedia(role));
        }
        Image::load(bytes, Format::Auto)
            .map_err(|error| ReplayLaunchError::Load(MdLoadError::Image(error)))
    };
    let Some((base, rest)) = console.media.split_first() else {
        return Err(ReplayLaunchError::MissingMedia(CARTRIDGE));
    };
    if base.role != CARTRIDGE {
        return Err(ReplayLaunchError::Unsupported);
    }
    let cartridge = image(CARTRIDGE, media.cartridge)?;
    let fitted = match rest {
        [] => None,
        [top] if top.role == FITTED_CARTRIDGE => {
            Some(image(FITTED_CARTRIDGE, media.fitted_cartridge)?)
        }
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let mut settings = user.clone();
    if composition == MdComposition::Xband {
        // This option only exists while configuring an XBAND pair.
        settings.add_xband_hack();
    }
    // With automatic region, neither cartridge header alone necessarily
    // describes the original console. Use the recorded export and PAL straps.
    let region = match boot_value(&console.boot, STRAPS) {
        Some([_, _, 1, ..]) => CdRegion::Europe,
        Some([_, 0, 0, ..]) => CdRegion::Japan,
        Some([_, 1, 0, ..]) => CdRegion::Usa,
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    settings.detect_region(Some(region));
    for entry in row.entries.iter().filter(|entry| entry_binds(entry)) {
        let _ = settings.select(&entry.id, &entry.value);
    }
    let tmss = named(console, TMSS, media.tmss).into();
    let (game, remaining) = match console.durable.as_slice() {
        [rest @ .., save] if fitted.is_some() && save.role == FITTED_SAVE => {
            (Some(save.bytes.as_slice()), rest)
        }
        images => (None, images),
    };
    match (composition, remaining) {
        (MdComposition::Xband, [save]) if save.role == SAVE => settings.load_xband(
            cartridge,
            fitted.ok_or(ReplayLaunchError::MissingMedia(FITTED_CARTRIDGE))?,
            tmss,
            NonZeroU64::MIN,
            XbandSaveImages {
                modem: Some(&save.bytes),
                game,
            },
        ),
        (MdComposition::LockOn, []) => {
            let unit = LockOnMedia::new(cartridge, None)
                .map_err(|error| ReplayLaunchError::Load(MdLoadError::Cartridge(error)))?;
            settings.load_lock_on(unit, fitted, tmss, NonZeroU64::MIN, game)
        }
        _ => return Err(ReplayLaunchError::Unsupported),
    }
    .map_err(ReplayLaunchError::Load)
}

fn launch_pbc(
    row: &SeatManifest,
    console: &Console,
    media: MdMedia<'_>,
    user: &MdSettings,
) -> Result<DebugSession, ReplayLaunchError> {
    let pbc_board = boot_value(&console.boot, PBC_BOARD)
        .and_then(|bytes| <[u8; 2]>::try_from(bytes).ok())
        .and_then(sms::Board::from_identity_bytes)
        .ok_or(ReplayLaunchError::Unsupported)?;
    let (host, pal) = boot_value(&console.boot, STRAPS)
        .and_then(pbc_host_and_pal)
        .ok_or(ReplayLaunchError::Unsupported)?;
    let pbc_media = match &console.media[..] {
        [medium] if medium.role == CARTRIDGE => {
            if media.cartridge.is_empty() {
                return Err(ReplayLaunchError::MissingMedia(CARTRIDGE));
            }
            PbcMedia::cartridge(media.cartridge.to_vec().into_boxed_slice(), pbc_board)
        }
        [medium] if medium.role == CARD => {
            if media.card.is_empty() {
                return Err(ReplayLaunchError::MissingMedia(CARD));
            }
            PbcMedia::card(media.card.to_vec().into_boxed_slice())
        }
        [] => return Err(ReplayLaunchError::MissingMedia(CARTRIDGE)),
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let save = match &console.durable[..] {
        [] => None,
        [image] if image.role == SAVE => Some(image.bytes.as_slice()),
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let mut settings = MdSettings::for_pbc(host, pal);
    copy_presentation(user, &mut settings);
    for entry in row.entries.iter().filter(|entry| entry_binds(entry)) {
        let _ = settings.select(&entry.id, &entry.value);
    }
    let md_pad = settings.value(PbcLaunch::PAD) == Some("md3");
    let mut session = settings
        .load_pbc(host, md_pad, pbc_media, NonZeroU64::MIN)
        .map_err(ReplayLaunchError::Pbc)?;
    if let Some(save) = save {
        session
            .import_save(save)
            .map_err(|error| ReplayLaunchError::Load(error.into()))?;
    }
    Ok(session)
}

pub(super) fn boot_value<'a>(boot: &'a [(String, Vec<u8>)], key: &str) -> Option<&'a [u8]> {
    boot.iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_slice())
}

fn pbc_host_and_pal(encoded: &[u8]) -> Option<(PbcHost, bool)> {
    for host in [PbcHost::Md1, PbcHost::Md2] {
        for pal in [false, true] {
            if encoded == straps(host.board(pal)) {
                return Some((host, pal));
            }
        }
    }
    None
}

fn copy_presentation(user: &MdSettings, settings: &mut MdSettings) {
    for def in user.schema() {
        if matches!(
            def.enhancement,
            Some(EnhancementClass::FinalPresentation | EnhancementClass::InformedPresentation)
        ) && let Some(value) = user.value(&def.key)
        {
            let _ = settings.select(&def.key, value);
        }
    }
}

/// `image` if it is the firmware that the console names under `role`.
pub(super) fn named<'a>(console: &Console, role: &str, image: &'a [u8]) -> &'a [u8] {
    let digest: [u8; 32] = Sha256::digest(image).into();
    let wanted = console
        .firmware
        .iter()
        .any(|medium| medium.role == role && medium.digest == digest);
    if wanted { image } else { &[] }
}

#[cfg(test)]
mod tests {
    use top_core::{Board, MdOptions, cartridge::Mapper, cartridge_ticks_per_ms};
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
            ..MdMedia::default()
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

    #[test]
    fn pbc_cartridge_and_card_rebuild_from_manifest_and_name_missing_roles() {
        let sms_rom = vec![0x76; 0x400];
        let sms_pcb = sms::Board::sega(sms::SegaWiring::Pages3, Some(sms::SramSize::KiB8));

        for (host, pal, md_pad) in [
            (PbcHost::Md1, false, false),
            (PbcHost::Md1, true, true),
            (PbcHost::Md2, false, true),
            (PbcHost::Md2, true, false),
        ] {
            let mut cartridge_session = MdSettings::for_pbc(host, pal)
                .load_pbc(
                    host,
                    md_pad,
                    PbcMedia::cartridge(sms_rom.clone().into_boxed_slice(), sms_pcb),
                    NonZeroU64::MIN,
                )
                .unwrap();
            let mut save = cartridge_session.persisted_save().to_vec();
            assert_eq!(save.len(), sms::SramSize::KiB8.bytes());
            save[0] = 0x5a;
            cartridge_session.import_save(&save).unwrap();
            let row = movie::seat_manifest(&mut cartridge_session, "md", &[]).unwrap();
            assert_eq!(row.consoles[0].media.len(), 1);
            assert_eq!(row.consoles[0].media[0].role, CARTRIDGE);
            assert_eq!(row.consoles[0].durable.len(), 1);
            assert_eq!(row.consoles[0].durable[0].role, SAVE);

            let user = settings(&[(MD_REGION_KEY, "japan")]);
            let rebuilt = from_manifest(
                &row,
                MdMedia {
                    cartridge: &sms_rom,
                    ..MdMedia::default()
                },
                &user,
            )
            .unwrap();
            assert!(rebuilt.is_pbc());
            assert_eq!(rebuilt.is_pal(), pal);
            assert_eq!(rebuilt.pbc_uses_md_pad(), md_pad);
            assert_eq!(rebuilt.persisted_save(), save);
            assert_eq!(rebuilt.pbc_board(), Some(sms_pcb));

            let missing = from_manifest(&row, MdMedia::default(), &user)
                .err()
                .unwrap();
            assert!(matches!(
                missing,
                ReplayLaunchError::MissingMedia(CARTRIDGE)
            ));
            assert!(missing.to_string().contains(CARTRIDGE));

            let mut other_rom = sms_rom.clone();
            other_rom[0x10] ^= 0xff;
            let mismatch = from_manifest(
                &row,
                MdMedia {
                    cartridge: &other_rom,
                    ..MdMedia::default()
                },
                &user,
            )
            .err()
            .unwrap();
            assert!(matches!(
                mismatch,
                ReplayLaunchError::Mismatch(Mismatch::Medium(ref role)) if role == CARTRIDGE
            ));

            let mut sega_card_session = MdSettings::for_pbc(host, pal)
                .load_pbc(
                    host,
                    md_pad,
                    PbcMedia::card(sms_rom.clone().into_boxed_slice()),
                    NonZeroU64::MIN,
                )
                .unwrap();
            let card_row = movie::seat_manifest(&mut sega_card_session, "md", &[]).unwrap();
            assert_eq!(card_row.consoles[0].media.len(), 1);
            assert_eq!(card_row.consoles[0].media[0].role, CARD);
            assert!(card_row.consoles[0].durable.is_empty());

            let rebuilt_card = from_manifest(
                &card_row,
                MdMedia {
                    card: &sms_rom,
                    ..MdMedia::default()
                },
                &user,
            )
            .unwrap();
            assert!(rebuilt_card.is_pbc());
            assert_eq!(rebuilt_card.is_pal(), pal);
            assert_eq!(rebuilt_card.pbc_uses_md_pad(), md_pad);
            assert!(rebuilt_card.persisted_save().is_empty());

            let missing_card = from_manifest(&card_row, MdMedia::default(), &user)
                .err()
                .unwrap();
            assert!(matches!(
                missing_card,
                ReplayLaunchError::MissingMedia(CARD)
            ));
            assert!(missing_card.to_string().contains(CARD));
        }
    }

    #[test]
    fn refusal_guards_hold_for_flash_meganet_and_everdrive() {
        let mut flash_rom = cartridge();
        flash_rom[0x1b0..0x1b4].copy_from_slice(b"FL\0\x20");
        flash_rom[0x1b4..0x1b8].copy_from_slice(&0x3e_0000_u32.to_be_bytes());
        flash_rom[0x1b8..0x1bc].copy_from_slice(&0x3f_ffff_u32.to_be_bytes());
        let mut flash_settings = settings(&[]);
        assert!(flash_settings.set_cartridge_board("flash-header"));
        let mut flash_session = flash_settings
            .load(&flash_rom, Format::Raw, Box::new([]), &[], NonZeroU64::MIN)
            .unwrap();
        assert!(movie::seat_manifest(&mut flash_session, "md", &[]).is_none());

        for mapper in [Mapper::MegaNet, Mapper::EverDriveX] {
            let board = top_core::cartridge::Board {
                mapper,
                ..top_core::cartridge::Board::linear(cartridge_ticks_per_ms(false))
            };
            let custom = MdSettings::new(
                Board::EARLY_NTSC,
                MdOptions {
                    cartridge_board: Some(board),
                    ..MdOptions::default()
                },
            );
            let mut session = custom
                .load(
                    &cartridge(),
                    Format::Raw,
                    Box::new([]),
                    &[],
                    NonZeroU64::MIN,
                )
                .unwrap();
            assert!(
                movie::seat_manifest(&mut session, "md", &[]).is_none(),
                "{mapper:?} must not emit a movie manifest"
            );
        }
    }
}
