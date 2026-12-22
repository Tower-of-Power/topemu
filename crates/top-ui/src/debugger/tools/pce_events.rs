// SPDX-License-Identifier: MPL-2.0
//! PC Engine line × dot event viewer (#603).

use std::{collections::BTreeMap, ops::Range};

use egui::{Color32, ComboBox, RichText, ScrollArea, TextStyle, Ui};
use top_host_api::{
    PCE_EVENT_LINE_CLOCKS, PceEvent, PceEventChip, PceEventField, PceEventKind, PceEventsView,
    WorkspaceCommand as Action,
};
use top_i18n::t;

use crate::line_map::{LineMap, Mark};

const GROUPS: usize = 7;
const COLORS: [Color32; GROUPS] = [
    Color32::from_rgb(125, 202, 255),
    Color32::from_rgb(104, 221, 214),
    Color32::from_rgb(195, 164, 248),
    Color32::from_rgb(255, 158, 158),
    Color32::from_rgb(254, 210, 111),
    Color32::from_rgb(144, 230, 163),
    Color32::from_rgb(255, 171, 224),
];
/// Height of the plot, in points: about one point per line.
const HEIGHT: f32 = 300.;

#[derive(Default)]
pub(super) struct Events {
    epoch: Option<u64>,
    field: Option<u64>,
    selected: Option<(u64, usize)>,
    hidden: [bool; GROUPS],
    jump: Option<u32>,
}

impl Events {
    /// The instruction address the listing button asked for.
    pub(super) fn take_jump(&mut self) -> Option<u32> {
        self.jump.take()
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        on: bool,
        view: Option<&PceEventsView>,
    ) -> Option<Action> {
        let command = capture_controls(ui, on);
        if !on {
            ui.weak(t!("shell-debugger-pce-events-hint"));
        } else if let Some(view) = view {
            self.contents(ui, view);
        } else {
            ui.weak(t!("shell-debugger-pce-events-reading"));
        }
        command
    }

