// SPDX-License-Identifier: MPL-2.0
//! Starting an Atari 5200 cartridge (ADR-0036 section 6).
//!
//! The shared resolver reads the file once: an explicit choice first, then
//! what is known about the file. Only when two cartridge types remain does the
//! player choose, and the choice is saved for the game as an explicit
//! override. The controllers in the jacks and the port count are fixed when
//! the game starts; how the host drives them can change while it runs.

use std::{io, num::NonZeroU64, path::Path};

use top_content::{
    FamilyResolution, Source,
    a5200::{self as cart, ResolveError, Scheme},
    firmware::{Folder, Slot},
};
use top_host_api::{EnhancementClass, OptionCategory, OptionDef, OptionValue, a5200::Profile};
use top_i18n::t;
use top_runtime::{
    Clock, Runtime, RuntimeOptions,
    config::Config,
    input::{A5200_JACKS, A5200Method, A5200Stick, StickCalibration},
    launch::{
        a5200 as rt,
        a5200_board::{self as board, Device, Model},
    },
};
use top_session::{
    A5200_ARTIFACT_KEY, A5200_ASPECT_KEY, A5200_CROP_KEY, A5200_PALETTE_KEY, A5200Presentation,
    A5200Seed, A5200Session,
};
use top_ui::settings::DataFolder;

use super::{BoardStatus, Launch, Refusal, Staged};
use crate::{
    folders::{Folders, GameFiles},
    load_error::{self, Problem},
};

mod symbols;

/// The console's port count: `four` or `two`.
pub(crate) const MODEL_KEY: &str = "a5200.model";
/// The controller in each jack.
pub(crate) const PORT_KEYS: [&str; A5200_JACKS] =
    ["a5200.port1", "a5200.port2", "a5200.port3", "a5200.port4"];
/// How the host drives each jack.
pub(crate) const INPUT_KEYS: [&str; A5200_JACKS] = [
    "a5200.port1.input",
    "a5200.port2.input",
    "a5200.port3.input",
    "a5200.port4.input",
];
pub(crate) const DEAD_ZONE_KEYS: [&str; A5200_JACKS] = [
    "a5200.port1.deadzone",
    "a5200.port2.deadzone",
    "a5200.port3.deadzone",
    "a5200.port4.deadzone",
];
/// The recorded travel of each jack's stick, written by the calibration screen.
pub(crate) const CALIBRATION_KEYS: [&str; A5200_JACKS] = [
    "a5200.port1.calibration",
    "a5200.port2.calibration",
    "a5200.port3.calibration",
    "a5200.port4.calibration",
];
/// A picture the player picked to show above this game's keypad.
pub(crate) const OVERLAY_KEY: &str = "a5200.overlay";

/// Every cartridge type a player can force, in the order the page lists them.
const SCHEMES: [Scheme; 11] = [
    Scheme::Linear4,
    Scheme::Linear8,
    Scheme::Linear16OneChip,
    Scheme::Linear16TwoChip,
    Scheme::Linear32,
    Scheme::BountyBob,
    Scheme::BountyBobFixedFirst,
    Scheme::SuperCart64,
    Scheme::SuperCart128,
    Scheme::SuperCart256,
    Scheme::SuperCart512,
];

/// Two cartridge types that fit the file, waiting for the player to choose.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SchemeChoice {
    pub key: String,
    pub candidates: &'static [Scheme],
}

/// Pick the BIOS shared by desktop and headless launch.
#[allow(clippy::result_large_err)] // Cold launch-error path.
fn firmware(config: &Config, key: &str, bios_dir: &Path) -> Result<rt::SelectedBios, Problem> {
    let choice = rt::BiosChoice::from_option(option(config, key, rt::BiosChoice::KEY));
    let explicit = crate::bios::path(config, Slot::A5200Stock.key());
    let folder = if choice == rt::BiosChoice::Open || explicit.is_some() {
        Folder::default()
    } else {
        match Folder::scan(bios_dir) {
            Ok(folder) => folder,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Folder::default(),
            Err(error) => return Err(Problem::a5200_bios_unusable(&error)),
        }
    };
    choice.resolve(&folder, explicit).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            Problem::a5200_bios_missing()
        } else {
            Problem::a5200_bios_unusable(&error)
        }
    })
}

