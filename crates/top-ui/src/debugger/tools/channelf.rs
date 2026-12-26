// SPDX-License-Identifier: MPL-2.0
//! Channel F panels. Only the visible panel requests its snapshot. The
//! workspace owns breakpoints, including the three kinds of cycle stop.

use egui::{
    Color32, ColorImage, DragValue, Grid, Rect, RichText, StrokeKind, TextureHandle,
    TextureOptions, Ui, vec2,
};
use top_host_api::{
    AddressSpace, CHANNELF_PORTS, CHANNELF_ROMC, CHANNELF_SCRATCH, ChannelFCommand, ChannelFDriver,
    ChannelFPorts, ChannelFProcessor, ChannelFTrace, ChannelFVideo, FamilyCommand,
    WorkspaceCommand, channelf_watch,
};
use top_i18n::t;

use super::Command;

#[derive(Default)]
pub(super) struct Viewer {
    scratch: u8,
    state: u8,
    port: u8,
    raw: bool,
    x: u8,
    y: u8,
    picture: Option<TextureHandle>,
    shown: Box<[u8]>,
    shown_raw: bool,
}

fn driver(source: ChannelFDriver) -> String {
    match source {
        ChannelFDriver::Cpu => "3850".into(),
        ChannelFDriver::Psu(page) => format!("3851 @{:04X}", u16::from(page) << 10),
        ChannelFDriver::Smi => "3853".into(),
        ChannelFDriver::Undriven => t!("debug-channelf-undriven"),
        ChannelFDriver::Conflict => t!("debug-channelf-conflict"),
    }
}

fn word(value: Option<u16>) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{v:04X}"))
}

fn watch(
    ui: &mut Ui,
    space: AddressSpace,
    value: &mut u8,
    max: u8,
    label: String,
) -> Option<Command> {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        ui.add(
            DragValue::new(value)
                .range(0..=max)
                .hexadecimal(2, false, true),
        );
        ui.button(t!("debug-channelf-add-stop"))
            .clicked()
            .then(|| Command::SetRule(channelf_watch(space, *value)))
    })
    .inner
}

fn trace_command(command: ChannelFCommand) -> Command {
    Command::Workspace(WorkspaceCommand::Family(FamilyCommand::ChannelF(command)))
}

impl Viewer {
    pub(super) fn processor(&mut self, ui: &mut Ui, view: &ChannelFProcessor) -> Option<Command> {
        ui.monospace(format!(
            "A {:02X}   ISAR {:02X}   W {:05b}  (ICB OV Z C S)",
            view.a, view.isar, view.w
        ));
        if let Some((source, pc)) = view.fetch {
            ui.monospace(format!("PC0 {pc:04X}  ←  {}", driver(source)));
        } else {
            ui.label(t!("debug-channelf-no-fetch"));
        }
        if view.divergent() {
            ui.colored_label(ui.visuals().warn_fg_color, t!("debug-channelf-divergent"));
        }
        Grid::new("channelf devices").striped(true).show(ui, |ui| {
            ui.strong(t!("debug-channelf-device"));
            for name in ["PC0", "PC1", "DC0", "DC1"] {
                ui.strong(name);
            }
            ui.end_row();
            for r in &view.devices {
                ui.monospace(driver(r.device));
                for value in [Some(r.pc0), Some(r.pc1), Some(r.dc0), r.dc1] {
                    ui.monospace(word(value));
                }
                ui.end_row();
            }
        });
        ui.separator();
        ui.strong(t!("debug-channelf-scratch"));
        Grid::new("channelf scratch").striped(true).show(ui, |ui| {
            for (row, bytes) in view.scratchpad.chunks_exact(8).enumerate() {
                ui.strong(format!("{:02X}", row * 8));
                for (column, byte) in bytes.iter().enumerate() {
                    let index = row * 8 + column;
                    let mut text = RichText::new(format!("{byte:02X}")).monospace();
                    if usize::from(view.isar) == index {
                        text = text.background_color(ui.visuals().selection.bg_fill);
                    }
                    if ui
                        .selectable_label(usize::from(self.scratch) == index, text)
                        .clicked()
                    {
                        self.scratch = u8::try_from(index).unwrap_or_default();
                    }
                }
                ui.end_row();
            }
        });
        for (pair, bytes) in ["H", "K", "Q"]
            .into_iter()
            .zip(view.scratchpad[10..16].chunks_exact(2))
        {
            ui.monospace(format!(
                "{pair} {:02X}{:02X}    {pair}U {:02X}   {pair}L {:02X}",
                bytes[0], bytes[1], bytes[0], bytes[1]
            ));
        }
        ui.monospace(format!("J {:02X}", view.scratchpad[9]));
        watch(
            ui,
            CHANNELF_SCRATCH,
            &mut self.scratch,
            63,
            t!("debug-channelf-watch-scratch"),
        )
    }

