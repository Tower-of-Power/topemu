// SPDX-License-Identifier: MPL-2.0
//! Game Boy Advance BIOS call history and exception-entry controls.

pub(super) mod audio;
pub(super) mod events;
pub(super) mod graphics;
pub(super) mod io;

use egui::{ScrollArea, Ui};
use top_host_api::{GbaSwiLog, WorkspaceCommand as Action};

pub(super) fn bios(
    ui: &mut Ui,
    on: bool,
    irq: bool,
    exception: bool,
    log: Option<&GbaSwiLog>,
) -> Option<Action> {
    let mut stop_irq = irq;
    let mut stop_exception = exception;
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut stop_irq, "Break on IRQ entry");
        ui.checkbox(&mut stop_exception, "Break on exception entry");
    });
    let capture = super::tracking(ui, on, Action::GbaSwi, Action::ClearGbaSwi);
    if let Some(log) = log {
        if log.dropped != 0 {
            ui.label(format!("{} older calls evicted", log.dropped));
        }
        ScrollArea::vertical().show(ui, |ui| {
            for call in log.calls.iter().rev() {
                ui.monospace(format!(
                    "{:>12}  ${:08X}  SWI ${:02X}  {:08X?} → {}",
                    call.at.edge,
                    call.pc,
                    call.number,
                    call.args,
                    call.result
                        .map_or_else(|| "Pending".into(), |result| format!("{result:08X?}")),
                ));
            }
        });
    }
    if (stop_irq, stop_exception) == (irq, exception) {
        capture
    } else {
        Some(Action::GbaExceptionStops {
            irq: stop_irq,
            exception: stop_exception,
        })
    }
}
