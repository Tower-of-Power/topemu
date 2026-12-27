// SPDX-License-Identifier: MPL-2.0
//! Schema-driven settings. The shell owns the config and dispatches changes.
//! Some pages are not schema options (Q68): the library folders and the
//! hotkeys, in the global settings; the controller bindings, in both; and a
//! game's cartridge board, in its own. They appear when the shell supplies
//! them.
mod achievements;
mod bios;
mod controls;
mod execution;
pub use execution::{ExecutionEdit, ExecutionPage, ProfileAction, ProfileBanner};
pub mod controls_model;
pub(crate) mod hdr;
mod library;
mod libretro;
pub mod option_text;
mod vibration;

use std::collections::BTreeMap;

pub use achievements::{
    AchievementsAuthStatus, AchievementsSettingsEdit, AchievementsSettingsPage,
};
pub use bios::{AlternativeBoot, BiosEdit, BiosImage, BiosImages, BiosPage, BiosRow};
pub(crate) use controls::State as ControlsState;
pub use controls::{
    BindingEdit, BindingRow, BindingTarget, ControlsPage, DeviceCatalog, HotkeyRow,
    KeyLayoutChoice, KeySection, PROFILE_BINDINGS, PortBindings,
};
pub use controls_model::{
    AssignedPad, Conflict, ConflictChoice, GuidedSetup, GuidedStep, HowToStep, HowToUse,
    PeripheralChoice, PlayerCard,
};
pub use hdr::{GameHdr, HdrEdit};
pub use library::{Folder, FolderEdit, LibraryFolders, LibraryPictures, PictureCacheLimit};
pub use libretro::{
    LibretroCoreRow, LibretroExtensionAssoc, LibretroSettingsEdit, LibretroSettingsPage,
};
pub(crate) use libretro::{core_label, format_extensions};
pub use option_text::ApplyTiming;
pub use vibration::{Vibration, VibrationEdit};

use crate::design::{self, Tone, size, space, text};
use crate::game_list::System;
use crate::shell::Audience;
use egui::{
    Align, Button, Checkbox, CollapsingHeader, ComboBox, FocusDirection, Id, IdSalt, Key, Layout,
    Modifiers, Response, RichText, Role, ScrollArea, Sense, Ui, vec2,
};
use top_host_api::{EnhancementClass, HostEvent, HostEventKind, OptionDef, OptionSet, OptionValue};
use top_i18n::t;

/// The note above a page whose settings integrity mode locks.
fn integrity_note() -> String {
    t!("settings-integrity-note")
}

/// Why a row is locked, shown under it.
fn locked_note() -> String {
    t!("settings-locked")
}

/// Why a row is locked, in its accessible description.
fn locked_why() -> String {
    t!("settings-locked-why")
}

/// Use a stable content key for game settings, including any patch identity.
/// The title is supplied separately and can change without losing overrides.
pub struct SettingsModel<'a> {
    /// Schema and baseline values, before applying preferences from either map.
    pub options: &'a dyn OptionSet,
    /// Schema for the currently running game, used to gate global live apply
    /// to keys owned or shared by the running system.
    pub running_options: Option<&'a dyn OptionSet>,
    /// System entries shown below emulator-wide pages in global settings, in
    /// library sidebar order (excluding All Games).
    pub systems: &'a [System],
    /// The system of the target game, including while visiting global pages.
    /// `None` in a per-game settings view represents a hosted-core context
    /// when `options.schema()` is non-empty.
    pub game_system: Option<System>,
    /// The global Video page, including the actual display output.
    pub video: Option<&'a VideoPage>,
    /// Desktop-only guest diagnostics option, shown under Folders → Diagnostics.
    pub guest_diagnostics: Option<&'a OptionDef>,
    /// Whether the active system's Audio tab shows the Enhanced PSG section.
    pub show_enhanced_psg: bool,
    /// Quiet note describing shared console options (e.g. Mega Drive add-ons).
    pub shared_console_note: Option<&'a str>,
    /// Quiet note describing shared controller bindings.
    pub shared_controls_note: Option<&'a str>,
    /// Optional status/route note shown on the active system's General tab.
    pub system_note: Option<&'a str>,
    pub global: &'a BTreeMap<String, String>,
    pub per_game: &'a BTreeMap<String, BTreeMap<String, String>>,
    pub running_game: Option<&'a str>,
    pub integrity_mode: bool,
    pub folders: Option<&'a [(DataFolder, std::path::PathBuf)]>,
    /// The "Library" page of the global settings, if the shell has one.
    pub library: Option<&'a LibraryFolders>,
    pub bios: Option<&'a BiosPage>,
    /// The "Controls" tab, global (per system) or for the game the window is open for.
    pub controls: Option<&'a ControlsPage>,
    /// The "Hotkeys" page of the global settings, one row per action in
    /// [`Hotkey::ALL`](crate::shell::Hotkey::ALL) order.
    pub hotkeys: Option<&'a [HotkeyRow]>,
    /// The "Cartridge" section (first in General) of a game's settings, for
    /// the game the window is open for ([`SettingsWindow::game`]), if the shell
    /// knows its file.
    pub cartridge: Option<&'a CartridgePage>,
    pub playback: Option<PlaybackPage<'a>>,
    pub master_volume: Option<MasterVolumePage>,
    /// The light on a running cartridge's solar sensor, if it has one.
    pub solar_light: Option<u8>,
    pub audio_latency: Option<AudioLatencyPage>,
    /// The global Audio page's output rows: driver, device and latency.
    pub audio_output: Option<&'a AudioOutputPage>,
    pub save_diagnostic_logs: Option<bool>,
    pub enhanced_psg_running: Option<bool>,
    /// Opt-in Universe BIOS on CDZ blank-card preparation state, when applicable.
    pub ngcd_card_prep: Option<NgcdCardPrepPage>,
    /// The "`RetroAchievements`" page of the global settings, if configured.
    pub achievements: Option<&'a AchievementsSettingsPage>,
    /// The "Libretro cores" page of the global settings, if configured.
    pub libretro: Option<&'a LibretroSettingsPage>,
    /// The interface's view, chosen in the footer. Developer opens the
    /// advanced folds, such as "Accuracy workarounds", by default.
    pub audience: Audience,
}

/// State of the opt-in Universe BIOS on CDZ card preparation action.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NgcdCardPrepPage {
    pub busy: bool,
    pub blocked_by_running_game: bool,
}

/// Global host output controls shown on the Audio page.
#[derive(Clone, Debug)]
pub struct MasterVolumePage {
    pub percent: u16,
    pub muted: bool,
    pub readout: String,
}

/// Why the runtime raised the active ring buffer target above the preference.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioBufferFallback {
    DeviceBufferTooLarge,
    RecurrentUnderruns,
}

/// Host audio buffer target controls shown on the Audio page.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AudioLatencyPage {
    pub requested_ms: u32,
    pub effective_ms: Option<u32>,
    pub fallback: Option<AudioBufferFallback>,
}

/// The global Audio page's output rows (UX-A9). A row with one possible
/// choice is shown as read-only text, never as a one-item menu.
#[derive(Clone, Debug, Default)]
pub struct AudioOutputPage {
    /// SDL drivers that make sound, in SDL's order.
    pub drivers: Vec<String>,
    /// The chosen driver, or empty for SDL's automatic choice.
    pub driver: String,
    /// The driver SDL runs now.
    pub active_driver: String,
    /// Playback devices by the names SDL reports.
    pub devices: Vec<String>,
    /// The chosen device, or empty for the system default.
    pub device: String,
    /// Latency choices in milliseconds; 0 is automatic.
    pub latency_choices: Vec<u16>,
    /// The chosen latency in milliseconds; 0 is automatic.
    pub latency_ms: u16,
    /// The open device's buffer in sample frames, when one is open.
    pub buffer_frames: Option<u32>,
}

/// The global Video page (UX-A9). The renderer is read-only: the desktop
/// picks it from whether a shader preset is on.
#[derive(Clone, Debug, Default)]
pub struct VideoPage {
    /// What draws the picture now, as a sentence fragment.
    pub renderer: String,
    pub vsync: bool,
    /// Why `VSync` is not in effect although it is on, if it is not.
    pub vsync_note: Option<String>,
    /// Requested settings, retained during an SDR fallback.
    pub hdr: top_gfx::hdr::HdrSettings,
    /// The game tab's values, separate from the global Video page.
    pub game_hdr: Option<GameHdr>,
    /// Actual HDR encoding and headroom, or why the output is SDR.
    pub hdr_note: Option<String>,
    /// The file behind the shader choice Custom preset.
    pub shader_file: Option<ShaderFilePage>,
}

/// The Video page's custom shader preset.
#[derive(Clone, Debug, Default)]
pub struct ShaderFilePage {
    /// The full path, or `None` when no file is chosen.
    pub path: Option<String>,
    /// Why the preset is not drawn, when it failed.
    pub error: Option<String>,
}

/// What the rewind history of the running game does (ADR-0071 §5.6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RewindLine {
    /// No game runs, or it has nothing to say.
    Hidden,
    Full {
        used_mib: usize,
    },
    /// The memory holds fewer seconds than the player asked for.
    Short {
        kept: u32,
    },
    OffByDefault,
    StoppedForMemory,
    StoppedForTime,
}

#[derive(Clone, Copy, Debug)]
pub struct PlaybackPage<'a> {
    pub rewind_enabled: bool,
    pub rewind_seconds: u32,
    pub maximum_seconds: u32,
    /// The most memory of the history, one of `memory_choices`.
    pub rewind_mib: usize,
    /// Smallest first.
    pub memory_choices: &'a [usize],
    pub rewind_line: RewindLine,
    pub fast_forward_speed: Option<u32>,
    pub rewind_controller: Option<&'a str>,
}

/// The board a game's cartridge is run on (Q94).
#[allow(clippy::struct_excessive_bools)] // Independent facts about one cartridge.
#[derive(Clone, Debug, Default)]
pub struct CartridgePage {
    pub xband: Option<(String, String)>,
    pub mdplus: Option<(String, String)>,
    pub pcb: Option<PcbPage>,
    pub x32cd_pro: Option<bool>,
    pub pro: Option<ProPage>,
    pub sms_family: bool,
    /// An Atari 2600 cartridge: the choice is a bank-switching scheme.
    pub a2600_scheme: bool,
    /// The Atari 7800 layouts, whose sound chip row sits above the board.
    pub a7800: bool,
    /// An Atari 5200 or XEGS cartridge: the choice is the cartridge type.
    pub a5200_cartridge: bool,
    /// A Neo Geo AES/MVS cartridge: the choice is a board variant row (I-NG-VARIANTS).
    pub neogeo_board: bool,
    pub coprocessor: Option<CartridgeCoprocessor>,
    pub supports_enhanced_psg: bool,
    pub system: Option<CartridgeSystemPage>,
    pub launch_options: Vec<(OptionDef, Option<String>)>,
    /// Key and label of each choice, "Auto" first.
    pub choices: Vec<(String, String)>,
    /// The key in effect for this game.
    pub selected: String,
    /// What the loader runs the game on with that choice, or why it
    /// cannot, as a sentence.
    pub in_use: String,
    /// `in_use` is a refusal, drawn in the warning colour.
    pub problem: bool,
}

#[derive(Clone, Debug)]
pub struct ProPage {
    /// Only a disc-first launch has a shared battery.
    pub battery: Option<ProBatteryPage>,
    pub folder: Option<String>,
    pub inherited: bool,
    pub problem: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProBatteryPage {
    /// An invalid saved slot needs an explicit replacement.
    pub slot: Option<u8>,
    pub protected: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProEdit {
    Slot(u8),
    Protect(bool),
    Browse,
    Clear,
}

#[derive(Clone, Debug)]
pub struct PcbPage {
    pub slot: Option<u8>,
    pub protected: bool,
    pub occupied: bool,
    pub mounted: bool,
}

/// Extra cartridge hardware with board-specific enhancement settings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CartridgeCoprocessor {
    Svp,
}

#[derive(Clone, Debug)]
pub struct CartridgeSystemPage {
    pub choices: &'static [(&'static str, &'static str)],
    pub selected: String,
    pub status: String,
    pub problem: bool,
}

/// Locations configurable by the desktop shell.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataFolder {
    Root,
    Config,
    Saves,
    States,
    Screenshots,
    Logs,
    Performance,
    Bios,
    Packs,
    Roms,
}

impl DataFolder {
    pub const ALL: [Self; 10] = [
        Self::Root,
        Self::Config,
        Self::Saves,
        Self::States,
        Self::Screenshots,
        Self::Logs,
        Self::Performance,
        Self::Bios,
        Self::Packs,
        Self::Roms,
    ];

    /// The folder's name on screen, in the interface language. Its path
    /// on disk keeps [`Self::name`].
    #[must_use]
    pub fn label(self) -> String {
        let id = match self {
            Self::Root => "settings-folder-root",
            Self::Config => "settings-folder-config",
            Self::Saves => "settings-folder-saves",
            Self::States => "settings-folder-states",
            Self::Screenshots => "settings-folder-screenshots",
            Self::Logs => "settings-folder-logs",
            Self::Performance => "settings-folder-performance",
            Self::Bios => "settings-folder-bios",
            Self::Packs => "settings-folder-packs",
            Self::Roms => "settings-folder-roms",
        };
        t!(id)
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Root => "TopEmu",
            Self::Config => "Config",
            Self::Saves => "Saves",
            Self::States => "States",
            Self::Screenshots => "Screenshots",
            Self::Logs => "Logs",
            Self::Performance => "Performance",
            Self::Bios => "BIOS",
            Self::Packs => "Packs",
            Self::Roms => "ROMs",
        }
    }
}

/// An edit on a page that is not a schema option. The shell applies it to
/// its config and saves; [`SettingsWindow::take_edits`] hands them over.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettingsEdit {
    Execution(ExecutionEdit),
    Folder(FolderEdit),
    Bios(BiosEdit),
    Achievements(AchievementsSettingsEdit),
    Libretro(LibretroSettingsEdit),
    BrowseLocation(DataFolder),
    ResetLocation(DataFolder),
    Binding(BindingEdit),
    /// A hotkey by its index in `Hotkey::ALL`, and its new shortcut, or
    /// `None` to clear it. The shell answers with `finish_capture`.
    Hotkey {
        index: usize,
        shortcut: Option<egui::KeyboardShortcut>,
    },
    MasterVolume(u16),
    AudioMuted(bool),
    /// Light on the solar sensor of the running cartridge, 0 to 255.
    SolarLight(u8),
    AudioBufferTarget(u32),
    /// The SDL audio driver by name, or empty for automatic.
    AudioDriver(String),
    /// The output device by name, or empty for the system default.
    AudioDevice(String),
    /// Output latency in milliseconds, or 0 for automatic.
    AudioLatency(u16),
    /// Lock the picture to the display's refresh.
    Vsync(bool),
    Hdr(HdrEdit),
    /// Inheriting removes just the selected field, including an explicit Auto.
    GameHdr {
        game: String,
        edit: HdrEdit,
        inherit: bool,
    },
    /// Choose the file of the custom shader preset.
    BrowseShaderFile,
    ClearShaderFile,
    SaveDiagnosticLogs(bool),
    PreloadGameInRam(bool),
    RewindEnabled(bool),
    RewindSeconds(u32),
    /// In MiB.
    RewindMemory(usize),
    FastForwardSpeed(Option<u32>),
    ChangeXbandGame,
    /// The game's cartridge board: its key and the choice's key.
    CartridgeSystem {
        game: String,
        choice: String,
    },
    CartridgeBoard {
        game: String,
        choice: String,
    },
    Pro {
        game: String,
        edit: ProEdit,
    },
    PcbSelection {
        game: String,
        slot: Option<u8>,
        protect: bool,
    },
    PcbSlotFile {
        slot: u8,
        clear: bool,
    },
    MdPlus {
        game: String,
        action: String,
    },
    PrepareNgcdUniverseCard,
    OpenTdoNvram,
    /// The Jaguar's EEPROM and Memory Track images.
    OpenJagSaves,
    /// The interface language from the footer's picker (ADR-0023). The
    /// shell saves it and gives the bridge a new locale snapshot.
    Language(top_i18n::LanguageSetting),
    /// The footer's view selector: Player or Developer (UX-A1).
    Audience(Audience),
    /// The Library page's "Start in living room" (UX-D5).
    StartInLivingRoom(bool),
    /// The Library page's "Navigation sounds" for the living room (UX-D5).
    LivingRoomSounds(bool),
}

/// The living room's preferences, shown at the end of the Library page
/// when the shell gives them ([`SettingsWindow::set_living_room`], UX-D5).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LivingRoomSettings {
    /// Open the living room instead of the desktop at start.
    pub start: bool,
    /// Play the generated navigation sounds.
    pub sounds: bool,
}

#[derive(Debug, Eq, PartialEq)]
pub enum ApplySetting {
    /// The saved preference will be picked up on load.
    NextStart,
    /// The edit does not change the running game's effective value.
    Stored,
    /// Send at the current session cut.
    Live(HostEvent),
    /// Send at the current cut to update the session's video output.
    FinalPresentation(HostEvent),
}

