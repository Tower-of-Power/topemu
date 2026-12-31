// SPDX-License-Identifier: MPL-2.0
//! Starting a Super Nintendo from the manifest of a movie (ADR-0042 §2.4,
//! "The manifest is also the recipe").
//!
//! | Part | Content |
//! | --- | --- |
//! | `name` | `snes` |
//! | `media` `cartridge` | the normalized program: no copier header, not interleaved (SHA-256) |
//! | `firmware` `ipl` | the boot ROM of the sound processor (SHA-256); left out when the free replacement runs |
//! | `firmware` `chip.program` | the program ROM of a NEC DSP on the cartridge, in packed little-endian words (SHA-256); left out without one |
//! | `firmware` `chip.data` | the data ROM of a NEC DSP or of a Cx4, likewise |
//! | `durable` `save` | what the battery keeps, at the start; left out for a cartridge without one |
//! | `boot` `board` | the name of the console board ([`Board::name`]), which is its revision and region |
//! | `boot` `mapper` | 1 byte: the wiring of the cartridge ([`Mapper::identity`]), also when it was inferred |
//! | `boot` `nec` | 2 bytes: the NEC DSP on the cartridge ([`NecChip::identity`]) and where its ports are ([`NecBusMap::identity`]); left out without one |
//! | `boot` `sram` | 5 bytes: the RAM on the cartridge in bytes, big-endian, then `1` when a battery keeps the save |
//! | `boot` `power` | 9 bytes: how RAM looks at power-on, `0` seeded or `1` zeros, then the seed, big-endian |
//! | `boot` `snes.rtc` | the clock of the cartridge at tick 0, see below; left out without one. The date is in it, so it does not enter the digest of the seat (ADR-0069 M2) |
//! | `boot` `clock.*` | [`ClockStart::to_boot`] pairs when the host gave the date (ADR-0069 M1) |
//! | `entries` | the device of each port, which is an option |
//!
//! `snes.rtc` is `0` for a clock as shipped and `1` for one at the fixed date.
//! A clock with a date of its own is `2`, the version of the record, its 16
//! registers, the ticks inside the second (`u16`) and the seconds that the
//! cartridge was away (`u64`), big-endian.
//!
//! A machine with a part that these keys do not describe has no row, and
//! [`SnesSession::unrecordable_part`] names the part.
use std::{fmt, num::NonZeroU64};

use sha2::{Digest as _, Sha256};
use top_core::snes::{
    CANONICAL_CX4_DATA, Cx4FirmwareInput, IplIdentity, NecBoardSpec, NecBusMap, NecChip,
    NecDataEncoding, NecFirmwareInput, NecProgramEncoding, RtcPersistRecord, SnesDebugExt as _,
    cart::Mapper, snes_cx4_digest_data_rom, snes_nec_digest_firmware_pair,
};
use top_host_api::clock::{ClockOrigin, ClockStart};
use top_session::{
    SNES_PORT_KEYS, SnesBoot, SnesBootError, SnesPeripheral, SnesSession,
    snes_peripheral_from_option,
};
use top_workbench::{
    BenchMovie, Console as Row, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw,
    SeatManifest,
};

use crate::{
    movie::{self, BadManifest, Mismatch},
    snes::{
        Board, BootMode, CLOCK_ROLE, IplRequest, PowerOnPolicy, RtcBootPolicy, RtcChipKind,
        SNES_RTC_KEY, cartridge_rtc,
    },
};

/// Names in the manifest. They are part of the movie format.
pub const CARTRIDGE: &str = "cartridge";
pub const IPL: &str = "ipl";
pub const CHIP_PROGRAM: &str = "chip.program";
pub const CHIP_DATA: &str = "chip.data";
pub const SAVE: &str = "save";
pub const BOARD: &str = "board";
pub const MAPPER: &str = "mapper";
pub const NEC: &str = "nec";
pub const SRAM: &str = "sram";
pub const POWER: &str = "power";
/// A key of the start (ADR-0069 M2), as its last part says.
pub const RTC: &str = SNES_RTC_KEY;

