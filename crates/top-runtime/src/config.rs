// SPDX-License-Identifier: MPL-2.0
//! Persistent runtime settings. Unrecognised TOML values survive edits, and
//! a save keeps the file's comments and layout around what it changes.
mod a5200;
#[cfg(test)]
mod async_tests;
mod games;
mod layout;
#[cfg(test)]
mod living_room_tests;
#[cfg(test)]
mod preserve_tests;
mod profiles;
mod region;

use crate::{
    AudioBufferTarget,
    input::{
        Binding, Layout, RowOverride, ScKeyBinding, default_a26_bindings, default_a78_bindings,
        default_bindings, default_gamecom_bindings, default_gb_bindings, default_gba_bindings,
        default_gg_bindings, default_jag_bindings, default_libretro_bindings,
        default_lynx_bindings, default_neogeo_bindings, default_nes_bindings,
        default_ngcd_bindings, default_ngp_bindings, default_odyssey2_bindings,
        default_pce_bindings, default_sms_bindings, default_snes_bindings,
    },
    io_worker::{SaveWorker, worker_gone},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io, path::PathBuf};
use top_gfx::hdr::{AutoHdrMode, HdrSettings};

const AUDIO_BUFFER_TARGET_KEY: &str = "audio_buffer_target";

/// HDR preferences use the global field names in each game's string options.
pub const AUTO_HDR: &str = "auto_hdr";
pub const HDR_PAPER_WHITE: &str = "hdr_paper_white_nits";
pub const HDR_PEAK: &str = "hdr_peak_nits";

#[must_use]
pub const fn hdr_mode_key(mode: AutoHdrMode) -> &'static str {
    match mode {
        AutoHdrMode::Off => "off",
        AutoHdrMode::Subtle => "subtle",
        AutoHdrMode::Balanced => "balanced",
        AutoHdrMode::Vivid => "vivid",
    }
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "AutoHdrMode", rename_all = "lowercase")]
enum HdrModeName {
    Off,
    Subtle,
    Balanced,
    Vivid,
}

/// Only a recognized game mode takes precedence over the global default.
#[must_use]
pub fn game_hdr_mode(options: &BTreeMap<String, String>) -> Option<AutoHdrMode> {
    use serde::de::value::{Error, StrDeserializer};
    let saved = options.get(AUTO_HDR)?;
    HdrModeName::deserialize(StrDeserializer::<Error>::new(saved)).ok()
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde skip predicate signature
fn hdr_off(mode: &AutoHdrMode) -> bool {
    *mode == AutoHdrMode::Off
}

const fn current_version() -> u64 {
    1
}

const fn default_true() -> bool {
    true
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde skip predicate signature
const fn is_true(value: &bool) -> bool {
    *value
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde skip predicate signature
const fn is_zero(value: &u16) -> bool {
    *value == 0
}

/// Persistent `RetroAchievements` settings stored under `[retroachievements]`.
///
/// Only `username` and the session API `token` are stored (ADR-0022 §3.2).
/// Plaintext passwords are never persisted in config.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub struct RetroAchievementsConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub hardcore: bool,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub unofficial: bool,
    #[serde(default)]
    pub encore: bool,
    #[serde(default)]
    pub spectator: bool,
    #[serde(default = "default_true")]
    pub notifications: bool,
    #[serde(default = "default_true")]
    pub challenge_indicators: bool,
    #[serde(default = "default_true")]
    pub progress_indicators: bool,
    #[serde(default = "default_true")]
    pub leaderboard_trackers: bool,
    #[serde(default = "default_true")]
    pub rich_presence: bool,
    #[serde(flatten)]
    pub extra: toml::Table,
}

impl Default for RetroAchievementsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            hardcore: true,
            username: String::new(),
            token: String::new(),
            unofficial: false,
            encore: false,
            spectator: false,
            notifications: true,
            challenge_indicators: true,
            progress_indicators: true,
            leaderboard_trackers: true,
            rich_presence: true,
            extra: toml::Table::new(),
        }
    }
}

impl std::fmt::Debug for RetroAchievementsConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let token = if self.token.is_empty() {
            ""
        } else {
            "[REDACTED]"
        };
        f.debug_struct("RetroAchievementsConfig")
            .field("enabled", &self.enabled)
            .field("hardcore", &self.hardcore)
            .field("username", &self.username)
            .field("token", &token)
            .field("unofficial", &self.unofficial)
            .field("encore", &self.encore)
            .field("spectator", &self.spectator)
            .field("notifications", &self.notifications)
            .field("challenge_indicators", &self.challenge_indicators)
            .field("progress_indicators", &self.progress_indicators)
            .field("leaderboard_trackers", &self.leaderboard_trackers)
            .field("rich_presence", &self.rich_presence)
            .field("extra", &self.extra)
            .finish()
    }
}

/// Core discovery, routing and option overrides for hosted libretro cores.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct LibretroConfig {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cores_dirs: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extension_cores: BTreeMap<String, PathBuf>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_cores: BTreeMap<String, PathBuf>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub core_options: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(flatten)]
    pub extra: toml::Table,
}

impl LibretroConfig {
    #[must_use]
    pub fn is_default(&self) -> bool {
        self.cores_dirs.is_empty()
            && self.extension_cores.is_empty()
            && self.game_cores.is_empty()
            && self.core_options.is_empty()
            && self.extra.is_empty()
    }
}

