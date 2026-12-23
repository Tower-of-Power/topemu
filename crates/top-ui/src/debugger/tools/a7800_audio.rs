// SPDX-License-Identifier: MPL-2.0
//! Atari 7800 sound registers and presentation-only listening controls.

use egui::{Grid, Ui};
use top_host_api::{
    A7800AudioMix, A7800AudioView, A7800BupChipAudio, A7800PokeyAudio, A7800Ym2151Audio,
    WorkspaceCommand,
};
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
    if let Some(pokey) = &view.xm_pokey {
        ui.separator();
        ui.label(text::title("XM POKEY"));
        pokey_channels(ui, pokey, 2, &mut mix);
    }
    if let Some(ym) = &view.ym2151 {
        ui.separator();
        ui.label(text::title("YM2151"));
        ym2151_channels(ui, ym, &mut mix);
    }
    if let Some(chip) = &view.bupchip {
        ui.separator();
        ui.label(text::title("BupChip"));
        bupchip_voices(ui, chip, &mut mix);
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

fn ym2151_channels(ui: &mut Ui, ym: &A7800Ym2151Audio, mix: &mut A7800AudioMix) {
    let [a, b] = ym.timers;
    let [left, right] = ym.stereo;
    ui.monospace(format!(
        "{} A {a} · B {b} · {} ${:02X} · L {left} / R {right}",
        t!("debug-a7800-timer"),
        t!("debug-a7800-ym-status"),
        ym.status
    ));
    Grid::new("a7800 ym2151").striped(true).show(ui, |ui| {
        ui.label(t!("debug-a7800-channel"));
        ui.label("ALG");
        ui.label("FB");
        ui.label("L / R");
        ui.label("KC");
        ui.label("KF");
        ui.label(t!("debug-a7800-ym-key-on"));
        ui.end_row();
        for (i, channel) in ym.channels.iter().enumerate() {
            ui.monospace((i + 1).to_string());
            ui.monospace((channel.routing & 7).to_string());
            ui.monospace(((channel.routing >> 3) & 7).to_string());
            ui.monospace(match channel.routing >> 6 {
                1 => "L",
                2 => "R",
                3 => "L / R",
                _ => "–",
            });
            ui.monospace(format!("${:02X}", channel.key_code));
            ui.monospace(format!("{}/64", channel.key_fraction));
            let keys = channel.key_on.map(|on| if on { '1' } else { '·' });
            ui.monospace(String::from_iter(keys))
                .on_hover_text("M1 / M2 / C1 / C2");
            controls(ui, mix, 14 + i);
            ui.end_row();
        }
    });
}

fn bupchip_voices(ui: &mut Ui, chip: &A7800BupChipAudio, mix: &mut A7800AudioMix) {
    ui.horizontal(|ui| {
        ui.label(match chip.song {
            Some(song) => t!("debug-a7800-bupchip-song", number = song.to_string()),
            None => t!("debug-a7800-bupchip-stopped"),
        });
        ui.label(t!(
            "debug-a7800-bupchip-volume",
            volume = chip.volume.to_string()
        ));
        if chip.paused {
            ui.label(t!("debug-a7800-bupchip-paused"));
        }
        controls(ui, mix, 22);
    });
    let [left, right] = chip.stereo;
    ui.monospace(format!("L {left} / R {right}"));
    Grid::new("a7800 bupchip").striped(true).show(ui, |ui| {
        ui.label(t!("debug-a7800-channel"));
        ui.label(t!("debug-a7800-bupchip-instrument"));
        ui.label(t!("debug-a7800-bupchip-level"));
        ui.label("L / R");
        ui.label(t!("debug-a7800-bupchip-position"));
        ui.end_row();
        for (i, voice) in chip.voices.iter().enumerate() {
            ui.monospace((i + 1).to_string());
            if voice.active {
                let [left, right] = voice.pan;
                ui.monospace(voice.instrument.to_string());
                ui.monospace(voice.level.to_string());
                ui.monospace(format!("{left} / {right}"));
                if voice.sounding {
                    ui.monospace(voice.position.to_string());
                } else {
                    ui.label("–");
                }
            } else {
                for _ in 0..4 {
                    ui.label("–");
                }
            }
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
