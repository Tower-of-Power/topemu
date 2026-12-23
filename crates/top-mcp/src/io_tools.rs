// SPDX-License-Identifier: MPL-2.0
//! Sessions, controls, pictures and saved states.

use std::path::PathBuf;

use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use top_host_api::{HostEvent, HostEventKind, ResetKind};

use crate::{
    LoadRequest, Picture, Result, Server, ToolError,
    args::Args,
    catalog,
    coverage::Coverage,
    inspect::{hex, write_file},
    server::{Output, Session},
};

const MAX_STATES: usize = 16;

pub(crate) fn load_rom(server: &mut Server, args: &Args) -> Result<Output> {
    let path = PathBuf::from(args.text("path").unwrap_or_default());
    let request = LoadRequest {
        path: path.clone(),
        system: args.text("system").map(str::to_owned),
        bios: args.text("bios").map(PathBuf::from),
        base_dir: args.text("base_dir").map(PathBuf::from),
        a8: args.any("a8").cloned(),
    };
    // The open game stays when the new one does not start.
    let machine = server.opener.open(&request)?;
    let info = machine.info();
    let frame = machine.initial_fields();
    let handle = server.next_session();
    let mut session = Session {
        handle: handle.clone(),
        machine,
        info: info.clone(),
        path,
        cpus: Vec::new(),
        frame,
        points: Vec::new(),
        events: std::collections::VecDeque::new(),
        events_lost: 0,
        stopped: None,
        seen: std::collections::BTreeMap::new(),
        pads: std::collections::BTreeMap::new(),
        states: std::collections::BTreeMap::new(),
        coverage: Coverage::default(),
        window: None,
    };
    // Some systems run without a debugger. They still load.
    session.cpus = session
        .probe(|probe| Ok(catalog::cpus(probe)))
        .unwrap_or_default();
    let cpus: Vec<&str> = session.cpus.iter().map(|cpu| cpu.id.as_str()).collect();
    let value = json!({
        "session": handle,
        "system": info.system,
        "game": info.game,
        "romInfo": {"name": info.game},
        "cpus": cpus,
        "debugger": !cpus.is_empty(),
    });
    server.session = Some(session);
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

pub(crate) fn info(server: &mut Server, _: &Args) -> Result<Output> {
    let session = server.session()?;
    Ok(json!({
        "session": session.handle,
        "system": session.info.system,
        "game": session.info.game,
        "path": session.path,
        "cpus": session.cpus
            .iter()
            .map(|cpu| json!({"id": cpu.id, "name": cpu.name}))
            .collect::<Vec<_>>(),
        "status": session.status(),
    })
    .into())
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

pub(crate) fn shutdown(server: &mut Server, _: &Args) -> Result<Output> {
    let handle = server.session()?.handle.clone();
    server.session = None;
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

pub(crate) fn set_input(server: &mut Server, args: &Args) -> Result<Output> {
    let port = u32::try_from(args.int("port").unwrap_or(0))
        .map_err(|_| ToolError::new("`port` is too large."))?;
    let buttons = match (args.any("buttons"), args.any("md_buttons")) {
        (Some(buttons), None) => pad_mask(buttons, &PAD)?,
        (None, Some(buttons)) => pad_mask(buttons, &MD_PAD)?,
        _ => {
            return Err(ToolError::new(
                "Give exactly one of `buttons` and `md_buttons`.",
            ));
        }
    };
    let session = server.session()?;
    session.machine.input(HostEvent {
        at: None,
        kind: HostEventKind::Pad { port, buttons },
    })?;
    session.pads.insert(port, buttons);
    Ok(pad(port, buttons).into())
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
    let picture = session.machine.picture()?;
    let value = json!({
        "width": picture.width,
        "height": picture.height,
        "frame": session.frame,
        // Of the RGB pixels, so it does not depend on the file format.
        "sha256": hex(&Sha256::digest(&picture.rgb)),
    });
    Ok((picture, value))
}

fn png(picture: &Picture) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, picture.width, picture.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| {
            writer.write_image_data(&picture.rgb)?;
            writer.finish()
        })
        .map_err(|error| ToolError(format!("Could not encode the picture: {error}")))?;
    Ok(bytes)
}

pub(crate) fn screenshot(server: &mut Server, args: &Args) -> Result<Output> {
    let (picture, mut value) = picture(server)?;
    let png = png(&picture)?;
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
    let mut value = json!({
        "slot": slot,
        "size": state.len(),
        "frame": session.frame,
    });
    if let Some(path) = args.text("path") {
        write_file(path, &state)?;
        value["path"] = path.into();
    }
    session.states.insert(slot, (state, session.frame));
    Ok(value.into())
}

pub(crate) fn load_state(server: &mut Server, args: &Args) -> Result<Output> {
    let session = server.session()?;
    let (state, frame) = if let Some(path) = args.text("path") {
        if args.has("slot") {
            return Err(ToolError::new("Give either `path` or `slot`."));
        }
        let state = std::fs::read(path)
            .map_err(|error| ToolError(format!("Could not read {path}: {error}")))?;
        // The file does not say which frame it was taken at.
        (state, args.int("frame").unwrap_or(session.frame))
    } else {
        let slot = args.text("slot").unwrap_or("default");
        session
            .states
            .get(slot)
            .cloned()
            .ok_or_else(|| ToolError(format!("No state is saved in the slot `{slot}`.")))?
    };
    session.machine.load_state(state)?;
    session.frame = frame;
    session.stopped = None;
    session.forget_condition_faults();
    session.seen.clear();
    Ok(session.status().into())
}
