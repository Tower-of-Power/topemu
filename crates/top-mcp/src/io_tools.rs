// SPDX-License-Identifier: MPL-2.0
//! Sessions, controls, pictures and saved states.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use top_host_api::{HostEvent, HostEventKind, ResetKind, TapeKey, TapeStatus};

use crate::{
    LoadRequest, Picture, Result, Server, ToolError,
    args::Args,
    audio::AudioBuffer,
    catalog,
    coverage::Coverage,
    inspect::{hex, write_file},
    mame::Mame,
    native::NativeBridge,
    server::{Backend, FrameRemainder, Output, Session},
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
    open(server, args, false)
}

pub(crate) fn open_session(server: &mut Server, args: &Args) -> Result<Output> {
    open(server, args, true)
}

pub(crate) fn libretro_cores(server: &mut Server, _: &Args) -> Result<Output> {
    let cores: Vec<_> = server
        .opener
        .libretro_cores()?
        .into_iter()
        .map(|core| {
            json!({"id":core.id,"path":core.path,"name":core.name,"extensions":core.extensions})
        })
        .collect();
    Ok(json!({"cores":cores}).into())
}

fn open_machine(
    server: &mut Server,
    args: &Args,
    path: &Path,
    explicit_open: bool,
) -> Result<Backend> {
    let system = args.text("system");
    if args.has("core") && system != Some("libretro") {
        return Err(ToolError::new(
            "The core argument requires system libretro.",
        ));
    }
    if system == Some("mame") {
        if !explicit_open || !server.native_ports {
            return Err(ToolError::new(
                "MAME requires session.open with trusted executable support enabled.",
            ));
        }
        return Mame::open(path, args).map(Box::new).map(Backend::Mame);
    }
    if [
        "driver", "rompath", "speakers", "bindings", "media", "slots", "rotate", "upright",
    ]
    .iter()
    .any(|key| args.has(key))
    {
        return Err(ToolError::new("MAME arguments require system mame."));
    }
    if system == Some("native") {
        if !explicit_open || !server.native_ports {
            return Err(ToolError::new(
                "Native executables require session.open with native port support enabled.",
            ));
        }
        if ["bios", "base_dir", "a8", "options"]
            .iter()
            .any(|key| args.has(key))
        {
            return Err(ToolError::new("Native ports do not accept ROM options."));
        }
        return NativeBridge::open(path, args)
            .map(Box::new)
            .map(Backend::Native);
    }
    if ["args", "cwd", "env", "timeout_ms"]
        .iter()
        .any(|key| args.has(key))
    {
        return Err(ToolError::new("Process arguments require system native."));
    }
    let mut options = parse_options(args.any("options"))?;
    if system != Some("libretro")
        && let Some(model) = options.get_mut(top_session::odyssey2::ODYSSEY2_MODEL_KEY)
    {
        let name = match model.to_ascii_lowercase().as_str() {
            "ntsc" => "odyssey2",
            "pal" => "g7000",
            _ => top_session::odyssey2::MODELS
                .iter()
                .find(|(_, key, _)| key.eq_ignore_ascii_case(model))
                .map(|&(_, key, _)| key)
                .ok_or_else(|| ToolError(format!("Unknown Odyssey² model `{model}`.")))?,
        };
        *model = name.into();
    }
    let request = LoadRequest {
        path: path.to_owned(),
        system: system.map(str::to_owned),
        bios: args.text("bios").map(PathBuf::from),
        base_dir: args.text("base_dir").map(PathBuf::from),
        a8: args.any("a8").cloned(),
        options,
    };
    if system == Some("libretro") {
        if !explicit_open || args.has("a8") {
            return Err(ToolError::new(
                "Use session.open with system libretro, core and rom, without a8 options.",
            ));
        }
        let core = args
            .text("core")
            .filter(|core| !core.trim().is_empty())
            .ok_or_else(|| ToolError::new("Give a core ID or path from libretro.cores."))?;
        return server
            .opener
            .open_libretro(Path::new(core), &request)
            .map(Backend::Host);
    }
    server.opener.open(&request).map(Backend::Host)
}

