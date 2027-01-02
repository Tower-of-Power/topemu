// SPDX-License-Identifier: MPL-2.0
//! Desktop shell layout and intents. The host owns the session, slot files,
//! device settings and the game image drawn beneath these meshes.
//!
//! The menus, the hotkeys and the panels follow one gate,
//! [`ShellModel::audience`]: the `Player` view hides the debugger, the
//! frame-stepping keys, the viewers and the developer tools, and those keys
//! send nothing; the `Developer` view shows every command (UX-A1, #1032).
//!
//! Quiet play (UX-A3, #1034, plan r3 §2.1 F1–F4): the toolbar offers only
//! what the moment can use, the library's few commands or the session's
//! transport and state. While a game runs in the `Player` view the toolbar
//! is off unless the player asked for it (below), and the menu bar steps
//! aside: it shows over the window's top when play starts, while the
//! pointer is at the top edge or over it, while a menu is open and while
//! Alt is held. The status bar then lists only what is abnormal or active.
//! The `Developer` view keeps every bar and every chip.
//!
//! The toolbar during play (#2120) is its own stored choice,
//! [`LibraryView::toolbar_in_play`](crate::game_list::LibraryView), off
//! until the player turns the toolbar on over a game. Everywhere else the
//! toolbar follows `LibraryView::toolbar`, on by default: one flag could
//! not tell that default from a request. View → Toolbar and the palette's
//! command change the choice in force where they are used, and the menu's
//! tick is what that place shows (`Shell::toolbar_shown`). During play
//! the toolbar is a panel above the picture; only the menu bar is laid over
//! it. Fullscreen always reveals both bars together, so the choice is
//! locked there.
//!
//! Quick menu and background session (UX-A4, #1035, plan r3 §2.6 K1–K3,
//! ADR-0024 §6). The host owns the session flow: it opens the quick menu
//! ([`ShellModel::quick_menu`]), owns the pause it takes, and keeps a game
//! sent "Back to library" in the model ([`ShellModel::background`]) while
//! the library is drawn in front with a "Now playing" strip. Escape and
//! Guide follow one order while a game is in front:
//!
//! 1. A host window or dialog ([`ShellModel::host_overlay`]), a menu or
//!    popup, the slot picker or a focused text field takes them first.
//! 2. Then "Hide interface (for capture)" is left.
//! 3. Then the quick menu opens ([`ShellCommand::OpenQuickMenu`]); with it
//!    open, they resume ([`ShellCommand::CloseQuickMenu`]).
//!
//! Escape never leaves fullscreen while a game runs: the Fullscreen hotkey
//! (F11, and Alt+Enter or Ctrl+Cmd+F on macOS) does.
//!
//! Command palette (UX-A6, #1037). Ctrl+K (⌘K on macOS) opens a searchable
//! list of every command the view offers ([`Shell::palette_entries`]),
//! filtered by the same Audience gate. While it is open it takes Escape
//! before step 3 above: Escape closes the palette, never opening the quick
//! menu. It does not open over a host window, the quick menu, a menu, the
//! slot picker, a text field or capture mode.

mod audience;
pub mod cheats;
mod compare;
mod console;
mod palette;
pub mod performance;
mod quick_menu;
mod slots;
mod status;
mod tape;
mod toolbar;

use egui::{
    Button, Color32, Frame, InnerResponse, Layout, Panel, Response, RichText, Role, Ui,
    accesskit::{HasPopup, Live, Toggled},
};
use top_gfx::{Rect, Rotation, Scaling, viewport};
use top_host_api::Ratio;

use crate::design;
use crate::game_list::{ConsoleBoot, GameId, GameList, GameListCommand};
use crate::motion::Motion;
pub use audience::Audience;
pub use compare::{
    CompareCommand, CompareModel, CompareSide, Controllers, LockedTime, Screen, SideStatus,
};
pub use console::{ConsoleReading, ConsoleSwitch};
pub use palette::{
    CommandPalette, PALETTE_SHORTCUT, PaletteAction, PaletteEntry, PaletteOutcome, PaletteSection,
};
pub use quick_menu::{QuickMenu, QuickMenuChoice, QuickMenuItem, QuickMenuModel};
use slots::SlotPicker;
pub use slots::{SLOT_COUNT, SavedSlot, SlotNumber, SlotThumbnail};
pub use status::{
    AudioBand, AudioState, BoardReading, BoardSource, DiscKind, DiscReading, HostedCoreReading,
    MovieMode, MovieOffer, MovieReading, NeoGeoBoardReading, PceSave, ShellStatus, SpeedBand,
    SpeedReading, StartKeys,
};
use top_i18n::t;

#[derive(Clone, Copy, Debug)]
pub struct GameVideo {
    /// Display aspect ratio of the source, including pixel aspect correction.
    pub aspect: Ratio,
    /// Native picture height, before scaling. Integer scaling uses whole
    /// multiples of this height while retaining the display aspect.
    pub native_height: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct RunningGame<'a> {
    pub id: GameId,
    pub paused: bool,
    /// The machine is at the end of a complete field, where a slot can be
    /// saved. A stop inside a field is not (`top_runtime::Status::slot_ready`).
    pub slot_ready: bool,
    /// The host stopped inside a field for the debugger (a breakpoint or
    /// an instruction step), or cannot queue a save for this screen: a save
    /// without a picture waits for Advance frame (UX-A3).
    pub debug_stop: bool,
    pub video: Option<GameVideo>,
    pub slots: &'a [Option<SavedSlot<'a>>; SLOT_COUNT],
}

/// Why Save is unavailable: no completed picture at this cut. That is a
/// stop inside a field, and also the cut right after a load, where the
/// machine is at a field boundary but the picture is gone (Q89). A save
/// asked for then is queued and written at the next completed field
/// (UX-A3); only the Developer view's stop inside the debugger, where the
/// next field waits for Advance frame, refuses it with this reason. The
/// menu item and a host's notice for the save key say it.
///
/// This is the `en-US` text of `shell-save-needs-picture`; the shell draws
/// the message in the interface language (UX-B1).
pub const SAVE_NEEDS_PICTURE: &str = "Save needs a completed picture. Choose Advance frame first.";
/// The same reason, inside the slot picker: the `en-US` text of
/// `shell-save-needs-picture-in-picker`.
pub const SAVE_NEEDS_PICTURE_IN_PICKER: &str =
    "Save needs a completed picture. Close this dialog and choose Advance frame.";

#[derive(Clone, Copy, Debug)]
pub struct Notice<'a> {
    pub message: &'a str,
    pub reveal_screenshot: bool,
    /// The path of a saved file, offered for the clipboard.
    pub copy_path: Option<&'a str>,
    /// Absolute deadline in the same clock as `UiInput::time`.
    pub until: f64,
}

#[derive(Clone, Copy, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // Independent host flags read by the shell gate.
pub struct ShellModel<'a> {
    pub debug_modified: bool,
    pub game: Option<RunningGame<'a>>,
    pub status: ShellStatus<'a>,
    /// While two machines run side by side ([`Shell::set_compare`]), what the
    /// status bar of each one reads. [`Self::status`] still answers for the
    /// commands.
    pub sides: Option<&'a [SideStatus<'a>; 2]>,
    pub integer_scaling: bool,
    /// Fullscreen state reported by the host window.
    pub fullscreen: bool,
    /// A transient message from the host, such as a save result.
    pub notice: Option<Notice<'a>>,
    /// Who the interface is for. The one gate for every developer command;
    /// emulation never reads it.
    pub audience: Audience,
    /// The player's resolved motion preference. Quiet play's bars appear
    /// and leave at once with reduced motion.
    pub motion: Motion,
    /// The host's quick menu is open over the game (UX-A4). The host owns
    /// it and the pause it holds; the shell draws it and reports choices.
    pub quick_menu: Option<QuickMenuModel>,
    /// The game went "Back to library": it stays in [`Self::game`] (paused,
    /// alive, shared with every command and the status line) while the
    /// library is drawn in front with a "Now playing" strip naming this
    /// title. Its picture is not drawn.
    pub background: Option<&'a str>,
    /// A window or dialog the host draws later in the pass (settings, a
    /// prompt) is open. Escape and the controller are its first, so the
    /// shell neither opens nor drives the quick menu (UX-A4).
    pub host_overlay: bool,
}

impl ShellModel<'_> {
    /// Quiet play (UX-A3): the Player view while a game runs, not paused.
    /// The toolbar and the menu bar show only when asked for.
    #[must_use]
    pub fn quiet_play(&self) -> bool {
        !self.audience.is_developer()
            && self.background.is_none()
            && self.game.is_some_and(|game| !game.paused)
    }

    /// The game is stopped inside a field in the Developer view: a save has
    /// no completed picture and the next one waits for Advance frame, so
    /// Save is refused with [`SAVE_NEEDS_PICTURE`]. Anywhere else a save
    /// without a picture is queued for the next completed field (UX-A3).
    #[must_use]
    pub fn save_needs_advance(&self) -> bool {
        self.audience.is_developer()
            && self
                .game
                .is_some_and(|game| game.paused && !game.slot_ready && game.debug_stop)
    }
}

/// When the developer commands can act: one answer for the Debug menu and
/// the command palette (UX-A6), so the two never disagree.
impl ShellModel<'_> {
    /// Debug → Open debugger.
    fn debugger_available(&self) -> bool {
        self.game.is_some()
            && self.status.hosted_core.is_none()
            && !self.status.integrity
            && self.status.cd.is_none_or(|disc| {
                matches!(
                    disc.kind,
                    DiscKind::X32Cd { .. }
                        | DiscKind::NeoGeoCd
                        | DiscKind::PcFx { .. }
                        | DiscKind::Fds
                )
            })
            && self.status.linked_gg.is_none()
    }

    /// Debug → Enable or Disable integrity mode.
    fn integrity_available(&self) -> bool {
        self.game.is_some()
            && self.status.hosted_core.is_none()
            && self.status.cd.is_none_or(|disc| disc.kind == DiscKind::Fds)
            && self.status.linked_gg.is_none()
    }

    /// A Power Base Converter runs the game: no event viewer, no palette.
    fn converter(&self) -> bool {
        self.status
            .board
            .is_some_and(|board| board.source == BoardSource::Converter)
    }

    /// Debug → Event viewer, or Close event viewer.
    fn events_available(&self) -> bool {
        self.game.is_some()
            && self.status.hosted_core.is_none()
            && !self.converter()
            && (self.status.events_open || !self.status.integrity)
            && self.status.cd.is_none_or(|disc| {
                !matches!(
                    disc.kind,
                    DiscKind::MegaLd | DiscKind::PcFx { .. } | DiscKind::Psx | DiscKind::Dc
                )
            })
            && self.status.linked_gg.is_none()
    }

    /// Debug → one VDP viewer.
    fn vdp_available(&self, viewer: crate::vdp::Viewer) -> bool {
        self.game.is_some()
            && self.status.hosted_core.is_none()
            && !self.status.integrity
            && self.status.cd.is_none()
            && self.status.linked_gg.is_none()
            && !(self.converter() && viewer == crate::vdp::Viewer::Palette)
    }
}

impl<'a> ShellModel<'a> {
    /// The running game when it is in front: not sent back to the library.
    #[must_use]
    pub fn game_in_front(&self) -> Option<RunningGame<'a>> {
        self.game.filter(|_| self.background.is_none())
    }

    /// The fullscreen layout is drawn. A game in the background is laid out
    /// as the library, which has no fullscreen view of its own.
    fn fullscreen_view(&self) -> bool {
        self.fullscreen && self.background.is_none()
    }

    /// A game is in front in the Player view, running or paused.
    fn player_game_in_front(&self) -> bool {
        !self.audience.is_developer() && self.game_in_front().is_some()
    }
}

/// A game being loaded: from the click until it runs or is refused. The
/// host gives it to [`Shell::set_launching`] before each pass; the status
/// bar and the library entry say so until the game runs or a dialog
/// explains why not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launching {
    pub title: String,
    /// The library entry that asked for it, when one did.
    pub game: Option<GameId>,
    /// Seconds since the launch was requested.
    pub elapsed: f64,
    /// The name of the file it waits for while a cloud service downloads it.
    pub cloud_file: Option<String>,
}

/// The host's notice, or else a launch in progress, for the fullscreen OSD.
fn loading_notice<'a>(
    ui: &Ui,
    notice: Option<Notice<'a>>,
    loading: Option<&'a str>,
) -> Option<Notice<'a>> {
    let until = ui.input(|input| input.time) + 1.;
    notice.or_else(|| {
        loading.map(|message| Notice {
            message,
            reveal_screenshot: false,
            copy_path: None,
            until,
        })
    })
}

/// The status chip's label: "Loading <title>…", with whole seconds once
/// the load has taken more than a second. A file that comes from the cloud
/// is named: that wait can take minutes.
#[must_use]
pub fn launching_label(launching: &Launching) -> String {
    // Truncation: the counter shows completed seconds.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let seconds = launching.elapsed as u64;
    if let Some(file) = &launching.cloud_file {
        t!(
            "shell-chip-loading-cloud",
            title = launching.title.as_str(),
            file = file.as_str(),
            seconds = seconds
        )
    } else if launching.elapsed >= 1. {
        t!(
            "shell-chip-loading-seconds",
            title = launching.title.as_str(),
            seconds = seconds
        )
    } else {
        t!("shell-chip-loading", title = launching.title.as_str())
    }
}

/// The guest diagnostics the running game has reported. Nothing pauses the
/// game or takes the input: every view lists the cards in the game's Details
/// as notes for developers, and the Developer view shows the newest one of
/// the player's own build as a toast.
#[derive(Debug)]
struct GuestNotes {
    /// The game that reported them. The toast never outlives its game.
    game: GameId,
    cards: Vec<GuestCard>,
    /// The Developer view's toast shows the newest card until it is closed.
    /// Never set for a card that is only a note.
    toast: bool,
    copied_until: f64,
}

