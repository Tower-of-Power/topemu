// SPDX-License-Identifier: MPL-2.0
//! A row-aligned projection of the tracker, with edits committed on release.
mod notes;
mod paint;

use std::{ops::RangeInclusive, time::Instant};

use egui::{ComboBox, Id, Key, ScrollArea, Ui, Vec2, vec2};
use top_music::Note;

use super::{Field, Music, Position};
use crate::design::{Toggle, space};
use notes::{EditNotes, Span, Timeline};
use paint::{Canvas, KEY_HEIGHT, KEYBOARD, RULER, VELOCITY};

pub(super) struct Roll {
    pub active: bool,
    song: bool,
    ghosts: bool,
    pitch: Option<u8>,
    focus: Option<Id>,
    viewport: Vec2,
    offset: Vec2,
    drag: Option<Drag>,
}

impl Default for Roll {
    fn default() -> Self {
        Self {
            active: false,
            song: false,
            ghosts: true,
            pitch: None,
            focus: None,
            viewport: Vec2::ZERO,
            offset: Vec2::ZERO,
            drag: None,
        }
    }
}

impl Roll {
    pub fn reset_project(&mut self) {
        self.pitch = None;
        self.offset = Vec2::ZERO;
        self.reveal();
    }

    pub fn reveal(&mut self) {
        self.pitch = None;
        self.drag = None;
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
}

#[derive(Clone, Copy)]
enum Drag {
    Band {
        column: usize,
        pitch: u8,
    },
    Move {
        span: Span,
        column: usize,
        pitch: u8,
        copy: bool,
    },
    Resize(Span),
    Velocity(usize),
}

enum Input {
    Pick(usize, u8),
    Add(usize, u8),
    Start(Drag),
    Velocity(usize, u8),
}

#[derive(Default, Debug)]
pub(super) struct RollCount {
    pub columns: usize,
    pub semitones: usize,
    pub notes: usize,
}

struct Selection {
    rows: RangeInclusive<usize>,
    pitches: RangeInclusive<u8>,
}

impl Selection {
    fn contains(&self, span: Span) -> bool {
        self.rows.contains(&span.start) && self.pitches.contains(&span.pitch)
    }
}

impl Music {
    pub(super) fn set_roll(&mut self, active: bool, ui: &Ui) {
        if self.roll.active == active {
            return;
        }
        self.roll.active = active;
        self.roll.pitch = None;
        self.roll.reveal();
        self.pattern.reveal = true;
        self.orders_focused = false;
        self.digits.clear();
        ui.memory_mut(|mem| {
            if let Some(id) = mem.focused() {
                mem.surrender_focus(id);
            }
        });
    }

