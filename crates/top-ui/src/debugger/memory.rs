// SPDX-License-Identifier: MPL-2.0
use super::{
    CHANGED, MEMORY_ROWS, View, append, bytes_per_row, colours, describe, glyph_width, last_address,
};
use egui::{
    Key, Label, Sense, TextEdit, TextStyle, Ui,
    accesskit::Role,
    text::{CCursor, LayoutJob},
};
use std::collections::HashMap;
use top_host_api::{AddressSpace, DebugError, LastWriter, Probe, SourceId, WriterOrigin};

pub(super) const MAX_PAGE_BYTES: u64 = MEMORY_ROWS * 16;
pub(super) type Bytes = HashMap<(AddressSpace, u64), u8>;

#[derive(Clone, Copy)]
pub(super) struct Region {
    pub space: AddressSpace,
    pub end: u64,
    pub digits: usize,
}

impl Region {
    pub fn find(probe: &dyn Probe, space: AddressSpace) -> Option<Self> {
        let (end, digits) = if let Some(cpu) = probe.cpus().iter().find(|cpu| cpu.space == space) {
            (last_address(cpu), cpu.address_digits)
        } else {
            let end = probe.memory_len(space)?.checked_sub(1)?;
            let digits = (u64::BITS - end.leading_zeros()).div_ceil(4) as usize;
            (end, digits.max(4))
        };
        Some(Self { space, end, digits })
    }

    pub fn sample(self, probe: &dyn Probe, start: u64, size: u64, seen: &mut Bytes) {
        let last = start.saturating_add(size - 1).min(self.end);
        for address in start..=last {
            let mut byte = [0];
            if probe.peek(self.space, address, &mut byte).is_ok() {
                seen.insert((self.space, address), byte[0]);
            }
        }
    }