/// A known homebrew mistake that real hardware rejects: the developer card's
/// title, explanation and prompt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GuestCard {
    pub title: String,
    pub body: String,
    /// The self-contained English prompt "Copy prompt" puts on the clipboard.
    pub prompt: String,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum GgView {
    #[default]
    SideBySide,
    AOnly,
    BOnly,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct GgPresentation {
    pub view: GgView,
    pub audio_b: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShellCommand {
    OpenMusic,
    /// Bring the game running in the background back in front (UX-A4):
    /// the "Now playing" strip's Resume and the Game menu's Return to game.
    ReturnToGame,
    /// Escape or Guide over a game in front with nothing else to close:
    /// open the quick menu, which pauses the game (UX-A4).
    OpenQuickMenu,
    /// Leave the quick menu: Resume, Escape, East or Guide. The host
    /// restores the pause the player had before it opened.
    CloseQuickMenu,
    /// Keep the session alive and paused and show the library in front.
    BackToLibrary,
    CdTray(bool),
    CdDisc(u32),
    ImportCdBram,
    ExportCdBram,
    ImportPceSave(PceSave),
    ExportPceSave(PceSave),
    /// Show or hide the memory cards of the running game.
    ToggleMemoryCards,
    /// Change or copy a memory card of a library game, or of the running one.
    MemoryCard(Option<GameId>, crate::memory_cards::Action),
    /// Show or hide the clocks of the running game.
    ToggleClock,
    /// Change a clock of the running game.
    Clock(crate::clock::Action),
    /// Factory reset of a memory of a library game's console.
    ResetMemory(GameId, usize),
    /// Write the saves of the running game to their files again.
    KeepSaves,
    /// Choose a card file for the running e-Reader.
    ScanEreaderCard,
    ExportPcfxCard,
    OpenNeoGeoCd,
    OpenTdo,
    OpenPcfx,
    OpenSaturn,
    /// The Atari XEGS with no cartridge: BASIC, or the built-in game.
    OpenXegs {
        basic: bool,
    },
    /// Plug the Atari XEGS keyboard in or out.
    XegsKeyboard(bool),
    OpenMegaLd {
        japan: bool,
    },
    FindHacks(Option<GameId>),
    /// Choose a local patch file for a library game, or the running one.
    ApplyPatchFile(Option<GameId>),
    /// Choose a file for the patched ROM the running game started from.
    ExportPatchedRom,
    /// Start a movie recording from here, or end the movie that records or
    /// plays.
    ToggleMovie,
    /// Start the running game again and record a movie from its power-on.
    RecordMovieFromStart,
    InputRoll,
    /// Choose a movie of the running game and play it.
    PlayMovie,
    FindLibraryHack(GameId, usize),
    /// Start a variant that packs make of a library game.
    PlayVariant(GameId, usize),
    /// Choose a pack to remember for a library game.
    AddPack(GameId),
    /// Forget a pack added to a library game.
    RemovePack(GameId, usize),
    RevealLibraryGame(GameId),
    VolumeUp,
    VolumeDown,
    Launch(GameId),
    RemoveFromRecents(GameId),
    LinkGameBoys,
    LinkAtariLynxes,
    LinkGameBoyAdvances,
    LinkGameGears(Option<GameId>),
    GgView(GgView),
    MarsView(top_host_api::S32xView),
    /// Operate an Atari 2600 console switch.
    Console(ConsoleSwitch),
    /// Press a key of the Supercharger's cassette deck.
    Tape(top_host_api::TapeKey),
    /// Choose a recording and start the Supercharger with it.
    OpenTape,
    GgAudioFocus {
        seat_b: bool,
    },
    GgSameCartridge,
    GgChooseCartridge,
    GgCancelLink,
    XbandPicker(crate::xband::Answer),
    Disc(Option<GameId>, crate::game_list::DiscChoice),
    DiscTarget(GameId, crate::game_list::DiscTargetChoice),
    /// Put something in a slot of a listed game.
    Attach(GameId, usize, crate::game_list::AttachChoice),
    /// Show the folder picker and add the folders to the library.
    AddLibraryFolder,
    /// Save the interface language and switch to it (ADR-0023).
    SetLanguage(top_i18n::LanguageSetting),
    RefreshLibrary,
    OpenGame,
    /// Open a ROM file and choose a hosted libretro core to run it.
    OpenWithLibretroCore,
    /// Give up the launch in progress. The game that runs goes on.
    CancelLaunch,
    CloseGame,
    Reset,
    /// Press the Neo Geo Pocket's Power switch. The BIOS shuts the console
    /// down and the game ends once its save is durable.
    PocketPower,
    /// MVS Coin 1 / Coin 2 / Test / Service pulse or Memory Card & Cabinet manager.
    NeoGeoCoin1,
    NeoGeoCoin2,
    NeoGeoTest,
    NeoGeoService,
    OpenNeoGeoManager,
    /// Show or hide the on-screen keypad (Atari 5200, Jaguar).
    ToggleKeypad,
    /// Open the keypad from a controller: it takes the pads until a key is
    /// pressed or it closes.
    OpenKeypadForPad,
    /// Show or hide the switches and knobs of the running console.
    ToggleConsolePanel,
    /// Open them from a controller, which moves in them.
    OpenConsolePanelForPad,
    /// Record the travel of port 1's joystick (Atari 5200).
    CalibrateStick,
    ToggleFullscreen,
    Quit,
    OpenSettings,
    OpenGameSettings,
    OpenLibraryGameSettings(GameId),
    /// Open the global settings on the Controls page.
    OpenControls,
    /// Open the global settings on the Libretro cores page.
    OpenLibretroSettings,
    /// Open the `RetroAchievements` drawer.
    OpenAchievements,
    /// Give the host keyboard to one guest keyboard device, or take it back
    /// (`None`) (ADR-0067 §4.2, H4–H5).
    SetTyping(Option<top_host_api::DevicePath>),
    MouseCapture(bool),
    OpenBios,
    SetIntegrityMode(bool),
    SetIntegerScaling(bool),
    /// Open or close the window of the player's image over the picture.
    ToggleScreenOverlay,
    OpenDebugger,
    OpenEvents,
    OpenMemoryWindow,
    OpenVdpViewer(crate::vdp::Viewer),
    About,
    TogglePause,
    AdvanceFrame,
    RewindField,
    ToggleFastForward,
    LoadSlot(SlotNumber),
    SaveSlot(SlotNumber),
    SelectSlot(SlotNumber),
    Continue,
    StepInstruction,
    Screenshot,
    RevealScreenshot,
    TogglePerformanceRecording,
    /// Try the chosen shader preset again after it was turned off.
    RetryShader,
    /// Switch the interface between the Player and Developer views. The
    /// host stores the choice and passes it back in [`ShellModel::audience`].
    SetAudience(Audience),
    /// Choose a game to run beside the current one (issue #291).
    CompareWithGame,
    /// A command of the compare view's middle column.
    Compare(CompareCommand),
    /// Store the backdrop the player chose for a library game in the
    /// picture viewer (UX-C3), in `[library_view.backdrops]`.
    SetLibraryBackdrop(GameId, crate::game_list::BackdropChoice),
    /// Start a library game, then continue from one of its save states
    /// once it runs (UX-D2, ADR-0024 §2.1): the newest readable slot when
    /// `slot` is `None`. The host checks that the state is the one the
    /// player chose and belongs to the session it started before loading
    /// it; otherwise the game keeps its fresh start and the player is told.
    ResumeFromState {
        game: GameId,
        slot: Option<SlotNumber>,
    },
    /// Mark or unmark a library game as a favourite (UX-D2). The host
    /// stores it and publishes the library again.
    ToggleFavourite(GameId),
    /// Arrange the debugger workspace for a layout preset, opening it first
    /// (UX-A6). Developer view only: the command palette's Debug section.
    DebuggerPreset(crate::debugger::DebuggerPreset),
    /// Show the living room (UX-D5, ADR-0024 §10): View → Living room and
    /// the command palette. The host remembers whether the window was
    /// fullscreen, goes fullscreen and keeps the selection and any running
    /// session.
    EnterLivingRoom,
    /// Leave the living room for the desktop: its Home menu's Switch to
    /// desktop (UX-D5). The host restores the window's earlier fullscreen
    /// state and keeps the selection and any running session.
    SwitchToDesktop,
}

impl ShellCommand {
    fn opens_settings(&self) -> bool {
        matches!(
            self,
            Self::OpenSettings
                | Self::OpenGameSettings
                | Self::OpenLibraryGameSettings(_)
                | Self::OpenControls
                | Self::OpenBios
                | Self::OpenLibretroSettings
        )
    }
}

fn library_command(command: GameListCommand) -> ShellCommand {
    match command {
        GameListCommand::LinkGameGears(id) => ShellCommand::LinkGameGears(Some(id)),
        GameListCommand::FindHacks(id) => ShellCommand::FindHacks(Some(id)),
        GameListCommand::ApplyPatchFile(id) => ShellCommand::ApplyPatchFile(Some(id)),
        GameListCommand::FindHack(id, index) => ShellCommand::FindLibraryHack(id, index),
        GameListCommand::PlayVariant(id, index) => ShellCommand::PlayVariant(id, index),
        GameListCommand::AddPack(id) => ShellCommand::AddPack(id),
        GameListCommand::RemovePack(id, index) => ShellCommand::RemovePack(id, index),
        GameListCommand::GameSettings(id) => ShellCommand::OpenLibraryGameSettings(id),
        GameListCommand::MemoryCard(id, action) => ShellCommand::MemoryCard(Some(id), action),
        GameListCommand::ResetMemory(id, index) => ShellCommand::ResetMemory(id, index),
        GameListCommand::Reveal(id) => ShellCommand::RevealLibraryGame(id),
        GameListCommand::Launch(id) => ShellCommand::Launch(id),
        GameListCommand::RemoveFromRecents(id) => ShellCommand::RemoveFromRecents(id),
        GameListCommand::Disc(id, choice) => ShellCommand::Disc(Some(id), choice),
        GameListCommand::DiscTarget(id, target) => ShellCommand::DiscTarget(id, target),
        GameListCommand::Attach(id, slot, choice) => ShellCommand::Attach(id, slot, choice),
        GameListCommand::AddFolder => ShellCommand::AddLibraryFolder,
        GameListCommand::Refresh => ShellCommand::RefreshLibrary,
        GameListCommand::Language(language) => ShellCommand::SetLanguage(language),
        GameListCommand::SetAudience(audience) => ShellCommand::SetAudience(audience),
        GameListCommand::StartConsole(boot) => console_command(boot),
        GameListCommand::SetBackdrop(id, choice) => ShellCommand::SetLibraryBackdrop(id, choice),
    }
}

#[derive(Debug, Default)]
pub struct ShellOutput {
    /// This frame uses the full client area for capture. Omit host overlays.
    pub game_only: bool,
    pub commands: Vec<ShellCommand>,
    pub settings_opener: Option<Response>,
    pub debug_command: Option<crate::debugger::Command>,
    pub rewind_held: bool,
    pub fast_forward_held: bool,
    /// Destination for the host's game image, in physical pixels. Draw the
    /// source into this rectangle before drawing the UI meshes.
    pub video_rect: Option<Rect>,
    /// Central game viewport including bars, in physical pixels.
    pub game_rect: Option<Rect>,
    /// The compare view's second picture, in physical pixels.
    pub compare_rect: Option<Rect>,
    /// The compare view's screen whose Rewind button is held.
    pub compare_rewind: Option<Screen>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(usize)]
pub enum Hotkey {
    Reset,
    TogglePause,
    AdvanceFrame,
    RewindField,
    LoadSlot,
    SaveSlot,
    PreviousSlot,
    NextSlot,
    Continue,
    StepInstruction,
    Screenshot,
    RewindHold,
    FastForwardHold,
    FastForwardToggle,
    JustifierReload,
    VolumeUp,
    VolumeDown,
    CycleMarsView,
    GameReset,
    ConsoleSelect,
    ConsoleColour,
    LeftDifficulty,
    RightDifficulty,
    ConsolePause,
    /// The Neo Geo Pocket's Power switch: the console shuts down and the
    /// game ends. It has no default key, so no stray press ends a game.
    PocketPower,
    /// Neo Geo MVS Coin 1 switch (no default key).
    NeoGeoCoin1,
    /// Neo Geo MVS Coin 2 switch (no default key).
    NeoGeoCoin2,
    /// Neo Geo MVS Test switch (no default key).
    NeoGeoTest,
    /// Neo Geo MVS Service button (no default key).
    NeoGeoService,
    /// Enter or leave fullscreen (UX-A4): F11, and the platform's own
    /// shortcuts besides ([`fullscreen_aliases`]). Escape never does it
    /// while a game runs: Escape opens the quick menu.
    Fullscreen,
    /// Make a screen of the compare view wait, or let it play again, while
    /// time is locked (no default key).
    CompareHoldOne,
    CompareHoldTwo,
    /// Run one frame of that screen alone while paused (no default key).
    CompareAdvanceOne,
    CompareAdvanceTwo,
    /// Give or take back the host keyboard for a guest keyboard (no default key,
    /// ADR-0067 §4.2 H4).
    TypeInGame,
}

/// Shortcuts that toggle fullscreen besides the [`Hotkey::Fullscreen`]
/// binding: Alt+Enter everywhere, and Ctrl+Cmd+F on macOS, as the system's
/// own apps do. A binding of another action to one of them wins; the
/// aliases are fixed and listed nowhere else (UX-A4, plan r3 §2.6 K3).
#[must_use]
pub fn fullscreen_aliases() -> Vec<KeyboardShortcut> {
    let mut aliases = vec![KeyboardShortcut::new(
        egui::Modifiers::ALT,
        egui::Key::Enter,
    )];
    if cfg!(target_os = "macos") {
        aliases.push(KeyboardShortcut::new(
            egui::Modifiers {
                ctrl: true,
                mac_cmd: true,
                command: true,
                ..egui::Modifiers::NONE
            },
            egui::Key::F,
        ));
    }
    aliases
}

impl Hotkey {
    /// Every action, in the order menus and the Hotkeys page list them.
    pub const ALL: [Self; 35] = [
        Self::Reset,
        Self::TogglePause,
        Self::AdvanceFrame,
        Self::RewindField,
        Self::LoadSlot,
        Self::SaveSlot,
        Self::PreviousSlot,
        Self::NextSlot,
        Self::Continue,
        Self::StepInstruction,
        Self::Screenshot,
        Self::RewindHold,
        Self::FastForwardHold,
        Self::FastForwardToggle,
        Self::JustifierReload,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::CycleMarsView,
        Self::GameReset,
        Self::ConsoleSelect,
        Self::ConsoleColour,
        Self::LeftDifficulty,
        Self::RightDifficulty,
        Self::ConsolePause,
        Self::PocketPower,
        Self::NeoGeoCoin1,
        Self::NeoGeoCoin2,
        Self::NeoGeoTest,
        Self::NeoGeoService,
        Self::Fullscreen,
        Self::CompareHoldOne,
        Self::CompareHoldTwo,
        Self::CompareAdvanceOne,
        Self::CompareAdvanceTwo,
        Self::TypeInGame,
    ];

    /// A stable name for the config file.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::JustifierReload => "justifier_reload",
            Self::VolumeUp => "volume_up",
            Self::CycleMarsView => "cycle_32x_view",
            Self::GameReset => "console_game_reset",
            Self::ConsoleSelect => "console_select",
            Self::ConsoleColour => "console_tv_type",
            Self::LeftDifficulty => "console_left_difficulty",
            Self::RightDifficulty => "console_right_difficulty",
            Self::ConsolePause => "console_pause",
            Self::PocketPower => "ngp_power",
            Self::NeoGeoCoin1 => "neogeo_coin1",
            Self::NeoGeoCoin2 => "neogeo_coin2",
            Self::NeoGeoTest => "neogeo_test",
            Self::NeoGeoService => "neogeo_service",
            Self::Fullscreen => "fullscreen",
            Self::CompareHoldOne => "compare_hold_1",
            Self::CompareHoldTwo => "compare_hold_2",
            Self::CompareAdvanceOne => "compare_advance_1",
            Self::CompareAdvanceTwo => "compare_advance_2",
            Self::TypeInGame => "type_in_game",
            Self::VolumeDown => "volume_down",
            Self::Reset => "reset",
            Self::TogglePause => "toggle_pause",
            Self::AdvanceFrame => "advance_frame",
            Self::RewindField => "rewind_field",
            Self::RewindHold => "rewind_hold",
            Self::FastForwardHold => "fast_forward_hold",
            Self::FastForwardToggle => "fast_forward_toggle",
            Self::LoadSlot => "load_slot",
            Self::SaveSlot => "save_slot",
            Self::PreviousSlot => "previous_slot",
            Self::NextSlot => "next_slot",
            Self::Continue => "continue",
            Self::StepInstruction => "step_instruction",
            Self::Screenshot => "screenshot",
        }
    }

    /// The action's name in the interface language (UX-B1): the menus, the
    /// command palette and the Hotkeys page. [`Self::title`] stays the
    /// stable English name for logs and the host's notices.
    #[must_use]
    pub fn name(self) -> String {
        t!(match self {
            Self::JustifierReload => "shell-hotkey-justifier-reload",
            Self::VolumeUp => "shell-hotkey-volume-up",
            Self::CycleMarsView => "shell-hotkey-cycle-32x-view",
            Self::GameReset => "shell-hotkey-console-game-reset",
            Self::ConsoleSelect => "shell-hotkey-console-select",
            Self::ConsoleColour => "shell-hotkey-console-tv-type",
            Self::LeftDifficulty => "shell-hotkey-console-left-difficulty",
            Self::RightDifficulty => "shell-hotkey-console-right-difficulty",
            Self::ConsolePause => "shell-hotkey-console-pause",
            Self::PocketPower => "shell-hotkey-pocket-power",
            Self::NeoGeoCoin1 => "shell-hotkey-neogeo-coin1",
            Self::NeoGeoCoin2 => "shell-hotkey-neogeo-coin2",
            Self::NeoGeoTest => "shell-hotkey-neogeo-test",
            Self::NeoGeoService => "shell-hotkey-neogeo-service",
            Self::Fullscreen => "shell-hotkey-fullscreen",
            Self::CompareHoldOne => "shell-hotkey-compare-hold-one",
            Self::CompareHoldTwo => "shell-hotkey-compare-hold-two",
            Self::CompareAdvanceOne => "shell-hotkey-compare-advance-one",
            Self::CompareAdvanceTwo => "shell-hotkey-compare-advance-two",
            Self::TypeInGame => "shell-hotkey-type-in-game",
            Self::VolumeDown => "shell-hotkey-volume-down",
            Self::Reset => "shell-hotkey-reset",
            Self::TogglePause => "shell-hotkey-toggle-pause",
            Self::AdvanceFrame => "shell-hotkey-advance-frame",
            Self::RewindField => "shell-hotkey-rewind-field",
            Self::RewindHold => "shell-hotkey-rewind-hold",
            Self::FastForwardHold => "shell-hotkey-fast-forward-hold",
            Self::FastForwardToggle => "shell-hotkey-fast-forward-toggle",
            Self::LoadSlot => "shell-hotkey-load-slot",
            Self::SaveSlot => "shell-hotkey-save-slot",
            Self::PreviousSlot => "shell-hotkey-previous-slot",
            Self::NextSlot => "shell-hotkey-next-slot",
            Self::Continue => "shell-hotkey-continue",
            Self::StepInstruction => "shell-hotkey-step-instruction",
            Self::Screenshot => "shell-hotkey-screenshot",
        })
    }

    /// The action's stable English name, as logs and the host's notices
    /// give it. The interface shows [`Self::name`].
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::JustifierReload => "Justifier reload",
            Self::VolumeUp => "Volume up",
            Self::CycleMarsView => "Cycle 32X video view",
            Self::GameReset => "Atari Game Reset",
            Self::ConsoleSelect => "Atari Select",
            Self::ConsoleColour => "Atari 2600 TV type (Color / B&W)",
            Self::LeftDifficulty => "Atari left difficulty (A / B)",
            Self::RightDifficulty => "Atari right difficulty (A / B)",
            Self::ConsolePause => "Atari 7800 Pause",
            Self::PocketPower => "Neo Geo Pocket Power",
            Self::NeoGeoCoin1 => "Neo Geo Coin 1",
            Self::NeoGeoCoin2 => "Neo Geo Coin 2",
            Self::NeoGeoTest => "Neo Geo Test switch",
            Self::NeoGeoService => "Neo Geo Service button",
            Self::Fullscreen => "Fullscreen",
            Self::CompareHoldOne => "Compare: screen 1 waits",
            Self::CompareHoldTwo => "Compare: screen 2 waits",
            Self::CompareAdvanceOne => "Compare: advance screen 1",
            Self::CompareAdvanceTwo => "Compare: advance screen 2",
            Self::TypeInGame => "Type in the game",
            Self::VolumeDown => "Volume down",
            Self::Reset => "Reset",
            Self::TogglePause => "Pause / Resume",
            Self::AdvanceFrame => "Advance frame",
            Self::RewindField => "Rewind one field",
            Self::RewindHold => "Rewind (hold)",
            Self::FastForwardHold => "Fast-forward (hold)",
            Self::FastForwardToggle => "Fast-forward (toggle)",
            Self::LoadSlot => "Load selected slot",
            Self::SaveSlot => "Save selected slot",
            Self::PreviousSlot => "Previous slot",
            Self::NextSlot => "Next slot",
            Self::Continue => "Continue",
            Self::StepInstruction => "Step instruction",
            Self::Screenshot => "Take screenshot",
        }
    }

    /// Frame stepping and the debugger's run keys: only the Developer view
    /// lists them, and only there do their keys send a command.
    #[must_use]
    pub const fn developer_only(self) -> bool {
        matches!(
            self,
            Self::AdvanceFrame | Self::RewindField | Self::Continue | Self::StepInstruction
        )
    }

    /// The view that offers the action: [`Self::developer_only`] as an
    /// [`Audience`], for the command palette's catalogue (UX-A6).
    #[must_use]
    pub const fn audience(self) -> Audience {
        if self.developer_only() {
            Audience::Developer
        } else {
            Audience::Player
        }
    }

    /// The menu item's text, which names the state it acts on.
    fn menu_label(self, model: &ShellModel<'_>) -> String {
        match self {
            // The toolbar's names too (UX-A2): one message each.
            Self::TogglePause if model.game.is_some_and(|game| game.paused) => {
                t!("shell-menu-resume")
            }
            Self::TogglePause => t!("shell-menu-pause"),
            // The XEGS has a Reset key; the others' button is their power.
            Self::Reset
                if model
                    .status
                    .console()
                    .is_some_and(|console| !console.is_xegs()) =>
            {
                t!("shell-menu-power")
            }
            // The toolbar's names (UX-A2): the slot is the item's
            // description.
            Self::LoadSlot => t!("shell-menu-load-state"),
            Self::SaveSlot => t!("shell-menu-save-state"),
            Self::FastForwardToggle => t!("shell-menu-fast-forward"),
            Self::Screenshot => t!("shell-menu-screenshot"),
            _ => self.name(),
        }
    }

    fn enabled(self, model: &ShellModel<'_>, slot: SlotNumber) -> bool {
        let Some(game) = model.game else { return false };
        if model.status.rejoining
            && matches!(
                self,
                Self::TogglePause
                    | Self::Continue
                    | Self::AdvanceFrame
                    | Self::StepInstruction
                    | Self::RewindField
                    | Self::LoadSlot
                    | Self::SaveSlot
                    | Self::Reset
                    | Self::PocketPower
            )
        {
            return false;
        }
        match self {
            Self::CycleMarsView => model.status.mars_view.is_some(),
            Self::PocketPower => model.status.pocket(),
            Self::NeoGeoCoin1 | Self::NeoGeoCoin2 | Self::NeoGeoTest | Self::NeoGeoService => {
                model.status.neogeo_mvs()
            }
            Self::ConsoleColour => model
                .status
                .console()
                .is_some_and(ConsoleReading::colour_wired),
            Self::ConsoleSelect => model.status.console().is_some(),
            Self::GameReset | Self::LeftDifficulty | Self::RightDifficulty => model
                .status
                .console()
                .is_some_and(|console| !console.is_xegs()),
            Self::ConsolePause => model.status.console().is_some_and(ConsoleReading::is_7800),
            Self::StepInstruction
                if model.status.cd.is_some()
                    || model.status.linked_gg.is_some()
                    || model.status.mars_view.is_some()
                    || model.status.hosted_core.is_some() =>
            {
                false
            }
            Self::AdvanceFrame | Self::StepInstruction => game.paused && !model.status.integrity,
            Self::Continue => game.paused,
            Self::RewindField => !model.status.integrity && model.status.rewind_fields > 0,
            Self::LoadSlot => !model.status.integrity && game.slots[slot.index()].is_some(),
            // Without a completed picture the host queues the save for the
            // next one (UX-A3), except at a Developer stop inside a field.
            Self::SaveSlot => game.video.is_some() && !model.save_needs_advance(),
            Self::Screenshot => game.video.is_some(),
            _ => true,
        }
    }
}

