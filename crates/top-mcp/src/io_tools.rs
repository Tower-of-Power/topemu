// SPDX-License-Identifier: MPL-2.0
//! Sessions, controls, pictures and saved states.

use std::{collections::BTreeMap, path::PathBuf};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use top_host_api::{HostEvent, HostEventKind, ResetKind};

use crate::{
    LoadRequest, Picture, Result, Server, ToolError,
    args::Args,
    audio::AudioBuffer,
    catalog,
    coverage::Coverage,
    inspect::{hex, write_file},
    server::{Output, Session},
    visual::{self, Rect},
};

const MAX_STATES: usize = 16;

fn parse_options(value: Option<&Value>) -> Result<BTreeMap<String, String>> {
    let Some(value) = value else {
        return Ok(BTreeMap::new());
    };
    let obj = value
        .as_object()
        .ok_or_else(|| ToolError::new("`options` must be an object of key to string value."))?;
    let mut out = BTreeMap::new();
    for (k, v) in obj {
        let s = match v {
            Value::String(s) => s.clone(),
            Value::Bool(b) => if *b { "on" } else { "off" }.to_owned(),
            Value::Number(n) => n.to_string(),
            _ => {
                return Err(ToolError(format!(
                    "`options.{k}` must be a string, boolean or number."
                )));
            }
        };
        out.insert(k.clone(), s);
    }
    Ok(out)
}

pub(crate) fn load_rom(server: &mut Server, args: &Args) -> Result<Output> {
    let path = PathBuf::from(args.text("path").unwrap_or_default());
    let raw_name = args.text("name");
    let name = match raw_name {
        Some(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Err(ToolError::new(
                    "Session `name` cannot be empty or whitespace. Omit `name` to replace the active session.",
                ));
            }
            Some(trimmed.to_owned())
        }
        None => None,
    };
    let keep_open = args.flag("keep_open", name.is_some());
    if let Some(alias) = &name {
        if alias.starts_with("session-") {
            return Err(ToolError::new(
                "Session `name` cannot start with `session-` (reserved for handles).",
            ));
        }
        if keep_open
            && server
                .sessions
                .values()
                .any(|s| s.name.as_deref() == Some(alias.as_str()))
        {
            return Err(ToolError(format!(
                "A session named `{alias}` is already open. Shut it down first or pick another name."
            )));
        }
    }
    let options = parse_options(args.any("options"))?;
    let request = LoadRequest {
        path: path.clone(),
        system: args.text("system").map(str::to_owned),
        bios: args.text("bios").map(PathBuf::from),
        base_dir: args.text("base_dir").map(PathBuf::from),
        a8: args.any("a8").cloned(),
        options,
    };
    // The open games stay when the new one does not start.
    let machine = server.opener.open(&request)?;
    let info = machine.info();
    let frame = machine.initial_fields();
    let handle = server.next_session();
    let mut session = Session {
        handle: handle.clone(),
        name: name.clone(),
        machine,
        info: info.clone(),
        path,
        cpus: Vec::new(),
        frame,
        points: Vec::new(),
        events: std::collections::VecDeque::new(),
        events_lost: 0,
        stopped: None,
        seen: BTreeMap::new(),
        pads: BTreeMap::new(),
        states: BTreeMap::new(),
        coverage: Coverage::default(),
        window: None,
        audio: AudioBuffer::default(),
        time_remainder_frames: 0.0,
        restored_picture: None,
    };
    session.drain_audio();
    // Some systems run without a debugger. They still load.
    session.cpus = session
        .probe(|probe| Ok(catalog::cpus(probe)))
        .unwrap_or_default();
    let cpus: Vec<&str> = session.cpus.iter().map(|cpu| cpu.id.as_str()).collect();
    let av = session.av_json();
    let mut value = json!({
        "session": handle,
        "system": info.system,
        "game": info.game,
        "romInfo": {"name": info.game},
        "cpus": cpus,
        "debugger": !cpus.is_empty(),
    });
    if let Some(alias) = &name {
        value["name"] = alias.as_str().into();
    }
    if let Some(av) = av {
        value["av"] = av;
    }
    if !keep_open && let Some(prev) = server.active.take() {
        server.sessions.remove(&prev);
    }
    server.sessions.insert(handle.clone(), session);
    server.active = Some(handle);
    Ok(value.into())
}

