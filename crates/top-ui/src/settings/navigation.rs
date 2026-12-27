// SPDX-License-Identifier: MPL-2.0
//! The two vertical lists share a rail so a system's categories never take
//! a second column away from the editor. Each list has one Tab stop.

use super::{BTreeMap, OpenSettings, Page, SettingsModel, SettingsTab, System, focus_ring};
use crate::design::{size, space};
use egui::{
    Align, Button, FocusDirection, Id, Key, Layout, Modifiers, Role, ScrollArea, Sense, Ui,
    accesskit::Orientation, vec2,
};
use top_i18n::t;

impl OpenSettings {
    pub(super) fn hosted_game(&self, model: &SettingsModel<'_>) -> bool {
        model.game_system.is_none()
            && (!model.options.schema().is_empty() || matches!(self.session, Some((_, _, None))))
    }

    pub(super) fn navigation(
        &mut self,
        ui: &mut Ui,
        model: &SettingsModel<'_>,
        last_system_tabs: &mut BTreeMap<System, SettingsTab>,
        last_tab: &mut SettingsTab,
    ) {
        let pages = self.available_pages(model);
        if pages.is_empty() {
            self.nav = None;
            self.category_nav = None;
            return;
        }
        let system = match self.page {
            Page::System(system) => Some(system),
            Page::Game if !self.hosted_game(model) => {
                Some(model.game_system.unwrap_or(System::MegaDrive))
            }
            _ => None,
        };
        let tabs: Vec<_> = system
            .into_iter()
            .flat_map(|_| self.available_tabs(model))
            .map(|tab| (tab, tab.display_label()))
            .collect();
        let width = (ui.available_width() * 0.32).min(168.);
        let height = ui.available_height();
        ui.allocate_ui_with_layout(vec2(width, height), Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = space::XS;
            let first = self.first_pass && !ui.is_sizing_pass();
            // Keep the categories visible even at the end of a long system list.
            let reserve = if tabs.is_empty() {
                0.
            } else {
                tabs.iter()
                    .fold(space::LG, |sum, _| sum + size::CONTROL + space::XS)
                    .min(height * 0.5)
            };
            let entering_system = !tabs.is_empty() && self.category_nav.is_none();
            let page = ScrollArea::vertical()
                .id_salt("settings pages")
                .max_height(height - reserve)
                .min_scrolled_height(0.)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    tab_list(
                        ui,
                        t!("settings-title"),
                        &pages,
                        self.page,
                        &mut self.nav,
                        first || entering_system,
                        first && self.page != Page::Game,
                    )
                })
                .inner;
            if first && self.page != Page::Game {
                self.first_pass = false;
            }
            // The host supplies the new page's schema on the next pass.
            if page != self.page || tabs.is_empty() {
                self.category_nav = None;
                self.select_page(page, last_system_tabs);
                return;
            }
            let Some(system) = system else { return };
            ui.separator();
            let tab = ScrollArea::vertical()
                .id_salt(("settings categories", self.page))
                .min_scrolled_height(0.)
                .show(ui, |ui| {
                    tab_list(
                        ui,
                        t!("settings-system-tabs", system = system.info().short),
                        &tabs,
                        self.tab,
                        &mut self.category_nav,
                        first || entering_system,
                        first && self.page == Page::Game,
                    )
                })
                .inner;
            if first {
                self.first_pass = false;
            }
            if self.tab != tab {
                self.controls.leave();
                self.tab = tab;
                self.focus_bios = false;
                *last_tab = tab;
                if self.game().is_none() {
                    last_system_tabs.insert(system, tab);
                }
            }
        });
        ui.separator();
    }
}

/// The caller supplies a nonempty list. A newly unavailable selection
/// falls back to its first item.
fn tab_list<T: Copy + Eq>(
    ui: &mut Ui,
    label: String,
    items: &[(T, String)],
    selected: T,
    focus: &mut Option<Id>,
    reveal: bool,
    take_focus: bool,
) -> T {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
        n.set_role(Role::TabList);
        n.set_orientation(Orientation::Vertical);
        n.set_label(label);
    });
    let current = items
        .iter()
        .position(|(key, _)| *key == selected)
        .unwrap_or(0);
    let mut target = current;
    let mut moved = false;
    if focus.is_some_and(|id| ui.memory(|m| m.has_focus(id))) {
        let last = items.len() - 1;
        for (key, to) in [
            (Key::ArrowLeft, current.saturating_sub(1)),
            (Key::ArrowUp, current.saturating_sub(1)),
            (Key::ArrowRight, (current + 1).min(last)),
            (Key::ArrowDown, (current + 1).min(last)),
            (Key::Home, 0),
            (Key::End, last),
        ] {
            if ui.input_mut(|input| input.consume_key(Modifiers::NONE, key)) {
                ui.memory_mut(|m| m.move_focus(FocusDirection::None));
                target = to;
                moved = true;
            }
        }
    }
    let mut choice = items[target].0;
    let mut clicked = None;
    for (index, (key, label)) in items.iter().enumerate() {
        let active = index == target;
        let response = ui.add(
            Button::new(label.as_str())
                .wrap()
                .min_size(vec2(ui.available_width(), size::CONTROL))
                .frame_when_inactive(active)
                .selected(active)
                .sense(if active { Sense::click() } else { Sense::CLICK }),
        );
        ui.ctx().accesskit_node_builder(response.id, |n| {
            n.set_role(Role::Tab);
            n.set_selected(active);
        });
        if active {
            *focus = Some(response.id);
        }
        // A later click replaces any scroll target from a simultaneous key.
        let click = response.clicked();
        if click || (active && clicked.is_none()) {
            if reveal || moved {
                response.scroll_to_me(None);
            }
            if click || moved || take_focus {
                response.request_focus();
            }
        }
        if click {
            clicked = Some(response.id);
            choice = *key;
        }
        focus_ring(ui, &response);
    }
    // The old tab can come after the clicked one. Commit the new focus
    // before the next input event, even if it arrives before a repaint.
    if let Some(id) = clicked
        && let Some(previous) = focus.replace(id)
        && previous != id
    {
        ui.ctx()
            .accesskit_node_builder(previous, |n| n.set_selected(false));
        ui.ctx()
            .accesskit_node_builder(id, |n| n.set_selected(true));
    }
    if choice != selected {
        ui.ctx().request_repaint();
    }
    choice
}
