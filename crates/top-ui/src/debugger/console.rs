// SPDX-License-Identifier: MPL-2.0

use super::{Command, Debugger, View};
use egui::{Label, RichText, Role, ScrollArea, TextStyle, Ui, Window, accesskit::Live};
use std::fmt::Write as _;
use top_host_api::{ConsoleLine, ConsoleView, DomainId, Probe as _};

impl Debugger {
    #[must_use]
    pub const fn console_open(&self) -> bool {
        self.console_open
    }

    /// Close the `KDebug` console window, as leaving the Developer view does.
    pub const fn close_console(&mut self) {
        self.console_open = false;
    }

    #[must_use]
    pub fn show_console(&mut self, ui: &Ui, view: &View) -> Option<Command> {
        let console = view.console.as_ref().filter(|_| self.console_open)?;
        let is_gb = is_gb_console(view, console);
        let mut command = None;
        Window::new("Console")
            .id(egui::Id::unique("kdebug console"))
            .open(&mut self.console_open)
            .fade_in(false)
            .fade_out(false)
            .default_size([560., 250.])
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    let mut capture = console.enabled;
                    let capture_label = if is_gb {
                        "Capture GB debug console"
                    } else {
                        "Capture KDebug output"
                    };
                    if ui.checkbox(&mut capture, capture_label).changed() {
                        command = Some(Command::SetKDebugConsole(capture));
                    }
                    let has_output = !console.lines.is_empty() || console.dropped != 0;
                    if ui
                        .add_enabled(has_output, egui::Button::new("Copy all"))
                        .clicked()
                    {
                        ui.ctx().copy_text(copy_all(console));
                    }
                    if ui
                        .add_enabled(has_output, egui::Button::new("Clear"))
                        .clicked()
                    {
                        command = Some(Command::ClearKDebugConsole);
                    }
                });
                if console.dropped != 0 {
                    let dropped = ui.weak(dropped_text(console));
                    ui.ctx()
                        .accesskit_node_builder(dropped.id, |node| node.set_live(Live::Polite));
                }
                ui.separator();
                if console.enabled && console.lines.is_empty() {
                    ui.weak(if is_gb {
                        "Waiting for Game Boy debug output."
                    } else {
                        "Waiting for KDebug output."
                    });
                }
                ui.scope(|ui| {
                    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                        node.set_role(Role::Group);
                        node.set_label(if is_gb {
                            "Game Boy debug output with GB tick timestamps"
                        } else {
                            "KDebug output with MD tick timestamps"
                        });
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
        command
    }
}

fn is_gb_console(view: &View, console: &ConsoleView) -> bool {
    view.cpus().iter().any(|cpu| cpu.name == "SM83")
        || console
            .lines
            .first()
            .is_some_and(|line| line.at.domain == DomainId::Gb)
}

fn line_text(line: &ConsoleLine) -> String {
    let unit = match line.at.domain {
        DomainId::Gb => "GB ticks",
        DomainId::Gba => "GBA edges",
        DomainId::A7800 => "Atari 7800 ticks",
        _ => "MD ticks",
    };
    format!("[{} {unit}] {}", line.at.edge, line.text)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UiBridge, UiInput};

    #[test]
    fn dropped_lines_label_is_a_polite_live_region() {
        let mut bridge = UiBridge::default();
        let mut debugger = Debugger {
            console_open: true,
            ..Debugger::default()
        };
        let mut view = View::default();
        view.console = Some(ConsoleView {
            enabled: true,
            dropped: 7,
            ..ConsoleView::default()
        });
        let render = |bridge: &mut UiBridge, debugger: &mut Debugger, time| {
            let mut frame = bridge.run(
                UiInput {
                    size: [800, 600],
                    scale: 1.,
                    time,
                    focused: true,
                },
                [],
                |ui| {
                    assert!(debugger.show_console(ui, &view).is_none());
                },
            );
            frame.textures.clear();
            frame.accessibility.unwrap()
        };
        render(&mut bridge, &mut debugger, 0.);
        let tree = render(&mut bridge, &mut debugger, 0.02);
        let (_, label) = tree
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::Label && node.value() == Some("7 lines dropped"))
            .unwrap();
        assert_eq!(label.live(), Some(Live::Polite));
    }

    #[test]
    fn gb_console_formats_gb_ticks_and_preserves_md_ticks() {
        let md_line = ConsoleLine {
            at: top_host_api::Time::md(42),
            text: "Hi".into(),
        };
        let gb_line = ConsoleLine {
            at: top_host_api::Time::gb(64),
            text: "Hello GB".into(),
        };
        assert_eq!(line_text(&md_line), "[42 MD ticks] Hi");
        assert_eq!(line_text(&gb_line), "[64 GB ticks] Hello GB");

        let mut bridge = UiBridge::default();
        let mut debugger = Debugger {
            console_open: true,
            ..Debugger::default()
        };
        let mut view = View::default();
        view.console = Some(ConsoleView {
            enabled: true,
            lines: [gb_line].into(),
            dropped: 0,
        });
        let render = |bridge: &mut UiBridge, debugger: &mut Debugger, time| {
            let mut frame = bridge.run(
                UiInput {
                    size: [800, 600],
                    scale: 1.,
                    time,
                    focused: true,
                },
                [],
                |ui| {
                    assert!(debugger.show_console(ui, &view).is_none());
                },
            );
            frame.textures.clear();
            frame.accessibility.unwrap()
        };
        render(&mut bridge, &mut debugger, 0.);
        let tree = render(&mut bridge, &mut debugger, 0.02);
        assert!(tree.nodes.iter().any(|(_, node)| {
            node.role() == Role::Group
                && node.label() == Some("Game Boy debug output with GB tick timestamps")
        }));
        assert!(tree.nodes.iter().any(|(_, node)| {
            node.role() == Role::Label && node.value() == Some("[64 GB ticks] Hello GB")
        }));
    }
}
