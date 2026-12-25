// SPDX-License-Identifier: MPL-2.0
//! The compare view: two games side by side, with each one's playback
//! controls in a column between the pictures (issue #291). Porters run two
//! ports of a game on different systems and step them through the same
//! moments to see what one of them is missing.
//!
//! The host owns both sessions. Screen 1 is the ordinary running game;
//! screen 2 is a companion session. The host gives this view a
//! [`CompareModel`] before each pass ([`Shell::set_compare`]) and receives
//! [`CompareCommand`]s, plus which screen's Rewind is held
//! ([`ShellOutput::compare_rewind`]).
//!
//! With **Lock time** on, the host runs both games on one timeline
//! (ADR-0040 §2.11). The screens then pause, rewind and save together, so
//! those buttons stand once. Each screen gains two of its own: one makes it
//! wait while the other plays, and one runs a single frame of it. That is
//! how a player lines two games up (§2.9.1). A bar under the pictures holds
//! the slider between the sound of the two screens.
use std::time::Duration;

use egui::{
    Align2, Color32, CursorIcon, PointerButton, Pos2, Rect, Role, Sense, Shape, Stroke, Ui,
    UiBuilder, WidgetInfo, accesskit::Toggled, pos2, vec2,
};

use top_i18n::t;

use super::{
    Audience, GameVideo, Hotkey, Shell, ShellCommand, ShellModel, ShellOutput, draw_game,
    physical_rect,
    status::{self, Chip},
};
use crate::design::{self, DARK, ToolButton, size, space};

/// One of the two pictures of the compare view.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum Screen {
    /// The ordinary running game, on the left.
    #[default]
    One,
    /// The companion session, on the right.
    Two,
}

impl Screen {
    pub const BOTH: [Self; 2] = [Self::One, Self::Two];

    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::One => 0,
            Self::Two => 1,
        }
    }

    #[must_use]
    pub const fn number(self) -> char {
        match self {
            Self::One => '1',
            Self::Two => '2',
        }
    }
}

/// What the view shows of one screen's session.
#[derive(Clone, Debug, Default)]
#[allow(clippy::struct_excessive_bools)] // Independent readings of the session's status.
pub struct CompareSide {
    pub title: String,
    /// The system's display name, such as "Mega Drive".
    pub system: String,
    pub paused: bool,
    pub rewinding: bool,
    /// The session keeps rewind history.
    pub can_rewind: bool,
    /// A slot can be saved at this cut (`top_runtime::Status::slot_ready`).
    pub slot_ready: bool,
    pub video: Option<GameVideo>,
    /// Time is locked and this screen waits while the other one plays.
    pub waiting: bool,
    /// Where this screen stands on the shared timeline, while time is locked.
    pub clock: Option<Duration>,
}

/// What the status bar under one of the two pictures reads. Both bars go
/// through the same chips as the bar of a machine that runs alone.
#[derive(Clone, Copy, Debug, Default)]
pub struct SideStatus<'a> {
    pub paused: bool,
    pub debug_modified: bool,
    pub status: super::ShellStatus<'a>,
}

/// Who plays on which screen.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Controllers {
    /// Every controller belongs to the active screen.
    #[default]
    Active,
    /// Every controller drives both screens.
    Both,
    /// Player 1 has screen 1 and player 2 has screen 2. Only while time is
    /// locked.
    Each,
}

/// What both screens share while time is locked.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Independent readings of the shared timeline.
pub struct LockedTime {
    pub paused: bool,
    /// Both games are still on their way to where they were when time was
    /// locked. Nothing may move, save or load them yet.
    pub rejoining: bool,
    pub rewinding: bool,
    /// There is history to go back to.
    pub can_rewind: bool,
    /// The selected slot holds a save of these two games together.
    pub slot_saved: bool,
    /// The sound slider: -100 is screen 1 alone, 0 is each screen in its own
    /// speaker, 100 is screen 2 alone.
    pub balance: i8,
    /// Whether a change of one game's clock goes to both. `None` unless both
    /// games have a clock that shows a date.
    pub same_clock: Option<bool>,
}

