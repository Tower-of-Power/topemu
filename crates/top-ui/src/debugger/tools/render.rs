// SPDX-License-Identifier: MPL-2.0
//! The Atari 2600 debug render panel: a parallel frame in which every colour clock
//! wears the fixed colour of the object that won it. It never changes the game's
//! picture. The frame comes from the probe; this module only paints it.
use egui::{Color32, ColorImage, RichText, ScrollArea, Sense, TextureHandle, TextureOptions, Ui};
use top_host_api::{
    A2600_RENDER_HBLANK, A2600_RENDER_HMOVE_BAR, A2600_RENDER_VBLANK, A2600RenderFrame,
    A2600RenderObject, A2600RenderOptions, WorkspaceCommand as Action,
};

/// A TIA picture element is about twice as wide as it is tall on a television.
const PIXEL_ASPECT: f32 = 2.;

#[derive(Default)]
pub(super) struct Render {
    shown: Option<A2600RenderFrame>,
    texture: Option<TextureHandle>,
}

impl Render {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        options: A2600RenderOptions,
        frame: Option<&A2600RenderFrame>,
    ) -> Option<Action> {
        let mut next = options;
        if !options.enabled {
            // Keep no stale texture while the render is off.
            self.shown = None;
            self.texture = None;
        }
        ui.checkbox(&mut next.enabled, "Show the debug render");
        ui.weak(
            "A parallel frame in fixed colours per object. It never changes the game's \
             picture or the emulation, and it leaves integrity mode while it is on.",
        );
        if next.enabled {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut next.raw, false, "Picture window");
                ui.selectable_value(&mut next.raw, true, "Every colour clock");
            });
            layers(ui, &mut next);
            ui.add_space(4.);
            match frame {
                Some(frame) => self.paint(ui, frame),
                None => {
                    ui.weak("Run a field to see the frame.");
                }
            }
        }
        (next != options).then_some(Action::A2600Render(next))
    }

    fn paint(&mut self, ui: &mut Ui, frame: &A2600RenderFrame) {
        let size = [frame.width as usize, frame.height as usize];
        if size[0] == 0 || size[1] == 0 || frame.pixels.len() != size[0] * size[1] {
            ui.weak("The frame is empty.");
            return;
        }
        if self.shown.as_ref() != Some(frame) || self.texture.is_none() {
            let pixels = frame
                .pixels
                .iter()
                .map(|&xrgb| {
                    let [_, red, green, blue] = xrgb.to_be_bytes();
                    Color32::from_rgb(red, green, blue)
                })
                .collect();
            let image = ColorImage::new(size, pixels);
            if let Some(texture) = &mut self.texture {
                texture.set(image, TextureOptions::NEAREST);
            } else {
                self.texture = Some(ui.ctx().load_texture(
                    "a2600-debug-render",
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
        let shape = egui::vec2(wide * zoom, height * zoom);
        ScrollArea::both()
            .id_salt("a2600-render")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.add(egui::Image::new((texture.id(), shape)).alt_text("Atari 2600 debug render"));
            });
    }
}

fn layers(ui: &mut Ui, options: &mut A2600RenderOptions) {
    ui.horizontal_wrapped(|ui| {
        for object in A2600RenderObject::ALL {
            swatch(ui, object.colour());
            ui.checkbox(&mut options.visible[object as usize], object.name());
        }
    });
    ui.horizontal_wrapped(|ui| {
        for (colour, label) in [
            (A2600_RENDER_HBLANK, "Horizontal blank"),
            (A2600_RENDER_HMOVE_BAR, "HMOVE bar"),
            (A2600_RENDER_VBLANK, "Vertical blank"),
        ] {
            swatch(ui, colour);
            ui.label(RichText::new(label));
        }
    });
}

fn swatch(ui: &mut Ui, [red, green, blue]: [u8; 3]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(12., 12.), Sense::hover());
    ui.painter()
        .rect_filled(rect, 2., Color32::from_rgb(red, green, blue));
}