pub use egui::KeyboardShortcut;

#[derive(Clone, Debug)]
pub struct Hotkeys([Option<KeyboardShortcut>; Hotkey::ALL.len()]);

impl Default for Hotkeys {
    fn default() -> Self {
        use egui::Key;
        Self(Hotkey::ALL.map(|action| {
            let key = match action {
                Hotkey::JustifierReload => Key::R,
                Hotkey::VolumeUp => Key::Equals,
                Hotkey::CycleMarsView => Key::F6,
                Hotkey::GameReset => Key::F7,
                Hotkey::ConsoleSelect => Key::F8,
                Hotkey::ConsoleColour => Key::F9,
                Hotkey::LeftDifficulty => {
                    return Some(KeyboardShortcut::new(egui::Modifiers::SHIFT, Key::F7));
                }
                Hotkey::RightDifficulty => {
                    return Some(KeyboardShortcut::new(egui::Modifiers::SHIFT, Key::F8));
                }
                Hotkey::ConsolePause => {
                    return Some(KeyboardShortcut::new(egui::Modifiers::SHIFT, Key::F9));
                }
                Hotkey::VolumeDown => Key::Minus,
                Hotkey::Fullscreen => Key::F11,
                Hotkey::TogglePause => Key::P,
                Hotkey::AdvanceFrame => Key::Period,
                Hotkey::RewindField => Key::Comma,
                Hotkey::LoadSlot => Key::F1,
                Hotkey::SaveSlot => Key::F2,
                Hotkey::PreviousSlot => Key::F3,
                Hotkey::NextSlot => Key::F4,
                Hotkey::Continue => Key::F5,
                Hotkey::StepInstruction => Key::F10,
                Hotkey::Screenshot => Key::F12,
                Hotkey::RewindHold => Key::Backspace,
                Hotkey::FastForwardHold => Key::Space,
                // Reset has no key (UX-A4): a stray press must not restart
                // a game, and plain Tab stays focus traversal.
                Hotkey::Reset
                | Hotkey::FastForwardToggle
                | Hotkey::PocketPower
                | Hotkey::NeoGeoCoin1
                | Hotkey::NeoGeoCoin2
                | Hotkey::NeoGeoTest
                | Hotkey::NeoGeoService
                | Hotkey::CompareHoldOne
                | Hotkey::CompareHoldTwo
                | Hotkey::CompareAdvanceOne
                | Hotkey::CompareAdvanceTwo
                | Hotkey::TypeInGame => return None,
            };
            Some(KeyboardShortcut::new(egui::Modifiers::NONE, key))
        }))
    }
}

/// A shortcut the shell keeps for moving through and leaving dialogs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReservedShortcut(pub KeyboardShortcut);

// Treat the unmodified/Shift forms as one shortcut family, including keypad
// keys mapped to Plus/Minus by the platform. Binding any alias moves the
// entire family, so aliases cannot bypass conflict handling or unbinding.
fn volume_alias(shortcut: KeyboardShortcut) -> KeyboardShortcut {
    let mut modifiers = shortcut.modifiers;
    modifiers.shift = false;
    if modifiers.is_none() {
        let key = match shortcut.logical_key {
            egui::Key::Plus | egui::Key::Equals => egui::Key::Equals,
            egui::Key::Minus => egui::Key::Minus,
            _ => return shortcut,
        };
        KeyboardShortcut::new(egui::Modifiers::NONE, key)
    } else {
        shortcut
    }
}

impl Hotkeys {
    /// Assign or clear a binding. A shortcut that another action holds moves
    /// to this one, and that action is returned so the caller can say that it
    /// is now unbound. Tab is reserved for focus traversal outside gameplay,
    /// where Reset and the legacy fast-forward hold binding can use plain Tab.
    ///
    /// # Errors
    /// Returns [`ReservedShortcut`] for Escape and for Tab outside the binding above.
    pub fn bind(
        &mut self,
        action: Hotkey,
        shortcut: Option<KeyboardShortcut>,
    ) -> Result<Option<Hotkey>, ReservedShortcut> {
        let Some(shortcut) = shortcut else {
            self.0[action as usize] = None;
            return Ok(None);
        };
        let shortcut = volume_alias(shortcut);
        if shortcut.logical_key == egui::Key::Escape
            || (shortcut.logical_key == egui::Key::Tab
                && (!matches!(action, Hotkey::Reset | Hotkey::FastForwardHold)
                    || !shortcut.modifiers.is_none()))
        {
            return Err(ReservedShortcut(shortcut));
        }
        let displaced = self.action(shortcut).filter(|holder| *holder != action);
        if let Some(holder) = displaced {
            self.0[holder as usize] = None;
        }
        self.0[action as usize] = Some(shortcut);
        Ok(displaced)
    }

    /// The action bound to this exact shortcut, if any. A settings page asks
    /// before binding, to warn about the conflict.
    #[must_use]
    pub fn action(&self, shortcut: KeyboardShortcut) -> Option<Hotkey> {
        Hotkey::ALL
            .into_iter()
            .find(|action| self.binding(*action) == Some(volume_alias(shortcut)))
    }

    #[must_use]
    pub fn binding(&self, action: Hotkey) -> Option<KeyboardShortcut> {
        self.0[action as usize]
    }
}

/// One keyboard device that can take the host keyboard in typing mode
/// (ADR-0067 §4.2, H4–H10).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypingDevice {
    pub path: top_host_api::DevicePath,
    /// Short name for menus, palette and the status line.
    pub label: String,
    /// Plain Escape leaves typing mode because Escape is not bound to the device.
    pub plain_escape: bool,
}

/// Typing-mode state of the running game (ADR-0067 §4.2).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TypingState {
    /// Keyboard devices with at least one non-quick key (H2, H4).
    pub devices: Vec<TypingDevice>,
    /// The one device currently receiving the host keyboard (H5).
    pub active: Option<top_host_api::DevicePath>,
}

/// The platform-specific release chord shown in hints (ADR-0067 §4.2 H8).
#[must_use]
pub const fn typing_chord() -> &'static str {
    if cfg!(target_os = "macos") {
        "Control+Option+Esc"
    } else {
        "Ctrl+Alt+Esc"
    }
}

fn typing_leave_keys(plain_escape: bool) -> String {
    let chord = typing_chord();
    if plain_escape {
        t!("shell-typing-keys-escape", chord = chord)
    } else {
        chord.into()
    }
}

/// View state for one shell. Only library data, focus and UI choices live here.
#[derive(Default)]
#[allow(clippy::struct_excessive_bools)] // Independent shell actions and host capture modes.
pub struct Shell {
    pub library: GameList,
    /// The living room's own state: its focus, screens and textures
    /// (ADR-0024 §2.2). It reads `library`, never a copy of it.
    pub living_room: crate::living_room::LivingRoom,
    pub hotkeys: Hotkeys,
    game: Option<GameId>,
    slot: SlotNumber,
    picker: SlotPicker,
    slot_notice_until: f64,
    /// The button that copies a path says so until then.
    path_copied_until: f64,
    rewind_key: bool,
    fast_forward_key: bool,
    game_only: bool,
    fullscreen_overlay_bottom: Option<f32>,
    fullscreen_cursor_until: Option<f64>,
    typing: TypingState,
    memory_windows: Option<bool>,
    mouse_capture: Option<bool>,
    mouse_hint_started: Option<f64>,
    open_typing_menu: bool,
    guest: Option<GuestNotes>,
    launching: Option<Launching>,
    compare: Option<CompareModel>,
    quiet: QuietChrome,
    /// The bars are drawn over the picture this pass (quiet play), not as
    /// panels that take room from it.
    bars_overlay: bool,
    /// The quick menu's selection while the host has it open (UX-A4).
    quick_menu: QuickMenu,
    /// The command palette (UX-A6): Ctrl+K or ⌘K.
    palette: CommandPalette,
}

/// How long quiet play's menu bar stays after play starts or resumes, or
/// after the last thing that asked for it (UX-A3).
const QUIET_LINGER: f64 = 2.;
/// The band along the window's top edge that brings the menu bar back.
const QUIET_REVEAL_BAND: f32 = 8.;

/// Quiet play's menu bar (UX-A3, plan r3 §2.1 F2). It is laid over the
/// picture, so showing or hiding it never moves the game.
#[derive(Debug, Default)]
struct QuietChrome {
    /// Quiet play was on last pass. Entering it shows the bar for a moment.
    active: bool,
    /// The bar shows until this time, in the clock of `UiInput::time`.
    until: f64,
    /// The bar's bottom edge last pass, while it was drawn: the pointer
    /// over the bar keeps it, as the band at the top edge does.
    bottom: Option<f32>,
}

impl Shell {
    /// The launch the host is preparing, or none. Also marks its library entry.
    pub fn set_launching(&mut self, launching: Option<Launching>) {
        self.library
            .set_launching(launching.as_ref().and_then(|launching| launching.game));
        self.launching = launching;
    }

    #[must_use]
    pub fn launching(&self) -> Option<&Launching> {
        self.launching.as_ref()
    }

    /// Report whether a Memory window is open. None means this session has no viewer.
    pub fn set_memory_windows(&mut self, open: Option<bool>) {
        self.memory_windows = open;
    }

    pub fn set_mouse_capture(&mut self, capture: Option<bool>) {
        if self.mouse_capture != capture {
            self.mouse_hint_started = None;
        }
        self.mouse_capture = capture;
    }

    #[must_use]
    pub fn mouse_captured(&self) -> bool {
        self.mouse_capture == Some(true)
    }

    /// Update the available keyboard devices and active typing target (ADR-0067 §4.2).
    pub fn set_typing(&mut self, typing: TypingState) {
        if typing.devices.is_empty() {
            self.open_typing_menu = false;
        }
        if self.typing.active != typing.active && typing.active.is_some() {
            self.fast_forward_key = false;
            self.rewind_key = false;
        }
        self.typing = typing;
    }

    pub fn show_typing_menu(&mut self) {
        if !self.typing.devices.is_empty() {
            self.open_typing_menu = true;
        }
    }

    /// Drop managed slot textures after the host has reset the painter.
    /// The picker will upload any visible preview on its next pass.
    pub fn reset_device(&mut self) {
        self.picker.reset_texture();
        self.library.reset_picture_device();
        self.living_room.reset_device();
    }

    /// Draw the living room within the root UI of a `UiBridge::run` pass,
    /// in place of [`show`](Self::show) (ADR-0024 §2): the same library,
    /// commands and services, a different presentation root.
    pub fn show_living_room(
        &mut self,
        ui: &mut Ui,
        model: &crate::living_room::LivingRoomModel<'_>,
    ) -> crate::living_room::LivingRoomOutput {
        self.living_room.show(ui, &mut self.library, model)
    }

    /// Draw a game played in the living room within the root UI of a
    /// `UiBridge::run` pass (UX-D3, ADR-0024 §6): the picture fills the
    /// window with no menu bar, toolbar or status bar, and the quick menu
    /// the host's session flow holds open (UX-A4) is the living room's, at
    /// 10-foot size. Escape and Guide open it, and the hotkeys play, as in
    /// [`show_with_panels`](Self::show_with_panels). The living room's
    /// commands join the returned [`ShellOutput`]'s; its hooks are beside
    /// it. The host draws its own windows over this later in the pass.
    #[allow(clippy::too_many_lines)] // One pass: the keys, the picture, then the menu.
    pub fn show_living_room_game(
        &mut self,
        ui: &mut Ui,
        model: ShellModel<'_>,
        living: &crate::living_room::LivingRoomModel<'_>,
    ) -> (ShellOutput, crate::living_room::LivingRoomOutput) {
        use crate::living_room::{LivingRoomOutput, QuickAction, QuickGame};

        self.library.begin_soundtrack_frame();
        self.library.audience = model.audience;
        self.library.set_motion(model.motion);
        design::motion::apply_style(ui.ctx(), model.motion);
        self.follow_game(model.game.map(|game| game.id));
        // The desktop's menu, palette and capture mode belong to the other
        // presentation.
        self.quick_menu.close();
        self.palette.close();
        self.game_only = false;
        let mut output = ShellOutput::default();
        let Some(game) = model.game_in_front() else {
            self.living_room.close_quick_menu();
            self.release_playback_keys();
            return (output, LivingRoomOutput::default());
        };
        self.session_keys(ui, &model, &mut output.commands);
        let shortcuts_available = !self.picker.is_open()
            && !egui::Popup::is_any_open(ui.ctx())
            && !ui.ctx().text_edit_focused()
            && ui.memory(|memory| memory.is_above_modal_layer(ui.layer_id()));
        if model.quick_menu.is_none() && shortcuts_available {
            for action in self.pressed_hotkeys(ui, false, model.audience, false) {
                match action {
                    Hotkey::RewindHold => self.rewind_key = model.status.rewind_supported(),
                    Hotkey::FastForwardHold => self.fast_forward_key = true,
                    _ => self.dispatch(ui, &model, action, &mut output.commands),
                }
            }
            self.rewind_key &= self.hotkey_down(ui, Hotkey::RewindHold);
            self.fast_forward_key &= self.hotkey_down(ui, Hotkey::FastForwardHold);
            self.give_keyboard_to_game(ui, true);
        } else {
            self.release_playback_keys();
        }
        output.rewind_held = self.rewind_key;
        output.fast_forward_held = self.fast_forward_key;
        let area = ui.available_rect_before_wrap();
        output.game_rect = Some(physical_rect(ui, area));
        output.video_rect = draw_game(
            ui,
            area,
            game.video,
            model.integer_scaling,
            model.status.mars_view,
        );
        let Some(menu) = model.quick_menu else {
            self.living_room.close_quick_menu();
            self.osd(ui, area, model.notice, &mut output.commands);
            return (output, LivingRoomOutput::default());
        };
        let rewind = Hotkey::RewindField.enabled(&model, self.slot) || model.status.rewinding;
        let enabled = QuickAction::ALL.map(|action| match action {
            QuickAction::SaveState => Hotkey::SaveSlot.enabled(&model, self.slot),
            QuickAction::LoadState => Hotkey::LoadSlot.enabled(&model, self.slot),
            QuickAction::Rewind => rewind,
            QuickAction::Reset => Hotkey::Reset.enabled(&model, self.slot),
            QuickAction::Keypad => model.status.keypad,
            QuickAction::Console => model.status.console_panel,
            QuickAction::Resume
            | QuickAction::States
            | QuickAction::Controllers
            | QuickAction::Display
            | QuickAction::Settings
            | QuickAction::BackHome
            | QuickAction::QuitGame => true,
        });
        let quick = QuickGame {
            id: game.id,
            menu,
            slot: self.slot,
            slots: game.slots,
            enabled,
            load_states: !model.status.integrity && !model.status.rejoining,
            screen_keyboard: model.status.console().is_some_and(ConsoleReading::is_xegs),
        };
        let mut living_output = self.living_room.show_quick_menu(
            ui,
            &self.library,
            living,
            &quick,
            !model.host_overlay,
        );
        for command in &living_output.commands {
            match command {
                ShellCommand::SaveSlot(slot) | ShellCommand::LoadSlot(slot) => self.slot = *slot,
                ShellCommand::OpenSettings => {
                    // The settings window returns its focus here when it
                    // closes; the menu is drawn again under it.
                    output.settings_opener = Some(ui.interact(
                        area,
                        egui::Id::unique("living room quick menu settings"),
                        egui::Sense::hover(),
                    ));
                }
                _ => {}
            }
        }
        output.commands.append(&mut living_output.commands);
        (output, living_output)
    }

    /// Follow the game in the model: a new game starts on the first slot,
    /// with a fresh slot picker and capture mode off.
    fn follow_game(&mut self, game: Option<GameId>) {
        if self.game != game {
            self.game = game;
            self.game_only = false;
            self.slot = SlotNumber::default();
            self.picker = SlotPicker::default();
            self.slot_notice_until = 0.;
            // A host can install a game and receive its first diagnostic
            // before this pass sees the new id: keep a card for that game.
            self.guest = self.guest.take().filter(|open| Some(open.game) == game);
            self.release_playback_keys();
        }
    }

    /// Draw within the root UI of a `UiBridge::run` pass.
    pub fn show(&mut self, ui: &mut Ui, model: ShellModel<'_>) -> ShellOutput {
        self.show_with_debugger(ui, model, None)
    }

