// SPDX-License-Identifier: MPL-2.0
//! The living room: the full-screen, controller-first presentation of the
//! shell (ADR-0024, UX-D2).
//!
//! It is a second presentation root over the same shell, never a second
//! application (ADR-0024 §2): it reads the desktop's [`GameList`] (the
//! catalogue, its pictures, the Continue playing query, the per-game
//! soundtrack and save-slot requests), speaks the same [`ShellCommand`]s
//! and always shows the Player audience. Whatever a [`ShellCommand`]
//! cannot carry, such as a path, leaves as a [`LivingRoomHook`].
//!
//! Screens:
//!
//! * Home: a hero for the focused game over its backdrop, or a gradient in
//!   its console's colour, and one shelf at a time: Continue playing, one
//!   shelf per console in the canonical order, Recently added and
//!   Favourites. Empty shelves are hidden. The shoulder buttons jump
//!   between console shelves; the right stick scrolls the focused shelf.
//!   Confirm and Details both open the game's page, so a single press of
//!   the face button never starts a game by accident from a crowded shelf.
//! * Game page: Continue (when the game has a latest save state), Play,
//!   Favourite and Controllers, then its save states, soundtrack, pictures
//!   and, while the game runs in the background, its cheats. A picture
//!   opens full screen. Back returns to the exact tile that opened the page
//!   (`focus` rule 6).
//! * Recovery: first run (language, then folders, then controllers), a
//!   missing BIOS, a media choice, a launch error or a failed Continue,
//!   each a list of answers a pad can give.
//! * Folders: a pad folder browser over an injected [`FolderSource`]. The
//!   living room never opens the operating system's file picker.
//! * Quick menu: over a running game, at 10-foot size (UX-D3, `quick_menu`).
//!   The host's session flow (UX-A4) opens it and holds the pause; it lists
//!   Resume, the save states, Controllers, Display, Settings, Back home and
//!   Quit game. Back home leaves the game paused behind Home, whose focus is
//!   as the player left it; Guide on Home or a game page returns to the
//!   game.
//! * Menu: the Home menu Start opens over any screen (UX-D5): Return to
//!   game while one runs, Switch to desktop, Settings and Quit `TopEmu`.
//! * Settings (UX-D4): the desktop's settings tree as large lists, for the
//!   Player audience (`settings`).
//! * Controllers (UX-D4): a console's player cards and buttons, assigned
//!   and remapped by pressing (`controllers`). The game page's Controllers
//!   action and the Controls tab of a console's settings open it.
//! * Search (UX-D4): an on-screen keyboard beside the matching games,
//!   opened with North from Home (`search`).
//!
//! Home's shelves are built from the catalogue once per catalogue change
//! ([`GameList`]'s revision) and screen width, not on every pass or press:
//! fast movement through a library of thousands of games sorts nothing.
//! A shelf draws only the cards on screen, and asks for the covers of
//! those and of one neighbour each side, inside the library's budget of
//! four texture uploads per pass.
//!
//! Each pass also names the navigation cues it caused ([`NavSound`]); the
//! host plays them only when the player turned navigation sounds on.
//!
//! Input is semantic: [`PadAction`]s from the bridge, plus the arrow keys,
//! Enter, Escape and Backspace. Search also takes typed text. A key event
//! the bridge made from a pad press (it has no physical key) is dropped
//! when the pass has pad actions, so one press acts once. Each pass resets
//! egui's own focus movement, so the focus the living room asks for is the
//! focus the accessibility tree reports.
//!
//! References: `docs/adr/0024-living-room.md` §2–§5 and §9;
//! `crates/top-ui/tests/living_room_mockups.rs` (the reviewed layouts).
mod controllers;
mod focus;
mod folder_browser;
mod game_page;
mod home;
mod home_menu;
mod paint;
mod quick_menu;
mod recovery;
mod search;
mod settings;

use std::{collections::HashMap, fmt, path::PathBuf};

use egui::{Context, Event, Id, Key, Rect, TextureHandle, Ui};

pub use focus::{
    Direction, FocusEntry, ItemKey, PageAction, Screen, Shelf, ShelfKey, Target, TvFocus,
    scroll_into_view,
};
pub use folder_browser::{FolderEntry, FolderPurpose, FolderSource, NoFolders};
pub use home_menu::MenuItem;
pub(crate) use quick_menu::QuickGame;
pub use quick_menu::{DisplayModel, DisplayOption, QuickAction, QuickPanel};
pub use recovery::{FirstRunStep, Recovery};
pub use settings::TvSettings;

use crate::{
    game_list::{GameId, GameList, System, TvPictures},
    layout_scale::{SafeArea, UiScale},
    motion::{Motion, MotionPreference},
    pad::{PadAction, PadDeviceId, pad_actions, pad_glyphs},
    settings::{PlayerCard, SettingsChange, SettingsEdit},
    shell::{ShellCommand, SlotNumber},
};
use folder_browser::{Browser, Row, Up};
use paint::{Tv, fit, token};
use recovery::Choice;
use search::Typed;

