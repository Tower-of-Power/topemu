// SPDX-License-Identifier: MPL-2.0
//! The Atari Lynx buffer viewer: the displayed buffer, Suzy's draw buffer and
//! the collision buffer as `160 × 102` pictures, with the pen under the pointer
//! and Mikey's palette. The snapshots come from the probe; this module only
//! paints them.
use egui::{Color32, ColorImage, ScrollArea, Sense, TextureHandle, TextureOptions, Ui};
use top_host_api::{
    FamilyCommand, LYNX_BUF_HEIGHT, LYNX_BUF_WIDTH, LynxBufferFlipLog, LynxBufferView, LynxCommand,
    LynxTrackedBuffer, WorkspaceCommand,
};

/// Screen pixels per buffer pixel.
const ZOOM: f32 = 2.;

/// One picture per tracked base register, in the order of
/// [`LynxTrackedBuffer::ALL`].
#[derive(Default)]
pub(super) struct Buffers {
    slots: [Slot; 3],
}

#[derive(Default)]
struct Slot {
    shown: Option<LynxBufferView>,
    texture: Option<TextureHandle>,
}

const fn register(buffer: LynxTrackedBuffer) -> &'static str {
    match buffer {
        LynxTrackedBuffer::DispAdr => "DISPADR",
        LynxTrackedBuffer::VidBas => "VIDBAS",
        LynxTrackedBuffer::CollBas => "COLLBAS",
    }
}

fn track(on: bool) -> WorkspaceCommand {
    WorkspaceCommand::Family(FamilyCommand::Lynx(LynxCommand::BufferFlips(on)))
}

fn address(base: Option<u16>) -> String {
    base.map_or_else(|| "----".to_owned(), |base| format!("${base:04X}"))
}

/// The kept moves of the three base registers, newest first.
fn moves(ui: &mut Ui, log: &LynxBufferFlipLog) {
    ui.add_space(6.);
    ui.strong("Buffer moves");
    for buffer in LynxTrackedBuffer::ALL {
        let state = log.state_for(buffer);
        ui.monospace(format!(
            "{:<8} now {}  before {}  {} moves{}",
            register(buffer),
            address(state.current_base),
            address(state.previous_base),
            state.flip_count,
            if state.flipped_last_frame {
                "  moved on the last frame"
            } else {
                ""
            }
        ));
    }
    if log.dropped != 0 {
        ui.weak(format!("{} older moves were not kept.", log.dropped));
    }
    for event in log.events.iter().rev().take(32) {
        ui.monospace(format!(
            "frame {:>8}  {:<8} ${:04X} -> ${:04X}",
            event.frame,
            register(event.buffer),
            event.previous_base,
            event.new_base
        ));
    }
}

impl Buffers {
    /// `views` is in the order of [`LynxTrackedBuffer::ALL`]. `tracking` is
    /// whether the base moves are tracked, where the probe can track them.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        views: &[Option<LynxBufferView>; 3],
        tracking: Option<bool>,
        flips: Option<&LynxBufferFlipLog>,
    ) -> Option<WorkspaceCommand> {
        let command = tracking.and_then(|on| {
            super::tracking(
                ui,
                on,
                track,
                WorkspaceCommand::Family(FamilyCommand::Lynx(LynxCommand::ClearBufferFlips)),
            )
        });
        ui.weak(
            "The three buffers at the current cut. Point at a pixel for its pen or collision number.",
        );
        ScrollArea::both()
            .id_salt("lynx-buffers")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    for ((slot, view), buffer) in
                        self.slots.iter_mut().zip(views).zip(LynxTrackedBuffer::ALL)
                    {
                        ui.vertical(|ui| slot.show(ui, buffer, view.as_ref()));
                    }
                });
                if let Some(view) = views.iter().flatten().find(|view| !view.is_collision) {
                    palette(ui, view);
                }
                if let Some(log) = flips {
                    moves(ui, log);
                }
            });
        command
    }
}

