// SPDX-License-Identifier: MPL-2.0
//! Living room Settings (UX-D4, ADR-0024 §2.2 and §4): the desktop's
//! settings tree (UX-A7) as large lists a pad walks, for the Player
//! audience.
//!
//! The pages column lists the emulator-wide pages (Library, Audio, Video,
//! Display) and then one page per console. A console page shows one of its
//! tabs (General, Controls, Video, Audio) at a time; the shoulder buttons
//! change the tab. The rows column lists the page's rows.
//!
//! Rules:
//!
//! 1. **One tree.** A console's rows are the window's rows
//!    ([`GlobalTree`]): the same filters, labels (`option_text`, UX-B3) and
//!    live-apply decisions, over the global layer. Advanced options,
//!    accuracy workarounds and the developer's diagnostics stay in the
//!    desktop window.
//! 2. **Same edits.** A change leaves as the desktop's would: a
//!    [`SettingsChange`](crate::settings::SettingsChange) for a schema
//!    option, a [`SettingsEdit`] for the library, audio and video pages, a
//!    [`ShellCommand::SetLanguage`] for the language. Only the Display
//!    page's scale, safe area and motion, which the desktop has no row for,
//!    leave as [`LivingRoomHook`]s. Nothing asks for a restart.
//! 3. **Pad only.** Up and Down move along a column. Right or Confirm on a
//!    page enters its rows; Back returns to the page, then closes Settings.
//!    On a row, Left and Right step its value and Confirm takes the next
//!    one. A folder is added with the pad folder browser, never the
//!    operating system's picker, and removed with two presses.
//! 4. **One frame late, never wrong.** The host resolves a console's schema
//!    for [`LivingRoom::settings_system`] before each pass. Until the
//!    schema it gave is the shown console's ([`TvSettings::system`]), the
//!    page shows no rows and asks for another pass.
//!
//! References: `docs/adr/0024-living-room.md` §2, §4, §8 and §9;
//! `crates/top-ui/src/settings.rs` (`GlobalTree`);
//! `crates/top-ui/tests/living_room_mockups.rs` (`settings`).
use std::{collections::HashMap, fmt};

use egui::{Align2, Id, Rect, pos2, vec2};
use top_host_api::OptionDef;
use top_i18n::{LanguageSetting, LocaleId, installed, t};

use super::{
    Direction, Fit, FolderPurpose, ItemKey, LivingRoom, LivingRoomHook, LivingRoomOutput, NavSound,
    Screen, Shelf, ShelfKey, Target, cue, cue_select,
    paint::{Drawn, Tv, fit, float, token},
};
use crate::{
    design::DARK,
    game_list::System,
    layout_scale::{SafeArea, UiScale},
    motion::MotionPreference,
    pad::{PadAction, PadControl},
    settings::{
        FolderEdit, GlobalTree, HdrEdit, SettingsEdit, SettingsModel, SettingsTab, hdr, option_text,
    },
    shell::ShellCommand,
};

/// What the host gives the Settings and Controllers screens each pass.
pub struct TvSettings<'a> {
    /// The settings window's model for the global layer, with `options`
    /// resolved for [`Self::system`] and `audience` the Player's.
    pub model: SettingsModel<'a>,
    /// The console `model.options` and `model.controls` describe: the one
    /// [`LivingRoom::settings_system`] asked for, if any.
    pub system: Option<System>,
    /// The motion preference saved in the config.
    pub motion: MotionPreference,
    /// The interface scale saved in the config.
    pub scale: UiScale,
    /// The safe area saved in the config.
    pub safe: SafeArea,
}

impl fmt::Debug for TvSettings<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TvSettings")
            .field("system", &self.system)
            .field("motion", &self.motion)
            .field("scale", &self.scale)
            .field("safe", &self.safe)
            .finish_non_exhaustive()
    }
}

/// A page of the pages column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Library,
    Audio,
    Video,
    Display,
    System(System),
}

/// The Settings screen's state across passes.
#[derive(Debug, Default)]
pub(super) struct State {
    /// The page shown, once a pass has resolved it.
    page: Option<Page>,
    /// The tab each console page showed last.
    tabs: HashMap<System, SettingsTab>,
    /// A folder row pressed once: the next press removes it.
    remove: Option<usize>,
}

/// One row of a page.
#[derive(Clone, Copy, Debug)]
enum Row<'m> {
    AddFolder,
    Rescan,
    Pictures,
    Online,
    Folder(usize),
    Volume,
    Mute,
    Device,
    Latency,
    Vsync,
    Hdr(HdrEdit),
    Scale,
    Safe,
    Motion,
    Language,
    Controllers(System),
    Setting(&'m OptionDef),
}