/// The host's compare state for one pass.
#[derive(Clone, Debug, Default)]
pub struct CompareModel {
    pub sides: [CompareSide; 2],
    /// The screen that takes the controllers (without sync), the audio and
    /// the playback hotkeys.
    pub active: Screen,
    pub controllers: Controllers,
    /// Set while both games run on one timeline.
    pub locked: Option<LockedTime>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompareCommand {
    /// Give a screen the controllers, the audio and the hotkeys.
    Activate(Screen),
    /// Load the shell's selected slot of that screen's game.
    LoadState(Screen),
    /// Save that screen's game to the shell's selected slot.
    SaveState(Screen),
    /// Go back one field. Holding the button rewinds continuously instead
    /// ([`ShellOutput::compare_rewind`]).
    RewindField(Screen),
    /// Pause a running screen, then run one field.
    StepAhead(Screen),
    TogglePause(Screen),
    Controllers(Controllers),
    /// Put both games on one timeline, or let each run on its own again.
    LockTime(bool),
    /// Make this screen wait, or let it play again. Only while time is locked,
    /// like every command below up to [`Self::Balance`].
    Wait(Screen, bool),
    /// Run one frame of this screen while the other stands still.
    AdvanceOnly(Screen),
    TogglePauseBoth,
    RewindBoth,
    LoadBoth,
    SaveBoth,
    /// Set both games' clocks to the time of the host and make every later
    /// change of one go to both, or end that.
    SameClock(bool),
    /// Move the sound slider. See [`LockedTime::balance`].
    Balance(i8),
    /// Choose another game for screen 2.
    ChangeGame,
    /// Close screen 2 and return to the ordinary view.
    Leave,
}

/// The middle column's width: a compact tool button and its margins.
const COLUMN: f32 = size::TOOL_COMPACT + 2. * space::SM;

#[derive(Clone, Copy)]
enum Icon {
    Glyph(char),
    Number(char),
    Rewind,
    Step,
    Sync,
    /// Two rails with one bar across: one time for both screens.
    Lock,
    /// Two separate players.
    Each,
    /// An hourglass.
    Wait,
    /// A clock face with two hands.
    Clock,
    Leave,
}

/// A clock face with two hands.
fn paint_clock(painter: &egui::Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.6, color);
    painter.circle_stroke(center, 7., stroke);
    painter.line_segment([center, center + vec2(0., -4.5)], stroke);
    painter.line_segment([center, center + vec2(3.2, 1.8)], stroke);
}

impl Icon {
    fn paint(self, ui: &Ui, center: Pos2, color: Color32) {
        let painter = ui.painter();
        match self {
            Self::Glyph(glyph) => {
                let galley =
                    painter.layout_no_wrap(glyph.to_string(), crate::icon_font(20.), color);
                let origin = center - galley.mesh_bounds.center().to_vec2();
                painter.galley(origin, galley, color);
            }
            Self::Number(number) => {
                crate::i18n::paint_text(
                    painter,
                    center,
                    Align2::CENTER_CENTER,
                    number,
                    design::text::semibold(18.),
                    color,
                );
            }
            Self::Rewind => {
                for offset in [-4., 4.] {
                    let c = center + vec2(offset, 0.);
                    painter.add(Shape::convex_polygon(
                        vec![c + vec2(4., -5.5), c + vec2(-4., 0.), c + vec2(4., 5.5)],
                        color,
                        Stroke::NONE,
                    ));
                }
            }
            Self::Step => {
                // Play one field: a triangle against a bar.
                let c = center + vec2(-2., 0.);
                painter.add(Shape::convex_polygon(
                    vec![c + vec2(-4.5, -6.), c + vec2(4.5, 0.), c + vec2(-4.5, 6.)],
                    color,
                    Stroke::NONE,
                ));
                painter.rect_filled(
                    Rect::from_center_size(center + vec2(5., 0.), vec2(2.2, 12.)),
                    0.,
                    color,
                );
            }
            Self::Sync => {
                // Two arrows, one each way: the same input to both screens.
                let stroke = Stroke::new(1.8, color);
                for (y, direction) in [(-3.5, 1.), (3.5, -1.)] {
                    let from = center + vec2(-6. * direction, y);
                    let to = center + vec2(6. * direction, y);
                    painter.line_segment([from, to], stroke);
                    painter.line_segment([to, to + vec2(-3. * direction, -3.)], stroke);
                    painter.line_segment([to, to + vec2(-3. * direction, 3.)], stroke);
                }
            }
            Self::Lock => {
                let stroke = Stroke::new(1.8, color);
                for y in [-5., 5.] {
                    painter.line_segment([center + vec2(-7., y), center + vec2(7., y)], stroke);
                }
                painter.line_segment([center + vec2(0., -7.5), center + vec2(0., 7.5)], stroke);
            }
            Self::Each => {
                for (x, number) in [(-5., '1'), (5., '2')] {
                    crate::i18n::paint_text(
                        painter,
                        center + vec2(x, 0.),
                        Align2::CENTER_CENTER,
                        number,
                        design::text::semibold(12.),
                        color,
                    );
                }
                painter.line_segment(
                    [center + vec2(0., -6.), center + vec2(0., 6.)],
                    Stroke::new(1.2, color),
                );
            }
            Self::Wait => {
                for side in [-1., 1.] {
                    painter.add(Shape::convex_polygon(
                        vec![
                            center + vec2(-5., 7. * side),
                            center + vec2(5., 7. * side),
                            center,
                        ],
                        color,
                        Stroke::NONE,
                    ));
                }
            }
            Self::Clock => paint_clock(painter, center, color),
            Self::Leave => {
                let stroke = Stroke::new(1.8, color);
                for (a, b) in [
                    (vec2(-5., -5.), vec2(5., 5.)),
                    (vec2(5., -5.), vec2(-5., 5.)),
                ] {
                    painter.line_segment([center + a, center + b], stroke);
                }
            }
        }
    }
}

/// One button of the middle column.
struct Tool {
    /// Spoken and hover name, such as "Screen 2: Save state to slot 3".
    name: String,
    icon: Icon,
    enabled: bool,
    selected: Option<bool>,
    command: CompareCommand,
    /// The Rewind buttons: hold to rewind, Enter for one field.
    hold: Option<Screen>,
    hint: Option<String>,
}

