// SPDX-License-Identifier: MPL-2.0
//! The Neo Geo family "Events" page (T-NEO-DBG4): what the guest and the board did to the
//! video chip, the palette, the sound chip and the interrupt lines, placed on a line ×
//! dot map of one field, with the same events as a list. The collector keeps the records
//! and derives each position from the tick; this module only lays them out. One page
//! serves every board of the family: the view's profile names the board and its raster
//! grid and says whether it has a CD drive.
//!
//! The map is the one the Mega Drive journal viewer draws ([`crate::line_map`]); the
//! viewers differ in what a mark is and in what the horizontal axis counts.
use egui::{Color32, ComboBox, RichText, Ui};
use top_host_api::{
    NeoDmaTarget, NeoEvent, NeoEventCategory, NeoEventKind, NeoEventsView, NeoResetCause,
    WorkspaceCommand as Action, neo_irq_names,
};

use crate::line_map::{LineMap, Mark};

/// Events per page of the list.
const PAGE: usize = 20;

/// The filter groups, by [`NeoEventCategory::index`].
const CATEGORIES: [(&str, Color32); 8] = [
    ("LSPC", Color32::from_rgb(89, 205, 244)),
    ("Palette", Color32::from_rgb(178, 149, 255)),
    ("IRQ", Color32::from_rgb(255, 110, 93)),
    ("Z80 mailbox", Color32::from_rgb(223, 208, 98)),
    ("YM2610", Color32::from_rgb(244, 171, 90)),
    ("CD sector", Color32::from_rgb(125, 193, 149)),
    ("DMA", Color32::from_rgb(232, 120, 166)),
    ("Reset", Color32::from_gray(200)),
];

#[derive(Default)]
pub(super) struct NeoEvents {
    /// The field shown, or the newest.
    field: Option<u64>,
    hidden: [bool; CATEGORIES.len()],
    page: usize,
    /// The selected event, by capture epoch and sequence number.
    selected: Option<(u64, u64)>,
    epoch: Option<u64>,
}

