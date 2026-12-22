// SPDX-License-Identifier: MPL-2.0
//! The blitter log: each command of a field with its registers, windows, mode
//! and cost, and the bytes it wrote marked on the recorded screen lines.

use egui::{Color32, ColorImage, Grid, ScrollArea, Ui};
use top_host_api::{
    JAG_BLIT_REGISTER_NAMES, JagBlit, JagBlitEnd, JagBlitWindow, JagOpLine, JagVideoView,
};
use top_i18n::t;

use super::{Save, objects, save};
use crate::lspc::Picture;

const ZOOM: f32 = 2.;
const MARK: Color32 = Color32::from_rgb(255, 0, 255);

pub(super) struct Viewer {
    running: bool,
    selected: usize,
    picture: Picture,
}

impl Default for Viewer {
    fn default() -> Self {
        Self {
            running: false,
            selected: 0,
            picture: Picture::new("jag-blit-picture"),
        }
    }
}

impl Viewer {
    pub(super) fn show(&mut self, ui: &mut Ui, view: &JagVideoView) -> Option<Save> {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.running, false, t!("debug-jag-blit-last-field"));
            ui.selectable_value(&mut self.running, true, t!("debug-jag-blit-running-field"));
        });
        let frame = if self.running {
            &view.blits_running
        } else {
            &view.blits
        };
        let ticks: u64 = frame.blits.iter().map(|blit| blit.ticks).sum();
        ui.monospace(t!(
            "debug-jag-blit-status",
            blits = frame.blits.len().to_string(),
            ticks = ticks.to_string()
        ));
        if view.recording && !frame.whole && !frame.blits.is_empty() {
            ui.weak(t!("debug-jag-blit-partial"));
        }
        if frame.omitted != 0 {
            ui.label(t!(
                "debug-jag-blit-omitted",
                count = frame.omitted.to_string()
            ));
        }
        if frame.blits.is_empty() {
            ui.label(if view.recording {
                t!("debug-jag-blit-empty")
            } else {
                t!("debug-jag-video-start-frame")
            });
            return None;
        }
        self.selected = self.selected.min(frame.blits.len() - 1);
        let height = ui.spacing().interact_size.y;
        ScrollArea::vertical()
            .id_salt("jag blit list")
            .max_height(180.)
            .show_rows(ui, height, frame.blits.len(), |ui, rows| {
                for index in rows {
                    let text =
                        egui::RichText::new(describe(index, &frame.blits[index])).monospace();
                    if ui.selectable_label(self.selected == index, text).clicked() {
                        self.selected = index;
                    }
                }
            });
        let blit = &frame.blits[self.selected];
        ui.separator();
        detail(ui, blit);
        ui.separator();
        self.overlay(ui, view, blit)
    }

    fn overlay(&mut self, ui: &mut Ui, view: &JagVideoView, blit: &JagBlit) -> Option<Save> {
        ui.weak(t!("debug-jag-blit-overlay"));
        if blit.spans_cut {
            ui.label(t!("debug-jag-blit-spans-cut"));
        }
        if view.lines.is_empty() {
            ui.label(t!("debug-jag-blit-not-visible"));
            return None;
        }
        let mut image = objects::picture(view);
        if mark(&mut image, view, blit) == 0 {
            ui.label(t!("debug-jag-blit-not-visible"));
        }
        let clicked = ui.button(t!("debug-jag-video-save-png")).clicked();
        ScrollArea::both()
            .id_salt("jag blit picture")
            .max_height(320.)
            .show(ui, |ui| {
                self.picture.show(ui, &image, ZOOM);
            });
        clicked.then(|| save("jag-blit-overlay", &image))
    }
}

/// Paint the words that show bytes `blit` wrote. Returns how many.
fn mark(image: &mut ColorImage, view: &JagVideoView, blit: &JagBlit) -> usize {
    if blit.spans.is_empty() {
        return 0;
    }
    let width = image.size[0];
    let mut marked = 0;
    for (line, row) in view.lines.iter().zip(image.pixels.chunks_exact_mut(width)) {
        for word in written_words(line, blit) {
            if let Some(pixel) = row.get_mut(word) {
                *pixel = MARK;
                marked += 1;
            }
        }
    }
    marked
}