impl Tool {
    const fn new(name: String, icon: Icon, command: CompareCommand) -> Self {
        Self {
            name,
            icon,
            enabled: true,
            selected: None,
            command,
            hold: None,
            hint: None,
        }
    }

    const fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    const fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    /// Why the button is disabled, when it is.
    fn hint(mut self, hint: Option<String>) -> Self {
        self.hint = hint;
        self
    }
}

impl Shell {
    /// The compare state for the next pass, or none for the ordinary view.
    pub fn set_compare(&mut self, compare: Option<CompareModel>) {
        self.compare = compare;
    }

    #[must_use]
    pub const fn compare(&self) -> Option<&CompareModel> {
        self.compare.as_ref()
    }

    /// The slot Load and Save state use, in the toolbar and the compare
    /// column alike.
    #[must_use]
    pub const fn selected_slot(&self) -> super::SlotNumber {
        self.slot
    }

    /// What a compare hotkey does now. Nothing while time is not locked.
    pub(super) fn compare_hotkey(&self, action: Hotkey) -> Option<CompareCommand> {
        let model = self.compare.as_ref()?;
        let locked = model.locked.filter(|locked| !locked.rejoining)?;
        let wait =
            |screen: Screen| CompareCommand::Wait(screen, !model.sides[screen.index()].waiting);
        let advance = |screen| {
            (locked.paused && !locked.rewinding).then_some(CompareCommand::AdvanceOnly(screen))
        };
        match action {
            Hotkey::CompareHoldOne => Some(wait(Screen::One)),
            Hotkey::CompareHoldTwo => Some(wait(Screen::Two)),
            Hotkey::CompareAdvanceOne => advance(Screen::One),
            Hotkey::CompareAdvanceTwo => advance(Screen::Two),
            _ => None,
        }
    }

    /// Lay out both pictures in `area`, with the middle column when
    /// `controls` is set. Sets the output's picture rectangles. The column
    /// offers rewind and frame stepping only to the Developer audience.
    /// `bars` are the chips of the status bars under the pictures. Both
    /// pictures keep one size, so a bar without chips still takes its room
    /// while the other one has any.
    pub(super) fn compare_view(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        shell: &ShellModel<'_>,
        controls: bool,
        bars: Option<[Vec<Chip>; 2]>,
        output: &mut ShellOutput,
    ) {
        let Some(model) = self.compare.clone() else {
            return;
        };
        let integer = shell.integer_scaling;
        let mut area = area;
        if let Some(locked) = model.locked.filter(|_| controls) {
            let top = (area.bottom() - BALANCE_BAR).max(area.top());
            let bar = Rect::from_min_max(pos2(area.left(), top), area.max);
            area.max.y = top;
            balance_bar(ui, bar, locked.balance, output);
        }
        let column = if controls { COLUMN } else { space::XS };
        let half = ((area.width() - column) / 2.).max(0.);
        let middle =
            Rect::from_x_y_ranges(area.left() + half..=area.right() - half, area.y_range());
        if let Some(bars) = bars.filter(|bars| bars.iter().any(|chips| !chips.is_empty())) {
            let height = status::row_height(design::bar(ui).inner_margin);
            let top = (area.bottom() - height).max(area.top());
            let panes = [area.left(), area.right() - half];
            for ((screen, chips), x) in Screen::BOTH.into_iter().zip(bars).zip(panes) {
                let bar = Rect::from_min_max(pos2(x, top), pos2(x + half, area.bottom()));
                status_bar(ui, screen, model.active == screen, bar, chips, output);
            }
            area.max.y = top;
        }
        let left = Rect::from_min_size(area.min, vec2(half, area.height()));
        let right = Rect::from_min_size(pos2(area.right() - half, area.top()), left.size());
        // The host draws both pictures under the UI on a cleared black
        // frame: paint nothing over them (draw_game leaves a picture bare).
        for (screen, rect) in [(Screen::One, left), (Screen::Two, right)] {
            let dst = compare_side(ui, &model, screen, rect, integer, controls, output);
            match screen {
                Screen::One => output.video_rect = dst,
                Screen::Two => output.compare_rect = dst,
            }
        }
        output.game_rect = Some(physical_rect(ui, left));
        if controls {
            let mut column = ui.new_child(
                UiBuilder::new()
                    .max_rect(middle)
                    .layout(egui::Layout::top_down(egui::Align::Center))
                    .id_salt("compare controls"),
            );
            column.painter().rect_filled(middle, 0., DARK.panel);
            self.compare_column(&mut column, &model, shell.audience, output);
        }
    }

