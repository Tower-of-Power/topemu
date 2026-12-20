// SPDX-License-Identifier: MPL-2.0
//! SNES line × dot debugger panel (#957).
//!
//! A per-field raster displays filterable bus and engine activity. Details at a
//! mark identify the exact line and dot and lead to the source instruction or
//! captured engine context. This follows the documented event-viewer interaction
//! in the [MesenCE public guide][guide] (single-source, UI only).
//!
//! DMA channel filtering is also documented in the [Mesen-S release notes][releases].
//!
//! [releases]: https://github.com/SourMesen/Mesen-S/releases
//! [guide]: https://github.com/alekmaul/pvsneslib/wiki/Debugging-with-MesenCE-emulator#using-the-event-viewer

use egui::{Color32, ComboBox, Ui};
use top_host_api::{
    SnesEvent, SnesEventField, SnesEventKind, SnesEventLatch, SnesEventTarget, SnesEventsView,
    SourceId, snes::SMP,
};

use crate::line_map::{LineMap, Mark};

const CATEGORIES: [(&str, Color32); 9] = [
    ("PPU writes", Color32::from_rgb(95, 190, 250)),
    ("CPU I/O writes", Color32::from_rgb(235, 201, 111)),
    ("APU ports", Color32::from_rgb(201, 157, 242)),
    ("DMA", Color32::from_rgb(249, 146, 98)),
    ("HDMA", Color32::from_rgb(116, 222, 171)),
    ("NMI assertions", Color32::from_rgb(248, 111, 141)),
    ("NMI acknowledgments", Color32::from_rgb(229, 164, 186)),
    ("IRQ assertions", Color32::from_rgb(244, 129, 233)),
    ("IRQ acknowledgments", Color32::from_rgb(226, 189, 221)),
];
const LATCH_COLOR: Color32 = Color32::from_rgb(232, 241, 150);

struct Filters {
    categories: [bool; CATEGORIES.len()],
    latch: bool,
    dma: [bool; 8],
    hdma: [bool; 8],
}

impl Default for Filters {
    fn default() -> Self {
        Self {
            categories: [true; CATEGORIES.len()],
            latch: true,
            dma: [true; 8],
            hdma: [true; 8],
        }
    }
}

impl Filters {
    fn matches(&self, event: &SnesEvent) -> bool {
        let kind = category(event.kind).map_or(self.latch, |index| self.categories[index]);
        kind && match event.target {
            SnesEventTarget::Dma { hdma, channel, .. } => {
                let channels = if hdma { &self.hdma } else { &self.dma };
                channels.get(usize::from(channel)).copied().unwrap_or(false)
            }
            _ => true,
        }
    }

    fn show(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for ((label, color), on) in CATEGORIES.iter().zip(&mut self.categories) {
                ui.checkbox(on, egui::RichText::new(*label).color(*color));
            }
            ui.checkbox(
                &mut self.latch,
                egui::RichText::new("Counter latches").color(LATCH_COLOR),
            );
        });
        for (name, channels) in [
            ("DMA channels", &mut self.dma),
            ("HDMA channels", &mut self.hdma),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.label(name);
                for (channel, on) in channels.iter_mut().enumerate() {
                    ui.checkbox(on, channel.to_string());
                }
            });
        }
    }
}

const fn category(kind: SnesEventKind) -> Option<usize> {
    Some(match kind {
        SnesEventKind::PpuWrite => 0,
        SnesEventKind::CpuIoWrite => 1,
        SnesEventKind::ApuPort => 2,
        SnesEventKind::Dma => 3,
        SnesEventKind::Hdma => 4,
        SnesEventKind::NmiAssert => 5,
        SnesEventKind::NmiAck => 6,
        SnesEventKind::IrqAssert => 7,
        SnesEventKind::IrqAck => 8,
        SnesEventKind::CounterLatch(_) => return None,
    })
}

#[derive(Default)]
pub(super) struct SnesEvents {
    filters: Filters,
    field: Option<u64>,
    selected: Option<(u64, u64)>,
    jump: Option<(SourceId, u32)>,
}

impl SnesEvents {
    pub(super) fn take_jump(&mut self) -> Option<(SourceId, u32)> {
        self.jump.take()
    }

    pub(super) fn reset_selection(&mut self) {
        self.field = None;
        self.selected = None;
        self.jump = None;
    }