/// Line-buffer words whose source bytes `blit` wrote. A word counts only when
/// its object was the last to store it. Scaling ignores the sub-pixel phase.
fn written_words(line: &JagOpLine, blit: &JagBlit) -> Vec<usize> {
    let mut words = Vec::new();
    for (owner, object) in (1_u16..).zip(&line.objects) {
        if object.words == 0 {
            continue;
        }
        let (Some(bits), Some(x), Some(iwidth), Some(pitch), Some(first), Some(flags)) = (
            object.bits_per_pixel(),
            object.x(),
            object.iwidth(),
            object.pitch(),
            object.first_pixel(),
            object.flags(),
        ) else {
            continue;
        };
        let bits = u32::from(bits);
        let per_phrase = 64 / bits;
        let pixels = u32::from(iwidth) * per_phrase;
        // FIRSTPIX is a bit offset, masked by depth.
        let mask = match bits {
            1 => 0x3e,
            2 => 0x3c,
            4 => 0x38,
            32 => 0x20,
            _ => 0x30,
        };
        let skip = u32::from(first & mask) / bits;
        let scale = match object.scaling() {
            Some([h, ..]) if object.kind() == 1 => u32::from(h),
            _ => 32,
        };
        if scale == 0 {
            continue;
        }
        let stride = if bits == 32 { 2 } else { 1 };
        let shown = (pixels.saturating_sub(skip) * scale / 32).min(1024);
        for step in 0..shown {
            let source = skip + step * 32 / scale;
            let address = object
                .data()
                .wrapping_add(source / per_phrase * u32::from(pitch) * 8)
                .wrapping_add(source % per_phrase * bits / 8)
                & 0xff_ffff;
            let size = (bits / 8).max(1);
            if !(address..address + size).any(|byte| blit.wrote(byte)) {
                continue;
            }
            let offset = i32::try_from(step * stride).unwrap_or(i32::MAX);
            let start = i32::from(x).saturating_add(if flags[0] { -offset } else { offset });
            for half in 0..stride {
                let Ok(word) = usize::try_from(start + i32::try_from(half).unwrap_or_default())
                else {
                    continue;
                };
                if line.owners.get(word) == Some(&owner) {
                    words.push(word);
                }
            }
        }
    }
    words
}

fn describe(index: usize, blit: &JagBlit) -> String {
    let (outer, inner) = blit.count();
    let outer = if outer == 0 {
        0x1_0000
    } else {
        u32::from(outer)
    };
    let row = t!(
        "debug-jag-blit-row",
        index = index.to_string(),
        vc = (blit.vc & 0x7ff).to_string(),
        size = format!("{inner}×{outer}"),
        source = blit.source().generator.to_string(),
        destination = blit.destination().generator.to_string(),
        ticks = blit.ticks.to_string()
    );
    match blit.end {
        JagBlitEnd::Running => format!("{row} · {}", t!("debug-jag-video-line-running")),
        JagBlitEnd::Finished => row,
        JagBlitEnd::Aborted => format!("{row} · {}", t!("debug-jag-blit-aborted")),
    }
}

fn window(id: &str, window: JagBlitWindow) -> String {
    let step = match window.x_add {
        0 => t!("debug-jag-blit-step-phrase"),
        1 => t!("debug-jag-blit-step-pixel"),
        2 => t!("debug-jag-blit-step-hold"),
        _ => t!("debug-jag-blit-step-increment"),
    };
    t!(
        id,
        generator = window.generator.to_string(),
        base = format!("{:06X}", window.base),
        x = window.x.to_string(),
        y = window.y.to_string(),
        bpp = window.bits_per_pixel.to_string(),
        width = window.width.to_string(),
        step = step
    )
}

fn detail(ui: &mut Ui, blit: &JagBlit) {
    let bits: Vec<_> = blit.command_bits().collect();
    ui.monospace(t!(
        "debug-jag-blit-mode",
        command = format!("{:08X}", blit.command()),
        bits = if bits.is_empty() {
            "—".to_owned()
        } else {
            bits.join(" ")
        }
    ));
    let on = |set: bool| {
        if set {
            t!("debug-jag-blit-on")
        } else {
            t!("debug-jag-blit-off")
        }
    };
    ui.monospace(t!(
        "debug-jag-blit-shading",
        gouraud = on(blit.gouraud()),
        depth = on(blit.depth())
    ));
    ui.monospace(window("debug-jag-blit-source", blit.source()));
    ui.monospace(window("debug-jag-blit-destination", blit.destination()));
    ui.monospace(t!(
        "debug-jag-blit-cost",
        ticks = blit.ticks.to_string(),
        reads = blit.reads.to_string(),
        writes = blit.writes.to_string(),
        hc = (blit.hc & 0x3ff).to_string(),
        vc = (blit.vc & 0x7ff).to_string()
    ));
    ui.collapsing(t!("debug-jag-blit-registers"), |ui| {
        Grid::new("jag-blit-registers")
            .striped(true)
            .show(ui, |ui| {
                let registers: Vec<_> =
                    JAG_BLIT_REGISTER_NAMES.iter().zip(blit.registers).collect();
                for row in registers.chunks(3) {
                    for &(name, value) in row {
                        ui.label(*name);
                        ui.monospace(format!("${value:08X}"));
                    }
                    ui.end_row();
                }
            });
    });
}

#[cfg(test)]
mod tests {
    use top_host_api::JagOpObject;

    use super::*;

    #[test]
    fn only_owned_words_showing_written_bytes_are_marked() {
        // A 16 bpp bitmap at X 10, one phrase of data at $3000.
        let object = JagOpObject {
            header: (0x3000 >> 3) << 43,
            attributes: Some(0x0a | 4 << 12 | 1 << 15 | 1 << 28),
            words: 4,
            ..JagOpObject::default()
        };
        let mut owners = vec![0; 720];
        owners[10..13].fill(1);
        let line = JagOpLine {
            objects: vec![object],
            owners,
            ..JagOpLine::default()
        };
        let mut blit = JagBlit {
            spans: vec![(0x3002, 6)],
            ..JagBlit::default()
        };
        // Word 13 belongs to nothing, word 10 shows unwritten bytes.
        assert_eq!(written_words(&line, &blit), [11, 12]);
        blit.spans.clear();
        assert!(written_words(&line, &blit).is_empty());
    }
}
