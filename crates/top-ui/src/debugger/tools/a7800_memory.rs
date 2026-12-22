// SPDX-License-Identifier: MPL-2.0

use super::a7800_disassembly;
use egui::{ComboBox, DragValue, Ui};
use top_host_api::{
    A7800Cdl, A7800MemoryAccess, A7800MemoryAddress, A7800MemoryRegion as Region,
    A7800MemoryTransfer, A7800ProfilePc, A7800ProfileRow, AddressSpace, FreezeEntry, LastWriter,
    Probe, WorkspaceCommand as Action,
};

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
    copy_dasm: bool,
    region: Region,
    bank: usize,
    selected: Option<usize>,
}

impl Default for Request {
    fn default() -> Self {
        Self {
            tab: Tab::Memory,
            copy_dasm: false,
            region: Region::ConsoleRam,
            bank: 0,
            selected: None,
        }
    }
}

pub(in crate::debugger) struct Snapshot {
    request: Request,
    regions: Vec<(Region, usize)>,
    data: Data,
    export: Option<a7800_disassembly::Result>,
}

enum Data {
    Memory(MemoryView),
    Trace(Vec<A7800MemoryTransfer>, usize),
    Cdl(A7800Cdl, usize),
    Profile(Vec<(A7800ProfilePc, A7800ProfileRow)>, usize),
    Pending,
}

struct MemoryView {
    bytes: Vec<Option<u8>>,
    writer: Option<LastWriter>,
    editor: Option<EditorView>,
}

struct EditorView {
    space: AddressSpace,
    len: usize,
    freezes: Vec<FreezeEntry>,
}

impl Request {
    pub(super) fn capture(self, probe: &dyn Probe) -> Option<Snapshot> {
        let board = probe.a7800()?;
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
                let len = board.region_len(self.region).unwrap_or(0);
                let end = len.min(start.saturating_add(PAGE));
                let bytes = (start..end)
                    .map(|offset| board.region_byte(self.region, offset))
                    .collect();
                let writer = self.selected.and_then(|offset| {
                    probe.a7800_physical_writer(A7800MemoryAddress {
                        region: self.region,
                        offset,
                    })
                });
                let editor = probe
                    .a7800_memory_edit_space(self.region)
                    .map(|space| EditorView {
                        space,
                        len,
                        freezes: probe
                            .freezes()
                            .into_iter()
                            .filter(|entry| entry.space == space)
                            .collect(),
                    });
                Data::Memory(MemoryView {
                    bytes,
                    writer,
                    editor,
                })
            }
            Tab::Trace => probe.a7800_memory_trace().map_or(Data::Pending, |trace| {
                Data::Trace(trace.rows, trace.dropped)
            }),
            Tab::Cdl => probe
                .a7800_memory_cdl()
                .map_or(Data::Pending, |(cdl, lost)| Data::Cdl(cdl, lost)),
            Tab::Profile => probe
                .a7800_memory_profile()
                .map_or(Data::Pending, |profile| {
                    Data::Profile(profile.rows, profile.dropped)
                }),
        };
        Some(Snapshot {
            request: self,
            regions,
            data,
            export: self.copy_dasm.then(|| probe.a7800_disassembly_export()),
        })
    }
}

#[derive(Default)]
pub(super) struct Page {
    request: Request,
    search: String,
    disassembly: a7800_disassembly::Controls,
    edit_bytes: String,
    freeze_len: u16,
    cdl_bank: usize,
}

impl Page {
    pub(super) const fn request(&self) -> Request {
        self.request
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        snapshot: &Snapshot,
        running: bool,
    ) -> Option<Action> {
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
        if self.request.tab != Tab::Cdl {
            self.request.copy_dasm = false;
        }
        if self.request.tab != snapshot.request.tab {
            return None;
        }
        match &snapshot.data {
            Data::Memory(view) => return self.show_memory(ui, snapshot, view, running),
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
                self.disassembly
                    .show(ui, &mut self.request.copy_dasm, snapshot.export.as_ref());
                loss(ui, *lost);
                ui.monospace(top_i18n::t!("debug-a7800-cdl-key"));
                let max_bank = cdl.last_key_value().map_or(0, |(&offset, _)| offset / PAGE);
                bank(ui, &mut self.cdl_bank, max_bank);
                let start = self.cdl_bank * PAGE;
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
        None
    }

    fn show_memory(
        &mut self,
        ui: &mut Ui,
        snapshot: &Snapshot,
        view: &MemoryView,
        running: bool,
    ) -> Option<Action> {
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
                            self.edit_bytes.clear();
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
                self.edit_bytes.clear();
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
            return None;
        }
        if self.request.selected == snapshot.request.selected
            && let Some(writer) = view.writer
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
        let action = view
            .editor
            .as_ref()
            .and_then(|editor| self.show_editor(ui, editor, running));
        let rows: Vec<_> = view
            .bytes
            .chunks(16)
            .enumerate()
            .filter(|(_, chunk)| wanted.is_none_or(|value| chunk.contains(&Some(value))))
            .collect();
        hex_rows(ui, "a7800 hex", rows.len(), None, |ui, range| {
            for &(row, chunk) in &rows[range] {
                ui.horizontal(|ui| {
                    let row_at = start + row * 16;
                    if self.request.region == Region::HscSram {
                        ui.monospace(format!("{:04X}", row_at + 0x1000));
                    } else {
                        ui.monospace(format!("{row_at:05X}"));
                    }
                    for (i, &byte) in chunk.iter().enumerate() {
                        let offset = row_at + i;
                        let value = byte.map_or_else(|| "--".into(), |byte| format!("{byte:02X}"));
                        if ui
                            .selectable_label(
                                self.request.selected == Some(offset)
                                    || wanted.is_some_and(|wanted| Some(wanted) == byte),
                                egui::RichText::new(value).monospace(),
                            )
                            .clicked()
                            && byte.is_some()
                        {
                            if self.request.selected != Some(offset) {
                                self.edit_bytes.clear();
                            }
                            self.request.selected = Some(offset);
                        }
                    }
                });
            }
        });
        action
    }