#[derive(Debug, Eq, PartialEq)]
pub struct SettingsChange {
    /// None means global. Otherwise this is the stable game key.
    pub game: Option<String>,
    pub key: String,
    /// A schema value to save, or None to remove a game override.
    pub value: Option<String>,
    pub apply: ApplySetting,
}

enum RowEdit {
    Inherit,
    Set(String),
}

/// Fixed per-system settings tab order. Empty tabs are hidden.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum SettingsTab {
    #[default]
    General,
    Controls,
    Video,
    Audio,
}

impl SettingsTab {
    pub const ALL: [Self; 4] = [Self::General, Self::Controls, Self::Video, Self::Audio];

    /// The tab's English label, also its stable test name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Controls => "Controls",
            Self::Video => "Video",
            Self::Audio => "Audio",
        }
    }

    /// The option category the tab shows, as the schemas key it.
    #[must_use]
    pub const fn category(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Controls => "controls",
            Self::Video => "video",
            Self::Audio => "audio",
        }
    }

    /// The tab's label in the interface language (UX-B3).
    #[must_use]
    pub fn display_label(self) -> String {
        option_text::category_label(self.category(), self.label())
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Page {
    General,
    Library,
    Folders,
    Hotkeys,
    Controls(Option<System>),
    Bios(System),
    Audio,
    Video,
    Achievements,
    Libretro,
    System(System),
    Game,
    CartridgeOnly,
}

#[allow(clippy::struct_excessive_bools)] // Independent page and focus flags.
struct OpenSettings {
    // Retain a game's tab across visits to emulator-wide pages. Only the
    // Game and CartridgeOnly pages read or write its overrides.
    target: Option<(String, String)>,
    session: Option<(String, Option<String>, Option<System>)>,
    return_focus: Option<Id>,
    page: Page,
    tab: SettingsTab,
    /// The selected page's button, the page list's one Tab stop.
    nav: Option<Id>,
    done: Option<Id>,
    /// Clicking the live picture returns controls to the player.
    game_input: bool,
    first_pass: bool,
    /// Keep the page chosen at opening instead of the first one.
    pinned: bool,
    /// Scroll to and focus the first BIOS row on the next non-sizing pass.
    focus_bios: bool,
    cartridge_only: bool,
    library: library::State,
    controls: controls::State,
    achievements: achievements::State,
    /// The living room's preferences, copied from the window each pass.
    living_room: Option<LivingRoomSettings>,
    preload_game_in_ram: Option<bool>,
    execution: Option<ExecutionPage>,
}

/// Desktop settings, docked before the central library or game surface.
/// The living room's in-game menu retains its own modal presentation.
#[derive(Default)]
pub struct SettingsWindow {
    open: Option<OpenSettings>,
    restore_focus: Option<Id>,
    edits: Vec<SettingsEdit>,
    last_global_page: Option<Page>,
    last_system_tabs: BTreeMap<System, SettingsTab>,
    last_tab: SettingsTab,
    living_room: Option<LivingRoomSettings>,
    preload_game_in_ram: Option<bool>,
    execution: Option<ExecutionPage>,
}

impl SettingsWindow {
    /// Supply the active system page. Kept apart from core option schemas
    /// because the player label need not bind the machine identity.
    pub fn set_execution(&mut self, page: Option<ExecutionPage>) {
        self.execution = page;
    }

    /// Supply the desktop's next-launch preference on the global General page.
    pub fn set_preload_game_in_ram(&mut self, enabled: bool) {
        self.preload_game_in_ram = Some(enabled);
    }

    /// Shows the living room's preferences on the Library page, or hides
    /// them with `None` (the default). The shell sets them before each
    /// pass from its config (UX-D5).
    pub fn set_living_room(&mut self, settings: Option<LivingRoomSettings>) {
        self.living_room = settings;
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The system selected in the global settings window, if on a system page.
    #[must_use]
    pub fn selected_system(&self) -> Option<System> {
        let open = self.open.as_ref()?;
        match open.page {
            Page::System(system) | Page::Bios(system) => Some(system),
            Page::Controls(system) => system,
            _ => None,
        }
    }

    /// Hosted cores use the Libretro pad layout, without a native system.
    #[must_use]
    pub fn hosted_controls(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.page == Page::Controls(None))
    }

    #[must_use]
    pub fn owns_input(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| !open.game_input || open.controls.owns_input())
    }

    /// The currently selected per-system tab.
    #[must_use]
    pub fn selected_tab(&self) -> SettingsTab {
        self.open.as_ref().map_or(self.last_tab, |open| open.tab)
    }

    pub fn open_global(&mut self, opener: &Response) {
        let page = self.last_global_page.unwrap_or(Page::Library);
        let tab = match page {
            Page::System(system) => self
                .last_system_tabs
                .get(&system)
                .copied()
                .unwrap_or(SettingsTab::General),
            _ => self.last_tab,
        };
        self.open(opener, None);
        if let Some(open) = &mut self.open {
            open.page = page;
            open.tab = tab;
        }
    }

    pub fn open_game(&mut self, opener: &Response, key: String, title: String) {
        self.open(opener, Some((key, title)));
    }

    /// Open the global settings on Mega Drive's Controls tab. The shell
    /// opens a system's tab with [`Self::open_controls_for`]; from All Games
    /// it falls back to Mega Drive, as the BIOS shortcut does.
    pub fn open_controls(&mut self, opener: &Response) {
        self.open_controls_for(opener, System::MegaDrive);
    }

    /// Open the global settings on `system`'s Controls tab.
    pub fn open_controls_for(&mut self, opener: &Response, system: System) {
        self.open(opener, None);
        if let Some(open) = &mut self.open {
            open.page = Page::System(system);
            open.tab = SettingsTab::Controls;
            open.pinned = true;
        }
    }

    /// Open the global settings on Mega Drive's BIOS section.
    pub fn open_bios(&mut self, opener: &Response) {
        self.open_bios_for(opener, System::MegaDrive);
    }

    /// Open the global settings on `system`'s General tab at the BIOS section.
    pub fn open_bios_for(&mut self, opener: &Response, system: System) {
        self.open(opener, None);
        if let Some(open) = &mut self.open {
            open.page = Page::System(system);
            open.tab = SettingsTab::General;
            open.focus_bios = true;
            open.pinned = true;
        }
    }

    /// Open the global settings on the `RetroAchievements` page.
    pub fn open_achievements(&mut self, opener: &Response) {
        self.open(opener, None);
        if let Some(open) = &mut self.open {
            open.page = Page::Achievements;
            open.pinned = true;
        }
    }

    /// Open the global settings on the Libretro cores page.
    pub fn open_libretro(&mut self, opener: &Response) {
        self.open(opener, None);
        if let Some(open) = &mut self.open {
            open.page = Page::Libretro;
            open.pinned = true;
        }
    }

    /// The binding row waiting for a key or controller button, in the
    /// game of [`Self::game`] or the global layer. The shell answers with
    /// [`Self::finish_capture`] when one is pressed.
    #[must_use]
    pub fn capturing(&self) -> Option<BindingTarget> {
        self.open.as_ref()?.controls.capturing()
    }

    /// The port whose card waits for "Assign by press": the shell gives
    /// it the controller of the next pad button pressed, then answers with
    /// [`Self::finish_capture`].
    #[must_use]
    pub fn assigning_pad(&self) -> Option<usize> {
        self.open.as_ref()?.controls.assigning_pad()
    }

    /// Test mode is on: the shell lights the rows of each press and ends
    /// it on Escape with [`Self::stop_test_mode`].
    #[must_use]
    pub fn testing_controls(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.controls.testing())
    }

    /// The guided "Set up all buttons" in progress, if any. Its current
    /// row is [`Self::capturing`].
    #[must_use]
    pub fn guided_setup(&self) -> Option<&GuidedSetup> {
        self.open.as_ref()?.controls.guided()
    }

    /// Escape during a capture: end it, and a guided setup with it.
    pub fn cancel_capture(&mut self, outcome: impl Into<String>) {
        if let Some(open) = &mut self.open {
            open.controls.cancel(outcome.into());
        }
    }

    /// Leave test mode. The key that ended it does not reach the page.
    pub fn stop_test_mode(&mut self) {
        if let Some(open) = &mut self.open {
            open.controls.stop_testing();
        }
    }

    /// Start "Assign by press" for the port at `port`, as its card's
    /// button does.
    pub fn listen_for_pad(&mut self, port: usize) {
        if let Some(open) = &mut self.open {
            open.controls.start_assign(port);
        }
    }

    /// Turn test mode on, as the Controls tab's button does.
    pub fn start_test_mode(&mut self) {
        if let Some(open) = &mut self.open {
            open.controls.start_testing();
        }
    }

    /// Start "Set up all buttons" over `rows` of the port at `port`, as its
    /// card's button does.
    pub fn start_guided_setup(&mut self, port: usize, rows: &[BindingRow]) {
        if let Some(open) = &mut self.open {
            open.controls.start_guided(port, rows);
        }
    }

    /// Say `note` in the Controls tab's live region: the outcome of an edit
    /// that had no capture, such as a swap.
    pub fn controls_note(&mut self, note: impl Into<String>) {
        if let Some(open) = &mut self.open {
            open.controls.say(note.into());
        }
    }

    #[must_use]
    pub fn capturing_rewind_controller(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.controls.capturing_rewind_controller())
    }

    /// End the capture and say what happened, in a sentence the page shows
    /// and a screen reader hears. The window swallows the keys of the press
    /// that ended it, so Escape does not also close the window.
    pub fn finish_capture(&mut self, outcome: impl Into<String>) {
        if let Some(open) = &mut self.open {
            open.controls.finish(outcome.into());
        }
    }

    /// Open a game's settings on its General tab (where Cartridge is first).
    pub fn open_cartridge(&mut self, opener: &Response, key: String, title: String) {
        self.open(opener, Some((key, title)));
        if let Some(open) = &mut self.open {
            open.tab = SettingsTab::General;
            open.pinned = true;
        }
    }

    /// Show only the Cartridge section for a game whose system is unresolved.
    pub fn open_cartridge_system(&mut self, opener: &Response, key: String, title: String) {
        self.open_cartridge(opener, key, title);
        if let Some(open) = &mut self.open {
            open.page = Page::CartridgeOnly;
            open.cartridge_only = true;
        }
    }

    /// The active edit scope. Emulator-wide pages never inherit a game key.
    #[must_use]
    pub fn game(&self) -> Option<&str> {
        self.open.as_ref()?.game().map(|(key, _)| key.as_str())
    }

    /// The game whose tab is available, even while editing a global page.
    #[must_use]
    pub fn target(&self) -> Option<&str> {
        self.open
            .as_ref()?
            .target
            .as_ref()
            .map(|(key, _)| key.as_str())
    }

    /// Refresh the title after a language change without resetting the page.
    pub fn set_game_title(&mut self, title: String) {
        if let Some((_, current)) = self.open.as_mut().and_then(|open| open.target.as_mut()) {
            *current = title;
        }
    }

    /// Reconcile desktop navigation before building the selected system's
    /// model. A session can start, stop or change while the dock stays open.
    /// The tuple names the key, game title (absent without a disc), and
    /// native system (absent for a hosted core).
    pub fn follow_game(&mut self, running: Option<(&str, Option<&str>, Option<System>)>) {
        let Some(open) = &mut self.open else {
            return;
        };
        let Some((key, title, system)) = running else {
            if open.session.take().is_some() {
                open.game_input = false;
                open.controls.leave();
                open.target = None;
                open.page = Page::Library;
                open.cartridge_only = false;
                open.first_pass = true;
                open.focus_bios = false;
            }
            return;
        };
        if let Some((old, shown, machine)) = &mut open.session
            && old == key
            && *machine == system
        {
            if shown.as_deref() != title {
                *shown = title.map(str::to_owned);
            }
            return;
        }
        let new_session = !open.first_pass || open.session.is_some();
        open.session = Some((key.to_owned(), title.map(str::to_owned), system));
        if new_session {
            open.game_input = false;
            open.controls.leave();
            open.target = None;
            open.cartridge_only = false;
            open.focus_bios = false;
            open.pinned = false;
            open.first_pass = true;
        }
        // A library row or a failed launch may have explicitly chosen a
        // different title. Never redirect edits to the game still running.
        if open.target.is_some() {
            return;
        }
        if system.is_none() {
            open.target = Some((key.to_owned(), title.unwrap_or_default().to_owned()));
        }
        if open.pinned {
            if let Page::System(requested) = open.page {
                if open.focus_bios && Some(requested) != system {
                    open.page = Page::Bios(requested);
                } else if open.tab == SettingsTab::Controls {
                    open.page = Page::Controls(system);
                }
            }
            return;
        }
        open.page = system.map_or(Page::Game, Page::System);
        open.tab = SettingsTab::General;
    }

    /// Close the dock from its toolbar toggle or the panel's own controls.
    pub fn close(&mut self) {
        if let Some(open) = self.open.take() {
            if open.target.is_none() && open.session.is_none() {
                self.last_global_page = Some(open.page);
                if let Page::System(system) = open.page {
                    self.last_system_tabs.insert(system, open.tab);
                }
            }
            self.last_tab = open.tab;
            self.restore_focus = open.return_focus;
        }
    }

    fn open(&mut self, opener: &Response, game: Option<(String, String)>) {
        self.restore_focus = None;
        self.open = Some(OpenSettings {
            page: if game.is_some() {
                Page::Game
            } else {
                Page::Library
            },
            target: game,
            session: None,
            return_focus: opener.ctx.memory(egui::Memory::focused).or(Some(opener.id)),
            tab: SettingsTab::General,
            nav: None,
            done: None,
            game_input: false,
            first_pass: true,
            pinned: false,
            focus_bios: false,
            cartridge_only: false,
            library: library::State::default(),
            controls: controls::State::default(),
            achievements: achievements::State::default(),
            living_room: None,
            preload_game_in_ram: None,
            execution: None,
        });
    }

    #[must_use]
    pub fn has_edits(&self) -> bool {
        !self.edits.is_empty()
    }

    /// Edits from the Game list and Cartridge pages since the last call.
    pub fn take_edits(&mut self) -> Vec<SettingsEdit> {
        std::mem::take(&mut self.edits)
    }

    /// Restore the opener once it is present in the layout again.
    pub fn show_closed(&mut self, ui: &Ui) {
        if self.open.is_none()
            && let Some(id) = self.restore_focus.take()
        {
            ui.memory_mut(|m| m.request_focus(id));
            ui.ctx().request_repaint();
        }
    }

    /// Reserve room before the central panel, including in fullscreen.
    pub fn show(&mut self, ui: &mut Ui, model: &SettingsModel<'_>) -> Vec<SettingsChange> {
        if !self.is_open() {
            self.show_closed(ui);
            return Vec::new();
        }
        let max = ui.available_width() * 0.55;
        let popup = egui::Popup::is_any_open(ui.ctx());
        let text_edit = ui.ctx().text_edit_focused();
        let focused = ui
            .memory(egui::Memory::focused)
            .and_then(|id| ui.ctx().read_response(id));
        if !self.owns_input()
            && !popup
            && !text_edit
            && ui.memory(|m| m.is_above_modal_layer(ui.layer_id()))
        {
            crate::shell::Shell::release_widget_focus(ui);
        }
        let (done, changes) = egui::Panel::right("settings panel")
            .default_size(420.)
            .size_range(270_f32.min(max)..=max)
            .resizable(true)
            .show(ui, |ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                    n.set_role(Role::Pane);
                    n.set_label(t!("settings-title"));
                });
                self.draw(ui, model)
            })
            .inner;
        let viewport = ui.available_rect_before_wrap();
        if let Some(open) = &mut self.open
            && open.session.is_some()
            && ui.input(|input| input.pointer.primary_pressed())
        {
            open.game_input =
                !popup && !open.controls.owns_input() && ui.rect_contains_pointer(viewport);
        }
        let editing_elsewhere =
            text_edit && focused.is_some_and(|r| viewport.contains(r.rect.center()));
        if done
            || (!popup
                && !editing_elsewhere
                && ui.memory(|m| m.is_above_modal_layer(ui.layer_id()))
                && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)))
        {
            self.close();
            ui.ctx().request_repaint();
        }
        changes
    }

    /// The living room's quick menu owns the pause and the focus behind
    /// this dialog. Its Home settings use `GlobalTree` independently.
    pub fn show_living_room(&mut self, ui: &Ui, model: &SettingsModel<'_>) -> Vec<SettingsChange> {
        if !self.is_open() {
            self.show_closed(ui);
            return Vec::new();
        }
        let id = ui.make_persistent_id("settings window");
        let dialog = design::modal(id).show(ui.ctx(), |ui| {
            ui.ctx().accesskit_node_builder(id, |n| {
                n.set_role(Role::Dialog);
                n.set_label(t!("settings-title"));
                n.set_modal();
            });
            let surface = ui.ctx().content_rect().size();
            ui.set_width((surface.x - 56.).clamp(0., 960.));
            ui.set_height((surface.y - 56.).clamp(0., 680.));
            self.draw(ui, model)
        });
        if dialog.inner.0 || dialog.should_close() {
            self.close();
            ui.ctx().request_repaint();
        }
        dialog.inner.1
    }

    fn draw(&mut self, ui: &mut Ui, model: &SettingsModel<'_>) -> (bool, Vec<SettingsChange>) {
        let Some(open) = &mut self.open else {
            return (false, Vec::new());
        };
        open.living_room = self.living_room;
        open.preload_game_in_ram = self.preload_game_in_ram;
        open.execution = self.execution.take();
        open.draw(
            ui,
            model,
            &mut self.edits,
            &mut self.last_system_tabs,
            &mut self.last_tab,
        )
    }
}

