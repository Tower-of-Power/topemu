// SPDX-License-Identifier: MPL-2.0
//! The Atari 2600 event viewer: every TIA, RIOT and cartridge-hotspot access on
//! the colour clock by line grid, the same events as a list, and the cycle
//! budget of each line and region. All values come from the owned host view.
use std::collections::HashMap;

use egui::{
    Color32, ComboBox, Grid, ProgressBar, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextEdit,
    TextStyle, Ui, pos2, vec2,
};
use top_host_api::{
    A2600Event, A2600EventField, A2600EventTarget, A2600EventsView, A2600LineBudget, A2600Region,
};

use super::super::hardware::RecordList;
use crate::design::{DARK, text};

/// Points per colour clock and per line on the grid.
const CELL: f32 = 3.;
/// Colour clocks of horizontal blank, where no picture is drawn.
const HBLANK: u16 = 68;
/// The CPU cycles of an ordinary line.
const LINE_CYCLES: u16 = 76;

#[derive(Default)]
pub(super) struct Beam {
    mode: Mode,
    pick: Pick,
    filter: Filter,
    list: RecordList,
    /// The event selected on the grid, by epoch and tick.
    grid_selected: Option<(u64, u64)>,
    jump: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Mode {
    #[default]
    Grid,
    List,
    Budget,
}

/// Which retained field the viewer shows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Pick {
    /// The newest finished field, or the open one before any has finished.
    #[default]
    Latest,
    Finished(u64),
    Open,
}

#[allow(clippy::struct_excessive_bools)] // Independent checkboxes.
struct Filter {
    tia: bool,
    riot: bool,
    cartridge: bool,
    reads: bool,
    writes: bool,
    register: String,
}

impl Default for Filter {
    fn default() -> Self {
        Self {
            tia: true,
            riot: true,
            cartridge: true,
            reads: true,
            writes: true,
            register: String::new(),
        }
    }
}

impl Filter {
    fn keep(&self, event: &A2600Event, needle: &Needle) -> bool {
        let target = match event.target {
            A2600EventTarget::Tia => self.tia,
            A2600EventTarget::Riot => self.riot,
            A2600EventTarget::Cartridge => self.cartridge,
        };
        target && if event.write { self.writes } else { self.reads } && needle.matches(event)
    }
}

/// The register filter, parsed once per frame.
enum Needle {
    Any,
    Address(u16),
    Name(String),
}

impl Needle {
    fn parse(typed: &str) -> Self {
        let typed = typed.trim();
        if typed.is_empty() {
            Self::Any
        } else if let Some(hex) = typed.strip_prefix('$') {
            u16::from_str_radix(hex, 16).map_or_else(
                |_| Self::Name(typed.to_ascii_uppercase()),
                |address| Self::Address(address & 0x1fff),
            )
        } else {
            Self::Name(typed.to_ascii_uppercase())
        }
    }

    fn matches(&self, event: &A2600Event) -> bool {
        match self {
            Self::Any => true,
            Self::Address(address) => event.address == *address,
            Self::Name(name) => event
                .register()
                .is_some_and(|register| register.contains(name.as_str())),
        }
    }
}

impl Beam {
    /// The program counter the user asked to see in the listing.
    pub(super) fn take_jump(&mut self) -> Option<u32> {
        self.jump.take()
    }

