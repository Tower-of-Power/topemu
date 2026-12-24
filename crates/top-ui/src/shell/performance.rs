// SPDX-License-Identifier: MPL-2.0
use egui::{Color32, Layout, RichText, Sense, Stroke, Ui, pos2, vec2};
use top_i18n::t;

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
    /// A Jaguar's bus by master in the last counted field, one every few
    /// seconds; empty until the first one.
    pub jaguar: Option<Vec<JagMaster>>,
}

/// One Jaguar bus master over a field.
pub struct JagMaster {
    /// The chip's name, never translated.
    pub name: &'static str,
    /// Share of the field it held the bus, 0 to 1.
    pub held: f32,
    /// Share of the field it spent waiting for the bus.
    pub waiting: f32,
    pub transfers: u64,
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
    #[allow(clippy::too_many_lines)] // Single scrollable performance panel layout.
    pub fn show(&self, ui: &mut Ui) -> bool {
        let mut toggle = false;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(6.);
            ui.heading(t!("shell-performance-title"));
            toggle = self.record_controls(ui);
            ui.horizontal(|ui| {
                ui.strong(t!(
                    "shell-performance-speed",
                    percent = format!("{:.0}", self.speed * 100.)
                ));
                ui.separator();
                ui.label(t!(
                    "shell-performance-budget",
                    ms = format!("{:.2}", self.budget_ms)
                ));
            });
            ui.add_space(5.);
            self.graph(ui);
            ui.label(t!(
                "shell-performance-audio",
                queued = self.audio.0.to_string(),
                capacity = self.audio.1.to_string(),
                underruns = self.audio.2.to_string()
            ));
            if let Some(n) = self.host_instructions {
                ui.weak(t!(
                    "shell-performance-host-instructions",
                    thousands = (n / 1000).to_string()
                ));
            } else {
                ui.weak(t!("shell-performance-wall-time"));
            }
            ui.separator();
            if let Some(mld) = &self.mld {
                // A system's name, never translated (plan r3 §4.1).
                ui.strong("Mega LD");
                ui.label(presenter_reading(
                    &t!("shell-performance-mld-core"),
                    mld.core_ms,
                ));
                ui.label(presenter_reading(
                    &t!("shell-performance-mld-compositor"),
                    mld.compositor_p95_ms,
                ));
                ui.label(t!(
                    "shell-performance-mld-decode-misses",
                    count = mld.decode_misses.to_string()
                ));
                ui.label(t!(
                    "shell-performance-mld-prefetch-hits",
                    count = mld.prefetch_hits.to_string()
                ));
                ui.separator();
                self.presenter(ui);
                return;
            }
            if let Some(masters) = &self.jaguar {
                jaguar_bus(ui, masters);
                ui.separator();
            }
            ui.strong(t!("shell-performance-components"));
            if self.fields == 0 {
                ui.weak(t!("shell-performance-waiting"));
                return;
            }
            ui.weak(t!(
                "shell-performance-mean",
                fields = self.fields.to_string()
            ));
            ui.weak(t!("shell-performance-percent-note"));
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
                        ui.monospace(t!(
                            "shell-performance-row",
                            ms = format!("{:.2}", row.ms),
                            percent = format!("{:>3.0}", pct * 100.)
                        ));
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
            egui::CollapsingHeader::new(t!("shell-performance-work"))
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
        ui.strong(t!("shell-performance-presenter"));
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
                        t!("shell-performance-stop-recording")
                    } else {
                        t!("shell-performance-record")
                    })
                    .selected(recording),
                )
                .clicked();
            if let Some(seconds) = self.recording_seconds {
                ui.colored_label(Color32::RED, super::recording_progress(seconds));
            }
        });
        toggle
    }
    fn graph(&self, ui: &mut Ui) {
        let latest = self.frame_ms.last().copied().unwrap_or_default();
        ui.weak(t!(
            "shell-performance-frame-interval",
            ms = format!("{latest:.1}")
        ));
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

fn jaguar_bus(ui: &mut Ui, masters: &[JagMaster]) {
    ui.strong(t!("shell-performance-jag-bus"));
    if masters.is_empty() {
        ui.weak(t!("shell-performance-waiting"));
        return;
    }
    ui.weak(t!("shell-performance-jag-note"));
    let busiest = masters.iter().max_by(|a, b| a.held.total_cmp(&b.held));
    for master in masters {
        let leading = master.held > 0. && busiest.is_some_and(|row| row.name == master.name);
        ui.horizontal(|ui| {
            let name = RichText::new(master.name);
            ui.label(if leading {
                name.strong().color(Color32::from_rgb(254, 199, 112))
            } else {
                name
            });
            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                ui.monospace(format!("{:>3.0}%", master.held * 100.));
            });
        });
        let (track, _) = ui.allocate_exact_size(vec2(ui.available_width(), 3.), Sense::hover());
        ui.painter()
            .rect_filled(track, 1., ui.visuals().extreme_bg_color);
        let mut fill = track;
        fill.set_width(track.width() * master.held.clamp(0., 1.));
        ui.painter().rect_filled(
            fill,
            1.,
            if leading {
                Color32::from_rgb(218, 160, 79)
            } else {
                Color32::from_rgb(81, 149, 164)
            },
        );
        ui.weak(t!(
            "shell-performance-jag-wait",
            percent = format!("{:.0}", master.waiting * 100.),
            transfers = master.transfers.to_string()
        ));
    }
}

fn presenter_reading(name: &str, ms: Option<f32>) -> String {
    ms.map_or_else(
        || t!("shell-performance-reading-na", name = name),
        |ms| {
            t!(
                "shell-performance-reading",
                name = name,
                ms = format!("{ms:.2}")
            )
        },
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

    #[test]
    fn a_machine_with_nothing_to_measure_shows_no_false_number() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let panel = super::PanelData {
            fields: 1,
            ..Default::default()
        };
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            panel.show(ui);
        });
        output.textures_delta.clear();
        let tree = output.platform_output.accesskit_update.unwrap();
        let texts: Vec<_> = tree
            .nodes
            .iter()
            .flat_map(|(_, node)| [node.label(), node.value()])
            .flatten()
            .collect();
        assert!(!texts.is_empty());
        for text in texts {
            assert!(!text.contains("NaN") && !text.contains("inf"), "{text}");
        }
    }
}
