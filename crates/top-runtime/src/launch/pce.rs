// SPDX-License-Identifier: MPL-2.0
//! The row of a PC Engine `HuCard`, CD-ROM² or `LaserActive` NEC PAC console
//! in the manifest of a movie, and the console built from it (ADR-0042 §2.4,
//! "The manifest is also the recipe").
//!
//! | Part | Content |
//! | --- | --- |
//! | `media` `hucard` | `HuCard`, or optional slot `HuCard` on NEC PAC: CPU-order headerless ROM, by SHA-256 and byte length |
//! | `media` `disc` | CD-ROM² (and NEC PAC booting CD media): ordered discs in tray-slot order, by fingerprint and normalized length |
//! | `media` `ld_side` | NEC PAC booting `LaserDisc` media: ordered sides from [`crate::launch::ld`] (shared with Mega LD) |
//! | `firmware` `firmware` | CD-ROM² / NEC PAC: CPU-order headerless boot firmware, by SHA-256 and byte length |
//! | `durable` `bram` | optional cold-start Tennokoe 2 or CD backup RAM image |
//! | `durable` `tennokoe_bank` | optional cold-start Tennokoe Bank RAM image |
//! | `durable` `memory_base` | optional cold-start Memory Base 128 image |
//! | `boot` `base` | 1 byte: `0` PC Engine, `1` TurboGrafx-16, `2` `SuperGrafx` |
//! | `boot` `region` | 1 byte: `0` United States, `1` Japan |
//! | `boot` `revision` | 1 byte: `0` `HuC6280`, `1` `HuC6280A` |
//! | `boot` `mapper` | 1 byte: `0` `Linear`, `1` `LinearFlat512`, `2` `Sf2`, `3` `Populous`, `4` `TennokoeBank` |
//! | `boot` `controller` | `[0]` digital, `[1, dev]` single socket, `[2, d0..d4]` `TurboTap` |
//! | `boot` `accessories` | 1 byte bitfield: bit 0 Tennokoe 2, bit 1 Memory Base 128 |
//! | `boot` `boot_seed` | big-endian `u64` |
//! | `boot` `switches` | absent at default, else `[turbo_i, turbo_ii, avenue3, avenue6]` |
//! | `boot` `cd_unit` | CD-ROM² / NEC PAC, 1 byte: `1` IFU-30, `2` `TurboGrafx`-CD, `3` Super CD, `4` Duo |
//! | `boot` `cd_firmware_role` | CD-ROM² / NEC PAC, 1 byte: `FirmwareRole` discriminant (`1..=12` CD-ROM², `13` NEC PAC) |
//! | `boot` `ld_video` | NEC PAC only, 1 byte: `0` video decoder absent, `1` video decoder present |
//!
//! Presentation options (`pce.viewport`, `pce.run_ahead`, `pce.lcd`) are
//! listed as non-binding entries and do not constrain replay.
use std::{fmt, num::NonZeroU64, sync::Arc};

use sha2::{Digest as _, Sha256};
use top_content::mmi::{self, LdSystem, MmiSet};
use top_core::{
    CdMedia,
    pce::{
        PceAccessories, PceBase, PceController, PceDevice, PceError, PceMapper, PcePad3Switch,
        PcePad6Mode, PceProfile, PceRegion, PceRevision, PceSaveStore, PceTurbo,
        cd::{CdBoard, CdBoot, CdUnit, FirmwareRole},
        ld::{LdBoot, LdBootMedia},
    },
};
use top_session::{PcePadSwitches, PceSession, pce::PceLdVideo};
use top_workbench::{
    BenchMovie, Console as Row, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw,
    SeatManifest,
};

use super::ld;
pub use super::ld::LD_SIDE;
use crate::movie::{self, BadManifest, Mismatch};

/// Names in the manifest of a PC Engine `HuCard`, CD-ROM² or `LaserActive` NEC
/// PAC. They are part of the movie format.
pub const HUCARD: &str = "hucard";
pub const DISC: &str = "disc";
pub const FIRMWARE: &str = "firmware";
pub const BRAM: &str = "bram";
pub const TENNOKOE_BANK: &str = "tennokoe_bank";
pub const MEMORY_BASE: &str = "memory_base";
pub const BASE: &str = "base";
pub const REGION: &str = "region";
pub const REVISION: &str = "revision";
pub const MAPPER: &str = "mapper";
pub const CONTROLLER: &str = "controller";
pub const ACCESSORIES: &str = "accessories";
pub const BOOT_SEED: &str = "boot_seed";
pub const SWITCHES: &str = "switches";
pub const CD_UNIT: &str = "cd_unit";
pub const CD_FIRMWARE_ROLE: &str = "cd_firmware_role";
pub const LD_VIDEO: &str = "ld_video";

const BRAM_LEN: usize = PceSaveStore::Bram.byte_len();

/// The files the host supplies to replay a PC Engine `HuCard` movie.
#[derive(Clone, Copy, Default)]
pub struct PceMedia<'a> {
    /// The CPU-order, headerless `HuCard` image.
    pub rom: &'a [u8],
}

/// The files the host supplies to replay a PC Engine CD-ROM² movie.
#[derive(Clone, Copy, Default)]
pub struct PceCdMedia<'a> {
    /// The CPU-order, headerless CD boot firmware image.
    pub firmware: &'a [u8],
    /// The discs in tray-slot order.
    pub discs: &'a [CdMedia],
}

