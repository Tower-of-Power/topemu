// SPDX-License-Identifier: MPL-2.0
//! Atari 5200 host cartridge launch, seed selection, and movie manifest
//! (ADR-0042 §2.4, "The manifest is also the recipe").
//!
//! Boot keys are part of the movie format once written and must stay stable:
//!
//! | Part | Content |
//! | --- | --- |
//! | `media` `cartridge` | SHA-256 and byte length of the normalized cartridge payload |
//! | `firmware` `bios` | SHA-256 and byte length of the monitor ROM (stock, testboot, or open) |
//! | `boot` `model` | one byte: `Model as u8` (`0` original 4-port, `1` universal 4-port, `2` universal 2-port) |
//! | `boot` `scheme` | one byte: `Scheme as u8` (published CART type ID) |
//! | `boot` `firmware_role` | one byte: `FirmwareRole as u8` (`0` stock, `1` testboot, `2` open) |
//! | `boot` `provenance` | one byte: `0` override, `1` hash, `2` header, `3` heuristic |
//! | `boot` `catalogued` | one byte: `0` or `1` (`Resolution::has_catalogued_scheme`) |
//! | `boot` `jacks` | four bytes: `Device as u8` for jacks 0..=3 |
//! | `boot` `power` | ten bytes: `FillProfile as u8`, `A5200Seed::tag`, and `A5200Seed::value` as big-endian `u64` |
//!
//! There is nothing durable.

use std::{
    fmt, io,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use sha2::{Digest as _, Sha256};
use top_core::{
    a5200::{
        Config, Device, Error, FirmwareRole, Model,
        prelude::{A5200DebugExt, A5200StateExt},
    },
    cartridge::a5200::{Introspect, Provenance, ResolveError, Scheme, resolve},
};
use top_session::{A5200_FRAME_CUT, A5200Seed, A5200Session};
use top_workbench::{
    BenchMovie, Console, DigestScheme, Manifest, Medium, MovieStart, ReplayLaw, SeatManifest,
};

use crate::movie::{self, BadManifest, Mismatch};

/// Names in the manifest of an Atari 5200. They are part of the movie format.
pub const CARTRIDGE: &str = "cartridge";
pub const BIOS: &str = "bios";
pub const MODEL: &str = "model";
pub const SCHEME: &str = "scheme";
pub const FIRMWARE_ROLE: &str = "firmware_role";
pub const PROVENANCE: &str = "provenance";
pub const CATALOGUED: &str = "catalogued";
pub const JACKS: &str = "jacks";
pub const POWER: &str = "power";

/// The files the host found for a movie.
#[derive(Clone, Copy, Default)]
pub struct A5200Media<'a> {
    /// The cartridge file, in any format the loader reads.
    pub cartridge: &'a [u8],
    /// The monitor ROM matching the movie's `bios` digest when the role is
    /// not [`FirmwareRole::Open`].
    pub firmware: Option<&'a [u8]>,
}

