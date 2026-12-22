// SPDX-License-Identifier: MPL-2.0

use egui::{ScrollArea, Ui};
use top_host_api::{JagController, JagPortsView};
use top_i18n::t;

use super::super::pce_audio_cd::{hex, row};

pub(super) fn show(ui: &mut Ui, view: &JagPortsView) {
    ScrollArea::vertical().show(ui, |ui| {
        let [joystick, joybut] = view.words;
        ui.monospace(format!(
            "JOYSTICK ${joystick:04X} · JOYBUT ${joybut:04X} · {} ${:04X}",
            t!("debug-jag-port-latch"),
            view.latch,
        ));
        for (index, port) in view.ports.iter().enumerate() {
            ui.separator();
            row(
                ui,
                t!("debug-jag-port", port = index + 1),
                t!(match port.device {
                    JagController::Empty => "debug-jag-port-empty",
                    JagController::Pad => "debug-jag-port-pad",
                    JagController::TeamTap => "debug-jag-port-tap",
                    JagController::Rotary => "debug-jag-port-rotary",
                    JagController::RotaryId => "debug-jag-port-rotary-id",
                    JagController::MouseSt => "debug-jag-port-mouse-st",
                    JagController::MouseAmiga => "debug-jag-port-mouse-amiga",
                    JagController::MouseAmigaSt => "debug-jag-port-mouse-amiga-st",
                }),
            );
            if matches!(
                port.device,
                JagController::Rotary
                    | JagController::RotaryId
                    | JagController::MouseSt
                    | JagController::MouseAmiga
                    | JagController::MouseAmigaSt
            ) {
                let [x, y] = port.phase;
                let [dx, dy] = port.queued;
                ui.monospace(t!(
                    "debug-jag-port-encoder",
                    x = x,
                    y = y,
                    dx = dx,
                    dy = dy,
                    buttons = port.buttons
                ));
            }
            if port.sockets != 0 {
                ui.weak(t!("debug-jag-port-matrix"));
                for (socket, (matrix, pro)) in port.switches.iter().enumerate() {
                    if port.sockets & (1 << socket) != 0 {
                        row(
                            ui,
                            t!("debug-jag-port-socket", socket = socket + 1),
                            format!("{}  {pro:02X}", hex(matrix)),
                        );
                    }
                }
            }
        }
    });
}
