// SPDX-License-Identifier: MPL-2.0
use super::{Hotkey, RunningGame, Shell, ShellCommand, ShellModel, ShellOutput, top_bar};
use crate::design::{self, ToolButton, size, space};
use egui::{
    Color32, PointerButton, Pos2, Role, Sense, Shape, Stroke, Ui, WidgetInfo, accesskit::Toggled,
    vec2,
};

/// The toolbar's groups: file, session, playback, state, window and
/// settings. Each number is the index of a group's first command.
const GROUPS: [usize; 5] = [1, 4, 6, 9, 10];
const GAP: f32 = 2. * space::XS + 1.;

/// Why Game Settings is disabled: no running game and no library selection.
const GAME_SETTINGS_NEEDS_GAME: &str =
    "Start a game or select one in the library to change its settings.";

#[derive(Clone, Copy)]
enum Icon {
    Glyph(char),
    Rewind,
    FastForward,
}

impl Icon {
    fn paint(self, ui: &Ui, center: Pos2, color: Color32) {
        let painter = ui.painter();
        let direction = match self {
            Self::Glyph(glyph) => {
                let galley =
                    painter.layout_no_wrap(glyph.to_string(), crate::icon_font(22.), color);
                // Font advance widths and line boxes are not the visible icon:
                // e.g. stop-fill and pause have asymmetric side bearings.
                // Centre the painted bounds on both axes, just like the paths.
                let origin = center - galley.mesh_bounds.center().to_vec2();
                painter.galley(origin, galley, color);
                return;
            }
            Self::Rewind => -1.,
            Self::FastForward => 1.,
        };
        for offset in [-4.5, 4.5] {
            let center = center + vec2(offset, 0.);
            painter.add(Shape::convex_polygon(
                vec![
                    center + vec2(-4.5 * direction, -6.),
                    center + vec2(4.5 * direction, 0.),
                    center + vec2(-4.5 * direction, 6.),
                ],
                color,
                Stroke::NONE,
            ));
        }
    }
}

