// SPDX-License-Identifier: MPL-2.0
//! POKEY channels, timers, interrupts, pots and keyboard.

use egui::{Grid, Ui};
use top_host_api::{
    PokeyChannelView, PokeyClock, PokeyDistortion, PokeyMix, PokeyView, WorkspaceCommand,
};
use top_i18n::t;

const IRQ_NAMES: [&str; 8] = [
    "TIMER1", "TIMER2", "TIMER4", "SEROC", "SEROR", "SERIN", "KEY", "BREAK",
];
const AUDCTL_FLAGS: [(u8, &str); 8] = [
    (0x80, "POLY9"),
    (0x40, "CH1 φ2"),
    (0x20, "CH3 φ2"),
    (0x10, "CH1+2"),
    (0x08, "CH3+4"),
    (0x04, "HPF 1←3"),
    (0x02, "HPF 2←4"),
    (0x01, "÷114"),
];

pub(crate) fn show(ui: &mut Ui, view: Option<&PokeyView>) -> Option<WorkspaceCommand> {
    let Some(view) = view else {
        ui.label(t!("shell-pokey-unavailable"));
        return None;
    };
    let mut mix = view.mix;
    ui.weak(t!("shell-pokey-mix-note"));
    if mix != PokeyMix::default() && ui.button(t!("shell-pokey-reset")).clicked() {
        mix = PokeyMix::default();
    }
    for (index, voice) in view.channels.iter().enumerate() {
        ui.separator();
        ui.push_id(index, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(t!("shell-pokey-channel", number = index + 1));
                ui.checkbox(&mut mix.muted[index], t!("shell-pokey-mute"));
                ui.checkbox(&mut mix.solo[index], t!("shell-pokey-solo"));
            });
            channel(ui, voice, index);
        });
    }
    ui.separator();
    let flags: Vec<_> = AUDCTL_FLAGS
        .iter()
        .filter(|(bit, _)| view.audctl & bit != 0)
        .map(|&(_, name)| name)
        .collect();
    ui.monospace(format!("AUDCTL ${:02X} {}", view.audctl, flags.join(" · ")));
    interrupts(ui, view);
    pots(ui, view);
    keyboard(ui, view);
    (mix != view.mix).then_some(WorkspaceCommand::PokeyMix(mix))
}

fn channel(ui: &mut Ui, voice: &PokeyChannelView, index: usize) {
    ui.monospace(format!(
        "AUDF{n} ${:02X} · AUDC{n} ${:02X}",
        voice.audf,
        voice.audc,
        n = index + 1
    ));
    let (mut tone, gated) = match voice.distortion {
        PokeyDistortion::PureTone => (t!("shell-pokey-tone-pure"), false),
        PokeyDistortion::GatedTone => (t!("shell-pokey-tone-gated"), true),
        PokeyDistortion::Long { gated } => (t!("shell-pokey-noise-long"), gated),
        PokeyDistortion::Poly4 { gated } => (t!("shell-pokey-noise-poly4"), gated),
    };
    if gated {
        tone.push_str(" · poly5");
    }
    if voice.volume_only {
        tone = t!("shell-pokey-volume-only");
    }
    ui.label(tone);
    ui.label(t!(
        "shell-pokey-volume",
        volume = voice.volume,
        level = voice.level
    ));
    let clock = match voice.clock {
        PokeyClock::Input => t!("shell-pokey-clock-input"),
        PokeyClock::Div28 => "÷28".into(),
        PokeyClock::Div114 => "÷114".into(),
        PokeyClock::Linked => t!("shell-pokey-clock-linked"),
    };
    ui.label(t!(
        "shell-pokey-clock",
        clock = clock,
        counter = format!("${:02X}", voice.counter)
    ));
    if voice.low_of_pair {
        ui.weak(t!("shell-pokey-low-of-pair"));
    }
    if let Some(period) = voice.period {
        ui.label(t!("shell-pokey-period", clocks = period.to_string()));
    }
    if let Some(rate) = voice.pitch_millihz {
        ui.monospace(format!(
            "{}.{:03} Hz · {}",
            rate / 1000,
            rate % 1000,
            note_name(rate)
        ));
    }
}

/// The nearest equal-tempered note, with A4 at 440 Hz.
fn note_name(millihz: u64) -> String {
    // The quarter tone below C4, then the boundaries between its semitones.
    const FLOOR: u64 = 254_178;
    const BOUNDARIES: [u64; 12] = [
        269_292, 285_305, 302_270, 320_244, 339_286, 359_461, 380_836, 403_482, 427_474, 452_893,
        479_823, 508_355,
    ];
    const NAMES: [&str; 12] = [
        "C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B",
    ];
    if millihz == 0 {
        return "—".into();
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

fn interrupts(ui: &mut Ui, view: &PokeyView) {
    ui.separator();
    ui.strong(t!("shell-pokey-irq"));
    ui.monospace(format!(
        "IRQEN ${:02X} · IRQST ${:02X}",
        view.irqen, view.irqst
    ));
    Grid::new("pokey-irq").striped(true).show(ui, |ui| {
        ui.label("");
        ui.strong(t!("shell-pokey-enabled"));
        ui.strong(t!("shell-pokey-pending"));
        ui.end_row();
        for (bit, name) in IRQ_NAMES.into_iter().enumerate() {
            let mask = 1 << bit;
            ui.monospace(name);
            ui.monospace(if view.irqen & mask != 0 { "●" } else { "·" });
            // IRQST is active low.
            ui.monospace(if view.irqst & mask == 0 { "●" } else { "·" });
            ui.end_row();
        }
    });
}

fn pots(ui: &mut Ui, view: &PokeyView) {
    ui.separator();
    ui.strong(t!("shell-pokey-pots"));
    ui.monospace(format!("ALLPOT ${:02X}", view.allpot));
    Grid::new("pokey-pots").striped(true).show(ui, |ui| {
        for (index, pot) in view.pots.iter().enumerate() {
            ui.monospace(format!("POT{index} ${:02X}", pot.latch));
            if pot.tracking {
                ui.label(t!("shell-pokey-pot-tracking"));
            } else {
                ui.label("");
            }
            if pot.above_threshold {
                ui.label(t!("shell-pokey-pot-above"));
            }
            ui.end_row();
        }
    });
}

fn keyboard(ui: &mut Ui, view: &PokeyView) {
    ui.separator();
    ui.strong(t!("shell-pokey-keyboard"));
    ui.monospace(format!(
        "KBCODE ${:02X} · SCAN ${:02X} · SKCTL ${:02X} · SKSTAT ${:02X}",
        view.kbcode, view.scan, view.skctl, view.skstat
    ));
    // All but the input pin level are active low.
    for (bit, active_high, message) in [
        (0x80, false, "shell-pokey-framing-error"),
        (0x40, false, "shell-pokey-key-overrun"),
        (0x20, false, "shell-pokey-serial-overrun"),
        (0x10, true, "shell-pokey-serial-high"),
        (0x08, false, "shell-pokey-shift-down"),
        (0x04, false, "shell-pokey-key-down"),
        (0x02, false, "shell-pokey-serial-busy"),
    ] {
        if (view.skstat & bit != 0) == active_high {
            ui.label(t!(message));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_named_from_the_pitch() {
        assert_eq!(note_name(440_000), "A4");
        assert_eq!(note_name(261_626), "C4");
        assert_eq!(note_name(130_813), "C3");
        assert_eq!(note_name(499_377), "B4");
    }
}