#[derive(Debug)]
pub enum LaunchError {
    Cartridge(ResolveError),
    Machine(Error),
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe one Atari 5200 cartridge.
    Unsupported,
    Start(LaunchError),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The console was built and is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie is not of a single Atari 5200 cartridge"),
            Self::Start(error) => write!(f, "the movie's console does not start: {error:?}"),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

pub(crate) fn replay_law(session: &A5200Session) -> ReplayLaw {
    ReplayLaw {
        core: "a5200".into(),
        profile: "exact".into(),
        epoch: session.behaviour_epoch(),
        schema: session.schema_digest(),
        field_cut: A5200_FRAME_CUT,
    }
}

pub(crate) fn console(session: &A5200Session) -> Console {
    let machine = session.machine();
    let rom = machine.a5200_rom();
    let bios = machine.a5200_bios();
    let config = session.config();
    let scheme = machine.a5200_cartridge().scheme();
    Console {
        name: "a5200".into(),
        media: vec![Medium {
            role: CARTRIDGE.into(),
            scheme: DigestScheme::Sha256,
            digest: Sha256::digest(rom).into(),
            size: rom.len() as u64,
        }],
        firmware: vec![Medium {
            role: BIOS.into(),
            scheme: DigestScheme::Sha256,
            digest: machine.a5200_bios_sha256(),
            size: bios.len() as u64,
        }],
        durable: Vec::new(),
        boot: vec![
            (MODEL.into(), vec![config.model as u8]),
            (SCHEME.into(), vec![scheme as u8]),
            (FIRMWARE_ROLE.into(), vec![session.firmware_role() as u8]),
            (
                PROVENANCE.into(),
                vec![provenance_tag(session.provenance())],
            ),
            (CATALOGUED.into(), vec![u8::from(session.catalogued())]),
            (
                JACKS.into(),
                config.jacks.map(|device| device as u8).to_vec(),
            ),
            (POWER.into(), session.power_bytes().to_vec()),
        ],
        ports: Vec::new(),
    }
}

const fn provenance_tag(provenance: Provenance) -> u8 {
    match provenance {
        Provenance::Override => 0,
        Provenance::Hash => 1,
        Provenance::Header => 2,
        Provenance::Heuristic => 3,
    }
}

const fn decode_provenance(byte: u8) -> Option<Provenance> {
    match byte {
        0 => Some(Provenance::Override),
        1 => Some(Provenance::Hash),
        2 => Some(Provenance::Header),
        3 => Some(Provenance::Heuristic),
        _ => None,
    }
}

const fn decode_model(byte: u8) -> Option<Model> {
    match byte {
        0 => Some(Model::OriginalFourPort),
        1 => Some(Model::UniversalFourPort),
        2 => Some(Model::UniversalTwoPort),
        _ => None,
    }
}

const fn decode_firmware_role(byte: u8) -> Option<FirmwareRole> {
    match byte {
        0 => Some(FirmwareRole::Stock),
        1 => Some(FirmwareRole::Testboot),
        2 => Some(FirmwareRole::Open),
        _ => None,
    }
}

const fn decode_device(byte: u8) -> Option<Device> {
    match byte {
        0 => Some(Device::Disconnected),
        1 => Some(Device::Cx52),
        2 => Some(Device::Trackball),
        3 => Some(Device::Wico),
        4 => Some(Device::Masterplay),
        _ => None,
    }
}

fn decode_jacks(bytes: &[u8]) -> Option<[Device; 4]> {
    let [a, b, c, d] = *bytes else {
        return None;
    };
    Some([
        decode_device(a)?,
        decode_device(b)?,
        decode_device(c)?,
        decode_device(d)?,
    ])
}

fn boot_byte(console: &Console, key: &str) -> Option<u8> {
    match console
        .boot
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_slice())
    {
        Some(&[byte]) => Some(byte),
        _ => None,
    }
}

/// The firmware role recorded in a bound single-seat Atari 5200 movie.
#[must_use]
pub fn movie_firmware_role(movie: &BenchMovie) -> Option<FirmwareRole> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return None;
    };
    let [row] = &seats[..] else {
        return None;
    };
    let [console] = &row.consoles[..] else {
        return None;
    };
    boot_byte(console, FIRMWARE_ROLE).and_then(decode_firmware_role)
}

/// Pre-check a movie for `--verify`: the runner's check, until
/// `top_runtime::movie` enters `IntegrityClaim::Verify` (ADR-0042 V6, #4397).
///
/// # Errors
/// Refuses a movie that does not start at power-on, lacks stock firmware, or
/// uses an uncatalogued hash-resolved cartridge.
pub fn check_verify_movie(movie: &BenchMovie) -> Result<(), &'static str> {
    if !matches!(movie.start, MovieStart::PowerOn { .. }) {
        return Err("the runner's check requires a power-on movie");
    }
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err("the runner's check requires a bound movie manifest");
    };
    let [row] = &seats[..] else {
        return Err("the runner's check requires a single Atari 5200 seat");
    };
    let [console] = &row.consoles[..] else {
        return Err("the runner's check requires a single Atari 5200 console");
    };
    let role = boot_byte(console, FIRMWARE_ROLE)
        .and_then(decode_firmware_role)
        .ok_or("the movie manifest is missing a valid firmware role")?;
    if role != FirmwareRole::Stock {
        return Err("the runner's check requires stock firmware");
    }
    let provenance = boot_byte(console, PROVENANCE)
        .and_then(decode_provenance)
        .ok_or("the movie manifest is missing a valid cartridge provenance")?;
    let catalogued = boot_byte(console, CATALOGUED)
        .ok_or("the movie manifest is missing its catalogued flag")?;
    if provenance == Provenance::Hash && catalogued != 1 {
        return Err("the runner's check requires a catalogued cartridge scheme");
    }
    Ok(())
}

