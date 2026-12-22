// SPDX-License-Identifier: MPL-2.0

use egui::{ComboBox, DragValue, Ui};
use top_core::a7800::{BoardEvent, MemoryLocation, SallyDirection};
use top_host_api::{A7800MemoryRegion as Region, LastWriter, Probe};
use top_session::a7800::debug::memory;

const PAGE: usize = 0x4000;
const REGIONS: &[Region] = &[
    Region::ConsoleRam,
    Region::RiotRam,
    Region::RiotIo,
    Region::Maria,
    Region::TiaShadow,
    Region::CartridgeRom,
    Region::CartridgeRam,
    Region::Bios,
    Region::HscRom,
    Region::HscSram,
    Region::XmRam,
];

fn label(region: Region) -> String {
    let id = match region {
        Region::ConsoleRam => "debug-a7800-ram",
        Region::RiotRam => "debug-a7800-riot-ram",
        Region::RiotIo => "debug-a7800-riot-io",
        Region::Maria => "debug-a7800-maria",
        Region::TiaShadow => "debug-a7800-tia-shadow",
        Region::CartridgeRom => "debug-a7800-cart-rom",
        Region::CartridgeRam => "debug-a7800-cart-ram",
        Region::Bios => "debug-a7800-bios",
        Region::HscRom => "debug-a7800-hsc-rom",
        Region::HscSram => "debug-a7800-hsc-sram",
        Region::XmRam => "debug-a7800-xm-ram",
    };
    top_i18n::t!(id)
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Memory,
    Trace,
    Cdl,
    Profile,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Request {
    tab: Tab,
    region: Region,
    bank: usize,
    selected: Option<usize>,
}

impl Default for Request {
    fn default() -> Self {
        Self {
            tab: Tab::Memory,
            region: Region::ConsoleRam,
            bank: 0,
            selected: None,
        }
    }
}

pub(super) struct Snapshot {
    request: Request,
    regions: Vec<(Region, usize)>,
    data: Data,
}

enum Data {
    Memory(Vec<Option<u8>>, Option<LastWriter>),
    Trace(Vec<BoardEvent>, usize),
    Cdl(memory::Cdl, usize),
    Profile(Vec<(memory::Pc, memory::ProfileRow)>, usize),
    Pending,
}

impl Request {
    pub(super) fn capture(self, probe: &dyn Probe) -> Option<Snapshot> {
        let board = probe.a7800()?;
        let trace = memory::capture(board);
        let regions: Vec<_> = REGIONS
            .iter()
            .filter_map(|&region| {
                let len = board.region_len(region)?;
                (len > 0).then_some((region, len))
            })
            .collect();
        let data = match self.tab {
            Tab::Memory => {
                let start = self.bank.saturating_mul(PAGE);
                let end = board
                    .region_len(self.region)
                    .unwrap_or(0)
                    .min(start.saturating_add(PAGE));
                let bytes = (start..end)
                    .map(|offset| board.region_byte(self.region, offset))
                    .collect();
                let writer = trace.and_then(|trace| {
                    memory::physical_writer(
                        trace,
                        board.memory_cut()?,
                        MemoryLocation {
                            region: self.region,
                            offset: self.selected?,
                        },
                    )
                });
                Data::Memory(bytes, writer)
            }
            Tab::Trace => trace.map_or(Data::Pending, |trace| {
                Data::Trace(
                    trace
                        .events()
                        .iter()
                        .filter_map(|event| match event.0 {
                            BoardEvent::CpuStrobe { .. } | BoardEvent::DmaRead { .. } => {
                                Some(event.0)
                            }
                            _ => None,
                        })
                        .collect(),
                    trace.dropped(),
                )
            }),
            Tab::Cdl => {
                memory::cdl(board).map_or(Data::Pending, |(cdl, lost)| Data::Cdl(cdl, lost))
            }
            Tab::Profile => trace.map_or(Data::Pending, |trace| {
                let mut rows: Vec<_> = memory::profile(trace).into_iter().collect();
                rows.sort_by_key(|(pc, row)| (std::cmp::Reverse(row.ticks), *pc));
                Data::Profile(rows, trace.dropped())
            }),
        };
        Some(Snapshot {
            request: self,
            regions,
            data,
        })
    }
}

#[derive(Default)]
pub(super) struct Page {
    request: Request,
    search: String,
}

impl Page {
    pub(super) const fn request(&self) -> Request {
        self.request
    }

    pub(super) fn show(&mut self, ui: &mut Ui, snapshot: &Snapshot) {
        ui.horizontal_wrapped(|ui| {
            for (tab, id) in [
                (Tab::Memory, "shell-palette-memory"),
                (Tab::Trace, "debug-a7800-trace"),
                (Tab::Cdl, "debug-a7800-cdl"),
                (Tab::Profile, "shell-debugger-profiler"),
            ] {
                ui.selectable_value(&mut self.request.tab, tab, top_i18n::t!(id));
            }
        });
        if self.request.tab != snapshot.request.tab {
            return;
        }
        match &snapshot.data {
            Data::Memory(bytes, writer) => self.show_memory(ui, snapshot, bytes, *writer),
            Data::Trace(rows, lost) => {
                loss(ui, *lost);
                let height = ui.text_style_height(&egui::TextStyle::Monospace);
                egui::ScrollArea::vertical().max_height(380.0).show_rows(
                    ui,
                    height,
                    rows.len(),
                    |ui, range| {
                        for &event in &rows[range] {
                            ui.monospace(trace_line(event));
                        }
                    },
                );
            }
            Data::Cdl(cdl, lost) => {
                loss(ui, *lost);
                ui.monospace(top_i18n::t!("debug-a7800-cdl-key"));
                let last = cdl.last_key_value().map_or(0, |(&offset, _)| offset / PAGE);
                bank(ui, &mut self.request.bank, last);
                let start = self.request.bank * PAGE;
                let rows: Vec<_> = cdl.range(start..start + PAGE).collect();
                let height = ui.text_style_height(&egui::TextStyle::Monospace);
                egui::ScrollArea::vertical().max_height(380.0).show_rows(
                    ui,
                    height,
                    rows.len(),
                    |ui, range| {
                        for &(&offset, flags) in &rows[range] {
                            ui.monospace(format!(
                                "{:02X}:{:04X}  {:02X}",
                                offset / PAGE,
                                offset % PAGE,
                                flags.bits()
                            ));
                        }
                    },
                );
            }
            Data::Profile(rows, lost) => {
                loss(ui, *lost);
                ui.monospace(top_i18n::t!("debug-a7800-profile-columns"));
                for (pc, row) in rows {
                    ui.monospace(format!(
                        "{:04X} {:>12} {:>12} {:>12}",
                        pc.address,
                        location(pc.memory),
                        row.instructions,
                        row.ticks
                    ));
                }
            }
            Data::Pending => {}
        }
    }

    fn show_memory(
        &mut self,
        ui: &mut Ui,
        snapshot: &Snapshot,
        bytes: &[Option<u8>],
        writer: Option<LastWriter>,
    ) {
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("a7800 memory region")
                .selected_text(label(self.request.region))
                .show_ui(ui, |ui| {
                    for &(region, _) in &snapshot.regions {
                        if ui
                            .selectable_value(&mut self.request.region, region, label(region))
                            .changed()
                        {
                            self.request.bank = 0;
                            self.request.selected = None;
                        }
                    }
                });
            let len = snapshot
                .regions
                .iter()
                .find_map(|&(region, len)| (region == self.request.region).then_some(len))
                .unwrap_or(0);
            let old_bank = self.request.bank;
            bank(ui, &mut self.request.bank, len.saturating_sub(1) / PAGE);
            if self.request.bank != old_bank {
                self.request.selected = None;
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .desired_width(80.0)
                    .hint_text(top_i18n::t!("debug-a7800-find-byte")),
            );
        });
        if (self.request.region, self.request.bank)
            != (snapshot.request.region, snapshot.request.bank)
        {
            return;
        }
        if self.request.selected == snapshot.request.selected
            && let Some(writer) = writer
        {
            match writer {
                LastWriter::Covered { write, .. } => {
                    ui.label(top_i18n::t!("debug-a7800-last-writer"));
                    ui.monospace(format!("SALLY  {:02X}  @{}", write.value, write.at.edge));
                }
                LastWriter::UnknownBeforeCoverage { .. } => {
                    ui.label(top_i18n::t!("debug-a7800-no-writer"));
                }
            }
        }
        let start = snapshot.request.bank * PAGE;
        let wanted = u8::from_str_radix(self.search.trim().trim_start_matches('$'), 16).ok();
        let rows: Vec<_> = bytes
            .chunks(16)
            .enumerate()
            .filter(|(_, chunk)| wanted.is_none_or(|value| chunk.contains(&Some(value))))
            .collect();
        let height = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical()
            .id_salt("a7800 hex")
            .max_height(380.0)
            .show_rows(ui, height, rows.len(), |ui, range| {
                for &(row, chunk) in &rows[range] {
                    ui.horizontal(|ui| {
                        let row_at = start + row * 16;
                        ui.monospace(format!("{row_at:05X}"));
                        for (i, &byte) in chunk.iter().enumerate() {
                            let offset = row_at + i;
                            let value =
                                byte.map_or_else(|| "--".into(), |byte| format!("{byte:02X}"));
                            if ui
                                .selectable_label(
                                    self.request.selected == Some(offset)
                                        || wanted.is_some_and(|wanted| Some(wanted) == byte),
                                    egui::RichText::new(value).monospace(),
                                )
                                .clicked()
                                && byte.is_some()
                            {
                                self.request.selected = Some(offset);
                            }
                        }
                    });
                }
            });
    }
}

