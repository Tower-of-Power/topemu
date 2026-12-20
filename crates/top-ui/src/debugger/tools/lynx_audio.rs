// SPDX-License-Identifier: MPL-2.0

use egui::{Pos2, Sense, Shape, Stroke, Ui, vec2};
use top_host_api::{LynxAudioMix, LynxAudioView, LynxAudioVoice, WorkspaceCommand};

pub(super) fn show(ui: &mut Ui, view: Option<&LynxAudioView>) -> Option<WorkspaceCommand> {
    let Some(view) = view else {
        ui.label("Mikey audio is unavailable at this cut.");
        return None;
    };
    let enabled = view.scope.is_some();
    let mut command = None;
    let mut mix = view.mix;
    ui.horizontal_wrapped(|ui| {
        let label = if enabled {
            "Disable monitor"
        } else {
            "Enable monitor"
        };
        if ui.button(label).clicked() {
            command = Some(WorkspaceCommand::LynxAudioPanel(!enabled));
        }
        if enabled && ui.button("Reset mute / solo").clicked() {
            mix = LynxAudioMix::default();
        }
        ui.monospace(format!("Tick {}", view.cut.edge));
    });
    if enabled {
        ui.weak("Mute and solo affect playback only. Solo overrides mute.");
    }
    if view.lynx_ii {
        ui.monospace(format!(
            "MSTEREO ${:02X} · MPAN ${:02X}",
            view.mstereo, view.mpan
        ));
    } else {
        ui.label("Lynx I mono");
    }
    if let Some(scope) = &view.scope {
        if scope.samples.is_empty() {
            ui.weak("Run emulation to capture waveforms.");
        } else {
            ui.weak(format!(
                "48 kHz · {} samples · First PCM index {}",
                scope.samples.len(),
                scope.first
            ));
        }
    }
    for (index, (name, voice)) in ['A', 'B', 'C', 'D']
        .into_iter()
        .zip(&view.voices)
        .enumerate()
    {
        ui.separator();
        ui.push_id(name, |ui| {
            ui.horizontal(|ui| {
                ui.strong(format!("Channel {name}"));
                if enabled {
                    ui.checkbox(&mut mix.muted[index], "Mute");
                    ui.checkbox(&mut mix.solo[index], "Solo");
                }
            });
            details(ui, voice);
            if view.lynx_ii {
                ui.monospace(format!(
                    "ATTEN_{name} ${:02X} · Hardware weight L {}/15 · R {}/15",
                    view.atten[index], view.weights[0][index], view.weights[1][index],
                ));
            }
            if view.ultrasonic_mute & (1 << index) != 0 {
                ui.weak("Hardware ultrasonic cutoff");
            }
            if let Some(scope) = &view.scope {
                plot(ui, &scope.samples, index);
            }
        });
    }
    command.or_else(|| (mix != view.mix).then_some(WorkspaceCommand::LynxAudioMix(mix)))
}

fn details(ui: &mut Ui, voice: &LynxAudioVoice) {
    let selector = voice.control & 7;
    let clock = if selector == 7 {
        format!("Linked · {} queued", voice.queued_links)
    } else {
        format!("Divider {} master ticks", 16u16 << selector)
    };
    let counter = if voice.control & 8 == 0 {
        "Direct DAC"
    } else if voice.control & 16 != 0 {
        "Auto-reload"
    } else if voice.status & 8 != 0 {
        "One-shot done"
    } else {
        "One-shot"
    };
    ui.monospace(format!(
        "{clock} · {counter} · Reload {} · Count {}",
        voice.backup, voice.count
    ));
    ui.monospace(format!(
        "LFSR ${:03X} · Taps ${:03X} · Feedback ${:02X} · {} clocks / pattern",
        voice.lfsr, voice.tap_mask, voice.feedback, voice.lfsr_period,
    ));
    if let Some(rate) = voice.shift_millihz {
        ui.monospace(format!("Shift {} Hz", hz(rate)));
    }
    if let Some(rate) = voice.pattern_millihz {
        let note = if rate == 0 {
            String::new()
        } else {
            format!(" · {}", note_name(rate))
        };
        ui.monospace(format!("Pattern {} Hz{note}", hz(rate)));
    }
    let mode = if voice.control & 32 != 0 {
        "Integrate"
    } else {
        "Direct output"
    };
    ui.monospace(format!(
        "Volume {} · Output {} · {mode}",
        voice.volume, voice.output
    ));
}

fn hz(millihz: u32) -> String {
    if millihz == 0 {
        return "<0.001".into();
    }
    format!("{}.{:03}", millihz / 1_000, millihz % 1_000)
}

fn note_name(millihz: u32) -> String {
    // Normalize to the C4 octave and choose the nearest equal-tempered semitone.
    const C4: u32 = 261_626;
    const BOUNDARIES: [u32; 12] = [
        269_292, 285_305, 302_270, 320_244, 339_286, 359_461, 380_836, 403_482, 427_474, 452_893,
        479_823, 508_355,
    ];
    const NAMES: [&str; 12] = [
        "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
    ];
    let mut freq = millihz;
    let mut octave = 4;
    while freq < C4 {
        freq *= 2;
        octave -= 1;
    }
    while freq >= 2 * C4 {
        freq /= 2;
        octave += 1;
    }
    let note = BOUNDARIES.partition_point(|&limit| freq >= limit);
    let name = NAMES[note % 12];
    format!("{name}{}", octave + i32::from(note == 12))
}

fn plot(ui: &mut Ui, samples: &[[i8; 4]], channel: usize) {
    if samples.is_empty() {
        return;
    }
    let (response, painter) = ui.allocate_painter(vec2(ui.available_width(), 48.0), Sense::hover());
    painter.rect_filled(response.rect, 3.0, ui.visuals().extreme_bg_color);
    let rect = response.rect.shrink(4.0);
    painter.hline(
        rect.x_range(),
        rect.center().y,
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
    let stroke = Stroke::new(1.0, ui.visuals().selection.stroke.color);
    let width =
        f32::from(u16::try_from(samples.len().saturating_sub(1)).unwrap_or(u16::MAX)).max(1.0);
    let points: Vec<_> = (0u16..)
        .zip(samples)
        .map(|(index, values)| {
            Pos2::new(
                rect.left() + rect.width() * f32::from(index) / width,
                rect.center().y - rect.height() * f32::from(values[channel]) / 256.0,
            )
        })
        .collect();
    if let [point] = points.as_slice() {
        painter.circle_filled(*point, 2.0, stroke.color);
    } else {
        painter.add(Shape::line(points, stroke));
    }
}