    fn contents(&mut self, ui: &mut Ui, view: &PceEventsView) {
        if self.epoch != Some(view.epoch) {
            self.epoch = Some(view.epoch);
            self.field = None;
            self.selected = None;
        }
        let chosen = |index: Option<u64>| {
            index.and_then(|index| view.fields.iter().find(|field| field.index == index))
        };
        if chosen(self.field).is_none() {
            self.field = None;
        }
        // Follow the newest complete field, then whatever is open.
        let latest = view
            .fields
            .iter()
            .rev()
            .find(|field| field.complete)
            .or_else(|| view.fields.last());
        let Some(latest) = latest else {
            ui.weak(t!("shell-debugger-pce-events-empty"));
            return;
        };
        let follow = t!("shell-debugger-pce-events-latest");
        ComboBox::new(
            "pce-event-field",
            t!("shell-debugger-pce-events-field-picker"),
        )
        .selected_text(chosen(self.field).map_or_else(|| follow.clone(), field_label))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut self.field, None, follow);
            for field in view.fields.iter().rev() {
                ui.selectable_value(&mut self.field, Some(field.index), field_label(field));
            }
        });
        let field = chosen(self.field).unwrap_or(latest);
        ui.weak(field_label(field));
        if field.lost != 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                t!("shell-debugger-pce-events-lost", count = field.lost),
            );
        }
        self.filters(ui);
        let rows: Vec<_> = (0..field.events.len())
            .filter(|&i| !self.hidden[category(field.events[i].kind)])
            .collect();
        if self
            .selected
            .is_some_and(|(index, i)| index != field.index || !rows.contains(&i))
        {
            self.selected = None;
        }
        self.map(ui, field, &rows, view.supergrafx);
        self.list(ui, field, &rows, view.supergrafx);
        if let Some(event) = self.selected.and_then(|(_, i)| field.events.get(i)) {
            ui.monospace(summary(event, view.supergrafx));
            if let Some(pc) = event.pc {
                let address = format!("${pc:04X}");
                ui.label(t!("shell-debugger-pce-events-during", address = address));
                if ui.button(t!("shell-debugger-pce-events-listing")).clicked() {
                    self.jump = Some(u32::from(pc));
                }
            }
        }
    }

    fn filters(&mut self, ui: &mut Ui) {
        let labels = [
            t!("shell-debugger-pce-events-vdc"),
            t!("shell-debugger-pce-events-vce"),
            t!("shell-debugger-pce-events-psg"),
            t!("shell-debugger-pce-events-irq"),
            t!("shell-debugger-pce-events-dma"),
            t!("shell-debugger-pce-events-cd"),
            t!("shell-debugger-pce-events-adpcm"),
        ];
        ui.horizontal_wrapped(|ui| {
            for ((label, color), hidden) in labels.into_iter().zip(COLORS).zip(&mut self.hidden) {
                let mut visible = !*hidden;
                ui.checkbox(&mut visible, RichText::new(label).color(color));
                *hidden = !visible;
            }
        });
    }

    fn map(&mut self, ui: &mut Ui, field: &PceEventField, rows: &[usize], supergrafx: bool) {
        // One mark per position, so a burst costs one point.
        let mut positions = BTreeMap::new();
        for &i in rows {
            let event = &field.events[i];
            let index = positions.entry((event.line, event.h)).or_insert(i);
            if self.selected == Some((field.index, i)) {
                *index = i;
            }
        }
        let indices: Vec<_> = positions.into_values().collect();
        let marks: Vec<_> = indices
            .iter()
            .map(|&i| {
                let event = &field.events[i];
                Mark {
                    line: u64::from(event.line),
                    x: u64::from(event.h),
                    color: COLORS[category(event.kind)],
                    selected: self.selected == Some((field.index, i)),
                }
            })
            .collect();
        let last = u64::from(rows.last().map_or(0, |&i| field.events[i].line)).max(262);
        let shown = LineMap {
            name: &t!("shell-debugger-pce-events-map"),
            first: 0,
            last,
            width: u64::from(PCE_EVENT_LINE_CLOCKS),
            marks: &marks,
            line_labels: [Some((0, "0".into())), Some((last, last.to_string()))],
            footer: t!("shell-debugger-pce-events-axes"),
        }
        .show_with_height(ui, HEIGHT);
        if let Some(hit) = shown.hit {
            let index = indices[hit];
            shown
                .response
                .on_hover_text(summary(&field.events[index], supergrafx));
            if shown.clicked {
                self.selected = Some((field.index, index));
            }
        }
    }

    fn list(&mut self, ui: &mut Ui, field: &PceEventField, rows: &[usize], supergrafx: bool) {
        ui.weak(t!(
            "shell-debugger-pce-events-count",
            count = u32::try_from(rows.len()).unwrap_or_default()
        ));
        let height = ui
            .text_style_height(&TextStyle::Monospace)
            .max(ui.spacing().interact_size.y);
        let selected = self.selected;
        ScrollArea::vertical()
            .id_salt(("pce-event-list", self.epoch, field.index))
            .max_height(240.)
            .show_rows(ui, height, rows.len(), |ui, range: Range<usize>| {
                for &i in &rows[range] {
                    let text = RichText::new(summary(&field.events[i], supergrafx)).monospace();
                    if ui
                        .selectable_label(selected == Some((field.index, i)), text)
                        .clicked()
                    {
                        self.selected = Some((field.index, i));
                    }
                }
            });
    }
}

fn capture_controls(ui: &mut Ui, on: bool) -> Option<Action> {
    ui.horizontal_wrapped(|ui| {
        let toggle = if on {
            t!("shell-debugger-pce-events-stop")
        } else {
            t!("shell-debugger-pce-events-start")
        };
        if ui.button(toggle).clicked() {
            return Some(Action::PceEvents(!on));
        }
        if on && ui.button(t!("shell-debugger-pce-events-clear")).clicked() {
            return Some(Action::ClearPceEvents);
        }
        None
    })
    .inner
}

const fn category(kind: PceEventKind) -> usize {
    match kind {
        PceEventKind::Write {
            chip: PceEventChip::Vdc,
            ..
        } => 0,
        PceEventKind::Write {
            chip: PceEventChip::Vce,
            ..
        } => 1,
        PceEventKind::Write {
            chip: PceEventChip::Psg,
            ..
        } => 2,
        PceEventKind::VdcStatus { .. }
        | PceEventKind::IrqLine { .. }
        | PceEventKind::TimerIrq { .. }
        | PceEventKind::Handler { .. } => 3,
        PceEventKind::VideoDma { .. } | PceEventKind::AdpcmWrite { .. } => 4,
        PceEventKind::CdSector { .. } => 5,
        PceEventKind::AdpcmNibble { .. } => 6,
    }
}

