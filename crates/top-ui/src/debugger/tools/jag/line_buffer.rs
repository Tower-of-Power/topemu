// SPDX-License-Identifier: MPL-2.0
//! The two physical line buffers at the current cut.

use egui::{Color32, ColorImage, ScrollArea, Ui};
use top_host_api::{JAG_LINE_WORDS, JagVideoView};
use top_i18n::t;

use super::color;
use crate::lspc::Picture;

const STRIP: usize = 16;

pub(super) struct Viewer {
    word: usize,
    banks: [Picture; 2],
}

impl Default for Viewer {
    fn default() -> Self {
        Self {
            word: 0,
            banks: [Picture::new("jag-line-a"), Picture::new("jag-line-b")],
        }
    }
}

impl Viewer {
    pub(super) fn show(&mut self, ui: &mut Ui, view: &JagVideoView) {
        ui.weak(t!("debug-jag-video-lines-help"));
        for (bank, picture) in self.banks.iter_mut().enumerate() {
            let name = ["A", "B"][bank];
            ui.label(if usize::from(view.scan_bank) == bank {
                t!("debug-jag-video-buffer-scan", name = name)
            } else {
                t!("debug-jag-video-buffer-write", name = name)
            });
            let image = strip(&view.buffer_rgb[bank]);
            ScrollArea::horizontal()
                .id_salt(("jag line buffer", bank))
                .show(ui, |ui| {
                    let response = picture.show(ui, &image, 1.);
                    if let Some(pointer) = response.interact_pointer_pos() {
                        let x = pointer.x - response.rect.min.x;
                        if x >= 0. {
                            #[expect(
                                clippy::cast_possible_truncation,
                                clippy::cast_sign_loss,
                                reason = "a non-negative position inside the strip"
                            )]
                            let word = x as usize;
                            self.word = word.min(JAG_LINE_WORDS - 1);
                        }
                    }
                });
        }
        let word = |bank: usize| view.buffers[bank].get(self.word).copied().unwrap_or(0);
        ui.monospace(t!(
            "debug-jag-video-word",
            word = self.word.to_string(),
            a = format!("{:04X}", word(0)),
            b = format!("{:04X}", word(1))
        ));
    }
}

fn strip(rgb: &[[u8; 3]]) -> ColorImage {
    let mut image = ColorImage::filled([JAG_LINE_WORDS, STRIP], Color32::BLACK);
    for row in image.pixels.as_chunks_mut::<JAG_LINE_WORDS>().0 {
        for (out, &pixel) in row.iter_mut().zip(rgb) {
            *out = color(pixel);
        }
    }
    image
}
