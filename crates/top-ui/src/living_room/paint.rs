// SPDX-License-Identifier: MPL-2.0
//! The living room's painter: 10-foot tokens, the focus ring, focus
//! targets with their accessibility nodes, the hint bar and the record of
//! what a pass drew (ADR-0024 §4, §5.4 and §9).
//!
//! Every size is given in reference pixels of the 1920 × 1080 layout and
//! multiplied by [`Tv::unit`], the points one reference pixel takes on this
//! display at the player's interface scale (`layout_scale`). At 1080p with
//! a display scale of 1 a unit is one point.
use egui::{
    Align2, Color32, FontId, Id, Painter, PointerButton, Pos2, Rect, Role, Sense, Shape, Stroke,
    StrokeKind, Ui, WidgetInfo, pos2, text::LayoutJob, vec2,
};

use super::{LayoutReport, TargetRun, TextRun};
use crate::{
    design::{DARK, text},
    layout_scale,
    motion::Motion,
    pad::{PadControl, PadGlyph, PadGlyphSet},
};

/// The 10-foot tokens, in reference pixels (ADR-0024 §4). Text and
/// targets are sized so the smallest interface scale still meets the
/// minimums of 24 and 64 (`layout_scale::MIN_BODY`, `MIN_TARGET`).
pub(super) mod token {
    use crate::layout_scale;

    /// The smallest text anywhere: captions, hints, values.
    pub const CAPTION: f32 = layout_scale::BODY_TEXT;
    pub const BODY: f32 = 36.;
    pub const TITLE: f32 = 44.;
    pub const HERO: f32 = 64.;
    /// A focus target's shorter side.
    pub const TARGET: f32 = layout_scale::TARGET;
    /// Between the safe area and a focusable row, so a grown, ringed
    /// target stays inside it.
    pub const GUTTER: f32 = 32.;
    /// Between two cards or two buttons.
    pub const GAP: f32 = 32.;
    pub const RING: f32 = 4.;
    /// The focused target grows by this much of its size on each side, up
    /// to [`GROW_MAX`].
    pub const GROW: f32 = 0.03;
    pub const GROW_MAX: f32 = 12.;
    pub const RADIUS: u8 = 16;
}

/// One living-room pass's canvas.
pub(super) struct Tv<'u> {
    ui: &'u Ui,
    pub painter: Painter,
    /// The whole window, in points. Backdrops may bleed to its edges.
    pub screen: Rect,
    /// Everything readable or operable stays inside this rectangle.
    pub safe: Rect,
    /// Points per reference pixel.
    pub unit: f32,
    pub motion: Motion,
    pub glyphs: PadGlyphSet,
    pub report: LayoutReport,
}

/// A focus target as drawn: its rectangle (grown when focused) and whether
/// the pointer activated it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Drawn {
    pub rect: Rect,
    pub clicked: bool,
}

impl<'u> Tv<'u> {
    pub fn new(
        ui: &'u Ui,
        scale: layout_scale::UiScale,
        safe: layout_scale::SafeArea,
        motion: Motion,
        glyphs: PadGlyphSet,
    ) -> Self {
        let screen = ui.ctx().content_rect();
        let ppp = ui.ctx().pixels_per_point();
        let physical = |points: f32| whole_pixels(points * ppp, u32::MAX);
        let viewport = [physical(screen.width()), physical(screen.height())];
        let metrics = layout_scale::TenFootMetrics::new(viewport, scale, safe);
        let unit = metrics.pixels_per_point / ppp;
        let inset = |rect: Rect| {
            Rect::from_min_max(
                screen.min + (rect.min.to_vec2() / ppp),
                screen.min + (rect.max.to_vec2() / ppp),
            )
        };
        let safe = inset(metrics.safe_pixels);
        Self {
            ui,
            painter: ui.painter().clone(),
            screen,
            safe,
            unit,
            motion,
            glyphs,
            report: LayoutReport {
                unit,
                safe,
                ..LayoutReport::default()
            },
        }
    }

    /// A reference length in points.
    pub fn px(&self, reference: f32) -> f32 {
        reference * self.unit
    }

    pub fn font(&self, size: f32, semibold: bool) -> FontId {
        if semibold {
            text::semibold(self.px(size))
        } else {
            text::regular(self.px(size))
        }
    }

    /// One line of text, cut with an ellipsis to `width` points.
    pub fn text(
        &mut self,
        at: Pos2,
        anchor: Align2,
        words: &str,
        (size, semibold): (f32, bool),
        color: Color32,
        width: f32,
    ) -> Rect {
        self.lines(at, anchor, words, (size, semibold), color, (width, 1))
    }

