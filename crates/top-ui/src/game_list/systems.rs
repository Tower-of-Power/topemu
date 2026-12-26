// SPDX-License-Identifier: MPL-2.0
use egui::{
    Align2, Color32, FocusDirection, Id, Key, Modifiers, Rect, Response, Role, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, WidgetInfo, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2,
};

use top_families::Colour;
pub use top_families::System;
use top_i18n::t;

use super::ConsoleBoot;
use crate::design::{self, DARK, radius, size, space, text};

pub(super) const OPEN_WIDTH: f32 = 272.;
pub(super) const RAIL_WIDTH: f32 = 48.;
// Leave 480 points for the collection and honor the common rail breakpoint.
pub(super) const OPEN_AT: f32 = 760.;

/// The colour of a system's badge, with the slots of the theme resolved.
#[must_use]
pub const fn system_color(system: System) -> Color32 {
    let [md, mcd, s32x, sms, gg, sg] = DARK.system;
    match system.info().colour {
        Colour::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        Colour::MegaDrive => md,
        Colour::MegaCd => mcd,
        Colour::S32x => s32x,
        Colour::MasterSystem => sms,
        Colour::GameGear => gg,
        Colour::Sg1000 => sg,
        Colour::Text => DARK.text,
    }
}

pub(super) struct Counts {
    pub present: [usize; System::ROWS.len()],
    pub matching: [usize; System::ROWS.len()],
    /// Games with a last-played date, the Recently played entry's count.
    pub recent: usize,
    pub boards: std::collections::BTreeMap<&'static str, usize>,
}

impl Default for Counts {
    // Arrays past 32 entries have no derived `Default`.
    fn default() -> Self {
        Self {
            present: [0; System::ROWS.len()],
            matching: [0; System::ROWS.len()],
            recent: 0,
            boards: std::collections::BTreeMap::new(),
        }
    }
}

