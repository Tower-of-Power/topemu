// SPDX-License-Identifier: MPL-2.0
//! The Virtual Boy board hardware panel: hardware timer, game pad port (with
//! the debugger low-battery switch, plan D12), link port, wait control and
//! interrupt request lines.
//!
//! Hardware register and signal names are not translated.

use egui::{Grid, ScrollArea, Ui};
use top_host_api::{FamilyCommand, VbCommand, VbHardwareView, WorkspaceCommand};
use top_i18n::t;

/// Button names matching `top_vb::pad::button` bits 15..0.
const PAD_BITS: [(u16, &str); 16] = [
    (1 << 11, "LU"),
    (1 << 10, "LD"),
    (1 << 9, "LL"),
    (1 << 8, "LR"),
    (1 << 6, "RU"),
    (1 << 15, "RD"),
    (1 << 14, "RL"),
    (1 << 7, "RR"),
    (1 << 2, "A"),
    (1 << 3, "B"),
    (1 << 5, "L"),
    (1 << 4, "R"),
    (1 << 13, "SEL"),
    (1 << 12, "STA"),
    (1 << 1, "SIG"),
    (1 << 0, "BAT"),
];

const INTERRUPTS: [&str; 5] = ["L0 PAD", "L1 TIMER", "L2 PAK", "L3 LINK", "L4 VIP"];

pub(super) fn show(ui: &mut Ui, view: Option<&VbHardwareView>) -> Option<WorkspaceCommand> {
    let Some(view) = view else {
        ui.label(t!("debug-vb-hardware-none"));
        return None;
    };
    let mut command = None;
    ScrollArea::both()
        .id_salt("vb hardware")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.strong(t!("debug-vb-hw-interrupts"));
            interrupts(ui, view);
            ui.separator();
            ui.strong(t!("debug-vb-hw-timer"));
            timer(ui, view);
            ui.separator();
            ui.strong(t!("debug-vb-hw-pad"));
            if let Some(cmd) = pad(ui, view) {
                command = Some(cmd);
            }
            ui.separator();
            ui.strong(t!("debug-vb-hw-link"));
            link(ui, view);
            ui.separator();
            ui.strong(t!("debug-vb-hw-wait"));
            ui.monospace(format!(
                "WCR {:02X}   ROM {}W   EXP {}W",
                view.wait_control,
                view.rom_waits(),
                view.expansion_waits()
            ));
        });
    command
}

fn interrupts(ui: &mut Ui, view: &VbHardwareView) {
    ui.horizontal_wrapped(|ui| {
        for (name, &active) in INTERRUPTS.iter().zip(&view.interrupts) {
            let text = format!("{name}: {}", if active { "REQ" } else { "-" });
            if active {
                ui.strong(text);
            } else {
                ui.monospace(text);
            }
        }
    });
}

fn flags<const N: usize>(items: [(bool, &str); N]) -> String {
    let active: Vec<_> = items
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
    if active.is_empty() {
        "-".to_owned()
    } else {
        active.join(" ")
    }
}

fn timer(ui: &mut Ui, view: &VbHardwareView) {
    let t = &view.timer;
    let rate = if t.fast() { "20 us" } else { "100 us" };
    Grid::new("vb timer").show(ui, |ui| {
        ui.monospace(format!("THR:TLR {:04X}", t.counter));
        ui.monospace(format!("RELOAD {:04X}", t.reload));
        ui.monospace(format!("TCR {:02X}", t.control));
        ui.end_row();
        ui.monospace(format!("RATE {rate}"));
        ui.monospace(format!("SUB {}/5  NEXT {} clk", t.tick, t.clocks_to_tick));
        ui.monospace(flags([
            (t.enabled(), "T-Enb"),
            (t.zero_status(), "Z-Stat"),
            (t.zero_interrupt(), "Tim-Z-Int"),
            (t.interrupt, "IRQ"),
        ]));
        ui.end_row();
    });
}

fn format_buttons(word: u16) -> String {
    let names: Vec<_> = PAD_BITS
        .into_iter()
        .filter_map(|(mask, name)| (word & mask != 0).then_some(name))
        .collect();
    if names.is_empty() {
        "-".to_owned()
    } else {
        names.join(" ")
    }
}

