// SPDX-License-Identifier: MPL-2.0
//! Desktop admission and construction settings for the native 3DO session.

use std::{
    collections::HashMap,
    fmt::Write as _,
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use top_content::{
    ResidentDisc,
    firmware::{
        identity::local_first,
        tdo::{
            TdoEntry, TdoModel, TdoPaths, TdoRequest, TdoRole, accepted_stock, inspect, load, scan,
        },
    },
};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionValue, PortSet as _};
use top_i18n::t;
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    config::Config,
    content_key,
    tdo::{
        TdoClockMultiplier, TdoConfig, TdoDisc, TdoFirmware, TdoLaunch, TdoProfile,
        TdoRuntimeSession,
    },
};
#[cfg(test)]
use top_session::TDO_EXECUTION_KEY as EXECUTION;
use top_session::TdoExecutionProfile;
use top_ui::{
    game_list::System,
    settings::{BiosRow, DataFolder},
};

use super::{BoardStatus, GameRuntime, Launch, Problem, Refusal, Source, Staged, ngcd};
use crate::{
    bios,
    folders::{Folders, GameFiles},
    load_trace::Trace,
};

pub(crate) const NAME: &str = "3DO";
pub(crate) const PLAYER: &str = "3DO (no disc)";
pub(crate) const MODEL: &str = "tdo.model";
pub(crate) const CLOCK: &str = "tdo.clock";
pub(crate) const FIRMWARE: &str = "tdo.firmware";
const FAULTS: &str = "tdo.guest_faults";
pub(crate) const PORTS: [&str; 2] = ["tdo.port1", "tdo.port2"];
const PAGE: &str = "general";
const PROFILES: [(&str, TdoModel, TdoProfile); 8] = {
    use TdoModel as M;
    use TdoProfile as P;
    [
        ("fz1-usa", M::PanasonicFz1Usa, P::Fz1Usa),
        ("fz1-japan", M::PanasonicFz1Japan, P::Fz1Japan),
        ("fz1-europe", M::PanasonicFz1Europe, P::Fz1Europe),
        ("fz10-usa-early", M::PanasonicFz10Usa, P::Fz10UsaEarly),
        (
            "fz10-europe-anvil",
            M::PanasonicFz10EuropeAnvil,
            P::Fz10EuropeAnvil,
        ),
        (
            "fz10-japan-anvil",
            M::PanasonicFz10JapanAnvil,
            P::Fz10JapanAnvil,
        ),
        ("gdo101m-usa", M::GoldStarUsa, P::GoldStarGdo101mUsa),
        ("sanyo-try-japan", M::SanyoTryJapan, P::SanyoTryJapan),
    ]
};
const CLOCKS: [(&str, &str, TdoClockMultiplier); 8] = {
    use TdoClockMultiplier as C;
    [
        ("1", "1×", C::X1),
        ("6/5", "1.2×", C::X6_5),
        ("3/2", "1.5×", C::X3_2),
        ("8/5", "1.6×", C::X8_5),
        ("9/5", "1.8×", C::X9_5),
        ("2", "2×", C::X2),
        ("3", "3×", C::X3),
        ("4", "4×", C::X4),
    ]
};
const DEVICES: [(&str, &str, u32); 7] = [
    ("none", "tdo-device-none", 0),
    ("pad", "tdo-device-pad", 1),
    ("mouse", "tdo-device-mouse", 2),
    ("gun", "tdo-device-gun", 4),
    ("flightstick", "tdo-device-flightstick", 5),
    ("arcade-stick", "tdo-device-arcade-stick", 257),
    ("arcade-pod", "tdo-device-arcade-pod", 513),
];

pub(crate) fn game_key(key: &str) -> bool {
    content_key::is_tdo(key)
}

pub(crate) fn disc_key(disc: &ResidentDisc) -> String {
    content_key::tdo_disc(disc.fingerprint())
}

