// SPDX-License-Identifier: MPL-2.0
use egui::{Color32, Rect, ScrollArea, Sense, Ui, pos2, vec2};
use top_host_api::{
    A5200_CYCLES, A5200_LINES, A5200CycleBudget, A5200DmaView, A5200EventDetail as Detail,
    A5200Interrupt, A5200SlotOwner as Owner, A5200VideoEvent,
};
use top_i18n::t;

use super::super::lynx_events::SelectedSource;
use crate::debugger::hardware::RecordList;

#[derive(Default, PartialEq, Eq)]
enum Page {
    #[default]
    Grid,
    Events,
    Budget,
}

#[derive(Default)]
pub(in crate::debugger::tools) struct Dma {
    page: Page,
    records: RecordList,
    selected: Option<(u16, u8)>,
    pub(in crate::debugger::tools) selected_pc: Option<u16>,
    pub(in crate::debugger::tools) jump: Option<u32>,
}

fn owner_style(owner: Option<Owner>) -> (Color32, &'static str) {
    let (rgb, name) = match owner {
        Some(Owner::Cpu) => ([55, 119, 190], "debug-a5200-cpu"),
        Some(Owner::Refresh) => ([150, 100, 177], "debug-a5200-refresh"),
        Some(Owner::DisplayList) => ([239, 159, 56], "debug-a5200-dl"),
        Some(Owner::Lms) => ([202, 111, 51], "debug-a5200-lms"),
        Some(Owner::CharacterName) => ([55, 162, 108], "debug-a5200-name"),
        Some(Owner::CharacterData) => ([74, 139, 128], "debug-a5200-data"),
        Some(Owner::CharacterNameAndData) => ([100, 187, 142], "debug-a5200-name-data"),
        Some(Owner::Playfield) => ([202, 90, 144], "debug-a5200-playfield"),
        Some(Owner::PlayerMissile) => ([116, 166, 216], "debug-a5200-player-missile"),
        Some(Owner::Wsync) => ([146, 97, 81], "debug-a5200-wsync"),
        Some(Owner::Idle) => ([85, 85, 85], "debug-a5200-idle"),
        None => ([33, 33, 33], "debug-a5200-unobserved"),
    };
    (Color32::from_rgb(rgb[0], rgb[1], rgb[2]), name)
}

const OWNERS: [Option<Owner>; 12] = [
    Some(Owner::Cpu),
    Some(Owner::Refresh),
    Some(Owner::DisplayList),
    Some(Owner::Lms),
    Some(Owner::CharacterName),
    Some(Owner::CharacterData),
    Some(Owner::CharacterNameAndData),
    Some(Owner::Playfield),
    Some(Owner::PlayerMissile),
    Some(Owner::Wsync),
    Some(Owner::Idle),
    None,
];

fn overlay(detail: Detail) -> Option<(Color32, &'static str)> {
    match detail {
        Detail::Write { .. } => Some((Color32::WHITE, "debug-a5200-register-write")),
        Detail::NmiEdge { .. }
        | Detail::InterruptEntry {
            source: A5200Interrupt::Nmi | A5200Interrupt::Dli | A5200Interrupt::Vbi,
            ..
        } => Some((Color32::YELLOW, "debug-a5200-nmi")),
        Detail::InterruptEntry {
            source: A5200Interrupt::Pokey,
            ..
        } => Some((Color32::LIGHT_RED, "debug-a5200-irq")),
        _ => None,
    }
}