/// The files the host found for a movie.
#[derive(Clone, Copy, Default)]
pub struct SnesMedia<'a> {
    /// The normalized program.
    pub cartridge: &'a [u8],
    /// The boot ROM of the sound processor. It is left aside when the movie
    /// ran the free one. Empty when the host has none.
    pub ipl: &'a [u8],
    /// The program ROM of a NEC DSP on the cartridge, in packed little-endian
    /// words. Empty when the host has none.
    pub chip_program: &'a [u8],
    /// The data ROM of a NEC DSP or of a Cx4, likewise.
    pub chip_data: &'a [u8],
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe one Super Nintendo that can be started.
    Unsupported,
    /// The host has no file for this role.
    MissingMedia(&'static str),
    Boot(Box<SnesBootError>),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The console is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie is not of a single Super Nintendo"),
            Self::MissingMedia(role) => write!(f, "the movie needs a file: {role}"),
            Self::Boot(error) => write!(f, "the movie's console does not start: {error:?}"),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

pub(crate) fn replay_law(session: &SnesSession) -> ReplayLaw {
    let identity = session.replay_identity();
    ReplayLaw {
        core: "snes".into(),
        profile: "exact".into(),
        epoch: identity.behaviour_epoch,
        schema: identity.schema_digest,
        field_cut: 0,
    }
}

/// `None` for a machine that the row cannot describe.
pub(crate) fn console(session: &SnesSession) -> Option<Row> {
    if session.unrecordable_part().is_some() || !session.machine_altering_options().is_empty() {
        return None;
    }
    let identity = session.replay_identity();
    let cartridge = session.cartridge_identity();
    let medium = |role: &str, digest, size| Medium {
        role: role.into(),
        scheme: DigestScheme::Sha256,
        digest,
        size,
    };
    let mut firmware = match session.ipl_identity() {
        IplIdentity::OpenIpl(_) => Vec::new(),
        IplIdentity::StockIpl(digest) => vec![medium(IPL, digest, 64)],
    };
    let system = session.system();
    let nec = system.snes_nec_boot_identity();
    let images = [
        (CHIP_PROGRAM, system.snes_nec_prog_rom()),
        (
            CHIP_DATA,
            system
                .snes_nec_data_rom()
                .or_else(|| system.snes_cx4_data_rom()),
        ),
    ];
    for (role, image) in images {
        if let Some(image) = image {
            let digest = Sha256::digest(image).into();
            firmware.push(medium(role, digest, image.len() as u64));
        }
    }
    let save = session.battery_ram().map(|save| DurableImage {
        role: SAVE.into(),
        sha256: Sha256::digest(save).into(),
        bytes: save.to_vec(),
    });
    let ram = u32::try_from(session.cartridge_ram_bytes()).ok()?;
    let mut sram = ram.to_be_bytes().to_vec();
    sram.push(save.is_some().into());
    let mut power = vec![identity.power_profile];
    power.extend(identity.power_seed.to_be_bytes());
    let mut boot = vec![
        (BOARD.into(), identity.board.name().into()),
        (MAPPER.into(), vec![identity.mapper.identity()]),
        (SRAM.into(), sram),
        (POWER.into(), power),
    ];
    if let Some(nec) = nec {
        let part = vec![nec.chip.identity(), nec.bus_map.identity()];
        boot.push((NEC.into(), part));
    }
    if let Some(policy) = identity.rtc_boot {
        boot.push((RTC.into(), clock_bytes(policy)));
    }
    if let Some(start) = session.clock_start() {
        boot.extend(start.to_boot());
    }
    Some(Row {
        name: "snes".into(),
        media: vec![medium(CARTRIDGE, cartridge.sha256, cartridge.bytes)],
        firmware,
        durable: save.into_iter().collect(),
        boot,
        ports: Vec::new(),
    })
}

fn clock_bytes(policy: RtcBootPolicy) -> Vec<u8> {
    match policy {
        RtcBootPolicy::FactoryCold => vec![0],
        RtcBootPolicy::FixedEpoch => vec![1],
        RtcBootPolicy::ExplicitSeed {
            record,
            offline_elapsed_secs,
        } => {
            let mut bytes = vec![2, record.version];
            bytes.extend(record.nibbles);
            bytes.extend(record.subsecond_ticks.to_be_bytes());
            bytes.extend(offline_elapsed_secs.to_be_bytes());
            bytes
        }
    }
}

fn clock_policy(chip: RtcChipKind, bytes: &[u8]) -> Option<RtcBootPolicy> {
    match bytes {
        [0] => Some(RtcBootPolicy::FactoryCold),
        [1] => Some(RtcBootPolicy::FixedEpoch),
        [2, version, rest @ ..] => {
            let (nibbles, rest) = rest.split_first_chunk()?;
            let (ticks, away) = rest.split_first_chunk()?;
            let record = RtcPersistRecord {
                version: *version,
                chip,
                nibbles: *nibbles,
                subsecond_ticks: u16::from_be_bytes(*ticks),
            };
            let policy = RtcBootPolicy::ExplicitSeed {
                record,
                offline_elapsed_secs: u64::from_be_bytes(away.try_into().ok()?),
            };
            record.valid_for(chip).then_some(policy)
        }
        _ => None,
    }
}

/// The wirings that a row can have. The others have a part that no row
/// describes.
fn mapper(tag: u8) -> Option<Mapper> {
    let lorom = |lower_rom, full_sram| Mapper::LoRom {
        lower_rom,
        full_sram,
    };
    [
        lorom(false, false),
        lorom(true, false),
        lorom(false, true),
        lorom(true, true),
        Mapper::HiRom,
        Mapper::ExHiRom,
        Mapper::Sa1 { battery: false },
        Mapper::Sa1 { battery: true },
        Mapper::Sdd1,
        Mapper::Spc7110 { rtc: false },
        Mapper::Spc7110 { rtc: true },
        Mapper::Obc1 { mirrors: false },
        Mapper::Obc1 { mirrors: true },
        Mapper::SharpRtc,
        Mapper::Cx4 { two_rom: false },
        Mapper::Cx4 { two_rom: true },
    ]
    .into_iter()
    .find(|mapper| mapper.identity() == tag)
    .or_else(|| Mapper::from_super_fx_identity(tag))
}

/// The NEC DSP that two tags name.
fn nec(tags: &[u8]) -> Option<(NecChip, NecBusMap)> {
    let &[chip, bus_map] = tags else {
        return None;
    };
    let chips = [
        NecChip::Dsp1,
        NecChip::Dsp1a,
        NecChip::Dsp1b,
        NecChip::Dsp2,
        NecChip::Dsp3,
        NecChip::Dsp4,
        NecChip::St010,
        NecChip::St011,
    ];
    let maps = [
        NecBusMap::LoRomUpper,
        NecBusMap::LoRomUpperWide,
        NecBusMap::LoRomLower,
        NecBusMap::LoRomMesenDual,
        NecBusMap::HiRom,
        NecBusMap::Seta,
    ];
    Some((
        chips.into_iter().find(|part| part.identity() == chip)?,
        maps.into_iter().find(|map| map.identity() == bus_map)?,
    ))
}

/// What a boot record says.
struct Boot {
    board: Board,
    mapper: Mapper,
    nec: Option<(NecChip, NecBusMap)>,
    sram_len: usize,
    battery: bool,
    power: PowerOnPolicy,
    clock: RtcBootPolicy,
    clock_start: Option<ClockStart>,
}

impl Boot {
    fn parse(console: &Row) -> Result<Self, ReplayLaunchError> {
        let start = ClockStart::from_boot(&console.boot)
            .map_err(|bad| ReplayLaunchError::Mismatch(Mismatch::Boot(bad.0)))?;
        Self::fields(console, start).ok_or(ReplayLaunchError::Unsupported)
    }

    /// `None` for a record that this family does not write. A key that is only
    /// surplus is found when the machines are compared.
    fn fields(console: &Row, start: Option<ClockStart>) -> Option<Self> {
        let value = |key: &str| {
            let pair = console.boot.iter().find(|(name, _)| name == key);
            pair.map(|(_, value)| value.as_slice())
        };
        let &[tag] = value(MAPPER)? else {
            return None;
        };
        let mapper = mapper(tag)?;
        let nec = match value(NEC) {
            Some(tags) => Some(nec(tags)?),
            None => None,
        };
        let (sram_len, battery) = value(SRAM)?.split_first_chunk()?;
        let battery = match battery {
            [0] => false,
            [1] => true,
            _ => return None,
        };
        let (profile, seed) = value(POWER)?.split_first()?;
        let seed = u64::from_be_bytes(seed.try_into().ok()?);
        let power = match (profile, seed) {
            (0, seed) => PowerOnPolicy::Seeded(seed),
            (1, 0) => PowerOnPolicy::Zeroed,
            _ => return None,
        };
        let clock = match cartridge_rtc(mapper) {
            Some(chip) => clock_policy(chip, value(RTC)?)?,
            None => RtcBootPolicy::FactoryCold,
        };
        Some(Self {
            board: Board::parse(std::str::from_utf8(value(BOARD)?).ok()?)?,
            mapper,
            nec,
            sram_len: u32::from_be_bytes(*sram_len).try_into().ok()?,
            battery,
            power,
            clock,
            clock_start: start.filter(|_| cartridge_rtc(mapper).is_some()),
        })
    }
}

fn single(movie: &BenchMovie) -> Option<&SeatManifest> {
    match &movie.manifest {
        Manifest::Bound { seats, .. } => match &seats[..] {
            [row] => Some(row),
            _ => None,
        },
        _ => None,
    }
}

/// Whether the movie ran the boot ROM of the sound processor, and not the free
/// replacement.
#[must_use]
pub fn needs_ipl(movie: &BenchMovie) -> bool {
    single(movie).is_some_and(|row| {
        let mut images = row.consoles.iter().flat_map(|console| &console.firmware);
        images.any(|image| image.role == IPL)
    })
}

/// The image that the host has for `role`, when the row names one.
fn image<'a>(
    console: &Row,
    role: &'static str,
    held: &'a [u8],
) -> Result<Option<&'a [u8]>, ReplayLaunchError> {
    let Some(image) = console.firmware.iter().find(|image| image.role == role) else {
        return Ok(None);
    };
    if held.is_empty() {
        return Err(ReplayLaunchError::MissingMedia(role));
    }
    if is_other(held, image) {
        let firmware = Mismatch::Firmware(role.into());
        return Err(ReplayLaunchError::Mismatch(firmware));
    }
    Ok(Some(held))
}

