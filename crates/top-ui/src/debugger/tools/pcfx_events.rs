// SPDX-License-Identifier: MPL-2.0
//! Line × dot map and virtualized list of passive PC-FX events.

use std::{collections::BTreeMap, ops::Range};

use egui::{Color32, ComboBox, RichText, ScrollArea, TextStyle, Ui};
use top_host_api::{
    PcfxChip, PcfxDma, PcfxEvent, PcfxEventField, PcfxEventKind, PcfxEventsView, PcfxSector,
};
use top_i18n::t;

use crate::line_map::{LineMap, Mark};

use super::{Action, pcfx_video};

const AURORA_GROUP: usize = 7;
const GROUPS: usize = AURORA_GROUP + 1;

#[derive(Default)]
pub(super) struct Events {
    epoch: Option<u64>,
    field: Option<u64>,
    selected: Option<(u64, usize)>,
    hidden: [bool; GROUPS],
    jump: Option<u32>,
}

impl Events {
    pub(super) fn take_jump(&mut self) -> Option<u32> {
        self.jump.take()
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        on: bool,
        view: Option<&PcfxEventsView>,
    ) -> Option<Action> {
        let command = capture_controls(ui, on);
        if !on {
            ui.weak(t!("debug-fx-capture-hint"));
        } else if let Some(view) = view {
            self.contents(ui, view);
        } else {
            ui.weak(t!("debug-fx-reading"));
        }
        command
    }

    fn contents(&mut self, ui: &mut Ui, view: &PcfxEventsView) {
        if self.epoch != Some(view.epoch) {
            self.epoch = Some(view.epoch);
            self.field = None;
            self.selected = None;
        }
        if view.fields.is_empty() {
            ui.weak(t!("debug-fx-no-events"));
            return;
        }
        if self
            .field
            .is_some_and(|start| !view.fields.iter().any(|field| field.start == start))
        {
            self.field = None;
        }
        let latest = t!("debug-fx-latest");
        let text = self
            .field
            .and_then(|start| view.fields.iter().find(|field| field.start == start))
            .map_or_else(|| latest.clone(), field_label);
        ComboBox::new("pcfx-field", t!("debug-fx-field-picker"))
            .selected_text(text)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.field, None, latest);
                for field in view.fields.iter().rev() {
                    ui.selectable_value(&mut self.field, Some(field.start), field_label(field));
                }
            });
        let Some(field) = self
            .field
            .and_then(|start| view.fields.iter().find(|field| field.start == start))
            .or_else(|| view.fields.last())
        else {
            return;
        };
        ui.weak(field_label(field));
        if field.lost != 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                t!("debug-fx-dropped", count = field.lost),
            );
        }
        let groups = [
            t!("debug-fx-writes"),
            "IRQ".to_owned(),
            "DMA".to_owned(),
            t!("debug-fx-sectors"),
            t!("debug-fx-program"),
            t!("debug-fx-rainbow-blocks"),
            t!("debug-fx-reset"),
            "HuC6273".to_owned(),
        ];
        ui.horizontal_wrapped(|ui| {
            for (index, label) in groups.into_iter().enumerate() {
                if index == AURORA_GROUP && !view.aurora {
                    continue;
                }
                let mut visible = !self.hidden[index];
                ui.checkbox(&mut visible, RichText::new(label).color(COLORS[index]));
                self.hidden[index] = !visible;
            }
        });
        let rows: Vec<_> = (0..field.events.len())
            .filter(|&i| !self.hidden[category(field.events[i].kind)])
            .collect();
        if self
            .selected
            .is_some_and(|(start, i)| start != field.start || !rows.contains(&i))
        {
            self.selected = None;
        }
        self.map(ui, field, &rows, view.last_dot);
        self.list(ui, field, &rows);
        if let Some((_, i)) = self.selected {
            self.detail(ui, &field.events[i]);
        }
    }

    fn map(&mut self, ui: &mut Ui, field: &PcfxEventField, rows: &[usize], last_dot: u32) {
        let mut positions = BTreeMap::new();
        for &i in rows {
            let beam = field.events[i].beam;
            let index = positions.entry((beam.line, beam.dot)).or_insert(i);
            if self.selected == Some((field.start, i)) {
                *index = i;
            }
        }
        let indices: Vec<_> = positions.into_values().collect();
        let marks: Vec<_> = indices
            .iter()
            .map(|&i| {
                let event = field.events[i];
                Mark {
                    line: u64::from(event.beam.line),
                    x: u64::from(event.beam.dot),
                    color: COLORS[category(event.kind)],
                    selected: self.selected == Some((field.start, i)),
                }
            })
            .collect();
        let shown = LineMap {
            name: &t!("debug-fx-map"),
            first: 0,
            last: 262,
            width: u64::from(last_dot),
            marks: &marks,
            line_labels: [Some((0, "0".into())), Some((262, "262".into()))],
            footer: t!("debug-fx-axes"),
        }
        .show(ui);
        if let Some(hit) = shown.hit {
            let index = indices[hit];
            shown.response.on_hover_text(summary(&field.events[index]));
            if shown.clicked {
                self.selected = Some((field.start, index));
            }
        }
    }

    fn list(&mut self, ui: &mut Ui, field: &PcfxEventField, rows: &[usize]) {
        ui.weak(t!(
            "debug-fx-event-count",
            count = u32::try_from(rows.len()).unwrap_or_default()
        ));
        let height = ui
            .text_style_height(&TextStyle::Monospace)
            .max(ui.spacing().interact_size.y);
        let selected = self.selected;
        ScrollArea::vertical()
            .id_salt(("pcfx-event-list", self.epoch, field.start))
            .max_height(240.)
            .show_rows(ui, height, rows.len(), |ui, range: Range<usize>| {
                for &i in &rows[range] {
                    let row = &field.events[i];
                    if ui
                        .selectable_label(
                            selected == Some((field.start, i)),
                            RichText::new(summary(row)).monospace(),
                        )
                        .clicked()
                    {
                        self.selected = Some((field.start, i));
                    }
                }
            });
    }

    fn detail(&mut self, ui: &mut Ui, event: &PcfxEvent) {
        ui.monospace(summary(event));
        let pc = match event.kind {
            PcfxEventKind::Write { pc, address, .. } => {
                let address = format!("${address:08X}");
                let actor =
                    pc.map_or_else(|| t!("debug-fx-host"), |pc| format!("V810 PC ${pc:08X}"));
                ui.label(t!("debug-fx-writer", address = address, actor = actor));
                pc
            }
            PcfxEventKind::IrqAccepted { pc, .. } => Some(pc),
            PcfxEventKind::Microprogram {
                word, bank_matches, ..
            } => {
                let word = word.map_or_else(|| "—".to_owned(), |word| format!("${word:05X}"));
                ui.label(t!(
                    "debug-fx-fetch-detail",
                    word = word,
                    accepted = pcfx_video::flag(bank_matches)
                ));
                None
            }
            _ => None,
        };
        if let Some(pc) = pc
            && ui.button(t!("debug-fx-listing")).clicked()
        {
            self.jump = Some(pc);
        }
    }
}

