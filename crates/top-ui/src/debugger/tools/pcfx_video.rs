// SPDX-License-Identifier: MPL-2.0
//! PC-FX video pages and read-only export controls.

use egui::{TextureHandle, Ui};
use top_host_api::{
    Huc6270Request, PcfxEncoderView, PcfxKingView, PcfxKramView, PcfxRainbowView, PcfxVideoRequest,
    PcfxVideoView,
};
use top_i18n::t;

use super::{Command, huc6270};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    VdcA,
    VdcB,
    King,
    Kram,
    Rainbow,
    Encoder,
}

#[derive(Default)]
pub(super) struct Video {
    page: Page,
    vdc: [Huc6270Request; 2],
    king: u8,
    kram: u32,
    texture: Option<TextureHandle>,
}

impl Video {
    pub(super) fn request(&self) -> PcfxVideoRequest {
        match self.page {
            Page::VdcA => PcfxVideoRequest::VdcA(self.vdc[0]),
            Page::VdcB => PcfxVideoRequest::VdcB(self.vdc[1]),
            Page::King => PcfxVideoRequest::King { layer: self.king },
            Page::Kram => PcfxVideoRequest::Kram { start: self.kram },
            Page::Rainbow => PcfxVideoRequest::Rainbow,
            Page::Encoder => PcfxVideoRequest::Encoder,
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, view: Option<&PcfxVideoView>) -> Option<Command> {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.page, Page::VdcA, "VDC A");
            ui.selectable_value(&mut self.page, Page::VdcB, "VDC B");
            ui.selectable_value(&mut self.page, Page::King, "KING");
            ui.selectable_value(&mut self.page, Page::Kram, "KRAM");
            ui.selectable_value(&mut self.page, Page::Rainbow, "Rainbow");
            ui.selectable_value(&mut self.page, Page::Encoder, "HuC6261");
        });
        let Some(view) = view else {
            ui.weak(t!("debug-fx-reading"));
            return None;
        };
        match (self.page, view) {
            (Page::VdcA, PcfxVideoView::VdcA(view)) => self.show_vdc(ui, view, 0, "pcfx-vdc-a"),
            (Page::VdcB, PcfxVideoView::VdcB(view)) => self.show_vdc(ui, view, 1, "pcfx-vdc-b"),
            (Page::King, PcfxVideoView::King(view)) => self.king(ui, view),
            (Page::Kram, PcfxVideoView::Kram(view)) => {
                self.kram(ui, view);
                None
            }
            (Page::Rainbow, PcfxVideoView::Rainbow(view)) => rainbow(ui, view, &mut self.texture),
            (Page::Encoder, PcfxVideoView::Encoder(view)) => {
                encoder(ui, view);
                None
            }
            _ => {
                ui.weak(t!("debug-fx-reading"));
                None
            }
        }
    }

    fn show_vdc(
        &mut self,
        ui: &mut Ui,
        view: &top_host_api::Huc6270View,
        index: usize,
        name: &'static str,
    ) -> Option<Command> {
        huc6270::controls(ui, &mut self.vdc[index], view.tile_pages);
        if self.vdc[index] == view.request {
            huc6270::show(ui, view, &mut self.texture, name)
        } else {
            None
        }
    }

    fn king(&mut self, ui: &mut Ui, view: &PcfxKingView) -> Option<Command> {
        ui.horizontal(|ui| {
            for n in 0..4 {
                ui.selectable_value(&mut self.king, n, format!("BG{n}"));
            }
        });
        ui.label(t!("debug-fx-beam", line = view.line, clock = view.clock));
        ui.monospace(format!("SR ${:04X}", view.status));
        let layer = view.layers[usize::from(self.king)];
        egui::Grid::new("king-layer").striped(true).show(ui, |ui| {
            for (label, value) in [
                (t!("debug-fx-mode"), format!("${:X}", layer.mode)),
                (t!("debug-fx-priority"), layer.priority.to_string()),
                (
                    t!("debug-fx-scroll"),
                    format!("{} · {}", layer.scroll[0], layer.scroll[1]),
                ),
                (
                    t!("debug-fx-main"),
                    layer_info(layer.main_size, layer.main_bases),
                ),
                (
                    t!("debug-fx-sub"),
                    layer_info(layer.sub_size, layer.sub_bases),
                ),
                (t!("debug-fx-wrap"), flag(layer.wraps)),
            ] {
                ui.label(label);
                ui.monospace(value);
                ui.end_row();
            }
            if let Some(affine) = layer.affine {
                let [a, b, c, d] = affine.matrix;
                let [center_x, center_y] = affine.center;
                ui.label(t!("debug-fx-matrix"));
                ui.monospace(format!("⎡{a:>6} {b:>6}⎤  / 256\n⎣{c:>6} {d:>6}⎦"));
                ui.end_row();
                ui.label(t!("debug-fx-center"));
                ui.monospace(format!("({center_x}, {center_y})"));
                ui.end_row();
            }
        });
        ui.collapsing(t!("debug-fx-program"), |ui| {
            ui.monospace(
                view.program
                    .iter()
                    .enumerate()
                    .map(|(i, word)| format!("{i:X}={word:03X}"))
                    .collect::<Vec<_>>()
                    .join("  "),
            );
        });
        if self.king != view.layer {
            return None;
        }
        ui.weak(t!("debug-fx-king-preview"));
        huc6270::image(
            ui,
            &view.image,
            &mut self.texture,
            format!("pcfx-king-bg{}", view.layer),
        )
    }

    fn kram(&mut self, ui: &mut Ui, view: &PcfxKramView) {
        let max = view.end.saturating_sub(128);
        ui.horizontal_wrapped(|ui| {
            ui.label(t!("debug-fx-word-address"));
            ui.add(
                egui::DragValue::new(&mut self.kram)
                    .range(0..=max)
                    .hexadecimal(5, false, true),
            );
            if ui
                .add_enabled(view.start != 0, egui::Button::new("←"))
                .on_hover_text(t!("debug-fx-previous"))
                .clicked()
            {
                self.kram = view.start.saturating_sub(128);
            }
            if ui
                .add_enabled(view.start < max, egui::Button::new("→"))
                .on_hover_text(t!("debug-fx-next"))
                .clicked()
            {
                self.kram = view.start + 128;
            }
        });
        let page = view.start >> 18;
        let bank = if view.start & (1 << 17) == 0 {
            "A"
        } else {
            "B"
        };
        ui.label(t!("debug-fx-kram-location", page = page, bank = bank));
        egui::Grid::new("pcfx-kram").striped(true).show(ui, |ui| {
            for (row, words) in view.words.chunks(8).enumerate() {
                ui.monospace(format!(
                    "${:05X}",
                    view.start + u32::try_from(row * 8).unwrap_or_default()
                ));
                for word in words {
                    ui.monospace(format!("{word:04X}"));
                }
                ui.end_row();
            }
        });
    }
}