    /// Place the existing debugger workspace beside the game surface.
    pub fn show_with_debugger(
        &mut self,
        ui: &mut Ui,
        model: ShellModel<'_>,
        workspace: Option<(&mut crate::debugger::Debugger, &dyn top_host_api::Probe)>,
    ) -> ShellOutput {
        self.show_with_panels(ui, model, workspace, None, None, None)
    }

    #[allow(clippy::too_many_lines)] // One pass lays out menus, status, panels and the game.
    pub fn show_with_panels(
        &mut self,
        ui: &mut Ui,
        model: ShellModel<'_>,
        workspace: Option<(&mut crate::debugger::Debugger, &dyn top_host_api::Probe)>,
        performance: Option<&mut dyn FnMut(&mut Ui)>,
        cheats: Option<&mut dyn FnMut(&mut Ui)>,
        settings: Option<&mut dyn FnMut(&mut Ui)>,
    ) -> ShellOutput {
        self.library.begin_soundtrack_frame();
        self.library.audience = model.audience;
        self.library.set_motion(model.motion);
        design::motion::apply_style(ui.ctx(), model.motion);
        // The debugger workspace belongs to the Developer view: in Player it
        // neither draws nor takes Continue and Step, whatever the host asks.
        let workspace = workspace.filter(|_| model.audience.is_developer());
        self.follow_game(model.game.map(|game| game.id));

        if model.quick_menu.is_none() {
            self.quick_menu.close();
        }
        // The command palette (UX-A6) gives way to a host window, the quick
        // menu and capture mode. Open, it takes its keys before the quick
        // menu's Escape and the hotkeys read theirs.
        if model.host_overlay || model.quick_menu.is_some() || self.game_only {
            self.palette.close();
        }
        if self.palette.is_open() {
            self.palette.take_keys(ui);
        } else if self.palette_pressed(ui, &model) {
            self.palette.open();
            ui.ctx().request_repaint();
        }
        let palette_debugger = workspace.is_some();
        // The game in front of the library: a game sent "Back to library"
        // stays in the model, but the library is drawn (UX-A4).
        let in_front = model.game_in_front();
        if in_front.is_none() || model.quick_menu.is_some() {
            // The quick menu and the library are never captured.
            self.game_only = false;
        }
        let mut output = ShellOutput::default();
        self.session_keys(ui, &model, &mut output.commands);
        let fullscreen = model.fullscreen_view();
        // Quiet play is the windowed view's: capture shows no bars at all and
        // fullscreen has its own reveal at the top edge.
        let quiet = !fullscreen && !self.game_only && model.quiet_play();
        if !quiet {
            self.quiet = QuietChrome::default();
        }
        // Keys go to a focused text field first, as the debugger's F5 and F10
        // do (Q58): typing in "Break at" must not control playback.
        let shortcuts_available = settings.is_none()
            && !self.picker.is_open()
            && !egui::Popup::is_any_open(ui.ctx())
            && !ui.ctx().text_edit_focused()
            && ui.memory(|memory| memory.is_above_modal_layer(ui.layer_id()));
        if shortcuts_available && self.refresh_pressed(ui, &model) {
            output.commands.push(ShellCommand::RefreshLibrary);
        }
        let debugger_open = workspace.is_some() && !model.fullscreen;
        if in_front.is_some() && model.quick_menu.is_none() && shortcuts_available {
            for action in self.pressed_hotkeys(ui, debugger_open, model.audience, false) {
                match action {
                    Hotkey::RewindHold => self.rewind_key = model.status.rewind_supported(),
                    Hotkey::FastForwardHold => self.fast_forward_key = true,
                    _ => self.dispatch(ui, &model, action, &mut output.commands),
                }
            }
            self.rewind_key &= self.hotkey_down(ui, Hotkey::RewindHold);
            self.fast_forward_key &= self.hotkey_down(ui, Hotkey::FastForwardHold);
            self.give_keyboard_to_game(ui, model.fullscreen);
        } else {
            self.release_playback_keys();
            // Fullscreen is the window's, not the session's: it still
            // toggles with no game in front (UX-A4), so Back to library
            // from fullscreen never traps the player there.
            if model.quick_menu.is_none() && shortcuts_available {
                let toggles = self.pressed_hotkeys(ui, debugger_open, model.audience, true);
                if !toggles.is_empty() {
                    output.commands.push(ShellCommand::ToggleFullscreen);
                }
            }
        }
        output.rewind_held = self.rewind_key;
        output.fast_forward_held = self.fast_forward_key;
        if self.game_only && self.capture_view(ui, &model, &mut output) {
            return output;
        }
        if fullscreen {
            let editing = settings.is_some();
            if let Some(draw) = settings {
                draw(ui);
            }
            self.fullscreen(ui, &model, workspace.is_some(), editing, &mut output);
            self.show_quick_menu(ui, &model, &mut output);
            self.show_palette(ui, &model, palette_debugger, &mut output);
            return output;
        }
        if self.fullscreen_cursor_until.take().is_some() {
            self.fullscreen_overlay_bottom = None;
            egui::Popup::close_all(ui.ctx());
        }
        if in_front.is_none() {
            self.library.select_initial_game();
        }
        if self.launching.is_some() {
            // The elapsed counter advances without input.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
        }
        let debugger_open = workspace.is_some();
        let window = ui.available_rect_before_wrap();
        // Quiet play lays the menu bar over the window once it is drawn,
        // and only when asked for (UX-A3, F2). A toolbar the player asked
        // for takes its own room, so it never covers the picture (#2120).
        let reveal = quiet.then(|| self.quiet_reveal(ui, window, model.motion));
        if !quiet {
            self.menu(ui, &model, debugger_open, &mut output);
        }
        if self.toolbar_shown(&model) {
            // Behind the library the toolbar keeps the library's few
            // commands; the session's are in the "Now playing" strip.
            let toolbar = ShellModel {
                game: in_front,
                ..model
            };
            self.toolbar(ui, &toolbar, &mut output);
        }
        let chips = |model: &ShellModel<'_>| {
            status::chips(
                model,
                self.slot,
                self.library.scan_progress(),
                self.launching.as_ref(),
                self.library.game_count(),
            )
        };
        // Two machines have a bar each, under their pictures.
        let bars = (in_front.zip(model.sides))
            .filter(|_| self.compare.is_some())
            .map(|(game, sides)| {
                sides.map(|side| {
                    chips(&ShellModel {
                        debug_modified: side.debug_modified,
                        game: Some(RunningGame {
                            paused: side.paused,
                            ..game
                        }),
                        status: side.status,
                        ..model
                    })
                })
            });
        let chips = if bars.is_some() {
            Vec::new()
        } else {
            chips(&model)
        };
        // The Player view's bar lists only exceptions: with none, the
        // picture takes its room too (F3).
        if !chips.is_empty() {
            let frame = design::bar(ui);
            let (lines, height) =
                status::lines(ui, chips, ui.available_width(), frame.inner_margin);
            Panel::bottom("shell status")
                .frame(frame)
                .exact_size(height)
                .show(ui, |ui| output.commands.extend(status::show(ui, lines)));
        }
        if in_front.is_some() {
            self.console_bar(ui, &model, &mut output.commands);
            Self::tape_bar(ui, &model, &mut output.commands);
        }

        // One right-hand dock while editing. Keep the saved view flags
        // intact so closing Settings restores the player's workspace.
        let editing = settings.is_some();
        if let Some(draw) = settings {
            draw(ui);
        }
        let Some(game) = in_front else {
            if let Some(title) = model.background {
                now_playing(ui, title, &mut output.commands);
            }
            egui::CentralPanel::default()
                .frame(Frame::new())
                .show(ui, |ui| {
                    let area = ui.available_rect_before_wrap();
                    if let Some(command) = self
                        .library
                        .show_with_shortcuts(ui, !editing)
                        .map(library_command)
                    {
                        if command.opens_settings() {
                            output.settings_opener = Some(ui.response());
                        }
                        output.commands.push(command);
                    }
                    self.osd(ui, area, model.notice, &mut output.commands);
                });
            self.show_palette(ui, &model, palette_debugger, &mut output);
            return output;
        };

