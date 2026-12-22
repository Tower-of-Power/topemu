// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 sound registers and presentation-only listening controls.

use egui::{Grid, Ui};
use top_host_api::{A7800AudioMix, A7800AudioView, A7800PokeyAudio, WorkspaceCommand};
use top_i18n::t;

use super::a2600;
use crate::design::text;

pub(super) fn show(ui: &mut Ui, view: &A7800AudioView) -> Option<WorkspaceCommand> {
    let mut mix = view.mix;
    ui.label(text::title("TIA"));
    a2600::sound_channels(ui, &view.tia, |ui, i| controls(ui, &mut mix, i));
    for (chip, pokey) in view.pokey.iter().enumerate() {
        if let Some(pokey) = pokey {
            ui.separator();
            ui.label(text::title(format!("POKEY {}", chip + 1)));
            pokey_channels(ui, pokey, chip, &mut mix);
        }
    }
    if view.pokey.iter().any(Option::is_some) {
        ui.weak(t!("debug-a7800-pitch-hint"));
    }
    (mix != view.mix).then_some(WorkspaceCommand::A7800AudioMix(mix))
}

fn pokey_channels(ui: &mut Ui, pokey: &A7800PokeyAudio, chip: usize, mix: &mut A7800AudioMix) {
    ui.monospace(format!("AUDCTL ${:02X}", pokey.audctl));
    Grid::new(("a7800 pokey", chip))
        .striped(true)
        .show(ui, |ui| {
            ui.label(t!("debug-a7800-channel"));
            ui.label("AUDF");
            ui.label("AUDC");
            ui.label(t!("debug-a7800-timer"));
            ui.label(t!("debug-a7800-dac"));
            ui.label(t!("debug-a7800-pitch"));
            ui.end_row();
            for i in 0..4 {
                ui.monospace((i + 1).to_string());
                ui.monospace(format!("${:02X}", pokey.audf[i]));
                ui.monospace(format!("${:02X}", pokey.audc[i]));
                ui.monospace(format!("${:02X}", pokey.counters[i]));
                ui.monospace(pokey.stems[i].to_string());
                if let Some(millihertz) = pokey.pitch_millihertz[i] {
                    let hz = f64::from(u32::try_from(millihertz).unwrap_or_default()) / 1000.;
                    ui.label(format!("{hz:.3} Hz · {}", a2600::note(hz)));
                } else {
                    ui.label("–");
                }
                controls(ui, mix, 2 + chip * 4 + i);
                ui.end_row();
            }
        });
}

fn controls(ui: &mut Ui, mix: &mut A7800AudioMix, channel: usize) {
    let bit = 1 << channel;
    for (mask, label) in [
        (&mut mix.muted, t!("debug-a7800-mute")),
        (&mut mix.solo, t!("debug-a7800-solo")),
    ] {
        let mut selected = *mask & bit != 0;
        if ui.checkbox(&mut selected, label).changed() {
            *mask ^= bit;
        }
    }
}