/// The interface scales the Display page steps through, in percent.
const SCALES: [u16; 8] = [75, 90, 100, 110, 125, 150, 175, 200];
/// The largest safe area, in percent.
const SAFE_MAX: u8 = 10;
/// How far Left and Right move the volume, in percent.
const VOLUME_STEP: u16 = 5;

/// The pages column's width, in reference pixels.
const SIDE: f32 = 432.;
/// Between the pages column and the rows.
const COLUMN_GAP: f32 = 64.;
/// Between two rows of a list, in reference pixels.
pub(super) const ROW_GAP: f32 = 12.;
/// The help lines under the rows.
const HELP_ROWS: usize = 2;

/// What one pass shows: the pages, the page and tab shown and its rows.
struct View<'m> {
    pages: Vec<Page>,
    page: Page,
    tabs: Vec<SettingsTab>,
    tab: Option<SettingsTab>,
    rows: Vec<Row<'m>>,
    /// The host's schema is another console's: wait for the next pass.
    stale: bool,
}

impl View<'_> {
    fn shelves(&self, fit: Fit) -> Vec<Shelf> {
        vec![
            Shelf {
                key: ShelfKey::Pages,
                items: (0..self.pages.len()).map(ItemKey::Choice).collect(),
                vertical: true,
                visible: fit.pages,
            },
            Shelf {
                key: ShelfKey::Rows,
                items: (0..self.rows.len()).map(ItemKey::Choice).collect(),
                vertical: true,
                visible: fit.lines,
            },
        ]
    }
}

fn pages(settings: Option<&TvSettings<'_>>) -> Vec<Page> {
    let model = settings.map(|settings| &settings.model);
    let mut pages = Vec::new();
    if model.is_some_and(|model| model.library.is_some()) {
        pages.push(Page::Library);
    }
    if model.is_some_and(|model| model.master_volume.is_some() || model.audio_output.is_some()) {
        pages.push(Page::Audio);
    }
    if model.is_some_and(|model| model.video.is_some()) {
        pages.push(Page::Video);
    }
    pages.push(Page::Display);
    if let Some(model) = model {
        pages.extend(
            model
                .systems
                .iter()
                .copied()
                .filter(|&system| system != System::All)
                .map(Page::System),
        );
    }
    pages
}

fn view<'m>(
    state: &State,
    settings: Option<&'m TvSettings<'_>>,
    tree: Option<&GlobalTree<'m, '_>>,
) -> View<'m> {
    let pages = pages(settings);
    let page = state
        .page
        .filter(|page| pages.contains(page))
        .or_else(|| pages.first().copied())
        .unwrap_or(Page::Display);
    let mut view = View {
        pages,
        page,
        tabs: Vec::new(),
        tab: None,
        rows: Vec::new(),
        stale: false,
    };
    let Some((settings, tree)) = settings.zip(tree) else {
        if page == Page::Display {
            view.rows = display_rows();
        }
        return view;
    };
    let model = &settings.model;
    view.rows = match page {
        Page::Library => {
            let mut rows = vec![Row::AddFolder, Row::Rescan, Row::Pictures, Row::Online];
            let folders = model.library.map_or(0, |library| library.folders.len());
            rows.extend((0..folders).map(Row::Folder));
            rows
        }
        Page::Audio => {
            let mut rows = Vec::new();
            if model.master_volume.is_some() {
                rows.extend([Row::Volume, Row::Mute]);
            }
            if let Some(output) = model.audio_output {
                if !output.devices.is_empty() {
                    rows.push(Row::Device);
                }
                if output.latency_choices.len() > 1 {
                    rows.push(Row::Latency);
                }
            }
            rows
        }
        Page::Video => {
            let mut rows = vec![Row::Vsync];
            if let Some(video) = model.video {
                rows.extend(hdr::rows(video.hdr).map(Row::Hdr));
            }
            rows
        }
        Page::Display => display_rows(),
        Page::System(system) => {
            if settings.system != Some(system) {
                view.stale = true;
                return view;
            }
            view.tabs = tree.tabs();
            view.tab = state
                .tabs
                .get(&system)
                .copied()
                .filter(|tab| view.tabs.contains(tab))
                .or_else(|| view.tabs.first().copied());
            let mut rows = Vec::new();
            if let Some(tab) = view.tab {
                if tab == SettingsTab::Controls
                    && model.controls.is_some_and(|page| !page.players.is_empty())
                {
                    rows.push(Row::Controllers(system));
                }
                rows.extend(tree.options(tab).into_iter().map(Row::Setting));
            }
            rows
        }
    };
    view
}

