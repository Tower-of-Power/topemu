// SPDX-License-Identifier: MPL-2.0
//! Schema-driven settings. The shell owns the config and dispatches changes.
//! Some pages are not schema options (Q68): the library folders and the
//! hotkeys, in the global settings; the controller bindings, in both; and a
//! game's cartridge board, in its own. They appear when the shell supplies
//! them.
mod achievements;
mod bios;
mod controls;
mod library;

use std::collections::BTreeMap;

pub use achievements::{
    AchievementsAuthStatus, AchievementsSettingsEdit, AchievementsSettingsPage,
};
pub use bios::{AlternativeBoot, BiosEdit, BiosPage, BiosRow};
pub use controls::{
    BindingEdit, BindingRow, BindingTarget, ControlsPage, DeviceCatalog, HotkeyRow,
    PROFILE_BINDINGS, PortBindings,
};
pub use library::{Folder, FolderEdit, LibraryFolders, LibraryPictures, PictureCacheLimit};

use crate::design::{self, Tone, size, space, text};
use egui::{
    Align, Button, Checkbox, ComboBox, FocusDirection, Id, IdSalt, Key, Layout, Modifiers,
    Response, RichText, ScrollArea, Sense, Ui, vec2,
};
use top_host_api::{EnhancementClass, HostEvent, HostEventKind, OptionDef, OptionSet, OptionValue};

const INTEGRITY_NOTE: &str =
    "Integrity mode is on, so settings that change how the machine is emulated are locked.";
const LOCKED: &str = "Locked by integrity mode.";
const LOCKED_WHY: &str =
    "Locked by integrity mode, which allows no change to how the machine is emulated.";

/// Use a stable content key for game settings, including any patch identity.
/// The title is supplied separately and can change without losing overrides.
pub struct SettingsModel<'a> {
    /// Schema and baseline values, before applying preferences from either map.
    pub options: &'a dyn OptionSet,
    pub global: &'a BTreeMap<String, String>,
    pub per_game: &'a BTreeMap<String, BTreeMap<String, String>>,
    pub running_game: Option<&'a str>,
    pub integrity_mode: bool,
    pub folders: Option<&'a [(DataFolder, std::path::PathBuf)]>,
    /// The "Library" page of the global settings, if the shell has one.
    pub library: Option<&'a LibraryFolders>,
    pub bios: Option<&'a BiosPage>,
    /// The "Input" page, global or for the game the window is open for.
    pub controls: Option<&'a ControlsPage>,
    /// The "Hotkeys" page of the global settings, one row per action in
    /// [`Hotkey::ALL`](crate::shell::Hotkey::ALL) order.
    pub hotkeys: Option<&'a [HotkeyRow]>,
    /// The "Cartridge" page of a game's settings, for the game the window
    /// is open for ([`SettingsWindow::game`]), if the shell knows its file.
    pub cartridge: Option<&'a CartridgePage>,
    pub playback: Option<PlaybackPage<'a>>,
    pub master_volume: Option<MasterVolumePage>,
    pub save_diagnostic_logs: Option<bool>,
    pub enhanced_psg_running: Option<bool>,
    /// The "RetroAchievements" page of the global settings, if configured.
    pub achievements: Option<&'a AchievementsSettingsPage>,
}

/// Global host output controls shown on the Audio page.
#[derive(Clone, Debug)]
pub struct MasterVolumePage {
    pub percent: u16,
    pub muted: bool,
    pub readout: String,
}

#[derive(Clone, Copy, Debug)]
pub struct PlaybackPage<'a> {
    pub rewind_enabled: bool,
    pub rewind_seconds: u32,
    pub maximum_seconds: u32,
    pub estimated_mib: usize,
    pub budget_mib: usize,
    pub memory_limited: bool,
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
    pub sms_family: bool,
    /// An Atari 2600 cartridge: the choice is a bank-switching scheme.
    pub a2600_scheme: bool,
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
    Roms,
}

impl DataFolder {
    pub const ALL: [Self; 9] = [
        Self::Root,
        Self::Config,
        Self::Saves,
        Self::States,
        Self::Screenshots,
        Self::Logs,
        Self::Performance,
        Self::Bios,
        Self::Roms,
    ];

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
            Self::Roms => "ROMs",
        }
    }
}

/// An edit on a page that is not a schema option. The shell applies it to
/// its config and saves; [`SettingsWindow::take_edits`] hands them over.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SettingsEdit {
    Folder(FolderEdit),
    Bios(BiosEdit),
    Achievements(AchievementsSettingsEdit),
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
    SaveDiagnosticLogs(bool),
    RewindEnabled(bool),
    RewindSeconds(u32),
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

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum Page {
    Folders,
    Library,
    Controls,
    Hotkeys,
    Bios,
    Achievements,
    Playback,
    Cartridge,
    /// A schema category by key, or `None` for options in no category.
    Schema(Option<String>),
}

struct OpenSettings {
    game: Option<(String, String)>,
    return_focus: Option<Id>,
    page: Page,
    /// The selected page's button, the page list's one Tab stop.
    nav: Option<Id>,
    first_pass: bool,
    /// Keep the page chosen at opening instead of the first one.
    pinned: bool,
    cartridge_only: bool,
    library: library::State,
    controls: controls::State,
    achievements: achievements::State,
}

/// A modal in the shell's egui surface. Draw it after the screen that opened it.
#[derive(Default)]
pub struct SettingsWindow {
    open: Option<OpenSettings>,
    restore_focus: Option<Id>,
    edits: Vec<SettingsEdit>,
}

