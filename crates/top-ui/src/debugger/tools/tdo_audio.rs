// SPDX-License-Identifier: MPL-2.0
//! DSPP and audio panel for a passive 3DO snapshot.

use crate::debugger::hardware::{bit, on_off};
use egui::{Grid, Ui};
use top_host_api::{
    TdoAudioChannelControl, TdoAudioChannelMonitor, TdoAudioDebug, TdoAudioDmaRequest,
    TdoAudioMixControl, TdoAudioMonitor,
};

/// 3DO audio panel with local presentation controls.
#[derive(Default)]
pub struct TdoAudioPanel {
    mix: TdoAudioMixControl,
}

impl TdoAudioPanel {
    /// Draw the panel and return the monitoring projection with current controls.
    ///
    /// # Panics
    /// Never panics; channel indices are bounded by the fixed EI (13), EO (4), and stereo DAC (2) arrays.
    pub fn show(&mut self, ui: &mut Ui, view: &TdoAudioDebug) -> TdoAudioMonitor {
        let dsp = &view.dspp;
        ui.heading("DSPP and audio");
        ui.monospace(format!(
            "Tick {} · PC ${:03X} · NR ${:04X} · Semaphore ${:05X}",
            view.cut.edge, dsp.pc, dsp.nr, dsp.semaphore,
        ));
        ui.monospace(format!(
            "Run {} · Sleep {} · Overrun {} · AUDLOCK {} · Counter {} / {}",
            bit(dsp.running),
            bit(dsp.sleeping),
            bit(dsp.overrun),
            bit(view.audlock),
            dsp.counter,
            dsp.reload,
        ));
        ui.horizontal(|ui| {
            ui.label(format!("Digital output {}", on_off(view.audout_enabled)));
            if ui.button("Reset mute / solo").clicked() {
                self.mix = TdoAudioMixControl::default();
            }
        });
        if let Some(burst) = view.active_dma {
            ui.label(format!(
                "MADAM DMA CRC {} · {} beats left",
                burst.channel, burst.beats_left
            ));
        }

        // Project meters before checkbox edits; re-project below so returned stereo reflects clicks immediately (grid converges next frame).
        let projected = view.monitor(&self.mix);
        Grid::new("3do audio channels")
            .striped(true)
            .show(ui, |ui| {
                for label in [
                    "Channel", "FIFO", "Flags", "DMA", "Peak", "RMS", "Mute", "Solo",
                ] {
                    ui.label(label);
                }
                ui.end_row();

                for (index, fifo) in view.ei.iter().enumerate() {
                    ui.label(format!("EI {index}"));
                    ui.monospace(fifo.fill.to_string());
                    fifo_flags(ui, fifo.underflow, "Underflow", fifo.end_of_dma, "EOD");
                    dma_cell(
                        ui,
                        fifo.dma,
                        if fifo.dma_eol_mode {
                            "EOL"
                        } else {
                            "EOD + empty"
                        },
                    );
                    monitor_cells(ui, projected.ei[index], &mut self.mix.ei[index]);
                }
                for (index, fifo) in view.eo.iter().enumerate() {
                    ui.label(format!("EO {index}"));
                    ui.monospace(fifo.fill.to_string());
                    fifo_flags(ui, fifo.overflow, "Overflow", fifo.flush, "Flush");
                    dma_cell(ui, fifo.dma, "—");
                    monitor_cells(ui, projected.eo[index], &mut self.mix.eo[index]);
                }
                for (side, label) in ["DAC L", "DAC R"].into_iter().enumerate() {
                    ui.label(label);
                    for _ in 0..3 {
                        ui.label("—");
                    }
                    monitor_cells(ui, projected.dac[side], &mut self.mix.dac[side]);
                }
            });
        let monitor = view.monitor(&self.mix);
        let [left, right] = monitor.stereo;
        ui.monospace(format!("Monitor L {left}  R {right}"));
        monitor
    }
}

fn fifo_flags(ui: &mut Ui, first: bool, first_label: &str, second: bool, second_label: &str) {
    ui.horizontal(|ui| {
        if first {
            ui.label(first_label);
        }
        if second {
            ui.label(second_label);
        }
        if !first && !second {
            ui.label("—");
        }
    });
}

fn dma_cell(ui: &mut Ui, dma: TdoAudioDmaRequest, mode: &str) {
    ui.horizontal(|ui| {
        ui.label(on_off(dma.enabled));
        if dma.requested {
            ui.label("Request");
        }
        ui.label(mode);
    });
}

fn monitor_cells(
    ui: &mut Ui,
    channel: TdoAudioChannelMonitor,
    control: &mut TdoAudioChannelControl,
) {
    ui.monospace(channel.signal.meter.peak.to_string());
    ui.monospace(channel.signal.meter.rms.to_string());
    ui.checkbox(&mut control.muted, "");
    ui.checkbox(&mut control.solo, "");
    ui.end_row();
}
