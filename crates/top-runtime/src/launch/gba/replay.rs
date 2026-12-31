// SPDX-License-Identifier: MPL-2.0
//! The row of a Game Boy Advance in the manifest of a movie, and the launch
//! from it (ADR-0042 §2.4, "The manifest is also the recipe").
//!
//! | Part | Content |
//! | --- | --- |
//! | `media` `cartridge` or `multiboot` | the image that runs, patches applied (SHA-256) |
//! | `firmware` `bios` | the BIOS (SHA-256), the built-in open one included |
//! | `durable` `save` | the backup chip at the start: SRAM, Flash or EEPROM. An EEPROM of unknown size keeps nothing and has no image |
//! | `boot` `entry` | 1 byte: `0` the BIOS startup, `1` straight to the cartridge, `2` straight to the multiboot program |
//! | `boot` `bios` | 1 byte: `0` stock, `1` open |
//! | `boot` `preset` | 2 bytes, only without the BIOS startup: the revision of the registers and memory that stand in for it |
//! | `boot` `board` | 5 bytes, only with a Game Pak: [`CartWiring::record`] |
//! | `boot` `log_ports` | byte `1` when the developer log ports are fitted; left out otherwise |
//! | `boot` `gba.rtc` | only on a board with a clock, 12 bytes: the calendar, the control register and the phase in the second at tick 0. The date is in it, so it does not enter the digest of the seat (ADR-0069 M2) |
//! | `boot` `clock.*` | [`ClockStart::to_boot`] pairs of the start of that clock (ADR-0069 M1) |
//! | `entries` | cheats, and what makes a session leave the stock machine |
//!
//! `board` names everything a Game Pak can carry: the backup chip with the
//! identity of its Flash, address mirroring, the clock, the light, gyro and
//! tilt sensors, the rumble motor, the Video Pak mapper and the e-Reader. The
//! launch takes it as it is. The catalog and the markers in the image have no
//! say, so a movie of a board that the user chose starts on that board.
//!
//! The choice of the BIOS changes more than the startup picture. Its code runs
//! for every software interrupt and for the entry of every interrupt, and the
//! two images take different time there and leave different values in memory.
//! A movie therefore needs the BIOS it was made with. The open image is part
//! of the program, so only a movie of the stock BIOS needs a file.
//!
//! A console that is not the AGB-001 has no row, and neither has a console
//! alone without a Game Pak. The consoles of a link have the same rows
//! ([`link`]).

pub mod link;

use std::{fmt, io};

use sha2::{Digest as _, Sha256};
use top_core::gba::{
    BIOS_LEN, BiosImage, GbaBoot, GbaConsole, GbaContent, GbaEntry, GbaFirmwareSource, GbaIdentity,
    cart::{CartWiring, RtcSeed},
    resolve_gba_firmware,
};
use top_host_api::clock::ClockStart;
use top_session::gba::{GbaCartInputs, GbaFirmware, GbaGamePak, GbaSession};
use top_workbench::{
    BenchMovie, Console as Row, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw,
    SeatManifest,
};

use super::{GbaDesktop, power_on, power_on_multiboot};
use crate::movie::{self, BadManifest, Mismatch};

/// Names in the manifest of a Game Boy Advance. They are part of the movie
/// format.
pub const CARTRIDGE: &str = "cartridge";
pub const MULTIBOOT: &str = "multiboot";
pub const BIOS: &str = "bios";
pub const SAVE: &str = "save";
pub const ENTRY: &str = "entry";
pub const PRESET: &str = "preset";
pub const BOARD: &str = "board";
pub const LOG_PORTS: &str = "log_ports";
/// A key of the start (ADR-0069 M2), as its last part says.
pub const RTC: &str = "gba.rtc";

