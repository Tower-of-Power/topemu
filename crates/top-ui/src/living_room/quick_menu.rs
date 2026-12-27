// SPDX-License-Identifier: MPL-2.0
//! The living room's quick menu over a running game (UX-D3, #1052;
//! ADR-0024 §6; legacy epic #152).
//!
//! # Overview
//!
//! Guide, the Select+Start chord or Escape over a game played in the living
//! room opens this menu at 10-foot size: the game's name and state on the
//! left with its actions, the session and its selected save state on the
//! right, and the controller hints at the bottom. Its actions are Resume,
//! Save state, Load state, All states (a carousel of every slot), Rewind,
//! Reset, Controllers, Display, Settings, Back home and Quit game.
//!
//! # Rules
//!
//! 1. **The host owns the flow.** UX-A4's session flow in `top-app` opens
//!    the menu, holds the pause, says when the session acknowledged it
//!    ([`QuickMenuModel::ready`]) and when a save waits for the next
//!    completed field ([`QuickMenuModel::save_queued`]). This module never
//!    pauses, resumes or saves by itself: it draws, and returns
//!    `ShellCommand`s and hooks.
//! 2. **Focus.** Opening pushes `Screen::Quick(QuickPanel::Root)` over the
//!    living room's focus stack, on Resume. A panel pushes its own entry
//!    and Back pops it, so Back lands on the action that opened the panel
//!    (ADR-0024 §3.2 rule 6, §6.4).
//! 3. **Leaving.** Guide resumes from anywhere. Back (East) and Escape
//!    resume from the root and step back from a panel. Until the pause is
//!    acknowledged the menu shows only that the game is pausing, and Guide,
//!    Back and Escape still resume.
//! 4. **Back home** sends the session to the background
//!    (`ShellCommand::BackToLibrary`, paused and alive) and returns to
//!    Home with its focus as the player left it. **Quit game** asks first,
//!    on Keep playing, then ends the session (`ShellCommand::CloseGame`).
//! 5. **Doubled presses.** A pad that drives the interface also sends the
//!    keyboard adapter's keys, so one press may arrive as a key and as an
//!    action in the same pass. Each direction moves by the larger of its
//!    key presses and its first action presses, plus the action's repeats;
//!    a choice or a step back counts once (as the desktop's quick menu).
//! 6. **States.** South saves into the focused slot, West loads it. A save
//!    the host queues says "Saving when the game resumes" on its tile and
//!    in the session card until it is written. Thumbnails share the living
//!    room's slot texture cache, which `LivingRoom::reset_device` drops; a
//!    slot written again (new field or save time) uploads again.
//! 7. **Controllers.** South on a player's "Use this controller" gives that
//!    player the controller that pressed it; "Swap with …" exchanges the
//!    controllers of that player and the next one (UX-A10's rules,
//!    applied by the host to the running game's layout at once).
//! 8. **Display.** Integer scaling, the shader preset and Auto HDR change
//!    without restarting the game. Left and Right step through presets.
//! 9. One focus: each pass resets egui's own focus movement, so the
//!    accessibility tree's focus is the focused row or tile.
//! 10. Cues: moves, choices and steps back name their `NavSound`s as the
//!     living room's own screens do (UX-D5); the host plays them only with
//!     navigation sounds on.
//!
//! # References
//!
//! * `docs/adr/0024-living-room.md` §3.2, §4, §5.3, §6 and §9.
//! * `crates/top-ui/src/shell/quick_menu.rs` (the desktop's drawing of the
//!   same flow, and the doubled-press rule).
//! * `apps/top-app/src/desktop/session_flow.rs` (the host's flow).
//! * `crates/top-ui/src/settings/controls_model.rs` (player cards).
//! * `crates/top-ui/tests/living_room_mockups.rs` (the quick menu and
//!   controllers mockups this follows).
use std::collections::HashMap;

use egui::{
    Align2, Color32, ColorImage, Context, Event, Id, Key, Rect, Stroke, StrokeKind, TextureHandle,
    TextureId, TextureOptions, Ui, pos2, vec2,
};
use top_i18n::t;

use super::{
    Direction, ItemKey, LivingRoom, LivingRoomHook, LivingRoomModel, LivingRoomOutput, NavSound,
    Screen, Shelf, ShelfKey, Target, TvFocus, cue, cue_select, home,
    paint::{Tv, fit, float, token},
};
use crate::{
    design::DARK,
    game_list::{GameId, GameList},
    pad::{PadAction, PadControl, PadDeviceId, pad_actions, pad_glyphs},
    settings::{
        HdrEdit, PlayerCard,
        controls_model::{glyph_family, player_title},
    },
    shell::{QuickMenuModel, SLOT_COUNT, SavedSlot, ShellCommand, SlotNumber},
};

/// A screen of the quick menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QuickPanel {
    /// The actions.
    Root,
    /// Every save slot, with its thumbnail.
    States,
    /// The players and their controllers.
    Controllers,
    /// Live display options.
    Display,
    /// "Quit the game?"
    Quit,
}

/// One action of the quick menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QuickAction {
    Resume,
    SaveState,
    LoadState,
    /// Open the save state carousel.
    States,
    Rewind,
    Reset,
    /// The Atari 5200 on-screen keypad, listed only for that console.
    Keypad,
    /// The switches and knobs of the console, where it has some.
    Console,
    Controllers,
    Display,
    Settings,
    /// Leave the game paused in the background and show Home.
    BackHome,
    QuitGame,
}

impl QuickAction {
    /// Every action, in the order the menu lists them.
    pub const ALL: [Self; 13] = [
        Self::Resume,
        Self::SaveState,
        Self::LoadState,
        Self::States,
        Self::Rewind,
        Self::Reset,
        Self::Keypad,
        Self::Console,
        Self::Controllers,
        Self::Display,
        Self::Settings,
        Self::BackHome,
        Self::QuitGame,
    ];

