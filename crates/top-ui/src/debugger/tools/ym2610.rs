// SPDX-License-Identifier: MPL-2.0
//! Neo Geo YM2610 (OPNB) debugger panel, presentation mute/solo controls,
//! sound-command player and VGM/VGZ capture (T-NEO-DBG5).
//!
//! Reuses the shared FM operator and timer tables from [`super::super::hardware`]
//! and the shared VGM 1.71 / VGZ encoder from [`top_music::vgm`].

use crate::{
    debugger::{
        Command,
        hardware::{bit, fm_operators_table, fm_timers_table, on_off, pan_label, table_header},
    },
    design::text,
};
use egui::{Button, Grid, TextEdit, Ui};
use top_host_api::{
    WorkspaceCommand as Action, Ym2610AdpcmADebug, Ym2610AdpcmBDebug, Ym2610Debug,
    Ym2610MixControl, Ym2610MixSource, Ym2610SoundPlayerStatus, Ym2610SsgDebug, Ym2610VgmCapture,
    Ym2610VgmStatus,
};
use top_music::vgm::{self, Format as VgmFormat, OpnbBank, Ym2610Capture, Ym2610CaptureWrite};

/// Stateful UI controller for the YM2610 debugger panel.
pub struct Ym2610Panel {
    fm_channel: usize,
    command_hex: String,
    pending_export: Option<VgmFormat>,
    vgm_note: String,
}

impl Default for Ym2610Panel {
    fn default() -> Self {
        Self::new()
    }
}

impl Ym2610Panel {
    #[must_use]
    pub fn new() -> Self {
        Self {
            fm_channel: 0,
            command_hex: String::from("02"),
            pending_export: None,
            vgm_note: String::new(),
        }
    }

    /// True while the panel has asked the core thread to snapshot the captured
    /// YM2610 VGM write log and ADPCM ROM/RAM blocks for file export.
    #[must_use]
    pub const fn wants_vgm_export(&self) -> bool {
        self.pending_export.is_some()
    }

