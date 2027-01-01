// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 content, firmware and confirmed saves preflight for headless hosts,
//! and the row of an Atari 7800 in the manifest of a movie (ADR-0042 §2.4,
//! "The manifest is also the recipe").
//!
//! | Part | Content |
//! | --- | --- |
//! | `media` `cartridge` | stripped payload as loaded (SHA-256); for synthetic test fixtures, the fixture id as a fingerprint of size 0 |
//! | `media` `bupchip` | optional `BupChip` music pack identity (fingerprint) |
//! | `firmware` `bios` | stock console BIOS image (SHA-256) when non-empty |
//! | `firmware` `hsc_rom` | optional High Score Cartridge firmware (SHA-256) |
//! | `durable` `battery` | initial cartridge battery RAM bytes when present and non-empty |
//! | `durable` `hsc` | initial High Score Cartridge / XM SRAM bytes when present and non-empty |
//! | `durable` `eeprom` | initial right-jack SaveKey / AtariVox EEPROM bytes when present and non-empty |
//! | `boot` `region` | 1 byte: `0` NTSC, `1` PAL |
//! | `boot` `difficulty` | 2 bytes: left then right difficulty switch at power-on (`1` = A, `0` = B) |
//! | `boot` `seed` | 8 bytes: big-endian power-on seed (`u64`) |
//! | `boot` `board` | 15 bytes: mapper, `$4000` window kind, RAM decode, RAM capacity (`u32` BE), RAM battery, bankset, POKEY, YM2151, IRQ flags, expansion, left controller code, right controller code |
//! | `boot` `compat_2600` | optional ASCII id of the Atari 2600 cartridge scheme (`Scheme::id`) when running a 2600 cartridge in compatibility mode |
//! | `boot` `forced_standard` | optional byte `1` when a compatibility-mode cartridge forced its television standard |
//! | `boot` `fixture` | optional `dma` or `compat` marker, only for synthetic `a7800-bench` / test fixtures |
//! | `entries` | jack options (`a7800_port_1`, `a7800_port_2`), presentation options, run-ahead, and any active RAM cheats or unlisted integrity classes |

use sha2::{Digest as _, Sha256};
use std::{
    fmt, fs, io,
    num::{NonZeroU8, NonZeroU64},
    path::{Path, PathBuf},
};
use top_content::firmware::{Folder, Slot};
use top_core::{
    a2600::Scheme as A2600Scheme,
    a7800::{A7800TimingProfile, BiosRole, HscMedia, SaveMedia, cartridge_battery_key},
    cartridge::a7800::Irq,
};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionValue};
use top_session::{
    A2600Settings, A7800Session,
    a7800::{
        A7800ManifestData, A7800ManifestSource, FRAME_CUT, Presentation, battery_filename,
        debug::symbols::A7800Symbols, eeprom_filename, hsc_filename,
    },
};
use top_workbench::{
    BenchMovie, Console as Row, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw,
    SeatManifest,
};

pub use top_core::a7800::PowerOnError;
pub use top_core::cartridge::a7800::{
    BoardChoice, BoardConfig, Controller, Expansion, Image, Mapper, Pokey, Ram, RamDecode, Region,
    Resolution, ResolveError, Window, resolve, resolve_with_expansion, resolve_with_music,
};
pub use top_session::a7800::{
    A7800_PORT_KEYS, A7800Artifact, ARTIFACT_KEY, CROP_KEY, Crop, LaunchError, PALETTE_KEY,
    PowerOn, RUN_AHEAD_KEY, a7800_controller_choice,
};

use crate::{
    Clock, FrameReceiver, Runtime, RuntimeOptions,
    driver::{AuxiliarySave, SavePath},
    movie::{self, BadManifest, Mismatch},
};

mod music;
pub use music::{cartridge_music, cdf_board, needs_music};
pub use top_core::a7800::bupchip::Music;

/// Names in the manifest of an Atari 7800. They are part of the movie format.
pub const CARTRIDGE: &str = "cartridge";
pub const BUPCHIP: &str = "bupchip";
pub const BIOS: &str = "bios";
pub const HSC_ROM: &str = "hsc_rom";
pub const BATTERY: &str = "battery";
pub const HSC: &str = "hsc";
pub const EEPROM: &str = "eeprom";
pub const REGION: &str = "region";
pub const DIFFICULTY: &str = "difficulty";
pub const SEED: &str = "seed";
pub const BOARD: &str = "board";
pub const COMPAT_2600: &str = "compat_2600";
pub const FORCED_STANDARD: &str = "forced_standard";
pub const FIXTURE: &str = "fixture";

/// The files the host found for a movie.
#[derive(Clone, Copy, Default)]
pub struct A7800Media<'a> {
    /// The cartridge file (`.a78` or stripped payload, or a raw 2600 payload
    /// in compatibility mode).
    pub cartridge: &'a [u8],
    /// The stock console BIOS image matching the movie's region.
    pub bios: &'a [u8],
    /// The High Score Cartridge firmware, when the movie names one.
    pub hsc_rom: Option<&'a [u8]>,
    /// The `BupChip` music data, when the movie names one.
    pub bupchip: Option<&'a Music>,
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe a launchable single Atari 7800 console.
    Unsupported,
    /// The cartridge could not be resolved against the movie's board.
    Content(ResolveError),
    /// The console refused to power on.
    Launch(LaunchError),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The console was built and is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie is not of a single Atari 7800 console"),
            Self::Content(error) => write!(f, "Atari 7800 content: {error}"),
            Self::Launch(error) => error.fmt(f),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

const fn region_byte(region: Region) -> u8 {
    match region {
        Region::Ntsc => 0,
        Region::Pal => 1,
    }
}

const fn byte_region(byte: u8) -> Option<Region> {
    match byte {
        0 => Some(Region::Ntsc),
        1 => Some(Region::Pal),
        _ => None,
    }
}

const fn controller_byte(controller: Controller) -> u8 {
    match controller {
        Controller::None => 0,
        Controller::ProLine => 1,
        Controller::LightGun => 2,
        Controller::Paddles => 3,
        Controller::Trackball => 4,
        Controller::Joystick => 5,
        Controller::Driving => 6,
        Controller::Keypad => 7,
        Controller::StMouse => 8,
        Controller::AmigaMouse => 9,
        Controller::AtariVox => 10,
        Controller::Snes2Atari => 11,
        Controller::Mega7800 => 12,
    }
}

const fn byte_controller(byte: u8) -> Option<Controller> {
    match byte {
        0 => Some(Controller::None),
        1 => Some(Controller::ProLine),
        2 => Some(Controller::LightGun),
        3 => Some(Controller::Paddles),
        4 => Some(Controller::Trackball),
        5 => Some(Controller::Joystick),
        6 => Some(Controller::Driving),
        7 => Some(Controller::Keypad),
        8 => Some(Controller::StMouse),
        9 => Some(Controller::AmigaMouse),
        10 => Some(Controller::AtariVox),
        11 => Some(Controller::Snes2Atari),
        12 => Some(Controller::Mega7800),
        _ => None,
    }
}

const fn mapper_byte(mapper: Mapper) -> u8 {
    match mapper {
        Mapper::Linear => 0,
        Mapper::SuperGame => 1,
        Mapper::Absolute => 2,
        Mapper::Activision => 3,
        Mapper::Souper => 4,
    }
}

const fn byte_mapper(byte: u8) -> Option<Mapper> {
    match byte {
        0 => Some(Mapper::Linear),
        1 => Some(Mapper::SuperGame),
        2 => Some(Mapper::Absolute),
        3 => Some(Mapper::Activision),
        4 => Some(Mapper::Souper),
        _ => None,
    }
}

const fn ram_decode_byte(decode: RamDecode) -> u8 {
    match decode {
        RamDecode::Full => 0,
        RamDecode::HighHalf => 1,
        RamDecode::MirrorA8 => 2,
        RamDecode::MirrorA8Low4K => 3,
        RamDecode::MasterSelected => 4,
        RamDecode::LatchSelected => 5,
        RamDecode::SouperPaged => 6,
    }
}