fn display_rows() -> Vec<Row<'static>> {
    vec![Row::Scale, Row::Safe, Row::Motion, Row::Language]
}

/// The language choices: Auto, then every installed locale.
fn languages() -> Vec<LanguageSetting> {
    std::iter::once(LanguageSetting::Auto)
        .chain(
            installed()
                .iter()
                .filter_map(|locale| LocaleId::from_tag(locale.tag))
                .map(LanguageSetting::Locale),
        )
        .collect()
}

/// The item `step` places from `index` in a list of `len`, wrapping.
fn cycle(index: Option<usize>, len: usize, step: isize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let index = index.unwrap_or(0) % len;
    Some(if step < 0 {
        (index + len - 1) % len
    } else {
        (index + 1) % len
    })
}

fn on_off(on: bool) -> String {
    if on {
        t!("living-room-settings-on")
    } else {
        t!("living-room-settings-off")
    }
}

fn percent(value: usize) -> String {
    t!("living-room-settings-percent", percent = value)
}

/// A fraction in whole percent.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Clamped to 0..=200 first.
fn whole_percent(fraction: f32) -> u16 {
    if fraction.is_finite() {
        (fraction * 100.).round().clamp(0., 200.) as u16
    } else {
        0
    }
}

fn page_name(page: Page) -> String {
    match page {
        Page::Library => t!("living-room-settings-page-library"),
        Page::Audio => t!("living-room-settings-page-audio"),
        Page::Video => t!("living-room-settings-page-video"),
        Page::Display => t!("living-room-settings-page-display"),
        Page::System(system) => system.info().label.to_owned(),
    }
}

fn motion_name(motion: MotionPreference) -> String {
    match motion {
        MotionPreference::FollowOs => t!("living-room-settings-motion-os"),
        MotionPreference::Full => t!("living-room-settings-motion-full"),
        MotionPreference::Reduced => t!("living-room-settings-motion-reduced"),
    }
}