fn layer_info(size: [u16; 2], bases: [u8; 2]) -> String {
    let [width, height] = size;
    let [bat, cg] = bases;
    format!("{width} × {height}   BAT ${bat:02X}   CG ${cg:02X}")
}

pub(super) fn flag(set: bool) -> String {
    if set {
        t!("debug-fx-on")
    } else {
        t!("debug-fx-off")
    }
}

pub(super) fn phase(phase: u8) -> String {
    match phase {
        0 => t!("debug-fx-idle"),
        1 => t!("debug-fx-search-marker"),
        2 => t!("debug-fx-marker"),
        3 | 4 => t!("debug-fx-block-size"),
        5 | 6 => t!("debug-fx-tables"),
        7 => "RLE".to_owned(),
        8 => "JPEG".to_owned(),
        9 => t!("debug-fx-complete"),
        10 => t!("debug-fx-malformed"),
        11 => t!("debug-fx-off"),
        12 => t!("debug-fx-no-header"),
        13 => t!("debug-fx-underrun"),
        _ => "—".to_owned(),
    }
}

fn rainbow(
    ui: &mut Ui,
    view: &PcfxRainbowView,
    texture: &mut Option<TextureHandle>,
) -> Option<Command> {
    let [control, scroll, sync, y, u, v] = view.registers;
    ui.monospace(format!(
        "CTRL ${control:04X}  HSC ${scroll:04X}  HSYNC ${sync:04X}"
    ));
    ui.monospace(format!("NY ${y:04X}  NU ${u:04X}  NV ${v:04X}"));
    egui::Grid::new("rainbow-state")
        .striped(true)
        .show(ui, |ui| {
            for (label, value) in [
                (t!("debug-fx-phase"), phase(view.phase)),
                (
                    t!("debug-fx-window-row"),
                    format!("{} / {}", view.window, view.row),
                ),
                (t!("debug-fx-marker"), format!("${:02X}", view.marker)),
                (
                    t!("debug-fx-bytes"),
                    format!("{} / {}", view.remaining, view.scanned),
                ),
                (t!("debug-fx-rle-pixels"), view.rle_pixels.to_string()),
                (
                    t!("debug-fx-jpeg-position"),
                    format!("{} / {} / {}", view.jpeg[0], view.jpeg[1], view.jpeg[2]),
                ),
                (t!("debug-fx-no-header"), flag(view.no_header)),
                (t!("debug-fx-marker-restart"), flag(view.restarted)),
            ] {
                ui.label(label);
                ui.monospace(value);
                ui.end_row();
            }
        });
    if let Some(image) = &view.image {
        huc6270::image(ui, image, texture, "pcfx-rainbow-frame".to_owned())
    } else {
        ui.weak(t!("debug-fx-no-strips"));
        None
    }
}