        if !editing
            && self.library.view.performance
            && model.audience.is_developer()
            && let Some(draw) = performance
        {
            performance::dock(ui, draw);
        }
        if !editing
            && self.library.view.cheats
            && let Some(draw) = cheats
        {
            cheats::dock(ui, draw);
        }
        if let Some((debugger, view)) = workspace.filter(|_| !editing) {
            // The workspace answers Continue and Step itself, by this table.
            debugger.keys = self.debugger_keys();
            Panel::right("debugger workspace")
                .resizable(true)
                .default_size(ui.available_width() * 0.6)
                .show(ui, |ui| {
                    // The layout presets head the workspace (UX-A6).
                    debugger.show_presets(ui);
                    ui.separator();
                    output.debug_command = debugger.show(ui, view);
                });
        }
        // Notices start below quiet play's bar while it shows.
        let bar_bottom = reveal
            .filter(|opacity| *opacity > 0.)
            .and(self.quiet.bottom);
        let mut picture_area = None;
        egui::CentralPanel::default()
            .frame(Frame::new())
            .show(ui, |ui| {
                let available = ui.available_rect_before_wrap();
                picture_area = Some(available);
                let mut notice_area = available;
                if let Some(bottom) = bar_bottom.filter(|bottom| *bottom > notice_area.min.y) {
                    notice_area.min.y = bottom.min(notice_area.max.y);
                }
                output.game_rect = Some(physical_rect(ui, available));
                if self.compare.is_some() {
                    self.compare_view(ui, available, &model, true, bars, &mut output);
                } else {
                    output.video_rect = draw_game(
                        ui,
                        available,
                        game.video,
                        model.integer_scaling,
                        model.status.mars_view,
                    );
                }
                self.osd(ui, notice_area, model.notice, &mut output.commands);
                self.guest_toast(ui, notice_area, model.audience);
            });
        if let Some(opacity) = reveal
            && let Some(bottom) =
                self.quiet_bars(ui, &model, window, opacity, debugger_open, &mut output)
            && let Some(mut area) = picture_area
        {
            // The bar may cover the top of the picture: pointer input there is
            // the bar's, not the game's (a light gun's, for one).
            if bottom > area.min.y {
                area.min.y = bottom.min(area.max.y);
            }
            output.game_rect = Some(physical_rect(ui, area));
        }
        self.picker
            .show(ui, game.slots, &mut self.slot, &model, &mut output.commands);
        self.show_quick_menu(ui, &model, &mut output);
        self.show_palette(ui, &model, palette_debugger, &mut output);
        output
    }

    /// The command palette over everything, and the command it ran
    /// (UX-A6). The shell's own view switches apply here; the rest go to
    /// the host.
    fn show_palette(
        &mut self,
        ui: &Ui,
        model: &ShellModel<'_>,
        debugger_open: bool,
        output: &mut ShellOutput,
    ) {
        if !self.palette.is_open() {
            return;
        }
        let entries = self.palette_entries(model, debugger_open);
        let Some(outcome) = self.palette.show(ui, &entries) else {
            return;
        };
        self.palette.close();
        ui.ctx().request_repaint();
        let PaletteOutcome::Run(action) = outcome else {
            return;
        };
        match action {
            PaletteAction::Command(command) => {
                if command.opens_settings() {
                    output.settings_opener = Some(ui.response());
                }
                output.commands.push(command);
            }
            PaletteAction::ToggleToolbar => {
                self.set_toolbar_shown(model, !self.toolbar_shown(model));
            }
            PaletteAction::ToggleCheats => self.library.view.cheats = !self.library.view.cheats,
            PaletteAction::TogglePerformance => {
                self.library.view.performance = !self.library.view.performance;
            }
            PaletteAction::HideInterface => {
                if model.game.is_some() {
                    self.game_only = true;
                }
            }
        }
    }

    /// Whether the toolbar shows where the player is now, which is also the
    /// tick of View → Toolbar (#2120): while a Player's game runs, only if
    /// they asked for it there; over their paused game, by either choice, so
    /// that pausing never takes a requested toolbar away; in fullscreen,
    /// always, along with the menu bar.
    fn toolbar_shown(&self, model: &ShellModel<'_>) -> bool {
        let view = &self.library.view;
        if model.fullscreen_view() {
            true
        } else if model.quiet_play() {
            view.toolbar_in_play
        } else if model.player_game_in_front() {
            view.toolbar || view.toolbar_in_play
        } else {
            view.toolbar
        }
    }

    /// Show or hide the toolbar where the player is now. Over a paused game
    /// the choice holds for play too: a toolbar turned on there must not
    /// vanish on Resume. In fullscreen there is no choice to change.
    fn set_toolbar_shown(&mut self, model: &ShellModel<'_>, shown: bool) {
        if model.fullscreen_view() {
            return;
        }
        let view = &mut self.library.view;
        if model.player_game_in_front() {
            view.toolbar_in_play = shown;
        }
        if !model.quiet_play() {
            view.toolbar = shown;
        }
    }

    /// The command palette is open (UX-A6).
    #[must_use]
    pub const fn palette_open(&self) -> bool {
        self.palette.is_open()
    }

    /// Escape and Guide over a game in front, in the UX-A4 order (module
    /// notes): whatever is open takes them first, then capture mode is
    /// left, then the quick menu opens. With the menu open its own input
    /// handles them ([`QuickMenu::show`]).
    fn session_keys(&mut self, ui: &Ui, model: &ShellModel<'_>, out: &mut Vec<ShellCommand>) {
        if model.game_in_front().is_none() || model.quick_menu.is_some() || model.host_overlay {
            return;
        }
        let guide = crate::pad::pad_actions(ui.ctx()).iter().any(|event| {
            event.pressed && !event.repeat && event.action == crate::pad::PadAction::QuickMenu
        });
        // While typing mode is active, Escape belongs to the typing rule
        // (leaving typing mode or reaching the guest); Guide always opens the
        // quick menu (ADR-0067 §4.2 H7–H8).
        let escape = self.typing.active.is_none()
            && ui.input(|input| {
                input.focused
                    && input.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::Key {
                                key: egui::Key::Escape,
                                pressed: true,
                                repeat: false,
                                modifiers,
                                ..
                            } if modifiers.is_none()
                        )
                    })
            });
        if !guide && !escape {
            return;
        }
        // 1. A menu, a popup, the slot picker or a text field: Escape is
        // theirs; Guide closes them.
        let covered = egui::Popup::is_any_open(ui.ctx())
            || self.picker.is_open()
            || ui.ctx().text_edit_focused()
            || !ui.memory(|memory| memory.is_above_modal_layer(ui.layer_id()));
        if covered {
            if guide {
                egui::Popup::close_all(ui.ctx());
                self.picker.close();
                ui.ctx().request_repaint();
            }
            return;
        }
        // 2. Capture mode: `capture_view` takes Escape; Guide leaves it here.
        if self.game_only {
            if guide {
                self.game_only = false;
                self.fullscreen_overlay_bottom = None;
                self.fullscreen_cursor_until = None;
                ui.ctx().request_repaint();
            }
            return;
        }
        // 3. The quick menu.
        if escape {
            ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        }
        out.push(ShellCommand::OpenQuickMenu);
    }

    /// The host's quick menu over the game in front, and what was chosen.
    fn show_quick_menu(&mut self, ui: &Ui, model: &ShellModel<'_>, output: &mut ShellOutput) {
        let Some(menu) = model.quick_menu else {
            return;
        };
        if model.game_in_front().is_none() {
            return;
        }
        let rewind = Hotkey::RewindField.enabled(model, self.slot) || model.status.rewinding;
        let enabled = QuickMenuItem::ALL.map(|item| match item {
            QuickMenuItem::Resume
            | QuickMenuItem::Controls
            | QuickMenuItem::Settings
            | QuickMenuItem::BackToLibrary => true,
            QuickMenuItem::SaveState => Hotkey::SaveSlot.enabled(model, self.slot),
            QuickMenuItem::LoadState => Hotkey::LoadSlot.enabled(model, self.slot),
            QuickMenuItem::Rewind => rewind,
            QuickMenuItem::Reset => Hotkey::Reset.enabled(model, self.slot),
            QuickMenuItem::Keypad => model.status.keypad,
            QuickMenuItem::TypeInGame => !self.typing.devices.is_empty(),
            QuickMenuItem::TypeInGameSecond => self.typing.devices.len() > 1,
            QuickMenuItem::Console => model.status.console_panel,
        });
        let multiple = self.typing.devices.len() > 1;
        let typing_label = |index: usize| {
            self.typing.devices.get(index).map(|device| {
                let active = self.typing.active == Some(device.path);
                if active {
                    if multiple {
                        t!(
                            "shell-menu-stop-typing-device",
                            device = device.label.as_str()
                        )
                    } else {
                        t!("shell-menu-stop-typing-plain")
                    }
                } else if multiple {
                    t!(
                        "shell-menu-type-in-game-device",
                        device = device.label.as_str()
                    )
                } else {
                    t!("shell-menu-type-in-game")
                }
            })
        };
        self.quick_menu
            .set_typing_labels([typing_label(0), typing_label(1)]);
        self.quick_menu
            .set_screen_keyboard(model.status.console().is_some_and(ConsoleReading::is_xegs));
        let Some(choice) = self.quick_menu.show(ui, menu, enabled, !model.host_overlay) else {
            return;
        };
        let out = &mut output.commands;
        let slot = self.slot;
        match choice.item {
            QuickMenuItem::Resume => out.push(ShellCommand::CloseQuickMenu),
            // The menu stays: the save is written now, or once the game
            // resumes, and the menu says which (UX-A3).
            QuickMenuItem::SaveState => out.push(ShellCommand::SaveSlot(slot)),
            // A loaded state or a reset is played at once.
            QuickMenuItem::LoadState => {
                out.extend([ShellCommand::LoadSlot(slot), ShellCommand::CloseQuickMenu]);
            }
            QuickMenuItem::Reset => {
                out.extend([ShellCommand::Reset, ShellCommand::CloseQuickMenu]);
            }
            QuickMenuItem::Rewind => out.push(ShellCommand::RewindField),
            // The game plays on under the keypad.
            QuickMenuItem::Keypad => {
                out.extend([ShellCommand::CloseQuickMenu, ShellCommand::OpenKeypadForPad]);
            }
            QuickMenuItem::TypeInGame | QuickMenuItem::TypeInGameSecond => {
                let index = usize::from(choice.item == QuickMenuItem::TypeInGameSecond);
                if let Some(device) = self.typing.devices.get(index) {
                    let next = (self.typing.active != Some(device.path)).then_some(device.path);
                    out.extend([ShellCommand::CloseQuickMenu, ShellCommand::SetTyping(next)]);
                }
            }
            QuickMenuItem::Console => {
                out.extend([
                    ShellCommand::CloseQuickMenu,
                    ShellCommand::OpenConsolePanelForPad,
                ]);
            }
            // Release only the menu's pause. A player pause survives.
            QuickMenuItem::Controls => {
                out.extend([ShellCommand::CloseQuickMenu, ShellCommand::OpenControls]);
            }
            QuickMenuItem::Settings => {
                out.extend([ShellCommand::CloseQuickMenu, ShellCommand::OpenSettings]);
            }
            QuickMenuItem::BackToLibrary => out.push(ShellCommand::BackToLibrary),
        }
        if matches!(
            choice.item,
            QuickMenuItem::Controls | QuickMenuItem::Settings
        ) {
            output.settings_opener = choice.response;
        }
    }

    /// Quiet play's menu bar this pass, as an opacity where 0 is hidden
    /// (UX-A3, plan r3 §2.1 F2). It shows for [`QUIET_LINGER`] when play
    /// starts or resumes, and while the pointer is in the band at the
    /// window's top edge or over the bar, a press began there, a menu or the
    /// slot picker is open, or Alt is held. A bar due to leave asks for one
    /// repaint at that moment, never a stream of them, and reduced motion
    /// shows and hides it at once.
    fn quiet_reveal(&mut self, ui: &Ui, window: egui::Rect, motion: Motion) -> f32 {
        let (now, focused, pointer, pressed, alt) = ui.input(|input| {
            (
                input.time,
                input.focused,
                input.pointer.hover_pos(),
                input
                    .pointer
                    .primary_down()
                    .then(|| input.pointer.press_origin())
                    .flatten(),
                input.modifiers.alt,
            )
        });
        if !self.quiet.active {
            self.quiet = QuietChrome {
                active: true,
                until: now + QUIET_LINGER,
                bottom: None,
            };
        }
        let band = window.top() + QUIET_REVEAL_BAND;
        let bottom = self.quiet.bottom.map_or(band, |bottom| bottom.max(band));
        let in_bar = |pos: egui::Pos2| window.contains(pos) && pos.y <= bottom;
        let asked = focused
            && (pointer.is_some_and(in_bar)
                || pressed.is_some_and(in_bar)
                || alt
                || self.picker.is_open()
                || self.open_typing_menu
                || egui::Popup::is_any_open(ui.ctx()));
        if asked {
            self.quiet.until = self.quiet.until.max(now + QUIET_LINGER);
        }
        let shown = now < self.quiet.until;
        if shown
            && !asked
            && let Ok(delay) = std::time::Duration::try_from_secs_f64(self.quiet.until - now)
        {
            ui.ctx().request_repaint_after(delay);
        }
        let opacity = design::motion::animate(
            ui.ctx(),
            egui::Id::unique("quiet play bar"),
            shown,
            motion,
            design::motion::FADE_MS,
        );
        if opacity <= 0. {
            self.quiet.bottom = None;
        }
        opacity
    }

    /// Quiet play's menu bar, laid over the top of the window, or over the
    /// toolbar when the player keeps it (#2120), so that it never moves the
    /// game. Returns the bar's bottom edge, or `None` when
    /// it is hidden.
    fn quiet_bars(
        &mut self,
        ui: &mut Ui,
        model: &ShellModel<'_>,
        window: egui::Rect,
        opacity: f32,
        debugger_open: bool,
        output: &mut ShellOutput,
    ) -> Option<f32> {
        if opacity <= 0. {
            return None;
        }
        let mut overlay = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("quiet play bars")
                .max_rect(window),
        );
        overlay.multiply_opacity(opacity);
        self.bars_overlay = true;
        self.menu(&mut overlay, model, debugger_open, output);
        self.bars_overlay = false;
        let bottom = overlay.available_rect_before_wrap().top();
        self.quiet.bottom = Some(bottom);
        Some(bottom)
    }

    /// OBS captures the presented surface, including anything painted on it.
    /// Use the entire client area even when the pointer touches the top edge.
    fn capture_view(
        &mut self,
        ui: &mut Ui,
        model: &ShellModel<'_>,
        output: &mut ShellOutput,
    ) -> bool {
        let exit = ui.input_mut(|input| {
            input.focused && input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
        });
        if exit || model.game.is_none() {
            self.game_only = false;
            self.fullscreen_overlay_bottom = None;
            self.fullscreen_cursor_until = None;
            ui.ctx().request_repaint();
            return false;
        }
        let area = ui.available_rect_before_wrap();
        output.game_only = true;
        output.game_rect = Some(physical_rect(ui, area));
        if self.compare.is_some() {
            self.compare_view(ui, area, model, false, None, output);
            output.game_rect = Some(physical_rect(ui, area));
        } else if let Some(video) = model.game.and_then(|game| game.video) {
            output.video_rect = draw_game(ui, area, Some(video), model.integer_scaling, None);
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::None);
        true
    }

    /// Whether a menu, popup or dialog is over the fullscreen view, the
    /// host's own ([`ShellModel::host_overlay`]) included.
    fn menu_or_dialog_open(&self, ui: &Ui, model: &ShellModel<'_>) -> bool {
        egui::Popup::is_any_open(ui.ctx())
            || self.picker.is_open()
            // These two are drawn later in the pass that opens them.
            || self.palette.is_open()
            || self.open_typing_menu
            || model.host_overlay
            || model.quick_menu.is_some()
            || !ui.memory(|memory| memory.is_above_modal_layer(ui.layer_id()))
    }

    #[allow(clippy::too_many_lines)] // Fullscreen overlay chrome and edge reveal.
    fn fullscreen(
        &mut self,
        ui: &mut Ui,
        model: &ShellModel<'_>,
        debugger_open: bool,
        editing: bool,
        output: &mut ShellOutput,
    ) {
        let area = ui.available_rect_before_wrap();
        let (now, focused, moved, pointer) = ui.input(|input| {
            (
                input.time,
                input.focused,
                input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::PointerMoved(_))),
                input.pointer.hover_pos(),
            )
        });
        let entering = self.fullscreen_cursor_until.is_none();
        if entering {
            egui::Popup::close_all(ui.ctx());
        }
        // A menu or dialog needs the pointer for as long as it is open, and
        // the two seconds start again once it closes.
        if moved || entering || !focused || self.menu_or_dialog_open(ui, model) {
            self.fullscreen_cursor_until = Some(now + 2.);
        }
        if focused {
            let remaining = self.fullscreen_cursor_until.unwrap_or(now) - now;
            if remaining <= 0. {
                ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            } else if let Ok(delay) = std::time::Duration::try_from_secs_f64(remaining) {
                ui.ctx().request_repaint_after(delay);
            }
        }

        if self.compare.is_some() && model.game.is_some() {
            self.compare_view(ui, area, model, true, None, output);
        } else if let Some(video) = model.game.and_then(|game| game.video) {
            output.video_rect = draw_game(
                ui,
                area,
                Some(video),
                model.integer_scaling,
                model.status.mars_view,
            );
        }
        // With a game, Escape opens the quick menu instead (UX-A4): only
        // the Fullscreen hotkey leaves. A menu, dialog or text field that is
        // open takes this Escape first.
        let exit = focused
            && model.game.is_none()
            && !self.menu_or_dialog_open(ui, model)
            && !ui.ctx().text_edit_focused()
            && ui.input(|input| {
                input.events.iter().any(|event| {
                    matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::Escape,
                            pressed: true,
                            repeat: false,
                            ..
                        }
                    )
                })
            });
        if exit {
            output.commands.push(ShellCommand::ToggleFullscreen);
            return;
        }
        let bars_visible = self.fullscreen_overlay_bottom.is_some();
        let reveal_bottom = self
            .fullscreen_overlay_bottom
            .take()
            .unwrap_or(area.top() + 6.);
        let in_chrome = |pos: egui::Pos2| area.contains(pos) && pos.y <= reveal_bottom;
        let over_chrome = pointer.is_some_and(in_chrome);
        let pressed_in_chrome = ui.input(|input| {
            input.pointer.primary_down() && input.pointer.press_origin().is_some_and(in_chrome)
        });
        let mut notice_area = area;
        output.game_rect = model.game.map(|_| physical_rect(ui, area));
        // With no game there is no picture for the bars to cover, and a pad
        // has no pointer to bring to the top edge (issue 235). The bars
        // stay, and the pad reaches them as it does in the window.
        let idle = model.game.is_none();
        if focused
            && (idle
                || over_chrome
                || pressed_in_chrome
                || self.open_typing_menu
                || (egui::Popup::is_any_open(ui.ctx()) && (!editing || bars_visible)))
        {
            // The bars reserve space in the child, leaving the picture
            // laid out against the entire drawable surface.
            let mut overlay = ui.new_child(egui::UiBuilder::new().id_salt("fullscreen overlay"));
            self.menu(&mut overlay, model, debugger_open, output);
            self.toolbar(&mut overlay, model, output);
            let bottom = overlay.available_rect_before_wrap().top();
            self.fullscreen_overlay_bottom = Some(bottom);
            notice_area.min.y = bottom;
            output.game_rect = model.game.map(|_| physical_rect(ui, notice_area));
            if !idle && !over_chrome && !pressed_in_chrome && !egui::Popup::is_any_open(ui.ctx()) {
                ui.ctx().request_repaint();
            }
        }
        // No status bar in fullscreen: a launch says so over the picture.
        let loading = self.launching.as_ref().map(launching_label);
        let notice = loading_notice(ui, model.notice, loading.as_deref());
        self.osd(ui, notice_area, notice, &mut output.commands);
        if model.game.is_some() {
            self.guest_toast(ui, notice_area, model.audience);
        }
        if let Some(game) = model.game {
            self.picker
                .show(ui, game.slots, &mut self.slot, model, &mut output.commands);
        }
    }

    /// Deferred dialogs must not take input from the visible game.
    #[must_use]
    pub const fn game_only(&self) -> bool {
        self.game_only
    }

    /// Whether the window's own UI holds the input: an open menu or popup,
    /// the slot picker, or a focused text field (including the debugger's).
    /// A host then sends controller input to the UI, never to the game
    /// (Q97). `bridge` is the one this shell is drawn through.
    #[must_use]
    pub fn owns_input(&self, bridge: &crate::UiBridge) -> bool {
        // A guest diagnostic never takes the input: its toast is not modal.
        !self.game_only && (self.picker.is_open() || bridge.captures_keyboard())
    }

    /// The Continue and Step shortcuts of the hotkey table, as the debugger
    /// workspace takes them while it is open.
    #[must_use]
    pub fn debugger_keys(&self) -> crate::debugger::Keys {
        crate::debugger::Keys {
            run: self.hotkeys.binding(Hotkey::Continue),
            step: self.hotkeys.binding(Hotkey::StepInstruction),
            ..Default::default()
        }
    }

    fn refresh_shortcuts(&self, model: &ShellModel<'_>) -> impl Iterator<Item = KeyboardShortcut> {
        use egui::{Key, Modifiers};

        let command = crate::host_modifiers(
            if cfg!(target_os = "macos") {
                Modifiers::MAC_CMD
            } else {
                Modifiers::CTRL
            },
            cfg!(target_os = "macos"),
        );
        let r_is_bound = Hotkey::ALL.into_iter().any(|action| {
            self.hotkeys.binding(action).is_some_and(|binding| {
                binding.logical_key == Key::R && command.matches_exact(binding.modifiers)
            })
        });
        [
            // With a game in front, F5 belongs to the Continue hotkey.
            model
                .game_in_front()
                .is_none()
                .then_some(KeyboardShortcut::new(Modifiers::NONE, Key::F5)),
            (!r_is_bound).then_some(KeyboardShortcut::new(Modifiers::COMMAND, Key::R)),
        ]
        .into_iter()
        .flatten()
    }

    fn refresh_pressed(&self, ui: &Ui, model: &ShellModel<'_>) -> bool {
        ui.input_mut(|input| {
            let mut pressed = false;
            if input.focused {
                input.events.retain(|event| {
                    let egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        repeat,
                        ..
                    } = event
                    else {
                        return true;
                    };
                    if !self.refresh_shortcuts(model).any(|shortcut| {
                        *key == shortcut.logical_key && modifiers.matches_exact(shortcut.modifiers)
                    }) {
                        return true;
                    }
                    pressed |= !repeat;
                    false
                });
            }
            pressed && !self.library.scanning()
        })
    }

    fn give_keyboard_to_game(&self, ui: &Ui, fullscreen: bool) {
        if self.memory_windows == Some(true) && !fullscreen {
            return;
        }
        Self::release_widget_focus(ui);
    }

    pub(crate) fn release_widget_focus(ui: &Ui) {
        // egui reads navigation before this pass and widgets read activation
        // during it. A toolbar click can leave a widget focused. Return the
        // keyboard to gameplay before drawing any widgets, cancelling both
        // pending traversal and activation (including pad arrows/Start).
        ui.memory_mut(|memory| {
            memory.move_focus(egui::FocusDirection::None);
            if let Some(id) = memory.focused() {
                memory.surrender_focus(id);
            }
        });
        ui.input_mut(|input| {
            input.events.retain(|event| {
                !matches!(
                    event,
                    egui::Event::Key {
                        key: egui::Key::Tab
                            | egui::Key::Space
                            | egui::Key::Backspace
                            | egui::Key::Enter
                            | egui::Key::ArrowUp
                            | egui::Key::ArrowDown
                            | egui::Key::ArrowLeft
                            | egui::Key::ArrowRight,
                        ..
                    }
                )
            });
        });
    }

    /// The hotkeys pressed this pass, consumed. `window_only` keeps just
    /// [`Hotkey::Fullscreen`] (the one action without a game in front) and
    /// leaves every other key alone.
    fn pressed_hotkeys(
        &self,
        ui: &Ui,
        debugger_open: bool,
        audience: Audience,
        window_only: bool,
    ) -> Vec<Hotkey> {
        ui.input_mut(|input| {
            let mut actions = Vec::new();
            // The single host-keyboard rule in the platform layer already
            // routes bound guest keys away from the UI; any key reaching here
            // belongs to the desktop (ADR-0067 §4.2 H6).
            if !input.focused {
                return actions;
            }
            input.events.retain(|event| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                let pressed = KeyboardShortcut::new(*modifiers, *key);
                let matches = |binding: KeyboardShortcut| {
                    let shortcut = volume_alias(pressed);
                    shortcut.logical_key == binding.logical_key
                        && shortcut.modifiers.matches_exact(binding.modifiers)
                };
                // The debugger workspace steps over and out on F11.
                let debugger_key = |binding: KeyboardShortcut| {
                    debugger_open && binding.logical_key == egui::Key::F11
                };
                let bound = Hotkey::ALL.into_iter().find(|action| {
                    if debugger_open && matches!(action, Hotkey::Continue | Hotkey::StepInstruction)
                    {
                        return false;
                    }
                    // The Player view has no developer keys: theirs reach the
                    // game like any other key.
                    if action.developer_only() && !audience.is_developer() {
                        return false;
                    }
                    self.hotkeys.binding(*action).is_some_and(|binding| {
                        matches(binding)
                            && !(*action == Hotkey::Fullscreen && debugger_key(binding))
                    })
                });
                // Fullscreen's fixed aliases, unless an action holds them.
                let alias = || {
                    fullscreen_aliases()
                        .into_iter()
                        .any(|alias| matches(alias) && !debugger_key(alias))
                        .then_some(Hotkey::Fullscreen)
                };
                let Some(action) = bound.or_else(alias) else {
                    return true;
                };
                if window_only && action != Hotkey::Fullscreen {
                    return true;
                }
                if !repeat || matches!(action, Hotkey::VolumeUp | Hotkey::VolumeDown) {
                    actions.push(action);
                }
                false
            });
            actions
        })
    }

    /// Sample only the registered reload shortcut; displaced keys are inactive.
    #[must_use]
    pub fn justifier_reload_down(&self, ui: &Ui) -> bool {
        self.hotkey_down(ui, Hotkey::JustifierReload)
    }

    fn hotkey_down(&self, ui: &Ui, action: Hotkey) -> bool {
        self.hotkeys.binding(action).is_some_and(|binding| {
            ui.input(|input| {
                input.focused
                    && input.key_down(binding.logical_key)
                    && input.modifiers.matches_exact(binding.modifiers)
            })
        })
    }

    pub fn release_playback_keys(&mut self) {
        self.rewind_key = false;
        self.fast_forward_key = false;
    }

    fn dispatch(
        &mut self,
        ui: &Ui,
        model: &ShellModel<'_>,
        action: Hotkey,
        out: &mut Vec<ShellCommand>,
    ) {
        // The save key still reaches the host without a completed picture,
        // so that it can say why nothing was saved (Q89).
        let explained =
            action == Hotkey::SaveSlot && model.game.is_some_and(|game| game.video.is_some());
        if !action.enabled(model, self.slot) && !explained {
            return;
        }
        if action.developer_only() && !model.audience.is_developer() {
            return;
        }
        let command = match action {
            Hotkey::VolumeUp => ShellCommand::VolumeUp,
            Hotkey::CycleMarsView => ShellCommand::MarsView(model.status.mars_view.unwrap().next()),
            Hotkey::VolumeDown => ShellCommand::VolumeDown,
            Hotkey::GameReset => ShellCommand::Console(ConsoleSwitch::GameReset),
            Hotkey::ConsoleSelect => ShellCommand::Console(ConsoleSwitch::Select),
            Hotkey::ConsoleColour => ShellCommand::Console(ConsoleSwitch::Colour),
            Hotkey::LeftDifficulty => ShellCommand::Console(ConsoleSwitch::LeftDifficulty),
            Hotkey::RightDifficulty => ShellCommand::Console(ConsoleSwitch::RightDifficulty),
            Hotkey::ConsolePause => ShellCommand::Console(ConsoleSwitch::Pause),
            Hotkey::PocketPower => ShellCommand::PocketPower,
            Hotkey::NeoGeoCoin1 => ShellCommand::NeoGeoCoin1,
            Hotkey::NeoGeoCoin2 => ShellCommand::NeoGeoCoin2,
            Hotkey::NeoGeoTest => ShellCommand::NeoGeoTest,
            Hotkey::NeoGeoService => ShellCommand::NeoGeoService,
            Hotkey::Reset => ShellCommand::Reset,
            Hotkey::Fullscreen => ShellCommand::ToggleFullscreen,
            Hotkey::TogglePause => ShellCommand::TogglePause,
            Hotkey::AdvanceFrame => ShellCommand::AdvanceFrame,
            Hotkey::RewindField => ShellCommand::RewindField,
            Hotkey::FastForwardToggle => ShellCommand::ToggleFastForward,
            Hotkey::RewindHold | Hotkey::FastForwardHold | Hotkey::JustifierReload => return,
            Hotkey::LoadSlot => ShellCommand::LoadSlot(self.slot),
            Hotkey::SaveSlot => ShellCommand::SaveSlot(self.slot),
            Hotkey::Continue => ShellCommand::Continue,
            Hotkey::StepInstruction => ShellCommand::StepInstruction,
            Hotkey::Screenshot => ShellCommand::Screenshot,
            Hotkey::CompareHoldOne
            | Hotkey::CompareHoldTwo
            | Hotkey::CompareAdvanceOne
            | Hotkey::CompareAdvanceTwo => match self.compare_hotkey(action) {
                Some(command) => ShellCommand::Compare(command),
                None => return,
            },
            Hotkey::TypeInGame => {
                let Some(first) = self.typing.devices.first() else {
                    return;
                };
                let next = if self.typing.active.is_some() {
                    None
                } else {
                    Some(first.path)
                };
                ShellCommand::SetTyping(next)
            }
            Hotkey::PreviousSlot | Hotkey::NextSlot => {
                self.slot = self.slot.adjacent(action == Hotkey::NextSlot);
                self.slot_notice_until = ui.input(|input| input.time) + 2.;
                ShellCommand::SelectSlot(self.slot)
            }
        };
        out.push(command);
    }

    #[allow(clippy::too_many_lines)] // This describes the top-level menu layout in order.
    fn menu(
        &mut self,
        ui: &mut Ui,
        model: &ShellModel<'_>,
        debugger_open: bool,
        output: &mut ShellOutput,
    ) {
        let out = &mut output.commands;
        let overlay = model.fullscreen || self.bars_overlay;
        top_bar(ui, overlay, "shell menus", |ui| {
            let config = egui::containers::menu::MenuConfig::new().style(design::menu_style);
            let bar = egui::MenuBar::new()
                .style(design::menu_style)
                .config(config);
            bar.ui(ui, |ui| {
                // One Game menu (UX-A2, plan r3 §2.2 M1): opening, the
                // session, states, Achievements and Quit.
                let game_menu = bar_menu(ui, &t!("shell-menu-game"), |ui| {
                    menu_item(
                        ui,
                        &t!("shell-menu-open-game"),
                        true,
                        ShellCommand::OpenGame,
                        out,
                    );
                    menu_item(
                        ui,
                        &t!("shell-menu-open-with-libretro"),
                        true,
                        ShellCommand::OpenWithLibretroCore,
                        out,
                    );
                    menu_item(
                        ui,
                        &t!("shell-palette-open-tape"),
                        true,
                        ShellCommand::OpenTape,
                        out,
                    );
                    ui.menu_button(t!("shell-menu-start-console"), |ui| {
                        start_console_items(ui, out);
                    });
                    if let Some(disc) = model.status.cd
                        && let Some((open, count, selected)) = disc.tray
                    {
                        let label = if disc.kind == DiscKind::Fds {
                            t!("shell-menu-disk")
                        } else {
                            t!("shell-menu-disc")
                        };
                        ui.menu_button(label, |ui| {
                            disc_items(ui, disc, (open, count, selected), out);
                        });
                    }
                    self.console_link_menu(ui, model, out);
                    let selected = model
                        .game
                        .is_none()
                        .then(|| self.library.selected_loose())
                        .flatten();
                    if model.status.loose_cartridge || selected.is_some() {
                        let label = if selected.is_some_and(|game| {
                            game.catalogue_system == crate::game_list::System::S32x
                                || game.has_mega_cd_pairing()
                        }) {
                            t!("shell-menu-mega-cd-pairing")
                        } else {
                            t!("shell-menu-companion-disc")
                        };
                        ui.menu_button(label, |ui| {
                            if let Some(choice) = crate::game_list::disc_actions(ui, selected) {
                                out.push(ShellCommand::Disc(selected.map(|g| g.id), choice));
                            }
                        });
                    }
                    ui.separator();
                    self.hotkey_item(ui, model, Hotkey::TogglePause, out);
                    self.hotkey_item(ui, model, Hotkey::Reset, out);
                    // Rewinding is held on the toolbar or its key; the item
                    // steps back as the toolbar button does from the keyboard.
                    // Advance frame and Rewind one field are in Debug.
                    menu_item(
                        ui,
                        &t!("shell-menu-rewind"),
                        Hotkey::RewindField.enabled(model, self.slot) || model.status.rewinding,
                        ShellCommand::RewindField,
                        out,
                    );
                    self.hotkey_item(ui, model, Hotkey::FastForwardToggle, out);
                    if model.status.pocket() {
                        self.hotkey_item(ui, model, Hotkey::PocketPower, out);
                    }
                    if model.status.neogeo_mvs() {
                        self.hotkey_item(ui, model, Hotkey::NeoGeoCoin1, out);
                        self.hotkey_item(ui, model, Hotkey::NeoGeoCoin2, out);
                        self.hotkey_item(ui, model, Hotkey::NeoGeoTest, out);
                        self.hotkey_item(ui, model, Hotkey::NeoGeoService, out);
                    }
                    if model.status.neogeo() {
                        menu_item(
                            ui,
                            &t!("shell-palette-neo-geo-manager"),
                            true,
                            ShellCommand::OpenNeoGeoManager,
                            out,
                        );
                    }
                    // The XEGS keyboard is on the Console menu.
                    if model.status.keypad
                        && !model.status.console().is_some_and(ConsoleReading::is_xegs)
                    {
                        menu_item(
                            ui,
                            &t!("shell-menu-keypad"),
                            true,
                            ShellCommand::ToggleKeypad,
                            out,
                        );
                    }
                    if model.status.console_panel {
                        menu_item(
                            ui,
                            &t!("shell-menu-console-panel"),
                            true,
                            ShellCommand::ToggleConsolePanel,
                            out,
                        );
                    }
                    if model.status.stick_calibration {
                        menu_item(
                            ui,
                            &t!("shell-menu-calibrate-stick"),
                            true,
                            ShellCommand::CalibrateStick,
                            out,
                        );
                    }
                    ui.separator();
                    // Previous slot and Next slot stay keys only (M5).
                    self.hotkey_item(ui, model, Hotkey::SaveSlot, out);
                    self.hotkey_item(ui, model, Hotkey::LoadSlot, out);
                    let picker_button = ui.add_enabled(
                        model.game.is_some(),
                        Button::new(t!("shell-menu-state-slots")),
                    );
                    menu_role(ui, &picker_button, Role::MenuItem);
                    item_focus(ui, &picker_button);
                    let picker = picker_button.clicked();
                    if model.status.cd.is_some_and(|disc| {
                        !matches!(
                            disc.kind,
                            DiscKind::NeoGeoCd
                                | DiscKind::Tdo
                                | DiscKind::PcFx { .. }
                                | DiscKind::Psx
                                | DiscKind::Dc
                                | DiscKind::Fds
                        )
                    }) {
                        menu_item(
                            ui,
                            &t!("shell-menu-import-backup-ram"),
                            true,
                            ShellCommand::ImportCdBram,
                            out,
                        );
                        menu_item(
                            ui,
                            &t!("shell-menu-export-backup-ram"),
                            true,
                            ShellCommand::ExportCdBram,
                            out,
                        );
                    }
                    for (save, present) in PceSave::ALL.into_iter().zip(model.status.pce_saves) {
                        if present {
                            pce_save_items(ui, save, out);
                        }
                    }
                    if model.status.memory_cards {
                        menu_item(
                            ui,
                            &t!("shell-menu-memory-cards"),
                            true,
                            ShellCommand::ToggleMemoryCards,
                            out,
                        );
                    }
                    if model.status.clock {
                        menu_item(
                            ui,
                            &t!("shell-menu-clock"),
                            true,
                            ShellCommand::ToggleClock,
                            out,
                        );
                    }
                    if model.status.saves_detached {
                        menu_item(
                            ui,
                            &t!("shell-menu-keep-saves"),
                            true,
                            ShellCommand::KeepSaves,
                            out,
                        );
                    }
                    if model.status.ereader {
                        menu_item(
                            ui,
                            &t!("shell-menu-scan-ereader-card"),
                            true,
                            ShellCommand::ScanEreaderCard,
                            out,
                        );
                    }
                    if model
                        .status
                        .cd
                        .is_some_and(|disc| disc.kind == DiscKind::Tdo)
                    {
                        menu_item(
                            ui,
                            &t!("tdo-nvram-working-export"),
                            true,
                            ShellCommand::ExportCdBram,
                            out,
                        );
                    }
                    if let Some(DiscKind::PcFx { fxbmp }) = model.status.cd.map(|disc| disc.kind) {
                        menu_item(
                            ui,
                            &t!("pcfx-export-internal"),
                            true,
                            ShellCommand::ExportCdBram,
                            out,
                        );
                        if fxbmp {
                            menu_item(
                                ui,
                                &t!("shell-menu-export-pcfx-card"),
                                true,
                                ShellCommand::ExportPcfxCard,
                                out,
                            );
                        }
                    }
                    ui.separator();
                    achievements_item(ui, model, out);
                    // The one Screenshot item (M8); the toolbar has the button.
                    self.hotkey_item(ui, model, Hotkey::Screenshot, out);
                    ui.separator();
                    // The slot UX-A2 kept for the background session (UX-A4).
                    if model.background.is_some() {
                        menu_item(
                            ui,
                            &t!("shell-menu-return-to-game"),
                            true,
                            ShellCommand::ReturnToGame,
                            out,
                        );
                    } else {
                        menu_item(
                            ui,
                            &t!("shell-menu-back-to-library"),
                            model.game.is_some(),
                            ShellCommand::BackToLibrary,
                            out,
                        );
                    }
                    menu_item(
                        ui,
                        &t!("shell-palette-stop"),
                        model.game.is_some(),
                        ShellCommand::CloseGame,
                        out,
                    );
                    menu_item(ui, &t!("shell-menu-quit"), true, ShellCommand::Quit, out);
                    if picker {
                        ui.close();
                    }
                    picker
                });
                if game_menu.inner == Some(true) {
                    self.picker.open(game_menu.response.id, self.slot);
                }
                self.picker.restore_focus(ui, game_menu.response.id);
                menu_title(ui, &game_menu);
                self.console_menu(ui, model, out);

                let menu = bar_menu(ui, &t!("shell-menu-settings"), |ui| {
                    menu_item(
                        ui,
                        &t!("shell-menu-open-settings"),
                        true,
                        ShellCommand::OpenSettings,
                        out,
                    );
                    menu_item(
                        ui,
                        &t!("shell-menu-controls"),
                        true,
                        ShellCommand::OpenControls,
                        out,
                    );
                    menu_item(
                        ui,
                        &t!("shell-palette-bios"),
                        true,
                        ShellCommand::OpenBios,
                        out,
                    );
                    menu_item(
                        ui,
                        &t!("shell-menu-libretro-cores"),
                        true,
                        ShellCommand::OpenLibretroSettings,
                        out,
                    );
                    // A running game decides: the library selection is not looked up.
                    let selected = model
                        .game
                        .is_none()
                        .then(|| self.library.selected_game())
                        .flatten();
                    if !model.status.no_disc {
                        menu_item(
                            ui,
                            &t!("shell-palette-game-settings"),
                            model.game.is_some() || selected.is_some(),
                            selected.map_or(
                                ShellCommand::OpenGameSettings,
                                ShellCommand::OpenLibraryGameSettings,
                            ),
                            out,
                        );
                    }
                });
                if out.iter().any(ShellCommand::opens_settings) {
                    output.settings_opener = Some(menu.response.clone());
                }
                menu_title(ui, &menu);
                self.sc_input_menu(ui, out);
                self.view_menu(ui, model, out);
                let developer = model.audience.is_developer();
                let tools = bar_menu(ui, &t!("shell-menu-tools"), |ui| {
                    if developer {
                        menu_item(
                            ui,
                            &t!("shell-palette-music"),
                            !model.status.integrity,
                            ShellCommand::OpenMusic,
                            out,
                        );
                    }
                    // Fan-made ROM hacks; the emulator's own approximations
                    // are Accuracy workarounds (M6).
                    if !model.status.no_disc {
                        menu_item(
                            ui,
                            &t!("shell-menu-rom-hacks"),
                            model.game.is_some(),
                            ShellCommand::FindHacks(None),
                            out,
                        );
                        menu_item(
                            ui,
                            &t!("shell-menu-apply-patch-file"),
                            model.game.is_some(),
                            ShellCommand::ApplyPatchFile(None),
                            out,
                        );
                    }
                    if model.status.patched_rom {
                        menu_item(
                            ui,
                            &t!("shell-menu-export-patched-rom"),
                            true,
                            ShellCommand::ExportPatchedRom,
                            out,
                        );
                    }
                    for item in model.status.movie_items() {
                        movie_menu_item(ui, item, out);
                    }
                    if model.status.movie.is_some()
                        || self
                            .compare
                            .as_ref()
                            .is_some_and(|view| view.locked.is_some())
                    {
                        menu_item(
                            ui,
                            &t!("shell-roll-title"),
                            true,
                            ShellCommand::InputRoll,
                            out,
                        );
                    }
                    if model.status.can_play_movie {
                        menu_item(
                            ui,
                            &t!("shell-menu-play-movie"),
                            true,
                            ShellCommand::PlayMovie,
                            out,
                        );
                    }
                    if self.compare.is_some() {
                        // A compare open when the view changed can still be left.
                        ui.separator();
                        menu_item(
                            ui,
                            &t!("shell-palette-leave-compare"),
                            true,
                            ShellCommand::Compare(CompareCommand::Leave),
                            out,
                        );
                    } else if developer {
                        ui.separator();
                        menu_item(
                            ui,
                            &t!("shell-palette-compare"),
                            model.game.is_some(),
                            ShellCommand::CompareWithGame,
                            out,
                        );
                    }
                });
                menu_title(ui, &tools);
                if developer {
                    self.debug_menu(ui, model, debugger_open, out);
                }
                let menu = bar_menu(ui, &t!("shell-menu-help"), |ui| {
                    menu_item(ui, &t!("shell-menu-about"), true, ShellCommand::About, out);
                    ui.separator();
                    // The one place besides Settings and the first run that
                    // switches the view.
                    let mut checked = developer;
                    let toggle = design::menu_indent(ui, |ui| {
                        ui.checkbox(&mut checked, t!("shell-menu-developer-tools"))
                    });
                    menu_role(ui, &toggle, Role::MenuItemCheckBox);
                    ui.ctx().accesskit_node_builder(toggle.id, |node| {
                        node.set_description(t!("shell-menu-developer-tools-description"));
                    });
                    item_focus(ui, &toggle);
                    if toggle.clicked() {
                        out.push(ShellCommand::SetAudience(model.audience.toggled()));
                        ui.close();
                    }
                });
                menu_title(ui, &menu);
            });
        });
    }

    fn sc_input_menu(&mut self, ui: &mut Ui, out: &mut Vec<ShellCommand>) {
        if let Some(captured) = self.mouse_capture {
            let title = if captured {
                t!("shell-menu-mouse-captured")
            } else {
                t!("shell-menu-mouse-input")
            };
            let menu = bar_menu(ui, &title, |ui| {
                ui.label(crate::design::text::help(if captured {
                    t!("shell-mouse-release-help")
                } else {
                    t!("shell-mouse-capture-help")
                }));
                ui.label(crate::design::text::help(t!("shell-mouse-buttons-help")));
                menu_item(
                    ui,
                    &if captured {
                        t!("shell-menu-release-mouse")
                    } else {
                        t!("shell-menu-capture-mouse")
                    },
                    true,
                    ShellCommand::MouseCapture(!captured),
                    out,
                );
            });
            menu_title(ui, &menu);
        }
        if !self.typing.devices.is_empty() {
            let active_device = self
                .typing
                .active
                .and_then(|path| self.typing.devices.iter().find(|d| d.path == path));
            let title = if active_device.is_some() {
                t!("shell-menu-keyboard-captured")
            } else {
                t!("shell-menu-keyboard-input")
            };
            let multiple = self.typing.devices.len() > 1;
            let menu = bar_menu(ui, &title, |ui| {
                for device in &self.typing.devices {
                    let active = self.typing.active == Some(device.path);
                    let label = if active {
                        let keys = typing_leave_keys(device.plain_escape);
                        if multiple {
                            t!(
                                "shell-menu-stop-typing-device-keys",
                                device = device.label.as_str(),
                                keys = keys
                            )
                        } else {
                            t!("shell-menu-stop-typing", keys = keys)
                        }
                    } else if multiple {
                        t!(
                            "shell-menu-type-in-game-device",
                            device = device.label.as_str()
                        )
                    } else {
                        t!("shell-menu-type-in-game")
                    };
                    let next = (!active).then_some(device.path);
                    menu_item(ui, &label, true, ShellCommand::SetTyping(next), out);
                }
            });
            if std::mem::take(&mut self.open_typing_menu) {
                egui::Popup::open_id(ui.ctx(), egui::Popup::menu(&menu.response).get_id());
                ui.ctx().request_repaint();
            }
            menu_title(ui, &menu);
        }
    }

    fn console_link_items(&self, model: &ShellModel<'_>) -> [(String, bool, ShellCommand); 4] {
        let selected = self
            .library
            .selected_game_gear()
            .filter(|_| model.game.is_none());
        let handhelds = model.status.can_link_handhelds;
        [
            (t!("gb-link-menu"), handhelds, ShellCommand::LinkGameBoys),
            (
                t!("lynx-link-menu"),
                handhelds,
                ShellCommand::LinkAtariLynxes,
            ),
            (
                t!("gba-link-menu"),
                handhelds,
                ShellCommand::LinkGameBoyAdvances,
            ),
            (
                t!("shell-menu-link-game-gears"),
                model.status.can_link_gg || selected.is_some(),
                ShellCommand::LinkGameGears(selected),
            ),
        ]
    }

    fn console_link_menu(&self, ui: &mut Ui, model: &ShellModel<'_>, out: &mut Vec<ShellCommand>) {
        let items = self.console_link_items(model);
        ui.add_enabled_ui(items.iter().any(|(_, enabled, _)| *enabled), |ui| {
            ui.menu_button(t!("shell-menu-link-consoles"), |ui| {
                for (label, enabled, command) in items {
                    menu_item(ui, &label, enabled, command, out);
                }
            });
        });
        if let Some(linked) = model.status.linked_gg {
            ui.menu_button(t!("shell-menu-audio-focus"), |ui| {
                for (seat_b, label) in [
                    (false, t!("shell-menu-game-gear-a-left")),
                    (true, t!("shell-menu-game-gear-b-right")),
                ] {
                    let chosen = linked.audio_b == seat_b;
                    if design::menu_indent(ui, |ui| ui.radio(chosen, label)).clicked() {
                        out.push(ShellCommand::GgAudioFocus { seat_b });
                        ui.close();
                    }
                }
            });
        }
    }

    fn capture_menu_item(&mut self, ui: &mut Ui, running: bool) {
        let label = t!("shell-menu-hide-interface");
        let capture = ui.add_enabled(
            running,
            Button::new(label.as_str()).shortcut_text(t!("shell-menu-hide-interface-shortcut")),
        );
        menu_role(ui, &capture, Role::MenuItem);
        ui.ctx().accesskit_node_builder(capture.id, |node| {
            node.set_label(label);
            node.set_description(t!("shell-menu-hide-interface-description"));
        });
        item_focus(ui, &capture);
        if capture.clicked() {
            self.game_only = true;
            capture.surrender_focus();
            ui.close();
            ui.ctx().request_repaint();
        }
    }

    #[allow(clippy::too_many_lines)] // View menu items and capture/scaling toggles.
    fn view_menu(&mut self, ui: &mut Ui, model: &ShellModel<'_>, out: &mut Vec<ShellCommand>) {
        let menu = bar_menu(ui, &t!("shell-menu-view"), |ui| {
            let shortcut = self
                .refresh_shortcuts(model)
                .map(|key| ui.ctx().format_shortcut(&key))
                .collect::<Vec<_>>()
                .join(" / ");
            let refresh = t!("shell-palette-refresh-library");
            let button = Button::new(refresh.as_str()).shortcut_text(&shortcut);
            let response = ui.add_enabled(!self.library.scanning(), button);
            menu_role(ui, &response, Role::MenuItem);
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_label(refresh);
                if !shortcut.is_empty() {
                    node.set_keyboard_shortcut(shortcut);
                }
            });
            item_focus(ui, &response);
            if response.clicked() {
                out.push(ShellCommand::RefreshLibrary);
                ui.close();
            }
            ui.separator();
            let locked = model.fullscreen_view();
            let mut shown = self.toolbar_shown(model);
            let mut toggle = design::menu_indent(ui, |ui| {
                ui.add_enabled(
                    !locked,
                    egui::Checkbox::new(&mut shown, t!("shell-menu-toolbar")),
                )
            });
            menu_role(ui, &toggle, Role::MenuItemCheckBox);
            item_focus(ui, &toggle);
            if locked {
                let reason = t!("shell-menu-toolbar-fullscreen");
                ui.ctx().accesskit_node_builder(toggle.id, |node| {
                    node.set_description(reason.as_str());
                });
                toggle = toggle.on_disabled_hover_text(reason);
            }
            if toggle.clicked() {
                self.set_toolbar_shown(model, shown);
                ui.close();
            }
            let toggle = design::menu_indent(ui, |ui| {
                ui.checkbox(&mut self.library.view.cheats, t!("shell-menu-cheats"))
            });
            menu_role(ui, &toggle, Role::MenuItemCheckBox);
            item_focus(ui, &toggle);
            if toggle.clicked() {
                ui.close();
            }
            if model.audience.is_developer() {
                let toggle = design::menu_indent(ui, |ui| {
                    ui.checkbox(
                        &mut self.library.view.performance,
                        t!("shell-menu-performance"),
                    )
                });
                menu_role(ui, &toggle, Role::MenuItemCheckBox);
                item_focus(ui, &toggle);
                if toggle.clicked() {
                    ui.close();
                }
            }
            menu_item(
                ui,
                &t!("shell-palette-fullscreen"),
                true,
                ShellCommand::ToggleFullscreen,
                out,
            );
            menu_item(
                ui,
                &t!("shell-menu-living-room"),
                true,
                ShellCommand::EnterLivingRoom,
                out,
            );
            self.capture_menu_item(ui, model.game.is_some());
            mars_view_menu(ui, model, out);
            if let Some(linked) = model.status.linked_gg {
                ui.menu_button(t!("shell-menu-game-gear-screens"), |ui| {
                    for (view, label) in [
                        (GgView::SideBySide, t!("shell-menu-side-by-side")),
                        (GgView::AOnly, t!("shell-menu-game-gear-a-only")),
                        (GgView::BOnly, t!("shell-menu-game-gear-b-only")),
                    ] {
                        let chosen = linked.view == view;
                        if design::menu_indent(ui, |ui| ui.radio(chosen, label)).clicked() {
                            out.push(ShellCommand::GgView(view));
                            ui.close();
                        }
                    }
                });
            }
            let scaling = ui.add(Button::selectable(
                model.integer_scaling,
                t!("shell-palette-integer-scaling"),
            ));
            menu_role(ui, &scaling, Role::MenuItemCheckBox);
            ui.ctx().accesskit_node_builder(scaling.id, |node| {
                node.set_toggled(if model.integer_scaling {
                    Toggled::True
                } else {
                    Toggled::False
                });
            });
            item_focus(ui, &scaling);
            if scaling.clicked() {
                out.push(ShellCommand::SetIntegerScaling(!model.integer_scaling));
                ui.close();
            }
            menu_item(
                ui,
                &t!("shell-menu-screen-overlay"),
                model.game.is_some(),
                ShellCommand::ToggleScreenOverlay,
                out,
            );
            // Only offered while the shader is off (M8).
            if model.status.shader_off.is_some() {
                menu_item(
                    ui,
                    &t!("shell-palette-retry-shader"),
                    true,
                    ShellCommand::RetryShader,
                    out,
                );
            }
        });
        menu_title(ui, &menu);
    }

    fn debug_menu(
        &mut self,
        ui: &mut Ui,
        model: &ShellModel<'_>,
        debugger_open: bool,
        out: &mut Vec<ShellCommand>,
    ) {
        let menu = bar_menu(ui, &t!("shell-menu-debug"), |ui| {
            menu_item(
                ui,
                &if model.status.recording_seconds.is_some() {
                    t!("shell-palette-stop-recording")
                } else {
                    t!("shell-palette-record-performance")
                },
                model.game.is_some(),
                ShellCommand::TogglePerformanceRecording,
                out,
            );
            if let Some(seconds) = model.status.recording_seconds {
                design::menu_indent(ui, |ui| {
                    ui.colored_label(design::DARK.danger_text, recording_progress(seconds))
                });
            }

            menu_item(
                ui,
                &if debugger_open {
                    t!("shell-palette-close-debugger")
                } else {
                    t!("shell-palette-open-debugger")
                },
                model.debugger_available(),
                ShellCommand::OpenDebugger,
                out,
            );
            self.debug_viewers(ui, model, out);
            if let Some(notice) = model.status.cd.and_then(|disc| disc.kind.debugger_notice()) {
                design::menu_indent(ui, |ui| ui.weak(notice));
            }
            let text = if model.status.integrity {
                t!("shell-palette-integrity-off")
            } else {
                t!("shell-palette-integrity-on")
            };
            menu_item(
                ui,
                &text,
                model.integrity_available(),
                ShellCommand::SetIntegrityMode(!model.status.integrity),
                out,
            );
            ui.separator();
            self.hotkey_item(ui, model, Hotkey::AdvanceFrame, out);
            self.hotkey_item(ui, model, Hotkey::RewindField, out);
            self.hotkey_item(ui, model, Hotkey::Continue, out);
            self.hotkey_item(ui, model, Hotkey::StepInstruction, out);
        });
        menu_title(ui, &menu);
    }

    fn debug_viewers(&self, ui: &mut Ui, model: &ShellModel<'_>, out: &mut Vec<ShellCommand>) {
        if self.memory_windows.is_some() {
            menu_item(
                ui,
                &t!("shell-palette-memory"),
                !model.status.integrity,
                ShellCommand::OpenMemoryWindow,
                out,
            );
        }
        menu_item(
            ui,
            &if model.status.events_open {
                t!("shell-palette-close-event-viewer")
            } else {
                t!("shell-palette-event-viewer")
            },
            model.events_available(),
            ShellCommand::OpenEvents,
            out,
        );
        for viewer in crate::vdp::Viewer::ALL {
            menu_item(
                ui,
                &viewer_title(viewer, model.status.sms_vdp),
                model.vdp_available(viewer),
                ShellCommand::OpenVdpViewer(viewer),
                out,
            );
        }
    }

    fn hotkey_item(
        &mut self,
        ui: &mut Ui,
        model: &ShellModel<'_>,
        action: Hotkey,
        out: &mut Vec<ShellCommand>,
    ) {
        let shortcut = self
            .hotkeys
            .binding(action)
            .map(|key| ui.ctx().format_shortcut(&key));
        let label = action.menu_label(model);
        let button = Button::new(label.as_str());
        let button = if let Some(text) = &shortcut {
            button.shortcut_text(text.as_str())
        } else {
            button
        };
        let enabled = action.enabled(model, self.slot);
        let mut response = ui.add_enabled(enabled, button);
        let reason = (!enabled
            && action == Hotkey::SaveSlot
            && model.game.is_some_and(|game| game.video.is_some()))
        .then(|| t!("shell-save-needs-picture"));
        if let Some(reason) = &reason {
            response = response.on_disabled_hover_text(reason.as_str());
        }
        // Save state and Load state act on the selected slot, which the
        // previous and next slot keys change.
        let reason = reason.or_else(|| {
            matches!(action, Hotkey::LoadSlot | Hotkey::SaveSlot)
                .then(|| t!("shell-menu-state-slot", slot = self.slot.get()))
        });
        menu_role(ui, &response, Role::MenuItem);
        // `shortcut_text` appends the key to the accessible label; a screen
        // reader gets the key as the item's shortcut instead.
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_label(label);
            if let Some(text) = shortcut {
                node.set_keyboard_shortcut(text);
            }
            if let Some(reason) = reason {
                node.set_description(reason);
            }
        });
        item_focus(ui, &response);
        if response.clicked() {
            self.dispatch(ui, model, action, out);
            ui.close();
        }
    }

    fn capture_hint(ui: &mut Ui, label: &str, hint: String, tone: design::Tone) {
        design::toast(design::Tone::Neutral).show(ui, |ui| {
            // This overlay stacks upward from the picture's bottom edge.
            ui.label(design::text::help(hint));
            let indicator = design::Chip::new(label, tone).show(ui);
            ui.ctx()
                .accesskit_node_builder(indicator.id, |node| node.set_live(Live::Polite));
        });
    }

    fn input_hints(&mut self, ui: &mut Ui, area: egui::Rect) {
        let active_typing = self
            .typing
            .active
            .and_then(|path| self.typing.devices.iter().find(|d| d.path == path));
        let now = ui.input(|input| input.time);
        let mouse = self.mouse_capture.filter(|captured| {
            let start = *self.mouse_hint_started.get_or_insert(now);
            *captured || now < start + 4.
        });
        if mouse == Some(false) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(
                    (self.mouse_hint_started.unwrap() + 4. - now).max(0.),
                ));
        }
        if mouse.is_some() || active_typing.is_some() {
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(area.shrink(design::space::LG))
                    .layout(Layout::bottom_up(egui::Align::Min)),
                |ui| {
                    if let Some(captured) = mouse {
                        Self::capture_hint(
                            ui,
                            &if captured {
                                t!("shell-capture-mouse-captured")
                            } else {
                                t!("shell-capture-mouse-available")
                            },
                            if captured {
                                t!("shell-capture-mouse-release-hint")
                            } else {
                                t!("shell-capture-mouse-capture-hint")
                            },
                            if captured {
                                design::Tone::Accent
                            } else {
                                design::Tone::Neutral
                            },
                        );
                    }
                    if let Some(device) = active_typing {
                        let keys = typing_leave_keys(device.plain_escape);
                        Self::capture_hint(
                            ui,
                            &t!("shell-typing-active", device = device.label.as_str()),
                            t!("shell-typing-release-hint", keys = keys),
                            design::Tone::Accent,
                        );
                    }
                },
            );
        }
    }

    fn osd(
        &mut self,
        ui: &mut Ui,
        area: egui::Rect,
        notice: Option<Notice<'_>>,
        commands: &mut Vec<ShellCommand>,
    ) {
        self.input_hints(ui, area);
        let now = ui.input(|input| input.time);
        let slot_message =
            (self.slot_notice_until > now).then(|| t!("shell-chip-slot", slot = self.slot.get()));
        let notice = notice.filter(|notice| notice.until.is_finite() && notice.until > now);
        let message = notice.or_else(|| {
            slot_message.as_deref().map(|message| Notice {
                reveal_screenshot: false,
                copy_path: None,
                message,
                until: self.slot_notice_until,
            })
        });
        if let Some(Notice {
            message,
            until,
            reveal_screenshot,
            copy_path,
        }) = message
        {
            if let Ok(delay) = std::time::Duration::try_from_secs_f64(until - now) {
                ui.ctx().request_repaint_after(delay);
            }
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(area.shrink(12.))
                    .layout(Layout::top_down(egui::Align::Max)),
                |ui| {
                    design::toast(design::Tone::Neutral).show(ui, |ui| {
                        let said = ui.add(
                            egui::Label::new(RichText::new(message).color(design::DARK.strong))
                                .selectable(false),
                        );
                        if reveal_screenshot
                            && ui
                                .add(
                                    design::Button::secondary(&t!("shell-notice-show-in-folder"))
                                        .small(),
                                )
                                .clicked()
                        {
                            commands.push(ShellCommand::RevealScreenshot);
                        }
                        if let Some(path) = copy_path {
                            let label = if self.path_copied_until > now {
                                t!("shell-guest-copied")
                            } else {
                                t!("shell-notice-copy-path")
                            };
                            if ui.add(design::Button::secondary(&label).small()).clicked() {
                                ui.ctx().copy_text(path.to_owned());
                                self.path_copied_until = now + 2.;
                            }
                        }
                        // Read out when it appears, without taking the focus.
                        ui.ctx()
                            .accesskit_node_builder(said.id, |n| n.set_live(Live::Polite));
                    });
                },
            );
        }
    }
}

