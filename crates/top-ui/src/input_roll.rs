// SPDX-License-Identifier: MPL-2.0
//! The movie editor. The desktop supplies a bounded page, never a machine or
//! a movie file. The outlined selection is independent of the playback head.
//! A stroke paints a single button over an inclusive span in either direction.

use std::{collections::VecDeque, ops::Range};

use egui::{Align, Context, DragValue, Grid, Id, ScrollArea, Ui, Window};
use top_host_api::HostEventKind;
use top_i18n::t;

use crate::design::{self, Button, size, space, text};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Pad {
    pub seat: u8,
    pub port: u32,
}

pub struct Column {
    pub pad: Pad,
    pub buttons: Vec<(u16, String)>,
}

pub struct Row {
    pub turn: u64,
    pub pads: Vec<u16>,
    pub others: usize,
}

#[derive(Clone)]
pub struct Sample {
    pub turn: u64,
    pub index: usize,
    pub kind: HostEventKind,
}

pub struct Page {
    pub turns: Range<u64>,
    pub focus: u64,
    pub current: Option<u64>,
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    pub samples: Vec<Sample>,
    pub markers: Vec<(u64, String)>,
    pub keyframes: Vec<u64>,
    pub rerecords: u64,
}

#[derive(Debug, Eq, PartialEq)]
pub enum Action {
    Page(u64),
    Seek(u64),
    Paint {
        turns: Range<u64>,
        pad: Pad,
        mask: u16,
        pressed: bool,
    },
    Insert {
        at: u64,
        count: u64,
        hold: bool,
    },
    Delete(Range<u64>),
    Marker(u64, Option<String>),
    Sample {
        turn: u64,
        index: usize,
        kind: HostEventKind,
    },
    Close,
}

#[derive(Clone, Copy)]
struct Stroke {
    pad: Pad,
    mask: u16,
    first: u64,
    last: u64,
    pressed: bool,
}

impl Stroke {
    fn turns(self) -> Range<u64> {
        self.first.min(self.last)..self.first.max(self.last) + 1
    }

    fn finish(self) -> Action {
        Action::Paint {
            turns: self.turns(),
            pad: self.pad,
            mask: self.mask,
            pressed: self.pressed,
        }
    }
}

#[derive(Default)]
pub struct Panel {
    page: Option<Page>,
    selected: u64,
    target: u64,
    count: u64,
    hold: bool,
    label: String,
    stroke: Option<Stroke>,
    sample: Option<Sample>,
    reveal: bool,
}

impl Panel {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.page.is_some()
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn update(&mut self, page: Page) {
        self.reveal = self.page.is_none() || page.focus != self.selected;
        self.select(&page, page.focus);
        self.count = self.count.max(1);
        self.page = Some(page);
    }

    fn select(&mut self, page: &Page, turn: u64) {
        self.selected = turn;
        self.target = turn;
        self.label = page
            .markers
            .iter()
            .find(|(t, _)| *t == turn)
            .map(|(_, label)| label.clone())
            .unwrap_or_default();
        self.sample = None;
        self.stroke = None;
    }