impl OpenSettings {
    fn wrap_focus(&self, ui: &Ui) {
        let (Some(first), Some(last)) = (self.nav, self.done) else {
            return;
        };
        let focused = ui.memory(egui::Memory::focused);
        for (from, to, modifiers) in [
            (first, last, Modifiers::SHIFT),
            (last, first, Modifiers::NONE),
        ] {
            if focused == Some(from) && ui.input_mut(|input| input.consume_key(modifiers, Key::Tab))
            {
                ui.memory_mut(|m| {
                    m.move_focus(FocusDirection::None);
                    m.request_focus(to);
                });
                break;
            }
        }
    }

    fn game(&self) -> Option<&(String, String)> {
        match self.page {
            Page::Game | Page::CartridgeOnly => self.target.as_ref(),
            _ => None,
        }
    }

    fn heading(&self, ui: &mut Ui, model: &SettingsModel<'_>) {
        ui.horizontal_wrapped(|ui| {
            ui.heading(t!("settings-title"));
            if let Some((_, title)) = self.game() {
                let scope = model.game_system.map_or_else(
                    || title.clone(),
                    |system| format!("{title} · {}", system.info().short),
                );
                ui.add(egui::Label::new(text::label(&scope)).truncate())
                    .on_hover_text(scope);
            } else {
                design::Chip::new(&t!("settings-scope-global"), Tone::Neutral).show(ui);
            }
        });
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        edits: &mut Vec<SettingsEdit>,
        last_system_tabs: &mut BTreeMap<System, SettingsTab>,
        last_tab: &mut SettingsTab,
    ) -> (bool, Vec<SettingsChange>) {
        let taken = self.controls.swallow_keys(ui);
        if let Some(index) = self.controls.capturing_hotkey() {
            self.hotkey_capture(index, &taken, model, edits);
        }
        self.wrap_focus(ui);
        design::comfortable(ui);
        ui.spacing_mut().button_padding.x = space::SM;
        ui.add_space(space::XS);
        self.heading(ui, model);
        let mut changes = Vec::new();
        let previous = self.page;
        if !self.cartridge_only {
            self.pages(ui, model, last_system_tabs);
        }
        design::divider(ui, space::XS);
        let rows = if ui.available_width() < 340. { 5. } else { 3. };
        let footer =
            rows * size::CONTROL + (rows + 2.) * ui.spacing().item_spacing.y + 2. * space::SM;
        let height = (ui.available_height() - footer).max(0.);
        // Most rows stack at narrow widths. A wide binding or file name
        // can still scroll horizontally without moving the tab strip.
        ScrollArea::both()
            .id_salt(("settings page", self.page, self.tab))
            .min_scrolled_height(0.)
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                if previous != self.page
                    && matches!(
                        self.page,
                        Page::System(_) | Page::Game | Page::Controls(_) | Page::Bios(_)
                    )
                {
                    // The host resolves the schema and overrides before layout.
                    // Never show the previous scope under a newly chosen tab.
                    ui.ctx().request_repaint();
                    return;
                }
                if self.game().is_some() {
                    if !self.cartridge_only
                        && let Some(system) = model.game_system
                        && self
                            .session
                            .as_ref()
                            .is_none_or(|(_, _, active)| *active == Some(system))
                    {
                        let button = ui.button(t!(
                            "settings-edit-system-defaults",
                            system = system.info().short
                        ));
                        focus_ring(ui, &button);
                        if button.clicked() {
                            self.controls.leave();
                            self.target = None;
                            self.page = Page::System(system);
                            self.first_pass = true;
                            last_system_tabs.insert(system, self.tab);
                            ui.ctx().request_repaint();
                            return;
                        }
                    }
                    self.draw_game(ui, model, edits, &mut changes, last_tab);
                } else if model.options.schema().is_empty()
                    && self.extra_pages(model).is_empty()
                    && model.systems.is_empty()
                {
                    ui.label(RichText::new(t!("settings-none")).strong());
                    ui.label(RichText::new(t!("settings-none-help")).weak());
                } else {
                    self.draw_selected(ui, model, edits, &mut changes, last_system_tabs, last_tab);
                }
            });
        design::divider(ui, space::XS);
        ui.horizontal_wrapped(|ui| audience_selector(ui, model.audience, edits));
        ui.horizontal_wrapped(|ui| {
            if let Some(language) = crate::i18n::language_picker(ui, "settings footer") {
                edits.push(SettingsEdit::Language(language));
            }
        });
        let done = ui.add(design::Button::primary(&t!("settings-done")));
        self.done = Some(done.id);
        if self.first_pass && !ui.is_sizing_pass() {
            done.request_focus();
            self.first_pass = false;
        }
        focus_ring(ui, &done);
        (done.clicked(), changes)
    }

    /// Emulator-wide pages first, in the owner's fixed order.
    fn extra_pages(&self, model: &SettingsModel<'_>) -> Vec<(Page, String)> {
        let mut pages = Vec::new();
        if model.library.is_some() {
            pages.push((Page::Library, t!("settings-page-library")));
        }
        if self.preload_game_in_ram.is_some() {
            pages.push((Page::General, SettingsTab::General.display_label()));
        }
        if model.folders.is_some()
            || model.bios.is_some()
            || model.save_diagnostic_logs.is_some()
            || model.guest_diagnostics.is_some()
        {
            pages.push((Page::Folders, t!("settings-page-folders")));
        }
        if model.hotkeys.is_some() || model.playback.is_some() {
            pages.push((Page::Hotkeys, t!("settings-page-hotkeys")));
        }
        if model.master_volume.is_some()
            || model.audio_output.is_some()
            || model.audio_latency.is_some()
        {
            pages.push((Page::Audio, t!("settings-page-audio")));
        }
        if model.video.is_some() {
            pages.push((Page::Video, t!("settings-page-video")));
        }
        if model.controls.is_some()
            && let Some((_, _, system)) = &self.session
        {
            pages.push((
                Page::Controls(*system),
                SettingsTab::Controls.display_label(),
            ));
        }
        if let Page::Bios(_) = self.page {
            pages.push((self.page, t!("settings-bios-heading")));
        }
        if model.achievements.is_some() {
            // A service's name: the catalogue may keep it as it is.
            pages.push((Page::Achievements, t!("settings-page-achievements")));
        }
        if model.libretro.is_some() {
            pages.push((Page::Libretro, t!("settings-page-libretro")));
        }
        pages
    }

    /// Escape cancels, Delete clears, and plain Tab can bind Reset or the
    /// legacy Fast-forward hold shortcut. Any other key sets the shortcut.
    fn hotkey_capture(
        &mut self,
        index: usize,
        taken: &[egui::Event],
        model: &SettingsModel<'_>,
        edits: &mut Vec<SettingsEdit>,
    ) {
        let Some((key, modifiers)) = taken.iter().find_map(|event| match event {
            egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } => Some((*key, *modifiers)),
            _ => None,
        }) else {
            return;
        };
        let fallback = t!("settings-hotkey-fallback");
        let action = model
            .hotkeys
            .and_then(|rows| rows.get(index))
            .map_or(fallback.as_str(), |row| row.action.as_str());
        match key {
            Key::Escape => self
                .controls
                .finish(t!("settings-hotkey-cancelled", action = action)),
            Key::Tab
                if !matches!(
                    crate::shell::Hotkey::ALL.get(index),
                    Some(crate::shell::Hotkey::Reset | crate::shell::Hotkey::FastForwardHold)
                ) || !modifiers.is_none() =>
            {
                self.controls
                    .finish(t!("settings-hotkey-tab-refused", action = action));
            }
            Key::Delete => edits.push(SettingsEdit::Hotkey {
                index,
                shortcut: None,
            }),
            key => edits.push(SettingsEdit::Hotkey {
                index,
                shortcut: Some(egui::KeyboardShortcut::new(modifiers, key)),
            }),
        }
    }

    fn available_pages(&self, model: &SettingsModel<'_>) -> Vec<(Page, String)> {
        let mut pages = self.extra_pages(model);
        let other_game = self
            .session
            .as_ref()
            .zip(self.target.as_ref())
            .is_some_and(|((running, _, _), (target, _))| running != target);
        if other_game {
            pages.push((Page::Game, t!("shell-toolbar-game-settings")));
        }
        let target = self.target.as_ref().and(model.game_system);
        let mut add_system = |system: System| {
            let page = if !other_game && target == Some(system) {
                Page::Game
            } else {
                Page::System(system)
            };
            pages.push((page, system.info().short.to_owned()));
        };
        match &self.session {
            Some((_, _, Some(system))) => add_system(*system),
            Some((_, _, None)) if !other_game => {
                pages.push((Page::Game, t!("settings-libretro-options-heading")));
            }
            Some((_, _, None)) => {}
            None => {
                for &system in model.systems {
                    add_system(system);
                }
                if self.target.is_some() && !target.is_some_and(|s| model.systems.contains(&s)) {
                    pages.push((Page::Game, t!("shell-toolbar-game-settings")));
                }
            }
        }
        pages
    }

    fn pages(
        &mut self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        last_system_tabs: &BTreeMap<System, SettingsTab>,
    ) {
        let pages = self.available_pages(model);
        if !pages.iter().any(|(key, _)| *key == self.page)
            && let Some((key, _)) = pages.first()
        {
            self.page = *key;
        }
        // A single Tab stop in a potentially long list. The wheel, drag,
        // arrows and Home/End reach every system without shrinking its name.
        let current = pages
            .iter()
            .position(|(key, _)| *key == self.page)
            .unwrap_or(0);
        let last = pages.len().saturating_sub(1);
        let mut moved = false;
        if self.nav.is_some_and(|id| ui.memory(|m| m.has_focus(id))) {
            let mut target = current;
            ui.input_mut(|input| {
                for (key, to) in [
                    (Key::ArrowLeft, current.saturating_sub(1)),
                    (Key::ArrowUp, current.saturating_sub(1)),
                    (Key::ArrowRight, (current + 1).min(last)),
                    (Key::ArrowDown, (current + 1).min(last)),
                    (Key::Home, 0),
                    (Key::End, last),
                ] {
                    if input.consume_key(Modifiers::NONE, key) {
                        target = to;
                        moved = true;
                    }
                }
            });
            if moved && let Some((next, _)) = pages.get(target) {
                ui.memory_mut(|m| m.move_focus(FocusDirection::None));
                self.select_page(*next, last_system_tabs);
            }
        }
        ScrollArea::horizontal()
            .id_salt("settings tabs")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                        n.set_role(Role::TabList);
                        n.set_label(t!("settings-title"));
                    });
                    for (key, label) in pages {
                        let selected = self.page == key;
                        let response = ui.add(
                            Button::new(label)
                                .wrap_mode(egui::TextWrapMode::Extend)
                                .min_size(vec2(0., size::CONTROL))
                                .frame_when_inactive(selected)
                                .selected(selected)
                                .sense(if selected {
                                    Sense::click()
                                } else {
                                    Sense::CLICK
                                }),
                        );
                        ui.ctx().accesskit_node_builder(response.id, |n| {
                            n.set_role(Role::Tab);
                            n.set_selected(selected);
                        });
                        if selected {
                            self.nav = Some(response.id);
                            if moved || (self.first_pass && !ui.is_sizing_pass()) {
                                response.scroll_to_me(None);
                                if moved || self.page != Page::Game {
                                    response.request_focus();
                                    self.first_pass = false;
                                }
                            }
                        }
                        if response.clicked() {
                            response.request_focus();
                            self.select_page(key, last_system_tabs);
                        }
                        focus_ring(ui, &response);
                    }
                });
            });
    }

    fn select_page(&mut self, page: Page, last_system_tabs: &BTreeMap<System, SettingsTab>) {
        if self.page != page {
            self.controls.leave();
            self.page = page;
            self.focus_bios = false;
            if page != Page::Achievements {
                self.achievements.clear_password();
            }
            if let Page::System(system) = page {
                self.tab = last_system_tabs
                    .get(&system)
                    .copied()
                    .unwrap_or(SettingsTab::General);
            }
        }
    }

    fn draw_game(
        &mut self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        edits: &mut Vec<SettingsEdit>,
        changes: &mut Vec<SettingsChange>,
        last_tab: &mut SettingsTab,
    ) {
        if self.cartridge_only {
            self.draw_cartridge_section(ui, model, edits, changes);
            return;
        }
        if model.game_system.is_none()
            && (!model.options.schema().is_empty() || matches!(self.session, Some((_, _, None))))
        {
            self.draw_hosted_core_options(ui, model, changes);
            self.draw_game_hdr(ui, model, edits);
            return;
        }
        let system = model.game_system.unwrap_or(System::MegaDrive);
        self.draw_system_tabs(ui, system, model, edits, changes, None, last_tab);
    }

    fn has_game_hdr(&self, model: &SettingsModel<'_>) -> bool {
        self.game().is_some() && model.video.is_some_and(|page| page.game_hdr.is_some())
    }

    fn draw_game_hdr(&self, ui: &mut Ui, model: &SettingsModel<'_>, edits: &mut Vec<SettingsEdit>) {
        if let Some((key, _)) = self.game()
            && let Some(page) = model.video
            && let Some(game) = page.game_hdr
        {
            hdr::show(ui, page, Some((key, game)), edits);
        }
    }

    fn draw_hosted_core_options(
        &self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        changes: &mut Vec<SettingsChange>,
    ) {
        let overrides = self.game().and_then(|(key, _)| model.per_game.get(key));
        let visible: Vec<&OptionDef> = model
            .options
            .schema()
            .iter()
            .filter(|option| self.option_visible(model, option, overrides))
            .collect();

        ui.label(text::title(t!("settings-libretro-options-heading")));
        if visible.is_empty() {
            if !self.has_game_hdr(model) {
                ui.label(RichText::new(t!("settings-page-empty")).strong());
            }
            return;
        }
        if overrides.is_none_or(BTreeMap::is_empty) {
            ui.label(RichText::new(t!("settings-game-uses-global")).weak());
        }
        if model.integrity_mode
            && visible
                .iter()
                .any(|option| !option.allowed_in_integrity_mode())
        {
            ui.label(integrity_note());
        }

        let categories = model.options.categories();
        let mut drew_group = false;
        for category in categories {
            let group: Vec<&OptionDef> = visible
                .iter()
                .copied()
                .filter(|option| option.category.as_deref() == Some(category.key.as_str()))
                .collect();
            if group.is_empty() {
                continue;
            }
            if drew_group {
                design::divider(ui, space::SM);
            }
            let heading = if category.label.is_empty() {
                category.key.as_str()
            } else {
                category.label.as_str()
            };
            ui.label(text::section(option_text::category_label(
                &category.key,
                heading,
            )));
            if !category.description.is_empty()
                && !category.description.eq_ignore_ascii_case(heading)
            {
                ui.label(text::help(&category.description));
            }
            for option in group {
                design::divider(ui, space::XS);
                self.hosted_option_row(ui, model, option, overrides, changes);
            }
            drew_group = true;
        }

        let uncategorized: Vec<&OptionDef> = visible
            .iter()
            .copied()
            .filter(|option| {
                option
                    .category
                    .as_deref()
                    .is_none_or(|key| !categories.iter().any(|category| category.key == key))
            })
            .collect();
        if !uncategorized.is_empty() {
            if drew_group {
                design::divider(ui, space::SM);
                ui.label(text::section(t!("settings-libretro-options-general")));
            }
            for option in uncategorized {
                design::divider(ui, space::XS);
                self.hosted_option_row(ui, model, option, overrides, changes);
            }
        }
        if self.has_game_hdr(model) {
            design::divider(ui, space::SM);
        }
    }

    fn hosted_option_row(
        &self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        option: &OptionDef,
        overrides: Option<&BTreeMap<String, String>>,
        changes: &mut Vec<SettingsChange>,
    ) {
        let global = model.global.get(&option.key).map(String::as_str);
        let custom = overrides
            .and_then(|values| values.get(&option.key))
            .map(String::as_str);
        let current = choice(option, custom).or_else(|| global_choice(model, option));
        let locked = model.integrity_mode && !option.allowed_in_integrity_mode();
        let reason = if locked {
            Some(locked_note())
        } else if option.values.is_empty() {
            Some(t!("settings-no-choices"))
        } else if option.values.len() == 1 {
            Some(t!("settings-one-choice"))
        } else {
            None
        };
        let label = option_text::option_label(Some(model.options), option);
        let help = option_text::option_help(Some(model.options), option);
        let why = locked_why();
        let description = if locked {
            why.as_str()
        } else {
            reason.as_deref().or(help.as_deref()).unwrap_or("")
        };

        let row = HostedRowContext {
            model,
            option,
            current,
            custom,
            global,
            locked,
            reason: reason.as_deref(),
            help: help.as_deref(),
            label: &label,
            description,
        };
        let edit = ui
            .push_id(("hosted option", &option.key), |ui| {
                let edit = hosted_option_control(ui, &row);
                hosted_option_notes(ui, &row);
                edit
            })
            .inner;

        if let Some(edit) = edit {
            let value = match edit {
                RowEdit::Inherit => None,
                RowEdit::Set(value) => Some(value),
            };
            let seeds = current
                .zip(value.as_deref())
                .map(|(from, to)| model.options.dependent_edits(&option.key, &from.key, to))
                .unwrap_or_default();
            changes.push(self.change(model, option, value));
            for (key, seed) in seeds {
                if let Some(def) = model.options.schema().iter().find(|def| def.key == key) {
                    changes.push(self.change(model, def, Some(seed)));
                }
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn draw_selected(
        &mut self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        edits: &mut Vec<SettingsEdit>,
        changes: &mut Vec<SettingsChange>,
        last_system_tabs: &mut BTreeMap<System, SettingsTab>,
        last_tab: &mut SettingsTab,
    ) {
        if !matches!(
            self.page,
            Page::Hotkeys | Page::Controls(_) | Page::System(_)
        ) || (matches!(self.page, Page::System(_)) && self.tab != SettingsTab::Controls)
        {
            self.controls.leave();
        }
        if self.page != Page::Achievements {
            self.achievements.clear_password();
        }
        match (self.page, model.library) {
            (Page::Library, Some(folders)) => {
                self.library.draw(ui, folders, edits);
                if let Some(living_room) = self.living_room {
                    living_room_section(ui, living_room, edits);
                }
            }
            (Page::General, _) => {
                ui.label(text::title(SettingsTab::General.display_label()));
                if let Some(mut enabled) = self.preload_game_in_ram {
                    let caption = t!("settings-preload-game");
                    let toggle = ui.add(design::Toggle::new(&mut enabled, &caption));
                    focus_ring(ui, &toggle);
                    if toggle.changed() {
                        edits.push(SettingsEdit::PreloadGameInRam(enabled));
                    }
                    ui.label(text::help(t!("settings-preload-game-help")));
                }
            }
            (Page::Folders, _) => self.draw_folders(ui, model, edits, changes),
            (Page::Hotkeys, _) => self.draw_hotkeys(ui, model, edits),
            (Page::Audio, _) => {
                ui.label(text::title(t!("settings-page-audio")));
                if let Some(volume) = &model.master_volume {
                    master_volume_page(ui, volume, edits);
                }
                if let Some(output) = model.audio_output {
                    audio_output_page(ui, output, edits);
                }
                if let Some(latency) = &model.audio_latency {
                    audio_latency_page(ui, latency, edits);
                }
            }
            (Page::Video, _) => {
                ui.label(text::title(t!("settings-page-video")));
                if let Some(video) = model.video {
                    video_page(ui, video, edits);
                }
            }
            (Page::Achievements, _) => {
                if let Some(page) = model.achievements {
                    self.achievements.draw(ui, page, edits);
                }
            }
            (Page::Libretro, _) => {
                if let Some(page) = model.libretro {
                    libretro::draw(ui, page, edits);
                }
            }
            (Page::Controls(system), _) => {
                if let Some(system) = system {
                    ui.label(text::title(system.info().short));
                    Self::controls_notes(ui, system, model);
                }
                self.controls_page(ui, model, edits, changes);
            }
            (Page::Bios(system), _) => {
                ui.label(text::title(system.info().short));
                if let Some(bios) = model.bios {
                    bios::draw_rows(ui, bios, self.focus_bios, edits);
                    self.focus_bios = false;
                }
            }
            (Page::System(system), _) => {
                if let Some((key, Some(title), _)) = &self.session {
                    let button = ui.button(t!("shell-toolbar-game-settings"));
                    focus_ring(ui, &button);
                    if button.clicked() {
                        self.controls.leave();
                        self.target = Some((key.clone(), title.clone()));
                        self.page = Page::Game;
                        self.first_pass = true;
                        ui.ctx().request_repaint();
                        return;
                    }
                }
                ui.label(text::title(system.info().short));
                self.draw_system_tabs(
                    ui,
                    system,
                    model,
                    edits,
                    changes,
                    Some(last_system_tabs),
                    last_tab,
                );
            }
            (Page::Game | Page::CartridgeOnly, _) => {
                self.draw_game(ui, model, edits, changes, last_tab);
            }
            (Page::Library, None) => {}
        }
    }

    fn draw_folders(
        &mut self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        edits: &mut Vec<SettingsEdit>,
        changes: &mut Vec<SettingsChange>,
    ) {
        ui.label(text::title(t!("settings-page-folders")));
        let mut drew_bios = false;
        for (location, path) in model.folders.unwrap_or_default() {
            if *location == DataFolder::Bios
                && let Some(bios) = model.bios
            {
                ui.push_id(location.name(), |ui| {
                    bios::draw_folder(ui, bios, edits);
                    design::divider(ui, space::SM);
                });
                drew_bios = true;
                continue;
            }
            let label = location.label();
            ui.push_id(location.name(), |ui| {
                ui.label(text::label(&label));
                ui.label(path.display().to_string());
                ui.horizontal(|ui| {
                    for (caption, name, edit) in [
                        (
                            t!("settings-folder-choose"),
                            t!("settings-folder-choose-for", folder = label.as_str()),
                            SettingsEdit::BrowseLocation(*location),
                        ),
                        (
                            t!("settings-folder-reset"),
                            t!("settings-folder-reset-for", folder = label.as_str()),
                            SettingsEdit::ResetLocation(*location),
                        ),
                    ] {
                        let button = ui.button(caption);
                        ui.ctx()
                            .accesskit_node_builder(button.id, |node| node.set_label(name));
                        focus_ring(ui, &button);
                        if button.clicked() {
                            edits.push(edit);
                        }
                    }
                });
                design::divider(ui, space::SM);
            });
        }
        if !drew_bios && let Some(bios) = model.bios {
            bios::draw_folder(ui, bios, edits);
            design::divider(ui, space::SM);
        }
        if model.save_diagnostic_logs.is_some() || model.guest_diagnostics.is_some() {
            ui.label(text::label(t!("settings-diagnostics")));
            if let Some(enabled) = model.save_diagnostic_logs {
                diagnostic_logs_row(ui, enabled, edits);
            }
            if let Some(option) = model.guest_diagnostics {
                if model.save_diagnostic_logs.is_some() {
                    design::divider(ui, space::SM);
                }
                self.option_row(ui, model, option, changes);
            }
        }
    }

    fn draw_hotkeys(
        &mut self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        edits: &mut Vec<SettingsEdit>,
    ) {
        ui.label(text::title(t!("settings-page-hotkeys")));
        if let Some(playback) = model.playback {
            ui.label(text::label(t!("settings-playback-heading")));
            playback_controls(ui, playback, model.integrity_mode, edits);
            ui.add_space(space::XS);
            self.controls
                .rewind_controller(ui, playback.rewind_controller);
            design::divider(ui, space::SM);
        }
        if let Some(mut light) = model.solar_light {
            let slider = design::slider(
                ui,
                egui::Slider::new(&mut light, 0..=u8::MAX)
                    .text(t!("settings-solar-light-slider"))
                    .show_value(false),
            );
            focus_ring(ui, &slider);
            if slider.changed() {
                edits.push(SettingsEdit::SolarLight(light));
            }
            ui.label(text::help(t!("settings-solar-light-help")));
            design::divider(ui, space::SM);
        }
        if model.hotkeys.is_some() {
            ui.label(RichText::new(t!("settings-hotkeys-help")).weak());
            self.controls.show_note(ui);
            ui.separator();
            self.controls.hotkeys(ui, model.hotkeys.unwrap_or_default());
        }
    }

    fn draw_cartridge_section(
        &mut self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        edits: &mut Vec<SettingsEdit>,
        changes: &mut Vec<SettingsChange>,
    ) {
        if let (Some(page), Some((game, _))) = (model.cartridge, self.game()) {
            if let Some((modem, inserted)) = &page.xband {
                xband_pair(ui, modem, inserted, edits);
            } else if page.x32cd_pro.is_some() || page.pcb.is_some() {
                disc_cartridge_section(ui, page, game, edits);
            } else {
                cartridge_page(ui, page, game, edits, changes);
            }
            if let Some(pro) = &page.pro {
                pro_section(ui, pro, game, edits);
            }
        }
    }

    fn show_in_general(&self, model: &SettingsModel<'_>, option: &OptionDef) -> bool {
        // On global settings, guest_diagnostics lives under Folders → Diagnostics.
        if self.game().is_none()
            && model.guest_diagnostics.is_some()
            && option.key == model.guest_diagnostics.map_or("", |def| def.key.as_str())
        {
            return false;
        }
        option_tab(option) == SettingsTab::General
    }

    fn visible_options<'a>(
        &self,
        model: &'a SettingsModel<'_>,
        tab: SettingsTab,
    ) -> Vec<&'a OptionDef> {
        let overrides = self.game().and_then(|(key, _)| model.per_game.get(key));
        model
            .options
            .schema()
            .iter()
            .filter(|option| {
                if tab == SettingsTab::General {
                    self.show_in_general(model, option)
                } else if tab == SettingsTab::Audio
                    && model.show_enhanced_psg
                    && option.key == top_host_api::ENHANCED_PSG_KEY
                {
                    false
                } else {
                    option_tab(option) == tab
                }
            })
            .filter(|option| self.option_visible(model, option, overrides))
            .collect()
    }

    fn available_tabs(&self, model: &SettingsModel<'_>) -> Vec<SettingsTab> {
        let mut tabs = Vec::new();
        let has_general = (self.game().is_some() && model.cartridge.is_some())
            || (self.game().is_none() && model.bios.is_some_and(|bios| !bios.rows.is_empty()))
            || self.execution.is_some()
            || model.system_note.is_some()
            || model.ngcd_card_prep.is_some()
            || !self.visible_options(model, SettingsTab::General).is_empty();
        if has_general {
            tabs.push(SettingsTab::General);
        }
        let has_controls = model.controls.is_some_and(|c| {
            !c.ports.is_empty() || !c.options.is_empty() || !c.catalog.choices.is_empty()
        }) || !self
            .visible_options(model, SettingsTab::Controls)
            .is_empty();
        if has_controls {
            tabs.push(SettingsTab::Controls);
        }
        if self.has_game_hdr(model) || !self.visible_options(model, SettingsTab::Video).is_empty() {
            tabs.push(SettingsTab::Video);
        }
        if model.show_enhanced_psg || !self.visible_options(model, SettingsTab::Audio).is_empty() {
            tabs.push(SettingsTab::Audio);
        }
        tabs
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_system_tabs(
        &mut self,
        ui: &mut Ui,
        system: System,
        model: &SettingsModel<'_>,
        edits: &mut Vec<SettingsEdit>,
        changes: &mut Vec<SettingsChange>,
        mut last_system_tabs: Option<&mut BTreeMap<System, SettingsTab>>,
        last_tab: &mut SettingsTab,
    ) {
        let tabs = self.available_tabs(model);
        if tabs.is_empty() {
            ui.label(RichText::new(t!("settings-page-empty")).strong());
            return;
        }
        if !tabs.contains(&self.tab) {
            self.tab = tabs[0];
        }
        ui.horizontal_wrapped(|ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                n.set_role(Role::TabList);
                n.set_label(t!("settings-system-tabs", system = system.info().short));
            });
            for tab in &tabs {
                let selected = self.tab == *tab;
                let response = ui.add(
                    Button::new(tab.display_label())
                        .min_size(vec2(72., size::CONTROL))
                        .frame_when_inactive(selected)
                        .selected(selected),
                );
                if selected && self.game().is_some() && self.first_pass && !ui.is_sizing_pass() {
                    response.request_focus();
                    self.first_pass = false;
                }
                ui.ctx().accesskit_node_builder(response.id, |n| {
                    n.set_role(Role::Tab);
                    n.set_selected(selected);
                });
                focus_ring(ui, &response);
                let clicked = response.clicked();
                if clicked {
                    response.request_focus();
                }
                if clicked && self.tab != *tab {
                    self.controls.leave();
                    self.tab = *tab;
                    self.focus_bios = false;
                    *last_tab = *tab;
                    if let Some(map) = last_system_tabs.as_deref_mut() {
                        map.insert(system, *tab);
                    }
                }
            }
        });
        design::divider(ui, space::SM);

        if self.tab != SettingsTab::Controls {
            self.controls.leave();
        }
        match self.tab {
            SettingsTab::General => self.draw_general_tab(ui, system, model, edits, changes),
            SettingsTab::Controls => {
                Self::controls_notes(ui, system, model);
                self.controls_page(ui, model, edits, changes);
            }
            SettingsTab::Video => {
                self.draw_schema_tab(ui, system, model, SettingsTab::Video, changes);
                self.draw_game_hdr(ui, model, edits);
            }
            SettingsTab::Audio => {
                if model.show_enhanced_psg {
                    self.enhanced_psg_options(ui, model, changes);
                }
                self.draw_schema_tab(ui, system, model, SettingsTab::Audio, changes);
            }
        }
    }

    fn controls_notes(ui: &mut Ui, system: System, model: &SettingsModel<'_>) {
        if let Some(note) = model.shared_controls_note {
            ui.label(text::help(note));
            ui.add_space(space::XS);
        }
        if system == System::Odyssey {
            ui.label(text::help(t!("settings-odyssey-controls")));
            ui.add_space(space::XS);
        }
    }

    #[allow(clippy::too_many_lines)] // General tab sections in order (BIOS, console, run-ahead, workarounds).
    fn draw_general_tab(
        &mut self,
        ui: &mut Ui,
        system: System,
        model: &SettingsModel<'_>,
        edits: &mut Vec<SettingsEdit>,
        changes: &mut Vec<SettingsChange>,
    ) {
        let mut wrote_section = false;
        if self.game().is_some() && model.cartridge.is_some() {
            self.draw_cartridge_section(ui, model, edits, changes);
            wrote_section = true;
        }
        if self.game().is_none()
            && let Some(bios) = model.bios
            && !bios.rows.is_empty()
        {
            if wrote_section {
                design::divider(ui, space::SM);
            }
            let focus = self.focus_bios && !ui.is_sizing_pass();
            bios::draw_rows(ui, bios, focus, edits);
            if focus {
                self.focus_bios = false;
            }
            wrote_section = true;
        }

        let category_desc = model
            .options
            .categories()
            .iter()
            .find(|c| c.key == "general")
            .map(|c| c.description.as_str())
            .filter(|d| !d.is_empty() && !d.eq_ignore_ascii_case("general"));

        let rows = self.visible_options(model, SettingsTab::General);
        let (hacks, general): (Vec<_>, Vec<_>) = rows
            .into_iter()
            .partition(|option| option.category.as_deref() == Some("hacks"));
        let (run_ahead, console): (Vec<_>, Vec<_>) = general
            .into_iter()
            .partition(|option| is_run_ahead_key(&option.key));
        // Purist and developer options leave the main list for the
        // "Show advanced options" fold (UX-A5).
        let (advanced, console): (Vec<_>, Vec<_>) = console
            .into_iter()
            .partition(|option| is_advanced_option(&option.key));

        let overrides = self.game().and_then(|(key, _)| model.per_game.get(key));
        if model.integrity_mode
            && console
                .iter()
                .chain(&run_ahead)
                .chain(&advanced)
                .chain(&hacks)
                .any(|o| !o.allowed_in_integrity_mode())
        {
            ui.label(integrity_note());
        }

        if category_desc.is_some()
            || self.execution.is_some()
            || model.system_note.is_some()
            || model.shared_console_note.is_some()
            || (system == System::NeoGeoCd && model.ngcd_card_prep.is_some())
            || !console.is_empty()
            || !run_ahead.is_empty()
            || !advanced.is_empty()
        {
            if wrote_section {
                design::divider(ui, space::SM);
            }
            ui.label(text::label(t!("settings-console-heading")));
            if let Some(page) = &self.execution
                && page.page == system
            {
                page.show(ui, edits);
            }
            if let Some(desc) = category_desc {
                ui.label(RichText::new(desc).weak());
            }
            if let Some(note) = model.system_note {
                ui.label(RichText::new(note).color(ui.visuals().warn_fg_color));
            }
            if system == System::Tdo && ui.button(t!("tdo-nvram")).clicked() {
                edits.push(SettingsEdit::OpenTdoNvram);
            }
            if matches!(system, System::Jaguar | System::JaguarCd)
                && ui.button(t!("jag-saves-open")).clicked()
            {
                edits.push(SettingsEdit::OpenJagSaves);
            }
            if system == System::NeoGeoCd
                && let Some(prep) = model.ngcd_card_prep
            {
                ngcd_card_prep_section(ui, prep, edits);
            }
            if let Some(note) = model.shared_console_note {
                ui.label(text::help(note));
            }
            if self.game().is_some()
                && overrides.is_none_or(BTreeMap::is_empty)
                && (!console.is_empty() || !run_ahead.is_empty() || !advanced.is_empty())
            {
                ui.label(RichText::new(t!("settings-game-uses-global")).weak());
            }
            for option in console.into_iter().chain(run_ahead) {
                design::divider(ui, space::SM);
                self.option_row(ui, model, option, changes);
            }
            if !advanced.is_empty() {
                design::divider(ui, space::SM);
                self.advanced_fold(ui, system, SettingsTab::General, model, &advanced, changes);
            }
            wrote_section = true;
        }

        if !hacks.is_empty() {
            if wrote_section {
                design::divider(ui, space::SM);
            }
            // Folded in the Player view, open in the Developer view. The
            // view is part of the id, so switching it applies the default.
            CollapsingHeader::new(option_text::category_label("hacks", "Accuracy workarounds"))
                .id_salt(("accuracy workarounds", system, model.audience))
                .default_open(model.audience.is_developer())
                .show(ui, |ui| {
                    for (index, option) in hacks.iter().enumerate() {
                        if index > 0 {
                            design::divider(ui, space::SM);
                        }
                        self.option_row(ui, model, option, changes);
                    }
                });
        }
    }

    /// The "Show advanced options" fold of one system tab (UX-A5): closed
    /// in the Player view, open in the Developer view. The view is part of
    /// the id, so switching it applies that default; every option inside
    /// stays reachable in both views.
    fn advanced_fold(
        &self,
        ui: &mut Ui,
        system: System,
        tab: SettingsTab,
        model: &SettingsModel<'_>,
        options: &[&OptionDef],
        changes: &mut Vec<SettingsChange>,
    ) {
        CollapsingHeader::new(top_i18n::t!("settings-show-advanced"))
            .id_salt(("advanced options", system, tab, model.audience))
            .default_open(model.audience.is_developer())
            .show(ui, |ui| {
                for (index, option) in options.iter().enumerate() {
                    if index > 0 {
                        design::divider(ui, space::SM);
                    }
                    self.option_row(ui, model, option, changes);
                }
            });
    }

    fn draw_schema_tab(
        &self,
        ui: &mut Ui,
        system: System,
        model: &SettingsModel<'_>,
        tab: SettingsTab,
        changes: &mut Vec<SettingsChange>,
    ) {
        let overrides = self.game().and_then(|(key, _)| model.per_game.get(key));
        let rows = self.visible_options(model, tab);
        let has_hdr = tab == SettingsTab::Video && self.has_game_hdr(model);
        if rows.is_empty() {
            if !has_hdr && (tab != SettingsTab::Audio || !model.show_enhanced_psg) {
                ui.label(RichText::new(t!("settings-page-empty")).strong());
            }
            return;
        }
        if self.game().is_some() && overrides.is_none_or(BTreeMap::is_empty) {
            ui.label(RichText::new(t!("settings-game-uses-global")).weak());
        }
        if model.integrity_mode && rows.iter().any(|o| !o.allowed_in_integrity_mode()) {
            ui.label(integrity_note());
        }
        let (advanced, basic): (Vec<_>, Vec<_>) = rows
            .into_iter()
            .partition(|option| is_advanced_option(&option.key));
        for (index, option) in basic.iter().enumerate() {
            if index > 0 || (tab == SettingsTab::Audio && model.show_enhanced_psg) {
                design::divider(ui, space::SM);
            }
            self.option_row(ui, model, option, changes);
        }
        if !advanced.is_empty() {
            if !basic.is_empty() || (tab == SettingsTab::Audio && model.show_enhanced_psg) {
                design::divider(ui, space::SM);
            }
            self.advanced_fold(ui, system, tab, model, &advanced, changes);
        }
        if has_hdr {
            design::divider(ui, space::SM);
        }
    }

    /// Both ports: each one's device row, then its bindings. A game's page
    /// inherits each row from the global one until it is changed there.
    #[allow(clippy::too_many_lines)] // Keep each device’s settings beside its input instructions.
    fn controls_page(
        &mut self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        edits: &mut Vec<SettingsEdit>,
        changes: &mut Vec<SettingsChange>,
    ) {
        let Some(page) = model.controls else {
            // Hosts without controller-binding state still configure port devices.
            let rows = self.visible_options(model, SettingsTab::Controls);
            for (index, option) in rows.iter().enumerate() {
                if index > 0 {
                    design::divider(ui, space::SM);
                }
                self.option_row(ui, model, option, changes);
            }
            return;
        };
        let game = self.game().is_some();
        ui.label(
            RichText::new(if game {
                t!("settings-controls-help-game")
            } else {
                t!("settings-controls-help")
            })
            .weak(),
        );
        if game {
            // The game's own rows, or its own device on a port.
            let devices = self.game().and_then(|(key, _)| model.per_game.get(key));
            let own = devices.is_some_and(|d| {
                d.contains_key("md_gun_crosshair")
                    || d.contains_key("md_gun_shot_marker")
                    || d.keys().any(|key| key.starts_with("input."))
            }) || page.ports.iter().any(|port| {
                port.rows.iter().any(|row| row.overrides.is_some())
                    || port
                        .device
                        .as_ref()
                        .is_some_and(|device| devices.is_some_and(|d| d.contains_key(device)))
            }) || page
                .keys
                .iter()
                .any(|section| section.rows.iter().any(|row| row.overrides.is_some()));
            let reset = ui.add_enabled(own, Button::new(t!("settings-controls-reset-game")));
            focus_ring(ui, &reset);
            if reset.clicked() {
                self.controls.leave();
                edits.push(SettingsEdit::Binding(BindingEdit::ResetGame));
            }
        }
        self.controls.show_note(ui);
        self.controls.test_mode(ui);
        if let Some(conflict) = &page.conflict {
            controls::conflict(ui, conflict, edits);
        }
        for option in &page.options {
            if !page
                .ports
                .iter()
                .any(|port| port.device.as_ref() == Some(&option.key))
            {
                self.option_row(ui, model, option, changes);
            }
        }
        let players = &page.players;
        for (index, port) in page.ports.iter().enumerate() {
            ui.add_space(8.);
            ui.label(
                RichText::new(&port.title)
                    .font(text::semibold(text::MD))
                    .color(design::DARK.strong),
            );
            // The console port's own device, then the player's card: its
            // controller and the peripheral it configures. A chosen
            // peripheral's rows replace the port's own.
            let device = port.device.as_ref().and_then(|key| {
                page.options
                    .iter()
                    .chain(model.options.schema())
                    .find(|option| &option.key == key)
            });
            if let Some(option) = device {
                self.option_row(ui, model, option, changes);
            }
            let card = players.iter().position(|card| card.port == index);
            let peripheral = page
                .catalog
                .selected
                .as_ref()
                .filter(|_| card.is_some() && page.catalog.port == index);
            if let Some(at) = card {
                let swap_with = (players.len() > 1).then(|| players[(at + 1) % players.len()].port);
                let shown = peripheral.map_or((index, port.rows.as_slice()), |selected| {
                    (PROFILE_BINDINGS, selected.rows.as_slice())
                });
                self.controls
                    .player_header(ui, &players[at], swap_with, shown, edits);
                self.controls
                    .peripheral_picker(ui, index, &page.catalog, edits);
            }
            vibration::show(
                ui,
                (index, &port.title),
                &page.vibration,
                game,
                &mut self.controls.vibration,
                edits,
            );
            if let Some(selected) = peripheral {
                let has_controls = !selected.rows.is_empty();
                if has_controls {
                    controls::how_to_use(
                        ui,
                        &HowToUse::from_rows(&selected.title, &selected.rows, Vec::new()),
                    );
                    self.controls
                        .guided_panel(ui, PROFILE_BINDINGS, &selected.rows);
                    self.controls
                        .port(ui, PROFILE_BINDINGS, selected, game, edits);
                }
                if let Some(keys) = page
                    .keys
                    .iter()
                    .find(|section| section.port == PROFILE_BINDINGS)
                {
                    self.controls.keys_section(
                        ui,
                        &selected.title,
                        keys,
                        (game, has_controls),
                        edits,
                    );
                }
                continue;
            }
            let custom = self.game().and_then(|(key, _)| model.per_game.get(key));
            let selected = device.and_then(|option| {
                choice(
                    option,
                    custom
                        .and_then(|values| values.get(&option.key))
                        .map(String::as_str),
                )
                .or_else(|| global_choice(model, option))
            });
            let key = selected.map(|value| value.key.as_str());
            // The "How to use" card's fixed facts for the port's device.
            let mut notes: Vec<String> = Vec::new();
            match key {
                Some("sega-mouse") => notes.push(t!("settings-howto-sega-mouse")),
                Some("mega-mouse") => notes.push(t!("settings-howto-mega-mouse")),
                Some("saturn-keyboard" | "ps2-low" | "ps2-high" | "xband-keyboard") => {
                    notes.push(t!("settings-howto-keyboard"));
                }
                _ => {}
            }
            let gun = index == 1 && matches!(key, Some("menacer" | "justifier" | "justifiers"));
            if gun {
                for key in ["md_gun_crosshair", "md_gun_shot_marker"] {
                    if let Some(option) = model.options.schema().iter().find(|o| o.key == key) {
                        self.option_row(ui, model, option, changes);
                    }
                }
                notes.push(t!("settings-howto-gun-aim"));
                if key == Some("menacer") {
                    notes.push(t!("settings-howto-menacer"));
                } else {
                    notes.push(t!("settings-howto-justifier"));
                    let unbound = t!("settings-howto-unbound");
                    let reload = model
                        .hotkeys
                        .and_then(|rows| rows.get(crate::shell::Hotkey::JustifierReload as usize))
                        .and_then(|row| row.key.as_deref())
                        .unwrap_or(&unbound);
                    notes.push(t!("settings-howto-justifier-reload", key = reload));
                }
                notes.push(t!("settings-howto-gun-fixed"));
                if key == Some("justifiers") {
                    notes.push(t!("settings-howto-justifiers"));
                }
            } else {
                match key {
                    Some("phaser") => notes.push(t!("settings-howto-phaser")),
                    Some("sports-pad") => {
                        notes.push(t!("settings-howto-sports-pad"));
                        notes.push(t!("shell-mouse-capture-help"));
                    }
                    Some("paddle") => notes.push(t!("settings-howto-paddle")),
                    _ => {}
                }
            }
            let port_keys = page.keys.iter().find(|section| section.port == index);
            let can_bind = !gun && !matches!(key, Some("phaser" | "paddle"));
            let rows_shown = can_bind && !port.rows.is_empty();
            if !notes.is_empty() {
                let name = selected.map_or(port.title.as_str(), |value| value.label.as_str());
                let rows: &[BindingRow] = if rows_shown { &port.rows } else { &[] };
                controls::how_to_use(ui, &HowToUse::from_rows(name, rows, notes));
            }
            if rows_shown {
                self.controls.guided_panel(ui, index, &port.rows);
                self.controls.port(ui, index, port, game, edits);
            }
            if can_bind && let Some(keys) = port_keys {
                self.controls
                    .keys_section(ui, &port.title, keys, (game, rows_shown), edits);
            }
        }
        self.controls.finish_rows(ui);
    }

    fn option_visible(
        &self,
        model: &SettingsModel<'_>,
        option: &OptionDef,
        overrides: Option<&BTreeMap<String, String>>,
    ) -> bool {
        if option.key == top_host_api::X32_FAST_CARTRIDGE_ROM_KEY && self.game().is_none() {
            return false;
        }
        if option.key == top_host_api::SVP_CLOCK_KEY
            && (self.game().is_none()
                || !model
                    .cartridge
                    .is_some_and(|page| page.coprocessor == Some(CartridgeCoprocessor::Svp)))
        {
            return false;
        }
        model
            .options
            .visible_when(&option.key)
            .is_none_or(|(parent, values)| {
                model
                    .options
                    .schema()
                    .iter()
                    .find(|def| def.key == parent)
                    .is_some_and(|def| {
                        let local = overrides.and_then(|m| m.get(parent)).map(String::as_str);
                        // A row under a hidden parent is hidden too.
                        self.option_visible(model, def, overrides)
                            && choice(def, local)
                                .or_else(|| global_choice(model, def))
                                .is_some_and(|v| values.split('|').any(|value| v.key == value))
                    })
            })
    }

    /// One schema option's row, in the global or the game's layer.
    fn option_row(
        &self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        option: &OptionDef,
        changes: &mut Vec<SettingsChange>,
    ) {
        let overrides = self.game().and_then(|(key, _)| model.per_game.get(key));
        let global = model.global.get(&option.key).map(String::as_str);
        let custom = overrides
            .and_then(|values| values.get(&option.key))
            .map(String::as_str);
        if option.key == top_host_api::X32_FAST_CARTRIDGE_ROM_KEY {
            let mut checked = custom == Some("on");
            let locked = model.integrity_mode && !option.allowed_in_integrity_mode();
            let label = option_text::option_label(Some(model.options), option);
            let help = option_text::option_help(Some(model.options), option).unwrap_or_default();
            let response = ui.add_enabled(!locked, Checkbox::new(&mut checked, label));
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(if locked { locked_why() } else { help.clone() });
            });
            focus_ring(ui, &response);
            ui.label(text::help(help));
            if response.changed() {
                changes.push(self.change(
                    model,
                    option,
                    Some(if checked { "on" } else { "off" }.into()),
                ));
            }
            return;
        }
        let current = if option.key == top_host_api::JAG_EXECUTION_PROFILE_KEY {
            // Jaguar applies an explicit unsupported value as Exact at launch.
            choice(option, custom.or(global)).or_else(|| choice(option, Some(&option.default)))
        } else {
            choice(option, custom).or_else(|| global_choice(model, option))
        };
        if let Some(edit) = ui
            .push_id(&option.key, |ui| {
                self.row(ui, model, option, current, custom, global)
            })
            .inner
        {
            let value = match edit {
                RowEdit::Inherit => None,
                RowEdit::Set(value) => Some(value),
            };
            let seeds = current
                .zip(value.as_deref())
                .map(|(from, to)| model.options.dependent_edits(&option.key, &from.key, to))
                .unwrap_or_default();
            changes.push(self.change(model, option, value));
            for (key, seed) in seeds {
                if let Some(def) = model.options.schema().iter().find(|def| def.key == key) {
                    changes.push(self.change(model, def, Some(seed)));
                }
            }
        }
    }

    #[allow(clippy::too_many_lines)] // Keep the label, value, source and inherit toggle of one row together.
    fn row(
        &self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        option: &OptionDef,
        current: Option<&OptionValue>,
        custom: Option<&str>,
        global: Option<&str>,
    ) -> Option<RowEdit> {
        let locked = model.integrity_mode && !option.allowed_in_integrity_mode();
        let reason = if locked {
            Some(locked_note())
        } else if option.values.is_empty() {
            Some(t!("settings-no-choices"))
        } else if option.values.len() == 1 {
            Some(t!("settings-one-choice"))
        } else {
            None
        };
        let help = help_line(model, option, custom.is_some());
        let label = option_text::option_label(Some(model.options), option);
        let why = locked_why();
        let description = if locked {
            why.as_str()
        } else {
            reason.as_deref().unwrap_or(&help)
        };
        let mut edit = None;
        let value_width = (ui.available_width() - 8.).clamp(0., 200.);
        let source_width = 100.;
        let label_width = ui.available_width()
            - value_width
            - if self.game().is_some() {
                source_width
            } else {
                0.
            }
            - 2. * ui.spacing().item_spacing.x;
        let draw = |ui: &mut Ui| {
            let heading = ui
                .allocate_ui_with_layout(
                    vec2(label_width.max(0.), size::CONTROL),
                    Layout::top_down(Align::Min),
                    |ui| {
                        if label_width >= 110. {
                            ui.set_width(label_width);
                            // The name's first line sits on the control's
                            // centre line.
                            ui.add_space(space::SM);
                        }
                        ui.label(text::label(&label))
                    },
                )
                .inner;
            let (response, selected) = ui
                .add_enabled_ui(reason.is_none(), |ui| {
                    value_picker(
                        ui,
                        Some(model.options),
                        option,
                        current,
                        value_width,
                        self.game().is_some() && custom.is_none(),
                    )
                })
                .inner;
            let response = response.labelled_by(heading.id);
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(description);
            });
            focus_ring(ui, &response);
            edit = selected.map(RowEdit::Set);
            if self.game().is_some() {
                let inherit_reason = reason
                    .as_ref()
                    .filter(|_| locked || (custom.is_none() && current.is_none()));
                if let Some(inherit) = use_global(
                    ui,
                    &label,
                    custom.is_none(),
                    inherit_reason.map(|_| description),
                ) {
                    edit = if inherit {
                        Some(RowEdit::Inherit)
                    } else {
                        current.map(|v| RowEdit::Set(v.key.clone()))
                    };
                }
            }
        };
        if label_width >= 110. {
            ui.horizontal_top(draw);
        } else {
            ui.vertical(draw);
        }
        ui.label(text::help(help));
        if let Some(reason) = reason {
            ui.label(reason);
        }
        if let Some(saved) = custom
            .or(global)
            .filter(|v| choice(option, Some(v)).is_none())
        {
            ui.label(if let Some(used) = current {
                top_i18n::t!(
                    "settings-saved-value-unavailable-used",
                    saved = saved,
                    used = option_text::value_label(Some(model.options), option, used)
                )
            } else {
                top_i18n::t!("settings-saved-value-unavailable", saved = saved)
            });
        }
        edit
    }

    fn change(
        &self,
        model: &SettingsModel<'_>,
        option: &OptionDef,
        value: Option<String>,
    ) -> SettingsChange {
        let game = self.game().map(|(key, _)| key.clone());
        let apply = if option.takes_effect_on_load {
            ApplySetting::NextStart
        } else if let Some(key) = model.running_game
            && game.as_deref().is_none_or(|game| game == key)
            && (game.is_some()
                || model
                    .running_options
                    .is_none_or(|running| running.schema().iter().any(|def| def.key == option.key)))
        {
            let previous_global = global_choice(model, option);
            let running_override = choice(
                option,
                model
                    .per_game
                    .get(key)
                    .and_then(|m| m.get(&option.key))
                    .map(String::as_str),
            );
            let before = running_override.or(previous_global);
            let after = if game.is_some() {
                choice(option, value.as_deref()).or(previous_global)
            } else {
                running_override.or_else(|| choice(option, value.as_deref()))
            };
            if let Some(after) = after.filter(|after| {
                Some(*after) != before
                    || (port_option(&option.key) && (game.is_some() || running_override.is_none()))
            }) {
                let event = HostEvent {
                    at: None,
                    kind: HostEventKind::Option {
                        key: option.key.clone(),
                        value: after.key.clone(),
                    },
                };
                if option.enhancement == Some(EnhancementClass::FinalPresentation) {
                    ApplySetting::FinalPresentation(event)
                } else {
                    ApplySetting::Live(event)
                }
            } else {
                ApplySetting::Stored
            }
        } else {
            ApplySetting::Stored
        };
        SettingsChange {
            game,
            key: option.key.clone(),
            value,
            apply,
        }
    }
}

