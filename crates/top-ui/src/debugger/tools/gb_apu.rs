// SPDX-License-Identifier: MPL-2.0

use egui::{Button, Color32, Pos2, Sense, Shape, Stroke, Ui, vec2};
use top_host_api::{GbApuChannel, GbApuMix, GbApuView, GbApuVoice, WorkspaceCommand};

const CHANNEL_NAMES: [&str; 4] = ["CH1 · Pulse", "CH2 · Pulse", "CH3 · Wave", "CH4 · Noise"];

pub(super) fn show(ui: &mut Ui, view: Option<&GbApuView>) -> Option<WorkspaceCommand> {
    let Some(view) = view else {
        ui.label("The Game Boy APU is unavailable.");
        return None;
    };
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        let power = if view.powered { "APU on" } else { "APU off" };
        ui.label(format!(
            "{power} · Next sequencer step {}/7",
            view.next_step
        ));
        let capture = view.scope.is_some();
        let label = if capture { "Stop scope" } else { "Start scope" };
        if ui.button(label).clicked() {
            action = Some(WorkspaceCommand::GbApuScope(!capture));
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.weak("Monitor only (host playback). Solo overrides mute.");
        let reset = GbApuMix::default();
        if ui
            .add_enabled(view.mix != reset, Button::new("Reset mute/solo"))
            .clicked()
        {
            action = Some(WorkspaceCommand::GbApuMix(reset));
        }
    });
    if let Some(scope) = &view.scope {
        if scope.samples.is_empty() {
            ui.weak("Waiting for samples. Run emulation to capture the waveform.");
        } else {
            ui.weak(format!(
                "48 kHz · {} samples · First PCM index {}",
                scope.samples.len(),
                scope.first
            ));
        }
    }

    for (index, ((&name, channel), voice)) in CHANNEL_NAMES
        .iter()
        .zip(GbApuChannel::ALL)
        .zip(&view.voices)
        .enumerate()
    {
        ui.separator();
        ui.push_id(channel as u8, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(name);
                if let Some(mix) = mix_controls(ui, view.mix, channel) {
                    action = Some(WorkspaceCommand::GbApuMix(mix));
                }
            });
            voice_details(ui, voice, channel);
            if channel == GbApuChannel::Pulse1 {
                sweep_details(ui, view);
            }
            if channel == GbApuChannel::Wave {
                wave_details(ui, view);
            }
            if let Some(scope) = &view.scope {
                plot(ui, &scope.samples, index);
            }
        });
    }
    action
}

fn mix_controls(ui: &mut Ui, mix: GbApuMix, channel: GbApuChannel) -> Option<GbApuMix> {
    let mut muted = mix.muted(channel);
    let mut solo = mix.soloed(channel);
    mix_buttons(
        ui,
        &mut muted,
        &mut solo,
        "Mute channel (host playback only)",
        "Solo channel (overrides mute)",
    )
    .then(|| mix.with_mute(channel, muted).with_solo(channel, solo))
}

pub(super) fn mix_buttons(
    ui: &mut Ui,
    muted: &mut bool,
    solo: &mut bool,
    mute_label: &str,
    solo_label: &str,
) -> bool {
    let mute_click = ui
        .selectable_label(*muted, "M")
        .on_hover_text(mute_label)
        .clicked();
    let solo_click = ui
        .selectable_label(*solo, "S")
        .on_hover_text(solo_label)
        .clicked();
    *muted ^= mute_click;
    *solo ^= solo_click;
    mute_click || solo_click
}

fn voice_details(ui: &mut Ui, voice: &GbApuVoice, channel: GbApuChannel) {
    let state = if voice.active { "Active" } else { "Idle" };
    let dac = if voice.dac_enabled { "on" } else { "off" };
    let length = if voice.length_enabled {
        "enabled"
    } else {
        "disabled"
    };
    ui.monospace(format!(
        "{state} · DAC {dac} · Level {}/15 · Length {} ({length})",
        voice.digital, voice.length
    ));
    let frequency = voice.frequency_millihz;
    let hz = frequency / 1_000;
    let fraction = frequency % 1_000;
    let register = voice.frequency_register;
    if channel == GbApuChannel::Noise {
        let width = if register & 8 == 0 { 15 } else { 7 };
        ui.monospace(format!(
            "LFSR {width}-bit · Clock {hz}.{fraction:03} Hz · NR43 ${register:02X}"
        ));
    } else if let Some(note) = voice.note {
        ui.monospace(format!(
            "{hz}.{fraction:03} Hz · {} · Period register ${register:03X}",
            note_name(note)
        ));
    }
    if let Some(envelope) = voice.envelope {
        let direction = if envelope.increasing { "up" } else { "down" };
        let locked = if envelope.locked { " · locked" } else { "" };
        ui.monospace(format!(
            "Envelope {}/15 (initial {}) · {direction} · Pace {} · Counter {}{locked}",
            envelope.volume, envelope.initial_volume, envelope.pace, envelope.remaining,
        ));
    }
}

fn note_name(note: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
    ];
    let name = NAMES[usize::from(note % 12)];
    let octave = i16::from(note / 12) - 1;
    format!("{name}{octave}")
}

fn sweep_details(ui: &mut Ui, view: &GbApuView) {
    let sweep = view.sweep;
    let enabled = if sweep.enabled { "on" } else { "off" };
    let direction = if sweep.decreasing { "subtract" } else { "add" };
    ui.monospace(format!(
        "Sweep {enabled} · {direction} · Shift {} · Pace {} · Counter {} · Shadow ${:03X}",
        sweep.shift, sweep.pace, sweep.remaining, sweep.shadow,
    ));
}

fn wave_details(ui: &mut Ui, view: &GbApuView) {
    ui.monospace(format!(
        "Wave RAM $FF30–$FF3F · Position {}/31 · Output level {}",
        view.wave_position, view.wave_level
    ));
    ui.horizontal_wrapped(|ui| {
        for (index, byte) in view.wave_ram.iter().enumerate() {
            let text = format!("{byte:02X}");
            if index == usize::from(view.wave_position / 2) {
                ui.colored_label(
                    ui.visuals().selection.stroke.color,
                    egui::RichText::new(text).monospace(),
                );
            } else {
                ui.monospace(text);
            }
        }
    });
}

fn plot(ui: &mut Ui, samples: &[[u8; 4]], index: usize) {
    let desired = vec2(ui.available_width().max(1.0), 52.0);
    let (response, painter) = ui.allocate_painter(desired, Sense::hover());
    let rect = response.rect;
    painter.rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
    let area = rect.shrink(4.0);
    let stroke = Stroke::new(1.0, Color32::from_rgb(73, 173, 165));
    let total =
        f32::from(u16::try_from(samples.len().saturating_sub(1)).unwrap_or(u16::MAX)).max(1.0);
    let points: Vec<_> = (0u16..)
        .zip(samples)
        .map(|(x, sample)| {
            Pos2::new(
                area.left() + area.width() * f32::from(x) / total,
                area.bottom() - area.height() * f32::from(sample[index]) / 15.0,
            )
        })
        .collect();
    if let [point] = points.as_slice() {
        painter.circle_filled(*point, 2.0, stroke.color);
    } else if !points.is_empty() {
        painter.add(Shape::line(points, stroke));
    }
}