    /// The middle column's commands. Rewinding one field and stepping a
    /// frame are Developer commands (plan §3): the Player view lists neither.
    fn compare_tools(&self, model: &CompareModel, audience: Audience) -> Vec<Tool> {
        use CompareCommand as C;
        if let Some(locked) = model.locked {
            return self.locked_tools(model, locked, audience);
        }
        let slot = self.slot.get();
        let mut tools = Vec::new();
        for screen in Screen::BOTH {
            let side = &model.sides[screen.index()];
            let n = screen.number();
            // The screen's number as the messages take it: 1 or 2.
            let number = screen.index() + 1;
            let active = model.active == screen;
            let name = if active {
                t!("shell-compare-activate-active", screen = number)
            } else {
                t!("shell-compare-activate", screen = number)
            };
            tools.push(Tool::new(name, Icon::Number(n), C::Activate(screen)).selected(active));
            tools.push(Tool::new(
                t!("shell-compare-load", screen = number, slot = slot),
                Icon::Glyph('\u{f1bc}'),
                C::LoadState(screen),
            ));
            tools.push(
                Tool::new(
                    t!("shell-compare-save", screen = number, slot = slot),
                    Icon::Glyph('\u{f1c6}'),
                    C::SaveState(screen),
                )
                .enabled(side.slot_ready)
                .hint(side.video.is_some().then(|| t!("shell-save-needs-picture"))),
            );
            if audience.is_developer() {
                let mut rewind = Tool::new(
                    t!("shell-compare-rewind", screen = number),
                    Icon::Rewind,
                    C::RewindField(screen),
                )
                .enabled(side.can_rewind || side.rewinding)
                .selected(side.rewinding)
                .hint(Some(t!("shell-compare-no-rewind")));
                rewind.hold = Some(screen);
                tools.push(rewind);
                tools.push(Tool::new(
                    t!("shell-compare-step", screen = number),
                    Icon::Step,
                    C::StepAhead(screen),
                ));
            }
            let (pause, glyph) = if side.paused {
                (t!("shell-compare-resume", screen = number), '\u{f4f5}')
            } else {
                (t!("shell-compare-pause", screen = number), '\u{f4c4}')
            };
            tools.push(Tool::new(pause, Icon::Glyph(glyph), C::TogglePause(screen)));
            if screen == Screen::One {
                tools.push(lock_tool(false));
                tools.push(sync_tool(model.controllers));
            }
        }
        tools.extend(view_tools());
        tools
    }

    /// The column while time is locked: what belongs to one screen, then what
    /// the screens do together. A screen may wait, and advance alone, for
    /// every audience: without them two games cannot be lined up.
    fn locked_tools(
        &self,
        model: &CompareModel,
        locked: LockedTime,
        audience: Audience,
    ) -> Vec<Tool> {
        use CompareCommand as C;
        let slot = self.slot.get();
        let mut tools = Vec::new();
        for screen in Screen::BOTH {
            let waiting = model.sides[screen.index()].waiting;
            let number = screen.index() + 1;
            let active = model.active == screen;
            let name = if active {
                t!("shell-compare-takes-pads", screen = number)
            } else {
                t!("shell-compare-give-pads", screen = number)
            };
            tools.push(
                Tool::new(name, Icon::Number(screen.number()), C::Activate(screen))
                    .selected(active),
            );
            let name = if waiting {
                t!("shell-compare-release", screen = number)
            } else {
                t!("shell-compare-hold", screen = number)
            };
            tools.push(Tool::new(name, Icon::Wait, C::Wait(screen, !waiting)).selected(waiting));
            tools.push(
                Tool::new(
                    t!("shell-compare-advance", screen = number),
                    Icon::Step,
                    C::AdvanceOnly(screen),
                )
                .enabled(locked.paused && !locked.rewinding)
                .hint(Some(t!("shell-compare-needs-pause"))),
            );
            if screen == Screen::One {
                tools.push(lock_tool(true));
                tools.push(sync_tool(model.controllers));
                let each = model.controllers == Controllers::Each;
                let (name, next) = if each {
                    (t!("shell-compare-each-on"), Controllers::Active)
                } else {
                    (t!("shell-compare-each-off"), Controllers::Each)
                };
                tools.push(Tool::new(name, Icon::Each, C::Controllers(next)).selected(each));
            }
        }
        if let Some(same) = locked.same_clock {
            tools.push(same_clock_tool(model, same));
        }
        let (pause, glyph) = if locked.paused {
            (t!("shell-compare-both-resume"), '\u{f4f5}')
        } else {
            (t!("shell-compare-both-pause"), '\u{f4c4}')
        };
        tools.push(Tool::new(pause, Icon::Glyph(glyph), C::TogglePauseBoth));
        if audience.is_developer() {
            let mut rewind =
                Tool::new(t!("shell-compare-both-rewind"), Icon::Rewind, C::RewindBoth)
                    .enabled(locked.can_rewind || locked.rewinding)
                    .selected(locked.rewinding)
                    .hint(Some(t!("shell-compare-no-rewind")));
            rewind.hold = Some(model.active);
            tools.push(rewind);
        }
        tools.push(
            Tool::new(
                t!("shell-compare-both-load", slot = slot),
                Icon::Glyph('\u{f1bc}'),
                C::LoadBoth,
            )
            .enabled(locked.slot_saved)
            .hint(Some(t!("shell-compare-slot-empty"))),
        );
        tools.push(Tool::new(
            t!("shell-compare-both-save", slot = slot),
            Icon::Glyph('\u{f1c6}'),
            C::SaveBoth,
        ));
        if locked.rejoining {
            for tool in &mut tools {
                if matches!(
                    tool.command,
                    C::Wait(..)
                        | C::AdvanceOnly(_)
                        | C::TogglePauseBoth
                        | C::RewindBoth
                        | C::LoadBoth
                        | C::SaveBoth
                        | C::SameClock(_)
                ) {
                    tool.enabled = false;
                    tool.hint = Some(t!("shell-compare-rejoining"));
                }
            }
        }
        tools.extend(view_tools());
        tools
    }