#[allow(clippy::unnecessary_wraps)] // The registry holds one function type.
pub(crate) fn load_module(_: &mut Server, args: &Args) -> Result<Output> {
    Ok(json!({
        "loaded": false,
        "path": args.text("path"),
        "note": "TopEmu has no system modules. session.load_rom chooses the system.",
    })
    .into())
}

#[allow(clippy::unnecessary_wraps)]
pub(crate) fn list_sessions(server: &mut Server, _: &Args) -> Result<Output> {
    let active = server.active.as_deref();
    let sessions: Vec<Value> = server
        .sessions
        .values()
        .map(|s| {
            json!({
                "session": s.handle,
                "name": s.name,
                "active": active == Some(s.handle.as_str()),
                "system": s.info.system,
                "game": s.info.game,
                "path": s.path,
                "frame": s.frame,
                "virtual_time_ms": s.virtual_time_ms(),
                "av": s.av_json(),
            })
        })
        .collect();
    Ok(json!({
        "active": server.active,
        "count": sessions.len(),
        "sessions": sessions,
    })
    .into())
}

pub(crate) fn select_session(server: &mut Server, args: &Args) -> Result<Output> {
    let target = args
        .text("target")
        .or_else(|| args.text("session"))
        .ok_or_else(|| ToolError::new("Give `target` (session handle or name)."))?;
    let handle = server.resolve_session(target)?;
    server.active = Some(handle.clone());
    let s = server.session_mut(&handle)?;
    Ok(json!({
        "active": s.handle,
        "name": s.name,
        "system": s.info.system,
        "game": s.info.game,
        "status": s.status(),
    })
    .into())
}

pub(crate) fn list_options(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    let options: Vec<Value> = session
        .machine
        .available_options()
        .into_iter()
        .map(|opt| {
            json!({
                "key": opt.key,
                "label": opt.label,
                "default": opt.default,
                "current": opt.current,
                "values": opt.values,
                "takes_effect_on_load": opt.takes_effect_on_load,
            })
        })
        .collect();
    Ok(json!({
        "session": session.handle,
        "name": session.name,
        "system": session.info.system,
        "options": options,
    })
    .into())
}

pub(crate) fn info(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    let mut value = json!({
        "session": session.handle,
        "name": session.name,
        "system": session.info.system,
        "game": session.info.game,
        "path": session.path,
        "cpus": session.cpus
            .iter()
            .map(|cpu| json!({"id": cpu.id, "name": cpu.name}))
            .collect::<Vec<_>>(),
        "status": session.status(),
    });
    if let Some(av) = session.av_json() {
        value["av"] = av;
    }
    Ok(value.into())
}

pub(crate) fn reset(server: &mut Server, args: &Args) -> Result<Output> {
    let kind = match args.text("kind").unwrap_or("power") {
        "power" => ResetKind::PowerOn,
        "soft" => ResetKind::Soft,
        other => {
            return Err(ToolError(format!(
                "`kind` must be power or soft, not `{other}`."
            )));
        }
    };
    let session = server.session()?;
    session.power_cycle(kind)?;
    if kind == ResetKind::PowerOn {
        session.audio.clear();
        session.time_remainder_frames = 0.0;
    }
    Ok(session.status().into())
}

pub(crate) fn shutdown(server: &mut Server, args: &Args) -> Result<Output> {
    if args.flag("all", false) {
        let closed: Vec<String> = server.sessions.keys().cloned().collect();
        server.sessions.clear();
        server.active = None;
        return Ok(json!({"closed": closed}).into());
    }
    let handle = server.target_handle()?;
    server.sessions.remove(&handle).ok_or_else(|| {
        ToolError(format!(
            "The session `{handle}` is not open. Handles are never reused."
        ))
    })?;
    if server.active.as_deref() == Some(handle.as_str()) {
        server.active = server.sessions.keys().next_back().cloned();
    }
    Ok(json!({"closed": handle}).into())
}

/// The contract's joypad bits, in order.
const PAD: [&str; 16] = [
    "b", "y", "select", "start", "up", "down", "left", "right", "a", "x", "l", "r", "l2", "r2",
    "l3", "r3",
];

/// The same bits as a Mega Drive pad prints them. The session maps by
/// position (frontend plan 3.1).
const MD_PAD: [&str; 12] = [
    "b", "a", "mode", "start", "up", "down", "left", "right", "c", "y", "x", "z",
];

/// Neo Geo pad names mapped directly to the `RetroPad` bit positions that
/// `NeoGeoSession::pad_bits` reads (`A=bit8, B=bit0, C=bit1, D=bit9`).
const NEOGEO_PAD: [&str; 10] = [
    "b", "c", "select", "start", "up", "down", "left", "right", "a", "d",
];

