// SPDX-License-Identifier: MPL-2.0
//! Object lists per line: the composed picture with pixel lookup, the cost of
//! each pass, the objects it visited and the selected object's bitmap.

use egui::{Color32, ColorImage, Grid, ScrollArea, Ui};
use top_host_api::{JagBitmap, JagOpEnd, JagOpLine, JagOpObject, JagVideoView};
use top_i18n::t;

use super::{Save, checker, color, save};
use crate::{design, lspc::Picture};

const PICTURE_STEP: usize = 360;
const ZOOM: f32 = 2.;

pub(super) struct Viewer {
    line: Option<u16>,
    object: u16,
    /// The line and word last looked up.
    picked: Option<(u16, usize)>,
    picture: Picture,
    bitmap: Picture,
}

impl Default for Viewer {
    fn default() -> Self {
        Self {
            line: None,
            object: 0,
            picked: None,
            picture: Picture::new("jag-op-picture"),
            bitmap: Picture::new("jag-op-bitmap"),
        }
    }
}

impl Viewer {
    pub(super) fn selected(&self) -> Option<(u16, u16)> {
        self.line.map(|line| (line, self.object))
    }

    /// Select the line at `row` of the picture and the object that drew `word`.
    fn pick(&mut self, view: &JagVideoView, row: usize, word: usize) {
        let Some(line) = view.lines.get(row) else {
            return;
        };
        self.line = Some(line.vc);
        self.picked = Some((line.vc, word));
        if let Some((index, _)) = line.object_at(word) {
            self.object = index;
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, view: &JagVideoView) -> Option<Save> {
        ui.monospace(t!(
            "debug-jag-video-status",
            olp = format!("{:06X}", view.olp),
            flag = u8::from(view.object_flag).to_string(),
            lines = view.lines.len().to_string()
        ));
        if view.lines.is_empty() {
            ui.label(if view.recording {
                t!("debug-jag-video-no-pass")
            } else {
                t!("debug-jag-video-start-frame")
            });
            return None;
        }
        if self.line.and_then(|vc| view.line(vc)).is_none() {
            self.line = view.lines.first().map(|line| line.vc);
            self.object = 0;
            self.picked = None;
        }
        ui.weak(t!("debug-jag-video-click-pixel"));
        let image = picture(view);
        let save_picture = ui.button(t!("debug-jag-video-save-png")).clicked();
        ScrollArea::both()
            .id_salt("jag op picture")
            .max_height(320.)
            .show(ui, |ui| {
                let response = self.picture.show(ui, &image, ZOOM);
                if response.clicked()
                    && let Some(pointer) = response.interact_pointer_pos()
                {
                    let local = (pointer - response.rect.min) / ZOOM;
                    if local.x >= 0. && local.y >= 0. {
                        #[expect(
                            clippy::cast_possible_truncation,
                            clippy::cast_sign_loss,
                            reason = "a non-negative position inside the picture"
                        )]
                        self.pick(view, local.y as usize, local.x as usize);
                    }
                }
            });
        if let Some((vc, word)) = self.picked
            && let Some(line) = view.line(vc)
        {
            ui.monospace(describe_pick(line, word));
        }
        ui.separator();
        self.lines(ui, view);
        if let Some(line) = self.line.and_then(|vc| view.line(vc)) {
            ui.separator();
            self.objects(ui, line);
            if let Some(object) = line.objects.get(usize::from(self.object)) {
                self.detail(ui, object, view.bitmap.as_ref());
            }
        }
        save_picture.then(|| save("jag-op-picture", &image))
    }

    fn lines(&mut self, ui: &mut Ui, view: &JagVideoView) {
        ui.label(t!("debug-jag-video-line-cost"));
        let height = ui.spacing().interact_size.y;
        ScrollArea::vertical()
            .id_salt("jag op lines")
            .max_height(150.)
            .show_rows(ui, height, view.lines.len(), |ui, rows| {
                for line in &view.lines[rows] {
                    let text = describe_line(line);
                    let text = if line.end == JagOpEnd::CutOff {
                        egui::RichText::new(text)
                            .monospace()
                            .color(design::DARK.danger_text)
                    } else {
                        egui::RichText::new(text).monospace()
                    };
                    if ui
                        .selectable_label(self.line == Some(line.vc), text)
                        .clicked()
                    {
                        self.line = Some(line.vc);
                        self.object = 0;
                        self.picked = None;
                    }
                }
            });
    }

    fn objects(&mut self, ui: &mut Ui, line: &JagOpLine) {
        ui.label(t!("debug-jag-video-list-at", vc = line.vc.to_string()));
        ScrollArea::both()
            .id_salt("jag op objects")
            .max_height(220.)
            .show(ui, |ui| {
                Grid::new("jag-op-objects").striped(true).show(ui, |ui| {
                    for header in [
                        "#".to_owned(),
                        t!("debug-jag-video-col-address"),
                        t!("debug-jag-video-col-type"),
                        "X".to_owned(),
                        "Y".to_owned(),
                        t!("debug-jag-video-col-height"),
                        t!("debug-jag-video-col-depth"),
                        t!("debug-jag-video-col-scale"),
                        t!("debug-jag-video-col-flags"),
                        t!("debug-jag-video-col-words"),
                        t!("debug-jag-video-col-ticks"),
                        t!("debug-jag-video-col-branch"),
                    ] {
                        ui.label(header);
                    }
                    ui.end_row();
                    for (index, object) in (0_u16..).zip(&line.objects) {
                        if ui
                            .selectable_label(self.object == index, format!("{index}"))
                            .clicked()
                        {
                            self.object = index;
                        }
                        for cell in row(object) {
                            ui.monospace(cell);
                        }
                        ui.end_row();
                    }
                });
            });
        if line.omitted != 0 {
            ui.label(t!(
                "debug-jag-video-omitted",
                count = line.omitted.to_string()
            ));
        }
    }

    fn detail(&mut self, ui: &mut Ui, object: &JagOpObject, bitmap: Option<&JagBitmap>) {
        ui.separator();
        ui.monospace(t!(
            "debug-jag-video-object-head",
            kind = object.kind_name(),
            address = format!("{:06X}", object.address),
            header = format!("{:016X}", object.header),
            link = format!("{:06X}", object.link())
        ));
        if !object.is_bitmap() {
            return;
        }
        if let (Some(pitch), Some(dwidth), Some(iwidth), Some(index), Some(first)) = (
            object.pitch(),
            object.dwidth(),
            object.iwidth(),
            object.palette_index(),
            object.first_pixel(),
        ) {
            ui.monospace(t!(
                "debug-jag-video-object-data",
                data = format!("{:06X}", object.data()),
                pitch = pitch.to_string(),
                dwidth = dwidth.to_string(),
                iwidth = iwidth.to_string(),
                index = index.to_string(),
                first = first.to_string()
            ));
        } else {
            ui.label(t!("debug-jag-video-no-rows"));
        }
        let Some(bitmap) = bitmap.filter(|b| b.width != 0 && b.height != 0) else {
            ui.weak(t!("debug-jag-video-no-bitmap"));
            return;
        };
        ui.label(t!(
            "debug-jag-video-bitmap",
            width = bitmap.width.to_string(),
            height = bitmap.height.to_string()
        ));
        let size = [usize::from(bitmap.width), usize::from(bitmap.height)];
        let mut image = ColorImage::filled(size, Color32::TRANSPARENT);
        for (index, (pixel, out)) in bitmap.pixels.iter().zip(&mut image.pixels).enumerate() {
            *out = pixel.map_or_else(|| checker(index % size[0], index / size[0]), color);
        }
        ScrollArea::both()
            .id_salt("jag op bitmap")
            .max_height(260.)
            .show(ui, |ui| {
                self.bitmap.show(ui, &image, ZOOM);
            });
    }
}