    /// The catalogue message that names the action
    /// (`locales/en-US/living_room.ftl`).
    #[must_use]
    pub const fn message_id(self) -> &'static str {
        match self {
            Self::Resume => "living-room-quick-resume",
            Self::SaveState => "living-room-quick-save-state",
            Self::LoadState => "living-room-quick-load-state",
            Self::States => "living-room-quick-states",
            Self::Rewind => "living-room-quick-rewind",
            Self::Reset => "living-room-quick-reset",
            Self::Keypad => "living-room-quick-keypad",
            Self::Console => "living-room-quick-console-panel",
            Self::Controllers => "living-room-quick-controllers",
            Self::Display => "living-room-quick-display",
            Self::Settings => "living-room-quick-settings",
            Self::BackHome => "living-room-quick-back-home",
            Self::QuitGame => "living-room-quick-quit",
        }
    }

    /// The action's name in the interface language.
    #[must_use]
    pub fn label(self) -> String {
        t!(self.message_id())
    }

    /// The action's place in [`Self::ALL`].
    const fn index(self) -> usize {
        match self {
            Self::Resume => 0,
            Self::SaveState => 1,
            Self::LoadState => 2,
            Self::States => 3,
            Self::Rewind => 4,
            Self::Reset => 5,
            Self::Keypad => 6,
            Self::Console => 7,
            Self::Controllers => 8,
            Self::Display => 9,
            Self::Settings => 10,
            Self::BackHome => 11,
            Self::QuitGame => 12,
        }
    }
}

/// An option of the Display panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DisplayOption {
    /// Whole multiples of the native picture height.
    IntegerScaling,
    /// The shader preset in effect for the running game.
    Shader,
    /// The highlight preference in effect for the running game.
    AutoHdr,
}

/// The display options the host can change while the game plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisplayModel<'a> {
    pub integer_scaling: bool,
    /// The shader preset in effect, by its name in the interface, or
    /// `None` when this host cannot draw presets.
    pub shader: Option<&'a str>,
    /// The requested mode, even when the display has fallen back to SDR.
    pub auto_hdr: Option<top_gfx::hdr::AutoHdrMode>,
    /// The game's key when it owns the mode. Inherited modes edit the default.
    pub hdr_game: Option<&'a str>,
    pub hdr_note: Option<&'a str>,
}

/// What the shell tells the quick menu about the running game each pass.
#[derive(Clone, Copy, Debug)]
pub(crate) struct QuickGame<'a> {
    pub id: GameId,
    /// The host's flow: whether the pause is acknowledged and a save waits.
    pub menu: QuickMenuModel,
    /// The slot Save state and Load state use: the shell's selected slot.
    pub slot: SlotNumber,
    pub slots: &'a [Option<SavedSlot<'a>>; SLOT_COUNT],
    /// Whether each action can act now, in [`QuickAction::ALL`]'s order.
    pub enabled: [bool; QuickAction::ALL.len()],
    /// A state can be loaded now (not in integrity mode), from any slot
    /// that holds one.
    pub load_states: bool,
    /// The keypad action opens an on-screen keyboard instead.
    pub screen_keyboard: bool,
}

/// The quick menu's panel width, in reference pixels.
const PANEL: f32 = 760.;
/// The gap between two rows, in reference pixels.
const ROW_GAP: f32 = 12.;
/// A save state tile's width and picture height (4:3), in reference
/// pixels.
const STATE_CARD: f32 = 320.;
const STATE_PICTURE: f32 = 240.;
/// The widest a player card grows, in reference pixels.
const PLAYER_CARD: f32 = 560.;

/// How many rows and tiles fit: `(rows of a list, tiles of the carousel)`.
type QuickFit = (usize, usize);

/// What one quick-menu pass acts on.
#[derive(Clone, Copy)]
struct Inputs<'v> {
    game: &'v QuickGame<'v>,
    model: &'v LivingRoomModel<'v>,
    fit: QuickFit,
}

/// The top of a list panel's first row, in points.
fn list_top(tv: &Tv<'_>) -> f32 {
    tv.safe.top() + tv.px(token::GUTTER + token::TITLE * 1.4 + token::CAPTION * 1.4 + token::GAP)
}

/// How many rows and carousel tiles this display shows.
fn quick_fit(tv: &Tv<'_>) -> QuickFit {
    (
        fit(
            tv.hint_top() - list_top(tv),
            tv.px(token::TARGET),
            tv.px(ROW_GAP),
        ),
        fit(
            tv.safe.width() - tv.px(2. * token::GUTTER),
            tv.px(STATE_CARD),
            tv.px(token::GAP),
        ),
    )
}

/// A panel's shelves. Nothing is focusable until the pause is
/// acknowledged.
fn shelves(panel: QuickPanel, inputs: Inputs<'_>) -> Vec<Shelf> {
    let Inputs { game, model, fit } = inputs;
    if !game.menu.ready {
        return Vec::new();
    }
    let list = |key: ShelfKey, items: Vec<ItemKey>| Shelf {
        key,
        items,
        vertical: true,
        visible: fit.0,
    };
    match panel {
        QuickPanel::Root => vec![list(
            ShelfKey::Menu,
            QuickAction::ALL
                .into_iter()
                .filter(|action| game.enabled[action.index()])
                .map(ItemKey::Quick)
                .collect(),
        )],
        QuickPanel::States => vec![Shelf {
            key: ShelfKey::States,
            items: (1_u8..)
                .take(SLOT_COUNT)
                .filter_map(SlotNumber::new)
                .map(ItemKey::Slot)
                .collect(),
            vertical: false,
            visible: fit.1,
        }],
        QuickPanel::Controllers => {
            let players: Vec<ItemKey> = model
                .players
                .iter()
                .map(|card| ItemKey::Player(card.port))
                .collect();
            let row = |key: ShelfKey| Shelf {
                key,
                items: players.clone(),
                vertical: false,
                visible: players.len(),
            };
            let mut shelves = Vec::with_capacity(2);
            if !players.is_empty() {
                shelves.push(row(ShelfKey::Assign));
            }
            if players.len() > 1 {
                shelves.push(row(ShelfKey::Swap));
            }
            shelves
        }
        QuickPanel::Display => {
            let mut items = vec![ItemKey::Display(DisplayOption::IntegerScaling)];
            if model.display.shader.is_some() {
                items.push(ItemKey::Display(DisplayOption::Shader));
            }
            if model.display.auto_hdr.is_some() {
                items.push(ItemKey::Display(DisplayOption::AutoHdr));
            }
            vec![list(ShelfKey::Options, items)]
        }
        QuickPanel::Quit => vec![list(
            ShelfKey::Choices,
            vec![ItemKey::Choice(0), ItemKey::Choice(1)],
        )],
    }
}