/// Read one setting, the game's own value before the value for all games.
pub(crate) fn option<'a>(config: &'a Config, key: &str, name: &str) -> Option<&'a str> {
    config
        .game_options
        .get(key)
        .and_then(|game| game.get(name))
        .or_else(|| config.options.get(name))
        .map(String::as_str)
}

pub(crate) fn model(config: &Config, key: &str) -> Model {
    match option(config, key, MODEL_KEY) {
        Some("two") => Model::UniversalTwoPort,
        _ => Model::UniversalFourPort,
    }
}

/// The controller in each jack. A two-port console has no jacks 3 and 4.
pub(crate) fn profiles(config: &Config, key: &str) -> [Profile; A5200_JACKS] {
    let ports = if model(config, key) == Model::UniversalTwoPort {
        2
    } else {
        A5200_JACKS
    };
    core::array::from_fn(|jack| {
        if jack >= ports {
            return Profile::Disconnected;
        }
        match option(config, key, PORT_KEYS[jack]) {
            Some("none") => Profile::Disconnected,
            Some("trakball") => Profile::Trackball,
            Some("wico") => Profile::Wico,
            Some("masterplay") => Profile::Masterplay,
            _ => Profile::Cx52,
        }
    })
}

/// How the host drives each jack. These apply while the game runs.
pub(crate) fn sticks(config: &Config, key: &str) -> [A5200Stick; A5200_JACKS] {
    core::array::from_fn(|jack| {
        let default = A5200Stick::default();
        A5200Stick {
            method: option(config, key, INPUT_KEYS[jack])
                .map_or(default.method, A5200Method::from_option),
            dead_zone: option(config, key, DEAD_ZONE_KEYS[jack])
                .and_then(|value| value.parse().ok())
                .unwrap_or(default.dead_zone),
            calibration: option(config, key, CALIBRATION_KEYS[jack])
                .and_then(StickCalibration::from_setting)
                .unwrap_or_default(),
        }
    })
}

pub(crate) fn presentation(config: &Config, key: &str) -> A5200Presentation {
    let mut presentation = A5200Presentation::default();
    for name in [
        A5200_PALETTE_KEY,
        A5200_ARTIFACT_KEY,
        A5200_CROP_KEY,
        A5200_ASPECT_KEY,
    ] {
        if let Some(value) = option(config, key, name) {
            presentation.set_option(name, value);
        }
    }
    presentation
}

/// Whether the mouse drives one of the jacks.
pub(crate) fn uses_mouse(
    profiles: [Profile; A5200_JACKS],
    sticks: &[A5200Stick; A5200_JACKS],
) -> bool {
    profiles
        .into_iter()
        .zip(sticks)
        .any(|(profile, stick)| match profile {
            Profile::Trackball => true,
            Profile::Cx52 | Profile::Wico => stick.method == A5200Method::Mouse,
            Profile::Disconnected | Profile::Masterplay => false,
        })
}

fn device(profile: Profile) -> Device {
    match profile {
        Profile::Disconnected => Device::Disconnected,
        Profile::Cx52 => Device::Cx52,
        Profile::Trackball => Device::Trackball,
        Profile::Wico => Device::Wico,
        Profile::Masterplay => Device::Masterplay,
    }
}

/// The cartridge type the player chose for this game, if any.
pub(crate) fn chosen_scheme(config: &Config, key: &str) -> Option<Scheme> {
    config
        .game_boards
        .get(key)
        .and_then(|id| id.parse().ok())
        .and_then(Scheme::from_cart_type)
}

/// The value a cartridge type is saved as.
pub(crate) fn scheme_id(scheme: Scheme) -> String {
    scheme.cart_type().to_string()
}

/// A cartridge type in the words of the box and the manual.
pub(crate) fn scheme_label(scheme: Scheme) -> String {
    let size = (scheme.payload_len() / 1024).to_string();
    match scheme {
        Scheme::Linear4 | Scheme::Linear8 | Scheme::Linear32 => {
            t!("dialog-a5200-type-plain", size = size.as_str())
        }
        Scheme::Linear16OneChip => t!("dialog-a5200-type-one-chip", size = size.as_str()),
        Scheme::Linear16TwoChip => t!("dialog-a5200-type-two-chip", size = size.as_str()),
        Scheme::BountyBob => t!("dialog-a5200-type-bounty-bob"),
        Scheme::BountyBobFixedFirst => t!("dialog-a5200-type-bounty-bob-alt"),
        Scheme::SuperCart64
        | Scheme::SuperCart128
        | Scheme::SuperCart256
        | Scheme::SuperCart512 => t!("dialog-a5200-type-super-cart", size = size.as_str()),
    }
}