    pub(super) fn show(&mut self, ui: &mut Ui, view: &SnesEventsView) {
        let Some(latest) = view.fields.last() else {
            ui.label("Run or step the game to collect events.");
            return;
        };
        let default = view
            .fields
            .iter()
            .rev()
            .find(|field| field.complete)
            .unwrap_or(latest);
        let selected_field = |index: Option<u64>| {
            index
                .and_then(|id| view.fields.iter().find(|field| field.index == id))
                .unwrap_or(default)
        };
        ComboBox::new("snes event field", "Field")
            .selected_text(field_label(selected_field(self.field)))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.field, None, "Latest complete field");
                for field in view.fields.iter().rev() {
                    ui.selectable_value(&mut self.field, Some(field.index), field_label(field));
                }
            });
        let field = selected_field(self.field);
        self.filters.show(ui);
        let events: Vec<_> = field
            .events
            .iter()
            .filter(|event| self.filters.matches(event))
            .collect();
        ui.weak(format!(
            "{} × {} · {} of {} events",
            field.dots,
            field.lines,
            events.len(),
            field.events.len()
        ));
        if field.lost != 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("{} events exceeded the field limit", field.lost),
            );
        }
        self.grid(ui, view.epoch, field, &events);
    }

    fn grid(&mut self, ui: &mut Ui, epoch: u64, field: &SnesEventField, events: &[&SnesEvent]) {
        let marks: Vec<_> = events
            .iter()
            .map(|event| Mark {
                line: u64::from(event.line),
                x: u64::from(event.dot),
                color: category(event.kind).map_or(LATCH_COLOR, |index| CATEGORIES[index].1),
                selected: self.selected == Some((epoch, event.seq)),
            })
            .collect();
        let last = u64::from(field.lines.saturating_sub(1));
        let plot = LineMap {
            name: "SNES field event grid",
            first: 0,
            last,
            width: u64::from(field.dots.saturating_sub(1)),
            marks: &marks,
            line_labels: [Some((0, "L0".into())), Some((last, format!("L{last}")))],
            footer: "Line ↓ · Dot →".into(),
        }
        .show_with_height(ui, f32::from(field.lines) + 32.);
        if let Some(hit) = plot.hit.and_then(|index| events.get(index)).copied() {
            plot.response.on_hover_ui(|ui| {
                describe(ui, hit);
                let count = events.iter().filter(|event| same_cell(hit, event)).count();
                if count > 1 {
                    ui.weak(format!("{count} events at this dot"));
                }
            });
            if plot.clicked {
                self.open(epoch, hit);
            }
        }
        if let Some(selected) = events
            .iter()
            .find(|event| self.selected == Some((epoch, event.seq)))
        {
            describe(ui, selected);
            engine_context(ui, selected.target);
            for event in events
                .iter()
                .copied()
                .filter(|event| event.seq != selected.seq && same_cell(selected, event))
            {
                if ui.button(event_name(event.kind)).clicked() {
                    self.open(epoch, event);
                }
            }
        }
    }

    fn open(&mut self, epoch: u64, event: &SnesEvent) {
        self.selected = Some((epoch, event.seq));
        self.jump = event.target.instruction();
    }
}

fn same_cell(a: &SnesEvent, b: &SnesEvent) -> bool {
    a.line == b.line && a.dot == b.dot
}

fn field_label(field: &SnesEventField) -> String {
    let parity = match (field.interlace, field.odd) {
        (false, _) => "Progressive",
        (true, false) => "Even",
        (true, true) => "Odd",
    };
    let partial = if field.complete { "" } else { " · Partial" };
    format!("Field {} · {parity}{partial}", field.index)
}

fn event_name(kind: SnesEventKind) -> &'static str {
    match kind {
        SnesEventKind::PpuWrite => "PPU write",
        SnesEventKind::CpuIoWrite => "CPU I/O write",
        SnesEventKind::ApuPort => "APU port access",
        SnesEventKind::Dma => "DMA beat",
        SnesEventKind::Hdma => "HDMA beat",
        SnesEventKind::NmiAssert => "NMI assertion",
        SnesEventKind::NmiAck => "NMI acknowledgment",
        SnesEventKind::IrqAssert => "IRQ assertion",
        SnesEventKind::IrqAck => "IRQ acknowledgment",
        SnesEventKind::CounterLatch(SnesEventLatch::Slhv) => "SLHV counter latch",
        SnesEventKind::CounterLatch(SnesEventLatch::Wrio) => "WRIO.7 counter latch",
        SnesEventKind::CounterLatch(SnesEventLatch::External) => "External counter latch",
    }
}

fn describe(ui: &mut Ui, event: &SnesEvent) {
    ui.strong(event_name(event.kind));
    ui.monospace(format!(
        "Line {} · Dot {} · H clock {}",
        event.line, event.dot, event.h_clock
    ));
    if let Some(access) = event.access {
        let direction = if access.write { "Write" } else { "Read" };
        let width = if matches!(event.target, SnesEventTarget::Cpu { source: SMP, .. }) {
            4
        } else {
            6
        };
        ui.monospace(format!(
            "{direction} ${:0width$X} · ${:02X}",
            access.address, access.value
        ));
    }
    match event.target {
        SnesEventTarget::Cpu {
            source: SMP,
            pc: Some(pc),
        } => ui.monospace(format!("S-SMP PC ${pc:04X}")),
        SnesEventTarget::Cpu { pc: Some(pc), .. } => ui.monospace(format!("S-CPU PC ${pc:06X}")),
        SnesEventTarget::Cpu { .. } => ui.label("S-CPU"),
        SnesEventTarget::Dma { hdma, channel, .. } => {
            let engine = if hdma { "HDMA" } else { "DMA" };
            ui.label(format!("{engine} channel {channel}"))
        }
        SnesEventTarget::Board => ui.label("Board"),
    };
}

fn engine_context(ui: &mut Ui, target: SnesEventTarget) {
    if let SnesEventTarget::Dma {
        channel,
        registers: Some(registers),
        ..
    } = target
    {
        ui.horizontal_wrapped(|ui| {
            for (offset, value) in registers.into_iter().enumerate() {
                ui.monospace(format!("$43{channel:X}{offset:X} ${value:02X}"));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::Time;

    #[test]
    fn filters_distinguish_event_kinds_and_transfer_engines() {
        let mut filters = Filters::default();
        filters.dma[3] = false;
        let mut event = SnesEvent {
            seq: 0,
            at: Time::snes_master(0),
            line: 0,
            dot: 0,
            h_clock: 0,
            kind: SnesEventKind::Dma,
            access: None,
            target: SnesEventTarget::Dma {
                hdma: false,
                channel: 3,
                registers: None,
            },
        };
        assert!(!filters.matches(&event));
        event.kind = SnesEventKind::Hdma;
        event.target = SnesEventTarget::Dma {
            hdma: true,
            channel: 3,
            registers: None,
        };
        assert!(filters.matches(&event));
        filters.categories[category(event.kind).unwrap()] = false;
        assert!(!filters.matches(&event));
    }
}