/// The player a swap from `port` trades with: the next card, the first
/// after the last.
fn other_player(players: &[PlayerCard], port: usize) -> Option<usize> {
    let at = players.iter().position(|card| card.port == port)?;
    let next = players.get(at + 1).or_else(|| players.first())?;
    (next.port != port).then_some(next.port)
}

/// This pass's quick-menu input, with the controller that pressed South
/// or West. See the module notes, rule 5, for doubled presses.
fn navigation(ctx: &Context) -> Vec<(PadAction, Option<PadDeviceId>)> {
    const DIRECTIONS: [PadAction; 4] = [
        PadAction::Up,
        PadAction::Down,
        PadAction::Left,
        PadAction::Right,
    ];
    let mut key_presses = [0_usize; 4];
    let (mut key_confirm, mut key_back) = (false, false);
    ctx.input(|input| {
        for event in &input.events {
            let Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            if !modifiers.is_none() {
                continue;
            }
            match key {
                Key::ArrowUp => key_presses[0] += 1,
                Key::ArrowDown => key_presses[1] += 1,
                Key::ArrowLeft => key_presses[2] += 1,
                Key::ArrowRight => key_presses[3] += 1,
                Key::Enter | Key::Space if !repeat => key_confirm = true,
                Key::Escape | Key::Backspace if !repeat => key_back = true,
                _ => {}
            }
        }
    });
    let (mut edges, mut repeats) = ([0_usize; 4], [0_usize; 4]);
    let (mut confirm, mut details, mut back, mut guide) = (None, None, false, false);
    for event in pad_actions(ctx).into_iter().filter(|event| event.pressed) {
        if let Some(direction) = DIRECTIONS.iter().position(|action| *action == event.action) {
            if event.repeat {
                repeats[direction] += 1;
            } else {
                edges[direction] += 1;
            }
            continue;
        }
        if event.repeat {
            continue;
        }
        match event.action {
            PadAction::Confirm => confirm = confirm.or(Some(event.device)),
            PadAction::Details => details = details.or(Some(event.device)),
            PadAction::Back => back = true,
            PadAction::QuickMenu => guide = true,
            _ => {}
        }
    }
    if guide {
        // Guide resumes, whatever else the pass held.
        return vec![(PadAction::QuickMenu, None)];
    }
    let mut out = Vec::new();
    for (index, action) in DIRECTIONS.into_iter().enumerate() {
        for _ in 0..key_presses[index].max(edges[index]) + repeats[index] {
            out.push((action, None));
        }
    }
    if confirm.is_some() || key_confirm {
        out.push((PadAction::Confirm, confirm));
    }
    if let Some(device) = details {
        out.push((PadAction::Details, Some(device)));
    }
    if back || key_back {
        out.push((PadAction::Back, None));
    }
    out
}

/// The texture of a running game's save slot thumbnail, uploaded again when
/// the slot was written since (another field or save time).
fn slot_picture(
    ctx: &Context,
    textures: &mut HashMap<(GameId, SlotNumber), (Option<String>, TextureHandle)>,
    key: (GameId, SlotNumber),
    slot: SavedSlot<'_>,
) -> Option<(TextureId, egui::Vec2)> {
    let thumbnail = slot.thumbnail?;
    let stamp = Some(format!("{}#{}", slot.saved.unwrap_or_default(), slot.field));
    let fresh = textures.get(&key).is_some_and(|(seen, _)| *seen == stamp);
    if !fresh {
        let image = ColorImage::from_rgb(thumbnail.size(), thumbnail.rgb());
        let texture = ctx.load_texture(
            format!("living room quick slot {} {}", key.0.0, key.1.get()),
            image,
            TextureOptions::LINEAR,
        );
        textures.insert(key, (stamp, texture));
    }
    textures
        .get(&key)
        .map(|(_, texture)| (texture.id(), texture.size_vec2()))
}

/// "Slot 3", with its save time when it holds a state.
fn slot_line(game: &QuickGame<'_>, slot: SlotNumber) -> String {
    let slot_name = t!("living-room-slot", number = slot.get());
    match game.slots.get(slot.index()).copied().flatten() {
        Some(SavedSlot {
            saved: Some(saved), ..
        }) => format!("{slot_name} · {saved}"),
        Some(_) => format!("{slot_name} · {}", t!("living-room-quick-slot-saved")),
        None => format!("{slot_name} · {}", t!("living-room-quick-slot-empty")),
    }
}

impl LivingRoom {
    /// The quick menu's panel in front, while the quick menu is open.
    #[must_use]
    pub fn quick_panel(&self) -> Option<QuickPanel> {
        match self.focus.screen() {
            Screen::Quick(panel) => Some(panel),
            _ => None,
        }
    }

    /// Puts the quick menu away: its panels close and a save it was
    /// waiting on is forgotten. The screens under it keep their focus.
    pub(crate) fn close_quick_menu(&mut self) {
        while self.quick_panel().is_some() && self.focus.pop().is_some() {}
        self.queued = None;
    }

    /// Draws the quick menu over the running game, within the root UI of a
    /// `UiBridge::run` pass, while the host holds it open. While a window
    /// the host draws later in the pass is over it (`interactive` false),
    /// the menu takes no input.
    pub(crate) fn show_quick_menu(
        &mut self,
        ui: &Ui,
        library: &GameList,
        model: &LivingRoomModel<'_>,
        game: &QuickGame<'_>,
        interactive: bool,
    ) -> LivingRoomOutput {
        let ctx = ui.ctx().clone();
        let mut tv = Tv::new(ui, model.scale, model.safe, model.motion, pad_glyphs(&ctx));
        if self.quick_panel().is_none() {
            self.focus.push(Screen::Quick(QuickPanel::Root));
            self.clicked = None;
        }
        if !game.menu.save_queued {
            self.queued = None;
        }
        let inputs = Inputs {
            game,
            model,
            fit: quick_fit(&tv),
        };
        let mut out = LivingRoomOutput::default();
        let clicked = self.clicked.take();
        if interactive {
            let mut actions = Vec::new();
            if let Some((screen, target)) = clicked
                && screen == self.focus.screen()
                && let Some(panel) = self.quick_panel()
                && self.focus.set_target(target, &shelves(panel, inputs))
            {
                actions.push((PadAction::Confirm, None));
            }
            actions.extend(navigation(&ctx));
            for (action, device) in actions {
                if self.quick_panel().is_none() {
                    break;
                }
                self.quick_act(action, device, inputs, &mut out);
            }
        }
        if let Some(panel) = self.quick_panel() {
            let shelves = shelves(panel, inputs);
            self.focus.validate(&shelves);
            let (title, facts) = library
                .tv_game(game.id)
                .map(|entry| (entry.title.clone(), home::facts(entry)))
                .unwrap_or_default();
            let view = View {
                game,
                model,
                focus: &self.focus,
                shelves: &shelves,
                queued: self.queued,
                title: &title,
                facts: &facts,
            };
            if let Some(target) = draw(&mut tv, panel, &view, &mut self.slot_textures) {
                self.clicked = Some((Screen::Quick(panel), target));
            }
        }
        // The host applies edits after layout. Even an SDR fallback needs
        // another pass to show the new mode and output note.
        if !out.edits.is_empty() {
            ctx.request_repaint();
        }
        self.report = tv.report;
        // egui moves its own focus on arrow keys and Tab at the end of the
        // pass; the quick menu has already moved it.
        ctx.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
        out
    }

