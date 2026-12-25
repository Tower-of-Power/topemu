// SPDX-License-Identifier: MPL-2.0
//! An Atari 2600 built from the manifest of a movie (ADR-0042 §2.4, "The
//! manifest is also the recipe").
//!
//! | Part | Content |
//! | --- | --- |
//! | `media` | `"cartridge"`, or `"tape"` for a Supercharger cassette, by SHA-256 |
//! | `firmware` | `"bios"` for a Supercharger BIOS, by SHA-256; empty otherwise |
//! | `durable` | `"eeprom"` when a non-pristine `SaveKey`/`AtariVox` image was supplied |
//! | `boot` | `standard`, `scheme`, `seed`, `boot_banks`, `game`, `revision`, `switches`, `controllers`, `eeprom_slot`, `fast_tape_load`, `elf_fast`; `tape_kind` for a Supercharger; `forced_standard` and `patched_rom` when set |
//!
//! Presentation settings (`catalogue_window`, `layout`, `palette`, `crop`,
//! `phosphor`, `aspect`) come from the caller and never bind a replay.
use std::{fmt, num::NonZeroU64};

use sha2::{Digest as _, Sha256};
use top_core::a2600::{
    BootBanks, Config, Controller, PowerOnError, Revision, Scheme, TapeMedia, VideoStandard,
};
use top_session::{A2600_FRAME_CUT, A2600Session, A2600Settings};
use top_workbench::{
    BenchMovie, Console, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw, SeatManifest,
};

use crate::movie::{self, BadManifest, Mismatch};

/// Names in the manifest of an Atari 2600. They are part of the movie format.
pub const CARTRIDGE: &str = "cartridge";
pub const TAPE: &str = "tape";
pub const BIOS: &str = "bios";
pub const EEPROM: &str = "eeprom";

pub const STANDARD: &str = "standard";
pub const SCHEME: &str = "scheme";
pub const SEED: &str = "seed";
pub const BOOT_BANKS: &str = "boot_banks";
pub const GAME: &str = "game";
pub const REVISION: &str = "revision";
pub const SWITCHES: &str = "switches";
pub const CONTROLLERS: &str = "controllers";
pub const EEPROM_SLOT: &str = "eeprom_slot";
pub const FAST_TAPE_LOAD: &str = "fast_tape_load";
pub const ELF_FAST: &str = "elf_fast";
pub const TAPE_KIND: &str = "tape_kind";
pub const FORCED_STANDARD: &str = "forced_standard";
pub const PATCHED_ROM: &str = "patched_rom";

/// The files the host found for a movie.
#[derive(Clone, Copy)]
pub enum A2600Media<'a> {
    /// A cartridge image (already patched if the movie ran with ROM patches).
    Cartridge(&'a [u8]),
    /// A Supercharger cassette and its BIOS firmware.
    Supercharger { tape: &'a TapeMedia, bios: &'a [u8] },
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe one Atari 2600 with matching media.
    Unsupported,
    Start(PowerOnError),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The console was built and is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie is not of a single Atari 2600"),
            Self::Start(error) => write!(f, "the movie's console does not start: {error}"),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

pub(crate) fn replay_law(session: &A2600Session) -> ReplayLaw {
    ReplayLaw {
        core: "a2600".into(),
        profile: "exact".into(),
        epoch: session.behaviour_epoch(),
        schema: session.schema_digest(),
        field_cut: A2600_FRAME_CUT,
    }
}

pub(crate) fn console(session: &A2600Session) -> Console {
    let settings = session.settings();
    let config = settings.config;
    let (role, medium) = session.medium_identity();
    let firmware = session
        .firmware_identity()
        .map(|bios| Medium {
            role: BIOS.into(),
            scheme: DigestScheme::Sha256,
            digest: bios.sha256,
            size: bios.bytes,
        })
        .into_iter()
        .collect();
    let durable = session
        .initial_eeprom()
        .map(|bytes| DurableImage {
            role: EEPROM.into(),
            sha256: Sha256::digest(bytes).into(),
            bytes: bytes.to_vec(),
        })
        .into_iter()
        .collect();
    let mut boot = vec![
        (STANDARD.into(), vec![encode_standard(config.standard)]),
        (SCHEME.into(), config.scheme.id().as_bytes().to_vec()),
        (SEED.into(), config.seed.to_be_bytes().to_vec()),
        (BOOT_BANKS.into(), vec![config.boot_banks as u8]),
        (GAME.into(), vec![config.game]),
        (REVISION.into(), encode_revision(config.revision)),
        (
            SWITCHES.into(),
            vec![
                u8::from(config.colour),
                u8::from(config.left_difficulty_a),
                u8::from(config.right_difficulty_a),
            ],
        ),
        (
            CONTROLLERS.into(),
            config.controllers.map(Controller::code).to_vec(),
        ),
        (EEPROM_SLOT.into(), vec![u8::from(config.eeprom_slot)]),
        (FAST_TAPE_LOAD.into(), vec![u8::from(config.fast_tape_load)]),
        (ELF_FAST.into(), vec![u8::from(config.elf_fast)]),
    ];
    if let Some(kind) = session.tape_kind() {
        boot.push((TAPE_KIND.into(), vec![kind]));
    }
    if settings.forced_standard {
        boot.push((FORCED_STANDARD.into(), vec![1]));
    }
    if settings.patched_rom {
        boot.push((PATCHED_ROM.into(), vec![1]));
    }
    Console {
        name: "a2600".into(),
        media: vec![Medium {
            role: role.into(),
            scheme: DigestScheme::Sha256,
            digest: medium.sha256,
            size: medium.bytes,
        }],
        firmware,
        durable,
        boot,
        ports: Vec::new(),
    }
}

/// Power on the console that `movie` was made on, once its manifest agrees
/// with itself. See [`from_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_manifest`] refuses.
pub fn from_movie(
    movie: &BenchMovie,
    media: A2600Media<'_>,
    user: &A2600Settings,
) -> Result<A2600Session, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    from_manifest(row, media, user)
}