impl Counts {
    pub fn rows(&self) -> impl Iterator<Item = System> + '_ {
        System::ROWS
            .iter()
            .copied()
            .filter(|&s| s == System::All || self.present[s as usize] != 0)
    }

    pub fn step(&self, system: System, forward: bool) -> System {
        let mut rows = self.rows();
        if forward {
            rows.find(|&row| row == system);
            rows.next().unwrap_or(system)
        } else {
            rows.take_while(|&row| row != system)
                .last()
                .unwrap_or(system)
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Drawer {
    #[default]
    Closed,
    Opening,
    Open,
}

#[derive(Default)]
pub(super) struct Sidebar {
    pub drawer: Drawer,
    pub boards_open: bool,
    pub board: Option<&'static str>,
    fold_focus: bool,
    was_focused: bool,
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Toggle,
    Select(System),
    Board(&'static str),
    /// The Recently played entry under All Games (UX-A5): it narrows the
    /// list to played games, whichever system is shown.
    Recent,
    Collection,
    /// The context menu's "Start console without a game" items.
    StartConsole(ConsoleBoot),
}

impl Sidebar {
    pub fn drawer_is_open(&self) -> bool {
        self.drawer != Drawer::Closed
    }

    pub fn row_id(id: Id, system: System) -> Id {
        id.with(system.info().key)
    }

    pub fn focused(ui: &Ui, id: Id, system: System, counts: &Counts) -> bool {
        ui.memory(|m| {
            m.has_focus(id.with("fold"))
                || m.has_focus(Self::row_id(id, system))
                || m.has_focus(id.with("boards"))
                || counts
                    .boards
                    .keys()
                    .any(|board| m.has_focus(id.with(board)))
        })
    }

    pub fn recent_id(id: Id) -> Id {
        id.with("recently played")
    }

    #[allow(clippy::too_many_lines)] // Keep the focus order and the visible rows together.
    pub fn draw(
        &mut self,
        ui: &mut Ui,
        id: Id,
        counts: &Counts,
        (system, recent): (System, bool),
        rail: bool,
    ) -> Option<Action> {
        let (selected, mut action) = self.navigate(ui, id, counts, system, rail);
        let fold = id.with("fold");
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 0, DARK.surface);
        ui.painter()
            .vline(area.right() - 0.5, area.y_range(), design::hairline());
        let y = area.top() + space::LG + size::CONTROL / 2.;
        let x = if rail {
            area.center().x - 0.5
        } else {
            area.right() - space::LG - size::CONTROL / 2.
        };
        if !rail {
            crate::i18n::paint_text(
                ui.painter(),
                pos2(area.left() + space::XL, y),
                Align2::LEFT_CENTER,
                t!("library-systems"),
                text::semibold(text::SM),
                DARK.muted,
            );
        }
        let rect = Rect::from_center_size(pos2(x, y), vec2(size::CONTROL, size::CONTROL));
        let fold_label = if rail {
            t!("library-systems-open")
        } else {
            t!("library-systems-collapse")
        };
        let fold_response = control(ui, rect, fold, self.fold_focus, &fold_label, None);
        draw_fold(ui, &fold_response, rail);
        if fold_response.clicked() {
            action = Some(Action::Toggle);
        }
        if fold_response.has_focus() {
            self.fold_focus = true;
        }

        ui.add_space(2. * space::LG + size::CONTROL);
        let scroll = ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, false]);
        scroll.show(ui, |ui| {
            ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                n.set_role(Role::List);
                n.set_label(t!("library-systems"));
                let boards = if !rail && self.boards_open {
                    counts.boards.len()
                } else {
                    0
                };
                n.set_size_of_set(counts.rows().count() + boards);
            });
            ui.spacing_mut().item_spacing.y = space::XXS;
            for row in counts.rows() {
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
                let rect = rect.shrink2(vec2(if rail { 6. } else { space::SM }, 0.));
                let boards = row == System::Arcade && !rail && !counts.boards.is_empty();
                let mut body = rect;
                if boards {
                    body.min.x += 24.;
                }
                let active =
                    row == selected && (!boards || !self.boards_open || self.board.is_none());
                let count = counts.matching[row as usize];
                let label = t!("library-system-row", system = row_name(row), count = count);
                let response = control(
                    ui,
                    body,
                    Self::row_id(id, row),
                    active && !self.fold_focus,
                    &label,
                    Some(active),
                );
                draw_row(ui, &response, row, count, active, rail, boards);
                if boards {
                    let hit = Rect::from_min_size(rect.min, vec2(24., rect.height()));
                    if super::arcade::disclosure(
                        ui,
                        hit,
                        id.with("boards"),
                        self.boards_open,
                        &label,
                    ) {
                        self.boards_open = !self.boards_open;
                        ui.ctx().request_repaint();
                    }
                    if self.boards_open {
                        for (&board, &count) in &counts.boards {
                            let active = selected == row && self.board == Some(board);
                            if super::arcade::board_row(
                                ui,
                                id.with(board),
                                board,
                                count,
                                active,
                                active && !self.fold_focus,
                            ) {
                                self.fold_focus = false;
                                action = Some(Action::Board(board));
                            }
                        }
                    }
                }
                design::context_menu(&response, |ui| {
                    if let Some(boot) = start_console_items(ui) {
                        action = Some(Action::StartConsole(boot));
                    }
                });
                if response.gained_focus() {
                    self.fold_focus = false;
                    response.scroll_to_me(None);
                }
                if response.clicked() || (response.has_focus() && row != selected) {
                    self.fold_focus = false;
                    action = Some(Action::Select(row));
                }
                if row == System::All {
                    // Like a store's library: Recently played sits right
                    // under All Games, before the systems.
                    if recent_row(ui, Self::recent_id(id), counts.recent, recent, rail) {
                        self.fold_focus = false;
                        action = Some(Action::Recent);
                    }
                }
                if row == System::All && counts.rows().nth(1).is_some() {
                    let y = ui.cursor().top() + space::XS;
                    ui.painter().hline(
                        area.x_range()
                            .shrink(if rail { space::SM } else { space::LG }),
                        y,
                        design::hairline(),
                    );
                    ui.add_space(space::MD + space::XS - space::XXS);
                }
            }
        });
        let focused_row = match &action {
            Some(Action::Select(row)) => *row,
            _ => selected,
        };
        self.was_focused = Self::focused(ui, id, focused_row, counts);
        action
    }

    // The expanded boards sit between Arcade and the next system. At
    // either boundary the usual system and pane shortcuts take over.
    fn navigate_boards(&mut self, ui: &Ui, id: Id, counts: &Counts) -> Option<Action> {
        let parent = Self::row_id(id, System::Arcade);
        let disclosure = id.with("boards");
        let focused = ui.memory(egui::Memory::focused)?;
        let current = counts.boards.keys().position(|key| id.with(key) == focused);
        let take = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if focused == disclosure && take(Key::Enter) {
            self.boards_open = !self.boards_open;
            ui.ctx().request_repaint();
        }
        let destination = if focused != parent && focused != disclosure && current.is_none() {
            let next = counts.step(System::Arcade, true);
            if !self.boards_open
                || counts.boards.is_empty()
                || focused != Self::row_id(id, next)
                || !take(Key::ArrowUp)
            {
                return None;
            }
            Some(counts.boards.len() - 1)
        } else if current.is_some() && take(Key::ArrowLeft) {
            None
        } else if self.boards_open && current.is_some() && take(Key::ArrowUp) {
            current.and_then(|index| index.checked_sub(1))
        } else if self.boards_open && !counts.boards.is_empty() && take(Key::ArrowDown) {
            Some(current.map_or(0, |index| index + 1))
        } else {
            return None;
        };
        let (target, action) = if let Some(index) = destination {
            if let Some(&key) = counts.boards.keys().nth(index) {
                (id.with(key), Action::Board(key))
            } else {
                let next = counts.step(System::Arcade, true);
                if next == System::Arcade {
                    return None;
                }
                (Self::row_id(id, next), Action::Select(next))
            }
        } else {
            (parent, Action::Select(System::Arcade))
        };
        ui.memory_mut(|m| {
            m.move_focus(FocusDirection::None);
            m.request_focus(target);
        });
        self.fold_focus = false;
        Some(action)
    }

    fn navigate(
        &mut self,
        ui: &Ui,
        id: Id,
        counts: &Counts,
        system: System,
        rail: bool,
    ) -> (System, Option<Action>) {
        let focused = Self::focused(ui, id, system, counts);
        // egui surrenders focus at the start of a pass carrying Escape.
        let escape = ui.input(|input| input.key_pressed(Key::Escape));
        let has_keyboard = ui.memory(|m| m.is_above_modal_layer(ui.layer_id()))
            && (focused || (escape && self.was_focused));
        if !has_keyboard {
            self.fold_focus = false;
        }
        let mut selected = system;
        let mut action = None;
        let fold = id.with("fold");
        if has_keyboard {
            if !rail && let Some(action) = self.navigate_boards(ui, id, counts) {
                let selected = match action {
                    Action::Select(row) => row,
                    _ => System::Arcade,
                };
                return (selected, Some(action));
            }
            let at_fold = ui.memory(|m| m.has_focus(fold));
            let take = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
            let tab = self.drawer_is_open()
                && ui.input_mut(|input| {
                    input.consume_key(Modifiers::SHIFT, Key::Tab)
                        || input.consume_key(Modifiers::NONE, Key::Tab)
                });
            let enter = !at_fold && take(Key::Enter);
            let right = take(Key::ArrowRight);
            let escape = take(Key::Escape);
            let mut target = None;
            if enter || right || escape {
                action = Some(Action::Collection);
            } else if take(Key::ArrowUp) {
                if system == System::All || at_fold {
                    target = Some(fold);
                } else {
                    selected = counts.step(system, false);
                    target = Some(Self::row_id(id, selected));
                }
            } else if take(Key::ArrowDown) {
                selected = if at_fold {
                    System::All
                } else {
                    counts.step(system, true)
                };
                target = Some(Self::row_id(id, selected));
            } else if take(Key::Home) {
                selected = System::All;
                target = Some(Self::row_id(id, selected));
            } else if take(Key::End) {
                selected = counts.rows().last().unwrap_or_default();
                target = Some(Self::row_id(id, selected));
            }
            if let Some(target) = target.or_else(|| {
                tab.then(|| {
                    if at_fold {
                        fold
                    } else {
                        Self::row_id(id, selected)
                    }
                })
            }) {
                self.fold_focus = target == fold;
                ui.memory_mut(|m| {
                    m.move_focus(FocusDirection::None);
                    m.request_focus(target);
                });
                if selected != system {
                    action = Some(Action::Select(selected));
                }
            }
        }
        (selected, action)
    }

    pub fn enter(&mut self, ui: &Ui, id: Id, system: System) {
        self.fold_focus = false;
        ui.memory_mut(|m| {
            m.move_focus(FocusDirection::None);
            m.request_focus(Self::row_id(id, system));
        });
    }
}

