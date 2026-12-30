// SPDX-License-Identifier: MPL-2.0
//! The settings pages as one column of folding sections, so an editor always
//! has the full width of the dock. A console's page folds its categories
//! the same way, one level in.
//!
//! At most one section per level is open. The shell resolves the options of
//! a single scope for each pass, so opening a section closes the last one.
//! Pressing the header of the open section folds it.
//!
//! # Keyboard and accessibility
//!
//! This is the accordion pattern of the ARIA Authoring Practices Guide, with
//! the role egui gives its own folds:
//!
//! - Each level is a labelled `Group`. Its headers are `DisclosureTriangle`
//!   nodes with an expanded state. The open section's content is a `Region`
//!   that takes its name from the header, right after it in reading order.
//! - Enter, Space or a click opens a section or folds the open one. The
//!   header keeps the focus.
//! - Up and Down (Left and Right do the same) step between the headers of
//!   one level. Home and End go to the first and the last. They move the
//!   focus only: opening each section on the way would resolve its options
//!   and move the rest of the list.
//! - The selected header is the Tab stop of its level, along with the header
//!   that has the focus. A library with dozens of consoles would otherwise
//!   put as many stops before "Done". Tab goes from a header into the
//!   content below it.

use super::{
    BTreeMap, OpenSettings, Page, SettingsChange, SettingsEdit, SettingsModel, SettingsTab, System,
    focus_ring, scrolled_to_other_focus,
};
use crate::design::{DARK, radius, size, space, stroke, text};
use egui::{
    FocusDirection, Frame, Id, Key, Margin, Modifiers, Rect, Response, RichText, Role, Sense,
    Stroke, TextStyle, TextWrapMode, Ui, UiBuilder, WidgetInfo, WidgetText,
    collapsing_header::paint_default_icon, pos2, vec2,
};
use std::fmt::Debug;
use std::hash::Hash;
use top_i18n::t;

/// How the selected section of one level is drawn.
#[derive(Clone, Copy)]
pub(super) struct Fold {
    open: bool,
    /// Scroll the section into view once its content is laid out.
    reveal: bool,
}

impl Fold {
    /// Open, and still to be scrolled into view.
    pub(super) const OPENED: Self = Self {
        open: true,
        reveal: true,
    };
    const FOLDED: Self = Self {
        open: false,
        reveal: false,
    };
}

impl OpenSettings {
    pub(super) fn hosted_game(&self, model: &SettingsModel<'_>) -> bool {
        model.game_system.is_none()
            && (!model.options.schema().is_empty() || matches!(self.session, Some((_, _, None))))
    }

    /// Show the current page and category open, wherever they are listed.
    pub(super) fn unfold(&mut self) {
        self.page_fold = Fold::OPENED;
        self.tab_fold = Fold::OPENED;
    }

    fn fold_page(&mut self) {
        self.controls.leave();
        self.achievements.clear_password();
        self.focus_bios = false;
        self.page_fold = Fold::FOLDED;
    }

    fn select_tab(&mut self, tab: SettingsTab) {
        self.controls.leave();
        self.focus_bios = false;
        self.tab = tab;
        self.tab_fold = Fold::OPENED;
    }

    /// Whether the shell resolved this frame's options for the current page.
    pub(super) fn is_resolved(&self) -> bool {
        self.resolved == Some(self.page)
    }

    /// Every page's header, with the open page's editor under its own.
    pub(super) fn draw_pages(
        &mut self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        edits: &mut Vec<SettingsEdit>,
        changes: &mut Vec<SettingsChange>,
        last_system_tabs: &mut BTreeMap<System, SettingsTab>,
    ) {
        let pages = if self.cartridge_only {
            Vec::new()
        } else {
            self.available_pages(model)
        };
        let Some(&(fallback, _)) = pages.first() else {
            self.nav = None;
            self.draw_page(ui, model, edits, changes, last_system_tabs);
            return;
        };
        let mut listed = pages.iter().any(|(page, _)| *page == self.page);
        // Another page's model cannot tell that this one is gone.
        if !listed && self.is_resolved() {
            self.select_page(fallback, last_system_tabs);
            ui.ctx().request_repaint();
            listed = true;
        }
        let current = self.page;
        let settled = self.is_resolved() && !ui.is_sizing_pass();
        // A game opens on its first category, the others on the page itself.
        let in_category = current == Page::Game
            && !self.hosted_game(model)
            && !self.available_tabs(model).is_empty();
        let category_focus = self.first_pass && in_category;
        let take_focus = settled && self.first_pass && !in_category;
        if take_focus {
            self.first_pass = false;
        }
        let fold = Fold {
            open: self.page_fold.open && listed,
            // egui keeps the last scroll request. Leave it to the category
            // that takes the focus, or to the BIOS section's own heading.
            reveal: self.page_fold.reveal && settled && !category_focus && !self.focus_bios,
        };
        if settled {
            self.page_fold.reveal = false;
        }
        let shown = Accordion {
            label: t!("settings-title"),
            items: &pages,
            current,
            fold,
            take_focus,
            nested: false,
        }
        .show(ui, |ui| {
            self.draw_page(ui, model, edits, changes, last_system_tabs);
        });
        self.nav = Some(shown.first_stop);
        // A button in the page may have moved on to another scope already.
        if let Some(page) = shown.pressed.filter(|_| self.page == current) {
            if page != current {
                self.select_page(page, last_system_tabs);
            } else if self.page_fold.open {
                self.fold_page();
            } else {
                self.unfold();
            }
            // The shell supplies the new page's schema on the next pass.
            ui.ctx().request_repaint();
        }
    }

