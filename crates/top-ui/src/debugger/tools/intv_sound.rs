// SPDX-License-Identifier: MPL-2.0
//! The Intellivision sound debugger page: the AY-3-8914 programmable sound
//! generator at `$01F0..$01FF` and the optional ECS chip at `$00F0..$00FF`.

use egui::{Grid, Ui};
use top_host_api::{IntvPsgView, IntvSoundChannelView, IntvSoundLevel, IntvSoundView};
use top_i18n::t;

/// AY-3-8910 register number for each Intellivision bus offset (`$01F0..$01FF`).
const REGISTER_ORDER: [u8; 16] = [0, 2, 4, 11, 1, 3, 5, 12, 7, 6, 13, 8, 9, 10, 14, 15];

const CHANNEL_NAMES: [&str; 3] = ["A", "B", "C"];

const SHAPE_FLAGS: [(u8, &str); 4] = [(0x08, "CONT"), (0x04, "ATT"), (0x02, "ALT"), (0x01, "HOLD")];

pub(super) fn show(ui: &mut Ui, view: Option<&IntvSoundView>) {
    let Some(view) = view else {
        ui.label(t!("debug-intv-sound-none"));
        return;
    };
    psg(
        ui,
        "intv-psg-main",
        &t!("debug-intv-sound-main"),
        &view.main,
    );
    if let Some(ecs) = &view.ecs {
        ui.separator();
        psg(ui, "intv-psg-ecs", "ECS AY-3-8917", ecs);
    }
}

fn psg(ui: &mut Ui, id: &str, title: &str, chip: &IntvPsgView) {
    ui.strong(format!(
        "{title} (${:04X}–${:04X})",
        chip.base_address,
        chip.base_address + 15
    ));
    ui.label(t!(
        "debug-intv-sound-clock",
        clock = chip.clock_hz.to_string(),
        mix = chip.mix.to_string()
    ));

    ui.separator();
    Grid::new(format!("{id}-channels"))
        .striped(true)
        .show(ui, |ui| {
            ui.strong(t!("debug-intv-sound-channel"));
            ui.strong(t!("debug-intv-sound-period"));
            ui.strong(t!("debug-intv-sound-pitch"));
            ui.strong(t!("debug-intv-sound-gates"));
            ui.strong(t!("debug-intv-sound-level"));
            ui.strong(t!("debug-intv-sound-output"));
            ui.end_row();
            for (name, channel) in CHANNEL_NAMES.into_iter().zip(&chip.channels) {
                channel_row(ui, name, channel);
            }
        });

    ui.separator();
    ui.strong(t!("debug-intv-sound-noise"));
    ui.label(t!(
        "debug-intv-sound-noise-state",
        raw = chip.noise_raw_period.to_string(),
        period = chip.noise_period.to_string(),
        lfsr = format!("${:05X}", chip.noise_lfsr)
    ));

    ui.separator();
    ui.strong(t!("debug-intv-sound-envelope"));
    let flags = envelope_flags(chip.envelope_shape);
    let state = if chip.envelope_holding {
        t!("debug-intv-sound-env-held")
    } else if chip.envelope_rising {
        t!("debug-intv-sound-env-rising")
    } else {
        t!("debug-intv-sound-env-falling")
    };
    ui.label(t!(
        "debug-intv-sound-envelope-state",
        period = format!("${:04X} ({})", chip.envelope_period, chip.envelope_period),
        shape = format!("${:X} ({flags})", chip.envelope_shape),
        level = chip.envelope_level.to_string(),
        state = state
    ));

    ui.separator();
    ui.strong(t!("debug-intv-sound-ports"));
    let mode = |output| {
        if output {
            t!("debug-intv-sound-port-out")
        } else {
            t!("debug-intv-sound-port-in")
        }
    };
    ui.label(t!(
        "debug-intv-sound-port-row",
        port = "A",
        address = format!("${:04X}", chip.base_address + 14),
        direction = mode(chip.port_a_output),
        value = format!("${:02X}", chip.port_a)
    ));
    ui.label(t!(
        "debug-intv-sound-port-row",
        port = "B",
        address = format!("${:04X}", chip.base_address + 15),
        direction = mode(chip.port_b_output),
        value = format!("${:02X}", chip.port_b)
    ));

    ui.separator();
    ui.strong(t!("debug-intv-sound-registers"));
    Grid::new(format!("{id}-registers"))
        .striped(true)
        .show(ui, |ui| {
            for (row, chunk) in chip.registers.as_chunks::<4>().0.iter().enumerate() {
                for (col, &value) in chunk.iter().enumerate() {
                    let offset = row * 4 + col;
                    let address = chip.base_address + u16::try_from(offset).unwrap_or(0);
                    let reg = REGISTER_ORDER[offset];
                    ui.monospace(format!("${address:04X} (R{reg:02}): ${value:02X}"));
                }
                ui.end_row();
            }
        });
}