fn pad_mask(value: &Value, names: &[&str]) -> Result<u16> {
    let bit = |name: &str| {
        names
            .iter()
            .position(|known| known.eq_ignore_ascii_case(name))
            .map(|bit| 1u16 << bit)
            .ok_or_else(|| {
                ToolError(format!(
                    "No button is named `{name}`. Buttons: {}.",
                    names.join(", ")
                ))
            })
    };
    match value {
        Value::Number(number) => number
            .as_u64()
            .and_then(|mask| u16::try_from(mask).ok())
            .ok_or_else(|| ToolError::new("The button mask must fit 16 bits.")),
        Value::Array(items) => items.iter().try_fold(0, |mask, item| {
            let name = item
                .as_str()
                .ok_or_else(|| ToolError::new("Name each button as text."))?;
            Ok(mask | bit(name)?)
        }),
        Value::Object(items) => items.iter().try_fold(0, |mask, (name, down)| {
            let bit = bit(name)?;
            match down {
                Value::Bool(true) => Ok(mask | bit),
                Value::Bool(false) => Ok(mask),
                _ => Err(ToolError(format!("`{name}` must be true or false."))),
            }
        }),
        _ => Err(ToolError::new(
            "Give the buttons as an array of names, an object of name to true or false, or a mask.",
        )),
    }
}

pub(crate) fn parse_pad_from_object(
    buttons: Option<&Value>,
    md_buttons: Option<&Value>,
    neogeo_buttons: Option<&Value>,
) -> Result<u16> {
    match (buttons, md_buttons, neogeo_buttons) {
        (Some(buttons), None, None) => pad_mask(buttons, &PAD),
        (None, Some(buttons), None) => pad_mask(buttons, &MD_PAD),
        (None, None, Some(buttons)) => pad_mask(buttons, &NEOGEO_PAD),
        _ => Err(ToolError::new(
            "Give exactly one of `buttons`, `md_buttons` and `neogeo_buttons`.",
        )),
    }
}

pub(crate) fn set_input(server: &mut Server, args: &Args) -> Result<Output> {
    let port = u32::try_from(args.int("port").unwrap_or(0))
        .map_err(|_| ToolError::new("`port` is too large."))?;
    let buttons = parse_pad_from_object(
        args.any("buttons"),
        args.any("md_buttons"),
        args.any("neogeo_buttons"),
    )?;
    let session = server.session()?;
    session.machine.input(HostEvent {
        at: None,
        kind: HostEventKind::Pad { port, buttons },
    })?;
    session.pads.insert(port, buttons);
    Ok(pad(port, buttons).into())
}

pub(crate) fn tap_input(server: &mut Server, args: &Args) -> Result<Output> {
    let port = u32::try_from(args.int("port").unwrap_or(0))
        .map_err(|_| ToolError::new("`port` is too large."))?;
    let buttons = parse_pad_from_object(
        args.any("buttons"),
        args.any("md_buttons"),
        args.any("neogeo_buttons"),
    )?;
    let hold_frames = args.count("hold_frames", 4, 600)?;
    let wait_frames = args.int("wait_frames").unwrap_or(0);
    if wait_frames > 10_000 {
        return Err(ToolError::new("`wait_frames` must be at most 10000."));
    }
    let session = server.session()?;
    let start_frame = session.frame;
    session.machine.input(HostEvent {
        at: None,
        kind: HostEventKind::Pad { port, buttons },
    })?;
    session.pads.insert(port, buttons);
    let hold_out = session.run(hold_frames, None)?;
    let mut frames = hold_out.frames;
    let mut halt = hold_out.halt;
    if halt.is_none() {
        session.machine.input(HostEvent {
            at: None,
            kind: HostEventKind::Pad { port, buttons: 0 },
        })?;
        session.pads.insert(port, 0);
        if wait_frames > 0 {
            let wait_out = session.run(wait_frames, None)?;
            frames += wait_out.frames;
            halt = wait_out.halt;
        }
    }
    Ok(json!({
        "port": port,
        "tapped": pad(port, buttons),
        "hold_frames": hold_frames,
        "wait_frames": wait_frames,
        "frames": frames,
        "start_frame": start_frame,
        "breakpoint_hit": halt,
        "status": session.status(),
    })
    .into())
}

