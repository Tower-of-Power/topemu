// SPDX-License-Identifier: MPL-2.0
//! Starting an NES, a Famicom or a Famicom Disk System from the manifest of a
//! movie (ADR-0042 §2.4, "The manifest is also the recipe").
//!
//! | Part | Content |
//! | --- | --- |
//! | `name` | `nes` |
//! | `media` `cartridge` | the cartridge file with its header, after its patches (SHA-256) |
//! | `media` `disk` | the disk image, in place of a cartridge (SHA-256) |
//! | `firmware` `bios` | the BIOS of the RAM adapter (SHA-256); only with a disk |
//! | `durable` `save` | at power-on: the RAM that the battery keeps, first the program RAM and then the RAM inside the chip, or the changes to the disk; left out without any |
//! | `boot` `config` | [`NesConfig::identity_bytes`]: console, phases, program RAM policy, sound routing, mixer and how RAM looks at power-on |
//! | `boot` `board` | 6 bytes: what the loader was told besides the file, see below; only with a cartridge |
//! | `boot` `write_protected` | 1 byte: `1` when the tab of the disk is out; only with a disk |
//! | `boot` `patches` | the digests of the patches, 32 bytes each; left out without any |
//! | `boot` `crop` | the part of the picture that is shown, as the option says it: a light gun points inside it |
//! | `boot` `identity` | the fingerprint of the machine, which binds all of the above |
//! | `entries` | the choices of region and console, the device of each port, the sprite limit |
//!
//! `board` holds timing, console, mapper (`u16`, big-endian), submapper and bus
//! conflicts. All ones say that the loader decides.
//!
//! A machine with a part that these keys do not describe has no row, and
//! [`NesSession::unrecordable_part`] names the part. The Famicom Network
//! System, the VS. System and the `PlayChoice-10` have no session: the loader
//! refuses them by name.
use std::{fmt, num::NonZeroU64};

use sha2::{Digest as _, Sha256};
use top_content::nes::{
    self as content,
    container::{Console as ConsoleKind, HardwareFields, Timing},
    loader::{Load, LoadError},
};
use top_core::{
    System,
    nes::{
        ExpansionAudioRouting, FdsBoard, NesBoard, NesBootMedia, NesConfig, NesConsoleProfile,
        NesMixerRevision, NromPrgRamPolicy, PowerOnRamPattern, prelude::*,
    },
};
use top_session::{
    NES_CONSOLE_KEY, NES_JOYPAD, NES_PORT_KEYS, NES_REGION_KEY, NES_SPRITE_LIMIT_KEY, NesBootError,
    NesBootOptions, NesConsoleChoice, NesCropPreset, NesRegionChoice, NesSession,
    nes_port_device_from_option,
};
use top_workbench::{
    BenchMovie, Console as Row, DigestScheme, DurableImage, Manifest, Medium, ReplayLaw,
    SeatManifest,
};

use crate::{
    movie::{self, BadManifest, Mismatch},
    nes::{NesLaunchError, conflicting_board},
};

/// Names in the manifest. They are part of the movie format.
pub const CARTRIDGE: &str = "cartridge";
pub const DISK: &str = "disk";
pub const BIOS: &str = "bios";
pub const SAVE: &str = "save";
pub const CONFIG: &str = "config";
pub const BOARD: &str = "board";
pub const WRITE_PROTECTED: &str = "write_protected";
pub const PATCHES: &str = "patches";
pub const CROP: &str = "crop";
pub const IDENTITY: &str = "identity";

/// The files the host found for a movie.
#[derive(Clone, Copy, Default)]
pub struct NesMedia<'a> {
    /// The cartridge file or the disk image.
    pub image: &'a [u8],
    /// The BIOS of the RAM adapter. Empty when the host has none.
    pub bios: &'a [u8],
}