/// Which presentation root the host draws (ADR-0024 §2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Presentation {
    /// Windows, menus and the pointer.
    #[default]
    Desktop,
    /// Full screen, read from a sofa, driven by a controller.
    LivingRoom,
}

/// What the host tells the living room each pass.
#[derive(Clone, Copy, Debug)]
pub struct LivingRoomModel<'a> {
    pub motion: Motion,
    pub scale: UiScale,
    pub safe: SafeArea,
    /// The game being started, if any.
    pub launching: Option<GameId>,
    /// The name of the file it waits for while a cloud service downloads it.
    pub cloud_file: Option<&'a str>,
    /// The game running behind the living room, if any.
    pub running: Option<GameId>,
    /// Whether each cheat of the running game is on, in the games
    /// database's order.
    pub cheats: &'a [bool],
    /// The running game's players, for the quick menu's Controllers panel.
    pub players: &'a [PlayerCard],
    /// The display options the quick menu changes while the game plays.
    pub display: DisplayModel<'a>,
    /// The settings and controls the Settings and Controllers screens
    /// show. The host fills it while [`LivingRoom::settings_shown`].
    pub settings: Option<&'a TvSettings<'a>>,
}

impl Default for LivingRoomModel<'_> {
    fn default() -> Self {
        Self {
            motion: Motion::FULL,
            scale: UiScale::DEFAULT,
            safe: SafeArea::TELEVISION,
            launching: None,
            cloud_file: None,
            running: None,
            cheats: &[],
            players: &[],
            display: DisplayModel::default(),
            settings: None,
        }
    }
}

/// A request a [`ShellCommand`] cannot carry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LivingRoomHook {
    /// Start opened the Home menu (UX-D5). The living room draws it; the
    /// host needs to do nothing.
    Menu,
    /// Settings · Display: the interface scale, in percent.
    SetUiScale(u16),
    /// Settings · Display: the safe area, in percent of each side.
    SetSafeArea(u8),
    /// Settings · Display: the motion preference.
    SetMotion(MotionPreference),
    /// Turn a cheat of the running game on or off.
    ToggleCheat {
        game: GameId,
        index: usize,
        enabled: bool,
    },
    /// The folder browser's choice.
    UseFolder {
        purpose: FolderPurpose,
        path: PathBuf,
    },
    /// The folder browser chose a game file to start.
    OpenFile(PathBuf),
    /// A media choice's answer, by its index in the offered list.
    MediaChosen(usize),
    /// The media choice was dismissed.
    MediaCancelled,
    /// The first-run screens are done.
    FirstRunDone,
    /// Search the library for the failed game's moved disc.
    FindDisc,
    /// Start the failed game without the file that is wrong.
    StartWithout,
    /// A recovery screen closed without another answer.
    RecoveryClosed,
    /// Give a player of the running game the controller that pressed
    /// "Use this controller".
    AssignPad { port: usize, device: PadDeviceId },
    /// Exchange the controllers of two players of the running game.
    SwapPlayers(usize, usize),
    /// Step the running game's shader preset forward or back.
    CycleShader { forward: bool },
}

/// A navigation cue (UX-D5, ADR-0024 §10). The host plays a generated
/// tone for each only when the player turned navigation sounds on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NavSound {
    /// The focus moved.
    Move,
    /// An item was chosen, or a screen opened.
    Select,
    /// A screen closed.
    Back,
    /// Nothing happened: the end of a shelf, or Back on Home.
    Error,
}

/// What one living-room pass asks of the host.
#[derive(Debug, Default)]
pub struct LivingRoomOutput {
    pub commands: Vec<ShellCommand>,
    pub hooks: Vec<LivingRoomHook>,
    /// The navigation cues of this pass, in order.
    pub sounds: Vec<NavSound>,
    /// Settings: schema option changes, as the settings window returns
    /// them. The host applies them live.
    pub changes: Vec<SettingsChange>,
    /// Settings and Controllers: edits of the library, audio, video and
    /// bindings, as the settings window returns them.
    pub edits: Vec<SettingsEdit>,
}

/// One run of text a pass drew, for layout checks.
#[derive(Clone, Debug)]
pub struct TextRun {
    pub rect: Rect,
    /// The font size in reference pixels (`layout_scale`).
    pub size: f32,
    pub words: String,
}

/// One focus target a pass drew.
#[derive(Clone, Debug)]
pub struct TargetRun {
    pub id: Id,
    pub label: String,
    pub rect: Rect,
    pub focused: bool,
}

