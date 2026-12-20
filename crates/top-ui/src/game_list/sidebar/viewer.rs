// SPDX-License-Identifier: MPL-2.0
//! The full-bleed picture viewer (UX-C3): one of the game's pictures over a
//! dark scrim, round arrows over the picture's edges, and a bottom bar with
//! the counter ("2 / 5"), the caption, the integer-scale toggle for pixel
//! art, "Set as backdrop" and Close.
//!
//! Keys: Left and Right step through the pictures and wrap; Escape closes;
//! Tab and Shift+Tab stay inside. A pad's Left, Right and Back do the same,
//! and Confirm presses the focused control. Closing returns the focus to
//! the strip picture that opened the viewer.
use egui::{
    Align, ColorImage, Id, Key, Layout, Modifiers, Rect, Response, Role, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, UiBuilder, Vec2, WidgetInfo, accesskit, pos2, vec2,
};
use top_i18n::t;

use super::{Model, Sidebar, pad_pressed, stop_move, take};
use crate::{
    design::{self, Button, Chip, DARK, Elevation, Tone, space, text},
    game_list::{
        GameListCommand,
        media::{self, BackdropChoice, ImageVariant},
    },
    pad::PadAction,
};

/// The round previous and next buttons.
const ARROW: f32 = 44.;
/// The bottom bar's height.
const BAR: f32 = 44.;

/// What a control of the viewer asked for in this pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Act {
    Previous,
    Next,
    Integer,
    Backdrop,
    Close,
}

#[derive(Clone, Copy)]
struct Ids {
    previous: Id,
    next: Id,
    integer: Id,
    backdrop: Id,
    close: Id,
    picture: Id,
}

impl Ids {
    fn new(id: Id) -> Self {
        Self {
            previous: id.with("previous"),
            next: id.with("next"),
            integer: id.with("integer"),
            backdrop: id.with("backdrop"),
            close: id.with("close"),
            picture: id.with("picture"),
        }
    }

    /// The control a pad's Confirm presses.
    fn act(self, focused: Option<Id>) -> Option<Act> {
        let focused = focused?;
        [
            (self.previous, Act::Previous),
            (self.next, Act::Next),
            (self.integer, Act::Integer),
            (self.backdrop, Act::Backdrop),
            (self.close, Act::Close),
        ]
        .into_iter()
        .find_map(|(id, act)| (id == focused).then_some(act))
    }
}

/// What the viewer offers for the picture at `index`.
#[derive(Clone, Copy)]
struct Offer {
    slot: Option<media::MediaSlot>,
    /// A title screen or screenshot: the integer-scale toggle applies.
    pixel: bool,
    /// A hosted picture of a game whose backdrop can be stored.
    can_set: bool,
    /// Already the game's backdrop.
    current: bool,
}

impl Offer {
    fn new(model: &Model<'_>, index: usize) -> Self {
        let slot = model.picture_slot(index);
        Self {
            slot,
            pixel: slot.is_some_and(|slot| slot.variant() == ImageVariant::PixelArt),
            can_set: model.can_set_backdrop && slot.is_some(),
            current: model.is_current_backdrop(index),
        }
    }

    /// The viewer's controls in Tab order.
    fn controls(self, ids: Ids, count: usize) -> Vec<Id> {
        let mut controls = Vec::with_capacity(5);
        if count > 1 {
            controls.extend([ids.previous, ids.next]);
        }
        if self.pixel {
            controls.push(ids.integer);
        }
        if self.can_set && !self.current {
            controls.push(ids.backdrop);
        }
        controls.push(ids.close);
        controls
    }
}

/// What the bottom bar shows for the current picture.
#[allow(clippy::struct_excessive_bools)] // Independent facts about one picture.
struct Bar<'a> {
    index: usize,
    count: usize,
    caption: &'a str,
    pixel: bool,
    integer: bool,
    can_set: bool,
    current: bool,
}

impl Sidebar {
    pub(super) fn texture(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        image: &ColorImage,
    ) -> &TextureHandle {
        self.textures.entry(index).or_insert_with(|| {
            ctx.load_texture(
                format!("Library picture {index}"),
                image.clone(),
                TextureOptions::NEAREST,
            )
        })
    }