#[derive(Debug)]
pub enum ReplayLaunchError {
    /// The row does not describe one console that can be started.
    Unsupported,
    /// The host has no file for this role.
    MissingMedia(&'static str),
    Boot(Box<NesLaunchError>),
    /// The manifest disagrees with itself.
    Manifest(BadManifest),
    /// The console is not the movie's.
    Mismatch(Mismatch),
}

impl fmt::Display for ReplayLaunchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("the movie is not of a single NES or Famicom"),
            Self::MissingMedia(role) => write!(f, "the movie needs a file: {role}"),
            Self::Boot(error) => write!(f, "the movie's console does not start: {error}"),
            Self::Manifest(error) => error.fmt(f),
            Self::Mismatch(mismatch) => mismatch.fmt(f),
        }
    }
}

impl std::error::Error for ReplayLaunchError {}

impl From<NesLaunchError> for ReplayLaunchError {
    fn from(error: NesLaunchError) -> Self {
        Self::Boot(Box::new(error))
    }
}

pub(crate) fn replay_law(session: &NesSession) -> ReplayLaw {
    let identity = session.peer_identity();
    ReplayLaw {
        core: "nes".into(),
        profile: "exact".into(),
        epoch: identity.behaviour_epoch,
        schema: identity.schema,
        field_cut: 0,
    }
}

/// `None` for a machine that the row cannot describe.
pub(crate) fn console(session: &NesSession) -> Option<Row> {
    let mut changes = session.machine_altering_options().iter();
    if session.unrecordable_part().is_some() || changes.any(|key| key != NES_SPRITE_LIMIT_KEY) {
        return None;
    }
    let system = session.system();
    let medium = |role: &str, digest, size| Medium {
        role: role.into(),
        scheme: DigestScheme::Sha256,
        digest,
        size,
    };
    let mut boot = vec![(CONFIG.into(), system.nes_config().identity_bytes().to_vec())];
    let (media, firmware) = if let Some(disk) = system.nes_fds() {
        boot.push((WRITE_PROTECTED.into(), vec![disk.write_protected().into()]));
        let bios = medium(BIOS, disk.bios_sha256(), disk.prg_len() as u64);
        (
            medium(DISK, disk.payload_sha256(), disk.image_len()),
            vec![bios],
        )
    } else {
        let cartridge = session.cartridge_identity()?;
        boot.push((BOARD.into(), board_bytes(session.hardware_fields()?)?));
        (
            medium(CARTRIDGE, cartridge.sha256, cartridge.bytes),
            Vec::new(),
        )
    };
    let patches = system.nes_patch_digests();
    if !patches.is_empty() {
        boot.push((PATCHES.into(), patches.concat()));
    }
    boot.push((CROP.into(), session.crop_preset().as_str().into()));
    boot.push((IDENTITY.into(), session.peer_identity().fingerprint.into()));
    let save = session.power_on_save().map(|save| DurableImage {
        role: SAVE.into(),
        sha256: Sha256::digest(save).into(),
        bytes: save.to_vec(),
    });
    Some(Row {
        name: "nes".into(),
        media: vec![media],
        firmware,
        durable: save.into_iter().collect(),
        boot,
        ports: Vec::new(),
    })
}

const TIMINGS: [Timing; 4] = [
    Timing::Ntsc,
    Timing::Pal,
    Timing::MultiRegion,
    Timing::Dendy,
];
const CONSOLES: [ConsoleKind; 4] = [
    ConsoleKind::Nes,
    ConsoleKind::Nes101,
    ConsoleKind::Famicom,
    ConsoleKind::AvFamicom,
];

/// `None` for a field that no host sets and the record has no place for.
fn board_bytes(fields: &HardwareFields) -> Option<Vec<u8>> {
    let described = HardwareFields {
        timing: fields.timing,
        console: fields.console,
        mapper: fields.mapper,
        submapper: fields.submapper,
        bus_conflicts: fields.bus_conflicts,
        ..HardwareFields::default()
    };
    if *fields != described {
        return None;
    }
    let timing = fields
        .timing
        .and_then(|timing| (0..).zip(TIMINGS).find(|(_, other)| *other == timing));
    let console = fields
        .console
        .and_then(|console| (0..).zip(CONSOLES).find(|(_, other)| *other == console));
    let [high, low] = fields.mapper.unwrap_or(u16::MAX).to_be_bytes();
    Some(vec![
        timing.map_or(u8::MAX, |(tag, _)| tag),
        console.map_or(u8::MAX, |(tag, _)| tag),
        high,
        low,
        fields.submapper.unwrap_or(u8::MAX),
        fields.bus_conflicts.map_or(u8::MAX, u8::from),
    ])
}

