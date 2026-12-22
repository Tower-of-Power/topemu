// SPDX-License-Identifier: MPL-2.0
use crate::ListFocus;
use egui::{Button, CollapsingHeader, ScrollArea, TextEdit, TextStyle, Ui};
use std::collections::BTreeMap;
use top_host_api::{AddressSpace, DebugCpu, PceCodeAddress, observe};
use top_i18n::t;
use top_probe::{listing::Cpu, symbols::Symbols};

#[derive(Default)]
pub(super) struct Browser {
    symbols: BTreeMap<Cpu, Vec<Row>>,
    /// Native CPU names indexed by debugger source.
    native: BTreeMap<u32, Vec<Row>>,
    matches: Vec<usize>,
    query: String,
    cpu: Option<Cpu>,
    native_source: Option<u32>,
    focus: ListFocus<usize>,
    selected: Option<usize>,
    a5200: bool,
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
    BreakAtLabel(String),
    Memory(AddressSpace, u32),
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

    /// Names imported from a Pocket `game.map` or `game.sym`.
    pub fn pocket(symbols: &top_probe::ngp::NgpSymbols) -> Self {
        let rows = |cpu: top_probe::ngp::Cpu| {
            symbols
                .entries(cpu)
                .map(|entry| Row {
                    address: entry.address,
                    name: entry.name.to_owned(),
                    origin: entry.origin.to_owned(),
                    note: None,
                })
                .collect()
        };
        Self {
            native: [
                (1, rows(top_probe::ngp::Cpu::Tlcs900)),
                (2, rows(top_probe::ngp::Cpu::Z80)),
            ]
            .into(),
            ..Self::default()
        }
    }

    pub fn pce(symbols: &top_probe::symbols::pce::PceSymbols) -> Self {
        let rows = symbols
            .entries()
            .iter()
            .map(|symbol| Row {
                address: symbol.address.pc(),
                name: symbol.name.clone(),
                origin: symbol.origin.clone(),
                note: None,
            })
            .collect();
        Self {
            native: [(top_host_api::PCE_CPU_SOURCE.0, rows)].into(),
            ..Self::default()
        }
    }

    pub fn a5200(symbols: &top_probe::a5200::A5200Symbols) -> Self {
        let rows = symbols
            .entries()
            .map(|symbol| Row {
                address: u32::from(symbol.place.address),
                name: if symbol.place.bank == 0 || symbol.place.image.is_some() {
                    symbol.name.into()
                } else {
                    format!("{:02X}:{}", symbol.place.bank, symbol.name)
                },
                origin: symbol.origin.into(),
                note: None,
            })
            .collect();
        Self {
            native: [(0, rows)].into(),
            a5200: true,
            ..Self::default()
        }
    }

    pub fn gba(symbols: &top_probe::symbols::gba::GbaSymbols) -> Self {
        let rows = symbols
            .entries()
            .map(|(name, address, origin)| Row {
                address,
                name: name.into(),
                origin: origin.into(),
                note: None,
            })
            .collect();
        Self {
            native: [(top_host_api::GBA_ARM.0, rows)].into(),
            ..Self::default()
        }
    }

