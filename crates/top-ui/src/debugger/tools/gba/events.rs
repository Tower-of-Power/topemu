// SPDX-License-Identifier: MPL-2.0

use egui::{Color32, ComboBox, ScrollArea, Ui};
use top_host_api::{
    GbaEventsView, GbaRasterEvent, GbaRasterEventKind as Kind, GbaRasterField,
    WorkspaceCommand as Action,
};
use top_i18n::t;

use crate::line_map::{LineMap, Mark};

use super::io::Page;

const CATEGORIES: [(&str, Color32); 6] = [
    ("debug-gba-io-write", Color32::from_rgb(95, 190, 250)),
    ("debug-gba-dma", Color32::from_rgb(249, 146, 98)),
    ("debug-gba-irq", Color32::from_rgb(248, 111, 141)),
    ("debug-gba-timer", Color32::from_rgb(201, 157, 242)),
    ("debug-gba-fifo-request", Color32::from_rgb(235, 201, 111)),
    ("debug-gba-hblank", Color32::from_rgb(116, 222, 171)),
];

pub(in crate::debugger) enum Destination {
    Instruction(u32),
    Io(Page),
    Audio,
}

pub(in crate::debugger) struct Viewer {
    filters: [bool; 6],
    dma: [bool; 4],
    field: Option<u64>,
    selected: Option<(u64, u64, usize)>,
}

impl Default for Viewer {
    fn default() -> Self {
        Self {
            filters: [true; 6],
            dma: [true; 4],
            field: None,
            selected: None,
        }
    }
}

impl Viewer {
    pub(in crate::debugger) fn show(
        &mut self,
        ui: &mut Ui,
        on: bool,
        view: Option<&GbaEventsView>,
    ) -> (Option<Action>, Option<Destination>) {
        let action = ui
            .horizontal_wrapped(|ui| {
                let label = if on {
                    t!("debug-gba-stop")
                } else {
                    t!("debug-gba-start")
                };
                if ui.button(label).clicked() {
                    Some(Action::GbaEvents(!on))
                } else if on && ui.button(t!("debug-gba-clear")).clicked() {
                    Some(Action::ClearGbaEvents)
                } else {
                    None
                }
            })
            .inner;
        if !on {
            self.field = None;
            self.selected = None;
            return (action, None);
        }
        let Some(view) = view else {
            return (action, None);
        };
        let Some(latest) = view.fields.last() else {
            ui.label(t!("debug-gba-no-events"));
            return (action, None);
        };
        let select = |number: Option<u64>| {
            number
                .and_then(|number| view.fields.iter().find(|field| field.number == number))
                .unwrap_or(latest)
        };
        ComboBox::new("gba-event-field", t!("debug-gba-field"))
            .selected_text(select(self.field).number.to_string())
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.field, None, t!("debug-gba-latest"));
                for field in view.fields.iter().rev() {
                    ui.selectable_value(
                        &mut self.field,
                        Some(field.number),
                        field.number.to_string(),
                    );
                }
            });
        self.filter_controls(ui);
        let field = select(self.field);
        (action, self.field_view(ui, view.epoch, field))
    }

    fn field_view(
        &mut self,
        ui: &mut Ui,
        epoch: u64,
        field: &GbaRasterField,
    ) -> Option<Destination> {
        let visible: Vec<_> = field
            .events
            .iter()
            .enumerate()
            .filter(|(_, event)| self.matches(event.kind))
            .collect();
        if field.dropped != 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("{} {}", t!("debug-gba-dropped"), field.dropped),
            );
        }
        let marks: Vec<_> = visible
            .iter()
            .map(|(index, event)| Mark {
                line: u64::from(event.line),
                x: u64::from(event.cycle / 4),
                color: CATEGORIES[category(event.kind)].1,
                selected: self.selected == Some((epoch, field.number, *index)),
            })
            .collect();
        let name = t!("debug-gba-events");
        let plot = LineMap {
            name: &name,
            first: 0,
            last: 227,
            width: 307,
            marks: &marks,
            line_labels: [Some((0, "0".into())), Some((227, "227".into()))],
            footer: t!("debug-gba-raster-axis"),
        }
        .show_with_band(
            ui,
            260.,
            self.filters[5].then_some((251, Color32::from_rgb(31, 56, 49))),
        );
        if let Some(&(index, event)) = plot.hit.and_then(|hit| visible.get(hit)) {
            if plot.clicked {
                self.selected = Some((epoch, field.number, index));
            }
            plot.response.on_hover_text(detail(event));
        }
        let destination = self
            .selected
            .filter(|(selected_epoch, number, _)| {
                (*selected_epoch, *number) == (epoch, field.number)
            })
            .and_then(|(_, _, index)| field.events.get(index))
            .filter(|event| self.matches(event.kind))
            .and_then(|event| open(ui, event));
        ScrollArea::vertical()
            .max_height(210.)
            .show_rows(ui, 20., visible.len(), |ui, rows| {
                for &(index, event) in &visible[rows] {
                    let key = (epoch, field.number, index);
                    if ui
                        .selectable_label(self.selected == Some(key), detail(event))
                        .clicked()
                    {
                        self.selected = Some(key);
                    }
                }
            });
        destination
    }

    fn matches(&self, kind: Kind) -> bool {
        self.filters[category(kind)]
            && match kind {
                Kind::Dma { channel, .. } => {
                    self.dma.get(usize::from(channel)).copied().unwrap_or(false)
                }
                _ => true,
            }
    }

    fn filter_controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for ((id, color), on) in CATEGORIES.into_iter().zip(&mut self.filters) {
                ui.checkbox(on, egui::RichText::new(t!(id)).color(color));
            }
        });
        if self.filters[1] {
            ui.horizontal_wrapped(|ui| {
                for (channel, on) in self.dma.iter_mut().enumerate() {
                    ui.checkbox(on, format!("DMA{channel}"));
                }
            });
        }
    }
}

