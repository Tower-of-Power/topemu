// SPDX-License-Identifier: MPL-2.0

use egui::{Grid, ScrollArea, Ui};
use top_host_api::{
    PceAdpcmView, PceAudioView, PceCdPhase, PceCdPlayback, PceCdTrack, PceCdView, WorkspaceCommand,
};
use top_i18n::t;

pub(super) fn audio(ui: &mut Ui, view: &PceAudioView) -> Option<WorkspaceCommand> {
    let mut muted = view.muted;
    ScrollArea::vertical().show(ui, |ui| {
        muted = psg(ui, view);
        if let Some(view) = &view.adpcm {
            adpcm(ui, view);
        }
    });
    (muted != view.muted).then_some(WorkspaceCommand::PcePsgMute(muted))
}

pub(super) fn psg(ui: &mut Ui, view: &PceAudioView) -> [bool; 6] {
    let mut muted = view.muted;
    ui.weak(t!("shell-pce-listening"));
    ui.monospace(format!(
        "SEL {:X}  BAL {:02X}  LFOF {:02X}  LFOC {:02X}  L/R {}/{}",
        view.selected,
        view.global_volume,
        view.lfo_frequency,
        view.lfo_control,
        view.stem[0],
        view.stem[1]
    ));
    for (index, voice) in view.voices.iter().enumerate() {
        ui.push_id(index, |ui| {
            ui.separator();
            ui.horizontal(|ui| {
                ui.strong(t!("shell-pce-channel", n = index));
                ui.checkbox(&mut muted[index], t!("shell-pce-mute"));
                ui.label(t!(if !voice.enabled {
                    "shell-pce-off"
                } else if voice.dda_mode {
                    "shell-pce-dda"
                } else if voice.noise.is_some_and(|noise| noise.enabled) {
                    "shell-pce-noise"
                } else {
                    "shell-pce-wave"
                }));
            });
            ui.monospace(format!(
                "FREQ {:03X}  VOL {:02X}  BAL {:02X}  DDA {:02X}  DAC {:02X}  L/R {}/{}",
                voice.frequency,
                voice.volume,
                voice.balance,
                voice.dda_latch,
                voice.sample,
                voice.output[0],
                voice.output[1]
            ));
            ui.monospace(t!(
                "shell-pce-psg-counter",
                counter = voice.counter,
                period = voice.period
            ));
            if let Some(noise) = voice.noise {
                ui.monospace(format!(
                    "NOISE {:02X}  LFSR {:05X}  DIV {}  OUT {}",
                    noise.data,
                    noise.lfsr,
                    noise.counter,
                    u8::from(noise.output)
                ));
            }
            let wave = hex(&voice.wave);
            ui.monospace(t!(
                "shell-pce-wave-position",
                position = format!("{:02X}", voice.wave_address),
                wave = wave
            ));
        });
    }
    muted
}

fn adpcm(ui: &mut Ui, view: &PceAdpcmView) {
    ui.separator();
    ui.heading("ADPCM");
    ui.label(t!(if view.playing {
        "shell-pce-playing"
    } else {
        "shell-pce-stopped"
    }));
    Grid::new("pce-adpcm").show(ui, |ui| {
        row(
            ui,
            t!("shell-pce-pointers"),
            format!(
                "{:04X} / {:04X} / {:04X}",
                view.address, view.read_pointer, view.write_pointer
            ),
        );
        row(ui, t!("shell-pce-length"), view.length.to_string());
        row(
            ui,
            "CTRL / RATE / DIV / STAT",
            format!(
                "{:02X} / {:02X} / {} / {:02X}",
                view.control,
                view.rate,
                u16::from(view.divider_minus_one) + 1,
                view.flags
            ),
        );
        row(
            ui,
            t!("shell-pce-decoder"),
            format!("{} / {}", view.predictor, view.step_index),
        );
        row(
            ui,
            t!("shell-pce-nibble"),
            t!(if view.low_nibble {
                "shell-pce-low"
            } else {
                "shell-pce-high"
            }),
        );
        row(
            ui,
            t!("shell-pce-buffers"),
            format!("{:02X} / {:02X}", view.read_buffer, view.write_buffer),
        );
        row(ui, "DMA", format!("{:02X}", view.dma_control));
        row(
            ui,
            t!("shell-pce-adpcm-timing"),
            format!(
                "{} / {} / {} / {}",
                tick(view.read_at),
                tick(view.write_at),
                tick(view.dma_at),
                tick(view.phase_at)
            ),
        );
        row(ui, t!("shell-pce-adpcm-phase"), view.phase.to_string());
    });
}

