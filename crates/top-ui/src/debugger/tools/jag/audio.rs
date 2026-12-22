// SPDX-License-Identifier: MPL-2.0

use egui::{ScrollArea, Ui};
use top_host_api::{JagAudioView, JagHistory};
use top_i18n::t;

use super::super::{pce_audio_cd::row, snes_hw::waveform};

pub(super) fn show(ui: &mut Ui, view: &JagAudioView) {
    ScrollArea::vertical().show(ui, |ui| {
        let rate = view.sclk_millihz.map_or_else(
            || t!("debug-jag-sclk-idle"),
            |mhz| format!("{}.{:03} Hz", mhz / 1000, mhz % 1000),
        );
        let source = t!(if view.mode & 1 != 0 {
            "debug-jag-sclk-internal"
        } else {
            "debug-jag-sclk-external"
        });
        row(ui, t!("debug-jag-sclk"), format!("{rate} · {source}"));
        let [left, right] = view.receive;
        ui.monospace(format!(
            "SCLK ${:02X} · SMODE ${:02X} · RX L ${left:04X} / R ${right:04X}",
            view.divider, view.mode
        ));
        let [clock, select] = [view.clock, view.word_select]
            .map(|pin| pin.map_or('—', |high| if high { '1' } else { '0' }));
        ui.monospace(format!(
            "SCK {clock} · WS {select} · TX {}",
            u8::from(view.data)
        ));
        scope(ui, &t!("debug-jag-i2s-output"), &view.output);
        scope(ui, &t!("debug-jag-cdda-input"), &view.cd_input);
    });
}

fn scope(ui: &mut Ui, label: &str, history: &JagHistory<[i16; 2]>) {
    ui.strong(label);
    super::omitted(ui, history.omitted);
    if history.entries.is_empty() {
        ui.weak(t!("debug-jag-no-audio"));
        return;
    }
    for (channel, name) in ["L", "R"].into_iter().enumerate() {
        let samples: Vec<_> = history.entries.iter().map(|pair| pair[channel]).collect();
        if let Some(value) = samples.last() {
            ui.monospace(format!("{name}  {value:>6}"));
        }
        waveform(ui, &samples);
    }
}