    /// Draw the YM2610 panel and return any workspace or file-export command.
    #[allow(clippy::too_many_lines)] // One panel presenting FM, SSG, ADPCM-A/B, player and VGM capture.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &Ym2610Debug,
        captured_vgm: Option<&Ym2610VgmCapture>,
    ) -> Option<Command> {
        if let Some(format) = self.pending_export
            && let Some(capture) = captured_vgm
        {
            self.pending_export = None;
            return self.finish_vgm_export(capture, format);
        }

        let mut command: Option<Command> = None;

        ui.label(text::title("YM2610 (OPNB)"));
        let mhz_whole = view.chip_hz / 1_000_000;
        let mhz_frac = (view.chip_hz % 1_000_000) / 1_000;
        let bank_name = if view.selected_bank == 0 { "A" } else { "B" };
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!(
                "{} · tick {} · {}.{:03} MHz · Select {}:${:02X} · Busy {} · IRQ {} · LFO {} (rate {}, phase {})",
                view.board_name,
                view.cut.edge,
                mhz_whole,
                mhz_frac,
                bank_name,
                view.selected_reg,
                on_off(view.busy),
                bit(view.irq),
                on_off(view.lfo_enabled),
                view.lfo_rate,
                view.lfo_phase,
            ));
        });
        ui.horizontal_wrapped(|ui| {
            ui.weak(
                "Mute and solo affect monitoring only; canonical PCM and digests stay unchanged.",
            );
            if !view.mix.is_default() && ui.button("Reset mute / solo").clicked() {
                command = Some(Command::Workspace(Action::Ym2610Mix(
                    Ym2610MixControl::default(),
                )));
            }
        });

        ui.separator();
        if let Some(mix) = self.fm_section(ui, view) {
            command = Some(Command::Workspace(Action::Ym2610Mix(mix)));
        }
        ui.separator();
        fm_timers_table(ui, view.timer_control, view.timer_a, view.timer_b, "CH2");

        ui.separator();
        if let Some(mix) = ssg_section(ui, &view.ssg, view.mix) {
            command = Some(Command::Workspace(Action::Ym2610Mix(mix)));
        }

        ui.separator();
        if let Some(mix) = adpcm_a_section(ui, &view.adpcm_a, view.mix) {
            command = Some(Command::Workspace(Action::Ym2610Mix(mix)));
        }

        ui.separator();
        if let Some(mix) = adpcm_b_section(ui, view.adpcm_b.as_ref(), view.mix) {
            command = Some(Command::Workspace(Action::Ym2610Mix(mix)));
        }

        ui.separator();
        if let Some(action) = self.sound_player_section(ui, &view.player) {
            command = Some(Command::Workspace(action));
        }

        ui.separator();
        if let Some(action) = self.vgm_section(ui, view.vgm) {
            command = Some(Command::Workspace(action));
        }

        command
    }

    fn finish_vgm_export(
        &mut self,
        capture: &Ym2610VgmCapture,
        format: VgmFormat,
    ) -> Option<Command> {
        let writes: Vec<Ym2610CaptureWrite> = capture
            .writes
            .iter()
            .map(|w| Ym2610CaptureWrite {
                tick: w.tick,
                bank: if w.bank == 0 {
                    OpnbBank::A
                } else {
                    OpnbBank::B
                },
                reg: w.reg,
                value: w.value,
            })
            .collect();
        let payload = Ym2610Capture {
            tick_hz: capture.tick_hz,
            chip_hz: capture.chip_hz,
            duration_ticks: capture.duration_ticks,
            writes: &writes,
            adpcm_a: &capture.adpcm_a,
            adpcm_b: &capture.adpcm_b,
            system: capture.board_name,
            system_ja: capture.board_name_ja,
            title: "YM2610 Capture",
            notes: "Captured with TopEmu YM2610 debugger",
        };
        match vgm::encode_ym2610_capture(&payload, format) {
            Ok(bytes) => {
                self.vgm_note = format!(
                    "Prepared {} bytes ({} writes).",
                    bytes.len(),
                    capture.writes.len()
                );
                Some(Command::SaveVgm {
                    name: String::from("ym2610-capture"),
                    bytes,
                    compressed: format == VgmFormat::Vgz,
                })
            }
            Err(error) => {
                self.vgm_note = format!("VGM export failed: {error}");
                None
            }
        }
    }

    fn fm_section(&mut self, ui: &mut Ui, view: &Ym2610Debug) -> Option<Ym2610MixControl> {
        ui.label(text::label("FM (4 channels)"));
        let mut next_mix = None;
        Grid::new("YM2610 FM channels")
            .striped(true)
            .show(ui, |ui| {
                table_header(
                    ui,
                    &[
                        "Channel",
                        "Mix",
                        "F-number",
                        "Block",
                        "ALG / FB",
                        "Pan",
                        "AMS / PMS",
                        "FM out",
                    ],
                );
                for (index, channel) in view.fm_channels.iter().enumerate() {
                    let ch_idx = u8::try_from(index).unwrap_or(0);
                    let label = match index {
                        0 => "CH1 (A:1)",
                        1 => "CH2 (A:2)",
                        2 => "CH3 (B:1)",
                        _ => "CH4 (B:2)",
                    };
                    ui.selectable_value(&mut self.fm_channel, index, label);
                    if let Some(mix) = mix_buttons(ui, view.mix, Ym2610MixSource::Fm(ch_idx)) {
                        next_mix = Some(mix);
                    }
                    ui.monospace(format!("${:03X}", channel.pitch.f_number));
                    ui.monospace(channel.pitch.block.to_string());
                    ui.monospace(format!("{} / {}", channel.algorithm, channel.feedback));
                    ui.monospace(pan_label(channel.pan));
                    ui.monospace(format!(
                        "{} / {}",
                        channel.am_sensitivity, channel.pm_sensitivity
                    ));
                    ui.monospace(format!("{:+}", channel.output));
                    ui.end_row();
                }
            });
        let selected = self.fm_channel.min(3);
        let channel = &view.fm_channels[selected];
        let split =
            (selected == 1 && view.timer_control >> 6 != 0).then_some(view.ch2_split_pitches);
        fm_operators_table(ui, channel, &format!("YM2610 CH{}", selected + 1), split);
        next_mix
    }

    fn sound_player_section(
        &mut self,
        ui: &mut Ui,
        player: &Ym2610SoundPlayerStatus,
    ) -> Option<Action> {
        let mut action = None;
        ui.label(text::title("Sound-command player"));
        ui.horizontal_wrapped(|ui| {
            let z80 = if !player.z80_released {
                "held in reset"
            } else if player.sound_bus_held {
                "bus held by 68000"
            } else {
                "running"
            };
            let main = if player.hold_68000 {
                "held (sound test)"
            } else {
                "running"
            };
            ui.monospace(format!(
                "Command ${:02X} · Reply ${:02X} · NMI {} · Z80 {z80} · 68000 {main}",
                player.command,
                player.reply,
                on_off(player.nmi_enabled),
            ));
        });
        ui.horizontal_wrapped(|ui| {
            let mut hold = player.hold_68000;
            if ui.checkbox(&mut hold, "Hold 68000 (sound test)").changed() {
                action = Some(Action::Ym2610Hold68000(hold));
            }
            if ui.button("Reset Z80").clicked() {
                action = Some(Action::Ym2610ResetSound);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Command byte");
            ui.add(
                TextEdit::singleline(&mut self.command_hex)
                    .hint_text("02")
                    .desired_width(48.0),
            );
            let parsed = parse_hex_byte(&self.command_hex);
            if ui
                .add_enabled(parsed.is_some(), Button::new("Send command"))
                .clicked()
                && let Some(byte) = parsed
            {
                action = Some(Action::Ym2610SendCommand(byte));
            }
            for (label, byte) in [
                ("$01 Init", 0x01u8),
                ("$02 Jingle", 0x02),
                ("$03 Silence", 0x03),
            ] {
                if ui.button(label).clicked() {
                    self.command_hex = format!("{byte:02X}");
                    action = Some(Action::Ym2610SendCommand(byte));
                }
            }
        });
        if !player.recent_commands.is_empty() {
            ui.weak("Recent commands (newest first):");
            ui.horizontal_wrapped(|ui| {
                for entry in player.recent_commands.iter().rev().take(8) {
                    ui.monospace(format!(
                        "${:02X} @{} (reply ${:02X})",
                        entry.command, entry.at.edge, entry.reply_before
                    ));
                }
            });
        }
        action
    }

    fn vgm_section(&mut self, ui: &mut Ui, vgm: Ym2610VgmStatus) -> Option<Action> {
        let mut action = None;
        ui.label(text::title("VGM capture"));
        let duration_ms = if vgm.tick_hz != 0 {
            u128::from(vgm.duration_ticks) * 1_000 / u128::from(vgm.tick_hz)
        } else {
            0
        };
        let blocks = if vgm.has_adpcm_b {
            "ADPCM-A ($82) + ADPCM-B ($83)"
        } else {
            "ADPCM-A ($82)"
        };
        let state = if vgm.recording {
            "Recording"
        } else if vgm.write_count > 0 || vgm.duration_ticks > 0 {
            "Captured"
        } else {
            "Idle"
        };
        ui.monospace(format!(
            "State: {state} · {} writes · {}.{:03} s · Data blocks: {blocks}",
            vgm.write_count,
            duration_ms / 1_000,
            duration_ms % 1_000,
        ));
        if vgm.dropped > 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "Dropped {} writes after reaching capture capacity.",
                    vgm.dropped
                ),
            );
        }
        ui.horizontal_wrapped(|ui| {
            let toggle_label = if vgm.recording {
                "Stop VGM capture"
            } else {
                "Start VGM capture"
            };
            if ui.button(toggle_label).clicked() {
                self.vgm_note.clear();
                action = Some(Action::Ym2610VgmCapture(!vgm.recording));
            }
            let has_data = vgm.write_count > 0 || vgm.duration_ticks > 0;
            if ui
                .add_enabled(has_data && !vgm.recording, Button::new("Save VGM…"))
                .clicked()
            {
                self.pending_export = Some(VgmFormat::Vgm);
            }
            if ui
                .add_enabled(has_data && !vgm.recording, Button::new("Save VGZ…"))
                .clicked()
            {
                self.pending_export = Some(VgmFormat::Vgz);
            }
            if ui
                .add_enabled(has_data || vgm.recording, Button::new("Clear capture"))
                .clicked()
            {
                self.pending_export = None;
                self.vgm_note.clear();
                action = Some(Action::ClearYm2610VgmCapture);
            }
        });
        if !self.vgm_note.is_empty() {
            ui.weak(&self.vgm_note);
        }
        action
    }
}