/// What the last pass drew: the measure tests hold the 10-foot rules to.
#[derive(Clone, Debug)]
pub struct LayoutReport {
    /// Points per reference pixel.
    pub unit: f32,
    /// The safe area, in points.
    pub safe: Rect,
    pub texts: Vec<TextRun>,
    pub targets: Vec<TargetRun>,
}

impl Default for LayoutReport {
    fn default() -> Self {
        Self {
            unit: 1.,
            safe: Rect::NOTHING,
            texts: Vec::new(),
            targets: Vec::new(),
        }
    }
}

/// How many items fit on this display.
#[derive(Clone, Copy, Debug)]
struct Fit {
    /// Cards across a shelf.
    cards: usize,
    /// Rows of a list.
    rows: usize,
    /// Settings: rows of the pages column.
    pages: usize,
    /// Settings: rows of a page.
    lines: usize,
    /// Controllers: player cards across.
    players: usize,
    /// Controllers: rows under the cards.
    controls: usize,
    /// Search: results down.
    results: usize,
}

/// How far the right stick scrolls a shelf per pass at full deflection, in
/// items.
const SCROLL_RATE: f32 = 0.25;

/// Home's shelves as last built, with what they were built from.
struct HomeShelves {
    revision: u64,
    cards: usize,
    shelves: Vec<Shelf>,
}

/// The living room's state across passes.
pub struct LivingRoom {
    focus: TvFocus,
    recovery: Option<Recovery>,
    browser: Browser,
    source: Box<dyn FolderSource>,
    /// Save-state thumbnails of the open game page, with the save time they
    /// show. Dropped by [`reset_device`](Self::reset_device).
    slot_textures: HashMap<(GameId, SlotNumber), (Option<String>, TextureHandle)>,
    /// A pointer click from the last pass, acted on in this one.
    clicked: Option<(Screen, Target)>,
    /// The right stick's unspent scroll, in items.
    scroll: f32,
    /// The slot the quick menu last asked to save, while the host says the
    /// save waits.
    queued: Option<SlotNumber>,
    settings: settings::State,
    controllers: controllers::State,
    search: search::State,
    report: LayoutReport,
    /// A game to focus on Home once it is in front (`focus_game`).
    pending_game: Option<GameId>,
    /// Home's shelves, kept until the catalogue or the width changes.
    home_cache: Option<HomeShelves>,
    /// How many times Home's shelves were built.
    home_builds: u64,
}

impl Default for LivingRoom {
    fn default() -> Self {
        Self {
            focus: TvFocus::default(),
            recovery: None,
            browser: Browser::default(),
            source: Box::new(NoFolders),
            slot_textures: HashMap::new(),
            clicked: None,
            scroll: 0.,
            queued: None,
            settings: settings::State::default(),
            controllers: controllers::State::default(),
            search: search::State::default(),
            report: LayoutReport::default(),
            pending_game: None,
            home_cache: None,
            home_builds: 0,
        }
    }
}

impl fmt::Debug for LivingRoom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LivingRoom")
            .field("focus", &self.focus)
            .field("recovery", &self.recovery)
            .field("settings", &self.settings)
            .field("search", &self.search)
            .finish_non_exhaustive()
    }
}

impl LivingRoom {
    /// The focus stack.
    #[must_use]
    pub fn focus(&self) -> &TvFocus {
        &self.focus
    }

    /// What the last pass drew.
    #[must_use]
    pub fn report(&self) -> &LayoutReport {
        &self.report
    }

    /// The recovery screen open now, if any.
    #[must_use]
    pub fn recovery(&self) -> Option<&Recovery> {
        self.recovery.as_ref()
    }

    /// Lists folders for the pad folder browser. The host gives it the file
    /// system; tests give it a fixed tree.
    pub fn set_folder_source(&mut self, source: Box<dyn FolderSource>) {
        self.source = source;
    }

    /// Drops the GPU textures after the host has reset the painter.
    pub fn reset_device(&mut self) {
        self.slot_textures.clear();
    }

    /// Focuses `game`'s tile once Home is in front: on its console's
    /// shelf, else on the first shelf that lists it (UX-D5). Entering the
    /// living room keeps the desktop's selection this way.
    pub fn focus_game(&mut self, game: GameId) {
        self.pending_game = Some(game);
    }

    /// The game the living room is on: the one about to be focused, else
    /// the open game page's, else the focused Home tile's. Switching to
    /// the desktop selects it there (UX-D5).
    #[must_use]
    pub fn selected_game(&self) -> Option<GameId> {
        if let Some(game) = self.pending_game {
            return Some(game);
        }
        self.focus
            .screens()
            .iter()
            .rev()
            .find_map(|screen| match screen {
                Screen::Game(id) | Screen::Viewer(id) => Some(*id),
                _ => None,
            })
            .or(match self.focus.root().target {
                Some(Target {
                    item: ItemKey::Game(id),
                    ..
                }) => Some(id),
                _ => None,
            })
    }