    /// Draws the open viewer. Returns "Set as backdrop" as a command.
    #[allow(clippy::too_many_lines)] // One modal: keys, picture, arrows, bar, outcome.
    pub(super) fn draw_viewer(
        &mut self,
        ui: &Ui,
        id: Id,
        model: &Model<'_>,
    ) -> Option<GameListCommand> {
        let mut index = self.viewer?;
        let count = model.pictures.len() + 1;
        index = index.min(count - 1);
        let ids = Ids::new(id);
        let offer = Offer::new(model, index);
        let Offer {
            slot,
            pixel,
            can_set,
            current,
        } = offer;
        let controls = offer.controls(ids, count);
        let screen = ui.ctx().content_rect();
        let caption = model.caption(index);
        let integer = self.integer_scale();
        // The press that opened the viewer (Enter, Space or a pad's
        // Confirm on a strip picture) must not also press Close, which
        // takes the focus in the same pass.
        let entering = self.enter_viewer;
        let mut act = None;
        let shown = design::modal(id)
            .area(
                egui::Area::new(id)
                    .kind(egui::UiKind::Modal)
                    .order(egui::Order::Foreground)
                    .constrain(false)
                    .fade_in(false)
                    .fixed_pos(screen.min),
            )
            .frame(egui::Frame::new())
            .show(ui.ctx(), |ui| {
                ui.ctx().accesskit_node_builder(id, |node| {
                    node.set_label(t!("library-viewer"));
                    node.set_modal();
                });
                if self.enter_viewer && !ui.is_sizing_pass() {
                    ui.memory_mut(|m| m.request_focus(ids.close));
                    self.enter_viewer = false;
                }
                if entering {
                    take(ui, Modifiers::NONE, Key::Enter);
                    take(ui, Modifiers::NONE, Key::Space);
                }
                trap_tab(ui, &controls);
                if take(ui, Modifiers::NONE, Key::ArrowLeft) || pad_pressed(ui, PadAction::Left) {
                    act = Some(Act::Previous);
                    stop_move(ui);
                } else if take(ui, Modifiers::NONE, Key::ArrowRight)
                    || pad_pressed(ui, PadAction::Right)
                {
                    act = Some(Act::Next);
                    stop_move(ui);
                } else if pad_pressed(ui, PadAction::Back) {
                    act = Some(Act::Close);
                } else if !entering && pad_pressed(ui, PadAction::Confirm) {
                    act = ids.act(ui.memory(egui::Memory::focused));
                }
                ui.set_min_size(screen.size());
                ui.set_max_size(screen.size());
                // The scrim: the modal's backdrop darkened until the
                // library behind it is only a hint.
                ui.painter()
                    .rect_filled(screen, 0, DARK.sunken.gamma_multiply(0.92));
                let bar = Rect::from_min_max(
                    pos2(screen.left() + space::XL, screen.bottom() - space::XL - BAR),
                    pos2(screen.right() - space::XL, screen.bottom() - space::XL),
                );
                let bounds = Rect::from_min_max(
                    screen.min + Vec2::splat(space::XL),
                    pos2(screen.right() - space::XL, bar.top() - space::MD),
                );
                let picture = draw_picture(
                    ui,
                    ids.picture,
                    model,
                    index,
                    &caption,
                    bounds,
                    pixel && integer,
                );
                if count > 1 {
                    let lane = if picture.width() >= 3. * ARROW {
                        picture
                    } else {
                        bounds
                    };
                    if arrow(
                        ui,
                        ids.previous,
                        lane,
                        false,
                        &t!("library-viewer-previous"),
                    )
                    .clicked()
                    {
                        act = Some(Act::Previous);
                    }
                    if arrow(ui, ids.next, lane, true, &t!("library-viewer-next")).clicked() {
                        act = Some(Act::Next);
                    }
                }
                let state = Bar {
                    index,
                    count,
                    caption: &caption,
                    pixel,
                    integer,
                    can_set,
                    current,
                };
                if let Some(pressed) = draw_bar(ui, ids, bar, &state) {
                    act = Some(pressed);
                }
            });
        let mut command = None;
        let close = match act {
            Some(Act::Previous) => {
                index = (index + count - 1) % count;
                false
            }
            Some(Act::Next) => {
                index = (index + 1) % count;
                false
            }
            Some(Act::Integer) => {
                self.smooth = !self.smooth;
                ui.ctx().request_repaint();
                false
            }
            Some(Act::Backdrop) => {
                if let Some(slot) = slot.filter(|_| can_set && !current) {
                    command = Some(GameListCommand::SetBackdrop(
                        model.game.id,
                        BackdropChoice::Slot(slot),
                    ));
                    // The button gives way to the "Current backdrop" tag.
                    ui.memory_mut(|m| m.request_focus(ids.close));
                    ui.ctx().request_repaint();
                }
                false
            }
            Some(Act::Close) => true,
            None => false,
        };
        if close || shown.should_close() {
            self.viewer = None;
            self.picture_focus = Some(self.viewer_origin);
            ui.ctx().request_repaint();
        } else if index != self.viewer.unwrap_or(index) {
            self.viewer = Some(index);
            // The focused control stays focused while the next picture
            // offers it too; otherwise the focus lands on Close.
            let next = Offer::new(model, index).controls(ids, count);
            if ui
                .memory(egui::Memory::focused)
                .is_none_or(|focused| !next.contains(&focused))
            {
                ui.memory_mut(|m| m.request_focus(ids.close));
            }
            ui.ctx().request_repaint();
        }
        command
    }
}