const fn byte_ram_decode(byte: u8) -> Option<RamDecode> {
    match byte {
        0 => Some(RamDecode::Full),
        1 => Some(RamDecode::HighHalf),
        2 => Some(RamDecode::MirrorA8),
        3 => Some(RamDecode::MirrorA8Low4K),
        4 => Some(RamDecode::MasterSelected),
        5 => Some(RamDecode::LatchSelected),
        6 => Some(RamDecode::SouperPaged),
        _ => None,
    }
}

const fn pokey_byte(pokey: Pokey) -> u8 {
    match pokey {
        Pokey::None => 0,
        Pokey::At0440 => 1,
        Pokey::At0450 => 2,
        Pokey::Dual0440And0450 => 3,
        Pokey::At0800 => 4,
        Pokey::At4000 => 5,
    }
}

const fn byte_pokey(byte: u8) -> Option<Pokey> {
    match byte {
        0 => Some(Pokey::None),
        1 => Some(Pokey::At0440),
        2 => Some(Pokey::At0450),
        3 => Some(Pokey::Dual0440And0450),
        4 => Some(Pokey::At0800),
        5 => Some(Pokey::At4000),
        _ => None,
    }
}

const fn expansion_byte(expansion: Expansion) -> u8 {
    match expansion {
        Expansion::None => 0,
        Expansion::HighScore => 1,
        Expansion::Xm => 2,
    }
}

const fn byte_expansion(byte: u8) -> Option<Expansion> {
    match byte {
        0 => Some(Expansion::None),
        1 => Some(Expansion::HighScore),
        2 => Some(Expansion::Xm),
        _ => None,
    }
}

const fn flag_byte(value: bool) -> u8 {
    if value { 1 } else { 0 }
}

const fn byte_flag(byte: u8) -> Option<bool> {
    match byte {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn encode_board(board: BoardConfig) -> [u8; 15] {
    let mut bytes = [
        mapper_byte(board.mapper),
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        flag_byte(board.bankset),
        pokey_byte(board.pokey),
        flag_byte(board.ym2151),
        flag_byte(board.irq.pokey_1)
            | (flag_byte(board.irq.pokey_2) << 1)
            | (flag_byte(board.irq.ym2151) << 2),
        expansion_byte(board.expansion),
        controller_byte(board.controllers[0]),
        controller_byte(board.controllers[1]),
    ];
    bytes[1] = match board.window {
        Window::Unclaimed => 0,
        Window::ExRom => 1,
        Window::ExFix => 2,
        Window::Ram(ram) => {
            bytes[2] = ram_decode_byte(ram.decode);
            bytes[3..7].copy_from_slice(&ram.capacity.to_be_bytes());
            bytes[7] = flag_byte(ram.battery);
            3
        }
    };
    bytes
}

fn decode_board(bytes: &[u8], region: Region) -> Option<BoardConfig> {
    let bytes: &[u8; 15] = bytes.try_into().ok()?;
    let mapper = byte_mapper(bytes[0])?;
    let window = match bytes[1] {
        0..=2 => {
            if bytes[2..8] != [0; 6] {
                return None;
            }
            match bytes[1] {
                0 => Window::Unclaimed,
                1 => Window::ExRom,
                _ => Window::ExFix,
            }
        }
        3 => Window::Ram(Ram {
            decode: byte_ram_decode(bytes[2])?,
            capacity: u32::from_be_bytes([bytes[3], bytes[4], bytes[5], bytes[6]]),
            battery: byte_flag(bytes[7])?,
        }),
        _ => return None,
    };
    let irq = bytes[11];
    if irq & !0b111 != 0 {
        return None;
    }
    Some(BoardConfig {
        mapper,
        window,
        bankset: byte_flag(bytes[8])?,
        pokey: byte_pokey(bytes[9])?,
        ym2151: byte_flag(bytes[10])?,
        irq: Irq {
            pokey_1: irq & 1 != 0,
            pokey_2: irq & 2 != 0,
            ym2151: irq & 4 != 0,
        },
        expansion: byte_expansion(bytes[12])?,
        controllers: [byte_controller(bytes[13])?, byte_controller(bytes[14])?],
        region,
    })
}

pub(crate) fn replay_law(session: &A7800Session) -> ReplayLaw {
    ReplayLaw {
        core: "a7800".into(),
        profile: "exact".into(),
        epoch: session.behaviour_epoch(),
        schema: session.schema_digest(),
        field_cut: FRAME_CUT,
    }
}

pub(crate) fn console(data: &A7800ManifestData<'_>) -> Row {
    let sha_medium = |role: &str, bytes: &[u8]| Medium {
        role: role.into(),
        scheme: DigestScheme::Sha256,
        digest: Sha256::digest(bytes).into(),
        size: bytes.len() as u64,
    };
    let mut media = vec![match data.source {
        A7800ManifestSource::Fixture { id, .. } => Medium {
            role: CARTRIDGE.into(),
            scheme: DigestScheme::Fingerprint,
            digest: id,
            size: 0,
        },
        A7800ManifestSource::Cartridge | A7800ManifestSource::Compat2600 { .. } => {
            sha_medium(CARTRIDGE, data.payload)
        }
    }];
    if let Some((digest, size)) = data.bupchip {
        media.push(Medium {
            role: BUPCHIP.into(),
            scheme: DigestScheme::Fingerprint,
            digest,
            size,
        });
    }
    let mut firmware = Vec::new();
    if !data.bios.is_empty() {
        firmware.push(sha_medium(BIOS, data.bios));
    }
    if let Some(hsc_rom) = data.hsc_rom.filter(|bytes| !bytes.is_empty()) {
        firmware.push(sha_medium(HSC_ROM, hsc_rom));
    }
    let durable = [
        (BATTERY, data.battery),
        (HSC, data.hsc),
        (EEPROM, data.eeprom),
    ]
    .into_iter()
    .filter_map(|(role, bytes)| {
        let bytes = bytes.filter(|bytes| !bytes.is_empty())?;
        Some(DurableImage {
            role: role.into(),
            sha256: Sha256::digest(bytes).into(),
            bytes: bytes.to_vec(),
        })
    })
    .collect();
    let mut boot = vec![
        (
            REGION.into(),
            vec![region_byte(data.config.cartridge.region)],
        ),
        (
            DIFFICULTY.into(),
            vec![
                flag_byte(data.config.left_difficulty_a),
                flag_byte(data.config.right_difficulty_a),
            ],
        ),
        (SEED.into(), data.config.seed.to_be_bytes().to_vec()),
        (BOARD.into(), encode_board(data.config.cartridge).to_vec()),
    ];
    match data.source {
        A7800ManifestSource::Compat2600 {
            scheme,
            forced_standard,
        } => {
            boot.push((COMPAT_2600.into(), scheme.id().as_bytes().to_vec()));
            if forced_standard {
                boot.push((FORCED_STANDARD.into(), vec![1]));
            }
        }
        A7800ManifestSource::Fixture { name, .. } => {
            boot.push((FIXTURE.into(), name.to_vec()));
        }
        A7800ManifestSource::Cartridge => {}
    }
    Row {
        name: "a7800".into(),
        media,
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
    media: A7800Media<'_>,
) -> Result<A7800Session, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    from_manifest(row, media)
}

/// Power on the console that `row` describes, using the supplied `media`
/// images. Everything that binds comes from the manifest; the session keeps
/// its durable memory to itself.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, synthetic fixture rows, mismatched firmware
/// or music images, content the resolver refuses, and a console that is not
/// the movie's in the end, naming the first difference.
pub fn from_manifest(
    row: &SeatManifest,
    media: A7800Media<'_>,
) -> Result<A7800Session, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let parsed = parse_manifest_boot(console)?;
    let durable = parse_durable(console)?;
    let hsc_rom = check_manifest_firmware(console, media)?;
    let bupchip = check_manifest_bupchip(console, media.bupchip)?;

    let mut session = if let Some(scheme) = parsed.compat_scheme {
        if durable.battery.is_some()
            || durable.hsc.is_some()
            || hsc_rom.is_some()
            || bupchip.is_some()
        {
            return Err(ReplayLaunchError::Unsupported);
        }
        let settings = compat_settings(
            scheme,
            parsed.region,
            parsed.board.controllers,
            parsed.seed,
            parsed.difficulty_a,
            parsed.forced_standard,
        )?;
        A7800Session::boot_2600_cart(
            settings,
            media.cartridge,
            media.bios,
            durable.eeprom,
            false,
            NonZeroU64::MIN,
        )
        .map_err(ReplayLaunchError::Launch)?
    } else {
        let resolved = resolve_with_music(
            media.cartridge,
            BoardChoice::Explicit(parsed.board),
            Some(parsed.board.expansion),
            bupchip.is_some(),
        )
        .map_err(ReplayLaunchError::Content)?;
        A7800Session::boot_with_saves(
            &resolved,
            PowerOn {
                seed: parsed.seed,
                difficulty_a: parsed.difficulty_a,
            },
            (!media.bios.is_empty()).then_some(media.bios),
            durable.battery,
            SaveMedia {
                hsc: HscMedia {
                    rom: hsc_rom,
                    sram: durable.hsc,
                },
                eeprom: durable.eeprom,
                bupchip,
            },
            top_cheats::Patches::new(),
            NonZeroU64::MIN,
        )
        .map_err(ReplayLaunchError::Launch)?
    };
    let live = movie::seat_manifest(&mut session, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)?;
    Ok(session)
}

/// The music of a movie's cartridge, from its file at `path` or next to it.
/// The board that plays it is the recorded one, because the file alone does not
/// always name it. `None` for a movie without music.
pub(super) fn manifest_music(
    row: &SeatManifest,
    image: &[u8],
    path: Option<&Path>,
) -> Result<Option<Music>, String> {
    let [console] = &row.consoles[..] else {
        return Ok(None);
    };
    let Ok(boot) = parse_manifest_boot(console) else {
        return Ok(None);
    };
    if !console.media.iter().any(|medium| medium.role == BUPCHIP) {
        return Ok(None);
    }
    let choice = BoardChoice::Explicit(boot.board);
    cartridge_music(image, choice, Some(boot.board.expansion), path)
}

struct ManifestBoot {
    region: Region,
    difficulty_a: [bool; 2],
    seed: u64,
    board: BoardConfig,
    compat_scheme: Option<A2600Scheme>,
    forced_standard: bool,
}

fn parse_manifest_boot(console: &Row) -> Result<ManifestBoot, ReplayLaunchError> {
    let boot = |key: &str| {
        console
            .boot
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_slice())
    };
    if boot(FIXTURE).is_some() {
        return Err(ReplayLaunchError::Unsupported);
    }
    let region = match boot(REGION) {
        Some(&[byte]) => byte_region(byte).ok_or(ReplayLaunchError::Unsupported)?,
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let difficulty_a = match boot(DIFFICULTY) {
        Some(&[left, right]) => [
            byte_flag(left).ok_or(ReplayLaunchError::Unsupported)?,
            byte_flag(right).ok_or(ReplayLaunchError::Unsupported)?,
        ],
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let seed = boot(SEED)
        .and_then(|bytes| <[u8; 8]>::try_from(bytes).ok())
        .map(u64::from_be_bytes)
        .ok_or(ReplayLaunchError::Unsupported)?;
    let board = boot(BOARD)
        .and_then(|bytes| decode_board(bytes, region))
        .ok_or(ReplayLaunchError::Unsupported)?;
    let compat_scheme = match boot(COMPAT_2600) {
        None => None,
        Some(bytes) => {
            let id = std::str::from_utf8(bytes).map_err(|_| ReplayLaunchError::Unsupported)?;
            Some(A2600Scheme::from_id(id).ok_or(ReplayLaunchError::Unsupported)?)
        }
    };
    let forced_standard = match boot(FORCED_STANDARD) {
        None => false,
        Some([1]) if compat_scheme.is_some() => true,
        Some(_) => return Err(ReplayLaunchError::Unsupported),
    };
    Ok(ManifestBoot {
        region,
        difficulty_a,
        seed,
        board,
        compat_scheme,
        forced_standard,
    })
}

#[derive(Default)]
struct ManifestDurable<'a> {
    battery: Option<&'a [u8]>,
    hsc: Option<&'a [u8]>,
    eeprom: Option<&'a [u8]>,
}

fn parse_durable(console: &Row) -> Result<ManifestDurable<'_>, ReplayLaunchError> {
    let mut durable = ManifestDurable::default();
    for image in &console.durable {
        let slot = match image.role.as_str() {
            BATTERY => &mut durable.battery,
            HSC => &mut durable.hsc,
            EEPROM => &mut durable.eeprom,
            _ => return Err(ReplayLaunchError::Unsupported),
        };
        if slot.is_some() {
            return Err(ReplayLaunchError::Unsupported);
        }
        *slot = Some(image.bytes.as_slice());
    }
    Ok(durable)
}

