// SPDX-License-Identifier: MPL-2.0
//! NES / Famicom / Famicom Disk System libretro adapter (ADR-0029, #866).
//! The staged NES loader owns media validation. The session owns frame cuts,
//! disk-side events, and the confirmed save timeline.

use std::{
    error::Error,
    ffi::CStr,
    fs,
    io::{self, Read},
    num::{NonZeroU8, NonZeroU64},
    path::PathBuf,
};

use sha2::{Digest, Sha256};
use top_cart::identify::{Family, FamilyChoice, FileName, identify_family};
use top_content::nes::{
    self as content,
    container::{Console, HardwareFields, OtherMedia, Timing},
    loader::Load,
    save::BatteryRam,
};
use top_core::nes::prelude::*;
use top_core::{
    System,
    nes::{ExpansionAudioRouting, FdsBoard, NesBoard, NesBootMedia, NesConfig, NesConsoleProfile},
};
use top_host_api::{CoreSession, HostEvent, HostEventKind, OptionSet};
use top_session::{
    NES_ASPECT_KEY, NES_CONSOLE_KEY, NES_EXPANSION_AUDIO_MOD_KEY, NES_NTSC_FILTER_KEY,
    NES_OVERSCAN_CROP_KEY, NES_PALETTE_KEY, NES_POWER_ON_RAM_KEY, NES_REGION_KEY,
    NES_RUN_AHEAD_KEY, NES_SPRITE_LIMIT_KEY, NesAspectMode, NesBootOptions, NesConsoleChoice,
    NesCropPreset, NesCustomPalette, NesPaletteMode, NesPowerOnRamChoice, NesRegionChoice,
    NesSession, NtscFilter, PAL_EXPANDED_BYTES, WriteAck,
};

use super::{
    Core, Environment, Session, abi, core, firmware_file, frontend_directory, ngcd, options,
};

pub(super) const FILTERED: bool = cfg!(feature = "tower-nes");
pub(super) const NAME: &CStr = c"TopEmu (NES / Famicom / FDS)";
pub(super) const EXTENSIONS: &CStr = c"nes|unf|unif|fds|qd";

const SAVE_DIRECTORY: u32 = abi::RETRO_ENVIRONMENT_GET_SAVE_DIRECTORY;
const SYSTEM_DIRECTORY: u32 = abi::RETRO_ENVIRONMENT_GET_SYSTEM_DIRECTORY;

// Digest of the generated FDS register-write program in the host loopback.
#[cfg(feature = "loopback")]
const LOOPBACK_BIOS_SHA256: [u8; 32] = [
    0xbb, 0x1a, 0xa6, 0x26, 0x4c, 0x61, 0xa8, 0x13, 0x95, 0xfb, 0x61, 0x3d, 0x0f, 0x33, 0xb4, 0x9c,
    0x39, 0xf1, 0x45, 0x1a, 0xeb, 0xa8, 0xf2, 0x45, 0x60, 0x79, 0x5e, 0xb2, 0xb8, 0x22, 0x2f, 0xa7,
];

fn boot_option(key: &str) -> bool {
    matches!(
        key,
        NES_REGION_KEY
            | NES_CONSOLE_KEY
            | NES_POWER_ON_RAM_KEY
            | NES_EXPANSION_AUDIO_MOD_KEY
            | NES_PALETTE_KEY
    )
}

pub(super) fn register(environment: Environment) {
    let (categories, mut definitions) = top_session::nes_option_schema();
    for option in &mut definitions {
        option.takes_effect_on_load = boot_option(&option.key);
        if option.key == NES_PALETTE_KEY {
            option
                .description
                .push_str(" For Custom, place tower_nes.pal in the system directory.");
        }
    }
    options::register_schema(environment, &categories, &definitions);
}

pub(super) fn update(environment: Environment, session: &mut NesSession) {
    let mut changed = false;
    if !environment.call(abi::RETRO_ENVIRONMENT_GET_VARIABLE_UPDATE, &mut changed) || !changed {
        return;
    }
    for key in [
        NES_OVERSCAN_CROP_KEY,
        NES_NTSC_FILTER_KEY,
        NES_ASPECT_KEY,
        NES_RUN_AHEAD_KEY,
        NES_SPRITE_LIMIT_KEY,
    ] {
        if let Some(value) = options::variable(environment, key)
            && session.value(key) != Some(value.as_str())
        {
            let _ = CoreSession::push_event(
                session,
                HostEvent {
                    at: None,
                    kind: HostEventKind::Option {
                        key: key.into(),
                        value,
                    },
                },
            );
        }
    }
}