fn encoder(ui: &mut Ui, view: &PcfxEncoderView) {
    ui.label(t!("debug-fx-beam", line = view.line, clock = view.clock));
    ui.monospace(format!(
        "SR ${:04X}  CPA ${:03X}  CPW ${:04X}",
        view.status, view.palette_address, view.palette_latch
    ));
    ui.weak(t!("debug-fx-mixer-order"));
    egui::Grid::new("pcfx-priority")
        .striped(true)
        .show(ui, |ui| {
            for label in [
                t!("debug-fx-plane"),
                t!("debug-fx-enabled"),
                t!("debug-fx-priority"),
                t!("debug-fx-blend-pair"),
                t!("debug-fx-palette-offset"),
            ] {
                ui.label(label);
            }
            ui.end_row();
            for row in view.planes {
                let name = match row.plane {
                    n @ 0..=3 => format!("KING BG{n}"),
                    4 => t!("debug-fx-vdc-bg"),
                    5 => t!("debug-fx-vdc-sprites"),
                    _ => "Rainbow".to_owned(),
                };
                ui.label(name);
                ui.label(flag(row.enabled));
                ui.monospace(row.priority.to_string());
                ui.monospace(row.blend_pair.to_string());
                ui.monospace(format!("${:02X}", row.palette_offset));
                ui.end_row();
            }
        });
    ui.collapsing(t!("debug-fx-registers"), |ui| {
        egui::Grid::new("pcfx-encoder-registers")
            .striped(true)
            .show(ui, |ui| {
                ui.label(t!("debug-fx-register"));
                ui.label(t!("debug-fx-live"));
                ui.label(t!("debug-fx-latched"));
                ui.end_row();
                let names = [
                    "CR", "CPO1", "CPO2", "CPO3", "CPO4", "PRI1", "PRI2", "CKY", "CKU", "CKV",
                    "CCR", "BLE", "SPBL", "1A", "1B", "2A", "2B", "3A", "3B",
                ];
                for ((register, live), latched) in
                    names.into_iter().zip(view.live).zip(view.latched)
                {
                    ui.monospace(register);
                    ui.monospace(format!("${live:04X}"));
                    ui.monospace(format!("${latched:04X}"));
                    ui.end_row();
                }
            });
    });
}
