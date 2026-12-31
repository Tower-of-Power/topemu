// SPDX-License-Identifier: MPL-2.0
//! Starting a PC Engine, TurboGrafx-16 or `SuperGrafx` `HuCard` (ADR-0033,
//! #542, #547), and the running start that [`super::pcecd`] shares.
//!
//! The console model with its region strap (`pce.model`), the bit order of the
//! file (`pce.encoding`) and the save devices (`pce.tennokoe2`,
//! `pce.memory_base`) are power-on identity: they apply when the game starts.
//! The display area, the GT screen and run-ahead apply at once.
//!
//! What is in the controller port (`pce.port`, and `pce.tap1` to `pce.tap5`
//! behind the `TurboTap`) is power-on identity too. The plain two-button pad is
//! the default. The pad switches (turbo, Avenue Pad 3 wiring, Avenue Pad 6
//! mode) apply at once and are the same for every fitted pad.
//!
//! With the console on Auto, a `SuperGrafx` card (a `.sgx` file, or one the
//! player filed under that system) runs on the `SuperGrafx`. For any other card a
//! known card's region decides, and otherwise a `(USA)` or `(U)` tag in the
//! file name picks the TurboGrafx-16 and anything else the PC Engine. The name tag is a product choice: a US card usually
//! refuses to run on the Japanese console.
//!
//! The media identity for the library, cheats and patches is the SHA-1 of the
//! headerless CPU-order image.
//!
//! Save memory belongs to the hardware, not to the game (#563): the files of
//! the Tennokoe 2, the Tennokoe Bank card and the Memory Base 128 sit in the
//! saves folder and are shared by every card that runs on them. Both devices
//! are off by default, as on a console bought alone.

use std::{
    io,
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::Arc,
};

use top_content::{
    Family, FamilyResolution, Source,
    pce::{Encoding, HuCardError, Mapper, Options as HuCardOptions},
};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionValue};
use top_runtime::{
    Clock, FrameReceiver, PCE_AVENUE3_SWITCH_KEY, PCE_AVENUE6_MODE_KEY, PCE_LCD_KEY,
    PCE_RUN_AHEAD_KEY, PCE_TURBO_I_KEY, PCE_TURBO_II_KEY, PCE_VIEWPORT_KEY, PceAccessories,
    PceBase, PceController, PceDevice, PceLaunchOptions, PceLiveOptions, PcePadSwitches, PceRegion,
    PceSaveStore, PceViewport, PreparedPce, PreparedPceCd, Runtime, RuntimeOptions, config::Config,
    movie::BenchMovie, pce_save_filename,
};
use top_session::pce_symbols::{ImageLayout, PceSymbols};
use top_ui::settings::DataFolder;

use super::{
    BoardSource, BoardStatus, Launch, Refusal, Staged,
    pcecd::{PCE_CD_UNIT_KEY, PCE_SYSTEM_CARD_KEY},
    replay::{self, Replays},
    system_status,
};
use crate::{
    folders::{Folders, GameFiles},
    load_error::Problem,
};

/// The console model and region strap, a power-on choice.
pub(crate) const PCE_MODEL_KEY: &str = "pce.model";
/// The bit order of the file, asked only when it does not say.
pub(crate) const PCE_ENCODING_KEY: &str = "pce.encoding";
/// The Tennokoe 2 backup unit, a power-on choice.
pub(crate) const PCE_TENNOKOE2_KEY: &str = "pce.tennokoe2";
/// The Memory Base 128 on the controller port, a power-on choice.
pub(crate) const PCE_MEMORY_BASE_KEY: &str = "pce.memory_base";

/// The device in the controller port, a power-on choice.
pub(crate) const PCE_PORT_KEY: &str = "pce.port";
/// The device in each `TurboTap` socket, power-on choices.
pub(crate) const PCE_TAP_KEYS: [&str; 5] =
    ["pce.tap1", "pce.tap2", "pce.tap3", "pce.tap4", "pce.tap5"];

/// A prepared `HuCard` or disc ready to start on the core thread.
pub(crate) struct PceStart {
    machine: Machine,
    accessories: PceAccessories,
    save_dir: PathBuf,
    pub(super) symbols: Arc<PceSymbols>,
    pub(super) symbol_diagnostics: Vec<String>,
}