/// Key and label of every cartridge type, for the cartridge settings page.
pub(crate) fn scheme_choices() -> impl Iterator<Item = (String, String)> {
    SCHEMES
        .into_iter()
        .map(|scheme| (scheme_id(scheme), scheme_label(scheme)))
}

pub(crate) fn resolve_problem(error: ResolveError) -> Problem {
    Problem::a5200_cartridge(error)
}

/// Cartridge summary for the Game settings page.
pub(crate) fn cartridge_status(config: &Config, key: &str, bytes: &[u8]) -> (String, bool) {
    match cart::resolve(bytes, chosen_scheme(config, key)) {
        Ok(resolved) => (scheme_label(resolved.scheme), false),
        Err(error) => (resolve_problem(error).summary, true),
    }
}

/// Everything a start needs beyond the file.
#[derive(Clone)]
pub(crate) struct A5200Start {
    /// The player's own cartridge type, if any. The resolved type is never
    /// stored here: passing it back would mark every cartridge as an explicit
    /// override, which the integrity modes refuse.
    chosen: Option<Scheme>,
    /// The catalogue's key names for the on-screen keypad.
    labels: Option<&'static str>,
    model: Model,
    profiles: [Profile; A5200_JACKS],
    sticks: [A5200Stick; A5200_JACKS],
    presentation: A5200Presentation,
    firmware: rt::SelectedBios,
    symbols: symbols::Sidecars,
}

impl A5200Start {
    fn new(config: &Config, key: &str, firmware: rt::SelectedBios) -> Self {
        Self {
            chosen: chosen_scheme(config, key),
            labels: None,
            model: model(config, key),
            profiles: profiles(config, key),
            sticks: sticks(config, key),
            presentation: presentation(config, key),
            firmware,
            symbols: symbols::Sidecars::default(),
        }
    }

    pub(super) fn symbols(&self) -> &top_session::a5200_symbols::A5200Symbols {
        &self.symbols.symbols
    }

    /// Why a file beside the image was not loaded.
    pub(super) fn symbol_diagnostics(&self) -> &[String] {
        &self.symbols.diagnostics
    }

    /// The controllers in the jacks and how the host drives them.
    pub(super) const fn jacks(&self) -> ([Profile; A5200_JACKS], [A5200Stick; A5200_JACKS]) {
        (self.profiles, self.sticks)
    }

    /// The catalogue's key names, when it knows the game.
    pub(super) const fn labels(&self) -> Option<&'static str> {
        self.labels
    }

    pub(super) fn diagnostic_firmware(&self) -> crate::diagnostic_log::Firmware {
        use crate::diagnostic_log::Firmware;

        match &self.firmware {
            rt::SelectedBios::Stock { path, .. } => Firmware::File("Atari 5200 BIOS", path.clone()),
            rt::SelectedBios::Open { .. } => Firmware::Known(
                "Atari 5200 open BIOS".into(),
                "TopEmu bundled monitor".into(),
            ),
        }
    }

    pub(super) const fn bios_fallback(&self) -> bool {
        matches!(self.firmware, rt::SelectedBios::Open { fallback: true })
    }

    fn boot(&self, bytes: &[u8], seed: A5200Seed) -> io::Result<A5200Session> {
        let config = board::Config {
            model: self.model,
            jacks: self.profiles.map(device),
            ..board::Config::default()
        };
        let mut session = rt::boot_session(
            bytes,
            self.chosen,
            config,
            self.firmware.role(),
            self.firmware.bytes(),
            seed,
            NonZeroU64::MIN,
        )
        .map_err(|error| io::Error::other(format!("Atari 5200 launch: {error:?}")))?;
        session.set_presentation(self.presentation.clone());
        self.symbols.install(&mut session);
        Ok(session)
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
        bytes: Vec<u8>,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        let start = self.clone();
        Runtime::spawn_with(clock, None, options, move |_| {
            start.boot(&bytes, A5200Seed::Default)
        })
    }
}

