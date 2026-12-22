// SPDX-License-Identifier: MPL-2.0
//! GTIA registers, collisions and the debug render.

use egui::{Color32, ColorImage, Grid, ScrollArea, Sense, TextureHandle, TextureOptions, Ui, vec2};
use top_host_api::{
    GTIA_RENDER_BLANK, GTIA_RENDER_COLOURS, GTIA_RENDER_CONFLICT, GtiaRenderFrame,
    GtiaRenderOptions, GtiaView, WorkspaceCommand as Action,
};
use top_i18n::t;

const COLOUR_NAMES: [&str; 9] = [
    "COLPM0", "COLPM1", "COLPM2", "COLPM3", "COLPF0", "COLPF1", "COLPF2", "COLPF3", "COLBK",
];
const OBJECT_NAMES: [&str; 8] = ["P0", "P1", "P2", "P3", "M0", "M1", "M2", "M3"];
/// A colour clock carries two half-width pixels on a 4:3 screen.
const PIXEL_ASPECT: f32 = 1.7;

#[derive(Default)]
pub(crate) struct Page {
    shown: Option<GtiaRenderFrame>,
    texture: Option<TextureHandle>,
}

impl Page {
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        view: Option<&GtiaView>,
        options: GtiaRenderOptions,
        frame: Option<&GtiaRenderFrame>,
    ) -> Option<Action> {
        if let Some(view) = view {
            colours(ui, view);
            objects(ui, view);
            collisions(ui, view);
        } else {
            ui.label(t!("shell-gtia-unavailable"));
        }
        ui.separator();
        self.render(ui, options, frame)
    }

    fn render(
        &mut self,
        ui: &mut Ui,
        options: GtiaRenderOptions,
        frame: Option<&GtiaRenderFrame>,
    ) -> Option<Action> {
        let mut next = options;
        ui.strong(t!("shell-gtia-render"));
        ui.checkbox(&mut next.enabled, t!("shell-gtia-render-show"));
        ui.weak(t!("shell-gtia-render-note"));
        if !options.enabled {
            self.shown = None;
            self.texture = None;
        }
        if next.enabled {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut next.raw, false, t!("shell-gtia-render-window"));
                ui.selectable_value(&mut next.raw, true, t!("shell-gtia-render-raw"));
            });
            layers(ui, &mut next);
            match frame {
                Some(frame) => self.paint(ui, frame),
                None => {
                    ui.weak(t!("shell-gtia-render-waiting"));
                }
            }
        }
        (next != options).then_some(Action::GtiaRender(next))
    }

    fn paint(&mut self, ui: &mut Ui, frame: &GtiaRenderFrame) {
        let size = [frame.width as usize, frame.height as usize];
        if size[0] == 0 || size[1] == 0 || frame.pixels.len() != size[0] * size[1] {
            return;
        }
        if self.shown.as_ref() != Some(frame) || self.texture.is_none() {
            let pixels = frame.pixels.iter().map(|&xrgb| colour32(xrgb)).collect();
            let image = ColorImage::new(size, pixels);
            if let Some(texture) = &mut self.texture {
                texture.set(image, TextureOptions::NEAREST);
            } else {
                self.texture = Some(ui.ctx().load_texture(
                    "gtia-debug-render",
                    image,
                    TextureOptions::NEAREST,
                ));
            }
            self.shown = Some(frame.clone());
        }
        let Some(texture) = &self.texture else { return };
        #[allow(
            clippy::cast_precision_loss,
            reason = "a frame is a few hundred pixels"
        )]
        let (width, height) = (frame.width as f32, frame.height as f32);
        let wide = width * PIXEL_ASPECT;
        let zoom = (ui.available_width() / wide).floor().clamp(1., 3.);
        let shape = vec2(wide * zoom, height * zoom);
        ScrollArea::both()
            .id_salt("gtia-render")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.add(egui::Image::new((texture.id(), shape)).alt_text(t!("shell-gtia-render")));
            });
    }
}

fn colour32(xrgb: u32) -> Color32 {
    let [_, red, green, blue] = xrgb.to_be_bytes();
    Color32::from_rgb(red, green, blue)
}

fn swatch(ui: &mut Ui, colour: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(12., 12.), Sense::hover());
    ui.painter().rect_filled(rect, 2., colour);
}