#[derive(Clone)]
enum Machine {
    Card(Box<PreparedPce>),
    Disc(Box<DiscStart>),
}

#[derive(Clone)]
struct DiscStart {
    prepared: PreparedPceCd,
    /// The catalogue SHA-1 of the disc, in hex.
    sha1: String,
    card_name: &'static str,
    card_sha1: [u8; 20],
}

impl PceStart {
    pub(super) fn disc(
        prepared: PreparedPceCd,
        accessories: PceAccessories,
        save_dir: PathBuf,
        sha1: String,
        (card_name, card_sha1): (&'static str, [u8; 20]),
    ) -> Self {
        Self {
            machine: Machine::Disc(Box::new(DiscStart {
                prepared,
                sha1,
                card_name,
                card_sha1,
            })),
            accessories,
            save_dir,
            symbols: Arc::new(PceSymbols::import(Vec::new(), ImageLayout::HuCard { len: 0 }).0),
            symbol_diagnostics: Vec::new(),
        }
    }

    /// Read the debugger sidecars beside `image` for a disc whose boot
    /// program is placed by `layout`.
    pub(super) fn load_disc_symbols(&mut self, image: &Path, layout: ImageLayout) {
        (self.symbols, self.symbol_diagnostics) = symbol_sidecars(image, layout);
    }

    /// The headerless CPU-order image the session runs, the media identity of
    /// a `HuCard`. A disc has none.
    pub(super) fn canonical_rom_bytes(&self) -> &[u8] {
        match &self.machine {
            Machine::Card(prepared) => &prepared.card().rom,
            Machine::Disc(_) => &[],
        }
    }

    /// The catalogue identity of a disc.
    pub(super) fn disc_sha1(&self) -> Option<&str> {
        match &self.machine {
            Machine::Card(_) => None,
            Machine::Disc(disc) => disc.prepared.ld().is_none().then_some(&disc.sha1),
        }
    }

    pub(super) fn console(&self) -> &'static str {
        console_name(match &self.machine {
            Machine::Card(prepared) => prepared.profile().base,
            Machine::Disc(disc) => disc.prepared.profile().base,
        })
    }

    /// The saves folder, and the file of each memory the machine has, in the
    /// order of [`PceSaveStore::ALL`]: backup RAM, the Tennokoe Bank card and
    /// the Memory Base 128.
    pub(super) fn saves(&self) -> (PathBuf, [Option<String>; 3]) {
        let (profile, unit, bank) = match &self.machine {
            Machine::Card(prepared) => (
                prepared.profile(),
                None,
                matches!(prepared.card().mapper(), Mapper::TennokoeBank),
            ),
            Machine::Disc(disc) => (
                disc.prepared.profile(),
                Some(disc.prepared.board().unit),
                false,
            ),
        };
        let present = [
            unit.is_some() || self.accessories.tennokoe2,
            bank,
            self.accessories.memory_base,
        ];
        let names = std::array::from_fn(|i| {
            present[i].then(|| {
                if i == 0
                    && matches!(&self.machine, Machine::Disc(disc) if disc.prepared.ld().is_some())
                {
                    top_session::pce::pce_ld_bram_filename(profile.region)
                } else {
                    pce_save_filename(profile.base, profile.region, unit, PceSaveStore::ALL[i])
                }
            })
        });
        (self.save_dir.clone(), names)
    }