    fn quick_act(
        &mut self,
        action: PadAction,
        device: Option<PadDeviceId>,
        inputs: Inputs<'_>,
        out: &mut LivingRoomOutput,
    ) {
        let Some(panel) = self.quick_panel() else {
            return;
        };
        let shelves = shelves(panel, inputs);
        self.focus.validate(&shelves);
        match action {
            PadAction::QuickMenu => {
                out.sounds.push(NavSound::Back);
                self.resume(out);
            }
            PadAction::Back => {
                out.sounds.push(NavSound::Back);
                if panel == QuickPanel::Root {
                    self.resume(out);
                } else {
                    self.focus.pop();
                }
            }
            PadAction::Up => {
                let moved = self.focus.step(Direction::Up, &shelves);
                cue(out, moved);
            }
            PadAction::Down => {
                let moved = self.focus.step(Direction::Down, &shelves);
                cue(out, moved);
            }
            PadAction::Left | PadAction::Right => {
                let forward = action == PadAction::Right;
                let item = self.focus.target().map(|target| target.item);
                if panel == QuickPanel::Display
                    && item == Some(ItemKey::Display(DisplayOption::Shader))
                {
                    out.sounds.push(NavSound::Select);
                    out.hooks.push(LivingRoomHook::CycleShader { forward });
                } else if panel == QuickPanel::Display
                    && item == Some(ItemKey::Display(DisplayOption::AutoHdr))
                    && let Some(mode) = inputs.model.display.auto_hdr
                {
                    out.sounds.push(NavSound::Select);
                    out.edits.push(
                        HdrEdit::Mode(mode)
                            .step(forward)
                            .scoped(inputs.model.display.hdr_game, false),
                    );
                } else {
                    let direction = if forward {
                        Direction::Right
                    } else {
                        Direction::Left
                    };
                    let moved = self.focus.step(direction, &shelves);
                    cue(out, moved);
                }
            }
            PadAction::Confirm => {
                cue_select(out, self.focus.target().is_some());
                self.quick_confirm(panel, device, inputs, out);
            }
            PadAction::Details => {
                let loads = self.quick_load(panel, inputs, out);
                cue_select(out, loads);
            }
            _ => {}
        }
    }

    /// Resume: the host restores the pause the player had (UX-A4).
    fn resume(&mut self, out: &mut LivingRoomOutput) {
        out.commands.push(ShellCommand::CloseQuickMenu);
        self.close_quick_menu();
    }

    /// Opens a panel over the menu, focused on `target` when it exists.
    fn open_panel(&mut self, panel: QuickPanel, target: Option<Target>, inputs: Inputs<'_>) {
        self.focus.push(Screen::Quick(panel));
        let shelves = shelves(panel, inputs);
        if let Some(target) = target {
            self.focus.set_target(target, &shelves);
        }
        self.focus.validate(&shelves);
    }

    fn quick_confirm(
        &mut self,
        panel: QuickPanel,
        device: Option<PadDeviceId>,
        inputs: Inputs<'_>,
        out: &mut LivingRoomOutput,
    ) {
        let Some(target) = self.focus.target() else {
            return;
        };
        let Inputs { game, model, .. } = inputs;
        match (panel, target.item) {
            (QuickPanel::Root, ItemKey::Quick(action)) => self.quick_choose(action, inputs, out),
            (QuickPanel::States, ItemKey::Slot(slot)) => {
                if game.enabled[QuickAction::SaveState.index()] {
                    out.commands.push(ShellCommand::SaveSlot(slot));
                    self.queued = Some(slot);
                }
            }
            (QuickPanel::Controllers, ItemKey::Player(port)) => {
                if target.shelf == ShelfKey::Swap {
                    if let Some(other) = other_player(model.players, port) {
                        out.hooks.push(LivingRoomHook::SwapPlayers(port, other));
                    }
                } else if let Some(device) = device {
                    out.hooks.push(LivingRoomHook::AssignPad { port, device });
                }
            }
            (QuickPanel::Display, ItemKey::Display(DisplayOption::IntegerScaling)) => {
                out.commands.push(ShellCommand::SetIntegerScaling(
                    !model.display.integer_scaling,
                ));
            }
            (QuickPanel::Display, ItemKey::Display(DisplayOption::Shader)) => {
                out.hooks
                    .push(LivingRoomHook::CycleShader { forward: true });
            }
            (QuickPanel::Display, ItemKey::Display(DisplayOption::AutoHdr)) => {
                if let Some(mode) = model.display.auto_hdr {
                    out.edits.push(
                        HdrEdit::Mode(mode)
                            .step(true)
                            .scoped(model.display.hdr_game, false),
                    );
                }
            }
            (QuickPanel::Quit, ItemKey::Choice(0)) => {
                out.commands.push(ShellCommand::CloseGame);
                self.close_quick_menu();
                self.go_home();
            }
            (QuickPanel::Quit, ItemKey::Choice(_)) => {
                self.focus.pop();
            }
            _ => {}
        }
    }