const fn category(kind: Kind) -> usize {
    match kind {
        Kind::IoWrite { .. } => 0,
        Kind::Dma { .. } => 1,
        Kind::Irq(_) => 2,
        Kind::Timer(_) => 3,
        Kind::FifoRequest(_) | Kind::FifoRefill { .. } => 4,
        Kind::HBlank => 5,
    }
}

fn detail(event: &GbaRasterEvent) -> String {
    let name = if matches!(event.kind, Kind::FifoRefill { .. }) {
        t!("debug-gba-fifo-refill")
    } else {
        t!(CATEGORIES[category(event.kind)].0)
    };
    let [line, dot, sub] = [u16::from(event.line), event.cycle / 4, event.cycle % 4];
    let detail = match event.kind {
        Kind::IoWrite { pc, address, value } => {
            let pc = pc.map_or_else(String::new, |pc| format!(" · PC ${pc:08X}"));
            format!(" ${address:08X} ← ${value:08X}{pc}")
        }
        Kind::Dma {
            channel,
            address,
            value,
            write,
        } => {
            let arrow = if write { "←" } else { "→" };
            format!("{channel} · ${address:08X} {arrow} ${value:08X}")
        }
        Kind::Irq(bits) => format!(" ${bits:04X}"),
        Kind::Timer(ch) => format!(" · TM{ch}"),
        Kind::FifoRequest(ch) => format!(" · FIFO {}", if ch == 0 { "A" } else { "B" }),
        Kind::FifoRefill {
            fifo,
            channel,
            value,
        } => format!(
            " · FIFO {} ← DMA{channel} · ${value:08X}",
            if fifo == 0 { "A" } else { "B" }
        ),
        Kind::HBlank => String::new(),
    };
    format!(
        "L{line:03} · D{dot:03}+{sub} · {} · {name}{detail}",
        event.at.edge
    )
}

fn open(ui: &mut Ui, event: &GbaRasterEvent) -> Option<Destination> {
    let target = match event.kind {
        Kind::IoWrite { pc: Some(pc), .. } => Destination::Instruction(pc),
        Kind::IoWrite { address, .. } => Destination::Io(io_page(address)),
        Kind::Dma { channel, .. } => Destination::Io(Page::Dma(channel)),
        Kind::Irq(_) => Destination::Io(Page::Irq),
        Kind::Timer(ch) => Destination::Io(Page::Timer(ch)),
        Kind::FifoRequest(_) | Kind::FifoRefill { .. } => Destination::Audio,
        Kind::HBlank => Destination::Io(Page::Display),
    };
    ui.monospace(detail(event));
    ui.button(if matches!(target, Destination::Instruction(_)) {
        t!("debug-gba-open-instruction")
    } else {
        t!("debug-gba-open-engine")
    })
    .clicked()
    .then_some(target)
}

const fn io_page(address: u32) -> Page {
    match (address & 0x3ff).to_le_bytes() {
        [0x04..=0x05, 2, ..] => Page::GamePak,
        [_, 2, ..] => Page::Irq,
        [timer @ 0..=15, 1, ..] => Page::Timer(timer / 4),
        [0x20..=0x5b, 1, ..] => Page::InputSerial,
        [0x60..=0xa7, 0, ..] => Page::Sound,
        [dma @ 0xb0..=0xdf, 0, ..] => Page::Dma((dma - 0xb0) / 12),
        _ => Page::Display,
    }
}