/// The files the host supplies to replay a `LaserActive` NEC PAC movie.
///
/// The decoded [`MmiSet`] is required so the sides and the composite video
/// decoder come from one source. Bare `LdBootMedia` without video is not
/// accepted for replay.
#[derive(Clone)]
pub struct PceLdMedia<'a> {
    /// The headerless NEC PAC boot firmware image.
    pub firmware: &'a [u8],
    /// The admitted MMI set supplying both `LaserDisc` sides and video frames.
    pub mmi: Arc<MmiSet>,
    /// Optional CPU-order linear `HuCard` in the PAC's slot.
    pub hucard: Option<&'a [u8]>,
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe one matching PC Engine console.
    Unsupported,
    Start(PceError),
    Save(PceError),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The console was built and is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie is not of a single PC Engine console"),
            Self::Start(error) => write!(f, "the movie's console does not start: {error:?}"),
            Self::Save(error) => write!(f, "the movie's save does not load: {error:?}"),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

pub(crate) fn replay_law(session: &PceSession) -> Option<ReplayLaw> {
    Some(ReplayLaw {
        core: "pce".into(),
        profile: "exact".into(),
        epoch: session.behaviour_epoch(),
        schema: session.schema_digest(),
        field_cut: 0,
    })
}

fn cd_disc_media(discs: &[([u8; 32], u64)]) -> Vec<Medium> {
    discs
        .iter()
        .copied()
        .map(|(digest, size)| Medium {
            role: DISC.into(),
            scheme: DigestScheme::Fingerprint,
            digest,
            size,
        })
        .collect()
}

pub(crate) fn console(session: &PceSession) -> Option<Row> {
    let profile = session.profile();
    let accessories = session.accessories();
    let switches = session.pad_switches();
    let mut boot = vec![
        (BASE.into(), vec![encode_base(profile.base)]),
        (REGION.into(), vec![encode_region(profile.region)]),
        (REVISION.into(), vec![encode_revision(profile.revision)]),
        (MAPPER.into(), vec![encode_mapper(profile.mapper)]),
        (CONTROLLER.into(), encode_controller(profile.controller)),
        (ACCESSORIES.into(), vec![encode_accessories(accessories)]),
        (BOOT_SEED.into(), profile.boot_seed.to_be_bytes().to_vec()),
    ];
    if switches != PcePadSwitches::default() {
        boot.push((SWITCHES.into(), encode_switches(switches)));
    }
    let (media, firmware) = if session.is_cd() {
        let board = session.cd_board()?;
        let (fw_digest, fw_size) = session.cd_firmware_identity()?;
        boot.push((CD_UNIT.into(), vec![encode_cd_unit(board.unit)]));
        boot.push((
            CD_FIRMWARE_ROLE.into(),
            vec![encode_cd_firmware_role(board.firmware)],
        ));
        let mut media = if session.is_ld() {
            boot.push((LD_VIDEO.into(), vec![u8::from(session.ld_has_video())]));
            if session.ld_sides().is_empty() {
                cd_disc_media(session.cd_discs())
            } else {
                ld::side_media(session.ld_sides())
            }
        } else {
            cd_disc_media(session.cd_discs())
        };
        if let Some((digest, size)) = session.ld_hucard_identity() {
            media.push(Medium {
                role: HUCARD.into(),
                scheme: DigestScheme::Sha256,
                digest,
                size,
            });
        }
        let firmware = vec![Medium {
            role: FIRMWARE.into(),
            scheme: DigestScheme::Sha256,
            digest: fw_digest,
            size: fw_size,
        }];
        (media, firmware)
    } else {
        let (digest, size) = session.rom_identity()?;
        (
            vec![Medium {
                role: HUCARD.into(),
                scheme: DigestScheme::Sha256,
                digest,
                size,
            }],
            Vec::new(),
        )
    };
    let saves = session.initial_saves();
    let durable = PceSaveStore::ALL
        .into_iter()
        .filter_map(|store| {
            let bytes = saves[store as usize]?;
            Some(DurableImage {
                role: save_role(store).into(),
                sha256: Sha256::digest(bytes).into(),
                bytes: bytes.to_vec(),
            })
        })
        .collect();
    Some(Row {
        name: "pce".into(),
        media,
        firmware,
        durable,
        boot,
        ports: Vec::new(),
    })
}

const fn save_role(store: PceSaveStore) -> &'static str {
    match store {
        PceSaveStore::Bram => BRAM,
        PceSaveStore::TennokoeBank => TENNOKOE_BANK,
        PceSaveStore::MemoryBase => MEMORY_BASE,
    }
}

fn decode_save_role(role: &str) -> Option<PceSaveStore> {
    match role {
        BRAM => Some(PceSaveStore::Bram),
        TENNOKOE_BANK => Some(PceSaveStore::TennokoeBank),
        MEMORY_BASE => Some(PceSaveStore::MemoryBase),
        _ => None,
    }
}

const fn encode_base(base: PceBase) -> u8 {
    match base {
        PceBase::PcEngine => 0,
        PceBase::TurboGrafx16 => 1,
        PceBase::SuperGrafx => 2,
    }
}