fn open(server: &mut Server, args: &Args, keep_default: bool) -> Result<Output> {
    let path = PathBuf::from(args.text("path").unwrap_or_default());
    open_with(server, args, keep_default, path.clone(), |server| {
        open_machine(server, args, &path, keep_default)
    })
}

/// Open a session on the machine that `start` gives. `name` and `keep_open`
/// are checked first.
pub(crate) fn open_with(
    server: &mut Server,
    args: &Args,
    keep_default: bool,
    path: PathBuf,
    start: impl FnOnce(&mut Server) -> Result<Backend>,
) -> Result<Output> {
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
    let keep_open = args.flag("keep_open", keep_default || name.is_some());
    if let Some(alias) = &name {
        if alias.starts_with("session-") {
            return Err(ToolError::new(
                "Session `name` cannot start with `session-` (reserved for handles).",
            ));
        }
        if server.sessions.values().any(|s| {
            s.name.as_deref() == Some(alias.as_str())
                && (keep_open || server.active.as_ref() != Some(&s.handle))
        }) {
            return Err(ToolError(format!(
                "A session named `{alias}` is already open. Shut it down first or pick another name."
            )));
        }
    }
    // The open games stay when the new one does not start.
    let machine = start(server)?;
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
        axes: BTreeMap::new(),
        guns: std::collections::BTreeSet::new(),
        turning: std::collections::BTreeSet::new(),
        wheels: BTreeMap::new(),
        states: BTreeMap::new(),
        evidence: crate::evidence::Cache::default(),
        gen_evidence: crate::evidence::Cache::default(),
        coverage: Coverage::default(),
        symbols: std::sync::Arc::default(),
        md_labels: top_probe::mlb::md::Labels::default(),
        window: None,
        audio: AudioBuffer::default(),
        time_remainder_frames: FrameRemainder::Zero,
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
    if let Some(profile) = session.machine.execution_profile() {
        value["execution_profile"] = profile.key().into();
    }
    match &session.machine {
        Backend::Native(port) => port.describe(&mut value),
        Backend::Mame(reference) => reference.describe(&mut value),
        Backend::Host(_) => {}
    }
    if let Some(movie) = session.machine.movie() {
        value["movie"] = crate::movie::playback_json(&movie);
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
            let mut row = json!({
                "session": s.handle,
                "name": s.name,
                "active": active == Some(s.handle.as_str()),
                "system": s.info.system,
                "game": s.info.game,
                "path": s.path,
                "frame": s.frame,
                "virtual_time_ms": s.virtual_time_ms(),
                "av": s.av_json(),
            });
            if matches!(s.machine, Backend::Mame(_)) {
                row["canonical"] = false.into();
            }
            row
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
    if let Some(profile) = session.machine.execution_profile() {
        value["execution_profile"] = profile.key().into();
    }
    match &session.machine {
        Backend::Native(port) => port.describe(&mut value),
        Backend::Mame(reference) => reference.describe(&mut value),
        Backend::Host(_) => {}
    }
    if matches!(session.machine, Backend::Host(_))
        && let Ok(Some(counters)) = session.probe(|probe| Ok(crate::inspect::lspc_counters(probe)))
    {
        value["lspc"] = crate::inspect::lspc_json(counters);
    }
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

fn event(server: &mut Server, kind: HostEventKind) -> Result<Output> {
    let session = server.session()?;
    session.machine.input(HostEvent { at: None, kind })?;
    session.clear_mapping_history();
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

pub(crate) fn deck_json(tape: &TapeStatus) -> Value {
    json!({
        "playing": tape.playing,
        "position": tape.position,
        "length": tape.length,
        "sample_rate": tape.rate,
        "loads": tape.loads,
        "selected": tape.selected,
        "loader_entries": tape.cues,
        "requested_id": tape.requested_id,
    })
}

/// Press a key of the cassette deck. The machine reads its input queue when it
/// next runs, so the returned status still shows the deck before the key.
pub(crate) fn tape(server: &mut Server, args: &Args) -> Result<Output> {
    let session = server.session()?;
    if let Backend::Mame(reference) = &mut session.machine {
        let deck = reference.tape(args)?;
        let mut status = session.status();
        status["tape"] = deck;
        return Ok(json!({"accepted":true,"status":status}).into());
    }
    if args.has("tag") {
        return Err(ToolError::new("Cassette `tag` requires a MAME session."));
    }
    let deck = session
        .machine
        .tape()
        .ok_or_else(|| ToolError::new("This game has no cassette deck."))?;
    let action = args.text("action").unwrap_or_default();
    if args.has("load") && action != "cue" {
        return Err(ToolError::new("`load` goes with the action `cue` only."));
    }
    let key = match action {
        "play" => TapeKey::Play,
        "stop" => TapeKey::Stop,
        "rewind" => TapeKey::Rewind,
        "cue" => {
            let load = args
                .int("load")
                .ok_or_else(|| ToolError::new("The action `cue` needs `load`."))?;
            TapeKey::Cue(
                u32::try_from(load)
                    .ok()
                    .filter(|&load| load < deck.loads)
                    .ok_or_else(|| {
                        ToolError(format!(
                            "The tape has {} loads, counted from 0. There is no load {load}.",
                            deck.loads
                        ))
                    })?,
            )
        }
        other => {
            return Err(ToolError(format!(
                "`action` must be play, stop, rewind or cue, not `{other}`."
            )));
        }
    };
    session.machine.input(HostEvent {
        at: None,
        kind: HostEventKind::AtariTape(key),
    })?;
    Ok(json!({"accepted": true, "status": session.status()}).into())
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
        meta: None,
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
    if args.has("path") && matches!(session.machine, Backend::Mame(_)) {
        return Err(ToolError::new("MAME checkpoints are in-memory only."));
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
            axes: session.axes.clone(),
            wheels: session.wheels.clone(),
            picture,
        },
    );
    Ok(value.into())
}

pub(crate) fn list_states(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    if let Backend::Native(port) = &session.machine {
        port.require("state")?;
    }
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
    if let Backend::Native(port) = &session.machine {
        port.require("state")?;
    }
    let (state, frame, remainder, restored_pads, axes, wheels, restored_picture) =
        if let Some(path) = args.text("path") {
            if args.has("slot") {
                return Err(ToolError::new("Give either `path` or `slot`."));
            }
            let state = match session.machine {
                Backend::Native(_) => NativeBridge::read_state_file(path)?,
                Backend::Mame(_) => {
                    return Err(ToolError::new("MAME checkpoints are in-memory only."));
                }
                Backend::Host(_) => std::fs::read(path)
                    .map_err(|error| ToolError(format!("Could not read {path}: {error}")))?,
            };
            // Only a native port reports the restored frame on the wire.
            (
                state,
                args.int("frame").unwrap_or(session.frame),
                FrameRemainder::Zero,
                BTreeMap::new(),
                BTreeMap::new(),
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
                saved.axes,
                saved.wheels,
                saved.picture,
            )
        };
    session.frame = match &mut session.machine {
        Backend::Native(bridge) => {
            let checkpoint = (!args.has("path")).then_some((frame, restored_picture.as_ref()));
            bridge.restore(state, checkpoint)?;
            bridge.frame
        }
        machine => {
            machine.load_state(state)?;
            frame
        }
    };
    session.clear_mapping_history();
    session.time_remainder_frames = remainder;
    session.restored_picture = restored_picture;
    session.audio.clear();
    session.stopped = None;
    session.forget_condition_faults();
    session.seen.clear();
    // Release any ports held after the checkpoint and restore checkpoint pad state.
    session.axes = axes;
    session.wheels = wheels;
    let mut ports_to_sync: Vec<u32> = session.pads.keys().copied().collect();
    for &port in restored_pads.keys() {
        if !ports_to_sync.contains(&port) {
            ports_to_sync.push(port);
        }
    }
    for port in ports_to_sync {
        let buttons = restored_pads.get(&port).copied().unwrap_or(0);
        session.set_pad(port, buttons)?;
    }
    session.pads = restored_pads;
    Ok(session.status().into())
}