fn check_manifest_firmware<'a>(
    console: &Row,
    media: A7800Media<'a>,
) -> Result<Option<&'a [u8]>, ReplayLaunchError> {
    let matches = |role: &str, bytes: &[u8]| {
        let Some(expected) = console.firmware.iter().find(|medium| medium.role == role) else {
            return Ok(());
        };
        let digest: [u8; 32] = Sha256::digest(bytes).into();
        if expected.scheme == DigestScheme::Sha256
            && expected.digest == digest
            && expected.size == bytes.len() as u64
        {
            Ok(())
        } else {
            Err(ReplayLaunchError::Mismatch(Mismatch::Firmware(role.into())))
        }
    };
    matches(BIOS, media.bios)?;
    if console.firmware.iter().any(|medium| medium.role == HSC_ROM) {
        let bytes = media
            .hsc_rom
            .ok_or_else(|| ReplayLaunchError::Mismatch(Mismatch::Firmware(HSC_ROM.into())))?;
        matches(HSC_ROM, bytes)?;
        Ok(Some(bytes))
    } else {
        Ok(None)
    }
}

fn check_manifest_bupchip<'a>(
    console: &Row,
    bupchip: Option<&'a Music>,
) -> Result<Option<&'a Music>, ReplayLaunchError> {
    let Some(expected) = console.media.iter().find(|m| m.role == BUPCHIP) else {
        return Ok(None);
    };
    let music =
        bupchip.ok_or_else(|| ReplayLaunchError::Mismatch(Mismatch::Medium(BUPCHIP.into())))?;
    let (digest, size) = music.identity();
    if expected.scheme == DigestScheme::Fingerprint
        && expected.digest == digest
        && expected.size == size
    {
        Ok(Some(music))
    } else {
        Err(ReplayLaunchError::Mismatch(Mismatch::Medium(
            BUPCHIP.into(),
        )))
    }
}

fn compat_settings(
    scheme: A2600Scheme,
    region: Region,
    controllers: [Controller; 2],
    seed: u64,
    difficulty_a: [bool; 2],
    forced_standard: bool,
) -> Result<A2600Settings, ReplayLaunchError> {
    use top_core::a2600::Controller as A26;
    use top_core::av::VideoStandard;

    let mut mapped = [A26::Disconnected; 2];
    for (slot, controller) in mapped.iter_mut().zip(controllers) {
        *slot = match controller {
            Controller::None => A26::Disconnected,
            Controller::Joystick => A26::Joystick,
            Controller::LightGun => A26::LightGun,
            Controller::Paddles => A26::Paddles,
            Controller::Driving => A26::Driving,
            Controller::Keypad => A26::Keypad,
            Controller::Trackball => A26::Trackball,
            Controller::StMouse => A26::AtariMouse,
            Controller::AmigaMouse => A26::AmigaMouse,
            Controller::AtariVox => A26::AtariVox,
            _ => return Err(ReplayLaunchError::Unsupported),
        };
    }
    let config = top_core::a2600::Config {
        scheme,
        standard: match region {
            Region::Ntsc => VideoStandard::Ntsc,
            Region::Pal => VideoStandard::Pal,
        },
        controllers: mapped,
        seed,
        left_difficulty_a: difficulty_a[0],
        right_difficulty_a: difficulty_a[1],
        ..top_core::a2600::Config::default()
    };
    let mut settings = A2600Settings::new(config);
    settings.forced_standard = forced_standard;
    Ok(settings)
}