/// The reason a disabled Game Settings button gives.
fn game_settings_hint(model: &ShellModel<'_>, command: ShellCommand) -> Option<&'static str> {
    matches!(
        command,
        ShellCommand::OpenGameSettings | ShellCommand::OpenLibraryGameSettings(_)
    )
    .then_some(if model.status.no_disc {
        "A player without a disc has no game settings."
    } else {
        GAME_SETTINGS_NEEDS_GAME
    })
}

fn pause_button(game: Option<RunningGame<'_>>) -> (&'static str, Icon, bool, ShellCommand) {
    match game {
        Some(game) if !game.paused => (
            "Pause",
            Icon::Glyph('\u{f4c4}'),
            true,
            ShellCommand::TogglePause,
        ),
        _ => (
            "Resume",
            Icon::Glyph('\u{f4f5}'),
            game.is_some(),
            ShellCommand::Continue,
        ),
    }
}

impl Shell {
    pub(super) fn toolbar(
        &mut self,
        ui: &mut Ui,
        model: &ShellModel<'_>,
        output: &mut ShellOutput,
    ) {
        use ShellCommand as Cmd;
        let tools = self.toolbar_tools(model);
        top_bar(ui, model.fullscreen, "shell toolbar", |ui| {
            // Work in logical points. The system scale already applies to the
            // icons and hit targets. Reserve the wider Pause/Resume state.
            let gaps = GROUPS.iter().map(|_| GAP + space::XXS).sum::<f32>();
            let row_width = |buttons: f32| buttons + gaps - space::XXS;
            let compact = row_width(
                tools
                    .iter()
                    .map(|(title, ..)| {
                        ToolButton::new(if *title == "Pause" { "Resume" } else { title })
                            .labeled_width(ui)
                            + space::XXS
                    })
                    .sum(),
            ) > ui.available_width();
            let separators = !compact
                || row_width(tools.iter().map(|_| size::TOOL_COMPACT + space::XXS).sum())
                    <= ui.available_width();
            ui.horizontal_wrapped(|ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(Role::Toolbar);
                    node.set_label("Emulator commands");
                });
                ui.spacing_mut().item_spacing = vec2(space::XXS, space::XXS);
                for (index, (title, icon, enabled, command)) in tools.into_iter().enumerate() {
                    if separators && GROUPS.contains(&index) {
                        group_gap(ui, compact);
                    }
                    let selected = match command {
                        Cmd::RewindField => Some(model.status.rewinding),
                        Cmd::ToggleFastForward => Some(model.status.fast_forward.is_some()),
                        _ => None,
                    };
                    let response = ui.add_enabled(enabled, |ui: &mut Ui| {
                        toolbar_button(ui, title, icon, command, selected, compact)
                    });
                    let response = if !model.status.rewind_supported()
                        && command == Cmd::RewindField
                    {
                        let hint = "Rewind is unavailable with a companion disc.";
                        ui.ctx()
                            .accesskit_node_builder(response.id, |node| node.set_description(hint));
                        response.on_disabled_hover_text(hint)
                    } else {
                        self.toolbar_hint(ui, response, title, command, compact)
                    };
                    let response = match game_settings_hint(model, command) {
                        Some(hint) if !enabled => {
                            ui.ctx().accesskit_node_builder(response.id, |node| {
                                node.set_description(hint);
                            });
                            response.on_disabled_hover_text(hint)
                        }
                        _ => response,
                    };
                    let response = if !enabled
                        && matches!(command, Cmd::SaveSlot(_))
                        && model.game.is_some_and(|game| game.video.is_some())
                    {
                        ui.ctx().accesskit_node_builder(response.id, |node| {
                            node.set_description(super::SAVE_NEEDS_PICTURE);
                        });
                        response.on_disabled_hover_text(super::SAVE_NEEDS_PICTURE)
                    } else {
                        response
                    };
                    if model.game.is_some() && response.clicked_by(PointerButton::Primary) {
                        response.surrender_focus();
                    }
                    if command == Cmd::RewindField {
                        output.rewind_held |= response.is_pointer_button_down_on()
                            && ui.input(|input| input.focused && input.pointer.primary_down());
                    }
                    if response.clicked()
                        && (command != Cmd::RewindField
                            || !response.clicked_by(PointerButton::Primary))
                    {
                        output.commands.push(command);
                        if matches!(
                            command,
                            Cmd::OpenSettings
                                | Cmd::OpenGameSettings
                                | Cmd::OpenLibraryGameSettings(_)
                        ) {
                            output.settings_opener = Some(response);
                        }
                    }
                }
            });
        });
    }

    fn toolbar_tools(
        &self,
        model: &ShellModel<'_>,
    ) -> [(&'static str, Icon, bool, ShellCommand); 12] {
        use ShellCommand as Cmd;
        let enabled = |key: Hotkey| key.enabled(model, self.slot);
        [
            ("Start File", Icon::Glyph('\u{f3d8}'), true, Cmd::OpenGame),
            pause_button(model.game),
            (
                if model.status.console().is_some() {
                    "Power"
                } else {
                    "Reset"
                },
                Icon::Glyph('\u{f117}'),
                model.game.is_some(),
                Cmd::Reset,
            ),
            (
                "Stop",
                Icon::Glyph('\u{f592}'), // Bootstrap Icons: stop-fill
                model.game.is_some(),
                Cmd::CloseGame,
            ),
            (
                "Rewind",
                Icon::Rewind,
                enabled(Hotkey::RewindField) || model.status.rewinding,
                Cmd::RewindField,
            ),
            (
                "Fast-forward",
                Icon::FastForward,
                enabled(Hotkey::FastForwardToggle),
                Cmd::ToggleFastForward,
            ),
            (
                "Screenshot",
                Icon::Glyph('\u{f220}'),
                enabled(Hotkey::Screenshot),
                Cmd::Screenshot,
            ),
            (
                "Load State",
                Icon::Glyph('\u{f1bc}'),
                enabled(Hotkey::LoadSlot),
                Cmd::LoadSlot(self.slot),
            ),
            (
                "Save State",
                Icon::Glyph('\u{f1c6}'),
                enabled(Hotkey::SaveSlot),
                Cmd::SaveSlot(self.slot),
            ),
            (
                "Fullscreen",
                Icon::Glyph('\u{f3df}'),
                true,
                Cmd::ToggleFullscreen,
            ),
            self.game_settings_button(model),
            ("Settings", Icon::Glyph('\u{f3e5}'), true, Cmd::OpenSettings),
        ]
    }

    /// The running game's settings, else the library selection's, as the
    /// Settings → Game settings… menu item chooses.
    fn game_settings_button(
        &self,
        model: &ShellModel<'_>,
    ) -> (&'static str, Icon, bool, ShellCommand) {
        // A running game decides: the library selection is not looked up.
        let selected = model
            .game
            .is_none()
            .then(|| self.library.selected_game())
            .flatten();
        (
            "Game Settings",
            Icon::Glyph('\u{f2d4}'), // Bootstrap Icons: controller
            !model.status.no_disc && (model.game.is_some() || selected.is_some()),
            selected.map_or(
                ShellCommand::OpenGameSettings,
                ShellCommand::OpenLibraryGameSettings,
            ),
        )
    }

    fn toolbar_hint(
        &self,
        ui: &Ui,
        response: egui::Response,
        title: &str,
        command: ShellCommand,
        compact: bool,
    ) -> egui::Response {
        use ShellCommand as Cmd;
        let hotkey = match command {
            Cmd::Reset => Some(Hotkey::Reset),
            Cmd::TogglePause | Cmd::Continue => Some(Hotkey::TogglePause),
            Cmd::RewindField => Some(Hotkey::RewindHold),
            Cmd::ToggleFastForward => Some(Hotkey::FastForwardHold),
            _ => None,
        };
        if let Some(shortcut) = hotkey.and_then(|key| self.hotkeys.binding(key)) {
            let key = ui.ctx().format_shortcut(&shortcut);
            let hint = if matches!(command, Cmd::RewindField | Cmd::ToggleFastForward) {
                format!("{title} (hold {key})")
            } else {
                format!("{title} ({key})")
            };
            response.on_hover_text(&hint).on_disabled_hover_text(hint)
        } else if compact {
            response.on_hover_text(title).on_disabled_hover_text(title)
        } else {
            response
        }
    }
}