    fn compare_column(
        &self,
        ui: &mut Ui,
        model: &CompareModel,
        audience: Audience,
        output: &mut ShellOutput,
    ) {
        let tools = self.compare_tools(model, audience);
        egui::ScrollArea::vertical()
            .id_salt("compare controls scroll")
            .show(ui, |ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(Role::Toolbar);
                    node.set_label(t!("shell-compare-region"));
                });
                ui.spacing_mut().item_spacing = vec2(space::XXS, space::XXS);
                ui.add_space(space::SM);
                for tool in tools {
                    // Groups: screen 1, sync, screen 2, then the view's own.
                    if matches!(
                        tool.command,
                        CompareCommand::LockTime(_)
                            | CompareCommand::Activate(Screen::Two)
                            | CompareCommand::TogglePauseBoth
                            | CompareCommand::ChangeGame
                    ) {
                        divider(ui);
                    }
                    let response =
                        ui.add_enabled(tool.enabled, |ui: &mut Ui| compare_button(ui, &tool));
                    let response = match &tool.hint {
                        Some(hint) if !tool.enabled => {
                            ui.ctx().accesskit_node_builder(response.id, |node| {
                                node.set_description(hint.as_str());
                            });
                            response.on_disabled_hover_text(hint.as_str())
                        }
                        _ => response
                            .on_hover_text(&tool.name)
                            .on_disabled_hover_text(&tool.name),
                    };
                    if response.clicked_by(PointerButton::Primary) {
                        response.surrender_focus();
                    }
                    if let Some(screen) = tool.hold
                        && response.is_pointer_button_down_on()
                        && ui.input(|input| input.focused && input.pointer.primary_down())
                    {
                        output.compare_rewind = Some(screen);
                    }
                    if response.clicked()
                        && (tool.hold.is_none() || !response.clicked_by(PointerButton::Primary))
                    {
                        output.commands.push(ShellCommand::Compare(tool.command));
                    }
                }
                ui.add_space(space::SM);
            });
    }
}

/// Both games on one timeline, or each on its own.
fn lock_tool(locked: bool) -> Tool {
    let name = if locked {
        t!("shell-compare-lock-on")
    } else {
        t!("shell-compare-lock-off")
    };
    Tool::new(name, Icon::Lock, CompareCommand::LockTime(!locked)).selected(locked)
}

fn sync_tool(controllers: Controllers) -> Tool {
    let both = controllers == Controllers::Both;
    let (name, next) = if both {
        (t!("shell-compare-sync-on"), Controllers::Active)
    } else {
        (t!("shell-compare-sync-off"), Controllers::Both)
    };
    Tool::new(name, Icon::Sync, CompareCommand::Controllers(next)).selected(both)
}

/// One date for both games, and one change for both. It needs both to run.
fn same_clock_tool(model: &CompareModel, same: bool) -> Tool {
    let name = if same {
        t!("shell-compare-clock-on")
    } else {
        t!("shell-compare-clock-off")
    };
    let waits = model.sides.iter().any(|side| side.waiting);
    Tool::new(name, Icon::Clock, CompareCommand::SameClock(!same))
        .selected(same)
        .enabled(same || !waits)
        .hint(Some(t!("shell-compare-clock-waits")))
}

/// The commands of the view itself, last in the column.
fn view_tools() -> [Tool; 2] {
    [
        Tool::new(
            t!("shell-compare-change-game"),
            Icon::Glyph('\u{f3d8}'),
            CompareCommand::ChangeGame,
        ),
        Tool::new(
            t!("shell-compare-leave"),
            Icon::Leave,
            CompareCommand::Leave,
        ),
    ]
}

/// The height of the bar with the sound slider.
const BALANCE_BAR: f32 = size::TOOL_COMPACT + 2. * space::XS;
/// The slider catches on the middle within this many percent.
const BALANCE_CATCH: i8 = 6;