#[allow(clippy::struct_excessive_bools)] // Independent user preferences.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Config {
    #[serde(default = "current_version")]
    pub version: u64,
    #[serde(
        default,
        skip_serializing_if = "crate::launch::a7800::HscChoice::is_default"
    )]
    pub a7800_hsc: crate::launch::a7800::HscChoice,
    #[serde(default, skip_serializing_if = "crate::MasterVolume::is_default")]
    pub master_volume: crate::MasterVolume,
    #[serde(default, skip_serializing_if = "AudioBufferTarget::is_default")]
    pub audio_buffer_target: AudioBufferTarget,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub save_diagnostic_logs: bool,
    /// Keep streaming media in host memory from the next game launch.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub preload_game_in_ram: bool,
    /// SDL audio driver by its SDL name, such as "pulseaudio", or empty for
    /// SDL's automatic choice. Only the desktop host reads it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub audio_driver: String,
    /// Output device by the name SDL reports, or empty for the system
    /// default. A missing device falls back to the default for the session.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub audio_device: String,
    /// Requested output buffer length in milliseconds, or 0 for SDL's
    /// automatic size.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub audio_latency_ms: u16,
    /// Lock the picture to the display's refresh when the presenter can.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub vsync: bool,
    /// Desktop presentation only. Leave display measurements out of the file.
    #[serde(default, with = "HdrModeName", skip_serializing_if = "hdr_off")]
    pub auto_hdr: AutoHdrMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hdr_paper_white_nits: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hdr_peak_nits: Option<u16>,
    /// The preset file the shader choice `custom` draws with. Only the
    /// desktop host reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shader_file: Option<PathBuf>,
    /// Interface language: a BCP 47 tag such as "pt-BR", or empty for Auto
    /// (follow the system). Only the desktop host reads it; the runtime
    /// stores the text and never interprets it (ADR-0023).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
    /// Open the living room instead of the desktop at start (UX-D5,
    /// ADR-0024 §10). Only the desktop host reads it. Omitted while off,
    /// so configs written before it stay byte-identical.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub start_in_living_room: bool,
    /// Play the living room's generated navigation sounds (UX-D5). Off by
    /// default and omitted while off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub living_room_sounds: bool,
    #[serde(default = "default_bindings")]
    pub bindings: Vec<Binding>,
    #[serde(default = "default_sms_bindings")]
    pub sms_bindings: Vec<Binding>,
    #[serde(default = "default_gg_bindings")]
    pub gg_bindings: Vec<Binding>,
    #[serde(default = "default_ngcd_bindings")]
    pub ngcd_bindings: Vec<Binding>,
    #[serde(default = "default_a26_bindings")]
    pub a26_bindings: Vec<Binding>,
    #[serde(default = "default_jag_bindings")]
    pub jag_bindings: Vec<Binding>,
    #[serde(default = "default_odyssey2_bindings")]
    pub odyssey2_bindings: Vec<Binding>,
    #[serde(default = "default_ngp_bindings")]
    pub ngp_bindings: Vec<Binding>,
    #[serde(default = "default_neogeo_bindings")]
    pub neogeo_bindings: Vec<Binding>,
    #[serde(default = "default_gb_bindings")]
    pub gb_bindings: Vec<Binding>,
    #[serde(default = "default_gba_bindings")]
    pub gba_bindings: Vec<Binding>,
    #[serde(default = "default_gamecom_bindings")]
    pub gamecom_bindings: Vec<Binding>,
    #[serde(default = "default_lynx_bindings")]
    pub lynx_bindings: Vec<Binding>,
    #[serde(default = "default_snes_bindings")]
    pub snes_bindings: Vec<Binding>,
    #[serde(default = "default_libretro_bindings")]
    pub libretro_bindings: Vec<Binding>,
    #[serde(default = "default_nes_bindings")]
    pub nes_bindings: Vec<Binding>,
    #[serde(default = "default_pce_bindings")]
    pub pce_bindings: Vec<Binding>,
    #[serde(default = "default_a78_bindings")]
    pub a78_bindings: Vec<Binding>,
    /// The PC-FX pad's own rows, over its two ports.
    #[serde(default = "default_snes_bindings")]
    pub pcfx_bindings: Vec<Binding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sc_key_bindings: Vec<ScKeyBinding>,
    #[serde(default)]
    pub content_paths: Vec<PathBuf>,
    /// Optional ADR-0077 files. Keep reviewed evidence and player overrides
    /// separate. A missing file contributes no facts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewed_content_facts: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_content_facts: Option<PathBuf>,
    /// Global BIOS folder and per-slot paths. Keep future keys and values.
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    pub bios: toml::Table,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, String>,
    /// Permanent system keys, independent of the selected game or profile.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub do_not_ask_profile_downgrade: BTreeMap<String, bool>,
    /// Keys identify content, including its patch stack if applicable.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_options: BTreeMap<String, BTreeMap<String, String>>,
    /// Each game's cartridge board by content key, when not "Auto" (Q94).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_boards: BTreeMap<String, String>,
    /// Each game's binding rows that differ from `bindings` (Q95).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_sms_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_gg_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_ngcd_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_a26_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_jag_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_odyssey2_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_ngp_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_neogeo_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_gb_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_gba_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_gamecom_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_lynx_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_snes_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_libretro_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_nes_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_pce_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_a78_bindings: BTreeMap<String, Vec<RowOverride>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub game_pcfx_bindings: BTreeMap<String, Vec<RowOverride>>,
    /// Hotkeys that differ from the shell's defaults, or that must be
    /// stored for a reload to give the session's table: action id to a
    /// shortcut such as "Space" or "Ctrl+F5", or "" for none (Q96).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub hotkeys: BTreeMap<String, String>,
    /// Desktop presentation preferences. Preserve values unknown to this shell.
    #[serde(default, skip_serializing_if = "toml::Table::is_empty")]
    pub library_view: toml::Table,
    /// `RetroAchievements` settings (token-only; never stores a password).
    #[serde(default)]
    pub retroachievements: RetroAchievementsConfig,
    #[serde(default, skip_serializing_if = "LibretroConfig::is_default")]
    pub libretro: LibretroConfig,
    #[serde(flatten)]
    pub extra: toml::Table,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: current_version(),
            a7800_hsc: crate::launch::a7800::HscChoice::default(),
            master_volume: crate::MasterVolume::default(),
            audio_buffer_target: AudioBufferTarget::default(),
            save_diagnostic_logs: false,
            preload_game_in_ram: false,
            audio_driver: String::new(),
            audio_device: String::new(),
            audio_latency_ms: 0,
            vsync: true,
            auto_hdr: AutoHdrMode::Off,
            hdr_paper_white_nits: None,
            hdr_peak_nits: None,
            shader_file: None,
            language: String::new(),
            start_in_living_room: false,
            living_room_sounds: false,
            bindings: default_bindings(),
            sms_bindings: default_sms_bindings(),
            ngcd_bindings: default_ngcd_bindings(),
            a26_bindings: default_a26_bindings(),
            jag_bindings: default_jag_bindings(),
            odyssey2_bindings: default_odyssey2_bindings(),
            ngp_bindings: default_ngp_bindings(),
            neogeo_bindings: default_neogeo_bindings(),
            gb_bindings: default_gb_bindings(),
            gba_bindings: default_gba_bindings(),
            gamecom_bindings: default_gamecom_bindings(),
            lynx_bindings: default_lynx_bindings(),
            snes_bindings: default_snes_bindings(),
            libretro_bindings: default_libretro_bindings(),
            nes_bindings: default_nes_bindings(),
            pce_bindings: default_pce_bindings(),
            a78_bindings: default_a78_bindings(),
            pcfx_bindings: default_snes_bindings(),
            gg_bindings: default_gg_bindings(),
            sc_key_bindings: Vec::new(),
            content_paths: Vec::new(),
            reviewed_content_facts: None,
            user_content_facts: None,
            bios: toml::Table::new(),
            options: BTreeMap::new(),
            game_options: BTreeMap::new(),
            do_not_ask_profile_downgrade: BTreeMap::new(),
            game_boards: BTreeMap::new(),
            game_bindings: BTreeMap::new(),
            game_sms_bindings: BTreeMap::new(),
            game_ngcd_bindings: BTreeMap::new(),
            game_a26_bindings: BTreeMap::new(),
            game_jag_bindings: BTreeMap::new(),
            game_odyssey2_bindings: BTreeMap::new(),
            game_ngp_bindings: BTreeMap::new(),
            game_neogeo_bindings: BTreeMap::new(),
            game_gb_bindings: BTreeMap::new(),
            game_gba_bindings: BTreeMap::new(),
            game_gamecom_bindings: BTreeMap::new(),
            game_lynx_bindings: BTreeMap::new(),
            game_snes_bindings: BTreeMap::new(),
            game_libretro_bindings: BTreeMap::new(),
            game_nes_bindings: BTreeMap::new(),
            game_pce_bindings: BTreeMap::new(),
            game_a78_bindings: BTreeMap::new(),
            game_pcfx_bindings: BTreeMap::new(),
            game_gg_bindings: BTreeMap::new(),
            hotkeys: BTreeMap::new(),
            library_view: toml::Table::new(),
            retroachievements: RetroAchievementsConfig::default(),
            libretro: LibretroConfig::default(),
            extra: toml::Table::new(),
        }
    }
}