fn valid_disc_key(key: &str) -> bool {
    content_key::tdo_disc_digits(key).is_some_and(|digits| {
        digits.len() == 64
            && digits
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

/// The stem of the state files. The execution profile is not part of it: the
/// files of Play have a folder of their own (`slot_profile`), so the names of
/// Exact stay as they were before Play could be selected.
fn state_key(game: &str, machine: &TdoConfig, system: [u8; 32], kanji: Option<[u8; 32]>) -> String {
    let mut hash = Sha256::new();
    hash.update(game.as_bytes());
    hash.update([machine.profile as u8, machine.multiplier as u8]);
    hash.update(machine.seed.to_be_bytes());
    hash.update(system);
    if let Some(kanji) = kanji {
        hash.update(kanji);
    }
    format!("tdo-{:x}", hash.finalize())
}

fn execution(config: &Config, game: &str) -> TdoExecutionProfile {
    use top_host_api::ExecutionProfile;
    match config.launch_profile(System::Tdo, game) {
        ExecutionProfile::Fast => TdoExecutionProfile::Play,
        ExecutionProfile::Exact | ExecutionProfile::Play => TdoExecutionProfile::Exact,
    }
}

fn execution_label(config: &Config, execution: TdoExecutionProfile) -> String {
    super::launch_locale(config).t(match execution {
        TdoExecutionProfile::Exact => "option-tdo-execution-exact",
        TdoExecutionProfile::Play => "option-tdo-execution-play",
    })
}

fn slot_profile(execution: TdoExecutionProfile) -> Option<&'static str> {
    (execution == TdoExecutionProfile::Play).then_some("tdo-play")
}

/// The console's NVRAM is shared by both profiles; the state slots are not.
fn game_files(
    folders: &Folders,
    config: &Config,
    machine: &TdoConfig,
    state_key: &str,
) -> io::Result<GameFiles> {
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: folders
            .path(DataFolder::Saves, config)
            .join(top_session::tdo_nvram_filename(machine.profile)),
        slots: GameFiles::numbered_slots(&states, state_key),
        notice: None,
    }
    .with_slot_profile(&states, state_key, slot_profile(machine.execution))
}

fn save_files_with(
    folders: &Folders,
    config: &Config,
    key: &str,
    machine: &TdoConfig,
    system: [u8; 32],
    kanji: Option<[u8; 32]>,
) -> io::Result<GameFiles> {
    let stem = state_key(key, machine, system, kanji);
    game_files(folders, config, machine, &stem)
}

type FirmwareDigests = ([u8; 32], Option<[u8; 32]>);

#[derive(Clone, Copy)]
enum InspectedSystem {
    Unchecked,
    Missing,
    Found(TdoEntry),
}

impl InspectedSystem {
    const fn entry(self) -> Option<TdoEntry> {
        match self {
            Self::Found(entry) => Some(entry),
            Self::Unchecked | Self::Missing => None,
        }
    }
}

/// Resolves 3DO slot paths for the library using the same helpers as a launch,
/// caching the BIOS folder scan and firmware digests so scanning N discs does
/// not reread firmware once per game. Call off the UI thread.
pub(crate) struct SlotLookup {
    folder: PathBuf,
    /// By the model, and whether the game uses the BIOS folder only: together
    /// they say which images the search has to find.
    scanned: HashMap<(TdoModel, bool), Vec<(TdoEntry, PathBuf)>>,
    inspected_system: InspectedSystem,
    digests: HashMap<(TdoModel, Option<PathBuf>, Option<PathBuf>), Option<FirmwareDigests>>,
}

impl SlotLookup {
    pub(crate) fn new(config: &Config, folders: &Folders) -> Self {
        let default = folders.default_bios();
        let folder = bios::path(config, bios::FOLDER)
            .unwrap_or(&default)
            .to_owned();
        Self {
            folder,
            scanned: HashMap::new(),
            inspected_system: InspectedSystem::Unchecked,
            digests: HashMap::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_firmware_digests(
        model: TdoModel,
        system: [u8; 32],
        kanji: Option<[u8; 32]>,
    ) -> Self {
        let mut digests = HashMap::new();
        digests.insert((model, None, None), Some((system, kanji)));
        Self {
            folder: PathBuf::new(),
            scanned: HashMap::new(),
            inspected_system: InspectedSystem::Missing,
            digests,
        }
    }

    fn scanned(&mut self, config: &Config, model: TdoModel, game: &str) -> &[(TdoEntry, PathBuf)] {
        let folder_only = option(config, game, FIRMWARE) == Some("folder");
        self.scanned.entry((model, folder_only)).or_insert_with(|| {
            local_first(
                || scan(&self.folder),
                |found| {
                    Slot::ALL
                        .into_iter()
                        .filter(|slot| model.roles().contains(&slot.role()))
                        .all(|slot| slot.path(config, found, model, game).is_some())
                },
            )
        })
    }

    fn profile(&mut self, config: &Config, game: &str) -> (&'static str, TdoModel, TdoProfile) {
        let inspected = &mut self.inspected_system;
        profile_with(config, game, |path| {
            if matches!(*inspected, InspectedSystem::Unchecked) {
                *inspected = inspect(path)
                    .ok()
                    .flatten()
                    .map_or(InspectedSystem::Missing, InspectedSystem::Found);
            }
            inspected.entry()
        })
    }

    fn firmware_digests(
        &mut self,
        config: &Config,
        model: TdoModel,
        game: &str,
    ) -> Option<FirmwareDigests> {
        let role_path = |this: &mut Self, slot: Slot| -> Option<PathBuf> {
            if !model.roles().contains(&slot.role()) {
                return None;
            }
            if option(config, game, FIRMWARE) != Some("folder")
                && let Some(path) = bios::path(config, slot.key())
            {
                return Some(path.to_owned());
            }
            slot.path(config, this.scanned(config, model, game), model, game)
        };
        let system = role_path(self, Slot::System);
        let kanji = role_path(self, Slot::Kanji);
        let cache_key = (model, system, kanji);
        if let Some(&cached) = self.digests.get(&cache_key) {
            return cached;
        }
        let resolved = load(
            TdoRequest::stock(model),
            TdoPaths {
                system: cache_key.1.as_deref(),
                kanji: cache_key.2.as_deref(),
            },
        )
        .ok()
        .map(|resolved| {
            (
                resolved.identity.system_guest_sha256,
                resolved.identity.kanji_guest_sha256,
            )
        });
        self.digests.insert(cache_key, resolved);
        resolved
    }

    pub(crate) fn save_files(
        &mut self,
        folders: &Folders,
        config: &Config,
        key: &str,
    ) -> Option<GameFiles> {
        if !valid_disc_key(key) {
            return None;
        }
        let (_, model, profile) = self.profile(config, key);
        let (system, kanji) = self.firmware_digests(config, model, key)?;
        let machine = machine_config(config, key, profile);
        save_files_with(folders, config, key, &machine, system, kanji).ok()
    }

    /// True when the active profile has at least one state slot for `key`.
    /// Console NVRAM is shared across discs and never counts as a disc's own save.
    pub(crate) fn has_slot(&mut self, folders: &Folders, config: &Config, key: &str) -> bool {
        self.save_files(folders, config, key)
            .is_some_and(|files| files.slots.iter().any(|path| path.is_file()))
    }
}

/// Resolve the same slots for library thumbnails, Continue and the Saves tab
/// as a launch does. Call off the UI thread because it reads firmware.
pub(crate) fn library_save_files(
    folders: &Folders,
    config: &Config,
    key: &str,
) -> Option<GameFiles> {
    SlotLookup::new(config, folders).save_files(folders, config, key)
}

#[cfg(test)]
pub(crate) fn library_save_files_for_tests(
    folders: &Folders,
    config: &Config,
    key: &str,
    system: [u8; 32],
    kanji: Option<[u8; 32]>,
) -> Option<GameFiles> {
    if !valid_disc_key(key) {
        return None;
    }
    let (_, _, profile) = profile(config, key);
    let machine = machine_config(config, key, profile);
    save_files_with(folders, config, key, &machine, system, kanji).ok()
}

pub(crate) fn category() -> OptionCategory {
    OptionCategory {
        key: PAGE.into(),
        label: t!("tdo-console"),
        description: t!("tdo-console-help"),
    }
}

fn option<'a>(config: &'a Config, game: &str, key: &str) -> Option<&'a str> {
    ngcd::option(config, game, key)
}

const BINDINGS: &str = "tdo.bindings";

pub(crate) fn global_bindings(config: &Config) -> Vec<top_runtime::input::Binding> {
    config
        .options
        .get(BINDINGS)
        .and_then(|value| serde_json::from_str(value).ok())
        .unwrap_or_else(|| top_runtime::input::Layout::Snes.defaults())
}

pub(crate) fn overrides(config: &Config, game: &str) -> Vec<top_runtime::input::RowOverride> {
    config
        .game_options
        .get(game)
        .and_then(|options| options.get(BINDINGS))
        .and_then(|value| serde_json::from_str(value).ok())
        .unwrap_or_default()
}

pub(crate) fn save_bindings(
    config: &mut Config,
    game: Option<&str>,
    bindings: &[top_runtime::input::Binding],
) {
    if let Some(game) = game {
        let rows = top_runtime::input::overrides_for(
            &global_bindings(config),
            bindings,
            &overrides(config, game),
        );
        let options = config.game_options.entry(game.into()).or_default();
        if rows.is_empty() {
            options.remove(BINDINGS);
        } else if let Ok(value) = serde_json::to_string(&rows) {
            options.insert(BINDINGS.into(), value);
        }
        if options.is_empty() {
            config.game_options.remove(game);
        }
    } else if let Ok(value) = serde_json::to_string(bindings) {
        config.options.insert(BINDINGS.into(), value);
    }
}

pub(crate) fn ports(config: &Config, game: &str) -> [u32; 2] {
    let [first, second] = PORTS;
    [(1, first), (0, second)].map(|(default, key)| {
        option(config, game, key)
            .and_then(|value| DEVICES.iter().find(|&&(id, _, _)| id == value))
            .map_or(default, |&(_, _, device)| device)
    })
}

pub(crate) fn options() -> Vec<OptionDef> {
    let row =
        |key: &str, label: String, description: String, values, default: &str, class| OptionDef {
            key: key.into(),
            label,
            description,
            category: Some(PAGE.into()),
            values,
            default: default.into(),
            takes_effect_on_load: !PORTS.contains(&key),
            enhancement: Some(class),
        };
    let value = |key: &str, label: String| OptionValue {
        key: key.into(),
        label,
    };
    let configuration = EnhancementClass::Configuration;
    let [first, second] = PORTS;
    let devices = || {
        DEVICES
            .into_iter()
            .map(|(id, label, _)| value(id, t!(label)))
            .collect()
    };
    vec![
        row(
            MODEL,
            t!("tdo-model"),
            t!("tdo-model-help"),
            core::iter::once(value("auto", t!("tdo-auto")))
                .chain(PROFILES.into_iter().map(|(id, model, profile)| {
                    let video =
                        if matches!(profile, TdoProfile::Fz1Europe | TdoProfile::Fz10EuropeAnvil) {
                            "PAL"
                        } else {
                            "NTSC"
                        };
                    value(id, format!("{} · {video}", model.name()))
                }))
                .collect(),
            "auto",
            configuration,
        ),
        row(
            FIRMWARE,
            t!("tdo-firmware-source"),
            t!("tdo-firmware-source-help"),
            vec![
                value("configured", t!("tdo-firmware-configured")),
                value("folder", t!("tdo-firmware-folder")),
            ],
            "configured",
            configuration,
        ),
        row(
            CLOCK,
            t!("tdo-clock"),
            t!("tdo-clock-help"),
            CLOCKS
                .into_iter()
                .map(|(id, label, _)| value(id, label.into()))
                .collect(),
            "1",
            EnhancementClass::MachineAltering,
        ),
        row(
            FAULTS,
            "Guest-fault detectors".into(),
            "Report potential 3DO hardware compatibility problems with a copyable prompt.".into(),
            vec![value("off", "Off".into()), value("on", "On".into())],
            "off",
            configuration,
        ),
        row(
            first,
            t!("tdo-port", number = 1),
            t!("tdo-port-help"),
            devices(),
            "pad",
            configuration,
        ),
        row(
            second,
            t!("tdo-port", number = 2),
            t!("tdo-port-help"),
            devices(),
            "none",
            configuration,
        ),
        top_gfx::deinterlace::option(
            crate::shading::INTERLACE_TDO,
            top_gfx::deinterlace::Interlace::Weave,
        ),
    ]
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Slot {
    System,
    Kanji,
}

impl Slot {
    const ALL: [Self; 2] = [Self::System, Self::Kanji];

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|slot| slot.key() == key)
    }

    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::System => "tdo.system_rom",
            Self::Kanji => "tdo.kanji_rom",
        }
    }

    const fn role(self) -> TdoRole {
        match self {
            Self::System => TdoRole::System,
            Self::Kanji => TdoRole::Kanji,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::System => "3DO System ROM1",
            Self::Kanji => "3DO Kanji ROM2",
        }
    }

    /// # Errors
    /// Rejects unreadable files and images outside the stock catalogue for this role.
    pub(crate) fn inspect(self, path: &Path) -> io::Result<()> {
        inspect(path)?
            .filter(|entry| entry.is_stock() && entry.role == self.role())
            .map(|_| ())
            .ok_or_else(|| io::Error::other(t!("tdo-firmware-invalid", role = self.label())))
    }

    fn path(
        self,
        config: &Config,
        found: &[(TdoEntry, PathBuf)],
        model: TdoModel,
        game: &str,
    ) -> Option<PathBuf> {
        if !model.roles().contains(&self.role()) {
            return None;
        }
        let configured = if option(config, game, FIRMWARE) == Some("folder") {
            None
        } else {
            bios::path(config, self.key())
        };
        configured.map(Path::to_owned).or_else(|| {
            accepted_stock(model, self.role())
                .into_iter()
                .find_map(|entry| found.iter().find(|(image, _)| *image == entry))
                .map(|(_, path)| path.clone())
        })
    }

    fn row(self, config: &Config, found: &[(TdoEntry, PathBuf)]) -> BiosRow {
        let (_, model, _) = profile(config, "");
        let path = self.path(config, found, model, "");
        let detail = accepted_names(model, self.role());
        let status = path.as_ref().map_or_else(
            || {
                if model.roles().contains(&self.role()) {
                    t!("tdo-firmware-missing")
                } else {
                    t!("tdo-firmware-optional")
                }
            },
            |path| path.display().to_string(),
        );
        BiosRow {
            key: self.key(),
            label: self.label(),
            status,
            detail,
            overridden: bios::path(config, self.key()).is_some(),
            warning: model.roles().contains(&self.role())
                && path.as_deref().is_none_or(|path| {
                    !inspect(path).ok().flatten().is_some_and(|entry| {
                        entry.is_stock() && entry.role == self.role() && entry.accepted_by(model)
                    })
                }),
            alternative_boot: None,
            candidates: Vec::new(),
        }
    }
}

