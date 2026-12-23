// SPDX-License-Identifier: MPL-2.0

use egui::{ScrollArea, TextStyle, Ui};
use top_host_api::{A7800CpuBusEvent as Event, A7800CpuBusView, A7800CpuWait, StepUnit};
use top_i18n::t;

use crate::debugger::Command;

#[derive(Default)]
pub(in crate::debugger::tools) struct CpuBus {
    instructions: bool,
}

impl CpuBus {
    pub(in crate::debugger::tools) fn show(
        &mut self,
        ui: &mut Ui,
        view: Option<&A7800CpuBusView>,
        stopped: bool,
    ) -> Option<Command> {
        let mut command = None;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(stopped, egui::Button::new(t!("debug-a7800-step-zone")))
                .clicked()
            {
                command = Some(Command::Step(StepUnit::MariaZone));
            }
            if ui
                .add_enabled(stopped, egui::Button::new(t!("debug-a7800-next-dli")))
                .clicked()
            {
                command = Some(Command::Step(StepUnit::MariaDli));
            }
            ui.selectable_value(&mut self.instructions, false, t!("debug-a7800-bus-events"));
            ui.selectable_value(&mut self.instructions, true, t!("debug-a7800-instructions"));
        });
        let Some(view) = view else {
            ui.label(t!("debug-a7800-cpu-bus-waiting"));
            return command;
        };
        ui.label(t!(
            "debug-a7800-bus-coverage",
            since = view.since,
            dropped = view.dropped
        ));
        let height = ui.text_style_height(&TextStyle::Monospace);
        if self.instructions {
            ScrollArea::vertical()
                .id_salt("a7800 fetched instructions")
                .show_rows(ui, height, view.instructions.len(), |ui, range| {
                    for instruction in &view.instructions[range] {
                        ui.horizontal(|ui| {
                            ui.monospace(format!(
                                "{:>10}  ${:04X}",
                                instruction.at, instruction.pc
                            ));
                            for byte in instruction.bytes.iter().flatten() {
                                let label = ui.monospace(format!("{:02X}", byte.value));
                                if let Some(offset) = byte.payload_offset {
                                    label.on_hover_text(format!(
                                        "ROM ${offset:06X}{}",
                                        byte.bank.map_or_else(String::new, |bank| format!(
                                            " · ${bank:02X}"
                                        )),
                                    ));
                                }
                            }
                            if let Some(disassembly) = &instruction.disassembly {
                                ui.monospace(disassembly);
                            } else {
                                ui.weak(t!("debug-a7800-bytes-unavailable"));
                            }
                        });
                    }
                });
        } else {
            ScrollArea::vertical()
                .id_salt("a7800 bus events")
                .show_rows(ui, height, view.bus.len(), |ui, range| {
                    for row in &view.bus[range] {
                        ui.monospace(format!("{:>10}  {}", row.at, event_text(row.event)));
                    }
                });
        }
        command
    }
}

fn event_text(event: Event) -> String {
    let direction = |write| if write { 'W' } else { 'R' };
    match event {
        Event::Grant {
            address,
            write,
            bank,
        } => format!(
            "SALLY {} ${address:04X}  {}{}",
            direction(write),
            t!("debug-a7800-grant"),
            bank.map_or_else(String::new, |bank| format!("  [{bank:02X}]")),
        ),
        Event::Strobe {
            address,
            value,
            write,
        } => format!("SALLY {} ${address:04X} = ${value:02X}", direction(write)),
        Event::Hold {
            address,
            until,
            reason,
        } => {
            let pin = match reason {
                A7800CpuWait::Halt => "HALT",
                A7800CpuWait::Wsync => "WSYNC",
            };
            t!(
                "debug-a7800-hold",
                pin = pin,
                address = format!("{address:04X}"),
                until = until
            )
        }
        Event::Pins { irq, nmi, so } => format!(
            "/IRQ {}  /NMI {}  /SO {}",
            u8::from(!irq),
            u8::from(!nmi),
            u8::from(!so),
        ),
        Event::MariaRead {
            address,
            ordinal,
            value,
        } => {
            format!("MARIA R ${address:04X} = ${value:02X}  ·  #{ordinal}")
        }
        Event::MariaRelease => t!("debug-a7800-bus-release"),
        Event::Dli => t!("debug-a7800-dli-delivered"),
        Event::InterruptEntry { nmi, latency } => {
            let pin = if nmi { "NMI" } else { "IRQ" };
            if let Some(ticks) = latency {
                t!("debug-a7800-interrupt-latency", pin = pin, ticks = ticks)
            } else {
                t!("debug-a7800-interrupt-unavailable", pin = pin)
            }
        }
    }
}