    fn show_editor(&mut self, ui: &mut Ui, editor: &EditorView, running: bool) -> Option<Action> {
        let hsc = self.request.region == Region::HscSram;
        if hsc {
            ui.heading(top_i18n::t!("debug-a7800-score-editor"));
            ui.label(top_i18n::t!("debug-a7800-score-sram"));
        }
        let selected = self.request.selected.filter(|&offset| offset < editor.len);
        if running {
            ui.label(top_i18n::t!("debug-a7800-pause-to-edit"));
        } else if selected.is_none() {
            ui.label(top_i18n::t!("debug-a7800-select-to-edit"));
        }
        let mut action = None;
        if let Some(offset) = selected {
            let at = offset as u64;
            let remaining = editor.len - offset;
            let displayed = if hsc { offset + 0x1000 } else { offset };
            ui.add_enabled_ui(!running, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.monospace(format!("{displayed:04X}"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.edit_bytes)
                            .char_limit(12288)
                            .desired_width(100.0)
                            .hint_text(top_i18n::t!("debug-a7800-edit-bytes")),
                    );
                    let data = super::inspection::bytes(&self.edit_bytes)
                        .filter(|data| data.len() <= remaining);
                    if ui
                        .add_enabled(
                            data.is_some(),
                            egui::Button::new(top_i18n::t!("debug-a7800-write-bytes")),
                        )
                        .clicked()
                        && let Some(data) = data
                    {
                        action = Some(Action::Write(editor.space, at, data));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    let max = u16::try_from(remaining).unwrap_or(u16::MAX);
                    self.freeze_len = self.freeze_len.clamp(1, max);
                    ui.label(top_i18n::t!("debug-a7800-freeze-length"));
                    ui.add(DragValue::new(&mut self.freeze_len).range(1..=max));
                    let len = u64::from(self.freeze_len);
                    let overlaps = editor.freezes.iter().any(|entry| {
                        at < entry.address + entry.bytes.len() as u64 && entry.address < at + len
                    });
                    if ui
                        .add_enabled(
                            !overlaps,
                            egui::Button::new(top_i18n::t!("debug-a7800-freeze-bytes")),
                        )
                        .clicked()
                    {
                        action = Some(Action::Freeze(editor.space, at, len));
                    }
                });
            });
        }
        for entry in &editor.freezes {
            let start = entry.address + if hsc { 0x1000 } else { 0 };
            ui.horizontal_wrapped(|ui| {
                ui.monospace(format!(
                    "{start:04X}–{:04X}",
                    start + entry.bytes.len() as u64 - 1
                ));
                if ui.button(top_i18n::t!("debug-a7800-unfreeze")).clicked() {
                    action = Some(Action::RemoveFreeze(entry.id));
                }
            });
        }
        action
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

fn location(memory: Option<A7800MemoryAddress>) -> String {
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

fn trace_line(event: A7800MemoryTransfer) -> String {
    let A7800MemoryTransfer {
        at,
        address,
        value,
        memory,
        access,
    } = event;
    let backing = location(memory);
    match access {
        A7800MemoryAccess::CpuRead | A7800MemoryAccess::CpuWrite => {
            let access = if access == A7800MemoryAccess::CpuRead {
                'R'
            } else {
                'W'
            };
            format!("{at:>12}        SALLY {access} {address:04X} {value:02X}  {backing}")
        }
        A7800MemoryAccess::MariaRead { ordinal, fetch } => {
            format!("{at:>12} {ordinal:>6} MARIA R {address:04X} {value:02X}  {backing}  {fetch:?}")
        }
    }
}

/// Virtualized memory rows shared by the device browsers.
pub(super) fn hex_rows(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    count: usize,
    jump: Option<u16>,
    show: impl FnOnce(&mut Ui, std::ops::Range<usize>),
) {
    let height = ui.spacing().interact_size.y;
    let mut area = egui::ScrollArea::vertical().id_salt(id).max_height(380.0);
    if let Some(row) = jump {
        area = area.vertical_scroll_offset(f32::from(row) * (height + ui.spacing().item_spacing.y));
    }
    area.show_rows(ui, height, count, show);
}
