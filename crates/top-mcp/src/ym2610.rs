// SPDX-License-Identifier: MPL-2.0
//! Stopped Neo Geo sound inspection and explicit sound-player controls.

use serde_json::{Value, json};
use top_host_api::{
    DebugError, FamilyCommand, MAX_YM2610_VGM_PAGE, MAX_YM2610_VGM_WRITES, MdFmChannel,
    MdFmEnvelopeStage, MdFmPitch, MdFmTimer, WorkspaceCommand, Ym2610Command,
    Ym2610SoundPlayerStatus, Ym2610SsgDebug,
};

use crate::{Result, Server, ToolError, args::Args, server::Output};

fn timer(t: MdFmTimer) -> Value {
    json!({
        "preload": t.preload, "counter": t.counter,
        "running": t.running, "overflow": t.overflow,
    })
}

fn pitch(p: MdFmPitch) -> Value {
    json!({"f_number": p.f_number, "block": p.block})
}

fn fm(channel: &MdFmChannel) -> Value {
    let operators = channel.operators.map(|op| {
        let stage = match op.envelope_stage {
            MdFmEnvelopeStage::Attack => "attack",
            MdFmEnvelopeStage::Decay => "decay",
            MdFmEnvelopeStage::Sustain => "sustain",
            MdFmEnvelopeStage::Release => "release",
        };
        json!({
            "phase": op.phase, "phase_increment": op.phase_increment, "output": op.output,
            "manual_key": op.manual_key, "key": op.key, "envelope_stage": stage,
            "envelope_level": op.envelope_level, "effective_attenuation": op.effective_attenuation,
            "registers": op.registers,
        })
    });
    json!({
        "pitch": pitch(channel.pitch), "algorithm": channel.algorithm, "feedback": channel.feedback,
        "pan": channel.pan, "am_sensitivity": channel.am_sensitivity,
        "pm_sensitivity": channel.pm_sensitivity, "output": channel.output, "operators": operators,
    })
}

fn ssg(unit: &Ym2610SsgDebug) -> Value {
    let channels = unit.channels.map(|ch| {
        json!({
            "period": ch.period, "counter": ch.counter, "tone_enabled": ch.tone_enabled,
            "noise_enabled": ch.noise_enabled, "envelope_mode": ch.envelope_mode,
            "volume": ch.volume, "polarity": ch.polarity, "output": ch.output,
        })
    });
    json!({
        "channels": channels, "mixer_reg": unit.mixer_reg, "noise_period": unit.noise_period,
        "noise_counter": unit.noise_counter, "noise_lfsr": unit.noise_lfsr,
        "noise_output": unit.noise_output, "env_period": unit.env_period,
        "env_counter": unit.env_counter, "env_shape": unit.env_shape,
        "env_position": unit.env_position, "env_level": unit.env_level,
    })
}

fn player(status: &Ym2610SoundPlayerStatus) -> Value {
    // The mailbox is live. Only accepted debugger injections enter this log.
    let history: Vec<_> = status
        .recent_commands
        .iter()
        .map(|entry| {
            json!({
                "source": "host", "tick": entry.at.edge,
                "command": entry.command, "reply_before": entry.reply_before,
            })
        })
        .collect();
    json!({
        "command": status.command, "reply": status.reply, "nmi_enabled": status.nmi_enabled,
        "z80_released": status.z80_released, "sound_bus_held": status.sound_bus_held,
        "hold_68000": status.hold_68000, "recent_commands": history,
    })
}