fn pad(ui: &mut Ui, view: &VbHardwareView) -> Option<WorkspaceCommand> {
    let p = &view.pad;
    let mut low_battery = p.low_battery;
    let mut command = None;
    if ui
        .checkbox(&mut low_battery, t!("debug-vb-low-battery"))
        .changed()
    {
        command = Some(WorkspaceCommand::Family(FamilyCommand::Vb(
            VbCommand::SetLowBattery(low_battery),
        )));
    }
    let hw_read = p
        .clocks_to_end
        .map_or_else(|| "idle".to_owned(), |left| format!("{left} clk left"));
    Grid::new("vb pad").show(ui, |ui| {
        ui.monospace(format!("SDHR:SDLR {:04X}", p.data));
        ui.monospace(format!("SCR {:02X}", p.control));
        ui.monospace(format!("HW {hw_read}"));
        ui.end_row();
        ui.monospace(format!("HELD {:04X}", p.held));
        ui.monospace(format!("LATCH {:04X} ({}/16)", p.latched, p.shifted));
        ui.monospace(flags([
            (p.busy(), "Si-Stat"),
            (p.abort(), "S-Abt/Dis"),
            (p.soft_select(), "Para/Si"),
            (p.soft_clock(), "Soft-Ck"),
            (p.interrupt_inhibit(), "K-Int-Inh"),
            (p.interrupt, "IRQ"),
        ]));
        ui.end_row();
    });
    ui.monospace(format!("HELD: {}", format_buttons(p.held)));
    ui.monospace(format!("DATA: {}", format_buttons(p.data)));
    command
}

fn link(ui: &mut Ui, view: &VbHardwareView) {
    let l = &view.link;
    let clock = if l.external_clock() { "EXT" } else { "INT" };
    let state = match (l.busy, l.clocks_to_end) {
        (false, _) => "idle".to_owned(),
        (true, Some(left)) => format!("busy ({left} clk left)"),
        (true, None) => "waiting (ext clock)".to_owned(),
    };
    Grid::new("vb link").show(ui, |ui| {
        ui.monospace(format!("CCR {:02X}", l.control));
        ui.monospace(format!("CCSR {:02X}", l.auxiliary));
        ui.monospace(format!("CDTR {:02X}  CDRR {:02X}", l.transmit, l.receive));
        ui.end_row();
        ui.monospace(format!("CLK {clock}"));
        ui.monospace(state);
        ui.monospace(flags([
            (l.interrupt_inhibit(), "C-Int-Inh"),
            (l.signal_interrupt_inhibit(), "CC-Int-Inh"),
            (l.exchange_interrupt, "XFER-IRQ"),
            (l.signal_interrupt, "SIG-IRQ"),
        ]));
        ui.end_row();
    });
}

#[cfg(test)]
mod tests {
    use top_host_api::{VbLinkView, VbPadView, VbTimerView};

    use super::*;

    fn sample_view() -> VbHardwareView {
        VbHardwareView {
            timer: VbTimerView {
                counter: 0x0123,
                reload: 0x0400,
                control: 0xf9,
                tick: 2,
                clocks_to_tick: 180,
                interrupt: true,
            },
            pad: VbPadView {
                held: 0x0007,
                data: 0x0006,
                control: 0x4e,
                clocks_to_end: Some(5000),
                latched: 0x0006,
                shifted: 8,
                interrupt: false,
                low_battery: true,
            },
            link: VbLinkView {
                control: 0x6f,
                auxiliary: 0x7f,
                transmit: 0xa5,
                receive: 0xff,
                busy: true,
                clocks_to_end: Some(1600),
                exchange_interrupt: false,
                signal_interrupt: false,
            },
            wait_control: 0xfd,
            interrupts: [false, true, false, false, true],
        }
    }

    #[test]
    fn buttons_format_in_readable_order() {
        assert_eq!(format_buttons(0), "-");
        assert_eq!(format_buttons(0x0007), "A SIG BAT");
    }

    #[test]
    fn every_hardware_view_can_be_painted() {
        let ctx = egui::Context::default();
        let populated = sample_view();
        for view in [None, Some(&VbHardwareView::default()), Some(&populated)] {
            let mut emitted = None;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                emitted = show(ui, view);
            });
            output.textures_delta.clear();
            assert!(!output.shapes.is_empty());
            assert_eq!(emitted, None);
        }
    }
}