fn toolbar_button(
    ui: &mut Ui,
    title: &str,
    icon: Icon,
    command: ShellCommand,
    selected: Option<bool>,
    compact: bool,
) -> egui::Response {
    let response = ToolButton::new(title)
        .compact(compact)
        .sense(if command == ShellCommand::RewindField {
            Sense::click_and_drag()
        } else {
            Sense::click()
        })
        .selected(selected.unwrap_or(false))
        .show(ui, |ui, center, color| icon.paint(ui, center, color));
    response.widget_info(|| {
        WidgetInfo::labeled(
            Role::Button,
            ui.is_enabled(),
            match command {
                ShellCommand::OpenSettings => "Open settings",
                ShellCommand::OpenGameSettings | ShellCommand::OpenLibraryGameSettings(_) => {
                    "Open game settings"
                }
                _ => title,
            },
        )
    });
    if let Some(selected) = selected {
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_toggled(if selected {
                Toggled::True
            } else {
                Toggled::False
            });
            if command == ShellCommand::RewindField {
                node.set_description("Hold to rewind. Activate with Enter to go back one field.");
            }
        });
    }
    response
}

/// A hairline between two groups of commands.
fn group_gap(ui: &mut Ui, compact: bool) {
    let height = if compact {
        size::TOOL_COMPACT
    } else {
        size::TOOL[1]
    };
    let (rect, _) = ui.allocate_exact_size(vec2(GAP, height), Sense::hover());
    ui.painter().vline(
        rect.center().x,
        rect.shrink2(vec2(0., space::LG)).y_range(),
        design::hairline(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{game_list::GameId, shell::SLOT_COUNT};

    #[test]
    fn toolbar_icons_share_the_button_and_label_center() {
        let slots = [None; SLOT_COUNT];
        let game = RunningGame {
            id: GameId(1),
            paused: false,
            slot_ready: false,
            video: None,
            slots: &slots,
        };
        let shell = Shell::default();
        let mut session_labels = std::collections::BTreeSet::new();
        for scale in [1., 2.] {
            for game in [
                None,
                Some(game),
                Some(RunningGame {
                    paused: true,
                    ..game
                }),
            ] {
                for fullscreen in [false, true] {
                    let model = ShellModel {
                        game,
                        fullscreen,
                        ..Default::default()
                    };
                    for (title, icon, _, command) in shell.toolbar_tools(&model) {
                        if matches!(
                            command,
                            ShellCommand::TogglePause
                                | ShellCommand::Continue
                                | ShellCommand::CloseGame
                        ) {
                            session_labels.insert(title);
                        }
                        // Exercise the same painting path with either enabled state, even
                        // for commands which are always enabled in the current toolbar.
                        for enabled in [false, true] {
                            let ctx = egui::Context::default();
                            design::install(&ctx);
                            ctx.set_pixels_per_point(scale);
                            let mut button = egui::Rect::NOTHING;
                            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                                egui::CentralPanel::default().show(ui, |ui| {
                                    button = ui
                                        .add_enabled(enabled, |ui: &mut Ui| {
                                            toolbar_button(ui, title, icon, command, None, false)
                                        })
                                        .rect;
                                });
                            });
                            output.textures_delta.clear();
                            assert!((output.pixels_per_point - scale).abs() < f32::EPSILON);
                            let mut icon_bounds = egui::Rect::NOTHING;
                            let mut label_bounds = egui::Rect::NOTHING;
                            for clipped in output.shapes {
                                match clipped.shape {
                                    Shape::Text(text) if text.galley.job.text == title => {
                                        label_bounds =
                                            text.galley.rect.translate(text.pos.to_vec2());
                                    }
                                    Shape::Text(text) => {
                                        icon_bounds |=
                                            text.galley.mesh_bounds.translate(text.pos.to_vec2());
                                    }
                                    Shape::Path(path) => {
                                        icon_bounds |= egui::Rect::from_points(&path.points);
                                    }
                                    _ => {}
                                }
                            }
                            assert!(icon_bounds.is_finite(), "{title}");
                            assert!(label_bounds.is_finite(), "{title}");
                            let center = icon_bounds.center();
                            assert!(
                                (center.x - label_bounds.center().x).abs() * scale <= 0.5,
                                "{title}, scale {scale}, enabled {enabled}: icon {icon_bounds:?}, label {label_bounds:?}"
                            );
                            assert!(
                                (center.x - button.center().x).abs() * scale <= 0.5,
                                "{title}"
                            );
                            assert!(
                                (center.y - (button.center().y - ToolButton::ICON_RISE)).abs()
                                    * scale
                                    <= 0.5,
                                "{title}, scale {scale}: inconsistent icon height: {icon_bounds:?}"
                            );
                        }
                    }
                }
            }
        }
        assert_eq!(
            session_labels,
            std::collections::BTreeSet::from(["Pause", "Resume", "Stop"])
        );
    }

    #[test]
    fn pause_button_follows_game_state() {
        let slots = [None; SLOT_COUNT];
        let game = RunningGame {
            id: GameId(1),
            paused: false,
            slot_ready: false,
            video: None,
            slots: &slots,
        };
        for (game, label, enabled, command, glyph) in [
            (
                Some(game),
                "Pause",
                true,
                ShellCommand::TogglePause,
                '\u{f4c4}',
            ),
            (
                Some(RunningGame {
                    paused: true,
                    ..game
                }),
                "Resume",
                true,
                ShellCommand::Continue,
                '\u{f4f5}',
            ),
            (None, "Resume", false, ShellCommand::Continue, '\u{f4f5}'),
        ] {
            let (actual_label, icon, actual_enabled, actual_command) = pause_button(game);
            assert_eq!(
                (actual_label, actual_enabled, actual_command),
                (label, enabled, command)
            );
            assert!(matches!(icon, Icon::Glyph(actual) if actual == glyph));
        }
    }
}
