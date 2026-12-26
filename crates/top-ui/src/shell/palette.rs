// SPDX-License-Identifier: MPL-2.0
//! The command palette (UX-A6, #1037; plan r3 §7 Track A).
//!
//! # Overview
//!
//! Ctrl+K (⌘K on macOS) opens a searchable list of the shell's commands.
//! The list is one catalogue, [`Shell::palette_entries`], built from the
//! same conditions the menus use and filtered by the one Audience rule,
//! [`Audience::allows`]: the `Player` view never lists a developer command,
//! and the `Developer` view lists every command the `Player` view lists and
//! the developer ones besides (the debugger, frame stepping, the viewers,
//! Music, Compare, the Performance panel, integrity mode and the debugger
//! layout presets).
//!
//! # Input
//!
//! 1. Ctrl+K or ⌘K opens it when the shell's shortcuts are available: no
//!    host window or dialog ([`ShellModel::host_overlay`]), no quick menu,
//!    no menu or popup, no slot picker, no focused text field, no capture
//!    mode, no modal above the shell, and the emulated computer's keyboard
//!    not captured. A hotkey bound to the same shortcut wins.
//! 2. Typing filters the list: every word must appear in the command's
//!    name or its section's name, ignoring case.
//! 3. Up and Down move the selection over the enabled commands, stopping at
//!    the ends. Enter runs the selected command and closes the palette. A
//!    click runs a command too.
//! 4. Escape closes it without running anything. The keys are taken at the
//!    start of the pass, before the quick menu's Escape (UX-A4): with the
//!    palette open, Escape never opens the quick menu. The controller's
//!    East and Guide close it too.
//! 5. A host window, the quick menu or capture mode closes it.
//!
//! # Scope
//!
//! The catalogue lists the menus' fixed commands. It leaves out, on
//! purpose, what only makes sense in its own submenu or on its key: the
//! Disc tray and disc choices, Start console without a game, Game Gear
//! audio focus, the companion disc and Mega CD pairing, the 32X
//! and Game Gear screen views, the mouse and keyboard capture menus, State
//! slots…, the backup RAM import and export, the Atari 2600 console
//! switches, and the keys without a menu item (volume, previous and next
//! slot, the hold keys and the Justifier reload).
//!
//! # References
//!
//! * `crates/top-ui/src/shell/audience.rs` (the Audience gate).
//! * `crates/top-ui/src/shell/quick_menu.rs` (Escape order, UX-A4).
//! * `docs/adr/0023-interface-language.md` (catalogue messages).

use egui::{Id, Key, Modifiers, Response, Role, Sense, TextEdit, Ui, vec2};
use top_i18n::t;

use super::{Audience, Hotkey, Shell, ShellCommand, ShellModel};
use crate::debugger::DebuggerPreset;
use crate::design::{self, radius, size, space, text};
use crate::pad::{PadAction, pad_actions};

/// The shortcut that opens the palette: Ctrl+K, or ⌘K on macOS.
pub const PALETTE_SHORTCUT: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::K);

/// The menu a palette command comes from, searched with its name.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PaletteSection {
    Game,
    Settings,
    View,
    Tools,
    Debug,
    Help,
}

impl PaletteSection {
    /// The catalogue message that names the section (`locales/en-US/shell.ftl`).
    #[must_use]
    pub const fn message_id(self) -> &'static str {
        match self {
            Self::Game => "shell-palette-section-game",
            Self::Settings => "shell-palette-section-settings",
            Self::View => "shell-palette-section-view",
            Self::Tools => "shell-palette-section-tools",
            Self::Debug => "shell-palette-section-debug",
            Self::Help => "shell-palette-section-help",
        }
    }

    /// The section's name in the interface language.
    #[must_use]
    pub fn label(self) -> String {
        t!(self.message_id())
    }
}

/// What a palette command does: a shell command for the host, or one of
/// the shell's own view switches.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PaletteAction {
    Command(ShellCommand),
    /// View → Toolbar.
    ToggleToolbar,
    /// View → Cheats.
    ToggleCheats,
    /// View → Performance (Developer view).
    TogglePerformance,
    /// View → Hide interface (for capture).
    HideInterface,
}