fn board_fields(bytes: &[u8]) -> Option<HardwareFields> {
    /// The outer `None` is for a tag that is not in the list.
    fn tagged<T: Copy>(tag: u8, all: &[T]) -> Option<Option<T>> {
        if tag == u8::MAX {
            return Some(None);
        }
        all.get(usize::from(tag)).copied().map(Some)
    }

    let &[timing, console, high, low, submapper, conflicts] = bytes else {
        return None;
    };
    let mapper = u16::from_be_bytes([high, low]);
    Some(HardwareFields {
        timing: tagged(timing, &TIMINGS)?,
        console: tagged(console, &CONSOLES)?,
        mapper: (mapper != u16::MAX).then_some(mapper),
        submapper: (submapper != u8::MAX).then_some(submapper),
        bus_conflicts: tagged(conflicts, &[false, true])?,
        ..HardwareFields::default()
    })
}

/// `None` for bytes that [`NesConfig::identity_bytes`] does not write.
fn config(bytes: &[u8]) -> Option<NesConfig> {
    let &[
        profile,
        phase,
        alignment,
        ram,
        routing,
        mixer,
        pattern,
        ref seed @ ..,
    ] = bytes
    else {
        return None;
    };
    let seed = u64::from_le_bytes(seed.try_into().ok()?);
    let mut config = NesConfig::new(NesConsoleProfile::from_u8(profile)?);
    config.initial_put_phase = phase == 1;
    config.initial_ppu_alignment = alignment;
    config.nrom_prg_ram = [
        NromPrgRamPolicy::HeaderOnly,
        NromPrgRamPolicy::Always8KiB,
        NromPrgRamPolicy::Never,
    ]
    .into_iter()
    .find(|policy| *policy as u8 == ram)?;
    config.expansion_routing = ExpansionAudioRouting::from_u8(routing)?;
    config.mixer_revision = NesMixerRevision::from_u8(mixer)?;
    config.ram_pattern = match pattern {
        0 => PowerOnRamPattern::AllZero,
        1 => PowerOnRamPattern::AllFf,
        2 => PowerOnRamPattern::Alternating4Bytes,
        3 => PowerOnRamPattern::DeterministicPattern(seed),
        _ => return None,
    };
    (config.identity_bytes()[..] == *bytes).then_some(config)
}

/// The medium in the console.
#[derive(Clone, Copy)]
enum Slot {
    Cartridge(HardwareFields),
    Disk { write_protected: bool },
}

impl Slot {
    const fn role(self) -> &'static str {
        match self {
            Self::Cartridge(_) => CARTRIDGE,
            Self::Disk { .. } => DISK,
        }
    }
}

/// What a boot record says.
struct Boot {
    config: NesConfig,
    slot: Slot,
    patches: Vec<[u8; 32]>,
    crop: NesCropPreset,
}