struct HostedRowContext<'m, 'a> {
    model: &'m SettingsModel<'a>,
    option: &'m OptionDef,
    current: Option<&'m OptionValue>,
    custom: Option<&'m str>,
    global: Option<&'m str>,
    locked: bool,
    reason: Option<&'m str>,
    help: Option<&'m str>,
    label: &'m str,
    description: &'m str,
}

fn hosted_option_control(ui: &mut Ui, row: &HostedRowContext<'_, '_>) -> Option<RowEdit> {
    let mut edit = None;
    let value_width = (ui.available_width() - 8.).clamp(0., 220.);
    let reset_width = if row.custom.is_some() { 76. } else { 0. };
    let label_width =
        ui.available_width() - value_width - reset_width - 2. * ui.spacing().item_spacing.x;
    let draw = |ui: &mut Ui| {
        let heading = ui
            .allocate_ui_with_layout(
                vec2(label_width.max(0.), size::CONTROL),
                Layout::top_down(Align::Min),
                |ui| {
                    if label_width >= 110. {
                        ui.set_width(label_width);
                        ui.add_space(space::SM);
                    }
                    ui.label(text::label(row.label))
                },
            )
            .inner;
        let (response, selected) = ui
            .add_enabled_ui(row.reason.is_none(), |ui| {
                value_picker(
                    ui,
                    Some(row.model.options),
                    row.option,
                    row.current,
                    value_width,
                    row.custom.is_none(),
                )
            })
            .inner;
        let response = response.labelled_by(heading.id);
        if !row.description.is_empty() {
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(row.description);
            });
        }
        focus_ring(ui, &response);
        if let Some(value) = selected {
            edit = Some(RowEdit::Set(value));
        }
        if row.custom.is_some() {
            let reset_label = t!("settings-libretro-option-reset");
            let reset =
                ui.add_enabled(!row.locked, design::Button::secondary(&reset_label).small());
            ui.ctx().accesskit_node_builder(reset.id, |node| {
                node.set_label(t!("settings-libretro-option-reset-for", option = row.label));
            });
            focus_ring(ui, &reset);
            if reset.clicked() {
                edit = Some(RowEdit::Inherit);
            }
        }
    };
    if label_width >= 110. {
        ui.horizontal_top(draw);
    } else {
        ui.vertical(draw);
    }
    edit
}

