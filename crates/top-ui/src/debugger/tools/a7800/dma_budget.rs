// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 frame cycle budget and retained register event grid.

use egui::{Color32, Rect, RichText, ScrollArea, Sense, Ui, pos2, vec2};
use top_host_api::{
    A7800_LINE_TICKS, A7800CpuWait, A7800DmaCapture, A7800DmaCutoff, A7800DmaEvent,
    A7800DmaEventKind as Kind, A7800RegisterDevice as Device,
};
use top_i18n::t;

use super::super::lynx_events::SelectedSource;
use crate::{debugger::hardware::RecordList, design::DARK};

const GRID_WIDTH: f32 = 600.;
const ROW_HEIGHT: f32 = 5.;
fn line_ticks() -> f32 {
    f32::from(u16::try_from(A7800_LINE_TICKS).unwrap_or_default())
}
const CPU: Color32 = Color32::from_rgb(55, 119, 190);
const HALT: Color32 = Color32::from_rgb(224, 155, 67);
const WSYNC: Color32 = Color32::from_rgb(145, 105, 174);
const OVERRUN: Color32 = Color32::from_rgb(222, 90, 90);
const DEVICES: [Device; 5] = [
    Device::Maria,
    Device::Tia,
    Device::Riot,
    Device::Pokey,
    Device::Bank,
];

pub(in crate::debugger::tools) struct DmaBudget {
    budget: bool,
    devices: [bool; 5],
    timing: bool,
    zone: Option<u16>,
    frame: Option<(u64, u64)>,
    grid_pick: Option<(u16, u16)>,
    budget_line: u16,
    list: RecordList,
    pub(in crate::debugger::tools) selected_pc: Option<u16>,
    pub(in crate::debugger::tools) jump: Option<u32>,
}

impl Default for DmaBudget {
    fn default() -> Self {
        Self {
            budget: true,
            devices: [true; 5],
            timing: true,
            zone: None,
            frame: None,
            grid_pick: None,
            budget_line: 0,
            list: RecordList::default(),
            selected_pc: None,
            jump: None,
        }
    }
}

impl DmaBudget {
    // The DLL browser can pass the same DLL entry address as the manual filter.
    pub(in crate::debugger::tools) fn select_zone(&mut self, zone: Option<u16>) {
        self.zone = zone;
        self.grid_pick = None;
    }