fn ssg_section(
    ui: &mut Ui,
    ssg: &Ym2610SsgDebug,
    mix: Ym2610MixControl,
) -> Option<Ym2610MixControl> {
    ui.label(text::label("SSG (3 channels)"));
    let mut next_mix = None;
    Grid::new("YM2610 SSG").striped(true).show(ui, |ui| {
        table_header(
            ui,
            &[
                "Channel", "Mix", "Period", "Counter", "Tone", "Noise", "Level", "Pol", "Out",
            ],
        );
        for (index, ch) in ssg.channels.iter().enumerate() {
            let idx = u8::try_from(index).unwrap_or(0);
            let name = match index {
                0 => "SSG A",
                1 => "SSG B",
                _ => "SSG C",
            };
            ui.label(name);
            if let Some(updated) = mix_buttons(ui, mix, Ym2610MixSource::Ssg(idx)) {
                next_mix = Some(updated);
            }
            ui.monospace(format!("${:03X}", ch.period));
            ui.monospace(ch.counter.to_string());
            ui.monospace(on_off(ch.tone_enabled));
            ui.monospace(on_off(ch.noise_enabled));
            if ch.envelope_mode {
                ui.monospace(format!("ENV ({})", ssg.env_level));
            } else {
                ui.monospace(format!("{}/15", ch.volume));
            }
            ui.monospace(bit(ch.polarity).to_string());
            ui.monospace(ch.output.to_string());
            ui.end_row();
        }
    });
    ui.monospace(format!(
        "Mixer R7 ${:02X} · Noise period {} (counter {}, LFSR ${:05X}, out {}) · Env period ${:04X} (counter {}, shape ${:X}, pos {}, level {})",
        ssg.mixer_reg,
        ssg.noise_period,
        ssg.noise_counter,
        ssg.noise_lfsr,
        bit(ssg.noise_output),
        ssg.env_period,
        ssg.env_counter,
        ssg.env_shape,
        ssg.env_position,
        ssg.env_level,
    ));
    next_mix
}

