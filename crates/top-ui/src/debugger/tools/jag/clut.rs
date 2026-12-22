// SPDX-License-Identifier: MPL-2.0
//! The colour lookup table, read as CRY16 or RGB16.

use egui::{Color32, ColorImage, Ui};
use top_host_api::JagVideoView;
use top_i18n::t;

use super::color;
use crate::lspc::Picture;

const CELL: usize = 14;
const SIDE: usize = 16 * CELL;
const SPAN: f32 = 224.;

pub(super) struct Viewer {
    rgb: bool,
    index: u8,
    grid: Picture,
}

impl Default for Viewer {
    fn default() -> Self {
        Self {
            rgb: false,
            index: 0,
            grid: Picture::new("jag-clut"),
        }
    }
}

impl Viewer {
    pub(super) fn show(&mut self, ui: &mut Ui, view: &JagVideoView) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.rgb, false, "CRY");
            ui.selectable_value(&mut self.rgb, true, "RGB");
        });
        let colors = if self.rgb {
            &view.clut_rgb
        } else {
            &view.clut_cry
        };
        let response = self.grid.show(ui, &grid(colors, self.index), 1.);
        if let Some(pointer) = response.interact_pointer_pos() {
            let local = pointer - response.rect.min;
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "bounds are checked before the cast"
            )]
            if (0. ..SPAN).contains(&local.x) && (0. ..SPAN).contains(&local.y) {
                self.index = (local.y as usize / CELL * 16 + local.x as usize / CELL) as u8;
            }
        }
        let index = usize::from(self.index);
        let word = view.clut.get(index).copied().unwrap_or(0);
        let [chroma, intensity] = word.to_be_bytes();
        let hex = |colors: &[[u8; 3]]| {
            let [red, green, blue] = colors.get(index).copied().unwrap_or_default();
            format!("#{red:02X}{green:02X}{blue:02X}")
        };
        ui.monospace(t!(
            "debug-jag-video-entry",
            index = index.to_string(),
            value = format!("{word:04X}")
        ));
        ui.monospace(format!(
            "CRY C {} R {} Y {intensity} → {}",
            chroma >> 4,
            chroma & 15,
            hex(&view.clut_cry)
        ));
        ui.monospace(format!(
            "RGB R {} B {} G {} → {}",
            word >> 11,
            (word >> 6) & 31,
            word & 63,
            hex(&view.clut_rgb)
        ));
    }
}

/// Sixteen by sixteen swatches with the selected one outlined.
fn grid(colors: &[[u8; 3]], selected: u8) -> ColorImage {
    let mut image = ColorImage::filled([SIDE, SIDE], Color32::BLACK);
    for (index, &rgb) in colors.iter().enumerate().take(256) {
        let (left, top) = (index % 16 * CELL, index / 16 * CELL);
        for y in 0..CELL {
            for x in 0..CELL {
                let edge = x == 0 || y == 0 || x == CELL - 1 || y == CELL - 1;
                image.pixels[(top + y) * SIDE + left + x] =
                    if edge && index == usize::from(selected) {
                        Color32::WHITE
                    } else {
                        color(rgb)
                    };
            }
        }
    }
    image
}