impl Slot {
    fn show(&mut self, ui: &mut Ui, buffer: LynxTrackedBuffer, view: Option<&LynxBufferView>) {
        let (title, register) = match buffer {
            LynxTrackedBuffer::DispAdr => ("Displayed buffer", "DISPADR"),
            LynxTrackedBuffer::VidBas => ("Draw buffer", "VIDBAS"),
            LynxTrackedBuffer::CollBas => ("Collision buffer", "COLLBAS"),
        };
        ui.strong(title);
        let Some(view) = view else {
            // Keep no stale picture while the snapshot is refused.
            self.shown = None;
            self.texture = None;
            ui.weak("Unavailable at this cut.");
            return;
        };
        ui.monospace(format!("{register} ${:04X}", view.base));
        if view.pixels_rgba.len() != LYNX_BUF_WIDTH * LYNX_BUF_HEIGHT * 4 {
            ui.weak("The snapshot is empty.");
            return;
        }
        if self.shown.as_ref() != Some(view) || self.texture.is_none() {
            let image = ColorImage::from_rgba_unmultiplied(
                [LYNX_BUF_WIDTH, LYNX_BUF_HEIGHT],
                &view.pixels_rgba,
            );
            if let Some(texture) = &mut self.texture {
                texture.set(image, TextureOptions::NEAREST);
            } else {
                self.texture = Some(ui.ctx().load_texture(
                    format!("lynx-buffer-{register}"),
                    image,
                    TextureOptions::NEAREST,
                ));
            }
            self.shown = Some(view.clone());
        }
        let Some(texture) = &self.texture else { return };
        // A buffer is 160 by 102 pixels.
        let shape = egui::vec2(160. * ZOOM, 102. * ZOOM);
        let response = ui.add(
            egui::Image::new((texture.id(), shape))
                .alt_text(title)
                .sense(Sense::hover()),
        );
        let under = response.hover_pos().and_then(|position| {
            let offset = (position - response.rect.min) / ZOOM;
            if offset.x < 0. || offset.y < 0. {
                return None;
            }
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "checked non-negative, and the lookup refuses a position outside the buffer"
            )]
            let (x, y) = (offset.x as usize, offset.y as usize);
            Some((x, y, view.index_at(x, y)?))
        });
        match under {
            Some((x, y, number)) if view.is_collision => {
                ui.monospace(format!("x {x:3}  y {y:3}  collision number {number}"))
            }
            Some((x, y, pen)) => ui.monospace(format!("x {x:3}  y {y:3}  pen {pen:X}")),
            None => ui.monospace(" "),
        };
        if view.raw_base != view.base {
            ui.weak(format!(
                "The register holds ${:04X}; its low two bits are ignored.",
                view.raw_base
            ));
        }
        if matches!(buffer, LynxTrackedBuffer::DispAdr) && view.latched_dispadr != view.base {
            ui.weak(format!(
                "Mikey latched ${:04X} for the frame on screen.",
                view.latched_dispadr
            ));
        }
        if view.flipped
            && let Some(previous) = view.previous_base
        {
            ui.weak(format!("Moved this frame from ${previous:04X}."));
        }
    }
}

/// Mikey's sixteen pens, with the `$GBR` value of each on hover.
fn palette(ui: &mut Ui, view: &LynxBufferView) {
    ui.add_space(6.);
    ui.strong("Mikey palette");
    ui.horizontal_wrapped(|ui| {
        for (pen, (&[red, green, blue], &gbr)) in
            view.palette_rgb.iter().zip(&view.palette_gbr).enumerate()
        {
            let (rect, response) = ui.allocate_exact_size(egui::vec2(18., 18.), Sense::hover());
            ui.painter()
                .rect_filled(rect, 2., Color32::from_rgb(red, green, blue));
            response.on_hover_text(format!("Pen {pen:X}  ${gbr:03X} (green, blue, red)"));
        }
    });
    if view.dispctl_flip {
        ui.weak("DISPCTL has the flip bit set: the screen shows this buffer upside down.");
    }
}