fn hosted_option_notes(ui: &mut Ui, row: &HostedRowContext<'_, '_>) {
    if let Some(help) = row.help {
        ui.label(text::help(help));
    }
    if let Some(default) = choice(row.option, Some(&row.option.default)) {
        let default_label = option_text::value_label(Some(row.model.options), row.option, default);
        ui.label(text::help(t!(
            "settings-libretro-option-default",
            value = default_label.as_str()
        )));
    }
    if let Some(reason) = row.reason {
        ui.label(reason);
    }
    if let Some(saved) = row
        .custom
        .or(row.global)
        .filter(|v| choice(row.option, Some(v)).is_none())
    {
        ui.label(if let Some(used) = row.current {
            t!(
                "settings-saved-value-unavailable-used",
                saved = saved,
                used = option_text::value_label(Some(row.model.options), row.option, used)
            )
        } else {
            t!("settings-saved-value-unavailable", saved = saved)
        });
    }
}

fn ngcd_card_prep_section(ui: &mut Ui, prep: NgcdCardPrepPage, edits: &mut Vec<SettingsEdit>) {
    ui.add_space(space::XS);
    let enabled = !prep.busy && !prep.blocked_by_running_game;
    let label = t!("settings-ngcd-prepare-card");
    let button = ui.add_enabled(enabled, Button::new(&label));
    focus_ring(ui, &button);
    if button.clicked() {
        edits.push(SettingsEdit::PrepareNgcdUniverseCard);
    }
    let help = if prep.busy {
        t!("settings-ngcd-prepare-card-busy")
    } else if prep.blocked_by_running_game {
        t!("settings-ngcd-prepare-card-blocked")
    } else {
        t!("settings-ngcd-prepare-card-help")
    };
    ui.label(text::help(&help));
}

