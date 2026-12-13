// SPDX-License-Identifier: MPL-2.0
use egui::{
    Align2, Color32, Event, EventFilter, FontId, Frame, Id, Key, Layout, Rect, Response, Role,
    ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use std::time::Instant;
use top_music::{CHANNELS, Instrument, Note};

use super::{Action, CHANNEL_NAMES, Edit, Field, Music, Play, Position, Replace, TreeRow, edit};
use crate::design::{self, Button, DARK, Toggle, space, text};

const ROW: f32 = 22.;
const INDEX: f32 = 34.;
const GLYPH: f32 = 7.3;
const PAD: f32 = 8.;
const FONT: f32 = 12.;

#[derive(Default, Debug)]
pub struct LayoutCount {
    pub pattern_rows: usize,
    pub order_rows: usize,
}

impl Music {
    /// Draw the scene. The counts measure the rows actually submitted to egui.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        now: Instant,
        keypad_octave: i8,
        choosing_file: bool,
    ) -> LayoutCount {
        self.autosave(now, false);
        if let Some(deadline) = self.project.deadline {
            ui.request_repaint_after(deadline.saturating_duration_since(now));
        }
        let mut count = LayoutCount::default();
        egui::CentralPanel::default().show(ui, |ui| {
            let enabled = self.prompt.is_none() && !choosing_file;
            ui.add_enabled_ui(enabled, |ui| {
                self.keyboard(ui, now, keypad_octave);
                self.toolbar(ui, now);
                ui.add_space(space::SM);
                count = self.workspace(ui, now);
                self.status_strip(ui);
            });
        });
        self.prompts(ui, now);
        if !self.actions.is_empty() {
            ui.request_repaint();
        }
        count
    }

    fn toolbar(&mut self, ui: &mut Ui, now: Instant) {
        ui.horizontal_wrapped(|ui| {
            if ui.add(Button::ghost("‹ Library").small()).clicked() {
                self.actions.push(Action::Library);
            }
            ui.separator();
            ui.label(
                egui::RichText::new(format!(
                    "{}{}",
                    self.suggested_name(),
                    if self.project.dirty { " *" } else { "" },
                ))
                .font(text::semibold(text::BASE)),
            );
            ui.separator();
            for label in ["New", "Open…", "Save", "Save As…"] {
                if ui.add(Button::ghost(label).small()).clicked() {
                    match label {
                        "New" => self.replace(Replace::New, now),
                        "Open…" => self.replace(Replace::Open, now),
                        "Save" if self.project.path.is_some() => {
                            let path = self.project.path.clone().unwrap();
                            self.save_as(path);
                        }
                        _ => self.actions.push(Action::SaveAs),
                    }
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (label, action) in [
                ("Play Song", Action::Play(Play::Song)),
                ("Play Pattern", Action::Play(Play::Pattern)),
                ("Play from Cursor", Action::Play(Play::Cursor)),
                ("Stop", Action::Stop),
            ] {
                if ui.add(Button::secondary(label).small()).clicked() {
                    self.actions.push(action);
                }
            }
            if ui.add(Toggle::new(&mut self.looping, "Loop")).changed() {
                self.actions.push(Action::Loop(self.looping));
            }
            ui.add(Toggle::new(&mut self.follow, "Follow"));
            ui.separator();
            if ui
                .add(Button::ghost("−").small())
                .on_hover_text("Lower octave (keypad /)")
                .clicked()
            {
                self.octave = self.octave.saturating_sub(1);
            }
            ui.label(format!("Octave {}", self.octave));
            if ui
                .add(Button::ghost("+").small())
                .on_hover_text("Raise octave (keypad *)")
                .clicked()
            {
                self.octave = (self.octave + 1).min(9);
            }
            ui.label("Step");
            ui.add(egui::DragValue::new(&mut self.step).range(0..=16));
            ui.add(Toggle::new(&mut self.record, "Edit"));
        });
    }

    fn workspace(&mut self, ui: &mut Ui, now: Instant) -> LayoutCount {
        let area = ui.available_rect_before_wrap();
        let height = (area.height() - 34.).max(100.);
        let width = area.width();
        let tree = if width >= 820. { 159. } else { 124. };
        let inspector = if width >= 820. { 162. } else { 105. };
        let orders_height = (height * 0.30).clamp(74., 187.);
        let pattern_height = (height - orders_height - space::SM).max(25.);
        let center_width = (width - tree - inspector - 2. * space::SM).max(80.);
        let left = area.min;
        let center = left + vec2(tree + space::SM, 0.);
        let right = center + vec2(center_width + space::SM, 0.);
        region(
            ui,
            "project",
            Rect::from_min_size(left, vec2(tree, pattern_height)),
            |ui| self.project_tree(ui),
        );
        let pattern_rows = region(
            ui,
            "pattern",
            Rect::from_min_size(center, vec2(center_width, pattern_height)),
            |ui| self.pattern(ui),
        );
        region(
            ui,
            "inspector",
            Rect::from_min_size(right, vec2(inspector, pattern_height)),
            |ui| {
                Frame::new()
                    .fill(DARK.surface)
                    .inner_margin(space::MD)
                    .show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        heading(ui, "Inspector");
                        if let Some(id) = self.selected_instrument() {
                            ui.label(format!("Instrument {:02X}", id.0));
                        }
                        ui.label(
                            egui::RichText::new("Instrument editing in M14-7").color(DARK.muted),
                        );
                    });
            },
        );
        let orders = Rect::from_min_size(
            left + vec2(0., pattern_height + space::SM),
            vec2(width, orders_height),
        );
        let order_rows = region(ui, "orders", orders, |ui| self.orders(ui, now));
        ui.advance_cursor_after_rect(Rect::from_min_max(left, orders.max));
        LayoutCount {
            pattern_rows,
            order_rows,
        }
    }

    fn project_tree(&mut self, ui: &mut Ui) {
        Frame::new()
            .fill(DARK.surface)
            .inner_margin(space::MD)
            .show(ui, |ui| {
                heading(ui, "Project");
                let song = &self.project.song;
                let keys: Vec<_> = (0..song.subsongs.len())
                    .map(TreeRow::Subsong)
                    .chain([TreeRow::Instruments])
                    .chain(song.instruments.keys().copied().map(TreeRow::Instrument))
                    .chain([TreeRow::Samples])
                    .chain(song.samples.keys().copied().map(TreeRow::Sample))
                    .collect();
                let mut select = None;
                self.tree.show_rows(
                    ui,
                    ScrollArea::vertical()
                        .id_salt("tree")
                        .auto_shrink([false; 2]),
                    &keys,
                    ROW,
                    true,
                    |ui, row, _, tab| {
                        let label = match row {
                            TreeRow::Subsong(index) => format!("Subsong {:02X}", index + 1),
                            TreeRow::Instruments => "Instruments".to_owned(),
                            TreeRow::Instrument(id) => {
                                let kind = match song.instruments[id] {
                                    Instrument::Fm(_) => "FM",
                                    Instrument::Psg(_) => "PSG",
                                    Instrument::Dac(_) => "DAC",
                                };
                                format!("    {:02X}  {kind}", id.0)
                            }
                            TreeRow::Samples => "Samples".to_owned(),
                            TreeRow::Sample(id) => format!("    {:02X}  PCM", id.0),
                        };
                        let selected = match row {
                            TreeRow::Subsong(index) => self.cursor.subsong == *index,
                            TreeRow::Instrument(id) => self.instrument == Some(*id),
                            _ => false,
                        };
                        let (rect, _) =
                            ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                        let id = ui.make_persistent_id(row);
                        let response =
                            ui.interact(rect, id, if tab { Sense::click() } else { Sense::CLICK });
                        response.widget_info(|| {
                            WidgetInfo::selected(Role::Button, true, selected, &label)
                        });
                        if selected || response.hovered() {
                            ui.painter().rect_filled(rect, 0, DARK.accent_subtle);
                        }
                        ui.painter().text(
                            rect.left_center(),
                            Align2::LEFT_CENTER,
                            label,
                            text::regular(text::SM),
                            DARK.text,
                        );
                        design::focus_ring(ui, &response);
                        if response.clicked() || response.gained_focus() {
                            select = Some(row.clone());
                        }
                        response
                    },
                );
                match select {
                    Some(TreeRow::Subsong(subsong)) if self.cursor.subsong != subsong => {
                        self.relocate(
                            Position {
                                subsong,
                                ..Position::default()
                            },
                            true,
                        );
                        self.actions.extend([Action::Stop, Action::Changed]);
                    }
                    Some(TreeRow::Instrument(id)) => self.instrument = Some(id),
                    _ => {}
                }
            });
    }

    fn status_strip(&mut self, ui: &mut Ui) {
        ui.separator();
        if let Some(diagnostic) = &self.diagnostic {
            let response = ui.add(Button::ghost(&diagnostic.text).small());
            if response.clicked()
                && let Some(at) = diagnostic.position
            {
                self.relocate(at, true);
            }
        } else if let Some(status) = &self.status {
            ui.label(status);
        } else {
            ui.label(egui::RichText::new(
                "Piano Z–M / Q–P   ·   = Note off   ·   Del Clear   ·   Tab Channel   ·   Esc Leave grid",
            ).color(DARK.muted).font(text::regular(text::SM)));
        }
    }

    fn keyboard(&mut self, ui: &Ui, now: Instant, keypad_octave: i8) {
        let focus = ui.memory(egui::Memory::focused);
        if !ui.is_enabled()
            || focus.is_none()
            || (focus != self.pattern.focus && focus != self.orders.focus)
        {
            self.digits.clear();
            return;
        }
        self.orders_focused = focus == self.orders.focus;
        self.octave = self.octave.saturating_add_signed(keypad_octave).min(9);
        let keys = ui.input(|input| input.events.clone());
        for event in keys {
            let Event::Key {
                key,
                physical_key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            if modifiers.alt || modifiers.ctrl || modifiers.mac_cmd {
                continue;
            }
            if self.navigate(key, modifiers.shift) {
                self.digits.clear();
                ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                continue;
            }
            if repeat {
                continue;
            }
            if self.orders_focused || (self.record && self.field != Field::Note) {
                self.enter_hex(key, now);
            }
            if !self.orders_focused
                && self.field == Field::Note
                && let Some(note) = edit::piano(physical_key, self.octave)
            {
                self.note(note, now);
            }
            if !self.orders_focused && key == Key::Delete && self.record {
                self.digits.clear();
                self.edit(
                    match self.field {
                        Field::Note => Edit::Note(Note::Empty, None),
                        Field::Instrument => Edit::Instrument(None),
                        Field::Volume => Edit::Volume(None),
                        Field::Effect(slot) => Edit::Effect(slot, None),
                    },
                    false,
                    now,
                );
            }
        }
    }

    fn enter_hex(&mut self, key: Key, now: Instant) {
        if let Some(digit) = edit::hex(key) {
            self.digits.push(digit.to_ascii_uppercase());
        } else if key != Key::Enter {
            return;
        }
        if self.orders_focused {
            if self.digits.len() == 2 {
                let id = top_music::Id(u8::from_str_radix(&self.digits, 16).unwrap());
                self.digits.clear();
                self.order_edit(id, now);
            }
        } else if let Some(edit) = edit::hex_edit(self.field, &self.digits, key == Key::Enter) {
            self.digits.clear();
            self.edit(edit, true, now);
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn navigate(&mut self, key: Key, shift: bool) -> bool {
        let grid = if self.orders_focused {
            &self.orders
        } else {
            &self.pattern
        };
        let page = ((grid.viewport.end - grid.viewport.start) / ROW)
            .floor()
            .max(1.) as usize;
        let at = self.cursor;
        let sub = &self.song().subsongs[at.subsong];
        let last = if self.orders_focused {
            sub.orders.len() - 1
        } else {
            edit::row_count(sub, at.order) - 1
        };
        let current = if self.orders_focused {
            at.order
        } else {
            at.row
        };
        let next = match key {
            Key::ArrowUp => current.saturating_sub(1),
            Key::ArrowDown => (current + 1).min(last),
            Key::PageUp => current.saturating_sub(page),
            Key::PageDown => (current + page).min(last),
            Key::Home => 0,
            Key::End => last,
            Key::Tab => {
                self.cursor.channel =
                    (at.channel + if shift { CHANNELS - 1 } else { 1 }) % CHANNELS;
                self.field = Field::Note;
                current
            }
            Key::ArrowLeft | Key::ArrowRight => {
                self.horizontal(key == Key::ArrowRight);
                current
            }
            _ => return false,
        };
        if self.orders_focused {
            if self.cursor.order != next {
                self.cursor.order = next;
                self.cursor.row = 0;
            }
            self.orders.reveal = true;
        } else {
            self.cursor.row = next;
        }
        self.pattern.reveal = true;
        true
    }

    fn horizontal(&mut self, right: bool) {
        let at = self.cursor;
        if self.orders_focused {
            self.cursor.channel = at
                .channel
                .saturating_add_signed(if right { 1 } else { -1 })
                .min(CHANNELS - 1);
            return;
        }
        let sub = &self.song().subsongs[at.subsong];
        let slots = effect_slots(edit::pattern(sub, at.order, at.channel));
        self.field = match (self.field, right) {
            (Field::Note, true) | (Field::Volume, false) => Field::Instrument,
            (Field::Volume, true) => Field::Effect(0),
            (Field::Effect(i), true) if i + 1 < slots => Field::Effect(i + 1),
            (Field::Effect(_), true) if at.channel + 1 < CHANNELS => {
                self.cursor.channel += 1;
                Field::Note
            }
            (Field::Effect(i), false) if i > 0 => Field::Effect(i - 1),
            (Field::Instrument, true) | (Field::Effect(_), false) => Field::Volume,
            (Field::Instrument, false) => Field::Note,
            (Field::Note, false) if at.channel > 0 => {
                let slots = effect_slots(edit::pattern(sub, at.order, at.channel - 1));
                self.cursor.channel -= 1;
                Field::Effect(slots - 1)
            }
            _ => self.field,
        };
    }

    fn pattern_headers(&self, fm6: &[top_music::Row]) -> [&'static str; CHANNELS] {
        let at = self.cursor;
        let dac = fm6
            .iter()
            .take(at.row + 1)
            .rev()
            .find_map(|row| row.instrument)
            .or_else(|| {
                if at.channel == 5 {
                    self.selected_instrument()
                } else {
                    None
                }
            })
            .and_then(|id| self.song().instruments.get(&id))
            .is_some_and(|patch| matches!(patch, Instrument::Dac(_)));
        let mut names = CHANNEL_NAMES;
        if dac {
            names[5] = "DAC";
        }
        names
    }

    fn pattern(&mut self, ui: &mut Ui) -> usize {
        let at = self.cursor;
        let sub = &self.project.song.subsongs[at.subsong];
        let patterns =
            std::array::from_fn::<_, CHANNELS, _>(|channel| edit::pattern(sub, at.order, channel));
        let widths = patterns.map(|rows| {
            PAD * 2. + GLYPH * f32::from(9 + u8::try_from(effect_slots(rows)).unwrap() * 5)
        });
        let total = widths.iter().sum::<f32>() + INDEX;
        let rows = edit::row_count(sub, at.order);
        let mut drawn = 0;
        let mut selection = None;
        let names = self.pattern_headers(patterns[5]);
        let keyboard = !self.orders_focused
            && ui.memory(|m| m.focused().is_none() || m.focused() == self.pattern.focus);
        ScrollArea::horizontal()
            .id_salt("pattern columns")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.set_min_width(total);
                headers(ui, "Row", &widths, &names);
                let area = rows_area(&self.pattern, at.row, ui.available_height());
                let output =
                    area.id_salt("pattern rows")
                        .show_rows(ui, ROW, rows, |ui, visible| {
                            drawn = visible.len();
                            for index in visible {
                                let playing = self.playhead.is_some_and(|p| {
                                    (p.subsong, p.order, p.row) == (at.subsong, at.order, index)
                                });
                                let row = grid_row(ui, total, index, playing);
                                let mut x = row.left() + INDEX;
                                for (ch, width) in widths.into_iter().enumerate() {
                                    let rect = cell_rect(row, x, width);
                                    x += width;
                                    let selected = at.row == index && at.channel == ch;
                                    let value = patterns[ch].get(index);
                                    let note = note_name(value.map_or(Note::Empty, |row| row.note));
                                    let id =
                                        ui.make_persistent_id((at.subsong, at.order, ch, index));
                                    let res = cell(
                                        ui,
                                        rect,
                                        id,
                                        selected,
                                        &format!("{} row 0x{index:02X} note {note}", names[ch]),
                                    );
                                    let pending = if selected && !self.orders_focused {
                                        self.digits.as_str()
                                    } else {
                                        ""
                                    };
                                    let fields = paint_fields(
                                        ui, rect, value, &note, self.field, pending, selected,
                                    );
                                    if res.clicked() {
                                        res.request_focus();
                                        let hover = res.interact_pointer_pos().map(|pos| pos.x);
                                        let field = hover.and_then(|x| {
                                            fields
                                                .iter()
                                                .find(|(rect, _)| rect.x_range().contains(x))
                                                .map(|(_, field)| *field)
                                        });
                                        selection =
                                            Some((index, ch, field.unwrap_or(Field::Note), id));
                                    } else if res.gained_focus() && !selected {
                                        selection = Some((index, ch, Field::Note, id));
                                    }
                                    if selected {
                                        if self.pattern.reveal {
                                            if keyboard {
                                                res.request_focus();
                                            }
                                            if !ui.clip_rect().contains_rect(rect) {
                                                res.scroll_to_me(None);
                                            }
                                        }
                                        if res.has_focus() || (self.pattern.reveal && keyboard) {
                                            self.pattern.focus = Some(id);
                                            lock_grid(ui, id);
                                        }
                                    }
                                }
                            }
                        });
                self.pattern.viewport = output.state.clamped_offset().y
                    ..output.state.clamped_offset().y + output.inner_rect.height();
            });
        self.pattern.reveal = false;
        if let Some((row, channel, field, id)) = selection {
            self.cursor.row = row;
            self.cursor.channel = channel;
            self.field = field;
            self.digits.clear();
            self.orders_focused = false;
            self.pattern.focus = Some(id);
            lock_grid(ui, id);
        }
        drawn
    }

    fn orders(&mut self, ui: &mut Ui, now: Instant) -> usize {
        ui.horizontal_wrapped(|ui| {
            heading(ui, "Order Matrix");
            if ui.add(Button::ghost("+ Order").small()).clicked() {
                self.reorder(true, now);
            }
            if ui.add(Button::ghost("− Order").small()).clicked() {
                self.reorder(false, now);
            }
            ui.separator();
            ui.selectable_value(&mut self.clone_on_edit, true, "Clone on edit");
            ui.selectable_value(&mut self.clone_on_edit, false, "Edit all");
        });
        let at = self.cursor;
        let sub = &self.project.song.subsongs[at.subsong];
        let counts = std::array::from_fn::<_, CHANNELS, _>(|ch| edit::links(sub, ch));
        let widths = [(ui.available_width() - INDEX - 16.).max(500.) / 10.; CHANNELS];
        let total = widths.iter().sum::<f32>() + INDEX;
        let mut drawn = 0;
        let mut selection = None;
        ScrollArea::horizontal()
            .id_salt("order columns")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.set_min_width(total);
                headers(ui, "Order", &widths, &CHANNEL_NAMES);
                let area = rows_area(&self.orders, at.order, ui.available_height());
                let output = area.id_salt("order rows").show_rows(
                    ui,
                    ROW,
                    sub.orders.len(),
                    |ui, visible| {
                        drawn = visible.len();
                        for index in visible {
                            let row = grid_row(ui, total, index, false);
                            let mut x = row.left() + INDEX;
                            for (ch, width) in widths.into_iter().enumerate() {
                                let rect = cell_rect(row, x, width);
                                x += width;
                                let pattern = sub.orders[index][ch].0;
                                let linked = counts[ch][usize::from(pattern)] > 1;
                                let selected = at.order == index && at.channel == ch;
                                let id = ui.make_persistent_id((at.subsong, index, ch));
                                let suffix = if linked { ", linked" } else { "" };
                                let res = cell(
                                    ui,
                                    rect,
                                    id,
                                    selected,
                                    &format!(
                                        "{} order 0x{index:02X} pattern {pattern:02X}{suffix}",
                                        CHANNEL_NAMES[ch]
                                    ),
                                );
                                let label =
                                    if selected && self.orders_focused && !self.digits.is_empty() {
                                        format!("{}·", self.digits)
                                    } else {
                                        format!("{pattern:02X}{}", if linked { " ↔" } else { "" })
                                    };
                                mono(ui, rect.center(), Align2::CENTER_CENTER, label, DARK.text);
                                if res.clicked() || (res.gained_focus() && !selected) {
                                    res.request_focus();
                                    selection = Some((index, ch, id));
                                }
                                if selected && self.orders_focused {
                                    if self.orders.reveal
                                        && ui.memory(|m| m.focused() == self.orders.focus)
                                    {
                                        res.request_focus();
                                        res.scroll_to_me(None);
                                    }
                                    if res.has_focus() {
                                        self.orders.focus = Some(id);
                                        lock_grid(ui, id);
                                    }
                                }
                            }
                        }
                    },
                );
                self.orders.viewport = output.state.clamped_offset().y
                    ..output.state.clamped_offset().y + output.inner_rect.height();
            });
        self.orders.reveal = false;
        if let Some((order, channel, id)) = selection {
            self.relocate(
                Position {
                    order,
                    channel,
                    row: 0,
                    ..at
                },
                false,
            );
            self.orders.focus = Some(id);
            lock_grid(ui, id);
        }
        drawn
    }
}

