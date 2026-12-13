// SPDX-License-Identifier: MPL-2.0
use crate::ListFocus;
use egui::{Button, CollapsingHeader, ScrollArea, TextEdit, TextStyle, Ui};
use std::collections::BTreeMap;
use top_host_api::{DebugCpu, observe};
use top_probe::{listing::Cpu, symbols::Symbols};

#[derive(Default)]
pub(super) struct Browser {
    symbols: BTreeMap<Cpu, Vec<Row>>,
    matches: Vec<usize>,
    query: String,
    cpu: Option<Cpu>,
    focus: ListFocus<usize>,
    selected: Option<usize>,
}

struct Row {
    address: u32,
    name: String,
    origin: String,
    note: Option<&'static str>,
}

pub(super) enum Action {
    Listing(u32),
    Breakpoint(u32),
    Memory(u32),
}

impl Browser {
    pub fn new(symbols: &Symbols) -> Self {
        let symbols = [Cpu::M68k, Cpu::Z80]
            .into_iter()
            .map(|cpu| {
                let rows = symbols
                    .entries(cpu)
                    .map(|entry| Row {
                        address: entry.address,
                        name: entry.name.to_owned(),
                        origin: entry.origin.to_owned(),
                        note: entry.note,
                    })
                    .collect();
                (cpu, rows)
            })
            .collect();
        Self {
            symbols,
            ..Self::default()
        }
    }

    fn filter(&mut self, cpu: Cpu) {
        self.cpu = Some(cpu);
        self.focus = ListFocus::default();
        self.selected = None;
        let query = self.query.trim();
        let address_query = query
            .strip_prefix('$')
            .or_else(|| query.strip_prefix("0x"))
            .unwrap_or(query);
        let address = u32::from_str_radix(address_query, 16).ok();
        // Catalog indices serve as both the filtered rows and stable list keys.
        self.matches.clear();
        self.matches.extend(
            self.symbols[&cpu]
                .iter()
                .enumerate()
                .filter_map(|(index, entry)| {
                    (address == Some(entry.address)
                        || includes(&entry.name, query)
                        || includes(&entry.origin, query))
                    .then_some(index)
                }),
        );
    }

    pub fn show(&mut self, ui: &mut Ui, cpu: &DebugCpu) -> Option<Action> {
        let kind = match u16::try_from(cpu.source.0).ok()? {
            observe::SOURCE_M68000 => Cpu::M68k,
            observe::SOURCE_Z80 => Cpu::Z80,
            _ => return None,
        };
        if self.symbols.get(&kind)?.is_empty() {
            return None;
        }
        let digits = cpu.address_digits;
        CollapsingHeader::new("Symbols")
            .id_salt("symbol browser")
            .show(ui, |ui| {
                let search = ui.add(
                    TextEdit::singleline(&mut self.query)
                        .hint_text("Name, address, or file")
                        .desired_width(240.),
                );
                ui.ctx()
                    .accesskit_node_builder(search.id, |node| node.set_label("Search symbols"));
                if search.changed() || self.cpu != Some(kind) {
                    self.filter(kind);
                }
                if self.matches.is_empty() {
                    ui.label("No matching symbols.");
                    return None;
                }
                let rows = &self.symbols[&kind];
                let height = ui.text_style_height(&TextStyle::Monospace);
                let area = ScrollArea::vertical()
                    .id_salt(kind.to_string())
                    .max_height(172.);
                self.focus
                    .show_rows(ui, area, &self.matches, height, true, |ui, &index, _, _| {
                        let entry = &rows[index];
                        let note = entry
                            .note
                            .map_or_else(String::new, |note| format!(" · {note}"));
                        let label = format!(
                            "${:0digits$X}  {}  ·  {}{note}",
                            entry.address, entry.name, entry.origin
                        );
                        let button = ui.add(
                            Button::selectable(
                                self.selected == Some(index),
                                super::mono(ui, &label),
                            )
                            .truncate()
                            .frame_when_inactive(false)
                            .min_size(egui::vec2(ui.available_width(), height)),
                        );
                        ui.ctx().accesskit_node_builder(button.id, |node| {
                            node.set_label(label.as_str());
                        });
                        if button.clicked() {
                            self.selected = Some(index);
                        }
                        button.on_hover_text(label)
                    });
                let entry = rows.get(self.selected?)?;
                let available = entry.address <= if kind == Cpu::Z80 { 0xffff } else { 0xff_ffff };
                ui.horizontal_wrapped(|ui| {
                    if !available {
                        ui.disable();
                    }
                    let mut action = None;
                    for (label, target) in [
                        ("Jump to listing", Action::Listing(entry.address)),
                        ("Set breakpoint", Action::Breakpoint(entry.address)),
                        ("Open in memory", Action::Memory(entry.address)),
                    ] {
                        let button = ui.button(label);
                        ui.ctx().accesskit_node_builder(button.id, |node| {
                            node.set_label(format!("{label} for {}", entry.name));
                        });
                        if button.clicked() {
                            action = Some(target);
                        }
                    }
                    action
                })
                .inner
            })
            .body_returned
            .flatten()
    }
}

fn includes(text: &str, query: &str) -> bool {
    query.is_empty()
        || text
            .as_bytes()
            .windows(query.len())
            .any(|candidate| candidate.eq_ignore_ascii_case(query.as_bytes()))
}