static EMPTY_GAME_BINDINGS: BTreeMap<String, Vec<RowOverride>> = BTreeMap::new();

impl Config {
    /// The main window resolves these preferences against its current display.
    #[must_use]
    pub const fn hdr_settings(&self) -> HdrSettings {
        HdrSettings {
            mode: self.auto_hdr,
            paper_white_nits: self.hdr_paper_white_nits,
            peak_nits: self.hdr_peak_nits,
        }
    }

    /// Resolve each preference independently. An explicit "auto" clears a
    /// global calibration for this game. Missing or unknown values inherit.
    #[must_use]
    pub fn hdr_settings_for(&self, game: Option<&str>) -> HdrSettings {
        let Some(options) = game.and_then(|key| self.game_options.get(key)) else {
            return self.hdr_settings();
        };
        let level = |key: &str, global| match options.get(key).map(String::as_str) {
            Some("auto") => None,
            Some(saved) => saved
                .parse::<u16>()
                .ok()
                .filter(|n| (1..=10_000).contains(n))
                .or(global),
            None => global,
        };
        HdrSettings {
            mode: game_hdr_mode(options).unwrap_or(self.auto_hdr),
            paper_white_nits: level(HDR_PAPER_WHITE, self.hdr_paper_white_nits),
            peak_nits: level(HDR_PEAK, self.hdr_peak_nits),
        }
    }

    /// Start one shared budget for all streaming media of this game.
    #[must_use]
    pub fn game_preload(&self) -> Option<top_content::GamePreload> {
        self.preload_game_in_ram
            .then(top_content::GamePreload::default)
    }

    #[must_use]
    pub fn bindings(&self, layout: Layout) -> &[Binding] {
        match layout {
            Layout::MegaDrive => &self.bindings,
            Layout::MasterSystem => &self.sms_bindings,
            Layout::GameGear => &self.gg_bindings,
            Layout::NeoGeoCd => &self.ngcd_bindings,
            Layout::Atari2600 => &self.a26_bindings,
            Layout::Jaguar => &self.jag_bindings,
            Layout::Odyssey2 => &self.odyssey2_bindings,
            Layout::NeoGeoPocket => &self.ngp_bindings,
            Layout::NeoGeo => &self.neogeo_bindings,
            Layout::GameBoy => &self.gb_bindings,
            Layout::GameBoyAdvance => &self.gba_bindings,
            Layout::Gamecom => &self.gamecom_bindings,
            Layout::Lynx => &self.lynx_bindings,
            Layout::Snes => &self.snes_bindings,
            Layout::Libretro => &self.libretro_bindings,
            Layout::Nes => &self.nes_bindings,
            Layout::PcEngine => &self.pce_bindings,
            Layout::Atari7800 => &self.a78_bindings,
            Layout::PcFx => &self.pcfx_bindings,
            Layout::Declared => &[],
        }
    }