    /// Text on at most `rows` lines within `width` points; the last line
    /// ends in an ellipsis when cut.
    pub fn lines(
        &mut self,
        at: Pos2,
        anchor: Align2,
        words: &str,
        (size, semibold): (f32, bool),
        color: Color32,
        (width, rows): (f32, usize),
    ) -> Rect {
        let font = self.font(size, semibold);
        let points = font.size;
        let mut job = LayoutJob::simple(words.to_owned(), font, color, width.max(1.));
        job.wrap.max_rows = rows.max(1);
        let galley = self.painter.layout_job(job);
        let rect = anchor.anchor_size(at, galley.size());
        self.painter.galley(rect.min, galley, color);
        self.report.texts.push(TextRun {
            rect,
            size: points / self.unit,
            words: words.to_owned(),
        });
        rect
    }

    /// The width `words` take on one line.
    pub fn measure(&self, words: &str, (size, semibold): (f32, bool)) -> f32 {
        self.painter
            .layout_no_wrap(words.to_owned(), self.font(size, semibold), DARK.text)
            .size()
            .x
    }

    /// A focus target named `label` for the accessibility tree, with an
    /// optional description. The focused one grows (unless motion is
    /// reduced) and takes the egui focus, so the tree's focus is its node.
    pub fn target(
        &mut self,
        id: Id,
        label: &str,
        description: Option<&str>,
        rect: Rect,
        focused: bool,
    ) -> Drawn {
        let rect = if focused && !self.motion.reduced {
            grown(rect, self.unit)
        } else {
            rect
        };
        let response = self.ui.interact(rect, id, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        if let Some(description) = description {
            self.ui.ctx().accesskit_node_builder(response.id, |node| {
                node.set_description(description);
            });
        }
        if focused {
            response.request_focus();
        }
        self.report.targets.push(TargetRun {
            id,
            label: label.to_owned(),
            rect,
            focused,
        });
        Drawn {
            rect,
            clicked: response.clicked_by(PointerButton::Primary),
        }
    }

    /// The one focus ring: a thick ring in the focus colour over a soft
    /// glow. Both stay with reduced motion (ADR-0024 §4).
    pub fn ring(&self, rect: Rect) {
        let radius = token::RADIUS;
        for step in 1..=4_u8 {
            let spread = self.px(f32::from(step) * 3.);
            self.painter.rect_stroke(
                rect.expand(spread),
                radius.saturating_add(step * 3),
                Stroke::new(
                    self.px(3.),
                    DARK.focus.gamma_multiply(0.3 / f32::from(step)),
                ),
                StrokeKind::Outside,
            );
        }
        self.painter.rect_stroke(
            rect,
            radius,
            Stroke::new(self.px(token::RING), DARK.focus),
            StrokeKind::Outside,
        );
    }

    /// A button: a focus target with centred words.
    pub fn button(
        &mut self,
        id: Id,
        words: &str,
        rect: Rect,
        primary: bool,
        focused: bool,
    ) -> Drawn {
        let drawn = self.target(id, words, None, rect, focused);
        let (fill, ink) = if primary {
            (DARK.accent, DARK.on_accent)
        } else if focused {
            (DARK.hover, DARK.strong)
        } else {
            (DARK.raised, DARK.text)
        };
        self.painter.rect(
            drawn.rect,
            token::RADIUS,
            fill,
            Stroke::new(self.px(2.), DARK.border),
            StrokeKind::Inside,
        );
        let inner = drawn.rect.width() - self.px(2. * token::GUTTER);
        self.text(
            drawn.rect.center(),
            Align2::CENTER_CENTER,
            words,
            (token::BODY, true),
            ink,
            inner,
        );
        if focused {
            self.ring(drawn.rect);
        }
        drawn
    }

    /// The wordmark and the screen's name, at the top of the safe area.
    pub fn top_bar(&mut self, title: &str) {
        let y = self.safe.top() + self.px(token::TARGET) / 2.;
        let left = self.safe.left() + self.px(token::GUTTER);
        let half = self.safe.width() / 2.;
        let mark = self.text(
            pos2(left, y),
            Align2::LEFT_CENTER,
            &top_i18n::t!("living-room-wordmark"),
            (token::BODY, true),
            DARK.accent_text,
            half,
        );
        if title.is_empty() {
            return;
        }
        self.text(
            pos2(mark.right() + self.px(token::GAP), y),
            Align2::LEFT_CENTER,
            title,
            (token::BODY, true),
            DARK.text,
            half - mark.width(),
        );
    }

    /// The bar at the bottom of the safe area: what the owning pad's
    /// buttons do on this screen, in its glyphs (ADR-0024 §5.4).
    pub fn hint_bar(&mut self, hints: &[(PadControl, String)]) {
        let height = self.px(token::TARGET);
        let bar = Rect::from_min_max(
            pos2(self.safe.left(), self.safe.bottom() - height),
            self.safe.max,
        );
        self.painter
            .rect_filled(bar, token::RADIUS, Color32::from_black_alpha(170));
        let y = bar.center().y;
        let mut x = bar.right() - self.px(token::GUTTER);
        for (control, action) in hints.iter().rev() {
            let room = x - bar.left() - self.px(token::GUTTER);
            if room <= self.px(token::TARGET) {
                break;
            }
            let words = self.text(
                pos2(x, y),
                Align2::RIGHT_CENTER,
                action,
                (token::CAPTION, false),
                DARK.text,
                room,
            );
            x = self.glyph(pos2(words.left() - self.px(12.), y), *control) - self.px(token::GAP);
        }
    }

    /// Draws `control`'s glyph ending at `right`; returns where it starts.
    fn glyph(&mut self, right: Pos2, control: PadControl) -> f32 {
        let radius = self.px(22.);
        let center = right - vec2(radius, 0.);
        let ink = DARK.strong;
        let edge = Stroke::new(self.px(2.), DARK.border_strong);
        let line = Stroke::new(self.px(3.), ink);
        match self.glyphs.glyph(control) {
            Some(PadGlyph::Letter(letter)) if letter.chars().count() == 1 => {
                self.painter.circle_filled(center, radius, DARK.raised);
                self.painter.circle_stroke(center, radius, edge);
                self.text(
                    center,
                    Align2::CENTER_CENTER,
                    letter,
                    (token::CAPTION, true),
                    ink,
                    radius * 2.,
                );
                center.x - radius
            }
            Some(PadGlyph::Letter(name)) => self.pill(right, name),
            Some(shape) => {
                self.painter.circle_filled(center, radius, DARK.raised);
                self.painter.circle_stroke(center, radius, edge);
                let size = radius * 0.45;
                match shape {
                    PadGlyph::Cross => {
                        for (from, to) in [
                            (vec2(-size, -size), vec2(size, size)),
                            (vec2(-size, size), vec2(size, -size)),
                        ] {
                            self.painter
                                .line_segment([center + from, center + to], line);
                        }
                    }
                    PadGlyph::Circle => {
                        self.painter.circle_stroke(center, size, line);
                    }
                    PadGlyph::Square => {
                        self.painter.rect_stroke(
                            Rect::from_center_size(center, vec2(size, size) * 2.),
                            0,
                            line,
                            StrokeKind::Middle,
                        );
                    }
                    PadGlyph::Triangle | PadGlyph::Letter(_) => {
                        let points = vec![
                            center + vec2(0., -size),
                            center + vec2(size, size * 0.8),
                            center + vec2(-size, size * 0.8),
                        ];
                        self.painter.add(Shape::closed_line(points, line));
                    }
                }
                center.x - radius
            }
            None => self.pill(right, &self.glyphs.label(control)),
        }
    }

    /// A rounded label ending at `right`; returns where it starts.
    fn pill(&mut self, right: Pos2, name: &str) -> f32 {
        let width = self.measure(name, (token::CAPTION, true)) + self.px(28.);
        let half = self.px(22.);
        let pill = Rect::from_min_max(
            pos2(right.x - width, right.y - half),
            pos2(right.x, right.y + half),
        );
        self.painter.rect(
            pill,
            u8::MAX,
            DARK.raised,
            Stroke::new(self.px(2.), DARK.border_strong),
            StrokeKind::Inside,
        );
        self.text(
            pill.center(),
            Align2::CENTER_CENTER,
            name,
            (token::CAPTION, true),
            DARK.strong,
            width,
        );
        pill.left()
    }

    /// The context the pass draws in.
    pub fn ctx(&self) -> &egui::Context {
        self.ui.ctx()
    }

    /// A height in points as physical pixels, for picture requests.
    pub fn pixel_height(&self, points: f32) -> u16 {
        let pixels = whole_pixels(
            points * self.ui.ctx().pixels_per_point(),
            u32::from(u16::MAX),
        );
        u16::try_from(pixels.max(1)).unwrap_or(u16::MAX)
    }

    /// The top of the hint bar: content stays above it.
    pub fn hint_top(&self) -> f32 {
        self.safe.bottom() - self.px(token::TARGET) - self.px(token::GAP) / 2.
    }
}

/// `pixels` rounded to a whole count within `0..=max`.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)] // Clamped to the target range before the cast.
fn whole_pixels(pixels: f32, max: u32) -> u32 {
    if pixels.is_nan() {
        return 0;
    }
    pixels.round().clamp(0., max as f32) as u32
}

fn grown(rect: Rect, unit: f32) -> Rect {
    rect.expand2((rect.size() * token::GROW).min(vec2(token::GROW_MAX, token::GROW_MAX) * unit))
}

/// A count as a coordinate factor.
#[allow(clippy::cast_precision_loss)] // Shelves hold far fewer than 2^24 items.
pub(super) fn float(count: usize) -> f32 {
    count as f32
}

/// How many items of `width` points, `gap` apart, fit in `room` points.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(super) fn fit(room: f32, width: f32, gap: f32) -> usize {
    if !(room.is_finite() && width > 0.) {
        return 1;
    }
    (((room + gap) / (width + gap)).floor().max(1.)) as usize
}
