// SPDX-License-Identifier: MPL-2.0
use std::collections::BTreeSet;

use egui::{
    Id, Key, Popup, PopupCloseBehavior, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo,
};

use top_i18n::t;

use super::{Compat, DatabaseGame};
use crate::design::{self, Button, Chip, Tone, radius, space, text};

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum Filter {
    Region(String),
    State(Compat),
    Hacks,
    Cheats,
    Saves,
}

impl Filter {
    /// The filter's name: a region as the catalogue spells it (data, not
    /// translated), or a catalogue message.
    fn label(&self) -> String {
        match self {
            Self::Region(region) => region.clone(),
            Self::State(state) => state.name(),
            Self::Hacks => t!("library-filter-hacks"),
            Self::Cheats => t!("library-filter-cheats"),
            Self::Saves => t!("library-filter-saves"),
        }
    }
}

#[derive(Default)]
pub(super) struct Filters(Vec<Filter>);

impl Filters {
    pub fn active(&self) -> bool {
        !self.0.is_empty()
    }

    pub fn admits(
        &self,
        local_regions: Option<&str>,
        state: Option<Compat>,
        remote: Option<&DatabaseGame>,
        has_saves: bool,
    ) -> bool {
        if self.0.is_empty() {
            return true;
        }
        let compatibility = remote.and_then(|record| record.compatibility.as_ref());
        let mut region_match = None;
        let mut state_match = None;
        for filter in &self.0 {
            match filter {
                Filter::Region(name) => {
                    let has = local_regions
                        .is_some_and(|local| local.split(", ").any(|r| r == name))
                        || compatibility.is_some_and(|record| {
                            record.regions.iter().any(|r| region_name(r) == name)
                        });
                    region_match = Some(region_match.unwrap_or(false) || has);
                }
                Filter::State(wanted) => {
                    state_match = Some(state_match.unwrap_or(false) || state == Some(*wanted));
                }
                Filter::Hacks if remote.is_none_or(|record| record.hacks.is_empty()) => {
                    return false;
                }
                Filter::Cheats if remote.is_none_or(|record| record.cheats.is_empty()) => {
                    return false;
                }
                Filter::Saves if !has_saves => return false,
                _ => {}
            }
        }
        region_match.unwrap_or(true) && state_match.unwrap_or(true)
    }

    fn menu_width_for(ui: &Ui, title: &str, compact: bool) -> f32 {
        let label_width = ui
            .painter()
            .layout_no_wrap(
                title.to_owned(),
                text::semibold(text::BASE),
                design::DARK.text,
            )
            .size()
            .x;
        if compact {
            label_width + 2. * space::MD
        } else {
            (label_width + 2. * (space::XL - 2.)).max(72.)
        }
    }

    pub(super) fn max_menu_width(ui: &Ui, compact: bool) -> f32 {
        Self::menu_width_for(ui, &t!("library-filters-count", count = 99), compact)
    }

    fn menu_title(&self) -> String {
        if self.active() {
            t!("library-filters-count", count = self.0.len())
        } else {
            t!("library-filters")
        }
    }

    pub fn menu(&mut self, ui: &mut Ui, id: Id, regions: &BTreeSet<String>, compact: bool) -> bool {
        let title = self.menu_title();
        let width = Self::menu_width_for(ui, &title, compact);
        // A scoped child preserves the trigger ID when Sort appears, but
        // its contents cannot wrap within the parent's current row.
        if ui.max_rect().right() - ui.cursor().min.x < width {
            ui.end_row();
        }
        let trigger = ui
            .scope_builder(UiBuilder::new().scope_id(id), |ui| {
                let mut button = Button::secondary(&title).min_width(width);
                if compact {
                    button = button.compact();
                }
                ui.add(button)
            })
            .inner;
        if self.active() && !trigger.has_focus() {
            ui.painter().rect_stroke(
                trigger.rect,
                radius::MD,
                egui::Stroke::new(design::stroke::HAIRLINE, design::DARK.accent_text),
                egui::StrokeKind::Inside,
            );
        }
        if trigger.clicked() {
            trigger.request_focus();
        }
        let popup = Popup::menu(&trigger);
        let id = popup.get_id();
        let was_open = Popup::is_id_open(ui.ctx(), id);
        let changed = popup
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .style(design::menu_style)
            .show(|ui| {
                ScrollArea::vertical()
                    .max_height(ui.ctx().content_rect().height() * 0.8)
                    .show(ui, |ui| self.menu_items(ui, trigger.id, regions))
                    .inner
            })
            .is_some_and(|response| response.inner);
        if was_open
            && !Popup::is_id_open(ui.ctx(), id)
            && ui.input(|input| input.key_pressed(Key::Escape))
        {
            trigger.request_focus();
        }
        changed
    }