/// Start console without a game: the Game menu's list (UX-A2), which
/// sends the same commands.
fn start_console_items(ui: &mut Ui) -> Option<ConsoleBoot> {
    design::menu_indent(ui, |ui| ui.weak(t!("shell-menu-start-console")));
    let mut chosen = None;
    for boot in ConsoleBoot::ALL {
        let response = ui.button(t!(boot.message_id()));
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_role(Role::MenuItem));
        if response.clicked() {
            chosen = Some(boot);
            ui.close();
        }
    }
    chosen
}

/// The Recently played entry: a toggle in the Tab order, spoken as
/// "Recently played" with its on or off state. Returns whether it was
/// clicked.
fn recent_row(ui: &mut Ui, id: Id, count: usize, active: bool, rail: bool) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::hover());
    let rect = rect.shrink2(vec2(if rail { 6. } else { space::SM }, 0.));
    let label = t!("library-recently-played");
    let response = control(ui, rect, id, true, &label, None);
    let shown = active ^ response.clicked();
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_toggled(if shown {
            egui::accesskit::Toggled::True
        } else {
            egui::accesskit::Toggled::False
        });
    });
    let painter = ui.painter();
    let fill = if active {
        DARK.accent_subtle
    } else if response.hovered() {
        DARK.hover
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, radius::MD, fill);
    let ink = if active { DARK.accent_text } else { DARK.text };
    let at = if rail {
        rect.center()
    } else {
        rect.left_center() + vec2(space::LG + 4., 0.)
    };
    // A clock face: a ring and two hands.
    let stroke = Stroke::new(1.5, ink);
    painter.circle_stroke(at, 5.5, stroke);
    painter.line_segment([at, at + vec2(0., -3.5)], stroke);
    painter.line_segment([at, at + vec2(2.5, 0.)], stroke);
    if !rail {
        let number = painter.text(
            rect.right_center() - vec2(space::LG, 0.),
            Align2::RIGHT_CENTER,
            count.to_string(),
            text::regular(text::SM),
            DARK.muted,
        );
        let left = at.x + 4. + space::LG;
        let mut job = LayoutJob::default();
        job.append(
            &label,
            0.,
            TextFormat::simple(text::regular(text::BASE), ink),
        );
        job.wrap = TextWrapping::truncate_at_width((number.left() - space::MD - left).max(0.));
        let galley = painter.layout_job(job);
        painter.galley(pos2(left, at.y - galley.size().y / 2.), galley, ink);
    }
    if response.has_focus() {
        design::focus_ring_at(ui, rect, radius::MD);
    }
    response.clicked()
}