/// Draws the picture, or what stands in for it, centred in `bounds`, and
/// returns the rectangle it takes. `integer` scales by a whole number when
/// the picture fits at least once, so every source pixel covers the same
/// screen pixels; native pictures are sampled nearest (`ImageVariant`).
fn draw_picture(
    ui: &mut Ui,
    id: Id,
    model: &Model<'_>,
    index: usize,
    title: &str,
    bounds: Rect,
    integer: bool,
) -> Rect {
    let pixels_per_point = ui.pixels_per_point();
    let available = bounds.size().max(Vec2::splat(1.));
    let native = model
        .viewer_picture
        .filter(|(shown, _)| *shown == index)
        .map(|(_, image)| image);
    if let Some(image) = native {
        let size = fit(image.size, available, pixels_per_point, integer);
        let rect = snap(
            Rect::from_center_size(bounds.center(), size),
            pixels_per_point,
        );
        let response = ui.interact(rect, id, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, title));
        image.paint(ui.painter(), rect);
        rect
    } else if index == 0 && (!model.hosted_cover || model.viewer_unavailable == Some(0)) {
        let size = fit(vec2(132., 186.), available, pixels_per_point, false);
        let rect = Rect::from_center_size(bounds.center(), size);
        let response = ui.interact(rect, id, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, title));
        media::paint_cover(ui.painter(), rect, model.game, None);
        rect
    } else {
        let message = if model.viewer_unavailable == Some(index) {
            t!("library-viewer-unavailable")
        } else {
            t!("library-viewer-loading")
        };
        let rect = Rect::from_center_size(
            bounds.center(),
            vec2(bounds.width().min(240.), design::size::ROW),
        );
        ui.put(
            rect,
            egui::Label::new(text::help(message)).selectable(false),
        );
        rect
    }
}

/// The largest size of `native` that fits `available`. With `integer`, a
/// picture that fits at least once is scaled by a whole number of device
/// pixels per source pixel; one too large for the screen shrinks to fit.
fn fit(native: Vec2, available: Vec2, pixels_per_point: f32, integer: bool) -> Vec2 {
    let factor = (available.x / native.x).min(available.y / native.y) * pixels_per_point;
    let scale = if integer && factor >= 1. {
        factor.floor()
    } else {
        factor
    };
    native * (scale / pixels_per_point)
}

/// Moves `rect` onto the device pixel grid, so whole-number scaling stays
/// sharp.
fn snap(rect: Rect, pixels_per_point: f32) -> Rect {
    let min = (rect.min.to_vec2() * pixels_per_point).round() / pixels_per_point;
    Rect::from_min_size(min.to_pos2(), rect.size())
}