struct Launch {
    boot: NesBootOptions,
    ram: NesPowerOnRamChoice,
    routing: Option<ExpansionAudioRouting>,
}

impl Launch {
    fn read(environment: Environment) -> Result<Self, Box<dyn Error>> {
        let value = |key| options::variable(environment, key);
        let palette_mode = value(NES_PALETTE_KEY)
            .as_deref()
            .and_then(NesPaletteMode::parse)
            .unwrap_or_default();
        let custom_palette = if palette_mode == NesPaletteMode::Custom {
            let file = firmware_file(environment, "tower_nes.pal")?.ok_or_else(|| {
                io::Error::other("Place tower_nes.pal in the libretro system directory to use the custom NES palette")
            })?;
            let mut bytes = Vec::new();
            file.take(PAL_EXPANDED_BYTES as u64 + 1)
                .read_to_end(&mut bytes)?;
            Some(NesCustomPalette::from_pal_bytes(&bytes)?)
        } else {
            None
        };
        Ok(Self {
            boot: NesBootOptions {
                palette_mode,
                custom_palette,
                crop: value(NES_OVERSCAN_CROP_KEY)
                    .as_deref()
                    .and_then(NesCropPreset::parse)
                    .unwrap_or_default(),
                filter: if value(NES_NTSC_FILTER_KEY).as_deref() == Some("composite") {
                    NtscFilter::Composite
                } else {
                    NtscFilter::Off
                },
                aspect: match value(NES_ASPECT_KEY).as_deref() {
                    Some("pal-11-8") => NesAspectMode::Pal11By8,
                    Some("square") => NesAspectMode::Square,
                    _ => NesAspectMode::NativePar,
                },
                region_choice: value(NES_REGION_KEY)
                    .as_deref()
                    .and_then(NesRegionChoice::parse)
                    .unwrap_or_default(),
                console_choice: value(NES_CONSOLE_KEY)
                    .as_deref()
                    .and_then(NesConsoleChoice::parse)
                    .unwrap_or_default(),
                run_ahead: match value(NES_RUN_AHEAD_KEY).as_deref() {
                    Some("1") => NonZeroU8::new(1),
                    Some("2") => NonZeroU8::new(2),
                    _ => None,
                },
                machine_altering_options: value(NES_SPRITE_LIMIT_KEY)
                    .filter(|value| value == "on")
                    .map(|_| NES_SPRITE_LIMIT_KEY.into())
                    .into_iter()
                    .collect(),
                ..NesBootOptions::default()
            },
            ram: value(NES_POWER_ON_RAM_KEY)
                .as_deref()
                .and_then(NesPowerOnRamChoice::parse)
                .unwrap_or_default(),
            routing: match value(NES_EXPANSION_AUDIO_MOD_KEY).as_deref() {
                Some("nes001-mod") => Some(ExpansionAudioRouting::Nes001ExpAudioMod),
                Some("adapter-passthrough") => Some(ExpansionAudioRouting::AdapterPassthrough),
                _ => None,
            },
        })
    }

    fn profile(&self, base: NesConsoleProfile, ntsc_base: NesConsoleProfile) -> NesConsoleProfile {
        use NesConsoleProfile::{Dendy, PalNes};
        let profile = self.boot.console_choice.profile().unwrap_or(base);
        match (self.boot.region_choice, profile) {
            (NesRegionChoice::Pal, _) => PalNes,
            (NesRegionChoice::Dendy, _) => Dendy,
            (NesRegionChoice::Ntsc, PalNes | Dendy) => ntsc_base,
            _ => profile,
        }
    }

    fn config(&self, profile: NesConsoleProfile) -> NesConfig {
        let mut config = NesConfig::new(profile);
        config.ram_pattern = self.ram.to_pattern(self.boot.power_on_ram_seed);
        if let Some(routing) = self.routing {
            config.expansion_routing = routing;
        }
        config
    }
}

enum SaveStore {
    Battery {
        directory: PathBuf,
        region: BatteryRam,
    },
    Disk(PathBuf),
}