    pub(in crate::debugger::tools) fn show(
        &mut self,
        ui: &mut Ui,
        view: &A7800DmaCapture,
        source: Option<&SelectedSource>,
    ) {
        let frame = (view.frame_start, view.since);
        if self.frame.replace(frame) != Some(frame) {
            self.grid_pick = None;
        }
        self.selected_pc = None;
        if view.events.is_empty() {
            ui.label(t!("debug-a7800-dma-wait"));
            return;
        }
        if view.since != view.frame_start
            || view.cut.saturating_sub(view.frame_start)
                < u64::from(view.line_count) * A7800_LINE_TICKS
            || view.dropped != 0
        {
            ui.weak(t!(
                "debug-a7800-dma-partial",
                lost = view.dropped.to_string()
            ));
        }
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.budget, true, t!("debug-a5200-budget"));
            ui.selectable_value(&mut self.budget, false, t!("debug-a7800-dma-grid"));
        });
        if self.budget {
            self.budget(ui, view);
        } else {
            self.events(ui, view, source);
        }
    }

    fn budget(&mut self, ui: &mut Ui, view: &A7800DmaCapture) {
        let rows = view.budgets();
        ui.horizontal_wrapped(|ui| {
            for (color, label) in [
                (CPU, "debug-a5200-cpu"),
                (HALT, "debug-a7800-dma-halt"),
                (WSYNC, "debug-a5200-wsync"),
                (OVERRUN, "debug-a7800-dma-overrun"),
            ] {
                ui.colored_label(color, format!("■ {}", t!(label)));
            }
        });
        let (response, painter) = ui.allocate_painter(vec2(GRID_WIDTH, 96.), Sense::click());
        let rect = response.rect;
        painter.rect_filled(rect, 0, DARK.sunken);
        let width = rect.width() / f32::from(view.line_count.max(1));
        for (line, row) in (0..view.line_count).zip(&rows) {
            let x = rect.left() + f32::from(line) * width;
            let mut bottom = rect.bottom();
            for (ticks, color) in [
                (row.cpu_ticks, CPU),
                (row.halt_ticks, HALT),
                (row.wsync_ticks, WSYNC),
            ] {
                let height = rect.height() * f32::from(ticks) / line_ticks();
                painter.rect_filled(
                    Rect::from_min_max(pos2(x, bottom - height), pos2(x + width, bottom)),
                    0,
                    color,
                );
                bottom -= height;
            }
            if matches!(
                row.cutoff,
                Some(A7800DmaCutoff::Header | A7800DmaCutoff::Graphics)
            ) {
                painter.rect_filled(
                    Rect::from_min_size(pos2(x, rect.top()), vec2(width, 5.)),
                    0,
                    OVERRUN,
                );
            }
            if line == self.budget_line {
                painter.vline(x, rect.y_range(), egui::Stroke::new(1., DARK.focus));
            }
        }
        if let Some(pos) = response
            .interact_pointer_pos()
            .filter(|_| response.clicked())
        {
            self.budget_line = (0..view.line_count)
                .find(|&line| pos.x < rect.left() + f32::from(line + 1) * width)
                .unwrap_or_else(|| view.line_count.saturating_sub(1));
        }
        self.budget_line = self.budget_line.min(view.line_count.saturating_sub(1));
        ui.add(
            egui::Slider::new(&mut self.budget_line, 0..=view.line_count.saturating_sub(1))
                .text(t!("debug-a7800-dma-line")),
        );
        if let Some(row) = rows.get(usize::from(self.budget_line)) {
            ui.monospace(t!(
                "debug-a7800-dma-line-budget",
                dma = row.charged_dots,
                cpu = row.cpu_slots,
                slow = row.slow_slots,
                seen = row.observed_ticks
            ));
            if let Some(cutoff) = row.cutoff.filter(|&cutoff| cutoff != A7800DmaCutoff::None) {
                ui.colored_label(OVERRUN, t!(cutoff_label(cutoff)));
            }
            if let Some(zone) = row.zone
                && ui
                    .button(t!("debug-a7800-dma-zone", address = format!("${zone:04X}")))
                    .clicked()
            {
                self.select_zone(Some(zone));
                self.budget = false;
            }
        }
    }

    fn events(&mut self, ui: &mut Ui, view: &A7800DmaCapture, source: Option<&SelectedSource>) {
        ui.horizontal_wrapped(|ui| {
            for (index, device) in DEVICES.into_iter().enumerate() {
                ui.checkbox(
                    &mut self.devices[index],
                    RichText::new(t!(device_label(device))).color(device_color(device)),
                );
            }
            ui.checkbox(&mut self.timing, t!("debug-a7800-dma-timing"));
            if let Some(zone) = self.zone
                && ui
                    .button(t!(
                        "debug-a7800-dma-clear-zone",
                        address = format!("${zone:04X}")
                    ))
                    .clicked()
            {
                self.select_zone(None);
            }
        });
        let devices = self.devices;
        let timing = self.timing;
        let zone = self.zone;
        let matches = |event: &A7800DmaEvent| {
            zone.is_none_or(|zone| event.zone == Some(zone))
                && device_of(event.kind).map_or(timing, |device| devices[device as usize])
        };

        self.grid(ui, view, matches);

        let pick = self.grid_pick;
        let records = view.events.iter().enumerate().filter(|(_, event)| {
            matches(event) && pick.is_none_or(|picked| view.position(event.edge) == Some(picked))
        });
        if let Some((line, tick)) = pick
            && ui
                .button(t!("debug-a7800-dma-show-all", line = line, tick = tick))
                .clicked()
        {
            self.grid_pick = None;
        }
        self.list.show(
            ui,
            "a7800 register events",
            (view.frame_start, view.since),
            records.map(|(index, event)| (index as u64, event)),
            |event| event_label(view, event),
            |ui, event| {
                self.selected_pc = event.pc;
                if let Some(pc) = event.pc {
                    ui.horizontal_wrapped(|ui| {
                        ui.monospace(format!("PC ${pc:04X}"));
                        if ui.button(t!("debug-a5200-listing")).clicked() {
                            self.jump = Some(u32::from(pc));
                        }
                    });
                    if let Some(src) = source.filter(|src| src.pc == pc) {
                        if let Some(insn) = &src.instruction {
                            ui.monospace(insn);
                        }
                        if let Some((file, line, text)) = &src.source_line {
                            ui.monospace(format!("{file}:{line}"));
                            if let Some(text) = text {
                                ui.monospace(text);
                            }
                        }
                    }
                }
            },
        );
    }
    fn grid(
        &mut self,
        ui: &mut Ui,
        view: &A7800DmaCapture,
        matches: impl Fn(&A7800DmaEvent) -> bool,
    ) {
        ui.weak(t!("debug-a7800-dma-grid-axis"));
        ScrollArea::both()
            .id_salt("a7800 register grid")
            .max_height(380.)
            .show(ui, |ui| {
                let (response, painter) = ui.allocate_painter(
                    vec2(GRID_WIDTH, f32::from(view.line_count) * ROW_HEIGHT),
                    Sense::click(),
                );
                let rect = response.rect;
                let clip = rect.intersect(painter.clip_rect());
                painter.rect_filled(rect, 0, DARK.sunken);
                let scale = GRID_WIDTH / line_ticks();
                for line in 0..view.line_count {
                    let y = rect.top() + f32::from(line) * ROW_HEIGHT;
                    if y + ROW_HEIGHT < clip.top() || y > clip.bottom() {
                        continue;
                    }
                    let line_start = view.frame_start + u64::from(line) * A7800_LINE_TICKS;
                    let start = view.events.partition_point(|event| event.edge < line_start);
                    let end = view.events.partition_point(|event| {
                        event.edge < line_start.saturating_add(A7800_LINE_TICKS)
                    });
                    for event in view.events[start..end]
                        .iter()
                        .filter(|event| matches(event))
                    {
                        let Some((_, tick)) = view.position(event.edge) else {
                            continue;
                        };
                        let x = rect.left() + f32::from(tick) * scale;
                        let mark = Rect::from_min_size(pos2(x, y), vec2(2., ROW_HEIGHT));
                        painter.rect_filled(
                            mark,
                            0,
                            device_of(event.kind).map_or(HALT, device_color),
                        );
                    }
                    if let Some((picked, tick)) = self.grid_pick
                        && picked == line
                    {
                        painter.circle_stroke(
                            pos2(rect.left() + f32::from(tick) * scale, y + ROW_HEIGHT / 2.),
                            4.,
                            egui::Stroke::new(1., DARK.focus),
                        );
                    }
                    if let Some(pos) = response
                        .interact_pointer_pos()
                        .filter(|_| response.clicked())
                        && (y..y + ROW_HEIGHT).contains(&pos.y)
                    {
                        self.grid_pick = view.events[start..end]
                            .iter()
                            .filter(|event| matches(event))
                            .filter_map(|event| view.position(event.edge))
                            .map(|(_, tick)| {
                                (tick, (rect.left() + f32::from(tick) * scale - pos.x).abs())
                            })
                            .filter(|&(_, distance)| distance <= 4.)
                            .min_by(|a, b| a.1.total_cmp(&b.1))
                            .map(|(tick, _)| (line, tick));
                    }
                }
            });
    }
}