fn decode_base(bytes: &[u8]) -> Option<PceBase> {
    match bytes {
        [0] => Some(PceBase::PcEngine),
        [1] => Some(PceBase::TurboGrafx16),
        [2] => Some(PceBase::SuperGrafx),
        _ => None,
    }
}

const fn encode_region(region: PceRegion) -> u8 {
    match region {
        PceRegion::UnitedStates => 0,
        PceRegion::Japan => 1,
    }
}

fn decode_region(bytes: &[u8]) -> Option<PceRegion> {
    match bytes {
        [0] => Some(PceRegion::UnitedStates),
        [1] => Some(PceRegion::Japan),
        _ => None,
    }
}

const fn encode_revision(revision: PceRevision) -> u8 {
    match revision {
        PceRevision::Huc6280 => 0,
        PceRevision::Huc6280A => 1,
    }
}

fn decode_revision(bytes: &[u8]) -> Option<PceRevision> {
    match bytes {
        [0] => Some(PceRevision::Huc6280),
        [1] => Some(PceRevision::Huc6280A),
        _ => None,
    }
}

const fn encode_mapper(mapper: PceMapper) -> u8 {
    match mapper {
        PceMapper::Linear => 0,
        PceMapper::LinearFlat512 => 1,
        PceMapper::Sf2 => 2,
        PceMapper::Populous => 3,
        PceMapper::TennokoeBank => 4,
    }
}

fn decode_mapper(bytes: &[u8]) -> Option<PceMapper> {
    match bytes {
        [0] => Some(PceMapper::Linear),
        [1] => Some(PceMapper::LinearFlat512),
        [2] => Some(PceMapper::Sf2),
        [3] => Some(PceMapper::Populous),
        [4] => Some(PceMapper::TennokoeBank),
        _ => None,
    }
}

const fn encode_device(device: PceDevice) -> u8 {
    match device {
        PceDevice::Empty => 0,
        PceDevice::Pad => 1,
        PceDevice::AvenuePad3 => 2,
        PceDevice::AvenuePad6 => 3,
        PceDevice::Mouse => 4,
    }
}

const fn decode_device(byte: u8) -> Option<PceDevice> {
    match byte {
        0 => Some(PceDevice::Empty),
        1 => Some(PceDevice::Pad),
        2 => Some(PceDevice::AvenuePad3),
        3 => Some(PceDevice::AvenuePad6),
        4 => Some(PceDevice::Mouse),
        _ => None,
    }
}

fn encode_controller(controller: PceController) -> Vec<u8> {
    match controller {
        PceController::Digital => vec![0],
        PceController::Socket(device) => vec![1, encode_device(device)],
        PceController::TurboTap(devices) => {
            let mut out = Vec::with_capacity(6);
            out.push(2);
            out.extend(devices.into_iter().map(encode_device));
            out
        }
    }
}

fn decode_controller(bytes: &[u8]) -> Option<PceController> {
    match *bytes {
        [0] => Some(PceController::Digital),
        [1, device] => Some(PceController::Socket(decode_device(device)?)),
        [2, d0, d1, d2, d3, d4] => Some(PceController::TurboTap([
            decode_device(d0)?,
            decode_device(d1)?,
            decode_device(d2)?,
            decode_device(d3)?,
            decode_device(d4)?,
        ])),
        _ => None,
    }
}

const fn encode_accessories(accessories: PceAccessories) -> u8 {
    let mut bits = 0u8;
    if accessories.tennokoe2 {
        bits |= 1;
    }
    if accessories.memory_base {
        bits |= 2;
    }
    bits
}

fn decode_accessories(bytes: &[u8]) -> Option<PceAccessories> {
    let &[bits] = bytes else {
        return None;
    };
    if bits & !3 != 0 {
        return None;
    }
    Some(PceAccessories {
        tennokoe2: bits & 1 != 0,
        memory_base: bits & 2 != 0,
    })
}

const fn encode_turbo(turbo: PceTurbo) -> u8 {
    match turbo {
        PceTurbo::Off => 0,
        PceTurbo::Fast => 1,
        PceTurbo::Slow => 2,
    }
}

const fn decode_turbo(byte: u8) -> Option<PceTurbo> {
    match byte {
        0 => Some(PceTurbo::Off),
        1 => Some(PceTurbo::Fast),
        2 => Some(PceTurbo::Slow),
        _ => None,
    }
}

fn encode_switches(switches: PcePadSwitches) -> Vec<u8> {
    let avenue3 = match switches.avenue3 {
        PcePad3Switch::Select => 0,
        PcePad3Switch::Run => 1,
    };
    let avenue6 = match switches.avenue6 {
        PcePad6Mode::TwoButton => 0,
        PcePad6Mode::SixButton => 1,
    };
    vec![
        encode_turbo(switches.turbo[0]),
        encode_turbo(switches.turbo[1]),
        avenue3,
        avenue6,
    ]
}

fn decode_switches(bytes: &[u8]) -> Option<PcePadSwitches> {
    let &[one, two, avenue3, avenue6] = bytes else {
        return None;
    };
    Some(PcePadSwitches {
        turbo: [decode_turbo(one)?, decode_turbo(two)?],
        avenue3: match avenue3 {
            0 => PcePad3Switch::Select,
            1 => PcePad3Switch::Run,
            _ => return None,
        },
        avenue6: match avenue6 {
            0 => PcePad6Mode::TwoButton,
            1 => PcePad6Mode::SixButton,
            _ => return None,
        },
    })
}

