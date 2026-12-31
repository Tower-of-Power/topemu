// SPDX-License-Identifier: MPL-2.0
//! The row of a Neo Geo AES or MVS in the manifest of a movie, and the launch
//! from it (ADR-0042 §2.4, "The manifest is also the recipe").
//!
//! `<n>` is the number of a cartridge slot, from 1. An AES has slot 1 only.
//!
//! | Part | Content |
//! | --- | --- |
//! | `media` `slot<n>.p`, `.s`, `.m1`, `.va`, `.vb`, `.c` | the regions of the cartridge as the board maps them (SHA-256); a `vb` that the cartridge does not have is left out, an empty one is not |
//! | `firmware` `bios`, `sm1`, `sfix`, `l0` | the images of the board (SHA-256); an AES has no `sm1` and no `sfix` |
//! | `durable` `backup` | the backup RAM of the cabinet at the start |
//! | `durable` `card` | the memory card at the start |
//! | `durable` `slot<n>.ram` | the battery RAM of the cartridge at the start |
//! | `boot` `board` | 1 byte: `0` AES, `1` MVS |
//! | `boot` `variant` | ASCII key of the board revision; left out for a board without one |
//! | `boot` `tv` | 1 byte: `0` NTSC, `1` PAL |
//! | `boot` `controller` | ASCII key of what is wired to the controller ports |
//! | `boot` `panel` | 1 byte: `1` when the shared arcade controls drive the cabinet |
//! | `boot` `card` | 2 bytes: a card is in the slot, its write-protect switch is on |
//! | `boot` `class` | ASCII name of the firmware class |
//! | `boot` `support` | 2 bytes: the recipe of the cartridge is supported, an enhanced option is on |
//! | `boot` `patched` | byte `1` when the region of the program was patched; left out otherwise |
//! | `boot` `slot<n>` | 5 bytes: fix bank type, protection device, `HACK-0028`, link port, battery RAM profile |
//! | `boot` `cabinet` | MVS only, 2 bytes: the DIP switches (active low), the cabinet connectors that are fitted |
//! | `boot` `neogeo.rtc` | MVS only: the calendar chip at tick 0. The date is in it, so it does not enter the digest of the seat (ADR-0069 M2) |
//! | `boot` `clock.*` | [`ClockStart::to_boot`] pairs when the host gave the date (ADR-0069 M1) |
//! | `entries` | presentation options, and what makes a session leave the stock machine |
//!
//! A durable image of zeros is left out: it is the machine without the image.
//!
//! The region of the machine has no key of its own. The BIOS image decides it,
//! and with it the video standard in `tv`.

use std::fmt;

use sha2::{Digest as _, Sha256};
use top_core::neogeo::CartRamBoot;
use top_host_api::clock::ClockStart;
use top_session::{
    NEOGEO_FIELD_CUT, NeoGeoBoard, NeoGeoBoardVariant, NeoGeoBootError, NeoGeoControllerKind,
    NeoGeoFirmware, NeoGeoFirmwareClass, NeoGeoFit, NeoGeoManifestData, NeoGeoPowerOn,
    NeoGeoRtcSeed, NeoGeoSession, NeoGeoUpd4990a, NeoGeoWiring, ResolvedNeoGeoSettings,
};
use top_workbench::{
    BenchMovie, Console as Row, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw,
    SeatManifest,
};

pub use top_core::neogeo::{Cartridge, TvStandard};

use crate::{
    movie::{self, BadManifest, Mismatch},
    neogeo_desktop::NeoGeoDesktop,
};

/// Names in the manifest of a Neo Geo. They are part of the movie format.
pub const REGIONS: [&str; 6] = ["p", "s", "m1", "va", "vb", "c"];
pub const FIRMWARE: [&str; 4] = ["bios", "sm1", "sfix", "l0"];
pub const BACKUP: &str = "backup";
/// The durable image of the memory card, and the state of its slot.
pub const CARD: &str = "card";
pub const BOARD: &str = "board";
pub const VARIANT: &str = "variant";
pub const TV: &str = "tv";
pub const CONTROLLER: &str = "controller";
pub const PANEL: &str = "panel";
pub const CLASS: &str = "class";
pub const SUPPORT: &str = "support";
pub const PATCHED: &str = "patched";
pub const CABINET: &str = "cabinet";
/// A key of the start (ADR-0069 M2), as its last part says.
pub const RTC: &str = "neogeo.rtc";