/// The bar under both pictures: the slider between their sounds.
fn balance_bar(ui: &mut Ui, bar: Rect, balance: i8, output: &mut ShellOutput) {
    ui.painter().rect_filled(bar, 0., DARK.panel);
    // Centred under the pictures, as wide as its parts were last pass.
    let id = ui.make_persistent_id("compare balance width");
    let width = ui
        .data(|data| data.get_temp::<f32>(id))
        .unwrap_or(bar.width())
        .min(bar.width());
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_center_size(
                bar.center(),
                vec2(width, bar.height()),
            ))
            .layout(egui::Layout::left_to_right(egui::Align::Center))
            .id_salt("compare balance"),
    );
    child.set_clip_rect(bar.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing.x = space::SM;
    let quiet = |text: String| {
        egui::RichText::new(text)
            .font(design::text::regular(design::text::SM))
            .color(DARK.muted)
    };
    let name = t!("shell-compare-balance");
    child.label(quiet(t!("shell-compare-balance-one")));
    let mut value = balance;
    let slider = egui::Slider::new(&mut value, -100..=100)
        .show_value(false)
        .trailing_fill(false);
    let response = design::slider(&mut child, slider);
    child.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(name.as_str());
    });
    if response.on_hover_text(&name).changed() {
        if value.abs() < BALANCE_CATCH && value.abs() < balance.abs() {
            value = 0;
        }
        output
            .commands
            .push(ShellCommand::Compare(CompareCommand::Balance(value)));
    }
    child.label(quiet(t!("shell-compare-balance-two")));
    let split = egui::Button::new(quiet(t!("shell-compare-balance-split")));
    if child.add_enabled(balance != 0, split).clicked() {
        output
            .commands
            .push(ShellCommand::Compare(CompareCommand::Balance(0)));
    }
    let used = child.min_rect().width();
    if (used - width).abs() > 0.5 {
        ui.data_mut(|data| data.insert_temp(id, used));
        ui.ctx().request_repaint();
    }
}

/// The status bar under one picture.
fn status_bar(
    ui: &mut Ui,
    screen: Screen,
    active: bool,
    bar: Rect,
    chips: Vec<Chip>,
    output: &mut ShellOutput,
) {
    ui.painter().rect_filled(bar, 0., DARK.panel);
    if active {
        mark_active(ui, bar);
    } else {
        // Under the chips, which keep their own clicks.
        activate_on_click(ui, bar, ("compare activate status", screen), screen, output);
    }
    let inner = bar - design::bar(ui).inner_margin;
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .id_salt(("compare status", screen.index())),
    );
    child.set_clip_rect(bar.intersect(ui.clip_rect()));
    child
        .ctx()
        .accesskit_node_builder(child.unique_id(), |node| {
            node.set_role(Role::Group);
            node.set_label(t!("shell-compare-status", screen = screen.index() + 1));
        });
    let row = status::row(&child, chips, inner.width());
    output.commands.extend(status::show(&mut child, vec![row]));
}

/// The line under the caption and the status bar of the active screen.
fn mark_active(ui: &Ui, bar: Rect) {
    ui.painter().rect_filled(
        Rect::from_min_size(pos2(bar.left(), bar.bottom() - 2.), vec2(bar.width(), 2.)),
        0.,
        DARK.accent,
    );
}

/// Clicking the other screen gives it the controllers and audio. Not a tab
/// stop: the column's labeled 1 and 2 buttons are the keyboard path.
fn activate_on_click(
    ui: &Ui,
    rect: Rect,
    salt: impl std::hash::Hash + std::fmt::Debug,
    screen: Screen,
    output: &mut ShellOutput,
) {
    let response = ui.interact(rect, ui.make_persistent_id(salt), Sense::CLICK);
    if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        output
            .commands
            .push(ShellCommand::Compare(CompareCommand::Activate(screen)));
    }
}

/// Minutes, seconds and thousandths.
fn clock_text(at: Duration) -> String {
    let seconds = at.as_secs();
    format!(
        "{}:{:02}.{:03}",
        seconds / 60,
        seconds % 60,
        at.subsec_millis()
    )
}

#[allow(clippy::too_many_arguments)] // One side's picture, caption and activation.
fn compare_side(
    ui: &mut Ui,
    model: &CompareModel,
    screen: Screen,
    rect: Rect,
    integer: bool,
    caption: bool,
    output: &mut ShellOutput,
) -> Option<top_gfx::Rect> {
    let side = &model.sides[screen.index()];
    let active = model.active == screen;
    let mut picture = rect;
    if caption {
        let font = design::text::regular(design::text::SM);
        let height = font.size + 2. * space::SM;
        let bar = Rect::from_min_size(rect.min, vec2(rect.width(), height));
        picture.min.y = bar.bottom().min(rect.bottom());
        ui.painter().rect_filled(bar, 0., DARK.panel);
        if active {
            mark_active(ui, bar);
        }
        // What the shared timeline says of this screen stands at the right.
        let mut room = bar;
        if let Some(at) = side.clock {
            let color = if side.waiting {
                DARK.accent
            } else {
                DARK.muted
            };
            let painter = ui.painter().with_clip_rect(bar);
            let paint = |right: f32, text: String| {
                let at = pos2(right, bar.center().y);
                let font = font.clone();
                crate::i18n::paint_text(&painter, at, Align2::RIGHT_CENTER, text, font, color)
                    .left()
            };
            let right = bar.right() - space::MD;
            let left = if side.waiting {
                let clock = paint(right, format!(" · {}", clock_text(at)));
                paint(clock, t!("shell-compare-waiting"))
            } else {
                paint(right, clock_text(at))
            };
            room.max.x = (left - space::MD).max(bar.left());
        }
        let label = format!("{} · {} — {}", screen.number(), side.system, side.title);
        // One line: a long title runs off under the clip, never wraps.
        let galley =
            ui.painter()
                .layout_no_wrap(label, font, if active { DARK.strong } else { DARK.muted });
        ui.painter().with_clip_rect(room).galley(
            pos2(
                bar.left() + space::MD,
                bar.center().y - galley.size().y / 2.,
            ),
            galley,
            Color32::PLACEHOLDER,
        );
    }
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(picture)
            .id_salt(("compare picture", screen.index())),
    );
    let dst = draw_game(&mut child, picture, side.video, integer, None);
    // Caption or picture.
    if caption && !active {
        activate_on_click(
            ui,
            rect,
            ("compare activate", screen.index()),
            screen,
            output,
        );
    }
    dst
}