const fn encode_cd_unit(unit: CdUnit) -> u8 {
    match unit {
        CdUnit::Ifu30 => 1,
        CdUnit::TurboGrafxCd => 2,
        CdUnit::SuperCd => 3,
        CdUnit::Duo => 4,
    }
}

fn decode_cd_unit(bytes: &[u8]) -> Option<CdUnit> {
    match bytes {
        [1] => Some(CdUnit::Ifu30),
        [2] => Some(CdUnit::TurboGrafxCd),
        [3] => Some(CdUnit::SuperCd),
        [4] => Some(CdUnit::Duo),
        _ => None,
    }
}

const fn encode_cd_firmware_role(role: FirmwareRole) -> u8 {
    match role {
        FirmwareRole::HuCard => 1,
        FirmwareRole::System10Jp => 2,
        FirmwareRole::System20Jp => 3,
        FirmwareRole::System21Jp => 4,
        FirmwareRole::System20Us => 5,
        FirmwareRole::System30Jp => 6,
        FirmwareRole::System30Us => 7,
        FirmwareRole::IntegratedSystem3 => 8,
        FirmwareRole::ArcadePro => 9,
        FirmwareRole::GamesExpressBlue => 10,
        FirmwareRole::GamesExpressGreen => 11,
        FirmwareRole::ArcadeDuo => 12,
        FirmwareRole::NecPac => 13,
    }
}

fn decode_cd_firmware_role(bytes: &[u8]) -> Option<FirmwareRole> {
    match bytes {
        [1] => Some(FirmwareRole::HuCard),
        [2] => Some(FirmwareRole::System10Jp),
        [3] => Some(FirmwareRole::System20Jp),
        [4] => Some(FirmwareRole::System21Jp),
        [5] => Some(FirmwareRole::System20Us),
        [6] => Some(FirmwareRole::System30Jp),
        [7] => Some(FirmwareRole::System30Us),
        [8] => Some(FirmwareRole::IntegratedSystem3),
        [9] => Some(FirmwareRole::ArcadePro),
        [10] => Some(FirmwareRole::GamesExpressBlue),
        [11] => Some(FirmwareRole::GamesExpressGreen),
        [12] => Some(FirmwareRole::ArcadeDuo),
        _ => None,
    }
}

fn boot_entry<'a>(console: &'a Row, key: &str) -> Option<&'a [u8]> {
    console
        .boot
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_slice())
}

fn decode_console_common(
    console: &Row,
) -> Result<(PceProfile, PceAccessories, PcePadSwitches), ReplayLaunchError> {
    let profile = PceProfile {
        base: boot_entry(console, BASE)
            .and_then(decode_base)
            .ok_or(ReplayLaunchError::Unsupported)?,
        region: boot_entry(console, REGION)
            .and_then(decode_region)
            .ok_or(ReplayLaunchError::Unsupported)?,
        revision: boot_entry(console, REVISION)
            .and_then(decode_revision)
            .ok_or(ReplayLaunchError::Unsupported)?,
        mapper: boot_entry(console, MAPPER)
            .and_then(decode_mapper)
            .ok_or(ReplayLaunchError::Unsupported)?,
        controller: boot_entry(console, CONTROLLER)
            .and_then(decode_controller)
            .ok_or(ReplayLaunchError::Unsupported)?,
        boot_seed: boot_entry(console, BOOT_SEED)
            .and_then(|bytes| bytes.try_into().ok())
            .map(u64::from_be_bytes)
            .ok_or(ReplayLaunchError::Unsupported)?,
    };
    let accessories = boot_entry(console, ACCESSORIES)
        .and_then(decode_accessories)
        .ok_or(ReplayLaunchError::Unsupported)?;
    let switches = match boot_entry(console, SWITCHES) {
        None => PcePadSwitches::default(),
        Some(bytes) => decode_switches(bytes).ok_or(ReplayLaunchError::Unsupported)?,
    };
    Ok((profile, accessories, switches))
}

fn decode_durable_images(console: &Row) -> Result<[Option<&[u8]>; 3], ReplayLaunchError> {
    let mut images = [None; 3];
    for image in &console.durable {
        let store = decode_save_role(&image.role).ok_or(ReplayLaunchError::Unsupported)?;
        if images[store as usize]
            .replace(image.bytes.as_slice())
            .is_some()
        {
            return Err(ReplayLaunchError::Unsupported);
        }
    }
    Ok(images)
}

fn finish_launch(
    mut session: PceSession,
    row: &SeatManifest,
    images: [Option<&[u8]>; 3],
    skip_bram: bool,
    switches: PcePadSwitches,
) -> Result<PceSession, ReplayLaunchError> {
    for store in PceSaveStore::ALL {
        if skip_bram && store == PceSaveStore::Bram {
            continue;
        }
        if let Some(bytes) = images[store as usize] {
            session
                .load_initial_save(store, bytes)
                .map_err(ReplayLaunchError::Save)?;
        }
    }
    if switches != PcePadSwitches::default() {
        session
            .set_pad_switches(switches)
            .map_err(|_| ReplayLaunchError::Unsupported)?;
    }
    let live = movie::seat_manifest(&mut session, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)?;
    Ok(session)
}