pub(crate) fn console_input(server: &mut Server, args: &Args) -> Result<Output> {
    let action = args
        .text("action")
        .ok_or_else(|| ToolError::new("`action` is required."))?
        .to_owned();
    let step_frames = args.int("step_frames").unwrap_or(1);
    if step_frames > 600 {
        return Err(ToolError::new("`step_frames` must be at most 600."));
    }
    let session = server.session()?;
    session.machine.console_action(&action)?;
    let mut ran = 0u64;
    let mut halt = None;
    if step_frames > 0 {
        let out = session.run(step_frames, None)?;
        ran = out.frames;
        halt = out.halt;
    }
    Ok(json!({
        "accepted": true,
        "action": action,
        "frames": ran,
        "breakpoint_hit": halt,
        "status": session.status(),
    })
    .into())
}

fn pad(port: u32, mask: u16) -> Value {
    let names: Vec<&str> = PAD
        .iter()
        .enumerate()
        .filter(|(bit, _)| mask & (1 << bit) != 0)
        .map(|(_, name)| *name)
        .collect();
    json!({"port": port, "buttons": names, "mask": mask})
}

pub(crate) fn get_input(server: &mut Server, _: &Args) -> Result<Output> {
    let pads: Vec<Value> = server
        .session()?
        .pads
        .iter()
        .map(|(&port, &mask)| pad(port, mask))
        .collect();
    Ok(json!({"pads": pads}).into())
}

fn event(server: &mut Server, kind: HostEventKind) -> Result<Output> {
    server
        .session()?
        .machine
        .input(HostEvent { at: None, kind })?;
    Ok(json!({"accepted": true}).into())
}

pub(crate) fn set_option(server: &mut Server, args: &Args) -> Result<Output> {
    let text = |name| args.text(name).unwrap_or_default().to_owned();
    event(
        server,
        HostEventKind::Option {
            key: text("key"),
            value: text("value"),
        },
    )
}

pub(crate) fn tray(server: &mut Server, args: &Args) -> Result<Output> {
    event(server, HostEventKind::DiscEjected(args.flag("open", true)))
}

pub(crate) fn insert(server: &mut Server, args: &Args) -> Result<Output> {
    let index = u32::try_from(args.int("index").unwrap_or(0))
        .map_err(|_| ToolError::new("`index` is too large."))?;
    event(server, HostEventKind::DiscIndex(index))
}

fn picture(server: &mut Server) -> Result<(Picture, Value)> {
    let session = server.session()?;
    let picture = session.current_picture()?;
    let value = json!({
        "width": picture.width,
        "height": picture.height,
        "frame": session.frame,
        // Of the RGB pixels, so it does not depend on the file format.
        "sha256": hex(&Sha256::digest(&picture.rgb)),
    });
    Ok((picture, value))
}

pub(crate) fn screenshot(server: &mut Server, args: &Args) -> Result<Output> {
    let (mut pic, mut value) = picture(server)?;
    if let Some(crop_val) = args.any("crop") {
        let rect = Rect::from_value(crop_val)?;
        pic = visual::crop(&pic, rect)?;
        value["crop"] = rect.to_json();
        value["width"] = pic.width.into();
        value["height"] = pic.height.into();
        value["sha256"] = hex(&Sha256::digest(&pic.rgb)).into();
    }
    let scale = u32::try_from(args.count("scale", 1, 4)?)
        .map_err(|_| ToolError::new("`scale` must be from 1 to 4."))?;
    let mut rendered = visual::scale_nearest(&pic, scale);
    if scale > 1 {
        value["scale"] = scale.into();
        value["output_width"] = rendered.width.into();
        value["output_height"] = rendered.height.into();
    }
    if let Some(step) = args.int("grid") {
        if !(8..=64).contains(&step) {
            return Err(ToolError::new("`grid` must be from 8 to 64 pixels."));
        }
        rendered = visual::with_grid(&rendered, u32::try_from(step).unwrap_or(16), scale);
        value["grid"] = step.into();
        value["output_width"] = rendered.width.into();
        value["output_height"] = rendered.height.into();
    }
    let png = visual::encode_png(&rendered)?;
    let path = args.text("path");
    if let Some(path) = path {
        write_file(path, &png)?;
        value["path"] = path.into();
    }
    Ok(Output {
        value,
        image: args.flag("inline", path.is_none()).then_some(png),
    })
}