pub(super) fn capture_controls(ui: &mut Ui, on: bool) -> Option<Action> {
    ui.horizontal_wrapped(|ui| {
        let toggle = if on {
            t!("debug-fx-stop")
        } else {
            t!("debug-fx-start")
        };
        if ui.button(toggle).clicked() {
            return Some(Action::PcfxEvents(!on));
        }
        if on && ui.button(t!("debug-fx-clear")).clicked() {
            return Some(Action::ClearPcfxEvents);
        }
        None
    })
    .inner
}

const COLORS: [Color32; GROUPS] = [
    Color32::from_rgb(125, 202, 255),
    Color32::from_rgb(255, 158, 158),
    Color32::from_rgb(254, 210, 111),
    Color32::from_rgb(144, 230, 163),
    Color32::from_rgb(195, 164, 248),
    Color32::from_rgb(104, 221, 214),
    Color32::from_gray(210),
    Color32::from_rgb(255, 171, 224),
];

const fn category(kind: PcfxEventKind) -> usize {
    match kind {
        PcfxEventKind::Write {
            chip: PcfxChip::Aurora,
            ..
        }
        | PcfxEventKind::AuroraCommand { .. }
        | PcfxEventKind::AuroraState { .. } => AURORA_GROUP,
        PcfxEventKind::Write { .. } => 0,
        PcfxEventKind::Irq { .. } | PcfxEventKind::IrqAccepted { .. } => 1,
        PcfxEventKind::Dma { .. } => 2,
        PcfxEventKind::Sector { .. } => 3,
        PcfxEventKind::Microprogram { .. } => 4,
        PcfxEventKind::RainbowBlock { .. } => 5,
        PcfxEventKind::Reset => 6,
    }
}

fn field_label(field: &PcfxEventField) -> String {
    let label = t!("debug-fx-field", field = field.index, tick = field.start);
    if field.partial {
        format!("{label} · {}", t!("debug-fx-partial"))
    } else if !field.closed {
        format!("{label} · {}", t!("debug-fx-open"))
    } else {
        label
    }
}