    /// West on a save state tile: load it and play. Returns whether it
    /// loaded.
    fn quick_load(
        &mut self,
        panel: QuickPanel,
        inputs: Inputs<'_>,
        out: &mut LivingRoomOutput,
    ) -> bool {
        let Some(Target {
            item: ItemKey::Slot(slot),
            ..
        }) = self.focus.target()
        else {
            return false;
        };
        let game = inputs.game;
        let held = game.slots.get(slot.index()).is_some_and(Option::is_some);
        if panel == QuickPanel::States && held && game.load_states {
            out.commands
                .extend([ShellCommand::LoadSlot(slot), ShellCommand::CloseQuickMenu]);
            self.close_quick_menu();
            return true;
        }
        false
    }

    fn quick_choose(
        &mut self,
        action: QuickAction,
        inputs: Inputs<'_>,
        out: &mut LivingRoomOutput,
    ) {
        let slot = inputs.game.slot;
        match action {
            QuickAction::Resume => self.resume(out),
            // The menu stays: the save is written now, or once the game
            // resumes, and the menu says which (UX-A3).
            QuickAction::SaveState => {
                out.commands.push(ShellCommand::SaveSlot(slot));
                self.queued = Some(slot);
            }
            // A loaded state or a reset is played at once.
            QuickAction::LoadState => {
                out.commands
                    .extend([ShellCommand::LoadSlot(slot), ShellCommand::CloseQuickMenu]);
                self.close_quick_menu();
            }
            QuickAction::Reset => {
                out.commands
                    .extend([ShellCommand::Reset, ShellCommand::CloseQuickMenu]);
                self.close_quick_menu();
            }
            QuickAction::Rewind => out.commands.push(ShellCommand::RewindField),
            // The game plays on under the keypad.
            QuickAction::Keypad => {
                out.commands
                    .extend([ShellCommand::CloseQuickMenu, ShellCommand::OpenKeypadForPad]);
                self.close_quick_menu();
            }
            QuickAction::Console => {
                out.commands.extend([
                    ShellCommand::CloseQuickMenu,
                    ShellCommand::OpenConsolePanelForPad,
                ]);
                self.close_quick_menu();
            }
            QuickAction::States => {
                let target = Target {
                    shelf: ShelfKey::States,
                    item: ItemKey::Slot(slot),
                };
                self.open_panel(QuickPanel::States, Some(target), inputs);
            }
            QuickAction::Controllers => self.open_panel(QuickPanel::Controllers, None, inputs),
            QuickAction::Display => self.open_panel(QuickPanel::Display, None, inputs),
            // The settings window opens over the menu, which takes no input
            // until it closes (the shell gives the window its opener).
            QuickAction::Settings => out.commands.push(ShellCommand::OpenSettings),
            QuickAction::BackHome => {
                out.commands.push(ShellCommand::BackToLibrary);
                self.close_quick_menu();
                self.go_home();
            }
            // Ask first, on the answer that keeps the game.
            QuickAction::QuitGame => {
                let keep = Target {
                    shelf: ShelfKey::Choices,
                    item: ItemKey::Choice(1),
                };
                self.open_panel(QuickPanel::Quit, Some(keep), inputs);
            }
        }
    }
}

/// What one quick-menu drawing pass reads.
struct View<'v> {
    game: &'v QuickGame<'v>,
    model: &'v LivingRoomModel<'v>,
    focus: &'v TvFocus,
    shelves: &'v [Shelf],
    /// The slot this menu last asked to save.
    queued: Option<SlotNumber>,
    title: &'v str,
    facts: &'v str,
}

impl View<'_> {
    /// The slot a save waits for the next completed field on, while the
    /// host says one does.
    fn pending(&self) -> Option<SlotNumber> {
        self.game
            .menu
            .save_queued
            .then_some(self.queued.unwrap_or(self.game.slot))
    }
}

/// One row of a list panel.
struct Row {
    item: ItemKey,
    label: String,
    /// A short reading at the row's right end.
    value: Option<String>,
    /// What a screen reader adds to the row.
    description: Option<String>,
    danger: bool,
}

impl Row {
    fn new(item: ItemKey, label: String) -> Self {
        Self {
            item,
            label,
            value: None,
            description: None,
            danger: false,
        }
    }
}

/// Draws a panel. Returns the target the pointer clicked.
fn draw(
    tv: &mut Tv<'_>,
    panel: QuickPanel,
    view: &View<'_>,
    textures: &mut HashMap<(GameId, SlotNumber), (Option<String>, TextureHandle)>,
) -> Option<Target> {
    textures.retain(|(game, _), _| *game == view.game.id);
    // The paused picture stays visible, dimmed under the menu.
    tv.painter.rect_filled(tv.screen, 0, DARK.backdrop);
    if panel != QuickPanel::Root {
        tv.painter
            .rect_filled(tv.screen, 0, Color32::from_black_alpha(90));
    }
    match panel {
        QuickPanel::Root => draw_root(tv, view, textures),
        QuickPanel::States => draw_states(tv, view, textures),
        QuickPanel::Controllers => draw_controllers(tv, view),
        QuickPanel::Display => draw_display(tv, view),
        QuickPanel::Quit => draw_quit(tv, view),
    }
}