fn channel_row(ui: &mut Ui, name: &str, channel: &IntvSoundChannelView) {
    ui.monospace(name);
    ui.monospace(if channel.raw_period == 0 {
        format!("$000 ({})", channel.period)
    } else {
        format!("${:03X} ({})", channel.raw_period, channel.period)
    });
    ui.monospace(format!(
        "{}.{:03} Hz ({})",
        channel.pitch_millihz / 1000,
        channel.pitch_millihz % 1000,
        note_name(channel.pitch_millihz)
    ));
    let mut gates = Vec::new();
    if channel.tone_enabled {
        gates.push(if channel.tone_high {
            t!("debug-intv-sound-tone-high")
        } else {
            t!("debug-intv-sound-tone-low")
        });
    }
    if channel.noise_enabled {
        gates.push(t!("debug-intv-sound-noise-gate"));
    }
    ui.label(if gates.is_empty() {
        "—".to_owned()
    } else {
        gates.join(" · ")
    });
    ui.monospace(match channel.level {
        IntvSoundLevel::Fixed(level) => {
            t!(
                "debug-intv-sound-level-fixed",
                level = level.to_string(),
                raw = format!("${:02X}", channel.level_register)
            )
        }
        IntvSoundLevel::Envelope { shift: 0 } => {
            t!(
                "debug-intv-sound-level-env",
                raw = format!("${:02X}", channel.level_register)
            )
        }
        IntvSoundLevel::Envelope { shift } => {
            t!(
                "debug-intv-sound-level-env-shift",
                divisor = (1u8 << shift).to_string(),
                raw = format!("${:02X}", channel.level_register)
            )
        }
    });
    ui.monospace(channel.output.to_string());
    ui.end_row();
}

fn envelope_flags(shape: u8) -> String {
    let active: Vec<&str> = SHAPE_FLAGS
        .into_iter()
        .filter(|&(mask, _)| shape & mask != 0)
        .map(|(_, name)| name)
        .collect();
    if active.is_empty() {
        "—".to_owned()
    } else {
        active.join(" ")
    }
}

/// The nearest equal-tempered note, with A4 at 440 Hz.
fn note_name(millihz: u64) -> String {
    const FLOOR: u64 = 254_178;
    const BOUNDARIES: [u64; 12] = [
        269_292, 285_305, 302_270, 320_244, 339_286, 359_461, 380_836, 403_482, 427_474, 452_893,
        479_823, 508_355,
    ];
    const NAMES: [&str; 12] = [
        "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
    ];
    if millihz == 0 {
        return "—".to_owned();
    }
    let mut freq = millihz;
    let mut octave = 4_i32;
    while freq < FLOOR {
        freq *= 2;
        octave -= 1;
    }
    while freq >= 2 * FLOOR {
        freq /= 2;
        octave += 1;
    }
    let note = BOUNDARIES[..11].partition_point(|&limit| freq >= limit);
    format!("{}{octave}", NAMES[note])
}

#[cfg(test)]
mod tests {
    use egui::{Context, RawInput};

    use super::*;

    fn sample_view() -> IntvSoundView {
        IntvSoundView {
            ecs: None,
            main: IntvPsgView {
                base_address: 0x01f0,
                clock_hz: 1_789_773,
                registers: [
                    0xfe, 0x00, 0x7f, 0x10, 0x00, 0x00, 0x01, 0x02, 0x38, 0x0f, 0x0e, 0x0f, 0x20,
                    0x30, 0xff, 0x7e,
                ],
                channels: [
                    IntvSoundChannelView {
                        raw_period: 254,
                        period: 254,
                        pitch_millihz: 440_397,
                        tone_enabled: true,
                        noise_enabled: false,
                        tone_high: true,
                        level_register: 0x0f,
                        level: IntvSoundLevel::Fixed(15),
                        output: 32_767,
                    },
                    IntvSoundChannelView {
                        raw_period: 0,
                        period: 4096,
                        pitch_millihz: 27_310,
                        tone_enabled: true,
                        noise_enabled: true,
                        tone_high: false,
                        level_register: 0x20,
                        level: IntvSoundLevel::Envelope { shift: 1 },
                        output: 0,
                    },
                    IntvSoundChannelView {
                        raw_period: 0x17f,
                        period: 0x17f,
                        pitch_millihz: 292_063,
                        tone_enabled: false,
                        noise_enabled: false,
                        tone_high: false,
                        level_register: 0x30,
                        level: IntvSoundLevel::Envelope { shift: 0 },
                        output: 8_231,
                    },
                ],
                noise_raw_period: 15,
                noise_period: 15,
                noise_lfsr: 0x1_0001,
                envelope_period: 0x0210,
                envelope_shape: 0x0e,
                envelope_level: 11,
                envelope_rising: true,
                envelope_holding: false,
                port_a_output: false,
                port_b_output: false,
                port_a: 0xff,
                port_b: 0x7e,
                mix: 40_998,
            },
        }
    }

    #[test]
    fn sound_page_draws_populated_and_empty_snapshots() {
        let ctx = Context::default();
        let view = sample_view();
        let mut fitted = view.clone();
        fitted.ecs = Some(IntvPsgView {
            base_address: 0x00f0,
            ..view.main
        });
        for snapshot in [None, Some(&view), Some(&fitted)] {
            let mut output = ctx.run_ui(RawInput::default(), |ui| show(ui, snapshot));
            assert!(!output.shapes.is_empty());
            output.textures_delta.clear();
        }
    }

    #[test]
    fn note_and_shape_helpers_match_expected_labels() {
        assert_eq!(note_name(440_397), "A4");
        assert_eq!(note_name(27_310), "A0");
        assert_eq!(note_name(0), "—");
        assert_eq!(envelope_flags(0x0e), "CONT ATT ALT");
        assert_eq!(envelope_flags(0x00), "—");
    }
}