impl NeoEvents {
    /// The capture switch and, once the session has answered, the events.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        on: bool,
        view: Option<&NeoEventsView>,
    ) -> Option<Action> {
        let command = super::tracking(ui, on, Action::NeoEvents, Action::ClearNeoEvents);
        if let Some(view) = view {
            self.contents(ui, view);
        } else if on {
            ui.label("Reading session…");
        }
        command
    }

    fn contents(&mut self, ui: &mut Ui, view: &NeoEventsView) {
        if self.epoch.replace(view.epoch) != Some(view.epoch) {
            self.field = None;
            self.page = 0;
            self.selected = None;
        }
        let Some(profile) = view.profile else {
            return;
        };
        ui.weak(format!(
            "{} · epoch {} · positions come from each event's tick",
            profile.board, view.epoch
        ));
        warnings(ui, view);
        if view.events.is_empty() {
            ui.label("No events yet. Run or step with capture on.");
            return;
        }
        let mut fields: Vec<u64> = Vec::new();
        for event in &view.events {
            if fields.last() != Some(&event.beam.field) {
                fields.push(event.beam.field);
            }
        }
        let field = self
            .field
            .filter(|f| fields.contains(f))
            .or_else(|| fields.last().copied());
        self.field_picker(ui, &fields, field, view);
        self.category_filter(ui, profile.cd);
        let rows: Vec<&NeoEvent> = view
            .events
            .iter()
            .filter(|e| Some(e.beam.field) == field && !self.hidden[e.kind.category().index()])
            .collect();
        let grid = profile.grid;
        if let Some(i) = self.map(ui, view, &rows, grid.lines(), grid.dots(), grid.cut_line()) {
            self.selected = Some((view.epoch, rows[i].seq));
            self.page = i / PAGE;
        }
        ui.separator();
        self.list(ui, view, &rows);
        self.detail(ui, view);
    }

    fn field_picker(
        &mut self,
        ui: &mut Ui,
        fields: &[u64],
        field: Option<u64>,
        view: &NeoEventsView,
    ) {
        ui.horizontal_wrapped(|ui| {
            let latest = fields.last().copied();
            ComboBox::from_id_salt("neo-event-field")
                .selected_text(match (self.field, field) {
                    (None, Some(f)) => format!("Latest · field {f}"),
                    (_, Some(f)) => format!("Field {f}"),
                    (_, None) => "Latest field".into(),
                })
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_value(&mut self.field, None, "Latest field")
                        .changed()
                    {
                        self.page = 0;
                    }
                    for &f in fields.iter().rev() {
                        if ui
                            .selectable_value(&mut self.field, Some(f), format!("Field {f}"))
                            .changed()
                        {
                            self.page = 0;
                        }
                    }
                });
            if field == latest {
                ui.small("The newest field is partial until its cut.");
            } else if field == fields.first().copied() && (view.dropped != 0 || view.gaps != 0) {
                ui.small("The oldest field is partial: earlier events are gone.");
            }
        });
    }

    fn category_filter(&mut self, ui: &mut Ui, cd: bool) {
        ui.horizontal_wrapped(|ui| {
            for category in NeoEventCategory::ALL {
                let i = category.index();
                if !cd && matches!(category, NeoEventCategory::Cd | NeoEventCategory::Dma) {
                    continue;
                }
                let (name, color) = CATEGORIES[i];
                let mut shown = !self.hidden[i];
                if ui
                    .checkbox(&mut shown, RichText::new(name).color(color))
                    .changed()
                {
                    self.hidden[i] = !shown;
                    self.page = 0;
                }
            }
        });
    }

    /// The line × dot map of the shown events. Returns the row index of a clicked mark.
    fn map(
        &self,
        ui: &mut Ui,
        view: &NeoEventsView,
        rows: &[&NeoEvent],
        lines: u32,
        dots: u32,
        cut: u32,
    ) -> Option<usize> {
        let marks: Vec<Mark> = rows
            .iter()
            .map(|e| Mark {
                line: u64::from(e.beam.row),
                x: u64::from(e.beam.dot),
                color: CATEGORIES[e.kind.category().index()].1,
                selected: self.selected == Some((view.epoch, e.seq)),
            })
            .collect();
        let last = lines.saturating_sub(1);
        let plot = LineMap {
            name: "Field map",
            first: 0,
            last: u64::from(last),
            width: u64::from(dots),
            marks: &marks,
            line_labels: [
                Some((0, format!("L{cut}"))),
                Some((u64::from(last), format!("L{}", (cut + last) % lines.max(1)))),
            ],
            footer: format!("Line ↓   ·   Dot →   ·   The field starts at line {cut}"),
        }
        .show(ui);
        let hit = plot.hit;
        let clicked = plot.clicked;
        if let Some(i) = hit {
            plot.response.on_hover_ui(|ui| describe_event(ui, rows[i]));
        }
        hit.filter(|_| clicked)
    }

    fn list(&mut self, ui: &mut Ui, view: &NeoEventsView, rows: &[&NeoEvent]) {
        let pages = rows.len().div_ceil(PAGE).max(1);
        self.page = self.page.min(pages - 1);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.page > 0, egui::Button::new("Previous"))
                .clicked()
            {
                self.page -= 1;
            }
            ui.label(format!("{} / {pages}", self.page + 1));
            if ui
                .add_enabled(self.page + 1 < pages, egui::Button::new("Next"))
                .clicked()
            {
                self.page += 1;
            }
            ui.label(format!("{} events", rows.len()));
        });
        let start = self.page * PAGE;
        for event in &rows[start..rows.len().min(start + PAGE)] {
            let selected = self.selected == Some((view.epoch, event.seq));
            let (name, summary) = describe(&event.kind);
            let label = format!(
                "L{:<3} dot {:<3}   {name}   ·   {summary}",
                event.beam.line, event.beam.dot
            );
            if ui
                .add(egui::Button::selectable(selected, label).truncate())
                .clicked()
            {
                self.selected = Some((view.epoch, event.seq));
            }
        }
    }

    fn detail(&self, ui: &mut Ui, view: &NeoEventsView) {
        let Some((epoch, seq)) = self.selected else {
            return;
        };
        let Some(event) = view
            .events
            .iter()
            .find(|e| view.epoch == epoch && e.seq == seq)
        else {
            ui.weak("The selected event left the retained history.");
            return;
        };
        ui.separator();
        describe_event(ui, event);
    }
}

fn warnings(ui: &mut Ui, view: &NeoEventsView) {
    if view.gaps != 0 {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!(
                "{} gap(s) in observation. Events between two observed runs are missing.",
                view.gaps
            ),
        );
    }
    if view.dropped != 0 {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("History evicted {} event(s).", view.dropped),
        );
    }
}

fn describe_event(ui: &mut Ui, event: &NeoEvent) {
    let (name, summary) = describe(&event.kind);
    ui.strong(name);
    ui.label(format!(
        "Line {} · dot {} · tick {} · field {}",
        event.beam.line, event.beam.dot, event.at.edge, event.beam.field
    ));
    ui.monospace(summary);
}