pub(crate) fn analyze_frame(server: &mut Server, args: &Args) -> Result<Output> {
    let session = server.session()?;
    let mut pic = session.current_picture()?;
    let crop = args.any("crop").map(Rect::from_value).transpose()?;
    if let Some(rect) = crop {
        pic = visual::crop(&pic, rect)?;
    }
    let mut value = visual::analyze(&pic);
    value["session"] = session.handle.as_str().into();
    value["name"] = session.name.as_deref().into();
    value["frame"] = session.frame.into();
    value["virtual_time_ms"] = session.virtual_time_ms().into();
    value["sha256"] = hex(&Sha256::digest(&pic.rgb)).into();
    if let Some(rect) = crop {
        value["crop"] = rect.to_json();
    }
    Ok(value.into())
}

pub(crate) fn export_frame(server: &mut Server, args: &Args) -> Result<Output> {
    let (picture, mut value) = picture(server)?;
    let mut ppm = format!("P6\n{} {}\n255\n", picture.width, picture.height).into_bytes();
    ppm.extend_from_slice(&picture.rgb);
    value["format"] = "ppm".into();
    if let Some(path) = args.text("path") {
        write_file(path, &ppm)?;
        value["path"] = path.into();
    } else {
        value["data_base64"] = STANDARD.encode(&ppm).into();
    }
    Ok(value.into())
}

pub(crate) fn save_state(server: &mut Server, args: &Args) -> Result<Output> {
    let slot = args.text("slot").unwrap_or("default").to_owned();
    let session = server.session()?;
    if !session.states.contains_key(&slot) && session.states.len() >= MAX_STATES {
        return Err(ToolError(format!(
            "The session already keeps {MAX_STATES} states. Reuse a slot name."
        )));
    }
    let state = session.machine.save_state()?;
    let picture = session.current_picture().ok();
    let mut value = json!({
        "slot": slot,
        "size": state.len(),
        "frame": session.frame,
    });
    if let Some(path) = args.text("path") {
        write_file(path, &state)?;
        value["path"] = path.into();
    }
    session.states.insert(
        slot,
        crate::server::SavedSlot {
            data: state,
            frame: session.frame,
            time_remainder_frames: session.time_remainder_frames,
            pads: session.pads.clone(),
            picture,
        },
    );
    Ok(value.into())
}

pub(crate) fn list_states(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    let slots: Vec<Value> = session
        .states
        .iter()
        .map(|(name, slot)| {
            json!({
                "slot": name,
                "frame": slot.frame,
                "size": slot.data.len(),
                "has_picture": slot.picture.is_some(),
            })
        })
        .collect();
    Ok(json!({
        "session": session.handle,
        "name": session.name,
        "count": slots.len(),
        "slots": slots,
    })
    .into())
}

pub(crate) fn load_state(server: &mut Server, args: &Args) -> Result<Output> {
    let session = server.session()?;
    let (state, frame, remainder, restored_pads, restored_picture) =
        if let Some(path) = args.text("path") {
            if args.has("slot") {
                return Err(ToolError::new("Give either `path` or `slot`."));
            }
            let state = std::fs::read(path)
                .map_err(|error| ToolError(format!("Could not read {path}: {error}")))?;
            // The file does not say which frame it was taken at.
            (
                state,
                args.int("frame").unwrap_or(session.frame),
                0.0,
                BTreeMap::new(),
                None,
            )
        } else {
            let slot = args.text("slot").unwrap_or("default");
            let saved = session
                .states
                .get(slot)
                .cloned()
                .ok_or_else(|| ToolError(format!("No state is saved in the slot `{slot}`.")))?;
            (
                saved.data,
                saved.frame,
                saved.time_remainder_frames,
                saved.pads,
                saved.picture,
            )
        };
    session.machine.load_state(state)?;
    // Release any ports held after the checkpoint and restore checkpoint pad state.
    let mut ports_to_sync: Vec<u32> = session.pads.keys().copied().collect();
    for &port in restored_pads.keys() {
        if !ports_to_sync.contains(&port) {
            ports_to_sync.push(port);
        }
    }
    for port in ports_to_sync {
        let buttons = restored_pads.get(&port).copied().unwrap_or(0);
        let _ = session.machine.input(HostEvent {
            at: None,
            kind: HostEventKind::Pad { port, buttons },
        });
    }
    session.pads = restored_pads;
    session.frame = frame;
    session.time_remainder_frames = remainder;
    session.restored_picture = restored_picture;
    session.audio.clear();
    session.stopped = None;
    session.forget_condition_faults();
    session.seen.clear();
    Ok(session.status().into())
}