/// A list panel on the left of the safe area: a heading, a subtitle and
/// the rows of `key`. Returns the row the pointer clicked.
fn list_panel(
    tv: &mut Tv<'_>,
    view: &View<'_>,
    panel: QuickPanel,
    (heading, subtitle): (&str, &str),
    key: ShelfKey,
    rows: &[Row],
) -> Option<Target> {
    let area = Rect::from_min_max(
        tv.safe.min,
        pos2(
            (tv.safe.left() + tv.px(PANEL)).min(tv.safe.right()),
            tv.hint_top(),
        ),
    );
    tv.painter.rect_filled(area, token::RADIUS, DARK.surface);
    let left = area.left() + tv.px(token::GUTTER);
    let width = area.width() - tv.px(2. * token::GUTTER);
    let head = tv.text(
        pos2(left, area.top() + tv.px(token::GUTTER)),
        Align2::LEFT_TOP,
        heading,
        (token::TITLE, true),
        DARK.strong,
        width,
    );
    tv.text(
        pos2(left, head.bottom() + tv.px(8.)),
        Align2::LEFT_TOP,
        subtitle,
        (token::CAPTION, false),
        DARK.warning_text,
        width,
    );
    let shelf = view.shelves.iter().find(|shelf| shelf.key == key)?;
    let start = view.focus.start(key);
    let mut y = list_top(tv);
    let mut clicked = None;
    for item in shelf.items.iter().skip(start).take(shelf.visible.max(1)) {
        let Some(row) = rows.iter().find(|row| row.item == *item) else {
            continue;
        };
        let target = Target {
            shelf: key,
            item: *item,
        };
        let focused = view.focus.target() == Some(target);
        let rect = Rect::from_min_size(pos2(left, y), vec2(width, tv.px(token::TARGET)));
        let drawn = tv.target(
            Id::unique(("living room", Screen::Quick(panel), target)),
            &row.label,
            row.description.as_deref(),
            rect,
            focused,
        );
        tv.painter.rect(
            drawn.rect,
            token::RADIUS,
            if focused { DARK.hover } else { DARK.raised },
            Stroke::new(tv.px(2.), DARK.border),
            StrokeKind::Inside,
        );
        let ink = if row.danger {
            DARK.danger_text
        } else if focused {
            DARK.strong
        } else {
            DARK.text
        };
        let inner = drawn.rect.width() - tv.px(2. * token::GUTTER);
        let label_width = if row.value.is_some() {
            inner * 0.6
        } else {
            inner
        };
        tv.text(
            drawn.rect.left_center() + vec2(tv.px(token::GUTTER), 0.),
            Align2::LEFT_CENTER,
            &row.label,
            (token::BODY, focused),
            ink,
            label_width,
        );
        if let Some(value) = &row.value {
            tv.text(
                drawn.rect.right_center() - vec2(tv.px(token::GUTTER), 0.),
                Align2::RIGHT_CENTER,
                value,
                (token::CAPTION, false),
                DARK.muted,
                inner * 0.38,
            );
        }
        if focused {
            tv.ring(drawn.rect);
        }
        if drawn.clicked {
            clicked = Some(target);
        }
        y += tv.px(token::TARGET + ROW_GAP);
    }
    clicked
}

/// The root: the actions, and the session card beside them.
fn draw_root(
    tv: &mut Tv<'_>,
    view: &View<'_>,
    textures: &mut HashMap<(GameId, SlotNumber), (Option<String>, TextureHandle)>,
) -> Option<Target> {
    let game = view.game;
    if !game.menu.ready {
        // Only the pause is on its way: nothing to choose yet.
        list_panel(
            tv,
            view,
            QuickPanel::Root,
            (view.title, &t!("living-room-quick-pausing")),
            ShelfKey::Menu,
            &[],
        );
        tv.hint_bar(&[(PadControl::East, t!("living-room-hint-resume"))]);
        // The acknowledgement arrives without input.
        tv.ctx()
            .request_repaint_after(std::time::Duration::from_millis(16));
        return None;
    }
    let pending = view.pending();
    let rows: Vec<Row> = QuickAction::ALL
        .into_iter()
        .map(|action| {
            let label = if action == QuickAction::Keypad && game.screen_keyboard {
                t!("a8-console-screen-keyboard")
            } else {
                action.label()
            };
            let mut row = Row::new(ItemKey::Quick(action), label);
            match action {
                QuickAction::SaveState => {
                    row.value = Some(t!("living-room-slot", number = game.slot.get()));
                    row.description = pending
                        .map(|slot| t!("living-room-quick-save-queued", number = slot.get()));
                }
                QuickAction::LoadState => row.value = Some(slot_line(game, game.slot)),
                QuickAction::Display => {
                    row.value = view.model.display.shader.map(str::to_owned);
                }
                QuickAction::QuitGame => row.danger = true,
                _ => {}
            }
            row
        })
        .collect();
    let subtitle = if view.facts.is_empty() {
        t!("living-room-quick-paused-plain")
    } else {
        t!("living-room-quick-paused", facts = view.facts)
    };
    let clicked = list_panel(
        tv,
        view,
        QuickPanel::Root,
        (view.title, &subtitle),
        ShelfKey::Menu,
        &rows,
    );
    session_card(tv, view, textures);
    tv.hint_bar(&[
        (PadControl::DPad, t!("living-room-hint-move")),
        (PadControl::South, t!("living-room-hint-select")),
        (PadControl::East, t!("living-room-hint-resume")),
        (PadControl::Guide, t!("living-room-hint-resume")),
    ]);
    clicked
}

/// The paused session beside the actions: its name, the selected slot's
/// picture and a save waiting for the game to resume.
fn session_card(
    tv: &mut Tv<'_>,
    view: &View<'_>,
    textures: &mut HashMap<(GameId, SlotNumber), (Option<String>, TextureHandle)>,
) {
    let left = tv.safe.left() + tv.px(PANEL + token::GAP * 1.5);
    let right = tv.safe.right() - tv.px(token::GUTTER);
    if right - left < tv.px(STATE_CARD + 2. * token::GUTTER) {
        return;
    }
    let card = Rect::from_min_max(pos2(left, tv.safe.top()), pos2(right, tv.hint_top()));
    tv.painter.rect_filled(card, token::RADIUS, DARK.surface);
    let inner_left = card.left() + tv.px(token::GUTTER);
    let width = card.width() - tv.px(2. * token::GUTTER);
    let label = tv.text(
        pos2(inner_left, card.top() + tv.px(token::GUTTER)),
        Align2::LEFT_TOP,
        &t!("living-room-quick-now-playing"),
        (token::CAPTION, true),
        DARK.muted,
        width,
    );
    let heading = tv.lines(
        pos2(inner_left, label.bottom() + tv.px(8.)),
        Align2::LEFT_TOP,
        view.title,
        (token::TITLE, true),
        DARK.strong,
        (width, 2),
    );
    let facts = tv.text(
        pos2(inner_left, heading.bottom() + tv.px(8.)),
        Align2::LEFT_TOP,
        view.facts,
        (token::CAPTION, false),
        DARK.text,
        width,
    );
    let game = view.game;
    let picture = Rect::from_min_size(
        pos2(inner_left, facts.bottom() + tv.px(token::GAP)),
        vec2(tv.px(STATE_CARD), tv.px(STATE_PICTURE)),
    );
    let room = card.bottom() - tv.px(token::GUTTER + token::CAPTION * 3.);
    if picture.bottom() + tv.px(token::CAPTION * 1.5) < room {
        tv.painter.rect_filled(picture, token::RADIUS, DARK.sunken);
        let ctx = tv.ctx().clone();
        if let Some(slot) = game.slots.get(game.slot.index()).copied().flatten()
            && let Some((texture, size)) = slot_picture(&ctx, textures, (game.id, game.slot), slot)
        {
            let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
            tv.painter
                .image(texture, home::fit_inside(size, picture), uv, Color32::WHITE);
        }
        tv.text(
            pos2(inner_left, picture.bottom() + tv.px(8.)),
            Align2::LEFT_TOP,
            &slot_line(game, game.slot),
            (token::CAPTION, false),
            DARK.text,
            width,
        );
    }
    if let Some(slot) = view.pending() {
        tv.lines(
            pos2(inner_left, card.bottom() - tv.px(token::GUTTER)),
            Align2::LEFT_BOTTOM,
            &t!("living-room-quick-save-queued", number = slot.get()),
            (token::CAPTION, true),
            DARK.warning_text,
            (width, 2),
        );
    }
}