/// A row's name, its value and the help line under the list.
#[allow(clippy::too_many_lines)] // One arm per kind of row, side by side.
fn describe(
    row: Row<'_>,
    settings: Option<&TvSettings<'_>>,
    tree: Option<&GlobalTree<'_, '_>>,
    remove: Option<usize>,
) -> (String, Option<String>, String) {
    let model = settings.map(|settings| &settings.model);
    let library = model.and_then(|model| model.library);
    let volume = model.and_then(|model| model.master_volume.as_ref());
    let output = model.and_then(|model| model.audio_output);
    match row {
        Row::AddFolder => (
            t!("living-room-settings-add-folder"),
            None,
            t!("living-room-settings-add-folder-help"),
        ),
        Row::Rescan => (
            t!("living-room-settings-rescan"),
            library
                .filter(|library| library.scanning)
                .map(|_| t!("living-room-settings-scanning")),
            t!("living-room-settings-rescan-help"),
        ),
        Row::Pictures => (
            t!("living-room-settings-pictures"),
            Some(on_off(library.is_some_and(|l| l.pictures.download))),
            t!("living-room-settings-pictures-help"),
        ),
        Row::Online => (
            t!("living-room-settings-online"),
            Some(on_off(library.is_some_and(|l| !l.offline))),
            t!("living-room-settings-online-help"),
        ),
        Row::Folder(index) => {
            let folder = library.and_then(|library| library.folders.get(index));
            (
                folder.map(|folder| folder.path.clone()).unwrap_or_default(),
                Some(if remove == Some(index) {
                    t!("living-room-settings-remove-again")
                } else {
                    folder
                        .map(|folder| folder.status.clone())
                        .unwrap_or_default()
                }),
                t!("living-room-settings-folder-help"),
            )
        }
        Row::Volume => (
            t!("living-room-settings-volume"),
            volume.map(|volume| percent(usize::from(volume.percent))),
            t!("living-room-settings-volume-help"),
        ),
        Row::Mute => (
            t!("living-room-settings-mute"),
            Some(on_off(volume.is_some_and(|volume| volume.muted))),
            t!("living-room-settings-mute-help"),
        ),
        Row::Device => (
            t!("living-room-settings-device"),
            output.map(|output| {
                if output.device.is_empty() {
                    t!("living-room-settings-device-default")
                } else {
                    output.device.clone()
                }
            }),
            t!("living-room-settings-device-help"),
        ),
        Row::Latency => (
            t!("living-room-settings-latency"),
            output.map(|output| {
                if output.latency_ms == 0 {
                    t!("living-room-settings-latency-auto")
                } else {
                    t!(
                        "living-room-settings-milliseconds",
                        milliseconds = usize::from(output.latency_ms)
                    )
                }
            }),
            t!("living-room-settings-latency-help"),
        ),
        Row::Vsync => (
            t!("living-room-settings-vsync"),
            Some(on_off(
                model
                    .and_then(|model| model.video)
                    .is_some_and(|video| video.vsync),
            )),
            model
                .and_then(|model| model.video)
                .and_then(|video| video.vsync_note.clone())
                .unwrap_or_else(|| t!("living-room-settings-vsync-help")),
        ),
        Row::Hdr(edit) => {
            let note = match edit {
                HdrEdit::Mode(_) => model
                    .and_then(|m| m.video)
                    .and_then(|video| video.hdr_note.clone()),
                _ => None,
            };
            (
                edit.label(),
                Some(edit.value()),
                note.unwrap_or_else(|| edit.help()),
            )
        }
        Row::Scale => (
            t!("living-room-settings-scale"),
            settings.map(|settings| percent(usize::from(whole_percent(settings.scale.get())))),
            t!("living-room-settings-scale-help"),
        ),
        Row::Safe => (
            t!("living-room-settings-safe-area"),
            settings.map(|settings| percent(usize::from(whole_percent(settings.safe.fraction())))),
            t!("living-room-settings-safe-area-help"),
        ),
        Row::Motion => (
            t!("living-room-settings-motion"),
            settings.map(|settings| motion_name(settings.motion)),
            t!("living-room-settings-motion-help"),
        ),
        Row::Language => {
            let active = top_i18n::active();
            (
                t!("living-room-settings-language"),
                Some(crate::i18n::choice_name(
                    active.setting(),
                    active.auto_locale(),
                )),
                crate::i18n::preview_note(active.locale())
                    .unwrap_or_else(|| t!("living-room-settings-language-help")),
            )
        }
        Row::Controllers(system) => (
            t!("living-room-settings-controllers"),
            None,
            t!(
                "living-room-settings-controllers-help",
                system = system.info().label
            ),
        ),
        Row::Setting(option) => {
            let options = model.map(|model| model.options);
            let current = tree.and_then(|tree| tree.current(option));
            let locked = tree.is_some_and(|tree| tree.locked(option));
            let value = current.map(|value| option_text::value_label(options, option, value));
            let mut help = option_text::help_line(options, option, None);
            if locked {
                help = t!("living-room-settings-locked", help = help);
            }
            (option_text::option_label(options, option), value, help)
        }
    }
}

impl LivingRoom {
    /// Opens Settings over the front screen, on its first page.
    pub fn open_settings(&mut self) {
        self.settings.page = None;
        self.settings.remove = None;
        self.focus.push(Screen::Settings);
    }

