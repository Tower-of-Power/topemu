// SPDX-License-Identifier: MPL-2.0
use egui::{
    Align2, Color32, FocusDirection, Id, Key, Modifiers, Painter, Popup, Rect, Response, Role,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, accesskit, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2,
};

use top_i18n::t;

use super::{Column, Compat, Game, LibraryView, Sort, ViewMode, draw_regions, media, sidebar};
use crate::design::{self, DARK, radius, size, space, text};

const SEGMENT_WIDTH: f32 = 32.;
pub(super) const SWITCH_WIDTH: f32 = 3. * SEGMENT_WIDTH;
pub(super) const LIST_ROW_HEIGHT: f32 = 48.;

fn segment_id(id: Id, mode: ViewMode) -> Id {
    id.with(mode.key())
}

pub(super) fn view_switch_focused(ui: &Ui, id: Id, mode: ViewMode) -> bool {
    ui.memory(|m| m.has_focus(segment_id(id, mode)))
}

pub(super) fn focus_view_switch(ui: &Ui, id: Id, mode: ViewMode) {
    ui.memory_mut(|m| {
        m.move_focus(FocusDirection::None);
        m.request_focus(segment_id(id, mode));
    });
}

pub(super) fn view_switch(ui: &mut Ui, id: Id, mode: ViewMode) -> ViewMode {
    let (_, rect) = ui.allocate_space(vec2(SWITCH_WIDTH, size::CONTROL));
    let ui = &mut ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect));
    ui.set_min_size(rect.size());
    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
        node.set_role(Role::RadioGroup);
        node.set_label(t!("library-view"));
    });
    let mut selected = mode;
    if view_switch_focused(ui, id, mode)
        && ui.memory(|m| m.is_above_modal_layer(ui.layer_id()))
        && !Popup::is_any_open(ui.ctx())
    {
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowLeft)) {
            selected = selected.step(false);
            focus_view_switch(ui, id, selected);
        } else if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::ArrowRight)) {
            selected = selected.step(true);
            focus_view_switch(ui, id, selected);
        }
    }
    let mut left = rect.left();
    let segments = ViewMode::ALL.map(|mode| {
        let (label, key) = match mode {
            ViewMode::Table => (t!("library-view-table"), Key::Num1),
            ViewMode::Grid => (t!("library-view-grid"), Key::Num2),
            ViewMode::List => (t!("library-view-list"), Key::Num3),
        };
        let cell = Rect::from_min_size(pos2(left, rect.top()), vec2(SEGMENT_WIDTH, rect.height()));
        left += SEGMENT_WIDTH;
        let response = ui.interact(
            cell,
            segment_id(id, mode),
            if mode == selected {
                Sense::click()
            } else {
                Sense::CLICK
            },
        );
        if response.clicked() {
            selected = mode;
            response.request_focus();
        }
        let shortcut = ui
            .ctx()
            .format_shortcut(&egui::KeyboardShortcut::new(Modifiers::COMMAND, key));
        let response = response.on_hover_text(format!("{label} ({shortcut})"));
        (mode, label, response)
    });

    let painter = ui.painter();
    painter.rect(
        rect,
        radius::MD,
        DARK.raised,
        Stroke::new(1., DARK.border_strong),
        StrokeKind::Inside,
    );
    for (mode, label, response) in segments {
        let active = mode == selected;
        response.widget_info(|| {
            WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), active, &label)
        });
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.add_action(accesskit::Action::Click);
            node.set_toggled(if active {
                accesskit::Toggled::True
            } else {
                accesskit::Toggled::False
            });
        });
        paint_view_segment(ui, &response, mode, active);
    }
    selected
}

fn paint_view_segment(ui: &Ui, response: &Response, mode: ViewMode, active: bool) {
    let painter = ui.painter();
    let cell = response.rect.shrink(2.);
    let ink = if active {
        painter.rect_filled(cell, radius::SM, DARK.accent_subtle);
        DARK.accent_text
    } else {
        if response.hovered() {
            painter.rect_filled(cell, radius::SM, DARK.hover);
        }
        DARK.text
    };
    let bar = |x, y, w, h| {
        painter.rect_filled(
            Rect::from_min_size(cell.center() + vec2(x, y), vec2(w, h)),
            1,
            ink,
        );
    };
    match mode {
        ViewMode::Table => {
            for y in [-5., -1., 3.] {
                bar(-7., y, 14., 2.);
            }
        }
        ViewMode::Grid => {
            for (x, y) in [(-6., -6.), (1., -6.), (-6., 1.), (1., 1.)] {
                bar(x, y, 5., 5.);
            }
        }
        ViewMode::List => {
            for y in [-6., 1.] {
                bar(-7., y, 5., 5.);
                bar(0., y + 1.5, 7., 2.);
            }
        }
    }
    design::focus_ring_at_if(ui, response, cell, radius::SM);
}

fn sort_label(sort: Sort) -> String {
    let arrow = if sort.descending { "↓" } else { "↑" };
    t!("library-sort", column = sort.column.label(), arrow = arrow)
}