/// The name of an event and its one-line summary.
fn describe(kind: &NeoEventKind) -> (&'static str, String) {
    match *kind {
        NeoEventKind::LspcWrite { port, value } => {
            ("LSPC write", format!("{} ← ${value:04X}", lspc_port(port)))
        }
        NeoEventKind::PaletteWrite {
            offset,
            value,
            lanes,
        } => (
            "Palette write",
            match lanes {
                0b10 => format!("${offset:05X} ← ${:02X} (high byte)", value >> 8),
                0b01 => format!("${offset:05X} ← ${:02X} (low byte)", value & 0xff),
                _ => format!("${offset:05X} ← ${value:04X}"),
            },
        ),
        NeoEventKind::YmWrite { port, value } => {
            ("YM2610 write", format!("port {port} ← ${value:02X}"))
        }
        NeoEventKind::Irq { level: 0, .. } => ("IRQ level", "none".into()),
        NeoEventKind::Irq { level, sources } => (
            "IRQ level",
            format!("level {level} · {}", neo_irq_names(sources).join(", ")),
        ),
        NeoEventKind::IrqAccepted { level, vector } => (
            "IRQ acknowledge",
            vector.map_or_else(
                || format!("level {level} · no request pending"),
                |vector| format!("level {level} · vector ${vector:02X}"),
            ),
        ),
        NeoEventKind::CommandPosted { value, nmi } => (
            "Z80 command posted",
            format!("${value:02X}{}", if nmi { " · raised the NMI" } else { "" }),
        ),
        NeoEventKind::CommandRead { value } => ("Z80 command read", format!("${value:02X}")),
        NeoEventKind::ReplyPosted { value } => ("Z80 reply posted", format!("${value:02X}")),
        NeoEventKind::ReplyRead { value } => ("Z80 reply read", format!("${value:02X}")),
        NeoEventKind::Dma {
            target,
            from_decoder,
            words,
            release,
        } => (
            "Program DMA",
            format!(
                "{words} words programmed → {}{} · the 68000's bus is held until tick {release}",
                dma_target(target),
                if from_decoder {
                    " from the decoder"
                } else {
                    ""
                },
            ),
        ),
        NeoEventKind::CdSector { lba } => ("CD sector", format!("sector {lba}")),
        NeoEventKind::Reset { cause } => (
            "Reset",
            match cause {
                NeoResetCause::Host => "requested by the host",
                NeoResetCause::Watchdog => "the watchdog expired",
            }
            .into(),
        ),
    }
}

/// The LSPC port at a byte offset of its window (the chip's spec, section 2).
fn lspc_port(port: u8) -> String {
    match port {
        0 => "VRAM address".into(),
        2 => "VRAM data".into(),
        4 => "VRAM modulo".into(),
        6 => "Mode and animation".into(),
        8 => "Timer reload high".into(),
        10 => "Timer reload low".into(),
        12 => "IRQ acknowledge".into(),
        14 => "Timer stop".into(),
        other => format!("port ${other:X}"),
    }
}

const fn dma_target(target: NeoDmaTarget) -> &'static str {
    match target {
        NeoDmaTarget::Program => "program RAM",
        NeoDmaTarget::Palette => "palette RAM",
        NeoDmaTarget::Sprite => "sprite RAM",
        NeoDmaTarget::Pcm => "PCM RAM",
        NeoDmaTarget::Fix => "fix RAM",
        NeoDmaTarget::SoundRam => "Z80 RAM",
        _ => "memory",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_palette_byte_write_names_its_lane() {
        let (name, summary) = describe(&NeoEventKind::PaletteWrite {
            offset: 0x1a,
            value: 0x7f00,
            lanes: 0b10,
        });
        assert_eq!(name, "Palette write");
        assert_eq!(summary, "$0001A ← $7F (high byte)");
        let (_, word) = describe(&NeoEventKind::PaletteWrite {
            offset: 0x1a,
            value: 0x7f00,
            lanes: 0b11,
        });
        assert_eq!(word, "$0001A ← $7F00");
    }

    #[test]
    fn an_interrupt_that_falls_names_no_requests() {
        assert_eq!(
            describe(&NeoEventKind::Irq {
                level: 0,
                sources: 0
            }),
            ("IRQ level", "none".into())
        );
    }

    #[test]
    fn the_lspc_ports_have_the_names_of_the_chips_spec() {
        assert_eq!(lspc_port(4), "VRAM modulo");
        assert_eq!(lspc_port(12), "IRQ acknowledge");
        assert_eq!(lspc_port(16), "port $10");
    }
}