    fn menu_items(&mut self, ui: &mut Ui, trigger: Id, regions: &BTreeSet<String>) -> bool {
        design::menu_body(ui, |ui| {
            let enter = !ui.is_sizing_pass()
                && ui.memory(|memory| memory.focused().is_none_or(|focused| focused == trigger));
            let mut first = enter;
            let mut changed = false;
            // Each group accepts several values. Different groups narrow the result together.
            let mut item = |ui: &mut Ui, filter: Filter| {
                let mut selected = self.0.contains(&filter);
                let response = ui
                    .push_id(&filter, |ui| {
                        if std::mem::take(&mut first) {
                            ui.memory_mut(|memory| memory.request_focus(ui.next_auto_id()));
                        }
                        let response = ui.checkbox(&mut selected, filter.label());
                        design::focus_ring(ui, &response);
                        crate::settings::keep_in_view(ui, &response);
                        response
                    })
                    .inner;
                if response.changed() {
                    if selected {
                        self.0.push(filter);
                    } else {
                        self.0.retain(|active| *active != filter);
                    }
                    changed = true;
                }
            };
            if !regions.is_empty() {
                ui.label(design::text::label(t!("library-filters-region")));
                for region in regions {
                    item(ui, Filter::Region(region.clone()));
                }
                ui.separator();
            }
            ui.label(design::text::label(t!("library-filters-compatibility")));
            for state in Compat::ALL {
                item(ui, Filter::State(state));
            }
            ui.separator();
            for filter in [Filter::Hacks, Filter::Cheats, Filter::Saves] {
                item(ui, filter);
            }
            changed
        })
    }

    /// Returns whether a chip was removed and whether focus should enter
    /// the collection on this pass.
    pub fn chips(&mut self, ui: &mut Ui) -> (bool, bool) {
        if !self.active() {
            return (false, false);
        }
        let root = ui.make_persistent_id("library active filters");
        let removed = ui
            .horizontal_wrapped(|ui| {
                let mut removed = None;
                for (index, filter) in self.0.iter().enumerate() {
                    let words = format!("{} ×", filter.label());
                    let chip = Chip::new(&words, Tone::Accent).layout(ui.painter());
                    let (rect, _) = ui.allocate_exact_size(chip.size(), Sense::hover());
                    let response = ui.interact(rect, root.with(filter), Sense::click());
                    response.widget_info(|| {
                        WidgetInfo::labeled(
                            Role::Button,
                            true,
                            t!("library-filter-remove", filter = filter.label()),
                        )
                    });
                    chip.paint(ui.painter(), rect.left_center());
                    design::focus_ring_at_if(ui, &response, rect, radius::FULL);
                    if response.clicked() {
                        removed = Some(index);
                    }
                }
                removed
            })
            .inner;
        if let Some(index) = removed {
            self.0.remove(index);
            if let Some(filter) = self.0.get(index) {
                ui.memory_mut(|memory| memory.request_focus(root.with(filter)));
                return (true, false);
            }
            return (true, true);
        }
        (false, false)
    }
}

/// Published region keys and cartridge header display names share options.
pub(super) fn region_name(region: &str) -> &str {
    match region {
        "jp" | "japan" => "Japan",
        "us" | "usa" => "USA",
        "eu" | "europe" => "Europe",
        "world" => "World",
        "asia" => "Asia",
        "brazil" => "Brazil",
        "korea" => "Korea",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_list::{Compatibility, GameCheat};

    #[test]
    fn library_facets_combine_groups_and_admit_untested_without_a_record() {
        let filters = Filters(vec![
            Filter::Region("Japan".into()),
            Filter::Region("USA".into()),
            Filter::State(Compat::Playable),
            Filter::State(Compat::Untested),
            Filter::Cheats,
        ]);
        let data = DatabaseGame {
            compatibility: Some(Compatibility {
                state: Compat::Playable,
                regions: vec!["japan".into()],
                ..Default::default()
            }),
            cheats: vec![GameCheat {
                name: "Jump".into(),
                kind: "ram".into(),
                codes: vec!["000000:00".into()],
            }],
            ..Default::default()
        };
        assert!(filters.admits(None, Some(Compat::Playable), Some(&data), false));
        assert!(!filters.admits(Some("USA"), Some(Compat::Untested), None, false));
        let untested = Filters(vec![Filter::State(Compat::Untested)]);
        assert!(untested.admits(None, Some(Compat::Untested), None, false));
        assert!(!untested.admits(None, None, None, false));
        assert!(!Filters(vec![Filter::Saves]).admits(
            None,
            Some(Compat::Playable),
            Some(&data),
            false
        ));
    }
}