/// Wide enough for the rightmost stored word, in whole steps.
pub(super) fn picture(view: &JagVideoView) -> ColorImage {
    let used = view
        .lines
        .iter()
        .filter_map(|line| line.owners.iter().rposition(|&owner| owner != 0))
        .max()
        .map_or(1, |word| word + 1);
    let width = used.next_multiple_of(PICTURE_STEP);
    let mut image = ColorImage::filled([width, view.lines.len()], Color32::TRANSPARENT);
    for (y, (line, out)) in view
        .lines
        .iter()
        .zip(image.pixels.chunks_exact_mut(width))
        .enumerate()
    {
        for (x, pixel) in out.iter_mut().enumerate() {
            *pixel = match (line.owners.get(x), line.rgb.get(x)) {
                (Some(&owner), Some(&rgb)) if owner != 0 => color(rgb),
                _ => checker(x, y),
            };
        }
    }
    image
}

fn describe_line(line: &JagOpLine) -> String {
    let row = t!(
        "debug-jag-video-line-row",
        vc = format!("{:4}", line.vc),
        objects = (line.objects.len() as u64 + u64::from(line.omitted)).to_string(),
        phrases = line.phrases.to_string(),
        ticks = line.ticks.to_string()
    );
    match line.end {
        JagOpEnd::Running => format!("{row} · {}", t!("debug-jag-video-line-running")),
        JagOpEnd::Finished => row,
        JagOpEnd::CutOff => format!("{row} · {}", t!("debug-jag-video-line-cut-off")),
    }
}