    /// What a diagnostic log records of a disc start.
    pub(super) fn disc_diagnostics(&self) -> Option<crate::diagnostic_log::Media> {
        use crate::diagnostic_log::{Disc, Firmware, Media};

        let Machine::Disc(disc) = &self.machine else {
            return None;
        };
        Some(Media {
            system: if disc.prepared.ld().is_some() {
                super::pceld::NAME
            } else {
                super::pcecd::NAME
            },
            execution_profile: None,
            region: Some(self.console().into()),
            firmware: vec![Firmware::Known(
                disc.card_name.into(),
                format!(
                    "SHA-1 {:x}",
                    sha1::digest::Output::<sha1::Sha1>::from(disc.card_sha1)
                ),
            )],
            discs: vec![Disc::from_toc(disc.prepared.disc())],
            mld: disc
                .prepared
                .ld()
                .map(|media| crate::diagnostic_log::MldMedia::from_set(Some(media))),
            is_disc_boot: true,
        })
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let machine = self.machine.clone();
        let accessories = self.accessories;
        let symbols = Arc::clone(&self.symbols);
        Runtime::spawn_pce_with_saves(clock, self.save_dir.clone(), options, move || {
            let mut session = match &machine {
                Machine::Card(prepared) => {
                    prepared.boot_with_accessories(accessories, NonZeroU64::MIN)
                }
                Machine::Disc(disc) => disc
                    .prepared
                    .boot_with_accessories(accessories, NonZeroU64::MIN),
            }
            .map_err(|error| io::Error::other(format!("PC Engine launch: {error:?}")))?;
            session.set_pce_symbols(symbols);
            Ok(session)
        })
    }
}

impl<C: Clock + Send + 'static> Replays<C> for PceStart {
    fn replay(
        &self,
        movie: Arc<BenchMovie>,
        clock: C,
        options: RuntimeOptions,
        _: Vec<u8>,
    ) -> io::Result<(Runtime, FrameReceiver)> {
        let machine = self.machine.clone();
        let symbols = Arc::clone(&self.symbols);
        Runtime::spawn_with(clock, None, options, move |_| {
            let mut session = match &machine {
                Machine::Card(prepared) => prepared.replay(&movie),
                Machine::Disc(disc) => disc.prepared.replay(&movie),
            }
            .map_err(replay::refused)?;
            session.set_pce_symbols(symbols);
            Ok(session)
        })
    }
}

const fn console_name(base: PceBase) -> &'static str {
    match base {
        PceBase::PcEngine => "PC Engine",
        PceBase::TurboGrafx16 => "TurboGrafx-16",
        PceBase::SuperGrafx => "SuperGrafx",
    }
}

fn symbol_sidecars(image: &Path, layout: ImageLayout) -> (Arc<PceSymbols>, Vec<String>) {
    let mut files = Vec::new();
    let mut diagnostics = Vec::new();
    for extension in ["map", "sym", "dbg"] {
        let beside = image.with_extension(extension);
        let mut appended = image.as_os_str().to_os_string();
        appended.push(".");
        appended.push(extension);
        let appended = PathBuf::from(appended);
        let additional = (appended != beside).then_some(appended.as_path());
        for path in core::iter::once(beside.as_path()).chain(additional) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            match super::read_sidecar(path, top_session::pce_symbols::MAX_BYTES) {
                Ok(bytes) => match String::from_utf8(bytes) {
                    Ok(text) => files.push((name.into_owned(), text)),
                    Err(_) => diagnostics.push(format!("{name}: invalid UTF-8")),
                },
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => diagnostics.push(format!("{name}: {error}")),
            }
        }
    }
    let (mut symbols, messages) = PceSymbols::import(
        files
            .iter()
            .map(|(name, text)| (name.as_str(), text.as_str()))
            .collect(),
        layout,
    );
    diagnostics.extend(messages);
    symbols.load_sources(|recorded, limit| super::source::read_beside(image, recorded, limit));
    (Arc::new(symbols), diagnostics)
}

/// The effective setting `name` for `key`: the game's, then the global one.
pub(crate) fn option<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|game| game.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

/// The image choices the player saved for `key`.
pub(crate) fn card_options(config: &Config, key: &str) -> HuCardOptions {
    HuCardOptions {
        encoding: match option(config, key, PCE_ENCODING_KEY) {
            Some("cpu") => Some(Encoding::CpuOrder),
            Some("reversed") => Some(Encoding::BitReversed),
            _ => None,
        },
        ..HuCardOptions::default()
    }
}

/// The console the player chose, or `None` for Auto.
pub(super) fn chosen_console(config: &Config, key: &str) -> Option<PceBase> {
    match option(config, key, PCE_MODEL_KEY) {
        Some("japan") => Some(PceBase::PcEngine),
        Some("us") => Some(PceBase::TurboGrafx16),
        Some("sgx") => Some(PceBase::SuperGrafx),
        _ => None,
    }
}