fn single_seat(movie: &BenchMovie) -> Result<&SeatManifest, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    Ok(row)
}

/// Power on the console that `movie` was made on, once its manifest agrees
/// with itself. See [`from_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_manifest`] refuses.
pub fn from_movie(
    movie: &BenchMovie,
    media: PceMedia<'_>,
) -> Result<PceSession, ReplayLaunchError> {
    from_manifest(single_seat(movie)?, media)
}

/// Power on the CD-ROM² console that `movie` was made on, once its manifest
/// agrees with itself. See [`from_cd_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_cd_manifest`] refuses.
pub fn from_cd_movie(
    movie: &BenchMovie,
    media: PceCdMedia<'_>,
) -> Result<PceSession, ReplayLaunchError> {
    from_cd_manifest(single_seat(movie)?, media)
}

/// Power on the `LaserActive` NEC PAC console that `movie` was made on, once
/// its manifest agrees with itself. See [`from_ld_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_ld_manifest`] refuses.
pub fn from_ld_movie(
    movie: &BenchMovie,
    media: PceLdMedia<'_>,
) -> Result<PceSession, ReplayLaunchError> {
    from_ld_manifest(single_seat(movie)?, media)
}

/// Power on the `HuCard` console that `row` describes.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, media or saves the console refuses, and a
/// console that is not the movie's in the end, naming the first difference.
pub fn from_manifest(
    row: &SeatManifest,
    media: PceMedia<'_>,
) -> Result<PceSession, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    if boot_entry(console, CD_UNIT).is_some()
        || boot_entry(console, CD_FIRMWARE_ROLE).is_some()
        || boot_entry(console, LD_VIDEO).is_some()
        || !console.firmware.is_empty()
    {
        return Err(ReplayLaunchError::Unsupported);
    }
    let (profile, accessories, switches) = decode_console_common(console)?;
    let images = decode_durable_images(console)?;
    let session =
        PceSession::boot_with_accessories(profile, media.rom, accessories, NonZeroU64::MIN)
            .map_err(ReplayLaunchError::Start)?;
    finish_launch(session, row, images, false, switches)
}

/// Power on the CD-ROM² console that `row` describes.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape (including `HuCard` or `LaserActive` NEC PAC),
/// media or saves the console refuses, and a console that is not the movie's
/// in the end, naming the first difference.
pub fn from_cd_manifest(
    row: &SeatManifest,
    media: PceCdMedia<'_>,
) -> Result<PceSession, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    if boot_entry(console, LD_VIDEO).is_some() {
        return Err(ReplayLaunchError::Unsupported);
    }
    let unit = boot_entry(console, CD_UNIT)
        .and_then(decode_cd_unit)
        .ok_or(ReplayLaunchError::Unsupported)?;
    let firmware = boot_entry(console, CD_FIRMWARE_ROLE)
        .and_then(decode_cd_firmware_role)
        .ok_or(ReplayLaunchError::Unsupported)?;
    let (profile, accessories, switches) = decode_console_common(console)?;
    let images = decode_durable_images(console)?;
    let bram: Option<&[u8; BRAM_LEN]> = match images[PceSaveStore::Bram as usize] {
        None => None,
        Some(bytes) => Some(
            bytes
                .try_into()
                .map_err(|_| ReplayLaunchError::Save(PceError::SaveImage))?,
        ),
    };
    let session = PceSession::boot_cd(
        profile,
        CdBoot {
            board: CdBoard { unit, firmware },
            firmware: media.firmware,
            discs: media.discs.to_vec().into_boxed_slice(),
            bram,
        },
        accessories,
        NonZeroU64::MIN,
    )
    .map_err(ReplayLaunchError::Start)?;
    finish_launch(session, row, images, bram.is_some(), switches)
}

