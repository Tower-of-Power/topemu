// SPDX-License-Identifier: MPL-2.0
//! Bounded physical memory search. A displayed row belongs to one sample.
//! The RAM watch list is drawn below it and takes rows from the results.
use super::super::{parse_address, space_digits};
use egui::{Button, ComboBox, TextEdit, Ui};
use top_host_api::{
    AddressSpace, MAX_MEMORY_SEARCH_BYTES, MemorySearchComparison as Compare,
    MemorySearchEndian as Endian, MemorySearchFormat, MemorySearchInitial as Initial,
    MemorySearchPage, MemorySearchRefinement as Refine, MemorySearchRequest,
    MemorySearchSignedness as Sign, MemorySearchWidth as Width, Probe, WorkspaceCommand as Action,
};

pub(super) const PAGE: usize = 32;

pub(super) struct Search {
    pub(super) offset: usize,
    space: Option<AddressSpace>,
    start: String,
    len: String,
    format: MemorySearchFormat,
    value: String,
    comparison: Compare,
    pub(super) watch: super::watch_list::WatchList,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            offset: 0,
            space: None,
            start: "0".into(),
            len: String::new(),
            format: MemorySearchFormat {
                width: Width::Byte,
                endian: Endian::Big,
                signedness: Sign::Unsigned,
            },
            value: String::new(),
            comparison: Compare::Equal,
            watch: super::watch_list::WatchList::default(),
        }
    }
}

pub(super) fn input(ui: &mut Ui, label: &str, value: &mut String) {
    let title = ui.label(label);
    ui.add(
        TextEdit::singleline(value)
            .desired_width(90.)
            .char_limit(20),
    )
    .labelled_by(title.id);
}

pub(super) fn storage(probe: &dyn Probe, space: AddressSpace) -> &'static str {
    probe
        .address_spaces()
        .iter()
        .find(|(id, _)| *id == space)
        .map_or("Unknown", |(_, label)| *label)
}

fn comparison(c: Compare) -> &'static str {
    match c {
        Compare::Equal => "=",
        Compare::NotEqual => "≠",
        Compare::Greater => ">",
        Compare::Less => "<",
        Compare::GreaterOrEqual => "≥",
        Compare::LessOrEqual => "≤",
    }
}

impl Search {
    fn range(&self, probe: &dyn Probe, space: AddressSpace) -> Option<(u64, usize)> {
        let start = parse_address(&self.start)?;
        let remaining = usize::try_from(probe.memory_len(space)?.checked_sub(start)?).ok()?;
        let len = if self.len.trim().is_empty() {
            remaining.min(MAX_MEMORY_SEARCH_BYTES)
        } else {
            self.len.trim().parse().ok()?
        };
        (self.format.width.bytes()..=remaining.min(MAX_MEMORY_SEARCH_BYTES))
            .contains(&len)
            .then_some((start, len))
    }

    fn setup(&mut self, ui: &mut Ui, probe: &dyn Probe) -> Option<Action> {
        let spaces = probe.searchable_spaces();
        let first = *spaces.first()?;
        let mut selected = self.space.filter(|s| spaces.contains(s)).unwrap_or(first);
        if self.space != Some(selected) {
            self.space = Some(selected);
            self.start = "0".into();
            self.len.clear();
        }
        ui.horizontal_wrapped(|ui| {
            ComboBox::new("search storage", "Storage")
                .selected_text(storage(probe, selected))
                .show_ui(ui, |ui| {
                    for id in spaces {
                        if ui
                            .selectable_value(&mut selected, id, storage(probe, id))
                            .changed()
                        {
                            self.space = Some(selected);
                            self.start = "0".into();
                            self.len.clear();
                        }
                    }
                });
            input(ui, "Hex offset", &mut self.start);
            input(ui, "Length in bytes", &mut self.len);
        });
        ui.horizontal_wrapped(|ui| {
            for (width, label) in [
                (Width::Byte, "8 bit"),
                (Width::Word, "16 bit"),
                (Width::Long, "32 bit"),
            ] {
                ui.selectable_value(&mut self.format.width, width, label);
            }
            ui.separator();
            ui.selectable_value(&mut self.format.signedness, Sign::Unsigned, "Unsigned");
            ui.selectable_value(&mut self.format.signedness, Sign::Signed, "Signed");
            ui.separator();
            ui.selectable_value(&mut self.format.endian, Endian::Big, "Big endian");
            ui.selectable_value(&mut self.format.endian, Endian::Little, "Little endian");
        });
        let Some((address, len)) = self.range(probe, selected) else {
            ui.label("Use a range inside storage, up to 256 KiB.");
            return None;
        };
        ui.weak(format!("Sampling {len} bytes, including overlapping values. Leave length empty for the remaining range up to 256 KiB."));
        let initial = ui
            .horizontal_wrapped(|ui| {
                if ui.button("Start unknown").clicked() {
                    return Some(Initial::Unknown);
                }
                input(ui, "Decimal value", &mut self.value);
                let number = self.value.trim().parse().ok();
                if ui
                    .add_enabled(number.is_some(), Button::new("Start exact"))
                    .clicked()
                {
                    return number.map(Initial::Exact);
                }
                None
            })
            .inner?;
        self.offset = 0;
        Some(Action::Search(MemorySearchRequest {
            space: selected,
            address,
            len,
            format: self.format,
            initial,
        }))
    }