pub(super) fn summary(event: &PcfxEvent) -> String {
    let beam = event.beam;
    let what = match event.kind {
        PcfxEventKind::Write {
            chip,
            port,
            value,
            size,
            ..
        } => {
            let chip = chip_name(chip);
            let width = usize::from(size as u8) * 2;
            let port = format!("${port:03X}");
            let value = format!("${value:0width$X}");
            t!("debug-fx-write", chip = chip, port = port, value = value)
        }
        PcfxEventKind::Irq { lines, level } => {
            let lines = format!("${lines:02X}");
            let level = level.map_or_else(|| "—".to_owned(), |level| level.to_string());
            t!("debug-fx-irq", lines = lines, level = level)
        }
        PcfxEventKind::IrqAccepted { code, .. } => {
            let code = format!("${code:04X}");
            t!("debug-fx-irq-accept", code = code)
        }
        PcfxEventKind::Dma {
            initiator,
            word,
            value,
            ack_lane,
            populated,
        } => dma_summary(initiator, word, value, ack_lane, populated),
        PcfxEventKind::Sector { kind, lba } => {
            let kind = match kind {
                PcfxSector::Data => t!("debug-fx-data"),
                PcfxSector::Header => t!("debug-fx-header"),
                PcfxSector::Audio => t!("debug-fx-audio"),
            };
            t!("debug-fx-sector", kind = kind, lba = lba)
        }
        PcfxEventKind::Microprogram {
            slot,
            instruction,
            fetch_dot,
            ..
        } => {
            let instruction = format!("${instruction:03X}");
            t!(
                "debug-fx-slot",
                slot = slot,
                instruction = instruction,
                dot = fetch_dot
            )
        }
        PcfxEventKind::RainbowBlock { marker, phase } => {
            let marker = format!("${marker:02X}");
            t!(
                "debug-fx-block",
                marker = marker,
                state = pcfx_video::phase(phase)
            )
        }
        PcfxEventKind::AuroraCommand {
            opcode,
            option,
            words,
            prefix,
        } => aurora_command(opcode, option, words, prefix),
        PcfxEventKind::AuroraState { front, causes } => {
            t!(
                "debug-fxga-state",
                buffer = front,
                causes = format!("${causes:04X}")
            )
        }
        PcfxEventKind::Reset => t!("debug-fx-reset"),
    };
    format!(
        "{:>3} × {:>3}  ·  {:>14}  ·  {what}",
        beam.line, beam.dot, event.at.edge
    )
}

fn dma_summary(
    initiator: PcfxDma,
    word: u32,
    value: u16,
    ack_lane: Option<u8>,
    populated: bool,
) -> String {
    let initiator = dma_name(initiator);
    let address = format!("${word:05X}");
    let value = format!("${value:04X}");
    if let Some(lane) = ack_lane {
        t!(
            "debug-fx-ack",
            initiator = initiator,
            lane = lane,
            address = address,
            value = value
        )
    } else {
        let label = format!("{initiator} DMA {address} ← {value}");
        if populated {
            label
        } else {
            format!("{label} · {}", t!("debug-fx-unmapped"))
        }
    }
}

fn aurora_command(opcode: u8, option: u8, words: u8, prefix: [u16; 4]) -> String {
    let code = format!("{opcode:X}:{option:X}");
    let header = t!("debug-fxga-command", code = code, words = words);
    let params = prefix
        .iter()
        .take(usize::from(words))
        .map(|word| format!("{word:04X}"))
        .collect::<Vec<_>>()
        .join(" ");
    match words {
        0 => header,
        1..=4 => format!("{header}  {params}"),
        _ => format!("{header}  {params} …"),
    }
}

fn chip_name(chip: PcfxChip) -> String {
    match chip {
        PcfxChip::SoundBox => "SoundBox".to_owned(),
        PcfxChip::Rainbow => "Rainbow".to_owned(),
        PcfxChip::Encoder => "HuC6261".to_owned(),
        PcfxChip::VdcA => "VDC A".to_owned(),
        PcfxChip::VdcB => "VDC B".to_owned(),
        PcfxChip::King => "KING".to_owned(),
        PcfxChip::Input => t!("debug-fx-input"),
        PcfxChip::System => t!("debug-fx-system"),
        PcfxChip::Irq => "IRQ".to_owned(),
        PcfxChip::Timer => t!("debug-fx-timer"),
        PcfxChip::Aurora => "HuC6273".to_owned(),
    }
}

const fn dma_name(initiator: PcfxDma) -> &'static str {
    match initiator {
        PcfxDma::KingScsi => "KING SCSI",
        PcfxDma::VdcAVram => "VDC A VRAM",
        PcfxDma::VdcASatb => "VDC A SATB",
        PcfxDma::VdcBVram => "VDC B VRAM",
        PcfxDma::VdcBSatb => "VDC B SATB",
    }
}
