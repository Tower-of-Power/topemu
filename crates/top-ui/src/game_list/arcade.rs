// SPDX-License-Identifier: MPL-2.0
//! Arcade cabinet filters and the table's expandable set families.
use super::{Column, Entry, Game, GameId, GameList, LibraryView, System, ViewMode};
use crate::design::{self, DARK};
use egui::{Align2, Id, Rect, Sense, Ui, vec2};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use top_i18n::t;

pub(super) fn board(game: &Game) -> Option<&'static str> {
    if game.catalogue_system != System::Arcade {
        return None;
    }
    if game.details.neogeo.is_some() {
        return Some("arcade-board-mvs");
    }
    Some(match game.details.arcade_board.as_deref()? {
        "cps1" => "arcade-board-cps1",
        "cps2" => "arcade-board-cps2",
        "cps3" => "arcade-board-cps3",
        "system32" => "arcade-board-system32",
        "model1" => "arcade-board-model1",
        "midway_y_unit" => "arcade-board-midway-y-unit",
        "midway_t_unit" => "arcade-board-midway-t-unit",
        "midway_wolf_unit" => "arcade-board-midway-wolf-unit",
        "frogger" => "arcade-board-frogger",
        "irem_m52" => "arcade-board-irem-m52",
        "atomiswave" => "arcade-board-atomiswave",
        "naomi" => "arcade-board-naomi",
        "atari_system2" => "arcade-board-atari-system2",
        "psikyo_sh2" => "arcade-board-psikyo-sh2",
        "zn1_capcom" => "arcade-board-zn1-capcom",
        _ => return None,
    })
}

pub(super) fn indent(view: &LibraryView, column: Column, child: bool) -> f32 {
    match (view.system, column, child) {
        (System::Arcade, Column::Title, true) => 44.,
        (System::Arcade, Column::Title, false) => 20.,
        _ => 0.,
    }
}

pub(super) fn label(view: &LibraryView, column: Column) -> String {
    match (view.system, column) {
        (System::Arcade, Column::Title) => t!("arcade-column-name"),
        (System::Arcade, Column::HeaderName) => t!("arcade-column-set"),
        _ => column.label(),
    }
}

impl GameList {
    pub(super) fn select_board(&mut self, board: &'static str) {
        self.sidebar.board = Some(board);
        self.sidebar.boards_open = true;
        self.view.system = System::Arcade;
        self.changed = true;
        self.refresh();
        self.focus.keep_or_first(&self.rows);
    }

    pub(super) fn arcade_table(&self) -> bool {
        self.filter.system == System::Arcade
            && !self.filter.recently_played
            && self.view.mode != ViewMode::Grid
    }
}

#[derive(Default)]
pub(super) struct Tree {
    open: BTreeSet<GameId>,
    parents: BTreeSet<GameId>,
    children: BTreeSet<GameId>,
    pub active: bool,
}

impl Tree {
    /// Start with the filtered and sorted rows. Both generations retain
    /// that ordering. A missing or filtered parent leaves its child at root.
    pub fn rebuild(
        &mut self,
        entries: &HashMap<GameId, Entry>,
        rows: &mut Vec<GameId>,
        active: bool,
        searching: bool,
    ) {
        self.active = active;
        self.parents.clear();
        self.children.clear();
        if !active || searching {
            return;
        }
        let mut roots = BTreeMap::new();
        for &id in rows.as_slice() {
            let details = &entries[&id].game.details;
            if details.parent_set.is_none()
                && let Some(code) = &details.code
            {
                roots.entry(code).or_insert(id);
            }
        }
        let mut children = BTreeMap::<GameId, Vec<GameId>>::new();
        for &id in rows.as_slice() {
            let details = &entries[&id].game.details;
            if let Some(&parent) = details.parent_set.as_ref().and_then(|code| roots.get(code)) {
                children.entry(parent).or_default().push(id);
                self.parents.insert(parent);
                self.children.insert(id);
            }
        }
        let sorted = std::mem::take(rows);
        for id in sorted {
            if !self.children.contains(&id) {
                rows.push(id);
                if self.open.contains(&id)
                    && let Some(group) = children.remove(&id)
                {
                    rows.extend(group);
                }
            }
        }
    }

    pub fn toggle(&mut self, id: GameId) {
        if !self.open.remove(&id) {
            self.open.insert(id);
        }
    }

    pub fn child(&self, id: GameId) -> bool {
        self.children.contains(&id)
    }

    pub fn disclosure(&self, ui: &mut Ui, game: &Game, response: &egui::Response) -> bool {
        if !self.parents.contains(&game.id) {
            return false;
        }
        let expanded = self.open.contains(&game.id);
        let hit = Rect::from_min_size(response.rect.min, vec2(24., response.rect.height()));
        disclosure(ui, hit, response.id.with("children"), expanded, &game.title)
    }

    // Consume a tree action before the collection's left/right pane shortcuts.
    pub fn toggle_key(&self, ui: &Ui, id: GameId) -> bool {
        if !self.parents.contains(&id) {
            return false;
        }
        let key = if self.open.contains(&id) {
            egui::Key::ArrowLeft
        } else {
            egui::Key::ArrowRight
        };
        ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, key))
    }
}

pub(super) fn disclosure(ui: &mut Ui, rect: Rect, id: Id, open: bool, name: &str) -> bool {
    let response = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let at = rect.center();
    let ink = if response.hovered() {
        DARK.strong
    } else {
        DARK.muted
    };
    let points = if open {
        [vec2(-4., -2.), vec2(0., 2.), vec2(4., -2.)]
    } else {
        [vec2(-2., -4.), vec2(2., 0.), vec2(-2., 4.)]
    };
    ui.painter()
        .line(points.map(|v| at + v).to_vec(), egui::Stroke::new(1.6, ink));
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_role(egui::Role::Button);
        node.set_label(name.to_owned());
        node.set_expanded(open);
    });
    design::focus_ring(ui, &response);
    response.clicked()
}

pub(super) fn board_row(
    ui: &mut Ui,
    id: Id,
    board: &str,
    count: usize,
    active: bool,
    tab: bool,
) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::hover());
    let rect = rect.shrink2(vec2(design::space::SM, 0.));
    let name = t!(board);
    let label = t!("library-system-row", system = &name, count = count);
    let response = super::systems::control(ui, rect, id, tab, &label, Some(active));
    let painter = ui.painter();
    if active || response.hovered() {
        painter.rect_filled(
            rect,
            design::radius::MD,
            if active {
                DARK.accent_subtle
            } else {
                DARK.hover
            },
        );
    }
    let ink = match (active, count) {
        (_, 0) => DARK.muted,
        (true, _) => DARK.accent_text,
        (false, _) => DARK.text,
    };
    let number = painter.text(
        rect.right_center() - vec2(design::space::LG, 0.),
        Align2::RIGHT_CENTER,
        count.to_string(),
        design::text::regular(design::text::SM),
        DARK.muted,
    );
    let mut label = rect;
    label.min.x += 52.;
    label.max.x = number.left() - design::space::MD;
    crate::i18n::paint_text(
        &painter.with_clip_rect(label.intersect(ui.clip_rect())),
        label.left_center(),
        Align2::LEFT_CENTER,
        name,
        design::text::regular(design::text::BASE),
        ink,
    );
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    design::focus_ring(ui, &response);
    response.clicked() || (response.has_focus() && !active)
}