pub(super) fn control(
    ui: &Ui,
    rect: Rect,
    id: Id,
    tab: bool,
    label: &str,
    selected: Option<bool>,
) -> Response {
    let access_focus =
        ui.input(|input| input.has_accesskit_action_request(id, egui::accesskit::Action::Focus));
    let sense = if tab || access_focus || ui.memory(|m| m.has_focus(id)) {
        Sense::click()
    } else {
        Sense::CLICK
    };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| match selected {
        Some(selected) => WidgetInfo::selected(Role::Button, ui.is_enabled(), selected, label),
        None => WidgetInfo::labeled(Role::Button, ui.is_enabled(), label),
    });
    if response.clicked() || access_focus {
        response.request_focus();
    }
    response.on_hover_text(label)
}

fn draw_fold(ui: &Ui, response: &Response, rail: bool) {
    let rect = response.rect;
    let painter = ui.painter();
    painter.rect(
        rect,
        radius::MD,
        if response.hovered() {
            DARK.hover
        } else {
            DARK.raised
        },
        Stroke::new(1., DARK.border),
        StrokeKind::Inside,
    );
    let direction = if rail { 1. } else { -1. };
    for x in [-1., 5.] {
        let tip = rect.center() + vec2(x * direction, 0.);
        painter.line(
            vec![
                tip - vec2(4. * direction, 4.5),
                tip,
                tip - vec2(4. * direction, -4.5),
            ],
            Stroke::new(1.5, DARK.text),
        );
    }
    if response.has_focus() {
        design::focus_ring_at(ui, rect, radius::MD);
    }
}

