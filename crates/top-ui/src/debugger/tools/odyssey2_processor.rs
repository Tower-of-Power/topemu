// SPDX-License-Identifier: MPL-2.0
//! The Odyssey² / Videopac processor beyond its registers: register banks,
//! stack, timer, interrupts, ports, The Voice and the cartridge bank. The snapshot comes
//! from the probe; this module only paints it.
use egui::{Grid, RichText, Ui};
use top_host_api::{Odyssey2ProcessorView, Odyssey2TimerMode, Rule};
use top_i18n::t;

use super::{super::Command, odyssey2_video::state};

fn hex(byte: u8) -> String {
    format!("${byte:02X}")
}

/// `rule` stops before the next instruction in its cartridge bank.
pub(super) fn show(
    ui: &mut Ui,
    view: Option<&Odyssey2ProcessorView>,
    rule: Option<&Rule>,
) -> Option<Command> {
    let Some(view) = view else {
        ui.label(t!("debug-odyssey2-processor-none"));
        return None;
    };
    if let Some(voice) = view.voice {
        ui.label(t!(
            "debug-odyssey2-voice",
            reset = state(voice.reset),
            t0 = u8::from(voice.t0),
            position = format!("${:04X}.{}", voice.address, voice.bit)
        ));
    }
    let command = cartridge(ui, view, rule);
    ui.separator();
    registers(ui, view);
    ui.separator();
    stack(ui, view);
    ui.separator();
    timer(ui, view);
    interrupts(ui, view);
    let [port1, port2] = view.ports.map(hex);
    ui.label(t!(
        "debug-odyssey2-ports",
        port1 = port1,
        port2 = port2,
        pins = hex(view.port2_pins)
    ));
    command
}

fn cartridge(ui: &mut Ui, view: &Odyssey2ProcessorView, rule: Option<&Rule>) -> Option<Command> {
    let Some(cartridge) = view.cartridge else {
        ui.label(t!("debug-odyssey2-no-cartridge"));
        return None;
    };
    ui.label(t!(
        "debug-odyssey2-bank",
        bank = cartridge.bank,
        last = cartridge.banks.saturating_sub(1)
    ));
    let next = match cartridge.next {
        Some(offset) => t!("debug-odyssey2-next", offset = format!("${offset:04X}")),
        None => t!("debug-odyssey2-next-firmware"),
    };
    ui.label(next);
    let button = egui::Button::new(t!("debug-odyssey2-stop-in-bank"));
    ui.add_enabled(rule.is_some(), button)
        .on_hover_text(t!("debug-odyssey2-stop-in-bank-hint"))
        .clicked()
        .then(|| rule.cloned().map(Command::SetRule))
        .flatten()
}

fn registers(ui: &mut Ui, view: &Odyssey2ProcessorView) {
    Grid::new("odyssey2 registers")
        .striped(true)
        .show(ui, |ui| {
            ui.label("");
            for number in 0..8 {
                ui.label(format!("R{number}"));
            }
            ui.end_row();
            for (bank, values) in view.registers.iter().enumerate() {
                let selected = (bank == 1) == view.second_bank;
                let mut name = RichText::new(format!("RB{bank}"));
                if selected {
                    name = name.strong();
                }
                ui.label(name);
                for &value in values {
                    ui.monospace(hex(value));
                }
                if selected {
                    ui.label(t!("debug-odyssey2-selected"));
                }
                ui.end_row();
            }
        });
    let memory = if view.upper_memory { "MB1" } else { "MB0" };
    ui.label(t!("debug-odyssey2-memory-bank", bank = memory));
}

fn stack(ui: &mut Ui, view: &Odyssey2ProcessorView) {
    ui.strong(t!("debug-odyssey2-stack"));
    if view.stack.is_empty() {
        ui.label(t!("debug-odyssey2-stack-empty"));
        return;
    }
    Grid::new("odyssey2 stack").striped(true).show(ui, |ui| {
        for level in &view.stack {
            ui.monospace(format!("${:03X}", level.address));
            ui.label(t!(
                "debug-odyssey2-stack-level",
                ram = hex(level.ram),
                status = hex(level.status)
            ));
            ui.end_row();
        }
    });
}

fn timer(ui: &mut Ui, view: &Odyssey2ProcessorView) {
    let mode = match (view.timer_mode, view.prescaler) {
        (Odyssey2TimerMode::Stopped, _) => t!("debug-odyssey2-timer-stopped"),
        (Odyssey2TimerMode::Cycles, count) => {
            t!("debug-odyssey2-timer-cycles", count = count.unwrap_or(0))
        }
        (Odyssey2TimerMode::Blanks, _) => t!("debug-odyssey2-timer-blanks"),
    };
    ui.label(t!(
        "debug-odyssey2-timer",
        value = hex(view.timer),
        mode = mode,
        flag = state(view.timer_flag)
    ));
}

fn interrupts(ui: &mut Ui, view: &Odyssey2ProcessorView) {
    ui.label(t!(
        "debug-odyssey2-timer-interrupt",
        enabled = state(view.timer_interrupt),
        request = state(view.timer_request)
    ));
    ui.label(t!(
        "debug-odyssey2-video-interrupt",
        enabled = state(view.external_interrupt),
        request = state(view.external_request)
    ));
    if view.in_service {
        ui.label(t!("debug-odyssey2-in-service"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_host_api::{Odyssey2BankView, Odyssey2StackEntry, RuleSelector, SourceId};

    #[test]
    fn every_state_can_be_painted() {
        let ctx = egui::Context::default();
        let empty = Odyssey2ProcessorView::default();
        let full = Odyssey2ProcessorView {
            stack: vec![Odyssey2StackEntry::default(); 7],
            timer_mode: Odyssey2TimerMode::Cycles,
            in_service: true,
            voice: Some(top_host_api::Odyssey2VoiceView {
                reset: false,
                t0: true,
                address: 0x4034,
                bit: 6,
            }),
            cartridge: Some(Odyssey2BankView {
                bank: 3,
                banks: 4,
                next: Some(0x1c00),
            }),
            ..empty.clone()
        };
        let rule = Rule {
            source: SourceId(0),
            selector: RuleSelector::Instruction { pc: 0x400 },
        };
        for (view, rule) in [
            (None, None),
            (Some(&empty), None),
            (Some(&full), Some(&rule)),
        ] {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert_eq!(show(ui, view, rule), None);
            });
            assert!(!output.shapes.is_empty());
            output.textures_delta.clear();
        }
    }
}