/// Power on the console that `movie` was made on, once its manifest agrees
/// with itself. See [`from_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_manifest`] refuses.
pub fn from_movie(
    movie: &BenchMovie,
    media: A5200Media<'_>,
) -> Result<A5200Session, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    from_manifest(row, media)
}

/// Power on the console that `row` describes.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, content that the loader refuses, and a
/// console that is not the movie's in the end, naming the first difference.
pub fn from_manifest(
    row: &SeatManifest,
    media: A5200Media<'_>,
) -> Result<A5200Session, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    if !console.durable.is_empty() {
        return Err(ReplayLaunchError::Unsupported);
    }
    let boot = |key: &str| {
        console
            .boot
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_slice())
    };
    let model = boot_byte(console, MODEL)
        .and_then(decode_model)
        .ok_or(ReplayLaunchError::Unsupported)?;
    let scheme = boot_byte(console, SCHEME)
        .and_then(|byte| Scheme::from_cart_type(u32::from(byte)))
        .ok_or(ReplayLaunchError::Unsupported)?;
    let role = boot_byte(console, FIRMWARE_ROLE)
        .and_then(decode_firmware_role)
        .ok_or(ReplayLaunchError::Unsupported)?;
    let provenance = boot_byte(console, PROVENANCE)
        .and_then(decode_provenance)
        .ok_or(ReplayLaunchError::Unsupported)?;
    if !matches!(boot_byte(console, CATALOGUED), Some(0 | 1)) {
        return Err(ReplayLaunchError::Unsupported);
    }
    let jacks = boot(JACKS)
        .and_then(decode_jacks)
        .ok_or(ReplayLaunchError::Unsupported)?;
    let mut config = Config {
        model,
        jacks,
        ..Config::default()
    };
    let seed = boot(POWER)
        .and_then(|bytes| A5200Seed::decode_power(&mut config, bytes))
        .ok_or(ReplayLaunchError::Unsupported)?;
    let explicit_scheme = (provenance == Provenance::Override).then_some(scheme);
    let firmware = match role {
        FirmwareRole::Open => None,
        FirmwareRole::Stock | FirmwareRole::Testboot => media.firmware,
    };
    let mut session = boot_session(
        media.cartridge,
        explicit_scheme,
        config,
        role,
        firmware,
        seed,
        NonZeroU64::MIN,
    )
    .map_err(ReplayLaunchError::Start)?;
    let live = movie::seat_manifest(&mut session, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)?;
    Ok(session)
}

/// Resolve once, then mount the normalized payload with its concrete mapper.
///
/// # Errors
/// Returns typed cartridge, firmware or core errors before publishing a session.
pub fn boot_session(
    image: &[u8],
    scheme: Option<Scheme>,
    config: Config,
    role: FirmwareRole,
    firmware: Option<&[u8]>,
    seed: A5200Seed,
    instance: NonZeroU64,
) -> Result<A5200Session, LaunchError> {
    let resolved = resolve(image, scheme).map_err(LaunchError::Cartridge)?;
    A5200Session::boot(&resolved, config, role, firmware, seed, instance)
        .map_err(LaunchError::Machine)
}

/// Draw a seed before constructing or advancing the machine.
///
/// # Errors
/// Returns an error if the operating system cannot provide entropy.
pub fn fresh_seed() -> io::Result<A5200Seed> {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(A5200Seed::Host(u64::from_le_bytes(bytes)))
}

/// User selection of the Atari 5200 monitor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BiosChoice {
    #[default]
    Auto,
    Stock,
    Open,
}

impl BiosChoice {
    pub const KEY: &str = "a5200.bios";

    #[must_use]
    pub fn from_option(value: Option<&str>) -> Self {
        match value {
            Some("stock") => Self::Stock,
            Some("open") => Self::Open,
            _ => Self::Auto,
        }
    }