    /// How many times Home's shelves were built from the catalogue. They
    /// are kept between catalogue changes, so moving never rebuilds them.
    #[must_use]
    pub fn home_builds(&self) -> u64 {
        self.home_builds
    }

    /// Returns to Home, closing every screen above it.
    pub fn go_home(&mut self) {
        self.recovery = None;
        self.focus.reset(Screen::Home);
    }

    /// Opens a game's page over the front screen.
    pub fn open_game(&mut self, game: GameId) {
        self.focus.push(Screen::Game(game));
    }

    /// Opens a recovery screen over the front screen, or replaces the one
    /// open now, with its first answer focused.
    pub fn open_recovery(&mut self, recovery: Recovery) {
        self.close_screen(Screen::Recovery);
        self.recovery = Some(recovery);
        self.focus.push(Screen::Recovery);
    }

    /// Shows the host's progress. A progress screen already open keeps its
    /// focus and changes its words.
    pub fn set_working(&mut self, title: String, message: String) {
        let working = Recovery::Working { title, message };
        if matches!(self.recovery, Some(Recovery::Working { .. })) {
            self.recovery = Some(working);
        } else {
            self.open_recovery(working);
        }
    }

    /// Closes the recovery screen, and the folder browser over it, if open.
    pub fn close_recovery(&mut self) {
        if self.recovery.take().is_some() {
            self.close_screen(Screen::Recovery);
        }
    }

    /// Closes `screen` and every screen over it, if it is open above the
    /// root.
    fn close_screen(&mut self, screen: Screen) {
        let screens = self.focus.screens();
        if screens.iter().skip(1).any(|open| *open == screen) {
            self.focus.close_to(screen);
            self.focus.pop();
        }
    }