    /// The categories of a console's or a game's page.
    pub(super) fn draw_system_page(
        &mut self,
        ui: &mut Ui,
        system: System,
        model: &SettingsModel<'_>,
        edits: &mut Vec<SettingsEdit>,
        changes: &mut Vec<SettingsChange>,
    ) {
        let tabs: Vec<_> = self
            .available_tabs(model)
            .into_iter()
            .map(|tab| (tab, tab.display_label()))
            .collect();
        let Some(&(fallback, _)) = tabs.first() else {
            ui.label(RichText::new(t!("settings-page-empty")).strong());
            return;
        };
        if !tabs.iter().any(|(tab, _)| *tab == self.tab) {
            self.select_tab(fallback);
        }
        let current = self.tab;
        let settled = !ui.is_sizing_pass();
        let take_focus = settled && self.first_pass;
        if take_focus {
            self.first_pass = false;
        }
        let fold = Fold {
            reveal: self.tab_fold.reveal && settled && !self.focus_bios,
            ..self.tab_fold
        };
        if settled {
            self.tab_fold.reveal = false;
        }
        let shown = Accordion {
            label: t!("settings-system-tabs", system = system.info().short),
            items: &tabs,
            current,
            fold,
            take_focus,
            nested: true,
        }
        .show(ui, |ui| {
            self.draw_category(ui, system, model, edits, changes);
        });
        if let Some(tab) = shown.pressed {
            if tab != current {
                self.select_tab(tab);
            } else if self.tab_fold.open {
                self.controls.leave();
                self.focus_bios = false;
                self.tab_fold = Fold::FOLDED;
            } else {
                self.tab_fold = Fold::OPENED;
            }
            ui.ctx().request_repaint();
        }
    }
}

/// One level of sections.
struct Accordion<'a, K> {
    label: String,
    items: &'a [(K, String)],
    /// The section that `fold` describes. Folded if it is not in `items`.
    current: K,
    fold: Fold,
    /// Give the focus to the current header.
    take_focus: bool,
    nested: bool,
}

struct Shown<K> {
    /// The first header Tab reaches.
    first_stop: Id,
    /// The header pressed on this pass. The caller applies it to the next
    /// one, so a section is never drawn with another section's options.
    pressed: Option<K>,
}

impl<K: Copy + Debug + Eq + Hash> Accordion<'_, K> {
    fn show(self, ui: &mut Ui, body: impl FnOnce(&mut Ui)) -> Shown<K> {
        ui.scope_builder(UiBuilder::new().id_salt("sections"), |ui| {
            self.show_inside(ui, body)
        })
        .inner
    }

    fn show_inside(self, ui: &mut Ui, body: impl FnOnce(&mut Ui)) -> Shown<K> {
        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
            n.set_role(Role::Group);
            n.set_label(self.label);
        });
        ui.spacing_mut().item_spacing.y = space::XS;
        // A wide editor can stretch the column. The headers stay as wide as
        // the dock.
        let width = ui.available_width();
        let ids: Vec<Id> = self
            .items
            .iter()
            .map(|(key, _)| ui.make_persistent_id(("section", key)))
            .collect();
        let current = self
            .items
            .iter()
            .position(|(key, _)| *key == self.current)
            .unwrap_or(0);
        let focused = move_focus(ui, &ids);
        if self.take_focus {
            ui.memory_mut(|m| m.request_focus(ids[current]));
        }

        let mut body = Some(body);
        let mut pressed = None;
        for (index, (_, label)) in self.items.iter().enumerate() {
            let expanded = index == current && self.fold.open;
            let stop = index == current || focused == Some(index);
            let response = header(ui, ids[index], width, label, expanded, stop, self.nested);
            if response.clicked() {
                pressed = Some(index);
                response.request_focus();
            }
            focus_ring(ui, &response);
            if expanded && let Some(body) = body.take() {
                let content = section(ui, response.id, body);
                // egui keeps the last scroll request, and the focus may have
                // moved since the section was opened: what has it comes first.
                if self.fold.reveal && !scrolled_to_other_focus(ui, response.id) {
                    reveal(ui, response.rect.union(content));
                }
            }
        }

        let current = pressed.unwrap_or(current);
        let first_stop = ids
            .iter()
            .enumerate()
            .find(|(index, id)| *index == current || ui.memory(|m| m.has_focus(**id)))
            .map_or(ids[current], |(_, id)| *id);
        Shown {
            first_stop,
            pressed: pressed.map(|index| self.items[index].0),
        }
    }
}