/// One command of the palette's catalogue.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaletteEntry {
    pub action: PaletteAction,
    pub section: PaletteSection,
    /// The command's name in the interface language.
    pub label: String,
    /// Whether it can run now. A disabled command is listed, greyed, and
    /// skipped by the selection.
    pub enabled: bool,
    /// The view that offers it. `Player` commands are in both views.
    pub audience: Audience,
}

impl PaletteEntry {
    /// Whether every word of `query` appears in the command's name or its
    /// section's name, ignoring case. An empty query matches everything.
    #[must_use]
    pub fn matches(&self, query: &str) -> bool {
        let haystack = format!("{} {}", self.label, self.section.label()).to_lowercase();
        query
            .split_whitespace()
            .all(|word| haystack.contains(&word.to_lowercase()))
    }
}

/// The catalogue being built, in menu order.
struct Catalog(Vec<PaletteEntry>);

impl Catalog {
    fn add(
        &mut self,
        section: PaletteSection,
        audience: Audience,
        label: String,
        enabled: bool,
        action: PaletteAction,
    ) {
        self.0.push(PaletteEntry {
            action,
            section,
            label,
            enabled,
            audience,
        });
    }

    /// A shell command the `Player` view offers.
    fn player(
        &mut self,
        section: PaletteSection,
        label: String,
        enabled: bool,
        command: ShellCommand,
    ) {
        self.add(
            section,
            Audience::Player,
            label,
            enabled,
            PaletteAction::Command(command),
        );
    }

    /// A shell command only the `Developer` view offers.
    fn developer(
        &mut self,
        section: PaletteSection,
        label: String,
        enabled: bool,
        command: ShellCommand,
    ) {
        self.add(
            section,
            Audience::Developer,
            label,
            enabled,
            PaletteAction::Command(command),
        );
    }
}