impl Shell {
    /// Add the guest diagnostic of `game`, an image that looks like the
    /// player's own build. Nothing pauses the game or takes the input (UX-A1,
    /// plan §2.5 D1): the Developer view shows it as a toast with Copy
    /// prompt, and every view lists it in the game's Details under "Notes for
    /// developers".
    ///
    /// The host decides what an own build is. For a system without a release
    /// catalogue that takes symbols or source beside the image: any other
    /// build there goes through [`Self::note_guest_diagnostic`].
    pub fn show_guest_diagnostic(&mut self, game: GameId, card: GuestCard) {
        self.add_guest_diagnostic(game, card, true);
    }

    /// Add the guest diagnostic of `game`, which may be a released game: the
    /// note in its Details, and nothing over the picture in any view.
    pub fn note_guest_diagnostic(&mut self, game: GameId, card: GuestCard) {
        self.add_guest_diagnostic(game, card, false);
    }

    fn add_guest_diagnostic(&mut self, game: GameId, card: GuestCard, toast: bool) {
        self.library.add_developer_note(game, card.clone());
        if let Some(notes) = self.guest.as_mut().filter(|notes| notes.game == game) {
            notes.cards.push(card);
            notes.toast = toast;
        } else {
            self.guest = Some(GuestNotes {
                game,
                cards: vec![card],
                toast,
                copied_until: 0.,
            });
        }
    }