fn bank(ui: &mut Ui, selected: &mut usize, last: usize) {
    *selected = (*selected).min(last);
    if last > 0 {
        ui.label(top_i18n::t!("debug-a7800-bank"));
        ui.add(
            DragValue::new(selected)
                .range(0..=last)
                .hexadecimal(2, false, true),
        );
    }
}

fn loss(ui: &mut Ui, lost: usize) {
    if lost > 0 {
        ui.label(format!("{} {lost}", top_i18n::t!("debug-a7800-dropped")));
    }
}

fn location(memory: Option<MemoryLocation>) -> String {
    memory.map_or_else(
        || "—".into(),
        |loc| {
            if loc.region == Region::CartridgeRom {
                format!("{:02X}:{:04X}", loc.offset / PAGE, loc.offset % PAGE)
            } else {
                format!("{}:{:04X}", label(loc.region), loc.offset)
            }
        },
    )
}

fn trace_line(event: BoardEvent) -> String {
    match event {
        BoardEvent::CpuStrobe {
            at,
            proposal,
            data,
            memory,
            ..
        } => {
            let access = match proposal.direction {
                SallyDirection::Read => 'R',
                SallyDirection::Write(_) => 'W',
            };
            format!(
                "{at:>12}        SALLY {access} {:04X} {data:02X}  {}",
                proposal.logical_address,
                location(memory)
            )
        }
        BoardEvent::DmaRead {
            at,
            access,
            data,
            target,
            ..
        } => {
            let ordinal = access.ordinal;
            let source = target.and_then(|target| target.memory);
            format!(
                "{at:>12} {ordinal:>6} MARIA R {:04X} {data:02X}  {}  {:?}",
                access.address,
                location(source),
                access.kind
            )
        }
        _ => String::new(),
    }
}
