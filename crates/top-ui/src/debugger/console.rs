// SPDX-License-Identifier: MPL-2.0

use super::{Command, Debugger, View};
use egui::{Label, RichText, Role, ScrollArea, TextStyle, Ui, Window, accesskit::Live};
use std::fmt::Write as _;
use top_host_api::{
    ConsoleLine, ConsoleView, DebugCpu, DomainId, PceCodeAddress, Probe as _, WorkspaceCommand,
};
use top_i18n::t;

impl Debugger {
    #[must_use]
    pub const fn console_open(&self) -> bool {
        self.console_open
    }

    /// Close the `KDebug` console window, as leaving the Developer view does.
    pub const fn close_console(&mut self) {
        self.console_open = false;
        self.jag_export = false;
    }

    #[must_use]
    pub fn show_console(&mut self, ui: &Ui, view: &View) -> Option<Command> {
        let console = view.console.as_ref().filter(|_| self.console_open)?;
        let is_gb = is_gb_console(view, console);
        let is_gba = is_gba_console(view, console);
        let is_pce = view
            .cpus()
            .iter()
            .any(|cpu| cpu.name == top_host_api::PCE_CPU_NAME);
        let is_jag = view.jag_host.is_some() || is_jag(view.cpus());
        let jag_input = &mut self.jag_input;
        let jag_export = &mut self.jag_export;
        let print_input = &mut self.pce_print_input;
        let print_invalid = &mut self.pce_print_invalid;
        let label = capture_label(is_gb, is_gba, is_jag);
        let mut command = None;
        Window::new(if is_pce {
            t!("shell-debugger-pce-console")
        } else if is_jag {
            t!("debug-jag-console")
        } else {
            "Console".into()
        })
        .id(egui::Id::unique("kdebug console"))
        .open(&mut self.console_open)
        .fade_in(false)
        .fade_out(false)
        .default_size([560., 250.])
        .show(ui.ctx(), |ui| {
            if is_pce {
                command = pce_controls(ui, view.pce_print_address, print_input, print_invalid);
            }
            if let Some(action) = console_buttons(ui, console, is_pce, label) {
                command = Some(action);
            }
            if let Some(host) = &view.jag_host
                && let Some(action) = jag_controls(ui, host, jag_input, jag_export)
            {
                command = Some(action);
            }
            if console.dropped != 0 {
                let dropped = ui.weak(if is_pce {
                    t!(
                        "shell-debugger-pce-dropped",
                        count = console.dropped.to_string()
                    )
                } else {
                    dropped_text(console)
                });
                ui.ctx()
                    .accesskit_node_builder(dropped.id, |node| node.set_live(Live::Polite));
            }
            ui.separator();
            if console.enabled && console.lines.is_empty() {
                ui.weak(if is_pce {
                    t!("shell-debugger-pce-waiting")
                } else if is_gb {
                    "Waiting for Game Boy debug output.".into()
                } else if is_gba {
                    "Waiting for GBA debug log output.".into()
                } else if is_jag {
                    t!("debug-jag-console-waiting")
                } else {
                    "Waiting for KDebug output.".into()
                });
            }
            ui.scope(|ui| {
                ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
                    node.set_role(Role::Group);
                    node.set_label(if is_pce {
                        t!("shell-debugger-pce-console")
                    } else if is_gb {
                        "Game Boy debug output with GB tick timestamps".into()
                    } else if is_gba {
                        "GBA debug log output with GBA edge timestamps".into()
                    } else if is_jag {
                        t!("debug-jag-console")
                    } else {
                        "KDebug output with MD tick timestamps".into()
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
                                    Label::new(RichText::new(line_text(line)).monospace()).extend(),
                                );
                            }
                        },
                    );
            });
        });
        if !self.console_open {
            self.jag_export = false;
        }
        command
    }
}

fn capture_label(is_gb: bool, is_gba: bool, is_jag: bool) -> String {
    if is_gb {
        "Capture GB debug console".into()
    } else if is_gba {
        "Capture GBA debug log".into()
    } else if is_jag {
        t!("debug-jag-console-capture")
    } else {
        "Capture KDebug output".into()
    }
}

fn console_buttons(
    ui: &mut Ui,
    console: &ConsoleView,
    is_pce: bool,
    capture_label: String,
) -> Option<Command> {
    ui.horizontal(|ui| {
        let mut capture = console.enabled;
        let mut command = None;
        if !is_pce && ui.checkbox(&mut capture, capture_label).changed() {
            command = Some(Command::SetKDebugConsole(capture));
        }
        let has_output = !console.lines.is_empty() || console.dropped != 0;
        if ui
            .add_enabled(
                has_output,
                egui::Button::new(if is_pce {
                    t!("shell-debugger-pce-copy")
                } else {
                    "Copy all".into()
                }),
            )
            .clicked()
        {
            ui.ctx().copy_text(copy_all(console));
        }
        if ui
            .add_enabled(
                has_output,
                egui::Button::new(if is_pce {
                    t!("shell-debugger-pce-clear")
                } else {
                    "Clear".into()
                }),
            )
            .clicked()
        {
            return Some(Command::ClearKDebugConsole);
        }
        command
    })
    .inner
}