/// What the player plugged into the controller port. Anything else is the
/// plain two-button pad.
pub(super) fn controller(config: &Config, key: &str) -> PceController {
    match option(config, key, PCE_PORT_KEY) {
        Some("turbo-pad") => PceController::Socket(PceDevice::Pad),
        Some("avenue3") => PceController::Socket(PceDevice::AvenuePad3),
        Some("avenue6") => PceController::Socket(PceDevice::AvenuePad6),
        Some("mouse") => PceController::Socket(PceDevice::Mouse),
        Some("multitap") => {
            PceController::TurboTap(
                PCE_TAP_KEYS.map(|socket| match option(config, key, socket) {
                    Some("avenue3") => PceDevice::AvenuePad3,
                    Some("avenue6") => PceDevice::AvenuePad6,
                    Some("mouse") => PceDevice::Mouse,
                    Some("empty") => PceDevice::Empty,
                    _ => PceDevice::Pad,
                }),
            )
        }
        _ => PceController::Digital,
    }
}

/// The pad switches as the player set them. The Avenue Pad 6 starts in its
/// six-button position here, as choosing that pad asks for its buttons.
fn switches(config: &Config, key: &str) -> PcePadSwitches {
    let defaults = PcePadSwitches::default();
    let six = defaults
        .with(PCE_AVENUE6_MODE_KEY, "six")
        .unwrap_or(defaults);
    [
        PCE_TURBO_I_KEY,
        PCE_TURBO_II_KEY,
        PCE_AVENUE3_SWITCH_KEY,
        PCE_AVENUE6_MODE_KEY,
    ]
    .into_iter()
    .fold(six, |switches, name| {
        option(config, key, name)
            .and_then(|value| switches.with(name, value))
            .unwrap_or(switches)
    })
}

/// The save devices the player plugged in.
pub(super) fn accessories(config: &Config, key: &str) -> PceAccessories {
    PceAccessories {
        tennokoe2: option(config, key, PCE_TENNOKOE2_KEY) == Some("on"),
        memory_base: option(config, key, PCE_MEMORY_BASE_KEY) == Some("on"),
    }
}

/// The US tag of a catalogue file name.
pub(super) fn us_name(source: &Source) -> Option<PceRegion> {
    let name = source.game_path().file_stem()?.to_string_lossy();
    (name.contains("(USA") || name.contains("(U)")).then_some(PceRegion::UnitedStates)
}

/// The settings that apply while the game runs.
pub(crate) fn live_options(config: &Config, key: &str) -> PceLiveOptions {
    PceLiveOptions {
        viewport: match option(config, key, PCE_VIEWPORT_KEY) {
            Some("full") => PceViewport::FullRaster,
            _ => PceViewport::Active,
        },
        run_ahead: option(config, key, PCE_RUN_AHEAD_KEY)
            .and_then(|depth| depth.parse().ok())
            .filter(|depth: &std::num::NonZeroU8| depth.get() <= 2),
        lcd: option(config, key, PCE_LCD_KEY) == Some("on"),
        switches: switches(config, key),
    }
}

fn choice(key: &str, label: &str, description: &str, values: &[(&str, &str)]) -> OptionDef {
    OptionDef {
        key: key.into(),
        label: label.into(),
        description: description.into(),
        category: Some("general".into()),
        values: values
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: values[0].0.into(),
        takes_effect_on_load: true,
        enhancement: Some(EnhancementClass::Configuration),
    }
}