#[must_use]
pub const fn firmware_slot(region: Region) -> Slot {
    match region {
        Region::Ntsc => Slot::A7800NtscBios,
        Region::Pal => Slot::A7800PalBios,
    }
}

/// # Errors
/// Returns typed missing or ambiguous BIOS errors, or a firmware I/O error.
pub fn resolve_bios(
    region: Region,
    explicit: Option<&Path>,
    folder: Option<&Path>,
) -> io::Result<Vec<u8>> {
    let slot = firmware_slot(region);
    let role = match region {
        Region::Ntsc => BiosRole::Ntsc,
        Region::Pal => BiosRole::Pal,
    };
    resolve_firmware(
        slot,
        explicit,
        folder,
        PowerOnError::BiosMissing(role),
        PowerOnError::BiosWrong(role),
        PowerOnError::BiosAmbiguous(role),
    )
}

/// Resolve the stand-alone High Score Cartridge firmware by role and hash.
///
/// # Errors
/// Returns a typed missing, wrong or ambiguous firmware error, or a read error.
pub fn resolve_hsc_rom(explicit: Option<&Path>, folder: Option<&Path>) -> io::Result<Vec<u8>> {
    resolve_firmware(
        Slot::A7800HscRom,
        explicit,
        folder,
        PowerOnError::HscRomMissing,
        PowerOnError::HscRomWrong,
        PowerOnError::HscRomAmbiguous,
    )
}

fn resolve_firmware(
    slot: Slot,
    explicit: Option<&Path>,
    folder: Option<&Path>,
    missing: PowerOnError,
    wrong: PowerOnError,
    ambiguous: PowerOnError,
) -> io::Result<Vec<u8>> {
    if let Some(path) = explicit {
        return slot.read(path).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => io::Error::new(error.kind(), missing),
            io::ErrorKind::InvalidData => io::Error::new(error.kind(), wrong),
            _ => error,
        });
    }
    let folder = match folder
        .map(|folder| Folder::scan_for(folder, &[slot]))
        .transpose()
    {
        Ok(folder) => folder,
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let mut candidates = folder.iter().flat_map(|folder| folder.candidates(slot));
    let image = candidates
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, missing))?;
    if candidates.next().is_some() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, ambiguous));
    }
    slot.read(&image.path)
}

/// Resolve HSC firmware for the selected expansion. XM can boot without it.
///
/// # Errors
/// Returns firmware validation or I/O errors, including a missing explicit file.
pub fn resolve_expansion_hsc_rom(
    expansion: Expansion,
    explicit: Option<&Path>,
    folder: Option<&Path>,
) -> io::Result<Option<Vec<u8>>> {
    if expansion == Expansion::None {
        return Ok(None);
    }
    match resolve_hsc_rom(explicit, folder) {
        Ok(rom) => Ok(Some(rom)),
        Err(error)
            if expansion == Expansion::Xm
                && explicit.is_none()
                && error.kind() == io::ErrorKind::NotFound
                && error
                    .get_ref()
                    .and_then(|cause| cause.downcast_ref::<PowerOnError>())
                    .is_some_and(|cause| matches!(cause, PowerOnError::HscRomMissing)) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// The TV standard override, `auto` for the header's or catalogue's.
pub const A7800_REGION_KEY: &str = "a7800_region";
/// The cartridge sound chip override, per game.
pub const A7800_SOUND_KEY: &str = "a7800_sound";
/// Whether the High Score Cartridge sits under the game. The global value is
/// `Config::a7800_hsc`; a game's own choice is stored under this key.
pub const A7800_HSC_KEY: &str = "a7800_hsc";
/// The difficulty switches at power-on, left then right.
pub const A7800_DIFFICULTY_KEYS: [&str; 2] = ["a7800_difficulty_left", "a7800_difficulty_right"];

/// A stored board choice that follows the file's header.
pub const A7800_FROM_HEADER: &str = "header";
/// A stored board choice that follows the cartridge catalogue.
pub const A7800_FROM_CATALOGUE: &str = "catalogue";

/// The cartridge layouts a player can choose for an image nothing identifies.
pub const A7800_BOARDS: [&str; 10] = [
    "linear",
    "linear-ram16",
    "supergame",
    "supergame-ram16",
    "supergame-ram32",
    "supergame-exrom",
    "linear-bankset",
    "supergame-bankset",
    "activision",
    "absolute",
];

/// The mapper, `$4000` window and bankset wiring a layout id names.
fn layout(id: &str) -> Option<(Mapper, Window, bool)> {
    let ram = |capacity, decode| {
        Window::Ram(Ram {
            capacity,
            decode,
            battery: false,
        })
    };
    Some(match id {
        "linear" => (Mapper::Linear, Window::Unclaimed, false),
        "linear-ram16" => (Mapper::Linear, ram(0x4000, RamDecode::Full), false),
        "supergame" => (Mapper::SuperGame, Window::ExFix, false),
        "supergame-ram16" => (Mapper::SuperGame, ram(0x4000, RamDecode::Full), false),
        "supergame-ram32" => (
            Mapper::SuperGame,
            ram(0x8000, RamDecode::LatchSelected),
            false,
        ),
        "supergame-exrom" => (Mapper::SuperGame, Window::ExRom, false),
        "linear-bankset" => (Mapper::Linear, Window::Unclaimed, true),
        "supergame-bankset" => (Mapper::SuperGame, Window::ExFix, true),
        "activision" => (Mapper::Activision, Window::Unclaimed, false),
        "absolute" => (Mapper::Absolute, Window::Unclaimed, false),
        _ => return None,
    })
}

fn pokey(value: &str) -> Option<Pokey> {
    Some(match value {
        "none" => Pokey::None,
        "pokey-0440" => Pokey::At0440,
        "pokey-0450" => Pokey::At0450,
        "pokey-dual" => Pokey::Dual0440And0450,
        "pokey-0800" => Pokey::At0800,
        "pokey-4000" => Pokey::At4000,
        _ => return None,
    })
}

/// The session's device id for a stored jack choice; `None` for "From the
/// game" and unknown values.
#[must_use]
pub fn device_id(value: &str) -> Option<u32> {
    Some(match a7800_controller_choice(value)? {
        Controller::ProLine => crate::input::A7800_PROLINE,
        Controller::Joystick => crate::input::A7800_JOYSTICK,
        Controller::Paddles => crate::input::A7800_PADDLES,
        Controller::LightGun => crate::input::A7800_LIGHT_GUN,
        Controller::Driving => crate::input::A7800_DRIVING,
        Controller::Keypad => crate::input::A7800_KEYPAD,
        Controller::Trackball => crate::input::A7800_TRACKBALL,
        Controller::StMouse => crate::input::A7800_ST_MOUSE,
        Controller::AmigaMouse => crate::input::A7800_AMIGA_MOUSE,
        Controller::Snes2Atari => crate::input::A7800_SNES2ATARI,
        Controller::AtariVox => crate::input::A7800_ATARIVOX,
        _ => 0,
    })
}

/// The layouts whose geometry fits a payload of `bytes`.
#[must_use]
pub fn boards_for(bytes: usize) -> Vec<&'static str> {
    A7800_BOARDS
        .into_iter()
        .filter(|id| {
            let Some((mapper, window, bankset)) = layout(id) else {
                return false;
            };
            BoardConfig {
                mapper,
                window,
                bankset,
                ..BoardConfig::default()
            }
            .validate(bytes)
            .is_ok()
        })
        .collect()
}

/// Turn a game's stored cartridge choice and its overrides into the
/// resolver's choice. `saved` is the stored board ([`A7800_FROM_HEADER`],
/// [`A7800_FROM_CATALOGUE`] or one of [`A7800_BOARDS`]) and `option` reads
/// the effective settings.
///
/// An override needs a complete board: it starts from what the image resolves
/// to, so it keeps the header's other facts.
#[must_use]
pub fn board_choice<'a>(
    image: &[u8],
    saved: Option<&str>,
    option: impl Fn(&str) -> Option<&'a str>,
) -> BoardChoice {
    let authority = match saved {
        Some(A7800_FROM_HEADER) => BoardChoice::Header,
        Some(A7800_FROM_CATALOGUE) => BoardChoice::Catalogue,
        _ => BoardChoice::Auto,
    };
    let picked = saved.and_then(layout);
    let region = match option(A7800_REGION_KEY) {
        Some("ntsc") => Some(Region::Ntsc),
        Some("pal") => Some(Region::Pal),
        _ => None,
    };
    let sound = option(A7800_SOUND_KEY).and_then(pokey);
    let mut ports = A7800_PORT_KEYS.map(|key| option(key).and_then(a7800_controller_choice));
    // The save device only works in the right jack; elsewhere the choice
    // reads as "From the game".
    if ports[0] == Some(Controller::AtariVox) {
        ports[0] = None;
    }
    if picked.is_none() && region.is_none() && sound.is_none() && ports == [None; 2] {
        return authority;
    }
    // The board is the same whether or not its music data is there.
    let base = resolve_with_music(image, authority, None, true)
        .or_else(|_| resolve(image, BoardChoice::Header))
        .map(|resolved| *resolved.board());
    let mut board = match base {
        Ok(board) => board,
        // Nothing identifies the image: only a picked layout can complete it.
        Err(_) if picked.is_some() => BoardConfig::default(),
        Err(_) => return authority,
    };
    if let Some((mapper, window, bankset)) = picked {
        board.mapper = mapper;
        board.window = window;
        board.bankset = bankset;
    }
    if let Some(region) = region {
        board.region = region;
    }
    if let Some(sound) = sound {
        board.pokey = sound;
        board.irq = Irq {
            pokey_1: board.irq.pokey_1 && sound != Pokey::None,
            pokey_2: board.irq.pokey_2 && sound == Pokey::Dual0440And0450,
            ym2151: board.irq.ym2151,
        };
    }
    for (slot, port) in board.controllers.iter_mut().zip(ports) {
        if let Some(port) = port {
            *slot = port;
        }
    }
    BoardChoice::Explicit(board)
}

