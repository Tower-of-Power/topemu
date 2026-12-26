// SPDX-License-Identifier: MPL-2.0
//! CD BIOS calls, newest first, with the drive traffic of the selected one.

use egui::{Grid, ScrollArea, TextStyle, Ui};
use top_host_api::{
    JagCdBiosCall, JagCdBiosEnd, JagCdBiosResult, JagCdBiosRow, JagCdBiosView, JagCdPlayer,
    JagCdTransport,
};
use top_i18n::t;

use super::cd::{disc_sector_row, dsa_row};

#[derive(Default)]
pub(super) struct Viewer {
    /// The start tick of the selected call.
    selected: Option<u64>,
}

impl Viewer {
    pub fn show(&mut self, ui: &mut Ui, view: &JagCdBiosView) {
        player(ui, t!("debug-jag-player-live"), &view.live);
        ui.separator();
        ui.weak(t!("debug-jag-bios-note"));
        super::omitted(ui, view.calls.omitted);
        let rows = &view.calls.entries;
        if rows.is_empty() {
            ui.label(t!("debug-jag-bios-empty"));
            return;
        }
        ui.weak(t!("debug-jag-bios-columns"));
        let row_height = ui.text_style_height(&TextStyle::Monospace);
        ScrollArea::both()
            .id_salt("jag_cd_bios_rows")
            .max_height(320.0)
            .show_rows(ui, row_height, rows.len(), |ui, range| {
                Grid::new("jag_cd_bios").striped(true).show(ui, |ui| {
                    for row in rows.iter().rev().skip(range.start).take(range.len()) {
                        self.row(ui, row);
                        ui.end_row();
                    }
                });
            });
        let selected = rows.iter().find(|row| Some(row.start) == self.selected);
        if let Some(row) = selected {
            ui.separator();
            player(
                ui,
                t!("debug-jag-player-entry", call = row.call.name()),
                &row.player,
            );
            traffic(ui, view, row);
        }
    }

    fn row(&mut self, ui: &mut Ui, row: &JagCdBiosRow) {
        ui.monospace(row.start.to_string());
        ui.monospace(
            row.return_pc
                .map_or_else(|| "—".into(), |pc| format!("${pc:06X}")),
        );
        let selected = self.selected == Some(row.start);
        if ui.selectable_label(selected, row.call.name()).clicked() {
            self.selected = (!selected).then_some(row.start);
        }
        ui.monospace(arguments(row));
        ui.monospace(result(row.end));
        ui.monospace(match row.end {
            JagCdBiosEnd::Running => t!("debug-jag-bios-running"),
            JagCdBiosEnd::Reset { .. } => t!("debug-jag-bios-reset"),
            JagCdBiosEnd::Abandoned { .. } => t!("debug-jag-bios-abandoned"),
            JagCdBiosEnd::Returned { at, .. } => at.saturating_sub(row.start).to_string(),
        });
    }
}

fn player(ui: &mut Ui, heading: String, sample: &JagCdPlayer) {
    let transport = t!(match sample.transport {
        JagCdTransport::Reset => "debug-jag-player-reset",
        JagCdTransport::TrayOpen => "shell-pce-tray-open",
        JagCdTransport::NoDisc => "shell-pce-no-disc",
        JagCdTransport::SpinUp => "debug-jag-player-spin-up",
        JagCdTransport::Stopped => "shell-pce-stopped",
        JagCdTransport::Seeking => "debug-jag-player-seeking",
        JagCdTransport::Playing => "shell-pce-playing",
        JagCdTransport::Paused => "shell-pce-paused",
    });
    ui.horizontal_wrapped(|ui| {
        ui.strong(heading);
        ui.label(transport);
        ui.label(t!("debug-jag-player-volume", volume = sample.volume));
        ui.label(t!(if sample.to_jerry {
            "debug-jag-bios-jerry-on"
        } else {
            "debug-jag-bios-jerry-off"
        }));
    });
    if let Some(q) = sample.position {
        let msf = |frames: u32| {
            format!(
                "{:02}:{:02}:{:02}",
                frames / 4500,
                frames / 75 % 60,
                frames % 75
            )
        };
        let kind = t!(if q.data {
            "debug-jag-bios-data"
        } else {
            "debug-jag-bios-audio"
        });
        ui.monospace(t!(
            "debug-jag-player-position",
            track = q.track,
            index = q.index,
            kind = kind,
            relative = msf(q.relative),
            absolute = msf(q.absolute),
        ));
    } else if matches!(
        sample.transport,
        JagCdTransport::Playing | JagCdTransport::Paused
    ) {
        ui.weak(t!("debug-jag-player-no-position"));
    }
    let pc = |pc: Option<u32>| pc.map_or_else(|| "—".into(), |pc| format!("${pc:06X}"));
    ui.horizontal_wrapped(|ui| {
        ui.monospace(format!(
            "SBCNTRL ${:08X} · SUBDATA ${:04X}",
            sample.sub_control, sample.sub_data
        ));
        ui.monospace(format!(
            "DSP PC {} · GPU PC {}",
            pc(sample.dsp_pc),
            pc(sample.gpu_pc)
        ));
    });
}