/// The rows of the PC Engine settings pages: the power-on choices, then the
/// session's live rows.
#[expect(clippy::too_many_lines, reason = "One table of settings rows.")]
pub(crate) fn options() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let categories = [("general", "General"), ("video", "Video")]
        .into_iter()
        .map(|(key, label)| OptionCategory {
            key: key.into(),
            label: label.into(),
            description: String::new(),
        })
        .collect();
    let mut rows = vec![
        choice(
            PCE_MODEL_KEY,
            "Console",
            "The region is wired into the console, so a new choice starts the game again. Auto follows the card.",
            &[
                ("auto", "Auto"),
                ("japan", "PC Engine (Japan)"),
                ("us", "TurboGrafx-16 (US)"),
                ("sgx", "SuperGrafx"),
            ],
        ),
        choice(
            PCE_ENCODING_KEY,
            "Card file order",
            "How the game file was copied from the card. Change it if the game shows only a black screen or garbage.",
            &[
                ("auto", "Auto"),
                ("cpu", "Standard"),
                ("reversed", "Flipped"),
            ],
        ),
        choice(
            PCE_TENNOKOE2_KEY,
            "Tennokoe 2 save unit",
            "Plug in the add-on that keeps the saves of HuCard games. A new choice starts the game again.",
            &[("off", "Off"), ("on", "On")],
        ),
        choice(
            PCE_MEMORY_BASE_KEY,
            "Memory Base 128",
            "Plug the extra save memory that some games use between the console and the controller. A new choice starts the game again.",
            &[("off", "Off"), ("on", "On")],
        ),
        choice(
            PCE_PORT_KEY,
            "Controller port",
            "What is plugged into the console. A new choice starts the game again.",
            &[
                ("pad", "Two-button pad"),
                ("turbo-pad", "Turbo pad"),
                ("avenue3", "Avenue Pad 3"),
                ("avenue6", "Avenue Pad 6"),
                ("multitap", "TurboTap"),
                ("mouse", "Mouse"),
            ],
        ),
    ];
    for (number, key) in (1..).zip(PCE_TAP_KEYS) {
        rows.push(choice(
            key,
            &format!("TurboTap socket {number}"),
            "What is plugged into this TurboTap socket. A new choice starts the game again.",
            &[
                ("pad", "Pad"),
                ("avenue3", "Avenue Pad 3"),
                ("avenue6", "Avenue Pad 6"),
                ("mouse", "Mouse"),
                ("empty", "Empty"),
            ],
        ));
    }
    let turbo: &[(&str, &str)] = &[("off", "Off"), ("fast", "Fast"), ("slow", "Slow")];
    let live = [
        choice(
            PCE_TURBO_I_KEY,
            "Turbo I",
            "The turbo switch of button I, on every pad that has one.",
            turbo,
        ),
        choice(
            PCE_TURBO_II_KEY,
            "Turbo II",
            "The turbo switch of button II, on every pad that has one.",
            turbo,
        ),
        choice(
            PCE_AVENUE3_SWITCH_KEY,
            "Avenue Pad 3 button III",
            "Which button III presses.",
            &[("select", "Select"), ("run", "Run")],
        ),
        choice(
            PCE_AVENUE6_MODE_KEY,
            "Avenue Pad 6 mode",
            "Six buttons for games that read them, two for games that do not.",
            &[("six", "6 buttons"), ("two", "2 buttons")],
        ),
    ];
    rows.extend(live.map(|row| OptionDef {
        takes_effect_on_load: false,
        ..row
    }));
    rows.extend(top_runtime::pce_option_schema());
    (categories, rows)
}

/// The rows of the PC Engine CD settings pages: the parts of the machine, then
/// the session's live rows. The `HuCard` file order and the Tennokoe 2, which
/// shares the CD unit's port, are not among them.
pub(crate) fn disc_options() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let (categories, mut rows) = options();
    rows.retain(|row| ![PCE_ENCODING_KEY, PCE_TENNOKOE2_KEY].contains(&row.key.as_str()));
    let parts = [
        choice(
            PCE_CD_UNIT_KEY,
            "CD drive",
            "The drive hardware of the console. A new choice starts the game again.",
            &[
                ("auto", "Auto"),
                ("interface", "CD-ROM² / TurboGrafx-CD"),
                ("super", "Super CD-ROM²"),
                ("duo", "Duo / TurboDuo"),
                ("lt", "PC Engine LT with PI-AD18"),
            ],
        ),
        choice(
            PCE_SYSTEM_CARD_KEY,
            "CD System Card",
            "The card that starts the disc. Add its file under BIOS. A new choice starts the game again.",
            &[
                ("auto", "Auto"),
                ("v1", "System Card 1.0"),
                ("v2", "System Card 2.x"),
                ("v3", "System Card 3.0"),
                ("arcade_pro", "Arcade Card Pro"),
                ("arcade_duo", "Arcade Card Duo"),
                ("gex_blue", "Games Express blue"),
                ("gex_green", "Games Express green"),
            ],
        ),
    ];
    // After the console row.
    rows.splice(1..1, parts);
    (categories, rows)
}