fn rail_mark_colors(system: System, dimmed: bool) -> (Color32, Color32, Color32) {
    let color = system_color(system);
    let edge = if dimmed {
        DARK.surface.lerp_to_gamma(color, 0.45)
    } else {
        color
    };
    let fill = DARK.surface.lerp_to_gamma(edge, 0.5);
    let ink = if dimmed { DARK.muted } else { DARK.strong };
    (edge, fill, ink)
}

/// The name a Systems row shows: the canonical system name, never
/// translated, or the translated All Games entry (ADR-0023).
fn row_name(system: System) -> String {
    if system == System::All {
        t!("library-systems-all")
    } else {
        system.info().label.to_owned()
    }
}

fn draw_row(
    ui: &Ui,
    response: &Response,
    system: System,
    count: usize,
    selected: bool,
    rail: bool,
    expandable: bool,
) {
    let rect = response.rect;
    let painter = ui.painter();
    let fill = if selected {
        DARK.accent_subtle
    } else if response.hovered() {
        DARK.hover
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, radius::MD, fill);
    let ink = match (selected, count) {
        (_, 0) => DARK.muted,
        (true, _) => DARK.accent_text,
        (false, _) => DARK.text,
    };
    let meta = system.info();
    let color = if count == 0 {
        DARK.surface.lerp_to_gamma(system_color(system), 0.45)
    } else {
        system_color(system)
    };
    let at = if rail {
        rect.center()
    } else {
        rect.left_center() + vec2(space::LG + 4., 0.)
    };
    if system == System::All {
        for (x, y) in [(-5., -5.), (1., -5.), (-5., 1.), (1., 1.)] {
            painter.rect_filled(Rect::from_min_size(at + vec2(x, y), vec2(4., 4.)), 1, ink);
        }
    } else if rail {
        let badge = Rect::from_center_size(at, vec2(30., 18.));
        let (edge, fill, ink) = rail_mark_colors(system, count == 0);
        painter.rect(
            badge,
            radius::SM,
            fill,
            Stroke::new(1., edge),
            StrokeKind::Inside,
        );
        painter.text(
            at,
            Align2::CENTER_CENTER,
            meta.mark,
            text::semibold(text::XS),
            ink,
        );
    } else if !expandable {
        painter.circle_filled(at, 4., color);
    }
    if !rail {
        let number = painter.text(
            rect.right_center() - vec2(space::LG, 0.),
            Align2::RIGHT_CENTER,
            count.to_string(),
            text::regular(text::SM),
            DARK.muted,
        );
        // The Arcade disclosure takes the place of the system dot.
        let left = at.x + 4. + space::LG - if expandable { 24. } else { 0. };
        let mut job = LayoutJob::default();
        let font = if system == System::All {
            text::semibold(text::BASE)
        } else {
            text::regular(text::BASE)
        };
        let name = row_name(system);
        let console = if let Some((vendor, console)) = name.split_once(" - ") {
            job.append(
                &format!("{vendor} - "),
                0.,
                TextFormat::simple(font.clone(), DARK.muted),
            );
            console
        } else {
            name.as_str()
        };
        job.append(console, 0., TextFormat::simple(font, ink));
        job.wrap = TextWrapping::truncate_at_width((number.left() - space::MD - left).max(0.));
        let galley = painter.layout_job(job);
        painter.galley(pos2(left, at.y - galley.size().y / 2.), galley, ink);
    }
    if response.has_focus() {
        design::focus_ring_at(ui, rect, radius::MD);
    }
}