    pub fn bindings_mut(&mut self, layout: Layout) -> Option<&mut Vec<Binding>> {
        Some(match layout {
            Layout::MegaDrive => &mut self.bindings,
            Layout::MasterSystem => &mut self.sms_bindings,
            Layout::GameGear => &mut self.gg_bindings,
            Layout::NeoGeoCd => &mut self.ngcd_bindings,
            Layout::Atari2600 => &mut self.a26_bindings,
            Layout::Jaguar => &mut self.jag_bindings,
            Layout::Odyssey2 => &mut self.odyssey2_bindings,
            Layout::NeoGeoPocket => &mut self.ngp_bindings,
            Layout::NeoGeo => &mut self.neogeo_bindings,
            Layout::GameBoy => &mut self.gb_bindings,
            Layout::GameBoyAdvance => &mut self.gba_bindings,
            Layout::Gamecom => &mut self.gamecom_bindings,
            Layout::Lynx => &mut self.lynx_bindings,
            Layout::Snes => &mut self.snes_bindings,
            Layout::Libretro => &mut self.libretro_bindings,
            Layout::Nes => &mut self.nes_bindings,
            Layout::PcEngine => &mut self.pce_bindings,
            Layout::Atari7800 => &mut self.a78_bindings,
            Layout::PcFx => &mut self.pcfx_bindings,
            Layout::Declared => return None,
        })
    }

    #[must_use]
    pub fn game_bindings(&self, layout: Layout) -> &BTreeMap<String, Vec<RowOverride>> {
        match layout {
            Layout::MegaDrive => &self.game_bindings,
            Layout::MasterSystem => &self.game_sms_bindings,
            Layout::GameGear => &self.game_gg_bindings,
            Layout::NeoGeoCd => &self.game_ngcd_bindings,
            Layout::Atari2600 => &self.game_a26_bindings,
            Layout::Jaguar => &self.game_jag_bindings,
            Layout::Odyssey2 => &self.game_odyssey2_bindings,
            Layout::NeoGeoPocket => &self.game_ngp_bindings,
            Layout::NeoGeo => &self.game_neogeo_bindings,
            Layout::GameBoy => &self.game_gb_bindings,
            Layout::GameBoyAdvance => &self.game_gba_bindings,
            Layout::Gamecom => &self.game_gamecom_bindings,
            Layout::Lynx => &self.game_lynx_bindings,
            Layout::Snes => &self.game_snes_bindings,
            Layout::Libretro => &self.game_libretro_bindings,
            Layout::Nes => &self.game_nes_bindings,
            Layout::PcEngine => &self.game_pce_bindings,
            Layout::Atari7800 => &self.game_a78_bindings,
            Layout::PcFx => &self.game_pcfx_bindings,
            Layout::Declared => &EMPTY_GAME_BINDINGS,
        }
    }

    pub fn game_bindings_mut(
        &mut self,
        layout: Layout,
    ) -> Option<&mut BTreeMap<String, Vec<RowOverride>>> {
        Some(match layout {
            Layout::MegaDrive => &mut self.game_bindings,
            Layout::MasterSystem => &mut self.game_sms_bindings,
            Layout::GameGear => &mut self.game_gg_bindings,
            Layout::NeoGeoCd => &mut self.game_ngcd_bindings,
            Layout::Atari2600 => &mut self.game_a26_bindings,
            Layout::Jaguar => &mut self.game_jag_bindings,
            Layout::Odyssey2 => &mut self.game_odyssey2_bindings,
            Layout::NeoGeoPocket => &mut self.game_ngp_bindings,
            Layout::NeoGeo => &mut self.game_neogeo_bindings,
            Layout::GameBoy => &mut self.game_gb_bindings,
            Layout::GameBoyAdvance => &mut self.game_gba_bindings,
            Layout::Gamecom => &mut self.game_gamecom_bindings,
            Layout::Lynx => &mut self.game_lynx_bindings,
            Layout::Snes => &mut self.game_snes_bindings,
            Layout::Libretro => &mut self.game_libretro_bindings,
            Layout::Nes => &mut self.game_nes_bindings,
            Layout::PcEngine => &mut self.game_pce_bindings,
            Layout::Atari7800 => &mut self.game_a78_bindings,
            Layout::PcFx => &mut self.game_pcfx_bindings,
            Layout::Declared => return None,
        })
    }

    /// Add a library folder unless it is already listed, exactly as given.
    /// Returns whether the list changed.
    pub fn add_content_path(&mut self, path: PathBuf) -> bool {
        if self.content_paths.contains(&path) {
            return false;
        }
        self.content_paths.push(path);
        true
    }

    /// Remove a library folder. Returns whether it was listed.
    pub fn remove_content_path(&mut self, path: &std::path::Path) -> bool {
        let before = self.content_paths.len();
        self.content_paths.retain(|listed| listed != path);
        self.content_paths.len() != before
    }
}

/// One config file and its serial atomic I/O worker. Open on the host side.
pub struct ConfigFile {
    worker: Option<SaveWorker>,
    games: Option<games::GameDocuments>,
    split_needed: bool,
    pub settings: Config,
    /// Load diagnostics for the shell to report.
    warnings: Vec<ConfigWarning>,
    unknown_bindings: Vec<(Layout, usize, toml::Value)>,
    /// A game's override rows this build cannot read: game, index, row.
    unknown_game_bindings: Vec<(Layout, String, usize, toml::Value)>,
    /// An explicit default or invalid audio target, and non-string values
    /// in `options`, `game_options`, `hotkeys` and `game_boards`.
    unknown_values: Vec<Kept>,
    /// Library folders this build cannot read: index and value.
    unknown_paths: Vec<(usize, toml::Value)>,
    /// The file as last read or written, with its comments and layout.
    document: toml_edit::DocumentMut,
    /// The settings that file holds, once there is a file. A save with
    /// nothing changed since writes nothing.
    saved: Option<Config>,
    pending: Option<PendingSave>,
}

/// Metadata is committed only when the worker reports durable success. New
/// edits stay in `settings` while this older snapshot is in flight.
struct PendingSave {
    document: toml_edit::DocumentMut,
    settings: Config,
    games: Option<games::GameDocuments>,
    superseded: Vec<usize>,
}

/// A value kept outside typed settings for the next save until its key is set.
/// The table's path is relative to the top of the file.
#[derive(Debug)]
struct Kept {
    table: Vec<String>,
    key: String,
    value: toml::Value,
}