    pub(super) fn roll_key(&mut self, ui: &Ui, now: Instant) -> bool {
        if !self.roll.active
            || !ui.memory(|m| m.focused().is_some() && m.focused() == self.roll.focus)
        {
            return false;
        }
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Delete)) {
            let at = self.cursor;
            let timeline = self.roll_timeline();
            let column = timeline.column(at.order, at.row).unwrap();
            let spans = self.roll_selection(&timeline).map_or_else(
                || {
                    timeline
                        .spans(at.channel, column..column + 1)
                        .filter(|span| span.start == column)
                        .collect()
                },
                |selection| {
                    timeline
                        .spans(
                            at.channel,
                            *selection.rows.start()..selection.rows.end() + 1,
                        )
                        .filter(|&span| selection.contains(span))
                        .collect()
                },
            );
            self.roll_edit(EditNotes::Clear(spans), at, now);
        }
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.roll.reveal();
            self.block.anchor = None;
            self.block.pitch_selection = None;
        }
        true
    }

    fn roll_timeline(&self) -> Timeline<'_> {
        let at = self.cursor;
        Timeline::new(
            &self.project.song.subsongs[at.subsong],
            at.order,
            self.roll.song,
        )
    }

    fn roll_selection(&self, timeline: &Timeline<'_>) -> Option<Selection> {
        let (row, _) = self.block.anchor?;
        let at = self.cursor;
        let (order, pitches) = self
            .block
            .pitch_selection
            .clone()
            .unwrap_or((at.order, 0..=119));
        let (rows, _) = self.block_bounds();
        let cursor = timeline.column(at.order, at.row)?;
        let anchor = timeline.column(order, row).or_else(|| {
            timeline.column(
                at.order,
                if order < at.order {
                    *rows.start()
                } else {
                    *rows.end()
                },
            )
        })?;
        Some(Selection {
            rows: anchor.min(cursor)..=anchor.max(cursor),
            pitches,
        })
    }

    fn roll_edit(&mut self, edit: EditNotes, cursor: Position, now: Instant) -> bool {
        let result = {
            let timeline = self.roll_timeline();
            edit.rows(&timeline, self.cursor.channel)
                .and_then(|rows| timeline.patches(self.cursor.channel, self.clone_on_edit, rows))
        };
        match result {
            Ok(patches) => {
                let accepted = self.apply_order_rows(patches, now);
                if accepted {
                    self.cursor = cursor;
                }
                accepted
            }
            Err(error) => {
                self.status(error);
                false
            }
        }
    }

    pub(super) fn piano_roll(&mut self, ui: &mut Ui, now: Instant) -> RollCount {
        let before = self.cursor.channel;
        let was_song = self.roll.song;
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("piano roll channel")
                .selected_text(self.song().target.channel_names()[self.cursor.channel])
                .show_ui(ui, |ui| {
                    for (ch, name) in self
                        .song()
                        .target
                        .channel_names()
                        .iter()
                        .copied()
                        .enumerate()
                    {
                        ui.selectable_value(&mut self.cursor.channel, ch, name);
                    }
                });
            ui.separator();
            ui.selectable_value(&mut self.roll.song, false, "Pattern");
            ui.selectable_value(&mut self.roll.song, true, "Song");
            ui.add(Toggle::new(&mut self.roll.ghosts, "Ghosts"));
        });
        ui.add_space(space::XS);
        if self.cursor.channel != before {
            self.block.anchor = None;
            self.block.pitch_selection = None;
            self.roll.pitch = None;
            self.pattern.reveal = true;
        }
        if was_song != self.roll.song {
            self.pattern.reveal = true;
        }
        self.show_roll_canvas(ui, now)
    }

    #[allow(clippy::too_many_lines)] // Keep scroll geometry, focus and pointer input in one pass.
    fn show_roll_canvas(&mut self, ui: &mut Ui, now: Instant) -> RollCount {
        let at = self.cursor;
        let timeline = self.roll_timeline();
        let cursor = timeline.column(at.order, at.row).unwrap();
        let pitch = self
            .roll
            .pitch
            .or_else(|| {
                timeline
                    .row(at.channel, cursor)
                    .and_then(|row| match row.note {
                        Note::Pitch(pitch) => Some(pitch),
                        _ => None,
                    })
            })
            .unwrap_or(self.octave * 12);
        let step = (ui.available_width() - KEYBOARD) / paint::px(timeline.len().clamp(8, 24));
        let step = step.clamp(24., 68.);
        let width = paint::px(timeline.len()) * step + KEYBOARD;
        let height = ui.available_height().max(1.);
        let mut area = ScrollArea::both()
            .id_salt("piano roll canvas")
            .auto_shrink([false; 2])
            .max_height(height)
            .animated(false);
        if self.pattern.reveal {
            let x = paint::px(cursor) * step;
            let y = f32::from(119 - pitch) * KEY_HEIGHT;
            let visible = self.roll.viewport - vec2(KEYBOARD, RULER + VELOCITY);
            let mut offset = self.roll.offset;
            if was_outside(x, step, offset.x, visible.x) {
                offset.x = (x - visible.x.max(0.) / 2.).max(0.);
            }
            if self.roll.pitch.is_none() || was_outside(y, KEY_HEIGHT, offset.y, visible.y) {
                offset.y = (y - visible.y.max(height - RULER - VELOCITY) / 2.).max(0.);
            }
            area = area.scroll_offset(offset);
        }
        let selection = self.roll_selection(&timeline);
        let play = self
            .playhead
            .filter(|p| p.subsong == at.subsong)
            .and_then(|p| timeline.column(p.order, p.row));
        let focus =
            self.pattern.reveal && !self.orders_focused && ui.memory(|m| m.focused().is_none());
        let output = area.show_viewport(ui, |ui, viewport| {
            let canvas = Canvas::new(
                ui,
                viewport,
                width,
                step,
                timeline.len(),
                self.song().target,
            );
            canvas.paint(
                ui,
                &timeline,
                at,
                cursor,
                selection.as_ref(),
                play,
                self.roll.ghosts,
                self.roll.song,
                self.roll.drag,
                focus,
            )
        });
        let (canvas, drawn) = output.inner;
        self.roll.offset = output.state.clamped_offset();
        self.roll.viewport = output.inner_rect.size();
        self.roll.pitch = Some(pitch);
        self.pattern.reveal = false;
        if drawn.focus.is_some() {
            self.roll.focus = drawn.focus;
        }
        if let Some(input) = drawn.input {
            match input {
                Input::Start(drag) => self.roll.drag = Some(drag),
                Input::Pick(column, pitch) => self.pick_roll(column, pitch),
                Input::Add(column, pitch) => {
                    let target = self.roll_timeline().position(at, column);
                    if let Some(instrument) = self.selected_instrument() {
                        if self.roll_edit(
                            EditNotes::Add {
                                column,
                                pitch,
                                instrument,
                            },
                            target,
                            now,
                        ) {
                            self.pick_roll(column, pitch);
                        }
                    } else {
                        self.status("Select a compatible instrument to add a note");
                    }
                }
                Input::Velocity(column, value) => {
                    let target = self.roll_timeline().position(at, column);
                    self.roll_edit(EditNotes::Velocity { column, value }, target, now);
                }
            }
        }
        if let Some(drag) = self.roll.drag
            && !ui.input(|input| input.pointer.primary_down())
        {
            self.roll.drag = None;
            if ui.is_enabled()
                && let Some(pos) = ui.input(|input| {
                    input
                        .pointer
                        .primary_released()
                        .then(|| input.pointer.interact_pos())
                        .flatten()
                })
            {
                self.finish_roll_drag(drag, &canvas, pos, now);
            }
        }
        drawn.count
    }

    fn pick_roll(&mut self, column: usize, pitch: u8) {
        self.cursor = self.roll_timeline().position(self.cursor, column);
        self.block.anchor = None;
        self.block.pitch_selection = None;
        self.roll.pitch = Some(pitch);
        self.field = Field::Note;
        self.orders_focused = false;
    }

    fn finish_roll_drag(&mut self, drag: Drag, canvas: &Canvas, pos: egui::Pos2, now: Instant) {
        let at = self.cursor;
        let timeline = self.roll_timeline();
        let (column, pitch) = canvas.point(pos);
        let target = timeline.position(at, column);
        match drag {
            Drag::Band {
                column: start,
                pitch: anchor,
            } => {
                let (order, anchor_row) = timeline.address(start);
                self.cursor = target;
                self.block.anchor = Some((anchor_row, at.channel));
                self.block.pitch_selection = Some((order, anchor.min(pitch)..=anchor.max(pitch)));
                self.roll.pitch = Some(pitch);
            }
            Drag::Velocity(column) => {
                let target = timeline.position(at, column);
                self.roll_edit(
                    EditNotes::Velocity {
                        column,
                        value: canvas.velocity(at.channel, pos.y),
                    },
                    target,
                    now,
                );
            }
            Drag::Resize(span) => {
                let target = timeline.position(at, span.start);
                self.roll_edit(
                    EditNotes::Resize {
                        span,
                        end: canvas.edge(pos.x),
                    },
                    target,
                    now,
                );
            }
            Drag::Move {
                span,
                column: start,
                pitch: anchor,
                copy,
            } => {
                let delta = isize::try_from(column).unwrap() - isize::try_from(start).unwrap();
                let semitones = i8::try_from(i16::from(pitch) - i16::from(anchor)).unwrap();
                let notes = self
                    .roll_selection(&timeline)
                    .filter(|selection| selection.contains(span))
                    .map_or_else(
                        || vec![span],
                        |selection| {
                            timeline
                                .spans(
                                    at.channel,
                                    *selection.rows.start()..selection.rows.end() + 1,
                                )
                                .filter(|&span| selection.contains(span))
                                .collect()
                        },
                    );
                let dest = span
                    .start
                    .saturating_add_signed(delta)
                    .min(timeline.len() - 1);
                let pitch = span.pitch.saturating_add_signed(semitones);
                let target = timeline.position(at, dest);
                if self.roll_edit(
                    EditNotes::Move {
                        notes,
                        columns: delta,
                        semitones,
                        copy,
                    },
                    target,
                    now,
                ) {
                    self.pick_roll(dest, pitch);
                }
            }
        }
    }
}

fn was_outside(value: f32, size: f32, offset: f32, visible: f32) -> bool {
    value < offset || value + size > offset + visible
}

#[cfg(test)]
mod tests;