pub(crate) fn bios_rows(config: &Config, folder: &Path) -> [BiosRow; 2] {
    let found = scan(folder);
    Slot::ALL.map(|slot| slot.row(config, &found))
}

fn accepted_names(model: TdoModel, role: TdoRole) -> String {
    accepted_stock(model, role)
        .iter()
        .map(|entry| entry.label)
        .collect::<Vec<_>>()
        .join(", ")
}

fn profile_with(
    config: &Config,
    game: &str,
    inspect_system: impl FnOnce(&Path) -> Option<TdoEntry>,
) -> (&'static str, TdoModel, TdoProfile) {
    let selected = option(config, game, MODEL);
    if let Some(profile) = PROFILES
        .into_iter()
        .find(|&(key, _, _)| Some(key) == selected)
    {
        return profile;
    }
    if option(config, game, FIRMWARE) == Some("folder") {
        return PROFILES[0];
    }
    let entry = bios::path(config, Slot::System.key())
        .and_then(inspect_system)
        .filter(|entry| entry.is_stock() && entry.role == TdoRole::System);
    PROFILES
        .into_iter()
        .find(|&(_, model, _)| entry.is_some_and(|entry| entry.accepted_by(model)))
        .unwrap_or(PROFILES[0])
}

fn profile(config: &Config, game: &str) -> (&'static str, TdoModel, TdoProfile) {
    profile_with(config, game, |path| inspect(path).ok().flatten())
}

