// SPDX-License-Identifier: MPL-2.0
//! The row of a Jaguar in the manifest of a movie, and the launch from it
//! (ADR-0042 §2.4, "The manifest is also the recipe").
//!
//! | Part | Content |
//! | --- | --- |
//! | `media` `cartridge` | the image as the console gets it (SHA-256): without the header of a copier, and with the filler in front of a file that has no boot header |
//! | `firmware` `boot` | the 128 KiB boot ROM (SHA-256), the one of `TopEmu` included |
//! | `firmware` `wave` | the 4 KiB wave ROM of Jerry (SHA-256) |
//! | `durable` `eeprom` | the EEPROM of the cartridge at the start. Left out when it is erased |
//! | `boot` `console` | 1 byte, [`Console`]: whose boot ROM it is |
//! | `boot` `standard` | 1 byte: `0` NTSC, `1` PAL |
//! | `boot` `clock_scale` | byte `1` when the clocks run at 5/4; left out otherwise |
//! | `boot` `idle_loop_skip` | byte `1` when idle loops are skipped; left out otherwise |
//! | `boot` `port1`, `port2` | 1 byte each, [`Controller`](top_core::jag::Controller): the devices at power-on. Later changes are records |
//!
//! The devices are not in the ports of the row, which tell the consoles of one
//! seat apart. The predicted fields and the resolution of the objects only
//! change the picture, so they are not here.
//!
//! Some machines have no row, and the refusal of a recording names the part
//! ([`JagSession::unrecordable_part`]): a Jaguar CD, which would also need its
//! discs and two more saves, a development upload, and the Skunkboard and
//! `GameDrive`, whose files on the connected computer or the card no manifest
//! describes. The Fast profile has no exact results to compare.

use std::{fmt, io};

use sha2::{Digest as _, Sha256};
use top_core::jag::{
    Board, BootError, Cartridge, CartridgeFormat, ClockScale, Console, Executable, Expansion,
    Firmware, JagOptions, JagStandard, Profile, SaveKind,
};
use top_session::{MediumIdentity, jag::JagSession};
use top_workbench::{
    BenchMovie, Console as Row, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw,
    SeatManifest,
};

use super::{JagLaunch, JagRuntime};
use crate::movie::{self, BadManifest, Mismatch};

/// Names in the manifest of a Jaguar. They are part of the movie format.
pub const CARTRIDGE: &str = "cartridge";
pub const BOOT_ROM: &str = "boot";
pub const WAVE_ROM: &str = "wave";
pub const EEPROM: &str = "eeprom";
pub const CONSOLE: &str = "console";
pub const STANDARD: &str = "standard";
pub const CLOCK_SCALE: &str = "clock_scale";
pub const IDLE_LOOP_SKIP: &str = "idle_loop_skip";
pub const PORTS: [&str; 2] = ["port1", "port2"];

const CONSOLES: [Console; 6] = [
    Console::SeriesK,
    Console::ModelM,
    Console::Stubulator93,
    Console::Stubulator94,
    Console::Open,
    Console::TopEmu,
];

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe a Jaguar that can be started.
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
            Self::Unsupported => {
                f.write_str("the movie is not of a single Jaguar with a cartridge")
            }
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

pub(crate) fn replay_law(session: &JagSession) -> ReplayLaw {
    let identity = session.replay_identity();
    ReplayLaw {
        core: "jag".into(),
        profile: "exact".into(),
        epoch: identity.behaviour_epoch,
        schema: identity.schema,
        field_cut: 0,
    }
}

fn medium(role: &str, image: MediumIdentity) -> Medium {
    Medium {
        role: role.into(),
        scheme: DigestScheme::Sha256,
        digest: image.sha256,
        size: image.bytes,
    }
}

const fn standard_code(standard: JagStandard) -> u8 {
    match standard {
        JagStandard::Ntsc => 0,
        JagStandard::Pal => 1,
    }
}