/// The save state carousel: every slot, its thumbnail and save time.
#[allow(clippy::too_many_lines)] // The tiles, their pictures and captions, in one place.
fn draw_states(
    tv: &mut Tv<'_>,
    view: &View<'_>,
    textures: &mut HashMap<(GameId, SlotNumber), (Option<String>, TextureHandle)>,
) -> Option<Target> {
    tv.top_bar(&t!("living-room-section-states"));
    tv.hint_bar(&[
        (PadControl::South, t!("living-room-hint-save")),
        (PadControl::West, t!("living-room-hint-load")),
        (PadControl::East, t!("living-room-hint-back")),
        (PadControl::Guide, t!("living-room-hint-resume")),
    ]);
    let shelf = view
        .shelves
        .iter()
        .find(|shelf| shelf.key == ShelfKey::States)?;
    let game = view.game;
    let left = tv.safe.left() + tv.px(token::GUTTER);
    let top = tv.safe.top() + tv.px(token::TARGET + token::GAP);
    let tile = vec2(tv.px(STATE_CARD), tv.px(STATE_PICTURE));
    let start = view.focus.start(ShelfKey::States);
    let pending = view.pending();
    let ctx = tv.ctx().clone();
    let mut clicked = None;
    for (column, item) in shelf
        .items
        .iter()
        .enumerate()
        .skip(start)
        .take(shelf.visible.max(1))
    {
        let ItemKey::Slot(slot) = *item else {
            continue;
        };
        let x = left + float(column - start) * (tile.x + tv.px(token::GAP));
        let target = Target {
            shelf: ShelfKey::States,
            item: *item,
        };
        let focused = view.focus.target() == Some(target);
        let held = game.slots.get(slot.index()).copied().flatten();
        let slot_name = t!("living-room-slot", number = slot.get());
        let (state, waiting) = if pending == Some(slot) {
            (t!("living-room-quick-save-queued-short"), true)
        } else if let Some(held) = held {
            (
                held.saved
                    .map_or_else(|| t!("living-room-quick-slot-saved"), str::to_owned),
                false,
            )
        } else {
            (t!("living-room-quick-slot-empty"), false)
        };
        let drawn = tv.target(
            Id::unique(("living room", Screen::Quick(QuickPanel::States), target)),
            &slot_name,
            Some(&state),
            Rect::from_min_size(pos2(x, top), tile),
            focused,
        );
        tv.painter
            .rect_filled(drawn.rect, token::RADIUS, DARK.panel);
        if let Some(held) = held
            && let Some((texture, size)) = slot_picture(&ctx, textures, (game.id, slot), held)
        {
            let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
            tv.painter.image(
                texture,
                home::fit_inside(size, drawn.rect),
                uv,
                Color32::WHITE,
            );
        }
        let caption = tv.text(
            pos2(x, drawn.rect.bottom() + tv.px(8.)),
            Align2::LEFT_TOP,
            &slot_name,
            (token::CAPTION, true),
            if focused { DARK.strong } else { DARK.text },
            tile.x,
        );
        tv.lines(
            pos2(x, caption.bottom() + tv.px(4.)),
            Align2::LEFT_TOP,
            &state,
            (token::CAPTION, false),
            if waiting {
                DARK.warning_text
            } else {
                DARK.muted
            },
            (tile.x, 2),
        );
        if focused {
            tv.ring(drawn.rect);
        }
        if drawn.clicked {
            clicked = Some(target);
        }
    }
    clicked
}

