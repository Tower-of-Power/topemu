// SPDX-License-Identifier: MPL-2.0
use super::{
    CHANGED, MEMORY_ROWS, View, append, bytes_per_row, colours, describe, glyph_width, last_address,
};
use egui::{Key, Label, TextEdit, TextStyle, Ui, text::LayoutJob};
use std::collections::HashMap;
use top_host_api::{AddressSpace, DebugError, Probe};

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

    pub fn render(
        self,
        ui: &mut Ui,
        probe: &dyn Probe,
        start: u64,
        per_row: u64,
        group: Group,
        before: Option<&Bytes>,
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
            let line = ui.add(Label::new(job).extend());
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
    fn show(&mut self, ui: &mut Ui, view: &View, before: Option<&Bytes>) {
        let Some(cpu) = view.cpus().first() else {
            ui.label("Waiting for memory…");
            return;
        };
        let request = self.request.get_or_insert_with(|| Request {
            space: cpu.space,
            start: u64::from(cpu.ram_start),
            expression: None,
        });
        let previous = request.space;
        selectors(ui, view, &mut request.space, &mut self.group);

        let cpu = view.cpus().iter().find(|cpu| cpu.space == request.space);
        if previous != request.space {
            request.start = cpu.map_or(0, |cpu| u64::from(cpu.ram_start));
            request.expression = None;
            self.input.clear();
            self.error = None;
        }
        let Some(region) = Region::find(view, request.space) else {
            ui.label("Memory space unavailable.");
            return;
        };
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
                } else if let Some(offset) =
                    super::parse_address(text.strip_prefix("0x").unwrap_or(text))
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
            match error {
                DebugError::InvalidCondition { offset } => {
                    ui.label(format!("Invalid address expression at byte {offset}."));
                }
                DebugError::InvalidTarget if cpu.is_none() => {
                    ui.label("Enter a hexadecimal offset within this storage.");
                }
                DebugError::InvalidTarget => {
                    ui.label("Address is outside this CPU space.");
                }
                _ => {
                    ui.label("Address expression is unavailable.");
                }
            }
        }
        region.render(ui, view, request.start, per_row, self.group, before);
    }
}

fn selectors(ui: &mut Ui, view: &View, space: &mut AddressSpace, group: &mut Group) {
    ui.horizontal_wrapped(|ui| {
        let label = ui.label("Space");
        let name = space_name(view, *space).unwrap_or("Unavailable");
        egui::ComboBox::from_id_salt("space")
            .selected_text(name)
            .show_ui(ui, |ui| {
                for cpu in view.cpus() {
                    if ui.selectable_value(space, cpu.space, cpu.name).clicked() {
                        ui.close();
                    }
                }
                for &(id, name) in view.address_spaces() {
                    if view.memory_len(id).is_some_and(|length| length != 0)
                        && ui.selectable_value(space, id, name).clicked()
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
        self.open.push((self.next_id, Window::default()));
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

    pub fn show(&mut self, ui: &Ui, view: &View, before: Option<&Bytes>) {
        self.open.retain_mut(|(id, window)| {
            let mut open = true;
            egui::Window::new("Memory")
                .id(egui::Id::unique(("memory window", *id)))
                .open(&mut open)
                .fade_in(false)
                .fade_out(false)
                .default_width(680.)
                .show(ui.ctx(), |ui| window.show(ui, view, before));
            open
        });
    }
}
