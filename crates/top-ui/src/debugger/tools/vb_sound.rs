// SPDX-License-Identifier: MPL-2.0
//! The Virtual Boy sound chip (VSU): the six channels, channel 5 sweep and
//! modulation, channel 6 noise, the five wave tables and the modulation table.
//! The snapshot comes from the probe; this module only paints it.
//!
//! Hardware register and flag names are not translated.

use egui::{Color32, Grid, Pos2, Rect, ScrollArea, Sense, Ui, vec2};
use top_host_api::{VB_TABLE_STEPS, VbSoundChannelView, VbSoundView};
use top_i18n::t;

/// Height of each wave-table sparkline strip.
const WAVE_HEIGHT: f32 = 28.;
/// Width of each wave-table step bar.
const WAVE_BAR_WIDTH: f32 = 5.;

pub(super) fn show(ui: &mut Ui, view: Option<&VbSoundView>) {
    let Some(view) = view else {
        ui.label(t!("debug-vb-sound-none"));
        return;
    };
    ScrollArea::both()
        .id_salt("vb sound")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let [left, right] = view.output;
            ui.monospace(format!(
                "MIX  L {left:>3}/685   R {right:>3}/685   PHASE {:>3}/120",
                view.sample_phase
            ));
            ui.separator();
            ui.strong(t!("debug-vb-sound-channels"));
            channels(ui, view);
            ui.separator();
            ui.strong(t!("debug-vb-sound-sweep"));
            sweep(ui, view);
            ui.separator();
            ui.strong(t!("debug-vb-sound-noise"));
            noise(ui, view);
            ui.separator();
            ui.strong(t!("debug-vb-sound-waves"));
            wave_tables(ui, view);
            ui.separator();
            ui.strong(t!("debug-vb-sound-modulation"));
            modulation_table(ui, &view.modulation, view.sweep.position);
        });
}

fn channel_source(index: usize, ch: &VbSoundChannelView, noise_tap: u8) -> String {
    if index == 5 {
        format!("TAP {} (bit {noise_tap})", ch.function())
    } else if ch.wave < 5 {
        format!("W{} [{:02}]", ch.wave, ch.step)
    } else {
        format!("NONE ({})", ch.wave)
    }
}

fn envelope_text(ch: &VbSoundChannelView) -> String {
    let dir = if ch.envelope_grows() { '+' } else { '-' };
    let mode = match (ch.envelope_enabled(), ch.envelope_repeats()) {
        (true, true) => "ON RPT",
        (true, false) => "ON",
        (false, _) => "OFF",
    };
    format!(
        "{:>2}/15 (init {:>2} {dir} step {} {mode})",
        ch.envelope,
        ch.envelope_initial(),
        ch.envelope_step()
    )
}

fn channels(ui: &mut Ui, view: &VbSoundView) {
    Grid::new("vb sound channels").striped(true).show(ui, |ui| {
        for heading in [
            "CH", "STATE", "L/R", "FREQ", "SOURCE", "ENVELOPE", "INT", "OUT L/R",
        ] {
            ui.strong(heading);
        }
        ui.end_row();

        for (index, ch) in view.channels.iter().enumerate() {
            let number = index + 1;
            let state = if ch.enabled() {
                if ch.auto_stop() { "ON AUTO" } else { "ON" }
            } else {
                "OFF"
            };
            let [l, r] = ch.levels();
            let [out_l, out_r] = ch.outputs;
            ui.add_enabled_ui(ch.enabled(), |ui| ui.monospace(format!("S{number}")));
            ui.monospace(state);
            ui.monospace(format!("{l:>2}/{r:<2}"));
            if ch.frequency == ch.written_frequency {
                ui.monospace(format!("{:03X}", ch.frequency));
            } else {
                ui.monospace(format!(
                    "{:03X} ({:03X})",
                    ch.frequency, ch.written_frequency
                ));
            }
            ui.monospace(channel_source(index, ch, view.noise_tap));
            ui.monospace(envelope_text(ch));
            ui.monospace(format!("{:>2}", ch.interval()));
            ui.monospace(format!("{out_l:>4}/{out_r:<4}"));
            ui.end_row();
        }
    });
}

