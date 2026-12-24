// SPDX-License-Identifier: MPL-2.0
//! The objects in the picture of the Odyssey² / Videopac, and the register
//! writes of the same field. The log comes from the probe; this module only
//! paints it.
use egui::{Color32, Mesh, Rect, ScrollArea, Sense, Shape, TextStyle, Ui, Vec2, vec2};
use top_host_api::{
    FamilyCommand, Odyssey2Command, Odyssey2VideoLogView, Odyssey2VideoWrite, WorkspaceCommand,
};
use top_i18n::t;

use super::odyssey2_video::objects;

/// Size on the screen of one half dot of one line.
const HALF_DOT: Vec2 = vec2(1.5, 1.5);
const BACKGROUND: Color32 = Color32::from_gray(24);
const OVERLAP: Color32 = Color32::WHITE;
/// One colour for each bit of a collision register.
const CLASSES: [Color32; 8] = [
    Color32::from_rgb(230, 159, 0),
    Color32::from_rgb(86, 180, 233),
    Color32::from_rgb(240, 228, 66),
    Color32::from_rgb(204, 121, 167),
    Color32::from_rgb(110, 110, 150),
    Color32::from_rgb(140, 140, 110),
    Color32::from_rgb(213, 94, 0),
    Color32::from_rgb(0, 158, 115),
];

fn color(bits: u8) -> Color32 {
    match bits.count_ones() {
        0 => BACKGROUND,
        1 => CLASSES[bits.trailing_zeros() as usize],
        _ => OVERLAP,
    }
}

pub(super) fn show(ui: &mut Ui, view: Option<&Odyssey2VideoLogView>) -> Option<WorkspaceCommand> {
    let label = if view.is_some() {
        t!("debug-odyssey2-log-stop")
    } else {
        t!("debug-odyssey2-log-start")
    };
    let command = ui.button(label).clicked().then(|| {
        let log = Odyssey2Command::VideoLog(view.is_none());
        WorkspaceCommand::Family(FamilyCommand::Odyssey2(log))
    });
    let Some(view) = view else {
        ui.label(t!("debug-odyssey2-log-off"));
        return command;
    };
    legend(ui, view);
    picture(ui, view);
    ui.separator();
    writes(ui, &view.writes);
    command
}

/// The classes that the picture has.
fn legend(ui: &mut Ui, view: &Odyssey2VideoLogView) {
    let (mut seen, mut overlap) = (0, false);
    for &bits in &view.classes {
        seen |= bits;
        overlap |= bits.count_ones() > 1;
    }
    ui.horizontal_wrapped(|ui| {
        for bit in (0..8).map(|bit| 1 << bit).filter(|bit| seen & bit != 0) {
            ui.colored_label(color(bit), "■");
            ui.label(objects(bit));
        }
        if overlap {
            ui.colored_label(OVERLAP, "■");
            ui.label(t!("debug-odyssey2-overlap"));
        }
    });
}

fn picture(ui: &mut Ui, view: &Odyssey2VideoLogView) {
    let size = HALF_DOT * vec2(view.columns.into(), view.lines.into());
    let (area, response) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter_at(area);
    painter.rect_filled(area, 0., BACKGROUND);
    let mut mesh = Mesh::default();
    let rows = view.classes.chunks_exact(usize::from(view.columns).max(1));
    for (line, row) in (0..view.lines).zip(rows) {
        let mut column = 0_u16;
        for run in row.chunk_by(|a, b| a == b) {
            let width = u16::try_from(run.len()).unwrap_or(u16::MAX);
            if run[0] != 0 {
                let corner = area.min + HALF_DOT * vec2(column.into(), line.into());
                let rect = Rect::from_min_size(corner, HALF_DOT * vec2(width.into(), 1.));
                mesh.add_colored_rect(rect, color(run[0]));
            }
            column = column.saturating_add(width);
        }
    }
    painter.add(Shape::mesh(mesh));
    if let Some(at) = response.hover_pos() {
        let at = (at - area.min) / HALF_DOT;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Saturates.
        let [column, line] = [at.x as u16, at.y as u16];
        let index = usize::from(line) * usize::from(view.columns) + usize::from(column);
        if let Some(&bits) = view.classes.get(index) {
            response.on_hover_text_at_pointer(t!(
                "debug-odyssey2-place",
                line = line,
                dot = dot(column),
                objects = objects(bits)
            ));
        }
    }
}

/// A half dot as a dot with one decimal.
fn dot(half_dot: u16) -> String {
    let half = if half_dot % 2 == 0 { 0 } else { 5 };
    format!("{}.{half}", half_dot / 2)
}

fn cells(write: &Odyssey2VideoWrite) -> [String; 5] {
    [
        write.line.to_string(),
        dot(write.half_dot),
        format!("${:02X}", write.register),
        format!("${:02X}", write.value),
        write
            .pc
            .map_or_else(|| "-".to_owned(), |pc| format!("${pc:03X}")),
    ]
}

fn writes(ui: &mut Ui, writes: &[Odyssey2VideoWrite]) {
    ui.strong(t!("debug-odyssey2-writes", count = writes.len()));
    if writes.is_empty() {
        return;
    }
    let column = |ui: &mut Ui, text: egui::RichText| {
        let height = ui.text_style_height(&TextStyle::Body);
        ui.add_sized([80., height], egui::Label::new(text));
    };
    ui.horizontal(|ui| {
        for heading in [
            t!("debug-odyssey2-write-line"),
            t!("debug-odyssey2-write-dot"),
            t!("debug-odyssey2-write-register"),
            t!("debug-odyssey2-write-value"),
            t!("debug-odyssey2-write-from"),
        ] {
            column(ui, egui::RichText::new(heading).strong());
        }
    });
    let height = ui.text_style_height(&TextStyle::Body);
    ScrollArea::vertical()
        .id_salt("odyssey2 writes")
        .max_height(240.)
        .auto_shrink([false, true])
        .show_rows(ui, height, writes.len(), |ui, rows| {
            for write in &writes[rows] {
                ui.horizontal(|ui| {
                    for cell in cells(write) {
                        column(ui, egui::RichText::new(cell).monospace());
                    }
                    if write.ignored {
                        ui.weak(t!("debug-odyssey2-write-ignored"));
                    }
                });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_reads_as_a_place_and_an_address() {
        let write = Odyssey2VideoWrite {
            line: 12,
            half_dot: 25,
            pc: Some(0x40a),
            register: 0xa3,
            value: 7,
            ignored: false,
        };
        assert_eq!(cells(&write), ["12", "12.5", "$A3", "$07", "$40A"]);
    }

    #[test]
    fn every_class_can_be_painted() {
        let ctx = egui::Context::default();
        let full = Odyssey2VideoLogView {
            writes: vec![
                Odyssey2VideoWrite {
                    ignored: true,
                    ..Odyssey2VideoWrite::default()
                };
                500
            ],
            columns: 16,
            lines: 16,
            classes: (0..=0xff).collect(),
        };
        for view in [None, Some(&Odyssey2VideoLogView::default()), Some(&full)] {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert_eq!(show(ui, view), None);
            });
            assert!(!output.shapes.is_empty());
            output.textures_delta.clear();
        }
    }
}