/// The settings a 7800 powers on with.
#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub power: PowerOn,
    pub presentation: Presentation,
    pub run_ahead: Option<NonZeroU8>,
}

impl Settings {
    /// Read the effective settings; absent or unknown values take the default.
    #[must_use]
    pub fn read<'a>(option: impl Fn(&str) -> Option<&'a str>) -> Self {
        Self {
            power: PowerOn {
                difficulty_a: A7800_DIFFICULTY_KEYS.map(|key| option(key) == Some("a")),
                ..PowerOn::default()
            },
            presentation: Presentation {
                crop: match option(CROP_KEY) {
                    Some("safe") => Crop::SafeTv,
                    Some("full") => Crop::Full,
                    _ => Crop::Stock,
                },
                palette_region: match option(PALETTE_KEY) {
                    Some("ntsc") => Some(A7800TimingProfile::Ntsc),
                    Some("pal") => Some(A7800TimingProfile::Pal),
                    _ => None,
                },
                artifact: match option(ARTIFACT_KEY) {
                    Some("normal") => A7800Artifact::Normal,
                    Some("reversed") => A7800Artifact::Reversed,
                    _ => A7800Artifact::Off,
                },
                ..Presentation::default()
            },
            run_ahead: option(RUN_AHEAD_KEY)
                .and_then(|value| value.parse().ok())
                .and_then(NonZeroU8::new)
                .filter(|depth| depth.get() <= 2),
        }
    }
}

/// Cold launch selection for the cartridge-slot expansion.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HscChoice {
    #[default]
    Auto,
    On,
    Off,
    Xm,
}

impl HscChoice {
    #[must_use]
    pub const fn is_default(&self) -> bool {
        matches!(self, Self::Auto)
    }

    /// The stored id of the choice.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::On => "on",
            Self::Off => "off",
            Self::Xm => "xm",
        }
    }

    /// The choice a stored id names.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        [Self::Auto, Self::On, Self::Off, Self::Xm]
            .into_iter()
            .find(|choice| choice.key() == key)
    }

    #[must_use]
    pub const fn expansion(self) -> Option<Expansion> {
        match self {
            Self::Auto => None,
            Self::On => Some(Expansion::HighScore),
            Self::Off => Some(Expansion::None),
            Self::Xm => Some(Expansion::Xm),
        }
    }
}

/// The 7800 rows of the settings window. The console is read at boot; the
/// jacks, the picture and run-ahead apply at once. The jacks sit on the
/// Controls tab, as the Atari 2600's do.
#[must_use]
#[allow(clippy::too_many_lines)] // One row per setting.
pub fn a7800_option_schema() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let category = |key: &str, label: &str, description: &str| OptionCategory {
        key: key.into(),
        label: label.into(),
        description: description.into(),
    };
    let def = |area: &str,
               key: &str,
               label: &str,
               description: &str,
               list: &[(&str, &str)],
               class: EnhancementClass| {
        OptionDef {
            key: key.into(),
            label: label.into(),
            description: description.into(),
            category: Some(area.into()),
            values: list
                .iter()
                .map(|&(key, label)| OptionValue {
                    key: key.into(),
                    label: label.into(),
                })
                .collect(),
            default: list[0].0.into(),
            takes_effect_on_load: false,
            enhancement: Some(class),
        }
    };
    let at_start = |mut row: OptionDef| {
        row.takes_effect_on_load = true;
        row
    };
    let categories = vec![
        category(
            "general",
            "General",
            "Atari 7800: the TV standard, the difficulty switches, the High Score Cartridge and run-ahead.",
        ),
        category(
            "video",
            "Video",
            "Atari 7800 picture. None of this changes the machine.",
        ),
        category("controls", "Controls", "What is plugged into each jack."),
    ];
    let devices = [
        ("auto", "From the game"),
        ("proline", "ProLine pad"),
        ("joystick", "Atari joystick"),
        ("paddles", "Atari paddles"),
        ("lightgun", "XG-1 light gun"),
        ("driving", "Driving controller"),
        ("keypad", "Atari keypad"),
        ("trackball", "Trak-Ball"),
        ("st-mouse", "Atari ST mouse"),
        ("amiga-mouse", "Amiga mouse"),
        ("snes2atari", "SNES2Atari adapter"),
        ("none", "Nothing"),
    ];
    // The save device only works in the right jack.
    let mut right_devices = devices.to_vec();
    right_devices.insert(devices.len() - 1, ("atarivox", "SaveKey / AtariVox"));
    let mut rows = vec![at_start(def(
        "general",
        A7800_REGION_KEY,
        "TV standard",
        "Auto uses the standard the game records, and NTSC for a game that records none. Each standard needs its own BIOS.",
        &[("auto", "Auto"), ("ntsc", "NTSC"), ("pal", "PAL")],
        EnhancementClass::MachineAltering,
    ))];
    for (port, key) in A7800_PORT_KEYS.into_iter().enumerate() {
        rows.push(def(
            "controls",
            key,
            if port == 0 { "Left jack" } else { "Right jack" },
            if port == 0 {
                "What is plugged into this jack."
            } else {
                "What is plugged into this jack. A SaveKey or AtariVox chosen for a game that started without one applies at the next start."
            },
            if port == 0 { &devices } else { &right_devices },
            EnhancementClass::Configuration,
        ));
    }
    for (port, key) in A7800_DIFFICULTY_KEYS.into_iter().enumerate() {
        rows.push(at_start(def(
            "general",
            key,
            if port == 0 {
                "Left difficulty"
            } else {
                "Right difficulty"
            },
            "The difficulty switch at power-on. B (Amateur) is how a console ships.",
            &[("b", "B (Amateur)"), ("a", "A (Pro)")],
            EnhancementClass::Configuration,
        )));
    }
    rows.push(at_start(def(
        "general",
        A7800_HSC_KEY,
        "Cartridge expansion",
        "Choose the expansion plugged in under the game. From the game follows its header or the catalogue.",
        &[
            ("auto", "From the game"),
            ("on", "High Score Cartridge"),
            ("off", "Off"),
            ("xm", "XM"),
        ],
        EnhancementClass::MachineAltering,
    )));
    rows.push(def(
        "general",
        RUN_AHEAD_KEY,
        "Run-ahead",
        "Show the picture a field or two ahead of the controls, to hide input delay. It costs the same processing time again for each field.",
        &[("0", "Off"), ("1", "1 field"), ("2", "2 fields")],
        EnhancementClass::InformedPresentation,
    ));
    rows.push(def(
        "video",
        PALETTE_KEY,
        "Palette",
        "Color table used to show the console's color codes.",
        &[
            ("auto", "Console standard"),
            ("ntsc", "NTSC"),
            ("pal", "PAL"),
        ],
        EnhancementClass::FinalPresentation,
    ));
    rows.push(def(
        "video",
        ARTIFACT_KEY,
        "Artifact colors",
        "Adds the extra colors some games relied on with an old TV. NTSC consoles only.",
        &[
            ("off", "Off"),
            ("normal", "On"),
            ("reversed", "On, colors swapped"),
        ],
        EnhancementClass::FinalPresentation,
    ));
    rows.push(def(
        "video",
        CROP_KEY,
        "Visible picture",
        "How much of the picture is shown.",
        &[
            ("stock", "Television"),
            ("safe", "Safe TV area"),
            ("full", "Full raster"),
        ],
        EnhancementClass::FinalPresentation,
    ));
    (categories, rows)
}