/// Stage a cartridge before touching any running game.
pub(super) fn stage(
    config: &Config,
    folders: &Folders,
    source: Source,
    key: String,
    bytes: Vec<u8>,
    resolution: FamilyResolution,
) -> Result<Staged, Refusal> {
    let refuse = |problem| Refusal::new(&source, Some(key.clone()), problem);
    let resolved = match cart::resolve(&bytes, chosen_scheme(config, &key)) {
        Ok(resolved) => resolved,
        Err(error) => {
            let mut refusal = refuse(resolve_problem(error));
            if let ResolveError::Ambiguous { candidates, .. } = error {
                refusal.a5200_scheme = Some(Box::new(SchemeChoice {
                    key: key.clone(),
                    candidates,
                }));
            }
            return Err(refusal);
        }
    };
    let scheme = resolved.scheme;
    let labels = resolved.fact.and_then(|fact| fact.keypad_labels);
    let firmware =
        firmware(config, &key, &folders.path(DataFolder::Bios, config)).map_err(&refuse)?;
    let start = A5200Start {
        labels,
        symbols: symbols::Sidecars::discover(
            &source.path,
            u32::try_from(scheme.payload_len()).unwrap_or(u32::MAX),
        ),
        ..A5200Start::new(config, &key, firmware)
    };
    // A trial boot, so that a refusal leaves the running game alone.
    start
        .boot(&bytes, A5200Seed::Default)
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;
    folders
        .game(config, &key, Some(&source.title()))
        .map_err(|error| refuse(load_error::from_start(&error, &source.path)))?;

    let files = save_files(folders, config, &key);
    let label = scheme_label(scheme);
    let board = BoardStatus {
        short: label.clone(),
        full: label,
        ..super::system_status(resolution)
    };
    Ok(Staged {
        trace: crate::load_trace::Trace::default(),
        discovery: None,
        mdplus: None,
        mdplus_off: None,
        patch_title: None,
        content: Vec::new(),
        locator: source.into(),
        key,
        files,
        board,
        svp_cartridge_boot: false,
        family: resolution.family,
        disc_targets: Vec::new(),
        machine_key: None,
        launch: Launch::A5200(Box::new(start)),
        // No cartridge of this console keeps a save.
        save_enabled: false,
        bytes,
    })
}

/// Savestate paths of one game. The console has no cartridge saves, so the
/// save path is never written.
pub(crate) fn save_files(folders: &Folders, config: &Config, key: &str) -> GameFiles {
    let saves = folders.path(DataFolder::Saves, config);
    let states = folders.path(DataFolder::States, config);
    GameFiles {
        save: saves.join(format!("a5200-{key}.sav")),
        slots: std::array::from_fn(|i| states.join(format!("a5200-{key}.slot{}.state", i + 1))),
        notice: None,
    }
}

/// A headless session with the same resolver, settings and BIOS choice.
///
/// # Errors
/// Returns cartridge, BIOS or boot errors.
pub(crate) fn headless(config: &Config, key: &str, rom: &[u8]) -> io::Result<A5200Session> {
    cart::resolve(rom, chosen_scheme(config, key))
        .map_err(|error| io::Error::other(resolve_problem(error).summary))?;
    let bios_dir = crate::bios::path(config, crate::bios::FOLDER).unwrap_or(Path::new(""));
    let firmware =
        firmware(config, key, bios_dir).map_err(|problem| io::Error::other(problem.summary))?;
    A5200Start::new(config, key, firmware).boot(rom, A5200Seed::Default)
}

/// Which rows of the settings page apply: a row is shown while the row it
/// names holds one of the `|`-separated choices, and that row is shown.
pub(crate) fn visible_when(key: &str) -> Option<(&'static str, &'static str)> {
    if let Some(jack) = INPUT_KEYS.iter().position(|&input| input == key) {
        // A Trak-Ball and a Masterplay jack are steered one way only.
        return Some((PORT_KEYS[jack], "cx52|wico"));
    }
    if let Some(jack) = DEAD_ZONE_KEYS.iter().position(|&zone| zone == key) {
        let sticks = if jack == 1 {
            "analog|right-stick"
        } else {
            "analog"
        };
        return Some((INPUT_KEYS[jack], sticks));
    }
    // Jacks 3 and 4 exist on the four-port console only.
    PORT_KEYS[2..].contains(&key).then_some((MODEL_KEY, "four"))
}