fn is_other(held: &[u8], medium: &Medium) -> bool {
    medium.digest != *Sha256::digest(held)
}

/// Boot the cartridge with the images of its chip. [`image`] has compared them
/// with the row, so boot checks them against their own digests.
#[allow(clippy::result_large_err)]
fn power_on(
    boot: SnesBoot<'_>,
    nec: Option<(NecChip, NecBusMap)>,
    [program, data]: [Option<&[u8]>; 2],
    clock: RtcBootPolicy,
) -> Result<SnesSession, SnesBootError> {
    if let Some((chip, bus_map)) = nec {
        let spec = NecBoardSpec {
            chip,
            bus_map,
            mapper: boot.mapper,
            sram_bytes: boot.sram_len,
            pcb: None,
        };
        let pair = chip.canonical_pair();
        let expected = snes_nec_digest_firmware_pair(
            pair.stem,
            pair.program_role_id,
            pair.data_role_id,
            program.unwrap_or_default(),
            data.unwrap_or_default(),
        );
        let firmware = NecFirmwareInput::Split {
            program,
            program_encoding: NecProgramEncoding::PackedLe,
            data,
            data_encoding: NecDataEncoding::PackedLe,
        };
        SnesSession::boot_with_nec(boot, spec, &expected, firmware)
    } else if let (Mapper::Cx4 { .. }, Some(data)) = (boot.mapper, data) {
        let expected = snes_cx4_digest_data_rom(CANONICAL_CX4_DATA.role_id, data);
        SnesSession::boot_with_cx4(boot, &expected, Cx4FirmwareInput::Single(data))
    } else {
        SnesSession::boot_with_rtc(boot, clock)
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
    media: SnesMedia<'_>,
) -> Result<SnesSession, ReplayLaunchError> {
    let row = single(movie).ok_or(ReplayLaunchError::Unsupported)?;
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    from_manifest(row, media)
}

/// Power on the console that `row` describes. Everything that binds comes from
/// the row, the save and the clock too. The session keeps no clock for the
/// host, so what the game sets stays in it.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, a missing or another cartridge or boot ROM,
/// a save that does not fit, and a console that is not the movie's in the end,
/// naming the first difference.
pub fn from_manifest(
    row: &SeatManifest,
    media: SnesMedia<'_>,
) -> Result<SnesSession, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let boot = Boot::parse(console)?;
    let save = match &console.durable[..] {
        [] => None,
        [image] if image.role == SAVE => Some(image.bytes.as_slice()),
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let [cartridge] = &console.media[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    if media.cartridge.is_empty() {
        return Err(ReplayLaunchError::MissingMedia(CARTRIDGE));
    }
    // Another cartridge or firmware may not even start, and then the refusal
    // would not name it.
    if is_other(media.cartridge, cartridge) {
        let medium = Mismatch::Medium(CARTRIDGE.into());
        return Err(ReplayLaunchError::Mismatch(medium));
    }
    let ipl = match image(console, IPL, media.ipl)? {
        None => IplRequest::OpenIpl,
        ipl => IplRequest::StockIpl(ipl),
    };
    let chip = [
        image(console, CHIP_PROGRAM, media.chip_program)?,
        image(console, CHIP_DATA, media.chip_data)?,
    ];
    let mut session = power_on(
        SnesBoot {
            board: boot.board,
            mapper: boot.mapper,
            rom: media.cartridge.into(),
            sram_len: boot.sram_len,
            battery_backed: boot.battery,
            initial_sram: save,
            power: boot.power,
            instance: NonZeroU64::MIN,
            ipl,
            mode: BootMode::Play,
            peripherals: ports(row),
            machine_altering_options: Vec::new(),
        },
        boot.nec,
        chip,
        boot.clock,
    )
    .map_err(|error| ReplayLaunchError::Boot(Box::new(error)))?;
    if let Some(start) = boot.clock_start {
        session.set_clock_origin(ClockOrigin::of(&start, &[], CLOCK_ROLE));
        session.set_clock_start(start);
    }
    let live = movie::seat_manifest(&mut session, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)?;
    Ok(session)
}

/// What this build does not know is found by the comparison, which names it.
fn ports(row: &SeatManifest) -> [SnesPeripheral; 2] {
    [0, 1].map(|port| {
        let entry = row
            .entries
            .iter()
            .find(|entry| entry.id == SNES_PORT_KEYS[port]);
        entry
            .and_then(|entry| snes_peripheral_from_option(port, &entry.value))
            .unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOROM: Mapper = Mapper::LoRom {
        lower_rom: false,
        full_sram: false,
    };

    /// Runs in place.
    fn rom() -> Box<[u8]> {
        let mut rom = vec![0; 0x8000];
        rom[..2].copy_from_slice(&[0x80, 0xfe]);
        rom[0x7ffc..0x7ffe].copy_from_slice(&0x8000u16.to_le_bytes());
        rom.into()
    }

    fn session(options: &[&str]) -> SnesSession {
        SnesSession::boot(SnesBoot {
            board: Board::Pal1Chip213,
            mapper: LOROM,
            rom: rom(),
            sram_len: 0x2000,
            battery_backed: true,
            initial_sram: Some(&[0x3c; 0x2000]),
            power: PowerOnPolicy::Seeded(7),
            instance: NonZeroU64::MIN,
            ipl: IplRequest::OpenIpl,
            mode: BootMode::Play,
            peripherals: [SnesPeripheral::Mouse, SnesPeripheral::SuperScope],
            machine_altering_options: options.iter().map(|&key| key.into()).collect(),
        })
        .unwrap()
    }

    fn row() -> SeatManifest {
        movie::seat_manifest(&mut session(&[]), "test", &[]).unwrap()
    }

    fn start(row: &SeatManifest) -> Result<SnesSession, ReplayLaunchError> {
        let cartridge = &rom();
        from_manifest(
            row,
            SnesMedia {
                cartridge,
                ..SnesMedia::default()
            },
        )
    }

    fn refused(row: &SeatManifest) -> Mismatch {
        match start(row) {
            Err(ReplayLaunchError::Mismatch(mismatch)) => mismatch,
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("another console was accepted"),
        }
    }

    #[test]
    fn the_row_holds_the_whole_console() {
        let row = row();
        let console = &row.consoles[0];
        assert_eq!(console.media[0].size, 0x8000);
        assert_eq!(console.durable[0].bytes, [0x3c; 0x2000]);
        assert!(console.firmware.is_empty());

        let session = start(&row).unwrap();
        let identity = session.replay_identity();
        assert_eq!(identity.board, Board::Pal1Chip213);
        assert_eq!(identity.mapper, LOROM);
        assert_eq!((identity.power_profile, identity.power_seed), (0, 7));
        assert_eq!(
            identity.peripherals,
            [SnesPeripheral::Mouse, SnesPeripheral::SuperScope]
        );
        assert_eq!(session.battery_ram(), Some(&[0x3c; 0x2000][..]));
    }

    #[test]
    fn each_wiring_that_can_record_is_read_back() {
        let tags: Vec<_> = (0..=u8::MAX).filter(|&tag| mapper(tag).is_some()).collect();
        for &tag in &tags {
            assert_eq!(mapper(tag).unwrap().identity(), tag);
        }
        // LoROM to ExHiROM, SA-1, Cx4, Super FX, S-DD1 to the S-RTC.
        let expected: Vec<_> = (0..=5)
            .chain(0x20..=0x21)
            .chain(0x30..=0x31)
            .chain([0x40])
            .chain(0x42..=0x49)
            .chain(0x50..=0x55)
            .collect();
        assert_eq!(tags, expected);
    }

    #[test]
    fn each_nec_dsp_is_read_back() {
        for chip in 0..8 {
            for bus_map in 0..6 {
                let (part, map) = nec(&[chip, bus_map]).unwrap();
                assert_eq!((part.identity(), map.identity()), (chip, bus_map));
            }
        }
        for tags in [&[][..], &[0], &[8, 0], &[0, 6], &[0, 0, 0]] {
            assert_eq!(nec(tags), None);
        }
    }

    #[test]
    fn each_start_of_a_clock_is_read_back() {
        for chip in [RtcChipKind::EpsonRtc4513, RtcChipKind::SharpSrtc] {
            let date = top_host_api::clock::CivilTime::Y2000;
            let record = RtcPersistRecord {
                subsecond_ticks: 0x1234,
                ..RtcPersistRecord::set_to(chip, date)
            };
            let set = RtcBootPolicy::ExplicitSeed {
                record,
                offline_elapsed_secs: 86_400,
            };
            for policy in [RtcBootPolicy::FactoryCold, RtcBootPolicy::FixedEpoch, set] {
                assert_eq!(clock_policy(chip, &clock_bytes(policy)), Some(policy));
            }
            let bytes = clock_bytes(set);
            assert_eq!(clock_policy(chip, &bytes[..bytes.len() - 1]), None);
            assert_eq!(clock_policy(chip, &[&bytes[..], &[0]].concat()), None);
            let mut wrong = bytes;
            wrong[2] = 16;
            assert_eq!(clock_policy(chip, &wrong), None);
        }
    }

    #[test]
    fn a_row_that_is_not_this_console_is_named() {
        let mut other = row();
        other.consoles[0].media[0].digest[0] ^= 1;
        assert_eq!(refused(&other), Mismatch::Medium(CARTRIDGE.into()));

        let mut other = row();
        other.law.epoch += 1;
        assert_eq!(refused(&other), Mismatch::Epoch(other.law.epoch));

        let mut other = row();
        let port = other.entries.iter_mut().find(|e| e.id == SNES_PORT_KEYS[1]);
        port.unwrap().value = "of_another_build".into();
        assert_eq!(refused(&other), Mismatch::Entry(SNES_PORT_KEYS[1].into()));

        let mut other = row();
        other.consoles[0].boot.push((RTC.into(), vec![0]));
        assert_eq!(refused(&other), Mismatch::Boot(RTC.into()));

        let mut other = row();
        let ipl = Medium {
            role: IPL.into(),
            size: 64,
            ..other.consoles[0].media[0].clone()
        };
        other.consoles[0].firmware.push(ipl);
        assert!(matches!(
            start(&other),
            Err(ReplayLaunchError::MissingMedia(IPL))
        ));
        let media = SnesMedia {
            cartridge: &rom(),
            ipl: &[0; 64],
            ..SnesMedia::default()
        };
        assert!(matches!(
            from_manifest(&other, media),
            Err(ReplayLaunchError::Mismatch(Mismatch::Firmware(role))) if role == IPL
        ));
        assert!(matches!(
            from_manifest(&row(), SnesMedia::default()),
            Err(ReplayLaunchError::MissingMedia(CARTRIDGE))
        ));

        let damages: [fn(&mut Row); 6] = [
            |console| console.boot.clear(),
            |console| console.boot[0].1 = b"another board".to_vec(),
            |console| console.boot[1].1 = vec![0x80],
            |console| console.boot[2].1.push(0),
            |console| console.boot[3].1[0] = 2,
            |console| console.durable[0].role = "other".into(),
        ];
        for damage in damages {
            let mut other = row();
            damage(&mut other.consoles[0]);
            assert!(matches!(start(&other), Err(ReplayLaunchError::Unsupported)));
        }
    }

    #[test]
    fn a_machine_with_an_unknown_change_has_no_row() {
        assert!(console(&session(&[])).is_some());
        assert!(console(&session(&["snes.no_sprite_limit"])).is_none());
    }
}