#[derive(Debug)]
pub enum ConfigWarning {
    NewerVersion(u64),
    UnsupportedProfile {
        key: String,
        value: String,
    },
    /// The host audio target was invalid and the default is in use.
    AudioBufferTarget,
    /// An unknown mode or invalid brightness was kept for a future version.
    Hdr(String),
    /// A one-based row number and the reason it could not be used.
    Binding {
        row: usize,
        reason: toml::de::Error,
    },
    /// A game's binding override row that could not be used.
    GameBinding {
        game: String,
        row: usize,
        reason: toml::de::Error,
    },
    /// An option value that is not a string. `game` is `None` for a global one.
    Setting {
        game: Option<String>,
        key: String,
    },
    /// A hotkey whose value is not a string, by action id.
    Hotkey {
        action: String,
    },
    /// A game's cartridge board that is not a string.
    Board {
        game: String,
    },
    /// A library folder that is not a string, by one-based position.
    ContentPath {
        row: usize,
    },
}

impl std::fmt::Display for ConfigWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedProfile { key, value } => write!(
                f,
                "Unsupported execution profile {value:?} for {key}. Kept the preference and will use Exact."
            ),
            Self::NewerVersion(version) => write!(
                f,
                "Config version {version} is newer than supported version {}.",
                current_version()
            ),
            Self::AudioBufferTarget => f.write_str(
                "The audio buffer target must be \"60\", \"40\" or \"30\". Using 60 ms.",
            ),
            Self::Hdr(key) => write!(f, "Using the default for {key}. The stored value was kept."),
            Self::Binding { row, reason } => {
                write!(f, "Binding {row} was kept but could not be used: {reason}")
            }
            Self::GameBinding { game, row, reason } => write!(
                f,
                "Binding {row} for {game} was kept but could not be used: {reason}"
            ),
            Self::Setting { game: None, key } => {
                write!(
                    f,
                    "Setting {key} was kept but could not be used: not a string."
                )
            }
            Self::Setting {
                game: Some(game),
                key,
            } => write!(
                f,
                "Setting {key} for {game} was kept but could not be used: not a string."
            ),
            Self::Hotkey { action } => write!(
                f,
                "Hotkey {action} was kept but could not be used: not a string."
            ),
            Self::Board { game } => write!(
                f,
                "The cartridge board for {game} was kept but could not be used: not a string."
            ),
            Self::ContentPath { row } => write!(
                f,
                "Library folder {row} was kept but could not be used: not a string."
            ),
        }
    }
}

impl ConfigFile {
    #[must_use]
    pub fn warnings(&self) -> &[ConfigWarning] {
        &self.warnings
    }

    /// Load the file, using defaults for a missing file.
    /// # Errors
    /// Reports read errors, invalid UTF-8, TOML and invalid known settings.
    pub fn open(path: PathBuf) -> io::Result<Self> {
        Self::open_inner(path, None)
    }

    /// Open desktop preferences, including overrides in the sibling Games folder.
    ///
    /// # Errors
    /// Reports file access and parsing errors for either configuration layer.
    pub fn open_desktop(path: PathBuf) -> io::Result<Self> {
        let directory = path.with_file_name("Games");
        Self::open_inner(path, Some(directory))
    }

    fn open_inner(path: PathBuf, games_dir: Option<PathBuf>) -> io::Result<Self> {
        let (worker, bytes) = SaveWorker::start(path)?;
        let mut file = Self {
            worker: Some(worker),
            games: None,
            split_needed: false,
            settings: Config::default(),
            warnings: Vec::new(),
            unknown_bindings: Vec::new(),
            unknown_game_bindings: Vec::new(),
            unknown_values: Vec::new(),
            unknown_paths: Vec::new(),
            document: toml_edit::DocumentMut::new(),
            saved: None,
            pending: None,
        };
        if bytes.is_some() || games_dir.is_some() {
            let source =
                std::str::from_utf8(bytes.as_deref().unwrap_or_default()).map_err(invalid)?;
            file.document = source.parse().map_err(|error: toml_edit::TomlError| {
                unreadable(source, error.span(), error.message())
            })?;
            if let Some(directory) = games_dir {
                let (games, split) = games::GameDocuments::load(directory, &mut file.document)?;
                file.games = Some(games);
                file.split_needed = split;
            }
            let source = file.document.to_string();
            let mut fields: toml::Table = toml::from_str(&source)
                .map_err(|error| unreadable(&source, error.span(), error.message()))?;
            file.unknown_values = set_aside_values(&mut fields, &mut file.warnings);
            file.unknown_paths = set_aside_paths(&mut fields, &mut file.warnings);
            let mut layers = Vec::new();
            for &layout in Layout::ALL {
                let Some((global, per_game)) = layout.config_keys() else {
                    continue;
                };
                let bindings = match fields.get_mut(global) {
                    Some(toml::Value::Array(rows)) => Some(std::mem::take(rows)),
                    _ => None,
                };
                let game_bindings = match fields.get_mut(per_game) {
                    Some(toml::Value::Table(games)) => std::mem::take(games),
                    _ => toml::Table::new(),
                };
                layers.push((layout, bindings, game_bindings));
            }
            let written = fields.clone();
            file.settings = fields.try_into().map_err(invalid)?;
            restore_untyped(&mut file.settings, &written);
            if file.settings.version > current_version() {
                file.warnings
                    .push(ConfigWarning::NewerVersion(file.settings.version));
            }
            for (layout, bindings, game_bindings) in layers {
                file.read_bindings(layout, bindings, game_bindings)?;
            }
            region::migrate(&mut file.settings);
            profiles::warn(&file.settings, &mut file.warnings);
            if bytes.is_some() {
                file.saved = Some(file.settings.clone());
            }
            // After `saved`: the file does not have these rows yet, so the
            // next save writes them where the old ones were.
            a5200::migrate(&mut file.settings);
        }
        Ok(file)
    }

