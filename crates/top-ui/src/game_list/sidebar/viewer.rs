// SPDX-License-Identifier: MPL-2.0
use egui::{
    ColorImage, Id, Key, Modifiers, Role, Sense, TextureHandle, TextureOptions, Ui, Vec2,
    WidgetInfo, vec2,
};

use super::{Model, Sidebar, stop_move, take};
use crate::{
    design::{self, Button, text},
    game_list::media,
};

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

    pub(super) fn draw_viewer(&mut self, ui: &Ui, id: Id, model: &Model<'_>) {
        let Some(mut index) = self.viewer else { return };
        let count = model.pictures.len() + 1;
        index = index.min(count - 1);
        let back = id.with("previous");
        let done = id.with("close");
        let next = id.with("next");
        let controls = if count > 1 {
            &[back, done, next][..]
        } else {
            &[done][..]
        };
        let shown = design::modal(id).show(ui.ctx(), |ui| {
            ui.ctx().accesskit_node_builder(id, |node| {
                node.set_label("Game picture viewer");
                node.set_modal();
            });
            if self.enter_viewer && !ui.is_sizing_pass() {
                ui.memory_mut(|m| m.request_focus(done));
                self.enter_viewer = false;
            }
            trap_tab(ui, controls);
            if take(ui, Modifiers::NONE, Key::ArrowLeft) {
                index = (index + count - 1) % count;
                stop_move(ui);
            } else if take(ui, Modifiers::NONE, Key::ArrowRight) {
                index = (index + 1) % count;
                stop_move(ui);
            }
            let title = if index == 0 {
                "Cover"
            } else {
                &model.pictures[index - 1].label
            };
            ui.label(text::heading(title));
            draw_picture(ui, model, index, title, count > 1);
            ui.horizontal_wrapped(|ui| {
                if count > 1 && viewer_button(ui, back, "Previous picture").clicked() {
                    index = (index + count - 1) % count;
                }
                let close = viewer_button(ui, done, "Close picture").clicked();
                if count > 1 && viewer_button(ui, next, "Next picture").clicked() {
                    index = (index + 1) % count;
                }
                close
            })
            .inner
        });
        if shown.should_close() || shown.inner {
            self.viewer = None;
            self.picture_focus = Some(self.viewer_origin);
            ui.ctx().request_repaint();
        } else if index != self.viewer.unwrap_or(index) {
            self.viewer = Some(index);
            ui.ctx().request_repaint();
        }
    }
}

fn draw_picture(ui: &mut Ui, model: &Model<'_>, index: usize, title: &str, has_steps: bool) {
    // The modal measures these allocations itself. In particular there is
    // no scroll viewport limited to the modal's previous content width.
    let frame = design::dialog_frame().total_margin().sum();
    let content = ui.ctx().content_rect().size() - frame - vec2(24., 24.);
    let button_rows = if !has_steps || content.x >= 460. {
        1.
    } else if content.x >= 250. {
        2.
    } else {
        3.
    };
    let vertical = ui.spacing().item_spacing.y;
    let chrome = ui.text_style_height(&egui::TextStyle::Heading)
        + button_rows * (design::size::CONTROL + vertical)
        + 3. * vertical;
    let bounds = vec2(content.x, content.y - chrome).max(Vec2::splat(1.));
    ui.set_max_width(bounds.x);
    let native = model
        .viewer_picture
        .filter(|(shown, _)| *shown == index)
        .map(|(_, image)| image);
    if let Some(image) = native {
        let response = ui.allocate_response(
            fit(image.size, bounds, ui.pixels_per_point()),
            Sense::hover(),
        );
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, title));
        image.paint(ui.painter(), response.rect);
    } else if index == 0 && (!model.hosted_cover || model.viewer_unavailable == Some(0)) {
        let response = ui.allocate_response(
            fit(vec2(132., 186.), bounds, ui.pixels_per_point()),
            Sense::hover(),
        );
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, title));
        media::paint_cover(ui.painter(), response.rect, model.game, None);
    } else {
        ui.label(text::help(if model.viewer_unavailable == Some(index) {
            "Picture unavailable"
        } else {
            "Loading…"
        }));
    }
}

fn fit(native: Vec2, available: Vec2, pixels_per_point: f32) -> Vec2 {
    let factor = (available.x / native.x).min(available.y / native.y) * pixels_per_point;
    let scale = if factor >= 1. { factor.floor() } else { factor };
    native * (scale / pixels_per_point)
}

fn viewer_button(ui: &mut Ui, id: Id, label: &str) -> egui::Response {
    ui.add(Button::secondary(label).interaction(id, egui::Sense::click()))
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
