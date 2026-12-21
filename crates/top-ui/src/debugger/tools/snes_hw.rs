// SPDX-License-Identifier: MPL-2.0
//! SNES register, DMA, and audio debugger panels.

use egui::{Color32, Grid, ScrollArea, Sense, Stroke, Ui, pos2, vec2};
use top_host_api::{
    DebugError, SnesAudioView, SnesBrrSample, SnesDmaView, SnesEnvelopeMode, SnesEventTarget,
    SnesRegisterView, SnesSpcStatus, SnesSpcTags, SnesVoiceView, WorkspaceCommand,
};

use super::super::{Command, SnesAudioFormat};

pub(super) fn registers(ui: &mut Ui, view: &SnesRegisterView) {
    egui::CollapsingHeader::new("DMA / HDMA")
        .default_open(true)
        .show(ui, |ui| {
            ScrollArea::horizontal().show(ui, |ui| {
                Grid::new("snes_dma").striped(true).show(ui, |ui| {
                    for title in [
                        "Channel",
                        "A-bus",
                        "B-bus",
                        "Mode / control",
                        "DAS / bank",
                        "HDMA table",
                        "NTRL",
                        "State",
                    ] {
                        ui.strong(title);
                    }
                    ui.end_row();
                    for (index, channel) in view.dma.iter().enumerate() {
                        dma_row(ui, index, channel);
                    }
                });
            });
        });
    let io = &view.io;
    ui.collapsing("5A22 arithmetic and IRQ timers", |ui| {
        ui.monospace(format!(
            "WRMPYA ${:02X}    WRMPYB {}    WRDIVH:L ${:04X}    WRDIVB {}",
            io.wrmpya,
            byte(io.wrmpyb),
            io.wrdiv,
            byte(io.wrdivb),
        ));
        if io.wrmpyb.is_none() || io.wrdivb.is_none() {
            ui.small("Events capture records writes to WRMPYB and WRDIVB.");
        }
        let busy = if io.busy_cycles == 0 {
            "Idle"
        } else if io.dividing {
            "Divide"
        } else {
            "Multiply"
        };
        ui.monospace(format!(
            "RDDIV ${:04X}    RDMPY ${:04X}    {busy}    {} cycles left",
            io.rddiv, io.rdmpy, io.busy_cycles,
        ));
        ui.monospace(format!(
            "HTIME ${:03X}    VTIME ${:03X}    NMITIMEN ${:02X}    IRQ {}",
            io.htime,
            io.vtime,
            io.nmitimen,
            if io.irq_pending { "pending" } else { "clear" },
        ));
    });
    ui.collapsing("PPU registers and latches", |ui| ppu(ui, view));
}

fn dma_row(ui: &mut Ui, index: usize, channel: &SnesDmaView) {
    let [
        control,
        dest,
        al,
        ah,
        bank,
        dl,
        dh,
        indirect,
        tl,
        th,
        line,
        _,
    ] = channel.registers;
    ui.monospace(index.to_string());
    ui.monospace(format!("${bank:02X}:{ah:02X}{al:02X}"));
    ui.monospace(format!("$21{dest:02X}"));
    ui.monospace(format!("{} / ${control:02X}", control & 7));
    ui.monospace(format!("${dh:02X}{dl:02X} / ${indirect:02X}"))
        .on_hover_text("DMA byte count or HDMA indirect pointer, followed by its bank.");
    ui.monospace(format!("${th:02X}{tl:02X}"));
    ui.monospace(format!("${line:02X}"));
    ui.horizontal_wrapped(|ui| {
        for (on, label) in [
            (channel.mdma_enabled, "DMA enabled"),
            (channel.mdma_active, "DMA active"),
            (channel.hdma_enabled, "HDMA enabled"),
            (channel.hdma_requested, "HDMA requested"),
            (channel.hdma_active, "HDMA active"),
            (channel.hdma_do_transfer, "Transfer"),
            (channel.hdma_terminated, "Terminated"),
        ] {
            if on {
                ui.label(label);
            }
        }
    });
    ui.end_row();
}