    fn read_bindings(
        &mut self,
        layout: Layout,
        bindings: Option<Vec<toml::Value>>,
        games: toml::Table,
    ) -> io::Result<()> {
        let Some((_, key)) = layout.config_keys() else {
            return Ok(());
        };
        for (game, rows) in games {
            let toml::Value::Array(rows) = rows else {
                return Err(invalid(io::Error::other(format!(
                    "{key}.{game} is not a list"
                ))));
            };
            let mut kept = Vec::new();
            for (index, row) in rows.into_iter().enumerate() {
                match row.clone().try_into::<RowOverride>() {
                    Ok(mut read) => {
                        restore(&mut read.extra, row.as_table());
                        kept.push(read);
                    }
                    Err(reason) => {
                        self.warnings.push(ConfigWarning::GameBinding {
                            game: game.clone(),
                            row: index + 1,
                            reason,
                        });
                        self.unknown_game_bindings
                            .push((layout, game.clone(), index, row));
                    }
                }
            }
            if let Some(table) = self.settings.game_bindings_mut(layout) {
                table.insert(game, kept);
            }
        }
        if let Some(bindings) = bindings {
            for (index, row) in bindings.into_iter().enumerate() {
                match row.clone().try_into::<Binding>() {
                    Ok(mut read) => {
                        restore(&mut read.extra, row.as_table());
                        if let Some(table) = self.settings.bindings_mut(layout) {
                            table.push(read);
                        }
                    }
                    Err(reason) => {
                        self.warnings.push(ConfigWarning::Binding {
                            row: index + 1,
                            reason,
                        });
                        self.unknown_bindings.push((layout, index, row));
                    }
                }
            }
        }
        Ok(())
    }

    /// Associate a desktop game's preferences with its reserved filename.
    /// Existing preferences follow the association if the ROM was unidentified.
    ///
    /// # Errors
    /// Reports an invalid filename, a collision or a filesystem error.
    pub fn name_game(&mut self, key: &str, name: &str) -> io::Result<()> {
        self.wait_save()?;
        if let Some(games) = &mut self.games {
            games.name(key, name)?;
        }
        Ok(())
    }

    /// Wait for the worker to commit these settings to disk. Settings
    /// unchanged since the last load or save leave the file untouched.
    /// Otherwise each item whose value is unchanged keeps its text,
    /// comments and place in the file.
    /// # Errors
    /// Returns encoding errors and the outcome of the atomic replacement.
    pub fn save(&mut self) -> io::Result<()> {
        self.save_inner(false)
    }

    /// Save an edit while leaving unchanged, implicit defaults absent.
    ///
    /// # Errors
    /// Returns encoding errors and the outcome of the atomic replacement.
    pub fn save_preserving_defaults(&mut self) -> io::Result<()> {
        self.save_inner(true)
    }

    fn save_inner(&mut self, preserve_defaults: bool) -> io::Result<()> {
        self.wait_save()?;
        self.queue_save(preserve_defaults)?;
        self.wait_save()
    }

    /// Queue a complete snapshot without waiting for any file writes or fsyncs.
    /// At most one save is in flight; returns whether a snapshot was queued.
    /// # Errors
    /// Reports encoding errors or a disconnected worker.
    pub fn save_async(&mut self) -> io::Result<bool> {
        if self.pending.is_some() {
            return Ok(false);
        }
        self.queue_save(false)
    }