/// A game's Cartridge page: the board in use, and the menu that chooses it.
fn mdplus_section(
    ui: &mut Ui,
    pack: &str,
    firmware: &str,
    game: &str,
    edits: &mut Vec<SettingsEdit>,
) {
    let label = if firmware.is_empty() {
        t!("settings-mdplus-title", device = "Mega EverDrive PRO")
    } else {
        t!("settings-mdplus-title", device = "MegaSD")
    };
    ui.label(RichText::new(label).strong());
    ui.label(pack);
    ui.horizontal(|ui| {
        for (label, action) in [
            ("settings-mdplus-choose", "choose"),
            ("settings-mdplus-off", "off"),
            ("settings-mdplus-ask", "ask"),
        ] {
            if (action != "ask" || !firmware.is_empty()) && ui.button(t!(label)).clicked() {
                edits.push(SettingsEdit::MdPlus {
                    game: game.into(),
                    action: action.into(),
                });
            }
        }
    });
    if !firmware.is_empty() {
        ui.add_enabled_ui(pack != "MD+ music is off.", |ui| {
            ui.horizontal(|ui| {
                ui.label(t!("settings-mdplus-firmware"));
                for version in ["1.03", "1.04"] {
                    let response = ui.selectable_label(firmware == version, version);
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            ui.is_enabled(),
                            firmware == version,
                            t!("settings-mdplus-firmware-version", version = version),
                        )
                    });
                    if response.clicked() {
                        edits.push(SettingsEdit::MdPlus {
                            game: game.into(),
                            action: version.into(),
                        });
                    }
                }
            });
        });
    }
    ui.label(RichText::new(ApplyTiming::NextStart.sentence()).weak());
    ui.separator();
}

#[allow(clippy::too_many_lines)] // One page: system, options, then the board menu.
fn cartridge_page(
    ui: &mut Ui,
    page: &CartridgePage,
    game: &str,
    edits: &mut Vec<SettingsEdit>,
    changes: &mut Vec<SettingsChange>,
) {
    ui.label(text::title(t!("settings-cartridge-heading")));
    if let Some((pack, firmware)) = &page.mdplus {
        mdplus_section(ui, pack, firmware, game, edits);
    }
    if let Some(system) = &page.system {
        cartridge_system(ui, system, game, edits);
        for (option, value) in &page.launch_options {
            let current =
                choice(option, value.as_deref()).or_else(|| choice(option, Some(&option.default)));
            ui.horizontal(|ui| {
                let label = ui.label(option_text::option_label(None, option));
                let width = (ui.available_width() - 8.).clamp(0., 320.);
                let (response, picked) = ui
                    .push_id(&option.key, |ui| {
                        value_picker(ui, None, option, current, width, false)
                    })
                    .inner;
                focus_ring(ui, &response.labelled_by(label.id));
                if let Some(value) = picked {
                    changes.push(SettingsChange {
                        game: Some(game.to_owned()),
                        key: option.key.clone(),
                        value: Some(value),
                        apply: ApplySetting::NextStart,
                    });
                }
            });
        }
        if page.choices.is_empty() {
            ui.label(RichText::new(ApplyTiming::NextStart.sentence()).weak());
            return;
        }
        ui.separator();
    }
    ui.label(
        RichText::new(if page.neogeo_board {
            t!("settings-cartridge-help-neogeo")
        } else if page.a2600_scheme {
            t!("settings-cartridge-help-a2600")
        } else if page.a7800 {
            t!("settings-cartridge-help-a7800")
        } else if page.a5200_cartridge {
            t!("settings-cartridge-help-a5200")
        } else if page.sms_family {
            t!("settings-cartridge-help-sms")
        } else {
            t!("settings-cartridge-help")
        })
        .weak(),
    );
    ui.separator();
    let in_use = RichText::new(&page.in_use);
    let in_use = ui.label(if page.problem {
        in_use.color(ui.visuals().warn_fg_color)
    } else {
        in_use.strong()
    });
    ui.ctx().accesskit_node_builder(in_use.id, |node| {
        node.set_live(egui::accesskit::Live::Polite);
    });
    ui.add_space(6.);
    let option = OptionDef {
        key: "cartridge_board".into(),
        label: t!("settings-cartridge-board"),
        description: String::new(),
        category: None,
        values: page
            .choices
            .iter()
            .map(|(key, label)| OptionValue {
                key: key.clone(),
                label: if key == "sg-tablet" {
                    format!("{label} · {}", t!("control-sg-tablet-pen"))
                } else {
                    label.clone()
                },
            })
            .collect(),
        default: page
            .choices
            .first()
            .map(|(key, _)| key.clone())
            .unwrap_or_default(),
        takes_effect_on_load: true,
        enhancement: None,
    };
    let current = choice(&option, Some(&page.selected)).or_else(|| option.values.first());
    ui.horizontal(|ui| {
        let label = ui.label(
            RichText::new(top_i18n::t!(
                "settings-cartridge-board-heading",
                kind = if page.neogeo_board {
                    "neogeo"
                } else if page.a2600_scheme {
                    "a2600"
                } else if page.a5200_cartridge {
                    "a5200"
                } else {
                    "cartridge"
                }
            ))
            .strong(),
        );
        let width = (ui.available_width() - 8.).clamp(0., 320.);
        let (response, picked) = ui
            .push_id("cartridge board", |ui| {
                value_picker(ui, None, &option, current, width, false)
            })
            .inner;
        let response = response.labelled_by(label.id);
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_description(page.in_use.as_str());
        });
        focus_ring(ui, &response);
        if let Some(choice) = picked {
            edits.push(SettingsEdit::CartridgeBoard {
                game: game.to_owned(),
                choice,
            });
        }
    });
    ui.label(RichText::new(ApplyTiming::NextStart.sentence()).weak());
}

fn xband_pair(ui: &mut Ui, modem: &str, inserted: &str, edits: &mut Vec<SettingsEdit>) {
    ui.label(text::title(t!("settings-cartridge-heading")));
    ui.label(text::label(t!("settings-xband-modem", modem = modem)));
    ui.label(text::label(t!("settings-xband-inserted", game = inserted)));
    ui.add_space(space::SM);
    let change_label = t!("settings-xband-change-game");
    let change = ui.add(design::Button::secondary(&change_label));
    focus_ring(ui, &change);
    if change.clicked() {
        edits.push(SettingsEdit::ChangeXbandGame);
    }
}

fn disc_cartridge_section(
    ui: &mut Ui,
    page: &CartridgePage,
    game: &str,
    edits: &mut Vec<SettingsEdit>,
) {
    ui.label(text::title(t!("settings-cartridge-heading")));
    ui.label(RichText::new(&page.in_use).strong());
    if let Some(pro) = page.x32cd_pro {
        let (label, choice) = if pro {
            (t!("settings-cartridge-standard-slot"), "auto")
        } else {
            (
                t!("settings-cartridge-everdrive-pro"),
                "mega-everdrive-pro-32x",
            )
        };
        if ui.button(label).clicked() {
            edits.push(SettingsEdit::CartridgeBoard {
                game: game.to_owned(),
                choice: choice.into(),
            });
        }
    }
    if let Some(pcb) = &page.pcb {
        pcb_section(ui, pcb, game, edits);
    }
}

fn pro_section(ui: &mut Ui, pro: &ProPage, game: &str, edits: &mut Vec<SettingsEdit>) {
    let mut send = |edit| {
        edits.push(SettingsEdit::Pro {
            game: game.to_owned(),
            edit,
        });
    };
    ui.separator();
    if let Some(ProBatteryPage {
        slot,
        mut protected,
    }) = pro.battery
    {
        let label = ui.label(RichText::new(t!("md-pro-battery")).strong());
        let mut selected = slot;
        let picker = egui::ComboBox::from_id_salt(("pro battery", game))
            .selected_text(slot.map_or_else(
                || t!("md-pro-slot-invalid"),
                |number| t!("settings-pcb-battery", number = number),
            ))
            .show_ui(ui, |ui| {
                for n in 1..=9 {
                    ui.selectable_value(
                        &mut selected,
                        Some(n),
                        t!("settings-pcb-battery", number = n),
                    );
                }
            });
        focus_ring(ui, &picker.response.labelled_by(label.id));
        if selected != slot
            && let Some(number) = selected
        {
            send(ProEdit::Slot(number));
        }
        let protect = ui.checkbox(&mut protected, t!("settings-pcb-write-protect"));
        focus_ring(ui, &protect);
        if protect.changed() {
            send(ProEdit::Protect(protected));
        }
        ui.label(text::help(t!("md-pro-battery-help")));
    }
    ui.label(RichText::new(t!("md-pro-sd")).strong());
    if let Some(folder) = &pro.folder {
        ui.label(folder);
    }
    if pro.inherited {
        ui.label(text::help(t!("md-pro-sd-fallback")));
    }
    ui.horizontal_wrapped(|ui| {
        let choose = ui.button(t!("md-pro-sd-choose"));
        focus_ring(ui, &choose);
        if choose.clicked() {
            send(ProEdit::Browse);
        }
        if !pro.inherited {
            let clear = ui.button(t!("md-pro-sd-clear"));
            focus_ring(ui, &clear);
            if clear.clicked() {
                send(ProEdit::Clear);
            }
        }
    });
    if let Some(problem) = &pro.problem {
        ui.colored_label(ui.visuals().warn_fg_color, problem);
    }
    ui.label(text::help(t!("md-pro-sd-help")));
    ui.label(RichText::new(ApplyTiming::NextStart.sentence()).weak());
}

