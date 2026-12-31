// SPDX-License-Identifier: MPL-2.0
//! The row of a Neo Geo Pocket in the manifest of a movie, and the launch from
//! it (ADR-0042 §2.4, "The manifest is also the recipe").
//!
//! | Part | Content |
//! | --- | --- |
//! | `media` `cartridge` | the image as the console gets it (SHA-256) |
//! | `firmware` `bios` | the 64 KiB BIOS (SHA-256), the built-in HLE one included |
//! | `durable` `profile` | the battery RAM at the start: work RAM (12 KiB), then shared RAM (4 KiB). Left out for a virgin console |
//! | `durable` `flash` | the cartridge save at the start, as the difference to the image ([`Cartridge::save_patch`]). Left out for the pristine base |
//! | `boot` `model` | 1 byte: `0` Neo Geo Pocket, `1` Neo Geo Pocket Color |
//! | `boot` `hle_bios` | byte `1` when the HLE BIOS runs; left out otherwise |
//! | `boot` `ngp.rtc` | 16 bytes, [`Inputs::to_bytes`]: how the clock starts. The date is in it, so it does not enter the digest of the seat (ADR-0069 M2). It must agree with `clock.*` |
//! | `boot` `ngp.rtc_backup` | only with a `profile`, 18 bytes, [`Backup::to_bytes`]: the clock that the battery kept |
//! | `boot` `clock.*` | [`ClockStart::to_boot`] pairs of the start of the clock (ADR-0069 M1) |
//! | `entries` | cheats, and what makes a session leave the stock machine |
//!
//! The save store of the player has more than this: revisions, anchors and the
//! images of other cartridges. They decide what a launch loads and the machine
//! never sees them, so a movie has only what the launch took from the store.
//!
//! The HLE BIOS is part of the program, so only a movie of a stock BIOS needs a
//! file.
//!
//! A console without a cartridge, one whose flash chips were chosen by hand and
//! two linked consoles have no row here.

use std::{fmt, io, num::NonZeroU64};

use sha2::{Digest as _, Sha256};
use top_core::ngp::{BIOS_LEN, Backup, Cartridge, ConsoleProfile, Inputs, Model, Start};
use top_host_api::clock::ClockStart;
use top_session::{NgpBootError, NgpCold, NgpFirmwareClass, NgpSession, ngp_clock_inputs};
use top_workbench::{
    BenchMovie, Console as Row, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw,
    SeatManifest,
};

use crate::{
    movie::{self, BadManifest, Mismatch},
    ngp_desktop::{self, NgpDesktop},
};

/// Names in the manifest of a Neo Geo Pocket. They are part of the movie
/// format.
pub const CARTRIDGE: &str = "cartridge";
pub const BIOS: &str = "bios";
pub const PROFILE: &str = "profile";
pub const FLASH: &str = "flash";
pub const MODEL: &str = "model";
pub const HLE_BIOS: &str = "hle_bios";
/// Keys of the start (ADR-0069 M2), as their last part says.
pub const RTC: &str = "ngp.rtc";
pub const RTC_BACKUP: &str = "ngp.rtc_backup";

/// The images the host found for a movie.
#[derive(Clone)]
pub struct NgpMedia {
    pub image: Vec<u8>,
    /// The stock BIOS. A movie of the HLE one needs none.
    pub bios: Option<Box<[u8]>>,
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe a Neo Geo Pocket that can be started.
    Unsupported,
    /// The machine refused to power on.
    Boot(io::Error),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The machine was built and is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie is not of a single Neo Geo Pocket"),
            Self::Boot(error) => error.fmt(f),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

impl From<Mismatch> for ReplayLaunchError {
    fn from(mismatch: Mismatch) -> Self {
        Self::Mismatch(mismatch)
    }
}

pub(crate) fn replay_law(session: &NgpSession) -> ReplayLaw {
    let identity = session.replay_identity();
    ReplayLaw {
        core: "ngp".into(),
        profile: "exact".into(),
        epoch: identity.behaviour_epoch,
        schema: identity.schema,
        field_cut: 0,
    }
}

fn medium(role: &str, digest: [u8; 32], size: u64) -> Medium {
    Medium {
        role: role.into(),
        scheme: DigestScheme::Sha256,
        digest,
        size,
    }
}

/// The row of `session`. `None` for a machine that no launch from a movie
/// builds.
pub(crate) fn console(session: &NgpSession) -> Option<Row> {
    let cold = session.cold()?;
    let image = session.cartridge_identity()?;
    let plain = ngp_desktop::cartridge(Vec::new());
    if session.fitted() != Some((plain.evidence, plain.timing)) {
        return None;
    }
    let identity = session.replay_identity();
    let mut boot = vec![(MODEL.into(), vec![identity.model as u8])];
    if identity.firmware == NgpFirmwareClass::Hle {
        boot.push((HLE_BIOS.into(), vec![1]));
    }
    boot.push((RTC.into(), cold.start.rtc.to_bytes().into()));
    let mut durable = Vec::new();
    let mut save = |role: &str, bytes: Vec<u8>| {
        durable.push(DurableImage {
            role: role.into(),
            sha256: Sha256::digest(&bytes).into(),
            bytes,
        });
    };
    if let Some(profile) = &cold.start.profile {
        boot.push((RTC_BACKUP.into(), profile.rtc.to_bytes().into()));
        save(PROFILE, [&profile.work[..], &profile.shared].concat());
    }
    if let Some(flash) = &cold.flash {
        save(FLASH, flash.clone());
    }
    boot.extend(cold.clock.to_boot());
    Some(Row {
        name: "ngp".into(),
        media: vec![medium(CARTRIDGE, image.base, image.base_len)],
        firmware: vec![medium(BIOS, session.bios_sha256(), BIOS_LEN as u64)],
        durable,
        boot,
        ports: Vec::new(),
    })
}

/// Whether the machine of a row runs a stock BIOS, which the user supplies.
pub(crate) fn needs_bios(console: &Row) -> bool {
    Boot::parse(console).is_some_and(|boot| !boot.hle)
}

/// The console and the SHA-256 of the stock BIOS that `movie` ran. `None` for
/// the HLE BIOS, and for a movie that [`from_movie`] refuses anyway.
#[must_use]
pub fn movie_bios(movie: &BenchMovie) -> Option<(Model, [u8; 32])> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return None;
    };
    let console = seats.first()?.consoles.first()?;
    let boot = Boot::parse(console).filter(|boot| !boot.hle)?;
    Some((boot.model, console.firmware.first()?.digest))
}