/// The rows of the Atari 5200 settings page. The controllers in the jacks
/// and the port count are read at start; the rest applies at once.
#[allow(clippy::too_many_lines)] // One row per setting, in page order.
pub(crate) fn option_schema() -> (Vec<OptionCategory>, Vec<OptionDef>) {
    let category = |key: &str, label: &str| OptionCategory {
        key: key.into(),
        label: label.into(),
        description: String::new(),
    };
    let row = |area: &str,
               key: &str,
               label: String,
               description: &str,
               values: &[(&str, &str)],
               default: &str,
               takes_effect_on_load: bool| OptionDef {
        key: key.into(),
        label,
        description: description.into(),
        category: Some(area.into()),
        values: values
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: default.into(),
        takes_effect_on_load,
        enhancement: Some(if area == "video" {
            EnhancementClass::FinalPresentation
        } else {
            EnhancementClass::Configuration
        }),
    };
    let mut rows = vec![row(
        "general",
        MODEL_KEY,
        "Console".into(),
        "How many controller ports the console has.",
        &[
            ("four", "Four controller ports"),
            ("two", "Two controller ports"),
        ],
        "four",
        true,
    )];
    rows.push(rt::BiosChoice::option_def());
    for jack in 0..A5200_JACKS {
        let port = jack + 1;
        rows.push(row(
            "controls",
            PORT_KEYS[jack],
            format!("Port {port} controller"),
            "What is plugged into this port of the console.",
            &[
                ("cx52", "Joystick (CX52)"),
                ("trakball", "Trak-Ball"),
                ("wico", "Wico analog stick"),
                ("masterplay", "Masterplay with a digital joystick"),
                ("none", "Nothing"),
            ],
            "cx52",
            true,
        ));
        let mut methods = vec![
            ("analog", "Analog stick"),
            ("digital", "On/off directions"),
            ("mouse", "Mouse"),
        ];
        // Twin-stick games read ports 1 and 2.
        if jack == 1 {
            methods.push(("right-stick", "Player 1's right stick"));
        }
        rows.push(row(
            "controls",
            INPUT_KEYS[jack],
            format!("Move port {port} joystick with"),
            "How you steer the joystick. Directions on the keyboard or D-pad always work.",
            &methods,
            "analog",
            false,
        ));
        rows.push(row(
            "controls",
            DEAD_ZONE_KEYS[jack],
            format!("Port {port} stick dead zone"),
            "How far the stick must move before the game sees it.",
            &[
                ("0", "Off"),
                ("5", "5%"),
                ("10", "10%"),
                ("15", "15%"),
                ("20", "20%"),
                ("30", "30%"),
            ],
            "15",
            false,
        ));
    }
    rows.extend([
        row(
            "video",
            A5200_PALETTE_KEY,
            "Palette".into(),
            "Which set of colors the picture uses.",
            &[
                ("measured", "Like a real console"),
                ("reference", "Standard"),
            ],
            "measured",
            false,
        ),
        row(
            "video",
            A5200_ARTIFACT_KEY,
            "Artifact colors".into(),
            "Adds the extra colors some games relied on with an old TV.",
            &[
                ("off", "Off"),
                ("normal", "On"),
                ("reversed", "On, colors swapped"),
            ],
            "off",
            false,
        ),
        row(
            "video",
            A5200_CROP_KEY,
            "Borders".into(),
            "Hide the borders around the picture or show all of it.",
            &[("active", "Hidden"), ("full", "Shown")],
            "active",
            false,
        ),
        row(
            "video",
            A5200_ASPECT_KEY,
            "Aspect ratio".into(),
            "The shape of the picture.",
            &[("television", "TV"), ("square", "Square pixels")],
            "television",
            false,
        ),
    ]);
    (
        vec![
            category("general", "General"),
            category("controls", "Controls"),
            category("video", "Video"),
        ],
        rows,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_content::{Family, FamilyProvenance};
    use top_ui::game_list::System;

    fn resolution() -> FamilyResolution {
        FamilyResolution {
            family: Family::Atari5200,
            provenance: FamilyProvenance::Extension,
            conflicting_hints: false,
        }
    }

    fn stage_file(config: &Config, dir: &Path, bytes: Vec<u8>) -> Result<Staged, Refusal> {
        let path = dir.join("cart.a52");
        std::fs::write(&path, &bytes).unwrap();
        let key = crate::game_key(&bytes);
        stage(
            config,
            &Folders::legacy(dir.to_path_buf()),
            Source::file(&path),
            key,
            bytes,
            resolution(),
        )
    }

    #[test]
    fn only_the_rows_that_apply_are_shown() {
        assert_eq!(visible_when(PORT_KEYS[0]), None);
        assert_eq!(visible_when(PORT_KEYS[2]), Some((MODEL_KEY, "four")));
        assert_eq!(
            visible_when(INPUT_KEYS[3]),
            Some((PORT_KEYS[3], "cx52|wico"))
        );
        assert_eq!(
            visible_when(DEAD_ZONE_KEYS[1]),
            Some((INPUT_KEYS[1], "analog|right-stick"))
        );
        // Every rule names a row of the page and choices that row offers.
        let (_, rows) = option_schema();
        for row in &rows {
            if let Some((parent, values)) = visible_when(&row.key) {
                let parent = rows.iter().find(|row| row.key == parent).unwrap();
                assert!(
                    values
                        .split('|')
                        .all(|value| parent.values.iter().any(|choice| choice.key == value))
                );
            }
        }
    }

    #[test]
    fn an_ambiguous_cartridge_asks_for_its_type() {
        let dir = tempfile::tempdir().unwrap();
        let refusal = stage_file(&Config::default(), dir.path(), vec![0x42; 16 * 1024])
            .err()
            .expect("an unlisted 16 KiB image has two types");
        let choice = refusal.a5200_scheme.expect("the two candidates");
        assert_eq!(
            choice.candidates,
            [Scheme::Linear16TwoChip, Scheme::Linear16OneChip]
        );
    }

    #[test]
    fn a_saved_choice_reaches_the_bios_check() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = vec![0x42; 16 * 1024];
        let mut config = Config::default();
        config
            .options
            .insert(rt::BiosChoice::KEY.into(), "stock".into());
        config
            .game_boards
            .insert(crate::game_key(&bytes), scheme_id(Scheme::Linear16OneChip));
        let refusal = stage_file(&config, dir.path(), bytes)
            .err()
            .expect("no BIOS in an empty folder");
        assert!(refusal.a5200_scheme.is_none());
        assert!(refusal.problem.firmware);
        assert_eq!(refusal.problem.firmware_system, Some(System::Atari5200));
    }

    #[test]
    fn auto_uses_the_open_bios_and_marks_only_the_fallback_for_notice() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        let cart = vec![0; 4096];
        let staged = stage_file(&config, dir.path(), cart.clone())
            .unwrap_or_else(|refusal| panic!("Auto BIOS launch: {}", refusal.problem.summary));
        assert!(staged.a5200_bios_fallback());
        assert!(staged.files.notice.is_none());

        config
            .game_options
            .entry(crate::game_key(&cart))
            .or_default()
            .insert(rt::BiosChoice::KEY.into(), "open".into());
        let staged = stage_file(&config, dir.path(), cart)
            .unwrap_or_else(|refusal| panic!("Open BIOS launch: {}", refusal.problem.summary));
        assert!(!staged.a5200_bios_fallback());
    }

    #[test]
    fn a_start_keeps_only_the_players_own_cartridge_type() {
        let firmware = rt::SelectedBios::Open { fallback: false };
        let mut config = Config::default();
        assert_eq!(
            A5200Start::new(&config, "game", firmware.clone()).chosen,
            None
        );
        config
            .game_boards
            .insert("game".into(), scheme_id(Scheme::Linear32));
        assert_eq!(
            A5200Start::new(&config, "game", firmware).chosen,
            Some(Scheme::Linear32)
        );
    }

    #[test]
    fn a_two_port_console_has_no_third_jack() {
        let mut config = Config::default();
        config.options.insert(MODEL_KEY.into(), "two".into());
        config
            .options
            .insert(PORT_KEYS[0].into(), "trakball".into());
        assert_eq!(
            profiles(&config, "game"),
            [
                Profile::Trackball,
                Profile::Cx52,
                Profile::Disconnected,
                Profile::Disconnected,
            ]
        );
    }

    #[test]
    fn a_game_setting_wins_over_the_setting_for_all_games() {
        let mut config = Config::default();
        config.options.insert(INPUT_KEYS[0].into(), "mouse".into());
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(INPUT_KEYS[0].into(), "digital".into());
        assert_eq!(sticks(&config, "game")[0].method, A5200Method::Digital);
        assert_eq!(sticks(&config, "other")[0].method, A5200Method::Mouse);
    }
}
