// SPDX-License-Identifier: MPL-2.0
//! Reusable panels for the passive 3DO system debugger.

use egui::{Grid, ScrollArea, Ui};
use top_host_api::{
    TdoCdRecord, TdoCdView, TdoNvramBlock, TdoNvramStatus, TdoNvramView, TdoPbusPacket,
    TdoPbusView, TdoRasterStamp, TdoSystemEvent, TdoTimelineView,
};

/// Draw the view for the selected panel and use `requested_field` when
/// requesting the next timeline snapshot.
#[derive(Default)]
pub struct TdoSystemPanels {
    field: Option<u64>,
}

impl TdoSystemPanels {
    #[must_use]
    pub const fn requested_field(&self) -> Option<u64> {
        self.field
    }

    pub fn timeline(&mut self, ui: &mut Ui, view: &TdoTimelineView) {
        ui.horizontal(|ui| {
            ui.label(format!("Field {}", view.field));
            if ui
                .add_enabled(
                    view.field > view.oldest_field,
                    egui::Button::new("Previous"),
                )
                .clicked()
            {
                self.field = Some(view.field.saturating_sub(1));
            }
            if ui
                .add_enabled(view.field < view.latest_field, egui::Button::new("Next"))
                .clicked()
            {
                self.field = Some(view.field.saturating_add(1));
            }
            if ui
                .selectable_label(self.field.is_none(), "Follow current")
                .clicked()
            {
                self.field = None;
            }
        });
        dropped(ui, view.dropped);
        for span in &view.cel_busy {
            let start = span.start.map_or_else(|| "Earlier".to_owned(), coordinate);
            let end = span.end.map_or_else(|| "Continues".to_owned(), coordinate);
            ui.monospace(format!("CEL busy  {start}  →  {end}"));
        }
        if view.events.is_empty() {
            ui.weak("No events captured for this field.");
        }
        ui.weak("Tick / line / dot");
        let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
        ScrollArea::vertical().id_salt("tdo_timeline").show_rows(
            ui,
            row_height,
            view.events.len(),
            |ui, rows| {
                Grid::new("tdo_event_rows").striped(true).show(ui, |ui| {
                    for row in view.events.get(rows).into_iter().flatten() {
                        ui.monospace(coordinate(row.stamp));
                        ui.monospace(event_label(row.event));
                        ui.end_row();
                    }
                });
            },
        );
    }

    pub fn cd(ui: &mut Ui, view: &TdoCdView) {
        dropped(ui, view.dropped);
        if view.opera_truncated {
            ui.weak("OperaFS lookup reached its limit. Some paths may be missing.");
        }
        if view.entries.is_empty() {
            ui.weak("Run or step with capture enabled to see MEI activity.");
        }
        ScrollArea::vertical().id_salt("tdo_cd").show(ui, |ui| {
            Grid::new("tdo_cd_rows").striped(true).show(ui, |ui| {
                ui.label("Tick / line / dot");
                ui.label("MEI activity");
                ui.end_row();
                for entry in &view.entries {
                    ui.monospace(coordinate(entry.stamp));
                    match &entry.record {
                        TdoCdRecord::Command(packet) => {
                            ui.monospace(format!(
                                "Command  {}",
                                hex_bytes(&packet.bytes, usize::from(packet.len))
                            ));
                        }
                        TdoCdRecord::Response(packet) => {
                            ui.monospace(format!(
                                "Response  {}",
                                hex_bytes(&packet.bytes, usize::from(packet.len))
                            ));
                        }
                        TdoCdRecord::Sector {
                            lba,
                            msf: (minute, second, frame),
                            speed,
                            paths,
                        } => {
                            let lba = lba.map_or_else(
                                || "Pregap".to_owned(),
                                |value| format!("LBA {value}"),
                            );
                            ui.vertical(|ui| {
                                ui.monospace(format!(
                                    "{lba}  {minute:02}:{second:02}:{frame:02}  {speed}×"
                                ));
                                if paths.is_empty() {
                                    ui.weak("Unmapped");
                                }
                                for hit in paths {
                                    let uncertain = if hit.interleaved {
                                        " (interleaved, uncertain)"
                                    } else {
                                        ""
                                    };
                                    ui.label(format!(
                                        "{}  {:?}  +{:#x}  {} B  copy {}{uncertain}",
                                        hit.path,
                                        hit.role,
                                        hit.logical_offset,
                                        hit.bytes,
                                        hit.avatar + 1
                                    ));
                                }
                            });
                        }
                    }
                    ui.end_row();
                }
            });
        });
    }