    pub fn show(&mut self, ctx: &Context, busy: bool) -> Option<Action> {
        let page = self.page.take()?;
        let mut action = None;
        Window::new(t!("shell-roll-title"))
            .id(Id::unique("input roll"))
            .default_size([840., 480.])
            .collapsible(false)
            .show(ctx, |ui| {
                design::comfortable(ui);
                if busy {
                    self.stroke = None;
                    ui.label(text::label(t!("shell-roll-busy")));
                }
                ui.add_enabled_ui(!busy, |ui| {
                    self.toolbar(ui, &page, &mut action);
                    self.edit_bar(ui, &page, &mut action);
                    self.samples(ui, &page, &mut action);
                    ui.separator();
                    ui.label(text::help(t!("shell-roll-hint")));
                    ScrollArea::both()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            self.grid(ui, &page, &mut action);
                        });
                });
            });
        self.page = Some(page);
        action
    }

    fn toolbar(&mut self, ui: &mut Ui, page: &Page, action: &mut Option<Action>) {
        ui.horizontal_wrapped(|ui| {
            if let Some(turn) = page.current {
                if ui
                    .add(Button::ghost(&t!("shell-roll-current", turn = turn)))
                    .clicked()
                {
                    *action = Some(Action::Page(turn));
                }
            } else {
                ui.label(text::label(t!("shell-roll-stale")));
            }
            ui.label(text::help(t!(
                "shell-roll-counts",
                end = page.turns.end,
                count = page.rerecords
            )));
            if ui
                .add(Button::secondary(&t!("shell-roll-finish")))
                .clicked()
            {
                *action = Some(Action::Close);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let first = page.rows.first().map_or(page.turns.start, |r| r.turn);
            let last = page.rows.last().map_or(page.turns.end, |r| r.turn + 1);
            let step = page.rows.len() as u64;
            if ui
                .add_enabled(first > page.turns.start, Button::ghost("←"))
                .clicked()
            {
                *action = Some(Action::Page(
                    first.saturating_sub(step / 2).max(page.turns.start),
                ));
            }
            if ui
                .add_enabled(last < page.turns.end, Button::ghost("→"))
                .clicked()
            {
                *action = Some(Action::Page(
                    last.saturating_add(step / 2).min(page.turns.end),
                ));
            }
            ui.label(text::label(t!("shell-roll-turn")));
            ui.add(DragValue::new(&mut self.target).range(page.turns.start..=page.turns.end));
            if ui.add(Button::secondary(&t!("shell-roll-show"))).clicked() {
                *action = Some(Action::Page(self.target));
            }
            if ui.add(Button::primary(&t!("shell-roll-seek"))).clicked() {
                *action = Some(Action::Seek(self.target));
            }
            if !page.markers.is_empty() {
                egui::ComboBox::from_id_salt("roll markers")
                    .selected_text(t!("shell-roll-markers"))
                    .show_ui(ui, |ui| {
                        for (turn, name) in &page.markers {
                            if ui
                                .selectable_label(*turn == self.selected, format!("{turn}  {name}"))
                                .clicked()
                            {
                                *action = Some(Action::Page(*turn));
                            }
                        }
                    });
            }
        });
    }

    fn edit_bar(&mut self, ui: &mut Ui, page: &Page, action: &mut Option<Action>) {
        let at = self.selected;
        ui.horizontal_wrapped(|ui| {
            ui.label(text::mono(format!("#{at}")));
            ui.add(DragValue::new(&mut self.count).range(1..=u64::from(u32::MAX)));
            ui.checkbox(&mut self.hold, t!("shell-roll-hold"));
            if ui
                .add(Button::secondary(&t!("shell-roll-insert")))
                .clicked()
            {
                *action = Some(Action::Insert {
                    at,
                    count: self.count,
                    hold: self.hold,
                });
            }
            let valid = self.count <= page.turns.end - at;
            if ui
                .add_enabled(valid, Button::danger(&t!("shell-roll-delete")))
                .clicked()
            {
                *action = Some(Action::Delete(at..at + self.count));
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.label)
                    .desired_width(140.)
                    .hint_text(t!("shell-roll-marker")),
            );
            if ui.add(Button::secondary(&t!("shell-roll-set"))).clicked() {
                *action = Some(Action::Marker(at, Some(self.label.clone())));
            }
            let marked = page.markers.iter().any(|(turn, _)| *turn == at);
            if ui
                .add_enabled(marked, Button::ghost(&t!("shell-roll-remove")))
                .clicked()
            {
                *action = Some(Action::Marker(at, None));
            }
        });
    }

    fn grid(&mut self, ui: &mut Ui, page: &Page, action: &mut Option<Action>) {
        Grid::new("input roll grid")
            .striped(true)
            .spacing([space::SM, space::XXS])
            .show(ui, |ui| {
                ui.label(text::label(t!("shell-roll-turn")));
                ui.label(text::label(t!("shell-roll-others")));
                for group in &page.columns {
                    ui.label(text::label(t!(
                        "shell-roll-pad",
                        seat = u16::from(group.pad.seat) + 1,
                        port = u64::from(group.pad.port) + 1
                    )));
                }
                ui.label(text::label(t!("shell-roll-marker")));
                ui.end_row();
                for row in &page.rows {
                    self.row(ui, page, row, action);
                }
                if page
                    .rows
                    .last()
                    .is_none_or(|row| row.turn + 1 == page.turns.end)
                {
                    self.turn(ui, page, page.turns.end);
                    ui.label(text::help(t!("shell-roll-end")));
                    for _ in &page.columns {
                        ui.label("");
                    }
                    marker(ui, page, page.turns.end);
                    ui.end_row();
                }
            });
        if ui.input(|input| !input.pointer.primary_down())
            && let Some(stroke) = self.stroke.take()
        {
            *action = Some(stroke.finish());
        }
    }

    fn turn(&mut self, ui: &mut Ui, page: &Page, turn: u64) {
        let head = if page.current == Some(turn) {
            "→"
        } else {
            ""
        };
        let key = if page.keyframes.contains(&turn) {
            "◆"
        } else {
            ""
        };
        let selected = self.selected == turn;
        let response = ui.selectable_label(selected, text::mono(format!("{head}{key} {turn}")));
        if response.clicked() {
            self.select(page, turn);
        }
        if selected && self.reveal {
            response.scroll_to_me(Some(Align::Center));
            self.reveal = false;
        }
    }

    fn row(&mut self, ui: &mut Ui, page: &Page, row: &Row, action: &mut Option<Action>) {
        self.turn(ui, page, row.turn);
        ui.label(text::mono(row.others.to_string()));
        for (group, &buttons) in page.columns.iter().zip(&row.pads) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = space::XXS;
                for &(mask, ref name) in &group.buttons {
                    let pad = group.pad;
                    let down = buttons & mask != 0;
                    let painted = self
                        .stroke
                        .filter(|s| s.pad == pad && s.mask == mask && s.turns().contains(&row.turn))
                        .map_or(down, |s| s.pressed);
                    let response = ui.add(
                        egui::Button::selectable(painted, name.as_str())
                            .min_size(egui::Vec2::splat(size::CONTROL_SM)),
                    );
                    let stroke = Stroke {
                        pad,
                        mask,
                        first: row.turn,
                        last: row.turn,
                        pressed: !down,
                    };
                    if self.stroke.is_none()
                        && response.is_pointer_button_down_on()
                        && ui.input(|input| input.pointer.primary_down())
                    {
                        self.stroke = Some(stroke);
                    } else if response.clicked() && self.stroke.is_none() {
                        *action = Some(stroke.finish());
                    }
                    if response.contains_pointer()
                        && let Some(s) = &mut self.stroke
                        && s.pad == pad
                        && s.mask == mask
                    {
                        s.last = row.turn;
                    }
                }
            });
        }
        marker(ui, page, row.turn);
        ui.end_row();
    }

    fn samples(&mut self, ui: &mut Ui, page: &Page, action: &mut Option<Action>) {
        let mut samples = page
            .samples
            .iter()
            .filter(|s| s.turn == self.selected)
            .peekable();
        if samples.peek().is_none() {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for sample in samples {
                let name = format!("{} · {}", sample.index, device(&sample.kind));
                if ui.add(Button::ghost(&name).small()).clicked() {
                    self.sample = Some(sample.clone());
                }
            }
        });
        if let Some(sample) = &mut self.sample {
            ui.horizontal_wrapped(|ui| {
                edit_sample(ui, &mut sample.kind);
                if ui.add(Button::secondary(&t!("shell-roll-apply"))).clicked() {
                    *action = Some(Action::Sample {
                        turn: sample.turn,
                        index: sample.index,
                        kind: sample.kind.clone(),
                    });
                }
            });
        }
    }
}