pub(crate) fn selected_profile(config: &Config, game: &str) -> TdoProfile {
    profile(config, game).2
}

fn board_source(config: &Config, game: &str) -> super::BoardSource {
    let selected = option(config, game, MODEL);
    if PROFILES.iter().any(|&(key, _, _)| Some(key) == selected) {
        super::BoardSource::Explicit
    } else {
        super::BoardSource::Detected
    }
}

fn machine(
    config: &Config,
    folder: &Path,
    game: &str,
) -> Result<(TdoConfig, TdoFirmware, String), Box<Problem>> {
    let (_, model, profile) = profile(config, game);
    let resolve = || {
        let found = scan(folder);
        let system = Slot::System.path(config, &found, model, game);
        let kanji = Slot::Kanji.path(config, &found, model, game);
        load(
            TdoRequest::stock(model),
            TdoPaths {
                system: system.as_deref(),
                kanji: kanji.as_deref(),
            },
        )
    };
    let resolved = local_first(resolve, Result::is_ok).map_err(|error| {
        let role = match &error {
            top_content::firmware::tdo::TdoFirmwareError::MissingRole { role, .. }
            | top_content::firmware::tdo::TdoFirmwareError::WrongLength { role, .. }
            | top_content::firmware::tdo::TdoFirmwareError::UnknownHash { role, .. }
            | top_content::firmware::tdo::TdoFirmwareError::NonStockRefused { role, .. }
            | top_content::firmware::tdo::TdoFirmwareError::RoleMismatch {
                expected_role: role,
                ..
            }
            | top_content::firmware::tdo::TdoFirmwareError::ModelMismatch { role, .. }
            | top_content::firmware::tdo::TdoFirmwareError::Io { role, .. } => *role,
        };
        let slot = if role == TdoRole::System {
            Slot::System
        } else {
            Slot::Kanji
        };
        let summary = if accepted_stock(model, role).is_empty() {
            t!("tdo-firmware-unqualified", model = model.name())
        } else {
            t!(
                "tdo-firmware-required",
                role = slot.label(),
                model = model.name()
            )
        };
        let mut problem = Problem::new(summary, format!("{error}\n{}", folder.display()));
        problem.firmware = true;
        problem.firmware_system = Some(System::Tdo);
        Box::new(problem)
    })?;
    let firmware = TdoFirmware::from_stock_bytes(
        profile,
        resolved.firmware.system().into(),
        resolved.firmware.kanji().map(Into::into),
    )
    .map_err(|error| {
        let mut problem = Problem::new(t!("tdo-firmware-setup"), error.to_string());
        problem.firmware = true;
        problem.firmware_system = Some(System::Tdo);
        Box::new(problem)
    })?;
    Ok((
        machine_config(config, game, profile),
        firmware,
        model.name().into(),
    ))
}

