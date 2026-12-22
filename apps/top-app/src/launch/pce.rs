// SPDX-License-Identifier: MPL-2.0
//! Starting a PC Engine or TurboGrafx-16 `HuCard` (ADR-0033, #542).
//!
//! The console model with its region strap (`pce.model`) and the bit order of
//! the file (`pce.encoding`) are power-on identity: they apply when the game
//! starts. The display area, the GT screen and run-ahead apply at once.
//!
//! With the console on Auto, a known card's region decides, and otherwise a
//! `(USA)` or `(U)` tag in the file name picks the TurboGrafx-16 and anything
//! else the PC Engine. The name tag is a product choice: a US card usually
//! refuses to run on the Japanese console.
//!
//! The media identity for the library, cheats and patches is the SHA-1 of the
//! headerless CPU-order image. `HuCards` have no save memory of their own; the
//! saves of the CD unit and the backup cards are #563.

use std::io;

use top_content::{
    FamilyResolution, Source,
    pce::{Encoding, HuCardError, Mapper, Options as HuCardOptions},
};
use top_core::pce::{PceBase, PceRegion};
use top_host_api::{OptionCategory, OptionDef, OptionValue};
use top_runtime::{
    Clock, PCE_LCD_KEY, PCE_RUN_AHEAD_KEY, PCE_VIEWPORT_KEY, PceLaunchOptions, PceLiveOptions,
    PceViewport, PreparedPce, Runtime, RuntimeOptions, config::Config,
};
use top_ui::settings::DataFolder;

use super::{BoardSource, BoardStatus, Launch, Refusal, Staged, system_status};
use crate::{
    folders::{Folders, GameFiles},
    load_error::Problem,
};

/// The console model and region strap, a power-on choice.
pub(crate) const PCE_MODEL_KEY: &str = "pce.model";
/// The bit order of the file, asked only when it does not say.
pub(crate) const PCE_ENCODING_KEY: &str = "pce.encoding";

/// A prepared `HuCard` ready to start on the core thread.
pub(crate) struct PceStart {
    prepared: PreparedPce,
}

impl PceStart {
    /// The headerless CPU-order image the session runs, the media identity.
    pub(super) fn canonical_rom_bytes(&self) -> &[u8] {
        &self.prepared.card().rom
    }

    pub(super) fn console(&self) -> &'static str {
        console_name(self.prepared.profile().base)
    }

    pub(super) fn spawn(
        &self,
        clock: impl Clock + Send + 'static,
        options: RuntimeOptions,
    ) -> io::Result<(Runtime, top_runtime::FrameReceiver)> {
        Runtime::spawn_pce(clock, self.prepared.clone(), options)
    }
}

const fn console_name(base: PceBase) -> &'static str {
    match base {
        PceBase::PcEngine => "PC Engine",
        PceBase::TurboGrafx16 => "TurboGrafx-16",
    }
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
fn chosen_region(config: &Config, key: &str) -> Option<PceRegion> {
    match option(config, key, PCE_MODEL_KEY) {
        Some("japan") => Some(PceRegion::Japan),
        Some("us") => Some(PceRegion::UnitedStates),
        _ => None,
    }
}

/// The US tag of a catalogue file name.
fn us_name(source: &Source) -> Option<PceRegion> {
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
        enhancement: None,
    }
}

/// The rows of the PC Engine settings pages: the power-on choices, then the
/// session's live rows.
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
    ];
    rows.extend(top_runtime::pce_option_schema());
    (categories, rows)
}

/// The state slots of a `HuCard`. It has no save memory of its own (#563), so
/// the save path is named but never written.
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
pub(crate) fn launch_options(config: &Config, key: &str, source: &Source) -> PceLaunchOptions {
    PceLaunchOptions {
        card: card_options(config, key),
        region: chosen_region(config, key),
        region_hint: us_name(source),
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
    let mut options = launch_options(config, &key, &source);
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
            refusal.pce_order = Some(key);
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
    let board = board_status(&prepared, resolution);
    Ok(Staged {
        trace: crate::load_trace::Trace::start(),
        discovery: None,
        mdplus_off: None,
        mdplus: None,
        patch_title: None,
        source,
        key,
        files,
        board,
        svp_cartridge_boot: false,
        family: top_content::Family::PcEngine,
        disc_targets: Vec::new(),
        launch: Launch::Pce(Box::new(PceStart { prepared })),
        save_enabled: false,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_choices_override_the_name_and_live_rows_apply_at_once() {
        let mut config = Config::default();
        let japan = Source::file("Game (Japan).pce");
        let usa = Source::file("Game (USA).pce");
        assert_eq!(us_name(&japan), None);
        assert_eq!(us_name(&usa), Some(PceRegion::UnitedStates));
        assert_eq!(chosen_region(&config, "game"), None);
        assert_eq!(card_options(&config, "game").encoding, None);
        config.options.insert(PCE_MODEL_KEY.into(), "japan".into());
        config
            .game_options
            .entry("game".into())
            .or_default()
            .insert(PCE_ENCODING_KEY.into(), "reversed".into());
        assert_eq!(chosen_region(&config, "game"), Some(PceRegion::Japan));
        assert_eq!(
            card_options(&config, "game").encoding,
            Some(Encoding::BitReversed)
        );
        config.options.insert(PCE_LCD_KEY.into(), "on".into());
        config.options.insert(PCE_RUN_AHEAD_KEY.into(), "3".into());
        let live = live_options(&config, "game");
        assert!(live.lcd);
        assert_eq!(live.run_ahead, None);
        let (_, rows) = options();
        for row in &rows {
            let power_on = [PCE_MODEL_KEY, PCE_ENCODING_KEY].contains(&row.key.as_str());
            assert_eq!(row.takes_effect_on_load, power_on, "{}", row.key);
        }
    }
}