fn ppu(ui: &mut Ui, view: &SnesRegisterView) {
    let ppu = &view.ppu;
    ui.monospace(format!(
        "BG shared ${:02X}    BG H latch ${:02X}",
        ppu.bg_shared, ppu.bg_horizontal
    ));
    for (index, (h, v)) in ppu.bg_hofs.into_iter().zip(ppu.bg_vofs).enumerate() {
        let bg = index + 1;
        ui.monospace(format!("BG{bg}HOFS ${h:04X}    BG{bg}VOFS ${v:04X}"));
    }
    ui.monospace(format!(
        "M7SEL ${:02X}    M7 shared latch ${:02X}",
        ppu.mode7_select, ppu.mode7_shared
    ));
    ui.horizontal_wrapped(|ui| {
        for (name, value) in ["M7A", "M7B", "M7C", "M7D", "M7X", "M7Y", "M7HOFS", "M7VOFS"]
            .into_iter()
            .zip(ppu.mode7)
        {
            ui.monospace(format!("{name} {value}"));
        }
    });
    let cg_next = if ppu.cgram_high_next { "high" } else { "low" };
    let oam_next = if ppu.oam_address & 1 == 0 {
        "even"
    } else {
        "odd"
    };
    ui.monospace(format!(
        "CGADD ${:02X}    CGDATA latch ${:02X}    Next {cg_next}",
        ppu.cgram_address, ppu.cgram_latch,
    ));
    ui.monospace(format!(
        "OAMADD reload ${:03X}    OAMDATA address ${:03X}    Latch ${:02X}    Next {oam_next}",
        ppu.oam_reload, ppu.oam_address, ppu.oam_latch,
    ));
    ui.monospace(format!(
        "OAM priority rotation {}",
        ppu.oam_priority_rotation
    ));
    ui.monospace(format!(
        "VMADD ${:04X}    VMAIN ${:02X}    VRAM read buffer ${:04X}",
        ppu.vram_address, ppu.vram_control, ppu.vram_read_buffer,
    ));
    ui.collapsing("Last PPU write bytes ($2100–$2133)", |ui| {
        for (group, bytes) in ppu.last_writes.chunks(8).enumerate() {
            let values = bytes
                .iter()
                .map(|&value| byte(value))
                .collect::<Vec<_>>()
                .join("  ");
            ui.monospace(format!("${:04X}  {values}", 0x2100 + 8 * group));
        }
    });
}

fn byte(value: Option<u8>) -> String {
    value.map_or_else(|| "—".into(), |value| format!("${value:02X}"))
}

pub(super) struct AudioData {
    pub view: SnesAudioView,
    pub sample: Option<SnesBrrSample>,
    pub download: Option<Result<Vec<u8>, DebugError>>,
}

#[derive(Default)]
pub(super) struct AudioPanel {
    source: u8,
    requested: Option<u8>,
    sample: Option<SnesBrrSample>,
    download: bool,
    tags: SnesSpcTags,
}

impl AudioPanel {
    pub(super) const fn sample_request(&self) -> Option<u8> {
        self.requested
    }

    pub(super) const fn download_requested(&self) -> bool {
        self.download
    }

    pub(super) fn show(&mut self, ui: &mut Ui, data: &AudioData) -> Option<Command> {
        if let Some(sample) = data
            .sample
            .as_ref()
            .filter(|sample| Some(sample.source) == self.requested)
        {
            self.sample = Some(sample.clone());
            self.requested = None;
        }
        let voices = egui::CollapsingHeader::new("S-DSP voices")
            .default_open(true)
            .show(ui, |ui| voices(ui, &data.view))
            .body_returned
            .flatten();
        let samples = ui
            .collapsing("BRR sample directory", |ui| self.samples(ui, &data.view))
            .body_returned
            .flatten();
        let timing = ui
            .collapsing("APU port timing", |ui| ports(ui, &data.view))
            .body_returned
            .flatten();
        let capture = ui
            .collapsing("SPC capture", |ui| self.capture(ui, &data.view))
            .body_returned
            .flatten();
        let download = if self.download
            && let Some(result) = &data.download
        {
            self.download = false;
            match result {
                Ok(bytes) => Some(Command::SaveSnesAudio {
                    name: "snes-capture".into(),
                    format: SnesAudioFormat::Spc,
                    bytes: bytes.clone(),
                }),
                Err(_) => {
                    ui.label("The capture is unavailable.");
                    None
                }
            }
        } else {
            None
        };
        voices.or(samples).or(timing).or(capture).or(download)
    }