    #[must_use]
    pub fn option_def() -> top_host_api::OptionDef {
        use top_host_api::{EnhancementClass, OptionDef, OptionValue};

        OptionDef {
            key: Self::KEY.into(),
            label: "Boot BIOS".into(),
            description:
                "Automatic uses the stock BIOS when available. The open BIOS is for casual play."
                    .into(),
            category: Some("general".into()),
            values: [
                ("auto", "Automatic"),
                ("stock", "Stock BIOS"),
                ("open", "Open BIOS"),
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

    /// Resolve the selected firmware before starting the machine.
    ///
    /// # Errors
    /// Reports an invalid or unreadable chosen stock image, or missing stock
    /// firmware in Stock mode.
    pub fn resolve(
        self,
        folder: &top_content::firmware::Folder,
        stock_override: Option<&Path>,
    ) -> io::Result<SelectedBios> {
        use top_content::firmware::Slot;

        let stock = Slot::A5200Stock;
        if self != Self::Open {
            if let Some(path) = folder.resolve(stock, stock_override, None) {
                match stock.read(&path) {
                    Ok(bytes) => return Ok(SelectedBios::Stock { bytes, path }),
                    Err(error) if self == Self::Auto && error.kind() == io::ErrorKind::NotFound => {
                    }
                    Err(error) => return Err(error),
                }
            }
            if self == Self::Stock {
                return Err(io::Error::new(io::ErrorKind::NotFound, stock.key()));
            }
        }
        Ok(SelectedBios::Open {
            fallback: self == Self::Auto,
        })
    }
}

/// Firmware ready to pass to the cold-start path.
#[derive(Clone, Debug)]
pub enum SelectedBios {
    Stock { bytes: Vec<u8>, path: PathBuf },
    Open { fallback: bool },
}

impl SelectedBios {
    #[must_use]
    pub const fn role(&self) -> FirmwareRole {
        match self {
            Self::Stock { .. } => FirmwareRole::Stock,
            Self::Open { .. } => FirmwareRole::Open,
        }
    }

    #[must_use]
    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Stock { bytes, .. } => Some(bytes),
            Self::Open { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_content::firmware::{Folder, Slot};
    use top_core::a5200::OPEN_BIOS;

    #[test]
    fn auto_falls_back_only_when_stock_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("monitor");
        let empty = Folder::default();
        assert!(matches!(
            BiosChoice::Auto.resolve(&empty, Some(&path)).unwrap(),
            SelectedBios::Open { fallback: true }
        ));
        assert_eq!(
            BiosChoice::Stock.resolve(&empty, None).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        std::fs::write(&path, OPEN_BIOS).unwrap();
        assert!(Slot::A5200Open.inspect(&path).is_ok());
        let folder = Folder::scan(dir.path()).unwrap();
        assert!(folder.detected(Slot::A5200Stock).is_none());
        assert_eq!(
            BiosChoice::Auto
                .resolve(&folder, Some(&path))
                .unwrap_err()
                .kind(),
            io::ErrorKind::Other
        );
        assert!(matches!(
            BiosChoice::Open.resolve(&folder, Some(&path)).unwrap(),
            SelectedBios::Open { fallback: false }
        ));
    }

    fn test_bios() -> [u8; 2048] {
        let mut bios = [0; 2048];
        bios[0x7fa..].copy_from_slice(&[0, 0xb0, 0, 0xb0, 0, 0xb0]);
        bios
    }

    fn row(
        cartridge: &[u8],
        scheme: Option<Scheme>,
        config: Config,
        role: FirmwareRole,
        firmware: Option<&[u8]>,
        seed: A5200Seed,
    ) -> SeatManifest {
        let mut session = boot_session(
            cartridge,
            scheme,
            config,
            role,
            firmware,
            seed,
            NonZeroU64::MIN,
        )
        .unwrap();
        movie::seat_manifest(&mut session, "a5200", &[]).unwrap()
    }

    fn refused(row: &SeatManifest, media: A5200Media<'_>) -> Mismatch {
        match from_manifest(row, media) {
            Err(ReplayLaunchError::Mismatch(mismatch)) => mismatch,
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("another console was accepted"),
        }
    }

    #[test]
    fn the_row_builds_the_console_and_preserves_boot_values() {
        let cart = [0; 4096];
        let bios = test_bios();
        let made = Config {
            model: Model::UniversalTwoPort,
            jacks: [
                Device::Trackball,
                Device::Masterplay,
                Device::Wico,
                Device::Disconnected,
            ],
            ..Config::default()
        };
        for (role, firmware, seed) in [
            (FirmwareRole::Open, None, A5200Seed::Default),
            (
                FirmwareRole::Testboot,
                Some(bios.as_slice()),
                A5200Seed::Host(0x0123_4567_89ab_cdef),
            ),
            (
                FirmwareRole::Testboot,
                Some(bios.as_slice()),
                A5200Seed::User(42),
            ),
        ] {
            let row = row(&cart, None, made, role, firmware, seed);
            let session = from_manifest(
                &row,
                A5200Media {
                    cartridge: &cart,
                    firmware,
                },
            )
            .unwrap();
            assert_eq!(session.config().model, made.model);
            assert_eq!(session.config().jacks, made.jacks);
            assert_eq!(session.firmware_role(), role);
            assert_eq!(session.power_on_seed(), seed);
        }

        let cart16 = [0; 16 * 1024];
        let row = row(
            &cart16,
            Some(Scheme::Linear16TwoChip),
            Config::default(),
            FirmwareRole::Open,
            None,
            A5200Seed::Default,
        );
        let session = from_manifest(
            &row,
            A5200Media {
                cartridge: &cart16,
                firmware: None,
            },
        )
        .unwrap();
        assert_eq!(session.provenance(), Provenance::Override);
        assert_eq!(
            session.machine().a5200_cartridge().scheme(),
            Scheme::Linear16TwoChip
        );
    }

    #[test]
    fn a_row_that_is_not_this_console_is_named() {
        let cart = [0; 4096];
        let bios = test_bios();
        let stock = || {
            row(
                &cart,
                None,
                Config::default(),
                FirmwareRole::Testboot,
                Some(&bios),
                A5200Seed::Default,
            )
        };
        let media = A5200Media {
            cartridge: &cart,
            firmware: Some(&bios),
        };

        let mut other_cart = cart;
        other_cart[0] = 1;
        assert_eq!(
            refused(
                &stock(),
                A5200Media {
                    cartridge: &other_cart,
                    firmware: Some(&bios),
                },
            ),
            Mismatch::Medium(CARTRIDGE.into())
        );

        let mut other_bios = bios;
        other_bios[0] = 1;
        assert_eq!(
            refused(
                &stock(),
                A5200Media {
                    cartridge: &cart,
                    firmware: Some(&other_bios),
                },
            ),
            Mismatch::Firmware(BIOS.into())
        );

        let mut other = stock();
        other.law.epoch += 1;
        assert_eq!(refused(&other, media), Mismatch::Epoch(other.law.epoch));

        let mut other = stock();
        other.consoles[0]
            .boot
            .iter_mut()
            .find(|(key, _)| key == CATALOGUED)
            .unwrap()
            .1 = vec![1];
        assert_eq!(refused(&other, media), Mismatch::Boot(CATALOGUED.into()));

        let damages: [fn(&mut Console); 5] = [
            |console| console.boot.clear(),
            |console| {
                console
                    .boot
                    .iter_mut()
                    .find(|(key, _)| key == MODEL)
                    .unwrap()
                    .1 = vec![99];
            },
            |console| {
                console
                    .boot
                    .iter_mut()
                    .find(|(key, _)| key == JACKS)
                    .unwrap()
                    .1 = vec![1, 2];
            },
            |console| {
                console
                    .boot
                    .iter_mut()
                    .find(|(key, _)| key == POWER)
                    .unwrap()
                    .1 = vec![9; 10];
            },
            |console| {
                console.durable.push(top_workbench::DurableImage {
                    role: "save".into(),
                    sha256: [0; 32],
                    bytes: Vec::new(),
                });
            },
        ];
        for damage in damages {
            let mut other = stock();
            damage(&mut other.consoles[0]);
            assert!(matches!(
                from_manifest(&other, media),
                Err(ReplayLaunchError::Unsupported)
            ));
        }
    }
}