fn marker(ui: &mut Ui, page: &Page, turn: u64) {
    let name = page.markers.iter().find(|(at, _)| *at == turn);
    ui.label(text::body(name.map_or("", |(_, label)| label.as_str())));
}

fn device(kind: &HostEventKind) -> String {
    match kind {
        HostEventKind::Mouse { .. } => t!("shell-roll-mouse"),
        HostEventKind::Gun { .. } => t!("shell-roll-gun"),
        HostEventKind::Paddle { .. } => t!("shell-roll-paddle"),
        HostEventKind::Device { .. } => t!("shell-roll-device"),
        _ => t!("shell-roll-keyboard"),
    }
}

fn edit_sample(ui: &mut Ui, kind: &mut HostEventKind) {
    match kind {
        HostEventKind::Mouse {
            dx, dy, buttons, ..
        } => {
            ui.add(DragValue::new(dx).prefix("ΔX "));
            ui.add(DragValue::new(dy).prefix("ΔY "));
            ui.add(DragValue::new(buttons).prefix(t!("shell-roll-buttons")));
        }
        HostEventKind::Gun { input, .. } => {
            ui.add(DragValue::new(&mut input.x).prefix("X "));
            ui.add(DragValue::new(&mut input.y).prefix("Y "));
            ui.add(DragValue::new(&mut input.buttons).prefix(t!("shell-roll-buttons")));
            ui.checkbox(&mut input.offscreen, t!("shell-roll-offscreen"));
        }
        HostEventKind::Paddle { position, fire, .. } => {
            ui.add(DragValue::new(position));
            ui.checkbox(fire, t!("shell-roll-fire"));
        }
        HostEventKind::Device { input, .. } => {
            ui.add(DragValue::new(&mut input.actions).prefix(t!("shell-roll-buttons")));
            for (slot, axis) in input.axes.iter_mut().enumerate() {
                ui.add(DragValue::new(axis).prefix(format!("[{slot}] ")));
            }
        }
        HostEventKind::Keys { down, .. } => {
            // Editing one bit avoids passing a 64-bit key mask through f64.
            let id = ui.scope_id().with("roll key");
            let mut code = ui.data_mut(|data| data.get_temp::<u8>(id).unwrap_or_default());
            ui.add(DragValue::new(&mut code));
            ui.data_mut(|data| data.insert_temp(id, code));
            let mut held = down.contains(code);
            if ui.checkbox(&mut held, t!("shell-roll-held")).changed() {
                *down = if held {
                    down.with(code)
                } else {
                    down.without(code)
                };
            }
        }
        HostEventKind::Ps2Byte { byte, .. } => {
            ui.add(DragValue::new(byte));
        }
        HostEventKind::SaturnKey { code, down, .. } => {
            ui.add(DragValue::new(code));
            ui.checkbox(down, t!("shell-roll-held"));
        }
        HostEventKind::XbandKey { scan, .. } => {
            for byte in scan {
                ui.add(DragValue::new(byte));
            }
        }
        HostEventKind::ScKeyboard { rows, reset } => {
            for row in rows {
                ui.add(DragValue::new(row).range(0..=4095));
            }
            ui.checkbox(reset, t!("shell-roll-reset"));
        }
        _ => {}
    }
}