fn pcb_section(ui: &mut Ui, pcb: &PcbPage, game: &str, edits: &mut Vec<SettingsEdit>) {
    let mut slot = pcb.slot;
    let mut protect = pcb.protected;
    let label = ui.label(t!("settings-pcb-title"));
    ui.label(RichText::new(t!("settings-pcb-help")).weak());
    let picker = egui::ComboBox::from_id_salt(("paged RAM cart", game))
        .selected_text(slot.map_or_else(
            || t!("settings-pcb-none"),
            |n| t!("settings-pcb-battery", number = n),
        ))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut slot, None, t!("settings-pcb-none"));
            for n in 1..=9 {
                ui.selectable_value(&mut slot, Some(n), t!("settings-pcb-battery", number = n));
            }
        });
    focus_ring(ui, &picker.response.labelled_by(label.id));
    if let Some(n) = pcb.slot {
        ui.checkbox(&mut protect, t!("settings-pcb-write-protect"));
        ui.label(if pcb.occupied {
            t!("settings-pcb-ready")
        } else {
            t!("settings-pcb-empty")
        });
        ui.add_enabled_ui(!pcb.mounted, |ui| {
            if pcb.occupied {
                ui.menu_button(t!("settings-pcb-clear"), |ui| {
                    ui.label(t!("settings-pcb-clear-shared", number = n));
                    if ui
                        .button(t!("settings-pcb-clear-confirm", number = n))
                        .clicked()
                    {
                        edits.push(SettingsEdit::PcbSlotFile {
                            slot: n,
                            clear: true,
                        });
                        ui.close();
                    }
                });
            } else if ui.button(t!("settings-pcb-create")).clicked() {
                edits.push(SettingsEdit::PcbSlotFile {
                    slot: n,
                    clear: false,
                });
            }
        });
    }
    if slot != pcb.slot || protect != pcb.protected {
        edits.push(SettingsEdit::PcbSelection {
            game: game.to_owned(),
            slot,
            protect,
        });
    }
    ui.label(RichText::new(t!("settings-pcb-applies")).weak());
}

fn cartridge_system(
    ui: &mut Ui,
    system: &CartridgeSystemPage,
    game: &str,
    edits: &mut Vec<SettingsEdit>,
) {
    let status = RichText::new(&system.status);
    let status = ui.label(if system.problem {
        status.color(ui.visuals().warn_fg_color)
    } else {
        status.strong()
    });
    ui.ctx().accesskit_node_builder(status.id, |node| {
        node.set_live(egui::accesskit::Live::Polite);
    });
    let option = OptionDef {
        key: "cartridge_system".into(),
        label: t!("settings-cartridge-system"),
        description: String::new(),
        category: None,
        values: system
            .choices
            .iter()
            .map(|&(key, label)| OptionValue {
                key: key.into(),
                label: label.into(),
            })
            .collect(),
        default: "auto".into(),
        takes_effect_on_load: true,
        enhancement: None,
    };
    let current = choice(&option, Some(&system.selected)).or_else(|| option.values.first());
    ui.horizontal(|ui| {
        let label = ui.label(RichText::new(top_i18n::t!("settings-cartridge-system")).strong());
        let width = (ui.available_width() - 8.).clamp(0., 320.);
        let (response, picked) = ui
            .push_id("cartridge system", |ui| {
                value_picker(ui, None, &option, current, width, false)
            })
            .inner;
        focus_ring(ui, &response.labelled_by(label.id));
        if let Some(choice) = picked {
            edits.push(SettingsEdit::CartridgeSystem {
                game: game.to_owned(),
                choice,
            });
        }
    });
}

fn use_global(ui: &mut Ui, label: &str, mut inherit: bool, reason: Option<&str>) -> Option<bool> {
    let mut control = ui.add_enabled(
        reason.is_none(),
        Checkbox::new(&mut inherit, t!("settings-use-global")),
    );
    if let Some(reason) = reason {
        control = control.on_disabled_hover_text(reason);
    }
    ui.ctx().accesskit_node_builder(control.id, |node| {
        node.set_label(t!("settings-use-global-for", option = label));
        if let Some(reason) = reason {
            node.set_description(reason);
        }
    });
    focus_ring(ui, &control);
    control.changed().then_some(inherit)
}

/// The menu (or switch) of one option's choices. `options` is the schema
/// the option comes from, for its label contexts; `None` for a row the
/// desktop builds itself.
fn value_picker(
    ui: &mut Ui,
    options: Option<&dyn OptionSet>,
    option: &OptionDef,
    current: Option<&OptionValue>,
    width: f32,
    inherited: bool,
) -> (Response, Option<String>) {
    let enabled = ui.is_enabled();
    let shown = |value: Option<&OptionValue>| {
        value.map_or_else(
            || top_i18n::t!("settings-value-unavailable"),
            |value| option_text::value_label(options, option, value),
        )
    };
    if let Some((off, on)) = toggle(option) {
        // An off/on choice is a switch, and a check box to a screen
        // reader: one Space, no menu.
        let mut checked = current == Some(on);
        let text = shown(current);
        let response = ui
            .allocate_ui_with_layout(
                vec2(width, 0.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(width);
                    ui.add(design::Toggle::new(&mut checked, &text))
                },
            )
            .inner;
        let name = option_text::option_label(options, option);
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_label(name);
        });
        let picked = response
            .changed()
            .then(|| if checked { on } else { off }.key.clone());
        return (response, picked);
    }
    let mut picked = None;
    let mut chosen = false;
    // `ComboBox` turns its salt into an `IdSalt` before making the id, and
    // that hashes differently from the bare string.
    let cancel = ComboBox::is_open(ui.ctx(), ui.make_persistent_id(IdSalt::new("value")))
        && ui.input(|input| input.key_pressed(egui::Key::Escape));
    let response = ComboBox::from_id_salt("value")
        .width(width)
        .truncate()
        .selected_text(shown(current))
        .show_ui(ui, |ui| {
            // The popup has its own layer. Close it if this setting became
            // unavailable while the menu was open.
            if !enabled {
                ui.close();
                return;
            }
            let adapter = |value: &&OptionValue| {
                matches!(
                    value.key.as_str(),
                    "saturn-keyboard" | "ps2-low" | "ps2-high"
                )
            };
            let mut in_adapters = false;
            for value in option
                .values
                .iter()
                .filter(|v| !adapter(v))
                .chain(option.values.iter().filter(adapter))
            {
                if !in_adapters && adapter(&value) {
                    ui.label(RichText::new(top_i18n::t!("settings-value-adapters")).strong());
                    in_adapters = true;
                }
                let selected = current == Some(value);
                let item = ui.selectable_label(selected, shown(Some(value)));
                focus_ring(ui, &item);
                if item.clicked() {
                    chosen = true;
                    ui.close();
                    if !selected || inherited || port_option(&option.key) {
                        picked = Some(value.key.clone());
                    }
                }
            }
        })
        .response;
    if enabled && (chosen || cancel) {
        response.request_focus();
        ui.ctx().request_repaint();
    }
    (response, picked)
}

fn port_option(key: &str) -> bool {
    matches!(
        key,
        "md_pad_1" | "md_pad_2" | "sms_port_1" | "sms_port_2" | "a2600_port_1" | "a2600_port_2"
    )
}

/// One quiet line under a control: what it does, when it applies, and,
/// for a game override, the value it replaces. When it applies comes from
/// the option's typed fields ([`ApplyTiming`]), never from its help text.
fn help_line(model: &SettingsModel<'_>, option: &OptionDef, overridden: bool) -> String {
    let global = overridden.then(|| global_choice(model, option)).flatten();
    option_text::help_line(Some(model.options), option, global)
}

/// The values of an off/on option, off first, in libretro's three spellings.
fn toggle(option: &OptionDef) -> Option<(&OptionValue, &OptionValue)> {
    let [a, b] = option.values.as_slice() else {
        return None;
    };
    [("off", "on"), ("disabled", "enabled"), ("false", "true")]
        .into_iter()
        .find_map(|(off, on)| match (a.key.as_str(), b.key.as_str()) {
            (x, y) if x == off && y == on => Some((a, b)),
            (x, y) if x == on && y == off => Some((b, a)),
            _ => None,
        })
}

fn option_tab(option: &OptionDef) -> SettingsTab {
    match option.category.as_deref() {
        Some("controls") => SettingsTab::Controls,
        Some("video") => SettingsTab::Video,
        Some("audio") => SettingsTab::Audio,
        _ => SettingsTab::General,
    }
}

/// Options for purists and developers, grouped under "Show advanced
/// options" in their system tab (UX-A5): console revisions and firmware,
/// fixed board facts, execution profiles, the exact video renderer, the DAC
/// colour table, interlace presentation and per-channel audio mutes. Matched
/// by the stable option key, never by its label.
fn is_advanced_option(key: &str) -> bool {
    // How a clock starts. The running clock has its own window.
    if top_host_api::clock::is_start_key(key) {
        return true;
    }
    matches!(
        key,
        // General: console hardware and firmware.
        "md_board"
            | "md_tmss"
            | "32xcd_profile"
            | top_host_api::JAG_EXECUTION_PROFILE_KEY
            | "tdo_execution"
            | "pbc_host"
            | "pbc_slot"
            | "pbc_pad"
            | "sms_profile"
            | "sms_boot"
            | "sms_ports"
            | "sms_audio_route"
            | "neogeo_bios"
            | "ngcd_copy_protection"
            | "ngp.model"
            | "ngp.hle_bios"
            | "lynx.hle_boot"
            | "a2600_power_on"
            | "a2600_fast_load"
            | "a2600_elf_fast"
            | "gb.power_on_random"
            // Video: the exact renderer, the colour table and frame presentation.
            | "md_strict_video"
            | "dac_profile"
            | "md_interlace"
            | "tdo.interlace"
            | "snes.interlace"
            | "psx.interlace"
            | "32x_video_view"
            // Audio: per-channel mutes.
            | "md_fm_1"
            | "md_fm_2"
            | "md_fm_3"
            | "md_fm_4"
            | "md_fm_5"
            | "md_fm_6"
            | "md_dac"
            | "md_psg_tone_0"
            | "md_psg_tone_1"
            | "md_psg_tone_2"
            | "md_psg_noise"
    ) || key.starts_with("neogeo_dip_")
}

fn is_run_ahead_key(key: &str) -> bool {
    matches!(
        key,
        "run_ahead"
            | "ngcd_run_ahead"
            | "ngp.run_ahead"
            | "a2600_run_ahead"
            | "a7800_run_ahead"
            | "a8.run_ahead"
            | "gb.run_ahead"
    )
}

fn playback_controls(
    ui: &mut Ui,
    page: PlaybackPage<'_>,
    integrity: bool,
    edits: &mut Vec<SettingsEdit>,
) {
    let mut enabled = page.rewind_enabled;
    let caption = t!("settings-rewind-enable");
    let toggle = ui.add(design::Toggle::new(&mut enabled, &caption));
    focus_ring(ui, &toggle);
    if toggle.changed() {
        edits.push(SettingsEdit::RewindEnabled(enabled));
    }
    let mut seconds = page.rewind_seconds;
    let length = ui
        .add_enabled_ui(enabled, |ui| {
            design::slider(
                ui,
                egui::Slider::new(&mut seconds, 1..=page.maximum_seconds)
                    .suffix(" s")
                    .text(t!("settings-rewind-length")),
            )
        })
        .inner;
    focus_ring(ui, &length);
    if length.changed() {
        edits.push(SettingsEdit::RewindSeconds(seconds));
    }
    rewind_memory(ui, page, enabled, edits);
    if let Some((text, warning)) = rewind_line(page) {
        if warning {
            ui.colored_label(ui.visuals().warn_fg_color, text);
        } else {
            ui.label(text);
        }
    }
    if enabled && integrity {
        ui.label(t!("settings-rewind-locked"));
    }
    ui.add_space(12.);
    let mut speed = page.fast_forward_speed;
    ui.horizontal(|ui| {
        let choice = ComboBox::new("fast-forward speed", t!("settings-fast-forward-speed"))
            .selected_text(speed.map_or_else(
                || t!("settings-fast-forward-unlimited"),
                |cap| format!("{cap}×"),
            ))
            .show_ui(ui, |ui| {
                for cap in [2, 3, 4, 8] {
                    ui.selectable_value(&mut speed, Some(cap), format!("{cap}×"));
                }
                ui.selectable_value(&mut speed, None, t!("settings-fast-forward-unlimited"));
            });
        focus_ring(ui, &choice.response);
    });
    if speed != page.fast_forward_speed {
        edits.push(SettingsEdit::FastForwardSpeed(speed));
    }
}

fn memory_size(mib: usize) -> String {
    if mib < 1024 {
        t!("settings-rewind-memory-mib", size = mib)
    } else {
        t!("settings-rewind-memory-gib", size = mib / 1024)
    }
}

fn rewind_memory(
    ui: &mut Ui,
    page: PlaybackPage<'_>,
    enabled: bool,
    edits: &mut Vec<SettingsEdit>,
) {
    let mut memory = page.rewind_mib;
    ui.add_enabled_ui(enabled, |ui| {
        let choice = ComboBox::new("rewind memory", t!("settings-rewind-memory"))
            .selected_text(memory_size(memory))
            .show_ui(ui, |ui| {
                for &mib in page.memory_choices {
                    ui.selectable_value(&mut memory, mib, memory_size(mib));
                }
            });
        focus_ring(ui, &choice.response);
    });
    ui.label(text::help(t!("settings-rewind-memory-help")));
    if memory != page.rewind_mib {
        edits.push(SettingsEdit::RewindMemory(memory));
    }
}

/// The line about the running game, and whether it is a warning.
fn rewind_line(page: PlaybackPage<'_>) -> Option<(String, bool)> {
    let largest = page.memory_choices.last() == Some(&page.rewind_mib);
    let seconds = page.rewind_seconds;
    Some(match page.rewind_line {
        RewindLine::Hidden => return None,
        RewindLine::Full { used_mib } => {
            let limit = page.rewind_mib;
            let text = t!(
                "settings-rewind-full",
                seconds = seconds,
                used = used_mib,
                limit = limit
            );
            (text, false)
        }
        RewindLine::Short { kept } if largest => {
            let text = t!(
                "settings-rewind-short-largest",
                kept = kept,
                seconds = seconds
            );
            (text, true)
        }
        RewindLine::Short { kept } => {
            let text = t!("settings-rewind-short", kept = kept, seconds = seconds);
            (text, true)
        }
        RewindLine::OffByDefault => (t!("settings-rewind-off-by-default"), false),
        RewindLine::StoppedForMemory if largest => {
            (t!("settings-rewind-stopped-memory-largest"), true)
        }
        RewindLine::StoppedForMemory => (t!("settings-rewind-stopped-memory"), true),
        RewindLine::StoppedForTime => (t!("settings-rewind-stopped-time"), true),
    })
}

fn choice<'a>(option: &'a OptionDef, value: Option<&str>) -> Option<&'a OptionValue> {
    let value = value?;
    option.values.iter().find(|entry| entry.key == value)
}

fn global_choice<'a>(model: &SettingsModel<'_>, option: &'a OptionDef) -> Option<&'a OptionValue> {
    choice(option, model.global.get(&option.key).map(String::as_str))
        .or_else(|| choice(option, model.options.value(&option.key)))
        .or_else(|| choice(option, Some(&option.default)))
        .or_else(|| option.values.first())
}

pub(crate) fn focus_ring(ui: &Ui, response: &Response) {
    design::focus_ring(ui, response);
    keep_in_view(ui, response);
}

/// Scroll a widget that just took the focus into view. Tab hands the focus
/// over inside a pass, where `gained_focus` sees it, but the arrows (and a
/// pad's D-pad, which sends them) move it at the end of a pass, so the
/// next pass already counts it as old: remember the last widget scrolled
/// to instead.
pub(crate) fn keep_in_view(ui: &Ui, response: &Response) {
    if !response.has_focus() {
        return;
    }
    let key = Id::unique("top-ui scrolled to focus");
    let shown = ui.ctx().data(|data| data.get_temp::<Id>(key));
    if response.gained_focus() || shown != Some(response.id) {
        response.scroll_to_me(None);
        ui.ctx().data_mut(|data| data.insert_temp(key, response.id));
    }
}