impl SettingsWindow {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn open_global(&mut self, opener: &Response) {
        self.open(opener, None);
    }

    pub fn open_game(&mut self, opener: &Response, key: String, title: String) {
        self.open(opener, Some((key, title)));
    }

    /// Open the global settings on the Controls page, as the menu does.
    pub fn open_controls(&mut self, opener: &Response) {
        self.open(opener, None);
        if let Some(open) = &mut self.open {
            open.page = Page::Controls;
            open.pinned = true;
        }
    }

    /// Open the global settings on the BIOS page.
    pub fn open_bios(&mut self, opener: &Response) {
        self.open(opener, None);
        if let Some(open) = &mut self.open {
            open.page = Page::Bios;
            open.pinned = true;
        }
    }

    /// Open the global settings on the RetroAchievements page.
    pub fn open_achievements(&mut self, opener: &Response) {
        self.open(opener, None);
        if let Some(open) = &mut self.open {
            open.page = Page::Achievements;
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

    /// Open a game's settings on its Cartridge page, as a refusal's
    /// "Choose a cartridge board" does.
    pub fn open_cartridge(&mut self, opener: &Response, key: String, title: String) {
        self.open(opener, Some((key, title)));
        if let Some(open) = &mut self.open {
            open.page = Page::Cartridge;
            open.pinned = true;
        }
    }

    /// Show only the Cartridge page for a game whose system is unresolved.
    pub fn open_cartridge_system(&mut self, opener: &Response, key: String, title: String) {
        self.open_cartridge(opener, key, title);
        if let Some(open) = &mut self.open {
            open.cartridge_only = true;
        }
    }

    /// The game key the window is open for, or `None` for the global
    /// settings or a closed window.
    #[must_use]
    pub fn game(&self) -> Option<&str> {
        self.open
            .as_ref()?
            .game
            .as_ref()
            .map(|(key, _)| key.as_str())
    }

    fn open(&mut self, opener: &Response, game: Option<(String, String)>) {
        self.open = Some(OpenSettings {
            game,
            return_focus: opener.ctx.memory(egui::Memory::focused).or(Some(opener.id)),
            page: Page::Schema(None),
            nav: None,
            first_pass: true,
            pinned: false,
            cartridge_only: false,
            library: library::State::default(),
            controls: controls::State::default(),
            achievements: achievements::State::default(),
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

    pub fn show(&mut self, ui: &Ui, model: &SettingsModel<'_>) -> Vec<SettingsChange> {
        let Some(open) = &mut self.open else {
            // The modal owned the foreground on the closing pass. Restore
            // focus after laying out the screen without it.
            if let Some(id) = self.restore_focus.take() {
                ui.memory_mut(|m| m.request_focus(id));
                ui.ctx().request_repaint();
            }
            return Vec::new();
        };
        let id = ui.make_persistent_id("settings window");
        let edits = &mut self.edits;
        let dialog = design::modal(id).show(ui.ctx(), |ui| open.draw(ui, model, edits));
        if dialog.inner.0 || dialog.should_close() {
            self.restore_focus = open.return_focus;
            self.open = None;
            ui.ctx().request_repaint();
        }
        dialog.inner.1
    }
}

impl OpenSettings {
    fn draw(
        &mut self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        edits: &mut Vec<SettingsEdit>,
    ) -> (bool, Vec<SettingsChange>) {
        // A capture takes every key before any control can act on it.
        let taken = self.controls.swallow_keys(ui);
        if let Some(index) = self.controls.capturing_hotkey() {
            self.hotkey_capture(index, &taken, model, edits);
        }
        let surface = ui.ctx().content_rect().size();
        let width = (surface.x - 56.).clamp(0., 700.);
        let max_height = match &self.page {
            Page::Bios | Page::Achievements => 575.,
            Page::Schema(Some(key)) if key == "ngcd" || key == "ngp" => 640.,
            _ => 490.,
        };
        let height = (surface.y - 56.).clamp(0., max_height);
        ui.set_width(width);
        ui.set_height(height);
        design::comfortable(ui);

        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(egui::Role::Dialog);
            n.set_label("Settings");
        });
        // The title, and beside it whose settings these are.
        ui.horizontal(|ui| {
            ui.label(text::heading("Settings"));
            match &self.game {
                Some((_, title)) => design::Chip::new(title, Tone::Accent).show(ui),
                None => design::Chip::new("Global", Tone::Neutral).show(ui),
            };
        });
        design::divider(ui, space::SM);

        let mut changes = Vec::new();
        // Keep the footer visible while the pages scroll: a divider and
        // one row of buttons.
        let footer = size::CONTROL + 2. * space::SM + 3. * ui.spacing().item_spacing.y + 1.;
        let body_height = (ui.available_height() - footer).max(0.);
        ui.allocate_ui(vec2(width, body_height), |ui| {
            ui.set_height(body_height);
            if model.options.schema().is_empty() && self.extra_pages(model).is_empty() {
                ui.label(RichText::new("No settings available.").strong());
                ui.label(RichText::new("Settings appear when the core provides options.").weak());
                return;
            }
            ui.horizontal_top(|ui| {
                let nav_width = (width * 0.25).min(150.);
                ScrollArea::vertical()
                    .id_salt("settings categories")
                    .max_height(body_height)
                    .show(ui, |ui| {
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            self.pages(ui, model, nav_width);
                        });
                    });
                ui.separator();
                ScrollArea::vertical()
                    .id_salt(("settings page", &self.page))
                    .max_height(body_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            self.draw_selected(ui, model, edits, &mut changes);
                        });
                    });
            });
        });
        design::divider(ui, space::SM);
        let done = ui
            .with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.first_pass && !ui.is_sizing_pass() {
                    let id = ui.next_auto_id();
                    ui.memory_mut(|m| m.request_focus(id));
                    self.first_pass = false;
                }
                let done = ui.add(design::Button::primary("Done"));
                focus_ring(ui, &done);
                done.clicked()
            })
            .inner;
        (done, changes)
    }

    /// The shell's own pages, first in the list: they hold what a player
    /// sets up before anything else (section 6's order).
    fn extra_pages(&self, model: &SettingsModel<'_>) -> Vec<(Page, &'static str)> {
        let mut pages = Vec::new();
        if self.game.is_some() {
            return pages;
        }
        if model.library.is_some() {
            pages.push((Page::Library, "Library"));
        }
        if model.folders.is_some() {
            pages.push((Page::Folders, "Folders"));
        }
        if model.controls.is_some() {
            pages.push((Page::Controls, "Input"));
        }
        if model.hotkeys.is_some() {
            pages.push((Page::Hotkeys, "Hotkeys"));
        }
        if model.bios.is_some() {
            pages.push((Page::Bios, "BIOS"));
        }
        if model.achievements.is_some() {
            pages.push((Page::Achievements, "RetroAchievements"));
        }
        if model.playback.is_some() {
            pages.push((Page::Playback, "Rewind"));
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
        let action = model
            .hotkeys
            .and_then(|rows| rows.get(index))
            .map_or("The hotkey", |row| row.action.as_str());
        match key {
            Key::Escape => self
                .controls
                .finish(format!("Cancelled. {action} is unchanged.")),
            Key::Tab
                if !matches!(
                    crate::shell::Hotkey::ALL.get(index),
                    Some(crate::shell::Hotkey::Reset | crate::shell::Hotkey::FastForwardHold)
                ) || !modifiers.is_none() =>
            {
                self.controls.finish(format!(
                    "Tab moves between controls, so it cannot be a hotkey. {action} is unchanged."
                ));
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

    fn available_pages<'a>(&self, model: &'a SettingsModel<'_>) -> Vec<(Page, &'a str)> {
        if self.cartridge_only {
            return vec![(Page::Cartridge, "Cartridge")];
        }
        let categories = model.options.categories();
        let mut pages = self.extra_pages(model);
        pages.extend(
            categories
                .iter()
                .filter(|category| model.controls.is_none() || category.key != "input")
                .map(|category| {
                    (
                        Page::Schema(Some(category.key.clone())),
                        category.label.as_str(),
                    )
                }),
        );
        if (self.game.is_none()
            || model
                .cartridge
                .is_some_and(|page| page.supports_enhanced_psg))
            && !categories.iter().any(|category| category.key == "audio")
        {
            pages.push((Page::Schema(Some("audio".into())), "Audio"));
        }
        if self.game.is_none() && model.save_diagnostic_logs.is_some()
            || model.options.schema().iter().any(|option| {
                !categories
                    .iter()
                    .any(|category| Some(category.key.as_str()) == option.category.as_deref())
            })
        {
            pages.push((Page::Schema(None), "General"));
        }
        // A game's own pages come last, so its settings still open on the
        // machine's.
        if self.game.is_some() && model.controls.is_some() {
            pages.push((Page::Controls, "Input"));
        }
        if self.game.is_some() && model.cartridge.is_some() {
            pages.push((Page::Cartridge, "Cartridge"));
        }
        pages
    }

    fn pages(&mut self, ui: &mut Ui, model: &SettingsModel<'_>, width: f32) {
        let pages = self.available_pages(model);
        let keep = self.pinned && pages.iter().any(|(key, _)| *key == self.page);
        if !keep && (self.first_pass || !pages.iter().any(|(key, _)| *key == self.page)) {
            self.page = pages
                .first()
                .map_or(Page::Schema(None), |(key, _)| key.clone());
        }
        // The list is one Tab stop, the selected page. Up, Down, Home and
        // End on it select another page and take the focus with them.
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
                    (Key::ArrowUp, current.saturating_sub(1)),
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
            if moved {
                // egui read the arrow before this pass; keep it from also
                // moving the focus to a neighbour.
                ui.memory_mut(|m| m.move_focus(FocusDirection::None));
                self.page = pages[target].0.clone();
            }
        }
        ui.set_width(width);
        for (key, label) in pages {
            let selected = self.page == key;
            let id = ui.next_auto_id();
            if selected && (moved || (self.first_pass && !ui.is_sizing_pass())) {
                ui.memory_mut(|m| m.request_focus(id));
                self.first_pass = false;
            }
            let response = ui.add(
                Button::new(())
                    .left_text(label)
                    .truncate()
                    .min_size(vec2(width, size::CONTROL))
                    .frame_when_inactive(selected)
                    .selected(selected)
                    .sense(if selected {
                        Sense::click()
                    } else {
                        Sense::CLICK
                    }),
            );
            if selected {
                self.nav = Some(response.id);
            }
            if response.clicked() {
                response.request_focus();
                self.page = key;
            }
            focus_ring(ui, &response);
        }
    }

    fn draw_selected(
        &mut self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        edits: &mut Vec<SettingsEdit>,
        changes: &mut Vec<SettingsChange>,
    ) {
        if !matches!(self.page, Page::Controls | Page::Hotkeys) {
            self.controls.leave();
        }
        if self.page != Page::Achievements {
            self.achievements.clear_password();
        }
        match (&self.page, model.library, model.cartridge, &self.game) {
            (Page::Folders, ..) => {
                ui.label(text::title("Folders"));
                for (location, path) in model.folders.unwrap_or_default() {
                    let label = match location {
                        DataFolder::Root => "User folder",
                        DataFolder::Config => "Configuration",
                        DataFolder::Roms => "Default ROM folder",
                        _ => location.name(),
                    };
                    ui.push_id(location.name(), |ui| {
                        ui.label(text::label(label));
                        ui.label(path.display().to_string());
                        ui.horizontal(|ui| {
                            for (caption, name, edit) in [
                                (
                                    "Choose folder…",
                                    format!("Choose {label}"),
                                    SettingsEdit::BrowseLocation(*location),
                                ),
                                (
                                    "Reset to default",
                                    format!("Reset {label} to default"),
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
            }
            (Page::Library, Some(folders), ..) => self.library.draw(ui, folders, edits),
            (Page::Bios, ..) => {
                if let Some(page) = model.bios {
                    bios::draw(ui, page, edits);
                }
            }
            (Page::Achievements, ..) => {
                if let Some(page) = model.achievements {
                    self.achievements.draw(ui, page, edits);
                }
            }
            (Page::Cartridge, _, Some(page), Some((game, _))) => {
                if let Some((modem, inserted)) = &page.xband {
                    xband_pair(ui, modem, inserted, edits);
                } else if page.x32cd_pro.is_some() || page.pcb.is_some() {
                    disc_cartridge_section(ui, page, game, edits);
                } else {
                    cartridge_page(ui, page, game, edits, changes);
                }
            }
            (Page::Controls, ..) if model.controls.is_some() => {
                self.controls_page(ui, model, edits, changes);
            }
            (Page::Hotkeys, ..) if model.hotkeys.is_some() => {
                ui.label(text::title("Hotkeys"));
                ui.label(
                    RichText::new(
                        "Hotkeys act on the running game and are the same for every game. \
                         Choose a row, then press the new shortcut.",
                    )
                    .weak(),
                );
                self.controls.note(ui);
                ui.separator();
                self.controls.hotkeys(ui, model.hotkeys.unwrap_or_default());
                if let Some(playback) = model.playback {
                    self.controls
                        .rewind_controller(ui, playback.rewind_controller);
                }
            }
            (Page::Playback, ..) if model.playback.is_some() => {
                playback_page(ui, model.playback.unwrap(), model.integrity_mode, edits);
            }
            _ => self.draw_page(ui, model, changes, edits),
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
        let Some(page) = model.controls else { return };
        let game = self.game.is_some();
        ui.label(text::title("Input"));
        ui.label(
            RichText::new(if game {
                "This game uses the global controls except where a row says otherwise. \
                 Choose a row, then press the key or controller button for it."
            } else {
                "Choose a row, then press the key or controller button for it. \
                 Changes apply at once."
            })
            .weak(),
        );
        self.controls.catalog(ui, &page.catalog, game, edits);
        if page.catalog.selected.is_some() {
            self.controls.note(ui);
            return;
        }
        self.controls.choose_layout(ui, page, edits);
        if game {
            // The game's own rows, or its own device on a port.
            let devices = self
                .game
                .as_ref()
                .and_then(|(key, _)| model.per_game.get(key));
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
            });
            let reset = ui.add_enabled(own, Button::new("Reset this game to global"));
            focus_ring(ui, &reset);
            if reset.clicked() {
                self.controls.leave();
                edits.push(SettingsEdit::Binding(BindingEdit::ResetGame));
            }
        }
        self.controls.note(ui);
        for option in &page.options {
            if !page
                .ports
                .iter()
                .any(|port| port.device.as_ref() == Some(&option.key))
            {
                self.option_row(ui, model, option, changes);
            }
        }
        for (index, port) in page.ports.iter().enumerate() {
            ui.add_space(8.);
            ui.label(
                RichText::new(&port.title)
                    .font(text::semibold(text::MD))
                    .color(design::DARK.strong),
            );
            let device = port.device.as_ref().and_then(|key| {
                page.options
                    .iter()
                    .chain(model.options.schema())
                    .find(|option| &option.key == key)
            });
            if let Some(option) = device {
                self.option_row(ui, model, option, changes);
            }
            let custom = self
                .game
                .as_ref()
                .and_then(|(key, _)| model.per_game.get(key));
            let selected = device.and_then(|option| {
                choice(
                    option,
                    custom
                        .and_then(|values| values.get(&option.key))
                        .map(String::as_str),
                )
                .or_else(|| global_choice(model, option))
            });
            match selected.map(|value| value.key.as_str()) {
                Some("sega-mouse") => {
                    ui.label(text::help("Ctrl+Shift+M captures or releases the mouse. Use the left and right buttons to play."));
                }
                Some("mega-mouse") => {
                    ui.label(text::help("Ctrl+Shift+M captures or releases the mouse. Use the left, right and middle buttons; Enter presses Start when no pad uses that key."));
                }
                Some("saturn-keyboard" | "ps2-low" | "ps2-high" | "xband-keyboard") => {
                    ui.label(text::help("Keyboard Input → Capture keyboard sends physical keys to the game. Ctrl+Alt+Esc releases it. App shortcuts pause while typing."));
                }
                _ => {}
            }
            let gun = index == 1
                && selected.is_some_and(|value| {
                    matches!(value.key.as_str(), "menacer" | "justifier" | "justifiers")
                });
            if gun {
                for key in ["md_gun_crosshair", "md_gun_shot_marker"] {
                    if let Some(option) = model.options.schema().iter().find(|o| o.key == key) {
                        self.option_row(ui, model, option, changes);
                    }
                }
                ui.label("Aim with the mouse.");
                if selected.is_some_and(|value| value.key == "menacer") {
                    ui.label("Left click = trigger/A; right click = A; middle click = B; Enter = Start; C = C.");
                } else {
                    ui.label("Left click = trigger; Enter or right click = Start.");
                    let reload = model
                        .hotkeys
                        .and_then(|rows| rows.get(crate::shell::Hotkey::JustifierReload as usize))
                        .and_then(|row| row.key.as_deref())
                        .unwrap_or("Unbound");
                    ui.label(format!("Reload: {reload} (trigger + offscreen). Rebind Justifier reload in Hotkeys."));
                }
                ui.label("Mouse buttons are fixed. Keyboard Start and Menacer C yield to hotkeys.");
                if selected.is_some_and(|value| value.key == "justifiers") {
                    ui.label("The mouse drives gun 1. Gun 2 stays offscreen until a second input is supported.");
                }
                continue;
            }
            match selected.map(|value| value.key.as_str()) {
                Some("phaser") => {
                    ui.label("Aim with the mouse or touch. Click or tap to pull the trigger.");
                    continue;
                }
                Some("sports-pad") => {
                    ui.label(
                        "Move the mouse over the game. Use the left and right buttons to play.",
                    );
                }
                Some("paddle") => {
                    ui.label("Move across the picture to turn the paddle. Click or tap to fire.")
                        .on_hover_text("Sega Paddle Control (HPD-200)");
                    continue;
                }
                _ => {}
            }
            if !port.rows.is_empty() {
                self.controls.port(ui, index, port, game, edits);
            }
        }
    }

    fn draw_page(
        &mut self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        changes: &mut Vec<SettingsChange>,
        edits: &mut Vec<SettingsEdit>,
    ) {
        let page = match &self.page {
            Page::Schema(key) => key.as_deref(),
            Page::Folders
            | Page::Library
            | Page::Controls
            | Page::Hotkeys
            | Page::Bios
            | Page::Playback
            | Page::Cartridge => None,
        };
        let category = model
            .options
            .categories()
            .iter()
            .find(|c| Some(c.key.as_str()) == page);
        let heading = category.map_or_else(
            || {
                if page == Some("audio") {
                    "Audio"
                } else {
                    "General"
                }
            },
            |c| c.label.as_str(),
        );
        ui.label(text::title(heading));
        if let Some(c) = category.filter(|c| !c.description.is_empty() && c.description != c.label)
        {
            ui.label(RichText::new(&c.description).weak());
        }

        if page == Some("ngcd") && model.bios.is_some() {
            let open_bios = ui.link("Open BIOS settings");
            focus_ring(ui, &open_bios);
            if open_bios.clicked() {
                self.game = None;
                self.page = Page::Bios;
                self.pinned = true;
                self.first_pass = true;
                return;
            }
        }

        if self.game.is_none()
            && page == Some("audio")
            && let Some(volume) = &model.master_volume
        {
            master_volume_page(ui, volume, edits);
        }

        if page == Some("audio")
            && (self.game.is_none()
                || model
                    .cartridge
                    .is_some_and(|page| page.supports_enhanced_psg))
        {
            self.enhanced_psg_options(ui, model, changes);
        }

        let diagnostic_logs = (self.game.is_none() && self.page == Page::Schema(None))
            .then_some(model.save_diagnostic_logs)
            .flatten();
        if let Some(enabled) = diagnostic_logs {
            diagnostic_logs_row(ui, enabled, edits);
        }

        let overrides = self
            .game
            .as_ref()
            .and_then(|(key, _)| model.per_game.get(key));
        let rows: Vec<_> = model
            .options
            .schema()
            .iter()
            .filter(|option| {
                category.map_or_else(
                    || {
                        page.is_none()
                            && !model
                                .options
                                .categories()
                                .iter()
                                .any(|c| Some(c.key.as_str()) == option.category.as_deref())
                    },
                    |c| Some(c.key.as_str()) == option.category.as_deref(),
                )
            })
            .filter(|option| self.option_visible(model, option, overrides))
            .collect();

        if rows.is_empty() && diagnostic_logs.is_none() {
            ui.label(RichText::new("No settings on this page.").strong());
        } else if self.game.is_some() && overrides.is_none_or(BTreeMap::is_empty) {
            ui.label(RichText::new("This game uses global settings.").weak());
        }
        if model.integrity_mode && rows.iter().any(|o| !o.allowed_in_integrity_mode()) {
            ui.label(INTEGRITY_NOTE);
        }

        for option in rows {
            design::divider(ui, space::SM);
            self.option_row(ui, model, option, changes);
        }
    }

    fn option_visible(
        &self,
        model: &SettingsModel<'_>,
        option: &OptionDef,
        overrides: Option<&BTreeMap<String, String>>,
    ) -> bool {
        if option.key == top_host_api::X32_FAST_CARTRIDGE_ROM_KEY && self.game.is_none() {
            return false;
        }
        if option.key == top_host_api::SVP_CLOCK_KEY
            && (self.game.is_none()
                || !model
                    .cartridge
                    .is_some_and(|page| page.coprocessor == Some(CartridgeCoprocessor::Svp)))
        {
            return false;
        }
        model
            .options
            .visible_when(&option.key)
            .is_none_or(|(parent, value)| {
                model
                    .options
                    .schema()
                    .iter()
                    .find(|def| def.key == parent)
                    .is_some_and(|def| {
                        let local = overrides.and_then(|m| m.get(parent)).map(String::as_str);
                        choice(def, local)
                            .or_else(|| global_choice(model, def))
                            .is_some_and(|v| v.key == value)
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
        let overrides = self
            .game
            .as_ref()
            .and_then(|(key, _)| model.per_game.get(key));
        let global = model.global.get(&option.key).map(String::as_str);
        let custom = overrides
            .and_then(|values| values.get(&option.key))
            .map(String::as_str);
        if option.key == top_host_api::X32_FAST_CARTRIDGE_ROM_KEY {
            let mut checked = custom == Some("on");
            let locked = model.integrity_mode && !option.allowed_in_integrity_mode();
            let response = ui.add_enabled(!locked, Checkbox::new(&mut checked, &option.label));
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(if locked {
                    LOCKED_WHY
                } else {
                    &option.description
                });
            });
            focus_ring(ui, &response);
            ui.label(text::help(&option.description));
            if response.changed() {
                changes.push(self.change(
                    model,
                    option,
                    Some(if checked { "on" } else { "off" }.into()),
                ));
            }
            return;
        }
        let current = choice(option, custom).or_else(|| global_choice(model, option));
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
            Some(LOCKED)
        } else if option.values.is_empty() {
            Some("No choices are available.")
        } else if option.values.len() == 1 {
            Some("Only one choice is available.")
        } else {
            None
        };
        let help = help_line(model, option, custom.is_some());
        let description = if locked {
            LOCKED_WHY
        } else {
            reason.unwrap_or(&help)
        };
        let mut edit = None;
        let value_width = (ui.available_width() - 8.).clamp(0., 200.);
        let source_width = 100.;
        let label_width = ui.available_width()
            - value_width
            - if self.game.is_some() {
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
                        ui.label(text::label(&option.label))
                    },
                )
                .inner;
            let (response, selected) = ui
                .add_enabled_ui(reason.is_none(), |ui| {
                    value_picker(
                        ui,
                        option,
                        current,
                        value_width,
                        self.game.is_some() && custom.is_none(),
                    )
                })
                .inner;
            let response = response.labelled_by(heading.id);
            ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(description);
            });
            focus_ring(ui, &response);
            edit = selected.map(RowEdit::Set);
            if self.game.is_some() {
                let inherit_reason =
                    reason.filter(|_| locked || (custom.is_none() && current.is_none()));
                if let Some(inherit) = use_global(
                    ui,
                    &option.label,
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
            ui.label(match current {
                Some(used) => format!(
                    "Saved value “{saved}” is not available, so {} is used.",
                    used.label
                ),
                None => format!("Saved value “{saved}” is not available."),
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
        let game = self.game.as_ref().map(|(key, _)| key.clone());
        let apply = if option.takes_effect_on_load {
            ApplySetting::NextStart
        } else if let Some(key) = model.running_game
            && game.as_deref().is_none_or(|game| game == key)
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

/// A game's Cartridge page: the board in use, and the menu that chooses it.
fn mdplus_section(
    ui: &mut Ui,
    pack: &str,
    firmware: &str,
    game: &str,
    edits: &mut Vec<SettingsEdit>,
) {
    let label = if firmware.is_empty() {
        "MD+ music (Mega EverDrive PRO)"
    } else {
        "MD+ music (MegaSD)"
    };
    ui.label(RichText::new(label).strong());
    ui.label(pack);
    ui.horizontal(|ui| {
        for (label, action) in [
            ("Choose pack…", "choose"),
            ("Turn off MD+ music", "off"),
            ("Ask next time", "ask"),
        ] {
            if (action != "ask" || !firmware.is_empty()) && ui.button(label).clicked() {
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
                ui.label("MegaSD firmware");
                for version in ["1.03", "1.04"] {
                    let response = ui.selectable_label(firmware == version, version);
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::Button,
                            ui.is_enabled(),
                            firmware == version,
                            format!("MegaSD firmware {version}"),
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
    ui.label(RichText::new("Applies at next start.").weak());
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
    ui.label(text::title("Cartridge"));
    if let Some((pack, firmware)) = &page.mdplus {
        mdplus_section(ui, pack, firmware, game, edits);
    }
    if let Some(system) = &page.system {
        cartridge_system(ui, system, game, edits);
        for (option, value) in &page.launch_options {
            let current =
                choice(option, value.as_deref()).or_else(|| choice(option, Some(&option.default)));
            ui.horizontal(|ui| {
                let label = ui.label(&option.label);
                let width = (ui.available_width() - 8.).clamp(0., 320.);
                let (response, picked) = ui
                    .push_id(&option.key, |ui| {
                        value_picker(ui, option, current, width, false)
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
            ui.label(RichText::new("Applies at next start.").weak());
            return;
        }
        ui.separator();
    }
    ui.label(
        RichText::new(if page.a2600_scheme {
            "Auto reads the scheme from the cartridge catalogue, then the file name and the \
             image itself. Choose a scheme when the game does not start or its picture breaks."
        } else if page.sms_family {
            "Choose a cartridge board if you know which one the game uses."
        } else {
            "Auto reads the board from the cartridge's header. Choose a board when the \
             header does not describe it: the game is refused, or its saves are not kept."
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
        label: "Cartridge board".into(),
        description: String::new(),
        category: None,
        values: page
            .choices
            .iter()
            .map(|(key, label)| OptionValue {
                key: key.clone(),
                label: label.clone(),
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
            RichText::new(if page.a2600_scheme {
                "Cartridge scheme"
            } else {
                "Cartridge board"
            })
            .strong(),
        );
        let width = (ui.available_width() - 8.).clamp(0., 320.);
        let (response, picked) = ui
            .push_id("cartridge board", |ui| {
                value_picker(ui, &option, current, width, false)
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
    ui.label(RichText::new("Applies at next start.").weak());
}

fn xband_pair(ui: &mut Ui, modem: &str, inserted: &str, edits: &mut Vec<SettingsEdit>) {
    ui.label(text::title("Cartridge"));
    ui.label(text::label(format!("Modem: {modem}")));
    ui.label(text::label(format!("Inserted game: {inserted}")));
    ui.add_space(space::SM);
    let change = ui.add(design::Button::secondary("Change game…"));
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
    ui.label(text::title("Cartridge"));
    ui.label(RichText::new(&page.in_use).strong());
    if let Some(pro) = page.x32cd_pro {
        let (label, choice) = if pro {
            ("Use standard cartridge slot", "auto")
        } else {
            ("Use Mega EverDrive PRO", "mega-everdrive-pro-32x")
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

fn pcb_section(ui: &mut Ui, pcb: &PcbPage, game: &str, edits: &mut Vec<SettingsEdit>) {
    let mut slot = pcb.slot;
    let mut protect = pcb.protected;
    let label = ui.label("16MB-PCB-CD32X (emulator-only)");
    ui.label(RichText::new("Non-bootable 16 MiB RAM cartridge for homebrew boot stacks.").weak());
    let picker = egui::ComboBox::from_id_salt(("paged RAM cart", game))
        .selected_text(slot.map_or_else(|| "No cartridge".into(), |n| format!("Battery {n}")))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut slot, None, "No cartridge");
            for n in 1..=9 {
                ui.selectable_value(&mut slot, Some(n), format!("Battery {n}"));
            }
        });
    focus_ring(ui, &picker.response.labelled_by(label.id));
    if let Some(n) = pcb.slot {
        ui.checkbox(&mut protect, "Write protect");
        ui.label(if pcb.occupied {
            "Battery ready"
        } else {
            "Empty — starts erased"
        });
        ui.add_enabled_ui(!pcb.mounted, |ui| {
            if pcb.occupied {
                ui.menu_button("Clear battery file…", |ui| {
                    ui.label(format!("Battery {n} is shared by every game using it."));
                    if ui
                        .button(format!("Erase all data in Battery {n}"))
                        .clicked()
                    {
                        edits.push(SettingsEdit::PcbSlotFile {
                            slot: n,
                            clear: true,
                        });
                        ui.close();
                    }
                });
            } else if ui.button("Create battery file").clicked() {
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
    ui.label(RichText::new("Cartridge and write protection apply at next start.").weak());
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
        label: "Cartridge system".into(),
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
        let label = ui.label(RichText::new("Cartridge system").strong());
        let width = (ui.available_width() - 8.).clamp(0., 320.);
        let (response, picked) = ui
            .push_id("cartridge system", |ui| {
                value_picker(ui, &option, current, width, false)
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
    let mut control = ui.add_enabled(reason.is_none(), Checkbox::new(&mut inherit, "Use global"));
    if let Some(reason) = reason {
        control = control.on_disabled_hover_text(reason);
    }
    ui.ctx().accesskit_node_builder(control.id, |node| {
        node.set_label(format!("Use global for {label}"));
        if let Some(reason) = reason {
            node.set_description(reason);
        }
    });
    focus_ring(ui, &control);
    control.changed().then_some(inherit)
}

fn value_picker(
    ui: &mut Ui,
    option: &OptionDef,
    current: Option<&OptionValue>,
    width: f32,
    inherited: bool,
) -> (Response, Option<String>) {
    let enabled = ui.is_enabled();
    if let Some((off, on)) = toggle(option) {
        // An off/on choice is a switch, and a check box to a screen
        // reader: one Space, no menu.
        let mut checked = current == Some(on);
        let text = current.map_or("Unavailable", |v| v.label.as_str());
        let response = ui
            .allocate_ui_with_layout(
                vec2(width, 0.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_width(width);
                    ui.add(design::Toggle::new(&mut checked, text))
                },
            )
            .inner;
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_label(option.label.as_str());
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
        .selected_text(current.map_or("Unavailable", |v| v.label.as_str()))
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
                    ui.label(RichText::new("Homebrew / adapters").strong());
                    in_adapters = true;
                }
                let selected = current == Some(value);
                let item = ui.selectable_label(selected, &value.label);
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
/// for a game override, the value it replaces.
fn help_line(model: &SettingsModel<'_>, option: &OptionDef, overridden: bool) -> String {
    let mut help = String::new();
    if !option.description.is_empty() && option.description != option.label {
        help.push_str(option.description.trim_end());
        if !help.ends_with('.') {
            help.push('.');
        }
        help.push(' ');
    }
    if !option
        .description
        .contains("Changes apply at the next start.")
    {
        help.push_str(if option.takes_effect_on_load {
            "Applies at next start."
        } else if option.enhancement == Some(EnhancementClass::FinalPresentation) {
            "Updates video output."
        } else {
            "Applies immediately."
        });
    }
    if overridden && let Some(global) = global_choice(model, option) {
        help.push_str(" Global: ");
        help.push_str(&global.label);
        help.push('.');
    }
    help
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

fn playback_page(
    ui: &mut Ui,
    page: PlaybackPage<'_>,
    integrity: bool,
    edits: &mut Vec<SettingsEdit>,
) {
    ui.label(text::title("Rewind"));
    let mut enabled = page.rewind_enabled;
    let toggle = ui.add(design::Toggle::new(&mut enabled, "Enable rewind"));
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
                    .text("Rewind length"),
            )
        })
        .inner;
    focus_ring(ui, &length);
    if length.changed() {
        edits.push(SettingsEdit::RewindSeconds(seconds));
    }
    if enabled {
        ui.label(format!(
            "Estimated RAM for {seconds} s is about {} MiB. Budget is {} MiB.",
            page.estimated_mib, page.budget_mib
        ));
        if integrity {
            ui.label("Rewind is locked by integrity mode.");
        }
        if page.memory_limited || page.estimated_mib > page.budget_mib {
            ui.colored_label(ui.visuals().warn_fg_color,
                "The RAM budget can shorten rewind history. Rewind still steps one field at a time.");
        }
    }
    ui.add_space(12.);
    let mut speed = page.fast_forward_speed;
    ui.horizontal(|ui| {
        let choice = ComboBox::from_label("Fast-forward speed")
            .selected_text(speed.map_or_else(|| "Unlimited".into(), |cap| format!("{cap}×")))
            .show_ui(ui, |ui| {
                for cap in [2, 3, 4, 8] {
                    ui.selectable_value(&mut speed, Some(cap), format!("{cap}×"));
                }
                ui.selectable_value(&mut speed, None, "Unlimited");
            });
        focus_ring(ui, &choice.response);
    });
    if speed != page.fast_forward_speed {
        edits.push(SettingsEdit::FastForwardSpeed(speed));
    }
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

        design::divider(ui, space::SM);
        ui.label(text::label("Enhancements"));
        let global =
            EnhancedPsgOverride::from_key(model.global.get(ENHANCED_PSG_KEY).map(String::as_str));
        let next = if let Some((game, _)) = &self.game {
            let saved = model
                .per_game
                .get(game)
                .and_then(|options| options.get(ENHANCED_PSG_KEY));
            let mut enabled = saved.is_some_and(|value| value == "on");
            let check = ui.checkbox(&mut enabled, ENHANCED_PSG_LABEL);
            focus_ring(ui, &check);
            if global != EnhancedPsgOverride::Game {
                ui.label(if global.resolve(enabled) {
                    "Global override: On"
                } else {
                    "Global override: Off"
                });
            }
            check
                .changed()
                .then_some(if enabled { "on" } else { "off" })
        } else {
            ui.label(ENHANCED_PSG_LABEL);
            let mut selected = global;
            let (_, _, caption) = EnhancedPsgOverride::OPTIONS
                .iter()
                .find(|(choice, _, _)| *choice == global)
                .unwrap();
            egui::ComboBox::from_id_salt(ENHANCED_PSG_KEY)
                .selected_text(*caption)
                .show_ui(ui, |ui| {
                    for (choice, _, label) in EnhancedPsgOverride::OPTIONS {
                        ui.selectable_value(&mut selected, choice, label);
                    }
                });
            EnhancedPsgOverride::OPTIONS
                .iter()
                .find_map(|&(choice, key, _)| {
                    (selected != global && choice == selected).then_some(key)
                })
        };
        ui.label(text::help(ENHANCED_PSG_HELP));
        if (self.game.is_none()
            || self.game.as_ref().map(|(key, _)| key.as_str()) == model.running_game)
            && let Some(enabled) = model.enhanced_psg_running
        {
            ui.label(if enabled {
                "Running game: On"
            } else {
                "Running game: Off"
            });
        }
        if let Some(value) = next {
            changes.push(SettingsChange {
                game: self.game.as_ref().map(|(game, _)| game.clone()),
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
    ui.label(text::label("Master volume"));
    let mut percent = *percent;
    let slider = design::slider(
        ui,
        egui::Slider::new(&mut percent, 0..=200)
            .text("Volume")
            .show_value(false),
    );
    focus_ring(ui, &slider);
    if slider.changed() {
        edits.push(SettingsEdit::MasterVolume(percent));
    }
    ui.label(readout);
    let mut muted = *muted;
    let toggle = ui.add(design::Toggle::new(&mut muted, "Mute"));
    focus_ring(ui, &toggle);
    if toggle.changed() {
        edits.push(SettingsEdit::AudioMuted(muted));
    }
    ui.label(text::help(
        "100% uses the default level for each system. Loud peaks are softened to reduce distortion.",
    ));
}

fn diagnostic_logs_row(ui: &mut Ui, mut enabled: bool, edits: &mut Vec<SettingsEdit>) {
    let response = ui.checkbox(&mut enabled, "Save diagnostic logs");
    focus_ring(ui, &response);
    ui.label(text::help("Saves one log per game run in the Logs folder. Paths in your home folder are shown as ~. Attach a log when reporting a problem."));
    if response.changed() {
        edits.push(SettingsEdit::SaveDiagnosticLogs(enabled));
    }
}