impl SaveStore {
    fn write(&self, bytes: &[u8]) -> Result<(), Box<dyn Error>> {
        match self {
            Self::Battery { directory, region } => {
                content::write_battery(directory, region.confirmed(bytes)?)?;
            }
            Self::Disk(path) => content::write_fds_delta(path, bytes)?,
        }
        Ok(())
    }
}

pub(super) struct LoadedNes {
    pub(super) session: NesSession,
    store: Option<SaveStore>,
}

impl LoadedNes {
    pub(super) fn pump_saves(&mut self, environment: Environment) {
        let Some(store) = &self.store else { return };
        let Some(write) = self.session.take_save_write() else {
            return;
        };
        let ack = match store.write(write.bytes()) {
            Ok(()) => WriteAck::Complete,
            Err(error) => {
                super::message::notify(
                    environment,
                    &format!("Could not save NES / FDS data: {error}"),
                );
                WriteAck::Incomplete
            }
        };
        self.session.acknowledge_save(write.id(), ack);
    }
}

impl Core {
    pub(super) fn load_nes(&mut self, source: &ngcd::Content<'_>) -> bool {
        match prepare(self.environment, source) {
            Ok(loaded) => {
                let fds = loaded.session.system().nes_fds().is_some();
                if !self.install_session(Session::Nes(Box::new(loaded)), true) {
                    return false;
                }
                if fds {
                    self.environment
                        .publish(abi::RETRO_ENVIRONMENT_SET_DISK_CONTROL_INTERFACE, &DISK);
                }
                true
            }
            Err(error) => {
                // Error text can include a frontend-provided path.
                self.diagnostic(
                    abi::LogLevel::Error,
                    &error.to_string().replace('\0', "\\0"),
                );
                false
            }
        }
    }
}

fn prepare(
    environment: Environment,
    source: &ngcd::Content<'_>,
) -> Result<LoadedNes, Box<dyn Error>> {
    let name = FileName {
        base: source
            .path
            .as_deref()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str()),
        extension: source.extension.as_deref(),
    };
    let bytes = source.bytes;
    let family = identify_family(name, bytes, bytes.len() as u64, None)
        .and_then(|candidates| candidates.resolve_launch(FamilyChoice::Auto, false))
        .map_err(|error| io::Error::other(error.to_string()))?
        .payload
        .family;
    if !family.is_nes_family() || bytes.is_empty() {
        return Err(io::Error::other(
            "tower_nes requires NES, Famicom, or Famicom Disk System content",
        )
        .into());
    }
    let launch = Launch::read(environment)?;
    let explicit = HardwareFields {
        timing: launch
            .boot
            .region_choice
            .to_timing()
            .or(match launch.boot.console_choice {
                NesConsoleChoice::PalNes => Some(Timing::Pal),
                NesConsoleChoice::Dendy => Some(Timing::Dendy),
                _ => None,
            }),
        console: launch
            .boot
            .console_choice
            .profile()
            .map(|profile| match profile {
                NesConsoleProfile::Nes001 | NesConsoleProfile::PalNes => Console::Nes,
                NesConsoleProfile::Nes101 => Console::Nes101,
                NesConsoleProfile::FamicomRf | NesConsoleProfile::Dendy => Console::Famicom,
                NesConsoleProfile::AvFamicom => Console::AvFamicom,
            }),
        ..HardwareFields::default()
    };
    let directory = frontend_directory(environment, SAVE_DIRECTORY)?;
    match content::resolve(bytes, &explicit)?.media {
        Load::Cartridge(cart) if family == Family::Nes => {
            let fallback =
                content::core_profile(&cart).unwrap_or(match cart.effective_timing.value {
                    Timing::Pal => NesConsoleProfile::PalNes,
                    Timing::Dendy => NesConsoleProfile::Dendy,
                    Timing::Ntsc | Timing::MultiRegion => NesConsoleProfile::Nes001,
                });
            let profile = launch.profile(fallback, NesConsoleProfile::Nes001);
            let config = launch.config(profile);
            let battery = directory
                .as_ref()
                .zip(cart.battery_ram())
                .map(|(dir, region)| content::read_battery(dir, region, None))
                .transpose()?;
            let session = NesSession::boot_resolved(
                config,
                &cart,
                bytes.into(),
                explicit,
                NesBootMedia {
                    patch_digests: &[],
                    battery_ram: battery.as_deref(),
                    tape: None,
                },
                launch.boot,
                None,
                NonZeroU64::MIN,
            )?;
            let store = directory
                .zip(cart.battery_ram())
                .map(|(directory, region)| SaveStore::Battery { directory, region });
            Ok(LoadedNes { session, store })
        }
        Load::Other(OtherMedia::Disk { .. }) if family == Family::Fds => {
            load_fds(environment, bytes, launch, directory)
        }
        _ => {
            Err(io::Error::other("Expected a NES / Famicom cartridge or an FDS disk image").into())
        }
    }
}

