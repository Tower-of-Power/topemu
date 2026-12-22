// SPDX-License-Identifier: MPL-2.0
//! PC-FXGA graphics accelerator inspection.

use egui::{TextureHandle, Ui};
use top_host_api::{PcfxAuroraRequest, PcfxAuroraView};
use top_i18n::t;

use super::{Command, huc6270, pcfx_events};

#[derive(Default)]
pub(super) struct Aurora {
    page: PcfxAuroraRequest,
    bank: u8,
    x: u16,
    y: u16,
    texture: Option<TextureHandle>,
}

impl Aurora {
    pub(super) const fn request(&self) -> PcfxAuroraRequest {
        self.page
    }

    pub(super) fn show(&mut self, ui: &mut Ui, view: Option<&PcfxAuroraView>) -> Option<Command> {
        use PcfxAuroraRequest::{Depth, Display, Fifo, Registers, Texture};
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.page, Registers, t!("debug-fx-registers"));
            ui.selectable_value(&mut self.page, Fifo, "FIFO");
            for buffer in 0..=1 {
                ui.selectable_value(
                    &mut self.page,
                    Display(buffer),
                    t!("debug-fxga-buffer", buffer = buffer),
                );
            }
            ui.selectable_value(&mut self.page, Depth, t!("debug-fxga-depth"));
            ui.selectable_value(&mut self.page, Texture(self.bank), t!("debug-fxga-texture"));
        });
        if matches!(self.page, Texture(_))
            && let Some(view) = view
        {
            ui.horizontal(|ui| {
                ui.label(t!("debug-fxga-bank"));
                ui.add(
                    egui::DragValue::new(&mut self.bank).range(0..=view.banks.saturating_sub(1)),
                );
                self.page = Texture(self.bank);
            });
        }
        let Some(view) = view.filter(|view| view.request == self.page) else {
            ui.weak(t!("debug-fx-reading"));
            return None;
        };
        ui.label(t!("debug-fxga-beam", line = view.line, dot = view.dot));
        ui.label(t!("debug-fxga-front", buffer = view.front));
        match self.page {
            Registers => {
                registers(ui, view);
                None
            }
            Fifo => fifo(ui, view),
            Display(_) | Depth | Texture(_) => self.image(ui, view),
        }
    }

    fn image(&mut self, ui: &mut Ui, view: &PcfxAuroraView) -> Option<Command> {
        let snapshot = view.image.as_ref()?;
        let image = &snapshot.image;
        let name = match view.request {
            PcfxAuroraRequest::Display(buffer) => format!("pcfxga-display-{buffer}"),
            PcfxAuroraRequest::Depth => {
                ui.weak(t!("debug-fxga-depth-preview"));
                "pcfxga-z-buffer".to_owned()
            }
            PcfxAuroraRequest::Texture(bank) => {
                ui.weak(t!("debug-fxga-texture-preview", bits = view.texel_bits));
                format!("pcfxga-texture-bank-{bank:02X}")
            }
            _ => return None,
        };
        self.x = self.x.min(image.width.saturating_sub(1));
        self.y = self.y.min(image.height.saturating_sub(1));
        ui.horizontal_wrapped(|ui| {
            ui.label("X");
            ui.add(egui::DragValue::new(&mut self.x).range(0..=image.width.saturating_sub(1)));
            ui.label("Y");
            ui.add(egui::DragValue::new(&mut self.y).range(0..=image.height.saturating_sub(1)));
            let offset = usize::from(self.y) * usize::from(image.width) + usize::from(self.x);
            if let Some(word) = snapshot.words.get(offset) {
                ui.monospace(format!("${word:04X}"));
            }
        });
        huc6270::image(ui, image, &mut self.texture, name)
    }
}

fn registers(ui: &mut Ui, view: &PcfxAuroraView) {
    const CAUSES: [&str; 16] = [
        "", "FSY", "OVF", "AFL", "CSE", "AEMP", "PESYNC", "CMDONE", "SPDONE", "TESYNC", "RBDONE",
        "VSY", "HSY", "VBL", "HBL", "RHIT",
    ];
    let rows = [
        (0x00, "FIFO"),
        (0x04, "AEMP / AFL"),
        (0x06, "BANK"),
        (0x08, "CMT SA"),
        (0x0a, "CMT BC"),
        (0x0c, "IRQ MASK"),
        (0x10, "IRQ STATUS"),
        (0x12, "RBD"),
        (0x14, "HBL"),
        (0x16, "VBL"),
        (0x18, "SCT HI"),
        (0x1a, "SCT LO"),
        (0x1c, "COLL 0–3"),
        (0x1e, "COLL 4–7"),
        (0x20, "SCL L"),
        (0x22, "SCL T"),
        (0x24, "SCL R"),
        (0x26, "SCL B"),
        (0x28, "STATUS"),
        (0x2a, "DIAG"),
        (0x2c, "DISPLAY"),
        (0x2e, "CONFIG"),
        (0x30, "HOLD"),
        (0x3c, "RHIT"),
        (0x42, "MEMTEST"),
    ];
    let [status, causes] = [view.registers[0x28 / 2], view.registers[0x10 / 2]];
    ui.monospace(format!(
        "MODE ${:04X}  STATUS ${status:04X}  IRQ ${causes:04X}  INT {}",
        view.mode,
        u8::from(view.irq),
    ));
    let set = CAUSES
        .into_iter()
        .enumerate()
        .filter_map(|(bit, label)| (causes & (1 << bit) != 0 && !label.is_empty()).then_some(label))
        .collect::<Vec<_>>();
    if !set.is_empty() {
        ui.monospace(set.join(" · "));
    }
    egui::Grid::new("aurora-registers")
        .striped(true)
        .show(ui, |ui| {
            for (port, name) in rows {
                ui.monospace(format!("${port:02X}"));
                ui.label(name);
                ui.monospace(format!("${:04X}", view.registers[port / 2]));
                ui.end_row();
            }
        });
    ui.collapsing(t!("debug-fxga-results"), |ui| {
        words(ui, &view.registers[0x60 / 2..], 0x60, 2);
    });
}

fn fifo(ui: &mut Ui, view: &PcfxAuroraView) -> Option<Command> {
    let used = u8::try_from(view.fifo.len()).unwrap_or_default();
    ui.label(t!("debug-fxga-fifo", used = used));
    if let Some((header, received, target)) = view.packet {
        ui.label(t!(
            "debug-fxga-packet",
            header = format!("${header:04X}"),
            received = received,
            target = target
        ));
    }
    words(ui, &view.fifo, 0, 1);
    ui.separator();
    ui.label(t!("debug-fxga-recent"));
    let command = view
        .capture
        .and_then(|on| pcfx_events::capture_controls(ui, on));
    if view.recent_commands.is_empty() {
        ui.weak(if view.capture == Some(true) {
            t!("debug-fxga-no-commands")
        } else {
            t!("debug-fxga-capture-commands")
        });
    } else {
        egui::ScrollArea::vertical()
            .id_salt("aurora-recent")
            .max_height(240.)
            .show(ui, |ui| {
                for event in &view.recent_commands {
                    ui.monospace(pcfx_events::summary(event));
                }
            });
    }
    command.map(Command::Workspace)
}

fn words(ui: &mut Ui, data: &[u16], base: usize, stride: usize) {
    egui::Grid::new(("aurora-words", base))
        .striped(true)
        .show(ui, |ui| {
            for (i, row) in data.chunks(8).enumerate() {
                ui.monospace(format!("{:02X}", base + i * 8 * stride));
                for word in row {
                    ui.monospace(format!("{word:04X}"));
                }
                ui.end_row();
            }
        });
}