fn lock_grid(ui: &Ui, id: Id) {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: false,
            },
        );
    });
}

fn effect_slots(rows: &[top_music::Row]) -> usize {
    rows.iter().map(|row| row.effects.len()).max().unwrap_or(1)
}

#[allow(clippy::cast_precision_loss)]
fn rows_area(state: &super::GridState, index: usize, height: f32) -> ScrollArea {
    let mut area = ScrollArea::vertical()
        .max_height(height.max(1.))
        .auto_shrink([false; 2]);
    let y = index as f32 * ROW;
    if state.reveal && (y < state.viewport.start || y + ROW > state.viewport.end) {
        let offset = if y < state.viewport.start {
            y
        } else {
            (y + ROW - height).max(0.)
        };
        area = area.vertical_scroll_offset(offset);
    }
    area.animated(false)
}

fn region<R>(ui: &mut Ui, id: &str, rect: Rect, draw: impl FnOnce(&mut Ui) -> R) -> R {
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(rect)
            .layout(Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(ui.clip_rect().intersect(rect));
    child.spacing_mut().item_spacing.y = 0.;
    draw(&mut child)
}

fn heading(ui: &mut Ui, label: &str) {
    ui.label(
        egui::RichText::new(label)
            .font(text::semibold(text::SM))
            .color(DARK.strong),
    );
}

fn mono(ui: &Ui, pos: egui::Pos2, align: Align2, label: impl ToString, ink: Color32) {
    ui.painter()
        .text(pos, align, label, FontId::monospace(FONT), ink);
}

fn headers(ui: &mut Ui, label: &str, widths: &[f32; CHANNELS], names: &[&str; CHANNELS]) {
    let total = widths.iter().sum::<f32>() + INDEX;
    let (row, _) = ui.allocate_exact_size(vec2(total, 26.), Sense::hover());
    ui.painter().rect_filled(row, 0, DARK.raised);
    mono(
        ui,
        pos2(row.left() + 3., row.center().y),
        Align2::LEFT_CENTER,
        label,
        DARK.muted,
    );
    let mut x = row.left() + INDEX;
    for (width, name) in widths.iter().zip(names) {
        mono(
            ui,
            pos2(x + width / 2., row.center().y),
            Align2::CENTER_CENTER,
            name,
            DARK.strong,
        );
        x += width;
    }
}

fn grid_row(ui: &mut Ui, width: f32, index: usize, playing: bool) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
    let fill = if playing {
        DARK.accent_subtle
    } else if index.is_multiple_of(4) {
        DARK.stripe
    } else {
        DARK.sunken
    };
    ui.painter().rect_filled(rect, 0, fill);
    mono(
        ui,
        pos2(rect.left() + 7., rect.center().y),
        Align2::LEFT_CENTER,
        format!("{index:02X}"),
        if playing {
            DARK.accent_text
        } else {
            DARK.muted
        },
    );
    rect
}