/// The cartridge sound chip rows, chosen per game on the Cartridge page.
#[must_use]
pub fn sound_option() -> OptionDef {
    OptionDef {
        key: A7800_SOUND_KEY.into(),
        label: "Sound chip".into(),
        description: "Which POKEY chip the cartridge carries. From the game follows its header or the catalogue.".into(),
        category: None,
        values: [
            ("auto", "From the game"),
            ("none", "None"),
            ("pokey-0440", "POKEY at $0440"),
            ("pokey-0450", "POKEY at $0450"),
            ("pokey-dual", "Two POKEYs"),
            ("pokey-0800", "POKEY at $0800"),
            ("pokey-4000", "POKEY at $4000"),
        ]
        .into_iter()
        .map(|(key, label)| OptionValue {
            key: key.into(),
            label: label.into(),
        })
        .collect(),
        default: "auto".into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

/// Prepared, fully resolved media for the runtime's confirmed-frame writer.
#[derive(Clone)]
pub struct Prepared {
    image: Vec<u8>,
    board: BoardChoice,
    bios: Vec<u8>,
    save_path: Option<PathBuf>,
    settings: Settings,
    eeprom_path: Option<PathBuf>,
    hsc: HscChoice,
    hsc_rom: Option<Vec<u8>>,
    hsc_path: Option<PathBuf>,
    music: Option<Music>,
    compat_cart: Option<(A2600Settings, bool)>,
}

impl Prepared {
    /// # Errors
    /// Refuses incompatible content and missing, ambiguous or invalid firmware.
    pub fn new(
        image: Vec<u8>,
        board: BoardChoice,
        explicit_bios: impl FnMut(Slot) -> Option<PathBuf>,
        firmware: Option<&Path>,
        saves: Option<&Path>,
    ) -> io::Result<Self> {
        Self::new_with_hsc(
            image,
            board,
            HscChoice::Auto,
            explicit_bios,
            firmware,
            saves,
            None,
        )
    }

    /// `music` comes from [`cartridge_music`].
    ///
    /// # Errors
    /// Refuses incompatible content and missing, ambiguous or invalid firmware.
    pub fn new_with_hsc(
        image: Vec<u8>,
        board: BoardChoice,
        hsc: HscChoice,
        mut explicit_bios: impl FnMut(Slot) -> Option<PathBuf>,
        firmware: Option<&Path>,
        saves: Option<&Path>,
        music: Option<Music>,
    ) -> io::Result<Self> {
        let resolved = resolve_with_music(&image, board, hsc.expansion(), music.is_some())
            .map_err(|error| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Atari 7800 content: {error}"),
                )
            })?;
        let region = resolved.board().region;
        let bios = resolve_bios(
            region,
            explicit_bios(firmware_slot(region)).as_deref(),
            firmware,
        )?;
        let save_path = saves.and_then(|folder| {
            cartridge_battery_key(*resolved.board(), resolved.image.payload)
                .map(|key| folder.join(battery_filename(key)))
        });
        let eeprom_path = saves
            .filter(|_| resolved.board().controllers[1] == Controller::AtariVox)
            .map(|folder| {
                let profile = match region {
                    Region::Ntsc => A7800TimingProfile::Ntsc,
                    Region::Pal => A7800TimingProfile::Pal,
                };
                folder.join(eeprom_filename(profile))
            });
        let expansion = resolved.board().expansion;
        let (hsc_rom, hsc_path) = if expansion == Expansion::None {
            (None, None)
        } else {
            (
                resolve_expansion_hsc_rom(
                    expansion,
                    explicit_bios(Slot::A7800HscRom).as_deref(),
                    firmware,
                )?,
                saves.map(|folder| folder.join(hsc_filename(region))),
            )
        };
        Ok(Self {
            image,
            board,
            bios,
            save_path,
            settings: Settings::default(),
            eeprom_path,
            hsc,
            hsc_rom,
            hsc_path,
            music,
            compat_cart: None,
        })
    }

    /// Resolve the 7800 firmware and save location for an Atari 2600 cartridge.
    ///
    /// # Errors
    /// Refuses an unsupported region and reports firmware selection errors.
    pub fn new_2600_cart(
        image: Vec<u8>,
        settings: A2600Settings,
        catalogued: bool,
        mut explicit_bios: impl FnMut(Slot) -> Option<PathBuf>,
        firmware: Option<&Path>,
        saves: Option<&Path>,
    ) -> io::Result<Self> {
        use top_core::a2600::Controller as A26;

        let region = A7800Session::compatibility_region(settings.config.standard)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        let bios = resolve_bios(
            region,
            explicit_bios(firmware_slot(region)).as_deref(),
            firmware,
        )?;
        let eeprom_path = saves
            .filter(|_| matches!(settings.config.controllers[1], A26::SaveKey | A26::AtariVox))
            .map(|folder| {
                folder.join(eeprom_filename(match region {
                    Region::Ntsc => A7800TimingProfile::Ntsc,
                    Region::Pal => A7800TimingProfile::Pal,
                }))
            });
        Ok(Self {
            image,
            board: BoardChoice::Auto,
            bios,
            save_path: None,
            settings: Settings::default(),
            eeprom_path,
            hsc: HscChoice::Off,
            hsc_rom: None,
            hsc_path: None,
            music: None,
            compat_cart: Some((settings, catalogued)),
        })
    }

    /// Power on and present with `settings` instead of the defaults.
    #[must_use]
    pub fn with_settings(mut self, settings: Settings) -> Self {
        self.settings = settings;
        self
    }

    /// The cartridge's battery file, for a board that has one.
    #[must_use]
    pub fn save_path(&self) -> Option<&Path> {
        self.save_path.as_deref()
    }

    /// The High Score Cartridge's score store, when it is plugged in.
    #[must_use]
    pub fn hsc_path(&self) -> Option<&Path> {
        self.hsc_path.as_deref()
    }

    /// The `SaveKey` or `AtariVox` memory, when one is in the right jack.
    #[must_use]
    pub fn eeprom_path(&self) -> Option<&Path> {
        self.eeprom_path.as_deref()
    }

    /// Power on once, with the saved battery and scores, so that a refusal
    /// reaches the player before a running game is replaced.
    ///
    /// # Errors
    /// Reports what [`Self::spawn`] would refuse.
    pub fn preflight(&self) -> Result<(), PreflightError> {
        let read = |path: Option<&Path>| match path.map(fs::read) {
            Some(Ok(bytes)) => Ok(Some(bytes)),
            Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => {
                Err(PreflightError::Save {
                    path: path.map(Path::to_path_buf).unwrap_or_default(),
                    error,
                })
            }
            _ => Ok(None),
        };
        let battery = read(self.save_path())?;
        let scores = read(self.hsc_path())?;
        let eeprom = read(self.eeprom_path())?;
        boot(
            self,
            battery.as_deref(),
            scores.as_deref(),
            eeprom.as_deref(),
        )
        .map(drop)
    }

    /// # Errors
    /// Reports save I/O, core startup and session launch errors.
    pub fn spawn(
        self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        self.spawn_with_symbols(clock, options, A7800Symbols::default())
    }

    /// Spawn with symbol and source sidecars supplied by the host.
    ///
    /// # Errors
    /// Reports save I/O, core startup and session launch errors.
    pub fn spawn_with_symbols(
        self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        symbols: A7800Symbols,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        Runtime::spawn_with_auxiliaries(
            clock,
            self.save_path.clone().map(SavePath::A7800Battery),
            [
                self.hsc_path
                    .clone()
                    .map(|path| (path, AuxiliarySave::A7800Hsc)),
                self.eeprom_path
                    .clone()
                    .map(|path| (path, AuxiliarySave::A7800Eeprom)),
            ],
            options,
            move |initial, [scores, eeprom]| {
                let mut session =
                    boot(&self, initial, scores, eeprom).map_err(|error| match error {
                        PreflightError::Save { error, .. } => error,
                        PreflightError::Content(text) => {
                            io::Error::new(io::ErrorKind::InvalidData, text)
                        }
                        PreflightError::Launch(error) => {
                            io::Error::new(io::ErrorKind::InvalidData, error)
                        }
                    })?;
                if !symbols.is_empty() {
                    session.set_symbols(symbols);
                }
                Ok(session)
            },
        )
    }

    /// Start the machine of `movie` with these files. It has no save path, so
    /// a playback writes nothing.
    ///
    /// # Errors
    /// Reports what [`from_movie`] refuses.
    pub fn replay(
        self,
        movie: std::sync::Arc<BenchMovie>,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        symbols: A7800Symbols,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        Runtime::spawn_with(clock, None, options, move |_| {
            let media = A7800Media {
                cartridge: &self.image,
                bios: &self.bios,
                hsc_rom: self.hsc_rom.as_deref(),
                bupchip: self.music.as_ref(),
            };
            let mut session =
                from_movie(&movie, media).map_err(|error| io::Error::other(error.to_string()))?;
            self.present(&mut session);
            if !symbols.is_empty() {
                session.set_symbols(symbols);
            }
            Ok(session)
        })
    }

    /// What the host sets that does not bind a movie.
    fn present(&self, session: &mut A7800Session) {
        // "From the game" picked while it runs means the header or the
        // catalogue, not what an override plugged in at this start.
        if let Ok(authored) = resolve_with_music(&self.image, BoardChoice::Auto, None, true)
            .or_else(|_| resolve(&self.image, BoardChoice::Header))
        {
            session.set_authored_controllers(authored.board().controllers);
        }
        session.set_presentation(self.settings.presentation.clone());
        session.set_run_ahead(self.settings.run_ahead);
    }
}