impl Shell {
    /// Every command the palette offers in `model`'s view, in menu order:
    /// Game, Settings, View, Tools, Debug and Help. Each is enabled as its
    /// menu item is. `debugger_open` names Debug → Open or Close debugger.
    #[must_use]
    #[allow(clippy::too_many_lines)] // One catalogue, in the menus' order.
    pub fn palette_entries(
        &self,
        model: &ShellModel<'_>,
        debugger_open: bool,
    ) -> Vec<PaletteEntry> {
        use PaletteSection::{Debug, Game, Help, Settings, Tools, View};
        let mut list = Catalog(Vec::new());
        let game = model.game.is_some();
        let slot = self.slot;
        let hotkey =
            |list: &mut Catalog, section: PaletteSection, action: Hotkey, command: ShellCommand| {
                list.add(
                    section,
                    action.audience(),
                    action.menu_label(model),
                    action.enabled(model, slot),
                    PaletteAction::Command(command),
                );
            };

        list.player(
            Game,
            t!("shell-menu-open-game"),
            true,
            ShellCommand::OpenGame,
        );
        list.player(
            Game,
            t!("shell-menu-open-with-libretro"),
            true,
            ShellCommand::OpenWithLibretroCore,
        );
        list.player(
            Game,
            t!("shell-palette-open-tape"),
            true,
            ShellCommand::OpenTape,
        );
        for (label, enabled, command) in self.console_link_items(model) {
            let label = if matches!(command, ShellCommand::LinkGameGears(_)) {
                label
            } else {
                t!("shell-palette-link-console", console = label)
            };
            list.player(Game, label, enabled, command);
        }
        hotkey(
            &mut list,
            Game,
            Hotkey::TogglePause,
            ShellCommand::TogglePause,
        );
        hotkey(&mut list, Game, Hotkey::Reset, ShellCommand::Reset);
        list.player(
            Game,
            t!("shell-menu-rewind"),
            Hotkey::RewindField.enabled(model, slot) || model.status.rewinding,
            ShellCommand::RewindField,
        );
        hotkey(
            &mut list,
            Game,
            Hotkey::FastForwardToggle,
            ShellCommand::ToggleFastForward,
        );
        if model.status.pocket() {
            hotkey(
                &mut list,
                Game,
                Hotkey::PocketPower,
                ShellCommand::PocketPower,
            );
        }
        if model.status.neogeo_mvs() {
            hotkey(
                &mut list,
                Game,
                Hotkey::NeoGeoCoin1,
                ShellCommand::NeoGeoCoin1,
            );
            hotkey(
                &mut list,
                Game,
                Hotkey::NeoGeoCoin2,
                ShellCommand::NeoGeoCoin2,
            );
            hotkey(
                &mut list,
                Game,
                Hotkey::NeoGeoTest,
                ShellCommand::NeoGeoTest,
            );
            hotkey(
                &mut list,
                Game,
                Hotkey::NeoGeoService,
                ShellCommand::NeoGeoService,
            );
        }
        if model.status.saves_detached {
            list.player(
                Game,
                t!("shell-menu-keep-saves"),
                true,
                ShellCommand::KeepSaves,
            );
        }
        if model.status.memory_cards {
            list.player(
                Game,
                t!("shell-menu-memory-cards"),
                true,
                ShellCommand::ToggleMemoryCards,
            );
        }
        if model.status.clock {
            list.player(
                Game,
                t!("shell-menu-clock"),
                true,
                ShellCommand::ToggleClock,
            );
        }
        if model.status.neogeo() {
            list.player(
                Game,
                t!("shell-palette-neo-geo-manager"),
                true,
                ShellCommand::OpenNeoGeoManager,
            );
        }
        if model.status.keypad {
            let xegs = model
                .status
                .console()
                .is_some_and(super::ConsoleReading::is_xegs);
            let (name, command) = if xegs {
                (
                    t!("a8-console-screen-keyboard"),
                    ShellCommand::ShowXegsKeyboard,
                )
            } else {
                (t!("shell-menu-keypad"), ShellCommand::ToggleKeypad)
            };
            list.player(Game, name, true, command);
        }
        if !self.typing.devices.is_empty() {
            let multiple = self.typing.devices.len() > 1;
            for device in &self.typing.devices {
                let active = self.typing.active == Some(device.path);
                let label = if active {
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
                };
                let next = (!active).then_some(device.path);
                let shortcut = (!multiple && !active)
                    .then(|| self.hotkeys.binding(Hotkey::TypeInGame))
                    .flatten();
                list.0.push(PaletteEntry {
                    section: Game,
                    audience: Audience::Player,
                    label,
                    shortcut,
                    enabled: true,
                    action: PaletteAction::Command(ShellCommand::SetTyping(next)),
                });
            }
        }
        if model.status.console_panel {
            list.player(
                Game,
                t!("shell-menu-console-panel"),
                true,
                ShellCommand::ToggleConsolePanel,
            );
        }
        if model.status.stick_calibration {
            list.player(
                Game,
                t!("shell-menu-calibrate-stick"),
                true,
                ShellCommand::CalibrateStick,
            );
        }
        hotkey(
            &mut list,
            Game,
            Hotkey::SaveSlot,
            ShellCommand::SaveSlot(slot),
        );
        hotkey(
            &mut list,
            Game,
            Hotkey::LoadSlot,
            ShellCommand::LoadSlot(slot),
        );
        list.player(
            Game,
            t!("shell-palette-achievements"),
            model.status.achievements.is_some(),
            ShellCommand::OpenAchievements,
        );
        hotkey(
            &mut list,
            Game,
            Hotkey::Screenshot,
            ShellCommand::Screenshot,
        );
        if model.background.is_some() {
            list.player(
                Game,
                t!("shell-menu-return-to-game"),
                true,
                ShellCommand::ReturnToGame,
            );
        } else {
            list.player(
                Game,
                t!("shell-menu-back-to-library"),
                game,
                ShellCommand::BackToLibrary,
            );
        }
        list.player(
            Game,
            t!("shell-palette-stop"),
            game,
            ShellCommand::CloseGame,
        );
        list.player(Game, t!("shell-menu-quit"), true, ShellCommand::Quit);

        list.player(
            Settings,
            t!("shell-menu-open-settings"),
            true,
            ShellCommand::OpenSettings,
        );
        list.player(
            Settings,
            t!("shell-menu-controls"),
            true,
            ShellCommand::OpenControls,
        );
        list.player(
            Settings,
            t!("shell-palette-bios"),
            true,
            ShellCommand::OpenBios,
        );
        list.player(
            Settings,
            t!("shell-menu-libretro-cores"),
            true,
            ShellCommand::OpenLibretroSettings,
        );
        if !model.status.no_disc {
            // A running game decides: the library selection is not looked up.
            let selected = model
                .game
                .is_none()
                .then(|| self.library.selected_game())
                .flatten();
            list.player(
                Settings,
                t!("shell-palette-game-settings"),
                game || selected.is_some(),
                selected.map_or(
                    ShellCommand::OpenGameSettings,
                    ShellCommand::OpenLibraryGameSettings,
                ),
            );
        }

        list.player(
            View,
            t!("shell-palette-refresh-library"),
            !self.library.scanning(),
            ShellCommand::RefreshLibrary,
        );
        list.add(
            View,
            Audience::Player,
            t!("shell-palette-toolbar"),
            // Fullscreen reveals it with the menu bar, whatever the choice.
            !model.fullscreen_view(),
            PaletteAction::ToggleToolbar,
        );
        list.add(
            View,
            Audience::Player,
            t!("shell-palette-cheats"),
            true,
            PaletteAction::ToggleCheats,
        );
        list.add(
            View,
            Audience::Developer,
            t!("shell-palette-performance-panel"),
            true,
            PaletteAction::TogglePerformance,
        );
        list.player(
            View,
            t!("shell-palette-fullscreen"),
            true,
            ShellCommand::ToggleFullscreen,
        );
        list.player(
            View,
            t!("shell-menu-living-room"),
            true,
            ShellCommand::EnterLivingRoom,
        );
        list.add(
            View,
            Audience::Player,
            t!("shell-menu-hide-interface"),
            game,
            PaletteAction::HideInterface,
        );
        list.player(
            View,
            t!("shell-palette-integer-scaling"),
            true,
            ShellCommand::SetIntegerScaling(!model.integer_scaling),
        );
        list.player(
            View,
            t!("shell-menu-screen-overlay"),
            game,
            ShellCommand::ToggleScreenOverlay,
        );
        if model.status.shader_off.is_some() {
            list.player(
                View,
                t!("shell-palette-retry-shader"),
                true,
                ShellCommand::RetryShader,
            );
        }

        list.developer(
            Tools,
            t!("shell-palette-music"),
            !model.status.integrity,
            ShellCommand::OpenMusic,
        );
        if !model.status.no_disc {
            list.player(
                Tools,
                t!("shell-menu-rom-hacks"),
                game,
                ShellCommand::FindHacks(None),
            );
            list.player(
                Tools,
                t!("shell-menu-apply-patch-file"),
                game,
                ShellCommand::ApplyPatchFile(None),
            );
        }
        if model.status.patched_rom {
            list.player(
                Tools,
                t!("shell-menu-export-patched-rom"),
                true,
                ShellCommand::ExportPatchedRom,
            );
        }
        if let Some(label) = model.status.movie_label() {
            list.player(Tools, label, true, ShellCommand::ToggleMovie);
        }
        if model.status.can_record_movie {
            list.player(
                Tools,
                t!("shell-menu-play-movie"),
                true,
                ShellCommand::PlayMovie,
            );
        }
        if let Some(compare) = &self.compare {
            let locked = compare.locked.is_some();
            list.player(
                Tools,
                if locked {
                    t!("shell-compare-lock-on")
                } else {
                    t!("shell-compare-lock-off")
                },
                true,
                ShellCommand::Compare(super::CompareCommand::LockTime(!locked)),
            );
            // A compare open when the view changed can still be left.
            list.player(
                Tools,
                t!("shell-palette-leave-compare"),
                true,
                ShellCommand::Compare(super::CompareCommand::Leave),
            );
        } else {
            list.developer(
                Tools,
                t!("shell-palette-compare"),
                game,
                ShellCommand::CompareWithGame,
            );
        }

        list.developer(
            Debug,
            if model.status.recording_seconds.is_some() {
                t!("shell-palette-stop-recording")
            } else {
                t!("shell-palette-record-performance")
            },
            game,
            ShellCommand::TogglePerformanceRecording,
        );
        list.developer(
            Debug,
            if debugger_open {
                t!("shell-palette-close-debugger")
            } else {
                t!("shell-palette-open-debugger")
            },
            model.debugger_available(),
            ShellCommand::OpenDebugger,
        );
        for preset in DebuggerPreset::ALL {
            list.developer(
                Debug,
                t!("shell-palette-debugger-preset", preset = preset.label()),
                debugger_open || model.debugger_available(),
                ShellCommand::DebuggerPreset(preset),
            );
        }
        if self.memory_windows.is_some() {
            list.developer(
                Debug,
                t!("shell-palette-memory"),
                !model.status.integrity,
                ShellCommand::OpenMemoryWindow,
            );
        }
        list.developer(
            Debug,
            if model.status.events_open {
                t!("shell-palette-close-event-viewer")
            } else {
                t!("shell-palette-event-viewer")
            },
            model.events_available(),
            ShellCommand::OpenEvents,
        );
        for viewer in crate::vdp::Viewer::ALL {
            list.developer(
                Debug,
                super::viewer_title(viewer, model.status.sms_vdp),
                model.vdp_available(viewer),
                ShellCommand::OpenVdpViewer(viewer),
            );
        }
        list.developer(
            Debug,
            if model.status.integrity {
                t!("shell-palette-integrity-off")
            } else {
                t!("shell-palette-integrity-on")
            },
            model.integrity_available(),
            ShellCommand::SetIntegrityMode(!model.status.integrity),
        );
        hotkey(
            &mut list,
            Debug,
            Hotkey::AdvanceFrame,
            ShellCommand::AdvanceFrame,
        );
        hotkey(
            &mut list,
            Debug,
            Hotkey::RewindField,
            ShellCommand::RewindField,
        );
        hotkey(&mut list, Debug, Hotkey::Continue, ShellCommand::Continue);
        hotkey(
            &mut list,
            Debug,
            Hotkey::StepInstruction,
            ShellCommand::StepInstruction,
        );

        list.player(Help, t!("shell-menu-about"), true, ShellCommand::About);
        list.player(
            Help,
            if model.audience.is_developer() {
                t!("shell-palette-developer-tools-off")
            } else {
                t!("shell-palette-developer-tools-on")
            },
            true,
            ShellCommand::SetAudience(model.audience.toggled()),
        );

        let mut entries = list.0;
        entries.retain(|entry| model.audience.allows(entry.audience));
        entries
    }
}