/// The drive words and sectors recorded while the call ran.
fn traffic(ui: &mut Ui, view: &JagCdBiosView, row: &JagCdBiosRow) {
    ui.strong(t!("debug-jag-bios-traffic", call = row.call.name()));
    if let Some(version) = row.version {
        let word = format!("${version:04X}");
        ui.label(t!("debug-jag-bios-version", word = word));
    }
    super::omitted(ui, view.dsa.omitted.saturating_add(view.sectors.omitted));
    let during = row.start..=row.end.at().unwrap_or(u64::MAX);
    let mut words = view
        .dsa
        .entries
        .iter()
        .filter(|(at, _)| during.contains(at))
        .peekable();
    let mut sectors = view
        .sectors
        .entries
        .iter()
        .filter(|sector| during.contains(&sector.at))
        .peekable();
    if words.peek().is_none() && sectors.peek().is_none() {
        ui.label(t!("debug-jag-bios-no-traffic"));
        return;
    }
    ScrollArea::vertical()
        .id_salt("jag_cd_bios_traffic")
        .show(ui, |ui| {
            for &(at, word) in words {
                dsa_row(ui, at, word);
            }
            for sector in sectors {
                disc_sector_row(ui, sector);
            }
        });
}

fn result(end: JagCdBiosEnd) -> String {
    match end {
        JagCdBiosEnd::Returned {
            result: JagCdBiosResult::ErrFlag(value),
            ..
        } => format!("err_flag ${value:08X}"),
        JagCdBiosEnd::Returned {
            result: JagCdBiosResult::Pointers([a0, a1]),
            ..
        } => format!("A0 ${a0:08X}  A1 ${a1:08X}"),
        _ => "—".into(),
    }
}

/// The registers the call documents, raw, with the documented values named.
fn arguments(row: &JagCdBiosRow) -> String {
    let [d0, d1, d2] = row.data;
    let [a0, a1] = row.address;
    let word = d0 & 0xffff;
    match row.call {
        JagCdBiosCall::Init
        | JagCdBiosCall::InitMarker
        | JagCdBiosCall::InitFast
        | JagCdBiosCall::ReadToc => format!("A0 ${a0:08X}"),
        JagCdBiosCall::Mode => {
            let speed = if word & 1 == 0 {
                t!("debug-jag-bios-single")
            } else {
                t!("debug-jag-bios-double")
            };
            let kind = if word & 2 == 0 {
                t!("debug-jag-bios-audio")
            } else {
                t!("debug-jag-bios-data")
            };
            format!("D0 ${word:04X}  {speed}, {kind}")
        }
        JagCdBiosCall::Jeri => {
            let route = if word == 0 {
                t!("debug-jag-bios-jerry-off")
            } else {
                t!("debug-jag-bios-jerry-on")
            };
            format!("D0 ${word:04X}  {route}")
        }
        JagCdBiosCall::Spin => format!("{}  D1 ${:04X}", wait(word), d1 & 0xffff),
        JagCdBiosCall::Stop
        | JagCdBiosCall::Mute
        | JagCdBiosCall::Unmute
        | JagCdBiosCall::Pause
        | JagCdBiosCall::Unpause => wait(word),
        JagCdBiosCall::Read => {
            let [_, minutes, seconds, frames] = d0.to_be_bytes();
            let seek = if d0 >> 31 == 0 {
                String::new()
            } else {
                format!("  {}", t!("debug-jag-bios-seek"))
            };
            format!(
                "D0 ${d0:08X}  {minutes:02}:{seconds:02}:{frames:02}{seek}  \
                 A0 ${a0:08X}  A1 ${a1:08X}  D1 ${d1:08X}  D2 ${d2:08X}"
            )
        }
        JagCdBiosCall::Oversample => match word {
            0..=3 => format!("D0 ${word:04X}  {}×", 1 << word),
            _ => format!("D0 ${word:04X}"),
        },
        JagCdBiosCall::Ack
        | JagCdBiosCall::StopRead
        | JagCdBiosCall::Setup
        | JagCdBiosCall::Pointer
        | JagCdBiosCall::SwitchDisc => "—".into(),
    }
}

fn wait(word: u32) -> String {
    match word {
        0 => format!("D0 $0000  {}", t!("debug-jag-bios-at-once")),
        1 => format!("D0 $0001  {}", t!("debug-jag-bios-wait")),
        _ => format!("D0 ${word:04X}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(call: JagCdBiosCall, data: [u32; 3]) -> JagCdBiosRow {
        JagCdBiosRow {
            start: 1,
            call,
            return_pc: None,
            data,
            address: [0x4000, 0x8000],
            version: None,
            player: JagCdPlayer::default(),
            end: JagCdBiosEnd::Running,
        }
    }

    #[test]
    fn only_documented_registers_and_values_are_shown() {
        let text = |call, d0| arguments(&row(call, [d0, 2, 3]));
        assert_eq!(text(JagCdBiosCall::Ack, 9), "—");
        assert_eq!(text(JagCdBiosCall::Init, 9), "A0 $00004000");
        assert_eq!(text(JagCdBiosCall::Stop, 7), "D0 $0007");
        assert_eq!(text(JagCdBiosCall::Oversample, 2), "D0 $0002  4×");
        assert_eq!(text(JagCdBiosCall::Oversample, 4), "D0 $0004");
        assert!(text(JagCdBiosCall::Spin, 5).ends_with("D1 $0002"));
        let read = text(JagCdBiosCall::Read, 0x0002_1e05);
        assert!(read.starts_with("D0 $00021E05  02:30:05  A0 $00004000"));
        assert!(read.ends_with("D1 $00000002  D2 $00000003"));
    }
}