    #[allow(clippy::too_many_arguments)] // Shared layout for the workspace and selectable memory window.
    pub fn render(
        self,
        ui: &mut Ui,
        probe: &dyn Probe,
        start: u64,
        per_row: u64,
        group: Group,
        before: Option<&Bytes>,
        mut selected: Option<&mut Option<u64>>,
    ) {
        let Self { space, end, digits } = self;
        let font = TextStyle::Monospace.resolve(ui.style());
        let (weak, normal, warn) = colours(ui);
        for row in (0..MEMORY_ROWS).map_while(|i| start.checked_add(i * per_row)) {
            if row > end {
                break;
            }
            let mut job = LayoutJob::default();
            append(&mut job, &font, weak, &format!("{row:0digits$X} "));
            let mut ascii = String::new();
            let mut changed = Vec::new();
            let mut selectable = Vec::new();
            for offset in 0..per_row {
                if offset % group as u64 == 0 {
                    append(&mut job, &font, weak, " ");
                }
                let mut byte = [0];
                // A group displays consecutive bytes, most significant first.
                // Read separately so one refused byte never hides its neighbours.
                if let Some(address) = row.checked_add(offset).filter(|a| *a <= end)
                    && probe.peek(space, address, &mut byte).is_ok()
                {
                    let differs = before
                        .and_then(|bytes| bytes.get(&(space, address)))
                        .is_some_and(|&old| old != byte[0]);
                    if differs {
                        changed.push(format!("{address:0digits$X}"));
                    }
                    let colour = if differs { warn } else { normal };
                    if selected.is_some() {
                        selectable.push((address, byte[0], job.text.len()));
                    }
                    append(&mut job, &font, colour, &format!("{:02X}", byte[0]));
                    ascii.push(if byte[0].is_ascii_graphic() || byte[0] == b' ' {
                        char::from(byte[0])
                    } else {
                        '.'
                    });
                } else {
                    append(&mut job, &font, weak, "--");
                    ascii.push(' ');
                }
            }
            append(&mut job, &font, weak, &format!("  {ascii}"));
            let galley = selected
                .as_ref()
                .map(|_| ui.painter().layout_job(job.clone()));
            let line = ui.add(Label::new(job).extend());
            if let Some((selected, galley)) = selected.as_deref_mut().zip(galley) {
                for (address, value, column) in selectable {
                    let x = |column| {
                        galley.pos_from_cursor(CCursor::new(column)).min.x + line.rect.left()
                    };
                    let rect =
                        egui::Rect::from_x_y_ranges(x(column)..=x(column + 2), line.rect.y_range());
                    let id = ui.make_persistent_id((space, address));
                    let cell = ui.interact(rect, id, Sense::click());
                    if cell.clicked() {
                        *selected = Some(address);
                    }
                    let active = *selected == Some(address);
                    if active || cell.hovered() || cell.has_focus() {
                        ui.painter().rect_stroke(
                            rect,
                            1.,
                            ui.visuals().widgets.active.fg_stroke,
                            egui::StrokeKind::Inside,
                        );
                    }
                    cell.widget_info(|| {
                        egui::WidgetInfo::selected(
                            Role::Button,
                            ui.is_enabled(),
                            active,
                            format!("Select byte at ${address:0digits$X}, value ${value:02X}"),
                        )
                    });
                }
            }
            if !changed.is_empty() {
                describe(ui, &line, &format!("{CHANGED}: {}", changed.join(" ")));
            }
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Group {
    #[default]
    Byte = 1,
    Word = 2,
    Long = 4,
}

impl Group {
    fn name(self) -> &'static str {
        match self {
            Self::Byte => "Byte",
            Self::Word => "Word",
            Self::Long => "Long",
        }
    }
}

#[derive(Clone, Eq, PartialEq)]
pub(super) struct Request {
    pub space: AddressSpace,
    pub start: u64,
    pub expression: Option<String>,
    pub selected: Option<u64>,
}

impl Request {
    pub fn capture(
        self,
        probe: &dyn Probe,
        bytes: &mut Bytes,
    ) -> Option<(String, Result<u64, DebugError>)> {
        let region = Region::find(probe, self.space)?;
        let resolved = self.expression.map(|text| {
            let result = probe
                .evaluate_address(self.space, &text)
                .and_then(|address| {
                    (address <= region.end)
                        .then_some(address)
                        .ok_or(DebugError::InvalidTarget)
                });
            (text, result)
        });
        let start = resolved
            .as_ref()
            .and_then(|(_, result)| result.ok())
            .unwrap_or(self.start);
        region.sample(probe, start, MAX_PAGE_BYTES, bytes);
        resolved
    }
}

#[derive(Default)]
struct Window {
    request: Option<Request>,
    input: String,
    error: Option<DebugError>,
    group: Group,
}

impl Window {
    #[allow(clippy::too_many_lines)]
    fn show(
        &mut self,
        ui: &mut Ui,
        view: &View,
        before: Option<&Bytes>,
    ) -> Option<(SourceId, u32)> {
        // A machine without a processor starts at its first physical space.
        let first = view.cpus().first().map_or_else(
            || {
                view.address_spaces()
                    .iter()
                    .find(|&&(space, _)| view.memory_len(space).is_some())
                    .map(|&(space, _)| (space, 0))
            },
            |cpu| Some((cpu.space, u64::from(cpu.ram_start))),
        );
        let Some((space, start)) = first else {
            ui.label(if view.captured && view.address_spaces().is_empty() {
                "This machine has no memory."
            } else {
                "Waiting for memory…"
            });
            return None;
        };
        let request = self.request.get_or_insert(Request {
            space,
            start,
            expression: None,
            selected: None,
        });
        let previous = request.space;
        selectors(ui, view, &mut request.space, &mut self.group);

        let cpu = view.cpus().iter().find(|cpu| cpu.space == request.space);
        if previous != request.space {
            request.start = cpu.map_or(0, |cpu| u64::from(cpu.ram_start));
            request.expression = None;
            request.selected = None;
            self.input.clear();
            self.error = None;
        }
        let Some(region) = Region::find(view, request.space) else {
            ui.label("Memory space unavailable.");
            return None;
        };
        if bank_selector(
            ui,
            view,
            request.space,
            region.end.saturating_add(1),
            &mut request.start,
        ) {
            request.expression = None;
            request.selected = None;
            self.input.clear();
            self.error = None;
        }
        if let Some(text) = &request.expression
            && let Some(result) = view.address_result(request.space, text)
        {
            request.expression = None;
            match result {
                Ok(address) => {
                    request.start = address;
                    self.error = None;
                }
                Err(error) => self.error = Some(error),
            }
        }

        let per_row = bytes_per_row(ui.available_width() / glyph_width(ui), region.digits);
        ui.horizontal_wrapped(|ui| {
            let label = ui.label("Go to");
            let input = ui
                .add(
                    TextEdit::singleline(&mut self.input)
                        .font(TextStyle::Monospace)
                        .hint_text(if cpu.is_some() {
                            "Address, symbol, or expression"
                        } else {
                            "Numeric offset (hex)"
                        })
                        .desired_width(248.),
                )
                .labelled_by(label.id);
            let enter = input.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if ui.button("Go").clicked() || enter {
                self.error = None;
                let text = self.input.trim();
                if cpu.is_some() {
                    request.expression = Some(text.to_owned());
                } else if let Some(offset) = (if request.space == top_host_api::PCE_PHYSICAL_SPACE
                    && view
                        .cpus()
                        .iter()
                        .any(|cpu| cpu.name == top_host_api::PCE_CPU_NAME)
                    && text.contains(':')
                {
                    top_host_api::parse_pce_bank_address(text)
                        .map(|address| u64::from(address.physical()))
                } else {
                    super::parse_address(text)
                })
                .filter(|&offset| offset <= region.end)
                {
                    request.start = offset;
                } else {
                    self.error = Some(DebugError::InvalidTarget);
                }
            }
            if let Some(start) =
                page_navigation(ui, request.start, region.end, MEMORY_ROWS * per_row)
            {
                request.start = start;
                request.expression = None;
                self.input.clear();
                self.error = None;
            }
        });
        if let Some(error) = self.error {
            show_address_error(ui, error, cpu.is_some());
        }
        let tracking = view.last_writer_tracking() == Some(true);
        if request.selected.is_some_and(|address| {
            !(request.start..request.start + MEMORY_ROWS * per_row).contains(&address)
        }) {
            request.selected = None;
        }
        region.render(
            ui,
            view,
            request.start,
            per_row,
            self.group,
            before,
            tracking.then_some(&mut request.selected),
        );
        let address = request.selected.filter(|_| tracking)?;
        show_writer(ui, view, request.space, address)
    }
}

fn show_address_error(ui: &mut Ui, error: DebugError, logical: bool) {
    match error {
        DebugError::InvalidCondition { offset } => {
            ui.label(format!("Invalid address expression at byte {offset}."));
        }
        DebugError::InvalidTarget if logical => {
            ui.label("Address is outside this CPU space.");
        }
        DebugError::InvalidTarget => {
            ui.label("Enter a hexadecimal offset within this storage.");
        }
        _ => {
            ui.label("Address expression is unavailable.");
        }
    }
}

fn show_writer(
    ui: &mut Ui,
    view: &View,
    space: AddressSpace,
    address: u64,
) -> Option<(SourceId, u32)> {
    let writer = view.writer(space, address)?;
    let write = match writer.result {
        Ok(LastWriter::Covered { write, .. }) => write,
        Ok(LastWriter::UnknownBeforeCoverage { .. }) => {
            ui.label("Unknown before tracking started");
            return None;
        }
        Err(DebugError::Unsupported) => {
            ui.label("Last-writer tracking is unavailable for this byte.");
            return None;
        }
        Err(_) => {
            ui.label("Last writer unavailable");
            return None;
        }
    };
    let value_time = format!("value ${:02X} at tick {}", write.value, write.at.edge);
    let cpu = view.cpus().iter().find(|cpu| cpu.source == write.source);
    let source_label = view
        .sources()
        .iter()
        .find_map(|&(id, name)| (id == write.source).then_some(name))
        .or_else(|| cpu.map(|cpu| cpu.name));
    match write.origin {
        WriterOrigin::Dma { beat } => {
            let who = source_label.unwrap_or("DMA");
            ui.label(format!("Last written by {who}, beat {beat}, {value_time}"));
            None
        }
        WriterOrigin::DebugMutation | WriterOrigin::Echo => {
            let who = source_label.unwrap_or("an unknown source");
            ui.label(format!("Last written by {who}, {value_time}"));
            None
        }
        WriterOrigin::Unknown => {
            if let Some(who) = source_label {
                ui.label(format!(
                    "Last written by {who} at an unknown PC, {value_time}"
                ));
            } else {
                ui.label(format!("Last written by an unknown source, {value_time}"));
            }
            None
        }
        WriterOrigin::Instruction { pc } => {
            let Some(cpu) = cpu else {
                let who = source_label.unwrap_or("an unknown CPU");
                ui.label(format!("Last written by {who} at PC ${pc:X} {value_time}"));
                return None;
            };
            let symbol = writer
                .label
                .as_ref()
                .map_or_else(String::new, |(name, offset)| {
                    if *offset == 0 {
                        format!(" ({name})")
                    } else {
                        format!(" ({name}+${offset:X})")
                    }
                });
            let address = super::listing_address(cpu, pc);
            let text = format!(
                "Last written by {} at PC ${address}{symbol} {value_time}",
                cpu.name
            );
            let link = ui.link(text);
            describe(ui, &link, "Show writing instruction in the listing");
            link.clicked().then_some((write.source, pc))
        }
    }
}

fn selectors(ui: &mut Ui, view: &View, space: &mut AddressSpace, group: &mut Group) {
    ui.horizontal_wrapped(|ui| {
        let label = ui.label("Space");
        let name = space_name(view, *space).unwrap_or("Unavailable");
        egui::ComboBox::from_id_salt("space")
            .selected_text(memory_label(name))
            .show_ui(ui, |ui| {
                for cpu in view.cpus() {
                    if ui.selectable_value(space, cpu.space, cpu.name).clicked() {
                        ui.close();
                    }
                }
                for &(id, name) in view.address_spaces() {
                    if !view.cpus().iter().any(|cpu| cpu.space == id)
                        && view.memory_len(id).is_some_and(|length| length != 0)
                        && ui.selectable_value(space, id, memory_label(name)).clicked()
                    {
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label.id);
        let label = ui.label("Grouping");
        egui::ComboBox::from_id_salt("grouping")
            .selected_text(group.name())
            .show_ui(ui, |ui| {
                for choice in [Group::Byte, Group::Word, Group::Long] {
                    if ui.selectable_value(group, choice, choice.name()).clicked() {
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label.id)
            .on_hover_text("Big-endian byte order");
    });
}

pub(super) fn memory_label(name: &str) -> egui::WidgetText {
    use top_probe::symbols::pce::{ARCADE_PORTS, ARCADE_RAM};
    match name {
        ARCADE_RAM => top_i18n::t!("shell-pce-arcade-ram").into(),
        ARCADE_PORTS => top_i18n::t!("shell-pce-arcade-ports").into(),
        _ => super::tools::a5200_shadow_label(name).map_or_else(|| name.into(), Into::into),
    }
}

fn space_name(view: &View, space: AddressSpace) -> Option<&'static str> {
    view.cpus()
        .iter()
        .find_map(|cpu| (cpu.space == space).then_some(cpu.name))
        .or_else(|| {
            view.address_spaces()
                .iter()
                .find_map(|&(id, name)| (id == space).then_some(name))
        })
}

fn gb_bank_width(view: &View, space: AddressSpace) -> Option<u64> {
    if !view.cpus().iter().any(|cpu| cpu.name == "SM83") {
        return None;
    }
    match space_name(view, space)? {
        "Cartridge ROM" => Some(0x4000),
        "VRAM" | "Cartridge SRAM" => Some(0x2000),
        "WRAM" => Some(0x1000),
        _ => None,
    }
}

fn bank_selector(
    ui: &mut Ui,
    view: &View,
    space: AddressSpace,
    space_len: u64,
    start: &mut u64,
) -> bool {
    let Some(bank_width) = gb_bank_width(view, space) else {
        return false;
    };
    let bank_count = space_len / bank_width;
    if bank_count <= 1 {
        return false;
    }
    let current_bank = (*start / bank_width).min(bank_count - 1);
    let mut selected_bank = current_bank;
    ui.horizontal_wrapped(|ui| {
        let label = ui.label("Bank");
        let fmt_bank = |bank: u64| {
            if bank > 0xff {
                format!("${bank:03X}")
            } else {
                format!("${bank:02X}")
            }
        };
        egui::ComboBox::from_id_salt(("memory bank", space))
            .selected_text(fmt_bank(selected_bank))
            .show_ui(ui, |ui| {
                for bank in 0..bank_count {
                    if ui
                        .selectable_value(&mut selected_bank, bank, fmt_bank(bank))
                        .clicked()
                    {
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label.id);
        let in_bank = *start % bank_width;
        ui.weak(format!(
            "of {bank_count} · bank offset +${in_bank:04X} ({} KiB/bank)",
            bank_width / 1024
        ));
    });
    if selected_bank != current_bank {
        *start = selected_bank * bank_width;
        return true;
    }
    false
}

pub(super) fn page_navigation(ui: &mut Ui, start: u64, end: u64, size: u64) -> Option<u64> {
    let up = ui.button("Page up").clicked();
    let down = ui.button("Page down").clicked();
    if up {
        Some(start.saturating_sub(size))
    } else if down {
        Some(
            start
                .saturating_add(size)
                .min(end.saturating_sub(size - 1))
                .max(start),
        )
    } else {
        None
    }
}

#[derive(Default)]
pub(super) struct Windows {
    open: Vec<(u64, Window)>,
    next_id: u64,
}

impl Windows {
    pub fn open(&mut self) {
        self.push(Window::default());
    }

    pub fn open_at(&mut self, space: AddressSpace, start: u64) {
        self.push(Window {
            request: Some(Request {
                space,
                start,
                expression: None,
                selected: Some(start),
            }),
            ..Window::default()
        });
    }

    fn push(&mut self, window: Window) {
        self.open.push((self.next_id, window));
        self.next_id += 1;
    }

    pub fn close_all(&mut self) {
        self.open.clear();
    }

    pub fn any_open(&self) -> bool {
        !self.open.is_empty()
    }

    pub fn requests(&self) -> Vec<Option<Request>> {
        self.open
            .iter()
            .map(|(_, window)| window.request.clone())
            .collect()
    }

    pub fn sample(&self, probe: &dyn Probe, seen: &mut Bytes) {
        for request in self
            .open
            .iter()
            .filter_map(|(_, window)| window.request.as_ref())
        {
            if let Some(region) = Region::find(probe, request.space) {
                region.sample(probe, request.start, MAX_PAGE_BYTES, seen);
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &Ui,
        view: &View,
        before: Option<&Bytes>,
    ) -> Option<(SourceId, u32)> {
        let mut jump = None;
        self.open.retain_mut(|(id, window)| {
            let mut open = true;
            egui::Window::new("Memory")
                .id(egui::Id::unique(("memory window", *id)))
                .open(&mut open)
                .fade_in(false)
                .fade_out(false)
                .default_width(680.)
                .show(ui.ctx(), |ui| {
                    if let Some(target) = window.show(ui, view, before) {
                        jump = Some(target);
                    }
                });
            open
        });
        jump
    }
}