pub(super) fn cd(ui: &mut Ui, view: &PceCdView) -> Option<WorkspaceCommand> {
    let mut tracing = view.tracing;
    ui.checkbox(&mut tracing, t!("shell-pce-cd-trace"));
    ScrollArea::vertical().show(ui, |ui| {
        drive(ui, view);
        ui.collapsing(t!("shell-pce-toc"), |ui| {
            toc(ui, view.lead_out, &view.tracks);
        });
        ui.collapsing(t!("shell-pce-commands"), |ui| {
            ui.weak(t!("shell-pce-tick"));
            for command in view.commands.iter().rev() {
                let bytes = &command.bytes[..usize::from(command.len).min(command.bytes.len())];
                let prefix = format!("{:>14}  ", command.at);
                cdb(ui, &prefix, bytes, command.name);
            }
        });
        if view.tracing {
            ui.collapsing(t!("shell-pce-phases"), |ui| {
                ui.weak(t!("shell-pce-tick"));
                for &(at, phase) in view.phases.iter().rev() {
                    let name = phase_name(phase);
                    ui.monospace(format!("{at:>14}  {name}"));
                }
            });
            ui.collapsing(t!("shell-pce-sectors"), |ui| {
                ui.weak(t!("shell-pce-sector-columns"));
                for sector in view.sectors.iter().rev() {
                    sector_row(
                        ui,
                        sector.at,
                        sector.lba.saturating_add(150),
                        sector.readable,
                    );
                }
            });
        }
        if let Some(card) = &view.arcade {
            ui.collapsing(t!("shell-pce-arcade"), |ui| {
                ui.monospace(format!(
                    "ALU {:08X}  SHIFT {:X}  ROTATE {:X}",
                    card.alu, card.shift, card.rotate
                ));
                Grid::new("pce-arcade").show(ui, |ui| {
                    for label in [
                        t!("shell-pce-port"),
                        t!("shell-pce-base"),
                        t!("shell-pce-offset"),
                        t!("shell-pce-increment"),
                        "CTRL".into(),
                        t!("shell-pce-address"),
                    ] {
                        ui.strong(label);
                    }
                    ui.end_row();
                    for (i, port) in card.ports.iter().enumerate() {
                        ui.label(i.to_string());
                        ui.monospace(format!("{:06X}", port.base));
                        ui.monospace(format!("{:04X}", port.offset));
                        ui.monospace(format!("{:04X}", port.increment));
                        ui.monospace(format!("{:02X}", port.control));
                        ui.monospace(format!("{:06X}", port.address));
                        ui.end_row();
                    }
                });
            });
        }
    });
    (tracing != view.tracing).then_some(WorkspaceCommand::PceCdTrace(tracing))
}

fn drive(ui: &mut Ui, view: &PceCdView) {
    Grid::new("pce-cd").show(ui, |ui| {
        row(ui, t!("shell-pce-tick"), view.cut.edge.to_string());
        row(ui, t!("shell-pce-phase"), phase_name(view.phase));
        row(ui, "CD-DA", playback_name(view.playback));
        row(
            ui,
            t!("shell-pce-position"),
            format!("{} / {}", view.lba, lba_msf(view.lba)),
        );
        row(
            ui,
            t!("shell-pce-cd-sample"),
            format!("{} / {}", view.frame, view.subcode_symbol),
        );
        row(
            ui,
            t!("shell-pce-disc"),
            disc_name(view.tray_open, view.disc),
        );
        row(
            ui,
            t!("shell-pce-bram"),
            t!(if view.bram_locked {
                "shell-pce-locked"
            } else {
                "shell-pce-unlocked"
            }),
        );
        row(
            ui,
            t!("shell-pce-next-sector"),
            view.sector_deadline.map_or_else(
                || "—".into(),
                |at| format!("{} / {} / {at}", view.next_lba, lba_msf(view.next_lba)),
            ),
        );
        row(
            ui,
            t!("shell-pce-queue"),
            format!("{} / {}", view.sectors_remaining, view.fifo_bytes),
        );
        row(
            ui,
            t!("shell-pce-fader"),
            format!("${:02X} / {}", view.fader, view.fade_left),
        );
        row(ui, "$1800–$180F", hex(&view.registers));
    });
}