/// A round arrow button over one side of `lane`, vertically centred.
fn arrow(ui: &Ui, id: Id, lane: Rect, right: bool, label: &str) -> Response {
    let inset = space::MD + ARROW / 2.;
    let x = if right {
        lane.right() - inset
    } else {
        lane.left() + inset
    };
    let center = pos2(x, lane.center().y);
    let rect = Rect::from_center_size(center, Vec2::splat(ARROW));
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let painter = ui.painter();
    let fill = if response.hovered() {
        DARK.sunken.gamma_multiply(0.9)
    } else {
        DARK.sunken.gamma_multiply(0.65)
    };
    painter.circle(
        center,
        ARROW / 2.,
        fill,
        Stroke::new(1., DARK.border_strong),
    );
    let tip = if right { 4. } else { -4. };
    painter.line(
        vec![
            center + vec2(-tip, -8.),
            center + vec2(tip, 0.),
            center + vec2(-tip, 8.),
        ],
        Stroke::new(2., DARK.strong),
    );
    if response.has_focus() {
        design::focus_ring_at(ui, rect, design::radius::FULL);
    }
    response
}

/// The bottom bar on an overlay surface: counter and caption at the left,
/// the controls at the right, Close at the edge.
fn draw_bar(ui: &mut Ui, ids: Ids, bar: Rect, state: &Bar<'_>) -> Option<Act> {
    let level = Elevation::Overlay;
    let painter = ui.painter();
    painter.add(level.shadow().as_shape(bar, level.radius()));
    painter.rect(
        bar,
        level.radius(),
        level.fill(&DARK),
        level.outline(&DARK),
        StrokeKind::Inside,
    );
    let inner = bar.shrink2(vec2(space::LG, 0.));
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(bar));
            ui.label(text::LABEL.rich(t!(
                "library-viewer-counter",
                index = state.index + 1,
                total = state.count
            )));
            ui.label(text::BODY.rich(state.caption));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let mut act = None;
                let close = t!("library-viewer-close");
                if ui
                    .add(
                        Button::secondary(&close)
                            .small()
                            .interaction(ids.close, Sense::click()),
                    )
                    .clicked()
                {
                    act = Some(Act::Close);
                }
                if state.can_set {
                    if state.current {
                        Chip::new(&t!("library-viewer-current-backdrop"), Tone::Accent)
                            .small()
                            .show(ui);
                    } else {
                        let set = t!("library-viewer-set-backdrop");
                        if ui
                            .add(
                                Button::secondary(&set)
                                    .small()
                                    .interaction(ids.backdrop, Sense::click()),
                            )
                            .clicked()
                        {
                            act = Some(Act::Backdrop);
                        }
                    }
                }
                if state.pixel {
                    let label = t!("library-viewer-integer-scale");
                    let toggle = ui
                        .add(
                            Button::secondary(&label)
                                .small()
                                .interaction(ids.integer, Sense::click()),
                        )
                        .on_hover_text(t!("library-viewer-integer-scale.tooltip"));
                    let on = state.integer;
                    ui.ctx().accesskit_node_builder(ids.integer, |node| {
                        node.set_toggled(if on {
                            accesskit::Toggled::True
                        } else {
                            accesskit::Toggled::False
                        });
                    });
                    if on {
                        ui.painter().hline(
                            toggle.rect.x_range().shrink(4.),
                            toggle.rect.bottom() - 2.,
                            Stroke::new(1.5, DARK.accent_text),
                        );
                    }
                    if toggle.clicked() {
                        act = Some(Act::Integer);
                    }
                }
                act
            })
            .inner
        },
    )
    .inner
}

fn trap_tab(ui: &Ui, controls: &[Id]) {
    let backward = take(ui, Modifiers::SHIFT, Key::Tab);
    if backward || take(ui, Modifiers::NONE, Key::Tab) {
        stop_move(ui);
        ui.memory_mut(|m| {
            let at = m
                .focused()
                .and_then(|id| controls.iter().position(|&control| control == id))
                .unwrap_or(0);
            let step = if backward { controls.len() - 1 } else { 1 };
            m.request_focus(controls[(at + step) % controls.len()]);
        });
    }
}