    pub(super) fn show(&mut self, ui: &mut Ui, view: &A2600EventsView) {
        ui.weak(format!(
            "Epoch {} · Cut {} · Colour clocks counted from the start of each line",
            view.epoch, view.cut.edge
        ));
        if view.gaps != 0 || view.evicted_fields != 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "{} gaps in capture · {} older fields dropped",
                    view.gaps, view.evicted_fields
                ),
            );
        }
        let Some(index) = self.choose(ui, view) else {
            ui.label("Run or step the game to collect events.");
            return;
        };
        let field = &view.fields[index];
        let mut summary = format!(
            "{} lines · {} events",
            field.lines.len(),
            field.events.len()
        );
        if !field.complete {
            summary.push_str(" · partial field");
        }
        ui.label(summary);
        if field.lost != 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("{} events lost to the field limit", field.lost),
            );
        }
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.mode, Mode::Grid, "Beam grid");
            ui.selectable_value(&mut self.mode, Mode::List, "Event list");
            ui.selectable_value(&mut self.mode, Mode::Budget, "Cycle budget");
        });
        if self.mode == Mode::Budget {
            budget(ui, field);
            return;
        }
        self.filters(ui);
        let needle = Needle::parse(&self.filter.register);
        let events: Vec<&A2600Event> = field
            .events
            .iter()
            .filter(|event| self.filter.keep(event, &needle))
            .collect();
        ui.weak(format!(
            "{} of {} events shown",
            events.len(),
            field.events.len()
        ));
        match self.mode {
            Mode::Grid => self.grid(ui, view.epoch, field, &events),
            Mode::List => self.list(ui, view.epoch, field, &events),
            Mode::Budget => {}
        }
    }

    /// The field selector. Returns the index of the field to show.
    fn choose(&mut self, ui: &mut Ui, view: &A2600EventsView) -> Option<usize> {
        let finished = view
            .fields
            .iter()
            .rposition(|field| field.field_index.is_some());
        let open = view
            .fields
            .iter()
            .rposition(|field| field.field_index.is_none());
        let newest = view.fields.len().checked_sub(1)?;
        let index = match self.pick {
            Pick::Latest => finished.unwrap_or(newest),
            Pick::Finished(wanted) => view
                .fields
                .iter()
                .position(|field| field.field_index == Some(wanted))
                .unwrap_or_else(|| finished.unwrap_or(newest)),
            Pick::Open => open.unwrap_or_else(|| finished.unwrap_or(newest)),
        };
        ComboBox::new("beam field", "Field")
            .selected_text(field_name(&view.fields[index]))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.pick, Pick::Latest, "Latest finished field");
                for field in &view.fields {
                    let pick = field.field_index.map_or(Pick::Open, Pick::Finished);
                    ui.selectable_value(&mut self.pick, pick, field_name(field));
                }
            });
        Some(index)
    }

    fn filters(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.filter.tia, "TIA");
            ui.checkbox(&mut self.filter.riot, "RIOT");
            ui.checkbox(&mut self.filter.cartridge, "Cartridge");
            ui.checkbox(&mut self.filter.reads, "Reads");
            ui.checkbox(&mut self.filter.writes, "Writes");
            ui.add(
                TextEdit::singleline(&mut self.filter.register)
                    .hint_text("Register or $address")
                    .desired_width(150.),
            );
        });
    }

    fn grid(&mut self, ui: &mut Ui, epoch: u64, field: &A2600EventField, events: &[&A2600Event]) {
        let last_line = field
            .lines
            .last()
            .map_or(0, |line| line.line)
            .max(events.iter().map(|event| event.line).max().unwrap_or(0));
        let columns = events
            .iter()
            .map(|event| event.clock + 1)
            .max()
            .unwrap_or(0)
            .max(228);
        let size = vec2(f32::from(columns) * CELL, f32::from(last_line + 1) * CELL);
        let mut cells: HashMap<(u16, u16), Vec<&A2600Event>> = HashMap::new();
        for &event in events {
            cells
                .entry((event.line, event.clock))
                .or_default()
                .push(event);
        }
        ScrollArea::both()
            .id_salt("a2600 beam grid")
            .max_height(360.)
            .show(ui, |ui| {
                let (response, painter) = ui.allocate_painter(size, Sense::click());
                let origin = response.rect.min;
                let selected = self
                    .grid_selected
                    .filter(|&(selected_epoch, _)| selected_epoch == epoch)
                    .and_then(|(_, tick)| events.iter().find(|event| event.tick == tick));
                paint(&painter, response.rect, field, events, selected.copied());
                // Truncation is the cell index.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let under = |position: egui::Pos2| {
                    let at = position - origin;
                    (at.x >= 0. && at.y >= 0.).then(|| ((at.y / CELL) as u16, (at.x / CELL) as u16))
                };
                ui.ctx().accesskit_node_builder(response.id, |node| {
                    node.set_label(format!(
                        "Beam grid, {} events over {} lines. The event list holds the same events.",
                        events.len(),
                        field.lines.len()
                    ));
                });
                if response.clicked()
                    && let Some(hit) = response
                        .interact_pointer_pos()
                        .and_then(under)
                        .and_then(|key| cells.get(&key))
                        .and_then(|list| list.first())
                {
                    self.grid_selected = Some((epoch, hit.tick));
                }
                if let Some(list) = response
                    .hover_pos()
                    .and_then(under)
                    .and_then(|key| cells.get(&key))
                {
                    response.on_hover_ui_at_pointer(|ui| {
                        for event in list.iter().take(8) {
                            ui.monospace(summary(event));
                        }
                        if list.len() > 8 {
                            ui.weak(format!("{} more", list.len() - 8));
                        }
                    });
                }
            });
        legend(ui);
        let selected = self
            .grid_selected
            .filter(|&(selected_epoch, _)| selected_epoch == epoch)
            .and_then(|(_, tick)| events.iter().find(|event| event.tick == tick));
        if let Some(event) = selected {
            detail(ui, event, &mut self.jump);
        } else {
            ui.weak("Select a mark to see the access and its instruction.");
        }
    }

    fn list(&mut self, ui: &mut Ui, epoch: u64, field: &A2600EventField, events: &[&A2600Event]) {
        let jump = &mut self.jump;
        self.list.show(
            ui,
            "a2600 events",
            (epoch, field.start.edge),
            events.iter().map(|event| (event.tick, **event)),
            summary,
            |ui, event| detail(ui, event, jump),
        );
    }
}

