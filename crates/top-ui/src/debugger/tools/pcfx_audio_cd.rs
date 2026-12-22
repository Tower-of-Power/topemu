// SPDX-License-Identifier: MPL-2.0

use egui::{Grid, ScrollArea, Ui};
use top_host_api::{PcfxAudioCdCounters, PcfxAudioView, PcfxCdView, WorkspaceCommand};
use top_i18n::t;

use super::pce_audio_cd::{cdb, disc_name, hex, lba_msf, phase_name, playback_name, psg, row, toc};

pub(super) fn audio(ui: &mut Ui, view: &PcfxAudioView) -> Option<WorkspaceCommand> {
    let muted = ScrollArea::vertical()
        .show(ui, |ui| {
            let muted = psg(ui, &view.psg);
            ui.separator();
            ui.heading("ADPCM");
            Grid::new("soundbox-adpcm").show(ui, |ui| {
                row(ui, "R10", format!("{:02X}", view.control));
                row(
                    ui,
                    t!("shell-pcfx-adpcm-timing"),
                    format!("{} / {}", view.countdown, view.next_due_half),
                );
                if let Some(counters) = view.counters {
                    row(
                        ui,
                        t!("shell-pcfx-adpcm-words"),
                        counters.adpcm_words.to_string(),
                    );
                }
            });
            for (index, channel) in view.channels.iter().enumerate() {
                ui.strong(t!("shell-pce-channel", n = index));
                Grid::new(("soundbox-channel", index)).show(ui, |ui| {
                    row(
                        ui,
                        t!("shell-pce-decoder"),
                        format!("{} / {}", channel.predictor, channel.step_index),
                    );
                    row(ui, "DAC", format!("{:03X}", channel.dac_code));
                    row(
                        ui,
                        t!("shell-pcfx-adpcm-word-nibble"),
                        channel.word.map_or_else(
                            || "—".into(),
                            |word| format!("{word:04X} / {}", channel.nibble),
                        ),
                    );
                    row(
                        ui,
                        t!("shell-pcfx-adpcm-step"),
                        format!("{} / {}", channel.pending.0, channel.pending.1),
                    );
                    row(ui, "VOL L/R", hex(&channel.volume));
                    row(
                        ui,
                        "L/R",
                        format!("{} / {}", channel.level[0], channel.level[1]),
                    );
                });
            }
            ui.separator();
            Grid::new("soundbox-line").show(ui, |ui| {
                row(ui, "CD-DA", format!("{} / {}", view.line[0], view.line[1]));
                row(ui, "R15 / R16", hex(&view.line_volume));
                cdda_counters(ui, view.counters);
            });
            muted
        })
        .inner;
    (muted != view.psg.muted).then_some(WorkspaceCommand::PcfxPsgMute(muted))
}

pub(super) fn cd(ui: &mut Ui, view: &PcfxCdView) {
    ScrollArea::vertical().show(ui, |ui| {
        Grid::new("king-cd").show(ui, |ui| {
            row(ui, t!("shell-pce-tick"), view.cut.edge.to_string());
            row(ui, t!("shell-pce-phase"), phase_name(view.phase));
            row(
                ui,
                t!("shell-pce-disc"),
                disc_name(view.tray_open, view.disc),
            );
            row(ui, "CD-DA", playback_name(view.playback));
            row(
                ui,
                t!("shell-pcfx-next-audio"),
                format!("{} / {}", view.next_audio_lba, lba_msf(view.next_audio_lba)),
            );
            row(
                ui,
                t!("shell-pcfx-cd-sample"),
                view.sample_index.to_string(),
            );
            row(
                ui,
                "R04 / R08",
                format!("{:02X} / {:02X}", view.scsi_lines, view.subcode),
            );
            row(
                ui,
                t!("shell-pcfx-scsi-status"),
                format!("{:02X} / {}", view.status, hex(&view.sense)),
            );
            row(
                ui,
                t!("shell-pcfx-next-read"),
                format!(
                    "{} / {} / {}",
                    view.next_read_lba,
                    lba_msf(view.next_read_lba),
                    view.read_timer
                ),
            );
            row(
                ui,
                t!("shell-pce-queue"),
                format!("{} / {}", view.sectors_remaining, view.fifo_bytes),
            );
            cdda_counters(ui, view.counters);
        });
        if view.cdb_len != 0 {
            ui.label(t!("shell-pcfx-cdb"));
            let bytes = &view.cdb[..usize::from(view.cdb_len).min(view.cdb.len())];
            cdb(ui, "", bytes, view.command_name);
        }
        ui.collapsing(t!("shell-pce-toc"), |ui| {
            toc(ui, view.lead_out, &view.tracks);
        });
        ui.collapsing(t!("shell-pcfx-king-registers"), |ui| {
            Grid::new("king-scsi-registers").show(ui, |ui| {
                for (register, value) in view.registers {
                    row(ui, format!("R{register:02X}"), format!("{value:08X}"));
                }
            });
        });
    });
}

fn cdda_counters(ui: &mut Ui, counters: Option<PcfxAudioCdCounters>) {
    if let Some(counters) = counters {
        row(
            ui,
            t!("shell-pcfx-cdda-pairs"),
            format!("{} / {}", counters.cdda_pairs, counters.cdda_nonzero_pairs),
        );
    }
}