/// Live locked-time bench. A turn belongs to the seat that completed the
/// field, so each machine has its own field numbers and independent history.
pub struct Field {
    pub seat: u8,
    pub field: u64,
    pub turn: u64,
    pub pads: Vec<(u32, String)>,
    pub others: usize,
}

#[derive(Default)]
pub struct Fields {
    open: bool,
    seat: u8,
    rows: VecDeque<Field>,
}

impl Fields {
    pub fn open(&mut self) {
        self.open = true;
        self.rows.clear();
    }

    pub fn clear(&mut self) {
        self.rows.clear();
    }

    pub fn push(&mut self, field: Field) {
        if self.open {
            if self.rows.len() == 512 {
                self.rows.pop_front();
            }
            self.rows.push_back(field);
        }
    }

    /// True on close, to unsubscribe the bench.
    pub fn show(&mut self, ctx: &Context, seats: u8) -> bool {
        if !self.open || seats == 0 {
            self.open = false;
            return false;
        }
        let mut open = true;
        self.seat = self.seat.min(seats - 1);
        Window::new(t!("shell-roll-title"))
            .id(Id::unique("bench input roll"))
            .default_size([560., 360.])
            .open(&mut open)
            .show(ctx, |ui| {
                design::comfortable(ui);
                ui.horizontal(|ui| {
                    for seat in 0..seats {
                        ui.selectable_value(
                            &mut self.seat,
                            seat,
                            t!("shell-roll-seat", seat = u16::from(seat) + 1),
                        );
                    }
                });
                ui.label(text::help(t!("shell-roll-live")));
                ScrollArea::both().show(ui, |ui| {
                    Grid::new("bench fields").striped(true).show(ui, |ui| {
                        ui.label(text::label(t!("shell-roll-field")));
                        ui.label(text::label(t!("shell-roll-turn")));
                        ui.label(text::label(t!("shell-roll-others")));
                        ui.label(text::label(t!("shell-roll-device")));
                        ui.end_row();
                        for row in self.rows.iter().rev().filter(|row| row.seat == self.seat) {
                            ui.label(text::mono(row.field.to_string()));
                            ui.label(text::mono(row.turn.to_string()));
                            ui.label(text::mono(row.others.to_string()));
                            ui.horizontal(|ui| {
                                for (port, buttons) in &row.pads {
                                    ui.label(text::mono(format!(
                                        "P{}  {buttons}",
                                        u64::from(*port) + 1
                                    )));
                                }
                            });
                            ui.end_row();
                        }
                    });
                });
            });
        self.open = open;
        !open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Page {
        Page {
            turns: 30..32,
            focus: 31,
            current: Some(30),
            columns: vec![],
            rows: vec![],
            samples: vec![],
            markers: vec![(31, "Door".into())],
            keyframes: vec![],
            rerecords: 3,
        }
    }

    #[test]
    fn input_roll_selection_and_marker_draft_follow_the_acknowledged_page() {
        let mut panel = Panel::default();
        panel.update(page());
        assert_eq!(panel.target, 31);
        assert_eq!(panel.label, "Door");
        panel.select(&page(), 32);
        assert_eq!(panel.selected, 32);
        assert!(panel.label.is_empty());
        assert_eq!(panel.page.as_ref().unwrap().current, Some(30));
        panel.update(Page {
            focus: 32,
            current: None,
            ..page()
        });
        assert_eq!(panel.target, 32);
        panel.close();
        assert!(!panel.is_open());
        assert!(panel.stroke.is_none());
    }

    #[test]
    fn input_roll_drag_paints_one_button_in_either_direction() {
        let pad = Pad { seat: 1, port: 2 };
        for (first, last, expected) in [(8, 8, 8..9), (8, 4, 4..9), (4, 8, 4..9)] {
            let stroke = Stroke {
                pad,
                first,
                last,
                mask: 16,
                pressed: false,
            };
            assert_eq!(
                stroke.finish(),
                Action::Paint {
                    turns: expected,
                    pad,
                    mask: 16,
                    pressed: false,
                }
            );
        }
    }

    #[test]
    fn input_roll_live_fields_are_bounded_and_reset_on_timeline_changes() {
        let mut fields = Fields::default();
        let row = |turn| Field {
            seat: 1,
            field: turn / 2,
            turn,
            pads: Vec::new(),
            others: 0,
        };
        fields.push(row(0));
        assert!(fields.rows.is_empty());
        fields.open();
        for turn in 0..600 {
            fields.push(row(turn));
        }
        assert_eq!(fields.rows.len(), 512);
        assert_eq!(fields.rows[0].turn, 88);
        fields.clear();
        assert!(fields.rows.is_empty());
    }
}