    fn filters(&mut self, ui: &mut Ui) -> Option<Action> {
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            for (kind, label) in [
                (Refine::Changed, "Changed"),
                (Refine::Unchanged, "Unchanged"),
                (Refine::Increased, "Increased"),
                (Refine::Decreased, "Decreased"),
            ] {
                if ui.button(label).clicked() {
                    action = Some(Action::Refine(kind));
                }
            }
            ComboBox::from_id_salt("comparison")
                .selected_text(comparison(self.comparison))
                .show_ui(ui, |ui| {
                    for op in [
                        Compare::Equal,
                        Compare::NotEqual,
                        Compare::Less,
                        Compare::LessOrEqual,
                        Compare::Greater,
                        Compare::GreaterOrEqual,
                    ] {
                        ui.selectable_value(&mut self.comparison, op, comparison(op));
                    }
                });
            input(ui, "Decimal value", &mut self.value);
            let number = self.value.trim().parse().ok();
            if ui
                .add_enabled(number.is_some(), Button::new("Filter"))
                .clicked()
            {
                action = number.map(|n| Action::Refine(Refine::Value(self.comparison, n)));
            }
            if ui.button("New search").clicked() {
                action = Some(Action::ClearSearch);
            }
        });
        if action.is_some() {
            self.offset = 0;
        }
        action
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        probe: &dyn Probe,
        running: bool,
        offset: usize,
        page: Option<&MemorySearchPage>,
        watched: &[(super::watch_list::Target, Option<i64>)],
    ) -> Option<Action> {
        let action = self.results(ui, probe, running, offset, page);
        let watch = self.watch.show(ui, probe, running, watched);
        action.or(watch)
    }

    /// What the RAM watch list needs the next snapshot to read.
    pub(super) fn watch_targets(&self) -> Vec<super::watch_list::Target> {
        self.watch.targets()
    }

    fn results(
        &mut self,
        ui: &mut Ui,
        probe: &dyn Probe,
        running: bool,
        offset: usize,
        page: Option<&MemorySearchPage>,
    ) -> Option<Action> {
        ui.heading("Memory search");
        let Some(page) = page else {
            self.offset = 0;
            if running {
                ui.label("Pause to take the first sample.");
            }
            return ui
                .add_enabled_ui(!running, |ui| self.setup(ui, probe))
                .inner;
        };
        let summary = &page.summary;
        ui.label(format!(
            "{} · {} matches · {} bit · {:?} · {:?} endian · sampled at tick {}",
            storage(probe, summary.space),
            summary.total,
            summary.format.width.bytes() * 8,
            summary.format.signedness,
            summary.format.endian,
            summary.cut.edge
        ));
        ui.weak("Compare with the last sample. Pause and refine before freezing a result.");
        let mut action = ui.add_enabled_ui(!running, |ui| self.filters(ui)).inner;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(offset > 0, Button::new("Previous"))
                .clicked()
            {
                self.offset = offset.saturating_sub(PAGE);
            }
            if ui
                .add_enabled(offset + PAGE < summary.total, Button::new("Next"))
                .clicked()
            {
                self.offset = offset + PAGE;
            }
            if summary.total > 0 {
                ui.label(format!(
                    "{}–{} of {}",
                    offset + 1,
                    offset + page.rows.len(),
                    summary.total
                ));
            }
        });
        let mut watched = None;
        let editable = probe.editable_spaces().contains(&summary.space);
        egui::Grid::new("search matches")
            .striped(true)
            .show(ui, |ui| {
                for row in &page.rows {
                    let digits = space_digits(probe, summary.space, row.address);
                    ui.monospace(format!("${:0digits$X}", row.address));
                    ui.monospace(row.value.to_string());
                    let freeze = ui.add_enabled(!running && editable, Button::new("Freeze"));
                    ui.ctx().accesskit_node_builder(freeze.id, |node| {
                        node.set_label(format!("Freeze ${:0digits$X}", row.address));
                    });
                    if freeze.clicked() {
                        action = Some(Action::FreezeResult(summary.revision.clone(), row.address));
                    }
                    let watch = ui.button("Watch");
                    ui.ctx().accesskit_node_builder(watch.id, |node| {
                        node.set_label(format!("Watch ${:0digits$X}", row.address));
                    });
                    if watch.clicked() {
                        watched = Some(row.address);
                    }
                    ui.end_row();
                }
            });
        if let Some(address) = watched {
            self.watch
                .add(probe, summary.space, address, summary.format, String::new());
        }
        action
    }
}