    pub(super) fn romc(&mut self, ui: &mut Ui, view: &ChannelFTrace) -> Option<Command> {
        let control = ui
            .horizontal_wrapped(|ui| {
                let mut on = view.recording;
                if ui.checkbox(&mut on, t!("debug-channelf-record")).changed() {
                    return Some(trace_command(ChannelFCommand::Record(on)));
                }
                ui.button(t!("debug-channelf-clear"))
                    .clicked()
                    .then(|| trace_command(ChannelFCommand::Clear))
            })
            .inner;
        let rule = watch(
            ui,
            CHANNELF_ROMC,
            &mut self.state,
            31,
            t!("debug-channelf-watch-romc"),
        );
        ui.separator();
        ui.label(t!("debug-channelf-recent"));
        Grid::new("channelf trace").striped(true).show(ui, |ui| {
            for name in ["Φ", "ΔΦ", "ROMC", "DB", "PC0"] {
                ui.strong(name);
            }
            ui.strong(t!("debug-channelf-device"));
            ui.end_row();
            for cycle in view.cycles.iter().rev() {
                ui.monospace(cycle.end_phi.to_string());
                ui.monospace(cycle.length.to_string());
                ui.monospace(format!("{:02X}", cycle.romc));
                ui.monospace(format!("{:02X}", cycle.data));
                ui.monospace(word(cycle.pc0));
                ui.monospace(driver(cycle.driver));
                ui.end_row();
            }
        });
        control.or(rule)
    }

    pub(super) fn ports(&mut self, ui: &mut Ui, view: &ChannelFPorts) -> Option<Command> {
        Grid::new("channelf ports").striped(true).show(ui, |ui| {
            ui.strong("I/O");
            ui.strong(t!("debug-channelf-latch"));
            ui.strong(t!("debug-channelf-read"));
            ui.end_row();
            for (i, port) in [0, 1, 4, 5].into_iter().enumerate() {
                ui.monospace(port.to_string());
                ui.monospace(format!("{:02X}", view.latches[i]));
                ui.monospace(format!("{:02X}", view.reads[i]));
                ui.end_row();
            }
        });
        let rule = watch(
            ui,
            CHANNELF_PORTS,
            &mut self.port,
            255,
            t!("debug-channelf-watch-port"),
        );
        ui.separator();
        ui.label(if view.gated {
            t!("debug-channelf-gated")
        } else {
            t!("debug-channelf-enabled")
        });
        ui.label(t!("debug-channelf-buttons"));
        ui.monospace(format!(
            "{:05b}    RESET START HOLD MODE TIME",
            view.buttons
        ));
        ui.label(t!("debug-channelf-switches"));
        ui.monospace(format!("P1  {:08b}    P4  {:08b}", view.right, view.left));
        ui.separator();
        let tap = ["—", "2V", "4V", "8V ∧ 32V"][usize::from(view.select & 3)];
        ui.strong(t!("debug-channelf-tone"));
        ui.monospace(format!(
            "P5[7:6] {:02b}   {tap}   → {}",
            view.select,
            u8::from(view.level)
        ));
        ui.label(t!(
            "debug-channelf-decay",
            charge = format!("{:08X}", view.charge),
            output = view.output
        ));
        rule
    }

    fn update_picture(&mut self, ui: &Ui, view: &ChannelFVideo) {
        // The palette cells are part of the stored picture. A change to
        // either column also invalidates the resolved colours.
        if self.shown_raw == self.raw && self.shown == view.cells {
            return;
        }
        self.shown.clone_from(&view.cells);
        self.shown_raw = self.raw;
        let pixels = if self.raw {
            view.cells
                .iter()
                .map(|&v| Color32::from_gray((v & 3) * 85))
                .collect()
        } else {
            view.rgb
                .iter()
                .map(|&[r, g, b]| Color32::from_rgb(r, g, b))
                .collect()
        };
        let image = ColorImage::new([128, 64], pixels);
        let options = TextureOptions::NEAREST;
        if let Some(texture) = &mut self.picture {
            texture.set(image, options);
        } else {
            self.picture = Some(ui.ctx().load_texture("Channel F", image, options));
        }
    }

