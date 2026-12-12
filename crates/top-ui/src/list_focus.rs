// SPDX-License-Identifier: MPL-2.0
use egui::{FocusDirection, Id, Key, Modifiers, Response, ScrollArea, Ui, UiBuilder};
use std::{fmt::Debug, hash::Hash, ops::Range};

#[derive(Clone, Copy)]
pub(crate) struct GridLayout {
    pub columns: usize,
    pub tile: egui::Vec2,
    /// Horizontal gap between columns.
    pub gap: f32,
    /// Left offset that centres the row of columns in the viewport.
    pub inset: f32,
}

#[derive(Clone, Copy)]
enum Cells {
    Rows(f32),
    Grid(GridLayout),
}

impl Cells {
    fn columns(self) -> usize {
        match self {
            Self::Rows(_) => 1,
            Self::Grid(grid) => grid.columns,
        }
    }

    fn height(self) -> f32 {
        match self {
            Self::Rows(height) => height,
            Self::Grid(grid) => grid.tile.y,
        }
    }

    #[allow(clippy::cast_precision_loss)]
    fn positioned_rect(
        self,
        viewport: egui::Rect,
        top: f32,
        index: usize,
        stride: f32,
        kept: bool,
    ) -> Option<egui::Rect> {
        match self {
            Self::Grid(grid) => {
                let x = viewport.left()
                    + grid.inset
                    + (index % grid.columns) as f32 * (grid.tile.x + grid.gap);
                let y = top + (index / grid.columns) as f32 * stride;
                Some(egui::Rect::from_min_size(egui::pos2(x, y), grid.tile))
            }
            Self::Rows(height) if kept => Some(egui::Rect::from_min_size(
                egui::pos2(viewport.left(), top + index as f32 * stride),
                egui::vec2(viewport.width(), height),
            )),
            Self::Rows(_) => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum GridExit {
    Left,
    Right,
}

enum Navigation {
    Select(usize),
    Leave(usize, GridExit),
}

/// Remembers a row by its stable data key across filtering, scrolling and modal dialogs.
pub struct ListFocus<K> {
    row: Option<K>,
    widget: Option<Id>,
    reveal: bool,
    new_layout_offset: Option<f32>,
    viewport: Range<f32>,
    /// The list had the keyboard on its last frame with no modal above it.
    held: bool,
    /// A modal took the keyboard from the list, which takes it back afterwards.
    resume: bool,
}

impl<K> Default for ListFocus<K> {
    fn default() -> Self {
        Self {
            row: None,
            widget: None,
            reveal: false,
            new_layout_offset: None,
            viewport: 0.0..0.0,
            held: false,
            resume: false,
        }
    }
}

impl<K: Eq + Clone + Hash + Debug> ListFocus<K> {
    #[must_use]
    pub fn row(&self) -> Option<&K> {
        self.row.as_ref()
    }

    /// Reveal and focus this row on the next layout, even if it is offscreen.
    /// If filtering removed it, focus the first remaining row.
    pub fn request(&mut self, key: K) {
        self.row = Some(key);
        self.reveal = true;
    }

    /// Move the keyboard into the list at its remembered row, or at the first
    /// row if it has none or filtering removed it.
    pub fn enter(&mut self) {
        self.reveal = true;
    }

    /// Reveal the remembered row in a new layout, leaving focus in its current zone.
    pub(crate) fn scroll_to_selection(&mut self) {
        self.new_layout_offset = Some(self.viewport.start);
    }

    pub(crate) fn has_focus(&self, ui: &Ui) -> bool {
        self.widget.is_some_and(|id| ui.memory(|m| m.has_focus(id)))
    }

    pub(crate) fn keep_or_first(&mut self, rows: &[K]) {
        if self.row.as_ref().is_none_or(|key| !rows.contains(key)) {
            self.row = rows.first().cloned();
        }
    }

    pub(crate) fn take_focus_request(&mut self) -> bool {
        std::mem::take(&mut self.reveal)
    }

    /// Whether a row has the keyboard. A modal over the list takes it, and
    /// the list takes it back on its first frame with the modal gone.
    fn owns_keyboard(&mut self, ui: &Ui) -> bool {
        let (focused, covered) = ui.memory(|m| {
            (
                self.widget.is_some_and(|id| m.has_focus(id)),
                !m.is_above_modal_layer(ui.layer_id()),
            )
        });
        if covered {
            self.resume |= self.held;
        } else {
            self.reveal |= self.resume;
            self.resume = false;
            self.held = focused;
        }
        focused && !covered
    }

    /// Takes the collection's keys from this frame's input.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn navigate(
        &self,
        ui: &Ui,
        from: usize,
        last: usize,
        stride: f32,
        cells: Cells,
    ) -> Option<Navigation> {
        let columns = cells.columns();
        let grid = matches!(cells, Cells::Grid(_));
        let page = (((self.viewport.end - self.viewport.start) / stride) as usize).max(1);
        ui.input_mut(|input| {
            let mut next = from;
            let mut moved = false;
            let mut leave = None;
            input.events.retain(|event| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                    ..
                } = event
                else {
                    return true;
                };
                if leave.is_some() {
                    return true;
                }
                next = match key {
                    Key::ArrowUp => next.checked_sub(columns).unwrap_or(next),
                    Key::ArrowDown if next / columns < last / columns => (next + columns).min(last),
                    Key::ArrowDown => next,
                    Key::ArrowLeft if grid && next.is_multiple_of(columns) => {
                        leave = Some(GridExit::Left);
                        next
                    }
                    Key::ArrowLeft if grid => next - 1,
                    Key::ArrowRight if grid && (next + 1).is_multiple_of(columns) => {
                        leave = Some(GridExit::Right);
                        next
                    }
                    Key::ArrowRight if grid => (next + 1).min(last),
                    Key::PageUp => (next / columns).saturating_sub(page) * columns + next % columns,
                    Key::PageDown => {
                        let destination = (next / columns).saturating_add(page).min(last / columns);
                        (destination * columns + next % columns).min(last)
                    }
                    Key::Home => 0,
                    Key::End => last,
                    _ => return true,
                };
                moved = true;
                false
            });
            if let Some(edge) = leave {
                Some(Navigation::Leave(next, edge))
            } else {
                moved.then_some(Navigation::Select(next))
            }
        })
    }