    pub fn control_port(ui: &mut Ui, view: &TdoPbusView) {
        let phase = match view.next_edge {
            Some(tick) if view.load_pending => format!("Load at tick {tick}"),
            Some(tick) => format!("Shift at tick {tick}"),
            None => "Idle".to_owned(),
        };
        ui.label(format!(
            "{phase}   {} bits shifted   input bit {}",
            view.bits_shifted, view.incoming_bit
        ));
        ui.monospace(format!("Shift word  {:032b}", view.shift_word));
        ui.monospace(format!("Outgoing  {:08X?}", view.outgoing));
        ScrollArea::vertical().id_salt("tdo_pbus").show(ui, |ui| {
            Grid::new("tdo_pbus_slots").striped(true).show(ui, |ui| {
                for heading in ["Slot", "Live input", "Latched input", "Output command"] {
                    ui.label(heading);
                }
                ui.end_row();
                for (index, slot) in view.slots.iter().enumerate() {
                    ui.label((index + 1).to_string());
                    ui.monospace(pbus_packet(slot.live));
                    ui.monospace(pbus_packet(slot.latched));
                    ui.monospace(
                        slot.command
                            .map_or_else(|| "—".to_owned(), |command| format!("{command:#08x}")),
                    );
                    ui.end_row();
                    if slot
                        .gun_target
                        .or(slot.gun_armed)
                        .or(slot.gun_hit)
                        .is_some()
                    {
                        ui.label("");
                        ui.label(format!("Aim counter {}", counter(slot.gun_target)));
                        ui.label(format!(
                            "Armed {}  Hit {}",
                            counter(slot.gun_armed),
                            counter(slot.gun_hit)
                        ));
                        ui.label("");
                        ui.end_row();
                    }
                }
            });
        });
    }

    pub fn nvram(ui: &mut Ui, view: &TdoNvramView) {
        match view.status {
            TdoNvramStatus::Unformatted => {
                ui.label("No LinkedMem volume found.");
                return;
            }
            TdoNvramStatus::Corrupt => {
                ui.label("Damaged LinkedMem volume. Showing the readable entries.");
            }
            TdoNvramStatus::Valid => {}
        }
        if !view.label.is_empty() {
            ui.heading(&view.label);
        }
        if let (Some(free), Some(used)) = (view.free_bytes, view.used_bytes) {
            ui.label(format!(
                "{free} B free  ·  {used} B used, including metadata"
            ));
        }
        ScrollArea::vertical().id_salt("tdo_nvram").show(ui, |ui| {
            if let Some(anchor) = view.anchor {
                ui.monospace(block("Anchor", anchor));
            }
            for &free in &view.free {
                ui.monospace(block("Free", free));
            }
            if view.files.is_empty() {
                ui.weak("No file entries.");
            }
            Grid::new("tdo_nvram_files").striped(true).show(ui, |ui| {
                for file in &view.files {
                    ui.label(&file.name);
                    ui.label(format!("{} B", file.byte_len));
                    ui.monospace(format!(
                        "Block {:04X}  Data {:04X}",
                        file.block.offset, file.data_offset
                    ));
                    ui.end_row();
                }
            });
        });
    }
}

fn coordinate(stamp: TdoRasterStamp) -> String {
    format!("{:>12}   {:>3} / {:>3}", stamp.tick, stamp.line, stamp.dot)
}

fn event_label(event: TdoSystemEvent) -> String {
    match event {
        TdoSystemEvent::FieldStart => "Field start".to_owned(),
        TdoSystemEvent::VBlank(true) => "VBlank start".to_owned(),
        TdoSystemEvent::VBlank(false) => "VBlank end".to_owned(),
        TdoSystemEvent::Interrupts { before, after } => {
            format!(
                "CLIO pending  INT0 {:08X} → {:08X}  INT1 {:08X} → {:08X}",
                before[0], after[0], before[1], after[1]
            )
        }
        TdoSystemEvent::Vint(channel) => format!("VINT{channel}"),
        TdoSystemEvent::Fiq {
            asserted,
            visible_at,
        } => {
            let edge = if asserted { "asserted" } else { "released" };
            format!("nFIQ {edge}, visible at {visible_at}")
        }
        TdoSystemEvent::CelBusy(true) => "CEL busy".to_owned(),
        TdoSystemEvent::CelBusy(false) => "CEL idle".to_owned(),
        TdoSystemEvent::Transfer {
            source,
            kind,
            address,
            data,
        } => format!("{source:?}  {kind:?}  {address:08X}  {data:08X}"),
        TdoSystemEvent::MeiCommand(packet) => format!(
            "MEI command  {}",
            hex_bytes(&packet.bytes, usize::from(packet.len))
        ),
        TdoSystemEvent::MeiResponse(packet) => format!(
            "MEI response  {}",
            hex_bytes(&packet.bytes, usize::from(packet.len))
        ),
        TdoSystemEvent::MeiSector { frame, .. } => format!("MEI sector  frame {frame}"),
    }
}

fn dropped(ui: &mut Ui, count: u64) {
    if count > 0 {
        ui.weak(format!("{count} older events discarded."));
    }
}

fn hex_bytes(bytes: &[u8], len: usize) -> String {
    bytes
        .iter()
        .take(len)
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn pbus_packet(packet: TdoPbusPacket) -> String {
    format!(
        "{:?}  {}",
        packet.device,
        hex_bytes(&packet.bytes, packet.len)
    )
}

fn counter(value: Option<u32>) -> String {
    value.map_or_else(|| "—".to_owned(), |counter| counter.to_string())
}

fn block(kind: &str, block: TdoNvramBlock) -> String {
    format!(
        "{kind}  {:04X}  {} B  ← {:04X}  → {:04X}",
        block.offset, block.bytes, block.previous, block.next
    )
}