/// Power on the machine that `movie` was made on, once its manifest agrees with
/// itself. See [`from_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_manifest`] refuses.
pub fn from_movie(movie: &BenchMovie, media: NgpMedia) -> Result<NgpDesktop, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    from_manifest(row, media)
}

/// Power on the machine that `row` describes, with the images in `media`.
/// Everything else that binds comes from the manifest. The session has no
/// store, so what the console saves stays in it.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, images that are not the movie's, and a
/// machine that is not the movie's in the end, naming the first difference.
pub fn from_manifest(row: &SeatManifest, media: NgpMedia) -> Result<NgpDesktop, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let boot = Boot::parse(console).ok_or(ReplayLaunchError::Unsupported)?;
    let clock = ClockStart::from_boot(&console.boot)
        .map_err(|bad| Mismatch::Boot(bad.0))?
        .ok_or(ReplayLaunchError::Unsupported)?;
    // Both hold the date. The machine takes one and the player sees the other.
    if boot.start.rtc != ngp_clock_inputs(&clock) {
        return Err(Mismatch::Boot(RTC.into()).into());
    }
    // The images come first: a wrong one may not even start, and then the
    // refusal would not name it.
    let image = Sha256::digest(&media.image).into();
    if console.media != [medium(CARTRIDGE, image, media.image.len() as u64)] {
        return Err(Mismatch::Medium(CARTRIDGE.into()).into());
    }
    let bios = if boot.hle {
        None
    } else {
        let bios = media.bios.unwrap_or_default();
        if console.firmware
            != [medium(
                BIOS,
                Sha256::digest(&bios).into(),
                bios.len() as u64,
            )]
        {
            return Err(Mismatch::Firmware(BIOS.into()).into());
        }
        Some(bios)
    };
    let cartridge: Cartridge = ngp_desktop::cartridge(media.image);
    if let Some(patch) = &boot.flash {
        cartridge
            .save_from_patch(patch)
            .map_err(|_| Mismatch::Durable(FLASH.into()))?;
    }
    let cold = NgpCold {
        start: boot.start,
        flash: boot.flash,
        clock,
    };
    let session = NgpSession::replay(boot.model, bios, Some(cartridge), cold, NonZeroU64::MIN)
        .map_err(|error: NgpBootError| ReplayLaunchError::Boot(ngp_desktop::boot_error(error)))?;
    let mut desktop = NgpDesktop::of_movie(session);
    let live = movie::seat_manifest(&mut desktop, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live)?;
    Ok(desktop)
}

/// What a boot record and the durable images say.
struct Boot {
    model: Model,
    hle: bool,
    start: Start,
    flash: Option<Vec<u8>>,
}

impl Boot {
    /// `None` for a record that this family does not write. A key that is only
    /// surplus is found when the machines are compared.
    fn parse(console: &Row) -> Option<Self> {
        let value = |key: &str| {
            let mut pairs = console.boot.iter().filter(|(name, _)| name == key);
            let (_, value) = pairs.next()?;
            pairs.next().is_none().then_some(value.as_slice())
        };
        let model = match value(MODEL)? {
            [0] => Model::Ngp,
            [1] => Model::Ngpc,
            _ => return None,
        };
        let (mut profile, mut flash) = (None, None);
        for image in &console.durable {
            match image.role.as_str() {
                PROFILE if profile.is_none() => {
                    let rtc = Backup::from_bytes(value(RTC_BACKUP)?.try_into().ok()?)?;
                    let (work, shared) = image.bytes.split_at_checked(ConsoleProfile::WORK_LEN)?;
                    profile = Some(ConsoleProfile {
                        work: work.into(),
                        shared: shared.into(),
                        rtc,
                    });
                }
                FLASH if flash.is_none() => flash = Some(image.bytes.clone()),
                _ => return None,
            }
        }
        Some(Self {
            model,
            hle: value(HLE_BIOS).is_some(),
            start: Start {
                rtc: Inputs::from_bytes(value(RTC)?.try_into().ok()?)?,
                profile,
            },
            flash,
        })
    }
}