    /// Lay out only the visible rows. Each callback draws one fixed-height focusable widget.
    ///
    /// The focused row keeps the keyboard when it is scrolled out of view,
    /// and gets it back when a modal that opened over the list has closed,
    /// whichever way it closed.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        area: ScrollArea,
        rows: &[K],
        height: f32,
        mut draw: impl FnMut(&mut Ui, &K) -> Response,
    ) {
        self.show_rows(ui, area, rows, height, false, |ui, key, _, _| draw(ui, key));
    }

    /// Also supplies the position and whether a row is the list's Tab stop.
    pub(crate) fn show_rows(
        &mut self,
        ui: &mut Ui,
        area: ScrollArea,
        rows: &[K],
        height: f32,
        keep_tab_stop: bool,
        draw: impl FnMut(&mut Ui, &K, usize, bool) -> Response,
    ) {
        self.show_cells(ui, area, rows, Cells::Rows(height), keep_tab_stop, draw);
    }

    /// Virtualize shelves of tiles, reporting navigation out of either edge.
    pub(crate) fn show_grid(
        &mut self,
        ui: &mut Ui,
        area: ScrollArea,
        games: &[K],
        grid: GridLayout,
        draw: impl FnMut(&mut Ui, &K, usize, bool) -> Response,
    ) -> Option<GridExit> {
        self.show_cells(ui, area, games, Cells::Grid(grid), true, draw)
    }

    fn choose_cell(
        &mut self,
        ui: &Ui,
        rows: &[K],
        cells: Cells,
        stride: f32,
        owns_focus: bool,
    ) -> (Option<usize>, Option<GridExit>) {
        let mut index = self
            .row
            .as_ref()
            .and_then(|key| rows.iter().position(|k| k == key));
        if index.is_none() {
            // A row that filtering hid stays remembered until another row
            // takes the keyboard, so clearing the filter brings it back.
            // Meanwhile the first row stands in for it.
            if owns_focus || self.row.is_none() {
                self.row = rows.first().cloned();
            }
            index = (!rows.is_empty()).then_some(0);
            self.reveal |= owns_focus;
        }
        let mut exit = None;
        if let Some(i) = index
            && owns_focus
            && let Some(navigation) = self.navigate(ui, i, rows.len() - 1, stride, cells)
        {
            // egui queued a spatial focus move before widget layout.
            ui.memory_mut(|m| m.move_focus(FocusDirection::None));
            match navigation {
                Navigation::Select(next) if next != i || !matches!(cells, Cells::Grid(_)) => {
                    self.request(rows[next].clone());
                    index = Some(next);
                }
                Navigation::Select(_) => {}
                Navigation::Leave(next, edge) => {
                    exit = Some(edge);
                    if next != i {
                        self.row = Some(rows[next].clone());
                        self.scroll_to_selection();
                        index = Some(next);
                    }
                }
            }
        }
        (index, exit)
    }

    #[allow(clippy::cast_precision_loss)]
    fn show_cells(
        &mut self,
        ui: &mut Ui,
        mut area: ScrollArea,
        rows: &[K],
        cells: Cells,
        keep_tab_stop: bool,
        mut draw: impl FnMut(&mut Ui, &K, usize, bool) -> Response,
    ) -> Option<GridExit> {
        let owns_focus = self.owns_keyboard(ui);
        let height = cells.height();
        let columns = cells.columns();
        let stride = height + ui.spacing().item_spacing.y;
        let (index, exit) = self.choose_cell(ui, rows, cells, stride, owns_focus);
        let new_layout_offset = self.new_layout_offset.take();
        if (self.reveal || new_layout_offset.is_some())
            && let Some(i) = index
        {
            let top = (i / columns) as f32 * stride;
            let viewport_height = if new_layout_offset.is_some() {
                ui.available_height()
            } else {
                self.viewport.end - self.viewport.start
            };
            // Keep the row entirely in the viewport (show_rows includes an overscan row).
            let offset = new_layout_offset
                .unwrap_or(self.viewport.start)
                .clamp(top - (viewport_height - height).max(0.0), top);
            area = area.vertical_scroll_offset(offset);
        }
        let output = area.animated(false).show_rows(
            ui,
            height,
            rows.len().div_ceil(columns),
            |ui, shelves| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                    n.set_role(egui::Role::List);
                    n.set_size_of_set(rows.len());
                });
                // Keep the remembered row registered even when scrolled out.
                // It can receive Tab, and its tree position follows list order.
                let content_top = ui.max_rect().top() - shelves.start as f32 * stride;
                let visible = shelves.start * columns..(shelves.end * columns).min(rows.len());
                let kept = index.filter(|i| (owns_focus || keep_tab_stop) && !visible.contains(i));
                let before = kept.filter(|&i| i < visible.start);
                let after = kept.filter(|&i| i >= visible.end);
                for i in before.into_iter().chain(visible).chain(after) {
                    let key = &rows[i];
                    let builder = UiBuilder::new().scope_id(ui.make_persistent_id(key));
                    let position = cells.positioned_rect(
                        ui.max_rect(),
                        content_top,
                        i,
                        stride,
                        kept == Some(i),
                    );
                    let mut draw_row = |ui: &mut Ui| {
                        ui.ctx().accesskit_node_builder(ui.unique_id(), |n| {
                            n.set_role(egui::Role::ListItem);
                            n.set_position_in_set(i);
                        });
                        draw(ui, key, i, index == Some(i))
                    };
                    let res = if let Some(position) = position {
                        draw_row(&mut ui.new_child(builder.max_rect(position)))
                    } else {
                        ui.scope_builder(builder, draw_row).inner
                    };
                    if self.reveal && index == Some(i) {
                        res.request_focus();
                        self.reveal = false;
                        ui.ctx().request_repaint();
                    } else if kept == Some(i) && res.gained_focus() {
                        self.reveal = true;
                        ui.ctx().request_repaint();
                    }
                    if res.has_focus() || res.clicked() {
                        self.row = Some(key.clone());
                        self.widget = Some(res.id);
                    }
                }
            },
        );
        self.viewport = output.state.clamped_offset().y
            ..output.state.clamped_offset().y + output.inner_rect.height();
        if rows.is_empty() {
            self.widget = None;
            self.reveal = false;
        }
        exit
    }
}
