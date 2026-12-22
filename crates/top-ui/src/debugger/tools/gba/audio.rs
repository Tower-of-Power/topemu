// SPDX-License-Identifier: MPL-2.0

use egui::{ProgressBar, Ui};
use top_host_api::{GbaAudioView, WorkspaceCommand};
use top_i18n::t;

pub(in crate::debugger) fn show(ui: &mut Ui, view: &GbaAudioView) -> Option<WorkspaceCommand> {
    let mut muted = view.muted;
    let mut solo = view.solo;
    ui.monospace(format!(
        "SOUNDCNT_X[7]={} · {} {}/7",
        u8::from(view.powered),
        t!("debug-gba-sequencer"),
        view.next_step
    ));
    for (index, label) in ["CH1", "CH2", "CH3", "CH4", "FIFO A", "FIFO B"]
        .into_iter()
        .enumerate()
    {
        let bit = 1 << index;
        ui.push_id(index, |ui| {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.strong(label);
                let mut m = muted & bit != 0;
                let mut s = solo & bit != 0;
                if super::super::gb_apu::mix_buttons(
                    ui,
                    &mut m,
                    &mut s,
                    &t!("debug-gba-mute"),
                    &t!("debug-gba-solo"),
                ) {
                    muted = (muted & !bit) | (u8::from(m) * bit);
                    solo = (solo & !bit) | (u8::from(s) * bit);
                }
                ui.monospace(format!("{:+}", view.levels[index]));
            });
            if let Some(voice) = view.voices.get(index) {
                ui.monospace(format!(
                    "{} · ${:03X} · {}.{:03} Hz",
                    voice.length,
                    voice.frequency_register,
                    voice.frequency_millihz / 1000,
                    voice.frequency_millihz % 1000
                ));
                if let Some(env) = voice.envelope {
                    ui.monospace(format!(
                        "{} {}/15 ({} {}) · {} {} · {} {}",
                        t!("debug-gba-envelope"),
                        env.volume,
                        env.initial_volume,
                        if env.increasing { "↑" } else { "↓" },
                        t!("debug-gba-period"),
                        env.pace,
                        t!("debug-gba-remaining"),
                        env.remaining
                    ));
                }
            } else {
                let (words, pipe) = view.fifo[index - 4];
                ui.add(ProgressBar::new(f32::from(words) / 7.).text(format!(
                    "{}/7 · {} {}",
                    words,
                    pipe,
                    t!("debug-gba-pipe-bytes")
                )));
            }
            if index == 2 {
                wave(ui, view);
            }
        });
    }
    ((muted, solo) != (view.muted, view.solo))
        .then_some(WorkspaceCommand::GbaAudioMix { muted, solo })
}

fn wave(ui: &mut Ui, view: &GbaAudioView) {
    ui.monospace(format!(
        "{} {} · {}/31 · {}",
        t!("debug-gba-wave"),
        view.wave_bank,
        view.wave_position,
        view.wave_level
    ));
    for (index, bank) in view.wave.iter().enumerate() {
        ui.horizontal_wrapped(|ui| {
            ui.strong(index.to_string());
            for (offset, byte) in bank.iter().enumerate() {
                let text = egui::RichText::new(format!("{byte:02X}")).monospace();
                if index == usize::from(view.wave_bank)
                    && offset == usize::from(view.wave_position / 2)
                {
                    ui.colored_label(ui.visuals().selection.stroke.color, text);
                } else {
                    ui.label(text);
                }
            }
        });
    }
}