fn jag_controls(
    ui: &mut Ui,
    host: &top_host_api::JagHostView,
    input: &mut String,
    export: &mut bool,
) -> Option<Command> {
    if *export && let Some(files) = &host.files {
        *export = false;
        return Some(Command::SaveJagFiles(files.clone()));
    }
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(!*export, egui::Button::new(t!("debug-jag-export")))
            .clicked()
        {
            *export = true;
        }
        let space = host.input_space?;
        let label = ui.label(t!("debug-jag-input"));
        let field = ui
            .add(egui::TextEdit::singleline(input).desired_width(160.))
            .labelled_by(label.id);
        let enter = field.lost_focus() && ui.input(|keys| keys.key_pressed(egui::Key::Enter));
        let valid = space > 0 && input.len() <= 255 && !input.contains(['\0', '\r', '\n']);
        if ui
            .add_enabled(valid, egui::Button::new(t!("debug-jag-send")))
            .clicked()
            || (enter && valid)
        {
            return Some(Command::Workspace(WorkspaceCommand::Family(
                top_host_api::FamilyCommand::Jag(top_host_api::JagCommand::SkunkboardLine(
                    input.clone(),
                )),
            )));
        }
        None
    })
    .inner
}

fn pce_controls(
    ui: &mut Ui,
    active: Option<PceCodeAddress>,
    input: &mut String,
    invalid: &mut bool,
) -> Option<Command> {
    let mut command = None;
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(t!("shell-debugger-pce-print-address"));
        let field = ui
            .add(
                egui::TextEdit::singleline(input)
                    .desired_width(100.)
                    .hint_text("2200 / F8:0200"),
            )
            .labelled_by(label.id);
        if field.changed() {
            *invalid = false;
        }
        if ui.button(t!("shell-debugger-pce-print-enable")).clicked() {
            if let Some(address @ (PceCodeAddress::Logical(_) | PceCodeAddress::Physical(_))) =
                super::pce_listing_address(input)
            {
                *invalid = false;
                command = Some(Command::Workspace(WorkspaceCommand::PcePrintAddress(Some(
                    address,
                ))));
            } else {
                *invalid = true;
            }
        }
        if let Some(active) = active {
            let address = match active {
                PceCodeAddress::Logical(pc) => format!("${pc:04X}"),
                PceCodeAddress::Physical(address) => address.to_string(),
                PceCodeAddress::Rom(offset) => format!("ROM:{offset:X}"),
            };
            ui.label(t!("shell-debugger-pce-print-active", address = address));
            if ui.button(t!("shell-debugger-pce-print-disable")).clicked() {
                *invalid = false;
                command = Some(Command::Workspace(WorkspaceCommand::PcePrintAddress(None)));
            }
        }
    });
    if *invalid {
        let error = ui.colored_label(
            ui.visuals().error_fg_color,
            t!("shell-debugger-pce-print-invalid"),
        );
        ui.ctx()
            .accesskit_node_builder(error.id, |node| node.set_live(Live::Polite));
    }
    command
}

/// The Jaguar's development cartridges send plain text.
pub(super) fn is_jag(cpus: &[DebugCpu]) -> bool {
    cpus.iter().any(|cpu| cpu.name == "GPU") && cpus.iter().any(|cpu| cpu.name == "DSP")
}

fn is_gb_console(view: &View, console: &ConsoleView) -> bool {
    view.cpus().iter().any(|cpu| cpu.name == "SM83")
        || console
            .lines
            .first()
            .is_some_and(|line| line.at.domain == DomainId::Gb)
}

fn is_gba_console(view: &View, console: &ConsoleView) -> bool {
    (view.cpus().iter().any(|cpu| cpu.name == "ARM7TDMI")
        && !view.cpus().iter().any(|cpu| cpu.name == "SM83"))
        || console
            .lines
            .first()
            .is_some_and(|line| line.at.domain == DomainId::Gba)
}

fn line_text(line: &ConsoleLine) -> String {
    if line.at.domain == DomainId::Pce {
        return t!(
            "shell-debugger-pce-console-line",
            edge = line.at.edge.to_string(),
            text = line.text.to_string()
        );
    }
    let unit = match line.at.domain {
        DomainId::Gb => "GB ticks",
        DomainId::Gba => "GBA edges",
        DomainId::Ngp | DomainId::Zeebo | DomainId::Ngage => "ticks",
        DomainId::Jag => "Jaguar ticks",
        DomainId::A7800 => "Atari 7800 ticks",
        DomainId::Odyssey2 => "Odyssey² ticks",
        DomainId::Gamecom => "Game.com ticks",
        DomainId::Psx => "PlayStation ticks",
        DomainId::Cdi => "CD-i ticks",
        DomainId::Saturn => "Saturn ticks",
        DomainId::Dc => "Dreamcast ticks",
        DomainId::Cd32 => "CD32 ticks",
        DomainId::N64 => "Nintendo 64 ticks",
        DomainId::Pippin => "Pippin ticks",
        DomainId::Marty => "FM Towns Marty ticks",
        DomainId::Arcade => "Arcade ticks",
        DomainId::HyperScan => "HyperScan ticks",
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
        let dropped = if console
            .lines
            .first()
            .is_some_and(|line| line.at.domain == DomainId::Pce)
        {
            t!(
                "shell-debugger-pce-dropped",
                count = console.dropped.to_string()
            )
        } else {
            dropped_text(console)
        };
        let _ = writeln!(text, "{dropped}");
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
    fn zeebo_and_ngage_use_neutral_ticks() {
        for at in [top_host_api::Time::zeebo(64), top_host_api::Time::ngage(64)] {
            let line = ConsoleLine {
                at,
                text: "Scan".into(),
            };
            assert_eq!(line_text(&line), "[64 ticks] Scan");
        }
    }

    #[test]
    fn wswan_shared_time_domain_uses_neutral_ticks() {
        let line = ConsoleLine {
            at: top_host_api::Time::ngp(64),
            text: "Scan".into(),
        };
        assert_eq!(line_text(&line), "[64 ticks] Scan");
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