/// The state slots of a `HuCard`. Save memory is shared by the hardware and
/// named by the session (#563), so this per-game save path is never written.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: saves.join(format!("pce-{key}.sav")),
        slots: std::array::from_fn(|i| states.join(format!("pce-{key}.slot{}.state", i + 1))),
        notice: None,
    }
}

/// The card's size and mapper for the library's details, or nothing when the
/// image cannot be read without a choice.
pub(crate) fn describe_board_short(config: &Config, key: &str, bytes: &[u8]) -> Option<String> {
    let card = top_content::pce::prepare_hucard(bytes, card_options(config, key), &[]).ok()?;
    let mapper = match card.mapper() {
        Mapper::Sf2 => " · SF2",
        Mapper::Populous => " · Populous",
        Mapper::Linear | Mapper::LinearFlat512 | Mapper::TennokoeBank => "",
    };
    Some(format!("{} KiB HuCard{mapper}", card.rom.len() / 1024))
}

/// The launch choices a start of `source` uses, on the desktop and headless.
/// `family` is the library system the card resolved to.
pub(crate) fn launch_options(
    config: &Config,
    key: &str,
    source: &Source,
    family: Family,
) -> PceLaunchOptions {
    let console = chosen_console(config, key);
    PceLaunchOptions {
        card: card_options(config, key),
        region: console.map(|base| match base {
            PceBase::TurboGrafx16 => PceRegion::UnitedStates,
            PceBase::PcEngine | PceBase::SuperGrafx => PceRegion::Japan,
        }),
        region_hint: us_name(source),
        controller: controller(config, key),
        supergrafx: console.map_or(family == Family::SuperGrafx, |base| {
            base == PceBase::SuperGrafx
        }),
        live: live_options(config, key),
    }
}

fn board_status(prepared: &PreparedPce, resolution: FamilyResolution) -> BoardStatus {
    let card = prepared.card();
    let console = console_name(prepared.profile().base);
    let mut full = format!("{console}, {} KiB HuCard.", card.rom.len() / 1024);
    match card.mapper() {
        Mapper::Sf2 => full.push_str(" Street Fighter II mapper."),
        Mapper::Populous => full.push_str(" Populous mapper with card RAM."),
        Mapper::Linear | Mapper::LinearFlat512 | Mapper::TennokoeBank => {}
    }
    if card.copier_header {
        full.push_str(" The 512-byte copier header was removed.");
    }
    if resolution.provenance == top_content::FamilyProvenance::Explicit {
        full.push(' ');
        full.push_str(&system_status(resolution).full);
    }
    BoardStatus {
        short: console.into(),
        full,
        source: BoardSource::Header,
        sms_profile: None,
    }
}