fn device_of(kind: Kind) -> Option<Device> {
    match kind {
        Kind::Register { device, .. } => Some(device),
        Kind::DmaRead { device, .. } => device,
        _ => None,
    }
}

fn device_label(device: Device) -> &'static str {
    match device {
        Device::Maria => "debug-a7800-dma-maria",
        Device::Tia => "debug-a7800-dma-tia",
        Device::Riot => "debug-a7800-dma-riot",
        Device::Pokey => "debug-a7800-dma-pokey",
        Device::Bank => "debug-a7800-dma-bank",
    }
}

fn device_color(device: Device) -> Color32 {
    let [r, g, b] = match device {
        Device::Maria => [103, 197, 149],
        Device::Tia => [99, 183, 238],
        Device::Riot => [227, 139, 197],
        Device::Pokey => [242, 187, 93],
        Device::Bank => [245, 139, 99],
    };
    Color32::from_rgb(r, g, b)
}

fn cutoff_label(cutoff: A7800DmaCutoff) -> &'static str {
    match cutoff {
        A7800DmaCutoff::None => "debug-a7800-dma-terminator",
        A7800DmaCutoff::Header => "debug-a7800-dma-header-cutoff",
        A7800DmaCutoff::Graphics => "debug-a7800-dma-graphics-cutoff",
    }
}

fn event_label(view: &A7800DmaCapture, event: &A7800DmaEvent) -> String {
    let edge = |edge| {
        view.position(edge).map_or_else(
            || edge.to_string(),
            |(line, tick)| format!("{line:03} × {tick:04}"),
        )
    };
    let detail = match event.kind {
        Kind::Register {
            device,
            address,
            register,
            value,
            write,
        } => {
            let arrow = if write { "←" } else { "→" };
            format!(
                "{} ${address:04X} [${register:02X}] {arrow} ${value:02X}",
                t!(device_label(device))
            )
        }
        Kind::DmaRead {
            device,
            address,
            register,
            value,
            ordinal,
        } => {
            let decoded = device
                .zip(register)
                .map_or_else(String::new, |(device, register)| {
                    format!(" {} [${register:02X}]", t!(device_label(device)))
                });
            format!("DMA #{ordinal:03}{decoded} ${address:04X} → ${value:02X}")
        }
        Kind::Pass {
            request,
            charged_dots,
            release_due,
            cutoff,
        } => {
            t!(
                "debug-a7800-dma-pass",
                request = edge(request),
                dots = charged_dots,
                release = edge(release_due),
                cutoff = t!(cutoff_label(cutoff))
            )
        }
        Kind::Release => t!("debug-a7800-dma-release"),
        Kind::Dli => t!("debug-a7800-dma-dli"),
        Kind::CpuSlot {
            end,
            effect,
            slow,
            wait,
        } => {
            let label = match wait {
                Some(A7800CpuWait::Halt) => t!("debug-a7800-dma-halt"),
                Some(A7800CpuWait::Wsync) => t!("debug-a5200-wsync"),
                None if slow => t!("debug-a7800-dma-slow"),
                None => t!("debug-a5200-cpu"),
            };
            effect.map_or_else(
                || format!("{label} · → {}", edge(end)),
                |effect| format!("{label} · {} → {}", edge(effect), edge(end)),
            )
        }
    };
    format!("{}  {detail}", edge(event.edge))
}