fn field_name(field: &A2600EventField) -> String {
    match field.field_index {
        Some(index) if field.complete => format!("Field {index}"),
        Some(index) => format!("Field {index} (partial)"),
        None => "Current field (open)".into(),
    }
}

fn target_name(target: A2600EventTarget) -> &'static str {
    match target {
        A2600EventTarget::Tia => "TIA",
        A2600EventTarget::Riot => "RIOT",
        A2600EventTarget::Cartridge => "Cartridge",
    }
}

fn target_color(event: &A2600Event) -> Color32 {
    match event.target {
        A2600EventTarget::Tia => DARK.accent_text,
        A2600EventTarget::Riot => DARK.warning_text,
        A2600EventTarget::Cartridge => DARK.success_text,
    }
}

fn region_fill(region: A2600Region) -> Color32 {
    match region {
        A2600Region::Vsync => DARK.danger_subtle,
        A2600Region::Vblank => DARK.stripe,
        A2600Region::Kernel => DARK.sunken,
        A2600Region::Overscan => DARK.raised,
    }
}

fn what(event: &A2600Event) -> String {
    event.register().map_or_else(
        || format!("${:04X}", event.address),
        |register| format!("{register} (${:04X})", event.address),
    )
}

fn summary(event: &A2600Event) -> String {
    format!(
        "Line {:>3}  clock {:>3}  PC ${:04X}  {:<5} {:<9} {} ${:02X}",
        event.line,
        event.clock,
        event.pc & 0xffff,
        if event.write { "write" } else { "read" },
        target_name(event.target),
        what(event),
        event.value,
    )
}

fn detail(ui: &mut Ui, event: &A2600Event, jump: &mut Option<u32>) {
    ui.label(text::label(format!(
        "{} {} · line {} · colour clock {}",
        target_name(event.target),
        if event.write { "write" } else { "read" },
        event.line,
        event.clock
    )));
    ui.monospace(format!(
        "{} = ${:02X} · tick {}",
        what(event),
        event.value,
        event.tick
    ));
    if event.bank_switch {
        ui.label(text::label("Changed the cartridge's mapped banks"));
    }
    ui.horizontal_wrapped(|ui| {
        ui.monospace(format!(
            "Issued by the instruction at ${:04X}",
            event.pc & 0xffff
        ));
        if ui
            .button("Show in listing")
            .on_hover_text("Open the instruction that made this access in the listing")
            .clicked()
        {
            *jump = Some(event.pc & 0xffff);
        }
    });
}

fn legend(ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        for (name, color) in [
            ("TIA", DARK.accent_text),
            ("RIOT", DARK.warning_text),
            ("Cartridge", DARK.success_text),
        ] {
            ui.colored_label(color, format!("■ {name}"));
        }
        ui.weak(format!(
            "One cell is one colour clock by one line. The darker strip is horizontal blank (clocks 0 to {}).",
            HBLANK - 1
        ));
    });
}