fn load_fds(
    environment: Environment,
    bytes: &[u8],
    launch: Launch,
    directory: Option<PathBuf>,
) -> Result<LoadedNes, Box<dyn Error>> {
    use top_content::firmware::fds::{FDS_BIOS_SHA256, resolve_fds_bios_with_expected};

    let system_directory = frontend_directory(environment, SYSTEM_DIRECTORY)?.ok_or_else(|| {
        io::Error::other("FDS requires disksys.rom (8,192 bytes) in the libretro system directory")
    })?;
    let path = system_directory.join("disksys.rom");
    let retry_message = |error| {
        io::Error::other(format!(
            "{error} Supply verified disksys.rom (8,192 bytes) in the libretro system directory."
        ))
    };
    let bios = resolve_fds_bios_with_expected(Some(&path), &system_directory, FDS_BIOS_SHA256);
    #[cfg(feature = "loopback")]
    let bios = match bios {
        Err(error) => {
            resolve_fds_bios_with_expected(Some(&path), &system_directory, LOOPBACK_BIOS_SHA256)
                .or(Err(error))
        }
        Ok(bios) => Ok(bios),
    };
    let bios = bios.map_err(retry_message)?;

    let path = directory.map(|dir| dir.join(format!("fds-{:x}.delta", Sha256::digest(bytes))));
    let delta = match path.as_ref().map(fs::read).transpose() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        result => result?,
    };
    let board = FdsBoard::mount_verified(
        Some(&bios.bytes),
        bios.sha256,
        bytes,
        delta.as_deref(),
        false,
    )?;
    let famicom = NesConsoleProfile::FamicomRf;
    let profile = launch.profile(famicom, famicom);
    let system = System::nes_power_on_board_media(
        launch.config(profile),
        NesBoard::Fds(board),
        NesBootMedia {
            patch_digests: &[],
            battery_ram: None,
            tape: None,
        },
        NonZeroU64::MIN,
    )?;
    let depth = launch.boot.run_ahead;
    let mut session = NesSession::from_system_with_options(system, launch.boot);
    if let Some(depth) = depth {
        session
            .set_run_ahead(depth.get())
            .map_err(|error| io::Error::other(format!("FDS run-ahead refused: {error:?}")))?;
    }
    Ok(LoadedNes {
        session,
        store: path.map(SaveStore::Disk),
    })
}

static DISK: abi::DiskControlCallback = abi::DiskControlCallback {
    set_eject_state: Some(set_ejected),
    get_eject_state: Some(ejected),
    get_image_index: Some(image_index),
    set_image_index: Some(set_image_index),
    get_num_images: Some(image_count),
    replace_image_index: Some(refuse_replace),
    add_image_index: Some(refuse_add),
};

fn disk<R: Default>(f: impl FnOnce(&mut dyn top_host_api::MediaControl) -> R) -> R {
    core(|core| {
        let Some(Session::Nes(loaded)) = core.loaded.as_mut().map(|loaded| &mut loaded.session)
        else {
            return R::default();
        };
        loaded.session.media().map_or_else(R::default, f)
    })
}

unsafe extern "C" fn set_ejected(open: bool) -> bool {
    disk(|media| media.ejected() == open || media.set_ejected(open).is_ok())
}

unsafe extern "C" fn ejected() -> bool {
    disk(|media| media.ejected())
}

unsafe extern "C" fn image_index() -> u32 {
    disk(|media| {
        if media.ejected() {
            media.image_count()
        } else {
            media.image_index()
        }
    })
}

unsafe extern "C" fn image_count() -> u32 {
    disk(|media| media.image_count())
}

unsafe extern "C" fn set_image_index(index: u32) -> bool {
    disk(|media| media.ejected() && media.set_image_index(index).is_ok())
}

unsafe extern "C" fn refuse_replace(_: u32, _: *const abi::GameInfo) -> bool {
    false
}

unsafe extern "C" fn refuse_add() -> bool {
    false
}
