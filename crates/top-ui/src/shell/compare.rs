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
use egui::{
    Align2, Color32, CursorIcon, PointerButton, Pos2, Rect, Role, Sense, Shape, Stroke, Ui,
    UiBuilder, WidgetInfo, accesskit::Toggled, pos2, vec2,
};

use super::{Audience, GameVideo, Shell, ShellCommand, ShellOutput, draw_game, physical_rect};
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
}

/// The host's compare state for one pass.
#[derive(Clone, Debug, Default)]
pub struct CompareModel {
    pub sides: [CompareSide; 2],
    /// The screen that takes the controllers (without sync), the audio and
    /// the playback hotkeys.
    pub active: Screen,
    /// Both screens take the controllers.
    pub sync_controllers: bool,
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
    SyncControllers(bool),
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
    Leave,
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
                painter.text(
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
    hint: Option<&'static str>,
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
    const fn hint(mut self, hint: Option<&'static str>) -> Self {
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

    /// Lay out both pictures in `area`, with the middle column when
    /// `controls` is set. Sets the output's picture rectangles. The column
    /// offers rewind and frame stepping only to the Developer `audience`.
    pub(super) fn compare_view(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        integer: bool,
        controls: bool,
        audience: Audience,
        output: &mut ShellOutput,
    ) {
        let Some(model) = self.compare.clone() else {
            return;
        };
        let column = if controls { COLUMN } else { space::XS };
        let half = ((area.width() - column) / 2.).max(0.);
        let left = Rect::from_min_size(area.min, vec2(half, area.height()));
        let right = Rect::from_min_size(pos2(area.right() - half, area.top()), left.size());
        let middle = Rect::from_x_y_ranges(left.right()..=right.left(), area.y_range());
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
            self.compare_column(&mut column, &model, audience, output);
        }
    }

    /// The middle column's commands. Rewinding one field and stepping a
    /// frame are Developer commands (plan §3): the Player view lists neither.
    fn compare_tools(&self, model: &CompareModel, audience: Audience) -> Vec<Tool> {
        use CompareCommand as C;
        let slot = self.slot.get();
        let mut tools = Vec::new();
        for screen in Screen::BOTH {
            let side = &model.sides[screen.index()];
            let n = screen.number();
            let active = model.active == screen;
            let detail = if active {
                "takes the controllers and audio"
            } else {
                "give it the controllers and audio"
            };
            tools.push(
                Tool::new(
                    format!("Screen {n}: {detail}"),
                    Icon::Number(n),
                    C::Activate(screen),
                )
                .selected(active),
            );
            tools.push(Tool::new(
                format!("Screen {n}: Load state from slot {slot}"),
                Icon::Glyph('\u{f1bc}'),
                C::LoadState(screen),
            ));
            tools.push(
                Tool::new(
                    format!("Screen {n}: Save state to slot {slot}"),
                    Icon::Glyph('\u{f1c6}'),
                    C::SaveState(screen),
                )
                .enabled(side.slot_ready)
                .hint((side.video.is_some()).then_some(super::SAVE_NEEDS_PICTURE)),
            );
            if audience.is_developer() {
                let mut rewind = Tool::new(
                    format!("Screen {n}: Rewind (hold)"),
                    Icon::Rewind,
                    C::RewindField(screen),
                )
                .enabled(side.can_rewind || side.rewinding)
                .selected(side.rewinding)
                .hint(Some("This session has no rewind history yet."));
                rewind.hold = Some(screen);
                tools.push(rewind);
                tools.push(Tool::new(
                    format!("Screen {n}: Step ahead one frame"),
                    Icon::Step,
                    C::StepAhead(screen),
                ));
            }
            let (pause, glyph) = if side.paused {
                ("Resume", '\u{f4f5}')
            } else {
                ("Pause", '\u{f4c4}')
            };
            tools.push(Tool::new(
                format!("Screen {n}: {pause}"),
                Icon::Glyph(glyph),
                C::TogglePause(screen),
            ));
            if screen == Screen::One {
                let who = if model.sync_controllers {
                    "both screens take the controllers"
                } else {
                    "only the selected screen takes the controllers"
                };
                tools.push(
                    Tool::new(
                        format!("Sync controllers: {who}"),
                        Icon::Sync,
                        C::SyncControllers(!model.sync_controllers),
                    )
                    .selected(model.sync_controllers),
                );
            }
        }
        tools.push(Tool::new(
            "Choose another game for screen 2…".into(),
            Icon::Glyph('\u{f3d8}'),
            C::ChangeGame,
        ));
        tools.push(Tool::new(
            "Leave compare: close screen 2".into(),
            Icon::Leave,
            C::Leave,
        ));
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
                    node.set_label("Compare commands");
                });
                ui.spacing_mut().item_spacing = vec2(space::XXS, space::XXS);
                ui.add_space(space::SM);
                for tool in tools {
                    // Groups: screen 1, sync, screen 2, then the view's own.
                    if matches!(
                        tool.command,
                        CompareCommand::SyncControllers(_)
                            | CompareCommand::Activate(Screen::Two)
                            | CompareCommand::ChangeGame
                    ) {
                        divider(ui);
                    }
                    let response =
                        ui.add_enabled(tool.enabled, |ui: &mut Ui| compare_button(ui, &tool));
                    let response = match tool.hint {
                        Some(hint) if !tool.enabled => {
                            ui.ctx().accesskit_node_builder(response.id, |node| {
                                node.set_description(hint);
                            });
                            response.on_disabled_hover_text(hint)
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
            ui.painter().rect_filled(
                Rect::from_min_size(pos2(bar.left(), bar.bottom() - 2.), vec2(bar.width(), 2.)),
                0.,
                DARK.accent,
            );
        }
        let label = format!("{} · {} — {}", screen.number(), side.system, side.title);
        // One line: a long title runs off under the clip, never wraps.
        let galley =
            ui.painter()
                .layout_no_wrap(label, font, if active { DARK.strong } else { DARK.muted });
        ui.painter().with_clip_rect(bar).galley(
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
    // Clicking the other screen, caption or picture, gives it the
    // controllers and audio. Not a tab stop: the column's labeled 1 and 2
    // buttons are the keyboard path.
    if caption && !active {
        let response = ui.interact(
            rect,
            ui.make_persistent_id(("compare activate", screen.index())),
            Sense::CLICK,
        );
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            output
                .commands
                .push(ShellCommand::Compare(CompareCommand::Activate(screen)));
        }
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
                node.set_description("Hold to rewind. Activate with Enter to go back one field.");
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
            sync_controllers: false,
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
                C::SyncControllers(true),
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
                C::SyncControllers(true),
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
            shell.compare_view(ui, area, false, true, Audience::Player, &mut output);
        });
        pass.textures_delta.clear();
        let left = output.video_rect.expect("screen 1 picture");
        let right = output.compare_rect.expect("screen 2 picture");
        assert!(left.x + left.width <= right.x, "{left:?} then {right:?}");
        assert!(right.x + right.width <= 1000);
        assert_eq!(left.width, right.width);
    }
}