/// The images the host found for a movie.
#[derive(Clone)]
pub struct GbaMedia {
    /// The cartridge or the multiboot program. Empty for a linked console
    /// without a Game Pak.
    pub image: Vec<u8>,
    /// The stock BIOS. A movie of the open one needs none.
    pub bios: Option<Vec<u8>>,
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe a Game Boy Advance that can be started.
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
            Self::Unsupported => f.write_str("no Game Boy Advance can start from the movie"),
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

pub(super) fn replay_law(session: &GbaSession) -> ReplayLaw {
    let identity = session.identity();
    let schema = &identity.schema_sha256[..8];
    ReplayLaw {
        core: "gba".into(),
        profile: "exact".into(),
        epoch: identity.behavior_epoch,
        schema: schema
            .iter()
            .fold(0, |word, &byte| word << 8 | u64::from(byte)),
        field_cut: identity.frame_cut_rev,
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
pub(super) fn console(session: &GbaSession, start: Option<&ClockStart>) -> Option<Row> {
    let identity = session.identity();
    if identity.content == GbaContent::NoPak {
        return None;
    }
    let log_ports = session.has_log_ports();
    let (wiring, cold) = (session.wiring(), session.cold_inputs());
    console_row(&identity, wiring, log_ports, cold, start)
}

/// The row of one console, alone or in a link. `wiring` is `None` without a
/// Game Pak.
fn console_row(
    identity: &GbaIdentity,
    wiring: Option<CartWiring>,
    log_ports: bool,
    cold: &GbaCartInputs,
    start: Option<&ClockStart>,
) -> Option<Row> {
    if identity.console != GbaConsole::Agb001 {
        return None;
    }
    let intro = matches!(
        identity.boot,
        GbaBoot::StockIntro(_) | GbaBoot::OpenIntro(_)
    );
    let (image, entry) = match (identity.content, identity.boot) {
        (GbaContent::NoPak, _) if intro => (None, 0),
        (GbaContent::Cartridge(image), _) if intro => (Some((CARTRIDGE, image)), 0),
        (GbaContent::Cartridge(image), GbaBoot::DirectCart { .. }) => (Some((CARTRIDGE, image)), 1),
        (GbaContent::Multiboot(image), GbaBoot::DirectMultiboot { .. }) => {
            (Some((MULTIBOOT, image)), 2)
        }
        _ => return None,
    };
    let (open, bios) = match identity.boot.image() {
        BiosImage::Stock(digest) => (false, digest),
        BiosImage::Open(digest) => (true, digest),
    };
    let mut boot = vec![
        (ENTRY.into(), vec![entry]),
        (BIOS.into(), vec![open.into()]),
    ];
    if let Some((_, preset)) = identity.boot.entry() {
        boot.push((PRESET.into(), preset.to_be_bytes().into()));
    }
    if let Some(wiring) = &wiring {
        boot.push((BOARD.into(), wiring.record().into()));
    }
    if log_ports {
        boot.push((LOG_PORTS.into(), vec![1]));
    }
    if wiring.is_some_and(|wiring| wiring.gpio.is_some_and(|gpio| gpio.rtc)) {
        boot.push((RTC.into(), rtc_record(cold.rtc)));
        boot.extend(start.into_iter().flat_map(ClockStart::to_boot));
    }
    let durable = cold.save.iter().map(|bytes| DurableImage {
        role: SAVE.into(),
        sha256: Sha256::digest(bytes).into(),
        bytes: bytes.to_vec(),
    });
    Some(Row {
        name: "gba".into(),
        media: image
            .map(|(role, image)| medium(role, image.sha256, image.len))
            .into_iter()
            .collect(),
        firmware: vec![medium(BIOS, bios, BIOS_LEN as u64)],
        durable: durable.collect(),
        boot,
        ports: Vec::new(),
    })
}

fn rtc_record(clock: RtcSeed) -> Vec<u8> {
    let mut record = vec![
        clock.year,
        clock.month,
        clock.day,
        clock.weekday,
        clock.hour,
        clock.minute,
        clock.second,
        clock.control,
    ];
    record.extend(clock.subsecond.to_be_bytes());
    record
}

/// The core checks the values when the machine powers on.
fn rtc_from_record(record: &[u8]) -> Option<RtcSeed> {
    let (calendar, subsecond) = record.split_first_chunk::<8>()?;
    let [year, month, day, weekday, hour, minute, second, control] = *calendar;
    Some(RtcSeed {
        year,
        month,
        day,
        weekday,
        hour,
        minute,
        second,
        control,
        subsecond: u32::from_be_bytes(subsecond.try_into().ok()?),
    })
}

/// Whether the machine of a row runs the stock BIOS, which the user supplies.
pub(crate) fn needs_bios(console: &Row) -> bool {
    Boot::parse(console).is_some_and(|boot| !boot.open)
}

/// Power on the machine that `movie` was made on, once its manifest agrees with
/// itself. See [`from_manifest`].
///
/// # Errors
/// Refuses a movie without a manifest or of several machines, a damaged
/// manifest, and whatever [`from_manifest`] refuses.
pub fn from_movie(movie: &BenchMovie, media: GbaMedia) -> Result<GbaDesktop, ReplayLaunchError> {
    from_manifest(sole_row(movie)?, media)
}

fn sole_row(movie: &BenchMovie) -> Result<&SeatManifest, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    Ok(row)
}

/// Power on the machine that `row` describes, with the images in `media`.
/// Everything else that binds comes from the manifest. The session has no
/// store, so what the program saves stays in it.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, images that are not the movie's, and a
/// machine that is not the movie's in the end, naming the first difference.
pub fn from_manifest(row: &SeatManifest, media: GbaMedia) -> Result<GbaDesktop, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let boot = Boot::parse(console).ok_or(ReplayLaunchError::Unsupported)?;
    let start = clock_start(console)?;
    let role = boot.role().ok_or(ReplayLaunchError::Unsupported)?;
    let firmware = boot.check_files(console, &media)?;
    let session = match boot.wiring {
        Some(wiring) => power_on(
            firmware,
            game_pak(media.image, wiring)?,
            boot.cold,
            boot.log_ports,
        ),
        None => power_on_multiboot(media.image, boot.open, &firmware.bytes),
    }
    .map_err(ReplayLaunchError::Boot)?;
    let mut desktop = GbaDesktop::without_store(session, start);
    // Reports for the player, as at a normal launch. The guest cannot see them.
    desktop.session.set_guest_diagnostics(role == CARTRIDGE);
    let live = movie::seat_manifest(&mut desktop, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live)?;
    Ok(desktop)
}

fn clock_start(console: &Row) -> Result<Option<ClockStart>, Mismatch> {
    ClockStart::from_boot(&console.boot).map_err(|bad| Mismatch::Boot(bad.0))
}

fn game_pak(image: Vec<u8>, wiring: CartWiring) -> Result<GbaGamePak, Mismatch> {
    GbaGamePak::on_board(image.into(), wiring).map_err(|_| Mismatch::Medium(CARTRIDGE.into()))
}

/// What a boot record and the durable image say.
struct Boot {
    entry: GbaEntry,
    open: bool,
    /// `None` for a multiboot program and for a console without a Game Pak.
    wiring: Option<CartWiring>,
    log_ports: bool,
    cold: GbaCartInputs,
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
        let entry = match value(ENTRY)? {
            [0] => GbaEntry::Intro,
            [1] => GbaEntry::DirectCart,
            [2] => GbaEntry::DirectMultiboot,
            _ => return None,
        };
        let open = match value(BIOS)? {
            [0] => false,
            [1] => true,
            _ => return None,
        };
        let wiring = match (entry, value(BOARD)) {
            (GbaEntry::DirectMultiboot, _) | (GbaEntry::Intro, None) => None,
            (_, record) => Some(CartWiring::from_record(record?.try_into().ok()?)?),
        };
        let rtc = match value(RTC) {
            Some(record) => rtc_from_record(record)?,
            None => RtcSeed::default(),
        };
        let save = match &console.durable[..] {
            [] => None,
            [image] if image.role == SAVE => Some(image.bytes.as_slice().into()),
            _ => return None,
        };
        Some(Self {
            entry,
            open,
            wiring,
            log_ports: value(LOG_PORTS).is_some(),
            cold: GbaCartInputs { save, rtc },
        })
    }