/// One pass's keys for the open palette, taken before anything else in
/// the shell reads them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Navigation {
    up: usize,
    down: usize,
    run: bool,
    close: bool,
}

/// What the palette asks of the shell after a pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PaletteOutcome {
    /// Run the command, the palette closed.
    Run(PaletteAction),
    /// Escape, East, Guide or a click outside: closed, nothing run.
    Close,
}

/// The palette's own state: open or not, the search text and the selection.
#[derive(Debug, Default)]
pub struct CommandPalette {
    open: bool,
    query: String,
    /// Index into the commands the query matches.
    selected: usize,
    /// The search box takes the keyboard on the pass the palette opens.
    focus_search: bool,
    keys: Navigation,
}

impl CommandPalette {
    /// Open with an empty search and the first command selected.
    pub fn open(&mut self) {
        *self = Self {
            open: true,
            focus_search: true,
            ..Self::default()
        };
    }

    /// Close and forget the search.
    pub fn close(&mut self) {
        *self = Self::default();
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// The search text.
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Take this pass's navigation keys while the palette is open, so that
    /// Escape, Enter and the arrows reach neither the quick menu, nor the
    /// hotkeys, nor the search box (module notes, item 4).
    pub(super) fn take_keys(&mut self, ui: &Ui) {
        if !self.open {
            return;
        }
        ui.input_mut(|input| {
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
                if !modifiers.matches_exact(Modifiers::NONE) {
                    return true;
                }
                match key {
                    Key::ArrowUp => self.keys.up += 1,
                    Key::ArrowDown => self.keys.down += 1,
                    Key::Enter if !repeat => self.keys.run = true,
                    Key::Escape if !repeat => self.keys.close = true,
                    // Held Enter or Escape repeats nothing.
                    Key::Enter | Key::Escape => {}
                    _ => return true,
                }
                false
            });
        });
        if pad_actions(ui.ctx()).into_iter().any(|event| {
            event.pressed
                && !event.repeat
                && matches!(event.action, PadAction::Back | PadAction::QuickMenu)
        }) {
            self.keys.close = true;
        }
    }

    /// Draw the palette over everything and return what was asked this
    /// pass. `entries` is the catalogue of [`Shell::palette_entries`].
    pub fn show(&mut self, ui: &Ui, entries: &[PaletteEntry]) -> Option<PaletteOutcome> {
        if !self.open {
            return None;
        }
        let keys = std::mem::take(&mut self.keys);
        let id = Id::unique("shell command palette");
        let search_id = Id::unique("shell command palette search");
        let list_id = Id::unique("shell command palette list");
        let mut chosen = None;
        let shown = design::modal(id).show(ui.ctx(), |ui| {
            let title = t!("shell-palette-title");
            ui.ctx().accesskit_node_builder(id, |node| {
                node.set_label(title.clone());
                node.set_modal();
            });
            design::comfortable(ui);
            ui.set_width(size::DIALOG);
            ui.label(text::heading(title));
            ui.add_space(space::SM);
            let search = ui.add(
                TextEdit::singleline(&mut self.query)
                    .id(search_id)
                    .hint_text(t!("shell-palette-search-hint"))
                    .desired_width(f32::INFINITY),
            );
            if !ui.is_sizing_pass() && std::mem::take(&mut self.focus_search) {
                search.request_focus();
            }
            ui.ctx().accesskit_node_builder(search.id, |node| {
                node.set_label(t!("shell-palette-search"));
            });
            let searched = search.changed();
            if searched {
                self.selected = 0;
            }
            let visible: Vec<&PaletteEntry> = entries
                .iter()
                .filter(|entry| entry.matches(&self.query))
                .collect();
            let enabled: Vec<bool> = visible.iter().map(|entry| entry.enabled).collect();
            self.settle(&enabled);
            // A new search or an arrow key brings the selection into view.
            let moved = searched || keys.up + keys.down > 0;
            for _ in 0..keys.up {
                self.step(&enabled, false);
            }
            for _ in 0..keys.down {
                self.step(&enabled, true);
            }
            if keys.run
                && let Some(entry) = visible.get(self.selected).filter(|entry| entry.enabled)
            {
                chosen = Some(entry.action);
            }
            ui.add_space(space::SM);
            if visible.is_empty() {
                let none = ui.label(text::help(t!("shell-palette-empty")));
                ui.ctx().accesskit_node_builder(none.id, |node| {
                    node.set_live(egui::accesskit::Live::Polite);
                });
            }
            egui::ScrollArea::vertical()
                .id_salt(list_id)
                .max_height(size::CONTROL * 10.)
                .show(ui, |ui| {
                    for (index, entry) in visible.iter().enumerate() {
                        let response = Self::row(ui, entry, index == self.selected, moved);
                        if response.clicked() && entry.enabled {
                            self.selected = index;
                            chosen = Some(entry.action);
                        }
                    }
                });
            design::divider(ui, space::SM);
            ui.label(text::help(t!("shell-palette-hint")));
        });
        if let Some(action) = chosen {
            return Some(PaletteOutcome::Run(action));
        }
        (keys.close || shown.should_close()).then_some(PaletteOutcome::Close)
    }

    /// One command's row: its name, its section at the right, the focus
    /// ring on the selection.
    fn row(ui: &mut Ui, entry: &PaletteEntry, selected: bool, moved: bool) -> Response {
        let section = entry.section.label();
        let button = egui::Button::selectable(selected, entry.label.as_str())
            .shortcut_text(section.clone())
            .min_size(vec2(ui.available_width(), size::CONTROL))
            .sense(Sense::CLICK);
        let response = ui.add_enabled(entry.enabled, button);
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_role(Role::Button);
            node.set_label(entry.label.clone());
            node.set_description(section);
            node.set_selected(selected);
        });
        if selected {
            design::focus_ring_at(ui, response.rect, radius::MD);
            if moved {
                response.scroll_to_me(None);
            }
        }
        response
    }

    /// Keep the selection on an enabled command: the first one when the
    /// selected one is gone or disabled.
    fn settle(&mut self, enabled: &[bool]) {
        if enabled.get(self.selected).copied().unwrap_or(false) {
            return;
        }
        self.selected = enabled.iter().position(|on| *on).unwrap_or(0);
    }

    /// Move the selection one enabled command up or down, stopping at the
    /// ends.
    fn step(&mut self, enabled: &[bool], down: bool) {
        let mut next = self.selected;
        loop {
            next = if down {
                next + 1
            } else if let Some(previous) = next.checked_sub(1) {
                previous
            } else {
                return;
            };
            if next >= enabled.len() {
                return;
            }
            if enabled[next] {
                self.selected = next;
                return;
            }
        }
    }
}