fn compare_button(ui: &mut Ui, tool: &Tool) -> egui::Response {
    let response = ToolButton::new(&tool.name)
        .compact(true)
        .sense(if tool.hold.is_some() {
            Sense::click_and_drag()
        } else {
            Sense::click()
        })
        .selected(tool.selected.unwrap_or(false))
        .show(ui, |ui, center, color| tool.icon.paint(ui, center, color));
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &tool.name));
    if let Some(selected) = tool.selected {
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_toggled(if selected {
                Toggled::True
            } else {
                Toggled::False
            });
            if tool.hold.is_some() {
                node.set_description(t!("shell-rewind-hold-description"));
            }
        });
    }
    response
}

/// A hairline between two groups of the column.
fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(size::TOOL_COMPACT, space::MD), Sense::hover());
    ui.painter().hline(
        rect.shrink2(vec2(space::XS, 0.)).x_range(),
        rect.center().y,
        design::hairline(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> CompareModel {
        CompareModel {
            sides: [
                CompareSide {
                    title: "Port A".into(),
                    system: "Mega Drive".into(),
                    can_rewind: true,
                    slot_ready: true,
                    ..CompareSide::default()
                },
                CompareSide {
                    title: "Port B".into(),
                    system: "Master System".into(),
                    paused: true,
                    can_rewind: false,
                    slot_ready: false,
                    ..CompareSide::default()
                },
            ],
            active: Screen::Two,
            controllers: Controllers::Active,
            locked: None,
        }
    }

    #[test]
    fn the_column_lists_each_screen_then_sync_between_them() {
        use CompareCommand as C;
        let shell = Shell::default();
        let tools = shell.compare_tools(&model(), Audience::Developer);
        let commands: Vec<_> = tools.iter().map(|tool| tool.command).collect();
        assert_eq!(
            commands,
            [
                C::Activate(Screen::One),
                C::LoadState(Screen::One),
                C::SaveState(Screen::One),
                C::RewindField(Screen::One),
                C::StepAhead(Screen::One),
                C::TogglePause(Screen::One),
                C::LockTime(true),
                C::Controllers(Controllers::Both),
                C::Activate(Screen::Two),
                C::LoadState(Screen::Two),
                C::SaveState(Screen::Two),
                C::RewindField(Screen::Two),
                C::StepAhead(Screen::Two),
                C::TogglePause(Screen::Two),
                C::ChangeGame,
                C::Leave,
            ]
        );
    }

    #[test]
    fn the_player_column_has_no_rewind_or_frame_step() {
        use CompareCommand as C;
        let shell = Shell::default();
        let tools = shell.compare_tools(&model(), Audience::Player);
        let commands: Vec<_> = tools.iter().map(|tool| tool.command).collect();
        assert_eq!(
            commands,
            [
                C::Activate(Screen::One),
                C::LoadState(Screen::One),
                C::SaveState(Screen::One),
                C::TogglePause(Screen::One),
                C::LockTime(true),
                C::Controllers(Controllers::Both),
                C::Activate(Screen::Two),
                C::LoadState(Screen::Two),
                C::SaveState(Screen::Two),
                C::TogglePause(Screen::Two),
                C::ChangeGame,
                C::Leave,
            ]
        );
        assert!(tools.iter().all(|tool| tool.hold.is_none()));
    }

    #[test]
    fn locked_time_lists_what_the_screens_do_together_once() {
        use CompareCommand as C;
        let shell = Shell::default();
        let mut model = model();
        model.sides[1].waiting = true;
        model.locked = Some(LockedTime {
            can_rewind: true,
            ..LockedTime::default()
        });
        let tools = shell.compare_tools(&model, Audience::Developer);
        let commands: Vec<_> = tools.iter().map(|tool| tool.command).collect();
        assert_eq!(
            commands,
            [
                C::Activate(Screen::One),
                C::Wait(Screen::One, true),
                C::AdvanceOnly(Screen::One),
                C::LockTime(false),
                C::Controllers(Controllers::Both),
                C::Controllers(Controllers::Each),
                C::Activate(Screen::Two),
                C::Wait(Screen::Two, false),
                C::AdvanceOnly(Screen::Two),
                C::TogglePauseBoth,
                C::RewindBoth,
                C::LoadBoth,
                C::SaveBoth,
                C::ChangeGame,
                C::Leave,
            ]
        );
        let enabled = |tools: &[Tool], command| {
            let tool = tools.iter().find(|tool| tool.command == command);
            tool.expect("listed").enabled
        };
        // Advancing one screen waits for the pause, and the slot is empty.
        assert!(!enabled(&tools, C::AdvanceOnly(Screen::One)));
        assert!(!enabled(&tools, C::LoadBoth));
        model.locked = Some(LockedTime {
            paused: true,
            slot_saved: true,
            ..LockedTime::default()
        });
        let tools = shell.compare_tools(&model, Audience::Player);
        assert!(enabled(&tools, C::AdvanceOnly(Screen::One)));
        assert!(enabled(&tools, C::LoadBoth));
        assert!(tools.iter().all(|tool| tool.command != C::RewindBoth));
    }

    #[test]
    fn the_same_clock_is_offered_to_two_clocks_and_waits_for_both_games() {
        use CompareCommand as C;
        let shell = Shell::default();
        let mut model = model();
        for (same_clock, waiting, expected) in [
            (None, false, None),
            (Some(false), false, Some((C::SameClock(true), true))),
            (Some(false), true, Some((C::SameClock(true), false))),
            (Some(true), true, Some((C::SameClock(false), true))),
        ] {
            model.sides[1].waiting = waiting;
            model.locked = Some(LockedTime {
                same_clock,
                ..LockedTime::default()
            });
            let tools = shell.compare_tools(&model, Audience::Player);
            let tool = tools
                .iter()
                .find(|tool| matches!(tool.command, C::SameClock(_)));
            assert_eq!(tool.map(|tool| (tool.command, tool.enabled)), expected);
        }
    }

    #[test]
    fn nothing_moves_the_games_before_they_are_where_they_were() {
        use CompareCommand as C;
        let mut shell = Shell::default();
        let mut model = model();
        let locked = LockedTime {
            paused: true,
            can_rewind: true,
            slot_saved: true,
            ..LockedTime::default()
        };
        for rejoining in [true, false] {
            model.locked = Some(LockedTime {
                rejoining,
                ..locked
            });
            for tool in shell.compare_tools(&model, Audience::Developer) {
                let stays = matches!(
                    tool.command,
                    C::Activate(_) | C::Controllers(_) | C::LockTime(_) | C::ChangeGame | C::Leave
                );
                assert_eq!(tool.enabled, stays || !rejoining, "{}", tool.name);
            }
            shell.set_compare(Some(model.clone()));
            for key in [Hotkey::CompareHoldOne, Hotkey::CompareAdvanceTwo] {
                assert_eq!(shell.compare_hotkey(key).is_some(), !rejoining);
            }
        }
    }

    #[test]
    fn the_clock_of_a_screen_counts_minutes_and_thousandths() {
        assert_eq!(clock_text(Duration::from_millis(5)), "0:00.005");
        assert_eq!(clock_text(Duration::from_millis(3_725_040)), "62:05.040");
    }

    #[test]
    fn each_screen_reports_its_own_state() {
        let shell = Shell::default();
        let tools = shell.compare_tools(&model(), Audience::Developer);
        let find = |command| {
            tools
                .iter()
                .find(|tool| tool.command == command)
                .expect("listed")
        };
        assert_eq!(
            find(CompareCommand::Activate(Screen::Two)).selected,
            Some(true)
        );
        assert_eq!(
            find(CompareCommand::Activate(Screen::One)).selected,
            Some(false)
        );
        assert!(find(CompareCommand::SaveState(Screen::One)).enabled);
        assert!(!find(CompareCommand::SaveState(Screen::Two)).enabled);
        assert!(!find(CompareCommand::RewindField(Screen::Two)).enabled);
        assert_eq!(
            find(CompareCommand::TogglePause(Screen::Two)).name,
            "Screen 2: Resume"
        );
        assert_eq!(
            find(CompareCommand::TogglePause(Screen::One)).name,
            "Screen 1: Pause"
        );
        assert_eq!(
            find(CompareCommand::SaveState(Screen::One)).name,
            "Screen 1: Save state to slot 1"
        );
    }

    #[test]
    fn the_view_splits_the_area_and_reports_both_pictures() {
        let ctx = egui::Context::default();
        crate::install_fonts(&ctx);
        let mut shell = Shell::default();
        let mut model = model();
        let video = GameVideo {
            aspect: top_host_api::Ratio {
                numerator: 4,
                denominator: std::num::NonZeroU64::new(3).expect("non-zero"),
            },
            native_height: 224,
        };
        model.sides[0].video = Some(video);
        model.sides[1].video = Some(video);
        shell.set_compare(Some(model));
        let mut output = ShellOutput::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000., 500.))),
            ..egui::RawInput::default()
        };
        let mut pass = ctx.run_ui(input, |ui| {
            let area = ui.available_rect_before_wrap();
            shell.compare_view(ui, area, &ShellModel::default(), true, None, &mut output);
        });
        pass.textures_delta.clear();
        let left = output.video_rect.expect("screen 1 picture");
        let right = output.compare_rect.expect("screen 2 picture");
        assert!(left.x + left.width <= right.x, "{left:?} then {right:?}");
        assert!(right.x + right.width <= 1000);
        assert_eq!(left.width, right.width);
    }
}