    /// The console whose schema and controls the front screen shows: a
    /// console page of Settings, or the Controllers screen. The host
    /// resolves `TvSettings::model` for it before the next pass.
    #[must_use]
    pub fn settings_system(&self) -> Option<System> {
        match self.focus.screen() {
            Screen::Controllers(system) => Some(system),
            Screen::Settings => match self.settings.page {
                Some(Page::System(system)) => Some(system),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether Settings or Controllers is in front, so the host fills
    /// [`TvSettings`].
    #[must_use]
    pub fn settings_shown(&self) -> bool {
        matches!(
            self.focus.screen(),
            Screen::Settings | Screen::Controllers(_)
        )
    }

    pub(super) fn settings_shelves(
        &self,
        settings: Option<&TvSettings<'_>>,
        fit: Fit,
    ) -> Vec<Shelf> {
        let tree = settings.map(|settings| GlobalTree::new(&settings.model));
        view(&self.settings, settings, tree.as_ref()).shelves(fit)
    }

    /// Keeps the page shown on the focused page while the pages column has
    /// the focus.
    fn sync_page(&mut self, pages: &[Page]) {
        if let Some(Target {
            shelf: ShelfKey::Pages,
            item: ItemKey::Choice(index),
        }) = self.focus.target()
            && let Some(&page) = pages.get(index)
            && self.settings.page != Some(page)
        {
            self.settings.page = Some(page);
            self.settings.remove = None;
        }
    }

    /// A pad action on Settings. Returns whether Settings used it.
    pub(super) fn settings_act(
        &mut self,
        action: PadAction,
        settings: Option<&TvSettings<'_>>,
        fit: Fit,
        out: &mut LivingRoomOutput,
    ) -> bool {
        let tree = settings.map(|settings| GlobalTree::new(&settings.model));
        let view = view(&self.settings, settings, tree.as_ref());
        let shelves = view.shelves(fit);
        self.focus.validate(&shelves);
        self.settings.page = Some(view.page);
        let target = self.focus.target();
        let row = match target {
            Some(Target {
                shelf: ShelfKey::Rows,
                item: ItemKey::Choice(index),
            }) => view.rows.get(index).copied(),
            _ => None,
        };
        let page_target = Target {
            shelf: ShelfKey::Pages,
            item: ItemKey::Choice(
                view.pages
                    .iter()
                    .position(|page| *page == view.page)
                    .unwrap_or(0),
            ),
        };
        let first_row = Target {
            shelf: ShelfKey::Rows,
            item: ItemKey::Choice(0),
        };
        match (action, row) {
            (PadAction::Up | PadAction::Down, _) => {
                let direction = if action == PadAction::Up {
                    Direction::Up
                } else {
                    Direction::Down
                };
                let moved = self.focus.step(direction, &shelves);
                cue(out, moved);
                self.settings.remove = None;
                self.sync_page(&view.pages);
            }
            (PadAction::Left | PadAction::Right, Some(row)) => {
                out.sounds.push(NavSound::Select);
                let step = if action == PadAction::Left { -1 } else { 1 };
                self.change(row, step, settings, tree.as_ref(), out);
            }
            (PadAction::Confirm, Some(row)) => {
                out.sounds.push(NavSound::Select);
                self.activate(row, settings, tree.as_ref(), out);
            }
            (PadAction::Right, None) => {
                let moved = self.focus.set_target(first_row, &shelves);
                cue(out, moved);
            }
            (PadAction::Confirm, None) => {
                let moved = self.focus.set_target(first_row, &shelves);
                cue_select(out, moved);
            }
            (PadAction::Left, None) => out.sounds.push(NavSound::Error),
            (PadAction::Back, Some(_)) => {
                out.sounds.push(NavSound::Back);
                self.settings.remove = None;
                self.focus.set_target(page_target, &shelves);
            }
            (PadAction::Back, None) => {
                out.sounds.push(NavSound::Back);
                self.focus.pop();
            }
            (PadAction::PrevTab | PadAction::NextTab, _) => {
                if let (Page::System(system), Some(tab)) = (view.page, view.tab)
                    && let Some(next) = cycle(
                        view.tabs.iter().position(|shown| *shown == tab),
                        view.tabs.len(),
                        if action == PadAction::PrevTab { -1 } else { 1 },
                    )
                    && let Some(&next) = view.tabs.get(next)
                {
                    out.sounds.push(NavSound::Move);
                    self.settings.tabs.insert(system, next);
                    if row.is_some() {
                        // The new tab's rows: start from its first.
                        let shelves = self.settings_shelves(settings, fit);
                        self.focus.set_target(first_row, &shelves);
                    }
                } else {
                    out.sounds.push(NavSound::Error);
                }
            }
            _ => return false,
        }
        true
    }

    /// Confirm on a row.
    fn activate(
        &mut self,
        row: Row<'_>,
        settings: Option<&TvSettings<'_>>,
        tree: Option<&GlobalTree<'_, '_>>,
        out: &mut LivingRoomOutput,
    ) {
        match row {
            Row::AddFolder => self.open_folders(FolderPurpose::LibraryFolder),
            Row::Rescan => out.edits.push(SettingsEdit::Folder(FolderEdit::Rescan)),
            Row::Folder(index) => {
                if self.settings.remove == Some(index) {
                    self.settings.remove = None;
                    out.edits
                        .push(SettingsEdit::Folder(FolderEdit::Remove(index)));
                } else {
                    self.settings.remove = Some(index);
                }
            }
            Row::Controllers(system) => self.open_controllers(system),
            Row::Volume => {}
            _ => self.change(row, 1, settings, tree, out),
        }
    }

    /// Left (`step` −1) or Right (+1) on a row.
    #[allow(clippy::too_many_lines, clippy::unused_self)] // One arm per kind of row, side by side.
    fn change(
        &mut self,
        row: Row<'_>,
        step: isize,
        settings: Option<&TvSettings<'_>>,
        tree: Option<&GlobalTree<'_, '_>>,
        out: &mut LivingRoomOutput,
    ) {
        let Some(settings) = settings else {
            return;
        };
        let model = &settings.model;
        match row {
            Row::Pictures => {
                if let Some(library) = model.library {
                    out.edits
                        .push(SettingsEdit::Folder(FolderEdit::DownloadPictures(
                            !library.pictures.download,
                        )));
                }
            }
            Row::Online => {
                if let Some(library) = model.library {
                    out.edits
                        .push(SettingsEdit::Folder(FolderEdit::OnlineDatabase(
                            library.offline,
                        )));
                }
            }
            Row::Volume => {
                if let Some(volume) = &model.master_volume {
                    let next = if step < 0 {
                        volume.percent.saturating_sub(VOLUME_STEP)
                    } else {
                        volume.percent.saturating_add(VOLUME_STEP).min(100)
                    };
                    if next != volume.percent {
                        out.edits.push(SettingsEdit::MasterVolume(next));
                    }
                }
            }
            Row::Mute => {
                if let Some(volume) = &model.master_volume {
                    out.edits.push(SettingsEdit::AudioMuted(!volume.muted));
                }
            }
            Row::Device => {
                if let Some(output) = model.audio_output {
                    let choices: Vec<&str> = std::iter::once("")
                        .chain(output.devices.iter().map(String::as_str))
                        .collect();
                    let at = choices.iter().position(|device| *device == output.device);
                    if let Some(next) =
                        cycle(at, choices.len(), step).and_then(|next| choices.get(next))
                    {
                        out.edits
                            .push(SettingsEdit::AudioDevice((*next).to_owned()));
                    }
                }
            }
            Row::Latency => {
                if let Some(output) = model.audio_output {
                    let choices = &output.latency_choices;
                    let at = choices.iter().position(|ms| *ms == output.latency_ms);
                    if let Some(&next) =
                        cycle(at, choices.len(), step).and_then(|next| choices.get(next))
                    {
                        out.edits.push(SettingsEdit::AudioLatency(next));
                    }
                }
            }
            Row::Vsync => {
                if let Some(video) = model.video {
                    out.edits.push(SettingsEdit::Vsync(!video.vsync));
                }
            }
            Row::Hdr(edit) => {
                out.edits.push(SettingsEdit::Hdr(edit.step(step > 0)));
            }
            Row::Scale => {
                let now = whole_percent(settings.scale.get());
                let at = SCALES
                    .iter()
                    .position(|scale| *scale >= now)
                    .unwrap_or(SCALES.len() - 1);
                let next = if step < 0 {
                    at.saturating_sub(1)
                } else {
                    (at + usize::from(SCALES[at] <= now)).min(SCALES.len() - 1)
                };
                if SCALES[next] != now {
                    out.hooks.push(LivingRoomHook::SetUiScale(SCALES[next]));
                }
            }
            Row::Safe => {
                let now = u8::try_from(whole_percent(settings.safe.fraction()))
                    .unwrap_or(SAFE_MAX)
                    .min(SAFE_MAX);
                let next = if step < 0 {
                    now.saturating_sub(1)
                } else {
                    (now + 1).min(SAFE_MAX)
                };
                if next != now {
                    out.hooks.push(LivingRoomHook::SetSafeArea(next));
                }
            }
            Row::Motion => {
                let all = MotionPreference::ALL;
                let at = all.iter().position(|motion| *motion == settings.motion);
                if let Some(&next) = cycle(at, all.len(), step).and_then(|next| all.get(next)) {
                    out.hooks.push(LivingRoomHook::SetMotion(next));
                }
            }
            Row::Language => {
                let choices = languages();
                let current = top_i18n::active().setting();
                let at = choices.iter().position(|choice| *choice == current);
                if let Some(&next) =
                    cycle(at, choices.len(), step).and_then(|next| choices.get(next))
                {
                    out.commands.push(ShellCommand::SetLanguage(next));
                }
            }
            Row::Setting(option) => {
                let Some(tree) = tree else {
                    return;
                };
                if tree.locked(option) {
                    return;
                }
                let at = tree.current(option).and_then(|current| {
                    option
                        .values
                        .iter()
                        .position(|value| value.key == current.key)
                });
                if let Some(next) =
                    cycle(at, option.values.len(), step).and_then(|next| option.values.get(next))
                {
                    out.changes.extend(tree.set(option, &next.key));
                }
            }
            Row::AddFolder | Row::Rescan | Row::Folder(_) | Row::Controllers(_) => {}
        }
    }

    /// Draws Settings. Returns the row or page the pointer clicked.
    #[allow(clippy::too_many_lines)] // The pages, then the page shown, left to right.
    pub(super) fn draw_settings(
        &self,
        tv: &mut Tv<'_>,
        settings: Option<&TvSettings<'_>>,
        shelves: &[Shelf],
    ) -> Option<Target> {
        let tree = settings.map(|settings| GlobalTree::new(&settings.model));
        let view = view(&self.settings, settings, tree.as_ref());
        if view.stale {
            tv.ctx().request_repaint();
        }
        tv.painter.rect_filled(tv.screen, 0, DARK.sunken);
        tv.top_bar(&t!("living-room-settings-title"));
        let focused = self.focus.target();
        let left = tv.safe.left() + tv.px(token::GUTTER);
        let top = list_top(tv);
        let mut clicked = None;

        // The pages column.
        let side = tv.px(SIDE);
        if let Some(shelf) = shelves.iter().find(|shelf| shelf.key == ShelfKey::Pages) {
            let start = self.focus.start(ShelfKey::Pages);
            for (line, item) in shelf
                .items
                .iter()
                .skip(start)
                .take(shelf.visible.max(1))
                .enumerate()
            {
                let ItemKey::Choice(index) = *item else {
                    continue;
                };
                let Some(&page) = view.pages.get(index) else {
                    continue;
                };
                let target = Target {
                    shelf: ShelfKey::Pages,
                    item: *item,
                };
                let rect = Rect::from_min_size(
                    pos2(left, top + float(line) * tv.px(token::TARGET + ROW_GAP)),
                    vec2(side, tv.px(token::TARGET)),
                );
                let drawn = list_row(
                    tv,
                    Id::unique(("living room", Screen::Settings, target)),
                    rect,
                    &page_name(page),
                    None,
                    None,
                    (focused == Some(target), page == view.page),
                );
                if drawn.clicked {
                    clicked = Some(target);
                }
            }
        }

        // The page shown: its name, its tabs and its rows.
        let column = left + side + tv.px(COLUMN_GAP);
        let width = tv.safe.right() - tv.px(token::GUTTER) - column;
        tv.text(
            pos2(column, top),
            Align2::LEFT_TOP,
            &page_name(view.page),
            (token::TITLE, true),
            DARK.strong,
            width,
        );
        let tabs_top = top + tv.px(token::TITLE * 1.5);
        let mut x = column;
        for tab in &view.tabs {
            let shown = view.tab == Some(*tab);
            let room = column + width - x;
            if room < tv.px(token::TARGET) {
                break;
            }
            let rect = tv.text(
                pos2(x, tabs_top),
                Align2::LEFT_TOP,
                &tab.display_label(),
                (token::BODY, shown),
                if shown { DARK.strong } else { DARK.muted },
                room,
            );
            if shown {
                tv.painter.line_segment(
                    [
                        rect.left_bottom() + vec2(0., tv.px(6.)),
                        rect.right_bottom() + vec2(0., tv.px(6.)),
                    ],
                    egui::Stroke::new(tv.px(3.), DARK.accent),
                );
            }
            x = rect.right() + tv.px(token::GAP * 1.5);
        }
        let rows_top = rows_top(tv);
        let mut help = None;
        if view.rows.is_empty() && !view.stale {
            tv.lines(
                pos2(column, rows_top),
                Align2::LEFT_TOP,
                &t!("living-room-settings-empty"),
                (token::BODY, false),
                DARK.text,
                (width, 2),
            );
        }
        if let Some(shelf) = shelves.iter().find(|shelf| shelf.key == ShelfKey::Rows) {
            let start = self.focus.start(ShelfKey::Rows);
            for (line, item) in shelf
                .items
                .iter()
                .skip(start)
                .take(shelf.visible.max(1))
                .enumerate()
            {
                let ItemKey::Choice(index) = *item else {
                    continue;
                };
                let Some(&row) = view.rows.get(index) else {
                    continue;
                };
                let target = Target {
                    shelf: ShelfKey::Rows,
                    item: *item,
                };
                let is_focused = focused == Some(target);
                let (label, value, line_help) =
                    describe(row, settings, tree.as_ref(), self.settings.remove);
                let description = match &value {
                    Some(value) => format!("{value}. {line_help}"),
                    None => line_help.clone(),
                };
                let rect = Rect::from_min_size(
                    pos2(
                        column,
                        rows_top + float(line) * tv.px(token::TARGET + ROW_GAP),
                    ),
                    vec2(width, tv.px(token::TARGET)),
                );
                let drawn = list_row(
                    tv,
                    Id::unique(("living room", Screen::Settings, target)),
                    rect,
                    &label,
                    value.as_deref(),
                    Some(&description),
                    (is_focused, false),
                );
                if is_focused {
                    help = Some(line_help);
                }
                if drawn.clicked {
                    clicked = Some(target);
                }
            }
        }
        if let Some(help) = help {
            tv.lines(
                pos2(column, help_top(tv)),
                Align2::LEFT_TOP,
                &help,
                (token::CAPTION, false),
                DARK.muted,
                (width, HELP_ROWS),
            );
        }
        let on_rows = focused.is_some_and(|target| target.shelf == ShelfKey::Rows);
        let mut hints = vec![
            (
                PadControl::South,
                if on_rows {
                    t!("living-room-hint-change")
                } else {
                    t!("living-room-hint-select")
                },
            ),
            (PadControl::East, t!("living-room-hint-back")),
        ];
        if on_rows {
            hints.push((PadControl::DPad, t!("living-room-hint-adjust")));
        }
        if view.tabs.len() > 1 {
            hints.push((PadControl::RightShoulder, t!("living-room-hint-tabs")));
        }
        tv.hint_bar(&hints);
        clicked
    }
}

/// The top of the first row of the pages column, in points.
pub(super) fn list_top(tv: &Tv<'_>) -> f32 {
    tv.safe.top() + tv.px(token::TARGET + token::GAP)
}

/// The top of the first row of a page, in points: under its name and its
/// tabs.
fn rows_top(tv: &Tv<'_>) -> f32 {
    list_top(tv) + tv.px(token::TITLE * 1.5 + token::BODY * 1.4 + token::GAP)
}

/// The top of the help lines under the rows, in points.
fn help_top(tv: &Tv<'_>) -> f32 {
    tv.hint_top() - tv.px(token::CAPTION * 1.4) * float(HELP_ROWS)
}

/// How many pages and how many rows the screen shows.
pub(super) fn fit_lists(tv: &Tv<'_>) -> (usize, usize) {
    let step = tv.px(token::TARGET);
    let gap = tv.px(ROW_GAP);
    (
        fit(tv.hint_top() - list_top(tv), step, gap),
        fit(
            help_top(tv) - tv.px(token::GAP / 2.) - rows_top(tv),
            step,
            gap,
        ),
    )
}

/// One row of a 10-foot list: its name on the left and its value on the
/// right. `(focused, selected)`: the focus ring, or the accent mark of the
/// page shown.
pub(super) fn list_row(
    tv: &mut Tv<'_>,
    id: Id,
    rect: Rect,
    label: &str,
    value: Option<&str>,
    description: Option<&str>,
    (focused, selected): (bool, bool),
) -> Drawn {
    let drawn = tv.target(id, label, description, rect, focused);
    let fill = if focused {
        DARK.hover
    } else if selected {
        DARK.accent_subtle
    } else {
        DARK.raised
    };
    tv.painter.rect(
        drawn.rect,
        token::RADIUS,
        fill,
        egui::Stroke::new(tv.px(2.), DARK.border),
        egui::StrokeKind::Inside,
    );
    if selected && !focused {
        tv.painter.rect_filled(
            Rect::from_min_size(drawn.rect.min, vec2(tv.px(6.), drawn.rect.height())),
            3,
            DARK.accent_text,
        );
    }
    let inner = drawn.rect.width() - tv.px(2. * token::GUTTER);
    let (label_width, value_width) = if value.is_some() {
        (inner * 0.55, inner * 0.4)
    } else {
        (inner, 0.)
    };
    let ink = if focused { DARK.strong } else { DARK.text };
    tv.text(
        drawn.rect.left_center() + vec2(tv.px(token::GUTTER), 0.),
        Align2::LEFT_CENTER,
        label,
        (token::BODY, focused),
        ink,
        label_width,
    );
    if let Some(value) = value.filter(|value| !value.is_empty()) {
        tv.text(
            drawn.rect.right_center() - vec2(tv.px(token::GUTTER), 0.),
            Align2::RIGHT_CENTER,
            value,
            (token::CAPTION, true),
            if focused {
                DARK.accent_text
            } else {
                DARK.muted
            },
            value_width,
        );
    }
    if focused {
        tv.ring(drawn.rect);
    }
    drawn
}