    /// Names imported from a PC-FX program's sidecars, shown for `source`.
    pub fn v810(source: u32, symbols: &top_probe::symbols::v810::V810Symbols) -> Self {
        let rows = symbols
            .entries()
            .map(|entry| Row {
                address: entry.address,
                name: entry.name.to_owned(),
                origin: entry.origin.to_owned(),
                note: None,
            })
            .collect();
        Self {
            native: [(source, rows)].into(),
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
        if !self.native.is_empty() {
            return self.show_native(ui, cpu);
        }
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
                let available = u64::from(entry.address) <= super::last_address(cpu);
                ui.horizontal_wrapped(|ui| {
                    if !available {
                        ui.disable();
                    }
                    let mut action = None;
                    for (label, target) in [
                        ("Jump to listing", Action::Listing(entry.address)),
                        ("Set breakpoint", Action::Breakpoint(entry.address)),
                        ("Open in memory", Action::Memory(cpu.space, entry.address)),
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

impl Browser {
    fn filter_native(&mut self, cpu: &DebugCpu, pce: bool) {
        let source = cpu.source.0;
        self.native_source = Some(source);
        self.focus = ListFocus::default();
        self.selected = None;
        let query = self.query.trim();
        let address = if pce {
            super::pce_listing_address(query).map(PceCodeAddress::pc)
        } else {
            let digits = query
                .strip_prefix('$')
                .or_else(|| query.strip_prefix("0x"))
                .unwrap_or(query);
            u32::from_str_radix(digits, 16).ok()
        };
        self.matches.clear();
        self.matches
            .extend(
                self.native[&source]
                    .iter()
                    .enumerate()
                    .filter_map(|(index, entry)| {
                        (address == Some(entry.address)
                            || pce && includes(&super::listing_address(cpu, entry.address), query)
                            || includes(&entry.name, query)
                            || includes(&entry.origin, query))
                        .then_some(index)
                    }),
            );
    }

    fn show_native(&mut self, ui: &mut Ui, cpu: &DebugCpu) -> Option<Action> {
        let source = cpu.source.0;
        if self.native.get(&source).is_none_or(Vec::is_empty) {
            return None;
        }
        let pce = cpu.name == top_host_api::PCE_CPU_NAME;
        CollapsingHeader::new(if pce {
            t!("shell-debugger-pce-symbols")
        } else {
            "Symbols".into()
        })
        .id_salt("symbol browser")
        .show(ui, |ui| {
            let search = ui.add(
                TextEdit::singleline(&mut self.query)
                    .hint_text(if pce {
                        t!("shell-debugger-pce-symbol-search")
                    } else {
                        "Name, address, or file".into()
                    })
                    .desired_width(240.),
            );
            ui.ctx().accesskit_node_builder(search.id, |node| {
                node.set_label(if pce {
                    t!("shell-debugger-pce-symbol-search")
                } else {
                    "Search symbols".into()
                });
            });
            if search.changed() || self.native_source != Some(source) {
                self.filter_native(cpu, pce);
            }
            if self.matches.is_empty() {
                ui.label(if pce {
                    t!("shell-debugger-pce-symbol-empty")
                } else {
                    "No matching symbols.".into()
                });
                return None;
            }
            let rows = &self.native[&source];
            let height = ui.text_style_height(&TextStyle::Monospace);
            let area = ScrollArea::vertical()
                .id_salt(("native symbols", source))
                .max_height(172.);
            self.focus
                .show_rows(ui, area, &self.matches, height, true, |ui, &index, _, _| {
                    let entry = &rows[index];
                    let label = format!(
                        "${}  {}  ·  {}",
                        super::listing_address(cpu, entry.address),
                        entry.name,
                        entry.origin
                    );
                    let button = ui.add(
                        Button::selectable(self.selected == Some(index), super::mono(ui, &label))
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
            native_actions(ui, cpu, rows.get(self.selected?)?, pce, self.a5200)
        })
        .body_returned
        .flatten()
    }
}

fn native_actions(
    ui: &mut Ui,
    cpu: &DebugCpu,
    entry: &Row,
    pce: bool,
    a5200: bool,
) -> Option<Action> {
    let available = pce || u64::from(entry.address) <= super::last_address(cpu);
    let (space, memory) = match pce
        .then(|| PceCodeAddress::from_pc(entry.address))
        .flatten()
    {
        Some(PceCodeAddress::Physical(address)) => {
            (top_host_api::PCE_PHYSICAL_SPACE, address.physical())
        }
        Some(PceCodeAddress::Rom(offset)) => (top_host_api::PCE_CARD_SPACE, offset),
        _ => (cpu.space, entry.address),
    };
    ui.horizontal_wrapped(|ui| {
        if !available {
            ui.disable();
        }
        let mut action = None;
        for (label, target) in [
            (
                if pce {
                    t!("shell-debugger-pce-symbol-listing")
                } else {
                    "Jump to listing".into()
                },
                Action::Listing(entry.address),
            ),
            (
                if pce {
                    t!("shell-debugger-pce-symbol-break")
                } else {
                    "Set breakpoint".into()
                },
                if a5200 {
                    Action::BreakAtLabel(entry.name.clone())
                } else {
                    Action::Breakpoint(entry.address)
                },
            ),
            (
                if pce {
                    t!("shell-debugger-pce-symbol-memory")
                } else {
                    "Open in memory".into()
                },
                Action::Memory(space, memory),
            ),
        ] {
            let button = ui.button(label.as_str());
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
}

fn includes(text: &str, query: &str) -> bool {
    query.is_empty()
        || text
            .as_bytes()
            .windows(query.len())
            .any(|candidate| candidate.eq_ignore_ascii_case(query.as_bytes()))
}