impl Dma {
    pub(in crate::debugger::tools) fn show(
        &mut self,
        ui: &mut Ui,
        view: &A5200DmaView,
        source: Option<&SelectedSource>,
    ) {
        if view.frame.is_none() {
            self.selected_pc = None;
            ui.label(t!("debug-a5200-wait"));
            return;
        }
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.page, Page::Grid, t!("debug-a5200-grid"));
            ui.selectable_value(&mut self.page, Page::Events, t!("debug-a5200-events"));
            ui.selectable_value(&mut self.page, Page::Budget, t!("debug-a5200-budget"));
        });
        let event_pc = match self.page {
            Page::Grid => {
                self.grid(ui, view);
                None
            }
            Page::Events => self.events(ui, view),
            Page::Budget => {
                budget_view(ui, view);
                None
            }
        };
        if let Some((line, cycle)) = self.selected {
            let at = usize::from(line) * A5200_CYCLES + usize::from(cycle);
            let slot = view.slots[at];
            let events = view
                .events
                .iter()
                .filter(|event| coords(event) == (line, cycle));
            self.selected_pc = event_pc.or(slot.pc);
            ui.separator();
            ui.monospace(format!(
                "{line:03} × {cycle:03} · {}",
                t!(owner_style(slot.owner).1)
            ));
            for event in events {
                ui.monospace(event_text(event));
            }
            if let Some(pc) = self.selected_pc {
                ui.horizontal(|ui| {
                    ui.monospace(format!("PC ${pc:04X}"));
                    if ui.button(t!("debug-a5200-listing")).clicked() {
                        self.jump = Some(u32::from(pc));
                    }
                });
                if let Some(source) = source.filter(|source| source.pc == pc)
                    && let Some((file, line, text)) = &source.source_line
                {
                    ui.monospace(format!("{file}:{line}"));
                    if let Some(text) = text {
                        ui.monospace(text);
                    }
                }
            }
        }
    }

    fn grid(&mut self, ui: &mut Ui, view: &A5200DmaView) {
        const SIDE: f32 = 4.;
        let coordinate = |n: usize| f32::from(u16::try_from(n).unwrap_or_default()) * SIDE;
        ui.horizontal_wrapped(|ui| {
            for owner in OWNERS {
                let (color, id) = owner_style(owner);
                ui.label(
                    egui::RichText::new(format!("■ {}", t!(id))).color(color.gamma_multiply(1.6)),
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            for detail in [
                Detail::Write {
                    address: 0,
                    value: 0,
                    register: None,
                },
                Detail::NmiEdge {
                    source: A5200Interrupt::Nmi,
                    already_pending: false,
                },
                Detail::InterruptEntry {
                    source: A5200Interrupt::Pokey,
                    pc: 0,
                },
            ] {
                if let Some((color, id)) = overlay(detail) {
                    ui.colored_label(color, t!(id));
                }
            }
        });
        ScrollArea::both()
            .id_salt("a5200-dma-grid")
            .max_height(380.)
            .show(ui, |ui| {
                let size = vec2(coordinate(A5200_CYCLES), coordinate(A5200_LINES));
                let (response, painter) = ui.allocate_painter(size, Sense::click());
                let cell = |line, cycle| {
                    Rect::from_min_size(
                        response.rect.min + vec2(coordinate(cycle), coordinate(line)),
                        vec2(SIDE, SIDE),
                    )
                };
                for (line, slots) in view.slots.as_chunks::<A5200_CYCLES>().0.iter().enumerate() {
                    if !painter.clip_rect().intersects(Rect::from_min_size(
                        pos2(response.rect.left(), response.rect.top() + coordinate(line)),
                        vec2(size.x, SIDE),
                    )) {
                        continue;
                    }
                    for (cycle, slot) in slots.iter().enumerate() {
                        painter.rect_filled(cell(line, cycle), 0, owner_style(slot.owner).0);
                    }
                }
                for event in &view.events {
                    if let Some((color, _)) = overlay(event.detail) {
                        let (line, cycle) = coords(event);
                        let rect = cell(usize::from(line), usize::from(cycle));
                        if painter.clip_rect().intersects(rect) {
                            painter.rect_filled(
                                Rect::from_min_size(rect.min, vec2(SIDE, 2.)),
                                0,
                                color,
                            );
                        }
                    }
                }
                if let Some((line, cycle)) = self.selected {
                    painter.rect_stroke(
                        cell(usize::from(line), usize::from(cycle)),
                        0,
                        egui::Stroke::new(1., Color32::WHITE),
                        egui::StrokeKind::Outside,
                    );
                }
                if let Some(pos) = response.hover_pos() {
                    let rel = pos - response.rect.min;
                    let line = (0..u16::try_from(A5200_LINES).unwrap_or_default())
                        .find(|&n| (f32::from(n) * SIDE..f32::from(n + 1) * SIDE).contains(&rel.y));
                    let cycle = (0..u8::try_from(A5200_CYCLES).unwrap_or_default())
                        .find(|&n| (f32::from(n) * SIDE..f32::from(n + 1) * SIDE).contains(&rel.x));
                    if let (Some(line), Some(cycle)) = (line, cycle) {
                        if response.clicked() {
                            self.selected = Some((line, cycle));
                        }
                        response.on_hover_text(format!("{line:03} × {cycle:03}"));
                    }
                }
            });
    }

    fn events(&mut self, ui: &mut Ui, view: &A5200DmaView) -> Option<u16> {
        let mut events = view
            .events
            .iter()
            .enumerate()
            .filter(|(_, event)| overlay(event.detail).is_some())
            .map(|(index, event)| (u64::try_from(index).unwrap_or_default(), event))
            .peekable();
        if events.peek().is_none() {
            ui.label(t!("debug-a5200-no-events"));
            return None;
        }
        let selected = &mut self.selected;
        let mut pc = None;
        self.records.show(
            ui,
            "a5200-dma-events",
            (0, view.frame.unwrap_or_default()),
            events,
            |event| {
                let (line, cycle) = coords(event);
                format!("{line:03} × {cycle:03}  {}", event_text(event))
            },
            |_, event| {
                *selected = Some(coords(event));
                pc = event.pc;
            },
        );
        pc
    }
}

fn coords(event: &A5200VideoEvent) -> (u16, u8) {
    (event.position.scanline, event.position.cycle)
}

fn event_text(event: &A5200VideoEvent) -> String {
    let interrupt_name = |source| match source {
        A5200Interrupt::Dli => t!("debug-a5200-dli"),
        A5200Interrupt::Vbi => t!("debug-a5200-vbi"),
        A5200Interrupt::Nmi => t!("debug-a5200-nmi"),
        A5200Interrupt::Pokey => t!("debug-a5200-irq"),
    };
    match event.detail {
        Detail::Read {
            owner,
            address,
            value,
        } => format!(
            "{} · ${address:04X} = ${value:02X}",
            t!(owner_style(Some(owner)).1)
        ),
        Detail::Write { address, value, .. } => format!(
            "{} · ${address:04X} ← ${value:02X}",
            t!("debug-a5200-register-write")
        ),
        Detail::NmiEdge { source, .. } => {
            format!("{} · {}", t!("debug-a5200-edge"), interrupt_name(source))
        }
        Detail::InterruptEntry { source, pc } => format!(
            "{} · {} · PC ${pc:04X}",
            t!("debug-a5200-entry"),
            interrupt_name(source)
        ),
        _ => String::new(),
    }
}

fn budget_view(ui: &mut Ui, view: &A5200DmaView) {
    ui.label(t!("debug-a5200-budget-description"));
    let label = |budget: A5200CycleBudget| format!("{}/{}", budget.cpu, budget.observed);
    ui.horizontal_wrapped(|ui| {
        for (region, budget) in [
            (t!("debug-a5200-dli"), view.dli),
            (t!("debug-a5200-vbi"), view.vbi),
            (t!("debug-a5200-screen"), view.screen),
        ] {
            ui.label(format!("{region}  {}", label(budget)));
        }
    });
    ScrollArea::vertical()
        .id_salt("a5200-dma-budget")
        .max_height(380.)
        .show_rows(
            ui,
            ui.text_style_height(&egui::TextStyle::Monospace),
            view.lines.len(),
            |ui, rows| {
                for line in rows {
                    ui.monospace(format!("{line:03}  {}", label(view.lines[line])));
                }
            },
        );
}