/// Power on the console that `row` describes. Everything that binds comes from
/// the movie; `user` gives the presentation and is not changed.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, mismatched media kinds, content that fails
/// to power on, and a console that is not the movie's in the end, naming the
/// first difference.
pub fn from_manifest(
    row: &SeatManifest,
    media: A2600Media<'_>,
    user: &A2600Settings,
) -> Result<A2600Session, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let config = decode_config(&console.boot).ok_or(ReplayLaunchError::Unsupported)?;
    let forced_standard = decode_flag(boot_value(&console.boot, FORCED_STANDARD))
        .ok_or(ReplayLaunchError::Unsupported)?;
    let patched_rom = decode_flag(boot_value(&console.boot, PATCHED_ROM))
        .ok_or(ReplayLaunchError::Unsupported)?;
    let mut settings = *user;
    settings.config = config;
    settings.forced_standard = forced_standard;
    settings.patched_rom = patched_rom;

    let mut session = match (&console.media[..], &console.firmware[..], media) {
        ([medium], [], A2600Media::Cartridge(rom)) if medium.role == CARTRIDGE => {
            let eeprom = match &console.durable[..] {
                [] => None,
                [image] if image.role == EEPROM => Some(image.bytes.clone().into_boxed_slice()),
                _ => return Err(ReplayLaunchError::Unsupported),
            };
            A2600Session::new(settings, rom.into(), eeprom, NonZeroU64::MIN)
                .map_err(ReplayLaunchError::Start)?
        }
        ([medium], [bios_row], A2600Media::Supercharger { tape, bios })
            if medium.role == TAPE && bios_row.role == BIOS && console.durable.is_empty() =>
        {
            if !matches!(boot_value(&console.boot, TAPE_KIND), Some([_])) {
                return Err(ReplayLaunchError::Unsupported);
            }
            A2600Session::new_supercharger(settings, tape, bios.into(), NonZeroU64::MIN)
                .map_err(ReplayLaunchError::Start)?
        }
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let live = movie::seat_manifest(&mut session, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)?;
    Ok(session)
}

fn boot_value<'a>(boot: &'a [(String, Vec<u8>)], key: &str) -> Option<&'a [u8]> {
    boot.iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_slice())
}

fn decode_config(boot: &[(String, Vec<u8>)]) -> Option<Config> {
    let get = |key: &str| boot_value(boot, key);
    let standard = decode_standard(get(STANDARD)?)?;
    let scheme = std::str::from_utf8(get(SCHEME)?)
        .ok()
        .and_then(Scheme::from_id)?;
    let seed = u64::from_be_bytes(get(SEED)?.try_into().ok()?);
    let boot_banks = match get(BOOT_BANKS)? {
        [0] => BootBanks::Documented,
        [1] => BootBanks::Seeded,
        _ => return None,
    };
    let &[game] = get(GAME)? else {
        return None;
    };
    let revision = decode_revision(get(REVISION)?)?;
    let &[colour, left_diff, right_diff] = get(SWITCHES)? else {
        return None;
    };
    let &[left_code, right_code] = get(CONTROLLERS)? else {
        return None;
    };
    let controllers = [
        Controller::from_code(left_code)?,
        Controller::from_code(right_code)?,
    ];
    Some(Config {
        standard,
        scheme,
        seed,
        boot_banks,
        game,
        revision,
        colour: decode_bool(colour)?,
        left_difficulty_a: decode_bool(left_diff)?,
        right_difficulty_a: decode_bool(right_diff)?,
        controllers,
        eeprom_slot: decode_req_bool(get(EEPROM_SLOT)?)?,
        fast_tape_load: decode_req_bool(get(FAST_TAPE_LOAD)?)?,
        elf_fast: decode_req_bool(get(ELF_FAST)?)?,
    })
}