fn cell_rect(row: Rect, x: f32, width: f32) -> Rect {
    Rect::from_min_size(pos2(x, row.top()), vec2(width, ROW))
}

fn cell(ui: &Ui, rect: Rect, id: Id, selected: bool, label: &str) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::GridCell, ui.is_enabled(), selected, label));
    ui.painter()
        .vline(rect.left(), rect.y_range(), design::hairline());
    if response.hovered() {
        ui.painter().rect_filled(rect, 0, DARK.hover);
    }
    if selected || response.has_focus() {
        design::focus_ring_at(ui, rect, 0);
    }
    response
}

fn note_name(note: Note) -> String {
    const PITCHES: [&str; 12] = [
        "C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-",
    ];
    match note {
        Note::Empty => "...".into(),
        Note::Off => "OFF".into(),
        Note::Pitch(pitch) => format!("{}{}", PITCHES[usize::from(pitch % 12)], pitch / 12),
    }
}

fn paint_fields(
    ui: &Ui,
    rect: Rect,
    row: Option<&top_music::Row>,
    note: &str,
    field: Field,
    pending: &str,
    selected: bool,
) -> Vec<(Rect, Field)> {
    let byte =
        |value: Option<u8>| value.map_or_else(|| "..".to_owned(), |byte| format!("{byte:02X}"));
    let fixed = [
        (Field::Note, note.to_owned(), 3.),
        (
            Field::Instrument,
            byte(row.and_then(|r| r.instrument.map(|id| id.0))),
            2.,
        ),
        (Field::Volume, byte(row.and_then(|r| r.volume)), 2.),
    ];
    let effects = (0..row.map_or(1, |r| r.effects.len())).map(|i| {
        let label = row.and_then(|r| r.effects[i]).map_or_else(
            || "...".to_owned(),
            |fx| {
                let width = if fx.command == 9 { 2 } else { 1 };
                format!("{:0width$X}{:02X}", fx.command, fx.value)
            },
        );
        (Field::Effect(i), label, 4.)
    });
    let mut x = rect.left() + PAD;
    fixed
        .into_iter()
        .chain(effects)
        .map(|(slot, mut label, width)| {
            let field_rect = cell_rect(rect, x - GLYPH / 2., (width + 1.) * GLYPH);
            let active = selected && field == slot;
            if active {
                ui.painter()
                    .rect_filled(field_rect.shrink2(vec2(0., 3.)), 0, DARK.accent_subtle);
                if !pending.is_empty() {
                    pending.clone_into(&mut label);
                }
            }
            let ink = if active {
                DARK.accent_text
            } else if label.starts_with('.') {
                DARK.muted
            } else {
                DARK.text
            };
            mono(
                ui,
                pos2(x, rect.center().y),
                Align2::LEFT_CENTER,
                label,
                ink,
            );
            x += (width + 1.) * GLYPH;
            (field_rect, slot)
        })
        .collect()
}