    fn samples(&mut self, ui: &mut Ui, view: &SnesAudioView) -> Option<Command> {
        ui.horizontal(|ui| {
            ui.label("Source");
            ui.add(egui::DragValue::new(&mut self.source).hexadecimal(2, false, true));
            if let Some(entry) = view.directory.get(usize::from(self.source)) {
                ui.monospace(format!(
                    "DIR ${:04X}    Start ${:04X}    Loop ${:04X}",
                    entry.address, entry.start, entry.loop_point
                ));
            }
            if ui.button("Decode sample").clicked() {
                self.requested = Some(self.source);
            }
        });
        ui.collapsing("All directory entries", |ui| {
            let row_height = ui.text_style_height(&egui::TextStyle::Monospace);
            ScrollArea::vertical()
                .id_salt("snes_brr_directory")
                .max_height(240.0)
                .show_rows(ui, row_height, view.directory.len(), |ui, rows| {
                    for index in rows {
                        let entry = view.directory[index];
                        let source = u8::try_from(index).unwrap_or_default();
                        let label = format!(
                            "${source:02X}    DIR ${:04X}    Start ${:04X}    Loop ${:04X}",
                            entry.address, entry.start, entry.loop_point,
                        );
                        if ui
                            .selectable_label(
                                source == self.source,
                                egui::RichText::new(label).monospace(),
                            )
                            .clicked()
                        {
                            self.source = source;
                        }
                    }
                });
        });
        let sample = self
            .sample
            .as_ref()
            .filter(|sample| sample.source == self.source)?;
        ui.label(format!(
            "{} blocks, {} samples at 32 kHz",
            sample.blocks.len(),
            sample.pcm.len()
        ));
        if !sample.complete {
            ui.label("No END block within 64 KiB of BRR data.");
        }
        waveform(ui, &sample.pcm);
        ui.collapsing("BRR blocks", |ui| {
            ScrollArea::vertical()
                .id_salt("snes_brr_blocks")
                .max_height(240.0)
                .show_rows(
                    ui,
                    ui.text_style_height(&egui::TextStyle::Monospace),
                    sample.blocks.len(),
                    |ui, rows| {
                        for block in &sample.blocks[rows] {
                            ui.monospace(format!(
                                "${:04X}   Range {:2}   Filter {}   {} {}",
                                block.address,
                                block.range,
                                block.filter,
                                if block.end { "END" } else { "" },
                                if block.looping { "LOOP" } else { "" }
                            ));
                        }
                    },
                );
        });
        let mut export = None;
        ui.horizontal(|ui| {
            let (format, bytes) = if ui.button("Save WAV…").clicked() {
                (SnesAudioFormat::Wav, sample.wav())
            } else if ui.button("Save raw PCM…").clicked() {
                (SnesAudioFormat::Pcm, Ok(sample.pcm_le()))
            } else {
                return;
            };
            if let Ok(bytes) = bytes {
                export = Some(Command::SaveSnesAudio {
                    name: format!("snes-brr-{:02x}", sample.source),
                    format,
                    bytes,
                });
            }
        });
        export
    }

    fn capture(&mut self, ui: &mut Ui, view: &SnesAudioView) -> Option<Command> {
        let mut command = None;
        ui.collapsing("ID666 metadata", |ui| {
            Grid::new("snes_id666").show(ui, |ui| {
                for (label, text) in [
                    ("Song", &mut self.tags.song),
                    ("Game", &mut self.tags.game),
                    ("Artist", &mut self.tags.artist),
                    ("Dumper", &mut self.tags.dumper),
                    ("Comments", &mut self.tags.comments),
                    ("Date (MM/DD/YYYY)", &mut self.tags.date),
                ] {
                    ui.label(label);
                    ui.text_edit_singleline(text);
                    ui.end_row();
                }
                ui.label("Play seconds");
                ui.add(egui::DragValue::new(&mut self.tags.seconds).range(0..=999));
                ui.end_row();
                ui.label("Fade milliseconds");
                ui.add(egui::DragValue::new(&mut self.tags.fade_ms).range(0..=99_999));
                ui.end_row();
            });
        });
        if let Err(DebugError::RefusedBecause(reason)) = view.spc_ready {
            ui.small(reason);
        }
        ui.horizontal(|ui| match view.spc_status {
            SnesSpcStatus::Idle => {
                let label = if view.spc_ready.is_ok() {
                    "Capture SPC"
                } else {
                    "Arm SPC capture"
                };
                if ui.button(label).clicked() {
                    command = Some(Command::Workspace(WorkspaceCommand::SnesSpcCapture(Some(
                        self.tags.clone(),
                    ))));
                }
            }
            SnesSpcStatus::Armed => {
                ui.label("Waiting for a quiet SPC700 instruction and DSP sample boundary.");
                if ui.button("Cancel").clicked() {
                    command = Some(Command::Workspace(WorkspaceCommand::SnesSpcCapture(None)));
                }
            }
            SnesSpcStatus::Captured => {
                if ui.button("Save SPC…").clicked() {
                    self.download = true;
                }
                if ui.button("Clear capture").clicked() {
                    command = Some(Command::Workspace(WorkspaceCommand::SnesSpcCapture(None)));
                }
            }
        });
        command
    }
}

fn voices(ui: &mut Ui, view: &SnesAudioView) -> Option<Command> {
    let mut mix = view.mix;
    ui.small("Mute and solo monitor dry S-DSP voices. The shared echo return is omitted while voice filtering is active.");
    for (index, voice) in view.voices.iter().enumerate() {
        let bit = 1u8 << index;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Voice {index}"));
            if ui.selectable_label(mix.muted & bit != 0, "Mute").clicked() {
                mix.muted ^= bit;
            }
            if ui.selectable_label(mix.solo & bit != 0, "Solo").clicked() {
                mix.solo ^= bit;
            }
            voice_summary(ui, voice);
        });
    }
    (mix != view.mix).then_some(Command::Workspace(WorkspaceCommand::SnesVoiceMix(mix)))
}