fn describe_pick(line: &JagOpLine, word: usize) -> String {
    match line.object_at(word) {
        Some((index, object)) => t!(
            "debug-jag-video-pick-object",
            vc = line.vc.to_string(),
            word = word.to_string(),
            index = index.to_string(),
            kind = object.kind_name(),
            address = format!("{:06X}", object.address)
        ),
        None if line.owners.get(word).is_some_and(|&owner| owner != 0) => t!(
            "debug-jag-video-pick-past",
            vc = line.vc.to_string(),
            word = word.to_string()
        ),
        None => t!(
            "debug-jag-video-pick-none",
            vc = line.vc.to_string(),
            word = word.to_string()
        ),
    }
}

/// The cells after the index column.
fn row(object: &JagOpObject) -> [String; 11] {
    let dash = || "—".to_owned();
    let bitmap = object.is_bitmap();
    let depth = object
        .bits_per_pixel()
        .map_or_else(dash, |bits| format!("{bits} bpp"));
    let scale = object.scaling().map_or_else(dash, |[h, v, remainder]| {
        format!("H {h:02X} V {v:02X} R {remainder:02X}")
    });
    let flags = object.flags().map_or_else(dash, |flags| {
        let set: Vec<_> = ["REFLECT", "RMW", "TRANS", "RELEASE"]
            .into_iter()
            .zip(flags)
            .filter_map(|(name, on)| on.then_some(name))
            .collect();
        if set.is_empty() {
            dash()
        } else {
            set.join(" ")
        }
    });
    let branch = object.branch().map_or_else(dash, |branch| {
        let condition = match branch.condition {
            0 => "VC=Y".to_owned(),
            1 => "VC<Y".to_owned(),
            2 => "VC>Y".to_owned(),
            3 => "OBF".to_owned(),
            4 => t!("debug-jag-video-second-half"),
            _ => t!("debug-jag-video-never"),
        };
        let target = format!("{:06X}", branch.target);
        if branch.taken {
            t!(
                "debug-jag-video-taken",
                condition = condition,
                target = target
            )
        } else {
            t!(
                "debug-jag-video-not-taken",
                condition = condition,
                target = target
            )
        }
    });
    [
        format!("${:06X}", object.address),
        object.kind_name().to_owned(),
        object.x().map_or_else(dash, |x| x.to_string()),
        if bitmap || object.kind() == 3 {
            object.ypos().to_string()
        } else {
            dash()
        },
        if bitmap {
            object.height().to_string()
        } else {
            dash()
        },
        depth,
        scale,
        flags,
        object.words.to_string(),
        object.ticks.to_string(),
        branch,
    ]
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn line(vc: u16) -> JagOpLine {
        let mut owners = vec![0; 720];
        owners[4] = 2;
        JagOpLine {
            vc,
            objects: vec![JagOpObject::default(); 2],
            words: vec![0; 720],
            owners,
            rgb: vec![[9, 8, 7]; 720],
            ..JagOpLine::default()
        }
    }

    #[test]
    fn a_click_selects_the_line_and_the_drawing_object() {
        let view = JagVideoView {
            lines: vec![Arc::new(line(40)), Arc::new(line(42))],
            ..JagVideoView::default()
        };
        let mut viewer = Viewer::default();
        viewer.pick(&view, 1, 4);
        assert_eq!(viewer.selected(), Some((42, 1)));
        // An untouched word keeps the object and says nothing drew it.
        viewer.pick(&view, 0, 5);
        assert_eq!(viewer.selected(), Some((40, 1)));
        assert_eq!(
            describe_pick(&view.lines[0], 5),
            "VC 40 word 5: no object stored it"
        );
        let image = picture(&view);
        assert_eq!(image.size, [360, 2]);
        assert_eq!(image.pixels[4], color([9, 8, 7]));
        assert_eq!(image.pixels[5], checker(5, 0));
    }

    #[test]
    fn a_branch_row_reports_whether_it_was_taken() {
        // Type 3, condition VC<Y, YPOS 100, LINK to $002000.
        let header = 3 | 100 << 3 | 1 << 14 | (0x2000 >> 3) << 24;
        let mut object = JagOpObject {
            address: 0x1000,
            header,
            next: Some(0x2000),
            taken: true,
            ..JagOpObject::default()
        };
        assert_eq!(row(&object)[10], "VC<Y → $002000 taken");
        // A branch to the next phrase still reads as not taken.
        object.taken = false;
        assert_eq!(row(&object)[10], "VC<Y → $002000 not taken");
    }
}