    /// Poll an asynchronous save; true means idle/completed, false means busy.
    /// # Errors
    /// Reports the worker's write failure without accepting its saved snapshot.
    pub fn poll_save(&mut self) -> io::Result<bool> {
        if self.pending.is_none() {
            return Ok(true);
        }
        match self
            .worker
            .as_ref()
            .ok_or_else(|| worker_gone(()))?
            .replies
            .try_recv()
        {
            Ok((_, result)) => {
                self.complete_save(result)?;
                Ok(true)
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => Ok(false),
            Err(error) => {
                self.pending = None;
                Err(worker_gone(error))
            }
        }
    }

    fn wait_save(&mut self) -> io::Result<()> {
        if self.pending.is_some() {
            let result = self
                .worker
                .as_ref()
                .ok_or_else(|| worker_gone(()))?
                .replies
                .recv()
                .map_err(worker_gone)?
                .1;
            self.complete_save(result)?;
        }
        Ok(())
    }

    fn complete_save(&mut self, result: io::Result<()>) -> io::Result<()> {
        let pending = self.pending.take().expect("save in flight");
        result?;
        self.split_needed = false;
        self.document = pending.document;
        self.saved = Some(pending.settings);
        self.games = pending.games;
        for at in pending.superseded.into_iter().rev() {
            self.unknown_values.remove(at);
        }
        Ok(())
    }

    /// Whether the file already holds these settings. NaN never equals
    /// itself, so settings that compare unequal are compared as written.
    fn unchanged(&self) -> io::Result<bool> {
        let Some(saved) = &self.saved else {
            return Ok(false);
        };
        Ok(*saved == self.settings
            || toml::to_string(saved).map_err(invalid)?
                == toml::to_string(&self.settings).map_err(invalid)?)
    }

    fn queue_save(&mut self, preserve_defaults: bool) -> io::Result<bool> {
        let worker = self.worker.as_ref().ok_or_else(|| worker_gone(()))?;
        if !self.split_needed && self.unchanged()? {
            return Ok(false);
        }
        let mut fields = encode(&self.settings)?;
        // A file without a system's binding rows inherits its defaults, and
        // an unrelated edit does not write them.
        for &layout in Layout::ALL {
            let Some((key, _)) = layout.config_keys() else {
                continue;
            };
            if !self.document.contains_key(key)
                && self.settings.bindings(layout) == layout.defaults()
            {
                fields.remove(key);
            }
        }
        // Older configs inherit default RetroAchievements settings without
        // writing a new section during an unrelated edit.
        if !self.document.contains_key("retroachievements")
            && self.settings.retroachievements == RetroAchievementsConfig::default()
        {
            fields.remove("retroachievements");
        }
        // An omitted entry already inherits its default. Keep it omitted
        // when an edit elsewhere leaves that inherited value alone.
        if preserve_defaults && let Some(saved) = &self.saved {
            let previous = encode(saved)?;
            fields.retain(|key, value| {
                self.document.contains_key(key) || previous.get(key) != Some(value)
            });
        }
        for (layout, index, row) in &self.unknown_bindings {
            let Some((key, _)) = layout.config_keys() else {
                continue;
            };
            if let Some(toml::Value::Array(bindings)) = fields.get_mut(key) {
                bindings.insert((*index).min(bindings.len()), row.clone());
            }
        }
        for (layout, game, index, row) in &self.unknown_game_bindings {
            let Some((_, key)) = layout.config_keys() else {
                continue;
            };
            let games = fields
                .entry(key)
                .or_insert_with(|| toml::Table::new().into());
            if let Some(toml::Value::Array(rows)) = games.as_table_mut().map(|games| {
                games
                    .entry(game)
                    .or_insert_with(|| toml::Value::Array(Vec::new()))
            }) {
                rows.insert((*index).min(rows.len()), row.clone());
            }
        }
        if !self.unknown_paths.is_empty()
            && let toml::Value::Array(paths) = fields
                .entry("content_paths")
                .or_insert_with(|| toml::Value::Array(Vec::new()))
        {
            for (index, path) in &self.unknown_paths {
                paths.insert((*index).min(paths.len()), path.clone());
            }
        }
        // Kept values whose key has been set since: the setting replaced
        // them, and they go once it is written, so a later removal of
        // that key does not bring them back.
        let mut superseded = Vec::new();
        for (at, kept) in self.unknown_values.iter().enumerate() {
            let table = kept.table.iter().try_fold(&mut fields, |table, name| {
                table
                    .entry(name)
                    .or_insert_with(|| toml::Table::new().into())
                    .as_table_mut()
            });
            if let Some(table) = table {
                match table.entry(&kept.key) {
                    toml::map::Entry::Occupied(_) => superseded.push(at),
                    toml::map::Entry::Vacant(slot) => {
                        slot.insert(kept.value.clone());
                    }
                }
            }
        }
        let fresh = toml::to_string(&fields)
            .map_err(invalid)?
            .parse()
            .map_err(invalid)?;
        let document = layout::merge(&self.document, &fresh);
        let mut global = document.clone();
        let mut games = self.games.clone();
        let extra = games
            .as_mut()
            .map_or_else(Vec::new, |games| games.prepare(&mut global));
        worker.write_files((0, global.to_string().into_bytes()), extra)?;
        self.pending = Some(PendingSave {
            document,
            settings: self.settings.clone(),
            games,
            superseded,
        });
        Ok(true)
    }
}

/// The settings as TOML values. This goes through text because
/// `Table::try_from` turns a date into a table under a private key.
fn encode(settings: &Config) -> io::Result<toml::Table> {
    toml::from_str(&toml::to_string(settings).map_err(invalid)?).map_err(invalid)
}

/// Put back the values of the untyped tables as the file has them.
/// Deserializing from a `toml::Table` hands their dates over as strings.
fn restore_untyped(settings: &mut Config, written: &toml::Table) {
    let table = |key: &str| written.get(key).and_then(toml::Value::as_table);
    restore(&mut settings.extra, Some(written));
    restore(&mut settings.bios, table("bios"));
    restore(&mut settings.library_view, table("library_view"));
    restore(
        &mut settings.retroachievements.extra,
        table("retroachievements"),
    );
    restore(&mut settings.libretro.extra, table("libretro"));
}

/// Give each entry of `read` its value in `written`, the table it came from.
fn restore(read: &mut toml::Table, written: Option<&toml::Table>) {
    let Some(written) = written else { return };
    for (key, value) in read.iter_mut() {
        if let Some(original) = written.get(key) {
            value.clone_from(original);
        }
    }
}

/// Preserve unrecognised values and explicit audio defaults on unrelated saves.
fn set_aside_values(fields: &mut toml::Table, warnings: &mut Vec<ConfigWarning>) -> Vec<Kept> {
    let mut kept = Vec::new();
    for key in [AUTO_HDR, HDR_PAPER_WHITE, HDR_PEAK] {
        let Some(value) = fields.get(key) else {
            continue;
        };
        let valid = if key == AUTO_HDR {
            HdrModeName::deserialize(value.clone()).is_ok()
        } else {
            value
                .as_integer()
                .is_some_and(|n| (1..=10_000).contains(&n))
        };
        if !valid && let Some(value) = fields.remove(key) {
            warnings.push(ConfigWarning::Hdr(key.to_owned()));
            kept.push(Kept {
                table: Vec::new(),
                key: key.to_owned(),
                value,
            });
        }
    }
    let key = AUDIO_BUFFER_TARGET_KEY;
    let target = fields
        .get(key)
        .and_then(toml::Value::as_str)
        .and_then(AudioBufferTarget::from_key);
    if target.is_none_or(|target| target.is_default())
        && let Some(value) = fields.remove(key)
    {
        if target.is_none() {
            warnings.push(ConfigWarning::AudioBufferTarget);
        }
        kept.push(Kept {
            table: Vec::new(),
            key: key.to_owned(),
            value,
        });
    }
    let mut take =
        |table: &mut toml::Table, path: &[&str], warn: &dyn Fn(String) -> ConfigWarning| {
            let keys: Vec<String> = table
                .iter()
                .filter(|(_, value)| !value.is_str())
                .map(|(key, _)| key.clone())
                .collect();
            for key in keys {
                if let Some(value) = table.remove(&key) {
                    warnings.push(warn(key.clone()));
                    kept.push(Kept {
                        table: path.iter().map(|&name| name.to_owned()).collect(),
                        key,
                        value,
                    });
                }
            }
        };
    if let Some(toml::Value::Table(options)) = fields.get_mut("options") {
        take(options, &["options"], &|key| ConfigWarning::Setting {
            game: None,
            key,
        });
    }
    if let Some(toml::Value::Table(games)) = fields.get_mut("game_options") {
        for (game, options) in games.iter_mut() {
            if let toml::Value::Table(options) = options {
                take(options, &["game_options", game], &|key| {
                    ConfigWarning::Setting {
                        game: Some(game.clone()),
                        key,
                    }
                });
            }
        }
    }
    if let Some(toml::Value::Table(hotkeys)) = fields.get_mut("hotkeys") {
        take(hotkeys, &["hotkeys"], &|action| ConfigWarning::Hotkey {
            action,
        });
    }
    if let Some(toml::Value::Table(boards)) = fields.get_mut("game_boards") {
        take(boards, &["game_boards"], &|game| ConfigWarning::Board {
            game,
        });
    }
    kept
}

/// Takes the library folders that are not strings out of `content_paths`,
/// with their places, so one of them does not fail the whole file.
fn set_aside_paths(
    fields: &mut toml::Table,
    warnings: &mut Vec<ConfigWarning>,
) -> Vec<(usize, toml::Value)> {
    let Some(toml::Value::Array(paths)) = fields.get_mut("content_paths") else {
        return Vec::new();
    };
    let mut kept = Vec::new();
    let mut index = 0;
    paths.retain(|path| {
        let readable = path.is_str();
        if !readable {
            warnings.push(ConfigWarning::ContentPath { row: index + 1 });
            kept.push((index, path.clone()));
        }
        index += 1;
        readable
    });
    kept
}

fn invalid(error: impl std::error::Error + Send + Sync + 'static) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

/// Say where `source` is not TOML, without quoting it: the line can hold the
/// saved `RetroAchievements` token, and the parser's own text repeats it.
fn unreadable(source: &str, span: Option<std::ops::Range<usize>>, message: &str) -> io::Error {
    let before = span.and_then(|span| source.get(..span.start));
    let text = before.map_or_else(
        || format!("TOML parse error: {message}"),
        |before| {
            let (mut line, mut column) = (0, 0);
            for text in before.split('\n') {
                line += 1;
                column = text.chars().count() + 1;
            }
            format!("TOML parse error at line {line}, column {column}: {message}")
        },
    );
    io::Error::new(io::ErrorKind::InvalidData, text)
}

impl Drop for ConfigFile {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _ = worker.close();
        }
    }
}