fn voice_summary(ui: &mut Ui, voice: &SnesVoiceView) {
    ui.monospace(format!(
        "Pitch ${:04X}    {} ${:03X}    SRC ${:02X}    BRR ${:04X}+{}    Loop ${:04X}",
        voice.pitch,
        envelope(voice.envelope),
        voice.level,
        voice.source,
        voice.brr_address,
        voice.brr_offset,
        voice.directory.loop_point,
    ))
    .on_hover_text(format!(
        "ADSR ${:02X}/${:02X}   GAIN ${:02X}   DIR ${:04X}   Start ${:04X}   Key-on delay {}",
        voice.adsr[0],
        voice.adsr[1],
        voice.gain,
        voice.directory.address,
        voice.directory.start,
        voice.key_delay,
    ));
    for (on, label) in [
        (voice.key_on, "KON"),
        (voice.key_off, "KOFF"),
        (voice.echo, "Echo"),
        (voice.noise, "Noise"),
        (voice.pitch_mod, "Pitch mod"),
    ] {
        if on {
            ui.label(label);
        }
    }
}

const fn envelope(mode: SnesEnvelopeMode) -> &'static str {
    match mode {
        SnesEnvelopeMode::Release => "Release",
        SnesEnvelopeMode::Attack => "Attack",
        SnesEnvelopeMode::Decay => "Decay",
        SnesEnvelopeMode::Sustain => "Sustain",
        SnesEnvelopeMode::DirectGain => "Direct GAIN",
        SnesEnvelopeMode::LinearDecrease => "Linear decrease",
        SnesEnvelopeMode::ExponentialDecrease => "Exponential decrease",
        SnesEnvelopeMode::LinearIncrease => "Linear increase",
        SnesEnvelopeMode::BentIncrease => "Bent increase",
    }
}

fn ports(ui: &mut Ui, view: &SnesAudioView) -> Option<Command> {
    let mut action = None;
    let mut tracking = view.tracking;
    if ui.checkbox(&mut tracking, "Capture SNES events").changed() {
        action = Some(Command::Workspace(WorkspaceCommand::SnesEvents(tracking)));
    }
    for (index, ((to_smp, to_cpu), pending)) in view
        .cpu_to_smp
        .into_iter()
        .zip(view.smp_to_cpu)
        .zip(view.pending_cpu_to_smp)
        .enumerate()
    {
        ui.monospace(format!(
            "${:04X} ↔ ${:02X}    S-CPU → S-SMP ${to_smp:02X}    S-SMP → S-CPU ${to_cpu:02X}    Queued {}",
            0x2140 + index, 0xf4 + index, byte(pending),
        ));
    }
    for event in view.port_events.iter().rev() {
        if let Some(access) = event.access {
            let side = match event.target {
                SnesEventTarget::Cpu {
                    source: top_host_api::snes::SMP,
                    ..
                } => "S-SMP",
                SnesEventTarget::Dma { hdma: true, .. } => "HDMA",
                SnesEventTarget::Dma { .. } => "DMA",
                _ => "S-CPU",
            };
            let op = if access.write { "W" } else { "R" };
            ui.monospace(format!(
                "{side} {op} ${:04X} = ${:02X}    {:?} {}",
                access.address, access.value, event.at.domain, event.at.edge
            ));
        }
    }
    action
}

fn waveform(ui: &mut Ui, pcm: &[i16]) {
    const COLUMNS: u16 = 256;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 90.0), Sense::hover());
    let painter = ui.painter_at(rect);
    let center = rect.center().y;
    painter.line_segment(
        [pos2(rect.left(), center), pos2(rect.right(), center)],
        Stroke::new(1.0, ui.visuals().weak_text_color()),
    );
    let step = pcm.len().div_ceil(usize::from(COLUMNS)).max(1);
    let amp = rect.height() / 65_536.0;
    for (index, samples) in (0..COLUMNS).zip(pcm.chunks(step)) {
        let Some((&lo, &hi)) = samples.iter().min().zip(samples.iter().max()) else {
            continue;
        };
        let x = rect.left() + rect.width() * f32::from(index) / f32::from(COLUMNS);
        painter.line_segment(
            [
                pos2(x, center - f32::from(lo) * amp),
                pos2(x, center - f32::from(hi) * amp),
            ],
            Stroke::new(1.0, Color32::LIGHT_BLUE),
        );
    }
}