pub(super) fn toc(ui: &mut Ui, lead_out: Option<u32>, tracks: &[PceCdTrack]) {
    let Some(lead_out) = lead_out else {
        ui.label(t!("shell-pce-no-disc"));
        return;
    };
    toc_from(ui, 1, lead_out, tracks);
}

pub(super) fn toc_from(ui: &mut Ui, first_track: u8, lead_out: u32, tracks: &[PceCdTrack]) {
    Grid::new("pce-toc").show(ui, |ui| {
        for label in [
            t!("shell-pce-track"),
            t!("shell-pce-kind"),
            "LBA".into(),
            "MSF".into(),
        ] {
            ui.strong(label);
        }
        ui.end_row();
        for (index, track) in tracks.iter().enumerate() {
            ui.label((index + usize::from(first_track)).to_string());
            ui.label(t!(if track.data {
                "shell-pce-data"
            } else {
                "shell-pce-audio-track"
            }));
            position(ui, track.index_one);
        }
        ui.label(t!("shell-pce-lead-out"));
        ui.label("—");
        position(ui, lead_out);
    });
}

fn position(ui: &mut Ui, absolute: u32) {
    ui.monospace((i64::from(absolute) - 150).to_string());
    ui.monospace(msf(absolute));
    ui.end_row();
}

pub(super) fn lba_msf(lba: u32) -> String {
    msf(lba.saturating_add(150))
}

pub(super) fn sector_row(ui: &mut Ui, at: u64, absolute: u32, readable: bool) {
    let status = t!(if readable {
        "shell-pce-sector-read"
    } else {
        "shell-pce-sector-unreadable"
    });
    let lba = i64::from(absolute) - 150;
    let position = msf(absolute);
    ui.monospace(format!("{at:>14}  {lba:>6}  {position}  {status}"));
}

fn msf(absolute: u32) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        absolute / 4500,
        absolute / 75 % 60,
        absolute % 75
    )
}

pub(super) fn phase_name(phase: PceCdPhase) -> String {
    t!(match phase {
        PceCdPhase::BusFree => "shell-pce-bus-free",
        PceCdPhase::Command => "shell-pce-command",
        PceCdPhase::Busy => "shell-pce-busy",
        PceCdPhase::DataIn => "shell-pce-data-in",
        PceCdPhase::Status => "shell-pce-status",
        PceCdPhase::MessageIn => "shell-pce-message-in",
        PceCdPhase::DataOut => "shell-pcfx-data-out",
        PceCdPhase::MessageOut => "shell-pcfx-message-out",
    })
}

pub(super) fn cdb(ui: &mut Ui, prefix: &str, bytes: &[u8], name: Option<&str>) {
    let name = name.map_or_else(|| t!("shell-pce-unknown-command"), str::to_owned);
    let bytes = hex(bytes);
    ui.monospace(format!("{prefix}{bytes:<29}  {name}"));
}

pub(super) fn playback_name(playback: PceCdPlayback) -> String {
    t!(match playback {
        PceCdPlayback::Playing => "shell-pce-playing",
        PceCdPlayback::Paused => "shell-pce-paused",
        PceCdPlayback::Stopped => "shell-pce-stopped",
        PceCdPlayback::Scanning => "shell-pcfx-scanning",
        PceCdPlayback::Inactive => "shell-pce-inactive",
    })
}

pub(super) fn disc_name(tray_open: bool, disc: Option<u8>) -> String {
    if tray_open {
        t!("shell-pce-tray-open")
    } else {
        disc.map_or_else(
            || t!("shell-pce-no-disc"),
            |disc| (u16::from(disc) + 1).to_string(),
        )
    }
}

fn tick(at: Option<u64>) -> String {
    at.map_or_else(|| "—".into(), |at| at.to_string())
}

pub(super) fn row(ui: &mut Ui, label: impl Into<egui::WidgetText>, value: String) {
    ui.label(label);
    ui.monospace(value);
    ui.end_row();
}

pub(super) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::new();
    for byte in bytes {
        if !text.is_empty() {
            text.push(' ');
        }
        let _ = write!(text, "{byte:02X}");
    }
    text
}