/// The players: each one's controller, a button that gives them the
/// controller that presses it, and a button that swaps with the next
/// player.
#[allow(clippy::too_many_lines)] // Each card, top to bottom.
fn draw_controllers(tv: &mut Tv<'_>, view: &View<'_>) -> Option<Target> {
    tv.top_bar(&t!("living-room-quick-controllers"));
    tv.hint_bar(&[
        (PadControl::South, t!("living-room-hint-select")),
        (PadControl::East, t!("living-room-hint-back")),
        (PadControl::Guide, t!("living-room-hint-resume")),
    ]);
    let players = view.model.players;
    let left = tv.safe.left() + tv.px(token::GUTTER);
    let right = tv.safe.right() - tv.px(token::GUTTER);
    let top = tv.safe.top() + tv.px(token::TARGET + token::GAP);
    if players.is_empty() {
        tv.lines(
            pos2(left, top),
            Align2::LEFT_TOP,
            &t!("living-room-quick-controllers-none"),
            (token::BODY, false),
            DARK.text,
            (right - left, 3),
        );
        return None;
    }
    let gap = tv.px(token::GAP);
    let count = players.len();
    let width = ((right - left - gap * float(count - 1)) / float(count)).min(tv.px(PLAYER_CARD));
    let bottom = tv.hint_top();
    let button_height = tv.px(token::TARGET);
    let mut clicked = None;
    for (index, card) in players.iter().enumerate() {
        let x = left + float(index) * (width + gap);
        let rect = Rect::from_min_max(pos2(x, top), pos2(x + width, bottom));
        tv.painter.rect(
            rect,
            token::RADIUS,
            DARK.surface,
            Stroke::new(
                tv.px(2.),
                if card.connected() {
                    DARK.border
                } else {
                    DARK.border_subtle
                },
            ),
            StrokeKind::Inside,
        );
        let inner_left = x + tv.px(token::GUTTER);
        let inner = width - tv.px(2. * token::GUTTER);
        let player_name = card.title();
        let heading = tv.text(
            pos2(inner_left, top + tv.px(token::GUTTER)),
            Align2::LEFT_TOP,
            &player_name,
            (token::TITLE, true),
            DARK.strong,
            inner,
        );
        let line = tv.lines(
            pos2(inner_left, heading.bottom() + tv.px(12.)),
            Align2::LEFT_TOP,
            &card.controller(),
            (token::BODY, false),
            DARK.text,
            (inner, 2),
        );
        tv.text(
            pos2(inner_left, line.bottom() + tv.px(8.)),
            Align2::LEFT_TOP,
            &glyph_family(card.glyphs()),
            (token::CAPTION, false),
            DARK.muted,
            inner,
        );
        let swap = other_player(players, card.port);
        let mut buttons = vec![(ShelfKey::Assign, t!("living-room-quick-use-controller"))];
        if let Some(other) = swap {
            buttons.push((
                ShelfKey::Swap,
                t!("living-room-quick-swap", player = player_title(other)),
            ));
        }
        let mut y = rect.bottom() - tv.px(token::GUTTER) - button_height;
        for (key, words) in buttons.into_iter().rev() {
            let target = Target {
                shelf: key,
                item: ItemKey::Player(card.port),
            };
            if !view
                .shelves
                .iter()
                .any(|shelf| shelf.key == key && shelf.items.contains(&target.item))
            {
                continue;
            }
            let focused = view.focus.target() == Some(target);
            let drawn = tv.target(
                Id::unique((
                    "living room",
                    Screen::Quick(QuickPanel::Controllers),
                    target,
                )),
                &words,
                Some(&player_name),
                Rect::from_min_size(pos2(inner_left, y), vec2(inner, button_height)),
                focused,
            );
            tv.painter.rect(
                drawn.rect,
                token::RADIUS,
                if focused { DARK.hover } else { DARK.raised },
                Stroke::new(tv.px(2.), DARK.border),
                StrokeKind::Inside,
            );
            tv.text(
                drawn.rect.center(),
                Align2::CENTER_CENTER,
                &words,
                (token::BODY, true),
                if focused { DARK.strong } else { DARK.text },
                drawn.rect.width() - tv.px(token::GUTTER),
            );
            if focused {
                tv.ring(drawn.rect);
            }
            if drawn.clicked {
                clicked = Some(target);
            }
            y -= button_height + tv.px(16.);
        }
    }
    clicked
}

/// Live display options.
fn draw_display(tv: &mut Tv<'_>, view: &View<'_>) -> Option<Target> {
    let display = view.model.display;
    let on_off = |on: bool| {
        if on {
            t!("living-room-quick-value-on")
        } else {
            t!("living-room-quick-value-off")
        }
    };
    let mut scaling = Row::new(
        ItemKey::Display(DisplayOption::IntegerScaling),
        t!("living-room-quick-integer-scaling"),
    );
    scaling.value = Some(on_off(display.integer_scaling));
    let mut rows = vec![scaling];
    if let Some(preset) = display.shader {
        let mut shader = Row::new(
            ItemKey::Display(DisplayOption::Shader),
            t!("living-room-quick-shader"),
        );
        shader.value = Some(preset.to_owned());
        rows.push(shader);
    }
    let mut subtitle = view.title;
    if let Some(mode) = display.auto_hdr {
        let edit = HdrEdit::Mode(mode);
        let item = ItemKey::Display(DisplayOption::AutoHdr);
        let mut row = Row::new(item, edit.label());
        if view.focus.target().map(|target| target.item) == Some(item) {
            subtitle = display.hdr_note.unwrap_or(view.title);
        }
        let value = edit.value();
        row.description = Some(
            display
                .hdr_note
                .map_or_else(|| value.clone(), |note| format!("{value}. {note}")),
        );
        row.value = Some(value);
        rows.push(row);
    }
    let clicked = list_panel(
        tv,
        view,
        QuickPanel::Display,
        (&t!("living-room-quick-display"), subtitle),
        ShelfKey::Options,
        &rows,
    );
    tv.hint_bar(&[
        (PadControl::DPad, t!("living-room-hint-change")),
        (PadControl::South, t!("living-room-hint-change")),
        (PadControl::East, t!("living-room-hint-back")),
    ]);
    clicked
}

/// "Quit the game?", answered on Keep playing.
fn draw_quit(tv: &mut Tv<'_>, view: &View<'_>) -> Option<Target> {
    let mut quit = Row::new(ItemKey::Choice(0), QuickAction::QuitGame.label());
    quit.danger = true;
    let keep = Row::new(ItemKey::Choice(1), t!("living-room-quick-keep-playing"));
    let clicked = list_panel(
        tv,
        view,
        QuickPanel::Quit,
        (
            &t!("living-room-quick-quit-title", title = view.title),
            &t!("living-room-quick-quit-message"),
        ),
        ShelfKey::Choices,
        &[quit, keep],
    );
    tv.hint_bar(&[
        (PadControl::South, t!("living-room-hint-select")),
        (PadControl::East, t!("living-room-hint-back")),
    ]);
    clicked
}

#[cfg(test)]
mod tests {
    use super::{QuickAction, other_player};
    use crate::settings::PlayerCard;

    #[test]
    fn actions_keep_their_order_and_indices() {
        for (position, action) in QuickAction::ALL.into_iter().enumerate() {
            assert_eq!(action.index(), position, "{action:?}");
        }
        assert_eq!(QuickAction::ALL[0], QuickAction::Resume);
        assert_eq!(QuickAction::ALL[12], QuickAction::QuitGame);
    }

    #[test]
    fn a_swap_trades_with_the_next_player_and_wraps() {
        let cards: Vec<PlayerCard> = (0..3)
            .map(|port| PlayerCard {
                port,
                ..PlayerCard::default()
            })
            .collect();
        assert_eq!(other_player(&cards, 0), Some(1));
        assert_eq!(other_player(&cards, 2), Some(0));
        assert_eq!(other_player(&cards[..1], 0), None);
        assert_eq!(other_player(&cards, 7), None);
    }
}