pub(super) fn sort_menu_max_width(ui: &Ui, compact: bool) -> f32 {
    let label_width = Column::ALL
        .into_iter()
        .flat_map(|column| {
            [false, true].map(move |descending| sort_label(Sort { column, descending }))
        })
        .map(|label| {
            ui.painter()
                .layout_no_wrap(label, text::semibold(text::BASE), DARK.text)
                .size()
                .x
        })
        .fold(0., f32::max);
    if compact {
        label_width + 2. * space::MD
    } else {
        (label_width + 2. * (space::XL - 2.)).max(72.)
    }
}

pub(super) fn sort_menu(ui: &mut Ui, sort: Sort, compact: bool) -> (Id, Option<Column>) {
    let label = sort_label(sort);
    let mut button = design::Button::secondary(&label);
    if compact {
        button = button.compact();
    }
    let trigger = ui.add(button);
    if trigger.clicked() {
        trigger.request_focus();
    }
    let popup_id = Popup::default_response_id(&trigger);
    let was_open = Popup::is_id_open(ui.ctx(), popup_id);
    let choice = Popup::menu(&trigger)
        .style(design::menu_style)
        .show(|ui| {
            design::menu_body(ui, |ui| {
                let mut choice = None;
                let focus_item = !ui.is_sizing_pass()
                    && ui.memory(|memory| memory.focused().is_none_or(|id| id == trigger.id));
                let items = Column::ALL.map(|column| {
                    let active = sort.column == column;
                    let id = ui.next_auto_id();
                    if active && focus_item {
                        ui.memory_mut(|memory| memory.request_focus(id));
                    }
                    let response = ui.add(egui::Button::selectable(active, column.label()));
                    design::focus_ring(ui, &response);
                    crate::settings::keep_in_view(ui, &response);
                    response.widget_info(|| {
                        WidgetInfo::selected(
                            Role::MenuItem,
                            ui.is_enabled(),
                            active,
                            column.label(),
                        )
                    });
                    if response.clicked() {
                        choice = Some(column);
                        ui.close();
                    }
                    response
                });
                move_menu_focus(ui, &items);
                choice
            })
        })
        .and_then(|popup| popup.inner);
    let open = Popup::is_id_open(ui.ctx(), popup_id);
    ui.ctx().accesskit_node_builder(trigger.id, |node| {
        node.set_has_popup(accesskit::HasPopup::Menu);
        node.set_expanded(open);
    });
    if choice.is_some() || (was_open && !open && ui.input(|input| input.key_pressed(Key::Escape))) {
        trigger.request_focus();
    }
    (trigger.id, choice)
}

/// The key that opens the column chooser on a focused header, as named in
/// the header's accessible description.
pub(super) const COLUMNS_KEY: &str = "Shift+F10";

/// The column chooser of a table header. A secondary click opens it at the
/// pointer; [`COLUMNS_KEY`], or the pad's X button (Cmd+I from the platform),
/// opens it under the focused header, with the focus in the menu. Returns the
/// column the player switched and whether the menu was opened by key.
pub(super) fn columns_menu(
    ui: &Ui,
    header: &Response,
    of: Column,
    view: &LibraryView,
) -> (Option<Column>, bool) {
    // Named by the column: a header's own id moves to its neighbour when a
    // column before it is hidden from this menu.
    let popup_id = ui.make_persistent_id(("library columns", of.key()));
    if header.has_focus()
        && !Popup::is_any_open(ui.ctx())
        && ui.memory(|m| m.is_above_modal_layer(ui.layer_id()))
        && (sidebar::take(ui, Modifiers::SHIFT, Key::F10)
            || (crate::bridge::pad_active(ui) && sidebar::take(ui, Modifiers::COMMAND, Key::I)))
    {
        Popup::open_id(ui.ctx(), popup_id);
    }
    let was_open = Popup::is_id_open(ui.ctx(), popup_id);
    // A menu opened by the pointer remembers where; one opened by key has no
    // position and hangs from the header.
    let by_key = was_open && Popup::position_of_id(ui.ctx(), popup_id).is_none();
    let mut popup = Popup::context_menu(header)
        .id(popup_id)
        .style(design::menu_style);
    if by_key {
        popup = popup.anchor(header);
    }
    let last = view.columns.iter().filter(|c| c.visible).count() == 1;
    let toggled = popup
        .show(|ui| {
            design::menu_body(ui, |ui| {
                let mut toggled = None;
                let mut items = Vec::with_capacity(Column::ALL.len());
                for column in Column::ALL {
                    let mut visible = view.columns[column as usize].visible;
                    let enabled = !last || !visible;
                    let item = design::menu_indent(ui, |ui| {
                        ui.add_enabled(enabled, egui::Checkbox::new(&mut visible, column.label()))
                    });
                    design::focus_ring(ui, &item);
                    crate::settings::keep_in_view(ui, &item);
                    if item.changed() {
                        toggled = Some(column);
                    }
                    if enabled {
                        items.push(item);
                    }
                }
                if by_key && !ui.is_sizing_pass() {
                    if ui.memory(|m| m.focused().is_none_or(|id| id == header.id)) {
                        if let Some(first) = items.first() {
                            first.request_focus();
                        }
                    } else {
                        move_menu_focus(ui, &items);
                    }
                }
                toggled
            })
        })
        .and_then(|popup| popup.inner);
    if toggled == Some(of) {
        // The header leaves with its column and will not show this menu
        // again. Left open, it would hold off typing for one more pass.
        Popup::close_id(ui.ctx(), popup_id);
    }
    let open = Popup::is_id_open(ui.ctx(), popup_id);
    if by_key && !open && ui.input(|input| input.key_pressed(Key::Escape)) {
        header.request_focus();
    }
    (toggled, by_key)
}