fn layer_name(index: usize) -> String {
    match index {
        0 => t!("shell-gtia-layer-background"),
        1..=4 => format!("PF{}", index - 1),
        5..=12 => OBJECT_NAMES[index - 5].into(),
        _ => t!("shell-gtia-layer-mode-data"),
    }
}

fn layers(ui: &mut Ui, options: &mut GtiaRenderOptions) {
    ui.horizontal_wrapped(|ui| {
        for (index, (visible, [r, g, b])) in options
            .visible
            .iter_mut()
            .zip(GTIA_RENDER_COLOURS)
            .enumerate()
        {
            swatch(ui, Color32::from_rgb(r, g, b));
            ui.checkbox(visible, layer_name(index));
        }
    });
    ui.horizontal_wrapped(|ui| {
        for ([r, g, b], label) in [
            (GTIA_RENDER_BLANK, t!("shell-gtia-render-blank")),
            (GTIA_RENDER_CONFLICT, t!("shell-gtia-render-conflict")),
        ] {
            swatch(ui, Color32::from_rgb(r, g, b));
            ui.label(label);
        }
    });
}

fn colours(ui: &mut Ui, view: &GtiaView) {
    ui.strong(t!("shell-gtia-colours"));
    ui.horizontal_wrapped(|ui| {
        for (name, colour) in COLOUR_NAMES.into_iter().zip(&view.colours) {
            swatch(ui, colour32(colour.rgb));
            ui.monospace(format!("{name} ${:02X}", colour.value));
        }
    });
}

fn objects(ui: &mut Ui, view: &GtiaView) {
    ui.separator();
    ui.strong(t!("shell-gtia-objects"));
    Grid::new("gtia-objects").striped(true).show(ui, |ui| {
        ui.strong(t!("shell-gtia-object"));
        ui.strong(t!("shell-gtia-position"));
        ui.strong(t!("shell-gtia-width"));
        ui.strong(t!("shell-gtia-graphics"));
        ui.end_row();
        for (n, name) in OBJECT_NAMES.into_iter().enumerate() {
            let (x, width, graphics) = if n < 4 {
                (
                    view.player_x[n],
                    view.player_width[n],
                    format!("%{:08b}", view.player_graphics[n]),
                )
            } else {
                let n = n - 4;
                (
                    view.missile_x[n],
                    view.missile_width[n],
                    format!("%{:02b}", (view.missile_graphics >> (2 * n)) & 3),
                )
            };
            ui.monospace(name);
            ui.monospace(format!("${x:02X}"));
            ui.monospace(format!("×{width}"));
            ui.monospace(graphics);
            ui.end_row();
        }
    });
    ui.monospace(format!(
        "PRIOR ${:02X} · PRI %{:04b} · GTIA {}",
        view.prior,
        view.prior & 15,
        view.prior >> 6
    ));
    if view.prior & 0x10 != 0 {
        ui.label(t!("shell-gtia-fifth"));
    }
    if view.prior & 0x20 != 0 {
        ui.label(t!("shell-gtia-multicolour"));
    }
    ui.monospace(format!(
        "VDELAY ${:02X} · GRACTL ${:02X}",
        view.vdelay, view.gractl
    ));
    ui.monospace(format!(
        "TRIG %{:04b} · CONSOL ${:X} / ${:X}",
        view.triggers, view.console_latch, view.console_lines
    ));
}

fn collisions(ui: &mut Ui, view: &GtiaView) {
    ui.separator();
    ui.strong(t!("shell-gtia-collisions"));
    Grid::new("gtia-collisions").striped(true).show(ui, |ui| {
        ui.label("");
        for column in ["PF0", "PF1", "PF2", "PF3", "P0", "P1", "P2", "P3"] {
            ui.monospace(column);
        }
        ui.end_row();
        for (n, name) in OBJECT_NAMES.into_iter().enumerate() {
            let (field, players) = if n < 4 {
                (view.player_playfield[n], view.player_player[n])
            } else {
                (view.missile_playfield[n - 4], view.missile_player[n - 4])
            };
            ui.monospace(name);
            for bits in [field, players] {
                for bit in 0..4 {
                    ui.monospace(if bits & (1 << bit) != 0 { "●" } else { "·" });
                }
            }
            ui.end_row();
        }
    });
}