/// Power on the `LaserActive` NEC PAC console that `row` describes from an
/// admitted [`MmiSet`].
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses rows of another shape, rows recorded without video (when
/// `ld_video` is `0`), CD-only rows (no bare `LdBootMedia` replay without
/// video), mismatched MMI sets, media or saves the console refuses, and a
/// console that is not the movie's in the end, naming the first difference.
pub fn from_ld_manifest(
    row: &SeatManifest,
    media: PceLdMedia<'_>,
) -> Result<PceSession, ReplayLaunchError> {
    ld_manifest_with(row, media, PceSession::boot_ld)
}

#[cfg(test)]
pub(crate) fn from_ld_movie_authored(
    region: top_core::pce::ld::NecPacRegion,
    movie: &BenchMovie,
    media: PceLdMedia<'_>,
) -> Result<PceSession, ReplayLaunchError> {
    let row = single_seat(movie)?;
    ld_manifest_with(row, media, |boot, accessories, instance, video| {
        PceSession::from_authored_ld(region, boot, accessories, instance, video)
    })
}

fn ld_manifest_with(
    row: &SeatManifest,
    media: PceLdMedia<'_>,
    boot_session: impl FnOnce(
        LdBoot<'_>,
        PceAccessories,
        NonZeroU64,
        Option<PceLdVideo>,
    ) -> Result<PceSession, PceError>,
) -> Result<PceSession, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    if boot_entry(console, CD_UNIT) != Some(&[encode_cd_unit(CdUnit::Duo)])
        || boot_entry(console, CD_FIRMWARE_ROLE)
            != Some(&[encode_cd_firmware_role(FirmwareRole::NecPac)])
    {
        return Err(ReplayLaunchError::Unsupported);
    }
    match boot_entry(console, LD_VIDEO) {
        Some([1]) => {}
        Some([0]) => {
            return Err(ReplayLaunchError::Mismatch(Mismatch::Boot(LD_VIDEO.into())));
        }
        _ => return Err(ReplayLaunchError::Unsupported),
    }
    let has_side = console.media.iter().any(|medium| medium.role == LD_SIDE);
    let has_disc = console.media.iter().any(|medium| medium.role == DISC);
    if !has_side || has_disc {
        return Err(ReplayLaunchError::Unsupported);
    }
    if media.mmi.system == LdSystem::MegaLd
        || media
            .mmi
            .sides()
            .iter()
            .any(|side| side.video.dimensions() != (910, 525))
    {
        return Err(ReplayLaunchError::Start(PceError::LdMediaInvalid));
    }
    let (_profile, accessories, switches) = decode_console_common(console)?;
    let images = decode_durable_images(console)?;
    let video = Arc::clone(&media.mmi);
    let video: PceLdVideo = Arc::new(move |slot, index| {
        let side = video.sides().get(usize::from(slot))?;
        Some(mmi::decode(side, index).ok()?.pixels.into())
    });
    let session = boot_session(
        LdBoot {
            firmware: Some(media.firmware),
            hucard: media.hucard,
            media: LdBootMedia::LaserDisc(ld::sides_from_mmi(&media.mmi).into_boxed_slice()),
        },
        accessories,
        NonZeroU64::MIN,
        Some(video),
    )
    .map_err(ReplayLaunchError::Start)?;
    finish_launch(session, row, images, false, switches)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom(fill: u8) -> Vec<u8> {
        let mut rom = vec![fill; 0x8000];
        rom[..3].copy_from_slice(&[0x4c, 0x00, 0xe0]);
        rom[0x7ffe..].copy_from_slice(&0xe000u16.to_le_bytes());
        rom
    }

    fn row(session: &mut PceSession) -> SeatManifest {
        movie::seat_manifest(session, "pce", &[]).unwrap()
    }

    fn refused(row: &SeatManifest, rom: &[u8]) -> Mismatch {
        match from_manifest(row, PceMedia { rom }) {
            Err(ReplayLaunchError::Mismatch(mismatch)) => mismatch,
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("another console was accepted"),
        }
    }

    #[test]
    fn the_row_rebuilds_profile_accessories_save_and_switches() {
        let bytes = rom(0);
        let profile = PceProfile {
            base: PceBase::TurboGrafx16,
            region: PceRegion::UnitedStates,
            revision: PceRevision::Huc6280A,
            mapper: PceMapper::TennokoeBank,
            controller: PceController::TurboTap([
                PceDevice::AvenuePad3,
                PceDevice::AvenuePad6,
                PceDevice::Mouse,
                PceDevice::Pad,
                PceDevice::Empty,
            ]),
            boot_seed: 0x0123_4567_89ab_cdef,
        };
        let accessories = PceAccessories {
            tennokoe2: true,
            memory_base: true,
        };
        let switches = PcePadSwitches {
            turbo: [PceTurbo::Fast, PceTurbo::Slow],
            avenue3: PcePad3Switch::Run,
            avenue6: PcePad6Mode::SixButton,
        };
        let mut session =
            PceSession::boot_with_accessories(profile, &bytes, accessories, NonZeroU64::MIN)
                .unwrap();
        let mut bram = session.primary_save(PceSaveStore::Bram).unwrap().to_vec();
        bram[0x40] = 0x5a;
        session
            .load_initial_save(PceSaveStore::Bram, &bram)
            .unwrap();
        session.set_pad_switches(switches).unwrap();

        let manifest = row(&mut session);
        assert_eq!(manifest.consoles[0].media[0].role, HUCARD);
        assert_eq!(manifest.consoles[0].durable.len(), 1);
        assert_eq!(manifest.consoles[0].durable[0].role, BRAM);
        assert!(manifest.consoles[0].boot.iter().any(|(k, _)| k == SWITCHES));

        let rebuilt = from_manifest(&manifest, PceMedia { rom: &bytes }).unwrap();
        assert_eq!(rebuilt.profile(), profile);
        assert_eq!(rebuilt.accessories(), accessories);
        assert_eq!(rebuilt.pad_switches(), switches);
        assert_eq!(
            rebuilt.primary_save(PceSaveStore::Bram),
            Some(bram.as_slice())
        );
    }

    #[test]
    fn default_switches_and_pristine_saves_are_omitted() {
        let bytes = rom(0);
        let mut session = PceSession::boot(PceProfile::default(), &bytes, NonZeroU64::MIN).unwrap();
        let manifest = row(&mut session);
        assert!(manifest.consoles[0].durable.is_empty());
        assert!(manifest.consoles[0].boot.iter().all(|(k, _)| k != SWITCHES));
        let rebuilt = from_manifest(&manifest, PceMedia { rom: &bytes }).unwrap();
        assert_eq!(rebuilt.profile(), PceProfile::default());
        assert_eq!(rebuilt.pad_switches(), PcePadSwitches::default());
    }

    #[test]
    fn a_row_that_is_not_this_console_is_named_or_refused() {
        let bytes = rom(0);
        let mut session = PceSession::boot(PceProfile::default(), &bytes, NonZeroU64::MIN).unwrap();
        let stock = row(&mut session);

        assert_eq!(refused(&stock, &rom(1)), Mismatch::Medium(HUCARD.into()));

        let mut other = stock.clone();
        other.law.epoch += 1;
        assert_eq!(refused(&other, &bytes), Mismatch::Epoch(other.law.epoch));

        let mut other = stock.clone();
        other.consoles[0].boot.push(("extra".into(), vec![1]));
        assert_eq!(refused(&other, &bytes), Mismatch::Boot("extra".into()));

        let damages: [fn(&mut Row); 4] = [
            |c| c.boot[0].1[0] = 9,
            |c| c.boot[4].1 = vec![9],
            |c| c.boot.clear(),
            |c| c.boot.push((SWITCHES.into(), vec![9, 0, 0, 0])),
        ];
        for damage in damages {
            let mut other = stock.clone();
            damage(&mut other.consoles[0]);
            assert!(matches!(
                from_manifest(&other, PceMedia { rom: &bytes }),
                Err(ReplayLaunchError::Unsupported)
            ));
        }
    }

    fn synthetic_disc(marker: u8) -> CdMedia {
        let track = top_core::CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        };
        let mut sectors = vec![
            top_core::CdSector {
                raw: [0; 2352],
                subcode: [0; 96],
            };
            151
        ];
        sectors[150].raw[0] = marker;
        CdMedia::new(Box::new([track]), 151)
            .unwrap()
            .with_sectors(sectors.into_boxed_slice())
            .unwrap()
    }

    #[test]
    fn cd_row_rebuilds_board_discs_firmware_bram_and_switches() {
        let firmware = vec![0; 0x4_0000];
        let discs = [synthetic_disc(1), synthetic_disc(2)];
        let bram = [0x5a; BRAM_LEN];
        let switches = PcePadSwitches {
            turbo: [PceTurbo::Fast, PceTurbo::Slow],
            avenue3: PcePad3Switch::Run,
            avenue6: PcePad6Mode::SixButton,
        };
        let profile = PceProfile {
            controller: PceController::TurboTap([
                PceDevice::AvenuePad3,
                PceDevice::AvenuePad6,
                PceDevice::Empty,
                PceDevice::Empty,
                PceDevice::Empty,
            ]),
            ..PceProfile::default()
        };
        let board = CdBoard {
            unit: CdUnit::Duo,
            firmware: FirmwareRole::ArcadeDuo,
        };
        let mut cd = PceSession::boot_cd(
            profile,
            CdBoot {
                board,
                firmware: &firmware,
                discs: discs.to_vec().into_boxed_slice(),
                bram: Some(&bram),
            },
            PceAccessories::default(),
            NonZeroU64::MIN,
        )
        .unwrap();
        cd.set_pad_switches(switches).unwrap();

        let manifest = row(&mut cd);
        assert_eq!(manifest.consoles[0].media.len(), 2);
        assert_eq!(manifest.consoles[0].media[0].role, DISC);
        assert_eq!(
            manifest.consoles[0].media[0].scheme,
            DigestScheme::Fingerprint
        );
        assert_eq!(manifest.consoles[0].firmware.len(), 1);
        assert_eq!(manifest.consoles[0].firmware[0].role, FIRMWARE);
        assert_eq!(manifest.consoles[0].durable.len(), 1);
        assert_eq!(manifest.consoles[0].durable[0].role, BRAM);
        assert!(manifest.consoles[0].boot.iter().any(|(k, _)| k == CD_UNIT));
        assert!(
            manifest.consoles[0]
                .boot
                .iter()
                .any(|(k, _)| k == CD_FIRMWARE_ROLE)
        );

        let rebuilt = from_cd_manifest(
            &manifest,
            PceCdMedia {
                firmware: &firmware,
                discs: &discs,
            },
        )
        .unwrap();
        assert_eq!(rebuilt.cd_board(), Some(board));
        assert_eq!(rebuilt.profile(), profile);
        assert_eq!(rebuilt.pad_switches(), switches);
        assert_eq!(
            rebuilt.primary_save(PceSaveStore::Bram),
            Some(bram.as_slice())
        );
    }

    #[test]
    fn cd_row_refuses_mismatched_media_and_cross_launch() {
        let firmware = vec![0; 0x4_0000];
        let discs = [synthetic_disc(1), synthetic_disc(2)];
        let board = CdBoard {
            unit: CdUnit::Duo,
            firmware: FirmwareRole::ArcadeDuo,
        };
        let mut cd = PceSession::boot_cd(
            PceProfile::default(),
            CdBoot {
                board,
                firmware: &firmware,
                discs: discs.to_vec().into_boxed_slice(),
                bram: None,
            },
            PceAccessories::default(),
            NonZeroU64::MIN,
        )
        .unwrap();
        let manifest = row(&mut cd);

        let mut other_firmware = firmware.clone();
        other_firmware[0] = 0xff;
        assert!(matches!(
            from_cd_manifest(
                &manifest,
                PceCdMedia {
                    firmware: &other_firmware,
                    discs: &discs,
                },
            ),
            Err(ReplayLaunchError::Mismatch(Mismatch::Firmware(role))) if role == FIRMWARE
        ));
        assert!(matches!(
            from_cd_manifest(
                &manifest,
                PceCdMedia {
                    firmware: &firmware,
                    discs: &[synthetic_disc(1), synthetic_disc(9)],
                },
            ),
            Err(ReplayLaunchError::Mismatch(Mismatch::Medium(role))) if role == DISC
        ));
        assert!(matches!(
            from_manifest(&manifest, PceMedia { rom: &firmware }),
            Err(ReplayLaunchError::Unsupported)
        ));
        let hucard_bytes = rom(0);
        let mut hucard =
            PceSession::boot(PceProfile::default(), &hucard_bytes, NonZeroU64::MIN).unwrap();
        assert!(matches!(
            from_cd_manifest(
                &row(&mut hucard),
                PceCdMedia {
                    firmware: &firmware,
                    discs: &discs,
                },
            ),
            Err(ReplayLaunchError::Unsupported)
        ));
    }

    fn synth_mmi(system: &str) -> (tempfile::TempDir, Arc<MmiSet>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nec-pac-manifest.mmi");
        let mut spec = top_mmi_synth::MmiSpec::two_side_reversed_cav_clv();
        system.clone_into(&mut spec.system);
        top_mmi_synth::write_mmi_to_path(&path, &spec).unwrap();
        let set = Arc::new(MmiSet::open(&path, dir.path()).unwrap());
        (dir, set)
    }

    fn ld_manifest_stub(has_video: bool, with_disc: bool) -> SeatManifest {
        let bytes = rom(0);
        let mut hucard = PceSession::boot(PceProfile::default(), &bytes, NonZeroU64::MIN).unwrap();
        let mut stub = row(&mut hucard);
        let console = &mut stub.consoles[0];
        console.media = if with_disc {
            vec![Medium {
                role: DISC.into(),
                scheme: DigestScheme::Fingerprint,
                digest: [1; 32],
                size: 100,
            }]
        } else {
            vec![Medium {
                role: LD_SIDE.into(),
                scheme: DigestScheme::Fingerprint,
                digest: [2; 32],
                size: 200,
            }]
        };
        console.firmware = vec![Medium {
            role: FIRMWARE.into(),
            scheme: DigestScheme::Sha256,
            digest: [3; 32],
            size: top_core::pce::ld::NEC_PAC_BIOS_LEN as u64,
        }];
        console
            .boot
            .push((CD_UNIT.into(), vec![encode_cd_unit(CdUnit::Duo)]));
        console.boot.push((
            CD_FIRMWARE_ROLE.into(),
            vec![encode_cd_firmware_role(FirmwareRole::NecPac)],
        ));
        console
            .boot
            .push((LD_VIDEO.into(), vec![u8::from(has_video)]));
        stub
    }

    #[test]
    fn ld_manifest_rejects_missing_video_cd_rows_and_cross_launch() {
        let firmware = vec![0; top_core::pce::ld::NEC_PAC_BIOS_LEN];
        let (_dir, ldrom2) = synth_mmi("LDROM2");
        let media = PceLdMedia {
            firmware: &firmware,
            mmi: ldrom2,
            hucard: None,
        };

        // CD launcher refuses NecPac role discriminant (13) and ld_video rows.
        assert!(
            decode_cd_firmware_role(&[encode_cd_firmware_role(FirmwareRole::NecPac)]).is_none()
        );
        let ld_row = ld_manifest_stub(true, false);
        assert!(matches!(
            from_cd_manifest(
                &ld_row,
                PceCdMedia {
                    firmware: &firmware,
                    discs: &[synthetic_disc(1)],
                },
            ),
            Err(ReplayLaunchError::Unsupported)
        ));
        assert!(matches!(
            from_manifest(&ld_row, PceMedia { rom: &firmware }),
            Err(ReplayLaunchError::Unsupported)
        ));

        // LD launcher refuses a recording made without video when given an MmiSet.
        let no_video = ld_manifest_stub(false, false);
        assert!(matches!(
            from_ld_manifest(&no_video, media.clone()),
            Err(ReplayLaunchError::Mismatch(Mismatch::Boot(key))) if key == LD_VIDEO
        ));

        // LD launcher refuses CD-only rows (no bare LdBootMedia replay without video).
        let cd_row = ld_manifest_stub(true, true);
        assert!(matches!(
            from_ld_manifest(&cd_row, media.clone()),
            Err(ReplayLaunchError::Unsupported)
        ));

        // Mega LD MMI sets are rejected for the NEC PAC.
        let (_mega_dir, mega_ld) = synth_mmi("MegaLD");
        assert!(matches!(
            from_ld_manifest(
                &ld_row,
                PceLdMedia {
                    firmware: &firmware,
                    mmi: mega_ld,
                    hucard: None,
                },
            ),
            Err(ReplayLaunchError::Start(PceError::LdMediaInvalid))
        ));

        // Synthetic zeroed firmware is rejected by identify_nec_pac.
        assert!(matches!(
            from_ld_manifest(&ld_row, media),
            Err(ReplayLaunchError::Start(PceError::LdFirmwareInvalid))
        ));
    }
}