impl Shell {
    /// Ctrl+K or ⌘K, when the palette may open (module notes, item 1).
    /// The key is consumed.
    pub(super) fn palette_pressed(&self, ui: &Ui, model: &ShellModel<'_>) -> bool {
        let bound = Hotkey::ALL.into_iter().any(|action| {
            self.hotkeys.binding(action).is_some_and(|binding| {
                binding.logical_key == PALETTE_SHORTCUT.logical_key
                    && binding.modifiers.matches_exact(PALETTE_SHORTCUT.modifiers)
            })
        });
        if bound
            || model.host_overlay
            || model.quick_menu.is_some()
            || self.game_only
            || self.picker.is_open()
            || egui::Popup::is_any_open(ui.ctx())
            || ui.ctx().text_edit_focused()
            || !ui.memory(|memory| memory.is_above_modal_layer(ui.layer_id()))
        {
            return false;
        }
        ui.input_mut(|input| {
            if !input.focused {
                return false;
            }
            let mut pressed = false;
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
                if *key != PALETTE_SHORTCUT.logical_key
                    || !modifiers.matches_exact(PALETTE_SHORTCUT.modifiers)
                {
                    return true;
                }
                pressed |= !repeat;
                false
            });
            pressed
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{CommandPalette, PaletteAction, PaletteEntry, PaletteSection};
    use crate::shell::{Audience, ShellCommand};

    fn entry(label: &str, section: PaletteSection) -> PaletteEntry {
        PaletteEntry {
            action: PaletteAction::Command(ShellCommand::About),
            section,
            label: label.into(),
            enabled: true,
            audience: Audience::Player,
        }
    }

    #[test]
    fn handheld_link_menu_and_palette_share_commands_and_availability() {
        let shell = super::Shell::default();
        let mut model = super::ShellModel::default();
        let commands = [
            ShellCommand::LinkGameBoys,
            ShellCommand::LinkAtariLynxes,
            ShellCommand::LinkGameBoyAdvances,
        ];
        for idle in [false, true] {
            model.status.can_link_handhelds = idle;
            let items = shell.console_link_items(&model);
            let palette = shell.palette_entries(&model, false);
            for (index, command) in commands.into_iter().enumerate() {
                assert_eq!((items[index].1, items[index].2), (idle, command));
                let entry = palette
                    .iter()
                    .find(|entry| entry.action == PaletteAction::Command(command))
                    .unwrap();
                assert_eq!(entry.section, PaletteSection::Game);
                assert_eq!(entry.enabled, idle);
            }
        }
    }

    #[test]
    fn every_word_must_match_the_name_or_the_section() {
        let save = entry("Save state", PaletteSection::Game);
        assert!(save.matches(""));
        assert!(save.matches("  "));
        assert!(save.matches("SAVE"));
        assert!(save.matches("state save"));
        assert!(save.matches("game st"));
        assert!(!save.matches("save debug"));
        assert!(!save.matches("load"));
    }

    #[test]
    fn the_selection_skips_disabled_commands_and_stops_at_the_ends() {
        let mut palette = CommandPalette::default();
        let enabled = [false, true, false, true, true];
        palette.settle(&enabled);
        assert_eq!(palette.selected, 1);
        palette.step(&enabled, false);
        assert_eq!(palette.selected, 1);
        palette.step(&enabled, true);
        assert_eq!(palette.selected, 3);
        for _ in 0..4 {
            palette.step(&enabled, true);
        }
        assert_eq!(palette.selected, 4);
        palette.settle(&[]);
        assert_eq!(palette.selected, 0);
    }

    #[test]
    fn opening_starts_empty_and_closing_forgets() {
        let mut palette = CommandPalette::default();
        palette.open();
        assert!(palette.is_open() && palette.focus_search);
        palette.query.push_str("debug");
        palette.close();
        assert!(!palette.is_open());
        assert_eq!(palette.query(), "");
    }
}