    pub(super) fn video(&mut self, ui: &mut Ui, view: &ChannelFVideo) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.raw, false, t!("debug-channelf-colour"));
            ui.selectable_value(&mut self.raw, true, t!("debug-channelf-raw"));
        });
        self.update_picture(ui, view);
        if let Some(texture) = &self.picture {
            let scale = (ui.available_width() / 128.).clamp(1., 6.);
            let size = vec2(128., 64.) * scale;
            let response =
                ui.add(egui::Image::new((texture.id(), size)).alt_text(t!("debug-channelf-video")));
            let point = |x: usize, y: usize| {
                let x = u16::try_from(x).unwrap_or_default();
                let y = u16::try_from(y).unwrap_or_default();
                response.rect.min + vec2(f32::from(x), f32::from(y)) * scale
            };
            let window = Rect::from_min_max(
                point(view.columns.start, view.rows.start),
                point(view.columns.end, view.rows.end),
            );
            ui.painter()
                .rect_stroke(window, 0., (1., Color32::YELLOW), StrokeKind::Inside);
            if let Some(pos) = response.hover_pos() {
                let relative = (pos - response.rect.min) / scale;
                self.x = (0..127)
                    .find(|&x| f32::from(x + 1) > relative.x)
                    .unwrap_or(127);
                self.y = (0..63)
                    .find(|&y| f32::from(y + 1) > relative.y)
                    .unwrap_or(63);
            }
        }
        ui.label(t!(
            "debug-channelf-window",
            x = view.columns.start,
            x_end = view.columns.end - 1,
            y = view.rows.start,
            y_end = view.rows.end - 1
        ));
        ui.horizontal_wrapped(|ui| {
            ui.add(DragValue::new(&mut self.x).prefix("X ").range(0..=127));
            ui.add(DragValue::new(&mut self.y).prefix("Y ").range(0..=63));
            let row = usize::from(self.y);
            let cell = view.cells[row * 128 + usize::from(self.x)];
            let [a, b] = view.palette[row];
            ui.monospace(format!("= {cell:02b}    125[1] {a}   126[1] {b}"));
        });
        ui.separator();
        ui.label(t!(
            "debug-channelf-counters",
            line = view.line,
            row = view.row
        ));
        ui.monospace(format!("Φ {}    ΔΦ {}", view.phi, view.cycle_phi));
        let (x, y, colour) = view.write;
        ui.label(if view.strobe {
            t!("debug-channelf-strobe")
        } else if view.pending {
            t!("debug-channelf-pending")
        } else {
            t!("debug-channelf-idle")
        });
        ui.monospace(format!("X {x}   Y {y}   P1[7:6] {colour:02b}"));
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;
    use top_core::channelf::{Firmware, Model};
    use top_host_api::{ChannelFDriver, ChannelFProbeExt};
    use top_session::channelf::{ChannelFBoot, ChannelFSession};

    use super::super::{Panel, panels};
    use super::*;

    #[test]
    fn channelf_panels_paint_snapshots_without_emitting_commands() {
        let session = ChannelFSession::boot(
            ChannelFBoot {
                model: Model::FirstNtsc,
                firmware: Firmware::authored(&[0x90, 0xff]),
                cartridge: None,
            },
            NonZeroU64::MIN,
        )
        .unwrap();
        let offered = panels(&session);
        for panel in [
            Panel::ChannelFProcessor,
            Panel::ChannelFRomc,
            Panel::ChannelFVideo,
            Panel::ChannelFPorts,
        ] {
            assert!(offered.contains(&panel));
        }
        let mut processor = session.channelf_processor();
        processor.devices[1].pc0 = 0x401;
        assert!(processor.divergent());
        let mut trace = session.channelf_trace();
        trace.cycles = Box::new([top_host_api::ChannelFCycle {
            end_phi: 14,
            length: 4,
            romc: 0,
            data: 0x90,
            driver: ChannelFDriver::Psu(0),
            pc0: Some(0),
        }]);
        let context = egui::Context::default();
        let mut viewer = Viewer::default();
        for raw in [false, true] {
            viewer.raw = raw;
            let mut output = context.run_ui(egui::RawInput::default(), |ui| {
                assert_eq!(viewer.processor(ui, &processor), None);
                assert_eq!(viewer.romc(ui, &trace), None);
                assert_eq!(viewer.ports(ui, &session.channelf_ports()), None);
                viewer.video(ui, &session.channelf_video());
            });
            assert!(!output.shapes.is_empty());
            output.textures_delta.clear();
        }
    }
}