fn move_menu_focus(ui: &Ui, items: &[Response]) {
    let Some(index) = items.iter().position(Response::has_focus) else {
        return;
    };
    let take = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    let next = if take(Key::ArrowDown) {
        (index + 1).min(items.len() - 1)
    } else if take(Key::ArrowUp) {
        index.saturating_sub(1)
    } else {
        return;
    };
    ui.memory_mut(|m| m.move_focus(FocusDirection::None));
    items[next].request_focus();
    items[next].scroll_to_me(None);
}

pub(super) fn paint_list_row(
    ui: &Ui,
    response: &Response,
    game: &Game,
    compatibility: Option<Compat>,
    selected: bool,
    image: Option<media::Asset>,
) -> bool {
    let rect = response.rect;
    let painter = ui.painter();
    let fill = if selected {
        DARK.accent_subtle
    } else if response.hovered() {
        DARK.hover
    } else {
        Color32::TRANSPARENT
    };
    painter.rect_filled(rect, radius::LG, fill);
    design::focus_ring_at_if(ui, response, rect, radius::LG);
    let art = Rect::from_min_size(rect.min + vec2(space::MD, 4.), vec2(40., 40.));
    media::paint_cover(painter, art, game, image);

    let left = art.right() + space::LG;
    let mid = rect.center().y;
    let right = paint_list_columns(painter, rect, left, game, compatibility);
    let space = right - left;
    if space <= 0. {
        return !game.title.is_empty();
    }
    let year = game.details.year.map(|year| year.to_string());
    let sgb = game
        .details
        .sgb_enhanced
        .then(|| top_i18n::t!("library-badge-sgb-enhanced"));
    let meta = [
        game.system.as_deref(),
        game.details.console_badge.as_deref(),
        game.details.xband.then_some("XBAND"),
        sgb.as_deref(),
        year.as_deref(),
        game.details.publisher.as_deref(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let title_elided = line(
        painter,
        pos2(left, mid - 9.),
        &game.title,
        space,
        text::semibold(text::MD),
        if selected { DARK.strong } else { DARK.text },
    );
    line(
        painter,
        pos2(left, mid + 9.),
        &meta,
        space,
        text::regular(text::SM),
        DARK.muted,
    );
    title_elided
}

fn paint_list_columns(
    painter: &Painter,
    rect: Rect,
    left: f32,
    game: &Game,
    compatibility: Option<Compat>,
) -> f32 {
    let mid = rect.center().y;
    let mut right = rect.right() - space::LG;
    let available = right - left;
    if available >= 360. {
        right -= 82.;
        if let Some(played) = &game.last_played {
            line(
                painter,
                pos2(right, mid),
                &played.label,
                82.,
                text::regular(text::SM),
                DARK.muted,
            );
        }
        right -= space::LG;
    }
    if let Some(state) = compatibility
        && available >= 180.
    {
        let named = available >= 460.;
        let width = if named { 104. } else { design::Meter::SIZE[0] };
        right -= width;
        let clip = Rect::from_min_max(pos2(right, rect.top()), pos2(right + width, rect.bottom()));
        state.paint(
            &painter.with_clip_rect(clip.intersect(painter.clip_rect())),
            pos2(right, mid),
            named,
        );
        right -= space::LG;
    } else if available >= 460. {
        right -= 104. + space::LG;
    }
    if available >= 226. {
        right -= 64.;
        if let Some(regions) = &game.region {
            let clip =
                Rect::from_min_max(pos2(right, rect.top()), pos2(right + 64., rect.bottom()));
            draw_regions(
                &painter.with_clip_rect(clip.intersect(painter.clip_rect())),
                pos2(right, mid),
                regions,
            );
        }
        right -= space::LG;
    }
    right
}

fn line(
    painter: &Painter,
    at: egui::Pos2,
    label: &str,
    width: f32,
    font: egui::FontId,
    ink: Color32,
) -> bool {
    let mut job = LayoutJob::default();
    job.append(label, 0., TextFormat::simple(font, ink));
    job.wrap = TextWrapping::truncate_at_width(width);
    let galley = painter.layout_job(job);
    let origin = Align2::LEFT_CENTER.anchor_size(at, galley.size()).min;
    let elided = galley.elided;
    painter.galley(origin, galley, ink);
    elided
}
