// SPDX-License-Identifier: MPL-2.0
use egui::{
    Align2, Color32, Event, EventFilter, FontId, Frame, Id, Key, Layout, Rect, Response, Role,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use std::time::Instant;
use top_music::{Instrument, Note, RenderProfile, System};

use super::{Action, Edit, Field, Music, Play, Position, Replace, TreeRow, edit};
use crate::design::{self, Button, DARK, Toggle, space, text};

const ROW: f32 = 22.;
const INDEX: f32 = 34.;
const GLYPH: f32 = 6.7;
const PAD: f32 = 4.;
const FONT: f32 = 11.;
const GAP: f32 = 3.5;

#[derive(Default, Debug)]
pub struct LayoutCount {
    pub pattern_rows: usize,
    pub order_rows: usize,
    pub roll_columns: usize,
    pub roll_semitones: usize,
    pub roll_notes: usize,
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
        if let Err(error) = self.autosave(now, false) {
            self.status(format!("Autosave failed. {error}"));
        }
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
        if !ui.input(|input| input.pointer.primary_down()) {
            self.finish_gesture();
        }
        self.prompts(ui, now);
        if !self.actions.is_empty() {
            ui.request_repaint();
        }
        count
    }

    fn new_project_menu(&mut self, ui: &mut Ui, now: Instant) {
        ui.menu_button("New", |ui| {
            for (label, target, profile) in [
                ("Mega Drive / Genesis", System::Md, RenderProfile::Ntsc),
                ("Master System NTSC", System::Sms, RenderProfile::SmsNtsc),
                ("Master System PAL", System::Sms, RenderProfile::SmsPal),
                ("Master System FM", System::SmsFm, RenderProfile::SmsFmNtsc),
                (
                    "Master System FM + Rhythm",
                    System::SmsFmRhythm,
                    RenderProfile::SmsFmNtsc,
                ),
                ("Game Gear", System::Gg, RenderProfile::GgNtsc),
                ("SG-1000", System::Sg1000, RenderProfile::SgNtsc),
                ("Neo Geo CD", System::Ngcd, RenderProfile::NgcdV1),
                ("Neo Geo (MVS)", System::NeoGeo, RenderProfile::NeoGeoMvs),
                ("Neo Geo (AES)", System::NeoGeo, RenderProfile::NeoGeoAes),
                ("Neo Geo Pocket", System::Ngp, RenderProfile::NgpV1),
                ("Atari 2600 NTSC", System::A2600, RenderProfile::A2600Ntsc),
                ("Atari 2600 PAL", System::A2600, RenderProfile::A2600Pal),
                (
                    "Atari 7800 NTSC (TIA + POKEY)",
                    System::A7800,
                    RenderProfile::A7800Ntsc,
                ),
                (
                    "Atari 7800 PAL (TIA + POKEY)",
                    System::A7800,
                    RenderProfile::A7800Pal,
                ),
                ("Atari Lynx II", System::Lynx, RenderProfile::Lynx2V1),
                ("Atari Lynx I", System::Lynx, RenderProfile::Lynx1V1),
                ("Game Boy (DMG)", System::Gb, RenderProfile::GbDmg),
                ("Game Boy Color", System::Gb, RenderProfile::GbCgb),
            ] {
                if ui.button(label).clicked() {
                    self.replace(
                        Replace::New(target, profile, top_music::Expansion::None),
                        now,
                    );
                    ui.close();
                }
            }
            for expansion in [top_music::Expansion::MegaCd, top_music::Expansion::X32] {
                if ui.button(expansion.label()).clicked() {
                    self.replace(
                        Replace::New(System::Md, RenderProfile::Ntsc, expansion),
                        now,
                    );
                    ui.close();
                }
            }
        });
    }

    fn toolbar(&mut self, ui: &mut Ui, now: Instant) {
        ui.horizontal_wrapped(|ui| {
            if ui.add(Button::ghost("Close").small()).clicked() {
                self.actions.push(Action::Close);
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
            self.new_project_menu(ui, now);
            for label in ["Open…", "Save", "Save As…"] {
                if ui.add(Button::ghost(label).small()).clicked() {
                    match label {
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
            if self.song().expansion == top_music::Expansion::X32 {
                ui.label("Standalone 32X cartridge blocked (U-0052)")
                    .on_hover_text("Export a 32X homebrew package with the TopMusic CLI");
            }
            if self.song().target == System::Md
                && self.song().expansion.is_none()
                && ui
                    .add(Toggle::new(&mut self.hardware_preview, "Hardware preview"))
                    .on_hover_text("Play the exported Mega Drive ROM from the start of the song")
                    .changed()
            {
                self.actions.push(Action::HardwarePreview);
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
        let tree = if width >= 820. { 144. } else { 124. };
        let inspector = if self.inspector.expanded {
            (width * 0.34).clamp(132., 360.)
        } else {
            94.
        };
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
        let (pattern_rows, roll) = region(
            ui,
            "pattern",
            Rect::from_min_size(center, vec2(center_width, pattern_height)),
            |ui| {
                Frame::new()
                    .fill(DARK.surface)
                    .corner_radius(design::radius::SM)
                    .inner_margin(2.)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.;
                            for (active, label) in [(false, "Tracker"), (true, "Piano roll")] {
                                if ui
                                    .selectable_label(self.roll.active == active, label)
                                    .clicked()
                                {
                                    self.set_roll(active, ui);
                                }
                            }
                        });
                    });
                ui.add_space(space::XS);
                if self.roll.active {
                    (0, self.piano_roll(ui, now))
                } else {
                    (self.pattern(ui, now), super::roll::RollCount::default())
                }
            },
        );
        region(
            ui,
            "inspector",
            Rect::from_min_size(right, vec2(inspector, height)),
            |ui| self.inspector(ui, now),
        );
        let orders = Rect::from_min_size(
            left + vec2(0., pattern_height + space::SM),
            vec2((width - inspector - space::SM).max(80.), orders_height),
        );
        let order_rows = region(ui, "orders", orders, |ui| self.orders(ui, now));
        ui.advance_cursor_after_rect(Rect::from_min_size(left, vec2(width, height)));
        LayoutCount {
            pattern_rows,
            order_rows,
            roll_columns: roll.columns,
            roll_semitones: roll.semitones,
            roll_notes: roll.notes,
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
                    .chain(
                        matches!(
                            song.target,
                            System::Md | System::Ngcd | System::NeoGeo | System::Ngp
                        )
                        .then_some([TreeRow::Samples, TreeRow::ImportWav])
                        .into_iter()
                        .flatten(),
                    )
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
                        let label = tree_label(row, song);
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
                            rect.left_center()
                                + vec2(
                                    if *row == TreeRow::ImportWav {
                                        space::SM
                                    } else {
                                        0.
                                    },
                                    0.,
                                ),
                            Align2::LEFT_CENTER,
                            label,
                            text::regular(text::SM),
                            DARK.text,
                        );
                        design::focus_ring(ui, &response);
                        if response.clicked()
                            || (*row != TreeRow::ImportWav && response.gained_focus())
                        {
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
                    Some(TreeRow::Instrument(id)) => {
                        self.instrument = Some(id);
                        self.inspector.expanded = true;
                    }
                    Some(TreeRow::ImportWav) => self.actions.push(Action::ImportWav(None)),
                    _ => {}
                }
            });
    }

    fn status_strip(&mut self, ui: &mut Ui) {
        ui.separator();
        if let Some(status) = &self.status {
            ui.label(status);
        }
        if let Some(diagnostic) = &self.diagnostic {
            let response = ui.add(Button::ghost(&diagnostic.text).small());
            if response.clicked()
                && let Some(at) = diagnostic.position
            {
                self.relocate(at, true);
            }
        } else if self.status.is_none() {
            ui.label(text::help(if self.roll.active {
                "Double-click to add · Shift+drag to select · Alt+drag to duplicate · Delete to remove"
            } else {
                "Piano Z–M / Q–P · Shift+arrows select · Ctrl+C/X/V · Ctrl+Shift+V mix"
            }));
        }
    }

    fn keyboard(&mut self, ui: &Ui, now: Instant, keypad_octave: i8) {
        if ui.is_enabled()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, Key::Tab))
        {
            self.set_roll(!self.roll.active, ui);
            return;
        }
        let focus = ui.memory(egui::Memory::focused);
        if !ui.is_enabled()
            || focus.is_some_and(|id| egui::TextEdit::load_state(ui.ctx(), id).is_some())
        {
            return;
        }
        if ui.input_mut(|input| {
            input.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, Key::Z)
        }) {
            self.undo(true, now);
        } else if ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, Key::Z)) {
            self.undo(false, now);
        }
        if self.roll_key(ui, now) {
            return;
        }
        let pattern = !self.roll.active && focus.is_some() && focus == self.pattern.focus;
        let orders = focus.is_some() && focus == self.orders.focus;
        let inspector = self
            .inspector
            .area
            .zip(focus.and_then(|id| ui.ctx().read_response(id)))
            .is_some_and(|(area, response)| area.contains(response.rect.center()));
        if !pattern && !orders && !inspector {
            self.digits.clear();
            return;
        }
        self.orders_focused = orders;
        self.octave = self.octave.saturating_add_signed(keypad_octave).min(9);
        let keys = ui.input(|input| input.events.clone());
        for event in keys {
            match event {
                Event::Copy | Event::Cut if pattern => {
                    self.copy_block(matches!(event, Event::Cut), now);
                    ui.ctx().copy_text(self.copy_text());
                }
                Event::Paste(text) if pattern && self.record => self.paste_text(&text, now),
                Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } if !modifiers.alt => {
                    if modifiers.command || modifiers.ctrl || modifiers.mac_cmd {
                        self.shortcut(key, modifiers.shift, repeat, pattern, now);
                    } else if !inspector && self.navigate(key, modifiers.shift) {
                        self.digits.clear();
                        ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
                    } else if !repeat {
                        self.enter_key(key, physical_key, inspector, now);
                    }
                }
                _ => {}
            }
        }
    }

    fn shortcut(&mut self, key: Key, shift: bool, repeat: bool, pattern: bool, now: Instant) {
        if pattern {
            match key {
                Key::C if !repeat => self.copy_block(false, now),
                Key::X if !repeat => self.copy_block(true, now),
                Key::V if self.record && !repeat => self.paste_block(shift, now),
                Key::ArrowUp | Key::ArrowDown if self.record => {
                    let step = if shift { 12 } else { 1 };
                    self.transpose_block(if key == Key::ArrowUp { step } else { -step }, now);
                }
                Key::I if self.record && !repeat => self.interpolate_block(now),
                _ => {}
            }
        }
    }

    fn enter_key(&mut self, key: Key, physical_key: Option<Key>, inspector: bool, now: Instant) {
        if self.record && !inspector && (self.orders_focused || self.field != Field::Note) {
            self.enter_hex(key, now);
        }
        if !self.orders_focused
            && (inspector || self.field == Field::Note || !self.record || edit::hex(key).is_none())
            && let Some(note) = edit::piano(physical_key, self.octave)
        {
            self.note(note, inspector, now);
        }
        if !self.orders_focused && !inspector && key == Key::Delete && self.record {
            self.digits.clear();
            if self.block.anchor.is_some() {
                self.clear_block(now);
            } else {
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
            let cap = if matches!(self.field, Field::Effect(_)) && !self.orders_focused {
                4
            } else {
                2
            };
            if self.digits.len() >= cap {
                self.digits.clear();
            }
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
        let channels = sub.patterns.len();
        let current = if self.orders_focused {
            at.order
        } else {
            at.row
        };
        if !self.orders_focused
            && shift
            && matches!(
                key,
                Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown
            )
        {
            self.block.pitch_selection = None;
            self.block.anchor.get_or_insert((at.row, at.channel));
            match key {
                Key::ArrowLeft => self.cursor.channel = at.channel.saturating_sub(1),
                Key::ArrowRight => self.cursor.channel = (at.channel + 1).min(channels - 1),
                Key::ArrowUp => self.cursor.row = at.row.saturating_sub(1),
                Key::ArrowDown => self.cursor.row = (at.row + 1).min(last),
                _ => unreachable!(),
            }
            self.clamp_effect_field();
            self.pattern.reveal = true;
            return true;
        }
        let next = match key {
            Key::ArrowUp => current.saturating_sub(1),
            Key::ArrowDown => (current + 1).min(last),
            Key::PageUp => current.saturating_sub(page),
            Key::PageDown => (current + page).min(last),
            Key::Home => 0,
            Key::End => last,
            Key::Tab => {
                self.cursor.channel =
                    (at.channel + if shift { channels - 1 } else { 1 }) % channels;
                self.field = Field::Note;
                current
            }
            Key::ArrowLeft | Key::ArrowRight => {
                self.horizontal(key == Key::ArrowRight);
                current
            }
            _ => return false,
        };
        self.block.anchor = None;
        self.block.pitch_selection = None;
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
        let channels = self.song().channel_names().len();
        if self.orders_focused {
            self.cursor.channel = at
                .channel
                .saturating_add_signed(if right { 1 } else { -1 })
                .min(channels - 1);
            return;
        }
        let columns = self.effect_slots();
        let slots = columns[at.channel];
        self.field = match (self.field, right) {
            (Field::Note, true) | (Field::Volume, false) => Field::Instrument,
            (Field::Volume, true) => Field::Effect(0),
            (Field::Effect(i), true) if i + 1 < slots => Field::Effect(i + 1),
            (Field::Effect(_), true) if at.channel + 1 < channels => {
                self.cursor.channel += 1;
                Field::Note
            }
            (Field::Effect(i), false) if i > 0 => Field::Effect(i - 1),
            (Field::Instrument, true) | (Field::Effect(_), false) => Field::Volume,
            (Field::Instrument, false) => Field::Note,
            (Field::Note, false) if at.channel > 0 => {
                let slots = columns[at.channel - 1];
                self.cursor.channel -= 1;
                Field::Effect(slots - 1)
            }
            _ => self.field,
        };
    }

    fn pattern_headers(&self, patterns: &[&[top_music::Row]]) -> Vec<&'static str> {
        let at = self.cursor;
        let target = self.song().target;
        let mut names = self.song().channel_names().to_vec();
        if target != System::Md {
            return names;
        }
        let fm6 = patterns[5];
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
        if dac {
            names[5] = "DAC";
        }
        names
    }

    #[allow(clippy::too_many_lines)] // Keep the virtual row, sticky gutter and pointer hit testing aligned.
    fn pattern(&mut self, ui: &mut Ui, now: Instant) -> usize {
        let at = self.cursor;
        let sub = &self.project.song.subsongs[at.subsong];
        let patterns: Vec<_> = (0..sub.patterns.len())
            .map(|channel| edit::pattern(sub, at.order, channel))
            .collect();
        let slots = self.effect_slots();
        let widths: Vec<_> = slots
            .iter()
            .map(|&columns| {
                let columns = f32::from(u8::try_from(columns).unwrap());
                2. * PAD + (7. + columns * 4.) * GLYPH + (2. + columns) * GAP
            })
            .collect();
        let total = widths.iter().sum::<f32>() + INDEX;
        let rows = edit::row_count(sub, at.order);
        let mut drawn = 0;
        let (mut selection, mut drag_start, mut drag_end, mut resize) = (None, None, None, None);
        let mut interpolate = false;
        let names = self.pattern_headers(&patterns);
        let keyboard = !self.orders_focused
            && ui.memory(|m| m.focused().is_none() || m.focused() == self.pattern.focus);
        let ((selected_rows, selected_channels), selecting) =
            (self.block_bounds(), self.block.anchor.is_some());
        let pointer = ui.input(|input| input.pointer.interact_pos());
        ui.horizontal_wrapped(|ui| {
            heading(
                ui,
                &format!(
                    "Pattern {:02X} · {} rows",
                    sub.orders[at.order][at.channel].0,
                    patterns[at.channel].len()
                ),
            );
            interpolate = selecting
                && self.record
                && ui
                    .add(Button::ghost("Interpolate").small())
                    .on_hover_text("Interpolate volume and matching effects (Ctrl+I)")
                    .clicked();
        });
        let mut horizontal = ScrollArea::horizontal()
            .id_salt("pattern columns")
            .animated(false)
            .auto_shrink([false; 2]);
        if self.pattern.reveal {
            let start: f32 = widths[..at.channel].iter().sum();
            let available = (ui.available_width() - INDEX - 16.).max(1.);
            let offset = self.pattern.horizontal;
            let target = start
                .min(offset.max(start + widths[at.channel] - available))
                .max(0.);
            horizontal = horizontal.horizontal_scroll_offset(target);
        }
        let out = horizontal.show_viewport(ui, |ui, viewport| {
            ui.set_min_width(total);
            let gutter = ui.max_rect().left() + viewport.left();
            if let Some(change) = pattern_headers(ui, gutter, &widths, &names, &slots) {
                resize = Some(change);
            }
            let area = rows_area(&self.pattern, at.row, ui.available_height());
            let output = area.id_salt("pattern rows").show_rows(ui, ROW, rows, |ui, visible| {
                drawn = visible.len();
                for index in visible {
                    let playing = self.playhead.is_some_and(|p| {
                        (p.subsong, p.order, p.row) == (at.subsong, at.order, index)
                    });
                    let row = grid_row(ui, total, index, playing);
                    let clip = ui.clip_rect();
                    ui.set_clip_rect(clip.intersect(Rect::from_min_max(pos2(gutter + INDEX, row.top()), row.right_bottom())));
                    let mut x = row.left() + INDEX;
                    for (ch, width) in widths.iter().copied().enumerate() {
                        let rect = cell_rect(row, x, width);
                        x += width;
                        let selected = at.row == index && at.channel == ch;
                        let value = patterns[ch].get(index);
                        let in_block = selecting && selected_rows.contains(&index) && selected_channels.contains(&ch)
                            && self.block.pitch_selection.as_ref().is_none_or(|(_, pitches)|
                                matches!(value.map(|row| row.note), Some(Note::Pitch(pitch)) if pitches.contains(&pitch)));
                        let labels = field_labels(value, slots[ch]);
                        let id = ui.make_persistent_id((at.subsong, at.order, ch, index));
                        if in_block {
                            ui.painter().rect_filled(rect, 0, DARK.accent_subtle);
                        }
                        let res = cell(ui, rect, id, selected, &format!(
                            "{} row 0x{index:02X} note {}, instrument {}, volume {}, effects {}",
                            names[ch], labels[0], labels[1], labels[2], labels[3..].join(" ")
                        ), Sense::click_and_drag());
                        if let Some(diagnostic) = &self.diagnostic
                            && diagnostic.highlight_cell
                            && diagnostic.position.is_some_and(|p| (p.subsong, p.order, p.row, p.channel) == (at.subsong, at.order, index, ch))
                        {
                            let mark = rect.shrink(1.);
                            ui.painter().rect_filled(mark, 0, DARK.warning_subtle);
                            ui.painter().rect_stroke(mark, 0, Stroke::new(1., DARK.warning_text), StrokeKind::Inside);
                            res.clone().on_hover_text(&diagnostic.text);
                        }
                        let pending = if selected && !self.orders_focused { self.digits.as_str() } else { "" };
                        let fields = paint_fields(ui, rect, &labels[..3 + slots[ch]], self.field, pending, selected);
                        let hovered_field = || pointer.and_then(|pos| {
                            fields.iter().find(|(rect, _)| rect.x_range().contains(pos.x)).map(|(_, field)| *field)
                        }).unwrap_or(Field::Note);
                        if res.clicked() || res.drag_started() || (res.gained_focus() && !selected) {
                            res.request_focus();
                            selection = Some((index, ch, hovered_field(), id));
                            if res.drag_started() {
                                drag_start = Some((index, ch));
                            }
                        }
                        if pointer.is_some_and(|pos| ui.clip_rect().contains(pos) && rect.contains(pos)) {
                            drag_end = Some((index, ch, hovered_field(), id));
                        }
                        if selected && (res.has_focus() || (self.pattern.reveal && keyboard)) {
                            if self.pattern.reveal && keyboard {
                                res.request_focus();
                            }
                            self.pattern.focus = Some(id);
                            lock_grid(ui, id);
                        }
                    }
                    ui.set_clip_rect(clip);
                    index_label(ui, row, gutter, index, playing);
                    if let Some(diagnostic) = &self.diagnostic
                        && diagnostic.position.is_some_and(|p| (p.subsong, p.order, p.row) == (at.subsong, at.order, index))
                    {
                        let marker = cell_rect(row, gutter, INDEX);
                        ui.painter().rect_filled(marker.with_max_x(gutter + 3.).shrink2(vec2(0., 2.)), 0, DARK.warning_text);
                        ui.interact(marker, ui.make_persistent_id(("diagnostic", index)), Sense::hover())
                            .on_hover_text(&diagnostic.text);
                    }
                }
            });
            self.pattern.viewport = output.state.clamped_offset().y
                ..output.state.clamped_offset().y + output.inner_rect.height();
        });
        self.pattern.horizontal = out.state.clamped_offset().x;
        self.pattern.reveal = false;
        if let Some(start) = drag_start {
            self.block.drag = Some(start);
        }
        if let Some(start) = self.block.drag {
            self.block.anchor = Some(start);
            self.block.pitch_selection = None;
            selection = drag_end.or(selection);
            if !ui.input(|input| input.pointer.primary_down()) {
                self.block.drag = None;
            }
        } else if selection.is_some() {
            self.block.pitch_selection = None;
            if ui.input(|input| input.modifiers.shift) {
                self.block.anchor.get_or_insert((at.row, at.channel));
            } else {
                self.block.anchor = None;
            }
        }
        if let Some((row, channel, field, id)) = selection {
            self.cursor.row = row;
            self.cursor.channel = channel;
            self.field = field;
            if patterns[channel]
                .get(row)
                .is_some_and(|row| row.instrument.is_some())
                && drag_start.is_none()
            {
                self.instrument = None;
            }
            self.digits.clear();
            self.orders_focused = false;
            self.pattern.focus = Some(id);
            ui.memory_mut(|m| m.request_focus(id));
            lock_grid(ui, id);
        }
        if interpolate {
            self.interpolate_block(now);
        }
        if let Some((channel, delta)) = resize {
            self.set_effect_slots(channel, delta, now);
        }
        drawn
    }

    fn order_controls(&mut self, ui: &mut Ui, now: Instant) {
        ui.horizontal_wrapped(|ui| {
            heading(ui, "Order Matrix");
            if ui.add(Button::ghost("+ Order").small()).clicked() {
                self.reorder(true, now);
            }
            if ui.add(Button::ghost("− Order").small()).clicked() {
                self.reorder(false, now);
            }
            if ui.add(Button::ghost("↑ Order").small()).clicked() {
                self.move_order(-1, now);
            }
            if ui.add(Button::ghost("↓ Order").small()).clicked() {
                self.move_order(1, now);
            }
            ui.separator();
            ui.selectable_value(&mut self.clone_on_edit, true, "Clone on edit");
            ui.selectable_value(&mut self.clone_on_edit, false, "Edit all");
        });
    }

    fn orders(&mut self, ui: &mut Ui, now: Instant) -> usize {
        self.order_controls(ui, now);
        let at = self.cursor;
        let sub = &self.project.song.subsongs[at.subsong];
        let names = self.song().channel_names();
        let counts: Vec<_> = (0..names.len()).map(|ch| edit::links(sub, ch)).collect();
        let width = ((ui.available_width() - INDEX - 16.)
            / f32::from(u8::try_from(names.len()).unwrap()))
        .max(50.);
        let widths = vec![width; names.len()];
        let total = widths.iter().sum::<f32>() + INDEX;
        let mut drawn = 0;
        let mut selection = None;
        ScrollArea::horizontal()
            .id_salt("order columns")
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.set_min_width(total);
                headers(ui, "Order", &widths, names);
                let area = rows_area(&self.orders, at.order, ui.available_height());
                let output = area.id_salt("order rows").show_rows(
                    ui,
                    ROW,
                    sub.orders.len(),
                    |ui, visible| {
                        drawn = visible.len();
                        for index in visible {
                            let row = grid_row(ui, total, index, false);
                            index_label(ui, row, row.left(), index, false);
                            let mut x = row.left() + INDEX;
                            for (ch, width) in widths.iter().copied().enumerate() {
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
                                        names[ch]
                                    ),
                                    Sense::click(),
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

fn tree_label(row: &TreeRow, song: &top_music::Song) -> String {
    match row {
        TreeRow::Subsong(index) => format!("Subsong {:02X}", index + 1),
        TreeRow::Instruments => "Instruments".to_owned(),
        TreeRow::Instrument(id) => {
            let kind = match song.instruments[id] {
                Instrument::Fm(_) => "FM",
                Instrument::Psg(_) => "PSG",
                Instrument::Dac(_) => "DAC",
                Instrument::AdpcmA(_) => "ADPCM-A",
                Instrument::AdpcmB(_) => "ADPCM-B",
                Instrument::Pcm(_) => "RF5C164",
                Instrument::Pwm(_) => "PWM",
                Instrument::Ym2413(_) => "YM2413",
                Instrument::Rhythm(_) => "Rhythm",
                Instrument::Tia(_) => "TIA",
                Instrument::Pokey(_) => "POKEY",
                Instrument::Lynx(_) => "Lynx",
                Instrument::Gb(_) => "GB",
            };
            super::inspector::instrument_name(song, *id).map_or_else(
                || format!("    {:02X}  {kind}", id.0),
                |name| format!("    {:02X}  {name}", id.0),
            )
        }
        TreeRow::Samples => "Samples".to_owned(),
        TreeRow::ImportWav => "Import WAV…".to_owned(),
        TreeRow::Sample(id) => format!("    {:02X}  PCM", id.0),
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

fn headers(ui: &mut Ui, label: &str, widths: &[f32], names: &[&str]) {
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

fn pattern_headers(
    ui: &mut Ui,
    gutter: f32,
    widths: &[f32],
    names: &[&str],
    slots: &[usize],
) -> Option<(usize, isize)> {
    let (row, _) = ui.allocate_exact_size(
        vec2(widths.iter().sum::<f32>() + INDEX, 26.),
        Sense::hover(),
    );
    ui.painter().rect_filled(row, 0, DARK.raised);
    let clip = ui.clip_rect();
    ui.set_clip_rect(clip.intersect(Rect::from_min_max(
        pos2(gutter + INDEX, row.top()),
        row.right_bottom(),
    )));
    let mut x = row.left() + INDEX;
    let mut change = None;
    for (ch, width) in widths.iter().copied().enumerate() {
        mono(
            ui,
            pos2(x + width / 2., row.center().y),
            Align2::CENTER_CENTER,
            names[ch],
            DARK.strong,
        );
        for (glyph, delta, left, enabled) in [
            ("−", -1, x + 1., slots[ch] > 1),
            ("+", 1, x + width - 18., slots[ch] < 4),
        ] {
            let rect = Rect::from_min_size(pos2(left, row.top() + 2.), vec2(17., 22.));
            if ui.clip_rect().intersects(rect) {
                let response =
                    ui.interact(rect, ui.make_persistent_id((ch, delta)), Sense::click());
                response.widget_info(|| {
                    WidgetInfo::labeled(
                        Role::Button,
                        enabled,
                        format!("{} effect columns {glyph}", names[ch]),
                    )
                });
                let ink = if enabled && response.hovered() {
                    DARK.accent_text
                } else {
                    DARK.muted
                };
                mono(ui, rect.center(), Align2::CENTER_CENTER, glyph, ink);
                if response
                    .on_hover_text(format!("{} effect columns · {}", names[ch], slots[ch]))
                    .clicked()
                    && enabled
                {
                    change = Some((ch, delta));
                }
            }
        }
        x += width;
    }
    ui.set_clip_rect(clip);
    ui.painter().rect_filled(
        cell_rect(row, gutter, INDEX).with_max_y(row.bottom()),
        0,
        DARK.raised,
    );
    mono(
        ui,
        pos2(gutter + 3., row.center().y),
        Align2::LEFT_CENTER,
        "Row",
        DARK.muted,
    );
    change
}

fn row_fill(index: usize, playing: bool) -> Color32 {
    if playing {
        DARK.accent_subtle
    } else if index.is_multiple_of(4) {
        DARK.stripe
    } else {
        DARK.sunken
    }
}

fn grid_row(ui: &mut Ui, width: f32, index: usize, playing: bool) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
    ui.painter().rect_filled(rect, 0, row_fill(index, playing));
    rect
}

fn index_label(ui: &Ui, row: Rect, gutter: f32, index: usize, playing: bool) {
    ui.painter()
        .rect_filled(cell_rect(row, gutter, INDEX), 0, row_fill(index, playing));
    mono(
        ui,
        pos2(gutter + 7., row.center().y),
        Align2::LEFT_CENTER,
        format!("{index:02X}"),
        if playing {
            DARK.accent_text
        } else {
            DARK.muted
        },
    );
}

fn cell_rect(row: Rect, x: f32, width: f32) -> Rect {
    Rect::from_min_size(pos2(x, row.top()), vec2(width, ROW))
}

fn cell(ui: &Ui, rect: Rect, id: Id, selected: bool, label: &str, sense: Sense) -> Response {
    let response = ui.interact(rect, id, sense);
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

pub(super) fn note_name(note: Note) -> String {
    const PITCHES: [&str; 12] = [
        "C-", "C#", "D-", "D#", "E-", "F-", "F#", "G-", "G#", "A-", "A#", "B-",
    ];
    match note {
        Note::Empty => "...".into(),
        Note::Off => "OFF".into(),
        Note::Pitch(pitch) => format!("{}{}", PITCHES[usize::from(pitch % 12)], pitch / 12),
    }
}

fn field_labels(row: Option<&top_music::Row>, slots: usize) -> Vec<String> {
    let byte =
        |value: Option<u8>| value.map_or_else(|| "..".to_owned(), |byte| format!("{byte:02X}"));
    let fixed = [
        note_name(row.map_or(Note::Empty, |r| r.note)),
        byte(row.and_then(|r| r.instrument.map(|id| id.0))),
        byte(row.and_then(|r| r.volume)),
    ];
    fixed
        .into_iter()
        .chain((0..slots).map(|i| {
            row.and_then(|r| r.effects.get(i).copied().flatten())
                .map_or_else(
                    || "....".to_owned(),
                    |fx| format!("{:02X}{:02X}", fx.command, fx.value),
                )
        }))
        .collect()
}

fn paint_fields(
    ui: &Ui,
    rect: Rect,
    labels: &[String],
    field: Field,
    pending: &str,
    selected: bool,
) -> Vec<(Rect, Field)> {
    let mut x = rect.left() + PAD;
    labels
        .iter()
        .enumerate()
        .map(|(i, label)| {
            let (slot, width) = match i {
                0 => (Field::Note, 3.),
                1 => (Field::Instrument, 2.),
                2 => (Field::Volume, 2.),
                _ => (Field::Effect(i - 3), 4.),
            };
            let advance = width * GLYPH + GAP;
            let field_rect = cell_rect(rect, x - GAP / 2., advance);
            let active = selected && field == slot;
            if active {
                ui.painter()
                    .rect_filled(field_rect.shrink2(vec2(0., 3.)), 0, DARK.accent_subtle);
            }
            let label = if active && !pending.is_empty() {
                pending
            } else {
                label
            };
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
            x += advance;
            (field_rect, slot)
        })
        .collect()
}