    /// The role of the image that runs. `None` without a Game Pak.
    const fn role(&self) -> Option<&'static str> {
        match self.entry {
            GbaEntry::DirectMultiboot => Some(MULTIBOOT),
            GbaEntry::Intro | GbaEntry::DirectCart if self.wiring.is_some() => Some(CARTRIDGE),
            GbaEntry::Intro | GbaEntry::DirectCart => None,
        }
    }

    /// Check the image against the row, then choose the BIOS. The image comes
    /// first: a wrong one may not even fit the board, and then the refusal
    /// would not name it.
    fn check_files(&self, console: &Row, media: &GbaMedia) -> Result<GbaFirmware, Mismatch> {
        let role = self.role();
        let image = role.map(|role| {
            let digest = Sha256::digest(&media.image).into();
            medium(role, digest, media.image.len() as u64)
        });
        if console.media != image.as_slice() {
            return Err(Mismatch::Medium(role.unwrap_or(CARTRIDGE).into()));
        }
        let source = if self.open {
            GbaFirmwareSource::Open
        } else {
            GbaFirmwareSource::Stock
        };
        let (boot, bytes) = resolve_gba_firmware(source, self.entry, media.bios.as_deref())
            .map_err(|_| Mismatch::Firmware(BIOS.into()))?;
        Ok(GbaFirmware { boot, bytes })
    }
}