/// Why a 7800 cannot start.
#[derive(Debug)]
pub enum PreflightError {
    Save { path: PathBuf, error: io::Error },
    Content(String),
    Launch(LaunchError),
}

fn boot(
    prepared: &Prepared,
    battery: Option<&[u8]>,
    scores: Option<&[u8]>,
    eeprom: Option<&[u8]>,
) -> Result<A7800Session, PreflightError> {
    let mut session = if let Some((settings, catalogued)) = prepared.compat_cart {
        A7800Session::boot_2600_cart(
            settings,
            &prepared.image,
            &prepared.bios,
            eeprom,
            catalogued,
            std::num::NonZeroU64::MIN,
        )
    } else {
        let resolved = resolve_with_music(
            &prepared.image,
            prepared.board,
            prepared.hsc.expansion(),
            prepared.music.is_some(),
        )
        .map_err(|error| PreflightError::Content(format!("Atari 7800 content: {error}")))?;
        A7800Session::boot_with_saves(
            &resolved,
            prepared.settings.power,
            Some(&prepared.bios),
            battery,
            SaveMedia {
                hsc: HscMedia {
                    rom: prepared.hsc_rom.as_deref(),
                    sram: scores,
                },
                eeprom,
                bupchip: prepared.music.as_ref(),
            },
            top_cheats::Patches::new(),
            std::num::NonZeroU64::MIN,
        )
    }
    .map_err(PreflightError::Launch)?;
    prepared.present(&mut session);
    Ok(session)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none<'a>(_: &str) -> Option<&'a str> {
        None
    }

    #[test]
    fn layouts_follow_the_payload_geometry() {
        let flat = boards_for(32 * 1024);
        assert!(flat.contains(&"linear"));
        assert!(!flat.contains(&"supergame"));
        let banked = boards_for(128 * 1024);
        assert!(banked.contains(&"supergame"));
        assert!(banked.contains(&"activision"));
        assert!(!banked.contains(&"linear"));
        assert!(boards_for(5_000).is_empty());
    }

    #[test]
    fn a_raw_image_needs_a_picked_layout() {
        let image = vec![0xff; 32 * 1024];
        assert_eq!(board_choice(&image, None, none), BoardChoice::Auto);
        let BoardChoice::Explicit(board) = board_choice(&image, Some("linear"), none) else {
            panic!("a picked layout is explicit");
        };
        assert_eq!(board.mapper, Mapper::Linear);
        assert!(resolve(&image, BoardChoice::Explicit(board)).is_ok());
    }

    #[test]
    fn the_high_score_choice_round_trips_its_id() {
        for choice in [
            HscChoice::Auto,
            HscChoice::On,
            HscChoice::Off,
            HscChoice::Xm,
        ] {
            assert_eq!(HscChoice::from_key(choice.key()), Some(choice));
        }
        assert_eq!(HscChoice::from_key("yes"), None);
    }

    #[test]
    fn settings_read_the_switches_and_the_crop() {
        let settings = Settings::read(|key| match key {
            "a7800_difficulty_left" => Some("a"),
            CROP_KEY => Some("safe"),
            ARTIFACT_KEY => Some("reversed"),
            RUN_AHEAD_KEY => Some("2"),
            _ => None,
        });
        assert_eq!(settings.power.difficulty_a, [true, false]);
        assert_eq!(settings.presentation.crop, Crop::SafeTv);
        assert_eq!(settings.presentation.artifact, A7800Artifact::Reversed);
        assert_eq!(settings.run_ahead, NonZeroU8::new(2));
    }

    #[test]
    fn board_encoding_round_trips_and_refuses_invalid_bytes() {
        let boards = [
            BoardConfig::default(),
            BoardConfig {
                mapper: Mapper::SuperGame,
                window: Window::Ram(Ram {
                    capacity: 32_768,
                    decode: RamDecode::LatchSelected,
                    battery: true,
                }),
                bankset: true,
                pokey: Pokey::Dual0440And0450,
                ym2151: true,
                irq: Irq {
                    pokey_1: true,
                    pokey_2: true,
                    ym2151: true,
                },
                expansion: Expansion::Xm,
                controllers: [Controller::Snes2Atari, Controller::Mega7800],
                region: Region::Pal,
            },
            BoardConfig {
                mapper: Mapper::Souper,
                window: Window::ExFix,
                pokey: Pokey::At4000,
                expansion: Expansion::HighScore,
                controllers: [Controller::LightGun, Controller::AtariVox],
                region: Region::Ntsc,
                ..BoardConfig::default()
            },
        ];
        for board in boards {
            let encoded = encode_board(board);
            assert_eq!(decode_board(&encoded, board.region), Some(board));
        }
        let mut bad = encode_board(BoardConfig::default());
        assert_eq!(decode_board(&bad[..14], Region::Ntsc), None);
        bad[1] = 4;
        assert_eq!(decode_board(&bad, Region::Ntsc), None);
        bad[1] = 0;
        bad[2] = 1;
        assert_eq!(decode_board(&bad, Region::Ntsc), None);
        bad[2] = 0;
        bad[11] = 0b1000;
        assert_eq!(decode_board(&bad, Region::Ntsc), None);
    }

    #[test]
    fn console_row_records_media_firmware_durable_and_boot_keys() {
        let config = top_core::a7800::Config {
            cartridge: BoardConfig {
                mapper: Mapper::SuperGame,
                expansion: Expansion::HighScore,
                controllers: [Controller::ProLine, Controller::AtariVox],
                region: Region::Pal,
                ..BoardConfig::default()
            },
            seed: 0x0123_4567_89ab_cdef,
            left_difficulty_a: true,
            right_difficulty_a: false,
        };
        let music_id = ([0xaa; 32], 123);
        let data = A7800ManifestData {
            source: A7800ManifestSource::Cartridge,
            config,
            payload: b"cart",
            bios: b"bios",
            hsc_rom: Some(b"hscrom"),
            battery: Some(b"bat"),
            hsc: Some(b"sram"),
            eeprom: Some(b"eep"),
            bupchip: Some(music_id),
        };
        let row = console(&data);
        assert_eq!(row.name, "a7800");
        assert_eq!(row.media.len(), 2);
        assert_eq!(row.media[0].role, CARTRIDGE);
        assert_eq!(row.media[0].scheme, DigestScheme::Sha256);
        assert_eq!(row.media[1].role, BUPCHIP);
        assert_eq!(row.media[1].scheme, DigestScheme::Fingerprint);
        assert_eq!(row.media[1].digest, music_id.0);
        assert_eq!(row.media[1].size, music_id.1);
        assert_eq!(
            row.firmware
                .iter()
                .map(|m| m.role.as_str())
                .collect::<Vec<_>>(),
            vec![BIOS, HSC_ROM]
        );
        assert_eq!(
            row.durable
                .iter()
                .map(|d| d.role.as_str())
                .collect::<Vec<_>>(),
            vec![BATTERY, HSC, EEPROM]
        );
        assert_eq!(
            row.boot.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            vec![REGION, DIFFICULTY, SEED, BOARD]
        );
        assert!(row.ports.is_empty());

        let compat = A7800ManifestData {
            source: A7800ManifestSource::Compat2600 {
                scheme: A2600Scheme::Rom4K,
                forced_standard: true,
            },
            hsc_rom: None,
            battery: None,
            hsc: None,
            bupchip: None,
            ..data
        };
        let row = console(&compat);
        assert_eq!(
            row.boot.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            vec![
                REGION,
                DIFFICULTY,
                SEED,
                BOARD,
                COMPAT_2600,
                FORCED_STANDARD
            ]
        );
    }

    #[test]
    fn the_recorded_board_finds_the_music_of_a_raw_image() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("raw.bin");
        for (name, letters) in [("a.smp", b"CSMP"), ("a.ins", b"CINS"), ("a.sng", b"CMUS")] {
            let pack = [&letters[..], &[0; 4]].concat();
            std::fs::write(folder.path().join(name), pack).unwrap();
        }
        let cdf = "ProSystem\nSUBLET\nT\nraw.bin\nCORETONE\na.smp\na.ins\na.sng";
        std::fs::write(folder.path().join("raw.cdf"), cdf).unwrap();

        let image = vec![0; 512 * 1024];
        let board = cdf_board(&image, &path).unwrap();
        let choice = BoardChoice::Explicit(board);
        let music = cartridge_music(&image, choice, None, Some(&path)).unwrap();
        let music = music.unwrap().identity();
        let mut data = A7800ManifestData {
            source: A7800ManifestSource::Cartridge,
            config: top_core::a7800::Config {
                cartridge: board,
                ..Default::default()
            },
            payload: &image,
            bios: b"bios",
            hsc_rom: None,
            battery: None,
            hsc: None,
            eeprom: None,
            bupchip: Some(music),
        };
        let mut session =
            A7800Session::dma_fixture(top_core::a7800::Config::default(), NonZeroU64::MIN).unwrap();
        let mut row = movie::seat_manifest(&mut session, "a7800", &[]).unwrap();
        row.consoles = vec![console(&data)];

        // The image does not say which board it has.
        let unnamed = cartridge_music(&image, BoardChoice::Auto, None, Some(&path));
        assert!(unnamed.unwrap().is_none());
        let found = manifest_music(&row, &image, Some(&path)).unwrap();
        assert_eq!(found.unwrap().identity(), music);

        data.bupchip = None;
        row.consoles = vec![console(&data)];
        assert!(manifest_music(&row, &image, Some(&path)).unwrap().is_none());
    }

    #[test]
    fn from_manifest_refuses_invalid_rows_and_mismatched_images() {
        let mut session =
            A7800Session::dma_fixture(top_core::a7800::Config::default(), NonZeroU64::MIN).unwrap();
        let fixture_row = movie::seat_manifest(&mut session, "a7800", &[]).unwrap();
        assert!(matches!(
            from_manifest(&fixture_row, A7800Media::default()),
            Err(ReplayLaunchError::Unsupported)
        ));

        let data = A7800ManifestData {
            source: A7800ManifestSource::Cartridge,
            config: top_core::a7800::Config::default(),
            payload: b"cart",
            bios: b"bios",
            hsc_rom: Some(b"hscrom"),
            battery: None,
            hsc: None,
            eeprom: None,
            bupchip: Some(([0x55; 32], 9)),
        };
        let mut row = fixture_row;
        row.consoles = vec![console(&data)];
        assert!(matches!(
            from_manifest(
                &row,
                A7800Media {
                    cartridge: b"cart",
                    bios: b"wrong",
                    hsc_rom: Some(b"hscrom"),
                    bupchip: None,
                }
            ),
            Err(ReplayLaunchError::Mismatch(Mismatch::Firmware(role))) if role == BIOS
        ));
        assert!(matches!(
            from_manifest(
                &row,
                A7800Media {
                    cartridge: b"cart",
                    bios: b"bios",
                    hsc_rom: Some(b"wrong"),
                    bupchip: None,
                }
            ),
            Err(ReplayLaunchError::Mismatch(Mismatch::Firmware(role))) if role == HSC_ROM
        ));
        assert!(matches!(
            from_manifest(
                &row,
                A7800Media {
                    cartridge: b"cart",
                    bios: b"bios",
                    hsc_rom: Some(b"hscrom"),
                    bupchip: None,
                }
            ),
            Err(ReplayLaunchError::Mismatch(Mismatch::Medium(role))) if role == BUPCHIP
        ));
        let mut dup = row.clone();
        dup.consoles[0].durable = vec![
            DurableImage {
                role: BATTERY.into(),
                sha256: Sha256::digest(b"a").into(),
                bytes: b"a".to_vec(),
            },
            DurableImage {
                role: BATTERY.into(),
                sha256: Sha256::digest(b"b").into(),
                bytes: b"b".to_vec(),
            },
        ];
        assert!(matches!(
            from_manifest(&dup, A7800Media::default()),
            Err(ReplayLaunchError::Unsupported)
        ));
        let mut bad_compat = row;
        bad_compat.consoles[0]
            .boot
            .push((COMPAT_2600.into(), b"4K".to_vec()));
        bad_compat.consoles[0].firmware.clear();
        bad_compat.consoles[0].media.truncate(1);
        assert!(matches!(
            from_manifest(&bad_compat, A7800Media::default()),
            Err(ReplayLaunchError::Unsupported)
        ));
    }
}