/// The row of `session`, which was started with `ports`. `None` for a machine
/// that no launch from a movie builds.
pub(crate) fn console(session: &JagSession, ports: [u32; 2]) -> Option<Row> {
    if session.unrecordable_part().is_some() {
        return None;
    }
    let cartridge = session.cartridge_identity()?;
    let [boot_rom, wave_rom] = session.firmware_identities();
    let mut boot = vec![
        (CONSOLE.into(), vec![session.console_class() as u8]),
        (STANDARD.into(), vec![standard_code(session.standard())]),
    ];
    let options = session.machine_options();
    if options.clock_scale == ClockScale::FiveFour {
        boot.push((CLOCK_SCALE.into(), vec![1]));
    }
    if options.idle_loop_skip {
        boot.push((IDLE_LOOP_SKIP.into(), vec![1]));
    }
    for (key, device) in PORTS.into_iter().zip(ports) {
        boot.push((key.into(), vec![u8::try_from(device).ok()?]));
    }
    let eeprom = session.initial_save(SaveKind::Cartridge);
    let durable = eeprom
        .filter(|bytes| bytes.iter().any(|&byte| byte != 0xff))
        .map(|bytes| DurableImage {
            role: EEPROM.into(),
            sha256: Sha256::digest(bytes).into(),
            bytes: bytes.to_vec(),
        });
    Some(Row {
        name: "jag".into(),
        media: vec![medium(CARTRIDGE, cartridge)],
        firmware: vec![medium(BOOT_ROM, boot_rom?), medium(WAVE_ROM, wave_rom?)],
        durable: durable.into_iter().collect(),
        boot,
        ports: Vec::new(),
    })
}

/// The firmware that a movie ran, for a host to look for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordedFirmware {
    pub console: Console,
    pub standard: JagStandard,
    /// The SHA-256 of the boot ROM and of the wave ROM.
    pub boot_rom: [u8; 32],
    pub wave_rom: [u8; 32],
}

impl RecordedFirmware {
    /// `None` for a row that is not of a Jaguar with a cartridge.
    #[must_use]
    pub fn of(row: &Row) -> Option<Self> {
        let boot = Boot::parse(row)?;
        let digest = |role| {
            let mut images = row.firmware.iter();
            let image = images.find(|image| image.role == role)?;
            Some(image.digest)
        };
        Some(Self {
            console: boot.console,
            standard: boot.standard,
            boot_rom: digest(BOOT_ROM)?,
            wave_rom: digest(WAVE_ROM)?,
        })
    }

    /// The firmware of a movie. `None` for a movie that [`from_movie`] refuses
    /// anyway.
    #[must_use]
    pub fn of_movie(movie: &BenchMovie) -> Option<Self> {
        let Manifest::Bound { seats, .. } = &movie.manifest else {
            return None;
        };
        Self::of(seats.first()?.consoles.first()?)
    }

    /// Whether a console with `firmware` is the one of the movie.
    #[must_use]
    pub fn matches(&self, firmware: &Firmware) -> bool {
        let profile = Profile {
            board: Board::Cart,
            region: self.standard,
        };
        firmware.profile() == profile
            && firmware.console() == self.console
            && firmware.digests() == [self.boot_rom, self.wave_rom]
    }

    /// Whether the boot ROM is a file of the user. The one of `TopEmu` is part
    /// of this program.
    #[must_use]
    pub fn needs_boot_rom(&self) -> bool {
        self.console != Console::TopEmu
    }

    /// The firmware of the console of the movie, from the images that the host
    /// found.
    ///
    /// # Errors
    /// An image is missing or is not one of this console.
    pub fn resolve(
        &self,
        boot_rom: Option<&[u8]>,
        wave_rom: Option<&[u8]>,
    ) -> Result<Firmware, BootError> {
        let profile = Profile {
            board: Board::Cart,
            region: self.standard,
        };
        let boot_rom = boot_rom.filter(|_| self.needs_boot_rom());
        Firmware::resolve(
            profile,
            self.console,
            Expansion::Retail,
            boot_rom,
            wave_rom,
            None,
        )
    }
}

fn identity(cartridge: &Cartridge) -> MediumIdentity {
    let bytes = cartridge.bytes();
    MediumIdentity {
        sha256: Sha256::digest(bytes).into(),
        bytes: bytes.len() as u64,
    }
}

/// The cartridge in `file`, fitted the way that gives the image of `row`: as
/// it is, or behind the filler of a missing boot header. `None` for another
/// file.
fn recorded_cartridge(row: &Row, file: &[u8]) -> Option<Cartridge> {
    let recorded = |cartridge: &Cartridge| {
        let image = medium(CARTRIDGE, identity(cartridge));
        row.media.first() == Some(&image)
    };
    let plain = Cartridge::parse(file, CartridgeFormat::Raw).ok();
    plain.filter(recorded).or_else(|| {
        let headerless = Executable::headerless(file).ok()?;
        headerless.cartridge().filter(recorded)
    })
}

