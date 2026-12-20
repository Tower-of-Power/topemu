// SPDX-License-Identifier: MPL-2.0
use egui::{Color32, Layout, RichText, Sense, Stroke, Ui, pos2, vec2};

pub(super) fn dock(ui: &mut Ui, draw: &mut dyn FnMut(&mut Ui)) {
    egui::Panel::right("performance panel")
        .default_size(314.)
        .min_size(270.)
        .resizable(true)
        .show(ui, draw);
}

#[derive(Default)]
pub struct PanelData {
    pub rows: Vec<Row>,
    pub presenter_rows: Vec<(&'static str, Option<f32>)>,
    pub recording_seconds: Option<f64>,
    pub can_record: bool,
    pub frame_ms: Vec<f32>,
    pub budget_ms: f32,
    pub measured_ms: f32,
    pub speed: f64,
    pub audio: (usize, usize, u64),
    pub fields: usize,
    pub host_instructions: Option<u64>,
    pub mld: Option<MegaLd>,
}
pub struct MegaLd {
    pub core_ms: Option<f32>,
    pub compositor_p95_ms: Option<f32>,
    pub decode_misses: u64,
    pub prefetch_hits: u64,
}

pub struct Row {
    pub name: &'static str,
    pub ms: f32,
    pub work: u64,
    pub unit: &'static str,
    pub idle: bool,
}

impl PanelData {
    pub fn show(&self, ui: &mut Ui) -> bool {
        let mut toggle = false;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(6.);
            ui.heading("Performance");
            toggle = self.record_controls(ui);
            ui.horizontal(|ui| {
                ui.strong(format!("{:.0}% speed", self.speed * 100.));
                ui.separator();
                ui.label(format!("{:.2} ms budget", self.budget_ms));
            });
            ui.add_space(5.);
            self.graph(ui);
            ui.label(format!(
                "Audio   {} / {} samples · {} underruns",
                self.audio.0, self.audio.1, self.audio.2
            ));
            if let Some(n) = self.host_instructions {
                ui.weak(format!("Linux PMU · {}k instr / plain field", n / 1000));
            } else {
                ui.weak("Host wall time");
            }
            ui.separator();
            if let Some(mld) = &self.mld {
                ui.strong("Mega LD");
                ui.label(presenter_reading("Core / field", mld.core_ms));
                ui.label(presenter_reading("Compositor p95", mld.compositor_p95_ms));
                ui.label(format!("Decode misses   {}", mld.decode_misses));
                ui.label(format!("Prefetch hits   {}", mld.prefetch_hits));
                ui.separator();
                self.presenter(ui);
                return;
            }
            ui.strong("Frame budget by component");
            if self.fields == 0 {
                ui.weak("Waiting for a field…");
                return;
            }
            ui.weak(format!(
                "Mean of {} sampled fields · core thread",
                self.fields
            ));
            ui.weak("Percent of measured field + core wait");
            let top = self
                .rows
                .iter()
                .filter(|r| !r.idle)
                .max_by(|a, b| a.ms.total_cmp(&b.ms));
            for row in &self.rows {
                let pct = row.ms / self.measured_ms.max(0.001);
                let leading = top.is_some_and(|r| r.name == row.name);
                ui.horizontal(|ui| {
                    let name = RichText::new(row.name);
                    ui.label(if leading {
                        name.strong().color(Color32::from_rgb(254, 199, 112))
                    } else {
                        name
                    });
                    ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.monospace(format!("{:.2} ms  {:>3.0}%", row.ms, pct * 100.));
                    });
                });
                let (track, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 3.), Sense::hover());
                ui.painter()
                    .rect_filled(track, 1., ui.visuals().extreme_bg_color);
                let mut fill = track;
                fill.set_width(track.width() * pct.clamp(0., 1.));
                ui.painter().rect_filled(
                    fill,
                    1.,
                    if leading {
                        Color32::from_rgb(218, 160, 79)
                    } else {
                        Color32::from_rgb(81, 149, 164)
                    },
                );
            }
            ui.separator();
            self.presenter(ui);
            ui.separator();
            egui::CollapsingHeader::new("Work per sampled field")
                .id_salt("work per sampled field")
                .default_open(true)
                .show(ui, |ui| {
                    for row in self
                        .rows
                        .iter()
                        .filter(|r| !r.unit.is_empty() && r.work != 0)
                    {
                        ui.horizontal(|ui| {
                            ui.label(row.name);
                            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.monospace(format!("{} {}", row.work, row.unit));
                            });
                        });
                    }
                });
        });
        toggle
    }
    fn presenter(&self, ui: &mut Ui) {
        ui.strong("Presenter thread (overlaps core wait)");
        for (name, ms) in &self.presenter_rows {
            ui.label(presenter_reading(name, *ms));
        }
    }

    fn record_controls(&self, ui: &mut Ui) -> bool {
        let mut toggle = false;
        ui.horizontal(|ui| {
            let recording = self.recording_seconds.is_some();
            toggle = ui
                .add_enabled(
                    self.can_record,
                    egui::Button::new(if recording {
                        "Stop recording"
                    } else {
                        "Record"
                    })
                    .selected(recording),
                )
                .clicked();
            if let Some(seconds) = self.recording_seconds {
                ui.colored_label(Color32::RED, format!("● {seconds:.0} s / 120 s"));
            }
        });
        toggle
    }
    fn graph(&self, ui: &mut Ui) {
        let latest = self.frame_ms.last().copied().unwrap_or_default();
        ui.weak(format!("Frame interval   {latest:.1} ms"));
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 37.), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 3., ui.visuals().extreme_bg_color);
        let max = self
            .frame_ms
            .iter()
            .copied()
            .fold(self.budget_ms * 1.4, f32::max)
            .max(1.);
        let y = |ms| rect.bottom() - rect.height() * ms / max;
        painter.hline(
            rect.x_range(),
            y(self.budget_ms),
            Stroke::new(1., Color32::DARK_GRAY),
        );
        let mut last = None;
        for (i, ms) in (0_u16..).zip(&self.frame_ms) {
            let p = pos2(rect.left() + rect.width() * f32::from(i) / 59., y(*ms));
            if let Some(a) = last {
                painter.line_segment([a, p], Stroke::new(1.5, Color32::from_rgb(123, 202, 210)));
            }
            last = Some(p);
        }
    }
}

fn presenter_reading(name: &str, ms: Option<f32>) -> String {
    ms.map_or_else(
        || format!("{name}   n/a"),
        |ms| format!("{name}   {ms:.2} ms"),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn unavailable_presenter_reading_is_not_zero() {
        assert_eq!(super::presenter_reading("Drawable", None), "Drawable   n/a");
        assert_eq!(
            super::presenter_reading("Drawable", Some(0.)),
            "Drawable   0.00 ms"
        );
    }
}