fn adpcm_a_section(
    ui: &mut Ui,
    adpcm: &Ym2610AdpcmADebug,
    mix: Ym2610MixControl,
) -> Option<Ym2610MixControl> {
    ui.label(text::label("ADPCM-A (6 voices)"));
    ui.monospace(format!(
        "Master level {}/63 · End flags ${:02X} · Mask ${:02X}",
        adpcm.master_level, adpcm.end_flags, adpcm.end_mask,
    ));
    let mut next_mix = None;
    Grid::new("YM2610 ADPCM-A").striped(true).show(ui, |ui| {
        table_header(
            ui,
            &[
                "Voice",
                "Mix",
                "State",
                "Pan",
                "Level",
                "Start",
                "Current",
                "End",
                "Pred / Step",
                "Flag",
            ],
        );
        for (index, voice) in adpcm.voices.iter().enumerate() {
            let idx = u8::try_from(index).unwrap_or(0);
            ui.label(format!("V{}", index + 1));
            if let Some(updated) = mix_buttons(ui, mix, Ym2610MixSource::AdpcmA(idx)) {
                next_mix = Some(updated);
            }
            ui.monospace(if voice.active { "Play" } else { "Idle" });
            ui.monospace(pan_label(voice.pan));
            ui.monospace(format!("{}/31", voice.level));
            ui.monospace(format!("${:06X}", voice.start_addr));
            ui.monospace(format!("${:06X}", voice.current_addr));
            ui.monospace(format!("${:06X}", voice.end_addr));
            ui.monospace(format!("{:+} / {}", voice.predictor, voice.step_index));
            let flag = match (voice.end_flag, voice.masked) {
                (true, true) => "End (masked)",
                (true, false) => "End",
                (false, true) => "Masked",
                (false, false) => "Clear",
            };
            ui.monospace(flag);
            ui.end_row();
        }
    });
    next_mix
}