/// The cartridge of `movie` in `file`, whichever way the host fits it for
/// play. `None` when the file is not the game of the movie.
#[must_use]
pub fn cartridge_of_movie(movie: &BenchMovie, file: &[u8]) -> Option<Cartridge> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return None;
    };
    recorded_cartridge(seats.first()?.consoles.first()?, file)
}

/// The cartridge in `file`, fitted as in `row`. Another file is fitted as it
/// is, for [`from_manifest`] to refuse it.
///
/// # Errors
/// The file is no cartridge.
pub fn cartridge(row: &Row, file: &[u8]) -> io::Result<Cartridge> {
    match recorded_cartridge(row, file) {
        Some(cartridge) => Ok(cartridge),
        None => Cartridge::parse(file, CartridgeFormat::Raw).map_err(io::Error::other),
    }
}

/// Power on the machine that `movie` was made on, once its manifest agrees with
/// itself. See [`from_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_manifest`] refuses.
pub fn from_movie(movie: &BenchMovie, host: JagLaunch) -> Result<JagRuntime, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    from_manifest(row, host)
}

/// Power on the machine that `row` describes. `host` gives the firmware, the
/// cartridge, the names and the settings of the picture. The options of the
/// machine, the devices and the save come from the manifest, and the save files
/// of `host` are never opened.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, images that are not the movie's, and a
/// machine that is not the movie's in the end, naming the first difference.
pub fn from_manifest(row: &SeatManifest, host: JagLaunch) -> Result<JagRuntime, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let boot = Boot::parse(console).ok_or(ReplayLaunchError::Unsupported)?;
    // The cartridge comes first: another one can have another save chip, and
    // then the refusal would name the save.
    let fitted = host.cartridge.as_ref();
    let fitted: Vec<_> = fitted
        .map(|cartridge| medium(CARTRIDGE, identity(cartridge)))
        .into_iter()
        .collect();
    if console.media != fitted {
        return Err(Mismatch::Medium(CARTRIDGE.into()).into());
    }
    let launch = JagLaunch {
        machine_options: boot.options,
        sideload: None,
        ports: boot.ports,
        ..host
    };
    let mut runtime = launch.without_saves().map_err(ReplayLaunchError::Boot)?;
    if let Some(eeprom) = boot.eeprom {
        runtime
            .session
            .initialize_save(SaveKind::Cartridge, eeprom)
            .map_err(|_| Mismatch::Durable(EEPROM.into()))?;
    }
    let live = movie::seat_manifest(&mut runtime, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live)?;
    Ok(runtime)
}

/// What a boot record and the durable images say.
struct Boot<'a> {
    console: Console,
    standard: JagStandard,
    options: JagOptions,
    ports: [u32; 2],
    eeprom: Option<&'a [u8]>,
}

impl<'a> Boot<'a> {
    /// `None` for a record that this family does not write. A key that is only
    /// surplus is found when the machines are compared.
    fn parse(console: &'a Row) -> Option<Self> {
        let value = |key: &str| {
            let mut pairs = console.boot.iter().filter(|(name, _)| name == key);
            let (_, value) = pairs.next()?;
            match value[..] {
                [value] if pairs.next().is_none() => Some(value),
                _ => None,
            }
        };
        let code = value(CONSOLE)?;
        let [first, second] = PORTS.map(value);
        let eeprom = match &console.durable[..] {
            [] => None,
            [image] if image.role == EEPROM => Some(&image.bytes[..]),
            _ => return None,
        };
        Some(Self {
            console: *CONSOLES.iter().find(|&&class| class as u8 == code)?,
            standard: match value(STANDARD)? {
                0 => JagStandard::Ntsc,
                1 => JagStandard::Pal,
                _ => return None,
            },
            options: JagOptions {
                clock_scale: if value(CLOCK_SCALE).is_some() {
                    ClockScale::FiveFour
                } else {
                    ClockScale::Stock
                },
                idle_loop_skip: value(IDLE_LOOP_SKIP).is_some(),
                ..JagOptions::default()
            },
            ports: [u32::from(first?), u32::from(second?)],
            eeprom,
        })
    }
}