/// Stage a `HuCard` for the desktop. `card` overrides the saved image choices,
/// for a patched image that is already in CPU order with its mapper resolved.
pub(crate) fn stage(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: FamilyResolution,
    card: Option<HuCardOptions>,
) -> Result<Staged, Refusal> {
    let mut options = launch_options(config, &key, &source, resolution.family);
    if let Some(card) = card {
        options.card = card;
    }
    let prepared = match PreparedPce::from_bytes(&bytes, options, &[]) {
        Ok(prepared) => prepared,
        Err(HuCardError::AmbiguousEncoding) => {
            let mut refusal = Refusal::new(
                &source,
                Some(key.clone()),
                Problem::new(
                    "The bit order of this HuCard file cannot be determined. Choose it to start the game.",
                    "HuCardError::AmbiguousEncoding",
                ),
            );
            refusal.pce_order = Some(key.into());
            return Err(refusal);
        }
        Err(error) => {
            return Err(Refusal::new(
                &source,
                Some(key),
                Problem::new(error.to_string(), format!("{error:?}")),
            ));
        }
    };
    let files = save_files(folders, config, &key);
    let accessories = accessories(config, &key);
    let save_dir = folders.path(DataFolder::Saves, config);
    let board = board_status(&prepared, resolution);
    let rom_len = u32::try_from(prepared.card().rom.len()).unwrap_or_default();
    let (symbols, symbol_diagnostics) =
        symbol_sidecars(&source.path, ImageLayout::HuCard { len: rom_len });
    Ok(Staged {
        trace: crate::load_trace::Trace::start(),
        discovery: None,
        mdplus_off: None,
        mdplus: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.into(),
        key,
        files,
        board,
        svp_cartridge_boot: false,
        movie: None,
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::Pce(Box::new(PceStart {
            machine: Machine::Card(Box::new(prepared)),
            accessories,
            save_dir,
            symbols,
            symbol_diagnostics,
        })),
        save_enabled: false,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecar_discovery_checks_each_name_once() {
        let directory = tempfile::tempdir().unwrap();
        let image = directory.path().join("demo");
        std::fs::write(image.with_extension("sym"), "huc6280 00:E000 Entry\n").unwrap();
        let (symbols, diagnostics) = symbol_sidecars(&image, ImageLayout::HuCard { len: 0x2000 });
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(symbols.entries().len(), 1);
        assert!(symbols.named("Entry").is_some());

        let image = image.with_extension("pce");
        std::fs::write(
            directory.path().join("demo.pce.map"),
            "huc6280 F8:2200 Buffer\n",
        )
        .unwrap();
        let (symbols, diagnostics) = symbol_sidecars(&image, ImageLayout::HuCard { len: 0x2000 });
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(symbols.entries().len(), 2);
        assert!(symbols.named("Buffer").is_some());
    }

    #[test]
    fn saved_choices_override_the_name_and_live_rows_apply_at_once() {
        let mut config = Config::default();
        let japan = Source::file("Game (Japan).pce");
        let usa = Source::file("Game (USA).pce");
        assert_eq!(us_name(&japan), None);
        assert_eq!(us_name(&usa), Some(PceRegion::UnitedStates));
        assert_eq!(chosen_console(&config, "game"), None);
        let auto = launch_options(&config, "game", &japan, Family::SuperGrafx);
        assert!(auto.supergrafx);
        assert!(!launch_options(&config, "game", &japan, Family::PcEngine).supergrafx);
        assert_eq!(card_options(&config, "game").encoding, None);
        config.options.insert(PCE_MODEL_KEY.into(), "japan".into());
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(PCE_ENCODING_KEY.into(), "reversed".into());
        assert_eq!(chosen_console(&config, "game"), Some(PceBase::PcEngine));
        assert!(!launch_options(&config, "game", &japan, Family::SuperGrafx).supergrafx);
        assert_eq!(
            card_options(&config, "game").encoding,
            Some(Encoding::BitReversed)
        );
        assert_eq!(accessories(&config, "game"), PceAccessories::default());
        config
            .options
            .insert(PCE_MEMORY_BASE_KEY.into(), "on".into());
        assert_eq!(
            accessories(&config, "game"),
            PceAccessories {
                tennokoe2: false,
                memory_base: true,
            }
        );
        assert_eq!(controller(&config, "game"), PceController::Digital);
        config
            .options
            .insert(PCE_PORT_KEY.into(), "multitap".into());
        config
            .options
            .insert(PCE_TAP_KEYS[1].into(), "mouse".into());
        let pad = PceDevice::Pad;
        assert_eq!(
            controller(&config, "game"),
            PceController::TurboTap([pad, PceDevice::Mouse, pad, pad, pad])
        );
        config.options.insert(PCE_LCD_KEY.into(), "on".into());
        config.options.insert(PCE_RUN_AHEAD_KEY.into(), "3".into());
        let live = live_options(&config, "game");
        assert!(live.lcd);
        assert_eq!(live.run_ahead, None);
        let (_, rows) = options();
        for row in &rows {
            let power_on = [
                PCE_MODEL_KEY,
                PCE_ENCODING_KEY,
                PCE_TENNOKOE2_KEY,
                PCE_MEMORY_BASE_KEY,
                PCE_PORT_KEY,
            ]
            .contains(&row.key.as_str())
                || PCE_TAP_KEYS.contains(&row.key.as_str());
            assert_eq!(row.takes_effect_on_load, power_on, "{}", row.key);
        }
    }
}
