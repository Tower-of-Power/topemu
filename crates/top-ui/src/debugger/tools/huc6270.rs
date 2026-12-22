// SPDX-License-Identifier: MPL-2.0
//! `HuC6270` tiles, BAT, SATB and registers, independent of the host board.

use egui::{ColorImage, TextureHandle, TextureOptions, Ui};
use top_host_api::{DebugRgba, Huc6270Page, Huc6270Request, Huc6270View};
use top_i18n::t;

use super::Command;

pub(super) fn controls(ui: &mut Ui, request: &mut Huc6270Request, tile_pages: u8) {
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut request.page, Huc6270Page::Tiles, t!("debug-fx-tiles"));
        ui.selectable_value(&mut request.page, Huc6270Page::Bat, "BAT");
        ui.selectable_value(&mut request.page, Huc6270Page::Sprite, "SATB");
        match request.page {
            Huc6270Page::Tiles => {
                let max_page = tile_pages.saturating_sub(1);
                ui.label(t!("debug-fx-tile-page"));
                ui.add(egui::DragValue::new(&mut request.tile_page).range(0..=max_page));
                ui.label(t!("debug-fx-palette"));
                ui.add(egui::DragValue::new(&mut request.palette).range(0..=15));
            }
            Huc6270Page::Sprite => {
                ui.label(t!("debug-fx-sprite"));
                ui.add(egui::DragValue::new(&mut request.sprite).range(0..=63));
            }
            Huc6270Page::Bat => {}
        }
    });
}

pub(super) fn show(
    ui: &mut Ui,
    view: &Huc6270View,
    texture: &mut Option<TextureHandle>,
    chip: &'static str,
) -> Option<Command> {
    ui.label(t!("debug-fx-beam", line = view.line, clock = view.clock));
    ui.monospace(format!(
        "AR ${:02X}  SR ${:02X}  VRR ${:04X}  IRQ {}",
        view.selected,
        view.status,
        view.data,
        u8::from(view.irq),
    ));
    let asset = match view.request.page {
        Huc6270Page::Tiles => {
            let first = u16::from(view.request.tile_page) * 256;
            ui.monospace(format!("${first:03X}–${:03X}", first + 255));
            format!(
                "tiles-{:02x}-pal{:x}",
                view.request.tile_page, view.request.palette
            )
        }
        Huc6270Page::Bat => {
            let [w, h] = view.bat_size;
            ui.monospace(format!("BAT {w} × {h}"));
            "bat".to_owned()
        }
        Huc6270Page::Sprite => {
            if let Some([y, x, pattern, attr]) = view.sprite_words {
                let coord = |value: u16| i16::try_from(value & 1023).unwrap_or_default();
                let x = coord(x) - 32;
                let y = coord(y) - 64;
                ui.monospace(format!("X {x}  Y {y}  CG ${pattern:04X}  ATTR ${attr:04X}"));
            }
            format!("satb-{:02x}", view.request.sprite)
        }
    };
    let command = image(ui, &view.image, texture, format!("{chip}-{asset}"));
    ui.collapsing(t!("debug-fx-registers"), |ui| {
        egui::Grid::new("huc6270-registers")
            .striped(true)
            .show(ui, |ui| {
                for (index, row) in view.registers.chunks(4).enumerate() {
                    ui.monospace(format!("{:02X}", index * 4));
                    for word in row {
                        ui.monospace(format!("${word:04X}"));
                    }
                    ui.end_row();
                }
            });
    });
    command
}

pub(super) fn image(
    ui: &mut Ui,
    image: &DebugRgba,
    slot: &mut Option<TextureHandle>,
    name: String,
) -> Option<Command> {
    let (width, height) = (usize::from(image.width), usize::from(image.height));
    if width == 0 || height == 0 || image.pixels.len() != width * height {
        return None;
    }
    let color = ColorImage::new(
        [width, height],
        image
            .pixels
            .iter()
            .map(|&[r, g, b, a]| egui::Color32::from_rgba_unmultiplied(r, g, b, a))
            .collect(),
    );
    let command = if ui.button(t!("debug-fx-save-png")).clicked() {
        match crate::vdp::png(&color) {
            Ok(bytes) => Some(Command::SavePng { name, bytes }),
            Err(_) => {
                ui.colored_label(ui.visuals().warn_fg_color, t!("debug-fx-png-error"));
                None
            }
        }
    } else {
        None
    };
    let tex = if let Some(tex) = slot {
        tex.set(color, TextureOptions::NEAREST);
        tex
    } else {
        slot.insert(
            ui.ctx()
                .load_texture("hardware-image", color, TextureOptions::NEAREST),
        )
    };
    let size = egui::vec2(f32::from(image.width), f32::from(image.height));
    let scale = (ui.available_width() / size.x).min(440. / size.y).min(3.);
    ui.image((tex.id(), size * scale));
    command
}