    /// Forget the running game's diagnostics, toast and notes alike, as
    /// when the player turns them off.
    pub fn clear_guest_diagnostic(&mut self) {
        if let Some(notes) = self.guest.take() {
            self.library.clear_developer_notes(notes.game);
        }
    }

    /// The newest guest diagnostic and the game it belongs to.
    #[must_use]
    pub fn guest_diagnostic(&self) -> Option<(GameId, &GuestCard)> {
        self.guest
            .as_ref()
            .and_then(|notes| notes.cards.last().map(|card| (notes.game, card)))
    }

    /// Every guest diagnostic the game has reported, oldest first.
    #[must_use]
    pub fn guest_diagnostics(&self) -> Option<(GameId, &[GuestCard])> {
        self.guest
            .as_ref()
            .map(|notes| (notes.game, notes.cards.as_slice()))
    }

    /// The card the Developer view's toast shows until it is closed.
    #[must_use]
    pub fn guest_toast_card(&self) -> Option<&GuestCard> {
        self.guest
            .as_ref()
            .filter(|notes| notes.toast)
            .and_then(|notes| notes.cards.last())
    }

    /// The Developer view's toast for the newest guest diagnostic of the
    /// player's own build: its explanation, the prompt offer, Copy prompt and
    /// Close. Not modal; the game keeps running and keeps its input. A
    /// released game and the Player view get nothing over the picture: the
    /// note waits in the game's Details.
    fn guest_toast(&mut self, ui: &mut Ui, area: egui::Rect, audience: Audience) {
        if !audience.is_developer() {
            return;
        }
        let drawn = self.game;
        let Some(notes) = self
            .guest
            .as_mut()
            .filter(|notes| notes.toast && Some(notes.game) == drawn)
        else {
            return;
        };
        let Some(card) = notes.cards.last() else {
            return;
        };
        let now = ui.input(|input| input.time);
        let mut copied_until = notes.copied_until;
        let mut close = false;
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(area.shrink(12.))
                .layout(Layout::top_down(egui::Align::Min)),
            |ui| {
                design::toast(design::Tone::Warning).show(ui, |ui| {
                    ui.set_max_width((area.width() - 48.).clamp(0., 420.));
                    let title = ui.label(design::text::label(card.title.as_str()));
                    ui.ctx()
                        .accesskit_node_builder(title.id, |node| node.set_live(Live::Polite));
                    ui.label(card.body.as_str());
                    // The chrome is translated; the prompt it copies stays in
                    // English on purpose (plan r3 §4.1).
                    ui.label(design::text::help(t!("shell-guest-prompt-offer")));
                    ui.horizontal(|ui| {
                        if ui
                            .add(design::Button::primary(&t!("shell-guest-copy-prompt")).small())
                            .clicked()
                        {
                            ui.ctx().copy_text(card.prompt.clone());
                            copied_until = now + 2.;
                        }
                        close = ui
                            .add(design::Button::secondary(&t!("shell-guest-close")).small())
                            .clicked();
                        if copied_until > now {
                            design::Chip::new(&t!("shell-guest-copied"), design::Tone::Success)
                                .show(ui);
                            if let Ok(delay) =
                                std::time::Duration::try_from_secs_f64(copied_until - now)
                            {
                                ui.ctx().request_repaint_after(delay);
                            }
                        }
                    });
                });
            },
        );
        notes.copied_until = copied_until;
        if close {
            // The note stays in the game's Details.
            notes.toast = false;
        }
    }
}