/// The machine a launch builds, from the settings of the game.
fn machine_config(config: &Config, game: &str, profile: TdoProfile) -> TdoConfig {
    let mut machine = TdoConfig::stock(profile);
    machine.multiplier = CLOCKS
        .iter()
        .find(|&&(id, _, _)| Some(id) == option(config, game, CLOCK))
        .map_or(TdoClockMultiplier::X1, |&(_, _, multiplier)| multiplier);
    machine.execution = execution(config, game);
    machine
}

pub(super) struct Media {
    launch: TdoLaunch,
    ports: [u32; 2],
    guest_faults: bool,
    pub titles: Vec<String>,
}

impl Media {
    pub(super) fn uses_play_schedule(&self) -> bool {
        self.launch.config.execution == TdoExecutionProfile::Play
    }

    /// # Errors
    /// Returns startup, profile disk, or input configuration errors.
    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        save: &Path,
        options: RuntimeOptions,
    ) -> io::Result<GameRuntime> {
        let launch = self.launch.clone();
        let ports = self.ports;
        let guest_faults = self.guest_faults;
        let directory = save.parent().map(Path::to_owned);
        Runtime::spawn_with(clock, None, options, move |_| {
            let mut runtime = TdoRuntimeSession::open(launch, directory.as_deref())?;
            if guest_faults {
                runtime
                    .session()
                    .set_tdo_faults(true)
                    .map_err(|error| io::Error::other(format!("3DO guest faults: {error:?}")))?;
            }
            for (port, device) in [0, 1].into_iter().zip(ports) {
                runtime
                    .session()
                    .set_device(port, device)
                    .map_err(|error| io::Error::other(format!("3DO port {port}: {error:?}")))?;
            }
            Ok(runtime)
        })
        .map(GameRuntime::new)
    }

    fn diagnostic_firmware(&self) -> Vec<crate::diagnostic_log::Firmware> {
        use crate::diagnostic_log::Firmware;
        let firmware = &self.launch.firmware;
        let mut images = vec![Firmware::sha256("3DO system ROM", &firmware.rom1_sha256())];
        if let Some(hash) = firmware.rom2_sha256() {
            images.push(Firmware::sha256("3DO kanji ROM", &hash));
        }
        images
    }

    pub(super) fn diagnostic_media(&self) -> crate::diagnostic_log::Media {
        crate::diagnostic_log::Media {
            system: NAME,
            discs: self
                .launch
                .disc
                .iter()
                .map(|disc| crate::diagnostic_log::Disc::from_toc(disc.media()))
                .collect(),
            is_disc_boot: true,
            firmware: self.diagnostic_firmware(),
            execution_profile: Some(match self.launch.config.execution {
                TdoExecutionProfile::Exact => "Exact",
                TdoExecutionProfile::Play => "Fast",
            }),
            ..crate::diagnostic_log::Media::default()
        }
    }
}

pub(crate) fn opera_volume_name(evidence: &top_content::DiscEvidence) -> Option<String> {
    evidence
        .opera
        .volume
        .as_ref()
        .map(top_content::OperaVolumeSummary::display_name)
        .filter(|name| !name.trim().is_empty())
}

/// Stage the chosen family with validated stock firmware and a bound disc.
/// The importer binds the original disc media. Disc-image patching awaits
/// a disc patch format in the games repository schema.
///
/// # Errors
/// Reports the missing or incompatible firmware or invalid disc geometry.
pub(crate) fn stage(
    config: &Config,
    folders: &Folders,
    source: &Source,
    mounted: Option<ngcd::Choice>,
    trace: &Trace,
) -> Result<Staged, Refusal> {
    let key = mounted.as_ref().map_or_else(
        || content_key::TDO_EMPTY.into(),
        |choice| disc_key(&choice.probe.disc),
    );
    let refuse = |problem| Refusal::new(source, Some(key.clone()), problem);
    let guest_faults = option(config, &key, FAULTS) == Some("on");
    if guest_faults && execution(config, &key) == TdoExecutionProfile::Play {
        return Err(refuse(
            crate::load_error::LaunchMessage::new("tdo-debugger-requires-exact")
                .problem("3DO guest-fault detectors require Accurate."),
        ));
    }
    let default = folders.default_bios();
    let folder = bios::path(config, bios::FOLDER).unwrap_or(&default);
    let (machine, firmware, model) =
        self::machine(config, folder, &key).map_err(|problem| refuse(*problem))?;
    let mut titles = Vec::new();
    let model = format!("{model} · {}", execution_label(config, machine.execution));
    let mut detail = format!("{NAME} · {model}");
    let disc = if let Some(choice) = mounted {
        titles.push(source.title());
        if let Some(raw) = choice.probe.disc.data_track_raw_sha1() {
            let _ = write!(
                detail,
                "\nRedump SHA-1 {:x}",
                sha1::digest::Output::<sha1::Sha1>::from(raw)
            );
        }
        Some(
            TdoDisc::from_media(choice.probe.disc.into_parts().0)
                .map_err(|error| refuse(Problem::new(error.to_string(), NAME)))?,
        )
    } else {
        None
    };
    let files = save_files_with(
        folders,
        config,
        &key,
        &machine,
        firmware.rom1_sha256(),
        firmware.rom2_sha256(),
    )
    .map_err(|error| refuse(Problem::new(error.to_string(), NAME)))?;
    let ports = ports(config, &key);
    let board = BoardStatus {
        short: model,
        full: detail,
        source: board_source(config, &key),
        sms_profile: None,
    };
    let media = Media {
        launch: TdoLaunch {
            config: machine,
            firmware,
            disc,
            instance: NonZeroU64::MIN,
        },
        ports,
        guest_faults,
        titles,
    };
    Ok(staged(source, key, files, board, media, trace))
}