fn sweep(ui: &mut Ui, view: &VbSoundView) {
    let ch5 = &view.channels[4];
    let fn_bits = ch5.function();
    let enabled = fn_bits & 4 != 0;
    let repeat = fn_bits & 2 != 0;
    let modulation = fn_bits & 1 != 0;
    let mode = if modulation {
        if repeat { "MOD RPT" } else { "MOD" }
    } else if view.sweep.rise {
        "SWEEP +"
    } else {
        "SWEEP -"
    };
    let clock = if view.sweep.slow_clock {
        "7.68 ms"
    } else {
        "0.96 ms"
    };
    ui.monospace(format!(
        "{}  {mode}  CLK {clock}  INT {}  SHIFT {}  POS {:>2}/32  NEXT {:03X}  FRAME {}/{}",
        if enabled { "ON " } else { "OFF" },
        view.sweep.interval,
        view.sweep.shift,
        view.sweep.position,
        view.sweep.next,
        view.sweep.clocks,
        view.sweep.frame,
    ));
}

fn noise(ui: &mut Ui, view: &VbSoundView) {
    let ch6 = &view.channels[5];
    ui.monospace(format!(
        "LFSR {:04X}  TAP {} (bit {})  SAMPLE {:>2}",
        view.noise,
        ch6.function(),
        view.noise_tap,
        ch6.sample
    ));
}

fn wave_tables(ui: &mut Ui, view: &VbSoundView) {
    let bar_fill = Color32::from_rgb(200, 48, 48);
    let bg_fill = Color32::from_gray(24);
    Grid::new("vb wave tables").show(ui, |ui| {
        for (table, samples) in view.waves.iter().enumerate() {
            ui.monospace(format!("W{table}"));
            let width = f32::from(u8::try_from(VB_TABLE_STEPS).unwrap_or(32)) * WAVE_BAR_WIDTH;
            let (rect, _) = ui.allocate_exact_size(vec2(width, WAVE_HEIGHT), Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(rect, 0., bg_fill);
            for (step, &sample) in samples.iter().enumerate() {
                let level = f32::from(sample & 0x3f) / 63.;
                let height = level * (WAVE_HEIGHT - 2.);
                let x = rect.left() + f32::from(u8::try_from(step).unwrap_or(0)) * WAVE_BAR_WIDTH;
                let bar = Rect::from_min_max(
                    Pos2::new(x, rect.bottom() - height),
                    Pos2::new(x + WAVE_BAR_WIDTH - 1., rect.bottom()),
                );
                painter.rect_filled(bar, 0., bar_fill);
            }
            ui.end_row();
        }
    });
}

fn modulation_table(ui: &mut Ui, modulation: &[i8; VB_TABLE_STEPS], position: u8) {
    Grid::new("vb modulation table").show(ui, |ui| {
        for (row, chunk) in modulation.chunks(8).enumerate() {
            let base = row * 8;
            ui.monospace(format!("{base:02}:"));
            for (offset, &delta) in chunk.iter().enumerate() {
                let idx = base + offset;
                let text = format!("{delta:+4}");
                if usize::from(position) == idx {
                    ui.strong(text);
                } else {
                    ui.monospace(text);
                }
            }
            ui.end_row();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_view() -> VbSoundView {
        let mut view = VbSoundView {
            noise: 0x3a5f,
            noise_tap: 13,
            sample_phase: 42,
            output: [400, 220],
            ..VbSoundView::default()
        };
        view.channels[0] = VbSoundChannelView {
            control: 0xa5,
            level: 0xf8,
            written_frequency: 0x300,
            frequency: 0x300,
            envelope0: 0xf4,
            envelope1: 0x03,
            wave: 0,
            envelope: 12,
            step: 5,
            divider: 1024,
            interval_clocks: 100,
            envelope_clocks: 200,
            sample: 50,
            outputs: [1150, 650],
        };
        view.channels[4].control = 0x80;
        view.channels[4].written_frequency = 0x200;
        view.channels[4].frequency = 0x210;
        view.channels[4].envelope1 = 0x70;
        view.channels[5].control = 0x80;
        view.channels[5].envelope1 = 0x20;
        view.channels[5].sample = 63;
        view.sweep.position = 4;
        view.waves[0][0] = 63;
        view.modulation[4] = -12;
        view
    }

    #[test]
    fn sound_view_helpers_format_text() {
        let view = sample_view();
        assert_eq!(channel_source(0, &view.channels[0], 13), "W0 [05]");
        assert_eq!(channel_source(5, &view.channels[5], 13), "TAP 2 (bit 13)");
        assert_eq!(
            envelope_text(&view.channels[0]),
            "12/15 (init 15 - step 4 ON RPT)"
        );
    }

    #[test]
    fn every_sound_view_can_be_painted() {
        let ctx = egui::Context::default();
        let populated = sample_view();
        for view in [None, Some(&VbSoundView::default()), Some(&populated)] {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| show(ui, view));
            output.textures_delta.clear();
            assert!(!output.shapes.is_empty());
        }
    }
}