impl Boot {
    /// `None` for a record that this family does not write. A key that is only
    /// surplus is found when the machines are compared.
    fn parse(console: &Row) -> Option<Self> {
        let value = |key: &str| {
            let pair = console.boot.iter().find(|(name, _)| name == key);
            pair.map(|(_, value)| value.as_slice())
        };
        let [medium] = &console.media[..] else {
            return None;
        };
        let slot = match medium.role.as_str() {
            CARTRIDGE => Slot::Cartridge(board_fields(value(BOARD)?)?),
            DISK => Slot::Disk {
                write_protected: match value(WRITE_PROTECTED)? {
                    [0] => false,
                    [1] => true,
                    _ => return None,
                },
            },
            _ => return None,
        };
        let (patches, rest) = value(PATCHES).unwrap_or_default().as_chunks();
        rest.is_empty().then_some(())?;
        Some(Self {
            config: config(value(CONFIG)?)?,
            slot,
            patches: patches.to_vec(),
            crop: NesCropPreset::parse(std::str::from_utf8(value(CROP)?).ok()?)?,
        })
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
    media: NesMedia<'_>,
) -> Result<NesSession, ReplayLaunchError> {
    let Manifest::Bound { seats, .. } = &movie.manifest else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let [row] = &seats[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    movie::check_digests(&movie.manifest).map_err(ReplayLaunchError::Manifest)?;
    from_manifest(row, media)
}

/// Power on the console that `row` describes. Everything that binds comes from
/// the row, the save too.
///
/// The caller has checked the row with [`movie::check_digests`].
///
/// # Errors
/// Refuses a row of another shape, a missing or another cartridge, disk or
/// BIOS, a save that does not fit, and a console that is not the movie's in the
/// end, naming the first difference.
pub fn from_manifest(
    row: &SeatManifest,
    media: NesMedia<'_>,
) -> Result<NesSession, ReplayLaunchError> {
    let [console] = &row.consoles[..] else {
        return Err(ReplayLaunchError::Unsupported);
    };
    let boot = Boot::parse(console).ok_or(ReplayLaunchError::Unsupported)?;
    let save = match &console.durable[..] {
        [] => None,
        [image] if image.role == SAVE => Some(image.bytes.as_slice()),
        _ => return Err(ReplayLaunchError::Unsupported),
    };
    let role = boot.slot.role();
    if media.image.is_empty() {
        return Err(ReplayLaunchError::MissingMedia(role));
    }
    // Another medium or BIOS may not even start, and then the refusal would not
    // name it.
    let other = |image: &[u8], medium: &Medium| medium.digest != *Sha256::digest(image);
    if other(media.image, &console.media[0]) {
        let medium = Mismatch::Medium(role.into());
        return Err(ReplayLaunchError::Mismatch(medium));
    }
    let mut session = match (boot.slot, &console.firmware[..]) {
        (Slot::Cartridge(fields), _) => cartridge(row, &boot, &fields, media.image, save)?,
        (Slot::Disk { .. }, [bios]) if bios.role == BIOS && media.bios.is_empty() => {
            return Err(ReplayLaunchError::MissingMedia(BIOS));
        }
        (Slot::Disk { write_protected }, [bios]) => {
            if bios.role != BIOS || other(media.bios, bios) {
                let firmware = Mismatch::Firmware(bios.role.clone());
                return Err(ReplayLaunchError::Mismatch(firmware));
            }
            let board = FdsBoard::mount_verified(
                Some(media.bios),
                bios.digest,
                media.image,
                save,
                write_protected,
            )
            .map_err(NesLaunchError::Fds)?;
            let system = System::nes_power_on_board_media(
                boot.config,
                NesBoard::Fds(board),
                power_on_media(&boot, None),
                NonZeroU64::MIN,
            )
            .map_err(|error| NesLaunchError::Boot(NesBootError::PowerOn(error)))?;
            NesSession::from_system_with_options(system, options(row, &boot))
        }
        (Slot::Disk { .. }, _) => return Err(ReplayLaunchError::Unsupported),
    };
    let live = movie::seat_manifest(&mut session, &row.system, &[])
        .ok_or(ReplayLaunchError::Unsupported)?;
    movie::compare(row, &live).map_err(ReplayLaunchError::Mismatch)?;
    Ok(session)
}

const fn power_on_media<'a>(boot: &'a Boot, save: Option<&'a [u8]>) -> NesBootMedia<'a> {
    NesBootMedia {
        patch_digests: boot.patches.as_slice(),
        battery_ram: save,
        tape: None,
    }
}

fn cartridge(
    row: &SeatManifest,
    boot: &Boot,
    fields: &HardwareFields,
    image: &[u8],
    save: Option<&[u8]>,
) -> Result<NesSession, NesLaunchError> {
    let cart = match content::resolve(image, fields)
        .map_err(NesLaunchError::Load)?
        .media
    {
        Load::Cartridge(cart) => cart,
        Load::Other(media) => return Err(NesLaunchError::Load(LoadError::OtherMedia(media))),
    };
    let mut options = options(row, boot);
    options.conflicting_board_override = fields.mapper.is_some() && conflicting_board(&cart);
    NesSession::boot_resolved(
        boot.config,
        &cart,
        image.into(),
        *fields,
        power_on_media(boot, save),
        options,
        None,
        NonZeroU64::MIN,
    )
    .map_err(NesLaunchError::Boot)
}

/// What this build does not know is found by the comparison, which names it.
fn options(row: &SeatManifest, boot: &Boot) -> NesBootOptions {
    let value = |key: &str| {
        let entry = row.entries.iter().find(|entry| entry.id == key);
        entry.map_or("", |entry| entry.value.as_str())
    };
    let mut options = NesBootOptions {
        crop: boot.crop,
        region_choice: NesRegionChoice::parse(value(NES_REGION_KEY)).unwrap_or_default(),
        console_choice: NesConsoleChoice::parse(value(NES_CONSOLE_KEY)).unwrap_or_default(),
        port_devices: NES_PORT_KEYS
            .map(|key| nes_port_device_from_option(value(key)).unwrap_or(NES_JOYPAD)),
        ..NesBootOptions::default()
    };
    if let PowerOnRamPattern::DeterministicPattern(seed) = boot.config.ram_pattern {
        options.power_on_ram_seed = seed;
    }
    if value(NES_SPRITE_LIMIT_KEY) == "on" {
        options
            .machine_altering_options
            .push(NES_SPRITE_LIMIT_KEY.into());
    }
    options
}

#[cfg(test)]
mod tests {
    use top_session::{NES_VAUS, NES_ZAPPER, NesPowerOnRamChoice};

    use super::*;
    use crate::nes::{NesLaunch, build_nes_session_from_bytes, fds_tests as fds};

    const RAM: [u8; 0x2000] = [0x3c; 0x2000];

    /// Runs in place, with a battery.
    fn rom() -> Vec<u8> {
        let mut rom = vec![0; 16 + 0x4000];
        rom[..9].copy_from_slice(b"NES\x1a\x01\x00\x02\x00\x01");
        rom[16..19].copy_from_slice(&[0x4c, 0x00, 0xc0]);
        rom[16 + 0x3ffc..16 + 0x3ffe].copy_from_slice(&[0x00, 0xc0]);
        rom
    }

    fn settings() -> NesLaunch<'static> {
        NesLaunch {
            region: NesRegionChoice::Pal,
            power_on_ram: NesPowerOnRamChoice::Seeded,
            port_devices: [NES_VAUS, NES_ZAPPER],
            initial_battery: Some(&RAM),
            crop: NesCropPreset::All8,
            ..NesLaunch::default()
        }
    }

    fn session(launch: &NesLaunch<'_>) -> NesSession {
        build_nes_session_from_bytes(&rom(), launch).unwrap()
    }

    fn row() -> SeatManifest {
        movie::seat_manifest(&mut session(&settings()), "test", &[]).unwrap()
    }

    fn disk_row() -> SeatManifest {
        let mut session = fds::session(&fds::disk(), None);
        movie::seat_manifest(&mut session, "test", &[]).unwrap()
    }

    fn start(row: &SeatManifest) -> Result<NesSession, ReplayLaunchError> {
        let media = NesMedia {
            image: &rom(),
            bios: &[],
        };
        from_manifest(row, media)
    }

    fn start_disk(row: &SeatManifest, bios: &[u8]) -> Result<NesSession, ReplayLaunchError> {
        let media = NesMedia {
            image: &fds::disk(),
            bios,
        };
        from_manifest(row, media)
    }

    fn mismatch(started: Result<NesSession, ReplayLaunchError>) -> Mismatch {
        match started {
            Err(ReplayLaunchError::Mismatch(mismatch)) => mismatch,
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("another console was accepted"),
        }
    }

    #[test]
    fn the_row_holds_the_whole_console() {
        let row = row();
        let console = &row.consoles[0];
        assert_eq!(console.media[0].role, CARTRIDGE);
        assert_eq!(console.media[0].size, 16 + 0x4000);
        assert_eq!(console.durable[0].bytes, RAM);
        assert!(console.firmware.is_empty());

        let session = start(&row).unwrap();
        let config = session.system().nes_config();
        assert_eq!(config.profile, NesConsoleProfile::PalNes);
        let seed = settings().power_on_ram_seed;
        assert_eq!(
            config.ram_pattern,
            PowerOnRamPattern::DeterministicPattern(seed)
        );
        assert_eq!(session.crop_preset(), NesCropPreset::All8);
        assert_eq!(session.power_on_save(), Some(&RAM[..]));
    }

    #[test]
    fn the_row_of_a_disk_holds_the_bios_and_the_tab() {
        let row = disk_row();
        let console = &row.consoles[0];
        assert_eq!(console.media[0].role, DISK);
        assert_eq!(console.media[0].size, fds::disk().len() as u64);
        assert_eq!(console.firmware[0].role, BIOS);
        let tab = |row: &SeatManifest| {
            let session = start_disk(row, &fds::bios()).unwrap();
            session.system().nes_fds().unwrap().write_protected()
        };
        assert!(!tab(&row));

        let bios = fds::bios();
        let launch = NesLaunch {
            fds_bios: Some(&bios),
            fds_bios_sha256: Some(Sha256::digest(bios).into()),
            fds_write_protected: true,
            ..NesLaunch::default()
        };
        let mut session = build_nes_session_from_bytes(&fds::disk(), &launch).unwrap();
        assert!(tab(
            &movie::seat_manifest(&mut session, "test", &[]).unwrap()
        ));
    }

    #[test]
    fn what_the_loader_was_told_is_read_back() {
        let timings = TIMINGS.into_iter().map(Some).chain([None]);
        let consoles = CONSOLES.into_iter().map(Some).chain([None]);
        for timing in timings {
            for console in consoles.clone() {
                for (mapper, submapper, bus_conflicts) in [
                    (None, None, None),
                    (Some(34), Some(2), Some(true)),
                    (Some(0x0fff), Some(0), Some(false)),
                ] {
                    let fields = HardwareFields {
                        timing,
                        console,
                        mapper,
                        submapper,
                        bus_conflicts,
                        ..HardwareFields::default()
                    };
                    let bytes = board_bytes(&fields).unwrap();
                    assert_eq!(board_fields(&bytes), Some(fields));
                }
            }
        }
        for wrong in [
            &[0; 5][..],
            &[0; 7],
            &[4, 0, 0, 0, 0, 0],
            &[0, 4, 0, 0, 0, 0],
            &[0, 0, 0, 0, 0, 2],
        ] {
            assert_eq!(board_fields(wrong), None);
        }
    }

    #[test]
    fn each_configuration_is_read_back() {
        let profiles = (0..=u8::MAX).filter_map(NesConsoleProfile::from_u8);
        let routings = (0..=u8::MAX).filter_map(ExpansionAudioRouting::from_u8);
        let patterns = [
            PowerOnRamPattern::AllZero,
            PowerOnRamPattern::AllFf,
            PowerOnRamPattern::Alternating4Bytes,
            PowerOnRamPattern::DeterministicPattern(0x0123_4567_89ab_cdef),
        ];
        let mut configs: Vec<_> = profiles.map(NesConfig::new).collect();
        assert!(!configs.is_empty());
        let base = configs[0];
        configs.extend(routings.map(|routing| base.with_expansion_routing(routing)));
        for ram_pattern in patterns {
            configs.push(NesConfig {
                ram_pattern,
                initial_put_phase: !base.initial_put_phase,
                nrom_prg_ram: NromPrgRamPolicy::Never,
                ..base
            });
        }
        for expected in configs {
            let bytes = expected.identity_bytes();
            let read = config(&bytes).unwrap();
            assert_eq!(read.identity_bytes(), bytes);
            assert_eq!(read.profile, expected.profile);
            assert_eq!(read.ram_pattern, expected.ram_pattern);
            assert!(config(&bytes[1..]).is_none());
            assert!(config(&[&bytes[..], &[0]].concat()).is_none());
            for tag in [0, 1, 3, 4, 5, 6] {
                let mut wrong = bytes;
                wrong[tag] = u8::MAX;
                assert!(config(&wrong).is_none(), "byte {tag}");
            }
        }
    }

    #[test]
    fn a_row_that_is_not_this_console_is_named() {
        let mut other = row();
        other.consoles[0].media[0].digest[0] ^= 1;
        let medium = Mismatch::Medium(CARTRIDGE.into());
        assert_eq!(mismatch(start(&other)), medium);

        let mut other = row();
        other.law.epoch += 1;
        let epoch = Mismatch::Epoch(other.law.epoch);
        assert_eq!(mismatch(start(&other)), epoch);

        let mut other = row();
        let port = other.entries.iter_mut().find(|e| e.id == NES_PORT_KEYS[1]);
        port.unwrap().value = "of_another_build".into();
        let entry = Mismatch::Entry(NES_PORT_KEYS[1].into());
        assert_eq!(mismatch(start(&other)), entry);

        let mut other = row();
        let surplus = (WRITE_PROTECTED.into(), vec![0]);
        other.consoles[0].boot.push(surplus);
        let boot = Mismatch::Boot(WRITE_PROTECTED.into());
        assert_eq!(mismatch(start(&other)), boot);

        assert!(matches!(
            from_manifest(&row(), NesMedia::default()),
            Err(ReplayLaunchError::MissingMedia(CARTRIDGE))
        ));
        assert!(matches!(
            start_disk(&disk_row(), &[]),
            Err(ReplayLaunchError::MissingMedia(BIOS))
        ));
        let firmware = Mismatch::Firmware(BIOS.into());
        assert_eq!(mismatch(start_disk(&disk_row(), &[0; 0x2000])), firmware);
    }

    #[test]
    fn a_damaged_row_is_not_of_this_family() {
        let set = |console: &mut Row, key: &str, value: &[u8]| {
            let pair = console.boot.iter_mut().find(|(name, _)| name == key);
            pair.unwrap().1 = value.to_vec();
        };
        let damages: [&dyn Fn(&mut Row); 8] = [
            &|console| console.boot.clear(),
            &|console| set(console, CONFIG, b"another"),
            &|console| set(console, BOARD, &[0; 5]),
            &|console| set(console, CROP, b"of_another_build"),
            &|console| console.boot.push((PATCHES.into(), vec![0; 33])),
            &|console| console.durable[0].role = "other".into(),
            &|console| console.media[0].role = "other".into(),
            &|console| console.media.clear(),
        ];
        for damage in damages {
            let mut other = row();
            damage(&mut other.consoles[0]);
            assert!(matches!(start(&other), Err(ReplayLaunchError::Unsupported)));
        }
    }

    #[test]
    fn a_machine_that_no_row_describes_has_none() {
        let changed = |key: &str| NesLaunch {
            machine_altering_options: vec![key.into()],
            ..settings()
        };
        assert!(console(&session(&changed(NES_SPRITE_LIMIT_KEY))).is_some());
        assert!(console(&session(&changed("nes.of_another_build"))).is_none());
        let family_basic = NesLaunch {
            console: NesConsoleChoice::FamicomRf,
            family_basic: true,
            ..NesLaunch::default()
        };
        assert!(console(&session(&family_basic)).is_none());
    }
}