/// The name of a slot, counted from 0, in the manifest.
fn slot_name(slot: usize) -> String {
    format!("slot{}", slot + 1)
}

/// The role of a region of the cartridge in `slot`, counted from 0.
pub(crate) fn region_role(slot: usize, region: &str) -> String {
    format!("{}.{region}", slot_name(slot))
}

fn cart_ram_role(slot: usize) -> String {
    format!("{}.ram", slot_name(slot))
}

/// The images the host found for a movie.
#[derive(Clone)]
pub struct NeoGeoMedia {
    pub firmware: NeoGeoFirmware,
    /// The cartridges, from slot 1 on.
    pub cartridges: Vec<Option<Cartridge>>,
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe a Neo Geo that can be started.
    Unsupported,
    /// The machine refused to power on.
    Boot(NeoGeoBootError),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The machine was built and is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie is not of a single Neo Geo AES or MVS"),
            Self::Boot(error) => write!(f, "Neo Geo: {error}"),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

pub(crate) fn replay_law(session: &NeoGeoSession) -> ReplayLaw {
    let identity = session.replay_identity();
    ReplayLaw {
        core: "neogeo".into(),
        profile: "exact".into(),
        epoch: identity.behaviour_epoch,
        schema: identity.schema,
        field_cut: NEOGEO_FIELD_CUT,
    }
}

fn medium(role: String, digest: [u8; 32], bytes: &[u8]) -> Medium {
    Medium {
        role,
        scheme: DigestScheme::Sha256,
        digest,
        size: bytes.len() as u64,
    }
}

fn firmware_images(firmware: &NeoGeoFirmware) -> [Option<&[u8]>; 4] {
    [
        Some(firmware.bios()),
        firmware.sm1(),
        firmware.sfix(),
        Some(firmware.l0()),
    ]
}

/// The regions of a cartridge in the order of [`REGIONS`].
pub(crate) fn regions(cartridge: &Cartridge) -> [Option<&[u8]>; 6] {
    [
        Some(&*cartridge.p),
        Some(&*cartridge.s),
        Some(&*cartridge.m1),
        Some(&*cartridge.va),
        cartridge.vb.as_deref(),
        Some(&*cartridge.c),
    ]
}

/// The attributes of a cartridge, which come with its file. A launch compares
/// them and does not read them.
fn attributes(cartridge: &Cartridge) -> Vec<u8> {
    vec![
        cartridge.fix_bank as u8,
        cartridge.protection as u8,
        cartridge.mslugx_workram_hack as u8,
        cartridge.link as u8,
        cartridge.cart_ram as u8,
    ]
}

pub(crate) fn console(data: &NeoGeoManifestData<'_>) -> Row {
    let mut media = Vec::new();
    for row in &data.media {
        let images = regions(row.cartridge);
        for ((name, image), digest) in REGIONS.iter().zip(images).zip(row.digests) {
            // An empty `vb` is not an absent one: only the absent one gives the
            // ADPCM-B bus the bytes of `va`.
            if let Some(bytes) = image {
                media.push(medium(region_role(row.slot.into(), name), digest, bytes));
            }
        }
    }
    let firmware = FIRMWARE
        .iter()
        .zip(firmware_images(data.firmware))
        .zip(data.firmware_digests)
        .filter_map(|((name, image), digest)| Some(medium((*name).into(), digest, image?)))
        .collect();

    let start = data.start;
    let mut images = vec![
        (BACKUP.into(), start.cabinet.backup.as_deref()),
        (CARD.into(), start.card.image.as_deref()),
    ];
    let cart_rams = start.cart_rams.iter().enumerate();
    images.extend(cart_rams.map(|(slot, ram)| (cart_ram_role(slot), ram.image.as_deref())));
    let durable = images
        .into_iter()
        .filter_map(|(role, bytes)| {
            let bytes = bytes?;
            Some(DurableImage {
                role,
                sha256: Sha256::digest(bytes).into(),
                bytes: bytes.to_vec(),
            })
        })
        .collect();

    Row {
        name: "neogeo".into(),
        media,
        firmware,
        durable,
        boot: boot_record(data),
        ports: Vec::new(),
    }
}

fn boot_record(data: &NeoGeoManifestData<'_>) -> Vec<(String, Vec<u8>)> {
    let NeoGeoWiring {
        board,
        variant,
        tv,
        controller,
    } = data.wiring;
    let (card, settings) = (&data.start.card, data.settings);
    let mut boot = vec![(BOARD.into(), vec![board as u8])];
    if let Some(variant) = variant {
        boot.push((VARIANT.into(), variant.key().into()));
    }
    boot.extend([
        (TV.into(), vec![tv as u8]),
        (CONTROLLER.into(), controller.key().into()),
        (PANEL.into(), vec![data.jamma.into()]),
        (
            CARD.into(),
            vec![card.inserted.into(), card.write_protected.into()],
        ),
        (CLASS.into(), settings.firmware_class.as_str().into()),
        (
            SUPPORT.into(),
            vec![
                settings.recipe_supported.into(),
                settings.enhanced_options.into(),
            ],
        ),
    ]);
    if data.patched {
        boot.push((PATCHED.into(), vec![1]));
    }
    for row in &data.media {
        boot.push((slot_name(row.slot.into()), attributes(row.cartridge)));
    }
    if board == NeoGeoBoard::Mvs {
        let cabinet = &data.start.cabinet;
        boot.push((
            CABINET.into(),
            vec![cabinet.dips, cabinet.fit.identity_byte()],
        ));
        boot.push((RTC.into(), cabinet.rtc.to_battery_bytes(0).into()));
    }
    if let Some(seed) = data.rtc_seed {
        boot.extend(seed.start().to_boot());
    }
    boot
}

/// Power on the machine that `movie` was made on, once its manifest agrees with
/// itself. See [`from_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_manifest`] refuses.
pub fn from_movie(
    movie: &BenchMovie,
    media: NeoGeoMedia,
) -> Result<NeoGeoDesktop, ReplayLaunchError> {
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
/// store, so what the program saves stays in it.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, firmware that is not the movie's, and a
/// machine that is not the movie's in the end, naming the first difference.
pub fn from_manifest(
    row: &SeatManifest,
    media: NeoGeoMedia,
) -> Result<NeoGeoDesktop, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    check_firmware(console, &media.firmware)?;
    let boot = Boot::parse(console).ok_or(ReplayLaunchError::Unsupported)?;
    let clock = ClockStart::from_boot(&console.boot)
        .map_err(|bad| ReplayLaunchError::Mismatch(Mismatch::Boot(bad.0)))?;
    let seed = clock.map(|start| NeoGeoRtcSeed::from_start(&start, boot.start.cabinet.rtc));
    let mut session = NeoGeoSession::boot_wired(
        boot.wiring,
        media.firmware,
        media.cartridges,
        &boot.start,
        seed,
        boot.settings,
    )
    .map_err(ReplayLaunchError::Boot)?;
    if boot.panel {
        session.enable_jamma();
    }
    if boot.patched && session.mark_cartridge_patched().is_err() {
        return Err(ReplayLaunchError::Unsupported);
    }
    let mut desktop = NeoGeoDesktop::without_store(session);
    let live = movie::seat_manifest(&mut desktop, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)?;
    Ok(desktop)
}

/// The firmware comes first: the wrong set may not even fit the board, and then
/// the refusal would not name it.
fn check_firmware(console: &Row, firmware: &NeoGeoFirmware) -> Result<(), ReplayLaunchError> {
    for (name, image) in FIRMWARE.iter().zip(firmware_images(firmware)) {
        let expected = console.firmware.iter().find(|row| row.role == *name);
        let same = match (expected, image) {
            (None, None) => true,
            (Some(expected), Some(bytes)) => {
                *expected == medium((*name).into(), Sha256::digest(bytes).into(), bytes)
            }
            _ => false,
        };
        if !same {
            let firmware = Mismatch::Firmware((*name).into());
            return Err(ReplayLaunchError::Mismatch(firmware));
        }
    }
    Ok(())
}

/// The board of a row and the number of its cartridge slots. `None` for a row
/// that this family does not write.
pub(crate) fn board(console: &Row) -> Option<(NeoGeoBoard, usize)> {
    let boot = Boot::parse(console)?;
    Some((boot.wiring.board, boot.start.cart_rams.len()))
}

/// What a boot record and the durable images say.
struct Boot {
    wiring: NeoGeoWiring,
    panel: bool,
    patched: bool,
    settings: ResolvedNeoGeoSettings,
    start: NeoGeoPowerOn,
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
        let text = |key: &str| std::str::from_utf8(value(key)?).ok();
        let board = match value(BOARD)? {
            [0] => NeoGeoBoard::Aes,
            [1] => NeoGeoBoard::Mvs,
            _ => return None,
        };
        let variant = match value(VARIANT) {
            None => None,
            Some(_) => Some(NeoGeoBoardVariant::from_key(text(VARIANT)?)?),
        };
        let tv = match value(TV)? {
            [0] => TvStandard::Ntsc,
            [1] => TvStandard::Pal,
            _ => return None,
        };
        let [recipe, enhanced] = flags(value(SUPPORT)?)?;
        let [panel] = flags(value(PANEL)?)?;
        let [inserted, write_protected] = flags(value(CARD)?)?;
        let slots = variant.map_or(1, |variant| variant.spec().slots);
        let mut start = NeoGeoPowerOn {
            cart_rams: vec![CartRamBoot::default(); slots.into()],
            ..NeoGeoPowerOn::default()
        };
        start.card.inserted = inserted;
        start.card.write_protected = write_protected;
        if board == NeoGeoBoard::Mvs {
            let &[dips, fit] = value(CABINET)? else {
                return None;
            };
            let [lockouts, extra_coins] = [fit & 1 != 0, fit & 2 != 0];
            start.cabinet.dips = dips;
            start.cabinet.fit = NeoGeoFit {
                lockouts,
                extra_coins,
            };
            start.cabinet.rtc = NeoGeoUpd4990a::from_battery_bytes(value(RTC)?.try_into().ok()?)?;
        }
        for image in &console.durable {
            let place = match image.role.as_str() {
                BACKUP => &mut start.cabinet.backup,
                CARD => &mut start.card.image,
                role => {
                    let mut slots = start.cart_rams.iter_mut().enumerate();
                    let (_, ram) = slots.find(|(slot, _)| cart_ram_role(*slot) == role)?;
                    &mut ram.image
                }
            };
            if place.replace(image.bytes.as_slice().into()).is_some() {
                return None;
            }
        }
        Some(Self {
            wiring: NeoGeoWiring {
                board,
                variant,
                tv,
                controller: NeoGeoControllerKind::from_key(text(CONTROLLER)?)?,
            },
            panel,
            patched: value(PATCHED).is_some(),
            settings: ResolvedNeoGeoSettings {
                board,
                firmware_class: NeoGeoFirmwareClass::parse(text(CLASS)?)?,
                recipe_supported: recipe,
                enhanced_options: enhanced,
            },
            start,
        })
    }
}

fn flags<const N: usize>(bytes: &[u8]) -> Option<[bool; N]> {
    let bytes: [u8; N] = bytes.try_into().ok()?;
    let plain = bytes.iter().all(|&byte| byte <= 1);
    plain.then(|| bytes.map(|byte| byte == 1))
}