pub(crate) fn inspect(server: &mut Server, _: &Args) -> Result<Output> {
    let view = server.session()?.probe(|probe| {
        let ym = probe.ym2610_ext().ok_or(DebugError::Unsupported)?;
        Ok(ym.ym2610_view()?)
    })?;
    let a = view.adpcm_a;
    let voices = a.voices.map(|v| {
        json!({
            "active": v.active, "level": v.level, "pan": v.pan, "start_addr": v.start_addr,
            "end_addr": v.end_addr, "current_addr": v.current_addr, "predictor": v.predictor,
            "step_index": v.step_index, "end_flag": v.end_flag, "masked": v.masked,
        })
    });
    let adpcm_b = view.adpcm_b.map(|b| {
        json!({
            "active": b.active, "repeat": b.repeat, "pan": b.pan, "level": b.level,
            "delta_n": b.delta_n, "start_addr": b.start_addr, "end_addr": b.end_addr,
            "play_start_addr": b.play_start_addr, "play_end_addr": b.play_end_addr,
            "current_addr": b.current_addr, "output": b.output, "step": b.step,
            "end_flag": b.end_flag, "masked": b.masked,
        })
    });
    Ok(json!({
        "board": view.board_name, "tick": view.cut.edge, "tick_hz": view.tick_hz,
        "chip_hz": view.chip_hz, "selected_bank": view.selected_bank, "selected_reg": view.selected_reg,
        "busy": view.busy, "busy_clocks": view.busy_clocks, "irq": view.irq,
        "timer_control": view.timer_control, "timer_a": timer(view.timer_a), "timer_b": timer(view.timer_b),
        "lfo_enabled": view.lfo_enabled, "lfo_rate": view.lfo_rate, "lfo_phase": view.lfo_phase,
        "fm_channels": view.fm_channels.each_ref().map(fm),
        "ch2_split_pitches": view.ch2_split_pitches.map(pitch), "ssg": ssg(&view.ssg),
        "adpcm_a": {"master_level": a.master_level, "end_flags": a.end_flags,
                    "end_mask": a.end_mask, "voices": voices},
        "has_adpcm_b": adpcm_b.is_some(), "adpcm_b": adpcm_b, "player": player(&view.player),
    }).into())
}

fn control(server: &mut Server, command: Ym2610Command) -> Result<Output> {
    server.session()?.probe(move |probe| {
        WorkspaceCommand::Family(FamilyCommand::Ym2610(command)).apply(probe)?;
        Ok(())
    })?;
    Ok(json!({"ok": true}).into())
}

pub(crate) fn send_command(server: &mut Server, args: &Args) -> Result<Output> {
    let byte = args
        .int("command")
        .and_then(|n| u8::try_from(n).ok())
        .ok_or_else(|| ToolError::new("`command` must be from 0 to 255."))?;
    control(server, Ym2610Command::SendCommand(byte))
}

pub(crate) fn hold_68000(server: &mut Server, args: &Args) -> Result<Output> {
    control(server, Ym2610Command::Hold68000(args.flag("held", false)))
}

pub(crate) fn reset_sound(server: &mut Server, _: &Args) -> Result<Output> {
    control(server, Ym2610Command::ResetSound)
}

pub(crate) fn vgm(server: &mut Server, args: &Args) -> Result<Output> {
    let action = args.text("action");
    if action != Some("writes") && (args.has("offset") || args.has("limit")) {
        return Err(ToolError::new(
            "Only `writes` accepts `offset` and `limit`.",
        ));
    }
    let mut offset = 0;
    let mut limit = 0;
    let command = match action {
        Some("start") => Some(Ym2610Command::VgmCapture(true)),
        Some("stop") => Some(Ym2610Command::VgmCapture(false)),
        Some("clear") => Some(Ym2610Command::ClearVgmCapture),
        Some("status") => None,
        Some("writes") => {
            offset = usize::try_from(args.int("offset").unwrap_or(0))
                .map_err(|_| ToolError::new("`offset` is too large."))?;
            limit = usize::try_from(args.count("limit", 128, MAX_YM2610_VGM_PAGE as u64)?)
                .map_err(|_| ToolError::new("`limit` is too large."))?;
            None
        }
        _ => {
            return Err(ToolError::new(
                "Expected start, status, stop, writes or clear.",
            ));
        }
    };

    let result = server.session()?.probe(move |probe| {
        if let Some(command) = command {
            WorkspaceCommand::Family(FamilyCommand::Ym2610(command)).apply(probe)?;
        }
        let ym = probe.ym2610_ext().ok_or(DebugError::Unsupported)?;
        let page = ym.ym2610_vgm_page(offset, limit)?;
        let status = page.status;
        let mut result = json!({
            "board": page.board_name, "tick": page.cut.edge, "available": page.available,
            "recording": status.recording, "write_count": status.write_count,
            "capacity": MAX_YM2610_VGM_WRITES, "dropped": status.dropped,
            "duration_ticks": status.duration_ticks, "tick_hz": status.tick_hz,
            "chip_hz": status.chip_hz, "has_adpcm_b": status.has_adpcm_b,
        });
        if limit != 0 {
            let end = offset.saturating_add(page.writes.len());
            result["offset"] = offset.into();
            result["next_offset"] = json!((end < status.write_count).then_some(end));
            result["writes"] = page
                .writes
                .iter()
                .map(|w| {
                    json!({
                        "tick": w.tick, "bank": w.bank, "reg": w.reg, "value": w.value,
                    })
                })
                .collect::<Vec<_>>()
                .into();
        }
        Ok(result)
    })?;
    Ok(result.into())
}