#[cfg(test)]
mod binding_compatibility_tests {
    use super::*;

    #[test]
    fn retired_xegs_binding_tables_leave_the_rest_of_the_file_intact() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        let retained = r#"
a26_bindings = [{ control = { Key = 4 }, port = "One", button = "A" }]
[options]
"a8.port1" = "paddles"
[game_options.sample]
"a8.port2" = "lightgun"
[hotkeys]
pause = "P"
"#;
        let old_global = r#"
a8_bindings = [{ control = { Key = 4 }, port = "One", button = "B" }]
"#;
        let old_game = r#"
[game_a8_bindings]
sample = [{ port = "Two", button = "A", controls = [{ Key = 16 }] }]
"#;
        std::fs::write(&path, retained).unwrap();
        let expected = ConfigFile::open(path.clone()).unwrap().settings.clone();
        std::fs::write(&path, format!("{old_global}{retained}{old_game}")).unwrap();
        let mut actual = ConfigFile::open(path).unwrap().settings.clone();
        assert!(actual.extra.remove("a8_bindings").is_some());
        assert!(actual.extra.remove("game_a8_bindings").is_some());
        assert_eq!(actual, expected);
    }
}

#[cfg(test)]
mod libretro_tests {
    use super::*;

    #[test]
    fn libretro_config_round_trips_and_omits_default_section() {
        let default = toml::Table::try_from(Config::default()).unwrap();
        assert!(!default.contains_key("libretro"));
        let settings: Config = toml::from_str(
            r#"
[libretro]
cores_dirs = ["cores", "extra/cores"]
future = { active = true }
[libretro.extension_cores]
zip = "archive-core"
[libretro.game_cores]
game = "other-core"
[libretro.core_options.archive-core]
region = "auto"
"#,
        )
        .unwrap();
        let config = &settings.libretro;
        assert_eq!(
            config.cores_dirs,
            [PathBuf::from("cores"), PathBuf::from("extra/cores")]
        );
        assert_eq!(config.extension_cores["zip"], PathBuf::from("archive-core"));
        assert_eq!(config.game_cores["game"], PathBuf::from("other-core"));
        assert_eq!(config.core_options["archive-core"]["region"], "auto");
        assert!(!config.is_default());
        let serialized = toml::to_string(&settings).unwrap();
        assert_eq!(toml::from_str::<Config>(&serialized).unwrap(), settings);
    }

    #[test]
    fn libretro_config_preserves_comments_unknown_keys_and_binding_rows() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        std::fs::write(
            &path,
            r#"
libretro_bindings = [{ port = "One", button = "FutureGlobal" }]
[game_libretro_bindings]
game = [{ port = "Two", button = "FutureOverride" }]
[libretro] # Hosted cores
cores_dirs = ["cores"] # Search directory
future = 9 # Future setting
"#,
        )
        .unwrap();
        let mut file = ConfigFile::open(path.clone()).unwrap();
        assert_eq!(file.warnings().len(), 2);
        let layout = Layout::Libretro;
        assert!(file.settings.bindings(layout).is_empty());
        assert!(file.settings.game_bindings(layout)["game"].is_empty());
        file.settings
            .libretro
            .extension_cores
            .insert("zip".into(), "new-core".into());
        file.save().unwrap();
        drop(file);
        let saved = std::fs::read_to_string(&path).unwrap();
        for preserved in [
            "# Hosted cores",
            "# Search directory",
            "future = 9 # Future setting",
            "FutureGlobal",
            "FutureOverride",
        ] {
            assert!(saved.contains(preserved), "lost {preserved} from {saved}");
        }
        let reopened = ConfigFile::open(path).unwrap();
        assert_eq!(reopened.warnings().len(), 2);
        assert_eq!(
            reopened.settings.libretro.extension_cores["zip"],
            PathBuf::from("new-core")
        );
        assert_eq!(
            reopened.settings.libretro.extra["future"].as_integer(),
            Some(9)
        );
    }
}