impl OpenSettings {
    fn enhanced_psg_options(
        &self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        changes: &mut Vec<SettingsChange>,
    ) {
        use top_host_api::{
            ENHANCED_PSG_HELP, ENHANCED_PSG_KEY, ENHANCED_PSG_LABEL, EnhancedPsgOverride,
        };

        ui.label(text::label(top_i18n::t!("settings-enhancements-heading")));
        // Not a schema option: looked up by its key like one (UX-B3).
        let id = option_text::label_id(ENHANCED_PSG_KEY, None);
        let label = option_text::lookup(&id).unwrap_or_else(|| ENHANCED_PSG_LABEL.to_owned());
        let global =
            EnhancedPsgOverride::from_key(model.global.get(ENHANCED_PSG_KEY).map(String::as_str));
        let next = if let Some((game, _)) = self.game() {
            let saved = model
                .per_game
                .get(game)
                .and_then(|options| options.get(ENHANCED_PSG_KEY));
            let mut enabled = saved.is_some_and(|value| value == "on");
            let check = ui.checkbox(&mut enabled, label);
            focus_ring(ui, &check);
            if global != EnhancedPsgOverride::Game {
                ui.label(top_i18n::t!(
                    "settings-enhanced-psg-global-override",
                    state = if global.resolve(enabled) { "on" } else { "off" }
                ));
            }
            check
                .changed()
                .then_some(if enabled { "on" } else { "off" })
        } else {
            ui.label(label);
            let mut selected = global;
            // The global override's choices, by their stable keys. Their
            // own ids: the schema's `sms_enhanced_psg` off/on are plain
            // Off and On.
            let caption = |key: &str, english: &str| {
                option_text::keyed("settings-enhanced-psg-choice", key, english)
            };
            let &(_, key, english) = EnhancedPsgOverride::OPTIONS
                .iter()
                .find(|(choice, _, _)| *choice == global)
                .unwrap();
            egui::ComboBox::from_id_salt(ENHANCED_PSG_KEY)
                .selected_text(caption(key, english))
                .show_ui(ui, |ui| {
                    for (choice, key, english) in EnhancedPsgOverride::OPTIONS {
                        ui.selectable_value(&mut selected, choice, caption(key, english));
                    }
                });
            EnhancedPsgOverride::OPTIONS
                .iter()
                .find_map(|&(choice, key, _)| {
                    (selected != global && choice == selected).then_some(key)
                })
        };
        // One whole message, its timing included (S-SMS Enhanced PSG).
        let help = option_text::lookup("settings-enhanced-psg-help")
            .unwrap_or_else(|| ENHANCED_PSG_HELP.to_owned());
        ui.label(text::help(help));
        if (self.game().is_none() || self.game().map(|(key, _)| key.as_str()) == model.running_game)
            && let Some(enabled) = model.enhanced_psg_running
        {
            ui.label(top_i18n::t!(
                "settings-enhanced-psg-running",
                state = if enabled { "on" } else { "off" }
            ));
        }
        if let Some(value) = next {
            changes.push(SettingsChange {
                game: self.game().map(|(game, _)| game.clone()),
                key: ENHANCED_PSG_KEY.into(),
                value: Some(value.into()),
                apply: ApplySetting::NextStart,
            });
        }
    }
}

fn master_volume_page(ui: &mut Ui, volume: &MasterVolumePage, edits: &mut Vec<SettingsEdit>) {
    let MasterVolumePage {
        percent,
        muted,
        readout,
    } = volume;
    ui.label(text::label(t!("settings-master-volume")));
    let mut percent = *percent;
    let slider = design::slider(
        ui,
        egui::Slider::new(&mut percent, 0..=200)
            .text(t!("settings-master-volume-slider"))
            .show_value(false),
    );
    focus_ring(ui, &slider);
    if slider.changed() {
        edits.push(SettingsEdit::MasterVolume(percent));
    }
    ui.label(readout);
    let mut muted = *muted;
    let caption = t!("settings-master-mute");
    let toggle = ui.add(design::Toggle::new(&mut muted, &caption));
    focus_ring(ui, &toggle);
    if toggle.changed() {
        edits.push(SettingsEdit::AudioMuted(muted));
    }
    ui.label(text::help(t!("settings-master-volume-help")));
}

/// A labelled output choice from `choices`, as (key, shown name). With one
/// choice or none it is read-only text showing `fallback`'s name, never a
/// one-item menu. The key chosen, if it changed.
fn output_choice(
    ui: &mut Ui,
    salt: &str,
    label: &str,
    current: &str,
    choices: &[(String, String)],
    fallback: &str,
) -> Option<String> {
    let caption = ui.label(text::label(label));
    if choices.len() <= 1 {
        // Read-only: the value is its own text, read after its caption.
        let shown = choices.first().map_or(fallback, |(_, name)| name.as_str());
        ui.label(shown);
        return None;
    }
    let shown = choices
        .iter()
        .find(|(key, _)| key == current)
        .map_or(fallback, |(_, name)| name.as_str());
    let mut picked = current.to_owned();
    let response = ComboBox::from_id_salt(salt)
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for (key, name) in choices {
                ui.selectable_value(&mut picked, key.clone(), name.as_str());
            }
        })
        .response
        .labelled_by(caption.id);
    focus_ring(ui, &response);
    (picked != current).then_some(picked)
}

/// Driver, output device and latency (UX-A9). Each change reopens the
/// output at once; a running game keeps playing.
fn audio_output_page(ui: &mut Ui, page: &AudioOutputPage, edits: &mut Vec<SettingsEdit>) {
    ui.add_space(space::MD);
    ui.label(text::label(top_i18n::t!("settings-audio-output-heading")));
    let automatic = top_i18n::t!(
        "settings-audio-driver-automatic",
        driver = page.active_driver.clone()
    );
    let drivers: Vec<(String, String)> = if page.drivers.len() <= 1 {
        Vec::new()
    } else {
        std::iter::once((String::new(), automatic))
            .chain(page.drivers.iter().map(|name| (name.clone(), name.clone())))
            .collect()
    };
    if let Some(driver) = output_choice(
        ui,
        "settings audio driver",
        &top_i18n::t!("settings-audio-driver"),
        &page.driver,
        &drivers,
        &page.active_driver,
    ) {
        edits.push(SettingsEdit::AudioDriver(driver));
    }

    let default = top_i18n::t!("settings-audio-device-default");
    let missing = !page.device.is_empty() && !page.devices.contains(&page.device);
    let devices: Vec<(String, String)> = if page.devices.len() <= 1 && !missing {
        page.devices
            .iter()
            .map(|name| (name.clone(), name.clone()))
            .collect()
    } else {
        std::iter::once((String::new(), default.clone()))
            .chain(page.devices.iter().map(|name| (name.clone(), name.clone())))
            .chain(missing.then(|| {
                (
                    page.device.clone(),
                    top_i18n::t!(
                        "settings-audio-device-missing",
                        device = page.device.clone()
                    ),
                )
            }))
            .collect()
    };
    if let Some(device) = output_choice(
        ui,
        "settings audio device",
        &top_i18n::t!("settings-audio-device"),
        &page.device,
        &devices,
        &default,
    ) {
        edits.push(SettingsEdit::AudioDevice(device));
    }

    let latencies: Vec<(String, String)> = page
        .latency_choices
        .iter()
        .map(|&ms| {
            let name = if ms == 0 {
                top_i18n::t!("settings-audio-latency-automatic")
            } else {
                top_i18n::t!("settings-audio-latency-ms", ms = ms)
            };
            (ms.to_string(), name)
        })
        .collect();
    let latency = output_choice(
        ui,
        "settings audio latency",
        &top_i18n::t!("settings-audio-latency"),
        &page.latency_ms.to_string(),
        &latencies,
        &top_i18n::t!("settings-audio-latency-automatic"),
    );
    if let Some(ms) = latency.and_then(|ms| ms.parse().ok()) {
        edits.push(SettingsEdit::AudioLatency(ms));
    }
    if let Some(frames) = page.buffer_frames {
        ui.label(text::help(top_i18n::t!(
            "settings-audio-buffer",
            frames = frames
        )));
    }
    ui.label(text::help(top_i18n::t!("settings-audio-output-help")));
}

/// The renderer in use and global display preferences.
fn video_page(ui: &mut Ui, page: &VideoPage, edits: &mut Vec<SettingsEdit>) {
    // Read-only: the desktop picks the renderer; never a one-item menu.
    ui.label(text::label(top_i18n::t!("settings-video-renderer-label")));
    ui.label(page.renderer.as_str());
    ui.label(text::help(top_i18n::t!("settings-video-renderer-help")));
    // The active game's output can differ from the global preferences below.
    if let Some(note) = &page.hdr_note {
        ui.label(text::help(note.as_str()));
    }
    ui.add_space(space::MD);
    let mut vsync = page.vsync;
    let caption = top_i18n::t!("settings-video-vsync");
    let toggle = ui.add(design::Toggle::new(&mut vsync, &caption));
    focus_ring(ui, &toggle);
    if toggle.changed() {
        edits.push(SettingsEdit::Vsync(vsync));
    }
    ui.label(text::help(top_i18n::t!("settings-video-vsync-help")));
    if let Some(note) = &page.vsync_note {
        ui.label(text::help(note.as_str()));
    }
    ui.add_space(space::MD);
    hdr::show(ui, page, None, edits);
    if let Some(shader) = &page.shader_file {
        ui.add_space(space::MD);
        shader_file_section(ui, shader, edits);
    }
}

/// The custom shader preset: its file, why it failed, and its two buttons.
fn shader_file_section(ui: &mut Ui, page: &ShaderFilePage, edits: &mut Vec<SettingsEdit>) {
    ui.label(text::label(top_i18n::t!("settings-video-shader-file")));
    match &page.path {
        Some(path) => ui.label(path.as_str()),
        None => ui.label(top_i18n::t!("settings-video-shader-file-none")),
    };
    if let Some(error) = &page.error {
        let colour = ui.visuals().warn_fg_color;
        let shown = ui.label(RichText::new(error.as_str()).color(colour));
        ui.ctx().accesskit_node_builder(shown.id, |node| {
            node.set_live(egui::accesskit::Live::Polite);
        });
    }
    ui.horizontal_wrapped(|ui| {
        let choose = ui.button(top_i18n::t!("settings-video-shader-file-choose"));
        focus_ring(ui, &choose);
        if choose.clicked() {
            edits.push(SettingsEdit::BrowseShaderFile);
        }
        let clear = ui.add_enabled(
            page.path.is_some(),
            egui::Button::new(top_i18n::t!("settings-video-shader-file-clear")),
        );
        focus_ring(ui, &clear);
        if clear.clicked() {
            edits.push(SettingsEdit::ClearShaderFile);
        }
    });
    ui.label(text::help(top_i18n::t!("settings-video-shader-file-help")));
}

/// The living room's preferences at the end of the Library page (UX-D5):
/// two toggles, each with its help line.
fn living_room_section(ui: &mut Ui, settings: LivingRoomSettings, edits: &mut Vec<SettingsEdit>) {
    design::divider(ui, space::SM);
    ui.label(text::label(top_i18n::t!("settings-living-room-title")));
    let mut start = settings.start;
    let caption = top_i18n::t!("settings-living-room-start");
    let toggle = ui.add(design::Toggle::new(&mut start, &caption));
    focus_ring(ui, &toggle);
    if toggle.changed() {
        edits.push(SettingsEdit::StartInLivingRoom(start));
    }
    ui.label(text::help(top_i18n::t!("settings-living-room-start-help")));
    ui.add_space(space::XS);
    let mut sounds = settings.sounds;
    let caption = top_i18n::t!("settings-living-room-sounds");
    let toggle = ui.add(design::Toggle::new(&mut sounds, &caption));
    focus_ring(ui, &toggle);
    if toggle.changed() {
        edits.push(SettingsEdit::LivingRoomSounds(sounds));
    }
    ui.label(text::help(top_i18n::t!("settings-living-room-sounds-help")));
}

/// The footer's "View: Player ▾" selector. Developer adds the debugger,
/// frame stepping, the viewers and the developer tools to the shell.
fn audience_selector(ui: &mut Ui, current: Audience, edits: &mut Vec<SettingsEdit>) {
    let mut audience = current;
    let label = ui.label(text::help(t!("settings-view-label")));
    let name = |audience: Audience| match audience {
        Audience::Player => t!("settings-view-player"),
        Audience::Developer => t!("settings-view-developer"),
    };
    let picker = ComboBox::from_id_salt("settings audience")
        .selected_text(name(audience))
        .show_ui(ui, |ui| {
            for choice in Audience::ALL {
                ui.selectable_value(&mut audience, choice, name(choice));
            }
        });
    let response = picker.response.labelled_by(label.id);
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_description(t!("settings-view-help"));
    });
    focus_ring(ui, &response);
    if audience != current {
        edits.push(SettingsEdit::Audience(audience));
    }
}

fn audio_latency_page(ui: &mut Ui, latency: &AudioLatencyPage, edits: &mut Vec<SettingsEdit>) {
    const DEFAULT_MS: u32 = 60;
    const TARGETS: [u32; 3] = [60, 40, 30];
    let label_for = |ms: u32| {
        if ms == DEFAULT_MS {
            t!("settings-audio-buffer-target-default", ms = ms)
        } else {
            t!("settings-audio-latency-ms", ms = ms)
        }
    };
    let mut target = latency.requested_ms;
    let selected = label_for(if TARGETS.contains(&target) {
        target
    } else {
        DEFAULT_MS
    });
    ui.add_space(12.);
    ui.label(text::label(t!("settings-audio-buffer-target")));
    let choice = ComboBox::from_id_salt("audio buffer target")
        .selected_text(selected)
        .show_ui(ui, |ui| {
            for ms in TARGETS {
                ui.selectable_value(&mut target, ms, label_for(ms));
            }
        });
    focus_ring(ui, &choice.response);
    if target != latency.requested_ms {
        edits.push(SettingsEdit::AudioBufferTarget(target));
    }
    if let Some(effective) = latency.effective_ms {
        ui.label(t!("settings-audio-buffer-target-active", ms = effective));
        if let Some(reason) = latency.fallback {
            let note = match reason {
                AudioBufferFallback::DeviceBufferTooLarge => {
                    t!("settings-audio-buffer-target-fallback-device")
                }
                AudioBufferFallback::RecurrentUnderruns => {
                    t!("settings-audio-buffer-target-fallback-underruns")
                }
            };
            ui.colored_label(ui.visuals().warn_fg_color, note);
        }
    }
    ui.label(text::help(t!("settings-audio-buffer-target-help")));
}

fn diagnostic_logs_row(ui: &mut Ui, mut enabled: bool, edits: &mut Vec<SettingsEdit>) {
    let response = ui.checkbox(&mut enabled, t!("settings-diagnostic-logs"));
    focus_ring(ui, &response);
    ui.label(text::help(t!("settings-diagnostic-logs-help")));

    if response.changed() {
        edits.push(SettingsEdit::SaveDiagnosticLogs(enabled));
    }
}

/// The global settings tree without its window, as the living room's
/// Settings screen lists it (UX-D4, ADR-0024 §2): the window's tab order,
/// option filters, current values and live-apply rules, over the global
/// layer and the Player audience. Advanced options and accuracy
/// workarounds stay in the desktop window, where their folds live.
pub(crate) struct GlobalTree<'m, 'a> {
    model: &'m SettingsModel<'a>,
    open: OpenSettings,
}

impl<'m, 'a> GlobalTree<'m, 'a> {
    pub(crate) fn new(model: &'m SettingsModel<'a>) -> Self {
        Self {
            model,
            open: OpenSettings {
                target: None,
                session: None,
                return_focus: None,
                page: Page::Library,
                tab: SettingsTab::General,
                nav: None,
                done: None,
                game_input: false,
                first_pass: false,
                pinned: false,
                focus_bios: false,
                cartridge_only: false,
                library: library::State::default(),
                controls: controls::State::default(),
                achievements: achievements::State::default(),
                living_room: None,
                preload_game_in_ram: None,
                execution: None,
            },
        }
    }

    /// A system's tabs that have rows a player can change, in the window's
    /// order. Controls is there whenever the console has ports.
    pub(crate) fn tabs(&self) -> Vec<SettingsTab> {
        SettingsTab::ALL
            .into_iter()
            .filter(|tab| {
                (*tab == SettingsTab::Controls
                    && self
                        .model
                        .controls
                        .is_some_and(|page| !page.ports.is_empty()))
                    || !self.options(*tab).is_empty()
            })
            .collect()
    }

    /// The tab's options a player changes from the sofa: the window's
    /// visible rows without the advanced fold and the accuracy workarounds.
    /// The Controls tab adds the ports' device rows.
    pub(crate) fn options(&self, tab: SettingsTab) -> Vec<&'m OptionDef> {
        let mut options: Vec<&'m OptionDef> = self
            .open
            .visible_options(self.model, tab)
            .into_iter()
            .filter(|option| {
                !is_advanced_option(&option.key) && option.category.as_deref() != Some("hacks")
            })
            .collect();
        if tab == SettingsTab::Controls
            && let Some(page) = self.model.controls
        {
            for option in &page.options {
                if !options.iter().any(|shown| shown.key == option.key) {
                    options.push(option);
                }
            }
        }
        options
    }

    /// The value the global layer uses now.
    pub(crate) fn current<'o>(&self, option: &'o OptionDef) -> Option<&'o OptionValue> {
        global_choice(self.model, option)
    }

    /// Whether the option cannot change now: integrity mode locks it, or
    /// it offers a single choice.
    pub(crate) fn locked(&self, option: &OptionDef) -> bool {
        (self.model.integrity_mode && !option.allowed_in_integrity_mode())
            || option.values.len() < 2
    }

    /// Sets the global value of `option` to `value`, as the window's row
    /// does: the change, with its live-apply decision, then the dependent
    /// rows the schema seeds.
    pub(crate) fn set(&self, option: &OptionDef, value: &str) -> Vec<SettingsChange> {
        let seeds = self
            .current(option)
            .map(|from| {
                self.model
                    .options
                    .dependent_edits(&option.key, &from.key, value)
            })
            .unwrap_or_default();
        let mut changes = vec![self.open.change(self.model, option, Some(value.to_owned()))];
        for (key, seed) in seeds {
            if let Some(def) = self
                .model
                .options
                .schema()
                .iter()
                .find(|def| def.key == key)
            {
                changes.push(self.open.change(self.model, def, Some(seed)));
            }
        }
        changes
    }
}