    /// Draws one pass within the root UI of a `UiBridge::run` pass. A
    /// quick menu left open is put away: the library is in front.
    #[allow(clippy::too_many_lines)] // Screen router and post-draw pass wiring.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        library: &mut GameList,
        model: &LivingRoomModel<'_>,
    ) -> LivingRoomOutput {
        self.close_quick_menu();
        let ctx = ui.ctx().clone();
        library.tv_begin(&ctx);
        let mut tv = Tv::new(ui, model.scale, model.safe, model.motion, pad_glyphs(&ctx));
        let (pages, lines) = settings::fit_lists(&tv);
        let (players, controls) = controllers::fit_lists(&tv);
        let fit = Fit {
            cards: fit(
                tv.safe.width() - tv.px(2. * token::GUTTER),
                tv.px(home::CARD),
                tv.px(token::GAP),
            ),
            rows: fit(
                tv.hint_top() - recovery::list_top(&tv),
                tv.px(token::TARGET),
                tv.px(recovery::ROW_GAP),
            ),
            pages,
            lines,
            players,
            controls,
            results: search::fit_results(&tv),
        };
        self.close_missing(library);
        if self.focus.screen() == Screen::Home
            && let Some(game) = self.pending_game.take()
        {
            let shelves = self.shelves(library, model, fit);
            self.focus_on(game, &shelves);
        }
        let mut out = LivingRoomOutput::default();
        let mut actions = Vec::new();
        if let Some((screen, target)) = self.clicked.take()
            && screen == self.focus.screen()
        {
            let shelves = self.shelves(library, model, fit);
            if self.focus.set_target(target, &shelves) {
                actions.push(PadAction::Confirm);
            }
        }
        let typing = self.focus.screen() == Screen::Search;
        let (pressed, typed) = inputs(&ctx, typing);
        actions.extend(pressed);
        if self.controllers_swallow() {
            // The press that ended a capture reaches the screen now.
            actions.clear();
        }
        if typing {
            self.search_type(typed);
        }
        for action in actions {
            self.act(action, library, model, fit, &mut out);
        }
        if let Screen::Controllers(system) = self.focus.screen() {
            self.controllers_sync(system, model.settings, fit);
        }
        let shelves = self.shelves(library, model, fit);
        self.focus.validate(&shelves);
        let screen = self.focus.screen();
        if let Screen::Game(id) = screen {
            library.tv_request_saves(id);
            library.tv_request_soundtrack(id);
        }
        let (pictures, clicked) = match screen {
            Screen::Home => home::draw(
                &mut tv,
                library,
                &self.focus,
                &shelves,
                model.running.is_some(),
            ),
            Screen::Game(id) => {
                let page = game_page::Page {
                    id,
                    model,
                    focus: &self.focus,
                    shelves: &shelves,
                };
                game_page::draw(&mut tv, library, &page, &mut self.slot_textures)
            }
            Screen::Viewer(id) => game_page::viewer(&mut tv, library, &self.focus, id),
            Screen::Recovery | Screen::Folders => self.draw_list(&mut tv, &shelves),
            Screen::Quick(_) => (TvPictures::default(), None),
            Screen::Menu => {
                let items = MenuItem::all(model.running.is_some());
                (
                    TvPictures::default(),
                    home_menu::draw(&mut tv, &self.focus, &items),
                )
            }
            Screen::Settings => (
                TvPictures::default(),
                self.draw_settings(&mut tv, model.settings, &shelves),
            ),
            Screen::Controllers(system) => (
                TvPictures::default(),
                self.draw_controllers(&mut tv, system, model.settings, &shelves),
            ),
            Screen::Search => (
                TvPictures::default(),
                self.draw_search(&mut tv, library, &shelves),
            ),
        };
        if let Some(target) = clicked {
            self.clicked = Some((screen, target));
        }
        library.tv_plan(&pictures);
        self.report = tv.report;
        // egui moves its own focus on arrow keys and Tab at the end of the
        // pass; the living room has already moved it.
        ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
        out
    }

    /// Focuses `game` on Home: its console's shelf first.
    fn focus_on(&mut self, game: GameId, shelves: &[Shelf]) {
        let item = ItemKey::Game(game);
        let target_shelf = shelves
            .iter()
            .filter(|row| row.items.contains(&item))
            .min_by_key(|row| !row.key.is_system())
            .map(|row| row.key);
        if let Some(key) = target_shelf {
            self.focus.set_target(Target { shelf: key, item }, shelves);
        }
    }

    /// Home's shelves, built again only when the catalogue or the number
    /// of cards across changed since the last build.
    fn home_shelves(&mut self, library: &GameList, cards: usize) -> Vec<Shelf> {
        let revision = library.tv_revision();
        if let Some(cache) = &self.home_cache
            && cache.revision == revision
            && cache.cards == cards
        {
            return cache.shelves.clone();
        }
        let shelves = home::shelves(library, cards);
        self.home_builds += 1;
        self.home_cache = Some(HomeShelves {
            revision,
            cards,
            shelves: shelves.clone(),
        });
        shelves
    }

    /// Closes the pages of games that left the library (`focus` rule 4 for
    /// screens).
    fn close_missing(&mut self, library: &GameList) {
        while let Screen::Game(id) | Screen::Viewer(id) = self.focus.screen()
            && library.tv_game(id).is_none()
            && self.focus.pop().is_some()
        {}
    }

    /// Draws the recovery screen or the folder browser.
    fn draw_list(&self, tv: &mut Tv<'_>, shelves: &[Shelf]) -> (TvPictures, Option<Target>) {
        let (title, message, labels, descriptions): (String, String, Vec<String>, Vec<String>) =
            if self.focus.screen() == Screen::Folders {
                let rows = self.browser.rows();
                let (title, message) = self.browser.words();
                (
                    title,
                    message,
                    rows.iter().map(Row::label).collect(),
                    rows.iter().map(Row::description).collect(),
                )
            } else {
                let (title, message) = self
                    .recovery
                    .as_ref()
                    .map(recovery::words)
                    .unwrap_or_default();
                let labels = self
                    .recovery
                    .as_ref()
                    .map(recovery::choices)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(label, _)| label)
                    .collect();
                (title, message, labels, Vec::new())
            };
        let list = recovery::List {
            title: &title,
            message: &message,
            labels: &labels,
            descriptions: &descriptions,
        };
        (
            TvPictures::default(),
            recovery::draw(tv, &self.focus, shelves, &list),
        )
    }

    fn shelves(&mut self, library: &GameList, model: &LivingRoomModel<'_>, fit: Fit) -> Vec<Shelf> {
        match self.focus.screen() {
            Screen::Home => self.home_shelves(library, fit.cards),
            Screen::Game(id) => game_page::shelves(library, model, id, fit.cards),
            Screen::Viewer(id) => vec![Shelf {
                key: ShelfKey::Pictures,
                items: (0..library.tv_gallery(id).len())
                    .map(ItemKey::Picture)
                    .collect(),
                vertical: false,
                visible: 1,
            }],
            Screen::Recovery => {
                let count = self
                    .recovery
                    .as_ref()
                    .map_or(0, |r| recovery::choices(r).len());
                vec![recovery::shelf(count, fit.rows)]
            }
            Screen::Folders => vec![recovery::shelf(self.browser.rows().len(), fit.rows)],
            Screen::Quick(_) => Vec::new(),
            Screen::Menu => vec![home_menu::shelf(
                MenuItem::all(model.running.is_some()).len(),
            )],
            Screen::Settings => self.settings_shelves(model.settings, fit),
            Screen::Controllers(system) => self.controllers_shelves(system, model.settings, fit),
            Screen::Search => self.search_shelves(library, fit),
        }
    }

    #[allow(clippy::too_many_lines)] // One arm per semantic PadAction.
    fn act(
        &mut self,
        action: PadAction,
        library: &mut GameList,
        model: &LivingRoomModel<'_>,
        fit: Fit,
        out: &mut LivingRoomOutput,
    ) {
        let handled = match self.focus.screen() {
            Screen::Settings => self.settings_act(action, model.settings, fit, out),
            Screen::Controllers(system) => {
                self.controllers_act(action, system, model.settings, fit, out)
            }
            Screen::Search => self.search_act(action, library, model, fit, out),
            _ => false,
        };
        if handled {
            return;
        }
        let shelves = self.shelves(library, model, fit);
        self.focus.validate(&shelves);
        let screen = self.focus.screen();
        match action {
            PadAction::Up | PadAction::Down | PadAction::Left | PadAction::Right => {
                let direction = match action {
                    PadAction::Up => Direction::Up,
                    PadAction::Down => Direction::Down,
                    PadAction::Left => Direction::Left,
                    _ => Direction::Right,
                };
                let moved = self.focus.step(direction, &shelves);
                cue(out, moved);
            }
            PadAction::Confirm => {
                cue_select(out, self.focus.target().is_some());
                self.confirm(library, model, fit, out);
            }
            PadAction::Details => {
                if screen == Screen::Home {
                    cue_select(out, self.focus.target().is_some());
                    self.confirm(library, model, fit, out);
                }
            }
            PadAction::Back => {
                let closes = screen != Screen::Home || self.focus.depth() > 0;
                out.sounds.push(if closes {
                    NavSound::Back
                } else {
                    NavSound::Error
                });
                self.back(library, model, fit, out);
            }
            PadAction::Search => {
                if screen == Screen::Home {
                    out.sounds.push(NavSound::Select);
                    self.open_search();
                }
            }
            PadAction::Menu => {
                if screen == Screen::Menu {
                    self.focus.pop();
                    out.sounds.push(NavSound::Back);
                } else {
                    self.focus.push(Screen::Menu);
                    out.hooks.push(LivingRoomHook::Menu);
                    out.sounds.push(NavSound::Select);
                }
            }
            PadAction::PrevTab | PadAction::NextTab => {
                if screen == Screen::Home {
                    let forward = action == PadAction::NextTab;
                    let moved = self.focus.jump(forward, &shelves, ShelfKey::is_system);
                    cue(out, moved);
                }
            }
            PadAction::PagePrev | PadAction::PageNext => {
                let Some(active) = self
                    .focus
                    .target()
                    .and_then(|target| shelves.iter().find(|row| row.key == target.shelf))
                else {
                    return;
                };
                let direction = match (active.vertical, action == PadAction::PageNext) {
                    (true, true) => Direction::Down,
                    (true, false) => Direction::Up,
                    (false, true) => Direction::Right,
                    (false, false) => Direction::Left,
                };
                let mut moved = false;
                for _ in 0..active.visible.max(1) {
                    if !self.focus.step(direction, &shelves) {
                        break;
                    }
                    moved = true;
                }
                cue(out, moved);
            }
            PadAction::Scroll(x, y) => {
                let vertical = self
                    .focus
                    .target()
                    .and_then(|target| shelves.iter().find(|shelf| shelf.key == target.shelf))
                    .is_some_and(|shelf| shelf.vertical);
                self.scroll += (if vertical { y } else { x }) * SCROLL_RATE;
                let steps = self.scroll.trunc();
                if steps.abs() >= 1. {
                    self.scroll -= steps;
                    self.focus.scroll(&shelves, whole(steps));
                }
            }
            // Guide over the library returns to the game running behind
            // it (ADR-0024 §6.1).
            PadAction::QuickMenu => {
                if model.running.is_some() {
                    out.sounds.push(NavSound::Select);
                    out.commands.push(ShellCommand::ReturnToGame);
                }
            }
            PadAction::QuickMenuHold => {}
        }
    }

    fn confirm(
        &mut self,
        library: &mut GameList,
        model: &LivingRoomModel<'_>,
        fit: Fit,
        out: &mut LivingRoomOutput,
    ) {
        let Some(target) = self.focus.target() else {
            return;
        };
        match (self.focus.screen(), target.item) {
            (Screen::Home, ItemKey::Game(id)) => self.open_page(id, library, model, fit),
            (Screen::Game(game), ItemKey::Action(action)) => match action {
                PageAction::Resume => out.commands.push(ShellCommand::ReturnToGame),
                PageAction::Continue => {
                    out.commands
                        .push(ShellCommand::ResumeFromState { game, slot: None });
                }
                PageAction::Play => out.commands.push(ShellCommand::Launch(game)),
                PageAction::Favourite => out.commands.push(ShellCommand::ToggleFavourite(game)),
                PageAction::Controllers => {
                    let system = library
                        .tv_game(game)
                        .map_or(System::MegaDrive, |game| game.catalogue_system);
                    self.open_controllers(match system {
                        System::All => System::MegaDrive,
                        system => system,
                    });
                }
            },
            (Screen::Game(game), ItemKey::Slot(slot)) => {
                out.commands.push(ShellCommand::ResumeFromState {
                    game,
                    slot: Some(slot),
                });
            }
            (Screen::Game(game), ItemKey::Track(index)) => {
                game_page::play_track(library, game, index);
            }
            (Screen::Game(game), ItemKey::Picture(index)) => {
                self.focus.push(Screen::Viewer(game));
                let shelves = self.shelves(library, model, fit);
                let target = Target {
                    shelf: ShelfKey::Pictures,
                    item: ItemKey::Picture(index),
                };
                self.focus.set_target(target, &shelves);
            }
            (Screen::Game(game), ItemKey::Cheat(index)) => {
                let on = model.running == Some(game) && model.cheats.get(index) == Some(&true);
                out.hooks.push(LivingRoomHook::ToggleCheat {
                    game,
                    index,
                    enabled: !on,
                });
            }
            (Screen::Recovery, ItemKey::Choice(index)) => self.answer(index, out),
            (Screen::Folders, ItemKey::Choice(index)) => self.browse(index, out),
            (Screen::Menu, ItemKey::Choice(index)) => {
                if let Some(item) = MenuItem::all(model.running.is_some()).get(index) {
                    self.focus.pop();
                    match item.command() {
                        Some(command) => out.commands.push(command),
                        None => self.open_settings(),
                    }
                }
            }
            _ => {}
        }
    }

    fn back(
        &mut self,
        library: &GameList,
        model: &LivingRoomModel<'_>,
        fit: Fit,
        out: &mut LivingRoomOutput,
    ) {
        match self.focus.screen() {
            // Back gives up the game that starts, and stays where it was.
            Screen::Home | Screen::Game(_) if model.launching.is_some() => {
                out.commands.push(ShellCommand::CancelLaunch);
            }
            Screen::Home => {}
            Screen::Recovery => match &self.recovery {
                Some(Recovery::FirstRun(FirstRunStep::Language)) => {}
                Some(Recovery::FirstRun(FirstRunStep::Folders)) => {
                    self.open_recovery(Recovery::FirstRun(FirstRunStep::Language));
                }
                Some(Recovery::FirstRun(FirstRunStep::Pads)) => {
                    self.open_recovery(Recovery::FirstRun(FirstRunStep::Folders));
                }
                Some(Recovery::MediaChoice { .. }) => {
                    self.close_recovery();
                    out.hooks.push(LivingRoomHook::MediaCancelled);
                }
                Some(_) | None => {
                    self.close_recovery();
                    out.hooks.push(LivingRoomHook::RecoveryClosed);
                }
            },
            Screen::Folders => match self.browser.up(self.source.as_ref()) {
                Up::Closed => {
                    self.focus.pop();
                }
                Up::Moved(left) => {
                    self.refocus(Screen::Folders);
                    if let Some(index) = left {
                        let shelves = self.shelves(library, model, fit);
                        let target = Target {
                            shelf: ShelfKey::Choices,
                            item: ItemKey::Choice(index),
                        };
                        self.focus.set_target(target, &shelves);
                    }
                }
            },
            Screen::Game(_)
            | Screen::Viewer(_)
            | Screen::Menu
            | Screen::Quick(_)
            | Screen::Settings
            | Screen::Controllers(_)
            | Screen::Search => {
                self.focus.pop();
            }
        }
    }

    /// Opens a game's page with its first action focused: Resume when the
    /// game runs behind the living room, Continue when it has a latest
    /// save state, else Play.
    fn open_page(&mut self, id: GameId, library: &GameList, model: &LivingRoomModel<'_>, fit: Fit) {
        self.focus.push(Screen::Game(id));
        let shelves = self.shelves(library, model, fit);
        let first = if model.running == Some(id) {
            PageAction::Resume
        } else if library.latest_save(id).is_some() {
            PageAction::Continue
        } else {
            PageAction::Play
        };
        let target = Target {
            shelf: ShelfKey::Actions,
            item: ItemKey::Action(first),
        };
        self.focus.set_target(target, &shelves);
    }

    /// A recovery screen's answer.
    fn answer(&mut self, index: usize, out: &mut LivingRoomOutput) {
        let Some(choice) = self
            .recovery
            .as_ref()
            .and_then(|recovery| recovery::choices(recovery).into_iter().nth(index))
            .map(|(_, choice)| choice)
        else {
            return;
        };
        match choice {
            Choice::Language(language) => {
                out.commands.push(ShellCommand::SetLanguage(language));
                self.open_recovery(Recovery::FirstRun(FirstRunStep::Folders));
            }
            Choice::Step(step) => self.open_recovery(Recovery::FirstRun(step)),
            Choice::Folder(purpose) => self.open_folders(purpose),
            Choice::File => self.open_folders(FolderPurpose::GameFile),
            Choice::Done => {
                self.close_recovery();
                out.hooks.push(LivingRoomHook::FirstRunDone);
            }
            Choice::Media(index) => {
                self.close_recovery();
                out.hooks.push(LivingRoomHook::MediaChosen(index));
            }
            Choice::Launch(game) => {
                self.close_recovery();
                out.hooks.push(LivingRoomHook::RecoveryClosed);
                out.commands.push(ShellCommand::Launch(game));
            }
            Choice::FindDisc => {
                self.close_recovery();
                out.hooks.push(LivingRoomHook::FindDisc);
            }
            Choice::StartWithout => {
                self.close_recovery();
                out.hooks.push(LivingRoomHook::StartWithout);
            }
            Choice::Back => {
                let media = matches!(self.recovery, Some(Recovery::MediaChoice { .. }));
                self.close_recovery();
                out.hooks.push(if media {
                    LivingRoomHook::MediaCancelled
                } else {
                    LivingRoomHook::RecoveryClosed
                });
            }
        }
    }

    /// Opens the pad folder browser over the front screen.
    pub fn open_folders(&mut self, purpose: FolderPurpose) {
        self.browser.open(purpose, self.source.as_ref());
        self.focus.push(Screen::Folders);
    }

    /// A folder browser row.
    fn browse(&mut self, index: usize, out: &mut LivingRoomOutput) {
        let Some(row) = self.browser.rows().into_iter().nth(index) else {
            return;
        };
        match row {
            Row::Up => {
                if matches!(self.browser.up(self.source.as_ref()), Up::Closed) {
                    self.focus.pop();
                } else {
                    self.refocus(Screen::Folders);
                }
            }
            Row::Entry(entry) if entry.folder => {
                self.browser.enter(entry.path, self.source.as_ref());
                self.refocus(Screen::Folders);
            }
            Row::Entry(entry) => {
                self.focus.pop();
                self.close_recovery();
                out.hooks.push(LivingRoomHook::OpenFile(entry.path));
            }
            Row::Use(path) => {
                let purpose = self.browser.purpose();
                self.focus.pop();
                out.hooks.push(LivingRoomHook::UseFolder { purpose, path });
                match (&self.recovery, purpose) {
                    (Some(Recovery::FirstRun(_)), FolderPurpose::LibraryFolder) => {
                        self.open_recovery(Recovery::FirstRun(FirstRunStep::Pads));
                    }
                    (Some(Recovery::MissingBios { .. }), FolderPurpose::BiosFolder) => {
                        self.close_recovery();
                    }
                    _ => {}
                }
            }
        }
    }

    /// Gives the front screen a fresh focus entry, for a list whose rows
    /// changed meaning.
    fn refocus(&mut self, screen: Screen) {
        if self.focus.screen() == screen {
            self.focus.pop();
        }
        self.focus.push(screen);
    }
}