pub(super) fn pad_hints(ui: &Ui, bar: Rect, systems: bool) {
    let areas = t!("library-hint-areas");
    if systems {
        let up_down = t!("library-hint-key-up-down");
        let system = t!("library-hint-system");
        let to_games = t!("library-hint-to-games");
        draw_hints(
            ui,
            bar,
            &[
                (up_down.as_str(), system.as_str()),
                ("LB RB", areas.as_str()),
                ("A", to_games.as_str()),
            ],
        );
    } else {
        let left = t!("library-hint-key-left");
        let systems_hint = t!("library-hint-systems");
        let play = t!("library-hint-play");
        draw_hints(
            ui,
            bar,
            &[
                (left.as_str(), systems_hint.as_str()),
                ("LB RB", areas.as_str()),
                ("A", play.as_str()),
            ],
        );
    }
}

/// The controller hint bar: key caps and what they do, right-aligned.
/// Both are painted through [`crate::i18n::paint_text`], so the
/// pseudo-locale report sees them (UX-B2).
pub(super) fn draw_hints(ui: &Ui, bar: Rect, hints: &[(&str, &str)]) {
    let painter = ui.painter().with_clip_rect(bar.intersect(ui.clip_rect()));
    painter.rect_filled(bar, 0, DARK.panel);
    painter.hline(bar.x_range(), bar.top(), design::hairline());
    let mut x = bar.right() - space::LG;
    for &(button, action) in hints {
        let words = painter.layout_no_wrap(action.to_owned(), text::regular(text::SM), DARK.text);
        let key = painter.layout_no_wrap(button.to_owned(), text::semibold(text::XS), DARK.strong);
        let width = (key.size().x + 10.).max(20.);
        let left = x - words.size().x - space::SM - width;
        if left < bar.left() {
            break;
        }
        let cap = Rect::from_min_size(pos2(left, bar.center().y - 10.), vec2(width, 20.));
        painter.rect(
            cap,
            radius::FULL,
            DARK.raised,
            Stroke::new(1., DARK.border_strong),
            StrokeKind::Inside,
        );
        crate::i18n::paint_text(
            &painter,
            cap.center(),
            Align2::CENTER_CENTER,
            button,
            text::semibold(text::XS),
            DARK.strong,
        );
        crate::i18n::paint_text(
            &painter,
            pos2(x, bar.center().y),
            Align2::RIGHT_CENTER,
            action,
            text::regular(text::SM),
            DARK.text,
        );
        x = left - space::XL;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rail_marks_meet_aa_in_both_states() {
        for &system in &System::ROWS[1..] {
            for dimmed in [false, true] {
                let (_, fill, ink) = rail_mark_colors(system, dimmed);
                assert!(
                    crate::theme::contrast(ink, fill) >= 4.5,
                    "{system:?}, dimmed={dimmed}"
                );
            }
        }
    }
}