fn staged(
    source: &Source,
    key: String,
    files: GameFiles,
    board: BoardStatus,
    media: Media,
    trace: &Trace,
) -> Staged {
    Staged {
        trace: trace.clone(),
        discovery: None,
        mdplus_off: None,
        mdplus: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.clone().into(),
        key,
        files,
        board,
        svp_cartridge_boot: false,
        movie: None,
        family: top_content::Family::Tdo,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Tdo(Box::new(media)),
        save_enabled: false,
        bytes: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The hex is SHA-256 of the listed parts, from a separate program.
    #[test]
    fn state_files_keep_their_names() {
        let mut machine = TdoConfig::stock(TdoProfile::Fz1Usa);
        machine.seed = 7;
        assert_eq!(
            state_key("tdo-empty", &machine, [0x11; 32], None),
            "tdo-7074cbdd2af4426fa99436bfb2af6f08dcfdbf84296ec4f06374eede09fbc429"
        );
        machine.profile = TdoProfile::Fz1Japan;
        machine.multiplier = TdoClockMultiplier::X3_2;
        assert_eq!(
            state_key("tdo-disc-x", &machine, [0x11; 32], Some([0x22; 32])),
            "tdo-3e227932d432033fc7ef1d9f2c202c0f2e97247abf62117fff236c8ec7a7acf2"
        );
    }

    #[test]
    fn tdo_profile_status_uses_the_configured_language() {
        let config = Config {
            language: "es".into(),
            ..Config::default()
        };
        assert_eq!(
            execution_label(&config, TdoExecutionProfile::Exact),
            "Preciso"
        );
        assert_eq!(
            execution_label(&config, TdoExecutionProfile::Play),
            "Más rápido"
        );
    }

    #[test]
    fn tdo_defaults_to_exact_and_keeps_legacy_play_out_of_settings() {
        let game = "tdo-disc-fixture";
        let mut config = Config::default();
        assert!(options().iter().all(|row| row.key != EXECUTION));
        assert_eq!(execution(&config, game), TdoExecutionProfile::Exact);
        config.options.insert(EXECUTION.into(), "play".into());
        assert_eq!(execution(&config, game), TdoExecutionProfile::Exact);
        config
            .game_options
            .entry(game.into())
            .or_default()
            .insert(EXECUTION.into(), "play".into());
        assert_eq!(execution(&config, game), TdoExecutionProfile::Exact);
    }

    #[test]
    fn fast_refuses_a_saved_guest_fault_probe_before_opening_firmware() {
        use top_host_api::ExecutionProfile::Fast;

        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_owned());
        let mut config = Config::default();
        assert!(config.set_launch_profile(System::Tdo, None, Fast, Some(Fast)));
        config.options.insert(FAULTS.into(), "on".into());
        let source = Source::file(dir.path().join("tdo"));
        let refusal = stage(&config, &folders, &source, None, &Trace::default())
            .err()
            .unwrap();
        assert!(refusal.problem.detail.contains("guest-fault detectors"));
    }

    #[test]
    fn fast_is_an_explicit_opt_in_for_the_native_tdo_play_schedule() {
        use top_host_api::ExecutionProfile::{Exact, Fast};
        let mut config = Config {
            language: "de".into(),
            ..Config::default()
        };
        let locale = top_i18n::LocaleSnapshot::for_tag("de");
        let key = top_runtime::content_key::tdo_disc([1; 32]);
        assert!(config.set_launch_profile(System::Tdo, None, Fast, Some(Fast)));
        assert_eq!(execution(&config, &key), TdoExecutionProfile::Play);
        assert_eq!(
            execution_label(&config, execution(&config, &key)),
            locale.t("execution-fast")
        );
        assert!(config.set_launch_profile(System::Tdo, Some(&key), Fast, Some(Exact)));
        assert_eq!(execution(&config, &key), TdoExecutionProfile::Exact);
        assert_eq!(
            execution_label(&config, execution(&config, &key)),
            locale.t("execution-exact")
        );
    }

    /// Slot N of each profile is a file of its own, so a save under Play
    /// leaves the Exact state as it was, and it still loads.
    #[test]
    fn play_slots_leave_exact_slots_unchanged_and_share_the_nvram() {
        use top_host_api::{CoreSession as _, StateContext, StateSource};
        use top_session::TdoSession;

        let boot = |execution| {
            TdoSession::boot(
                TdoConfig::default().with_execution(execution),
                TdoFirmware::synthetic(vec![0; 1_048_576].into_boxed_slice(), None).unwrap(),
                None,
                NonZeroU64::MIN,
                None,
            )
            .unwrap()
        };
        let state = |execution| boot(execution).save_bytes(StateContext::File).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_owned());
        let config = Config::default();
        let files = |choice| {
            let machine =
                machine_config(&config, "tdo-empty", TdoProfile::Fz1Usa).with_execution(choice);
            let key = state_key("tdo-empty", &machine, [0x11; 32], None);
            game_files(&folders, &config, &machine, &key).unwrap()
        };
        let write = |path: &Path, bytes: &[u8]| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        };

        let exact = files(TdoExecutionProfile::Exact);
        let before = state(TdoExecutionProfile::Exact);
        write(&exact.slots[2], &before);
        let play = files(TdoExecutionProfile::Play);
        assert_eq!(play.save, exact.save);
        assert_eq!(
            play.slots[2].parent().unwrap().file_name().unwrap(),
            "tdo-play"
        );
        let saved = state(TdoExecutionProfile::Play);
        assert_ne!(saved, before);
        write(&play.slots[2], &saved);

        let again = files(TdoExecutionProfile::Exact);
        assert_eq!(again.slots, exact.slots);
        let loaded = std::fs::read(&again.slots[2]).unwrap();
        assert_eq!(loaded, before);
        boot(TdoExecutionProfile::Exact)
            .load_state(StateContext::File, StateSource::Bytes(&loaded))
            .unwrap();
    }

    #[test]
    fn library_slot_lookup_rejects_invalid_keys_and_matches_launch_paths() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::legacy(dir.path().to_owned());
        let mut config = Config::default();
        let key = content_key::tdo_disc([0x1a; 32]);
        assert!(valid_disc_key(&key));
        assert!(!valid_disc_key("tdo-disc-../invalid"));
        assert!(!valid_disc_key("tdo-disc-1234"));
        assert!(!valid_disc_key(&format!("tdo-disc-{}", "1A".repeat(32))));
        assert!(!valid_disc_key(content_key::TDO_EMPTY));

        let unused = SlotLookup::new(&config, &folders);
        assert!(unused.scanned.is_empty());
        assert!(matches!(
            unused.inspected_system,
            InspectedSystem::Unchecked
        ));

        let mut lookup =
            SlotLookup::with_firmware_digests(TdoModel::PanasonicFz1Usa, [0x11; 32], None);
        assert!(
            lookup
                .save_files(&folders, &config, "tdo-disc-../invalid")
                .is_none()
        );
        assert!(
            lookup
                .save_files(&folders, &config, content_key::TDO_EMPTY)
                .is_none()
        );
        assert!(!lookup.has_slot(&folders, &config, "tdo-disc-../invalid"));

        for choice in ["play", "exact"] {
            config.options.insert(EXECUTION.into(), choice.into());
            let machine = machine_config(&config, &key, TdoProfile::Fz1Usa);
            let expected =
                save_files_with(&folders, &config, &key, &machine, [0x11; 32], None).unwrap();
            let resolved = lookup.save_files(&folders, &config, &key).unwrap();
            assert_eq!(resolved.save, expected.save);
            assert_eq!(resolved.slots, expected.slots);
        }

        // Per-game override wins over the global choice.
        config.options.insert(EXECUTION.into(), "play".into());
        config
            .game_options
            .entry(key.clone())
            .or_default()
            .insert(EXECUTION.into(), "exact".into());
        let exact_files = lookup.save_files(&folders, &config, &key).unwrap();
        assert_ne!(
            exact_files.slots[0].parent().unwrap().file_name().unwrap(),
            "tdo-play"
        );
        std::fs::create_dir_all(exact_files.save.parent().unwrap()).unwrap();
        std::fs::write(&exact_files.save, b"console nvram").unwrap();
        assert!(!lookup.has_slot(&folders, &config, &key));
        std::fs::create_dir_all(exact_files.slots[1].parent().unwrap()).unwrap();
        std::fs::write(&exact_files.slots[1], b"exact slot").unwrap();
        assert!(lookup.has_slot(&folders, &config, &key));

        config
            .game_options
            .get_mut(&key)
            .unwrap()
            .insert(EXECUTION.into(), "play".into());
        assert!(lookup.has_slot(&folders, &config, &key));
    }

    #[test]
    fn japanese_profile_names_system_rom_and_unqualified_model_has_clear_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        for (model, expected) in [
            ("fz1-japan", "3DO System ROM1"),
            ("fz10-japan-anvil", "No compatible stock firmware"),
        ] {
            config.options.insert(MODEL.into(), model.into());
            let Err(problem) = machine(&config, dir.path(), "tdo-empty") else {
                panic!("unexpected firmware");
            };
            assert_eq!(problem.firmware_system, Some(System::Tdo));
            assert!(problem.summary.contains(expected), "{}", problem.summary);
            assert!(!problem.summary.contains(".bin"), "{}", problem.summary);
        }
    }

    #[test]
    fn folder_images_are_found_by_content_and_an_explicit_choice_wins() {
        let dir = tempfile::tempdir().unwrap();
        let catalogued = |name: &str| {
            *top_content::firmware::tdo::CATALOG
                .iter()
                .find(|entry| entry.label == name)
                .unwrap()
        };
        // Stand-ins: each file holds the name of the image it plays.
        for (file, plays) in [
            ("my console.rom", "panafz1.bin"),
            ("patched.bin", "panafz1j-norsa.bin"),
            ("panafz1j.bin", "something else"),
            ("tipos.dat", "panafz1j-kanji.bin"),
            ("z.rom", "panafz1j.bin"),
        ] {
            std::fs::write(dir.path().join(file), plays).unwrap();
        }
        let found = top_content::firmware::images::scan(
            dir.path(),
            |_| true,
            |image| {
                let plays = std::str::from_utf8(image.bytes().unwrap()).unwrap();
                (plays != "something else").then(|| catalogued(plays))
            },
        );
        assert_eq!(found.len(), 4);

        let mut config = Config::default();
        let resolve = |config: &Config, slot: Slot, model| {
            slot.path(config, &found, model, "tdo-empty")
                .map(|path| path.file_name().unwrap().to_owned())
        };
        let (usa, japan) = (TdoModel::PanasonicFz1Usa, TdoModel::PanasonicFz1Japan);
        assert_eq!(
            resolve(&config, Slot::System, usa).unwrap(),
            "my console.rom"
        );
        assert_eq!(resolve(&config, Slot::System, japan).unwrap(), "z.rom");
        assert_eq!(resolve(&config, Slot::Kanji, japan).unwrap(), "tipos.dat");
        assert_eq!(resolve(&config, Slot::Kanji, usa), None);

        let chosen = dir.path().join("chosen.rom");
        config
            .bios
            .insert(Slot::System.key().into(), chosen.to_str().unwrap().into());
        assert_eq!(resolve(&config, Slot::System, usa).unwrap(), "chosen.rom");
        config.options.insert(FIRMWARE.into(), "folder".into());
        assert_eq!(
            resolve(&config, Slot::System, usa).unwrap(),
            "my console.rom"
        );
    }

    #[test]
    fn each_device_choice_resolves_and_game_values_override_global_values() {
        let mut config = Config::default();
        let game = "tdo-disc-fixture";
        config.options.insert(PORTS[0].into(), "mouse".into());
        for (key, _, device) in DEVICES {
            config
                .game_options
                .entry(game.into())
                .or_default()
                .insert(PORTS[1].into(), key.into());
            assert_eq!(ports(&config, game), [2, device]);
        }
        assert_eq!(ports(&config, "tdo-empty"), [2, 0]);
    }

    #[test]
    fn desktop_options_and_bindings_round_trip_in_the_config_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("topemu.toml");
        let game = "tdo-disc-fixture";
        let mut file = top_runtime::config::ConfigFile::open(path.clone()).unwrap();
        file.settings
            .options
            .insert(MODEL.into(), "fz10-europe-anvil".into());
        file.settings.options.insert(CLOCK.into(), "6/5".into());
        file.settings
            .game_options
            .entry(game.into())
            .or_default()
            .insert(PORTS[0].into(), "gun".into());
        let mut bindings = global_bindings(&file.settings);
        top_runtime::input::clear_row(
            &mut bindings,
            top_runtime::input::Port::One,
            top_runtime::input::Button::A,
        );
        save_bindings(&mut file.settings, Some(game), &bindings);
        file.save().unwrap();

        let reopened = top_runtime::config::ConfigFile::open(path)
            .unwrap()
            .settings
            .clone();
        assert_eq!(
            selected_profile(&reopened, game),
            TdoProfile::Fz10EuropeAnvil
        );
        assert_eq!(option(&reopened, game, CLOCK), Some("6/5"));
        assert_eq!(ports(&reopened, game), [4, 0]);
        assert_eq!(
            top_runtime::input::effective(&global_bindings(&reopened), &overrides(&reopened, game)),
            bindings
        );
    }

    #[test]
    fn native_desktop_launch_starts_paused_with_its_own_control_ports() {
        let dir = tempfile::tempdir().unwrap();
        let save = dir.path().join("tdo-fz1-usa.nvram");
        let media = Media {
            launch: TdoLaunch {
                config: TdoConfig::default(),
                firmware: TdoFirmware::synthetic(vec![0; 1_048_576].into_boxed_slice(), None)
                    .unwrap(),
                disc: None,
                instance: NonZeroU64::MIN,
            },
            ports: [257, 513],
            guest_faults: false,
            titles: Vec::new(),
        };
        let core = media
            .spawn(
                top_runtime::MonotonicClock::default(),
                &save,
                RuntimeOptions::default(),
            )
            .unwrap();
        let status = core.runtime.status();
        assert!(status.paused);
        assert_eq!(status.port_one_device, Some(257));
        assert_eq!(status.port_two_device, Some(513));
        core.runtime.shutdown().unwrap();
    }

    #[test]
    fn board_source_follows_explicit_model_choice() {
        use super::super::BoardSource;
        let mut config = Config::default();
        assert_eq!(board_source(&config, "game"), BoardSource::Detected);
        config.options.insert(FIRMWARE.into(), "folder".into());
        assert_eq!(board_source(&config, "game"), BoardSource::Detected);
        config.options.insert(MODEL.into(), "unknown".into());
        assert_eq!(board_source(&config, "game"), BoardSource::Detected);
        config
            .options
            .insert(MODEL.into(), "fz10-europe-anvil".into());
        assert_eq!(board_source(&config, "game"), BoardSource::Explicit);
        config.options.remove(MODEL);
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(MODEL.into(), "sanyo-try-japan".into());
        assert_eq!(board_source(&config, "game"), BoardSource::Explicit);
        assert_eq!(board_source(&config, "other"), BoardSource::Detected);
    }

    #[test]
    fn staged_game_carries_tdo_family_and_keeps_names() {
        let dir = tempfile::tempdir().unwrap();
        let folders = Folders::load(dir.path().join("data"), dir.path().join("old")).unwrap();
        let config = Config::default();
        let machine = TdoConfig::default();
        let firmware = TdoFirmware::synthetic(vec![0; 1_048_576].into_boxed_slice(), None).unwrap();
        let key = content_key::TDO_EMPTY.to_owned();
        let state_key = state_key(
            &key,
            &machine,
            firmware.rom1_sha256(),
            firmware.rom2_sha256(),
        );
        let state_dir = folders.path(DataFolder::States, &config);
        let nvram = top_session::tdo_nvram_filename(machine.profile);
        let files = GameFiles {
            save: folders.path(DataFolder::Saves, &config).join(&nvram),
            slots: std::array::from_fn(|i| {
                state_dir.join(format!("{state_key}.slot{}.state", i + 1))
            }),
            notice: None,
        };
        let media = Media {
            launch: TdoLaunch {
                config: machine,
                firmware,
                disc: None,
                instance: NonZeroU64::MIN,
            },
            ports: [1, 0],
            guest_faults: false,
            titles: Vec::new(),
        };
        let source = Source::file(dir.path().join("tdo"));
        let board = BoardStatus {
            short: "FZ-1".into(),
            full: "3DO · FZ-1".into(),
            source: super::super::BoardSource::Detected,
            sms_profile: None,
        };
        let game = staged(&source, key, files, board, media, &Trace::default());
        assert_eq!(game.family, top_content::Family::Tdo);
        assert_eq!(game.hardware_family(), top_content::Family::Tdo);
        assert_eq!(game.key, content_key::TDO_EMPTY);
        assert_eq!(game.system_label(), NAME);
        assert_eq!(
            game.diagnostic_media(None).system,
            top_content::Family::Tdo.label()
        );
        assert_eq!(
            game.files.save.file_name().and_then(|name| name.to_str()),
            Some(nvram.as_str())
        );
        assert!(
            game.files.slots[0]
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("tdo-") && name.ends_with(".slot1.state"))
        );
    }
}