/// A move's cue: Move when the focus moved, Error at an end.
fn cue(out: &mut LivingRoomOutput, moved: bool) {
    out.sounds.push(if moved {
        NavSound::Move
    } else {
        NavSound::Error
    });
}

/// A choice's cue: Select when something is focused, Error otherwise.
fn cue_select(out: &mut LivingRoomOutput, focused: bool) {
    out.sounds.push(if focused {
        NavSound::Select
    } else {
        NavSound::Error
    });
}

/// This pass's actions, the pad's then the keyboard's, and, while
/// `typing`, the text typed. Backspace deletes while typing and goes back
/// otherwise.
fn inputs(ctx: &Context, typing: bool) -> (Vec<PadAction>, Vec<Typed>) {
    let mut actions: Vec<PadAction> = pad_actions(ctx)
        .into_iter()
        .filter(|event| event.pressed)
        .map(|event| event.action)
        .collect();
    // A pad press also reaches egui as a key without a physical key; the
    // pad action already stands for it.
    let from_pad = !actions.is_empty();
    let mut typed = Vec::new();
    ctx.input(|input| {
        for event in &input.events {
            match event {
                Event::Text(text) if typing => typed.push(Typed::Text(text.clone())),
                Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    ..
                } => {
                    if from_pad && physical_key.is_none() {
                        continue;
                    }
                    actions.push(match key {
                        Key::ArrowUp => PadAction::Up,
                        Key::ArrowDown => PadAction::Down,
                        Key::ArrowLeft => PadAction::Left,
                        Key::ArrowRight => PadAction::Right,
                        Key::Enter => PadAction::Confirm,
                        Key::Backspace if typing => {
                            typed.push(Typed::Delete);
                            continue;
                        }
                        Key::Escape | Key::Backspace => PadAction::Back,
                        _ => continue,
                    });
                }
                _ => {}
            }
        }
    });
    (actions, typed)
}

/// A whole number of scroll steps.
#[allow(clippy::cast_possible_truncation)] // `steps` is a small whole number.
fn whole(steps: f32) -> isize {
    steps as isize
}