const fn encode_standard(standard: VideoStandard) -> u8 {
    match standard {
        VideoStandard::Ntsc => 0,
        VideoStandard::Pal => 1,
        VideoStandard::Secam => 2,
        VideoStandard::PalM => 3,
    }
}

const fn decode_standard(bytes: &[u8]) -> Option<VideoStandard> {
    match bytes {
        [0] => Some(VideoStandard::Ntsc),
        [1] => Some(VideoStandard::Pal),
        [2] => Some(VideoStandard::Secam),
        [3] => Some(VideoStandard::PalM),
        _ => None,
    }
}

const fn decode_bool(byte: u8) -> Option<bool> {
    match byte {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

const fn decode_req_bool(bytes: &[u8]) -> Option<bool> {
    match bytes {
        [byte] => decode_bool(*byte),
        _ => None,
    }
}

const fn decode_flag(bytes: Option<&[u8]>) -> Option<bool> {
    match bytes {
        None => Some(false),
        Some([1]) => Some(true),
        Some(_) => None,
    }
}

fn encode_revision(revision: Revision) -> Vec<u8> {
    vec![
        u8::from(revision.inverted[0]),
        u8::from(revision.inverted[1]),
        u8::from(revision.inverted[2]),
        u8::from(revision.late_reset[0]),
        u8::from(revision.late_reset[1]),
        u8::from(revision.late_reset[2]),
        u8::from(revision.short_late_motion),
        u8::from(revision.slow_pf),
        u8::from(revision.slow_colupf),
        u8::from(revision.slow_colubk),
        u8::from(revision.early_score),
        u8::from(revision.slow_capture),
    ]
}

fn decode_revision(bytes: &[u8]) -> Option<Revision> {
    let bytes: [u8; 12] = bytes.try_into().ok()?;
    Some(Revision {
        inverted: [
            decode_bool(bytes[0])?,
            decode_bool(bytes[1])?,
            decode_bool(bytes[2])?,
        ],
        late_reset: [
            decode_bool(bytes[3])?,
            decode_bool(bytes[4])?,
            decode_bool(bytes[5])?,
        ],
        short_late_motion: decode_bool(bytes[6])?,
        slow_pf: decode_bool(bytes[7])?,
        slow_colupf: decode_bool(bytes[8])?,
        slow_colubk: decode_bool(bytes[9])?,
        early_score: decode_bool(bytes[10])?,
        slow_capture: decode_bool(bytes[11])?,
    })
}

#[cfg(test)]
mod tests {
    use top_core::a2600::EEPROM_LEN;
    use top_session::Aspect;

    use super::*;

    fn rom() -> Vec<u8> {
        let mut image = vec![0xea; 4096];
        image[0] = 0x02;
        image[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
        image
    }

    fn bios() -> Vec<u8> {
        let mut image = vec![0xea; 2048];
        image[0x7fc..0x7fe].copy_from_slice(&0xf800_u16.to_le_bytes());
        image
    }

    fn tape() -> TapeMedia {
        let program = top_core::a2600::cart::tape::test_program(
            0,
            0xf100,
            0x09,
            0x06,
            &[0xa9, 0xa5, 0x85, 0x81, 0x4c, 0x04, 0xf1],
        );
        TapeMedia::A26(program.into())
    }

    fn row(session: &mut A2600Session) -> SeatManifest {
        movie::seat_manifest(session, "a2600", &[]).unwrap()
    }

    fn refused(row: &SeatManifest, media: A2600Media<'_>) -> Mismatch {
        match from_manifest(row, media, &A2600Settings::new(Config::default())) {
            Err(ReplayLaunchError::Mismatch(mismatch)) => mismatch,
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("another console was accepted"),
        }
    }

    #[test]
    fn the_row_builds_a_cartridge_console_and_keeps_the_users_presentation() {
        let config = Config {
            standard: VideoStandard::Pal,
            scheme: Scheme::Rom4K,
            seed: 0x0123_4567_89ab_cdef,
            boot_banks: BootBanks::Seeded,
            revision: Revision {
                inverted: [true, false, true],
                slow_pf: true,
                ..Revision::default()
            },
            colour: false,
            left_difficulty_a: false,
            right_difficulty_a: true,
            controllers: [Controller::Paddles, Controller::SaveKey],
            eeprom_slot: true,
            ..Config::default()
        };
        let mut settings = A2600Settings::new(config);
        settings.forced_standard = true;
        let mut eeprom = vec![0xff; EEPROM_LEN];
        eeprom[0] = 0x42;
        let image = rom();
        let mut recorded = A2600Session::new(
            settings,
            image.clone().into_boxed_slice(),
            Some(eeprom.clone().into_boxed_slice()),
            NonZeroU64::MIN,
        )
        .unwrap();
        let manifest = row(&mut recorded);
        assert_eq!(manifest.consoles[0].media[0].role, CARTRIDGE);
        assert!(manifest.consoles[0].firmware.is_empty());
        assert_eq!(manifest.consoles[0].durable[0].role, EEPROM);

        let mut user = A2600Settings::new(Config::default());
        user.aspect = Aspect::Square;
        let rebuilt = from_manifest(&manifest, A2600Media::Cartridge(&image), &user).unwrap();
        assert_eq!(rebuilt.settings().config, config);
        assert!(rebuilt.settings().forced_standard);
        assert_eq!(rebuilt.settings().aspect, Aspect::Square);
        assert_eq!(rebuilt.initial_eeprom(), Some(eeprom.as_slice()));
    }

    #[test]
    fn a_pristine_eeprom_leaves_durable_empty() {
        let config = Config {
            eeprom_slot: true,
            ..Config::default()
        };
        let image = rom();
        let mut session = A2600Session::new(
            A2600Settings::new(config),
            image.clone().into_boxed_slice(),
            Some(vec![0xff; EEPROM_LEN].into_boxed_slice()),
            NonZeroU64::MIN,
        )
        .unwrap();
        let manifest = row(&mut session);
        assert!(manifest.consoles[0].durable.is_empty());
        let rebuilt = from_manifest(
            &manifest,
            A2600Media::Cartridge(&image),
            &A2600Settings::new(Config::default()),
        )
        .unwrap();
        assert!(rebuilt.initial_eeprom().is_none());
    }

    #[test]
    fn the_row_builds_a_supercharger_console_and_names_mismatches() {
        let config = Config {
            scheme: Scheme::Ar,
            fast_tape_load: true,
            ..Config::default()
        };
        let cassette = tape();
        let firmware = bios();
        let mut session = A2600Session::new_supercharger(
            A2600Settings::new(config),
            &cassette,
            firmware.clone().into_boxed_slice(),
            NonZeroU64::MIN,
        )
        .unwrap();
        let manifest = row(&mut session);
        assert_eq!(manifest.consoles[0].media[0].role, TAPE);
        assert_eq!(manifest.consoles[0].firmware[0].role, BIOS);
        let rebuilt = from_manifest(
            &manifest,
            A2600Media::Supercharger {
                tape: &cassette,
                bios: &firmware,
            },
            &A2600Settings::new(Config::default()),
        )
        .unwrap();
        assert_eq!(rebuilt.settings().config, config);

        let mut wrong_bios = firmware;
        wrong_bios[0] = 0x00;
        assert_eq!(
            refused(
                &manifest,
                A2600Media::Supercharger {
                    tape: &cassette,
                    bios: &wrong_bios,
                },
            ),
            Mismatch::Firmware(BIOS.into())
        );
    }

    #[test]
    fn a_row_that_is_not_this_console_is_named() {
        let image = rom();
        let mut session = A2600Session::new(
            A2600Settings::new(Config::default()),
            image.clone().into_boxed_slice(),
            None,
            NonZeroU64::MIN,
        )
        .unwrap();
        let stock = row(&mut session);

        let mut other_rom = image.clone();
        other_rom[10] ^= 1;
        assert_eq!(
            refused(&stock, A2600Media::Cartridge(&other_rom)),
            Mismatch::Medium(CARTRIDGE.into())
        );

        let mut other_epoch = stock.clone();
        other_epoch.law.epoch += 1;
        assert_eq!(
            refused(&other_epoch, A2600Media::Cartridge(&image)),
            Mismatch::Epoch(other_epoch.law.epoch)
        );

        let mut damaged = stock;
        damaged.consoles[0].boot.clear();
        assert!(matches!(
            from_manifest(
                &damaged,
                A2600Media::Cartridge(&image),
                &A2600Settings::new(Config::default()),
            ),
            Err(ReplayLaunchError::Unsupported)
        ));
    }
}