fn budget(ui: &mut Ui, field: &A2600EventField) {
    ui.weak("A cycle is three colour clocks. Held cycles are the ones the CPU spent waiting for the end of the line after WSYNC.");
    let regions = field.regions();
    if regions.is_empty() {
        ui.label("No line has ended yet.");
    } else {
        Grid::new("a2600 region budget")
            .num_columns(5)
            .striped(true)
            .show(ui, |ui| {
                for label in ["Region", "Lines", "Cycles used", "Cycles held", "Per line"] {
                    ui.label(text::label(label));
                }
                ui.end_row();
                for region in &regions {
                    let held = region.capacity.saturating_sub(region.cycles);
                    ui.label(region.region.label());
                    ui.monospace(region.lines.to_string());
                    ui.monospace(region.cycles.to_string());
                    ui.monospace(held.to_string());
                    ui.monospace(format!(
                        "{:.1} of {:.1}",
                        f64::from(region.cycles) / f64::from(region.lines),
                        f64::from(region.capacity) / f64::from(region.lines)
                    ));
                    ui.end_row();
                }
            });
    }
    ui.separator();
    ui.label(text::label("Lines"));
    let height = ui.text_style_height(&TextStyle::Monospace) + 2. * ui.spacing().button_padding.y;
    ScrollArea::vertical()
        .id_salt("a2600 line budget")
        .max_height(320.)
        .show_rows(ui, height, field.lines.len(), |ui, range| {
            for line in &field.lines[range] {
                line_row(ui, line);
            }
        });
}

fn line_row(ui: &mut Ui, line: &A2600LineBudget) {
    let capacity = line.capacity().unwrap_or(LINE_CYCLES);
    let over = line.cycles > capacity;
    let used = f32::from(line.cycles.min(capacity)) / f32::from(capacity.max(1));
    ui.horizontal(|ui| {
        let held = match line.held() {
            Some(held) if held != 0 => format!("held {held:>2}"),
            Some(_) => "         ".into(),
            None => "open     ".into(),
        };
        let wsync = if line.wsync { "WSYNC" } else { "" };
        let row = format!(
            "{:>3}  {:<8} {:>2}/{:>2}  {held}  {wsync}",
            line.line,
            line.region.label(),
            line.cycles,
            capacity
        );
        ui.monospace(row);
        let mut bar = ProgressBar::new(used).desired_width(110.);
        if over {
            bar = bar.fill(DARK.danger);
        }
        ui.add(bar);
    });
}

/// The cell of a colour clock on a line, in a grid whose corner is `origin`.
fn cell(origin: egui::Pos2, line: u16, clock: u16) -> Rect {
    Rect::from_min_size(
        pos2(
            origin.x + f32::from(clock) * CELL,
            origin.y + f32::from(line) * CELL,
        ),
        vec2(CELL, CELL),
    )
}

/// Draw the grid: a band per line in its region's colour, the horizontal blank
/// strip, one mark per event and a ring on the selected one.
fn paint(
    painter: &egui::Painter,
    area: Rect,
    field: &A2600EventField,
    events: &[&A2600Event],
    selected: Option<&A2600Event>,
) {
    let origin = area.min;
    painter.rect_filled(area, 0, DARK.sunken);
    for line in &field.lines {
        let band = Rect::from_min_size(
            pos2(origin.x, origin.y + f32::from(line.line) * CELL),
            vec2(area.width(), CELL),
        );
        painter.rect_filled(band, 0, region_fill(line.region));
    }
    // Horizontal blank: the strip where no picture is drawn.
    painter.rect_filled(
        Rect::from_min_size(origin, vec2(f32::from(HBLANK) * CELL, area.height())),
        0,
        DARK.sunken.gamma_multiply(0.55),
    );
    for event in events {
        painter.rect_filled(
            cell(origin, event.line, event.clock),
            0,
            target_color(event),
        );
    }
    if let Some(event) = selected {
        painter.rect_stroke(
            cell(origin, event.line, event.clock).expand(2.),
            0,
            Stroke::new(2., DARK.focus),
            StrokeKind::Outside,
        );
    }
}