/// Step between the headers while one has the focus. Returns the one that
/// has it now.
fn move_focus(ui: &Ui, ids: &[Id]) -> Option<usize> {
    let focused = ids.iter().position(|id| ui.memory(|m| m.has_focus(*id)))?;
    let last = ids.len() - 1;
    let mut target = focused;
    for (key, to) in [
        (Key::ArrowLeft, focused.saturating_sub(1)),
        (Key::ArrowUp, focused.saturating_sub(1)),
        (Key::ArrowRight, (focused + 1).min(last)),
        (Key::ArrowDown, (focused + 1).min(last)),
        (Key::Home, 0),
        (Key::End, last),
    ] {
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, key)) {
            ui.memory_mut(|m| m.move_focus(FocusDirection::None));
            target = to;
        }
    }
    if target != focused {
        ui.memory_mut(|m| m.request_focus(ids[target]));
    }
    Some(target)
}

/// A header as wide as the column: the fold's triangle and a label that
/// wraps. `stop` puts it in the Tab order.
fn header(
    ui: &mut Ui,
    id: Id,
    width: f32,
    label: &str,
    expanded: bool,
    stop: bool,
    nested: bool,
) -> Response {
    let icon = ui.spacing().icon_width;
    let indent = space::SM + icon + space::SM;
    let font = if nested {
        text::label(label)
    } else {
        RichText::new(label).font(text::semibold(text::MD))
    };
    let galley = WidgetText::from(font).into_galley(
        ui,
        Some(TextWrapMode::Wrap),
        (width - indent - space::SM).max(0.),
        TextStyle::Button,
    );
    let height = (galley.size().y + 2. * space::SM).max(size::CONTROL);
    let (_, rect) = ui.allocate_space(vec2(width, height));
    let sense = if stop { Sense::click() } else { Sense::CLICK };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| WidgetInfo::labeled(Role::DisclosureTriangle, ui.is_enabled(), label));
    ui.ctx()
        .accesskit_node_builder(id, |n| n.set_expanded(expanded));

    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() {
            DARK.hover
        } else if expanded {
            DARK.raised
        } else {
            DARK.surface
        };
        ui.painter().rect_filled(rect, radius::MD, fill);
        let triangle = Rect::from_center_size(
            pos2(rect.left() + space::SM + icon / 2., rect.center().y),
            egui::Vec2::splat(ui.spacing().icon_width_inner),
        );
        paint_default_icon(
            ui,
            if expanded { 1. } else { 0. },
            &response.clone().with_new_rect(triangle),
        );
        let ink = if expanded { DARK.strong } else { DARK.text };
        let at = pos2(rect.left() + indent, rect.center().y - galley.size().y / 2.);
        ui.painter()
            .galley_with_override_text_color(at, galley, ink);
    }
    response
}

/// The open section's content, set in from its header by a thin rule.
fn section(ui: &mut Ui, header: Id, body: impl FnOnce(&mut Ui)) -> Rect {
    let content = Frame::NONE
        .inner_margin(Margin {
            left: 12,
            right: 0,
            top: 4,
            bottom: 12,
        })
        .show(ui, |ui| {
            // Its widgets keep their identity when the list above changes.
            ui.scope_builder(UiBuilder::new().scope_id(header.with("content")), |ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                    n.set_role(Role::Region);
                    n.set_labelled_by(vec![header.accesskit_id()]);
                });
                ui.spacing_mut().item_spacing.y = space::SM;
                body(ui);
            });
        })
        .response
        .rect;
    ui.painter().vline(
        content.left() + space::XS,
        content.top()..=content.bottom() - space::SM,
        Stroke::new(stroke::HAIRLINE, DARK.border),
    );
    content
}

/// Scroll a newly opened section into view on the next frame. When it is
/// taller than the dock, its header stays at the top.
fn reveal(ui: &Ui, section: Rect) {
    let room = (ui.clip_rect().height() - 2. * size::CONTROL).max(size::CONTROL);
    let shown = section.with_max_y(section.bottom().min(section.top() + room));
    // Aim at the left edge only: a wide editor starts there.
    let shown = shown.with_max_x(shown.left());
    ui.scroll_to_rect(shown, None);
}