fn field_label(field: &PceEventField) -> String {
    let label = t!("shell-debugger-pce-events-field", field = field.index);
    if field.complete {
        label
    } else {
        format!("{label} · {}", t!("shell-debugger-pce-events-partial"))
    }
}

/// The chip a video port offset reaches. The `SuperGrafx` decodes two VDCs
/// and the VPC in the page.
const fn video_port(port: u8, supergrafx: bool) -> (&'static str, u8) {
    if !supergrafx {
        return ("VDC", port & 3);
    }
    match port & 0x18 {
        0x00 => ("VDC 1", port & 3),
        0x08 => ("VPC", port & 7),
        0x10 => ("VDC 2", port & 3),
        // No chip decodes offsets 24 to 31.
        _ => ("N/C", port),
    }
}

const fn vdc_name(chip: Option<u8>) -> &'static str {
    match chip {
        Some(1) => "VDC 2",
        _ => "VDC",
    }
}

fn write_summary(chip: PceEventChip, port: u8, st: bool, value: u8, supergrafx: bool) -> String {
    let (name, port) = match chip {
        PceEventChip::Vdc if st => ("VDC ST", port),
        PceEventChip::Vdc => video_port(port, supergrafx),
        PceEventChip::Vce => ("VCE", port),
        PceEventChip::Psg => ("PSG", port),
    };
    format!("{name} ${port:X} ← ${value:02X}")
}

fn summary(event: &PceEvent, supergrafx: bool) -> String {
    let what = match event.kind {
        PceEventKind::Write {
            chip,
            port,
            st,
            value,
        } => write_summary(chip, port, st, value, supergrafx),
        PceEventKind::VdcStatus { chip, status } => {
            let chip = vdc_name(Some(chip));
            let bits = format!("${status:02X}");
            t!("shell-debugger-pce-events-status", chip = chip, bits = bits)
        }
        PceEventKind::IrqLine { mask, asserted } => {
            let line = match mask {
                1 => "IRQ2",
                2 => "IRQ1",
                _ => "NMI",
            };
            if asserted {
                t!("shell-debugger-pce-events-asserted", line = line)
            } else {
                t!("shell-debugger-pce-events-released", line = line)
            }
        }
        PceEventKind::TimerIrq { asserted: true } => t!("shell-debugger-pce-events-timer-set"),
        PceEventKind::TimerIrq { asserted: false } => t!("shell-debugger-pce-events-timer-clear"),
        PceEventKind::Handler { vector, target } => {
            let vector = format!("${vector:04X}");
            let target = format!("${target:04X}");
            t!(
                "shell-debugger-pce-events-handler",
                vector = vector,
                target = target
            )
        }
        PceEventKind::VideoDma {
            chip,
            satb,
            address,
            word,
        } => {
            let kind = if satb { "SATB" } else { "VRAM" };
            format!("{} {kind} DMA ${address:04X} ← ${word:04X}", vdc_name(chip))
        }
        PceEventKind::AdpcmWrite { address, data } => {
            format!("ADPCM RAM ${address:04X} ← ${data:02X}")
        }
        PceEventKind::CdSector { lba, audio: false } => {
            t!("shell-debugger-pce-events-data-sector", lba = lba)
        }
        PceEventKind::CdSector { lba, audio: true } => {
            t!("shell-debugger-pce-events-audio-sector", lba = lba)
        }
        PceEventKind::AdpcmNibble { address, nibble } => {
            let value = format!("${nibble:X}");
            let address = format!("${address:04X}");
            t!(
                "shell-debugger-pce-events-nibble",
                value = value,
                address = address
            )
        }
    };
    format!("{:>3} × {:>4}  ·  {what}", event.line, event.h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_ports_name_the_supergrafx_chips() {
        assert_eq!(video_port(0x12, true), ("VDC 2", 2));
        assert_eq!(video_port(0x0e, true), ("VPC", 6));
        assert_eq!(video_port(0x18, true), ("N/C", 0x18));
        assert_eq!(video_port(0x12, false), ("VDC", 2));
    }

    #[test]
    fn a_row_states_line_clock_and_port() {
        let event = PceEvent {
            line: 12,
            h: 340,
            pc: None,
            kind: PceEventKind::Write {
                chip: PceEventChip::Vce,
                port: 2,
                st: false,
                value: 0x1f,
            },
        };
        assert_eq!(summary(&event, false), " 12 ×  340  ·  VCE $2 ← $1F");
    }
}
