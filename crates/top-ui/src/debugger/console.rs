// SPDX-License-Identifier: MPL-2.0

use super::{Command, View};
use egui::{Label, RichText, Role, ScrollArea, TextStyle, Ui, Window, accesskit::Live};
use std::fmt::Write as _;
use top_host_api::{ConsoleLine, ConsoleView, Probe};

impl View {
    #[must_use]
    pub fn console_open(&self) -> bool {
        self.console.as_ref().is_some_and(|console| console.enabled)
    }

    #[must_use]
    pub fn show_console(&self, ui: &Ui) -> Option<Command> {
        let console = self.console.as_ref().filter(|console| console.enabled)?;
        let mut open = true;
        let mut clear = false;
        Window::new("Console")
            .id(egui::Id::unique("kdebug console"))
            .open(&mut open)
            .fade_in(false)
            .fade_out(false)
            .default_size([560., 250.])
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    let has_output = !console.lines.is_empty() || console.dropped != 0;
                    if ui
                        .add_enabled(has_output, egui::Button::new("Copy all"))
                        .clicked()
                    {
                        ui.ctx().copy_text(copy_all(console));
                    }
                    clear = ui
                        .add_enabled(has_output, egui::Button::new("Clear"))
                        .clicked();
                });
                if console.dropped != 0 {
                    let dropped = ui.weak(dropped_text(console));
                    ui.ctx()
                        .accesskit_node_builder(dropped.id, |node| node.set_live(Live::Polite));
                }
                ui.separator();
                if console.lines.is_empty() {
                    ui.weak("Waiting for KDebug output.");
                }
                ui.scope(|ui| {
                    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                        node.set_role(Role::Group);
                        node.set_label("KDebug output with MD tick timestamps");
                    });
                    ScrollArea::both()
                        .stick_to_bottom(true)
                        .auto_shrink(false)
                        .show_rows(
                            ui,
                            ui.text_style_height(&TextStyle::Monospace),
                            console.lines.len(),
                            |ui, rows| {
                                for line in &console.lines[rows] {
                                    ui.add(
                                        Label::new(RichText::new(line_text(line)).monospace())
                                            .extend(),
                                    );
                                }
                            },
                        );
                });
            });
        if open {
            clear.then_some(Command::ClearKDebugConsole)
        } else {
            Some(Command::SetKDebugConsole(false))
        }
    }
}

pub(super) fn toggle(ui: &mut Ui, probe: &dyn Probe) -> Option<Command> {
    let mut enabled = probe.kdebug_console()?.enabled;
    ui.checkbox(&mut enabled, "KDebug console")
        .changed()
        .then_some(Command::SetKDebugConsole(enabled))
}

fn line_text(line: &ConsoleLine) -> String {
    format!("[{} MD ticks] {}", line.at.edge, line.text)
}

fn dropped_text(console: &ConsoleView) -> String {
    format!("{} lines dropped", console.dropped)
}

fn copy_all(console: &ConsoleView) -> String {
    let mut text = String::new();
    if console.dropped != 0 {
        let _ = writeln!(text, "{}", dropped_text(console));
    }
    for line in console.lines.iter() {
        let _ = writeln!(text, "{}", line_text(line));
    }
    text
}