/// View → 32X video view: one radio per view, and the composite pane's
/// check box while two panes are shown.
fn mars_view_menu(ui: &mut Ui, model: &ShellModel<'_>, out: &mut Vec<ShellCommand>) {
    ui.add_enabled_ui(model.status.mars_view.is_some(), |ui| {
        ui.menu_button(t!("shell-menu-mars-view"), |ui| {
            for view in top_host_api::S32xView::ALL {
                let chosen = model.status.mars_view.is_some_and(|active| {
                    active == view || active.panes() == 3 && view.panes() == 2
                });
                if design::menu_indent(ui, |ui| ui.radio(chosen, mars_view_name(view))).clicked() {
                    out.push(ShellCommand::MarsView(view));
                    ui.close();
                }
            }
            if let Some(active) = model.status.mars_view.filter(|view| view.panes() >= 2) {
                let mut on = active.panes() == 3;
                if design::menu_indent(ui, |ui| {
                    ui.checkbox(&mut on, t!("shell-mars-view-composite-pane"))
                })
                .changed()
                {
                    out.push(ShellCommand::MarsView(if on {
                        top_host_api::S32xView::SideBySideComposite
                    } else {
                        top_host_api::S32xView::SideBySide
                    }));
                }
            }
        });
    });
}

/// A bar along the window's top: a panel, or with `overlay` a frame laid
/// over the picture (fullscreen and quiet play).
/// The "Now playing" strip at the top of the library while a game runs in
/// the background (UX-A4): its title, Resume and Stop.
fn now_playing(ui: &mut Ui, title: &str, out: &mut Vec<ShellCommand>) {
    Panel::top("shell now playing")
        .frame(design::bar(ui))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(Role::Group);
                    node.set_label(t!("shell-now-playing-region", title = title));
                });
                ui.label(design::text::help(t!("shell-now-playing")));
                let name = ui.label(RichText::new(title).strong());
                ui.ctx()
                    .accesskit_node_builder(name.id, |node| node.set_live(Live::Polite));
                ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                    // Right to left: Stop sits at the edge, Resume leads.
                    let stop = t!("shell-now-playing-stop");
                    let stop = ui.add(design::Button::secondary(&stop));
                    if stop.clicked() {
                        out.push(ShellCommand::CloseGame);
                    }
                    let resume = t!("shell-now-playing-resume");
                    let resume = ui.add(design::Button::primary(&resume));
                    if resume.clicked() {
                        out.push(ShellCommand::ReturnToGame);
                    }
                });
            });
        });
}

fn top_bar(ui: &mut Ui, overlay: bool, id: &'static str, contents: impl FnOnce(&mut Ui)) {
    if overlay {
        // A Panel clips to its previous height. The overlay needs to draw
        // its full menu and wrapped toolbar on the pass that reveals them.
        // It takes the clicks on its bare parts, so that none reaches a
        // toolbar button hidden under quiet play's menu bar (#2120).
        let bar = egui::UiBuilder::new().id_salt(id).sense(egui::Sense::CLICK);
        ui.scope_builder(bar, |ui| {
            design::bar(ui).show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                contents(ui);
            });
        });
        ui.add_space(-ui.spacing().item_spacing.y);
    } else {
        Panel::top(id).frame(design::bar(ui)).show(ui, contents);
    }
}

/// A menu of the bar: its contents scroll when the window is shorter.
fn bar_menu<R>(
    ui: &mut Ui,
    title: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> InnerResponse<Option<R>> {
    ui.menu_button(title, |ui| design::menu_body(ui, add))
}

/// The focus ring of an item inside a menu, which also scrolls it into
/// view. A bar title is not inside the menu's scroll area and takes
/// [`focus_ring`].
fn item_focus(ui: &Ui, response: &Response) {
    design::focus_ring(ui, response);
    crate::settings::keep_in_view(ui, response);
}

fn menu_item(
    ui: &mut Ui,
    title: &str,
    enabled: bool,
    command: ShellCommand,
    out: &mut Vec<ShellCommand>,
) {
    let response = ui.add_enabled(enabled, Button::new(title));
    menu_role(ui, &response, Role::MenuItem);
    item_focus(ui, &response);
    if response.clicked() {
        out.push(command);
        ui.close();
    }
}

/// A movie command that says why it is disabled, or what to know before it
/// runs.
fn movie_menu_item(ui: &mut Ui, item: status::MovieItem, out: &mut Vec<ShellCommand>) {
    let enabled = item.refused.is_none();
    let mut response = ui.add_enabled(enabled, Button::new(item.label));
    menu_role(ui, &response, Role::MenuItem);
    if enabled {
        item_focus(ui, &response);
    }
    if let Some(said) = item.refused.or(item.help) {
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_description(said.as_str());
        });
        response = if enabled {
            response.on_hover_text(said)
        } else {
            response.on_disabled_hover_text(said)
        };
    }
    if response.clicked() {
        out.push(item.command);
        ui.close();
    }
}

/// Game → import and export one save memory of a PC Engine.
fn pce_save_items(ui: &mut Ui, save: PceSave, out: &mut Vec<ShellCommand>) {
    let (import, export) = match save {
        PceSave::BackupRam => (
            t!("shell-menu-import-backup-ram"),
            t!("shell-menu-export-backup-ram"),
        ),
        PceSave::TennokoeBank => (
            t!("shell-menu-import-tennokoe-bank"),
            t!("shell-menu-export-tennokoe-bank"),
        ),
        PceSave::MemoryBase => (
            t!("shell-menu-import-memory-base"),
            t!("shell-menu-export-memory-base"),
        ),
    };
    menu_item(ui, &import, true, ShellCommand::ImportPceSave(save), out);
    menu_item(ui, &export, true, ShellCommand::ExportPceSave(save), out);
}

/// The BIOS-only boots, in Game → Start console without a game. The
/// systems sidebar's context menu offers the same list (UX-A2, plan r3
/// §2.2 M3), and each sends the command the old "(no disc)" items sent.
fn start_console_items(ui: &mut Ui, out: &mut Vec<ShellCommand>) {
    for boot in ConsoleBoot::ALL {
        menu_item(ui, &t!(boot.message_id()), true, console_command(boot), out);
    }
}

const fn console_command(boot: ConsoleBoot) -> ShellCommand {
    match boot {
        ConsoleBoot::MegaLdUsa => ShellCommand::OpenMegaLd { japan: false },
        ConsoleBoot::MegaLdJapan => ShellCommand::OpenMegaLd { japan: true },
        ConsoleBoot::NeoGeoCd => ShellCommand::OpenNeoGeoCd,
        ConsoleBoot::Tdo => ShellCommand::OpenTdo,
        ConsoleBoot::PcFx => ShellCommand::OpenPcfx,
        ConsoleBoot::Saturn => ShellCommand::OpenSaturn,
        ConsoleBoot::XegsGame => ShellCommand::OpenXegs { basic: false },
        ConsoleBoot::XegsBasic => ShellCommand::OpenXegs { basic: true },
    }
}

/// Game → Disk: eject/insert and side selection for Famicom Disk System images.
fn fds_disk_items(
    ui: &mut Ui,
    disc: &DiscReading,
    (open, count, selected): (bool, u32, u32),
    out: &mut Vec<ShellCommand>,
) {
    menu_item(
        ui,
        &t!("shell-menu-eject-disk"),
        !open,
        ShellCommand::CdTray(true),
        out,
    );
    menu_item(
        ui,
        &t!("shell-menu-insert-disk"),
        open,
        ShellCommand::CdTray(false),
        out,
    );
    if count == 0 {
        return;
    }
    ui.separator();
    for index in 0..count {
        let title = disc
            .titles
            .get(index as usize)
            .cloned()
            .unwrap_or_else(|| t!("shell-menu-disk-side", number = index + 1));
        let label = if index == selected {
            t!("shell-menu-disc-selected", title = title.as_str())
        } else {
            title
        };
        let enabled = open && index != selected;
        let response = ui.add_enabled(enabled, Button::new(&label));
        menu_role(ui, &response, Role::MenuItem);
        item_focus(ui, &response);
        if response.clicked() {
            out.push(ShellCommand::CdDisc(index));
            ui.close();
        } else if !open && index != selected {
            response.on_disabled_hover_text(t!("shell-menu-fds-side-closed"));
        }
    }
}

/// Game → Disc / Disk: the tray and the discs, `LaserDisc` sides, or FDS disk sides.
fn disc_items(
    ui: &mut Ui,
    disc: &DiscReading,
    (open, count, selected): (bool, u32, u32),
    out: &mut Vec<ShellCommand>,
) {
    if disc.kind == DiscKind::Fds {
        fds_disk_items(ui, disc, (open, count, selected), out);
        return;
    }
    menu_item(
        ui,
        &t!("shell-menu-open-tray"),
        !open,
        ShellCommand::CdTray(true),
        out,
    );
    menu_item(
        ui,
        &t!("shell-menu-close-tray"),
        open,
        ShellCommand::CdTray(false),
        out,
    );
    if disc.kind == DiscKind::MegaLd {
        if count > 1 {
            ui.add_enabled_ui(open, |ui| {
                ui.menu_button(t!("shell-menu-flip-side"), |ui| {
                    for (index, label) in disc.titles.iter().enumerate() {
                        let index = u32::try_from(index).expect("bounded side count");
                        let label = if index == selected {
                            t!("shell-menu-disc-selected", title = label.as_str())
                        } else {
                            label.clone()
                        };
                        menu_item(
                            ui,
                            &label,
                            index != selected,
                            ShellCommand::CdDisc(index),
                            out,
                        );
                    }
                })
                .response
                .on_disabled_hover_text(t!("shell-menu-flip-side-closed"));
            });
        } else if let Some(side) = disc.titles.first() {
            menu_item(
                ui,
                side,
                open && selected != 0,
                ShellCommand::CdDisc(0),
                out,
            );
        }
        if count > 0 {
            menu_item(
                ui,
                &t!("shell-menu-no-disc"),
                open && selected != count,
                ShellCommand::CdDisc(count),
                out,
            );
        } else {
            let response = ui.add_enabled(false, Button::new(t!("shell-menu-disc-placeholder")));
            menu_role(ui, &response, Role::MenuItem);
            response.on_disabled_hover_text(t!("shell-menu-disc-mega-ld-hint"));
        }
    } else if count == 0 {
        let response = ui.add_enabled(false, Button::new(t!("shell-menu-disc-placeholder")));
        menu_role(ui, &response, Role::MenuItem);
        response.on_disabled_hover_text(t!("shell-menu-disc-mega-cd-hint"));
    } else {
        for index in 0..count {
            let title = disc
                .titles
                .get(index as usize)
                .cloned()
                .unwrap_or_else(|| t!("shell-menu-disc-number", number = index + 1));
            let label = if index == selected {
                t!("shell-menu-disc-selected", title = title.as_str())
            } else {
                title
            };
            menu_item(ui, &label, open, ShellCommand::CdDisc(index), out);
        }
        menu_item(
            ui,
            &t!("shell-menu-no-disc"),
            open,
            ShellCommand::CdDisc(count),
            out,
        );
    }
}

/// Game → Achievements (E10.1), with the reason when it cannot open.
fn achievements_item(ui: &mut Ui, model: &ShellModel<'_>, out: &mut Vec<ShellCommand>) {
    let (label, enabled, reason) = match model.status.achievements {
        None => (
            t!("shell-menu-achievements-unavailable"),
            false,
            Some(t!("shell-menu-achievements-unavailable-reason")),
        ),
        Some(pill) if pill.state == crate::achievements::AchievementsState::SignedOut => (
            t!("shell-menu-achievements-signed-out"),
            true,
            Some(t!("shell-menu-achievements-signed-out-reason")),
        ),
        Some(_) => (t!("shell-palette-achievements"), true, None),
    };
    let mut response = ui.add_enabled(enabled, Button::new(label));
    if let Some(reason) = &reason {
        response = if enabled {
            response.on_hover_text(reason.as_str())
        } else {
            response.on_disabled_hover_text(reason.as_str())
        };
    }
    menu_role(ui, &response, Role::MenuItem);
    if let Some(reason) = reason {
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_description(reason);
        });
    }
    item_focus(ui, &response);
    if response.clicked() {
        out.push(ShellCommand::OpenAchievements);
        ui.close();
    }
}

/// The line under Record performance while a recording runs: whole seconds
/// of the 120 the recording takes. The Debug menu and the performance panel
/// say it alike.
pub(crate) fn recording_progress(seconds: f64) -> String {
    t!(
        "shell-recording-progress",
        seconds = format!("{seconds:.0}")
    )
}

/// A VDP viewer's name in the Debug menu and the command palette. The
/// Master System's VDP names its tables differently.
pub(crate) fn viewer_title(viewer: crate::vdp::Viewer, sms: bool) -> String {
    use crate::vdp::Viewer;
    t!(match (viewer, sms) {
        (Viewer::Palette, _) => "shell-viewer-palette",
        (Viewer::Tiles, false) => "shell-viewer-tiles",
        (Viewer::Tiles, true) => "shell-viewer-sms-tiles",
        (Viewer::Planes, false) => "shell-viewer-planes",
        (Viewer::Planes, true) => "shell-viewer-sms-planes",
        (Viewer::Sprites, _) => "shell-viewer-sprites",
        (Viewer::Registers, false) => "shell-viewer-registers",
        (Viewer::Registers, true) => "shell-viewer-sms-registers",
    })
}

/// A 32X video view's name in View → 32X video view. Both side-by-side
/// views are one radio item; the composite pane is its check box.
fn mars_view_name(view: top_host_api::S32xView) -> String {
    use top_host_api::S32xView;
    t!(match view {
        S32xView::Composite => "shell-mars-view-composite",
        S32xView::MegaDrive => "shell-mars-view-mega-drive",
        S32xView::Mars => "shell-mars-view-mars",
        S32xView::SideBySide | S32xView::SideBySideComposite => "shell-mars-view-side-by-side",
    })
}

fn menu_role(ui: &Ui, response: &Response, role: Role) {
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_role(role));
}

/// A menu bar title says that it opens a menu, and whether it is open.
fn menu_title<R>(ui: &Ui, menu: &InnerResponse<Option<R>>) {
    let open = menu.inner.is_some();
    ui.ctx().accesskit_node_builder(menu.response.id, |node| {
        node.set_has_popup(HasPopup::Menu);
        node.set_expanded(open);
    });
    focus_ring(ui, &menu.response);
}

fn focus_ring(ui: &Ui, response: &Response) {
    design::focus_ring(ui, response);
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn physical_rect(ui: &Ui, area: egui::Rect) -> Rect {
    let pixel = |point: f32| (point * ui.pixels_per_point()).round() as u32;
    let (x, y) = (pixel(area.left()), pixel(area.top()));
    Rect {
        x,
        y,
        width: pixel(area.right()).saturating_sub(x),
        height: pixel(area.bottom()).saturating_sub(y),
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn draw_game(
    ui: &mut Ui,
    area: egui::Rect,
    video: Option<GameVideo>,
    integer: bool,
    view: Option<top_host_api::S32xView>,
) -> Option<Rect> {
    let Some(video) = video.filter(|video| video.aspect.numerator > 0) else {
        ui.painter().rect_filled(area, 0., Color32::BLACK);
        ui.centered_and_justified(|ui| {
            ui.label(RichText::new(t!("shell-waiting-first-frame")).strong())
        });
        return None;
    };
    // The displayed field may precede the menu selection while paused or
    // rewinding. The adapter picture reports a 4:3 aspect for each pane.
    // Mega Drive and 32X are system names, never translated (plan r3 §4.1).
    let labels: Vec<String> = match (
        view.is_some(),
        video.aspect.numerator,
        video.aspect.denominator.get(),
    ) {
        (true, 8, 3) => vec!["Mega Drive".to_owned(), "32X".to_owned()],
        (true, 12, 3) => vec![
            "Mega Drive".to_owned(),
            "32X".to_owned(),
            t!("shell-mars-pane-composite"),
        ],
        _ => Vec::new(),
    };
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut picture_area = area;
    if !labels.is_empty() {
        picture_area.min.y = (area.top() + font.size + 6.).min(area.bottom());
    }
    let scale = ui.pixels_per_point();
    let pixel = |point: f32| (point * scale).round() as u32;
    let (left, top) = (pixel(area.left()), pixel(picture_area.top()));
    let size = [
        pixel(area.right()).saturating_sub(left),
        pixel(area.bottom()).saturating_sub(top),
    ];
    let scaling = if integer {
        Scaling::IntegerLines(video.native_height)
    } else {
        Scaling::Fit
    };
    let rect = viewport(size, video.aspect, Rotation::R0, scaling);
    let dst = Rect {
        x: left + rect.x,
        y: top + rect.y,
        ..rect
    };
    if dst.width == 0 || dst.height == 0 {
        return None;
    }
    for (i, label) in labels.iter().enumerate() {
        let center = dst.x as f32 + dst.width as f32 * (i as f32 + 0.5) / labels.len() as f32;
        // Painted text has no AccessKit node: `paint_text` lets the
        // pseudo-locale report see it (ADR-0023).
        crate::i18n::paint_text(
            ui.painter(),
            egui::pos2(center / scale, dst.y as f32 / scale - 2.),
            egui::Align2::CENTER_BOTTOM,
            label.as_str(),
            font.clone(),
            Color32::WHITE,
        );
    }
    Some(dst)
}
