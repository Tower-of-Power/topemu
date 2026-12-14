// SPDX-License-Identifier: MPL-2.0
use std::ops::Range;

use egui::{
    Align2, Color32, CursorIcon, FontId, Id, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, pos2, vec2,
};
use top_music::{Note, Row};

use super::{Drag, Input, Position, RollCount, Selection, Span, Timeline};
use crate::{
    design::{self, DARK, radius, text},
    music::grid::note_name,
};

pub(super) const KEYBOARD: f32 = 52.;
pub(super) const KEY_HEIGHT: f32 = 18.;
pub(super) const RULER: f32 = 23.;
pub(super) const VELOCITY: f32 = 58.;
const PITCHES: u8 = 120;

pub(super) struct Canvas {
    origin: Pos2,
    grid: Rect,
    velocity: Rect,
    step: f32,
    columns: Range<usize>,
    keys: Range<usize>,
    length: usize,
    layout: top_music::Layout,
}

#[derive(Default)]
pub(super) struct Drawn {
    pub count: RollCount,
    pub focus: Option<Id>,
    pub input: Option<Input>,
}

#[allow(clippy::cast_precision_loss)]
pub(super) fn px(value: usize) -> f32 {
    // At most 256*256 columns and 120 semitones.
    value as f32
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn index(value: f32, limit: usize) -> usize {
    (value as usize).min(limit)
}

impl Canvas {
    pub fn new(
        ui: &mut Ui,
        viewport: Rect,
        width: f32,
        step: f32,
        length: usize,
        layout: top_music::Layout,
    ) -> Self {
        let start = ui.cursor().min;
        let size = vec2(width, RULER + f32::from(PITCHES) * KEY_HEIGHT + VELOCITY);
        ui.set_min_size(size);
        let origin = start + vec2(KEYBOARD, RULER);
        let view = viewport
            .translate(start.to_vec2())
            .intersect(ui.clip_rect());
        let velocity = Rect::from_min_max(
            pos2(
                view.left() + KEYBOARD,
                (view.bottom() - VELOCITY).max(view.top() + RULER),
            ),
            view.right_bottom(),
        );
        let grid = Rect::from_min_max(
            pos2(velocity.left(), view.top() + RULER),
            pos2(view.right(), velocity.top()),
        );
        let extent = |min: f32, max: f32, size, limit| {
            index(min / size, limit)..index(f32::ceil(max / size), limit)
        };
        let columns = extent(
            grid.left() - origin.x,
            grid.right() - origin.x,
            step,
            length,
        );
        let keys = extent(
            grid.top() - origin.y,
            grid.bottom() - origin.y,
            KEY_HEIGHT,
            usize::from(PITCHES),
        );
        Self {
            origin,
            grid,
            velocity,
            step,
            columns,
            keys,
            length,
            layout,
        }
    }

    pub fn point(&self, pos: Pos2) -> (usize, u8) {
        let col = index((pos.x - self.origin.x) / self.step, self.length - 1);
        let key = index(
            (pos.y - self.origin.y) / KEY_HEIGHT,
            usize::from(PITCHES - 1),
        );
        (col, PITCHES - 1 - u8::try_from(key).unwrap())
    }

    pub fn edge(&self, x: f32) -> usize {
        index(((x - self.origin.x) / self.step).round(), self.length)
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn velocity(&self, channel: usize, y: f32) -> u8 {
        egui::remap_clamp(
            y,
            self.velocity.top() + 6. ..=self.velocity.bottom() - 6.,
            f32::from(self.layout.volume_max(channel))..=0.,
        )
        .round() as u8
    }

    fn x(&self, column: usize) -> f32 {
        self.origin.x + px(column) * self.step
    }

    fn y(&self, pitch: u8) -> f32 {
        self.origin.y + f32::from(PITCHES - 1 - pitch) * KEY_HEIGHT
    }

    fn bar(&self, start: usize, end: usize, pitch: u8) -> Rect {
        let y = self.y(pitch);
        Rect::from_min_max(
            pos2(self.x(start) + 1., y + 2.),
            pos2(self.x(end) - 1., y + KEY_HEIGHT - 2.),
        )
    }

    #[allow(clippy::too_many_arguments)] // The canvas reads the current view without owning editor state.
    pub fn paint(
        self,
        ui: &mut Ui,
        timeline: &Timeline<'_>,
        at: Position,
        cursor: usize,
        selection: Option<&Selection>,
        play: Option<usize>,
        ghosts: bool,
        song: bool,
        drag: Option<Drag>,
        focus: bool,
    ) -> (Self, Drawn) {
        let mut out = Drawn::default();
        if self.grid.is_positive() {
            self.background(ui, timeline, cursor, play, song);
            let area = self
                .grid
                .with_max_x(self.grid.right().min(self.x(self.length)));
            let id = ui.make_persistent_id("piano roll grid");
            let grid = ui.interact(area, id, Sense::click_and_drag());
            grid.widget_info(|| {
                WidgetInfo::labeled(Role::Grid, ui.is_enabled(), "Piano roll grid")
            });
            if focus {
                grid.request_focus();
            }
            self.handle_grid(ui, &grid, &mut out);

            let clip = ui.clip_rect();
            ui.set_clip_rect(clip.intersect(self.grid));
            if ghosts {
                for channel in 0..self.layout.channel_names().len() {
                    if channel != at.channel
                        && self.layout.volume_max(channel) == self.layout.volume_max(at.channel)
                    {
                        for span in timeline
                            .spans(channel, self.columns.clone())
                            .filter(|span| self.visible(*span))
                        {
                            ui.painter().rect_filled(
                                self.bar(span.start, span.end, span.pitch),
                                radius::SM,
                                DARK.raised,
                            );
                            out.count.notes += 1;
                        }
                    }
                }
            }
            for span in timeline
                .spans(at.channel, self.columns.clone())
                .filter(|span| self.visible(*span))
            {
                let selected =
                    selection.map_or(cursor == span.start, |selection| selection.contains(span));
                self.note(ui, timeline, at, span, selected, &mut out);
                out.count.notes += 1;
            }
            if let Some(drag) = drag
                && let Some(pos) = ui.input(|input| input.pointer.interact_pos())
            {
                self.preview(ui, drag, pos);
            }
            ui.set_clip_rect(clip);
            self.draw_velocity(ui, timeline, at, drag, &mut out);
            out.count.columns = self.columns.len();
            out.count.semitones = self.keys.len();
        }
        (self, out)
    }

    fn visible(&self, span: Span) -> bool {
        self.keys.contains(&usize::from(PITCHES - 1 - span.pitch))
    }

    fn background(
        &self,
        ui: &Ui,
        timeline: &Timeline<'_>,
        cursor: usize,
        play: Option<usize>,
        song: bool,
    ) {
        let piano = self
            .grid
            .with_max_x(self.grid.left())
            .with_min_x(self.grid.left() - KEYBOARD);
        let ruler = Rect::from_min_max(piano.left_top() - vec2(0., RULER), self.grid.right_top());
        let painter = ui.painter();
        painter.rect_filled(ruler, 0, DARK.surface);
        painter.rect_filled(self.grid, 0, DARK.sunken);
        let keys = painter.with_clip_rect(piano);
        let grid = painter.with_clip_rect(self.grid);
        for key in self.keys.clone() {
            let pitch = PITCHES - 1 - u8::try_from(key).unwrap();
            let y = self.y(pitch);
            let black = matches!(pitch % 12, 1 | 3 | 6 | 8 | 10);
            let key = Rect::from_min_size(pos2(piano.left(), y), vec2(KEYBOARD, KEY_HEIGHT));
            keys.rect_filled(key, 0, if black { DARK.sunken } else { DARK.raised });
            if black {
                keys.rect_filled(key.with_max_x(key.right() - 14.), 0, DARK.border);
                grid.rect_filled(
                    self.grid.with_min_y(y).with_max_y(y + KEY_HEIGHT),
                    0,
                    DARK.stripe,
                );
            }
            let stroke = if pitch.is_multiple_of(12) {
                let name = note_name(Note::Pitch(pitch));
                ui.interact(
                    key.intersect(piano),
                    ui.scope_id().with(("octave", pitch)),
                    Sense::hover(),
                )
                .widget_info(|| WidgetInfo::labeled(Role::Label, ui.is_enabled(), &name));
                label(
                    &keys,
                    key.left_center() + vec2(6., 0.),
                    Align2::LEFT_CENTER,
                    name,
                    DARK.text,
                );
                Stroke::new(1., DARK.muted)
            } else {
                design::hairline()
            };
            keys.hline(piano.x_range(), y + KEY_HEIGHT, design::hairline());
            grid.hline(self.grid.x_range(), y + KEY_HEIGHT, stroke);
        }
        let velocity_y = self.velocity.top()..=self.velocity.bottom();
        painter.rect_filled(self.velocity.with_min_x(piano.left()), 0, DARK.surface);
        let lane = painter.with_clip_rect(self.velocity);
        let header = painter.with_clip_rect(ruler.with_min_x(self.grid.left()));
        for column in self.columns.clone() {
            let x = self.x(column);
            let (order, row) = timeline.address(column);
            let boundary = song && row == 0;
            let bar = row.is_multiple_of(16);
            let beat = row.is_multiple_of(4);
            let stroke = if boundary {
                Stroke::new(2., DARK.accent_text)
            } else if bar {
                Stroke::new(1., DARK.muted)
            } else if beat {
                Stroke::new(1., DARK.border)
            } else {
                Stroke::new(1., DARK.raised)
            };
            grid.vline(x, self.grid.y_range(), stroke);
            lane.vline(x, velocity_y.clone(), stroke);
            if beat {
                let name = if boundary {
                    format!("{order:02X}:{row:02X}")
                } else {
                    format!("{row:02X}")
                };
                label(
                    &header,
                    pos2(x + 4., ruler.center().y),
                    Align2::LEFT_CENTER,
                    name,
                    if boundary || bar {
                        DARK.strong
                    } else {
                        DARK.muted
                    },
                );
            }
        }
        let x = self.x(cursor);
        grid.rect_stroke(
            self.grid.with_min_x(x).with_max_x(x + self.step),
            0,
            Stroke::new(1., DARK.border_strong),
            StrokeKind::Inside,
        );
        if let Some(play) = play
            && self.columns.contains(&play)
        {
            let x = self.x(play);
            grid.vline(x, self.grid.y_range(), Stroke::new(2., DARK.accent_text));
            lane.vline(x, velocity_y, Stroke::new(2., DARK.accent_text));
        }
    }

    fn handle_grid(&self, ui: &Ui, response: &egui::Response, out: &mut Drawn) {
        if response.has_focus() {
            out.focus = Some(response.id);
        }
        let Some(pos) = response.interact_pointer_pos() else {
            return;
        };
        let (column, pitch) = self.point(pos);
        if response.double_clicked() {
            out.input = Some(Input::Add(column, pitch));
        } else if response.clicked() {
            out.input = Some(Input::Pick(column, pitch));
        } else if response.drag_started()
            && let Some(origin) = ui.input(|input| {
                input
                    .modifiers
                    .shift
                    .then(|| input.pointer.press_origin())
                    .flatten()
            })
        {
            let (column, pitch) = self.point(origin);
            out.input = Some(Input::Start(Drag::Band { column, pitch }));
        } else {
            return;
        }
        response.request_focus();
        out.focus = Some(response.id);
    }

    fn note(
        &self,
        ui: &Ui,
        timeline: &Timeline<'_>,
        at: Position,
        span: Span,
        selected: bool,
        out: &mut Drawn,
    ) {
        let rect = self.bar(span.start, span.end, span.pitch);
        let (order, row) = timeline.address(span.start);
        let id = ui.make_persistent_id(("piano note", at.subsong, order, at.channel, row));
        let response = ui.interact(rect.intersect(self.grid), id, Sense::click_and_drag());
        let name = note_name(Note::Pitch(span.pitch));
        let description = format!(
            "{} {name} row 0x{row:02X} length {}",
            self.layout.channel_names()[at.channel],
            span.end - span.start
        );
        response.widget_info(|| {
            WidgetInfo::selected(Role::Button, ui.is_enabled(), selected, &description)
        });
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            radius::SM,
            if selected || response.hovered() {
                DARK.accent_pressed
            } else {
                DARK.accent
            },
        );
        if rect.width() >= 30. && self.grid.contains(pos2(rect.left() + 4., rect.center().y)) {
            label(
                painter,
                rect.left_center() + vec2(4., 0.),
                Align2::LEFT_CENTER,
                name,
                DARK.on_accent,
            );
        }
        if let Some(delay) = timeline.row(at.channel, span.start).and_then(note_delay) {
            let x = rect.left() + (5. + 2. * f32::from(delay)).min(self.step - 4.);
            painter.vline(
                x,
                rect.top() - 1. ..=rect.top() + 2.,
                Stroke::new(2., DARK.accent_text),
            );
            response
                .clone()
                .on_hover_text(format!("Note delay · tick {delay}"));
        }
        let edge = |pos: Pos2| pos.x >= rect.right() - 5.;
        if response.hovered() && ui.input(|input| input.pointer.hover_pos().is_some_and(edge)) {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        if response.clicked() || response.gained_focus() {
            out.input = Some(Input::Pick(span.start, span.pitch));
        }
        if response.drag_started()
            && let Some(pos) = ui.input(|input| input.pointer.press_origin())
        {
            let modifiers = ui.input(|input| input.modifiers);
            let (column, pitch) = self.point(pos);
            let drag = if modifiers.shift {
                Drag::Band { column, pitch }
            } else if !modifiers.alt && edge(pos) {
                Drag::Resize(span)
            } else {
                Drag::Move {
                    span,
                    column,
                    pitch,
                    copy: modifiers.alt,
                }
            };
            out.input = Some(Input::Start(drag));
        }
        if response.has_focus() || response.clicked() || response.drag_started() {
            response.request_focus();
            out.focus = Some(response.id);
        }
    }

    fn preview(&self, ui: &Ui, drag: Drag, pos: Pos2) {
        let (column, pitch) = self.point(pos);
        let rect = match drag {
            Drag::Band {
                column: start,
                pitch: anchor,
            } => self
                .bar(start.min(column), start.max(column) + 1, anchor.max(pitch))
                .with_max_y(self.y(anchor.min(pitch)) + KEY_HEIGHT - 2.),
            Drag::Move {
                span,
                column: start,
                pitch: anchor,
                ..
            } => {
                let dx = self.x(column) - self.x(start);
                let dy = self.y(pitch) - self.y(anchor);
                self.bar(span.start, span.end, span.pitch)
                    .translate(vec2(dx, dy))
            }
            Drag::Resize(span) => {
                self.bar(span.start, self.edge(pos.x).max(span.start + 1), span.pitch)
            }
            Drag::Velocity(_) => return,
        };
        ui.painter().rect_stroke(
            rect,
            radius::SM,
            Stroke::new(1., DARK.accent_text),
            StrokeKind::Inside,
        );
    }

    fn draw_velocity(
        &self,
        ui: &Ui,
        timeline: &Timeline<'_>,
        at: Position,
        drag: Option<Drag>,
        out: &mut Drawn,
    ) {
        let base = self.velocity.bottom() - 6.;
        let top = self.velocity.top() + 6.;
        let max = self.layout.volume_max(at.channel);
        let label_x = self.velocity.left() - KEYBOARD + 4.;
        label(
            ui.painter(),
            pos2(label_x, self.velocity.center().y),
            Align2::LEFT_CENTER,
            "Velocity",
            DARK.text,
        );
        label(
            ui.painter(),
            pos2(label_x, top),
            Align2::LEFT_CENTER,
            format!("{max:X}"),
            DARK.muted,
        );
        label(
            ui.painter(),
            pos2(label_x, base),
            Align2::LEFT_CENTER,
            "0",
            DARK.muted,
        );
        let painter = ui.painter().with_clip_rect(self.velocity);
        painter.hline(self.velocity.x_range(), base, design::hairline());
        for column in self.columns.clone() {
            let x = self.x(column);
            let rect = self
                .velocity
                .with_min_x(x)
                .with_max_x(x + self.step)
                .intersect(self.velocity);
            let (order, row) = timeline.address(column);
            let response = ui.interact(
                rect,
                ui.make_persistent_id(("velocity", at.subsong, order, at.channel, row)),
                Sense::click_and_drag(),
            );
            let fields = timeline.row(at.channel, column);
            let value = match drag {
                Some(Drag::Velocity(start)) if start == column => ui
                    .input(|input| input.pointer.interact_pos())
                    .map(|pos| self.velocity(at.channel, pos.y)),
                _ => fields.and_then(|row| row.volume),
            };
            let name = value.map_or_else(|| "empty".to_owned(), |value| format!("{value:02X}"));
            response.widget_info(|| {
                WidgetInfo::labeled(
                    Role::Button,
                    ui.is_enabled(),
                    format!(
                        "{} row 0x{row:02X} velocity {name}",
                        self.layout.channel_names()[at.channel]
                    ),
                )
            });
            let x = x + self.step / 2.;
            if let Some(value) = value {
                let y = egui::remap(f32::from(value), 0. ..=f32::from(max), base..=top);
                painter.vline(x, y..=base, Stroke::new(2., DARK.accent));
                painter.circle_filled(pos2(x, y), 3., DARK.accent_text);
            } else if fields.is_some_and(|row| matches!(row.note, Note::Pitch(_))) {
                painter.circle_stroke(pos2(x, base), 3., Stroke::new(1., DARK.accent_text));
            }
            if response.drag_started() {
                out.input = Some(Input::Start(Drag::Velocity(column)));
            } else if response.clicked()
                && let Some(pos) = response.interact_pointer_pos()
            {
                out.input = Some(Input::Velocity(column, self.velocity(at.channel, pos.y)));
            }
            if response.has_focus() {
                out.focus = Some(response.id);
            }
        }
    }
}

fn label(painter: &egui::Painter, pos: Pos2, align: Align2, label: impl ToString, ink: Color32) {
    painter.text(pos, align, label, FontId::monospace(text::XS), ink);
}

fn note_delay(row: &Row) -> Option<u8> {
    row.effects
        .iter()
        .rev()
        .flatten()
        .find(|effect| effect.command == 0xED)
        .map(|effect| effect.value)
}
