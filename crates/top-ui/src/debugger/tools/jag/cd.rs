// SPDX-License-Identifier: MPL-2.0

use egui::{CollapsingHeader, ScrollArea, Ui};
use top_host_api::{JagCdView, JagDsaWord, JagSector};
use top_i18n::t;

use super::super::pce_audio_cd::{row, sector_row, toc_from};

pub(super) fn show(ui: &mut Ui, view: &JagCdView) {
    ScrollArea::vertical().show(ui, |ui| {
        let disc = if view.open {
            t!("shell-pce-tray-open")
        } else {
            view.disc.map_or_else(
                || t!("shell-pce-no-disc"),
                |disc| (u32::from(disc) + 1).to_string(),
            )
        };
        row(ui, t!("debug-jag-disc"), disc);
        row(ui, t!("debug-jag-fifo"), format!("{}/16", view.fifo.len()));
        let low = view
            .latched_low
            .map_or_else(|| "—".into(), |word| format!("${word:04X}"));
        row(ui, t!("debug-jag-fifo-low"), low);
        ui.monospace(format!("STATUS ${:08X}", view.status));
        if !view.fifo.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for &word in &view.fifo {
                    ui.monospace(format!("{word:08X}"));
                }
            });
        }
        for (index, session) in view.sessions.iter().enumerate() {
            ui.push_id(index, |ui| {
                ui.collapsing(t!("debug-jag-toc-session", session = index + 1), |ui| {
                    toc_from(ui, session.first_track, session.lead_out, &session.tracks);
                });
            });
        }
        CollapsingHeader::new(t!("debug-jag-dsa"))
            .default_open(true)
            .show(ui, |ui| {
                super::omitted(ui, view.dsa.omitted);
                ui.weak(t!("shell-pce-tick"));
                for &(at, word) in view.dsa.entries.iter().rev() {
                    dsa_row(ui, at, word);
                }
            });
        CollapsingHeader::new(t!("shell-pce-sectors"))
            .default_open(true)
            .show(ui, |ui| {
                super::omitted(ui, view.sectors.omitted);
                ui.weak(t!("shell-pce-sector-columns"));
                for sector in view.sectors.entries.iter().rev() {
                    disc_sector_row(ui, sector);
                }
            });
    });
}

pub(super) fn dsa_row(ui: &mut Ui, at: u64, word: JagDsaWord) {
    let (direction, value) = match word {
        JagDsaWord::Command(value) => (t!("debug-jag-dsa-command"), value),
        JagDsaWord::Response(value) => (t!("debug-jag-dsa-response"), value),
    };
    ui.monospace(format!("{at:>14}  {direction}  ${value:04X}"));
}

pub(super) fn disc_sector_row(ui: &mut Ui, sector: &JagSector) {
    ui.horizontal(|ui| {
        sector_row(ui, sector.at, sector.frame, sector.readable);
        if let Some(disc) = sector.disc {
            ui.weak(t!("debug-jag-sector-disc", disc = u32::from(disc) + 1));
        }
    });
}
