// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 content, firmware and confirmed saves preflight for headless hosts.

use std::{
    fs, io,
    num::NonZeroU8,
    path::{Path, PathBuf},
};
use top_content::firmware::{Folder, Slot};
use top_core::{
    a7800::{A7800TimingProfile, BiosRole, HscMedia, SaveMedia, cartridge_battery_key},
    cartridge::a7800::Irq,
};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionValue};
use top_session::{
    A2600Settings, A7800Session,
    a7800::{
        Presentation, battery_filename, debug::symbols::A7800Symbols, eeprom_filename, hsc_filename,
    },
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
};

mod music;
pub use music::{cartridge_music, needs_music};
pub use top_core::a7800::bupchip::Music;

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
    let folder = match folder.map(Folder::scan).transpose() {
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
        let mut row = def(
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
        );
        row.enhancement = None;
        rows.push(row);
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
        EnhancementClass::MachineAltering,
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
                    format!("Atari 7800 content: {error:?}"),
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
        .map_err(|error| PreflightError::Content(format!("Atari 7800 content: {error:?}")))?;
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
    // "From the game" picked while it runs means the header or the catalogue,
    // not what an override plugged in at this start.
    if let Ok(authored) = resolve_with_music(&prepared.image, BoardChoice::Auto, None, true)
        .or_else(|_| resolve(&prepared.image, BoardChoice::Header))
    {
        session.set_authored_controllers(authored.board().controllers);
    }
    session.set_presentation(prepared.settings.presentation.clone());
    session.set_run_ahead(prepared.settings.run_ahead);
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
}