fn adpcm_b_section(
    ui: &mut Ui,
    adpcm_b: Option<&Ym2610AdpcmBDebug>,
    mix: Ym2610MixControl,
) -> Option<Ym2610MixControl> {
    ui.label(text::label("ADPCM-B"));
    let Some(b) = adpcm_b else {
        ui.weak("ADPCM-B is not wired on Neo Geo CD.");
        return None;
    };
    let mut next_mix = None;
    Grid::new("YM2610 ADPCM-B").striped(true).show(ui, |ui| {
        table_header(
            ui,
            &[
                "Voice", "Mix", "State", "Repeat", "Pan", "Level", "Delta-N", "Start", "Current",
                "End", "Out", "Flag",
            ],
        );
        ui.label("B");
        if let Some(updated) = mix_buttons(ui, mix, Ym2610MixSource::AdpcmB) {
            next_mix = Some(updated);
        }
        ui.monospace(if b.active { "Play" } else { "Idle" });
        ui.monospace(on_off(b.repeat));
        ui.monospace(pan_label(b.pan));
        ui.monospace(format!("{}/255", b.level));
        ui.monospace(format!("${:04X}", b.delta_n));
        ui.monospace(format!("${:06X}", b.start_addr));
        ui.monospace(format!("${:06X}", b.current_addr));
        ui.monospace(format!("${:06X}", b.end_addr));
        ui.monospace(format!("{:+}", b.output));
        let flag = match (b.end_flag, b.masked) {
            (true, true) => "End (masked)",
            (true, false) => "End",
            (false, true) => "Masked",
            (false, false) => "Clear",
        };
        ui.monospace(flag);
        ui.end_row();
    });
    if b.play_start_addr != b.start_addr || b.play_end_addr != b.end_addr {
        ui.weak(format!(
            "Latched playback range: ${:06X}–${:06X}",
            b.play_start_addr, b.play_end_addr
        ));
    }
    next_mix
}

fn mix_buttons(
    ui: &mut Ui,
    mix: Ym2610MixControl,
    source: Ym2610MixSource,
) -> Option<Ym2610MixControl> {
    let mut next = None;
    ui.horizontal(|ui| {
        let muted = mix.is_muted(source);
        if ui
            .selectable_label(muted, "M")
            .on_hover_text("Mute channel (monitor only)")
            .clicked()
        {
            next = Some(mix.with_muted(source, !muted));
        }
        let solo = mix.is_solo(source);
        if ui
            .selectable_label(solo, "S")
            .on_hover_text("Solo channel (monitor only)")
            .clicked()
        {
            next = Some(mix.with_solo(source, !solo));
        }
    });
    next
}

fn parse_hex_byte(text: &str) -> Option<u8> {
    let trimmed = text.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .or_else(|| trimmed.strip_prefix('$'))
        .unwrap_or(trimmed);
    if hex.is_empty() || hex.len() > 2 {
        return None;
    }
    u8::from_str_radix(hex, 16).ok()
}
